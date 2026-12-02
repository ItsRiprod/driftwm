from harness import StackCase, near, wait_for

PANEL = (43, 48, 59)
GRAY = (142, 142, 147)


class Code(StackCase):
    def note(self, item):
        return self.daemon.objects()[item]["shape"]["note"]

    def test_a_scripted_code_block_is_a_dark_panel_with_its_language_above_it(self):
        d = self.daemon
        block = d.ok("code", "--lang", "Rust", "--at", "-700,250", "--text", "fn main() {\n    run();\n}")["id"]
        item = d.objects()[block]
        self.assertEqual((item["kind"], item["color"], item["size"]), ("note", "#8e8e93", 18.0))
        self.assertEqual(
            item["shape"],
            {"note": {"at": [-700.0, 250.0], "text": "fn main() {\n    run();\n}", "style": "code", "lang": "rust"}},
        )
        bounds = self.stack.resolved()[block]["bounds"]
        self.assertGreater(bounds["h"], 3 * 18 + 20, "three lines inside the padded panel")
        image = self.stack.shot()
        self.assertTrue(near(image.getpixel((110, 210)), PANEL), "the panel is drawn behind the code")
        right = round(bounds["x"] + bounds["w"] + 800)
        self.assertTrue(near(image.getpixel((right - 4, 185)), GRAY), "the language label sits above the right edge")

    def test_the_language_is_set_afterwards_and_only_on_a_code_block(self):
        d = self.daemon
        block = d.ok("code", "--at", "0,0", "--text", "x := 1")["id"]
        note = d.ok("note", "--at", "0,200", "--text", "prose")["id"]
        self.assertNotIn("lang", self.note(block))
        self.assertEqual(d.ok("set", block, "--lang", "Go")["changed"], 1)
        self.assertEqual(self.note(block)["lang"], "go")
        self.assertEqual(d.ok("status")["pen"]["lang"], "go", "the next code block uses it")
        self.assertEqual(d.error("set", note, "--lang", "go"), "only a code block has a language")
        self.assertIn("is not a language name", d.error("set", block, "--lang", "two words"))
        self.assertIn("is not a language name", d.error("code", "--at", "0,0", "--text", "x", "--lang", "a/b"))
        later = d.ok("code", "--at", "300,0", "--text", "y := 2")["id"]
        self.assertEqual(self.note(later)["lang"], "go")
        d.ok("undo")
        d.ok("undo")
        self.assertNotIn("lang", self.note(block), "setting the language is one undo step")

    def test_a_typed_fence_names_the_language_and_tab_indents(self):
        d = self.daemon
        self.stack.input("move", 300, 700)
        block = d.ok("code")["id"]
        self.stack.input("type", "```py")
        self.stack.input("key", "Return")
        self.stack.input("type", "if ready:")
        self.stack.input("key", "Return", "Tab")
        self.stack.input("type", "go()")
        self.stack.input("key", "Return")
        self.stack.input("type", "done()")
        self.stack.input("key", "shift+Tab", "Escape")
        wait_for(lambda: self.note(block)["text"] != "", what="the typed code")
        shape = self.note(block)
        self.assertEqual((shape["text"], shape["lang"]), ("if ready:\n    go()\ndone()", "py"))
        self.assertEqual(d.ok("status")["pen"]["lang"], "py")

    def test_a_shebang_names_the_language_and_an_empty_block_leaves_no_trace(self):
        d = self.daemon
        script = d.ok("code", "--lang", "rust", "--at", "0,0", "--text", "#!/usr/bin/env bash\necho hi")["id"]
        self.assertEqual(self.note(script)["lang"], "bash")
        self.assertEqual(d.ok("status")["pen"]["lang"], "rust", "a shebang is not a choice to remember")
        undo = d.ok("status")["undo"]
        self.stack.input("move", 300, 700)
        d.ok("code")
        self.stack.input("type", "```js")
        self.stack.input("key", "Escape")
        wait_for(lambda: len(d.objects()) == 1, what="the block holding only a fence to go")
        self.assertEqual(d.ok("status")["undo"], undo)
