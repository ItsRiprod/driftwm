import importlib.util
import os
import shutil
import subprocess
import tempfile
import time
from importlib.machinery import SourceFileLoader
from pathlib import Path

from harness import DRIFTMARK, ROOT, StackCase, wait_for

SCRIPTS = Path.home() / ".local" / "bin"
MENU = SCRIPTS / "rofi-driftmark"
KEYBINDS = SCRIPTS / "rofi-keybinds"
ALT = {"enter": 1, "new": 10, "save": 11, "delete": 12, "send": 13, "tile": 14, "rename": 15}
FAKE_ROFI = """#!/bin/sh
printf '%s\\n' "$*" >> "$FAKE_ROFI_LOG"
cat > /dev/null
answer=$(head -n 1 "$FAKE_ROFI_ANSWERS")
sed -i 1d "$FAKE_ROFI_ANSWERS"
[ -n "$answer" ] || exit 1
printf '%s\\n' "$answer"
"""
LOGGING_DRIFTMARK = """#!/bin/sh
printf '%s\\n' "$*" >> "$DRIFTMARK_LOG"
exec "$REAL_DRIFTMARK" "$@"
"""


def parse(output):
    header, rows = {}, []
    for line in output.splitlines():
        text, _, options = line.partition("\0")
        fields = options.split("\x1f")
        values = dict(zip(fields[::2], fields[1::2]))
        if text:
            rows.append((text, values))
        else:
            header.update(values)
    return header, rows


def executable(path, text):
    path.write_text(text)
    path.chmod(0o755)
    return path


class Menu(StackCase):
    stack_name = "menu"

    def setUp(self):
        super().setUp()
        self.scratch = Path(tempfile.mkdtemp(prefix="driftmark-it-menu-"))
        self.addCleanup(shutil.rmtree, self.scratch, ignore_errors=True)
        bin_dir = self.scratch / "bin"
        bin_dir.mkdir()
        executable(bin_dir / "rofi", FAKE_ROFI)
        self.answers = self.scratch / "answers"
        self.answers.write_text("")
        self.rofi_log = self.scratch / "rofi.log"
        self.config = self.scratch / "driftwm.toml"
        keys = "".join((ROOT / "dev" / name).read_text() for name in ("bindings.toml", "spaces.toml"))
        self.config.write_text("[keybindings]\n" + keys.replace("spawn driftmark ", f"spawn {DRIFTMARK} --notify "))
        self.env = dict(
            self.daemon.env,
            DRIFTMARK=str(DRIFTMARK),
            DRIFTWM_CONFIG=str(self.config),
            XDG_CURRENT_DESKTOP="driftwm",
            PATH=f"{bin_dir}:{self.daemon.env['PATH']}",
            FAKE_ROFI_LOG=str(self.rofi_log),
            FAKE_ROFI_ANSWERS=str(self.answers),
        )

    def menu(self, mode, press=None, info=None, answers=()):
        self.answers.write_text("".join(f"{answer}\n" for answer in answers))
        env = dict(self.env)
        if press:
            env["ROFI_RETV"] = str(ALT[press])
            env["ROFI_INFO"] = info
        result = subprocess.run(
            ["sh", "-c", '"$0" "$@"; exit $?', MENU, mode], env=env, capture_output=True, text=True, check=True
        )
        return parse(result.stdout)

    def rows(self, mode):
        return self.menu(mode)[1]

    def row(self, mode, part):
        return next((text, values) for text, values in self.rows(mode) if part in text)

    def press(self, mode, part, press, answers=()):
        _, values = self.row(mode, part)
        header, rows = self.menu(mode, press, values["info"], answers)
        self.assertEqual(rows, [], f"{press} on {part} closes the menu")

    def answered(self):
        return wait_for(lambda: not self.answers.read_text(), what="the prompts to be answered")

    def test_tools_lists_the_whiteboard_keys_of_the_session_config_and_runs_one(self):
        header, rows = self.menu("tools")
        self.assertEqual(header["use-hot-keys"], "true")
        self.assertEqual(header["message"], "Enter: run")
        texts = [text for text, _ in rows]
        self.assertTrue(any("Super+Alt+B " in text and "Box (drag)" in text and "Whiteboard" in text for text in texts))
        self.assertTrue(any("Heads on both ends of the selected arrow" in text for text in texts), "tools without a key are listed too")
        self.assertTrue(any("Laser pointer on or off" in text and "Recording" in text for text in texts))
        self.assertTrue(any("Save the selected frame" in text and "Session" in text for text in texts))
        self.assertFalse(any("go to frame" in text.lower() for text in texts), "space keys are window management")
        self.assertFalse(any("menu" in text.lower() for text in texts), "the menu does not list itself")
        self.assertFalse(self.daemon.ok("status")["locked"])
        self.press("tools", "Annotations ignore the mouse", "enter")
        wait_for(lambda: self.daemon.ok("status")["locked"], what="the lock key to run")

    def test_boards_are_listed_switched_made_copied_and_deleted(self):
        d = self.daemon
        d.ok("mark", "rect", "--from", "0,0", "--to", "100,-100")
        d.ok("board", "new", "lesson")
        d.ok("board", "switch", "default")
        header, rows = self.menu("boards")
        self.assertEqual(header["message"], "Enter: open · Alt+N: new board · Alt+S: save a copy as · Alt+D: delete")
        [(default, opened), (lesson, _)] = rows
        self.assertIn("open", default)
        self.assertEqual(opened.get("active"), "true")
        self.assertNotIn("open", lesson)

        self.press("boards", "lesson", "enter")
        wait_for(lambda: d.ok("status")["board"] == "lesson", what="the switch")
        _, info = self.row("boards", "default")
        self.assertTrue(self.menu("boards", "send", info["info"])[1], "a key the tab does not use keeps it open")

        self.press("boards", "lesson", "new", answers=["fresh"])
        wait_for(lambda: d.ok("status")["board"] == "fresh", what="the new board")
        self.assertIn("-p New board", self.rofi_log.read_text())

        d.ok("mark", "rect", "--from", "0,0", "--to", "100,-100")
        self.press("boards", "fresh", "save", answers=["copy"])
        wait_for(lambda: "copy" in d.ok("board", "list")["boards"], what="the copy")
        self.press("boards", "fresh", "save", answers=["copy", "Yes"])
        self.answered()
        self.assertIn("-p Replace board copy?", self.rofi_log.read_text())

        self.press("boards", "copy", "delete", answers=["No"])
        self.answered()
        self.assertIn("copy", d.ok("board", "list")["boards"])
        self.press("boards", "copy", "delete", answers=["Yes"])
        wait_for(lambda: "copy" not in d.ok("board", "list")["boards"], what="the delete")

    def test_spaces_go_send_tile_and_save_as_a_session(self):
        d = self.daemon
        window, _ = self.window("Editor", size=(300, 200), at=(-400, 100))
        work = d.ok("mark", "frame", "--from", "-700,300", "--to", "-100,-300", "--title", "Work")["id"]
        d.ok("space", "assign", "2", work)
        d.ok("mark", "frame", "--from", "3000,450", "--to", "3800,0")
        header, rows = self.menu("spaces")
        self.assertEqual(
            header["message"], "Enter: go there · Alt+M: move the window there · Alt+T: tile · Alt+S: save as session"
        )
        texts = [text for text, _ in rows]
        self.assertIn("2</span>  Work", texts[0])
        self.assertIn("1 window<", texts[0])
        self.assertIn("Untitled frame", texts[1])
        self.assertIn("0 windows", texts[1])

        self.press("spaces", "Untitled", "enter")

        def view_at(x, y):
            camera = self.stack.state()["outputs"][0]["camera"]
            return abs(camera[0] - x) < 1 and abs(abs(camera[1]) - abs(y)) < 1

        wait_for(lambda: view_at(3400, 225), what="the view to go to the untitled frame")

        wait_for(lambda: "Ok" in self.stack.ipc({"Focus": window}), what="the focus")
        self.press("spaces", "Untitled", "send")
        wait_for(lambda: "1 window<" in self.row("spaces", "Untitled")[0], what="the window to move there")

        def editor():
            found = next(w for w in self.stack.state()["windows"] if w["id"] == window)
            (cx, cy), (w, h) = found["position"], found["size"]
            return [cx - w // 2, -cy - h // 2, w, h]

        self.press("spaces", "Untitled", "tile")
        wait_for(lambda: editor() == [3032, -418, 736, 386], what="the window to fill the tiled frame")

        self.press("spaces", "Work", "save", answers=["Saved"])
        wait_for(lambda: [s["name"] for s in d.ok("session", "list")] == ["Saved"], what="the session")
        self.assertIn("-filter Work", self.rofi_log.read_text())

    def test_sessions_paste_with_a_click_rename_and_delete(self):
        d = self.daemon
        frame = d.ok("mark", "frame", "--from", "-700,300", "--to", "-100,-300", "--title", "Work")["id"]
        d.ok("mark", "rect", "--from", "-600,200", "--to", "-500,100")
        d.ok("session", "save", frame)
        header, rows = self.menu("sessions")
        self.assertEqual(header["message"], "Enter: paste, then click where it goes · Alt+R: rename · Alt+D: delete")
        [(text, _)] = rows
        self.assertIn("Work", text)
        self.assertIn("1 mark · no windows", text)

        before = len(d.objects())
        self.press("sessions", "Work", "enter")
        wait_for(lambda: d.ok("status")["picking"], what="the paste to wait for a click")
        self.stack.input("click", 1100, 450)
        wait_for(lambda: len(d.objects()) == before + 2, what="the session to be pasted")
        pasted = max(d.objects().values(), key=lambda item: item["id"] if "frame" in item["shape"] else -1)
        self.assertEqual(pasted["shape"]["frame"]["rect"]["x"], 0.0)

        self.press("sessions", "Work", "rename", answers=["Renamed"])
        wait_for(lambda: [s["name"] for s in d.ok("session", "list")] == ["Renamed"], what="the rename")
        self.assertIn("-p Rename Work to -theme-str", self.rofi_log.read_text())

        self.press("sessions", "Renamed", "delete", answers=["Yes"])
        wait_for(lambda: d.ok("session", "list") == [], what="the delete")

    def test_empty_tabs_say_what_to_do(self):
        [(spaces, flags)] = self.rows("spaces")
        self.assertEqual(spaces, "No frames on this board yet. Draw one with Super+Alt+F.")
        self.assertEqual(flags, {"nonselectable": "true"})
        [(sessions, flags)] = self.rows("sessions")
        self.assertEqual(sessions, "No sessions yet. Select a frame and press Super+Alt+Shift+S.")
        self.assertEqual(flags, {"nonselectable": "true"})

    def test_every_tab_says_when_the_daemon_is_not_running(self):
        self.daemon.ok("quit")
        self.daemon.process.wait(timeout=5)
        for mode in ("tools", "boards", "spaces", "sessions"):
            [(text, flags)] = self.rows(mode)
            self.assertTrue(text.startswith("The driftmark daemon is not running"), f"{mode}: {text}")
            self.assertEqual(flags, {"nonselectable": "true"})

    def test_the_key_cheatsheet_shows_one_menu_row_instead_of_the_whiteboard_keys(self):
        result = subprocess.run([KEYBINDS], env=self.env, capture_output=True, text=True, check=True)
        _, rows = parse(result.stdout)
        texts = [text for text, _ in rows]
        for prefix in ("Whiteboard:", "Recording:", "Session:", "Lesson:"):
            self.assertFalse(any(prefix in text for text in texts), prefix)
        self.assertTrue(any("Space: go to frame 1" in text for text in texts))
        [menu] = [(text, values) for text, values in rows if "Whiteboard menu" in text]
        self.assertIn("Super+Alt+Space", menu[0])
        self.assertTrue(menu[1]["info"].endswith(f"{DRIFTMARK} --notify menu"))

    def test_menu_command_starts_the_script_with_its_own_path(self):
        probe = executable(self.scratch / "bin" / "rofi-driftmark", '#!/bin/sh\nprintf %s "$DRIFTMARK"\n')
        result = subprocess.run([DRIFTMARK, "menu"], env=self.env, capture_output=True, text=True)
        self.assertEqual((result.returncode, result.stdout), (0, str(DRIFTMARK)))
        probe.unlink()
        env = dict(self.env, PATH=str(self.scratch / "bin"), HOME=str(self.scratch))
        result = subprocess.run([DRIFTMARK, "menu"], env=env, capture_output=True, text=True)
        self.assertEqual(result.returncode, 1)
        self.assertIn("rofi-driftmark is not installed", result.stderr)

    def test_real_rofi_opens_the_four_tabs_inside_the_test_compositor(self):
        loader = SourceFileLoader("rofi_driftmark", str(MENU))
        script = importlib.util.module_from_spec(importlib.util.spec_from_loader(loader.name, loader))
        loader.exec_module(script)
        log = self.scratch / "driftmark.log"
        log.write_text("")
        wrapper = executable(self.scratch / "driftmark", LOGGING_DRIFTMARK)
        env = dict(
            self.env,
            PATH=os.environ["PATH"],
            XDG_CONFIG_HOME=str(Path.home() / ".config"),
            XDG_CACHE_HOME=str(self.scratch / "cache"),
            DRIFTMARK=str(wrapper),
            REAL_DRIFTMARK=str(DRIFTMARK),
            DRIFTMARK_LOG=str(log),
        )
        rofi = subprocess.Popen(script.rofi_command(), env=env, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
        self.addCleanup(lambda: rofi.poll() is None and rofi.kill())

        def called(*lines):
            return wait_for(lambda: log.read_text().splitlines() == list(lines) or rofi.poll() is not None,
                            what=f"rofi to list {lines[-1]}")

        called("status", "board list", "space list", "session list")
        self.assertIsNone(rofi.poll(), rofi.stderr.read() if rofi.poll() is not None else "")
        time.sleep(1)
        for _ in range(4):
            self.stack.input("key", "ctrl+Tab")
            time.sleep(0.2)
        done = log.read_text().splitlines()
        self.stack.input("key", "alt+n")
        called(*done, "status")
        self.assertIsNone(rofi.poll(), "the tab after Sessions is Tools again, so there is no Keys tab")
        self.stack.input("key", "Escape")
        rofi.wait(timeout=5)
