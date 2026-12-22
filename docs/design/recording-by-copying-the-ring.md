# Recording by copying the ring

Status: reviewed, and nothing of it is built. [Recording and replay](../../books/dev/src/explanation/design/recording.md) describes today's code, in which a recorded process writes to segment files. The build steps are under "Measurements, then build steps", in the order of [the skeleton phase](../roadmap/skeleton.md)'s "Recording and replay". Code is cited as it stands at ee2d06fcf. Every choice is (Claude, 2026-12-22) unless it is listed under "Decided by Dickson" or named there as his.

## Summary

- **Every recording is made one way, whether it starts with Verbatim or later.** Writing each line to both the ring and a file would lose less only where a process dies with nobody left to save its ring.
- Every process writes only to its ring. While a recording runs, one background thread in each process, the copier, appends the ring's bytes to one file.
- **No thread ever waits for the copier or the disk.** If the ring is about to overwrite something not yet copied, the recording ends in that process at that point, and the writer goes on at once. The log ends at the last line copied, so up to a ring's length of lines before the overrun is lost too, as well as all after it. In Core this ends the whole recording, and Verbatim says "Recording stopped".
- When a process ends, however it ends, its parent saves the part of the ring that the file lacks, normally very little. A stop does the same for every running process, so **no reader ever answers**, and a hung or crashing one delays nothing.
- A log that ends early, and a process that was not recorded, are always named in the stop's answer.
- In lines it is about even: 1,520 removed and 1,410 added, by estimate. Between processes it is clearly smaller: no process changes medium, and nobody is waited for one by one.
- What it costs: a disk that stands still long enough for a ring to fill ends the recording, where waiting would have saved it. The remedy is a larger ring. When a process dies with nobody left to save its rest, what its copier had not yet written is lost.

## Terms

- **Ring**: 64 MiB of shared memory per process, holding its newest lines. The parent made it and can read it after the process dies.
- **Frame**: one entry in the ring, a line or a large text (a blob). Frames are numbered without gaps, and each says how long it is.
- **Start region**: the first lines of a process, kept apart in the ring and never overwritten.
- **Place in the ring**: a count of bytes since the ring began, which never goes back. **Place on a pipe**: a message's number on that pipe.
- **Copier**: the new background thread. It exists only while its process records.
- **Position**: how far the copier has got. Everything before it is in the file.
- **Rest**: the ring's bytes from the file's end to the newest frame, saved by the parent.
- **Checkpoint**: a process's saved state in its log, from which a replay can start. It is written only at a quiet turn, when no job is under way.

## 1. One way for every recording

A process started with `--record` begins its ring as always and starts its copier once its first lines are in and before any other thread exists, so its file holds everything from the first line. The same code starts a recording later. The command line says two separate things: which ring to use, and optionally which folder to copy to. The guardian, which has no ring today, gets one of 1 MiB and the same copier. Nobody else reads it, so it is plain memory, not a shared section.

**What is deleted.** Line counts are estimates where a file goes in part.
- `verbatim-process/src/recording/segments.rs`, whole: 497 lines.
- `verbatim-process/src/recording/store.rs`, whole: 125 lines, the folder of blobs. Blobs are in the ring, so they are copied with everything else.
- `verbatim-win32/src/segment.rs`, about 270 of 308, tests included. Only `rename_new` stays.
- `verbatim-recording/src/finalize.rs`, about 330 of 450. `exit_codes` and its two helpers stay.
- `verbatim-recording/src/load.rs`, about 180: `content`, `all_zero`, `split`, `line_start`, `segment_files`, `store_names`, `holds_nothing`, and the rules for a log cut at a missing blob, with most of `cut_at` in `load/blobs.rs`.
- `verbatim-process/src/recording/start.rs`: `start_recorded` and `start_over`.
- `verbatim-guardian/src/recording.rs`: `take`, replaced by making one new folder.
- In the recorder, the room kept for last lines (`append_last`, `STOPPED_ROOM`) and the choice between counting a loss and ending the log (`Losses`).
- In Core's `dumping.rs`, the branch of `asked` that answers a recorded run with the recording's folder.
- Tests: `segments_tests.rs`, 544 lines, `tests/finalizing.rs`, 135, and those of the blob folder.

**`DumpRecorder` always writes an ordinary dump**, recording or not, since every process has its ring. It is never refused for a start or a stop under way, since no process changes where it writes. A crash's minidump still goes beside the recording.

**What stays of the rule that a recording's writer waits.** Kept: a dropped key or sound record is counted by the recorder; the keyboard hook wakes Core when its record ring is half full; `dropped_before` is gone from the format. Removed: its segments, in which a writer waits for the disk, with their backlog and tests, `Losses`, and the special case in the panic hook (`fail_on_panic`), which exists only for that wait. Until step 2 a recorded run can wait for the disk.

## 2. The files

The recording's folder holds a folder `logs`, with `<log>.frames` for each process and `<log>.rest` where a parent saved one.
- **A frames file** starts with four words (a mark, the start region's size, the place in the ring copying began at, and zero) and the start region, in one write. The ring's bytes follow in order. The copier need not understand what it copies, so a piece may end inside a frame.
- **A rest file** starts with a mark and the place of its first byte, then the bytes. It is written even when no byte is left, because its end says where the ring ended.
- What a person reads, the sealed database and `recording print`, does not change.

**Saving a rest.** One function, on the parent's dump thread. It works out the file's end from its length, copies the ring from there to the newest whole frame, and then reads how far the writer has got, as a dump does (`copy` in `ring/words.rs`). Bytes overwritten meanwhile are left off the front. If the file, its length read again, does not reach what is left, nothing is saved. With no frames file, or one shorter than its start region, the process was not recorded and nothing is saved.

**One loader.**
1. Lay the rest over the file at the rest's own place. Both copy one stream, so it does not matter whether the file grew meanwhile.
2. Read forward by each frame's length into the list of frames that `load/dump.rs` makes from a dump. A torn last frame is dropped. A malformed frame, or a `gap` line, ends the log there.
3. Line numbers missing between the start region and the first frame count as overwritten, as in a dump.

**When a log is whole.** Only if it ends in the `stopped` line of a quit, or reaches the ring's end as its rest gives it. A `stopped` line that says the recorder failed does not count. Any other log is named in the stop's answer as ending early, and `--keep` refuses it, but for an old reader's whose Core crashed (section 7). A process with no frames file, or killed before its start was written, is named as not recorded. It counts as empty and never fails the seal.

**Finalizing and sealing.** Finalizing changes no log. The recording process reads `logs`, adds the ends of the processes that have ended, writes the database, and only then deletes `logs`. If it dies half way it can run again. Four rules change, because processes begin and end recording at slightly different moments:
- The database's reader keeps where a log really begins, instead of assuming its process's start.
- `load_sealed_log` refuses a log with no `end`, and one whose process ended with code 0 but that has no `stopped`, `cut` or `gap` line. Both are sound here: a stop leaves every process running, and an overrun, a full disk or an old reader whose Core crashed leaves a log that ends early though its process may then quit with code 0. So the database says for each log how its recording ended, in one line that the finalizing writes: at a stop, early, or with its process. The rule asks for `stopped` only of the last, and is never dropped, since without it a missing `stopped` is a guess (Claude, 2026-12-22).
- The lines missing after the start region are given to the loader as overwritten, in a sealed log too: its rule that a hand-off is not taken behind an earlier one that waits is right only past lines it knows were lost.
- `seal.rs` refuses a message received but never sent (`Unsent`). Places on a pipe are numbered, so a missing `send` is accepted only in these cases:
  - its place is above the last one in the sender's log, and that log does not end in the `stopped` line of a quit;
  - it went from a reader to Core, and its place is below the first one in the reader's log, or that log holds none;
  - the sender has no log at all, and is named as not recorded.
- Any other stays an error: one between two held places, or one from Core below Core's first place.
- What this cannot catch: a `send` lost at the very end of a log that was cut, and a reader's `send` lost between its start and the first place it holds. The second can be checked against `sent` in the reader's first checkpoint.

## 3. When the ring would overrun the copier

- **The rule.** A writer whose frame would overwrite bytes at or after the position turns copying off, with the reason, and writes its frame at once. It does this under the ring's lock, which it holds for the frame anyway, so numbering, the frame's head and `reserved` stay as they are today. Copying never goes on past the missing piece. The log ends where its file does, which can be up to a ring's length before the overrun.
- **Other ends.** The copier turns copying off itself when its file cannot be made or a write fails, as on a full disk. A disk that never answers ends in the rule above, once the ring is full.
- **How the copier reads.** It takes from the ring's lock the position and the newest frame's end, and lets go. It copies at most 1 MiB into its buffer with no lock held, takes the lock again, and checks that copying is still on for its own recording. If so the buffer is sound: only a writer that first turned copying off can have overwritten those bytes, and only the copier moves the position. If not, the buffer is dropped. It writes the file with no lock held, then moves the position under the lock.
- **How Core's own end is told.** Core looks between turns, only while recording, whether its own copying has ended. If so it posts itself an item, says "Recording stopped" at once, and stops the whole recording as a request would.
- **How a reader's is told.** Its copier logs the reason, and the stop's answer names it if its log is short. Core is not told at once.
- **A panic.** A panic's line is written as today, on the hook's thread too, since nothing in the ring waits. If the copier itself panics, the standing rulings on panics hold ([containment](containment.md)): Core ends, or that reader. The parent saves the rest, starts a new process, and the recording goes on.
- **The keyboard hook and the audio thread** write no lines. Each pushes into a ring of records of its own, which Core empties. If one overflows, the log has a `gap` line, and so ends there.

**What could hold up a hot thread, checked in the code.**
- *The ring's lock.* The copier holds it for a few words, three times for each piece, with no file call and no copy. A thread that loses the processor while holding it delays a writer until it runs again. The code sets no figure for that, but it is so today for every thread that writes lines. Normal priority keeps it as rare as for those.
- *Waking and starting the copier.* A wake is one system call, made only when it is asleep, and is measured before the first step. At a start, Core's thread sets the ring's state and starts a thread. The copier itself makes the file and its buffer.
- *The checkpoint at a start.* Core's or the reader's own thread writes it to the ring at a quiet turn, with no disk. A key can wait behind it, as behind each checkpoint today, so its time is measured.
- *Core's answer to an end.* One look for each turn. Rests are saved on the dump thread, below normal priority, which reads the ring with no lock (`copy`). If the disk still stands, only the stop's answer is late. The guardian makes the folder and starts the recording process on its own thread. A stalled disk delays its judging of Core, never Core, whose writes to its pipe do not block.
- *Memory.* Under a severe shortage Windows may page a ring out, recording or not, as today.

## 4. When the copier wakes

- **Asleep**: everything is copied. The first new frame wakes it, and nothing else does.
- **Writing**: it copies until nothing is left. Nobody wakes it, since it looks again before it sleeps. New frames gather by themselves while it writes.
- **What that costs.** An idle process has no wakes. A busy one has few, since its copier seldom sleeps. A quiet one has up to one for each burst of lines, which is measured before the first step. The copier runs at normal priority: below it, a busy machine could starve it until the ring fills, or leave it holding the lock.

## 5. The start

**Copying begins at the newest frame**, between the turn that took the request and the next, and a checkpoint is made due at once. An idle process writes it immediately, since the request woke it. A process that is never quiet is recorded in full, but cannot be replayed until its first quiet turn. If a stop comes sooner, the stop's answer says that this log does not replay. Dickson chose this over an old checkpoint already in the ring, which would keep minutes from before the request, passwords included. For the past there is the dump. No file ever holds a line of the ring from before copying began, except the start region, which every log needs.
- **One trap, closed.** Core's reading thread may record a message just before copying begins, and Core take it just after the fresh checkpoint. The message's content is then not in the recording, and that checkpoint is unusable (`UnheldContent` in `load/start.rs`). The rule: when a thread takes something recorded before copying began, a new checkpoint becomes due. Each old item can be taken once, so this ends by itself.
- **A line that names a blob from before the start** can only come before the first checkpoint, since a blob is written just before the answer naming it and no job is under way at a checkpoint. It is kept, and no replay starts there.

## 6. The end

**A stop**, whatever each reader is doing:
1. Core takes the request. Its dump thread saves the rest of Core and of every live reader into `logs`, after any rest or dump already waiting there.
2. When they are written, Core turns its own copying off, says "Recording stopped", tells each reader to stop, and sends the guardian `StopRecording`. If its copying had already ended, it has said so.
3. The guardian's dump thread, after any earlier Core's rest, saves the guardian's own rest with the same function, then signals the recording process, which seals. Core answers the client with the path.

What this means for a reader that is:
- **Idle or busy**: its copier may go on appending while the rest is read or sealed. The loader lays one over the other, and lines past the rest are kept if they reached the file.
- **Hung**: its copier is a thread of its own, so its file is written while it hangs, and its rest is as good as any other. When it wakes, it reads the stop. Until then its copier writes to a file already deleted. Tested on an NTFS disk (2026-12-22): the file and folder go at once, the writer keeps writing without error, and a file made later in that folder is refused.
- **Starting**: when it reports in, Core compares what it was launched with against now, and tells it to stop, or to record in the opposite case.
- **Crashing**: it is dead, and its rest is saved as in section 7.

## 7. Crashes and hangs

**The rule.** After any end of a child, clean or not, its parent saves its rest. Core does it for a reader, the guardian for Core. The way it ended decides only whether there is a minidump, as today.

**At a quit.** Core plays its exit sound first. Only then does it wait for its readers and for what its dump thread still writes, within the 2 seconds it already has (`EXIT_LIMIT`). The guardian saves Core's rest and then its own on its dump thread, and waits at most 1 second for them, normally milliseconds. That delays no speech and no restart after a crash. It can delay only a launch that replaces a running Verbatim, while the disk stands still. Without it every recorded run would lose its end.

**A reader does not wait at its quit**, since at no point in it is it free of others. Its `end` (`verbatim-live/src/reader/shell.rs`) ends its workers, handlers and hooks and then finishes its log. No application waits for it after that, but two others still do:
- The guardian starts the next Core only when the dead one's readers have exited (`GenerationWait::clean`, then `generation_gone` and `start_core`). A reader's wait would delay the return of speech after a crash.
- Core runs a reader it still wants again only after the old one's exit (`exited`, `drop_exited`, then `peer_ended` in Core's reducer).

**A recording in which Core crashed** replays as a whole (Dickson, 2026-12-21). When Core has died nobody holds an old reader's ring, so if that reader's copier has not finished, its log ends early. Sealing and `--keep` count such a log as whole if it holds the `send` of every message its Core's log received from it, since nothing it sent later reached anyone (Claude, 2026-12-22). The reader still waits for nothing at its quit, for the reasons above. Messages from before its log began, which section 2 accepts, are not counted.

What that rule cannot see, a limit of it (Claude, 2026-12-22):
- **What the reader did after its last message Core received.** A call that acted on an application, such as a selection Core had asked for, may have been made and its line lost: the application changed, and no log says by whom. The next Core and its readers record what they read of the application, so their own replay is not affected.
- **How the reader itself ended.** Its panic after that message, or a crash or hang whose rest the dead Core had not yet saved, leaves no line.
- **Why its copying ended.** A full disk or an overrun before Core crashed leaves the same log as a copier that did not finish, and up to a ring's length of its lines may be missing.
- **A Core's log that itself ends early.** It lacks the last messages it received, so it proves nothing of its readers' logs. The recording is refused all the same, since that Core's log is not whole.

The rule says only that the log is whole. Its threads may still stop in the middle of a turn, and the replay notes a thread that stops at its last recorded line, which fails nothing.

**The cases.**
- **Before a process has begun to copy**: it was not recorded. Nothing is saved but its minidump.
- **Core dies**: the guardian waits out its readers, which see their pipe close and end, their copiers still writing until then. It then reads Core's pipe to its end (section 8), starts the next Core, which records from its start if the recording is still on, and saves the dead Core's rest.
- **A reader ends in any way when Core is already dead**: nobody holds its ring. Unless its copier had finished, it loses its last lines, and is named as ending early unless the rule above counts its log as whole.
- **The guardian dies**: Windows ends Core and the readers with it. Each loses what was not copied, and the recording process seals the rest. Windows shutting down is the same: the guardian ends itself (`session_ended`), and its job ends the others.
- **The recording process dies**: copying goes on, and `--finalize` works afterwards. If Windows itself crashes, about the last second is lost, as documented today.

## 8. The messages

**A client and Core**: the control protocol, version 10, approved by Dickson (2026-12-22). Today's is version 9. Core's shell answers each request through its `Responder`, and neither steps the reducer, as `DumpRecorder` does not. A client of the same user can already start Verbatim with `--record-folder`, so the requests cross no new trust boundary.
- **`StartRecording { level: RecordingLevel, folder: String }`**, where `RecordingLevel` is `Detailed` or `Video`. `folder` is absolute, and absent or empty, by the check `--record-folder` has.
  - Answer: `ReplyPayload::RecordingStarted { folder: String, video: VideoOf }`, once Core records and every running reader has been told. `VideoOf` is `NotAsked`, `Running` or `Failed`.
  - Refused by `Frame::Error { message }`, which names why: in any state but off; when the folder is not taken; when the recording process does not start or is not ready in its limit; or when Core has no ring or its recorder has failed. A reader that cannot record refuses nothing, since the start waits for no reader: it is named as not recorded at the stop.
- **`StopRecording`**, no field.
  - Answer: `ReplyPayload::RecordingStopped { path: String, short: Vec<ShortLog> }`, once the recording process has ended: `path` is the sealed `recording.sqlite`, and `short` lists each log that ends early, was not recorded or cannot be replayed, with its reason (Dickson, 2026-12-22). Sealing takes as long as the recording's length asks, so a client reads with no short timeout; the runner uses `finish_timeout`.
  - Refused by `Frame::Error` in any state but on. A recording that ended but did not seal is an error too, naming the folder and `verbatim-recorder --finalize`.
- **`DumpRecorder`**, its form unchanged, always makes an ordinary dump and answers with its folder.

**Core and the guardian.** A new private pipe, one for each Core, whose far end only Core holds.
- Core sends `StartRecording`, with the level and the folder. Without it nobody makes the folder or starts the recording process, and a restarted Core would not record.
- The guardian answers `RecordingStarted`: ready, with whether the video runs, or refused with the reason. Without it Core could record before the video runs, or wait for ever on a start that cannot be made.
- Core sends `StopRecording`. Without it nothing is sealed until Verbatim quits.
- The guardian answers `RecordingStopped`: sealed, or not, with the exit code. Without it the client would open a file still being written.
- **When Core dies**, the guardian reads that Core's pipe to its end before it judges whether the next Core records. One wait may show it Core's exit before Core's last message. A `StopRecording` found there is completed, and a start not yet answered is withdrawn. If the pipe does not end, because Core could not be ended, it reads what is there and closes it.

**Core and each reader.** Two ordinary messages on the existing pipe, in the three types Core writes to a reader.
- `StartRecording`, with the folder. Without it a running reader has no way to know. A reader launched during a recording has the folder on its command line instead.
- `StopRecording`, no field. Without it the reader would copy for ever.
- **No answer to either.** At the stop, Core reads the ring itself. The reader's rules only hand both messages to their shell.

**The guardian and the recording process** share one more inherited event, `stop`, beside today's `ready` and `video_running`.

**What the replay needs.** The start's messages come before copying begins, so they are not in the recording. Core's saved state gains one fact: whether it records, and where. The replay needs it for one decision, telling a reader that was starting. Core's inbox gains three kinds of item: the guardian's answer, rests saved, and copying ended.

## 9. States and limits

- In Core, five: off, starting, on, saving, sealing. No list of processes, and no limit of its own.
- In each ring, two: not copying, and copying for one numbered recording, with the copier's two postures.
- In the guardian, four: off, preparing, on, sealing.
- Limits, one: 1 second at the guardian's quit. No writer has one, since none waits.
- Special cases, two: a reader that was starting, and an item from before the start.

## 10. The tables REVIEW.md asks for

**Speech changed.** NVDA has no recording of itself, so 0 of its lines. None of it is said for a request refused by the state, whose client has the answer.
- A start by request, once Core records: "Recording enabled", "Recording with screen and audio capture enabled", or "Screen and audio capture failed; recording without video". These are the existing messages, said as an ordinary utterance that a key cuts.
- A start that fails: "Recording failed to start", existing.
- A stop, or the end of Core's own copying: "Recording stopped", a new message, `recording-stopped`.
- A Core restarted while recording: as today, the level's message with the first focus.

**Facts: owner, writers, readers.**
- What is copied: the ring's writing state in each process; its copier, or a writer that would overrun it; writers and the copier, under the ring's lock.
- How far a file reaches: the file's own length, which the position never passes; the copier; the parent's save and the loader.
- Where a log begins: its frames file's first words; the copier once; the parent's save and the loader.
- Where a log should end: its `stopped` line or its rest; the process or its parent; the loader.
- Whether this Core records: Core's `Recording`; Core's thread; launches and the sound tap.
- Whether the next Core records: the guardian's state; the guardian; a Core at its launch. Core's fact and the guardian's are two: what Core's children do now, and what the next Core will do.
- What a reader was launched with: its launch; the launch thread; Core, from the `Launched` item.

**Decisions outside Core's job: who, on what, and does it see it in order.**
- Turn copying off: the writer, from the position, or the copier, from its own error, both under the ring's lock. Yes.
- What the rest is: the parent, from the file's length and the ring, checked again after the copy. Yes.
- Does the next Core record: the guardian, after the dead Core's last message. Yes.
- Is a reader told: Core, from its state and the `Launched` item, in one inbox. Yes.
- **Mechanisms.** The copier, the rest and the guardian's pipe. None is there to save wakes. One invalid value no type can remove: a file that its ring has left behind. The parent's save finds it.

**Order, and what keeps it.**
- The position moves only after the bytes are in the file: one function.
- Copying is off before a byte not yet copied is overwritten: one function, under one hold of the ring's lock.
- Core begins copying before it writes any reader's `StartRecording`: Core's state, since only "on" sends it. The `Unsent` rule relies on this.
- Rests before anyone is told to stop: Core's state, since only the item "rests saved" leads there.
- An earlier Core's rest before the recording process is told: one dump thread, whose last job signals it.
- The dead Core's last message before the next Core: one place, where its generation is gone.
- A client's request is answered once: its responder, whose drop answers.
- **Threads and lifetimes.** The ring's lock: any writer and the copier. The file: the copier alone, open to others for reading and deletion, closed as copying ends. The rests: the dump threads. No thread waits for the copier. The ring: its parent, until its rest and any dump are written. The guardian's pipe: one Core.
- **Failures and test tools.** File not made, write failed, disk full or ring overrun: copying off, with the reason. A folder already deleted: the same, logged below error, since a reader that hung through a stop meets it. Folder or recording process: `RecordingStarted`, refused. A frame the guardian cannot read: it closes the pipe, and Core refuses starts. A rest not written: the stop goes on, and its answer names the log. A copier over a test's slow or failing file produces only delays a real disk can, but not a real disk's own pattern.

**Attempts to break it, with the outcome.**
- *A start, then a flood of 100 MiB in the listener.* The writers run at full speed. If the copier falls a whole ring behind, the recording ends in the listener there, and its log is named. Core's own goes on. Holds.
- *A rest is read while that process's copier appends, or a hung reader's copier writes after it.* The file only grows, by bytes the rest also has or by later ones. If a flood overwrites bytes the parent was reading, the copier had already put them in the file, so the rest starts later and still meets it. Holds.
- *The disk stands still, and Core's ring fills.* Core turns copying off, says so, and speech goes on. The rests wait for the disk on the dump thread. The second look at the file's length finds the hole, so nothing is saved for Core, and its log is named. Holds.
- *A writer overruns while a piece is being read.* The check under the lock finds copying off and drops the buffer. If the piece was already being written, it was sound, and the file ends after it. Holds.
- *A copier stuck in a write to an old folder returns during the next recording.* Its number is not the ring's, so it ends without moving the new position. Holds.
- *A start and a stop at once, with a hung reader.* It has no file, and is named as not recorded. When it wakes, its file is refused, and the stop follows. Holds.
- *Core crashes between the rests and the stop.* The guardian finds no `StopRecording`, so the recording goes on, and its later rest of Core replaces the first. The old readers' files may go on past their rests. One that ends before its copier finished is taken as whole up to its rest, though its last lines, from after the stop was asked for, are missing. Accepted.
- *Core's file cannot be made after readers were told.* Core stops the recording. Its own log is named as not recorded, and the readers' logs still seal.
- *A key pressed as the start is taken.* If Core took it before, it is not in the recording, and Core's checkpoint holds its effect. If after, it is recorded whole. Holds.

## 11. Measurements, then build steps

**Before the first step**, in a throwaway build:
- Wakes and processor time of the copier: idle, typing, and a terminal flood. This design makes no attempt to save wakes, and one is added only if a budget is missed.
- The cost of a line with the comparison, not recording. Stop if the median rises by more than 2 per cent, or anything wakes.
- A real flood in a terminal: how many MiB a second each process writes, and the most ever uncopied, with the disk held to 10 MiB a second and with it stopped for 10 seconds. **If more than 32 MiB, half the ring, is ever uncopied, the ring is made larger**, to twice what was seen. With the disk stopped, that is a flood above 3.2 MiB a second. The listener was once measured at 283 KiB a second, which fills a ring in almost 4 minutes.
- How large and slow a checkpoint is, since one is now written at each start. Stop if Core's takes more than 10 ms. Also Core's turns and key times during the flood, recording and not, with the disk stopped. Stop if they differ by more than the runs do among themselves.

**The steps.** Each lands alone and leaves main working. Lines are estimates without tests.
1. **The copier, its file, the rest, and the loader for both.** Used by tests only. 360 added. Unit tests: an overrun, after which the writer has gone on and the file has nothing past the hole; a file whose write never returns, with no writer held up; both postures; a hole; a piece ending inside a frame that is then overwritten; an overrun while a piece is read; a rest read while the file grows. Shown failing by moving the position before the write, and by leaving out the check after the read.
2. **Every `--record` run uses it.** The guardian's ring, a rest after every end, whole and short logs with `--keep`'s refusal, the empty log, `Unsent` by place, and `DumpRecorder`'s ordinary dump; section 1's list goes. 320 added, 1,520 removed. Process tests: Core, a reader and the guardian each killed while recording, and a clean end after an overrun. Shown failing by not saving the rest. Three lines of ADR 0009 are rewritten: the trace while recording, the segment thread, and the option of a ring with a second copy on disk, which it rejected because every input is written twice. So is the roadmap's item that a writer waits for room. A new format version; no recording is kept, so no converter.
3. **A recording that begins mid-run.** The fresh checkpoint, the item from before the start, where a log begins, and a process named as not recorded. 140 added. The test uses the logs of Core and the listener in the dump that `verbatim-guardian/tests/guardian/traces.rs` makes of a real run as it runs. It writes their lines again through a recorder, starting to copy before each line in turn. Shown failing without the second checkpoint.
4. **The guardian's pipe and its states.** 250 added, with the dead Core's pipe read to its end. Process tests: Core killed during a start, during a stop, and just after writing `StopRecording`.
5. **The sound tap given to a running audio thread and taken back.** 100 added. The audio thread takes and gives back its tap through a one-place ring each way, woken by the mixer's `Waker`, since an idle one waits for ever, and the delivery thread drops it. The shell allocates the tap's rings when a device format is known, else they are allocated in `opened`, as today. A tap ends when its writer thread has closed the file.
6. **Core's states, the readers' two messages, the control requests and the speech.** 240 added. Process tests, and one end-to-end scenario that starts, stops and replays. Shown failing by not telling a reader that was starting.

The replay's simplification lands before step 3, which relies on each log being judged alone. The six scenarios come after all of it.

## Decided by Dickson, 2026-12-22

- **Lines are written only to the ring, and a background thread in the same process copies it to files.** The parent process saves the uncopied rest of the ring after a crash.
- **The names.** The messages are `StartRecording` and `StopRecording` on every pipe, and the guardian's answers `RecordingStarted` and `RecordingStopped`.
- **A recording begins at the request, not at an older checkpoint.** The messages that start it come just before, so they are not in it. The request to stop is.
- **Core and the guardian get a private pipe**, carrying the two requests and one answer to each. Core names a folder the guardian writes into, which any program of the same user can already do with `--record-folder`.
- **Core sends readers the two messages, with no answer**, and the control protocol says that the start is answered once Core records and every running reader has been told.
- **About the last second may be lost** when a process dies with nobody left to save its ring.
- **Recording can never stall Core, speech or anything on the hot path**, so no writer waits for room. This replaces, for recordings, the rule of 2026-12-19 that a writer waits. A recording still never holds a gap: it ends visibly instead.
- **`DumpRecorder` always makes an ordinary dump** and answers with its folder, during a recording too.
- **The answer to a stop lists the logs that are short, not recorded or cannot be replayed**, each with its reason, in one more field of `RecordingStopped`.
