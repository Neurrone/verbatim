# The porting guide

How each NVDA pattern is written in Verbatim's rewrite, so that every agent porting NVDA behaviour writes it the same way. Read this page and the parts your item touches before writing any code. The decisions behind the rules, with their reasons, are in [ADR 0007](../../books/dev/src/reference/adr/0007-the-rewrite.md); the names used in the code sketches are the code's ("Sketch conventions", below). Claude's rules are marked "(Claude, <date>)".

The guide is the rewrite's translation guide. A wrong output that a rule here produced is fixed here as well as in the code.

The guide and the documents beside it cite the old product's code two ways. `legacy:<path>` is a file on the `legacy` branch. `legacy:old/<path>`, line numbers included, is the file as it stood on main just before it was deleted: `git show 8d5ae8783^:old/<path>`.

## Ground rules

- Core's jobs are async functions run one at a time from its queue. A job waits only through `cx.ask` and Core's approved waits: the drain, `cx.drain`, NVDA's `processPendingEvents`; the sleep, `cx.sleep`; and a wait for blocking work on Core's own side. Behaviour that outlives one job lives in a record.
- Queue first: only the running job writes Core's records. Every input is taken at once and applied in turn: a tell or a key is an entry, and a record's answer or due is a wake, whose job takes the outcome from the record's current variant. Two monitors, the terminal's reading and an extension instance's call lane, are the only writers of their own state out of turn.
- Each owner's record puts its lifecycle outermost, each variant holding the fields valid in it; a request in flight lives in the variant that awaits it, and so does a due. Facts about a control of the focus ancestry hang off its ancestry entry's `Composed`, one field per behaviour that keeps facts. Use the planned record from [the state plan](state.md); a new field is listed in its design's facts table and never copies a fact another record owns.
- Invalid states are unrepresentable, and no valid-looking value stands for a miss: a value that can be missing is parsed at the boundary into a type whose variants name the miss.
- Core asks the readers only through the generic batch of steps; a named request is the exception, for what cannot be a step. Dickson approves every new batch step.
- A port adds no fact outside the records [the state plan](state.md) plans and those the built records' modules hold, no decision outside Core's running job, no process split and no mechanism to save calls or time. An item that needs one is a design, not a port: write `TODO(port): needs a design for <what>`, port the rest, and report it, since REVIEW.md's "Reviewing a design" then requires its tables and measurement. NVDA's structure is matched inside one process, never as the reason to split work across processes, because NVDA does on one thread what such a split puts in two.
- Port a behaviour from NVDA's pinned source under `nvda/`, read at the functions that produce it ([ADR 0008](../../books/dev/src/reference/adr/0008-verification-without-recordings-of-nvda.md)), because reviews found code built on what NVDA was assumed to do (Claude, 2026-12-04). [Tracing NVDA](research.md) says how far to follow its path.
- Feature code ported from NVDA matches NVDA's structure: its names, its order and its control flow, so a reviewer reads the two side by side. A file holding ported code starts with the NVDA file's copyright and licence notice, its comment marker changed to Rust's, and the rest of the rule is CLAUDE.md's "NVDA provenance and tiers".
- One expression per pattern: write each NVDA pattern the way its entry in the idiom files says, and no other way.
- Flag rather than guess: `TODO(port)` for what you cannot port with confidence, `PERF(port)` for a performance idiom left plain. Both are counted in CI.
- Do not translate the mechanisms on [the don't-translate list](dont-translate.md); each is replaced, and the list says by what.
- Built-in extensions group related commands and modules by theme, one extension per application or family of applications; never one command per extension.
- Each feature folder in Core and each built-in module folder holds its code, its record, its phrases, its tests, its scenarios, its recordings and its snapshot.
- What the keyboard hook's thread and the audio thread's pass may name is held by the hook and audio rules of `cargo xtask ownership` (`xtask/src/ownership.rs`).

## The parts

- [Tracing NVDA and crossing a boundary](research.md): what research into an NVDA behaviour establishes and how it classes what carries over, and what a design states for work across a process or thread boundary.
- [Where NVDA's code goes](map.md): the map from NVDA's modules to Verbatim's homes, the folder layout, and how names and order follow NVDA's.
- [What each kind of change touches](changes.md): for a property, an event, a command, a setting and the other kinds, the files an author opens, in order. To give the extensions' rules a new fact or action, start at [its guide](../../books/dev/src/how-to/adding-to-rules.md), which says first whether it is allowed.
- [The state plan](state.md): every planned record, process by process, with its Rust shape, the shared shapes, and the invariants no type holds.
- [Mappings](mappings.md): tables from NVDA's roles, states, events and API calls to Verbatim's.
- The control-flow idioms, NVDA's recurring patterns, each with NVDA's shape, Verbatim's one expression and the trap it avoids:
  - [Waiting, timers, threads and events](idioms-flow.md).
  - [Focus, output and extension points](idioms-focus.md).
  - [State, caches, lifecycles and reads](idioms-state.md).
- [Asking the readers](readers.md): the batch, per-read types, named misses, record-owned requests, and the held caret key.
- [Text](text.md): how NVDA's `TextInfo` code is ported over [the text interface](../design/rewrite/text-interface.md).
- [Speech and phrases](speech.md): composing speech in Core, phrases, and what the speech reducer owns.
- [Extensions and built-ins](extensions.md): what is an extension, the rule for each of NVDA's patterns, when code is right instead, and how a built-in module is laid out and written.
- [Tests, scenarios and recordings](verification.md): what a ported behaviour carries to prove it, and how to replay a recording.
- [Don't translate](dont-translate.md): NVDA mechanisms replaced rather than ported.
- [The port list](port-list/readme.md): every script, event handler, application module, class, key binding, setting, dialog and menu item in NVDA's source, with its phase and ruling.
- [Markers and the per-item record](markers.md): `TODO(port)`, `PERF(port)`, and what each finished item records for the measures.

## Sketch conventions

The code sketches use only names the code or a design defines, each where its form is given:

- The waits, in [`Cx`](../../crates/deterministic/verbatim-core/src/machinery/cx.rs) and [the crate's docs](../../crates/deterministic/verbatim-core/src/lib.rs): `cx.ask(thing, batch)`, `cx.one(focus, step)`, `cx.one_text(focus.plan(), at, unit)`, `cx.ask_node(plan)`, `cx.read_event::<S, P>(element)`, an event's element and its parent, each by its own set, `cx.drain(Drain::Only)` and `cx.drain(Drain::Flush(press.may_flush()))`, the second given the command's `Pressed`, `cx.sleep(delay)`, and `cx.blocking(work)`, each but `drain` and `sleep` answering its own failure type, which converts into `GaveUp`; the calls that act at once: `cx.read(|core| ..)` and `cx.read_for(|core, of| .., of)`, given `&Core`, and `cx.decide(|core, of| .., &of)` for a decision at a job's first turn, such as the MSAA focus job's judgement of its window; `cx.change(|core| ..)`, given `&mut Core`; `cx.say(..)`, `cx.say_about(&focus, ..)`, `cx.indicate(earcon)`, `cx.queue(job)`, `cx.raise::<E>(on)`, `cx.send_key()`, `cx.send_caret_key()`, `cx.press(chord)`, `cx.call(thing, batch, job)`, `cx.call_focus(focus, build, job)`, `cx.queue_after(delay, job)`, `cx.run_ahead_after(delay, job)` and `cx.say_marked(speech)`, the only ways a job speaks, has the theme report an event, queues, sends its key or asks for a late result; `Entry`, a job's name and what it runs; and the kinds of job, which the reducer gives.
- Late results, in [`tickets.rs`](../../crates/deterministic/verbatim-core/src/machinery/jobs/tickets.rs) and [Asking the readers](readers.md#who-owns-a-request): `.keep(|core, ticket| ..)`, which puts a late result's ticket in a record.
- Batches, in [`plan.rs`](../../crates/deterministic/verbatim-protocol/src/peer/questions/plan.rs) and [`set.rs`](../../crates/deterministic/verbatim-protocol/src/peer/questions/set.rs): steps as `step::<Name>` types named after the `Op` variants in `crates/deterministic/verbatim-protocol/src/peer/batch.rs`, a batch being a `Plan` of them, or one lone step, with each step's answer read through its handle as `Result<_, StepFailed>`, and per-read types declared with `property_set!`.
- [`features.rs`](../../crates/deterministic/verbatim-core/src/features.rs): the `Job` enum, the `Features` record and the `COMMANDS` registration, written by hand.
- The text interface's `TextInfo`, its operations over a `Plan`, and `HeldRange` ([its design](../design/rewrite/text-interface.md)).
- `Due`, `Ticket`, the references (`NodeRef` and the others), `#[derive(NamesIds)]`, and the records of [the state plan](state.md).

Where a sketch needs an operation the design has not named, it writes a stand-in or describes the gap, listed under "Undecided" until the design names it.

A record's methods in a sketch (`core.features.navigator.caret_moved()`) are the feature's own reads and transitions, written by the porter and named after what NVDA's code asks; they are not design names. A rule in a sketch is one of `extensions/builtin/` or [the rules for NVDA's corrections](rules/readme.md), by its id; the grammar is in [the Extensions guide](../../books/extensions/src/reference/rules.md).

Citations of NVDA are to the pinned commit `732d1ce2f`; a path is under `nvda/source/` unless it starts with `nvdaHelper/`, which is under `nvda/`.

Not built, so a sketch that uses one shows only the shape: monitors, with `core.tell(monitor, input)`, which tells one; and `TextInfo`, `make_text_info` and `speak_text_info`. Until the text interface is: a `Plan` of text steps, `cx.say` with `Span`s, and `HeldRange` and `TextPos` ([`text.rs`](../../crates/deterministic/verbatim-core/src/machinery/text.rs)) for a range or a position that your record keeps, as say-all's does, never a type of your own. Whether a focus or a command waits is `queue::focus_waits` and `queue::command_waits`, read as `cx.queued(queue::command_waits)`; a caret key's wait reads both at each pass.

## Undecided

APIs and shapes a sketch needs that the design has not yet decided. Each is written in the guide as a stand-in or a described gap, never invented; when the design decides one, the stand-in is replaced here and in every sketch. Each names the phase whose "Designs needed before building" decides it.

- How a probe other than the caret (a value, a window's existence, an object-model program) is watched after Core sends a key: a new step, Dickson's, in the keys phase's design.
- Extension API additions that several patterns need: the listener's unwaitable target, and the node reference for a synthetic child. Each is Dickson's, in the extension host's phase, or the office phase for the interface's second set.
