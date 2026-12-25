"""The Freefall bar for Linux: a tray icon, a bar to type or talk to, an
overlay the brain draws on.

The bar is a thin shell over two processes it starts and stops:

- the brain (`freefall serve`), with a fresh owner token, so it serves this
  shell only and honours its consent for Drive mode;
- the bridge (`freefall-linux app`), one long session per mode; they talk in
  JSON lines (`freefall_client_core::app`).

It adds nothing to what leaves the computer: the bridge asks for the user's
consent before the first frame and this shell shows that question as it is.
"""

from __future__ import annotations

import json
import locale
import os
import re
import secrets
import shutil
import socket
import subprocess
import sys
import time
from pathlib import Path

from PyQt6.QtCore import QCoreApplication, QEvent, QObject, QProcess, QProcessEnvironment, QTimer, QUrl, pyqtProperty, pyqtSignal, pyqtSlot
from PyQt6.QtGui import QAction, QActionGroup, QColor, QGuiApplication, QIcon, QPainter, QPixmap
from PyQt6.QtQml import QQmlApplicationEngine, qmlRegisterType
from PyQt6.QtQuick import QQuickPaintedItem
from PyQt6.QtWidgets import QApplication, QInputDialog, QMenu, QSystemTrayIcon

from . import drawlines, settings
from .painter import paint

QML = Path(__file__).parent / "qml"
MAX_ENTRIES = 200
# What is said over the screen: the answer, an error, and a spoken request.
CAPTION_KINDS = ("say", "answer", "error", "you")
CAPTION_CHARS = 600
CAPTION_FADE_MS = 600


def caption_text(text: str) -> str:
    """The words of an answer as one plain paragraph: the caption is written
    word by word, so Markdown marks (#, **, `, list dashes) are left out."""
    lines = [re.sub(r"^\s*(#{1,6}|[-*+]|\d+[.)])\s+", "", line).strip() for line in text.splitlines()]
    return re.sub(r"\s+", " ", re.sub(r"[*_`]{1,3}", "", " ".join(line for line in lines if line))).strip()


def caption_ms(kind: str, text: str) -> int:
    """How long a caption stays: time to read it, between 2.5 and 16 s."""
    if kind == "you":
        return 2500
    return int(min(16.0, max(3.5, 2.0 + len(text) / 14)) * 1000)
BRAIN_START_S = 40

GERMAN = {
    "What should I do?": "Was soll ich tun?",
    "Stop": "Stopp",
    "Hold to talk": "Halten zum Sprechen",
    "Yes": "Ja",
    "No": "Nein",
    "Accept": "Einverstanden",
    "Decline": "Ablehnen",
    "Starting": "Starte",
    "Starting the brain": "Starte den Planer",
    "Connecting": "Verbinde",
    "Listening": "Bereit",
    "Thinking": "Denkt nach",
    "Working": "Arbeitet",
    "Paused": "Pausiert",
    "Waiting for you": "Wartet auf dich",
    "Recording": "Nimmt auf",
    "Stopped": "Gestoppt",
    "Not running": "Läuft nicht",
    "Dry run": "Trockenlauf",
    "Guide": "Zeigen",
    "One app": "Eine App",
    "Drive": "Steuern",
    "Show bar": "Leiste zeigen",
    "Hide bar": "Leiste verstecken",
    "Mode": "Modus",
    "Model": "Modell",
    "Brain default": "Vorgabe des Planers",
    "Read answers aloud": "Antworten vorlesen",
    "Microphone": "Mikrofon",
    "Desktop default": "Vorgabe des Desktops",
    "Clear drawings": "Zeichnungen löschen",
    "Restart": "Neu starten",
    "Quit": "Beenden",
    "App for One app mode": "App für den Modus Eine App",
    "Name of the app (as in its window title bar or process):": "Name der App (wie in der Titelleiste oder der Prozess):",
    "Drive mode moves your real pointer and types on your real keyboard, in every app. "
    "Stop it at any time with the Stop button or the stop shortcut. Allow it for this run?": "Im Modus Steuern "
    "bewegt Freefall deine echte Maus und tippt auf deiner echten Tastatur, in jeder App. Du stoppst es jederzeit "
    "mit dem Stopp-Knopf oder dem Stopp-Kürzel. Für diesen Lauf erlauben?",
    "The agent wants to:": "Der Agent möchte:",
    "Connected": "Verbunden",
    "mode": "Modus",
    "talk": "sprechen",
    "The brain did not start": "Der Planer ist nicht gestartet",
    "freefall-linux was not found": "freefall-linux wurde nicht gefunden",
    "No brain to start was found": "Kein Planer zum Starten gefunden",
    "failed": "fehlgeschlagen",
    "The session ended": "Die Sitzung ist beendet",
}


def german() -> bool:
    lang = os.environ.get("LC_ALL") or os.environ.get("LC_MESSAGES") or os.environ.get("LANG") or ""
    return lang.lower().startswith("de") or (locale.getlocale()[0] or "").lower().startswith("de")


def free_port(preferred: int) -> int:
    for port in (preferred, 0):
        with socket.socket() as s:
            try:
                s.bind(("127.0.0.1", port))
                return s.getsockname()[1]
            except OSError:
                continue
    return preferred


class InkCanvas(QQuickPaintedItem):
    """The overlay's surface: paints what the shell hands it."""

    def __init__(self, parent=None):
        super().__init__(parent)
        self.shapes: list[dict] = []

    def paint(self, painter: QPainter) -> None:
        paint(painter, self.shapes)


class Shell(QObject):
    changed = pyqtSignal()
    entriesChanged = pyqtSignal()
    levelChanged = pyqtSignal()
    captionChanged = pyqtSignal()

    def __init__(self, values: dict, overlay_window=None):
        super().__init__()
        self.values = values
        self.de = german()
        self._status = "Starting"
        self._title = ""  # the request being worked on (the pill under the orb)
        self._active = self._talking = self._stopped = self._connected = False
        self._level = 0.0
        self._entries: list[dict] = []
        self._question: dict = {}
        self._talk_keys = ""
        self._expanded = False
        self._provider = ""
        self.drive_ok = False
        self.back = "dry-run"  # the mode to return to when Drive is declined
        self.quitting = False
        self.brain: QProcess | None = None
        self.bridge: QProcess | None = None
        self.brain_url = values["brain"]
        self.token = ""
        self.buffer = b""
        self.frames: dict[int, drawlines.Mapping] = {}
        self.board = drawlines.Board()
        self.overlay = overlay_window
        self.canvas: InkCanvas | None = None
        self.tick = QTimer(self, interval=33, timeout=self.repaint)
        # What is said flies by over the screen and leaves (Caption.qml).
        self._caption = ("", "")
        self._bar_height = 62
        self._typed = ""
        self._task = None
        self.caption_over = QTimer(self, singleShot=True, timeout=self.clear_caption)
        self.caption_gone = QTimer(self, singleShot=True, interval=CAPTION_FADE_MS, timeout=self.repaint)
        self.brain_deadline = QTimer(self, singleShot=True, timeout=self.brain_late)

    # ------------------------------------------------------------ for QML

    @pyqtSlot(str, result=str)
    def t(self, text: str) -> str:
        return GERMAN.get(text, text) if self.de else text

    @pyqtProperty(str, notify=changed)
    def status(self) -> str:
        if self._talking:
            return self.t("Recording")
        if self._stopped:
            return self.t("Stopped")
        return self.t(self._status)

    @pyqtProperty(str, notify=changed)
    def title(self) -> str:
        """What is being worked on, for the pill under the orb."""
        return self._title if self._active else ""

    @pyqtProperty(bool, notify=changed)
    def active(self) -> bool:
        return self._active

    @pyqtProperty(bool, notify=changed)
    def talking(self) -> bool:
        return self._talking

    @pyqtProperty(bool, notify=changed)
    def connected(self) -> bool:
        return self._connected

    @pyqtProperty(bool, notify=changed)
    def expanded(self) -> bool:
        return self._expanded

    @pyqtProperty(str, notify=changed)
    def mode(self) -> str:
        return self.values["mode"]

    @pyqtProperty(str, notify=changed)
    def modeLabel(self) -> str:
        return self.t({"dry-run": "Dry run", "guide": "Guide", "background": "One app", "drive": "Drive"}[self.mode])

    @pyqtProperty(str, notify=changed)
    def talkKeys(self) -> str:
        return self._talk_keys

    @pyqtProperty("QVariantMap", notify=changed)
    def question(self) -> dict:
        return self._question

    @pyqtProperty("QVariantList", notify=entriesChanged)
    def entries(self) -> list:
        return self._entries

    @pyqtProperty(str, notify=captionChanged)
    def caption(self) -> str:
        return self._caption[1]

    @pyqtProperty(str, notify=captionChanged)
    def captionKind(self) -> str:
        return self._caption[0]

    @pyqtProperty(int, notify=captionChanged)
    def barHeight(self) -> int:
        return self._bar_height

    @pyqtSlot(int)
    def barResized(self, height: int) -> None:
        if height > 0 and height != self._bar_height:
            self._bar_height = height
            self.captionChanged.emit()

    @pyqtProperty(float, notify=levelChanged)
    def level(self) -> float:
        return self._level

    @pyqtSlot(str)
    def submit(self, text: str) -> None:
        text = text.strip()
        if text and self._connected:
            self._typed = text
            self.set(title=text)
            self.say("you", text)
            self.send({"op": "text", "text": text})

    @pyqtSlot(bool)
    def talk(self, on: bool) -> None:
        if self._connected:
            self.send({"op": "talk", "on": on})

    @pyqtSlot()
    def stop(self) -> None:
        self.send({"op": "stop"})

    @pyqtSlot(bool)
    def answer(self, yes: bool) -> None:
        q, self._question = self._question, {}
        kind = q.get("kind")
        if kind == "consent":
            self.send({"op": "consent", "accept": yes})
        elif kind == "confirm":
            self.send({"op": "confirm", "id": q["id"], "approved": yes})
        elif kind == "drive":
            self.drive_ok = yes
            if not yes:
                self.values["mode"] = q.get("back", "dry-run")
                settings.save(self.values)
            self.changed.emit()
            self.restart_bridge()
            return
        self.changed.emit()

    @pyqtSlot()
    def toggle(self) -> None:
        self.set(expanded=not self._expanded)

    @pyqtSlot()
    def switchMode(self) -> None:
        """The mode button of the bar: between showing (Guide) and doing
        (Drive, which asks first). The other modes are in the tray menu."""
        self.set_mode("guide" if self.mode == "drive" else "drive")

    @pyqtSlot()
    def clearDrawings(self) -> None:
        ids = self.board.clear()
        self.repaint()
        if self._connected:
            self.send({"op": "send", "type": "draw.event", "data": {"kind": "cleared", "ids": ids[:32], "by": "user"}})

    # ------------------------------------------------------------ state

    def set(self, **state) -> None:
        dirty = False
        for name, value in state.items():
            if getattr(self, "_" + name) != value:
                setattr(self, "_" + name, value)
                dirty = True
        if dirty:
            self.changed.emit()

    def say(self, kind: str, text: str) -> None:
        if not text:
            return
        last = self._entries[-1] if self._entries else None
        if last and last["kind"] == kind and last["text"] == text:
            return
        self._entries = (self._entries + [{"kind": kind, "text": text}])[-MAX_ENTRIES:]
        self.entriesChanged.emit()
        if kind in CAPTION_KINDS and not (kind == "you" and text == self._typed):
            self.show_caption(kind, text)

    def show_caption(self, kind: str, text: str) -> None:
        """Write it onto the screen for as long as it takes to read."""
        text = caption_text(text)
        if len(text) > CAPTION_CHARS:
            text = text[: CAPTION_CHARS - 1].rstrip() + "\u2026"
        self._caption = (kind, text)
        self.caption_gone.stop()
        self.caption_over.start(caption_ms(kind, text))
        self.captionChanged.emit()
        self.repaint()

    def clear_caption(self) -> None:
        if self._caption[1]:
            self._caption = (self._caption[0], "")
            self.captionChanged.emit()
            self.caption_gone.start()  # the overlay stays up while it fades

    def set_mode(self, mode: str, parent=None) -> None:
        back = self.values["mode"]
        if mode == "background":
            name, ok = QInputDialog.getText(
                parent,
                self.t("App for One app mode"),
                self.t("Name of the app (as in its window title bar or process):"),
                text=self.values.get("private", ""),
            )
            if not ok or not name.strip():
                return
            self.values["private"] = name.strip()
        self.values["mode"] = mode
        self.back = back if back != "drive" else "dry-run"
        settings.save(self.values)
        self.restart_bridge()

    def ask_to_drive(self) -> None:
        """Drive mode starts only after the user's yes, once per run of the bar."""
        self._question = {
            "kind": "drive",
            "back": self.back,
            "text": self.t(
                "Drive mode moves your real pointer and types on your real keyboard, in every app. "
                "Stop it at any time with the Stop button or the stop shortcut. Allow it for this run?"
            ),
        }
        self.set(status="Waiting for you")
        self.changed.emit()

    def set_mic(self, source: str) -> None:
        self.values["mic"] = source
        settings.save(self.values)
        self.restart_bridge()

    def set_provider(self, provider: str) -> None:
        self.values["provider"] = provider
        settings.save(self.values)
        self.restart()

    # ------------------------------------------------------------ processes

    def environment(self, extra: dict[str, str]) -> QProcessEnvironment:
        env = QProcessEnvironment.systemEnvironment()
        for name, value in extra.items():
            env.insert(name, value)
        return env

    def start(self) -> None:
        self.set(status="Starting the brain", connected=False)
        if self.values["brain"]:  # a brain the user runs themselves
            self.brain_url = self.values["brain"]
            self.token = os.environ.get("FREEFALL_OWNER_TOKEN", "")
            self.start_bridge()
            return
        command = settings.brain_command()
        if not command:
            self.fail(self.t("No brain to start was found"))
            return
        port = free_port(self.values["port"])
        self.brain_url = f"ws://127.0.0.1:{port}/v1/session"
        self.token = secrets.token_hex(32)
        self.brain = QProcess(self)
        self.brain.setProcessChannelMode(QProcess.ProcessChannelMode.MergedChannels)
        keys = {k: v for k, v in settings.read_keys().items() if k not in os.environ}
        self.brain.setProcessEnvironment(self.environment(keys | settings.brain_env(self.values) | {"FREEFALL_OWNER_TOKEN": self.token}))
        self.brain.readyReadStandardOutput.connect(self.brain_output)
        self.brain.finished.connect(self.brain_finished)
        self.brain.start(command[0], command[1:] + settings.brain_args(self.values, port))
        self.brain_deadline.start(BRAIN_START_S * 1000)

    def brain_output(self) -> None:
        text = bytes(self.brain.readAllStandardOutput()).decode(errors="replace")
        if self.brain_deadline.isActive() and "listening" in text:
            self.brain_deadline.stop()
            self.start_bridge()
        for line in text.splitlines():
            if "error" in line.lower() and "brain python" not in line:
                self.say("note", line.strip()[:300])

    def brain_late(self) -> None:
        self.fail(self.t("The brain did not start"))

    def brain_finished(self) -> None:
        if not self.quitting and self.sender() is self.brain:
            self.brain_deadline.stop()
            self.fail(self.t("The brain did not start") if not self._connected else self.t("The session ended"))

    def start_bridge(self) -> None:
        client = settings.client_binary()
        if not client:
            self.fail(self.t("freefall-linux was not found"))
            return
        if self.values["mode"] == "drive" and not self.drive_ok:
            self.ask_to_drive()
            return
        self.set(status="Connecting", connected=False, active=False, talking=False, stopped=False)
        self.buffer = b""
        self.frames.clear()
        self.bridge = QProcess(self)
        owner = {"FREEFALL_OWNER_TOKEN": self.token, "FREEFALL_OWNER_BRAIN": self.brain_url} if self.token else {}
        self.bridge.setProcessEnvironment(self.environment(owner))
        self.bridge.readyReadStandardOutput.connect(self.bridge_output)
        self.bridge.finished.connect(self.bridge_finished)
        draw = self.overlay is not None
        self.bridge.start(client, settings.client_args(self.values, self.brain_url, self.drive_ok, draw))

    def stop_bridge(self) -> None:
        bridge, self.bridge = self.bridge, None
        if bridge is None:
            return
        bridge.finished.disconnect(self.bridge_finished)
        if bridge.state() != QProcess.ProcessState.NotRunning:
            bridge.write(b'{"op":"quit"}\n')
            bridge.closeWriteChannel()
            if not bridge.waitForFinished(1500):
                bridge.kill()
                bridge.waitForFinished(1000)
        bridge.deleteLater()
        self.set(connected=False, active=False, talking=False)

    def restart_bridge(self) -> None:
        self.stop_bridge()
        self._question = {}
        self.changed.emit()
        self.start_bridge()

    def stop_brain(self) -> None:
        brain, self.brain = self.brain, None
        self.brain_deadline.stop()
        if brain is None:
            return
        brain.finished.disconnect(self.brain_finished)
        if brain.state() != QProcess.ProcessState.NotRunning:
            brain.terminate()
            if not brain.waitForFinished(2500):
                brain.kill()
                brain.waitForFinished(1000)
        brain.deleteLater()

    def restart(self) -> None:
        self.stop_bridge()
        self.stop_brain()
        self.start()

    def shutdown(self) -> None:
        self.quitting = True
        self.stop_bridge()
        self.stop_brain()

    def fail(self, why: str) -> None:
        self.say("error", why)
        self.set(status="Not running", connected=False, active=False, talking=False, expanded=True)

    def send(self, control: dict) -> None:
        if self.bridge is not None and self.bridge.state() == QProcess.ProcessState.Running:
            self.bridge.write(json.dumps(control).encode() + b"\n")

    def bridge_output(self) -> None:
        if self.sender() is not self.bridge:
            return
        self.buffer += bytes(self.bridge.readAllStandardOutput())
        *lines, self.buffer = self.buffer.split(b"\n")
        for line in lines:
            try:
                event = json.loads(line)
            except ValueError:
                continue
            if isinstance(event, dict):
                self.on_event(event)

    def bridge_finished(self) -> None:
        if self.sender() is self.bridge and not self.quitting:
            err = bytes(self.bridge.readAllStandardError()).decode(errors="replace").strip()
            self.bridge = None
            self.fail(err.splitlines()[-1][:300] if err else self.t("The session ended"))

    # ------------------------------------------------------------ events

    def on_event(self, e: dict) -> None:
        kind = e.get("ev")
        if kind == "ready":
            self._provider = e.get("provider") or ""
            mode = self.t({"dry-run": "Dry run", "guide": "Guide", "background": "One app", "drive": "Drive"}[e["mode"]])
            self.say("note", f"{self.t('Connected')}: {self._provider}, {self.t('mode')} {mode}")
            if e["mode"] != self.values["mode"]:  # no app named, or no yes to Drive
                self.values["mode"] = e["mode"]
            self.set(connected=True, status="Listening")
            self.changed.emit()
        elif kind == "consent":
            self._question = {"kind": "consent", "text": e["question"].split(" Press Enter")[0]}
            self.changed.emit()
        elif kind == "confirm":
            self._question = {
                "kind": "confirm",
                "id": e["id"],
                "text": f"{self.t('The agent wants to:')} {e['summary']}",
            }
            self.changed.emit()
        elif kind == "talk_key":
            self.set(talk_keys=e["keys"])
        elif kind == "state":
            if not e["talking"] and self._level:
                self._level = 0.0
                self.levelChanged.emit()
            if not e["active"] and self._question.get("kind") == "confirm":
                self._question = {}  # the request ended: nothing left to answer
            self.set(active=e["active"], talking=e["talking"], stopped=e["stopped"])
            self.changed.emit()
        elif kind == "mic":
            self._level = min(1.0, float(e["level"]) * 4)
            self.levelChanged.emit()
        elif kind == "frame":
            self.frames[e["seq"]] = drawlines.Mapping(tuple(e["region"]), tuple(e["size"]), self.overlay_origin())
            for old in sorted(self.frames)[:-16]:
                del self.frames[old]
        elif kind == "result":
            if not e["ok"]:
                self.say("note", f"{e['cmd_id']} {self.t('failed')}: {e.get('error')}")
        elif kind == "brain":
            self.on_brain(e["type"], e.get("data") or {})
        elif kind == "log":
            if not e["text"].startswith(("confirm ", "consent: accepted")):
                self.say("note", e["text"])
        elif kind == "fatal":
            self.say("error", e["error"])

    def on_brain(self, kind: str, d: dict) -> None:
        if kind == "computer.label.updated":
            self.set(status=d.get("label", ""))
        elif kind == "say":
            self.say("say", d.get("text", ""))
            self.speak(d.get("text", ""))
        elif kind == "error":
            self.say("error", d.get("message") or d.get("code") or "error")
        elif kind == "task.updated":
            # A spoken request: show what was understood. A typed one is known.
            fresh = d.get("task_id") != self._task
            if fresh and d.get("origin") == "user" and d.get("state") == "active" and d.get("title"):
                self._task = d.get("task_id")
                self.set(title=d["title"])
                if d["title"] != self._typed:
                    self.say("you", d["title"])
        elif kind == "ink.draw":
            self.flash(d)
        elif kind == "computer.commands":
            for cmd in d.get("cmds", []):
                self.on_command(cmd)

    def on_command(self, cmd: dict) -> None:
        line = cmd.get("line", "")
        verb = line.split(" ", 1)[0].lower()
        if verb in drawlines.VERBS:
            mapping = self.frames.get(cmd.get("frame_seq") or cmd.get("seq"))
            parsed = drawlines.parse(line)
            if parsed is None or (mapping is None and parsed["verb"] not in ("clear", "erase", "answer")):
                return
            answer = self.board.add(drawlines.placed(parsed, mapping) if mapping else parsed, time.monotonic())
            if answer:
                self.say("answer", answer)
            self.repaint()
        elif verb == "done":
            self.say("say", drawlines.unquote(line[4:].strip()) if '"' in line else "")
        elif verb not in ("say", "task", "note", "wait", "inspect"):
            self.say("cmd", line)

    def flash(self, d: dict) -> None:
        params = d.get("params") or {}
        mapping = self.frames.get(max(self.frames)) if self.frames else None
        if d.get("shape") != "rect" or mapping is None or not all(k in params for k in "xywh"):
            return
        rect = mapping.rect((params["x"], params["y"], params["w"], params["h"]))
        self.board.flash(rect, drawlines.color(d.get("color", "")), d.get("ttl_ms", 1200) / 1000, time.monotonic())
        self.repaint()

    def speak(self, text: str) -> None:
        if self.values.get("speak") and text and shutil.which("spd-say"):
            QProcess.startDetached("spd-say", ["-l", "de" if self.de else "en", "--", text[:600]])

    # ------------------------------------------------------------ overlay

    def overlay_origin(self) -> tuple[float, float]:
        if self.overlay is None or self.overlay.screen() is None:
            return (0.0, 0.0)
        g = self.overlay.screen().geometry()
        return (float(g.x()), float(g.y()))

    def repaint(self) -> None:
        if self.overlay is None:
            return
        if self.canvas is None:
            self.canvas = self.overlay.findChild(InkCanvas, "ink")
        now = time.monotonic()
        shapes = self.board.visible(now)
        self.canvas.shapes = shapes
        self.canvas.update()
        wanted = bool(shapes) or bool(self._caption[1]) or self.caption_gone.isActive()
        if wanted and not self.overlay.isVisible():
            self.overlay.show()
        elif not wanted and self.overlay.isVisible():
            self.overlay.hide()
        if self.board.animating(now):
            if not self.tick.isActive():
                self.tick.start()
        else:
            self.tick.stop()


def tray_icon(active: bool = False) -> QIcon:
    pix = QPixmap(64, 64)
    pix.fill(QColor(0, 0, 0, 0))
    p = QPainter(pix)
    p.setRenderHint(QPainter.RenderHint.Antialiasing)
    p.setPen(QColor(0, 0, 0, 0))
    p.setBrush(QColor("#30d158" if active else "#4285ff"))
    p.drawEllipse(6, 6, 52, 52)
    p.setBrush(QColor(255, 255, 255))
    p.drawEllipse(24, 24, 16, 16)
    p.end()
    return QIcon(pix)


def microphones() -> list[tuple[str, str]]:
    """The sound sources of the desktop as (PipeWire name, description),
    without the monitors of outputs."""
    try:
        out = subprocess.run(["pactl", "-f", "json", "list", "sources"], capture_output=True, text=True, timeout=3)
        sources = json.loads(out.stdout)
    except (OSError, ValueError, subprocess.TimeoutExpired):
        return []
    return [
        (s["name"], s.get("description") or s["name"])
        for s in sources
        if isinstance(s, dict) and s.get("name") and not s["name"].endswith(".monitor")
    ]


def build_tray(app: QApplication, shell: Shell, bar) -> QSystemTrayIcon:
    tray = QSystemTrayIcon(tray_icon(), app)
    menu = QMenu()
    show = QAction(shell.t("Hide bar"), menu)

    def toggle_bar() -> None:
        bar.setVisible(not bar.isVisible())
        show.setText(shell.t("Hide bar" if bar.isVisible() else "Show bar"))

    show.triggered.connect(toggle_bar)
    menu.addAction(show)
    modes = menu.addMenu(shell.t("Mode"))
    group = QActionGroup(modes)
    mode_actions = {}
    for mode, label in (("dry-run", "Dry run"), ("guide", "Guide"), ("background", "One app"), ("drive", "Drive")):
        action = QAction(shell.t(label), modes, checkable=True)
        action.triggered.connect(lambda _=False, m=mode: shell.set_mode(m))
        group.addAction(action)
        modes.addAction(action)
        mode_actions[mode] = action
    models = menu.addMenu(shell.t("Model"))
    model_group = QActionGroup(models)
    for provider in [""] + [p for p in shell.values["providers"] if isinstance(p, str)]:
        action = QAction(provider or shell.t("Brain default"), models, checkable=True)
        action.setChecked(provider == shell.values["provider"])
        action.triggered.connect(lambda _=False, p=provider: shell.set_provider(p))
        model_group.addAction(action)
        models.addAction(action)
    mics = menu.addMenu(shell.t("Microphone"))
    mic_group = QActionGroup(mics)
    for source, label in [("", shell.t("Desktop default"))] + microphones():
        action = QAction(label, mics, checkable=True)
        action.setChecked(source == shell.values["mic"])
        action.triggered.connect(lambda _=False, s=source: shell.set_mic(s))
        mic_group.addAction(action)
        mics.addAction(action)
    speak = QAction(shell.t("Read answers aloud"), menu, checkable=True)
    speak.setChecked(bool(shell.values["speak"]))

    def set_speak(on: bool) -> None:
        shell.values["speak"] = on
        settings.save(shell.values)

    speak.toggled.connect(set_speak)
    menu.addAction(speak)
    menu.addAction(shell.t("Clear drawings"), shell.clearDrawings)
    menu.addAction(shell.t("Stop"), shell.stop)
    menu.addAction(shell.t("Restart"), shell.restart)
    menu.addSeparator()
    menu.addAction(shell.t("Quit"), app.quit)

    def refresh() -> None:
        mode_actions[shell.mode].setChecked(True)
        tray.setIcon(tray_icon(shell.active))
        tray.setToolTip(f"Freefall - {shell.status} ({shell.modeLabel})")

    shell.changed.connect(refresh)
    refresh()
    tray.setContextMenu(menu)
    tray.activated.connect(
        lambda reason: toggle_bar() if reason == QSystemTrayIcon.ActivationReason.Trigger else None
    )
    tray.menu = menu  # keep it alive
    tray.show()
    return tray


def layer_shell() -> bool:
    """Whether windows can be layer-shell surfaces (above other windows, at a
    fixed place): a Wayland session with the KDE layer-shell QML module."""
    if QGuiApplication.platformName() != "wayland" or os.environ.get("FREEFALL_SHELL_PLAIN") == "1":
        return False
    return any(
        (Path(base) / "org" / "kde" / "layershell" / "qmldir").is_file()
        for base in QQmlApplicationEngine().importPathList()
    )


def build(argv: list[str]):
    """The application with its bar, overlay and tray icon, not yet started."""
    app = QApplication(argv)
    app.setApplicationName("freefall")
    app.setDesktopFileName("site.freefall.Freefall")
    app.setQuitOnLastWindowClosed(False)
    qmlRegisterType(InkCanvas, "Freefall", 1, 0, "InkCanvas")
    values = settings.load()
    kind = "Layer" if layer_shell() else "Plain"
    engine = QQmlApplicationEngine()
    shell = Shell(values)
    engine.rootContext().setContextProperty("shell", shell)
    for name in (f"Overlay{kind}.qml", f"Bar{kind}.qml"):
        engine.load(QUrl.fromLocalFile(str(QML / name)))
    roots = engine.rootObjects()
    if len(roots) != 2:
        raise SystemExit("freefall-shell: the bar could not be loaded (QML error above)")
    overlay, bar = roots
    shell.overlay = overlay
    shell.engine = engine  # keep the windows alive
    shell.tray = build_tray(app, shell, bar) if QSystemTrayIcon.isSystemTrayAvailable() else None
    app.aboutToQuit.connect(shell.shutdown)
    return app, shell, bar, overlay


def main(argv: list[str] | None = None) -> int:
    app, shell, bar, _overlay = build(list(sys.argv if argv is None else argv))
    bar.show()
    shell.start()
    code = app.exec()
    close(shell)
    return code


def close(shell: Shell) -> None:
    """Take the windows down before the shell they read from."""
    engine, shell.engine = shell.engine, None
    shell.overlay = shell.canvas = None
    for window in engine.rootObjects():
        window.close()
        window.deleteLater()
    engine.deleteLater()
    QCoreApplication.sendPostedEvents(None, QEvent.Type.DeferredDelete)
