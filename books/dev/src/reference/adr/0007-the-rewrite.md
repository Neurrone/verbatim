# ADR 0007: The rewrite

## Status

Decided on 2026-12-03 by Dickson, and the process layout on 2026-12-07. Each decision is his unless it is marked "(Claude, 2026-12-03)", and a decision dated earlier keeps its own date. [The rewrite's design](https://github.com/Neurrone/verbatim/blob/main/books/dev/src/reference/adr/0007-the-rewrite.md) holds every decision as it stands, with the mechanisms it decides; once they are built, the design pages and the code's documentation describe them.

This record keeps why Verbatim is rewritten and how. It covers the problem, the goals, the options weighed for each part with why each was taken or rejected, the decisions with their dates, and the limits accepted. It amends [ADR 0003](0003-readers-tell-core-asks.md) in one place: what Core's inbox handled at once is taken at once and applied in turn, so a desktop switch, a key's speech cut, answers, timers and the other inbox inputs no longer edit Core's records at once, and a window's destruction is no longer passed on to the outpost (see "Input handled out of turn" and "How Core asks the readers"). Every other decision of ADRs 0001 to 0006 stands until a later record replaces it. [ADR 0008](0008-verification-without-recordings-of-nvda.md) replaces the parts of "Verification" that recorded NVDA.

## Why rewrite

The defects kept coming from the same few causes:

- Facts were copied between processes, so a reader acted on its own copy of something Core owned.
- Flags and bookkeeping were kept beside a lifecycle, where one value should have named the state.
- There were two ways to do one thing: two routes for one event, or two mechanisms for one pattern, which disagreed in some sequence.

Each fix added state that the next sequence broke. Development was slow too: a behaviour that crossed a process boundary cost several times NVDA's lines for it, and most of NVDA was still ahead.

The two paths weighed were these:

- Simplify today's code in place: remove what no ruling needs, then finish the generic crossing ADR 0003 decided. [The simplification review](https://github.com/Neurrone/verbatim/blob/be4abe82f/docs/simplification-review/REPORT.md) recommended this, and Dickson first ruled for it. It was rejected. By the review's own assessment, the removal it found makes the code more honest but does not make the next behaviour cheap. Its warning that another re-architecture would leave the remains of the old design, as each rebuild in place had, is met by deleting today's crates on the line the rewrite is built on (see "Where the work happens").
- Rewrite, keeping the process split and porting each area against NVDA. This was taken, because the defects kept arriving by the hundred and development stayed slow under the simplification's plan. The simplification work is part of the rewrite, and the rewrite goes ahead with no gate that stops it. A gate decides only how far its verification is trusted or grown.

## The goals

These goals are named in every later section:

- Correctness against NVDA.
- Development speed. This goal and correctness are both critical.
- Readable feature code: feature code reads as plainly as NVDA's Python, so that a behaviour can be checked against NVDA's source line by line.
- Size: a feature is judged by what it adds, in every crate, to the code that exists: about two times NVDA's own code for the same behaviour (Dickson, 2026-12-26). What it adds for later features of its kind to use too, such as the first change of a property bringing the type and the lists of all such changes, is shared code: it is counted apart and reported beside the ratio, as is code that does something NVDA does not, such as a remote program written for speed. There is no file-count target, because a fair count depends on the behaviour's scope. How quickly a behaviour's code is found and changed is measured as "How the source is organized" says. A new message type for a feature is acceptable when it is cheap, since it buys compiler checks.
- One way per pattern: where two mechanisms could express a pattern, one is removed, or a rule says which one applies.
- Extensions: built-in and third-party extensions can be written against the same model. This is tested against real NVDA add-ons.
- Least verification: a change is verified with as few test lines and as little time as possible, without losing coverage.
- Real API calls tested, since many bugs lie there.
- Performance: the budgets are today's.

## Where the work happens

Three options were weighed:

- New crates beside today's, in the same tree. Rejected: today's Core and readers are to be gone from the line agents work on.
- A long-lived branch for the rewrite, with main frozen. This was ruled on 2026-11-28 and replaced on 2026-12-03. Every workflow, check and rule in the repository assumes main, so a branch would have to work around each of them for its whole life. Keeping main untouched in case the rewrite is abandoned buys nothing once no gate stops the rewrite. No release depends on main.
- The rewrite on main, with today's product moved to a `legacy` branch and a `pre-rewrite` tag, kept for checking against. This was taken. Today's Core and readers are deleted in the commit where the last crate the rewrite keeps has moved off them, so main builds at every commit (Claude, 2026-12-03).

All of the roadmap's outstanding milestones are absorbed into the rewrite, and the roadmap is rewritten as the rewrite's phases.

Goals served: development speed, and one way per pattern, since agents have one line to work on.

## The processes

The readers stay in processes of their own, under the constraints of [ADR 0002](0002-no-screen-reader-per-outpost.md) and [ADR 0003](0003-readers-tell-core-asks.md):

- A UI Automation call cannot be cancelled, so only a process's exit reclaims a stuck thread.
- An element cannot leave the process that received its event.
- The desktop-wide focus registration stalls with hung windows, so only the listener holds it.

Two layouts were weighed for the rest:

- A supervisor process that launches, contains and ends every child, and a speech and audio process of its own, beside Core. Rejected. Every outpost start crossed from Core to the supervisor and back, and the supervisor kept records of the children that Core also kept, so a child's state had two holders. Every utterance and speech mark crossed a pipe, and the end of the speech process restarted Core anyway, so its separation bought no recovery Core did not already make.
- Core's process launches, holds and ends its children, and speech runs in it. Taken. The processes are the guardian, Core, the listener, one outpost per application and the extension hosts. Core's shell creates each child's pipes and job, starts it and learns of its exit, so the one record of a child is Core's. Speech is a reducer on its own thread in Core's process, with its own audio thread and no shared locks, and synthesizers are extensions in hosts Core launches. The GUI stays in Core's process, and talks to every other reducer by posted messages of plain serializable types. The listener is the one watcher of programs and windows, and watches only the programs Core tells it to.

The cost: a fault in speech or in an audio driver lands in Core's process, and restarts Core.

`verbatim-core` moves to the GPL logic tier, so NVDA's core behaviour may be ported into it.

Goals served: correctness and performance. The cost to size is recorded under "Whether the goals can all be met together".

## How a feature's control flow is written

Four forms were weighed for Core's features. Each was worked through the same representative features and NVDA's patterns.

- Explicit state machines: each wait point is a named state, and a transition table moves between them, by hand or by a small macro with one type per state. The compiler checks every transition, and a paused feature is plain data that a dump shows and a test can fork. Rejected for feature code: a chain of requests reads as stage transitions rather than top to bottom; the earlier reducers' per-feature states multiplied; and the projects that use this form name the readability cost themselves. No existing crate fits Verbatim's needs.
- Async functions, run one at a time from Core's queue, with the compiler splitting each at its waits. Taken, keeping ADR 0003's ruling "Core's code is async functions". A feature reads top to bottom like NVDA's script.
- Continuations composed from generic waits: each feature returns a wait and a named phase to resume at, written as `.then(...)`. The generic wait owns the bookkeeping, and every phase is visible in a dump. Rejected: it still needs one hand-written phase per wait, splits a feature across functions, and adds infrastructure larger than the async reducer.
- Behaviour as declarative data, run by a few generic engines. It is strong where a behaviour is a row. Rejected for Core: the specification language becomes an inner platform, each NVDA shape outside it is an engine change, and a large part of NVDA's behaviour stays code anyway.

A macro that turns a sequential function into a saved state enum was also considered. Rejected: nothing on stable Rust does this, and building the macro is the largest risk any of the forms carried.

Decided:

- Core's jobs are async functions run one at a time from its queue.
- Features wait only through `cx.ask` and Core's approved waits.
- Tests drive whole jobs.
- The reducer's step-runner is one small module, so a later switch to explicit state machines stays cheap.
- Two new waits are approved: "run what's pending", NVDA's nested event pump; and a wait for blocking work on Core's own side, such as the clipboard or slow shell calls.
- NVDA's pump is ported whole (2026-12-09): MSAA events wait unsorted in NVDA's limiter until a pump, asked at once for a focus or a key and within 10 ms otherwise, drains them in a job at the queue's front; any job may drain in its own turn, `cx.drain(Drain::Only)`, and a command's job may also run the queue, `Drain::Flush`, which is "run what's pending". Reason: NVDA judges a batch of MSAA events with calls and falls back to an older focus when a newer fails, which no rule judged at each arrival can match; it replaces [ADR 0004](0004-focus-validity.md)'s rejection of the pump, since the drain's calls are made from the running job ([Core's pump, drain and waits](../../explanation/design/pump.md)).
- A job may sleep, `cx.sleep`, on a high-resolution timer for that wait alone, read its step's time, `cx.now`, and ask for work after a delay in NVDA's two kinds, queued, `cx.queue_after`, as `core.callLater`, and run ahead of the queue, `cx.run_ahead_after`, as `wx.CallLater` (2026-12-09). Reason: NVDA's main thread waits in loops and orders work by delays, and each loop is then written as NVDA writes it.
- Behaviour that outlives one job, such as say-all, terminals, progress bars and browse documents, lives in records.

Extensions use data for what data can state: rules and declarations that Core and the listener apply with no crossing. A simple extension is data alone, since data is the right level of abstraction for it, and code is written only for what a rule cannot say, as [the extensions design](https://github.com/Neurrone/verbatim/blob/main/docs/design/extensions.md) gives.

Goals served: readable feature code, size, development speed and extensions.

## Values that go stale across a wait

While a job waits for an answer, other inputs arrive, and a value the job read before the wait may no longer hold. Five options were weighed:

- Holding all updates until the running job finishes. Rejected: a wait on a hung application can last seconds, and every input arriving meanwhile would be held with it.
- Re-reading after every wait as a rule held by review. Rejected as the only guard: a value carried across a wait is then caught only by a reviewer or by a simulated world that happens to reach it. Re-reading stays the ordinary way to use the outside world after a wait, as NVDA does between two of its calls.
- Sealed carries: the code between waits may return only types on a closed list (the entry's data, answers, requests, ids and the job's own times), so the compiler rejects a value derived from Core's state that crosses a wait. Not adopted. The one harmful case found was a record edited out of turn under a waiting job, which the decision below removes at its root. Carries would add a trait, a derive per feature type, a checked list, and a block before and after every wait.
- A split between values Core decided and values it observed, each field wrapped in its class, with inputs handled out of turn given a generated view that reaches only the observed fields. Rejected. Its compiler check does not hold: a field's wrapper does not prove its class, so a decided fact marked observed compiles with two writers, a job and an input. Its views and dispatch are the largest generated code after the ids derive. And keeping each fact's committed and in-flight versions apart makes three copied pairs: the input method's state, the navigator saved at the lock, and Remote's leader beside its link.
- Queue first, with monitors. Taken, because NVDA queues every change to its state: its other threads reach it through its queue, and only the queue's own bookkeeping, the judgements its input thread makes at a key's arrival, and the terminal's monitor are written outside it.
  - Only the running job writes Core's records. Out of turn, only the reducer writes its own records: tickets, timers, peer links and generations and their ends, and the queue's arrival bookkeeping, which includes the unsent keys, the order of input. A key's arrival judgements are stamps on its entry.
  - A late result (an answer to a record's request, a watched event, a time or a speech mark) becomes the job it was given, and a record keeps its ticket, whose drop cancels it even with the job in the queue (Claude, 2026-12-05). So each has one path, and a job that runs is still wanted. Queueing a wake that named the record and carried the outcome was rejected: each feature had to work out which of its waits a wake was for.
  - Two monitors keep out-of-turn handlers and are the only writers of their own state, which jobs only read: the terminal monitor, which owns every terminal's model for the terminal's life, because NVDA reads a terminal on a thread of its own and a read held behind the queue's front would speak output NVDA's cut silences, and from the extensions phase an extension instance's call lane, which only carries its calls, every judgement on Core's facts made in turn, because a host's read must not wait behind the entry whose hook asked it; the reasons are ADR 0003's.

So a value a job read before a wait on a reader or on blocking work still holds after it, for every record but a monitor. "Run what's pending" nests as NVDA's pump does: the jobs it runs, run inside the wait, may change any record, and the paused job resumes before anything else. The world-change check, run by Core's rig and scenario replay, runs each read a job made before a wait again at its next decision and reports a changed result the job did not read again. The cost is latency for a record's follow-up: an answer or due acts after the entries ahead of it and the front's remaining run, bounded by the front's due, which is what NVDA does for everything it queues; speech timing does not change, since the speech was already a queued job.

Goals served: correctness, one way per pattern, readable feature code (nothing changes at the waits), and size.

## Where state lives

Each owner's record, such as `Application` keyed by process, holds every fact Core keeps about that owner. There is one map and one removal at the owner's end. Separate top-level roots keyed by owner were rejected, since an owner's facts would sit in several maps that must be removed together, which is a copied lifecycle.

Inside a record, two nestings were weighed (Claude, 2026-12-03):

- Per-feature maps outermost. Rejected: a request in flight was paired with the state awaiting it by a number stamped on both, which each job had to check; a forgotten check applies a stale answer.
- The lifecycle outermost, as one enum, with each variant holding the fields valid in it. Taken. A request in flight lives in the variant that awaits it, so leaving the variant drops its ticket and the drop cancels the request; a late result's job leaves the queue with its ticket, so nothing is stamped.

Facts about the focused control:

- Records for each feature, stamped with the focus commit's generation and ended by the next commit. Rejected: each record is a second place that must follow the focus's lifecycle, and each check of a stamp is a lookup that can miss.
- One variant per kind of control on the committed focus. Rejected: a control has several behaviours at once, as NVDA composes a terminal from a terminal's, live text's and editable text's classes, so one variant cannot hold its facts.
- The facts kept with the control in the committed focus. Taken. The committed focus keeps the focus and its ancestors, and whether its program's node was found, with its watch; each entry of that ancestry keeps the control's behaviours in a `Composed`, whose fields carry only the facts each behaviour keeps, such as an edit field's. An entry is dropped when its control leaves the ancestry, so those facts end with it by containment.

Invalid states are unrepresentable across every record. About 43 of the roughly 65 records inventoried change shape for it (Claude, 2026-12-03). They include:

- one value for what the speech reducer has handed on;
- a single front of the queue;
- lifecycle enums for the outpost reducer and for each of Core's children;
- the valid-looking values that stood for "missing" at the readers' boundary, each of which gets a named variant.

The cost is more types and nested enums for a reader to learn. Variants multiply fastest in the committed focus, the browse document, `Application` and the speech settings, and each is contained by enums nested inside one feature's module, as each behaviour's facts are. Some invariants that span records stay checked at run time: each is kept by an owner's end, an id checked on arrival, or a whole-run check, never by a lookup that can silently miss.

Goals served: correctness and one way per pattern, at some cost to readable feature code and size.

## Input handled out of turn

- At once, as ADR 0003 ruled for answers, timers, foreground and lock changes, readers' ends, a desktop switch and the speech cut: the inbox edits Core's records while a job may be waiting on them. Rejected: this was the one source found of a record changing under a waiting job, and NVDA's own state does not change while a script runs.
- Taken at once, applied in turn, as NVDA does. Taken:
  - A key's speech cut is a queued job, as NVDA queues it (`nvda/source/inputCore.py` 594 to 603), and say-all stops inside that job.
  - A desktop switch becomes a queued focus. A caret key's wait that drains it ends silently at that pass, and no other wait ends, with no new hook.
  - A record's answer or due becomes a wake, and a foreground or lock change, a reader's end and a speech mark become entries, each applied at its turn. The front's own answer, a joining command's withdrawal of a caret key's pass, the reducer's ends of a peer generation and a held key's 150 ms release act at once on the reducer's own records, and the two monitors keep their rulings ("Values that go stale across a wait").

Goals served: correctness against NVDA, and one way per pattern.

## How Core asks the readers

Four forms were weighed:

- A typed message for each kind of question. Rejected: every feature built its own crossing, which is where most of today's code above NVDA's size went.
- A named procedure for each read, run whole by the reader. Rejected: the readers would hold more logic, so Core would no longer be the only judge, and Core and extensions would ask in two different forms.
- Declarative views that the readers keep current. Rejected: the reader then becomes a second interpreter of what Core wants. A follow is instead a standing request, opened on its own and not inside a batch of reads (replacing their ruling of 2026-11-28).
- The generic batch of steps (`Op` in `verbatim-model`). Taken.

Decided:

- Every question goes through the generic batch. It covers each pass of a caret key's wait, which Core runs as NVDA's loop ([ADR 0003](0003-readers-tell-core-asks.md)), and UI Automation remote programs. Remote programs are an execution strategy for batch steps, not a separate form.
- Named requests are the exception, only for what cannot be a step, and each is available to extensions too. Extensions ask with the same steps Core uses.
- Dickson approves every new batch step.
- The listener walks a kept element's ancestors by plain calls, never by a remote program. This avoids UI Automation's hang when two processes run remote operations at once.

The protocol's edges each keep one mechanism (except where marked):

- A flood is bounded by a window over the held view's `handled`, with one bare `HeldView` message carrying the view alone; every message obeys it. An exemption for foreground and focus tells was rejected, since it reorders a reader's pipe (Claude, 2026-12-04). A credit count per standing request was rejected: `handled` already acknowledges every reader message on every message Core sends, so the count was a second record of the same messages, and its grant needed a message the protocol could not express.
- A late answer is logged and dropped. Answering it with a cancel of its own was rejected: every ending but a follow's own answer and the peer's end already sends a `Cancel`, and pipes neither drop nor reorder, so the reader already stops at that `Cancel`.
- Liveness and a reader's vitals are one round trip, a `Ping` ask with a deadline, answered whatever the reader's workers do. The harness's idle report uses another ask, `Barrier`, which waits until no work is left. One ask for both was rejected: an event check stuck in a frozen application would leave the probe unanswered, and Core would end a listener that works for every other application. A probe by another process beside the reader's own pipe was rejected as a second route for one fact.
- The listener is always listening, from its start to its end, and has one state. It registers its desktop handlers at its start and tells the fixed kinds Core's drain reads; a `Barrier` waits for those registrations (Claude, 2026-12-12). Core's own shell watches each program's exit, written in turn from Core's records of programs, since it already waits on its children and lives as long as Core. A desktop subscription opened as a `Follow` with its filters, changed in place, was rejected: a follow the listener always runs needs an opening, an ending and a check that each event came under it, none of which says anything about the listener, and a new listener had to be told which programs Core knew through it. A new follow replacing the old one at a filter change was rejected before that, since an event told under the old number was dropped once the old follow had ended.
- A follow is an ask of its own, whose one answer is its ending, so its ticket ends with it, and only a record asks one (Claude, 2026-12-05). A second number for the follow, opened by a batch with an answer of its own, was rejected: Core then had to track whether the batch was answered, and to cancel both.
- A peer's end is its pipe's end of file, after every message before it, and the child's exit code is the one report of why it ended. Its end is applied in two halves: the generation's at the pipe's end, which answers its requests and closes its link, and its address's at the child's exit, which counts the failure and lets the next child of that address start (Claude, 2026-12-07). An end report sent on another pipe was rejected: that pipe has no order against the peer's, so answers the peer wrote just before exiting were dropped as late. A replacement started before the old child's exit was rejected: two children could then talk to one application.
- Following the committed focus has one form: committing a focus opens its follow and drops the old one. A new follow naming the one it replaced was rejected for the focus: the reader ended the old follow when the new one arrived, so a focus withdrawn before its commit left the committed focus unfollowed.
- A window's destruction is told to Core by the listener alone and is not passed on to the outpost, which has no hook for it (Claude, 2026-12-08): an element gone with its window answers "not there" at its next call and is released when Core's held view leaves it out, and a follow lasts until Core withdraws it.
- An application's exit has one teller, Core's shell (Claude, 2026-12-12), which watches the runs Core names. Core then tells the listener, which drops its record of the run and its workers.
- Every key has one sender, Core's process, as today: the hook holds a caret key, Core reads the caret, Core sends the key from its unsent keys, and Core waits for its effect, one request to the outpost a pass; the hook's 150 ms release, a due kept with the unsent key from the press, covers every case, a caret key still waiting in Core's queue included. The outpost sending the held key, reading the caret, sending and polling as one request (ruled 2026-12-03) was rejected: two senders of one key stream reorder keys (Down, `a`, Down typed fast put the `a` on the line below), and the mechanism failed three review rounds.

Goals served: one way per pattern, extensions, size (a read adds no message), and real API calls tested (one surface for the matrix to cover).

## What lives in Core and what in extensions

These rulings stand ([the extensions design](https://github.com/Neurrone/verbatim/blob/main/docs/design/extensions.md), "Goals, and where the line lies"):

- Anything an NVDA add-on could implement through Verbatim's extension API is an extension.
- A correction for one application, or for a UI framework's bug (.NET, WPF and the like), is an extension and not hard-coded in Core, wherever NVDA keeps it (Dickson, 2026-12-24). Reading a kind of control through Windows calls, such as Scintilla, may stay in Verbatim. The question to ask: if the application or framework were fixed, would this code go?
- Built-in extensions are always on, as NVDA's own application modules are with `--disable-addons`; turning extensions off means the installed ones (Dickson, 2026-12-24).
- An extension refuses a focus by a rule that Core judges before the commit, not by code (Dickson, 2026-12-24). Code there would hold that focus, and the speech of the next key, for a call to another process.
- The exception is a built-in rule that names only what the event itself carries: the listener may judge it as the event is heard, before any call into the application (Dickson, 2026-12-24). A program such as Excel, which some events can freeze when it is asked about them, is then never asked. An installed extension's refusals are all judged in Core, so Core sees and can report every one.
- What add-ons build on stays in Core.
- Anything on the hot path stays in Core.

So commands such as Report title are extensions, and by the same test so are NVDA's app modules for the Windows inbox applications.

Two options for Core's size were weighed:

- Keeping NVDA's own placement, where every global command is core. Rejected by the rulings above: a command an add-on could write is an extension, so Verbatim's built-ins are written against the interface third parties use.
- Keeping Core as small as possible. Taken. Deciding exactly what lives in extensions and what in Core is part of the rewrite.

Decided:

- A port list classes every piece of NVDA's functionality as Core or extension, with the reason. Once it exists, the extension design is audited item by item against what each built-in needs, and additions to the extension interface go to Dickson.
- Whether Core shrinks further is decided later: the review and navigation commands, say-all's commands, the status bar, previous and next command, toasts, and help balloons. It depends on which additions the extension interface needs, and on whether those serve other extensions.
- Synthesizers, built-in ones included, are extensions, and every synthesizer passes one contract suite.
- Built-in extensions are in the GPL tier. Each keeps its strings in its own `locale/` folder, as an installed extension does (Claude, 2026-12-03).
- Extensions are intended to run under wasmtime in scenario replay.
- Added to scope:
  - MSAA live-region change events.
  - NVDA's handling of particular kinds of window, as extensions where that fits: the month calendar, Delphi, Qt, wxWidgets web views, the HTML Help keyword list, the Internet Explorer engine in HTML Help and other hosts, and Adobe Acrobat. AkelPad is out of scope.

Goals served: extensions and size, with the hot path kept in Core for performance.

## The speech reducer

- Keep the speech manager's shared locks (its cancel state, utterance counter, waiters and theme lock), listed so that their count only falls, and make it one reducer in a later build. Rejected: each lock is a hand-off between threads, which ADR 0006 allows only where it cannot be removed. The per-priority lane states also let two lanes be speaking at once.
- One reducer, with no shared locks. Taken. It holds the running synthesizer and the values it runs with; the speech settings ring and the per-profile speech values are Core's, so each speech value has one owner. What it has handed on is one value, in order, whose first utterance is the one being heard.
- Speech's inputs arriving by the inbox Core uses, whose wake drains a whole channel. Rejected: something Core says could be taken ahead of a key's cut posted before it. One queue in which each packet is the item gives every poster one order. Taken.
- The reducer knowing the configuration profiles and choosing the synthesizer. Rejected: a profile's values would have two owners. Core merges the profiles and sends the synthesizers to try, in order, each with its final settings. Taken.
- A lane to the audio thread that answers the reducer, or makes it wait for room. Rejected: a stuck device would hold up a key's cut, and a replay would need the answers. The lane never waits, what the audio thread did comes back as events, and the reducer counts what has not come back. Taken.
- Giving the synthesizer a long text whole, as NVDA does. Rejected: the first words of a long line would wait for all of it to be synthesized. A text over 1,000 characters goes in pieces, each asked for as the audio before it nears its end, at the cost of a sentence's end heard where no better cut exists (2026-12-24).
- Taking back everything handed on whenever some of it is stale. Rejected: a valid utterance playing in front would be cut and said again. A range is dropped behind it instead (Claude, 2026-12-23).
- Going over to the configured synthesizer once it has started late. Rejected: the voice would change by itself. The one that started speaks, and Core says so.
- Speech kept for a device that returns, or played as silence while there is none. Rejected: it would be heard late, or seem to have been heard. It is lost, as in NVDA, and the next thing said tries the device again (2026-12-23).
- The mixer following each device's format. Rejected: every producer would have to learn of a change, and what waited would be converted again. The mixer has one format, and Windows converts it. In a probe of 2026-12-23 that added no delay on a device of that format, and under 1 ms where Windows converts (Claude, 2026-12-23).

How it works is in [Speech](../../explanation/design/speech.md) and [The audio device](../../explanation/design/audio-device.md).

ADR 0006's rules for the audio thread are unchanged.

Goals served: correctness, one way per pattern and performance.

## How the source is organized

Five layouts were weighed:

- By layer: rules, records, phrases and tests each in folders of their own. Rejected: one behaviour's change touches every layer's folder.
- By feature area alone, with a crate for each feature. Rejected: Rust's enums are closed, so the behaviours and the queue's entries would have to live in a downstream crate that feature crates cannot name, and Cargo rebuilds every crate that depends on a changed one.
- By process alone, as the crates are today. This is kept, since the tiers and the process split require it, but it is not enough inside Core.
- Today's layout. Rejected: Core's machinery and features are mixed in one flat folder, the terminal's logic is split across two crates, and scenarios and recordings sit far from the code they test behind a central registry.
- A mix of these. Taken:
  - Crates stay split by process and tier, and the readers by accessibility API.
  - Core is four folders: `features/<area>/`, a folder per feature, named after the NVDA module it ports; `machinery/`, NVDA's API-free core with the reducer and the queue; `objects/`, NVDA's `NVDAObjects/`; and `handlers/`, its API handlers (2026-12-12). Built-in extensions live in `extensions/builtin/<module>/`.
  - Each feature or module folder holds its code, record, phrases, tests, scenarios, recordings, snapshot and description. The scenario runner finds scenarios by walking folders.
  - One central `features.rs` declares the enums that features extend, each variant wrapping the feature's own type, in plain hand-written Rust, at 2 to 4 lines per feature. Registration spread over modules was rejected because it gives unordered, open lists, which suit neither closed enums nor a deterministic replay. Trait objects with a registration list were rejected because they lose the exhaustive matches that dumps, replay and merging at arrival rely on. A procedural macro generating the enums from one line per feature was rejected: once stages are each feature's own enum and no answer or timer is dispatched by a trait, it would save only those lines, and it hides the enums from search and error messages.
  - Terminal reading moves from `verbatim-text` into Core's `features/terminal/`, so the terminal has one home.

The measure replaces a file count. A change is measured by two figures:

- Its outside touches: the files edited outside the homes of the behaviours it changes, with shared declarations counted apart.
- Its spread: the homes it touches, against the files NVDA touches for the same behaviour.

Per-read types stay: a feature declares the properties a read asks for, and a generated type holds exactly those. An answer is parsed once, and reading a property that was not asked for does not compile.

Goals served: development speed, size and readable feature code.

## Verification

Each layer covers one kind of fact:

- Compile-time checks cover structure.
- Record tests cover a rule's combinations.
- Core's rig covers Verbatim's own interleavings and failures, each a scripted sequence, and recordings cover real applications'.
- Verbatim's own recordings of its live runs, replayed against live NVDA's reference speech, cover speech ([ADR 0008](0008-verification-without-recordings-of-nvda.md)).
- The real-API matrix covers what Windows and applications answer.
- Live end-to-end scenarios cover what only a desktop shows.

[The testing standard](../testing.md) governs every test.

NVDA's speech, as expectation or as reference:

- NVDA's speech as the expectation Verbatim must match. Rejected, because pinning NVDA's speech as what Verbatim must say failed across 80 scenarios (2026-11-21).
- NVDA's speech as a reference beside Verbatim's own snapshot. Taken:
  - Each scenario stores Verbatim's expected speech, its snapshot, beside live NVDA's speech.
  - CI checks Verbatim against its snapshot exactly.
  - Each difference between the snapshot and NVDA's speech is explained by an entry in [the parity ledger](https://github.com/Neurrone/verbatim/blob/main/docs/parity/readme.md).
  - Running each scenario with live NVDA for its reference supersedes `cargo xtask nvda compare`, which stays until that run is built and is deleted then ([the roadmap](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/logging-tools.md#checks-and-cleanup), "Checks and cleanup"); [the main session's guide](https://github.com/Neurrone/verbatim/blob/main/.claude/skills/orchestrate/references/main-session.md)'s line on compare mode then takes the wording given in the rewrite's design, "Scenarios and recordings" (approved 2026-12-03).

A drift job, or NVDA as a scaffold:

- A scheduled job that re-takes every NVDA reference and compares it. Rejected: it costs hours of desktop a week for as long as it runs, where NVDA's references are needed only until an area is complete.
- NVDA as a scaffold. Taken: an area's NVDA references come down once Verbatim implements all of NVDA's functionality in that area, from the port list.
- How a live run is judged. Comparing it with either of its worlds' snapshots was rejected: it judges speech without the world that caused it, so a new world passes when its speech happens to match, and the replay's honesty was checked in only one scenario per family. Taken: the replay of the run's own captured world must equal the live speech exactly. That captured world is the scenario's recording, which is Verbatim's own ([ADR 0008](0008-verification-without-recordings-of-nvda.md)).

Live API tests, or the matrix:

- The design's narrower live API tests. Rejected: no build check made sure that every step, event and backend had a test, and real API calls are where many bugs lie.
- The real-API matrix. Taken. It covers every batch step, read, event and action, by UI Automation (plain and remote), MSAA, window messages, IAccessible2, the Java bridge and Office's object models. Every cell is supported, planned or not applicable, and a build check fails a cell left unsettled.
- An application counts as supported only once it has live end-to-end scenarios, but for Edge and WebView2 hosts, which have matrix tests alone ([the testing standard](../testing.md#web-pages)).

Scenarios:

- Each scenario is one file that drives NVDA's live run for the reference speech and Verbatim's live end-to-end run, with video and Verbatim's own recording, as separate runs: only one screen reader runs at a time ([ADR 0008](0008-verification-without-recordings-of-nvda.md)).
- A recording is the whole run, setup included.
  - Speech is compared from the first step of the scenario's body, which is marked in the recording.
  - A step ends on the application's state plus the screen reader going quiet, and the end is saved as a marker.
- Common setups are named fixtures. Startup speech is asserted once, by a dedicated startup and exit scenario.
- Every scenario is replayed on every push and run live on Dickson's machine (Dickson, 2026-12-23). Recordings and scenarios are kept short to keep that affordable.
- Local end-to-end runs are made only for changes to the shells, the hook, audio, the GUI, timing, threads and event subscriptions.
- mockapp's tests that drive Core are removed area by area, once that area's recordings pass and the matrix covers its calls.
- WASAPI is tested on this machine with loopback capture, and there is one local audible scenario family.

How the port is run, from a study of large rewrites:

- The port list is generated mechanically from NVDA's source as a superset: every script, event handler, app module, overlay class, gesture binding, setting, dialog and menu item. Each item is then ported, placed in an extension, or ruled out with a reason. Parity is tracked as one number per phase.
- Feature code ported from NVDA matches NVDA's structure (names, order and control flow), so it can be reviewed side by side.
- Porters flag rather than guess. `TODO(port)` and `PERF(port)` markers are counted in CI, and the translation guide lists the NVDA mechanisms that are replaced rather than ported.
- Only one machine runs NVDA, so a batch's NVDA runs come first, serially, and work that needs no desktop runs concurrently.
- Recorded facts nobody used are reported.
- Failures are grouped by where speech first differs, with one agent per group.
- A script regenerates the known-differences list.
- The reviewer gets the diff and the item, not the porter's reasoning, and checks the diff against the item's scope. A wrong output is fixed in the brief or guide that produced it as well.
- Porters run on Sonnet only for a straight transcription of NVDA's source; everything else, and every review, runs on Opus. An item's third attempt starts a fresh agent.
- A design comes first only for complex work beyond NVDA, such as the terminal; a straight port needs none.
- A workaround that needs a paragraph of justification is wrong code, and no git command may let parallel agents destroy each other's work.
- Work is batched around review, which is the bottleneck.

Goals served: correctness against NVDA, least verification, real API calls tested, and development speed.

### The invariants the whole-run checks hold

Core's rig, Core's `sim` checks (the world-change check, and the decide check's `Defect::DecidedLate`) and scenario replay's leak and checkpoint checks hold these:

- A batch cancelled while it runs, or answered after Core let go of it, leaves no standing request, registration or unsent id at its reader once the world is quiet.
- Every request has exactly one ending, whether an entry or a record owns it. No `Out` record outlives its peer or its owner, and no request ends twice.
- Every utterance Core sent has exactly one `Ended` from the speech reducer, spoken or dropped, so once speech is quiet Core awaits no utterance (Claude, 2026-12-04).
- A joining command ends only a caret pass, and never a record's request.
- A wait is given up only when the front window's rules end it. A read for a live window is sent and answered, unless a check ends it.
- An id named in an `Ask` is one in its held view. No `NotThere` answers an id Core has a reference to, unless the world removed the element or the id was lost with an abandoned worker.
- Told what Core holds, a reader keeps those ids and no others, so nothing leaks.
- COM releases happen only in `Release` jobs; structurally there is no other path.
- No completion from an old worker generation is applied.
- Core's shell wakes for time only at the reducer's next due, read after each step, so no wake-up is timed that nothing acts on.
- With a bare `HeldView` sent once Core has stepped a reader's whole window beyond the `handled` it last sent, no reader waits on its window forever.
- Determinism: the same recording gives the same trace and the same speech.
- Liveness: with no hung call the queue drains, and with one the front entry ends at its due time. The one exception is blocking work on Core's side that has started, which ends only at its completion, once the user leaves the focus's window, or at a due time (`HANDLING_DEADLINE`) with no focus, so a hung clipboard owner holds the queue until then, as NVDA's synchronous copy freezes it (Claude, 2026-12-04).
- The world-change check's rule about reads made before a wait.
- Speech and decisions match the recording's snapshot.

## Whether the goals can all be met together

The goals pull against each other in three places:

- Readable feature code against compiler guarantees. Async functions read like NVDA, but a paused job is not data. A dump is therefore an input log and a replay, not a saved state. Queue first keeps every record but a monitor still across a wait on a reader, but a value read from a monitor, or before "run what's pending", and carried across the wait is caught only by the world-change check that Core's rig and scenario replay run, where a test or a recording changes the value across the wait. Explicit state machines would close both gaps, at the readability cost recorded above.
- A full run recording against speed. Capturing everything Verbatim's replay needs, in every live run, costs time on the event path that has not been measured.
- A small Core against crossings on the hot path. Every built-in extension's hook is a crossing to a host and back, and each read it makes is two more. The hot-path ruling keeps such crossings off the hot path. [The crossing is a small part of the 10 ms budget](https://github.com/Neurrone/verbatim/blob/main/experiments/what-calling-an-extension-costs/readme.md); what a hook's read costs in the program being read is not measured, and is most of what a hook takes.

These goals rest on measurements not yet made:

- Size: the two-times target, until a feature is counted by what it adds to the code that exists.
- Performance: the cost of a full run recording in live runs, what a read by an extension costs in the program being read, and the build time of the feature-folder layout.
- Least verification: whether recordings and their replay catch what the end-to-end suite catches today, and whether every scenario can run on every push within CI's time.

## Limits

- The prototype's slice is [the skeleton phase](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/skeleton.md)'s. Still open: when the rewrite is ready for daily use; the outcome-rule form (general predicates tied to rulings, per-step entries only for one-off cases), open by Dickson's choice (2026-11-28) and revisited with worked examples; vision provider modules and speech observers; and, at the extensions phase's design, the wait by which a holding call's entry takes its `Wants` items, and call-scoped guest handles. What is recommended for both, and what waits for Dickson, is in [the extension host phase](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/extension-host.md), "Waiting for Dickson".
- A focus that arrives during the reads after the caret has moved ends them, where NVDA says the line first, since it checks for a pending focus only before those reads (`NVDAObjects/behaviors.py` 254 to 257).
- A job can lose an object it has just read, and say nothing, if a newer request for another window of that program gets stuck before the job's next question.
- What happens between a listener's end and the next one's registration is not heard, such as an alert; of it, only the programs that closed are told. A listener whose registration takes longer than a due time (`HANDLING_DEADLINE`) is run again, and could be so repeatedly; with the program in front stalled, registering took about 6 seconds ([the experiment](https://github.com/Neurrone/verbatim/blob/main/experiments/the-listeners-registration-waits-on-the-foreground-application/readme.md)).
- Until the rewrite's shells exist, the new code has no end-to-end coverage. Core's rig and the replays cover it in that period.
- A value read from a monitor, or before "run what's pending", and carried across a wait is not rejected by the compiler.
- A record's follow-up to an answer or a due waits behind the entries ahead of its job and the front's remaining run, bounded by the front's due, as NVDA's queued callbacks wait.
- Records and lifecycles that span several records keep some invariants at run time, checked by owner ends, ids and whole-run checks; [the state plan](https://github.com/Neurrone/verbatim/blob/main/docs/porting/state.md) lists each with why it stays.
- NVDA and Verbatim run live in separate runs, so the world NVDA's speech came from is not the world Verbatim's recording holds; [ADR 0008](0008-verification-without-recordings-of-nvda.md) gives the limits of that comparison.
- A recording replays only the application's reaction it recorded. Where a key is blocked that the recording delivered, the rest of that world diverges, and only a live run shows the difference.
- The real-API matrix's cells against real applications need a desktop session, as the end-to-end jobs do.
- Events from two sources, an outpost's pipe and the listener's, have no common order in Core, as NVDA's UI Automation events, queued from its UI Automation thread, and its MSAA events, flushed on its main thread, have none in NVDA. Where they race, each outcome NVDA could produce is allowed, judged by the outcome rules; a single required outcome over every schedule was rejected, since the process split cannot order the two without holding one reader's tells.
- Core's exit waits once, within one 2-second deadline, for the GUI's end, its readers' exits and the exit sound, in that order, then the control plane within its 1 second, then the log's drain (Claude, 2026-12-10). At a confirmed end of the session the guardian exits and the generation is ended, so no exit sound plays, where NVDA plays it (`nvda/source/core.py` 662 to 676). A crash leaves the tray icon until the taskbar redraws it; the next Core adds its own.
