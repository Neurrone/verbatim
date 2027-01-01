# ADR 0007: The rewrite

## Status

Decided on 2026-12-03 by Dickson, and the process layout on 2026-12-07. Each decision is his unless it is marked "(Claude, <date>)", and a decision made on another day keeps its own date.

This record keeps why Verbatim is rewritten and how: the problem, the goals, the options weighed for each part with why each was taken or rejected, the decisions, and the limits accepted. How the parts work today is in the [design pages](../../explanation/design/readme.md) and the crates' own documentation. It amends [ADR 0003](0003-readers-tell-core-asks.md) in one place: what Core's inbox applied at once is taken at once and applied in turn ("Input handled out of turn"), and a window's destruction is not passed on to the outpost ("How Core asks the readers"). It replaces [ADR 0004](0004-focus-validity.md)'s rejection of NVDA's pump. [ADR 0008](0008-verification-without-recordings-of-nvda.md) replaces the parts of "Verification" that recorded NVDA. Every other decision of ADRs 0001 to 0006 stands until a later record replaces it.

## Why rewrite

The defects kept coming from the same few causes:

- Facts were copied between processes, so a reader acted on its own copy of something Core owned.
- Flags and bookkeeping were kept beside a lifecycle, where one value should have named the state.
- There were two ways to do one thing, which disagreed in some sequence.

Each fix added state that the next sequence broke. Development was slow too: a behaviour that crossed a process boundary cost several times NVDA's lines for it, and most of NVDA was still ahead.

- Simplify the code in place, as [the simplification review](https://github.com/Neurrone/verbatim/blob/be4abe82f/docs/simplification-review/REPORT.md) recommended. Dickson first ruled for it, then rejected it: by the review's own assessment it makes the code more honest but does not make the next behaviour cheap. Its warning, that another re-architecture would leave the remains of the old design, is met by deleting the old crates.
- Rewrite, keeping the process split and porting each area against NVDA. Taken. No gate stops it; a gate decides only how far its verification is trusted or grown.

## The goals

- Correctness against NVDA, and development speed. Both are critical.
- Readable feature code: it reads as plainly as NVDA's Python, so that a behaviour can be checked against NVDA's source line by line.
- Size: a feature is judged by what it adds, in every crate, to the code that exists: about two times NVDA's own code for the same behaviour (Dickson, 2026-12-26). What it adds for later features of its kind to use too, such as the first change of a property bringing the type and the lists of all such changes, is shared code, counted apart and reported beside the ratio, as is code that does something NVDA does not, such as a remote program written for speed. There is no file-count target, because a fair count depends on the behaviour's scope. A new message type for a feature is acceptable when it is cheap, since it buys compiler checks.
- One way per pattern: where two mechanisms could express a pattern, one is removed, or a rule says which one applies.
- Extensions: built-in and third-party ones are written against the same model, tested against real NVDA add-ons.
- Least verification: as few test lines and as little time as possible, without losing coverage.
- Real API calls tested, since many bugs lie there.
- Performance: [the budgets](../performance.md) did not change with the rewrite.

## Where the work happens

- New crates beside the old, in the same tree. Rejected: the old Core and readers are to be gone from the line agents work on.
- A long-lived branch, with main frozen. Rejected: every workflow, check and rule assumes main, so a branch would work around each for its whole life, and keeping main untouched buys nothing once no gate stops the rewrite.
- On main, with the old product kept on the `legacy` branch and at the `pre-rewrite` tag for checking against. Taken. The old Core and readers were deleted in the commit where the last kept crate moved off them, so main built at every commit (Claude, 2026-12-03).

The roadmap's outstanding milestones became phases of the rewrite.

## The processes

The readers stay in processes of their own, under the constraints of [ADR 0002](0002-no-screen-reader-per-outpost.md) and ADR 0003: a UI Automation call cannot be cancelled, so only a process's exit reclaims a stuck thread; an element cannot leave the process that received its event; and the desktop-wide focus registration stalls with hung windows, so only the listener holds it.

- The readers as threads in Core, or one process for all of them. Rejected (Dickson, 2026-11-02): all of a process's UI Automation events pass through one worker thread, so one hung window named in a focus event, or one application's flood of about 10,000 events a second, stops the events of every application, and a crash inside UI Automation ends the whole process ([Faults in UI Automation](../uia-bugs.md)). A process per application costs about 2 MB and 3 wake-ups an event for each.
- A supervisor process that launches, contains and ends every child, and a speech and audio process of its own, beside Core. Rejected. A child's state had two holders, Core and the supervisor, and every start crossed between them. Every utterance and speech mark crossed a pipe, and the end of the speech process restarted Core anyway.
- Core's process launches, holds and ends its children, and speech runs in it. Taken:
  - The processes are the guardian, Core, the listener, one outpost per application, and the hosts of synthesizers and, once built, of other extensions. While a run is recorded there is also the recording process, `verbatim-recorder.exe`, which the guardian starts, so that it outlives Core ([Recording and replay](../../explanation/design/recording.md)).
  - Core's shell creates each child's pipes and job, starts it and learns of its exit, so the one record of a child is Core's.
  - Speech is a reducer on its own thread, with its own audio thread and no shared locks. Synthesizers run in hosts Core launches.
  - The GUI stays in Core's process, and talks to every other reducer by posted messages of plain serializable types.
  - The listener is the one watcher of windows, and Core's shell of programs' exits.

The cost: a fault in speech or in an audio driver lands in Core's process, and restarts Core.

NVDA's core behaviour may be ported into Core, a logic crate under the GPL.

## How a feature's control flow is written

- Explicit state machines: each wait point a named state, with a transition table. The compiler checks every transition, and a paused feature is plain data that a dump shows. Rejected for feature code: a chain of requests does not read top to bottom, the states multiply with the features, and no existing crate fits.
- Async functions, run one at a time from Core's queue, the compiler splitting each at its waits. Taken: a feature reads top to bottom like NVDA's script. The price is that a paused job is not data, so a dump is an input log and a replay, not a saved state.
- Continuations composed from generic waits, each feature returning a wait and the phase to resume at. Rejected: it still needs a hand-written phase per wait, splits a feature across functions, and needs more infrastructure than the async reducer.
- Behaviour as declarative data, run by generic engines. Rejected for Core: the specification language becomes an inner platform, each NVDA shape outside it is an engine change, and much of NVDA's behaviour stays code anyway.
- A macro that turns a sequential function into a saved state enum. Rejected: nothing on stable Rust does this, and building it is the largest risk of all.

Decided:

- Core's jobs are async functions run one at a time from its queue. They wait only through `cx.ask` and Core's approved waits, and tests drive whole jobs. The step-runner is one small module, so a later switch to state machines stays cheap.
- Two approved waits are "run what's pending", NVDA's nested event pump, and a wait for blocking work on Core's own side, such as the clipboard or slow shell calls.
- NVDA's pump is ported whole (2026-12-09), as [Core's pump, drain and waits](../../explanation/design/pump.md) describes. Reason: NVDA judges a batch of MSAA events with calls and falls back to an older focus when a newer fails, which no rule judged at each arrival can match. The drain's calls are made from the running job.
- A job may sleep, read its step's time, and ask for work after a delay in NVDA's two kinds, `core.callLater` and `wx.CallLater` (2026-12-09). Reason: NVDA's main thread waits in loops and orders work by delays, and each loop is then written as NVDA writes it.
- Behaviour that outlives one job, such as say-all, terminals, progress bars and browse documents, lives in records.
- Extensions use data for what data can state, rules that Core and the listener apply with no crossing, and code only for what a rule cannot say ([the extension system](https://github.com/Neurrone/verbatim/blob/main/docs/design/extensions.md)).

## Values that go stale across a wait

While a job waits for an answer, other inputs arrive, and a value it read before the wait may no longer hold.

- Holding all updates until the running job finishes. Rejected: a wait on a hung application can last seconds, and every input would be held with it.
- Re-reading after every wait, as a rule held by review. Rejected as the only guard. It stays the ordinary way to use the outside world after a wait, as NVDA does between two of its calls.
- Sealed carries: only types on a closed list may cross a wait. Not adopted: the one harmful case found was a record edited out of turn under a waiting job, which queue first removes at its root, and carries would add a trait, a derive, a checked list and a block around every wait.
- A split between values Core decided and values it observed, with inputs out of turn reaching only the observed ones. Rejected: a field's wrapper does not prove its class, its views and dispatch are much generated code, and it keeps three facts in two copies each.
- Queue first, with monitors. Taken, because NVDA queues every change to its state but for its queue's own bookkeeping, the judgements its input thread makes at a key's arrival, and the terminal's monitor:
  - Only the running job writes Core's records. Out of turn, only the reducer writes its own: tickets, timers, peer links and generations, and the queue's arrival bookkeeping, the unsent keys among it. A key's arrival judgements are stamps on its entry.
  - A late result (an answer to a record's request, a watched event, a time or a speech mark) becomes the job it was given, and a record keeps its ticket, whose drop cancels it even with the job in the queue (Claude, 2026-12-05). So a job that runs is still wanted. Queueing a wake that named the record was rejected: each feature had to work out which of its waits a wake was for.
  - Two monitors act out of turn, each the only writer of its own state, which jobs only read. The terminal monitor owns every terminal's model, because NVDA reads a terminal on a thread of its own, and a read held behind the queue's front would speak output that NVDA's cut silences. From the extensions phase, an extension instance's call lane carries its calls, because a host's read must not wait behind the entry whose hook asked it; every judgement on Core's facts is still made in turn.

So a value read before a wait on a reader or on blocking work still holds after it, for every record but a monitor. The jobs that "run what's pending" runs inside a wait may change any record. The compiler does not reject a value carried across such a change; the world-change check finds it where a test or a recording makes the change.

The cost is latency: a record's follow-up to an answer or a due waits behind the entries ahead of it, bounded by the front's due, as everything NVDA queues does.

## Where state lives

Each owner's record, such as `Application` keyed by process, holds every fact Core keeps about that owner, with one map and one removal at the owner's end. Separate top-level maps keyed by owner were rejected, since they must be removed from together, which is a copied lifecycle.

Inside a record (Claude, 2026-12-03):

- Per-feature maps outermost. Rejected: a request in flight was paired with the state awaiting it by a number stamped on both, and a forgotten check applies a stale answer.
- The lifecycle outermost, as one enum, each variant holding the fields valid in it. Taken. A request in flight lives in the variant that awaits it, so leaving the variant drops its ticket, and the drop cancels the request.

Facts about the focused control:

- A record for each feature, stamped with the focus commit's generation. Rejected: each is a second place that must follow the focus's lifecycle, and each check of a stamp can miss.
- One variant per kind of control. Rejected: a control has several behaviours at once, as NVDA composes a terminal from a terminal's, live text's and editable text's classes.
- Kept with the control in the committed focus. Taken. Each entry of the focus's ancestry keeps the facts of the control's behaviours in a `Composed`, and is dropped when the control leaves the ancestry, so those facts end with it.

Invalid states are unrepresentable across every record (Claude, 2026-12-03), a value that stood for "missing" at the readers' boundary included. The cost is more types and nested enums to learn, contained by nesting them inside one feature's module. Some invariants that span records stay checked at run time, each by an owner's end, an id checked on arrival or a whole-run check, never by a lookup that can silently miss; [the state plan](https://github.com/Neurrone/verbatim/blob/main/docs/porting/state.md) lists them.

## Input handled out of turn

- At once, as ADR 0003 ruled for answers, timers, foreground and lock changes, readers' ends, a desktop switch and the speech cut. Rejected: the inbox edited Core's records while a job waited on them, the one source found of a record changing under a waiting job, and NVDA's own state does not change while a script runs.
- Taken at once, applied in turn, as NVDA does. Taken:
  - A key's speech cut is a queued job, as NVDA queues it (`nvda/source/inputCore.py` 594 to 603), and say-all stops inside that job.
  - A desktop switch is a queued focus. A caret key's wait that drains it ends silently at that pass, and no other wait ends.
  - A foreground or lock change, a reader's end and a late result are each applied at their turn.
  - Four things still act at once, on the reducer's own records: the front's own answer, a joining command's withdrawal of a caret key's pass, the ends of a peer generation, and a held key's 150 ms release.

## How Core asks the readers

- A typed message for each kind of question. Rejected: every feature built its own crossing, where most of the old code above NVDA's size went.
- A named procedure for each read, run whole by the reader. Rejected: Core would no longer be the only judge, and Core and extensions would ask in two forms.
- Declarative views that the readers keep current. Rejected: the reader becomes a second interpreter of what Core wants.
- The generic batch of steps (`Op` in `verbatim-protocol`). Taken.

Decided:

- Every question goes through the generic batch, each pass of a caret key's wait included. UI Automation remote programs are an execution strategy for batch steps, not a separate form.
- Named requests are the exception, only for what cannot be a step. Extensions ask with the same steps and named requests as Core.
- Dickson approves every new batch step.
- The listener walks a kept element's ancestors by plain calls, never by a remote program, because UI Automation can hang when two processes run remote operations at once.

The protocol's edges each keep one mechanism:

- **A flood** is bounded by a window over the `handled` count of the held view, which every message obeys; Core opens a full window with a bare `HeldView` message. An exemption for foreground and focus tells was rejected, since it reorders a reader's pipe (Claude, 2026-12-04). A credit count per standing request was rejected as a second record of the same messages.
- **A late answer** is logged and dropped. Answering it with a cancel was rejected: whatever ended the request already sent one, and pipes neither drop nor reorder.
- **Liveness** and a reader's vitals are one round trip, `Ping`, answered whatever the reader's workers do. The harness's idle report uses another ask, `Barrier`, which waits until no work is left. One ask for both was rejected: a check stuck in a frozen application would end a listener that works for every other. A probe by another process was rejected as a second route for one fact.
- **The listener** always listens, from its start to its end, to the fixed kinds Core's drain reads (Claude, 2026-12-12). A subscription opened as a `Follow` and changed in place was rejected: it needs an opening, an ending and a check that each event came under it, none of which says anything about the listener. So was a new follow replacing the old at a filter change, which dropped events told under the old number.
- **A follow** is an ask of its own, on its own and not inside a batch, whose one answer is its ending. Only a record asks one (Claude, 2026-12-05). A second number for it, opened by a batch with an answer of its own, was rejected: Core then had two things to track and cancel.
- **Following the committed focus** has one form: the commit opens its follow and drops the old one. A new follow naming the one it replaced was rejected: a focus withdrawn before its commit left the committed focus unfollowed.
- **A peer's end** is its pipe's end of file, after every message before it, and the child's exit code is the one report of why. It is applied in two halves: the generation's at the pipe's end, and its address's at the child's exit, which lets the next child of that address start (Claude, 2026-12-07). An end report on another pipe was rejected: it has no order against the peer's, so answers written just before the exit were dropped. A replacement started before the old child's exit was rejected: two children could talk to one application.
- **A window's destruction** is told to Core by the listener alone and not passed on to the outpost (Claude, 2026-12-08). An element gone with its window answers "not there" at its next call, and is released when Core's held view leaves it out.
- **An application's exit** has one teller, Core's shell, which already waits on its children and lives as long as Core. Core then tells the listener (Claude, 2026-12-12).
- **Every key** has one sender, Core's process. The outpost sending the held key, reading the caret and polling as one request (ruled 2026-12-03) was rejected: two senders of one key stream reorder keys, so Down, `a`, Down typed fast put the `a` on the line below, and the mechanism failed three review rounds.

## What lives in Core and what in extensions

These rulings stand ([the extension system](https://github.com/Neurrone/verbatim/blob/main/docs/design/extensions.md), "Goals, and where the line lies"):

- Anything an NVDA add-on could implement through Verbatim's extension API is an extension.
- A correction for one application, or for a UI framework's bug (.NET, WPF and the like), is an extension and not hard-coded in Core, wherever NVDA keeps it (Dickson, 2026-12-24). Reading a kind of control through Windows calls, such as Scintilla, may stay in Verbatim. The question to ask: if the application or framework were fixed, would this code go?
- Built-in extensions are always on, as NVDA's own application modules are with `--disable-addons`; turning extensions off means the installed ones (Dickson, 2026-12-24).
- An extension refuses a focus by a rule that Core judges before the commit, not by code (Dickson, 2026-12-24). Code there would hold that focus, and the speech of the next key, for a call to another process.
- The exception is a built-in rule that names only what the event itself carries: the listener may judge it as the event is heard, before any call into the application (Dickson, 2026-12-24). A program such as Excel, which some events can freeze when it is asked about them, is then never asked. An installed extension's refusals are all judged in Core, so Core sees and can report every one.
- What add-ons build on stays in Core.
- Anything on the hot path stays in Core, since every hook is a crossing to a host and back, and each read it makes is two more.

So commands such as Report title are extensions, and by the same test so are NVDA's app modules for the Windows inbox applications.

Two options for Core's size were weighed:

- Keeping NVDA's own placement, where every global command is core. Rejected by the rulings above: a command an add-on could write is an extension, so Verbatim's built-ins are written against the interface third parties use.
- Keeping Core as small as possible. Taken.

Decided:

- [The port list](https://github.com/Neurrone/verbatim/blob/main/docs/porting/port-list/readme.md) classes every piece of NVDA's functionality as Core or extension. The extension design is audited against what each built-in needs, and additions to the extension interface go to Dickson.
- Whether Core shrinks further is decided later: the review and navigation commands, say-all's commands, the status bar, previous and next command, toasts, and help balloons. It depends on which additions the extension interface needs, and on whether those serve other extensions.
- Synthesizers, built-in ones included, are extensions, and every synthesizer passes one contract suite.
- Built-in extensions are in the GPL tier. Each keeps its strings in its own `locale/` folder, as an installed extension does (Claude, 2026-12-03).
- Added to scope: MSAA live-region change events; and NVDA's handling of particular kinds of window, as extensions where that fits: the month calendar, Delphi, Qt, wxWidgets web views, the HTML Help keyword list, the Internet Explorer engine in HTML Help and other hosts, and Adobe Acrobat. AkelPad is out of scope.

## The speech reducer

How it works is in [Speech](../../explanation/design/speech.md) and [The audio device](../../explanation/design/audio-device.md). ADR 0006's rules for the audio thread are unchanged.

- Keep the old speech manager's shared locks, listed so that their count only falls. Rejected: each lock is a hand-off between threads, which ADR 0006 allows only where it cannot be removed, and two priority lanes could be speaking at once.
- One reducer with no shared locks, which holds the running synthesizer and its values. Taken. The speech settings ring and the per-profile speech values are Core's, so each value has one owner.
- Its inputs by the inbox Core uses, whose wake drains a whole channel. Rejected: something Core says could be taken ahead of a key's cut posted before it. One queue in which each packet is the item gives every poster one order. Taken.
- The reducer knowing the configuration profiles and choosing the synthesizer. Rejected: a profile's values would have two owners. Core merges the profiles and sends the synthesizers to try, in order, each with its final settings. Taken.
- A lane to the audio thread that answers the reducer, or makes it wait for room. Rejected: a stuck device would hold up a key's cut, and a replay would need the answers. The lane never waits, and what the audio thread did comes back as events. Taken.
- Another audio device chosen by way of the speech reducer. Rejected: it is more machinery for what the audio thread can do alone. Core hands the choice to the audio thread directly. Taken (Dickson, 2026-12-28).
- Speech going on on the chosen device from where it was heard, the new stream opened beside the old one. Rejected: a device is chosen so rarely that the loss of what plays does not matter, and each state of the old stream had to be carried over. The audio thread cuts speech and starts afresh on the new device. Taken (Dickson, 2026-12-28).
- Giving the synthesizer a long text whole, as NVDA does. Rejected: the first words would wait for all of it. A text over 1,000 characters goes in pieces, at the cost of a sentence's end heard where no better cut exists (2026-12-24).
- Taking back everything handed on whenever some of it is stale. Rejected: a valid utterance playing in front would be cut and said again. A range is dropped behind it instead (Claude, 2026-12-23).
- Going over to the configured synthesizer once it has started late. Rejected: the voice would change by itself. The one that started speaks, and Core says so.
- Speech kept for a device that returns, or played as silence while there is none. Rejected: it would be heard late, or seem to have been heard. It is lost, as in NVDA, and the next thing said tries the device again (2026-12-23).
- The mixer following each device's format. Rejected: every producer would have to learn of a change, and what waited would be converted again. The mixer has one format and Windows converts it, which a probe found to add under 1 ms (Claude, 2026-12-23).

## How the source is organized

- By layer: rules, records, phrases and tests each in folders of their own. Rejected: one behaviour's change touches every folder.
- A crate for each feature. Rejected: Rust's enums are closed, so the queue's entries would live in a crate that feature crates cannot name, and Cargo rebuilds every crate that depends on a changed one.
- By process alone. Kept, since the tiers and the process split require it, but not enough inside Core.
- The old layout. Rejected: machinery and features mixed in one flat folder, the terminal's logic split across two crates, and scenarios far from the code they test behind a central registry.
- A mix. Taken:
  - Crates stay split by process and tier, and the readers by accessibility API.
  - Core is three folders, `features/` (what users hear and do), `control_behaviours/` (what kind a control is, and what differs for it: NVDA's `NVDAObjects/`) and `machinery/` (what both stand on) (2027-01-01), and built-in extensions live in `extensions/builtin/<module>/`. [Where NVDA's code goes](https://github.com/Neurrone/verbatim/blob/main/docs/porting/map.md) lays them out.
  - `machinery/` has seven folders that say what they hold: `jobs/`, `reducer/`, `requests/`, `processes/`, `settings_apps_and_rules/`, `focus/` and `commands_and_events/`. What a job holds, the control and text it asks about, and Core's saved form stand beside them. They are folders and not layers: the compiler checks no order among them. A part becomes a crate when it has one job, hides its insides and is not a few lines; how many files the change touches does not count (Dickson, 2027-01-01). By that test the work queue becomes `verbatim-jobs`, and the rest of Core stays one crate.
  - Each feature or module folder holds its code, record, phrases, tests, scenarios, recordings and snapshot, and the scenario runner finds scenarios by walking folders.
  - One central `features.rs`, plain hand-written Rust, declares the enums that features extend, at 2 to 4 lines per feature. Registration spread over modules was rejected because it gives unordered, open lists, which suit neither closed enums nor a deterministic replay. Trait objects were rejected because they lose the exhaustive matches that dumps, replay and merging rely on. A procedural macro was rejected because it would save only those lines, and hides the enums from search and error messages.
  - Terminal reading moves from `verbatim-text` into Core's `features/terminal/`, so the terminal has one home. Not built yet.

In place of a file count, a change is measured by two figures: its outside touches, the files edited outside the homes of the behaviours it changes, with shared declarations counted apart; and its spread, the homes it touches against the files NVDA touches for the same behaviour.

Per-read types stay: a feature declares the properties a read asks for, and a generated type holds exactly those, so reading a property that was not asked for does not compile.

## Verification

Each layer covers one kind of fact: compile-time checks, structure, such as sealed records; record tests, a rule's combinations; Core's rig, Verbatim's own interleavings and failures; Verbatim's recordings, replayed, speech in real applications; the real-API matrix, what Windows and applications answer; and live scenarios, what only a desktop shows. [The testing standard](../testing.md) governs every test.

NVDA's speech:

- As the expectation Verbatim must match. Rejected: pinning it failed across 80 scenarios (2026-11-21).
- As a reference beside Verbatim's own snapshot. Taken. CI checks Verbatim against its snapshot exactly, and each difference between the snapshot and NVDA's speech is explained by an entry in [the parity ledger](https://github.com/Neurrone/verbatim/blob/main/docs/parity/readme.md).

Keeping NVDA's references current:

- A scheduled job that takes every reference again. Rejected: it costs hours of desktop a week.
- NVDA as a scaffold. Taken: an area's references come down once Verbatim implements all of NVDA's functionality in it, from the port list.

Judging a live run:

- By comparing it with any of its worlds' snapshots. Rejected: it judges speech without the world that caused it, so a new world passes when its speech happens to match.
- By its own recording, whose replay must equal the live speech exactly. Taken.

Testing real API calls:

- Narrower live API tests. Rejected: no check made sure that every step, event and backend had a test.
- The real-API matrix. Taken: a build check fails a cell left unsettled.

Scenarios:

- One file drives NVDA's live run and Verbatim's, as separate runs, since only one screen reader runs at a time.
- An application counts as supported only once it has live end-to-end scenarios, but for Edge and WebView2 hosts, which have matrix tests alone ([the testing standard](../testing.md#web-pages)).
- Every scenario is replayed on every push and run live on Dickson's machine (Dickson, 2026-12-23). Recordings and scenarios are kept short to keep that affordable.
- The mixer and WASAPI are tested on this machine with loopback capture, and there is one local audible scenario family.

## Limits

Not measured yet: what a read by an extension costs in the program being read, which is most of what a hook takes ([the crossing's cost](https://github.com/Neurrone/verbatim/blob/main/experiments/what-calling-an-extension-costs/readme.md) is a small part of the 10 ms budget); and the build time of the feature-folder layout.

The rewrite is ready for daily use when it meets the roadmap's milestone, full web with every feature of the old product restored (Dickson, 2026-12-27).

Still open:

- The outcome-rule form, general predicates tied to rulings with per-step entries only for one-off cases: open by Dickson's choice (2026-11-28), and revisited with worked examples.
- For the extensions phase, listed in [its file](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/extension-host.md) under "Waiting for Dickson": how a holding call's entry takes the reads it wants, guest handles that last one call, vision provider modules and speech observers.

Accepted:

- A focus that arrives during the reads after the caret has moved ends them, where NVDA says the line first, since it checks for a pending focus only before those reads (`NVDAObjects/behaviors.py` 254 to 257).
- A job can lose an object it has just read, and say nothing, if a newer request for another window of that program gets stuck before the job's next question.
- Blocking work of Core's own that has started, such as a clipboard call whose owner hangs, holds the queue until it completes or the user leaves the focus's window; with no focus, until `HANDLING_DEADLINE`. NVDA's synchronous copy freezes it in the same way (Claude, 2026-12-04). Each piece that another program can hold runs on a short-lived thread of Core's shell (Dickson, 2026-12-29), so that a program that never answers does not hold Core's thread, and Core goes on once the user leaves; a second use of the clipboard meanwhile fails at once. Once a check, made each half second, has seen that the user left, the job says nothing more of it; an answer that comes before that is still said.
- What happens between a listener's end and the next one's registration is not heard, such as an alert; only the programs that closed are told. A listener whose registration takes longer than a due time (`HANDLING_DEADLINE`) is run again, and could be so repeatedly; with the program in front stalled, registering took about 6 seconds ([the experiment](https://github.com/Neurrone/verbatim/blob/main/experiments/the-listeners-registration-waits-on-the-foreground-application/readme.md)).
- Events from an outpost's pipe and from the listener's have no common order in Core, as NVDA's UI Automation events and its MSAA events have none in NVDA. Where they race, each outcome NVDA could produce is allowed. A single required outcome was rejected, since the process split cannot order the two without holding one reader's tells.
- A crash of Core leaves the tray icon until the taskbar redraws it; the next Core adds its own (Claude, 2026-12-10).
