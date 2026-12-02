import json
import signal

from harness import Daemon, StackCase, wait_for


class Boards(StackCase):
    def rect(self, daemon=None):
        return (daemon or self.daemon).ok("mark", "rect", "--from", "0,0", "--to", "100,-60")["id"]

    def test_changes_are_saved_and_come_back_after_a_restart(self):
        d = self.daemon
        self.rect()
        d.ok("mark", "frame", "--from", "200,0", "--to", "400,-100", "--title", "Kept")
        wait_for(lambda: d.board_file().exists() and not d.ok("status")["unsaved"], what="the autosave")
        saved = json.loads(d.board_file().read_text())
        self.assertEqual((saved["version"], saved["next_id"], len(saved["objects"])), (2, 3, 2))
        d.run("quit")
        d.process.wait(timeout=5)
        self.assertEqual(self.stack.resolved(), {}, "the canvas is cleared when the daemon stops")
        again = Daemon(self.stack, home=d.home).start()
        self.addCleanup(again.stop)
        self.assertEqual(list(again.objects()), [1, 2])
        self.assertEqual(again.objects()[2]["shape"]["frame"]["title"], "Kept")
        self.assertEqual(self.rect(again), 3)

    def test_a_terminated_daemon_saves_first(self):
        d = self.daemon
        self.rect()
        d.process.send_signal(signal.SIGTERM)
        d.process.wait(timeout=5)
        self.assertEqual(len(json.loads(d.board_file().read_text())["objects"]), 1)

    def test_boards_are_switched_created_copied_and_deleted(self):
        d = self.daemon
        self.rect()
        self.assertEqual(d.ok("board", "new", "lesson-2"), {"board": "lesson-2"})
        self.assertEqual(d.objects(), {})
        self.rect(), self.rect()
        self.assertEqual(d.ok("board", "list"), {"current": "lesson-2", "boards": ["default", "lesson-2"]})
        d.ok("board", "switch", "default")
        self.assertEqual(list(d.objects()), [1])
        self.assertEqual(d.error("undo"), "nothing to undo", "history does not cross boards")
        self.assertEqual(d.error("board", "new", "lesson-2"), "the board 'lesson-2' already exists")
        self.assertIn("add --force", d.error("board", "save", "lesson-2"))
        d.ok("board", "save", "lesson-2", "--force")
        d.ok("board", "save", "copy")
        self.assertEqual(d.error("board", "delete", "default"), "the open board cannot be deleted; switch to another first")
        d.ok("board", "delete", "copy")
        self.assertEqual(d.ok("board", "list")["boards"], ["default", "lesson-2"])
        self.assertIn("is not a board name", d.error("board", "new", "../escape"))
        self.assertIn("there is no board 'nowhere'", d.error("board", "switch", "nowhere"))
        d.ok("board", "switch", "lesson-2")
        self.assertEqual(list(d.objects()), [1])

    def test_the_last_board_and_scale_are_remembered(self):
        d = self.daemon
        d.ok("board", "new", "second")
        d.ok("scale", "1.5")
        self.rect()
        d.run("quit")
        d.process.wait(timeout=5)
        again = Daemon(self.stack, home=d.home).start()
        self.addCleanup(again.stop)
        status = again.ok("status")
        self.assertEqual((status["board"], status["scale"], status["objects"]), ("second", 1.5, 1))

    def test_an_unreadable_board_is_kept_aside(self):
        d = self.daemon
        d.run("quit")
        d.process.wait(timeout=5)
        d.board_file().parent.mkdir(parents=True, exist_ok=True)
        d.board_file().write_text('{"objects": [{"kind": "note"}]}')
        again = Daemon(self.stack, home=d.home).start()
        self.addCleanup(again.stop)
        status = again.ok("status")
        self.assertEqual(status["objects"], 0)
        self.assertIn("moved to", status["warnings"][0])
        kept = [p for p in d.board_file().parent.iterdir() if "unreadable" in p.name]
        self.assertEqual(kept[0].read_text(), '{"objects": [{"kind": "note"}]}')

    def test_a_broken_config_falls_back_and_says_so(self):
        d = self.daemon
        d.run("quit")
        d.process.wait(timeout=5)
        config = d.home / "config" / "driftmark-native" / "config.toml"
        config.parent.mkdir(parents=True, exist_ok=True)
        config.write_text("scale = 1.5\n[palette]\nteal = \"#40c8e0\"\n[defaults]\nmark = \"teal\"\n")
        again = Daemon(self.stack, home=d.home).start()
        self.addCleanup(again.stop)
        self.assertEqual(again.ok("status")["scale"], 1.5)
        mark = self.rect(again)
        self.assertEqual(again.objects()[mark]["color"], "#40c8e0")
        again.run("quit")
        again.process.wait(timeout=5)
        config.write_text("scal = 2\n")
        broken = Daemon(self.stack, home=d.home).start()
        self.addCleanup(broken.stop)
        self.assertIn("scal", broken.ok("status")["warnings"][0])
