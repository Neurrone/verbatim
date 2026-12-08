# The speech root

The design for the speech root, in [the product phase](../roadmap/product.md) ("Speech and audio"), over the rewrite's records ([the state plan](../porting/state.md), "The speech root") and the speech boundary of [the protocol's design](protocol.md), change 11. It decides how the speech root orders, cuts, resumes and ends utterances, how it feeds the audio thread from a synthesizer host without waiting, how it starts, replaces and judges hosts, and how it holds the speech settings. What a panic does is [containment](containment.md)'s, section 1.5; why the audio thread carries no watch is [the guardian](guardian.md)'s, section 6. Nothing here is built.

Terms used here:

- **Speech root**: one thread in Core's process that owns everything said from Core's `Say` to the audio thread, and the speech settings.
- **Utterance**: one `Say` of Core's, named by the `UtteranceId` Core minted.
- **Current**: the one utterance handed to the synthesizer host and the audio thread, or none.
- **Output generation**: the number the speech root gives each handing-on of an utterance, or of its rest after a mark, to the host and the audio thread. A newer one replaces the older as current, so an event naming an older one is late.
- **Cut**: the speech root ending utterances it holds before they are heard to their end.
- **Fence**: the newest key press whose cancel the speech root has taken.
- **Host**: a synthesizer host process, `verbatim-synth-host.exe` until the extensions phase, launched by Core's shell for the speech root.

## The problem

Today's speech pipeline (`crates/verbatim-speech/src/manager.rs`) runs a queue thread and a synth thread with shared locks (its cancel state, utterance counter, waiters and theme lock), per-priority lanes that let two lanes be speaking at once, and an observer whose callbacks run on three threads. It judges stale focus speech at each utterance's turn from a copy of where the focus is, and it hands utterances to the mixer ahead of playback, so dropping a stale one stops every utterance handed on after it. ADR 0007 ("The speech root") replaces it with one root that has no shared locks and one current utterance, and Dickson ruled that stale focus speech is dropped at each focus commit, by Core (2026-12-08).

## 1. What this design covers

From the product phase's "Speech and audio" list: the speech root itself (its first item); one record per utterance and one form of cancel; the interrupting priority that resumes; dropping stale focus speech at each commit; the rule that a valid say-all chunk never ends cancelled or twice, which one current utterance gives with no re-hand-on; and the parts of the audio device's containment the speech root must see (section 8). Left to their own items: the long utterance's piece size and OneCore's first activation, decided later from measurements (Dickson, 2026-12-08); the audio stream kept awake; the earcon re-mix; sounds played outside an utterance, the progress bar's beeps among them (section 11); device choice; ducking, which waits for UIAccess ([the configurability phase](../roadmap/configurability.md)); the speech-text stage for translators; and Remote's speech.

## 2. Threads

- **The speech root** runs on its own thread in Core's process at `Highest` priority, as the threads that move messages do (Claude, 2026-12-08), and waits on one completion port, its inbox. It never blocks: every call it makes returns at once or is an effect posted elsewhere. Reason: the hook's cancel must take effect at once, and the guardian judges no stamp of this thread ([the guardian](guardian.md), section 6).
- **The audio thread**, `verbatim-audio`, owns the mixer and the device, as today ([verbatim-audio](../../books/dev/src/reference/crates/verbatim-audio.md)). It is the only thread that calls the audio driver, and the only one that may stall in it; its calls and waits are timed, as the guardian's design measures.
- **The device-events thread**, today's `verbatim-audio-events` delivery thread, takes the audio thread's outbound ring and posts each playback event to the speech root's inbox, with the time the audio thread read.
- **Others that post to the speech root's inbox**, none of them waiting: Core's shell thread (Core's effects, and a host's `Launched`, `LaunchFailed` and `Exited`); the shell I/O thread (each host's frames); the hook thread, through `KeyPorts` (a press's cancel and Shift's pause); the GUI thread (the settings dialog); and a thread-pool wait's callback (room in the speech lane, section 6).

The root's state is one value with a `NotSend` marker, made on its thread, so no other thread can hold it.

## 3. Messages

What the speech root takes, each item of its inbox, and what it gives. The four of Core's that were walked through with Dickson are marked; the rest are this design's, and their kind is the first question under "Open".

| From | Item | What it does |
|---|---|---|
| Core's shell | `Say { utterance, latest_key, priority, say_all, speech, path }` (walked through, with `priority` and `say_all` added) | queues or drops an utterance (section 4) |
| Core's shell | `Profiles(Stack)` (walked through) | applies the profile stack's speech values (section 7) |
| Core's shell | `StopAllSpeech` (walked through) | cuts everything held |
| Core's shell | `DropStaleSpeech(Vec<UtteranceId>)` (walked through) | cuts the named utterances it still holds |
| Core's shell | `Ring { utterance, latest_key, step, path }` | moves the settings ring and speaks the result as Core's utterance (section 7) |
| Core's shell | `Latency(Reply)` | answers the control plane's latency request from its records ([logging and latency](logging-latency.md), section 6, Dickson, 2026-12-07) |
| Core's shell | `Launched`, `LaunchFailed`, `Exited` for its host numbers | moves a host's link (section 7) |
| Shell I/O | `Host(HostNumber, FromHost, ReadOn)` | a host's frame, decoded where it was read; `ReadOn` paces the next read (section 6) |
| Hook, by `KeyPorts` | `Pressed(KeySeq)` | a key press's cancel: cuts everything held and moves the fence |
| Hook, by `KeyPorts` | `TogglePause` | Shift alone: pauses or resumes |
| Device-events thread | `Played { generation, event, at }` | `Started`, `Heard`, `Mark(SpeechMark)`, `Finished` or `Unplayable` |
| Room wait's callback | `Room(OutputGeneration)` | the speech lane has room for the held frame |
| GUI thread | `Describe`, `Switch(SynthId)`, `Set { id, value, change }`, `Commit`, `Revert`, `Theme(ActiveTheme)`, each with its `Responder` | the settings dialog (section 7) |

| To | Item |
|---|---|
| Core's reducer | `SpeechProgress::Mark { utterance, mark, reached }` and `SpeechProgress::Ended { utterance }` (walked through); `NoSpeech(tried)` at `Synth::Failed`, which ends Core with `CoreEnd::NoSpeech` (protocol change 11) |
| Core's shell thread | `Launch`, `ClosePipe` and `EndChild` for its host numbers |
| A host | `Speak(sequence)`, `Cancel(generation)`, `SetSetting { id, value }`, on today's `verbatim_speech::hosting` until the extensions phase types the host's pipe |
| The shell I/O thread | `ReadControl::Next(generation)`, by `ReadOn`'s drop |
| The audio thread | registrations, frames, marks, sounds, a finish or a failure through the `SpeechLane`; a cut and a pause through the `SourceControl` |
| The GUI thread | the answer to each request, through its `Responder` |
| The saver thread | the speech section of `settings.toml`, through its section writer, which posts and never waits |
| The control plane | the speech frames it fans out today, `Speech`, `SpeechStarted` and `SpeechEnded`, posted to its thread |

## 4. Order, priorities and the one current utterance

The rules, each NVDA's unless marked:

- **Three queues by priority**, `Normal`, `Next` and `Now`, NVDA's three (`nvda/source/speech/priorities.py` 10 to 32). The next utterance handed on is the front of the highest non-empty queue (`nvda/source/speech/manager.py` 438 to 446).
- **One current utterance.** The next is handed on only when the current has ended, as NVDA pushes the next utterance at the index that ends the last (`manager.py` 670 to 715). Reason (Claude, 2026-12-08): handing on ahead of playback, as today's manager does, is a mechanism to save the host's start between utterances, which no measurement has shown to miss a budget; with it gone, a dropped utterance stops nothing after it, so the roadmap's re-hand-on of valid say-all chunks has nothing to do. The gap between two utterances is measured (section 12).
- **`Now` interrupts.** A `Now` arriving while the `Now` queue is empty and the current is of a lower priority cuts the current at once and hands on the `Now`; a `Now` behind another `Now` waits (`manager.py` 288 to 290). A `Next` never interrupts.
- **Interrupted speech resumes from its last mark.** The interrupted utterance goes back to the front of its own queue, holding where to begin: `FromMark::Start`, or `FromMark::After(mark)`, the last mark playback reached. NVDA keeps the interrupted queue's sequences from the last index reached (`manager.py` 404 to 411, 455). So resumption is a queue entry, not a separate record: the state plan's `preempted` map and its invariant "`Preempted` resumes only priorities below the current one" go (Claude, 2026-12-08).
- **The fence.** A `Say` whose `latest_key` is older than the fence is dropped as it arrives, with `Ended`, unheard. Only at arrival: any press that moves the fence also cuts everything held, so nothing held is older than the fence. Reason: the hook posts a press's cancel to this inbox before it reports the press to Core, and Core's shell posts its `Say` to the same port after, so a `Say` said after a press always follows that press's cancel; the fence makes a `Say` said before the press, but arriving after its cancel, end as if it had come first ([verbatim-speech](../../books/dev/src/reference/crates/verbatim-speech.md), "When speech is cut off"; [Keyboard input](../nvda/input.md), "What a key press does to speech").
- **A cut** ends every utterance it names with `Ended` at once: the waiting ones are removed; the current one has its output generation raised at the source (`SourceControl::cancel`), which discards its unplayed audio, and `Cancel(generation)` written to its host. `StopAllSpeech` and a press cut everything (`nvda/source/speech/speech.py` 217 to 233, `manager.py` 768 to 773); `DropStaleSpeech` cuts the utterances it names that are still held, and ignores the rest, which have ended already.
- **Pause.** Shift alone pauses the current, its audio and playback events held where they are (`SourceControl::pause`), and resumes it again (`speech.py` 236 to 240). Any cut ends the pause. A `Say` or `Ring` arriving while paused cuts everything first, as NVDA's `speak` cancels while paused (`speech.py` 1159 to 1160). With nothing current there is nothing to pause, and Shift does nothing, which a listener cannot tell from NVDA's paused silence, since NVDA's next speech cancels that pause.
- **Rendering.** The theme presenter flattens a `Say`'s segments into the sequence the host speaks as the `Say` arrives, as today's queue thread does, so a theme switch applies to utterances said after it.

## 5. Marks and endings

- Each mark in an utterance is posted to Core as playback reaches it, with the time the audio thread read: `SpeechProgress::Mark { utterance, mark, reached }`. A voice can skip a mark with no text before the next; Core queues every job up to the mark posted (the rewrite's design, "Items"), as NVDA's `_handleIndex` handles skipped indexes (`manager.py` 672 to 680).
- **Every utterance gets exactly one `Ended`.** It is posted as the utterance stops being held: at its cut, at its drop by the fence, at its completion, or at its failure.
- **An utterance played to its end** posts its last mark, if playback has not reached it, then `Ended`, as NVDA ensures every utterance ends with an index (`manager.py` 293 to 322). An utterance whose synthesis failed, or whose host ended while it spoke, does the same, so a job waiting on its marks carries on past it, as today's `marks_failed` lets say-all read on (Claude, 2026-12-08). This closes the limit the rewrite's design records under "Items", that a failed utterance would stop reading aloud.
- **A cut utterance** posts no further mark, only `Ended`.
- Endings and marks of an output generation that is no longer current are late, and dropped: an event already in the device-events thread's ring as the generation was raised is one.

## 6. Feeding the audio thread

- The current utterance's sequence goes to its host as `Speak`, named by the output generation, after it is registered in the speech lane under the same number. The host's `Pcm` frames come back through the shell I/O thread; the speech root converts and writes each into the lane, places each `Mark` and each sound at the end of the audio written so far, and, at the host's `Done`, finishes the generation in the lane. Leading silence is trimmed before the first write, as today (`crates/verbatim-speech/src/trim.rs`).
- **The lane never makes the speech root wait.** Its write becomes an offer, which takes what fits and hands back the rest (`SpeechLane::offer` (planned) in place of the blocking `write`). A frame that does not fit is held, with its `ReadOn`, and a one-shot thread-pool wait is armed on the source's room event, whose callback posts `Room(generation)` and nothing else, as every event wait in Core's shell is a thread-pool wait ([the protocol's design](protocol.md), change 17). At `Room` the held frame is offered again.
- **Backpressure reaches the host.** The shell I/O thread decodes a host's `Pcm` frame and posts it with a `ReadOn`, and reads that host's pipe again only when the `ReadOn` is dropped, which posts `ReadControl::Next(generation)`; every other frame of a host is read on at once. With the host's pipe buffer of 4096 bytes, the host's next write then waits and its synthesizer pauses in its own push, so pacing crosses the process boundary as it does today ([verbatim-synth-hosted](../../books/dev/src/reference/crates/verbatim-synth-hosted.md), "Backpressure"). Reason: change 11 has the shell I/O thread post the host's frames, and a reader that reads on regardless would hold a whole utterance's audio in memory. The other choice, the speech root reading its hosts' pipes itself, changes which thread runs which work, and is the second question under "Open".
- **Late frames are dropped.** A frame naming an output generation that is not current is dropped, its `ReadOn` with it, so the host's pipe drains. A cancelled generation still owes its `Done`, which the host link counts (section 7).
- The audio thread's playback events come to the speech root through the device-events thread. The mixer reports, for the speech source, `Started`, `Heard`, `Mark`, `Finished` (the generation's last frame played) and `Unplayable` (the device reopened in another format, so frames already converted cannot play); it no longer reports a cancellation, which only the speech root causes and has already accounted for, nor a failure the speech root asked for (Claude, 2026-12-08).

## 7. Hosts and settings

### Hosts

- `Synth` is one value: `Starting { attempt, left, tried }`, `Running { driver, host, applied }`, `Switching { running, to }`, `Failed { tried }`. A start tries the configured synthesizer, then eSpeak NG, then OneCore, each bounded by the host's hang limit, `HANG_TIMEOUT`, for its `Ready` ([containment](containment.md), section 1.5). At `Failed` the speech root posts `NoSpeech` and Core exits with `CoreEnd::NoSpeech`.
- **A host's link** is `Launching`, `Starting { open, deadline }` or `Up { open, owes }`, and an ended host waits in the root's `ending` map as `Ending { deadline }` until Core's shell posts its `Exited`; past its deadline the root posts `EndChild`. `open` is the host's `Open`-shaped obligation, consumed only by `ClosePipe`, as Core's children hold theirs (`crates/verbatim-core-rewrite/src/machinery/links.rs`).
- **What a host owes.** `owes` is `Nothing` or `Owed { since, items }`, the requests written and not yet answered in pipe order (`Speak` until its `Done` or `Failed`, a cancelled generation's `Done`, each `SetSetting` until its `SettingApplied`). A host that has owed something for `HANG_TIMEOUT` with no frame read is ended as hung: the due is in the `Owed` variant, so the root's wait has a timeout only while a host owes (Claude, 2026-12-08). This replaces the hosted driver's judgement, which looked at the time only when a request or a wait was already running.
- **A host's end** while `Up` ends its link and starts the same synthesizer again; the current utterance, if it was speaking there, ends as failed (section 5), and the next waits for the new host. The host's backoff and its fallback to another synthesizer are the extensions phase's ([containment](containment.md), section 1.5).
- **A switch**, from the settings dialog or a profile whose synthesizer differs, cuts everything held, as NVDA's profile switch to another synthesizer cancels speech first (`nvda/source/synthDriverHandler.py` 592 to 599), then starts the new host while the old one runs (`Switching`). At the new host's `Ready` the old one is closed; if the new one cannot start, the old one stays, and the dialog's `Responder` is answered with the failure, as today.

### Settings

- **Two versions, named apart** ([the state plan](../porting/state.md)): `wanted: BTreeMap<ProfileName, Values>`, what the user set in each profile, loaded from `settings.toml` at the root's start and written back through the saver; and the running host's `applied`, each setting an `Applied<T>`: `Accepted(T)`, `Refused { wanted, kept }`, or `Unsupported`, read from the host's `SettingApplied` answers.
- **The profile stack** Core tells by `Profiles(Stack)` is applied as it arrives: the stack's values over the base are compared with `applied`, and each difference is written to the host as `SetSetting`, behind the current `Speak` on the host's pipe, so it applies from the next utterance handed on, queued ones included. NVDA applies a profile's settings to the synthesizer at the switch, on its main thread (`synthDriverHandler.py` 600), with the same effect on speech already queued. A stack whose synthesizer differs is a switch, above.
- **The settings ring** is `Ring { At(SettingId) }` over the running synthesizer's settings, never "none"; a synthesizer with none answers NVDA's "no settings" message. A `Ring` step moves or changes the setting, writes the new value into the top profile of the stack told and to the host, and speaks NVDA's message, the setting's name and value (`nvda/source/globalCommands.py` 538 to 544), as the utterance Core minted, at `Normal` priority, with its one `Ended`. Reason (Claude, 2026-12-08): the speech root owns the values, so the words that report one are made where the value is; Core still mints and awaits every utterance, and asks nothing.
- **The settings dialog** posts each request with a `Responder` (`crates/verbatim-model/src/protocol/responder.rs`), whose drop unanswered answers it as gone. `Set` applies a value to the host without saving it, so a slider is heard as it moves; `Commit` saves the applied values into the top profile; `Revert` writes the wanted values again. The dialog reads only what its answers carry, so no view of the root's state is shared.

## 8. The device

- **The device lost mid-utterance** is the mixer's, as today: it rewinds to what had played and reopens on the system's notice. Reopened in the same format, playback goes on with nothing for the speech root to do. Reopened in another format, the mixer reports the current generation `Unplayable`, and the speech root hands the utterance on again from its last mark under a new generation, as an interrupted one resumes (Claude, 2026-12-08). Reason: the device, not the utterance, failed, so the user hears the sentence rather than losing it.
- **No device** (none present, or the default held in exclusive mode): the mixer holds every source, playing nothing, until a notice that a device is available, in place of today's real-time silence, which made speech look heard (`crates/verbatim-audio/src/fallback.rs`), as the product phase's first audio item asks ("never falling back to silence"). The current utterance stays current and its marks wait, so say-all waits rather than races through the document; a key still cuts.
- **Stalls** of the audio thread in the driver are measured as the guardian's design says, every call into the audio client and every wait for the device's buffer event while a stream plays timed, and a watch of that thread is designed only if the measurement shows stalls (Dickson, 2026-12-08). The speech root adds no watch of its own.
- Under `VERBATIM_TEST_AUDIO=null` the silent device is the device, as today, its events made as Windows events so the room wait works the same.

## 9. Speech in each sequence this design changes

Each gives what Core says, what is heard, and NVDA's speech beside it where it differs.

1. **A press's cancel racing the current utterance's end.** "OK button" is current and plays its last frame as the user presses Down Arrow. If the device-events thread's `Finished` is taken first, "OK button" ends completed and the press cuts nothing; if the press is taken first, it cuts "OK button", whose last frames are discarded and whose `Finished` arrives late and is dropped. Either way "OK button" is heard to its end or within one mixer pass of it, Core gets one `Ended`, and the list item Down Arrow reaches is spoken next. NVDA's cancel is likewise queued behind what is already playing.
2. **A press while its predecessor's job is still speaking.** Down Arrow (press 5) moves to "Apples"; Down Arrow (press 6) comes before Core's `Say` of "Apples" reaches the root. The hook's cancel of press 6 arrives first, so the `Say` with `latest_key` 5 is dropped as it arrives, with `Ended`, and only "Bananas" is heard. NVDA runs press 6's cancel behind press 5's script, so "Apples" is cut at once: the same.
3. **Focus A, then B, then A again before A's first announcement plays.** B's commit drops A's first announcement; A's second commit drops B's; the second A announcement is heard, once. NVDA finds A's first announcement valid again at its turn and speaks it. The difference is approved (Dickson, 2026-12-08; [the focus parity entry](../parity/focus-events.md), "When speech is cut off").
4. **The focus moves while its announcement plays.** "Name edit" is current when the focus moves to "Password edit": Core's commit sends `DropStaleSpeech([name])`, the root cuts it, and "Password edit" is heard. NVDA's `removeCancelledSpeechCommands` cuts the utterance being spoken the same way (`manager.py` 565 to 580).
5. **`DropStaleSpeech` naming an utterance already ended.** "Name edit" plays to its end; its `Ended` is on its way to Core when Core's commit, made before Core took the `Ended`, names it. The root holds no such utterance and does nothing; Core removes its record at the `Ended`. Nothing is heard twice or lost.
6. **A `Now` notification during say-all.** Say-all's chunk "The quick brown fox. It jumps." is current, its mark at "It" reached. A `Now` "Download complete" cuts it; "Download complete" is heard; the chunk goes back to the front of the `Normal` queue from that mark, and "It jumps." is heard, then say-all reads on. NVDA resumes the interrupted queue from its last index (`manager.py` 404 to 411).
7. **A profile switch during say-all.** Say-all starts, and Core's stack gains the say-all profile, whose rate is 80: `Profiles` reaches the root before the first chunk's `Say`, and the first chunk is heard at that rate. If the say-all profile names another synthesizer, the switch cuts what is held, here nothing but speech said before say-all began, and the first chunk waits for the new host's `Ready`. Say-all's stack ends with the job of the last chunk's end mark, so the last chunk is heard whole before the stack changes back, as NVDA delays its trigger's exit to a callback after the last speech (`nvda/source/speech/sayAll.py` 394 to 407). A `Now` arriving meanwhile is said under the say-all stack, since NVDA's say-all trigger is entered globally rather than in a priority's queue (`sayAll.py` 246).
8. **The device lost mid-utterance.** Headphones are unplugged while "Downloads folder" plays. The mixer reopens on the speakers; in the same format the rest of the word plays from where it was; in another format the utterance is handed on again from its start, it having no mark, and "Downloads folder" is heard whole. With no device left, nothing is heard until one arrives.
9. **A host crash mid-utterance.** The host ends while "Line 3 of the document" plays; the utterance's audio already in the lane plays, and it ends as failed with its last mark, so say-all reads the next chunk, which waits for the restarted host.
10. **Shift, then a focus change.** Shift pauses "Documents folder"; the focus moves and Core says "Pictures folder": the `Say` arrives while paused, so the root cuts "Documents folder", ends the pause and speaks "Pictures folder". NVDA's `speak` cancels while paused the same way.
11. **A ring step.** NVDA+Control+Up Arrow: the press cuts what is held, Core mints an utterance and sends `Ring` with step `Increase`; the root raises the rate and says "rate 55". NVDA's script says the same (`globalCommands.py` 538 to 544).

## 10. What the types hold

The patterns are this week's (Claude, 2026-12-08): a lifecycle is one enum whose variants carry only what is valid in them; an obligation is a value consumed by its one discharge, whose drop is the answer or the defect, as `Open` and `ClosePipe` are; a thread's confinement is a `!Send` value, as `MayBlock` and `NotSend` are; a child is held as one `Kept`, by Core's shell; the hook's outputs are `KeyPorts`; an overlapped read is an `InFlight`; and a lock, where one stays outside the root, is a `CheckedLock`. The speech root takes no lock. Types are plain enums and structs, with no generic associated types and no emulated higher-kinded types, and the tests are scripted, never generated.

### Lifecycles

```rust
struct SpeechRoot { queues: Queues, output: Output, fence: KeySeq, synth: Synth, ending: BTreeMap<HostNumber, Ending>, settings: SpeechSettings, theme: ActiveTheme, lane: SpeechLane, source: SourceControl, _not_send: NotSend }
struct Queues { normal: VecDeque<Waiting>, next: VecDeque<Waiting>, now: VecDeque<Waiting> }
struct Waiting { end: UtteranceEnd, sequence: SpeechSequence, from: FromMark }
enum FromMark { Start, After(SpeechMark) }
enum Output { Silent, Speaking(Current), Paused(Current) }
struct Current { end: UtteranceEnd, priority: Priority, generation: OutputGeneration, from: FromMark, sequence: SpeechSequence, reached: Reached, feed: Feed }
enum Reached { None, Mark(SpeechMark) }
enum Feed { Synthesizing, Held { frame: PcmFrame, read_on: ReadOn, room: RoomWait }, Synthesized }
enum Synth { Starting(Attempt), Running(Running), Switching { running: Running, to: Attempt }, Failed { tried: NonEmpty<(SynthId, StartError)> } }
struct Attempt { trying: SynthId, left: Vec<SynthId>, tried: Vec<(SynthId, StartError)>, link: Link }
struct Running { driver: SynthId, link: Up, applied: BTreeMap<SettingId, Applied<SettingValue>>, ring: Ring }
enum Link { Launching(HostNumber), Starting { open: HostOpen, deadline: Due }, Up(Up) }
struct Up { open: HostOpen, owes: Owes }
enum Owes { Nothing, Owed { hung_at: Due, items: NonEmpty<Owed> } }
enum Owed { Speak(OutputGeneration), Drain(OutputGeneration), Setting(SettingId) }
struct Ending { deadline: Due }
```

- `UtteranceEnd` is the obligation to post one `Ended`: `end(self)` posts it, `complete(self, last)` posts the last mark if unreached and then it, and `mark(&self, mark)` posts a mark while it lives. Its drop anywhere else posts `Ended` and logs a defect, so the answer is never lost. Each held utterance holds exactly one, in `Waiting` or `Current`.
- `ReadOn` is the obligation to let the shell I/O thread read a host's next frame: its drop posts `ReadControl::Next(generation)`.
- `RoomWait` owns one armed thread-pool wait; its drop cancels it and waits for a running callback, which only posts, as the protocol's thread-pool wait does.
- `HostOpen` is the host's open pipe, discharged only by `ClosePipe`, its drop handing its number to a stray that ends the host and logs a defect, as Core's `Open` does.
- The ducking state, `WaitingForDuck`, the per-priority `preempted` map and `Source` of the state plan are not in this build: ducking is the configurability phase's, resumption is a queue entry, and Remote is its own phase (Claude, 2026-12-08).

### States: invalid values a type can still hold

| Type | Invalid value it can hold | Why no type removes it |
|---|---|---|
| `Queues` | an utterance in two queues, or twice in one | each `Waiting` owns its `UtteranceEnd`, which is not `Clone`, so a second copy cannot be made; the queue's position is not a type |
| `Current.reached` | a mark the sequence does not hold | marks come from the audio thread, another thread, and are parsed against the sequence as they arrive: one not in it is a late event of the same generation, which cannot occur, and is logged as a defect |
| `Owes::Owed.items` | an order unlike the pipe's | the pipe's order is the host's; the host answering out of order is a malformed host, ended as such |
| `fence` | older than a `latest_key` Core stamped | the two are written by two threads, the hook and Core, ordered only by the port; section 4 gives why the order holds |
| `Running.applied` | a setting the driver does not describe | the descriptors come from the host's `Ready`, parsed once into the map's keys; a `SettingApplied` naming another is malformed |

### Order

| Rule | What keeps it |
|---|---|
| Every utterance gets exactly one `Ended` | `UtteranceEnd`, consumed by `end` or `complete`, its drop answering (a consumed token) |
| No mark after `Ended`, and the last mark before it | `mark` borrows the live `UtteranceEnd`, `complete` consumes it after posting the mark (a consumed token) |
| The current generation's audio is cut before the next is registered | `hand_on` takes a `Silent` output by value, and only `cut`, which raises the generation first, and the current's end, taken at its last frame's `Finished`, make one (typestate) |
| A cut raises the source's generation before it writes the host's `Cancel` | one function, `cut`, in that order; run-time, inside one function, as the mixer's ordering rule already requires ([verbatim-audio](../../books/dev/src/reference/crates/verbatim-audio.md), "Ordering rules") |
| A `Say` older than the fence is dropped | judged once, in `arrive`; run-time, since the fence is a value from the hook |
| A held frame is offered again before any later frame of its host | `Feed::Held` holds the frame and its `ReadOn`, and no later frame can be read until the `ReadOn` drops (a consumed token) |
| A host's pipe is closed once, and only after its launch | `HostOpen`, made from the `Launched` item and consumed by `ClosePipe` (a consumed token) |
| A profile's values reach the host before the next `Speak` | `Profiles` is applied in the step that takes it, and the host's pipe keeps order; run-time, in turn |
| A switch answers its dialog once | the `Responder`, consumed at the switch's end, its drop answering gone |

### Threads

| Resource | Used on | Blocked on | Dropped on |
|---|---|---|---|
| `SpeechRoot`, its `SpeechLane`, `SourceControl` and `ActiveTheme` | the speech root's thread; `NotSend` | never | the speech root's thread |
| The root's inbox, a completion port | posted from every thread in section 2; taken on the root's thread | the root's thread, in its one wait | at Core's end |
| The audio device: its client, render client, enumerator and notification client | the audio thread, which makes it; not `Send` | the audio thread, in driver calls and its buffer-event wait, the measured stalls | the audio thread |
| `DeviceNotices` | the system's notification threads call `notify`, which never waits | never | the audio thread |
| The outbound ring and the room event | the audio thread pushes and sets; the device-events thread pops; the thread pool waits on the room event | the device-events thread, on its own event; the thread pool | the mixer's drop |
| `RoomWait` | the root's thread arms and cancels; the callback runs on a pool thread and only posts | the root's thread, only for a running callback to return | the root's thread |
| `ReadOn` | made on the shell I/O thread, moved to the root's | never | the root's thread, posting to the shell I/O thread |
| A host's process and job | Core's shell thread, as one `Kept` per child | never | Core's shell thread, at its `Exited` |
| The `Responder` of a dialog request | made on the GUI thread, answered on the root's | never | the root's thread |

### Lifetimes

| Resource | Owner | Ends |
|---|---|---|
| An utterance | the root, in a queue or as current | at its cut, its drop by the fence, its completion or its failure |
| An output generation | `Current` | when the next is handed on, or at a cut; its late events are dropped after |
| A held frame and its `ReadOn` | `Feed::Held` | at the next `Room` that takes it, or the generation's end |
| A room wait | `Feed::Held` | at its `Room`, or its drop |
| A host's link | `Synth` | at its end, a switch's close, or a hang; then `Ending` until its `Exited` |
| A host process | Core's shell, as a child of the speech root | at its exit, or with Core |
| The mixer and its threads | the speech root, from its start | at Core's end |
| The latency records | the root ([logging and latency](logging-latency.md), section 6) | at each record's `Done`, or the ring's bound |

### Failures

Each is parsed once into a variant naming the miss; none is defaulted.

| Failure | Parsed into | What it becomes |
|---|---|---|
| `LaunchFailed` for a host | `StartError::Launch(io::Error)` | the next synthesizer is tried; none left is `Synth::Failed` |
| A host's `Unavailable(reason)` | `StartError::Unavailable(reason)` | the same |
| No `Ready` within `HANG_TIMEOUT` | `StartError::Silent` | the host is ended, the next tried |
| A host's `Failed(generation, reason)` | `Synthesis(reason)` for that generation | the utterance ends as failed, its last mark posted (section 5); logged at warning |
| A malformed or out-of-turn frame | `HostEnd::Malformed` | the host is ended, as at a crash |
| A host owing for `HANG_TIMEOUT` | `HostEnd::Hung` | the host is ended with `EndChild` |
| A host's exit | its exit code, parsed by Core's shell into `ChildEnd` | logged with the code; the link ends; the same synthesizer starts again |
| A write to a host's pipe failing | `HostEnd::PipeClosed` | the same as its exit, which follows |
| The device reopened in another format | `Played::Unplayable` | the current utterance resumes from its last mark |
| No device can be opened | the mixer's open outcome, as today's notices keep it | the source is held; logged once per failure kind |
| A device write or wait failing | the mixer's `AudioError` | rewind and reopen, as today |
| Arming a room wait failing | `io::Error` | logged on the defect target; Core ends with `CoreEnd::Defect`, since speech would stop for good |
| A post to Core's inbox failing | `io::Error` | Core's process is ending; the root ends |
| A theme sound that cannot be decoded | `ActiveTheme`'s problems, as today | spoken instead, logged |

### One answer path per request

- **An utterance**: its `UtteranceEnd`, above.
- **A host's request**: each is an `Owed` in pipe order, answered by the host's frame or, at the host's end, all at once: a `Speak` fails its utterance, a `SetSetting` leaves its setting as it was applied.
- **A dialog request**: its `Responder`.
- **`Latency`**: its reply token, as the logging design gives it.
- **A launch**: Core's shell answers `Launched` or `LaunchFailed` once, as its launch `Reply` does today.

### No path only a bug could reach

The remaining checks each guard a value from another thread or process: a late event of an older generation, a `DropStaleSpeech` id already ended and a `Room` after its frame was taken are real orders, taken by ordinary arms; a mark outside its sequence and a host answer out of pipe order are the two defects, the first logged and the second ending the host. The mixer's report of a cancellation, which only the speech root can cause, is removed from the speech source's events rather than checked.

## 11. The replaced code, mapped

Read from the public items of `crates/verbatim-speech`, `crates/verbatim-audio`, `crates/verbatim-audio-wasapi`, `crates/verbatim-synth-hosted`, `crates/verbatim-synth-host` and `crates/verbatim-synth-capture`, and from every use of them in `crates/verbatim-app`, `crates/verbatim-gui`, `crates/verbatim-input-windows`, `crates/verbatim-replay`, `crates/verbatim-scenario-replay` and `xtask`. The audio, WASAPI and synthesizer crates and speech's driver contract, escapes and theme presenter are kept after their check ([the product phase](../roadmap/product.md), "The work"); what this design changes in them is listed.

### Inputs

| What the old code takes | Where | Maps to |
|---|---|---|
| `SpeechManagerConfig`: registry, initial synthesizer, settings store, mixer builder, observer, theme, inbox | `manager.rs` 115 | the root's start: the speech section and theme read by Core's shell, the audio mode, the recording path, the section writer |
| `SpeechManager::speak` with `Utterance { trace_id, priority, segments, source, validity, say_all }` | `manager.rs` 427 | `Say`: `trace_id` in `path`; `segments` as `speech`; `say_all`, which the theme's option for sounds during say-all reads, as a field of `Say` (asked under "Open"); `validity` gone, Core judging stale speech; `source` with the positional sound item of the configurability phase |
| `SpeechPriority::{Interrupt, Next, Queued}` | `verbatim-model` | `Priority::{Normal, Next, Now}`; `Interrupt` is Core's `StopAllSpeech` then a `Say` |
| `speak_for_key(utterance, KeySeq)` | `manager.rs` 450 | `Say.latest_key` and the fence |
| `after_queued(done)`, which answers the harness's barrier | `manager.rs` 437 | Core's own accounting: the idle report waits for every `Ended` (the rewrite's design, "What each ask means") |
| `play_earcon`, `play_earcon_heard` and `EarconHeard::wait_until`, the exit sound | `manager.rs` 524 to 651 | the roadmap: sounds outside an utterance arrive with the progress bar's beeps ([the product phase](../roadmap/product.md), the class `ProgressBar`) and the earcon re-mix; their message is asked under "Open" then |
| `themes()`: `ThemeHandle` get, set, set options | `theme.rs` | the dialog's `Theme(ActiveTheme)`; the presenter stays |
| `SpeechControl::cancel`, `cancel_through`, `is_open`, `toggle_pause`, `drop_expired(FocusNow)` | `manager.rs` 203 to 250 | `StopAllSpeech`; `Pressed(KeySeq)`; nothing, since a port post that fails means the process is ending; `TogglePause`; `DropStaleSpeech` |
| `QueueItem::cancel_through`, `toggle_pause`, `cancels_through`, `speaks`, and the hook's `Poster<QueueItem>` | `inbox.rs`; `crates/verbatim-input-windows/src/ports.rs` | the root's input type, posted by `KeyPorts`; `xtask/src/ownership.rs`'s hook rule names it in place of `QueueItem` |
| The `SpeechPostRefused` fault point | `crates/verbatim-faults/src/lib.rs` | no longer needed: a post refused by the port is the process ending, which no test of speech can reach in the root |
| `SpeechSettingsHost`: `synthesizers`, `active_synthesizer`, `switch_synthesizer(SwitchDone)`, `setting_descriptors`, `setting`, `set_setting(change)`, `commit`, `revert`, `answer_to` | `lib.rs` 99 | the dialog's requests, each with its `Responder`; descriptors and values only in answers |
| `SpeechSettingsStore::saved` and `persist(synth, chosen, values)` | `host.rs` | `wanted`, loaded at start, and the saver's section writer (`crates/verbatim-app/src/saver.rs`); `chosen` as the configured synthesizer in the section |
| `settle(deadline)`, at exit | `manager.rs` 607 | nothing: every commit is posted to the saver at once, and the saver flushes at its exit |
| `SynthRegistry` and `SynthFactory`, the capture synth registered under `VERBATIM_TEST_AUDIO=null` | `registry.rs`; `crates/verbatim-app/src/main.rs` 683 to 803 | the root's list of host synthesizers, eSpeak NG and OneCore; the in-process capture synth is no longer registered, since the end-to-end suite speaks through eSpeak NG ([verbatim-synth-capture](../../books/dev/src/reference/crates/verbatim-synth-capture.md)), and stays for the driver contract's tests |
| `VERBATIM_TEST_AUDIO=null` | `crates/verbatim-app/src/main.rs` 703 | parsed once by Core's shell into the audio mode, the silent device |
| `VERBATIM_RECORD_AUDIO=<file>`, writing the WAV and its `.start` file | `crates/verbatim-app/src/main.rs` 594 | the same tap, given to the mixer the root builds |
| `RUST_LOG` and `logs\<pid>\synth-<id>.log` for a host | [verbatim-synth-host](../../books/dev/src/reference/crates/verbatim-synth-host.md) | the same, set by Core's shell's launch with the logging design's one setup |
| `--pipe-in`, `--pipe-out`, `--synth` on the host's command line | `crates/verbatim-synth-host/src/lib.rs` | the same, given by Core's shell's `Launch` |
| `espeak-ng-data` beside the host | the same | unchanged |
| Settings keys `[speech] synthesizer`, `[speech.synth_settings.<synth>]`, `[theme]` id, sound volume, say-all sounds, speaking sounded indications | `crates/verbatim-config/src/lib.rs` 133 to 165 | unchanged, read into `wanted` and the theme; profiles add their own sections when the configuration's profiles are built |
| `xtask warm-speech` | `xtask/src/main.rs` | unchanged: it activates the Windows speech platform without Verbatim |

### Outputs

| What the old code gives | Who relies on it | Maps to |
|---|---|---|
| `SpeechEvents::utterance_queued(text)`, `audio_started`, `audio_heard`, `synthesis_started`, `synthesizer_audio`, `synth_timing`, `audio_to_mixer` | the latency ledger (`crates/verbatim-app/src/latency.rs`) | the root's latency records, from its own inputs ([logging and latency](logging-latency.md), section 6) |
| `mark_reached` | old Core's say-all, as `QueueInput::MarkReached` | `SpeechProgress::Mark` |
| `marks_cancelled`, `marks_failed` | old Core, as `UtteranceCancelled` and `UtteranceFailed` | `Ended` alone, and `Ended` after the last mark (section 5) |
| `utterance_ended(UtteranceEnding)` | the ledger; the control plane's `SpeechEnded` | the control plane frame, posted by the root with how it ended; `Ended` to Core |
| `sound_played`, `speech_paused` | the control plane's report of sounds; the ledger | the root, as it plays a sound or pauses |
| `Frame::Speech`, `SpeechStarted`, `SpeechEnded` to control-plane clients, the end-to-end harness among them | `crates/verbatim-control/src/server.rs` 1124 to 1152 | the same frames, a public contract unchanged, posted to the control plane's thread rather than broadcast under its lock |
| The GUI's `Lane` to the events' source, for the theme panel's previews | `crates/verbatim-app/src/themes.rs` | kept: made with the mixer, moved to the GUI thread |
| The `SpeakToken`, one speaker | "Only the reducer speaks" | Core alone mints utterances; the root is the only producer on the speech lane |
| Threads `verbatim-speech-queue` and `verbatim-synth` | thread priorities, the ownership check | the speech root's one thread |
| The mirror of descriptors and values, read by the GUI under a lock | `crates/verbatim-speech/src/host.rs` | gone: answers carry them |
| `HostedSynth`: lazy host start, the resend to a new host of an utterance whose host died before relaying any of it, `HANG_TIMEOUT` judged when a request or wait runs | `crates/verbatim-synth-hosted/src/lib.rs` | host links in the root; the resend is not needed, since the shell's exit wait tells the root of a host's end at once and a new host starts before the next utterance; the hang judged by a due |
| The mark fallback, splitting a sequence for a driver that cannot place marks, and the pitch fallback for one that cannot change pitch | `crates/verbatim-speech/src/manager.rs`, "Mark fallback" and "Pitch changes" in the crate guide | the extensions phase's synthesizer contract suite: no built-in driver needs either, both placing marks and changing pitch themselves |
| `SourceControl`, `SpeechLane::write` blocking on room, `Fallback` to real-time silence, `PlaybackEvent::Ended(Cancelled or Failed(String))` | `crates/verbatim-audio` | `SourceControl` kept; `offer` in place of the blocking write; no silence fallback (section 8); `Finished` and `Unplayable` |
| `Mixer::format` and `underruns` mirrored into atomics, the running and ran-dry flags | the skeleton's kept-crate check | that check's fixes, unchanged by this design |

What other code relied on each deleted part is covered by a test that passes on the old code first: the fence (`a press's speech arriving after the next press's cancel is dropped`), the one ending per utterance, a mark's job run when the voice skips a mark, a failed utterance letting say-all read on, and the pause ended by a cut, each written against today's manager before it goes (section 12).

## 12. Tests

Chosen from the rewrite's three kinds ([the rewrite's design](rewrite/design.md), "Three kinds of test"), each scripted.

- **Unit tests of the root**, logic that needs no recording, over the root stepped with a scripted host and the real mixer on the scripted device of `crates/verbatim-audio/tests/mixer.rs`, with exact postconditions after each step: each sequence of section 9; a `Now` behind a `Now`; a `Next` behind the current; a cut while a frame is held, its `ReadOn` and room wait dropped; late `Finished`, `Mark` and `Pcm` of an old generation dropped; `DropStaleSpeech` of a queued, a resumed and an ended utterance; the fence at its boundary, `latest_key` equal to it kept; a host hung while owing, ended at its due and at no other wake; a switch that fails keeping the old host; `Profiles` writing only the differences; the ring at each step and with no settings. Each check is first run against a case broken on purpose: a second `Ended`, a mark after `Ended`, a `Say` older than the fence spoken.
- **Replay tests** over recordings of real applications: the root runs in the replay behind Core, its output with its cuts compared with NVDA's delivered speech, as the rewrite's design compares the two streams ("Comparison"). The recordings this design leans on: Notepad's caret keys typed fast, File Explorer's focus steps, a say-all in Notepad interrupted by a `Now` notification, and Shift during speech.
- **The real-API matrix**: WASAPI on a real device, a write after the device is removed, a reopen in another format, and the default held in exclusive mode; the thread-pool wait on the room event; eSpeak NG and OneCore in their hosts, with a cancel during synthesis and a crash.
- **End-to-end scenarios**: a key cutting speech in Notepad; say-all interrupted by a notification and resumed; Shift's pause and a focus change; the synthesizer switched in the settings dialog while speaking; a host killed mid-utterance.

Measured at the build: key press to first audio, against today's; the gap between two utterances with eSpeak NG and OneCore, since one current utterance hands the next on only at the last's end, with handing on early added only if the gap misses a budget; the speech root's wakes per second of speech, and the shell I/O thread's added wake per host frame; the audio thread's driver calls and buffer waits, as the guardian's design says.

## 13. Costs and size

- **Speech path**: per utterance, one post to the root and one write to the host, as today. Per host frame, one post from the shell I/O thread, and one post back to it from `ReadOn`'s drop, where today's synth thread read the pipe itself. While a frame is held, one thread-pool callback and one wake of the root per room. Per mark and per ending, one hop more than today: the device-events thread posts to the root, which posts to Core, where today it posted to Core directly. No lock.
- **Idle**: none. The root's wait has a timeout only while a host is starting, owes an answer or is ending.
- **Memory**: one held frame per host at most, and the lane's capacity, as today.
- **Size**: NVDA's lines for this behaviour are about 1,681: `speech/manager.py` 773, `speech/priorities.py` 32, `synthSettingsRing.py` 240 and `synthDriverHandler.py` 636. Verbatim's estimate before the build is about 1,850, a ratio of about 1.1, a figure and not a gate; today's `manager.rs` and `HostedSynth` alone are 2,371.

## 14. Limitations

- One current utterance adds the host's start to each gap between utterances, as NVDA has it; the measurement above decides whether that stays.
- A panic on the speech root or the audio thread restarts Core, about a second of silence, as [containment](containment.md) says; the utterance in progress is lost.
- With no audio device, speech waits silently, and nothing tells the user why until a device arrives.
- A host that crashes on one text crashes again at its next utterance; backoff and fallback are the extensions phase's.

## 15. Tables

### Facts

| Fact | Owner and one writer | Readers |
|---|---|---|
| Queued, current and resumed utterances | the root | the root |
| Each utterance's ending, once | the root, by its `UtteranceEnd` | Core's reducer |
| The fence | the root, from the hook's `Pressed` | the root, at each `Say`'s arrival |
| The output generation | the root | the root, against the audio thread's events and the host's frames |
| Playback's position: what has played, each mark reached | the audio thread | the root, through the device-events thread |
| Speech settings wanted per profile | the root | the root; the saver, through the section writer |
| Settings applied by the running host | the root, from the host's answers | the root; the dialog, through its answers |
| The ring's position | the root | the root |
| The profile stack sent, in flight or applied | Core's reducer, `told_stack`, as the protocol has it | Core's reducer, to send a changed stack once |
| The profile stack in force for speech | the root, from each `Profiles` it takes | the root, to merge the wanted values and to name the profile a ring step or a commit writes |
| Each host's link | the root | the root |
| Each host's process and job | Core's shell, as a child it launched for the root | Core's shell |
| The active theme | the root, from the dialog's `Theme` | the root's presenter |
| The latency records | the root | the control plane, through `Latency` |

No fact is held twice, checked by grep of the code this replaces: the old mirror (`crates/verbatim-speech/src/host.rs`) and the queue thread's copy of where the focus is (`FocusNow` in `manager.rs`) have no counterpart. The two stacks are the committed and in-flight versions the design principles name apart: they differ while a `Profiles` item is in the root's inbox, and each rule judges only its own.

### Decisions made outside Core's running job

| Decision | Where | Facts | Sees them, in order? |
|---|---|---|---|
| Drop a `Say` older than the fence | the root | the `Say`'s `latest_key`; the newest press's cancel | yes: the hook's post precedes Core's `Say` on the one port |
| Hand on the next utterance, and which | the root | its queues; the current's end | yes: its own |
| Interrupt and resume for `Now` | the root | its queues; the current's priority and last mark reached | yes: the mark is the audio thread's, posted before any later event of the generation |
| Cut by `StopAllSpeech`, a press or `DropStaleSpeech` | the root | the items, in port order; Core judged staleness at its commit | yes |
| Resume after the device's format change | the root | the mixer's `Unplayable` for the current generation | yes |
| A host is hung, or has ended | the root | what it owes and since when; `Exited` from Core's shell | yes |
| Start, switch or fall back to a synthesizer | the root | `Launched`, `Ready`, `Exited`; the stack's synthesizer; the dialog's request | yes, in the order posted |
| Read a host's next frame | the shell I/O thread | the `ReadOn`'s drop | yes: the token is the only path |

### Mechanisms added to save calls, wake-ups or time

None. `ReadOn` and the room wait carry today's backpressure, which keeps memory bounded, not time. Handing an utterance on ahead of playback, today's mechanism for time, is removed until a measurement asks for it.

### Lifecycle states added and removed

- Added: `Output` as one value; `Feed` with its held frame; the host link with what it owes; `Synth::Switching`; `UtteranceEnd`, `ReadOn`, `RoomWait` and `HostOpen` as obligations.
- Removed: the queue thread's and the synth thread's states, the lanes' per-priority states, the cancel generation's shared state, the waiters, the settings mirror, the copied focus, the per-utterance validity, the hosted driver's draining set, and the state plan's `preempted` map, `WaitingForDuck` and `Ducking`, and the invariant on `Preempted`.
- Timers: a host's start deadline, its hang due while it owes, and its ending deadline; each held in the variant that needs it.

### Test tools

- **The scripted host** can answer in any order its script says, which a real host cannot: so its script is written only from the host protocol's order (a `Speak`'s frames, then `Done` or `Failed`; a cancel's `Done`), and the root ends a host that breaks it. It cannot produce a real engine's timing or a native crash, which the real-API matrix covers.
- **The scripted device** of the mixer's tests plays in steps the test sets, so it can produce a device faster or slower than any real one, which changes only timing; it cannot produce a driver's stall, which the measurement covers.
- **Replay** runs the root against a stand-in synthesizer whose speech takes a time the recording's NVDA speech shows; it cannot produce a host crash or a device loss, which the unit tests and end-to-end scenarios cover.

## Decided

Recorded as Claude's (2026-12-08), for Dickson to reverse: one current utterance, the next handed on only at the last's end, until a measurement asks for more; resumption as an entry at the front of its queue, in place of the `preempted` map; a failed utterance posting its last mark before `Ended`; the fence judged at arrival only; a profile's values applied as `Profiles` arrives; the ring's words made by the root for Core's utterance; the device's format change resuming the current utterance; no silence fallback outside `VERBATIM_TEST_AUDIO=null`; the mixer reporting `Finished` and `Unplayable` only; `ReadOn` and the room wait for backpressure; a host's hang judged by a due; no resend after a host's death; the capture synth left out of Verbatim's own list; ducking, `Source` and earcons left to their phases.

## Open

Each is a decision of the kind Dickson takes ("Who decides"). The rest of the design does not wait on them.

1. **The speech root's messages beyond the four walked through** (a new kind of request in Core's speech boundary). `Say` gains `priority` and `say_all`, which the theme reads; `Ring` is a new kind of item carrying an utterance Core minted; the dialog's requests and `Latency` reach the root directly. Options: (a) as designed; (b) `Ring` as a request whose reply Core speaks, which adds a reply and a wait to Core; (c) no `Ring`, the ring commands held back until the settings rows. Recommended: (a), since it adds no reply or wait to Core and every utterance keeps its one `Ended`.
2. **Who reads a synthesizer host's pipe** (which thread runs which work). Options: (a) the shell I/O thread, as change 11 says, pacing each `Pcm` frame with `ReadOn`, one more post per frame; (b) the speech root, reading its hosts' pipes on its own port and reading on only when the lane has taken the frame, with no `ReadOn` and one hop less per frame, today's pacing exactly. Recommended: (b), since it removes a token and a wake per frame and keeps the host's pacing in the one thread that writes the lane; the design is written for (a) until Dickson decides.
3. **The settings-file key that turns off dropping stale focus speech**, NVDA's `cancelExpiredFocusSpeech` (a public contract; [the product phase](../roadmap/product.md), its setting row, asked by 2026-12-20). Options: (a) no key, always dropping, as Verbatim does today; (b) a boolean, on by default, under which Core sends no `DropStaleSpeech`; (c) NVDA's three values, default, on and off. Recommended: (b): NVDA's behaviour in Verbatim's form, with nothing in the speech root.
