import json
import os
import shutil
import signal
import tempfile
from pathlib import Path

from harness import PROBE, StackCase, wait_for


class Sessions(StackCase):
    stack_name = "sessions"

    @classmethod
    def setUpClass(cls):
        cls.apps = Path(tempfile.mkdtemp(prefix="driftmark-it-apps-"))
        (cls.apps / "applications").mkdir()
        cls.stack_env = {"XDG_DATA_DIRS": f"{cls.apps}:/usr/local/share:/usr/share"}
        super().setUpClass()
        window, child = cls.stack.window("Probe")
        cls.app = next(w["app_id"] for w in cls.stack.state()["windows"] if w["id"] == window)
        cls.stack.close(child)
        (cls.apps / "applications" / f"{cls.app}.desktop").write_text(
            "[Desktop Entry]\nType=Application\nName=Stack Probe\n"
            f"Exec={PROBE} window --title Relaunched --color #2a3346\n"
        )

    @classmethod
    def tearDownClass(cls):
        super().tearDownClass()
        shutil.rmtree(cls.apps, ignore_errors=True)

    def setUp(self):
        super().setUp()
        self.addCleanup(self.tidy)

    def tidy(self):
        for window in self.stack.state()["windows"]:
            if window.get("suspended"):
                self.stack.ipc({"Close": window["id"]})
            elif window["title"] == "Relaunched" and window.get("pid"):
                os.kill(window["pid"], signal.SIGTERM)
        wait_for(lambda: not any(w.get("suspended") or w["title"] == "Relaunched" for w in self.stack.state()["windows"]),
                 what="the placeholders and launched windows to close")

    def scene(self):
        window, child = self.window("Editor", size=(250, 200), at=(-550, 100))
        d = self.daemon
        frame = d.ok("mark", "frame", "--from", "-700,300", "--to", "-100,-300", "--title", "Work")["id"]
        attached = d.ok("mark", "rect", "--from", "-640,160", "--to", "-560,120", "--window", window)["id"]
        loose = d.ok("mark", "rect", "--from", "-300,-150", "--to", "-200,-250")["id"]
        arrow = d.ok("arrow", "--from", f"item:{loose}", "--to", f"window:{window}")["id"]
        d.ok("mark", "rect", "--from", "200,100", "--to", "300,0")
        return window, child, frame, attached, loose, arrow

    def windows(self):
        return {window["id"]: window for window in self.stack.state()["windows"]}

    def placeholders(self):
        return [window for window in self.stack.state()["windows"] if window.get("suspended")]

    def test_a_frame_is_saved_with_what_lies_inside_it_and_listed(self):
        window, _, frame, *_ = self.scene()
        d = self.daemon
        d.ok("select", frame)
        saved = d.ok("session", "save")
        self.assertEqual(saved, {"saved": "Work", "size": [600.0, 600.0], "marks": 3, "windows": [self.app]})
        data = json.loads(d.session_file("Work").read_text())
        self.assertEqual([o["id"] for o in data["objects"]], [1, 2, 3, 4])
        self.assertEqual(data["objects"][0]["shape"]["frame"]["rect"], {"x": 0.0, "y": 0.0, "w": 600.0, "h": 600.0})
        self.assertEqual(data["objects"][1]["placement"]["attached"]["saved"], 1)
        self.assertEqual(data["objects"][3]["shape"]["connector"]["from"], {"item": 3})
        self.assertEqual(data["objects"][3]["shape"]["connector"]["to"], {"window": 1})
        (cx, cy), (w, h) = self.windows()[window]["position"], self.windows()[window]["size"]
        self.assertEqual(data["windows"][0]["title"], "Editor")
        self.assertEqual(
            data["windows"][0]["frame"], {"x": cx - w // 2 + 700.0, "y": -cy - h // 2 + 300.0, "w": float(w), "h": float(h)}
        )
        listed = d.ok("session", "list")
        self.assertEqual(listed, [{"name": "Work", "size": [600.0, 600.0], "marks": 3, "apps": [self.app]}])

        self.assertIn("already exists; add --force", d.error("session", "save", frame))
        self.assertEqual(d.ok("session", "save", frame, "--force")["saved"], "Work")
        d.ok("label", "My work", "--id", frame)
        self.assertIn("pass --name", d.error("session", "save", frame))
        self.assertIn("not a session name", d.error("session", "save", frame, "--name", "a/b"))
        self.assertEqual(d.ok("session", "save", frame, "--name", "work-2")["saved"], "work-2")
        self.assertEqual([s["name"] for s in d.ok("session", "list")], ["Work", "work-2"])
        self.assertIn("only a frame", d.error("session", "save", frame + 1))

    def test_a_pasted_session_brings_its_windows_back_as_placeholders_with_their_marks(self):
        window, _, frame, *_ = self.scene()
        d = self.daemon
        d.ok("session", "save", frame)
        before = d.objects()
        pasted = d.ok("session", "paste", "Work", "--at", "0,300")
        self.assertEqual(pasted["skipped"], [])
        [placeholder] = pasted["placeholders"]
        standin = placeholder["window"]
        self.assertEqual(placeholder["app_id"], self.app)
        windows = self.windows()
        self.assertTrue(windows[standin]["suspended"])
        self.assertEqual(windows[standin]["size"], windows[window]["size"])
        original = windows[window]["position"]
        self.assertEqual(windows[standin]["position"], [original[0] + 700, original[1]])

        objects = d.objects()
        self.assertEqual(len(objects), len(before) + 4)
        new = [objects[i] for i in pasted["ids"]]
        self.assertEqual(pasted["frame"], pasted["ids"][0])
        self.assertEqual(new[0]["shape"]["frame"]["rect"], {"x": 0.0, "y": 300.0, "w": 600.0, "h": 600.0})
        self.assertTrue(new[0]["selected"])
        self.assertEqual((new[1]["layer"], new[1]["window"]["id"], new[1]["window"]["title"]), ("attached", standin, "Editor"))
        self.assertEqual(new[1]["shape"], before[2]["shape"], "still relative to its window")
        self.assertEqual(new[3]["shape"]["connector"]["from"], {"item": pasted["ids"][2]})
        self.assertEqual(new[3]["shape"]["connector"]["to"], {"window": standin})
        wait_for(lambda: all(self.stack.resolved()[i]["bounds"] for i in pasted["ids"]), what="the pasted marks to show")
        resolved = self.stack.resolved()
        self.assertEqual(
            resolved[pasted["ids"][1]]["origin"][0] - resolved[2]["origin"][0], 700.0, "the mark sits on the placeholder"
        )

    def test_paste_places_the_frame_where_the_pointer_clicks_and_escape_cancels(self):
        *_, frame, _, _, _ = self.scene()
        d = self.daemon
        d.ok("session", "save", frame)
        process = d.background("session", "paste", "Work")
        self.stack.input("click", 1100, 450)
        answer = d.finish(process)
        self.assertEqual(d.objects()[answer["frame"]]["shape"]["frame"]["rect"], {"x": 0.0, "y": 300.0, "w": 600.0, "h": 600.0})
        self.assertEqual(len(self.placeholders()), 1)

        process = d.background("session", "paste", "Work")
        self.stack.input("key", "Escape")
        self.assertEqual(d.finish(process), "cancelled")
        self.assertEqual(len(self.placeholders()), 1, "a cancelled paste makes nothing")
        self.assertFalse(d.ok("status")["picking"])

    def test_undo_takes_a_paste_back_with_its_placeholders_and_redo_brings_both_back(self):
        *_, frame, _, _, _ = self.scene()
        d = self.daemon
        d.ok("session", "save", frame)
        before = sorted(d.objects())
        pasted = d.ok("session", "paste", "Work", "--at", "0,300")
        [placeholder] = pasted["placeholders"]
        position = self.windows()[placeholder["window"]]["position"]

        undone = d.ok("undo")
        self.assertEqual(undone["closed"], [placeholder["window"]])
        wait_for(lambda: not self.placeholders(), what="the placeholder to close")
        self.assertEqual(sorted(d.objects()), before)

        redone = d.ok("redo")
        [again] = redone["reopened"]
        self.assertNotEqual(again, placeholder["window"])
        self.assertEqual(self.windows()[again]["position"], position)
        attached = d.objects()[pasted["ids"][1]]
        self.assertEqual((attached["window"]["id"], attached["shown"]), (again, True))

        self.assertEqual(d.ok("undo")["closed"], [again])
        wait_for(lambda: not self.placeholders(), what="the new placeholder to close")

    def test_launch_opens_every_placeholder_in_the_space_and_marks_stay_on_the_launched_window(self):
        _, child, frame, *_ = self.scene()
        d = self.daemon
        d.ok("session", "save", frame)
        d.ok("clear")
        self.stack.close(child)
        pasted = d.ok("session", "paste", "Work", "--at", "-700,300")
        standin = pasted["placeholders"][0]["window"]
        position = self.windows()[standin]["position"]

        launched = d.ok("session", "launch")
        self.assertEqual((launched["launched"], launched["failed"]), ([standin], []))

        def opened():
            window = self.windows().get(standin)
            return window and not window.get("suspended") and window["title"] == "Relaunched" and window

        window = wait_for(opened, timeout=15, what="the app to open in the placeholder's place")
        self.assertEqual(window["position"], position)
        attached = d.objects()[pasted["ids"][1]]
        self.assertEqual((attached["window"]["id"], attached["shown"]), (standin, True))
        wait_for(lambda: d.objects()[pasted["ids"][1]]["window"]["title"] == "Relaunched", what="the binding to take the title")
        self.assertEqual(d.ok("session", "launch"), {**launched, "launched": []}, "nothing dormant is left")

    def test_a_window_whose_app_cannot_come_back_is_skipped_and_its_marks_stay_on_the_canvas(self):
        *_, frame, _, _, _ = self.scene()
        d = self.daemon
        d.ok("session", "save", frame)
        path = d.session_file("Work")
        data = json.loads(path.read_text())
        data["windows"][0]["app_id"] = "not.installed"
        path.write_text(json.dumps(data))
        pasted = d.ok("session", "paste", "Work", "--at", "0,300")
        self.assertEqual(pasted["placeholders"], [])
        self.assertEqual([s["app_id"] for s in pasted["skipped"]], ["not.installed"])
        self.assertIn("no launchable .desktop entry", pasted["skipped"][0]["reason"])
        attached = d.objects()[pasted["ids"][1]]
        self.assertEqual((attached["layer"], attached["shown"]), ("below", True))
        self.assertEqual(self.placeholders(), [])

    def test_sessions_are_renamed_and_deleted(self):
        *_, frame, _, _, _ = self.scene()
        d = self.daemon
        d.ok("session", "save", frame)
        d.ok("session", "save", frame, "--name", "Other")
        self.assertEqual(d.ok("session", "rename", "Work", "Play"), {"renamed": "Work", "to": "Play"})
        self.assertEqual([s["name"] for s in d.ok("session", "list")], ["Other", "Play"])
        self.assertIn("already exists", d.error("session", "rename", "Play", "Other"))
        self.assertIn("no session 'Work'", d.error("session", "rename", "Work", "Again"))
        self.assertEqual(d.ok("session", "delete", "Play"), {"deleted": "Play"})
        self.assertEqual([s["name"] for s in d.ok("session", "list")], ["Other"])
        self.assertIn("no session 'Play'", d.error("session", "delete", "Play"))
        self.assertIn("no session 'Play'", d.error("session", "paste", "Play", "--at", "0,0"))
        self.assertFalse(d.session_file("Play").exists())
