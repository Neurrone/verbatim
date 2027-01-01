# Copying the ring to files

How a recording gets from a process's memory into files, and how one starts and stops while Verbatim runs. [Recording and replay](recording.md) says what is recorded and how it replays; the decisions, with the options weighed, are in [ADR 0009](../../reference/adr/0009-recording-and-replay.md). The code is `verbatim_recording::copying`, `verbatim_recording::load::load_frames`, `verbatim_process_record::recording::copier`, `verbatim_core_shell_logic::recording` and `crates/verbatim-guardian/src/recording.rs`.

Every process writes its lines only to its ring, by the same code, recording or not. While it records, one background thread appends the ring's bytes to a file. **No writer waits for that thread, wakes it or shares a lock with it**, so neither it nor a stuck disk can delay a key, an event or speech (Dickson, 2026-12-22). Where the ring overwrites what was not yet copied, the recording ends in that process, and says so.

Terms used here:

- **Ring**: 64 MiB of shared memory per process, holding its newest lines. Its parent made it and can read it after the process dies. The guardian's is 1 MiB of its own memory.
- **Frame**: one entry in the ring, a line or a large text. Frames are numbered without gaps, and each says how long it is.
- **Start region**: the first lines of a process, kept apart in the ring and never overwritten.
- **Copier**: the background thread. It exists only while its process records.
- **Look**: one round of the copier, which copies up to the newest frame there was as the look began.
- **Rest**: the ring's bytes from the file's end to the newest frame, saved by the process's parent.
- **Checkpoint**: a process's saved state in its log, from which a replay can start ([the ring, checkpoints and dumps](dumps.md)). It is written only at a quiet turn, when no job is under way.

## The files

The recording's folder holds a folder `logs`, with `<log>.frames` for each process, `<log>.rest` where a parent saved one after the process ended, and `<log>.stop` where one was saved at a stop, while the process ran on. A log ends at its `.stop`, whatever its file or a later `.rest` holds. The guardian saves its own last, so `guardian.stop` tells `--finalize` that it may seal while Verbatim runs.

- **A frames file** begins with a mark, the start region's size, the ring's place it was copied from and the start region, all in one write, then holds the ring's bytes in order. A piece may end inside a frame.
- **A rest** is saved by one function, on the parent's dump thread. It begins 1 MiB before the file's end, since a file's length can run ahead of its data, and reads the ring with the copier's checked read. It is written even when empty, because its end says where the ring ended, and gets its name only once whole. Its part is made before the ring is read, which tells the recording process, which [reads the files as they grow](recording.md#following-the-logs), to read no further.
- **Each file has one writer at a time.** A frames file is its process's copier's while the process runs, and its parent's once it has ended, or once the guardian has given up waiting for a Core that a stuck disk holds: none of that Core's code runs again, and at most the one write it was stuck in may still land. So the guardian, saving the rest of a dead Core whose copier had not made its file, or not written its start, makes that file of all the ring holds. It makes no such file where the ring no longer holds its first frame, since what is left may begin inside one. In a recording begun in mid-run, that log begins at Core's first line, before the recording did, which the loader accepts.
- **The loader** lays the rest over the file and reads forward by each frame's length. A torn last frame is dropped. A gap between file and rest, a malformed frame, a number that does not follow the last, or a `gap` line ends the log there.
- **A log is whole** only if its frames run unbroken, by the ring's own numbers, to a quit's `stopped` line or to the end its rest gives. A file's length proves nothing.

**Loading a log that begins or ends in mid-run.** Processes begin and end recording at slightly different moments, so the loader of a sealed recording accepts exactly these irregularities, and refuses the recording for any other:

- The database's table `lacks` says where a log begins: the first line it lacks and how many. It is written out, not worked out, since a row that went missing would look like lines never copied.
- A message received but never sent is accepted where its place on the pipe is above the last one in a sender's log that was cut, or in Core's that ended at a stop; where it went from a reader to Core before the reader's log began; and where the sender has no log at all, which is named as not recorded.
- A log with no `end`, or whose process ended with code 0 without a `stopped`, `cut` or `gap` line, is refused, since a missing `stopped` would otherwise be a guess.

What this cannot catch is a `send` lost at the very end of a cut log, or between a reader's start and the first place its log holds.

## The copier

- **It looks every 100 ms**, counted from the end of its last look. That is what a crash loses with nobody left to save the ring. A writer never wakes it, since a wake took up to 12.4 ms on the writer's thread, so its ten wakes a second while recording are an exception to the rule on timed wakes (Dickson, 2026-12-22).
- **It runs at normal priority.** The threads that take keys and events, and Core's, run above it, so it takes no processor from them; below normal, a busy machine would starve it until the ring fills.
- **A checked read.** It reads at most 1 MiB, then loads how far writers have reserved. Only what cannot have been overwritten meanwhile is written to the file. The memory orders are in `crates/verbatim-recording/src/writing/ring/words.rs`.
- **It ends** at an overrun, or when its file cannot be made or written, with the reason. The missing bytes never come back, so no writer has to say anything, and the loader finds the break in the frames' numbers.
- **If its thread cannot start**, the process runs on, and the stop's answer names it as not recorded.
- **What it logs is a warning or below**, because an error in Core posts an item, whose line takes the recorder's lock.

**When Core's own copying ends early**, Core finds it between two turns by a few loads, even while the copier is stuck in a write. A line lost in Core counts too: the keyboard hook's and the audio thread's records go through rings of their own, which can overflow. Core then says "Recording stopped" and stops the whole recording as a request would. An idle Core does so at its next turn. A reader's copying that ends early is only logged, and the stop's answer names its log.

**What a writer can still wait for**, recording or not: another writer that holds the recorder's lock for one line, and a page of the ring that Windows paged out. What a recording adds on a hot thread is a start's checkpoints, usually one, and in Core the look above, which takes no lock.

**How much the ring holds** (release builds, 2026-12-22). An arrow key held in File Explorer with the disk stopped for 10 s leaves about 30 of the 64 MiB uncopied. A flood, such as a page changing 300 controls as fast as Edge allows, leaves less than 8 MiB uncopied on a disk that answers. A flood with the disk stopped fills a ring in 2.5 to 3.5 s and ends the recording. [The performance page](../../reference/performance/core.md) has what a line and the copier cost.

## Starting

Core asks the guardian, which makes the folder and starts the recording process. Once that is ready, Core begins its own copying, then its sound file if the video runs, then tells each reader, and answers the client. Core reads where its copying begins before it tells any reader, and the loader relies on that order.

- **Copying begins at the newest frame.** The process posts itself an item behind all that waits, and taking it makes a checkpoint due, which an idle process writes at once. The log is recorded in full before that, but replays only from there; a stop that comes sooner says so.
- **An item from before the start** that is taken after the checkpoint would have no content in the recording. So a take of an item older than the file's first line makes one more checkpoint due.
- **A thread's turn that began before the start** is no place to start a replay, by the rules of [a thread's spans](replay.md#spans).
- **A reader that was starting** as the recording began or ended is told once it reports in, since Core compares what it was launched with against now.
- **A file that cannot be made** is found after the start was answered, since the copier's own thread makes it. The process runs on, named as not recorded at the stop.

## Stopping

1. Core's dump thread has Core's copier look once more, for at most 1 second (`COPIED_WITHIN`), so that Core's file is there however soon the stop comes after the start. It then saves Core's own rest, then every live reader's. A reader stopped before its copier made its file has no log, and the answer names it. Core's sound file, where the recording has a video, is closed meanwhile by its own writer.
2. When each rest is written or has failed and the sound file is closed, Core says "Saving recording", tells each reader to stop, and sends the guardian `StopRecording`. Core's own thread waits for none of it.
3. The guardian's dump thread saves the guardian's rest, its copier having looked once more, then signals the recording process, which joins the video and seals. Core answers the client and says what came of it.

A stop always ends the recording. A rest that cannot be saved holds nothing up: its log is cut where its file ends, and the answer names it. A stuck disk delays the answer and nothing else. A reader's copier may append past its rest, which is no part of the log; one that hung goes on writing to a deleted file, which fails nothing.

**A Core that ends during a stop** does not leave the next one recording (Dickson, 2026-12-22). The guardian acts on Core's `StopRecording` where it read one, and otherwise looks for `core-….stop` once the generation is gone, before it starts the next Core. That look has 1 second (`STOP_LOOK_LIMIT`), since speech waits for it. A Core that ended before its own rest was whole had stopped nothing, and the recording goes on.

### What the user hears

- **At a stop that was asked for**: "Saving recording", then "Recording saved", "Recording saved, but part of it is missing" or "Recording could not be saved". A log that holds all its process wrote, but nowhere to start a replay, is named to the client and is no missing part: the guardian's answer tells the two apart (`Named`, Claude, 2026-12-23).
- **At an early end**: "Recording stopped" at once, then what came of it.
- **At the user's exit**, by the menu or the control request `Quit`, during a recording that was asked for: Core stops it as a request would, with the same words, goes on reading what the user does, and quits once the last of them was spoken, or cut short by a key as any speech may be. After 10 seconds it says "The recording is still being saved" and quits, and the recording process, which outlives it, finishes. A second exit quits at once. An exit while a client's stop is under way waits for that stop (Dickson, 2026-12-23).
- **At any other quit**, nothing, and nothing waits: during a recording Verbatim was launched to make, whose quit is part of what it records; while a recording is still starting, which is withdrawn; and at a replacement by a new Verbatim, a close that Windows asks for, a crash and Windows' shutdown. A folder that holds `recording.sqlite` is saved.

The words themselves get 10 seconds too, so that speech that never ends cannot hold the quit. Both waits are one timer of Core's reducer, asked for by its shell. A Core that crashes meanwhile ends the recording as at any stop, and is started again though the user asked to exit.

A Core started again after a crash takes the recording that goes on for one it was launched to make.

## Ends, crashes and hangs

After any end of a child, clean or not, its parent saves its rest: Core a reader's, the guardian Core's.

- **A reader waits for its copier as it ends**, at most 1 second (`COPIED_WITHIN`) and only while it records, once its work is over and its last line written, since nobody is left to save the ring of a crashed Core's reader. So a recording in which Core crashed replays as a whole (Dickson, 2026-12-21 and 2026-12-22).
- **A reader killed or crashed whose Core died before it saved its rest** loses about 100 ms of lines, and its log is short.
- **At a quit**, Core saves each reader's rest within the 2 seconds it already has (`EXIT_LIMIT`). The guardian saves Core's and its own, which its copier, still running, first looks once more for, for at most half a second (`COPIED_WITHIN`), so that its file is there however soon it leaves, unless the disk holds the copier for longer. It waits at most 1 second for them, which can delay only a launch that replaces a running Verbatim.
- **The guardian's death** ends every process, and Windows' shutdown is the same. Each log loses about 100 ms, and the recording process seals the rest.
- **The recording process's death** leaves the copying going on, and `--finalize` works afterwards, whatever the process had already saved into its database's part.
- **A panicking copier** ends its process, or in the guardian its own thread, by the rules of [containment](containment.md); the parent saves the rest.

**A stuck disk delays speech after a crash**, which Dickson accepted (2026-12-22). Windows ends a process only once its pending I/O is done or cancelled ([`TerminateProcess`](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-terminateprocess)), and a write waiting for a disk may be neither. When Core is stuck, the next one starts after about 6 s: 2 to exit after its crash, 2 once ended, and 2 once its job is ended. When only a reader is stuck and Core has crashed, it is 23 s: the 21 its generation has to end (`SHUTDOWN_LIMIT`), and 2 once that is ended. If Core lives, only that reader is late, by about as long.

## The messages

- **A client and Core**: `StartRecording` and `StopRecording` of [the control protocol](../../reference/control-protocol.md).
- **Core and the guardian**, on a private pipe made for each Core (`verbatim_protocol::peer::recording`): the same two requests, each with one answer, `RecordingStarted` or `RecordingStopped`. Core sends none before the last is answered. A closed end is an answer too, so Core never waits for ever. A start not yet answered is withdrawn with the Core that asked for it. A stop that gets no answer leaves the guardian recording and Core off, and the client is told that quitting or restarting Verbatim seals the folder.
- **Core and each reader**, on their existing pipe: the same two messages, with no answer. At a stop, Core reads the ring itself.

Core names a folder that the guardian writes into, which any program of the same user can already do with `--record-folder`.

## The states

**Core's** are one value: off, starting, on, which says whether Core was launched to make it or was asked, stopping, and quitting, where the last words are being said. Stopping has two stages: saving, which waits for every rest to be written and the sound file to be closed, and sealing, which waits for the guardian's answer and holds what the sound file lacks. Stopping also holds what follows it: nothing, a client's answer, or the quit. Whether its sound is recorded is kept only by the sound's tap. A client's request is answered once, by its responder, whose drop answers.

**The guardian's** are off, preparing and on. Preparing and on hold the same one value: the folder, level, recording process and copier. The recording process's record says when it is due to be ready, counted from when it exists. Preparing holds also who asked; a launch's `--record` is the same preparing.

- *A start*: off, it is prepared, or refused with why; preparing or on, it is refused.
- *The recording process ends, or is not ready in time*: preparing, a request is refused and the process ended, while a launch goes on; on, the processes record on, and `--finalize` seals.
- *A stop*: on, the guardian's rest is saved and the sealing handed over, then off. With none running, the answer says so.
- *Core ends*: preparing, its request is withdrawn; on, a stop it had begun is finished, or else the next Core records.

**Sealing is no state.** A thread made for one stop waits for the recording process, reads its account and answers (Dickson, 2026-12-22). So the guardian is off as soon as a stop is handed over, and can take a new start while an old recording seals: the two share no folder, process or copier.

## Limits

- **A Core that crashed cannot say what its sound file lacks.** The recording process names one that is missing. One that ended early or lost blocks, because its disk failed or fell behind, is said only in that Core's log file.
- **A Core that ended before its copier had begun its file has no log if its ring had gone round**, as it may have where it ran for long before the recording was asked for. The recording names it.
- **A reader killed or crashed before its copier had written its file's start has no log**, and the recording names it. Core makes no such file, as the guardian does for Core: in a recording begun in mid-run that log could begin before Core's and hold messages that no log sent, and one rule serves both kinds of recording. One that ended before its file was made is known from Core's log alone, by its launch's answer, or, where it was launched before the recording began, by Core's telling it to record, which Core does only once it has taken that answer. So one ended before then, as by a quit while it was being launched, is not named.
- **A reader's `send` lost** at the two places named under "The files" is not noticed.
- **A machine crash** loses what Windows had not yet put on the disk.
