from harness import ORANGE, YELLOW, StackCase, near, wait_for


class Marks(StackCase):
    def test_every_kind_is_created_listed_and_resolved(self):
        d = self.daemon
        self.assertEqual(d.ok("mark", "rect", "--from", "-700,350", "--to", "-480,230"), {"id": 1})
        d.ok("mark", "ellipse", "--from", "-430,350", "--to", "-210,230", "--fill", "--color", "red")
        d.ok("mark", "underline", "--from", "-700,180", "--to", "-300,180", "--color", "green", "--width", "l")
        d.ok("mark", "freehand", "--points", "-700,120 -620,90 -540,130")
        d.ok("mark", "frame", "--from", "-720,0", "--to", "-200,-300", "--title", "Config", "--color", "#0a84ff")
        objects = d.objects()
        self.assertEqual([o["kind"] for o in objects.values()], ["rect", "ellipse", "underline", "freehand", "frame"])
        self.assertEqual(objects[1]["shape"], {"rect": {"rect": {"x": -700.0, "y": 350.0, "w": 220.0, "h": 120.0}, "fill": False}})
        self.assertEqual((objects[1]["color"], objects[1]["width"]), ("#ffd60a", 4.0))
        self.assertEqual((objects[2]["color"], objects[2]["shape"]["ellipse"]["fill"]), ("#ff453a", True))
        self.assertEqual(objects[3]["width"], 6.0)
        self.assertEqual((objects[4]["color"], objects[4]["width"]), ("#ffd60a73", 18.0))
        self.assertEqual(objects[5]["shape"]["frame"]["title"], "Config")
        self.assertTrue(objects[5]["selected"])
        resolved = self.stack.resolved()
        self.assertEqual(resolved[1]["bounds"], {"x": -702.0, "y": -352.0, "w": 224.0, "h": 124.0})
        wait_for(lambda: self.stack.resolved()[5]["bounds"]["y"] < -2.0, what="the title tab to extend the frame's bounds")

    def test_mistakes_are_refused_with_a_reason(self):
        d = self.daemon
        self.assertIn("at least 4 px", d.error("mark", "rect", "--from", "0,0", "--to", "1,1"))
        self.assertEqual(d.error("mark", "underline", "--from", "0,0", "--to", "9,9", "--fill"), "an underline cannot be filled")
        self.assertIn("'mauve' is not a color", d.error("mark", "rect", "--from", "0,0", "--to", "50,50", "--color", "mauve"))
        self.assertIn("'huge' is not a width", d.error("mark", "rect", "--from", "0,0", "--to", "50,50", "--width", "huge"))
        self.assertEqual(d.error("mark", "rect", "--from", "0,0", "--to", "50,50", "--title", "x"), "only a frame has a title")
        self.assertEqual(d.error("mark", "freehand", "--from", "0,0", "--to", "5,5"), "freehand takes --points, not --from and --to")
        self.assertEqual(d.error("mark", "rect", "--from", "0,0", "--to", "50,50", "--layer", "attached"), "--layer attached needs --window")
        self.assertIn("no window 77", d.error("mark", "rect", "--from", "0,0", "--to", "50,50", "--window", "77"))
        self.assertIn("out of range", d.error("mark", "rect", "--from", "0,0", "--to", "1e300,50"))
        self.assertEqual(d.ok("status")["objects"], 0)

    def test_an_attached_mark_moves_with_its_window(self):
        window, _ = self.window(at=(300, 0))
        d = self.daemon
        d.ok("mark", "rect", "--from", "100,60", "--to", "300,0", "--window", window)
        item = d.objects()[1]
        self.assertEqual(item["layer"], "attached")
        self.assertEqual(item["window"]["title"], "Editor")
        self.assertEqual(item["shape"]["rect"]["rect"], {"x": 60.0, "y": 120.0, "w": 200.0, "h": 60.0})
        before = self.stack.resolved()[1]
        self.assertEqual(before["origin"], [40.0, -180.0])
        self.stack.move(window, 100, 150)
        after = self.stack.resolved()[1]
        self.assertEqual(after["bounds"]["x"] - before["bounds"]["x"], -200.0)
        self.assertEqual(after["bounds"]["y"] - before["bounds"]["y"], -150.0)

    def test_layers_stack_below_on_and_above_windows(self):
        editor, _ = self.window(at=(300, 0))
        d = self.daemon
        d.ok("mark", "rect", "--from", "0,0", "--to", "120,-60")
        d.ok("mark", "rect", "--from", "100,-20", "--to", "200,-80", "--window", editor)
        image = self.stack.shot()
        self.assertTrue(near(image.getpixel((820, 450)), YELLOW), "a below mark shows on empty canvas")
        self.assertFalse(near(image.getpixel((880, 450)), YELLOW), "a below mark is hidden under a window")
        self.assertTrue(near(image.getpixel((950, 470)), YELLOW), "an attached mark shows on its window")
        self.window("Cover", size=(300, 260), color="#806020", at=(200, -60))
        image = self.stack.shot()
        self.assertFalse(near(image.getpixel((950, 470)), YELLOW), "a window stacked above covers an attached mark")
        d.ok("mark", "rect", "--from", "100,-20", "--to", "200,-80", "--layer", "above", "--color", "orange")
        image = self.stack.shot()
        self.assertTrue(near(image.getpixel((950, 470)), ORANGE), "an above mark shows over every window")

    def test_a_mark_hides_while_its_window_is_closed_and_returns_with_it(self):
        window, child = self.window(at=(300, 0))
        d = self.daemon
        d.ok("mark", "rect", "--from", "100,60", "--to", "300,0", "--window", window)
        self.stack.close(child)
        wait_for(lambda: d.ok("status")["hidden"] == [1], what="the mark to hide")
        self.assertEqual(self.stack.resolved(), {})
        self.assertFalse(d.objects()[1]["shown"])
        reopened, _ = self.window(at=(-100, 0))
        wait_for(lambda: d.ok("status")["hidden"] == [], what="the mark to return")
        self.assertEqual(d.objects()[1]["window"]["id"], reopened)
        self.assertEqual(self.stack.resolved()[1]["origin"], [-360.0, -180.0])

    def test_a_frame_around_windows_follows_them(self):
        editor, _ = self.window(at=(300, 0))
        game, _ = self.window("Game", size=(300, 200), at=(-300, 100))
        d = self.daemon
        d.ok("mark", "frame", "--around", f"{editor},{game}", "--title", "Both")
        frame = d.objects()[1]
        self.assertEqual(frame["around"], [editor, game])
        bounds = self.stack.resolved()[1]["bounds"]
        self.assertAlmostEqual(bounds["x"], -450 - 32 - 2)
        self.assertAlmostEqual(bounds["x"] + bounds["w"], 560 + 32 + 2)
        self.stack.move(game, -500, 100)
        self.assertAlmostEqual(self.stack.resolved()[1]["bounds"]["x"], -650 - 32 - 2)
        self.assertEqual(d.error("mark", "rect", "--around", str(editor)), "only a frame fits around windows")

    def test_a_title_can_be_set_only_on_a_frame(self):
        d = self.daemon
        d.ok("mark", "frame", "--from", "0,0", "--to", "200,-100")
        d.ok("mark", "rect", "--from", "300,0", "--to", "400,-100")
        d.ok("label", "Renamed", "--id", "1")
        self.assertEqual(d.objects()[1]["shape"]["frame"]["title"], "Renamed")
        self.assertEqual(d.error("label", "Nope"), "only a frame or an arrow has a label")
        self.assertEqual(self.stack.resolved()[2]["bounds"]["h"], 104.0)
        wait_for(lambda: self.stack.resolved()[1]["bounds"]["h"] > 104.0, what="the title tab to be measured")
