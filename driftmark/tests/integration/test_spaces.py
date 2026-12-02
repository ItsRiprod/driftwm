import time

from harness import SIZE, StackCase, wait_for

VIEW = [-SIZE[0] / 2, SIZE[1] / 2, SIZE[0], SIZE[1]]


def overlaps(a, b):
    return a[0] < b[0] + b[2] and b[0] < a[0] + a[2] and a[1] < b[1] + b[3] and b[1] < a[1] + a[3]


def inside(inner, outer):
    return (
        inner[0] >= outer[0]
        and inner[1] >= outer[1]
        and inner[0] + inner[2] <= outer[0] + outer[2]
        and inner[1] + inner[3] <= outer[1] + outer[3]
    )


class SpaceCase(StackCase):
    def frame(self, left, top, right, bottom, title=None):
        args = ["mark", "frame", "--from", f"{left},{top}", "--to", f"{right},{bottom}"]
        return self.daemon.ok(*args, *(["--title", title] if title else []))["id"]

    def view(self):
        output = self.stack.state()["outputs"][0]
        return output["camera"], output["zoom"]

    def arrive(self, x, y, zoom=1.0):
        def there():
            (cx, cy), z = self.view()
            return abs(cx - x) < 1 and abs(cy - y) < 1 and abs(z - zoom) < 0.002

        wait_for(there, what=f"the view to arrive at {x},{y} zoom {zoom}")

    def spaces(self):
        return {space["title"]: space for space in self.daemon.ok("space", "list")}

    def rects(self):
        def rect(window):
            (cx, cy), (w, h) = window["position"], window["size"]
            return [cx - w // 2, -cy - h // 2, w, h]

        return {window["title"]: rect(window) for window in self.stack.state()["windows"]}

    def settled(self, check):
        def stable():
            first = self.rects()
            time.sleep(0.25)
            second = self.rects()
            return first == second and check(second) and second

        return wait_for(stable, timeout=6, what="the windows to settle")

    def focus(self, window):
        wait_for(lambda: "Ok" in self.stack.ipc({"Focus": window}), what="the focus")
        wait_for(
            lambda: any(w["is_focused"] and w["id"] == window for w in self.stack.state()["windows"]),
            what="the window to take focus",
        )


class Spaces(SpaceCase):
    daemon_config = "[defaults]\nauto_tile = false\n"

    def bookmark(self, name):
        reply = self.stack.ipc({"Bookmark": {"name": name}})
        return [reply["Ok"]["Bookmark"]["x"], reply["Ok"]["Bookmark"]["y"]] if "Ok" in reply else None

    def test_assign_saves_the_current_view_and_go_toggles_back(self):
        d = self.daemon
        self.stack.camera(300, -200, 0.5)
        self.assertIn("select a frame or go into one", d.error("space", "assign", "1"))
        assigned = d.ok("space", "assign", "1", "--view")
        listed = self.spaces()["Space 1"]
        self.assertEqual(listed["slot"], 1)
        self.assertEqual(listed["id"], assigned["space"])
        self.assertEqual(listed["rect"], [300 - 1600, -200 + 900, 3200, 1800])
        self.assertEqual(d.ok("status")["selection"], [], "a saved view is not selected")
        self.stack.camera(0, 0)
        went = d.ok("space", "go", "1")
        self.assertEqual((went["returned"], went["zoom"]), (False, 0.5))
        self.arrive(300, -200, 0.5)
        back = d.ok("space", "go", "space 1")
        self.assertTrue(back["returned"], "a title names the space too, in any case")
        self.arrive(0, 0)
        d.ok("space", "go", "1")
        self.arrive(300, -200, 0.5)
        d.ok("undo")
        self.assertEqual(d.ok("space", "list"), [], "one undo takes the space away")

    def test_assigning_a_number_moves_it_and_the_bookmark_follows(self):
        d = self.daemon
        wait_for(lambda: self.stack.workspaces() == [], what="the bar to list no workspace without a numbered frame")
        first = self.frame(1000, 400, 1800, -50, "Docs")
        second = self.frame(-2000, 300, -1200, -100)
        self.assertEqual(d.ok("space", "assign", "2", first), {"space": first, "slot": 2})
        wait_for(lambda: self.bookmark("2") == [1400.0, 175.0], what="bookmark 2 at the frame")
        d.ok("select", second)
        d.ok("space", "assign", "2")
        self.assertEqual({s["id"]: s["slot"] for s in d.ok("space", "list")}, {second: 2, first: None})
        wait_for(lambda: self.bookmark("2") == [-1600.0, 100.0], what="bookmark 2 to follow the number")
        d.ok("undo")
        wait_for(lambda: self.bookmark("2") == [1400.0, 175.0], what="bookmark 2 back with the undo")
        copy = d.ok("dup", first)["ids"][0]
        self.assertIsNone(next(s for s in d.ok("space", "list") if s["id"] == copy)["slot"], "a copy has no number")
        d.ok("space", "unassign", "2")
        self.assertEqual([s["slot"] for s in d.ok("space", "list")], [None, None, None])
        wait_for(lambda: self.bookmark("2") is None, what="bookmark 2 to go with its number")
        self.assertIn("only a frame", d.error("space", "assign", "3", d.ok("mark", "rect", "--from", "0,0", "--to", "50,-50")["id"]))

    def test_the_bar_lists_numbered_frames_and_a_click_fits_the_frame(self):
        d = self.daemon
        d.ok("space", "assign", "3", self.frame(2000, 1300, 5200, -500))
        d.ok("space", "assign", "7", self.frame(-3000, 300, -2200, -150))
        self.frame(0, 2000, 400, 1800, "Unnumbered")
        wait_for(lambda: self.stack.workspaces() == ["3", "7"], what="the bar to list spaces 3 and 7")
        self.stack.workspaces(activate="3")
        self.arrive(3600, 400, 0.5)
        d.ok("space", "go", "3")
        self.arrive(0, 0)
        d.ok("rm", str(d.ok("space", "list")[0]["id"]))
        wait_for(lambda: self.stack.workspaces() == ["7"], what="a deleted space to leave the bar")

    def test_a_space_around_windows_moves_its_bookmark_with_them(self):
        d = self.daemon
        window, _ = self.window("Framed", at=(600, 0))
        frame = d.ok("mark", "frame", "--around", str(window))["id"]
        d.ok("space", "assign", "3", frame)
        center = lambda: [round(v) for v in self.bookmark("3")]
        wait_for(lambda: abs(center()[0] - 600) <= 2, what="bookmark 3 at the window")
        self.stack.move(window, -700, 100)
        wait_for(lambda: abs(center()[0] + 700) <= 2 and abs(center()[1] - 100) <= 30, what="bookmark 3 to follow")

    def test_go_works_hidden_and_locked_and_an_unknown_number_is_an_error(self):
        d = self.daemon
        frame = self.frame(2000, 450, 2800, 0)
        d.ok("space", "assign", "4", frame)
        d.ok("hide")
        d.ok("lock")
        self.assertEqual(self.stack.resolved(), {})
        d.ok("space", "go", "4")
        self.arrive(2400, 225)
        d.ok("space", "go", "4")
        self.arrive(0, 0)
        self.assertEqual(d.error("space", "go", "8"), "no frame is space 8; make one with: space assign 8")
        self.assertIn("no space named", d.error("space", "go", "nowhere"))

    def test_next_and_prev_walk_numbers_first_then_the_rest(self):
        d = self.daemon
        one = self.frame(-800, 450, 800, -450, "One")
        two = self.frame(3000, 450, 4600, -450, "Two")
        loose = self.frame(0, -2000, 1600, -2900, "Loose")
        d.ok("space", "assign", "2", one)
        d.ok("space", "assign", "1", two)
        seen = [d.ok("space", "next")["space"] for _ in range(4)]
        self.assertEqual(seen, [loose, two, one, loose], "from the frame around the view, then on, wrapping")
        self.assertEqual(d.ok("space", "prev")["space"], one)
        self.arrive(0, 0)

    def test_send_puts_the_window_in_a_free_spot_and_follow_goes_along(self):
        d = self.daemon
        frame = self.frame(2000, 600, 3400, -400)
        d.ok("space", "assign", "5", frame)
        area = [2000 + 32, -600 + 32, 1400 - 64, 1000 - 64]
        first, _ = self.window("First", size=(500, 300))
        second, _ = self.window("Second", size=(400, 300), at=(-300, 0))
        before = self.rects()
        self.focus(first)
        self.assertEqual(d.error("space", "send", "8"), "no frame is space 8; make one with: space assign 8")
        sent = d.ok("space", "send", "5")
        self.assertEqual(sent["window"], first)
        self.focus(second)
        d.ok("space", "send", "5", "--follow")
        rects = self.settled(lambda r: inside(r["First"], area) and inside(r["Second"], area))
        self.assertFalse(overlaps(rects["First"], rects["Second"]), rects)
        self.assertEqual(rects["First"][2:], before["First"][2:], "a window keeps its size")
        self.assertEqual(rects["Second"][2:], before["Second"][2:])
        self.arrive(2700, 100, 0.9)

    def test_a_named_space_is_made_on_demand_and_toggles_like_a_scratchpad(self):
        d = self.daemon
        window, _ = self.window("Note", size=(400, 300), at=(200, 0))
        self.frame(1000, 400, 1600, 0)
        self.focus(window)
        d.ok("space", "send", "minimized", "--create")
        made = self.spaces()["minimized"]
        self.assertEqual(made["rect"][2:], [1600, 900], "as big as the view at zoom 1")
        self.assertGreaterEqual(made["rect"][0], 1600 + 200, "clear of everything already there")
        self.assertEqual(made["windows"], [window])
        self.assertEqual(self.view(), ([0.0, 0.0], 1.0), "minimizing leaves the view alone")
        went = d.ok("space", "go", "scratchpad", "--create")
        pad = self.spaces()["scratchpad"]
        self.assertGreaterEqual(pad["rect"][0], made["rect"][0] + made["rect"][2])
        self.arrive(pad["rect"][0] + 800, pad["rect"][1] - 450)
        self.assertFalse(went["returned"])
        self.assertTrue(d.ok("space", "go", "scratchpad", "--create")["returned"])
        self.arrive(0, 0)
        self.assertEqual(len(d.ok("space", "list")), 3, "a second press makes no second space")
        self.assertIn("--create", d.error("space", "go", "3", "--create"))

    def test_tile_lays_the_windows_of_a_space_out_in_a_grid(self):
        d = self.daemon
        frame = self.frame(-800, 450, 800, -450, "Desk")
        titles = ("A", "B", "C")
        for index, title in enumerate(titles):
            self.window(title, size=(500 + 40 * index, 320), at=(-300 + 250 * index, 60 * index - 60))
        outside, _ = self.window("Outside", size=(300, 200), at=(3000, 0))
        far = self.rects()["Outside"]
        tiled = d.ok("space", "tile", "Desk")
        self.assertEqual((tiled["space"], tiled["columns"], len(tiled["windows"])), (frame, 2, 3))
        area = [-800 + 32, -450 + 32, 1600 - 64, 900 - 64]
        rects = self.settled(lambda r: all(inside(r[t], area) for t in titles))
        for i, a in enumerate(titles):
            for b in titles[i + 1:]:
                self.assertFalse(overlaps(rects[a], rects[b]), f"{a} {rects[a]} and {b} {rects[b]}")
        cells = [rects[t] for t in titles]
        self.assertEqual(min(c[0] for c in cells), area[0])
        self.assertEqual(min(c[1] for c in cells), area[1])
        self.assertEqual(max(c[0] + c[2] for c in cells), area[0] + area[2], "the grid reaches the far edges")
        self.assertEqual(max(c[1] + c[3] for c in cells), area[1] + area[3])
        self.assertEqual(rects["B"][:2], area[:2], "the left one of the top two takes the first cell")
        self.assertEqual(rects["Outside"], far, "a window outside the space stays put")
        self.assertIsNotNone(outside)
        d.ok("space", "go", "Desk")
        again = d.ok("space", "tile")
        self.assertEqual(again["space"], frame, "the current space by default")
        time.sleep(0.5)
        self.assertEqual(self.rects(), rects, "tiling a tiled space changes nothing")

    def test_fit_takes_an_id(self):
        d = self.daemon
        frame = self.frame(4000, 900, 7200, -900)
        fitted = d.ok("fit", str(frame))
        self.assertEqual((fitted["center"], fitted["zoom"]), ([5600.0, 0.0], 0.5))
        self.arrive(5600, 0, 0.5)
        self.assertIn("no annotation", d.error("fit", "999"))
