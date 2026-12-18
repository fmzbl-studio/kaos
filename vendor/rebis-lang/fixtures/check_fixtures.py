#!/usr/bin/env python3
"""Offline validator for the portable release-review fixtures.

Owner: agent 24 (Fixtures Owner). Reads only; writes nothing. Exit 0 means every
fixture on disk satisfies the schema and its own declared expectation. Exit 1
prints each violated assertion.

This does NOT stand in for `rebis simulate --fixture <name>`: it checks the
fixture artifacts, not the library. See README.md "Status".

    python3 fixtures/check_fixtures.py
"""

from __future__ import annotations

import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))

RUN_HEADER_FIELDS = (
    "schema_version",
    "run_id",
    "program_digest",
    "module_digests",
    "input_digest",
    "runtime_version",
    "budget_profile",
    "parent_run",
)
REQUEST_FIELDS = ("op_id", "parent_step", "scope", "capability", "args", "attempt")
RECEIPT_FIELDS = ("op_id", "attempt", "outcome", "value", "usage")
EVENT_FIELDS = ("seq", "parent", "kind", "payload_version", "durability")
OUTCOMES = ("succeeded", "held", "held_then_review", "failed", "unresolved")

failures: list[str] = []


def check(cond: bool, msg: str) -> None:
    if not cond:
        failures.append(msg)


def load(name: str) -> dict:
    path = os.path.join(HERE, name + ".json")
    with open(path, encoding="utf-8") as fh:
        return json.load(fh)


def check_common(name: str, fx: dict) -> None:
    check(fx.get("fixture") == name, f"{name}: fixture field {fx.get('fixture')!r} != directory name")
    check(fx.get("schema") == "rebis.fixture/1", f"{name}: schema != rebis.fixture/1")
    check(fx.get("version") == 1, f"{name}: version != 1")
    check(isinstance(fx.get("program"), str) and fx["program"], f"{name}: program must be a non-empty name")

    hdr = fx.get("run_header") or {}
    for field in RUN_HEADER_FIELDS:
        check(field in hdr, f"{name}: run_header missing {field}")
    bp = hdr.get("budget_profile") or {}
    for field in ("max_calls", "max_cells", "max_retries", "deadline_ms"):
        check(field in bp, f"{name}: budget_profile missing {field}")

    reqs = fx.get("requests") or []
    recs = fx.get("receipts") or []
    decs = fx.get("decisions") or []
    events = fx.get("events") or []

    # A retry is another attempt under the same logical operation (plan 05:
    # "another attempt under the same logical operation"), so the unique pair
    # is (op_id, attempt), not op_id alone.
    op_ids = [r.get("op_id") for r in reqs]
    pairs = [(r.get("op_id"), r.get("attempt")) for r in reqs]
    check(len(pairs) == len(set(pairs)), f"{name}: duplicate (op_id, attempt) in requests")

    for r in reqs:
        for field in REQUEST_FIELDS:
            check(field in r, f"{name}: request {r.get('op_id')} missing {field}")
        check(isinstance(r.get("attempt"), int) and r["attempt"] >= 1,
              f"{name}: request {r.get('op_id')} attempt must be >= 1")

    for rec in recs:
        for field in RECEIPT_FIELDS:
            check(field in rec, f"{name}: receipt {rec.get('op_id')} missing {field}")
        check(rec.get("op_id") in op_ids,
              f"{name}: receipt {rec.get('op_id')!r} has no matching request")
        check(rec.get("outcome") in OUTCOMES,
              f"{name}: receipt {rec.get('op_id')} outcome {rec.get('outcome')!r} not in {OUTCOMES}")

    for d in decs:
        check(d.get("op_id") in op_ids, f"{name}: decision {d.get('op_id')!r} has no matching request")
        check(d.get("status") in ("allowed", "held", "refused"),
              f"{name}: decision {d.get('op_id')} status {d.get('status')!r} invalid")

    seqs = [e.get("seq") for e in events]
    check(seqs == sorted(seqs), f"{name}: event seq not monotonic")
    check(len(seqs) == len(set(seqs)), f"{name}: duplicate event seq")
    if seqs:
        check(seqs[0] == 1, f"{name}: first event seq is {seqs[0]}, expected 1")
    for e in events:
        for field in EVENT_FIELDS:
            check(field in e, f"{name}: event {e.get('seq')} missing {field}")
        if e.get("parent") is not None:
            check(e["parent"] in seqs, f"{name}: event {e.get('seq')} parent {e['parent']} does not exist")
        check(e.get("durability") in ("durable", "volatile"),
              f"{name}: event {e.get('seq')} durability {e.get('durability')!r} invalid")

    exp = fx.get("expect") or {}
    check(exp.get("outcome") in OUTCOMES, f"{name}: expect.outcome {exp.get('outcome')!r} invalid")
    check(fx.get("world", {}).get("offline") is True, f"{name}: world.offline must be true")


def check_missing_log(fx: dict) -> None:
    name = "missing-log"
    exp = fx["expect"]
    reqs = fx["requests"]
    recs = fx["receipts"]
    missing = [r for r in reqs if r["op_id"] == exp["missing_log_request_id"]]
    check(len(missing) == 1, f"{name}: expected exactly 1 missing-log request, found {len(missing)}")
    check(not any(r["op_id"] == exp["missing_log_request_id"] for r in recs),
          f"{name}: the missing-log request must have NO receipt (the log is absent)")
    check(exp.get("asks_for_missing_log") == 1, f"{name}: must ask once, declared {exp.get('asks_for_missing_log')}")
    check(exp.get("max_asks") == 1, f"{name}: must not ask more than once")
    # The plan's full arc: ask once, hold, ONE bounded retry to the author, and
    # a second verification failure ends in review with both attempts attached.
    if exp.get("outcome") == "held":
        check(exp.get("retries") == 0, f"{name}: a held run must not retry the author")
    elif exp.get("outcome") == "held_then_review":
        held = [e for e in fx["events"] if e["kind"] == "request.held"]
        check(len(held) == 1, f"{name}: expected exactly one request.held event, found {len(held)}")
        check(held and held[0]["seq"] == exp["held_after_seq"],
              f"{name}: held event seq {held[0]['seq'] if held else None} != declared {exp['held_after_seq']}")
        check(any(e["kind"] == "run.held" for e in fx["events"]),
              f"{name}: the held state must be observable as a run.held event")
        check(any(e["kind"] == "run.resumed" for e in fx["events"]),
              f"{name}: the bounded retry requires a run.resumed event")
        n_auth = len([r for r in reqs if r["op_id"] == exp["author_op_id"]])
        check(n_auth == 2, f"{name}: the author must be asked exactly twice, found {n_auth}")
        check(all(r.get("attempt") == i for i, r in
                  enumerate([r for r in reqs if r["op_id"] == exp["author_op_id"]], 1)),
              f"{name}: the author's two requests must be attempts 1 then 2")
        check(len([r for r in recs if r["op_id"] == exp["author_op_id"]]) == 2,
              f"{name}: both author attempts must have receipts")
        check(exp.get("max_author_retries") == 1, f"{name}: the bounded retry is exactly one")
        review = [e for e in fx["events"] if e["kind"] == "review.opened"]
        check(len(review) == 1, f"{name}: a second failure must end in review, found {len(review)}")
        attached = review[0]["payload"].get("attempts_attached", []) if review else []
        check(sorted(f"{a['op_id']}@{a['attempt']}" for a in attached)
              == sorted(exp.get("review_with_attempts_attached", [])),
              f"{name}: review must attach both author attempts")
        check(exp.get("publish") is False, f"{name}: the run must not publish")
        check(not any(e["kind"] == "run.published" for e in fx["events"]),
              f"{name}: no run.published event may exist")
        check(exp.get("verification_failures") == 2,
              f"{name}: a second failure ends in review, so verification must fail twice")
        check(exp.get("held_state_observable_via"), f"{name}: held state must document how it is observed")
    # the investigator's account genuinely lacks the log. A receipt whose
    # value is null (the retry-log receipt) IS the missing log: there is
    # nothing to assert about a value that is deliberately absent.
    for rec in recs:
        if rec["value"] is None:
            continue
        check(rec["value"].get("log_attached") is False,
              f"{name}: receipt {rec['op_id']} claims the log is attached; fixture must show it missing")


def check_unmatched(fx: dict) -> None:
    name = "unmatched-request"
    exp = fx["expect"]
    op = exp["unmatched_op_id"]
    check(exp.get("outcome") == "failed", f"{name}: an unmatched request must fail the fixture")
    check(exp.get("must_not_invent_receipt") is True, f"{name}: must declare must_not_invent_receipt")
    check(not any(r["op_id"] == op for r in fx["receipts"]),
          f"{name}: {op} must have no receipt")
    check(op not in fx["world"].get("handlers", []),
          f"{name}: {op} must have no handler")
    check(any(r["op_id"] == op for r in fx["requests"]),
          f"{name}: {op} must be present as a request")
    check(any(d["op_id"] == op for d in fx["decisions"]),
          f"{name}: {op} must have been authorized before dispatch, so the failure is unmatched-handler not denied-policy")
    kinds = [e["kind"] for e in fx["events"]]
    check("request.dispatched" in kinds, f"{name}: the unmatched request must actually be dispatched")
    check("receipt.committed" not in [k for k, e in zip(kinds, fx["events"])
                                     if e["payload"].get("op_id") == op],
          f"{name}: no receipt may be committed for the unmatched request")


def check_unresolved(fx: dict) -> None:
    name = "unresolved-branch"
    exp = fx["expect"]
    br = fx["unresolved"]
    check(exp.get("outcome") == "unresolved", f"{name}: expected unresolved outcome")
    check(exp.get("invented") is False, f"{name}: invented must be false")
    check(len(br) == exp.get("branches_preserved"), f"{name}: branches_preserved mismatch")
    for b in br:
        check(b.get("resolved") is False, f"{name}: branch {b.get('branch')} must stay unresolved")
        check(b.get("invented") is False, f"{name}: branch {b.get('branch')} must not be invented")
        check(bool(b.get("would_request")), f"{name}: branch {b.get('branch')} must name what it WOULD request")
        # never invented: nothing the unresolved branch would ask for may exist as a request
        existing = {r["op_id"] for r in fx["requests"]}
        for w in b["would_request"]:
            check(w["op_id"] not in existing,
                  f"{name}: {w['op_id']} exists as a request; the unresolved branch was resolved/invented")
        check(not any(r["op_id"] == w["op_id"] for r in fx["receipts"] for w in b["would_request"]),
              f"{name}: a would_request op has a receipt; branch was invented")
    kinds = [e["kind"] for e in fx["events"]]
    check(exp["marker"] in kinds, f"{name}: missing {exp['marker']} marker event")


def check_desktop(fx: dict) -> None:
    name = "desktop-access"
    exp = fx["expect"]
    world = fx["world"]
    check(world.get("required_capabilities") == ["desktop"], f"{name}: must require the desktop capability")
    check("desktop" not in world.get("capabilities", []),
          f"{name}: desktop must NOT be available, or there is no diagnostic to prove")
    check(not fx["receipts"], f"{name}: zero external actions means zero receipts")
    check(exp.get("external_actions") == 0, f"{name}: external_actions must be 0")
    check(exp.get("explicit_diagnostic") is True, f"{name}: must demand an explicit diagnostic")
    check(exp.get("failure_kind") == "capability-denied", f"{name}: failure_kind must be capability-denied")
    check(exp.get("capability") == "desktop", f"{name}: capability must be desktop")
    diag = [e for e in fx["events"] if e["kind"] == "capability.diagnostic"]
    check(len(diag) == 1, f"{name}: expected exactly one capability.diagnostic event, found {len(diag)}")
    if diag:
        check(diag[0]["payload"].get("capability") == "desktop",
              f"{name}: diagnostic must name the desktop capability")
    refused = [d for d in fx["decisions"] if d["status"] == "refused"]
    check(len(refused) == 1, f"{name}: expected exactly one refused decision, found {len(refused)}")
    prog = os.path.join(HERE, "..", fx["program"])
    check(os.path.exists(prog), f"{name}: program {fx['program']} missing")
    # the typed desktop morphism lives in the library's rr-desktop-module
    # (release-review/roles), which examples/desktop-access.rebis imports
    roles = os.path.join(HERE, "..", "portable", "release-review", "roles.rebis")
    if os.path.exists(roles):
        text = open(roles, encoding="utf-8").read()
        check("rr-desktop-module" in text and "rr-capability" in text
              and "desktop-capture" in text,
              f"{name}: rr-desktop-module must declare the typed desktop need")
    check(fx["program"] == "examples/desktop-access.rebis",
          f"{name}: program must be referenced by name")


CHECKS = {
    "missing-log": check_missing_log,
    "unmatched-request": check_unmatched,
    "unresolved-branch": check_unresolved,
    "desktop-capability": check_desktop,
}


def main() -> int:
    names = sorted(CHECKS)
    for name in names:
        fx = load(name)
        check_common(name, fx)
        CHECKS[name](fx)

    for name in names:
        fx = load(name)
        print(f"{name:18s} outcome={fx['expect']['outcome']:10s} "
              f"requests={len(fx['requests'])} receipts={len(fx['receipts'])} "
              f"decisions={len(fx['decisions'])} events={len(fx['events'])}")

    if failures:
        print(f"\nFAIL: {len(failures)} assertion(s) violated")
        for f in failures:
            print(f"  - {f}")
        return 1
    print(f"\nOK: {len(names)} fixtures validated offline against rebis.fixture/1")
    return 0


if __name__ == "__main__":
    sys.exit(main())
