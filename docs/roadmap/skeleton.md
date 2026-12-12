# Skeleton

The skeleton is the rewrite's foundation: the processes and their transport, Core's queue, async reducer and records, the trace and run recording, the whole-run checks, the scenario format, the real-API matrix with its build check and the remote-program contract suite, and the porting tooling. It is proved on the prototype slice: focus, a caret key and "run what's pending" (Dickson, 2026-12-06). It carries containment, the guardian, and the lints and unsafe rules from its first commit. Every later phase builds on it; it depends on nothing but the decisions of record.

## Rules that apply

- [The porting guide](../porting/readme.md): how each NVDA pattern is written in Verbatim, the planned records, and the rules every port follows; read it before porting any item.
- [The state plan](../porting/state.md): the planned records this phase builds (Core's peers, `Application`, the committed focus and the readers' last focus, the queue, Core's children, and the reducers of the listener and the outposts); a record the plan lacks is shaped there first.
- [The rewrite's design](../design/rewrite/design.md): every section.
- [ADR 0007, the rewrite](../../books/dev/src/reference/adr/0007-the-rewrite.md): "Where the work happens", "The processes", "How a feature's control flow is written", "Values that go stale across a wait", "Where state lives", "Input handled out of turn", "How Core asks the readers", "How the source is organized" and "Verification".
- [ADR 0002](../../books/dev/src/reference/adr/0002-no-screen-reader-per-outpost.md): Core stays the one judge of keys and focus.
- [ADR 0003](../../books/dev/src/reference/adr/0003-readers-tell-core-asks.md) and [ADR 0006](../../books/dev/src/reference/adr/0006-one-owner-per-fact.md), as amended by ADR 0007.
- [The testing standard](../../books/dev/src/reference/testing.md) for every test.

## Designs needed before building

- The text interface's design (NVDA's `TextInfo`: ranges, units, the caret and selection, formatting, over the batch's text steps), the first design, done before the prototype's caret key: written, [text-interface.md](../design/rewrite/text-interface.md), its new step, its new point and its removals approved (Dickson, 2026-12-04). The parts the prototype uses are built with them, the rest in the product phase (Claude, 2026-12-03).
- The code forms the porting guide's sketches need, decided in [design.md](../design/rewrite/design.md) (Claude, 2026-12-03): `Cx`'s `say` and `queue`, and its late results `call`, `watch`, `due_in` and `say_marked`, each given the job it becomes, with its ticket kept in a record (Dickson, 2026-12-04, queue first; their form, Claude, 2026-12-05); `cx.run_pending` and `cx.blocking`; `tell` to a monitor; `cx.send_key` and `cx.send_key_then_ask` for a held key; dues as tickets on Core's clock; the kinds of job, given by the reducer; typed steps in a `Plan`, per-read types by `property_set!`; and the hand-written `features.rs` (Dickson, 2026-12-04).
- The scenario format, designed in [scenarios.md](../design/rewrite/scenarios.md): the scenario file's format, the recording's markers (the body's first step and each step's end), named fixtures, the files a scenario produces, how the scenario runner walks feature folders, and how today's scenarios convert.
- The translation guide: GPL-tier feature code mirrors NVDA's names, order and control flow; the "don't translate" list names the NVDA mechanisms replaced rather than ported (Python's dynamic overlay classes, `wx` helpers, the event pump, ctypes structures read across processes, the add-on loader); the `TODO(port)` and `PERF(port)` markers and their CI count.
- The real-API matrix's file and its build check, designed in [scenarios.md](../design/rewrite/scenarios.md) ("The real-API matrix"): one cell per batch step, read, event and action by UI Automation (plain and remote), MSAA, window messages, IAccessible2, the Java bridge and Office's object models, each supported, planned or not applicable.
- Containment and the guardian are designed over the new reducers ([containment](../design/containment.md), [the guardian](../design/guardian.md)), with their open points for Dickson in each one's "Open"; [lints and unsafe](../design/lints-and-unsafe.md) is checked against the new reducers before it is built, since it was written for today's threads.

Decided:

- The prototype's slice: the text interface's design, focus, a caret key (sent by Core's key line, as every key is: Dickson, 2026-12-04) and "run what's pending" (Dickson, 2026-12-06); Report title is an extension in the extensions phase (Dickson, 2026-12-03). Say-all, terminal output and the review key are built in [the product phase](product.md), after their prerequisites there, and Core's side of an extension call in [the extensions phase](extensions.md), with its open wait (Dickson, 2026-12-06).
- The name "trace" is kept; "world capture" is renamed "run recording" (Dickson, 2026-12-09).
- The control protocol's version 5, a public contract, approved (Dickson, 2026-12-04): `FocusReport` naming the committed focus, the pending entries, the asked request with its due time and the held ids; a latency stage for the event queue and a "no longer awaited" end; the event stream carrying executed entries, with dropped, merged, given-up and refused tells on a separate subscription so a flood does not disconnect a subscriber; `DumpTree` outside the event queue.
- The changes to `CLAUDE.md` and `REVIEW.md` the design named are made (Dickson, 2026-12-03 and 2026-12-04).

Decisions waiting for Dickson:

- Every new batch step (design.md, "What Core may ask").
- The outcome-rule form for points where NVDA's outcomes depend on thread order, revisited with worked examples during the build.
- The real-use loop, an option not decided.

## The work

- [x] `cargo xtask ci` passing on the pinned Rust toolchain, 1.100.1 (`rust-toolchain.toml`), before any other work. Ticked: bb2bfaa35.

### Shells first

The shells come before the rest of the skeleton's work, which builds on a live focus (Dickson, 2026-12-06). The order of builds (Dickson, 2026-12-09): the compile-time hardening, the protocol changes live focus needs, the keyboard hook and speech, the tests' rework and the control plane, all built; then the guardian (built, in "Containment, the guardian, lints and unsafe" below); then a failed call saying why; then logging and latency, since the recording's writers need its per-process writer thread, `verbatim-log`, and its latency line for the recording's cost measurement ([the recording's design](../design/recording.md), sections 8.2 and 8.3); then the run recording's writers in each process with the recording process, `verbatim-recorder`; then live focus; then the replay over the recordings; then classic edit text, built with replay tests (Dickson, 2026-12-09).

Of the protocol's unbuilt changes: change 18 is built with the guardian, and change 11 moved to the product phase's speech reducer item (Dickson, 2026-12-09); change 14 is the product phase's GUI rewiring; change 16's rest changes nothing spoken; change 20 is built with logging and latency ([the protocol's design](../design/protocol.md)).

- [x] Transport: first in, first out pipes with no merge, priority or drop, the listener's coalescing under Core's filters and a window, liveness judged by any message and a `Ping`, and a peer's end at its pipe's end of file ([the rewrite's design](../design/rewrite/design.md), "The protocol"). Ticked: 13642c7f6.
- [x] The Windows `Platform` over the new `Segment`, its text adapter turning a run of text steps into one remote program. Ticked: 13642c7f6.
- [x] Reader reducers and workers: threads hold no state, a worker's arena holds its COM objects, a completion carries its worker generation, and executors are generic over `Platform`. Ticked: e3eb455fa.
- [x] The listener walks a kept element's ancestors by plain calls. Ticked: 13642c7f6.
- [x] A followed element's events judged by the window NVDA uses (`docs/parity/backends.md`, "The window a followed element's events are judged by"). Ticked: 7564454eb.
- [ ] The protocol between Core and its children as [the protocol's design](../design/protocol.md) designs it.
  - [x] Built: changes 1 to 4, 5 but its hook view part, 6 to 10, 12, 13, 15, 17 and 19, and part of 16: Core's shell (`verbatim-core-shell`) launching, holding and ending the children; the outpost's states as types with readiness; one message set per pair and state; the listener always listening; exit codes as the one end report; deadlines; waits on Windows' thread pool; every program named by its run; and the control plane's outpost status read from Core's records. Ticked: 4a33ceb56, which lists their commits.
  - [ ] The rest of change 16: `Cached`, which needs a parse of a tell's cached values with its own defect path and a way for the parsed property-change payload to say its one value was left out; `ListenerTell`; and `SpeechMark`.
  - [ ] Change 5's hook view integrity part, once the rewrite's Core has a hook view and a foreground record: the hook view's integrity, `InFront::App` without `integrity`, and applying a foreground asking for its owner's outpost.
  - [x] Change 18, the guardian ending a dead Core's whole generation before the next Core starts. Built with the guardian (10a0a53b3).
  - [ ] Change 14, with the product phase's GUI rewiring.
- [x] The keyboard hook and today's `verbatim-speech` wired into the shells, with the outpost's window-reading rules and the key tests the deleted recordings of NVDA covered restored as unit tests. Built: 74aeedce2.
- [x] The start and exit sounds played by the new shell, as the old app plays them; the guardian's restart relies on the start sound ([the guardian](../design/guardian.md)). Its end-to-end scenario moved to live focus's build ([live focus](../design/live-focus.md), section 8.3).
- [x] The tests' rework, before live focus builds on it: the reader rules' decisions as pure functions, the reducers tested by their messages, the hand-written worlds deleted, Core's rig and the readers' rigs failing on anything unchecked, and the kept crates' audit's parts on live focus's path. Built: 414836f9d, d36d5c0a0 and the commits before them; ticked in 708060cf4 and e70a41cf7. Its parts moved elsewhere are in the replay item below and in "The tests' rework's second part".
- [x] The control plane's requests into the new Core, on a thread of its own, control protocol version 6 (`AwaitIdle`, `SendKeys`, `Quit`, `Status` from Core's records, `DumpFocus`), with the new shell's control server ([`verbatim-control`'s guide](../../books/dev/src/reference/crates/verbatim-control.md)). Built: 82b9b6464 and fd40307dd; version 6's shapes approved in 2be87c550.
- [x] `DumpTree` served by the new Core, owned by the control plane's answer (`Owner::Control`). Built: fd40307dd.
- [ ] The walk kinds replacing `Related`, `Ancestors` and `Descendants`, each one round trip and each an extension read op, with node references and tells typed by API and source and the listener's `WinEvent` handling ported from NVDA, designed in `docs/design/typed-protocol.md` and built in its three parts in order (its section 12): part 1 within the protocol split below; part 2 the typed references, subjects, properties and tells, the listener's fixes and the exit watch in Core's shell, with a check that every rule of the old `old/verbatim-reader-rules` is carried, each with a test; part 3 the walk kinds' first build with site 4; covering every read-only traversal shape of NVDA's (the audit's sites 1 to 39), resumable at its cap, with no read NVDA does not make (Dickson, 2026-12-11).
  - [x] Part 2 (Claude, 2026-12-12): Core's references typed by what they name (`NodeRef` and its leaves, the IAccessible2 object asked once at its own child id), subjects typed by the reference their slot takes, read sets and matchers per API, one tell type per source with `EventKind` generated, the `WinEvent` tell carrying the hook's arguments alone with Core's drain reading the window, its run and its hung state, every kind NVDA's pump takes told, program exits watched by Core's shell, `SetFilters` replaced by `Barrier`, and every rule of the old `old/verbatim-reader-rules` carried with a test or deferred with its roadmap entry.
- [ ] The protocol split out of `verbatim-model` into `verbatim-protocol` (Core's, the readers', the guardian's and the shell's messages, `peer/` and `cause.rs`), so a message change no longer rebuilds speech, audio, config or the GUI (the crate layout's analysis, approved by Dickson, 2026-12-10). With it: the control protocol carrying the protocol crate's types, its serialized form pinned by a test (Dickson, 2026-12-10); a reference only Core holds, parsed from the wire's form once (the miss audit's A6 and C13, with a short design first); part 1 of the typed protocol, built first of its three parts (`docs/design/typed-protocol.md`, section 12): `verbatim-raw`'s API traits, call enums, `Recorded` and `Replayed` moved into `verbatim-protocol` and its recording format into `verbatim-recording`, the raw calls' typed arguments and one type per concept, the same-name types renamed to say what they are (Dickson, 2026-12-11); the `WinEvent` tell carries no process (the typed protocol, section 7.1). The control protocol's focus report gives the focus's full entry and each ancestor an entry with no value, `verbatim-inspect` reading an ancestor's value through `DumpTree`, so a window switch reads no ancestor's value (Dickson, 2026-12-11).
- [ ] The phase's architecture review, held together with an audit of the crate layout in one pass over the whole rewrite (Dickson, 2026-12-11): the review's layers, every process's boundaries and inputs, and rules or mechanisms written twice across crates (CLAUDE.md), with the audit's questions below; the phase's end then reviews only what changed since. The audit of the crate layout, once the replay build and the typed protocol's part 1 have landed and before its part 2: what each crate holds and why, its tier and dependencies, what a message change rebuilds, types and rules written twice across crates, crates that are only another's door, where the old crates still shape the layout, and which crates hold code ported from NVDA and which only Verbatim's original code, so that the provenance boundary is one clear place (the three rules now under "vocabulary": original code only, no Windows dependencies, a Linux build, each kept, renamed or dropped by Dickson after the audit); every Windows concept that reaches Core and the feature code above the readers (window handles and class names, foreground and desktop switches, hung windows, WinEvent and UI Automation event kinds, the references and walks typed by API, UIA-only and IA2-only), with the features that use each, and a check that feature code judges only the model's facts (`Role`, states) and never a raw API value, reported beside the provenance map since the two largely coincide, so that Dickson can later decide with numbers whether Windows knowledge is separated from the rest, for example for an AT-SPI reader beneath the features (Linda, NVDA on AT-SPI, shows NVDA's object layer can host another API). Until then no neutral layer for windows, events or walks is built, references typed by API stay since they keep invalid combinations unwritable, and feature code judges model facts while readers translate raw API values (Dickson, 2026-12-11); checked against the code and the tier check, ending in a proposed layout and its moves for Dickson to review before any move, and serving as the first half of the phase's architecture review (Dickson, 2026-12-11). The layout is judged against a tiered target, a stretch goal kept only if the findings support it (Dickson, 2026-12-11): the outside world's interfaces (MSAA, IA2, UIA and COM, audio and the keyboard hook; AT-SPI and D-Bus on Linux); the readers, answering well-typed queries over them; speech planning, earcons and themes, platform-independent; Core, platform-specific where Windows' quirks and the choice of API need it; above it an object layer like NVDA's objects, built from the accessibility APIs, on which browse mode and object review are built and which could in principle be cross-platform; and extensions over some of these, through the extension API. Refined with Dickson (2026-12-11): the model's facts and the protocol (`Role`, states, the tree, the messages) are a tier of their own above the readers, which translate raw API values into them; input (gesture binding, key maps, command dispatch, apart from the hook) and text (units, ranges, symbols, review cursors) are platform-independent tiers; the runtime host (processes, pipes, the guardian, the shells, recording and replay) holds the others and is platform-specific; and Core is split into a platform adapter beneath the object layer (the choice of API, Windows' quirks, application-specific fixes, as NVDA's API-specific objects and app modules implement its neutral object base) and neutral logic above it (the event pipeline, focus, review modes), so the object layer is a neutral interface the adapter implements from below. The review measures how much of today's Core is adapter and how much neutral logic carries Windows knowledge it does not need. Decided after the review (Dickson, 2026-12-12): Core's features are arranged as NVDA arranges its objects, with no new types or barriers: the general behaviours in one place as `NVDAObjects/behaviors.py` holds them, and a folder per API (MSAA's, UI Automation's, the window's) holding that API's overlays and its part of the overlay choice as `NVDAObjects/IAccessible/`, `UIA/` and `window/` do, `Is` one enum and the event tables in NVDA's order as today, so a port from NVDA maps file to file; that feature code judges model facts stays a rule enforced in review, as in NVDA. Cross-platform is not a target of the architecture: the tiers organize and name the crates only. The layout's first group of moves is approved and built after the replay build lands: a `verbatim-windows-calls` crate split out of `verbatim-protocol`, holding the OS call traits, the typed calls, their value types and `Recorded` and `Replayed`; Core's features arranged as above; one tree-view rule, one WinEvent table and one `OBJID` constants module in place of their duplicates; and the trivial cleanup, the dead `pub use verbatim_model as model` and the stale line 30 of `books/dev/src/explanation/architecture.md`.
  - [x] The layout's first group of moves (Claude, 2026-12-12): `verbatim-windows-calls`, the calls' traits, typed calls, `Recorded`, `Replayed` and their values, split out of `verbatim-protocol`, which keeps the messages and a recording's line framing and ids; Core's features arranged as NVDA's objects (`features/behaviours.rs`, `features/iaccessible.rs` with `features/iaccessible/sys_tree_view32.rs`, `features/uia.rs`, `features/window.rs`); one tree-view rule (`verbatim_model::class::is_tree_view`), one WinEvent table (the readers' `SUBSCRIPTIONS`) and one `OBJID` module (`verbatim_model::objects::objid`); and the architecture page's line. The `pub use verbatim_model as model` stays, since `property_set!` writes its paths through it. A message change still rebuilds 43 of the 62 crates: the recording crate reaches the protocol for the line framing, and the wrapper crates for the peers' identity types.
- [ ] The control plane's event stream (`Subscribe` and `Frame::Event`) served by the new Core, which the measurement scenarios time events by, so they move off the old app (Dickson, 2026-12-10).
- [x] The test harness's environment variables in the new shell: `VERBATIM_READY_EVENT`, `VERBATIM_TEST_AUDIO` and `VERBATIM_RECORD_AUDIO`, parsed once in `crates/verbatim-core-shell/src/harness.rs`, the ready event set by Core's shell at readiness. Built: 82b9b6464.
- [x] A failed call into an application says why, before logging and latency (Dickson, 2026-12-09): the readers' `CallError::Failed` (`crates/verbatim-reader-rules-rewrite/src/platform.rs`) carries the failure decoded once at the Windows platform's boundary (`crates/verbatim-live/src/reader/platform.rs`) into the kinds the rules and logs tell apart, with the raw code kept for any other; every place that takes a failure (33 today) logs it and the recording keeps it; and a property read sent to Core is a `Result<Option<T>, E>`, the failure and its reason the error beside a value and none, which Core's rules treat as empty explicitly where they use it, as NVDA treats a failed property read, so speech does not change (`crates/verbatim-reader-rules-rewrite/src/values.rs:230` today makes it none). The build starts with a sweep of every message type in Core's protocol that encodes a miss, a failure or both in its own way, each converted to `Result<Option<T>, E>`, or to `Option` or `Result` alone where only one can happen, or kept with its reason listed (Dickson, 2026-12-10). Built: 9bb8d1bbd.
- [ ] Logging and latency ([its design](../design/logging-latency.md)). Part A is built (Claude, 2026-12-10): the logging setup, the trace and path, the latency ledger's line and the speech frames. Part B, the control plane's `Latency` request in protocol version 7 that `verbatim-inspect latency` reads, waits for Dickson (the design's section 9). The whole: one logging setup for every process, with its files, levels and the defect channel that fails an end-to-end run, and Core's shell writing the reducer's decisions; each announcement carrying its cause's time and one trace id from the key's hook or the event's report to the first audio frame, so that `cargo xtask measure` and `verbatim-inspect latency` run against the rewrite; each fact recorded once between the logs, the latency record and the trace.
  - [ ] The protocol's change 20, built with it.
  - [ ] The trace written beside a dump of Core, which the guardian writes (from the guardian's build, which has no trace to write).
  - [ ] The measurement of the 1-second silence across a Core restart, a design goal, not enforced (from the guardian's build, which needs live end-to-end runs for it; [the guardian](../design/guardian.md), section 6).
- [ ] Logging on `tracing-appender` and spans (Dickson, 2026-12-10) ([logging and latency](../design/logging-latency.md), sections 3.3, 3.4 and 3.7): `tracing-appender`'s non-blocking writer in lossy mode, one writer thread per process, in place of the hand-written writer thread, its byte bound and its `Finish` handshake; its bound counts lines; the count of dropped lines written at a deliberate end, and the end-to-end harness failing a run whose count is above zero; and `tracing` spans carrying the trace id in the readers and shells, Core's reducer logging through effects that name the trace. Whether a lifetime cap on a process's log stays is open, and which thread serves the recording's segment work waits for Dickson.
- [ ] One trace id from the input's first process: `Tell` carries the reader's trace, Core adopts it (Dickson, 2026-12-10) ([logging and latency](../design/logging-latency.md), section 3.7).
- [ ] Verbatim's recording of its own runs, [the recording's design](../design/recording.md), built after logging and latency and after live focus's first builds, which landed first under Dickson's instruction of 2026-12-10, so that its writers' build records live focus's scenarios: the levels, `--record detailed` and `--record video` with `--record-folder` and no default folder; `verbatim-recorder`, which finalizes and seals; the announcement at every start, and saying when recording or its video failed to start; one test replay that never stops early, with CI's verdict on its report; and no extension modules recorded until the extensions design.
  - [x] Built: the format, the stamps, the recorder neutral code appends through, the loader with its rule for a torn line, finalizing, and sealing a finalized folder into its `recording.sqlite` (`verbatim-recording`, the database in `verbatim-recording-db`); `cargo xtask recording seal` removed, since the recording process seals. Built: c796cf73c, merged 8b357e048.
  - [ ] The writers' build ([the recording's design](../design/recording.md), "The three builds"): the recording process and the guardian's start of it, with its wait for the recording process's `ready`; the memory-mapped segments; the writers in each process with the line kinds they bring (`key`; `speech`, `synth`, `device` and `pass`; the guardian's `generation` and `exit`; the video's `video_start`, `video_late` and `video_end`); the readers told that they record on their command line, as Core is (Dickson, 2026-12-10); and the `video` level, the screen and Verbatim's audio recorded by the recording process, at which the harness records every scenario on the rewrite, so that live focus's scenarios are recorded with video and audio for the replay to replay, with `focus.txt` no longer written for those runs and the cost per event measured over them (Dickson, 2026-12-10). The extension line kinds, an extension host's log and its folder grant are in the extensions phase, and the runner's markers merged in sealing in the replay item below (Dickson, 2026-12-10). Built: 3b9e3b437 through 8c2165f1b (Claude, 2026-12-11).
    - [x] The readers' exit codes at a quit: Core waits for its readers at quit, within its exit's bound, and records their exits (Dickson, 2026-12-11). Built on the replay branch (Claude, 2026-12-11).
  - [ ] JSON Lines with a versioned header, raw calls and raw variants written with the parse applied only at replay. It covers as much as possible, up to and including the Windows API calls Verbatim makes and their answers where feasible, so that a bug such as a COM threading bug can be debugged from the replay without making it happen again; the separate capture crate is deleted, with the world server (Dickson, 2026-12-11; [ADR 0008](../../books/dev/src/reference/adr/0008-verification-without-recordings-of-nvda.md)).
  - [ ] The cost of run recording per event at the worst case (a terminal flood, a busy web page), measured when a scenario on the rewrite first makes one; recording is on only in end-to-end runs, and the writers' build measures it over the heaviest scenario on the rewrite until then (Claude, 2026-12-10).
- [ ] Live focus spoken ([its design](../design/live-focus.md), built over [the jobs and pump design](../design/jobs-and-pump.md)): the real shells with pipes, Core's shell launching the listener and the outposts, the interface language read at start, and the slice's scenarios live and recorded. It includes the redesign of Core's jobs and queue as NVDA's pump, the startup focus read, and the items of "The slice's foundation" and "Out-of-turn input as NVDA" below. The caret wait's measurements (the pipe's round trip, checks per key per application, wakes per key, key to first sound, processor time, and Core's wake latency on a 10 ms sleep) come before its caret steps are accepted ([jobs and pump](../design/jobs-and-pump.md), "The measurements"; [live focus](../design/live-focus.md), section 8.4).
  - [ ] Event acceptance as NVDA, NVDA's `shouldAcceptEvent` (`nvda/source/eventHandler.py` 481 to 599), in place of the port marker in `crates/verbatim-core-rewrite/src/machinery/focus.rs` ([live focus](../design/live-focus.md), section 6.1).
  - [ ] A fact one record owns and other code keeps is handed out only as `AsOf<Owner, T>`: the value with its owner's `Generation<Owner>`, made only by the owner's private generation field and with no `==`, so a kept value is judged only by asking its owner at the moment of deciding and a stale fact, such as an old focus judged as the current one, cannot be written (`is`, NVDA's `obj == api.getFocusObject()`, or `still`, unchanged since). For the committed focus and its line, the foreground, the last queued focus, the navigator once built, and an application's run; values used within one step stay plain (Dickson, 2026-12-10). Live focus gives only the focus a `Generation`: the last queued focus and the foreground hand out no value, and the navigator and an application's run gain theirs when a reader needs one (Dickson, 2026-12-10).
- [ ] The replay over Verbatim's recordings, after live focus (Dickson, 2026-12-09), with these items moved to it:
  - [ ] `Platform` over the recording (`ReplayPlatform`, in place of the world server), and the listener's and outpost's reducers and executors, under scenario replay over Verbatim's run recording of `switching_windows`, `notepad_caret`, `explorer_focus` and mockapp's UI Automation dialog, against live NVDA's reference speech for each; `verbatim-event-record` is kept as a standalone tool (Dickson, 2026-12-09). Their replay checks speech, the replay's own mechanics (held keys, a release never passed, cutting speech, caret watches) and the leak and run-twice checks, each shown failing on a broken recording; replay tests check speech and whole features, and logic is tested by unit tests (Dickson, 2026-12-09). (From the prototype.) Built so far on the cooked `Platform` (Claude, 2026-12-11): `mockapp_dialog`, `explorer_focus`, `dialog_in_notepad`, `verbatim_menu_exit` and `quit_with_the_verbatim_menu_open` recorded at the default level and replayed exactly, twice each, with the same speech; `switching_windows` and `notepad_caret` not yet recorded on the rewrite; held keys, cutting speech, caret watches and the leak check not yet replayed; the replay's platform to be rebuilt over raw traits (the coordinator's decision of 2026-12-11).
  - [ ] Core's whole-run checks over Verbatim's recordings: scenario replay's leak and run-twice checks, restored. The rig's scripted peers are built. (From the prototype.)
  - [ ] A dump replays across all processes in scenario replay, and becomes a permanent replay test at once. (From the recorder section.)
  - [x] The tooling still shaped for NVDA's recordings changed (`cargo xtask scenario nvda` with its recorder, the two world names in `verbatim-scenario`, the replay's speech timing from NVDA's lines, the world server's C interface), and the world written by hand deleted with the world server (Dickson, 2026-12-11). (From the prototype.) Built on the replay branch: NVDA runs twice alone for `nvda.txt` (Claude, 2026-12-11).
  - [ ] The tests deleted with NVDA's recordings returned over Verbatim's: the old capture's check of its element-valued properties against recorded data (deleted with the capture), the replay's speech length test from a real recording, and scenario replay's test that, with no scenario named, every scenario with a recording is replayed. (From the prototype.)
  - [x] Tests for the replay runner, with no typed world builder (Dickson, 2026-12-09). (From the tests' rework, by way of the recording build.) Built: each check shown failing on a broken recording, `crates/verbatim-scenario-replay/tests/broken.rs` (Claude, 2026-12-11).
  - [ ] The runner's markers written to their own file and merged in sealing ([the recording's design](../design/recording.md), section 6.3), since this build rewrites the runner. (From the recording's writers' build, Dickson, 2026-12-10.)
  - [ ] `Bench::result`'s check that a request is answered once, untested since the tests' rework deleted the hand-written worlds, and the readers' harnesses, which do not fail on a read the recording could not answer (scenario replay reports those misses itself): tested or removed with the replay runner. (From the recording build.)
- [ ] The hook swallows only the gestures the new Core has a command for: its table built from Core's commands (`features::COMMANDS`), so a key Core cannot run passes to the application; Core owns the bindings, builds a new table whenever they change (a gesture remapped, an extension enabled, installed, disabled or uninstalled) and publishes it whole to the hook, which reads the current table at each key without waiting (Dickson, 2026-12-09).
- [ ] The tests' rework's second part, after live focus (Dickson, 2026-12-09):
  - [ ] `xtask`'s checks run against a tree broken on purpose, and the inline copy in `waits.rs` removed.
  - [ ] Capture's fakes failing on any read they do not model.
  - [ ] The end-to-end end-of-run check failing on a read error.
  - [ ] The theme panel's recorded calls and the terminal memory's results asserted whole.
  - [ ] `verbatim-ia2`'s marker tests on its own feature, and mockapp's provider code given tests through the API matrix, before the old crates that run them are deleted.
  - [ ] The inexact assertions made exact; the swallowed cleanup errors, the agent's polled start and the elapsed-time bound replaced; the shared helpers (the kept crates' test audit of 2026-12-09).
  - [ ] The outpost made two types, unassigned and assigned, `assign` consuming the first and returning the second, so that only an assigned outpost has the entry that takes an `Ask`.
- [ ] Who owns the settings and writes `settings.toml` in the rewrite ([its design](../design/settings-owner.md), its saver thread approved, Dickson, 2026-12-10): the saver thread, and Core the one owner of every setting saving the whole file at every change as the guardian design relies on, the speech section passed through unchanged; the apply step with the speech side is the product phase's speech reducer's.
- [x] The old app's thread priorities matched in the rewrite, each set through `verbatim_process::scheduling::prioritize_role`: `Highest` for Core's thread, Core's shell I/O thread, the keyboard hook's thread, each reader's main thread, which reads Core's pipe, and the IAccessible2 event thread, and MMCSS "Pro Audio" for the audio render thread. Built: 1066abc81, 6b53961bf, b37d6c7ae and e60ae4659.
- [x] The tray icon and Verbatim's menu kept when the rewrite's shell takes over `verbatim-gui`, opened by Verbatim+V and from the tray icon, the menu holding one item, Exit, for now (Dickson, 2026-12-10); the control plane's `OpenMenu` request built with it. The menu's other items are the product phase's ("Verbatim's own windows: menu, settings and exit"). Its end-to-end scenarios moved to live focus's build ([live focus](../design/live-focus.md), section 8.3).

### Placement and machinery

- [x] Today's product moved to a `legacy` branch with a `pre-rewrite` tag. Ticked: fd4580f68.
- [ ] The regression cases in today's Core and mockapp tests carried into scenarios or record tests before the tests that hold them are deleted: each test listed mechanically with what it asserts, and each re-expressed or ruled obsolete with a reason, in whichever phase deletes it (Claude, 2026-12-03). The list is [the regression cases to carry](../porting/regressions/readme.md).
- [ ] The ten fixes with no row in the regression list made tests before the code they fixed is deleted: in speech de8f50cb5, ed6a539a3 and 3ebb7be05; in the app c60ae1e35 and 6869fcf28; in the listener 5b4d1ad83 and b842c487b; in the outpost f2ff96d86, b85340dfb and 08252555d (Dickson, 2026-12-06).
- [ ] Every feature and gesture row of [the test coverage list](../../books/dev/src/reference/test-coverage.md) mapped to a product-phase item, so that no feature of today's code is forgotten once it leaves main; the deletion below waits until every row is mapped (Dickson, 2026-12-09).
- [ ] Today's Core and reader crates deleted from main in the deletion's order (design.md, "Placement"): the new Core and readers built beside them, mockapp, `xtask/src/conformance.rs`, `verbatim-e2e` and `verbatim-app` each moved onto the new ones, and today's deleted in the commit where the last one moves; leaf crates kept only after a check against the design.
  - [ ] The old app's `WM_QUIT` filter removed (C6; from the guardian's build).
  - [ ] `verbatim-guardian.exe` renamed `verbatim.exe` once the old app no longer builds that name (from the guardian's build).
  - [ ] One call error type through the `verbatim-ia2` and `verbatim-uia` wrappers' signatures, so no `.ok()` can swallow the call gate's refusal, a gone object or a defect, once the old readers no longer share the 188 signatures (the miss audit's root 2; deferred, Dickson, 2026-12-10).
  - [x] A UI Automation event's sender id passed in the callback, in place of the thread-local sender verbatim-uia read: the replay build's typed `UiaCallback`, its sender in the variant (Claude, 2026-12-11).
  - [ ] The hidden frame's marker removed: the window property `crates/verbatim-gui/src/hidden_frame.rs` sets and the old readers' checks of it (`verbatim-core`, `verbatim-outpost`, `verbatim-listener`, `verbatim-win32`'s frame checks), once the old app no longer shares the GUI; the rewrite says its menu by the never-shown frame and the menu's accessible name ([live focus](../design/live-focus.md), section 13; Claude, 2026-12-10).
  - [ ] `Pid` and `WindowHandle` non-zero, with no window and no process as their own variants, once the old crates' 494 sites are gone (the miss audit's root 3; Claude, 2026-12-10).
- [x] The model's messages: the three message kinds, held views, positions, the five outcomes, parsing at the boundary with typed answers per step kind from one shared crate. Built: 3788318b6 and 8c14b1e2f.
- [x] Core's queue and async reducer: jobs one at a time, waits only through `cx.ask` and the approved waits, the step-runner one small module, dumps naming the line each job waits at. Built: 8c14b1e2f. Live focus's build replaces "run what's pending" with `cx.drain` ([jobs and pump](../design/jobs-and-pump.md)).
- [ ] Records as [the state plan](../porting/state.md) shapes them: each owner's lifecycle outermost, each variant holding the fields valid in it; queue first; a request's or due's ticket in the variant that awaits it; the terminal monitor, the one monitor this phase builds; one map and one removal per owner; each focus-line entry's behaviours and their facts, chosen at its commit; sleep mode a field of the application's record.
- [ ] Out-of-turn input as NVDA, built with live focus ([live focus](../design/live-focus.md), sections 3.5 and 6.6): a key's speech cut a queued job, say-all stopping inside it, and a modifier's cut of another kind than `Command`, so that Control after Down Arrow does not end its caret wait; a desktop switch a queued focus that ends a caret wait and no other wait; Shift alone pausing speech as NVDA's does, which the replay of `mockapp_dialog` stops at today.
- [x] Tickets, kinds of job and the front view: one answer path per request, a dropped ticket cancelling its request, and a half-second check giving up what the user has left. Ticked: ee0c6a403.
- [x] Release by held views computed from Core's references. Ticked: ee0c6a403.
- [ ] `features.rs`, its folders and the built-in extensions' place:
  - [x] `features.rs`, the one central list declaring the enums features extend, with the `machinery/` and `features/<area>/` folders. Built: 8c14b1e2f.
  - [ ] Built-in extensions under `extensions/builtin/<module>/` with their own `locale/` folders.
- [x] Per-read types generated from the property table, so a property not asked for does not compile. Built: 8c14b1e2f.
- [ ] Phrases defined where spoken with `msg!`, the English file generated and other languages checked against its keys.
  - [ ] The guardian's message box text in the interface language, which it shows in English until phrases are translated (from the guardian's build).

### The slice's foundation

What the slice's focus and caret key build on, each built with live focus ([its design](../design/live-focus.md)) unless an item says otherwise.

- [ ] The foreground record, `Foreground`, NVDA's foreground object (`nvda/source/IAccessibleHandler/__init__.py:816` to 860, `nvda/source/eventHandler.py:402` to 413), written by the focus commit's foreground steps, with a foreground taken as a focus on its window's object ([live focus](../design/live-focus.md), sections 6.3 and 6.4).
- [ ] The last queued focus, `LastQueuedFocus`, NVDA's `lastQueuedFocusObject` (`nvda/source/eventHandler.py:173`), written as a focus joins the queue, which the repeat tests, the foreground rules and the limiter's exemption judge ([live focus](../design/live-focus.md), section 6.2).
- [ ] Focus speech itself, NVDA's `getPropertiesSpeech` (`nvda/source/speech/speech.py:2013`) with the properties each reason allows, and the presentable ancestors the focus enters ([live focus](../design/live-focus.md), sections 6.5 and 6.7). The focus line (`docs/design/typed-protocol.md`, site 1; `nvda/source/api.py:80` to 160) climbs by container from the new focus until an object equal to one of the old line, scanned from its end, giving the difference level; after 100 steps NVDA jumps to the desktop, a quirk ported as it is.
- [ ] Classic edit text through window messages, NVDA's `EditTextInfo` (`nvda/source/NVDAObjects/window/edit.py:166`), for the caret, the selection and the line (`EM_GETSEL`, `EM_LINEFROMCHAR` and the calls beside them), ahead of the rest of text, in the Core lane's rows from 2026-12-14 and 2026-12-16 (Dickson, 2026-12-06): the switching-windows scenario presses a caret key in the harness's Windows Forms text box (`crates/mockapp/text_box_form.cs`), which NVDA reads as a classic `Edit`, while Windows 11 Notepad is a RichEdit read through UI Automation, and review in a text box reads it. Formatting and RichEdit stay in the product phase. Built as its own build after the replay (Dickson, 2026-12-09).

### Checks from the first commit

- [x] No state ledger in ci: review judges each piece of state through a design's facts table and `REVIEW.md`'s state tables. Built: da02d35b8.
- [ ] The shared-state ratchet (`xtask/src/shared_state.rs`) at zero for the logic crates and Core.
- [x] Sealing: private fields, data-carrying enums private to their module, one fixture per record module, no struct literal of a sealed record outside its module. Ticked: 7e4f65079.
- [x] The `!Send` rule for Core's fact types, with a `compile_fail` doctest holding a fact across a wait. Built: 8c14b1e2f.
- [x] `#[derive(NamesIds)]` on messages, and references made only by readers. Built: 3788318b6 and b2621d6d0.
- [ ] Tiers: the model crate and the world server vocabulary, Core and the reader logic crates GPL logic with no Windows crate, the NVDA harness test tooling.
- [x] The existing checks kept: no sleeps in tests (`xtask/src/waits.rs`), the documentation check, Clippy pedantic, and the determinism `clippy.toml` extended to the logic crates. Ticked: 7e4f65079.

### Containment, the guardian, lints and unsafe

- [ ] Containment ([design](../design/containment.md)) on the new reducers: every thread and callback edge contained, a panic in a child ending only what it must, a native-exception handler in every child ending it with the exception's code, with no dump and its trace window written by a short-lived `MayBlock` thread of Core's shell, Windows Error Reporting never run, the GUI thread's rules, UI Automation callbacks given a cache-only platform (`CacheReads`) so they cannot call into an application, the stall report removed from the `Ping` answer (`Vitals.stalled`, `Reader::stalled`, `Input::Stalled`), a panicked worker retired by the crew's one transition, and the containment scan in `cargo xtask ci`.
  - [ ] Core's one panic path releasing the keys the hook holds, in order (from the guardian's build, whose hook holds none yet).
  - [ ] The control plane's `InjectFault`, in place of the guardian's debug-only `VERBATIM_TEST_FAULT` (from the guardian's build).
  - [ ] Core's memory cap (A2), its value measured (from the guardian's build).
  - [ ] MSAA calls stuck in an application cancelled through COM (from the guardian's build).
  - [ ] The panicking input written as a one-line dump (from the guardian's review).
  - [ ] `MayBlock` passed through the blocking calls that need it (from the guardian's review).
  - [ ] The hook thread's panic going through the restart path (from the guardian's review).
- [ ] One limit on Core's step, 1 second, judged from the busy stamp by the hook's bypass and the guardian alike, the guardian alone deciding a restart (containment, section 3; guardian, section 6); a legitimate step measured over it reported as a budget overrun; the readers' shutdown limit and the terminated bound shared by Core and the guardian from `verbatim_protocol::peer`.
- [ ] Measure the hook's removal in real use: the hook's calls counted against the key transitions raw input reports, a lead past the margin logged ([containment](../design/containment.md), section 4); a watcher is built only if a removal is shown (Dickson, 2026-12-08).
- [ ] Measure audio-driver stalls on the speech reducer's audio thread, the one that calls the driver: each call into the audio client and each wait for the device's buffer event timed, a long one logged ([the guardian](../design/guardian.md), section 6); a watch on that thread is designed only if stalls are shown (Dickson, 2026-12-08).
- [x] The guardian refuses a non-interactive session before replacing a running instance, as the old startup does (Dickson, 2026-12-07).
- [ ] The build's commit recorded in every trace dump, set in the dump format before it exists (Dickson, 2026-12-07).
- [ ] The end-to-end harness collects Core's dumps from where the guardian writes them and each crashed child's trace window from where Core's shell writes it, since Verbatim stops using Windows Error Reporting's folder (Dickson, 2026-12-07 and 2026-12-08).
- [x] The guardian ([design](../design/guardian.md)): the guardian process starts and restarts Core; Core's one panic path; the single instance and replacement through a private namespace (C6, C2's startup names); the launch rules; the end of the session; hang detection of Core's thread from its stamp, read once a second while the judgement is on (`Judging`); a dead Core's generation ended and waited out before the next Core starts; the restart breaker with its last restart without extensions, then shutdown; dumps of Core written from outside; Windows Error Reporting's dialog suppressed for a fast-fail. Its unbuilt parts are sub-items of containment above, of logging and latency, of the old app's deletion and of the phrases item. Built: 6aa4a9085 and the commits before it on its branch.
- [ ] Containment's and the guardian's tests: a unit test panics or throws at each kind of edge and asserts its stated outcome; registering raw input changes nothing in the Alt menu scenario; a forced native crash in an outpost, the listener and the synthesizer host each leaves its trace window, read as `ChildEnd::Crashed`, and no Windows Error Reporting entry; injected faults for a panic on Core's thread, a panic in Core's shell I/O, another Core thread's panic, a Core crash and a Core hang each speak the focus again, with the time to speech recorded; the breaker shuts Verbatim down on the third crash within 120 seconds; a Low-integrity process cannot stop or replace Verbatim; wake-ups and processor time measured before and after.
- [ ] After a Core restart the new Core starts only once the guardian has ended the old generation and waited out its processes, and a first focus read waiting for its outpost then ends with its stated outcome rather than silently.
- Lints and unsafe ([design](../design/lints-and-unsafe.md)):
  - [x] The panic-free lints workspace-wide in `[workspace.lints.clippy]`, every kept crate's violations fixed, and `unsafe_code` denied outside the wrapper crates. Built: e5dd4b73e and 45efb00f7.
  - [ ] The compile-time hardening ([lints and unsafe](../design/lints-and-unsafe.md), section 3):
    - [x] Per-reader result types: each reader its own job, outcome and asks, typed by a plain `Role`. Built: 42d96e9ab.
    - [x] `UnopenedElement`, opened only with its thread's `MayBlock`, which `Contained::kill` requires too. Built: 98a8ad4a9 and fdfaf1b56.
    - [x] The `Kept` token: keeping an element gives a token that only sending its message ends. Built: a0bf0103b.
    - [x] Core's and the shell's typestates for asks, launches, jobs and pipe writers. Built: 55d537164 and ab46173b0, with the asks', launches' and jobs' types before them.
    - [x] The simulator retired, its checks moved into Core's rig and scenario replay. Built: c538215ff.
    - [x] The handle wrappers holding their handles as `OwnedHandle`. Built: c6195c583.
    - [x] An overlapped operation in flight its own type, `InFlight`. Built: a1a666722.
    - [x] A debug build aborting at a COM release on a thread with no COM, a reader's main or hook thread. Built: b3ea9894f.
    - [x] Checked locks, `CheckedLock`, counted as shared state. Built: fd145c5ce.
    - [x] The hook's concrete callback type, the audio device made on its thread, the launch token dropped, and two small thread markers. Built: e9c74195f, 18b9809e8, 05825f8b9 and d8d633564.
    - [x] The `proven` module of `verbatim-text` removed, its producers returning slices. Built: c43479a1e.
    - [ ] Every other existing bug-only path removed, the audio mixer's fallbacks among them.
    - [x] Clippy's `wildcard_enum_match_arm` denied. Built: 3e10e681b.
    - [x] The self-check prompting on a new defect log, a silent early return, a hand-written `unsafe impl Send` or `Sync`, and an allowed panic lint. Built: 9ea1d99d5.
    - [x] Every crate's public fields audited and each real issue they allowed fixed, in place of a sealing check over every rewrite crate. Ticked: a339ce860.
    - [x] Core's rig written in domain terms, with an address type of its own for an outpost with a program. Built: a339ce860.
    - [x] The renames: `Driver` to `Reducer`, `Effect::Cull` to `DropStaleSpeech`, `Effect::Cut` to `StopAllSpeech`, and a `Say`'s fence to `latest_key`. Built: 5edd7ad7f and 56241cb8d.
  - [ ] The shared safe wrappers, which take the Windows calls `verbatim-app`, `verbatim-gui`, `verbatim-synth-host` and `verbatim-inspect` still make under a crate-level allow, and the safety held by convention made a type or an `unsafe fn` (design, section 5).
  - [ ] Bounds on walks, lists and strings applications control (U2 to U4). Test: the hostile mockapp mode passes within its stated bounds.
  - [ ] Terminal alignment in less than quadratic time. Test: the wide-row terminal test passes within its stated bounds.
  - [ ] Generated tests and fuzzing at the parsers (X12): each parser has its generated tests and a fuzz target in CI.

### Recorder, trace and whole-run checks

Logging and latency, and run recording, are in "Shells first" above, in the order of builds; the replay over the recordings is its item there.

- [ ] One recorder in Verbatim's readers, one format, two levels: the trace always on in every process's reducer, run recording when wanted (design.md, "Run recording", "The trace").
- [ ] The trace's ring bounded at 64 MiB with no bound on the number of inputs (Dickson, 2026-11-19); a dump never blocks a reducer.
- [x] The test corpus kept current by a one-way converter per format change and a CI load check; ad-hoc dumps carry no compatibility. Ticked: 179fbdf45.
- [x] The world server, written once in Rust with a C interface, with its conformance test. Ticked: ee0c6a403.

### Verification tooling

- [ ] The scenario file: one file drives NVDA's live run for the reference speech, then Verbatim's live run with video, in which Verbatim records its own world, then Verbatim's replay of that recording against the reference (Dickson, 2026-12-09; [ADR 0008](../../books/dev/src/reference/adr/0008-verification-without-recordings-of-nvda.md)); the recording is the whole run with setup; speech compared from the body's first step; each step's end, judged as [scenarios.md](../design/rewrite/scenarios.md) says ("How a step ends"), saved as a marker; common setups as named fixtures.
- [ ] A scenario expecting silence after a key waits for evidence that the key's effects have all been raised.
- [ ] Each scenario stores Verbatim's snapshot beside live NVDA's speech; CI checks Verbatim against its snapshot exactly; every difference from NVDA's speech cites a parity ledger entry; a script regenerates the known-differences list.
- [ ] NVDA's reference runs made in a batch's serial NVDA runs with Verbatim not running, while work that needs no desktop runs concurrently; recorded facts nobody used are reported.
- [ ] Failures grouped by where speech first differs.
- [ ] The real-API matrix with its build check, and the remote-program contract suite: every kind of program the builder produces runs against the real UI Automation core and real providers, checked against the same reads by ordinary calls; a kind with no case fails the build. The suite runs on the ARM64 runner too, which settles the architecture's risk R3 (remote operations on ARM64).
- [ ] Every scenario moved into the one-file format is checked for timing races, each fixed by waiting for evidence, never by a longer bound.
- [ ] Every scenario runs live on every push, recordings and scenarios kept short enough to afford it.
- [ ] CI's jobs changed for the rewrite: a Linux job that replays the corpus; the real-API matrix's job on Windows runners with a desktop; the `e2e` job kept green through the deletion's order and moved onto the new shells; `e2e-plan` sizing its groups from scenarios found by walking feature folders.
- [ ] The checks print one greppable line per failure (design.md, "Checks from the first commit").
- [ ] One startup and exit scenario asserting startup speech, the only place it is asserted.
- [ ] The end-to-end harness opens folder windows without minimizing a window left behind, so File Explorer's list keeps its focus.
- [ ] The agent's bring-forward takes its fast path, or the reason it cannot is named.
- [ ] A Verbatim in another machine is driven through the agent's network address.
- [ ] A new application's window failing to appear within the harness's wait is diagnosed from the run's `wait-chains.txt` before any rerun.
- [ ] A fresh GitHub runner's first start speaking the Start button rather than the desktop list: the trigger found or a warm-up start chosen.
- [ ] The agent gains a mouse request, so a double-click inside a word has a scenario.
- [ ] `cargo xtask trace scenario` and `cargo xtask measure` honour `CARGO_TARGET_DIR`.
- [ ] The trace tool's symbol lookup for ARM64X images, testable on the ARM64 runner; the ARM64 failure of `the_codeview_record_read_is_the_one_dbghelp_reports` (`verbatim-trace-waits`) reducer-caused from GitHub's logs.

### Porting tooling

- [x] The port list generated mechanically from NVDA's source as a superset, each item ported, placed in an extension or ruled out with a reason, regenerated when the NVDA pin moves ([the port list](../porting/port-list/readme.md)). Built: 9378e99dd.
- [x] Parity per phase as one number, `cargo xtask parity`, checked by `cargo xtask docs`. Built: 257463929.
- [x] `TODO(port)` and `PERF(port)` markers counted in CI, per crate, a malformed one failing it. Built: 257463929.
- [ ] The measure of a change: outside touches and spread against the files NVDA touches for the same behaviour.
- [x] A fast local check, `cargo xtask check` (`books/dev/src/how-to/setup.md`). Built: fafb6e083 and da84cf7ab.
- [x] The builder's self-check, `cargo xtask selfcheck` (`books/dev/src/how-to/setup.md`). Built: 527305853.

### The prototype

The prototype is the model's real test. A third change to the design of the queue or the protocol while building it stops the build, and the model is reconsidered with Dickson before anything is built on it; a contradiction of the model found in review or while building stops it the same way (Dickson, 2026-12-04).

- [ ] The checks and empty roots; the `compile_fail` doctests fail as they must.
- [x] The model's messages and their parse, with fixtures. Built: 3788318b6.
- [x] Core's reducer, queue, `Out` records and held views against scripted fake peers. Built: 8c14b1e2f.
- [x] Core's whole-run checks' scripted peers in the rig, which replaced the simulator over Core; the leak and run-twice checks over Verbatim's recordings are in the replay's item. Built: c538215ff.
- [ ] The two worked examples built and their lines and outside touches measured against the 2-times target.

### Replaced and removed

Each tool, crate, command or harness the rewrite replaces, with its replacement and when it goes (Claude, 2026-12-03, from design.md).

- [ ] `old/verbatim-core` (today's Core, its event queue and its flight recorder): replaced by Core's `machinery/` and `features/<area>/`, the flight recorder by the trace; deleted in the deletion's order, after its tests' regression cases are carried.
- [ ] `old/verbatim-replay` and `cargo xtask replay` (a Core-only flight dump through the reducer): replaced by a trace dump replayed across every process in scenario replay; deleted with Core.
- [ ] `old/verbatim-outpost` and `old/verbatim-outpost-logic`: replaced by the outpost's reducer, workers and executor generic over `Platform`; deleted in the deletion's order.
- [ ] `old/verbatim-listener` and `old/verbatim-listener-logic`: replaced by the listener's reducer and executor; deleted in the deletion's order.
- [ ] `old/verbatim-supervisor`: replaced by Core's shell launching, holding and ending its children; deleted in the deletion's order.
- [ ] `old/verbatim-app`'s idle query (`old/verbatim-app/src/idle.rs`), flight dump (`old/verbatim-app/src/flight_dump.rs`) and the decisions in `main.rs`: replaced by the `Barrier` step, the trace's dump and the shells over the new reducers; rewritten with the shells.
- [x] `crates/verbatim-event-record`: kept as a standalone tool that records what applications send with no screen reader running, a reference independent of Verbatim's own hooks (Dickson, 2026-12-09); the old capture's hook code it uses moved into it as `hooks.rs` when that crate was deleted (Claude, 2026-12-11).
- [ ] The flight recorder (`old/verbatim-core/src/flight_recorder.rs`): replaced by the trace; deleted with Core.
- [ ] `cargo xtask nvda compare`: superseded by each scenario's live NVDA run; deleted once the scenario format runs NVDA for its reference.
- [ ] No end-to-end scenario, local-only or not, is deleted as scenarios move to the new format without Dickson's explicit approval, each proposed deletion naming what still covers it, and never the only end-to-end test of a feature or a protected scenario (the quit scenarios, `controlled_list_selections`) (Dickson, 2026-11-21).
- [ ] The central scenario registry (`crates/verbatim-e2e/src/registry.rs`): replaced by scenarios found by walking feature folders; deleted when the runner walks them, with `crates/verbatim-e2e`'s scenarios rewritten into the one-file format area by area.
- [ ] The compare tool's allowlist of differences (`crates/verbatim-e2e/src/compare.rs`): replaced by the snapshot beside NVDA's speech, each difference citing its parity entry; deleted with compare mode.
- [ ] The startup assertion in every scenario: replaced by the one startup and exit scenario; removed as each scenario moves to the new format.
- [ ] mockapp's tests that drive Core: removed area by area once that area's recordings pass, the matrix covers its calls and their regression cases are carried; mockapp itself stays as a scripted provider for live API tests and recordings.
- [ ] UI Automation read shapes (`crates/verbatim-uia/src/shape/`) and the `xtask` shapes check (`xtask/src/shapes.rs`): replaced by per-read types generated from the property table; deleted when the readers' reads are table-driven.
- [ ] `verbatim-model`'s request list (`Op` in `old/verbatim-model-old/src/batch.rs`): split into the shared step list with typed answers; rewritten in the model crate at the prototype's start.
- [ ] The old step executors, `crates/verbatim-uia-rops/src/batch/` and `crates/verbatim-ia2/src/batch.rs` with its text steps, which run the old `Op`: deleted with the old outpost, never wrapped under `Platform`, so that one step list remains (Dickson, 2026-12-06).
- [x] `verbatim_model::protocol::Responder`, which `verbatim-gui` and `verbatim-speech` use: moved before the old `protocol/` module is deleted (Dickson, 2026-12-06); it is `verbatim_model::responder` since the old model moved into `old/verbatim-model-old` (Claude, 2026-12-12).
- [ ] Hand-maintained message ids and `.ftl` strings in `crates/verbatim-i18n`: replaced by `msg!` phrases with a generated English file; converted feature by feature.
- [ ] Terminal reading in `crates/verbatim-text`: moves into Core's `features/terminal/` in the product phase; segmentation stays in `verbatim-text`.
- [ ] `crates/verbatim-speech`'s priority lanes and shared locks: replaced by the speech reducer in the product phase.
- [ ] `old/verbatim-reader-rules` (NVDA's class verdict and thread limit, shared by both readers): rewritten into the readers' logic; deleted when the readers' reducers carry its rules (Claude, 2026-12-03).
- [ ] `old/verbatim-model-old` (the old product's requests, tells, batches and protocol) and its crate guide `books/dev/src/reference/crates/verbatim-model-old.md`: deleted with the last old crate and the shared crates' old-path modules that name it (Dickson, 2026-12-12).
- [ ] `crates/verbatim-term-sim` and the terminal conformance commands (`cargo xtask regenerate-terminal-conformance-expectations`, `conformance-player`, `record-terminal-streams`): kept until terminal recordings cover their cases, then deleted (Claude, 2026-12-03).
- [ ] The ownership check's pure-owner rule (`xtask/src/ownership.rs`): its scanner is dropped in favour of the determinism `clippy.toml` on the logic crates and the tier rules; the hook and audio thread rules stay (Claude, 2026-12-03).
- [ ] `cargo xtask nvda capture` and the NVDA transcript add-on: replaced by each scenario's live NVDA run; deleted once the scenario format runs NVDA for its reference (Claude, 2026-12-03).
- [ ] `crates/verbatim-ext` and `crates/verbatim-ext-api`: replaced whole by the rewrite's extensions design in the extensions phase (Claude, 2026-12-03).
- [ ] Once today's crates are deleted, a new worktree's first build made faster, by removing the tree's own path from the crates that remain, so that worktrees can reuse their builds too (Dickson, 2026-12-04).

The documents that describe today's code, each deleted or rewritten when the code it describes goes, in whichever phase that is (Claude, 2026-12-03):

- [ ] `books/dev/src/reference/crates/verbatim-core.md`: deleted with `old/verbatim-core`; Core's new guide describes `machinery/` and the features.
- [ ] `books/dev/src/reference/crates/verbatim-replay.md`: deleted with `old/verbatim-replay`.
- [ ] `books/dev/src/reference/crates/verbatim-outpost.md` and `verbatim-outpost-logic.md`: deleted with their crates; the outpost's new reducer gets its own guide.
- [ ] `books/dev/src/reference/crates/verbatim-listener.md` and `verbatim-listener-logic.md`: deleted with their crates; the listener's new reducer gets its own guide.
- [ ] `books/dev/src/reference/crates/verbatim-supervisor.md`: deleted with `old/verbatim-supervisor`.
- [ ] `books/dev/src/reference/crates/verbatim-reader-rules.md`: deleted with `old/verbatim-reader-rules`.
- [ ] `books/dev/src/reference/crates/verbatim-app.md`: rewritten with the shells over the new reducers.
- [ ] `books/dev/src/reference/crates/verbatim-model.md`: rewritten with the shared step list and its typed answers.
- [ ] `books/dev/src/reference/crates/verbatim-uia.md`: its read shapes removed with `crates/verbatim-uia/src/shape/`.
- [ ] `books/dev/src/reference/crates/verbatim-i18n.md`: rewritten when `msg!` phrases replace the hand-maintained message ids.
- [ ] `books/dev/src/reference/crates/verbatim-e2e.md`: rewritten as scenarios move into the one-file format, the registry and compare mode going.
- [ ] `books/dev/src/reference/crates/verbatim-term-sim.md`: deleted with `crates/verbatim-term-sim`.
- [ ] `books/dev/src/reference/crates/verbatim-synth-espeak.md` and `verbatim-synth-onecore.md`: rewritten as the synthesizer extensions in the extensions phase.
- [ ] `books/dev/src/reference/crates/readme.md`: each removed crate's entry removed with it.
- [ ] `books/dev/src/explanation/design/listener-without-connections.md`: rewritten over the listener's new reducer.
- [ ] `books/dev/src/explanation/design/ownership.md`: rewritten over the new reducers and their records.
- [ ] `books/dev/src/explanation/design/uia-shapes.md`: deleted with the read shapes.
- [ ] `books/dev/src/explanation/design/wake-ups.md`: rewritten over the skeleton's shells and transport.
- [ ] `books/dev/src/reference/glossary.md`: each term of deleted code removed with it.
- [ ] `books/dev/src/how-to/nvda.md`: rewritten when each scenario's live NVDA run replaces `cargo xtask nvda capture` and `cargo xtask nvda compare`.
- [ ] `books/dev/src/how-to/e2e.md`: rewritten with the one-file scenario format and the runner that walks feature folders.
- [ ] `books/dev/src/how-to/mockapp.md`: its tests that drive Core removed with them.
- [ ] `books/extensions/src/` (every page) and `books/user/src/reference/extension-install-dialog.md`: rewritten from the rewrite's extensions design when the extensions phase replaces `crates/verbatim-ext`.
- [ ] `docs/flaky-tests.md`: each entry deleted when its scenario is rewritten or removed.

### Kept after a check

The crates the rewrite keeps (Dickson, 2026-12-03). Each is checked before the rewrite builds on it: no state that must not occur can be written, no value stands for a miss, no concurrency is written by hand, and the code meets CLAUDE.md's coding standards. A crate is checked off once its findings are fixed.

- [x] `crates/verbatim-uia`, but its read shapes, which are replaced above: `UIA_READY` and `MTA_USAGE` made one lifecycle value, and the registry's reverse map folded into its elements' record. Ticked: e1a8fcc9c.
- [x] `crates/verbatim-uia-rops`: `ProgramCache` made a root, and its null string read as an empty one fixed ([its guide](../../books/dev/src/reference/crates/verbatim-uia-rops.md)). Ticked: e1a8fcc9c.
- [x] `crates/verbatim-ia2`: its empty list for an unsupported relation left to the old code, which `Related::NotSupported` replaces ([asking the readers](../porting/readers.md)); `DESKTOP_NAME_HOOK`'s and `ThreadTimer.id`'s 0 sentinels, and `MARKER_CALLBACK`'s copy of `HookSet`. Ticked: 4b8baba68.
- [x] `crates/verbatim-win32`: its functions that answer 0 or an empty string for no window converted at the Windows `Platform`'s boundary ([its guide](../../books/dev/src/reference/crates/verbatim-win32.md)). Ticked: 13642c7f6.
- [x] `crates/verbatim-input-windows`: `HookState.desktop_switches` folded into the decision machine's own count, and the virtual-key code and the typed text's layout no longer defaulted. Ticked: 74aeedce2.
- [x] `crates/verbatim-audio-wasapi`: the stand-in signal and its refusal flag removed, the device's event made or the mixer not built, the clock frequency no longer defaulted, and a failed wait an error that stops its waiter. Built: 1417a171c; ticked in 74aeedce2.
- [ ] `crates/verbatim-audio`: `AudioLoop.format` and `underruns` mirrored into atomics, and its running and ran-dry flags. The audio thread publishes each format whole, with its generation, once per change through `arc-swap`, read as one snapshot and absent before the device opens; the packed word, its 16-bit generation and its defaults of 0 go, and the underrun count stays one counter (Dickson, 2026-12-09). Its `signal` and `source` now fail rather than stand another kind of signal in.
- [ ] `crates/verbatim-synth-espeak` and `crates/verbatim-synth-onecore`, which move into synthesizer extensions passing one contract suite in the extensions phase.
- [ ] `crates/verbatim-i18n`, its messages converted as given above.
- [ ] `crates/verbatim-config`, whose settings format is a public contract.
- [ ] `crates/verbatim-control`, a public contract: `Registry` beside `Connections` made one record per connection, and `SpeechHistory`'s `None` standing for two states.
- [x] `crates/verbatim-process`. Ticked: e1a8fcc9c.
- [ ] The Windows shims in `old/verbatim-app` (`clipboard.rs`, `datetime.rs`, `strokes.rs`, `session_lock.rs`, `screen_reader_flag.rs`, `error_sound.rs`), kept as each gets a new sink for its posts in the new shells (Dickson, 2026-12-06).
- [ ] `crates/verbatim-agent`.
- [ ] `crates/verbatim-term-sim`, until terminal recordings cover its cases.
- [ ] `crates/verbatim-test-console`.
- [ ] `crates/verbatim-faults`.
- [ ] `crates/mockapp`, without its tests that drive Core.

Also kept, with the same check, with the audit's findings in them: `verbatim-input` (`DecisionMachine.held_modifiers` beside `keys_down`, `repeat_count` beside `last_gesture`), `verbatim-gui` (`g_wake_window` copying `Shell.frame`) and `verbatim-synth-host` (the current, cancelled, ended and clean-end flags in `Commands`); and `verbatim-trace-waits`, `verbatim-inspect`, `verbatim-synth-hosted`, `verbatim-synth-capture`, `workspace-hack`; and `cargo xtask` `ci`, `docs`, `e2e`, `e2e-plan`, `e2e-group`, `e2e-durations`, `coverage`, `park`, `trace`, `measure`, `demo`, `windows-terminal`, `warm-speech` and `ownership`'s ratchet.

### NVDA items in the prototype slice

Generated from the port list; each is built in the slice and its NVDA reference runs kept until its area is complete.

#### Event intake

- [ ] Event `gainFocus` from WinEvents: EVENT_SYSTEM_FOREGROUND raises `event_gainFocus`; EVENT_OBJECT_FOCUS raises `event_gainFocus`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:36`, `nvda/source/IAccessibleHandler/internalWinEventHandler.py:45`. Core: prototype slice: focus. Verbatim has it: test-coverage "Focus announcement".

#### Focus and announcements

- [ ] `NVDAObject.event_gainFocus`: speaks the newly focused object. `nvda/source/NVDAObjects/__init__.py:1365`. Core: prototype slice: focus. Verbatim has it: test-coverage "Focus announcement".
- [ ] `NVDAObject.event_caret`: speaks the caret's movement. `nvda/source/NVDAObjects/__init__.py:1424`. Built with `Edit.event_caret`'s check that drops a caret event whose selection is unchanged (`nvda/source/NVDAObjects/window/edit.py`; [classic edit](../design/classic-edit.md), section 8) (Claude, 2026-12-10). Core: prototype slice: a caret key. Verbatim has it: test-coverage "Caret keys".

#### MSAA objects

- [ ] `IAccessible.event_caret`: speaks the caret's movement. `nvda/source/NVDAObjects/IAccessible/__init__.py:2068`. Core: prototype slice: a caret key. Verbatim has it: test-coverage "Caret keys".

#### UI Automation objects

- [ ] `UIA.event_gainFocus`: speaks the newly focused object. `nvda/source/NVDAObjects/UIA/__init__.py:1623`. Core: prototype slice: focus. Verbatim has it: test-coverage "Focus announcement".

#### Text and editing

- [ ] `EditableText.caret_moveByLine`: Up, Down, Page Up, Page Down, Control+Home and Control+End: moves the caret and speaks the line. Keys: `kb:upArrow`, `kb:downArrow`, `kb:pageUp`, `kb:pageDown`, `kb:control+home`, `kb:control+end`. `nvda/source/editableText.py:267`. Core: prototype slice: a caret key. Verbatim has it: test-coverage "Caret keys".

## Verification

- Scenarios: the slice's three sequences live (a focus change, an outpost generation ending, an application exiting), three runs each; the startup and exit scenario; a caret key in Notepad, run with live NVDA for its reference, then with Verbatim live, recorded and replayed.
- Recordings: Verbatim's own of mockapp's UI Automation dialog and File Explorer's steps, replayed against live NVDA's speech.
- Matrix cells: the focus slice's steps (focus read, ancestors, the foreground, follow) for UI Automation plain and remote and MSAA, and every remote-program kind in the contract suite.
- Live applications: File Explorer and Notepad.

## Exit

- Every item above is checked or ruled, and every crate in "Kept after a check" has passed its check.
- The slice's scenarios pass live on every push.
- The prototype's NVDA reference runs stay until their areas are complete in the product phase.

## Progress

Parity: 0 of 11 NVDA items in scope done.

Out of scope: 0 rows of this phase fall under the rulings of 2026-12-03 (discontinued applications' modules, the add-on store, usage statistics).
