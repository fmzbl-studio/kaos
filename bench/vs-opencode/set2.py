#!/usr/bin/env python3
"""Grade single-turn Kaos and OpenCode runs on the frozen Abraxas set2 suite.

Requires Linux bubblewrap. Each run sees only its own copy of the project
and a fresh home populated from the selected agent's config and credentials.
"""

import argparse
from collections import Counter
import json
import os
from pathlib import Path
import re
import shutil
import statistics
import stat
import subprocess
import tempfile
import time


TASKS = (
    "data-py data-js data-sh py-cache-bug py-config-rename py-report-feature "
    "py-shipping-refactor q-py q-js js-cli-feature js-debounce-bug "
    "sh-rotate-bug imp-contradict imp-missing"
).split()
AGENTS = ("kaos", "opencode")
CONFIG_FILES = {
    "kaos": (".config/kaos/config", ".config/kaos/credentials"),
    "opencode": (".local/share/opencode/auth.json", ".config/opencode"),
}


def field(task, name):
    source = (task / "task.sexp").read_text()
    match = re.search(r":" + name + r'\s+("(?:\\.|[^"\\])*")', source)
    if not match:
        raise ValueError(f"Missing {name} in {task}")
    return json.loads(match[1])


def wilson(solved, total):
    if not total:
        return None
    z = 1.959963984540054
    fraction = solved / total
    denominator = 1 + z**2 / total
    center = (fraction + z**2 / (2 * total)) / denominator
    margin = z * ((fraction * (1 - fraction) + z**2 / (4 * total)) / total)**0.5 / denominator
    return [max(0, center - margin), min(1, center + margin)]


def summarize(rows):
    summary = {}
    for agent in AGENTS:
        cells = [row for row in rows if row["agent"] == agent]
        graded = [row for row in cells if row["status"] == "graded"]
        if not cells:
            continue
        solved = sum(row["solved"] for row in graded)
        times = [row["seconds"] for row in graded]
        calls = [row["calls"] for row in graded if "calls" in row]
        rounds = sorted({row["repeat"] for row in cells})
        summary[agent] = {
            "statuses": dict(Counter(row["status"] for row in cells)),
            "solved": solved,
            "graded": len(graded),
            "solved_per_repeat": [
                sum(row["solved"] for row in graded if row["repeat"] == repeat)
                for repeat in rounds
            ],
            "wilson_95": wilson(solved, len(graded)),
            "median_seconds": statistics.median(times) if times else None,
            "calls": sum(calls) if calls and len(calls) == len(graded) else None,
        }
    return summary


def copy_settings(agent, source, home):
    home.mkdir()
    for name in CONFIG_FILES[agent]:
        original = source / name
        target = home / name
        if original.is_dir():
            shutil.copytree(original, target)
        elif original.is_file():
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(original, target)


def sandbox(work, tasks):
    # Keep provider networking. Mask the archive and other agents' workspaces.
    command = [
        "bwrap", "--die-with-parent", "--unshare-pid", "--ro-bind", "/", "/",
        "--proc", "/proc", "--dev", "/dev",
    ]
    masked = [Path("/home"), Path("/tmp"), Path("/var/tmp")]
    if not any(tasks.is_relative_to(path) for path in masked):
        masked.append(tasks)
    for path in masked:
        command.extend(["--tmpfs", str(path)])
    return command + ["--bind", str(work), "/tmp/work", "--chdir", "/tmp/work"]


def run(command, stdin, timeout, env):
    start = time.monotonic()
    try:
        result = subprocess.run(command, input=stdin, capture_output=True, text=True,
                                errors="replace", timeout=timeout, env=env)
    except subprocess.TimeoutExpired:
        return {"status": "timeout", "seconds": round(time.monotonic() - start, 2)}
    except OSError as error:
        return {"status": "sandbox_error", "seconds": round(time.monotonic() - start, 2),
                "diagnostic": str(error)}
    row = {
        "exit": result.returncode,
        "seconds": round(time.monotonic() - start, 2),
        "output": result.stdout + "\n" + result.stderr,
    }
    # Check stderr directly: the combined output starts with a newline when
    # bwrap writes its diagnostic there and stdout is empty.
    if any(line.lstrip().startswith("bwrap:") for line in result.stderr.splitlines()):
        row["status"] = "sandbox_error"
    return row


def copy_tree_without_symlinks(source, destination):
    """Copy regular files/directories only; never follow agent-created links."""
    source = Path(source)
    destination = Path(destination)
    destination.mkdir(parents=True, exist_ok=True)
    for entry in os.scandir(source):
        if entry.is_symlink():
            continue
        target = destination / entry.name
        if entry.is_dir(follow_symlinks=False):
            try:
                target_mode = target.lstat().st_mode
            except FileNotFoundError:
                target_mode = None
            if target_mode is not None and not stat.S_ISDIR(target_mode):
                target.unlink()
            copy_tree_without_symlinks(entry.path, target)
        elif entry.is_file(follow_symlinks=False):
            try:
                target_mode = target.lstat().st_mode
            except FileNotFoundError:
                target_mode = None
            if target_mode is not None:
                if stat.S_ISDIR(target_mode):
                    shutil.rmtree(target)
                else:
                    target.unlink()
            shutil.copy2(entry.path, target)


def attempt(agent, task, args):
    prompt = field(task, "prompt") + "\n\nWork in the current directory. Fix or build what the task asks."
    with tempfile.TemporaryDirectory(prefix="set2-") as directory:
        root = Path(directory)
        work = root / "work"
        shutil.copytree(task / "repo", work, symlinks=True)
        subprocess.run(["git", "init", "-q"], cwd=work, check=True)
        home = root / "home"
        copy_settings(agent, args.homes[agent], home)
        env = dict(LANG="C.UTF-8", HOME="/tmp/home", PWD="/tmp/work", PATH="/usr/local/bin:/usr/bin:/bin",
                   XDG_DATA_HOME="/tmp/home/.local/share", XDG_CONFIG_HOME="/tmp/home/.config",
                   XDG_CACHE_HOME="/tmp/home/.cache", XDG_STATE_HOME="/tmp/home/.local/state",
                   KAOS_FULL_MACHINE_ACCESS="0", KAOS_ALLOW_SUDO="0")
        command = sandbox(work, task.parent)
        command.extend(["--bind", str(home), "/tmp/home", "--ro-bind", args.binaries[agent],
                        f"/tmp/bin/{agent}", "--", f"/tmp/bin/{agent}"])
        if agent == "kaos":
            # The no-argument REPL would dispatch each line as a new turn.
            env["KAOS_MODEL"] = f"openrouter:{args.model}"
            command.extend(["request", "chat"])
            stdin = prompt
        else:
            command.extend(["run", "-m", f"openrouter/{args.model}", "--auto", prompt])
            stdin = ""
        row = run(command, stdin, args.timeout, env)
        if "status" in row:
            return row
        output = row.pop("output")
        counts = re.findall(r"tokens over (\d+) call", output)
        if agent == "kaos" and counts:
            row["calls"] = sum(map(int, counts))
        if "Model unavailable" in output or row.get("calls") == 0:
            return dict(row, status="provider_unavailable", diagnostic=output[-1000:])
        if row["exit"] or not output.strip():
            return dict(row, status="agent_error", diagnostic=output[-1000:])

        # Overlay only after the agent exits. Run the grader without agent credentials.
        grade = root / "grade"
        # Do not carry agent symlinks into the grading tree: hidden-file
        # overlay must never follow an agent-controlled destination link.
        copy_tree_without_symlinks(work, grade)
        copy_tree_without_symlinks(task / "hidden", grade)
        check = sandbox(grade, task.parent) + ["--unshare-net", "--", "sh", "-c", field(task, "grade")]
        grade_env = {"PATH": env["PATH"], "HOME": "/tmp", "LANG": "C.UTF-8"}
        verdict = run(check, "", args.grader_timeout, grade_env)
        if verdict.get("status") == "timeout":
            return dict(row, status="grader_timeout")
        if verdict.get("status") == "sandbox_error" or verdict.get("exit") in (126, 127):
            return dict(row, status="grader_error",
                        diagnostic=verdict.get("diagnostic", verdict.get("output", ""))[-1000:])
        row.update(status="graded", solved=verdict["exit"] == 0, grader_exit=verdict["exit"])
        if not row["solved"]:
            row["diagnostic"] = verdict["output"][-1500:]
        return row


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for agent in AGENTS:
        parser.add_argument(f"--{agent}-bin", default=agent)
        parser.add_argument(f"--{agent}-home", type=Path, default=Path.home())
    parser.add_argument("--task-dir", type=Path, default=Path.home() / "code/abraxas/bench/set2-data/tasks")
    parser.add_argument("--model", default="~deepseek/deepseek-flash-latest")
    parser.add_argument("--tasks", nargs="+", choices=TASKS, default=TASKS)
    parser.add_argument("--agents", nargs="+", choices=AGENTS, default=AGENTS)
    parser.add_argument("--repeats", type=int, default=3)
    parser.add_argument("--timeout", type=float, default=360)
    parser.add_argument("--grader-timeout", type=float, default=120)
    parser.add_argument("--output", type=Path, required=True, help="New JSONL file for per-run results")
    args = parser.parse_args()
    if min(args.repeats, args.timeout, args.grader_timeout) <= 0:
        parser.error("repeats and timeouts must be positive")
    if not shutil.which("bwrap"):
        parser.error("bubblewrap is required")
    args.task_dir = args.task_dir.expanduser().resolve()
    args.homes = {}
    args.binaries = {}
    for agent in args.agents:
        binary = shutil.which(getattr(args, agent + "_bin"))
        if not binary:
            parser.error(f"cannot find {agent} executable")
        args.binaries[agent] = str(Path(binary).resolve())
        args.homes[agent] = getattr(args, agent + "_home").expanduser().resolve()
    for task in args.tasks:
        for name in ("task.sexp", "repo", "hidden"):
            if not (args.task_dir / task / name).exists():
                parser.error(f"missing {task}/{name} under {args.task_dir}")

    rows = []
    args.output.parent.mkdir(parents=True, exist_ok=True)
    with args.output.open("x") as stream:
        for repeat in range(1, args.repeats + 1):
            order = args.agents if repeat % 2 else args.agents[::-1]
            for task in args.tasks:
                for agent in order:
                    row = attempt(agent, args.task_dir / task, args)
                    if row["status"] == "provider_unavailable":
                        time.sleep(3)
                        row = dict(attempt(agent, args.task_dir / task, args), retried=True)
                    row.update(agent=agent, model=args.model, task=task, repeat=repeat)
                    rows.append(row)
                    print(json.dumps(row), file=stream, flush=True)
                    print(repeat, task, agent, row["status"], row.get("solved"), flush=True)
    print(json.dumps(summarize(rows), indent=2))
    return int(any(row["status"] != "graded" for row in rows))


if __name__ == "__main__":
    raise SystemExit(main())
