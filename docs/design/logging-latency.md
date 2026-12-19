# Logging and latency in the rewrite: design

Status: reviewed 2026-12-07; rewritten 2026-12-10 against the code as it stands, in two parts. Part of the logging is built (section 1, "Built since the first review"). It designs the skeleton item "Logging and latency" (`docs/roadmap/skeleton.md`, the item of that name) and the protocol's change 20 built with it. It builds on the approved protocol design (`protocol.md`, beside this file): no supervisor or speech process, Core's shell launching the listener and outposts, the guardian (`books/dev/src/reference/adr/0010-the-guardian.md`) starting Core. Until the product phase, Core's process runs today's `verbatim-speech` in place of the speech reducer (skeleton.md, "The keyboard hook and today's `verbatim-speech` wired into the shells"); section 6 gives both.

The build is split (Claude, 2026-12-10):

- **Part A, built next,** needs no decision of Dickson's: the one logging setup per process with its files, levels and defect channel; one writer thread per process (section 3.4); Core's shell writing the reducer's decisions with their trace; the cause and one trace id carried from the hook or the event to the speech frames; the per-job figures, the ledger and the latency line in the log.
- **Part B, built (Claude, 2026-12-18):** the control protocol's fourteen new latency stages, a public contract, in version 8, and the control connection's own thread answering `Latency`. Two sub-items of the roadmap item are built elsewhere (section 9).

Terms used below:

- Trace: the work done for one cause, in every process, from a key, a reader's event, a speech mark or one of Core's own inputs, to whatever is said. Not to be confused with "the trace", the per-reducer ring of inputs (docs/roadmap/skeleton.md); this document writes "the input ring" for that ring.
- Trace id: a trace's name, `TraceId`: who began it and its number there, such as `listener-1.2:481` (section 3.7).
- Cause: where a trace began and when.
- Path: what Core hands the speech side with an utterance: its cause and the times and figures of the job that said it.
- Ledger: the latency record's one owner, which completes the record of each trace's first utterance from its path and the speech side's stamps, writes its line once to the log, and keeps the recent ones.
- Spent: a reader's account of the one worker job behind an answer or a check: when it began, how long it took, and the calls into the application it made.
- The writer: each process's one log-writing thread, `verbatim-log`, the worker of `tracing-appender`'s non-blocking writer (section 3.4).

Rulings applied: the item itself; one writer thread per process; the writer on `tracing-appender` and the trace in spans; the input ring's design (docs/roadmap/skeleton.md; its ring bound); control protocol version 5 as approved, with "a latency stage for the event queue" (skeleton.md 28), and the stages of section 4.5, thirteen approved as version 6, since shipped as version 6 with other content, so now version 8's, and a fourteenth approved on 2026-12-17 (section 9); the defect target failing an end-to-end run (testing.md 77); failures logged at debug by their taker (`books/dev/src/reference/adr/0005-calls-that-reach-another-application.md`, "A failed call says why", Claude, 2026-12-10); the recording's segments (`books/dev/src/explanation/design/recording.md`, "The format"); Core's waits (`books/dev/src/explanation/design/pump.md`); every crate's process and tier (CLAUDE.md, "NVDA provenance and tiers"). No NVDA behaviour is copied: NVDA has no latency record, and its log (`nvda/source/logHandler.py`) is not ported; step 2 of "How work is done" does not apply.

## 1. What the old code takes in and gives out

Listed mechanically from the code: every log target by grep of `target:` (`crates/**/*.rs`), every environment variable and setting by grep, every consumer of the latency line and records by grep of `verbatim::latency`, `LatencyRecord`, `stderr.log` and `RUST_LOG`, and every subscriber setup by grep of `init_tracing` and `set_hook`. Each row is mapped to this design (section), a roadmap item, or a reason it is not needed.

### Built since the first review, in the rewrite's crates

| Built input or output | Where | Becomes |
|---|---|---|
| Core's filter chain: `RUST_LOG`, else `settings.toml`'s level, each malformed one passed over and logged once as a warning | `Chosen` in `crates/verbatim-process/src/log.rs` | the one setup (section 3.2), which every process uses |
| Core's filter handed to every child as `RUST_LOG`, set before any thread starts | `main.rs` 97 to 107 | kept (section 3.2); the one setup reads it in each child |
| The decisions' levels (`Decision::severity`, written by `log::decision`), the child-end defect line (`log::child_end`, `end_is_defect`) | `crates/verbatim-core-shell/src/log.rs` | kept as the levels of section 3.4, the decision gaining its trace (section 7); its test `decisions_and_ends_take_their_severities` kept |
| The readers' log names, `listener` and `outpost-<generation>` | `crates/verbatim-core-shell/src/launch.rs` 89, 97 | kept, in the guardian's folder (section 3.3) |
| The guardian's subscriber, which replaces a malformed `RUST_LOG` with `info` and says nothing | `crates/verbatim-guardian/src/main.rs` 141 to 152 | replaced by the one setup, which passes the malformed filter over and logs it as a warning: today's silent `info` is a valid-looking value standing for a miss, which CLAUDE.md ("Design principles") forbids |
| `child::init_tracing`, `RUST_LOG` else `info`, a malformed one silently `info`, used by both readers' binaries and the old listener and outpost | `crates/verbatim-process/src/child.rs` 73 to 85; `verbatim-reader-windows/src/bin/listener.rs` 95, `outpost.rs` 138 | replaced in the rewrite's readers by the one setup; the old crates keep it until they are deleted (skeleton.md, "Today's Core and reader crates deleted") |
| The readers' root effects `Effect::Log(Option<TraceId>, &'static str)`, as handled, and `Effect::Defect(Option<TraceId>, &'static str)`, as a defect | `crates/verbatim-live/src/reader/shell.rs` 655 to 658; `books/dev/src/reference/adr/0005-calls-that-reach-another-application.md`, "A failed call says why" | unchanged: written through the one setup like any line |
| The reader's panic hook, on its main thread and every `verbatim-…` thread (the writer `verbatim-log` among them): a `tracing` defect line, then `report_error!("{name} panicked: {info}")`, then the process's end | `shell.rs` 316 to 325 | the one direct line of section 3.5 replaces both: a `tracing` line sits in the writer's channel and is lost at `end_without_detach`, and "name panicked: ..." is not the form `defect_lines` matches. The hook never waits for the writer (section 3.4, "Which ends write queued lines") |
| Core's panic hook: the same two lines, then the hook thread's end, or the handshake and a restart; a panic on Core's thread unwinds to `serve_to_end` | `crates/verbatim-core-shell/src/core_exit.rs` 1 to 13, 48 to 54 | the same direct line (section 3.5); the rest of the panic path unchanged |
| The speech frame's placeholder: `event_observed_at` always `None`, and the speech crate's own minted trace id | `crates/verbatim-core-shell/src/speech.rs`; `SpeechManager::say_as` in `crates/verbatim-speech/src/manager.rs` | filled from the utterance's path, and the trace id Core gives (section 4.5) |
| The control plane's `NO_RECORDER` answer | `Plane::request` in `crates/verbatim-control/src/plane/serving.rs` | stays until the input ring's dump (skeleton.md, "The trace") |
| Core's launch logs keyed by Core's own pid, pruned at each Core start | `main.rs` 125; `launch_log_dir` in `crates/verbatim-process/src/launch_logs.rs` | keyed by the guardian's pid and pruned once, at the guardian's start (section 3.3) |
| The synthesizer host's log `synth-<synthesizer>.log`, launched by the speech side, not Core's launch thread | `crates/verbatim-synth-hosted/src/lib.rs` 295 | kept, in the guardian's folder (section 3.3) |

### Inputs of the old app

| Old input | Where | Becomes |
|---|---|---|
| `RUST_LOG` | `verbatim-app/src/main.rs` 648 to 670; `verbatim-agent/src/main.rs` 85 | read by the one setup in every rewrite process (section 3.2); the agent is test tooling and keeps its own |
| `settings.toml`'s `log_filter` | Core only | `log_level`, one of five levels (section 3.2), its filter handed to every child |
| The suite's filter and its default | `verbatim-e2e/src/scenario.rs` | `VERBATIM_E2E_LOG`, a level or `debug` with categories, since a free filter could hide a line a run is judged by; the default is the `input_output` level's filter (section 3.6) |
| `VERBATIM_CLOCK_OFFSET_US` | `verbatim-process/src/clock.rs` 28 | kept: the guardian hands it on first (books/dev/src/reference/adr/0010-the-guardian.md) |
| The ledger's calls: `key_pressed`, `event_observed`, `event_received(EventTiming)`, `reduced`, `speech_requested` | `verbatim-app/src/latency.rs` | one call, `said(utterance, Path)`, with the whole event side (section 4); the old rule that freezes "the message the speech came from" goes, since the path is made by the job that said it |
| `LastKey`, the hook's last key, in an `AtomicU64`: Unix-epoch microseconds on the run's clock shifted left one bit, the low bit "typed", zero before the first key | `verbatim-input-windows/src/ports.rs` 47 to 75 | kept as the hook thread's one value, unchanged in format; its read parsed into a type whose "no key yet" is a variant (section 4.4) |
| `EventTiming { raised_ms_ago, observed_at_us, listener_handled_at_us, listener_written_at_us }`, `hop_us` | `verbatim-model/src/protocol/mod.rs` | `observed_at_us` is `Tell.at`, which exists; the listener's handling is the check's `Spent` (section 5); `raised_ms_ago` and the write stamp: not needed, since no stage has used them since control protocol version 5 removed the stages they fed |
| The old app's `TraceId`, minted by a counter of each process | `say_as` and the earcon paths (`verbatim-speech/src/manager.rs`) | section 3.7's `TraceId`, which each call is given |
| `SpeechEvents` callbacks | `verbatim-speech/src/events.rs` | kept in the skeleton, feeding the ledger; the speech reducer's own inputs from the product phase (section 6) |
| `Input::ErrorLogged` from `ErrorSoundLayer`, every error logged in Core's process playing the error sound | `verbatim-app/src/error_sound.rs` | built in part A, by this item: the layer in Core's setup posts `Item::ErrorLogged` to Core's thread, whose shell plays the error indication, with no input to Core's reducer; the rule approved in the parity ledger (`docs/parity/system.md`, "The error sound") |
| `Request::Latency { last_n }`, `SubscribeSpeech`, `SubscribeEvents`, `DumpRecorder` | `verbatim-control/src/protocol.rs` | `Latency` in part B (section 4.5); the speech frames in part A; `DumpRecorder` with the input ring's dump |
| `cargo xtask measure` and `trace scenario` flags and environment | `xtask/src/perf.rs` | `measure` removed with the old app's code; `trace scenario` kept, in the same file; `CARGO_TARGET_DIR` is its own skeleton item |
| The measure set, `measure_` scenarios | `verbatim-e2e/src/scenarios/measure.rs` | removed with the old app's code |

### Outputs of the old app

| Old output | Where | Becomes |
|---|---|---|
| Target `verbatim::defect` and panic lines | `verbatim-model/src/lib.rs` 182; `verbatim-e2e/src/artifacts.rs` 452 to 458 | the `defect` line (section 3.5) |
| Target `verbatim::remote_fallback` | `verbatim-model/src/lib.rs` 190; `artifacts.rs` 470 | the `uia-classic-fallback` line, where a reader falls back from a remote program |
| Target `verbatim::latency` | `latency.rs` 436 | `latency!`, an `input-output` line (section 4.3) |
| Target `verbatim::stage`: the listener's command hop, the supervisor's two pong hops, the synthesizer host's request and audio | `verbatim-listener`, `verbatim-supervisor`, `verbatim-synth-host` | the host's two kept with the host, as routine detail about synthesizers; the other three go with their crates: an ask's two crossings are stages of the line (section 4.2) |
| Target `request_hop` | `verbatim-app`, `verbatim-supervisor` | go with their crates; the same crossings, per ask, in the line |
| Targets `verbatim::speech`, `verbatim::audio`, `verbatim::synth::onecore` | their kept crates | the speech, audio and synthesizers categories |
| Core's standard error, kept by the harness as `stderr.log` | `STDERR_FILE_NAME` in `scenario.rs` | the launch's `verbatim.log`, the guardian's, Core's and the recording process's (section 3.3); `stderr.log` keeps what the guardian says before that file is made |
| Colour codes | `tracing_subscriber::fmt()` defaults | none: the one setup writes `with_ansi(false)`, as Core and the guardian already do |
| `logs\<pid>\` per launch, ten kept | `launch_log_dir` in `verbatim-process/src/launch_logs.rs` | kept; keyed by the guardian's pid (section 3.3) |
| Old child log names `listener.log`, `outpost-<image>-<pid>.log`, `outpost-<pid>.log`, `outpost-spare-<n>.log` | `verbatim-supervisor/src/process.rs` 75 | `listener.log`, `outpost-<generation>.log`, as built |
| The latency line, its grammar and its last-key sentence | `latency.rs`; inspect.md | kept with new stages (section 4.3) |
| `LatencyRecord`, `LatencyStage`, `LatencyStageKind` (version 6's eleven kinds), `ReplyPayload::Latency` | `verbatim-control/src/protocol/latency.rs` and `verbatim-control/src/protocol.rs` | part B: version 8 (section 4.5) |
| Frames `Speech { trace_id, event_observed_at, queued_at }`, `SpeechStarted`, `SpeechEnded`, `Sound`, `SpeechPaused`, `Event { trace_id, at, .. }` | `protocol.rs` | same frames, each time a `Time`; `trace_id` is the trace id's text and `event_observed_at` the cause's time (section 4.5) |
| The ledger's ring: 256 timelines, 1 MiB, the owed timeline kept from eviction | `latency.rs` | at most 256 live records, the oldest leaving unwritten past that, and the last 100 finished ones, with no bound in bytes (section 4.4) |
| `stages.txt` and `TOTALS` | `perf.rs` | removed with `cargo xtask measure`: nothing in the repository parses the line |
| CI's upload of `target/debug/logs/` after a failed unit-test job | `.github/workflows/ci.yml` | unchanged: a test launches with no guardian, so its children's logs stay under its own pid |
| The `crossing` example's child log | `parent` in `verbatim-process/examples/crossing/parent.rs` | unchanged, under its own pid |
| The harness's defect check, fallback check, a trace's lines across every log, the latency report from speech frames, `measure-truth.jsonl`, the check that `listener.log` exists, an outpost's log found by name | `artifacts.rs`; `scenario.rs`; `speech.rs`; `measure.rs` | kept when the harness moves onto the rewrite, an outpost's log found by its assignment line (section 3.6), except `measure-truth.jsonl`, removed with the measure set |
| `verbatim-inspect latency`, `watch-speech`, `watch-events`, `dump-recorder` | `verbatim-inspect/src/main.rs` | unchanged commands over the same frames |
| Flight dumps | `verbatim-app/src/flight_dump.rs` | the input ring's dump (skeleton.md, "The trace") |
| The documents: inspect.md, measuring.md, e2e.md, performance.md's latency figures, verbatim-app.md (the ledger), verbatim-control.md, verbatim-e2e.md, verbatim-process.md (the launch logs), verbatim-synth-host.md, troubleshooting.md, testing.md 77 | | each rewritten with the build that changes what it describes: verbatim-process.md and verbatim-core-shell.md with part A, verbatim-control.md and inspect.md with part B |

No old input or output these greps found is left unmapped. Three go with no replacement, each with its reason above: `raised_ms_ago`, the listener's write stamp, and the pong hops' trace lines.

## 2. What each record holds

| Record | Holds | Never holds |
|---|---|---|
| The input ring, per reducer (docs/roadmap/skeleton.md), and the run recording when on (`books/dev/src/explanation/design/recording.md`) | every input of the reducer as it arrived, with its time, the times inside it included (a key's `at`, a tell's `at`, an answer's `Spent`) | the latency record's durations |
| The log, per process | Core's decisions, each process's lifecycle (start, ready, launch, assignment, exit code, stall), defects, fallbacks, one latency line per trace; routine detail at `debug`, such as a reader's line per event's arrival | at `info`, nothing per input and no text a user typed, read or heard |
| The latency record, the ledger's | while live, an utterance's path, its text, and the stamps of the stage it has reached; once finished, its `LatencyRecord`: its trace, three moments, its wait behind earlier speech and its stages | once finished, the text, the last key and any other stamp |

The log's lines of each event's arrival are diagnostics, written when the events category is switched on: the record of inputs is the input ring's and the recording's.

## 3. Logging (part A)

### 3.1 One setup in every process

`verbatim_process::log::start(process, handed, chosen)` is called first in every process once its command line is parsed: the guardian, Core, the listener and each outpost, the synthesizer host, and the recording process (`books/dev/src/explanation/design/recording.md`, "The recording process"). It installs the subscriber and starts the writer. `process` is the name every line carries and the log file takes: `guardian`, `core-<generation>`, `recorder`, `listener`, `outpost-<generation>` or `synth-<synthesizer>`. Core and each reader make theirs from the `--generation` on their command line, and refuse to start without one (Claude, 2026-12-17). `verbatim-agent` is test tooling and keeps its own.

### 3.2 Levels, categories and filters

- Every log call is one of `verbatim-log`'s ([its guide](../../books/dev/src/reference/crates/verbatim-log.md)), which lists the calls, the levels and the categories; Clippy refuses `tracing`'s macros.
- A user chooses one of five levels, `settings.toml`'s `log_level`, each writing what the one before it writes and more:
  - `disabled`: nothing;
  - `info`, the default: defects, errors, warnings, and starts, stops and launches;
  - `debug_warning`: what went wrong and Verbatim coped with, such as every failed call into an application, logged once by the place that takes it (`books/dev/src/reference/adr/0005-calls-that-reach-another-application.md`, "A failed call says why"), Core's unusual decisions, and a UI Automation remote operation that fell back to classic calls;
  - `input_output`: gestures, the text spoken, menus and boxes shown, and the latency line;
  - `debug`: routine detail.
- What each call is for:
  - an error is a defect of Verbatim's own or a failure it cannot recover from; one in Core's process plays the error sound;
  - a warning is Verbatim's own environment failing in a way that is not routine: a malformed filter, an unreadable settings file, a stall, a log file or recording segment that could not be made;
  - an application's failure is never above `debug_warning`, since such failures are routine in real applications;
  - at `info`, no line holds text a user typed, read or heard, a parse error's message included, which can quote what it read (`json_error`), and none is written per key, event or utterance (the security model's L3), so a log can be shared.
- Every call names a category, the part of Verbatim it is about. At a level, a category narrows routine detail alone: `debug` writes the general category's. A filter switches another's on by adding it to a level's, such as `warn,verbatim=debug,verbatim::uia=trace`; a category alone, `verbatim::uia=trace`, writes that category's lines and no others.
- The filter: `RUST_LOG` when it is set and parses, in `tracing-subscriber`'s syntax; else, in Core, the level's. Each passed over is logged once as a warning holding its text, a `log_level` that names no level read as `info`. Third-party crates are written at `warn`.
- Core sets each child's `RUST_LOG` to its filter's text before any thread starts, so one setting governs every process (Claude, 2026-12-07).
- A line has one form in every process, so that the files merge by time: the UTC time in microseconds, the process, the level's word, the category, the trace id in brackets or `[-]`, the message, then the fields:

`2026-12-17T09:52:33.590112Z outpost-7 debug-warning uia [listener-1.2:161] a property's read failed; it is sent as failed id=Description why=Busy`

- The level's word is one token, and a defect and a fallback have their own, `defect` and `uia-classic-fallback`, which the harness matches. Control characters in a message or a field are escaped, so an event is one line.

### 3.3 Where each log goes

| Process | Log |
|---|---|
| The guardian | `<folder>\verbatim.log`, which it opens for appending once its launch holds the instance and the folder is made, and makes its own standard error for the rest of its life |
| Core | `<folder>\verbatim.log`, the standard error the guardian passes it (books/dev/src/reference/adr/0010-the-guardian.md), so one file holds the guardian's and every Core generation's lines, however Verbatim was started |
| The listener | `<folder>\listener.log` |
| An outpost | `<folder>\outpost-<generation>.log`; it starts unassigned, and its info line at `Assign`, `the outpost has its program`, names the program's file as `exe`, in quotes when its name holds a space, and its run, its `pid` and when it was `created`: `exe=notepad.exe pid=29864 created=134`. The name is read once, through the process handle the outpost holds and its recorded calls, so a recording holds the read. One that Windows does not give is written `<unread:code>`, and the outpost goes on |
| A synthesizer host | `<folder>\synth-<synthesizer>.log`, launched by the speech side in Core's process (`verbatim-synth-hosted/src/lib.rs` 295) |
| The recording process | `<folder>\verbatim.log`, the standard error the guardian passes it, as Core's (`books/dev/src/explanation/design/recording.md`, "The recording process") |

- The folder is `logs\<guardian's pid>` beside the executables. The guardian creates it and prunes the older launches (`KEPT_LAUNCH_LOGS`, ten, unchanged) once, as its launch becomes the guardian (books/dev/src/reference/adr/0010-the-guardian.md, "Decisions"), and hands it to each Core generation in a variable of Core's launch environment, `VERBATIM_LOG_FOLDER`, beside `VERBATIM_CLOCK_OFFSET_US`. Reason: the guardian's page has no pid field, and the environment carries the facts fixed for the guardian's whole run, while a fact that can change between generations goes on Core's command line, as `--extensions-off` and the recording's arguments do (`books/dev/src/explanation/design/recording.md`, "Enabling a recording").
- The variable's value is `folder:` followed by the path, or exactly `unmade` when the guardian could not create it, so no path can be read as `Unmade`. Core's setup parses it once at start into `LogFolder::Folder(PathBuf) | LogFolder::Unmade`, and refuses a missing or malformed value as a start failure, as it refuses malformed recording arguments (`books/dev/src/explanation/design/recording.md`, "Enabling a recording"). Core no longer calls `prepare_launch_logs` (`main.rs` 125). `child_log_handle` (`verbatim-process/src/launch_logs.rs`) takes the folder from the setup's one value, so the readers' launches and the synthesizer host's alike write there; a process with no guardian (the old app, a unit test, the `crossing` example) resolves it from its own pid, as today.
- Every file is opened for appending alone (`append_to` in `launch_logs.rs`), shared for reading and writing and not for deleting, so a person, the harness or an antivirus program can read or copy it while Verbatim runs. A child's is passed as its standard error and closed in Core once the child has inherited it (`spawn_contained` in `launch.rs`). Generations restart with each Core, so a name can recur within one folder; appending keeps both.
- Three processes write `verbatim.log`, so each line reaches it in one write, which Windows appends whole: the writer writes a line at a time, and the panic line and `report_error!` format theirs first.
- A launch has no log until it is the guardian: one that is refused, declined or fails says why on the standard error it was given, and neither makes a folder nor removes one, so that repeated launches never remove the log of an earlier crash. One that fails says the same in a message box, since that standard error closes with its console or has none (books/dev/src/reference/adr/0010-the-guardian.md, "Decisions"). What a launch meets before it is the guardian, such as the Verbatim it replaces, goes to that standard error as it happens, and is kept (`Met` in `verbatim-guardian/src/launch.rs`) and begins its log, so those lines carry the time the log started.
- Where the folder cannot be made or `verbatim.log` cannot be opened, the guardian warns of it and writes its whole log on the standard error it was given.
- A log is one file from its process's start to its end, with no limit of size or age, and nothing is deleted during a run; the last ten launches are kept.
- The writer's queue is bounded in lines, `LINES`, 16,384. Past it a line is dropped, whatever it says, and counted, with each line whose write failed. Each process writes the count at a deliberate end, in its closing line, `the log ends dropped=N`. Reason for the figure (Claude, 2026-12-17): the queue's slots, 32 bytes each, are committed as the log starts, so the crate's own 128,000 cost 4 MiB in every process and 16,384 cost half of one, and the writer takes a line from the queue every 3 microseconds or so, so the queue fills only when a process logs faster than that for more than 16,384 lines together.

### 3.4 The writer, `verbatim-log`

- Each process has one writer thread: `tracing-appender`'s non-blocking writer in lossy mode, its worker named `verbatim-log` and the one thread that writes the log file. The subscriber formats a line on the thread that logs and hands it to the writer's queue. Reason: no root may block on I/O (CLAUDE.md, "Design principles"), and a file write can block on a full disk, an antivirus scan or the harness copying the file.
- The recording's segment work (`books/dev/src/explanation/design/recording.md`, "The format") cannot go on the writer's queue, which carries lines only. A segment thread of its own in each process, started only in a recorded run, makes, touches and unmaps a log's segments ahead of need, so no reducer appending to the recording waits on the file system.
- The guardian takes the writer too, so its thread, which judges Core's hangs, never blocks on a log write: a guardian whose own log write stalled would judge a hang late exactly when the disk is slow.
- What a reducer pays per line: the format, a few microseconds, and one channel send, which wakes the writer when it sleeps. At `info`, no process logs anything per key, event or announcement. The hook and audio threads log only defects, and capture no backtrace (containment.md 48).
- Core's shell writes the reducer's `Effect::Log(Option<TraceId>, Decision)` (section 7) under its trace, each as `Decision::severity` says: `Defect` and `Malformed` as defects; `ManyHeld` as a warning; `Ended` and `Exited` as information; a miss or a limit met, such as `GaveUp`, `NoObject` or `DialogTextCut`, or an event let go because a read failed, as handled; every other decision, `Entry` and `Runs` among them, as routine detail. It writes each gesture as `input <gesture>` for the reducer's `Effect::Gesture`, on the key's trace. A child's end is logged as a defect for `Deliberate(Malformed)`, `Deliberate(Defect)`, `Deliberate(Panicked)`, `Crashed` and `Unknown` (`log::child_end`), so a reader's native crash, which leaves no line in its own log, still fails a run.
- Which ends write queued lines: a deliberate end, and only it. `log::finish()` queues the closing line and drops the writer's guard, whose drop waits for what is queued to be written, at most 1.1 seconds: 0.1 for a full queue to take its shutdown, then 1 for the writer. When the first runs out the crate says so with `println!`, which would wait without limit where standard output is the stalled log, as a reader's is, so `finish` takes the process's standard output away first. It takes the `Quit` token that `recorder::quit()` returns, so a recording's `stopped` line comes first (`books/dev/src/explanation/design/recording.md`, "The format"). It is called on the thread that decides the end: a reader's clean end and its end at a defect, on its main thread; Core's quit or replacement and the end of its GUI's loop, on Core's thread; every end of the guardian once its log has started, on its main thread, but the Windows session's, on its own thread inside its window's procedure, which has 5 seconds (books/dev/src/reference/adr/0010-the-guardian.md, "Decisions"); the recording process's and the synthesizer host's, on their main threads. It is never called by `end_without_detach`, a panic hook, the hook thread or the writer, so none of them waits for the writer. Every other end (a panic, a crash, a start failure, an end by force) writes only its direct line, if any: the panic line (section 3.5) or `report_error!`'s. Core's end after a panic does not call it, since the writer may be the thread that panicked.
- Whose log must have a closing line: a parent says it of a child in the log, `a process ended deliberately process=<name>` (`log::ended`), so that a child whose last lines were lost is still found out: Core of each reader whose exit code is of an end that calls `log::finish`, and the guardian of a Core that stopped. The guardian and the recording process have no parent in the log, so the harness requires theirs itself: the guardian's when it exited with 0, and with it the recording process's when the run recorded (`artifacts::known_ends`). Nothing asks it of the synthesizer host, which Core's job can end by force at any point of its own end.

### 3.5 The defect channel, and the panic line

Unchanged as a contract: any `defect` line, or a Rust panic line containing `' panicked at `, in any of a launch's logs fails the scenario after its body (`artifacts::defect_lines`). Added: an end line whose count of dropped lines is above zero fails it too (section 3.6). New producers: the reducer's `Decision::Defect` and `Malformed`, the child ends above, the guardian's 2-second bound (protocol.md, change 18), a `Spent` that does not parse and a stamp earlier than the one before it (section 5).

The panic hook writes one line itself, straight to standard error with one blocking write, not through the channel: the process may end before the writer runs again. The line is `thread '<name>' panicked at <file>:<line>:<column>:` followed by the message, which `defect_lines` matches, where the runtime's own line has the thread's id after its name and is not matched, so every process of Verbatim's installs a hook; the guardian's and the synthesizer host's writes this line and no more (`log::write_panics`), and the panic goes on as it would. It is formatted with the line's UTC time into one buffer and written with one write, so the guardian's and Core's lines in one file never split it. It replaces both of today's lines in each hook, the `tracing` defect line and "name panicked: ...". It is written on every thread, the keyboard hook's and the writer's included. What was queued and not yet written when a panic ends the process is lost, whichever thread panicked (section 3.4, "Which ends write queued lines"; Limits).

### 3.6 What the harness does with logs

- It runs a scenario at `input_output`, the filter taken from `Level`, so a run's log keeps its gestures, its spoken text and its latency lines. `VERBATIM_E2E_LOG` names another level, or `debug` with categories, parsed as a `Selection`; any other value fails the launch. The lines it judges, defects and fallbacks, and those its checks read a fact from (`verbatim_log::READ`), are added to either (`Selection::filter_with_judged`), so no value hides them.
- It collects every file of `logs\<guardian pid>\`, and the standard error the guardian was launched with as `stderr.log`, which holds what its launch met, such as the Verbatim it replaced, why a launch failed, and the whole log where its file could not be made. It fails the run on every defect and panic line, on every fallback line, and on an outpost given a program Verbatim was told to ignore.
- It fails the run on a closing line whose count is above zero, and on a process that ended deliberately with fewer closing lines than such ends (`artifacts::end_problems`; section 3.4).
- It also fails the run on a defect, an error, a warning or an information line that holds the run's own random text, which names its documents and windows (`artifacts::content_lines`).
- A failed step's report shows the lines of its trace, by the id in their brackets (`artifacts::failure_lines`). Every process's lines about the trace carry it (section 3.7).

### 3.7 One trace id, in spans

- One type, `TraceId` (`verbatim-model/src/trace.rs`), names a trace in a line, a message, a recording and a control frame by one text, such as `listener-1.2:481`: the process that began it, with its generation, then its number there. A reader's generation is its Core's, then its own among that Core's children, so no two processes of a launch share an origin. An id only labels: no rule decides what is spoken by one.
- Each origin counts its own. A reader gives every event Windows delivers an id, first thing in its callback (`EventTraces`), and the tell carries it. Core begins one at a key, a speech mark, a timer, a late answer, a child's start or end, a ping, a barrier, a dump, and its start and exit sounds (`Queue::begin_trace`), and an error sound takes the id of the line that raised it. A dropped event leaves a gap in the numbers.
- Every tell, `Ask` and `Ping` requires one, and so do a job, its blocking work, its effects and its utterance, so an event's id is on the listener's lines, Core's, the outpost's it asks and the latency line.
- The pump runs under the oldest event the limiter holds, or a trace of Core's when it holds none. Work that goes on from another trace's, the pump with its other events or the trace begun for a late answer, a timer or a mark, logs `Decision::Joined` once, naming the others.
- A thread writes lines about a trace inside a real `tracing` span that `verbatim_log::under` opens for one piece of work, of one of five kinds: `event`, a reader's callback; `job`, a reader's worker or its registration thread; `effect`, a main thread making one effect; `speech`, the lines about an utterance on the queue, mixer and delivery threads and the ledger's; `synthesis`, one utterance's, in Core's process and in the synthesizer host. No caller passes the id to the line, and a line outside any span shows `[-]`.
- The spans' target, `verbatim::trace`, is added to every process's filter, so a narrow `RUST_LOG` keeps the ids; `off` alone writes none. The layer `Traces` (`verbatim-process/src/log.rs`) parses a span's id once, as it is made, for the line's form and for the error hook.
- Core's reducer logs through effects that name the trace (section 7), since its effects are its only output. A decision about a reader itself, or a request whose record is gone, names none.

## 4. Latency

### 4.1 The trace and its cause (part A)

```rust
// verbatim-model, vocabulary tier
pub enum Began {
    Key(Time),                                           // the hook saw a key: the key's `Press.at`
    Event { at: Time, check: Check },                    // a reader received an event: `Tell.at`, and the listener's check of it
    Mark(Time),                                          // speech reached a mark: `SpeechProgress::Mark.reached`
    Core(Time),                                          // one of Core's own inputs: a due, a late answer, a child's start or end, Core's start: the step's time
}

pub enum Check { Checked(Worked), Unchecked }            // `Unchecked`: an outpost's tell or the listener's MSAA tell, which no worker checks

pub struct Cause { trace: TraceId, began: Began, stepped: Time }   // `stepped`: the step that took the cause's input
```

- One owner: an event's id is its reader's, carried by its tell; every other input's is the reducer's, from a counter beside the queue's `last` (`Queue` in `queue.rs`).
- The caller of the one queueing call names the cause: `Shared::queue` (`machinery/reducer/calls.rs`) and `arrive` (`machinery/reducer/arrivals.rs`) take a `Cause`. `Cx::queue` (`machinery/cx.rs` 328), a job's own call, passes the running job's cause; every call the reducer makes while stepping an input (`item`, `fired`, `result`, `end_generation`, `pressed` and the rest) passes a new cause made from that input, whatever job is at the front. So a listener's `Process` item stepped while the focus job awaits an answer begins its own trace. A key that only passes, or a `Deferred` stroke, queues nothing and begins no trace. A cause is never changed after it is made; `join` takes it from its caller, unlike `latest_key`, which `join` reads from the queue's `newest_key` (`Queue::join` and `Queue::forget` in `queue.rs`).
- Every variant of `Began` names what its time is, so no cause has a missing time. `Event.at`, held today by Core's `Event` and read only by the tests' probe (`machinery/event.rs` 23, 91; `features/probe.rs` 136), moves into the cause: `Event` loses it, and the probe reads the running job's cause. The check's `Worked` likewise: Core's parse of a tell (`event.rs` 124) takes the `Worked` out of the check into the cause, and `Event.checked` (`event.rs` 28) holds the check without it: Core's own `Found { probe, keyboard_focus, kept }` on today's one `Checked`, and change 16's parsed check once that is built (section 5).
- `Pressed` keeps `Press.at` for the key's release timer, used in the step and not kept.
- With Core's pump: an MSAA tell's cause is made at its arrival step and kept beside the tell in `Unsorted`'s limiter entry; each `Drained` variant carries the cause of the tell it was chosen from, and the reducer joins the entry with it; a tell the limiter drops or merges takes its cause with it. A job of `cx.queue_after` or `cx.run_ahead_after`, the fake focus among them, begins its own trace, `Began::Core` at its timer's step. No new mechanism: a field beside the tell, and one on `Drained` (`books/dev/src/reference/crates/verbatim-core-rewrite.md`, "Traces and paths").

### 4.2 What the reducer adds, and the path (part A)

The figures of the running job go on its `Turn` (`Turn` and `Asks` in `queue/turn.rs`), the started entry's state that the job and the reducer share; the waiting entry holds only what it has before it runs:

```rust
struct Waiting { /* as now */ cause: Cause, joined: Time }                  // `joined`: the step that queued it
struct Turn    { /* latest_key, key, job, at, run */ cause: Cause, joined: Time, ran: Time, asks: Asks }   // moved from `Waiting` at start; `ran`: the step it began running
struct Asks {
    answered: u32, calls: u32,              // requests answered, and the calls their worker jobs made
    starting_us: u64,                       // waiting for a reader to start before a request could be sent
    to_readers_us: u64, reads_us: u64, from_readers_us: u64,
    unanswered: u32, unanswered_us: u64,    // requests that ended with no answer: a reader's end, a withdrawal, a hung window
    work_us: u64,                           // blocking work
    sleeping_us: u64,                       // the job's timed waits, `cx.sleep`
    running_others_us: u64,                 // a drain that runs the queue inside the job's turn
}
pub struct Unsaid { cause: Cause, joined: Time, ran: Time, asks: Asks }
pub struct Path   { unsaid: Unsaid, said: Time }   // made only by `Unsaid::said(self, now)`, which Core's shell calls as it applies the `Say`
```

`Front.turn` is written out as `Rc<RefCell<Turn>>` so that the shared-state ratchet counts it (`Front` in `queue/turn.rs`); these fields join that one counted record and add no shared record of their own.

- The reducer alone writes `Asks`, as it delivers to the running job, as it writes the rest of the queue's bookkeeping (state.md 9). Each figure is derived from a time the reducer already holds, so no time is held twice:
  - Waiting for a reader to start: an `Out` made while its reader starts carries the asking step's time in `sent` until `send` overwrites it (`Shared::ask`, `Shared::post_own` and `Shared::send` in `reducer/requests.rs`); `send` adds `now - sent` to `starting_us` just before it does, for an `Out` whose owner is `Owner::Front` (`Owner` in `links/out.rs`), whose turn it reaches; a request a record or the reducer owns has no job's figures. No `asked` field is added. The other figures likewise count only `Owner::Front`'s requests.
  - An answer with `Spent::Worker(Worked { began, took_us, calls })`, stepped at `now`: `to_readers_us += began - sent`, `reads_us += took_us`, `from_readers_us += now - (began + took_us)`, `answered += 1`, `calls += calls`. With `Spent::NoWorker`: `answered += 1`, and its whole `now - sent` into `to_readers_us`, since nothing splits it.
  - A request ended with no answer: `now - sent` into `unanswered_us`, `unanswered += 1`.
  - Blocking work: `now - began` of `Waits::Work { began }` (`Waits` in `queue/run.rs`), the work's own start, into `work_us`; `Waits::take_work` (`queue/run.rs`) returns that start beside the number and the delivery, since it replaces the wait as it takes it.
  - A sleep: `now - slept_at` of `Waits::Sleep { due, slept_at }` at its timer's step into `sleeping_us`. `Waits::Sleep` carries `slept_at` (`machinery/queue/run.rs`). The name is not `began`, which in `Waits` means a chain's start (`queue/run.rs`).
  - A drain that runs the queue, today's run of what's pending: the `Paused` record `Queue::hold` pushes (`queue.rs`) gains `paused_at: Time`, and `now - paused_at` at the resume goes into `running_others_us`. Not on `Waits::Paused`, which lasts only until the poll ends (`reducer/runner.rs` 158 to 166). The entries run in it are their own fronts, with their own traces and figures. A drain that runs nothing makes its asks as the caller's (`books/dev/src/explanation/design/pump.md`, "The drain"), so they count in the caller's ask figures.
  - The chain's start that `Waits::Answer`, `Waits::CaretPass` and `Waits::Nothing` hold (`Waits` and `Waits::answered` in `queue/run.rs`; `reducer/runner.rs` 224 to 231; `reducer/check.rs` 161) is a different fact, the start of a chain of requests that the chain's one due is counted from, and no figure here reads or repeats it.
  - An answer to a ticket a record keeps queues a result entry that begins its own trace; its figures are not carried (Limits).
- At `say`, the reducer makes `Unsaid` from the running turn and emits `Effect::Say(CallerUtteranceId, KeySeq, Speech, Unsaid)` (`Effect` in `reducer/inputs.rs`). Core's shell completes the `Path` with `said` as it applies the effect, after the step returns. The turn's figures go on accumulating for any later utterance of the same job.
- Every Core stamp but `said` is a step's `now`, read before the step runs (`Reducer::step` and `Shared::begin` in `reducer.rs`), so a step's own work shows in the stage after its stamp.
- Each difference is taken by `Time::since(earlier) -> Result<u64, Backwards>`. A `Backwards` breaks the shared clock's contract: it is a defect line, and the job's figures are marked spoiled, so its record writes no line; nothing is clamped to zero.
- The event side's stages, each a difference of two stamps on one clock, adding up exactly from the cause to the speech queued:

| Stage (label) | From | To | When present |
|---|---|---|---|
| hook to Core | `Began::Key` | `stepped` | a key's trace |
| waiting in the listener's queue | `Began::Event.at` | the check's `began` | a checked event |
| the listener's check (n calls) | the check's `took_us` | | a checked event |
| reader to Core | the check's end, or `Began::Event.at` for an event no worker checked | `stepped` | a reader's event |
| mark to Core | `Began::Mark` | `stepped` | a mark's trace |
| earlier in the trace | `stepped` | `joined` | the saying job queued by an earlier job of the trace |
| waiting in Core's queue | `joined` | `ran` | always (the approved version 5 stage) |
| waiting for a reader to start | `starting_us` | | an ask made while its reader started |
| to the readers (n asks) | `to_readers_us`: from the asking step, its own remaining work included, to the reader's worker job | | an answered ask |
| reads (n calls) | `reads_us`: the worker jobs' own time | | an answered ask |
| back from the readers | `from_readers_us` | | an answered ask |
| asks never answered (n asks) | `unanswered_us` | | an unanswered ask |
| blocking work | `work_us` | | blocking work |
| sleeping | `sleeping_us`: a caret pass's `cx.sleep` and any other | | a job that slept |
| running other jobs | `running_others_us` | | a drain that ran the queue |
| reducer | `said - ran`, less the eight above | | always: the saying step's work and every step of the job between its waits |
| to speech | `said` | the speech side's queue stamp | always |

The table holds seventeen event-side stages, three of them version 6's (hook to Core, reducer, to speech) and fourteen new in version 8. The wait in the listener's queue is a stage of its own because inside "reader to Core" it reads as a slow pipe, when the event waited behind a slow call into another program.

### 4.3 The line (part A)

One line per trace, for its first utterance, written by `latency!` at `input_output`, since it holds the text spoken, when the device's clock passes the first frame, or, with no clock, when the device takes it, or when the utterance ends first, as today (inspect.md). Its grammar is the old builds':

`12.3 ms for "Voice combo box": 9.5 ms to speech and 2.8 ms to sound, not counting 0.4 ms waiting behind earlier speech. Event: hook to Core 0.1, waiting in Core's queue 0.0, to the readers 0.3 (1 asks), reads 8.6 (36 calls), back from the readers 0.2, reducer 0.1, to speech 0.2. Speech: synthesis 0.6, leading silence 0.1, mixer and device 2.0. From the last key to speech 9.5, a key that typed nothing.` with `[listener-1.1:17]`, its trace, before it.

- A count is in parentheses with no comma, "(n calls)" or "(n asks)", so a stage list splits at ", ".
- The rules kept: time waiting behind earlier speech is reported and not counted; a stage the announcement did not pass is left out; one line per trace, for its first utterance said; the last-key sentence, measured whatever trace the speech came on.
- "Reducer" changes meaning from the old app's (one reader message's reduction) to the saying job's own steps, so the two builds' figures for it do not compare.
- The line is made from the record of section 4.4, with the text and the last key beside it (`finish` and `line` in `latency.rs`), so it holds no time or stage of its own. To speech is from `began_at` to `speech_queued_at`; the wait is `waited_us`; to sound is the rest of the time to `audio_started_at`; the labels and counts are those of the stages' kinds.

### 4.4 The ledger (part A)

- One owner of the latency record: the ledger, in Core's process. It holds each utterance's record from its `Say` until its line is written or the utterance ends, at most 256 live records, the oldest leaving unwritten past that (Claude, 2026-12-10).
- Each record's life is one value: `Said { path } | Queued { path, queued, last_key } | Started { .. } | Playing { .. }`, the speech stamps held in the variant reached, replacing the old ledger's flags; a record leaves at its line. An utterance cut, dropped as stale or failed before its first frame drops its record with no line.
- With an utterance's line, its finished `LatencyRecord` joins the last 100 finished, the oldest leaving past that (Dickson, 2026-12-18). So each is of the first utterance of a trace, kept once its first frame has played, even if it is cut later, and it holds nothing of what was said. What has no record is what has no line, which inspect.md lists. It is kept whatever level the log is at.
- One line per trace: the ledger keeps the newest 256 traces measured, and an utterance of one of them is not measured again. Each reader numbers its own traces, so no order of two numbers says which spoke first.
- A device clock's time that cannot be placed on the run's clock leaves the utterance no line, with a warning and not a defect, since the device's clock is not Verbatim's: a defect would play the error sound, and a theme that speaks that event as words would then speak it again for each of its own utterances (Claude, 2026-12-17).
- Each callback reads the run's clock once for its event and hands that time to the ledger; the speech frame's queue time and the ledger's are one reading, and the device clock's time and a mark's `reached` are the callback's own `Instant`, placed on the run's clock. The line is formatted outside the ledger's lock.
- The last key: the hook thread's one value, `LastKey` (`verbatim-input-windows/src/ports.rs` 47 to 75), unchanged in format: Unix-epoch microseconds on the run's clock, shifted left one bit, the low bit "typed". Its one read parses the word into `LastKey { NoneYet, Pressed { at: Time, typed: bool } }` by a nonzero-time rule: the word is zero only before the first key, since the run's clock reads microseconds since the Unix epoch (`verbatim-process/src/clock.rs` 1 to 12), so no key's time is zero and the word 0 decodes as `NoneYet` (Claude, 2026-12-10). It is a guess that can only cost a figure: a key the hook sees between the queue and the read replaces the key before it, and the line then leaves the sentence out, as today.

### 4.5 The speech frames (part A) and the control plane (part B)

- Part A: `Speech { trace_id, event_observed_at, queued_at }`, from version 8 the trace id as its text, which names the Core generation and so never recurs in a launch, and each time a `Time` on the run's clock; `event_observed_at` is the cause's time for `Key` and `Event`, and `None` for `Mark` and `Core`, as today's speech with no operating-system event behind it has none. The skeleton's `ToCoreEvents::utterance_queued` (`speech.rs` 365) feeds the ledger and builds the frame from the time the ledger's record gives, replacing the placeholder `None`. So the harness's filing of an utterance under a step by its event keeps its meaning.
- `Event { trace_id, at, .. }`: one for each queue entry as its job starts, on the entry's trace ([verbatim-core-rewrite](../../books/dev/src/reference/crates/verbatim-core-rewrite.md), "The event stream").
- Part B: `Latency { last_n }`, answered with the ledger's last finished records, newest first, which section 4.4 defines. Each of a `LatencyRecord`'s moments is a `Time` on the run's clock and always there: `began_at`, when the trace began, for a mark and one of Core's own inputs too, where a `Speech` frame's `event_observed_at` is none; `speech_queued_at`; and `audio_started_at`. The wait behind earlier speech, `waited_us`, and each stage's length are in microseconds; the wait is 0 when synthesis never started (Claude, 2026-12-18). The stages that have a count carry it in their `LatencyStageKind`, as `Reads { calls }` and `ToReaders { asks }`, so no other stage can have one (Claude, 2026-12-18). A stage the announcement did not pass is left out.
- The control plane's own thread answers it, as it answers `SendKeys` itself (Dickson, 2026-12-17), copying the records out under the ledger's lock; so Core's thread gains no request. Core's thread takes that lock in `Ledger::said`, and speech's threads in their callbacks, so each can wait for the copy, which is of at most 100 records. Speech hands the plane a `LatencyReader` once it has started, in the one call that hands over the active synthesizer's name, so neither can be left out, since the control crate does not depend on Core's shell (Claude, 2026-12-18). Until then nothing has played, and the answer is empty.

## 5. Additions to the protocol (part A, the protocol's change 20)

To `protocol.md`'s types, the only changes on any pipe:

```rust
pub struct Worked { began: Time, took_us: u64, calls: u32 }   // one worker job: when it began, how long it ran, its calls (`CallCounts::total`)

pub enum Spent {
    Worker(Worked),
    NoWorker,                                         // a `Ping`, a `Barrier`, an ask refused before a step ran
}

struct Answer<R> { number: RequestNumber, outcome: Outcome<R>, spent: Spent }
struct Checked { probe: Option<Probe>, worked: Worked }                                          // change 16's, gaining `worked`
struct FocusChecked { probe: Option<Probe>, kept: Kept, keyboard_focus: KeyboardFocus, worked: Worked }
enum KeyboardFocus { Read(Result<bool, NoAnswer>), Placeholder, NoWindow }                      // change 16's, `Read` taking failed calls' type
```

- These are the target shapes: protocol.md's change 16 (`ListenerTell`, still to build, skeleton.md "The rest of change 16") with `worked` in both checks. Change 20 is built first, on today's one `Checked` in `Tell.checked` (`verbatim-model/src/peer/tell.rs` 159 to 166), to which it adds `worked: Worked`; change 16's build then splits that `Checked` into the two above, each keeping `worked`, so one name has one shape at each commit. A check is always one worker job, so it carries `Worked`, never `NoWorker`. Core keeps the check without its `Worked` (`Found` until change 16, then change 16's parsed check).
- Written by the reader: the worker thread reads the run's clock as it takes a job and as it ends it, and takes its calls' counts (`Platform::take_counts`, which returns `CallCounts`, already taken after each job), and posts them with the completion. The reducer puts them on the answer or the check unchanged and makes no time of its own.
- One request, one worker job: the outpost keeps no wait, a caret key's wait being one request a pass from Core.
- `took_us` with `began` cannot put the end before the start. Parsed once in Core: a `Worked` whose `began + took_us` overflows is a malformed message, a reader's defect (protocol.md, change 6).
- The terminal rules need a read's times, which protocol.md leaves to the terminals' design; whether `Worked` serves is that design's to decide.
- Nothing is added to `Ask`, `Cancel`, `HeldView`, `ToListener`, `Watch`, `FromListener::Process`, `ProcessExited` or `FromOutpost::Event`, and no message is added. `Tell.at` exists.
- Size, from the encoder's form (`serde_json`): `"spent":{"Worker":{"began":1733560000123456,"took_us":7778,"calls":36}}` is about 71 bytes; `"spent":"NoWorker"` 18. On every answer and every checked tell; no message, write or wake added.

## 6. The speech side

| | Skeleton: today's `verbatim-speech` in Core's process | Product phase: the speech reducer |
|---|---|---|
| The path reaches the ledger | Core's shell thread, applying `Say`, completes the `Path` and calls `ledger.said(utterance, path)` before it calls `say_as`: one short lock of the ledger's mutex | `Say { utterance, latest_key, speech, path }`, the speech reducer's input; the record is a field of its utterance's record |
| The speech stamps | the `SpeechEvents` callbacks | the speech reducer's own inputs |
| The line and the records | the ledger, on the thread whose callback completes the record | the speech reducer's thread |
| `Latency` | the control plane's thread reads the ledger under its lock | Core's shell posts the request to the speech reducer, which answers from its records |
| The last key | the hook thread's value, read under the callback | the same value, read by the speech reducer |

- In-process additions: `Effect::Say` gains `Unsaid`; `say_as` gains the trace; the speech reducer's `Say` input gains `path`; `SpeechProgress::Mark` gains `reached: Time`, which becomes `Began::Mark`. In the skeleton the mark comes from today's `mark_reached` on the mixer's delivery thread, which stamps it.
- The interim lock on Core's shell thread is listed with the shells' others in the ratchet (books/dev/src/reference/adr/0007-the-rewrite.md, "Verification") and goes with today's `verbatim-speech`.

## 7. Core's effects

- `Effect::Say(CallerUtteranceId, KeySeq, Speech, Unsaid)`; the shell completes the `Path`.
- `Effect::Log(Option<TraceId>, Decision)` (`Effect` in `reducer/inputs.rs`): the trace of the work the decision is about. A job logs through `Cx::log`, which names its own; a decision about a peer or the reducer's own records names none. A replaced entry's decision names the replaced entry's trace.
- `Effect::Gesture(Option<TraceId>, RaisedGesture)`: a key's line, on the trace its job runs on, written before anything of that job's.
- `Effect::Play(Earcon, TraceId)`: a sound outside any utterance. The reducer's first effect is the start sound's. An error line in Core's process is `Input::ErrorLogged`, and the reducer answers it with one `Play` on the line's trace, or on one of its own for a line with none; that step logs nothing, so no sound starts another. `Effect::Exit` names the exit sound's trace.

## 8. The clock

Every stamp is a `Time`, microseconds since the Unix epoch on the run's shared clock (`verbatim-model/src/peer/message.rs` 19 to 23): `verbatim_process::clock::now_us`, the performance counter plus one offset the guardian takes and hands to every process in `VERBATIM_CLOCK_OFFSET_US` (`verbatim-process/src/clock.rs`). The performance counter is the same in every process on Windows 10 and later.

| Stamp | Taken by |
|---|---|
| `Press.at` | the hook thread, at the hook procedure |
| `Tell.at` | the reader, at the event's callback |
| `Worked.began`, `took_us` | the reader's worker thread, around the job |
| Core's step time: `stepped`, `joined`, `ran`, `Out.sent`, a wait's start (`Waits::Work.began`, `slept_at`, `paused_at`) | Core's shell thread, read once per step and given as `now` |
| `said` | Core's shell thread, as it applies the `Say` after the step |
| `SpeechProgress::Mark.reached` | the mixer's delivery thread in the skeleton, the speech reducer after |
| The speech stamps | the ledger, as each callback arrives |
| The device clock's report | converted from the `Instant` the audio thread gives, which Windows takes from the same counter |

`Time` derives `Default`; no stamp here is ever a default, since every one is taken where its variant says, and the hook's last key decodes its empty word as `NoneYet`.

## 9. Decisions for Dickson

None waits for him.

**The scope moves**, decided 2026-12-17: two of the item's sub-items are built elsewhere, where what they need is built. "The trace written beside a dump of Core" is the trace's ring item's, since it needs the input ring (skeleton.md, "The trace"). "The measurement of the 1-second silence across a Core restart" is containment's, in its `InjectFault` sub-item, since it needs the harness launching the guardian with `--judge-steps` and the control plane's `InjectFault`.

A process's log has no limit of size or age, and the last ten launches are kept (section 3.3).

His already: the fourteen new `LatencyStageKind`s (section 4.2) and a count on a stage, thirteen approved on 2026-12-07 and "waiting in the listener's queue" on 2026-12-17, in control protocol version 8; the last 100 finished records with no spoken text (2026-12-18); the control connection's own thread answering `Latency` (2026-12-17), reading the ledger under its lock as it answers `SendKeys` itself, so Core's thread gains no request and no lock, where a request posted to Core's thread would wake Core per `Latency` and hold the lock there; the guardian taking the writer, and its pruning of the launch folders; the writer on `tracing-appender` in lossy mode with its bound in lines, the count of dropped lines failing an end-to-end run, and the trace in spans in the readers and shells.

Recorded as Claude's, for Dickson to reverse: the levels in 3.2 and 3.4 (2026-12-07, aligned with failed calls 2026-12-10); Core's filter handed to its children (2026-12-07); the caller of the queueing call naming the cause; `said` stamped by the shell; the figures on `Turn`, derived from times already held; `starting` taken from `Out.sent` before `send` overwrites it; `Spent` as one job's `Worked { began, took_us, calls }`; the last key's nonzero-time rule (2026-12-10); the log files' names; the log folder handed in `VERBATIM_LOG_FOLDER`, with its `folder:` and `unmade` values (2026-12-10); `log::finish()` on deliberate ends only (2026-12-10); drained entries carrying their tell's cause (2026-12-10); the panic line in the runtime's form, written directly (2026-12-10); `Event.at` moved into the cause and `Found` split from the wire's `Checked`; dues and late results beginning their own traces; the stage labels, with "sleeping" and "running other jobs" (2026-12-10); the build split into parts A and B (2026-12-10).

## 10. Tables

### Facts added or changed

| Fact | Owner | Writers | Readers |
|---|---|---|---|
| An origin's last trace number | `EventTraces` in a reader; `Queue`'s `TraceIds` in Core | each as it begins a trace | the same |
| The traces measured | the ledger | the ledger, at `said` | the ledger, at `said` |
| The running work's trace, for its lines | the span the thread is in | `verbatim_log::under` | the line's form, the error hook |
| A cause | the entry: `Waiting`, then its `Turn`; an immutable value copied into the entries its job queues, as `latest_key` is | the reducer, at `join` | the reducer, at `say` and `log` |
| A tell's time, and the listener's check of it | the tell, then its entry's cause (`Event.at` removed; `Worked` split from the `Checked` Core keeps as `Found`) | the reader | the reducer; the probe through the cause |
| When an entry joined, when its job ran | `Waiting.joined`, then `Turn.joined`; `Turn.ran` | the reducer | the reducer, at `say` |
| A job's asks' figures | `Turn.asks` | the reducer, at each delivery to the front, at `send`, at a sleep's and a pause's end | the reducer, at `say` |
| When a sleep or a drain's pause began | `Waits::Sleep.slept_at` (`machinery/queue/run.rs`), `Paused.paused_at` | the reducer, as the job waits | the reducer, at the wait's end |
| The count of lost lines | the writer: the crate's count of those dropped at a full queue, and the sink's of failed writes | the thread that logs, at each drop; the writer's thread, at each failed write | the closing line, at `log::finish()`; the harness |
| A worker job's figures | the reader's worker, carried in `Worked` | the worker thread | Core's reducer |
| When speech reached a mark | the speech side | its delivery thread | the reducer, as `Began::Mark` |
| An utterance's path | the ledger's record of the utterance | the reducer makes `Unsaid`; the shell makes the `Path` and hands it over | the ledger |
| An utterance's speech stamps | the ledger's record | the speech callbacks | the ledger |
| The last key the hook saw | the hook thread's `LastKey` | the hook thread | the ledger, at an utterance's queue |
| A finished latency record | the ledger | the ledger, once, with the log line | `Latency` |
| The log filter | each process, at its start | `RUST_LOG`, Core's `log_level`; Core for a child | the subscriber |
| The launch's log folder | the guardian | the guardian, at its start | Core's setup, from `VERBATIM_LOG_FOLDER`; `child_log_handle` |
| A log file | its process's writer; a child's file is one of its launch resources | the writer; the panic hook once | the harness |

No fact is held twice, checked by grep:

- A tell's time: `Event.at` is its only holder in Core (`grep -n "at" crates/verbatim-core-rewrite/src/machinery/event.rs`: 23, 91, 124, 138) and goes into the cause.
- A request's start: `Out.sent` (`Out` in `links/out.rs`) is the only per-request time (`grep -rn "sent:" crates/verbatim-core-rewrite/src/machinery`); `starting` is added from it before `send` overwrites it, and no `asked` field is added. The waits' `began` (`Waits` and `Waits::answered` in `queue/run.rs`) is the chain's start, a different fact, which no figure reads.
- Blocking work's start: `Waits::Work.began`, read, not copied.
- A key's time: Core holds none beyond its step (`HeldKey` holds the number only).
- A check's figures: `Worked` leaves the `Checked` that Core keeps.
- The ledger keeps an utterance's stamps only until its line; its finished record holds three moments and the stages made from them, and nothing updates it.

### Decisions made outside Core's running job

| Decision | Where | Facts | Sees them, in order? |
|---|---|---|---|
| Which trace an entry carries | the caller of the queueing call: a job's `Cx::queue`, or the reducer stepping an input | the running job's cause, or the input being stepped | yes |
| A job's asks' figures | the reducer, at delivery | the answer's `Spent`, the request's `sent`, the step's time | yes |
| A worker job's figures | the reader's worker thread | its own clock and call count | yes |
| When a record's line is written, and whether its trace already has one | the ledger | the utterance's first frame, clock report and end; the traces it has measured | yes: in the speech side's order, under one lock |
| The last key before an utterance | the ledger | the hook's value | no: a guess that can only cost the sentence (4.4) |
| Drop a line past the bound | each process's writer queue | its own length | yes |
| A run failed by a defect | the harness, after the body | every log of the launch | yes, read whole |

### Mechanisms added for speed

None. The writer thread keeps blocking I/O off the roots, a rule, not a speed-up; its cost is measured (section 11).

### States: invalid values each new type can hold

| Type | Invalid value it can hold | Why the type cannot remove it |
|---|---|---|
| `Worked { began, took_us, calls }` | `began + took_us` past `u64::MAX` | two numbers from another process; parsed once at Core's boundary into a malformed message. An end before the start is removed by the type, which carries a length, not an end |
| `LastKey`'s word | a word whose time is 0 with the "typed" bit set | one atomic word written lock-free by the hook thread; decoded by the nonzero-time rule, under which no real key has time 0 since the clock reads Unix-epoch microseconds |
| `Asks` sums | a sum built from a difference of stamps taken out of order | two processes' stamps on one clock; `Time::since` returns `Backwards`, a defect, and the job's record writes no line |
| `Cause` | none: each `Began` variant carries its time, `Check` names a check or its absence | |
| `Path` | none: made only from `Unsaid` and the shell's `said` | |
| The ledger's record | none: one enum, each stage's stamps in the variant reached | |
| `LogFolder` | none: `Folder(path)` or `Unmade` | |
| `Filter` | none: `Given` or `Malformed` with its source | |
| The non-blocking writer | a line sent after its guard is dropped | the writer is global to the process; lines sent after `log::finish()` are lost (Limits) |

### Order

| Rule | Kept by |
|---|---|
| `said` is stamped after the step that said | typestate: `Effect::Say` carries `Unsaid`, and only `Unsaid::said(self, now)`, called by the shell as it applies effects after `step` returns, makes a `Path` |
| The ledger has an utterance's path before its first speech callback | order on one thread: Core's shell calls `ledger.said` before `say_as`. The ledger keeps records only for the utterances `said` gave it; a callback for any other utterance, an earcon or its words (`SpeechManager::play_earcon_heard` and `mint_utterance` in `manager.rs`), is ignored |
| One line per trace | run-time check in the ledger, against the newest 256 it has measured; a trace's later utterances are known only as they come |
| A cause never changes after it is made | the type: `Cause` has no `&mut` method, and is copied into the entries a job queues |
| `starting` is read from `Out.sent` before `send` overwrites it | one function, `send`, does both in that order |
| The writer drains before a deliberate end, and nothing waits for it on any other end | `log::finish()`, a call of its own on each deliberate end's deciding thread (section 3.4); `end_without_detach`, the panic hooks and the writer never call it |
| The panic line is written before the process ends | the panic hook writes it with one blocking write, before the handshake or the end |
| The writer, the process's first thread, starts after every change to the environment | the setup starts it last. In Core, in order: `GuardianLink::take`, `clock::hand_on` (`main.rs` 61 to 85), the settings read, the filter chosen and `RUST_LOG` set for the children (97 to 107), `VERBATIM_LOG_FOLDER` parsed, then the writer, the recording's arguments having been parsed with the command line first (`books/dev/src/explanation/design/recording.md`, "Enabling a recording"); the guardian's `hand_on` likewise first (books/dev/src/reference/adr/0010-the-guardian.md). Today `RUST_LOG` is set after the subscriber starts, safe only because today's subscriber starts no thread |
| The folder is made and pruned before any Core starts | the guardian does both at its start, before its first launch of Core |

### Threads

| Resource | Used by | Blocks on it | Dropped by |
|---|---|---|---|
| The ledger's mutex (skeleton) | Core's shell thread (`said`), the speech callback threads (stamps, the line), the control connection's own thread (part B, `Latency`) | each for one short lock; the ledger writes its line through the channel and makes no call under the lock | Core's process end |
| A process's log file handle: standard error | the writer thread; the panic hook, on any thread, once | the writer on each write; the panicking thread on its one write | the process's end |
| `verbatim.log`, the guardian's, Core's and the recording process's standard error | the writer, the panic hook and `report_error!` of each | each on its own writes; every line is one write on a handle opened for appending | the last of the processes to end |
| The writer's queue | every thread that logs sends; the writer receives | no sender blocks: in lossy mode a line past the bound is dropped and counted | the process's end |
| `LastKey` | the hook thread stores; the ledger loads under a speech callback | neither | Core's process end |
| A child's log file handle in Core | Core's launch thread, or the synthesizer host's launching thread, opens it and closes it once the child has inherited it | neither | that thread |

### Lifetimes

| Resource | Owner | Until |
|---|---|---|
| The writer thread | its process's setup | the process's end; its guard dropped at a deliberate end, abandoned on any other |
| The log folder | the guardian | pruned by a later guardian once ten newer launches exist |
| A child's log file | the child | the child's end; the file stays for the folder's life |
| A ledger record | the ledger | its line, its utterance's end, or its eviction from the ring |
| A finished record | the ledger | 100 later ones have finished |
| A job's figures | its entry's `Turn` | the entry's end |
| An `Unsaid`, then a `Path` | the `Say` effect, then the ledger's record | the record's end |

### Failures

| Failure | Becomes |
|---|---|
| `child_log_handle` returns `None` (`launch_logs.rs`: the folder or file could not be made) | the child is launched unredirected, as today, with a warning in Core's log naming the file; the child's own lines are lost, its end still judged by `log::child_end`. With `LogFolder::Unmade`, no child file is attempted and the one warning is at Core's start |
| A write by the writer fails | the line is lost and counted, and the writer goes on; the failed writes of lines still queued as `log::finish()` starts are not in the count |
| The writer's thread cannot start | the crate panics, so the process ends with a panic line |
| The queue past its bound in lines | the line dropped and counted, whatever it says; a count above zero fails an end-to-end run. A closing line that finds it full is lost, and the run fails by its absence, whichever process's it is, the synthesizer host's alone excepted (section 3.4) |
| A malformed filter, or a level of no name | passed over, and one warning naming its source and text |
| `VERBATIM_LOG_FOLDER` missing or malformed in Core | Core's start fails, as any start failure does |
| The guardian cannot create the folder | `VERBATIM_LOG_FOLDER` says `Unmade`, with a warning in the guardian's log |
| The panic hook's write fails | ignored: the process is ending, and its end is judged by its parent |
| A `Worked` that overflows | a malformed message, a reader's defect (protocol.md, change 6) |
| A stamp earlier than the one it is measured from | `Backwards`: a defect line, and the record writes no line |
| The guard's drop held by a stalled disk, the queue full or not | the process's end goes on after at most 1.1 seconds, saying nothing, and the lines not written, the closing one among them, are lost. Standard output that could not be taken away: the process ends at once with no closing line |

### Test tools

| Tool | Sequences it can produce that reality cannot | Real sequences it cannot produce |
|---|---|---|
| Core's reducer tests, stepping with a hand-given `now` | a step time earlier than the one before: the helper refuses it, shown failing first | none of the figures' sequences; timings of real applications come from the recordings |
| The scripted worker giving `Worked` | a `began` before Core's `sent`: the helper derives it from the step's time | a slow real call; the recording's replay gives real ones |
| The ledger's tests, calling the callbacks by hand | a callback before `said`: the ledger answers it with a defect line, which a test asserts | the speech threads' real interleaving; each order the threads allow is called in turn |
| The writer's tests, with a sink whose write blocks until released | none | a disk stalled for real |
| A child process that panics, for the panic line | none | |

### Lifecycle states added and removed

- Added: the ledger record's `Said | Queued | Started | Playing | Unmeasured`; the writer thread, from the process's start to its end.
- Removed: the old ledger's flags and optional stamps; the per-message replacement rule of `event_received`; Core's prune at each Core start; the old design's running `Spent` in the reader's request record, not built.
- Timers: none. Waiting states: the writer's queue.

### Endings

| Started | Ends on success | On failure | At its limit | When its owner exits | When the user leaves |
|---|---|---|---|---|---|
| A trace | its last entry runs | a job gives up | the half-second check gives up its request | Core's exit | a key's cut ends its jobs (`latest_key`) |
| An utterance's record | its line is written | the utterance fails | eviction from the ring | Core's exit | stopping all speech or dropping stale speech drops it |
| The writer thread | its guard's drop, after writing what is queued, at most 1.1 seconds, with a full queue too | a failed write: the line is lost and counted | the bound drops lines and counts them | the process's end | |
| A log file | closed with its process | | no limit of size or age | | pruned after ten launches |

## 11. Cost per event, and its measurement

| Piece | Per event | Measured by |
|---|---|---|
| `Spent` on an answer or checked tell | about 71 bytes JSON, two clock reads per worker job; no call, write or wake | an encoder test pins the size |
| The cause, `joined`, `ran`, `Asks` | about 40 bytes per waiting entry, about 120 on the turn, a few additions per answer, on Core's thread | Core's processor time per event, not taken here |
| The path on `Say` | about 160 bytes moved per utterance, one clock read on Core's shell thread | as above |
| The ledger | one record per utterance until its line, at most 256; then one short lock more, on the speech callback's thread, to keep its finished record, of which 100 are kept; no wake; while a client's `Latency` is answered, a wait for the copy of at most 100 records | by the code |
| Logging at `info` | none per key, event or announcement, in any process | wake-ups of `verbatim-log` per announcement, not taken here |
| Logging at `debug` in the harness | a format and a send per line on the logging thread, the write moved to the writer; the harness runs at `input_output` (section 3.6) | the outpost's event thread's processor time in `conhost_flood` at the harness's default filter, before and after, measured once the rewrite has a terminal feature |

The measured figures need the rewrite to run live, so this design does not take them. The repository has no command that takes Core's processor time per event or the wake-ups per announcement over a set of scenarios; `cargo xtask trace scenario` gives one scenario's. `conhost_flood` (at `info` and at the harness's debug filter) waits for the rewrite's terminal feature, since it waits for terminal speech.

## 12. Tests and evidence

Chosen from books/dev/src/reference/testing.md, "Three kinds of test": this is logic that needs no recording, so unit tests. Each check is run once against a case broken on purpose.

- Core: a key's `Say` carries a path whose cause is the key's and whose stages add up to the cause-to-said time; a tell's; a job queued by another of its trace; asks with `Spent::Worker` and with a reader's end; an ask made while its reader starts; a `NoWorker` answer; blocking work; a sleep; a drain that runs the queue; a replaced entry's log names its trace; a mark's result begins a trace with `Began::Mark`; a listener item stepped while a job awaits an answer begins its own trace; a stamp out of order gives a defect and no line.
- The reader: a worker job's completion carries its `Worked`, and the answer carries it unchanged.
- The model: a `Worked` that overflows does not decode, shown failing on a decoder that accepts it.
- The ledger: one line per trace; a cut before the first frame writes none; with and without the device clock; ended before the clock; eviction keeps an owed record; the last key later than the queue leaves out the sentence; a zero word decodes as `NoneYet`.
- The setup: a malformed filter in each process is passed over with one warning (the guardian's case shown failing on today's code); `VERBATIM_LOG_FOLDER` missing fails Core's start.
- The writer: a line that finds the queue full or whose write fails is counted in the closing line, and the harness fails a run whose count is above zero or a deliberate end with no closing line; `log::finish()` writes what was queued, each line in one write, and waits for neither a blocked nor a panicked writer; several processes' lines in one file stay whole; a line logged inside a reader's or a shell's span carries its trace id; an end whose log is stalled and whose queue is full returns within its bound, shown waiting for ever on a pipe that nobody reads while standard output was still that pipe; a child process that panics writes the panic line `defect_lines` matches, and so do the guardian and the synthesizer host, each shown failing with the runtime's own line; a panic on the writer thread ends the process with its panic line and does not hang; a reader that ends on a defect has its defect line in its file;.

End-to-end evidence: the harness launches the old `verbatim.exe` until live focus moves it, and the slice is spoken live only from live focus. So this build's evidence is the unit tests above and one hand-started run of `verbatim-guardian.exe`: its folder holds `listener.log` and the outposts' logs, Core's lines are in the guardian's standard error with their traces, and the latency line is in the log for a spoken announcement; with part B approved and built, `verbatim-inspect latency` against that run as well.

## 13. Sequences

1. **Merged events.** The listener's outbox replaces a waiting value change A with B of the same key; only B is sent, so the trace begins at B's `Tell.at`. If A's tell reached Core and waits as an entry, B's arrival replaces it: the `Replaced` decision is logged under A's trace, and the line, if B is spoken, counts from B.
2. **A key with no speech.** A key that runs a command begins a trace whose job says nothing, so no path and no record, and its decisions are logged under its trace; a key that only passes queues nothing, begins no trace, and any decision about it names no trace. The hook's last key is updated, so the next announcement's sentence counts from it.
3. **Speech cut by the next key.** Key 1's job says U1 (trace 1); key 2's cut reaches speech before U1's first frame: U1's record is dropped, no line. Key 2's job says U2 (trace 2): its line, and the sentence from key 2.
4. **Say-all.** The first chunk is said by the key's trace. Each mark reached is posted with `reached`; its result job begins a trace with `Began::Mark`, reads the next lines and says the next chunk; that line counts from the mark, and its wait behind the chunk still playing is reported, not counted.
5. **A caret key, once live focus has built the caret job.** Key 3's job sends the key and asks pass 1 (an answer, 1 ask), sleeps 10 ms, drains with nothing to run, asks pass 2, which finds the caret moved, and says the line. The line: hook to Core, waiting in Core's queue, to the readers (2 asks), reads, back from the readers, sleeping 10.x, reducer, to speech. Before live focus, the watched request's answer carries the answering job's `Worked`, and the wait for the caret is in "to the readers".
6. **An outpost ends mid-announcement.** The focus job (trace 7) asks outpost generation 4, which dies: the request ends `ReaderEnded` with no answer, so its time goes to "asks never answered". The job gives up, saying nothing, so no line; or it says what it had, and the line shows the unanswered ask. A late answer of generation 4 is `Late`, logged with no trace, and its `Spent` dropped.
7. **A Core restart.** The ledger's records go with Core; the new Core numbers its traces from 1 under its own generation, so no id recurs. Core's lines before and after are in one file, with the guardian's line of the new Core's start between them, and the new Core's children write into the same folder, appending to any file of the same name.
8. **A reader ends on a defect.** The root emits `Effect::Defect`; the line goes through the channel; the shell, on the main thread, calls `log::finish()`, then ends the process through `end_without_detach`, so the defect line is in the file and the run fails.

## 14. Size

NVDA's lines for this behaviour: `nvda/source/logHandler.py`, 713, its logging; NVDA has no latency record. Today's: the old ledger, legacy:old/verbatim-app/src/latency.rs, 1,103 lines, 673 without its tests (tests from line 674); the rewrite's logging built so far about 150 (`log.rs` 107 with tests, the filter chain 30, the guardian's setup 12). Estimated here, without tests: the setup, writer, folder, `finish` and panic line 200; the ledger 380; Core's cause, figures and path 110; `Spent` 30; the speech frame and `say_as` 20; part B's stages and answer 60. About 800, about 1.1 times NVDA's logging, a figure to report.

## 15. Limits

- A burst merged in a reader, or replaced in Core's queue, is measured from its last event.
- A due's or late result's speech is measured from the due or the result, not from the key behind it; the last-key sentence gives the key's figure.
- Lines queued but not written are lost on every end that is not deliberate: a crash, a panic on any thread, a start failure; its panic line, its input ring and its recording are not.
- A line dropped past the writer's bound is lost, a defect line included: its run fails by the count, but the line's text is gone.
- At the end of the Windows session only the guardian writes its last lines. Core, the readers and the recording process end as Windows or the guardian's job ends them (books/dev/src/reference/adr/0010-the-guardian.md, "Decisions").
- A line another thread logs while `log::finish` runs can be lost and not counted: the count is taken as the end begins.
- The queue bounds lines, not bytes, so 16,384 long lines hold as much memory as their text.
- Closing lines are counted by process name over a launch, so after a Core crash a name two processes had in turn, such as `listener`, can have a closing line more than its deliberate ends, which would hide one lost later. The crash itself fails the run.
- A step's own work shows in the stage after its stamp, never on its own.
- The hook's own lines show `[-]`, since a key's trace begins in Core. A key's "input" line is written after its step, so a step that panics or hangs on a key leaves no line naming it.
- Say-all is a chain, each part's trace naming only the one before it.
- A reader whose window of 64 unhandled messages is full replaces a waiting event with a newer one of the same key and logs nothing for it (`Outbox::add`).
- A write to a child that fails only as it completes, a message Core cannot decode, and an answer whose request is gone are logged with no trace; the last names the request's number.
- The pipe alone is not a stage: the crossings include the reader's dispatch and Core's rest of the step; the `crossing` example measures the pipe itself.
- In the skeleton, Core's shell thread takes the ledger's lock once per utterance, until the speech reducer, and can wait there for one copy of at most 100 records (section 4.5).
- A hung window's event and its hung tell share an id, so at most one has a latency line. A trace whose first utterance is cut before its first frame has no line for its later ones, and one that speaks again after 256 others were measured has a second.
- A listener batch handled across workers sends only the last worker's `Worked`.
- The synthesizer host may write no closing line at a quit: Core's job can end it first.
- A launch killed before it is the guardian, such as while it waits for a handover, leaves what it met on the standard error it was given alone, and in no log.
