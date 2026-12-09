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

- [x] First, before any other work: `cargo xtask ci` passing on the pinned Rust toolchain, 1.100.1 (`rust-toolchain.toml`; Dickson, 2026-12-04).

### Shells first

The shells come before the rest of the skeleton's work, which builds on a live focus (Dickson, 2026-12-06). The order is (Dickson, 2026-12-08): the compile-time hardening ("Lints and unsafe", below); the protocol changes live focus needs; the keyboard hook and speech wired in, with live focus in Notepad; logging and latency; and the control plane's requests.

Of the protocol's unbuilt changes, live focus needs change 9 alone, since the live focus item below runs the slice's scenarios live and its outpost-ending scenario reads the outposts' status and waits on `OutpostEnded` (`crates/verbatim-e2e/src/scenarios/crash_recovery.rs`), which change 9 reads from Core's records ([the protocol's design](../design/protocol.md), section 2's sixth missing item and change 9). The rest wait (Claude, 2026-12-08): change 11, since the interim shells speak through today's `verbatim-speech` (the item below), and change 18, which acts only at a dead Core's exit, each until Dickson's walkthrough of the speech messages and the guardian (Dickson, 2026-12-08); change 14, the rule for the product phase's GUI rewiring; change 16's rest, under which what is spoken does not change; and change 20, built with logging and latency.

- [x] Transport: first in, first out pipes with no merge, priority or drop; the listener's coalescing under Core's filters and a window over the held view's `handled`, moved by every message Core sends and by a bare `Ack`, every message obeying the window (Claude, 2026-12-04); liveness judged by any message from the peer, a silent peer probed by a `Ping` with a due (Dickson, 2026-12-04); a peer's end at its pipe's end of file, after every message before it (Claude, 2026-12-04).
- [x] The Windows `Platform` over the new `Segment`, its text adapter modelled on the outpost's `crates/verbatim-outpost/src/text/fused.rs`, which turns a run of text steps into one remote program.
- [x] Reader reducers and workers: threads hold no state, a worker's arena holds its COM objects, a completion carries its worker generation; executors generic over `Platform` so scenario replay runs them.
- [x] The listener walks a kept element's ancestors by plain calls, never by a remote program.
- [ ] Event acceptance as NVDA: which events Core drops before acting on them, NVDA's `shouldAcceptEvent` (`nvda/source/eventHandler.py` 481 to 599), in place of the port marker in `crates/verbatim-core-rewrite/src/machinery/focus.rs`, with the facts it judges held as types that name a missing window or class rather than 0 or an empty string (Dickson, 2026-12-07).
- [x] A followed element's events judged by the window NVDA uses: the focus object's own stored window, and the nearest window found again for every other sender, read off the event callback (Dickson, 2026-12-07; `docs/parity/backends.md`, "The window a followed element's events are judged by").
- [ ] The protocol between Core and its children as [the protocol's design](../design/protocol.md) designs it: Core's shell launching, holding and ending them, their launches and exits inputs to Core's reducer; the outpost's states as types; one message set per pair and state; the listener always listening and watching the programs Core names; exit codes as the one end report; step requests narrowed; one watcher of programs and windows; speech in Core's process; thread-pool waits; the guardian ending a dead Core's generation; every program named by its run; and each answer carrying its reader's time (Dickson, 2026-12-07). It keeps the processes the end-to-end harness names to ignore, and nothing is read from them (Dickson, 2026-12-07). Readiness is Core's decision, announced once its keyboard hook is installed, the listener's first `SetFilters` is answered, its first focus commits, and Verbatim's own outpost and two unassigned outposts are up (Claude, 2026-12-07; the protocol's design, change 2).
  - [x] Built: every program named by its run (change 19); exit codes as the one end report (change 6); no step request invalid from the request alone (change 7); deadlines (change 12); the names (change 13); no route subject (change 15); waits on Windows' thread pool (change 17); and part of parsing at the boundary (change 16): a reader's chunks never empty, a walk's tree and a window's thread parsed, a worker's id minted only by the reader's crew, and a tell whose found window names thread 0 refused; and the reducer's half of change 1: Core's children opened, launched, held and ended by effects for its shell, which nothing executes yet, each end in two halves, at the pipe's end and at the exit, and a detached focus attached again at its program's new outpost; and change 1's shell half, Core's shell (`verbatim-core-shell`, building `verbatim-core-rewrite.exe`): Core's thread stepping the reducer and applying its effects, a launch thread per launch, the resource table, the shell I/O thread, `Open`, `ClosePipe`, `EndChild` and the hang refusal, with the readers' new launch lines. Its Core page stamp and the generation job are the guardian's, and each child's trace ring section the trace's. And the outpost's states as types, with readiness (change 2); one message set per pair and state, with `Ping`, `Barrier` and `Follow` asks of their own and each child's frames decoded once, as its pair's, where Core's shell I/O thread reads them (change 3); and the listener always listening, its filters sent as `SetFilters` and the runs it watches as `Watch` (change 4). The registering worker removed, each root asking the process's registration thread by effects with one answer per registration (change 10); one watcher of programs and windows, the outpost with no hook (change 8); the ignored processes and the integrity level read by Core's shell (change 5, but for the hook view's integrity part, since the rewrite's Core has no hook view yet); plan handles that name no step answered `NoPlace` (change 16); and the control plane's outpost status read from Core's records, with an outpost's end told at its exit (change 9), which Core's shell logs until the control plane is wired into it.
  - [ ] The rest of change 16, by the design's names: Cached, which needs a parse of a tell's cached values with its own defect path, and a way for the parsed property-change payload to say its one value was left out; ListenerTell; and SpeechMark.
  - [ ] Change 5's hook view integrity part, once the rewrite's Core has a hook view and a foreground record: the hook view's integrity, `InFront::App` without `integrity`, and applying a foreground asking for its owner's outpost; changes 11, 14, 18 and 20.
- [x] The keyboard hook and today's `verbatim-speech` wired into the shells: the interim shells run today's `verbatim-speech` until the speech reducer replaces it in the product phase (Dickson, 2026-12-06). With them, the outpost's window-reading rules and the key tests that the deleted recordings of NVDA covered are restored as unit tests (Dickson, 2026-12-09).
- [ ] The start and exit sounds played by the new shell, as the old app plays them; the guardian's restart relies on the start sound ([the guardian](../design/guardian.md)) (Dickson, 2026-12-08).
- [x] The tests' rework, before live focus builds on them (Dickson, 2026-12-09): the reader rules' decisions made pure functions the executor calls on its worker thread (which API reads a window, the walk's next step, the list redirect), tested by feeding facts and asserting the decision, with a few tests of the executor's calls; the outpost's and listener's reducers tested by their messages; `readers.jsonl` and every world written by hand deleted, with no typed world builder (Dickson, 2026-12-09); Core's rig failing a test on any effect, decision, outpost end or expected defect it did not check, and the readers' harnesses on any read the world could not answer; the rig's repeated setup, the read and walk-answer builders, the inexact assertions, and tests for the replay runner, moved to the recording build (Dickson, 2026-12-09), and Core's speech bridge (test audit of 2026-12-09). From the kept crates' audit, the parts on live focus's path: the new-format end-to-end runner asserting the opening speech whole against the snapshot, with `Live::hear` unit-tested; `verbatim-uia`'s value parsing (`Variant::of`, the `variant_*` readers, `element_is_gone`, `timed_out`, `checks::answer`) and `verbatim-reader-windows`' program logic (`fusable`, `same`, `movement`) unit-tested; `subscribe.rs`' copied `plan()` replaced by one pure function that `move_to` and its tests call; and the reader shell test's frame order settled.
  - [x] Built: the reader rules' decisions made pure functions tested by feeding facts, with tests of the executor's calls over a scripted platform; the outpost's and listener's reducers tested by their messages; `readers.jsonl` and every world written by hand deleted; Core's rig failing a test on any effect, decision, outpost end or expected defect it did not check, and the readers' rigs on any effect never taken; the rig's repeated setup, the read and walk-answer builders, the inexact assertions, and tests for Core's speech bridge; and every part from the kept crates' audit.
- [ ] Verbatim's recording of its own runs built before live focus, after the control plane, so that live focus's first end-to-end runs are recorded; the replay over those recordings built after them (Dickson, 2026-12-09). The design is [the recording's](../design/recording.md). It removes the harness's `focus.txt`, which the recording replaces; the control plane's `DumpFocus` stays, for reading Core's focus in a running Verbatim (Dickson, 2026-12-09).
  - [x] Built: the format, the stamps, the recorder neutral code appends through, the loader with its rule for a torn line, finalizing, and sealing a finalized folder into its `recording.jsonl` (`verbatim-recording`). `cargo xtask recording seal` is removed, since the recording process's finalizing seals (Claude, 2026-12-09).
  - [ ] The writers' build, after the guardian and before live focus (Dickson, 2026-12-09): the recording process and the guardian's start of it, the memory-mapped segments, the writers in each process with the line kinds they bring (`key`; `speech`, `synth`, `device` and `pass`; `guest`, `import`, `limit` and `guest_end`), and the runner's markers merged in sealing ([the crate's guide](../../books/dev/src/reference/crates/verbatim-recording.md), "What the writers' build adds").
- [ ] Live focus spoken: the real shells with pipes, Core's shell launching the listener and the outposts, and the slice's scenarios live. The interface language, the `locale` setting, is read at start and its strings loaded from the `locale` folder beside the executable, as the old app reads it (Dickson, 2026-12-07).
- [ ] The hook swallows only the gestures the new Core has a command for: its table is built from Core's commands (`features::COMMANDS`) rather than today's `verbatim_input::Tables`, so a key Core cannot run passes to the application. Core owns the bindings and builds a new table whenever they change, a gesture remapped or an extension enabled, installed, disabled or uninstalled, and publishes it whole to the hook, which reads the current table at each key without waiting (Dickson, 2026-12-09).
- [ ] The tests' rework's second part, after live focus (Dickson, 2026-12-09): `xtask`'s checks run against a tree broken on purpose and the inline copy in `waits.rs` removed; capture's fakes failing on any read they do not model; the end-to-end end-of-run check failing on a read error; the theme panel's recorded calls and the terminal memory's results asserted whole; `verbatim-ia2`'s marker tests on its own feature and mockapp's provider code given tests through the API matrix, before the old crates that run them are deleted; the inexact assertions made exact; the swallowed cleanup errors, the agent's polled start and the elapsed-time bound replaced; the shared helpers (kept crates' test audit of 2026-12-09); and the outpost made two types, unassigned and assigned, `assign` consuming the first and returning the second, so that only an assigned outpost has the entry that takes an `Ask` (Dickson, 2026-12-09).
- [x] The control plane's requests into the new Core: `AwaitIdle` with the agent's numbered key, `SendKeys` and `Quit`, carried by Core's inputs and its key record from the hook's report of the number, built with the hook's wiring (Dickson, 2026-12-07). The protocol's version 6 changes are approved: `AwaitIdle` with one answer path and a typed report of what is outstanding, `Quit` answered by the connection's end, outpost status and end typed by state, tree dumps without reader ids, `DumpRecorder` answering an error until the trace is built, and `InputHandled` removed; `OpenMenu` moves to the tray icon's item, and the plane runs on a thread of its own (Dickson, 2026-12-09). The new shell's control server, which receives them and answers `Status` from Core's records (change 9), is built with them, before live focus, whose scenarios talk to Verbatim through it (Dickson, 2026-12-09).
  - [x] Built: the control plane on its own thread (`verbatim-control`'s `plane`), protocol version 6, the reducer's idle rounds, quit and focus report, and Core's shell serving them, with `DumpFocus` in D5's shape and the old app answering it in version 5's. Run against the rewrite's binary by live focus's build.
- [x] `DumpTree` served by the new Core, in control protocol version 5's form, so that `verbatim-inspect dump-tree` runs against the rewrite (Dickson, 2026-12-08).
  - [x] Built: the reducer asks the focus's program's outpost for its top-level window's tree, in order behind its other requests, owned by the control plane's answer (`Owner::Control`). Run against the rewrite's binary by live focus's build.
- [ ] The test harness's environment variables in the new shells: `VERBATIM_READY_EVENT`, `VERBATIM_TEST_AUDIO` and `VERBATIM_RECORD_AUDIO`, the ready event's setter decided with the guardian's build (Dickson, 2026-12-07).
- [ ] Who writes `settings.toml` in the rewrite, a short ownership design before its build, saving every change as the guardian design relies on (Dickson, 2026-12-07).
- [ ] The old app's thread priorities matched in the rewrite (Dickson, 2026-12-07): `Highest` for Core's thread (Dickson, 2026-11-14), the keyboard hook's thread, the threads that move messages between processes (Core's shell I/O and each reader's pipe I/O) and the IAccessible2 event thread, and MMCSS "Pro Audio" for the audio render thread, each set through `verbatim_process::scheduling::prioritize_role` as the readers' reducer already is. Built for Core's thread and Core's shell I/O thread (`verbatim-core-shell`), the keyboard hook's thread, run by Core's shell, and the audio render thread; the readers' pipe I/O threads and the IAccessible2 event thread are open.
- [ ] The tray icon and its menu kept when the rewrite's shell takes over `verbatim-gui`, named here so the GUI's rewiring does not drop it (Dickson, 2026-12-07). The control plane's `OpenMenu` request is built with it (Dickson, 2026-12-09).

### Placement and machinery

- [x] Today's product moved to a `legacy` branch with a `pre-rewrite` tag.
- [ ] The regression cases in today's Core and mockapp tests carried into scenarios or record tests before the tests that hold them are deleted: each test listed mechanically with what it asserts, and each re-expressed or ruled obsolete with a reason, in whichever phase deletes it (Claude, 2026-12-03). The list is [the regression cases to carry](../porting/regressions/readme.md).
- [ ] The ten fixes with no row in the regression list made tests before the code they fixed is deleted: in speech de8f50cb5, ed6a539a3 and 3ebb7be05; in the app c60ae1e35 and 6869fcf28; in the listener 5b4d1ad83 and b842c487b; in the outpost f2ff96d86, b85340dfb and 08252555d (Dickson, 2026-12-06).
- [ ] Today's Core and reader crates deleted from main in the deletion's order (design.md, "Placement"): the new Core and readers built beside them, mockapp, `xtask/src/conformance.rs`, `verbatim-e2e` and `verbatim-app` each moved onto the new ones, and today's deleted in the commit where the last one moves; leaf crates kept only after a check against the design.
- [x] The model's messages: the three message kinds, held views, positions, the five outcomes, parsing at the boundary with typed answers per step kind from one shared crate (design.md, "The protocol").
- [x] Core's queue and async reducer: jobs run one at a time, waits only through `cx.ask` and the approved waits ("run what's pending", which runs the entries waiting then, and nothing that arrives later, inside the wait and resumes the paused job before anything else, as NVDA's pump nests, and a wait for blocking work on Core's side); the step-runner one small module; dumps naming the line each job waits at.
- [ ] Records as [the state plan](../porting/state.md) shapes them: each owner's lifecycle outermost, each variant holding the fields valid in it; queue first, only the running job writing Core's records and the reducer only its own out of turn (Dickson, 2026-12-04); a request's or due's ticket in the variant that awaits it, whose drop cancels it, its job in the line included (Claude, 2026-12-05); the terminal monitor, owner of every terminal's model, the one monitor this phase builds; one map and one removal per owner; each focus-line entry's behaviours and their facts, chosen at its commit; sleep mode a field of the application's record.
- [ ] Out-of-turn input as NVDA: a key's speech cut a queued job, say-all stopping inside it, and a modifier's cut of another kind than `Command`, so that Control after Down Arrow does not end its caret watch; a desktop switch a queued focus that ends a caret watch and no other wait. Shift alone pauses speech as NVDA's does, which the replay of `mockapp_dialog` stops at today (Dickson, 2026-12-07).
- [x] Tickets, kinds of job and the front view: every request has exactly one answer path, Core's one request mechanism; dropping the owner's ticket cancels the request; a half-second check gives up what the user has left.
- [x] Release by held views computed from Core's references.
- [ ] `features.rs`, the one central list declaring the enums features extend; `machinery/` and `features/<area>/` folders; built-in extensions under `extensions/builtin/<module>/` with their own `locale/` folders.
- [x] Per-read types generated from the property table, so a property not asked for does not compile.
- [ ] Phrases defined where spoken with `msg!`, the English file generated and other languages checked against its keys.

### The slice's foundation

What the slice's focus and caret key build on, in the Core lane's row from 2026-12-14 unless an item says otherwise ([the roadmap](../roadmap.md), "Plan").

- [ ] The foreground record, `Foreground` as [the state plan](../porting/state.md) shapes it, with the slice's intake: a foreground event on a window with no focus pending inside it taken as a focus on the window's object (`nvda/source/IAccessibleHandler/__init__.py:816` to 860); the focus commit's foreground steps when the difference level is at most 1, `objectInForeground`, `setForegroundObject` and `event_foreground` (`nvda/source/eventHandler.py:402` to 413), so the focus inside a window brought to the front meets the window in its line and enters only what lies below it; and dropping stale speech keeping the foreground object's speech (`isForegroundObject`). Reading the foreground needs no new batch step: `WindowOf::Foreground` exists (`crates/verbatim-model/src/batch.rs`).
- [ ] The last queued focus, `LastQueuedFocus` as the state plan shapes it, the reducer's arrival bookkeeping written as each focus tell arrives, as NVDA writes `lastQueuedFocusObject` at queueing (`nvda/source/IAccessibleHandler/__init__.py:773`, 843 and 1025; `nvda/source/UIAHandler/__init__.py:902` and 1499): the repeat test, the foreground drop and the event limiter's exemption judge it, apart from the committed focus.
- [ ] Focus speech itself, NVDA's `getPropertiesSpeech` (`nvda/source/speech/speech.py:2013`), with the properties each reason allows (`_objectSpeech_calculateAllowedProps`, 937 to 1022), so that the announcement speaks what it now only remembers.
- [ ] Classic edit text through window messages, NVDA's `EditTextInfo` (`nvda/source/NVDAObjects/window/edit.py:166`), for the caret, the selection and the line (`EM_GETSEL`, `EM_LINEFROMCHAR` and the calls beside them), ahead of the rest of text, in the Core lane's rows from 2026-12-14 and 2026-12-16 (Dickson, 2026-12-06): the switching-windows recording presses a caret key in Notepad's classic text box, and review in a text box reads it. Formatting and RichEdit stay in the product phase.

### Checks from the first commit

- [x] No state ledger in ci: review judges each piece of state through a design's facts table and `REVIEW.md`'s state tables (Dickson, 2026-12-08).
- [ ] The shared-state ratchet (`xtask/src/shared_state.rs`) at zero for the logic crates and Core.
- [x] Sealing: private fields, data-carrying enums private to their module, one fixture per record module, no struct literal of a sealed record outside its module.
- [x] The `!Send` rule for Core's fact types, with a `compile_fail` doctest holding a fact across a wait.
- [x] `#[derive(NamesIds)]` on messages, and references made only by readers.
- [ ] Tiers: the model crate and the world server platform-neutral, Core and the reader logic crates GPL logic with no Windows crate, the NVDA harness test tooling.
- [x] The existing checks kept: no sleeps in tests (`xtask/src/waits.rs`), the documentation check, Clippy pedantic, and the determinism `clippy.toml` extended to the logic crates.

### Containment, the guardian, lints and unsafe

- [ ] Containment ([design](../design/containment.md)) on the new reducers: every thread and callback edge contained, a panic in a child ending only what it must, a native-exception handler in every child ending it with the exception's code, with no dump, its trace window written by a short-lived `MayBlock` thread of Core's shell, and Windows Error Reporting never run (L5; Dickson, 2026-12-08), a GUI that cannot start never stopping Verbatim's start, the GUI thread's rules, UI Automation callbacks given a cache-only platform (`CacheReads`) so they cannot call into an application, the stall report removed from the `Ping` answer (`Vitals.stalled`, `Reader::stalled`, `Input::Stalled`), a panicked worker retired by the crew's one transition with abandonment, uncounted, the containment scan in `cargo xtask ci` (Dickson, 2026-12-08).
- [ ] One limit on Core's step, 1 second, judged from the busy stamp by the hook's bypass and the guardian alike, the guardian alone deciding a restart (containment, section 3; guardian, section 6); a legitimate step measured over it reported as a budget overrun (Dickson, 2026-12-04); the readers' shutdown limit and the terminated bound shared by Core and the guardian from `verbatim_model::peer` (Dickson, 2026-12-08).
- [ ] Measure the hook's removal in real use: the hook's calls counted against the key transitions raw input reports, a lead past the margin logged ([containment](../design/containment.md), section 4); a watcher is built only if a removal is shown (Dickson, 2026-12-08).
- [ ] Measure audio-driver stalls on the speech reducer's audio thread, the one that calls the driver: each call into the audio client and each wait for the device's buffer event timed, a long one logged ([the guardian](../design/guardian.md), section 6); a watch on that thread is designed only if stalls are shown (Dickson, 2026-12-08).
- [x] The guardian refuses a non-interactive session before replacing a running instance, as the old startup does (Dickson, 2026-12-07).
- [ ] The build's commit recorded in every trace dump, set in the dump format before it exists (Dickson, 2026-12-07).
- [ ] The end-to-end harness collects Core's dumps from where the guardian writes them and each crashed child's trace window from where Core's shell writes it, since Verbatim stops using Windows Error Reporting's folder (Dickson, 2026-12-07 and 2026-12-08).
- [ ] The guardian ([design](../design/guardian.md)): `verbatim.exe` starts and restarts Core; Core's one panic path releasing held keys in order; the single instance and replacement through a private namespace (C6, C2's startup names); the launch rules; the end of the session; hang detection of Core's thread from its stamp, read once a second while the judgement is on (`Judging`); a dead Core's generation ended and waited out before the next Core starts; the restart breaker with its last restart without extensions, then shutdown; dumps of Core written from outside; Windows Error Reporting's dialog suppressed for a fast-fail; a memory cap on Core (A2); the 1-second silence budget; MSAA calls cancelled through COM; the `WM_QUIT` filter removed (C6).
  - [x] Built (`crates/verbatim-guardian`, `verbatim-guardian.exe` beside the old app's `verbatim.exe`): the guardian starting and restarting Core; Core's one panic path, which releases no keys yet since the hook holds none; the single instance and replacement through the instance pipe; the launch rules; the end of the session; hang detection from the stamp under `--judge-steps`, and the startup and exiting limits; a dead Core's generation ended and waited out; the breaker with its last restart without extensions; dumps of Core written from outside; Windows Error Reporting kept away by the inherited error mode.
- [ ] Containment's and the guardian's tests: a unit test panics or throws at each kind of edge and asserts its stated outcome; registering raw input changes nothing in the Alt menu scenario; a forced native crash in an outpost, the listener and the synthesizer host each leaves its trace window, read as `ChildEnd::Crashed`, and no Windows Error Reporting entry; injected faults for a panic on Core's thread, a panic in Core's shell I/O, another Core thread's panic, a Core crash and a Core hang each speak the focus again, with the time to speech recorded; the breaker shuts Verbatim down on the third crash within 120 seconds; a Low-integrity process cannot stop or replace Verbatim; wake-ups and processor time measured before and after.
- [ ] After a Core restart the new Core starts only once the guardian has ended the old generation and waited out its processes, and a first focus read waiting for its outpost then ends with its stated outcome rather than silently.
- Lints and unsafe ([design](../design/lints-and-unsafe.md)):
  - [x] The panic-free lints workspace-wide in `[workspace.lints.clippy]`, every kept crate's violations fixed, and `unsafe_code` denied outside the wrapper crates (Dickson, 2026-12-07, done at once).
  - [ ] The compile-time hardening, first in the order above (Dickson, 2026-12-08): bug-only paths, ordering rules and thread confinement made to fail to compile, without awkward types: no generic associated types, no emulated higher-kinded types and no hard-to-read type machinery. Run-time checks stay only for values from another process, the system or a file.
    - [x] Per-reader result types: each reader its own job, outcome and asks, and each reader's own part typed by a plain `Role`.
    - [x] `UnopenedElement`, opened only with its thread's `MayBlock`, which `Contained::kill` requires too.
    - [x] The `Kept` token: keeping an element gives a token that only sending its message ends.
    - [x] Core's and the shell's typestates: Core's asks, launches and jobs typed so their misuse does not compile; a pipe writer not `Send`, its slot given only to the states that write.
    - [x] The simulator retired, its checks moved into Core's rig and scenario replay.
    - [x] The handle wrappers holding their handles as `OwnedHandle`.
    - [x] An overlapped operation in flight its own type, `InFlight`.
    - [x] A debug build aborting at a COM release on a thread with no COM, a reader's main or hook thread.
    - [x] Checked locks, `CheckedLock`, counted as shared state.
    - [x] The hook's concrete callback type, the audio device made on its thread, the launch token dropped, and two small thread markers.
    - [ ] Every existing bug-only path removed, the `proven` module of `verbatim-text` and the audio mixer's fallbacks among them.
    - [x] Clippy's `wildcard_enum_match_arm` denied.
    - [x] The self-check prompting on a new defect log, a silent early return, a hand-written `unsafe impl Send` or `Sync`, and an allowed panic lint.
    - [x] Every crate's public fields audited, and each real issue they allowed fixed, in place of a sealing check over every rewrite crate (Dickson, 2026-12-08).
    - [x] Core's rig written in domain terms, with an address type of its own for an outpost with a program, so that a follow sent anywhere else does not compile.
    - [x] The renames: `Driver` to `Reducer`, `Effect::Cull` to `DropStaleSpeech`, `Effect::Cut` to `StopAllSpeech`, and a `Say`'s fence to `latest_key` (Dickson, 2026-12-08).
  - [ ] The shared safe wrappers, which take the Windows calls `verbatim-app`, `verbatim-gui`, `verbatim-capture`, `verbatim-synth-host` and `verbatim-inspect` still make under a crate-level allow, and the safety held by convention made a type or an `unsafe fn` (design, section 5).
  - [ ] Bounds on walks, lists and strings applications control (U2 to U4). Test: the hostile mockapp mode passes within its stated bounds.
  - [ ] Terminal alignment in less than quadratic time. Test: the wide-row terminal test passes within its stated bounds.
  - [ ] Generated tests and fuzzing at the parsers (X12): each parser has its generated tests and a fuzz target in CI.

### Recorder, trace and whole-run checks

- [ ] Logging and latency, designed before the protocol build so its messages carry what they need (Dickson, 2026-12-07): one logging setup for every process, with its files, levels and the defect channel that fails an end-to-end run, and Core's shell writing the reducer's decisions; each announcement carrying its cause's time and one trace id from the key's hook or the event's report through Core and the outpost's reads (with their calls and time) to speech queued and the first audio frame, as the old app's latency ledger does, so that `cargo xtask measure` and `verbatim-inspect latency` run against the rewrite and compare builds stage by stage; each fact recorded once between the logs, the latency record and the trace.
- [ ] One recorder in Verbatim's readers, one format, two levels: the trace always on in every process's reducer, run recording when wanted (design.md, "Run recording", "The trace").
- [ ] The trace's ring bounded at 64 MiB with no bound on the number of inputs (Dickson, 2026-11-19); a dump never blocks a reducer.
- [ ] A dump replays across all processes in scenario replay, and becomes a permanent replay test at once.
- [ ] Run recording, Verbatim's recording of its own live runs ([the design](../design/recording.md); [ADR 0008](../../books/dev/src/reference/adr/0008-verification-without-recordings-of-nvda.md)): JSON Lines with a versioned header, raw calls and raw variants written with the parse applied only at replay. It covers as much as possible, up to and including the Windows API calls Verbatim makes and their answers where feasible, so that a bug such as a COM threading bug can be debugged from the replay without making it happen again; whether the `verbatim-capture` crate is deleted or reused is decided when this recording is built (Dickson, 2026-12-09).
- [x] The test corpus kept current by a one-way converter per format change and a CI load check; ad-hoc dumps carry no compatibility.
- [ ] The cost of run recording per event at the worst case (a terminal flood, a busy web page), measured before it stays on in live runs.
- [x] The world server, written once in Rust with a C interface, with its conformance test.

### Verification tooling

- [ ] The scenario file: one file drives NVDA's live run for the reference speech, then Verbatim's live run with video, in which Verbatim records its own world, then Verbatim's replay of that recording against the reference (Dickson, 2026-12-09; [ADR 0008](../../books/dev/src/reference/adr/0008-verification-without-recordings-of-nvda.md)); the recording is the whole run with setup; speech compared from the body's first step; each step's end, judged as [scenarios.md](../design/rewrite/scenarios.md) says ("How a step ends"), saved as a marker; common setups as named fixtures.
- [ ] A scenario expecting silence after a key waits for evidence that the key's effects have all been raised.
- [ ] Each scenario stores Verbatim's snapshot beside live NVDA's speech; CI checks Verbatim against its snapshot exactly; every difference from NVDA's speech cites a parity ledger entry; a script regenerates the known-differences list.
- [ ] NVDA's reference runs made in a batch's serial NVDA runs with Verbatim not running, while work that needs no desktop runs concurrently; recorded facts nobody used are reported.
- [ ] Failures grouped by where speech first differs.
- [ ] The real-API matrix with its build check, and the remote-program contract suite: every kind of program the builder produces runs against the real UI Automation core and real providers, checked against the same reads by ordinary calls; a kind with no case fails the build. The suite runs on the ARM64 runner too, which settles the architecture's risk R3 (remote operations on ARM64).
- [ ] Every scenario moved into the one-file format is checked for timing races, each fixed by waiting for evidence, never by a longer bound.
- [ ] Every scenario runs live on every push, recordings and scenarios kept short enough to afford it.
- [ ] CI's jobs changed for the rewrite (Claude, 2026-12-03): a Linux job that replays the corpus; the real-API matrix's job on Windows runners with a desktop; the `e2e` job kept green through the deletion's order and moved onto the new shells; `e2e-plan` sizing its groups from scenarios found by walking feature folders.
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

- [x] The port list generated mechanically from NVDA's source as a superset (every script, event handler, app module, overlay class, gesture binding, setting, dialog and menu item; Dickson, 2026-12-04, for the last two), each item ported, placed in an extension or ruled out with a reason, regenerated when the NVDA pin moves.
- [x] Parity per phase as one number, computed from the phase files' checklists: `cargo xtask parity`, which writes each phase file's parity line, checked by `cargo xtask docs`.
- [x] `TODO(port)` and `PERF(port)` markers counted in CI, per crate, a malformed one failing it.
- [ ] The measure of a change: outside touches and spread against the files NVDA touches for the same behaviour.
- [x] A fast local check, `cargo xtask check`: the changed files' crates and every crate that depends on them, found from cargo's dependency graph, get Clippy, nextest filtered with `rdeps()` and their doctests, with `--workspace` kept so nothing rebuilds; a change to `Cargo.toml`, the lock file, `.cargo/`, `.config/` or xtask runs everything. `cargo xtask ci` stays the full run GitHub makes. The same build runs xtask's repository checks in parallel and stops the source-commit stamp rerunning on git's index (Dickson, 2026-12-07). Only a change to packages' Rust sources is narrowed: a change to any manifest, or to any other file (a document, a scenario, a world, `build-support`), runs the whole of `ci`; a package that starts another package's program declares it in `[package.metadata.verbatim] runs`, so that a change to the program reaches it; the tests are narrowed by nextest's `package()` filter over the set so found, and rustfmt and the doctests run as `ci` runs them (Claude, 2026-12-07).
- [x] The builder's self-check, `cargo xtask selfcheck`: the patterns the rules name that no Clippy lint catches (a default standing for a missing value from another process, a catch-all error arm, expected speech found in no NVDA capture, a backticked path or symbol in a changed comment or document that does not exist, a figure in no test or `experiments/` file, a citation of a crate to be deleted, dated amendment notes, arrow chains, and merge-conflict markers left in any file, which `cargo xtask docs` passed when a rebase pushed them to main on 2026-12-07), run over a builder's diff before it hands back; each hit is fixed or answered in the report, and each pattern is shown failing on a case broken on purpose (Dickson, 2026-12-07). It reads the added lines of `cargo xtask check`'s change, and merge-conflict markers in every tracked file; the markers, catch-all error arms, missing paths, dated notes and arrows are exact and fail it, and the rest are printed as prompts to answer; the crates to be deleted are read from the list below (Claude, 2026-12-07).

### The prototype

The prototype is the model's real test. A third change to the design of the queue or the protocol while building it stops the build, and the model is reconsidered with Dickson before anything is built on it; a contradiction of the model found in review or while building stops it the same way (Dickson, 2026-12-04).

- [ ] The checks and empty roots; the `compile_fail` doctests fail as they must.
- [x] The model's messages and their parse, with fixtures.
- [x] Core's reducer, queue, `Out` records and held views against scripted fake peers.
- [ ] Core's whole-run checks, which replaced the simulator over Core with fake peers: the rig's scripted peers, built, and scenario replay's leak and run-twice checks, restored over Verbatim's recordings in the item below.
- [ ] The world server and `Platform`, and the listener's and outpost's reducers and executors, under scenario replay over Verbatim's run recording of `switching_windows`, `notepad_caret`, `explorer_focus` and mockapp's UI Automation dialog, against live NVDA's reference speech for each; until run recording records them, the Explorer world recorded by `verbatim-event-record` stands in, and that tool is kept. Their replay checks speech, the replay's own mechanics (held keys, a release never passed, cutting speech, caret watches) and the leak and run-twice checks, each shown failing on a broken recording; replay tests check speech and whole features, and logic is tested by unit tests (Dickson, 2026-12-09).
- [ ] With run recording: the tooling still shaped for NVDA's recordings changed (`cargo xtask scenario nvda` with `verbatim-recorder`, the `world-1` and `world-2` names in `verbatim-scenario`, the replay's speech timing from NVDA's lines, `verbatim-world`'s C interface), and the world marked as written by hand (`crates/verbatim-world/tests/worlds/notepad.jsonl`) checked against the rule against hand-written recordings (Dickson, 2026-12-09). The tests deleted with NVDA's recordings return over Verbatim's: `verbatim-capture`'s check of its element-valued properties (`ELEMENT_VALUED`) against recorded data, the replay's speech length test from a real recording, and scenario replay's test that, with no scenario named, every scenario with a recording is replayed. Tests for the replay runner, moved from the tests' rework to the recording build (Dickson, 2026-12-09). `WorldPlatform` and `Bench::result`'s check that a request is answered once have had no test since the tests' rework deleted the hand-written worlds, and the readers' harnesses do not fail on a read the world could not answer (scenario replay reports those misses itself): the recording build, which replaces the world server and the replay runner, tests or removes them.
- [ ] The two worked examples built and their lines and outside touches measured against the 2-times target.

### Replaced and removed

Each tool, crate, command or harness the rewrite replaces, with its replacement and when it goes (Claude, 2026-12-03, from design.md).

- [ ] `crates/verbatim-core` (today's Core, its event queue and its flight recorder): replaced by Core's `machinery/` and `features/<area>/`, the flight recorder by the trace; deleted in the deletion's order, after its tests' regression cases are carried.
- [ ] `crates/verbatim-replay` and `cargo xtask replay` (a Core-only flight dump through the reducer): replaced by a trace dump replayed across every process in scenario replay; deleted with Core.
- [ ] `crates/verbatim-outpost` and `crates/verbatim-outpost-logic`: replaced by the outpost's reducer, workers and executor generic over `Platform`; deleted in the deletion's order.
- [ ] `crates/verbatim-listener` and `crates/verbatim-listener-logic`: replaced by the listener's reducer and executor; deleted in the deletion's order.
- [ ] `crates/verbatim-supervisor`: replaced by Core's shell launching, holding and ending its children; deleted in the deletion's order.
- [ ] `crates/verbatim-app`'s idle query (`crates/verbatim-app/src/idle.rs`), flight dump (`crates/verbatim-app/src/flight_dump.rs`) and the decisions in `main.rs`: replaced by the `Barrier` step, the trace's dump and the shells over the new reducers; rewritten with the shells.
- [ ] `crates/verbatim-event-record`: kept as a standalone tool that records what applications send with no screen reader running, a reference independent of Verbatim's own hooks (Dickson, 2026-12-09); `verbatim-capture`'s hook code it uses moves into it when that crate is deleted.
- [ ] The flight recorder (`crates/verbatim-core/src/flight_recorder.rs`): replaced by the trace; deleted with Core.
- [ ] `cargo xtask nvda compare`: superseded by each scenario's live NVDA run; deleted once the scenario format runs NVDA for its reference.
- [ ] No end-to-end scenario, local-only or not, is deleted as scenarios move to the new format without Dickson's explicit approval, each proposed deletion naming what still covers it, and never the only end-to-end test of a feature or a protected scenario (the quit scenarios, `controlled_list_selections`) (Dickson, 2026-11-21).
- [ ] The central scenario registry (`crates/verbatim-e2e/src/registry.rs`): replaced by scenarios found by walking feature folders; deleted when the runner walks them, with `crates/verbatim-e2e`'s scenarios rewritten into the one-file format area by area.
- [ ] The compare tool's allowlist of differences (`crates/verbatim-e2e/src/compare.rs`): replaced by the snapshot beside NVDA's speech, each difference citing its parity entry; deleted with compare mode.
- [ ] The startup assertion in every scenario: replaced by the one startup and exit scenario; removed as each scenario moves to the new format.
- [ ] mockapp's tests that drive Core: removed area by area once that area's recordings pass, the matrix covers its calls and their regression cases are carried; mockapp itself stays as a scripted provider for live API tests and recordings.
- [ ] UI Automation read shapes (`crates/verbatim-uia/src/shape/`) and the `xtask` shapes check (`xtask/src/shapes.rs`): replaced by per-read types generated from the property table; deleted when the readers' reads are table-driven.
- [ ] `verbatim-model`'s request list (`Op` in `crates/verbatim-model/src/batch.rs`): split into the shared step list with typed answers; rewritten in the model crate at the prototype's start.
- [ ] The old step executors, `crates/verbatim-uia-rops/src/batch/` and `crates/verbatim-ia2/src/batch.rs` with its text steps, which run the old `Op`: deleted with the old outpost, never wrapped under `Platform`, so that one step list remains (Dickson, 2026-12-06).
- [ ] `verbatim_model::protocol::Responder`, which `verbatim-gui` and `verbatim-speech` use: moved before the old `protocol/` module is deleted (Dickson, 2026-12-06).
- [ ] Hand-maintained message ids and `.ftl` strings in `crates/verbatim-i18n`: replaced by `msg!` phrases with a generated English file; converted feature by feature.
- [ ] Terminal reading in `crates/verbatim-text`: moves into Core's `features/terminal/` in the product phase; segmentation stays in `verbatim-text`.
- [ ] `crates/verbatim-speech`'s priority lanes and shared locks: replaced by the speech reducer in the product phase.
- [ ] `crates/verbatim-reader-rules` (NVDA's class verdict and thread limit, shared by both readers): rewritten into the readers' logic; deleted when the readers' reducers carry its rules (Claude, 2026-12-03).
- [ ] `crates/verbatim-term-sim` and the terminal conformance commands (`cargo xtask regenerate-terminal-conformance-expectations`, `conformance-player`, `record-terminal-streams`): kept until terminal recordings cover their cases, then deleted (Claude, 2026-12-03).
- [ ] The ownership check's pure-owner rule (`xtask/src/ownership.rs`): its scanner is dropped in favour of the determinism `clippy.toml` on the logic crates and the tier rules; the hook and audio thread rules stay (Claude, 2026-12-03).
- [ ] `cargo xtask nvda capture` and the NVDA transcript add-on: replaced by each scenario's live NVDA run; deleted once the scenario format runs NVDA for its reference (Claude, 2026-12-03).
- [ ] `crates/verbatim-ext` and `crates/verbatim-ext-api`: replaced whole by the rewrite's extensions design in the extensions phase (Claude, 2026-12-03).
- [ ] Once today's crates are deleted, a new worktree's first build made faster, by removing the tree's own path from the crates that remain, so that worktrees can reuse their builds too (Dickson, 2026-12-04).

The documents that describe today's code, each deleted or rewritten when the code it describes goes, in whichever phase that is (Claude, 2026-12-03):

- [ ] `books/dev/src/reference/crates/verbatim-core.md`: deleted with `crates/verbatim-core`; Core's new guide describes `machinery/` and the features.
- [ ] `books/dev/src/reference/crates/verbatim-replay.md`: deleted with `crates/verbatim-replay`.
- [ ] `books/dev/src/reference/crates/verbatim-outpost.md` and `verbatim-outpost-logic.md`: deleted with their crates; the outpost's new reducer gets its own guide.
- [ ] `books/dev/src/reference/crates/verbatim-listener.md` and `verbatim-listener-logic.md`: deleted with their crates; the listener's new reducer gets its own guide.
- [ ] `books/dev/src/reference/crates/verbatim-supervisor.md`: deleted with `crates/verbatim-supervisor`.
- [ ] `books/dev/src/reference/crates/verbatim-reader-rules.md`: deleted with `crates/verbatim-reader-rules`.
- [ ] `books/dev/src/reference/crates/verbatim-app.md`: rewritten with the shells over the new reducers.
- [ ] `books/dev/src/reference/crates/verbatim-model.md`: rewritten with the shared step list and its typed answers.
- [ ] `books/dev/src/reference/crates/verbatim-speech.md`: rewritten when the speech reducer replaces the priority lanes and shared locks.
- [ ] `books/dev/src/reference/crates/verbatim-text.md`: its terminal reading moves to Core's terminal feature with the code.
- [ ] `books/dev/src/reference/crates/verbatim-uia.md`: its read shapes removed with `crates/verbatim-uia/src/shape/`.
- [ ] `books/dev/src/reference/crates/verbatim-i18n.md`: rewritten when `msg!` phrases replace the hand-maintained message ids.
- [ ] `books/dev/src/reference/crates/verbatim-e2e.md`: rewritten as scenarios move into the one-file format, the registry and compare mode going.
- [ ] `books/dev/src/reference/crates/mockapp.md`: its tests that drive Core removed area by area with the tests.
- [ ] `books/dev/src/reference/crates/verbatim-term-sim.md`: deleted with `crates/verbatim-term-sim`.
- [ ] `books/dev/src/reference/crates/verbatim-synth-espeak.md` and `verbatim-synth-onecore.md`: rewritten as the synthesizer extensions in the extensions phase.
- [ ] `books/dev/src/reference/crates/readme.md`: each removed crate's entry removed with it.
- [ ] `books/dev/src/explanation/architecture.md`: each section rewritten as the skeleton and product phases replace the mechanism it describes; its decisions of record stand until a decision record replaces them.
- [ ] `books/dev/src/explanation/design/focus.md` and `focus-validity.md`: rewritten when the product phase ports focus and announcements onto the committed focus.
- [ ] `books/dev/src/explanation/design/key-holding.md`: rewritten over the key line as the reducer's record and the caret key's two requests when the product phase ports the keys; its mechanism, one sender of every key with the 150 ms release, stays (Dickson, 2026-12-04).
- [ ] `books/dev/src/explanation/design/listener-without-connections.md`: rewritten over the listener's new reducer.
- [ ] `books/dev/src/explanation/design/ownership.md`: rewritten over the new reducers and their records.
- [ ] `books/dev/src/explanation/design/terminal-model.md`: rewritten when terminal reading moves into Core's terminal feature.
- [ ] `books/dev/src/explanation/design/uia-shapes.md`: deleted with the read shapes.
- [ ] `books/dev/src/explanation/design/wake-ups.md`: rewritten over the skeleton's shells and transport.
- [ ] `books/dev/src/reference/glossary.md`: each term of deleted code removed with it.
- [ ] `books/dev/src/reference/performance.md`: each entry measured again or removed as the code it measures is replaced.
- [ ] `books/dev/src/reference/test-coverage.md`: each row rewritten as its tests move into feature folders and recordings.
- [ ] `books/dev/src/how-to/nvda.md`: rewritten when each scenario's live NVDA run replaces `cargo xtask nvda capture` and `cargo xtask nvda compare`.
- [ ] `books/dev/src/how-to/e2e.md`: rewritten with the one-file scenario format and the runner that walks feature folders.
- [ ] `books/dev/src/how-to/mockapp.md`: its tests that drive Core removed with them.
- [ ] `books/extensions/src/` (every page) and `books/user/src/reference/extension-install-dialog.md`: rewritten from the rewrite's extensions design when the extensions phase replaces `crates/verbatim-ext`.
- [ ] `docs/parity/` (every area file): each difference's account of Verbatim checked when its area is ported, and removed once Verbatim matches NVDA.
- [ ] `docs/flaky-tests.md`: each entry deleted when its scenario is rewritten or removed.

### Kept after a check

The crates the rewrite keeps (Dickson, 2026-12-03). Each is checked before the rewrite builds on it: no state that must not occur can be written, no value stands for a miss, no concurrency is written by hand, and the code meets CLAUDE.md's coding standards. A crate is checked off once its findings are fixed.

- [x] `crates/verbatim-uia`, but its read shapes, which are replaced above: `UIA_READY` and `MTA_USAGE` made one lifecycle value, and the registry's reverse map folded into its elements' record (the pattern audit of 2026-11-28, like the findings below).
- [x] `crates/verbatim-uia-rops`: `ProgramCache` made a root; its null string read as an empty one fixed (`crates/verbatim-uia-rops/src/operation.rs`, line 559); the builder methods no program emits yet stay, since browser and Word support will need them (Dickson, 2026-11-20).
- [x] `crates/verbatim-ia2`: its empty list standing for a relation it does not support (`crates/verbatim-ia2/src/batch.rs`, line 433) stays in the old code, which is deleted with the old outpost, and the rewrite's planned `Related::NotSupported` ([asking the readers](../porting/readers.md)) replaces it (Claude, 2026-12-06); `DESKTOP_NAME_HOOK` and `ThreadTimer.id` using 0 as a sentinel, and `MARKER_CALLBACK` copying `HookSet`.
- [x] `crates/verbatim-win32`: its functions that answer 0 or an empty string for no window, `window::parent`, `top_level_of`, `root_owner_of`, `window_thread`, `foreground_window_handle`, `active_window` and `window_class_name`, `provider::parent_window`, `outermost_nearest_window` and `plain_windows_start`, and `window_facts`' `WindowReads` and `Owner`: converted at the Windows `Platform`'s boundary, and each function itself when its callers move (Claude, 2026-12-06).
- [x] `crates/verbatim-input-windows`: `HookState.desktop_switches` copying `ForegroundView` folded into the decision machine's own count, the hook procedure's virtual-key code no longer defaulted to 0, and the typed text's layout no longer read for thread 0.
- [x] `crates/verbatim-audio-wasapi`: the stand-in signal and its refusal flag removed, the device's event made or the mixer not built, the clock frequency no longer defaulted to 1, and a failed wait an error that stops its waiter, logged as a defect, rather than a wake.
- [ ] `crates/verbatim-audio`: `AudioLoop.format` and `underruns` mirrored into atomics, and its running and ran-dry flags. The audio thread publishes each format whole, with its generation, once per change through `arc-swap`, read as one snapshot and absent before the device opens; the packed word, its 16-bit generation and its defaults of 0 go, and the underrun count stays one counter (Dickson, 2026-12-09). Its `signal` and `source` now fail rather than stand another kind of signal in.
- [ ] `crates/verbatim-synth-espeak` and `crates/verbatim-synth-onecore`, which move into synthesizer extensions passing one contract suite in the extensions phase.
- [ ] `crates/verbatim-i18n`, its messages converted as given above.
- [ ] `crates/verbatim-config`, whose settings format is a public contract.
- [ ] `crates/verbatim-control`, a public contract: `Registry` beside `Connections` made one record per connection, and `SpeechHistory`'s `None` standing for two states.
- [x] `crates/verbatim-process`.
- [ ] The Windows shims in `crates/verbatim-app` (`clipboard.rs`, `datetime.rs`, `strokes.rs`, `session_lock.rs`, `screen_reader_flag.rs`, `error_sound.rs`), kept as each gets a new sink for its posts in the new shells (Dickson, 2026-12-06).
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
- [ ] `NVDAObject.event_caret`: speaks the caret's movement. `nvda/source/NVDAObjects/__init__.py:1424`. Core: prototype slice: a caret key. Verbatim has it: test-coverage "Caret keys".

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
