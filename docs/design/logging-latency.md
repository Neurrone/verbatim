# Logging and latency in the rewrite: design

Status: reviewed once and fixed, 2026-12-07. Nothing here is built. It designs the skeleton item "Logging and latency" (`docs/roadmap/skeleton.md` 107, Dickson, 2026-12-07), before the protocol build, so the protocol's messages carry what it needs. It builds on the approved protocol design (`protocol.md`, beside this file): no supervisor or speech process, the speech reducer a thread in Core's process with its own audio thread, Core's shell launching the listener, outposts and hosts, the guardian sharing a page with Core. Until the product phase, Core's process runs today's `verbatim-speech` in place of the speech reducer (skeleton.md 99, Dickson, 2026-12-06); section 6 gives both.

Terms used below:

- Trace: a numbered chain of work Core does for one cause, from a key, a reader's event, a speech mark or one of Core's own inputs, to whatever it says. Not to be confused with "the trace", the per-reducer ring of inputs (design.md, "The trace"); this document writes "the input ring" for that ring wherever the two could be confused.
- Cause: where a trace began and when.
- Path: what Core hands the speech side with an utterance: its cause and the times and figures of the job that said it.
- Ledger: the latency record's one owner, which completes each announcement's record from its path and the speech side's stamps, keeps the recent ones, and writes each once to the log.
- Spent: a reader's account of the work behind one answer or check: when its worker began and ended, and the calls into the application it made.
- The writer: each process's one log-writing thread.

Rulings applied: the item itself (Dickson, 2026-12-07); the input ring's design (design.md, "The trace", Dickson, 2026-11-28; ring bound Dickson, 2026-11-19); control protocol version 5 as approved, with "a latency stage for the event queue" (skeleton.md 28, Dickson, 2026-12-04); the defect target failing an end-to-end run (testing.md 77, Dickson, 2026-11-17); the measurement figures (measuring.md, "Measuring performance"); every crate's process and tier (CLAUDE.md, "NVDA provenance"). No NVDA behaviour is copied: NVDA has no latency record, and its log (`nvda/source/logHandler.py`) is not ported; step 2 of "How work is done" does not apply.

## 1. What the old app takes in and gives out

Listed mechanically from the code: every log target by grep of `target:` (`crates/**/*.rs`), every environment variable and setting by grep, every consumer of the latency line and records by grep of `verbatim::latency`, `LatencyRecord`, `stderr.log` and `RUST_LOG`. Each row is mapped to this design (section), a roadmap item, or a reason it is not needed.

### Inputs

| Old input | Where | Becomes |
|---|---|---|
| `RUST_LOG` | `verbatim-app/src/main.rs` 638 to 657; `verbatim-process/src/child.rs` 69 to 85; `verbatim-agent/src/main.rs` 151 | read by the one setup in every process (section 3.2); the agent is test tooling and keeps its own |
| `settings.toml` `log_filter` | `verbatim-config/src/lib.rs` 175; Core only | read by Core's setup; Core's launcher now hands Core's filter to every child as its `RUST_LOG`, so it reaches the readers and hosts too (section 3.2) |
| `VERBATIM_E2E_RUST_LOG` and `DEFAULT_RUST_LOG` | `verbatim-e2e/src/scenario.rs` 233 to 247, 743 | kept; the default's directives mapped in section 3.6 |
| `VERBATIM_CLOCK_OFFSET_US` | `verbatim-process/src/clock.rs` 28 | kept: the guardian hands it on first (protocol.md, launch lines) |
| The ledger's calls: `key_pressed`, `event_observed`, `event_received(EventTiming)`, `reduced`, `speech_requested` | `verbatim-app/src/latency.rs` 329 to 397 | one call, `said(utterance, Path)`, with the whole event side (section 4); the old rule that freezes "the message the speech came from" goes, since the path is made by the job that said it |
| `LastKey`, the hook's last key, packed in an `AtomicU64` whose 0 means no key | `verbatim-input-windows`' `ports.rs`, `LastKey` and `Ports::report` | kept as the hook thread's one value read by the ledger, its "no key yet" made a variant (section 4.4) |
| `EventTiming { raised_ms_ago, observed_at_us, listener_handled_at_us, listener_written_at_us }`, `hop_us` | `verbatim-model/src/protocol/mod.rs` 22 to 48 | `observed_at_us` is `Tell.at`, which exists; the listener's handling is the check's `Spent` (section 5); `raised_ms_ago` and the write stamp: not needed, since no stage has used them since control protocol version 5 removed the stages they fed (`verbatim-control/src/protocol.rs` 26 to 29) |
| `TraceId::mint`, `TraceId::namespace(pid)` | `verbatim-model/src/lib.rs` 113 to 134 | Core's reducer numbers traces (section 4.1); readers mint none |
| `SpeechEvents` callbacks: queued, synthesis started, synthesizer audio, synth timing, audio to mixer, audio started, audio heard, utterance ended, mark reached, marks cancelled, sound played, speech paused | `verbatim-speech/src/events.rs` 23 to 95 | kept in the skeleton, feeding the ledger as today; the speech reducer's own inputs from the product phase (section 6) |
| `Input::ErrorLogged` from `ErrorSoundLayer`, every error logged in Core's process playing the error sound | `verbatim-app/src/error_sound.rs` | kept from the first logging build: the layer in Core's setup posts the error indication straight to the speech side, with no input to Core's reducer (Dickson, 2026-12-07) |
| `Request::Latency { last_n }`, `SubscribeSpeech`, `SubscribeEvents`, `DumpRecorder` | `verbatim-control/src/protocol.rs` | answered from the ledger (section 4.5), the speech frames, the executed entries with their trace (section 4.1), and the input ring's dump (skeleton.md 108 to 110) |
| `cargo xtask measure` and `trace scenario` flags and environment: `--release`, `--verbatim-exe`, `--audible`, `--scenario`, `--label`; `VERBATIM_E2E_VERBATIM_EXE`, `VERBATIM_E2E_RECORD`, `VERBATIM_E2E_AUDIBLE`, `VERBATIM_E2E_ENDPOINT` | `xtask/src/perf.rs` | unchanged; `STAGED` names the rewrite's binaries when the shells replace them (`verbatim-outpost.exe`, `verbatim-listener.exe`, `verbatim-synth-host.exe`); `CARGO_TARGET_DIR` is skeleton.md 138 |
| The measure set, `measure_` scenarios, `measure_speech_real` audible only | `verbatim-e2e/src/scenarios/measure.rs`; `perf.rs` 29 | unchanged; they drive the rewrite when `verbatim-e2e` moves onto it (skeleton.md 162) |

### Outputs

| Old output | Where | Becomes |
|---|---|---|
| Target `verbatim::defect` (66 sites) and panic lines | `verbatim-model/src/lib.rs` 182; `verbatim-e2e/src/artifacts.rs` 438 to 455 | kept: the defect channel (section 3.5) |
| Target `verbatim::remote_fallback` (3 sites) | `verbatim-model/src/lib.rs` 190; `artifacts.rs` 457 to 472 | kept where the rewrite's readers fall back from a remote program |
| Target `verbatim::latency` (1 site) | `latency.rs` 440 | kept: the latency line (section 4.3) |
| Target `verbatim::stage` (5 sites): the listener's command hop, the supervisor's two pong hops, the synthesizer host's request and audio | `verbatim-listener/src/listener.rs` 653; `verbatim-supervisor/src/owner.rs` 538, 636; `verbatim-synth-host/src/lib.rs` 168, 503 | the host's two kept with the host; the other three go with their crates: an ask's two crossings are stages of the line (section 4.2), and every pipe's input times are in the input ring |
| Target `request_hop` (3 sites) | `verbatim-app/src/main.rs` 1088, 1813; `verbatim-supervisor/src/frames.rs` 130 | go with their crates; the same crossings, per ask, in the line |
| Targets `verbatim::speech` (21), `verbatim::audio` (13), `verbatim::synth::onecore` (7) | `verbatim-speech`, `verbatim-audio`, `verbatim-synth-onecore` | kept with their kept crates |
| Core's standard error, kept by the harness as `stderr.log` | `scenario.rs` 72 | kept: Core and the guardian write standard error (section 3.3) |
| Colour codes in every log file | `tracing_subscriber::fmt()` defaults | no colours when writing a file (section 3.2); the consumers' colour stripping stays harmless |
| `logs\<pid>\` per launch, ten launches kept, keyed by the launching process's pid | `verbatim-process/src/lib.rs` 538 to 584 | kept; Core's launcher names the guardian's pid, so one directory holds every Core generation of a launch (section 3.3); a process launched with no guardian keys it by its own pid, as today |
| Child log files `listener.log`, `outpost-<image>-<pid>.log`, `outpost-<pid>.log`, `outpost-spare-<n>.log`, `synth-<n>.log`, appended across restarts | `verbatim-supervisor/src/process.rs` 75 to 96; `verbatim-synth-hosted/src/lib.rs` 301 | `listener.log`, `outpost-<generation>.log`, `host-<generation>.log` (section 3.3) |
| The latency line, its grammar and its last-key sentence | `latency.rs` 205 to 255; inspect.md | kept with new stages (section 4.3) |
| `LatencyRecord`, `LatencyStage`, `LatencyStageKind` (11 kinds, labels, `is_event_side`), `ReplyPayload::Latency` | `verbatim-control/src/protocol.rs` 334 to 430 | kept, with the approved event-queue stage and the eleven stages and counts of control protocol version 6 (section 4.5) |
| Frames `Speech { trace_id, event_observed_at_ms, queued_at_ms }`, `SpeechStarted`, `SpeechEnded`, `Sound`, `SpeechPaused`, `Event { trace_id, .. }` | `protocol.rs` 124 to 220 | same shapes; `trace_id` is the trace's number and `event_observed_at_ms` the cause's time (section 4.5) |
| The ledger's ring: 256 timelines, 1 MiB, the owed timeline kept from eviction | `latency.rs` 260 to 280, 465 to 515 | kept (section 4.4) |
| `stages.txt`: count, median, 99th and 99.9th percentiles, maximum, over 1 and 2 ms per stage; `TOTALS`; `from the last key to speech` | `perf.rs` 27 to 50, 260 to 330 | kept; `TOTALS`' first entry names stages no build has made since version 5 ("verbatim.exe", "outpost outbound" and the rest) and goes; its second, a key to its speech queued, becomes the line's own "to speech" total over a key's lines (section 4.6) |
| CI's upload of `target/debug/logs/` after a failed unit-test job, whose tests launch the synthesizer host | `.github/workflows/ci.yml` 152 to 163, 203 to 212 | unchanged: a test launches with no guardian, so its children's logs stay under its own pid in `target\debug\logs` |
| The `crossing` example's child log | `verbatim-process/examples/crossing.rs` 724 | unchanged, under its own pid |
| The harness's defect check, fallback check, native message-box lines, a trace's lines across every log (`trace_id=` or `trace=`), the latency report from speech frames, `measure-truth.jsonl`, the check that `listener.log` exists, an outpost's log found by name | `artifacts.rs` 413 to 520; `scenario.rs` 2880 to 3060, 5253 to 5300; `speech.rs` 1870 to 1895; `measure.rs` | kept, but an outpost's log is found by its assignment line (section 3.6) |
| `verbatim-inspect latency`, `watch-speech`, `watch-events`, `dump-recorder` | `verbatim-inspect/src/main.rs` | unchanged commands over the same frames (section 4.5); `dump-recorder` writes the input ring's dump (skeleton.md 110) |
| Flight dumps `dumps\flight-<time>.jsonl` | `verbatim-app/src/flight_dump.rs` | the input ring's dump, skeleton.md 108 to 110 and 174 |
| The documents: inspect.md (the latency line, `verbatim::stage=trace`), measuring.md, e2e.md 214 to 218, 608 to 618, 813, performance.md's latency figures, verbatim-app.md (the ledger), verbatim-control.md, verbatim-e2e.md 51, 114 to 126, 636, verbatim-process.md (the launch logs), verbatim-synth-host.md (its stage lines), troubleshooting.md 290, testing.md 9 and 77, extensions-first.md 20, `docs/flaky-tests.md` | | each rewritten with the build that changes what it describes; performance.md's figures measured again (skeleton.md 202) |

No old input or output these greps found is left unmapped. Three go with no replacement, each with its reason above: `raised_ms_ago`, the listener's write stamp, and the pong hops' trace lines.

## 2. What each record holds

Three records, and each fact goes in one of them:

| Record | Holds | Never holds |
|---|---|---|
| The input ring, per reducer (design.md, "The trace") | every input of the reducer as it arrived, with its arrival time, the times inside it included (a key's `at`, a tell's `at`, an answer's `Spent`, a `Say`'s path) | decisions, the latency record's durations |
| The log, per process | Core's decisions, each process's lifecycle (start, ready, launch, assignment, exit code, stall), defects, fallbacks, and one latency line per announcement | inputs: no line per event, message or key arriving; no time stamp but the line's own |
| The latency record, the ledger's | per announcement: its trace, its text, the durations computed from the stamps in its path and the speech side's, and the three times control protocol version 5's `LatencyRecord` requires (its start, speech queued, audio started, in milliseconds) | any other stamp once the record is complete |

So the input ring is the one record of what happened and when, and a dump recomputes the latency line from it; the log says what Verbatim decided; the latency record is a derived figure, written once as the log's line, which carries durations only, and kept in memory for `verbatim-inspect`. Its three times are the contract's, derived from the same stamps, and nothing judges them.

The readers' debug lines of every event's arrival, which the harness's default filter turns on today, are the input ring's job. They are kept until the input ring's dump is written at a failed scenario's end (skeleton.md 108 to 110), and then their directives leave the default (section 3.6), so no build is without either.

## 3. Logging

### 3.1 Which processes

One setup, `verbatim_process::log::start(role)`, called first in every binary: the guardian, Core (its shell thread, which steps the reducer, the shell I/O thread, the hook thread, the GUI thread, the speech reducer and its audio thread, the control plane's threads, the launch threads, blocking-work workers), the listener, each outpost and each synthesizer host. `verbatim-agent` is test tooling and keeps its own.

### 3.2 Levels and filters

- The filter: `RUST_LOG` when set; else, in Core, `settings.toml`'s `log_filter` when set; else `info`. Each is parsed once at start into `Filter::Given(EnvFilter) | Filter::Malformed { source, text }`; a malformed one is passed over for the next, as today (`main.rs` 645 to 647), and logged once as a warning naming its source and text, so a typo is reported rather than silently replaced.
- Core's launcher sets each child's `RUST_LOG` to Core's filter text, so one setting governs every process (Claude, 2026-12-07). Today a child reads only an inherited `RUST_LOG`.
- What each level holds, in every process:
  - `error`: a defect of Verbatim's own (the defect target) and a failure Verbatim cannot recover from;
  - `warn`: an application or the system misbehaving, a malformed filter, a stall;
  - `info`: lifecycle (start, ready, launch, assignment, a child's exit code, a Core generation's end) and the latency line;
  - `debug`: Core's decisions about requests and entries (section 3.4), a registration's moves;
  - `trace`: Core's executed entries (`Decision::Entry`, `Runs`), a worker job's call count.
- No colour codes in a file; plain `fmt` lines with the UTC time in microseconds, level, target, fields and message, as today.

### 3.3 Where each log goes

| Process | Log |
|---|---|
| The guardian | its standard error |
| Core | the standard error the guardian passes it (guardian.md 23), so one file holds the guardian's and every Core generation's lines, each one whole write |
| The listener | `logs\<guardian pid>\listener.log`, the guardian's pid read by Core from the page they share |
| An outpost | `logs\<guardian pid>\outpost-<generation>.log`; it starts unassigned, so its first info line at `Assign` names its program's run and image |
| A synthesizer host | `logs\<guardian pid>\host-<generation>.log` |

- Core's launch thread creates the child's file with the rest of its launch resources (protocol.md, change 1) and passes it as the child's standard error, opened for appending, as `child_log_handle` does today (`verbatim-process/src/lib.rs` 590). Generations restart with each Core, so a name can recur within one launch's directory; appending keeps both.
- Rotation: one directory per launch, the newest ten kept (`KEPT_LAUNCH_LOGS`, unchanged), pruned at the guardian's start.
- Size: each process's writer stops writing ordinary lines once its file has taken 64 MiB in this process's life, writes one warning saying so, and at the process's clean end one line with the count dropped (Claude, 2026-12-07). The lines the harness judges, the defect and remote-fallback targets' and panic lines, are always written, so a capped log still fails a run that should fail. The same rule bounds the channel: past 64 MiB queued and not yet written, as while the harness copies the file, the subscriber drops ordinary lines and counts them. 64 MiB is above the largest debug log measured, about 111,000 lines for a `conhost_flood` (measuring.md).

### 3.4 Who writes, and what it costs a reducer

- Each process has one writer thread, `verbatim-log` (Dickson, 2026-12-07). The subscriber formats a line on the thread that logs and sends it on a standard channel, bounded as section 3.3 says; the writer is its one receiver and the one thread that writes the file. Reason: no root may block on I/O (CLAUDE.md, "Design principles"), and a file write can block on a full disk, an antivirus scan or the harness copying the file, while today every thread, the roots included, writes its own lines (`main.rs` 649, `child.rs` 77).
- What a reducer pays per line: the format, a few microseconds, and one channel send, an allocation and, when the writer is asleep, one wake of the writer. Nothing on the reducers blocks on the file.
- At `info`, per announcement: Core logs one line, the latency line, so the writer is woken at most once per announcement, after its first audio; the readers log nothing per event. The hook and audio threads log only defects, and capture no backtrace, as containment says (containment.md 43).
- A panic: the panic hook writes its line straight to the file handle with one blocking write, not through the channel, since the process is ending and the line is what fails the run; lines queued before it may be lost (Limits). A clean exit drops the sender and joins the writer, which writes what is queued first.
- Core's shell writes the reducer's `Effect::Log` (section 7) with its trace; the levels per decision: `Defect` at error on the defect target; `Malformed` on the defect target, a reader's defect Core found (protocol.md, change 6); `ManyHeld` at warn; `Ended` and `Exited` at info; `Late`, `Untaken`, `Replaced`, `WatchEnded`, `Aborted`, `Left`, `GaveUp`, `NotFocused`, `Unmade`, `Refocused`, `Unusable` at debug; `Entry` and `Runs` at trace.
- A child's end, parsed into `ChildEnd` (protocol.md, change 6), is logged by Core's shell at info, and on the defect target for `Deliberate(Malformed)`, `Deliberate(Defect)`, `Deliberate(Panicked)`, `Crashed` and `Unknown`, so a reader's native crash, which leaves no line in its own log, still fails a run.

### 3.5 The defect channel

Unchanged as a contract: any line on `verbatim::defect`, or a Rust panic line, in any of a launch's logs fails the scenario after its body (`artifacts.rs`, `defect_lines`). New producers: the reducer's `Decision::Defect` and `Malformed`, the child ends above, the guardian's 2-second bound (protocol.md, change 18), and a `Spent` that does not parse (section 5).

### 3.6 The end-to-end harness's use of logs

- It collects Core's `stderr.log` and every file of `logs\<guardian pid>\`, and checks each for defects and fallbacks, as today.
- An outpost's log is found by its assignment line, not its file name: `outpost_log_names` and `SPARE_LOG_PREFIX` read the first info line naming the run's pid.
- `DEFAULT_RUST_LOG`'s directives: `verbatim_outpost`, `verbatim_listener` and `verbatim_ia2::hook` debug become `verbatim_reader_windows=debug` while the input ring's dump is not yet written at a failed scenario, then go (section 2); `verbatim_supervisor` and `request_hop` go with their crates; `verbatim_uia::subscribe` and `verbatim_uia::com` stay.
- A trace's lines across logs: Core's lines carry `trace_id=` (section 7), which `carries_trace` already matches; a reader's lines name the request number, and the input ring's dump joins them.

## 4. Latency

### 4.1 The trace and its cause

```rust
// verbatim-model, platform-neutral
pub struct TraceId(NonZeroU64);                          // numbered by Core's reducer, per Core run (Dickson, 2026-12-07)

pub enum Began {
    Key(Time),                                           // the hook saw a key: the key's `Press.at`
    Event { at: Time, check: Check },                    // a reader received an event: `Tell.at`, and the listener's check of it
    Mark(Time),                                          // speech reached a mark: `SpeechProgress::Mark.reached`
    Core(Time),                                          // one of Core's own inputs: a due, a late answer, a child's start or end, Core's start: the step's time
}

pub enum Check { Checked(Spent), Unchecked }            // `Unchecked`: an outpost's tell or the listener's MSAA tell, which no worker checks

pub struct Cause { trace: TraceId, began: Began, stepped: Time }   // `stepped`: the step that took the cause's input
```

- One owner: the reducer numbers traces from a counter beside the queue's `last` (`queue.rs` 197), so numbers are unique in a Core run and replay the same. No reader or hook mints one, and none crosses a pipe: a tell's place on its pipe and a key's number already name them, and the input ring keeps which input began each trace.
- The caller of the one queueing call names the cause: `Shared::queue` (`reducer.rs` 1332) and `arrive` take a `Cause`. `Cx::queue` (`cx.rs` 268), a job's own call, passes the running job's cause; every call the reducer makes while stepping an input (`item`, `fired`, `result`, `end_generation`, `pressed` and the rest) passes a new cause made from that input, whatever job is at the front. So a listener's `Process` item stepped while the focus job awaits an answer begins its own trace. A trace begins at each such input that queues an entry: a key that queues a job, a tell, a speech mark's result, a fired due, a late answer's result, a listener's item, a peer's end, Core's start. A key that only passes, or a `Deferred` stroke, queues nothing and begins no trace. A cause is never changed after it is made, so the entries that carry it hold one value, as every entry holds its `latest_key` (`queue.rs` 75, 217).
- Every variant of `Began` names what its time is, so no cause has a missing time and none is defaulted. `Event.at`, held today by Core's `Event` and read only by the tests' probe (`machinery/event.rs` 19, 82; `features/probe.rs` 136, by grep), moves into the cause: `Event` loses it, and the probe reads the running job's cause, so a tell's time has one holder in Core. The check's `Spent` likewise: Core's parse of a `ListenerTell` (protocol.md, change 16) moves it out of `Checked` and `FocusChecked` into `Check::Checked`, so the `Checked` that Core's `Event` keeps (`event.rs` 24) holds none.
- `Pressed` keeps `Press.at` for the key's release timer (`reducer.rs` 591), which is used in the step and not kept.

### 4.2 What the reducer adds, and the path

```rust
struct Waiting { /* as now */ cause: Cause, joined: Time }               // `joined`: the step that queued it
struct Front   { /* as now */ cause: Cause, joined: Time, ran: Time, asks: Asks }   // `ran`: the step it began running
struct Asks {
    answered: u32, calls: u32,                       // requests answered, and the calls their workers made
    starting: Micros,                                // waiting for a reader to start before a request could be sent
    to_readers: Micros, reads: Micros, in_reader: Micros, from_readers: Micros,
    unanswered: u32, unanswered_for: Micros,         // requests that ended with no answer: a reader's end, a withdrawal, a hung window
    work: Micros,                                    // blocking work
}
pub struct Path { cause: Cause, joined: Time, ran: Time, asks: Asks, said: Time }   // `said`: stamped by Core's shell as it applies the `Say`, after the step
```

`Out` (`links.rs` 222) gains `asked: Time`, the step at which the job asked, set once; its `sent` stays the time the request was written, which `post` sets when a starting reader's request is finally sent (`reducer.rs` 1113 to 1128).

- The reducer alone writes `Asks`, as it delivers to the running job, out of turn, as it writes the rest of the queue's bookkeeping (state.md 9). For every request: `starting += sent - asked`. An answer with `Spent::Worker { began, ended, working, calls }`, stepped at `now`: `to_readers += began - sent`, `reads += working`, `in_reader += (ended - began) - working`, `from_readers += now - ended`, `answered += 1`, `calls += calls`. An answer with `Spent::NoWorker`: `answered += 1`, and its whole `now - sent` into `to_readers`, since nothing splits it. A request ended with no answer: `now - sent` into `unanswered_for`, `unanswered += 1`. Blocking work: `now - began` of `Waits::Work` into `work`. An answer to a ticket a record keeps queues a result entry that begins its own trace; its figures are not carried (Limits).
- At `say`, the reducer makes the path from the running front, all but `said`, and emits `Effect::Say(UtteranceId, KeySeq, Speech, Unsaid)` (section 7); Core's shell stamps `said` as it applies the effect, after the step returns, completing the `Path`. The front's figures go on accumulating for any later utterance of the same job.
- Every Core stamp but `said` is a step's `now`, read before the step runs (`reducer.rs` 519), so a step's own work shows in the stage after its stamp: the asking step's in "to the readers", the saying step's in "reducer".
- The event side's stages, each a difference of two stamps on one clock, adding up exactly from the cause to the speech queued:

| Stage (label) | From | To | When present |
|---|---|---|---|
| hook to Core | `Began::Key` | `stepped` | a key's trace |
| reader to Core | `Began::Event.at` | `stepped`, less the check | a reader's event |
| the listener's check (n calls) | the check's `Spent` | | a checked event |
| mark to Core | `Began::Mark` | `stepped` | a mark's trace |
| earlier in the trace | `stepped` | `joined` | the saying job queued by an earlier job of the trace |
| waiting in Core's queue | `joined` | `ran` | always (the approved version 5 stage) |
| waiting for a reader to start | `asks.starting` | | an ask made while its reader started |
| to the readers (n asks) | `asks.to_readers`: from the asking step, its own remaining work included, to the reader's first worker job | | an answered ask |
| reads (n calls) | `asks.reads`: the worker jobs' own time | | an answered ask |
| waiting in the reader | `asks.in_reader`: between a request's worker jobs, while the reader waits for the caret to move or at a `Barrier` | | an ask held between jobs |
| back from the readers | `asks.from_readers` | | an answered ask |
| asks never answered (n asks) | `asks.unanswered_for` | | an unanswered ask |
| blocking work | `asks.work` | | blocking work |
| reducer | `said - ran`, less the eight above | | always: the saying step's work, a pause under "run what's pending", a due it awaited |
| to speech | `said` | the speech side's queue stamp | always |

### 4.3 The line

One line per announcement on `verbatim::latency` at `info`, written when the device's clock passes the first frame, or, with no clock, when the device takes it, or when the utterance ends first, as today (inspect.md). Its grammar is today's, so `perf.rs` and the old builds' lines parse alike:

`12.3 ms for "Voice combo box": 9.5 ms to speech and 2.8 ms to sound, not counting 0.0 ms waiting behind earlier speech. Event: hook to Core 0.1, waiting in Core's queue 0.0, to the readers 0.3 (1 asks), reads 8.6 (36 calls), back from the readers 0.2, reducer 0.1, to speech 0.2. Speech: synthesis 0.6, leading silence 0.1, mixer and device 2.0. From the last key to speech 9.5, a key that typed nothing.` with the field `trace_id=17`.

- A count is in parentheses with no comma, as today's "(3 calls)" is, so a stage list still splits at ", ".
- Every count is "(n calls)" or "(n asks)", a number and one word, so `perf.rs` strips both alike (section 4.6).
- The rules kept: time waiting behind earlier speech is reported and not counted; a stage the announcement did not pass is left out; one line per trace, for its first utterance queued, as today (`latency.rs` 532 to 538); the last-key sentence, measured whatever trace the speech came on.
- Old and new builds compare stage by stage under the labels they share, hook to Core, reducer, to speech and every speech stage, and by the line's totals. "Reducer" changes meaning: today one reader message's reduction to a stamp Core's thread takes (`latency.rs` 378 to 395), here the saying job's time less its asks and work, ending at the shell's stamp after the saying step; it does not compare like for like, and the measurement report says so beside any comparison of it.

### 4.4 The ledger

- One owner of the latency record: the ledger, in Core's process. It holds each utterance's record from its `Say` until its line is written or the utterance ends, and the newest completed records, 256 and about 1 MiB as today, an owed record evicted last.
- Each record's life is one value: `Said { path } | Queued { path, queued, last_key } | Started { .. } | Playing { .. } | Done`, `Said` from Core's `Say` until the speech queue takes it, the speech stamps held in the variant reached, replacing today's `speech_requested`, `line_written` and `ended` flags (`latency.rs` 65 to 98). An utterance cut, dropped as stale or failed before its first frame drops its record with no line.
- The last key: the hook thread's one value, its time and whether it typed text, read by the ledger as an utterance is queued, as `LastKey` is today, parsed at its one read into `LastKey { NoneYet, Pressed { at, typed } }`: the stored word sets a low bit for "a key was seen", so 0, its value before the first key, decodes as `NoneYet`, never as a time (Claude, 2026-12-07). It is a guess that can only cost a figure: a key the hook sees between the queue and the read replaces the key before it, and the line then leaves the sentence out, as today's `at <= queued` filter does (`latency.rs` 233 to 236).

### 4.5 The control plane

- `Latency { last_n }` is answered from the ledger's records; `LatencyRecord`'s shape is unchanged and its times keep today's meaning: `event_observed_at_ms` the key's or the reader's event's time, and for a mark's or Core's own cause the speech queued, as today for Core-originated speech (`latency.rs`, test `core_originated_speech_uses_queue_time_as_start`). Its stages: version 5's kinds, the approved event-queue kind, and eleven kinds new here, with a count on a stage, as control protocol version 6 (Dickson, 2026-12-07): reader to Core, the listener's check, mark to Core, earlier in the trace, waiting for a reader to start, to the readers, reads, waiting in the reader, back from the readers, asks never answered, blocking work.
- `Speech { trace_id, event_observed_at_ms, queued_at_ms }`: `trace_id` is the trace's number, within version 5's shape, numbered per Core run, so a number recurs after a Core restart and the guardian's log marks each Core start (Dickson, 2026-12-07); `event_observed_at_ms` the cause's time for `Key` and `Event`, and `None` for `Mark` and `Core`, as today's speech with no operating-system event behind it has none; so the harness's filing of an utterance under a step by its event (`verbatim-e2e/src/speech.rs` 1887) keeps its meaning.
- `Event { trace_id }` for each executed entry (version 5): the entry's trace.

### 4.6 `cargo xtask measure` and `perf.rs`

- `stages_report` reads the same lines. It keeps every stage it finds, takes a trailing parenthesised count, "(n calls)" or "(n asks)", as a figure of its own ("reads: calls", "to the readers: asks"), and replaces `TOTALS` with the line's three totals, the total, "to speech" and "to sound", and the reported wait behind earlier speech; "to speech" over a key's lines is today's second total, a key to its speech queued. `from the last key to speech` stays.
- A test parses one of today's lines and one of the new, and is shown failing on a line with a comma inside a count.

## 5. Additions to the protocol

To `protocol.md`'s types, the only changes on any pipe:

```rust
pub enum Spent {
    Worker { began: Time, ended: Time, working: Micros, calls: u32 },   // the request's worker jobs: the first's start, the last's end, their own time and calls summed
    NoWorker,                                          // a `Ping`, a `Barrier`, an ask refused before a step ran, a check made with no read
}

struct Answer<R> { number: RequestNumber, outcome: Outcome<R>, spent: Spent }
struct Checked { probe: Option<Probe>, spent: Spent }
struct FocusChecked { probe: Option<Probe>, kept: Kept, keyboard_focus: KeyboardFocus, spent: Spent }
```

- Written by the reader: the worker thread reads the run's clock as it takes a job and as it ends it, with the thread's count of calls (`verbatim_win32::calls::take`, which the worker already logs, shells-design 133), and posts them with the completion. One request can take several worker jobs: a caret key's batch runs to `WaitForCaret`, then the reducer holds it and gives the worker a look at each due, and a `Barrier` holds it the same way (`verbatim-outpost-logic-rewrite/src/lib.rs` 193 to 289). So the reducer's record of the request, its `Request` variants, holds the request's running `Spent`, folded at each completion of its jobs and dropped with the request; the answer carries it. The reducer is its one writer and makes no time of its own.
- Parsed once in Core: `Worker` with `ended < began`, or `working` more than `ended - began`, is a malformed message, a reader's defect.
- The terminal rules need a read's times, which protocol.md leaves to the terminals' design ("old `began_us` and `ended_us` are planned by the terminals' design"). `Spent`'s `began` and `ended` span a request's jobs, waits included, so whether they serve as a terminal read's times is that design's to decide; this one does not.
- Nothing is added to `Ask`, `Cancel`, `HeldView`, `ToListener`, `Watch`, `FromListener::Process`, `ProcessExited` or `FromOutpost::Event`, and no message is added. `Tell.at` exists.
- Size, from the encoder's form (`serde_json`, `verbatim-process/src/link.rs` 423): `"spent":{"Worker":{"began":1733560000123456,"ended":1733560000131234,"working":7778,"calls":36}}` is 89 bytes; `"spent":"NoWorker"` 18. On every answer and every checked tell; no message, write or wake added.

## 6. The speech side

| | Skeleton: today's `verbatim-speech` in Core's process | Product phase: the speech reducer |
|---|---|---|
| The path reaches the ledger | Core's shell thread, applying `Say`, stamps `said` and calls `ledger.said(utterance, path)` before it hands the utterance to the speech manager: one short lock of the ledger's mutex, as today's reducer thread takes it for `reduced` and `speech_requested` (`latency.rs` 365 to 397) | `Say { utterance, latest_key, speech, path }`, the speech reducer's input; the record is a field of its utterance's record |
| The speech stamps | the `SpeechEvents` callbacks, as today | the speech reducer's own inputs: the host's frames, the audio thread's first-frame post, the clock's report |
| The line and the records | the ledger, on the thread whose callback completes the record, as today | the speech reducer's thread |
| `Latency` | Core's shell reads the ledger | Core's shell posts the request to the speech reducer, which answers from its records |
| The last key | the hook thread's value, read under the callback | the same value, read by the speech reducer |

- In-process additions: `Effect::Say` gains `Unsaid`, the path less `said`; the speech reducer's `Say` input gains `path`; `SpeechProgress::Mark` gains `reached: Time`, which becomes `Began::Mark`. In the skeleton the mark comes from today's `mark_reached` on the mixer's delivery thread (`verbatim-speech/src/manager.rs` 807 to 814), which stamps it; from the product phase the speech reducer stamps it.
- From the product phase the speech reducer keeps the latency records, writes the line on its thread and answers the control plane's `Latency`, a request Core's shell posts to it (Dickson, 2026-12-07). Reason: the alternative, the speech reducer posting each completed record to Core's shell thread, wakes that thread once more per announcement.
- The interim lock on Core's shell thread is listed with the shells' others in the ratchet (design.md, "Checks from the first commit") and goes with today's `verbatim-speech` (skeleton.md 192).

## 7. Core's effects

- `Effect::Say(UtteranceId, KeySeq, Speech, Unsaid)`; the shell completes the `Path`.
- `Effect::Log(Traced, Decision)`, `Traced { Of(TraceId), OutOfTurn }`: the trace of the entry the decision is about; `OutOfTurn` for a decision about a peer or the reducer's own records. A replaced entry's decision names the replaced entry's trace, so `queue.replace` returns the replaced entries' traces rather than their count (`queue.rs` 230, `reducer.rs` 834 to 845).

## 8. The clock

Every stamp is a `Time`, microseconds on the run's shared clock (`verbatim-model/src/peer/message.rs` 17 to 21): `verbatim_process::clock::now_us`, the performance counter plus one offset the guardian takes and hands to every process in `VERBATIM_CLOCK_OFFSET_US` (`verbatim-process/src/clock.rs` 1 to 30, 100 to 112, 175 to 178), which a launched process refuses at start when malformed (`clock::start`, called first in `verbatim-reader-windows/src/bin/outpost.rs` 88 and `listener.rs` 79). The performance counter is the same in every process on Windows 10 and later (clock.rs 1 to 12).

| Stamp | Taken by | Code |
|---|---|---|
| `Press.at` | the hook thread, at the hook procedure | `verbatim-input-windows/src/hook.rs` 97, 392 |
| `Tell.at` | the reader, at the event's callback | `verbatim-reader-windows/src/platform.rs` 284 |
| A reader step's time | the reader's main thread | `verbatim-reader-windows/src/shell.rs` 343 |
| `Spent.began`, `ended` | the reader's worker thread | new, beside `calls::take` |
| Core's step time, `stepped`, `joined`, `ran`, `Out.asked`, `Out.sent` | Core's shell thread, read once per step and given as `now` | `reducer.rs` 519 |
| `said` | Core's shell thread, as it applies the `Say` after the step | new |
| `SpeechProgress::Mark.reached` | the mixer's delivery thread in the skeleton, the speech reducer after | new |
| The speech stamps | the ledger, as each callback or input arrives | `latency.rs`, `clock: now_us` |
| The device clock's report | converted from the `Instant` the audio thread gives, which Windows takes from the same counter | `latency.rs` `audio_heard` |

`Time` derives `Default`; no stamp here is ever a default, since every one is taken where its variant says, and the hook's last key decodes its empty value as `NoneYet`.

## 9. Decisions for Dickson

None open.

Recorded as Claude's (2026-12-07), for Dickson to reverse: the levels in 3.2 and 3.4; Core's filter handed to its children; the 64 MiB cap and channel bound with the judged lines exempt; the caller of the queueing call naming the cause; `said` stamped by the shell; `Out.asked`; the reader's request holding its running `Spent`; the last key's `NoneYet`; the log files' names; `Spent` on answers and checks; `Event.at` moved into the cause; dues and late results beginning their own traces; the stage labels; `TOTALS` replaced by the line's totals; the last key kept as the hook's one value.

## 10. Tables

### Facts added or changed

| Fact | Owner | Writers | Readers |
|---|---|---|---|
| A trace's number | Core's reducer, its counter | the reducer, at an input that begins a trace | entries, the path, logs, control frames |
| A cause (its trace, where and when it began, its step) | the queue entry, `Waiting` then `Front`; an immutable value copied into the entries its job queues, as `latest_key` is | the reducer, at `join` | the reducer, at `say` and `log` |
| A tell's time, and the listener's check of it | the tell, then its entry's cause (`Event.at` removed; `Spent` parsed out of the `Checked` Core keeps) | the reader | the reducer; the probe through the cause |
| When a request was asked | `Out.asked` | the reducer, once | the reducer, at delivery |
| A request's running `Spent` in the reader | the reader reducer's record of the request | the reducer, at each completion of the request's jobs | the reducer, as it answers |
| When an entry joined, when its job ran | `Waiting.joined`, `Front.ran` | the reducer | the reducer, at `say` |
| A job's asks' figures | `Front.asks` | the reducer, at each delivery to the front | the reducer, at `say` |
| A reader's work behind an answer or check | the reader's reducer, carried in `Spent` | the worker's stamps, folded by the reducer | Core's reducer |
| When speech reached a mark | the speech reducer | it | the reducer, as `Began::Mark` |
| An utterance's path | the ledger's record of the utterance | the reducer makes it; the shell stamps `said` and hands it over | the ledger |
| An utterance's speech stamps | the ledger's record | the speech callbacks or inputs | the ledger |
| The last key the hook saw | the hook thread | the hook thread | the ledger, at an utterance's queue |
| A completed latency record | the ledger's ring | the ledger, once | the log line, `Latency` |
| The log filter | each process, at its start | `RUST_LOG`, Core's settings; Core's launcher for a child | the subscriber |
| A log file | the writer of its process; a child's file is one of its launch resources (protocol.md, change 1) | the writer; the panic hook once | the harness, `perf.rs` |

No fact is held twice, checked by grep: `Event.at` was the only other holder of a tell's time in Core (`event.rs` 19, 115, 129) and goes; the check's `Spent` is parsed out of the `Checked` that `Event` keeps (`event.rs` 24, 121, 133); Core holds no key time beyond its step (`HeldKey` holds the number only, `keys.rs` 99 to 102); the ledger keeps no stamp once a record is complete; the old ledger's `event_observed_at_us`, `speech_queued_at_ms` and `audio_started_at_ms` beside its `Stages` (`latency.rs` 44 to 52), the same times twice, go.

### Decisions made outside Core's running job

| Decision | Where | Facts | Sees them, in order? |
|---|---|---|---|
| Which trace an entry carries | the caller of the queueing call: a job's `Cx::queue`, or the reducer stepping an input | the running job's cause, or the input being stepped | yes: each caller passes the cause it holds |
| A job's asks' figures | the reducer, at delivery | the answer's `Spent`, the request's `sent`, the step's time | yes |
| A reader's work figures | the reader's worker shell | its own clock and call count | yes |
| When a record's line is written, and whether its trace already has one | the ledger | the utterance's first frame, clock report and end; the ring's traces | yes: in the speech side's order, under one lock in the skeleton and on one thread after |
| The last key before an utterance | the ledger | the hook's value | no: a guess that can only cost the sentence, marked as such (4.4) |
| Drop a line past the cap | each writer | its own count | yes |
| A run failed by a defect | the harness, after the body | every log of the launch | yes, read whole |

### Mechanisms added for speed

None. The writer thread is not for speed: it keeps blocking I/O off the reducers, a rule. Its cost is measured (section 11).

### Lifecycle states added and removed

- Added: the ledger record's `Said | Queued | Started | Playing | Done`; the writer thread, from the process's start to its end; the reader request record's running `Spent`, a field of its existing variants.
- Removed: the old ledger's `speech_requested`, `line_written` and `ended` flags and its optional stamps; the per-message replacement rule of `event_received`.
- Timers: none. Waiting states: the writer's channel.

### Endings

| Started | Ends on success | On failure | At its limit | When its owner exits | When the user leaves |
|---|---|---|---|---|---|
| A trace | its last entry runs | a job gives up | the half-second check gives up its request | Core's exit | a key's cut ends its jobs (`latest_key`) |
| An utterance's record | its line is written | the utterance fails | eviction from the ring | Core's exit | stopping all speech or dropping stale speech drops it |
| The writer thread | the process's clean end, after writing what is queued | a write error: the line is dropped (as `log_internal_errors(false)` today) | the size cap stops non-defect lines | the process's end | |
| A log file | closed with its process | | the cap | | pruned after ten launches |

## 11. Cost per event, and its measurement

| Piece | Per event | Measured by |
|---|---|---|
| `Spent` on an answer or checked tell | 89 bytes JSON, two clock reads per worker job; no call, write or wake | an encoder test pins the size; the worker's processor time in `cargo xtask trace scenario --samples` |
| The cause, `joined`, `ran`, `Asks` | about 40 bytes per waiting entry, about 80 on the front, a few additions per answer, all on Core's thread | Core thread's processor time per event in `conhost_flood` before and after |
| The path on `Say` | about 140 bytes moved per utterance, one clock read on Core's shell thread | as above |
| The ledger | one record per utterance until its line; 256 records and about 1 MiB kept | as today's ledger |
| Logging at `info` | Core: one line per announcement, one possible wake of `verbatim-log` after the first audio; readers: none per event | `cargo xtask trace scenario` wake-ups of `verbatim-log` per announcement in `measure_keys_text_box` and `conhost_flood`, 20 runs at most |
| Logging at `debug` in the harness | a format and a send per line on the logging thread, the write moved to the writer | the outpost's event thread's processor time in `conhost_flood` at the harness's default filter, before and after |

## 12. Tests

Chosen from design.md, "Three kinds of test": this is logic that needs no recording, so unit tests, and the measure set end to end.

- Core: a key's `Say` carries a path whose cause is the key's and whose stages add up to the cause-to-said time; a tell's; a job queued by another of its trace; asks with `Spent::Worker` and with a reader's end; blocking work; a replaced entry's log names its trace; a mark's result begins a trace with `Began::Mark`; a listener item stepped while a job awaits an answer begins its own trace; an ask made while its reader starts; a `NoWorker` answer. Each run once with a broken sum to see it fail.
- The outpost's reducer: a caret key's request folds its jobs' `Spent`, its wait for the caret outside `working`.
- The model: a `Spent` with `ended < began` does not decode, shown failing on a decoder that accepts it.
- The ledger: one line per trace; a cut before the first frame writes none; with and without the device clock; ended before the clock; eviction keeps an owed record; the last key later than the queue leaves out the sentence.
- The writer: past the cap, ordinary lines go and defect and fallback lines stay; the panic hook's line reaches the file in a child process that panics.
- `perf.rs`: a line of today and one of the new parse to the same labels; a count with a comma fails.
- End to end: `cargo xtask measure` on the rewrite's slice (the caret key and focus) writes `stages.txt` with every event stage; the harness still fails a run on a defect line, kept.

## 13. Sequences

1. **Merged events.** The listener's outbox replaces a waiting value change A with B of the same key; only B is sent, so the trace begins at B's `Tell.at`, and A, in the listener's input ring, has none in Core. If A's tell reached Core and waits as an entry, B's arrival replaces it: the `Replaced` decision is logged under A's trace, and the line, if B is spoken, counts from B. A burst's earlier events are not counted (Limits); the last-key sentence is unaffected.
2. **A key with no speech.** A key that runs a command begins a trace whose job says nothing, so no path and no record, and its decisions are logged under its trace; a key that only passes queues nothing, begins no trace, and any decision about it is logged `OutOfTurn`. The hook's last key is updated, so the next announcement's sentence counts from it.
3. **Speech cut by the next key.** Key 1's job says U1 (trace 1); key 2's cut reaches speech before U1's first frame: U1's record is dropped, no line. Key 2's job says U2 (trace 2): its line, and the sentence from key 2. Had U1 played first, its line was written at its first frame or, on a clocked device cut before the clock passed it, at its end, as today.
4. **Say-all.** The first chunk is said by the key's trace. Each mark reached is posted with `reached`; its result job begins a trace with `Began::Mark`, reads the next lines (asks) and says the next chunk; that line counts from the mark, and its wait behind the chunk still playing is reported, not counted. A key ends say-all: the reading job's ask is withdrawn, no further line.
5a. **A caret key.** Key 3's job asks the outpost; the batch runs to `WaitForCaret` on the worker (job 1), the root holds it, a look at the first due finds no change (job 2), a look at the next finds the caret moved (job 3), and the rest of the batch runs on it. The answer's `Spent` spans job 1's start to job 3's end, `working` their sum, 31 calls: the line shows "reads" as the jobs' time and "waiting in the reader" as the wait for the caret.
5. **An outpost ends mid-announcement.** The focus job (trace 7) asks outpost generation 4, which dies: the request ends `ReaderEnded` with no answer, so its time goes to "asks never answered". The job gives up, saying nothing, so no line; or it says what it had, and the line shows the unanswered ask. The new outpost's `reattach` (protocol.md, change 1) begins its own trace and says nothing. A late answer of generation 4 is `Late`, logged under `OutOfTurn`, and its `Spent` is dropped.
6. **A Core restart.** The ledger's records and the trace numbers go with Core; the new Core numbers from 1. Core's lines before and after are in one file, with the guardian's line of the new Core's start between them.

## 13a. Size

NVDA's lines for this behaviour: `nvda/source/logHandler.py`, 713, its logging; NVDA has no latency record. Today's: the ledger 680 lines without tests (`latency.rs`), the logging setups 40 (`main.rs`, `child.rs`). Estimated here: the logging setup and writer 150; the ledger 400; Core's cause, path and asks 90; `Spent` 40; `perf.rs` 40. About 720, about 1.0 times NVDA's logging, a figure to report.

## 14. Limits

- A burst merged in a reader, or replaced in Core's queue, is measured from its last event.
- A due's or late result's speech is measured from the due or the result, not from the key behind it, and a late answer's own read is not in it; the last-key sentence gives the key's figure. A lock key's announcement, due 30 ms after the key, is one.
- Lines queued but not written when a process dies of a panic or a crash are lost; its panic line and its input ring are not.
- A step's own work shows in the stage after its stamp, never on its own, since the reducer's stamps are taken before each step.
- Trace numbers recur after a Core restart.
- The pipe alone, without the work on each side, is not a stage: the crossings in the line include the reader's dispatch and Core's rest of the step; the `crossing` example measures the pipe itself (measuring.md, "One crossing between processes").
- In the skeleton, Core's shell thread takes the ledger's lock once per utterance, until the speech reducer.
