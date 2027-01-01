# Recording and replay

Verbatim records its own runs, and the replay runs its platform-neutral code again over a recording. Every value that reaches Verbatim from outside is recorded raw, whether or not anyone thought it mattered, so a bug nobody anticipated reproduces without making it happen again. The replay runs on one thread, never starts COM or calls Windows, and works on Linux.

The decisions and the options weighed are in [ADR 0009](../../reference/adr/0009-recording-and-replay.md). [Copying the ring to files](copying-the-ring.md) has how lines reach files, and how a recording starts and stops while Verbatim runs; [Look inside a recording](../../how-to/recordings.md) has the commands. The mechanisms are in the docs of [`verbatim-windows-calls`](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-windows-calls/src/lib.rs), [`verbatim-recording-line`](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-recording-line/src/lib.rs), [`verbatim-recording`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-recording/src/lib.rs), [`verbatim-recording-db`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-recording-db/src/lib.rs), [`verbatim-recorder`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-recorder/src/main.rs) and [`verbatim-scenario-replay`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-scenario-replay/src/lib.rs).

Terms used here:

- **Log**: what one process wrote. A **recording** is one session's logs, sealed into one database.
- **Line**: one JSON object in a log, one fact.
- **Call**: one call that something outside Verbatim decides ([What is a call](#what-is-a-call)).
- **Hand-off**: an item one of Verbatim's threads gives another, or a message on a pipe between its processes.
- **Miss**: something the replayed code does that the recording has no answer for, or a recorded line it never used.
- **Departure**: a hand-off in its recorded place whose content differs.
- **Note**: something the replay tells that fails nothing.

## What is recorded, and where

- **Calls are recorded below the parse.** What an answer means is decided in neutral code, which the replay runs, so a misreading is found there. Each boundary is one API trait whose every method is one call and decides nothing.
- **An unrecorded input does not compile.** The same declaration writes the trait, what records it and what replays it, and nothing else can write an input's line.
- **An object's release has a start and an end, as a call has**, since it can cross into the application and wait there: a `release` line as the drop begins, and a `released` line once Windows has returned. The replay passes over both, and a release with no end was cut off by its process's end or a panic (Dickson, 2026-12-31).
- **Every hand-off is recorded whole** as it is given, and named again as its receiver takes it. Every input of a thread, its timer and its clock reads among them, has a line, so the replay derives none.
- **A recording is made complete, never guessed around** (Dickson, 2026-12-22). Where a replay would have to search, assume or excuse, the missing fact is added to the recording.
- **A recorded line holds what was sent**, never only that something was (Dickson, 2026-12-27).
- **Audio is not recorded.** A chunk is held as its length, format, hash and leading silence, and an audio pass as a hash and its loudest sample.
- **The recorder has no privacy checks** (Dickson, 2026-12-04). A recording leaves nothing out, so whoever makes one clears the desktop first.

Within a process the lines are in one order, with the time read under the recorder's lock. Between processes the only order is the pipes': a message is received after it is sent. All processes share one clock, so sorting by time keeps both orders, except where a message is received in the microsecond it was sent; the replay lists that as a miss.

Extension hosts are not built; [their phase](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/extension-host.md) says what they will record.

### What is a call

**A call is what something outside Verbatim decides: its answer, or how long it takes.** Every call is recorded, with its arguments, start, end and answer (Dickson, 2026-12-31). Outside is another program, a Windows service, a device, a file, the user, a process started or ended (Verbatim's children included), what Windows shares between programs (windows, hooks, the registry) and a library loaded.

**What only Verbatim's own threads, memory and handles decide is not a call.** What passes between its threads and processes is a hand-off, recorded by its content.

**A thread or process that may write no line is recorded by the one that asks it.**

Where the edge lies (Claude, 2026-12-31):

- Waiting for work is ours, whoever signals it: what came is an item, a `pass` line or the next call.
- A write to a pipe is a hand-off, whose `send` comes first. Creating a pipe's first instance is a call, since another process may hold the name.
- `PostMessage` to a thread of ours is ours, and so is making or destroying a window for our own messages. The GUI's windows are calls, because the user and other programs' hooks act in them.
- A thread's priority is ours. Asking the multimedia scheduler, a service, is a call.
- The clock has its own line. Our own process's facts and handles are ours.

| Writes no line | Why | Who writes it |
|---|---|---|
| The keyboard hook's thread | A key waits for it | Core's thread: the `key` line, and the hook's start and stop |
| The audio thread, for each pass | It has a deadline | The `pass` line, through its ring, with what the stream's clock answered and the white noise written, those of a pass with no line in the next one's, and those after the last in a `device` line as Core ends or a recording stops; opening, starting, stopping and closing a stream are calls of their own. A sound tied to no utterance, the exit sound among them, has no `pass` line: another thread plays it, on a stream of its own, and writes those calls and a `device` line where the sound began and where it ended |
| The synthesizers' hosts | They have no recorder, since synthesizers as extensions replace them (Dickson, 2026-12-31) | Core's `speech` lines |
| A crashing process | The recorder's lock may be held | Its parent: the exit, the snapshot and the dump |
| A process before its recorder exists | There is nowhere to write | Its `process` line; the guardian's start is in the text log alone |
| The recorder, the recording process, Core's sound file of a video and the text log | A line about a line has no end | `recorder.jsonl` and the log's own end |

Whether the replay runs the code round a call is a separate question. Code that decides or interprets is replayed (Dickson, 2026-12-31), the clipboard's thread among it (Dickson, 2026-12-31); a call that no replayed code makes is in an `api!` list marked `passed`, and its lines start with `outside`. The clipboard's text is recorded up to the limit its reader asks with, and files copied to it are not in a recording (Dickson, 2026-12-31).

The compiler keeps the rule: the live function of a call on a `passed` list, of the clipboard or of the modules' files is private to the crate that owns the call, which gives it only with a recorder, and no other crate can name the recorder that writes nothing. So are the live types of `verbatim-core-live` and `verbatim-reader-live`, the doors through which Core's shell and speech's reach Windows and what runs a reader's process, `verbatim-reader-shell`, reaches applications: another crate is given one inside `Recorded` alone, by a constructor that takes the recorder, and cannot take it out. A recorder that writes nothing is for tests, behind the feature `test-support`. No product crate may turn that on (`xtask/src/tiers/features.rs`), and Clippy builds the programs without it, so product code that asks for one does not compile. Clippy also refuses, in Core's shell, speech's and the guardian, `std::process::Command::new` and the functions of `std::fs` that their `clippy.toml` lists.

These ways stay open:

- **What the guardian's door and Core's name `before`, Core's one read of its settings file among it, and the folders of old launches' logs**: they run before any recorder exists, and Core's `process` line holds what it read. The guardian's look at a launch's recording folder, and its making of it, run before one too: they ask by `verbatim_recording::before`, whose recorder is the process's as it is at that moment, and have no line.
- **The recording process's own reads**, by `verbatim_win32::system::System` and `std::fs`: it has no recorder.
- **`Mta::join_in_callback`**: UI Automation's thread joins for each event, inside the event's `callback` line.
- **`Contained::exit`**, a synthesizer's host's exit: the `host_ended` line holds it.
- **`verbatim_win32::system::System`**, whose reads the readers' own APIs pass on: the tier check keeps Core's shell, speech's, the readers' binaries and the guardian from depending on the crate. The crates that Core's shell uses beside its door may: `verbatim-control` depends on it for the clock and for sending the keys a client asks for, `verbatim-input-windows` for the clock, its threads' priorities and the catch of a panic, and `verbatim-gui` for the process's error mode, and only review sees that they take no more.
- **`verbatim_recording::before::recorder()` kept from before the start**, or a recorder started over a sink that discards its lines (`Recorder::start`): what is written by either is lost, so the first is asked for at each call and never kept.
- **`recorder::install_off`**, in a process that has installed no recorder: it is how a process that does not record starts, and one that has its recorder is given that one back.
- **What the GUI does inside wxWidgets' handling of a message**, where no call but `run_event_loop` is open: a slider's `NotifyWinEvent`, which tells of its new value and asks nothing; the hidden frame closed by another program; the tray icon added again as Explorer restarts, which wxWidgets does itself; and an event loop ended by a `WM_QUIT` from outside, which the end of `run_event_loop` shows.
- **What Core never closes**: a Core that quits ends its process with its audio streams open and Windows' notices of its devices asked for, so no `device close` stands at the end of its log, because no such call is made. The process's exit is the end of them.
- **A fault that a test asks Core for**, the call `shell fault`: one that crashes Core or parks its thread has a start and no end, because the call never returns.
- **A synthesizer's host**: that OneCore refused a rate, a pitch, a volume or its ending silence, or that a voice was left out since its files are missing, is in the host's text log alone, because a host has no recorder.
- **A new public function that calls Windows and asks for no recorder**, and what wxWidgets does inside a call: the compiler sees neither.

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

Of one it keeps, it prints how many events came from each program, which refuses nothing.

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
