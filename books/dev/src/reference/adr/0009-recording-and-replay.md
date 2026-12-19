# ADR 0009: Recording and replay

## Status

Accepted. It holds the decisions behind Verbatim's recording of its own runs and the replay over it, which [ADR 0008](0008-verification-without-recordings-of-nvda.md) chose as the fast check. How it works today is [Recording and replay](../../explanation/design/recording.md).

## The problem

A bug found in a live run, by a scenario or by a user, should reproduce without making it happen again, including a bug nobody anticipated. The replay must run on any machine, Linux included, without Windows, COM or the applications, and must re-run as much of Verbatim's own code as it can. The cost on the event path must stay at a memory copy: no file write, no wake and no wait on a thread that decides what is spoken.

## The options weighed

- **A world server**: a model of each application's state over time, answering any call from recorded snapshots by staleness rules. Rejected: it modelled, in a large crate with its own rules, what a recording of Verbatim's own run answers by the run itself. It saved a re-recording in two cases only, a read made one world input later and a key decided otherwise, and a re-recording is one live run by one command.
- **A separate recorder that reads around events by its own policy.** Rejected: it guesses what Verbatim will ask, which ADR 0008 rejected.
- **Answering calls by their order per thread, as a record-and-replay debugger does.** Rejected: any reordered, regrouped or dropped step forces a re-recording, so the corpus breaks on every change to Core's batches.
- **Recording above the parse, the readers' typed answers.** Rejected: a misreading in the parse could not be found at replay. Recording the raw answer below the parse re-runs the parse.
- **A stand-in for each shell in the replay.** Rejected for a neutral half over a trait of recorded raw calls, which the replay runs as the product does, so the stand-ins cannot drift from the shells.
- **Recording by hand at each call site.** Rejected: a forgotten site is a silent gap. One API trait per boundary, recorded by one decorator, makes an unrecorded input fail to compile.
- **A ring in memory for the trace and a second copy on disk.** Rejected while recording: every input would be written twice.

## Decisions

- **What is recorded.** Every value that reaches Verbatim from outside, raw, below the parse; every hand-off between Verbatim's threads and processes, by its content once; every reducer's inputs in take order. The synthesizer's audio is not recorded, so the mixer is not re-rendered. (2026-12-09)
- **One typed raw trait per boundary, recording a decorator, replay one implementation.** Each method is exactly one call and decides nothing; only `Recorded<A>` can write an input line. (Claude, 2026-12-11)
- **Matching.** A call is answered by the recorded call of the same process, kind, arguments, epoch and maker, the k-th by the k-th; the epoch counts world inputs at arrival, so a change to filtering moves no epoch. A call with no answer is a miss, never a default. (Claude, 2026-12-09)
- **One test replay that never stops early**, listing each miss, in place of a separate exploration mode; CI fails a scenario on any miss or speech difference. (Claude, 2026-12-09)
- **Any speech difference, rewording included, forces a fresh recording**, and is reported. (2026-12-09)
- **Remote programs** are re-run from their cutting to their decoding; a program the current build builds the same is answered by its recorded raw results, and one built otherwise is a miss, since a recording cannot answer a path its run did not take. (2026-12-09)
- **The completeness check** replaces a world server's honesty check: the test replay over a live run's own recording, with the same build, must say exactly what the live run said. (Claude, 2026-12-09)
- **Enabling.** `--record <level>` and `--record-folder <path>`, parsed once; no setting, no size cap, no default folder. Levels `detailed` and `video`; the suite runs at `video`. One live encoding for every run. (2026-12-09)
- **Threads.** Each thread writes its own lines under one lock per process into memory-mapped segments; a segment thread per process makes and touches each segment before handing it over, so no root waits on I/O at a first touch; the hook's and the audio thread's records go through rings of their own, drained with no wake added. No other thread is added. (2026-12-09)
- **One recording process**, `verbatim-recorder.exe`, started by the guardian only when recording is on, owns the whole recording at both levels and outlives the guardian until it is done; no separate screen-copying helper. (2026-12-09)
- **Finalizing seals** every log into one database and deletes what it sealed, keeping every file and saying so if sealing fails; sound files are deleted once the join succeeds. (2026-12-09)
- **The video's audio** is Core's tap writing a sound file per generation, joined at the end, over audio streamed to the recording process and over loopback capture, which hears nothing from the suite's null device. (Claude, 2026-12-09)
- **The announcement.** Verbatim says the level at every Core generation's start, restarts included; the restart budget does not count it. (2026-12-09)
- **How a process learns it records.** On its command line, as Core does, every argument quoted, so no message is added to Core's protocol and no second pipe read comes before a reader's first. (Claude, 2026-12-10)
- **The synthesizer host records nothing**; Core's speech side records the link from its own side, so no protocol message is added. (Claude, 2026-12-10)
- **The trace while recording** goes into the recording's log, not into its ring, so no line is held twice. (2026-12-09)
- **No zip**: a recording is a folder, for the end-to-end suite; one file for users comes with the user-facing design. (Claude, 2026-12-09)
- **Extension hosts** record into their own subfolder, which Core's shell lets the host's AppContainer write only in a recorded run, and each module's bytes are recorded. (2026-12-09)
- **The speech side and the mixer** are not re-run until the speech reducer makes them one; a stand-in answers Core's speech with Verbatim's recorded lengths. (Claude, 2026-12-11)
- **No compatibility for old recordings**: the code reads only the current format, and a format change ships a one-way converter run once over the corpus. (2026-12-09)

## Limits

The limits are listed with what a recording still shows in [Recording and replay](../../explanation/design/recording.md#limits). The main ones: a user's recording replays exactly only with the build that made it, and a fix that reads something new needs a scenario; Windows-only code, COM and the applications are seen from their recorded calls, not re-run; recording begins only at a start; and a machine crash loses about the last second.
