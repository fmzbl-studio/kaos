#!/usr/bin/env python3
"""Measure visual hot paths with synthetic state; never launch a model or GUI.

    python3 tests/performance_audit.py
    python3 tests/performance_audit.py --output target/performance-audit/recheck

Release compilation is excluded from timings. Results are descriptive, not
wall-clock CI assertions. Run on an otherwise quiet machine for comparisons.
"""

import argparse
import datetime
import json
import os
from pathlib import Path
import platform
import subprocess
import tempfile


REPO = Path(__file__).resolve().parents[1]


def command_text(*command):
    return subprocess.check_output(command, cwd=REPO, text=True).strip()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, default=REPO / "target/performance-audit/recheck")
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    print("Building release benchmarks (excluded from measurements)…", flush=True)
    command = ["cargo", "test", "--offline", "--release", "-p", "kaos-visual", "--lib"]
    with (output / "build.log").open("w") as log:
        subprocess.run(command + ["--no-run"], cwd=REPO, stdout=log, stderr=subprocess.STDOUT, check=True)

    rows = []
    logs = []
    with tempfile.TemporaryDirectory(prefix="kaos-performance-") as temporary:
        root = Path(temporary)
        env = {key: value for key, value in os.environ.items()
               if not key.startswith(("KAOS_", "OPENROUTER_", "OPENAI_", "ANTHROPIC_"))}
        env.update({
            "KAOS_SESSION_DIR": str(root / "sessions"),
            "KAOS_PROCESSES_DIR": str(root / "processes"),
            "KAOS_PLEROMA": str(root),
            "KAOS_MODEL": "sim", "KAOS_AUTO": "0", "KAOS_CHAOS": "0",
            "KAOS_COLLECTION_FETCH": "0", "KAOS_THINK": "off",
        })
        for leaf in ("sessions", "processes"):
            (root / leaf).mkdir()
        cases = [
            ("hot-paths", "performance_audit_", None),
            ("chat", "frame_cost_of_a_long_chat", None),
            ("multiverse-small", "multiverse::tests::scale_bench", "1,2,4,36"),
            ("multiverse-large", "multiverse::tests::scale_bench", "3,5,20,24"),
        ]
        for name, test, scale in cases:
            print(f"Measuring {name}…", flush=True)
            case_env = env.copy()
            if scale:
                case_env["MULTIVERSE_SCALE"] = scale
            completed = subprocess.run(
                command + [test, "--", "--ignored", "--nocapture", "--test-threads=1"],
                cwd=REPO, env=case_env, text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
            )
            log_name = name + ".log"
            (output / log_name).write_text(completed.stdout)
            logs.append(log_name)
            completed.check_returncode()
            if "1 passed" not in completed.stdout and name != "hot-paths":
                raise RuntimeError(f"Benchmark did not run: {name}; inspect {log_name}")
            for line in completed.stdout.splitlines():
                if "PERF {" in line:
                    row = json.loads(line.split("PERF ", 1)[1])
                    rows.append(row)
                    print(json.dumps(row, sort_keys=True), flush=True)
    if {row["case"] for row in rows} != {"upward_poll", "retired_logs", "god_history", "abraxas_chat"}:
        raise RuntimeError("Missing a performance case; inspect the logs")
    result = {
        "measured_at_utc": datetime.datetime.now(datetime.timezone.utc).isoformat(),
        "git_revision": command_text("git", "rev-parse", "HEAD"),
        "tracked_changes": bool(command_text("git", "status", "--porcelain", "--untracked-files=no")),
        "rustc": command_text("rustc", "--version"),
        "platform": platform.platform(), "logical_cpus": os.cpu_count(),
        "profile": "release; synthetic isolated fixtures; sequential measurements",
        "limitations": ["Headless rendering excludes GPU, compositor and native first paint.",
                        "Filesystem caches and other processes affect wall-clock results.",
                        "Cold means a fresh fixture/object, not a flushed OS page cache.",
                        "See logs for existing chat and Multiverse scale benchmarks."],
        "benchmarks": rows, "logs": logs,
    }
    (output / "results.json").write_text(json.dumps(result, indent=2) + "\n")
    print(f"Results: {output / 'results.json'}", flush=True)


if __name__ == "__main__":
    main()
