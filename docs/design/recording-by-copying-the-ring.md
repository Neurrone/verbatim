# Recording by copying the ring

Status: built. Every recording from a start with `--record` is made so (`verbatim_recording::copying`, `load::load_frames`, `verbatim_process::recording::copier`), and [Recording and replay](../../books/dev/src/explanation/design/recording.md) describes it. A process can also begin copying in mid-run (`Copier::start_in_mid_run`), and what it writes loads, seals and replays, and a recording can end while its processes run on: its recording process has an event for it (`RecorderLink::stop`) and seals such a folder. A client starts and stops one by two requests of the control protocol (section 8). Verbatim says that a recording started, failed to start or stopped, and one that ends early in Core stops by itself. One asked for with a video has what `--record video` gives a launch: the screen, with Verbatim's sound. The build steps, in section 11, are in the order of [the skeleton phase](../roadmap/skeleton.md)'s "Recording and replay". Every other choice is (Claude, 2026-12-22) unless it is listed under "Decided by Dickson" or named there as his.

## Summary

- Every process writes only to its ring. While it records, whether from its start or later, one background thread, the copier, appends the ring's bytes to one file.
- **No writer does anything for the copier.** A line is written by the same code, recording or not. The copier looks by itself every 100 ms and takes no lock that a writer takes, so neither it nor the disk can delay one. A stuck disk can delay a process's end (section 7).
- If the ring overwrites something not yet copied, the recording ends in that process. The log ends at the last byte copied, so up to a ring's length of lines before that moment is lost, and all after it. The remedy is a larger ring. In Core this ends the whole recording, and Verbatim says so at Core's next turn.
- However a process ends, its parent saves the part of the ring that the file lacks, normally the last 100 ms. A stop does the same for every running process, so **no reader ever answers**, and a hung or crashing one delays nothing.

## Terms

- **Ring**: 64 MiB of shared memory per process, holding its newest lines. The parent made it and can read it after the process dies.
- **Frame**: one entry in the ring, a line or a large text (a blob). Frames are numbered without gaps, and each says how long it is.
- **Start region**: the first lines of a process, kept apart in the ring and never overwritten.
- **Place in the ring**: a count of bytes since the ring began, which never goes back. **Place on a pipe**: a message's number on that pipe.
- **Copier**: the new background thread. It exists only while its process records.
- **Look**: one round of the copier, which copies up to the newest frame there was as the look began.
- **Position**: how far the copier has safely read the ring.
- **Rest**: the ring's bytes from the file's end to the newest frame, saved by the parent.
- **Checkpoint**: a process's saved state in its log, from which a replay can start. It is written only at a quiet turn, when no job is under way.

## 1. One way for every recording

A process started with `--record` begins its ring as always and starts its copier once its first lines are in and before any other thread exists, so its file holds everything from the first line. The same code starts a recording later. The command line names the ring to use and, separately, a folder to copy to. The guardian has 1 MiB of plain memory and the same copier. Its ring is just under half of that, since the panic slots take 512 KiB.

**`DumpRecorder` always writes an ordinary dump**, recording or not, since every process has its ring and never changes where it writes. A crash's minidump still goes beside the recording.

## 2. The files

The recording's folder holds a folder `logs`, with `<log>.frames` for each process, `<log>.rest` where a parent saved one after the process ended, and `<log>.stop` where one was saved at a stop, while the process ran on (`copying::Rest`; Claude, 2026-12-22). A log ends at its `.stop`, whatever its file or a later `.rest` holds. The guardian saves its own last, so `guardian.stop` tells `--finalize` that it may seal while Verbatim runs, and nothing else.
- **Both** start with the same three words: a mark, the start region's size, and the place of the first of the ring's bytes held. Then come the start region and the ring's bytes, in order.
- **A frames file**'s three words and start region are one write. A piece may end inside a frame.
- **A rest file** has no start region. It is written even when empty, because its end says where the ring ended, and for the same reason it is written as a part and renamed once whole.

**Saving a rest.** One function, on the parent's dump thread. It takes the file's end from its length and begins 1 MiB before that, since a length can run ahead of the data. It reads the ring from there to the newest whole frame with the copier's checked read (section 3), which leaves off what was overwritten meanwhile. With no frames file, or one shorter than its start region, it saves nothing and says so. That the process was not recorded is the loader's to say.

**One loader.**
1. Lay the rest over the file at the rest's own place. Both copy one stream. A gap between file and rest ends the log there, and the rest then holds no bytes, only the place its ring ended at. A rest that is cut short is no rest: only a whole one gets its name, but Windows can crash before its bytes are on the disk.
2. Read forward by each frame's length into the list of frames that `load/dump.rs` makes from a dump. A torn last frame is dropped. A malformed frame, one whose number does not follow the last, a `gap` line, or a text that is no line, as where zeros lie inside it, ends the log there.
3. Line numbers missing between the start region and the first frame count as overwritten, as in a dump. With no whole frame after a start in mid-run, their number is not known, and the log is reported as empty.

**When a log is whole.** Only if its frames run unbroken, by the ring's own numbers, from the first to the `stopped` line of a quit or to the end its rest gives, whatever comes after that end. A file's length proves nothing. A `stopped` line that says the recorder failed does not count. Any other log is named in the stop's answer as ending early, and `--keep` refuses it, except as section 7 says. A process with no frames file, or killed before its start was written, is named as not recorded, wherever another log says that it was started (`verbatim_recording::finalize::started`). It counts as empty and never fails the seal; the end-to-end runner fails on it, as on a short log.

**Finalizing and sealing.** Finalizing changes no log. The recording process reads `logs`, adds the ends of the processes that have ended, writes the database, and only then deletes `logs`. If it dies half way it can run again. Four rules change, because processes begin and end recording at slightly different moments:
- The database keeps where a log really begins, in its table `lacks`: the first line the log lacks and how many, none for a log that holds its process's start (`load::Lacks`). It is written out, not read off the lines' numbers, since a row that went missing would then look like lines never copied.
- `load_sealed_log` refuses a log with no `end`, and one whose process ended with code 0 but that has no `stopped`, `cut` or `gap` line. That rule is never dropped, since without it a missing `stopped` is a guess (Claude, 2026-12-22). A process that another program ends with code 0 has none of the three either, so finalizing gives its log a `cut`. How a log's recording ended is told by its last lines. One that ends with its process holds a quit's `stopped`, and so does a reader that closed after its Core crashed (section 7). One that ends early has the `cut` that finalizing adds, with why: an overrun, a full disk, a reader killed after its Core crashed, or one that closed then on a disk that did not answer. One that ends at a stop has `end` with the exit `ran_on`, and is not asked for a `stopped`, since only code 0 is; one whose quit is its last line has `unknown`, since it did end (Claude, 2026-12-22). One whose `.stop` was not saved is short, unless its file or its `.rest` reaches its process's end.
- The lines missing after the start region are given to the loader as overwritten, in a sealed log too: its rule that a hand-off is not taken behind an earlier one that waits is right only past lines it knows were lost.
- `seal.rs` refuses a message received but never sent (`Unsent`). Places on a pipe are numbered, so a missing `send` is accepted only in these cases:
  - its place is above the last one in the sender's log, and that log is cut, or is Core's and ended at a stop, since Core's rest is saved before its readers';
  - it went from a reader to Core, the reader's log lacks its process's start, and its place is below the first one that log holds, or it holds none;
  - the sender has no log at all, and is named as not recorded.
- Any other stays an error: one between two held places, or one from Core below Core's first place.
- What this cannot catch: a `send` lost at the very end of a log that was cut, and a reader's `send` lost between its start and the first place it holds. The second can be checked against `sent` in the reader's first checkpoint.

## 3. When the ring would overrun the copier

- **How it reads.** One checked read of a range, in `ring/words.rs` beside `copy`, which the parent's rest uses too. It loads `written` (acquire), the newest whole frame's end, then at most 1 MiB of words from the position towards it (relaxed), then issues an acquire fence and loads `reserved`. A writer stores `reserved`, then a release fence, before it overwrites anything. So only bytes more than the ring's capacity, as its layout gives it, behind `reserved` may have been overwritten, and the read gives the rest. The position moves to the piece's end before the read, and the piece is written to the file if the read gave it whole.
- **An overrun** is `reserved` more than that capacity past the position. The copier then drops the piece and ends, as it does when its file cannot be made or a write fails. The missing bytes never come back, so no writer has to say anything, and the loader finds the break in the frames' numbers.
- **How Core's own end is told.** Core looks between turns, only while recording, with a few atomic loads: has its copier given a reason for ending, or is there an overrun, which it sees even while the copier is stuck in a write? If so Core posts itself one item (`Item::CopyingEnded`), and at its take says "Recording stopped" and stops the whole recording as a request would, with nobody to answer: what came of the seal is a line in the log. It asks once, and nothing on Core's thread waits for any of it. An idle Core does so only at its next turn. It finds an overrun only where the copier has yet to read what was overwritten, so a recording it stops did end there: the copier moves its position before it reads, Core loads `reserved` before the position, and a sequentially consistent fence on each side keeps both orders (Claude, 2026-12-22).
- **How a reader's is told.** Its copier logs the reason, and the stop's answer names its log.
- **What the copier logs** is a warning or below: an error in Core posts an item to its inbox, and that item's line takes the recorder's lock.
- **If its thread cannot be started**, the process logs a warning, runs on, and is named as not recorded, Core among them (Claude, 2026-12-23): the guardian has the recording running by then, and the readers record.
- **If the copier panics**, the standing rulings hold ([containment](containment.md)): Core ends, or that reader. The parent saves the rest, starts a new process, and the recording goes on. In the guardian, whose hook only writes the panic's line, the copier's thread alone ends, and the guardian's own rest covers what it left unless the ring lapped it.
- **A line lost in Core** ends its log too, at the `gap` line that counts it: the keyboard hook and the audio thread push into rings of their own, which Core empties, and one can overflow. The recorder counts each `gap` line it writes (`Recorder::broken`), and Core's look, which compares that count with the one its copying began at, stops the recording as for the causes above. A recorder that failed is told the same way.

**Why these means.** They add no word to the ring, and one ordering, the position's, to the one module excepted from the rule against hand-written concurrency (Dickson, 2026-12-20). The position is one atomic outside the ring. Not chosen: the ring's lock held for a few loads, since a copier that lost the processor while holding it kept a writer waiting for 30 ms; and a crate's queue such as `rtrb`, since every line is written twice and a writer must handle a full queue.

**What a writer can still wait for**, recording or not, and never the copier:
- *The recorder's lock and the ring's lock*, each held by another writing thread for one line or one large text. If that thread loses the processor meanwhile, the wait lasts until it runs again, which has no fixed bound.
- *The disk*, for a page of the ring that Windows paged out when memory was short.

**What a hot thread does only because a recording runs.** Under the two locks, only a start's extra checkpoints; in Core, also the look above, with no lock.
- *At a start*, Core's or the reader's own thread starts the copier's, which makes its own file and buffer. At a quiet turn it writes a checkpoint, rarely more (section 5). A key can wait behind each, as behind every checkpoint today: Core's took at most 0.39 ms in ordinary use and 3.3 ms in a flood, part of it under the recorder's lock.
- *Off the hot threads*: the dump thread saves rests, with no lock. The guardian makes the folder and starts the recording process on its own thread. A stalled disk then delays its judging of Core, never Core.

## 4. When the copier looks

- **Every 100 ms**, counted from the end of its last look, by parking its thread for that long. The process's state owns the position and the reason; the copier holds them weakly, and ends at the look that finds them gone.
- **Once more for a reader that ends**, which waits for that look (section 7).
- **Why 100 ms.** It is what a crash loses with nobody left to save the ring, a tenth of the second that is allowed.
- **Ten wakes a second** in each recording process, only while a recording runs, even where nothing was written, as an exception to CLAUDE.md's rule that a loop never times a wake it will not act on (Dickson, 2026-12-22). A wake by a writer instead took up to 12.4 ms.
- **Normal priority** (Claude, 2026-12-22). It holds no lock, but it could take the processor from a writer that does. Core's and a reader's main threads, the keyboard hook's and those that take events run above normal, and Windows gives no processor to a lower thread while a higher one can run, so the copier takes none from them. Only a reader's workers and UI Automation's own threads run beside it, at normal. At normal, a writer waits as long not recording ([the figures](../../books/dev/src/reference/performance/core.md)). In 5 runs each of the flooding page, a build beside some, the copier below normal left up to 13.7 MiB uncopied where normal left 3.9. Below normal, every processor busy with ordinary work would starve the copier until the ring fills.

## 5. The start

**In this order.** Core asks the guardian, which makes the folder and starts the recording process. At its `RecordingStarted`, Core begins its own copying, tells each reader whose pipe is open, and answers the client (`verbatim_core_shell_logic::recording`).

**Copying begins at the newest frame.** The thread that took the request reads `written` between two turns, starts the copier with it, and posts itself an item behind all that waits. A checkpoint becomes due when it takes that item. An idle process writes it immediately. A process is recorded in full before its first quiet turn, but replays only from there; the answer to a stop that comes sooner says so. No file ever holds a line of the ring from before copying began, except the start region, which every log needs.
- **Items from before the start.** If something recorded before the start is taken after the checkpoint, the recording lacks its content, and no replay can start there (`UnheldContent` in `load/start.rs`). What waited in the inbox is taken before the item. Another thread may still be between writing its line and posting it. So from the take of the start's own item on, a take compares its item's line with the first line sure to be in the file, and an older one makes a checkpoint due again. Before it none does: what waited ahead in the inbox would else cost a checkpoint each, and a flood leaves hundreds. The comparison is made under the recorder's lock, with the take's own line: before it, a root part written between the two would count as the checkpoint the take makes due, and be one no replay can start at. That is one checkpoint for a start, and at most one more for each such thread.
- **Turns from before the start.** Everything on a thread up to its last close whose opener is not held, and on to its next opener, is one span that began before the log, as in [Complete recordings](complete-recordings.md), "Spans", and no replay starts inside it. A dump is read by the same rule, which the loader holds (`load/spans.rs`).
- **If its file cannot be made**, the start has been answered already, since the copier's own thread makes it. The process logs a warning and runs on, its copying ended, and the stop's answer names it as not recorded.
- **A line that names a blob from before the start** can only come before the first checkpoint, since a blob is written just before the answer naming it and no job is under way at a checkpoint. No replay starts there.

## 6. The end

**A stop**, whatever each reader is doing:
1. Core takes the request. Its dump thread, after any rest or dump already waiting there, saves Core's own rest into `logs`, then every live reader's. One that cannot be saved, Core's among them, holds nothing up: the log is cut where its file ends, or not recorded, and the answer names it.
   - Core's sound file, where the recording has a video, is closed meanwhile by its own writer, whose answer the next point waits for as it does for the rests. So it is whole before the recording process joins it.
2. Core's copier ends on that thread once Core's own rest is saved, so that Core's never lets go of its view of the ring. When each rest is written or has failed, Core says "Recording stopped", tells each reader to stop, and sends the guardian `StopRecording`. If its copying ended before, it has said so.
3. The guardian's dump thread, after any earlier Core's rest, saves the guardian's own rest with the same function, then signals the recording process, which seals. Core answers the client with the path.

**A stop always ends the recording** (Claude, 2026-12-22). If Core ends during one, for any reason, the recording ends there and the next Core does not record (Dickson, 2026-12-22). The guardian knows of the stop in one of two ways:
- *It read Core's `StopRecording`.* It does the third point at once, whatever became of Core's rest.
- *It did not, and Core's `.stop` is there.* It looks for that file once the generation is gone, before it starts the next Core, and only while a recording runs. It then does the third point. The look has 1 second (`STOP_LOOK_LIMIT`, Claude, 2026-12-22), since speech waits for it: a disk that has not answered by then leaves the recording going on, with a warning.

A Core that ended having sent `StopRecording` is read before its end is acted on. One that ended before it sent it, its own rest not saved, had not stopped anything yet: the recording goes on, which the next Core says as it starts.

What this means for a reader that is:
- **Idle or busy**: its copier may go on appending while the rest is read or sealed. Lines past the rest are no part of the log.
- **Hung**: its rest is as good as any other. Until it wakes and reads the stop, its copier writes to a deleted file: on NTFS the file and folder go at once, writing goes on without error, and a file made later there is refused (tested 2026-12-22).
- **Starting**: when it reports in, Core compares what it was launched with against now, and tells it to stop or to record.

## 7. Crashes and hangs

**The rule.** After any end of a child, clean or not, its parent saves its rest. Core does it for a reader, the guardian for Core. The way it ended decides only whether there is a minidump, as today.

**At a quit.** Core starts its exit sound, waits for its readers, saving each one's rest as its exit is taken, then for the sound's end and for what its dump thread still writes, all within the 2 seconds it already has (`EXIT_LIMIT`). The sound is waited for after the readers, since it alone may take all of that time (Claude, 2026-12-22). The guardian saves Core's rest and then its own on its dump thread, and waits at most 1 second for them. That can delay only a launch that replaces a running Verbatim.

**A reader waits for its copier as it ends** (Dickson, 2026-12-22), only while it records. Its `end` (`verbatim-live/src/reader/shell.rs`) writes its root's `over` line, ends its workers, handlers and hooks, each thread writing its own `over`, and finishes its log, whose last line says that it stopped. Then it asks its copier for one more look and waits until that look is over, at most 1 second (`COPIED_WITHIN`). Nothing of a key, an event or speech waits for it: every loop of the reader is over. Two others wait for its exit: the guardian before it starts the next Core (`GenerationWait`), and Core before it runs that reader again. A copier that has ended or panicked answers at once, since its end of the channel is gone; one stuck in a write costs the second.

**So a recording in which Core crashed** replays as a whole (Dickson, 2026-12-21), though nobody then holds an old reader's ring: each reader that ends itself has copied its own last line. A log is whole where it holds that line, or runs to the end its rest gives, and otherwise it is short, with its reason. That is short even where it holds every message its Core received:
- **A reader that was killed or crashed, whose Core died before it saved its rest.** It loses about 100 ms of lines on a disk that answers. Two failures must come together, and what is lost may be a message Core received.
- **A reader whose disk did not answer within the second**, where its Core has crashed.

A log that is whole may still have threads that stop in the middle of a turn, and the replay notes a thread that stops at its last recorded line, which fails nothing.

**A stuck disk delays speech after a crash**, which Dickson accepted (2026-12-22). Windows ends a process only once its pending I/O is done or cancelled ([`TerminateProcess`](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-terminateprocess)), and a write waiting for a disk may be neither. So a Core or reader that dies while its copier's write is stuck stays until the disk answers.
- *When Core is stuck*, the next one starts after about 6 s: 2 to exit after its crash (`CRASH_EXIT_BOUND`), 2 once ended (`TERMINATED_BOUND`), and 2 once its job is ended. For that, `GenerationWait` gains one rule: a Core that outlives its 2 s has its job ended at once, instead of being waited for with its readers for 21 s more (`SHUTDOWN_LIMIT`). Its readers then end without cleaning up, as they do after the 21 s.
- *When only a reader is stuck*, 23 s: the 21 for its generation and 2 once that is ended. If Core lives, it runs that reader again at most 23.5 s after closing it, and the rest of speech goes on.
- *Today* a write to the log file by a process's log thread has the same exposure, and so has a reader's minidump that Core is writing. The guardian writes Core's own after the next Core's start. Recording makes this likelier.
- *Shorter:* cancelling the write from the ending process adds nothing, since Windows already asks for that. For a stuck reader only files written by a longer-lived process would help, against the decision that each process copies its own ring.

**The cases.**
- **Core dies**: the guardian waits out its readers, which see their pipe close and end. It then finishes a stop that Core had begun (section 6), for whose file it looks for at most 1 second, starts the next Core, which records from its start if the recording is still on, and saves the dead Core's rest.
- **The guardian dies**: Windows ends Core and the readers with it. Each loses what was not copied, about 100 ms of lines and the piece being written, or more if the disk stands still, and the recording process seals the rest. Windows shutting down is the same: the guardian ends itself (`session_ended`), and its job ends the others.
- **The recording process dies**: copying goes on, and `--finalize` works afterwards. If Windows itself crashes, what it had not yet put on the disk is lost too.

## 8. The messages

**A client and Core**: the control protocol, version 10, approved by Dickson (2026-12-22). Core's shell answers each request through its `Responder`, and neither steps the reducer, as `DumpRecorder` does not.
- **`StartRecording { folder: String, video: bool }`**. `folder` is absolute, and absent or empty, by the check `--record-folder` has.
  - Answer: `ReplyPayload::RecordingStarted { folder: String, video: VideoOf }`, once Core records and every running reader has been told. `VideoOf` is `NotAsked`, `Running` or `Failed`. A video has 28 seconds to start (`VIDEO_START_LIMIT`), and one that does not leaves the recording without it.
  - Refused by `Frame::Error { message }`, which names why: in any state but off; when the folder is not taken; when the recording process does not start or is not ready in its limit; or when Core has no ring. A reader that cannot record refuses nothing, since the start waits for no reader: it is named as not recorded at the stop.
- **`StopRecording`**, no field.
  - Answer: `ReplyPayload::RecordingStopped { path: String, short: Vec<ShortLog> }`, once the recording process has ended: `path` is the sealed `recording.sqlite`, and `short` lists each log that ends early, was not recorded or cannot be replayed, with its reason (Dickson, 2026-12-22), then what the video lacks in the same form, under the file's name: `video.mp4` where it did not start, ended early or was not joined, and each sound file that is not in it or lacks sound (Claude, 2026-12-23). Sealing takes as long as the recording's length asks, so a client reads with no short timeout; the runner uses `finish_timeout`.
  - Refused by `Frame::Error` in any state but on. While a recording starts, that recording goes on, and the answer says so. A recording that ended but did not seal is an error too, naming the folder and `verbatim-recorder --finalize`.

**Core and the guardian.** A new private pipe, one for each Core, whose far end only Core holds.
- Core sends `StartRecording`, with the level and the folder. Without it nobody makes the folder or starts the recording process.
- The guardian answers `RecordingStarted`: ready, with whether the video runs, or refused with the reason. Without it Core could record before the video runs, or wait for ever on a start that cannot be made.
- Core sends `StopRecording`. Without it nothing is sealed until Verbatim quits.
- The guardian answers `RecordingStopped`: sealed, with the short logs of the recording process's account, or not, with why. Without it the client would open a file still being written.
- **One request at a time.** Core sends none before the last is answered. The guardian does not count on it: each request holds its own answer. Bytes that are no request close both of the guardian's ends, and a closed end is Core's answer, so it never waits for ever. A start not yet answered is then withdrawn. A stop that gets no answer leaves the guardian recording and Core off: the client is told the folder, and that Verbatim is to be quit or restarted, after which it is sealed.
- **When Core dies**, the guardian closes that Core's pipe unread and withdraws a start it has not answered. A stop needs no message then, since Core's `.stop` tells it.

**Core and each reader.** Two ordinary messages on the existing pipe, in the three types Core writes to a reader.
- `StartRecording`, with the folder. Without it a running reader has no way to know. A reader launched during a recording has the folder on its command line instead.
- `StopRecording`, no field. Without it the reader would copy for ever.
- **No answer to either.** At the stop, Core reads the ring itself. The reader's rules only hand both messages to their shell.

**The guardian and the recording process** share one more inherited event, `stop`, beside today's `ready` and `video_running`.

**What the replay needs.** The start's messages come before copying begins, so they are not in the recording. Core's saved state gains one fact: whether it records, and where. The replay needs it for one decision, telling a reader that was starting. Core's inbox has four kinds of item for it: the guardian's answer, rests saved with what Core's sound file lacks, the start's own, and that Core's own copying ended, each read back from its line. A reader's start has one item, its own.

## 9. States and limits

- In Core, four: off, starting, on, stopping. The rests written and the guardian's answer are two events within stopping, which keeps from the first to the second what the sound file lacks. Core keeps nothing of whether its sound is recorded: the writer has the file, and every stop asks it. The four are one value of the shell's, which its launcher and its dumps are given what they need of.
- In each ring, none. In each process, one: whether it has a copier. An old copier still stuck in a write shares nothing with a new one.
- In the guardian, three: off, preparing, on (section 12).
- Special cases, two: a reader that was starting, and an item from before the start.

## 10. The tables REVIEW.md asks for

**Speech changed.** NVDA has no recording of itself, so 0 of its lines. Core's shell gives its reducer the message, which a job of its own says in the queue's turn (`Input::Say`). Nothing is said for a request refused by the state, for a stop whose seal then failed, which its client is told, nor by the Core that follows one that crashed with a stop begun.
- A start by request, once Core records: "Recording enabled", "Recording with screen and audio capture enabled", or "Screen and audio capture failed; recording without video". These exist, and are said as an ordinary utterance that a key cuts.
- A start that fails: "Recording failed to start", existing.
- A stop, once every rest is saved, or the end of Core's own copying, at once: "Recording stopped", `recording-stopped`. Each recording's is said once.
- A Core restarted while recording: as today, the level's message with the first focus.

**Facts: owner, writers, readers.**
- Whether a process copies: its own state, by the value it owns; Core's thread, the reader's or the guardian's; the copier.
- How far the ring is written: `written` and `reserved`; the writers; the copier, Core's look and the parent. How far it was read, or is being read: the position; the copier; Core's look.
- Why copying ended: one value set once; the copier; Core's look and the log.
- How far a file reaches: the file's own length; the copier; the parent's save and the loader.
- Where a log begins: its frames file's first words; the copier once; the parent's save and the loader.
- Where a log should end: its `.stop`, or else its `stopped` line or its rest; the process or its parent; the loader.
- Whether a dead Core had begun a stop: Core's `.stop`; its dump thread; the guardian, once, as that Core's generation is gone.
- Whether the video runs: the recording process's `video_running`; the guardian, as it answers a start or launches a Core. It keeps no copy.
- Whether this Core records: Core's `Recording`; Core's thread; launches.
- Whether sound is recorded: the tap's flag; Core's thread, by `SoundRecorder`; the audio thread. The file, and why it lacks sound: the writer's own; nobody else reads it before its answer.
- Where the sound is in time: its file's `vbst` chunk, the start's instant on the run's clock; the writer once; the join, which places it against the video's first frame, in `video.jsonl`.
- Whether the next Core records, and where: the guardian's state; the guardian; a Core at its launch. Core's own fact is another: what its children do now. No answer repeats the folder.
- What a reader was launched with: its launch; the launch thread; Core, from the `Launched` item.

**Decisions outside Core's job: who, on what, and does it see it in order.**
- End copying: the copier, from `reserved` after its read, or from its own error. Yes.
- What the rest is: the parent, from the file's length and the checked read. The loader judges what it proves. Yes.
- Does the next Core record: the guardian, from its state and the dead Core's `.stop`, once that generation is gone. Yes.
- Is a reader told: Core, from its state and the `Launched` item, in one inbox. Yes.
- **Mechanisms.** The copier, the rest, the guardian's pipe, and a reader's wait for its copier's last look. None is there for speed. One invalid value no type can remove: a file that its ring has left behind, which the loader finds.

**Order, and what keeps it.**
- A piece reaches the file only after the check that it was not overwritten: one function gives the checked piece, the only thing the file's writer takes. A look ends whatever its reads give, since it steps over the pieces up to the newest frame there was as it began.
- No writer waits for the copier, but for a reader that has written its last line: the copier is made from the ring's words alone, so it holds neither lock. That removes the locks it could capture, not those a call it makes takes, so it logs no error.
- Core reads where its copying begins before it writes any reader's `StartRecording`: Core's state, since only "on" sends it. The `Unsent` rule relies on this.
- Rests before anyone is told to stop: Core's state, since only the item "rests saved" leads there.
- An earlier Core's rest before the recording process is told: one dump thread, whose last job signals it.
- A dead Core's stop before the next Core: one place, where its generation is gone.
- A client's request is answered once: its responder, whose drop answers.
- **Threads and lifetimes.** The ring's lock: writers alone. The file: the copier alone, open to others for reading and deletion, closed as copying ends. The rests: the dump threads. The ring: its parent, until its rest and any dump are written. The guardian's pipe: one Core.
- **Failures and test tools.** File not made, write failed, disk full or ring overrun: the copier ends, with the reason. A folder already deleted: the same, logged below error, since a reader that hung through a stop meets it. Folder or recording process: `RecordingStarted`, refused. A frame the guardian cannot read: it closes the pipe, and Core refuses starts. A rest not written, Core's own among them: the stop goes on, and its answer names the log. A test's slow or failing file produces only delays a real disk can.

**Attempts to break it, with the outcome.**
- *A rest is read while that process's copier appends, or a hung reader's copier writes after it.* The file only grows, by bytes the rest also has or by later ones. If a flood overwrites bytes the parent was reading, the rest starts later, and the frames' numbers show whether the file reaches it. Holds.
- *The disk stands still, and Core's ring fills.* Core's look finds it, Core says so, and speech goes on. The frames' numbers show the hole, and Core's log is named. Holds.
- *The copier loses the processor at any point, for any time.* It holds nothing, so every writer goes on. If they pass it by a ring's length, its check drops the piece. Holds.
- *A copier stuck in a write to an old folder returns during the next recording.* It has its own file and position, finds its owner gone, and ends. Holds.
- *The guardian dies, and the logs end up to 100 ms apart.* A message received may lack its `send`, but above the last place in the sender's log, which `Unsent` accepts. Holds.
- *Core crashes between its own rest and the stop.* The guardian finds Core's `.stop` and finishes the stop once the readers have ended. A reader whose rest was not saved has copied its own last line, or is short. Core's lines after its `.stop`, its panic among them, are only in its dump. Holds.
- *Core crashes before its own rest is whole.* There is no `.stop`, only a part, and no `StopRecording` was sent, so the recording goes on and the next Core says so. Accepted.
- *Core crashes while its sound is recorded.* The file is valid after every write, and ends at the last sound that played; the next Core, launched into the recording, writes its own, and the join places each by its start. If the first file lacked sound, only that Core's log says so. Accepted.
- *A stop, and the writer's disk stands still.* The stop waits for the file as it does for the rests, on no thread of speech's; the audio thread loses blocks once the ring is full, over two seconds of sound, and the answer counts them. Holds.
- *The audio device is opened again.* In the same format, the file goes on, with silence for the gap. In another, it ends there, and the stop says so. Accepted.
- *An audio thread that read the flag before a stop gives its block after it.* The next file leaves it out, since it played before that file's start. Holds.
- *A recording starts and stops while nothing plays.* The file is silence of the recording's length. Holds.
- *A key pressed as the start is taken.* It is in Core's checkpoint, or recorded whole. Holds.

## 11. Measurements, then build steps

**The limits**, from release builds (2026-12-22).
- *A held arrow key in File Explorer, with the disk stopped for 10 s, stays within the ring.* The listener writes 3.0 MiB a second, so about 30 of its 64 MiB are uncopied at the end.
- *A flood with a disk that answers leaves less than 8 MiB uncopied.* It is a page changing 300 controls as fast as Edge allows, or a console window retitled at every line: 19 and 26 MiB in their busiest second. A copier woken at once left at most 2.1 MiB.
- *Not promised: a flood with the disk stopped.* It fills a ring in 2.5 to 3.5 s, and the recording ends visibly. A real disk can stand still that long: Windows gives one that stops answering about a minute.

**How each is held.**
- *No writer waits, and no line is lost or torn*: without a clock, by three tests in `crates/verbatim-recording/src/copying/tests.rs`. One holds a write of the copier's while the writers go three ring lengths on, one runs a writer before each load of a look, and one runs a look after each store of a writer's.
- *The other two* depend on the disk and the machine, so a measuring build prints each process's rate and the most its copier found uncopied.

**Measured with the built copier**, in release builds, one run each of 45 s on this machine's disk (Claude, 2026-12-22): the page left at most 3.6 MiB uncopied and the console 5.6, that in the outpost of the console as its text first came. Both logs were whole. [The performance page](../../books/dev/src/reference/performance/core.md) has what a line and the copier cost.

**The steps.** Each lands alone and leaves main working. Lines are without tests, net of what is removed.
1. **The copier, its file, the rest, and the loader for both.** Built.
2. **Every `--record` run uses it.** Built, format version 24. A write of the copier's to a pipe can be cancelled as its process ends and a stuck disk's perhaps not, so section 7's bounds are held by the scripted tests of `GenerationWait`. The process tests are in `verbatim-guardian/tests/guardian/recorded.rs` and `verbatim-process/tests/traced.rs`.
3. **A recording that begins mid-run.** Built, format version 25. A caller of `Copier::start_in_mid_run` gives the post of the start's item. `verbatim-guardian/tests/guardian/mid_run.rs` writes a real run's logs again, their copying begun inside each kind of a reader's spans and between them, and `verbatim-process/src/recording/copier.rs` tests the checkpoint that a start makes due.
4. **The guardian's pipe and its states**, in two halves (Claude, 2026-12-22).
   - **A recording that ends while its processes run.** Built, format version 26: a stop's rest, the recording process's `stop` event, the end `ran_on`, and the account naming a log no replay can start in.
   - **The pipe, its two requests and the states** (section 12). Built.
5. **The sound tap, on and off, and the video of a recording that a request starts.** Built, format version 28: `crates/verbatim-audio/src/wav.rs`, with its tests, and `verbatim-guardian/tests/guardian/asked_video.rs`, which asks a real Verbatim for recordings with a video. The tap is installed once, with a flag for whether it is on. Its writer thread takes two requests: start this file, and stop and say when it is closed. Nothing changes owner on the audio thread, and nothing wakes while it is off. A launch at the `video` level starts its file the same way, once the device has opened.
6. **Core's states, the readers' two messages and the control requests.** Built, format version 27: `verbatim-guardian/tests/guardian/asked.rs` asks a real Verbatim for recordings, and `verbatim-core-shell-logic/src/recording/tests.rs` holds each state's answers.
7. **The speech**, and the end of the whole recording where Core's own ends early. Built: `a_recording_whose_core_copies_no_more_stops_by_itself` in `asked.rs` holds a real Core's copier still until the ring laps it, then has it lose a line.

Step 3 uses the spans of [Complete recordings](complete-recordings.md), which recording format 22 holds. The six scenarios come last.

## 12. The guardian's states

Built in `crates/verbatim-guardian/src/recording.rs`, the pipe in `crates/verbatim-process/src/guardian/requests.rs` (Claude, 2026-12-22, but where it says otherwise).

**Three states.** Off holds nothing. Preparing and on hold the same one value, the recording: its folder, level, recording process and copier. Preparing holds also who asked and when "ready" is due, which nothing else keeps. `--record` is the same preparing, asked for by the launch. An answer is a token whose drop sends one.

**Sealing is no state.** A thread made for one stop waits for the recording process, reads its account and answers (Dickson, 2026-12-22). The guardian's exit abandons it, and the recording process finishes alone. So the guardian is off as soon as a stop is handed over, and takes a new start while an old recording seals: the two share no folder, process or copier. Only a new Core can ask that, since one that stopped waits for its answer.

**What each state does.**
- *A start.* Off: takes the folder, copies its own log and starts the recording process, then preparing. What cannot be had is refused. Preparing and on: refused.
- *The recording process is ready.* Preparing: answered, then on.
- *It ends, or is not ready in time.* Preparing: a request is refused and the process ended, then off, and the folder keeps what is in it. A launch is on, its late process left running, since it may still seal. On: the processes record on, and `--finalize` seals.
- *A stop.* On: the guardian's rest is saved and the sealing thread started, then off. With the recording process gone, answered as not sealed. Off and preparing: answered that none runs.
- *Core ends, or its pipe closes.* Preparing: a request is withdrawn as if refused; a launch has no Core yet. A pipe closed by a Core that lives on changes nothing while a recording runs. On: a stop it had begun is finished, else the next Core records.
- *A reader ends.* Nothing: Core saves its rest.
- *A quit or the session's end.* As Core's end; then, if on, the recording process finishes at the guardian's end.
- *A full disk.* Off: a start whose folder cannot be made is refused. On: each copier ends, with a warning, and the answer to a stop says why nothing was sealed.

**Not recording**, the guardian has no copier, no wake and no extra thread. It keeps its 1 MiB ring and recorder, as every process does, whose lock its few lines take.

**The guardian's log** names the running Core again once a start has begun copying it, so that finalizing knows that Core was running (`finalize::started`). It knows a reader that was running by the message Core told it so in, a line of Core's log whether or not the reader read it.

## Decided by Dickson, 2026-12-22

- **Lines are written only to the ring, and a background thread in the same process copies it to files.** The parent process saves the uncopied rest of the ring after a crash.
- **The names.** The messages are `StartRecording` and `StopRecording` on every pipe, and the guardian's answers `RecordingStarted` and `RecordingStopped`.
- **A recording begins at the request, not at an older checkpoint.** The messages that start it come just before, so they are not in it. The request to stop is.
- **Core and the guardian get a private pipe**, carrying the two requests and one answer to each. Core names a folder the guardian writes into, which any program of the same user can already do with `--record-folder`.
- **Core sends readers the two messages, with no answer**, and the control protocol says that the start is answered once Core records and every running reader has been told.
- **About the last second may be lost** when a process dies with nobody left to save its ring.
- **Recording can never stall Core, speech or anything on the hot path**, so no writer waits for room. This replaces, for recordings, the rule of 2026-12-19 that a writer waits. A recording still never holds a gap: it ends visibly instead.
- **A reader that ends waits up to 1 second for its copier's last look**, only while it records, and only once its work is done and its last line written. No path of keys, events or speech waits.
- **The copier may wake ten times a second** while a recording runs, an exception to CLAUDE.md's rule on timed wakes.
- **A Core that outlives its 2 s after a crash has its job ended at once**, and the delay of speech left where a crash and a stuck disk meet during a recording is accepted.
- **`DumpRecorder` always makes an ordinary dump** and answers with its folder, during a recording too.
- **A Core that crashes while a recording is being stopped ends it there**, and the next Core does not record.
- **A thread made for one stop** may wait for the recording process, from the stop to its answer.
- **The answer to a stop lists the logs that are short, not recorded or cannot be replayed**, each with its reason, in one more field of `RecordingStopped`.
