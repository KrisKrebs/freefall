"""The tokens of one hosted model call, for whoever counts them.

A provider records what a call used when the reply is complete. With
FREEFALL_USAGE_FILE set (the app that started this brain sets it), each call
is one JSON line in that file: provider, model and the two token counts,
nothing of what was asked or answered. The app reads the lines to show what
a key has spent. The protocol to the clients is untouched.
"""

from __future__ import annotations

import json
import os
import time
from collections.abc import Callable

Listener = Callable[[str, str, int, int], None]
_listeners: list[Listener] = []


def listen(fn: Listener) -> Listener:
    _listeners.append(fn)
    return fn


def unlisten(fn: Listener) -> None:
    if fn in _listeners:
        _listeners.remove(fn)


def record(provider: str, model: str, input_tokens: int | None, output_tokens: int | None) -> None:
    if not (input_tokens or output_tokens):
        return
    counts = (provider, model, int(input_tokens or 0), int(output_tokens or 0))
    path = os.environ.get("FREEFALL_USAGE_FILE")
    if path:
        line = dict(zip(("provider", "model", "input_tokens", "output_tokens"), counts), t=round(time.time(), 1))
        try:
            fd = os.open(path, os.O_WRONLY | os.O_APPEND | os.O_CREAT, 0o600)
            with os.fdopen(fd, "a") as f:
                f.write(json.dumps(line) + "\n")
        except OSError:  # counting never breaks a model call
            pass
    for fn in list(_listeners):
        try:
            fn(*counts)
        except Exception:  # noqa: BLE001
            pass
