import os
import tempfile
import unittest
from pathlib import Path

from freefall_shell import settings


class Settings(unittest.TestCase):
    def test_saved_choices_come_back_and_bad_ones_do_not(self):
        with tempfile.TemporaryDirectory() as d:
            path = Path(d) / "shell.json"
            self.assertEqual(settings.load(path), settings.DEFAULTS)
            settings.save(dict(settings.DEFAULTS, mode="guide", speak=True, secret="x"), path)
            self.assertNotIn("secret", path.read_text())
            loaded = settings.load(path)
            self.assertEqual((loaded["mode"], loaded["speak"]), ("guide", True))
            path.write_text('{"mode": "root", "port": "80", "speak": 1}')
            self.assertEqual(settings.load(path), settings.DEFAULTS)
            path.write_text("not json")
            self.assertEqual(settings.load(path), settings.DEFAULTS)

    def test_keys_come_only_from_a_file_no_one_else_can_read(self):
        with tempfile.TemporaryDirectory() as d:
            path = Path(d) / "keys.env"
            path.write_text('# comment\nANTHROPIC_API_KEY=abc\nOPENAI_API_KEY="def"\nlower=x\nnot a line\n')
            os.chmod(path, 0o600)
            self.assertEqual(settings.read_keys(path), {"ANTHROPIC_API_KEY": "abc", "OPENAI_API_KEY": "def"})
            os.chmod(path, 0o640)
            self.assertEqual(settings.read_keys(path), {})
            self.assertEqual(settings.read_keys(Path(d) / "missing"), {})

    def test_the_bridge_never_drives_without_the_users_yes(self):
        v = dict(settings.DEFAULTS, mode="drive")
        url = "ws://127.0.0.1:8765/v1/session"
        no = settings.client_args(v, url, drive_consent=False, draw=True)
        self.assertEqual(no[:5], ["app", "--brain", url, "--mode", "dry-run"])
        self.assertNotIn("--drive-consent", no)
        yes = settings.client_args(v, url, drive_consent=True, draw=True)
        self.assertEqual(yes[4:7], ["drive", "--drive-consent", "--draw"])
        # Background mode needs its app; without one it is a dry run.
        v = dict(settings.DEFAULTS, mode="background", talk_key="", mic="62")
        self.assertEqual(settings.client_args(v, url, False, False)[4:], ["dry-run", "--mic", "62"])
        v["private"] = "kate"
        self.assertEqual(settings.client_args(v, url, False, False)[4:], ["background", "--private", "kate", "--mic", "62"])

    def test_the_brain_gets_the_model_and_the_speech_model(self):
        v = dict(settings.DEFAULTS, provider="chatgpt:", stt_language="de")
        self.assertEqual(
            settings.brain_args(v, 8765),
            ["--port", "8765", "--only-named-hosted", "--provider", "chatgpt:", "--stt", "parakeet:v3", "--stt-language", "de"],
        )
        self.assertEqual(settings.brain_args(dict(settings.DEFAULTS, stt=""), 1), ["--port", "1", "--only-named-hosted"])


if __name__ == "__main__":
    unittest.main()
