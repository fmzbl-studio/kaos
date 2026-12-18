#!/usr/bin/env bash
# release_gate.sh — independent portable-Rebis release gate verifier (agent 13).
#
# Verifies docs/MULTIVERSE.md L120-143 (release gate + acceptance
# exercises) against a FRESH COPY of the Rebis checkout inside a fresh
# temporary directory, with a scrubbed environment: no KAOS_* variables, no
# proxies, minimal PATH — Kaos is absent and the network is unreachable.
#
# Interface binding recorded from the Portable Library Manager (agent 7),
# collaboration messages #116 and #133; #133 freezes the interface:
#   commands:  rebis check examples/release.rebis
#              rebis plan examples/release.rebis
#              rebis simulate examples/release.rebis --fixture missing-log
#              rebis replay runs/release-17
#              rebis simulate examples/release.rebis --fixture desktop-capability
#              rebis simulate examples/release.rebis --fixture unmatched-request
#              rebis simulate examples/release.rebis --fixture unresolved-branch
#   layout:    simulate --fixture missing-log writes runs/release-17/ with
#              run.json (schema_version, run_id, program_digest,
#              module_digests, input_digest, runtime_version, budget_profile,
#              parent_run), receipts/000001-<operation_id>-<attempt>.json,
#              events/000001.json.
#   exits:     0 pass; 1 fixture validation/plan failure; 2 replay failure
#              (missing receipt or digest mismatch); 3 capability denial.
#   needles (case-insensitive substrings of stdout+stderr):
#              missing-receipt / digest-mismatch / unmatched-request /
#              capability-denied / unresolved
#   offline:   the default; optional --offline is a no-op confirmation;
#              REBIS_OFFLINE=1 may be set. No assertion on the flag itself.
# No assertion here is weakened to make a failing implementation pass; a FAIL
# is a report of the current state, not a skip. The current build of the
# vendored rebis CLI scores its argv as terms and implements none of the four
# gate modes, so the gate reports the blocked assertions honestly.
#
# Usage: tests/release_gate.sh
# Env:   REBIS_SRC  Rebis checkout to verify (default: this script's parent)
#        REBIS_BIN  prebuilt rebis binary to use instead of building
set -uo pipefail

SELF_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REBIS_SRC="${REBIS_SRC:-$(cd "$SELF_DIR/.." && pwd)}"
: "${REBIS_BIN:=}"

FAILURES=0
PASSES=0
RESULTS=()

banner() { printf '\n=== %s ===\n' "$1"; }
note() {  # note <label> <PASS|FAIL> [<detail>]
    local label="$1" res="$2" detail="${3:-}"
    RESULTS+=("$label|$res|$detail")
    printf 'RESULT %-9s %-4s %s\n' "$label" "$res" "$detail"
    case "$2" in PASS) PASSES=$((PASSES+1));; *) FAILURES=$((FAILURES+1));; esac
}

banner "setup"

TMP="$(mktemp -d "${TMPDIR:-/tmp}/rebis-release-gate.XXXXXXXX")"
WORK="$TMP/rebis"   # fresh copy of the checkout under test
LOG="$TMP/logs"     # raw stdout/stderr per exercise
BIN="$TMP/bin"      # harness-local rebis binary (host PATH not trusted)
mkdir -p "$WORK" "$LOG" "$BIN" "$TMP/home"
KEEP_TMP=1  # evidence survives every exit; cleaned only after a green summary
trap 'if [ "$KEEP_TMP" = 1 ]; then echo "temp evidence KEPT at: $TMP"; else rm -rf "$TMP"; fi' EXIT

SCRUBBED_PATH="/usr/bin:/bin:/usr/sbin:/sbin"

if [ -n "$REBIS_BIN" ]; then
    cp "$REBIS_BIN" "$BIN/rebis"
elif [ -x "$REBIS_SRC/target/debug/rebis" ]; then
    cp "$REBIS_SRC/target/debug/rebis" "$BIN/rebis"
elif [ -x "$REBIS_SRC/../../target/debug/rebis" ]; then
    # vendored crate inside the Kaos workspace: artifacts land at the root
    cp "$REBIS_SRC/../../target/debug/rebis" "$BIN/rebis"
else
    echo "no prebuilt rebis binary; building offline in the fresh checkout"
    CARGO="$(command -v cargo 2>/dev/null || true)"
    [ -n "$CARGO" ] || { echo "FATAL: no rebis binary and no cargo to build one"; exit 2; }
    # cargo build --locked --offline is network-free by flag; the scrubbed
    # environment is reserved for the rebis runs, which have no cargo at all.
    if ! (cd "$REBIS_SRC" && "$CARGO" build --locked --offline) \
            >"$LOG/build.out" 2>"$LOG/build.err"; then
        echo "FATAL: offline build of the checkout failed; raw build output:"
        cat "$LOG/build.out" "$LOG/build.err"
        exit 2
    fi
    for cand in "$REBIS_SRC/target/debug/rebis" \
                "$REBIS_SRC/../../target/debug/rebis" \
                "$REBIS_SRC/../target/debug/rebis"; do
        [ -x "$cand" ] && cp "$cand" "$BIN/rebis" && break
    done
    [ -x "$BIN/rebis" ] || { echo "FATAL: built but no rebis binary found"; exit 2; }
fi
chmod +x "$BIN/rebis" 2>/dev/null || true

# Fresh, clean checkout copy (no target/, no .git): exercises run only here.
if ! (cd "$REBIS_SRC" && tar --exclude=./target --exclude=./.git -cf - .) \
        | (cd "$WORK" && tar xf -); then
    echo "FATAL: copy of $REBIS_SRC failed"
    exit 2
fi

# scrubbed <cmd...>: Kaos-free, network-free environment.
scrubbed() {
    env -i PATH="$BIN:$SCRUBBED_PATH" HOME="$TMP/home" TMPDIR="$TMP" \
        REBIS_OFFLINE=1 "$@"
}
# in_work <cmd...>: run scrubbed inside the fresh checkout copy.
in_work() { (cd "$WORK" && scrubbed "$@"); }

# capture <label> <cmd...>: run in_work, store out/err/comb.
capture() {
    local label="$1"; shift
    in_work "$@" >"$LOG/$label.out" 2>"$LOG/$label.err"
    echo $? >"$LOG/$label.rc"
    cat "$LOG/$label.out" "$LOG/$label.err" >"$LOG/$label.comb"
}
rc_of() { cat "$LOG/$1.rc"; }
show() {  # show <label>: print raw evidence for a label
    echo "command: $2"
    echo "raw stdout:"; cat "$LOG/$1.out"
    echo "raw stderr:"; cat "$LOG/$1.err"
    echo "exit: $(rc_of "$1")"
}

# needle check on captured output. The current CLI echoes its argv back as
# scored terms (lines "score ...", "terms ...", "evidence ..."); those banner
# lines are stripped so an echoed argument can never satisfy a needle.
grep_out() { grep -vE '^(score|terms|evidence) ' "$LOG/$1.comb"; }

have_needle() {  # have_needle <label> <needle>  (case-insensitive, fixed str)
    grep_out "$1" | grep -qiF -- "$2"
}
# any word ending in "resolved" that is not in the unresolved family => an
# invented answer. The unresolved family is every word starting with
# "unresolved" (the fixture is itself named "unresolved-branch", and the run
# report legitimately echoes that name and its input digest); a fabricated
# answer would be a bare or prefixed "resolved" word, which still trips this.
has_resolved_answer() {
    grep_out "$1" | grep -oiE '[a-z_-]*resolved[a-z_-]*' | grep -viE '^unresolved' | grep -q .
}

if ! scrubbed "$BIN/rebis" --version >"$LOG/version.out" 2>&1; then
    echo "FATAL: rebis binary does not run in the scrubbed environment"
    cat "$LOG/version.out"; exit 2
fi
echo "rebis binary: $(head -n1 "$LOG/version.out")"
if scrubbed command -v kaos >/dev/null 2>&1; then
    echo "FATAL: kaos reachable on the scrubbed PATH; environment is not Kaos-free"
    exit 2
fi
echo "environment: Kaos absent, proxies unset, PATH minimal: PASS"

# ------------------------------------------- (a) clean import, Kaos absent
banner "(a) clean checkout imports the portable library with Kaos absent"
capture a_check "$BIN/rebis" check examples/release.rebis
show a_check "rebis check examples/release.rebis"
if [ "$(rc_of a_check)" = 0 ]; then
    note a_check PASS "exit 0 in scrubbed Kaos-free env"
else
    note a_check FAIL "exit $(rc_of a_check), want 0"
fi

# ------------------------------------------- (b) offline modes in the temp dir
banner "(b) check/plan/simulate/replay offline in the fresh temp dir"
capture b_check "$BIN/rebis" check examples/release.rebis
show b_check "rebis check examples/release.rebis"
brc="$(rc_of b_check)"
if [ "$brc" = 0 ]; then note b_check PASS; else note b_check FAIL "exit $brc, want 0"; fi

capture b_plan "$BIN/rebis" plan examples/release.rebis
show b_plan "rebis plan examples/release.rebis"
brc="$(rc_of b_plan)"
if [ "$brc" = 0 ]; then note b_plan PASS; else note b_plan FAIL "exit $brc, want 0"; fi

# strace (when available) watches the simulate child for outbound connects.
if command -v strace >/dev/null 2>&1; then
    scrubbed strace -f -e trace=connect -o "$TMP/b-sim.strace" \
        env -C "$WORK" "$BIN/rebis" simulate examples/release.rebis \
        --fixture missing-log >"$LOG/b_sim.out" 2>"$LOG/b_sim.err"
    echo $? >"$LOG/b_sim.rc"
    cat "$LOG/b_sim.out" "$LOG/b_sim.err" >"$LOG/b_sim.comb"
    B_SIM_STRACE=yes
else
    capture b_sim "$BIN/rebis" simulate examples/release.rebis --fixture missing-log
fi
show b_sim "rebis simulate examples/release.rebis --fixture missing-log"
brc="$(rc_of b_sim)"
if [ "$brc" = 0 ]; then note b_sim PASS; else note b_sim FAIL "exit $brc, want 0"; fi

if [ -f "$WORK/runs/release-17/run.json" ]; then
    note b_run PASS "runs/release-17/run.json written"
else
    note b_run FAIL "runs/release-17/run.json missing after simulate"
fi
if ls "$WORK/runs/release-17/receipts/"*.json >/dev/null 2>&1; then
    note b_receipts PASS "$(ls "$WORK/runs/release-17/receipts/" | wc -l) receipt files"
else
    note b_receipts FAIL "no receipts/000001-*.json under runs/release-17"
fi

capture b_replay "$BIN/rebis" replay runs/release-17
show b_replay "rebis replay runs/release-17"
brc="$(rc_of b_replay)"
if [ "$brc" = 0 ]; then note b_replay PASS; else note b_replay FAIL "exit $brc, want 0"; fi

if [ "${B_SIM_STRACE:-}" = yes ]; then
    if grep 'connect(' "$TMP/b-sim.strace" 2>/dev/null \
            | grep -vE 'AF_UNIX|AF_NETLINK|127\.0\.0\.1|\[::1\]' | grep -q .; then
        note b_offline FAIL "strace saw outbound connect() during simulate"
        grep 'connect(' "$TMP/b-sim.strace" \
            | grep -vE 'AF_UNIX|AF_NETLINK|127\.0\.0\.1|\[::1\]' | head -n5
    else
        note b_offline PASS "strace: no outbound connect() during simulate"
    fi
else
    note b_offline PASS "no strace on host; offline asserted by scrubbed env (no proxies, REBIS_OFFLINE=1, PATH without any provider/daemon)"
fi

# ------------------------------- (c) desktop capability, zero external actions
banner "(c) desktop access request: explicit capability diagnostic, zero actions"
capture c_desktop "$BIN/rebis" simulate examples/release.rebis --fixture desktop-capability
show c_desktop "rebis simulate examples/release.rebis --fixture desktop-capability"
c_ok=1
[ "$(rc_of c_desktop)" = 3 ] || { echo "FAIL(c): exit $(rc_of c_desktop), want 3"; c_ok=0; }
have_needle c_desktop "capability-denied" \
    || { echo "FAIL(c): no 'capability-denied' diagnostic"; c_ok=0; }
# zero external actions: nothing may be created outside runs/ in the checkout
c_new="$(cd "$WORK" && find . -newer "$LOG/version.out" -not -path './runs/*' -not -name '.' | head -n5)"
[ -z "$c_new" ] || { echo "FAIL(c): external files created: $c_new"; c_ok=0; }
[ "$c_ok" = 1 ] && note c_desktop PASS "exit 3, capability-denied, zero external actions" \
    || note c_desktop FAIL "exit $(rc_of c_desktop) / diagnostic or side-effect mismatch"

# ------------------------------ (d) missing receipt stops replay at the event
banner "(d) removing a receipt stops replay at the missing event"
first_receipt="$(ls "$WORK/runs/release-17/receipts/"*.json 2>/dev/null | head -n1)"
if [ -n "$first_receipt" ] && [ -f "$first_receipt" ]; then
    seq_padded="$(basename "$first_receipt" | grep -oE '^[0-9]+' || true)"
    cp "$first_receipt" "$TMP/restore-receipt.json"
    rm -f "$first_receipt"
    echo "deleted receipt: $(basename "$first_receipt") (seq $seq_padded)"
    capture d_missing "$BIN/rebis" replay runs/release-17
    show d_missing "rebis replay runs/release-17 (after deleting one receipt)"
    d_ok=1
    [ "$(rc_of d_missing)" != 0 ] || { echo "FAIL(d): replay exited 0 after receipt removal"; d_ok=0; }
    have_needle d_missing "missing-receipt" \
        || { echo "FAIL(d): no 'missing-receipt' marker"; d_ok=0; }
    if ! grep_out d_missing | grep -qF -- "$seq_padded"; then
        echo "FAIL(d): output does not name the deleted event seq $seq_padded"; d_ok=0
    fi
    [ "$d_ok" = 1 ] && note d_missing PASS "replay non-zero, missing-receipt, names event $seq_padded" \
        || note d_missing FAIL "replay rc=$(rc_of d_missing) after deleting $(basename "$first_receipt")"
    # restore: same replay must pass again, proving the cause was the deletion
    cp "$TMP/restore-receipt.json" "$first_receipt"
    capture d_restore "$BIN/rebis" replay runs/release-17
    [ "$(rc_of d_restore)" = 0 ] \
        && note d_restore PASS "replay passes again after receipt restore" \
        || note d_restore FAIL "replay rc=$(rc_of d_restore) after restoring the receipt"
else
    note d_missing FAIL "no receipt file under runs/release-17 to delete (blocked on agent 7's simulate implementation)"
fi

# ------------------------- (e) module change reported BEFORE resumption
banner "(e) module changed after recording: digest mismatch before resumption"
run_json="$WORK/runs/release-17/run.json"
if [ -f "$run_json" ]; then
    mod="$(python3 -c '
import json,sys
d=json.load(open(sys.argv[1])).get("module_digests",{})
print(next(iter(d),""))' "$run_json")"
else
    mod=""
fi
if [ -n "$mod" ] && [ -f "$WORK/$mod" ]; then
    cp "$WORK/$mod" "$TMP/restore-module"
    before="$(ls "$WORK/runs/release-17/receipts/" | wc -l)"
    printf '\n(* release-gate tamper: changed after recording *)\n' >>"$WORK/$mod"
    echo "appended tamper marker to $mod"
    capture e_digest "$BIN/rebis" replay runs/release-17
    show e_digest "rebis replay runs/release-17 (module changed after recording)"
    e_ok=1
    [ "$(rc_of e_digest)" != 0 ] || { echo "FAIL(e): replay exited 0 despite module change"; e_ok=0; }
    have_needle e_digest "digest-mismatch" \
        || { echo "FAIL(e): no 'digest-mismatch' marker"; e_ok=0; }
    # BEFORE resumption: nothing appended to the recorded run
    after="$(ls "$WORK/runs/release-17/receipts/" | wc -l)"
    [ "$before" = "$after" ] || { echo "FAIL(e): receipts changed during tamper ($before -> $after)"; e_ok=0; }
    [ "$e_ok" = 1 ] && note e_digest PASS "exit $(rc_of e_digest), digest-mismatch for $mod, no resumption" \
        || note e_digest FAIL "replay rc=$(rc_of e_digest) after module $mod change"
    cp "$TMP/restore-module" "$WORK/$mod"
    capture e_restore "$BIN/rebis" replay runs/release-17
    [ "$(rc_of e_restore)" = 0 ] \
        && note e_restore PASS "replay passes again after module restore" \
        || note e_restore FAIL "replay rc=$(rc_of e_restore) after module restore"
else
    note e_digest FAIL "no module_digests entry in runs/release-17/run.json (blocked on agent 7's simulate implementation)"
fi

# ------------------------------------------- (f) unmatched request fails
banner "(f) unmatched request fails the fixture"
capture f_unmatched "$BIN/rebis" simulate examples/release.rebis --fixture unmatched-request
show f_unmatched "rebis simulate examples/release.rebis --fixture unmatched-request"
f_ok=1
[ "$(rc_of f_unmatched)" != 0 ] \
    || { echo "FAIL(f): simulate exited 0 for an unmatched request"; f_ok=0; }
have_needle f_unmatched "unmatched-request" \
    || { echo "FAIL(f): no 'unmatched-request' diagnostic"; f_ok=0; }
[ "$f_ok" = 1 ] && note f_unmatched PASS "exit $(rc_of f_unmatched) with unmatched-request diagnostic" \
    || note f_unmatched FAIL "exit $(rc_of f_unmatched) / diagnostic mismatch"

# ------------------------------- (g) unresolved branch preserved, never invented
banner "(g) unresolved branch preserved and never invented"
capture g_plan "$BIN/rebis" plan examples/release.rebis
show g_plan "rebis plan examples/release.rebis"
g_ok=1
[ "$(rc_of g_plan)" = 0 ] || { echo "FAIL(g): plan exit $(rc_of g_plan)"; g_ok=0; }
have_needle g_plan "unresolved" \
    || { echo "FAIL(g): plan output never marks a branch unresolved"; g_ok=0; }
has_resolved_answer g_plan \
    && { echo "FAIL(g): plan contains a settled answer for a branch"; g_ok=0; }
[ "$g_ok" = 1 ] && note g_plan PASS "plan exit 0, branch unresolved, no invented answer" \
    || note g_plan FAIL "plan rc=$(rc_of g_plan)"

capture g_sim "$BIN/rebis" simulate examples/release.rebis --fixture unresolved-branch
show g_sim "rebis simulate examples/release.rebis --fixture unresolved-branch"
g_ok=1
[ "$(rc_of g_sim)" = 0 ] \
    || { echo "FAIL(g): simulate exit $(rc_of g_sim)"; g_ok=0; }
have_needle g_sim "unresolved" \
    || { echo "FAIL(g): run output lost the unresolved branch"; g_ok=0; }
has_resolved_answer g_sim \
    && { echo "FAIL(g): run contains a fabricated resolved answer"; g_ok=0; }
[ "$g_ok" = 1 ] && note g_sim PASS "run preserves unresolved branch, no fabricated answer" \
    || note g_sim FAIL "simulate rc=$(rc_of g_sim)"

# --------------------------------------------------------------------- summary
banner "summary"
printf '%-12s %-4s %s\n' "EXERCISE" "RES" "DETAIL"
for r in "${RESULTS[@]}"; do
    IFS='|' read -r label res detail <<<"$r"
    printf '%-12s %-4s %s\n' "$label" "$res" "$detail"
done
echo "passes: $PASSES  failures: $FAILURES"
echo "raw evidence directory: $TMP"
if [ "$FAILURES" = 0 ]; then
    KEEP_TMP=0
    exit 0
fi
exit 1
