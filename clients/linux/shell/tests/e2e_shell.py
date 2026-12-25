"""Run the whole bar once: start it, type a request, wait for the answer,
save pictures of the bar and the overlay. For a display to test on (Xvfb, a
nested compositor), not for the unit test run.

    python3 tests/e2e_shell.py OUTDIR "request" [seconds]
"""

import json
import sys
import time
from pathlib import Path

from PyQt6.QtCore import QTimer

from freefall_shell.app import build, close

out, text = Path(sys.argv[1]), sys.argv[2]
limit = float(sys.argv[3]) if len(sys.argv) > 3 else 40.0
app, shell, bar, overlay = build(sys.argv[:1])
bar.show()
shell.start()
t0 = time.monotonic()
state = {"sent": False, "was_active": False, "drawn": False, "done_at": None}


def step():
    now = time.monotonic() - t0
    if shell.question:
        if shell.question.get("kind") == "handoff":  # the request runs again, in Drive
            state.update(was_active=False, done_at=None, handoff=True)
        shell.answer(True)
    if shell.connected and not state["sent"] and not shell.question:
        state["sent"] = True
        shell.submit(text)
    state["was_active"] |= shell.active
    if shell.board.shapes and not state["drawn"]:
        state["drawn"] = True
        shell.repaint()
        QTimer.singleShot(400, lambda: overlay.grabWindow().save(str(out / "overlay.png")))
    finished = state["sent"] and state["was_active"] and not shell.active and not shell._resume and shell.connected
    if finished and state["done_at"] is None:
        state["done_at"] = now
    if (state["done_at"] is not None and now > state["done_at"] + 3.0) or now > limit or shell.status in ("Not running", "Läuft nicht"):
        bar.grabWindow().save(str(out / "bar.png"))
        if state["drawn"]:  # the finished drawing, after the ink has run out
            overlay.grabWindow().save(str(out / "overlay-end.png"))
        print(json.dumps({
            "seconds": round(now, 1), "status": shell.status, "connected": shell.connected,
            "talk_keys": shell.talkKeys, "shapes": len(shell.board.shapes), "drew": state["drawn"],
            "overlay_visible": overlay.isVisible(), "handoff": state.get("handoff", False), "mode": shell.mode, "bar": [bar.width(), bar.height()],
            "entries": shell.entries,
        }, ensure_ascii=False, indent=1))
        app.quit()


timer = QTimer(interval=150, timeout=step)
timer.start()
code = app.exec()
close(shell)
sys.exit(code)
