# God management hierarchy

The user's God remains agent 0 and the single point of contact. A God manager
can delegate a bounded objective to another God manager, which can create its
own managers and workers. All agents stay in the same workspace and context
archive; this does not create nested workspace processes or separate chats.

Use the existing manager request protocol:

```json
{"request":{"op":"agent.spawn","name":"Implementation God","role":"manager","task":"Coordinate implementation and verification of the assigned feature"}}
```

From that manager's authenticated channel, another `agent.spawn` creates a
direct report. `"role":"worker"` is the default. The optional `model` defaults
to the creating manager's model. The host assigns the parent; request fields
cannot choose or impersonate another parent. Ordinary workers retain task
tools and peer messaging, but cannot create agents.

Managers have orchestration authority and use the same JSON request/receipt
protocol as God. They can create agents, control descendants, connect peers
within their branch, message managers and connected peers, and navigate the
shared context. A manager cannot stop itself, its parent, or another branch.
Ask the parent to arrange collaboration across branches.

Ancestor managers and their descendants can message each other in either
direction without a peer link, including replies to a non-root grandparent.
Automatic child results still go to the immediate parent for synthesis.

Workspace programs, runs (including input and fork decisions), tabs and global
settings stay under agent 0. Subordinate managers send their parent the
proposed operation and supporting evidence with `agent.message`. This keeps
workspace-wide decisions coordinated through the user's God.

Completed turns, failures, and launch outcomes wake the immediate parent.
That manager reads its children's evidence, coordinates further work, and
reports upward. Agent 0's completed answer rises once more into Abraxas's
durable inbox, and `abraxas.message` can send an update, question, request or
blocker there before the turn ends. Abraxas shows each report on Home and in
Multiverse chat. **God reports** tracks waiting, queued, running, reviewed,
failed and dismissed reports, including the original God and scope. Reports
and handling state survive restarts. Each card accepts your direction, can be
queued for Abraxas, and shows its response and any proposed rites.

Abraxas handles reports automatically under your existing task instructions.
It can answer questions, send missing guidance and retry failed beings in the
reporting God's branch. Guidance charges and retries of failed/interrupted
beings can be accepted automatically; broader changes still use Apply or the
general Auto-accept setting. Both automatic handling and automatic
replies/recovery can be disabled independently in **God reports**. Explicit
Stop, pause, Hold and permission requests are not grants to resume work.
User messages take priority, and reports wait while another turn or proposal
is active. Failed/interrupted reviews wait for Retry rather than repeating.

The **Abraxas Inbox** contains only decisions, missing information, access and
approvals that require the person. Abraxas must first use existing instructions,
tools and coordination to solve recoverable problems itself. Ordinary chat
answers, errors, progress and completion reports stay in chat.

Items carry **Urgent**, **High**, **Normal** or **Low** priority. Home previews the
three highest-priority pending requests; **View all**, the rail and command
palette open the full Inbox. Combine its priority selector with search and
Needs you, Unread, All or Done. Change an item's priority in its detail view.
Each item explains why your input is required. Replies retain the original
context and wait in Abraxas's queue while it is busy; a later Stop holds the queue.

Abraxas posts an explicit input request with the visual app API:

```sh
kaos app call '{"op":"attention.post","kind":"question","title":"Choose a target","message":"Which target should receive the release?","priority":"high","input_required_reason":"The release target is your decision and has not been specified.","key":"target-choice"}'
```

Kinds are `question`, `help` and `review`; `message` is rejected. Priority defaults
to `normal`; `input_required_reason` is required. Use urgent for time-critical
human intervention, high for input blocking the outcome, normal for ordinary
decisions and low for optional input. Stable keys prevent duplicate requests and
preserve replies, the person's priority and Done state. `attention.list` returns
qualified items and replies. Previously copied chat noise is retained on disk
but hidden from the Inbox and Home. Actual pending host approvals create review
items. Accepting or dismissing their proposal completes them; **Mark done** only
files the item and does not approve execution.

The Multiverse **Chain** combines search with a status filter: Working, Queued,
Stalled, Stopped, Paused, Waiting for input, Idle, Done or Other. Stalled includes
failed, interrupted and explicitly blocked agents. Queued or held work is not
labelled Working. A God, universe or multiverse remains visible when an agent
inside it matches. Status follows saved runtime snapshots, not an inference
from how long a model is silent.

Abraxas progress reports model calls, tool starts and completed actions, including
the direct planning path and the current event in reopened or mirror views.
Recent activity is batched at the configured interval. Unchanged activity does
not produce repetitive chat messages; elapsed time continues in the status area.

A manager's turn can finish while descendants are working;
its answer describes the current state rather than proving that its entire
assignment is complete. Subordinate failures are handled by their parent;
the existing Auto recovery loop remains responsible for agent 0.

Auto dispatches subordinate managers through the same launch queue as workers.
With Auto off, their turns await the existing launch review. Workspace Hold
blocks new automatic work and control requests. Pausing a manager pauses its
branch and blocks descendant requests and launches; resuming preserves any
independent child pauses. Stopping a manager cancels descendant processes,
queues, pending launches and control channels. Later reports remain held
until an explicit resume or retry. Pause and Stop holds survive reopening.

The agent list and inspector show each role and parent. The flow graph lays
out management levels with actual parent edges; peer links are separate.
`network/graph.json` includes node `role` and `manager` fields and a
`management` edge list. Agent status entries include parent, depth and held
state. Saved workspaces without hierarchy fields migrate to the original
shape: agent 0 manages every existing worker. Invalid parents and cycles are
rejected when loading.

## Workspace history and recovery

Keep the whole workspace directory together when backing up or moving a
God. Stop its writer before copying. The workspace header selects committed
prefixes of the logs in `history/`. Sessions live in `sessions/`.

| File | Contents |
|---|---|
| `workspace.json` | Agents, queues, links and committed log lengths |
| `history/peers-*.jsonl` | Peer messages and their delivery updates |
| `history/controls-*.jsonl` | Control requests and receipts |
| `cosmos-snapshot.json` | Rebuildable projection used by the Multiverse map |

A mailbox stays inline through 128 messages and 64 KiB of message bodies.
Exceeding either threshold moves it to a journal on save. Use a compatible
Kaos build for every writer once a workspace uses a journal. Delivery and
cancellation append small updates. Removing agents or clearing the mailbox
can select another generation. An interrupted append beyond the committed
length is ignored. A missing or truncated committed log requires recovery
from a complete backup.

## The tab's front page

A God tab opens on **Home**, beside Flow and Workspace in the view selector.
Home answers the two questions a person opens the tab with:

- **What needs me.** The message box for God is the first thing on the page,
  with Auto and Hold beside it. Under it, a band names what is waiting —
  launches awaiting review, runs asking for an answer, failed or held agents,
  work on hold — with buttons into the sections that clear them.
- **Where do I go.** Cards for Team, Flow, Programs, Runs, Universe, other
  Gods, Context, Network and the Multiverse. Each card already says what is inside
  it — how many agents are working, the newest program, how many runs are live,
  how many laws are in force — and clicking one opens exactly that section.
  Below them, the last few messages, with a link to all activity.

A God nobody has asked anything yet also gets four suggested openings, which
fill the message box rather than sending anything. Sending from Home moves the
tab to Workspace, where the conversation it started is. The chosen face is
saved with the workspace; a workspace saved before Home existed opens on
whichever of Flow or Workspace it was left on.
