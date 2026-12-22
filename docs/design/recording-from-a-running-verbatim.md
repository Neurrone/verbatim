# Recording from a running Verbatim, with no gap, kept for a scenario

Status: reviewed; its steps "Markers", "Keeping a recording" and "Waits in place of losses" are built, the others are built in the order of "Build steps", in [the skeleton phase](../roadmap/skeleton.md)'s "Recording and replay". Every choice here is (Claude, 2026-12-22) unless that section holds it as Dickson's. "Questions for Dickson" holds his answers and what still waits for him.

## In short

- **A switch is a checkpoint with a new sink to go to.** A process's log is offered a sink made beforehand, which makes a checkpoint due. At the next quiet turn the existing `checkpoint()` of Core's shell or the reader's runs unchanged, and the recorder, under its lock, writes the root part into the offered sink and then changes to it. Starting goes from ring to segments and stopping from segments to ring, by the same code.
- **A writer waits for the segment thread, never drops.** The keyboard hook's and the audio thread may not wait: each fills a ring of its own, and a ring that overflows ends the recording with a `stopped` line that says why. So a recording is whole up to its end.
- **A recording is kept for a scenario only when its own build replays it exactly**, with a log for every process and nothing excused but a call that never returned.
- **Held keys, cut speech and caret waits are straight work**, with no lifecycle.
- NVDA has no recording of itself, so this is all beyond NVDA: 0 of its lines. The estimate is 1,300 lines added and 500 deleted, before tests.

## The current model it changes

- `Recorder::On(Arc<Log>)` writes each line under one lock to one `Sink`, chosen at the process's start: `Segments` in a recorded run, the ring in a shared section otherwise (`crates/verbatim-recording/src/recorder/log.rs`, `crates/verbatim-process/src/recording/start.rs`).
- `Segments` keeps two 64 MiB files made ahead by its segment thread once the first is half used, and a writer that finds none ready waits for it; any loss in segments ends the log as `Failed` (`crates/verbatim-process/src/recording/segments.rs`).
- A blob is hashed and written by the calling thread, outside the recorder's lock, through a second trait, `Store`.
- The keyboard hook writes no line. It pushes a record of every key into a ring of 1,024, posts Core one empty wake of its ring at half full, and Core drains it at that wake or when a post of the hook's wakes it; a full ring drops the record, which ends a recording's log (`crates/verbatim-input-windows/src/records.rs`). The audio thread does the same towards the delivery thread, with no wake (`crates/verbatim-audio/src/mixer/passes.rs`).
- The guardian starts the recording process only at its own start. The recording process finishes only at the guardian's end.

## Speech in each sequence changed

- A start by request, once every process records: "Recording enabled", "Recording with screen and audio capture enabled", or "Screen and audio capture failed; recording without video". These are the existing messages, said as an ordinary utterance that a key cuts.
- A start that fails or is undone: "Recording failed to start", existing.
- A stop, once every process is back on its ring: "Recording stopped", a new message, `recording-stopped`. It falls outside the recording with no added work, since Core's sink has already changed. The start message falls inside it.
- A Core restarted while recording: as today, the level's message with the first focus (`OwedRecordingMessage`).
- A request refused by the state: no speech. The client has the answer.

## Messages

### Control protocol, version 10 (approved by Dickson, 2026-12-22)

The client sends each, Core's shell answers it through its `Responder`, and neither steps the reducer, as `DumpRecorder` does not.

- **`StartRecording { level: RecordingLevel, folder: String }`**, where `RecordingLevel` is `Detailed` or `Video`. `folder` is absolute, and absent or empty, by the check `--record-folder` has.
  - Answer: `ReplyPayload::RecordingStarted { folder: String, video: VideoOf }`, once every process has switched. `VideoOf` is `NotAsked`, `Running` or `Failed`.
  - Refused by `Frame::Error { message }` in any state but `Off`; when the folder is not taken; when the recording process does not start or is not ready in its limit; when a process does not switch in its limit; or when a process has no trace or its recorder has failed. The message names which.
- **`StopRecording`**, no field.
  - Answer: `ReplyPayload::RecordingStopped { path: String }`, the sealed `recording.sqlite`, once the recording process has ended. Sealing takes as long as the recording's length asks, so a client reads with no short timeout; the runner uses `finish_timeout`.
  - Refused by `Frame::Error` in any state but `On`. A recording that ended but did not seal is an error too, naming the folder and `verbatim-recorder --finalize`.
- **`DumpRecorder`**, its form unchanged, is refused while a switch is under way, since the processes' newest lines are then in two places.

A same-user client can already start Verbatim with `--record-folder`, so the request crosses no new trust boundary.

### Between processes: one link kind, no message in Core's protocol (rejected by Dickson, 2026-12-22: to be redesigned)

To be redesigned, and nothing of this section is built: Core passes recording requests to the guardian and the readers by messages in Core's protocol, in a separate design. The section below is the rejected link, kept until that design replaces it.

`RecordingLink` follows `CrashLink`: one unnamed section page and two auto-reset events, `asked` and `answered`, made anew for each child and inherited through its command line as `--recording-link`. Core always asks and the other process always answers. One ask is out at a time: the asker owns the page until it sets `asked`, and the answerer until it sets `answered`, so nothing in it is read torn. The page is parsed once into these types, and a value that does not parse is a failed answer.

- **Core to the guardian**, asked by Core's shell and answered by the guardian's loop:
  - `Start { level: Level, folder: 1,024 UTF-16 units and a length }`, answered `Ready { recorded: Recorded }`, or `Refused { why: Refusal, error: u32 }`, where `Refusal` is `Recording`, `Sealing`, `FolderNotTaken`, `RecorderNotStarted` or `RecorderNotReady`. A longer folder is refused by Core.
  - `Stop`, answered `Sealed`, or `NotSealed { code: u32 }` with the recording process's exit code.
- **Core to a reader**, asked by Core's shell and answered by the reader's recorder:
  - `Record { folder }` or `Trace`, answered `Switched` or `Failed { why: Stopped | NotMade | NotQuiet, error: u32 }`.

Why not messages on the pipes: a pipe message is recorded and stepped by a root, and the turn that took it would straddle the change of sink. Core also has no pipe to the guardian. A new kind there would need Dickson's decision and replay code for something no reducer decides on.

In the asked process one pool wait, as the crash watch's, hands the ask to a segment thread, which prepares the sink, offers it to the log and posts the main thread an unstamped item. That item only wakes it, so an idle reader reaches `checkpoint()`.

### The recording's format, and which step changes it

Each step below raises the version by one. The last four ship a one-way converter over the kept recordings ([the recording](../../books/dev/src/explanation/design/recording.md), "Versions"), which none needs while no recording is kept.

- *Markers*, built: the database has the table `marker`, from version 17. No recording could be kept before it, so it has no converter.
- *Keeping a recording*, built, version 18: a marker holds its run's token and what the runner did, a step or the steps' end, and a sound Core plays on its own is a `speech` line, `sound`, as the live run hears it. No recording was kept before it, so it has no converter.
- *Routes and delivery* (`replay-by-types.md`), built, version 19: a hand-off's `send` line names its route. No recording is kept, so it has no converter.
- *Waits in place of losses*, built, version 20: a pass and a device opening lose `dropped_before`. No recording is kept, so it has no converter.
- *Blobs with their line*: `BlobRef::Stored { n, bytes }` in place of the hash, the log's `n`th blob and its length, in `blobs/<log>-<n>`; the table `blob` is keyed by log and `n`. Converter: numbers each log's blobs in the order its lines name them.
- *The log's switch*. Converter: the version alone, as no kept recording holds any of these three.
  - `from { n }`: this line's own number, which the next lines count on from, so the numbers since the line before it are held elsewhere. It means the same in segments and in a ring. The loader starts the log's window at its newest `from`, and replays from the root part after it.
  - `Take::Off { at: Option<PipePlace>, item }`: a take of a hand-off made before this sink, with its content, and with its place on its pipe where it is a message. It is the existing variant with `at` added, since it already means a hand-off made before recording. The replay, which lists it as a miss today, reads it back.
  - `StopWhy::Ended`: the recording was stopped and the process goes on.
- *The guardian and the recording process*: `Exit::Running`, for a log whose process goes on after its recording. Converter: the version alone.

## States, each one value with one owner

**The recording, in Core's shell** (`Recording`). It replaces `GenerationRecording` in `Launcher`, `DumpsTo`'s fixed choice and the sound file's path; each of those reads it when it acts.

- `Off`. Children are launched traced, and dumps go to the dumps folder.
- `Asked { reply, ask }`: waiting on the guardian, `ask` being `Start { level, folder }` or `Stop { why }`, with `why` a client's stop or a start undone and its reason. Every process is on its ring, and launches and dumps go as in `Off`. A start's `Ready` goes to `Switching`; every other answer goes to `Off` and answers the client.
- `Switching { reply, to, left, by }`: `to` is `Recording { folder, recorded }` or `Trace { why }`, and new children are launched by it. When `left` is empty it goes to `On`, or to `Asked` with `Stop`. A start in which a party fails, or `by` comes, becomes `Switching` to `Trace` with the reason.
- `On { folder, recorded }`. Also a Core's first state when its command line says it records.

`left` holds every party that is not yet where `to` says: Core; each live reader; each launch under way when the switch began, which is asked as its `Launched` comes and leaves at `LaunchFailed`; each closing child, until its exit; and the sound tap at `Video`. An exit takes its party out.

**The recording, in the guardian** (`GuardianRecording`), beside `Phase`, which it does not change.

- `Off`.
- `Preparing { folder, level, process, log, by, asker: Launch | Core }`: the recording process is started and `ready` is awaited until `ready_limit`.
- `On { folder, level, recorder, log }`, as today.
- `Sealing { process, asker: Core | Gone }`: the guardian's log is ended, the recording process told to stop, and its exit awaited.

**A log** (`State` in the recorder). `Recording(Writing)` gains `offered: Option<Offer>`, where `Offer { sink, by, done: Switch }`. The log changes sink at the first quiet turn. At the first write past `by`, 10 s after the offer, an offer of the ring is taken with `from` and no root part, whose next comes at the next quiet turn; an offer of segments is dropped, since a recording that opens with no root part does not replay. `Switch` is a token: consumed it answers `Switched`, dropped it answers `Failed`. Going to segments it is consumed when the last part the root part names is written, since a checkpoint is usable only when whole; at a quiet turn each named worker is idle, so that is at once. Going to the ring, the segment thread consumes it once the files are closed. `Stopped` stays final.

**The ring behind a recording.** Every process has its section, and a recorded one begins its ring at its start and keeps it in `Writing` while the segments are written. Back on it, the ring goes on where it was: its start region is not rewritten, its frame sequence and byte offsets run on, and `from` says which numbers it lacks. So a thread's last input line kept as a ring offset (`THREADS`, thread-local, which no other thread can reset) still names the same frame.

**The segment thread's work** (`Backlog`), one value under one `Mutex` with one `Condvar`: `Open { ready: up to 2 segments, retired }`, `Failed { why, retired }`, or `Closed`, once the sink has gone, with what is left to unmap or delete; "Blobs with their line" adds `blobs` and `blob_bytes` to `Open`. Its thread always takes the first there is of: a segment to make, a segment to retire, a blob to write.

Invalid values a type cannot remove: a `from` whose number is not above the line before it (the loader refuses the log), and a folder of unpaired UTF-16 (refused at the parse).

## What a wait means on each thread

- **Core's thread, reader roots, workers, callback threads and the delivery thread** wait inside the recorder's lock on the `Backlog`, for a segment when none is ready, or when more than 64 MiB of blobs are queued. Every other writer of the process then waits at the lock. A failure (full disk, file not made, segment thread ended) sets `Failed` and wakes them, and the log stops. So a wait ends unless the disk hangs. A disk that hangs Core past the 1 second activity limit gets Core ended and restarted by the guardian: accepted and logged.
- **The segment thread** never takes the recorder's lock while a writer that holds it may be waiting for this thread. Two paths would take it otherwise. A panic here: the panic hook on this thread first sets the `Backlog` to `Failed`, then writes its line only if the lock is free (`Waits::Never`, as on the keyboard hook's thread, `crates/verbatim-process/src/panics.rs`); in Core it then posts Core's end, whose `send` line takes the lock, which no writer now holds for this thread's sake. The guardian has no such hook, so there the thread's unwinding sets `Failed`. An error logged in Core, which posts `ErrorLogged`, a `send` line: this thread logs nothing above warning, and the writer it wakes stops the log with its reason.
- **The keyboard hook's thread** never waits, since Windows removes a low-level hook that is slow. Its record ring also takes releases and swallowed repeats, which post nothing, so at half full it posts Core's port one empty wake of the hook's ring. Core drains the records at it as at a post, before it takes the hook's posts, so each `key` line comes before Core's `take` of that key. A ring full all the same means Core has not run for 512 keys.
- **The audio thread** may neither wait nor allocate, or sound breaks up. Its ring of 1,024 passes is drained at each report.
- **A record either ring dropped** reaches `Recorder::lost` with its count, which decides under the lock: in segments the log ends as `Failed`, naming the ring; in a trace it is a `gap`, and the trace goes on. Accepted and logged. Every other loss in segments, a line written by a thread whose thread-local values are gone among them, ends the log the same way, decided by the sink's `Losses` (Claude, 2026-12-22).
- In a **ring**, `gap` lines and laps stay, since a trace is a window.
- **A line longer than a segment** ends the log as `Failed`. A text answer's own line holds a blob's name above 64 KiB, but the `send` lines that hand its text on, a pipe's `receive` line and a saved part hold their text inline.

## Text answers and blobs

- `Utf16` holds an `Arc<Vec<u16>>`, so the recorder shares an answer without copying it. An answer above 64 KiB is written as `BlobRef::Stored`, a smaller one inline as today. The figure separates a document read whole from a line or a paragraph; it claims no speed.
- `Store` goes. A `Sink` takes a line **with** its blob in one locked append, so a worker whose answer arrives as the sink changes has both in the old log or both in the new. The segments queue the blob; the ring copies it into a frame, as now.
- Core's start-up settings are blob 0 and take the same path, with one difference: the start waits until blob 0 is on the disk before it writes the `process` line that names it. Otherwise a crash just after the start would cut the log at its first line, and the folder could not be sealed. A switch writes blob 0 while the sink is prepared, before it is offered.
- Any other blob reaches the disk after the line naming it. A crash in between makes finalizing cut the log at that line, by its existing rule. Accepted and logged: the roadmap has one background thread write them (Dickson, 2026-12-19). At a quit or a stop, the `stopped` line is written only once the queue is empty.

## The sequences

**One process's switch to segments.** The segment thread makes the first file and two more, and writes the header, the `process` line with blob 0, and the starting thread's line, none under the lock. It offers the sink. At the quiet turn the recorder, under its lock, writes `from` and the root part into the offered sink. Only then, as its last act, it makes that sink the log's. A write that fails before that drops the offer, and the log goes on in its ring with nothing lost. Lines counted lost before the switch are cleared at `from`, whose number passes over them.

**The switch back** is the same with the ring: `from` and the root part into the ring, then the swap. The segments then go to their thread, which writes the last blob, then `stopped: ended`, and closes the files.

**Start.** The client asks; Core's shell checks its state and the folder, and asks the guardian. The guardian takes the folder, starts its log and the recording process, and answers `Ready` when `ready` is set, with video running or failed. Core has its own log offered a sink, asks each reader, and gives the audio thread its tap. When `left` is empty, Core posts itself the announcement and answers the client.

**Stop.** Core returns every party to its ring. Each answers when its files are closed, so they are finished before anyone reads them. Core announces the stop and asks the guardian, which ends its own log and sets the recording process's new `stop` event. That finalizes, joins the video, seals and exits. A log ending in `stopped: ended` counts as ended though its process runs, and its `end` line says `Exit::Running`. Core answers the path.

**A hand-off in flight as sinks change.** Processes switch at different moments, so a message can be sent in one's ring and received in the other's segments. Both directions already replay, by a dump's rules: a reader's message sent before its root part is delivered to Core from Core's `receive`, and Core's message written before its root part reaches the reader from the reader's `receive`. Within one process, a hand-off made before the change and taken after it is `Take::Off`. To write it, the stamp of a received message carries its `PipePlace` beside its line's number. The take compares the stamp with the sink's first number under the lock, and only for a hand-off across the switch is the content encoded there.

**Where each invariant could break:**

- *Core crashes in `Asked` with `Start`.* Its link closes with it. The guardian withdraws the start: it stops the recording process, and the next Core does not record. The client's connection ends.
- *Core crashes in `Switching`.* The guardian is `On`, so the next Core and its readers record from their start and say so. A start's dead Core left what it had written, with no root part if it had not switched; `parts::split` replays each Core alone, and one with nothing to replay is reported as such. A stop is lost, and the client asks again. Accepted.
- *Core crashes in `Asked` with `Stop`.* The guardian finishes with `asker: Gone`. The next Core does not record, and a start it asks meanwhile is refused `Sealing`.
- *A process crashes in `Switching`.* It leaves its minidump alone: no trace is dumped, since its lines are in two places, and what it recorded is in the folder. A reader's exit takes it out of `left`, and its replacement is launched by `to`. The guardian likewise dumps no ring of a Core that ends while it is `On`.
- *A reader is never quiet, or hangs.* Abandoned workers do not count against quiet, so only constant work or a hang does. One that is busy answers at its offer's limit, 10 s. One still silent at Core's own limit, `by`, 15 s after the switch began, writes nothing and takes no turn, and is ended as hung.
- *A quit in any state.* Core exits as today: each log ends with `stopped: quit`, the client's connection closes, and the recording process finishes at the guardian's end or at its `stop`, whichever comes first.
- *A second start.* Refused by Core's state, or by the guardian's after a Core restart.
- *A stop during the switch.* Refused: the start's answer comes first, within `ready_limit` (5 s at `Detailed`, 35 s at `Video`) and 15 s.
- *A full disk.* Before the swap, the offer is dropped and the start undone. After it, that process's log stops as `Failed`, the others go on, and its trace stays off until it restarts. Accepted: Core logs it, and the kept check refuses such a recording.
- *The recording process dies.* The other processes write on, as today, and the next stop answers `NotSealed` with its exit code.
- *The guardian dies.* As today: Core and its readers end and the recording process finalizes.
- *A second recording in the same run.* Its `from` begins higher, and object ids and thread numbers go on, so none repeats within a log. The folder is new, so no file name meets another.

## Tables

**Facts.** Owner; writers; readers.

- Whether this run records, across Cores: the guardian's `GuardianRecording`; the guardian; a Core at its launch.
- Whether this Core's processes record, and how far a switch is: Core's shell's `Recording`; Core's thread; launches, dumps, the sound tap.
- Which sink a log writes to, and its first number: that log's `Writing`; the thread that switches it, under the lock; every writer, under the same lock.
- Segments ready and blobs queued: the `Backlog`; the writers and the segment thread, under its lock.
- What the runner did, and when: `markers.jsonl`; the runner alone; sealing.

Core's state and the guardian's are two facts, not one held twice: the guardian's says what the next Core does, Core's what its children do.

**Decisions outside Core's running job.** Decider; facts; sees them in order.

- When a process switches: its reducer thread, or its first writer past the limit; its quiet token, the offer and the line's time, under its log's lock; yes.
- Whether a take needs its content: the writer; the stamp and the sink's first number, both under the lock; yes.
- Whether a dropped record ends the log: the drainer; the sink in use, under the lock; yes.
- When a start or stop is complete: Core's shell; launches, answers and exits, all through its one inbox; yes.
- Whether the next Core records: the guardian; its own state; yes.
- Whether a log is finished: the recording process; the log's `stopped` line or its process's exit; yes, since Core asks only after every answer.

**Mechanisms** to save time: none new. Two segments ahead and the shared answer are the roadmap's ("A recording never has a gap"), made so that waits are rare. Cost to know: each recorded process holds three segments, 192 MiB of file, once its first is half used; a shorter log holds one, since finishing reads every file whole.

**Order.** Rule; what keeps it.

- `from`, then the root part, then the swap, with no line between: one function under one lock.
- Blob 0 before the `process` line: one function, which waits on the `Backlog`.
- An ask is answered exactly once: the `Switch` token and the `Responder`, whose drops answer.
- A blob and its line go to one log: one `append` taking both.
- No process records before the video's start: Core asks nobody before `Ready`.
- The two limits: run-time timers, since quiet depends on other programs.

**Threads.** The segment thread makes, maps, unmaps and closes files, under the rule above. The pool thread only hands on. The audio thread takes and gives back its tap through a one-place ring each way, woken by the mixer's `Waker` since an idle one waits for ever, and the delivery thread drops it; the tap's rings are allocated by the shell when a device format is known, else in `opened`, as today.

**Lifetimes.** The section lives as long as its process. A sink on offer belongs to the log until used or dropped. The guardian's recorder belongs to `GuardianRecording`, not to the process-wide `install`, so a second recording gets a new one. Each link lives in its child's entry and closes with it. A tap ends when its writer thread has closed the file, which is its answer in `left`.

**Failures.** Link or section not made: a warning, and a start is refused naming the child. Folder or recording process: `Refusal`. Segment, blob or disk: `Failed`, `StopWhy::Failed`. Answer that does not parse: `Failed`. Video not started: `Recorded::VideoFailed`, and the start succeeds.

**Test tools.** The recorder's scripted sink can refuse any append, which real segments do only as `Failed`; its `Lost` stays for the ring alone. `Memory` never makes a writer wait, so waits are tested over real segments. Neither can produce a hung disk.

## The runner

- **Markers**, built (`verbatim_recording::markers`; `RunFolder::mark` in `crates/verbatim-e2e/src/run_recording.rs`).
  - Each step appends one line to `markers.jsonl` in the recording's folder before its input is sent: `{ counter: i64, run: String, did: { step: { name, act } } }`, with the raw performance counter and the run's token, which names in the recorded speech hold. `name` is `step 2` and `act` the words of all its actions, so that the two joined by a colon are the step's heading in the speech files.
  - Once the last step's speech is all heard and nothing more came, the runner marks `did: "end"`, since what Verbatim says after, as the run's windows close, is no step's. A run whose last step ends with Verbatim's exit has no end marker, Verbatim having gone (Claude, 2026-12-22).
  - The agent reads the counter and writes the line, so a remote run's counter is the recorded machine's. A marker therefore precedes the exit it causes, and none is written after Verbatim has gone.
  - The step that starts the reader is marked with the counter read before the launch, and its line is written once the reader has started, since the guardian refuses a folder that is not empty. So what the reader says at that start comes after the step's marker.
  - Sealing places each by `verbatim_recording::line::placed`, the clock's own rule, with the header's frequency and offset, into `marker (place INTEGER PRIMARY KEY, t INTEGER NOT NULL, json TEXT NOT NULL)`. A line that does not parse or a counter that cannot be placed refuses the seal. `recording print` shows markers among the lines by time.
- **`cargo xtask e2e <scenario> --keep-recording [--into <folder>]`**, built (`xtask/src/local_e2e.rs`, `verbatim_scenario_replay::keep`). One scenario, one run, on this machine, recorded at `detailed`: more, or `--endpoint`, is refused, since its own build must replay the recording. After a run that passed, xtask runs `verbatim-scenario-replay --keep <name> <folder>`, which keeps the recording only if every line below holds, and otherwise names each that does not:
  - the header's commit and profile are this build's;
  - the folder is sealed, its account names no problem, and no log is cut or ends in `stopped: failed`;
  - nothing was lost: no `gap`; in segments a loss ends the log as `Failed`, which the line above refuses;
  - there is a log of the guardian's, of each Core, and of every child each Core's log says was `Launched`. A reader with no log would otherwise be replayed from Core's `receive` lines with nothing listed;
  - `whole::check` passes for each Core with no miss and no departure;
  - nothing is excused, but in the last turn of a worker, registration or callback thread that was inside a call that never returned. Core's own last turn is excused nothing, since `stopped: quit` proves it finished; that rule is the roadmap's "How each last turn ended";
  - the parts' speech from the first marker on, joined in the order of their Cores, is what the scenario's snapshot holds, step by step on one of its worlds, by the comparison the live run uses (`verbatim_scenario::held`). The markers give the steps' bounds: an utterance or a sound belongs to the step last marked when it was queued or played, by its own time in its `speech` line, and the recorded speech progress says what was cut off. Speech before the first marker is Verbatim's startup, which no step holds; in a `start body` scenario the first step is that startup, and its marker comes before it. Speech after the end marker is no step's. The token in the markers, and the announcement of the level each Core's command line names, are taken out as the live run takes them out (`verbatim_scenario_replay::heard`);
  - the markers are of one run, and are the scenario's steps in order, then its end unless its last step ends with Verbatim's exit.
- Then it copies `recording.sqlite` beside the scenario and deletes the scenario's line in `awaiting-recording.txt`; with `--into`, it copies it there and leaves the list as it is, for a recording made to try the check. A refused recording stays in the run's artifacts.
- Limits (Claude, 2026-12-22): an utterance queued after the idle report that ends a step and before the next step's marker belongs to the earlier step in the recording and to the next one live, so such a recording is refused, never kept with its speech moved; the header's commit says nothing of uncommitted changes, so a recording made from a working tree with changes is kept as its commit's; the live run's `check exit-code` and `check traced` have no counterpart in the replay, which keeps only a run that passed them.
- `cargo xtask scenario replay` holds each kept recording's speech to the snapshot in the same way, so it cannot drift from it. `cargo xtask ci` runs it once the six are kept.

The comparison moves from `verbatim-e2e` (`scenario_file.rs`) to `verbatim-scenario`, which both use.

## Held keys, cut speech and caret waits: all straight work

- **Held keys.** The holding, its order and its release live in Core's reducer, which the replay runs. Its time limit is Core's timer, replayed as `Take::Timer`; the hook's decision is decided again (`keys.rs`); the sending is a `send_keys` call answered from the recording.
- **Cut speech.** What the speech side did reaches Core as recorded items, and the replay already compares what Core said, stopped and dropped. No model of the pipeline.
- **Caret waits.** A wait is reducer state, timers and reads, all recorded.

What is left is proof on real recordings, and whatever defects it shows. When the scenarios are recorded, the builder names for each of the three a kept recording that holds it, and adds a case to `tests/broken.rs` that alters its line and is seen failing. If none of the six holds one of the three, that is reported; no recording is written by hand.

## What is deleted, and what relied on it

- `Store`, `hash_of`, `Hash` and `BlobFolder`, with the ring's second lock. Relied on by `FilesApi::read` and Core's settings, which move to the new append; the loader's blob checks go by number and length. One file read twice is stored twice.
- "A recorded process has no section" in `start_keeping`, and `DumpsTo`'s choice at start.

Kept: `--record`, `--trace`, `--finalize`, the dumps, and `OwedRecordingMessage`.

## Tests

None sleeps, waits on chance or assumes an order between two processes. Each is seen failing once. Those with no process take well under a second, those with processes under 5 s.

**Unit tests, no process**

- A log switched from ring to segments and back loads each way, with numbers, threads and ids going on, lines lost before the switch among them. Broken by leaving out `from`.
- An append to the offered sink that fails at each of `from` and the root part leaves the log in its ring, whole.
- A hand-off and a pipe message made before the switch and taken after it hold their content, the message its place, and replay. Broken by writing `Take::Line`.
- A worker's blob and line lie in one log whichever side of the switch they come. Broken by appending them apart.
- A panic after the return to the ring copies the thread's input line from before the recording. Broken by beginning the ring afresh.
- With the segment thread held at a fault point, a writer is seen to wait at an observation point, then writes on, and no number is missing.
- With a writer waiting: the segment thread panics, and in Core's shell it fails to make a file. Each time the writer wakes and the log stops. Broken by `Waits::ForTheLock`, and by logging the failure as an error.
- With both to do, the segment thread makes a segment before it writes a blob. A start held before blob 0 is written has written no `process` line.
- Half a ring of releases wakes Core once, and their `key` lines come before the next key's `take`. A key ring and a passes ring overflowed each end a recording, and leave a `gap` in a trace.
- An offer past its limit: the ring is taken at the next write, the segments are dropped.
- The shell's `Recording` over a scripted outside: every sequence above that Core's shell sees, a launch under way and a closing child among them, one test each. The guardian's logic likewise.
- The control forms pinned in `protocol/pinned.rs`, and the link's page parsed, malformed values among them.

**Process tests, no desktop**, with the guardian's existing test programs

- Start, stop and start again in one run, at `Detailed`, awaiting only the answers: both recordings are sealed and replay exactly.
- Core ended at a fault point in `Asked` and `Switching`, each for a start and a stop: the next Core records or not, as stated.
- A reader ended at a fault point after it is asked: the start completes. The recording process ended: the stop answers its exit code.
- `--keep`, built: a run the test marks as the runner does is refused nothing, its speech what the control pipe was heard to say, and is refused for each condition broken in a copy of it, a reader's log removed among them (`crates/verbatim-guardian/tests/guardian/kept.rs`).

**End to end, on the desktop**: a scenario starts at `Video` in a running Verbatim, tabs once, and stops; the recording replays, and the sound and video cover the step. Its time is the suite's, not the 5 s limit's.

**Replays**: the six kept recordings.

## Build steps, in this order

- *Markers.* The runner, sealing and the table. Built.
- *Keeping a recording.* `--keep-recording`, `--keep`, the shared comparison. Built. From here a scenario can be recorded and kept.
- *Waits in place of losses.* The `Backlog`, two segments ahead, the segment thread's rule, and the hook's and audio's records. Built.
- *Blobs with their line.* Numbered blobs, blob 0, shared text answers, `Store` deleted. Needs the waits.
- *The log's switch.* `Offer`, `from`, `Take::Off` with its place, `StopWhy::Ended`, a section in every process, and the loader.
- *The link and the readers' side.* `RecordingLink`, the pool wait, the wake.
- *The guardian and the recording process.* `Preparing`, `Sealing`, the `stop` event, finalizing a log whose process runs.
- *The sound tap taken and given back while playing.*
- *Core's shell and the control protocol.* `Recording`, the two requests, the messages, the process tests and the desktop scenario. Needs the switch, the link, the guardian and the sound tap.
- *The six scenarios recorded and kept*, with the proof of held keys, cut speech and caret waits, and the replay in `cargo xtask ci`. It stands last, as the skeleton's order has it: everything that changes what a recording holds comes before the scenarios are recorded. If Dickson allows it sooner, it moves up to follow "Keeping a recording" with nothing else reordered, and each later step that changes the format converts the kept recordings.

[The crash trace](trace.md)'s section on this and [the recording](../../books/dev/src/explanation/design/recording.md) are brought up to date in each step.

## Questions for Dickson

- **Is the control protocol as written above right?** `StartRecording`'s answer adds one field to the form the roadmap gives, `video`, so that a client learns that the video failed; otherwise it is only spoken. Claude recommends it. Answered: approved as written, `video` included (2026-12-22).
- **May Core and the guardian, and Core and each reader, be joined by the recording link instead of new messages in Core's protocol?** Answered: no; Core passes recording requests to the guardian and the readers by messages in Core's protocol, in a separate design (2026-12-22).
- **May the six scenarios be recorded once "Keeping a recording" is built, before the rest?** Claude recommends it: the check refuses any recording with a loss, and the replays then guard the steps that change the recorder. It costs up to four small converters. The design goes on with the skeleton's order, recording them last.
