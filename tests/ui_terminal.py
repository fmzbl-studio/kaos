"""Drive the real ratatui application through a PTY (requires pyte).

Run after cargo build --all-features: python3 tests/ui_terminal.py
All files, subprocesses and process records belong to temporary test homes.
"""
import argparse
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
from ui_desktop import eventually, isolated_env


class Terminal:
    def __init__(self, root, binary):
        self.root = Path(root)
        self.env = isolated_env(root)
        self.env["TERM"] = "xterm-256color"
        self.screen = pyte.Screen(150, 42)
        self.stream = pyte.Stream(self.screen)
        self.master, slave = pty.openpty()
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 42, 150, 0, 0))
        self.child = subprocess.Popen([binary], stdin=slave, stdout=slave, stderr=slave,
                                      cwd=root, env=self.env, start_new_session=True)
        os.close(slave)
        self.wait("SOURCE")
        self.send("\x1b")  # dismiss the opening star
        self.wait("VALID")

    def send(self, text):
        os.write(self.master, text.encode())

    def read(self):
        while select.select([self.master], [], [], .03)[0]:
            try:
                data = os.read(self.master, 65536)
            except OSError:
                break
            if not data:
                break
            self.stream.feed(data.decode(errors="replace"))
        return "\n".join(self.screen.display)

    def wait(self, text, timeout=10):
        try:
            return eventually(lambda: text.casefold() in self.read().casefold(), timeout)
        except AssertionError:
            raise AssertionError(f"missing {text!r}:\n{self.read()}")

    def command(self, command, expected, confirmation=None):
        self.send("\x0b")
        self.wait("COMMANDS")
        self.send(command + "\r")
        if confirmation:
            # A newer host can ask before deleting a process record. Accept
            # only the named dialog; the final output must still be observed.
            def result_or_dialog():
                screen = self.read().casefold()
                return expected.casefold() in screen or confirmation.casefold() in screen
            eventually(result_or_dialog)
            if confirmation.casefold() in self.read().casefold():
                self.send("y")
        self.wait(expected)

    def close(self):
        try:
            os.killpg(self.child.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        self.child.wait(timeout=5)
        os.close(self.master)


class TerminalTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix="kaos-ui-terminal-")
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.terminal = Terminal(self.root, OPTIONS.binary)
        self.addCleanup(self.terminal.close)

    def test_rebis_commands_and_transcript_output(self):
        tui = self.terminal
        tui.command("auto off", "SUPERVISED")
        tui.command("processes", "no detached runs")
        tui.command("rebis", "SOURCE")
        tui.command("auth", "openai unset")
        tui.command("rebis", "SOURCE")
        tui.command("collection status", "kaos collection update fetches it")
        tui.command("rebis", "SOURCE")
        tui.command("rebis", "SOURCE")
        tui.command("web status", "renderer")

    def test_edit_save_reopen_and_resize(self):
        tui = self.terminal
        tui.send('("terminal-fixture" |([calls] <>)|)')
        tui.wait("terminal-fixture")
        path = self.root / "edited.rebis"
        tui.command(f"save {path}", "wrote")
        self.assertIn("terminal-fixture", path.read_text())
        fcntl.ioctl(tui.master, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 80, 0, 0))
        tui.screen.resize(24, 80)
        tui.command("chat", "KAOS")
        tui.command("rebis", "terminal-fixture")

    def test_process_pause_resume_and_input_reach_real_run(self):
        tui = self.terminal
        env = dict(tui.env, KAOS_PAUSE_ON_TRANSIENT="1",
                   KAOS_REBIS_INLET=str(self.root / "inlet"))
        output = self.root / "run.log"
        with output.open("w") as log:
            run = subprocess.Popen([OPTIONS.binary, "rebis", "run", "(&)"],
                                   stdin=subprocess.DEVNULL, stdout=log, stderr=log,
                                   env=env, cwd=self.root, start_new_session=True)
        def cleanup():
            if run.poll() is None:
                os.killpg(run.pid, signal.SIGKILL)
            run.wait(timeout=5)
        self.addCleanup(cleanup)
        eventually(lambda: "awaiting input on port input" in output.read_text())
        records = list((self.root / "processes").glob("*.run"))
        self.assertEqual(len(records), 1)
        run_id = records[0].stem
        # The registry's documented control sidecar points at this hosted inlet.
        (records[0].with_suffix(".inlet")).write_text(env["KAOS_REBIS_INLET"])
        tui.command(f"processes resume {run_id}", f"resumed {run_id}")
        tui.command(f"processes pause {run_id}", f"paused {run_id}")
        status = Path(f"/proc/{run.pid}/status")
        eventually(lambda: "T (stopped)" in status.read_text())
        tui.command(f"processes input {run_id} input terminal-reply", "delivered input")
        self.assertEqual(run.wait(timeout=8), 0)
        self.assertIn("terminal-reply", output.read_text())
        tui.command(f"processes forget {run_id}", f"forgot {run_id}",
                    confirmation="Forget process?")
        self.assertFalse(records[0].exists())


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", default="target/debug/kaos", type=lambda p: str(Path(p).resolve()))
    OPTIONS, args = parser.parse_known_args()
    unittest.main(argv=[__file__, *args], verbosity=2)
