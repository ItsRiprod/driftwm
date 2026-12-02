import subprocess
import time

from harness import StackCase, near, wait_for


class Notes(StackCase):
    def note(self, arrow=None):
        return self.daemon.objects()[arrow]["shape"]["note"]

    def text(self, note):
        return self.note(note)["text"]

    def type_note(self, x, y, text, *args):
        self.stack.input("move", x, y)
        note = self.daemon.ok("note", *args)["id"]
        self.stack.input("type", text)
        return note

    def test_scripted_notes_are_plain_or_sticky_and_sized(self):
        d = self.daemon
        plain = d.ok("note", "--at", "-700,380", "--text", "onTick() runs\nevery frame")["id"]
        sticky = d.ok("note", "--sticky", "--at", "-700,250", "--text", "paper", "--size", "xl")["id"]
        objects = d.objects()
        self.assertEqual((objects[plain]["kind"], objects[plain]["color"], objects[plain]["size"]), ("note", "#ffffff", 18.0))
        self.assertEqual(objects[plain]["shape"], {"note": {"at": [-700.0, 380.0], "text": "onTick() runs\nevery frame", "style": "plain"}})
        self.assertEqual((objects[sticky]["color"], objects[sticky]["size"], objects[sticky]["shape"]["note"]["style"]), ("#ffd60a", 32.0, "sticky"))
        resolved = self.stack.resolved()
        self.assertEqual((resolved[plain]["bounds"]["x"], resolved[plain]["bounds"]["y"]), (-700.0, -380.0))
        self.assertGreater(resolved[plain]["bounds"]["h"], 40.0, "two lines of text")
        self.assertGreater(resolved[sticky]["bounds"]["h"], 40.0, "one line of extra large text")
        before = resolved[plain]["bounds"]["h"]
        d.ok("set", plain, "--size", "s")
        self.assertLess(self.stack.resolved()[plain]["bounds"]["h"], before)
        self.assertIn("is not a text size", d.error("note", "--at", "0,0", "--text", "x", "--size", "huge"))
        self.assertEqual(d.error("set", sticky, "--fill"), "this note cannot be filled")
        box = d.ok("mark", "rect", "--from", "0,0", "--to", "50,-50")["id"]
        self.assertEqual(d.error("set", box, "--size", "l"), "only a note has a text size")
        image = self.stack.shot()
        self.assertTrue(near(image.getpixel((102, 202)), (255, 214, 10)), "the sticky card is drawn in its color")

    def test_a_note_is_typed_at_the_pointer_and_undone_in_one_step(self):
        d = self.daemon
        undo = d.ok("status")["undo"]
        note = self.type_note(300, 700, "typed here")
        self.assertEqual(self.text(note), "", "the board gets the text when typing ends")
        self.stack.input("key", "Return")
        self.stack.input("type", "second line")
        self.stack.input("key", "Escape")
        wait_for(lambda: self.text(note) == "typed here\nsecond line", what="the typed text")
        shape = self.note(note)
        self.assertAlmostEqual(shape["at"][0], -500, delta=0.01)
        self.assertAlmostEqual(shape["at"][1], -250, delta=0.01)
        self.assertEqual(d.ok("status")["undo"], undo + 1)
        d.ok("undo")
        self.assertEqual(d.objects(), {})

    def test_an_empty_new_note_leaves_no_trace(self):
        d = self.daemon
        undo = d.ok("status")["undo"]
        self.stack.input("move", 300, 700)
        d.ok("note", "--sticky")
        self.stack.input("type", "  ")
        self.stack.input("key", "Escape")
        wait_for(lambda: d.objects() == {}, what="the empty note to go")
        self.assertEqual(d.ok("status")["undo"], undo)
        kept = d.ok("note", "--at", "0,0", "--text", "kept")["id"]
        d.ok("edit", kept)
        self.stack.input("key", "ctrl+a", "BackSpace", "Escape")
        wait_for(lambda: d.objects() == {}, what="the emptied note to go")
        d.ok("undo")
        self.assertEqual(self.text(kept), "kept", "emptying an existing note can be undone")

    def test_a_note_made_over_a_window_attaches_to_it(self):
        window, _ = self.window(at=(300, 0))
        d = self.daemon
        note = self.type_note(1000, 500, "on the window")
        self.stack.input("key", "Escape")
        wait_for(lambda: self.text(note) == "on the window", what="the typed text")
        item = d.objects()[note]
        self.assertEqual((item["layer"], item["window"]["id"]), ("attached", window))
        before = self.stack.resolved()[note]["bounds"]
        self.stack.move(window, 100, 100)
        after = self.stack.resolved()[note]["bounds"]
        self.assertEqual((after["x"] - before["x"], after["y"] - before["y"]), (-200.0, -100.0))
        free = d.ok("note", "--at", "200,0", "--text", "under the window", "--layer", "below")["id"]
        self.assertEqual(d.objects()[free]["layer"], "below")

    def test_selection_clipboard_and_cursor_keys_edit_the_text(self):
        d = self.daemon
        note = self.type_note(300, 700, "Hello note")
        self.stack.input("key", "shift+Left", "shift+Left", "shift+Left", "shift+Left")
        self.stack.input("type", "World")
        self.stack.input("key", "shift+Home", "ctrl+c", "End", "Return", "ctrl+v", "ctrl+v")
        self.stack.input("key", "Home", "Delete", "Delete", "Escape")
        wait_for(lambda: self.text(note) != "", what="the typed text")
        self.assertEqual(self.text(note), "Hello World\nllo WorldHello World")
        d.ok("edit", note)
        subprocess.run(["wl-copy", "from another app"], env=self.stack.env, check=True, timeout=5)
        time.sleep(0.3)
        self.stack.input("key", "ctrl+a", "ctrl+v")
        time.sleep(0.3)
        self.stack.input("key", "Escape")
        wait_for(lambda: self.text(note) == "from another app", what="the pasted text")

    def test_double_clicking_edits_and_clicks_place_the_cursor_or_finish(self):
        d = self.daemon
        note = d.ok("note", "--at", "-600,250", "--text", "abcdef", "--size", "xl")["id"]
        bounds = self.stack.resolved()[note]["bounds"]
        left, top = round(bounds["x"] + 800), round(bounds["y"] + 450)
        middle = top + round(bounds["h"] / 2)
        self.stack.input("click", left + 30, middle)
        self.stack.input("click", left + 30, middle)
        self.stack.input("type", "X")
        self.stack.input("click", left + 6, middle)
        self.stack.input("type", "Y")
        self.stack.input("click", 1200, 700)
        wait_for(lambda: self.text(note) != "abcdef", what="the edit to finish on a click elsewhere")
        text = self.text(note)
        self.assertTrue(text.startswith("Y"), text)
        self.assertTrue(text.endswith("X"), text)
        self.assertEqual(sorted(text), sorted("abcdefXY"))

    def test_titles_and_labels_are_typed_in_place(self):
        d = self.daemon
        frame = d.ok("mark", "frame", "--from", "-600,300", "--to", "-200,100")["id"]
        arrow = d.ok("arrow", "--from", "0,200", "--to", "400,200", "--label", "calls")["id"]
        box = d.ok("mark", "rect", "--from", "0,0", "--to", "100,-60")["id"]
        d.ok("edit", frame)
        self.stack.input("type", "Config")
        self.stack.input("key", "Return")
        wait_for(lambda: d.objects()[frame]["shape"]["frame"]["title"] == "Config", what="the typed title")
        d.ok("edit", arrow)
        self.stack.input("key", "ctrl+a")
        self.stack.input("type", "returns")
        self.stack.input("key", "Return")
        wait_for(lambda: d.objects()[arrow]["shape"]["connector"]["label"] == "returns", what="the typed label")
        self.assertEqual(d.error("edit", box), "a rectangle has no text to edit")
        d.ok("select", "none")
        self.assertEqual(d.error("edit"), "nothing is selected")

    def test_an_arrow_attaches_to_a_notes_text(self):
        d = self.daemon
        note = d.ok("note", "--at", "-600,200", "--text", "start here")["id"]
        arrow = d.ok("arrow", "--from", f"item:{note}", "--to", "200,190")["id"]
        bounds = self.stack.resolved()[note]["bounds"]
        start = self.stack.resolved()[arrow]["ends"][0]
        self.assertAlmostEqual(start[0], bounds["x"] + bounds["w"] + 4, delta=0.01)
        d.ok("edit", note)
        self.stack.input("type", " and keep going further")
        self.stack.input("key", "Escape")
        wait_for(lambda: self.stack.resolved()[arrow]["ends"][0][0] > start[0] + 50, what="the arrow to follow the longer note")

    def test_typing_in_a_note_does_not_reach_the_application(self):
        self.window(at=(300, 0))
        self.stack.input("click", 1000, 285)
        self.stack.input("type", "app")
        note = self.type_note(300, 700, "for the note only")
        time.sleep(0.2)
        image = self.stack.shot()
        typed = [x for x in range(846, 1100) if sum(image.getpixel((x, 286))) < 300]
        self.stack.input("key", "Escape")
        self.stack.input("type", " more")
        time.sleep(0.2)
        image = self.stack.shot()
        after = [x for x in range(846, 1100) if sum(image.getpixel((x, 286))) < 300]
        self.assertGreater(max(after), max(typed), "typing reaches the application again after Escape")
        self.assertLess(max(typed), 900, "only the three letters typed before the note are in the field")
        self.assertEqual(self.text(note), "for the note only")
