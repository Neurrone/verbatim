# Verbatim's recording of its own runs, and the replay over it: design

The skeleton item "Verbatim's recording of its own runs" (`docs/roadmap/skeleton.md`), widened by Dickson's requirements of 2026-12-09: a recording that is enabled at Verbatim's start by `--record <level>` and `--record-folder <path>` (Dickson, 2026-12-09), at one of two levels, the detailed recording or the detailed recording with a video of the screen and Verbatim's audio (Dickson, 2026-12-09), for end-to-end runs, with how users enable and send one decided when it is exposed to them (Dickson, 2026-12-09); it survives crashes; extensions, audio, the keyboard hook and threads are in it; and its limits are stated first.

The recording's format, recorder, loader, finalizing and sealing are built in `crates/verbatim-recording` ([its crate guide](../../books/dev/src/reference/crates/verbatim-recording.md)). The rest of this design is built in three builds, the writers' build, the replay build and the extensions phase's host; "The three builds", after the assessment, says which part goes in which.

Terms used here:

- **Recording**: everything one session of Verbatim wrote with recording on: one log per process, plus the scenario runner's markers when a scenario made it.
- **Line**: one JSON object in a log, one fact.
- **Call**: one call Verbatim's code makes across its own boundary: into Windows, UI Automation, MSAA, an application, a synthesizer engine, a Wasm guest's host import, or the file system.
- **World input**: anything that reaches Verbatim from outside it: an application's event, a key, a child's exit, an audio device's event, a control-plane request.
- **Hand-off**: an item one of Verbatim's threads gives another: a posted message, a worker's job or completion, a pipe message between processes.
- **Epoch**: for one process, the count of world inputs that had arrived at it (every callback invocation in a reader, before any filtering; every hook key, child exit, device event and control request in Core's process) when its reducer gave a job or made a call, counted by the order of the process's own log. It is the replay's notion of "the same moment".
- **Recording process**: `verbatim-recorder.exe`, the one process that finalizes a recording and makes its video (section 7.3). "The recorder" alone is, as in the recording's crate, a process's own `Recorder`, the handle its threads append lines through.
- **Names** (Dickson, 2026-12-09): "run recording", shortened to "recording", is Verbatim's recording of its own run, replacing "world capture"; "trace" stays, for each reducer's inputs in order. A scenario's committed file is `recording.jsonl`.
- **Level**: how much a recording holds: `detailed`, the logs, or `video`, the logs with a video of the screen and Verbatim's audio (section 3.10).
- **Video start**: the shared clock's reading at the video's first frame; a line at time t is at t minus the video start in the video (section 7.5).
- **Exact replay** and **test replay**: the two schedules of the one replay, defined in section 4.
- **Miss**: a call the current code makes that the recording does not answer, or a key decided otherwise than in the recording. A miss fails its step and means the scenario is recorded again.

## Assessment first

- What the recording is for: every value that reaches Verbatim from outside (each answer from Windows or an application, each event, key, clock read, device report, synthesizer answer and extension import) is recorded raw, whether or not anyone thought it mattered, and the replay re-runs Verbatim's platform-neutral code on it: the reducers, the step executor, the parse of every answer, the callback builders, the hook's decisions, and the cutting, building and decoding of remote programs; extensions' guests with the extensions phase's host; and the speech side once the speech reducer makes it a reducer, since today's `verbatim-speech` and mixer run on threads of their own and are shown from their lines, not re-run (section 4.2). So a bug nobody anticipated reproduces from a recording, without making it happen again. The replay never starts COM, never calls Windows, and runs on Linux. What it cannot re-run is the Windows-only code that makes the calls, and what lies beyond Verbatim; a COM threading defect, one example, is found from the recorded threads and releases checked against the Threads table, with the neutral decisions that led to it re-run.
- Build order: the guardian, then logging and latency, whose per-process writer thread and latency line the writers use (sections 8.2 and 8.3), then live focus, built before the writers under Dickson's instruction of 2026-12-10 (`live-focus.md` 3), which moved the end-to-end harness onto the rewrite, unrecorded, for the scenarios that declare it; then the recording's writers, whose first recorded runs are live focus's scenarios; then the replay. The guardian, on main, is built as `verbatim-guardian.exe` until the old app is deleted, since `verbatim-app` builds `verbatim.exe` until then (Dickson, 2026-12-09; guardian.md 430). The replay runner's tests, listed by the test audit of 2026-12-09 in the tests' rework, are built with the recording (Dickson, 2026-12-09), in its replay build, since that build rewrites the runner they test.
- The recording replaces the end-to-end harness's `focus.txt` for a run on the rewrite, which the writers' build stops writing (Dickson, 2026-12-10); a run on the old app keeps it until the old app's deletion. The control plane's `DumpFocus` stays, for reading Core's focus in a running Verbatim (Dickson, 2026-12-09).
- The requirements are met within these limits, each in section 9 with its reason and what a recording still shows:
  - A user's recording replays exactly only under the build that made it; a fix that reads something new needs a scenario that reproduces the bug.
  - The Windows-only code that makes calls, and COM itself, are not re-run; a defect in them is seen from the recorded threads, apartments, raw answers and releases.
  - A remote program is re-run from its cutting to its decoding, but a build that cuts or builds a different program misses, since the application ran the recorded one.
  - Native code (synthesizer engines, native extension parts, drivers) is recorded at its boundary only; the audio after the device's buffer is not recorded; the synthesizer's audio itself is not recorded (Dickson, 2026-12-09), so the mixer is not re-rendered; at the video level the sound Verbatim played is recorded for the video, which cannot re-render the mixer either, since its writer drops blocks and fills silence (section 3.6).
  - Races through shared memory are seen only through the values each decision read.
  - A machine crash loses about the last second; a full disk or slow disk can drop lines, and a process's replay stops at the gap.
  - Recording begins only when Verbatim starts (Dickson, 2026-12-09): a problem whose cause was built up before the start must be reproduced in a recorded run.
  - Where an epoch interruption stopped a Wasm guest is not reproduced.
- The world server goes. With Verbatim recording its own calls, it would model an application's state over time only to answer calls the run already answered. The replay answers a call with the recorded answer to the same call at the same epoch. That costs more re-recordings in two kinds of change (section 5.4), and deletes about 14,100 lines with the separate recorder.
- `verbatim-capture` goes too. It reads around events by its own policy, which is what ADR 0008 rejected. Nothing in it is reused as a crate.
- Recording is placed below the readers' parse: the writers' build records each raw call where it is made, and the replay build's split leaves the Windows code only the raw call, and every decision about what an answer means moves into platform-neutral code, which the replay runs. A misreading in the parse, such as 9e517cad's, is then found at replay.
- The cost on the event path is an append of one JSON line, under one lock per process, into a memory-mapped file. No line causes a file write on the thread that makes it, nor a segment's first touch: the process's segment thread touches every page of a segment while it makes it, before it hands it over, so the appending thread enters the kernel once per segment, to post the request for the next one, and on a fault only where Windows has trimmed a touched page under memory pressure (section 8.1). A process's crash loses nothing appended before it. The figure per event is measured in the writers' build (section 8.3).
- The end-to-end video with Verbatim's speech moves into the recording as its `video` level (Dickson, 2026-12-09), at which the suite runs the rewrite, built in the writers' build (Dickson, 2026-12-10). One recording process, the recording process, which the guardian starts when recording is on, finalizes every log at the end, and at the `video` level records the screen from before Core's first generation and joins the video with the sound Core's mixer played (section 7.3); the video starts at a reading of the shared clock, so each line's time is a place in the video (sections 1 and 7.5). Verbatim says at start which level it records (section 7.6).
- No decision of this design waits for Dickson: section 13 records each, and each departure from an earlier ruling (remote programs in the replay, and the trace's lines during a recorded run), as ruled, accepted or settled. The segment work is served by a segment thread of each recording process, not by the log's writer (Dickson, 2026-12-10; section 8.2), since logging moves onto `tracing-appender`, whose writer carries lines only (`logging-latency.md` 3.4).

## The three builds

Each part of this design is built in one of three builds (Claude, 2026-12-10; the scope, Dickson, 2026-12-10): the writers' build, the replay build and the extensions phase's host. Live focus moved the end-to-end harness onto the rewrite through the guardian for the scenarios that declare `reader rewrite`, seven today (`REWRITE`, `crates/verbatim-e2e/src/scenario.rs` 199), unrecorded by Verbatim; every other scenario launches the old `verbatim.exe` (`OLD_APP`, 185). Both are filmed today by the harness's own capture (`Recording`, 845) with the old tap's `VERBATIM_RECORD_AUDIO` (853 to 856). Section 12's tables give each row's build in their last column.

**The writers' build**, after logging and latency's part A, whose writer thread and latency line it uses, and after the failed calls build (`failed-calls.md`, built), whose `failure` and `calls::abandoned()` it records (section 3.1):

- The format's new kinds, under a new version: `key`; `speech`, `synth`, `device` and `pass`; the guardian's `generation` and `exit`; the gate's `call`; `video.jsonl`'s `video_start`, `video_late` and `video_end` (sections 3.1 and 6.2). `LogId` as one enum, `Guardian`, `Core` and `Reader` with its peer generation, so that no two logs of a folder share a name, and `ids.rs`'s comment, which says the generation and the role keep a reused process id apart, untrue within one generation, corrected (section 6.1). The guardian's log as a log like any other in the loader, finalizing and sealing. `Role::SynthHost` and `Role::ExtensionHost` leave `ids.rs`, since no such process records yet (section 13, the synthesizer host and the scope); the extensions phase's host brings its own back.
- The recorder installed once per process, the Windows sink `Segments` over `verbatim_win32::segment`, the segment thread with its touch of each new segment's pages and the sink's retirement at a stop, the `Quit` token, the `panic` line beside logging's direct line, and the debug check that no application call is made under the recorder's lock (sections 3.8, 3.10, 8.1 and 8.2).
- The writers: section 3.1's `call`, `answer` and `release` lines at every call into Windows or an application, where it is made today, with the recording ids, the gate's reading as its own call in `failure`, and the runtime id's own call, and a remote program's operands read raw a second time while recording, its typed reads unchanged; 3.2's callbacks and registrations; 3.3's `Stamped` on every channel it lists, and the pipes' `send` and `receive`; 3.4's key records, with what the hook reads today; 3.5's start hand-offs; 3.6's speech and audio lines, and at `video` the tap's sound file with its `vbst` start.
- The start: `--record detailed|video` with `--record-folder`, parsed by every launch from `args_os`, a relative folder made absolute, the folder's check and take; the guardian's own log, its count of generations, its `AwaitingRecorder` phase with `ready` and its deadlines, 5 s at `detailed` and 35 s at `video`, its reads of the recording process's handle and `video_running` at each generation's start, and `CoreRecording` on Core's command line; the readers' recording on their command line (Dickson, 2026-12-10, decision 8); every argument of those lines quoted by Windows' command-line rules, and Core and the readers reading theirs with `args_os`; each process's start order, with Core's early reads recorded once its recorder starts (section 3.10); the announcement's four messages (section 7.6).
- The recording process at both levels: its start, its logging, its token, `ready`, its wait, finalizing, sealing, `recorder.jsonl` and `--finalize` (section 7.3); at `video`, the frame thread, ffmpeg, `video_running`, `video.jsonl` and the join (section 7.5).
- The harness for a run on the rewrite: every row of section 1's table "The video with speech", among them `launch_verbatim`'s arguments, `VERBATIM_E2E_RECORD` as the level, the job's waits, `end_by_pid`, `replace_verbatim`, `READY_TIMEOUT`'s 65 s, CI's artifacts and `xtask demo`; and no `focus.txt`. A run on the old app keeps the harness's own capture, its variables and `focus.txt` until the old app's deletion removes them with it (Claude, 2026-12-10), so no scenario loses its video. The screen's duplication has one home, a module of `verbatim-recorder`, which the agent's `capture-desktop` mode uses until then (section 1).
- `verbatim-capture`'s binary renamed from `verbatim-recorder` to `verbatim-capture`, with `verbatim-e2e`'s `runs` (`crates/verbatim-e2e/Cargo.toml` 13) and `nvda_run.rs`'s start of it (382), so that the recording process can take the name; the crate is deleted in the replay build, with the world server whose lines it writes.
- The cost measurement of section 8.3, the first build in which the harness runs the rewrite recorded.
- The documents its code changes: `protocol.md`'s table "Launch lines and environment", with the readers' recording arguments; `failed-calls.md`'s limit that a replay cannot tell a refusal from an application's `E_ABORT`, which the recorded gate removes; the crate guides of `verbatim-recording`, `verbatim-process`, `verbatim-win32`, `verbatim-guardian` and `verbatim-core-shell`; section 1's documents row.
- Its evidence: the unit tests of the Test tools table; hand-started runs of `verbatim-guardian.exe --record detailed --record-folder <path>` whose folder finalizes, seals and loads; and the scenarios on the rewrite, live focus's among them (`switching_windows`, `notepad_caret`, `explorer_focus`, `mockapp_dialog`, `dialog_in_notepad`), run at `video`, each folder finalized, sealed and loaded and its video checked. These recordings are the replay build's first corpus, whose replay proves the recording whole (section 4.3).

**The replay build**, after the writers' build:

- The raw and parse split of every `Platform` method, with the gone predicates per API as functions of a plain code, and `Platform::window_thread`; the split of the callbacks, a callback line delivered into the shared builders with its new value parsed by the same parse (section 3.2); the move of remote programs' cutting, building and decoding into `verbatim-rops-logic`, about 6,040 lines (section 3.1).
- The shells' split: Core's shell's and a reader's rules into neutral code over a trait of their raw calls, each raw call recorded, Core's reads of Windows among them; the WinEvent filter and the no-sender rule moved into neutral code; a pipe's end and an undecoded frame stamped; a `due` line for each timer step; and `RemoteCache`'s read of a window's thread recorded (sections 3.1 to 3.5).
- Every hand-off item read back from its recorded content into the input its reducer takes (section 4).
- `ReplayPlatform`, sections 4 and 5 with the replay's stand-ins for each process's shell, registration thread and speech side, the run-twice and completeness checks, `cargo xtask recordings`, `cargo xtask recording open` (section 7.4), section 7.1's workflow with `--keep-recording` and each scenario's committed `recording.jsonl`, the runner's `markers.jsonl` merged in sealing (section 6.3), since this build rewrites the runner (Dickson, 2026-12-10), and the replay runner's tests (section 12, "The replay build's tables").
- Every row of section 1's tables but the video table's and the binary's rename: `verbatim-world` with the committed worlds, `WorldPlatform` and the bench, `verbatim-scenario-replay`, `verbatim-capture` with `hooks.rs` moving into `verbatim-event-record` (the `verbatim-event-record` table), and `cargo xtask scenario nvda` with the harness's recording parts beside NVDA.

It changes no speech a user hears: every module it touches in the product (the split, the recording points, the items read back) keeps its answers, and the rest is test tooling. What it replaces and what relied on it is section 1; its tables are section 12's "The replay build's tables"; its size is section 11.

**The extensions phase's host** (Dickson, 2026-12-10; `docs/roadmap/extensions.md`), since the rewrite has none: the extension line kinds `guest`, `import`, `limit` and `guest_end`, an extension host's log in its own subfolder with the loader's reading of it, and the folder grant of decision 7 (sections 3.7, 3.10 and 3.12).

By section: 3.1's recording point is the writers' build's and its split the replay build's; 3.2 to 3.6 and 3.8 to 3.12 are the writers' build's, but 3.10's folder grant and 3.12's extension host, which are the extensions phase's; 3.7 is the extensions phase's; sections 4 and 5 are the replay build's; section 6 is the writers' build's, but 6.3's markers file, which is the replay build's; 7.1 and 7.4 are the replay build's, 7.3, 7.5 and 7.6 the writers' build's; section 8 is the writers' build's.

The writers' build places each `call` line at the call into Windows or an application itself, where the replay build's raw half will make it, so that build moves only the parse and no recording point. Recordings made before the replay build are read, not replayed; the replay build's scenarios are recorded after it (memory, "No old-dump compatibility").

## 1. The old code's inputs and outputs, mapped

Listed mechanically: each crate's public items by grep of `pub fn`, `pub struct` and `pub enum`; each command's arguments from its parser; each environment variable by grep of `env::var` and `_ENV`; and each dependent from `Cargo.toml`s and grep of `verbatim_world::` and `verbatim_capture::` in every crate and `xtask`. Each row maps to new code (section), a roadmap item, or a reason it is not needed.

### verbatim-world (5,454 lines with tests)

| Input or output | Relied on by | Maps to |
| --- | --- | --- |
| `World::load` and `format.rs`'s line kinds, version 3 and 4 headers | scenario replay, `verbatim-scenario`'s file checks, `xtask worlds`, e2e's `nvda_run.rs` and `nvda_capture.rs`, mockapp's `world_capture.rs`, the readers' bench | `verbatim-recording`'s loader and line types (section 6). The line kinds are replaced, not converted. |
| The committed worlds: `world-1.jsonl` and `world-2.jsonl` of `dialog_in_notepad`, `explorer_focus`, `mockapp_dialog` and `switching_windows` (`crates/verbatim-core-rewrite/src/features/focus/scenarios/`), format 4, written by `verbatim-capture` beside NVDA's runs | `cargo xtask scenario replay`, which replays both of each against `nvda.txt`; `verbatim-scenario`'s check that a world's steps are the scenario's | Deleted as each scenario's `recording.jsonl`, recorded on the rewrite by section 7.1, is committed in their place; a scenario keeps its worlds until then, and the replay build commits every one's recording, so none is converted. |
| `Server`'s reads (`reads.rs`'s one list), their misses with `Why`, `Refusal::Gone` | `WorldPlatform` | The replay platform's lookup (section 5). `Gone` is now the recorded raw failure, parsed by the shared parse. |
| `next` and `next_due`: events, keys and markers released in order | scenario replay's loop | The replay's release of world inputs at their recorded times (section 4). |
| `did` and deeds: an action's recorded reaction delays, a late action, a key's miss failing every later step | scenario replay's `keys.rs`, `WorldPlatform`'s `select`, `set_focus`, `take_focus` | Deeds are calls; a deed the recording lacks at its epoch is a miss. Reaction delays are not modelled: world inputs come at their recorded times. A key decided otherwise is a miss that fails every later step, as today (section 5.3). |
| Staleness rules: `t0`, `began`, `stale` misses, `World::held`, `resumed` lines, `unread` properties, `focus_left`, the caret's first event | `Server` | Not needed: they bridged NVDA's moments and a separate recorder's. Answers are matched by epoch (section 5.1). |
| `World::says` and `World::speech`: NVDA's `say` and `speech` lines | scenario replay's `speaker.rs` | Verbatim's own utterances, with their lengths in samples, from its speech side's lines (section 3.6, 5.5). |
| `finish`: what was never done by the end | scenario replay's report | The replay's end check: a recorded deed or key pass the replay never made is reported (section 5.3). |
| The C interface, `verbatim_world.dll`, `tests/conformance.rs` | headless NVDA, deleted with it (memory, "Verification workflow 2026-12-09") | Not needed: no other language reads a recording. The skeleton's replay item, whose tooling sub-item names `verbatim-world`'s C interface, closes it. |
| `tests/replay.rs` (18), `tests/rules.rs` (27) | the server's own rules | Deleted with the rules they test. |
| Test worlds `console.jsonl`, `explorer.jsonl`, `notepad.jsonl` | the server's tests; `WorldPlatform`'s tests; `verbatim-scenario`'s `files.rs` test includes `notepad.jsonl` | Deleted; `files.rs`'s test takes a committed scenario's `recording.jsonl` (section 7.1). `explorer.jsonl` was the event recorder's stand-in, which Verbatim's own recordings replace (skeleton, "The replay over Verbatim's recordings"). |
| `cargo xtask worlds` and `--convert`; `worlds::check` in `cargo xtask ci` ("recorded worlds") | CI | `cargo xtask recordings`: loads every committed recording in the current format; `--convert` runs the one-way converter of the latest format change (section 6.4). |

### WorldPlatform and the readers' bench (the reader rules' `world.rs`, 766 lines, deleted; `bench.rs`, 601)

| Input or output | Relied on by | Maps to |
| --- | --- | --- |
| `impl Platform for WorldPlatform` and `impl Windows for WorldPlatform`, behind the crate's `world` feature | scenario replay, the bench | `ReplayPlatform`, over a recording's calls (section 5), behind a `replay` feature in its place. |
| `Bench`: a reader's workers run one job at a time, its registration thread's answers, the effects of its root (`Pair`, `Did`, `Given`) | scenario replay's `reader.rs` (`Listening`, `Outposting`) | Kept as the replay's side of a reader, over `ReplayPlatform` in place of `WorldPlatform`: a worker's job runs when the scheduler gives it, and `Did::Registers` and `Did::Unregisters` are answered by the registration stand-in (section 4.2). |
| `Bench::result`'s check that a request is answered exactly once, untested since the tests' rework | the bench's callers | Kept, and tested by a unit test that hands it a request answered twice and one never answered, each shown failing (the skeleton's replay item). |
| `world_tests.rs` (11 tests: the recorded tree, text, ranges, windows, processes, providers and MSAA objects served) and `event_tests.rs`'s two tests over the Notepad world (a window's facts against the one in front; an ending event of a window gone naming the desktop) | `WorldPlatform` and the shared event builders | `world_tests.rs` is deleted with what it tests. The two event tests move onto `scripted::Scripted`, the rig's scripted platform, which the readers' other unit tests use: they test the builders' logic, which needs no recording (testing.md; Dickson, 2026-12-09). |
| `stepping` and `unstrayed`: a root's step releases no element and drops none unopened | the bench's workers and registration thread, scenario replay | Kept, unchanged, in `ReplayPlatform`: the same thread-local counts, since the rule is the Threads table's. A test that passes on the old code first is the builder's (CLAUDE.md step 5). |
| `busy`: windows whose provider probe a test says timed out | the bench's tests | Not needed: the probe's real answer, a timeout included, is recorded raw (section 3.1). |
| `connections`: `window_element` calls counted, the listener's new connections | listener tests | The replay counts the listener's recorded `ElementFromHandle` calls; the listener's defect check (`CallsOnly::connects`) runs live as today. |
| `event_sender`, `registers_on`, `program` | scenario replay's `event.rs`, outpost tests | A callback's recorded sender object id (section 3.2); `program` reads the recorded raw process call through the shared parse. |
| The bench, and the 130 tests over `tests/worlds/readers.jsonl`, written by hand: the outpost's `protocol.rs` (28), `reads.rs` (28), `references.rs` (8), the listener's `protocol.rs` (47), and `verbatim-reader-rules-rewrite`'s `tests/conformance.rs` (5), `node.rs` (4) and `window_tests.rs` (10) | the readers' reducers' logic | Done by the tests' rework, which moved the readers' tests onto `rig::Desk` and `scripted::Scripted` in `verbatim-reader-rules-rewrite` and deleted `readers.jsonl`, merged to main (db10ee13e); nothing is left for this design. |

### verbatim-scenario-replay (2,968 lines)

Found from its entry points: `cargo xtask scenario replay` (`xtask/src/main.rs` 266, `xtask/src/replay.rs`), which runs the crate's program; the program's `main` (`src/main.rs`); its own tests; and `xtask`'s `LINUX_CRATES` (`xtask/src/main.rs` 242), which checks that it builds for Linux. No product crate depends on it, and CI runs its tests but not the program.

| Input or output | Relied on by | Maps to |
| --- | --- | --- |
| `Replay::new`, `release`, `misses`, `speech_misses`, `trace`, `said`, `cancels`, `records`, `probe` | `report.rs`, its tests | Kept in shape over the new loader: `Replay::new(recording)` starts at the recording's start, not at a recorded reader's ready line, since the recording is Verbatim's own whole run, and builds Core from Core's recorded start, the `send` line of its `Reducing` (its settings, its own process and the announcement), in place of `ReaderSettings::default()` and a made-up own process. |
| The leak check (`leaks`, `lib.rs` 324) | design.md "Whole-run checks" | Kept unchanged. |
| The run-twice check | design.md "Whole-run checks" (not yet built: grep finds no `twice` in the crate) | Built here over the test replay (section 4.3). |
| `keys.rs`: the product's `DecisionMachine` over recorded keys | key handling in replay | Kept; it now takes the hook's raw records and compares its decisions with the recorded ones (section 5.3). Its "Limits" list of the hook's unapplied conditions shrinks: the hook's inputs that came from shared state (the front window's view, integrity, composition, Num Lock) are recorded on each key (section 3.4). |
| `speaker.rs`: the stand-in for the speech side, utterance lengths from NVDA's `say` and `speech` lines; its 16 tests | speech timing, and Core's `Spoke` inputs | Kept as the stand-in, its lengths and marks from Verbatim's own recorded utterances (section 5.5); its tests are rewritten to those lines. |
| `event.rs`: callbacks built with the product's builders; its two tests holding `verbatim-capture`'s registrations and event cache to what the replay takes, through the crate's one dev-dependency on `verbatim-capture` | delivery of events | Callbacks are delivered from their lines, raw, into the shared builders over `ReplayPlatform` (section 4.2). The two tests and the dev-dependency go: the recorder and the reader are now the same code. |
| `reader.rs`: `Listening`, `Outposting`, kept apart, over `Bench` | the protocol's rules | Kept, over `Bench` on `ReplayPlatform`. |
| Core's shell's answers from the world (`lib.rs` 593 to 670): which windows are hung and in use, a window's acceptance, the window in front, and its own launches, opens, closes and exits | Core's `Checked`, `Worked`, `Launched`, `Opened`, `Exited` and `PipeEnded` inputs | Replaced by Core's shell's neutral half over the recorded raw calls (section 3.1), so the replay keeps no second copy of the shell's rules. |
| `report.rs`: judging against `nvda.txt`, `FAILED` and `not judged` lines, the token; its six tests | `cargo xtask scenario replay` | Kept; it also prints each miss with the command that records the scenario again. |
| `main.rs`: the 20-second watchdog, and with no scenario named, every scenario with recordings | CI | Kept. |
| `cuts`, `ran`, the end check that subjects outlived their speech (`lib.rs` 141 to 143, 298 to 308), `AFTER` (2 s after the last thing recorded) | report and tests | Kept as they are. |
| `CALLS`: every call answers 5 ms after it began (`lib.rs` 61, 531 to 536) | the replay's timing | Replaced: a call takes its matched recorded call's duration (section 4.2). |
| `Run::of`'s run number and the two recorded runs per scenario (`report.rs` 76 to 88, `main.rs`'s two runs) | `cargo xtask scenario replay` | One recording per scenario. |

### The old app's replays, not touched

`verbatim-replay` with `cargo xtask replay` (a flight-recorder dump of the old Core through its reducer), the end-to-end harness's failure report built from it (`crates/verbatim-e2e/src/artifacts.rs` 380 to 395), `verbatim-core`'s `tests/replay_*.rs` and mockapp's `tests/listener_replays.rs` replay the old app's flight recorder over the old Core and listener. Nothing of this design reads or replaces them; they are deleted with the old app (skeleton, "`crates/verbatim-replay` and `cargo xtask replay`").

### verbatim-capture (8,686 lines), whose binary the writers' build renamed from `verbatim-recorder`

| Input or output | Relied on by | Maps to |
| --- | --- | --- |
| The binary's name, `verbatim-recorder` (the capture crate's `Cargo.toml` 10), which the recording process takes | `verbatim-e2e`'s `runs` (`Cargo.toml` 13), `nvda_run.rs` 382 | Renamed `verbatim-capture` by the writers' build, with its two users; the crate goes in the replay build. |
| `verbatim-recorder --output --commit --nothing --seconds`, its standard-input markers, its ready line with the clock's origin, `helper` lines, exit code 1 | e2e `recorder.rs`, `nvda_run.rs`, `xtask scenario nvda` | Verbatim's own `--record <level>` and `--record-folder <path>` (sections 3.10 and 7), and the runner's markers file (section 6.3). The clock's origin is `verbatim_process::clock`'s, which every process shares. |
| `hooks.rs`: the raw `WINEVENTPROC` hook thread (213 lines) | `verbatim-event-record` (`record.rs` 14), and `verbatim-capture`'s own `main.rs` | Moved into `verbatim-event-record`, its one user once `verbatim-capture` goes, unchanged but for its paths; it uses only `verbatim_process::scheduling` and `windows`. A crate of its own for one module and one user is not worth its manifest. |
| `names.rs`'s `READ`, `RELATIONS`, `EVENT_CACHE` | scenario replay's `event.rs` test, mockapp's `world_capture.rs` | Not needed: the recording holds what Verbatim's own property table asked. |
| `variant.rs`: a raw `VARIANT` as a world value | mockapp's `world_capture.rs` | The raw value type of section 3.1, in neutral code. |
| `clock.rs`, `markers.rs` | e2e | `verbatim_process::clock`; the runner's markers file. |
| The policies (`elements.rs`, `objects.rs`, `text.rs`, `facts.rs`, `controls.rs`, `clipboard.rs`, `uia/events.rs`) | the recorder | Not needed: the recording holds Verbatim's own reads. |
| mockapp's `tests/world_capture.rs` | the capture's checks | Deleted with the crate. The roadmap's test of `ELEMENT_VALUED` against recorded data returns as a replay test over a recording that reads an element-valued property. |

### verbatim-event-record (3,077 lines), kept

Kept as a standalone tool (Dickson, 2026-12-09): it records what applications send with no screen reader running, a reference independent of Verbatim's own hooks in case those have bugs. So nothing of its job moves into this design's recording, and the recording does not replace it. Keeping it needs only what it uses from crates this design touches:

| What it uses | From | What keeping it needs |
| --- | --- | --- |
| `verbatim_capture::hooks` (`Heard`, `Hook`, `RawEvent`, `Sink`, `spawn_hook_thread`; `record.rs` 14) | `verbatim-capture`, which this design deletes | `hooks.rs`, 213 lines, moves into `verbatim-event-record` (the `hooks.rs` row above). |
| `verbatim_agent::protocol` for `--steps` with `--agent` (`steps.rs` 11) | `verbatim-agent`, which is kept (`docs/roadmap/skeleton.md`, "Kept after a check", Dickson, 2026-12-03) and depends on no part of the old app (its manifest names `verbatim-control`, `verbatim-input` and `verbatim-process` only) | Nothing: `--steps` and `--agent` stay as they are, on the agent. Recommended over moving them to Verbatim's control plane, since the control plane is Verbatim's and needs Verbatim running, which is what this tool exists to avoid. |
| `verbatim_control::protocol` and `send_keys` (`steps.rs` 14 and 15, `stop_key.rs` 4) | `verbatim-control`, which is kept | Nothing. |

### `cargo xtask scenario nvda` and the end-to-end harness's recording parts

| Input or output | Relied on by | Maps to |
| --- | --- | --- |
| Builds `verbatim-capture`; four runs, `alone-1`, `1`, `alone-2`, `2`; `VERBATIM_E2E_NVDA_RUN`, `VERBATIM_E2E_RECORDER_COMMIT` | the reference runs | One NVDA run, alone, with no recorder: `nvda.txt` only. The two variables go; `RUNS` becomes one run. |
| `keep`, `check_undisturbed` (NVDA's speech beside the recorder against alone) | the reference's honesty | Not needed: nothing runs beside NVDA. |
| The Notepad liveness check before each run | Notepad fixtures | Kept. |
| `nvda_capture.rs`: NVDA's plugin, its speech log and handled reports | the reference's speech and step ends | Kept. Its world lines (`Act`, `Say`, `Speech`) go. |
| `recorder.rs`: the recorder child, its `Clock` | NVDA's runs | Deleted. |
| `verbatim-scenario`'s `WORLDS` (`world-1.jsonl`, `world-2.jsonl`) and its check that a world's step lines match the scenario | the files' checks | One `recording.jsonl` (the name: Dickson, 2026-12-09), its markers checked against the scenario's steps the same way through the new loader. |
| `verbatim-scenario`'s `scenario.rs` use of `format::Part` and `WorldTime` | step markers | The markers' types move into `verbatim-recording`. |
| `nvda.txt`'s two-run layout, `speech::Both` (`crates/verbatim-scenario/src/speech.rs` 77 to 100), read by `check_differs` (`files.rs` 249) and `accept::review` (`accept.rs` 24) | the files' checks, accept | One run's speech per step; `Both` becomes the one run's lines, and each reader of it changes with it. |
| `cargo xtask scenario accept` writes the snapshot from the last live run's `said.txt` (`xtask/src/scenario.rs` `accept`) | snapshots | From the replay over the committed recording, as scenarios.md plans ("Until it takes its speech from the replay"). |
| `xtask/src/shapes.rs` 42, `CAPTURE_CRATE`, exempting `verbatim-capture`'s raw reads | the shapes check | Removed with the crate; the raw half of the Windows platform (section 3.1) is the exemption's new subject if the shapes check still runs then. |
| `xtask/src/shared_state.rs` 43, `verbatim-event-record` in its list; `xtask/src/main.rs` 231 to 241, `LINUX_CRATES` naming `verbatim-world` | the shared-state and Linux checks | `verbatim-event-record`'s entry stays, since the tool is kept; `verbatim-world` leaves `LINUX_CRATES` with its crate; `verbatim-recording` is in it already, and `verbatim-rops-logic` joins it. |
| `verbatim-uia-rops`' `Builder`, `operation::Value` and its result types, used by its own other modules (`batch/`, `caret.rs`, `focus.rs`, `focus_states.rs`, `dialog.rs`, `navigate.rs`, `path.rs`, `text.rs`, `watch.rs`, `terminal_colours.rs`) and by `verbatim-reader-windows`, `verbatim-api-matrix`, `verbatim-text`, `verbatim-uia`, and the old app's `verbatim-outpost`, `verbatim-listener` and mockapp | every program built today | The moved types are generic over the element and range types; `verbatim-uia-rops` re-exports them instantiated with UI Automation's, under today's names, so its other modules and every user build unchanged but for their imports, counted in the touched estimate (section 11). The modules only the old app uses stay in `verbatim-uia-rops` and go with the old app. |
| Documents that name the deleted crates and files: `books/dev/src/reference/uia-bugs.md` 575, `books/dev/src/explanation/architecture.md` 28, `books/dev/src/how-to/setup.md` 303, `books/dev/src/reference/test-coverage.md` 205, `docs/design/failed-calls.md` 154 and 331, `docs/design/classic-edit.md` 212 to 215 and 457 to 460, `docs/design/lints-and-unsafe.md` 67, the crate guides of `verbatim-world`, `verbatim-capture` and `verbatim-scenario-replay` with `books/dev/src/SUMMARY.md` and the crates' index, `docs/porting/verification.md`, `docs/design/rewrite/design.md` ("The replayed Windows", "Verbatim over a world", "Sizes") and `scenarios.md`, and the evidence of NVDA beside the recorder, which only the deleted two-run layout cited | their readers | Rewritten by the build to the recording and its replay; the guides of deleted crates and the experiment's files are deleted with them, once no standing decision cites the experiment. |

### The video with speech, which moves into the recording

Dickson ruled (2026-12-09) that the harness's screen capture and its joining of Verbatim's audio move into Verbatim's recording, as its `video` level, replacing his ruling that recording with audio is dropped. Found from the entry points: `Scenario::start` (`crates/verbatim-e2e/src/scenario.rs` 722 onward, `Recording` at 845), which starts `Recording` before Verbatim and sets the audio variable; `verbatim_artifacts` (`crates/verbatim-e2e/src/registry.rs` 1031), which finishes it; `Recording::start`, `stop`, `finish`, `mux`, `check` and `verify` (`crates/verbatim-e2e/src/recording.rs`); the agent's `capture-desktop` mode (`crates/verbatim-agent/src/main.rs` 70 to 100, `capture.rs`) and the `AGENT_SELF` command that launches it (`protocol.rs` 124 to 127, `server.rs` 535); the readers of `VERBATIM_RECORD_AUDIO` (`crates/verbatim-app/src/main.rs` 598 and 735 to 737; `crates/verbatim-core-shell/src/harness.rs` 17 and 92 to 100, `main.rs` 189, `speech.rs` 188 to 191) and the mixer's `WavRecorder`; `xtask demo` (`xtask/src/demo.rs` 145 to 170) and the measure set's runner (`xtask/src/perf.rs` 119); CI's ffmpeg step and per-scenario artifacts (`.github/workflows/ci.yml` 348 to 381 and 559 to 567); and the documents that describe them. Each row holds for a run on the rewrite, from the writers' build (Dickson, 2026-12-10); a run on the old app keeps today's capture, its variables and `focus.txt` until the old app's deletion removes them (Claude, 2026-12-10).

| Input or output today | What relies on it | Maps to |
| --- | --- | --- |
| `Recording::start`: empties the sound file's `.start` file, deletes an earlier video, launches `verbatim-agent capture-desktop --framerate <n> --ffmpeg <path> -- <capture_args>` through the agent, and returns once ffmpeg's output file exists, at most 30 s (`FIRST_FRAME_TIMEOUT`), reading the first frame's wall-clock time from ffmpeg's `start:` log line | `Scenario::launch`, which launches Verbatim only after it, so the video shows Verbatim start | The recording process (sections 7.3 and 7.5): the guardian starts it before Core's first generation, and starts Core only once it is ready, its first frame in ffmpeg, at most 30 s, which the guardian waits for at most 35 s. The first frame's time is read on the shared clock by the capture itself, the video start, and not parsed from ffmpeg's log. The harness's `READY_TIMEOUT` (`crates/verbatim-e2e/src/scenario.rs` 151, 30 s), which bounds Verbatim's start, grows by the guardian's 35 s for a recorded run, to 65 s. |
| The agent's DXGI Desktop Duplication into raw frames, one per interval on the agent's `Pacer`, the newest presented or the last again, duplicating again when access is lost; not `gdigrab`, whose blit waits on the compositor | the recording above; `AGENT_SELF` exists only for it | Moves into the recording process's crate, `verbatim-recorder`, run on a thread of the recording process's own (section 7.5); its frames are paced on the shared clock in microseconds (section 7.5), so the agent's millisecond `Pacer` stays in the agent, which uses it for typing and its load (`crates/verbatim-agent/src/typing.rs` 88, `runner_load.rs` 42, `server.rs` 957). The duplication's code moves into a module of `verbatim-recorder`, its one home, which the agent's `capture-desktop` mode uses while the old app's runs need it; the mode and `AGENT_SELF` are deleted with the old app (Claude, 2026-12-10). `launch_minimized_with_stdin` and `write_stdin` stay, since scenarios use them (`scenario.rs` 1646 and 1681, `scenarios/measure.rs` 530 and others); `launch_with_stdin`, whose one user is the harness's capture (`recording.rs` 171), goes with it. |
| `capture_args`: libx264 `ultrafast` and `zerolatency`, CRF 28 (0 for a demo), even dimensions, a keyframe a second, fragmented MP4; 15 frames a second (30 for a demo); `-use_wallclock_as_timestamps` with `passthrough`, so a loaded machine keeps real time | the video's quality, and its survival of a killed ffmpeg | The same encoder arguments, but frames given at a constant rate whose slots are on the shared clock, in place of ffmpeg's reading time (section 7.5). |
| `Recording::stop`: `q` on the capture's standard input, 15 s to exit (`STOP_TIMEOUT`), then killed with 10 s to exit (`EXIT_TIMEOUT`), a kill failing the scenario | a whole last fragment | The recording process closes ffmpeg's input at its finalizing and waits for its exit, however long it takes (Dickson, 2026-12-11); a failed wait is written as the video's end (section 7.5), and the harness fails the scenario on it. |
| `finish`: reads the `.start` file, takes the audio's offset from the two start times, muxes (`mux_args`: `-itsoffset` or `-ss`, AAC at 128 kb/s, the video copied, or encoded again with the slow preset for a demo, `+faststart`; at most 120 s, 15 minutes for a demo), and copies the result to `target/e2e-artifacts/<scenario>/<scenario>.mp4` with ffmpeg's three logs beside it | `verbatim_artifacts`; `xtask demo`, which takes that file; CI's per-scenario artifact | The recording process joins the video with every Core generation's sound file at its finalizing, after it has finalized the logs, copying the video and encoding the audio within the same 120 s, into `video.mp4` in the recording's folder, its logs beside it (section 7.5). The harness copies the whole folder to `target/e2e-artifacts/<scenario>/recording/`. |
| `check` and `verify`: decode the result, list its frames, and fail on a logged error, a corrupt packet, a frame ffmpeg encoded that the file lacks, or a video that ends before the scenario's body did | every scenario's failure on a bad video | Kept in the harness, which alone knows when the body ended, over the folder's `video.mp4`, and `video.jsonl` (section 7.5) in place of ffmpeg's capture log. The body's end is taken today in Unix milliseconds (`crates/verbatim-e2e/src/registry.rs` 831), against ffmpeg's wall-clock start; it is read instead as the raw performance counter, as the runner's markers are (section 6.3), and put on the shared clock by the header's offset and frequency, so it is compared with the video on one clock. |
| `VERBATIM_E2E_RECORD`, on unless `0` or `false` | `xtask/src/perf.rs` 119 sets `0`, so the measure set's figures carry no capture | Kept as the harness's choice of level: unset or `video` gives `--record video`, `detailed` gives `--record detailed`, and `off` gives no `--record`, which only the measure set uses until the recording's own cost is measured (section 8.3) (Claude, 2026-12-09). The measure set ran with the tap writing `verbatim-audio.wav` on every run, since the harness set `VERBATIM_RECORD_AUDIO` always; at `off` no tap runs, so its figures move by the tap's cost, and the measurement taken at the change is the new baseline. `docs/design/logging-latency.md` 35, which lists `VERBATIM_E2E_RECORD` as unchanged, names its values. Any other value fails the run. |
| `VERBATIM_E2E_FFMPEG`, the ffmpeg on the agent's machine, `ffmpeg` on its `PATH` when unset | `Recording::start` and the mux | Removed: the recording process runs `ffmpeg.exe` found on its `PATH`, which CI's step already extends (`ci.yml` 380), so there is one way to name it. A `video` level whose ffmpeg cannot be started is section 7.5's failure. |
| `VERBATIM_E2E_RECORD_QUALITY=demo`: 30 frames a second captured losslessly, encoded again with the slow preset | `xtask demo` | Removed: demo quality is dropped, and demonstrations use the same live encoding as every run (Dickson, 2026-12-09). |
| `VERBATIM_RECORD_AUDIO=<file.wav>`, set on every run, recorded or not; the mixer's tap (`WavRecorder`) and its `.start` file in Unix milliseconds | the mux's offset; the copied `verbatim-audio.wav` artifact (`scenario.rs` 76 and 3202); decision D16 (`books/dev/src/explanation/architecture.md` 317); the speech reducer's design (`docs/design/speech-reducer.md` 342); the skeleton's item on the harness's variables (`docs/roadmap/skeleton.md` 70) | Replaced by the level: at `video`, Core's speech side starts the tap into a sound file in the recording's folder and writes its start on the shared clock in its log (section 3.6), with no variable and no `.start` file. D16 stands, its tap now started by the level; the skeleton's item loses `VERBATIM_RECORD_AUDIO`, and the speech reducer's row points here. At `detailed`, and with no `--record`, no tap runs and no sound file is made, so the harness's copy of `verbatim-audio.wav` (`scenario.rs` 3202) goes at every level, the `video` level's files coming with the folder; the levels differ by the tap's work, which section 8.3 measures. `WavRecorder::create` takes the start and the device's format, so the mixer's test that makes one (`crates/verbatim-audio/tests/mixer.rs` 1650) changes with it. |
| Compare mode records no video (`scenario.rs` 829) | NVDA's reference runs | Unchanged: no Verbatim runs there. |
| `replace_verbatim`'s second start (`scenario.rs` 2600 to 2638, `scenarios/verbatim_lifecycle.rs` 29): the same image and environment, a new ready event, then 30 s for the first's exit, then `children_shut_down_cleanly`'s wait for the first's job to empty (2502) | `verbatim_lifecycle`'s check that a second Verbatim replaces the first and says the start's speech | The second launch names its own empty folder, `<run directory>\recording-2`, which its folder check accepts before it asks the first to replace itself (section 3.10). The first guardian exits as today; its recording process finishes the first folder while the second runs, in its own folder (section 7.3). The harness waits for the first Verbatim within 30 s, as today, then for the first folder's `recorder.jsonl` within the wait derived from the run's length (section 7.5, "The harness's waits"), and only then for the first's job to empty, since the first's recording process is in that job (the next row). |
| `AgentClient::launch_verbatim` sends no arguments (`crates/verbatim-e2e/src/agent_client.rs` 328) | every launch of Verbatim by the harness | Gains the launch's arguments: `--record` and `--record-folder`, beside `--judge-steps` (guardian.md 235). |
| The agent's launch job (`crates/verbatim-agent/src/process.rs` 600 to 623): every process a launch starts is in one job with `KILL_ON_JOB_CLOSE` and no breakaway, which `KillProcess` on the launch's pid ends whole (`process.rs` 712 to 727) and whose emptying the harness waits for | `children_shut_down_cleanly`'s `wait_for_job_empty` within `JOB_EMPTY_TIMEOUT`, 15 s (`scenario.rs` 161 and 2895), after a quit (`registry.rs` 1007) and after a replacement (`scenario.rs` 2638); `end_by_pid`'s end of every Verbatim at cleanup (`scenario.rs` 2681 to 2700); `end_launched` at a run's start and in the sweep of leftovers (`scenario.rs` 740 and 3958) | The recording process runs in the launcher's job, since the guardian starts it with no job and the agent's job allows no breakaway (section 7.3). So the harness waits for the folder's `recorder.jsonl`, within the wait derived from the run's length (section 7.5), after Verbatim's exit and before the job-empty check, so that check still finds every process exited, the recording process among them, its image not one `children_shut_down_cleanly` judges. `end_by_pid` ends the guardian's process alone first, by a new mode of the agent's `KillProcess` that ends the named process and not its launch's job, so its generation dies with its kill-on-close job (guardian.md 5) and the recording process sees its end; it then waits for `recorder.jsonl` within the same wait, and only then ends the job and waits for it to empty, as today. `end_launched` ends only an earlier run's leftovers, whose folder the new run empties before its own launch (section 7.5, "Where the files go"), so a recording process it ends leaves nothing a run reads. |
| CI installs a pinned ffmpeg and puts it on `PATH`; one artifact per scenario holding its directory, the video included | CI's videos | Unchanged; the scenario's directory now holds the recording's folder. |
| `xtask demo`: runs a scenario with recording on at demo quality and copies `<scenario>.mp4` into `videos/tests` or `videos/demos` | the repository's `videos` folder | Kept as the one way a video enters the repository: it runs the scenario at `video`, as every run, and copies `recording/video.mp4` from the scenario's artifacts (section 7.5). |
| Documents: `books/dev/src/how-to/e2e.md` (its variables, and "Hearing and recording a run"), `videos/readme.md`, the crate guides of `verbatim-e2e`, `verbatim-agent`, `verbatim-audio` (`WavRecorder`'s `.start` file) and `verbatim-app`, `docs/design/protocol.md` 91, and `docs/design/guardian.md`: section 1's processes, images and dependencies (the recording process, and `verbatim-recording` for the guardian's log), 2.5's "There is no announcement of the restart" and 10's budget (the announcement, not counted in the budget, section 7.6), 3.3's "So every old process is gone before the new Core starts: the name frees only at the old guardian's end" (line 123), which the recording process, outliving the guardian, makes true of the generation's processes only, 8's phases (the wait for the recording process before the first Core, section 7.3), 11's staged images, and 5's own wait handles (section 7.5) | their readers | Rewritten by the build to the levels, the recording process and the announcement. |

NVDA's reference run makes no video, as today.

## 2. What the replaced design did, and what changes

- Speech: every start of a recorded run, restarts included, gains the announcement of section 7.6 (Dickson, 2026-12-09); a run with recording off is unchanged. Otherwise the recording observes: its one input to a reducer is the announcement's words, in Core's start, recorded as every input is (section 3.5), and no reducer reads the recorder.
- Threads: section 3.9 lists each thread that gains work.
- Size: section 11.

## 3. What is recorded, at which layer, and why

The rule: every value that enters Verbatim's code from outside it is recorded where it enters, raw, before any of Verbatim's code decides anything about it; and every hand-off between Verbatim's threads and processes is recorded once, so that the order in which each reducer took its inputs is known. Reason: a reducer is deterministic given its inputs in order, so these two together replay every reducer exactly, and the raw form lets the replay run the parse.

### 3.1 Calls into Windows and applications, below the parse

Each method of the Windows `Platform` (`crates/verbatim-live/src/reader/platform.rs`) makes its calls and parses their answers. After the failed calls build (`failed-calls.md`, section 3, "The one decode"), a failure is decoded by one function, `failure(gone, error)`, in that file: `Refused` when the code is `E_ABORT` and `verbatim_win32::calls::abandoned()` says the thread's gate is dead; `Gone` when the API's own predicate says so, `verbatim_uia::element_is_gone` for a UI Automation call and `verbatim_ia2::is_gone` for an MSAA one, so that MSAA's `RPC_S_SERVER_UNAVAILABLE` is a failure and not gone, as failed-calls.md keeps it ("The codes"); otherwise `Failed(AppFailure::of_code(code))`. A success is parsed too: a `VARIANT` into `Value` (`value_of`), Windows' 0 into `None` (`handle`). The runtime id is a call of its own, `Platform::runtime_id`, outside `cached`, since UI Automation answers it live (`GetRuntimeId`) and `cached` answers only from the cache (failed-calls.md, section 5, the amendment of 2026-12-10).

**What the writers' build records.** Every call into Windows or an application is made through `Recorder::call` where it is made: in the Windows platform, and in the libraries it calls (`verbatim-uia`, `verbatim-ia2`, `verbatim-win32`) at their COM or Win32 call. Each call writes two lines: `call` before it, with its thread, its kind and its raw arguments, and `answer` after, naming the `call` line, with its raw answer, at its end time. Reason for two: a call that hangs or crashes leaves its `call` line with no `answer`, which names the stuck thread and the object it was in. The raw answer:

- A success as `Raw`: a `VARIANT` as `RawAnswer`, its `vt` and payload, every type kept, `VT_EMPTY` and UI Automation's not-supported value apart; a Win32 return and `GetLastError` as numbers; an object by its recording id; the runtime id, its own call, as its array of numbers.
- A failure as `Raw::Hresult(code)` (`crates/verbatim-windows-calls/src/raw.rs` 36), whatever the decode makes of it, so a `Gone`, which keeps no code past the decode, keeps it in the recording. The world server's `Recorded::Failed(i32)` goes with `verbatim-world` in the replay build.
- The gate's reading. `failure` reads `calls::abandoned()` once, on the calling thread, for a code that is `E_ABORT`, as failed-calls.md builds it. In the writers' build that read is made through `Recorder::call` as a call of its own, `gate`, whose answer is `Raw::Bool`, so the value recorded is the value the decode decides on, and a replay tells `Refused` from an application's `Failed(Code(E_ABORT))`. The path from the COM call up to `failure` does not change: `verbatim-uia` and `verbatim-ia2` return the `windows::core::Error` as they do today, so the old app's readers, which share those libraries and never call `failure`, see no change, and `failure`'s signature stays `failure(gone, error)`. Reading the gate after the library has returned decides as a read at the call would: a gate never comes back once dead, and a worker abandoned during the call has its answer dropped either way (failed-calls.md, Order). Reason: the gate is a fact of Verbatim's worker that the decode reads, so it is an input, recorded raw where it is read, as a clock read is.

The arguments and the answer are encoded only when the process records (`recorder.rs` 387 to 409), so a run with recording off pays nothing but the closure.

**What the replay build adds: the split.** Each method becomes two halves:

- A raw half, Windows-only, which makes the calls the writers' build already records and decides nothing.
- A parse half, platform-neutral, in `verbatim-reader-rules-rewrite`'s new `answers` module: `RawAnswer` into `Value` (today `value_of`, `crates/verbatim-live/src/reader/platform.rs` 1472, and `new_value` for a property change's new value), a failure's code and gate reading into `CallError` by `failure`'s rule (`platform.rs` 1434), 0 into `None`, and the facts `window`, `program` and `provider` composed from several raw answers. The gone predicates stay per API: each moves into `answers` as a function of a plain code, `uia_gone` and `msaa_gone`, each with its own codes, and `verbatim_uia::element_is_gone` and `verbatim_ia2::is_gone` become calls of them, so one function per API decides for live code and replay alike. (`RawAnswer` is named so beside the existing `execute::Raw`.)

The replay platform reads the raw answer and calls the same parse. The `Platform` trait does not change. A call is matched by its line's `kind`, the name the call site gives it (such as `msaa child`, `msaa navigate` or `gate`), and its raw arguments; a `call` line holds no job, since the job a call belongs to is the one its thread last took, by its `take` line.

The callbacks are split the same way. A UI Automation handler's `callback` line (section 3.2) is written in `verbatim-uia`'s handler (`com.rs`, `record_arrival`) as the event arrives, before `heard_uia` (`crates/verbatim-live/src/reader/events.rs`) builds what was heard with the shared builders, `uia_heard` and `win_heard` (`verbatim-reader-rules-rewrite`'s `event`), which are platform-neutral already. The replay delivers each line to those builders over `ReplayPlatform`: the sender as the line's recording id, the new value through `answers`' parse of the line's raw value, and what the handler builds for (the listener's desktop or an outpost's follow under its request) by the registration the line names (section 4.2). The live handler hands the sender's id to the element it wraps through a thread-local, `verbatim_uia::delivered_sender()`, which is Windows code the replay does not run; its replacement by an argument of the callback is the skeleton's item for after the old crates' deletion.

Objects (elements, ranges, MSAA objects, text patterns) are named by a recording id, `o<thread>.<n>`, given by the thread that received the object from a call, from its own counter, so no id is shared between threads. `<thread>` is the process's own number for the thread, given in its `thread` line in the order threads first record, never Windows' thread id, which Windows reuses. Ids are minted only while the process records (`Recorder::mint`, `crates/verbatim-recording/src/recorder.rs` 413), which is before any object is received, since the recorder starts before any thread that calls (section 3.10). The Windows `Element` and `Object` carry their id. Each release of an object's reference (a `Drop` of the wrapper, on whatever thread) writes a `release` line with its thread. Reason: a release on a thread that must not block is the commonest COM threading defect here (`UnopenedElement`, `stray`), and the line shows it.

Remote programs (`run_segment`): only running a program needs Windows. Cutting a segment into programs and calls (`next` and the shape cache, `RemoteCache`, in `crates/verbatim-reader-rules-rewrite/src/programs/mod.rs`), building each program (`verbatim-uia-rops`' `builder.rs`, `opcode.rs`, `instruction.rs`), and decoding its results (`Outcome` and its typed reads in `operation.rs`, `programs/read.rs`, and `answer` in `programs/mod.rs`) are transforms of data. Windows types enter them only as imported elements and ranges (`Builder::import_element`, `import_text_range`), the result values' objects (`Value::Element` and `Value::TextRange`, and `Value::Other` for an object of any other interface), and `windows::core::GUID`. So they are split as the other calls are:

- A program run is recorded as one `call`: the program's bytes (`Operation::bytecode`, which `Execute` takes), its imports by recording id, and an `answer` (`Operation::raw_answer`) that is a list of the operation's status, its extended error and each requested operand raw; or, where Verbatim's own checks stopped the run before Windows did, `unsupported` with the opcode or `missing result` with the operand; or the `HRESULT` of a call that failed. A requested operand is read raw a second time from the same result while the process records (`raw_inspectable`), so the typed reads give the live run the same answers and a run with recording off reads each once: its `PropertyType` and payload, read only by the getter of its own type; a vector of these; an element or a range by recording id; a failed read of an object's type or size as its `HRESULT`; and an object of any other interface as `Raw::Unrecognized`, never as a null.
- They move to a platform-neutral crate, `verbatim-rops-logic` in the GPL logic tier, generic over the platform's element and range types, with a GUID of its own. Only `Operation::execute` and the raw read of each requested operand stay in `verbatim-uia-rops`, the raw half. Strings are kept as UTF-16 code units, so an unpaired surrogate survives. The typed reads, today `Read::read`, `StrRead::of` and `Value::from_inspectable` through `IPropertyValue`'s typed getters, move into the neutral decoder as functions of that raw operand, and the live run decodes through the same decoder, so one rule decides both: `Raw::Unrecognized` decodes as `Value::Other`, which today holds the object and in the decoder holds nothing, since every read takes it as no value, and an operand's `HRESULT` decodes as the typed read's failure today, `Error::ResultType`. Where `IPropertyValue`'s getters convert between numeric types today (a `GetInt32` of a stored `UInt32`, for instance), the decoder states the conversion from Microsoft's documentation of `IPropertyValue` and the contract suite checks it against the real getters, so the move changes no answer.
- The replay runs the current cutting and building; a program whose bytes and imports equal a recorded program's at the same epoch takes that program's raw results, which the current decoder decodes into step outcomes; a segment the current cutting runs by calls is matched call by call (section 5). A program built otherwise is a miss, since the application ran the recorded one.
- So a defect in cutting, building, the shape cache or decoding reproduces from a recording.
- Cutting also makes one Win32 call: `RemoteCache::is_classic` asks `verbatim_win32::window::window_thread` for the window's owning thread (`programs/mod.rs`, `owning_thread`), unrecorded today, which becomes a recorded platform call, `Platform::window_thread`. `RemoteCache` itself, the shape cache and the `classic` map that sends a window's segments to calls, is the worker's own state: the replay rebuilds it as the live run built it, from the recorded failures and answers that filled it, since the replay re-runs the same code on the same answers from the worker's start. Windows types reach cutting in more places than the imports: `next`, `plan_and_run` and `answer` take the concrete `WinPlatform` and call `uia_element` on it. The `Programs` trait there today (`platform.rs` 43) chooses how a `WinPlatform` runs a segment, by calls only or by programs; it does not abstract the platform. So the move needs a trait of the platform's program calls (import an element or range, run a program, `window_thread`), which `WinPlatform` and `ReplayPlatform` implement.
- Cost: about 6,040 lines move (`builder.rs`, `opcode.rs` and `instruction.rs` of `verbatim-uia-rops`, the result types of `operation.rs`, and `programs/`'s `mod.rs`, `emit.rs`, `shape.rs`, `read.rs` and `table.rs`); the changes are the trait, the type parameters for elements and ranges, the GUID, the raw operand read and the typed reads moved, estimated at 600 lines touched and 250 added. The contract suite still checks the programs against the real core.
- Recommended, and the design proceeds on it. It keeps Dickson's ruling that the replay runs remote programs by the ordinary-call path (design.md "Remote operations in the replay", 2026-11-28) wherever the current code cuts a segment into calls, and departs from it only for a program the live run executed, whose reads made no calls to record.

**What the replay build adds: the shells' split.** A process's shell turns what its threads hand it into its reducer's inputs, and its reducer's effects into calls, and both carry rules: Core's shell answers `Effect::Open` with `Opened` or `Unopened` from `open_run`, a launch whose pipe cannot join Core's port with `Launched`, then `PipeEnded` at the take of the `Unjoined` item Core's thread posts itself (`crates/verbatim-core-shell/src/shell.rs`, `launched`), a close whose exit cannot be awaited with `Exited(EndedByCore)` at the take of its `Unwaited` item (`close_pipe`), and `Effect::Check` and `Effect::Work` with the `Windows` trait's reads (`crates/verbatim-core-shell/src/windows.rs`), each composed of several Win32 calls (`in_use` reads the window in front, the hung window a ghost stands for, its root owner and its thread). A reader's shell decides when its root's due has passed and steps it (`crates/verbatim-live/src/reader/shell.rs`, `turn`, `step`, `due_if_passed`). So each shell is split as `Platform` is, so that one copy of each rule runs live and in the replay:

- A neutral half: Core's `serve`, `steps`, `apply` and `take` (`crates/verbatim-core-shell/src/lib.rs` and `shell.rs`) with the `Windows` trait's composition, in a new crate of the GPL logic tier, `verbatim-core-shell-logic`, generic over a trait of the shell's raw calls; and a reader's `turn`, `step` and `due_if_passed` in `verbatim-reader-rules-rewrite`, generic over a trait of its port's waits. Each decides from what the raw calls answered.
- A raw half, Windows-only, which makes each call and decides nothing, each recorded where it is made, raw, below the parse, as a `Platform` call is: each Win32 call the `Windows` trait's reads make (`verbatim_win32::window`'s reads), `open_run`'s open of a program, and the reading of a child's exit code (`Windows::exit_code`). The port's association of a pipe and the start of an exit's wait are the reducer's effects, and their failures reach Core's thread as the stamped items above.
- The replay implements both traits from the recording, so the replay keeps no stand-in for a shell.

The acts the matrix lists (`SendInput` of a held stroke or a chord, the clipboard, opening a file, folder or address, moving the mouse) are not built in the rewrite's shell (`not_built`, `shell.rs`); each is a raw call of the same trait, recorded where it is made, in the build that adds it.

Reads of the system made outside `Platform`: the settings file as loaded, the locale and keyboard layout, the display's DPI. Each is recorded as a `call` of its process where its code reads it, raw. A reader's `Platform::now` and Core's clock reads are recorded as `clock` lines, since a reducer's time is an input: the exact replay answers them with the recorded times, and the test replay with its own clock (section 4.2), never by matching.

### 3.2 Events and callbacks on other threads

- A UI Automation handler's invocation, on UI Automation's callback thread: a `callback` line of kind `uia <event>`, its time the arrival, its arguments the registration's id, the event's id (the property's for a property change, the change's type for a structure change, 0 for a focus), the sender's recording id, or null where UI Automation passed none, and a changed property's new value raw. A sender the callback never wrapped is released as the handler ends, so every object a callback names has its `release`. An event UI Automation passed no sender for is dropped as it arrives (`verbatim-uia`'s `log_no_sender`, from `focus.rs` and `subscribe.rs`); the replay build moves that rule into the neutral delivery of a `callback` line, which the live handler calls, so a line with a null sender is dropped by the one rule. The callback's reads of the sender's cache through the shared builders are `call` lines on that thread.
- A WinEvent, on the reader's hook thread: a `callback` line of kind `win_event` with its raw arguments (the hook that heard it, the event, window, object id, child id, thread and Windows' time), its time the arrival. The hook's filter's reads before it posts (the desktop window, the window in front, a window's class) are `call` lines on that thread. The filter itself, `wanted_kind`, `shown_in_front` and `object_of` (`crates/verbatim-ia2/src/hook.rs` 806 to 880), with `tell_kind` (756) and `heard_win`'s glue (`crates/verbatim-live/src/reader/events.rs` 587), is Windows code that decides, so the replay build moves it into `verbatim-reader-rules-rewrite`'s `event` beside `win_heard`, its reads through the `Windows` trait, about 150 lines moved; the hook thread calls it there, so one copy decides live and in the replay.
- A registration made or removed on the registration thread (`verbatim_uia::Registration`): a `call` line of its kind (such as `uia add event handler group` or `uia add focus changed event handler`) with the registration's id, which `verbatim-uia` mints from one counter per process, and the element's runtime id, and its raw outcome, written by the registration thread as it makes or removes it, under its process's lock like any other call. Reason: the replay delivers a recorded event only where the current code registered for it (section 4.2).
- A child's exit (Core's shell's `ExitWait` callback): a stamped `Exited` item to Core's thread, which reads the code through its recorded process calls (`Windows::exit_code`): the child opened by its id, its creation time read, then its code. Those calls' lines are the one record of the code, which finalizing keys by the child's id and creation time (section 7.3); Core writes no `exit` line (Claude, 2026-12-11).

### 3.3 Hand-offs between threads and processes

- In-process: each channel item that crosses threads to code the replay runs (a callback's post to its reducer, a job given to a worker, a worker's completion, a registration thread's answer, the shell I/O thread's decoded message, a launch thread's answer, the GUI's posts, the speech side's inputs and reports) is made as `Stamped<T> { stamp, item }`. The stamp is the process's line number of a `send` line the sender writes, holding the item's content. The receiver writes a `take` line naming the stamp when its reducer takes the item. Reason: the content is written once, and every reducer's take order is in the recording. `Stamped`'s constructor writes the `send` line, so an item cannot cross unrecorded. With recording off the stamp is `Stamp::Off`, and no line is written. A line stamp is `Stamp::Line(n)`, the number of the `send` line in its process's log. Recording is fixed at a process's start and never switched on again (section 3.11), so the recorder's life is `Off`, `Recording` or `Stopped(why)`, `Stopped` is never left, and a number names one line for the process's life. Once the recorder has stopped, a `take` writes nothing.
- Channels into threads whose work no replay runs carry no stamp: the log writer's lines (logging-latency.md 3.4), the segment thread's work (section 8.2), and the recording process's channels between its own threads. None of their items is an input of a reducer, a worker or the speech side.
- Core's launch threads: each `verbatim-launch-<n>` thread answers its launch on Core's inbox (`crates/verbatim-core-shell/src/launch.rs` 75 to 113) through `Recorder::send`, as a recording thread whose first line is its `thread` line. A launch whose thread could not start, or whose reply is dropped, is answered `LaunchFailed` by the reply's drop, on the dropping thread, which sends that answer stamped the same way, so the launch's one answer path is recorded on every path.
- Core's shell I/O thread hands Core's thread a pipe's end (`Arrived::Ended`, `crates/verbatim-process/src/link.rs`, where a pipe cannot join the port or start reading, or ends) and a frame it could not decode (`Arrived::Undecoded`) with no line of their own today: the end writes none, and the undecoded frame its `receive` with no `take`. The replay build stamps both, an end by a `send` line and an undecoded frame by its `receive` line, and Core's thread writes their `take`, so every input of Core's is in its log.
- The two threads that may take no lock, the keyboard hook's and the audio thread, send as before, and their items carry a number of their own instead: the hook's key number (`KeySeq`, which it already mints) with the item's place among that key's posts, and the audio thread's pass number. The receiver writes the item's whole content in its `take` line. This covers every post of the hook: to Core's ring (`RingPoster<FromHook>`) and to the speech queue's port, its cuts and pauses (`SpeechPost`, `crates/verbatim-input-windows/src/ports.rs` 164, 285 to 330), which the speech side records as it takes them, so the speech side's input order is whole.
- Between processes: the sender writes `send` with the pipe and the message's place on it, before it writes the message to the pipe; the receiver writes `receive` with the pipe, the place and the message's content. The thread that received it, Core's I/O thread or a reader's main thread, hands the decoded message to its reducer as `Stamped` whose stamp is the `receive` line's number, with no `send` line of its own, so the content is written once in the process. Content is written at receipt so that a message sent before its sender began recording is still whole in the receiver's log. The protocol does not change, since each message's place on its pipe already names it (logging-latency.md 152).
- Every thread of a recording process records from its first hand-off: a process learns whether it records from its command line, and starts its recorder before any thread but its log writer and its segment thread, neither of which writes a line or takes a stamped item (section 3.10). An item stamped `Stamp::Off` while its process records could come only from a sender that ran before `Recorder::start`, which that order rules out; its `take`, `Take::Off` (`crates/verbatim-recording-line/src/line.rs` 382), carries the item's content, so the input is whole even then.

### 3.4 Keyboard input

The hook thread (`crates/verbatim-input-windows`) records each key event it receives: the raw `KBDLLHOOKSTRUCT` (virtual key, scan code, flags with the injected and lower-integrity bits, Windows' time, extra information), its arrival time, the key number it minted, the hook's decision (pass, hold, defer, swallow) and the shared facts the decision read, as the hook reads them today: Core's published view of the window in front (`HookForeground`, its integrity among it), the window in front when the decision read it, whether an input method composes, Num Lock's state and the Alt keys' states (`crates/verbatim-input-windows/src/hook.rs` 325 to 348 and 398 to 410). Core's staleness, `CoreTurn` from `reducer_busy` (containment.md 105), is not read by the hook today (`grep -rn reducer_busy crates/verbatim-input-windows` finds nothing); it joins the key's record when containment's build of the hook's staleness read adds it. The hook thread may not log or block (`verbatim-input-windows.md`, "Core's ports"), so with recording on it puts each record in a ring of its own, the same `link` kind as Core's hook ring (`rtrb`'s wait-free push), with no wake of its own. The hook pushes a key's record before it posts anything of the key, and Core's shell drains the records each time it has taken Core's hook ring, which every reported press wakes, before it writes that ring's `take` lines, so a key's line comes before each of its posts' `take`; and once more at Core's end, writing each record without giving it to the reducer; so an ordinary release still wakes no thread, and its record waits for the next wake. Reason for a ring of its own: in Core's hook ring a record could take the place of a real key's post when a stalled Core lets the ring fill; in its own ring a full ring drops the record, never a key, and the count is written as a `gap` in Core's log (`Recorder::lost`, `crates/verbatim-input-windows/src/records.rs`) before the next record. Decision 1.

### 3.5 Core's and the readers' reducers

Every reducer's inputs are already the `take` and `receive` lines above, its time the clock's call lines, and its world inputs the lines of 3.2 and 3.4. Its outputs are the `send` lines of what it hands on. Core's start, the value its shell builds before Core's thread starts, is a hand-off like any other: the shell writes it in a `send` line, the announcement's words among it (section 7.6), and the reducer's first `take` names it. A step a reducer's own timer starts takes no hand-off: Core's `Input::Time`, stepped when its due has passed (`crates/verbatim-core-shell/src/lib.rs`, `serve`), and a reader's `ShellInput::Due`, stepped on the port's timeout or when `due_if_passed` finds it passed. The replay build writes a `due` line on the stepping thread before each, so a due step with no effects is told from a wake that stepped nothing (section 6.2). Nothing more is written for a reducer. This is the trace's content (design.md, "The trace"), and world capture adds the calls and the raw world inputs to it.

### 3.6 Speech and audio

What is recorded, and why each:

- The speech side's inputs, as hand-offs: each `Say`, stop and drop of stale speech from Core, with its words and its key number.
- The synthesizer host's link, recorded by Core's speech side from its own side (Claude, 2026-12-10; section 13, the synthesizer host): each command as `verbatim-synth-hosted` writes it to the host's pipe (`crates/verbatim-synth-hosted/src/lib.rs` 339; the text or marks, the voice, rate, pitch and volume), and each answer as its reading thread reads it: an audio chunk's sample count and format, a mark and its sample offset, the utterance's end, a failure. Each chunk's length and a 64-bit hash; never its audio: the chunks' audio is not recorded at either level (Dickson, 2026-12-09); the video level records what was played, for the video. The host process records nothing, so no message is added to any protocol, and the host's own log stays logging's (logging-latency.md 3.3). Until the product phase the speech side is today's `verbatim-speech` with `verbatim-audio` in Core's process (logging-latency.md, section 6), and the writers' build records there.
- The mixer's device: at each open, the format (rate, channels, sample type), the buffer and period sizes, the share mode; each device event (default device changed, device invalidated, reopen with its outcome).
- Each audio thread pass that wrote frames or found an underrun: its time, the padding it read, the frames it wrote, a hash of the frames, an underrun when the padding read was 0 with sound waiting, and the inputs it decided on that no other line holds: the cancel and pause generations it read (atomic counters, `crates/verbatim-audio/src/mixer/mod.rs` 9 to 11 and 27 to 33), and whether its outbound ring had room. The lane items it drained are not named (Claude, 2026-12-11): a lane's producer, a synthesizing thread, writes no line per block it pushes, since a line per block of audio would take the recorder's lock on the speech path many times an utterance, and the replay does not re-render the mixer (below); the items' content is the synthesizer link's answers, recorded where they are read.
- Each utterance's start, mark reached, end and cut, as the delivery thread reports them.
- At the video level, the tap's sound file (`WavRecorder`, `books/dev/src/reference/crates/verbatim-audio.md` 374 to 389): Core's speech side creates `speech-core-<pid>-<generation>.wav` in the recording's folder as it opens the mixer. Core's shell reads the shared clock as the file is created and hands the reading to `WavRecorder`, which writes it in a chunk of its own, `vbst`, before the audio (section 7.5), so the file names its own start and nothing else holds it. The recorder's own clock, Rust's `Instant` (`crates/verbatim-audio/src/wav.rs` 157), and the shared clock both read `QueryPerformanceCounter` on Windows, so a sample's time is the start plus its offset in the file, with no drift between them. The `.start` file and its Unix milliseconds go. One file per Core generation, since each generation's mixer is new. At the `detailed` level no tap runs.

The audio thread may neither block nor take a lock, and its outbound ring is not to be shared: the mixer's `admits` refuses a `Sound`, `Play` or `Fail` when that ring is full (`mixer/run.rs` 285, 503 to 513), so a pass record there would change what is played. So, with recording on only, the audio thread puts its pass records in a ring of their own, the `rtrb` crate's, already in the workspace, which its delivery thread drains when it wakes for its reports and writes. When that ring is full the pass record is dropped and counted, never a sound; the count is written in the next record that fits, a pass's or the device's `open`, as its `dropped_before` (`crates/verbatim-audio/src/mixer/passes.rs`), with no `gap`, since the passes are numbered and nothing a reducer takes is lost.

Recording the audio against recording what made it: the chunks' audio is not recorded, and the video level's sound file is what the tap heard after the mix, with blocks dropped when its writer falls behind and silence filled from the clock, so it serves the video and not a re-rendering. So the replay shows the recorded passes, their inputs, hashes, underruns and device events; it does not re-render the mixer, which needs every chunk's audio. Recording the chunks would let the replay rerun the mixer, which is platform-neutral and deterministic given its inputs, and check each pass's hash; that build would also name the lane items each pass drained by their producers' stamps (section 3.3). What happens after the device's buffer (the driver, enhancements, a Bluetooth link) is outside Verbatim and is not recorded (section 9).

### 3.7 Extensions

Built with the extensions phase's host (Dickson, 2026-12-10), since the rewrite has none (`crates/verbatim-core-shell/src/main.rs` 182 to 186, "the rewrite has no extension host yet"): the extension line kinds (`guest`, `import`, `limit`, `guest_end`), an extension host's log in its own subfolder, the loader's reading of that subfolder, and the folder grant of decision 7. The writers' build records no extension line. What the host records:

Pure Wasm, in an extension host's lanes:

- Each call into the guest (an export: the call kind, its context, its event), as the host's reducer gives it to a lane: a hand-off.
- Each host import the guest calls, with its arguments, and its answer: a read's answer (itself the answer Core sent, a pipe message), `speak` and the other effects, the clock, random bytes, environment, files in the data folder, an HTTP response with its body, standard output and error, and `cancelled` when the import returned it.
- Each decision of the store's memory limiter (a growth allowed or refused).
- The call's end: its result, a trap with its message, or the end for compute (`OverCompute`) with the epoch count reached.
- Each module the host loads, its bytes a blob in the host's store (section 6.6), so a replay runs the module the run loaded (Dickson, 2026-12-11).

With the imports answered from the recording, and the module the run loaded, the guest is deterministic (NaN canonicalisation is on, design.md "Whole-run checks"), so its replay is exact: it is run again in Wasmtime with each import answered in order. The one point not reproduced is where an epoch interruption stopped a guest: the recording holds the call and the instance's end, and the replay ends the instance at the same import boundary (section 9).

Native code: the synthesizer engines (eSpeak NG, OneCore) and any native part of an extension. What crosses their boundary with Verbatim's code is recorded as calls (the synthesizer host's commands and answers above). What they do inside, their own threads and their own calls into Windows, is not. The replay does not run them; it gives their recorded answers.

### 3.8 Crashes and panics

- One panic hook per process, installed first in its `main` (the readers' `shell::install_panic_hook`, Core's `core_exit::install_panic_hook`, the guardian's and the recording process's own), does three things in order. First, logging's direct line (logging-latency.md 3.5): one blocking write to standard error in the runtime's form, which the harness judges. Second, the recording's `panic` line, through `Recorder::panic` (`crates/verbatim-recording/src/recorder.rs` 555 to 579): the message, location, thread and, but on the keyboard hook's thread, which captures none (containment.md 48), the backtrace. Third, the process's own panic path, unchanged. Reason for the order: the judged line depends on nothing the recorder holds, and the `panic` line is the recording's account, written when it can be.
- The `panic` line takes the recorder's lock with `try_lock`, since the panic may have come from inside an append on this thread; when any thread holds the lock at that moment, the line is not written, and the direct line carries the panic. The keyboard hook's thread and the audio thread write no `panic` line, since they take no lock even to try; their direct line is written as on every thread.
- The recorder's lock is a `std::sync::Mutex` that takes a poisoned lock as it is (`recorder.rs` 194 and 603 to 605), as `CheckedLock` does, so a panic inside an append does not end recording. It is not a `CheckedLock` (containment.md 49), since `verbatim-recording` is a vocabulary crate, forbids unsafe code, and may not depend on `verbatim-win32`, where `CheckedLock` is. The check a `CheckedLock` gives, that no call into an application is made while the lock is held, is kept by the Windows sink: `Segments::append` and `append_last` run only under the recorder's lock, and each holds `verbatim_win32::held_locks::hold` for its span, so a call into an application made inside an append fails the check in debug builds as under a `CheckedLock`. Nothing else runs under the lock but the clock's read and the line's numbering: `Recorder::call` makes its call outside it, between its two lines (`recorder.rs` 387 to 409).
- A native crash writes nothing of its own. Its parent records the child's exit code as a raw world input; the open `call` lines show what each thread was doing.

### 3.9 Where each line is written, and the threads that gain work

| Thread | Lines | Today | Build |
| --- | --- | --- | --- |
| A reader's workers | `call`, `answer`, `release`, `send` of completions | makes the calls | writers' |
| UI Automation's callback threads | `callback` (written at arrival, before the builders filter it), their cache reads, `send` | builds the post | writers' |
| A reader's hook thread (`verbatim-ia2`'s event thread) | WinEvent `callback`, `send` | filters and posts | writers' |
| A reader's registration thread | `call`, `answer`, `release`, `send` of its answers | registers and releases | writers' |
| A reader's main thread | the root's `take`, clock calls and `send`; each pipe message's `send` and `receive`, since it reads and writes the pipes through its completion port, with no pipe thread (`crates/verbatim-live/src/reader/shell.rs` 410 to 427) | steps the root, moves pipe messages | writers' |
| Core's thread | `take`, clock calls, `send`; the hook's key records, drained from their own ring | steps the reducer, takes Core's ring | writers' |
| Core's shell I/O thread, `verbatim-core-io` | `receive`, and `send` on writes | moves pipe messages | writers' |
| Core's launch threads, `verbatim-launch-<n>` | the `send` of their launch's answer (section 3.3) | launch a child | writers' |
| Core's main thread, at Core's start | the `send` of Core's start, the announcement's words among it (section 7.6) | builds Core's start | writers' |
| The speech side's threads and the audio delivery thread | speech and audio lines; the synthesizer link's commands as written and answers as read (section 3.6); the hook's speech posts and the audio thread's pass records, as they take them | report speech | writers' |
| The audio thread | nothing written; with recording on, pushes a pass record into its own ring (section 3.6) | renders | writers' |
| Each recording process's segment thread, `verbatim-segments`, new | none; it serves segment work: makes and maps the next segment and touches each of its pages, and unmaps a retired one (section 8.2) | does not exist | writers' |
| The guardian's main thread | its own log, through its recorder, a copy into memory (section 13, the guardian's log): each generation's start and end, each exit code it learns, the recording process's exit (section 7.3); waits for the recording process's `ready` before Core's first generation, and at each generation's start reads its handle and `video_running` | judges Core, restarts it or exits | writers' |
| The recording process's main thread | `recorder.jsonl`, its own file; each log's `cut` and `end` once its process has ended; `recording.jsonl` when it seals (section 7.3) | waits for the guardian's end, then finalizes, seals and joins | writers' |
| The tap's writer thread in Core, at `video` only | the sound file and its `vbst` start | writes the sound file, as today | writers' |
| The recording process's frame thread, at `video` only | `video.jsonl`, its own file (section 7.5) | copies the screen into ffmpeg's input | writers' |
| An extension host's lanes | guest calls, imports, limiter decisions, ends | run guests | the extensions phase's host |
| The synthesizer host's threads | nothing (section 13, the synthesizer host): Core's speech side records the link | serves the engine | none |

No reducer reads anything the recorder holds.

### 3.10 The trace, the crates, and how each process learns it records

- The trace stays as ruled: an always-on input ring per reducer, bounded at 64 MiB, in a section its parent created, dumped on demand (`DumpRecorder`) and read by the guardian and Core's shell after a death (design.md "The trace"; Dickson, 2026-11-19 and 2026-11-28; containment.md 51). It is its own roadmap item and is not designed here. The one recorder serves both levels: the same appender writes each trace-level line (section 3.5) into the ring always, and, with recording on, writes every line into the recording's log instead, so no line is held in both; `DumpRecorder` and the reading after a death then take the log's last window. Listed for Dickson in section 13, since it changes where the trace's lines go while recording is on.
- Crates and tiers: `verbatim-recording`, a vocabulary crate of original code, holds the line types, `Stamped` and `Stamp`, the `Recorder` neutral code appends through, the loader, finalizing and sealing, and each process's one recorder: `recorder::install`, a `OnceLock` set by the process's start before any thread but its log writer and its segment thread, a second install refused, and `recorder::get`, which every writer reads, so a library's call site records with no handle passed to it. `verbatim-audio`, `verbatim-speech` and the readers' neutral code use only it. The memory mapping is in `verbatim-win32` (`segment`, with its unsafe calls); the Windows sink, `Segments`, and its segment thread are in `verbatim-process`'s `recording` module beside `log`, so `verbatim-process` gains `verbatim-recording`. Built by the replay build: `ReplayPlatform` in `verbatim-reader-rules-rewrite` (GPL logic tier), remote programs' cutting, building and decoding in `verbatim-rops-logic` (GPL logic tier, section 3.1), and the replay in `verbatim-scenario-replay`. Each new crate is classed in `xtask/src/tiers.rs` with its build.
- A user enables recording one way only, on Verbatim's command line (Dickson, 2026-12-09): `--record <level>` and `--record-folder <path>`. The level is `detailed`, the recording, or `video`, the recording with a video of the screen and Verbatim's audio (the names: Claude, 2026-12-09).
  - Every launch parses the two flags once, before anything else, into one value: `Record::Off`, or `Record::On { level: Level, folder: FolderPath }`, where `Level` is `Detailed` or `Video`. It reads its arguments with `std::env::args_os`, so a folder whose name is not valid Unicode is kept whole, and makes a relative folder absolute (`std::path::absolute`, against the launch's working directory) before anything uses it, since Core and the readers are handed the folder and need not share the launch's working directory.
  - Parsing refuses each invalid combination with a message naming the flag, and the launch exits having touched nothing, neither the running Verbatim nor any folder: a flag given twice; `--record` with no value or an unknown level; `--record-folder` without `--record`, or with no value; `--record` without `--record-folder`, since there is no default folder (Dickson, 2026-12-09).
  - The folder is checked before the launch asks a running Verbatim to replace itself (guardian.md 3.3, step 4), so that a refused launch leaves the running one alone: the folder must either not exist, its parent existing, or exist and hold nothing. The check creates nothing, so a launch that is refused, or declined by the running guardian, leaves no folder behind. Once the launch is the guardian (guardian.md 3.3, step 1), it creates the folder, or finds it existing and still empty, and takes it by creating its own log's first segment, `guardian-1.jsonl`, in it with `CREATE_NEW`, making a `Folder`, and starts the recording process with it (section 7.3). If the folder was filled or its parent removed between the check and the take, or `guardian-1.jsonl` cannot be created new, the guardian deletes any `guardian-1.jsonl` it made, so a declined folder is left as found, and starts with recording off, starts no recording process, logs why, and Verbatim makes no announcement, so Verbatim always starts once the running one is replaced and never claims a recording it does not make.
- The guardian alone owns what each Core generation records and says, one type (Claude, 2026-12-10):

```rust
/// What the guardian hands one Core generation, on its command line.
pub enum CoreRecording {
    Off,
    On { folder: Folder, generation: NonZeroU32, recorded: Recorded },
}

/// What a recording generation records and says at its start (section 7.6).
pub enum Recorded {
    /// `--record detailed`, the recording process running: "Recording enabled".
    Detailed,
    /// `--record video`, the recording process and its video running:
    /// "Recording with screen and audio capture enabled".
    Video,
    /// `--record video`, the recording process running and its video not:
    /// "Screen and audio capture failed; recording without video".
    VideoFailed,
    /// Either level, the recording process not running at this generation's start: it failed
    /// to start or has exited, or set no `ready` within its deadline:
    /// "Recording failed to start".
    /// Each process still writes its log, for `--finalize` afterwards.
    RecorderFailed,
}
```

  - The guardian decides it at each generation's start, reading then the recording process's handle and, at `video`, its `video_running` event (section 7.3); it waits for the recording process only before Core's first generation. `generation` is the guardian's count of the Core generations it has started, from 1, the generation every log of that generation names (section 6.1).
  - It hands it on Core's command line, as it hands `--extensions-off` (`crates/verbatim-guardian/src/run.rs` 908 to 918; Claude, 2026-12-10; section 13, the command line): `--recording <detailed|video|video-failed|recorder-failed> --recording-folder <path> --recording-generation <n>`, the three together or none. Reason: a fact that can change from one generation to the next is made fresh for each start on its command line; the environment carries only facts fixed for the guardian's whole run, the clock's offset and `VERBATIM_LOG_FOLDER`, set before the writer thread starts (logging-latency.md, Order). Core parses them with its other arguments, first in `main`, into `CoreRecording`, and refuses a malformed or partial set as a start failure; nothing changes it while Core runs (Dickson, 2026-12-09). Core never sees the user's flags.
  - Every argument of a launch line is quoted by Windows' command-line rules, the inverse of `CommandLineToArgvW`, by one function, `verbatim_process::arguments::quote`: an argument that is empty or holds a space, a tab or a quote is enclosed in quotes; a quote inside it is preceded by a backslash; backslashes that come before a quote, or before the closing quote, are doubled. So a folder with a space, or one ending in a backslash, arrives whole. Today's lines quote only the executable (`crates/verbatim-process/src/guardian/job.rs` 356), since nothing else they carry holds a space; the guardian's Core line (`run.rs` 913) and `ListenerLine` and `OutpostLine` quote every argument they write. Core and the readers read their arguments with `std::env::args_os` and parse a path from an `OsString`: Core's `main` (`crates/verbatim-core-shell/src/main.rs` 69) and the readers' (`listener.rs` 103, `outpost.rs` 151) read `args()` today, which panics on an argument that is not valid Unicode.
- Each reader learns it on its command line (Dickson, 2026-12-10, decision 8). Core's shell appends `--recording-folder <path> --recording-generation <n> --recording-peer <n>` to the listener's and each outpost's command line (`ListenerLine` and `OutpostLine`, `crates/verbatim-process/src/arguments.rs` 215 and 224) when it records, and nothing when it does not. The names are the recording's own: `--generation` is not used, since `protocol.md` records it as removed from the listener's line by ruling ("Launch lines and environment"). `--recording-peer` is the launch's peer generation, the number Core's reducer mints for each launch (`LaunchTicket`, `crates/verbatim-core-rewrite/src/machinery/links.rs` 125), which already names an outpost's standard error file (`outpost-<n>`, `crates/verbatim-core-shell/src/launch.rs` 97); it names the reader's log (section 6.1). The reader's `main` parses them with its pipes (`crates/verbatim-reader-windows/src/bin/listener.rs` 103, `outpost.rs` 151), before its shell starts, into `ChildRecording`, `Off` or `On { folder, generation, peer }`, and a malformed one ends it through `start_failed`. Readers are not told the level, since only the recording process and Core's speech side act on it. Reason, against a first pipe message: the reader's shell joins the MTA, creates `Hearing`, starts the registration thread and installs its hooks before its first pipe read, which it makes on the main thread through the completion port (`shell.rs` 423 to 470), with no pipe thread; so a first message would need a second, synchronous read of an overlapped handle before the port exists, and a message in Core's protocol. The command line is parsed first already, and is how Core learns it (section 13, the command line), so there is one way for every process. Core's protocol is unchanged: `protocol.md` never listed the message; its table of launch lines gains the three arguments.
- Each process's start order, so that no thread runs before its process knows whether it records: the command line, parsed; then `verbatim_process::log::start` (logging-latency.md 3.1), whose writer thread writes no line and takes no stamped item; then the sink, which starts the segment thread, which writes no line and takes no stamped item either, and creates and maps the first segment on the starting thread; then `Recorder::start` over it, which writes the header, the `process` line and the starting thread's `thread` line, and `recorder::install`; then every other thread.
  - A reader: in `Shell::new` (`shell.rs` 423), `Mta::join` and `refuse_calls`, then the recorder, so the main thread's `thread` line names its apartment; then `Hearing::new`, the registration thread, the port and the pipes' reader and writer; then `serve`'s hooks and `root.start()`.
  - Core: after `VERBATIM_LOG_FOLDER` is parsed and the writer started (logging-latency.md, Order), the recorder; then the hook, Core's thread and the I/O thread. The writer needs the settings' log filter, so Core reads its own folder (`own_folder`) and the settings file (`read_settings`) before its writer, and so its recorder, starts (`crates/verbatim-core-shell/src/main.rs` 101 to 126). Once the recorder starts, it writes each as a `call` line with its raw answer, before any other thread's line, timed at the recorder's start: the folder's path; the settings file's bytes as read, or the read's error, which `read_settings` keeps beside its parse. Its own process (`read_process`) and `VERBATIM_IGNORE_PIDS`, read after the writer starts (146 and 153), are recorded where they are read, with the recorder started before them. `KeysStart::new` reads nothing of the system: it is built from the settings (`crates/verbatim-core-shell/src/keys.rs` 41), so the replay rebuilds it from the recorded bytes.
  - The guardian: the recorder over its own log, once it has taken the folder (section 7.3), before it starts the recording process.
  - A process whose recorder cannot start, because its first segment cannot be made, logs why at warn and runs with `Recorder::off()`; Verbatim runs, and the other processes' logs record (limit 21). A first segment whose name exists already is a defect of the naming (section 6.1): the process writes a defect line and runs unrecorded the same way, and the file is never overwritten.
- Each pipe's places are counted by the thread that writes it, as it writes, and by the thread that reads it, as it reads: Core's shell I/O thread for Core's ends, each reader's main thread for its own. They are counted from the pipe's first message, so a place means the same message on both sides.
- An extension host runs in an AppContainer (extensions-design.md 126), which cannot write the recording's folder. Core's shell creates that host's own subfolder of the recording's folder, with its `blobs` folder (section 6.6), and grants the host's AppContainer the right to create, rename and delete files inside that subfolder, and nowhere else (Dickson, 2026-12-11), only in a generation that records. This widens what a sandboxed host may do, so it is decision 7; it is built with the extensions phase's host (Dickson, 2026-12-10).

### 3.11 When recording begins

Recording begins only when Verbatim starts (Dickson, 2026-12-09), and only from a Core generation's start: each process of a recording generation records from its own start, so no reducer, worker, guest or utterance is ever met part-way. It is enabled only by `--record` (section 3.10), so nothing turns it on or off while Verbatim runs, and no process ever stops or starts recording part-way except by a full disk or a failed segment (section 8.2). At the video level the video starts before Core's first generation (section 7.5), so no line of Verbatim's processes comes before the video start.

### 3.12 Order across processes

Within a process every line is in one total order, its lock order, with time read under the lock. Across processes the order a replay needs is the one each reducer saw, and the edges between processes are only the pipes:

- Each message's `send` line, in the sender's log, and its `receive` line, in the receiver's, name the same pipe and place. So every line before a `send` in the sender's log comes before every line after the matching `receive` in the receiver's log. Sealing orders the logs by these edges first and the shared clock second.
- An extension host's file, with the extensions phase's host: Core's log holds every message it received from the host, at receipt, with its content, and every message it sent the host, by place. The host's log holds the host's own `receive` of each of Core's messages and its `send` of each answer, by place, and between them its lane lines (guest calls, imports, ends) in its lock order. So each host line is placed between the messages it falls between, exactly; its replay needs nothing more, since a host's reducer takes only its pipe and its lanes' completions, all in its own log.
- Sealing refuses a place received twice or sent twice, and a send that was never received, but for a sender whose log shows it may have lost the receive's partner: a `gap`, or a `stopped` for a failure, after which its sends are not all written.
- What cannot be ordered: two lines of different processes with no message path between them, such as the listener hearing an event while an outpost reads the same application. Only the shared clock orders them, to its resolution of a microsecond, and no reducer's replay depends on their order, since no reducer sees both. So a host writing its own file loses nothing, and sending its lines through Core's pipe is not needed for order. The folder grant (decision 7) is enough.

## 4. Replay at each layer

One replay crate, `verbatim-scenario-replay`, over one loader, with two schedules: the test replay, the one replay CI and Dickson run, and the exact replay, kept for debugging the build that made a recording. There is no separate exploration mode: the test replay never stops early, so it already shows everything a changed build does differently (Claude, 2026-12-09).

**What a reducer is given.** A recorded hand-off's content is the JSON its item's own `Serialize` wrote (`line::Json`), in its `send`, `receive` or `take` line. The replay reads each back into the input its receiver's reducer takes, by one function per item type beside the live shell's own conversion of that item, so the replay and the product turn an item into an input the same way. A pipe message reads back by its protocol type's `Deserialize`. An in-process item that holds only data (Core's `Item::Spoke`, `Stop`, `Strayed`, `Exited`; Core's start, `Reducing`; a worker's completion; a hook's post) gains a `Deserialize` beside its `Serialize`. A control request (`Item::Control`) is written without its reply token (`crates/verbatim-core-shell/src/control.rs`), and read back with a reply of the replay's own, whose answer the replay shows. An item that carries a resource the replay has no use for is written by its `Serialize` as what the reducer's input takes of it, as `Item::Launched`'s `Resources` is already, its child's process id and kind and not its handles (`crates/verbatim-core-shell/src/launch.rs`), and read back into that input alone. An element in an item is its recording id, as the replay's `Element` is.

**The stand-ins.** The replay runs no Windows code, so it stands in for each piece of it that is not split into a neutral half, each answering from the recording:

- No shell: each shell's neutral half runs over the replay's implementation of its raw calls (section 3.1), so a launch is answered by the recorded `Launched` or `LaunchFailed` of the same ticket and its pipe's recorded association, a close by its recorded exit wait, `Exited` and exit-code calls, a check or a work by the recorded Win32 reads, and a due by the replay's clock. A reader's workers are given their jobs as `Bench` gives them today.
- The registration thread: a registration the reader asks for takes the recorded registration `call` of the same kind on an element with the same runtime id, the k-th such, and with it the registration's id; a callback line that names that id is delivered to what the reader registered it for, until the replay removes it.
- The speech side: today's `verbatim-speech` and mixer are threads of their own, not a reducer, so the replay does not run them until the speech reducer (the product phase) makes them one. `speaker.rs` stands in for them as today: it takes Core's `Say`, stop and drop effects and gives Core's `Spoke` inputs (an utterance's start, marks and end, or its cut) at the times of section 5.5. The recorded `speech`, `synth`, `device` and `pass` lines are shown in the replay's trace and by `cargo xtask recording open`, never judged.
- The keyboard hook: `keys.rs` decides each recorded key by the product's `DecisionMachine` and turns its decision into Core's inputs as Core's shell does (section 5.3).

### 4.1 The exact replay: the recorded schedule

For debugging a recording, by the build that made it. Each reducer is run alone, taking its recorded inputs (`take` and `receive` lines, with the contents of their `send` lines) in the recorded order, and its clock reads answered by its `clock` lines in order. Each worker job is run by the current step executor over `ReplayPlatform` in exact mode: the job's recorded calls are answered in order, and each call must equal the recorded one in kind and arguments. Each Wasm guest, with the extensions phase's host, is run with its imports in order.

The checks: every hand-off a reducer gives must equal the recorded one, in order: an in-process item its `send` line, and a pipe message the content of the receiver's `receive` at that place. The first difference is a **departure**, reported with the reducer, its input number, the recorded and the replayed output, and the thread lines around it. With the build that made the recording there is none; one is a defect: an input the recording lacks, or code that depends on something besides its inputs.

A `call` with no `answer`, a hang or the process's end, stops that job there and holds up only that worker's later lines, never its process's: the reducer takes the abandonment and every other input as recorded, since the live reducer did the same without the worker, and the replay reports the call, its thread, its object and how long it had run when the log ends; the reducers go on with their recorded inputs to the end of their logs, so what each did while the call hung is replayed.

What it re-runs is Verbatim's platform-neutral code: the reducers, the step executor, the shared parse and the callback builders. The Windows-only code (the raw halves, `heard_uia` in `events.rs`, the registration thread's releases, `stray`) and COM are not re-run. A COM threading defect is found by the recording check of `cargo xtask recording open` (section 7.4): every `call` and `release` line names its thread, the thread's role and apartment, and the check holds each to the Threads table of the readers' design (which roles may call an element, which may release one), naming the first line that breaks it; the exact replay then runs the neutral code up to that line, under a debugger if wanted, so the decisions that led there are seen.

Core alone is replayed with no `Platform`: its inputs are hand-offs, its `due` steps, and its shell's neutral half over the answers of its recorded raw calls (section 3.1). This is the process-boundary layer the brief asked about; it is the exact replay of one reducer.

A `gap` stops the process's replay where it stands, since what it lost is unknown: a `gap` line carries only its count, so lost key records and lines lost to a slow segment are not told apart, though lost key records lose no reducer's input, whose `take` holds its item's content (section 3.3). Lost pass records write no `gap` (section 3.6). An `end` whose exit is `unknown` is shown and stops nothing: Core ends before it reads its readers' exit codes at a quit, so every reader's log ends so at a quit, and the guardian's death leaves its generation's so.

### 4.2 The test replay: the replay's own schedule

For CI, by the current code. Core, the listener and the outposts, and the extension hosts with the extensions phase's host, run together, on one thread and one clock, as scenario replay does today (`books/dev/src/reference/crates/verbatim-scenario-replay.md`, "A replay"):

- World inputs are released in each process's log order: a world input is released before the first hand-off a reducer of its process is given whose matched recorded `take`, or whose recorded `send`, comes after it in that log, and otherwise at its recorded time. Reason: the replay's reducers take no time, so released by time alone, a callback that arrived while the root was busy would come after a job the live root gave later, and the job's epoch would differ (section 5.1); released by place, the same build meets every recorded epoch. Each goes: each key to `keys.rs`, each `callback` line to the shared builders on the reader that received it (section 3.1), each child's exit, each device event. A UI Automation callback is delivered only if the current code's registrations cover it at that time, by the registration stand-in above; a callback the current code registered for and the recording has no registration for is a miss, since what that registration would have heard is unknown. A WinEvent's line is delivered through the hook's filter, whose reads are answered from their recorded calls.
- Hand-offs between Verbatim's own reducers are delivered by the replay. Where an item equals a recorded one (same sender, same content, the k-th such), it is delivered in the recorded take order among the items so matched; any other item is delivered at once, after the matched items due before it. A matched item whose recorded predecessor the replay never produces waits at most until its own recorded take time on the replay's clock, and is then delivered and listed as a departure, so no item waits for ever. So the same build follows the recorded order everywhere, and a changed build keeps it wherever it can.
- A call takes the time its matched recorded call took, from its `call` line's time to its `answer`'s; the clock advances by it.
- Speech: `speaker.rs` answers Core's speech effects with the recorded lengths (section 5.5); the speech side and the mixer are not re-run (above).
- Time: a reducer's clock reads are answered by the replay's own clock, which world inputs and recorded call durations advance.

It never stops early but for a panic, which stops it as today and leaves each later step `not judged`. A call the recording does not answer is a miss: it is answered as a failed read, the raw failure a gone element gives, so the replay runs on and shows what else the change does, and it is listed. A key decided otherwise, a deed done otherwise and a gap are listed the same way, and the replay goes on with what the recording holds; after a gap, a `take` of a stamp lost in it delivers nothing, and is listed.

What it reports: each step's speech beside the recorded speech, and judged against the snapshot and `nvda.txt` as today; every miss; and departures from the recorded order, counted and listed. CI's verdict fails the scenario on any miss and any difference from the recorded speech, with the command that records it again; departures from the recorded order alone fail nothing. The failed-read answer exists only so that the replay can run on: a scenario with a miss never passes.

### 4.3 The whole-run checks over it

- The leak check, unchanged.
- The run-twice check: the test replay is run twice over one recording; its trace (every `send` and every speech line) and its speech must be equal.
- The completeness check, which replaces the honesty check of a world server (design.md, "Three kinds of test"; ADR 0007 "Verification", Dickson, 2026-12-04): after each live run, the test replay over the run's own recording, with the same build, must say exactly what the live run said, and the exact replay must find no departure. A failure means the recording lacks an input, or a reducer depends on something it does not take as an input; both are defects of the recorder or the code, found to their root.

## 5. Matching a call to its recorded answer

### 5.1 The rule

The test replay answers a call by the recorded call of the same process, the same kind, the same arguments (objects named by recording id), the same epoch and the same maker: for a call in a job, the recorded job (the `take` its thread last wrote) that the replayed job was matched to (section 4.2); for a call outside a job, its thread's role (the hook thread's filter, a callback thread, the registration thread, a shell's thread). Of several, the k-th call so keyed in the replay takes the k-th recorded. Reason: one kind is made by several makers, `foreground window` by the hook's filter (`crates/verbatim-ia2/src/hook.rs` 1041) and by the workers (`crates/verbatim-live/src/reader/platform.rs` 1313), and two workers' jobs in one epoch would otherwise swap answers with no miss. A call in a job that matched no recorded job takes, by the same rule, the calls of the recorded jobs at its epoch that no matched job has used, so a regrouped batch still replays, and its job is listed as a departure. A call past the recorded count, or with none, is a miss, never a silent default: the test replay answers it as a failed read only to run on, lists it, and fails the scenario (section 4.2).

The epoch is per process: the number of world inputs that had arrived at it when the call's job was given, or when a call outside a job was made, counted in the order of the process's own log. In a reader these are its `callback` lines, each written at arrival before the hook's filter or the builders decide anything, so a change to which events they drop does not move any epoch. In Core's process they are its `key` lines, its `device` lines, and the `send` lines of the items that come from outside Verbatim's reducers: a child's exit (`Item::Exited`), a control request (`Item::Control`), a stop the guardian set (`Item::Stop`) and the menu's Exit (`Item::Quit`). Every process has one, so Core's shell's calls are matched the same way. In the replay, world inputs are released at their place in the log (section 4.2), so the same build counts the same epoch at each job and call; counted at arrival rather than from the inputs the root has taken, an epoch does not move when a change filters events otherwise. Reason: the application can have changed only by something that reached Verbatim from outside, and a call is never answered across such an arrival.

Keys passed to an application are not counted in a reader's epoch: a reader learns of a key's effect only by the events that follow, which are counted, and a read between a key and its first event got whichever state the live run met, which the recording holds.

### 5.2 What counts as a divergence, and how it is reported

| Divergence | In the exact replay | In the test replay |
| --- | --- | --- |
| A call with no recorded answer at its epoch | departure | miss: answered as a failed read, listed, fails the scenario |
| A recorded call the replay never makes | departure | nothing |
| A reducer's output differs from the recorded one | departure | judged by speech only |
| A hand-off taken in another order | departure | listed |
| A callback the current code registered for with no recorded registration | departure | miss: listed, fails the scenario |
| A program built with other bytes or imports than the recorded one at its epoch | departure | miss: answered as a failed read, listed, fails the scenario |
| A line lost in a `gap`, or a `take` of a stamp lost there | the process's replay stops at the gap | listed, and the replay goes on with what the recording holds; fails the scenario |
| A log whose `end` is `unknown` | nothing | nothing |
| A key decided otherwise | departure | miss: listed, fails the scenario |
| A recorded deed (`SendInput`, `SetFocus`, a selection) the replay does not do, or does at another epoch | departure | miss: listed, fails the scenario |
| Speech other than the recording's: an utterance added, dropped, reordered or reworded (section 5.5) | departure | shown beside the recorded speech; fails the scenario |

Each miss and departure is one greppable line (design.md, "Checks from the first commit"): its kind, the process and thread, the step, the call or output, and for a miss the command that records the scenario again. Every scenario's verdict that fails for a miss, a gap or speech ends with "record again" and that command.

### 5.3 Keys and deeds

A key passed to the application, or a deed done to it, changes what the application does next, and a recording holds only the reaction to what the live run did. So a key the replay's hook decides otherwise than the recorded decision, or a deed the replay does differently, is a miss, and the scenario fails; the replay goes on, so what follows is shown, though what the application would have done instead is unknown. No reaction delay is modelled.

### 5.4 How often a change forces a re-recording

| Kind of change | Answer by order per thread (rr) | This design | The world server over Verbatim's recording |
| --- | --- | --- | --- |
| Core's decisions, with the same reads and the same speech | no | no | no |
| Core asks fewer steps, or reorders or regroups its batches, in steps run by calls | yes | no | no |
| The same, in steps a remote program ran | yes | yes: the program's bytes differ (section 3.1) | no |
| Core reads a property or step not read before at that epoch | yes | yes | yes, unless read at another time and not made stale since |
| Core asks the same read one world input later | yes | yes | often no, by its staleness rules |
| The executor changes a call's shape (cached against current, calls against a program) | yes | yes where the new call was never made | yes where never made |
| The hook decides a key otherwise | yes | yes | no, by its reaction delays |
| Any change to what is spoken, rewording included | not covered | yes, always (Dickson, 2026-12-09; section 5.5) | as today, always |

So the world server saves a re-recording in two cases: the same read made later, and a key decided otherwise. It does so by a model of the application's state over time that took 5,454 lines and the rules in its guide, every one of which a recording made by Verbatim's own run answers by the run itself. A re-recording is one live run of the scenario, made by one command (section 7.1), and every scenario already runs live on every push (ADR 0007, "Scenarios"). The first case, a read moved by one world input, is the one to watch: if the batches' records show re-recordings for it are frequent, a narrow rule (answer from the previous epoch when no world input between names the call's subject) is the mechanism to add, after that measurement and not before (CLAUDE.md, "Design principles").

### 5.5 Speech length in the replay

An utterance in the replay lasts as long as Verbatim's recorded utterance with the same words, by their sample count at the recorded rate, the k-th replayed utterance with those words taking the k-th recorded. Reason: lengths come from recordings, never a guessed rate (Dickson, 2026-12-06), and they are now Verbatim's own.

The recorded utterance and its words are Core's `speech` line `queued`, which holds the utterance's id and its text; its length is the sum of the samples of the synthesizer link's `pcm` answers for that id, at their rate; a mark is reached at the samples of the `pcm` answers before its `mark` answer. A recorded utterance whose `speech` line is `cut` or `failed` has no recorded end, so its replayed counterpart has none either, as `speaker.rs` treats an utterance NVDA was cut off in today: it waits for whatever cuts it in the replay, and is a miss if nothing has by the replay's end.

Any difference between the replay's speech and the recording's, an utterance added, dropped, reordered or reworded, forces a fresh recording, and the replay shows the replayed speech beside the recorded (Dickson, 2026-12-09). An utterance the recording has no utterance with the same words for has no recorded length; it is shown with its words, takes no time, and the scenario fails as for any speech difference. So in a scenario that passes, every replayed utterance has a recorded counterpart and its length.

## 6. The format

### 6.1 One log per process, one file per recording

While Verbatim runs, each process writes its own log in the recording's folder: Core's `core-<pid>-<generation>-<segment>.jsonl`, a reader's `<role>-<pid>-<generation>-<peer>-<segment>.jsonl`, and the guardian's `guardian-<segment>.jsonl`, an extension host's in its own subfolder (section 3.10). At the video level the folder also holds `video.jsonl`, `video-capture.mp4` until the join, `video.mp4` after it, `video.mp4.part` while the join runs, a `speech-core-<pid>-<generation>.wav` per Core generation, and ffmpeg's logs `video-capture.log` and `video-join.log` (section 7.5); the loader admits these names, and seal reads only `video.jsonl`. At both levels the folder holds the guardian's log, `recorder.jsonl.part` while the recording process runs, and `recorder.jsonl` once it is done; after sealing, `recording.jsonl` in place of the logs. Reason: no lock or memory is shared between processes.

The guardian's log is a log like any other (Claude, 2026-12-10; section 13, the guardian's log): the guardian appends it through its own recorder over the same memory-mapped segments every process uses, so the guardian's thread only copies into memory and never blocks on a write, and it is finalized and sealed with the others. Its segments are `guardian-<segment>.jsonl`, named by `LogId::Guardian`, written `guardian`, with no generation, since the guardian outlives every generation; its `process` line holds the guardian's process id beside its creation time, since its name holds none. Its first segment, `guardian-1.jsonl`, created with `CREATE_NEW`, is the folder's take (section 3.10). No two logs of a folder share a name. The guardian is one per folder; Core is one per generation, numbered by the guardian's count; a reader is named by its peer generation as well, which Core's reducer mints once per launch (`LaunchTicket`, section 3.10), since Windows may give a later reader of the same generation an ended reader's process id, so the process id and the generation alone, the built `LogId`'s name (`crates/verbatim-recording-line/src/ids.rs` 45 to 66), can collide. `LogId` becomes one enum, `Guardian`, `Core { pid, generation }` and `Reader { role, pid, generation, peer }`, so a reader's name cannot lack its launch and Core's cannot hold one. Every segment, the first among them, is created with `CREATE_NEW`, so a name that exists already, a defect of the naming, is never overwritten: at a first segment the process writes a defect line and runs unrecorded (section 3.10); at a later one the writer answers `Make` with the error and recording stops with `stopped` (section 8.2). `recorder.jsonl` stays a plain file: it is not appended as events happen but written once, whole, by the recording process at its end and renamed into place as the evidence that it is done (section 7.3), a different job from a log.

Sealing makes the one file: the recording process's finalizing (section 7.3), by `verbatim_recording_db::seal_folder`, writes every finalized log, the video's lines and the blob store into `recording.sqlite`, the database of section 6.5, written whole under `recording.sqlite.part` and renamed, and then deletes the logs, `video.jsonl` and `blobs`. The runner's markers join it once the runner writes them; until then a folder holding `markers.jsonl` is not sealed (Claude, 2026-12-11). There is no other sealing command: `cargo xtask recording seal` is removed, since the recording process seals every folder it finalizes (Claude, 2026-12-09), and a folder it left unsealed is sealed by its finalize command (section 7.3). The clock is shared, since every process takes its offset from the guardian (`clock::hand_on`, guardian.md 22), and the header holds that offset and the performance counter's frequency. A scenario's `recording.sqlite` is a sealed recording. A line's time is read under the lock, so a process's lines are in time order as well as lock order (section 8.1); lines of different processes are merged by the one rule of section 3.12: the pipes' `send` and `receive` edges first, then the shared clock, then the process as the tie-break; no rule depends on the order of two processes' lines that no edge orders.

An unsealed log ends wherever its process stopped writing. A crash or a termination during a copy leaves at most one torn line, the last, since one lock orders every copy, followed by the segment's zeros. `video.jsonl`, appended by the frame thread alone, ends the same way, and the loader reads it by the same rule. The torn line is the last line before the trailing segments that hold no content: a next segment prepared ahead (section 8.2) holds no line and does not make the torn line an inner one, and finalizing cuts the segment that holds it. The recording process's finalizing (section 7.3) takes the bytes after the last whole line as the process's cut, writes `cut` there and the process's `end`; the loader, which owns this rule and which the recording process calls, reads an unfinalized log by the same rule, accepts a torn last line only, refuses one anywhere else, and reports the log unfinalized.

### 6.2 The lines

Every line carries `p` (process), `th` (thread) and `t` (time on the shared clock). The kinds:

- `header`: format version, Verbatim's commit and build, Windows build, display version and revision, UI Automation core version, the clock's frequency; in a sealed file of the video level, the video start, so each line's place in the video is its time minus it.
- `process`: the log's first line after the header: its process id, image and creation time, raw, as the process reads them of itself (`GetProcessTimes`), which the recording process uses to know the process has ended (section 7.3). Its role, generation and, for a reader, peer generation are its log's id, `p` (`LogId`), and its exit code is its `end`.
- `thread`: a thread's first line, with its name, role and apartment.
- `call` (its kind and raw arguments) and `answer` (the `call` line's number and the raw answer); `typed` (a typed API's call, `verbatim_recording::api::Call`) and `returned` (the `typed` line's number and the answer as its type wrote it), which replace `call` and `answer` as each API moves onto the traits (the amendment); `copy` (a new reference's id and the id it was cloned from); `release`; `callback` (its kind and raw arguments, section 3.2); `key` (section 3.4, its key number null for a transition no machine decided).
- `send`, `take`, `receive`.
- `speech`, `synth`, `device`, `pass`: section 3.6.
- `guest`, `import`, `limit`, `guest_end`: section 3.7, with the extensions phase's host.
- In `video.jsonl`, written by the recording process's frame thread alone: `video_start` (the video start, the frame rate, the screen's size), `video_late` (a frame slot written more than one interval after its due time, and by how much), `video_end` (the frames written, and how the capture ended: closed, or failed with its error). The guardian's own kind, in its log: `generation`, a generation's start, with its number and Core's process id and creation time, and its end and why. `exit`, in the guardian's log alone, for each process it learns of and the recording process once it has read its end: the process's id, its creation time and its exit code, each `Got::Read` or `Got::Failed` with the Windows error, so an unread code is written as such and finalizing takes it as an `unknown` end. `recorder.jsonl`, written whole by the recording process's main thread or the finalize command, is one `Account` (`verbatim_recording::account`): each log finalized or left and why, the seal's outcome, who finished the folder, and the join's outcome with each sound file skipped, from which `Account::problems` names what the harness fails a run on.
- `due`: a step of a reducer's own timer, written by the stepping thread before it steps (section 3.5), added by the replay build under the format's next version.
- `clock`; a program run is a `call` with its bytes and imports, and an `answer` with its raw results (section 3.1).
- `panic`; `gap` (lines lost, with their count, section 8.2); `stopped` (recording stopped, with why); `cut` (written by the recording process's finalizing where a process's log ended mid-line); `end` (the process's exit code, raw, written by the recording process's finalizing: from the guardian's log for a process that ended with its generation, from Core's recorded exit-code calls for a child that exited while its generation ran, each found by the process's id and creation time, or `unknown` where neither holds it, as when the guardian died first; the guardian's own log's from the guardian's handle, which the recording process waits on, or `unknown` at `--finalize`, which holds no handle). `stopped` is written by the thread that stops recording, or, where that thread has no number yet, under the next thread number, and is always written: the recorder keeps room for it at the end of every segment.
- The runner's markers: `step`, `end`, `reader` (scenarios.md, "The recording's markers"), unchanged but for `resumed`, which goes with held steps' reading rule.

Raw values are JSON: an `HRESULT` as a number; the gate's reading as a Boolean, the answer of its own `call` (section 3.1); a `RawAnswer` as `{ "vt": n, "v": ... }`; a remote program's operand as `{ "type": <PropertyType>, "v": ... }`; bytes from outside as the hash of their stored content (section 6.6), but for the small form section 6.6 names. Every string from outside, a `BSTR`, a WinRT string or a window's text, is its UTF-16 code units, written as a JSON string in which each unpaired surrogate is the escape `\uD800` to `\uDFFF` it is, which JSON's grammar allows (RFC 8259, section 7); the loader reads strings into code units with a decoder of its own, since `serde_json` refuses an unpaired surrogate into a `String`.

### 6.3 Markers

The runner writes its markers to its own file, `markers.jsonl`, each with the raw performance counter at the moment, which is system-wide; sealing puts them on Verbatim's clock with the header's offset and frequency. The runner is not launched by the guardian, so it cannot take the clock's offset as Verbatim's processes do (`VERBATIM_CLOCK_OFFSET_US`, `crates/verbatim-process/src/clock.rs` 1 to 12), as the old recorder's ready line once gave it. Reason for its own file: no control request is added for markers, and Verbatim's code takes no part in them.

### 6.4 Versions

The header's version is the format's. A change to any line kind ships a one-way converter, run once over the committed corpus with `cargo xtask recordings --convert`, and the converted files are committed; `cargo xtask ci` loads every committed recording in the current format (Dickson, 2026-11-28). One exception: the typed calls' version step records the corpus again, since no converter can produce the raw answers the old recordings lack (Dickson, 2026-12-11; section 6.5). The code reads only the current format. A user's recording is opened with the tools of the commit its header names; it is never converted (no compatibility for ad-hoc dumps, the same ruling; memory, "No old-dump compatibility").

### 6.5 The format's amendment: compact lines, a sealed database and smaller first segments

Built in the replay build as format version 4, beside section 6.6, but for the first segment's sizes, which are not yet built; "As built" below lists where the build departs from the text (Claude, 2026-12-11). It carries Dickson's ruling on the format (Dickson, 2026-12-11), from the study of the recording's bytes, `dialog_in_notepad`: 8,345,602 bytes, 64,529 lines over 19.5 s. It replaces the parts of sections 6.1, 6.2 and 8.2 named below. **The finalized recording** is a folder of `recording.sqlite`, `video.mp4` and `recorder.jsonl`, zipped only to be shared. No share or pack command is built now, since agents and tests use recordings until the GUI offers them (Dickson, 2026-12-11).

#### The ruling

- **Live logs stay JSON Lines in the mapped segments, and every line stays self-contained.** Each line carries its process `p`, its thread `h` and its absolute time `t`. An answer keeps its call's line number. A `pass` line carries its `inputs` every time. Reason: one line read alone, by grep or after a crash, says everything about itself, and no reader needs any line before it.
- **The compact changes that keep that:**
  - shorter field names;
  - a call written as `[kind, args...]`;
  - values without type tags, since the typed calls carry the types;
  - a `clock` line's read written as its offset from the line's own `t`.
- **Not taken:** dropping `p`, time deltas, the thread written only where it changes, answers paired with their calls by position, and interning kinds as numbers.
- **The sealed recording is a SQLite database.** Bundled SQLite is approved. The database is normalized. A view returns each line whole: its process, thread, absolute time, kind, arguments, and for a call the answer joined to it. Sealing builds the database from the finalized logs, with the runner's markers and `video.jsonl` as tables of their own. The account stays in `recorder.jsonl`, outside the database: it is written after the seal and holds the seal's own outcome (Claude, 2026-12-11; "The sealed database" below).
- **A log's first segment no longer starts at its full 64 MiB.**

The study's figures for the compact lines, from the same 8.35 MB: short keys and the call as an array take away 14.2%, untagged values 8.3%, and the clock's offset 0.5%. With `p`, `h`, `t` and the answer's number kept, the live logs come to about three quarters of today's size. The measured figure is taken at the build and written here.

#### The lines, as they change

Every live line is one JSON object with `p`, `h` and `t` first, then exactly one key naming its kind. The kind's key is short. The kind keeps its full name in the code and in the database.

| Kind | Key | Content |
| --- | --- | --- |
| `header` | `hd` | unchanged |
| `process` | `pr` | unchanged |
| `thread` | `th` | unchanged |
| a typed call | `c` | `[kind, args...]`: the kind is the API and method, such as `"uia focused"`, and the arguments follow in the method's order, untagged |
| its answer | `a` | `[n, answer]`: the call's line number and the answer, untagged, an `HRESULT` failure as `{"err":code}` |
| `copy` | `cp` | the new reference's id and the id it copies |
| `release` | `rl` | unchanged |
| `callback` | `cb` | `[kind, args...]`, as a call's |
| `send`, `take`, `receive` | `sd`, `tk`, `rc` | unchanged: the item's own serde JSON |
| `clock` | `ck` | the read's offset from the line's `t`, in microseconds |
| `due` | `du` | unchanged |
| `key`, `speech`, `synth`, `device`, `pass` | `ky`, `sp`, `sy`, `dv`, `ps` | unchanged; `pass` carries `inputs` on every line |
| `panic`, `gap`, `stopped`, `cut`, `end`, `exit`, `generation` | `pn`, `gp`, `st`, `ct`, `en`, `ex`, `gn` | unchanged |

- **Untagged values.** A typed call's and answer's types come from their API's declaration. So a value needs no tag: an integer is a JSON number, a string is its UTF-16 string, and an object is its recording id. The tag stays only where the type is not fixed by the declaration:
  - a `VARIANT` keeps `{"vt":n,"v":...}`;
  - a remote program's operand keeps its type.
- **The old `call` and `answer` kinds go**, and so does `Raw`'s tagged form in them. Every call is typed once the amendment of section 12 is built. The format change lands after that amendment, as one version step.
- **Where the change sits.** The key names and the array form live in `verbatim-recording`'s line types alone: `line.rs`'s serde and the macro's call enums. No writer or reader outside the crate sees them.

#### The sealed database

Sealing writes `recording.sqlite`. It is the one sealed form; `recording.jsonl` goes.

**Each fact's one home, and when the files go.** The recording process's finish runs in this order (`crates/verbatim-recorder/src/finish.rs` 261 and 308, `crates/verbatim-recorder/src/join.rs` 71):

1. It finalizes every log.
2. It seals. The database takes every log's lines, the runner's `markers.jsonl`, since the runner has finished before the seal, and `video.jsonl`'s lines. Once the database is renamed into place, the logs, `markers.jsonl` and `video.jsonl` are deleted. Each fact then has one home, the database.
3. It joins the video. The join reads the video's lines through `verbatim-recording-db`'s one reader of a folder's video, which reads the database once the folder is sealed and `video.jsonl` while it is not, since a failed seal keeps every file.
4. It writes `recorder.jsonl`, the account, last. The account is not a table: it is written after the seal and holds the seal's own outcome, and its file stays the evidence that the folder is done (section 7.3).

The harness's video check (`crates/verbatim-e2e/src/run_recording.rs` 255) reads the video's lines through the same reader.

**Writing it.**

- A stale `recording.sqlite.part`, left by a seal that crashed, is deleted before sealing starts.
- The database is written under `recording.sqlite.part`, in one transaction, with `journal_mode=OFF` and `synchronous=OFF`, so no journal file is made. A seal that crashes leaves only the stale `.part`, which the next seal deletes.
- The connection is closed before the rename, since Windows renames no file that is open.
- `seal_folder`'s check that a folder was sealed before (`sealed_before`, `crates/verbatim-recording/src/seal.rs` 299) checks `recording.sqlite`.
- The loader's `NAMED_ENTRIES` (`crates/verbatim-recording/src/load.rs` 119) admits `recording.sqlite` and `recording.sqlite.part` in place of `recording.jsonl` and its `.part`.

The tables deduplicate (Dickson, 2026-12-11). A call, an answer and a payload that repeat are each stored once, in a table of distinct values, and each row that uses one names it. No fact is held twice: a distinct table is its value's one home, and a `line` row holds no content that a `call` row holds. The reader rebuilds each object's references from the calls and lines.

| Table | One row per | Columns |
| --- | --- | --- |
| `header` | the recording | the header line, as JSON, which the reader parses as `load_sealed` parses the first line (`load.rs` 476), so the reader rebuilds the same `Folder` |
| `log` | log | its id and its name (`LogId`) |
| `kind` | distinct kind name, of a line or a call | its id and its name |
| `shape` | distinct call: a kind and its arguments | its id, its kind, its arguments as JSON |
| `answer` | distinct answer | its id, the answer as JSON |
| `body` | distinct payload: a hand-off's item, a `pass` line's `inputs`, any other line's content | its id, the payload as JSON |
| `line` | line of every log | its log, its number `n` in the log as the loader counts it (a `gap` adding its lost count), its thread, its absolute `t`, its kind, and its `body`, none for a call or an answer; a `pass` line names its `inputs` apart from the rest of its body |
| `call` | call made | its log and its line's `n`, its `shape`, and its answer's line number and `answer`, none for a call never answered; the call's and the answer's threads and times are their `line` rows' |
| `marker` | runner marker | its kind, its time on Verbatim's clock, its content |
| `video` | line of `video.jsonl` | its kind and its content, as the video's loader reads them |

- **Distinct values are found by the writer, not by the database.** `seal_folder` keeps a map from each value to its id while it writes, so the tables carry no unique index, which would store each value a second time.
- **Measured** on `dialog_in_notepad` (8,345,602 bytes, 64,528 lines; 2,360 distinct calls of 28,554, 670 distinct answers, 6,854 distinct payloads), with Python's `sqlite3` (SQLite 3.53.1) over today's lines, with the `line(log, n)` index: one row per line with its content, 6,602,752 bytes, built in 0.50 s; deduplicated, 4,952,064 bytes, built in 0.56 s. The build measures both again in Rust over the compact lines and writes the figures here.

- **The view `lines`.** It joins the distinct tables back, so every row it returns is a line whole: process name, thread, absolute time, kind, arguments or body, and for a call the answer joined. It is ordered by `place`, a column of `line` that sealing writes by the merged order of section 3.12. `place` serves the view alone: the replay orders each process's lines by `n`, and orders processes by its own rules.
- **Indexes.** Only those the replay's and the tools' queries need: `line(log, n)`, `call(log, n)` and `line(place)`. Others are added when a query needs one.
- **Its writer.** Only `seal_folder`, in the recording process's finish or the finalize command. Nothing writes a database while Verbatim runs.

#### Where the code lives

- **A new crate, `verbatim-recording-db`.** It is in the vocabulary tier and depends on `rusqlite` with `bundled`. It holds the schema, `seal_folder` with the database's writing, and the reader, which reads a database into the same `Folder` the loader gives.
- **What links it:** the recording process, `verbatim-recorder`, which seals; and the tools that read a sealed recording: the replay, the harness and xtask. Core, the readers and the guardian link `verbatim-recording` and never open a database, so they do not carry SQLite.
- `verbatim-recording` keeps the live loader, finalizing and the line types; its `seal` module and `load_sealed` move into the new crate.
- **The replay** reads a sealed recording through the new crate, in place of `load_sealed`. It replays from the same `Folder`, so its rules do not change.
- **The tools.**
  - `cargo xtask recording open` runs the replay's checks over a database.
  - `cargo xtask recording print` writes the `lines` view as JSON Lines, for jq.
  - `cargo xtask recordings` loads every committed recording.

#### The first segment

A log's segments grow from 4 MiB, each twice the one before it, up to 64 MiB. A short recording of eight logs then holds 32 MiB, not 512 MiB, until finalizing cuts it.

**The longest line.** No message the transport allows, up to `MAX_FRAME_BYTES` (`crates/verbatim-process/src/transport.rs` 54), may become a `gap`. So:

- A line that does not fit the current segment's room goes into the next segment, as now, when the next segment is made and holds it.
- A line longer than the next segment's size is written into a segment made to its size. The writing thread sends `Make` with that size and waits for its answer. This is the only wait any thread has on the segment thread.
  - Only a hand-off of more than about 2 MiB writes such a line, and none of the five committed recordings holds one; the corpus's longest line is measured before the build.
  - The wait is logged at warn with the line's length and the wait's duration, so a root that waits shows in the run's log.
- A line longer than 64 MiB less the room kept for `stopped` is not written. In its place the recorder writes a defect line holding the line's kind and length, which fits any segment, and logs the defect.

The wait can fall on a root, but only for a hand-off larger than any recorded so far, and the other choice loses the line (Claude, 2026-12-11). The build measures one `Make` of a 32 MiB segment and writes the figure here.

**The changes to the segment code:**

- `Mapped` carries its own size, and its room is computed from it, not from `SEGMENT_BYTES` (`crates/verbatim-win32/src/segment.rs` 142).
- `NewSegment::map` takes the size (`segment.rs` 87), and so does `SegmentWork::Make`. The sink computes the size from the segment's number, or from the line for a line longer than that.
- A first segment is made at 4 MiB by `NewSegment::map`, whether it is the process's own (`crates/verbatim-process/src/recording/start.rs` 64) or the guardian's from its `create_new` (`crates/verbatim-guardian/src/recording.rs` 135).
- `LONGEST_LINE` and `HALF` (`crates/verbatim-process/src/recording/segments.rs` 21 and 24) become functions of the current segment's size.
- The test asserting a made segment's room is `SEGMENT_BYTES` (`crates/verbatim-process/src/recording/segments_tests.rs` 207) asserts the size asked.

**The risk of a late segment.** The next segment is asked when the current one is half used. At the listener's measured peak of 1,751 lines in 10 ms, a half of 4 MiB lasts about 90 ms at today's mean line of 129 bytes, longer at the compact length. Making, mapping and touching an 8 MiB segment takes a few milliseconds. The build measures it at the peak, and a late segment is a `gap`, as now.

#### What it replaces, and what relied on it

| Replaced | Relied on by | Maps to |
| --- | --- | --- |
| The long keys and tagged values of section 6.2 | the loader; every committed recording | the short keys and untagged typed values; the corpus recorded again |
| `recording.jsonl`, the sealed file (section 6.1) | the replay; the scenario discovery (`crates/verbatim-scenario-replay/src/main.rs` 130); `verbatim-e2e`'s run recording (`run_recording.rs` 218); the recorder's finish; `crates/verbatim-scenario-replay/tests/broken.rs` | `recording.sqlite`, read through `verbatim-recording-db`; the discovery looks for `recording.sqlite`; `broken.rs` loads the committed database into a `Folder` and breaks its copy there, so each check is still shown failing |
| `load_sealed` and `seal` in `verbatim-recording` | the replay, the recorder and the tests above | `verbatim-recording-db`'s reader and `seal_folder` |
| `seal`'s merge into one file | the one file's order | the `place` column, by the same rule of section 3.12, for the view |
| `markers.jsonl` and `video.jsonl` after the seal | the join; the harness's video check | the database's `marker` and `video` tables, read through the one video reader |
| `NAMED_ENTRIES`' `recording.jsonl` and `.part` | the loader's rule of what a folder holds | `recording.sqlite` and `.part` |
| The 64 MiB first segment (section 8.2) | the longest line's bound (`LONGEST_LINE`); the segment test | segments growing from 4 MiB, and the longest line's rule above |

The documents that name `recording.jsonl` change with it: section 6.1, `docs/design/rewrite/scenarios.md`, `docs/roadmap/skeleton.md`, `books/dev/src/how-to/e2e.md`, and the crate guides `books/dev/src/reference/crates/verbatim-recording.md` and `verbatim-scenario-replay.md`, beside a new guide for `verbatim-recording-db`. `.gitattributes` gains `*.sqlite binary`, so git never changes a committed database's bytes.

**The committed corpus is recorded again**, not converted (Dickson, 2026-12-11), an exception to the converter ruling of section 6.4: the old recordings hold string-kind calls and lack the raw answers the typed calls need, such as the calls the deciding layer now makes itself, so no conversion can produce them.

#### As built

Decisions where the text was silent or the code differed (Claude, 2026-12-11):

- **An answer keeps its result's tag.** A typed answer is written as its type writes it, so a `Result` stays `{"Ok":...}` or `{"Err":...}`, not the untagged value and `{"err":code}` above: the answer's type is the shape's `At<Ids>`, a plain `Result`, and untagging it needs a type of its own threaded through every shape. The tags the study measured, `Raw`'s on the string-kind calls, went with the typed calls.
- **A clock read keeps its absolute time.** Its offset from the line's `t` would make the content depend on a time the writer reads under the lock after it encodes the content, for the study's 0.5%.
- **A callback, a `delivered` line keyed `cb`, keeps its object form** `{"to":...,"callback":...}`; only a call is written as an array. A refused call is keyed `rf`, the header line `hd`.
- **The old `call` and `answer` kinds stay** while `verbatim-recording`'s own tests write them through its test-only `Recorder::call`; no live code writes them, and the scenario replay no longer matches them (Claude, 2026-12-12).
- **The merged order stays in `verbatim-recording`** (`seal::seal`, giving each line's place), beside the line types and their tests; the database's writing, `seal_folder` and the reader are `verbatim-recording-db`'s.
- **A `shape` row's arguments are the call's arguments alone**, a JSON array, its kind being its `kind` column, so the kind is not held twice.
- **The video's lines are the `video` table, and a torn last line's length the `video_cut` table**, so the one video reader gives what `video.jsonl` gave.
- **No `marker` table yet:** nothing writes `markers.jsonl`, so its format is not fixed; a folder holding one is not sealed, so nothing is lost.
- **`cargo xtask recording open` is the scenario replay over a path**; `cargo xtask recordings` is not built, since every committed recording is recorded again and the scenario replay loads each.
- **The view** also names, on an answer's row, the call it answers, which needs an index of `call` by its answer's number.

The database's size in both layouts and the seal time are measured over the first recording made in the compact format, since the committed corpus is in the old one and is recorded again; none is measured yet.

#### Facts added or changed

| Fact | Owner | Writers | Readers |
| --- | --- | --- | --- |
| A sealed recording | its folder | `seal_folder`, once | `verbatim-recording-db`'s reader, the tools |
| A distinct call, answer or payload | its distinct table | `seal_folder`, once, through its map of values | every row that names it, through the view |
| A line's merged place | the sealed database | `seal_folder`, once | the view alone |
| The markers and the video's lines | `markers.jsonl` and `video.jsonl` until the seal, then the database | the runner and the frame thread; then `seal_folder` | the one video reader, the join, the harness |
| A segment's size | the sink, from the segment's number or the line | the sink, when it asks `Make` | the segment thread |

#### Decisions made outside Core's running job

| Decision | Facts | Sees them, in order? |
| --- | --- | --- |
| A line's merged place | every finalized log's lines and stamps | yes: sealing reads every log once, after every process ended |
| A segment's size | its number, or the line waiting | yes: the sink holds both under the recorder's lock |

#### Mechanisms added for speed

None. The smaller first segment saves disk, not time. Its cost, a `Make` every time a segment fills, is measured at the listener's peak.

#### States: invalid values each new type can hold

| Type | Invalid value | Why the type cannot remove it |
| --- | --- | --- |
| A `call` row with no answer | none: a call never answered is a hang, which the row holds as null answers | nothing to remove |
| A database read back | a row the schema allows but the line types refuse | the reader parses each row into the line types once, and a row that does not parse fails the load |

#### Order

| Rule | What keeps it |
| --- | --- |
| The logs are finalized before the database is built | `seal_folder` takes only a finalized `Folder` |
| The runner has finished before the seal | the harness asks for the finish after its last marker, as now |
| The database is whole and closed before the logs, the markers and the video's lines are deleted | the rename of `recording.sqlite.part` comes first, after the connection is closed |
| The join reads the video's lines after the seal | the finish's order above, and one reader that takes them from wherever they are |
| `recorder.jsonl` is written last | the finish writes it after the join, as now |
| An answer is joined to its call only after both are read | the loader pairs them by the call's number before `seal_folder` writes |

#### Threads

| Resource | Used by | Blocks on it | Dropped by |
| --- | --- | --- | --- |
| The database's connection | the thread that seals, in the recording process or the finalize command | its own writes, in a process that runs no root | that thread, before the rename |
| A segment made to a long line's size | the writing thread, which waits for it | the writing thread, for that one `Make` | as any segment |

#### Lifetimes

| Resource | Owner | Until |
| --- | --- | --- |
| `recording.sqlite.part` | `seal_folder` | its rename, or its deletion at a failure or by the next seal |
| A segment of a given size | as in section 8.2 | as in section 8.2 |

#### Failures

| Failure | Becomes |
| --- | --- |
| A write to the database fails | `seal_folder`'s error, as a failed seal is now: the logs, the markers and the video's lines are kept, and the account says so (section 7.3) |
| A database row does not parse | the load fails, naming the table and row |
| A line longer than 64 MiB less the room | a defect line with its kind and length, and a defect logged |

#### Test tools

| Tool | Can produce what reality cannot | Cannot produce |
| --- | --- | --- |
| `seal_folder` over a test folder made by the recorder's own writer | nothing: it writes only what the loader read | a database written by anything else |
| `broken.rs`'s broken copies | each a break made on purpose, to show its check failing | none it needs |

#### Size

These are estimates, without tests:

- short keys and the array form, in `line.rs` and the macro: about 150 lines changed;
- `verbatim-recording-db`, with the schema, `seal_folder`'s deduplicating writer, the reader and the one video reader: about 600 added, with about 330 of `seal.rs` and `load_sealed` moved;
- the tools' `print` and `open` over it: about 100;
- the segment sizes and the long line's rule: about 80.

### 6.6 The blob store

Built in the replay build as format version 4 (Claude, 2026-12-11); section 6.5's format change shares that version if it lands in the same build. Dickson's ruling (2026-12-11): each distinct content is stored once, by one mechanism for files, extensions and any other large or repeated value.

**The problem.** A file read through `FilesApi::read` is answered `FileRead::Bytes`. That puts the whole file in its answer line as hexadecimal (`crates/verbatim-windows-calls/src/raw.rs`, `Bytes`), at twice its size, and again at every read. The rewrite reads files only at Core's start: the locale's files and the theme's sounds, through `Recorded::new(Disk, recorder)` (`crates/verbatim-core-shell/src/main.rs` 278 to 287). The eight shipped sounds are 146,292 bytes (`sounds/`), so each Core generation's start writes up to 292,584 bytes of hexadecimal into its live segments. The GUI's own reads, the theme folder's list and its sound preview, are not stored, by the GUI's rule (section 12, "Files read while running"). Section 6.5's database deduplicates the answers, but only when it seals. An extension host's imports will answer file reads too (section 3.7).

**The mechanism.**

- **A shape for blobs.** `Objects` gains an associated type, `Blob`, and the shapes gain `Bl`, whose `At<O>` is `O::Blob`, beside the object shapes. Each form of `Bl`:

| Objects | `Blob` | Made by |
| --- | --- | --- |
| A live API, and every test fake | the bytes, `Vec<u8>` | the raw half's read |
| `Recorded<A>` | `Kept`: the bytes, and a `BlobRef` that is `Off` or `Stored(hash)` | `Shape::held`, through a `Writes` method gated by `Only`, `Writes::store`, as `Held::minted` mints an object's id |
| `Ids`, the line's form | the hash | `Shape::wire`, which gives none for `Off`, as for an object with no id (`crates/verbatim-windows-calls/src/api.rs`, `Shape::wire`), so no line can hold content that is not stored |
| `Replayed<S>` | the bytes, `Arc<[u8]>` | the replay, from the folder's contents (below) |

- **The types that carry it.** `FileRead` becomes generic over its content: `Blob(C)`, `Code` and `Text`. `FilesApi::read` declares its answer as the shape `Rd`, whose `At<O>` is `FileRead<O::Blob>`. `CoreStart`'s `settings` becomes `FileRead<C>` the same way. Once the extensions phase records them, a guest's data-folder files and an HTTP response's body are `Bl`. So is a module's bytes (Dickson, 2026-12-11; limit 19). A value goes to the store because of its type, never by its writer's choice or its size.
- **The enumerator.** `Shape` gains `blobs(at: &At<Ids>, out: &mut Vec<Hash>)`, beside `ids`. The loader runs it over every typed line to find each hash the line names. It reads each named file once, checks it by the rule below, and keeps the bytes in the loaded folder's `Blobs`, a map from hash to bytes. The replay's answer takes each `Blob` from that map. So the replay's reads, such as `start.settings.read()` (`crates/verbatim-scenario-replay/src/core.rs` 770), see the bytes as the live run did.
- **The store.** It is a folder, `blobs`, beside the log that names it. For Verbatim's processes that is the recording's folder. Each distinct content is one file, `blobs/<hash>`, holding the raw bytes. The name is `blobs`, not `files`, because a body or a module is not a file. The guardian creates the folder when it takes the recording's folder, after `guardian-1.jsonl` and before it starts the recording process or Core (section 3.10). So it exists before any process stores, and has one creator.
- **`Writes::store`.** It runs on the calling thread, with no lock held:
  1. It hashes the bytes.
  2. If `blobs/<hash>` exists, the bytes are already stored, by this process or another.
  3. If not, it writes `blobs/<hash>.<log>.<n>.part`, where `n` is the log's count of its stores, taken under the log's lock as it checks that it records and let go before the write, so no two writers anywhere share one (Claude, 2026-12-11). It then renames that file to `blobs/<hash>` with `MoveFileExW` without `MOVEFILE_REPLACE_EXISTING`. If the rename fails with `ERROR_ALREADY_EXISTS`, another writer stored the same bytes first, and it deletes its own part file.
  4. It answers `Stored(hash)`. If any step fails, it stops recording with `stopped` naming the error, as a failed segment does (section 8.2), and answers `Off`.
- **Core's settings** are read before Core's recorder starts (section 3.10). They travel in the `process` line, which `Recorder::start` writes as `Live::start` makes the recorder (`crates/verbatim-core-shell/src/main.rs` 409 to 440). So `Recorder::start` stores the settings' bytes through its sink's store before it encodes that line. A store that fails there fails the start, and the process runs unrecorded, as for a first segment that cannot be made (section 3.10).
- **A blob argument** is a value that Verbatim sends out: none today, and a guest's write later. Its recorded form is stored like an answer. The replay hashes the replayed argument to match it with the recorded hash. So the bytes are hashed while recording, and in the replay for an argument.
- **No hexadecimal.** `Raw::Bytes` and the hexadecimal `Bytes` type are deleted. No live code makes a `Raw::Bytes`: a grep finds it only in a test (`raw.rs`) and in the match arms that refuse it (`crates/verbatim-reader-rules-rewrite/src/answers.rs`, `crates/verbatim-recording/src/load.rs`). Section 6.2's "binary as base64" goes with it. One small binary form stays: MSAA's `IdentityString` answer and `AddressOf` argument (`crates/verbatim-windows-calls/src/api/msaa.rs` 93 and 96) keep `P<Vec<u8>>`, written as an array of numbers. An identity string is a few bytes, made at each MSAA read on the event path. There a store file per value would cost a file's create for less than its own name's length, and the replay matches `AddressOf`'s argument by its value.

**One rule for a store file.** A store file is good when it exists and its bytes hash to its name. The loader owns this rule, as it owns the torn-line rule (section 6.1), and finalizing calls it. A log is read up to, not including, the first line that names a hash whose file is not good. Finalizing cuts the log there and writes `cut`, and the account names it. The loader reading an unfinalized log reports it as ending there, as at a torn line. The rename makes a final name appear only over whole bytes, so a file that is not good can only come from a machine crash or a disk fault. Finalizing also deletes part files, which a writer that died mid-write leaves. A file that no line names, which a process that died between its store and its line leaves, is never read, and sealing deletes it.

**Decisions and reasons** (Claude, 2026-12-11):

- **No size threshold: every `Bl` value is stored.** A threshold would give one type two forms in the format, and its writers two paths. File reads are few, all at Core's start, and none is on the event or speech path. So a small file costs one store file. Text answers, such as a terminal's or a document's text, stay `Utf16` and inline, deduplicated when sealed. They would join the store only if a measurement of the live segments showed them to be a large share. Since most text answers are short, they would then need a threshold. That is not built before the measurement.
- **The hash is SHA-256,** as lowercase hexadecimal. The `sha2` crate is already in the workspace (`crates/verbatim-gui/Cargo.toml`, `crates/verbatim-e2e/Cargo.toml`), so no dependency is adopted. Because the hash is cryptographic, a collision is not considered, by accident or by a hostile extension's design, and the store compares no bytes.
- **Write, then rename without replace,** not create-new on the final name. A process that crashed while writing would leave a torn file under the final name, and every later writer would take it as stored. `std::fs::rename` replaces an existing file on Windows, and a hard link fails on FAT volumes, so the Windows sink in `verbatim-process`'s `recording` module makes the rename with `MoveFileExW`, beside `Segments`. The in-memory sink of the recording's tests keeps a map.
- **On the calling thread, with no lock:** the part file's name keeps writers apart, so a store write blocks no other thread. A hand-off to the segment thread would add a waiting state for no measured need.
- **No line of its own.** The value's hash names the file, and the file holds the length. The enumerator finds every hash, and sealing parses the typed values anyway.
- **Sealing.** The sealed database has a table `blob`, one row per distinct blob the logs name, with its hash and its bytes as a `BLOB`, filled from the loaded blobs, and sealing deletes the `blobs` folder with the logs, so a file no line names is left out and the finalized folder keeps its three files (Dickson, 2026-12-11).

**The cost at a Core generation's start,** with the shipped sounds:

| | Bytes written | Calls before Core's speech is ready |
| --- | --- | --- |
| Before | up to 292,584 in the answer lines, at every generation | none beyond the lines' appends |
| After, the run's first generation | up to 146,292 once, into `blobs`, and 64 for each file's hash in its line | for each file read, the eight sounds and the locale's files: a hash, an existence check, and a create, write, close and rename |
| After, a later generation | 64 for each file's hash | for each file: a hash and an existence check |

Measured on this x64 development machine (Claude, 2026-12-11): the eight shipped sounds, 146,292 bytes, hashed and stored through `BlobFolder` into a new `blobs` folder, 20 runs each. In a release build the first generation's stores take a median of 5.9 ms (4.8 to 7.4 ms) and a later generation's 0.4 ms (0.3 to 1.6 ms); in a debug build 7.1 ms and 2.2 ms, the difference being SHA-256's unoptimized speed. That time is added before Core's speech is ready, less the time no longer spent writing 292,584 bytes of hexadecimal into the segments, which was not measured. The locale's files add the same per file once a locale is set; the embedded English reads none.

**What it replaces, and who relied on it:**

| Replaced | Relied on by | Maps to |
| --- | --- | --- |
| `FileRead::Bytes(Bytes)`, one form | `FileRead::of` and `read`; `Disk::read`; Core's `read_start` (`crates/verbatim-core-shell/src/first.rs`); the replay's `started` (`crates/verbatim-scenario-replay/src/core.rs` 770); the test fakes of `crates/verbatim-audio/src/sound.rs`, of `verbatim-i18n`'s locales and `crates/verbatim-core-shell/tests/first_lines.rs` | `FileRead<C>` through the `Rd` shape; the live form holds the bytes, so the fakes return plain bytes; the replay reads its resolved bytes |
| `CoreStart` in the `process` line, with its bytes inline | `Recorder::start`; the replay's reading of Core's start | `CoreStart<C>`, its settings stored by `Recorder::start` before the line is encoded |
| `Raw::Bytes` and the hexadecimal `Bytes` | the refusing arms of `answers.rs` and `load.rs`; `raw.rs`'s round-trip test | deleted with their arms and test |
| The folder's entries: `NAMED_ENTRIES`, `Entry::parse` and `LoadError::Stray` (`crates/verbatim-recording/src/load.rs` 119 to 163 and 385), which refuse a `blobs` folder | the loader; finalizing; `seal_folder`'s deletion of what it sealed | `Entry` gains `Store`, the `blobs` folder, whose files the loader reads by the rule above and whose other names (a part file, or a name that is no hash) it refuses as stray unless finalizing deletes them first; sealing deletes the files no line names and keeps the rest |
| A file's bytes inline in a line | grep over one line | grep finds the hash, then `blobs/<hash>` |

**States**

| Type | Invalid value | Why the type cannot remove it |
| --- | --- | --- |
| `BlobRef::Off` in a line | none: `wire` gives no line form for it | nothing to remove |
| `blobs/<hash>` whose bytes do not hash to its name | only a machine crash or a disk fault can leave one | the file system's; the loader's rule finds it |

**Order**

| Rule | What keeps it |
| --- | --- |
| A store file is whole before its name exists | the write under the part file's name, then the rename |
| The name exists before any line names the hash | `Writes::store` answers `Stored` only after the rename or the existence check; `wire` gives no form for `Off` |
| Core's settings are stored before the `process` line | `Recorder::start` stores them before it encodes the line |
| The `blobs` folder exists before any store | the guardian creates it before it starts the recording process or Core |
| The database holds every named content before the store is deleted | the store is deleted after the rename of `recording.sqlite.part`, with the logs |

**Threads**

| Resource | Used by | Blocks on it | Dropped by |
| --- | --- | --- | --- |
| A part file | the thread whose log and number name it | that thread, for one write | that thread, by the rename or by its deletion |

**Lifetimes**

| Resource | Owner | Until |
| --- | --- | --- |
| `blobs/<hash>` | its log folder | its folder's seal, or kept with the logs when the seal fails |
| `blobs/<hash>.<log>.<thread>.part` | its writer | its rename or deletion; a dead writer's part file is deleted by finalizing |

**Failures**

| Failure | Becomes |
| --- | --- |
| A store write fails: the disk is full, or access is denied | recording stops with `stopped` naming the error; the value is `Off`, so no line names it; the live run reads its bytes unchanged |
| The settings' store fails in `Recorder::start` | the start fails, and the process runs unrecorded (section 3.10) |
| A process dies between its store and its line | a file no line names, left out at sealing |
| A store file missing or not good | the loader's rule above: the log ends before the first line that names it |
| In a finalized or sealed recording, a line names a hash with no good file | a malformed recording: the load fails, naming the line |

**Test tools**

| Tool | Can produce what reality cannot | Cannot produce |
| --- | --- | --- |
| The in-memory sink's store | nothing: it is written only through `Writes::store` | a rename race between processes, or a torn file. A test of the Windows sink covers both, with two writers of one hash and a file whose bytes do not match its name; each check is first run once against a file broken on purpose |

**Size,** estimated, with no tests: the `Bl` and `Rd` shapes, `Writes::store` and the sink's store, about 180 lines; the enumerator, the loader's rule and sealing's table, about 100; the hexadecimal `Bytes` removed, about 50.

**The extension host's store.** Core's shell creates the host's subfolder, with its `blobs` folder, before it starts the host, and the host may create, rename and delete files only inside that subfolder (Dickson, 2026-12-11), which widens decision 7's grant. It is built with the extensions phase's host.

## 7. The workflows

### 7.1 Per scenario

1. NVDA's reference run: `cargo xtask scenario nvda <name>...`: one run of the pinned NVDA alone, with the capture loaded into it, writing `nvda.txt` (scenarios.md, "The runs"). No recorder runs beside it.
2. Verbatim's recorded run: `cargo xtask e2e <name> --keep-recording`, the live run with `--record video --record-folder <run directory>\recording` on Verbatim's command line, since the suite runs at the video level (Dickson, 2026-12-09), which the guardian parses and hands on (section 3.10); the recording process finalizes the logs, makes the video and joins it with Core's sound files (sections 7.3 and 7.5), and the harness copies the folder to the scenario's artifacts and checks the video (section 1, "The video with speech"). The recording process has sealed the recording into the folder's `recording.jsonl` (section 7.3); the runner runs the completeness check (section 4.3) over it and, with `--keep-recording`, commits it as `<name>/recording.jsonl`. A failed completeness check keeps nothing.
3. The replay: `cargo xtask scenario replay [<name>...]`: the test replay over each committed `recording.sqlite` against `snapshot.txt` and `nvda.txt`, with the leak and run-twice checks. A miss, a gap or a speech difference fails the scenario and prints `cargo xtask e2e <name> --keep-recording` as the way to record it again. `cargo xtask scenario accept` writes the snapshot from the replay, as scenarios.md says.

`cargo xtask scenario nvda` stays, reduced to the reference run; what it did for recording goes (section 1).

### 7.2 For a user

Not designed now: how users enable a recording and send one is decided when recording is exposed to them (Dickson, 2026-12-09). The mechanisms here do not depend on that choice: a recording survives a crash of any process, and its folder is finalized at every end.

### 7.3 The recording process, and finalizing at every end

One recording process, `verbatim-recorder.exe`, owns the whole recording: finalizing and sealing every log, at both levels, and at the `video` level copying the screen, feeding ffmpeg, joining the sound files and finalizing the video (Dickson, 2026-12-09). It replaces the guardian's finalizing and any separate capture process.

**The process.** Built from the crate `verbatim-recorder`, classed in `xtask/src/tiers.rs` as Windows-specific and GPL with the other Windows crates; it uses `verbatim-recording` for the format, the loader, finalizing and sealing. The name was taken by the separate recorder's binary in the capture crate (its `Cargo.toml` 10), which `verbatim-e2e` declares in its `runs` (`crates/verbatim-e2e/Cargo.toml` 13) and starts from `nvda_run.rs` 382; the writers' build renames that binary `verbatim-capture`, with those two, so the name is free, and the replay build deletes the crate with the world server (section 1). It is staged beside the guardian, `verbatim-guardian.exe` until the old app is deleted (Dickson, 2026-12-09), and `verbatim-core-rewrite.exe`: in the suite's staging, CI's build of Verbatim's processes (`ci.yml` 347), and the list of images whose crash dumps the suite collects (guardian.md 235). The guardian's crate gains `verbatim-recording`, for its own log, and declares `verbatim-recorder` in its `runs` beside `verbatim-core-rewrite`, which `cargo xtask ci`'s check of named programs requires (`xtask/src/reach.rs` 421 to 435). The guardian starts two kinds of process: Core's generations, and, only when recording is on, at either level, one recording process for the whole run; Core's shell starts the rest, as before.

**Its panics.** A panic on any of its threads ends the recording process: its panic hook logs the panic and aborts. Reason: a frame thread that died by a panic would leave `video_running` set with no video, and no other thread sees a panic in time to reset it; an ended process is seen by the guardian's read of its handle, which hands later generations `RecorderFailed` (below), and its folder is finished by the finalize command, as at any crash.

**Its logging.** It is one of logging's binaries (logging-latency.md 3.1, a one-line correction there): `verbatim_process::log::start` is its first call once its command line is parsed, and it writes its log to the standard error the guardian hands it, the guardian's own, as Core does (logging-latency.md 3.3), through the handle it inherited, which stays valid after the guardian ends. So under the harness its lines are in `stderr.log` beside the guardian's and Core's. Its panic hook writes logging's direct line there (section 3.8; logging-latency.md 3.5), which fails a run, and aborts; its deliberate end, after `recorder.jsonl` is renamed, calls `log::finish(recorder::quit())`, its recorder being off (section 8.2). It keeps no recording log of its own: `recorder.jsonl` is its account.

**Its start.**

- The guardian, once it holds the instance pipe, takes the folder (section 3.10): it creates the folder, or finds it existing and empty, then creates its own log's first segment, `guardian-1.jsonl`, in it with `CREATE_NEW`, which succeeds for one creator only, so the take is atomic; a folder that holds anything else once `guardian-1.jsonl` is created, or whose `guardian-1.jsonl` already exists, is not taken: the guardian deletes the `guardian-1.jsonl` it made, if it made one, so a declined folder is left as found, and starts with recording off (section 3.10). On a take, its recorder starts over that segment (section 3.10).
- It then starts the recording process before Core's first generation. The recording process's command line is internal, and parsed once at its start into `RecorderStart { folder: Folder, level: Level, guardian: Process, ready: Event, video_running: Event }`: the handles are inherited through `PROC_THREAD_ATTRIBUTE_HANDLE_LIST`, as the guardian hands Core its events (guardian.md 25), the guardian's own process opened for `SYNCHRONIZE`. `ready` and `video_running` are manual-reset events, so a read never consumes them. It takes the clock's offset as every process the guardian starts does (`VERBATIM_CLOCK_OFFSET_US`). A malformed command line ends it with a start failure. No pipe joins it to the guardian, and no message of Core's protocol is added.
- Its first act is to create `recorder.jsonl.part` in the folder with no sharing, and to hold that handle until it is done: the handle is the folder's one token of a finalizer, which the finalize command must take (below).
- The guardian puts it in no job of its own: not a generation's, so a Core restart never touches it, and none that closes with the guardian, since it must outlive the guardian to finish (Dickson, 2026-12-09). It stays in whatever job the guardian runs in, since a process is placed in every job of its parent's chain and asks for no breakaway: none for a user's launch, and the agent's launch job under the harness, which allows no breakaway and which the harness waits out after `recorder.jsonl` (section 1). The recording process puts ffmpeg in a job of its own, `KILL_ON_JOB_CLOSE`, so ffmpeg never outlives the recording process.
- At the `detailed` level it sets `ready` once it holds its token; at the `video` level it starts the video (section 7.5) and sets `video_running` once the first frame is in ffmpeg, then `ready`; if the video cannot start within 30 s it sets `ready` alone and goes on as at `detailed`.

**The guardian's wait for it.** The guardian gains one phase before Core's first generation, `AwaitingRecorder { recorder, deadline }`, entered once the recording process has started and the instance pipe listens, and left for `Starting` (guardian.md 8) when `ready` is set, the recording process exits, or the deadline passes: 5 s at `detailed`, the token's creation with its margin, and 35 s at `video`, the recording process's 30 s for its first frame plus 5 s of margin, by guardian.md 12's rule that every limit is longer than everything inside it plus a margin. Its wait is the instance pipe's event or a replacing launch's handle, `ready` and the recording process's handle, with the deadline as the timeout. In it, the guardian answers as in `Starting`, against the guardian on main (`crates/verbatim-guardian/src/run.rs`):

- A launch's `Replace` is answered `Replacing`, and the guardian exits with no Core started, as it hands over in `Ending`, so a user can always restart a Verbatim stuck while it starts by launching it again, such as from its desktop icon (Dickson, 2026-12-09). The wait itself stays, so a recording that cannot start is known before Verbatim speaks (Dickson, 2026-12-09).
- `WM_QUERYENDSESSION` marks the session as one that may end, and the phase is unchanged; `WM_ENDSESSION` with the end cancelled marks it going again, unchanged.
- `WM_ENDSESSION` with `ENDSESSION_CLOSEAPP`, Restart Manager's close, exits the guardian with no Core started, as it exits a held restart; `WM_ENDSESSION` that ends the session exits the guardian at once, as in every phase. Either way the recording process sees the guardian's end and finalizes a folder that holds the guardian's log alone.
- A resume from sleep changes nothing.

A recording process that exits or sets no `ready` in time is written in the guardian's log, and Core starts all the same, handed `RecorderFailed`: each process still writes its own log, and the folder is finalized afterwards by the finalize command (below). With recording off, the guardian enters `Starting` at once, as built.

**What each generation is handed.** At each Core generation's start the guardian reads, at that moment, whether the recording process's handle is still unsignalled and, at `video`, whether `video_running` is set, and hands `CoreRecording::On` with `Recorded` (section 3.10): `RecorderFailed` if the recording process is not running or never set `ready`; else `Detailed` at `detailed`; else `Video` if `video_running` is set and `VideoFailed` if not. The recording process resets `video_running` when its video stops for any reason, before it does anything else, and its end resets nothing but is seen by the handle's read, so a generation is never handed a video that had ended when it started; a video that fails just after the read is announced as video for that one generation (limit 18). Reason: one fact, whether the video runs, has one owner, the recording process, and the guardian judges it by reading it when it decides, never from a copy.

**While Verbatim runs.** The recording process does nothing for the detailed recording: every process writes its own log (section 8.1), and no log is finalized while Verbatim runs. The guardian writes its own log, through its recorder, as it learns each fact: each generation's start; the exit code of each process it learns of, raw, from the process handles it opens (guardian.md, "Every exit is learnt from process handles"), keyed by the process's id and its creation time; each generation's end and why (quit, crash, hang, restart); and the recording process's exit code, the first time a generation's start or the guardian's exit reads its handle signalled. The recording process's handle is in no wait once Core's first generation has started: reading it at those moments is all the guardian needs, so the guardian's waits while generations run are unchanged. A child that exits while its generation runs, such as an outpost Core restarts, is learnt by Core's shell, whose log records its exit code in the process calls that read it, with the creation time that keys it; the guardian learns only the processes left at a generation's end. If the guardian's recording stops, because its next segment could not be made, its recorder writes `stopped` with the error and the guardian logs it at warn; the other processes record on, and finalizing writes `unknown` for an exit code it cannot find.

**How the recording process learns every log has ended.** It waits on the guardian's process handle. The guardian ends only after its last generation is gone, by waiting it out (guardian.md 7), or by its death, which ends that generation through kill-on-close (guardian.md 5); either way every process that writes a log has ended or is ending. Each log's `process` line holds its process's id and its creation time, raw, as the process read it of itself (`GetProcessTimes`). The recording process opens each log's process by id, and parses the outcome into one of three:

- Ended: the open fails with `ERROR_INVALID_PARAMETER`, which is what `OpenProcess` gives for an id no process has, or it opens a process whose creation time differs, since an id reused later names a process made later, or the process opened has exited.
- Running: it opened the log's process, which has not exited; it waits for it.
- Unknown: the open fails in any other way, such as access denied. The log is left unfinalized and named in `recorder.jsonl` with the error, never taken as ended.

The wait for the running ones has one deadline, `TERMINATED_BOUND` (2 s, guardian.md 12) plus 3 s from the guardian's end, shared by every log. A log whose process is still running at that deadline is left unfinalized, and the recording process names it. Reason: the end of the guardian is the one moment every writer is known to be ending, and it is seen through a handle the recording process holds, with no message from a guardian that may have died.

**Finalizing**, in one path for every end: a quit, a replacement, the end of the session, Restart Manager's close and the guardian's death all end the guardian, and the recording process then:

1. At the `video` level, stops the video (section 7.5) first, so its duplication is released at once.
2. For each log, the guardian's among them, and, once extensions record (the extensions phase), each extension host's subfolder's, once its process has ended: skips a log that already ends in a whole `end` line, since it was finalized before; deletes each segment that holds no line, a next segment prepared ahead among them (section 8.2); cuts the last segment that holds lines to its bytes written, ending at the last whole line, with the loader's own rule (section 6.1), so no segment keeps its 64 MiB of zeros; writes `cut` where a torn line was; and appends an `end` line with the process's exit code (section 6.2), the guardian's read from its handle. A normal quit has also ended each log with a `stopped` line, written by the process itself.
3. If every log is finalized, seals the folder (section 6.1): writes the logs into `recording.sqlite` and deletes them. If sealing fails, or a log was left unfinalized, the logs are kept as they are, and `recorder.jsonl` says why.
4. At the `video` level, joins the video with the sound files, unless `video.mp4` exists already (section 7.5); once the join succeeds, it deletes the sound files and `video-capture.mp4`, and keeps them only if it fails.
5. Writes its outcome, every log finalized or left and why, the seal's outcome and the join's outcome, into `recorder.jsonl.part` through the handle it has held since its start, renames it to `recorder.jsonl` through that handle, and exits. `recorder.jsonl` therefore exists only once the recording process is done, and is the harness's evidence of it.

So finalizing is safe to run again over a folder it finished in part: a finalized log is skipped, a sealed folder's leftover logs are deleted (`seal_folder`), and a finished video is not joined again.

**No bound.** The recording process's finishing has none: it stops the video, finalizes, seals and joins, however long each takes, since a recording cut short by a limit loses what it was made for (Dickson, 2026-12-11). Only the harness's wait for `recorder.jsonl` is bounded, by the run's length (below). Nothing of Verbatim waits for it: the guardian has exited and released the instance pipe as guardian.md 3 says, unchanged, so a new Verbatim starts at once, with its own folder and its own recording process, and the two never share a file. Two recorders may duplicate the screen for a moment while the old one stops; Windows allows four duplicating processes a session ([`IDXGIOutput1::DuplicateOutput`](https://learn.microsoft.com/en-us/windows/win32/api/dxgi1_2/nf-dxgi1_2-idxgioutput1-duplicateoutput)).

**Its threads.** The **main thread** waits on the guardian's handle and runs finalizing; at the `video` level, the **frame thread** copies the screen and feeds ffmpeg (section 7.5). The main thread stops the frame thread by a message on a channel, which the frame thread reads without waiting at each slot, and learns its end on a second channel; no flag is shared between them.

**One writer per file.** the guardian's log the guardian, until finalizing; each log its process, until finalizing; `video.jsonl` the recording process's frame thread; `recorder.jsonl.part` and `recorder.jsonl` the recording process's main thread, or the finalize command that took the token; `recording.jsonl` the finalizer that seals; `video-capture.mp4` the capture's ffmpeg; `video.mp4.part` the join's ffmpeg, renamed only by the finalizer; each sound file its Core generation's writer thread. Finalizing writes into a log only after its process has ended.

**The finalize command.** A folder left unfinalized, by the recording process's death, the session's end before it finished, or a recording process that never started, is finalized afterwards by `verbatim-recorder.exe --finalize <folder>`, which nothing runs by itself: whoever holds the folder runs it, Dickson or the harness, and how a user's folder is finished is decided when recording is exposed to users (section 7.2). It runs the same finalizing, steps 2 to 5, without waiting on a guardian:

- It takes the folder's token first: it opens `recorder.jsonl.part`, creating it if it is missing, with no sharing. A sharing violation means a live recording process or another finalize command holds the folder, and it refuses, naming it; so one finalizer works on a folder at a time.
- It refuses a folder whose `recorder.jsonl` exists, which is done.
- It never waits: it parses each log's process as above, and if any is running or unknown, it refuses and names each, finalizing nothing. Run again once they have ended, it finishes the folder.

It does not exist yet: the recording process's build adds it, with the recording process, and ships it with Verbatim, so a user's folder can be finalized without the repository. The loader reads an unfinalized folder by the same rule all the same (section 6.1), reporting it unfinalized, so a folder is readable before it is finalized.

**The folder.** The one `--record-folder` names (section 3.10). It is checked before a launch asks a running Verbatim to replace itself, and taken by `guardian-1.jsonl`'s creation once the launch is the guardian, so one folder holds one run. Each Core generation writes its processes' logs into it, named by role, process id, generation and segment (section 6.1), so a restart neither splits nor mixes the recording, and a replay of the folder replays each generation from its own start.

- No zip is made. The end-to-end harness reads the folder's sealed `recording.sqlite` (section 6.1), so a zip would add a step for nothing it needs. Recommended: drop it; a zip, if users need one, is decided with how they send a recording.

### 7.4 For Dickson

`cargo xtask recording open <folder>`: checks out nothing, refuses a recording whose commit is not the tree's and names it, reads its sealed `recording.jsonl`, or seals the folder first by the same `seal_folder` if no finalizer did, runs the exact replay, and prints the departures, misses, panics, open calls at the end (hangs and crashes), and a timeline per thread around each. The same command answers queries a recording can answer without replay, such as an MSAA event's lateness, since every event's Windows time and arrival time are recorded.

### 7.5 The video level

Built in the writers' build (Dickson, 2026-12-10), for runs on the rewrite; a run on the old app keeps the harness's own capture until the old app's deletion (section 1).

The recording process (section 7.3) copies the screen on its frame thread, feeds ffmpeg, gets Verbatim's audio from Core's sound files, joins them and finalizes the video (Dickson, 2026-12-09). There is no separate screen-copying helper: Desktop Duplication reports its failures as errors, which the frame thread handles, and a driver crash that ends the recording process is judged rare; it leaves a folder the finalize command finishes (Dickson, 2026-12-09). Every run, demonstrations included, uses one live encoding; there is no lossless capture and no slow encode (Dickson, 2026-12-09).

**ffmpeg.** The recording process starts `ffmpeg.exe` from its `PATH` in its own job, with the encoder arguments of section 1 and raw frames on its standard input at 15 frames a second, through a pipe whose buffer is far smaller than one frame.

**The start instant.** The frame thread duplicates the screen and takes the first frame with a present time: `AcquireNextFrame` gives `DXGI_OUTDUPL_FRAME_INFO.LastPresentTime`, "The time stamp of the last update of the desktop image. The operating system calls the QueryPerformanceCounter function to obtain the value", and 0 when only the pointer moved ([`DXGI_OUTDUPL_FRAME_INFO`](https://learn.microsoft.com/en-us/windows/win32/api/dxgi1_2/ns-dxgi1_2-dxgi_outdupl_frame_info)), so the thread takes the first frame whose value is not 0. That counter is the one the shared clock reads, so the value converts to the shared clock exactly by the header's offset and frequency. That present time is the video start. The thread writes the first frame into ffmpeg's input; its write completes only once ffmpeg has read all of it but the pipe's small buffer, which is the evidence that ffmpeg is taking frames. It then writes `video_start` in `video.jsonl`, sets `video_running`, and the main thread sets `ready` (section 7.3). The guardian starts Core's first generation only after `ready`, so no line of Verbatim's processes comes before the video start. Sealing writes the video start in the header, so `cargo xtask recording open` and the harness's reports give each line's place in the video, at t minus the video start.

**The frames.** Slot k is due at the video start plus k × 1,000,000 / 15 microseconds on the shared clock, computed from k each time, so no rounding builds up. The frame thread waits for each slot's due time on a high-resolution waitable timer (`CREATE_WAITABLE_TIMER_HIGH_RESOLUTION`) set from the shared clock in microseconds, not the agent's millisecond `Pacer`, which stays in the agent. At each slot it writes the newest frame the compositor presented, or the last again. The truth of each frame:

- A frame presented at time P is in the video from the first slot due at or after P, so it shows up to one interval late, 67 ms, never early.
- When ffmpeg falls behind and the pipe holds a write past the next slot's due time, the thread writes a `video_late` line with the slot and how late its write was, and then writes the newest frame for each slot it missed, so the video never stretches: a frame written for a late slot shows the screen up to that lateness after the slot, and the line says so.
- The pointer is not drawn, as today.

**A failure while running.** Duplication lost and not regained, or ffmpeg exited: the frame thread resets `video_running`, writes `video_end` with the error and ends; the main thread joins what was captured at the end. Later generations are handed `VideoFailed` (section 7.3). A panic on the frame thread ends the recording process (section 7.3, "Its panics").

**The audio.** Recommended, and chosen (Claude, 2026-12-09): each Core generation's sound file, read by the recording process at its finalizing, over the audio streamed to it as it plays.

| | Each generation's sound file, read at the end | The audio streamed to the recording process |
| --- | --- | --- |
| What it adds | nothing: the tap and its writer thread exist today (`WavRecorder`) | a pipe from each Core generation to the recording process, its connection at each generation's start, and a ring in Core that drops when the recording process is slow, since Core must not wait on it |
| A Core crash | the generation's file is valid to its last write, since `WavRecorder` rewrites the header after every write; the restart's gap is silence in the join | the stream's unsent buffer is lost, and the next generation connects again |
| A recorder crash | the sound files are whole, since Core writes them; the finalize command joins them | the audio since the last write to disk is lost with it |
| Sync | each block placed from the file's start, on the clock of the one start reading, with 20 ms of slack | the same, with each block's time sent beside it |

**The sound file.** Core's shell reads the shared clock once as the mixer first opens its device, and hands that reading, the file's start, to `WavRecorder` with the device's format. `WavRecorder` takes its own `Instant` at once after it and places every block from that `Instant`; both read `QueryPerformanceCounter` on Windows, so the two differ by the time between the two reads, under a microsecond, which the build measures. It then creates `speech-core-<pid>-<generation>.wav` and writes a valid header at once, before any audio: 60 bytes, `RIFF` and its size (52 plus the data's bytes), `WAVE`, the 24-byte `fmt ` chunk of 16-bit PCM in the device's rate and channels, a chunk of its own, `vbst`, of 8 bytes, holding the start in microseconds on the shared clock, and `data` with its size, 0 at creation. Players and ffmpeg skip a chunk they do not know. Every later write rewrites the two sizes, as `write_header` does today for its 44 bytes. So the start is held once, in the file it describes, and a file is valid from its creation. The `.start` file and its Unix milliseconds go.

**Stopping and joining**, within finalizing (section 7.3):

1. The main thread sends stop to the frame thread, which resets `video_running`, closes ffmpeg's input, waits for ffmpeg to exit, however long it takes, writes `video_end` with the frames written and how the capture ended, releases its duplication and ends.
2. After the logs are finalized, the main thread lists the folder's sound files, reads each one's `vbst` start, and skips, naming it in `recorder.jsonl`, any file shorter than 60 bytes or whose header is not valid, and any file with no audio. It runs ffmpeg once more into `video.mp4.part`, to its end:
   - no sound file left: the video alone, as `mux_args` makes it today without audio;
   - one or more: each file through `adelay=delays=<n>S:all=1`, n the start minus the video start in the file's own samples, never negative since every generation starts after the video, then, for more than one, `amix=inputs=<count>:normalize=0:duration=longest`, so no file is scaled; generations never overlap, since each is waited out before the next starts (guardian.md 7), so the mix adds silence to sound and changes no sample; one AAC track at 128 kb/s;
   - the video copied, never encoded again, with `+faststart`; so the join takes seconds, the time to encode the audio.
3. On success the main thread renames `video.mp4.part` to `video.mp4` and deletes `video-capture.mp4` and the sound files; on a failure it deletes the part file and keeps the capture and the sound files, and ffmpeg's own log, `video-join.log`, holds why. `recorder.jsonl` records the outcome. A folder whose `video.mp4` exists is not joined again.

**What the folder holds when something fails.**

| Event | The video | The detailed recording |
| --- | --- | --- |
| Core crashes or is restarted | goes on; the dead generation's sound file is whole to its last write, and the gap before the next generation's file is silence in the join | finalized by the recording process at the end |
| The video fails while running | `video_end` with the error; what was captured is joined at the end; later generations are handed `VideoFailed` | unaffected |
| The video cannot start within 30 s | none; the recording process writes `video_end` with why and sets `ready` alone; Core starts handed `VideoFailed` and says so (section 7.6) | unaffected |
| The guardian dies | goes on until the recording process sees the guardian's end, then is stopped and joined as at a quit | finalized; the exit codes the guardian had not written are `unknown` |
| The recording process crashes or panics while Verbatim runs | ffmpeg ends with the recording process's job, so `video-capture.mp4` may lack its last one to two seconds (the killed encoder's buffered fragment, section 1); nothing is joined; the guardian reads the recording process's end at the next generation's start or its own exit, writes it in its log, and hands later generations `RecorderFailed`, and starts no second recorder, since a second video start would split the video | the logs go on being written, and the finalize command finalizes them and joins the sound files after Verbatim ends |
| The recording process crashes while finalizing | as at a crash | what it had finalized stays; the finalize command finishes the rest |
| The session ends before the recording process is done | as at a crash, when Windows ends the recording process | left as written, read as unfinalized, until someone runs the finalize command (section 7.3) |
| The join fails | `video-capture.mp4` and the sound files kept | unaffected |

The harness fails the scenario, but for a restart the scenario caused, on no `recorder.jsonl` within its wait, no `video.mp4`, a `video_end` that is not closed, or a log left unfinalized.

**The harness's waits.** The recording process is in the agent's launch job (section 7.3), so the harness waits for it before anything that waits for that job to empty or ends it (section 1). A quit waits for Verbatim's exit within `QUIT_TIMEOUT` (30 s, `crates/verbatim-e2e/src/scenario.rs` 156 and 2768), unchanged, since the guardian exits as before; it then waits for `<folder>\recorder.jsonl` with the agent's `wait_for_file` (`crates/verbatim-e2e/src/agent_client.rs` 784) within a twentieth of the run's length, the join's measured rate (23.8 to 32.8 times real time over the five recorded scenarios), plus 120 s for the video's stop, finalizing and sealing (`finish_timeout`, `crates/verbatim-e2e/src/run_recording.rs`; Dickson, 2026-12-11), and only then runs `children_shut_down_cleanly`'s wait for the job to empty, and copies the folder. `replace_verbatim` waits for the replaced Verbatim within `QUIT_TIMEOUT` as today (2625), then for the replaced folder's `recorder.jsonl` within the same derived wait, then for the replaced job to empty (2638). `end_by_pid` ends each guardian alone, waits for its folder's `recorder.jsonl` within the same derived wait, and only then ends the job (section 1). `xtask demo` runs the suite and so waits the same.

**The guardian's wait.** The built guardian keeps 7 of the 63 handles of its `MsgWaitForMultipleObjectsEx` for its own, waiting on at most `MOST_WATCHED`, 56, of a dead generation's processes (the built guardian's `logic.rs`, guardian.md 5). In `AwaitingRecorder`, before the first Core exists, it waits on the instance pipe's event or a replacing launch's handle, `ready` and the recording process's handle: 3. In every later phase its wait is as built, at most 5 of its own in `Starting` (the pipe's event or a launch's handle, Core's process, `started`, `exiting`, `snapshot_wanted`), since the recording process's handle and `video_running` are only read, when a generation starts and at the guardian's exit. The deadlines are the wait's timeout, as built.

**Where the files go.** Into the recording's folder only. The suite names `<run directory>\recording`, its run directory being `target/e2e-stage` in a local run and the folder `--verbatim-dir` names in a remote one, and `<run directory>\recording-2` for `replace_verbatim`'s second start; it empties each through the agent before the launch that names it, as `Recording::start` deletes an earlier video today, and copies them to `target/e2e-artifacts/<scenario>/recording/` and `recording-2/`. `target` is ignored by Git, and the history copy of a run (`crates/verbatim-e2e/src/artifacts.rs` 238 to 256) copies only the files at the top of a scenario's folder, so it keeps no recording, as it keeps no video today. A video enters the repository only through `cargo xtask demo`, which copies the run's `video.mp4` into `videos/tests` or `videos/demos` when someone asks for one (`videos/readme.md`).

**CI's artifacts.** The upload step (`ci.yml` 586 to 624) uploads every file under each scenario's folder, now including `recording/`, as one artifact per scenario with `compressionLevel: 0`, since the videos are compressed already. The recording's logs are trimmed by finalizing (section 7.3), but JSON is not compressed, so a scenario's artifact grows by its logs' size, which section 8.3 measures, and by the sound files, 16-bit PCM in the device's rate and channels, as large as today's `verbatim-audio.wav`, which they replace. If the logs make the upload slow, the step compresses the `recording/` files and leaves the videos uncompressed, a choice for the build once the figure is known.

**Cost.** The recording process's processor time, ffmpeg's and the tap's are measured at the `video` level with section 8.3's figures. At the `detailed` level the recording process only waits, on one handle, until the guardian ends. The guardian gains a process handle and two events, waits on the recording process's `ready` only before Core's first start, for at most 35 s at `video` and 5 s at `detailed`, and never waits for the recording process's end.

### 7.6 The announcement at start

With recording on, Verbatim says at its start "Recording enabled" at the `detailed` level, and "Recording with screen and audio capture enabled" at the `video` level (Dickson, 2026-12-09).

- The words are messages in `crates/verbatim-i18n/i18n/en/verbatim.ftl`, `recording-enabled` and `recording-video-enabled` (the names: Claude, 2026-12-09).
- Every Core generation says it, restarts included, after the start sound and before the focus (Dickson, 2026-12-09). Guardian.md's 1-second restart budget does not count it, since the budget is there to keep restarts prompt (Dickson, 2026-12-09): it is measured to the focus utterance's first audio frame less the announcement's playing time, which the latency line gives. Guardian.md 2.5's "There is no announcement of the restart" and section 10's budget are rewritten to say so (section 1, documents).
- Core says it, since it owns speech. Its shell, which already depends on `verbatim-i18n` (`crates/verbatim-core-shell/Cargo.toml` 24), resolves the words from the level it was handed and gives them to Core's reducer in its start, as an input: the shell writes them in a `send` line before Core's thread starts, and the reducer's first `take` names it, so the words are a recorded input like any other (section 3.5) and the completeness check holds. The reducer holds them as one state value, owed until the first focus it commits, which says them after that focus's cancel and before the focus's own speech, in the same job, and then owes nothing, so a later focus never repeats them. Reason: NVDA's `event_foreground` cancels speech as the first focus is taken (`NVDAObjects/__init__.py` 1382 to 1388), so words spoken before that focus are cut; spoken after the cancel, nothing cuts them, and the order is the start sound, the announcement, then the focus (Claude, 2026-12-11). Core's startup always commits a focus before it says it is ready (`docs/design/live-focus.md`, section 6.9), so the words are always said. It says the level Core was handed. A failure to start recording is said, not hidden (Dickson, 2026-12-09): where the `video` level was asked and the video did not start, or has stopped, Core says "Screen and audio capture failed; recording without video"; where the recording process failed to start, or set no `ready` in time, Core says "Recording failed to start", and each process's own log still records, for `--finalize` afterwards. The guardian hands Core which of these holds as `CoreRecording`'s `Recorded` (section 3.10), so Core says it without asking. The messages are `recording-video-failed` and `recording-failed` (Claude, 2026-12-09). The writers' build adds all four.
- It does not hold readiness up. Readiness is said once the hook, the filter, Core's own outpost and the committed focus hold (`crates/verbatim-core-rewrite/src/machinery/reducer.rs` 1633 to 1649); the announcement is only queued, before the focus's speech.
- The start sound comes before it: the rewrite's Core plays it before anything else it plays or says (`crates/verbatim-core-shell/src/shell.rs` 675).
- The speech of each start, at the `video` level:
  - The first start: the start sound, "Recording with screen and audio capture enabled", then the focus, the desktop in the suite.
  - A restart after a crash or a hang: the start sound, "Recording with screen and audio capture enabled", or "Screen and audio capture failed; recording without video" if the video has stopped, then the focus.
  - A second start that replaces the first (`replace_verbatim`, `crates/verbatim-e2e/src/scenarios/verbatim_lifecycle.rs` 29): the first Verbatim stops with no exit sound (guardian.md 3.3) and says nothing more; the second says the start sound, "Recording with screen and audio capture enabled", then the desktop.
  - At the `detailed` level the same, with "Recording enabled"; with recording off, no announcement.
- The harness's `startup_speech()` (`crates/verbatim-e2e/src/registry.rs` 628 to 637) gains the announcement for a recorded run on the rewrite, after the start sound, and its comment that Verbatim speaks no start message changes. `replace_verbatim`'s second start asserts the same `startup_speech()` (`verbatim_lifecycle.rs` 31), and the restart scenarios guardian.md 11 names assert the announcement after each restart's start sound.
- NVDA has no such message. The difference is Dickson's ruling, and goes in the parity ledger as ruled (Dickson, 2026-12-09).

## 8. Cost and measurement

### 8.1 Where a line is written

Each process has one recorder: a `std::sync::Mutex` over its log's sink, a memory-mapped segment of its log file (section 3.8 gives the lock's kind and its check). A line's content is encoded as JSON on the thread that writes it; under the lock, the time is read and the line copied into the segment. No line makes a file write, and no line's thread makes a page's first touch: the segment thread touches every page of a new segment while it makes it, before it answers `Make`, so the appender receives a segment already faulted in, and the segment thread never uses a segment it has handed over (section 8.2). This keeps decision 1's rule, approved by Dickson, that no root waits on I/O at a first touch, without a second thread using a segment. The kernel is entered on the writing thread at two points only:

- Once per segment, when it is half used, the appender posts the request for the next segment on the segment thread's channel, which may wake that thread (section 8.2).
- A write to a page Windows has trimmed from the process's working set under memory pressure faults again; it may wait on I/O, and a thread waiting on the lock, a root among them, waits with it. It is measured (section 8.3) and a limit (limit 16).

Reason for one lock: a plain lock (CLAUDE.md, "Write no concurrency by hand"), held for a copy; a lock per thread or per-thread chunks is the mechanism to add only if the measurement shows contention misses the budget. The hook thread and the audio thread never take it (section 3.3).

Writing into a file's mapping survives the process: pages written are in the system's cache and are written to the file when the process dies, whatever kills it (section 10).

### 8.2 Segments

A log is a sequence of 64 MiB segment files, each created at full size and mapped whole: `<role>-<pid>-<generation>-<segment>.jsonl`, and the guardian's `guardian-<segment>.jsonl` (section 6.1). Reason for segments made by another thread: creating and mapping a file is I/O, which no root may do (logging-latency.md 3.4). The Windows sink holds the current segment and the next one's state, inside the recorder's lock with the rest of the log's state (`Writing.sink`, `crates/verbatim-recording/src/recorder.rs` 207), and hands work to the process's segment thread, which makes, touches and unmaps segments ahead of need (Dickson, 2026-12-10; logging-latency.md 3.4). Reason for a thread of its own, not the log's writer: logging's writer is `tracing-appender`'s, whose queue carries lines only and drops past its bound, and segment work may never be dropped.

```rust
// verbatim-process, recording.rs: the Windows `Sink`, inside the recorder's `Mutex<State>`.
pub struct Segments {
    current: Mapped,            // verbatim_win32::segment::Mapped: the file, its view, and how much is written
    number: NonZeroU32,         // the current segment's number in its log
    next: Next,
    server: Sender<SegmentWork>, // the segment thread's channel, unbounded; the sink holds its only sender
    names: SegmentNames,        // the folder and the log's id, which name each segment
}

enum Next {
    Idle,                     // not asked: the current segment is less than half used
    Asked(Receiver<Made>),    // asked: the answer waits in its channel until taken
}

type Made = Result<Mapped, String>;

// verbatim-process, recording.rs: the segment thread's one input.
enum SegmentWork {
    Make { path: PathBuf, answer: SyncSender<Made> },  // create new at 64 MiB, map whole, touch each page, answer
    Retire(Retired),                                    // unmap and close what the sink gives back
}

enum Retired {
    Mapped(Mapped),          // a filled segment, or the current one at a stop
    Asked(Receiver<Made>),   // at a stop, a request's receiver: the segment thread takes its answer and unmaps it
}
```

**The segment thread.** One per recording process, named `verbatim-segments`, of `verbatim-process`'s `recording` module, private to it: no code outside the module can send it work, since `SegmentWork` and the sender are the sink's alone.

- **What it owns.** The receiving end of its channel; each segment while it makes it, until it sends it in `Make`'s answer; and each `Retired` it takes, until it has unmapped and closed it. It holds no lock, takes no stamped item, writes no line of the recording and calls no application, so it is not a recording thread and has no `thread` line. It may log, as any thread may, through logging's writer.
- **Its start** (amended, Claude, 2026-12-10). The process's starting thread first creates its log's first segment file with `CREATE_NEW`, `segment::create_new`, which gives the file created and opened, `NewSegment`; for the guardian this creation is the folder's take (sections 3.10 and 7.3), and the take's check that the folder holds nothing else is made on that file before anything is mapped or any thread spawned, so a declined take maps nothing and the starting thread deletes the file itself. Then `Segments::start(first, names)`, before `Recorder::start` (section 3.10), takes that file: it sizes, maps and touches it on the starting thread, which may wait on I/O since no root runs yet, then makes the channel and spawns the thread with the receiver, and returns the sink holding the sender. The thread starts only in a recorded run, since only a recorded run calls `Segments::start`; a process with recording off has no segment thread. A first segment that cannot be sized or mapped, or a spawn that fails, is the recorder's failure to start (section 3.10, limit 21): the starting thread unmaps what it mapped and deletes the file, and the process runs with `Recorder::off()` and logs why at warn. A `Recorder::start` that fails over a sink already made drops the sink, whose `Drop` retires its segment on the thread as at any stop.
- **Its loop.** It blocks on its channel's `recv` while it has no work, which is the only wait anyone has on it, and serves each item in the order sent: `Make` creates the file with `CREATE_NEW` at its full size, maps it whole, writes a zero once to each of its pages, and sends `Ok(mapped)`, or `Err` with the error, a name that exists already among them (section 6.1), through the request's `SyncSender`, a channel of one slot that this one send fills, so the send never blocks; `Retire(Mapped)` unmaps the view and closes the file; `Retire(Asked)` takes the answer with `try_recv` and unmaps the segment it holds, if any.
- **Its channel.** `std::sync::mpsc`, unbounded: a send never blocks and never drops its item; it fails only once the thread has ended, and then hands the item back to the sender, whose drop unmaps it on the sending thread. Every send is made by the sink under the recorder's lock: `Make` once per segment when the current one is half used, and `Retire` once per filled segment, and at the stop.
- **Its end.** It ends when its channel's every sender is gone, its `recv` answering `Disconnected` once every item sent before is served. The sink holds the one sender, so the thread ends with the sink: at the recorder's stop, a quit, a failure or the process's end, once it has retired what the sink's `Drop` sent it. Nothing joins it and nothing waits for its end: a process that ends while it is still making or unmapping a segment loses nothing, since the lines already copied are in the system's cache and the segment being made holds none, and finalizing deletes a segment that holds no line (section 7.3).
- **Which threads never wait on it.** Every recording thread, roots among them: each only sends on the unbounded channel and reads `Make`'s answer with `try_recv`, under the recorder's lock. No thread joins it, calls `recv` on a request's answer, or holds a lock it takes. The hook thread and the audio thread never touch the sink at all (section 3.3).
- **When it falls behind.** A disk slower than the lines leaves `Make` unanswered when the current segment fills: the appender's `try_recv` finds `Empty`, the line is lost and counted, and each later line tries again, until the answer comes and a `gap` line counts what was lost (below). The thread is never told to hurry and no line waits for it. The request is made at half the segment, so the thread has the time of 32 MiB of lines to answer.
- **When it fails.** A segment it cannot make is answered `Err`, which stops recording at the take with `stopped` and the error; the segment thread writes the one warn line of the process's log for it as it answers (logging-latency.md 3.2), and the stopping thread writes none (Claude, 2026-12-10). A panic on it is a panic like any thread's: logging's direct line, then the process's own panic path (section 3.8), which in Core and the readers ends the process (`core_exit::install_panic_hook`, `shell::install_panic_hook`). Where the process lives on, as the guardian does, the panic drops the receiver and every request still in the channel, with their `SyncSender`s, so the appender reads `Disconnected` at its next take and recording stops with `stopped`; later sends fail and their segments are unmapped on the sending thread: in the guardian, its main thread, under the recorder's lock, unmaps the current segment's dirty 64 MiB view once, at the stop, since a recording that has stopped sends nothing more (Claude, 2026-12-10).

The sink's rules:

- **Asking.** When an append leaves the current segment half used and `next` is `Idle`, the appender makes a channel of one slot, sends `Make` with the next segment's name and the channel's `SyncSender`, and keeps the `Receiver` in `Asked`. The send is a plain channel send under the lock, which never blocks; it may wake the segment thread, once per 32 MiB of lines.
- **A line that does not fit while `Idle`** (Claude, 2026-12-10): a line longer than the room left, offered while the current segment is still under half used, finds `next` `Idle`: the appender sends `Make` as at asking, and the line is lost and counted, so the next line that does not fit takes the answer as below.
- **A line longer than a segment can hold**, 64 MiB less `recorder::STOPPED_ROOM` (Claude, 2026-12-10): it is lost and counted, whatever `next` is, and nothing is asked for it, since no segment could take it; the `gap` line before the next line written counts it.
- **Taking.** When a line does not fit the current segment's room, the appender, under the lock, calls `try_recv` on `Asked`'s receiver, which never waits. `Ok(Ok(mapped))` becomes the current segment and `next` returns to `Idle`; the filled segment is sent to the segment thread as `Retire(Retired::Mapped)`, so that unmapping it and closing its file, system calls, are made off the appending thread. `Empty` means the segment thread has not answered yet: the line is lost and counted, and the next line tries again (the gap, below). `Ok(Err(error))` or `Disconnected` fails the sink: recording stops with `stopped` and the error. A `Mapped` the segment thread has sent is no longer its own: the value moved with the send.
- **One answer path.** A request's `SyncSender` is its only answer. The segment thread answers it once. If the thread never serves it, which only its panic causes, the sender is dropped with the request, which the appender reads as `Disconnected`. A segment whose answer is never taken is unmapped when its channel is dropped, and its file, which holds no line, is deleted at finalizing (section 7.3).
- **A stop.** When recording stops at a failure, `halt` replaces the recorder's `Recording` state with `Stopped` under the lock, on the thread whose append met the failure (`crates/verbatim-recording/src/recorder.rs` 770 to 797), which drops the sink there; a quit does the same on the quitting thread. `Segments`' `Drop` makes no system call: it sends its current segment as `Retire(Retired::Mapped)`, and a pending request's receiver as `Retire(Retired::Asked)`, to the segment thread, then drops the sender, which ends the thread once it has served them. The thread serves its work in order, so it answered that request's `Make` before it takes the `Retire`, and its `try_recv` finds the answer or a dropped sender, never an empty channel. If the thread has ended by its panic, a send fails and the values drop on the stopping thread, which unmaps them.
- **A deliberate end.** The log's `stopped` line is written before the end's `log::finish` (logging-latency.md 3.4) by the types: the free function `recorder::quit() -> Quit`, on the process's installed recorder, writes `stopped`, or nothing when the process does not record, and returns `Quit`, which `log::finish` takes. `Quit` has no other constructor and `Recorder::quit` becomes private, so no code makes the token without stopping the installed recorder. `stopped` is written into the room every segment keeps (`recorder::STOPPED_ROOM`), so it needs no new segment; a line another thread appends after the quit writes nothing, since the recorder has stopped, so no line needs a segment once the segment thread has ended.

The segment thread's tables, for this part only (REVIEW.md, "Reviewing a design"):

| Type | Invalid value it can hold | Why a type cannot remove it |
| --- | --- | --- |
| `SegmentWork::Make` | a path whose file exists | The file system is outside Verbatim: `CREATE_NEW` refuses it, and the answer is `Err` (section 6.1). |
| `Retired::Asked(receiver)` | none: the thread serves `Make` before the `Retire` that carries its receiver, so the answer is in the channel; a panic of the thread ends it before it takes that `Retire` | |
| `NewSegment` | a file whose folder holds other files | The folder is outside Verbatim: the guardian's take checks it on this file before mapping it (section 3.10). |
| `Next::Asked(receiver)` | a receiver whose sender the segment thread dropped | The thread is another thread: `Disconnected` is the sink's failure, and recording stops with why. |
| `Segments` | none: it holds the only sender, so its drop ends the thread | |

| Rule | What keeps it |
| --- | --- |
| The segment thread starts before the recorder, and only in a recorded run | `Segments::start` spawns it, and `Recorder::start` takes the `Segments` it returns; nothing else spawns it. |
| A request is answered before its `Retire(Asked)` is served | the channel's order: the sink sends `Make` before it can send that receiver back, and the thread serves in order |
| A segment's pages are touched before the appender receives it | the thread touches every page before it sends `Make`'s answer |
| A segment the thread sent is used only by the appender | `Mapped` moves through the channel; the thread holds it again only when it comes back as `Retire` |
| The thread ends only after serving everything the sink sent | `recv` answers `Disconnected` only once the channel is empty and every sender gone |

| Resource | May use it | May block on it | May drop it |
| --- | --- | --- | --- |
| The segment thread's channel | the sink sends, under the recorder's lock; the thread receives | the thread alone, in `recv`, while it has no work; no sender, since it is unbounded | the sink drops the sender at its stop; the thread drops the receiver at its end |
| A segment being made, or retired | the segment thread; the first segment, the starting thread until `Segments::start` returns | the segment thread, on the file's creation, mapping, touching, unmapping and closing; the starting thread, on the first's | the segment thread; one whose send failed, the sending thread: in the guardian after its segment thread's panic, its main thread, once, unmapping a dirty 64 MiB view under the recorder's lock |
| A request's answer channel | the thread sends once; the appender calls only `try_recv`, under the lock | neither | the appender once taken, or the thread at `Retire(Asked)` |

| Resource | Owner | Until |
| --- | --- | --- |
| The segment thread | itself, detached; started by `Segments::start` | the sink's drop and its last `Retire` served, or the process's end |
| The first segment's file, `NewSegment` | the starting thread, from its `CREATE_NEW` | `Segments::start`, which maps it, or its deletion by the starting thread at a declined take or a failed start |
| The current segment after the segment thread's panic, in the guardian | the sink, under the recorder's lock | the stop, when the guardian's main thread unmaps it there |
| The channel's sender | the sink, under the recorder's lock | the sink's drop, at the recorder's stop |
| A made segment | the segment thread, then the request's channel, then the appender | its retirement, served by the segment thread |

| Failure | Becomes |
| --- | --- |
| The first segment cannot be created, sized or mapped | the starting thread unmaps what it mapped and deletes the file; the recorder does not start, and the process runs with `Recorder::off()`, logging why at warn (limit 21) |
| The thread cannot be spawned | the same; nothing is spawned |
| `Recorder::start` fails over a made sink | the sink drops, and its `Drop` retires its segment on the thread |
| A later segment cannot be made, or its name exists | `Make` answered `Err`, and the segment thread's one warn line; at the take, `stopped` with the error |
| A line longer than a segment can hold | lost and counted; a `gap` before the next line written |
| The thread falls behind | `try_recv` finds `Empty`; lines lost and counted, then a `gap` |
| A panic on the thread | the process's panic path; if the process lives on, `Disconnected` at the next take and `stopped` |
| A send after the thread ended | the item comes back to the sender and is dropped there, unmapping its segment |

| Tool | Sequences it can produce that reality cannot | Real ones it cannot produce |
| --- | --- | --- |
| The sink's tests over a real temporary folder, with a test segment server on the test's thread holding the receiver in place of the segment thread, which answers a request, holds it past the fill, answers `Err`, or drops it; a line that does not fit while `Idle`; a line longer than a segment; a `Recorder::start` that fails over a made sink | a request dropped while the process records, which only the segment thread's panic does | a disk slow for real |
| The segment thread's tests over a real temporary folder: a `Make` answered with a touched segment of full size; a name that exists answered `Err` and the file unchanged; a `Retire(Asked)` after its `Make` unmapping the answer; the thread ending once the sender is dropped, its last `Retire` served | none: the real thread and files | a failure to map or unmap, which no test can force |

If the next segment is not ready when the current one fills (a slow or full disk), lines are dropped and counted, and a `gap` line is written once the next is ready. A process's replay stops at its gap, since what it lost is unknown, and so does any process that takes a stamp whose `send` was lost there; what came before replays. The loader accepts a `take` of a stamp lost in a gap after that gap, and refuses one of a stamp never written otherwise. Every line, written or lost, takes the next number in its log, so a number never names two lines; a `gap` line counts every line lost before it, a lost `gap` line included; and after a gap the loader accepts any reference to a line lost in it: a stamp's `take`, an answer to a lost `call`, and the lines of a thread whose `thread` line was lost. A full disk, or any failure to create or map a segment, writes `stopped` with the error and ends recording, with the segment thread's warning in the process's log; a gap writes no line in the process's log, since the recording's `gap` line holds it; Verbatim says nothing, since no reducer reads the recorder. Every segment keeps room at its end for the log's last lines, so `stopped` is always written (`recorder::STOPPED_ROOM`). A line a thread writes while its thread-local values are being destroyed, when it can no longer be numbered as its thread, is counted lost, and a count past the largest number stops recording with its reason.

### 8.3 The figures to measure

Measured with recording on and off, at the worst case, a terminal flood and a busy web page, once a scenario on the rewrite makes it (below):

- Time per line on the writing thread (encode and copy), and the lock's wait, by thread kind.
- Page faults on the writing threads, which the segment thread's touch should leave only to trimmed pages, and any that waited on I/O; the segment thread's time to touch a segment.
- Added latency per announcement, from the latency line's stages (logging-latency.md 4.3), at the 50th and 99th percentiles.
- The worker's processor time per event.
- Bytes per second of each process's log.
- The hook-to-Core wake per key event (section 3.4).
- At the video level: the recording process's processor time, ffmpeg's, the tap's, and how often a frame slot is late, through a terminal flood.

When (Claude, 2026-12-10): recording is on only in end-to-end runs (Dickson, 2026-12-09), so the writers' build, the first in which the harness runs the rewrite recorded, measures its cost over the heaviest scenario on the rewrite, at each level and with recording off, at most 20 runs per scenario; the worst-case figure, a terminal flood and a busy web page, is measured when a scenario on the rewrite first makes one, since none does yet (`conhost_flood` waits for the product phase's terminal work, `live-focus.md` 1170). A figure over budget changes the line kinds or their writers before the build that measured it is accepted.

The budget: at most 1 ms added at the 99th percentile per announcement at the worst case, and no underrun added on the audio thread (Claude, 2026-12-09, to be reported with the figures). A figure over budget is reported and the line kinds or their writers are changed.

Expected, to be measured: a JSON line of 100 to 300 bytes encodes in about 1 µs, against cross-process calls of 50 µs and more, so the per-event cost should be a few percent of the read's own time.

## 9. Limits

Each with its reason, and what a developer can still learn.

1. **The world beyond what Verbatim asked.** A recording answers only the calls the run made. A fix that reads something new cannot be replayed over a user's recording; the bug needs a scenario. What remains: the exact sequence of what Verbatim read, heard and decided up to the bug, replayed exactly with the recording's build.
2. **Inside the applications, UI Automation's core and COM, and Verbatim's Windows-only code.** A provider's state, marshalling and proxies are not visible, and the raw halves, the callback entry points and the registration thread's releases are not re-run (section 4.1). What remains: each call's raw answer (`RPC_E_WRONG_THREAD`, `RPC_E_CALL_REJECTED`, `CO_E_OBJNOTCONNECTED`, a timeout), its thread, role and apartment, its duration, whether it returned, and each release with its thread. The recording check holds every call and release to the Threads table and names the first that breaks it, and the exact replay re-runs the neutral decisions that led to it. A defect inside the Windows-only code itself is seen by its lines, not re-run.
3. **Races between threads through anything but a recorded hand-off.** Two threads that meet through shared memory (an atomic, Core's page with the guardian, the published view the hook reads) are seen only by what each recorded. Every such read on a decision path is recorded as a raw input (the hook's view, section 3.4); one not listed is a defect of the recorder. The operating system's scheduling is seen only through times.
4. **Native code.** Synthesizer engines and native parts of extensions are not run in replay and their insides are not recorded. What remains: their inputs and outputs, with times, and each audio chunk's length and hash.
5. **After the audio device's buffer, and the mixer's rendering.** The driver, enhancements and the speakers are outside Verbatim, and with no synthesizer audio recorded (Dickson, 2026-12-09) the mixer is not re-rendered. What remains: a hash of every pass's frames, the device's padding at each pass, underruns, the pass's inputs, device events, and the utterances' starts and ends. Pass records the audio thread's own ring had no room for are counted in the next record's `dropped_before`.
6. **Where an epoch interruption stopped a guest.** Wasmtime's epoch ticks come from a timer, so the instruction a guest was stopped at is not reproduced. What remains: the call, the imports before, and the end for compute; the replay ends the instance at the same import boundary.
7. **A remote program built otherwise** by a changed build is a miss, since the application ran the recorded program; cutting, building and decoding are re-run (section 3.1). What the real UI Automation core does with a program is checked by the contract suite (scenarios.md, "The real-API matrix").
8. **A machine crash or power loss.** Pages not yet written by the system's cache are lost, about the last second. A process crash loses nothing (section 10).
9. **Recording begins only at a start** (section 3.11). A problem whose cause was built up before the start, in Core's state, a reader's or a guest's memory, is in the recording only if a recorded run reproduces it. What remains: everything from the start, so a user who can make the problem happen again after a restart sends a full recording.
10. **A line lost to a full disk or a slow next segment** stops a process's replay at the `gap`; what came before replays.
11. **The recording process's own death.** The guardian's death no longer leaves the recording unfinalized: the recording process outlives it and finalizes as at a quit, with `unknown` for the exit codes neither the guardian nor Core had written (section 7.3). What the recording process cannot cover is its own end before it is done: a crash, a panic, a driver fault in its frame thread, or the session ending. Nothing runs the finalize command by itself; a log whose process could not be opened, other than for having ended, is left unfinalized. What remains: every log to its last line, read by the loader's rule and reported unfinalized, and the sound files and the capture, which `verbatim-recorder.exe --finalize <folder>` finalizes and joins afterwards. A driver fault is judged rare, since Desktop Duplication reports its failures as errors (Dickson, 2026-12-09).
12. **A panic while any thread holds the recorder's lock**, and any panic on the hook or audio thread, writes no `panic` line; logging's direct line on standard error has it (section 3.8).
13. **A native crash in a child** leaves no minidump (containment.md 21); its open calls show where it was, its exit code what it was.
14. **Key events since Core's thread last took its ring** are lost if Core's process crashes, since they are held in the ring.
15. **A change to speech** cannot be checked against an old recording: any difference from the recorded speech, rewording included, is a departure that forces a fresh recording (section 5.5).
16. **A write to a page of the log that Windows trimmed under memory pressure** can wait for memory, and the threads waiting on the recorder's lock, roots among them, wait with it (section 8.1). What remains: the measurement says how often; the recording is whole.
17. **A read moved past one more arrival** by a changed build is a miss, and the scenario is recorded again (section 5.4).
18. **The video's pictures and sound.** A frame presented at time P is in the video from the first slot due at or after P, up to one interval late (67 ms), never early; a slot written late shows the screen up to its `video_late` lateness after; the pointer is not drawn; the sound file has silence where its writer had no room, and only Verbatim's sound, never another program's; a recording process that crashes ends the video there, unjoined until the finalize command runs (section 7.5); a video that fails just after a generation's start was read is announced as video for that generation, whose later part has no video (section 7.3). What remains: every line's place in the video, and each late slot named.
19. **Extension modules** are recorded only once extensions are implemented (Dickson, 2026-12-11), each module's bytes a blob in its host's store (section 6.6). No extension line is written before the extensions phase's host (Dickson, 2026-12-10).
20. **A recording process that ended while Verbatim runs** makes every later generation say "Recording failed to start" (`Recorded::RecorderFailed`), though each process still records: the words say the recording will not be finalized by itself. What remains: every log, finalized afterwards by `--finalize`.
21. **A process whose recorder cannot start**, because its first segment cannot be made or its name exists already (a naming defect, with its defect line), runs unrecorded, and says nothing of it; its log's absence and its warning line show it (section 3.10). The other processes record on.

## 10. Hangs and crashes, per process

| Process | A hang | A crash or panic |
| --- | --- | --- |
| Core | The guardian snapshots Core, ends it and restarts it (guardian.md 180). Core's log holds every line up to the hang, its open calls naming the stuck threads; the new generation writes new logs in the same folder, and the recording process finalizes every generation's logs at the end (section 7.3). | The log holds every line up to it, with at most its last line torn (section 6.1), and a `panic` line for a panic. Each reader shuts down when its pipe to Core closes (guardian.md section 5), writing to its own log until it ends. The guardian's dump of Core is beside it as today; with capture on, the trace's window is the log's last lines (section 3.10). |
| An outpost | Core's liveness check ends it (design.md, "Liveness"); its log holds the open call into the application, with the object and thread; Core's log holds its exit and its restart. | Its log to the end; its exit code in Core's log. |
| The listener | As an outpost. | As an outpost. |
| An extension host, with the extensions phase's host | A lane stuck in native code is abandoned at the grace (extensions-design.md 213); its open import is in the log. A guest that computes too long ends with `OverCompute`, recorded. | A trap is a recorded `guest_end`, not a crash. A crash of the host: its log to the end, its exit in Core's log, and Core's restart of it. |
| A synthesizer host | The speech side's failure of the host, in Core's log, with the link's last command and no answer to it (section 13, the synthesizer host). | Core's log holds the link's commands and answers to the end, and the speech side's failure handling; the host keeps no recording (section 13, the synthesizer host). |

## 11. Size and what is deleted

NVDA has no counterpart, so there is no NVDA figure to compare with.

Built already, in `verbatim-recording`: the format, the recorder, the loader, finalizing and sealing, 4,878 lines with tests.

**The writers' build**, estimated without tests: the new line kinds, the gate's call, `LogId` as an enum with the peer generation, and the guardian's log in the loader, finalizing and sealing (about 290); the Windows sink, the segment mapping and touch, the segment thread, the sink's retirement at a stop and the `Quit` token (about 330); the recorder's install, the panic line's place in each hook and the held-lock check (about 40); `Recorder::call` at every call site in the Windows platform, `verbatim-uia`, `verbatim-ia2` and `verbatim-win32`, with raw arguments and answers, `RawAnswer` from a `VARIANT`, the recording ids and their `release` lines, and the gate's call (about 440); a remote program's operands read raw a second time while recording (about 120); callbacks and registrations (about 60); `Stamped` on every channel of section 3.3 and the pipes' `send` and `receive` (about 300); the key records' ring and drain (about 120); the speech, synthesizer link, device and pass lines with the pass ring (about 300); the guardian's flags with `args_os` and the absolute folder, folder check and take, own log, generation count, handle reads and `CoreRecording` (about 170); Core's and the readers' recording arguments, their quoting and `args_os` parse, the start order, Core's early reads recorded, and the announcement (about 200); the recording process, with its token, logging, wait, finalizing, sealing, bound and `--finalize` (about 300); the old binary's rename (about 5); at `video`, the frame thread, ffmpeg and the join (about 200, the agent's 342-line capture's duplication moving in), the tap's `vbst` chunk (about 40), the `video` level and its words (about 50), the guardian's `AwaitingRecorder` with `ready` (about 40), and the harness's waits for a run on the rewrite and the agent's end of one process (about 60). About 3,070 lines. The harness's start, stop and mux in `crates/verbatim-e2e/src/recording.rs` stay for the old app's runs and go with its deletion; its check stays. Outside touches: every in-process channel of section 3.3 gains `Stamped`; every call site gains its `call`.

**The replay build**, estimated without tests: `ReplayPlatform` and the matching (about 600); the raw and parse split of the Windows platform, a net addition of about 300; the callbacks' split, the new value's parse moved into `answers` (about 80); the shells' split: Core's shell's rules and the `Windows` trait's composition into `verbatim-core-shell-logic`, a reader's loop into `verbatim-reader-rules-rewrite`, each raw call recorded, about 900 lines moved and 350 added; the WinEvent filter, `tell_kind` and the no-sender rule moved (about 150 moved, 60 added); the stamped pipe end and undecoded frame and the `due` line (about 80); `window_thread` recorded (about 20); the hand-off items read back, their `Deserialize`s and the forms of the items that hold resources (about 300); scenario replay's changes, the release by log place, the matching by job, and the stand-ins for the registration thread and the speech side's lengths among them, its own copy of Core's shell deleted (about 450 net); the runner's markers file and its merge in sealing (about 150); `cargo xtask recording open` and `cargo xtask recordings` with the converter scaffold (about 550); remote programs' move into `verbatim-rops-logic`, with the typed reads made functions of the raw operand, the writers' second read then removed (about 250 added, 600 touched, 6,040 moved), and its users' imports (about 150 touched). About 3,200 lines added, about 7,100 moved and 750 touched. Deleted: the world server, `verbatim-world` (5,454 lines with tests), the capture, `verbatim-capture` (8,686, of which `hooks.rs`'s 213 move into `verbatim-event-record`), `world.rs` (766) and `world_tests.rs` (364), the e2e `recorder.rs` (185) and the recording parts of `nvda_run.rs` and `nvda_capture.rs` (about 700), xtask's `worlds.rs` (273), mockapp's `world_capture.rs` (133): about 16,300 lines, with the three hand-written test worlds and the four scenarios' eight committed worlds. The readers' tests already run on the rig the tests' rework built (section 1). Against design.md's estimate of the verification tooling ("Sizes"), the build replaces its world server's 2,700 lines with about 3,200 that replay Verbatim's own recordings, and deletes the 5,454 the server took.

## 12. The tables

Each table's last column is the row's build (section "The three builds"): writers', replay, or extensions (the extensions phase's host).

### Facts added or changed

| Fact | One owner | Writers | Readers | Build |
| --- | --- | --- | --- | --- |
| The recording's flags, parsed | every launch, once, from `--record` and `--record-folder` (section 3.10) | the launch's start | the launch's folder check; the guardian's start | writers' |
| What a Core generation records and says, `CoreRecording` with its `Recorded` | the guardian alone | the guardian, at each generation's start, from the flags and the recording process's handle and, at `video`, `video_running`, read then | Core's shell, from its command line, once | writers' |
| A generation's number | the guardian, counting the Core generations it starts from 1 | the guardian, at each Core start | Core's command line; the readers' command lines; every log's `LogId` | writers' |
| Whether a reader records, and its folder, generation and peer generation, `ChildRecording` | Core's shell, from its own `CoreRecording` and the launch's `LaunchTicket` | Core's shell, on each reader's command line, quoted | the reader's `main`, once, from `args_os` | writers' |
| A reader's peer generation | Core's reducer, minting one per launch (`LaunchTicket`) | the reducer | Core's shell's launch line; the reader's `LogId` and its log's name | writers' (minting built) |
| A log's name, `LogId` | the process's start: `Guardian`, `Core { pid, generation }` or `Reader { role, pid, generation, peer }` | the process, at its recorder's start | the loader and the finalizer; `CREATE_NEW`, which refuses a name that exists | writers' |
| Whether the video runs | the recording process, as `video_running`, set after its first frame is in ffmpeg and reset first when the video stops | the recording process's frame thread | the guardian, read at each generation's start | writers' |
| The recording process's exit while Verbatim runs | the recording process's handle | Windows | the guardian, reading it at each generation's start and at its exit, writing it once into its log | writers' |
| Whether the recording process is ready, `ready` | the recording process, a manual-reset event | its main thread, once: once it holds its token at `detailed`, after `video_start` at `video` | the guardian, in `AwaitingRecorder` only | writers' |
| That the recording process is done, `recorder.jsonl` | the finalizer holding the folder's token | the recording process's main thread, or the finalize command, renaming `recorder.jsonl.part` whole | the harness, `--finalize`'s refusal | writers' |
| The folder's token, `recorder.jsonl.part` open with no sharing | the live recording process from its start, or one finalize command | its holder | any other finalizer, which is refused by its sharing violation | writers' |
| The folder taken | the guardian, by creating `guardian-1.jsonl` with `CREATE_NEW` | the guardian, once | the guardian's start of recording | writers' |
| The sealed recording, `recording.sqlite` | the finalizer that sealed it | `seal_folder`, renamed whole from `recording.sqlite.part` | `recording open`, the harness and the replay | writers'; its readers, the replay |
| The video start | the recording process's frame thread, read once at the first frame | the frame thread, into `video.jsonl` | the join; sealing | writers' |
| A sound file's start | the sound file itself, in its `vbst` chunk, written at its creation | Core's shell reads the clock once; `WavRecorder` writes it | the recording process's join | writers' |
| Whether a process records, its folder and its log | the process's recorder, installed once at its start (`recorder::install`): the guardian's from `--record` and its take, Core's and each reader's from its command line | the process's start, before any thread but its log writer and its segment thread | every writer, through `recorder::get` | writers' |
| A log's current segment | the Windows sink, `Segments.current`, under the recorder's lock | every recording thread, appending | the finalizer, after the process ended | writers' |
| The next segment | the Windows sink, `Segments.next`, under the lock: `Idle`, or `Asked` with its receiver; once made, the channel's one slot until taken | the segment thread makes and sends it; the appender takes it | the appender | writers' |
| A retired segment | the segment thread, from the `Retire` it takes | the appender sends it when the next is taken; at a stop, the sink's `Drop`, which sends its current segment and any pending receiver | the segment thread, which unmaps it | writers' |
| A line's number | the recorder, under its lock | the appender | `Stamped`'s stamp, the receiver's `take` | built |
| The gate's reading at an `E_ABORT` | the worker's gate, read once by `failure` through `Recorder::call` | `failure`, on the calling thread, from `calls::abandoned()` | its `gate` call's `answer` line, `Raw::Bool`; the decode, from the value that call returned | writers' |
| A failed call's code | the call's `answer` line, `Raw::Hresult` | the recording call site | the replay's parse; `recording open` | writers' |
| A process's exit code and a generation's end | the guardian for the processes left at a generation's end, from the process handles it opens; Core's shell for a child that exits while its generation runs | the guardian, into its log, and Core's shell, into Core's log, each keyed by the process's id and creation time | the recording process's finalizing, into each log's `end`; the replay, after the run | writers' |
| The guardian's own exit code | Windows, through the guardian's process handle | Windows | the recording process, into the guardian's log's `end` | writers' |
| Whether a log's process has ended: `Ended`, `Running` or `Unknown` | the finalizer, at the guardian's end or at `--finalize`, from the process id and creation time in the log's `process` line and the open's parsed outcome | the finalizer | its finalizing | writers' |
| An object's recording id | the object's wrapper, from the receiving thread's counter | that thread, at the call's answer | the thread's later lines | writers' (minting built) |
| A thread's object counter | the thread, thread-local | that thread | that thread | built |
| A key's record | the hook thread, until it is in its own ring | the hook thread | Core's shell, writing it | writers' |
| The audio pass record | the audio thread, until the delivery thread takes it | the audio thread | the delivery thread, writing it | writers' |

No fact is held twice, checked by grep of `verbatim-reader-windows`, `verbatim-core-shell`, `verbatim-input-windows`, `verbatim-audio` and `verbatim-guardian` for any copy of a reducer's state in the recorder: the recorder holds only bytes written and its segments. Rules decided once: the gone codes stay per API in the libraries' predicates (failed-calls.md, "The codes"), and the replay build moves each as a function of a plain code that the library's predicate calls, so live and replay decide by one function per API (section 3.1); the gate's reading is read once, by `failure`, and the value its `gate` call records is the value the decode decides on; the trace's lines are written to the ring or the log, never both (section 3.10). A `send` line's content is a record of a hand-off's item, which no code reads back in the product. What a generation records is one value, `CoreRecording`, made by the guardian and parsed once by Core; a reader's `ChildRecording` is made from it and the launch's peer generation by Core's shell, the one writer of the readers' command lines.

### Decisions made outside Core's running job

| Decision | Who | Facts it depends on | Sees them, in order | Build |
| --- | --- | --- | --- | --- |
| Whether to write a line | the recorder | whether its process records | yes: fixed at start, before any thread but the log writer and the segment thread | writers' |
| Whether a line is lost to a gap | the appender, under the lock | the current segment's room and the next segment's channel, by `try_recv` | yes: both under the one lock | writers' |
| When to ask for the next segment | the appender, under the lock | the current segment's use and `Next` | yes | writers' |
| What a generation records and says, `Recorded` | the guardian | the recording process's handle, whether it set `ready`, and at `video` `video_running`, each read when the generation starts | yes: each read at the decision | writers' |
| When to finalize a log | the recording process | the guardian's end, then the log's process's end | yes: the guardian's handle, then each process's | writers' |
| Starting Core without `ready` | the guardian | `ready`, the recording process's handle and the deadline | yes: all three in one wait | writers' |
| Whether a log's name may be used | the thread creating the segment | whether the file exists | yes: `CREATE_NEW` is the read and the creation at once | writers' |
| Whether `--finalize` may finalize the folder | the finalize command | the token's open, `recorder.jsonl`'s existence, each log's process opened by id and creation time | yes: the token first, so no other finalizer acts meanwhile; each process read at the decision, and any running or unknown refuses | writers' |
| Whether a failed open means a process ended | the finalizer | the open's error | yes: only `ERROR_INVALID_PARAMETER` is taken as ended | writers' |
| Whether a launch's folder may be used | the launch, then the guardian | the folder on disk, read at the check and again at the take | yes at each read; a fill between them starts Verbatim with recording off | writers' |
| Whether a failed call was refused | `failure`, on the worker's thread | the code, and the gate's one reading, its recorded `gate` call, made after the library returns | yes: both on the calling thread; a gate never comes back once dead | writers' |

Only what a generation records and says changes what is spoken, the announcement's words, judged by the guardian from what it reads when the generation starts.

### Mechanisms added for speed

| Mechanism | Measurement | Build |
| --- | --- | --- |
| Segments made by the segment thread before they are needed | Not for speed: no root may do I/O (logging-latency.md 3.4). | writers' |
| A filled segment retired on the segment thread | Not for speed: unmapping and closing are system calls that no line makes on its own thread (section 8.1). | writers' |
| Memory-mapped segments, against a channel to a writer | Not for speed: a crash loses no line appended before it, which a channel to a writer thread cannot give. | writers' |
| The audio thread's own record ring | Not for speed: the audio thread may take no lock, and sharing its outbound ring would change what is played. | writers' |
| A new segment's pages touched by the segment thread before it answers `Make` | Not for speed: decision 1's rule that no root waits on I/O at a first touch (section 8.1); the touch's time is measured (section 8.3). | writers' |
| None else. One lock per process is kept until a measurement shows contention or faults miss the budget. | Section 8.3. | |

### Lifecycle states added and removed

Added: the parsed `Record` (`Off`, or `On` with its `Level` and `Folder`, section 3.10); `CoreRecording` with `Recorded`'s `Detailed`, `Video`, `VideoFailed` and `RecorderFailed`, and the readers' `ChildRecording`; in the guardian, the phase `AwaitingRecorder { recorder, deadline }` before Core's first generation, its generation count, and the recording process's run, its handle and `video_running`, whose exit is read, never waited on, and written once; in the recording process, `RecorderStart`, its phase `Waiting` (for the guardian's end), `Finalizing { deadline }` and `Done`, a log's process as `Ended`, `Running` or `Unknown(error)`, the token held from start to `Done`, and the frame thread's `Running { video_start }` and `Ended(VideoEnd)`, `VideoEnd` being `Closed`, `Killed` or `Failed(error)`, or `NotStarted(why)`; an `end` line's exit, `Code(u32)` or `Unknown`; the next segment's `Next::Idle` or `Asked(receiver)`, `SegmentWork`'s `Make` and `Retire`, and `Retired`'s `Mapped` and `Asked`; the `Quit` token; a recorder's `Off`, `Recording` or `Stopped(why)`, where `Stopped` is reached only by a full disk, a failed segment or a quit, and never left; `Stamp::Line(n)`, `Stamp::Key`, `Stamp::Pass` or `Stamp::Off`; `LogId`'s `Guardian`, `Core` and `Reader`; `ChildRecording`'s `Off` and `On { folder, generation, peer }`. Removed: the world server's held-step state, its deeds' waiting reactions, the separate recorder process of `verbatim-capture` and its states, and the guardian's finalizing. Not added: a first pipe message telling a reader whether it records (section 3.10).

### States: invalid values each new type can hold

| Type | Invalid value it can hold | Why a type cannot remove it | Build |
| --- | --- | --- | --- |
| `Stamp::Line(n)` | a number of a line lost in a gap; a number in another process | It is constructed only by `Stamped::send`, which writes the line or counts it lost; a lost one is a recorded gap the loader accepts after it (section 8.2). It does not cross a pipe, since a pipe message is named by its place. | built |
| `Stamp::Key(KeySeq, place)` and `Stamp::Pass(n)` | none beyond their thread's own numbering | Each is minted by the one thread that numbers it. | built |
| `Take::Off` | a take of an item stamped `Off` while its process records | The sender and the recorder are separate values, and a sender that ran before `Recorder::start` would stamp `Off`; the start order rules that out (section 3.10), and the take carries the item's content, so nothing is lost if it happens. | built; the start order, writers' |
| `Raw` | a `vt` the parse does not know | It is a value from Windows, parsed at the boundary into `Value` or `CallError::Failed` (the Coding Standards' rule). | built |
| The `gate` call's `Raw::Bool` | none: made only by `failure`'s one read, for a code that is `E_ABORT` | | writers' |
| `LogId` | two processes of one folder with the same name | Windows reuses process ids, so the id is not unique; the enum's `Reader` carries the peer generation, which Core mints once per launch, `Core` one per generation and `Guardian` one per folder, and `CREATE_NEW` refuses a name that exists, so a naming defect is a defect line, never an overwrite (section 6.1) | writers' |
| `Quit` | none: only `recorder::quit()` makes it, after stopping the installed recorder; `Recorder::quit` is private | | writers' |
| `Retired::Asked(receiver)` | a receiver whose answer was never sent | The segment thread serves its channel in order, so it answered the `Make` before it takes the `Retire`; a dropped sender reads as `Disconnected`, with nothing to unmap. | writers' |
| A loaded line | a reference to an object id never given, a `take` of a stamp never sent | It comes from a file: the loader refuses it, once, and the replay sees only loaded types. | built |
| `Recorder` | none: `Recording` holds its sink, `Stopped` holds its reason | | built |
| `Record::On { level, folder }` | a folder that fills or vanishes later | The folder is outside Verbatim; the guardian finds it empty at the take, and a write that fails stops recording (section 8.2). | writers' |
| `CoreRecording`, as Core parses it | a folder or generation other than the guardian's, or a `Recorded` that no longer holds | It comes from another process's command line: parsed once at Core's boundary, a malformed or partial set refused as a start failure. A `Video` whose capture ended after the generation started does no harm: Core's tap writes a sound file the join still reads, and the next generation is handed `VideoFailed` (limit 18). | writers' |
| `ChildRecording`, as a reader parses it | a folder, generation or peer generation other than Core's | It comes from Core's command line for the reader: parsed once in `main`, a malformed one ending the reader through `start_failed`. | writers' |
| `Next::Asked(receiver)` | a receiver whose sender the segment thread has dropped | The segment thread is another thread: `Disconnected` is read as the sink's failure, and recording stops with why. | writers' |
| The video start | none: it is made only from the first frame's present time | | writers' |
| `RecorderStart` | none: parsed once; a malformed command line ends the process as a start failure | | writers' |

### Order

| Rule | What keeps it | Build |
| --- | --- | --- |
| A hand-off's `send` is written before the item can be taken | `Stamped` is constructed only by the call that writes the line | built |
| A `call` line is written before the call, its `answer` after | `Recorder::call` takes the call as a closure and writes both | built |
| A release's line is written once per reference | the wrapper's `Drop` writes it | writers' |
| A process's recorder starts before any thread but its log writer and its segment thread | a run-time order in each process's start (section 3.10): the command line is parsed first, and the code that starts threads runs after `Recorder::start`; an item sent before it would still be whole, by `Take::Off` | writers' |
| A process's recording begins with its `process` line, before any other line | the recorder's `Recording` state is made only by `Recorder::start`, which writes that line | built |
| `stopped` is written before `log::finish` on a deliberate end | a consumed token: `log::finish` takes the `Quit` that only `recorder::quit()` makes (section 8.2) | writers' |
| A segment the segment thread sent is used only by the appender, under the lock | the segment thread touches its pages before the send and never after; `Mapped` moves through the channel, so the segment thread no longer holds it until it comes back as `Retire` | writers' |
| A segment's pages are first touched before the appender receives it | the segment thread touches every page before it answers `Make` | writers' |
| A log's name names one process | the peer generation in a reader's name, and `CREATE_NEW` on every segment | writers' |
| A segment request is answered once, or dropped | its `SyncSender` is its one answer; its drop is read as `Disconnected` | writers' |
| The gate is read once per failed call, and the reading recorded is the one decided on | `failure` reads `abandoned()` only through its `gate` call and decides on the value that call returns | writers' |
| A log is finalized only after its writer ended | the recording process finalizes only after the guardian's end, and each log only once its process is found ended by id and creation time | writers' |
| The video starts before any line of Verbatim's processes | the guardian starts Core's first generation only after the recording process's `ready`, which it sets after `video_start` is written and `video_running` set, or once the video has failed to start | writers' |
| The join runs after every sound file's writer ended | the recording process joins only after finalizing the logs, whose processes, Core's among them, have ended | writers' |
| `video.mp4` exists only whole | the join writes `video.mp4.part`, and only its success renames it | writers' |
| `ready` is set at the `video` level only after ffmpeg has taken the first frame and `video_start` is written | the frame thread sets `video_running` after both, and the main thread `ready` after it | writers' |
| A generation is never handed `Video` after the video stopped | the frame thread resets `video_running` before anything else when the video stops | writers' |
| A launch's folder is checked before it asks `Replace`, and taken only once it is the guardian | the launch's steps (section 3.10); the take is `guardian-1.jsonl`'s `CREATE_NEW` | writers' |
| One finalizer works on a folder at a time | the token, opened with no sharing by the recording process at its start and by `--finalize` before anything else | writers' |
| Logs are deleted only once `recording.sqlite` is whole | `seal_folder` renames the sealed file before it deletes a segment | built |
| Sound files are deleted only once `video.mp4` exists | the join deletes them after its rename | writers' |
| The harness ends or waits out the launcher's job only after `recorder.jsonl` | the harness's waits (section 7.5) | writers' |
| A converter runs once per format change | the loader reads one version; a committed file of another fails CI | replay |

### Threads

| Resource | May use it | May block on it | May drop it | Build |
| --- | --- | --- | --- | --- |
| The recorder's lock, a `std::sync::Mutex` | every recording thread but the hook thread and the audio thread | the same, for one copy, and a fault on a trimmed page | the process's end | built; its held-lock check, writers' |
| The current segment | the appender, under the lock | none, but a fault on a page trimmed under memory pressure | the appender, which sends it to the segment thread as `Retire` when the next is taken; at a stop, the sink's `Drop` on the stopping thread, under the lock, which sends it to the segment thread as `Retire`, or unmaps it there once the segment thread has ended, which only its panic does | writers' |
| A segment being made, or retired | the segment thread only, until it sends a made one | the segment thread, on the file's creation, mapping, touching and unmapping | the segment thread, at `Retire`; a made one never taken, when its channel is dropped | writers' |
| The next segment's channel | the appender holds the receiver and calls only `try_recv`, under the lock; the segment thread holds the sender | neither | the appender, once it has taken the segment; at a stop, the sink's `Drop`, which sends the receiver to the segment thread as `Retire`; the segment thread, dropping a request it never served | writers' |
| The segment thread's channel | the appender sends `Make` and `Retire` under the lock; the segment thread receives | no sender blocks: the channel is unbounded; the segment thread blocks on its receive while it has no work | the sink drops the sender at its stop; the segment thread drops the receiver at its end | writers' |
| The guardian's log | the guardian's main thread, through its recorder | none: a copy, as in every process | the guardian's end; the file stays | writers' |
| The recording process's standard error, the guardian's | its log writer and its panic hook | each on its own writes | its end | writers' |
| The screen's duplication and ffmpeg's input pipe | the recording process's frame thread | that thread, on the pipe while ffmpeg is behind; nothing in the guardian waits on it | the recording process | writers' |
| The recording process's handle and its `ready` event, and at `video` `video_running` | the guardian | the guardian: `ready` and the handle in `AwaitingRecorder`, at most its deadline; otherwise the handle and `video_running` are only read (section 7.5) | the guardian, at its exit | writers' |
| The guardian's process handle | the recording process's main thread | that thread, until the guardian ends | the recording process | writers' |
| `video.jsonl` | the recording process's frame thread alone | the frame thread | the frame thread, at its end | writers' |
| `recorder.jsonl` | the recording process's main thread alone | the main thread | the main thread, renamed whole at its end | writers' |
| The stop channel, main thread to frame thread | the main thread sends; the frame thread reads without waiting, at each slot | neither | the main thread | writers' |
| The ending channel, frame thread to main thread | the frame thread sends at its end | the main thread, until the frame thread ends | the main thread | writers' |
| Key records, in their own ring | the hook thread pushes, Core's shell drains | neither | Core's shell, after writing | writers' |
| Audio pass records, in their own `rtrb` ring | the audio thread pushes, the delivery thread pops | the delivery thread, for the lock; the audio thread never | the delivery thread | writers' |
| A replayed element | as `UnopenedElement` and `MayBlock` rule today, checked by `stepping` and `unstrayed` | | a worker or registration job only | replay |

### Lifetimes

| Resource | Owner | Until | Build |
| --- | --- | --- | --- |
| A process's log and segments | its recorder | until its recorder stops, at a quit, a failure or the process's end; then the segment thread retires the segments the sink's `Drop` sent it, and ends; the files stay | writers' |
| The guardian's log | the guardian's recorder | the guardian's end; the recording process then finalizes it | writers' |
| A recording's folder | the run started with `--record`; its files the harness's or the user's | deleted by the harness or its user | writers' |
| The recording process | itself, in no job of the guardian's, in whatever job the guardian runs in (the agent's launch job under the harness) | its finalizing's end, which has no bound (Dickson, 2026-12-11); the session's end; the end of the launcher's job, which the harness takes only after `recorder.jsonl` | writers' |
| The folder's token | the recording process, or a finalize command | its holder's rename of it to `recorder.jsonl`, or its holder's end, which frees it for the finalize command | writers' |
| The recording process's ffmpeg | the recording process, in a job of its own, `KILL_ON_JOB_CLOSE` | the recording process's stop, or the recording process's end | writers' |
| A `send` line's content | the log | always | built |
| Finalizing | the recording process's main thread, after the guardian's end | the recording process's exit | writers' |

### Failures

| Failure | Becomes | Build |
| --- | --- | --- |
| Creating or mapping a segment fails, or the disk is full | the request is answered `Err`; at the take, `stopped` with the error, recording ends, a warning in the log | writers' |
| The writer drops a segment request unserved | `Disconnected` at the take: `stopped` with why | writers' |
| The next segment is not ready | dropped lines, then a `gap` line with their count | built |
| The audio's record ring is full | the pass record dropped and counted as a gap of the audio's lines; playback unchanged | writers' |
| A process ends mid-line | the recording process's finalizing writes `cut` | built |
| A process's first segment cannot be made | its recorder does not start; it runs with `Recorder::off()` and logs why at warn (limit 21) | writers' |
| A call fails | its code in the `answer` line as `Raw::Hresult`, decoded by `failure` as failed-calls.md gives | writers' |
| A call fails with `E_ABORT` | `failure`'s one read of the gate, recorded as its `gate` call's `Raw::Bool`; `Refused` if the gate is dead, `Failed(Code(E_ABORT))` if not | writers' |
| Recording stops at a failure | `halt` drops the sink under the lock; its `Drop` sends its segments and any pending receiver to the segment thread as `Retire`, and drops its sender, which ends the segment thread once it has served them | writers' |
| A segment's name exists already, a naming defect | at a first segment, a defect line and the process runs unrecorded; at a later one, `Make`'s error and `stopped`; never an overwrite | writers' |
| A folder with a space, a quote or a trailing backslash, a name that is not valid Unicode, or a relative folder | quoted by the inverse of `CommandLineToArgvW` and read with `args_os`, so it arrives whole; a relative folder made absolute by the launch before it is checked or handed on | writers' |
| A `VARIANT` of an unknown type | `Raw` with its `vt`; the parse gives `CallError::Failed`, as today | writers' |
| An item stamped `Off` while its process records | its `take` is `Take::Off`, with the item's content | built |
| A sealed file fails to load | the loader's error, naming the line | built |
| The guardian's log or `video.jsonl` ends in a torn line | the loader's torn-line rule, as for any log | writers' |
| Finalizing fails on a log (it cannot be opened or cut) | the log is left as written, the failure goes in `recorder.jsonl`, and the loader reads the log as unfinalized | writers' |
| A log's process is still running at the one deadline, 5 s after the guardian's end | the log is left unfinalized and named in `recorder.jsonl` | writers' |
| Opening a log's process fails other than with `ERROR_INVALID_PARAMETER` | the log is left unfinalized, named in `recorder.jsonl` with the error, never taken as ended | writers' |
| The guardian's recording stops | `stopped` in its log and a warning; the others record on; finalizing writes `unknown` for an exit code it cannot find | writers' |
| A panic on any of the recording process's threads | logging's direct line on its standard error, then the process aborts; the guardian's next read of its handle hands `RecorderFailed`; ffmpeg ends with its job; the finalize command finishes the folder | writers' |
| `--finalize` while another finalizer holds the token, or while a log's process runs or cannot be opened | refused, naming the holder or each process; nothing is finalized | writers' |
| `--finalize` on a folder with `recorder.jsonl` | refused: the folder is done | writers' |
| Sealing fails | the logs are kept as they are and the failure is in `recorder.jsonl`; `recording open` seals the folder by the same function | writers' |
| The guardian dies | the recording process sees its end and finalizes as at a quit; exit codes not yet in the guardian's log are `unknown` | writers' |
| The recording process fails to start, exits, or sets no `ready` within the guardian's deadline | written in the guardian's log; Core starts handed `RecorderFailed` and says so; every process writes its log, and the finalize command finalizes the folder afterwards | writers' |
| The recording process crashes, or is ended by the session's end | its exit in the guardian's log if the guardian runs; what it had not finalized is finalized afterwards by `verbatim-recorder.exe --finalize` (limit 11) | writers' |
| A child's crash | its exit code, raw, in its parent's log | writers' |
| At `video`, ffmpeg cannot be started, or no first frame within 30 s | `video_end` with why; the recording process sets `ready` alone; Core starts handed `VideoFailed` and says so; the harness fails the scenario | writers' |
| The video fails while running | `video_running` reset, `video_end` with the error; recording and Verbatim go on, later generations handed `VideoFailed` | writers' |
| ffmpeg does not exit once its input closes | the recording process waits for it (Dickson, 2026-12-11); the harness's wait, derived from the run's length, fails the scenario | writers' |
| The join fails | written in `recorder.jsonl`; the capture and sound files kept, and no `video.mp4` | writers' |
| A sound file shorter than its header, or with no audio | skipped by the join, and named in `recorder.jsonl` | writers' |
| The folder fills between a launch's check and its take | the guardian deletes the `guardian-1.jsonl` it made, starts with recording off and no recording process, logs why, and makes no announcement | writers' |
| Core's recording arguments are malformed or partial | Core's start fails, as any start failure does | writers' |
| A reader's recording arguments are malformed | the reader ends through `start_failed` | writers' |
| A flag given twice, an unknown level, `--record-folder` without `--record`, `--record` without `--record-folder`, a folder that holds anything | Verbatim does not start; the message names the flag or the folder | writers' |

### Test tools

| Tool | Sequences it can produce that reality cannot | Real ones it cannot produce | Build |
| --- | --- | --- | --- |
| The Windows sink's tests, over a real temporary folder, with a test segment server in place of the segment thread that answers a request, delays it past the fill, answers `Err`, or drops it; a stop with a request pending, whose segment and receiver the test writer receives as `Retire` | a segment server that drops a request while its process records, which only the segment thread's panic does in reality | a disk slow for real | writers' |
| The start order's tests: a reader and Core started with recording arguments, whose logs' first lines are the header, the `process` line and the starting thread's line, before any other thread's | none | a thread started by a library before `main` | writers' |
| The call sites' tests over the matrix's real applications: a gone element's call writes `Raw::Hresult` with the code; an abandoned worker's call is followed by its `gate` call answering `true`, a live worker's `E_ABORT` from mockapp by one answering `false` | none: real calls and a real gate | codes no application in the matrix returns | writers' |
| The recording process's unit tests, over its command line's parse, finalizing a folder with a torn last line, a prepared empty segment, a guardian's log and a missing exit code | none: the folders are made by the recorder's own sink | a process ended by Windows mid-write | writers' |
| The video's unit tests, over the slot schedule and the join's ffmpeg arguments for zero, one and several sound files | presents at times no compositor gives | the real duplication's timing and ffmpeg's own behaviour, which the suite's runs give | writers' |
| The flags' parse, with each refused combination | none: it parses what a command line can hold | | writers' |
| The guardian's process tests (its `tests/guardian.rs`), with recording on: the guardian killed while the recording process waits, and the recording process killed while Core runs, through a debug build's injected faults as for the guardian's other tests | none beyond the injected fault's own moment | a fault at a moment no injection point names | writers' |
| Two recording processes at once: a replacement whose old recording process finalizes while the new one records, each in its own folder, and a `--finalize` run against a live recording process's folder | none: both are real processes | the four-duplication limit reached by other programs | writers' |
| Log names under pid reuse: two readers' `LogId`s with one process id and generation and two peer generations make two names; a file made beforehand at a reader's first segment's name gives the defect line and an unrecorded reader, and the file is unchanged | a file at a log's name, which only a naming defect makes | Windows reusing an id within one generation, which a test cannot force | writers' |
| The launch lines' quoting: a folder with a space, one ending in a backslash, one holding a quote, and one not valid Unicode, through `quote` and back through `CommandLineToArgvW` and a real child's `args_os`; a relative `--record-folder` made absolute | none: real command lines | | writers' |
| Pid reuse in finalizing: a log whose `process` line names a live process's id with another creation time, and an id no process has | none: the ids and times are real | a reuse inside the open's own window | writers' |
| The readers' rig with a scripted platform (`rig::Desk`, `scripted::Scripted`, built by the tests' rework) | a call answer no application gives, written by a test | real applications' answers, which recordings and the matrix give | built |

Every check is shown failing on a broken case before it is trusted: a sink whose take reads `Disconnected` as `Empty`, losing every later line instead of stopping, must fail its test; a start order that starts a thread before the recorder must fail the start order's test; a call site that records the decoded failure instead of the code must fail the call sites' test; a `quote` that leaves a trailing backslash undoubled must fail the round trip; a `LogId` without the peer generation must fail the pid-reuse test; and the replay build's checks, each over a copy of a committed scenario's recording broken in the test, as "The replay build's tables" below lists them.

### The replay build's tables

The replay is test tooling in one process, on one thread, over one loaded recording, and holds no lock, handle or COM object. It adds three lifecycles: the recording loaded and indexed per process (each process's `World`), the scheduler that releases its lines and answers its calls, and the judge that lists what differs. The rows above marked "replay" are its too.

| Fact | One owner | Writers | Readers |
| --- | --- | --- | --- |
| The recording's lines | the loaded recording (`verbatim_recording::load`) | the loader, once | each process's `World`, by reference |
| A process's index of its lines: its calls by kind, arguments and epoch, its world inputs by time, its hand-offs by stamp and place, its registrations, its utterances | that process's `World`, made once at the replay's start | its making | `ReplayPlatform`, the stand-ins, the judge |
| The k-th use of a recorded call, registration, utterance or hand-off | the process's `World`, one count per key | the match | the match |
| A process's epoch | the process's `World` | the scheduler, as it releases each world input to that process | the match, read when a job is given or a call outside a job is made |
| The replay's clock | the scheduler | the scheduler, advanced by world inputs' times and recorded call durations | every reducer's clock read, `speaker.rs` |
| The recorded registration id of a registration the replay made | the registration stand-in | the stand-in, at its match; dropped at the replay's removal | the delivery of `callback` lines |
| An item's recorded form, the JSON its `Serialize` writes | the item's type, beside the one function that turns it into its reducer's input, live and in the replay | the sending thread, in its `send`, `receive` or `take` line | the replay's read-back |
| The raw answers of a shell's calls: the Win32 reads under Core's `Windows` trait, `open_run`, a child's exit code | the call's `answer` line | the shell's raw half, where the call is made | the shell's neutral half, live from the call and in the replay from the line |
| A timer step taken | the stepping thread's `due` line | Core's thread; a reader's main thread | the replay, which steps the due there |
| Misses, departures, gaps and each step's speech | the judge | the one function that answers a miss and lists it; the scheduler, for departures and gaps; `speaker.rs`, for speech | the report |

No fact is held twice: the lines are held once by the loaded recording, each `World` indexes them, and the clock is the scheduler's alone. The one decision made outside a reducer that changes what the replay says is which recorded answer a call takes; `ReplayPlatform` makes it on the replay's one thread from its process's `World`, reading the epoch and the key's count when it answers, so it sees both in order. No mechanism is added for speed.

| Decision | Who | Facts it depends on | Sees them, in order |
| --- | --- | --- | --- |
| Which recorded answer a call takes | `ReplayPlatform`, or the replay's raw calls of a shell | the call's kind, arguments and maker, its process's epoch, the key's count | yes: one thread, each read as it answers |
| When a world input is released | the scheduler | its place in its process's log, the hand-offs given so far and their matched recorded lines, the replay's clock | yes |
| When a hand-off is delivered | the scheduler | its match, the recorded take order, its recorded take time as the bound | yes |
| Whether a callback line is delivered | the registration stand-in, then the neutral delivery's no-sender rule | the replay's registrations at its time, the line's sender | yes |
| Live: what a shell's effect or wake gives its reducer | the shell's neutral half, on Core's thread or a reader's main thread | the raw calls' answers, each made on that thread before the decision; the reducer's due and the clock read | yes: each answer is read on the deciding thread as it decides |

Lifecycle states added: the run's `Running` and `Ended`, or `Panicked` at a step; in the exact replay each process's `Running` or `Stopped(why)`, why being a gap, a call with no answer, or a departure; a call's answer, `Recorded` or `Miss`; a hand-off's delivery, `Matched` with its recorded take or `Unmatched`. Removed: the world server's held steps, its deeds' waiting reactions and its staleness rules (section 1).

| Type | Invalid value it can hold | Why a type cannot remove it |
| --- | --- | --- |
| A call's answer, `Recorded(raw)` or `Miss(kind)` | a miss answered as a gone element's failure, which the code under test takes as real | The code must run on to show what else a change does (section 4.2). The one function that answers a miss lists it, so none is answered unlisted, and a scenario with a miss never passes. |
| A hand-off's delivery, `Matched { take }` or `Unmatched` | none | |
| An epoch | a count of another process's arrivals | none: each `World` counts its own, and a call reaches only its own process's `World` |
| A registration's recorded id | the id of a registration the replay has removed | none: the removal drops it |
| An item read back | a resource no replay has, such as a child's handles | none: an item that carries one is written as the reducer's input takes it, and read back as that (section 4) |
| An exact replay's process, `Running` or `Stopped(why)` | none | |

| Rule | What keeps it |
| --- | --- |
| World inputs reach a process in their recorded order, each before the hand-offs that follow it in the log | the scheduler releases each process's world inputs in its log's line order, each before the first hand-off whose matched recorded line comes after it |
| A call is answered once, after it is made, at its recorded duration | the scheduler queues its one answer at the call's time plus its matched duration; a miss is answered at once |
| A miss is answered and listed together, once | one function does both |
| A recorded line is matched once | the key's count advances at each match |
| A recording is replayed only in the loader's format | the loader refuses another version, naming the commit its header holds (section 6.4) |

| Resource | May use it | May block on it | May drop it |
| --- | --- | --- | --- |
| The loaded recording and every `World` | the replay's one thread | none | the replay, at its end |
| The watchdog (`main.rs`) | its own thread, which reads nothing of the replay | none | the process's exit |

| Resource | Owner | Until |
| --- | --- | --- |
| The loaded recording | the replay | its end |
| A replayed element, by recording id | the reader under test, as the live reader holds it | its release; the leak check judges what is held at the end |

| Failure | Becomes |
| --- | --- |
| The recording does not load: another version, or a line the loader refuses | the scenario fails, naming the line, or the commit whose tools open it |
| A call the recording does not answer at its epoch | a miss (section 5.2) |
| A `call` with no `answer`, a hang or the process's end | exact replay: the job stops there; test replay: the call is never answered, as it was not live, and the replay's clock runs on, so what the reducers did meanwhile runs again |
| A matched item whose recorded predecessor is never produced | delivered at its recorded take time, and listed as a departure |
| A `gap` | exact replay: the process stops there; test replay: listed, and a `take` of a stamp lost in it delivers nothing |
| `Raw::Unrecognized` or an operand's `HRESULT` in a program's answer | decoded by the one decoder, as the live run decodes it (section 3.1) |
| An `end` that is `unknown` | shown; nothing |
| A panic in the code under test | the replay stops; later steps are `not judged` |
| A replay past 20 s | the watchdog fails it, as today |

| Tool | Sequences it can produce that reality cannot | Real ones it cannot produce |
| --- | --- | --- |
| The test replay over the committed corpus: each scenario's `recording.sqlite`, recorded on the rewrite, replayed with its speech judged against the snapshot and `nvda.txt` | an order of hand-offs a changed build makes that its live run would not, listed as departures, never judged | the timing of calls no recording timed; another order of real threads |
| The exact replay | none: it takes recorded order only | anything not recorded |
| The completeness check after each live run (section 4.3) | none: the run's own recording, with its own build | an order of threads the run did not meet |
| The broken-on-purpose cases, each a copy of a committed recording changed in the test before it is replayed: one `answer` removed must miss; one `take` moved must depart in the exact replay; one hand-off's `send` removed must fail to load; one utterance's words changed must fail on speech; a probe job (`probe`, the replay's stand-in for a feature) that reads a property the run never read must miss; a reader that answers a request twice, or never, must fail `Bench::result`; an id held past the end must fail the leak check; a `speaker.rs` whose lengths differ between two runs must fail the run-twice check | by intent, one sequence no run makes per check, which exists only to show the check fails | none: each check's real cases are the corpus's |
| The replay runner's unit tests (the skeleton's item: no typed world builder, Dickson, 2026-12-09): the report's verdicts, the matching's k-th rule and epochs, the speaker's lengths and marks, and, with no scenario named, every scenario with a recording replayed, each over lines of a committed recording | none: the lines are recorded | anything the corpus lacks |

### The replay build's amendment: an API trait at every boundary

This amendment is for review before it is built (Claude, 2026-12-11). Dickson ruled that every input and every outgoing call be recordable and replayable by construction, not site by site, and that the compiler enforce it (Dickson, 2026-12-11).

The replay built so far answers the readers' cooked `Platform` trait (`replay.rs` of `verbatim-reader-rules-rewrite`, 1,155 lines, which this build deleted). That trait's 43 methods are therefore composed three times: by the live `WinPlatform`, by `Scripted` and by the replay. Recording, meanwhile, is bolted onto each call site with a string kind.

This amendment replaces two parts of the design:

- section 3.1's "The `Platform` trait does not change";
- section 5's `ReplayPlatform`.

It also replaces section 3.10's description of `recorder::get` as the way every writer records.

#### The pattern

- **An API trait for each boundary.** Each method is exactly one call into Windows, an application or the process's surroundings. It decides nothing: no failure is classified, no miss becomes a value, and no two calls are joined. Its arguments and its answer are plain serde types: handles, ids, integers, UTF-16, an `HRESULT` and a raw `VARIANT`. An object the API hands out is an associated type: live, the COM pointer or the owned handle; in replay, the object's recording id.

  The traits:
  - `UiaApi`: UI Automation;
  - `MsaaApi`: MSAA, IAccessible2 and WinEvents;
  - `WindowsApi`: user32's window and message calls;
  - `ProcessApi`: kernel32's process calls;
  - `LinkApi`: the shells' ports, pipes, children, the guardian page and the ready event;
  - `ClockApi`: the clock;
  - `FilesApi`: reading a file and listing a folder.
- **A typed call enum for each API, never a string.** Each trait has its own call enum (`UiaCall`, `MsaaCall`, and so on), with one variant per method carrying that method's arguments; objects appear in it as their recording ids. One serde `Call` enum holds them all, and a `call` line holds it in place of `kind: String` and `args: Vec<Raw>`. Each method's answer has its own serde type.
  - The replay matches a call by the enum's equality; section 5.1's rule is otherwise unchanged.
  - The loader parses every line into these types once, and a line that does not parse fails the load.
- **The same pattern for callbacks.** `UiaCallback` and `MsaaCallback` are typed callback enums. A registration method takes a sink for its callback enum, and the sink receives each callback as a value. Objects in a callback, such as an event's sender, are the API's objects; nothing is passed beside the callback through a thread-local.
- **One declaration per API.** Each API's methods are written once, as `fn element_from_handle(window: WindowHandle) -> Result<Element, Hresult>`, in a declarative macro. The macro writes the trait, the call enum's variants, `Recorded<A>`'s implementation and `Replayed`'s. A method therefore cannot exist without being recorded and replayed.
- **`Recorded<A>` records each API `A` implements.**
  - It calls `A`, and writes the `call` and `answer` lines.
  - At a registration it wraps the sink, so each delivery writes its `callback` line and then hands on the callback, with each object in it paired with a fresh recording id.
  - No call site records by hand (enforcement below).
- **`Replayed` implements every API from the log.**
  - It answers each call with the turn's next unused `call` line equal to it, and deserialises that line's `answer` as the method's answer type. A call the log lacks is a miss, never a default.
  - It delivers each recorded callback into the sink registered for it, at its recorded turn.
- **`Live` implements every API over Windows.**
- **`Platform<A>` is the deciding layer.** It keeps its name and becomes a struct generic over the readers' APIs, in the logic-tier crate `verbatim-reader-rules-rewrite`. It holds every composition and parse.
  - Live, the readers run `Platform<Recorded<Live>>`.
  - The replay runs `Platform<Replayed>`.

  Both run the same `Platform`. The steps that today take a `P: Platform` take a `Platform<A>`.
- **Core's windows follow the same pattern.** `RawWindows`, `Composed<R>`, `SystemRaw` and `ReplayRaw` become `WindowsApi` with `ProcessApi`, `Composed<A>`, `Live` and `Replayed`.

The proposed names are kept. Four traits are added to them:

- `ProcessApi`, because the guardian and `verbatim-process` use the process calls without the rest of `WindowsApi`;
- `LinkApi`, `ClockApi` and `FilesApi`, because the shells' inputs from their pipes, their clock and their files are inputs too.

#### Choosing recording at start

The readers always run one type, `Platform<Recorded<Live>>`, so nothing is compiled twice.

The choice is the recorder `Recorded` holds. `Live::start` parses the command line before any thread starts (section 3.10) and builds it: `Recorder::Off` or `Recorder::On`. Nothing changes the recorder while the process runs.

With recording off, each call costs one check of the recorder. That check is today's `Recorder::call`'s `let Self::On(log) = self else { return make() }`, moved and not added, and it costs a predictable branch beside a call that crosses into another process.

#### How the compiler enforces it

- **Only `Recorded` can write an input line.** The traits, their call, answer and callback enums, the macro and `Recorded<A>` live in `verbatim-windows-calls`, as its `api` module, with the values a recording keeps of them (Dickson, 2026-12-12); it is in the vocabulary tier, since they describe Microsoft's APIs and no NVDA behaviour, and it reaches no file, thread or clock, since the readers' deciding layer, on a reducer's path, names it (`books/dev/src/reference/testing.md`, "The crates on a reducer's path"; Claude, 2026-12-11). `Recorded<A>` writes through the `Writes` trait, which `verbatim-recording`'s `Recorder` implements; each of its methods takes an `Only`, whose field is private to the `api` module, and the `api!` macro is that module's own. So only `Recorded<A>` and its objects can write a typed line, and a Windows crate that records by hand fails to compile. The `Recorder`'s own string-kind `call`, `callback`, `mint` and `release` stay public until the hand-written sites move behind the traits.

  `recorder::get` becomes `pub(crate)` too. The recorder is instead handed out by `Live::start`, to `Recorded` and to the shells' neutral halves.

  What stays `pub`:
  - the hand-off lines between a process's own threads (`send`, `take`, `pipe_send` and `due`, section 3.3), which the shells' neutral halves write;
  - `observe`, whose lines are outputs the replay compares or ignores and never answers from.

  No scan is needed: Rust's privacy refuses every other caller.
- **`Live` is the only door to Windows.** `Live` sits in a new Windows-tier crate, `verbatim-live`, the only crate on the readers' side that depends on Windows: on `verbatim-uia`, `verbatim-uia-rops`, `verbatim-ia2`, `verbatim-win32` and `verbatim-process`, and on the `windows` bindings.
  - Its modules are all private.
  - Its `lib.rs` exports, as built: `Live` and `System`, the readers' and Core's implementations of the APIs; the object types their associated types name (`Element`, `Range`, `Object`, `Process`, `Request`, `Hook`, `Walker`, `Condition`, `Pattern`, `Group`, `Focus`), each a newtype with a private field and no inherent method, so another crate can hold, clone and drop one but never reach the pointer inside it; the call gate's `Charge`, `Lease` and `Leased`; the start's `Line` and `Logged`; the `reader` module (`events`, `platform`, `shell`, `worker`, and `listener`, `outpost` and `Started` to begin a reader); and the `core_shell` module, whose `Shell` is Core's `ShellApi`, with `report`, `end`, `fail` and `park_forever`, and whose `door` names the items Core's shell takes from `verbatim-process`, each classified below.
  - Rust's privacy makes every other item unnameable. The crate's surface is its `lib.rs`, and widening it means editing that one file.
- **The Windows crates keep their surfaces.** `verbatim-uia`, `verbatim-ia2`, `verbatim-win32` and `verbatim-process` keep their present `pub` surfaces, because mockapp, `verbatim-api-matrix`, `verbatim-inspect` and the guardian use them as providers and tools.
- **`verbatim-reader-windows` keeps only its two binaries.**
  - Its library goes. `platform.rs`'s compositions, `events.rs`'s plan and routing, `programs/`'s choice of steps, `worker.rs` and `shell.rs` move into `verbatim-reader-rules-rewrite`, which is in the logic tier.
  - Its calls into Windows move into `Live`.
  - Each binary is a `main` that calls `Live::start`, builds a `Platform` and runs the neutral shell. Its dependencies are `verbatim-live` and neutral crates.
- **What the tier check adds.** Rust cannot forbid a crate from declaring a dependency, so the tier check reads `cargo metadata` with no platform filter, as it does now, and checks three rules:
  - `verbatim-reader-windows` depends on no Windows-tier crate and no `windows` binding except `verbatim-live`.
  - `verbatim-core-shell` depends likewise only on `verbatim-live`, plus a named list of crates not yet behind an API, each with a written reason as the shared-state baseline has. The list is `verbatim-audio-wasapi`, `verbatim-gui`, `verbatim-input-windows`, `verbatim-control`, `verbatim-synth-hosted` and `verbatim-synth-capture`.
  - Nothing else depends on `verbatim-live`.

  `verbatim-process` is not on the list: everything the shells take from it is mapped below.

#### What the shells take from `verbatim-process`, mapped

Each use, found by searching the two shells' sources for `verbatim_process::`:

| Use | Shell | Maps to |
| --- | --- | --- |
| `arguments` (`OutpostOptions`, `Pipes`, `rewrite::OutpostLine`, `rewrite::ListenerLine`) and `inherited_pipe_handles` | both | `Start`, which `Live::start` parses once; the pipes and inherited handles are `LinkApi` objects in it |
| `recording::args` (`CoreRecording`, `ChildRecording`, `Recorded`, `Refused`) and `recording::start` (`start`, `Build`, `Starting`) | both | `Live::start`, before any thread: it parses them, starts the recorder and records `Start` |
| `log` (`start`, `LogFolder`, `finish`, `on_error`, `write_panic_line`) and `report_error` | both | `Live::start` starts the writer and installs the panic line; `finish` is `Live`'s end; the neutral halves log through `tracing`, and a start failure is `Live::start`'s error; all are outputs, never answers |
| `clock` (`now_us`, `start`, `Unplaced`, `hand_on`) | both | `ClockApi::now`; the clock's offset is part of `Start`; `hand_on` is part of `LinkApi::launch`'s environment |
| `transport` (`Parts`, `PortReader`, `Reading`, `BlockingWriter`, `put_frame`, `EVENT_PIPE_BUFFER`), `overlapped` (`End`, `Flow`, `pipe`, `Completion`), `link` (`Inbox`, `RootPort`, `RingPoster`, `ReadSet`) and `port_queue` (`PortQueue`, `Poster`) | both | `LinkApi`: `wait(until)`, answering a completion or `Due`; `read` of a pipe's bytes, answering the bytes or the pipe's end with its cause; `write` of a frame, answering a failed write; `post` |
| `link::decode` and `Undecoded` | both | neutral code beside the shells' halves: a frame's decode decides nothing about Windows |
| `scheduling` (`ThreadPriority`, `prioritize_role`) | both | `Live::start` for the main thread, and `Live`'s start of each thread the binary starts, as each is set now |
| `child::end_without_detach` | both | `LinkApi::end(child)` |
| The launch of a reader | Core | `LinkApi::launch(role, line)`, answering the child and its pipes, or the failure's code |
| `held` (`IgnoredProcesses`, `BadPids`, `IGNORE_PIDS_ENV`) | Core, and the listener | the variable is part of `Start`; Core holds the processes it names by `ProcessApi`'s recorded `open` and `wait`, through the one parse and hold of `verbatim_core_shell_logic::start` (`ignored_pids`, `Ignored::hold`), which the replay runs over the same calls, so it holds exactly the processes live held; the listener takes the pids Core held from its command line, recorded in its `Start` |
| `guardian::page` (`GuardianLink`, `LinkMiss`, `CrashReason`, `crash::Claim`, `crash::Snapshot`) | Core | the page is opened by `Live::start` and is part of `Start`; its writes are `LinkApi` calls with an empty answer |
| `guardian::page::crash` (`raise_access_violation`, `park_forever`) | Core | the test fault is part of `Start` (`Fault`), and its act is `LinkApi::fault`, recorded before it ends the process |
| `event` (`set_named`, `Event::named`) | Core | the ready event is part of `Start`; its signal is `LinkApi::ready` |
| `Kept` | Core | `LinkApi::read`'s answer type |

As built for Core's shell (Claude, 2026-12-11): the harness's ready event and a test's fault are the recorded calls of `ShellApi` (`verbatim_live::core_shell::Shell`), which a worker's `LinkApi`, whose one read is `abandoned`, does not share. Every other row is an item `verbatim_live::core_shell::door` names, with no call line: what Core's link reads, launches and waits for reaches Core's thread as stamped hand-off lines, and what Core writes, launches and ends is the reducer's effects, which the replay steps again, so a call line would write the fact twice. The guardian's page is only written by Core, its busy stamp each turn and its exiting signal once, and holds no input the replay reads, so neither is recorded (Dickson, 2026-12-11).

As built for the readers (Claude, 2026-12-11): the parse of a reader's line gives the pipes it inherited as an `InheritedPipes`, neither `Clone` nor `Copy` and made only by that parse, which `verbatim_process::take_inherited_pipes` consumes, checking each value names an open pipe before wrapping it, so `verbatim-live` forbids unsafe code and the take needs no flag.

Each item the door names, classified by following its uses in Core's shell (Claude, 2026-12-11): (a) an act whose request is a reducer effect the replay steps again, or whose answer reaches Core's thread as a stamped hand-off or in the `process` line's `Start`; (b) a read whose answer feeds a decision of the reducer's or the shell's, which is a recorded call; (c) the shell's own plumbing, whose answer it decides nothing on.

| Item | Class | Why |
| --- | --- | --- |
| A reader's exit code, `Kept::exit_code` before | (b) | it is the reducer's `Exited` input: `Windows::exit_code` in `verbatim-core-shell-logic` opens the child by its id, which Core's held handle keeps from reuse, and reads its code through Core's recorded `ProcessApi`; the replay makes the same read where the shell does, and `Kept::exit_code` is deleted |
| `link`: `Arrived`, `ReadSet`, `ReadControl`, `Decode`, `decode` | (a) | what the I/O thread reads reaches Core's thread stamped by its `receive` line |
| `link`: `Inbox`, `Unposted`, `Poster`, `PortQueue`, `port_queue`, `RingPoster`, `RingTaker` | (a) | each item crosses stamped by its `send` line and Core's `take`, a key by its `key` line |
| `link`: `RootPort`, `Woke`, `SleepTimer`, `Slept`, `run::now_us` in the wait | (c) | the wait's own timing: whether a due is stepped is decided over the recorded clock and written as a `due` line |
| `link`: `RootPort::associate` of a launched child's pipe | (a) | a failure is posted by Core's thread to itself as `Item::Unjoined`, so the pipe's end reaches the reducer stamped; before, it was an inline input the replay could not make |
| `link`: `PipeWriter`, `Unsent`, `Completion`, `encode` | (a) | a write is the reducer's `Send` effect; a failed write only drops later frames, and the child's end reaches the reducer by its pipe's read end |
| `launch`: `launch_kept`, `ChildSpec`, `ChildEnds`, `Kept`, `pipe`, `End`, `Flow`, `EVENT_PIPE_BUFFER`, the lines, `OutpostOptions`, `Pipes`, `ChildRecording`, `CoreRecording`, `Recorded`, `Refused`, `Build`, `Starting` | (a) | a launch is the reducer's `Launch` effect, and its answer is the launcher thread's stamped `Launched` or `LaunchFailed`; the recording's arguments are in `Start` |
| `process`: `ExitWait`, `Exiting` | (a) | the wait's callback posts `Exited` or `Stop`, stamped; a wait that cannot start ends the child, posted as `Item::Unwaited`, stamped |
| `process`: `end_without_detach`, `Kept::terminate` | (a) | Core's end and the reducer's `EndChild` effect |
| `process`: `IgnoredProcesses`, `BadPids`, `IGNORE_PIDS_ENV` | (b) | the set decides the reducer's input for a program's opening; its pids are parsed from `Start`'s variable and each is held by recorded `ProcessApi` calls on Core's main thread, which the replay answers there, so a process live could not open, or found exited, is left out in both (Claude, 2026-12-12) |
| `process`: `read_process`, `ProcessRead` | (a) | Core's own run, which reaches the reducer in the stamped `Reducing` hand-off |
| `guardian`: the page, `Started`, `StampWriter`, `ExitingSignal`, `Stops`, `GuardianLink`, `LinkMiss`, `StampReader` | (a) | written only (Dickson, 2026-12-11); its stop events reach Core as stamped `Stop` items |
| `guardian`: `claim`, `Claim`, `Snapshot`, `CrashReason`, `install_exception_filter`, `park_forever` | (c) | the crash handshake, after which the process ends |
| `run`: `start`, `finish`, `on_error`, `write_panic_line`, `report_error`, `LogFolder`, `Chosen`, `FOLDER_VARIABLE` | (c) | logging, an output; `on_error`'s `ErrorLogged` crosses stamped |
| `run`: `hand_on`, `at_us`, `Unplaced`, `now_us` on the speech side | (c) | the clock's hand-on to children, and the speech side's stamps, which reach Core inside stamped `Spoke` items |
| `run`: `ThreadPriority`, `prioritize_role` | (c) | each thread's set-up |

#### Inputs that do not come through an API today

- **The clock.** Every read of the time goes through `ClockApi::now`: `Platform<A>`'s `now` and the shells' `now` before each step, which today are `recorder::get().now(clock::now_us)` (`crates/verbatim-live/src/reader/shell.rs` 756 and 779). The reader's wait on its port with its due is `LinkApi::wait(until)`, and its `Due` answer is the `due` line (`shell.rs` 632 and 775). So the replay steps a due where the recording did.
- **Start's reads.** Every read a process makes of its environment, at any time, is part of `Start`:
  - the command line;
  - `VERBATIM_LOG_FOLDER`, the test audio and fault variables, the control pipe, the ready event and `VERBATIM_IGNORE_PIDS` (`crates/verbatim-core-shell/src/main.rs` 70 to 218, `first.rs` 102);
  - the settings file's bytes, or the read's error (`first.rs` 45);
  - the process's own folder and its own process.

  `VERBATIM_TEST_RELEASE_ON_A_REFUSING_THREAD` is not an input: it is read only inside a `#[cfg(test)]` module (`crates/verbatim-live/src/reader/events.rs` 547 to 575), by a test that runs itself as its own child. It moves with `Live`'s tests.
- **Files read while running.** Those that feed replayed code go through `FilesApi`:
  - a sound's file, for the speech side (`crates/verbatim-audio/src/sound.rs` 127);
  - the locale files (`crates/verbatim-i18n/src/lib.rs` 185 to 198).

  `verbatim-audio` and `verbatim-i18n` are vocabulary crates and take a `FilesApi` generically.

  **The GUI's rule** (Dickson, 2026-12-11), stated here only. The GUI is not replayed. So its own file reads, the theme folder's list (`crates/verbatim-gui/src/theme_panel.rs`) and its sound preview, go through neither `FilesApi` nor the blob store (section 6.6); only reads that feed replayed code do, which are Core's start, the locale files and the speech side's sounds. What crosses between Core and the GUI is recorded instead: each decision of the user's, as a message to its owner, and each of Core's requests to the GUI with its answer, through the typed menu API being built.

#### Callbacks

- **WinEvents.** `MsaaApi::set_win_event_hook(range, sink)` registers a hook and answers the hook as an object with its own recording id. Each WinEvent arrives at the sink as an `MsaaCallback::WinEvent` holding the hook, the event, the window, the object and child ids, the thread and the time. `Recorded<A>`'s wrapped sink writes it as the `callback` line that `crates/verbatim-ia2/src/hook.rs` 551 to 566 writes by hand today.
- **The filter.** The hook's filter (`win_event::filter`, neutral already) runs in the sink over `WindowsApi` for its reads of the desktop, the foreground and a window's class (`hook.rs` 63 to 95 today). Which hook heard an event is the callback's own hook. The filter compares that hook with the desktop-name hook it registered, both by their recording ids, so the "is desktop name hook" call line (`hook.rs` 580 to 590) goes.
- **UI Automation.** Each handler's invocation arrives at its sink as a `UiaCallback` variant: focus changed, property changed (with its raw `VARIANT`), structure changed, notification, and the rest. The sender is in the variant, as an object. `delivered_sender()` and its thread-local `SENDER` go (`crates/verbatim-uia/src/com.rs` 385 to 455), and so does `record_arrival`'s hand-written line.

#### The call gate and the call counts

The thread-local gate (`crates/verbatim-win32/src/calls.rs`: `install`, `check`, `uninstall` and `take`'s counts) moves into `Platform<A>`, which holds the gate and the count.

- **The gate.** Before each counted call, `Platform` asks its gate. The gate reads its worker's charge through the API, as `LinkApi::abandoned`, so live reads the charge and replay reads the log.
  - `Recorded` writes a `refused` line only when the gate refuses, so a call let through writes nothing more.
  - `Replayed` answers `abandoned` true exactly where the log holds a `refused` line next for that turn.

  A refusal is thus decided in `Platform`, where the replay runs it, and recorded where it happens.
- **Which calls count.** Whether a call counts is a property of its call enum's variant, one exhaustive match with no wildcard. `Platform` counts each counted call it lets through, and the worker's neutral half takes the count around each entry, as `take` does now.
- **The reader's main thread.** It is given only `LinkApi` and `ClockApi`, so it cannot make a counted call at all, and the `Refusing` gate (`crates/verbatim-live/src/reader/events.rs` 125 to 138) goes. Its check that it releases no application's COM object (`forbid_com`) stays in `Live`, set by `Live::start` for that thread.

#### Object references

- **Each reference has its own recording id.** A clone of a recorded object mints a new id, with a `mint` line naming the id it copies. Each drop releases its own id. `Replayed` does the same: each id it holds names the recorded object it was minted from, and a release ends only that id. So a clone's release cannot make a false miss on another reference.
- **`MayBlock`, `Opens` and `stray`** become associated items of `UiaApi`. `MayBlock`, which proves a thread may block, and `Opens` keep their roles. `stray` takes an element dropped on its way to a thread that may block: live, it sends the element there; recorded, it also writes the element's `release` there; replayed, it releases the id.
- **`canonical`**, the address of an object's canonical `IUnknown` (`crates/verbatim-ia2/src/accessible.rs` 144), is a `MsaaApi` method, so the identity it gives is recorded and replayed.

#### The items

- **The readers' APIs, method by method:**
  - `UiaApi`: the element, cache request, walker, text pattern and range calls, `SetFocus`, `Select`, the provider probe, the registration calls (`AddFocusChangedEventHandler` and its kin, `CreateEventHandlerGroup`, `CreateCacheRequest`, `GetRootElementBuildCache`), and `run`, which runs a remote program.
  - `MsaaApi`: `AccessibleObjectFromEvent`, `accNavigate`, `accParent`, `accChild`, `accChildCount`, `AccessibleChildren`, `get_acc*`, `IAccIdentity`, `WindowFromAccessibleObject`, `canonical` and `SetWinEventHook`.
  - `WindowsApi`: `SendMessageTimeoutW`, `GetLastError`, `IsWindow`, and Core's present `RawWindows` calls.

  `WinPlatform`'s compositions move into `Platform<A>`:
  - the walker and request caches;
  - `text_pattern` then the range;
  - clone then change;
  - `elements`' fill per named element;
  - `CHILDID_SELF` as the object itself;
  - `object_child`'s ids;
  - the identity read once;
  - `locale`;
  - the window message's rules for gone and abandoned.
- **A remote program's call is typed.** `UiaCall::Run` carries the element, the ranges it imports and the program as typed steps, never its bytecode: each fused step's shape (`verbatim_recording::api::program::Shapes`), not its `Op`, since a point found by calls before the program is an imported range, which an `Op` cannot name (Claude, 2026-12-11). Its answer is each register read raw (`ProgramAnswer`). `Live` emits the bytecode with `verbatim-uia-rops` (`program/emit.rs` in `verbatim-live`), and the logic tier chooses the steps (`programs` in `verbatim-reader-rules-rewrite`).

  Its failure is answered as its kind, each with its code, in place of one bare `HRESULT` (`crates/verbatim-uia-rops/src/operation.rs` 409 to 415). The kinds are:
  - `Unavailable`, `Import` and `Execute`;
  - `Uia`, `ResultType` and `Unsupported`;
  - `MissingResult` and `Failed`.

  With the kind answered, the choice of plain calls for a window after a failure (`programs/mod.rs` 595 to 602) is `Platform`'s and replays.
- **The decoders' inputs are answered raw:**
  - A `VARIANT` is answered as its type tag and payload. `Variant::of`'s rules (`crates/verbatim-uia/src/com.rs` 295 to 335) become `Platform`'s one parse, `answers::new_value`. `variant_bool`'s miss (`com.rs` 258) becomes an error, not `false`.
  - MSAA's children and steps are answered as the raw `VARIANT`s that `accNavigate`, `accChild`, `accParent` and `AccessibleChildren` give.
  - `ranges_of` and `elements_of` call `Length` and each `GetElement` through the API, so a failure is kept, not dropped (`crates/verbatim-uia/src/text.rs` 78 to 86, `element.rs` 316 to 323).
- **One rule for "ended".** `ProcessApi` holds `open(pid, access)`, `created`, `exit_code`, `image`, `wait(handle, timeout)` and `close`. One neutral rule, `run_state`, decides over them: a run has ended when its id opens no process, or opens one created at another time, or a wait of zero on it is signalled; otherwise it runs. The rule uses a wait of zero, not `STILL_ACTIVE`, since a process may exit with code 259.

  It replaces five rules:
  - `check_run` and `open_to_wait` (`crates/verbatim-win32/src/process.rs` 262 to 361);
  - `process_state` (`crates/verbatim-reader-rules-rewrite/src/answers/windows.rs` 120 to 141);
  - `held.rs` 131 to 150;
  - the guardian's reads of a wait and then a code (`crates/verbatim-process/src/lib.rs` 184 and 355, `guardian/job.rs` 186 to 196).

  `verbatim-win32` gets a `process::Live` for `ProcessApi`, which the guardian and `verbatim-process` use with `run_state`. Their blocking waits stay waits on the same handle. `process_raw`'s reconstruction of codes (`process.rs` 108 to 110) goes, since the open's own failure is answered.

  Core's checks of ignored processes go through Core's recorded `ProcessApi` (`first.rs` 99 to 110), and so does the listener's (`listener.rs` 136).
- **The shells' neutral halves.** The two shells' loops move into `verbatim-core-shell-logic` and `verbatim-reader-rules-rewrite`, over `LinkApi` and `ClockApi`:
  - Core's shell's `serve`: the wait, the due check, `take` and the steps;
  - a reader's `turn`, `due_if_passed`, `step`, `effect` and `exit_code` (`crates/verbatim-live/src/reader/shell.rs` 629 to 948).

  Each process's start is one typed `Start`, which `Live::start` reads once and records as the process's first line after the header. The replay then runs the shells' own halves, and two copies go:
  - `verbatim-scenario-replay`'s `core.rs` and `reader.rs` loops;
  - the bench's copies: its effect dispatch, its stop at the first failed registration, and its `Await` that never answers.
- **The registration plan and its routing** move into neutral code:
  - the plan: `FOLLOWED`, `desktop_parts`, `follow_parts` and `group` (`crates/verbatim-live/src/reader/events.rs` 205 to 420);
  - the routing of a callback to its registration (`events.rs` 150 to 200).

  `UiaApi`'s registration calls carry the follow, window, event and cache ids they register. The registration thread's queue is stamped, and its `superseded` skip is a recorded line, so the replay routes each recorded callback by the live routing.

Outside this amendment, and covered by the tier check's named list:

- the keyboard hook's glue. The permit gate and the hook's start are already shared, built on this branch.
- speech and the synthesizer link;
- audio output;
- the GUI;
- the guardian's state machine. It runs in its own process, which records only observation lines, and no scenario replays the guardian, so it has nothing to replay yet. It is staged after the readers and Core's shell, and its process reads already use `run_state` above.

The extension host is a future process role over the same API traits: its imports' calls and its start are recorded and replayed as Core's and the readers' are, so a user's recording replays with the same extensions loaded (Dickson, 2026-12-11). It is built with the extensions phase's host.

The remote walk of descendants is not in this amendment. It is a mechanism for speed, to be measured first and put to Dickson as its own item.

#### Speech

No sequence's speech changes. The product's decisions are moved, not changed, and the replay compares what Core hands its speech queue, as it does now. If a moved rule shows a difference in replay, the move is defective, and the committed recordings, which must still replay with the same speech, find it.

#### States added

None in a reducer:

- `Replayed` holds the turn's cursor, the used lines and the map from each live id to its recorded object, as the replay's `World` does now.
- `Recorded<A>` holds `A` and its recorder.
- The gate is the value `Platform` holds in place of the thread-local, with the same states: open, or abandoned.

#### What it replaces, and what relied on it

| Replaced | Relied on by | Maps to |
| --- | --- | --- |
| `replay.rs`'s cooked `ReplayPlatform` (1,155 lines) | the scenario replay's readers | `Platform<Replayed>` |
| The cooked `Platform` trait, 43 methods | every step, and `Scripted` | `Platform<A>`, the struct; `Scripted` becomes a scripted implementation of the API traits, for unit tests of logic |
| `WinPlatform`'s 42 `record` sites and its compositions (`crates/verbatim-live/src/reader/platform.rs`, 1,497 lines) | the readers | `Platform<Recorded<Live>>`; the sites become `Live`'s methods |
| `Recorder::call`'s string kinds and hand-built argument lists, at 17 sites writing a `Debug` text | every recording's matching | the typed call enums; old recordings are not read (no compatibility with old dumps) and are recorded again |
| `recorder::get` at 75 call sites outside tests, in 11 crates | every writer | the recorder `Live::start` hands out; input lines only through `Recorded` |
| The hand-written `callback` lines and `delivered_sender` | the replay's delivery of callbacks | the typed callback enums through wrapped sinks |
| The thread-local call gate and counts, and the `Refusing` gate | the outposts' workers, the reader's main thread | the gate and the count in `Platform`; the main thread given no counted API |
| `Variant::of` and `raw_variant`, two decoders | every UI Automation value | one parse in `Platform`, over the raw tag and payload |
| The remote program failure's bare `HRESULT` | `programs/mod.rs`' choice of plain calls | the typed kind |
| Five rules for "ended" | Core's shell's `open`, the readers' `await_exit`, the outpost's `hold_run`, ignored processes, the guardian | `run_state` over `ProcessApi` |
| `RawWindows`, `Composed<R>`, `SystemRaw`, `ReplayRaw` | Core's window facts | `WindowsApi`, `ProcessApi`, `Composed<A>`, `Live`, `Replayed` |
| The shells' uses of `verbatim-process` | both shells | the table above |
| The scenario replay's own loops and the bench's copies | the replay | the shells' neutral halves |
| Registration lines with only an id and a runtime id | the replay's delivery of callbacks | lines with the plan's ids, routed by the live routing |
| Start inputs that are not recorded, and files read with `std` | nothing replayable | `Start`, and `FilesApi` |

Every mapping keeps a test that passes on the old code first:

- The committed recordings' replays, `cargo xtask scenario replay --exact`, test every move. They are recorded again once, with the typed calls, before the move, and replay with the same speech after it.
- A moved rule takes its old site's unit tests with it.

Logic tests that move to scripted API traits: the reader rules' 99 tests over the cooked `Scripted` are rewritten over the scripted API implementations, with the same assertions:

| File | Tests |
| --- | --- |
| `values_tests.rs` | 47 |
| `execute/steps_tests.rs` | 33 |
| `execute/calls_tests.rs` | 11 |
| `event.rs` | 2 |
| `event_tests.rs` | 2 |
| `scripted.rs`'s own tests | 4 |

`Scripted`'s 378 lines are rewritten, and each of these tests is first run against the old code.

#### Facts added or changed

| Fact | Owner | Writers | Readers |
| --- | --- | --- | --- |
| A call and its answer, a callback | the process's recorder | `Recorded<A>` alone | `Replayed`, the loader |
| A run's state | Windows; held nowhere | none | `run_state`, read at each decision |
| A process's start inputs | the process | `Live::start`, once, before any thread | the shell's neutral half; the replay |
| A worker's abandonment | the shell's main thread, as now | the shell | the worker's gate, through the API |
| A registration's plan ids | the registration thread's neutral plan | the plan | the routing, live and replayed |

#### Decisions made outside Core's running job

| Decision | Facts | Sees them, in order? |
| --- | --- | --- |
| A reader's run has ended (its `await_exit`), the outpost's held run | `ProcessApi`'s reads, made by the deciding process | yes: one rule over its own reads |
| A callback's registration | the registration plan, on the registration thread | yes: the plan and the routing run on that thread |
| A window goes to plain calls after a remote program fails | the failure's kind, on the reader's worker | yes: the kind is the call's own answer |
| A counted call is refused | the charge, read before the call | yes: read at the call, as now, and recorded when it refuses |

#### Mechanisms added for speed

None. `Recorded<A>` is a generic wrapper with no dynamic dispatch.

#### States: invalid values each new type can hold

| Type | Invalid value | Why the type cannot remove it |
| --- | --- | --- |
| A raw `VARIANT`, tag and payload | none: one variant per tag the readers read, and `Unread(tag)` for another | nothing to remove |
| An object's recording id in `Replayed` | an id already released | the log can hold a use after a release only if the product made one; `Replayed` refuses it as a miss |
| A call or callback enum's variant | none: each carries exactly its method's arguments | nothing to remove |
| `Start` | none: parsed once at the boundary, and a malformed input refused as a start failure | nothing to remove |
| A `verbatim-live` object newtype | none reachable: its field is private | nothing to remove |

#### Order

| Rule | What keeps it |
| --- | --- |
| A call's answer line comes after its call line, once | `Recorded<A>` writes both around the one call |
| A `refused` line comes in place of its call's line | `Recorded<A>` writes it when the gate refuses, and the call is not made |
| A `release` comes after its `mint`, once per reference | each reference's id is dropped once |
| A process's `Start` line comes before any other of its lines | `Live::start` writes it before any thread starts; the loader refuses a log whose first line after the header is not a `Start` line |
| A registration's call comes before its callbacks | the sink exists only once the registration is answered; the replay's existing miss for a callback of a registration never made |

#### Threads

| Resource | Used by | Blocks on it | Dropped by |
| --- | --- | --- | --- |
| A COM object inside `Live` | the thread that holds it, as now | no change | as now, on a thread that may block (`stray`) |
| A process handle from `ProcessApi::open` | the deciding thread | a wait of zero never blocks; the guardian's and Core's exit waits block on their own threads, as now | its owner, by `close` at drop |
| A callback sink | the thread the API calls it on, as the handlers run now | nothing new | the registration's end |
| `Replayed` | the replay's one thread | nothing | the replay |

No work moves between threads or processes: the code moves between crates, and each piece runs on the thread it runs on now.

#### Lifetimes

| Resource | Owner | Until |
| --- | --- | --- |
| A process handle | an owned handle type of `ProcessApi`'s caller | its drop, which calls `close` once |
| A recording id | the reference that holds it | that reference's drop |
| A callback sink | its registration | the registration's removal |

#### Failures

| Failure | Becomes |
| --- | --- |
| A Windows or COM call fails | its `HRESULT` in the answer; `Platform` classifies it with `answers::failure`, the one decoder |
| A remote program fails | its typed kind with its code; `Platform` decides the plain-calls path and the step's `CallError` |
| A process cannot be opened | its open's code; `run_state` gives `Refused` for access denied, ended for an id that opens no process, and `Failed(code)` otherwise |
| `Live::start` fails | the process's start failure, as now, logged and exited before any thread |
| The replay meets a call the log lacks | a miss, listed; the call answers `CallError::Failed`, so the replay runs on |
| A line does not parse into the call types | the load fails, naming the line |

#### Test tools

| Tool | Can produce what reality cannot | Cannot produce |
| --- | --- | --- |
| `Replayed` | nothing: only recorded answers and callbacks, in recorded order within a turn; an unrecorded call is a miss | any sequence no recording holds |
| The scripted API implementations, for unit tests of logic | any answer to any call | timing, and a call the logic does not make |

#### Size

These are estimates, without tests:

| Part | Added | Deleted | Moved |
| --- | --- | --- | --- |
| The seven traits, their call, answer and callback types, and the macro | about 600 | | |
| `Recorded<A>` and `Replayed`, written by the macro and its glue | about 350 | `replay.rs`'s 1,155, the 42 sites' closures | |
| `verbatim-live`, with `Live::start` and `Start` | about 300 | | about 1,400 of `WinPlatform`'s calls, the emit, the registration calls and the shells' Windows parts |
| `Platform<A>`'s compositions | | about 300, the second copy | about 900 |
| The `VARIANT`'s one parse | | about 80 | about 120 |
| The remote program's typed failure | about 40 | | |
| `ProcessApi` and `run_state` | about 150 | about 250 | |
| The gate and count in `Platform` | about 60 | about 120 of the thread-local gate | |
| Callbacks through sinks | about 100 | about 150 of hand-written lines and the thread-local | |
| The shells' neutral halves | | | about 900 |
| The registration plan and routing | about 80, its lines | | about 400 |
| `FilesApi` in i18n and audio | about 50 | | |
| The tier check's rule | about 60 | | |
| **Total** | **about 1,800** | **about 2,050** | **about 3,700** |

The reader rules' 99 tests are rewritten beside this. NVDA records nothing, so there is no NVDA figure to set it against.

## 13. Decisions for Dickson

1. **Threads and work.** With recording on, each thread in section 3.9 writes its own lines under one lock per process; the hook thread puts each key's record in a ring of its own, which Core's shell drains when it next takes the hook's ring, with no wake added; the audio thread pushes its pass records into a ring of their own, which its delivery thread drains and writes; the speech side writes the hook's speech posts as it takes them; a segment thread of each recording process makes the next segment, touching every page of it while it makes it and before it hands it over, so no root waits on I/O at a first touch and no segment is used by two threads (section 8.1), and retires a filled one (the thread: Dickson, 2026-12-10, in place of the log's writer, since logging moves onto `tracing-appender`); and the recording process, one process the guardian starts when recording is on, finalizes every log after the guardian's end and, at the `video` level, copies the screen on a thread of its own and joins the video (Dickson, 2026-12-09). No other thread is added. Recommended: as described. Approved (Dickson, 2026-12-09).
2. **How recording is enabled.** Ruled (Dickson, 2026-12-09): `--record <level>` and `--record-folder <path>`, parsed once by the guardian into one value that holds only valid combinations (section 3.10); no setting and no size cap. Nothing else needs a cap: a full disk stops a process's recording with a `stopped` line (section 8.2), and an end-to-end run is bounded by its scenario. Also ruled (Dickson, 2026-12-09): no default folder, so `--record` without `--record-folder` is refused. The levels' names, `detailed` and `video`, are Claude's (2026-12-09). Ruled (Dickson, 2026-12-09): no demo quality; every run uses one live encoding.
3. **Audio and the video.** Ruled (Dickson, 2026-12-09): the recording has two levels, and the suite runs at `video`, the recording with a video of the screen and Verbatim's audio, replacing the ruling that recording with audio is dropped; one recording process, `verbatim-recorder.exe`, which the guardian starts when recording is on and which outlives it until done, owns the whole recording, finalizing every log and, at the `video` level, copying the screen, feeding ffmpeg, joining the sound files and finalizing the video; the video and the recording's data start at the same instant; Verbatim announces the level at every Core generation's start, restarts included, and guardian.md's 1-second restart budget does not count it; videos are never saved into the repository by default. The synthesizer's chunks' audio is still not recorded, so the mixer is not re-rendered (section 3.6). Chosen by Claude (2026-12-09), for him to reverse: the audio is Core's tap writing a sound file per generation, which the recording process reads at its finalizing, over the audio streamed to it, since the files need no new link and survive either process's crash, and over loopback capture of the output device, since the suite's runs play to a null device that loopback cannot hear (section 7.5).
4. **Speech that differs from the recording.** Ruled (Dickson, 2026-12-09): any difference, rewording included, is a departure that forces a fresh recording, and is reported. Nothing to decide.
5. **The readers' logic tests.** Settled by the tests' rework, which moved the readers' tests onto `rig::Desk` and `scripted::Scripted` in `verbatim-reader-rules-rewrite` and deleted `readers.jsonl`, merged to main (db10ee13e). Not a decision.

6. **The names.** Ruled (Dickson, 2026-12-09): "world capture" becomes "run recording", shortened to "recording" where nothing else could be meant, and "trace" stays, naming each reducer's inputs in order (section 3.5). The build names the committed file `<name>/recording.jsonl` and the flag `--keep-recording`, and the roadmap item and design.md's section are renamed with it.
7. **An extension host may write its recording.** An AppContainer host cannot write the recording's folder; Core's shell would grant the host's AppContainer the right to create files in that host's own subfolder of it, only in a run started with `--record` (section 3.10). This is a trust boundary. Recommended: the grant. The other option, the host's lines sent to Core over its pipe, adds a kind of message to Core's protocol, also his. Approved (Dickson, 2026-12-09), only in a recorded run. Built with the extensions phase's host (Dickson, 2026-12-10).

Points where the design departs from a ruling of his, each for him to confirm or reverse; the reviewer raised each:

- **The replay of remote programs** (design.md "Remote operations in the replay", Dickson, 2026-11-28: the replay runs them by the ordinary-call path). A recording holds no calls for a program's reads, so a program the live run executed is answered by its recorded raw results when the current code builds the same program, and those results go through the current decoder; segments cut into calls replay by calls as ruled (section 3.1). Recommended: accept, since a recording of Verbatim's own run cannot answer a path it did not take. Accepted (Dickson, 2026-12-09).
- **Where the trace's lines go during a recorded run.**
  - The ruling (design.md "The trace"; Dickson, 2026-11-19 and 2026-11-28): every reducer always writes its own inputs into a ring of 64 MiB in memory, with a snapshot of its state every half window; the ring is dumped on demand or at a death. The trace and world capture are two levels of one recorder.
  - What the design does instead: in a run started with `--record`, each trace line is written into the recording's log on disk, and not into the ring; a dump after a death then reads the log's last lines. Outside a recorded run the trace is exactly as ruled.
  - Why: otherwise every input would be written twice, to the ring and to the log; and a recorded run holds every input from its start, so it needs no snapshots to be replayed.
  - Accepted (Dickson, 2026-12-09).

8. **How each reader learns it records.** On its command line, as Core does (Dickson, 2026-12-10, in place of his approval of 2026-12-09 of a first message on each child's pipe): `ListenerLine` and `OutpostLine` gain `--recording-folder <path> --recording-generation <n> --recording-peer <n>` in a recording generation, every argument quoted, and `protocol.md`'s table "Launch lines and environment" gains them (section 3.10). Reason: a reader makes its first pipe read on its main thread through its completion port after it has joined the MTA, created `Hearing` and started its registration thread (`crates/verbatim-live/src/reader/shell.rs` 423 to 470), so a first message would need a second, synchronous read of an overlapped handle before any of them, and a message in Core's protocol, while the command line is parsed first already. Recording is still fixed at each process's start (Dickson, 2026-12-09).

9. **No zip.** Recorded as Claude's (2026-12-09), following Dickson's ruling that recording is end-to-end only, through a folder, for now (2026-12-09): the harness reads the folder's `recording.jsonl`, which the recording process seals. One file for users comes with the user-facing design.

10. **Which process records.** Ruled (Dickson, 2026-12-09): one recording process, `verbatim-recorder.exe`, of the crate `verbatim-recorder`, started by the guardian only when recording is on, owns the whole recording at both levels and outlives the guardian until it is done; there is no separate screen-copying helper, and the guardian exits and releases the instance pipe as guardian.md 3 says, unchanged (section 7.3).

11. **Extension modules are recorded.** Ruled (Dickson, 2026-12-11): once extensions are implemented, each module the host loads is recorded, its bytes a blob in the host's store (sections 3.7 and 6.6, limit 19).

12. **Finalizing seals.** Ruled (Dickson, 2026-12-09): after finalizing the logs, the recording process merges them into the one `recording.jsonl` and deletes them, keeping them and saying so in `recorder.jsonl` if sealing fails; sound files are deleted once the join succeeds and kept only if it fails (section 7.3).

13. **The rework of 2026-12-10, for the writers' build** (Claude, 2026-12-10, rulings on the design's review):
    - The command line: facts that can change between Core generations, what it records and says, its folder and its generation, reach each generation on its command line, every argument quoted by Windows' command-line rules and read with `args_os`, as `--extensions-off` does (`crates/verbatim-guardian/src/run.rs` 908 to 918); the environment carries only facts fixed for the guardian's whole run, the clock's offset and `VERBATIM_LOG_FOLDER`, set before the writer thread starts. `VERBATIM_RECORDING` is not built; `logging-latency.md` 3.3 is corrected to match.
    - The guardian's log: it is appended through the same memory-mapped recorder every process uses, so the guardian's thread only copies into memory and never blocks on a write, after decision 1 (each thread writes its own lines) and the segment thread every recording process runs (Dickson, 2026-12-10). One way per pattern.
    - The synthesizer host: it does not record; Core's speech side records the link's commands and answers from its own side, so no message is added to any protocol (section 3.6).
    - The scope (Dickson, 2026-12-10): the `video` level stays in the writers' build, with section 1's video table for runs on the rewrite, the guardian's `AwaitingRecorder` phase and `ready`, the end of `focus.txt` for runs on the rewrite, and the cost measurement of section 8.3, since live focus has moved the harness onto the rewrite and the writers' build is the first to record it; the extension line kinds (`guest`, `import`, `limit`, `guest_end`), an extension host's log and the folder grant of decision 7 move to the extensions phase's host, since the rewrite has none (`crates/verbatim-core-shell/src/main.rs` 182 to 186); and the runner's markers merged in sealing (section 6.3) move to the replay build, which rewrites the runner.

14. **For the replay build** (Claude, 2026-12-11):
    - Waiting for Dickson, scope and order: the skeleton's replay item "A dump replays across all processes in scenario replay, and becomes a permanent replay test at once" needs the trace's dump, which is its own item and not built (section 3.10). Recommended: the replay build makes the replay take any loaded recording, and that sub-item stays open until the trace is built, since a dump then loads through the same loader.
    - Removing a tool: `verbatim-world` with its C interface, `verbatim-capture`, `WorldPlatform` and the eight committed worlds are deleted (section 1; Dickson, 2026-12-11), since Verbatim's recording answers every call its run made and nothing of the capture is reused; `verbatim-event-record` is kept with `hooks.rs` (section 1).
    - Recorded as Claude's, for Dickson to reverse: the speech side and the mixer are not re-run until the speech reducer makes them a reducer, `speaker.rs` standing in for them with Verbatim's recorded lengths (section 4); each shell's raw calls and `window_thread` recorded by this build, the writers' build having left them (section 3.1); each hand-off item read back by one function beside the live shell's conversion, an item holding a resource written as the input its reducer takes (section 4); a callback's registration matched to a recorded one by kind and runtime id (section 4); a `gap` stopping a process's exact replay whatever was lost in it, since the line does not say (section 4.1); each shell split into a neutral half over a trait of recorded raw calls, in place of a stand-in in the replay, with `verbatim-core-shell-logic` a new crate of the GPL logic tier (section 3.1); the WinEvent filter and the no-sender rule moved into neutral code (section 3.2); a pipe's end and an undecoded frame stamped, and a `due` line for each timer step (sections 3.3 and 3.5); world inputs released at their place in the log, the epoch still counted at arrival (section 4.2); a call keyed by its job or its thread's role (section 5.1); the two world-based event tests moved onto `scripted::Scripted`, and `world_tests.rs` deleted (section 1).

Recorded as Claude's (2026-12-09), for Dickson to reverse: one test replay that never stops early, answering a miss as a failed read and listing it, with CI failing the scenario on any miss or speech difference, in place of a separate exploration mode (section 4.2); `cargo xtask recording seal` removed, since finalizing seals by `seal_folder` (section 6.1); the recording process's panics ending it; the guardian's `AwaitingRecorder` phase, its 35 s and its answers in it; the folder's token, `recorder.jsonl.part` held with no sharing, and `--finalize` refusing while any log's process runs; the folder taken by the `CREATE_NEW` of the guardian's first segment; a failed open taken as ended only for `ERROR_INVALID_PARAMETER`; the harness waiting for `recorder.jsonl` before its job checks, and the agent's `KillProcess` gaining an end of one process alone; the harness's `READY_TIMEOUT` of 65 s for a recorded run; the world server's deletion and `verbatim-capture`'s; the epoch rule; the parse split below `Platform`; one lock per process; memory-mapped segments of 64 MiB; the runner's own markers file; the 1 ms budget; the completeness check in place of the honesty check over a world server; pipe messages' content written at receipt; remote programs' cutting, building and decoding made platform-neutral.
