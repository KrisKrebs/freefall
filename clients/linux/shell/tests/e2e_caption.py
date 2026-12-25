"""Show one caption on the overlay and grab it while it is written and after:
frames `caption-NN.png` in OUTDIR, one every 120 ms.

    python3 tests/e2e_caption.py OUTDIR "text" [kind]
"""

import sys
from pathlib import Path

from PyQt6.QtCore import QTimer

from freefall_shell.app import build, close

out = Path(sys.argv[1])
app, shell, bar, overlay = build(sys.argv[:1])
bar.show()
shell.set(connected=True, status="Listening")
if len(sys.argv) > 5:  # where Freefall last worked: the words are written next to it
    shell._anchor = (float(sys.argv[4]), float(sys.argv[5]))
shell.say(sys.argv[3] if len(sys.argv) > 3 else "say", sys.argv[2])
shots = []


def shot():
    overlay.grabWindow().save(str(out / f"caption-{len(shots):02d}.png"))
    shots.append(1)
    if len(shots) >= 16:
        app.quit()


timer = QTimer(interval=120, timeout=shot)
timer.start()
code = app.exec()
close(shell)
sys.exit(code)
