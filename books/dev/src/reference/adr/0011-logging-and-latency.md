# ADR 0011: Logging and latency

## Status

Accepted. Each decision is Dickson's unless marked as Claude's. The mechanism is in the [`verbatim-log`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-log/src/lib.rs) and [`verbatim-control`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-control/src/lib.rs) guides and the code.

## The problem

Every process must log without a thread on the event or speech path ever waiting on a file, and a developer must be able to say, for any utterance, how long each stage from the event or key to the first audio frame took, across processes, with one clock.

## The options weighed

- **Each thread writing its own file.** Rejected: a write on a deciding thread is I/O on the event path. One writer thread per process takes lines from a bounded queue.
- **A writer that blocks when its queue is full.** Rejected: a full queue would stall the event path. The writer is `tracing-appender`'s in lossy mode, bounded in lines, and its count of dropped lines fails a run.
- **Latency answered by Core's thread.** Rejected: each `Latency` request would wake Core and hold the ledger's lock there. The control connection's own thread reads the ledger under its lock, as it answers `SendKeys`.
- **Per-process clocks.** Rejected: stamps from different processes could not be compared. Every stamp is on one shared clock.

## Decisions

- **One clock.** Every stamp is a `Time`, microseconds since the Unix epoch on the run's shared clock: `verbatim_process::clock::now_us`, the performance counter plus one offset the guardian takes and hands to every process in `VERBATIM_CLOCK_OFFSET_US`; the performance counter is the same in every process on Windows 10 and later. A key's press is stamped at the hook procedure, a tell at the event's callback, a worker's job around it, Core's step once per step, `said` as the shell applies the `Say`, the speech stamps as each callback arrives. No stamp is ever a default.
- **One writer thread per process**, on `tracing-appender` in lossy mode with its bound in lines, and the trace in spans with one trace id from cause to speech.
- **The log folder** is `logs\<guardian's pid>` beside the executables, made by the guardian, which keeps the last ten launches, and handed to each process in `VERBATIM_LOG_FOLDER` as `folder:` and its path, or `unmade` (Claude, 2026-12-10). A process's log has no limit of size or age.
- **Deliberate ends only** drain queued lines: `log::finish()` waits for them, at most 1.1 seconds (Claude, 2026-12-10).
- **Latency stages**: the `LatencyStageKind`s with a count on a stage, in control protocol version 8 (2026-12-07 and 2026-12-17); the ledger keeps the last 100 finished records with no spoken text (2026-12-18); the control connection's own thread answers `Latency` (2026-12-17).
- **Scope** (2026-12-17): the trace written beside a dump of Core is the trace's ring item's, and the measurement of the 1-second silence across a restart is containment's, with `InjectFault`.

## Limits

- A burst merged in a reader, or replaced in Core's queue, is measured from its last event.
- A due's or late result's speech is measured from the due or the result, not from the key behind it; the last-key sentence gives the key's figure.
- Lines queued but not written are lost on every end that is not deliberate: a crash, a panic on any thread, a start failure; its panic line, its input ring and its recording are not.
- A line dropped past the writer's bound is lost, a defect line included: its run fails by the count, but the line's text is gone.
- At the end of the Windows session only the guardian writes its last lines. Core, the readers and the recording process end as Windows or the guardian's job ends them ([ADR 0010](0010-the-guardian.md)).
- A line another thread logs while `log::finish` runs can be lost and not counted: the count is taken as the end begins.
- The queue bounds lines, not bytes, so 16,384 long lines hold as much memory as their text.
- Closing lines are counted by process name over a launch, so after a Core crash a name two processes had in turn, such as `listener`, can have a closing line more than its deliberate ends, which would hide one lost later. The crash itself fails the run.
- A step's own work shows in the stage after its stamp, never on its own.
- The hook's own lines show `[-]`, since a key's trace begins in Core. A key's "input" line is written after its step, so a step that panics or hangs on a key leaves no line naming it.
- Say-all is a chain, each part's trace naming only the one before it.
- A reader whose window of 64 unhandled messages is full replaces a waiting event with a newer one of the same key and logs nothing for it (`Outbox::add`).
- A write to a child that fails only as it completes, a message Core cannot decode, and an answer whose request is gone are logged with no trace; the last names the request's number.
- The pipe alone is not a stage: the crossings include the reader's dispatch and Core's rest of the step; the `crossing` example measures the pipe itself.
- In the skeleton, Core's shell thread takes the ledger's lock once per utterance, until the speech reducer, and can wait there for one copy of at most 100 records.
- A hung window's event and its hung tell share an id, so at most one has a latency line. A trace whose first utterance is cut before its first frame has no line for its later ones, and one that speaks again after 256 others were measured has a second.
- A listener batch handled across workers sends only the last worker's `Worked`.
- The synthesizer host may write no closing line at a quit: Core's job can end it first.
- A launch killed before it is the guardian, such as while it waits for a handover, leaves what it met on the standard error it was given alone, and in no log.
