import time

from harness import StackCase, near, screen, wait_for


class Pointer(StackCase):
    def draw(self, kind, *drag, extra=()):
        process = self.daemon.background("mark", kind, *extra)
        self.stack.input("drag", *drag)
        return self.daemon.finish(process)

    def test_dragging_draws_a_mark_with_room_around_what_was_dragged(self):
        self.assertEqual(self.draw("rect", 200, 200, 400, 300), {"id": 1})
        rect = self.daemon.objects()[1]["shape"]["rect"]["rect"]
        left, top = screen(200, 200)
        self.assertAlmostEqual(rect["x"], left - 4, delta=0.01)
        self.assertAlmostEqual(rect["y"], top + 4, delta=0.01)
        self.assertAlmostEqual(rect["w"], 208, delta=0.01)
        self.assertAlmostEqual(rect["h"], 108, delta=0.01)
        self.assertEqual(self.draw("underline", 200, 400, 400, 400), {"id": 2})
        line = self.daemon.objects()[2]["shape"]["underline"]
        self.assertAlmostEqual(line["from"][1], screen(0, 403)[1], delta=0.01)
        self.assertEqual(self.draw("ellipse", 500, 200, 700, 300, extra=("--fill",)), {"id": 3})
        self.assertEqual(self.daemon.objects()[3]["shape"]["ellipse"]["rect"]["w"], 224.0)
        self.assertEqual(self.draw("frame", 200, 500, 500, 700, extra=("--title", "Area")), {"id": 4})
        frame = self.daemon.objects()[4]["shape"]["frame"]
        self.assertEqual((frame["title"], frame["rect"]["w"], frame["rect"]["h"]), ("Area", 300.0, 200.0))

    def test_a_freehand_stroke_follows_the_pointer(self):
        process = self.daemon.background("mark", "freehand")
        self.stack.input("move", 150, 400)
        self.stack.input("down")
        for x, y in ((250, 430), (350, 400), (450, 440)):
            self.stack.input("move", x, y)
        self.stack.input("up")
        self.assertEqual(self.daemon.finish(process), {"id": 1})
        stroke = self.daemon.objects()[1]
        self.assertEqual(len(stroke["shape"]["freehand"]["points"]), 4)
        self.assertEqual(stroke["color"], "#ffd60a73")

    def test_the_pick_dims_the_screen_and_shows_a_hint(self):
        self.daemon.ok("mark", "rect", "--from", "-600,250", "--to", "-400,150", "--fill", "--color", "#ffffff")
        self.daemon.ok("select", "none")
        before = self.stack.shot()
        process = self.daemon.background("mark", "rect")
        during = self.stack.shot()
        self.stack.input("key", "Escape")
        self.assertEqual(self.daemon.finish(process), "cancelled")
        self.assertGreater(before.getpixel((300, 250)), during.getpixel((300, 250)), "the canvas dims")
        hint = [during.getpixel((x, 56)) for x in range(650, 950)]
        self.assertTrue(any(near(pixel, (255, 255, 255), 60) for pixel in hint), "the hint text is drawn")
        after = self.stack.shot()
        self.assertEqual(after.getpixel((300, 250)), before.getpixel((300, 250)))

    def test_a_mark_started_over_a_window_attaches_to_it(self):
        window, _ = self.window(at=(300, 0))
        self.assertEqual(self.draw("rect", 900, 500, 1100, 560), {"id": 1})
        mark = self.daemon.objects()[1]
        self.assertEqual((mark["layer"], mark["window"]["id"]), ("attached", window))
        self.assertEqual(self.draw("frame", 880, 480, 1200, 600), {"id": 2})
        self.assertEqual(self.daemon.objects()[2]["layer"], "below", "a frame stays on the canvas")
        self.assertEqual(self.draw("rect", 900, 500, 1100, 560, extra=("--layer", "above")), {"id": 3})
        self.assertEqual(self.daemon.objects()[3]["layer"], "above")

    def test_clicking_selects_and_dragging_moves_in_one_undo_step(self):
        d = self.daemon
        d.ok("mark", "rect", "--from", "-600,250", "--to", "-400,150")
        d.ok("select", "none")
        self.stack.input("click", 300, 200)
        wait_for(lambda: d.ok("status")["selection"] == [1], what="the click to select")
        self.stack.input("click", 300, 250)
        self.assertEqual(d.ok("status")["selection"], [1], "the empty inside of an unfilled mark is not a hit")
        undo = d.ok("status")["undo"]
        self.stack.input("drag", 300, 200, 360, 290)
        wait_for(lambda: d.ok("status")["undo"] == undo + 1, what="the move to arrive")
        rect = d.objects()[1]["shape"]["rect"]["rect"]
        self.assertAlmostEqual(rect["x"], -540, delta=0.01)
        self.assertAlmostEqual(rect["y"], 160, delta=0.01)
        d.ok("undo")
        self.assertEqual(d.objects()[1]["shape"]["rect"]["rect"]["x"], -600.0)

    def boxes(self):
        d = self.daemon
        for left in (-600, -300, 0):
            d.ok("mark", "rect", "--from", f"{left},250", "--to", f"{left + 200},150")
        d.ok("select", "none")

    def test_a_marquee_selects_what_it_encloses_and_dragging_one_moves_them_all_in_one_undo_step(self):
        d = self.daemon
        self.boxes()
        self.stack.input("drag", 150, 150, 750, 350, "--mods", "alt")
        wait_for(lambda: d.ok("status")["selection"] == [1, 2], what="the marquee to select")
        self.assertEqual([d.objects()[i]["selected"] for i in (1, 2, 3)], [True, True, False])
        undo = d.ok("status")["undo"]
        self.stack.input("drag", 300, 200, 360, 290)
        wait_for(lambda: d.ok("status")["undo"] == undo + 1, what="the group move to arrive")
        rects = {i: d.objects()[i]["shape"]["rect"]["rect"] for i in (1, 2, 3)}
        self.assertAlmostEqual(rects[1]["x"], -540, delta=0.01)
        self.assertAlmostEqual(rects[2]["x"], -240, delta=0.01)
        self.assertAlmostEqual(rects[2]["y"], 160, delta=0.01)
        self.assertEqual(rects[3]["x"], 0.0, "an unselected mark stays")
        self.assertEqual(d.ok("status")["undo"], undo + 1, "the whole move is one undo step")
        d.ok("undo")
        self.assertEqual([d.objects()[i]["shape"]["rect"]["rect"]["x"] for i in (1, 2)], [-600.0, -300.0])

    def test_a_marquee_click_toggles_and_shift_adds(self):
        d = self.daemon
        self.boxes()
        d.ok("select", "1")
        self.stack.input("click", 900, 200, "--mods", "alt")
        wait_for(lambda: d.ok("status")["selection"] == [1, 3], what="the click to add the mark")
        self.stack.input("click", 300, 200, "--mods", "alt")
        wait_for(lambda: d.ok("status")["selection"] == [3], what="the click to drop the mark")
        self.stack.input("click", 600, 600, "--mods", "alt")
        time.sleep(0.2)
        self.assertEqual(d.ok("status")["selection"], [3], "a click on open canvas changes nothing")
        self.stack.input("drag", 150, 150, 450, 350, "--mods", "alt,shift")
        wait_for(lambda: d.ok("status")["selection"] == [3, 1], what="the marquee to add")
        self.stack.input("drag", 450, 150, 750, 350, "--mods", "alt")
        wait_for(lambda: d.ok("status")["selection"] == [2], what="the marquee to replace")
        self.stack.input("click", 900, 200)
        wait_for(lambda: d.ok("status")["selection"] == [3], what="a plain click on another mark to select only it")

    def test_a_corner_handle_reshapes_the_selection(self):
        d = self.daemon
        d.ok("mark", "rect", "--from", "-600,250", "--to", "-400,150")
        self.stack.input("drag", 400, 300, 500, 380)
        wait_for(lambda: d.objects()[1]["shape"]["rect"]["rect"]["w"] != 200.0, what="the reshape")
        rect = d.objects()[1]["shape"]["rect"]["rect"]
        self.assertEqual((rect["x"], rect["y"]), (-600.0, 250.0))
        self.assertAlmostEqual(rect["w"], 300, delta=0.01)
        self.assertAlmostEqual(rect["h"], 180, delta=0.01)

    def test_picks_select_delete_and_attach(self):
        window, _ = self.window(at=(300, 0))
        d = self.daemon
        d.ok("mark", "rect", "--from", "-600,250", "--to", "-400,150")
        d.ok("mark", "rect", "--from", "-600,50", "--to", "-400,-50")
        process = d.background("select")
        self.stack.input("click", 300, 200)
        self.assertEqual(d.finish(process), {"selection": [1]})
        process = d.background("set", "--layer", "attached")
        self.stack.input("click", 1100, 600)
        self.assertEqual(d.finish(process), {"ids": [1], "window": window})
        self.assertEqual(d.objects()[1]["layer"], "attached")
        process = d.background("rm")
        self.stack.input("click", 300, 400)
        self.assertEqual(d.finish(process), {"removed": [2]})
        self.assertEqual(list(d.objects()), [1])

    def test_a_frame_is_fitted_around_clicked_windows(self):
        editor, _ = self.window(at=(300, 0))
        process = self.daemon.background("mark", "frame", "--around", "--title", "Wrapped")
        self.stack.input("click", 1100, 600)
        self.stack.input("key", "Return")
        self.assertEqual(self.daemon.finish(process), {"id": 1})
        self.assertEqual(self.daemon.objects()[1]["around"], [editor])
        process = self.daemon.background("mark", "frame", "--around")
        self.stack.input("key", "Return")
        self.assertEqual(self.daemon.finish(process), "cancelled", "Enter with no window chosen cancels")

    def test_a_pick_can_be_cancelled_or_replaced(self):
        d = self.daemon
        process = d.background("mark", "ellipse")
        self.stack.input("click", 500, 500, "right")
        self.assertEqual(d.finish(process), "cancelled")
        first = d.background("mark", "rect")
        second = d.background("mark", "ellipse")
        self.assertEqual(d.finish(first), "cancelled")
        self.stack.input("drag", 300, 650, 500, 760)
        self.assertEqual(d.finish(second), {"id": 1})
        self.assertEqual(d.objects()[1]["kind"], "ellipse")
        self.assertFalse(d.ok("status")["picking"])

    def test_clicks_that_miss_every_annotation_still_reach_the_application(self):
        self.window(at=(300, 0))
        d = self.daemon
        d.ok("mark", "rect", "--from", "-600,250", "--to", "-400,150")
        d.ok("select", "none")
        self.stack.input("click", 1000, 285)
        self.stack.input("type", "hello")
        time.sleep(0.2)
        self.assertEqual(d.ok("status")["selection"], [])
        image = self.stack.shot()
        typed = [image.getpixel((x, 286)) for x in range(846, 900)]
        self.assertTrue(any(sum(pixel) < 300 for pixel in typed), "the text field shows what was typed")
