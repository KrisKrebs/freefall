"""Draw lines as the brain sends them, and where they land on the screen.

The brain checks and rewrites every draw line before it reaches a client
(`freefall/draw.py`, `format_line`), so this reads that one canonical form:

    box X Y W H ["label"]     circle X Y R ["label"]    ellipse X Y W H ["label"]
    line X1 Y1 X2 Y2          arrow X1 Y1 X2 Y2 ["label"]
    stroke X1 Y1 X2 Y2 ...    pen X Y DX DY ...          marker X Y DX DY ...
    step K X Y ["label"]      label X Y "text"           card X Y "text"
    text X Y "text"           answer [X Y] "markdown"
    erase @id | erase X Y W H clear

followed by options: `@id`, `color=...`, `icon=...`, `width=N`, `speed=N`,
`straight`, `keep`. Coordinates are pixels of the frame the line was planned
on; `Mapping` turns them into points of the screen the overlay covers.

Nothing here needs Qt: the painter draws what `Board.visible` returns.
"""

from __future__ import annotations

import math
import re
from dataclasses import dataclass, field

VERBS = (
    "box", "highlight", "circle", "ellipse", "line", "arrow", "stroke", "step",
    "label", "card", "text", "pen", "marker", "erase", "answer", "clear",
)  # fmt: skip
INK = ("stroke", "pen", "marker")
COLORS = {
    "red": "#ff453a", "orange": "#ff9f0a", "yellow": "#ffd60a", "green": "#30d158",
    "mint": "#63e6e2", "teal": "#40c8e0", "cyan": "#64d2ff", "blue": "#4285ff",
    "indigo": "#5e5ce6", "purple": "#bf5af2", "pink": "#ff375f", "brown": "#ac8e68",
    "gray": "#98989d", "white": "#ffffff", "black": "#1c1c1e",
}  # fmt: skip
DEFAULT_COLOR = "#4285ff"
# A drawing without `keep` fades after this long; text stays a little longer.
FADE_S = 6.0
TEXT_FADE_S = 10.0
FADE_OUT_S = 0.6
DEFAULT_SPEED = 700.0  # ink pace in points per second
MAX_SHAPES = 200

_TOKEN = re.compile(r'"(?:[^"\\]|\\.)*"|[^\s,]+')
_HEX = re.compile(r"#(?:[0-9a-fA-F]{6}|[0-9a-fA-F]{8})")
_ESCAPES = {"n": "\n", "t": "\t", '"': '"', "'": "'", "\\": "\\"}


def unquote(tok: str) -> str:
    s, out, i = tok[1:-1], [], 0
    while i < len(s):
        if s[i] == "\\" and i + 1 < len(s):
            out.append(_ESCAPES.get(s[i + 1], "\\" + s[i + 1]))
            i += 2
        else:
            out.append(s[i])
            i += 1
    return "".join(out)


def color(value: str) -> str:
    """`#RRGGBB` or `#AARRGGBB` (what Qt reads) for a colour name or `#RRGGBB[AA]`."""
    if value in COLORS:
        return COLORS[value]
    if _HEX.fullmatch(value):
        return value if len(value) == 7 else "#" + value[7:9] + value[1:7]
    return DEFAULT_COLOR


def parse(line: str) -> dict | None:
    """One draw line as `{"verb", ...}` in frame pixels, or None when it is
    not a draw line this client shows (an element shape, a cut-off line)."""
    toks = _TOKEN.findall(line.strip())
    if not toks or toks[0].lower() not in VERBS:
        return None
    verb = toks[0].lower()
    d: dict = {"verb": "box" if verb == "highlight" else verb}
    nums: list[float] = []
    for tok in toks[1:]:
        if tok.startswith('"'):
            if len(tok) < 2 or not tok.endswith('"'):
                return None
            d["text"] = unquote(tok)
        elif tok.startswith("@"):
            d["id"] = tok[1:]
        elif tok.startswith("#") and tok[1:].isdigit():
            return None  # on an element: the bridge refuses these
        elif "=" in tok:
            key, _, value = tok.partition("=")
            if key == "color":
                d["color"] = color(value)
            elif key == "width" and value.isdigit():
                d["width"] = int(value)
            elif key == "speed" and value.replace(".", "", 1).isdigit():
                d["speed"] = float(value)
            elif key == "id":
                d["id"] = value
        elif tok in ("keep", "straight"):
            d[tok] = True
        elif tok in COLORS:
            d["color"] = COLORS[tok]
        else:
            try:
                nums.append(float(tok))
            except ValueError:
                return None
    if verb == "step":
        if not nums:
            return None
        d["n"] = int(nums.pop(0))
    want = {
        "box": 4, "highlight": 4, "ellipse": 4, "circle": 3, "line": 4, "arrow": 4,
        "step": 2, "label": 2, "card": 2, "text": 2,
    }  # fmt: skip
    if verb in want:
        if len(nums) != want[verb]:
            return None
        if want[verb] == 4 and verb not in ("line", "arrow"):
            d["rect"] = tuple(nums)
        elif verb in ("line", "arrow"):
            d["pts"] = [(nums[0], nums[1]), (nums[2], nums[3])]
        elif verb == "circle":
            d["at"], d["r"] = (nums[0], nums[1]), nums[2]
        else:
            d["at"] = (nums[0], nums[1])
    elif verb == "stroke":
        if len(nums) < 4 or len(nums) % 2:
            return None
        d["pts"] = list(zip(nums[0::2], nums[1::2]))
    elif verb in ("pen", "marker"):
        if len(nums) < 4 or len(nums) % 2:
            return None
        x, y = nums[0], nums[1]
        pts = [(x, y)]
        for dx, dy in zip(nums[2::2], nums[3::2]):
            x, y = x + dx, y + dy
            pts.append((x, y))
        d["pts"] = pts
    elif verb == "erase":
        if len(nums) == 4:
            d["rect"] = tuple(nums)
        elif nums or "id" not in d:
            return None
    elif verb == "answer":
        if len(nums) == 2:
            d["at"] = (nums[0], nums[1])
        elif nums:
            return None
    elif nums:  # clear
        return None
    if verb in ("label", "card", "text", "answer") and not d.get("text"):
        return None
    return d


@dataclass(frozen=True)
class Mapping:
    """A frame's pixels on the screen: `region` is what the frame shows, in
    global points (x, y, w, h); `size` the frame in pixels; `origin` the
    top-left corner of the screen the overlay covers, in global points."""

    region: tuple[float, float, float, float]
    size: tuple[float, float]
    origin: tuple[float, float] = (0.0, 0.0)

    @property
    def scale(self) -> tuple[float, float]:
        return (self.region[2] / self.size[0], self.region[3] / self.size[1])

    def point(self, p) -> tuple[float, float]:
        sx, sy = self.scale
        return (self.region[0] + p[0] * sx - self.origin[0], self.region[1] + p[1] * sy - self.origin[1])

    def length(self, n: float) -> float:
        return n * (self.scale[0] + self.scale[1]) / 2

    def rect(self, r) -> tuple[float, float, float, float]:
        x, y = self.point((r[0], r[1]))
        return (x, y, r[2] * self.scale[0], r[3] * self.scale[1])


def placed(d: dict, m: Mapping) -> dict:
    """`d` (frame pixels) in overlay points."""
    out = dict(d)
    if "rect" in d:
        out["rect"] = m.rect(d["rect"])
    if "at" in d:
        out["at"] = m.point(d["at"])
    if "r" in d:
        out["r"] = m.length(d["r"])
    if "pts" in d:
        out["pts"] = [m.point(p) for p in d["pts"]]
    return out


def path_length(pts) -> float:
    return sum(math.dist(a, b) for a, b in zip(pts, pts[1:]))


def smooth(pts, steps: int = 8):
    """A freehand path through `pts`: a Catmull-Rom curve, `steps` points per
    stretch. A model writes a dozen points for an outline; drawn as straight
    stretches it is a polygon, through a curve it is a line a hand could draw."""
    pts = [p for i, p in enumerate(pts) if i == 0 or p != pts[i - 1]]
    if len(pts) < 3:
        return pts
    closed = math.dist(pts[0], pts[-1]) < 1.0
    out = [pts[0]]
    for i in range(len(pts) - 1):
        p1, p2 = pts[i], pts[i + 1]
        p0 = pts[i - 1] if i else (pts[-2] if closed else p1)
        p3 = pts[i + 2] if i + 2 < len(pts) else (pts[1] if closed else p2)
        for k in range(1, steps + 1):
            t = k / steps
            out.append(
                tuple(
                    0.5 * (2 * b + (c - a) * t + (2 * a - 5 * b + 4 * c - d) * t * t + (3 * b - a - 3 * c + d) * t**3)
                    for a, b, c, d in zip(p0, p1, p2, p3)
                )
            )
    return out


def path_until(pts, length: float):
    """The start of the path `pts`, `length` points long: ink is drawn at a pace."""
    out = [pts[0]]
    for a, b in zip(pts, pts[1:]):
        step = math.dist(a, b)
        if step >= length:
            t = length / step if step else 0.0
            out.append((a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t))
            return out
        out.append(b)
        length -= step
    return out


@dataclass
class Board:
    """What is on the overlay. `add` takes a parsed line that is already in
    overlay points; `visible` returns the shapes to paint at a given time,
    each with `alpha` (fading) and, for ink, `pts` cut to what is drawn so far."""

    shapes: list[dict] = field(default_factory=list)

    def add(self, d: dict, now: float) -> str | None:
        """Returns the answer card's text when the line is one (the bar shows
        it), else None."""
        verb = d["verb"]
        if verb == "clear":
            self.shapes.clear()
            return None
        if verb == "erase":
            if "id" in d:
                self.shapes = [s for s in self.shapes if s.get("id") != d["id"]]
            else:
                x, y, w, h = d["rect"]
                self.shapes = [s for s in self.shapes if not _inside(s, (x, y, x + w, y + h))]
            return None
        if verb == "answer":
            return d["text"]
        s = dict(d, born=now)
        if verb in INK:
            s["pts"] = smooth(s["pts"])
        if "id" in s:  # a line with the same id replaces the drawing
            self.shapes = [o for o in self.shapes if o.get("id") != s["id"]]
        if not s.get("keep"):
            wait = TEXT_FADE_S if verb in ("label", "card", "text") else FADE_S
            if verb in INK:
                wait += path_length(s["pts"]) / s.get("speed", DEFAULT_SPEED)
            s["until"] = now + wait
        self.shapes.append(s)
        del self.shapes[:-MAX_SHAPES]
        return None

    def flash(self, rect, color_hex: str, ttl_s: float, now: float) -> None:
        """`ink.draw`: the brain marks where it looks (inspect)."""
        self.shapes.append({"verb": "box", "rect": rect, "color": color_hex, "born": now, "until": now + ttl_s})
        del self.shapes[:-MAX_SHAPES]

    def clear(self) -> list[str]:
        """The user wiped the overlay. Returns the ids that were on it."""
        ids = [s["id"] for s in self.shapes if "id" in s]
        self.shapes.clear()
        return ids

    def visible(self, now: float) -> list[dict]:
        self.shapes = [s for s in self.shapes if "until" not in s or now < s["until"]]
        out = []
        for s in self.shapes:
            v = dict(s, alpha=1.0)
            if "until" in s:
                v["alpha"] = max(0.0, min(1.0, (s["until"] - now) / FADE_OUT_S))
            if s["verb"] in INK:
                v["pts"] = path_until(s["pts"], (now - s["born"]) * s.get("speed", DEFAULT_SPEED))
            out.append(v)
        return out

    def animating(self, now: float) -> bool:
        """Whether the next paint differs from this one (ink being drawn, a fade)."""
        return any("until" in s or s["verb"] in INK for s in self.shapes if "until" not in s or now < s["until"])


def _inside(s: dict, box) -> bool:
    if "rect" in s:
        x, y, w, h = s["rect"]
        pts = [(x + w / 2, y + h / 2)]
    elif "pts" in s:
        pts = s["pts"]
    else:
        pts = [s["at"]]
    return all(box[0] <= x <= box[2] and box[1] <= y <= box[3] for x, y in pts)
