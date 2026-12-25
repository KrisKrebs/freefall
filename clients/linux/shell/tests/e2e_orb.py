"""Show the orb in each of its states and grab it: `orb-<state>.png` in OUTDIR.

    python3 tests/e2e_orb.py OUTDIR
"""

import json
import sys
from pathlib import Path

from PyQt6.QtCore import QTimer

from freefall_shell.app import build, close

out = Path(sys.argv[1])
app, shell, bar, overlay = build(sys.argv[:1])
bar.show()
content = bar.contentItem().childItems()[0]
shell.values["provider"] = "anthropic:claude-opus-5-6"  # the key: its credit is shown
shell.ledger.roll()
shell.ledger.set_left(187.4)
steps = [
    ("off", lambda: shell.set(connected=False, status="Connecting")),
    ("idle", lambda: shell.set(connected=True, status="Listening")),
    ("working", lambda: shell.set(active=True, status="Working", title="Zeichne einen Drachen, der Feuer spuckt")),
    ("talking", lambda: shell.set(active=False, talking=True, level=0.6)),
    ("panel", lambda: (shell.set(talking=False, status="Listening"), content.setProperty("open", True))),
    ("history", lambda: (shell.say("you", "Zeichne einen Drachen"), shell.say("say", "Ein grüner Drache."), shell.toggle())),
    ("gear", lambda: (shell.toggle(), content.setProperty("gear", True))),
    ("plan", lambda: (shell.values.update(provider="chatgpt:gpt-6.2-sol"), shell.changed.emit())),
]
sizes = {}


def step():
    if steps:
        name, do = steps[0]
        if name in sizes:  # set last time: grab it now
            bar.grabWindow().save(str(out / f"orb-{name}.png"))
            sizes[name] = [bar.width(), bar.height()]
            steps.pop(0)
            return step()
        do()
        sizes[name] = None
        return
    print(json.dumps(sizes))
    app.quit()


timer = QTimer(interval=450, timeout=step)
timer.start()
code = app.exec()
close(shell)
sys.exit(code)
