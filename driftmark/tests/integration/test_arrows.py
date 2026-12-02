from harness import Daemon, StackCase, wait_for


class Arrows(StackCase):
    def windows(self):
        editor, _ = self.window("Editor", size=(400, 300), at=(-450, 150))
        game, _ = self.window("Game", size=(300, 200), at=(450, 150))
        return editor, game

    def ends(self, arrow):
        return self.stack.resolved()[arrow]["ends"]

    def connector(self, arrow):
        return self.daemon.objects()[arrow]["shape"]["connector"]

    def test_an_arrow_joins_the_facing_sides_and_follows_its_windows(self):
        editor, game = self.windows()
        d = self.daemon
        arrow = d.ok("arrow", "--from", f"window:{editor}", "--to", f"window:{game}")["id"]
        item = d.objects()[arrow]
        self.assertEqual((item["kind"], item["layer"], item["color"], item["width"]), ("arrow", "below", "#0a84ff", 4.0))
        self.assertEqual(self.connector(arrow), {
            "from": {"window": editor}, "to": {"window": game},
            "route": "straight", "heads": "end", "dashed": False, "label": "",
        })
        self.assertEqual(self.ends(arrow), [[-246.0, -150.0], [296.0, -150.0]])
        self.stack.move(game, 450, -50)
        self.assertEqual(self.ends(arrow), [[-246.0, -150.0], [296.0, 50.0]])
        self.stack.move(editor, 450, -500)
        self.assertEqual(self.ends(arrow), [[450.0, 346.0], [450.0, 154.0]], "stacked windows join top to bottom")

    def test_points_items_and_windows_can_all_be_ends(self):
        editor, _ = self.windows()
        d = self.daemon
        box = d.ok("mark", "rect", "--from", "-100,-200", "--to", "100,-300")["id"]
        free = d.ok("arrow", "--from", "-600,-300", "--to", "point:-300,-350")["id"]
        self.assertEqual(self.connector(free)["from"], {"point": [-600.0, -300.0]})
        self.assertEqual(self.ends(free), [[-600.0, 300.0], [-300.0, 350.0]])
        joined = d.ok("arrow", "--from", f"window:{editor}", "--to", f"item:{box}", "--route", "elbow")["id"]
        self.assertEqual(self.connector(joined)["to"], {"item": box})
        self.assertEqual(self.ends(joined)[1], [0.0, 194.0], "it arrives above the box, outside its stroke")
        d.ok("set", box, "--width", "xl")
        self.assertEqual(self.ends(joined)[1], [0.0, 191.0])

    def test_mistakes_are_refused(self):
        d = self.daemon
        box = d.ok("mark", "rect", "--from", "0,0", "--to", "100,-60")["id"]
        arrow = d.ok("arrow", "--from", "0,100", "--to", "200,100")["id"]
        self.assertEqual(d.error("arrow", "--from", f"item:{arrow}", "--to", "0,0"), "an arrow cannot be anchored to another arrow")
        self.assertEqual(d.error("arrow", "--from", f"item:{box}", "--to", f"item:{box}"), "an arrow cannot start and end on the same thing")
        self.assertIn("no window 99", d.error("arrow", "--from", "window:99", "--to", "0,0"))
        self.assertEqual(d.error("arrow", "--from", "item:77", "--to", "0,0"), "there is no annotation 77")
        self.assertIn("is not an end", d.error("arrow", "--from", "left", "--to", "0,0"))
        self.assertEqual(d.error("arrow", "--from", "0,0", "--to", "9,9", "--layer", "attached"), "an arrow is below or above windows, not attached")
        self.assertEqual(d.error("set", arrow, "--layer", "attached"), "an arrow is below or above windows, not attached")
        self.assertEqual(d.error("set", box, "--route", "curve"), "only an arrow has a route, heads and dashes")
        self.assertEqual(d.error("set", arrow, "--fill"), "this arrow cannot be filled")
        self.assertEqual(list(d.objects()), [box, arrow])

    def test_a_window_in_the_way_is_routed_around_unless_the_arrow_is_above(self):
        editor, game = self.windows()
        self.window("Blocker", size=(160, 400), color="#806020", at=(0, 150))
        d = self.daemon
        below = d.ok("arrow", "--from", f"window:{editor}", "--to", f"window:{game}")["id"]
        above = d.ok("arrow", "--from", f"window:{editor}", "--to", f"window:{game}", "--layer", "above")["id"]
        resolved = self.stack.resolved()
        self.assertLess(resolved[above]["bounds"]["h"], 60.0, "an arrow above the windows goes straight over them")
        self.assertGreater(resolved[below]["bounds"]["h"], 150.0, "an arrow below them detours")
        start, end = resolved[below]["ends"]
        self.assertEqual((start[0], end[0]), (-246.0, 296.0))

    def test_ends_sharing_a_side_are_spread_apart(self):
        editor, game = self.windows()
        d = self.daemon
        first = d.ok("arrow", "--from", f"window:{editor}", "--to", f"window:{game}")["id"]
        second = d.ok("arrow", "--from", f"window:{editor}", "--to", f"window:{game}", "--route", "curve")["id"]
        starts = sorted(self.ends(arrow)[0][1] for arrow in (first, second))
        self.assertAlmostEqual(starts[0], -300 + 300 / 3, places=6)
        self.assertAlmostEqual(starts[1], -300 + 600 / 3, places=6)

    def test_style_route_heads_dashes_and_label_can_be_changed(self):
        d = self.daemon
        arrow = d.ok("arrow", "--from", "0,0", "--to", "300,-200", "--label", "calls", "--heads", "both", "--dashed", "--route", "elbow")["id"]
        shape = self.connector(arrow)
        self.assertEqual((shape["label"], shape["heads"], shape["dashed"], shape["route"]), ("calls", "both", True, "elbow"))
        d.ok("set", "--route", "curve", "--heads", "end", "--solid", "--color", "red")
        d.ok("label", "returns")
        shape = self.connector(arrow)
        self.assertEqual((shape["label"], shape["heads"], shape["dashed"], shape["route"]), ("returns", "end", False, "curve"))
        self.assertEqual(d.objects()[arrow]["color"], "#ff453a")
        self.assertEqual(d.ok("pen", "--route", "elbow")["route"], "elbow")
        self.assertEqual(self.connector(arrow)["route"], "elbow", "the pen restyles the selection")
        fresh = d.ok("arrow", "--from", "0,100", "--to", "300,150")["id"]
        self.assertEqual(self.connector(fresh)["route"], "elbow")
        d.ok("pen", "--reset")
        plain = d.ok("arrow", "--from", "0,200", "--to", "300,250")["id"]
        self.assertEqual(self.connector(plain)["route"], "straight")
        level = d.ok("arrow", "--from", "0,-300", "--to", "300,-300")["id"]
        self.assertEqual(self.stack.resolved()[level]["bounds"]["h"], 4.0)
        d.ok("label", "on the line", "--id", level)
        wait_for(lambda: self.stack.resolved()[level]["bounds"]["h"] > 4.0, what="the label chip to be drawn")

    def test_deleting_an_annotation_takes_its_arrows_and_undo_brings_them_back(self):
        d = self.daemon
        box = d.ok("mark", "rect", "--from", "0,0", "--to", "100,-60")["id"]
        other = d.ok("mark", "rect", "--from", "300,0", "--to", "400,-60")["id"]
        joined = d.ok("arrow", "--from", f"item:{box}", "--to", f"item:{other}")["id"]
        free = d.ok("arrow", "--from", "0,200", "--to", "300,200")["id"]
        self.assertEqual(d.ok("rm", box), {"removed": [box], "arrows": [joined]})
        self.assertEqual(list(d.objects()), [other, free])
        d.ok("undo")
        self.assertEqual(list(d.objects()), [box, other, joined, free])
        self.assertIsNotNone(self.stack.resolved()[joined]["ends"])

    def test_an_arrow_is_drawn_by_dragging_or_by_two_clicks(self):
        editor, game = self.windows()
        d = self.daemon
        process = d.background("arrow", "--route", "elbow")
        self.stack.input("drag", 500, 350, 1180, 350)
        arrow = d.finish(process)["id"]
        shape = self.connector(arrow)
        self.assertEqual((shape["from"], shape["to"], shape["route"]), ({"window": editor}, {"window": game}, "elbow"))
        process = d.background("arrow")
        self.stack.input("click", 100, 800)
        self.assertTrue(d.ok("status")["picking"], "one click only sets the start")
        self.stack.input("click", 400, 850)
        free = d.finish(process)["id"]
        shape = self.connector(free)
        self.assertAlmostEqual(shape["from"]["point"][0], -700, delta=0.01)
        self.assertAlmostEqual(shape["to"]["point"][1], -400, delta=0.01)

    def test_an_end_can_be_dragged_onto_a_shape_a_window_or_open_canvas(self):
        editor, _ = self.windows()
        d = self.daemon
        box = d.ok("mark", "rect", "--from", "-620,-200", "--to", "-420,-320")["id"]
        arrow = d.ok("arrow", "--from", "-100,-350", "--to", "200,-350")["id"]
        undo = d.ok("status")["undo"]
        self.stack.input("drag", 1000, 800, 280, 720)
        wait_for(lambda: self.connector(arrow)["to"] == {"item": box}, what="the end to attach to the box")
        self.assertEqual(d.ok("status")["undo"], undo + 1)
        self.stack.input("drag", 700, 800, 500, 350)
        wait_for(lambda: self.connector(arrow)["from"] == {"window": editor}, what="the start to attach to the window")
        start = self.ends(arrow)[0]
        self.stack.input("drag", round(start[0] + 800), round(start[1] + 450), 900, 700)
        wait_for(lambda: "point" in self.connector(arrow)["from"], what="the start to come free")
        self.assertAlmostEqual(self.connector(arrow)["from"]["point"][0], 100, delta=0.01)

    def test_clicking_the_line_selects_and_dragging_it_moves_free_ends(self):
        d = self.daemon
        arrow = d.ok("arrow", "--from", "-400,-200", "--to", "0,-200")["id"]
        d.ok("select", "none")
        self.stack.input("click", 600, 650)
        wait_for(lambda: d.ok("status")["selection"] == [arrow], what="the click to select the arrow")
        self.stack.input("drag", 600, 650, 650, 500)
        wait_for(lambda: self.connector(arrow)["from"]["point"] != [-400.0, -200.0], what="the arrow to move")
        shape = self.connector(arrow)
        self.assertAlmostEqual(shape["from"]["point"][0], -350, delta=0.01)
        self.assertAlmostEqual(shape["to"]["point"][1], -50, delta=0.01)

    def test_an_arrow_hides_while_its_window_is_closed(self):
        editor, child = self.window("Editor", size=(400, 300), at=(-450, 150))
        d = self.daemon
        arrow = d.ok("arrow", "--from", f"window:{editor}", "--to", "300,0")["id"]
        self.stack.close(child)
        wait_for(lambda: d.ok("status")["hidden"] == [arrow], what="the arrow to hide")
        self.assertIsNone(self.stack.resolved().get(arrow))

    def test_arrows_are_saved_with_their_ends(self):
        editor, _ = self.windows()
        d = self.daemon
        box = d.ok("mark", "rect", "--from", "-100,-200", "--to", "100,-300")["id"]
        arrow = d.ok("arrow", "--from", f"window:{editor}", "--to", f"item:{box}", "--label", "kept", "--route", "curve")["id"]
        ends = self.ends(arrow)
        d.run("quit")
        d.process.wait(timeout=5)
        again = Daemon(self.stack, home=d.home).start()
        self.addCleanup(again.stop)
        wait_for(lambda: again.ok("status")["hidden"] == [], what="the arrow to find its window again")
        self.assertEqual(self.ends(arrow), ends)
        self.assertEqual(again.objects()[arrow]["shape"]["connector"]["label"], "kept")
