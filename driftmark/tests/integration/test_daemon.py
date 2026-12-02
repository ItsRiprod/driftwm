import subprocess
import unittest

from harness import DRIFTMARK, INSTANCE, Daemon, Stack, StackCase


class Running(StackCase):
    def test_a_second_daemon_refuses_to_start(self):
        second = subprocess.run([DRIFTMARK, "daemon"], env=self.daemon.env, capture_output=True, text=True)
        self.assertEqual(second.returncode, 1)
        self.assertIn("already running", second.stderr)
        self.assertEqual(self.daemon.ok("status")["objects"], 0)

    def test_commands_without_a_daemon_say_how_to_start_one(self):
        self.daemon.run("quit")
        self.daemon.process.wait(timeout=5)
        self.assertIn("start it with: driftmark daemon", self.daemon.error("status"))

    def test_bad_requests_cannot_reach_the_compositor(self):
        stack = self.stack
        style = {"color": "#ffffff", "width": 4, "font_size": 16}
        rect = {"rect": {"rect": {"x": 0, "y": 0, "w": 50, "h": 50}}}
        for items, reason in (
            ([{"id": 1, "layer": "below", "shape": rect, "style": dict(style, width=900)}], "width"),
            ([{"id": 1, "layer": "below", "shape": rect, "style": style}] * 2, "share an id"),
            ([{"id": 2**64 - 1, "layer": "below", "shape": rect, "style": style}], "below"),
            ([{"id": 1, "layer": "below", "shape": {"freehand": {"points": []}}, "style": style}], "points"),
        ):
            reply = stack.ipc({"Annotate": {"set": {"items": items}}})
            self.assertIn(reason, reply.get("Err", ""), reply)
        self.assertIn("Err", stack.ipc({"Annotate": {"select": {"ids": [5]}}}))
        self.assertIn("Err", stack.ipc({"Annotate": {"ui": {"scale": 0}}}))
        self.assertEqual(stack.resolved(), {})
        self.assertEqual(stack.ipc({"Annotate": {"window": {"id": 12345}}}), {"Ok": {"Annotations": {"window": {"window": None}}}})


class StockCompositor(unittest.TestCase):
    def test_the_daemon_explains_that_stock_driftwm_cannot_draw_annotations(self):
        stack = Stack(f"{INSTANCE}-stock", fork=False)
        stack.stop()
        stack.start()
        self.addCleanup(stack.stop)
        daemon = Daemon(stack)
        self.addCleanup(daemon.stop)
        result = subprocess.run([DRIFTMARK, "daemon"], env=daemon.env, capture_output=True, text=True, timeout=10)
        self.assertEqual(result.returncode, 1)
        self.assertIn("needs the driftwm fork", result.stderr)
