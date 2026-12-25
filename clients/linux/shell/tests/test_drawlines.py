import unittest

from freefall_shell import drawlines as dl

MAP = dl.Mapping(region=(1920.0, 0.0, 2560.0, 1440.0), size=(1280.0, 720.0), origin=(1920.0, 0.0))


class Parse(unittest.TestCase):
    def test_every_canonical_form(self):
        self.assertEqual(
            dl.parse('box 10 20 30 40 "Save here" @a color=red keep'),
            {"verb": "box", "rect": (10, 20, 30, 40), "text": "Save here", "id": "a", "color": "#ff453a", "keep": True},
        )
        self.assertEqual(dl.parse("highlight 1 2 3 4")["verb"], "box")
        self.assertEqual(dl.parse("circle 100 200 30"), {"verb": "circle", "at": (100, 200), "r": 30})
        self.assertEqual(dl.parse("arrow 1 2 300 400 straight")["pts"], [(1, 2), (300, 400)])
        self.assertEqual(dl.parse("stroke 0 0 10 0 10 10")["pts"], [(0, 0), (10, 0), (10, 10)])
        # Ink is a start and relative moves.
        self.assertEqual(dl.parse("pen 100 100 10 0 0 10 width=4")["pts"], [(100, 100), (110, 100), (110, 110)])
        self.assertEqual(dl.parse('step 3 50 60 "then this"'), {"verb": "step", "n": 3, "at": (50, 60), "text": "then this"})
        self.assertEqual(dl.parse('card 5 6 "line one\\nline \\"two\\""')["text"], 'line one\nline "two"')
        self.assertEqual(dl.parse("erase @a"), {"verb": "erase", "id": "a"})
        self.assertEqual(dl.parse("erase 1 2 3 4")["rect"], (1, 2, 3, 4))
        self.assertEqual(dl.parse("clear"), {"verb": "clear"})
        self.assertEqual(dl.parse('answer "# Title\\n- one"')["text"], "# Title\n- one")
        self.assertEqual(dl.parse("box 1 2 3 4 color=#11223380")["color"], "#80112233")  # Qt reads #AARRGGBB

    def test_what_is_not_a_drawing_here(self):
        for line in [
            "click 10 20",
            'type "box 1 2 3 4"',
            'box #3 "on an element"',
            "box 1 2 3",
            "circle 1 2",
            'label 1 2',
            'card 1 2 "cut off',
            "pen 1 2 3",
            "clear 1",
            "erase",
            "",
        ]:
            self.assertIsNone(dl.parse(line), line)


class Place(unittest.TestCase):
    def test_frame_pixels_land_on_the_overlay_of_their_screen(self):
        # A 2560x1440 screen right of another, captured at half size.
        self.assertEqual(MAP.point((640, 360)), (1280.0, 720.0))
        self.assertEqual(MAP.rect((10, 20, 30, 40)), (20.0, 40.0, 60.0, 80.0))
        placed = dl.placed(dl.parse("circle 100 100 10"), MAP)
        self.assertEqual((placed["at"], placed["r"]), ((200.0, 200.0), 20.0))
        self.assertEqual(dl.placed(dl.parse("line 0 0 1280 720"), MAP)["pts"], [(0.0, 0.0), (2560.0, 1440.0)])


class Lifetime(unittest.TestCase):
    def test_shapes_fade_unless_kept_and_ids_replace(self):
        b = dl.Board()
        b.add(dl.parse("box 1 2 3 4 @a"), now=0.0)
        b.add(dl.parse("box 5 6 7 8 @a keep"), now=1.0)
        b.add(dl.parse("circle 9 9 4"), now=1.0)
        self.assertEqual([s["verb"] for s in b.visible(2.0)], ["box", "circle"])
        self.assertEqual(b.visible(2.0)[0]["rect"], (5, 6, 7, 8))
        fading = b.visible(1.0 + dl.FADE_S - 0.3)[1]
        self.assertAlmostEqual(fading["alpha"], 0.5)
        self.assertEqual([s["verb"] for s in b.visible(1.0 + dl.FADE_S + 0.1)], ["box"])  # kept
        self.assertFalse(b.animating(100.0))

    def test_ink_is_drawn_at_its_pace(self):
        b = dl.Board()
        b.add(dl.parse("pen 0 0 100 0 speed=100"), now=0.0)
        self.assertEqual(b.visible(0.5)[0]["pts"], [(0, 0), (50.0, 0.0)])
        self.assertEqual(b.visible(5.0)[0]["pts"], [(0, 0), (100, 0)])
        self.assertTrue(b.animating(0.5))
        self.assertEqual(b.visible(1.0 + dl.FADE_S + 0.1), [])  # the wait starts when the ink is down
        b.add(dl.parse("pen 0 0 100 0 0 100 speed=100"), now=10.0)  # a bend is drawn as a curve, at the same pace
        early, late = b.visible(10.5)[0]["pts"], b.visible(11.5)[0]["pts"]
        self.assertLess(len(early), len(late))
        self.assertEqual(b.visible(15.0)[0]["pts"][-1], (100.0, 100.0))

    def test_erase_clear_and_the_answer_card(self):
        b = dl.Board()
        for line in ["box 0 0 10 10 @a keep", "circle 500 500 5 keep", "label 4 4 \"x\" @c keep"]:
            b.add(dl.parse(line), now=0.0)
        b.add(dl.parse("erase @a"), now=0.0)
        self.assertEqual([s["verb"] for s in b.shapes], ["circle", "label"])
        b.add(dl.parse("erase 0 0 100 100"), now=0.0)
        self.assertEqual([s["verb"] for s in b.shapes], ["circle"])
        self.assertEqual(b.add(dl.parse('answer "42"'), now=0.0), "42")
        self.assertEqual(len(b.shapes), 1, "the answer is the bar's to show")
        b.add(dl.parse("label 1 1 \"y\" @k keep"), now=0.0)
        self.assertEqual(b.clear(), ["k"])
        self.assertEqual(b.shapes, [])

    def test_a_flood_keeps_only_the_newest(self):
        b = dl.Board()
        for i in range(dl.MAX_SHAPES + 10):
            b.add(dl.parse(f"circle {i} 0 3 keep"), now=0.0)
        self.assertEqual(len(b.shapes), dl.MAX_SHAPES)
        self.assertEqual(b.shapes[-1]["at"], (dl.MAX_SHAPES + 9, 0))


if __name__ == "__main__":
    unittest.main()


class Smooth(unittest.TestCase):
    def test_a_freehand_path_is_a_curve_through_its_points(self):
        pts = [(0.0, 0.0), (10.0, 10.0), (20.0, 0.0), (30.0, 10.0)]
        out = dl.smooth(pts)
        self.assertEqual(len(out), 1 + 3 * 8)
        for p in pts:  # it passes through every point the model wrote
            self.assertTrue(any(abs(p[0] - q[0]) < 1e-9 and abs(p[1] - q[1]) < 1e-9 for q in out), p)
        self.assertNotAlmostEqual(out[4][1], out[4][0])  # between the points it leaves the straight stretch
        self.assertEqual(dl.smooth(pts[:2]), pts[:2])  # two points stay a straight line

    def test_ink_on_the_board_is_smoothed_and_lines_are_not(self):
        b = dl.Board()
        b.add(dl.parse("stroke 0 0 10 10 20 0 30 10 keep"), 0.0)
        b.add(dl.parse("line 0 0 30 10 keep"), 0.0)
        self.assertEqual([len(s["pts"]) for s in b.shapes], [25, 2])
