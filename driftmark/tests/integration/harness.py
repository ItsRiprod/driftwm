import json
import os
import shutil
import signal
import socket
import subprocess
import tempfile
import time
import unittest
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parents[2]
STACK_HOME = Path(os.environ.get("DRIFTMARK_STACK_HOME", ROOT.parents[2] / "driftmark" / "dev"))
STACK = STACK_HOME / "stack"
PROBE = STACK_HOME / "stack-probe"
TARGET = Path(subprocess.run([ROOT / "dev" / "target-dir"], check=True, capture_output=True, text=True).stdout.strip())
FORK = TARGET / "release"
DRIFTMARK = FORK / "driftmark"
SIZE = (1600, 900)
INSTANCE = os.environ.get("DRIFTMARK_IT_INSTANCE", "native")
WORKSPACE_PROTOCOL = Path("/usr/share/wayland-protocols/staging/ext-workspace/ext-workspace-v1.xml")
YELLOW = (255, 214, 10)
ORANGE = (255, 159, 10)


def wait_for(predicate, timeout=5.0, what="condition"):
    deadline = time.monotonic() + timeout
    while True:
        result = predicate()
        if result:
            return result
        if time.monotonic() > deadline:
            raise AssertionError(f"timed out waiting for {what}")
        time.sleep(0.03)


def process_stat(pid):
    return Path(f"/proc/{pid}/stat").read_text().rpartition(") ")[2].split()


def running(pid, start):
    try:
        fields = process_stat(pid)
    except FileNotFoundError:
        return False
    return fields[19] == start and fields[0] != "Z"


def signal_running(recorded, number):
    for pid, start in recorded:
        if running(pid, start):
            try:
                os.kill(int(pid), number)
            except ProcessLookupError:
                pass


def screen(x, y):
    return [x - SIZE[0] / 2, SIZE[1] / 2 - y]


def near(pixel, color, tolerance=40):
    return all(abs(a - b) <= tolerance for a, b in zip(pixel[:3], color))


def workspace_client():
    source = Path(__file__).with_name("workspace.c")
    build = TARGET / "tests"
    client = build / "workspace"
    if client.exists() and client.stat().st_mtime >= source.stat().st_mtime:
        return client
    build.mkdir(parents=True, exist_ok=True)
    header, code = build / "ext-workspace-v1-client-protocol.h", build / "ext-workspace-v1-protocol.c"
    subprocess.run(["wayland-scanner", "client-header", WORKSPACE_PROTOCOL, header], check=True)
    subprocess.run(["wayland-scanner", "private-code", WORKSPACE_PROTOCOL, code], check=True)
    flags = subprocess.run(["pkg-config", "--cflags", "--libs", "wayland-client"], check=True, capture_output=True, text=True)
    subprocess.run(["gcc", "-O2", "-Wall", "-Wextra", f"-I{build}", "-o", client, source, code, *flags.stdout.split()], check=True)
    return client


class Stack:
    def __init__(self, name, fork=True, env=None):
        self.name = name
        self.runtime = Path(os.environ["XDG_RUNTIME_DIR"]) / "driftmark-nested" / self.name
        path = os.environ["PATH"]
        self.host_env = dict(
            os.environ, **(env or {}), DRIFTMARK_NESTED=self.name, PATH=f"{FORK}:{path}" if fork else path
        )
        self.env = None
        self.children = []

    def start(self):
        started = subprocess.run([STACK, "start"], env=self.host_env, capture_output=True, text=True)
        if started.returncode != 0:
            raise AssertionError(started.stderr.strip())
        return self.connect()

    def connect(self):
        display = next((p.name for p in self.runtime.glob("wayland-*") if p.is_socket()), None)
        if display is None:
            raise AssertionError(f"stack instance {self.name} is not running")
        self.env = dict(
            self.host_env,
            XDG_RUNTIME_DIR=str(self.runtime),
            WAYLAND_DISPLAY=display,
            XDG_STATE_HOME=str(self.runtime / "state"),
            DBUS_SESSION_BUS_ADDRESS=f"unix:path={self.runtime}/no-bus",
            GDK_BACKEND="wayland",
            NO_AT_BRIDGE="1",
            GSETTINGS_BACKEND="memory",
        )
        self.env.pop("DISPLAY", None)
        self.socket = self.runtime / "driftwm" / f"ipc-{display}.sock"
        return self

    def spawn(self, command, env, log=os.devnull):
        with open(log, "w") as output:
            child = subprocess.Popen(
                command, env=env, stdin=subprocess.DEVNULL, stdout=output, stderr=subprocess.STDOUT, start_new_session=True
            )
        with open(self.runtime / "children", "a") as record:
            record.write(f"{child.pid} {process_stat(child.pid)[19]}\n")
        self.children.append(child)
        return child

    def stop(self):
        record = self.runtime / "children"
        recorded = [line.split() for line in record.read_text().splitlines()] if record.exists() else []
        signal_running(recorded, signal.SIGTERM)
        for child in self.children:
            child.terminate()
            child.wait(timeout=5)
        self.children = []
        try:
            wait_for(lambda: not any(running(*entry) for entry in recorded), what="the programs the stack started to exit")
        except AssertionError:
            signal_running(recorded, signal.SIGKILL)
        subprocess.run([STACK, "stop"], env=self.host_env, capture_output=True)

    def ipc(self, request):
        with socket.socket(socket.AF_UNIX) as connection:
            connection.connect(str(self.socket))
            connection.sendall((json.dumps(request) + "\n").encode())
            data = b""
            while not data.endswith(b"\n"):
                chunk = connection.recv(65536)
                if not chunk:
                    break
                data += chunk
        return json.loads(data)

    def annotate(self, request):
        reply = self.ipc({"Annotate": request})
        if "Err" in reply:
            raise AssertionError(reply["Err"])
        return reply["Ok"]["Annotations"]

    def resolved(self):
        return {item["id"]: item for item in self.annotate("query")["items"]["items"]}

    def state(self):
        return self.ipc("State")["Ok"]["State"]

    def windows(self):
        return {window["title"]: window["id"] for window in self.state()["windows"]}

    def camera(self, x, y, zoom=1.0):
        self.ipc({"Zoom": zoom})
        self.ipc({"Camera": [x, y]})

        def arrived():
            output = self.state()["outputs"][0]
            return (
                abs(output["camera"][0] - x) < 0.01
                and abs(abs(output["camera"][1]) - abs(y)) < 0.01
                and abs(output["zoom"] - zoom) < 0.001
            )

        wait_for(arrived, what="the camera to arrive")

    def window(self, title, size=(520, 360), color="#1e2233", at=None):
        child = self.spawn([PROBE, "window", "--title", title, "--size", f"{size[0]}x{size[1]}", "--color", color], self.env)
        mapped = lambda: next((w for w in self.state()["windows"] if w["pid"] == child.pid and w["title"] == title), None)
        window = wait_for(mapped, what=f"window {title}")["id"]
        if at is not None:
            self.move(window, *at)
        self.camera(0, 0)
        return window, child

    def close(self, child):
        child.terminate()
        child.wait(timeout=5)
        self.children.remove(child)

    def move(self, window, x, y):
        request = {"Move": {"window": window, "to": [x, y]}}
        wait_for(lambda: "Ok" in self.ipc(request), what=f"driftwm to move window {window}")

        def arrived():
            placed = next(w for w in self.state()["windows"] if w["id"] == window)
            return abs(placed["position"][0] - x) < 1 and abs(placed["position"][1] - y) < 1

        def recorded():
            text = (self.runtime / "driftwm" / "state").read_text()
            line = next((line for line in text.splitlines() if line.startswith("windows=")), "windows=[]")
            places = lambda windows: sorted((w["id"], w["position"], w["size"]) for w in windows)
            return places(json.loads(line.removeprefix("windows="))) == places(self.state()["windows"])

        wait_for(arrived, what=f"window {window} to arrive at {x},{y}")
        wait_for(recorded, what="driftwm to record the move in its state file, which gates its state events")

    def workspaces(self, activate=None):
        command = [workspace_client(), *([activate] if activate else [])]
        listed = subprocess.run(command, env=self.env, check=True, capture_output=True, text=True, timeout=10)
        return sorted(listed.stdout.split())

    def input(self, *args):
        result = subprocess.run([STACK, "input", *map(str, args)], env=self.host_env, capture_output=True, text=True)
        if result.returncode != 0:
            raise AssertionError(f"stack input {' '.join(map(str, args))}: {result.stderr.strip()}")

    def shot(self):
        time.sleep(0.2)
        with tempfile.NamedTemporaryFile(suffix=".png") as file:
            subprocess.run(["grim", file.name], env=self.env, check=True)
            return Image.open(file.name).convert("RGB")


class Daemon:
    def __init__(self, stack, home=None, config=None):
        self.stack = stack
        self.home = Path(home or tempfile.mkdtemp(prefix="driftmark-it-"))
        self.owns_home = home is None
        if config is not None:
            file = self.home / "config" / "driftmark-native" / "config.toml"
            file.parent.mkdir(parents=True, exist_ok=True)
            file.write_text(config)
        self.env = dict(
            stack.env,
            XDG_DATA_HOME=str(self.home / "data"),
            XDG_CONFIG_HOME=str(self.home / "config"),
            XDG_STATE_HOME=str(self.home / "state"),
        )
        self.process = None

    def start(self):
        log = self.home / "daemon.log"
        self.process = self.stack.spawn([DRIFTMARK, "daemon"], self.env, log)
        wait_for(lambda: self.process.poll() is not None or self.run("status").returncode == 0, what="the daemon")
        if self.process.poll() is not None:
            raise AssertionError(f"the daemon exited: {log.read_text().strip()}")
        return self

    def run(self, *args):
        return subprocess.run([DRIFTMARK, *map(str, args)], env=self.env, capture_output=True, text=True)

    def ok(self, *args):
        result = self.run(*args)
        if result.returncode != 0:
            raise AssertionError(f"driftmark {' '.join(map(str, args))}: {result.stderr.strip()}")
        return json.loads(result.stdout) if result.stdout.strip() else None

    def error(self, *args):
        result = self.run(*args)
        if result.returncode == 0:
            raise AssertionError(f"driftmark {' '.join(map(str, args))} succeeded: {result.stdout.strip()}")
        return result.stderr.strip().removeprefix("driftmark: ")

    def background(self, *args):
        process = subprocess.Popen(
            [DRIFTMARK, *map(str, args)], env=self.env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True
        )
        wait_for(lambda: self.ok("status")["picking"] or process.poll() is not None, what="the pick to start")
        return process

    def finish(self, process):
        out, err = process.communicate(timeout=5)
        if process.returncode != 0:
            return err.strip().removeprefix("driftmark: ")
        return json.loads(out)

    def objects(self):
        return {item["id"]: item for item in self.ok("list")["objects"]}

    def board_file(self, name="default"):
        return self.home / "data" / "driftmark-native" / "boards" / f"{name}.json"

    def session_file(self, name):
        return self.home / "data" / "driftmark-native" / "sessions" / f"{name}.json"

    def stop(self):
        if self.process and self.process.poll() is None:
            self.run("quit")
            self.process.wait(timeout=5)
        if self.owns_home:
            shutil.rmtree(self.home, ignore_errors=True)


class StackCase(unittest.TestCase):
    stack_name = "it"
    stack_env = None
    daemon_config = None

    @classmethod
    def setUpClass(cls):
        cls.stack = Stack(f"{INSTANCE}-{cls.stack_name}", env=cls.stack_env)
        cls.stack.stop()
        cls.stack.start()

    @classmethod
    def tearDownClass(cls):
        cls.stack.stop()

    def setUp(self):
        self.stack.camera(0, 0)
        self.daemon = Daemon(self.stack, config=self.daemon_config).start()
        self.addCleanup(self.daemon.stop)

    def window(self, title="Editor", **kwargs):
        window, child = self.stack.window(title, **kwargs)
        self.addCleanup(lambda: child in self.stack.children and self.stack.close(child))
        return window, child
