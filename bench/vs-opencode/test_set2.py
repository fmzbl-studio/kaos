"""Offline checks for the comparison protocol. Run with unittest discover."""
import json
from pathlib import Path
import shutil
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest

import set2


class ComparisonTests(unittest.TestCase):
    def test_errors_are_counted_separately_from_graded_failures(self):
        rows = [
            dict(agent="kaos", repeat=1, status="graded", solved=True, seconds=2),
            dict(agent="kaos", repeat=1, status="graded", solved=False, seconds=6),
            dict(agent="kaos", repeat=2, status="timeout", seconds=360),
        ]
        result = set2.summarize(rows)["kaos"]
        self.assertEqual(result["solved_per_repeat"], [1, 0])
        self.assertEqual(result["graded"], 2)
        self.assertEqual(result["statuses"]["timeout"], 1)
        self.assertEqual(result["median_seconds"], 4)

    @unittest.skipUnless(shutil.which("bwrap"), "requires bubblewrap")
    def test_single_multiline_request_and_delayed_grader(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            task = root / "tasks" / "example"
            (task / "repo").mkdir(parents=True)
            (task / "hidden").mkdir()
            prompt = 'First line\n\nSecond "line"'
            grade = "cmp expected actual"
            (task / "task.sexp").write_text(
                f"(:prompt {json.dumps(prompt)} :grade {json.dumps(grade)})"
            )
            (task / "hidden" / "expected").write_text(
                prompt + "\n\nWork in the current directory. Fix or build what the task asks."
            )
            fake = root / "fake"
            fake.write_text("""#!/bin/sh
set -eu
test ! -e expected
test ! -e actual
case "$1" in
  request) test "$2" = chat && cat >actual ;;
  run) test "$4" = --auto && printf %s "$5" >actual ;;
  *) exit 1 ;;
esac
echo '120 tokens over 3 calls'
""")
            fake.chmod(0o755)
            args = SimpleNamespace(
                binaries=dict.fromkeys(set2.AGENTS, str(fake)),
                homes=dict.fromkeys(set2.AGENTS, root),
                model="fixture", timeout=10, grader_timeout=10,
            )
            for agent in set2.AGENTS:
                with self.subTest(agent=agent):
                    row = set2.attempt(agent, task, args)
                    self.assertTrue(row.get("solved"), row)
                    if agent == "kaos":
                        self.assertEqual(row["calls"], 3)
