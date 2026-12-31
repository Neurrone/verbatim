# Recording and replay

Verbatim records its own runs, and the replay runs its platform-neutral code again over a recording. Every value that reaches Verbatim from outside is recorded raw, whether or not anyone thought it mattered, so a bug nobody anticipated reproduces without making it happen again. The replay runs on one thread, never starts COM or calls Windows, and works on Linux.

The decisions and the options weighed are in [ADR 0009](../../reference/adr/0009-recording-and-replay.md). [Copying the ring to files](copying-the-ring.md) has how lines reach files, and how a recording starts and stops while Verbatim runs; [Look inside a recording](../../how-to/recordings.md) has the commands. The mechanisms are in the docs of [`verbatim-windows-calls`](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-windows-calls/src/lib.rs), [`verbatim-recording-line`](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-recording-line/src/lib.rs), [`verbatim-recording`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-recording/src/lib.rs), [`verbatim-recording-db`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-recording-db/src/lib.rs), [`verbatim-recorder`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-recorder/src/main.rs) and [`verbatim-scenario-replay`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-scenario-replay/src/lib.rs).

Terms used here:

- **Log**: what one process wrote. A **recording** is one session's logs, sealed into one database.
- **Line**: one JSON object in a log, one fact.
- **Call**: one call across Verbatim's own boundary, into Windows, an application or the file system.
- **Hand-off**: an item one of Verbatim's threads gives another, or a message on a pipe between its processes.
- **Miss**: something the replayed code does that the recording has no answer for, or a recorded line it never used.
- **Departure**: a hand-off in its recorded place whose content differs.
- **Note**: something the replay tells that fails nothing.

## What is recorded, and where

- **Calls are recorded below the parse.** What an answer means is decided in neutral code, which the replay runs, so a misreading is found there. Each boundary is one API trait whose every method is one call and decides nothing.
- **An unrecorded input does not compile.** The same declaration writes the trait, what records it and what replays it, and nothing else can write an input's line.
- **An object's release has a start and an end, as a call has**, since it can cross into the application and wait there: a `release` line as the drop begins, and a `released` line once Windows has returned. The replay passes over both, and a release with no end was cut off by its process's end or a panic (Dickson, 2026-12-31).
- **What a live thread does that no replayed code does is a call too**, named `outside`, such as `outside make_client` or `outside launch_child`, so that its time and its failure are in the recording (Dickson, 2026-12-31). The replay passes over it. It takes no argument: the lines beside it, or its thread's name, say what it was done to. None is written to hold another call, so a start is written as its parts, and what reads files or processes by calls of its own has only those. Five things need none: what cannot wait, such as the start of a thread that nothing waits for; a wait for work, which is what lies between two of a thread's spans; a cancel of another thread's call, which waits for nothing; the count of a clone, which its `copy` line follows; and a copy of a value already in the process. The keyboard hook's thread writes none, since a key waits for it: what it posts is seen as it is taken. wxWidgets' work on Core's main thread has none either. One work that can wait has none: the snapshot of a hung or crashed child and its end after it. The crash watch that does both is given no recorder, which every launch of a reader would have to hand it. A hung child's lie between the `end_child` that asks for them and the line of its exit.
- **Every hand-off is recorded whole** as it is given, and named again as its receiver takes it. Every input of a thread, its timer and its clock reads among them, has a line, so the replay derives none.
- **A recording is made complete, never guessed around** (Dickson, 2026-12-22). Where a replay would have to search, assume or excuse, the missing fact is added to the recording.
- **A recorded line holds what was sent**, never only that something was (Dickson, 2026-12-27).
- **Audio is not recorded.** A chunk is held as its length, format, hash and leading silence, and an audio pass as a hash and its loudest sample.
- **The recorder has no privacy checks** (Dickson, 2026-12-04). A recording leaves nothing out, so whoever makes one clears the desktop first.

Within a process the lines are in one order, with the time read under the recorder's lock. Between processes the only order is the pipes': a message is received after it is sent. All processes share one clock, so sorting by time keeps both orders, except where a message is received in the microsecond it was sent; the replay lists that as a miss.

Extension hosts are not built; [their phase](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/extension-host.md) says what they will record.

## Enabling a recording

A launch takes `--record <level>` and `--record-folder <path>`, or a client asks while Verbatim runs. The level is `detailed`, the logs, or `video`, the logs with a video of the screen and Verbatim's own audio. There is no setting, default folder or size cap.

Core says the level at each of its starts, before the focus: "Recording enabled" or "Recording with screen and audio capture enabled". Where only the video failed it says "Screen and audio capture failed; recording without video". Where the recording process does not run it says "Recording failed to start", though each process still writes its log. The guardian's restart budget leaves the announcement out.

## The format

**Where a line is written.** Each process has one recorder: a lock over its ring, a window of its newest lines in memory. The writing thread encodes the line; under the lock the time is read and the line copied in. This is the same whether or not the run records, and a dump saves the same ring ([the crash trace](dumps.md)). While a process records, a background thread copies the ring to a file, and no writer waits for it.

**Whole and short logs.** A log is whole where its lines run unbroken to its process's end, or to the recording's stop. Any other says why it is short, and a lost line ends it, so a recording never hides a gap. A log whose copying began in mid-run says which lines it lacks, and replays only from its first checkpoint. A process that another log says was started, and that has no log, is named as not recorded. An end-to-end run fails on a short or missing log.

**Sealing.** The recording process writes every log into `recording.sqlite` and then deletes the files, so each fact has one home. Until the database has that name, the logs are the recording. A folder that cannot be sealed keeps every file, and its account, `recorder.jsonl`, says why. Loading then checks what one log cannot show, such as each message received having been sent.

**The runner's markers.** A scenario's runner marks each step before it sends the step's input, so a recording says which step its speech belongs to. Sealing puts the markers on Verbatim's clock.

**Extra files.** Crash dumps and the video lie beside the database, which lists them, so that a recording is shared whole (Dickson, 2026-12-21). The database loads and replays without them.

**Versions.** The code reads one version of the format, and has no fallback for an older recording or dump. When a change raises it, the committed recordings are converted where every new value follows from the old ones, and are otherwise made again. `VERSION`, in `verbatim-recording-line`, says what raises it. A user's recording is opened with the tools of the commit its header names.

## The recording process

`verbatim-recorder.exe`, which the guardian starts before Core and only when a run records, owns the recording and outlives the guardian until it is sealed. If it ends first, `verbatim-recorder.exe --finalize <folder>` finishes the folder by the same steps, and refuses while a process still writes there.

### Following the logs

The recording process saves the logs into the database as they grow, so that a stop has little left to do. It looks every 5 seconds, an exception to the rule on timed wakes: a wake for each write would come ten times a second from every process (Dickson, 2026-12-23).

- No writer waits for it, but who stops a recording or quits does, so it runs at normal priority: below normal, a busy machine kept it from hearing of the stop for seconds.
- It judges nothing and never reads past a stop, so a log followed and one read at once at the end give the same database.
- If it dies, or the database cannot be written, the logs are still whole.

### The video

The screen is copied at 15 frames a second into ffmpeg, from `PATH`. The sound is Verbatim's own, written by Core and joined at the end, since a capture of the suite's silent audio device would hear nothing. A line at time t is at t less the video's start. A join that fails keeps the video's files and stops nothing else.

## The replay

Core, speech's thread, the readers and the keyboard hook's decisions run again, each turn of each thread at its recorded place. A thread's cursor stands at its next line: a call or a clock read is answered by that line or is a miss, and what the thread hands on is held against it. A callback that ran inside a call is replayed inside that call's turn. What Core says and plays is decided and rendered again, and compared whole.

A thread that misses is run no further, while the others go on. At the end of a thread's log its replay stops with a note, since a process may end at any line.

Each Core of a recording, as after a restart, is replayed by itself with its readers. A recording begun in mid-run, or a dump, starts at a checkpoint. [How a recording is replayed](replay.md) has the detail.

**Extensions' rules** are in a recording as the text of their files, which the replay parses again: in Core's start values, and in the item that hands Core what a reload read. To try an edited rule on a copy of a recording, edit that text, and, for a rule the readers judge, the messages that gave them the rules. Where the replay starts at a checkpoint, the rules in force are in the saved states instead: edit them in Core's, and in the readers' that hold the rule.

### What is compared, and what is not

**What replayed code decides is compared. What other code did is recorded for debugging and never fails a replay**, since a replay could only judge the old run by it (Dickson, 2026-12-27). It is tested where it runs, and `cargo xtask recording open` lists what it tells of a fault. Beside Windows, the applications and Verbatim's Windows-only code, these are not run again:

- The guardian: its judging, its restarts and its dumps.
- Core's exit, and whether Windows ended a child. That Core asked for the child's end is compared.
- The control plane's answers, the text log, and the making of a recording.
- The settings' saver. What Core gave it to save is compared, as settings, so one added later counts as its default.
- The threads that play audio and the synthesizers' hosts. What they were given is compared, and what they did is an input.
- The keyboard hook's posts, and its answers with its state out of reach. Its decision of every other key is compared.

### What a changed build is tested on

A miss or a difference of speech or sound always fails. A departure fails a scenario's recording, and any that this build made; for what another build made it is listed, since the code may have been changed on purpose.

- **A new command never breaks an older recording unless its key is pressed** (Dickson, 2026-12-27). Another table of keys is a note that names each gesture and each field of the configuration that differs; a key decided otherwise is a miss.
- **Other content in the same place** goes on to its receiver, so a reader's changed answer is tested through to Core's speech.
- **An added, dropped or reordered hand-off** is a miss. The replay invents no place for an added one, and gives the receiver of a dropped one the recorded content.
- **A key or a message lost** before a later one that was taken is a miss. One that may have waited still as the log ended is a note.

So a scenario is recorded again when a change, made on purpose, does any of these:

- adds, drops or reorders a call, a clock read, a hand-off or a message;
- changes a call's arguments, a remote program's steps or a hand-off's content;
- decides a pressed key otherwise;
- changes speech or a sound, its wording or volume included.

### When recordings are replayed

`cargo xtask ci` replays every committed recording on Windows and on Linux. The Linux job adds `--checks`, which replays each again with Core and the readers restored from their own saved states and must find the same. A replay waits for nothing, so one that passes 30 seconds has hung and fails by name.

## Keeping a recording for a scenario

`cargo xtask e2e <scenario> --keep-recording` keeps a run's recording beside its scenario only where all of these hold, and otherwise names each that does not:

- this build made it, and replays it with no miss and no departure, `--checks` included;
- it is sealed and names no problem, and every process it says was started has a whole log;
- its markers are the scenario's steps, in order;
- its speech, step by step, is what the scenario's snapshot holds.

A scenario with no recording is listed in `awaiting-recording.txt` with why. The tests that read its recording do not run until it is made, and `cargo xtask check` and `ci` name them, with their number, as they end. What these conditions cannot tell is in the docs of [`keep.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-scenario-replay/src/keep.rs).

## Limits

- **New reads.** A recording answers only the calls its run made. A fix that reads something new needs a scenario, not a user's recording.
- **What came before.** A cause that built up before a recording began, at a launch or a request, is in it only if it happens again.
- **Windows' side.** Applications, COM and Windows-only code are seen only from the recorded calls. A call's thread is recorded, with the apartment it was in at its first line or, for a thread that Verbatim names, the one that its code says it is in or joins next, but no check finds a call made on the wrong thread.
- **Remote programs.** A program is recorded as its steps, so one built or read differently from the same steps is not noticed.
- **Shared memory.** Threads that meet through it are seen only by the values each decision read.
- **Sound.** The mixer is not run again, and what was heard is known only from its reports.
- **What a crash loses.** Nothing, where the process's parent lives to save its ring. Where it does not, about the last 100 ms, and at a machine's crash about the last second.
- **Keys and audio passes at a crash of Core.** Those that Core's threads had not yet written are lost, and so is the line of a run of dropped audio that had not ended. An utterance of about two minutes with no mark in it fills the passes' ring, and ends Core's log.
- **A full or stuck disk.** It ends a process's log once the ring overruns, with only a warning in the text log while Verbatim runs, unless the log is Core's. A Core or reader that dies during a stuck write can delay speech until the disk answers, for a bounded time ([Copying the ring to files](copying-the-ring.md)).
- **A panic inside the recorder's lock** writes no `panic` line, nor does one on the keyboard hook's thread while another thread holds the lock. The text log still tells of it.
- **A video whose join failed** is not joined later, once the folder is sealed.
- **Speech's timer.** One that a changed build wants and the recording lacks is noticed only at speech's next input.
- **The settings' saver.** A save that failed fails no replay. Core's wait for it at exit has no line, only a warning when its bound passes.

[The performance page](../../reference/performance/core.md) has what a line, the copying and the following cost.
