#!/bin/sh
# rebis-drift-check.sh — vendor drift check for the vendored Rebis crate.
#
# Verifies that the four vendored copies under vendor/rebis-lang/ still match
# the reference recorded against Rebis pin c4cb421b996ef67d12fb628e82b6e966ebb88e5c
# and that the pinned upstream blobs are unchanged in the Rebis repository.
# Exits nonzero on any drift. Re-runnable; keeps no state.
#
# The pin is the current single commit of the republished rebis history
# ("publish rebis", 2026-12-18). The former pin 867b54ac277dc3169482c2ed4a6d88d54653e3a5
# no longer exists in that repository, so it is not a valid reference; this
# table was re-measured against c4cb421 on 18 Dec 2026 and its pin digests are
# that commit's blob digests (CHANGELOG.md changed in the republish; src/main.rs
# and src/run.rs are byte-identical to the old pin).
# Divergence line counts were produced by the binding command shape
# (upstream blob extracted to a temp file, then):
#     git diff --no-index --numstat <upstream-blob> <vendor-file>
#   CHANGELOG.md  1 added / 26 removed
#   src/main.rs   215 added / 1 removed
# The direction facts are the gate (docs/MULTIVERSE.md, increment-01):
#   src/run.rs     byte-identical to the pinned upstream blob
#   docs/HOSTS.md  absent upstream (vendor-only file)
#   the other two  intentionally diverged (portable variant)
# Never copy upstream over the vendor: the vendor keeps its own reference
# layout (include_str! from the repo tree, not src/reference_docs).
#
# Git safety (binding): both repositories hold tracked-and-modified files with
# uncommitted changes (the four vendored copies and src/std/canon.rebis in
# kaos). This script therefore issues only object-scoped, read-only git
# commands (rev-parse HEAD, cat-file -e, show) — never a worktree-wide
# restore/checkout/stash/clean/reset, which would silently destroy them.
#
# Env overrides: KAOS_ROOT, REBIS_ROOT.

set -u

KAOS_ROOT=${KAOS_ROOT:-$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)}
REBIS_ROOT=${REBIS_ROOT:-"$(dirname -- "$KAOS_ROOT")/rebis"}
PIN=c4cb421b996ef67d12fb628e82b6e966ebb88e5c
VENDOR=vendor/rebis-lang

fail=0

say() { printf '%s\n' "$*"; }
bail() { printf 'drift-check: %s\n' "$*" >&2; fail=1; }

sha_of() { sha256sum "$1" 2>/dev/null | cut -d' ' -f1; }

# upstream <rev>:<path> -> sha256 on stdout, empty when the object is absent
blob_sha() {
	git -C "$REBIS_ROOT" cat-file -e "$1:$2" 2>/dev/null || return 1
	git -C "$REBIS_ROOT" show "$1:$2" | sha256sum | cut -d' ' -f1
}

[ -d "$KAOS_ROOT/$VENDOR" ] || { bail "vendor tree not found: $KAOS_ROOT/$VENDOR"; }
[ -d "$REBIS_ROOT/.git" ] || { bail "rebis repository not found: $REBIS_ROOT"; }

if [ "$fail" -eq 0 ]; then
	git -C "$REBIS_ROOT" cat-file -e "$PIN^{commit}" 2>/dev/null \
		|| bail "pin commit $PIN not present in $REBIS_ROOT"
fi

kaos_head=$(git -C "$KAOS_ROOT" rev-parse HEAD 2>/dev/null || echo unavailable)
rebis_head=$(git -C "$REBIS_ROOT" rev-parse HEAD 2>/dev/null || echo unavailable)

say "== revision =="
say "kaos  HEAD $kaos_head"
say "rebis HEAD $rebis_head"
say "pin        $PIN"
if [ "$rebis_head" != "$PIN" ]; then
	# Not drift by itself: the per-file HEAD-blob check below catches actual
	# upstream movement of the four blobs.
	say "note: rebis HEAD moved past the pin (per-blob check decides drift)"
fi
say ""
say "== digest table (sha256) =="
say "file             vendor                                                             pin                                                                direction"
say "---------------- ------------------------------------------------------------------ ------------------------------------------------------------------ ---------"

# Reference table: file|expected vendor sha256|expected pin sha256|direction
while IFS='|' read -r f vref pref dir; do
	case "$f" in ''|'#'*) continue ;; esac
	vpath="$KAOS_ROOT/$VENDOR/$f"
	vsha=$(sha_of "$vpath")
	[ -n "$vsha" ] || { bail "vendored file missing: $vpath"; continue; }

	if [ "$vsha" != "$vref" ]; then
		bail "$VENDOR/$f drifted from the reference digest (expected $vref, found $vsha)"
		vnote="DRIFTED"
	else
		vnote="ok"
	fi

	psha=$(blob_sha "$PIN" "$f" || true)
	if [ "$dir" = "absent upstream (vendor-only)" ]; then
		if [ -n "$psha" ]; then
			bail "$f is now present upstream at the pin — direction fact changed (was vendor-only)"
		fi
		pout="-"
	else
		if [ -z "$psha" ]; then
			bail "pin blob $PIN:$f missing from $REBIS_ROOT"
			pout="-"
		elif [ "$psha" != "$pref" ]; then
			bail "pinned upstream blob $f changed (expected $pref, found $psha)"
			pout="$psha"
		else
			pout="$psha"
		fi
	fi

	# Upstream movement past the pin: only drift if one of the four blobs
	# actually changed at HEAD.
	hsha=$(blob_sha HEAD "$f" || true)
	if [ "$rebis_head" != "$PIN" ] && [ -n "$hsha" ] && [ -n "$psha" ] && [ "$hsha" != "$psha" ]; then
		bail "upstream HEAD changed $f since the pin — vendor re-review required (run git diff --no-index on the blobs)"
	fi

	printf '%-16s %-66s %-66s %s (%s)\n' "$f" "${vsha}-" "${pout}-" "$dir" "$vnote"
done <<'REF'
CHANGELOG.md|95bee15debb401f4d943773072b8c1f2a675735b339f515c576ab2906ee7c645|48c304977c752ab0516b88ca257975c6a2ec40ca1d174895a8f68041b387ccd6|diverged (1 added/26 removed by git diff --no-index --numstat vs pin)
docs/HOSTS.md|c25bdd87f6fb5e485b9ba723203897265b766f7671e9864f887ea449afd54113|-|absent upstream (vendor-only)
src/main.rs|f7019197492a1e91e2b63a629f43460c507d6617ba5ce1389bb696b8262f5b33|4ef254c451beaad7ab40e047967eb8779357ac23f9c4ef4c5e8e2b67609c7dd1|diverged (215 added/1 removed by git diff --no-index --numstat vs pin)
src/run.rs|acfccd66d8fbb5bca9d0a1ca94ffa67eabb644d080bd59fc9bb3d3ea22999458|acfccd66d8fbb5bca9d0a1ca94ffa67eabb644d080bd59fc9bb3d3ea22999458|identical
REF

say ""
if [ "$fail" -eq 0 ]; then
	say "DRIFT CHECK: OK — vendored copies match the committed reference; pin verified."
else
	say "DRIFT CHECK: FAILED — see messages above." >&2
fi
exit "$fail"
