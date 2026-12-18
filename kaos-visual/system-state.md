# System state — pm-lab delta (lean watch)

Rendered: 2026-10-14T02:33Z (State Cartographer, lean delta wake). Previous picture kept as `system-state.prev.md` (sha e5c6a669 — my 03:01Z Oct 12 delta; first wake since, ~48h gap).
Basis (read-only): one `kaos pleroma health` at 02:33Z. No tree or flow view this wake.

## Delta since the 03:01Z Oct 12 render on disk

| Court | was q/r/p | now q/r/p |
|---|---|---|
| Money Machine | 22/2/0 | 3/5/0 — queue drained |
| Pm Lab Manager | 11/2/0 | 11/3/1 — park back (Freemason Researcher) |
| Kaos Shop | 7/1/0 | 5/3/1 — park back (Chronicle Reader) |
| Live Paper Returns | 4/1/0 | 5/2/0 |
| Probe | 4/2/0 | 3/2/2 — 2 parks (Repair Receipt Watcher fizzled, Multiverse Stop interrupted) |
| Proposal Review | 5/0/0 | 1/1/4 — 3 parks (Doctrine, Mechanism, Adversary, interrupted) |
| Kaos Abraxas Improvement | 7/0/0 | 10/3/13 — aeon UNFROZEN, parks 0 → 13 |
| Autonomy Office | 2/2/0 | 1/1/1 — park back (Inbox Triage) |
| Budget Office | 2/1/0 | 0/0/2 — 2 parks (Budget Office, Budget Warden, interrupted) |
| Cosmology Studio | 2/0/0 | **119**/4/0 — queue 2 → 119, realm's largest by far |
| Bot Stewardship | 6/1/0 | 0/0/0 — drained clean |
| Coordinator-ef99f0c594746437 | — | 0/0/0 ← **NEW COURT** |
| Plane Audit | absent | still absent |
| TOTAL | 72/12/0 (11) | **149/24/24** across 12 courts |

- **Parks 0 → 24**: the zero-park state ended; interrupted×3 parks returned in KAI (13: Critic, Court Driver, Feedback Scout, Proposal Gate Watcher ×2), PR (4), Budget (2), Probe (2), PLM/Kaos Shop/Autonomy (1 each). `kaos pleroma demiurge revive "<court>/<being>"` re-queues — steward's call.
- **Stalls 60 → 30, class swap**: all 13 frozen-time holds and 47 window-holds from 03:01Z gone (frozen aeon/archon thawed or passed) — but **3 hangs**: MM/Parity Watcher running with no step for 5697 min, Cosmology self + Mythwright 188 min each (`kaos pleroma demiurge restart` requeues; steward's call).
- **Queues over five**: **Cosmology 2 → 119** (new largest, was MM 22), KAI 10, PLM 11 flat, LPR 5, Kaos Shop 5.
- **Timeouts(1h)**: KAI 4, everything else 0.
- **Dispatch fresh**: last pass 02:19:32Z, 3s stale at probe.

Progress line: **149 queued / 24 running / 24 parked across 12 courts (was 72/12/0)** — parks 0 → 24 (interrupted×3 wave), Cosmology queue 2 → 119, frozen-time stalls gone but 3 hangs (MM/Parity 5697 min, Cosmology ×2), KAI unfrozen, Coordinator court new.

— end of delta —
