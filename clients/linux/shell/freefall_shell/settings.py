"""What the shell remembers between starts, and where it finds its parts.

`~/.config/freefall/shell.json` holds the user's choices (mode, model,
microphone, talk keys). Keys for hosted models are never in it: they come
from the environment, or from `~/.config/freefall/keys.env` (lines of
`NAME=value`, a file only its owner can read).
"""

from __future__ import annotations

import json
import os
import shutil
import stat
from pathlib import Path

MODES = ("dry-run", "guide", "background", "drive")
DEFAULTS = {
    "max_tokens": 10000,
    "max_seconds": 480,
    "max_turns": 24,  # a picture in a paint program is many looks at the canvas
    # Freefall acts: Drive is where it starts. It asks before the first run
    # (the real pointer and keyboard), and the yes is remembered.
    "mode": "drive",
    "drive_ok": False,
    # The Anthropic key spends a monthly credit; when it is used up the shell
    # goes on with the ChatGPT subscription (credit.py).
    "credit_budget": 200.0,  # dollars per billing period; 0: nothing is counted
    "credit_day": 1,  # the day of the month on which the credit arrives
    "credit_provider": "anthropic:claude-opus-5-6",  # the model on the key
    "plan_provider": "chatgpt:gpt-6.2-sol",  # the model on the subscription
    "credit_auto": False,  # the shell switched to the subscription itself: back when the credit is new
    # Where a picture the user asks for is drawn (with the mouse, in Drive):
    # a page or an app name for `open`. Empty: on the screen.
    "paint_app": "https://jspaint.app",
    "runs_dir": "",  # a folder for the brain's run records; empty: none are written
    "private": "",  # the app Background mode acts on
    "provider": "",  # empty: what the brain's own config says
    "providers": [],  # the models offered in the menu
    "stt": "parakeet:v3",
    "stt_language": "auto",
    "mic": "",  # a PipeWire source; empty: the desktop's default
    "talk_key": "CTRL+LOGO+space",
    "speak": False,
    "brain": "",  # a brain already running (ws://...); empty: the shell starts one
    "port": 8765,
}


def config_dir() -> Path:
    return Path(os.environ.get("XDG_CONFIG_HOME") or Path.home() / ".config") / "freefall"


def load(path: Path | None = None) -> dict:
    path = path or config_dir() / "shell.json"
    out = dict(DEFAULTS)
    try:
        saved = json.loads(path.read_text())
    except (OSError, ValueError):
        return out
    if isinstance(saved, dict):
        for key, default in DEFAULTS.items():
            if key in saved and type(saved[key]) is type(default):
                out[key] = saved[key]
    if out["mode"] not in MODES:
        out["mode"] = DEFAULTS["mode"]
    return out


def save(values: dict, path: Path | None = None) -> None:
    path = path or config_dir() / "shell.json"
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_suffix(".tmp")
    tmp.write_text(json.dumps({k: values[k] for k in DEFAULTS if k in values}, indent=2) + "\n")
    tmp.replace(path)


def read_keys(path: Path | None = None) -> dict[str, str]:
    """`NAME=value` lines of the keys file. A file that others can read or
    write is not used: a key in it is no longer a secret."""
    path = path or config_dir() / "keys.env"
    try:
        info = path.stat()
        if info.st_mode & (stat.S_IRWXG | stat.S_IRWXO) or info.st_uid != os.getuid():
            return {}
        lines = path.read_text().splitlines()
    except OSError:
        return {}
    out = {}
    for line in lines:
        name, sep, value = line.strip().partition("=")
        if sep and name.isidentifier() and name.isupper() and not line.lstrip().startswith("#"):
            out[name] = value.strip().strip("\"'")
    return out


def repo_root() -> Path | None:
    """The source checkout this shell runs from, if it does."""
    for parent in Path(__file__).resolve().parents:
        if (parent / "clients" / "linux" / "Cargo.toml").is_file() and (parent / "pyproject.toml").is_file():
            return parent
    return None


def client_binary() -> str | None:
    """`freefall-linux`: named in the environment, built in the checkout, or on PATH."""
    named = os.environ.get("FREEFALL_LINUX_CLIENT")
    if named:
        return named
    root = repo_root()
    if root:  # the newest build of the checkout
        builds = [root / "clients" / "target" / kind / "freefall-linux" for kind in ("release", "debug")]
        built = [path for path in builds if path.is_file()]
        if built:
            return str(max(built, key=lambda path: path.stat().st_mtime))
    return shutil.which("freefall-linux")


def brain_command() -> list[str] | None:
    """How to start a brain: the checkout's own environment, else `freefall`."""
    named = os.environ.get("FREEFALL_BRAIN_PYTHON")
    root = repo_root()
    python = named or (str(root / ".venv" / "bin" / "python") if root else "")
    if python and Path(python).is_file():
        return [python, "-m", "freefall.cli", "serve", "--host", "127.0.0.1"]
    packaged = shutil.which("freefall")
    return [packaged, "brain"] if packaged else None


def brain_env(values: dict) -> dict[str, str]:
    """Settings the brain reads from its environment. A picture the user asks
    for is a long reply of draw lines; the brain's own limit is for a few
    clicks (room a reply does not use costs nothing)."""
    # This client draws (a picture may be asked for) and can offer the switch
    # from Guide to Drive when the user asks it to do something.
    # The brain writes the tokens of each model call to the usage file (credit.py counts them).
    env = {
        "FREEFALL_PICTURES": "1",
        "FREEFALL_HANDOFF": "1",
        "FREEFALL_READ_THROUGH": "1",  # a sum of a page is read to the page's end first
        "FREEFALL_USAGE_FILE": str(config_dir() / "usage.jsonl"),
    }
    # A sum over a page: the client reads the browser page, the model does not scroll it.
    env["FREEFALL_PAGE_TEXT"] = "1"
    # Reading a page to its end notes one screen a turn: all of them stay in view.
    env["FREEFALL_KEEP_NOTES"] = "40"
    # "And the monthly rate in total?": the answer before is context for the next request.
    env["FREEFALL_FOLLOW_UPS"] = "1"
    if values.get("paint_app"):
        env["FREEFALL_PAINT_APP"] = str(values["paint_app"])
    if values.get("max_seconds"):  # a picture drawn with the mouse takes minutes
        env["FREEFALL_MAX_SECONDS"] = str(int(values["max_seconds"]))
    if values.get("max_turns"):
        env["FREEFALL_MAX_TURNS"] = str(int(values["max_turns"]))
    if values.get("max_tokens"):
        env["FREEFALL_MAX_TOKENS"] = str(int(values["max_tokens"]))
    return env


def brain_args(values: dict, port: int) -> list[str]:
    args = ["--port", str(port), "--only-named-hosted"]
    if values.get("provider"):
        args += ["--provider", values["provider"]]
    if values.get("stt"):
        args += ["--stt", values["stt"]]
    if values.get("stt_language") not in ("", "auto", None):
        args += ["--stt-language", values["stt_language"]]
    if values.get("runs_dir"):  # one JSONL file per session: what the model wrote, what ran, the tokens
        args += ["--runs-dir", str(values["runs_dir"])]
    return args


def client_args(values: dict, brain_url: str, drive_consent: bool, draw: bool) -> list[str]:
    """The bridge's arguments for the chosen mode. Drive without the user's
    yes and Background without an app fall back to a dry run."""
    mode = values["mode"]
    if (mode == "drive" and not drive_consent) or (mode == "background" and not values.get("private")):
        mode = "dry-run"
    args = ["app", "--brain", brain_url, "--mode", mode]
    if mode == "drive":
        args.append("--drive-consent")
    if mode == "background":
        args += ["--private", values["private"]]
    if draw:
        args.append("--draw")
    if mode == "drive":  # a picture drawn in a paint program is one long turn after the other
        args += ["--keep-frames", "2048"]
    if values.get("mic"):
        args += ["--mic", values["mic"]]
    if values.get("talk_key"):
        args += ["--talk-key", values["talk_key"]]
    return args
