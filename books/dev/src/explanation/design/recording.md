# Recording and replay

Verbatim records its own runs, and the replay re-runs its platform-neutral code over a recording. Every value that reaches Verbatim from outside is recorded raw, whether or not anyone thought it mattered: each answer from Windows or an application, each event, key, clock read, device report and synthesizer answer. The replay re-runs the reducers, the step executor, the parse of every answer, the callback builders, the hook's decisions, and the cutting, building and decoding of remote programs. So a bug nobody anticipated reproduces from a recording without making it happen again. The replay never starts COM, never calls Windows, and runs on Linux. The decisions and the options weighed are in [ADR 0009](../../reference/adr/0009-recording-and-replay.md); the mechanism is in the guides of [`verbatim-recording`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-recording/src/lib.rs), [`verbatim-recording-db`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-recording-db/src/lib.rs), [`verbatim-recorder`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-recorder/src/main.rs), [`verbatim-windows-calls`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-windows-calls/src/lib.rs) and [`verbatim-scenario-replay`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-scenario-replay/src/lib.rs).

Terms used here:

- **Recording**: everything one session of Verbatim wrote with recording on: one log per process, plus the scenario runner's markers when a scenario made it. "Trace" names each reducer's inputs in order.
- **Line**: one JSON object in a log, one fact.
- **Call**: one call Verbatim's code makes across its own boundary: into Windows, UI Automation, MSAA, an application, a synthesizer engine, a Wasm guest's host import, or the file system.
- **World input**: anything that reaches Verbatim from outside it: an application's event, a key, a child's exit, an audio device's event, a control-plane request.
- **Hand-off**: an item one of Verbatim's threads gives another: a posted message, a worker's job or completion, a pipe message between processes.
- **Epoch**: for one process, the count of world inputs that had arrived at it when its reducer gave a job or made a call, counted in the order of the process's own log. It is the replay's notion of "the same moment".
- **Recording process**: `verbatim-recorder.exe`, the one process that finalizes a recording and makes its video. "The recorder" alone is a process's own `Recorder`, the handle its threads append lines through.
- **Level**: `detailed`, the logs, or `video`, the logs with a video of the screen and Verbatim's audio.
- **Exact replay** and **test replay**: the two schedules of the one replay.
- **Miss**: a call the current code makes that the recording does not answer, or a key or deed decided otherwise than in the recording. A miss fails its step and means the scenario is recorded again.

## Enabling a recording

Recording is enabled only at start, by `--record <level>` and `--record-folder <path>`, which the guardian parses once into one value holding only valid combinations; `--record` without a folder is refused, and there is no setting and no size cap. Facts that can change between Core generations (what is recorded, the folder, the generation) reach each generation and each reader on its command line, every argument quoted; the environment carries only facts fixed for the guardian's whole run, the clock's offset and the log folder. Each process of a recording generation records from its own start, so no reducer, worker or utterance is met part-way, and nothing turns recording on or off while Verbatim runs except a full disk or a failed segment. At the `video` level the video starts before Core's first generation, so no line comes before the video's start.

Verbatim says at each Core generation's start, restarts included, after the start sound and before the focus, "Recording enabled" at the `detailed` level and "Recording with screen and audio capture enabled" at the `video` level (`recording-enabled` and `recording-video-enabled` in `crates/verbatim-i18n/i18n/en/verbatim.ftl`). Core says it, since it owns speech. The guardian's restart budget does not count it: the budget is measured to the focus utterance's first audio frame less the announcement's playing time.

## What is recorded, and where

Recording sits below the parse: each raw call is recorded where it is made, and every decision about what an answer means is in platform-neutral code, which the replay runs. A misreading in the parse is then found at replay.

- **Calls.** Each boundary is an API trait (`UiaApi`, `MsaaApi`, `WindowsApi`, `ProcessApi`, `LinkApi`, `ClockApi`, `FilesApi`) whose every method is exactly one call and decides nothing: no failure is classified, no miss becomes a value, no two calls are joined. Arguments and answers are plain serde types (handles, ids, integers, UTF-16, an `HRESULT`, a raw `VARIANT`); an object is an associated type, live the COM pointer or owned handle, in replay its recording id. Each API has a typed call enum, never a string. `Recorded<A>` wraps the live API and writes each call and answer; `Replayed` answers from the log. The readers always run one type, `Platform<Recorded<Live>>`, so nothing is compiled twice, and with recording off a call costs one check of the recorder.
- **Only `Recorded` writes an input line.** The traits, their enums and `Recorded<A>` live in `verbatim-windows-calls`' `api` module, in the vocabulary tier. `Recorded<A>` writes through the `Writes` trait, whose methods take a token whose field is private to that module, so a Windows crate that records by hand fails to compile.
- **The call gate and the counts.** `Platform<A>` holds a worker's gate and its call count. Before each counted call it asks the gate, which reads the worker's charge through `LinkApi::abandoned`: live reads the charge, replay the log. `Recorded` writes a `refused` line only when the gate refuses, and `Replayed` answers `abandoned` true exactly there. Whether a call counts is a property of its enum variant, one exhaustive match.
- **Object references.** A clone of a recorded object mints a new recording id, with a `mint` line naming the id it copies, and each drop releases its own id, so one reference's release never makes a false miss on another. `canonical`, an object's canonical `IUnknown`, is an `MsaaApi` method, so the identity it gives is recorded. `stray` takes an element dropped on its way to a thread that may block: live it sends the element there, recorded it also writes its `release` there, replayed it releases the id.
- **Callbacks.** A WinEvent and each UI Automation handler's invocation arrive at their sink as a typed callback variant, sender included, written as a `callback` line at arrival, before any filter decides anything. An event UI Automation passed no sender for is dropped by one neutral rule in the delivery of a `callback` line. A sender the callback never wrapped is released as the handler ends.
- **Hand-offs.** Each item that crosses threads to code the replay runs is a `Stamped<T>`, whose constructor writes a `send` line holding the item's content, so an item cannot cross unrecorded; the receiver writes a `take` line naming the stamp when its reducer takes it. With recording off the stamp is `Stamp::Off`. A pipe message's content is written at receipt (`receive`), and a pipe's end and an undecoded frame are stamped too.
- **Keys.** The hook thread records each key event raw (the `KBDLLHOOKSTRUCT`, its arrival, the key number it minted), the hook's decision, and the shared facts the decision read: Core's published view of the window in front, the window in front, whether an input method composes, Num Lock and the Alt keys. Its records go into a ring of their own, which Core's shell drains when it next takes the hook's ring, with no wake added.
- **Reducers.** A reducer's inputs are its `take` and `receive` lines, its time the clock's call lines; its outputs are the `send` lines of what it hands on. Core's start is a hand-off like any other. A step a reducer's own timer starts writes a `due` line on the stepping thread, so a due step with no effects is told from a wake that stepped nothing.
- **Speech and audio.** The speech side's inputs are hand-offs. Core's speech side records the synthesizer link from its own side: each command, and each answer (an audio chunk's sample count, format, length and 64-bit hash, never its audio; a mark and its offset; the end; a failure); the host records nothing. The audio thread pushes a record of each pass (a hash of its frames, the device's padding, underruns, device events) into a ring its delivery thread drains; records it had no room for are counted in the next record's `dropped_before`.
- **Crashes and panics.** One panic hook per process, installed first in its `main`. Core's writes, in order, logging's direct line on standard error, which the harness judges and which depends on nothing the recorder holds; the recording's `panic` line, with the message, location, thread and, but on the hook's thread, the backtrace; then the process's own panic path. A reader's writes the same two lines, then ends the process at once with `ReaderEnd::Panicked` on a thread that does not catch, or lets the panic unwind to its catch ([containment](https://github.com/Neurrone/verbatim/blob/main/docs/design/containment.md), section 1.3). The guardian's, the synthesizer host's and the recording process's write logging's line alone.
- **Order across processes.** Within a process every line is in one order, its lock order, with time read under the lock. Across processes the only edges are the pipes: a message's `send` and its `receive` name the same pipe and place, so sealing orders the logs by these edges first and the shared clock second.
- **The trace.** Outside a recorded run every reducer's inputs go into an always-on ring per reducer, dumped on demand or after a death. In a recorded run each trace line goes into the recording's log instead, so no line is held twice, and a dump after a death reads the log's last lines.

An extension host, once the extensions phase builds it, records each call into a guest, each host import with its answer, each limit and the guest's end, in its own subfolder, which Core's shell lets its AppContainer write only in a recorded run; each module's bytes are a blob in its store.

## The format

Each process writes its own log in the recording's folder, so no lock or memory is shared between processes: Core's `core-<pid>-<generation>-<segment>.jsonl`, a reader's `<role>-<pid>-<generation>-<peer>-<segment>.jsonl`, the guardian's `guardian-<segment>.jsonl`. Every line carries `p` (process), `th` (thread) and `t` (time on the shared clock). A log opens with a `header` (format version, Verbatim's commit, Windows' build, UI Automation's version, the clock's frequency) and a `process` line (its id, image and creation time, by which the recording process knows it has ended); a thread's first line names it, its role and apartment. The line kinds are declared in `verbatim-recording-line`.

**Where a line is written.** Each process has one recorder: a lock over its log's sink, a memory-mapped segment. A line is encoded as JSON on the thread that writes it; under the lock the time is read and the line copied in. No line makes a file write and no line's thread makes a page's first touch: the process's segment thread makes each segment, touching every page before it hands it over, so the appending thread enters the kernel once per segment, to ask for the next. A process's crash loses nothing appended before it. Segments grow from 4 MiB, each twice the one before, up to 64 MiB; a line longer than the next segment is written into one made to its size, the one wait any thread has on the segment thread. A full disk stops a process's recording with a `stopped` line, and lost lines leave a `gap` line with their count. The skeleton's item "A recording never has a gap" replaces these counted gaps, the audio ring's `dropped_before` included, with writers that wait for room ([skeleton](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/skeleton.md)).

**Sealing.** The recording process finalizes every log, then seals them, the runner's `markers.jsonl` and the video's lines into one `recording.sqlite`, and deletes what it sealed, so each fact has one home; if sealing fails it keeps every file and says so in its account, `recorder.jsonl`. The runner writes its markers to its own file with the raw performance counter, which sealing puts on Verbatim's clock, so no control request is added for markers. Large repeated values are stored once in a blob store, named by hash.

**Versions.** The header's version is the format's, and the code reads only the current format. A change to a line kind ships a one-way converter run once over the committed corpus; a user's recording is opened with the tools of the commit its header names.

## The recording process

One process, `verbatim-recorder.exe`, which the guardian starts only when recording is on, owns the whole recording at both levels and outlives the guardian until it is done: it finalizes and seals every log at every end, and at the `video` level copies the screen, feeds ffmpeg, joins the sound files and finalizes the video. The guardian waits for its ready signal before it starts Core. If the guardian dies, it finalizes as at a quit, with the exit codes nobody wrote as `unknown`. `verbatim-recorder.exe --finalize <folder>` finishes a folder whose recording process ended first, and refuses while any log's process runs.

**The video level.** The recording process copies the screen with Desktop Duplication on its frame thread at 15 frames a second into ffmpeg, from its `PATH`, in one live encoding. Verbatim's audio is Core's tap writing a sound file per generation, which the recording process joins at the end; the files need no new link, survive either process's crash, and are heard where loopback capture of the output device, a null device in the suite, would hear nothing. The video starts at a reading of the shared clock, so a line at time t is at t minus the video start in the video. Sound files are deleted once the join succeeds, and videos are never saved into the repository by default.

## The replay

One replay crate, `verbatim-scenario-replay`, over one loader, with two schedules. Each shell is split into a neutral half over the trait of its recorded raw calls, which the replay runs, so a launch, a close, a check or a due is answered from the recording. A hand-off item is read back into its receiver's input by one function beside the live shell's own conversion; an item holding a resource is written as what its reducer takes of it. A registration takes the recorded registration of the same kind on an element with the same runtime id, the k-th such, and a callback naming it is delivered until the replay removes it. The speech side and the mixer are threads, not a reducer, so `speaker.rs` stands in for them, answering Core's speech with Verbatim's recorded lengths, and their lines are shown, never judged. The keyboard hook's decisions are re-run by the product's `DecisionMachine` in `keys.rs`, from what each key's line says the hook read, Core's busy stamp and the counter it was compared with among them.

**The exact replay**, for debugging a recording with the build that made it. Each reducer takes its recorded inputs in the recorded order, each worker job's calls must equal the recorded ones in kind and arguments, in order, and every hand-off a reducer gives must equal the recorded one. The first difference is a departure; with the recording's own build there is none. A call with no answer, a hang, stops only that worker's job. A `gap` stops the process's replay where it stands, since what it lost is unknown. A COM threading defect is found by `cargo xtask recording open`'s check, which holds every `call` and `release` line's thread, role and apartment to the readers' thread rules and names the first line that breaks them.

**The test replay**, for CI with the current code. Core and the readers run together on one thread and one clock:

- A world input is released at its place in its process's log, before the first hand-off whose matched recorded `take` comes after it, so the same build meets every recorded epoch although the replay's reducers take no time.
- A hand-off between reducers equal to a recorded one is delivered in the recorded take order; any other item at once. A matched item waits for its recorded predecessor at most until its own recorded take time, then is delivered and listed as a departure.
- A call takes the time its recorded call took; a reducer's clock reads are answered by the replay's clock.
- It never stops early but for a panic the recording does not hold or a miss in a read of Core's shell; a panic a reader contained live is caught where the live thread caught it and replayed past ([containment](https://github.com/Neurrone/verbatim/blob/main/docs/design/containment.md), section 1.3). A call the recording does not answer is a miss: listed, answered as `Missed` (`verbatim_windows_calls::api::Missed`), never taken for an application's answer, so the readers run on and show what else the change does.

It reports each step's speech beside the recorded speech and the scenario's snapshot, every miss, and departures from the recorded order. CI fails a scenario on any miss and any speech difference, with the command that records it again; departures alone fail nothing.

**The whole-run checks.** The run-twice check runs the test replay twice over one recording, and its trace and speech must be equal. The completeness check runs, after each live run, the test replay over the run's own recording with the same build, which must say exactly what the live run said, and the exact replay, which must find no departure; a failure means the recording lacks an input or a reducer depends on something it does not take.

## Matching a call to its answer

The test replay answers a call by the recorded call of the same process, kind, arguments (objects by recording id), epoch and maker: for a call in a job, the recorded job it was matched to; outside a job, its thread's role. Of several, the k-th takes the k-th recorded. One kind can be made by several makers, and two jobs in one epoch would otherwise swap answers with no miss. A call in an unmatched job takes the calls of the recorded jobs at its epoch that no matched job used, so a regrouped batch still replays, listed as a departure. A call past the recorded count, or with none, is a miss, never a default.

The epoch counts world inputs at arrival: in a reader its `callback` lines, written before any filter, so a change to which events are dropped moves no epoch; in Core's process its keys, device events, and the items from outside Verbatim's reducers (a child's exit, a control request, a guardian's stop, the menu's Exit). The application can have changed only by something that reached Verbatim from outside, so a call is never answered across such an arrival. Keys passed to an application are not counted: a reader learns of their effect by the events that follow.

| Divergence | Exact replay | Test replay |
| --- | --- | --- |
| A call with no recorded answer at its epoch | departure | miss, answered as `Missed`, fails |
| A recorded call the replay never makes | departure | nothing |
| A reducer's output differs | departure | judged by speech only |
| A hand-off taken in another order | departure | listed |
| A callback registered for with no recorded registration | departure | miss, fails |
| A remote program built with other bytes or imports | departure | miss, its steps run by calls, fails |
| A line lost in a `gap` | the process stops at the gap | listed, goes on, fails |
| A log whose `end` is `unknown` | nothing | nothing |
| A key or a deed decided otherwise | departure | miss, fails |
| Speech added, dropped, reordered or reworded | departure | shown beside the recorded speech, fails |

A deed is a typed call that acts on an application, the input or the harness (`Call::deed` in `crates/verbatim-windows-calls/src/api/call.rs` names which); a remote program with a select step is one. A recording holds only the reaction to what the live run did, so a deed or key done otherwise is a miss, and once every turn has run each recorded deed no call took is a miss too (`World::unmade_deeds`). Each miss and departure is one greppable line with its kind, process, thread, step and call, and a verdict failed by a miss ends with the command that records the scenario again.

A replayed utterance lasts as long as the recorded utterance with the same words, by its samples at the recorded rate, the k-th with those words taking the k-th; a mark is reached at the samples before its recorded mark. A recorded utterance that was cut has no end, so its counterpart waits for whatever cuts it. Lengths come from recordings, never a guessed rate.

A change forces a re-recording when it reads something not read at that epoch, moves a read past one more world input, changes a call's shape where the new call was never made, changes a remote program's bytes, decides a key otherwise, or changes speech. Fewer, reordered or regrouped steps run by calls, and Core's decisions with the same reads and speech, need none.

## Hangs and crashes

| Process | A hang | A crash or panic |
| --- | --- | --- |
| Core | The guardian ends and restarts it; its log holds every line to the hang, its open calls naming the stuck threads; the new generation writes new logs in the same folder. | Its log to the end, at most its last line torn, and a `panic` line for a panic. Each reader writes on until its pipe closes. |
| An outpost or the listener | Core's liveness check ends it; its log holds the open call with its object and thread. | Its log to the end, a `panic` line for a panic, and the hand-off of a worker's or the registration thread's caught panic; its exit code in Core's log. |
| A synthesizer host | Core's log holds the link's last command with no answer. | Core's log holds the link to the end; the host keeps no recording. |

## Limits

1. A recording answers only the calls the run made: a fix that reads something new cannot be replayed over a user's recording, and the bug needs a scenario. The exact sequence of what Verbatim read, heard and decided replays with the recording's build.
2. Applications, UI Automation's core, COM and Verbatim's Windows-only code are not re-run. Each call's raw answer, thread, apartment and duration and each release are recorded, and the recording check names the first call or release that breaks the thread rules.
3. Threads that meet through shared memory (an atomic, Core's page with the guardian, the view the hook reads) are seen only through the values each decision read, each recorded as a raw input; scheduling only through times.
4. Native code (synthesizer engines, native extension parts) is recorded at its boundary only; the audio after the device's buffer and the synthesizer's audio are not recorded, so the mixer is not re-rendered.
5. Where an epoch interruption stopped a Wasm guest is not reproduced; the replay ends the instance at the same import boundary.
6. A remote program built otherwise by a changed build is a miss, since the application ran the recorded program.
7. A machine crash loses about the last second; a process crash loses nothing. A full disk or a slow next segment leaves a `gap`, which stops that process's exact replay.
8. Recording begins only at a start; a cause built up before it is recorded only if a recorded run reproduces it.
9. The recording process's own crash, or the session's end, leaves logs unfinalized; `--finalize` finishes them. A recording process that ended while Verbatim runs makes every later generation say "Recording failed to start", though each process records on.
10. A panic while a thread holds the recorder's lock writes no `panic` line, and one on the keyboard hook's thread has no backtrace; logging's direct line still tells either panic, without a backtrace. A native crash in a child leaves no minidump; its open calls show where it was.
11. Key events since Core's thread last took its ring are lost if Core's process crashes.
12. Any speech difference, rewording included, forces a fresh recording.
13. A write to a page Windows trimmed under memory pressure can wait for memory, and threads waiting on the recorder's lock wait with it.
14. The video shows a frame up to one interval (67 ms) late, never early; the pointer is not drawn; the sound has silence where its writer had no room, and only Verbatim's sound.
15. A process whose recorder cannot start runs unrecorded and says nothing of it; its log's absence and its warning line show it.
