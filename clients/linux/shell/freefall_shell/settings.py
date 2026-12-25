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
    "max_tokens": 3000,
    "mode": "dry-run",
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
    env = {"FREEFALL_PICTURES": "1"}  # this client draws: a picture may be asked for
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
    if values.get("mic"):
        args += ["--mic", values["mic"]]
    if values.get("talk_key"):
        args += ["--talk-key", values["talk_key"]]
    return args
