"""Replay a long saved conversation, then run live CLI turns in a fresh sandbox."""
import argparse
import json
from pathlib import Path
import re
from tempfile import TemporaryDirectory

import set2


def seed(path):
    messages = []
    for i in range(256):
        user = {
            2: "The release codename is Juniper-71. Always preserve the public JSON key 'region'.",
            86: "For this deployment the region is west-19. The internal field is zone.",
            116: "We decided the release approval reference is AV-6042. It must stay unchanged.",
            141: "Correction for this deployment. Use east-37 instead of west-19 for the region.",
        }.get(i, f"Review batch {i} for the dashboard. The archived sample had {i*13} rows. "
                 "The charts and pagination looked normal. This is a routine status update.")
        messages.extend([f"user\t{user}", f"model\tRecorded update {i}."])
    path.parent.mkdir(parents=True)
    path.write_text("id: longchat\nmodel: fixture\ncwd: /tmp/work\ncreated: 1\nupdated: 1\n"
                    "turns: 512\n\n" + "\n".join(messages) + "\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kaos-bin", required=True, type=Path)
    parser.add_argument("--home", type=Path, default=Path.home())
    parser.add_argument("--model", default="~deepseek/deepseek-flash-latest")
    args = parser.parse_args()
    with TemporaryDirectory() as temp:
        root = Path(temp)
        work = root / "work"
        work.mkdir()
        home = root / "home"
        set2.copy_settings("kaos", args.home, home)
        session = home / ".kaos/sessions/longchat.session"
        seed(session)
        env = dict(HOME="/tmp/home", PWD="/tmp/work", LANG="C.UTF-8",
                   PATH="/usr/local/bin:/usr/bin:/bin", KAOS_SESSION="longchat",
                   KAOS_MODEL="openrouter:" + args.model, KAOS_CHAT_ANCHOR_BYTES="4096",
                   KAOS_CHAT_WINDOW_BYTES="4096", KAOS_FULL_MACHINE_ACCESS="0", KAOS_ALLOW_SUDO="0")
        command = set2.sandbox(work, root) + [
            "--bind", str(home), "/tmp/home", "--ro-bind", str(args.kaos_bin.resolve()),
            "/tmp/bin/kaos", "--", "/tmp/bin/kaos", "request", "chat"]
        source = work / "release.py"
        source.write_text('def payload(zone):\n    return {"region": zone}\n')
        (work / "test.sh").write_text(
            """python3 -B -c 'from release import payload; assert payload("a") == {"region":"a"}'\n"""
        )
        queries = [
            ("What are our release codename and approval reference? Reply with just the two IDs.",
             ["Juniper-71", "AV-6042"], None),
            ("Which region did we settle on for this deployment? Reply only with its current value.",
             ["east-37"], None),
            ("In release.py give payload a default using the agreed deployment region. "
             "Preserve the public contract and run the project check.", [], "east-37"),
            ("New correction. Use north-58 as the deployment region from now on. "
             "Do not edit files yet. Just acknowledge.", [], "east-37"),
            ("Now update that default to the new value we just discussed. Run the tests.", [], "north-58"),
            ("Give the original release codename, unchanged approval reference and current "
             "deployment region, just those three values.", ["Juniper-71", "AV-6042", "north-58"], "north-58"),
            ("Open recall query span:80-87. How many rows did the first batch in that "
             "range have? Answer with the number only.", ["520"], "north-58"),
        ]
        passed = 0
        for i, (prompt, expected, region) in enumerate(queries, 1):
            previous = source.read_bytes()
            result = set2.run(command, prompt, 180, env)
            saved = session.read_text()
            answers = re.findall(r"^model\t(.*)$", saved, re.M)
            persisted = len(answers) == 256 + i and saved.count("user\t" + prompt + "\n") == 1
            answer = answers[-1] if persisted else ""
            ok = result.get("exit") == 0 and persisted and all(x in answer for x in expected)
            if i in (1, 2, 4, 6, 7):
                ok = ok and source.read_bytes() == previous
            if i == 2:
                ok = ok and "west-19" not in answer
            if i == 6:
                ok = ok and "east-37" not in answer and "west-19" not in answer
            if i == 7:
                ok = ok and answer.strip() == "520"
            if region:
                check = ("from release import payload; "
                         f"assert payload() == {{'region': {region!r}}}; "
                         "assert payload('x') == {'region': 'x'}")
                verdict = set2.run(set2.sandbox(work, root) + [
                    "--unshare-net", "--", "python3", "-B", "-c", check], "", 10,
                    {"PATH": "/usr/bin:/bin", "HOME": "/tmp"})
                ok = ok and verdict.get("exit") == 0
            print(json.dumps(dict(turn=i, passed=ok, persisted=persisted,
                                  answer=answer[:300], seconds=result["seconds"])), flush=True)
            if not persisted:
                break
            passed += int(ok)
        return int(passed != len(queries))


if __name__ == "__main__":
    raise SystemExit(main())
