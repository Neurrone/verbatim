# The ring, checkpoints and dumps

A bug met in real use should replay as a recorded one does, though nobody had turned recording on. So every process that decides or reads always writes its lines, the same lines as a [recording's](recording.md), into a ring in memory. When a process crashes or hangs, or on request, its parent copies the rings into a dump. A ring holds only the newest lines, so each process also writes its state into it now and then, and a dump replays from there.

[Copying the ring to files](copying-the-ring.md) has how a ring becomes a recording. The options weighed are in [ADR 0009](../../reference/adr/0009-recording-and-replay.md) for the ring, the checkpoints and the replay, and in [ADR 0010](../../reference/adr/0010-the-guardian.md) for who saves a crashed process.

Terms used here:

- **Ring**: one process's newest lines, in a section of shared memory its parent made.
- **Window**: the lines a copied ring still holds.
- **Part**: the saved state of one thread, written by that thread as one `checkpoint` line.
- **Checkpoint**: one root part, a process's main state, and the parts it names. It is whole when every part it names is in the window.
- **Quiet turn**: a moment between two steps of a reducer when no job is under way.
- **Turn**: a thread's lines from the one that begins its work to the next such line.
- **Start point**: where the replay of a thread begins.
- **Dump**: everything one parent saved at one moment: a minidump, copies of rings, or both.
- **Traced run**: a run that is not being recorded. Its processes write their rings and copy none of them.

## The ring

Core and each reader have one ring of 64 MiB (`RING_BYTES`). There is one for each process, not each thread, since the replay needs a process's lines in one order. The guardian has one only in a recorded run, since nothing outlives it to read it, and the synthesizer host records nothing.

The parent makes the section, unnamed, and the child inherits its handle: the guardian for Core, Core's shell for each reader. So the ring outlives the process that wrote it, and a dying process writes nothing. A child whose section cannot be made or mapped runs neither traced nor recorded, with a warning.

The layout and the memory ordering are in `verbatim_recording::ring` and `ring::words`. What a reader of a dump relies on:

- **The start region**, what a process writes first, is never overwritten, so every dump says which build made it.
- **A writer never waits for a reader of the ring**, wakes nothing and makes no system call: it overwrites the oldest bytes.
- **No loss is silent.** Frames are numbered without gaps, so the loader counts the lines overwritten below the window and drops a frame torn by a death.
- **The keyboard hook's records** wait in a small ring of the hook's own, which Core's shell drains before Core takes each item the hook posted, and before it asks for a dump. So every key Core took is in Core's window before its take.
- **A small ring for tests**: a debug build's parent reads `VERBATIM_TEST_RING_BYTES`, so that a test can make a ring wrap.

## Checkpoints

A replay needs the state its first line met. Core's and the readers' state is therefore saved into the ring as they run.

**The live shell decides when**, never the reducer, so the replay has no checkpoint decision to repeat. The recorder counts the bytes its ring took since the last root part. At half a ring, the shell writes a root part at the next quiet turn. The other half is the margin for the wait until that turn. An attempt that fails is logged once and tried again half a ring later: a retry at every turn would be woken by the error's own sound.

**Each thread writes its own part**, since only it can read its state:

- **Core**: the root part, on Core's thread, then speech's part, which speech's thread writes at a word posted behind the root part.
- **A reader**: the root part, on its main thread, then a part of each worker that holds its lease and one of the registration thread. The shell posts each of them a `Checkpoint` item behind all it sent before, so a part is written between two jobs. The item writes no line of its own.

Checkpoints are written in recorded runs too, so one format serves both, and a recording that begins in mid-run replays from its first checkpoint.

### The quiet turn

A paused job is a Rust future, which cannot be saved. So Core is saved only when no job runs, waits or is paused, and no request is out that a running job, a call or a control request waits for. `Core::save` takes a `Quiet` token that only the reducer makes, after checking this, so saving with a job under way does not compile. The check itself runs at run time and is one exhaustive match on who owns a request, so a new kind of owner must be classed there. A reader's crew gives its own token only when no worker's post holds a job. A worker abandoned in a call that never returns holds no post, so it neither delays a checkpoint nor has a part.

### What is saved

Core's state is one value, `Core`, and its records derive their saved form, so a new record costs one derive and cannot be forgotten. What is not plain data is handled in one place, `machinery/saved.rs`: the tokens whose drop answers a request, shared references, a pressed key's command. A reader's forms are in `verbatim_reading::saved`, and its root's, written only while it is quiet, in `verbatim_reader_process::quiet`. Objects are saved as their recording ids.

Beside a reducer's own state, a part holds what the replay could otherwise rebuild only from lines before the checkpoint:

- Core's root part: each child the shell holds, with its log and the place its pipe has reached, whether Core records, the ignored processes, what Core's words are rendered with, the generation of the hook's key table (`verbatim_core_shell_logic::checkpoint`), and the process's threads.
- A reader's root part: its pipe's places, its rules (an outpost's come with its program), the listener's probes of the last half second, the listener's desktop hooks and the process's threads.
- A worker's part: its arena and its call caches, among them the windows whose providers run no remote program. A worker restored without them would make other calls than the live one did.
- The registration thread's part: each live registration, from which the replay knows where a later callback goes.

No cache of Core's is dropped at a checkpoint: a dropped one either changes speech or has to be dropped live too.

### The hook has no part

Core's `take` of a key holds the whole `HookedKey`, the hook's decision and all it was made from. So after a checkpoint the replay gives Core each key from Core's own line and needs no state of the hook's. From Core's start, where the hook's state is known, the replay decides each key again and compares it with that line. A replay from a later checkpoint does not check the hook's decisions.

### Start points and the one rule

- **A thread with a part** starts at its part's line.
- **Core's process** starts at Core's root part. **A reader's process** starts at the last line of its checkpoint's parts. Every thread with no part starts there, such as those that read pipes or run callbacks, so that no callback runs before the registrations are restored.
- **A worker with no part** that the root starts after its root part, which its number tells, starts at its thread's first line. Any other was abandoned before the root part and is never run again.

**The one rule: the replay runs again exactly the turns that begin after their thread's start point**, but the hook's, which run only from Core's start. A hand-off has two lines, the sender's `send` and its take, where the receiving reducer consumes it. The take decides:

- Taken before the receiver's start point: not delivered, since the receiver's saved state holds it.
- Taken after it: made by the replayed sender where the sender's turn is run again, and otherwise delivered from its recorded content.

So nothing is given twice or left out. The rule goes by the take and not by the receipt, because Core's pipe thread writes a message's `receive` before Core takes it, and a message still waiting in Core's inbox is not a job, so a checkpoint may fall between the two. A reader's main thread reads its own pipe, so there the receipt is the take.

A receiver takes what its own log says it took: the replayed sender's version where there is one, else the recorded content (Dickson, 2026-12-22). A sender whose turn was run and that did not make the hand-off is a miss. Where the sender is not in the dump, or its turn began before its start point, nothing is listed.

Where each hand-off's sender starts:

- **A message between Core and a reader**: at the sending thread's start point.
- **A key**: run again only from Core's start, else read from Core's take.
- **Speech's progress to Core**: sent before speech's part, from the recording; after it, from the speech reducer, which runs again.
- **A child's exit, a launch, a stop, a control request**: at Core's start point.
- **A job to a worker, and a registration item**: at the reader's root part. Their results: at the part of the thread that sends them.
- **A worker abandoned before the root part**: never, so its late completion is read from the recording.
- **A callback's event**: at the reader's process's start point.

Three sequences show the rule:

- **A message waiting in Core's inbox.** An outpost sends M at 10.000 s, Core's pipe thread writes its `receive` at 10.001, Core writes its root part at 10.0015 and takes M at 10.002. The take comes after Core's start point, so M is delivered, made by the outpost again or read from its `receive`, and Core takes it once.
- **A callback around a reader's checkpoint.** It begins at 20.000 s, the root part comes at 20.001, the registrations' at 20.0012, and the callback sends its event at 20.002. Its turn began before the start point and is not run again, so its event is delivered from the recording.
- **A reader of a hung application.** Worker W is abandoned at 30 s and its call never returns. The root is quiet at 40 s, since W holds no post, and writes a checkpoint with no part for W. A dump of that reader replays from 40 s.

### Content before a start point

A hand-off that is not made again may be read from a line before the start point. The loader therefore keeps every line of the window, and a root part is usable only if all its checkpoint's parts are there, every take after it names a line the window holds, and every blob named after it is in the window. `usable` (`verbatim_recording::load::start`) is the one judge of this, for the loader and the checks alike. The loader starts at the newest usable one.

## Dumps

Core's shell writes dumps of the readers and those asked for, and the guardian writes Core's. The parent copies because the ring outlives its writer.

- **Asked for**, by the control request `DumpRecorder`: the rings of Core and every live reader. The answer names the dump's folder.
- **At a reader's end**: its minidump, if it has one, with its ring, Core's and every live reader's.
- **At Core's end**: Core's minidump, if it has one, and Core's ring alone. The guardian does not read the living readers' rings.

In a recorded run, an end leaves only the minidump, in the recording's folder, since the recording holds the rest ([Extra files](recording.md)). A dump asked for is the same as in any run.

A panic caught in a reader's worker ends no process and makes no dump.

### Which ends are dumped

- **A reader's**: an end that shows a defect, one Core made because the reader hung or its exit could not be waited for, or one before which a snapshot was asked for, whatever its exit code says. A reader that Core merely has no use for is healthy, so it is ended with a second exit code, `UNWANTED_BY_CORE`, and leaves nothing.
- **Core's**: a crash, a hang, and any exit but an ordinary stop or a failed start, so a panic during a quit is kept. A Core ended for the launch that replaces it leaves its minidump alone, and only if it had already crashed.

The name's reason says how the process ended. `crashed-then-ended` is one that crashed and that Core then ended, or that ended cleanly by another thread meanwhile; `hung-then-ended` one that exited by itself while its hang was being saved.

### The crash link

A minidump needs the crashed process to stay until it is saved. Each child therefore shares a crash link with its parent: a page, an event `asked`, an event `taken` and a handle on which it can only wait for its parent. One implementation, `verbatim_process_record::crash`, serves the guardian with Core and Core with its readers.

1. The child's exception filter, or its panic hook where a panic ends the process, writes what happened in the page and sets `asked`.
2. The parent snapshots the process and sets `taken`. The minidump is written later, from the snapshot.
3. The child ends itself, at `taken`, at its parent's end or after 2 seconds, whichever comes first. So a dead Core's readers do not hold up the next Core.

The guardian answers from its own loop, which has no other urgent work. In Core the answer runs on Windows' thread pool, since a snapshot takes milliseconds: Core's thread decides speech, the dump thread may be copying rings for long, and the I/O thread reads every reader's messages. Core's thread neither waits for a snapshot nor frees one, by the types of `verbatim_process::watch` and of `Coming`, in `verbatim_process_record::crash`.

**A hung reader** never asks, so Core sets `asked` itself. A short-lived thread, the ender, then ends the reader within `SNAPSHOT_LIMIT`, 500 ms, whether or not the snapshot came, since otherwise the old reader would run beside its replacement. An ender also ends a reader that asked and is still there 2 seconds after its snapshot.

A reader's crash is saved even where it was already closing, or where Core's thread is stuck. Core learns of it only by the reader's exit, as of any other, so a replay needs nothing more.

### The dump thread

Core and the guardian each have one thread that writes dumps, one at a time, since Microsoft documents the functions that write a minidump as single-threaded and two children can crash together. It runs at normal priority, since whoever asks for a dump, stops a recording or quits while one runs waits for it, and below normal a busy machine holds it for seconds; and at the waiting thread's own once the process's exit waits for it, within Core's exit bound or 30 seconds for the guardian. A dump holds up later dumps and nothing else. It may still overlap the backtrace that a panic on another thread captures, which uses the same functions: accepted, since any panic in Core ends it anyway. It is not flushed to the disk: it survives the end of any process, and only a crash of Windows can lose it.

### What a dump holds

- **Its name** is `<writer>-<UTC time>-<pid>-<n>-<reason>`, `trace-` for Core's dumps and `core-` for the guardian's. The minidump, the folder of rings and the panicking inputs share it.
- **Its folder** holds each process's ring as it was copied, and `dump.json`, which says what the writer observed of each copy.
- **Each writer keeps its 2 newest dumps** (`KEPT`), of any size, and deletes a dump's files together.
- **Everything is written as a part and renamed once whole.** If the minidump cannot be written, the rings still are, and the reverse.

The rings are copied one after another while their processes run. So a later copy may hold a message whose sender's earlier copy lacks it. Each log ends at its own copy's end (Dickson, 2026-12-22), and the receiver's log has the message.

### The panicking input

What a thread was working on when it panicked is saved, so that a panic caught in a worker can be reproduced long after the ring has overwritten it. As a `panic` line is written, the ring copies the thread's last input line into one of 8 slots of 64 KiB. The next dump writes each as a file beside its folder, or says in `dump.json` why it could not. A dump does not empty the slots, since a parent never writes into a child's section, so a later dump may repeat them. For a worker the input is its job; a poisonous value in an answer it then read is only in the window.

### Security

- **A dump may hold what the user typed or read**, in the rings, the panicking inputs and the stacks of a minidump. Dickson accepted it.
- **A child writes its own ring and its own page**, so its parent parses both strictly: a page into a valid crash record or none, a panic slot within its bounds, and a ring only offline, by the loader, which stops at the first frame that does not fit.
- **What a taken-over reader can do with its crash link** is to get one snapshot in its life, after which it is ended. Core judges that it asked by its own wait, which was met or was not, so resetting the event takes nothing back.
- **The readers' job allows breakaway**, without which Windows refuses the snapshot. [The security model](https://github.com/Neurrone/verbatim/blob/main/docs/design/security-model.md), "Sandboxing each process", has what it gives a reader and why it was accepted.
- **No sandboxed host has a crash link yet.** Its job may allow breakaway only if child processes are refused as it is created (`crates/verbatim-process/src/watch_host_tests.rs`). Who may write a dump that holds its memory is open, in [the extension host's phase](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/extension-host.md).

## Replaying a dump

`cargo xtask scenario replay <dump folder>` replays a dump by the code that [replays a recording](replay.md).

- **Core** starts at its beginning if its ring never wrapped, else at its oldest usable root part. **A reader** whose ring wrapped starts at its newest, or with `--checks` at its oldest.
- **A reader that cannot be replayed**, because its ring was not copied, does not load, or holds no usable checkpoint, is named and is a miss. The rest still replays, with that reader's messages taken from Core's log. Only Core's own ring being unusable refuses the dump. A reader that Core took nothing from, or that ended before the dump, is named and fails nothing.
- **What it must say** is what Core's log says it said in the turns that are run.

With `--checks` two checks run (`verbatim_scenario_replay::checks`): every quiet turn's saved form is restored and must go on as if it had not been, and a replay from each later checkpoint must say what the one from the base said. Tests run them over real dumps, and break the one rule on purpose to show that they notice. The end-to-end scenario `trace_dump` dumps a live run on small rings and replays it. A run of any other scenario fails if it leaves a dump nobody asked for ([the end-to-end suite](e2e.md)).

A dump that shows a bug becomes a test only when it is committed with the fix.

## Cost

[The performance page](../../reference/performance/core.md) has the figures: what a line costs, how fast a ring fills, and how long a snapshot takes. In memory, each traced process commits 64 MiB, which it uses as its ring fills, so Verbatim with ten outposts holds about 768 MiB. Until a child crashes or hangs, its crash link costs it one page of memory and a few handles, and no thread or wake-up.

## Decisions

Dickson's rulings:

- The trace is on by default in Core and every reader, to be looked at again once floods in a terminal can be measured, and a ring is 64 MiB, to be refined in real use. (2026-12-20)
- A dump replays from real use, so from an arbitrary point: Core and the readers write checkpoints. (2026-12-20)
- The keyboard hook's state has no checkpoint. (2026-12-20)
- The guardian copies only Core's ring at Core's death. (2026-12-20)
- A dump becomes a test only when an agent commits it as part of a fix, never by itself. (2026-12-20)
- Every input that crosses a process or a thread is recorded where it is read. (2026-12-20)
- Core and the guardian may read a ring's frames where that is simpler, parsed strictly. (2026-12-20)
- The panicking input is saved beside the dump, though it may hold the user's text (2026-12-15), and is written with the dump (2026-12-20).
- The ring's lock-free reads and its panic slots are the one exception to the rule against hand-written concurrency. (2026-12-20)
- A dump asked for is written on the one dump thread in Core's process (2026-12-21), is an ordinary dump whether or not Verbatim records, and is answered with its folder (2026-12-22).
- Each writer keeps its 2 newest dumps, of any size. All that is saved at one moment counts once, and a recorded run's minidumps are not counted. (2026-12-21)
- Core saves the call stacks of a reader that crashed or that it ended as hung, by the guardian's code. (2026-12-21)

## Limits

- **A process with no whole checkpoint in its window**, as after a flood with no quiet turn for half a ring, is not replayed from the dump.
- **The hook's records after Core's last take** are lost when Core crashes, fails fast, hangs or panics on another thread. Core's replay is whole up to its death, since it took none of those keys.
- **At Core's death the readers' windows are lost**, and so is a reader's dump still being written then or at Core's exit bound.
- **Core's failed writes to a reader are not in its log.** The replay needs none: Core writes the `send` line either way and learns of a reader's end from its pipe.
- **A panic writes no `panic` line and fills no slot** in two cases: on the keyboard hook's thread while another thread holds the recorder's lock, since the hook never waits, and on a thread that holds that lock itself. Every other thread waits for the lock and writes it.
- **A panic's input** is kept only for the newest 8 panics of a process, each up to 64 KiB.
- **A blob longer than the ring** stops the process's recording.
- **There is no minidump** of a fast fail, which runs no filter, of a crash before the child has taken its link or in a reader whose link could not be made, of a reader's whose snapshot takes over 500 ms to come, or of a panic that no catch meets on the keyboard hook's thread, which never waits. A panic caught in a reader leaves its backtrace but no native stacks.
- **A write that never returns** stops every later dump of that process.
- **Two copies of one Verbatim in two Windows sessions** share a dumps folder, and one's pruning can delete what the other is writing.
