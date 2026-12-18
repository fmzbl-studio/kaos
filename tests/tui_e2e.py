"""Real PTY/UI tests. Run: python3 tests/tui_e2e.py --binary target/debug/kaos.

Requires Python 3, a POSIX terminal, and tests/ui-requirements.txt. Assertions
read the emulated screen, not raw ANSI output or implementation source.
"""

import argparse
import errno
import fcntl
import os
from pathlib import Path
import pty
import select
import signal
import struct
import subprocess
import tempfile
import termios
import time
import unittest

import pyte
from ui_test_env import isolated_env


class Terminal:
    def __init__(self, root, args=()):
        self.root = Path(root)
        self.screen = pyte.Screen(140, 40)
        self.stream = pyte.ByteStream(self.screen)
        self.status = None
        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            os.chdir(root)
            os.execve(BINARY, [BINARY, *args], isolated_env(root))
        self.resize(140, 40)

    def resize(self, columns, rows):
        fcntl.ioctl(self.fd, termios.TIOCSWINSZ, struct.pack("HHHH", rows, columns, 0, 0))
        self.screen.resize(lines=rows, columns=columns)
        os.kill(self.pid, signal.SIGWINCH)

    @property
    def text(self):
        return "\n".join(self.screen.display)

    def pump(self, timeout=0.05):
        if select.select([self.fd], [], [], timeout)[0]:
            try:
                data = os.read(self.fd, 65536)
            except OSError as error:
                if error.errno != errno.EIO:
                    raise
            else:
                self.stream.feed(data)
        if self.status is None:
            waited, status = os.waitpid(self.pid, os.WNOHANG)
            if waited:
                self.status = os.waitstatus_to_exitcode(status)

    def wait(self, text, timeout=8):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            self.pump()
            if text in self.text:
                return
            if self.status is not None:
                break
        raise AssertionError(f"Expected {text!r}; exit={self.status}\n{self.text}")

    def send(self, keys):
        os.write(self.fd, keys.encode())

    def palette(self, command):
        self.send("\x0b")  # Ctrl-K, from any editor mode.
        self.send(command)
        self.send("\r")

    def chat_command(self, command):
        self.send("/" + command + "\r")

    def exited(self):
        deadline = time.monotonic() + 4
        while self.status is None and time.monotonic() < deadline:
            self.pump()
        if self.status != 0:
            raise AssertionError(f"Expected clean exit, got {self.status}\n{self.text}")

    def close(self):
        # Only this test's session/process group; never a machine-wide stop.
        try:
            os.killpg(self.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        if self.status is None:
            _, status = os.waitpid(self.pid, 0)
            self.status = os.waitstatus_to_exitcode(status)
        os.close(self.fd)


class TuiE2E(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix="kaos-tui-e2e-")
        self.root = Path(self.temp.name)
        self.addCleanup(self.temp.cleanup)

    def start(self, args=()):
        app = Terminal(self.root, args)
        self.addCleanup(app.close)
        return app

    def editor(self):
        app = self.start()
        app.wait("REBIS")
        app.send(" ")  # Startup consumes the first gesture without editing.
        app.pump()
        return app

    def test_source_paste_save_views_and_reopen(self):
        app = self.editor()
        app.palette("vim off")
        app.wait("Vim")
        source = '(-> "café 東京" "review")'
        app.send("\x1b[200~" + source + "\x1b[201~")
        app.wait("café")
        app.palette("save saved.rebis")
        app.wait("saved")
        self.assertEqual((self.root / "saved.rebis").read_text(), source)
        for command, expected in [("tree", "expression tree view"),
                                  ("panel hide", "right panel hidden"),
                                  ("panel show", "right panel shown"),
                                  ("source", "source focus")]:
            app.palette(command)
            app.wait(expected)
        app.palette("chat")
        app.wait("Say what you want done")
        app.chat_command("rebis")
        app.wait("café")
        app.palette("save roundtrip.rebis")
        app.wait("roundtrip.rebis")
        self.assertEqual((self.root / "roundtrip.rebis").read_text(), source)

    def test_host_commands_are_reachable_from_the_editor(self):
        app = self.editor()
        app.palette("auto on")
        app.wait("FULL AUTO")
        app.palette("auto off")
        app.wait("SUPERVISED")
        app.palette("background on")
        app.wait("BACKGROUND on")
        app.palette("depth unknown")
        app.wait("usage: /depth")
        app.palette("attempts 0")
        app.wait("usage: /attempts N")
        app.palette("processes pause nonexistent-ui-test")
        app.wait("no process called nonexistent-ui-test")
        app.chat_command("processes input nonexistent port")
        app.wait("usage: /processes input")
        app.chat_command("processes resuem nonexistent")
        app.wait("unknown process command: resuem")

    def test_process_pause_resume_and_input_reach_a_real_child(self):
        child = subprocess.Popen(["sleep", "60"], start_new_session=True)
        def cleanup_child():
            if child.poll() is None:
                os.killpg(child.pid, signal.SIGKILL)
            child.wait(timeout=3)
        self.addCleanup(cleanup_child)
        registry = self.root / "processes"
        registry.mkdir()
        (registry / "ui-fixture.run").write_text(
            f"id ui-fixture\npid {child.pid}\nstarted {int(time.time())}\n"
            f"cwd {self.root}\nlabel UI fixture\narg sleep\narg 60\n")
        inlet = self.root / "answer.inlet"
        (registry / "ui-fixture.inlet").write_text(str(inlet))
        app = self.editor()
        app.palette("processes pause ui-fixture")
        app.wait("paused ui-fixture")
        # Observe OS state changes, independently of the UI's success labels.
        def wait_child_change(options, predicate, message):
            deadline = time.monotonic() + 3
            while time.monotonic() < deadline:
                _, state = os.waitpid(child.pid, os.WNOHANG | options)
                if predicate(state):
                    return
                app.pump()
            self.fail(message)

        wait_child_change(os.WUNTRACED, os.WIFSTOPPED, "pause did not suspend the child")
        app.chat_command("processes resume ui-fixture")
        app.wait("resumed ui-fixture")
        wait_child_change(os.WCONTINUED, os.WIFCONTINUED, "resume did not continue the child")
        app.chat_command("processes pause ui-fixture")
        wait_child_change(os.WUNTRACED, os.WIFSTOPPED, "second pause did not suspend the child")
        app.chat_command('processes input ui-fixture answer "hello café 東京"')
        app.wait("delivered answer to ui-fixture and resumed it")
        self.assertEqual(inlet.read_text(), "answer\nhello café 東京")
        wait_child_change(os.WCONTINUED, os.WIFCONTINUED, "input did not resume the child")
        self.assertIsNone(child.poll())

    def test_invalid_source_reports_diagnostic_and_survives_resize(self):
        path = self.root / "broken.rebis"
        path.write_text('(-> "unfinished"')
        app = self.start(["rebis", "edit", str(path)])
        app.wait("REBIS")
        app.palette("run")
        app.wait("fix the diagnostic")
        for columns, rows in [(40, 12), (20, 5), (160, 45)]:
            app.resize(columns, rows)
            for _ in range(3):
                app.pump()
            self.assertIsNone(app.status, app.text)
        app.wait("REBIS")
        app.palette("quit")
        app.wait("Quit Kaos?")
        app.send("y")
        app.exited()

    def test_config_and_sessions_can_be_opened_without_losing_source(self):
        app = self.editor()
        app.palette("vim off")
        app.wait("Vim")
        source = '"keep this unsaved buffer"'
        app.send("\x1b[200~" + source + "\x1b[201~")
        app.wait("keep this unsaved buffer")
        app.palette("config")
        app.wait("CONFIG")
        # Palette navigation can leave config and preserve its original source.
        app.palette("sessions")
        app.wait("no saved sessions yet")
        app.palette("rebis")
        app.wait("keep this unsaved buffer")
        app.palette("save config-preserved.rebis")
        app.wait("config-preserved.rebis")
        self.assertEqual((self.root / "config-preserved.rebis").read_text(), source)

    def test_telegram_configuration_screen_and_validation(self):
        version = subprocess.check_output([BINARY, "--version"], env=isolated_env(self.root), text=True)
        if "telegram" not in version:
            self.skipTest("binary built without --features telegram")
        app = self.start(["telegram"])
        app.wait("ABRAXAS / TELEGRAM")
        app.send("\x13")  # Save invalid empty config: validation must prevent startup.
        app.wait("token")
        self.assertFalse((self.root / "config/kaos/telegram/config.json").exists())
        app.resize(60, 18)
        app.wait("ABRAXAS / TELEGRAM")
        app.send("\x1b")
        app.exited()


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", default="target/debug/kaos")
    options, remaining = parser.parse_known_args()
    BINARY = str(Path(options.binary).resolve())
    if not os.access(BINARY, os.X_OK):
        parser.error(f"build the TUI binary first: {BINARY}")
    unittest.main(argv=[__file__, *remaining], verbosity=2)
