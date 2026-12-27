# ADR 0010: The guardian

## Status

Accepted. Each decision is Dickson's unless marked as Claude's. The mechanism is in the [`verbatim-guardian`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-guardian/src/main.rs) guide and the code.

## The problem

Core decides everything that is spoken. If it panics, crashes or hangs, the user is left with silence and, while keys are held, a keyboard that may not reach applications. Something outside Core must notice, end what is left of it, start a new Core quickly, keep a single instance of Verbatim, and survive the session's end, without becoming a second place where Verbatim's facts are judged.

## The options weighed

- **Core restarts itself in process.** Rejected: a hang or a native crash leaves nothing in the process able to act.
- **A guardian that launches and watches every process.** Rejected: Core's shell launches, holds and ends its children, so their lifetimes have one owner; the guardian launches Core alone.
- **Judging Core's hang from events Core sends.** Rejected: a stuck Core sends none. The guardian reads a busy stamp on a page it shares with Core, once a second while Core runs, and no event from Core wakes it.
- **A private namespace and events for the single instance.** Rejected for a named instance pipe with a 1-second connection deadline, which also carries replacement (Claude, 2026-12-08).
- **Taking a reader's snapshot on one of Core's own threads.** Rejected: Core's thread decides speech, its dump thread may be copying rings for long, and its I/O thread reads every reader's messages. Windows' thread pool answers instead. (2026-12-21)
- **A thread for each dump.** Rejected: two children can crash together, and the functions that write a minidump are documented as single-threaded. (2026-12-21)
- **Starting the next Core while the dead one's readers still run.** Rejected: two generations would serve the same applications. The next Core starts only once the old generation is gone.

## Decisions

- The guardian launches Core alone; speech is a reducer on its own thread in Core's process, so a panic there restarts Core.
- At a dead Core's exit the guardian lets the children shut down cleanly, up to the readers' shutdown limit, then ends the generation's job, and starts the next Core once it is gone or after a 2-second bound (`TERMINATED_BOUND`), logging what is left. The shutdown limit and the terminated bound are one constant each in `verbatim_protocol::peer`, read by Core and the guardian.
- The guardian judges Core's thread alone; the shell I/O thread and the speech reducer carry no busy stamp, and the audio thread's driver stalls are measured before any watch of it is designed (Claude, 2026-12-08).
- The Core activity limit is how long Core may take over one thing at most: 1 second for one turn of Core's thread, one value (`verbatim_model::CORE_ACTIVITY_LIMIT`) by which the guardian judges a stuck turn and the keyboard hook passes keys around one. Its judgement by the guardian is on in normal use, as the startup and exiting judgements are, and is revisited once terminal floods can be measured (2026-12-20); a debugged Core is not judged. A legitimate turn measured over it is reported as a budget overrun, never given a longer limit.
- A restart breaker ends Verbatim when Core keeps dying, so a deterministic panic cannot loop forever.
- The silence budget: from Core's death to the first audio frame of the focus utterance after a panic with no reader stuck is at most 1 second, with no announcement of the restart. A hang adds its detection, about 3 seconds. A measured cold start over the budget goes to Dickson rather than being worked around. The recording's announcement at start is not counted.
- A new Core starts as a cold start does, with no focus, and reads the focus afresh. When the outpost its first focus read asks ends unanswered, before it is ready or after, the focus is committed detached, its name as the listener read it is spoken, and the program's new outpost attaches it again silently (Claude, 2026-12-20; `a_first_focus_whose_outpost_ends_before_it_is_ready_is_attached_at_the_next` and `a_focus_committed_as_its_outpost_ends_is_attached_at_the_new_outpost` in `crates/verbatim-core-rewrite/src/tests/focus/detached.rs`).
- Timeouts (2026-11-05), each longer than everything inside it plus a margin: a UIA request 10 seconds and its connection 2; a request's due bounds only Core's wait and ends no call; a reader's clean shutdown 1 second once [outpost retirement](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/resilience.md#outpost-retirement) is built (2026-11-06), 21 seconds until then; a connection to the instance pipe 1 second; replacing a running instance the old guardian's longest path plus 5 seconds; startup judged hung at about 14 seconds, and exiting at about 15. No synthesizer's start counts towards Core's, which waits for none (Claude, 2026-12-24).
- A launch checks the holder's image before trusting any answer: its own `verbatim.exe` path is a genuine Verbatim at any level and is replaced; any other image is a squatter, ended and its name taken. A launch replaces a Verbatim that is starting, so a Verbatim stuck as it starts can always be restarted by launching it again.
- A crashed or hung Core is dumped from outside: the guardian snapshots it, starts the next Core, and only then writes its minidump and its trace, on one low-priority thread, since Microsoft documents the functions that write a minidump as single-threaded. The two are one dump, since they were saved at one moment, so they count once towards the 2 kept and are deleted together. The guardian and Core, which dumps its readers, run one implementation, `verbatim_process::crash`, so there are not two to keep right (2026-12-21; [the ring, checkpoints and dumps](../../explanation/design/dumps.md)).
- Restart Manager's close exits as a quit, with no restart registration, as NVDA does.
- Core's and each reader's unhandled-exception filter keeps Windows Error Reporting away from a native exception, ending the process before the system's own handling, and each process's own error mode, set again after each launch and after wxWidgets' start, which can replace it, keeps it away from a fast fail, which runs no filter: Windows otherwise holds the dead process for seconds, with no speech, and can make the guardian judge a hang. The setting `windows_crash_dumps`, off by default, leaves Core's and the readers' fast fails to Windows, whose dumps are the only native stacks of one (2026-12-21). A native exception ends Core with its own code and no unsent key sent (Claude, 2026-12-08; the filter's part shown by the guardian's `readers` tests, 2026-12-20).
- Core's end leaves no key down: after its unsent keys it sends the release of each key a deferred press among them leaves down, since Core's end ends its keyboard hook and nothing would swallow the key's physical release (Claude, 2026-12-20).

## Limits

- A settings change is saved by a thread of Core's process, posted at the end of the step that makes it. One whose step panics is never posted, and one posted is lost if Core's process ends before the write's rename, as at a death, or at a clean exit whose 2-second bound passes first; the file is then the old one, whole.
- However Core ends, by a death, a hang, a caught panic or a clean quit, the keys it had not taken are lost: those still on its port, and those the hook kept after the port refused one. Sending them on would need a second way to judge keys, and after a quit's last step a `SendInput` too (Claude, 2026-12-25). A release among them leaves its key down for the application until it is pressed again. Of the keys Core had taken, a death or a hang loses the unsent ones too, with a release deferred behind a held key; a caught panic sends them first, unless they are torn or Core's thread is stuck.
- A legitimate turn over the Core activity limit, such as a terminal flood's diff not yet measured, restarts Core once four reads have seen it, about 3 to 4 seconds in.
- A deterministic panic shuts Verbatim down: an application whose focus always panics Core ends Verbatim while it is in front, and a gesture that always panics ends it after three presses within 120 seconds.
- Every panic in Core costs a restart, about a second of silence, including one on a thread that shares no facts. A restart loses the utterance in progress, Say All's position, an open dialog's unsaved edits and the control-plane clients' connections.
- After a Core death, a reader stuck in a call into a hung application delays the new Core by the clean wait and the 2-second bound, about 23 seconds of silence until outpost retirement's 1-second shutdown limit, and is then terminated mid-call. A process whose kernel I/O never completes outlives its termination, logged as a defect.
- A fast fail tells the guardian nothing until the process has ended, so no snapshot is taken in time and its threads and stacks are lost, unless `windows_crash_dumps` is on and the machine keeps Windows' dumps.
- A squatter on the instance pipe's name that the launch cannot end keeps Verbatim from starting. A process of the same user that keeps a handle to the instance pipe keeps the instance alive past the guardian's end.
- A loop inside a turn of Core's shell I/O thread or the speech reducer is not judged a hang; an audio thread stuck in a driver is not judged.
- A key Core's port refuses, which only a system out of memory does, stays with the hook and goes ahead of the next key. Until then what it caused can reach Core first, with the older key's number, and be silenced.
- A launch that dies after the old guardian has exited leaves no Verbatim running.
- The guardian will need UIAccess when Core does (the installed copy phase).
- Accepted risks (Dickson): the guardian's dumps of Core contain user text, as trace dumps do; the Core page and Core's crash link are shared, unnamed, between Core and its guardian only.
- Core saves its own children's call stacks by the guardian's code (Dickson, 2026-12-21): a crashed or hung reader is snapshotted on Windows' thread pool, since Core's thread decides speech and must not stop for it; a hung one is ended by a short-lived thread within 500 ms whether or not its snapshot came; and the readers' job allows breakaway, without which Windows refuses the snapshot.
