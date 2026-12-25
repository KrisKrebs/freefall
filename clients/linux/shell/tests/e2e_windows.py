"""Open the bar and the overlay on the current display without a brain or a
client, draw a few shapes, and say what the windows are. A check that the
windows load on this desktop (layer shell on Wayland, plain on X11).

    python3 tests/e2e_windows.py OUTDIR
"""

import json
import sys
import time
from pathlib import Path

from PyQt6.QtCore import QTimer
from PyQt6.QtGui import QGuiApplication

from freefall_shell import drawlines as dl
from freefall_shell.app import build, close

out = Path(sys.argv[1])
app, shell, bar, overlay = build(sys.argv[:1])
bar.show()
shell.say("note", "The bar and the overlay are up.")
shell.say("say", sys.argv[2] if len(sys.argv) > 2 else "This is said over the screen, above the bar, and leaves again.")
shell.set(connected=True, status="Listening")
for line in ['box 100 100 300 120 "a box" keep', 'step 1 500 300 "first" keep', 'arrow 600 500 300 250 "go" keep']:
    shell.board.add(dl.parse(line), time.monotonic())
shell.repaint()


def report():
    bar.grabWindow().save(str(out / "bar.png"))
    overlay.grabWindow().save(str(out / "overlay.png"))
    screen = overlay.screen().geometry()
    print(json.dumps({
        "platform": QGuiApplication.platformName(),
        "bar": [bar.width(), bar.height(), bar.isVisible()],
        "overlay": [overlay.width(), overlay.height(), overlay.isVisible()],
        "screen": [screen.width(), screen.height()],
        "overlay_qml": Path(shell.engine.rootObjects()[0].property("title") or "").name,
    }))
    app.quit()


QTimer.singleShot(1500, report)
code = app.exec()
close(shell)
sys.exit(code)
