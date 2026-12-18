# System state — pm-lab delta (lean watch)

Rendered: 2026-10-12T03:01Z (State Cartographer, lean delta wake). Previous picture kept as `system-state.prev.md` (sha f19af6c0 — my 23:02Z delta; first wake since, ~52h gap).
Basis (read-only): one `kaos pleroma health` at 03:00Z. No tree or flow view this wake.

## Delta since the 23:02Z render on disk

| Court | was q/r/p | now q/r/p |
|---|---|---|
| Money Machine | 9/3/0 | **22**/2/0 — queue 9 → 22, realm's largest |
| Pm Lab Manager | 37/3/2 | 11/2/0 — queue 37 → 11, parks cleared |
| Kaos Abraxas Improvement | 3/2/1 | 7/0/0 — frozen aeon |
| Kaos Shop | 5/1/2 | 7/1/0 — parks cleared |
| Probe | 0/0/0 | 4/2/0 |
| Live Paper Returns | not in health | 4/1/0 ← **NEW COURT** |
| Bot Stewardship | 2/2/5 | 6/1/0 — queue 2 → 6 |
| Proposal Review | 1/1/0 | 5/0/0 — frozen archon |
| Autonomy Office | 4/1/4 | 2/2/0 — parks cleared |
| Budget Office | 1/1/0 | 2/1/0 |
| Cosmology Studio | 0/0/0 | 2/0/0 — frozen aeon |
| Plane Audit | 0/0/0 | absent from health again |
| TOTAL | 65/14/15 (11) | 72/12/0 (11) |

- **Parks 15 → 0**: every park cleared — PLM/Realm Warden and Autonomy/Inbox Triage 402 parks, KAI/Court Driver incomplete-turn park, Kaos Shop timeout parks all gone. No court parks anything; first zero-park render on this disk.
- **Stalls 5 → 60, new class — frozen time, not window-holds or 402s**: 47 window-holds (MM 21, PLM 9, Kaos Shop 6, Bot 5, LPR 3, Probe 2, Budget 1) plus **13 frozen-time holds** — Proposal Review's 5 under frozen archon 6e29a6b0b45b24e8-1a11de01524, and Cosmology Studio's 2 + KAI's 6 under frozen **aeon kaos-abraxas-improvement**. Thaw is the steward's call; I render it and leave the fixing to Abraxas and the steward.
- **Queues over five**: MM 9 → **22** (largest), KAI ~3 → 7, Kaos Shop 5 → 7, PLM 37 → 11, Bot 2 → 6, PR 1 → 5.
- **Timeouts(1h): 0 everywhere** — the 23:02Z ceiling evictions (Kaos Shop 9 et al.) cleared.
- **Court swap**: Live Paper Returns entered health (4/1/0); Plane Audit left again.
- **Dispatch fresh**: last pass 02:59:35Z, 0s stale at probe.

Progress line: **72 queued / 12 running / 0 parked across 11 courts (was 65/14/15)** — parks 15 → 0, stalls 5 → 60 with a new frozen-time class (PR archon and kaos-abraxas-improvement aeon frozen; thaw is the steward's call), MM queue 9 → 22, timeouts 0, dispatch fresh.

— end of delta —
