# Skeleton

The rewrite's foundation: the processes and their transport, Core's queue and records, logging, the run recording and its replay, the scenario format, the real-API matrix, containment, the guardian, the lints and the porting tooling. It is proved on the prototype slice: a focus and a caret key. Every later phase builds on it.

## Rules that apply

- [The porting guide](../porting/readme.md) and [the state plan](../porting/state.md), before porting or shaping a record.
- [The rewrite's design](../../books/dev/src/reference/adr/0007-the-rewrite.md) and [ADR 0007](../../books/dev/src/reference/adr/0007-the-rewrite.md).
- [ADR 0002](../../books/dev/src/reference/adr/0002-no-screen-reader-per-outpost.md), [ADR 0003](../../books/dev/src/reference/adr/0003-readers-tell-core-asks.md) and [ADR 0006](../../books/dev/src/reference/adr/0006-one-owner-per-fact.md), as ADR 0007 amends them.
- [The testing standard](../../books/dev/src/reference/testing.md), for every test.

## Designs

All written: [the text interface](../design/rewrite/text-interface.md), the code forms in [ADR 0007](../../books/dev/src/reference/adr/0007-the-rewrite.md), [the scenario format and the real-API matrix](../../books/dev/src/explanation/design/e2e.md), [the protocol](../../books/dev/src/reference/adr/0003-readers-tell-core-asks.md), [the typed protocol](../design/typed-protocol.md), [logging and latency](../../books/dev/src/reference/adr/0011-logging-and-latency.md), [the recording](../../books/dev/src/explanation/design/recording.md), [the settings owner](../design/settings-owner.md), [containment](../design/containment.md), [the crash trace](../design/trace.md), [the guardian](../../books/dev/src/reference/adr/0010-the-guardian.md) and [lints and unsafe](../design/lints-and-unsafe.md).

Waiting for Dickson:

- Every new batch step (books/dev/src/reference/adr/0007-the-rewrite.md, "How Core asks the readers").
- The outcome-rule form where NVDA's outcomes depend on thread order, revisited with worked examples.

## Order of the remaining work

Recording and replay are complete. The phase goes on at step 9, the [speech reducer](speech-reducer.md)'s first part being built. Its open items for `verbatim-audio`, `verbatim-synth-host` and the audio mixer's fallbacks are checked against the reducer's code first, or ticked by the reducer where it replaces what they name.

Each step comes before what is built on it, and everything that changes what a recording holds comes before the scenarios are recorded, so that each is recorded once.

1. Core's four folders, the 1,000-line limit with its check, retiering, and `cargo xtask map`. A file a later step rewrites is an exception to the limit until that step splits it, and the UI Automation shapes, which are to be deleted, are not split. Done.
2. The types other work stands on: containment's `CallbackApis`, the calls a UI Automation callback may make (section 5.1), `Pid` and `WindowHandle` non-zero, and one call error type. Done.
3. The typed protocol: the focus ancestry as site 1. Done.
4. Tells and logging: `SpeechMark`, `Cached`, logging's spans and the one trace id. Done.
5. The control plane: the focus report's ancestors, then the control protocol's types with its serialized form pinned, then the event stream, whose frames carry the trace id, then part B of "Logging and latency": the fourteen latency stages in control protocol version 8 and `Latency`. Done.
6. The caret wait's measurements, then classic edit text, whose read per pass they decide. Done.
7. Input and containment: `verbatim-input`'s check, the hook's changes, then the rest of containment, with `InjectFault` before its tests; containment's two parts that wait for the crash trace's dumps are built with it in step 8. The hook's changes are done: Core's hook view, published after every step (7994c040f).
8. Recording and replay, in the order under that section's "Next action": the replay simplified; complete recordings; recording by copying the ring; the rest of the crash trace, with containment's two parts that wait for its dumps; the replay of held keys, cut speech and caret waits; then the scenarios recorded, and their replay in CI.
9. The settings owner's saver thread, and the rest in the sections' order.

## The work

- [x] `cargo xtask ci` passing on the pinned toolchain (`rust-toolchain.toml`). Built: bb2bfaa35.

### Shells and protocol

- [x] Transport: first-in, first-out pipes, the listener's coalescing, liveness by any message. Built: 13642c7f6.
- [x] The Windows `Platform` with its text adapter. Built: 13642c7f6.
- [x] Reader reducers and workers holding no state on threads, generic over `Platform`. Built: e3eb455fa.
- [x] The listener walks a kept element's ancestors by plain calls. Built: 13642c7f6.
- [x] A followed element's events judged by NVDA's window (`docs/parity/backends.md`). Built: 7564454eb.
- [ ] The protocol as [its design](../../books/dev/src/reference/adr/0003-readers-tell-core-asks.md) has it.
 - [x] Changes 1 to 4, 5 but its hook view part, 6 to 10, 12, 13, 15, 17 and 19. Built: listed in 4a33ceb56.
 - [x] Change 18, the guardian ending a dead Core's generation first. Built: 10a0a53b3.
 - [x] Change 20, `Worked`, `Spent` and each entry's `Cause`. Built: eb9aab1b7.
 - [x] Change 16's rest: `Cached`, so a tell's cached values are parsed once, and `SpeechMark` in `SpeechProgress`. Built (Claude, 2026-12-17).
 - [x] Change 5's hook view integrity, `InFront::App` without `integrity`, and a foreground asking for its owner's outpost. Built: 7994c040f.
- [x] The keyboard hook and `verbatim-speech` wired into the shells, with the window-reading rules and key tests as unit tests. Built: 74aeedce2.
- [x] The start and exit sounds from the new shell. Built with the shell.
- [x] The tests' rework: reader rules as pure functions, reducers tested by their messages, rigs failing on anything unchecked. Built: 414836f9d and d36d5c0a0.
- [x] The control plane in the new Core, protocol version 6, with `DumpTree` (`Owner::Control`). Built: 82b9b6464 and fd40307dd.
- [x] The walk kinds in place of `Related`, `Ancestors` and `Descendants`, built in [the typed protocol](../design/typed-protocol.md)'s three parts.
 - [x] Part 1, within the protocol split below.
 - [x] Part 2: typed references, subjects, read sets and tells; program exits watched by Core's shell; the old reader rules carried with tests.
 - [x] Part 3: the walk kinds' first build: paths, ancestors, subtrees and the elements a UI Automation element controls, a subtree resumable at its cap, with the dialog's text (site 4). The kinds and sites it leaves are built by the roadmap items the design names (section 6).
 - [x] The dialog text walk uncapped, ended at 100 levels, with rules U2 and U3 of the security model and the dialog's parity entry updated.
- [x] The protocol split into `verbatim-protocol` and typed protocol part 1. Built: dfaa6fc6a, 742e1b619, 52db4a15b, 12b92c828, 4d1d3ee48, d3fdbc2c8, a4ced3e25 and 6c52a5be4.
 - [x] The control protocol on the protocol crate's types, not its own `FocusEntry` and `ServedBy`, with its serialized form pinned by a test. Built (Claude, 2026-12-18).
 - [x] The focus report's ancestors without their values, read through `DumpTree` instead, and its `line` key renamed `ancestry`. Built (Claude, 2026-12-18).
 - [x] A reference only Core holds, parsed once from the wire's form ([`peer/reference.rs`](../../crates/verbatim-protocol/src/peer/reference.rs)). Built (Claude, 2026-12-16).
- [ ] The phase-end architecture review of what changed since the layout audit, which is held and decided ([architecture](../../books/dev/src/explanation/architecture.md)).
- [x] The layout's first moves: `verbatim-windows-calls`, Core's features as NVDA's objects, one tree-view rule, WinEvent table and `OBJID` module. Built (Claude, 2026-12-12).
- [x] The model reduced to names only, with `verbatim-window-classes`. Built: f96037bf6.
- [x] Core in four folders, `features/`, `machinery/`, `objects/` and `handlers/`, with `docs/porting/map.md` updated. Built (Claude, 2026-12-15).
- [x] Retiering: `verbatim-input` and `verbatim-speech` to the logic tier, and the model's theme types into `verbatim-config` (`crates/verbatim-config/src/theme.rs`). Built (Claude, 2026-12-16).
- [x] Each Rust file under `crates/` and `xtask/` at most 1,000 lines, tests included, checked in `cargo xtask ci` with listed exceptions.
- [x] The word "line" kept for text and for recording and log files, after that split: the key line renamed unsent keys (`UnsentKeys`), the focus line focus ancestry, and the job queue's `line()` `waiting()`, in code, documents and the glossary.
- [x] `cargo xtask map`: each module of the new crates with its line count and first doc line, printed on demand. Built (Claude, 2026-12-16).
- [x] The control plane's event stream with `Frame::Event` for queue entries, so measurement can return on the rewrite. Built (Claude, 2026-12-18).
- [x] The harness's environment variables parsed once in Core's shell (`crates/verbatim-core-shell/src/harness.rs`); the recording process records the audio. Built: 82b9b6464.
- [x] A failed call says why: `CallError::Failed` decoded once at the platform's boundary, and property reads as `Result<Option<T>, E>`. Built: 9bb8d1bbd.
- [ ] The hook swallows only gestures Core has a command for, its table built from `features::COMMANDS` and republished whole when bindings change.
- [ ] The settings owner's saver thread, Core saving the whole file at every change ([its design](../design/settings-owner.md)).
- [x] The old app's thread priorities matched, through `prioritize_role`. Built: 1066abc81, 6b53961bf, b37d6c7ae and e60ae4659.
- [x] The tray icon and Verbatim's menu with Exit, opened by Verbatim+V, with the control plane's `OpenMenu`. Built with the shell.
- [ ] The guardian's binary renamed `verbatim.exe`, now that no old app builds that name.
- [ ] The VM's crash-dump script (`vm/scripts/Enable-VerbatimCrashDumps.ps1`) rerun as administrator on the VM, now that it names the rewrite's processes.
- [ ] Prose that still names mockapp or the deleted crates outside backticks rewritten, `verbatim-model`'s guide among it, which still describes batches.
- [x] Decide whether the ownership check gets a pure-owner rule over the rewrite's reducers: dropped, since the determinism rule covers them.
- [ ] `verbatim-process` no longer depends on the reader rules, so a change to them no longer rebuilds and retests the 12 crates that reach them only through it. Its one use is the rule for whether a run has ended (`crates/verbatim-process/src/run.rs`), which moves whole, with `Exit`, `Opening` and `RunState`, to a crate both use. Nothing a user hears changes.

### Logging and latency

- [x] Logging and latency ([its design](../../books/dev/src/reference/adr/0011-logging-and-latency.md)), with the fourteen new latency stages in control protocol version 8 and `Latency` answered by the control connection's own thread. Built (Claude, 2026-12-18).
 - [x] Logging on `tracing-appender`, with one file for the guardian, Core and the recording process; a run whose logs lost lines or were not closed fails end to end (sections 3.3, 3.4 and 3.6). Built (Claude, 2026-12-17).
 - [x] The trace in spans (section 3.7). Built (Claude, 2026-12-17).
 - [x] One trace id from the input's first process: `Tell` carries the reader's trace and Core adopts it (section 3.7). Built (Claude, 2026-12-17).
- [ ] Why idle threads wake late. In two recordings Core's or speech's idle thread ran 25 to 111 ms after it was woken, so an Escape silenced speech 111 ms late; a busy queue, a late post and the recorder are ruled out, and the recording holds no scheduling data. One run is captured with a Windows scheduling trace to find the cause before any change.

### Recording and replay

Every item is built. A later change to what a recording holds records the scenarios again, once, after its last change; the next is the speech reducer's.

- [x] The recording's format, loader, finalizing and sealing into `recording.sqlite`. Built: c796cf73c.
- [x] The writers in each process and the recording process, `verbatim-recorder`, with the video level. Built: 3b9e3b437 through 8c2165f1b.
- [x] The readers' exit codes recorded at a quit. Built on the replay branch (Claude, 2026-12-11).
- [x] Raw calls recorded and replayed through the API traits; the capture and world server deleted. Built: f7fdb70ab, eab3bc553 and 1fadc01fb.
- [x] NVDA's tooling reshaped: NVDA runs twice alone for `nvda.txt`. Built on the replay branch (Claude, 2026-12-11).
- [x] The replay runner's tests, each check shown failing on a broken recording (`crates/verbatim-scenario-replay/tests/broken.rs`).
- [x] The replay simplified (Dickson, 2026-12-22): nothing the recording holds is worked out by the replay. Built: 6afffc42b, e1c704ff8, b037ff9af, 7b62f4df8, 38883f19b.
 - [x] Each process is judged by its own log. A receiver takes what its log says it took, in the replayed sender's version if there is one.
 - [x] A thread's replay stops at its last recorded line, with a note ([one route for every input](../design/replay-by-types.md), "Where a thread's log ends"). The cases still open are listed in that page, under "Where each thread's log ends, and every line used".
- [x] What a body shared by the live run and the replay takes and gives is recorded (4751d5328, 000c5e421, 741a24e53): it takes only a recorded or replayed API, Core's shell's neutral half is held to the determinism rule, and a child's launch, its end and the keyboard hook's view are held against their lines ([one route for every input](../design/replay-by-types.md), "Routes and delivery"). Left out: the lines after a failure, and which sound played.
- [x] Complete recordings ([its design](../design/complete-recordings.md)): whatever the replay needs and does not compute is read from one named line (Dickson, 2026-12-22). Each step lands alone, in this order:
 - [x] Core's exit and the callbacks' hand-offs, with no format change.
 - [x] The format, all its changes together (badfd7e9e, 90b38d0b6).
 - [x] The cursor, the only way from the replay's answers to a line.
 - [x] The removal test, which takes each line out of a real run.
- [x] Recording by copying the ring ([how it works](../../books/dev/src/explanation/design/copying-the-ring.md)): lines are written only to the ring, and a background thread copies it to files (Dickson, 2026-12-22). In this order:
 - [x] The copier, its file, the rest a parent saves, and the loader for both. Built: dc81beb85.
 - [x] The measurements of what the copier leaves uncopied, with that step's copier in a release build ([the figures](../../books/dev/src/explanation/design/copying-the-ring.md), "The copier").
 - [x] Every `--record` run uses it. Built: a8f6fb53e through 112527ce2.
 - [x] A recording that begins mid-run, on the spans of complete recordings: what a process copies, its loading and its replay. The request comes with Core's states.
 - [x] A recording that ends while its processes run on: how each log says that it ended there, the recording process's event for it, and its sealing.
 - [x] The guardian's pipe to Core and its states: a recording starts and stops as Core asks on the pipe.
 - [x] Core's states, the readers' two messages, and the control requests `StartRecording` and `StopRecording`.
 - [x] The speech of a recording's start, stop and early end.
   - Stopping is for Claude's own use, the end-to-end runner's among it (2026-12-21).
   - Verbatim speaks at every start and stop of a recording, by the control plane, the GUI or a command (2026-12-21).
   - It says "Recording stopped" where a recording ends early: its copier ended, its ring overran it, or a line was lost in Core.
   - The real-use loop: adopted as the trace's rulings already make it, the trace on by default, a recording started by Dickson when he chooses, and a dump or recording becoming a test only when committed with a fix; nothing more is built for it (2026-12-21).
 - [x] The sound tap turned on and off while the audio thread runs, and with it the video of a recording asked for while Verbatim runs.
- [x] The replay over Verbatim's recordings: `Platform` over `Replayed`, which answers each typed call from the recording (eab3bc553), and `cargo xtask ci` replays every committed recording on each host. Of the 20 scenarios that are to have one, 14 do (2026-12-23), and `crates/verbatim-scenario-replay/awaiting-recording.txt` lists the 6 that need a feature, with why each waits. `dump_in_notepad` is checked by its dump and has none.
 - [x] A crashed child's call stacks saved by Core, by the code the guardian saves Core's with ([its design](../design/crash-dumps.md); 2026-12-21), before any recording is made, its steps in this order:
  - [x] Why a child is ended: one Core has no use for leaves no dump.
  - [x] The crash record, link, filter and snapshot moved to `verbatim_process::crash`, for the guardian and Core alike.
  - [x] A recording's extra files (a crash's dump, the video) lie beside its `.sqlite`, listed in it with what each is, so that the folder can be shared whole; they do not count towards the 2 dumps kept (Dickson, 2026-12-21).
  - [x] One dump writer, one name and one count of 2 for every dump.
  - [x] The readers' crash link, and Core's snapshot of a crashed or hung one.
 - [x] A recording of a crash replays ([its design](../design/replay-by-types.md), "A recording of a crash"): one whose reader ended, and one whose Core restarted, which replays as a whole (Dickson, 2026-12-21).
 - [x] One scenario recorded at the `video` level, checked to hold audible speech and a working video, and committed in the `demos` folder under the videos folder for Dickson to watch and hear (2026-12-21): `videos/demos/switching-windows.mp4`, which `videos/readme.md` describes. It goes through Git LFS, as `.gitattributes` has it for `videos/**/*.mp4`.
 - [x] Held keys, cut speech and caret waits replayed. None needs a lifecycle of its own: holding a key lives in Core's reducer, which the replay runs, its limit is Core's timer, and a caret wait is reducer state, timers and reads, all recorded. Cut speech is replayed by [the speech reducer](speech-reducer.md) itself, which the replay runs. `crates/verbatim-scenario-replay/tests/broken.rs` alters a line of each, in `notepad_caret`'s recording (held keys and caret waits) and `dialog_in_notepad`'s (cut speech), and the replay notices each (2026-12-23).
 - [x] The leak check (`crates/verbatim-scenario-replay/src/leaks.rs`) and the check that a replay is repeatable (`crates/verbatim-scenario-replay/src/checks.rs`).
 - [x] The runner's markers written to their own file and merged in sealing ([the recording](../../books/dev/src/explanation/design/recording.md), "The runner's markers"): the runner marks each step in `markers.jsonl` in the recording's folder before the step's input is sent, with the raw performance counter, which is system-wide, and sealing puts it on Verbatim's clock by the header's offset and frequency, so no control request is added for markers. Built (2026-12-22).
 - [x] `Bench::result`'s answered-once check tested or removed: removed with the other helpers of the readers' bench that nothing called.
 - [x] A callback delivered inside the call that registers its handler is replayed inside that call. Built (Claude, 2026-12-20). UI Automation calls the listener's focus handler while `AddFocusChangedEventHandler` is still running on the registering thread (recording: the call's `typed` line, then the callback's `delivered` and its send, then the call's `returned`); the replay starts a turn at every `delivered` line (`begins_turn`, `crates/verbatim-scenario-replay/src/recording.rs`), cutting the registration's turn, so later registrations answer `Missed` and their handlers' callbacks never run. Seen in `text_box_caret`'s replay (2026-12-19), with every hand-off's trace id off by the skipped callbacks; it likely breaks every listener replay.
 - [x] A callback's trace number is written in its `delivered` line. Built (Claude, 2026-12-20): the live sink takes the number from its reader's one count as the platform enters it, before the line is written, and the replay gives each callback its line's number, so two callbacks entering together on two threads no longer replay with each other's numbers.
- [x] A recording never has a gap: no recording may have hidden gaps (Dickson, 2026-12-19). No writer waits for room: a ring full of lines not yet copied ends its process's log, which says why ([copying the ring to files](../../books/dev/src/explanation/design/copying-the-ring.md), "The copier"; Dickson, 2026-12-22). Large text answers and Core's start-up stores are copied with the ring by the one background thread. The SHA-256 of what is stored apart from the lines stays on the thread that stores it (Dickson, 2026-12-23): large text is in the lines, so only the few small files that Verbatim loads get one, and moving it would change the format.
 - [x] No loss is hidden: a record the keyboard hook's or the audio thread's ring drops, and any other loss, ends a recording's log at the `gap` that counts it, which is `cut` there, and the hook wakes Core when its records' ring is half full. Built (Claude, 2026-12-22).
- [x] The cost of recording per event at the worst case, measured on a flood of window titles and on a page of 300 changing controls ([the figures](../../books/dev/src/reference/performance/core.md), "A line of a process's log").
- [x] The crash trace ([its design](../design/trace.md)), its steps in this order:
 - [x] The ring: each process's trace ring, its panic slots and the dump loader over an unwrapped window ([the design](../design/trace.md), "1. Rings"). Built: a4ccde677 through f0bed969b.
 - [x] Every process traced: a section per Core and per reader, created by its parent ([the design](../design/trace.md), "1. Rings"). Built: 2b7b274b7 through 18c180406.
 - [x] Dumps: on `DumpRecorder`, at a reader's defect end or a hung one's, and beside the guardian's dump of Core ([the design](../design/trace.md), "4. Dumps"). Built: d9cd89867 through da8174cb7.
 - [x] A crashed reader's trace window, written by a short-lived thread of Core's shell at its exit parsed `ChildEnd::Crashed` ([containment](../design/containment.md), section 1.2); the native crash with no Windows Error Reporting entry is built, under "Containment, the guardian, lints and unsafe". Built: d9cd89867 through da8174cb7.
 - [x] The panicking input written beside the dump ([the design](../design/trace.md), "4. Dumps"). Built: d9cd89867 through da8174cb7.
 - [x] Core's state refactor: one root, ready to be saved ([the design](../design/trace.md), "2. Core's state: one root"). Built: 503b498b2 through 2f59a08c1.
 - [x] Core's records saved through the `saved` module ([the design](../design/trace.md), "2. Core's state: one root"). Built: 13f53d416 through 69160bcef.
 - [x] Core's checkpoints written ([the design](../design/trace.md), "3. Checkpoints"). Built: 57fd44ad4 and 4966bedb7.
 - [x] Core replayed from a checkpoint ([the design](../design/trace.md), "Start points and the one rule"). Built: d81a220fb through 9b3d44d33.
 - [x] The readers' checkpoints written ([the design](../design/trace.md), "3. Checkpoints"). Built: 403ee3c3c through e2a761de5.
   - [x] How often a reader checkpoints in `fast_keys_in_notepad`, measured in a desktop run: never, in its 6 seconds ([the design](../design/trace.md), "6. Cost").
 - [x] The readers replayed from a checkpoint ([the design](../design/trace.md), "Start points and the one rule"). Built: 423b9f3df through 51b664853.
 - [x] One route for every input, live and replayed ([its design](../design/replay-by-types.md); Dickson, 2026-12-21), its steps in this order:
  - [x] Lines name objects. Built: 82321596b through 43a379dda.
  - [x] Core's turn.
  - [x] The readers' roots on the turn.
  - [x] Core's items and effects, one body each.
  - [x] A worker's job and a registration item, one body each.
  - [x] Where each thread's log ends, and every line used. Built: its last part, the exact replay of a new recording, is the keep check of "Keeping a recording" (Claude, 2026-12-22).
  - [x] Routes and delivery.
 - [x] The end-to-end harness collecting the dumps, and a dump replayed end to end ([the design](../design/trace.md), "5. Load and replay"). Built: 3388763ab through 56deebe5e, `dump_in_notepad`'s `check dump`.
- [x] The test corpus kept current by a one-way converter per format change. Built: 179fbdf45.
- [x] The scenarios that use only what is built recorded in the current format, each kept only when its own build replayed it exactly ([the recording](../../books/dev/src/explanation/design/recording.md), "Keeping a recording for a scenario"), and replayed by `cargo xtask ci`: the skeleton's six (`dialog_in_notepad`, `explorer_focus`, `switching_windows`, `notepad_caret`, `verbatim_menu_exit` and `quit_with_the_verbatim_menu_open`), `text_box_caret`, `alt_menu_in_notepad` and the six fault scenarios (2026-12-23). The other six are recorded with the features they use: the review and say-all scenarios and `fast_keys_in_notepad` in [review](review.md), the terminal ones in [terminals](terminals.md).

### Core and the slice

- [x] The model's messages, parsed at the boundary with typed answers per step. Built: 3788318b6 and 8c14b1e2f.
- [x] Core's queue and async reducer, one job at a time. Built: 8c14b1e2f.
- [x] Records as the state plan shapes them, for the queue and tickets; the terminal monitor and sleep mode moved (below).
- [x] Tickets, kinds of job and the front view, one answer path per request. Built: ee0c6a403.
- [x] Release by held views computed from Core's references. Built: ee0c6a403.
- [x] `features.rs` with the `machinery/` and `features/<area>/` folders. Built: 8c14b1e2f.
- [x] Per-read types generated from the property table. Built: 8c14b1e2f.
- [x] `AsOf<Owner, T>` for a fact one record owns and other code keeps (`machinery/as_of.rs`). Built: 79e8b9c45.
- [x] Out-of-turn input as NVDA: a key's cut, say-all's stop, Shift's pause, a desktop switch ending a caret wait. Built: 5d5fee098, 4efc37a53 and 4aa7ddbb2.
- [x] Live focus spoken ([Focus in Core](../../books/dev/src/explanation/design/focus-in-core.md)). Built: kept facts, NVDA's pump, waits and startup, focus speech (79e8b9c45, e128177b7, 4efc37a53, 4aa7ddbb2, 3ae575e8e).
 - [x] The caret wait's measurements in Notepad, then in the text box once classic edit is built ([Core's pump, drain and waits](../../books/dev/src/explanation/design/pump.md), "The measurements"). Built: Notepad's, 2026-12-18; the text box's, 2026-12-19.
- [ ] Event acceptance as NVDA's `shouldAcceptEvent` (`nvda/source/eventHandler.py` 481 to 599). Built: `machinery/acceptance.rs`. Remaining: the windowless Chromium rule, which needs a design, and the Windows Forms combo box.
- [x] The foreground record, NVDA's foreground object (`nvda/source/eventHandler.py:402`). Built: `machinery/foreground.rs`, 3ae575e8e.
- [x] The last queued focus, NVDA's `lastQueuedFocusObject` (`nvda/source/eventHandler.py:173`). Built: `machinery/queue/last_focus.rs`, e128177b7.
- [x] Focus speech, NVDA's `getPropertiesSpeech` (`nvda/source/speech/speech.py:2013`). Built: 3ae575e8e, and the focus ancestry as site 1 of the typed protocol, climbing by container with NVDA's limit (Claude, 2026-12-16).
- [x] Classic edit text, NVDA's `EditTextInfo` (`nvda/source/NVDAObjects/window/edit.py:166`): caret, selection and line by window messages, in the harness's text box ([classic edit](../../books/dev/src/explanation/design/classic-edit.md)). With it, the text a focus says (`nvda/source/speech/speech.py:905`) for UI Automation text too, so Notepad's document is read on focus before `dialog_in_notepad` and `switching_windows` are recorded.
- [ ] Port NVDA's exact-output tests as tests of the existing ports: `nvda/tests/unit/test_speechShortcutKeys.py` (10) and the four of `nvda/tests/unit/test_controlTypes.py` in `TestProcessStates` and `TestStateOrder`.
- [ ] Core takes keys and events in the order they arrived. Today an event can be taken before the key that caused it, and its speech is then dropped as older than the key, so a focus is silent, though no recording shows it yet: a wake empties the whole inbox, events whose own wakes come after the key's among them, while keys wait in a ring of their own (`crates/verbatim-process/src/link/root_port.rs`, `crates/verbatim-core-shell/src/shell/waiting.rs`). Each wake carries its own item, as speech's `PortQueue` does, and keys are sent the same way, which removes the ring. Before the phases that add events.

### Checks from the first commit

- [x] No state ledger in ci; review judges state through `REVIEW.md`'s tables. Built: da02d35b8.
- [ ] The shared-state ratchet (`xtask/src/shared_state.rs`) at zero for Core and the logic crates.
- [x] Sealing of records. Built: 7e4f65079.
- [x] The `!Send` rule for Core's fact types. Built: 8c14b1e2f.
- [x] `#[derive(NamesIds)]`, and references made only by readers. Built: 3788318b6 and b2621d6d0.
- [x] Tiers checked in `cargo xtask ci` (`xtask/src/tiers.rs`). Built: fa1ce8e57.
- [x] The existing checks kept: no sleeps in tests, documents, Clippy pedantic, determinism. Built: 7e4f65079.

### Containment, the guardian, lints and unsafe

- [x] The guardian ([design](../../books/dev/src/reference/adr/0010-the-guardian.md)): start and restart, single instance, hang detection, the breaker, dumps from outside. Built: 6aa4a9085.
- [x] The guardian refuses a non-interactive session.
- [x] Containment ([design](../design/containment.md)): every edge contained, a native-exception handler in each child, `CallbackApis` for UI Automation callbacks, `Vitals.stalled` removed.
 - [x] Core's one panic path releasing the keys the hook holds: Core's end sends its unsent keys (`books/dev/src/reference/adr/0010-the-guardian.md`, "Decisions" item 1), and the hook thread's panic takes it after unhooking.
 - [x] The control plane's `InjectFault` for faults raised in a running Core, refused by a release build (approved 2026-12-15); faults armed at a process's start stay in `VERBATIM_TEST_FAULT`, read only in debug builds (2026-12-20). With it, the 1-second silence across a Core restart measured, a goal and not enforced ([the guardian](../../books/dev/src/reference/adr/0010-the-guardian.md)). Built: the guardian judges Core's turns in normal use, the harness's runs included (2026-12-20).
 - [x] The readers' 200 MiB memory cap removed, with `memory_cap` in `verbatim-process` and its guides, since no process is capped now.
 - [x] A native-exception handler in each reader: the listener and the outposts install Core's unhandled-exception filter at their start, so a native crash ends a reader with the exception's code, which Core reads as `ChildEnd::Crashed` and replaces it after, and Windows Error Reporting writes nothing (2026-12-20). The synthesizer host is left as it is (2026-12-15).
 - [x] MSAA calls stuck in an application cancelled through COM: at a worker's abandonment and every 50 ms after, and at a reader's clean end (2026-12-20).
 - [x] `MayBlock` passed through the blocking calls that need it: a UI Automation registration's waiting closes (2026-12-20).
 - [x] The hook thread's panic through the restart path.
- [ ] Containment's and the guardian's tests: a panic or throw at each kind of edge; a native crash in each child leaving no Windows Error Reporting entry, its trace window in "Recording and replay"; each injected Core fault speaking the focus again; the breaker on the third crash in 120 seconds; a Low-integrity process unable to stop Verbatim; wake-ups and processor time before and after. Built: five of the six injected Core faults speaking the focus again, in the fault scenarios of `crates/verbatim-core-rewrite/src/features/focus/scenarios` (2026-12-20); the fast fail has no scenario, only the guardian's `a_core_that_fails_fast_or_is_ended_from_outside_is_restarted` (Claude, 2026-12-20). A panic or throw at each place on the GUI thread, in `verbatim-gui`'s `faults::tests` (2026-12-20). A Low-integrity process unable to stop Verbatim: refused the instance and control pipes, and Verbatim's processes, which take a label with no read, write or execute up, in the guardian's `low` test (2026-12-20).
 - [x] A native crash in each reader with no Windows Error Reporting entry: the guardian's `readers` tests, each reader crashed at its first turn and read by Core as `Crashed(0xC0000005)`, with no Application Error entry since the test began; and a reader crashed while the run goes on, replaced, with the focus kept: the `readers_crash_in_notepad` scenario, which brings back the old product's `crash_recovery` for the listener and the outposts (2026-12-20).
- [x] One 1-second Core activity limit, judged from the busy stamp by the guardian, on in normal use, and by the hook's bypass; a legitimate overrun reported.
- [x] After a restart, the first focus read's stated outcome shown by a test; the wait for the old generation is built (10a0a53b3, a84ac587f). Built: the outcome stated in [the guardian](../../books/dev/src/reference/adr/0010-the-guardian.md), shown by Core's `a_first_focus_whose_outpost_ends_before_it_is_ready_is_attached_at_the_next` and `a_focus_committed_as_its_outpost_ends_is_attached_at_the_new_outpost` (2026-12-20).
- [x] The panic-free lints workspace-wide, `unsafe_code` denied outside the wrapper crates. Built: e5dd4b73e and 45efb00f7.
- [ ] The compile-time hardening ([lints and unsafe](../design/lints-and-unsafe.md), section 3).
 - [x] Per-reader result types. Built: 42d96e9ab.
 - [x] `UnopenedElement`, opened only with its thread's `MayBlock`. Built: 98a8ad4a9 and fdfaf1b56.
 - [x] The `Kept` token. Built: a0bf0103b.
 - [x] Typestates for asks, launches, jobs and pipe writers. Built: 55d537164 and ab46173b0.
 - [x] The simulator retired into Core's rig and scenario replay. Built: c538215ff.
 - [x] Handles held as `OwnedHandle`. Built: c6195c583.
 - [x] An overlapped operation in flight as `InFlight`. Built: a1a666722.
 - [x] A debug build aborting at a COM release on a thread with no COM. Built: b3ea9894f.
 - [x] `CheckedLock`, counted as shared state. Built: fd145c5ce.
 - [x] The hook's callback type, the audio device made on its thread, the launch token dropped, two thread markers. Built: e9c74195f, 18b9809e8, 05825f8b9 and d8d633564.
 - [x] `verbatim-text`'s `proven` module removed. Built: c43479a1e.
 - [x] Clippy's `wildcard_enum_match_arm` denied. Built: 3e10e681b.
 - [x] The self-check's four new prompts. Built: 9ea1d99d5.
 - [x] Every crate's public fields audited and their real issues fixed. Built: a339ce860.
 - [x] Core's rig in domain terms. Built: a339ce860.
 - [x] The renames: `Reducer`, `DropStaleSpeech`, `StopAllSpeech`, `latest_key`. Built: 5edd7ad7f and 56241cb8d.
 - [ ] Every other bug-only path removed, the audio mixer's fallbacks among them.
- [ ] The shared safe wrappers for the calls still made under a crate-level `unsafe` allow (design, section 5).
- [ ] Bounds on walks, lists and strings applications control (U2 to U4), tested against a hostile provider.
- [ ] Generated tests and a fuzz target in CI for each parser (X12).
- [x] One call error type through the `verbatim-ia2` and `verbatim-uia` wrappers' signatures. Built: 4dc6bfd84.
- [x] `Pid` and `WindowHandle` non-zero, with no window and no process as their own variants. Built: e8716236e.
- [ ] The hidden frame's window property removed: `verbatim-gui` sets it and nothing reads it.

### Tests' rework, second part

- [ ] `xtask`'s checks run against a tree broken on purpose, and the inline copy in `waits.rs` removed.
- [ ] The end-to-end end-of-run check failing on a read error. Missing: the listing of the crash dumps made before the run, where an error counts as "not configured" and turns the dump check off in silence (`crash_dumps`, `crates/verbatim-e2e/src/scenario/collected.rs`).
- [ ] The inexact assertions made exact; the swallowed cleanup errors, the agent's polled start and the elapsed-time bound replaced.
- [ ] The outpost made two types, unassigned and assigned, so only an assigned one takes an `Ask`.

### Verification tooling

- [x] Mockapp restored from `legacy` as the API matrix's scripted provider, ported to the new model, with the matrix's checks and `verbatim-uia`'s failure-path tests.
  - Legacy tests, fixtures and tools it brings back: `event_recorder_records_mockapp`, `mockapp_dialog`; `legacy:crates/mockapp/tests/arbitration.rs`, `legacy:crates/mockapp/tests/batch.rs`, `legacy:crates/mockapp/tests/batch_faults.rs`, `legacy:crates/mockapp/tests/batch_readers.rs`, `legacy:crates/mockapp/tests/call_counts.rs`, `legacy:crates/mockapp/tests/caret_watch.rs`, `legacy:crates/mockapp/tests/child_cleanup.rs`, `legacy:crates/mockapp/tests/combo_box.rs`, `legacy:crates/mockapp/tests/common/batch.rs`, `legacy:crates/mockapp/tests/common/core_driver.rs`, `legacy:crates/mockapp/tests/common/harness.rs`, `legacy:crates/mockapp/tests/common/mod.rs`, `legacy:crates/mockapp/tests/common/outpost.rs`, `legacy:crates/mockapp/tests/common/tree_view.rs`, `legacy:crates/mockapp/tests/common/window_steps.rs`, `legacy:crates/mockapp/tests/compare_points.rs`, `legacy:crates/mockapp/tests/controller_for.rs`, `legacy:crates/mockapp/tests/dead_objects.rs`, `legacy:crates/mockapp/tests/events.rs`, `legacy:crates/mockapp/tests/executors_agree.rs`, `legacy:crates/mockapp/tests/failure_paths.rs`, `legacy:crates/mockapp/tests/find_text.rs`, `legacy:crates/mockapp/tests/focus_paths_agree.rs`, `legacy:crates/mockapp/tests/focus_reports.rs`, `legacy:crates/mockapp/tests/idle_barrier.rs`, `legacy:crates/mockapp/tests/instruction_limit.rs`, `legacy:crates/mockapp/tests/listener_replays.rs`, `legacy:crates/mockapp/tests/msaa_events.rs`, `legacy:crates/mockapp/tests/msaa_tree.rs`, `legacy:crates/mockapp/tests/native_controls.rs`, `legacy:crates/mockapp/tests/object_equality.rs`, `legacy:crates/mockapp/tests/remote_ops.rs`, `legacy:crates/mockapp/tests/shutdown.rs`, `legacy:crates/mockapp/tests/slow_application.rs`, `legacy:crates/mockapp/tests/terminal.rs`, `legacy:crates/mockapp/tests/terminal_reader.rs`, `legacy:crates/mockapp/tests/terminal_reading.rs`, `legacy:crates/mockapp/tests/terminal_window.rs`, `legacy:crates/mockapp/tests/text.rs`, `legacy:crates/mockapp/tests/time_limits.rs`, `legacy:crates/mockapp/tests/uia_bugs/a_cache_request_fails_while_uias_first_time_setup_runs_on_another_thread.rs`, `legacy:crates/mockapp/tests/uia_bugs/a_hung_window_named_in_a_system_focus_event_holds_a_processs_uia_events.rs`, `legacy:crates/mockapp/tests/uia_bugs/a_registration_that_times_out_reports_success.rs`, `legacy:crates/mockapp/tests/uia_bugs/elements_cannot_be_passed_to_another_process.rs`, `legacy:crates/mockapp/tests/uia_bugs/focus_events_cannot_be_limited_to_one_application.rs`, `legacy:crates/mockapp/tests/uia_bugs/main.rs`, `legacy:crates/mockapp/tests/uia_bugs/support.rs`, `legacy:crates/mockapp/tests/uia_bugs/the_connection_timeout_applies_to_the_whole_process.rs`, `legacy:crates/mockapp/tests/uia_tree.rs`, `legacy:crates/mockapp/tests/watch_checks.rs`, `legacy:crates/mockapp/tests/window_messages.rs`, `legacy:crates/mockapp/tests/window_names.rs`, `legacy:crates/mockapp/src/fixture.rs`, `legacy:crates/mockapp/src/stdin.rs`, `legacy:crates/mockapp/src/tree.rs`, `legacy:crates/verbatim-api-matrix/src/contract/step_caret.rs`, `legacy:crates/verbatim-api-matrix/src/contract/step_compare_points.rs`, `legacy:crates/verbatim-api-matrix/src/contract/step_move.rs`, `legacy:crates/verbatim-api-matrix/src/contract/step_read_range.rs`, `legacy:crates/verbatim-api-matrix/src/contract/step_read_text.rs`, `legacy:crates/verbatim-api-matrix/src/contract/step_select.rs`, `legacy:crates/verbatim-api-matrix/src/contract/step_visible.rs`, `legacy:crates/verbatim-api-matrix/src/msaa/read_client_child_count.rs`, `legacy:crates/verbatim-api-matrix/src/msaa/read_description.rs`, `legacy:crates/verbatim-api-matrix/src/msaa/read_level.rs`, `legacy:crates/verbatim-api-matrix/src/msaa/read_name.rs`, `legacy:crates/verbatim-api-matrix/src/msaa/read_position_in_set.rs`, `legacy:crates/verbatim-api-matrix/src/msaa/read_role.rs`, `legacy:crates/verbatim-api-matrix/src/msaa/read_set_size.rs`, `legacy:crates/verbatim-api-matrix/src/msaa/read_states.rs`, `legacy:crates/verbatim-api-matrix/src/msaa/read_uia_provider.rs`, `legacy:crates/verbatim-api-matrix/src/msaa/read_value.rs`, `legacy:crates/verbatim-api-matrix/src/msaa/read_window_class.rs`, `legacy:crates/verbatim-api-matrix/src/msaa/step_ancestors.rs`, `legacy:crates/verbatim-api-matrix/src/msaa/step_read.rs`, `legacy:crates/verbatim-api-matrix/src/msaa/step_related.rs`, `legacy:crates/verbatim-api-matrix/src/uia/ask_follow.rs`, `legacy:crates/verbatim-api-matrix/src/uia/read_description.rs`, `legacy:crates/verbatim-api-matrix/src/uia/read_has_text_pattern.rs`, `legacy:crates/verbatim-api-matrix/src/uia/read_name.rs`, `legacy:crates/verbatim-api-matrix/src/uia/read_role.rs`, `legacy:crates/verbatim-api-matrix/src/uia/read_states.rs`, `legacy:crates/verbatim-api-matrix/src/uia/read_value.rs`, `legacy:crates/verbatim-api-matrix/src/uia/read_window_class.rs`, `legacy:crates/verbatim-api-matrix/src/uia/step_ancestors.rs`, `legacy:crates/verbatim-api-matrix/src/uia/step_caret.rs`, `legacy:crates/verbatim-api-matrix/src/uia/step_caret_pass.rs`, `legacy:crates/verbatim-api-matrix/src/uia/step_read.rs`, `legacy:crates/verbatim-api-matrix/src/uia/step_read_text.rs`, `legacy:crates/mockapp/tests/fixtures`, `legacy:crates/mockapp/tests/fixtures/replays`, `legacy:crates/verbatim-api-matrix/fixtures`, `legacy:crates/mockapp`.
- [x] The matrix's file, its build check and the remote-program contract suite's check. Built: 451853a6f and the commits after it.
- [x] The scenario file's steps saved as markers: each step's marker ends the step before it. Built with the runner's markers in "Recording and replay" (2026-12-22); before it the file, fixtures, reference and `nvda.txt` ([`verbatim-scenario`'s guide](../../crates/verbatim-scenario/src/lib.rs)).
- [ ] A scenario expecting silence after a key waits for evidence that its effects are raised.
- [ ] A script that regenerates the known-differences list; the snapshot and its parity citations are built.
- [x] NVDA's reference runs batched serially with Verbatim not running.
- [ ] Failures grouped by where speech first differs.
- [ ] Each moved scenario checked for timing races, fixed by waiting for evidence.
- [ ] Every scenario replayed on every push and run live on Dickson's machine (Dickson, 2026-12-23).
- [x] `e2e-plan` walking feature folders; the replay on Linux runs in the `ci-linux` job.
- [x] The effects that are Windows calls run by one function the shell and the replay both call, removing the replay's second copy of the shell's rules (`serve::Shell::apply`, `Ready`, `ShowMenu`).
- [ ] The checks print one greppable line per failure.
- [ ] One startup and exit scenario, the only place startup speech is asserted.
- [x] A Verbatim on another machine driven through the agent's network address (`VERBATIM_E2E_ENDPOINT`).
- [ ] A missing application window diagnosed from `wait-chains.txt` before any rerun.

### Porting tooling

- [x] The port list generated from NVDA's source. Built: 9378e99dd.
- [x] Parity per phase as one number, `cargo xtask parity`. Built: 257463929.
- [x] `TODO(port)` and `PERF(port)` markers counted in CI. Built: 257463929.
- [x] `cargo xtask check`. Built: fafb6e083 and da84cf7ab.
- [x] `cargo xtask selfcheck`. Built: 527305853.
- [ ] The measure of a change: the crates and modules it touches outside its feature, and its spread against NVDA's files for the same behaviour; files are not counted, since the 1,000-line split raises file counts.
- [ ] The two worked examples built and measured against the 2-times target.

### The prototype

A third change to the queue's or the protocol's design while building the prototype stops the build for Dickson.

- [x] The checks and empty roots, with `compile_fail` doctests. Built: 8c14b1e2f.
- [x] The model's messages and their parse. Built: 3788318b6.
- [x] Core's reducer, queue and held views against scripted peers. Built: 8c14b1e2f.
- [x] The rig's scripted peers, which replaced the simulator. Built: c538215ff.

### Replaced and removed

- [x] The old product deleted: its Core, flight recorder and `cargo xtask replay`, outposts, listeners, supervisor, app, reader rules, old model, step executors, mockapp and their guides. Built: 8d5ae8783 and 7d7c9eecb.
- [x] The old `Op` split into the shared step list (`crates/verbatim-protocol/src/peer/batch.rs`).
- [x] `Responder` moved to `verbatim_model::responder`.
- [x] `verbatim-event-record` kept as a standalone tool with the capture's hooks.
- [x] The scenario registry replaced by scenario files found by walking feature folders.
- [x] The ownership check's pure-owner rule dropped for the determinism `clippy.toml`.
- [ ] `cargo xtask nvda capture` deleted, superseded by each scenario's live NVDA run. The transcript add-on stays, as an exploration tool; compare mode is removed, superseded by `cargo xtask scenario nvda`.
- [ ] The startup assertion removed from every scenario, once the startup scenario exists.
- [ ] UI Automation read shapes (`crates/verbatim-uia/src/shape/`), the mapping only they use (`crates/verbatim-uia/src/map.rs`) and `xtask/src/shapes.rs` deleted once reads are table-driven.
- [ ] The unused second WinEvent table deleted (`WinEventKind`, `LISTENER_SUBSCRIPTIONS` and what only they use, in `crates/verbatim-reader-rules-rewrite/src/win_event.rs`). Its test holds the only literal list of ids and kinds, so `each_hooked_event_is_told_as_its_own_kind` becomes a literal list of the live table's 27 rows (`LISTENER_EVENTS`), whose own tests take their expected kinds from the table. Nothing a user hears changes. Before the events phase.
- [ ] No scenario deleted without Dickson's approval, naming what still covers it. A standing rule.

### Kept after a check

Each kept crate is checked for unwritable invalid states, no value standing for a miss, and no hand-written concurrency.

- [x] `verbatim-uia`, `verbatim-uia-rops` and `verbatim-process`. Built: e1a8fcc9c.
- [x] `verbatim-ia2`. Built: 4b8baba68.
- [x] `verbatim-win32`. Built: 13642c7f6.
- [x] `verbatim-input-windows`. Built: 74aeedce2.
- [x] `verbatim-audio-wasapi`. Built: 1417a171c.
- [ ] `verbatim-audio`. The mixer has one format for the whole run (`MIX`), so no format is published to other threads. The range of parts dropped is two 32-bit numbers in one atomic value, so that both ends change at once (`Controls::dropped`, `crates/verbatim-audio/src/mixer/part_lane.rs`). Left: the rest of the check above.
- [x] `verbatim-control`: one record per connection, and the speech history's `None` split into its two states. Built: `Connection` and `History` in `plane/serving.rs` (Claude, 2026-12-18).
- [ ] `verbatim-config`, whose settings format is a public contract.
- [x] `verbatim-input`: `held_modifiers` beside `keys_down`, `repeat_count` beside `last_gesture`. Built (Claude, 2026-12-20).
- [ ] `verbatim-gui`: `g_wake_window` copying `Shell.frame`.
- [ ] `verbatim-synth-host`: its current, cancelled, ended and clean-end flags.
- [ ] `verbatim-agent`, `verbatim-term-sim`, `verbatim-test-console` and `verbatim-faults`.
- [ ] The tools: `verbatim-trace-waits`, `verbatim-inspect`, `workspace-hack` and the `cargo xtask` commands.

### NVDA items in the prototype slice

- [x] Event `gainFocus` from `EVENT_SYSTEM_FOREGROUND` and `EVENT_OBJECT_FOCUS`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:36`, `nvda/source/IAccessibleHandler/internalWinEventHandler.py:45`. Built: `machinery/drain.rs`, e128177b7.
- [x] `NVDAObject.event_gainFocus`. `nvda/source/NVDAObjects/__init__.py:1365`. Built: 3ae575e8e.
- [x] `UIA.event_gainFocus`. `nvda/source/NVDAObjects/UIA/__init__.py:1623`. Built: 3ae575e8e.
- [x] `EditableText.caret_moveByLine`: Up, Down, Page Up, Page Down, Control+Home, Control+End. `nvda/source/editableText.py:267`. Built: `features/editable_text.rs`, 4efc37a53.
- [ ] `NVDAObject.event_caret`, with `Edit.event_caret`'s drop of an unchanged selection ([classic edit](../../books/dev/src/explanation/design/classic-edit.md), "Rules"). `nvda/source/NVDAObjects/__init__.py:1424`.
- [ ] `IAccessible.event_caret`. `nvda/source/NVDAObjects/IAccessible/__init__.py:2068`.

## Verification

- Scenarios: a focus change, an outpost generation ending and an application exiting, three runs each; the startup and exit scenario; a caret key in Notepad, run with live NVDA, then Verbatim live, recorded and replayed.
- Matrix cells: the focus slice's steps for UI Automation, plain and remote, and MSAA, against real applications.

## Exit

- Every item above checked or ruled, and every kept crate checked.
- The slice's scenarios recorded in the current format, replayed on every push, and run live on Dickson's machine, since GitHub cannot run the 12 that need Windows 11's Notepad or File Explorer (Dickson, 2026-12-23).

## Progress

Parity: 8 of 11 NVDA items in scope done.

Out of scope: 0 rows.
