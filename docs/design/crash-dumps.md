# A crashed child's call stacks

When a process Core started crashes natively, Core saves a minidump of it beside its trace, as the guardian does for Core. The child is a reader today and an extension host later; nothing here assumes which. "Steps" says how it is divided; all of it is built. "Measured" means the program in "Measurements".

**Speech:** no words change in any sequence. After a crash the replacement starts later by the snapshot, about 3 ms. No NVDA behaviour is ported.

## Decisions (Dickson, 2026-12-21)

- Core saves a crashed child's call stacks, not the guardian, and the guardian and Core run one implementation of it, so there are not two to keep right.
- The work runs on the threads of "Threads": a snapshot on Windows' thread pool, the end of a hung child on a short-lived thread, and every dump on one thread.
- The readers' job allows breakaway, which a snapshot needs ("Security").
- A hung reader Core ends leaves its call stacks too, not only a crashed one.
- Crash dumps and requested dumps share one count, of 2. A dump is everything saved at one moment, Core's and all its readers' files together, so it counts once.
- In a recorded run a crash's minidump, a child's or Core's own, lies beside the recording's database, which lists it with its other extra files, and does not count towards the 2.
- This work lands before any recording is made.

## The model

1. Every child gets a **crash link**: one 4 KB section, an `asked` event, a `taken` event and a handle to its parent that can only be waited on. All are unnamed and made anew for each child, which takes them from `--crash section,asked,taken,parent`.
2. The child's exception filter, as now in Core, claims the record, writes it and sets `asked`. It then waits for `taken`, its parent's end or 2 seconds, whichever is first, and ends itself with the exception's code.
3. Core holds a **crash watch** for each child: one armed wait on `asked` on Windows' thread pool, the mechanism that already waits for the readers' exits (`ExitWait`, `Exiting::event`, `crates/verbatim-win32/src/process.rs`). **Its callback is the only place a snapshot is taken.** It sends the snapshot, or that there is none, to the watch's channel, then sets `taken`.
4. The child exits. Its exit reaches Core exactly as today, and Core's shell moves the watch to the dump thread with the trace's sections. That thread writes the `.dmp` and the trace under one name.
5. **To end a hung child,** Core's shell starts a short-lived thread, the **ender**: `asked` is set on Core's thread just before it starts, so that the child's exit always finds it set (Claude, 2026-12-21); the ender waits for `taken` for at most `SNAPSHOT_LIMIT`, 500 ms, then ends the child's job whatever came. The callback starts the same ender after the snapshot of a child that asked by itself, waiting up to 2 seconds for the child's exit instead. It does so for a hung child too, which may briefly have two enders: the second only sees the exit, since the first ends the child.

The I/O thread waits only on the pipes, and the exits are already waited for on the pool (`close_pipe`, `shell/children.rs`), so the pool is "the same means".

`PssCaptureSnapshot` with `PSS_CREATE_BREAKAWAY`, which `snapshot.rs` uses, fails with access denied where the process's job does not allow breakaway, so the readers' job (`JobEnd::Kept`, `launch.rs`) allows it ("Security").

## 1. Shared and different

Shared code moves from `verbatim_process::guardian` to `verbatim_process::crash`. "Parent" is the guardian or Core.

| Part | Now | After |
| --- | --- | --- |
| Crash record, its reasons and parse | `guardian/page.rs` | `crash/record.rs`, shared |
| Section and two events | inside `CoreLink` and Core's `Page` | `crash/link.rs`: `CrashLink`, shared. `CoreLink` holds one; its own page keeps only the busy stamp |
| Handing it over | in `--guardian`, seven values | `--crash`, four values, one writer and one parser for every child; `--guardian` keeps five |
| Filter, claim, wait, parking | `page.rs`, `crash` | `crash/child.rs`, shared. New for both: the wait also ends with the parent. Its messages say "the parent", still by `report_error!` |
| Snapshot | `guardian/snapshot.rs` | `crash/snapshot.rs`, shared |
| Answering: read the record, snapshot, set `taken` | the guardian's `snapshot_wanted` | `CrashLink::answer(process)`, shared; it returns what happened and each parent logs it: the guardian a defect, as now, Core `info` |
| The dump thread | `DumpWorker` in the guardian; a new thread for each dump in Core's shell | `crash/writer.rs`: one `DumpWriter`, shared |
| Writing one dump into the dumps folder, its name and its count | `run/dumps.rs` for `.dmp`; `recording/dump.rs` for folders | `recording/dump.rs` alone writes both, shared |
| A minidump's name in a recording's folder, and its parse | `CrashDump` (`crates/verbatim-recording/src/extra.rs`), used by the guardian | the same, used by Core too |

| Difference | Guardian and Core | Core and its children | Reason |
| --- | --- | --- | --- |
| What waits on `asked` | the guardian's one loop | the thread pool | the guardian's loop has no other urgent work; Core's thread decides speech and must not stop for milliseconds |
| Ending a child that asked and did not exit in `CRASH_EXIT_BOUND`, 2 seconds, now shared | the guardian's loop has the time | an ender | Core's thread learns nothing of a crash |
| The writer's finish at the parent's exit | waits at most 30 seconds (`DUMPS_LIMIT`) | waits until Core's exit deadline | the guardian holds up only the recording's seal, which a write that never returned would hold for good; one `finish(until)` serves both |
| When the dump is written | after the next Core has started | at the child's exit | the writer has its own thread, so the replacement does not wait for it |
| Sections beside it | Core's | the child's, Core's and every live child's | as now (`docs/design/trace.md`, "4. Dumps") |

## 2. Threads

| Work | Thread | Holds up |
| --- | --- | --- |
| Every snapshot | a pool callback in Core | nothing but the child |
| Ending a hung child, or one that asked and stays | the ender, a short-lived `MayBlock` thread | that child's end: about 3 ms, at most 500 |
| Writing dumps | one thread in Core, started at the first dump, below normal priority until Core's exit begins, then at Core's thread's own (Claude, 2026-12-22) | later dumps |

- **Not Core's thread:** a snapshot takes 2 to 10 ms, on the speech path. **Nor the dump thread:** it may be copying 64 MB for each process while a child waits. **Nor the I/O thread:** it would stop reading every reader's messages.
- **One dump thread, not one for each dump** (`DumpWriter`, `crates/verbatim-process/src/crash/writer.rs`): Microsoft documents DbgHelp's functions as single-threaded, and two children can crash together, so dumps never overlap each other. They can still overlap the backtrace a panic hook captures on another thread. In Core and the guardian that process is then ending; it is accepted. `DumpRecorder`'s answer travels with its dump. A dump that fails is logged and not tried again.
- A pool wait's call (`Told`, `crates/verbatim-win32/src/process.rs`) posts, or does bounded work that needs none of its owner's records.
- **Core's thread neither waits for a snapshot nor frees one, by the types** (Claude, 2026-12-21). A watch, or what is coming from it, can be dropped on any thread, as when a launch arrives as Core exits or a dump cannot be sent. Ending the pool's wait does not wait for its callback, which owns what it uses (`ExitWait`), and a snapshot on its way is not freed by its drop: one nobody takes stays until Core ends. Only `Coming::resolve`, on the dump thread, waits and frees.

## 3. Who owns what, and the order of the ends

- **The shared part, `Arc<Child>`,** holds the link and duplicates of the process and job handles. The watch, the callback and an ender each hold one. It holds no snapshot, so whoever drops it last only closes handles, which Core's thread may do.
- **The watch** is in the child's table entry: the pool wait, the channel's receiver and an `Arc<Child>`. `take_exit` moves it out before `settle` can drop the entry, and closes it (`CrashWatch::close`). Closing disarms the pool's wait, and Windows says whether the wait was already met. If it was not, no snapshot was or will be taken; if it was, what is coming goes to the dump thread.
- **That a snapshot was asked for** is a fact of that wait, in Core's own process. A child can reset the `asked` event, but it cannot take back a wait that was met, so Core never reads the event to learn it.
- **The pool's wait is closed by the last of its owner and its callback.** `SetThreadpoolWaitEx` tells truly whether a callback runs or will, but `CloseThreadpoolWait` cancels a callback that is queued and has not begun, though its documentation does not say so (measured; the test `a_wait_once_met_is_told_though_its_event_is_reset_and_it_has_ended` fails when a wait is closed at once; Claude, 2026-12-21).
- **The snapshot** goes from the callback through the channel to the dump thread, which writes and frees it. If the receiver has gone, the send gives it back and the callback frees it. Core's thread never holds one.
- **The dump thread waits at most `SNAPSHOT_LIMIT` for the channel.** A snapshot that has not come is given up: its callback frees it if it still comes, a defect is logged, and the trace is written alone. So one stuck snapshot costs one pool thread and no later dump.
- **The job is ended within 500 ms of `EndChild`, whether or not the snapshot returns.** The reducer's bound at a hung child becomes `SNAPSHOT_LIMIT + TERMINATED_BOUND`, so the ended process still has its whole 2 seconds before Core drops it. Without it, a slow snapshot would leave the old reader beside its replacement.
- **The child exits by itself during a hung child's snapshot,** with code 0 or any other: the entry may leave the table at once. The ender still holds its own handles, wakes at `taken`, and ends an empty job. The wait was met, so what is coming went to the dump thread, and the snapshot is written if it succeeded.
- **`unwaited`** (no exit wait could start, so Core ended the child at once): `settle` can remove that entry inside `Table::close`, before `Item::Unwaited` is taken, so its trace can be missed today. `close`'s closure gets `&mut` of the child and takes the watch and the ring out; `close_pipe` dumps from them, and `unwaited` only makes the input. No ender runs. The process may not have ended yet, so its section is not said to be over.
- **The replacement** starts at the exit, as now: later by the snapshot, median 2.6 ms and at most 3.3 for a 30 MB process.

### Why a child is ended

`Effect::EndChild` and the shell's own ends carry `EndWhy`: `Hung` (`ending_due`) or `Unwanted` (`launched` in `launches.rs`, for a child Core no longer holds, and `strayed`). An unwanted child is healthy: its job is ended at once, with no snapshot and no dump. A child whose exit cannot be waited for is ended as a hung one is, and dumped.

The reason travels in the exit code, so the table keeps no flag: `Unwanted` ends the job with a second code, `UNWANTED_BY_CORE`. `ChildEnd::parse` reads both as `EndedByCore`, because a new variant would change the control protocol (`OutpostEnded`, `crates/verbatim-control/src/protocol/pinned.rs`). The shell's dump rule reads the code. A child that crashed first keeps its own code and is dumped. If Core's end reaches it after its snapshot and before its own end, the code is Core's, and its crash record still names the dump ("Which exits are dumped").

### Which exits are dumped

An exit is dumped when its end is a defect, or Core ended it and it was not unwanted, or its snapshot was asked for. The name's reason is the end's, as now, with two exceptions. An end by Core of a child whose page holds a crash record is `crashed-then-ended`, since the crash came first (Claude, 2026-12-21). A clean end, which has no reason of its own, is `crashed-then-ended` if the page holds a record and `hung-then-ended` if not.

A fast fail's name says `fast-fail`. The rule is the same in a recorded run, for the minidump alone (`Dumping::child_ended`).

## 4. Sequences

- **A crash:** filter, `asked`, snapshot, `taken`, the child ends with `0xC0000005`, its pipe ends, Core closes it, its exit is read as `Crashed`, the files are written, the replacement starts. **With Core's thread stuck,** the pool still answers and the child ends; if the guardian ends Core, the snapshot goes with it and the child's dump is lost; Core's own is kept.
- **Core is dead:** its end begins every reader's teardown, where a native crash is likelier, so this is not rare. The filter's wait ends with Core's process and the child ends at once, so the next Core is not held up. The same code runs in Core, waiting on the guardian: it gains nothing there, since the guardian's end closes the job that kills Core, but it is one implementation.
- **Core is quitting:** the pool answers until Core ends. The exit and the dump are waited for within `EXIT_LIMIT`, 2 seconds, as now.
- **Two threads of one child crash:** the first claims, the second parks. One dump, naming the first. **Several children at once:** each has its own callback. Ten snapshots on ten threads finished in 6.8 ms, at most 10.9. The dumps folder keeps the 2 newest dumps; a recording keeps each.
- **A crash before Core has taken the child in:** the launch's thread arms the watch right after `CreateProcess`, before it posts `Launched`. `asked` is manual-reset, so one set earlier fires as the wait is armed.
- **A crash before the child has taken its link,** which it does straight after it parses its line: as today, with no minidump. **A malformed `--crash`, or a handle not open:** a reader warns and runs unlinked, as without one, since a lost dump is no reason to lose the reader. Core refuses to start, as now.
- **A crash during its clean shutdown:** the watch is still armed, so it is dumped, also when the main thread ends the process first with a clean code.
- **A child sets `asked` and does not crash or exit:** it is ended 2 seconds after its snapshot, as the guardian ends Core, and dumped as `ended-by-core`, or `crashed-then-ended` if it wrote a record. So no snapshot outlives that.
- **Core ends a hung child:** the ender, as above. The snapshot shows it at the shutdown limit, 21 seconds after its pipe closed until the product phase lowers that. A child with no link, or an ender that cannot start: Core's thread ends the job at once, as today.
- **A fast fail:** no filter runs, so the trace alone. Its name says `fast-fail`, by the guardian's rule, now shared.

## 5. Panics in a child

- **Caught** (a worker's job, a callback, a registration item, or the main thread before its clean end): no minidump. The child goes on, and a claim is once for each process, so one spent here would leave a later native crash parked with no dump. The `panic` line already holds the backtrace, and the panicking input is saved.
- **Not caught**, which ends the child at once: a minidump, by the same handshake Core's panics run, one call in the hook's `Ends` arm. It adds the other threads' stacks.

A process with no link goes on as now, so `Policy::Ends` in a synthesizer host or a test is unchanged.

## 6. The dump and the trace as one

**In the dumps folder:** two files, one name, one count: `trace-<time>-<pid>-<n>-<reason>.dmp` beside the folder of that name. This is the guardian's layout, which its tests read; a minidump inside the folder would change them.

- `write` (`crates/verbatim-process/src/recording/dump.rs`) takes the minidump and the sections as one `Dump`, prunes once, then writes the minidump first, each as a part renamed whole. If one of the two cannot be written, the other still is.
- `owner` (`crates/verbatim-recording/src/dump.rs`) counts a `.dmp` as part of its dump, as it does a panicking input. So each writer keeps its 2 newest **names**, and a name's files are deleted together. A fast fail of Core's, which has no `.dmp`, counts towards the 2.
- Every part of a writer's kind is stale when it prunes, since its one thread is writing nothing then, and a new Core or guardian starts once the one before it has ended or been terminated. The exception is one copy of Verbatim run in two Windows sessions, which share its dumps folder: one's pruning can delete what the other is writing.
- **If the record's exception cannot be read,** `MiniDumpWriteDump` fails and leaves an empty file, but the same snapshot then writes well without it (both measured). So `write_dump` borrows the snapshot, and the writer tries again with no exception and logs a warning (`write_minidump`).

**In a recorded run** a crash leaves no trace of its own, since the recording holds it, and the minidump alone goes into the recording's folder, as `crash-<log id>-<reason>.dmp` with the crashed process's own log id. A process ends once, so the name needs no time and no count, and it is never counted or deleted. It is written as `.dmp.part` and renamed whole; a part left there says that a dump was lost. How the recording lists it is in [the recording's design](../../books/dev/src/explanation/design/recording.md), "Extra files". Where a dump goes is one enum for both parents, `Destination`: the dumps folder, named, counted and pruned, or the recording's folder. The guardian picks it from `GuardianRecording`, Core from `GenerationRecording`. The guardian writes Core's minidump there, and Core its children's. `DumpRecorder` makes an ordinary dump in the dumps folder, in a recorded run too.

## 7. The recording and the replay

- The logs hold nothing new: no input, message or item is added. The sealed database lists the minidumps beside it, in a table no replay reads, so a recording shared without them still replays. Core's reducer learns nothing of a crash; `EndChild` gains its reason and the longer bound.
- The snapshot, the watch and the writer are live only: one row in the table of `docs/design/replay-by-types.md`, "carries nothing to Core". A crash replays as it does now: the pipe's end, then the exit with its code. The replay already ignores `EndChild`.
- When Core's items and effects get one body each, handing over the watch belongs to the live side of "an exit's code", and the ender to the live side of "end a child".
- A snapshot is logged at `info`. The child's end already logs the defect, and a second would be a second logged error, whose `ErrorLogged` item reaches Core and plays its sound.

## 8. Security

A hostile child holds its own 4 KB section, two unnamed events and a handle to Core with `SYNCHRONIZE` alone, which tells it when Core ends and nothing else.

| It can | Result |
| --- | --- |
| Set `asked` without crashing | one snapshot in its life, since the wait is armed once; then Core ends it |
| Write anything in the page | three words, parsed once by `CrashRecord::parse` into a valid record or `UnwrittenRecord`; the section's size is Core's, so no read can fault |
| Give a false address | the exception is left out, as above |
| Reset `asked` after setting it | nothing: the pool's wait was met, and Core reads that, never the event. It is snapshotted, ended and dumped as if it had not |
| Set or reset `taken` | its own wait changes, or the ender waits its 500 ms and ends it |
| Grow its memory | a longer snapshot on a pool thread: 8 ms at 300 MB |

**The job.** `BREAKAWAY_OK` gives a reader something new: without the flag its own job refuses breakaway, and with the flag a process it starts can outlive its job and the generation's. Verbatim's readers start none. Dickson accepted this because a taken-over reader already runs at the user's level and can act through the user's other processes (`security-model.md`, "Outposts and the listener"); that text must say it.

**For a sandboxed host the flag is safe only with child processes refused at its creation.** In that setting, one process in its job and no child processes, the host cannot start a process (error 367), the breakaway snapshot works, and one without breakaway fails (1816), all measured. The host's launch must take both together or neither, held by the test below.

**Reading the snapshot.** The kernel takes the snapshot, but `MiniDumpWriteDump` runs in Core and reads the child's memory. For a reader, at Core's own level, that crosses no boundary. For a sandboxed host it does. It is left for the host's design to settle, before a host gets a link. **Text:** a minidump holds the stacks, which can hold what the user typed or read, as the trace beside it does and as Dickson accepted for Core's.

## 9. Cost for each child

| | One child | Ten outposts and the listener |
| --- | --- | --- |
| Handles in Core: section, two events, its own process for the child, the wait's own, process, job | 7 | 77 |
| Handles in the child, its section closed once mapped | 3 | 33 across them |
| Memory: one page, mapped in both | 4 KB | 44 KB |
| Start | 6 microseconds, at most 19, for the section, view and events | on each launch's own thread |
| Threads, wake-ups, lines, speech path, until one crashes or hangs | none | none |

## 10. Tests

Unchanged: the guardian's crash, panic, hang and fast-fail tests, the snapshot's and the record's parse test. Two change in form only: the argument test, and `a_snapshots_clone_ends_with_its_owners_death`, which names its own module path.

Each new one is shown failing once:

- **Guardian tests, a real Verbatim:** the two `readers` tests also find a `.dmp` of the dump's name with an exception stream of `0xC0000005` whose thread is in its list. Broken by: the job without breakaway.
- **`verbatim-core-shell`, real child processes** (`shell/crash_tests.rs`): a crash; an uncaught panic; a fast fail with no `.dmp`; a hung child ended by Core, its `.dmp` written; a caught panic followed by a crash, which is still dumped; two children crashing together; a child with no link; a launch that arrives as Core exits, its capture held; a child whose exit cannot be waited for.
- **Ends,** over a watch given its capture as a value, held on a channel (`crash/watch_tests.rs`, `crash/writer_tests.rs`): a capture that never returns, whose child's job is still ended within the limit and whose next dump is still written; a child that exits with 0 during it, dumped as `hung-then-ended`; a child that sets `asked` and stays, ended; one that sets it, resets it and exits, whose watch closes and drops while the capture is held; a drop that leaves a snapshot unfreed; an unwanted child, with no snapshot and no dump. The reducer's bound at a hung child, in `exits.rs`.
- **Parent gone:** a crashing child whose parent has ended exits at once, not after 2 seconds. Broken by: waiting on `taken` alone.
- **Order:** a child crashes and exits while the test's Core thread is held on a channel; a child sets `asked` before its watch is armed, the launch held the same way.
- **Hostile page:** bad words, and a valid record with an unreadable address; both leave a `.dmp`. Broken by: no second try.
- **The link** (`crash/link_tests.rs`): its argument on each reader's line taken back handle for handle; one malformed or not open refused, whose reader warns and runs (`verbatim-reader-windows`, `tests/shell.rs`); a reader inherits its own link's handles and no other's, and its handle to Core allows waiting alone.
- **A host's limits** (`crash/host_tests.rs`): a child in a job of one process, with child processes refused, is snapshotted and cannot start one. **Pruning:** a unit test of `stale`, that a name's `.dmp`, folder and inputs go together and count as one.
- **A recorded run:** a listener's crash leaves its `.dmp` beside the database and none in the dumps folder, whose 2 older dumps are still there. Core's own has its test (`a_recorded_run_whose_core_crashed_lists_its_dump_and_replays_as_a_whole`).
- **End to end:** the scenario `readers_crash_in_notepad`, which has the steps `fault crash-listener` and `fault crash-outposts`, needs a minidump of each crashed reader in Core's log, and the files of the newest to be there. A snapshot's clone breaks away from the reader's job but not from the job the harness starts Verbatim in, so its exit there is reported as unexpected where it was gone before the agent opened it to read its code, 0; Core logs each clone's pid, and the harness excuses only a normal exit with no code of a clone of a reader the scenario crashed (Claude, 2026-12-21).

## 11. Steps

1. **Why a child is ended,** for today's trace dumps, alone: `EndWhy`, the second code, the dump rule. Built.
2. **The move.** The crash parts to `verbatim_process::crash`, `CrashLink` with `--crash` for Core, the wait on the parent. No other change in behaviour. Built.
3. **A recording's extra files.** Their names, the list in the database, the seal after the video's join, and Core's own minidump in the recording's folder. Built.
4. **One writer.** `DumpWriter` for both parents, one name and count, the second try, one destination. A dump's `Minidump` holds its name, known at the exit, apart from its snapshot, so that the children's step can have the thread take the snapshot from the watch's channel. Built.
5. **The children.** The link in the readers' lines and `launch_kept`, the watch (`crates/verbatim-process/src/crash/watch.rs`), the ender, the bound, the job's flag, `unwaited`, the hook's call. Built.

The filter keeps Windows Error Reporting away as it is installed (`error_reporting::keep_away`), and each process follows the setting once its line or settings are read; the move keeps that order. The readers' lines share one `common`, which holds `--windows-crash-dumps` and is where `--crash` goes.

Why a child is ended and the children's step touch `children.rs`, `launch.rs` and `launches.rs`, which the replay work's bodies step also rewrites, so they land before it starts or after it ends. ADR 0010, [the crash trace](trace.md)'s section 4 and [the security model](security-model.md) change with their steps.

## Tables

| Fact | Owner and writer | Readers |
| --- | --- | --- |
| Why and where a child crashed | the claiming thread, once, in the page | `CrashLink::answer`, once; the dump rule at a clean exit, for the dump's reason |
| That it asked | the pool's wait on `asked`, met once | the callback; `CrashWatch::close`, at its exit, for the dump rule |
| Its snapshot | the callback, sent once | the dump thread |
| How it ended, and whether it was unwanted | its exit code | Core's shell, once; the reducer, as `ChildEnd` |

| Decision outside Core's job | Decider | Facts | Seen in order |
| --- | --- | --- | --- |
| Take a snapshot | the pool callback | `asked`, set by the child or Core, for a hung one | yes: its wait is armed once |
| End a hung child | Core's reducer; the ender only times it | the shutdown limit | yes |
| End a child that asked and stays | the ender | its exit, 2 seconds | yes: it waits on the process |
| Keep a dump | Core's shell, at the exit | the exit code, whether the wait on `asked` was met | yes: the process has ended |

| Order rule | Kept by |
| --- | --- |
| The record before `asked`, the snapshot before `taken` | `Claimed` consumed by `ask`; `answer` does both |
| One claim, one snapshot | the claim's `OnceLock`, since threads race; the wait, armed once |
| A snapshot sent before `taken` is set | one callback, in sequence |
| A job ended whatever its snapshot does | the ender's one path: wait, then end |

| Resource | Used, blocked on and dropped by | Until |
| --- | --- | --- |
| `Arc<Child>`: link, process, job | the watch, the callback, the ender; dropped on any thread | the last of the three ends |
| Watch: wait and receiver | made by the launch's thread; closed by Core's thread at the child's exit, or dropped on any thread | the child's exit |
| What is coming: the receiver | the dump thread | its snapshot came, or 500 ms |
| Snapshot and its clone | the callback, then the dump thread, which frees it | its `.dmp` is written, or Core's end |
| Ender | itself; nobody joins it | 500 ms, 2 seconds, or Core's end, after which the generation's job ends the child |
| Dump thread | Core's shell, its dumps waited for within `EXIT_LIMIT` | Core's end |

| Failure | Becomes |
| --- | --- |
| No section, event or wait | the child runs unlinked, a warning, as with its trace's section |
| The snapshot fails, or does not come in 500 ms | a defect line; the trace alone; `taken` is set if it failed |
| The minidump cannot be written | a defect line; the trace is still written |
| Something ends the snapshot's clone before its memory is written | as above, the line saying so: Windows writes a file with no memory and gives no error, so `write_dump` checks after the write that the clone still runs |

**States added:** none in Core's reducer. In the watch: nothing sent, a snapshot, or none. **Mechanisms for speed:** none. **Test tools:** the injected crash is raised, not a stray write; it cannot produce a stack overflow or a damaged heap.

## What remains lost

- A fast fail's stacks, and any end that runs no filter; the native stack of a caught panic; a crash before the child has taken its link, and a child's snapshot when Core dies or reaches its exit bound before it is written.
- The minidump of a child whose snapshot takes over 500 ms. Later dumps, if one `.dmp` or trace write never returns: the one writer is stuck, and Core's exit still ends at its bound. The guardian has this limit today.
- Older dumps in the dumps folder: requested, crash and hang dumps share one count of 2. Nothing caps a recording's: each is about 90 KB, and Core's restarts are capped by the breaker and the readers' slowed by their backoff.

## Measurements

One x64 virtual machine, not idle, a small program of its own, targets with 15 parked threads, UI Automation's DLLs and a filled 64 MB shared section, 20 runs each (5 for writing). Not run on ARM64, on a real reader or from a pool callback.

| Private memory | Snapshot, median and most | Writing the `.dmp`, median | Freeing, median |
| --- | --- | --- | --- |
| 30 MB | 2.6 and 3.3 ms | 10.5 ms | 1.2 ms |
| 100 MB | 3.8 and 4.9 ms | 10.8 ms | 2.0 ms |
| 300 MB | 8.1 and 10.2 ms | 12.1 ms | 4.3 ms |

Each file was about 90 KB. A snapshot in a job that refuses breakaway: error 5. Without the breakaway flag it works there, but ending the job spoils the dump (36 KB in place of 91).
