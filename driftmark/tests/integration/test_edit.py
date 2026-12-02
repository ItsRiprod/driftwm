from harness import StackCase, wait_for


class Editing(StackCase):
    def rect(self, *extra):
        return self.daemon.ok("mark", "rect", "--from", "0,0", "--to", "100,-60", *extra)["id"]

    def test_set_restyles_the_selection_or_a_named_annotation(self):
        d = self.daemon
        first, second = self.rect(), self.rect()
        d.ok("set", "--color", "red", "--width", "xl", "--fill")
        d.ok("set", first, "--color", "#11223380")
        objects = d.objects()
        self.assertEqual((objects[second]["color"], objects[second]["width"]), ("#ff453a", 10.0))
        self.assertTrue(objects[second]["shape"]["rect"]["fill"])
        self.assertEqual(objects[first]["color"], "#11223380")
        d.ok("set", second, "--no-fill")
        self.assertFalse(d.objects()[second]["shape"]["rect"]["fill"])
        self.assertEqual(d.error("set", "99", "--color", "red"), "there is no annotation 99")
        d.ok("select", "none")
        self.assertEqual(d.error("set", "--color", "red"), "nothing is selected")

    def test_the_pen_styles_new_marks_and_the_selection(self):
        d = self.daemon
        first = self.rect()
        self.assertEqual(d.ok("pen", "--color", "green", "--width", "l"), {"color": "#30d158", "width": 6.0, "route": None, "lang": None, "restyled": 1})
        self.assertEqual(d.objects()[first]["color"], "#30d158")
        second = self.rect()
        self.assertEqual((d.objects()[second]["color"], d.objects()[second]["width"]), ("#30d158", 6.0))
        d.ok("pen", "--reset")
        third = self.rect()
        self.assertEqual((d.objects()[third]["color"], d.objects()[third]["width"]), ("#ffd60a", 4.0))
        stroke = d.ok("mark", "freehand", "--points", "0,0 9,9", "--color", "blue")["id"]
        self.assertEqual(d.objects()[stroke]["color"], "#0a84ff73", "a highlighter is translucent")

    def test_duplicate_remove_and_clear(self):
        d = self.daemon
        first = self.rect()
        (copy,) = d.ok("dup")["ids"]
        objects = d.objects()
        self.assertEqual(objects[copy]["shape"]["rect"]["rect"], {"x": 24.0, "y": -24.0, "w": 100.0, "h": 60.0})
        self.assertTrue(objects[copy]["selected"])
        self.assertEqual(d.ok("rm", "selected"), {"removed": [copy]})
        self.assertEqual(list(d.objects()), [first])
        self.rect()
        self.assertEqual(d.ok("clear"), {"removed": 2})
        self.assertEqual(d.ok("clear"), {"removed": 0})
        self.assertEqual(self.stack.resolved(), {})

    def group(self):
        d = self.daemon
        first = self.rect()
        second = d.ok("mark", "rect", "--from", "300,0", "--to", "400,-60", "--color", "blue")["id"]
        arrow = d.ok("arrow", "--from", f"item:{first}", "--to", f"item:{second}")["id"]
        return first, second, arrow

    def test_set_on_several_changes_what_each_option_fits(self):
        d = self.daemon
        first, second, arrow = self.group()
        self.assertEqual(d.ok("select", first, arrow), {"selection": [first, arrow]})
        undo = d.ok("status")["undo"]
        self.assertEqual(d.ok("set", "--heads", "both"), {"changed": 1, "ids": [arrow]})
        self.assertEqual(d.ok("set", "--fill", "--color", "red"), {"changed": 2, "ids": [first, arrow]})
        objects = d.objects()
        self.assertTrue(objects[first]["shape"]["rect"]["fill"])
        self.assertEqual(objects[arrow]["shape"]["connector"]["heads"], "both")
        self.assertEqual([objects[i]["color"] for i in (first, second, arrow)], ["#ff453a", "#0a84ff", "#ff453a"])
        self.assertEqual(d.ok("status")["undo"], undo + 2, "one undo step per command")
        self.assertEqual(d.error("set", "--size", "s"), "only a note has a text size")
        self.assertEqual(d.ok("pen", "--width", "xl")["restyled"], 2)
        self.assertEqual(d.error("label", "Hi"), "label works on one annotation at a time; 2 are selected")
        self.assertEqual(d.error("edit"), "edit works on one annotation at a time; 2 are selected")

    def test_removing_several_takes_their_arrows_in_one_undo_step(self):
        d = self.daemon
        first, second, arrow = self.group()
        third = self.rect()
        d.ok("select", first, third)
        undo = d.ok("status")["undo"]
        self.assertEqual(d.ok("rm", "selected"), {"removed": [first, third], "arrows": [arrow]})
        self.assertEqual(list(d.objects()), [second])
        self.assertEqual(d.ok("status")["selection"], [])
        self.assertEqual(d.ok("status")["undo"], undo + 1)
        d.ok("undo")
        self.assertEqual(sorted(d.objects()), [first, second, arrow, third])
        self.assertEqual(d.ok("rm", second, third), {"removed": [second, third], "arrows": [arrow]})
        self.assertEqual(list(d.objects()), [first])
        self.assertIn("stands alone", d.error("rm", first, "selected"))

    def test_duplicating_several_copies_their_arrows_onto_the_copies_in_one_undo_step(self):
        d = self.daemon
        first, second, arrow = self.group()
        d.ok("select", first, second, arrow)
        undo = d.ok("status")["undo"]
        copies = d.ok("dup")["ids"]
        self.assertEqual(len(copies), 3)
        objects = d.objects()
        a, b, joined = copies
        self.assertEqual(objects[a]["shape"]["rect"]["rect"], {"x": 24.0, "y": -24.0, "w": 100.0, "h": 60.0})
        self.assertEqual(objects[joined]["shape"]["connector"]["from"], {"item": a})
        self.assertEqual(objects[joined]["shape"]["connector"]["to"], {"item": b})
        self.assertEqual(d.ok("status")["selection"], copies)
        self.assertEqual(d.ok("status")["undo"], undo + 1)
        wait_for(lambda: self.stack.resolved()[joined]["ends"] is not None, what="the copied arrow to be routed")
        d.ok("undo")
        self.assertEqual(sorted(d.objects()), [first, second, arrow])

    def test_clear_empties_the_board_in_one_undo_step(self):
        d = self.daemon
        self.group()
        undo = d.ok("status")["undo"]
        self.assertEqual(d.ok("clear"), {"removed": 3})
        self.assertEqual(d.ok("status")["undo"], undo + 1)
        d.ok("undo")
        self.assertEqual(len(d.objects()), 3)

    def test_undo_and_redo_walk_every_change(self):
        d = self.daemon
        first = self.rect()
        d.ok("set", "--color", "red")
        d.ok("rm", first)
        d.ok("undo")
        self.assertEqual(d.objects()[first]["color"], "#ff453a")
        d.ok("undo")
        self.assertEqual(d.objects()[first]["color"], "#ffd60a")
        d.ok("undo")
        self.assertEqual(d.objects(), {})
        self.assertEqual(d.error("undo"), "nothing to undo")
        d.ok("redo"), d.ok("redo"), d.ok("redo")
        self.assertEqual(d.objects(), {})
        self.assertEqual(d.error("redo"), "nothing to redo")
        d.ok("undo")
        self.rect()
        self.assertEqual(d.error("redo"), "nothing to redo", "a new change drops the redo history")

    def test_layers_can_be_changed_and_keep_the_mark_in_place(self):
        window, _ = self.window(at=(300, 0))
        d = self.daemon
        mark = d.ok("mark", "rect", "--from", "100,60", "--to", "300,0")["id"]
        place = self.stack.resolved()[mark]["bounds"]
        d.ok("set", "--layer", "attached", "--window", window)
        self.assertEqual(d.objects()[mark]["layer"], "attached")
        self.assertEqual(self.stack.resolved()[mark]["bounds"], place)
        d.ok("set", "--layer", "above")
        self.assertEqual(d.objects()[mark]["layer"], "above")
        self.assertEqual(self.stack.resolved()[mark]["bounds"], place)
        d.ok("set", "--layer", "below")
        self.assertEqual(d.objects()[mark]["shape"]["rect"]["rect"], {"x": 100.0, "y": 60.0, "w": 200.0, "h": 60.0})
        self.assertEqual(d.error("set", "--window", window), "--window goes with --layer attached")

    def test_scale_multiplies_strokes_without_changing_the_board(self):
        d = self.daemon
        mark = self.rect()
        self.assertEqual(self.stack.resolved()[mark]["bounds"]["w"], 104.0)
        self.assertEqual(d.ok("scale", "2"), {"scale": 2.0})
        self.assertEqual(self.stack.resolved()[mark]["bounds"]["w"], 108.0)
        self.assertEqual(d.objects()[mark]["width"], 4.0)
        self.assertIn("0.25 to 8", d.error("scale", "0"))
        self.assertEqual(d.ok("scale"), {"scale": 2.0})
