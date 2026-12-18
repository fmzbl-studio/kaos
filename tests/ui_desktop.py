"""Exercise built native windows on a private X display, using real input.

Run: python3 tests/ui_desktop.py --binary target/debug/kaos
Needs Xvfb, xdotool, tesseract, dbus-daemon, xdg-desktop-portal-gtk and Pillow.
Screenshots and process logs are retained in --artifacts when supplied.
"""
import argparse
import csv
import ctypes
import io
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import re
import select
import shutil
import signal
import subprocess
import tempfile
import time
import threading
import unittest

from PIL import Image, ImageGrab, ImageOps


def find_xvfb():
    """The headless X server this suite drives, wherever the host keeps it.

    `Xvfb` is not installed on every host even when a headless server is
    available, so look past PATH before declaring the suite unrunnable. The
    server must accept the arguments `Desktop._start` passes it.
    """
    candidates = [shutil.which("Xvfb"), "/tmp/bin/Xvfb",
                  "/usr/bin/Xvfb", "/usr/local/bin/Xvfb",
                  str(Path.home() / ".local/bin/Xvfb")]
    for candidate in candidates:
        if not candidate or not os.path.isfile(candidate) or not os.access(candidate, os.X_OK):
            continue
        try:
            help_text = subprocess.run([candidate, "-help"], capture_output=True, text=True, timeout=10)
        except (OSError, subprocess.SubprocessError):
            continue
        if "-displayfd" in (help_text.stdout + help_text.stderr):
            return candidate
    return None


def isolated_env(home):
    home = Path(home)
    env = {key: os.environ[key] for key in ("PATH", "LANG") if key in os.environ}
    env.update({
        "HOME": str(home), "XDG_CONFIG_HOME": str(home / "config"),
        "XDG_CACHE_HOME": str(home / "cache"), "XDG_DATA_HOME": str(home / "data"),
        "KAOS_HOME": str(home / ".kaos"), "KAOS_SESSION_DIR": str(home / "sessions"),
        "KAOS_PROCESSES_DIR": str(home / "processes"), "KAOS_MODEL": "sim",
        "KAOS_CHAOS": "0", "KAOS_AUTO": "0", "KAOS_COLLECTION_FETCH": "0",
        "KAOS_THINK": "off", "LIBGL_ALWAYS_SOFTWARE": "1", "GALLIUM_DRIVER": "llvmpipe",
        "LP_NUM_THREADS": "2", "OMP_THREAD_LIMIT": "1",
        "WINIT_UNIX_BACKEND": "x11", "XDG_CURRENT_DESKTOP": "X-Generic",
        "CARGO_HOME": os.environ.get("CARGO_HOME", str(Path.home() / ".cargo")),
        "RUSTUP_HOME": os.environ.get("RUSTUP_HOME", str(Path.home() / ".rustup")),
    })
    for key in ("CARGO_TARGET_DIR", "CARGO_BUILD_JOBS"):
        if os.environ.get(key):
            env[key] = os.environ[key]
    return env


def eventually(probe, timeout=12):
    deadline = time.monotonic() + timeout
    last = None
    while time.monotonic() < deadline:
        last = probe()
        if last:
            return last
        time.sleep(.05)
    raise AssertionError(f"condition did not become true: {last!r}")


class Desktop:
    def __init__(self, root, binary, xvfb):
        self.root, self.binary = Path(root).resolve(), str(Path(binary).resolve())
        self.root.mkdir(parents=True, exist_ok=True)
        self.env = isolated_env(self.root)
        runtime = self.root / "runtime"
        runtime.mkdir(mode=0o700, exist_ok=True)
        self.env["XDG_RUNTIME_DIR"] = str(runtime)
        self.env["KAOS_BIN"] = self.binary
        self.env["PATH"] = str(Path(self.binary).parent) + os.pathsep + self.env["PATH"]
        self.children = []
        self.extra_pids = []
        try:
            self._start(xvfb)
        except BaseException:
            self.close()
            raise

    def _start(self, xvfb):
        readfd, writefd = os.pipe()
        try:
            self.spawn([xvfb, "-displayfd", str(writefd), "-screen", "0", "1600x1000x24",
                        "-nolisten", "tcp", "-noreset"], "xvfb", pass_fds=(writefd,))
            os.close(writefd)
            number = b""
            while b"\n" not in number:
                if not select.select([readfd], [], [], 8)[0]:
                    raise AssertionError("Xvfb did not provide a display")
                chunk = os.read(readfd, 100)
                if not chunk:
                    raise AssertionError("Xvfb closed its display pipe")
                number += chunk
            self.env["DISPLAY"] = ":" + number.decode().strip()
        finally:
            os.close(readfd)
        eventually(lambda: self.x("getdisplaygeometry", check=False).returncode == 0)
        address, pid = subprocess.check_output(
            ["dbus-daemon", "--session", "--fork", "--print-address=1", "--print-pid=1"],
            env=self.env, text=True, timeout=8).splitlines()
        self.env["DBUS_SESSION_BUS_ADDRESS"] = address
        self.extra_pids.append(int(pid))
        config = Path(self.env["XDG_CONFIG_HOME"]) / "xdg-desktop-portal"
        config.mkdir(parents=True, exist_ok=True)
        (config / "portals.conf").write_text("[preferred]\ndefault=gtk\n")
        for program in ("xdg-desktop-portal-gtk", "xdg-desktop-portal"):
            self.spawn([str(Path("/usr/libexec") / program)], program)
        self.sequence = 0

    def spawn(self, args, name, **kwargs):
        with (self.root / f"{name}.log").open("w") as log:
            child = subprocess.Popen(args, env=self.env, cwd=self.root, stdout=log,
                                     stderr=log, start_new_session=True, **kwargs)
        self.children.append(child)
        return child

    def start(self, *args, executable=None):
        child = self.spawn([executable or self.binary, *args], f"app-{len(self.children)}")
        def window():
            assert child.poll() is None, f"app exited {child.returncode}; see {self.root}"
            result = self.x("search", "--onlyvisible", "--pid", child.pid, check=False)
            return result.stdout.splitlines()[:1]
        wid = eventually(window)[0]
        self.x("windowfocus", wid)
        self.x("mousemove", "1590", "990")
        return NativeWindow(self, child, wid)

    def x(self, *args, check=True):
        return subprocess.run(["xdotool", *map(str, args)], env=self.env, text=True,
                              capture_output=True, check=check, timeout=6)

    def visible_windows(self):
        return self.x("search", "--onlyvisible", "--name", ".", check=False).stdout.splitlines()

    def close(self):
        for child in reversed(self.children):
            try:
                os.killpg(child.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            child.wait(timeout=5)
        for pid in self.extra_pids:
            try:
                os.kill(pid, signal.SIGTERM)
            except ProcessLookupError:
                pass
        # D-Bus activated helpers may start their own process groups. Match the
        # exact private HOME rather than touching desktop services by name.
        marker = b"HOME=" + os.fsencode(self.root)
        for entry in Path("/proc").glob("[0-9]*"):
            try:
                if marker in (entry / "environ").read_bytes().split(b"\0"):
                    os.kill(int(entry.name), signal.SIGKILL)
            except (OSError, ValueError):
                pass


# Width of the expanded navigation rail on the left of the visual window;
# page content starts to its right.
RAIL = 212


class NativeWindow:
    def __init__(self, desktop, child, wid):
        self.desktop, self.child, self.wid = desktop, child, str(wid)
        self.words = []
        self.ocr_threshold = None

    def capture(self, name="screen"):
        assert self.child.poll() is None, f"app exited: {self.child.returncode}"
        geometry = self.desktop.x("getwindowgeometry", "--shell", self.wid).stdout
        values = dict(line.split("=", 1) for line in geometry.splitlines() if "=" in line)
        x, y, width, height = [int(values[k]) for k in ("X", "Y", "WIDTH", "HEIGHT")]
        path = self.desktop.root / f"{name}.png"
        captured = ImageGrab.grab(bbox=(x, y, x + width, y + height),
                                 xdisplay=self.desktop.env["DISPLAY"])
        captured.save(path)
        if self.ocr_threshold is not None:
            captured = captured.convert("L").point(lambda p: 255 if p > self.ocr_threshold else 0)
        # Enlarged dark text on a light background is more reliable for the
        # small labels in the native theme. Keep screenshot artifacts intact.
        ocr = captured.convert("L")
        if ocr.getpixel((0, 0)) < 128:
            ocr = ImageOps.invert(ocr)
        ocr = ocr.resize((ocr.width * 2, ocr.height * 2))
        self.words = []
        # A second pass removes outlines around small buttons, which sparse
        # OCR otherwise sometimes treats as graphics instead of text.
        for variant in (ocr, ocr.point(lambda value: 0 if value < 80 else 255)):
            encoded = io.BytesIO()
            variant.save(encoded, format="PNG")
            output = subprocess.check_output(["tesseract", "stdin", "stdout", "--psm", "11", "tsv"],
                                             input=encoded.getvalue(), env=self.desktop.env,
                                             stderr=subprocess.DEVNULL, timeout=30).decode()
            words = [row for row in csv.DictReader(io.StringIO(output), delimiter="\t", quoting=csv.QUOTE_NONE)
                     if row["text"].strip() and float(row["conf"]) >= 0]
            for word in words:
                for key in ("left", "top", "width", "height"):
                    word[key] = str(int(word[key]) // 2)
            self.words.extend(words)
        return " ".join(row["text"] for row in self.words)

    def wait_text(self, text, timeout=12):
        def matches():
            shown = self.capture()
            normalize = lambda s: re.sub(r"\W", "", s.casefold())
            return shown if normalize(text) in normalize(shown) else None
        try:
            return eventually(matches, timeout)
        except AssertionError:
            raise AssertionError(f"missing {text!r} in {self.capture('failure')} ({self.desktop.root})")

    def locate(self, text, y_min=0, y_max=1000, x_min=0, x_max=1600, last=False):
        normalize = lambda value: re.sub(r"[^\w]", "", value.casefold())
        needle = normalize(text)
        found = []
        for i, word in enumerate(self.words):
            if not y_min <= int(word["top"]) < y_max:
                continue
            if not x_min <= int(word["left"]) < x_max:
                continue
            merged = ""
            for j in range(i, min(i + 8, len(self.words))):
                other = self.words[j]
                if abs(int(other["top"]) - int(word["top"])) > 9:
                    break
                merged += normalize(other["text"])
                if merged == needle:
                    x = int(word["left"])
                    right = int(other["left"]) + int(other["width"])
                    found.append(((x + right) // 2, int(word["top"]) + int(word["height"]) // 2))
                    break
        if not found:
            shown = " ".join(w["text"] for w in self.words)
            raise AssertionError(f"control {text!r} not visible at y={y_min}..{y_max}: {shown}")
        return found[-1 if last else 0]

    def click(self, text, **kwargs):
        self.capture()
        self.click_at(*self.locate(text, **kwargs))

    def click_at(self, x, y):
        self.desktop.x("windowfocus", self.wid)
        self.desktop.x("mousemove", "--sync", "--window", self.wid, x, y)
        time.sleep(.06)
        self.desktop.x("mousedown", "1")
        time.sleep(.06)
        self.desktop.x("mouseup", "1")
        time.sleep(.15)

    def key(self, key):
        self.desktop.x("windowfocus", self.wid)
        self.desktop.x("key", "--clearmodifiers", key)
        time.sleep(.12)

    def type(self, text):
        self.desktop.x("type", "--clearmodifiers", "--delay", "1", text)

    def resize(self, width, height):
        self.desktop.x("windowsize", self.wid, width, height)
        time.sleep(.25)

    def scroll(self, down=True, count=6):
        self.desktop.x("mousemove", "--window", self.wid, 320, 260,
                       "click", "--repeat", count, "--delay", "40", 5 if down else 4)
        time.sleep(.2)

    def dialog(self, action):
        before = set(self.desktop.visible_windows())
        action()
        wid = eventually(lambda: list(set(self.desktop.visible_windows()) - before))[0]
        self.desktop.x("windowfocus", wid)
        return NativeWindow(self.desktop, self.child, wid)

    def file_dialog_path(self, path, action):
        dialog = self.dialog(action)
        dialog.key("ctrl+l")
        dialog.key("ctrl+a")
        dialog.type(str(path))
        dialog.key("Return")
        time.sleep(.25)
        if dialog.wid in self.desktop.visible_windows():
            try:
                shown = dialog.capture()
                if shown:
                    button = "save" if re.search(r"\bsave\b", shown, re.I) else "open"
                    dialog.click(button)
            except subprocess.CalledProcessError:
                pass
        eventually(lambda: dialog.wid not in self.desktop.visible_windows())
        self.desktop.x("windowfocus", self.wid)

    def close_window(self):
        # A real WM_DELETE_WINDOW event, without driving the user's window manager.
        class Message(ctypes.Structure):
            _fields_ = [("type", ctypes.c_int), ("serial", ctypes.c_ulong),
                        ("send_event", ctypes.c_int), ("display", ctypes.c_void_p),
                        ("window", ctypes.c_ulong), ("message_type", ctypes.c_ulong),
                        ("format", ctypes.c_int), ("data", ctypes.c_long * 5)]
        class Event(ctypes.Union):
            _fields_ = [("message", Message), ("padding", ctypes.c_long * 24)]
        xlib = ctypes.CDLL("libX11.so.6")
        xlib.XOpenDisplay.argtypes = [ctypes.c_char_p]
        xlib.XOpenDisplay.restype = ctypes.c_void_p
        xlib.XInternAtom.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_int]
        xlib.XInternAtom.restype = ctypes.c_ulong
        xlib.XSendEvent.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_int,
                                   ctypes.c_long, ctypes.POINTER(Event)]
        xlib.XCloseDisplay.argtypes = [ctypes.c_void_p]
        connection = xlib.XOpenDisplay(self.desktop.env["DISPLAY"].encode())
        assert connection
        event = Event()
        event.message = Message(33, 0, 1, connection, int(self.wid),
                                xlib.XInternAtom(connection, b"WM_PROTOCOLS", 0), 32,
                                (ctypes.c_long * 5)(xlib.XInternAtom(connection, b"WM_DELETE_WINDOW", 0), 0, 0, 0, 0))
        try:
            assert xlib.XSendEvent(connection, int(self.wid), 0, 0, ctypes.byref(event))
        finally:
            xlib.XCloseDisplay(connection)


class DesktopTests(unittest.TestCase):
    def setUp(self):
        root = None
        if OPTIONS.artifacts:
            artifacts = Path(OPTIONS.artifacts).resolve()
            artifacts.mkdir(parents=True, exist_ok=True)
            root = Path(tempfile.mkdtemp(prefix=self._testMethodName + "-", dir=artifacts))
        if root is None:
            temp = tempfile.TemporaryDirectory(prefix="kaos-desktop-test-")
            self.addCleanup(temp.cleanup)
            root = Path(temp.name)
        self.desktop = Desktop(root, OPTIONS.binary, OPTIONS.xvfb)
        self.addCleanup(self.desktop.close)

    def local_service(self):
        requests = []
        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *args):
                pass

            def do_GET(self):
                requests.append(self.path)
                body = (b"User-agent: *\nAllow: /\n" if self.path == "/robots.txt" else
                        b"<html><title>Desktop fixture</title><body><h1>LOCAL WEB RECEIPT</h1>"
                        b"<p>The native browser loaded this page from the test server.</p></body></html>")
                self.send_response(200)
                self.send_header("Content-Type", "text/plain" if self.path == "/robots.txt" else "text/html")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def do_POST(self):
                request = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                requests.append(request)
                body = json.dumps({"choices": [{"message": {"role": "assistant", "content": "LOCAL CHAT RECEIPT"},
                                                 "finish_reason": "stop"}],
                                   "usage": {"prompt_tokens": 12, "completion_tokens": 4}}).encode()
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)
        server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        def close():
            server.shutdown()
            server.server_close()
            thread.join(timeout=3)
        self.addCleanup(close)
        return f"http://127.0.0.1:{server.server_port}", requests

    def visual_source(self):
        window = self.desktop.start("visual", '("ui desktop" |([calls] <>)|)')
        window.wait_text("open in editor")
        window.click("open in editor")
        window.wait_text("File, search & output")
        return window

    def test_real_file_dialogs_and_dry_run(self):
        window = self.visual_source()
        initial = self.desktop.root / "initial.rebis"
        window.file_dialog_path(initial, lambda: window.click("save as", y_min=90))
        eventually(lambda: initial.exists())
        source = self.desktop.root / "opened.rebis"
        source.write_text('("desktop-file" |([calls] <>)|)')
        # The outlined Browse button and its neighboring Open button are both
        # intermittently omitted by sparse OCR. The source pane's file row is
        # stable at this size, so use the Browse button's center directly.
        def browse_file():
            window.click_at(801, 178)
        window.file_dialog_path(source, browse_file)
        window.wait_text("desktop-file")
        saved = self.desktop.root / "saved.rebis"
        window.file_dialog_path(saved, lambda: window.click("save as", y_min=90))
        eventually(lambda: saved.exists())
        self.assertEqual(saved.read_text(), source.read_text())
        window.click("run", y_min=70, y_max=145, x_min=RAIL)
        window.wait_text("FILE ACCESS")
        window.capture("run-options")
        # The run panel scrolls internally when the native window is short.
        self.desktop.x("mousemove", "--window", window.wid, 780, 600,
                       "click", "--repeat", 15, "--delay", 40, 5)
        time.sleep(.2)
        window.click("run", y_min=400, last=True)
        window.wait_text("DONE")
        window.capture("completed-run")

    def test_small_run_dialog_controls_remain_reachable(self):
        window = self.visual_source()
        window.click("run", y_min=70, y_max=145, x_min=RAIL)
        window.wait_text("FILE ACCESS")
        window.resize(640, 360)
        window.scroll()
        window.wait_text("cancel", timeout=3)
        window.click("cancel")
        window.wait_text("File, search & output")
        window.wait_text("save as")
        window.click("sigil chat")
        window.wait_text("send")
        window.capture("small-source")

    def test_native_pages(self):
        pages = [
            ("settings", "SEARCH CONFIGURATION"), ("runs", "No runs yet"),
            ("actions", "NATIVE VISUAL SURFACES"), ("processes", "nothing is running detached"),
            ("web", "robots.txt"), ("chat", "send"), ("source", "Save as sigil"),
            ("sigils", "std/amend"), ("drawn sigils", "drag to draw"),
            ("generation", "PROMPT BIN"), ("sound", "export wav"), ("system", "publish component"),
        ]
        for tab, expected in pages:
            with self.subTest(tab=tab):
                window = self.desktop.start("visual", '("page fixture" |([calls] <>)|)')
                window.wait_text("open in editor")
                window.resize(1600, 1000)
                window.click(tab, x_max=RAIL)
                window.wait_text(expected)
                window.capture("page-" + tab)
                window.child.terminate()
                window.child.wait(timeout=5)

    def test_pdf_export(self):
        window = self.desktop.start("visual", '("pdf fixture" |([calls] <>)|)')
        window.wait_text("open in editor")
        destination = self.desktop.root / "export.pdf"
        window.file_dialog_path(destination, lambda: window.click("export PDF"))
        eventually(lambda: destination.exists())
        self.assertTrue(destination.read_bytes().startswith(b"%PDF-"))
        self.assertGreater(destination.stat().st_size, 500)

    def test_integrated_float_preview_resize_dock_and_fit(self):
        window = self.desktop.start("visual", 'docking-draft (')
        window.wait_text("File, search & output")
        before = set(self.desktop.visible_windows())
        def begin_drag(start, destination):
            self.desktop.x("mousemove", "--sync", "--window", window.wid, *start)
            time.sleep(.12)
            self.desktop.x("mousedown", "1")
            time.sleep(.12)
            self.desktop.x("mousemove", "--sync", "--window", window.wid, *destination)
            time.sleep(.15)
        # The selected tab uses inverted text; OCR can mistake it for the
        # separate +source button. This fixture opens mandala then source.
        x, y = 105, 52
        self.desktop.x("keydown", "Alt_L")
        begin_drag((x, y), (420, 220))
        window.ocr_threshold = 65  # White preview text on a translucent gray fill.
        window.wait_text("Float release to place")
        window.capture("floating-preview-before-drop")
        self.desktop.x("mouseup", "1")
        self.desktop.x("keyup", "Alt_L")
        window.ocr_threshold = None
        time.sleep(.3)
        self.assertEqual(set(self.desktop.visible_windows()), before, "floating stays in the app viewport")
        # The external tab's default preview is 360x348; enlarge the resulting
        # window from its bottom-right corner with an actual border drag.
        begin_drag((730, 554), (1100, 750))
        self.desktop.x("mouseup", "1")
        window.wait_text("docking-draft")
        window.capture("floating-resized")
        # Drag the integrated title over the right edge of the docking space.
        begin_drag((450, 220), (1260, 450))
        # Full-page sparse OCR can omit the small caption over a busy source
        # editor. Read its region at higher resolution while the button is held.
        def docking_caption():
            window.capture("docking-preview-before-drop")
            crop = Image.open(self.desktop.root / "docking-preview-before-drop.png").crop((850, 375, 1100, 515))
            encoded = io.BytesIO()
            ImageOps.invert(crop.convert("L")).resize((750, 420)).save(encoded, format="PNG")
            text = subprocess.check_output(["tesseract", "stdin", "stdout", "--psm", "6"],
                input=encoded.getvalue(), stderr=subprocess.DEVNULL, timeout=15).decode()
            return "dockright" in re.sub(r"\W", "", text.casefold())
        eventually(docking_caption)
        self.desktop.x("mouseup", "1")
        window.ocr_threshold = None
        window.wait_text("docking-draft")
        window.capture("docked-right")
        begin_drag((640, 450), (730, 450))
        self.desktop.x("mouseup", "1")
        window.capture("docked-resized")
        window.resize(800, 600)
        window.wait_text("docking-draft")
        window.capture("automatic-fit-small")
        window.resize(1280, 820)
        window.wait_text("docking-draft")
        window.capture("automatic-fit-restored")

    def test_detached_window_returns_to_parent(self):
        window = self.desktop.start("visual", 'detached-fixture (')
        window.wait_text("File, search & output")
        window.capture()
        # Tearing off goes through the command palette, which is reachable
        # from the keyboard wherever the pointer is.
        def tear():
            window.key("ctrl+k")
            window.wait_text("Search places, tabs, and commands")
            window.type("native window")
            window.key("Return")
        detached = window.dialog(tear)
        detached.wait_text("detached-fixture")
        detached.capture("detached-window")
        detached.close_window()
        detached.wait_text("Close detached window")
        detached.click("confirm")
        eventually(lambda: detached.wid not in self.desktop.visible_windows())
        window.wait_text("detached-fixture")
        window.capture("returned-window")

    def test_web_read_uses_local_service(self):
        base, requests = self.local_service()
        window = self.desktop.start("visual")
        window.wait_text("Search, go anywhere, or run a command")
        window.click("web", x_max=RAIL)
        window.wait_text("robots.txt")
        window.click_at(RAIL + 180, 158)
        window.type(base + "/page")
        window.click("read", y_min=145, y_max=180, x_min=RAIL + 800)
        window.wait_text("LOCAL WEB RECEIPT", timeout=20)
        self.assertIn("/robots.txt", requests)
        self.assertIn("/page", requests)
        window.capture("web-loaded")

    def test_chat_reply_and_saved_session(self):
        base, requests = self.local_service()
        self.desktop.env.update(OPENAI_BASE_URL=base + "/v1", OPENAI_API_KEY="local-test-only",
                                KAOS_MODEL="openai:desktop-test")
        window = self.desktop.start("visual")
        window.wait_text("Search, go anywhere, or run a command")
        window.click("chat", x_max=RAIL)
        window.wait_text("send")
        # The composer follows the footer height; locate its row instead of
        # typing into a fixed coordinate that can fall on the status bar.
        window.capture()
        composer_x, composer_y = window.locate("Ask Kaos anything", x_min=RAIL)
        window.click_at(composer_x, composer_y)
        window.type("Show the fixture reply")
        window.key("Return")
        window.wait_text("Answer only")
        window.click("Answer only")
        window.wait_text("LOCAL CHAT RECEIPT", timeout=20)
        self.assertTrue(any(isinstance(r, dict) and r.get("model") == "desktop-test" for r in requests))
        metered_calls = sum(isinstance(r, dict) and r.get("model") == "desktop-test" for r in requests)
        window.wait_text(f"{12 * metered_calls} in")
        window.wait_text(f"{4 * metered_calls} out")
        sessions = self.desktop.root / "sessions"
        eventually(lambda: any("LOCAL CHAT RECEIPT" in p.read_text(errors="replace")
                               for p in sessions.rglob("*") if p.is_file()))
        window.capture("chat-reply")

    def test_action_credential_status_stream(self):
        window = self.desktop.start("visual")
        window.wait_text("Search, go anywhere, or run a command")
        window.click("actions", x_max=RAIL)
        window.wait_text("NATIVE VISUAL SURFACES")
        window.capture()
        kind_x, kind_y = window.locate("rite", x_min=RAIL)
        window.click_at(kind_x + 80, kind_y)
        # The native action picker is taller than its visible area. Scroll its
        # menu so later options can be selected through their actual labels.
        self.desktop.x("mousemove", "--window", window.wid, kind_x + 90, kind_y + 120,
                       "click", "--repeat", 6, "--delay", 35, 5)
        time.sleep(.2)
        window.wait_text("credential status")
        window.click("credential status", y_min=160)
        window.wait_text("run credential status")
        window.click("run credential status")
        window.wait_text("DONE")
        window.wait_text("OPENROUTER_API_KEY")
        window.wait_text("unset")
        window.capture("credential-status")

    def test_telegram_configuration(self):
        window = self.desktop.start("telegram", "visual")
        window.wait_text("Configuration")
        window.click("Save")
        window.wait_text("Enter a valid")
        for label, value in [("Bot token", "12345:desktop_fixture_token_1234567890"),
                             ("Approved user IDs", "12345")]:
            window.capture()
            _, y = window.locate(label)
            window.click_at(150, y + 23)
            window.key("ctrl+a")
            window.type(value)
        window.click("Save")
        window.wait_text("Saved. Stop and start")
        settings = self.desktop.root / "config/kaos/telegram/config.json"
        data = json.loads(settings.read_text())
        self.assertEqual(data["allowed_users"], [12345])
        self.assertEqual(settings.stat().st_mode & 0o777, 0o600)
        window.click("Reload")
        window.wait_text("Reloaded saved settings")
        window.capture("telegram-saved")


    def test_keyboard_tab_navigation(self):
        window = self.desktop.start("visual", '("tab-seed" |([calls] <>)|)')
        window.wait_text("open in editor")
        window.key("ctrl+t")
        window.wait_text("nothing drawn yet")
        window.key("ctrl+Tab")
        window.wait_text("open in editor")
        window.key("ctrl+shift+Tab")
        window.wait_text("nothing drawn yet")
        window.key("ctrl+w")
        window.wait_text("open in editor")
        window.click("open in editor")
        window.wait_text("File, search & output")
        window.click_at(RAIL + 120, 80)
        window.key("ctrl+t")
        window.wait_text("nothing drawn yet")
        window.key("ctrl+w")
        window.wait_text("File, search & output")
        window.capture("after-shortcuts")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", default="target/debug/kaos")
    parser.add_argument("--xvfb", default=find_xvfb())
    parser.add_argument("--artifacts")
    OPTIONS, args = parser.parse_known_args()
    if not OPTIONS.xvfb:
        parser.error("Xvfb is required (install it or pass --xvfb PATH)")
    unittest.main(argv=[__file__, *args], verbosity=2)
