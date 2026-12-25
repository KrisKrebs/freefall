"""The shell's logic and its painter, without a desktop (QT_QPA_PLATFORM=offscreen)."""

import os
import tempfile
import unittest

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
os.environ["XDG_CONFIG_HOME"] = tempfile.mkdtemp()  # the tests never touch the user's settings

from PyQt6.QtGui import QColor, QImage, QPainter  # noqa: E402
from PyQt6.QtWidgets import QApplication  # noqa: E402

from freefall_shell import drawlines as dl  # noqa: E402
from freefall_shell.app import Shell  # noqa: E402
from freefall_shell.painter import paint  # noqa: E402
from freefall_shell.settings import DEFAULTS  # noqa: E402

APP = QApplication.instance() or QApplication([])


class Recorder(Shell):
    def __init__(self):
        super().__init__(dict(DEFAULTS))
        self.sent = []
        self.de = False
        self._connected = True

    def send(self, control):
        self.sent.append(control)


def brain(kind, **data):
    return {"ev": "brain", "type": kind, "data": data}


class Events(unittest.TestCase):
    def test_a_request_and_its_answer(self):
        s = Recorder()
        s.submit("  open settings ")
        self.assertEqual(s.sent, [{"op": "text", "text": "open settings"}])
        s.on_event({"ev": "state", "active": True, "talking": False, "stopped": False})
        s.on_event(brain("computer.label.updated", label="Thinking"))
        self.assertTrue(s.active)
        s.on_event(brain("say", text="Opening it."))
        s.on_event(brain("computer.commands", cmds=[{"cmd_id": "c_1", "line": "click 10 20"}]))
        s.on_event(brain("computer.commands", cmds=[{"cmd_id": "c_2", "line": 'done "Settings are open."'}]))
        s.on_event({"ev": "result", "cmd_id": "c_1", "ok": False, "error": "stale_target"})
        self.assertEqual(
            [(e["kind"], e["text"]) for e in s.entries],
            [
                ("you", "open settings"),
                ("say", "Opening it."),
                ("cmd", "click 10 20"),
                ("say", "Settings are open."),
                ("note", "c_1 failed: stale_target"),
            ],
        )

    def test_questions_are_answered_once_and_to_the_right_place(self):
        s = Recorder()
        s.on_event({"ev": "consent", "question": "Freefall sends your screen to X. Press Enter to accept", "recipients": ["X"]})
        self.assertEqual(s.question["text"], "Freefall sends your screen to X.")
        self.assertFalse(s.expanded)  # the question shows without the history
        s.answer(True)
        s.on_event({"ev": "confirm", "id": "k_1", "summary": "send the mail", "countdown_s": 60})
        s.answer(False)
        s.answer(True)  # nothing is open any more
        self.assertEqual(s.sent, [{"op": "consent", "accept": True}, {"op": "confirm", "id": "k_1", "approved": False}])
        # A confirmation whose request ended is not left on screen.
        s.on_event({"ev": "confirm", "id": "k_2", "summary": "x", "countdown_s": 60})
        s.on_event({"ev": "state", "active": False, "talking": False, "stopped": True})
        self.assertEqual(s.question, {})

    def test_drawings_use_the_frame_they_were_planned_on(self):
        s = Recorder()
        s.on_event({"ev": "frame", "seq": 4, "region": [0, 0, 2560, 1440], "size": [1280, 720], "display": 1})
        s.on_event(brain("computer.commands", cmds=[
            {"cmd_id": "c_1", "line": 'box 100 100 50 20 "here" keep', "frame_seq": 4},
            {"cmd_id": "c_2", "line": "circle 5 5 5", "frame_seq": 9},  # a frame this shell never saw
            {"cmd_id": "c_3", "line": 'answer "**42**"', "frame_seq": 4},
        ]))
        self.assertEqual([sh["rect"] for sh in s.board.shapes], [(200.0, 200.0, 100.0, 40.0)])
        self.assertEqual(s.entries[-1], {"kind": "answer", "text": "**42**"})
        s.on_event(brain("ink.draw", shape="rect", params={"x": 0, "y": 0, "w": 10, "h": 10}, color="#4285ff", ttl_ms=1200))
        self.assertEqual(len(s.board.shapes), 2)
        s.clearDrawings()
        self.assertEqual(s.board.shapes, [])
        self.assertEqual(s.sent[-1]["data"], {"kind": "cleared", "ids": [], "by": "user"})


class Caption(unittest.TestCase):
    def test_what_is_said_flies_by_and_commands_do_not(self):
        s = Recorder()
        s.on_event(brain("computer.commands", cmds=[{"line": "drag 1 2 3 4"}]))
        self.assertEqual(s.caption, "")
        s.on_event(brain("say", text="Here is the house."))
        self.assertEqual((s.captionKind, s.caption), ("say", "Here is the house."))
        self.assertFalse(s.expanded)
        s.on_event(brain("error", message="no frame"))
        self.assertEqual((s.captionKind, s.caption), ("error", "no frame"))
        s.clear_caption()
        self.assertEqual(s.caption, "")
        self.assertEqual([e["kind"] for e in s.entries], ["cmd", "say", "error"])

    def test_a_spoken_request_is_shown_and_a_typed_one_is_not_repeated(self):
        s = Recorder()
        s.submit("open the settings")
        self.assertEqual(s.caption, "")
        task = dict(origin="user", state="active", task_id=1, title="open the settings")
        s.on_event(brain("task.updated", **task))
        self.assertEqual(s.caption, "")
        heard = dict(origin="user", state="active", task_id=2, title="draw a house")
        s.on_event(brain("task.updated", **heard))
        s.on_event(brain("task.updated", **heard))
        self.assertEqual((s.captionKind, s.caption), ("you", "draw a house"))
        self.assertEqual([e["text"] for e in s.entries if e["kind"] == "you"], ["open the settings", "draw a house"])

    def test_a_caption_stays_long_enough_to_read_and_never_forever(self):
        from freefall_shell.app import CAPTION_CHARS, caption_ms

        self.assertEqual(caption_ms("say", "Done."), 3500)
        self.assertEqual(caption_ms("say", "x" * 140), 12000)
        self.assertEqual(caption_ms("answer", "x" * 5000), 16000)
        self.assertEqual(caption_ms("you", "x" * 500), 2500)
        s = Recorder()
        s.on_event(brain("say", text="word " * 400))
        self.assertEqual(len(s.caption), CAPTION_CHARS)


class ModeButton(unittest.TestCase):
    def test_the_bar_button_switches_between_showing_and_doing(self):
        modes = []

        class Probe(Recorder):
            def set_mode(self, mode, parent=None):
                modes.append(mode)
                self.values["mode"] = mode

        s = Probe()
        s.values["mode"] = "guide"
        s.switchMode()
        s.switchMode()
        s.values["mode"] = "dry-run"
        s.switchMode()
        self.assertEqual(modes, ["drive", "guide", "drive"])


class DriveQuestion(unittest.TestCase):
    def test_drive_never_starts_before_the_users_yes(self):
        started = []

        class Probe(Recorder):
            def start_bridge(self):
                if self.values["mode"] == "drive" and not self.drive_ok:
                    self.ask_to_drive()
                    return
                started.append(self.values["mode"])

            def stop_bridge(self):
                pass

        s = Probe()
        s.values["mode"], s.back = "drive", "guide"
        s.restart_bridge()
        self.assertEqual((started, s.question["kind"]), ([], "drive"))
        s.answer(False)
        self.assertEqual((started, s.values["mode"], s.question), (["guide"], "guide", {}))
        s.values["mode"] = "drive"
        s.restart_bridge()
        s.answer(True)
        self.assertEqual(started, ["guide", "drive"])
        s.restart_bridge()  # the yes holds for this run of the bar
        self.assertEqual(started, ["guide", "drive", "drive"])


class Painter(unittest.TestCase):
    def test_every_shape_paints_where_it_is(self):
        img = QImage(400, 300, QImage.Format.Format_ARGB32_Premultiplied)
        img.fill(QColor(0, 0, 0, 0))
        b = dl.Board()
        for line in [
            "box 20 20 100 60 color=red keep",
            'circle 300 60 30 "look" keep',
            "ellipse 20 120 80 40 keep",
            "line 150 150 250 150 color=green keep",
            'arrow 150 200 300 260 "go" keep',
            "marker 20 250 100 0 speed=100000 keep",
            'step 2 200 100 "then" keep',
            'label 300 150 "tag" keep',
            'card 20 180 "a card\\nwith two lines" keep',
            'text 250 280 "plain" keep',
        ]:
            b.add(dl.parse(line), now=0.0)
        p = QPainter(img)
        paint(p, b.visible(1.0))
        p.end()
        red = img.pixelColor(20, 50)  # the box's left edge
        self.assertGreater(red.red(), 200)
        self.assertLess(red.blue(), 120)
        self.assertGreater(img.pixelColor(200, 150).green(), 150)  # the line
        self.assertGreater(img.pixelColor(200, 100).alpha(), 200)  # the badge
        self.assertEqual(img.pixelColor(390, 290).alpha(), 0)  # nothing drawn there

    def test_a_faded_shape_is_fainter(self):
        def alpha_at(now):
            img = QImage(100, 100, QImage.Format.Format_ARGB32_Premultiplied)
            img.fill(QColor(0, 0, 0, 0))
            b = dl.Board()
            b.add(dl.parse("line 0 50 100 50 width=6"), now=0.0)
            p = QPainter(img)
            paint(p, b.visible(now))
            p.end()
            return img.pixelColor(50, 50).alpha()

        self.assertGreater(alpha_at(1.0), 240)
        self.assertLess(alpha_at(dl.FADE_S - 0.2), 120)
        self.assertEqual(alpha_at(dl.FADE_S + 0.1), 0)




class CaptionText(unittest.TestCase):
    def test_an_answer_is_written_as_one_plain_paragraph(self):
        from freefall_shell.app import caption_text

        self.assertEqual(caption_text("## Steps\n1. Open **Files**\n- press `Ctrl+L`\n\n  Done."), "Steps Open Files press Ctrl+L Done.")
        self.assertEqual(caption_text("  Yes, I can hear you  "), "Yes, I can hear you")


if __name__ == "__main__":
    unittest.main()
