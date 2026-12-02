from harness import wait_for
from test_spaces import SpaceCase

GAP = 12
PAD = 32


def halves(rect):
    x, y, w, h = rect
    if w >= h:
        first = round((w - GAP) / 2)
        return [x, y, first, h], [x + first + GAP, y, w - GAP - first, h]
    first = round((h - GAP) / 2)
    return [x, y, w, first], [x, y + first + GAP, w, h - GAP - first]


class Layout(SpaceCase):
    def desk(self):
        return self.frame(-800, 450, 800, -450, "Desk")

    def lone(self, title="First", size=(1000, 600), at=(0, 0)):
        window, child = self.window(title, size=size, at=at)
        self.focus(window)
        return window, child

    def test_a_new_window_splits_the_focused_one_and_closing_it_gives_the_space_back(self):
        self.desk()
        self.lone()
        before = self.rects()["First"]
        left, right = halves(before)
        _, child = self.window("Second", size=(400, 300))
        self.settled(lambda r: r["First"] == left and r["Second"] == right)
        self.stack.close(child)
        self.settled(lambda r: "Second" not in r and r["First"] == before)

    def test_a_window_outside_any_frame_is_not_split(self):
        self.desk()
        self.lone(at=(3000, 0))
        before = self.rects()["First"]
        self.window("Second", size=(400, 300))
        rects = self.settled(lambda r: "Second" in r)
        self.assertEqual(rects["First"], before)
        self.assertEqual(rects["Second"][2:], [400, 300])

    def test_three_windows_dwindle_and_the_two_that_span_a_closed_one_grow(self):
        self.desk()
        _, first = self.lone()
        whole = self.rects()["First"]
        left, right = halves(whole)
        second, _ = self.window("Second", size=(400, 300))
        self.settled(lambda r: r["First"] == left and r["Second"] == right)
        self.focus(second)
        top, bottom = halves(right)
        self.window("Third", size=(400, 300))
        self.settled(lambda r: r["Second"] == top and r["Third"] == bottom)
        self.stack.close(first)
        wide = lambda cell: [whole[0], cell[1], whole[2], cell[3]]
        self.settled(lambda r: "First" not in r and r["Second"] == wide(top) and r["Third"] == wide(bottom))

    def test_move_gives_the_window_a_half_of_its_frame_and_stacks_the_rest(self):
        d = self.daemon
        self.desk()
        a, _ = self.lone("A", size=(500, 300), at=(-300, 100))
        self.window("B", size=(400, 300))
        self.window("C", size=(400, 300))
        self.settled(lambda r: len(r) == 3)
        self.focus(a)
        moved = d.ok("space", "move", "right")
        self.assertEqual((moved["window"], len(moved["others"])), (a, 2))
        inner = [-800 + PAD, -450 + PAD, 1600 - 2 * PAD, 900 - 2 * PAD]
        left, right = halves(inner)
        rects = self.settled(lambda r: r["A"] == right)
        rest = sorted((rects["B"], rects["C"]), key=lambda cell: cell[1])
        self.assertEqual([cell[0] for cell in rest], [left[0], left[0]])
        self.assertEqual([cell[2] for cell in rest], [left[2], left[2]])
        self.assertEqual(rest[0][1], left[1])
        self.assertEqual(rest[1][1] - (rest[0][1] + rest[0][3]), GAP)
        self.assertEqual(rest[1][1] + rest[1][3], left[1] + left[3])
        d.ok("space", "move", "up")
        self.settled(lambda r: r["A"] == [inner[0], inner[1], inner[2], round((inner[3] - GAP) / 2)])

    def test_move_outside_a_frame_uses_the_screen(self):
        d = self.daemon
        self.lone(size=(600, 400))
        d.ok("space", "move", "left")
        area = [-800 + GAP, -450 + GAP, 1600 - 2 * GAP, 900 - 2 * GAP]
        self.settled(lambda r: r["First"] == halves(area)[0])

    def test_frames_are_reached_by_direction_and_a_window_goes_along(self):
        d = self.daemon
        self.desk()
        east = self.frame(1200, 450, 2800, -450, "East")
        self.frame(-800, -650, 800, -1550, "South")
        window, _ = self.lone(size=(600, 400))
        d.ok("space", "go", "right")
        self.arrive(2000, 0)
        self.assertIn("no frame to the right of", d.error("space", "go", "right"))
        d.ok("space", "go", "left")
        self.arrive(0, 0)
        d.ok("space", "go", "down")
        self.arrive(0, -1100)
        self.assertIn("no frame below", d.error("space", "go", "down"))
        d.ok("space", "go", "up")
        self.arrive(0, 0)
        sent = d.ok("space", "send", "right", "--follow")
        self.assertEqual((sent["space"], sent["window"]), (east, window))
        self.arrive(2000, 0)
        self.settled(lambda r: 1200 <= r["First"][0] and r["First"][0] + r["First"][2] <= 2800)
        self.stack.camera(2300, 100, 0.7)
        d.ok("space", "go", "here")
        self.arrive(2000, 0)

    def test_sending_into_a_frame_with_windows_splits_the_largest_and_leaves_no_hole(self):
        d = self.daemon
        self.lone("Host", size=(900, 500), at=(2000, 0))
        first, _ = self.lone("First", size=(1000, 600), at=(0, 0))
        self.desk()
        east = self.frame(1200, 450, 2800, -450, "East")
        home, whole = self.rects()["Host"], self.rects()["First"]
        self.window("Second", size=(400, 300))
        left, right = halves(whole)
        self.settled(lambda r: r["First"] == left and r["Second"] == right)
        self.focus(first)
        self.assertEqual(d.ok("space", "send", "East")["space"], east)
        keep, new = halves(home)
        self.settled(lambda r: r["Host"] == keep and r["First"] == new and r["Second"] == whole)

    def test_assign_numbers_the_frame_in_view_and_the_view_page_moves_with_the_view(self):
        d = self.daemon
        desk = self.desk()
        d.ok("select", "none")
        self.assertEqual(d.ok("space", "assign", "2"), {"space": desk, "slot": 2})
        self.stack.camera(4000, 0)
        self.assertIn("select a frame or go into one", d.error("space", "assign", "4"))
        made = d.ok("space", "assign", "3", "--view")["space"]
        self.assertEqual(self.spaces()["Space 3"]["rect"], [4000 - 800, 450, 1600, 900])
        self.stack.camera(8000, 200)
        self.assertEqual(d.ok("space", "assign", "3", "--view")["space"], made, "the view page moves instead of doubling")
        self.assertEqual(self.spaces()["Space 3"]["rect"], [8000 - 800, 650, 1600, 900])
        self.assertEqual(len(d.ok("space", "list")), 2)
        d.ok("undo")
        self.assertEqual(self.spaces()["Space 3"]["rect"], [4000 - 800, 450, 1600, 900])
        self.stack.camera(0, 0)
        self.assertEqual(d.ok("space", "assign", "3", "--view")["space"], made)
        d.ok("label", "Mail", "--id", str(made))
        self.stack.camera(4000, 0)
        other = d.ok("space", "assign", "3", "--view")["space"]
        self.assertNotEqual(other, made, "a renamed frame keeps its place and only loses the number")
        self.assertIsNone(self.spaces()["Mail"]["slot"])
