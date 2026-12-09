# Verbatim's recording of its own runs, and the replay over it: design

The skeleton item "Verbatim's recording of its own runs" (`docs/roadmap/skeleton.md`), widened by Dickson's requirements of 2026-12-09: a recording that is enabled at Verbatim's start by `--record <level>` and `--record-folder <path>` (Dickson, 2026-12-09), at one of two levels, the detailed recording or the detailed recording with a video of the screen and Verbatim's audio (Dickson, 2026-12-09), for end-to-end runs, with how users enable and send one decided when it is exposed to them (Dickson, 2026-12-09); it survives crashes; extensions, audio, the keyboard hook and threads are in it; and its limits are stated first.

The recording's format, recorder, loader, finalizing and sealing are built in `crates/verbatim-recording` ([its crate guide](../../books/dev/src/reference/crates/verbatim-recording.md)); the rest of this design is the writers' build.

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

- What the recording is for: every value that reaches Verbatim from outside (each answer from Windows or an application, each event, key, clock read, device report, synthesizer answer and extension import) is recorded raw, whether or not anyone thought it mattered, and the replay re-runs all of Verbatim's platform-neutral code on it: the reducers, the step executor, the parse of every answer, the callback builders, the hook's decisions, the speech side, the mixer, extensions' guests, and the cutting, building and decoding of remote programs. So a bug nobody anticipated reproduces from a recording, without making it happen again. The replay never starts COM, never calls Windows, and runs on Linux. What it cannot re-run is the Windows-only code that makes the calls, and what lies beyond Verbatim; a COM threading defect, one example, is found from the recorded threads and releases checked against the Threads table, with the neutral decisions that led to it re-run.
- Build order (Dickson, 2026-12-09, on the roadmap): the guardian, then logging and latency, whose per-process writer thread and latency line the writers use (sections 8.2 and 8.3), then the recording's writers, then live focus, so live focus's first end-to-end runs are recorded; the replay is built after them. The guardian is built as `verbatim-guardian.exe` until the old app is deleted, since `verbatim-app` builds `verbatim.exe` until then (Claude, 2026-12-09, pending Dickson; recorded in the guardian's design on its branch). The replay runner's tests, listed by the test audit of 2026-12-09 in the tests' rework, are built with the recording (Dickson, 2026-12-09), since the recording build rewrites the runner they test.
- The recording replaces the end-to-end harness's `focus.txt`, which it removes; the control plane's `DumpFocus` stays, for reading Core's focus in a running Verbatim (Dickson, 2026-12-09).
- The requirements are met within these limits, each in section 9 with its reason and what a recording still shows:
  - A user's recording replays exactly only under the build that made it; a fix that reads something new needs a scenario that reproduces the bug.
  - The Windows-only code that makes calls, and COM itself, are not re-run; a defect in them is seen from the recorded threads, apartments, raw answers and releases.
  - A remote program is re-run from its cutting to its decoding, but a build that cuts or builds a different program misses, since the application ran the recorded one.
  - Native code (synthesizer engines, native extension parts, drivers) is recorded at its boundary only; the audio after the device's buffer is not recorded; the synthesizer's audio itself is not recorded (Dickson, 2026-12-09), so the mixer is not re-rendered; at the video level the sound Verbatim played is recorded for the video, which cannot re-render the mixer either, since its writer drops blocks and fills silence (section 3.6).
  - Races through shared memory are seen only through the values each decision read.
  - A machine crash loses about the last second; a full disk or slow disk can drop lines, and a process's replay stops at the gap.
  - Recording begins only when Verbatim starts (Dickson, 2026-12-09): a problem whose cause was built up before the start must be reproduced in a recorded run.
  - Where an epoch interruption stopped a Wasm guest is not reproduced.
- The world server goes. With Verbatim recording its own calls, it would model an application's state over time only to answer calls the run already answered. The replay answers a call with the recorded answer to the same call at the same epoch. That costs more re-recordings in two kinds of change (section 5.4), and deletes about 14,200 lines with the separate recorder.
- `verbatim-capture` goes too. It reads around events by its own policy, which is what ADR 0008 rejected. Nothing in it is reused as a crate.
- Recording is placed below the readers' parse: the Windows code keeps only the raw call, and every decision about what an answer means moves into platform-neutral code, which the replay runs. A misreading in the parse, such as 9e517cad's, is then found at replay.
- The cost on the event path is an append of one JSON line, under one lock per process, into a memory-mapped file. No line causes a system call, a wake or a file write on the thread that makes it. A process's crash loses nothing appended before it. The figure per event at the worst case is measured before recording stays on in live runs (section 8).
- The end-to-end video with Verbatim's speech moves into the recording as its `video` level (Dickson, 2026-12-09), at which the suite runs. One recording process, the recording process, which the guardian starts when recording is on, finalizes every log at the end, and at the `video` level records the screen from before Core's first generation and joins the video with the sound Core's mixer played (section 7.3); the video starts at a reading of the shared clock, so each line's time is a place in the video (sections 1 and 7.5). Verbatim says at start which level it records (section 7.6).
- No decision remains open: section 13 records each decision, and each departure from an earlier ruling (remote programs in the replay, and the trace's lines during a recorded run), as ruled, accepted or settled.

## 1. The old code's inputs and outputs, mapped

Listed mechanically: each crate's public items by grep of `pub fn`, `pub struct` and `pub enum`; each command's arguments from its parser; each environment variable by grep of `env::var` and `_ENV`; and each dependent from `Cargo.toml`s and grep of `verbatim_world::` and `verbatim_capture::` in every crate and `xtask`. Each row maps to new code (section), a roadmap item, or a reason it is not needed.

### verbatim-world (5,678 lines with tests)

| Input or output | Relied on by | Maps to |
| --- | --- | --- |
| `World::load` and `format.rs`'s line kinds, version 3 and 4 headers | scenario replay, `verbatim-scenario`'s file checks, `xtask worlds`, e2e's `nvda_run.rs` and `nvda_capture.rs`, mockapp's `world_capture.rs`, the readers' bench | `verbatim-recording`'s loader and line types (section 6). The line kinds are replaced, not converted: no committed scenario world exists (`find` over the tree: only the four test worlds below). |
| `Server`'s reads (`reads.rs`'s one list), their misses with `Why`, `Refusal::Gone` | `WorldPlatform` | The replay platform's lookup (section 5). `Gone` is now the recorded raw failure, parsed by the shared parse. |
| `next` and `next_due`: events, keys and markers released in order | scenario replay's loop | The replay's release of world inputs at their recorded times (section 4). |
| `did` and deeds: an action's recorded reaction delays, a late action, a key's miss failing every later step | scenario replay's `keys.rs`, `WorldPlatform`'s `select`, `set_focus`, `take_focus` | Deeds are calls; a deed the recording lacks at its epoch is a miss. Reaction delays are not modelled: world inputs come at their recorded times. A key decided otherwise is a miss that fails every later step, as today (section 5.3). |
| Staleness rules: `t0`, `began`, `stale` misses, `World::held`, `resumed` lines, `unread` properties, `focus_left`, the caret's first event | `Server` | Not needed: they bridged NVDA's moments and a separate recorder's. Answers are matched by epoch (section 5.1). |
| `World::says` and `World::speech`: NVDA's `say` and `speech` lines | scenario replay's `speaker.rs` | Verbatim's own utterances, with their lengths in samples, from its speech side's lines (section 3.6, 5.5). |
| `finish`: what was never done by the end | scenario replay's report | The replay's end check: a recorded deed or key pass the replay never made is reported (section 5.3). |
| The C interface, `verbatim_world.dll`, `tests/conformance.rs` | headless NVDA, deleted with it (memory, "Verification workflow 2026-12-09") | Not needed: no other language reads a recording. The skeleton's replay item, whose tooling sub-item names `verbatim-world`'s C interface, closes it. |
| `tests/replay.rs` (18), `tests/rules.rs` (27) | the server's own rules | Deleted with the rules they test. |
| Test worlds `console.jsonl`, `explorer.jsonl`, `notepad.jsonl` | the server's tests; `verbatim-scenario`'s `files.rs` test includes `notepad.jsonl` | Deleted; `files.rs`'s test takes a recording made by the prototype's first scenario run (section 7). `explorer.jsonl` was the event recorder's stand-in, which the prototype's own recordings replace (skeleton, "The replay over Verbatim's recordings"). |
| `cargo xtask worlds` and `--convert`; `worlds::check` in `cargo xtask ci` ("recorded worlds") | CI | `cargo xtask recordings`: loads every committed recording in the current format; `--convert` runs the one-way converter of the latest format change (section 6.4). |

### WorldPlatform and the readers' bench (`crates/verbatim-reader-rules-rewrite/src/world.rs`, 798 lines; `bench.rs`, 673)

| Input or output | Relied on by | Maps to |
| --- | --- | --- |
| `impl Platform for WorldPlatform` | scenario replay, the bench | `ReplayPlatform`, over a recording's calls (section 5). |
| `stepping` and `unstrayed`: a root's step releases no element and drops none unopened | the bench's workers and registration thread, scenario replay | Kept, unchanged, in `ReplayPlatform`: the same thread-local counts, since the rule is the Threads table's. A test that passes on the old code first is the builder's (CLAUDE.md step 5). |
| `busy`: windows whose provider probe a test says timed out | the bench's tests | Not needed: the probe's real answer, a timeout included, is recorded raw (section 3.1). |
| `connections`: `window_element` calls counted, the listener's new connections | listener tests | The replay counts the listener's recorded `ElementFromHandle` calls; the listener's defect check (`CallsOnly::connects`) runs live as today. |
| `event_sender`, `registers_on`, `program` | scenario replay's `event.rs`, outpost tests | A callback's recorded sender object id (section 3.2); `program` reads the recorded raw process call through the shared parse. |
| The bench, and the 130 tests over `tests/worlds/readers.jsonl`, written by hand: the outpost's `protocol.rs` (28), `reads.rs` (28), `references.rs` (8), the listener's `protocol.rs` (47), and `verbatim-reader-rules-rewrite`'s `tests/conformance.rs` (5), `node.rs` (4) and `window_tests.rs` (10) | the readers' reducers' logic | Done by the tests' rework, which moved the readers' tests onto `rig::Desk` and `scripted::Scripted` in `verbatim-reader-rules-rewrite` and deleted `readers.jsonl` (branch `worktree-agent-a528099aa990147b7`, not yet on main); nothing is left for this design. |

### verbatim-scenario-replay (2,861 lines)

| Input or output | Relied on by | Maps to |
| --- | --- | --- |
| `Replay::new`, `release`, `misses`, `speech_misses`, `trace`, `said`, `cancels`, `records`, `probe` | `report.rs`, its tests | Kept in shape over the new loader: `Replay::new(recording)` starts at the recording's start, not at a recorded reader's ready line, since the recording is Verbatim's own whole run. |
| The leak check (`leaks`, `lib.rs` 323) | design.md "Whole-run checks" | Kept unchanged. |
| The run-twice check | design.md "Whole-run checks" (not yet built: grep finds no `twice` in the crate) | Built here over the test replay (section 4.3). |
| `keys.rs`: the product's `DecisionMachine` over recorded keys | key handling in replay | Kept; it now takes the hook's raw records and compares its decisions with the recorded ones (section 5.3). Its "Limits" list of the hook's unapplied conditions shrinks: the hook's inputs that came from shared state (the front window's view, integrity, composition, Num Lock) are recorded on each key (section 3.4). |
| `speaker.rs`: utterance lengths from NVDA's `say` and `speech` lines | speech timing | Lengths from Verbatim's own recorded utterances (section 5.5). |
| `event.rs`: callbacks built with the product's builders; a test holding `verbatim-capture`'s event lists to the replay's | delivery of events | Callbacks are delivered as recorded, raw, to the product's own callback code (section 4.2). The list test goes: the recorder and the reader are now the same code. |
| `reader.rs`: `Listening`, `Outposting`, kept apart | the protocol's rules | Kept. |
| `report.rs`: judging against `nvda.txt`, `FAILED` and `not judged` lines, the token | `cargo xtask scenario replay` | Kept; it also prints each miss with the command that records the scenario again. |
| `main.rs`: the 20-second watchdog | CI | Kept. |
| `cuts`, `ran`, the end check that subjects outlived their speech (`lib.rs` 140 to 142, 297 to 300), `AFTER` (2 s after the last thing recorded) | report and tests | Kept as they are. |
| `CALLS`: every call answers 5 ms after it began (`lib.rs` 59, 548 to 553) | the replay's timing | Replaced: a call takes its matched recorded call's duration (section 4.2). |
| `Run::of`'s run number and the two recorded runs per scenario (`report.rs` 76 to 88) | `cargo xtask scenario replay` | One recording per scenario. |

### verbatim-capture (8,709 lines) and its `verbatim-recorder`

| Input or output | Relied on by | Maps to |
| --- | --- | --- |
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
| `verbatim-scenario`'s `WORLDS` (`world-1.jsonl`, `world-2.jsonl`) and its check that a world's step lines match the scenario | the files' checks | One `world.jsonl` (scenarios.md's name), checked the same way through the new loader. |
| `verbatim-scenario`'s `scenario.rs` use of `format::Part` and `WorldTime` | step markers | The markers' types move into `verbatim-recording`. |
| `nvda.txt`'s two-run layout, `speech::Both` (`crates/verbatim-scenario/src/speech.rs` 77 to 100), read by `check_differs` (`files.rs` 249) and `accept::review` (`accept.rs` 24) | the files' checks, accept | One run's speech per step; `Both` becomes the one run's lines, and each reader of it changes with it. |
| `cargo xtask scenario accept` writes the snapshot from the last live run's `said.txt` (`xtask/src/scenario.rs` `accept`) | snapshots | From the replay over the committed recording, as scenarios.md plans ("Until it takes its speech from the replay"). |
| `xtask/src/shapes.rs` 42, `CAPTURE_CRATE`, exempting `verbatim-capture`'s raw reads | the shapes check | Removed with the crate; the raw half of the Windows platform (section 3.1) is the exemption's new subject if the shapes check still runs then. |
| `xtask/src/shared_state.rs` 43, `verbatim-event-record` in its list; `xtask/src/main.rs` 231 to 241, `LINUX_CRATES` naming `verbatim-world` | the shared-state and Linux checks | `verbatim-event-record`'s entry stays, since the tool is kept; `verbatim-world` leaves `LINUX_CRATES` with its crate; `verbatim-recording` joins it. |

### The video with speech, which moves into the recording

Dickson ruled (2026-12-09) that the harness's screen capture and its joining of Verbatim's audio move into Verbatim's recording, as its `video` level, replacing his ruling that recording with audio is dropped. Found from the entry points: `Scenario::launch` (`crates/verbatim-e2e/src/scenario.rs` 680 to 730), which starts `Recording` before Verbatim and sets the audio variable; `verbatim_artifacts` (`crates/verbatim-e2e/src/registry.rs` 1005 to 1023), which finishes it; `Recording::start`, `stop`, `finish`, `mux`, `check` and `verify` (`crates/verbatim-e2e/src/recording.rs`); the agent's `capture-desktop` mode (`crates/verbatim-agent/src/main.rs` 70 to 100, `capture.rs`) and the `AGENT_SELF` command that launches it (`protocol.rs` 124 to 127, `server.rs` 535); the readers of `VERBATIM_RECORD_AUDIO` (`crates/verbatim-app/src/main.rs` 598 and 735 to 737; `crates/verbatim-core-shell/src/harness.rs` 17 and 92 to 100, `main.rs` 113, `speech.rs` 181) and the mixer's `WavRecorder`; `xtask demo` (`xtask/src/demo.rs` 145 to 170) and the measure set's runner (`xtask/src/perf.rs` 119); CI's ffmpeg step and per-scenario artifacts (`.github/workflows/ci.yml` 348 to 381 and 559 to 567); and the documents that describe them.

| Input or output today | What relies on it | Maps to |
| --- | --- | --- |
| `Recording::start`: empties the sound file's `.start` file, deletes an earlier video, launches `verbatim-agent capture-desktop --framerate <n> --ffmpeg <path> -- <capture_args>` through the agent, and returns once ffmpeg's output file exists, at most 30 s (`FIRST_FRAME_TIMEOUT`), reading the first frame's wall-clock time from ffmpeg's `start:` log line | `Scenario::launch`, which launches Verbatim only after it, so the video shows Verbatim start | The recording process (sections 7.3 and 7.5): the guardian starts it before Core's first generation, and starts Core only once it is ready, its first frame in ffmpeg, at most 30 s, which the guardian waits for at most 35 s. The first frame's time is read on the shared clock by the capture itself, the video start, and not parsed from ffmpeg's log. The harness's `READY_TIMEOUT` (`crates/verbatim-e2e/src/scenario.rs` 151, 30 s), which bounds Verbatim's start, grows by the guardian's 35 s for a recorded run, to 65 s. |
| The agent's DXGI Desktop Duplication into raw frames, one per interval on the agent's `Pacer`, the newest presented or the last again, duplicating again when access is lost; not `gdigrab`, whose blit waits on the compositor | the recording above; `AGENT_SELF` exists only for it | Moves into the recording process's crate, `verbatim-recorder`, run on a thread of the recording process's own (section 7.5); its frames are paced on the shared clock in microseconds (section 7.5), so the agent's millisecond `Pacer` stays in the agent, which uses it for typing and its load (`crates/verbatim-agent/src/typing.rs` 88, `runner_load.rs` 42, `server.rs` 957). The agent's `capture-desktop` mode and `AGENT_SELF` are deleted; `launch_with_stdin` and `write_stdin` stay, since scenarios use them (`scenario.rs` 1540, `scenarios/mockapp.rs` 150 and others). |
| `capture_args`: libx264 `ultrafast` and `zerolatency`, CRF 28 (0 for a demo), even dimensions, a keyframe a second, fragmented MP4; 15 frames a second (30 for a demo); `-use_wallclock_as_timestamps` with `passthrough`, so a loaded machine keeps real time | the video's quality, and its survival of a killed ffmpeg | The same encoder arguments, but frames given at a constant rate whose slots are on the shared clock, in place of ffmpeg's reading time (section 7.5). |
| `Recording::stop`: `q` on the capture's standard input, 15 s to exit (`STOP_TIMEOUT`), then killed with 10 s to exit (`EXIT_TIMEOUT`), a kill failing the scenario | a whole last fragment | The recording process closes ffmpeg's input at its finalizing and waits with the same bounds; a kill is written as the video's end (section 7.5), and the harness fails the scenario on it. |
| `finish`: reads the `.start` file, takes the audio's offset from the two start times, muxes (`mux_args`: `-itsoffset` or `-ss`, AAC at 128 kb/s, the video copied, or encoded again with the slow preset for a demo, `+faststart`; at most 120 s, 15 minutes for a demo), and copies the result to `target/e2e-artifacts/<scenario>/<scenario>.mp4` with ffmpeg's three logs beside it | `verbatim_artifacts`; `xtask demo`, which takes that file; CI's per-scenario artifact | The recording process joins the video with every Core generation's sound file at its finalizing, after it has finalized the logs, copying the video and encoding the audio within the same 120 s, into `video.mp4` in the recording's folder, its logs beside it (section 7.5). The harness copies the whole folder to `target/e2e-artifacts/<scenario>/recording/`. |
| `check` and `verify`: decode the result, list its frames, and fail on a logged error, a corrupt packet, a frame ffmpeg encoded that the file lacks, or a video that ends before the scenario's body did | every scenario's failure on a bad video | Kept in the harness, which alone knows when the body ended, over the folder's `video.mp4`, and `video.jsonl` (section 7.5) in place of ffmpeg's capture log. The body's end is taken today in Unix milliseconds (`crates/verbatim-e2e/src/registry.rs` 805), against ffmpeg's wall-clock start; it is read instead as the raw performance counter, as the runner's markers are (section 6.3), and put on the shared clock by the header's offset and frequency, so it is compared with the video on one clock. |
| `VERBATIM_E2E_RECORD`, on unless `0` or `false` | `xtask/src/perf.rs` 119 sets `0`, so the measure set's figures carry no capture | Kept as the harness's choice of level: unset or `video` gives `--record video`, `detailed` gives `--record detailed`, and `off` gives no `--record`, which only the measure set uses until the recording's own cost is measured (section 8.3) (Claude, 2026-12-09). The measure set ran with the tap writing `verbatim-audio.wav` on every run, since the harness set `VERBATIM_RECORD_AUDIO` always; at `off` no tap runs, so its figures move by the tap's cost, and the measurement taken at the change is the new baseline. `docs/design/logging-latency.md` 35, which lists `VERBATIM_E2E_RECORD` as unchanged, names its values. Any other value fails the run. |
| `VERBATIM_E2E_FFMPEG`, the ffmpeg on the agent's machine, `ffmpeg` on its `PATH` when unset | `Recording::start` and the mux | Removed: the recording process runs `ffmpeg.exe` found on its `PATH`, which CI's step already extends (`ci.yml` 380), so there is one way to name it. A `video` level whose ffmpeg cannot be started is section 7.5's failure. |
| `VERBATIM_E2E_RECORD_QUALITY=demo`: 30 frames a second captured losslessly, encoded again with the slow preset | `xtask demo` | Removed: demo quality is dropped, and demonstrations use the same live encoding as every run (Dickson, 2026-12-09). |
| `VERBATIM_RECORD_AUDIO=<file.wav>`, set on every run, recorded or not; the mixer's tap (`WavRecorder`) and its `.start` file in Unix milliseconds | the mux's offset; the copied `verbatim-audio.wav` artifact (`scenario.rs` 76 and 3035); decision D16 (`books/dev/src/explanation/architecture.md` 317); the speech reducer's design (`docs/design/speech-reducer.md` 342); the skeleton's item on the harness's variables (`docs/roadmap/skeleton.md` 70) | Replaced by the level: at `video`, Core's speech side starts the tap into a sound file in the recording's folder and writes its start on the shared clock in its log (section 3.6), with no variable and no `.start` file. D16 stands, its tap now started by the level; the skeleton's item loses `VERBATIM_RECORD_AUDIO`, and the speech reducer's row points here. At `detailed`, and with no `--record`, no tap runs and no sound file is made, so the harness's copy of `verbatim-audio.wav` (`scenario.rs` 3035) goes at every level, the `video` level's files coming with the folder; the levels differ by the tap's work, which section 8.3 measures. `WavRecorder::create` takes the start and the device's format, so the mixer's test that makes one (`crates/verbatim-audio/tests/mixer.rs` 1650) changes with it. |
| Compare mode records no video (`scenario.rs` 692) | NVDA's reference runs | Unchanged: no Verbatim runs there. |
| `replace_verbatim`'s second start (`scenario.rs` 2464 to 2502, `scenarios/verbatim_lifecycle.rs` 29): the same image and environment, a new ready event, then 30 s for the first's exit, then `children_shut_down_cleanly`'s wait for the first's job to empty (2502) | `verbatim_lifecycle`'s check that a second Verbatim replaces the first and says the start's speech | The second launch names its own empty folder, `<run directory>\recording-2`, which its folder check accepts before it asks the first to replace itself (section 3.10). The first guardian exits as today; its recording process finishes the first folder while the second runs, in its own folder (section 7.3). The harness waits for the first Verbatim within 30 s, as today, then for the first folder's `recorder.jsonl` within the recording process's bound, and only then for the first's job to empty, since the first's recording process is in that job (the next row). |
| `AgentClient::launch_verbatim` sends no arguments (`crates/verbatim-e2e/src/agent_client.rs` 328) | every launch of Verbatim by the harness | Gains the launch's arguments: `--record` and `--record-folder`, beside `--judge-steps` (guardian.md 235). |
| The agent's launch job (`crates/verbatim-agent/src/process.rs` 600 to 623): every process a launch starts is in one job with `KILL_ON_JOB_CLOSE` and no breakaway, which `KillProcess` on the launch's pid ends whole (`process.rs` 712 to 727) and whose emptying the harness waits for | `children_shut_down_cleanly`'s `wait_for_job_empty` within `JOB_EMPTY_TIMEOUT`, 15 s (`scenario.rs` 161 and 2679), after a quit (`registry.rs` 983) and after a replacement (`scenario.rs` 2502); `end_by_pid`'s end of every Verbatim at cleanup (`scenario.rs` 2545 to 2560); `end_launched` at a run's start and in the sweep of leftovers (`scenario.rs` 619 and 3794) | The recording process runs in the launcher's job, since the guardian starts it with no job and the agent's job allows no breakaway (section 7.3). So the harness waits for the folder's `recorder.jsonl`, within the recording process's bound plus 5 s, after Verbatim's exit and before the job-empty check, so that check still finds every process exited, the recording process among them, its image not one `children_shut_down_cleanly` judges. `end_by_pid` ends the guardian's process alone first, by a new mode of the agent's `KillProcess` that ends the named process and not its launch's job, so its generation dies with its kill-on-close job (guardian.md 5) and the recording process sees its end; it then waits for `recorder.jsonl` within the same bound, and only then ends the job and waits for it to empty, as today. `end_launched` ends only an earlier run's leftovers, whose folder the new run empties before its own launch (section 7.5, "Where the files go"), so a recording process it ends leaves nothing a run reads. |
| CI installs a pinned ffmpeg and puts it on `PATH`; one artifact per scenario holding its directory, the video included | CI's videos | Unchanged; the scenario's directory now holds the recording's folder. |
| `xtask demo`: runs a scenario with recording on at demo quality and copies `<scenario>.mp4` into `videos/tests` or `videos/demos` | the repository's `videos` folder | Kept as the one way a video enters the repository: it runs the scenario at `video`, as every run, and copies `recording/video.mp4` from the scenario's artifacts (section 7.5). |
| Documents: `books/dev/src/how-to/e2e.md` (its variables, and "Hearing and recording a run"), `videos/readme.md`, the crate guides of `verbatim-e2e`, `verbatim-agent`, `verbatim-audio` (`WavRecorder`'s `.start` file) and `verbatim-app`, `docs/design/protocol.md` 91, and `docs/design/guardian.md`: section 1's processes, images and dependencies (the recording process, and `verbatim-recording` for `guardian.jsonl`), 2.5's "There is no announcement of the restart" and 10's budget (the announcement, not counted in the budget, section 7.6), 3.3's "So every old process is gone before the new Core starts: the name frees only at the old guardian's end" (line 123), which the recording process, outliving the guardian, makes true of the generation's processes only, 8's phases (the wait for the recording process before the first Core, section 7.3), 11's staged images, and 5's own wait handles (section 7.5) | their readers | Rewritten by the build to the levels, the recording process and the announcement. |

NVDA's reference run makes no video, as today.

## 2. What the replaced design did, and what changes

- Speech: every start of a recorded run, restarts included, gains the announcement of section 7.6 (Dickson, 2026-12-09); a run with recording off is unchanged. Otherwise the recording observes: its one input to a reducer is the announcement's words, in Core's start, recorded as every input is (section 3.5), and no reducer reads the recorder.
- Threads: section 3.9 lists each thread that gains work.
- Size: section 11.

## 3. What is recorded, at which layer, and why

The rule: every value that enters Verbatim's code from outside it is recorded where it enters, raw, before any of Verbatim's code decides anything about it; and every hand-off between Verbatim's threads and processes is recorded once, so that the order in which each reducer took its inputs is known. Reason: a reducer is deterministic given its inputs in order, so these two together replay every reducer exactly, and the raw form lets the replay run the parse.

### 3.1 Calls into Windows and applications, below the parse

Today each method of the Windows `Platform` (`crates/verbatim-reader-windows/src/platform.rs`) makes the call and parses its answer: an `HRESULT` into `CallError` (`uia`, `msaa`, `failed`, lines 749 to 777), a `VARIANT` into `Value` (`value_of`, 785), Windows' 0 into `None` (`handle`, 744).

The change: each method becomes two halves.

- A raw half, Windows-only, which makes the calls and decides nothing: each call's `HRESULT` as a number, each `VARIANT` as a neutral `RawAnswer` value (its `vt` and payload, every type kept, `VT_EMPTY` and UI Automation's not-supported value apart), each Win32 return and `GetLastError` as numbers.
- A parse half, platform-neutral, in `verbatim-reader-rules-rewrite`'s new `answers` module: `RawAnswer` into `Value`, an `HRESULT` into `CallError`, 0 into `None`, and the facts `window`, `program` and `provider` compose from several raw answers.

Which codes mean gone and which abandoned is one rule, decided today by `verbatim_uia::element_is_gone`, `verbatim_ia2::is_gone` and `verbatim_win32::calls::is_abandoned`, which `verbatim-uia-rops` also calls (`batch/calls.rs` 380, 407, 425; `walk.rs` 659; `focus.rs` 337) and `programs/mod.rs` 176. The rule moves, as a function of a plain `HRESULT` number, into `verbatim-model`, and those three functions become calls of it, so one function decides for live code and replay alike. (`RawAnswer` is named so beside the existing `execute::Raw`.)

The recording point is between them: the raw half's answer is written, then parsed. The replay platform reads the raw answer and calls the same parse. The `Platform` trait does not change.

Each call writes two lines: `call` before it is made, with its thread, its job, its kind and its arguments, and `answer` after, with its raw answer and its end time. Reason: a call that hangs or crashes leaves its `call` line with no `answer`, which names the stuck thread and the object it was in.

Objects (elements, ranges, MSAA objects, text patterns) are named by a recording id, `o<thread>.<n>`, given by the thread that received the object from a call, from its own counter, so no id is shared between threads. `<thread>` is the process's own number for the thread, given in its `thread` line in the order threads first record, never Windows' thread id, which Windows reuses. Ids are minted whether recording is on or off, so an object received before recording began has one. The Windows `Element` and `Object` carry their id. Each release of an object's reference (a `Drop` of the wrapper, on whatever thread) writes a `release` line with its thread. Reason: a release on a thread that must not block is the commonest COM threading defect here (`UnopenedElement`, `stray`), and the line shows it.

Remote programs (`run_segment`): only running a program needs Windows. Cutting a segment into programs and calls (`next` and the shape cache, `RemoteCache`, in `crates/verbatim-reader-windows/src/programs/mod.rs` 47 to 139), building each program (`verbatim-uia-rops`' `builder.rs`, `opcode.rs`, `instruction.rs`), and decoding its results (`Outcome` and its reads, `operation.rs` 610 onward, `programs/read.rs`, `answer` in `programs/mod.rs` 146) are transforms of data. Windows types enter them only as imported elements and ranges (`Builder::import_element`, `import_text_range`, builder.rs 321 and 329), the result values' objects (`operation.rs` 746, 761), and `windows::core::GUID`. So they are split as the other calls are:

- They move to a platform-neutral crate, `verbatim-rops-logic` in the GPL logic tier, generic over the platform's element and range types, with a GUID of its own. Only `Operation::execute` and reading each requested operand out of its result stay in `verbatim-uia-rops`, the raw half. That reading is a raw read, with no typed rule in it: for each operand the run produced (`AutomationRemoteOperationResult::HasOperand`, `GetOperand`, `operation.rs` 622 to 665), its WinRT `PropertyType` and payload as stored (`IPropertyValue`'s getter for its own stored type only, never another's), or a null, or an element or range as a recording id, or an `IVector` of these. Strings are kept as UTF-16 code units, so an unpaired surrogate survives. The typed reads, today `Read::read` and `StrRead::of` through `IPropertyValue`'s typed getters and `from_inspectable` (`operation.rs` 740 to 893), move into the neutral decoder as functions of that raw operand, and the live run decodes through the same decoder, so one rule decides both. Where `IPropertyValue`'s getters convert between numeric types today (a `GetInt32` of a stored `UInt32`, for instance), the decoder states the conversion from Microsoft's documentation of `IPropertyValue` and the contract suite checks it against the real getters, so the move changes no answer.
- The recording holds each program run as one `call`: the program's bytes (`Operation::bytecode`, which `Execute` takes), its imports by recording id, and an `answer` with the operation's raw status and each requested operand raw, as above.
- The replay runs the current cutting and building; a program whose bytes and imports equal a recorded program's at the same epoch takes that program's raw results, which the current decoder decodes into step outcomes; a segment the current cutting runs by calls is matched call by call (section 5). A program built otherwise is a miss, since the application ran the recorded one.
- So a defect in cutting, building, the shape cache or decoding reproduces from a recording.
- Cutting also makes one Win32 call: `RemoteCache::is_classic` asks `window_thread` for the window's owning thread (`programs/mod.rs` 81 to 89), which becomes a recorded platform call, `Platform::window_thread`. `RemoteCache` itself, the shape cache and the `classic` map that sends a window's segments to calls (line 209), is the worker's own state: the replay rebuilds it as the live run built it, from the recorded failures and answers that filled it, since the replay re-runs the same code on the same answers from the worker's start. Windows types reach cutting in more places than the imports: `next`, `plan_and_run` and `answer` take the concrete `WinPlatform` and call `uia_element` on it (`programs/mod.rs` 131 to 146, 209 to 212, 512). So the move needs a trait of the platform's program calls (import an element or range, run a program, `window_thread`), which `WinPlatform` and `ReplayPlatform` implement.
- Cost: about 6,040 lines move (`builder.rs`, `opcode.rs` and `instruction.rs` of `verbatim-uia-rops`, the result types of `operation.rs`, and `programs/`'s `mod.rs`, `emit.rs`, `shape.rs`, `read.rs` and `table.rs`); the changes are the trait, the type parameters for elements and ranges, the GUID, the raw operand read and the typed reads moved, estimated at 600 lines touched and 250 added. The contract suite still checks the programs against the real core.
- Recommended, and the design proceeds on it. It keeps Dickson's ruling that the replay runs remote programs by the ordinary-call path (design.md "Remote operations in the replay", 2026-11-28) wherever the current code cuts a segment into calls, and departs from it only for a program the live run executed, whose reads made no calls to record.

Core's shell's acts on Windows (the matrix's acts: `SendInput` of a held stroke or a chord, writing and reading the clipboard, opening a file, folder or address, moving the mouse) are calls of Core's process, recorded the same way.

Reads of the system made outside `Platform`: the settings file as loaded, the locale and keyboard layout, the display's DPI. Each is recorded as a `call` of its process where its code reads it, raw. A reader's `Platform::now` and Core's clock reads are recorded as `clock` lines, since a reducer's time is an input: the exact replay answers them with the recorded times, and the test replay with its own clock (section 4.2), never by matching.

### 3.2 Events and callbacks on other threads

- A UI Automation handler's invocation, on UI Automation's callback thread: a `callback` line with the thread, its arrival time, the handler (by its registration's id), the event id, the property id and its new value raw, and the sender's recording id. The callback's reads of the sender's cache through the shared builders are `call` lines on that thread.
- A WinEvent, on the reader's hook thread: its raw arguments (event, window, object id, child id, thread, Windows' time) and arrival time.
- A registration made or removed on the registration thread (`verbatim_uia::Registration`): a `call` line with its raw outcome, written by the registration thread as it makes or removes it, under its process's lock like any other call. Reason: the replay delivers a recorded event only where the current code registered for it (section 4.2).
- A child's exit (Core's shell's `ExitWait` callback): its raw exit code.

### 3.3 Hand-offs between threads and processes

- In-process: each channel item that crosses threads (a callback's post to its reducer, a job given to a worker, a worker's completion, a registration thread's answer, the shell I/O thread's decoded message, the GUI's posts, the speech side's reports) is made as `Stamped<T> { stamp, item }`. The stamp is the process's line number of a `send` line the sender writes, holding the item's content. The receiver writes a `take` line naming the stamp when its reducer takes the item. Reason: the content is written once, and every reducer's take order is in the recording. `Stamped`'s constructor writes the `send` line, so an item cannot cross unrecorded. With recording off the stamp is `Stamp::Off`, and no line is written. A line stamp is `Stamp::Line(n)`, the number of the `send` line in its process's log. Recording is fixed at a process's start and never switched on again (section 3.11), so the recorder's life is `Off`, `Recording` or `Stopped(why)`, `Stopped` is never left, and a number names one line for the process's life. Once the recorder has stopped, a `take` writes nothing.
- The two threads that may take no lock, the keyboard hook's and the audio thread, send as before, and their items carry a number of their own instead: the hook's key number (`KeySeq`, which it already mints) with the item's place among that key's posts, and the audio thread's pass number. The receiver writes the item's whole content in its `take` line. This covers every post of the hook: to Core's ring (`RingPoster<FromHook>`) and to the speech queue's port, its cuts and pauses (`SpeechPost`, `crates/verbatim-input-windows/src/ports.rs` 164, 285 to 330), which the speech side records as it takes them, so the speech side's input order is whole.
- Between processes: the sender writes `send` with the pipe and the message's place on it, before it writes the message to the pipe; the receiver writes `receive` with the pipe, the place and the message's content. The I/O thread that received it hands the decoded message to its reducer as `Stamped` whose stamp is the `receive` line's number, with no `send` line of its own, so the content is written once in the process. Content is written at receipt so that a message sent before its sender began recording is still whole in the receiver's log. The protocol does not change, since each message's place on its pipe already names it (logging-latency.md 152).
- Every thread of a recording process records from its first hand-off, since a process knows whether it records before it starts any other thread (section 3.10), so no item crosses with `Stamp::Off` while its process records.

### 3.4 Keyboard input

The hook thread (`crates/verbatim-input-windows`) records each key event it receives: the raw `KBDLLHOOKSTRUCT` (virtual key, scan code, flags with the injected and lower-integrity bits, Windows' time, extra information), its arrival time, the key number it minted, the hook's decision (pass, hold, defer, swallow) and the shared facts the decision read (the front window's view Core published, its integrity, whether an input method composes, the lock keys' states, and Core's staleness, `CoreTurn`, read from `reducer_busy`, containment.md 105). The hook thread may not log or block (`verbatim-input-windows.md`, "Core's ports"), so with recording on it puts each record in a ring of its own, the same `link` kind as Core's hook ring (`rtrb`'s wait-free push), with no wake of its own. Core's shell drains it each time it takes Core's hook ring, which every reported press wakes, and once more at Core's end, writing each record without giving it to the reducer; so an ordinary release still wakes no thread, and its record waits for the next wake. Reason for a ring of its own: in Core's hook ring a record could take the place of a real key's post when a stalled Core lets the ring fill; in its own ring a full ring drops the record, counted as a gap of the hook's lines, never a key. Decision 1.

### 3.5 Core's and the readers' reducers

Every reducer's inputs are already the `take` and `receive` lines above, its time the clock's call lines, and its world inputs the lines of 3.2 and 3.4. Its outputs are the `send` lines of what it hands on. Core's start, the value its shell builds before Core's thread starts, is a hand-off like any other: the shell writes it in a `send` line, the announcement's words among it (section 7.6), and the reducer's first `take` names it. Nothing more is written for a reducer. This is the trace's content (design.md, "The trace"), and world capture adds the calls and the raw world inputs to it.

### 3.6 Speech and audio

What is recorded, and why each:

- The speech side's inputs, as hand-offs: each `Say`, stop and drop of stale speech from Core, with its words and its key number.
- The synthesizer host's link: each command the speech side sends (the text or marks, the voice, rate, pitch and volume), and each answer: an audio chunk's sample count and format, a mark and its sample offset, the utterance's end, a failure. Each chunk's length and a 64-bit hash; never its audio: the chunks' audio is not recorded at either level (Dickson, 2026-12-09); the video level records what was played, for the video.
- The mixer's device: at each open, the format (rate, channels, sample type), the buffer and period sizes, the share mode; each device event (default device changed, device invalidated, reopen with its outcome).
- Each audio thread pass that wrote frames or found an underrun: its time, the padding it read, the frames it wrote, a hash of the frames, an underrun when the padding read was 0 with sound waiting, and every input the pass decided on: the lane items it drained (each named by its sender's stamp, section 3.3), the cancel and pause generations it read (atomic counters, `crates/verbatim-audio/src/mixer/mod.rs` 9 to 11 and 27 to 33), and whether its outbound ring had room.
- Each utterance's start, mark reached, end and cut, as the delivery thread reports them.
- At the video level, the tap's sound file (`WavRecorder`, `books/dev/src/reference/crates/verbatim-audio.md` 374 to 389): Core's speech side creates `speech-core-<pid>-<generation>.wav` in the recording's folder as it opens the mixer. Core's shell reads the shared clock as the file is created and hands the reading to `WavRecorder`, which writes it in a chunk of its own, `vbst`, before the audio (section 7.5), so the file names its own start and nothing else holds it. The recorder's own clock, Rust's `Instant` (`crates/verbatim-audio/src/wav.rs` 157), and the shared clock both read `QueryPerformanceCounter` on Windows, so a sample's time is the start plus its offset in the file, with no drift between them. The `.start` file and its Unix milliseconds go. One file per Core generation, since each generation's mixer is new. At the `detailed` level no tap runs.

The audio thread may neither block nor take a lock, and its outbound ring is not to be shared: the mixer's `admits` refuses a `Sound`, `Play` or `Fail` when that ring is full (`mixer/run.rs` 285, 503 to 513), so a pass record there would change what is played. So, with recording on only, the audio thread puts its pass records in a ring of their own, the `rtrb` crate's, already in the workspace, which its delivery thread drains when it wakes for its reports and writes. When that ring is full the pass record is dropped and counted, never a sound; the count is written as a `gap` of the audio's lines, which stops only the mixer's re-rendering, not the replay.

Recording the audio against recording what made it: the chunks' audio is not recorded, and the video level's sound file is what the tap heard after the mix, with blocks dropped when its writer falls behind and silence filled from the clock, so it serves the video and not a re-rendering. So the replay runs the speech side and shows the recorded passes, their inputs, hashes, underruns and device events; it does not re-render the mixer, which needs every chunk's audio. Recording the chunks would let the replay rerun the mixer, which is platform-neutral and deterministic given the inputs above, and check each pass's hash, so the inputs are recorded now to keep that open. What happens after the device's buffer (the driver, enhancements, a Bluetooth link) is outside Verbatim and is not recorded (section 9).

### 3.7 Extensions

Pure Wasm, in an extension host's lanes:

- Each call into the guest (an export: the call kind, its context, its event), as the host's reducer gives it to a lane: a hand-off.
- Each host import the guest calls, with its arguments, and its answer: a read's answer (itself the answer Core sent, a pipe message), `speak` and the other effects, the clock, random bytes, environment, files in the data folder, an HTTP response with its body, standard output and error, and `cancelled` when the import returned it.
- Each decision of the store's memory limiter (a growth allowed or refused).
- The call's end: its result, a trap with its message, or the end for compute (`OverCompute`) with the epoch count reached.
Extension modules are not recorded yet (Dickson, 2026-12-09): no module's bytes are copied into the folder, and no line names a module by its hash; what extensions' recording needs is decided with the extensions design (limit 19).

With the imports answered from the recording, and the module the run loaded, the guest is deterministic (NaN canonicalisation is on, design.md "Whole-run checks"), so its replay is exact: it is run again in Wasmtime with each import answered in order. The one point not reproduced is where an epoch interruption stopped a guest: the recording holds the call and the instance's end, and the replay ends the instance at the same import boundary (section 9).

Native code: the synthesizer engines (eSpeak NG, OneCore) and any native part of an extension. What crosses their boundary with Verbatim's code is recorded as calls (the synthesizer host's commands and answers above). What they do inside, their own threads and their own calls into Windows, is not. The replay does not run them; it gives their recorded answers.

### 3.8 Crashes and panics

- A panic writes a `panic` line in the panic hook on the panicking thread: the message, location, thread and, but on the hook thread, which captures none (containment.md 48), the backtrace. The hook takes the recorder's lock with `try_lock`, since the panic may have come from inside an append on this thread; when any thread holds the lock at that moment, the line is not written and the log carries the panic. The hook thread and the audio thread write no `panic` line, since they take no lock; their panics follow containment's paths and the log. The recorder's lock is a `CheckedLock`, as containment.md 49 requires, so a panic inside an append does not end recording.
- A native crash writes nothing of its own. Its parent records the child's exit code as a raw world input; the open `call` lines show what each thread was doing.

### 3.9 Where each line is written, and the threads that gain work

| Thread | Lines | Today |
| --- | --- | --- |
| A reader's workers | `call`, `answer`, `release`, `send` of completions | makes the calls |
| UI Automation's callback threads | `callback` (written at arrival, before the builders filter it), their cache reads, `send` | builds the post |
| A reader's hook thread (`verbatim-ia2`'s event thread) | WinEvent `callback`, `send` | filters and posts |
| A reader's registration thread | `call`, `answer`, `release` | registers and releases |
| Each reducer's thread (Core's, the listener's, each outpost's, each host's) | `take`, clock calls, `send` | steps the reducer |
| Each shell I/O thread | `receive`, and `send` on writes | moves pipe messages |
| Core's thread | the hook's key records, drained from their own ring and written by the shell | takes Core's ring |
| Core's shell, at Core's start | the `send` of Core's start, the announcement's words among it (section 7.6) | builds Core's start |
| The speech side's threads and the audio delivery thread | speech and audio lines; the hook's speech posts and the audio thread's pass records, as they take them | report speech |
| The audio thread | nothing written; with recording on, pushes a pass record into its own ring (section 3.6) | renders |
| The tap's writer thread in Core, at `video` only | the sound file and its `vbst` start | writes the sound file, as today |
| The recording process's frame thread, at `video` only | `video.jsonl`, its own file (section 7.5) | copies the screen into ffmpeg's input |
| The recording process's main thread | `recorder.jsonl`, its own file, each log's `cut` and `end` once its process has ended, and `recording.jsonl` when it seals (section 7.3) | waits for the guardian's end, then finalizes and seals every log and joins the video |
| An extension host's lanes | guest calls, imports, limiter decisions, ends | run guests |
| The synthesizer host's thread | commands and answers | serves the engine |
| Each process's log writer, `verbatim-log` (logging-latency.md 3.4, planned) | none; it makes the next log segment ready and touches the current segment's pages ahead of the appenders (section 8.2) | writes the log |
| The guardian's thread | `guardian.jsonl`, as it learns each generation's start and end and each exit code (section 7.3); before Core's first generation, waits for the recording process's `ready` | waits out the generation, then restarts it or exits |

No reducer reads anything the recorder holds.

### 3.10 The trace, the crates, and how each process learns it records

- The trace stays as ruled: an always-on input ring per reducer, bounded at 64 MiB, in a section its parent created, dumped on demand (`DumpRecorder`) and read by the guardian and Core's shell after a death (design.md "The trace"; Dickson, 2026-11-19 and 2026-11-28; containment.md 51). It is its own roadmap item and is not designed here. The one recorder serves both levels: the same appender writes each trace-level line (section 3.5) into the ring always, and, with recording on, writes every line into the recording's log instead, so no line is held in both; `DumpRecorder` and the reading after a death then take the log's last window. Listed for Dickson in section 13, since it changes where the trace's lines go while recording is on.
- Crates and tiers: `verbatim-recording`, platform-neutral and of original code, holds the line types, `Stamped` and `Stamp`, a `Recorder` handle that neutral code appends through, the loader and sealing; `verbatim-audio` and the readers' neutral code use only it. The memory-mapped segments, the Windows side of the handle, are in `verbatim-win32`. `ReplayPlatform` is in `verbatim-reader-rules-rewrite` (GPL logic tier), remote programs' cutting, building and decoding in `verbatim-rops-logic` (GPL logic tier, section 3.1), and the replay in `verbatim-scenario-replay`. Each is classed in `xtask/src/tiers.rs` with its build.
- Recording is enabled one way only, on Verbatim's command line (Dickson, 2026-12-09): `--record <level>` and `--record-folder <path>`. The level is `detailed`, the recording, or `video`, the recording with a video of the screen and Verbatim's audio (the names: Claude, 2026-12-09).
  - Every launch parses the two flags once, before anything else, into one value: `Record::Off`, or `Record::On { level: Level, folder: FolderPath }`, where `Level` is `Detailed` or `Video`.
  - Parsing refuses each invalid combination with a message naming the flag, and the launch exits having touched nothing, neither the running Verbatim nor any folder: a flag given twice; `--record` with no value or an unknown level; `--record-folder` without `--record`, or with no value; `--record` without `--record-folder`, since there is no default folder (Dickson, 2026-12-09).
  - The folder is checked before the launch asks a running Verbatim to replace itself (guardian.md 3.3, step 4), so that a refused launch leaves the running one alone: the folder must either not exist, its parent existing, or exist and hold nothing. The check creates nothing, so a launch that is refused, or declined by the running guardian, leaves no folder behind. Once the launch is the guardian (guardian.md 3.3, step 1), it creates the folder, or finds it existing and still empty, and takes it by creating `guardian.jsonl` in it with `CREATE_NEW`, making a `Folder`, and starts the recording process with it (section 7.3). If the folder was filled or its parent removed between the check and the take, or `guardian.jsonl` cannot be created new, the guardian starts with recording off, starts no recording process, logs why, and Verbatim makes no announcement, so Verbatim always starts once the running one is replaced and never claims a recording it does not make.
  - The guardian alone owns the effective recording: what it hands each Core generation, `CoreRecording`, which is `Off`, or `On { level: Detailed | Video, folder: Folder }`. Its level is `Video` only if, when that generation starts, the recording process is running and its `video_running` event is set, read then (section 7.3); otherwise `Detailed`. The guardian hands it on one channel, a variable of Core's launch environment, `VERBATIM_RECORDING`, beside the clock's offset (`VERBATIM_CLOCK_OFFSET_US`), which Core's shell parses once at its start into `CoreRecording`, refusing a malformed value as a start failure, before it starts any other thread; nothing changes it while the process runs (Dickson, 2026-12-09). Core never sees the flags.
  - Each child learns it one way only: Core's shell sends `Recording { folder }` or `NotRecording` as the first message on each child's pipe, once; a child has no command-line flag for it, and reads that message before it starts any other thread. Children are not told the level, since only the recording process and Core's speech side act on it, so the message is as approved (decision 8, 2026-12-09). For an extension host the shell grants the folder (decision 7) before it sends `Recording`.
- Each pipe's places are counted by the thread that writes it, as it writes, and by the thread that reads it, as it reads: Core's shell I/O thread for Core's ends, each child's pipe I/O thread for its own. They are counted from the pipe's first message, so a place means the same message on both sides.
- An extension host runs in an AppContainer (extensions-design.md 126), which cannot write the recording's folder. Core's shell grants the host's AppContainer the right to create files in that host's own subfolder of the recording's folder, and nowhere else, only in a generation that records. This widens what a sandboxed host may do, so it is decision 7.

### 3.11 When recording begins

Recording begins only when Verbatim starts (Dickson, 2026-12-09), and only from a Core generation's start: each process of a recording generation records from its own start, so no reducer, worker, guest or utterance is ever met part-way. It is enabled only by `--record` (section 3.10), so nothing turns it on or off while Verbatim runs, and no process ever stops or starts recording part-way except by a full disk or a failed segment (section 8.2). At the video level the video starts before Core's first generation (section 7.5), so no line of Verbatim's processes comes before the video start.

### 3.12 Order across processes

Within a process every line is in one total order, its lock order, with time read under the lock. Across processes the order a replay needs is the one each reducer saw, and the edges between processes are only the pipes:

- Each message's `send` line, in the sender's log, and its `receive` line, in the receiver's, name the same pipe and place. So every line before a `send` in the sender's log comes before every line after the matching `receive` in the receiver's log. Sealing orders the logs by these edges first and the shared clock second.
- An extension host's file: Core's log holds every message it received from the host, at receipt, with its content, and every message it sent the host, by place. The host's log holds the host's own `receive` of each of Core's messages and its `send` of each answer, by place, and between them its lane lines (guest calls, imports, ends) in its lock order. So each host line is placed between the messages it falls between, exactly; its replay needs nothing more, since a host's reducer takes only its pipe and its lanes' completions, all in its own log.
- Sealing refuses a place received twice or sent twice, and a send that was never received, but for a sender whose log shows it may have lost the receive's partner: a `gap`, or a `stopped` for a failure, after which its sends are not all written.
- What cannot be ordered: two lines of different processes with no message path between them, such as the listener hearing an event while an outpost reads the same application. Only the shared clock orders them, to its resolution of a microsecond, and no reducer's replay depends on their order, since no reducer sees both. So a host writing its own file loses nothing, and sending its lines through Core's pipe is not needed for order. The folder grant (decision 7) is enough.

## 4. Replay at each layer

One replay crate, `verbatim-scenario-replay`, over one loader, with two schedules: the test replay, the one replay CI and Dickson run, and the exact replay, kept for debugging the build that made a recording. There is no separate exploration mode: the test replay never stops early, so it already shows everything a changed build does differently (Claude, 2026-12-09).

### 4.1 The exact replay: the recorded schedule

For debugging a recording, by the build that made it. Each reducer is run alone, taking its recorded inputs (`take` and `receive` lines, with the contents of their `send` lines) in the recorded order. Each worker job is run by the current step executor over `ReplayPlatform` in exact mode: the job's recorded calls are answered in order, and each call must equal the recorded one in kind and arguments. Each Wasm guest is run with its imports in order.

The checks: every `send` a reducer makes must equal the recorded one, in order. The first difference is a **departure**, reported with the reducer, its input number, the recorded and the replayed output, and the thread lines around it. With the build that made the recording there is none; one is a defect: an input the recording lacks, or code that depends on something besides its inputs.

A `call` with no `answer`, a hang or the process's end, stops that job there and holds up only that worker's later lines, never its process's: the reducer takes the abandonment and every other input as recorded, since the live reducer did the same without the worker, and the replay reports the call, its thread, its object and how long it had run when the log ends; the reducers go on with their recorded inputs to the end of their logs, so what each did while the call hung is replayed.

What it re-runs is Verbatim's platform-neutral code: the reducers, the step executor, the shared parse and the callback builders. The Windows-only code (the raw halves, `heard_uia` in `events.rs`, the registration thread's releases, `stray`) and COM are not re-run. A COM threading defect is found by the recording check of `cargo xtask recording open` (section 7.4): every `call` and `release` line names its thread, the thread's role and apartment, and the check holds each to the Threads table of the readers' design (which roles may call an element, which may release one), naming the first line that breaks it; the exact replay then runs the neutral code up to that line, under a debugger if wanted, so the decisions that led there are seen.

Core alone is replayed with no platform at all: its inputs are all hand-offs. This is the process-boundary layer the brief asked about; it is the exact replay of one reducer.

### 4.2 The test replay: the replay's own schedule

For CI, by the current code. Core, the listener, the outposts and the extension hosts run together, on one thread and one clock, as scenario replay does today (`books/dev/src/reference/crates/verbatim-scenario-replay.md`, "A replay"):

- World inputs are released at their recorded times: each key to the hook's code, each callback to the product's callback code on the reader that received it, each child's exit, each device event. A UI Automation callback is delivered only if the current code's registrations cover it at that time; a callback the current code registered for and the recording has no registration for is a miss, since what that registration would have heard is unknown.
- Hand-offs between Verbatim's own reducers are delivered by the replay. Where an item equals a recorded one (same sender, same content, the k-th such), it is delivered in the recorded take order among the items so matched; any other item is delivered at once, after the matched items due before it. So the same build follows the recorded order everywhere, and a changed build keeps it wherever it can.
- A call takes the time its matched recorded call took; the clock advances by it.
- Speech and audio: the speech side runs; the synthesizer host is answered from the recording (section 5.5); the mixer is not re-rendered (section 3.6).
- Time: a reducer's clock reads are answered by the replay's own clock, which world inputs and recorded call durations advance.

It never stops early. A call the recording does not answer is a miss: it is answered as a failed read, the raw failure a gone element gives, so the replay runs on and shows what else the change does, and it is listed. A key decided otherwise, a deed done otherwise and a gap are listed the same way, and the replay goes on with what the recording holds.

What it reports: each step's speech beside the recorded speech, and judged against the snapshot and `nvda.txt` as today; every miss; and departures from the recorded order, counted and listed. CI's verdict fails the scenario on any miss and any difference from the recorded speech, with the command that records it again; departures from the recorded order alone fail nothing. The failed-read answer exists only so that the replay can run on: a scenario with a miss never passes.

### 4.3 The whole-run checks over it

- The leak check, unchanged.
- The run-twice check: the test replay is run twice over one recording; its trace (every `send` and every speech line) and its speech must be equal.
- The completeness check, which replaces the honesty check of a world server (design.md, "Three kinds of test"; ADR 0007 "Verification", Dickson, 2026-12-04): after each live run, the test replay over the run's own recording, with the same build, must say exactly what the live run said, and the exact replay must find no departure. A failure means the recording lacks an input, or a reducer depends on something it does not take as an input; both are defects of the recorder or the code, found to their root.

## 5. Matching a call to its recorded answer

### 5.1 The rule

The test replay answers a call by the recorded call of the same process, the same kind, the same arguments (objects named by recording id) and the same epoch. Of several, the k-th call so keyed in the replay takes the k-th recorded. A call past the recorded count, or with none, is a miss, never a silent default: the test replay answers it as a failed read only to run on, lists it, and fails the scenario (section 4.2).

The epoch is per process: the number of world inputs that had arrived at it when the call's job was given, or when a call outside a job was made, counted in the order of the process's own log. In a reader these are its callback invocations, each written at arrival before the builders filter it, so a change to which events the builders drop does not move any epoch. In Core's process they are the hook's keys, children's exits, device events and control requests. Every process has one, so Core's calls are matched the same way. In the replay, world inputs arrive in their recorded order, so the epoch is counted the same way there. Reason: the application can have changed only by something that reached Verbatim from outside, and a call is never answered across such an arrival.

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

So the world server saves a re-recording in two cases: the same read made later, and a key decided otherwise. It does so by a model of the application's state over time that took 5,678 lines and the rules in its guide, every one of which a recording made by Verbatim's own run answers by the run itself. A re-recording is one live run of the scenario, made by one command (section 7.1), and every scenario already runs live on every push (ADR 0007, "Scenarios"). The first case, a read moved by one world input, is the one to watch: if the batches' records show re-recordings for it are frequent, a narrow rule (answer from the previous epoch when no world input between names the call's subject) is the mechanism to add, after that measurement and not before (CLAUDE.md, "Design principles").

### 5.5 Speech length in the replay

An utterance in the replay lasts as long as Verbatim's recorded utterance with the same words, by their sample count at the recorded rate, the k-th replayed utterance with those words taking the k-th recorded. Reason: lengths come from recordings, never a guessed rate (Dickson, 2026-12-06), and they are now Verbatim's own.

Any difference between the replay's speech and the recording's, an utterance added, dropped, reordered or reworded, forces a fresh recording, and the replay shows the replayed speech beside the recorded (Dickson, 2026-12-09). An utterance the recording has no utterance with the same words for has no recorded length; it is shown with its words, takes no time, and the scenario fails as for any speech difference. So in a scenario that passes, every replayed utterance has a recorded counterpart and its length.

## 6. The format

### 6.1 One log per process, one file per recording

While Verbatim runs, each process writes its own log, `<role>-<pid>-<generation>-<segment>.jsonl`, in the recording's folder, an extension host's in its own subfolder (section 3.10). At the video level the folder also holds `video.jsonl`, `video-capture.mp4` until the join, `video.mp4` after it, `video.mp4.part` while the join runs, a `speech-core-<pid>-<generation>.wav` per Core generation, and ffmpeg's logs `video-capture.log` and `video-join.log` (section 7.5); the loader admits these names, and seal reads only `video.jsonl`. At both levels the folder holds `guardian.jsonl`, `recorder.jsonl.part` while the recording process runs, and `recorder.jsonl` once it is done; after sealing, `recording.jsonl` in place of the logs. Reason: no lock or memory is shared between processes.

Sealing makes the one file: the recording process's finalizing (section 7.3), by `verbatim_recording::seal::seal_folder`, merges every finalized log, and the runner's markers once the runner's rewrite writes them in the new format, into `recording.jsonl`, one JSON Lines file with one header, written whole under `recording.jsonl.part` and renamed, and then deletes the logs. There is no other sealing command: `cargo xtask recording seal` is removed, since the recording process seals every folder it finalizes (Claude, 2026-12-09), and a folder it left unsealed is sealed by its finalize command (section 7.3). The clock is shared, since every process takes its offset from the guardian (`clock::hand_on`, guardian.md 22), and the header holds that offset and the performance counter's frequency. A scenario's `recording.jsonl` is a sealed recording. A line's time is read under the lock, so a process's lines are in time order as well as lock order (section 8.1); lines of different processes are merged by the one rule of section 3.12: the pipes' `send` and `receive` edges first, then the shared clock, then the process as the tie-break; no rule depends on the order of two processes' lines that no edge orders.

An unsealed log ends wherever its process stopped writing. A crash or a termination during a copy leaves at most one torn line, the last, since one lock orders every copy, followed by the segment's zeros. `guardian.jsonl` and `video.jsonl`, each appended by one thread, end the same way, and the loader reads them by the same rule. The torn line is the last line before the trailing segments that hold no content: a next segment prepared ahead (section 8.2) holds only zeros and does not make the torn line an inner one, and finalizing cuts the segment that holds it. The recording process's finalizing (section 7.3) takes the bytes after the last whole line as the process's cut, writes `cut` there and the process's `end`; the loader, which owns this rule and which the recording process calls, reads an unfinalized log by the same rule, accepts a torn last line only, refuses one anywhere else, and reports the log unfinalized.

### 6.2 The lines

Every line carries `p` (process), `th` (thread) and `t` (time on the shared clock). The kinds:

- `header`: format version, Verbatim's commit and build, Windows build, display version and revision, UI Automation core version, the clock's frequency; in a sealed file of the video level, the video start, so each line's place in the video is its time minus it.
- `process`: start and end, its role (Core, listener, outpost of an application, extension host, synthesizer host), generation, image, its process id and its creation time, raw, as the process reads them of itself (`GetProcessTimes`), which the recording process uses to know the process has ended (section 7.3), and its exit code raw.
- `thread`: a thread's first line, with its name, role and apartment.
- `call` and `answer`; `release`; `callback`; `key`.
- `send`, `take`, `receive`.
- `speech`, `synth`, `device`, `pass`: section 3.6.
- `guest`, `import`, `limit`, `guest_end`: section 3.7.
- In `video.jsonl`, written by the recording process's frame thread alone: `video_start` (the video start, the frame rate, the screen's size), `video_late` (a frame slot written more than one interval after its due time, and by how much), `video_end` (the frames written, and how the capture ended: closed, killed after its 15 s, or failed with its error). In `guardian.jsonl`, written by the guardian: each generation's start, its end and why, the exit code of each process it learns of, keyed by the process's id and creation time, and the recording process's exit once it has read it. In `recorder.jsonl`, written by the recording process's main thread: each log finalized or left and why, the seal's outcome, each sound file skipped, and the join's outcome.
- `clock`; a program run is a `call` with its bytes and imports, and an `answer` with its raw results (section 3.1).
- `panic`; `gap` (lines lost, with their count, section 8.2); `stopped` (recording stopped, with why); `cut` (written by the recording process's finalizing where a process's log ended mid-line); `end` (the process's exit code, raw, written by the recording process's finalizing: from `guardian.jsonl` for a process that ended with its generation, from Core's log for a child that exited while its generation ran, each found by the process's id and creation time, or `unknown` where neither holds it, as when the guardian died first). `stopped` is written by the thread that stops recording, or, where that thread has no number yet, under the next thread number, and is always written: the recorder keeps room for it at the end of every segment.
- The runner's markers: `step`, `end`, `reader` (scenarios.md, "The recording's markers"), unchanged but for `resumed`, which goes with held steps' reading rule.

Raw values are JSON: an `HRESULT` as a number; a `RawAnswer` as `{ "vt": n, "v": ... }`; a remote program's operand as `{ "type": <PropertyType>, "v": ... }`; binary as base64. Every string from outside, a `BSTR`, a WinRT string or a window's text, is its UTF-16 code units, written as a JSON string in which each unpaired surrogate is the escape `\uD800` to `\uDFFF` it is, which JSON's grammar allows (RFC 8259, section 7); the loader reads strings into code units with a decoder of its own, since `serde_json` refuses an unpaired surrogate into a `String`.

### 6.3 Markers

The runner writes its markers to its own file, `markers.jsonl`, each with the raw performance counter at the moment, which is system-wide; sealing puts them on Verbatim's clock with the header's offset and frequency. The runner is not launched by the guardian, so it cannot take the clock's offset as Verbatim's processes do (`VERBATIM_CLOCK_OFFSET_US`, `crates/verbatim-process/src/clock.rs` 1 to 12), as the old recorder's ready line once gave it (`crates/verbatim-e2e/src/recorder.rs` 18 to 40). Reason for its own file: no control request is added for markers, and Verbatim's code takes no part in them.

### 6.4 Versions

The header's version is the format's. A change to any line kind ships a one-way converter, run once over the committed corpus with `cargo xtask recordings --convert`, and the converted files are committed; `cargo xtask ci` loads every committed recording in the current format (Dickson, 2026-11-28). The code reads only the current format. A user's recording is opened with the tools of the commit its header names; it is never converted (no compatibility for ad-hoc dumps, the same ruling; memory, "No old-dump compatibility").

## 7. The workflows

### 7.1 Per scenario

1. NVDA's reference run: `cargo xtask scenario nvda <name>...`: one run of the pinned NVDA alone, with the capture loaded into it, writing `nvda.txt` (scenarios.md, "The runs"). No recorder runs beside it.
2. Verbatim's recorded run: `cargo xtask e2e <name> --keep-recording`, the live run with `--record video --record-folder <run directory>\recording` on Verbatim's command line, since the suite runs at the video level (Dickson, 2026-12-09), which the guardian parses and hands on (section 3.10); the recording process finalizes the logs, makes the video and joins it with Core's sound files (sections 7.3 and 7.5), and the harness copies the folder to the scenario's artifacts and checks the video (section 1, "The video with speech"). The recording process has sealed the recording into the folder's `recording.jsonl` (section 7.3); the runner runs the completeness check (section 4.3) over it and, with `--keep-recording`, commits it as `<name>/recording.jsonl`. A failed completeness check keeps nothing.
3. The replay: `cargo xtask scenario replay [<name>...]`: the test replay over each committed `recording.jsonl` against `snapshot.txt` and `nvda.txt`, with the leak and run-twice checks. A miss, a gap or a speech difference fails the scenario and prints `cargo xtask e2e <name> --keep-recording` as the way to record it again. `cargo xtask scenario accept` writes the snapshot from the replay, as scenarios.md says.

`cargo xtask scenario nvda` stays, reduced to the reference run; what it did for recording goes (section 1).

### 7.2 For a user

Not designed now: how users enable a recording and send one is decided when recording is exposed to them (Dickson, 2026-12-09). The mechanisms here do not depend on that choice: a recording survives a crash of any process, and its folder is finalized at every end.

### 7.3 The recording process, and finalizing at every end

One recording process, `verbatim-recorder.exe`, owns the whole recording: finalizing and sealing every log, at both levels, and at the `video` level copying the screen, feeding ffmpeg, joining the sound files and finalizing the video (Dickson, 2026-12-09). It replaces the guardian's finalizing and any separate capture process.

**The process.** Built from the crate `verbatim-recorder`, classed in `xtask/src/tiers.rs` as Windows-specific and GPL with the other Windows crates; it uses `verbatim-recording` for the format, the loader, finalizing and sealing. The name is taken today by the separate recorder's binary in `crates/verbatim-capture` (its `Cargo.toml` 10), which `verbatim-e2e` declares in its `runs` (`crates/verbatim-e2e/Cargo.toml` 13) and starts from `nvda_run.rs` 382; this design deletes all three (section 1), so the deletion lands first or in the same build. It is staged beside the guardian, `verbatim-guardian.exe` until the old app is deleted (Claude, 2026-12-09, pending Dickson), and `verbatim-core-rewrite.exe`: in the suite's staging, CI's build of Verbatim's processes (`ci.yml` 347), and the list of images whose crash dumps the suite collects (guardian.md 235). The guardian's crate gains `verbatim-recording`, for `guardian.jsonl`'s lines, and declares `verbatim-recorder` in its `runs` beside `verbatim-core-rewrite`, which `cargo xtask ci`'s check of named programs requires (`xtask/src/reach.rs` 421 to 435). The guardian starts two kinds of process: Core's generations, and, only when recording is on, at either level, one recording process for the whole run; Core's shell starts the rest, as before.

**Its panics.** A panic on any of its threads ends the recording process: its panic hook logs the panic and aborts. Reason: a frame thread that died by a panic would leave `video_running` set with no video, and no other thread sees a panic in time to reset it; an ended process is seen by the guardian's read of its handle, which hands later generations `Detailed` (below), and its folder is finished by the finalize command, as at any crash.

**Its start.**

- The guardian, once it holds the instance pipe, takes the folder (section 3.10): it creates the folder, or finds it existing and empty, then creates `guardian.jsonl` in it with `CREATE_NEW`, which succeeds for one creator only, so the take is atomic; a folder that holds anything else once `guardian.jsonl` is created, or whose `guardian.jsonl` already exists, is not taken, and the guardian starts with recording off (section 3.10).
- It then starts the recording process before Core's first generation. The recording process's command line is internal, and parsed once at its start into `RecorderStart { folder: Folder, level: Level, guardian: Process, ready: Event, video_running: Event }`; the handles are inherited through `PROC_THREAD_ATTRIBUTE_HANDLE_LIST`, as the guardian hands Core its events (guardian.md 25), the guardian's own process opened for `SYNCHRONIZE`. `ready` and `video_running` are manual-reset events, so a read never consumes them. It takes the clock's offset as every process the guardian starts does (`VERBATIM_CLOCK_OFFSET_US`). A malformed command line ends it with a start failure. No pipe joins it to the guardian, and no message of Core's protocol is added.
- Its first act is to create `recorder.jsonl.part` in the folder with no sharing, and to hold that handle until it is done: the handle is the folder's one token of a finalizer, which the finalize command must take (below).
- The guardian puts it in no job of its own: not a generation's, so a Core restart never touches it, and none that closes with the guardian, since it must outlive the guardian to finish (Dickson, 2026-12-09). It stays in whatever job the guardian runs in, since a process is placed in every job of its parent's chain and asks for no breakaway: none for a user's launch, and the agent's launch job under the harness, which allows no breakaway and which the harness waits out after `recorder.jsonl` (section 1). The recording process puts ffmpeg in a job of its own, `KILL_ON_JOB_CLOSE`, so ffmpeg never outlives the recording process.
- At the `detailed` level it sets `ready` at once. At the `video` level it starts the video (section 7.5) and sets `video_running` once the first frame is in ffmpeg, then `ready`; if the video cannot start within 30 s it sets `ready` alone and goes on as at `detailed`.

**The guardian's wait for it.** The guardian gains one phase before Core's first generation, `AwaitingRecorder { recorder, deadline }`, entered once the recording process has started and the instance pipe listens, and left for `Starting` (guardian.md 8) when `ready` is set, the recording process exits, or the deadline passes, 35 s: the recording process's 30 s for its first frame, plus 5 s of margin, by guardian.md 12's rule that every limit is longer than everything inside it plus a margin. Its wait is the instance pipe's event or a replacing launch's handle, `ready` and the recording process's handle, with the deadline as the timeout. In it, the guardian answers as in `Starting`, against the built guardian (its `run.rs`, on the guardian's branch, `worktree-agent-ae0ea9d14041d3603`, not yet on main):

- A launch's `Replace` is answered `Replacing`, and the guardian exits with no Core started, as it hands over in `Ending`, so a user can always restart a Verbatim stuck while it starts by launching it again, such as from its desktop icon (Dickson, 2026-12-09). The wait itself stays, so a recording that cannot start is known before Verbatim speaks (Dickson, 2026-12-09).
- `WM_QUERYENDSESSION` marks the session as one that may end, and the phase is unchanged; `WM_ENDSESSION` with the end cancelled marks it going again, unchanged.
- `WM_ENDSESSION` with `ENDSESSION_CLOSEAPP`, Restart Manager's close, exits the guardian with no Core started, as it exits a held restart; `WM_ENDSESSION` that ends the session exits the guardian at once, as in every phase. Either way the recording process sees the guardian's end and finalizes a folder that holds `guardian.jsonl` alone.
- A resume from sleep changes nothing.

A recording process that exits or sets no `ready` in time is written in `guardian.jsonl`, and Core starts all the same: each process still writes its own log, and the folder is finalized afterwards by the finalize command (below). With recording off, the guardian enters `Starting` at once, as built.

**The level each generation is handed.** At each Core generation's start the guardian reads, at that moment, whether the recording process's handle is still unsignalled and `video_running` is set, and hands `CoreRecording` with `Video` only if both hold, `Detailed` otherwise (section 3.10). The recording process resets `video_running` when its video stops for any reason, before it does anything else, and its end resets nothing but is seen by the handle's read, so a generation is never handed a video that had ended when it started; a video that fails just after the read is announced as video for that one generation (limit 18). Reason: one fact, whether the video runs, has one owner, the recording process, and the guardian judges it by reading it when it decides, never from a copy.

**While Verbatim runs.** The recording process does nothing for the detailed recording: every process writes its own log (section 8.1), and no log is finalized while Verbatim runs. The guardian writes `guardian.jsonl`, its own file, as it learns each fact: each generation's start; the exit code of each process it learns of, raw, from the process handles it opens (guardian.md, "Every exit is learnt from process handles"), keyed by the process's id and its creation time; each generation's end and why (quit, crash, hang, restart); and the recording process's exit code, the first time a generation's start or the guardian's exit reads its handle signalled. The recording process's handle is in no wait once Core's first generation has started: reading it at those moments is all the guardian needs, so the guardian's waits while generations run are unchanged. A child that exits while its generation runs, such as an outpost Core restarts, is learnt by Core's shell, whose log records its exit code as a world input, by the same key; the guardian learns only the processes left at a generation's end. A write to `guardian.jsonl` that fails is logged in the guardian's own log, and recording goes on: finalizing then has no entry for the facts lost, and writes `unknown` for an exit code it cannot find.

**How the recording process learns every log has ended.** It waits on the guardian's process handle. The guardian ends only after its last generation is gone, by waiting it out (guardian.md 7), or by its death, which ends that generation through kill-on-close (guardian.md 5); either way every process that writes a log has ended or is ending. Each log's `process` line holds its process's id and its creation time, raw, as the process read it of itself (`GetProcessTimes`). The recording process opens each log's process by id, and parses the outcome into one of three:

- Ended: the open fails with `ERROR_INVALID_PARAMETER`, which is what `OpenProcess` gives for an id no process has, or it opens a process whose creation time differs, since an id reused later names a process made later, or the process opened has exited.
- Running: it opened the log's process, which has not exited; it waits for it.
- Unknown: the open fails in any other way, such as access denied. The log is left unfinalized and named in `recorder.jsonl` with the error, never taken as ended.

The wait for the running ones has one deadline, `TERMINATED_BOUND` (2 s, guardian.md 12) plus 3 s from the guardian's end, shared by every log. A log whose process is still running at that deadline is left unfinalized, and the recording process names it. Reason: the end of the guardian is the one moment every writer is known to be ending, and it is seen through a handle the recording process holds, with no message from a guardian that may have died.

**Finalizing**, in one path for every end: a quit, a replacement, the end of the session, Restart Manager's close and the guardian's death all end the guardian, and the recording process then:

1. At the `video` level, stops the video (section 7.5) first, so its duplication is released at once.
2. For each log, in the folder and in each extension host's subfolder (section 3.10), once its process has ended: skips a log that already ends in a whole `end` line, since it was finalized before; deletes each segment that holds no line, a next segment prepared ahead among them (section 8.2); cuts the last segment that holds lines to its bytes written, ending at the last whole line, with the loader's own rule (section 6.1), so no segment keeps its 64 MiB of zeros; writes `cut` where a torn line was; and appends an `end` line with the process's exit code (section 6.2). A normal quit has also ended each log with a `stopped` line, written by the process itself.
3. If every log is finalized, seals the folder (section 6.1): merges the logs into `recording.jsonl` and deletes them. If sealing fails, or a log was left unfinalized, the logs are kept as they are, and `recorder.jsonl` says why.
4. At the `video` level, joins the video with the sound files, unless `video.mp4` exists already (section 7.5); once the join succeeds, it deletes the sound files and `video-capture.mp4`, and keeps them only if it fails.
5. Writes its outcome, every log finalized or left and why, the seal's outcome and the join's outcome, into `recorder.jsonl.part` through the handle it has held since its start, renames it to `recorder.jsonl` through that handle, and exits. `recorder.jsonl` therefore exists only once the recording process is done, and is the harness's evidence of it.

So finalizing is safe to run again over a folder it finished in part: a finalized log is skipped, a sealed folder's leftover logs are deleted (`seal_folder`), and a finished video is not joined again.

**Its bound.** The recording process bounds its own finishing, by guardian.md 12's rule that every limit is longer than everything inside it plus a margin: the video's stop, 15 s and then 10 s; the processes' end, 5 s; finalizing the logs, 30 s, a cut and an append per log; sealing, 60 s, until section 8.3 measures it over the largest scenario's logs; the join, 120 s, the harness's mux bound today; and 10 s of margin: 250 s from the guardian's end. Past it, it writes what it left undone in `recorder.jsonl` and exits, its job ending ffmpeg. Nothing of Verbatim waits for it: the guardian has exited and released the instance pipe as guardian.md 3 says, unchanged, so a new Verbatim starts at once, with its own folder and its own recording process, and the two never share a file. Two recorders may duplicate the screen for a moment while the old one stops; Windows allows four duplicating processes a session ([`IDXGIOutput1::DuplicateOutput`](https://learn.microsoft.com/en-us/windows/win32/api/dxgi1_2/nf-dxgi1_2-idxgioutput1-duplicateoutput)).

**Its threads.** The **main thread** waits on the guardian's handle and runs finalizing; at the `video` level, the **frame thread** copies the screen and feeds ffmpeg (section 7.5). The main thread stops the frame thread by a message on a channel, which the frame thread reads without waiting at each slot, and learns its end on a second channel; no flag is shared between them.

**One writer per file.** `guardian.jsonl` the guardian; each log its process, until finalizing; `video.jsonl` the recording process's frame thread; `recorder.jsonl.part` and `recorder.jsonl` the recording process's main thread, or the finalize command that took the token; `recording.jsonl` the finalizer that seals; `video-capture.mp4` the capture's ffmpeg; `video.mp4.part` the join's ffmpeg, renamed only by the finalizer; each sound file its Core generation's writer thread. Finalizing writes into a log only after its process has ended.

**The finalize command.** A folder left unfinalized, by the recording process's death, the session's end before it finished, or a recording process that never started, is finalized afterwards by `verbatim-recorder.exe --finalize <folder>`, which nothing runs by itself: whoever holds the folder runs it, Dickson or the harness, and how a user's folder is finished is decided when recording is exposed to users (section 7.2). It runs the same finalizing, steps 2 to 5, without waiting on a guardian:

- It takes the folder's token first: it opens `recorder.jsonl.part`, creating it if it is missing, with no sharing. A sharing violation means a live recording process or another finalize command holds the folder, and it refuses, naming it; so one finalizer works on a folder at a time.
- It refuses a folder whose `recorder.jsonl` exists, which is done.
- It never waits: it parses each log's process as above, and if any is running or unknown, it refuses and names each, finalizing nothing. Run again once they have ended, it finishes the folder.

It does not exist yet: the recording process's build adds it, with the recording process, and ships it with Verbatim, so a user's folder can be finalized without the repository. The loader reads an unfinalized folder by the same rule all the same (section 6.1), reporting it unfinalized, so a folder is readable before it is finalized.

**The folder.** The one `--record-folder` names (section 3.10). It is checked before a launch asks a running Verbatim to replace itself, and taken by `guardian.jsonl`'s creation once the launch is the guardian, so one folder holds one run. Each Core generation writes its processes' logs into it, named by role, process id, generation and segment (section 6.1), so a restart neither splits nor mixes the recording, and a replay of the folder replays each generation from its own start.

- No zip is made. The end-to-end harness reads the folder's sealed `recording.jsonl` (section 6.1), so a zip would add a step for nothing it needs. Recommended: drop it; a zip, if users need one, is decided with how they send a recording.

### 7.4 For Dickson

`cargo xtask recording open <folder>`: checks out nothing, refuses a recording whose commit is not the tree's and names it, reads its sealed `recording.jsonl`, or seals the folder first by the same `seal_folder` if no finalizer did, runs the exact replay, and prints the departures, misses, panics, open calls at the end (hangs and crashes), and a timeline per thread around each. The same command answers queries a recording can answer without replay, such as an MSAA event's lateness, since every event's Windows time and arrival time are recorded.

### 7.5 The video level

The recording process (section 7.3) copies the screen on its frame thread, feeds ffmpeg, gets Verbatim's audio from Core's sound files, joins them and finalizes the video (Dickson, 2026-12-09). There is no separate screen-copying helper: Desktop Duplication reports its failures as errors, which the frame thread handles, and a driver crash that ends the recording process is judged rare; it leaves a folder the finalize command finishes (Dickson, 2026-12-09). Every run, demonstrations included, uses one live encoding; there is no lossless capture and no slow encode (Dickson, 2026-12-09).

**ffmpeg.** The recording process starts `ffmpeg.exe` from its `PATH` in its own job, with the encoder arguments of section 1 and raw frames on its standard input at 15 frames a second, through a pipe whose buffer is far smaller than one frame.

**The start instant.** The frame thread duplicates the screen and takes the first frame with a present time: `AcquireNextFrame` gives `DXGI_OUTDUPL_FRAME_INFO.LastPresentTime`, "The time stamp of the last update of the desktop image. The operating system calls the QueryPerformanceCounter function to obtain the value", and 0 when only the pointer moved ([`DXGI_OUTDUPL_FRAME_INFO`](https://learn.microsoft.com/en-us/windows/win32/api/dxgi1_2/ns-dxgi1_2-dxgi_outdupl_frame_info)), so the thread takes the first frame whose value is not 0. That counter is the one the shared clock reads, so the value converts to the shared clock exactly by the header's offset and frequency. That present time is the video start. The thread writes the first frame into ffmpeg's input; its write completes only once ffmpeg has read all of it but the pipe's small buffer, which is the evidence that ffmpeg is taking frames. It then writes `video_start` in `video.jsonl`, sets `video_running`, and the main thread sets `ready` (section 7.3). The guardian starts Core's first generation only after `ready`, so no line of Verbatim's processes comes before the video start. Sealing writes the video start in the header, so `cargo xtask recording open` and the harness's reports give each line's place in the video, at t minus the video start.

**The frames.** Slot k is due at the video start plus k × 1,000,000 / 15 microseconds on the shared clock, computed from k each time, so no rounding builds up. The frame thread waits for each slot's due time on a high-resolution waitable timer (`CREATE_WAITABLE_TIMER_HIGH_RESOLUTION`) set from the shared clock in microseconds, not the agent's millisecond `Pacer`, which stays in the agent. At each slot it writes the newest frame the compositor presented, or the last again. The truth of each frame:

- A frame presented at time P is in the video from the first slot due at or after P, so it shows up to one interval late, 67 ms, never early.
- When ffmpeg falls behind and the pipe holds a write past the next slot's due time, the thread writes a `video_late` line with the slot and how late its write was, and then writes the newest frame for each slot it missed, so the video never stretches: a frame written for a late slot shows the screen up to that lateness after the slot, and the line says so.
- The pointer is not drawn, as today.

**A failure while running.** Duplication lost and not regained, or ffmpeg exited: the frame thread resets `video_running`, writes `video_end` with the error and ends; the main thread joins what was captured at the end. Later generations are handed `Detailed` (section 7.3). A panic on the frame thread ends the recording process (section 7.3, "Its panics").

**The audio.** Recommended, and chosen (Claude, 2026-12-09): each Core generation's sound file, read by the recording process at its finalizing, over the audio streamed to it as it plays.

| | Each generation's sound file, read at the end | The audio streamed to the recording process |
| --- | --- | --- |
| What it adds | nothing: the tap and its writer thread exist today (`WavRecorder`) | a pipe from each Core generation to the recording process, its connection at each generation's start, and a ring in Core that drops when the recording process is slow, since Core must not wait on it |
| A Core crash | the generation's file is valid to its last write, since `WavRecorder` rewrites the header after every write; the restart's gap is silence in the join | the stream's unsent buffer is lost, and the next generation connects again |
| A recorder crash | the sound files are whole, since Core writes them; the finalize command joins them | the audio since the last write to disk is lost with it |
| Sync | each block placed from the file's start, on the clock of the one start reading, with 20 ms of slack | the same, with each block's time sent beside it |

**The sound file.** Core's shell reads the shared clock once as the mixer first opens its device, and hands that reading, the file's start, to `WavRecorder` with the device's format. `WavRecorder` takes its own `Instant` at once after it and places every block from that `Instant`; both read `QueryPerformanceCounter` on Windows, so the two differ by the time between the two reads, under a microsecond, which the build measures. It then creates `speech-core-<pid>-<generation>.wav` and writes a valid header at once, before any audio: 60 bytes, `RIFF` and its size (52 plus the data's bytes), `WAVE`, the 24-byte `fmt ` chunk of 16-bit PCM in the device's rate and channels, a chunk of its own, `vbst`, of 8 bytes, holding the start in microseconds on the shared clock, and `data` with its size, 0 at creation. Players and ffmpeg skip a chunk they do not know. Every later write rewrites the two sizes, as `write_header` does today for its 44 bytes. So the start is held once, in the file it describes, and a file is valid from its creation. The `.start` file and its Unix milliseconds go.

**Stopping and joining**, within finalizing (section 7.3):

1. The main thread sends stop to the frame thread, which resets `video_running`, closes ffmpeg's input, waits up to 15 s for ffmpeg to exit, then ends it and waits 10 s, writes `video_end` with the frames written and how the capture ended, releases its duplication and ends.
2. After the logs are finalized, the main thread lists the folder's sound files, reads each one's `vbst` start, and skips, naming it in `recorder.jsonl`, any file shorter than 60 bytes or whose header is not valid, and any file with no audio. It runs ffmpeg once more into `video.mp4.part`, within 120 s:
   - no sound file left: the video alone, as `mux_args` makes it today without audio;
   - one or more: each file through `adelay=delays=<n>S:all=1`, n the start minus the video start in the file's own samples, never negative since every generation starts after the video, then, for more than one, `amix=inputs=<count>:normalize=0:duration=longest`, so no file is scaled; generations never overlap, since each is waited out before the next starts (guardian.md 7), so the mix adds silence to sound and changes no sample; one AAC track at 128 kb/s;
   - the video copied, never encoded again, with `+faststart`; so the join takes seconds, the time to encode the audio.
3. On success the main thread renames `video.mp4.part` to `video.mp4` and deletes `video-capture.mp4` and the sound files; on a failure it deletes the part file and keeps the capture and the sound files, and ffmpeg's own log, `video-join.log`, holds why. `recorder.jsonl` records the outcome. A folder whose `video.mp4` exists is not joined again.

**What the folder holds when something fails.**

| Event | The video | The detailed recording |
| --- | --- | --- |
| Core crashes or is restarted | goes on; the dead generation's sound file is whole to its last write, and the gap before the next generation's file is silence in the join | finalized by the recording process at the end |
| The video fails while running | `video_end` with the error; what was captured is joined at the end; later generations are handed `Detailed` | unaffected |
| The video cannot start within 30 s | none; the recording process writes `video_end` with why and sets `ready` alone; Core starts at `Detailed` and says so (section 7.6) | unaffected |
| The guardian dies | goes on until the recording process sees the guardian's end, then is stopped and joined as at a quit | finalized; the exit codes the guardian had not written are `unknown` |
| The recording process crashes or panics while Verbatim runs | ffmpeg ends with the recording process's job, so `video-capture.mp4` may lack its last one to two seconds (the killed encoder's buffered fragment, section 1); nothing is joined; the guardian reads the recording process's end at the next generation's start or its own exit, writes it in `guardian.jsonl`, and hands later generations `Detailed`, and starts no second recorder, since a second video start would split the video | the logs go on being written, and the finalize command finalizes them and joins the sound files after Verbatim ends |
| The recording process passes its own bound, or crashes while finalizing | as at a crash | what it had finalized stays; the finalize command finishes the rest |
| The session ends before the recording process is done | as at a crash, when Windows ends the recording process | left as written, read as unfinalized, until someone runs the finalize command (section 7.3) |
| The join fails | `video-capture.mp4` and the sound files kept | unaffected |

The harness fails the scenario, but for a restart the scenario caused, on no `recorder.jsonl` within its wait, no `video.mp4`, a `video_end` that is not closed, or a log left unfinalized.

**The harness's waits.** The recording process is in the agent's launch job (section 7.3), so the harness waits for it before anything that waits for that job to empty or ends it (section 1). A quit waits for Verbatim's exit within `QUIT_TIMEOUT` (30 s, `crates/verbatim-e2e/src/scenario.rs` 156 and 2643), unchanged, since the guardian exits as before; it then waits for `<folder>\recorder.jsonl` with the agent's `wait_for_file` (`crates/verbatim-e2e/src/agent_client.rs` 784) within the recording process's bound plus 5 s, 255 s, and only then runs `children_shut_down_cleanly`'s wait for the job to empty, and copies the folder. `replace_verbatim` waits for the replaced Verbatim within `QUIT_TIMEOUT` as today (2489), then for the replaced folder's `recorder.jsonl` within the same 255 s, then for the replaced job to empty (2502). `end_by_pid` ends each guardian alone, waits for its folder's `recorder.jsonl` within the same 255 s, and only then ends the job (section 1). `xtask demo` runs the suite and so waits the same.

**The guardian's wait.** The built guardian keeps 7 of the 63 handles of its `MsgWaitForMultipleObjectsEx` for its own, waiting on at most `MOST_WATCHED`, 56, of a dead generation's processes (the built guardian's `logic.rs`, guardian.md 5). In `AwaitingRecorder`, before the first Core exists, it waits on the instance pipe's event or a replacing launch's handle, `ready` and the recording process's handle: 3. In every later phase its wait is as built, at most 5 of its own in `Starting` (the pipe's event or a launch's handle, Core's process, `started`, `exiting`, `snapshot_wanted`), since the recording process's handle and `video_running` are only read, when a generation starts and at the guardian's exit. The deadlines are the wait's timeout, as built.

**Where the files go.** Into the recording's folder only. The suite names `<run directory>\recording`, its run directory being `target/e2e-stage` in a local run and the folder `--verbatim-dir` names in a remote one, and `<run directory>\recording-2` for `replace_verbatim`'s second start; it empties each through the agent before the launch that names it, as `Recording::start` deletes an earlier video today, and copies them to `target/e2e-artifacts/<scenario>/recording/` and `recording-2/`. `target` is ignored by Git, and the history copy of a run (`crates/verbatim-e2e/src/artifacts.rs` 238 to 256) copies only the files at the top of a scenario's folder, so it keeps no recording, as it keeps no video today. A video enters the repository only through `cargo xtask demo`, which copies the run's `video.mp4` into `videos/tests` or `videos/demos` when someone asks for one (`videos/readme.md`).

**CI's artifacts.** The upload step (`ci.yml` 586 to 624) uploads every file under each scenario's folder, now including `recording/`, as one artifact per scenario with `compressionLevel: 0`, since the videos are compressed already. The recording's logs are trimmed by finalizing (section 7.3), but JSON is not compressed, so a scenario's artifact grows by its logs' size, which section 8.3 measures, and by the sound files, 16-bit PCM in the device's rate and channels, as large as today's `verbatim-audio.wav`, which they replace. If the logs make the upload slow, the step compresses the `recording/` files and leaves the videos uncompressed, a choice for the build once the figure is known.

**Cost.** The recording process's processor time, ffmpeg's and the tap's are measured at the `video` level with section 8.3's figures. At the `detailed` level the recording process only waits, on one handle, until the guardian ends. The guardian gains a process handle and two events, waits on the recording process's `ready` only before Core's first start, for at most 35 s, and never waits for the recording process's end.

### 7.6 The announcement at start

With recording on, Verbatim says at its start "Recording enabled" at the `detailed` level, and "Recording with screen and audio capture enabled" at the `video` level (Dickson, 2026-12-09).

- The words are messages in `crates/verbatim-i18n/i18n/en/verbatim.ftl`, `recording-enabled` and `recording-video-enabled` (the names: Claude, 2026-12-09).
- Every Core generation says it, restarts included, after the start sound and before the focus (Dickson, 2026-12-09). Guardian.md's 1-second restart budget does not count it, since the budget is there to keep restarts prompt (Dickson, 2026-12-09): it is measured to the focus utterance's first audio frame less the announcement's playing time, which the latency line gives. Guardian.md 2.5's "There is no announcement of the restart" and section 10's budget are rewritten to say so (section 1, documents).
- Core says it, since it owns speech. Its shell, which already depends on `verbatim-i18n` (`crates/verbatim-core-shell/Cargo.toml` 24), resolves the words from the level it was handed and gives them to Core's reducer in its start, as an input: the shell writes them in a `send` line before Core's thread starts, and the reducer's first `take` names it, so the words are a recorded input like any other (section 3.5) and the completeness check holds. The reducer speaks them in its first turn, before the focus. It says the level Core was handed. A failure to start recording is said, not hidden (Dickson, 2026-12-09): where the `video` level was asked and the video did not start, or has stopped, Core says "Screen and audio capture failed; recording without video"; where the recording process failed to start, or set no `ready` in time, Core says "Recording failed to start", and each process's own log still records, for `--finalize` afterwards. The guardian hands Core which of these holds with the level (`CoreRecording` gains the failure's variant), so Core says it without asking. The messages are `recording-video-failed` and `recording-failed` (Claude, 2026-12-09).
- It does not hold readiness up. Readiness is said once the hook, the filter, Core's own outpost and the committed focus hold (`crates/verbatim-core-rewrite/src/machinery/reducer.rs` 1633 to 1649); the announcement is only queued, before the focus's speech.
- The start sound comes before it once the rewrite plays one. The rewrite's Core plays no start sound yet; the skeleton's item "The start and exit sounds played by the new shell" (`docs/roadmap/skeleton.md` 58) adds it. Until then the announcement is the first thing each generation says.
- The speech of each start, at the `video` level:
  - The first start: the start sound (once that item is built), "Recording with screen and audio capture enabled", then the focus, the desktop in the suite.
  - A restart after a crash or a hang: the start sound, "Recording with screen and audio capture enabled", or "Screen and audio capture failed; recording without video" if the video has stopped, then the focus.
  - A second start that replaces the first (`replace_verbatim`, `crates/verbatim-e2e/src/scenarios/verbatim_lifecycle.rs` 29): the first Verbatim stops with no exit sound (guardian.md 3.3) and says nothing more; the second says the start sound, "Recording with screen and audio capture enabled", then the desktop.
  - At the `detailed` level the same, with "Recording enabled"; with recording off, no announcement.
- The harness's `startup_speech()` (`crates/verbatim-e2e/src/registry.rs` 613 to 621) gains the announcement, after the start sound once the rewrite plays one, and its comment that Verbatim speaks no start message changes. `replace_verbatim`'s second start asserts the same `startup_speech()` (`verbatim_lifecycle.rs` 31), and the restart scenarios guardian.md 11 names assert the announcement after each restart's start sound.
- NVDA has no such message. The difference is Dickson's ruling, and goes in the parity ledger as ruled (Dickson, 2026-12-09).

## 8. Cost and measurement

### 8.1 Where a line is written

Each process has one recorder: a `CheckedLock` over a memory-mapped segment of its log file. A line's content is encoded as JSON on the thread that writes it; under the lock, the time is read and the line copied into the segment. No line makes a system call, a file write or a wake of its own. A first write to a page of the segment faults into the kernel, which `verbatim-log` makes rare by touching the pages ahead of the appenders; a page written and later trimmed is never touched again. The one wait on I/O left is a page ahead that the system trimmed and repurposed under memory pressure before an appender reached it, faulting back from the file; then a thread waiting on the lock, a root among them, waits on that I/O. That breaks the rule that no root waits on I/O (logging-latency.md 3.4) only under memory pressure, and is measured (section 8.3) and stated as a limit (section 9). Reason for one lock: a plain lock (CLAUDE.md, "Write no concurrency by hand"), held for a copy; a lock per thread or per-thread chunks is the mechanism to add only if the measurement shows contention misses the budget. The hook thread and the audio thread never take it (section 3.3).

Writing into a file's mapping survives the process: pages written are in the system's cache and are written to the file when the process dies, whatever kills it (section 10).

### 8.2 Segments

A log is a sequence of 64 MiB segment files, each created at full size and mapped whole. The `verbatim-log` thread prepares the next segment when the current one is half used, at the request the appending thread posts under the lock. Reason: creating and mapping a file is I/O, which no root may do (logging-latency.md 3.4). If the next segment is not ready when the current one fills (a slow or full disk), lines are dropped and counted, and a `gap` line is written once the next is ready. A process's replay stops at its gap, since what it lost is unknown, and so does any process that takes a stamp whose `send` was lost there; what came before replays. The loader accepts a `take` of a stamp lost in a gap after that gap, and refuses one of a stamp never written otherwise. Every line, written or lost, takes the next number in its log, so a number never names two lines; a `gap` line counts every line lost before it, a lost `gap` line included; and after a gap the loader accepts any reference to a line lost in it: a stamp's `take`, an answer to a lost `call`, and the lines of a thread whose `thread` line was lost. A full disk, or any failure to create or map a segment, writes `stopped` with the error and ends recording, with a warning in the process's log; Verbatim says nothing, since no reducer reads the recorder. Every segment keeps room at its end for the log's last lines, so `stopped` is always written (`recorder::STOPPED_ROOM`). A line a thread writes while its thread-local values are being destroyed, when it can no longer be numbered as its thread, is counted lost, and a count past the largest number stops recording with its reason.

### 8.3 The figures to measure, before recording stays on in live runs

Measured at the worst case, a terminal flood and a busy web page (roadmap item), with recording on and off:

- Time per line on the writing thread (encode and copy), and the lock's wait, by thread kind.
- Added latency per announcement, from the latency line's stages (logging-latency.md 4.3), at the 50th and 99th percentiles.
- The worker's processor time per event.
- Bytes per second of each process's log.
- The hook-to-Core wake per key event (section 3.4).
- At the video level: the recording process's processor time, ffmpeg's, the tap's, and how often a frame slot is late, through a terminal flood.

The budget: at most 1 ms added at the 99th percentile per announcement at the worst case, and no underrun added on the audio thread (Claude, 2026-12-09, to be reported with the figures). A figure over budget is reported and the line kinds or their writers are changed before recording stays on.

Expected, to be measured: a JSON line of 100 to 300 bytes encodes in about 1 µs, against cross-process calls of 50 µs and more, so the per-event cost should be a few percent of the read's own time.

## 9. Limits

Each with its reason, and what a developer can still learn.

1. **The world beyond what Verbatim asked.** A recording answers only the calls the run made. A fix that reads something new cannot be replayed over a user's recording; the bug needs a scenario. What remains: the exact sequence of what Verbatim read, heard and decided up to the bug, replayed exactly with the recording's build.
2. **Inside the applications, UI Automation's core and COM, and Verbatim's Windows-only code.** A provider's state, marshalling and proxies are not visible, and the raw halves, the callback entry points and the registration thread's releases are not re-run (section 4.1). What remains: each call's raw answer (`RPC_E_WRONG_THREAD`, `RPC_E_CALL_REJECTED`, `CO_E_OBJNOTCONNECTED`, a timeout), its thread, role and apartment, its duration, whether it returned, and each release with its thread. The recording check holds every call and release to the Threads table and names the first that breaks it, and the exact replay re-runs the neutral decisions that led to it. A defect inside the Windows-only code itself is seen by its lines, not re-run.
3. **Races between threads through anything but a recorded hand-off.** Two threads that meet through shared memory (an atomic, Core's page with the guardian, the published view the hook reads) are seen only by what each recorded. Every such read on a decision path is recorded as a raw input (the hook's view, section 3.4); one not listed is a defect of the recorder. The operating system's scheduling is seen only through times.
4. **Native code.** Synthesizer engines and native parts of extensions are not run in replay and their insides are not recorded. What remains: their inputs and outputs, with times, and each audio chunk's length and hash.
5. **After the audio device's buffer, and the mixer's rendering.** The driver, enhancements and the speakers are outside Verbatim, and with no synthesizer audio recorded (Dickson, 2026-12-09) the mixer is not re-rendered. What remains: a hash of every pass's frames, the device's padding at each pass, underruns, the pass's inputs, device events, and the utterances' starts and ends. Pass records the audio thread's own ring had no room for are a counted gap of the audio's lines.
6. **Where an epoch interruption stopped a guest.** Wasmtime's epoch ticks come from a timer, so the instruction a guest was stopped at is not reproduced. What remains: the call, the imports before, and the end for compute; the replay ends the instance at the same import boundary.
7. **A remote program built otherwise** by a changed build is a miss, since the application ran the recorded program; cutting, building and decoding are re-run (section 3.1). What the real UI Automation core does with a program is checked by the contract suite (scenarios.md, "The real-API matrix").
8. **A machine crash or power loss.** Pages not yet written by the system's cache are lost, about the last second. A process crash loses nothing (section 10).
9. **Recording begins only at a start** (section 3.11). A problem whose cause was built up before the start, in Core's state, a reader's or a guest's memory, is in the recording only if a recorded run reproduces it. What remains: everything from the start, so a user who can make the problem happen again after a restart sends a full recording.
10. **A line lost to a full disk or a slow next segment** stops a process's replay at the `gap`; what came before replays.
11. **The recording process's own death.** The guardian's death no longer leaves the recording unfinalized: the recording process outlives it and finalizes as at a quit, with `unknown` for the exit codes neither the guardian nor Core had written (section 7.3). What the recording process cannot cover is its own end before it is done: a crash, a panic, a driver fault in its frame thread, its bound passing, or the session ending. Nothing runs the finalize command by itself; a log whose process could not be opened, other than for having ended, is left unfinalized. What remains: every log to its last line, read by the loader's rule and reported unfinalized, and the sound files and the capture, which `verbatim-recorder.exe --finalize <folder>` finalizes and joins afterwards. A driver fault is judged rare, since Desktop Duplication reports its failures as errors (Dickson, 2026-12-09).
12. **A panic while any thread holds the recorder's lock**, and any panic on the hook or audio thread, writes no `panic` line; the log has it.
13. **A native crash in a child** leaves no minidump (containment.md 21); its open calls show where it was, its exit code what it was.
14. **Key events since Core's thread last took its ring** are lost if Core's process crashes, since they are held in the ring.
15. **A change to speech** cannot be checked against an old recording: any difference from the recorded speech, rewording included, is a departure that forces a fresh recording (section 5.5).
16. **A page of the log faulting back from disk under memory pressure** makes the threads waiting on the recorder's lock, roots among them, wait on that read (section 8.1). What remains: the measurement says how often; the recording is whole.
17. **A read moved past one more arrival** by a changed build is a miss, and the scenario is recorded again (section 5.4).
18. **The video's pictures and sound.** A frame presented at time P is in the video from the first slot due at or after P, up to one interval late (67 ms), never early; a slot written late shows the screen up to its `video_late` lateness after; the pointer is not drawn; the sound file has silence where its writer had no room, and only Verbatim's sound, never another program's; a recording process that crashes ends the video there, unjoined until the finalize command runs (section 7.5); a video that fails just after a generation's start was read is announced as video for that generation, whose later part has no video (section 7.3). What remains: every line's place in the video, and each late slot named.
19. **Extension modules** are not recorded (Dickson, 2026-12-09): what extensions' recording needs is decided with the extensions design.

## 10. Hangs and crashes, per process

| Process | A hang | A crash or panic |
| --- | --- | --- |
| Core | The guardian snapshots Core, ends it and restarts it (guardian.md 180). Core's log holds every line up to the hang, its open calls naming the stuck threads; the new generation writes new logs in the same folder, and the recording process finalizes every generation's logs at the end (section 7.3). | The log holds every line up to it, with at most its last line torn (section 6.1), and a `panic` line for a panic. Each reader shuts down when its pipe to Core closes (guardian.md section 5), writing to its own log until it ends. The guardian's dump of Core is beside it as today; with capture on, the trace's window is the log's last lines (section 3.10). |
| An outpost | Core's liveness check ends it (design.md, "Liveness"); its log holds the open call into the application, with the object and thread; Core's log holds its exit and its restart. | Its log to the end; its exit code in Core's log. |
| The listener | As an outpost. | As an outpost. |
| An extension host | A lane stuck in native code is abandoned at the grace (extensions-design.md 213); its open import is in the log. A guest that computes too long ends with `OverCompute`, recorded. | A trap is a recorded `guest_end`, not a crash. A crash of the host: its log to the end, its exit in Core's log, and Core's restart of it. |
| A synthesizer host | The speech side's failure of the host, in Core's log; the host's open command in its own. | Its log to the end; the speech reducer's failure handling in Core's log. |

## 11. Size and what is deleted

NVDA has no counterpart, so there is no NVDA figure to compare with.

Deleted: `crates/verbatim-world` (5,678 lines with tests), `crates/verbatim-capture` (8,709, of which `hooks.rs`'s 213 move into `verbatim-event-record`), `world.rs` (798), the e2e `recorder.rs` (185) and the recording parts of `nvda_run.rs` and `nvda_capture.rs` (about 700), `xtask/src/worlds.rs` (about 240), mockapp's `world_capture.rs`, and the four hand-written test worlds. About 16,100 lines.

Added, estimated: the line types, loader, sealing and the converter scaffold (about 900); `ReplayPlatform` and the matching (about 600); the Windows recorder with segments (about 450); the raw and parse split of the Windows platform, a net addition of about 300; `Stamped` and its sends and takes (about 250); speech, audio and host lines (about 450); scenario replay's changes (about 400 net); `cargo xtask recording open` (about 400); the peer message (about 40) and the guardian's finalizing, over the loader's rule (about 120); remote programs' split into `verbatim-rops-logic` (about 250 added, 600 touched, 6,040 moved). About 4,160 lines added, against about 16,100 deleted. The readers' tests already run on the rig the tests' rework built (section 1).

The recording process: the agent's capture (`crates/verbatim-agent/src/capture.rs`, 342 lines) moves into `verbatim-recorder`; the harness's start, stop and mux leave `crates/verbatim-e2e/src/recording.rs` (867 lines), whose check stays; added, estimated, the recording process's start, its token, its wait for the guardian's end, finalizing, frames and join (about 400), the finalize command (about 40), the guardian's start of it, its `AwaitingRecorder` phase and its `guardian.jsonl` writes (about 120), the harness's waits and the agent's end of one process (about 60), the flags' parse (about 80) and the announcement (about 30).

Outside touches: every in-process channel's item type gains `Stamped`; each Windows `Platform` method is split.

## 12. The tables

### Facts added or changed

| Fact | One owner | Writers | Readers |
| --- | --- | --- | --- |
| The recording's flags, parsed | every launch, once, from `--record` and `--record-folder` (section 3.10) | the launch's start | the launch's folder check; the guardian's start |
| The effective recording handed to each Core generation, `CoreRecording` | the guardian alone | the guardian, at each generation's start, from the flags, and from the recording process's handle and `video_running`, read then | Core's shell, from `VERBATIM_RECORDING`, once; Core's children get the folder only |
| Whether the video runs | the recording process, as `video_running`, set after its first frame is in ffmpeg and reset first when the video stops | the recording process's frame thread | the guardian, read at each generation's start |
| The recording process's exit while Verbatim runs | the recording process's handle | Windows | the guardian, reading it at each generation's start and at its exit, writing it once into `guardian.jsonl` |
| Whether the recording process is ready, `ready` | the recording process, a manual-reset event | its main thread, once, after `video_start` or at once at `detailed` | the guardian, in `AwaitingRecorder` only |
| That the recording process is done, `recorder.jsonl` | the finalizer holding the folder's token | the recording process's main thread, or the finalize command, renaming `recorder.jsonl.part` whole | the harness, `--finalize`'s refusal |
| The folder's token, `recorder.jsonl.part` open with no sharing | the live recording process from its start, or one finalize command | its holder | any other finalizer, which is refused by its sharing violation |
| The folder taken | the guardian, by creating `guardian.jsonl` with `CREATE_NEW` | the guardian, once | the guardian's start of recording |
| The sealed recording, `recording.jsonl` | the finalizer that sealed it | `seal_folder`, renamed whole from `recording.jsonl.part` | the harness, the replay, `recording open` |
| The video start | the recording process's frame thread, read once at the first frame | the frame thread, into `video.jsonl` | the join; sealing |
| A sound file's start | the sound file itself, in its `vbst` chunk, written at its creation | Core's shell reads the clock once; `WavRecorder` writes it | the recording process's join |
| Whether recording is on, and its folder | each process's recorder, fixed at its start: the guardian's from `--record` and `--record-folder`, Core's from the guardian, each child's from its pipe's first message | each process's start, before its other threads | the recorder's append; nothing else |
| A process's log and its current segment | the process's recorder, under its lock | every recording thread, appending | the replay, after the run |
| The next segment | the recorder, under its lock: `Ready(Segment)` or `Asked` | `verbatim-log`, filling it; the appender, taking it | the appender |
| A line's number | the recorder, under its lock | the appender | `Stamped`'s stamp, the receiver's `take` |
| A process's exit code and a generation's end | the guardian for the processes left at a generation's end, from the process handles it opens; Core's shell for a child that exits while its generation runs | the guardian, into `guardian.jsonl`, and Core's shell, into Core's log, each keyed by the process's id and creation time | the recording process's finalizing, into each log's `end`; the replay, after the run |
| Whether a log's process has ended: `Ended`, `Running` or `Unknown` | the finalizer, at the guardian's end or at `--finalize`, from the process id and creation time in the log's `process` line and the open's parsed outcome | the finalizer | its finalizing |
| An object's recording id | the object's wrapper, from the receiving thread's counter | that thread, at the call's answer | the thread's later lines |
| A thread's object counter | the thread, thread-local | that thread | that thread |
| A key's record | the hook thread, until it is in its own ring | the hook thread | Core's shell, writing it |
| The audio pass record | the audio thread, until the delivery thread takes it | the audio thread | the delivery thread, writing it |

No fact is held twice: checked by grep of `verbatim-reader-windows`, `verbatim-core-shell`, `verbatim-input-windows` and `verbatim-audio` for any copy of a reducer's state in the recorder; the recorder holds only bytes written and its segment. Two rules the review found decided twice are made one: the gone and abandoned codes, decided by one function in `verbatim-model` (section 3.1), and the trace's lines, written to the ring or the log, never both (section 3.10). A `send` line's content is a record of a hand-off's item, which no code reads back in the product.

### Decisions made outside Core's running job

| Decision | Who | Facts it depends on | Sees them, in order |
| --- | --- | --- | --- |
| Whether to write a line | the recorder | whether recording is on | yes: fixed at start |
| Whether a line is dropped as a gap | the appender, under the lock | the current segment's room and the next segment's state | yes: both under the one lock |
| When to ask for the next segment | the appender, under the lock | the current segment's use | yes |
| The level a generation is handed: `Detailed` unless the recording process runs and `video_running` is set | the guardian | the recording process's handle and `video_running`, read when the generation starts | yes: each read at the decision |
| When to finalize a log | the recording process | the guardian's end, then the log's process's end | yes: the guardian's handle, then each process's |
| Starting Core without `ready` | the guardian | `ready`, the recording process's handle and the 35 s deadline | yes: all three in one wait |
| Whether `--finalize` may finalize the folder | the finalize command | the token's open, `recorder.jsonl`'s existence, each log's process opened by id and creation time | yes: the token first, so no other finalizer acts meanwhile; each process read at the decision, and any running or unknown refuses |
| Whether a failed open means a process ended | the finalizer | the open's error | yes: only `ERROR_INVALID_PARAMETER` is taken as ended |
| Whether a launch's folder may be used | the launch, then the guardian | the folder on disk, read at the check and again at the take | yes at each read; a fill between them starts Verbatim with recording off |

Only the level a generation is handed changes what is spoken, the announcement's words, judged by the guardian from what it reads when the generation starts.

### Mechanisms added for speed

| Mechanism | Measurement |
| --- | --- |
| Segments prepared ahead by `verbatim-log` | Not for speed: no root may do I/O (logging-latency.md 3.4). |
| Memory-mapped segments, against a channel to a writer | Not for speed: a crash loses no line appended before it, which a channel to a writer thread cannot give. |
| Pages touched ahead by `verbatim-log` | Not for speed: it keeps page faults' kernel entry off the roots, the I/O rule. |
| The audio thread's own record ring | Not for speed: the audio thread may take no lock, and sharing its outbound ring would change what is played. |
| None else. One lock per process is the simpler design, kept until a measurement shows contention misses the budget. | Section 8.3. |

### Lifecycle states added and removed

Added: the parsed `Record` (`Off`, or `On` with its `Level` and `Folder`, section 3.10); in the guardian, the phase `AwaitingRecorder { recorder, deadline }` before Core's first generation, and the recording process's run, its handle and `video_running`, whose exit is read, never waited on, and written once; `CoreRecording`; in the recording process, `RecorderStart`, its phase `Waiting` (for the guardian's end), `Finalizing { deadline }` and `Done`, a log's process as `Ended`, `Running` or `Unknown(error)`, the token held from start to `Done`, and the frame thread's `Running { video_start }` and `Ended(VideoEnd)`, `VideoEnd` being `Closed`, `Killed` or `Failed(error)`, or `NotStarted(why)`; an `end` line's exit, `Code(u32)` or `Unknown`; the next segment's `Ready` or `Asked`; a recorder's `Off`, `Recording` or `Stopped(why)`, where `Stopped` is reached only by a full disk or a failed segment, and never left; `Stamp::Line(n)`, `Stamp::Key`, `Stamp::Pass` or `Stamp::Off`. Removed: the world server's held-step state, its deeds' waiting reactions, the separate recorder process of `verbatim-capture` and its states, and the guardian's finalizing.

### States: invalid values each new type can hold

| Type | Invalid value it can hold | Why a type cannot remove it |
| --- | --- | --- |
| `Stamp::Line(n)` | a number of a line lost in a gap; a number in another process | It is constructed only by `Stamped::send`, which writes the line or counts it lost; a lost one is a recorded gap the loader accepts after it (section 8.2). It does not cross a pipe, since a pipe message is named by its place. |
| `Stamp::Key(KeySeq, place)` and `Stamp::Pass(n)` | none beyond their thread's own numbering | Each is minted by the one thread that numbers it. |
| `Raw` | a `vt` the parse does not know | It is a value from Windows, parsed at the boundary into `Value` or `CallError::Failed` (the Coding Standards' rule). |
| A loaded line | a reference to an object id never given, a `take` of a stamp never sent | It comes from a file: the loader refuses it, once, and the replay sees only loaded types. |
| `Recorder` | none: `Recording` holds its segment, `Stopped` holds its reason | |
| `Record::On { level, folder }` | a folder that fills or vanishes later | The folder is outside Verbatim; the guardian finds it empty at the start, and a write that fails stops recording (section 8.2). |
| The video start | none: it is made only from the first frame's present time | |
| `CoreRecording::On { level: Video, .. }` | the level of a capture that ended after the generation started | Core's tap writes a sound file the join still reads, so it does no harm; the next generation is handed `Detailed` |
| `RecorderStart` | none: parsed once; a malformed command line ends the process as a start failure | |

### Order

| Rule | What keeps it |
| --- | --- |
| A hand-off's `send` is written before the item can be taken | `Stamped` is constructed only by the call that writes the line |
| A `call` line is written before the call, its `answer` after | the raw half is reached only through one function that takes the call as a closure and writes both |
| A release's line is written once per reference | the wrapper's `Drop` writes it |
| A process's recording begins with its `process` line, before any other line or hand-off | the recorder's `Recording` state is made only by the function that writes that line, which a process calls before it starts any other thread |
| A log is finalized only after its writer ended | the recording process finalizes only after the guardian's end, and each log only once its process is found ended by id and creation time |
| The video starts before any line of Verbatim's processes | the guardian starts Core's first generation only after the recording process's `ready`, which it sets after `video_start` is written and `video_running` set, or once the video has failed to start |
| The join runs after every sound file's writer ended | the recording process joins only after finalizing the logs, whose processes, Core's among them, have ended |
| `video.mp4` exists only whole | the join writes `video.mp4.part`, and only its success renames it |
| `ready` is set at the `video` level only after ffmpeg has taken the first frame and `video_start` is written | the frame thread sets `video_running` after both, and the main thread `ready` after it |
| A generation is never handed `Video` after the video stopped | the frame thread resets `video_running` before anything else when the video stops |
| A launch's folder is checked before it asks `Replace`, and taken only once it is the guardian | the launch's steps (section 3.10); the take is `guardian.jsonl`'s `CREATE_NEW` |
| One finalizer works on a folder at a time | the token, opened with no sharing by the recording process at its start and by `--finalize` before anything else |
| Logs are deleted only once `recording.jsonl` is whole | `seal_folder` renames the sealed file before it deletes a segment |
| Sound files are deleted only once `video.mp4` exists | the join deletes them after its rename |
| The harness ends or waits out the launcher's job only after `recorder.jsonl` | the harness's waits (section 7.5) |
| A converter runs once per format change | the loader reads one version; a committed file of another fails CI |

### Threads

| Resource | May use it | May block on it | May drop it |
| --- | --- | --- | --- |
| The recorder's lock | every recording thread but the hook thread and the audio thread | the same, for one copy | the process's end |
| A mapped segment | holders of the lock | none | the recorder, when the next one is taken; the process's end |
| Segment creation (file I/O) | `verbatim-log` only | `verbatim-log` | `verbatim-log` |
| The screen's duplication and ffmpeg's input pipe | the recording process's frame thread | that thread, on the pipe while ffmpeg is behind; nothing in the guardian waits on it | the recording process |
| The recording process's handle and its `ready` and `video_running` events | the guardian | the guardian: `ready` and the handle in `AwaitingRecorder`, at most 35 s; after it, the handle and `video_running` are only read (section 7.5) | the guardian, at its exit |
| The guardian's process handle | the recording process's main thread | that thread, until the guardian ends | the recording process |
| `video.jsonl` | the recording process's frame thread alone | the frame thread | the frame thread, at its end |
| `recorder.jsonl` | the recording process's main thread alone | the main thread | the main thread, renamed whole at its end |
| The stop channel, main thread to frame thread | the main thread sends; the frame thread reads without waiting, at each slot | neither | the main thread |
| The ending channel, frame thread to main thread | the frame thread sends at its end | the main thread, within the stop's bounds | the main thread |
| Key records, in their own ring | the hook thread pushes, Core's shell drains | neither | Core's shell, after writing |
| Audio pass records, in their own `rtrb` ring | the audio thread pushes, the delivery thread pops | the delivery thread, for the lock; the audio thread never | the delivery thread |
| A replayed element | as `UnopenedElement` and `MayBlock` rule today, checked by `stepping` and `unstrayed` | | a worker or registration job only |

### Lifetimes

| Resource | Owner | Until |
| --- | --- | --- |
| A process's log and segments | its recorder | the process's end; the files stay |
| A recording's folder | the run started with `--record`; its files the harness's or the user's | deleted by the harness or its user |
| The recording process | itself, in no job of the guardian's, in whatever job the guardian runs in (the agent's launch job under the harness) | its finalizing's end, or its bound, 250 s after the guardian's end; the session's end; the end of the launcher's job, which the harness takes only after `recorder.jsonl` |
| The folder's token | the recording process, or a finalize command | its holder's rename of it to `recorder.jsonl`, or its holder's end, which frees it for the finalize command |
| The recording process's ffmpeg | the recording process, in a job of its own, `KILL_ON_JOB_CLOSE` | the recording process's stop, or the recording process's end |
| A `send` line's content | the log | always |
| Finalizing | the recording process's main thread, after the guardian's end | the recording process's exit |

### Failures

| Failure | Becomes |
| --- | --- |
| Creating or mapping a segment fails, or the disk is full | `stopped` with the error, recording ends, a warning in the log |
| The audio's record ring is full | the pass record dropped and counted as a gap of the audio's lines; playback unchanged |
| A process ends mid-line | the recording process's finalizing writes `cut` |
| The next segment is not ready | dropped lines, then a `gap` line with their count |
| A call's `HRESULT` | the raw answer, parsed by the shared parse into `CallError` |
| A `VARIANT` of an unknown type | `Raw` with its `vt`; the parse gives `CallError::Failed`, as today |
| A sealed file fails to load | the loader's error, naming the line |
| `guardian.jsonl` or `video.jsonl` ends in a torn line | the loader's torn-line rule, as for a log |
| Finalizing fails on a log (it cannot be opened or cut) | the log is left as written, the failure goes in `recorder.jsonl`, and the loader reads the log as unfinalized |
| A log's process is still running at the one deadline, 5 s after the guardian's end | the log is left unfinalized and named in `recorder.jsonl` |
| Opening a log's process fails other than with `ERROR_INVALID_PARAMETER` | the log is left unfinalized, named in `recorder.jsonl` with the error, never taken as ended |
| A write to `guardian.jsonl` fails | logged in the guardian's own log; recording goes on; finalizing writes `unknown` for an exit code it cannot find |
| A panic on any of the recording process's threads | the process aborts; the guardian's next read of its handle hands `Detailed`; ffmpeg ends with its job; the finalize command finishes the folder |
| `--finalize` while another finalizer holds the token, or while a log's process runs or cannot be opened | refused, naming the holder or each process; nothing is finalized |
| `--finalize` on a folder with `recorder.jsonl` | refused: the folder is done |
| Sealing fails | the logs are kept as they are and the failure is in `recorder.jsonl`; `recording open` seals the folder by the same function |
| The join fails | the capture and the sound files are kept, as below |
| The guardian dies | the recording process sees its end and finalizes as at a quit; exit codes not yet in `guardian.jsonl` are `unknown` |
| The recording process fails to start, exits, or sets no `ready` within the guardian's 35 s | written in `guardian.jsonl`; Core starts at `Detailed`, every process writes its log, and the finalize command finalizes the folder afterwards |
| The recording process crashes, passes its bound, or is ended by the session's end | its exit in `guardian.jsonl` if the guardian runs; what it had not finalized is finalized afterwards by `verbatim-recorder.exe --finalize` (limit 11) |
| A child's crash | its exit code, raw, in its parent's log |
| At `video`, ffmpeg cannot be started, or no first frame within 30 s | `video_end` with why; the recording process sets `ready` alone; Core starts at `Detailed` and says so; the harness fails the scenario |
| The video fails while running | `video_running` reset, `video_end` with the error; recording and Verbatim go on, later generations at `Detailed` |
| ffmpeg does not exit within 15 s of its input closing | it is ended, `video_end` says so, and the harness fails the scenario |
| The join fails | written in `recorder.jsonl`; the capture and sound files kept, and no `video.mp4` |
| The folder fills between a launch's check and its take | the guardian starts with recording off and no recording process, logs why, and makes no announcement |
| `VERBATIM_RECORDING` is malformed in Core | Core's start fails, as any start failure does |
| A sound file shorter than its header, or with no audio | skipped by the join, and named in `recorder.jsonl` |
| A flag given twice, an unknown level, `--record-folder` without `--record`, `--record` without `--record-folder`, a folder that holds anything | Verbatim does not start; the message names the flag or the folder |

### Test tools

| Tool | Sequences it can produce that reality cannot | Real ones it cannot produce |
| --- | --- | --- |
| The test replay | an order of hand-offs a changed build makes that its live run would not, since messages take no time and the schedule is the replay's own: listed as departures, never judged | the timing of calls a changed build makes that no recording timed; another order of real threads |
| The exact replay | none: it takes recorded order only | anything not recorded |
| The recording process's unit tests, over its command line's parse, finalizing a folder with a torn last line, a prepared empty segment and a missing exit code, the slot schedule and the join's ffmpeg arguments for zero, one and several sound files | presents at times no compositor gives | the real duplication's timing and ffmpeg's own behaviour, which the suite's runs give |
| The flags' parse, with each refused combination | none: it parses what a command line can hold | |
| The guardian's process tests (its `tests/guardian.rs`), with recording on: the guardian killed while the recording process waits, and the recording process killed while Core runs, through a debug build's injected faults as for the guardian's other tests | none beyond the injected fault's own moment | a fault at a moment no injection point names |
| Two recording processes at once: a replacement whose old recording process finalizes while the new one records, each in its own folder, and a `--finalize` run against a live recording process's folder | none: both are real processes | the four-duplication limit reached by other programs |
| Pid reuse in finalizing: a log whose `process` line names a live process's id with another creation time, and an id no process has | none: the ids and times are real | a reuse inside the open's own window |
| The readers' rig with a scripted platform (`rig::Desk`, `scripted::Scripted`, built by the tests' rework) | a call answer no application gives, written by a test | real applications' answers, which recordings and the matrix give |

Every check is shown failing on a broken case before it is trusted: a recording with one `answer` removed must miss; one with a `take` reordered must depart in the exact replay; one with a hand-off's `send` removed must fail to load; a build that reads a new property must miss on an old recording; the mixer replay must fail on one PCM byte changed.

## 13. Decisions for Dickson

1. **Threads and work.** With recording on, each thread in section 3.9 writes its own lines under one lock per process; the hook thread puts each key's record in a ring of its own, which Core's shell drains when it next takes the hook's ring, with no wake added; the audio thread pushes its pass records into a ring of their own, which its delivery thread drains and writes; the speech side writes the hook's speech posts as it takes them; `verbatim-log` prepares the next segment and touches pages ahead; and the recording process, one process the guardian starts when recording is on, finalizes every log after the guardian's end and, at the `video` level, copies the screen on a thread of its own and joins the video (Dickson, 2026-12-09). No other thread is added. Recommended: as described. Approved (Dickson, 2026-12-09).
2. **How recording is enabled.** Ruled (Dickson, 2026-12-09): `--record <level>` and `--record-folder <path>`, parsed once by the guardian into one value that holds only valid combinations (section 3.10); no setting and no size cap. Nothing else needs a cap: a full disk stops a process's recording with a `stopped` line (section 8.2), and an end-to-end run is bounded by its scenario. Also ruled (Dickson, 2026-12-09): no default folder, so `--record` without `--record-folder` is refused. The levels' names, `detailed` and `video`, are Claude's (2026-12-09). Ruled (Dickson, 2026-12-09): no demo quality; every run uses one live encoding.
3. **Audio and the video.** Ruled (Dickson, 2026-12-09): the recording has two levels, and the suite runs at `video`, the recording with a video of the screen and Verbatim's audio, replacing the ruling that recording with audio is dropped; one recording process, `verbatim-recorder.exe`, which the guardian starts when recording is on and which outlives it until done, owns the whole recording, finalizing every log and, at the `video` level, copying the screen, feeding ffmpeg, joining the sound files and finalizing the video; the video and the recording's data start at the same instant; Verbatim announces the level at every Core generation's start, restarts included, and guardian.md's 1-second restart budget does not count it; videos are never saved into the repository by default. The synthesizer's chunks' audio is still not recorded, so the mixer is not re-rendered (section 3.6). Chosen by Claude (2026-12-09), for him to reverse: the audio is Core's tap writing a sound file per generation, which the recording process reads at its finalizing, over the audio streamed to it, since the files need no new link and survive either process's crash, and over loopback capture of the output device, since the suite's runs play to a null device that loopback cannot hear (section 7.5).
4. **Speech that differs from the recording.** Ruled (Dickson, 2026-12-09): any difference, rewording included, is a departure that forces a fresh recording, and is reported. Nothing to decide.
5. **The readers' logic tests.** Settled by the tests' rework, which moved the readers' tests onto `rig::Desk` and `scripted::Scripted` in `verbatim-reader-rules-rewrite` and deleted `readers.jsonl` (branch `worktree-agent-a528099aa990147b7`, not yet on main). Not a decision.

6. **The names.** Ruled (Dickson, 2026-12-09): "world capture" becomes "run recording", shortened to "recording" where nothing else could be meant, and "trace" stays, naming each reducer's inputs in order (section 3.5). The build names the committed file `<name>/recording.jsonl` and the flag `--keep-recording`, and the roadmap item and design.md's section are renamed with it.
7. **An extension host may write its recording.** An AppContainer host cannot write the recording's folder; Core's shell would grant the host's AppContainer the right to create files in that host's own subfolder of it, only in a run started with `--record` (section 3.10). This is a trust boundary. Recommended: the grant. The other option, the host's lines sent to Core over its pipe, adds a kind of message to Core's protocol, also his. Approved (Dickson, 2026-12-09), only in a recorded run.

Points where the design departs from a ruling of his, each for him to confirm or reverse; the reviewer raised each:

- **The replay of remote programs** (design.md "Remote operations in the replay", Dickson, 2026-11-28: the replay runs them by the ordinary-call path). A recording holds no calls for a program's reads, so a program the live run executed is answered by its recorded raw results when the current code builds the same program, and those results go through the current decoder; segments cut into calls replay by calls as ruled (section 3.1). Recommended: accept, since a recording of Verbatim's own run cannot answer a path it did not take. Accepted (Dickson, 2026-12-09).
- **Where the trace's lines go during a recorded run.**
  - The ruling (design.md "The trace"; Dickson, 2026-11-19 and 2026-11-28): every reducer always writes its own inputs into a ring of 64 MiB in memory, with a snapshot of its state every half window; the ring is dumped on demand or at a death. The trace and world capture are two levels of one recorder.
  - What the design does instead: in a run started with `--record`, each trace line is written into the recording's log on disk, and not into the ring; a dump after a death then reads the log's last lines. Outside a recorded run the trace is exactly as ruled.
  - Why: otherwise every input would be written twice, to the ring and to the log; and a recorded run holds every input from its start, so it needs no snapshots to be replayed.
  - Accepted (Dickson, 2026-12-09).

8. **A message telling each peer whether it records.** Approved (Dickson, 2026-12-09): Core's shell sends `Recording { folder }` or `NotRecording` as the first message on each child's pipe, once, since recording is fixed at the start (Dickson, 2026-12-09); a child has no command-line flag for it, so there is one path (section 3.10). Nothing to decide.

9. **No zip.** Recorded as Claude's (2026-12-09), following Dickson's ruling that recording is end-to-end only, through a folder, for now (2026-12-09): the harness reads the folder's `recording.jsonl`, which the recording process seals. One file for users comes with the user-facing design.

10. **Which process records.** Ruled (Dickson, 2026-12-09): one recording process, `verbatim-recorder.exe`, of the crate `verbatim-recorder`, started by the guardian only when recording is on, owns the whole recording at both levels and outlives the guardian until it is done; there is no separate screen-copying helper, and the guardian exits and releases the instance pipe as guardian.md 3 says, unchanged (section 7.3).

11. **No recording of extension modules yet.** Ruled (Dickson, 2026-12-09): no `modules/` folder and no line that names a module by its hash; what extensions' recording needs is decided with the extensions design (section 3.7, limit 19).

12. **Finalizing seals.** Ruled (Dickson, 2026-12-09): after finalizing the logs, the recording process merges them into the one `recording.jsonl` and deletes them, keeping them and saying so in `recorder.jsonl` if sealing fails; sound files are deleted once the join succeeds and kept only if it fails (section 7.3).

Recorded as Claude's (2026-12-09), for Dickson to reverse: one test replay that never stops early, answering a miss as a failed read and listing it, with CI failing the scenario on any miss or speech difference, in place of a separate exploration mode (section 4.2); `cargo xtask recording seal` removed, since finalizing seals by `seal_folder` (section 6.1); the recording process's panics ending it; the guardian's `AwaitingRecorder` phase, its 35 s and its answers in it; the folder's token, `recorder.jsonl.part` held with no sharing, and `--finalize` refusing while any log's process runs; the folder taken by `guardian.jsonl`'s `CREATE_NEW`; a failed open taken as ended only for `ERROR_INVALID_PARAMETER`; the harness waiting for `recorder.jsonl` before its job checks, and the agent's `KillProcess` gaining an end of one process alone; the harness's `READY_TIMEOUT` of 65 s for a recorded run; the world server's deletion and `verbatim-capture`'s; the epoch rule; the parse split below `Platform`; one lock per process; memory-mapped segments of 64 MiB; the runner's own markers file; the 1 ms budget; the completeness check in place of the honesty check over a world server; pipe messages' content written at receipt; remote programs' cutting, building and decoding made platform-neutral.
