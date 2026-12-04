# The rewrite's design

The design of Verbatim's rewrite: its goals and measures, its scope, the skeleton (the protocol, the records in each process, Core's queue, the readers as reducers, held views), the simulator, and the verification against NVDA. Every decision Dickson has made for the rewrite is here, in the section where its mechanism is described, marked "(Dickson, date)"; a section that opens with such a mark holds only his decisions of that date, unless a line is marked otherwise. Choices of Claude's are marked "(Claude, date)", and what still waits for anyone is under "Open".

Elsewhere, and not repeated here:

- Why each decision was taken, and the options weighed for it: [ADR 0007, the rewrite](../../../books/dev/src/reference/adr/0007-the-rewrite.md).
- How each NVDA pattern is written over this design, the planned Rust shape of every record, and the NVDA mechanisms replaced rather than ported: [the porting guide](../../porting/readme.md), with [the state plan](../../porting/state.md) and [the don't-translate list](../../porting/dont-translate.md).
- Every fact's owner, writers and readers, every decision made outside Core's running job with the facts it sees, and every mechanism added for speed with its measurement: [the fact tables](facts.md).
- The work of each phase, the prototype's steps and every tool the rewrite replaces: [the roadmap](../../roadmap.md) and its phase files, above all [the skeleton phase](../../roadmap/skeleton.md).
- The evidence: [the NVDA inventory](nvda-inventory/core.md) (five files classing NVDA's source by what replaying it needs), [the oracle experiments](../../../experiments/nvda-oracle/readme.md), and the feature walks, pattern audit (`patterns.md`) and adversarial reviews, in git at commit be4abe82f.

## Goals

(Dickson, 2026-12-03)

- Development speed and correctness against NVDA are both critical.
- Feature code reads as plainly as NVDA's Python, so that a behaviour can be checked against NVDA's source line by line.
- Once the per-process infrastructure exists, a behaviour costs about 2 times NVDA's source lines for it. There is no file-count target, since a fair count depends on the behaviour's scope; how quickly a behaviour's code is found and changed is judged by "Source organization". A new message type per feature is acceptable when it is cheap, since it buys compiler checks.
- One way of doing each thing: where two mechanisms could express a pattern, one is removed or a rule says which applies.
- Extensions, built-in and third-party, can be written against the same model; this is tested against real NVDA add-ons.
- A change is verified in as few test lines and as little time as possible without losing coverage, and real accessibility API calls are tested, since many bugs lie there.
- Performance budgets are today's.
- The rewrite goes ahead; no gate stops it. Gates decide how far its verification is trusted or grown.
- The simplification work is part of the rewrite.

## Measures of success

(Dickson, 2026-12-03) Sizes are NVDA's lines for the behaviour.

- Time to build a feature, from starting its item to its change committed with its local checks passing, including writing and recording its scenario and reviewing its snapshot: under 50 lines, 10 minutes; 50 to 300, 30 minutes; 300 to 1,500, 30 minutes to 2.5 hours, scaling with size. Larger behaviours are split along NVDA's module boundaries into parts held to those figures.
- Outside touches: the files an item edits outside its home, the folder its port-list entry names. Allowed, and listed apart from the limit: the item's line in `features.rs`; a new property's line in the property table, its parse in each backend and its matrix cells; a batch step; an extension import. Not counted at all: the item's own line in the state ledger's baseline, its checkbox in its phase file, and the documents CLAUDE.md requires. Every other outside touch counts against the limit: none for a small feature, at most 1 for a medium one, at most 3 for a large one.
- Product code within about twice NVDA's lines; tests in proportion.
- A one-feature change's local checks finish in under 5 minutes.
- No defect from a copied fact, a race or bookkeeping beside a lifecycle. Defects found after an item is checked off are counted per phase. At most one review round per feature.
- Today's performance budgets, measured at each phase's end.
- Each item records its start and end time, its lines against NVDA's and its review rounds ([markers and the per-item record](../../porting/markers.md)). A feature over its target is reported with where the time went, and the cause is fixed in the tooling or the guide.

## Scope and placement

### Placement

(Dickson, 2026-12-03)

- The rewrite happens on main. Today's product moves to a `legacy` branch, with a `pre-rewrite` tag, kept for checking against, and today's Core and reader crates are deleted from main.
- The deletion's order (Claude, 2026-12-03): the new Core and readers are built beside today's; each kept crate that depends on today's (mockapp, `xtask/src/conformance.rs`, `verbatim-e2e` and `verbatim-app`) moves onto the new ones, and today's are deleted in the commit where the last one moves, so the workspace builds and `cargo xtask ci` passes at every commit.
- The process split stays: Core, the listener, one outpost per application, the hosts, the speech and audio process, and the supervisor (ADR 0003).
- `verbatim-core` is in the GPL logic tier (commit 7fa902e17).
- All of the roadmap's outstanding milestones are absorbed into the rewrite, and the roadmap is rewritten as its phases.

### What lives in Core and what in extensions

- Core is kept as small as possible: deciding exactly what lives in extensions and what in Core is part of the rewrite (Dickson, 2026-12-03).
- Anything an NVDA add-on could implement through Verbatim's extension API is an extension; what add-ons build on stays in Core; anything on the hot path stays in Core (Dickson, 2026-11-28, [extensions-first.md](extensions-first.md)). Commands such as Report title (Verbatim+T) are extensions.
- The port list classes every piece of functionality as Core or extension, with the reason. Once it exists, the extension design is audited item by item against what each built-in needs, and additions to the extension interface go to Dickson (Dickson, 2026-12-03).
- Whether Core shrinks further (the review and navigation commands, say-all's commands, the status bar, previous and next command, toasts, help balloons) is decided once the extension interface's needed additions are known, and whether they serve other extensions (Dickson, 2026-12-03).
- Synthesizers, built-in ones included, are extensions (Dickson, 2026-12-03).
- Built-in extensions are GPL tier, and each keeps its strings in its own `locale/` folder as an installed extension does (Claude, 2026-12-03). Running extensions under wasmtime in the simulator is intended (Dickson, 2026-12-03).
- The extensions themselves are designed in [extensions-design.md](extensions-design.md); how they fit the skeleton is under "How later phases fit the skeleton".

### Functionality in scope

(Dickson, 2026-12-03) Each item's phase is in [the roadmap](../../roadmap.md).

- MSAA live-region change events.
- NVDA's handling of particular kinds of window, as extensions where that fits: the month calendar, Delphi, Qt, wxWidgets web views, the HTML Help keyword list, the Internet Explorer engine in HTML Help and other hosts, and Adobe Acrobat. AkelPad is out of scope.
- NVDA's magnifier, in a phase after braille.
- SAPI 4 voices, as a synthesizer extension. Speech Platform voices are a variant of the SAPI 5 synthesizer extension.
- EdgeHTML stays in the browse mode phase, which first checks whether any Windows 11 screen still renders with it; it is ported if one does and dropped, with the evidence, if none does.
- Out of scope: application modules for discontinued applications, the add-on store, and usage statistics sent to NV Access.

### Source organization

(Dickson, 2026-12-03) The folder map, NVDA module by module, is [the porting guide's map](../../porting/map.md).

- Crates stay split by process and tier; readers by accessibility API.
- Core is a small `machinery/` part plus one `features/<area>/` folder per feature, named after the NVDA module it ports. Built-in extensions are in `extensions/builtin/<module>/`.
- Each feature or module folder holds its code, record, phrases, tests, scenarios, recordings, snapshot and description; the scenario runner finds scenarios by walking folders. One central `features.rs` list, a line per feature, declares the enums features extend ("The features list").
- Terminal reading moves from `verbatim-text` into Core's `features/terminal/`, so the terminal has one home.
- A change is measured by its outside touches ("Measures of success") and its spread against the files NVDA touches for the same behaviour.
- Per-read types stay: a feature declares the properties a read asks for, and a generated type holds exactly those, so an answer is parsed once and a property not asked for does not compile ("Adding a feature").

### How the port is run

(Dickson, 2026-12-03) The rules porters follow are [the porting guide](../../porting/readme.md)'s.

- The port list is generated mechanically from NVDA's source as a superset (every script, event handler, app module, overlay class, gesture binding, setting, dialog and menu item); each item is ported, placed in an extension or ruled out with a reason. Parity is tracked as one number per phase.
- GPL-tier feature code matches NVDA's structure (names, order, control flow), so it can be reviewed side by side.
- Porters flag rather than guess: `TODO(port)` and `PERF(port)` markers, counted in CI. The translation guide has a "don't translate" list of the NVDA mechanisms replaced rather than ported.
- An open question does not block a porter's other items: it goes in the phase file's questions, the item stays unchecked, and the porter goes on with the next item.
- A design comes first only for complex work beyond NVDA, such as the terminal; a straight port follows the porting guide with no design of its own.
- Porters run on Sonnet only for a straight transcription of NVDA's source through the porting guide; anything else, the terminal and any work on Verbatim's own code included, runs on Opus, and reviewers always run on Opus. An item's third attempt starts a fresh agent, given a note of the approaches that failed.
- NVDA's recordings are made twice, always ("Scenarios and recordings"). Recorded facts nobody used are reported. Failures are grouped by where speech first differs, one agent per group. A script regenerates the known-differences list. A failing generated world is shrunk automatically and its seed stored with the commit.
- The reviewer gets the diff and the item, not the porter's reasoning, and reads any file it needs (a `REVIEW.md` change); each review also checks the diff against the item's scope. A wrong output is fixed in the brief or guide that produced it as well. A workaround needing a paragraph of justification is wrong code, and no git command may let parallel agents destroy each other's work (CLAUDE.md changes). Work is batched around review as the bottleneck.
- Each porter's report ends with one line naming what in its brief or the guide was missing or wrong, so the guide is fixed from it (Claude, 2026-12-03).
- At each phase's end, one pass merges code duplicated across feature folders (Claude, 2026-12-03).

### Replaced tools

One recorder in the readers, at two levels (the trace and world capture), replaces the flight recorder and the separate event recorder tool, whose hooks it reuses (Dickson, 2026-11-28). Recording with live NVDA replaces `cargo xtask nvda compare`, and scenarios found in feature folders replace the central scenario registry (Dickson, 2026-12-03). The skeleton phase lists every replaced tool, crate and command with when it goes ([skeleton](../../roadmap/skeleton.md), "Replaced and removed").

## Terms

- Peer: a process Core asks. The peers are the supervisor, the listener, one outpost per served application, and, from the extensions phase, extension and synthesizer hosts.
- Request: one `Ask`, with a number Core mints. A one-shot request ends at its `Final`. A standing request (`Serve`, or a `Follow` opened inside a batch) gets any number of items, then one `Final`, or it ends by `Cancel` or by its peer's end.
- Held view: the ids of one reader that Core's records name, computed when Core sends that reader a message, with the position of the reader's last message Core had stepped. The reader releases what it sent by then and the view leaves out.
- Position: a reader's count of its own messages to Core, kept on both ends of the pipe.
- Root reducer: a process's one owner of state. It takes inputs, changes its records and returns effects. It makes no I/O call.
- Worker: a thread that takes a job, makes the job's calls, and posts a completion stamped with its worker generation. It keeps no state between jobs, except the COM objects it acquired, in its arena.
- Arena: a worker's table from id to the COM object it got. The root holds only the id.
- Worker generation: the number of one worker thread's life. Abandoning a worker starts a new generation, and a completion from an old one is dropped by its stamp.
- Stage: a named point where a Core job waits, a variant of its feature's `Stage` enum, such as the focus feature's `Stage::Walk`. It shows in dumps and decision logs.
- Fact type: a type in Core's records, owned by Core, and `!Send`.
- Entry type: data owned by one queue entry, such as a parsed tell. It is `Send` and not `Clone`.
- World: a world capture or a generated model of what Windows and the applications answered and raised over time. It is served to both screen readers.
- Trace: Verbatim's always-on record, kept by every process's reducer: its inputs and the answers to Verbatim's own calls, in a ring of the recent past, with no extra calls. A trace replays Verbatim's processes, not NVDA.
- World capture: the same recorder at its second level, switched on when wanted. Verbatim's readers also read everything a world needs at each event, so a world capture replays onto both Verbatim and NVDA. "The recorder" below means it.
- World server: the one implementation that answers reads against a world at a simulated time.
- Recording: a world capture made while a scenario runs, with live NVDA's speech and Verbatim's snapshot stored beside it.
- Snapshot: Verbatim's own expected speech for a recording.
- Decision log: the named decisions a run made, each with its subject, its outcome and a fingerprint.
- Fingerprint: a hash of a decision's name, its subject's identity (runtime id and window, or the MSAA address) and its outcome. Two runs' decisions are matched by fingerprint, not by order of lines.
- Owner: what a request answers into: what asked it, while it is pending, either the running entry or the variant of a record that awaits it ("Who owns a request").
- Ticket: the owner's half of a request in Core. The `Out` record holds the other half. The answer, Core's cancel and the peer's end each resolve the ticket, exactly once; dropping the ticket cancels the request.
- Out of turn: work Core's driver does in a step while some job other than the one it serves is the front, or while none runs: taking an input, resolving a ticket, firing a due.
- Wake: a queue entry of the machinery's own that names one record and what woke it (a request with its outcome, a timer, or an utterance with its speech item), queued when a ticket or due that record holds resolves or an utterance it awaits reports. At its turn the record takes the outcome while its current variant still holds that request or timer ("Core's state").
- Monitor: a record that NVDA, or a ruling, keeps outside the queue, whose handlers run out of turn. There are two: the terminal monitor, every terminal's model with the focused terminal's reading state, and, from the extensions phase, an extension instance's call lane ("Core's state").
- Tag: what a job is to the jobs around it, an enum read from the job, such as `Command` or `Focus`.
- Round: the entries that were queued when the round began, none of which a newer job replaces, as NVDA replaces nothing its limiter has flushed ("Core's queue and its async rules").
- Abort cause: what can abort the front entry's read: a queued job with a tag, such as `Command` or `Focus`, or a fact, such as `ForegroundLeft`.
- Front view: a read-only, `Send` summary of the front entry for other code: its kind, its stage and its stamped facts.
- Replay class: how a piece of NVDA's code runs over a world. R1 runs as it is; R2 needs a named stand-in; R3 needs the simulated clock or a thread-order seam; R4 needs Windows to react to NVDA's own actions; R5 is native or in-process code; R6 is not needed for speech. The NVDA inventories define these.
- Strict stand-in: a stand-in module or object that raises on any attribute or call it does not implement, as against a stub that accepts everything.

## The protocol

### Messages

All in the platform-neutral model crate. Request numbers are minted by Core only.

```rust
pub struct RequestNumber(NonZeroU64);
pub struct ItemSeq(NonZeroU32);           // an item's number within its standing request

pub enum ToPeer { Ask(Ask), Cancel(Cancel), Ack(HeldView) }   // Ack: the held view alone, the one bare message
pub struct Ask {
    number: RequestNumber,
    due: Bound,                            // Core's own bound; the peer never times out a request
    held: HeldView,                        // computed from Core's records when this message is sent
    ask: Asked,
}
pub enum Bound { At(Due), Open }          // Open: a request whose only endings are its answer, a Cancel and the peer's end (a follow, a Serve, Listen)
pub enum Asked { Batch(Batch), Serve(Role) }
pub struct Cancel { cancelled: Vec<(RequestNumber, CancelReason)>, held: HeldView }
pub enum CancelReason { ForegroundStop, Withdrawn }   // the foreground stop abandons the worker; every other withdrawal does not
pub struct HeldView {
    handled: Handled,                      // how far Core had stepped the reader's messages when it computed the view
    ids: Vec<Id>,                          // every id of this peer generation that Core's records name
}
pub enum Handled { NoneYet, Through(Position) }   // NoneYet: a generation's first messages, before Core has stepped any of its own
pub struct Position(NonZeroU64);           // a reader's count of its own messages to Core, kept on both ends

pub struct Answer { number: RequestNumber, part: Part }   // the one message a peer sends
pub enum Part { Item { seq: ItemSeq, item: Item }, Final(Outcome) }
pub enum Outcome { Result(Results), Refused(Refusal), NotThere, NotResponding, Ended(EndReason) }
```

- The five outcomes are ADR 0003's.
- Release is by held views, as ADR 0006 ("Nodes are released by message position") and ADR 0003 (a reader's kept elements) give it ("Release by held views", Dickson, 2026-11-28).
- `ItemSeq` numbers the items of any standing request, so an outpost's caret tell sent as a `Follow` item is told like a listener's.
- Pipes are first in, first out, with no merge, no priority and no drop, because each of today's transport rules for those (`docs/design/communication.md`, section 4.4) is a decision made outside Core. A flood is bounded instead by the readers' coalescing under Core's filters and by a window, both from the first build, since without them nothing bounds a flood between the two (Dickson, 2026-11-28; the window's form, Dickson, 2026-12-04):
  - Coalescing by key needs no window: a waiting item is replaced by a newer one with its key.
  - The window is credit stated over the held view's `handled`: a reader has at most `W` of its messages beyond the `handled` it last received, and holds the rest coalesced. Core advances `handled` when it steps a message, not when a job ends, so the window binds only when Core's thread is behind, and a front stuck on a hung call does not close it. There is no credit count per request: one window per reader covers every request it answers. Reason: `handled` already acknowledges every reader message on every message Core sends, so a separate count would be a second record of the same messages.
  - Core sends a bare `Ack`, the held view alone, once it has stepped all `W` of a reader's messages beyond the `handled` it last sent that reader, so a reader whose window is full is never left waiting while Core has nothing else to send it (Claude, 2026-12-04). An `Ask` the shell may still refuse as hung does not count as sending it. It is the one message sent only to carry a view. Under a one-way flood the reader waits one round trip per window; an earlier ack, to save that wait, comes back only with a measurement showing the wait misses a budget, and `W` is set by the flood measurement ("The product phase: hung and flooding applications").
  - Every message obeys the window, foreground and focus tells included (Claude, 2026-12-04). Reason: an exempt tell is a priority rule made by a reader, and it reorders the pipe, so a focus tell sent ahead of a held name change of the old focus had Core judge the change after the focus moved, where NVDA speaks it; and a front stuck on a hung call does not close the window, so the tell that lets Core abandon that call is not held behind it.
  - Liveness is judged by any message from the peer, and probed by one round trip, `Ping`, when a peer has been silent ("Liveness"), so a reader whose answers wait behind a backlog is not ended as dead, and no message needs to jump the queue.

### What each ask means

- `Serve(role)`, to the supervisor. The role is the listener, an outpost for one process, an extension host or a synthesizer host.
  - Its items are `Started { pid }` and `Ready` (relayed from the child's pipe).
  - Its final outcome is `Ended(reason)`. An application's exit is told by the listener alone ("Items"), so a relaunch for a target that has gone is refused by the supervisor, which holds the target.
  - The served process is the request: its life is the request's life.
- `Batch(steps)`, to any reader, from the shared step list (today's `Op` in `crates/verbatim-model/src/batch.rs`, split into `Read`, `Ancestors`, `Find`, `Follow`, `Test` and the rest).
  - `Follow { number, subject }` opens a standing request inside the batch. Its items are tells, in the listener's shape: a kind, the node, the time observed, the values cached with it if any, and a token where the item carries one. A property change is a tell with its value; a terminal's change signal is a tell with none (Dickson, 2026-11-28).
  - A follow has one ticket of its own (Claude, 2026-12-04). Only a record asks one, with `core.call`, and a plan that holds a `Follow` holds no other standing step; `cx.ask` takes no plan holding a standing step, by its type, since a job's wait would last as long as the follow. The `Call` that `core.call` returns resolves at the follow's ending, never at the batch's `Final`, which says only that a follow was opened and which the driver keeps in the `Out` half, with no wake. A `Final` that says none was opened ends the ticket at once, with that outcome (Claude, 2026-12-04). The follow's own `Final` (its reader ended it, a failed registration included) or the peer's end resolves the ticket, and that ending is the outcome its wake carries. Dropping the `Call` cancels the batch and its follow in one `Cancel`. A reader answers every standing request it was asked to open with exactly one `Final`. Reason: a batch's ticket that resolved at the batch's `Final` left the follow opened inside it with no owner, so a replaced commit could not cancel it and its items became entries for a control that no longer had the focus.
  - The listener's desktop-wide subscription is a `Follow` whose subject is the desktop, opened in a batch to the listener when its generation is ready, with the listener's filters (Claude, 2026-12-04): the event kinds, the process ids to ignore (the harness's included), the drops on an event's own cached properties that ADR 0003 allows, and, with extensions, the rule tables' listener part. Only the listener accepts that subject and those filters. There is one per listener generation, and it is never replaced.
  - A change of the desktop's filters updates that follow in place (Dickson, 2026-12-04; Dickson, 2026-11-28, for the filters): Core asks the listener a `Follow` of the desktop again, with the new filters. A `Follow` naming an element the listener already follows updates that follow in place: it never ends the follow, which keeps its number and its ticket, and it opens none. The listener answers the update once the event registration it needs, and any asked before it, is made, and applies its filters in the step that answers. So the update is one-shot: its batch's `Final` is its one answer, its step's answer saying no follow was opened, and the driver resolves its `Call` there, after the ordinary due time of a request, the one exception to a follow's own ticket above (Claude, 2026-12-04). The listener's record asks it with `core.call` and holds its `Call` until that `Final`, beside the follow's own; a newer change replaces the update out, and the listener, reading its `Cancel` and the newer `Follow` in order, applies the newer filters last. When a listener generation is ready, the record asks its desktop follow and one update of it with the same filters; that update's answer says the registration is made, which readiness waits for ("Core"), with no second outcome for the follow's own ticket (Claude, 2026-12-04). Every tell the listener sent before that answer was judged under the old filters and every one after under the new, so the pipe's order says which filters a tell passed, with no number on the tell, and the rule-table "generation" of the extensions design is the request number of the update that set it, in force from its answer. Each event is told under the one follow, and no tell is dropped as late at a filter change. Reason: a replacing follow let an event told under the old number, before the listener read the new one, reach Core after the old number's ticket had gone, so a focus during a filter change was dropped unspoken; an update that is itself a `Follow` adds no batch step.
  - Following the committed focus has one form (Dickson, 2026-12-04): committing a focus opens its follow and drops the old one, in the commit's one transition. The transition asks the follow as a record request, `core.call(outpost, step::Follow::of(node), RecordKey::Focus, Ends::Never)`, whose `Call` the committed value in `Versions` holds; replacing that value drops the old `Call`, whose `Cancel` ends the old follow at the end of the same step. So no follow on the focus ends before its successor commits, a focus job withdrawn before its commit leaves the committed focus's follow running, and a focus follow names no follow it replaces. Its items are tells, each an entry placed through `arrive` like any tell; only its ending queues the committed focus's wake. That wake takes the ending and asks nothing again (Claude, 2026-12-04): the peer's end is the `PeerEnded` entry's to handle, so the peer's end has one path, and a follow its reader ended has lost its element, which a later focus replaces. A follow's registration is exempt from the shell's hang refusal (rule 5 of "Core's queue and its async rules"), since its bound is `Open` and the registering worker absorbs the wait, so a commit into a window that has just hung still follows its focus. Reason: a follow ended by its successor's ask leaves the committed focus unfollowed whenever that successor is withdrawn before its commit, so the still-focused control's changes go untold.
  - Limit: a change of the control between the focus's read and its `Follow` is not told, and no extra read looks for one (Dickson, 2026-12-04).
  - Limit: an item the old focus's follow sent before its outpost read the `Cancel` reaches Core as late and is dropped. It costs nothing that matters, since every handler of a focus follow's item judges whether its node is still the committed focus, and after the commit it is not.
  - A reused window handle (Claude, 2026-12-04): an MSAA address on a window handle Windows has given to a new window would read another object. The outpost's own check answers it: an MSAA read compares the window's creation identity (its process, thread and class, recorded when the node was minted) with the window it reaches, and answers "not there" on a mismatch (Claude, 2026-11-28). The one case the identity cannot tell apart, a window of the same class re-created by the same thread at the same handle, is closed by the outpost's own out-of-context `EVENT_OBJECT_DESTROY` hook on its application's process: the outpost's root marks every element in a destroyed window `Lost` as the event arrives, ahead of any later read on that window, releasing each backing by a `Release` job to the worker whose arena holds it, so a read naming one answers "not there", and drops each `Lost` record when a held view leaves it out, as for an abandoned worker's elements ("Release by held views"); the case left is a read already running when the window is destroyed and re-created, which the identity check and the read's own failure answer. Core sends nothing at a destruction; the `Application` record's destroy transition drops the window's facts and changes no ticket, since a follow on the window is its owner's (the committed focus's in `Versions`, the terminal's at its monitor) and ends when its reader, its element gone, answers the follow's `Final`, which its owner's wake takes; the held views release its ids.
    - Destroys lost while the listener restarts: every window fact Core keeps in an `Application` (its place in the hung set, its probe verdicts) carries the listener follow's number it was told under, and the listener's end drops those facts. They are learned again under the new follow, and the re-take after the listener's end re-takes the focus and its follow.
  - `Ping` is answered by the peer's root in the step that reads it, whatever its workers do. Its answer carries the peer's vitals: the stall report and the count of abandoned workers ("Liveness") (Dickson, 2026-12-04).
  - `Barrier` is answered by the peer's root once it has no work left, work that arrived after it included: no event check, held event, batch, caret watch or registration. Open follows, cancelled batches whose calls still run, and abandoned workers are not waited for, and a release only while it runs. It serves the harness's idle report. The supervisor waits until each process it was asked to start is ready or has failed, and the speech process until each utterance has ended (Dickson, 2026-12-04).
    - `Ping` and `Barrier` are two steps because an event check can be stuck in a frozen application for 10 seconds or more, and a probe that waited for it would end the listener for every application.
    - Limits: events arriving faster than they are checked hold a `Barrier` back until they stop. It has a batch's ordinary limit, after which the idle report fails and names the process, so a test that freezes an application lets it go on before it asks. An event still inside a Windows callback has not reached the root, so the shells hand it over before the `Barrier`.

### Liveness

(Dickson, 2026-12-04) Liveness has one round trip, `Ping` with a due, sent on the peer's own pipe:

- Each peer's `Generation` holds a `Due` for "heard from", moved on by every message the peer sends. When it fires, Core sends the peer a `Ping` with a due. Its answer carries the stall report and the count of abandoned workers, which the judge that ends a generation for a stall or for too many abandoned workers reads. An answer `NotResponding` at the due ends the generation, as that judge does, by the path "The driver's `Links`" gives for the peer's end.
- The supervisor and the speech process are probed the same way, since Core judges their liveness. The guardian's `io_beat` beats on Core's shell I/O, which the supervisor's `Ping` answers keep at least every 3 seconds ([the guardian](../guardian.md), section 6).
- The supervisor probes its spares itself, since they are not Core's peers until a `Serve` takes one.
- Cost: one round trip per silent peer per interval, as today's ping, and none while a peer is sending.
- A worker stuck in an application's call is no reason to end its process, since a new one would be stuck too. A request's worker is abandoned when the user leaves the window; an event check's or a registration's holds up that application's events until the call returns.
- Limits: the clock counts the time the machine sleeps, so Core can end a peer whose answer it had yet to read before the sleep. A process that hangs while it starts is not probed. A peer that keeps sending is not probed, so a stalled thread in it is found once it is silent.

### What Core may ask

- Every question goes through the generic batch of steps; it already covers the caret watch (`WaitForCaret`) and UI Automation remote programs, which are an execution strategy for batch steps (Dickson, 2026-12-03).
- Named requests are the exception, only for what cannot be a step, and each is available to extensions too (Dickson, 2026-12-03).
- Dickson approves every new batch step (Dickson, 2026-12-03). A feature adds none when an existing step fits.
- An act's remote program ends after the act, and when the program fails the ordinary-call fallback runs the act again, which is harmless for Select; whether a non-repeatable act such as Invoke may run twice is decided again when one is added (Dickson, 2026-11-21).
- Every key has one sender, Core's process, as today (Dickson, 2026-12-04): the keyboard hook holds a caret key, Core reads the caret, Core sends the key from its key line through the shell's `SendInput`, and Core polls through the outpost's watch. The outpost sends no key. Reason: two senders of one key stream reorder keys (Down, `a`, Down typed fast put the `a` on the line below, since the outpost sent the second Down before Core sent the `a` deferred behind the first), and a mechanism that let the outpost send the held key failed three review rounds. This reverses the ruling of 2026-12-03 that the outpost sends the held caret key.
  - The caret key is two requests, as today's watch is ([key holding](../../../books/dev/src/explanation/design/key-holding.md)): its starting read, which mints the starting point the entry's ids record names, then, in the step that answer is applied, the key passed (`core.pass(held)` on `Turn`, which the driver applies to its key line when the closure returns, emitting at once the `SendInput` of the stroke with every transition deferred behind it up to the next unsent held stroke) and the watch asked, `WaitForCaret` from that point with the reads after it. The shell applies a step's effects in the order emitted, so the stroke is sent before the watch's `Ask` is written, and the watch's checks start after the key. Both stages are aborted by `Command` and `Focus`; a key whose stage ends before the watch is asked is passed silently, its stroke sent the same way.
  - A held key is a value, `HeldKey`, that its press's job owns (Dickson, 2026-12-04). It cannot be copied, and no record can keep it. The driver makes it as the press arrives.
    - `core.pass(held)` sends the key before anything the same change asks next, and with it every held key ahead, each of which a paused job owns. So a later key's watch never starts before its key is sent.
    - Letting the value go in any other way sends that key alone in the same step, behind any earlier key still held. So a key whose job returns early, is dropped on arrival, is replaced or is ended while it waits is never late.
    - After a wait the job asks the key line what became of its key. `Held`: it goes on. `Sent`: it says nothing, and a character the key typed still counts. `Dropped`: the key never reached the program, so it says nothing and changes nothing.
    - The driver drops every unsent key as the listener tells that the input desktop has left the user's, and as the hook reports that it dropped its own line. A dropped key's place stays in the line, holding up nothing, until its job lets it go.
    - Limit: a modifier whose release was deferred behind a dropped key stays down until it is pressed again. Core does not send the release, because the user may have pressed the modifier again meanwhile.
  - The 150 ms release is the hook's, as today (Dickson, 2026-12-04): each held stroke's line entry holds a `Due` 150 ms after its press, which the driver fires out of turn whatever entry is the front, sending that stroke with the transitions behind it. It covers a caret key still waiting in Core's queue behind a slow front and one whose starting read is out. A key so released says nothing: its job reads the key line again after its starting read, as it reads any of the driver's records after a wait, and finding its stroke sent ends silently, asking no watch. Sending to higher-privilege windows relies on UIAccess.
  - The terminal's monitor learns of every key from the driver, which takes every key (Claude, 2026-12-04): as a key reaches the program, the driver tells the terminal monitor, with `tell(terminal, input)`, the key and the time it reached the program, whichever path sent it (the hook passing it at its press, `core.pass`, its job letting it go, or the 150 ms release), so the terminal's rules take keys in the order they reached the program, each with that time ([the terminal model](../../../books/dev/src/explanation/design/terminal-model.md), rule 18). No job tells the terminal of a key. Reason: a key the release sent out of turn reached no monitor, so a redraw it caused was read as the program's own output.
  - The key line stays the driver's own record, written out of turn ("Core's state"), because a key's arrival and its 150 ms release act whatever job is the front: a release held for the front's turn would wait behind a slow read, which the release exists to prevent.
- The listener walks a kept element's ancestors by plain calls, never by a remote program, to avoid UI Automation's hang when two processes run remote operations at once (Dickson, 2026-12-03).

### Items

- On the listener's desktop `Follow`: `Event(Tell)`. The tell is one shape for every event (ADR 0003, "Readers tell, Core asks"): its kind, process, window, time, a token, the values cached with it, the window facts and the delivery checks. Also `Process { process, identity }`, sent before the first item naming that process (the extensions design, "Application identity has one resolver"), and `ProcessExited { pid }`, sent when the listener's waiter sees the process end; that tell alone ends Core's `Application` for the process (Claude, 2026-12-04), so an application's exit has one teller.
  - A process is named by its id and its creation time, since Windows reuses ids (Claude, 2026-12-04). The exit of a process is told before any item of a later one with its id, so `ProcessExited` needs the id alone. A process Windows lets no one open has no creation time, and its exit is told only once its id is another's.
  - The desktop follow's `Filters` carry each process Core holds as the follow is opened. The listener watches each, and tells `ProcessExited` for any that has gone or whose id is now another's, so that an application that closes while the listener is replaced still ends in Core (Dickson, 2026-12-04).
- On a `Serve`: the items above.
- On any other `Follow`: tells, as above.
- On a host's call (the extensions phase): `Effect` (speech, tones) and `Wants(Batch)`.
- From the speech process (Claude, 2026-12-04): Core opens one standing request on it for its life, `Listen`, on the same generic messages. Its items are `Mark { utterance, mark }` and `Ended { utterance }`, and its `Final` is the speech process's end, which already causes Verbatim's restart ([containment](../containment.md), section 1.6). `Say` and the cut stay effects sent on the same pipe. A record that awaits an utterance's marks or ending names itself when it speaks, `say_for(key, speech)`, and the driver keeps that `RecordKey` beside the utterance's id until its ending, a ticket of the driver's own; each item then queues that record's wake carrying the item, in arrival order, as NVDA queues its index callbacks (`speech/manager.py` 595 and 722), and an utterance no record awaits queues nothing. The driver's entry is the route, which record to wake, the wake carries the item (which mark, or the ending), and the record's own map (the focus speech's, say-all's `spoken`) is the content, what the utterance stands for; the record's map is the one judged, so a wake whose utterance the record's current variant no longer names does nothing, and the driver's entry ends with the utterance (Claude, 2026-12-04). So the speech process's messages have one parse, one trace format and the one liveness rule ("Liveness"). Not a request per utterance: most utterances have no record awaiting them, and a ticket's drop would cancel them.
  - Every utterance Core sent ends with exactly one `Ended { utterance }`, whether it was spoken to its end or dropped before or while speaking, by a cut, a `Cull` or a fence older than the newest key (Claude, 2026-12-04). So the driver's route and a record's map entry for it always end, and the simulator checks it ("Invariants, checked every run").

### Parsing at the boundary

Each process turns a message into a sealed record once, in its intake.

- A message that does not parse is refused and logged, never defaulted.
- An answer is matched to its request by the peer it came from first, then by number. An answer for a number its peer's record does not hold is late: it is logged and its content is dropped, and nothing is sent back (Dickson, 2026-12-04). Every way Core stops holding a number already tells the reader: the peer's `Final` and the peer's end need nothing, and every other ending (a due, an abort cause, a ticket's drop) sends a `Cancel` at the end of its step, a batch's naming every standing request opened inside it; pipes neither drop nor reorder, so every late message crossed a `Cancel` already on its way, and the reader stops at that `Cancel`. The simulator checks the invariant this rests on: no number leaves an `Out` table without a `Final`, the peer's end, or a `Cancel` sent.
- Typed answers (Dickson, 2026-11-28): one crate, shared by Core and the readers, defines each step kind with its answer type. The readers' executors are typed, a step in and its answer out, and Core's parser is derived from the same definition, so a batch and the parse of its answer cannot disagree. Only a corrupted or hostile message is a run-time error, refused at the boundary; an example is a meeting point that names no ancestor Core sent.
- A job builds a batch from typed steps, in one form, the plan (Claude, 2026-12-04). The shared step list defines each step as a type in its `step` module, named after today's `Op` variant (`step::Read<S>`, `step::Related`, `step::Ancestors<S>`, `step::Activate` and the rest), implementing `Step`, whose associated `Answer` is the step's answer type. A read step is generic over its per-read type ("Properties"), so `step::Read::of(node)` sends that type's properties and answers that type.
  - A batch is a `Plan`: `plan.add(step)` returns a `Handle<S>`, typed by its step, and a later step may name an earlier step's points through its handle. The text interface's `TextInfo` methods add their steps to the same `Plan` ([text-interface.md](text-interface.md)); there is no second batch type. A lone step is a plan of one, so `cx.ask(stage, peer, step)` is the same mechanism with its one answer handed back directly.
  - One miss rule, at two levels. The request's ending is `Unanswered`, for the whole plan: `cx.ask` returns `Result<Answers, Unanswered>`. Each step's own outcome is `got.get(handle) -> Result<S::Answer, StepMiss>`, with `StepMiss` today's per-step outcomes besides a result (`Refused(StepRefusal)`, `NotThere(Missing)`, `Failed`, `Skipped`). A lone step answers `Result<Result<S::Answer, StepMiss>, Unanswered>`. So a step that missed loses no other step's answer, and NVDA's `try` around one read is a match on that step's outcome.
  - A handle carries its plan's mark, so reading it from another plan's answers is not a wrong answer: `got.get` passes it up as `StepMiss::OtherPlan`, which the driver logs as a defect and the simulator fails the run on. A later step names an earlier one through the plan, `plan.result(&handle)` or `plan.point(&handle, of)`, where another plan's handle names no step, so the plan is refused unsent and logged as a defect (Claude, 2026-12-04).
  - Reason: one form serves both the steps that name each other's points, which a tuple fixed at compile time cannot write as NVDA's code changes ranges in place, and the ones that do not; and the per-step outcome is the one the readers already answer.

  ```rust
  /// eventHandler.py 330 to 332, with the focus's own read: one request, two typed answers
  let mut p = Plan::new();
  let read = p.add(step::Read::<FocusRead>::of(node));
  let target = p.add(step::Related { .. });
  let got = cx.ask(Stage::Redirect, outpost, p).await?;    // the focus feature's stage, aborted by Focus
  let (read, target) = (got.get(read), got.get(target));   // each a Result<_, StepMiss>: a gone redirect target keeps the focus read
  ```

- Position accounting is stated once per message kind, in a table both ends read, with a generated fault test over coalesced, refused and late messages. An item a reader holds back for the window has no position until it is sent.

### Cost per focus (estimate, by counting messages)

- Three crossings into Core (the tell, the listener's answer if it reads, the outpost's answer) and, at the commit, the new follow's `Ask` and the old follow's `Cancel`, sent at the end of the commit's step with no wait.
- The held views ride on those messages and add none: only `Ack` is sent to carry a view alone, and only once a reader's whole window has been stepped with nothing else sent. A reader keeps what it sent until Core's next message to it.
- No performance baseline is recorded before the rewrite; performance is measured later, if it becomes a problem, and the `pre-rewrite` tag keeps today's product measurable (Dickson, 2026-12-04).

## Release by held views

(Dickson, 2026-11-28) ADR 0006's "Nodes are released by message position" stands.

Rules:

- Every message Core sends a reader carries a held view: every id of that reader's current generation that Core's records name, and `handled`, the position of the reader's last message Core had stepped when it computed the view. The view is computed when the message is sent, from the records; no list of held ids is stored.
- On a message, the reader releases every id it sent to Core at or before `handled` that the view leaves out; with `Handled::NoneYet` it releases nothing. It keeps every id sent after `handled`, since Core may not have read it yet. A release is a `Release` job to the worker whose arena holds the object, so every COM release runs on a thread allowed to block.
- One rule for every id: it is kept until a held view leaves it out. A one-off read's ids, such as Report focus's, go at the next message to that reader, since no record names them.
- Ids a request minted but never sent, because it was withdrawn or abandoned, are released when the request ends, since no view can name them.
- A peer's end releases everything in the reader (the process is gone), and Core's records stop naming that generation's ids: every id carries its peer generation, so a view is computed for the current generation only, and an ask naming an ended generation's id is answered "not there" by Core without sending.

Which records name ids:

| Holder | Named by |
|---|---|
| The focus and its line | `Versions`' committed focus |
| The last queued focus's listener token, read by the duplicate test after its entry ends | the queue's arrival bookkeeping, the last queued focus |
| The navigator's node and review anchors, off the focus | the navigator record |
| The start marker's anchors | the start-marker record |
| Say-all's node and positions | the say-all record |
| A waiting caret key's node bound at its press | the key's entry's ids record |
| An outpost caret tell's element, and a listener tell's token | the ids record of the entry built from the tell |
| A read's answer between its arrival and its commit, and any id an ask returns | the running entry's ids record |
| An id a queued job names | the ids record of the job's entry, copied as it is queued from that of the entry that queued it, which keeps its own |
| A record-owned request's named ids | the variant of the owner record that awaits it |
| The ids in a record request's outcome, resolved and not yet taken | the ids record of the wake that carries it |
| A plain node (a ghost or the desktop in front) | none at a reader: `Foreground` and Core's plain answerer |

How the view stays complete (Dickson, 2026-11-28): every record derives its naming, `#[derive(NamesIds)]`, and hand-written implementations are refused. A record holds only `Named` ids (Dickson, 2026-12-04): an `IdRef` is a place in an entry's ids record and no `NamesIds` type, so a record with one does not compile; a message says which places it names by `#[derive(NamesPlaces)]`. The derive requires every field's type to declare whether it holds ids, so a type that holds ids without the declaration cannot be stored in a record, and no field or enum variant can be forgotten. Id values can be constructed only where a reader's message is parsed, and each kind of id (node, anchor, token) is its own type.

A running entry's ids. A running entry's future is stored beside `Core`, so ids carried in it would be in no record, and a view sent while it waits would release them. So:

- Each queue entry, waiting or running, has an ids record in `Queue`: an ordinary sealed record implementing `NamesIds`, not part of the future. The ids a tell carries go there when the entry is built.
- `cx.ask` registers every id its answer returns in the running entry's ids record, and hands the future only `IdRef`s, places in that record, neither `Copy` nor `Clone`. `Named<Id>` carries the `NotSend` marker, so the compiler refuses an id held in a future.
- The record holds each id until the entry ends or lets that id go explicitly (`cx.let_go(idref)`, which consumes the `IdRef`).
- A stage that stores an id in another record moves it there through that record's transition, inside `cx.apply`, for example the commit moving the line into `Versions`. The move is one transition, so the id is never in neither record.

The Tab sequence, with the view at each message:

1. Tab moves the focus. The listener tells focus with token K, at listener position p. The focus entry is built; its ids record holds K.
2. The entry reaches the front and asks the outpost for the walk. Meanwhile Core sends the listener a message (an `Ack`, say) with `handled` past p. Its view names K, from the entry's ids record, so the listener keeps K.
3. The walk's answer arrives at outpost position q with the line's ids L. `cx.ask` puts L in the entry's ids record.
4. Before the commit, the entry waits again, for the listener's duplicate test. Core sends the outpost another message, with `handled` past q. Its view names the old line, from `Versions`, and L, from the entry's ids record, so both are kept.
5. The commit moves L and K into `Versions`, in one transition, and the old line leaves `Versions`. The next view to the outpost names L and not the old line's own nodes, so those are released; shared ancestors are in L and stay.
6. The entry ends and its ids record is dropped; everything it held is now named by `Versions`.

An extension call has the same shape: the ids a `Wants` read returns are named by the call's owner, a holding call's in its entry's ids record and any other call's in its lane's `returned`, which the job that judges the read's answer moves them into with `core.tell` in the step it sends the `Resume`. Say-all stops when its outpost generation ends because its next read names an ended generation's id and is answered "not there".

Limits:

- A reader keeps the ids it sent until Core's next message to it.
- Elements whose arena was an abandoned worker are lost (Dickson, 2026-11-28): the outpost marks each `Lost`, answers "not there" for any ask naming one, logs each lost id, and sends no `Release` job to the stuck worker; each `Lost` element's record is dropped when a view leaves it out. There is no new kind of reply. A simulator invariant reads the reader's log of lost ids and checks that Core never treats a lost id as live.
- An id Core's records stop naming too early costs a re-read, answered "not there", and the simulator's invariant "no `NotThere` for an id Core's records name" finds it.

## Records, per process

Each process has one root, and one record per owner. An owner's end drops its record and answers its requests. There are no side maps and no clean-up functions. Records are sealed: their fields are private in small modules, they change only through named transitions, they are read through accessors, and each has one `fixture` constructor under `cfg(any(test, feature = "fixtures"))`. A later stage holds the earlier one and never copies it. Each record's planned Rust shape is in [the state plan](../../porting/state.md).

### Core's state

(Dickson, 2026-12-04) Queue first, with monitors. NVDA queues every change to its state: its other threads reach it through `queueHandler.queueFunction` (index marks, `speech/manager.py` 595; done speaking, 722; LiveText's speech, `NVDAObjects/behaviors.py` 497). Outside it are written only the queue's own bookkeeping (`eventHandler.py` 48 to 60 and 177 to 183, `scriptHandler.py` 244), the judgements `inputCore.executeGesture` makes at a key's arrival on the hook thread (`keyboardHandler.py` 312), which resolve the script, judge sleep mode and stamp say-all's state with its modifier carry-over (`inputCore.py` 564 to 581), and the terminal's monitor. Verbatim does the same, with the arrival judgements as stamps (rule 8 of "Core's queue and its async rules") and two listed monitors.

- Only the running job writes Core's records, through `cx.apply`.
- Out of turn, only the driver writes, and only its own records: the tickets and the `Out` tables, the timer table, the utterances records await, the peers' links and generations and their ends, the shell's hang gate, and the queue's arrival bookkeeping (each entry's place, NVDA's last queued focus, which NVDA also writes at arrival, and the key line, `Keys`, the order of input, Dickson, 2026-12-04). Reason: a record written by two writers, one of them out of turn, is the copied-fact class the rewrite exists to remove, and NVDA's own state does not change while a script runs.
- Every input is taken at once and applied in turn. A tell or a key becomes a queue entry in the step it arrives, placed through its `arrive`. The answer of a request a record owns, a due a record holds, and an item of an utterance a record awaits each queue one wake: an entry of the machinery's own kind, `Wake { key: RecordKey, cause: WakeCause }`, naming that record and what woke it, `Answered { request, outcome }`, `Fired(timer)` or `Spoken { utterance, item }` (Claude, 2026-12-04).
- A wake cannot be dropped, replaced or reordered: no feature hook sees it (no `arrive`, no `foreground_changed`, no tag), it joins the back of the waiting line, and no peer's end ends it. The ids its outcome carries are in its ids record like any entry's, and one of an ended generation is answered "not there" when a job asks with it. Each resolution queues its own wake, in arrival order, as NVDA queues each callback.
- At its turn a wake runs the record kind's `wake` job with the wake. Its first `cx.apply` matches the record on its current variant and takes the outcome from the wake when that variant still holds the request or timer the wake names: `call.take(wake)` when the variant's `Call` is that request's, `due.take_fired(wake)` when its `Due` is that timer's; a speech item is taken when the record's map still names its utterance. Each yields the outcome at most once, since the wake is consumed. A variant left meanwhile dropped its ticket or due, so the wake names a request or timer the record no longer holds and does nothing. A record that is gone is a valid state with a named arm, not a defect. So every request and every due has exactly one answer path by construction: its outcome is taken once, or found unclaimed by its wake.
- The outcome travels in the wake; the driver keeps no resolved outcome, since a resolved ticket leaves its `Out` table and a fired timer leaves the timer table, and the record holds only its `Call<A>` or `Due`, so no flag beside a lifecycle says "answered". Reason: a wake that named only its record could not carry what a speech item says, and kept outcomes in two tables.
- The front's own request is not a wake: its answer resumes the front job in the step it arrives, since that job is the one running. Abort causes, the driver's ends of a peer generation and a held key's 150 ms release also act at once, on the driver's records.
- A standing request's items go by its kind (Claude, 2026-12-04): a follow's items are tells, each an entry placed through its `arrive`, whoever owns the follow; a `Serve`'s `Ready` moves the driver's `Link`; `Listen`'s items queue the wake of the record that awaits the utterance ("Items"); and a host call's items go to its owner, the front entry for a holding call and the instance's lane for any other ("The extensions phase: extensions"). Of a record's own requests, only the ending queues a wake.
- Two monitors keep out-of-turn handlers, each listed in `machinery/` with its ruling:
  - the terminal monitor, one record of `Core`'s, holding every terminal's model and the focused terminal's reading state: NVDA reads a terminal on a monitor thread of its own as changes come and queues only the speech, and a read held behind the queue's front would speak output that NVDA's cut silences (ADR 0003, Dickson, 2026-11-16; `docs/parity/terminals.md`);
  - from the extensions phase, an extension instance's call lane, which only carries its calls: a host's read must not wait behind the entry whose hook asked it (ADR 0003, Dickson, 2026-11-16).

  A monitor is the only writer of its own state. Its handler runs out of turn when an input for it arrives, receiving `&mut` to that record and the driver's effects (`push`, `call`, `due_in`, `now`, `front()`), and nothing else of Core. The extension lane's handler judges nothing on Core's facts (Dickson, 2026-12-04): it sends the instance's due calls in order, cancels, and takes `Holding` items and each call's `Final`; every judgement that needs the committed focus, the queue, the key line or the lock state (an effect's acceptance, a `Wants` check and the read it sends, a `Resume`'s queue facts, a command's start) runs in turn, in a job the handler pushes for each such item or answer, carrying it, which judges with `&Core` as every job does and tells the lane what changed with `core.tell`. Reason: a handler given a slice of Core decided on facts it could not see, the class of the caret key sent by an outpost. The ruling of 2026-11-16 still holds: a non-holding call's entry has already gone on when its items' jobs run, and a holding call's items reach its own entry, the front, which judges them itself, since a job queued behind it would never run (Claude, 2026-12-04). Jobs read a monitor through `&Core`; a job that must tell a monitor something, such as the terminal focus moving to it, sends it an input with `core.tell(monitor, input)`, which the driver hands to the monitor's handler at the end of the job's step, so the handler stays the one writer.

  The terminal monitor is the one owner of every terminal's model for the terminal's whole life (Dickson, 2026-12-04): its handler alone creates, updates and drops models, keyed by the terminal's window and runtime id; jobs read them through `&Core` in turn and never hold one, and no model is handed between Core and the monitor. A commit that moves the terminal focus tells the monitor `core.tell(terminal, Focus(id))`, and the handler creates the model if that terminal has none; a commit away from a terminal tells it `Unfocus`. A read out at the change stays the monitor's until answered, and its lines join as an entry of their own after the new focus's speech, as the terminal rebuild's Q16 rules (`docs/design/terminal-rebuild.md`). The terminal's follow is the monitor's request, and its ending, whatever ends it, a stop at a due included, ends the terminal's reading as any follow's ending ends its owner's, and is logged (Dickson, 2026-12-04); the next commit to that terminal asks a new one.

  A model is dropped when its terminal ends, not when its outpost's process ends, since one Windows Terminal process hosts every tab (Dickson, 2026-12-04). The listener's tells say so: its destroy tell of the terminal's window, which ends a console's, and its `ProcessExited` for the application that hosts the terminal, which ends every terminal in it. The tell's job passes it on with `core.tell(terminal, Ended(..))`. No message says that one tab of a Windows Terminal window closed, since its window and process outlive it, so that model stays until the window goes; a follow's ending is no evidence, since an outpost's end gives one too. How a tab's end is observed is open for the terminals' design ([the product phase](../../roadmap/product.md), "Designs needed before building"). There is no cap on the number of models.
- Values across a wait: nothing but a monitor's handler and the driver writes while a job waits on `cx.ask` or `cx.blocking`, so a value the job read from any record but those before such a wait still holds after it. A monitor's state, the driver's own records (the key line and the queue's arrival bookkeeping among them), and anything read before "run what's pending", may have changed, and the job reads them again after the wait; the world-change check (async rule 4) catches a value carried across.
- Each owner's record (for example `Application`, keyed by process) holds every fact Core keeps about that owner: one map, one removal at the owner's end.
- Within a record the lifecycle is outermost, one enum, with each variant holding the fields valid in it; a request in flight lives in the variant that awaits it, so leaving the variant drops its ticket and the drop cancels the request (Claude, 2026-12-03). The rules and every record's shape are [the state plan](../../porting/state.md)'s.
- A due is a ticket on Core's clock (Claude, 2026-12-03). `due_in(delay, key) -> Due`, on `Turn` and in a monitor's handler, enters `now() + delay` and the record's key in the driver's timer table, in `machinery/` beside the `Out` records, and the `Due` keeps its timer's number. `now()` is the time the step was given (`step(input, now)`: the shell's clock in the product, the simulator's in a run), so Core never reads a clock.
  - The driver is the one judge of firing: it fires a timer in the step whose `now` is at or past the timer's time, and the shell rounds its wait up, so a wake-up is never early and none is timed that nothing acts on. A fired timer leaves the table and queues the record's wake naming it, so it fires once; the record's `take_fired(wake)` compares only timer numbers, and the job never compares times.
  - Dropping the `Due`, as leaving its variant does, cancels its timer through the tickets' drop channel, so `WakeAt` is always the table's earliest entry; a drop of a `Due` whose timer has fired leaves its wake to find nothing.
  - Reason: a timer is the same mechanism as a request, a ticket whose drop ends it, with one judge of firing and one taker of the outcome.

  ```rust
  /// browseMode.py 1806: activate the chosen element 100 ms after the list closes
  cx.apply(|core| {
      let due = core.due_in(Duration::from_millis(100), RecordKey::ElementsList);
      core.elements_list.activating(item, due)   // Open -> Activating { item, due }
  }).await;

  /// the elements list's wake: Activating whose due is the wake's timer -> Closed, handing back the item; anything else, nothing
  async fn wake(mut cx: Cx, wake: Wake) -> Ended {
      let Some(item) = cx.apply(|core| core.elements_list.take_fired(wake)).await else { return Ended::Done };
      report_and_move_to(&mut cx, item).await
  }
  ```
- Behaviour that outlives one job (say-all, terminals, progress bars, browse documents) lives in records.
- Invalid states are unrepresentable across every record: 43 of about 65 inventoried records change shape for it (Claude, 2026-12-03), including one output value in the speech process, a single front of the queue, lifecycle enums for the outpost and supervisor roots, and the four valid-looking values standing for "missing" found at the readers' boundary.
- Sleep mode is a field of the application's record.

### Core

Core's state is one root, `Core`, with these records.

- `Peers`:
  - `supervisor: SupervisorLink`.
  - `listener: Listener`, `apps: BTreeMap<Pid, Application>` and, from the extensions phase, `hosts: BTreeMap<HostId, Host>` share one serving lifecycle, `Serving<Extra>` (Claude, 2026-12-04): `Served { by, extra } | WaitingOut { until }`, Core's own view, moved only in turn: `WaitingOut` by the `PeerEnded` entry, `Served` again by its due's wake, which asks the supervisor's `Serve`. `by` names the generation that `Serve` began, so that the `PeerEnded` entry of an older one, which a reused process id can bring late, changes nothing (Claude, 2026-12-04). A peer is run again at once after its first failure, then after a wait that doubles from 1 second to 30, and a minute's run starts the count again (Claude, 2026-12-04). It holds no record and no ticket of the link: whether the peer has started, is ready or has ended is the driver's link alone (below). The listener's `Extra` is its desktop follow, `Following { follow: Call } | Updating { follow: Call, update: Call }`, the second while an update is out, the one asked with the follow at the generation's start included ("What each ask means").
  - `plain: PlainAnswerer`, a peer with no pipe. It answers a request on a plain node (a ghost window, or the desktop window, in front) in the same step, from the plain object's facts, which `Foreground` owns (ADR 0003, "A frozen window"; Dickson's ruling of 2026-11-19). `cx.ask` treats it like any peer, so a job cannot tell the difference (Claude, 2026-11-28).
- The driver's `Links`, keyed by the peer's address (the listener, a `Pid`, a `HostId`), one `Link` per served peer: `Starting { waiting } | Up(Generation)`, where `waiting` holds the `Out` halves of the requests asked before the peer is ready, sent when its `Ready` comes. The supervisor's `Ready` item and the peer's end move it, out of turn, as the driver's own record (Claude, 2026-12-04). A peer that ends before `Ready` takes the same ending as one that ends after (Dickson, 2026-12-04): the `Serve` `Final` reaching a link still `Starting` ends it, answering each waiting `Out` half `Ended` to its owner, a record's through its wake, a focus follow's among them, and queueing the `PeerEnded` entry for that peer, so `Serving` moves to `WaitingOut` and a new `Serve` is asked at its due. Nothing was sent to that peer, so no answer of it can be late. Reason: the generation was held in `Serving` and consumed out of turn, so a record had two writers.
- `Generation` holds `serve`, `out: Out` (the requests out to this generation, one-shot and standing, each with the `Out` half of its ticket and its owner's address) and its "heard from" `Due` ("Liveness"). The peer's end consumes the record and hands back `out`, each request then answered `Ended` to its owner, a record's through its wake, and the driver queues a `PeerEnded` entry for the records that name the generation (the committed focus detaching, the re-take), so every request has exactly one answer by construction and every record changes in turn. Meanwhile an ask naming the ended generation's ids is answered "not there" unsent.
- The peer's end is its pipe's end of file, stepped after every message the peer wrote before it, so an answer written just before an exit is taken as an answer, never as late (Claude, 2026-12-04). Once the link is `Up`, the supervisor's `Serve` `Final` carries only the reason: it reaches the `Link` and is logged with the generation's end, whichever of the two Core steps first, and it never ends a generation itself, since the supervisor's pipe has no order against the peer's. The liveness judge (a `Ping` unanswered at its due, a stall, too many abandoned workers) is the one other ending: it closes Core's end of the peer's pipe and ends the generation in that step, and cancels its `Serve`, so the supervisor ends the process; messages the peer wrote after the judge's step are not stepped, which costs only a peer already judged gone.
- `Application` holds every fact Core keeps about one process:
  - The hung-window set, its half-second check's `Due`, and the not-responding sound's once-per-stall mark.
  - The backend cache entries of its windows, including the probe verdicts, which die with their owner; a verdict is written in turn by the job of the tell that carries it, and the listener keeps only the probes it began in the last half second ("The listener"). A window's destruction, a tell applied in turn, clears its entries and its place in the recovery set; a follow on it is its owner's and ends by its reader's `Final` ("What each ask means"). Recovery is a transition of this record that pushes its entry.
  - The extension instances' records.
  - Its identity, and its sleep mode.

  It is created by the listener's `Process` item, whose id and creation time it keeps for a replaced listener's filters, and ended by its `ProcessExited` item, the one input for an application's exit.
- `Queue`: the waiting entries, the single front entry, and the limiter's placement state: each entry's place (key, class, accepted, arrival time), the caps (`FOCUS_CAP` 4, `THREAD_CAP` 10, `PUMP_WINDOW_US`) and the menu slot. It also keeps the last id of the current round.
- `Versions`: the committed focus. It keeps the focus, its line of ancestors and its ids, plus a `FocusKind` whose variants carry only the facts that kind of control has (an edit field's selection offsets, text-changed mark and IME composition, a tree item's announced states); the whole value is replaced at the next commit, so those facts end with it by containment (Dickson, 2026-12-03). After an outpost's end, the committed focus becomes a state that keeps its copied data and names no ids, and the next focus's line join meets by runtime id.
- The last queued focus is the queue's arrival bookkeeping, written by the driver as each focus tell arrives, as NVDA writes its `lastQueuedFocusObject` (`eventHandler.py` 173 to 183), except a focus below the lock screen while Windows is locked, which NVDA skips there and the driver judges against the newest lock state told, waiting or applied, as `ForegroundLeft` judges the newest foreground told; it is a fact apart from the committed focus, and each rule says which of the two it judges ([the state plan](../../porting/state.md)).
- `Foreground`: the newest foreground item applied, whole; the input desktop and the lock state; the plain object's facts. A foreground, desktop or lock change is a queued entry that writes it in turn; the abort cause `ForegroundLeft` judges the newest waiting foreground arrival.
- `Features`: one record per feature, each holding only that feature's state. A record that owns a request holds its ticket in the variant that awaits it ("Who owns a request"), and a record that keeps ids names them in its own state value.
- `Keys`: the line of key presses, as ruled in ADR 0003, "Keys and commands": strokes, arrivals, Alt and the toggle keys, and say-all's modifier carry-over (rule 8). It is the driver's own record, the queue's arrival bookkeeping for input, written out of turn as keys arrive and as a held stroke's 150 ms release fires, and when a job passes its key or lets it go (Dickson, 2026-12-04); a job reads it again after a wait. Each held stroke not yet passed holds its 150 ms `Due` there ("What Core may ask").
- `Settings`: the settings and the profile stack. The settings a read needs travel in its request. Speech values are not in it: the speech root owns them. The processes the harness ignores go to the listener's desktop follow's filters.
- Readiness is Core's decision (Claude, 2026-12-04): Core announces that it is ready, on the control plane, in the job that makes the last of three facts hold: its keyboard hook installed, the listener's desktop follow registered (its `Extra` first `Following`, moved by the wake that takes the first update's answer), and its first focus committed, each written in turn, so Core sees each in order. The supervisor decides only that a child it launched is ready, relayed as `Ready`. Reason: the focus is Core's fact, and no message tells the supervisor of it.

Requests outside the queue have no list of their own: each is a ticket in its owner's record.

The shell's own roots (the speech process, the audio thread, the hook thread, the GUI) follow the same rules, each with its own root. They are outside Core's protocol, but inside the ledger and the sealing check.

- The speech process is one root, with no shared locks (Dickson, 2026-12-03). It holds the speech settings ring and the per-profile speech values (rate, voice, the driver's own settings), and its output is one value naming the one current utterance.
- The hook's view of Core's held-key mode stays one lock-free load, a listed exception (`books/dev/src/explanation/design/key-holding.md`, "The hook").
- The hook defers a key only behind a key it actually holds, as today's key-holding design has it, mirrored unchanged (Dickson, 2026-12-04; [key holding](../../../books/dev/src/explanation/design/key-holding.md), "Keys behind a held key", ruled 2026-10-22 to 2026-11-19). Its decision machine keeps its own line of the places it held or deferred; every stroke Core sends carries its place in `dwExtraInfo`, and as that stroke comes back through the hook, the machine clears its line up to that place, so it learns that a stroke went from its own observation, in order. A key that is not itself held, with nothing in the machine's line, passes at once, whatever Core's thread is doing. The machine's line and `Keys` are two facts with one owner each: the places the hook swallowed and has not yet seen come back, judged only by the hook, and the strokes Core has yet to send, judged only by Core; they differ only while a sent stroke is on its way through Windows. A key Windows dropped is waited for only until a later one comes back, as today.

### The listener

- Root `ListenerRoot`:
  - `serve`.
  - `requests`: its follows, the desktop one with Core's filters among them, each `Following { number, filters, next_item }`, and its one-shot batches.
  - `apps: BTreeMap<Pid, ListenedApp>`.
  - `registration: Registration`, the desktop-wide handlers and hooks, as a job state on the registering worker.
  - `foreground: PendingForeground`: every MSAA tell behind a foreground not yet in front is held until `GetForegroundWindow` names it or `FOREGROUND_HOLD_US` passes, and the consoles' thread watch (ADR 0001). The `GetForegroundWindow` answer is a value the callback reads and stamps on the event, so the root makes no call (Claude, 2026-11-28).
- `ListenedApp`, one per process whose events the listener hears:
  - Its process's creation time. The shell holds the process's handle and waits on it.
  - `check: WorkerSlot` and `reading: WorkerSlot`, from its first UI Automation event.
  - `tokens: BTreeMap<Token, Kept>`, each with the position it was sent at.
  - `probes`: the probes its check worker began in the last half second, a cache of calls that judges nothing (ADR 0003). A probe's verdict is Core's fact, not the listener's: it rides on the tell the probe was made for, among its window facts, and that tell's job writes it into the `Application`'s backend cache in turn.
  - Its waiting events are merged before the calls for them are made, in the check worker's queue, and again while they wait for room in the window. What merges, and by what key, is the model's table beside the event kinds, which the readers and Core both read (Claude, 2026-12-04).
- The hang check on arrival stays in the callback: it reads `IsHungAppWindow` and stamps the answer on the `Transit` as a fact, and the root drops the event. On the check worker it would sit behind a job that may be stuck on the same hung application. The callback still makes no decision (Claude, 2026-11-28).
- The hung fact is three facts, each with one owner and one reader, none judged from another's copy: the window's state as an event arrives (stamped by the callback, judged by the listener's root for that event only); whether the window is in a stall, with the recovery set and the sound's once-per-stall mark, Core's own `Hung` in `Application`; and the shell's live check before a send, which becomes an input to Core. The callback and the shell read `IsHungAppWindow` at different times on purpose: each judges the moment it acts.
- The listener reports every event it drops for a hung window, each a hung-window tell, and keeps no mark of a report made; reports are merged by window, waiting at the listener as any tell is and in Core's queue by the tell's tag, so a burst from one hung window is one waiting entry, and Core alone judges when a stall begins and ends (Dickson, 2026-12-04): a report while `Hung` is `Responding` starts a stall and owes the sound; one while `Stalled` adds the window. Reason: a mark in the listener ended by nothing it could see left a second stall of the same window unreported once Core's half-second check had seen the first end.
- `WorkerSlot`, one enum: `Idle(gen) | Busy { gen, job, since } | Abandoned { gen, since, replacement }`. The cap of two abandoned reading threads per application is a count over this record.
- The process's exit is a completion from the waiter worker. It drops `ListenedApp` and tells Core `ProcessExited { pid }` on the desktop follow, after which nothing of that process is told. Its tokens' objects are released by `Release` jobs to their own workers, which end once their jobs are done; a token belongs to the process its event came from, whatever process its window is of. Core's requests for that process are answered `NotThere`.
- The listener walks a kept element's ancestors by plain calls ("What Core may ask").

### An outpost

- Root `OutpostRoot`:
  - `serve`.
  - `target`.
  - `elements: BTreeMap<NodeId, Element>`.
  - `requests: BTreeMap<RequestNumber, Request>`.
  - `workers: Workers`: the worker in charge, the registering worker, and from the browse phase a helper channel.
- `Element`:
  - `node` and `runtime_id`.
  - `backing: Backing`, which is `Worker { slot, arena_id } | Helper { helper_gen, id } | ObjectModel { source, id }`.
  - `window` and `route`.
  - whether and at which position it was sent to Core.
  - its text objects (nodes, anchors, last reads, kept selections), which the caret and selection features need from the first text build.
- `Request`: `Waiting { batch, watch } | Looking { watch } | Held { batch } | Following { node }`. `Held` is a batch at its `Barrier`. A batch that waits for a worker or runs at one, withdrawn or not, is in that worker's slot alone.
  - `opened` lists the standing requests a running batch has opened so far, each with its registration's state on the registering worker (asked, made, or removed). A batch's inner numbers are keyed to the batch in `requests`, so a `Cancel` naming an inner number before its step runs finds the batch.
  - `Withdrawn` is a batch cancelled while its job runs, for any reason but the foreground stop. Its completion applies nothing: it opens no standing request, sends a removal job to the registering worker for every registration in `opened` that was made, and sends no answer, since Core's ticket is already resolved. Its ids were never sent, so the release rules release them.
  - A `Cancel` reaching the outpost before an act step skips it and every later step, and jobs carry a `not_after` time, so a later key withdrawing a batch that clicks or selects stops the act.
  - An abandoned batch (the foreground stop) becomes `Withdrawn` with its worker `Abandoned`. The job may never complete, so the removal jobs for registrations already made in `opened` are sent at once, to the registering worker; the elements minted on the abandoned worker are lost with its arena.
  - A `Cancel` that crosses a `Final`: Core's `Cancel` of a batch always names the batch and every standing request opened inside it, so an outpost that already answered still ends the inner follow.
  - `Waiting` is the caret and terminal watches. A caret key's watch is asked after Core has sent the key, from the starting point its starting read minted ("What Core may ask"). The root drives one job per check with `WakeAt`: checks fall due about every 10 ms until `bound`, and a UI Automation event of the followed node within 60 ms brings the next check forward. A terminal watch uses the same state with its own bounds (5 ms to 100 ms in the console host, 10 ms to 300 ms in Windows Terminal). `Cancel` withdraws it between checks, since a running job cannot be interrupted (Claude, 2026-11-28).
  - A follow's items merge and wait for the window as the listener's do.
- The outpost reports each event it hears from a hung window of its application, as the listener reports the events it drops ("The listener"): merged per window, with no mark kept, Core alone judging the stall (Claude, 2026-12-04). It still tells every event it hears.
- Requests run in the order they arrive, with no class, because both kinds come from Core in the order Core decided. If a desktop run shows a tray walk delaying a key's read, a class on `Ask` is the fix, and that is Dickson's (Claude, 2026-11-28).
- Abandonment is a transition. On `Cancel` with the foreground-stop reason, the worker of a running request, or of one withdrawn while it ran, becomes `Abandoned`, a new worker generation starts, and the request ends. Each `Ping` answer carries the count of abandoned workers, each counted once, and too many ends the generation ("Liveness").
- A `Cancel` with any other reason does not abandon: the request ends at once in Core, the worker runs on as `Withdrawn`, and its completion is discarded as above. Core remembers the request with its window, and sends the foreground stop for it if the foreground then leaves that window, so that its call holds up no other window of the process.
- Elements whose arena is the abandoned worker are lost, since COM objects stay with the worker that got them (Dickson, 2026-11-28). Core's committed line then has unknown nodes, so the next focus walks to the top and the line join meets by runtime id at the windows above the hang, rather than by node, or it would say the window's title again. NVDA's speech after a hang recovers needs a capture first.

### The supervisor

- Root `Children: BTreeMap<RequestNumber, Child>`, one per `Serve`.
- `Child`: `role`; `stage`, which is `Held | Launching | Running { process, writer }`, `Held` while the old children of its kind still run ([the guardian](../guardian.md), section 7); and for an outpost, `target`.
- Spares are kept by the supervisor (Dickson, 2026-11-28). They are started unasked, so they are not `Children`: the root holds `spares: Vec<Spare>`, kept at two from the moment Core's own outpost is ready, each with its liveness probe and backoff, and the oldest goes first (ADR 0001, "Spare outposts", Dickson, 2026-10-16). A `Serve(Outpost(pid))` arriving while one waits moves that spare into `Children` under the request's number.
- Launches, waits and pipe I/O are jobs on workers. The supervisor launches a new outpost for a target only after the previous one for that target has been reaped.
- Each child's trace ring is in a section the supervisor created, so it outlives the child with no hand-off, and a dump takes the processes' common window ("The trace").

### Hosts

- An extension host's root holds a `Lane` per outpost served and per global module. Each lane holds `instance: InstanceSlot`, the instance being the Wasm store, held by the lane's worker as its arena.
- A synthesizer host's root is a pure command module.

## Core's queue and its async rules

Core's jobs are async functions run one at a time from its queue; the compiler splits them at each wait. Features wait only through `cx.ask` and Core's approved waits, tests drive whole jobs, and the driver's step-runner is one small module, so a later switch to explicit state machines stays cheap (Dickson, 2026-12-03). Two waits besides `cx.ask` are approved: "run what's pending", NVDA's nested event pump, and a wait for blocking work on Core's own side, the clipboard and slow shell calls (Dickson, 2026-12-03).

"Run what's pending" nests, as NVDA's pump does (Dickson, 2026-12-04): NVDA's `api.processPendingEvents` calls the pump inside the running script (`api.py` 381 to 396, `queueHandler.py` 61 to 69), so the events it runs finish, their own pumps included, before the script goes on. The paused job leaves the front onto a stack of paused jobs kept by the driver outside the waiting line; the entries waiting then run in order, each a front of its own, and nothing that arrives later does (Dickson, 2026-12-04). The pause begins a round (rule 7), and the paused job resumes before anything else once no waiting entry, the menu slot's included, is of the round. It holds no id of its own: a job paused inside the pump begins a later round, which holds whatever the outer one still waits for. NVDA's `flushQueue` takes the head `qsize() + 1` times (`queueHandler.py` 61 to 63), so it can also run one event that arrived meanwhile; not matching that is an approved difference ([focus parity](../../parity/focus-events.md#while-a-focus-is-pending)). No `arrive` or `foreground_changed` hook is run for the paused job. A pumped job that pumps pushes itself on the stack above, and resumes first. The queue keeps one front. Any record may change across this wait, since the jobs it runs write Core's records, so a job reads every fact after it; the world-change check (rule 4) catches a value carried across it.

The waits' call forms (Claude, 2026-12-03). Each is a method of `Cx` taking `&mut self`, so the borrow checker gives a job one wait at a time and it cannot join two:

```rust
impl Cx {
    async fn ask<B: Batch>(&mut self, stage: impl Into<Stage>, peer: Peer, batch: B) -> Result<B::Answer, Unanswered>;
    async fn run_pending(&mut self, stage: impl Into<Stage>);
    async fn blocking<W: Blocking>(&mut self, stage: impl Into<Stage>, work: W) -> Result<W::Done, Unanswered>;
}
enum Unanswered { Refused(Refusal), NotThere, NotResponding, Ended(EndReason) }   // the outcomes besides a result
```

- `run_pending` names its stage, for dumps, and declares no abort cause, since it holds no request. It returns once every entry that waited has ended, run or not, at once if none did. The job holds no obligation across it, checked as `Done` checks it, but may keep its held key, as NVDA's pass-through script does.
- `blocking` sends `work` as a shell step; Core's shell runs it on a worker off Core's thread through `Io` and answers it as a shell input, and the simulator's `Io` answers it from the world (its `clipboard` lines). It ends through one ticket, as `cx.ask` does, but its endings follow the work, since a worker cannot be stopped once it acts (Claude, 2026-12-04):
  - The work carries a `not_after`, Core's due for it, as an outpost's act steps do ("An outpost"). The worker checks it before acting; work not started by then is not done and answers `NotStarted`, which resolves the ticket `NotResponding`. So Core's due ends only work that has not begun, and Core never resolves the ticket by its own clock.
  - Once started, the wait ends only by the work's completion, so the job speaks the true result, as NVDA's synchronous `copyToClip` reports it (`api.py` 399 to 425). A stage of blocking work may declare only `ForegroundLeft`: a foreground change abandons the worker, as an outpost's foreground stop does, and resolves the ticket `NotResponding`; a completion after that is logged and dropped by its number.
  - Limit: work abandoned after it started may still land, so "Unable to copy" can be said of a copy that a hung clipboard owner later let through.

  `Blocking` is implemented by a closed list of work types in `machinery/` (`Clipboard::Read`, `Clipboard::Write(text)`, `Shell::Open(target)`, `Shell::ForegroundWindow`, `Shell::KeyState(key)`, `Shell::Hung(windows)`), each with its `Done` type, which carries the work's own failure; a new kind adds its `Io` implementation in the product and in the simulator.
- Reason: one ticket mechanism ends every wait, and NVDA's `api.processPendingEvents()` and `api.copyToClip()` each stay one line in their place.

```rust
/// NVDAObjects/IAccessible/__init__.py 2025 to 2040, event_alert
if cx.read(|core| core.queue.pending_focus()).await {
    cx.run_pending(Stage::Pump).await;
}
/// api.py 399, copyToClip
let copied = cx.blocking(Stage::Copy, Clipboard::Write(text)).await;
cx.apply(|core| core.say(match copied {
    Ok(Ok(())) => msg!("copied", "Copied to clipboard"),
    Ok(Err(_)) | Err(_) => msg!("copy-failed", "Unable to copy"),
})).await;
```

The rules:

1. Entries are async functions. The front entry alone may have an entry-owned request out; a record may own one too, as "Who owns a request" says.
2. Each wait names its stage: `cx.ask(Stage::Walk, peer, batch).await`, a variant of the feature's own `Stage` enum, in its folder (Claude, 2026-12-04). The enum declares, once, what aborts each stage's read in a `const fn aborted_by(self) -> &'static [AbortedBy]` ("Ending the front's request"), so one stage cannot carry two sets of causes, and `features.rs` wraps each feature's enum in Core's `Stage`. Dumps show each entry's stage, the request out and the answers so far, and decision logs carry the stage. A job that asks again after its read was aborted is judged afresh. No count bounds it: a job that never waits is an infinite loop, which the guardian's restart of a stuck Core covers (Dickson, 2026-12-04).
3. Fact types are `!Send`, and entry futures must be `Send`, so holding a fact across a wait fails to compile.
   - Every fact type carries a `NotSend` marker, a zero-sized `PhantomData<*const ()>`. The queue stores `Pin<Box<dyn Future<Output = Ended> + Send>>`.
   - `Cx` is `Send` and holds only the entry's id. Core's state is reached only through `cx.read(|core| ...)` and `cx.apply(|core| ...)`, closures whose result must be `Send`. Each is an await point: the closure goes to the driver, which runs it with Core's context passed explicitly as `&mut`, between polls, and resumes the entry with the result. The closure never sees `cx`, so a nested access is a borrow-checker error, not a run-time panic. There is no thread-local and no `scoped-tls` (Dickson, 2026-11-28).
   - The closures' arguments (Claude, 2026-12-03). `cx.read` passes `&Core`, which can neither speak nor queue. `cx.apply` passes `&mut Turn<'_>`, the driver's in-turn context, which dereferences to `Core` and adds `say(speech) -> UtteranceId` and `say_for(key, speech)`, `push(job)`, `now() -> Instant`, `due_in(delay, key) -> Due`, `call(peer, batch, key, ends) -> Call<A>` ("Who owns a request"), `name(idref)`, which moves an id the job holds into a record, `hold(named)`, which holds a record's id for the job (Claude, 2026-12-04), `tell(monitor, input)` ("Core's state") and `pass(held)`, which gives a held key to the driver's key line when the closure returns, its strokes' `SendInput` emitted before any later effect of the step ("What Core may ask"). The driver stamps each `Say` with the entry's fence and, when the closure returns, places each pushed job in push order through its `arrive`. A record's transition neither speaks nor pushes: it returns the `Job` it wants queued, the `#[must_use]` enum of `features.rs`, and the code that called it pushes it, so only `Turn` and a monitor's handler emit. Reason: the effects stay with the driver, which owns the fence and the placement, and a read cannot emit, by its type.

     ```rust
     /// globalCommands.py 147 to 166, toggleBooleanValue, as script_toggleReportLinkType calls it
     cx.apply(|core| {
         let on = core.settings.toggle(Setting::ReportLinkType);
         core.say(if on { msg!("link-type-on", "Report link type on") } else { msg!("link-type-off", "Report link type off") })
     }).await;
     ```
   - Entry types (a parsed tell, a walked route, a focus read) are `Send` and not `Clone`. They hold reader ids only as `IdRef`s. When one is committed it moves into a fact record and cannot be copied back out.
   - The rule's reach: the closure's borrow already stops a reference to Core crossing a wait, and the `NotSend` marker stops an owned clone of a whole record. A plain value, such as a `bool` or a `Pid` read before a wait and used after it, passes; queue first makes that harmless for every record but a monitor across `cx.ask` and `cx.blocking` ("Core's state"), and rule 4 catches it for a monitor's state and across "run what's pending".
4. The simulator's world-change check catches values carried across a wait (Claude, 2026-12-03).
   - Under `cfg(feature = "sim")`, each `cx.read` a job makes is logged in the job's read set with its call site and its result; read results are `PartialEq` under `sim` only.
   - At each wait, the simulator changes the world in a way the application model allows: the focus moves, the element is destroyed, or the foreground changes. A monitor changes as its inputs say, and "run what's pending" runs the jobs it lets through.
   - At every "run what's pending", the simulator also queues, before the pause takes effect, a job that changes each fact the paused job read before it, so a value carried across the pump is caught on every run, not only on a seed that happens to queue one (Claude, 2026-12-04).
   - At each decision, which is an apply, an ask or blocking work (Claude, 2026-12-04), the simulator runs each read the job made before its latest wait again, against Core's current state, and compares the results. The queue's waiting line counts as empty for this (Claude, 2026-12-04), since what a job reads of it says only whether to run what is pending, which empties it. A read whose result changed, and which the job did not make again after the wait, is a violation; reads of the entry's own data or of what the request sent are not logged.
   - Nothing is kept by hand: there are no per-accessor versions to bump, so no transition can blind the check by forgetting one.
   - A violation names the read's call site, the stage and the decision.
5. Every wait ends through its request's single ending. `cx.ask` resolves only from its ticket, which resolves exactly once, by one of four endings:
   - the peer's answer;
   - Core's `Cancel`: the due time, the driver's half-second check finding the request's window hung, or an abort cause (the foreground stop among them, as `ForegroundLeft`), each resolving the ticket at once in Core, the peer's later answer then dropped as late;
   - the peer's end;
   - the shell's refusal to send: the shell checks `IsHungAppWindow`, after mapping a ghost to the window it stands for, before it sends a request, and a refusal comes back as a `RefusedHung` input in the same step's effects, which resolves the ticket `NotResponding` and never reaches the peer. The check is the shell's by ADR 0003's ruling, which has Core's shell check before a request is sent and the outpost make no check of its own before a call ("A frozen window", Dickson, 2026-11-13 and 2026-11-21), so the refusal is an input Core sees in order with the rest; its placement is a ruling, not a saving. A follow's registration is not checked, since its bound is `Open` and the registering worker absorbs the wait ("What each ask means", Claude, 2026-12-04).

   Dropping the ticket answers `Ended`. There is no other path, so no paused function outlives its entry.
6. Checkpoints are the entry's start plus the inputs since. Replay rebuilds a paused entry by running it again from that state with the recorded answers. A dump's window always starts at the oldest unfinished entry's checkpoint, which bounds the problem of replaying a paused entry to the size of the recorder's ring.
7. The queue has general hooks only. Each entry kind implements one trait:

   ```rust
   trait Entry: Send {
       fn tag(&self) -> Option<Tag>;                         // Command, Focus, MouseMove
       fn policy(&self) -> Policy;                           // KeepAll, the default, or SupersedeQueued
       fn arrive(&self, q: &QueueView) -> Arrival;           // Join(Place), Drop(reason)
       fn foreground_changed(&self, f: &ForegroundView) -> Stay;  // Stay or End(reason): the judgement only
       async fn run(self, cx: Cx) -> Ended;
   }
   ```

   There are three hooks, `arrive`, `foreground_changed` and `run`, the job's tag and policy, and what aborts each stage's read (Dickson, 2026-12-04):
   - A job's tag says what it is to the jobs around it. It is read from the job, never a copy stored beside it. The policy `SupersedeQueued` replaces every queued job with the same tag that is not of the current round; `KeepAll` keeps them. A running job is never removed: its read is aborted and it finishes. This is the one way to replace a waiting job; `arrive` keeps the drops and the placement.
   - Rounds, as NVDA's (Dickson, 2026-12-04). NVDA merges duplicates only among the events its limiter is still collecting, the newest going to the back, and replaces nothing once it is in the event queue (`IAccessibleHandler/orderedWinEventLimiter.py` 43 to 128; `core.py` 1025 to 1027; `queueHandler.py` 61 to 69).
     - The queue keeps one fact, the last id of the current round. A superseding job replaces only jobs past it, and takes its own id, at the back.
     - A round begins when the next entry to start is past the current one, and when a job runs what's pending, as `api.processPendingEvents` flushes the limiter (`api.py` 381 to 396). Its last id is the last one given at that moment.
     - So a steady stream of replacements never keeps a queued job from running, and nothing replaces what a pump waits for.
   - `arrive` is judged first, so a job it drops replaces none. A replaced job is logged and dropped (Claude, 2026-12-04).
   - The cap on focuses keeps the newest four, as NVDA's limiter does as it flushes (`orderedWinEventLimiter.py` 115), so it is judged not by `arrive`, which can drop only the newcomer, but by the older focus's own job: at its turn it ends unread when `FOCUS_CAP` newer focuses of its round are queued (Claude, 2026-12-04).
   - Two tags are built with the limiter: a focus's carries its element, so that a newer focus of the element replaces an older one while any focus still aborts, and a change's carries its element and kind.
   - A job that ends without running is logged and dropped, with no hook of its own (Dickson, 2026-12-04). Dropping it lets go of what it owns, so a held key is sent ("What Core may ask"), and it writes no record of Core's.
   - `foreground_changed` is judged by the driver at a foreground tell's arrival, out of turn, for each waiting entry, against that newest foreground told alone, which is all `ForegroundView` carries.
   - A waiting entry that names an ended peer generation's ids is ended, except a wake, which is never ended ("Core's state"). When a peer's generation ends, the driver ends each waiting entry naming one of its ids, before any of them can reach the front. Because ids carry their generation, a new listener can never resolve an old listener's token to another element.
   - The readers' endings, re-takes, starts and recoveries are the driver's `PeerEnded` entry and the peer and `Application` records' transitions, in turn, that push entries; say-all's joining is the say-all record's wake at a speech mark; ticks are a `Due` in the record that owns the timer; and the driver stamps each `Say` with its entry's fence, which is the entry's own data.

   `QueueView`'s reads (Claude, 2026-12-03): `arrive` sees the waiting line, the front view and NVDA's last queued focus, and nothing else of Core. `QueueView` borrows `Queue`, whose arrival bookkeeping keeps NVDA's last queued focus, written by the driver as each focus tell arrives, as NVDA writes it at queueing (`eventHandler.py` 173 to 183); it outlives its entry, since the cap's exemption judges it at placement (`IAccessibleHandler/__init__.py` 1025 to 1035), after the focus has run and committed (Claude, 2026-12-04).

   ```rust
   impl QueueView<'_> {
       fn waiting(&self) -> impl DoubleEndedIterator<Item = (&Place, &Job)>;           // arrived entries, oldest first
       fn round(&self) -> impl DoubleEndedIterator<Item = (&Place, &Job)>;             // those of the current round, built with the limiter
       fn menu(&self) -> Option<(&Place, &Job)>;                                      // the menu slot's entry
       fn front(&self) -> &FrontView;
       fn last_queued_focus(&self) -> LastQueuedFocus<'_>;  // the queue's arrival bookkeeping: the newest focus told
   }
   ```

   The caps are `Queue`'s constants (`FOCUS_CAP`, `THREAD_CAP`, `PUMP_WINDOW_US`). A count against a cap and the place to join are each an iterator expression over `waiting()`, and a predicate that both an `arrive` and an abort cause use is one function taking `&QueueView`, which `core.queue_view()` also gives a job; `last_queued_focus` is that one function for every rule that judges NVDA's last queued focus, the cap's exemption and the duplicate test among them. A paused job is not listed, as NVDA's running script is not in its queue. Reason: `Queue` stays the line's one representation, read through a borrow, with no count or slot kept beside it.

   ```rust
   /// mouseHandler.py 109 and 277: the newest move of those past the round
   const fn tag(&self) -> Option<Tag> { Some(Tag::MouseMove) }
   const fn policy(&self) -> Policy { Policy::SupersedeQueued }
   ```

   NVDA's pump acts on the latest position (`mouseHandler.py` 277 to 282), and one move of the round and one past it can be queued at once. So at its turn a move's job takes the position of the newest move queued, read through `core.queue_view()`, or its own when none is, and ends when the mouse's record says that position was reported already (Claude, 2026-12-04).
8. A fact may be stamped on an entry at arrival only when the rule it feeds is judged at arrival, in NVDA or by a ruling; every other fact is read live when it is judged. The stamps, each with its source:
   - the key fence (the newest key number), ruled in ADR 0003, "Keys and commands": speech is cut against the keys pressed before the event;
   - Alt down at arrival, for the switcher's rules, which judge the event against the keyboard state when it came;
   - the background setting at arrival, since NVDA's `shouldAcceptEvent` takes it on UI Automation's thread as the event arrives (`eventHandler.py` 445 to 599);
   - whether the element is on the focus line as it arrives, for stale changes after a report of the focus;
   - at a key's arrival, what NVDA's `executeGesture` judges on the hook thread (`keyboardHandler.py` 312; `inputCore.py` 564 to 581): the script the key resolves to, as the map version the hook resolved it under; the sleep mode the hook applied from Core's published view; and whether say-all was running, computed by the driver from the say-all record with the modifier carry-over in the key line, as NVDA's `wasInSayAll` and `lastModifierWasInSayAll`, so a caret key's `willSayAllResume` (`scriptHandler.py` 256 to 261) judges say-all as it was at the press, not after the key's own cut stopped it ([the flow idioms](../../porting/idioms-flow.md#hook-thread-read-of-main-thread-state-at-the-press)).

   Not stamped, and judged live at placement, as NVDA does: the cap's exemption, which NVDA computes from `lastQueuedFocusObject` at the pump (`IAccessibleHandler/__init__.py` 1025 to 1035) and `arrive` reads as `QueueView::last_queued_focus`, and the entry's place. A stamp is a value, never an id, so it names nothing the held view must keep. The world-change check treats a stamp as a read at arrival, changes the stamped fact between arrival and the decision, and the comparison with NVDA, which judges at its own point, decides whether the stamp was allowed (Claude, 2026-11-28).
9. Obligations as types, for the known cross-record pairs only (Dickson, 2026-11-28). Where a first transition must be followed by a second in another record (the list is closed; a held key passed to a terminal, the one pair found, needs no token, since the driver tells the terminal of every key it sends), the first returns an obligation token, a `#[must_use]` value neither `Clone` nor `Copy`, and only the second consumes it. An entry can return `Done` only with no obligation held, so a two-step change cannot stop after its first step, an early `?` included. The tokens sit in the entry's ids record beside its ids.
10. What a job carries across a wait is not sealed to a list of carriable types (Dickson, 2026-12-03): queue first removes the one harmful case found, a record edited out of turn under a waiting job, and the world-change check covers the monitors and "run what's pending".

Core's thread runs `Core::step(input, now) -> Effects`. An input is an `Answer` tagged with its peer (the speech process's included, on its `Listen` request), a key, a shell input, or a due time. Shell inputs are the hang check's answers (`RefusedHung`, `HangCheck`) and the completions of the work `cx.blocking` sends. `HangCheck` is the driver's alone: every half second while a request is out, the driver has the shell check the request's window (`CheckHung`), and a hung one ends the request (rule 5), because a wake would wait behind the very front whose request is stuck (ADR 0003, "A frozen window"). The recovery set's half-second check is the `Due` in the `Application`'s `Hung`, whose wake job asks `cx.blocking(Shell::Hung(windows))` in turn (Claude, 2026-12-04). A live read Core needs at a time, such as the menu check's read of the window in front 50 ms after a menu ends, or a lock key's state 30 ms after its press, is an ordinary `Due` in the record that owns it, whose wake job reads with `cx.blocking(Shell::ForegroundWindow)` or `Shell::KeyState(key)` in turn, as `core.callLater` reads when its callback runs (Claude, 2026-12-04). The effects are `Send(peer, ToPeer)`, `Say(utterance)`, `WakeAt(time)`, `Log(decision)` and the shell steps, including `CheckHung` and the work `cx.blocking` sends, whose completions return as shell inputs. One shell-step function, shared by the product, mockapp's harness and the simulator, applies them through an `Io` trait; the simulator's `Io` answers the hang check from the world's `window.hung`.

### Input handled out of turn

(Dickson, 2026-12-04) ADR 0003's "handled at once" becomes "taken at once, applied in turn". Every input is taken in the step it arrives: a tell or key becomes an entry, a record's answer or due becomes a wake, and the driver resolves tickets, judges abort causes, ends peer generations and releases the keys behind a sent stroke at once, on its own records. Core's records change only in turn, as NVDA's state changes only in its queue:

- A key's speech cut is a queued job (NVDA `inputCore.py` 594 to 603), and say-all stops inside it (Dickson, 2026-12-03).
- A desktop switch becomes a queued focus, and it ends the running job's wait through the existing `Focus` abort cause, with no new hook (Dickson, 2026-12-03).
- A foreground change, a lock change, a reader's start or end, a window's destruction, a speech mark and an utterance's ending are each an entry or a wake, applied in turn.
- The two monitors ("Core's state") are the exception, each by its ruling.

### Who owns a request

A request is owned by what asked it, for as long as it is pending: a job's ask by the running job, in the stage that awaits it; a record's ask by the variant of that record that awaits it (Dickson, 2026-12-03). This is the one statement of the rule; the porting guide and the state plan point here. The request's lifecycle (the ask, the ticket and its endings) is Core's one shared mechanism, in `machinery/`, and no feature writes its own (Claude, 2026-12-03).

The records that ask in the planned phases, each with the ruling that keeps its read out of the front's turn:

| Owner record | Requests | Ruling |
|---|---|---|
| The terminal monitor, a record of `Core`'s | output reads, baseline reads, and the focused terminal's `Follow` | "Core alone keeps 'told, not yet read'" (Dickson, 2026-11-16); "Core asks one read at once, outside its event queue" (`docs/parity/terminals.md`) |
| The shell list, in `Features` | the walk, the position and the click; the items the walk found are this record's, and the GUI's `shell_list` holds only the dialog's own state, its window and the row chosen, which the GUI thread tells Core as an input when the user chooses (Claude, 2026-12-04) | the walk is not stopped by a foreground change while the list dialog closes (`docs/parity/system.md`, "The system tray and taskbar list") |
| `Versions`' committed focus | its `Follow`, opened by the commit and ended by the next ("What each ask means") | following the committed focus has one form (Dickson, 2026-12-04) |
| An extension instance, in `Application`, a monitor | its calls ([extensions-design.md](extensions-design.md)) | the extensions phase |

A classic progress bar asks nothing outside the queue: its value change is a tell queued like any other, and its job reads the bar at its turn with `cx.ask`, as NVDA's `ProgressBar.event_valueChange` reads the value inside the event's handler (`NVDAObjects/behaviors.py` 44 to 85). The bar's record keeps only the percentages last reported. (Dickson, 2026-12-04, reversing his ruling of 2026-11-21 that sent the read outside the queue so no key waits behind it, since no measurement showed a key waiting.)

How a record owns a request:

- The variant that awaits the request holds its ticket, for example the shell list's `Walking(Call<Items>)`. Leaving the variant drops the ticket. Dropping a ticket sends its number on a channel the driver owns, on Core's own thread; at the end of the step the driver sends the request's `Cancel` and resolves its `Out` half, so the drop answers the request with no code in the feature, and a ticket whose request has already ended is ignored. An owner's end drops its tickets in the same step.
- A record asks with `core.call(peer, batch, key, ends) -> Call<A>`, in turn or in a monitor's handler (Claude, 2026-12-04). `key` is the record's `RecordKey`, whose variants carry only addresses (`Pid`, `RuntimeId`, `HostId`, `WindowHandle` and a feature's own key types), never a copy of a fact; the `Out` record keeps it, so the peer's end still hands back every request. `ends` is `Ends::Never` or `Ends::ForegroundLeft`, kept on the ticket, so the driver judges a record request's foreground stop with no access to the record.
- A record request stuck in a hung call declares `Ends::ForegroundLeft`, as the terminal's read on a hung console does, so a foreground change cancels it with the foreground-stop reason; the outpost abandons the worker, not the request, the request becomes `Withdrawn` at the outpost, and its ticket is resolved `NotResponding` (Dickson, 2026-11-28).
- The answer reaches the record in turn: the driver resolves the ticket, removing its `Out` half, and queues the record's wake carrying the outcome ("Core's state"), whose job takes the outcome when the variant still holds that request's ticket, `call.take(wake)`, and moves the record on, speaking or asking as NVDA's code does there. A monitor's answer goes to its handler instead, out of turn.

  ```rust
  /// the shell list's wake: its walk answered
  async fn wake(mut cx: Cx, wake: Wake) -> Ended {
      let items = cx.apply(|core| core.shell_list.walk_answered(wake)).await;   // Walking(call) whose call.take(wake) is Some -> Listed, handing back the outcome; anything else, None
      let Some(Ok(items)) = items else { return Ended::Done };
      show_list(&mut cx, items).await
  }
  ```
- Its ids: kept while the owner record names them, as the held view computes.
- Its single ending: the answer, Core's cancel (the variant left, or `ForegroundLeft`), the peer's end (answered `Ended` to the record through its wake), or the shell's hang refusal. A record dropped with its owner drops its tickets, and their requests are already ended with the peer.
- Its relation to the front entry: a wake is an entry like any other, so it runs after the front ends, and a monitor's handler sees only a front view, never the front's records. An output read answered while a review press is the running entry lands after the press (`docs/parity/terminals.md`, "The review cursor while output is written", Dickson, 2026-11-28): the monitor's handler reads the front view's kind and stage and queues the speech after the press, and the press, after its own wait, reads the model again through `cx.read`.
- A record request has no checkpoint of its own; its record is in the dump's snapshot, and the terminal models stay serialisable behind their `Arc` (Dickson, 2026-10-26).
- The control plane's reads (Claude, 2026-12-04): Core's state for control protocol version 5 (`FocusReport`, the stream of executed entries and of dropped, merged, given-up and refused tells, the idle report) is a read-only snapshot taken between two steps, from `Process::dump` and the decision log's `Log` effects, so Core has one producer for the trace, the comparison and the control plane. The tree dump is a request a shell record owns; its answer writes no record of Core's and is handed to the shell in the step it arrives, outside the event queue as version 5 requires.

### Ending the front's request

(Dickson, 2026-11-28 and 2026-12-04) A read's stage declares what aborts it, `aborted_by`, one list of two kinds: a tag, which holds while a job with it is queued, and a fact.

An abort cause is a condition over Core's state, not an event. NVDA's caret watch checks at every poll whether a script is waiting and whether a focus is pending (`nvda/source/editableText.py` 94 and 97); an edge would miss the key that arrived while the caret key still waited behind a focus.

- The causes, each a predicate:
  - `Command`: a job tagged `Command` is queued. The jobs that carry the tag are the ones NVDA's `isScriptWaiting` would count: a command, or a key other than a modifier while a script that sends its own key (a caret key, an intercepted command in NVDA's terms) is running or waiting, which NVDA queues with a sending script to keep its order (`scriptHandler.py` 230 to 253 and 333 to 334; `inputCore.py` 629 to 630 and 642 to 646; [text parity](../../parity/text.md)). So a typed key behind a caret key counts, and a modifier alone never does.
  - `Focus`: a job tagged `Focus` is queued, which a focus that counts as pending carries and an unconfirmed MSAA focus does not.
  - `Committed`: `Versions` has committed a focus newer than the front's. Only the running job writes `Versions`, so this can hold only when a stage asks after "run what's pending", and it is judged only then.
  - `ForegroundLeft`: the window the request names is outside the tree and owner chain of the newest foreground window told, waiting or applied, ADR 0003's foreground stop ("A frozen window"). The facts come with the messages that name a window, each read with calls to Windows only (Claude, 2026-12-04): every tell carries its window's root window among the window facts the acceptance test reads, an answer that names a window carries its root the same way, and a node Core mints keeps that root with its window, so a request's window and root are Core's own data; a foreground tell also carries the foreground window's owner chain. The request's window is inside when its root is the foreground window or a window in that owner chain. Its `Cancel` carries the foreground-stop reason, so the outpost abandons the worker. A wait that a foreground change must not end does not declare it: an entry accepted by something other than the foreground relation (a toast, a help balloon, a tooltip, an MSAA alert accepted as topmost, a desktop-window event) and the shell list's walk while its dialog closes. That is the whole of the stop's exemption, with no hook (Dickson, 2026-12-03).
- The driver evaluates the front's declared causes when the stage asks, and again at the end of every step while that stage waits. A cause that holds when the stage asks resolves the front's ticket `Ended(Aborted(cause))` unsent: no `Ask` and no `Cancel` go out, so no reader starts work that would be abandoned at once; the wait ends at once, as NVDA's first poll would end it. A cause that comes to hold while the stage waits ends the wait: Core sends `Cancel(reason)` and resolves the ticket `Ended(Aborted(cause))` in the same step.
- The running job is never removed: its `run` continues with that outcome and decides, for example passing the held key silently or speaking the unit it has.
- Only the front's request is ended through its ticket by a cause; a record request is ended by a cause only where its `call` declared `Ends::ForegroundLeft`. The cost is the declared predicates evaluated once per step while such a stage or ticket waits, reads of the queue and the driver's tickets with no call or wake.
- Users of it: caret keys (the editable-text feature's `Stage::Start` and `Stage::Watch`, its starting read and its watch, each aborted by `Command` and `Focus`), the confirmation of an unconfirmed MSAA focus, Enter, Backspace and Delete in a text field, a desktop switch's queued focus, and every read of an application that may hang, through `ForegroundLeft`.

## Reader reducers and workers

The same shape in the listener, each outpost, the supervisor and the hosts:

- One root reducer, `step(&mut self, input) -> Effects`, with no I/O. Its inputs are a message from Core, a completion, a callback event, and a due time.
- Its effects: `Send(Answer)`; `Job { slot, gen, job }`; `Start(slot)`, `Abandon(slot)` and `Release { slot, ids }`; `WakeAt`; `Log`.
- A worker loops: it takes a job, runs it with the `Platform` trait, and posts `Completed { slot, gen, job, result }`. A completion whose `gen` is not the slot's current one is dropped and logged.
- A hung call is a job that never completes. Only a transition ends it: abandonment on Core's `Cancel`, the process's exit, or the peer's own end.
- The job runners are the step executor (`Read`, `Ancestors`, `Find` and the rest). They live in the GPL-tier logic crates, generic over `Platform`, so the simulator runs the same executor code against the world. The Windows crates implement `Platform` over `verbatim-uia`, `verbatim-ia2` and `verbatim-win32`.
- `Platform` is cut at the level of UI Automation's and MSAA's own calls: cached and current reads, plain and ignore-default, tree walkers by view, conditions, compare, focused element, element from handle, event registration, and the window functions. It also carries the edit control's messages (`EM_*`, `WM_GETTEXT`), the tree view's `TVM_*` messages and Uniscribe's `ScriptBreak` (Claude, 2026-11-28). The world server implements the same semantics the NVDA stand-ins implement, and the conformance test holds both to it.
- Remote operations: `verbatim-uia-rops` is Windows-specific, so `Platform` is cut above the programs, at the batch segment: the executor hands each run of fusable steps to `Platform::run_segment` (Claude, 2026-11-28). The Windows `Platform` runs it through `verbatim-uia-rops`' generator as programs, wherever a program can do the read; the simulator's `Platform` runs the same segment by ordinary calls, all served at one simulated instant, as one program would read ("Remote operations in the replay"). There is no interpreter of the instructions in the world server (Dickson, 2026-11-28).
- Callbacks: a UI Automation or WinEvent callback is an I/O source. It makes no decision and keeps no record. It posts the event with the element in a `Transit` box to the root, which forwards the box to the application's check worker, which takes it into its arena; a `Transit` cannot be released except by a worker. The cost is one more thread hop per event, about two more wakes (estimate). The listener's background-event backlog measurement (ADR 0003) is repeated first, and the callback posts straight to the check worker only if that measurement misses its budget (Dickson, 2026-11-28).

## The simulator

### Its interface to each process's logic

- Each process's logic is a value implementing `Process`. Core's driver implements it around its async entries.

  ```rust
  trait Process {
      type Input; type Effect; type Dump;
      fn step(&mut self, input: Self::Input, now: Time) -> Vec<Self::Effect>;
      fn next_due(&self) -> Option<Time>;
      fn dump(&self) -> Self::Dump;          // records, stages, open requests, the last held view per reader
  }
  ```

- The simulator owns everything else: the clock; one first-in, first-out queue per pipe, and the order across pipes; each worker slot's pending job and when it completes; process starts and ends; the world server; and a speech sink.
- The shell-step function's `Io` trait has one production implementation and one simulator implementation, so the shells run unchanged. The code outside every simulation is the calls themselves: COM, UI Automation, hooks, pipe I/O, audio and engines.
- Extension hosts are peers in it like any other, their guests run for real in Wasmtime with time and randomness served by the simulator, and Wasmtime's NaN canonicalisation is on in every build, so a trace replays on another architecture.

### Seeds

- A run is named by the world (a recorded file, or a generator and its seed), the schedule seed, the fault profile and the commit.
- Each component draws from its own random stream, so a change in one stream does not reshuffle the others.
- Every choice is recorded in a choice list. A failing run is shrunk by deleting and lowering choices, and the shrunk list is saved with the commit as a regression case.

### Fault kinds

- Message timing: delivery delay, and the order between pipes, each pipe kept in order.
- Job timing: fast, slow past the request's due time, never (a hung call), and late after abandonment.
- Process ends at any step: an outpost, the listener, a host or the supervisor's child, including before `Ready` and during a batch.
- An application exits at any step. A process id is reused by a new application after an exit.
- World events, from the application model: an element gone between two calls; a focus event late, repeated, or from a second runtime identity; a reused runtime id; a window that hangs; floods at measured rates.
- Timers falling due together.
- The world-change check of Core's async rule 4.
- Interleaving: an application's events arrive on both sides of the answers Core awaits, such as terminal output during a review press, because a call may itself raise one (Claude, 2026-12-04).

### Invariants, checked every run

- A batch cancelled while it runs, or answered after Core let go of it, leaves no standing request, registration or unsent id at its reader once the world is quiet.
- Every request has exactly one ending, whether an entry or a record owns it. At the end of a run, no `Out` record outlives its peer or its owner, and no request ended twice.
- Every utterance Core sent has exactly one `Ended` from the speech process, spoken or dropped, so at the end of a run no driver route and no record's map names an utterance (Claude, 2026-12-04).
- An abort cause ends only a stage or record variant that declares it, and a record's request only by `ForegroundLeft`.
- An id named in an `Ask` is one Core's records name. No `NotThere` answers an id Core's records name, unless the world removed the element or the id was lost with an abandoned worker.
- With the world quiet and a message sent, every reader's element count equals the ids in the last held view plus those sent after its `handled` position, less the elements marked `Lost`, so nothing leaks. A long generated world also asserts that every reader's element count stays under a fixed figure.
- COM releases happen only in `Release` jobs. Structurally there is no other path, and the simulator counts them.
- No completion from an old worker generation is applied.
- A `WakeAt` with nothing due is a violation: every `WakeAt` acts when it falls due. (A `Wake` entry that finds its variant left is valid.)
- With an `Ack` sent once Core has stepped a reader's whole window beyond the `handled` it last sent, no reader waits on its window forever.
- Determinism: the same seed gives the same choice list and the same decision log.
- Liveness: with no hung call the queue drains, and with one the front entry ends at its due time. The one exception is blocking work on Core's side that has started, which ends only at its completion or a foreground change (`cx.blocking`), so a hung clipboard owner holds the queue until the foreground moves, as NVDA's synchronous copy freezes it (Claude, 2026-12-04).
- The world-change check's rule about reads made before a wait.
- Speech and decisions match the recording's snapshot.

## Verification, end to end

### Scenarios and recordings

(Dickson, 2026-12-03)

- Each scenario is one file that drives NVDA's two recording runs, each with world capture, and the live end-to-end run, with video, as separate runs. Its format, the recording's markers, named fixtures and the files it produces are in [scenarios.md](scenarios.md) (Claude, 2026-12-03).
- Only one screen reader runs at a time: Verbatim is not running while NVDA records, and NVDA is not running while Verbatim runs live. The recorder runs beside NVDA as a recording-only process, with no Core, no speech and no keyboard hook, and is not a screen reader. NVDA's recordings are made twice, always, to learn their noise. NVDA is never recorded on a terminal flood scenario, since a flood crashes it.
- One recording serves both screen readers: the recorder captures the world in both of NVDA's runs, and Verbatim is replayed headless over both worlds, each world with its own exact snapshot, compared with NVDA's run of that world, since the application can behave differently between NVDA's two runs (Claude, 2026-12-04). Verbatim has no recording run of its own. A world captured in Verbatim's live run, which has capture on, is used only for steps where Verbatim still misses after the capture widens, for behaviour NVDA lacks, and for every live run's honesty check (below). Only this machine can run NVDA, so a batch's NVDA runs are made first, serially, on the desktop, and all headless work (porting, replay, the simulator, unit tests) runs concurrently with them and after them.
- A recording is the whole run, setup included. Speech is compared from the first step of the scenario's body, marked in the recording. A step ends on the application's state plus the screen reader's speech having settled, and the end is saved as a marker. Settling is judged from the reader's own report that it handled the step, with any settle time measured, never a guessed timer ([scenarios.md](scenarios.md), "How a step ends") (Claude, 2026-12-04). Common setups are named fixtures. Startup speech is asserted once, by a dedicated startup and exit scenario.
- Each recording stores Verbatim's own expected speech (its snapshot) beside live NVDA's speech. CI checks Verbatim against its snapshot exactly. Each difference between the snapshot and NVDA's speech is explained by a parity ledger entry. NVDA's speech is a reference, never Verbatim's expectation.
- A live run passes two checks (Dickson, 2026-12-04):
  - Honesty: the replay of the run's own captured world must equal the live speech exactly. The one exception is speech the testing standard's three owner-approved exceptions leave to Verbatim's own timing, compared under `live.txt`'s allowances ([scenarios.md](scenarios.md), "The speech files"). A difference is a defect in the world server, the reaction model or the capture, or a timing between Verbatim's processes the replay does not reproduce, investigated from the run's traces to its root cause and fixed, or made a generated-world rule citing the run, before anything else; it is never rerun on chance (Claude, 2026-12-03).
  - A known world: the captured world, compared step by step by its events and its answers with timing ignored, must match one of the scenario's known worlds (NVDA's two, `world-verbatim.jsonl` and each variant), whose snapshot CI already holds the replay to. The two checks together make the live speech that snapshot's.
- A new world fails the run and goes to triage. It is first checked against `books/dev/src/reference/uia-bugs.md`: a differing fact that matches an entry's signature, such as a window read through its MSAA proxy after a probe answered "no" in about 3 s, is that known fault, handled as the entry says and never kept as a variant (Claude, 2026-12-04). Any other new world (another window, a late event, a changed property) becomes a variant recording of the scenario, replayed headless with its own reviewed snapshot; drift is re-recorded.
- A run that failed in its setup (an application that did not start, a window that never appeared) is reported apart, as the harness's failure, and fixed there.
- The detail only NVDA needs is captured behind a setting passed to Verbatim, always on in development and on the runner.
- Headless NVDA runs when a recording or the harness changes, and for generated worlds, timing outcomes and settings sweeps. A recording is checked against live NVDA's logged calls, including those its native in-process code makes.
- Generated worlds follow four rules: cited evidence, measured timing, failures count only when reproduced live, headless NVDA judges. Further investment depends on how many real bugs they find.
- NVDA is a scaffold: an area's NVDA recordings come down once Verbatim implements all of NVDA's functionality in that area, from the port list. No drift job.
- An application counts as supported only once it has live end-to-end scenarios.
- Every scenario runs live on every push, kept affordable by keeping recordings and scenarios short.
- Local end-to-end runs are made only for changes to the shells, the hook, audio, the GUI, timing, threads and event subscriptions (a change to CLAUDE.md, to be made with the rewrite).
- An item's local checks replay only the recordings its change touches: its folder's, and those of any behaviour whose code it edits. The full corpus replays on GitHub (Claude, 2026-12-03).
- mockapp's tests that drive Core are removed area by area, once that area's recordings pass and the matrix covers its calls.
- Every synthesizer passes one contract suite. WASAPI is tested on this machine with loopback capture. There is one local audible scenario family.
- `cargo xtask nvda compare` is superseded by recording with live NVDA. When that lands, CLAUDE.md's "Evidence" line on compare mode becomes: "NVDA's speech is a reference, never Verbatim's expectation: each recording stores live NVDA's speech beside Verbatim's own snapshot, Verbatim is checked only against its snapshot, and every difference from NVDA's speech is explained by a parity ledger entry, because pinning NVDA's speech as what Verbatim must say failed across 80 scenarios (2026-11-21)." (wording approved 2026-12-03).

The pipeline under them has six stages:

1. A world is recorded by the recorder beside NVDA in each of NVDA's two live runs, or in Verbatim's live run where an NVDA world cannot serve, or generated from a model of application behaviour.
2. The world server serves the world to both screen readers.
3. NVDA runs over it: live when the world is recorded; headless with a simulated clock when a recording or the harness changes, and for generated worlds, timing outcomes and settings sweeps. On a world from NVDA's own run, headless NVDA must give that run's speech exactly (the copy check).
4. Verbatim runs over it under the seeded simulator, over both of a scenario's NVDA worlds.
5. Verbatim's speech is checked exactly against its snapshot; each difference between the snapshot and NVDA's speech cites a parity ledger entry.
6. NVDA's line coverage over the corpus is the gap list. Every live run's honesty check keeps the replay honest.

### Verifying extensions

(Dickson, 2026-12-03, except where dated)

- Built-in extensions are verified as Core's features are: scenarios, recordings and snapshot in the module's folder, the real module run in the simulator, NVDA's own app module or command as the reference, live end-to-end scenarios for an application, the synthesizer contract suite, and the guest test helper for unit tests. NVDA's app modules load in headless NVDA by executable name, through the replaced `getAppNameFromProcessID`, so a ported built-in is compared with NVDA's own app module over the same world.
- Extensions are replayed in the simulator, and third-party ones are not compared with NVDA (Dickson, 2026-11-28). An extension runs over a world as Verbatim does: its host is a peer in the simulator and its reads are answered through Core from the world, so a different path through the extension still gets answers. A run is verified by the extension API's contract checks; by invariants (it holds no ids beyond Core's held views, every request has one answer, its calls are bounded); and by approved transcripts kept as expectations, never replayed. Faults are injected: slow answers and a host crash. Where an extension ports an NVDA add-on's behaviour, the add-on itself can run in headless NVDA on the same world, as an optional comparison.
- Extension authors get the guest test helper, the same scenario format, a published headless replay tool that runs their recordings with their module on any operating system, contract checks (declared capabilities, no element held past its instance, each hook's cost on the path to speech) and live runs. No NVDA comparison is offered to authors.
- The scenario and recording formats become public contracts, versioned like the extension API. Authors may opt their recordings and snapshots into a compatibility corpus replayed before each Verbatim release.
- The built-ins' verification is in the extensions phase; the author tools come later in that phase, once the extension API is stable.

### World capture

One recorder, built into Verbatim's readers, with one format and two levels: the trace ("The trace") and world capture (Dickson, 2026-11-28).

- Switched on when wanted. The outposts and the listener then also read, at each event, everything a world needs: the properties NVDA reads, the tree, text and its boundaries, the window facts, and, through the in-process hooks, the display model's GDI stream and the IME's state. They read it next to their own reads, by remote programs where a program can do it, so the reads run inside the application's provider.
- A world capture replays onto both Verbatim and NVDA.
- Scenario recording is a world capture made in each of NVDA's two live runs of the scenario by the recorder running beside NVDA as a recording-only process: the readers' capture code with no Core, no speech and no keyboard hook, the successor to `verbatim-event-record` (Dickson, 2026-12-03). A live Verbatim run captures its own world through its readers ("Scenarios and recordings"). The scenario's steps (key presses, typed text, UI Automation's invoke, launching and closing) are driven as the end-to-end harness drives them.
- It reuses `verbatim-event-record`'s MSAA and UI Automation hooks and JSON Lines writer, moved into the readers; that tool's command line becomes this recorder's (Dickson, 2026-11-28), and the recording-only process is built from the same code.
- It writes raw calls and raw variants, with Verbatim's parse applied only at replay, so a platform-layer misreading (such as a missing property read as false, 9e517cad) is caught in replay rather than baked into the world.
- A scrub step runs before any recording joins the corpus, refusing a password field's text and clipboard text the scenario did not type.
- Its cost per event inside a real application is measured at the worst case, a terminal flood and a busy web page, before it stays on in live runs.
- Snapshot policy, at each event:
  - The sender and its raw-view ancestors to the root, each with its backend's whole property list.
  - The sender's siblings and children, one level.
  - The focused element, read again, and its raw-view ancestors to the root: every ancestry chain in full.
  - The targets of the sender's and the focus's relations (`ControllerFor`, `DescribedBy`, `LabeledBy`, `FlowsTo`, `FirstSelectedItem` and the rest, and MSAA's and IAccessible2's relations), each with its whole property list, since NVDA reads a target only on some events and Verbatim's reads would otherwise miss (Dickson, 2026-12-03).
  - On a terminal, the visible range and the formatting runs, colours included, at each change, read by the recorder itself, since NVDA asks for colours only with colour reporting on (Dickson, 2026-12-03).
  - The focused field's caret and text sampled at least as often as either reader polls, not only at events: every 5 ms while a caret or terminal watch could run, Verbatim's console poll being the faster of the two (Dickson, 2026-12-03).
  - The foreground window's chain.
  - The window facts of every window named.

  A world answers only what was recorded. Every other read is a miss: logged and never defaulted. "None" is itself a recorded fact: a list of children, relations or attributes is recorded with whether it is complete, and a read of a list not recorded complete is a miss, never an empty answer, since a hand-built world that answered missing children as none gave the Run dialog a wrong description with no miss reported.

  A miss fails its step; it never excludes it:
  - A miss by Verbatim on a step NVDA read without one is a Verbatim failure when the read is one the recording policy covers (the snapshot policy's elements, each with its backend's whole property list). A Verbatim read outside the policy, such as a deeper walk, is a world failure: the policy widens and the world is re-recorded before the step is judged.
  - A miss by NVDA, or by both, is a world failure: the world is not admitted to the corpus until the policy widens and it is re-recorded.
  - On a world from NVDA's run, the first case is the main check. A Verbatim miss that remains after one widening and re-recording keeps a world from Verbatim's live run for that step (Dickson, 2026-12-03).
  - A miss on a new recording blocks the commit of the feature it records until the world is admitted (Claude, 2026-12-03).
- Format: JSON Lines with a versioned header. `crates/verbatim-world/src/format.rs` defines each line kind, with the details this list leaves open (Claude, 2026-12-04). Line kinds:
  - `header`: the format version, Windows build, display version and update build revision, UI Automation core version, recorder commit, the high-resolution clock's frequency, the DPI and monitor rectangles, the keyboard layout and sticky-keys setting, the locale with its time and date formats, and the recording machine's ids for custom UI Automation properties and annotation types by GUID.
  - `process { t, pid, created, image, identity, event: start | exit }`, with `helper: registered | absent` (whether NVDA's in-process helper loaded and registered there, which decides typed-character source and UI Automation against object model in Word, Excel and Chromium; declared per world from the live NVDA capture's log, since a recorder with no screen reader cannot observe it), the product name and version and the architecture.
  - `window { t, hwnd, class, text, style, exstyle, parent, owner, pid, tid, visible, enabled, rect, hung, uia_server_side, ghost }`, emitted at creation and at each change WinEvents report.
  - `foreground { t, hwnd, gui_thread: { active, focus, capture, caret, menu_owner, flags } }`.
  - `desktop { t, input_desktop, locked }`.
  - `element { t0, t1, id, runtime_id, view: { control, content }, raw_parent, raw_children, props: { Name: { plain, ex, remote }, ... }, patterns: { Text: supported | not, ... } }`. `t0` and `t1` bound the read. `plain` is `GetCurrentPropertyValue`; `ex` is `GetCurrentPropertyValueEx` with ignore-default set, which records UI Automation's not-supported value; `remote` is the value a remote program read, recorded only where calibration found it differs from `plain`, so each access path is served its own value. The property set is one fixed, complete list per backend: every property and pattern UI Automation defines at the recorded build, and every MSAA field, so it never grows with a feature's read and no feature's new read invalidates an older world (Claude, 2026-12-03).
  - `gone { t, id }`: an element that answered "not available" when read again.
  - `msaa { t0, t1, hwnd, obj, child, role, states, name, value, description, default_action, location, parent, children }`, and from the browse phase the IAccessible2 interfaces.
  - `text { t, element, model, content, runs, selection, visible, boundaries }`: a text model per element and step, by model (UI Automation's text pattern, IAccessibleText, the edit control, the text object model): the full text, attribute runs for every attribute either reader asks, the selection after each key, the visible range as offsets into the text, and the provider's word and line boundaries and end-of-text rule as boundary lists or a named rule. A world records the provider's behaviour, never what NVDA expects, since unit answers are provider-specific (the console host before its formatted API level is end-inclusive; Windows Terminal's paragraph spans the buffer). A provider rule the model lacks is a miss.
  - `message { t, hwnd, msg, wparam, lparam, answer, buffer }`: window messages a reader sends with their answers, including those that need cross-process memory (`EM_*`, `TVM_*`, the list view's `LVM_*` fallback).
  - `event { t, kind, sender, cached }`, with each event's arrival time and sender runtime id. The kind is the UI Automation event id, or a property id and its value, or the WinEvent with its window, object, child, thread and time. The recorder registers for every event globally, so a world holds the events of unregistered elements too, and replay filters delivery by each reader's own registrations.
  - `key { t, vk, scan, flags, injected, chars, toggled }`. `chars` is what `ToUnicodeEx` gives under the recorded layout, and `toggled` the lock key's state after it. Key injection times are recorded, with the caret's change time and its caret event's time separately.
  - `step { t, n, part, action, target, until }`, `end { t, n, evidence_t, handled_t }` and `reader { t, reader, event }`: the scenario's markers ([scenarios.md](scenarios.md), "The recording's markers"). An application key is delivered to the application in the recording, and the world changes that follow it until the next step are its recorded reaction. A reader gesture is not sent to the application, since both screen readers consume it.
  - `clipboard { t, text }` at each change.
  - The application's UI thread stopping and resuming, calls that blocked, and `GetGUIThreadInfo` answers.
- The test corpus (world captures, trace dumps kept as permanent replay tests, and NVDA captures) stays readable: every format change ships a one-way converter, run once over the stored corpus, and the upgraded files are committed. A CI check loads every stored recording with the current format. The code reads only the current format; ad-hoc dumps carry no compatibility (Dickson, 2026-11-28).
- Limits:
  - A value that holds for less time than one read is lost. So when a reader takes a second action before the first one's event, as in fast typing, a read between the two can get the value from before the first, with no miss logged (Claude, 2026-12-04). Generated worlds cover those races, judged by NVDA's own code.
  - An application can behave differently with a UI Automation client present. In Verbatim's live run its readers are the capture's client, as they are in use; beside NVDA the recorder is a second client, so NVDA's reference runs under a load users do not have. The skeleton's disturbance experiment measures whether NVDA's speech changes with it.
  - Reads come after the event by the capture's latency, and the world serves, of the reads begun by simulated time t, the one that ended last, so that a reader reacting to an event reads what the recorder read for it and an overlapping read never brings an older value back. A read that spans an action this reader has not taken may hold the action's result, so it does not count yet and the read before it answers, unless the thing read raised an event after that earlier read began, which makes it a miss (Claude, 2026-12-04).

### The replayed Windows

- One world server, written once in Rust, platform-neutral, with a C interface. Verbatim's simulator links it. The NVDA harness loads it with `ctypes`, and its stand-in COM objects become thin shells over it.
  - The semantics are written once: plain and ignore-default reads, cached against current, views, conditions, and the window functions.
  - A conformance test runs both sides' calls over a fixed world and requires equal answers.
- Reactions to a reader's own actions. A world capture holds the reaction to an action only for the action taken at that time during the capture: Verbatim's own action (setting focus, invoking, moving the caret, selecting), or a scripted reader-action step.
  - At replay, the reaction is released only when the reader is observed to make the same action: the same kind, on the same target, within the step and before the recorded reaction's first event in simulated time. A reader that does not act, acts on another target or kind, or acts outside that window fails the step.
  - An action at another time or of another kind needs a re-recording. A stated model is allowed only for a reaction on the list below, each rule naming the recording that shows it.
  - The model list has one entry: forcing the foreground after a popup, which Verbatim's port of NVDA's postPopup does (commit d6012933). Its rule: the foreground moves, then `EVENT_SYSTEM_FOREGROUND`, then the window's focus event.
  - The features whose worlds need this, for both readers: say-all (the caret moved line by line), moving the caret to the review position and the review following the caret, Activate, moving focus to the navigator, the shell list's click, and select-then-copy. Say-all's window depends on the speech duration model, so its worlds also pin that model.

### NVDA headless

The base is the oracle experiments' `boot.py`, `standins.py` and `run.py`, which run NVDA's own `UIAHandler`, `eventHandler`, `api`, NVDA objects and speech code on stand-in COM objects through real vtables; the experiments' results are in [their readme](../../../experiments/nvda-oracle/readme.md). The pinned NVDA is submodule commit 732d1ce2; the installed NVDA at `C:\Program Files\NVDA` is the same commit and holds the native libraries and generated data the source tree lacks. The harness loads NVDA's GPL binaries in its own process, so it is a GPL-tier test tool, outside the product, and x64 only where it does (Dickson, 2026-11-28).

#### NVDA by replay class

Each inventory classed every module in its area, by the class that blocks it. Lines are approximate; native lines are counted apart.

| Area (inventory) | R1 as is | R2 stand-in | R3 clock or threads | R4 Windows reacts | R5 native or in-process | R6 not needed |
|---|---|---|---|---|---|---|
| Core, input, Windows bindings, config, the rest (`core.md`) | 23,500 | 11,100 | 800 | 550 | 6,600 | 48,300 |
| Handlers: UI Automation, MSAA, Java (`handlers.md`) | 2,190 | 2,680 | 250 | 29, plus 436 native | 4,880, plus 1,122 native | 1,510, plus 389 native |
| NVDA objects, app modules, control types (`objects.md`) | 5,157 | 17,797 | 3,388 | 2,051 | 9,910 | 257 |
| Speech, synthesizers, symbols, braille, vision (`speech.md`) | 13,980 | 55 | 2,851 | parts only | 3,190 | 18,030 |
| Text, editing, review, terminals, documents (`text.md`) | 4,200 | 6,000 | 1,500 | none alone | 2,700, plus 4,200 native | 2,150 |
| Total | about 49,000 | about 37,600 | about 8,800 | about 2,600 | about 27,300 | about 70,200 |

The totals count at least 7,200 lines twice (NVDA has 188,358 Python lines), so read them as shares. R1 is most of what Verbatim's built features need. R2 is where the work is: MSAA and IAccessible2 objects, UI Automation's text pattern and other patterns, window messages with cross-process memory, and the window and keyboard functions. R3 is small in lines but on every path: NVDA's pump and `core.callLater`, the caret watch, the speech manager, say-all, the watchdog. R4 is the key reaching the application inside NVDA's polls, and NVDA's own `setFocus`, clicks and cursor moves.

#### Harness rules

Each closes a way a harness silently changes NVDA's speech, found by the inventories in the experiments' harness.

1. No stand-in silently accepts a call. Stubs whose every attribute is a `MagicMock` lose speech without an error: `core.callLater` through `wx.CallLater` drops every delayed call (the lock key's report 30 ms after Caps Lock, the virtual desktop's name, `ui.delayedMessage`, MSAA's fake focus and desktop check, the mouse shape's timer), and `gui.blockAction.when` turns 50 global commands into no-ops. The real `gui/blockAction.py` loads with a stand-in for `gui.message.isModalMessageBoxActive`.
2. Stand-ins are strict: any attribute or call not implemented raises, and a raise is a miss, which fails its step and names the stand-in to widen. `wx`, `gui`, `braille` and the stubbed `comInterfaces` modules work as `winUser` does.
3. Pure helpers pass through. A function whose answer depends only on its arguments runs for real, so replacement is by "reads the world", never by module: `winUser`'s arithmetic, and nvdaHelperLocal's string functions (`calculateCharacterBoundaries`, `calculateCharacterOffsets`, `calculateWordOffsets`) from the installed lib.
4. Nothing reaches the live machine for a fact of the world. Every pass-through is listed and checked, and a no-leak check fails a run in which NVDA opens a process, reads a window or calls a system function not in the world or on the pass-through list:
   - `eventHandler.shouldAcceptEvent` calls `winBindings.user32.GetWindowLong` directly (557 to 562), so it needs a `user32` stand-in reading the world's `exstyle`.
   - `user32.OpenInputDesktop` comes from the world's `desktop` line.
   - `appModuleHandler` binds `_getWindowThreadProcessID`, `_findTopLevelWindow` and `_getProcessHandleFromHwnd` at import, so they are replaced on that module.
   - `winVersion.getWinVer` is pinned to the world's header, since it gates remote operations, selective registration, virtual desktop names and Word's UI Automation.
   - Custom UI Automation property and annotation ids come from the world's GUID table.
5. NVDA's full pump, in its order: the touch handler, `JABHandler.pumpAll`, `IAccessibleHandler.pumpAll`, `queueHandler.pumpAll`, `mouseHandler.pumpAll`, `braille.pumpAll`, `vision.pumpAll`, `winAPI.sessionTracking.pumpAll`, then `AutoPropertyObject.invalidateCaches` (`core.py` 1015 to 1048). An immediate pump cancels a pending delayed one; a delayed pump waits `PUMP_MAX_DELAY`, 10 ms; a pump requested during a pump runs again; `flushQueue` runs what was queued when it started and at most one more item (`queueHandler.py` 61 to 63). `CorePump` is taken from `core.main` unchanged.
6. One simulated clock behind every timer: `time.time`, `perf_counter` and `sleep` in each module's namespace, `wx.CallLater`, `wx.CallAfter`, `wx.Timer`, `wx.Yield`, `threading.Timer`, `gui.NonReEntrantTimer` and so `core.callLater`, and the bound names (`watchdog._timer`, `keyboardHandler.time`, `scriptHandler.time`). Not reachable, and so a miss if NVDA's speech path reaches them: `datetime.now`, real-time lock and `Condition` waits with a timeout, and native clocks.
7. Thread order is part of the world. Every producer onto NVDA's event queue enqueues at a declared point between pumps: UI Automation's thread, the keyboard hook thread, NVDAHelper's RPC threads, the MSAA win-event path and the limiter's flusher. Real OS threads run under a baton scheduler, in recorded or seeded order. `isPendingEvents` counts at that point, and `api.processPendingEvents` delivers the world events whose time has come during the script's wait.
8. Capture where NVDA's speech is whole:
   - Requested speech at `speech.extensions.pre_speech`, with a named handler kept alive by the harness, since extension points hold handlers weakly. It sees every sequence after the language filter, say-all included, with its priority, symbol level and commands.
   - Delivered speech at `synthDriverHandler.pre_synthSpeak`, plus the stand-in synthesizer's `cancel()` calls and the index marks it reports. What a user hears is each delivered utterance up to the last index reported before a cancel.
   - Sounds by deciders on `tones.decide_beep` and `nvwave.decide_playWaveFile` that return false.
   - `pre_speechQueued` only for comparing with the captures of 2026-11-20, recorded with eSpeak NG's command set (Claude, 2026-11-28).
9. A stand-in synthesizer that carries the real one's facts: its `name`, its voice's language and `availableLanguages`, `supportedCommands` and `supportedNotifications`, and index reports at simulated times from a duration model per utterance; optionally OneCore's skipping of indexes with no text between. Without them, spelling queued "(not supported)", capital pitch went, and the speech manager stalled after the first utterance.
10. NVDA's data as installed: `cldr.dic` from the installed `locale\en`, `builtin.dic`, the capture's `nvda.ini` and profiles pinned per world, the generated `IAccessible2Lib` built with `midl` from the IDL at the pinned commit, and Python 3.13, whose pyc magic number matches the install.
11. The native UI Automation event limiter is on, as NVDA's default (`enhancedEventProcessing`, `configSpec.py` 310). The real DLL is the oracle, driven deterministically by gating its flusher; the 32-line model is only a cross-check, and the saved run where the two disagree (`out_rl.txt`) is rerun, with the fixed `GetRuntimeId` stand-in, before either is trusted (Dickson, 2026-11-28).
    - The gate: each batch starts with a primer event that the harness's inner handler holds, which keeps the flusher inside its first call while the batch's events are added; the harness swallows the primer's delivery (`rateLimitedEventHandler.cpp` 37, 56 to 59, 90 to 97).
    - Plausible boundaries: a boundary may fall between two events only if the gap between their recorded arrival times is no shorter than the shortest measured run of NVDA's handler for the batch before it, and a batch can hold an event only if it arrived before that batch's flush could have started. The handler times come from a one-time desktop measurement, stored with its machine and re-taken on a runner change.
    - The native limiter keeps the oldest of two duplicates (`rateLimitedEventHandler.cpp` 46 to 50). Verbatim's listener keeps the newer: a ruled difference (Dickson, 2026-11-28, commit deaf7553, `docs/parity/backends.md`), cited on each step where it applies.
12. Live reads are answered as of each read, at the simulated time of the read: `CurrentHasKeyboardFocus` in the duplicate rule and `shouldAllowUIAFocusEvent`, `GetFocusedElement` on UI Automation's thread, `GetForegroundWindow` in foreground handling and the two-cycle foreground defer.
13. NVDA's event registrations filter delivery. On Windows 11 22H2 and later selective registration is the default, so the stand-in delivers only what NVDA's registrations admit.
14. The key reaches the application inside NVDA's polls. Keys are injected at `keyboardHandler.internal_keyDownEvent` and `internal_keyUpEvent`; their return value says whether the key reaches the application. A passed application key releases its recorded reaction at its recorded delays, so `editableText._hasCaretMoved`'s poll sees the caret move, the event or the timeout as NVDA would. A key NVDA passes that the recording did not deliver, or the reverse, is a miss for the rest of the world.
15. Typed characters come from where NVDA takes them: with the in-process helper absent, from `ToUnicodeEx` on the hook thread, answered from the key line's `chars`; with it registered, from `nvdaControllerInternal_typedCharacterNotify`, called with the same characters at the recorded point; consoles by their own rule. The world's `helper` fact chooses (`keyboardHandler.shouldUseToUnicodeEx`, 178 to 202). A process that has the helper registers through NVDA's own callback at its first focus or foreground WinEvent, which is what loads the helper live. Anything else NVDA asks of the helper, such as drawn text or a browser's IAccessible2, is a miss that names it (Claude, 2026-12-04).
16. Known limit: MSAA's `liveNVDAObjectTable` is a weak dictionary whose hits depend on when objects are collected, deterministic within a replay but not guaranteed to match live NVDA.

Stand-ins keep the rules the browser run exposed: `QueryService` answers only the browser's three services; the world keeps objects alive; the document's parent is the window's system object; text length is -1; and the display attribute decides line breaks.

Event injection stays at NVDA's own entry points: `HandleFocusChangedEvent` (874), `HandleAutomationEvent` (757), `HandlePropertyChangedEvent` (960), `HandleNotificationEvent` (1063), and `winEventCallback` (`IAccessibleHandler/internalWinEventHandler.py` 69). Patches to a copy of NVDA, outside `nvda/`, are made only where load time cannot reach, and the copy is checked against the existing live captures: every world that has a live NVDA capture must give the capture's speech, or the copy fails (the copy check).

Outputs: the requested and delivered speech streams and sounds above, and decision log lines from wrapped decision points, which are a table, one file, from an NVDA function and outcome to a Verbatim decision name (for example `isNativeUIAElement`'s verdict, "Ignoring duplicate focus event", `doPreGainFocus`, the limiter's merges and the MSAA limiter's drops). From the braille phase, braille regions too: the display stand-in with a fixed cell count, captured at `braille.extensions.pre_writeCells`, with braille off in speech-only runs.

#### In-process code, and what stays outside the oracle

NVDA's shipped in-process helper loads into the harness's own process with no injection, so native code runs in the oracle. Each counts as an oracle only once its no-leak check passes (harness rule 4), NVDA reads the recorded world wherever the two readers must read one world (a rebuilt control passes a read-back check that it answers what the recording holds, with fonts and DPI pinned from the world's header, and where NVDA must use this machine's library, such as comctl32 or GDI, the difference is stated in the header), and a world recorded alongside a live NVDA capture gives the capture's speech.

Runs in the oracle, not yet verified:

- Browse buffers (`virtualBuffers`, the native `gecko_ia2` builder) and IAccessible2 live regions, with Python browse mode over them. Chromium in UI Automation mode uses UI Automation browse mode, which the UI Automation oracle covers.
- List views: a real, hidden comctl32 version 6 `SysListView32` in the test process, rebuilt from everything the recorder reads by `LVM_*` messages (items, subitems, headers, column order, rectangles, states, styles, groups and win events), with NVDA's real `sysListView32` classes and helpers. A virtual list needs the rebuilt control to answer `LVN_GETDISPINFO` from the recording; owner-drawn lists fall back to the display model. Limit: a hidden control is never in the foreground, so focus has to be forced, and list-view worlds cannot judge focus rules until a rebuilt control can be shown in the foreground of a desktop the harness owns.
- The display model: NVDA's real GDI hooks, installed in the test process only, over real GDI drawing into a hidden window; the replay redraws the recorded runs. The recorder runs hooks inside the recorded application to capture the GDI stream (Dickson, 2026-11-28).
- The IME: IMM32 through `ime.cpp`'s real message hooks over stand-in IMM32 answers. The recorder runs hooks inside the recorded application (Dickson, 2026-11-28) and records the raw state only: the composition string and cursor, the candidate list with its page and selection, the open and conversion status, the keyboard layout and the IME file. The boundary calls are not recorded, since they are `ime.cpp`'s output (Claude, 2026-11-28). TSF's native code is not run, since it needs a registered text service; its output is the same boundary calls.
- Classic Word and Excel: `winword.cpp`'s entry points and Excel's `getCellInfos` against stand-in `IDispatch` object models served through `WM_GETOBJECT(OBJID_NATIVEOM)`, fed by a model of recorded Word and Excel facts (word, line and sentence boundaries, `Move` and `EndOf` edge rules at the final paragraph mark, `Information` values, font values over mixed ranges), not a table replaying `Invoke` calls. Recording needs a machine with Office (Dickson, 2026-11-28).

To try the same way: web editors' caret, first and last positions (`nvdaInProcUtils_IA2Text_findContentDescendant`), verified by captures until then.

Outside the oracle:

| Outside | Why | Verified by |
|---|---|---|
| Applications' object models other than classic Word's and Excel's helper paths (PowerPoint, Outlook, Visual Studio, Office charts, the text object model's embedded objects) | late-bound `IDispatch` models and event sinks | captures and the desktop suite, until a per-application recorder exists |
| Touch, braille hardware, NVDA's GUI, Remote Access, the magnifier | not heard, or not yet in Verbatim's features | not verified (R6) |
| The Java Access Bridge | not yet in Verbatim's features | brought into the replay later ("Coverage of the accessibility APIs") |

#### Coverage of the accessibility APIs

(Dickson, 2026-11-28) The replay covers MSAA, IAccessible2, UI Automation both classic and through remote operations, and later the Java Access Bridge, for Verbatim's simulator and the NVDA oracle alike. Each is recorded once and served by the one world server to both.

| API | Recorded as | Served to Verbatim's simulator | Served to NVDA |
|---|---|---|---|
| MSAA | the `msaa` and `window` lines: per window class, text, style, control id, parent, process, thread, whether a UI Automation provider is present, and the window and client objects' role, name, value, description, state bits, shortcut, default action, location and children | through `Platform`'s MSAA calls | the `oleacc` and `IAccessible` stand-ins over the world server |
| IAccessible2 | per object: roles and states, the full attribute string, locale, text with embedded-object characters and attribute runs, hyperlinks, relations by type, table and cell extents and headers, actions; per window, handle, class and toolkit; events with the changed subtree and inserted live-region text | through `Platform`'s IAccessible2 calls | stand-in IAccessible2 objects with the type library built from the pinned IDL, and NVDA's helper loaded in process for buffers and live regions |
| UI Automation, classic | the `element`, `text` and `event` lines | through `Platform`'s calls | the comtypes `IUIAutomation6` stand-in over the world server |
| UI Automation, remote operations | the same world: a program's result is computed against the replay, never recorded | the ordinary-call path at one simulated instant per program | NVDA's own remote paths (Word, browse-mode headings) through NVDA's local executor |
| Java Access Bridge (later) | a Java recorder capturing the accessible-context tree (each context's role, states, name, description, text and its attributes, table and relation data, key bindings and actions) and the bridge's events | through `Platform`'s Java calls | stand-ins at the boundary where `JABHandler` calls `windowsaccessbridge`'s functions (`_fixBridgeFuncs`, `JABHandler.py` 337 onward), with the bridge's callbacks raised from its events |

#### Remote operations in the replay

(Dickson, 2026-11-28) Verbatim uses remote operations wherever possible, so its programs are proven against the real thing, not a reimplementation. The world server has no instruction interpreter, and no real API is used anywhere in the replay.

- The replay runs Verbatim's remote programs by the ordinary-call path, serving one program's reads at one simulated instant, so a program cannot read across a world change in the simulator when it cannot in the product. These runs need no UI Automation core and run on the Linux job.
- The contract suite, the real-API matrix's remote-program column, proves that path: every kind of program Verbatim's builder (`verbatim-uia-rops`) produces runs on a desktop against the real UI Automation core and real providers, in mockapp and real applications, and each result is checked against the same reads made by ordinary calls on the same element at once.
- A kind of program, defined from the builder (`crates/verbatim-uia-rops/src/batch/mod.rs` 9 to 28; `batch/program.rs`, `LIMIT` 10,000): each fusable step's emitter alone; each pair of emitters the builder can fuse in one program, in each order; each way a program ends (after an act such as `Select`, after a walk down the tree, and at a split where the emitters' declared worst cases would pass the 10,000-instruction limit, for every emitter whose worst case can reach it); and each case of the fallback rule that reruns steps by calls after a program.
- A build check fails when the builder's emitter table allows a kind with no case in the suite, so a new kind of program cannot reach the product without its proof. The limit's worst case runs and is measured in the suite. A difference between a program and its ordinary calls becomes a fix to the ordinary-call path or the builder, or an entry in `books/dev/src/reference/uia-bugs.md` with the recorder taught to capture it.
- A program answers from the world only within the recording policy: one that walks further than the policy's elements misses, and the policy widens. The recorder uses remote operations itself only for facts only an extension reveals, such as Word's sentence boundaries through Word's extension, stored as boundaries, and it may snapshot the tree in remote batches for speed.
- Calibration: each real application is recorded both by classic calls and by remote programs. A disagreement becomes that application's recorded behaviour, stored as the property's `remote` value, or a known provider quirk in `books/dev/src/reference/uia-bugs.md`.
- NVDA reads by classic calls and Verbatim by remote programs over the same world, so they can differ for a real reason: a remote program reads a snapshot, while NVDA's sequential reads can see a value change partway. These are judged as snapshot differences ("Comparison").
- NVDA's own remote paths change speech only in Word (sentence movement, a heading's collapsed state, page numbers) and in UI Automation browse mode's heading navigation, so the classic path is a sound oracle outside them. They run in the replay through NVDA's local executor, with Word's extension instructions implemented there against a text model.

#### Math

NVDA takes MathML from the object (Chromium's IA2 `math` attribute or `ISimpleDOMNode`'s data, Word over UI Automation's `word_mathml` property, classic Word through MathType's own DLL) and hands it to MathCAT, a native library whose output depends only on the MathML and its preferences. So the recorder captures the MathML, and for classic Word the MathType equation data or its converted MathML. MathCAT runs as it is in the oracle, math navigation included, and Verbatim's math is compared against it on the same recorded MathML (Dickson, 2026-11-28).

### Verbatim under the simulator

The same world, served through `Platform` to the listener's and the outposts' executors. Every process's reducer runs in one thread, and Core's `Say` effects and decision log are collected. Invariant runs use any fault profile. Comparison runs use faults that both screen readers can meet in the same way, as world changes rather than process faults: event delays, elements gone between calls, hangs, and floods. Each read takes the latency the world recorded for it, on both sides, so the two read the snapshot of the same time. Limit: a defect that exists only because Verbatim reads later than NVDA would is judged only by the invariants and the desktop suite, since the world holds one snapshot per sampling.

### Comparison

- The unit is a world step: a recorded step, or an event burst between two steps. For each step, the sequence of spoken strings, each with whether it cut speech, is compared. The decision logs are compared as multisets of fingerprints.
- Two streams are compared: Verbatim's `Say` effects against NVDA's requested speech, and the speech process's output, with its cancels, against NVDA's delivered speech.
- Verbatim's snapshot is checked exactly, on any host, Linux included, since it needs no NVDA. Where the snapshot differs from NVDA's speech on a step, the step cites its parity entry, which is pending until Dickson rules; a ruled systematic difference, such as the limiter's keep-newer coalescing, is cited on each step where it applies. No separate allowlist exists.
- Where NVDA's output depends on thread order or batch boundaries, headless NVDA is run over the orders and plausible boundaries the harness enumerates at that point, under NVDA's real constants, so every member of its outcome set is reachable in a real NVDA. The terminal's `LiveText` showed why: with no stabilising delay, 8 of 13 orders said "42" and 5 were silent, while at the console's real 0.03 s all 13 said "42".
- Verbatim is deterministic for a given event order and gives one output (Dickson, 2026-11-28). Where NVDA's set has several outcomes, an outcome rule decides which Verbatim gives: a general predicate tied to a ruling, applying to any world, such as "where NVDA's outcomes are silence and a text, Verbatim gives the text". It names the decision it applies to, the shape of NVDA's set it matches, the outcome Verbatim must give, and its ruling. Its form is open ("Open").
  - Per-step outcome entries are only for one-off cases no rule covers.
  - Generated worlds are judged by the rules alone. A generated seed whose NVDA set has several outcomes and matches no rule fails as an unruled race and is listed for a ruling.
  - The check fails if no rule or entry applies, if the chosen outcome is not in NVDA's set, or if Verbatim gives anything else. A change in NVDA's set that keeps the chosen outcome is reported, not failed, since the set depends on the seed budget. So silence passes only where a rule or entry chose it under a ruling.
  - Choosing among NVDA's outcomes is a parity decision: matching NVDA needs none, and a new rule or entry is listed in the report and pending until Dickson approves.
  - The set, and which order gave each member, is in the report. Enumeration is bounded by the seed budget, and a point whose orders exceed it is listed, not sampled silently; a one-member set at a point the harness marks order-dependent is reported with the orders tried.
- The schedules: NVDA over every thread order and plausible batch boundary the harness enumerates at the step; Verbatim over the recorded arrival order and every order between pipes the simulator explores at that step within the seed budget. Verbatim's own order dependence is judged too, by two rules:
  - Events from two sources, an outpost's pipe and the listener's, have no common order, as NVDA's UI Automation events, queued from its UI Automation thread (`UIAHandler/__init__.py` 868 and 958), and its MSAA events, flushed on its main thread (`IAccessibleHandler/__init__.py` 1034), have none (Dickson, 2026-12-04). It is a stated limit of the process split: where the explored schedules differ in the order between two sources' messages and give different outcomes, each outcome must be one NVDA's set for the step holds, and the outcome rules judge it, as they judge NVDA's own set. For example, Space toggles a checkbox whose application then moves the focus: its outpost tells "checked" and the listener tells the new focus, and Core reads the two pipes in either order, so Verbatim says "checked" then the new focus, or the new focus alone, since a state change judged after the commit is no longer the focus's. Each passes where NVDA's set holds it, as when NVDA's two events came from its two event sources; an outcome outside NVDA's set fails and is listed in the parity ledger.
  - Every explored schedule that keeps the recorded order between the two sources' events must give the required outcome.
- Snapshot differences: where Verbatim read by one remote program and NVDA by sequential reads across a world change, the step is judged by running NVDA's sequence against the same world with its reads served at one instant, the instant of Verbatim's program. Verbatim must equal NVDA's outcome there, or a ruling covers the difference as a general rule.
- Where Verbatim deliberately differs over a whole behaviour, such as the terminal's row memory and flood policy, its reference is a model written by a separate agent from the rulings only, never from the implementation, and checked by invariants and approved transcripts.
- Headless NVDA needs Python 3.13, comtypes and an NVDA build's `lib` folder on the runners.

### Line coverage and generated inputs

- NVDA runs under `coverage.py` across the corpus. The lines not run, in the functions the parity ledger lists for each ported behaviour and in replay classes R1 to R4 plus the R5 code the harness loads, are the gap list. Each gap is closed by a recording or a generator, or recorded as out of scope. The covered set ratchets: a run that covers fewer of those lines fails.
- Generated worlds come from a model of real application behaviour, taken from recordings and `books/dev/src/reference/uia-bugs.md`: the order of focus against property events, delays between a change and its event, duplicate, late and second-identity focus events, elements destroyed between calls, flood rates, and hangs. Every generated-world rule cites the recording that shows it, and the report gives the share of steps resting on worlds with no live NVDA capture. The oracle for every generated world is NVDA's own code, never Verbatim's design, and every seed is checked.

### Three kinds of test

(Dickson, 2026-11-28) The replay uses no real API, so real API behaviour is tested by a kind of test of its own.

- Replay tests: Verbatim's logic, under the seeded simulator, over recorded and generated worlds, against snapshots and headless NVDA. They catch logic defects, races in Verbatim's own processes, departures from NVDA's speech, and leaks, across far more worlds and seeds than a desktop can run. They cannot catch a recording's wrong assumption about a real API.
- The real-API matrix (Dickson, 2026-12-03): every batch step, read, event and action by UI Automation plain and remote, MSAA, window messages, IAccessible2, the Java bridge and Office's object models, each cell supported, planned or not applicable, with a build check. Its tests exercise Verbatim's `Platform` implementations against real applications and mockapp on a desktop, one targeted call or behaviour per test, with no Verbatim running: returned values, failures, timeouts, defaults, event timing and order, hangs, COM releases, remote programs on the real core against real providers (the contract suite), and application quirks. A difference from what recordings assume becomes a recorder fix or an entry in `books/dev/src/reference/uia-bugs.md`. They run on GitHub's Windows runners as well as locally, under the desktop rules.
- End-to-end scenarios: the whole of Verbatim on a real desktop with real applications, a full layer. They catch what only a live run shows, such as the title bar served by the MSAA proxy hiding a remote-program import failure (7f7bebb6), UI Automation events arriving before their subscriptions (4008991b), and Windows Terminal's second identity (1db3e261).

The three are tied together:

- Every live run captures its world and is replayed: live Verbatim's speech must equal the replayed Verbatim's speech, and its world must be a known one ("Scenarios and recordings").
- Headless NVDA on a recorded world must equal live NVDA's speech for the same steps: the copy check.
- A real-API matrix test that finds an application behaving as no recording assumed adds that behaviour to the recorder or the generator's model.

### The measurement gate

On the prototype's focus slice, the verifier is measured on bugs it should catch. Its catch rate decides how far the verification is trusted and grown; it stops nothing (Dickson, 2026-11-28 and 2026-12-03). It runs after the first real recording and before the real Windows processes are built (Dickson, 2026-12-03).

The corpus is built and held out before the verifier is tuned. A separate agent, which has not seen the verifier's code and does not take part in building it, mines the bugs and writes the mutants while the verifier is built, and seals them: the mutants stay in its own worktree, and only a hash of each is recorded in the scratchpad. It builds:

- Verbatim's historical bugs, from fix commits whose message or regression test names a wrong, missing or extra utterance, a lost answer, a leak or a hang; from the pattern audit's kept findings; and from `docs/flaky-tests.md` entries whose cause was named in product or harness code.
- Each bug classed in scope (its behaviour is in the focus slice: focus, foreground, ancestry and the line, duplicate and late focus events, an outpost generation ending, an application exiting, a hang during a focus read) or out of scope. Only in-scope bugs count toward the rate; the out-of-scope count is reported as the corpus's reach, and each bug that could not be written as a mutant is classed in the report.
- Each in-scope bug re-expressed as a mutant of the new skeleton, written from the bug's description, its diff and its symptom, and stating the symptom users had. A mutant that changes no behaviour on any world is excluded and listed.
- Harness defects, re-introduced blind, in the style of those the harness rules close, including new instances, without telling the harness's builders which or how many.
- Size: 60 in-scope Verbatim mutants that compile and pass the checks, split at random into 40 for the measurement and 20 held back (estimate: the mining's yield is unknown until it is done). If fewer exist, the count and the resulting confidence are reported, and Dickson decides whether the gate still decides.

The run: each mutant over the corpus of recorded and generated worlds, with the comparison and the invariants, and a seed sweep of at most 20 seeds per world for invariant runs.

- A catch is behavioural only: a difference from the snapshot or NVDA's set, an invariant violation, or a miss. A compile or check failure is not a catch; mutants the skeleton prevents by construction are reported apart, as "prevented".
- The report gives, per mutant, what caught it and at which seed, and for each miss its class: no world exercises it, the oracle cannot see it, or no invariant names it. For each caught bug it also names what caught it originally (a review, an end-to-end scenario, GitHub's run, Dickson).
- The unmutated build must match its snapshots with no miss, so a catch is not noise.

What the rate decides, by the 95 percent Wilson interval on the catch rate against 65 percent:

- Trust and grow the verification when the lower bound is at or above 65 percent: 32 or more of 40.
- Do not grow it when the upper bound is below 65 percent: 20 or fewer of 40. The report goes to Dickson with the misses by class; the rewrite goes on.
- Between, 21 to 31 of 40: the misses' classes are fixed (a world, a generator, an invariant), and the rate is measured on the 20 held-back mutants, never on the mutants the fixes were written for; trusting it then needs 18 or more of 20.
- Harness defects: the report names which the copy check alone catches. Each blind defect not caught by the harness's checks adds a check, and the blind set is measured again with fresh mutants.

Passing on the focus slice trusts the verification for the focus slice only. The audit's costly areas, the terminal, caret keys, dialogs and say-all, each pass their own gate, with their own held-out corpus.

## The trace

The trace is the first level of the one recorder (Dickson, 2026-11-28):

- Every process's root reducer records its own inputs: the messages it received, its workers' completions with the application's answers, callback events, and the times of each. So a real failure replays across all processes together in the simulator.
- The completions make a dump a partial world: everything Verbatim asked, as the application answered. A trace dump replays Verbatim but cannot be replayed onto NVDA, whose extra reads would be misses; comparing a moment of real use with NVDA needs world capture, the recorder's second level.
- The format follows the protocol: the three message kinds, held views, and ids tagged with their generation.
- Each process's ring is bounded at 64 MiB with no bound on the number of inputs (Dickson, 2026-11-19), and keeps a state snapshot per half window, so a dump's window starts at the oldest unfinished entry's checkpoint (async rule 6). A dump never blocks a root. It is written on demand from the control plane, or just before a process dies of a panic.
- A dump takes the processes' common window. Each process's ring is in a section its parent created, as the guardian creates Core's page, so a ring outlives its process with no hand-off and one path reads every ring after a death (Claude, 2026-12-04); the parent maps the reserved space and little of it is committed. A mid-run dump's replay is checked in the simulator.
- The ring's memory and its time per message are measured at the worst case before it is on by default in the readers.
- A dump becomes a permanent replay test at once: its partial world joins the corpus, and the replay must reproduce the failure until the fix makes it pass.

## Checks from the first commit

- The ledger (`xtask/src/ledger.rs`): every root (Core, each reader's root, the supervisor, each host and each shell thread's root) is listed; the walker follows field types into other workspace crates; no `known-copy` is allowed for the new roots.
- The ratchet (`xtask/src/shared_state.rs`): the logic crates and Core start at zero atomics, cells, locks or once-values. The shells' few are listed, and counts only fall. The mechanism needs none: an entry's ticket lives in the driver's own slot for that entry, so when the driver drops an entry's future it ends the ticket itself, in the same step; a record's ticket, dropped with the variant that held it, sends its number on the driver's own single-thread channel, and the driver cancels it at the end of the step; the queue's futures are stored in the driver beside `Core` and polled with `&mut` access; and Core's context is passed to `cx.read` and `cx.apply` explicitly as `&mut`.
- Sealing, beside the ledger: every field of a type the ledger reaches is private; an enum that carries data is private to its module, wrapped by a sealed struct; each record module has at most one `fixture`; no struct literal of a ledger type appears outside its module. Message types in the model crate are exempt, since they are parsed into records at the boundary.
- The `!Send` rule: every ledger type in Core carries the `NotSend` marker, the queue's future bound is `Send`, and a `compile_fail` doctest holds a fact across a wait and must fail to compile.
- Only the running job and the driver write Core's records, and each monitor's handler only its own: Core's records are reached out of turn only through the driver's own fields and each listed monitor's handler, whose argument is that record alone ("Core's state").
- Stage names: each feature's `Stage` enum, its abort causes declared once, and dumps print every paused entry's stage.
- Tiers (`xtask/src/tiers.rs`): the model crate and Core in their tiers, platform-neutral; the logic crates holding the executors and reader reducers GPL logic, with no Windows crate; the shells Windows GPL; the world server platform-neutral; the NVDA harness test tooling, outside the product. No `sim` or `fixtures` feature reaches the product binaries.
- The existing checks stay: no sleeps in tests (`xtask/src/waits.rs`), the documentation check, Clippy pedantic, and the determinism `clippy.toml` extended to the logic crates.
- Every check prints one line per failure, starting with the check's name and the file and line it found, so a grep of the output lists every failure (Claude, 2026-12-03).

## How each pattern class is closed

The classes are the pattern audit's:

- Copies: one record per owner. Later stages hold earlier ones. Fact types are `!Send` and entry types are not `Clone`. The ledger allows no known copy for new roots, no record but a monitor changes under a job waiting on `cx.ask` or `cx.blocking`, and the world-change check catches a value carried across a wait.
- Flag lifecycles: each lifecycle is one private enum in a sealed record (`Serving`, `WorkerSlot`, `Request`, `Following`). The sealing check rejects public fields, through which flags were set from outside.
- Owner state outside its owner's record: the owner's record holds it, and its end drops it. No clean-up function exists to forget.
- Per-feature messages: there are three message kinds. A feature adds steps only from the shared list, each approved by Dickson.
- Test literals: one fixture per record and private fields, so no test builds a record field by field.

## Adding a feature

A feature lives in its folder ("Source organization"): its rules, its record if it keeps state, its entry kind if it reacts to an event, its phrases, its record tests, and its scenarios with their recordings and snapshot. Outside it: its lines in `features.rs`, and the shared declarations it needs (a property's table line, its parse in each backend and its matrix cells; a batch step; an extension import), allowed and listed apart ("Measures of success"). No message, no reader record, and no test fixture of another record changes. The parity entry and `books/dev/src/reference/test-coverage.md` change as CLAUDE.md requires.

### The features list

(Dickson, 2026-12-04) Core's `features.rs` is plain, hand-written Rust with no procedural macro: the enums features extend, each variant wrapping the feature's own type from its folder, and one registration of the command tables, in NVDA's dispatch order where NVDA has one. A feature adds 2 to 4 lines there, one per enum it joins:

```rust
pub enum Job { EditableText(editable_text::Job), SayAll(say_all::Job), Terminal(terminal::Job), /* .. */ }      // #[must_use]
pub enum Stage { EditableText(editable_text::Stage), SayAll(say_all::Stage), Terminal(terminal::Stage), /* .. */ }
pub enum RecordKey { SayAll, ElementsList, Bar(RuntimeId), /* .. */ }       // a record holding tickets or dues; addresses only
pub enum FocusKind { Edit(editable_text::EditFacts), TreeItem(tree_view::TreeFacts), /* .. */ Other }
pub struct Features { say_all: say_all::SayAll, elements_list: browse_mode::ElementsList, /* .. */ }   // one field per feature record, so a job writes core.say_all
pub const COMMANDS: &[&[Command]] = &[editable_text::COMMANDS, say_all::COMMANDS, /* .. */];
entries!(Job { EditableText, SayAll, Terminal, /* .. */ });                 // a macro_rules! of about 20 lines delegating Entry
```

- `Job`: each feature's own job enum, whose variants implement `Entry`; `From` is written for each, and `Entry` is delegated over the variants by the small `macro_rules!`.
- `Stage`: each feature's own stage enum, with its abort causes declared once in its `aborted_by` ("Core's queue and its async rules", rule 2).
- `RecordKey`: the records that hold a ticket or a due, each variant carrying only an address, which the driver keeps on the ticket or timer and dispatches the wake to; a monitor's key routes to its handler instead.
- `FocusKind`: each focus kind's facts, the last variant `Other`.
- `Features`: the feature records. The machinery's records (`peers`, `queue`, `versions`, `foreground`, `keys`, `settings`) are `Core`'s own fields.
- `COMMANDS`: each module's fixed table, joined into the command table in its order.

`#[derive(NamesIds)]` stays in Core's one procedural-macro crate, since the held view's completeness needs it. Reason: every enum the driver dispatches over is closed, so dumps, replay, tags and exhaustive matches stay checked, and each is plain Rust that a search and go-to-definition find; once stages are each feature's enum and no answer or timer is dispatched by a trait, a macro would save only these lines.

### Properties

- The table, `PropertyId` in `crates/verbatim-model/src/property.rs`, is the one declaration of every property, and reads are driven by it, with no hand-written read shapes.
- Each feature's read type holds only the fields it asked for, generated from the table (Dickson, 2026-11-28). Each field is given or absent, two states of one type, so no field has a valid-looking default and no field can be read that was not asked.
- Tests build each read type through one generated constructor, never field by field, because a fact added to a hand-built shared struct once touched 29 files, 9 of them tests that only added the new field (commit 8ce48d3e).
- The form is the model crate's `property_set!` (Claude, 2026-12-03), which already generates such a type from the table's `props` markers: a field per property, `None` where the object has no value, the set's `PROPERTIES` sent by the step and its `parse` the one parse of the answer. The skeleton changes the macro in three ways (Claude, 2026-12-04):
  - Its fields are private, read through one accessor each, and its one constructor, `new`, takes a generated struct of named fields with no default, `FocusRead::new(FocusReadFields { name, role, states, value })`, so a test cannot build one field by field and two fields of one type cannot be swapped by position.
  - It derives no `Clone`, and `PartialEq` only under `cfg(feature = "sim")`, as rule 4's read results do, since a read type is an entry type ("Core's queue and its async rules", rule 3) and today's derive would make a read holding reader ids a copyable value.
  - A property whose value is a reader's id, such as `props::MsaaAddress`, answers an `IdRef`, registered in the running entry's ids record by `cx.ask` as every returned id is ("Release by held views"), never the id itself.

  A read type is declared in the feature folder that reads it and used as the type of `step::Read<S>` ("Parsing at the boundary"). Reason: the existing macro already holds the rule, so no second way is added.

  ```rust
  property_set! {
      /// What the focus read asks of the new focus.
      pub struct FocusRead { name: props::Name, role: props::Role, states: props::States, value: props::Value }
  }
  let read: Result<FocusRead, StepMiss> = cx.ask(Stage::Read, outpost, step::Read::of(node)).await?;   // a lone step: the request's ending, then the step's
  ```
- So adding a property is a table line, its parse in each backend's one parse at the boundary, and its matrix cells, plus its rule and its test.

### Phrases

(Dickson, 2026-11-28)

- The English source file is generated from phrases defined where they are spoken: `msg!` with a key and the English text, its placeholders checked at compile time.
- Other languages keep their own translated Fluent files, maintained by translators. NVDA's translations are never imported.
- The build checks each language's file against the English keys, failing on a missing or an unused key.

### Worked examples

Speak a UI Automation toggle button's pressed state. NVDA says "More options toggle button pressed" when the button's toggle state is on. The change: `ToggleToggleState` in the property table if not there (a shared declaration); the outpost's parse of the property into `State::Pressed`; and in Core's announcement feature, the role rule that makes a toggle button with a toggle state say "toggle button", the state's place in `STATE_ORDER`, the `msg!` phrase "pressed", one record test from the `Node` fixture, and a scenario in Explorer with its recording and snapshot.

Speak the focus's new name when it changes. NVDA's `event_nameChange` speaks the name when the object is the focus (`NVDAObjects/__init__.py` 1409 to 1411). The change: `Name` added to the properties the focus feature's `Follow` step registers, data in the focus feature; and a new entry kind, `NameChanged`, which supersedes a queued `NameChanged` of the same node, by a tag of the node and the kind, if the parity entry says NVDA does, whose `foreground_changed` keeps the entry, and whose `run` reads `cx.read(|c| c.versions.is_committed(node))` and says the name through the announcement feature's name-only function with no read, since the item carries the value; its line in `features.rs`; a record test; and a scenario in which an application renames its focused button.

## Guards from the pre-mortem

[premortem.md](premortem.md) ranked the bug classes this design's own mechanisms invite. A guard is adopted when it covers a case that realistic use meets, at modest cost (Dickson, 2026-11-28); each adopted guard is written in the section of its mechanism above:

- world capture's raw calls and the scrub step ("World capture");
- the cited recording for every generated-world rule ("Line coverage and generated inputs");
- the position accounting table ("Parsing at the boundary");
- the ticket's drop answering its request and `IdRef`'s consumption ("Who owns a request", "Release by held views");
- interleaving and the window's liveness invariant ("The simulator");
- stages as a generated enum and the refused second ask ("Core's queue and its async rules", rule 2);
- the `Cancel` before an act and `not_after` ("An outpost");
- the common dump window and the mid-run dump's replay ("The trace");
- the long world's element-count assertion ("Invariants, checked every run");
- Wasmtime's NaN canonicalisation ("The simulator");
- the gate's classing of bugs that could not be mutants ("The measurement gate");
- one filter function, generated from the extension interface's types, for scope and the lock screen, and a bound on in-flight network imports per extension instance ([extensions-design.md](extensions-design.md));
- reports and ratchets: held-view size and time per message at the worst case, cache-request property counts, overtaken utterances, and worlds a change invalidated, re-recorded only with a reason.

Dropped: `Fresh<T>` wrapping every read, since queue first removes the case it guards; the element struct's size as a ratchet, since per-read types grow only with what a feature reads; outcome-rule match counts, until the outcome-rule form is settled; declared bounds on the ids each record type may name, since the long-world assertion covers the realistic leak; and an SDK guard deferring cancellation to the end of a marked block, until third-party extensions' SDK is designed. Commands cancelled by holding hooks are accepted and logged under their module ([extensions-design.md](extensions-design.md)).

## How later phases fit the skeleton

What each later phase adds to the skeleton's mechanisms. The phases' work and order are in [the roadmap](../../roadmap.md).

### The extensions phase: extensions

- A host is a peer served by `Serve(Role::ExtensionHost(id))`. Core calls every hook, and reads go through Core (ADR 0003, "Extensions", Dickson, 2026-11-12).
- A hook call is a standing host step, `Call { hook, lane, args, deadline }`, whose items are `Effect` (speech, tones) and `Wants(batch)` and whose `Final` is the verdict. Core answers a `Wants` with a one-shot `Resume { call, results }` step naming the open call. Ending the entry cancels the call's standing request, which ends the lane's suspended guest, so a suspended guest always belongs to a request (Dickson, 2026-11-28).
- Straight-line code on both sides: in the guest, `node.name()` or `focus()` is an ordinary blocking import, and the host's lane suspends the guest and sends `Wants`. Each item goes to the call's one owner: a holding call's entry, the front, takes its own, since a job queued behind that front would never run while it waits; any other call's go to the instance's lane, whose handler pushes the jobs that judge them in turn ("Core's state"). How that entry waits on a standing step's items, which `cx.ask` refuses since its ticket resolves once, is open for the extensions phase ("Open"). There is one read outstanding per extension.

- What it may ask: a batch from the shared step list, parsed at the boundary into a `CheckedBatch` against the component's derived capabilities and its application's boundary; a step outside them is refused, never sent. The nodes it holds are named by the instance's record in Core, so the held view keeps them until the instance ends or the outpost does.
- Rules as data: the listener's part rides in the desktop follow's filters, so a new rule generation is an update of that follow's filters in place ("What each ask means"). Every other rule is applied in Core to answers.
- The rest, instances, the `Instance` step and the extension records, is [extensions-design.md](extensions-design.md)'s.

### The extensions phase: the synthesizer host

- A host served by the supervisor, whose asker is the speech process's root, not Core. `Speak` is a standing request, whose items are marks and PCM chunks and whose final outcome is done or cancelled; cancel is `Cancel`, so every `Speak` ends once by the protocol's single ending.
- The speech process's pipe to the host joins the generic messages, tentatively, to be revisited in the extensions phase (Dickson, 2026-11-28). The C interface `verbatim_synth_v1` is a public contract and does not change.
- Speech-text stages, such as a translator, run in a host of their own that only the speech pipeline asks, with a context the speech pipeline owns (the utterance and its marks). Core's queue never waits on a translation (Dickson, 2026-11-28).
- Verification: generated tests against a model of the pair are simulator runs with the host's pure command module as its process.

### The product phase: hung and flooding applications

- Hung calls: a job that never completes, abandoned by Core's `Cancel`. The ghost window is world data that a recording captures.
- Floods: the listener merges waiting events by the model's table, before their calls are made, as NVDA's UI Automation limiter does (`rateLimitedEventHandler.cpp` 30 to 97, ruled 2026-11-19), and items beyond the window are held there; an outpost does the same for follows. The window over `handled` is the one bound ("Messages", Dickson, 2026-12-04).
- Verification: the simulator's flood fault at measured rates, against NVDA with its limiter on (harness rule 11).

### The browse phase: the in-process helper and browse mode

- The helper is part of its outpost (`docs/roadmap/browse.md`, "The injection helper"). The outpost's `Workers` gains a helper slot, `Absent(reason) | Loading | Ready { helper_gen, channel }`. Absence is a fact of the application with its reason, so a request the helper would serve is answered another way or `Refused(Unavailable)`.
- The helper's objects are `Element`s with `Backing::Helper { helper_gen, id }`. When its channel closes, every element with that `helper_gen` goes, and any later ask naming them is answered `NotThere`.
- The helper's posted work cannot be withdrawn, so it is a job that may never complete; a stop drops only the answer.
- A buffer kept in the helper is a helper-held object that Core's document record names, released when the document leaves. A buffer kept in Core is a fact record.
- A second lane is a second `WorkerSlot` in the outpost.
- Verification: the recorder captures browser documents as "Coverage of the accessibility APIs" lists, and browse mode's parity is a corpus check against NVDA's own buffer builder in the oracle. Where the reading position lives, the second lane, and the helper's trust boundary are Dickson's, in the browse phase.

### The installation phase: the secure desktop

- The secure instance is a whole second skeleton, with its own Core, listener, outposts and supervisor, and no control plane. Nothing is shared, so the skeleton needs no change. Desktop switches are items of the listener's desktop follow; the input desktop and the lock state are Core's `Foreground` facts.
- A recording of the secure desktop needs the recorder to run with UIAccess there (Dickson, 2026-11-28).

### The remote phase

- A remote key is injected and enters through the keyboard hook like a local one. Speech mirroring taps Core's `Say` effects after the speech manager's fence, in the shell. The session is a record in Core's `Features`, its transport a shell thread of its own; it is not a peer, since Core asks it nothing.
- Verification: the simulator injects remote keys as key inputs, and mirrored speech equals local speech, an invariant.

### The office phase: applications' object models

- An object-model handle is an `Element` with `Backing::ObjectModel { source, id }`, named by a Core record like any other.
- A named program run whole in the outpost is a step; whether each program is its own step kind, or one `Program(name)` step, is Dickson's, in the office phase.
- An application's own event source, such as PowerPoint's sink, is a standing request whose registration the root re-issues as a job when the worker is replaced.
- Verification: beyond classic Word's and Excel's helper paths, the object models rest on the desktop suite and captures until each has its own recorder and stand-ins (not estimated).

### The braille phase

- Braille output is a Core effect, `Show(region)`, to the braille driver's host, a peer served by the supervisor.
- The display's state (what is shown and its anchors) is a Core record. The anchors are named by that record while shown, so the held view keeps them until the region is replaced.
- Display gestures are items of a standing request Core opens on the driver host, so the driver tells nothing unasked.
- Verification: headless NVDA replaces the `braille` stub with NVDA's braille handler and its no-display driver, and compares regions and cursor position per step.

### Profiles and the highlight

- The profile stack is a Core fact. The switch is a stage of the focus entry, and a read carries its settings in the request.
- The highlight reads only rectangles that answers carry.

## Sizes

Today, measured with `wc -l` at 7e981e21:

- Product: 224,149 lines, inline tests included: Core 68,649; model 16,083; outpost and its logic 19,104; listener and its logic 11,674; supervisor 4,047.
- Tests in `tests` folders: Core 21,496, mockapp 38,470, outpost logic 3,280 and supervisor 3,351.
- Tools: `verbatim-e2e` 28,866, `verbatim-agent` 11,633, mockapp 10,721.

NVDA, in the pinned source: 188,358 Python lines; 144,392 without its app modules, global plugins, synthesizer drivers, braille display drivers and GUI; the focus slice's functions, 1,030 lines.

The skeleton with the focus slice, all estimates:

| Part | Lines |
|---|---|
| Model: messages, steps, tells, held views | 900 |
| Core: peer and application records, queue, async driver, wakes and the two monitors' dispatch, stages, tickets, abort causes, the plain answerer | 2,900 |
| Core: the focus slice (judging, line, announcement, foreground) | 2,300 |
| Outpost: root, workers, executor generic over `Platform`, `Withdrawn` | 2,350 |
| Listener: root, `ListenedApp`, pending foreground, executor | 1,800 |
| Supervisor, with spares kept apart, readiness being Core's | 1,950 |
| Code generators: the per-read types from the property table, the typed-answer derive both ends share, `#[derive(NamesIds)]`, `msg!` with its generated English file, the `Entry` delegation's `macro_rules!`, and the model's `Plan` with its handles (Claude, 2026-12-04) | 1,600 |
| Product total | about 13,800 |
| Unit and record tests | 4,000 |

Today's event queue alone is 4,036 lines without tests (at 671aa993), and today's supervisor 4,047, of which launching, job objects, backoff and spares remain, which sets Core's machinery and the supervisor's figures. The process machinery has no counterpart in NVDA. Core's rules for the slice are about 2 times NVDA's lines, meeting the goal; the whole is about 13.5 times, against about 15 times for today's slice, because of the process split, which is ruled, and the generators, built once.

Verification tooling, all estimates:

| Part | Lines |
|---|---|
| World capture in the readers: added lines, on top of the 3,134 reused from `verbatim-event-record` | 3,300 |
| The trace in every process's reducer, its dumps and their replay across processes | 700 |
| World format, server with text models, C interface | 2,700 |
| The real-API matrix's tests for the slice, with the remote-program contract suite and its build check | 1,500 |
| World capture's hooks inside recorded applications: GDI, IMM and TSF | 800 |
| List-view rebuild with its read-back check, and the display model's redraw | 600 |
| Word and Excel fact models (about 745 lines measured in the experiment) and their recorder | 1,200 |
| Simulator: scheduler, choices, shrinking, invariants, world-change check | 2,500 |
| Comparison, fingerprints, snapshots and their checks, outcome rules and entries, snapshot rule | 1,300 |
| NVDA harness in Python for the slice: strict stand-ins, clock and baton scheduler, full pump, synthesizer stand-in, both capture streams, the gated limiter, the no-leak check, registration filter, live reads | 4,400 |
| The measurement gate: corpus tooling, mutant runner, report | 500 |
| xtask checks: sealing, `!Send`, stages, snapshots and coverage | 500 |
| Total | about 20,000 |

The experiments' own code is the start of the harness line: 11,379 lines of Python across 65 files, with three copies of the stand-ins at about 660 lines each, which merge. The stand-ins beyond the slice, where the R2 class's roughly 37,600 lines of NVDA wait, are not estimated; they grow with the features that need them, and the measurement gate decides how far they are built.

## Limits

- World capture samples an application's state after each event, so a value that changes for less time than one read lasts is lost. Generated worlds cover those races, judged by NVDA's own code.
- NVDA's polls after a key observe the application's reaction to a key NVDA let through. A world can only replay the reaction it recorded, so a key that NVDA blocks but the recording delivered makes the rest of that world diverge; only a live run shows the difference.
- Remote operations are never run in the replay; the contract suite proves the ordinary-call path against the real core instead. For NVDA they matter only in Word and in browse mode's heading search.
- Applications' object models beyond classic Word's and Excel's helper paths are outside what the recorder captures. Loading NVDA's in-process helper works only on x64.
- A value carried across a wait, read from a monitor or before "run what's pending", is not rejected by the compiler; only the world-change check catches it.
- Until the rewrite's shells exist, the new code has no end-to-end coverage; the simulator, the replays and headless NVDA cover it in that period.
- Events told by an outpost and by the listener have no common order in Core, as NVDA's UI Automation and MSAA events have none in NVDA; where they race, the outcome is judged against NVDA's set by the outcome rules ("Comparison", Dickson, 2026-12-04).

## Open

- The prototype's slice, and the order of work within each phase. The phases and their order are decided (`docs/roadmap.md`).
- The text interface ([text-interface.md](text-interface.md)): where NVDA's formatting memory lives, decided in the product phase; and whether `ReadText`'s `movement` and `whole` fields stay, decided by the terminal design.
- The scenario format, the recording's markers, named fixtures, the runner's walk of feature folders and the real-API matrix's file are designed in [scenarios.md](scenarios.md) (Claude, 2026-12-03); the scenario and recording formats become public contracts in the extensions phase, with Dickson's approval then.
- Extension API additions, decided at their phases.
- Scope questions: vision provider modules and speech observers.
- When the rewrite is ready for daily use.
- The terminal model's `owed` field shape (Claude's).
- The cost of full world capture in live runs, to be measured.
- The outcome-rule form: general predicates tied to rulings, judging generated worlds, with per-step entries only for one-off cases, and the snapshot-difference rule class. Open by Dickson's choice (2026-11-28), revisited during implementation with worked examples on real cases.
- The names "trace" and "world capture", Claude's, pending Dickson's preference.
- The changes to `CLAUDE.md` and `REVIEW.md` this design names ("How the port is run", "Scenarios and recordings"), Dickson's to make.
- Reference sections generated from the code: not now, revisited later (Dickson, 2026-11-28).
- An option, not decided: a real-use loop, Dickson's own day-to-day use of Verbatim with the trace always on and world capture switched on when he turns it on, each divergence or defect it finds becoming a recorded world and a permanent replay case.
- Not yet estimated: the Java recorder and stand-ins.
- The wait by which a holding call's entry takes the call's `Wants` items and its verdict, a new wait beside `cx.ask` or a call split into one-shot requests (Dickson's, at the extensions phase's design).
- Call-scoped guest handles for the extensions phase: whether a host's ids live only for one call, so an instance's `Holding` report and its `held` set go (Dickson's, at that phase's design; [extensions-design.md](extensions-design.md), section 6).
