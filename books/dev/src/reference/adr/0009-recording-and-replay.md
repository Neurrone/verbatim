# ADR 0009: Recording and replay

## Status

Accepted. This record holds the decisions behind Verbatim's recording of its own runs and the replay over it, which [ADR 0008](0008-verification-without-recordings-of-nvda.md) chose as the fast check.

## The problem

A bug found in a live run, by a scenario or by a user, should reproduce without making it happen again, including a bug nobody anticipated. The replay must run on any machine, Linux included, without Windows, COM or the applications, and must re-run as much of Verbatim's own code as it can. The cost on the event path must stay at a memory copy: no file write, no wake and no wait on a thread that decides what is spoken.

## The options weighed

- **A world server**: a model of each application's state over time, answering any call from recorded snapshots by staleness rules. Rejected: it modelled, in a large crate with its own rules, what a recording of Verbatim's own run answers by the run itself. It saved a re-recording in two cases only, a read made one world input later and a key decided otherwise, and a re-recording is one live run by one command.
- **A separate recorder that reads around events by its own policy.** Rejected: it guesses what Verbatim will ask, which ADR 0008 rejected.
- **A second schedule, in which an old recording tests a changed build that sends more, fewer or reordered messages.** Rejected (2026-12-22): it would have to predict when each message arrives and which recorded answer a changed call gets, where the point of a recording is that what happened is read from it. Such a change is recorded again, by one live run and one command.
- **Recording above the parse, the readers' typed answers.** Rejected: a misreading in the parse could not be found at replay. Recording the raw answer below the parse re-runs the parse.
- **A stand-in for each shell in the replay.** Rejected for a neutral half over a trait of recorded raw calls, which the replay runs as the product does, so the stand-ins cannot drift from the shells.
- **Recording by hand at each call site.** Rejected: a forgotten site is a silent gap. One API trait per boundary, recorded by one decorator, makes an unrecorded input fail to compile.
- **One hand-written line for a stretch of work that no replay runs**, such as a whole save of the settings. Rejected (2026-12-31): it names what our own code did, not which call waited or failed, and a call that nobody wrapped leaves a gap that nothing shows.
- **A second macro for the calls that no replay makes, whose live functions ask for a proof.** Rejected (Claude, 2026-12-31): a second mechanism beside `api!`, which one word in a list replaces.
- **Clippy's list of forbidden functions alone.** Rejected (Claude, 2026-12-31): a function not yet on it gets through, and the list writes no line.
- **The calls that no replay makes typed in the format, a variant for each list.** Rejected (Claude, 2026-12-31): a renamed list would lose every recording that names it.
- **Writing a recorded line straight to files, in place of the ring.** Rejected (2026-12-22): the ring and the files are then two places to write, a recording started while Verbatim runs has to join them, and a writer meets the disk.
- **Each thread writing its line to the ring and to a file.** Rejected (2026-12-22): every line is written twice on the thread that makes it. It would lose less only where a process dies with nobody left to save its ring.
- **A writer that waits for room when the copying falls behind.** Rejected (2026-12-22): a stalled disk would hold up speech until the guardian restarts Core. The recording ends instead, and says so.
- **A crate or a Windows facility for the ring.** Rejected (2026-12-20): `rtrb` keeps its buffer within one process, shared-memory queues such as `ipmpsc` make a writer wait when full, and an in-memory ETW session needs the right to control traces, caps an event's size and is a second encoding.
- **Dumps that replay only from Verbatim's start.** Rejected (2026-12-20): a ring holds minutes, and a bug in real use comes after hours. Core and the readers write checkpoints.
- **A saved copy of Core's state written by hand.** Rejected (Claude, 2026-12-20): it drifts from Core's records as they change. Core's state is one value that derives its saved form.
- **Core's records as plain numbers, with what cannot be saved in a table beside them.** Rejected (Claude, 2026-12-20): a request would no longer be answered by a token's drop, and state about an owner would leave the owner's record.
- **Requests that hold a closure in a table of their own**, so that no check at run time is needed before Core is saved. Rejected (Claude, 2026-12-20): who awaits a request would have two owners, and a generation's end would have to find both.
- **A reader's call caches emptied at a checkpoint.** Rejected (Claude, 2026-12-21): a replay from the start never empties them, so it would make other calls than the live reader. They are saved.
- **A dump at each panic a worker catches.** Rejected (Claude, 2026-12-20): it would copy every process's ring, for any number of panics. The input waits in the ring for the next dump.
- **A dump's logs cut until they agree.** Rejected (2026-12-22): they are copied one after another, and what a sender's log lacks is in its receiver's.

## Decisions

How each works is [Recording and replay](../../explanation/design/recording.md), and for the copying, starts and stops [Copying the ring to files](../../explanation/design/copying-the-ring.md), and for checkpoints and dumps [The ring, checkpoints and dumps](../../explanation/design/dumps.md).

- **What is recorded**: every value that reaches Verbatim from outside, raw, below the parse; every hand-off between Verbatim's threads and processes, by its content once; every reducer's inputs in take order. The synthesizer's audio is not recorded. (2026-12-09)
- **One typed raw trait per boundary**, recorded by a decorator and replayed by one implementation; only `Recorded<A>` can write an input line. (Claude, 2026-12-11)
- **Every call outside Verbatim goes through `api!`**, whether or not a replay makes it: a call is what something outside decides, by its answer or by how long it takes. (2026-12-31)
- **Code that decides or interprets is replayed**, the clipboard's thread among it. Files copied to the clipboard are not in a recording. (2026-12-31)
- **A call that no replayed code makes is in a list marked `passed`.** Its line starts with `outside` and names no list to the loader, so such a list is added, renamed or removed with no recording touched. (Claude, 2026-12-31)
- **Only the recorder's own crate makes a recorder that writes nothing**, and a live function is private to the crate that owns its call. (Claude, 2026-12-31)
- **Matching** by place: a call is answered only by its thread's next line, which must be a call equal to it. The replay searches no further, and a call with no answer is a miss, never a default. (Claude, 2026-12-22)
- **One replay, in the recorded order.** It lists each miss and goes on where it can; any miss or speech difference fails the scenario. A reader's changed content in the same place is tested through to Core's speech. (Claude, 2026-12-22)
- **A change that adds, drops or reorders messages** is recorded again, never replayed over the old recording. (2026-12-22)
- **Any speech difference, rewording included, forces a fresh recording**, and is reported. (2026-12-09)
- **Remote programs** are re-run from their cutting to their decoding; one the current build builds otherwise is a miss. (2026-12-09)
- **The completeness check**: the replay over a live run's own recording, with the same build, says exactly what the live run said. (Claude, 2026-12-09)
- **Enabling** by `--record <level>` and `--record-folder <path>` at a start, and by the control request `StartRecording` while Verbatim runs, ended by `StopRecording` (2026-12-22); levels `detailed` and `video`, no size cap and no default folder; the suite runs at `video`. (2026-12-09)
- **No thread is added** but one background thread per process, which copies the ring to files; the hook's and the audio thread's records go through rings of their own. (2026-12-09)
- **One recording process**, `verbatim-recorder.exe`, started by the guardian only when recording is on, owns the recording and outlives the guardian until it is done; finalizing seals every log into one database. (2026-12-09)
- **It saves while the recording runs**, reading the logs' files on every 5 seconds, so that a stop or a quit waits for little: an exception to the rule on timed wakes, since a wake for each write would come ten times a second from every process. The logs stay the recording until the seal, so its death loses nothing. (2026-12-23)
- **The video's audio** is Core's tap, a sound file per generation joined at the end, since loopback capture hears nothing from the suite's null device. (Claude, 2026-12-09)
- **The announcement**: Verbatim says the level at every Core generation's start, uncounted by the restart budget. (2026-12-09)
- **A process started while a recording runs learns it on its command line** (Claude, 2026-12-10); a reader that is already running is told by Core's `StartRecording` and `StopRecording`, which it does not answer. (2026-12-22)
- **The synthesizers' hosts have no recorder**, since synthesizers as extensions replace them (2026-12-31); Core's speech side records the link from its own side. (Claude, 2026-12-10)
- **The trace while recording** stays in the ring, and a background thread copies the ring to files. So each line is written once by its own thread, a recording starts by starting to copy, and the parent process saves what was not yet copied when a process ends. (2026-12-22)
- **No thread on the event or speech path ever waits for the copier or a disk.** A ring full of lines not yet copied ends the recording in that process, visibly, so a recording still never hides a gap. (2026-12-22)
- **The copier wakes itself ten times a second** while its process records, an exception to the rule on timed wakes: a wake by a writer took up to 12.4 ms on the writer's thread. (2026-12-22)
- **A reader that ends while it records waits up to 1 second for its copier's last look**, once its work is over, since nobody is left to save the ring of a crashed Core's reader. (2026-12-22)
- **A recording asked for while Verbatim runs begins at the request**, not at an older checkpoint, so the messages that start it are not in it. (2026-12-22)
- **Core asks the guardian on a private pipe of its own**, two requests with one answer each, and the thread that waits for one stop's seal may wait from the stop to its answer. (2026-12-22)
- **The database's format is version 1, made to last**: one table of lines, texts stored once as the JSON they were written as, audio passes in columns, no index, every table `STRICT`, and views for questions. Dropped: a table for each kind of call or message, about 70 and 80 of them, which change with Verbatim's types and save almost nothing, since a repeated text is stored once and SQLite reads JSON by path; and an index for finding a call's answer, since a view that reads the answers first needs none. (2026-12-23)
- **A stop always ends the recording**, and its answer names each log that is short, not recorded or cannot be replayed, with why (2026-12-22), then what the video lacks, in the same form (Claude, 2026-12-23). The user hears that it is being saved, and what came of it. (2026-12-23)
- **The user's exit saves a recording that was asked for first**, for at most 10 seconds, and a second exit quits at once; a recording made since the launch holds its quit instead, which the scenarios need. (2026-12-23)
- **A Core that crashes during a stop** ends the recording, and the next one does not record. (2026-12-22)
- **A Core that outlives its end by 2 seconds has its job ended at once**, and the delay of speech that is left where a crash and a stuck disk meet during a recording is accepted. (2026-12-22)
- **`DumpRecorder` always makes an ordinary dump**, recording or not, since every process always has its ring. (2026-12-22)
- **No zip**: a recording is a folder until the user-facing design. (Claude, 2026-12-09)
- **Extension hosts** record into their own subfolder, with each module's bytes. (2026-12-09)
- **The speech reducer is re-run**, and the replayed Core hears of its speech from it. The synthesizers' hosts and the audio thread are not: what they told speech is taken from the recording, since a synthesizer's audio and a device's timing are nothing a replay can make again. (Claude, 2026-12-24)
- **What replayed code decides is compared, with its content; what other code did is recorded for debugging and never fails a replay**, since a replay could only judge the old run by it. An exception is decided by Dickson before it is built. (2026-12-27)
- **A new command breaks no older recording that does not press its key.** A table of keys that differs is a note. (2026-12-27)
- **A recording is made complete where a replay would need a guess**, by a change of format if need be, since a rule that guesses leads to more of them. (2026-12-22)
- **The recorder has no privacy checks**: whoever records keeps the desktop clear. (2026-12-04)
- **A crash's dump and the video lie beside the database**, which lists them, so that a recording is shared whole. (2026-12-21)
- **No compatibility for old recordings or dumps.** A format change converts the committed ones where every new value can be worked out from the old recording, since a value made up would have a replay test what never happened; else they are made again. The converter is not committed when the recordings are fixed in the same commit. (2026-12-27)

## Limits

The limits are listed with what a recording still shows in [Recording and replay](../../explanation/design/recording.md#limits). The main ones: a user's recording replays exactly only with the build that made it, and a fix that reads something new needs a scenario; Windows-only code, COM and the applications are seen from their recorded calls, not re-run; and a machine crash loses about the last second.
