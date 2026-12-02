import time

from harness import YELLOW, StackCase, near, wait_for

LASER = (255, 59, 48)


class Presenting(StackCase):
    def box(self):
        return self.daemon.ok("mark", "rect", "--from", "-600,250", "--to", "-400,150")["id"]

    def test_locked_annotations_ignore_the_pointer(self):
        d = self.daemon
        box = self.box()
        self.assertEqual(d.ok("lock"), {"locked": True})
        self.assertEqual(d.ok("status")["selection"], [], "locking clears the selection")
        locked = "annotations are locked; unlock them to select"
        for command in (["select"], ["select", str(box)], ["rm", "selected"], ["session", "save"]):
            self.assertEqual(d.error(*command), locked)
        self.stack.input("click", 300, 200)
        self.stack.input("drag", 300, 200, 400, 300)
        time.sleep(0.3)
        self.stack.camera(0, 0)
        self.assertEqual(d.ok("status")["selection"], [])
        self.assertEqual(d.objects()[box]["shape"]["rect"]["rect"]["x"], -600.0)
        before = self.stack.shot()
        process = d.background("mark", "rect")
        during = self.stack.shot()
        self.assertEqual(during.getpixel((900, 700)), before.getpixel((900, 700)))
        self.assertEqual(during.getpixel((300, 200)), before.getpixel((300, 200)), "a locked pick does not dim the screen")
        self.stack.input("drag", 800, 500, 900, 600)
        self.assertEqual(d.finish(process), {"id": 2}, "drawing still works while locked")
        self.assertEqual(d.ok("toggle", "lock"), {"locked": False})
        self.stack.input("click", 300, 200)
        wait_for(lambda: d.ok("status")["selection"] == [box], what="clicks to select again")

    def test_hide_and_show(self):
        d = self.daemon
        self.box()
        self.assertEqual(d.ok("hide"), {"hide": True})
        self.assertEqual(self.stack.resolved(), {})
        self.assertFalse(near(self.stack.shot().getpixel((300, 200)), YELLOW))
        self.assertEqual(len(d.objects()), 1, "hiding keeps the board")
        self.box()
        self.assertEqual(self.stack.resolved(), {}, "new annotations stay hidden too")
        self.assertEqual(d.ok("toggle", "hide"), {"hide": False})
        self.assertEqual(len(self.stack.resolved()), 2)
        self.assertEqual(d.ok("show"), {"hide": False})

    def test_the_laser_follows_the_pointer_and_fades(self):
        d = self.daemon
        self.assertEqual(d.ok("laser"), {"laser": True})
        for x in (300, 400, 500, 600):
            self.stack.input("move", x, 500)
        image = self.stack.shot()
        self.assertTrue(near(image.getpixel((600, 500)), LASER, 60), "a dot sits under the pointer")
        time.sleep(1.0)
        image = self.stack.shot()
        self.assertTrue(near(image.getpixel((600, 500)), LASER, 60), "the dot stays while the pointer rests")
        self.assertFalse(near(image.getpixel((450, 500)), LASER, 90), "the trail fades")
        self.assertEqual(d.ok("laser", "off"), {"laser": False})
        self.assertFalse(near(self.stack.shot().getpixel((600, 500)), LASER, 60))
        self.assertEqual(d.ok("toggle", "laser"), {"laser": True})
        self.assertEqual(d.ok("status")["laser"], True)
        self.assertIn("is not on or off", d.error("laser", "maybe"))

    def test_fit_moves_the_view_to_the_board_or_the_selection(self):
        d = self.daemon
        self.assertEqual(d.error("fit"), "there is nothing shown to fit the view to")
        near_box = self.box()
        far = d.ok("mark", "rect", "--from", "2600,250", "--to", "2800,150")["id"]
        fitted = d.ok("fit")
        self.assertLess(fitted["zoom"], 1.0)
        self.assertFalse(fitted["whole"], "driftwm does not zoom out far enough for this board")
        self.assertAlmostEqual(fitted["center"][0], 1100.0, delta=0.01)
        self.assertAlmostEqual(fitted["center"][1], 200.0, delta=0.01)
        wait_for(lambda: abs(self.stack.state()["outputs"][0]["zoom"] - fitted["zoom"]) < 0.01, what="the zoom to arrive")
        d.ok("select", far)
        selected = d.ok("fit", "selected")
        self.assertEqual((selected["zoom"], selected["whole"]), (1.0, True))
        self.assertAlmostEqual(selected["center"][0], 2700.0, delta=0.01)
        d.ok("select", "none")
        self.assertEqual(d.error("fit", "selected"), "nothing is selected")
        self.assertIsNotNone(near_box)
