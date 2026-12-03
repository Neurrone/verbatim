# Skeleton

The skeleton is the rewrite's foundation: the processes and their transport, Core's queue, async driver and records, the trace and world capture, the simulator, the scenario format, the real-API matrix with its build check and the remote-program contract suite, and the porting tooling. It is proved on the prototype slice (focus, a caret key, a review key, say-all and terminal output), and it carries containment, the guardian, and the lints and unsafe rules from its first commit. Every later phase builds on it; it depends on nothing but the decisions of record.

## Rules that apply

- [The porting guide](../porting/readme.md): how each NVDA pattern is written in Verbatim, the planned records, and the rules every port follows; read it before porting any item.
- [The rewrite's agreed scope](../design/rewrite/scope.md): every section. It wins over [the rewrite's design](../design/rewrite/design.md) where they differ.
- [ADR 0007, the rewrite](../../books/dev/src/reference/adr/0007-the-rewrite.md): "Where the work happens", "The processes", "How a feature's control flow is written", "Values that go stale across a wait", "Where state lives", "Input handled out of turn", "How Core asks the readers", "How the source is organized" and "Verification".
- [ADR 0002](../../books/dev/src/reference/adr/0002-no-screen-reader-per-outpost.md): Core stays the one judge of keys and focus.
- [ADR 0003](../../books/dev/src/reference/adr/0003-readers-tell-core-asks.md) and [ADR 0006](../../books/dev/src/reference/adr/0006-one-owner-per-fact.md), as amended by ADR 0007.
- [The testing standard](../../books/dev/src/reference/testing.md) for every test.

## Designs needed before building

- The design revised around the scope: [design.md](../design/rewrite/design.md) still describes `verbatim-next-*` crates beside today's product, a measurement gate that stops work, `cargo xtask nvda compare` kept for exploration, and expectation files that must equal NVDA's speech; the scope replaces each (today's product on the `legacy` branch, no gate that stops the rewrite, recording with live NVDA, and Verbatim's own snapshot beside NVDA's speech). It must decide the scenario file format, the recording's markers (the body's first step and each step's end), named fixtures, and how the scenario runner walks feature folders.
- The translation guide: GPL-tier feature code mirrors NVDA's names, order and control flow; the "don't translate" list names the NVDA mechanisms replaced rather than ported (Python's dynamic overlay classes, `wx` helpers, the event pump, ctypes structures read across processes, the add-on loader); the `TODO(port)` and `PERF(port)` markers and their CI count.
- The real-API matrix's file and its build check: one cell per batch step, read, event and action by UI Automation (plain and remote), MSAA, window messages, IAccessible2, the Java bridge and Office's object models, each supported, planned or not applicable.
- The text interface's design (NVDA's `TextInfo`: ranges, units, the caret and selection, formatting, over the batch's text steps), needed before the prototype grows past the focus slice; its building is the product phase's.
- Containment, the guardian and the lints are already designed ([containment](../design/containment.md), [the guardian](../design/guardian.md), [lints and unsafe](../design/lints-and-unsafe.md)); each is checked against the new roots before it is built, since all three were written for today's threads.

Decisions waiting for Dickson:

- The prototype's slice, the port order and the phases (scope, "Open").
- Every new batch step (scope, "How Core asks the readers").
- The names "trace" and "world capture" (design.md, "All decisions for Dickson").
- A lint-runner dependency such as dylint, if Clippy cannot carry the carry-marked rule.
- The outcome-rule form for points where NVDA's outcomes depend on thread order, revisited with worked examples during the build.
- The control protocol's version 5, a public contract: `FocusReport` naming the committed focus, the pending entries, the asked request with its due time and the held ids; a latency stage for the event queue and a "no longer awaited" end; the event stream carrying executed entries, with dropped, merged, given-up and refused tells on a separate subscription so a flood does not disconnect a subscriber; `DumpTree` outside the event queue.
- The changes to `CLAUDE.md` and `REVIEW.md` the scope lists: local end-to-end runs only for shells, the hook, audio, the GUI, timing, threads and event subscriptions; the compare-mode evidence line in its approved wording; no git command that lets parallel agents destroy each other's work; a workaround needing a paragraph of justification is wrong code; reviewers see only the diff.
- The real-use loop, an option not decided.

## The work

### Placement and machinery

- [ ] Today's product moved to a `legacy` branch with a `pre-rewrite` tag; today's Core and reader crates deleted from main, leaf crates kept only after a check against the design (scope, "Placement").
- [ ] The model's messages: the three message kinds, held views, positions, the five outcomes, parsing at the boundary with typed answers per step kind from one shared crate (design.md, "The protocol").
- [ ] Transport: first in, first out pipes with no merge, priority or drop; the listener's coalescing under Core's filters and credit granted on every message Core sends, foreground and focus tells exempt; liveness judged by any message from the peer.
- [ ] Core's queue and async driver: jobs run one at a time, waits only through `cx.ask` and the approved waits ("run what's pending" and a wait for blocking work on Core's side); the step-runner one small module; stages named in dumps.
- [ ] Records: each owner's record holds its `decided` and `observed` halves; out-of-turn handlers, answers included, receive a view reaching only `observed`; one map and one removal per owner; `FocusKind` on the committed focus; sleep mode a `decided` field of the application's record.
- [ ] Out-of-turn input as NVDA: a key's speech cut a queued job, say-all stopping inside it; a desktop switch a queued focus ending the running job's wait through the pending-focus end cause.
- [ ] Tickets, end causes and the front view: every request has exactly one answer path, and dropping the owner's ticket cancels the request.
- [ ] Release by held views computed from Core's records.
- [ ] The listener walks a kept element's ancestors by plain calls, never by a remote program.
- [ ] Reader roots and workers: threads hold no state, a worker's arena holds its COM objects, a completion carries its worker generation; executors generic over `Platform` so the simulator runs them.
- [ ] The supervisor's root as a pure state machine, with the clock and I/O completions as inputs, and readiness one of its decisions, announced only once every hook is installed and Core knows the focus.
- [ ] `features.rs`, the one central list declaring the enums features extend; `machinery/` and `features/<area>/` folders; built-in extensions under `extensions/builtin/<module>/` with their own `locale/` folders.
- [ ] Per-read types generated from the property table, so a property not asked for does not compile.
- [ ] Phrases defined where spoken with `msg!`, the English file generated and other languages checked against its keys.

### Checks from the first commit

- [ ] The ledger (`xtask/src/ledger.rs`) over every root, following field types into other workspace crates, with no known copy for new roots.
- [ ] The shared-state ratchet (`xtask/src/shared_state.rs`) at zero for the logic crates and Core.
- [ ] Sealing: private fields, data-carrying enums private to their module, one fixture per record module, no struct literal of a ledger type outside its module.
- [ ] The `!Send` rule for Core's fact types, with a `compile_fail` doctest holding a fact across a wait.
- [ ] `#[derive(NamesIds)]`, id values made only where a reader's message is parsed.
- [ ] The spike of the carry-marked lint at the start.
- [ ] Tiers: the model crate and Core platform-neutral in their tiers, the reader logic crates GPL logic with no Windows crate, the world server platform-neutral, the NVDA harness test tooling.
- [ ] The existing checks kept: no sleeps in tests (`xtask/src/waits.rs`), the documentation check, Clippy pedantic, and the determinism `clippy.toml` extended to the logic crates.

### Containment, the guardian, lints and unsafe

- [ ] Containment ([design](../design/containment.md)) on the new roots: every thread and callback edge contained, a panic in a child ending only what it must, a native-exception handler in every child writing Verbatim's own dump so Windows Error Reporting never runs (L5), a GUI that cannot start never stopping Verbatim's start, the GUI thread's rules, the raw-input hook watcher with its reinstall, liveness judged from the working threads (pongs cannot see a stalled listener WinEvent thread), the containment scan in `cargo xtask ci`.
- [ ] One judge of Core's liveness: the hook's bypass and the guardian's limit judge the same fact, so the design names one; the hook's resync releases every held key, leaving none down.
- [ ] The guardian ([design](../design/guardian.md)): `verbatim.exe` starts and restarts Core; Core's one panic path releasing held keys in order; the single instance and replacement through a private namespace (C6, C2's startup names); the launch rules; the end of the session; hang detection from Core's stamps; old children exiting before their replacements; the restart breaker with its last restart without extensions, then shutdown; dumps of Core written from outside; Windows Error Reporting's dialog suppressed for a fast-fail; a memory cap on Core (A2); the 1-second silence budget; MSAA calls cancelled through COM; the `WM_QUIT` filter removed (C6).
- [ ] Containment's and the guardian's tests: a unit test panics or throws at each kind of edge and asserts its stated outcome; the keyboard hook is reinstalled after its removal; a forced native crash in an outpost, the listener and the synthesizer host each leaves a dump in Verbatim's folder and no Windows Error Reporting entry; injected faults for a Core panic, a relay panic, another Core thread's panic, a Core crash and a Core hang each speak the focus again, with the time to speech recorded; the breaker shuts Verbatim down on the third crash within 120 seconds; a Low-integrity process cannot stop or replace Verbatim; wake-ups and processor time measured before and after.
- [ ] After a Core restart the guardian holds launches up to its grace, and a first focus read waiting for its outpost then ends with its stated outcome rather than silently.
- [ ] Lints and unsafe ([design](../design/lints-and-unsafe.md)): the panic-free lints workspace-wide in `[workspace.lints.clippy]`, no fallback that could only be a logic bug, `unsafe_code` denied outside the wrapper crates, bounds on walks, lists and strings applications control (U2 to U4), generated tests and fuzzing at the parsers (X12). Tests: the hostile mockapp mode and the wide-row terminal test pass within their stated bounds, and each parser has its generated tests and a fuzz target in CI.

### Recorder, trace and simulator

- [ ] One recorder in Verbatim's readers, one format, two levels: the trace always on in every process's root, world capture when wanted (design.md, "World capture", "The trace").
- [ ] The trace's ring bounded at 64 MiB with no bound on the number of inputs (Dickson, 2026-11-19); a dump never blocks a root.
- [ ] A dump replays across all processes in the simulator, and becomes a permanent replay test at once.
- [ ] World capture: the snapshot policy, JSON Lines with a versioned header, raw calls and raw variants written with the parse applied only at replay, a scrub step before any recording joins the corpus.
- [ ] The test corpus kept current by a one-way converter per format change and a CI load check; ad-hoc dumps carry no compatibility.
- [ ] The cost of world capture per event at the worst case (a terminal flood, a busy web page), measured before it stays on in live runs.
- [ ] The world server, written once in Rust with a C interface, with its conformance test.
- [ ] The simulator: seeded scheduler, choices, shrinking with the seed stored with the commit, fault kinds, invariants checked every run (every request ends once, every `Out` record has a live owner, element counts bounded in a long world), the interleaving mode.
- [ ] Generated worlds under the four rules: cited evidence, measured timing, failures counting only when reproduced live, headless NVDA judging.

### Verification tooling

- [ ] The scenario file: one file drives NVDA's recording, Verbatim's recording and the live run with video; the recording is the whole run with setup; speech compared from the body's first step; a step ends on the application's state plus quiet, saved as a marker; common setups as named fixtures.
- [ ] A scenario expecting silence after a key waits for evidence that the key's effects have all been raised.
- [ ] Each recording stores Verbatim's snapshot beside live NVDA's speech; CI checks Verbatim against its snapshot exactly; every difference from NVDA's speech cites a parity ledger entry; a script regenerates the known-differences list.
- [ ] Each scenario recorded twice when first recorded, to learn its noise; recorded facts nobody used are reported.
- [ ] Failures grouped by where speech first differs.
- [ ] The detail only NVDA needs captured behind a setting passed to Verbatim, always on in development and on the runner.
- [ ] Headless NVDA under the harness rules (strict stand-ins, simulated clock, full pump, the stand-in synthesizer, both capture streams, the limiter on), checked against live NVDA's logged calls, its native in-process code included.
- [ ] The real-API matrix with its build check, and the remote-program contract suite: every kind of program the builder produces runs against the real UI Automation core and real providers, checked against the same reads by ordinary calls; a kind with no case fails the build. The suite runs on the ARM64 runner too, which settles the architecture's risk R3 (remote operations on ARM64).
- [ ] Every scenario moved into the one-file format is checked for timing races, each fixed by waiting for evidence, never by a longer bound.
- [ ] Every scenario runs live on every push, recordings and scenarios kept short enough to afford it.
- [ ] One startup and exit scenario asserting startup speech, the only place it is asserted.
- [ ] The end-to-end harness opens folder windows without minimizing a window left behind, so File Explorer's list keeps its focus.
- [ ] The agent's bring-forward takes its fast path, or the reason it cannot is named.
- [ ] A Verbatim in another machine is driven through the agent's network address.
- [ ] A new application's window failing to appear within the harness's wait is diagnosed from the run's `wait-chains.txt` before any rerun.
- [ ] A fresh GitHub runner's first start speaking the Start button rather than the desktop list: the trigger found or a warm-up start chosen.
- [ ] The agent gains a mouse request, so a double-click inside a word has a scenario.
- [ ] `cargo xtask trace scenario` and `cargo xtask measure` honour `CARGO_TARGET_DIR`.
- [ ] The trace tool's symbol lookup for ARM64X images, testable on the ARM64 runner; the ARM64 failure of `the_codeview_record_read_is_the_one_dbghelp_reports` (`verbatim-trace-waits`) root-caused from GitHub's logs.

### Porting tooling

- [ ] The port list generated mechanically from NVDA's source as a superset (every script, event handler, app module, overlay class, gesture binding and setting), each item ported, placed in an extension or ruled out with a reason, regenerated when the NVDA pin moves.
- [ ] Parity per phase as one number, computed from the phase files' checklists.
- [ ] `TODO(port)` and `PERF(port)` markers counted in CI.
- [ ] The measure of a change: outside touches and spread against the files NVDA touches for the same behaviour.

### The prototype

- [ ] The checks and empty roots, with the spike; the `compile_fail` doctests fail as they must.
- [ ] The model's messages and their parse, with fixtures.
- [ ] Core's driver, queue, `Out` records and held views against scripted fake peers.
- [ ] The simulator over Core with fake peers.
- [ ] The world server and `Platform`, the listener's and outpost's roots and executors under the simulator, on the Explorer world.
- [ ] Headless NVDA on the same world, compared step by step.
- [ ] World capture of mockapp's UI Automation dialog and the Explorer steps, checked against live NVDA captures.
- [ ] Fault profiles and the world-change mode over the slice's sequences: a focus change, an outpost generation ending, an application exiting.
- [ ] The real shells: Windows `Platform`, pipes and the supervisor; the slice's scenarios live; calls, wakes and latency per focus measured against `pre-rewrite`.
- [ ] The two worked examples built and their lines and outside touches measured against the 2-times target.
- [ ] The measurement on sealed historical bugs: its catch rate decides how far the verification is trusted and grown, and stops nothing.
- [ ] The first built-in extensions on the slice: Report title, then File Explorer's tab switch.

### Replaced and removed

Each tool, crate, command or harness the rewrite replaces, with its replacement and when it goes (Claude, 2026-12-03, from design.md and the scope).

- [ ] `crates/verbatim-core` (today's Core, its event queue and its flight recorder): replaced by Core's `machinery/` and `features/<area>/`, the flight recorder by the trace; deleted from main when the rewrite starts.
- [ ] `crates/verbatim-replay` and `cargo xtask replay` (a Core-only flight dump through the reducer): replaced by a trace dump replayed across every process in the simulator; deleted with Core.
- [ ] `crates/verbatim-outpost` and `crates/verbatim-outpost-logic`: replaced by the outpost's root, workers and executor generic over `Platform`; deleted when the rewrite starts.
- [ ] `crates/verbatim-listener` and `crates/verbatim-listener-logic`: replaced by the listener's root and executor; deleted when the rewrite starts.
- [ ] `crates/verbatim-supervisor`: replaced by the supervisor's pure root; deleted when the rewrite starts.
- [ ] `crates/verbatim-app`'s idle query (`crates/verbatim-app/src/idle.rs`), flight dump (`crates/verbatim-app/src/flight_dump.rs`) and the decisions in `main.rs`: replaced by the `Barrier` step, the trace's dump and the shells over the new roots; rewritten with the shells.
- [ ] `crates/verbatim-event-record`: its hooks and writer move into the readers' one recorder, and its command line becomes the recorder's; deleted once world capture records the prototype's worlds.
- [ ] The flight recorder (`crates/verbatim-core/src/flight_recorder.rs`): replaced by the trace; deleted with Core.
- [ ] `cargo xtask nvda compare`: superseded by recording each scenario with live NVDA; deleted once the scenario format records NVDA.
- [ ] The central scenario registry (`crates/verbatim-e2e/src/registry.rs`): replaced by scenarios found by walking feature folders; deleted when the runner walks them, with `crates/verbatim-e2e`'s scenarios rewritten into the one-file format area by area.
- [ ] The compare tool's allowlist of differences (`crates/verbatim-e2e/src/compare.rs`): replaced by the snapshot beside NVDA's speech, each difference citing its parity entry; deleted with compare mode.
- [ ] The startup assertion in every scenario: replaced by the one startup and exit scenario; removed as each scenario moves to the new format.
- [ ] mockapp's tests that drive Core: removed area by area once that area's recordings pass and the matrix covers its calls; mockapp itself stays as a scripted provider for live API tests and recordings.
- [ ] UI Automation read shapes (`crates/verbatim-uia/src/shape/`) and the `xtask` shapes check (`xtask/src/shapes.rs`): replaced by per-read types generated from the property table; deleted when the readers' reads are table-driven.
- [ ] `verbatim-model`'s request list (`Op` in `crates/verbatim-model/src/batch.rs`): split into the shared step list with typed answers; rewritten in the model crate at the prototype's start.
- [ ] Hand-maintained message ids and `.ftl` strings in `crates/verbatim-i18n`: replaced by `msg!` phrases with a generated English file; converted feature by feature.
- [ ] Terminal reading in `crates/verbatim-text`: moves into Core's `features/terminal/` in the product phase; segmentation stays in `verbatim-text`.
- [ ] `crates/verbatim-speech`'s priority lanes and shared locks: replaced by the speech process's one root in the product phase.
- [ ] `crates/verbatim-reader-rules` (NVDA's class verdict and thread limit, shared by both readers): rewritten into the readers' logic; deleted when the readers' roots carry its rules (Claude, 2026-12-03).
- [ ] `crates/verbatim-term-sim` and the terminal conformance commands (`cargo xtask regenerate-terminal-conformance-expectations`, `conformance-player`, `record-terminal-streams`): kept until terminal recordings cover their cases, then deleted (Claude, 2026-12-03).
- [ ] The ownership check's pure-owner rule (`xtask/src/ownership.rs`): its scanner is dropped in favour of the determinism `clippy.toml` on the logic crates and the tier rules; the hook and audio thread rules stay (Claude, 2026-12-03).
- [ ] `cargo xtask nvda capture` and the NVDA transcript add-on: replaced by recording each scenario with live NVDA; deleted once the scenario format records NVDA (Claude, 2026-12-03).
- [ ] `crates/verbatim-ext` and `crates/verbatim-ext-api`: replaced whole by the rewrite's extensions design in the extensions phase (Claude, 2026-12-03).

### Kept after a check

The crates the rewrite keeps (Dickson, 2026-12-03). Each is checked before the rewrite builds on it: no state that must not occur can be written, no value stands for a miss, no concurrency is written by hand, and the code meets CLAUDE.md's coding standards. A crate is checked off once its findings are fixed.

- [ ] `crates/verbatim-uia`, but its read shapes, which are replaced above.
- [ ] `crates/verbatim-uia-rops`: its null string read as an empty one fixed (`crates/verbatim-uia-rops/src/operation.rs`, line 559).
- [ ] `crates/verbatim-ia2`: its empty list standing for a relation it does not support fixed (`crates/verbatim-ia2/src/batch.rs`, line 433).
- [ ] `crates/verbatim-win32`.
- [ ] `crates/verbatim-input-windows`.
- [ ] `crates/verbatim-audio-wasapi`.
- [ ] `crates/verbatim-audio`.
- [ ] `crates/verbatim-synth-espeak` and `crates/verbatim-synth-onecore`, which move into synthesizer extensions passing one contract suite in the extensions phase.
- [ ] `crates/verbatim-i18n`, its messages converted as given above.
- [ ] `crates/verbatim-config`, whose settings format is a public contract.
- [ ] `crates/verbatim-control`, a public contract.
- [ ] `crates/verbatim-process`.
- [ ] `crates/verbatim-agent`.
- [ ] `crates/verbatim-term-sim`, until terminal recordings cover its cases.
- [ ] `crates/verbatim-test-console`.
- [ ] `crates/verbatim-faults`.
- [ ] `crates/mockapp`, without its tests that drive Core.

Also kept, with the same check: `verbatim-trace-waits`, `verbatim-input`, `verbatim-gui`, `verbatim-inspect`, `verbatim-synth-host`, `verbatim-synth-hosted`, `verbatim-synth-capture`, `workspace-hack`; and `cargo xtask` `ci`, `docs`, `e2e`, `e2e-plan`, `e2e-group`, `e2e-durations`, `coverage`, `park`, `trace`, `measure`, `demo`, `windows-terminal`, `warm-speech` and `ownership`'s ledger and ratchet.

### NVDA items in the prototype slice

Generated from the port list; each is built in the slice and its NVDA recording kept until its area is complete.

#### Event intake

- [ ] Event `gainFocus` from WinEvents: EVENT_SYSTEM_FOREGROUND raises `event_gainFocus`; EVENT_OBJECT_FOCUS raises `event_gainFocus`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:36`, `nvda/source/IAccessibleHandler/internalWinEventHandler.py:45`. Core: prototype slice: focus. Verbatim has it: test-coverage "Focus announcement".

#### Focus and announcements

- [ ] `NVDAObject.event_gainFocus`: speaks the newly focused object. `nvda/source/NVDAObjects/__init__.py:1365`. Core: prototype slice: focus. Verbatim has it: test-coverage "Focus announcement".
- [ ] `NVDAObject.event_caret`: speaks the caret's movement. `nvda/source/NVDAObjects/__init__.py:1424`. Core: prototype slice: a caret key. Verbatim has it: test-coverage "Caret keys".

#### MSAA objects

- [ ] `IAccessible.event_caret`: speaks the caret's movement. `nvda/source/NVDAObjects/IAccessible/__init__.py:2068`. Core: prototype slice: a caret key. Verbatim has it: test-coverage "Caret keys".

#### UI Automation objects

- [ ] `UIA.event_gainFocus`: speaks the newly focused object. `nvda/source/NVDAObjects/UIA/__init__.py:1623`. Core: prototype slice: focus. Verbatim has it: test-coverage "Focus announcement".

#### Text and editing

- [ ] `EditableText.caret_moveByLine`: Up, Down, Page Up, Page Down, Control+Home and Control+End: moves the caret and speaks the line. Keys: `kb:upArrow`, `kb:downArrow`, `kb:pageUp`, `kb:pageDown`, `kb:control+home`, `kb:control+end`. `nvda/source/editableText.py:267`. Core: prototype slice: a caret key. Verbatim has it: test-coverage "Caret keys".

#### Terminals

- [ ] `LiveText.event_textChange`: reads and speaks new text. `nvda/source/NVDAObjects/behaviors.py:420`. Core: prototype slice: terminal output. Verbatim has it: test-coverage "Terminals: New output and floods".
- [ ] `Terminal.event_textChange`: reads and speaks new text. `nvda/source/NVDAObjects/behaviors.py:532`. Core: prototype slice: terminal output. Verbatim has it: test-coverage "Terminals: New output and floods".

#### Review and navigation (Core, decided later)

- [ ] `review_currentLine`: Reports the line of the current navigator object where the review cursor is situated. If this key is pressed twice, the current line will be spelled. Pressing three times will spell the line using character descriptions. Keys: `kb:numpad8`, `kb(laptop):NVDA+shift+.`. `nvda/source/globalCommands.py:1975`. Core: prototype slice: a review key. Verbatim has it: test-coverage "Current line".
- [ ] `sayAll`: Reads from the system caret up to the end of the text, moving the caret as it goes. Keys: `kb(desktop):NVDA+downArrow`, `kb(laptop):NVDA+a`. `nvda/source/globalCommands.py:2661`. Core: prototype slice: say-all. Verbatim has it: test-coverage "Say all from caret".

## Verification

- Scenarios: the slice's three sequences live (a focus change, an outpost generation ending, an application exiting), three runs each; the startup and exit scenario; a caret key, a review key, say-all and terminal output in Notepad and a console, each recorded with NVDA and with Verbatim.
- Recordings: mockapp's UI Automation dialog and File Explorer's steps, checked against live NVDA captures.
- Matrix cells: the focus slice's steps (focus read, ancestors, the foreground, follow) for UI Automation plain and remote and MSAA, and every remote-program kind in the contract suite.
- Live applications: File Explorer, Notepad and the console host.

## Exit

- Every item above is checked or ruled, and every crate in "Kept after a check" has passed its check.
- The slice's scenarios pass live on every push, and calls, wakes and latency per focus are within today's budgets.
- The prototype's NVDA recordings stay until their areas are complete in the product phase.

## Progress

Parity: 0 of 10 NVDA items in scope.

Out of scope: 0 rows of this phase fall under the rulings of 2026-12-03 (discontinued applications' modules, the add-on store, usage statistics).
