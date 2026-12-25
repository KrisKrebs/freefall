"""Paint the overlay: the shapes of `drawlines.Board.visible`, in overlay points."""

from __future__ import annotations

import math

from PyQt6.QtCore import QPointF, QRectF, Qt
from PyQt6.QtGui import QColor, QFont, QFontMetricsF, QPainter, QPainterPath, QPen

from .drawlines import DEFAULT_COLOR

LINE_WIDTH = 3.0
MARKER_WIDTH = 16.0
BADGE_R = 13.0


def _color(s: dict, alpha: float = 1.0) -> QColor:
    c = QColor(s.get("color", DEFAULT_COLOR))
    c.setAlphaF(c.alphaF() * alpha * s.get("alpha", 1.0))
    return c


def _pen(s: dict, default: float, alpha: float = 1.0) -> QPen:
    pen = QPen(_color(s, alpha), float(s.get("width", default)))
    pen.setCapStyle(Qt.PenCapStyle.RoundCap)
    pen.setJoinStyle(Qt.PenJoinStyle.RoundJoin)
    return pen


def _font(size: float, bold: bool = False) -> QFont:
    f = QFont()
    f.setPointSizeF(size)
    f.setBold(bold)
    return f


def _pill(p: QPainter, s: dict, at: QPointF, text: str, size: float = 10.5, card: bool = False) -> None:
    """Text on a rounded plate, its top-left corner at `at`, kept on the overlay."""
    font = _font(size, bold=not card)
    p.setFont(font)
    fm = QFontMetricsF(font)
    wrap = QRectF(0, 0, 380.0 if card else 520.0, 2000)
    flags = Qt.TextFlag.TextWordWrap | Qt.AlignmentFlag.AlignLeft
    box = fm.boundingRect(wrap, flags, text)
    pad = 10.0 if card else 6.0
    plate = QRectF(at.x(), at.y(), box.width() + 2 * pad, box.height() + 2 * pad * (1 if card else 0.6))
    view = p.viewport()
    plate.moveLeft(max(4.0, min(plate.left(), view.width() - plate.width() - 4)))
    plate.moveTop(max(4.0, min(plate.top(), view.height() - plate.height() - 4)))
    alpha = s.get("alpha", 1.0)
    back = QColor(22, 22, 26)
    back.setAlphaF(0.9 * alpha)
    p.setPen(QPen(_color(s), 1.5))
    p.setBrush(back)
    p.drawRoundedRect(plate, 9 if card else 7, 9 if card else 7)
    ink = QColor(255, 255, 255)
    ink.setAlphaF(alpha)
    p.setPen(ink)
    p.drawText(plate.adjusted(pad, pad * (1 if card else 0.6), -pad, 0), flags, text)


def _arrow(p: QPainter, s: dict) -> None:
    a, b = (QPointF(*pt) for pt in s["pts"])
    dx, dy = b.x() - a.x(), b.y() - a.y()
    length = math.hypot(dx, dy)
    if length < 1:
        return
    path = QPainterPath(a)
    if s.get("straight") or length < 60:
        ctrl = QPointF((a.x() + b.x()) / 2, (a.y() + b.y()) / 2)
        path.lineTo(b)
    else:  # a slight bow, so the arrow reads as drawn by hand
        ctrl = QPointF((a.x() + b.x()) / 2 - dy * 0.18, (a.y() + b.y()) / 2 + dx * 0.18)
        path.quadTo(ctrl, b)
    p.setBrush(Qt.BrushStyle.NoBrush)
    p.setPen(_pen(s, LINE_WIDTH + 0.5))
    p.drawPath(path)
    angle = math.atan2(b.y() - ctrl.y(), b.x() - ctrl.x())
    head = 13.0 + float(s.get("width", LINE_WIDTH))
    wings = QPainterPath(b)
    for turn in (2.6, -2.6):
        wings.moveTo(b)
        wings.lineTo(b.x() + head * math.cos(angle + turn), b.y() + head * math.sin(angle + turn))
    p.drawPath(wings)


def paint(p: QPainter, shapes: list[dict]) -> None:
    p.setRenderHint(QPainter.RenderHint.Antialiasing)
    p.setRenderHint(QPainter.RenderHint.TextAntialiasing)
    for s in shapes:
        verb = s["verb"]
        label_at = None
        if verb in ("box", "ellipse"):
            rect = QRectF(*s["rect"])
            p.setPen(_pen(s, LINE_WIDTH))
            p.setBrush(_color(s, 0.12))
            if verb == "box":
                p.drawRoundedRect(rect, 6, 6)
            else:
                p.drawEllipse(rect)
            label_at = QPointF(rect.left(), rect.top() - 30)
        elif verb == "circle":
            c, r = QPointF(*s["at"]), s["r"]
            p.setPen(_pen(s, LINE_WIDTH))
            p.setBrush(_color(s, 0.12))
            p.drawEllipse(c, r, r)
            label_at = QPointF(c.x() - r, c.y() - r - 30)
        elif verb == "line":
            p.setPen(_pen(s, LINE_WIDTH))
            p.drawLine(QPointF(*s["pts"][0]), QPointF(*s["pts"][1]))
        elif verb == "arrow":
            _arrow(p, s)
            label_at = QPointF(s["pts"][0][0] + 8, s["pts"][0][1] - 34)
        elif verb in ("stroke", "pen", "marker"):
            pts = s["pts"]
            if len(pts) > 1:
                path = QPainterPath(QPointF(*pts[0]))
                for pt in pts[1:]:
                    path.lineTo(QPointF(*pt))
                p.setBrush(Qt.BrushStyle.NoBrush)
                marker = verb == "marker"
                p.setPen(_pen(s, MARKER_WIDTH if marker else LINE_WIDTH, 0.45 if marker else 1.0))
                p.drawPath(path)
        elif verb == "step":
            c = QPointF(*s["at"])
            p.setPen(QPen(QColor(255, 255, 255, int(255 * s.get("alpha", 1.0))), 2))
            p.setBrush(_color(s))
            p.drawEllipse(c, BADGE_R, BADGE_R)
            p.setFont(_font(10.5, bold=True))
            p.drawText(
                QRectF(c.x() - BADGE_R, c.y() - BADGE_R, 2 * BADGE_R, 2 * BADGE_R),
                Qt.AlignmentFlag.AlignCenter,
                str(s.get("n", "")),
            )
            label_at = QPointF(c.x() + BADGE_R + 6, c.y() - 13)
        elif verb == "label":
            _pill(p, s, QPointF(*s["at"]), s["text"])
        elif verb == "card":
            _pill(p, s, QPointF(*s["at"]), s["text"], size=11.0, card=True)
        elif verb == "text":
            at = QPointF(*s["at"])
            font = _font(13.0, bold=True)
            halo = QPainterPath()
            halo.addText(at.x(), at.y() + QFontMetricsF(font).ascent(), font, s["text"])
            dark = QColor(0, 0, 0)
            dark.setAlphaF(0.75 * s.get("alpha", 1.0))
            p.setPen(QPen(dark, 4))
            p.setBrush(Qt.BrushStyle.NoBrush)
            p.drawPath(halo)
            p.setPen(Qt.PenStyle.NoPen)
            p.setBrush(_color(s) if "color" in s else QColor(255, 255, 255, int(255 * s.get("alpha", 1.0))))
            p.drawPath(halo)
        if label_at is not None and s.get("text"):
            _pill(p, s, label_at, s["text"])
