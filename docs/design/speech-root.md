# The speech root

The design for the speech root, in [the product phase](../roadmap/product.md) ("Speech and audio"), over the rewrite's records ([the state plan](../porting/state.md), "The speech root") and the speech boundary of [the protocol's design](protocol.md), change 11. It decides how the speech root orders, hands on, cuts, resumes and ends utterances, how it feeds the audio thread from a synthesizer host without waiting, how it starts, replaces and judges hosts, how it plays sounds outside an utterance, and how it holds the speech settings. What a panic does is [containment](containment.md)'s, section 1.5; why the audio thread carries no watch is [the guardian](guardian.md)'s, section 6. Nothing here is built.

Terms used here:

- **Speech root**: one thread in Core's process that owns everything said from Core's `Say` to the audio thread, the sounds played outside an utterance, and the speech settings.
- **Utterance**: one `Say` of Core's, named by the `UtteranceId` Core minted.
- **Handed on**: written to the synthesizer host and registered in the speech lane. Several utterances can be handed on at once; the first of them is the one playing.
- **Output generation**: the number the speech root gives each handing-on of an utterance, or of its rest after a mark. The host's requests and frames, and the speech lane's registrations and events, are keyed by it, so an event of an earlier handing-on of the same utterance is told apart and dropped.
- **Cut**: the speech root ending utterances before they are heard to their end.
- **Requeue**: taking every handed-on utterance back into the fronts of its queues, each from its last mark reached, with the audio already handed on cut.
- **Fence**: the newest key press whose cancel the speech root has taken.
- **Host**: a synthesizer host process, `verbatim-synth-host.exe` until the extensions phase, launched by Core's shell for the speech root.

## The problem

Today's speech pipeline (`crates/verbatim-speech/src/manager.rs`) runs a queue thread and a synth thread with shared locks (its cancel state, utterance counter, waiters and theme lock), per-priority lanes that let two lanes be speaking at once, and an observer whose callbacks run on three threads. It judges stale focus speech at each utterance's turn from a copy of where the focus is, and dropping one stale utterance handed on ahead stops every utterance handed on after it. ADR 0007 ("The speech root") replaces it with one root that has no shared locks, and Dickson ruled that stale focus speech is dropped at each focus commit, by Core (2026-12-08).

## 1. What this design covers

From the product phase's "Speech and audio" list: the speech root itself (its first item), with one record per utterance and one form of cancel; the audio device's containment, its first build (section 8); handing on again the still-valid utterances when one handed on has expired (Dickson, 2026-10-29); the interrupting priority that resumes; dropping stale focus speech at each commit; and the start and exit sounds and every other sound played outside an utterance, which the skeleton phase requires of the shell (`docs/roadmap/skeleton.md`, "The start and exit sounds", Dickson, 2026-12-08). Left to their own items: the long utterance's piece size and OneCore's first activation, decided later from measurements (Dickson, 2026-12-08); the audio stream kept awake; the earcon re-mix; device choice; ducking, which waits for UIAccess ([the configurability phase](../roadmap/configurability.md)); the speech-text stage for translators; and Remote's speech.

## 2. Threads

- **The speech root** runs on its own thread in Core's process at `Highest` priority, as the threads that move messages do (Claude, 2026-12-08). It waits on its own completion port, a `RootPort` as Core's is (`crates/verbatim-process/src/link.rs`), which carries its inbox and the read ends of its hosts' pipes. Every call it makes returns at once or is posted elsewhere, with one exception, reading a theme's files when the theme changes (section 7). Reason: the hook's cancel must take effect at once, and the guardian judges no stamp of this thread ([the guardian](guardian.md), section 6).
- **The audio thread**, `verbatim-audio`, owns the mixer and the device, as today ([verbatim-audio](../../books/dev/src/reference/crates/verbatim-audio.md)). It is the only thread that calls the audio driver, and the only one that may stall in it; its calls and waits are timed, as the guardian's design measures.
- **The device-events thread**, today's `verbatim-audio-events` delivery thread, takes the audio thread's outbound ring and posts each playback event to the speech root's inbox, with the time the audio thread read.
- **Others that post to the speech root's inbox**, none of them waiting: Core's shell thread (Core's effects, the start and exit sounds, and a host's `Launched`, `LaunchFailed` and `Exited`), the hook thread through `KeyPorts` (a press's cancel and Shift's pause), the GUI thread (the settings dialog), and the control plane's thread (`Latency`).
- **Who reads a host's pipe** is the speech root (Claude, 2026-12-08, provisional until Dickson's walkthrough, since which thread runs which work is his; "Open"). Reason: the root issues a host's next read only once the lane has taken the last frame, so pacing needs no token between threads, and a host's frames and the end of its pipe arrive in one order on one port.

The root's state is one value with a `NotSend` marker, made on its thread, so no other thread can hold it.

## 3. Messages

What the speech root takes and gives. The four of Core's that were walked through with Dickson are marked; the rest are this design's, and their kind is the first question under "Open".

| From | Item | What it does |
|---|---|---|
| Core's shell | `Say { utterance, latest_key, priority, say_all, speech, path }` (walked through, with `priority` and `say_all` added) | queues or drops an utterance (section 4) |
| Core's shell | `Profiles(Stack)` (walked through) | applies the profile stack's speech values (section 7) |
| Core's shell | `StopAllSpeech` (walked through) | cuts everything held |
| Core's shell | `DropStaleSpeech(Vec<UtteranceId>)` (walked through) | cuts the named utterances it still holds (section 4) |
| Core's shell | `Ring { utterance, latest_key, step, path }` | moves the settings ring and speaks the result as Core's utterance (section 7) |
| Core's shell | `Sound { earcon, words, heard }` | plays a sound outside an utterance (section 7) |
| Core's shell | `Theme(ThemeChoice)` | the theme Core's settings name, its id and options (section 7) |
| Core's shell | `Launched`, `LaunchFailed`, `Exited` for its host numbers | moves a host's link (section 7) |
| A host's pipe, on the root's port | each frame of `FromHost`, and the read's end | a host's audio, marks and answers (section 6) |
| Hook, by `KeyPorts` | `Pressed(KeySeq)` | a key press's cancel: cuts everything held and moves the fence |
| Hook, by `KeyPorts` | `TogglePause` | Shift alone: pauses or resumes |
| Device-events thread | `Played { generation, event, at }` | `Started`, `Heard`, `Mark(SpeechMark)`, `Finished` or `Unplayable`, of one output generation |
| Device-events thread | `Room` | the speech lane, seen full, is half free again (section 6) |
| Device-events thread | `Device(DeviceState)` | the device is playing, or unavailable with its reason (section 8) |
| Device-events thread | `SoundEnded(SoundNumber)` | a sound played to its end, or could not play |
| GUI thread | `Describe`, `Switch(SynthId)`, `Set { id, value, change }`, `Commit`, `Revert`, each with its `Responder` | the settings dialog (section 7) |
| Control plane | `Latency(Reply)` | answered from its records ([logging and latency](logging-latency.md), section 6, Dickson, 2026-12-07) |

| To | Item |
|---|---|
| Core's reducer | `SpeechProgress::Mark { utterance, mark, reached }` and `SpeechProgress::Ended { utterance }` (walked through); `NoSpeech(tried)` at `Synth::Failed`, which ends Core with `CoreEnd::NoSpeech` (protocol change 11) |
| Core's shell thread | `Launch`, `ClosePipe` and `EndChild` for its host numbers |
| A host | `Speak { generation, sequence }`, `Cancel(generation)`, `SetSetting { id, value }` |
| The audio thread | registrations, frames, marks, finishes and failures, each of an output generation, through the `SpeechLane`; a sound through the sounds lane; a cut and a pause through the `SourceControl` |
| The GUI thread | the answer to each request, through its `Responder` |
| The saver thread | the speech section of `settings.toml`, through its section writer, which posts and never waits |
| The control plane | the speech frames it fans out today, `Speech`, `SpeechStarted` and `SpeechEnded`, posted to its thread |

**The host's protocol changes key.** Today every request and frame names an `UtteranceId` (`crates/verbatim-speech/src/hosting.rs` 32 to 112); here each names the output generation, so that a resumed utterance's frames are never confused with those of its cancelled earlier handing-on. This is a change to the pipe the extensions phase will type, made inside Verbatim's own two binaries.

**A refused post.** Every inbox here is a `RootPort` inbox: an item goes on the channel first and the wake after, so a refused wake leaves the item waiting for the receiver's next wake, and only a dropped port, the receiver's process ending, gives it back (`crates/verbatim-process/src/link.rs` 98 to 113 and 734 to 745). A `Say` whose wake the port refused is therefore taken at the root's next wake, which the next item, frame or playback event brings, and gets its one `Ended` then. The same holds for the root's posts to Core.

## 4. Order, priorities and handing on

The rules, each NVDA's unless marked:

- **Three queues by priority**, `Normal`, `Next` and `Now`, NVDA's three (`nvda/source/speech/priorities.py` 10 to 32). The next utterance handed on is the front of the highest non-empty queue (`nvda/source/speech/manager.py` 438 to 446).
- **Handing on ahead of playback.** An utterance is handed on as soon as the host owes no `Speak`, so the next is synthesized while the one before plays, as today's synth thread takes its next job when the last one's synthesis ends (Claude, 2026-12-08, keeping today's behaviour). The handed-on utterances are one list in the order they were handed on, the first of them playing; the list is bounded by the lane's room, since a host whose frames the lane cannot take does not finish its `Speak`. NVDA hands the next utterance to its synthesizer at the last one's end index (`manager.py` 698 to 715), so its gap between utterances includes the synthesizer's start; Verbatim's does not.
- **`Now` interrupts.** A `Now` arriving while the `Now` queue is empty and the playing utterance is of a lower priority requeues every handed-on utterance and hands on the `Now`; a `Now` behind another `Now` waits (`manager.py` 288 to 290). A `Next` never interrupts.
- **Requeue** is one function, used by the `Now` interrupt, by `DropStaleSpeech` naming a handed-on utterance, by a host's end and by the device's format change. It raises the speech source's cut floor past every handed-on generation, writes `Cancel` for each the host still owes, and puts each handed-on utterance back at the front of its own queue, in handed-on order, from where it is: `FromMark::Start`, or `FromMark::After(mark)`, the last mark playback reached. NVDA keeps the interrupted queue's sequences from the last index reached (`manager.py` 404 to 411). So resumption is a queue entry, not a separate record, and the state plan's `preempted` map and its invariant go (Claude, 2026-12-08).
- **A resumed utterance starts with the voice in force at its mark.** Handed on from `After(mark)`, its sequence begins with the parameter commands (language, rate, pitch, volume, inflection) that stood at the mark, read from the sequence before the mark, as NVDA's `_buildNextUtterance` applies "any parameters changed before the preemption" (`manager.py` 452 to 456). It is computed at handing on, so no tracker is kept.
- **Stale speech.** `DropStaleSpeech` ends the named utterances that wait in a queue, and, if it names any handed-on one, requeues the handed-on list, ending the named ones and keeping the rest, so a valid say-all chunk handed on behind a stale one is never cut or spoken twice ([the product phase](../roadmap/product.md), Dickson, 2026-10-29). Names the root no longer holds are ignored: they have ended already.
- **The fence.** A `Say` whose `latest_key` is older than the fence is dropped as it arrives, with `Ended`, unheard. Only at arrival: any press that moves the fence also cuts everything held, so nothing held is older than the fence. Reason: the hook posts a press's cancel to this inbox before it reports the press to Core, and Core's shell posts its `Say` to the same inbox after, so a `Say` said after a press always follows that press's cancel; the fence makes a `Say` said before the press, but arriving after its cancel, end as if it had come first ([verbatim-speech](../../books/dev/src/reference/crates/verbatim-speech.md), "When speech is cut off"; [Keyboard input](../nvda/input.md), "What a key press does to speech"). A `Ring` older than the fence applies its step and ends its utterance unspoken, since NVDA runs both scripts of two fast presses and cuts only the first one's words (`nvda/source/globalCommands.py` 538 to 544).
- **A cut** ends every utterance it names with `Ended` at once: those waiting are removed; the handed-on ones are cut by raising the cut floor and writing `Cancel` to the host. `StopAllSpeech` and a press cut everything held (`nvda/source/speech/speech.py` 217 to 233, `manager.py` 768 to 773). No cut touches a sound outside an utterance, which plays on its own lane, as NVDA's tones and wave files play outside its speech manager (`nvda/source/tones.py`, `nvda/source/nvwave.py` 80).
- **Pause.** Shift alone pauses the playing utterance, its audio and playback events held where they are (`SourceControl::pause`), and resumes it again (`speech.py` 236 to 240). Any cut ends the pause. A `Say` or `Ring` arriving while paused cuts everything first, as NVDA's `speak` cancels while paused (`speech.py` 1159 to 1160). With nothing handed on there is nothing to pause, and Shift does nothing, which a listener cannot tell from NVDA's paused silence, since NVDA's next speech cancels that pause.
- **Rendering.** The theme presenter flattens a `Say`'s segments into the sequence the host speaks as the `Say` arrives, as today's queue thread does.

## 5. Marks and endings

- Each mark of a handed-on utterance is posted to Core as playback reaches it, with the time the audio thread read: `SpeechProgress::Mark { utterance, mark, reached }`. A voice can skip a mark with no text before the next; Core queues every job up to the mark posted (the rewrite's design, "Items"), as NVDA's `_handleIndex` handles skipped indexes (`manager.py` 672 to 680).
- **Every utterance gets exactly one `Ended`**, posted as the utterance stops being held: at its cut, at its drop by the fence, at its completion, or at its failure.
- **An utterance played to its end** posts its last mark, if playback has not reached it, then `Ended`, as NVDA ensures every utterance ends with an index (`manager.py` 293 to 322).
- **A failed utterance** (the host's `Failed`, or a second host end while it was handed on) does the same, so a job waiting on its marks carries on past it, as today's `marks_failed` lets say-all read on (Claude, 2026-12-08). NVDA's say-all moves on only from index callbacks, so a synthesizer that fails mid-chunk stops it; Verbatim's going on is a difference, recorded as pending in the parity ledger at the build.
- **A cut utterance** posts no further mark, only `Ended`.
- **`SpeechStarted`** to the control plane is posted once per utterance, at its first audio, which its latency record holds; a resumed utterance's later starts are not posted again, so the control protocol is unchanged.
- Events of an output generation below the cut floor are late, and dropped.

## 6. Feeding the audio thread

- An utterance is registered in the speech lane under its output generation, then written to the host as `Speak { generation, sequence }`. The root reads the host's pipe on its port. Each `Pcm` frame is converted and offered to the lane; each `Mark` and each sound is placed at the end of the audio written so far; at `Done` the generation is finished in the lane. Leading silence is trimmed before the first write, as today (`crates/verbatim-speech/src/trim.rs`).
- **The lane never makes the root wait.** Its write becomes an offer, which takes what fits and hands back the rest (`SpeechLane::offer` (planned) in place of the blocking `write`). A frame that does not fit is held in the host's link, and no next read of that pipe is issued, so the host's next write waits and its synthesizer pauses in its own push, the host's pipe buffer being 4096 bytes, as today ([verbatim-synth-hosted](../../books/dev/src/reference/crates/verbatim-synth-hosted.md), "Backpressure").
- **Room comes as a playback event.** The audio thread, which alone takes from the lane, pushes one `Room` record to its outbound ring when a pass first leaves at most half full a speech lane or source that an earlier pass saw full; the device-events thread posts it with the others, and the root offers the held frame again and issues the next read. Reason: an offer that hands back a rest leaves the lane full, so the next pass sees it full; the audio thread judges from its own observations, and no thread-pool wait, token or waiter is added (Claude, 2026-12-08). A `Room` with no frame held is dropped.
- **Late frames.** A host's frames arrive on the root's port in pipe order, ended by the read's end, so a frame is never seen after its host's end. A frame of a generation the host owes as cancelled (`Owed::Drain`) is dropped until its `Done`.
- The mixer reports, for the speech source, `Started`, `Heard`, `Mark`, `Finished` (the generation's last frame played) and `Unplayable` (the device reopened in another format, so frames already converted cannot play), each keyed by output generation. It no longer reports a cancellation, which only the root causes and has already accounted for. The cut floor is the mixer's cancel generation made one number with the output generation: `SourceControl::cut_below(generation)` (planned) ends every registration below it (Claude, 2026-12-08).

## 7. Hosts, settings, sounds and the theme

### Hosts

- `Synth` is one value: `Starting(Attempt)`, `Running(Running)`, `Switching { running, to, asked }`, `Failed { tried }`. A start tries the configured synthesizer, then eSpeak NG, then OneCore, each bounded by the host's hang limit, `HANG_TIMEOUT`, from its `Launch` to its `Ready`, as Core's children's start deadline is armed at `Launch`, since a launch can stick in `CreateProcess` ([the protocol's design](protocol.md), section 5, sequence 5a). At `Failed` the root posts `NoSpeech` and Core exits with `CoreEnd::NoSpeech`.
- **An attempt's link** is `Launching { number, deadline }` or `Awaiting { open, deadline }`; `Ready` moves the attempt to `Running` with an `Up` link. `open` is the host's open pipe, discharged only by `ClosePipe`, Core's `Open` reused (`crates/verbatim-core-rewrite/src/machinery/links.rs`).
- **At each `Ready`**, of a first host, a restarted one or a switch's, the root writes `SetSetting` for every value of the stack in force over the base before the first `Speak`, and records `applied` from the answers. Today a new host is given the last host's values (`crates/verbatim-synth-hosted/src/lib.rs` 225 to 239).
- **An ended host** waits in the root's `ending` map as `Ending { deadline }` until Core's shell posts its `Exited`; at the deadline the root posts `EndChild`, and a second deadline drops it with a defect log, as Core's children's `Ending` does ([the protocol's design](protocol.md), change 2). A `Launched` for a number in `ending`, an attempt replaced while launching, is closed at once.
- **The hang judge counts only time the host owes something and the root is not holding it.** An `Up` link's read is `Pending { since }` or `Held(frame)`; `since` is the later of the read's issue and the first request written to a host that owed nothing. A host is hung when it owes something, its read is `Pending`, and `HANG_TIMEOUT` has passed since `since`; while the root holds a frame, because the lane is full while paused, while the device is unavailable or while playback is behind, no clock runs, as today's driver leaves that time out (`crates/verbatim-synth-hosted/src/lib.rs` 28 to 30). The root's wait has a timeout only while some host can be hung, starting or ending.
- **A host's end** while `Up`, seen at its read's end or a failed write, requeues the handed-on utterances and starts the same synthesizer again. Each requeued utterance is handed on to the new host from its last mark once; one handed on a second time when a host ends ends as failed (section 5), so an utterance that crashes its engine is tried twice in all, as today's driver sends an utterance once more to a fresh host (`crates/verbatim-synth-hosted/src/lib.rs` 563 to 586). Today's resend covers only an utterance of which nothing was relayed; this one resumes any from its mark, with the same requeue that a `Now` uses, and so adds no mechanism. A host that keeps ending is the extensions phase's backoff ([containment](containment.md), section 1.5).
- **A switch**, from the settings dialog or a profile whose synthesizer differs, cuts everything held, as NVDA's profile switch to another synthesizer cancels speech first (`nvda/source/synthDriverHandler.py` 592 to 599), then starts the new host while the old one runs (`Switching`). `asked` is `Dialog(Responder)` or `Profile`. At the new host's `Ready` the old one is closed and the asker answered. A dialog's switch tries only the synthesizer asked for; if it cannot start, the old one stays and the `Responder` is answered with the failure, as today. A profile's switch that cannot start goes on to eSpeak NG and OneCore, as a start does. A second switch before `Ready` replaces the first: the first attempt's link goes to `ending` and its `Responder` is answered as replaced. The old host's end during `Switching` makes the attempt the start, with eSpeak NG and OneCore left behind it.

### Settings

- **Two versions, named apart** ([the state plan](../porting/state.md)): `wanted`, what the user set, loaded from `settings.toml` at the root's start and written back through the saver; and the running host's settings, each its descriptor from `Ready`, in display order, with what was applied: `Accepted(T)`, `Refused { wanted, kept }`, or `Unsupported`, read from the host's `SettingApplied` answers. `settings.toml` has no profile sections yet (`crates/verbatim-config/src/lib.rs` 133 to 141), so `wanted` is the base alone until the configuration's profiles item designs them, and a ring step or a commit writes the base.
- **The profile stack** Core tells by `Profiles(Stack)` is the root's stack in force from the step that takes it: its values over the base are compared with `applied`, and each difference is written to the host as `SetSetting`, behind the `Speak` already written, so it applies from the next utterance handed on. NVDA applies a profile's settings to the synthesizer at the switch (`synthDriverHandler.py` 600), with the same effect on speech already queued. A stack whose synthesizer differs is a switch, above; a stack taken while no host is `Up` is written at the next `Ready`.
- **The settings ring** is `NoSettings` or `At(index)` over the running host's settings in display order, stepping within each descriptor's bounds by its step. A `Ring` step moves or changes the setting, writes the new value to `wanted` and the host, and speaks NVDA's message, the setting's name and value (`nvda/source/globalCommands.py` 538 to 544), or NVDA's "no settings" message at `NoSettings`, as the utterance Core minted, at `Normal` priority, with its one `Ended`. Reason (Claude, 2026-12-08): the root owns the values, so the words that report one are made where the value is; Core still mints and awaits every utterance, and asks nothing.
- **The settings dialog** posts each request with a `Responder` (`crates/verbatim-model/src/protocol/responder.rs`), whose drop unanswered answers it as gone. `Set` applies a value to the host without saving it, so a slider is heard as it moves; `Commit` saves the applied values; `Revert` writes the wanted values again. The dialog reads only what its answers carry, so no view of the root's state is shared.

### Sounds outside an utterance

- `Sound { earcon, words, heard }` plays the theme's sound for an earcon on the mixer's sounds lane, which no cut touches (Claude, 2026-12-08). `words` is `Unsaid` or `As(UtteranceId, KeySeq)`: Core's earcons, such as an application not responding or suggestions opened, carry an utterance Core minted, which the root speaks if the theme gives words for the earcon and otherwise ends at once with `Ended`. Core's shell sends the start sound as Core starts, before the focus is spoken, as the guardian's restart relies on ([the guardian](guardian.md), section 2), and the exit sound at Core's exit, each with `Unsaid`.
- `heard` is `Unwatched` or `Watched(Reply)`: the exit sound is watched, and Core's shell's exit waits for the reply, within the guardian's clean-exit wait. The reply is answered when the device-events thread posts the sound's end, or at once if the sound cannot play; its drop answers "not heard", so the exit never waits on a lost answer.
- The theme page's previews of a sound or of words go to Core, as they go through the reducer today, and Core sends a `Sound` or a `Say`, so the GUI holds no lane of the mixer.

### The theme

- **Core owns the theme choice**, the theme's id and its options, as a setting the GUI changes with a plain settings message (protocol change 14), and the details the theme reports, which Core's reading follows, are derived from it in Core. Core tells the root `Theme(ThemeChoice)` through its shell, in order with its `Say`s, so every `Say` built under a choice is presented under it (Claude, 2026-12-08). Reason: the root presents and Core reads, and one choice told in order to the root keeps both under one owner.
- The root loads the chosen theme's manifest and sounds from disk as it takes `Theme`, a blocking read on its thread at the start and at each change of theme, the user's action; its time is measured at the build. A theme that cannot be loaded leaves the last one in force, logged, and the GUI's answer says so.

## 8. The device

- **The device lost mid-utterance** is the mixer's, as today: it rewinds to what had played and reopens on the system's notice. Reopened in the same format, playback goes on with nothing for the root to do. Reopened in another format, the mixer reports the playing generation `Unplayable`, and the root requeues, so the utterance is handed on again from its last mark (Claude, 2026-12-08). Reason: the device, not the utterance, failed, so the user hears the sentence rather than losing it.
- **No device, or a device in a format the mixer cannot hold** (none present, the default held in exclusive mode, or a format `fits` refuses, `crates/verbatim-audio/src/mixer/recover.rs` 20 to 30): the mixer holds every source, playing nothing, until a notice of a device it can open, in place of today's real-time silence, which made speech look heard (`crates/verbatim-audio/src/fallback.rs`), as the product phase's audio item asks ("never falling back to silence"). The handed-on utterances stay, their marks wait, so say-all waits rather than races through the document; a key still cuts.
- **The liveness check** is the mixer's `Device(DeviceState)` report: the audio thread posts `Unavailable(reason)` when it cannot open or use the device, its reason `Absent`, `Exclusive`, `Refused(format)` or `Failed(error)`, and `Playing` when it can again. The root logs each change at error or info, and the control plane's state reports it, so speech requested with no frames reaching the device is noticed in the log and by the harness. A stall of the audio thread inside the driver is not judged here: every call into the audio client and every wait for the device's buffer event while a stream plays is timed, as the guardian's design says, and a watch is designed only if the measurement shows stalls (Dickson, 2026-12-08).
- Under `VERBATIM_TEST_AUDIO=null` the silent device is the device, as today, read by the speech root at its start ([the protocol's design](protocol.md), section 1).

## 9. Speech in each sequence this design changes

Each gives what is heard, and NVDA's speech beside it where it differs.

1. **A press's cancel racing an utterance's end.** "OK button" plays its last frame as the user presses Down Arrow. If the device-events thread's `Finished` is taken first, "OK button" ends completed and the press cuts what is handed on after it; if the press is taken first, it cuts "OK button", whose `Finished` arrives late and is dropped. Either way "OK button" is heard to its end or within one mixer pass of it, Core gets one `Ended`, and the list item is spoken next. NVDA's cancel is likewise queued behind what is already playing.
2. **A press while its predecessor's job is still speaking.** Down Arrow (press 5) moves to "Apples"; Down Arrow (press 6) comes before Core's `Say` of "Apples" reaches the root. The hook's cancel of press 6 arrives first, so the `Say` with `latest_key` 5 is dropped as it arrives, with `Ended`, and only "Bananas" is heard. NVDA runs press 6's cancel behind press 5's script, so "Apples" is cut at once: the same.
3. **Focus A, then B, then A again before A's first announcement plays.** B's commit drops A's first announcement; A's second commit drops B's; the second A announcement is heard, once. NVDA finds A's first announcement valid again at its turn and speaks it. The difference is approved (Dickson, 2026-12-08; [the focus parity entry](../parity/focus-events.md), "When speech is cut off").
4. **The focus moves while its announcement plays.** "Name edit" plays when the focus moves to "Password edit": Core's commit sends `DropStaleSpeech([name])`, the root requeues, ending "Name edit", and "Password edit" is heard. NVDA's `removeCancelledSpeechCommands` cuts the utterance being spoken the same way (`manager.py` 565 to 580).
5. **A stale utterance handed on ahead of a valid say-all chunk.** A status-bar change's "Saved" plays, and say-all's chunk "Chapter two" is handed on behind it; the focus moves and Core drops "Saved". The root requeues: "Saved" ends, "Chapter two" goes back to the front of its queue from its start and is handed on again under a new generation; it is heard once, whole. NVDA's speech manager re-pushes the still-valid speech the same way (`manager.py` 565 to 580).
6. **`DropStaleSpeech` naming an utterance already ended.** "Name edit" plays to its end; its `Ended` is on its way to Core when Core's commit, made before Core took the `Ended`, names it. The root holds no such utterance and does nothing. Nothing is heard twice or lost.
7. **A `Now` notification during say-all.** Say-all's chunk "Le monde est grand. Il fait beau.", in French, plays, its mark at "Il" reached, with the next chunk handed on behind it. A `Now` "Download complete" requeues both; "Download complete" is heard; the first chunk resumes from the mark with its French language command first, and "Il fait beau." is heard in French, then the next chunk. NVDA resumes the interrupted queue from its last index with the parameters in force (`manager.py` 404 to 411, 452 to 456).
8. **A profile switch during say-all.** Say-all starts, and Core's stack gains the say-all profile, whose rate is 80: Core tells the stack before the first chunk's `Say`, so the first chunk is heard at that rate. If the say-all profile names another synthesizer, the switch cuts what is held, here speech said before say-all began, and the first chunk waits for the new host's `Ready`. Say-all's stack ends with the job of the last chunk's end mark, so the last chunk is heard whole before the stack changes back, as NVDA delays its trigger's exit to a callback after the last speech (`nvda/source/speech/sayAll.py` 394 to 407). A `Now` arriving meanwhile is said under the say-all stack, since NVDA's say-all trigger is entered globally (`sayAll.py` 246).
9. **The device lost mid-utterance.** Headphones are unplugged while "Downloads folder" plays. The mixer reopens on the speakers; in the same format the rest plays from where it was; in another format the utterance is requeued and, having no mark, heard again whole. With no device left, nothing is heard until one arrives, and the log says why.
10. **A host crash mid-utterance.** The host ends while "Line 3 of the document" plays: the root requeues, starts the host again, writes it the settings in force, and "Line 3 of the document" is heard again from its last mark, its start here. If the host ends again while it plays, it ends as failed with its last mark, and say-all reads the next chunk on the third host.
11. **Shift, then a focus change.** Shift pauses "Documents folder"; the focus moves and Core says "Pictures folder": the `Say` arrives while paused, so the root cuts "Documents folder", ends the pause and speaks "Pictures folder". NVDA's `speak` cancels while paused the same way.
12. **Ring steps.** NVDA+Control+Up Arrow twice fast: press 9's cancel arrives before Core's `Ring` of press 8, so press 8's step raises the rate to 55 unspoken, and press 9's raises it to 60 and says "rate 60". NVDA raises it twice and cuts the first message (`globalCommands.py` 538 to 544).
13. **Exit.** The user exits; the exit sound plays on the sounds lane while Core's shell waits for its reply, then Core ends. A key pressed during it does not cut it.

## 10. What the types hold

The patterns are this week's (Claude, 2026-12-08): a lifecycle is one enum whose variants carry only what is valid in them; an obligation is a value consumed by its one discharge, whose drop is the answer or the defect, as `Open` and `ClosePipe` are; a thread's confinement is a `!Send` value, as `MayBlock` and `NotSend` are; a child is held as one `Kept`, by Core's shell; the hook's outputs are `KeyPorts`; a host's pipe read is an `InFlight`; and a lock, where one stays outside the root, is a `CheckedLock`. The root takes no lock. Types are plain enums and structs, with no generic associated types and no emulated higher-kinded types, and the tests are scripted, never generated.

### Lifecycles

```rust
struct SpeechRoot { queues: Queues, output: Output, fence: Fence, synth: Synth, ending: BTreeMap<HostNumber, Ending>, wanted: Values, in_force: Stack, theme: ActiveTheme, lanes: Lanes, _not_send: NotSend }
struct Queues { normal: VecDeque<Utterance>, next: VecDeque<Utterance>, now: VecDeque<Utterance> }
struct Utterance { end: UtteranceEnd, priority: Priority, sequence: SpeechSequence, resume_at: FromMark, resent: Resent }
enum FromMark { Start, After(SpeechMark) }
enum Resent { No, Once }
enum Output { Silent, Speaking(NonEmpty<Handed>), Paused(NonEmpty<Handed>) }
struct Handed { utterance: Utterance, generation: OutputGeneration }
enum Fence { NoPress, After(KeySeq) }
enum Synth { Starting(Attempt), Running(Running), Switching { running: Running, to: Attempt, asked: Asker }, Failed { tried: NonEmpty<(SynthId, StartError)> } }
struct Attempt { trying: SynthId, left: Vec<SynthId>, tried: Vec<(SynthId, StartError)>, link: Starting }
enum Starting { Launching { number: HostNumber, deadline: Due }, Awaiting { open: HostOpen, deadline: Due } }
struct Running { driver: SynthId, link: Up, settings: Vec<Setting>, ring: Ring }
struct Setting { descriptor: SettingDescriptor, applied: Applied<SettingValue> }
enum Ring { NoSettings, At(SettingIndex) }
struct Up { open: HostOpen, read: Read, owes: Vec<Owed> }
enum Read { Pending { read: InFlight<PipeRead, HostNumber>, since: Time }, Held(HostFrame) }
enum Owed { Speak(OutputGeneration), Drain(OutputGeneration), Setting(SettingId) }
enum Asker { Dialog(Responder<SwitchAnswer>), Profile }
enum Ending { Closing { deadline: Due }, Ended { deadline: Due } }
struct Sound { earcon: Earcon, words: Words, heard: Heard }
enum Words { Unsaid, As(UtteranceId, KeySeq) }
enum Heard { Unwatched, Watched(Reply<SoundHeard>) }
```

- `UtteranceEnd` is the obligation to post one `Ended`: `end(self)` posts it, `complete(self, last)` posts the last mark if unreached and then it, and `mark(&self, mark)` posts a mark while it lives. Its drop anywhere else posts `Ended` and logs a defect, so the answer is never lost. Each held utterance holds exactly one, in a queue or in `Handed`; `resume_at` is the one position of an utterance, advanced by each mark reached.
- Whether the host has finished synthesizing a handed-on generation is read from `owes` alone: a generation not owed as `Speak` is synthesized.
- `HostOpen` is the host's open pipe, Core's `Open` reused, discharged only by `ClosePipe`; its drop hands its number to a stray that ends the host and logs a defect.
- `Ending::Closing` waits for `Exited` after `ClosePipe`; at its deadline the root posts `EndChild` and it becomes `Ended`, whose deadline drops it with a defect log, as Core's children's `Ending` does.
- Not in this build: `WaitingForDuck` and `Ducking` (the configurability phase), the state plan's `Source` (Remote's phase), its `preempted` map (resumption is a queue entry), and `LastReported<Lang>`, which no item of this design reports.

### States: invalid values a type can still hold

| Type | Invalid value it can hold | Why no type removes it |
|---|---|---|
| `Queues` and `Output` | an utterance twice | each `Utterance` owns its `UtteranceEnd`, which is not `Clone`, so no second copy can be made; the position is not a type |
| `Utterance.resume_at` | a mark the sequence does not hold | marks come from the audio thread and are checked against the sequence as they arrive: one not in it is a defect, logged |
| `Up.owes` | an order unlike the pipe's | the pipe's order is the host's; a host answering out of order is malformed and ended |
| `Read::Pending.since` | a time before the host's first owed request | `since` is reset when a request is written to a host that owed nothing; one function writes requests |
| `Fence` | older than a `latest_key` Core stamped | the two are written by two threads, ordered only by the port; section 4 gives why the order holds |
| `Ring::At` | an index past the settings | the index is made only from the settings vector, which changes only at `Ready`, where the ring is made again |

### Order

| Rule | What keeps it |
|---|---|
| Every utterance gets exactly one `Ended` | `UtteranceEnd`, consumed by `end` or `complete`, its drop answering (a consumed token) |
| No mark after `Ended`, and the last mark before it | `mark` borrows the live `UtteranceEnd`, `complete` consumes it after posting the mark (a consumed token) |
| A cut or a requeue raises the cut floor before it writes the host's `Cancel` | one function, `cut_handed`, in that order; run-time, inside one function, as the mixer's ordering rule requires ([verbatim-audio](../../books/dev/src/reference/crates/verbatim-audio.md), "Ordering rules") |
| A generation is registered in the lane before its `Speak` is written | one function, `hand_on`, which mints the generation; run-time, inside one function |
| A `Say` older than the fence is dropped | judged once, in `arrive`; run-time, since the fence is a value from the hook |
| A host's settings are written before its first `Speak` | `Ready` makes `Running` only through `start_running`, which writes them (typestate: no `Up` link exists before it) |
| A held frame is offered again before any later frame of its host | `Read::Held` holds the frame, and no read is pending, so no later frame exists (typestate) |
| A host's pipe is closed once, and only after its launch | `HostOpen`, made from the `Launched` item and consumed by `ClosePipe` (a consumed token) |
| A profile's values reach the host before the next `Speak` | `Profiles` is applied in the step that takes it, and the host's pipe keeps order; run-time, in turn |
| A switch answers its asker once | `Asker::Dialog`'s `Responder`, consumed at the switch's end or its replacement, its drop answering gone |
| A `Theme` applies to every `Say` after it | the two come in one order from Core's shell; run-time, in turn |

### Threads

| Resource | Used on | Blocked on | Dropped on |
|---|---|---|---|
| `SpeechRoot`, its lanes, `SourceControl` and `ActiveTheme` | the root's thread; `NotSend` | the root's thread, only reading a theme's files | the root's thread |
| The root's port, its inbox and its hosts' pipe reads | posted from every thread in section 2; completions taken on the root's thread | the root's thread, in its one wait | the root's thread |
| The audio device: its client, render client, enumerator and notification client | the audio thread, which makes it; not `Send` | the audio thread, in driver calls and its buffer-event wait, the measured stalls | the audio thread |
| `DeviceNotices` | the system's notification threads call `notify`, which never waits | never | the audio thread |
| The outbound ring | the audio thread pushes; the device-events thread pops | the device-events thread, on its own event | the mixer's drop |
| A host's process and job | Core's shell thread, as one `Kept` per child | never | Core's shell thread, at its `Exited` |
| A dialog request's `Responder`, a `Sound`'s and `Latency`'s `Reply` | made on the asking thread, answered on the root's | the exit sound's asker, Core's shell at exit only | the root's thread |
| The last key | the hook thread writes it; the root reads it for its latency records ([logging and latency](logging-latency.md), section 6) | never | at Core's end |

### Lifetimes

| Resource | Owner | Ends |
|---|---|---|
| An utterance | the root, in a queue or handed on | at its cut, its drop by the fence, its completion or its failure |
| An output generation | its `Handed` | at its `Finished`, or when the cut floor passes it |
| A held frame | its host's `Read::Held` | when the lane takes it at `Room`, or at its generation's cut |
| A host's link | `Synth` | at its pipe's end, a switch's close, or a hang; then `Ending` until its `Exited` |
| A host process | Core's shell, as a child of the root | at its exit, or with Core |
| The mixer and its threads | the root, from its start | at Core's end |
| A sound | the sounds lane | at its end, its failure, or Core's end, when an unanswered `Reply` answers "not heard" |
| The latency records | the root ([logging and latency](logging-latency.md), section 6) | at each record's end, or the ring's bound |

### Failures

Each is parsed once into a variant naming the miss; none is defaulted.

| Failure | Parsed into | What it becomes |
|---|---|---|
| `LaunchFailed` for a host | `StartError::Launch(io::Error)` | the next synthesizer is tried; none left is `Synth::Failed` |
| No `Launched` or no `Ready` by the deadline | `StartError::Silent` | the host is ended or closed when it launches, the next tried |
| A host's `Unavailable(reason)` | `StartError::Unavailable(reason)` | the same |
| A host's `Failed(generation, reason)` | `Synthesis(reason)` for that generation | the utterance ends as failed, its last mark posted (section 5); logged at warning |
| A malformed or out-of-turn frame | `HostEnd::Malformed` | the host is ended, as at a crash |
| A host owing, with its read pending, for `HANG_TIMEOUT` | `HostEnd::Hung` | the host is ended with `EndChild` |
| A host's pipe ending, or a write failing | `HostEnd::PipeClosed(io::Error)` | requeue; the same synthesizer starts again |
| A host's exit | its exit code, parsed by Core's shell into `ChildEnd` | logged with the code; its `Ending` is dropped |
| The device reopened in another format | `Played::Unplayable` | requeue |
| No device, or none the mixer can hold | `DeviceState::Unavailable(reason)` | sources held; logged at each change |
| A device write or wait failing | the mixer's `AudioError` | rewind and reopen, as today |
| A theme that cannot be loaded | `ActiveTheme`'s load error, as today | the last theme stays; logged |
| A theme sound that cannot be decoded | `ActiveTheme`'s problems, as today | spoken instead, logged |
| A sound that cannot play | the sounds lane's failure | its `Reply` answered "not heard"; logged |
| A post's wake refused by a port | `Unposted::Wake` | the item waits for the receiver's next wake; logged as a fault (section 3) |
| A post whose port is gone | `Unposted::Gone` | the receiving root has ended, so Core's process is ending; the root ends |

### One answer path per request

- **An utterance**: its `UtteranceEnd`, above, including the `Ring`'s and a `Sound`'s words.
- **A host's request**: each is an `Owed` in pipe order, answered by the host's frame or, at the host's end, all at once: a `Speak` requeues its utterance, a `SetSetting` leaves its setting as it was applied.
- **A dialog request**: its `Responder`. A switch's lives in `Asker`.
- **A watched sound** and **`Latency`**: each its `Reply`, whose drop answers.
- **A launch**: Core's shell answers `Launched` or `LaunchFailed` once, as its launch `Reply` does today.

### No path only a bug could reach

The remaining checks each guard a value from another thread or process: a late event below the cut floor, a `DropStaleSpeech` id already ended, a `Room` with no frame held, and a `Launched` for an ending number are real orders, taken by ordinary arms; a mark outside its sequence and a host answer out of pipe order are the two defects, the first logged and the second ending the host. The mixer's report of a cancellation, which only the root can cause, is removed from the speech source's events rather than checked.

## 11. The replaced code, mapped

Read from the public items of `crates/verbatim-speech`, `crates/verbatim-audio`, `crates/verbatim-audio-wasapi`, `crates/verbatim-synth-hosted`, `crates/verbatim-synth-host` and `crates/verbatim-synth-capture`, and from every use of them in `crates/verbatim-app`, `crates/verbatim-gui`, `crates/verbatim-input-windows`, `crates/verbatim-replay`, `crates/verbatim-scenario-replay` and `xtask`. The audio, WASAPI and synthesizer crates and speech's driver contract, escapes and theme presenter are kept after their check ([the product phase](../roadmap/product.md), "The work"); what this design changes in them is listed.

### Inputs

| What the old code takes | Where | Maps to |
|---|---|---|
| `SpeechManagerConfig`: registry, initial synthesizer, settings store, mixer builder, observer, theme, inbox | `manager.rs` 115 | the root's start: the speech section and theme choice, the audio mode, the recording path, the section writer |
| `SpeechInbox`, `SpeechInboxTaker`, `channel_inbox` | `inbox.rs` 89 to 117 | the root's `RootPort` inbox |
| `SpeechManager::speak` with `Utterance { trace_id, priority, segments, source, validity, say_all }` | `manager.rs` 427 | `Say`: `trace_id` in `path`; `segments` as `speech`; `say_all`, which the theme's option for sounds during say-all reads; `validity` gone, Core judging stale speech; `source` with the positional sound item of the configurability phase |
| `SpeechPriority::{Interrupt, Next, Queued}` | `verbatim-model` | `Priority::{Normal, Next, Now}`; `Interrupt` is Core's `StopAllSpeech` then a `Say` |
| `speak_for_key(utterance, KeySeq)` | `manager.rs` 450 | `Say.latest_key` and the fence |
| `after_queued(done)`, which answers the harness's barrier | `manager.rs` 437 | Core's own accounting: the idle report waits for every `Ended` (the rewrite's design, "What each ask means") |
| `play_earcon`, `play_earcon_heard`, `EarconHeard::wait_until` and `Lane::play_to_end`, the exit sound's | `manager.rs` 524 to 651; `crates/verbatim-audio/src/mixer/mod.rs` 685 | `Sound`, watched for the exit sound (section 7) |
| The GUI's `Input::PreviewSpeech` and `Input::PreviewEarcon`, and its `Lane` to the mixer for a theme's sound files | `crates/verbatim-app/src/themes.rs` 77 to 106 | messages to Core, which sends `Say` or `Sound`; the GUI's lane goes |
| The GUI's `Input::Reported`, the theme's reported details sent to Core | `crates/verbatim-app/src/themes.rs` 141 to 167 | derived in Core from its theme choice (section 7) |
| `themes()`: `ThemeHandle` get, set, set options, used by the GUI, `crates/verbatim-replay/src/lib.rs` 36 and `crates/verbatim-scenario-replay/src/speaker.rs` 15 | `theme.rs` | the choice told by `Theme`; replay builds the root with its theme choice as Core's shell does |
| `SpeechControl::cancel`, `cancel_through`, `is_open`, `toggle_pause`, `drop_expired(FocusNow)` | `manager.rs` 203 to 250 | `StopAllSpeech`; `Pressed(KeySeq)`; the inbox's `Unposted::Gone`; `TogglePause`; `DropStaleSpeech` |
| `QueueItem::cancel_through`, `toggle_pause`, `cancels_through`, `speaks`, and the hook's `Poster<QueueItem>` | `inbox.rs`; `crates/verbatim-input-windows/src/ports.rs` | the root's input type, sent by `KeyPorts` through the root's inbox, whose refused wake keeps the item in order, so `KeyPorts` keeps no refused speech post; `xtask/src/ownership.rs`'s hook rule names the new type in place of `QueueItem` |
| The `SpeechPostRefused` fault point and the test `a_refused_utterance_ends_failed_with_its_marks` | `crates/verbatim-faults/src/lib.rs`; `crates/verbatim-app/src/main.rs` 2725 to 2800 | the fault point refuses the root inbox's wake, and the test becomes "a `Say` whose wake was refused is spoken at the root's next wake, with its one `Ended`" |
| `SpeechSettingsHost`: `synthesizers`, `active_synthesizer`, `switch_synthesizer(SwitchDone)`, `setting_descriptors`, `setting`, `set_setting(change)`, `commit`, `revert`, `answer_to` | `lib.rs` 99 | the dialog's requests, each with its `Responder`; descriptors and values only in answers |
| `SpeechSettingsStore::saved` and `persist(synth, chosen, values)` | `host.rs` | `wanted`, loaded at start, and the saver's section writer (`crates/verbatim-app/src/saver.rs`); `chosen` as the configured synthesizer in the section |
| `settle(deadline)`, at exit | `manager.rs` 607 | nothing: every commit is posted to the saver at once, and the saver flushes at its exit |
| `SynthRegistry` and `SynthFactory`, the capture synth registered under `VERBATIM_TEST_AUDIO=null` | `registry.rs`; `crates/verbatim-app/src/main.rs` 683 to 803 | the root's list of host synthesizers, eSpeak NG and OneCore; the in-process capture synth is not in it, since the end-to-end suite speaks through eSpeak NG ([verbatim-synth-capture](../../books/dev/src/reference/crates/verbatim-synth-capture.md)), and stays for the driver contract's tests; the settings round-trip scenario that names it (`Settings::for_e2e("capture")`) names eSpeak NG |
| `VERBATIM_TEST_AUDIO=null` and `VERBATIM_RECORD_AUDIO=<file>`, writing the WAV and its `.start` file | `crates/verbatim-app/src/main.rs` 594 and 703 | read by the root at its start, as the protocol's design says; the same tap, given to the mixer the root builds |
| `RUST_LOG` and `logs\<pid>\synth-<id>.log` for a host | [verbatim-synth-host](../../books/dev/src/reference/crates/verbatim-synth-host.md) | the same, set by Core's shell's launch with the logging design's one setup |
| `--pipe-in`, `--pipe-out`, `--synth` on the host's command line | `crates/verbatim-synth-host/src/lib.rs` | the same, given by Core's shell's `Launch` |
| Settings keys `[speech] synthesizer`, `[speech.synth_settings.<synth>]`, `[theme]` id, sound volume, say-all sounds, speaking sounded indications | `crates/verbatim-config/src/lib.rs` 133 to 165 | unchanged, read into `wanted` by the root and into the theme choice by Core |
| `xtask warm-speech` | `xtask/src/main.rs` | unchanged |

### Outputs

| What the old code gives | Who relies on it | Maps to |
|---|---|---|
| `SpeechEvents::utterance_queued(text)`, `audio_started`, `audio_heard`, `synthesis_started`, `synthesizer_audio`, `synth_timing`, `audio_to_mixer` | the latency ledger (`crates/verbatim-app/src/latency.rs`) | the root's latency records, from its own inputs ([logging and latency](logging-latency.md), section 6) |
| `mark_reached` | old Core's say-all, as `QueueInput::MarkReached` | `SpeechProgress::Mark` |
| `marks_cancelled`, `marks_failed` | old Core, as `UtteranceCancelled` and `UtteranceFailed` | `Ended` alone, and `Ended` after the last mark (section 5) |
| `utterance_ended(UtteranceEnding)` | the ledger; the control plane's `SpeechEnded` | the control plane frame, posted by the root with how it ended; `Ended` to Core |
| `sound_played`, `speech_paused` | the control plane's report of sounds; the ledger | the root, as it plays a sound or pauses |
| `Frame::Speech`, `SpeechStarted`, `SpeechEnded` to control-plane clients, the end-to-end harness among them | `crates/verbatim-control/src/server.rs` 1124 to 1152 | the same frames, once per utterance (section 5), a public contract unchanged, posted to the control plane's thread rather than broadcast under its lock |
| The `SpeakToken`, one speaker | "Only the reducer speaks" | Core alone mints utterances; the root is the only producer on the speech lane |
| Threads `verbatim-speech-queue` and `verbatim-synth` | thread priorities, the ownership check | the root's one thread |
| The mirror of descriptors and values, read by the GUI under a lock | `crates/verbatim-speech/src/host.rs` | gone: answers carry them |
| `HostedSynth`: lazy host start, the resend once to a new host, `HANG_TIMEOUT` judged when a request or wait runs, `take_values_changed` | `crates/verbatim-synth-hosted/src/lib.rs` 550 to 586 | host links in the root; the resend kept as a requeue once from the last mark; the hang judged from `Read::Pending`; a new host's refused values read from its answers at `Ready` |
| The host protocol keyed by `UtteranceId` | `crates/verbatim-speech/src/hosting.rs` 32 to 112 | keyed by `OutputGeneration` (section 3) |
| The mark fallback, splitting a sequence for a driver that cannot place marks, and the pitch fallback for one that cannot change pitch | `crates/verbatim-speech/src/manager.rs` | the extensions phase's synthesizer contract suite: no built-in driver needs either, both placing marks and changing pitch themselves |
| `SourceControl`'s cancel counter, `SpeechLane::{register, mark, finish}` keyed by `UtteranceId`, `write` blocking on the room event, `Fallback` to real-time silence, `PlaybackEvent::Ended(Cancelled or Failed(String))` | `crates/verbatim-audio/src/mixer/mod.rs` 100 to 140, 587 to 600, 760 to 951 | `cut_below(generation)` as the one number; the lane keyed by `OutputGeneration`; `offer` and the `Room` event; no silence fallback (section 8); `Finished`, `Unplayable` and `Device` |
| `Mixer::format` and `underruns` mirrored into atomics, the running and ran-dry flags | the skeleton's kept-crate check | that check's fixes, unchanged by this design |

What other code relied on each deleted part is covered by a test that passes on the old code first: the fence, the one ending per utterance, a mark's job run when the voice skips a mark, a failed utterance letting say-all read on, the pause ended by a cut, a valid utterance behind a dropped one heard once, the resend to a new host, and a refused post spoken late, each written against today's manager before it goes (section 12).

## 12. Tests

Chosen from the rewrite's three kinds ([the rewrite's design](rewrite/design.md), "Three kinds of test"), each scripted.

- **Unit tests of the root**, logic that needs no recording, over the root stepped with a scripted host on a pipe pair, served by a test thread from the host protocol's order (a `Speak`'s frames, then `Done` or `Failed`; a cancel's `Done`), and the real mixer on the scripted device of `crates/verbatim-audio/tests/mixer.rs`, with exact postconditions after each step: each sequence of section 9; a `Now` behind a `Now`; a `Next` behind the playing one; a cut while a frame is held; late `Finished`, `Mark` and `Pcm` of a cancelled generation of the same utterance dropped; `DropStaleSpeech` of a waiting, a handed-on, a resumed and an ended utterance; the fence at its boundary, `latest_key` equal to it kept; a host owing while the root holds its frame for longer than `HANG_TIMEOUT`, not ended, and one owing with its read pending, ended at its due and at no other wake; a launch that never answers; a switch replaced by a second; `Profiles` writing only the differences, and a restarted host given the stack's values; the ring at each step, fenced, and with no settings; the exit sound's reply answered at its end and at its failure. Each check is first run against a case broken on purpose: a second `Ended`, a mark after `Ended`, a `Say` older than the fence spoken, a resumed utterance missing its language command.
- **Replay tests** over recordings of real applications: the root runs in the replay behind Core with the same scripted host on its pipe, timed as the recording's NVDA speech shows, so the replay enters the root by the one path production uses; its output with its cuts is compared with NVDA's delivered speech ("Comparison"). The recordings this design leans on: Notepad's caret keys typed fast, File Explorer's focus steps, a say-all in Notepad interrupted by a `Now` notification, and Shift during speech.
- **The real-API matrix**: WASAPI on a real device, a write after the device is removed, a reopen in another format, and the default held in exclusive mode; eSpeak NG and OneCore in their hosts, with a cancel during synthesis and a crash.
- **End-to-end scenarios**: a key cutting speech in Notepad; say-all interrupted by a notification and resumed; Shift's pause and a focus change; the synthesizer switched in the settings dialog while speaking; a host killed mid-utterance; the start and exit sounds heard.

Measured at the build: key press to first audio, against today's; the gap between two utterances with eSpeak NG and OneCore; the root's wakes per second of speech; reading a theme's files on the root's thread; the audio thread's driver calls and buffer waits, as the guardian's design says.

## 13. Costs and size

- **Speech path**: per utterance, one post to the root, one registration and one write to the host, as today. Per host frame, one completion on the root's port, as today's synth thread read the pipe itself. While the lane is full, one `Room` event per half lane through the device-events thread, where today the room event woke the synth thread. Per mark and per ending, one hop more than today: the device-events thread posts to the root, which posts to Core, where today it posted to Core directly. No lock.
- **Idle**: none. The root's wait has a timeout only while a host is starting, can be hung or is ending.
- **Memory**: one held frame per host at most, and the lane's capacity, as today.
- **Size**: NVDA's lines for this behaviour are about 1,681: `speech/manager.py` 773, `speech/priorities.py` 32, `synthSettingsRing.py` 240 and `synthDriverHandler.py` 636. Verbatim's estimate before the build is about 2,100, a ratio of about 1.25, a figure and not a gate; today's `manager.rs` and `HostedSynth` alone are 2,371.

## 14. Limitations

- A panic on the root or the audio thread restarts Core, about a second of silence, as [containment](containment.md) says; the utterance in progress is lost.
- With no audio device, speech waits silently; the log and the control plane's state say why, but the user is not told until a device arrives.
- An utterance that crashes its engine is heard from its last mark up to twice before it fails; a host that keeps crashing is the extensions phase's backoff.
- A `Say` whose wake a port refused, which only a system out of memory does, waits for the root's next wake; with nothing playing that is the next item posted to it.
- Changing the theme reads its files on the root's thread, so a key pressed in that moment cuts speech after the read.

## 15. Tables

### Facts

| Fact | Owner and one writer | Readers |
|---|---|---|
| Waiting and handed-on utterances, each one record | the root | the root |
| Each utterance's ending, once | the root, by its `UtteranceEnd` | Core's reducer |
| The fence | the root, from the hook's `Pressed` | the root, at each `Say`'s and `Ring`'s arrival |
| The output generations and the cut floor | the root | the root, against the audio thread's events and the host's frames; the audio thread, through `SourceControl` |
| Playback's position: what has played, each mark reached | the audio thread | the root, through the device-events thread |
| The device's state | the audio thread | the root, through `Device`; the control plane, from the root |
| Speech settings wanted | the root | the root; the saver, through the section writer |
| Settings applied by the running host, with its descriptors | the root, from the host's answers | the root; the dialog, through its answers |
| The ring's position | the root | the root |
| The profile stack sent, in flight or applied | Core's reducer, `told_stack`, as the protocol has it | Core's reducer, to send a changed stack once |
| The profile stack in force for speech | the root, from each `Profiles` it takes | the root, to merge the wanted values |
| The theme choice, and the details it reports | Core, from the GUI's settings message | Core's reading; the root, told in order |
| The loaded theme | the root, from each `Theme` it takes | the root's presenter |
| Each host's link, its read and what it owes | the root | the root |
| Each host's process and job | Core's shell, as a child it launched for the root | Core's shell |
| The latency records, with each utterance's first audio | the root | the control plane, through `Latency`; `SpeechStarted` |
| The last key | the hook thread | the root's latency records |

No fact is held twice, checked by grep of the code this replaces: the old mirror (`crates/verbatim-speech/src/host.rs`), the queue thread's copy of where the focus is (`FocusNow` in `manager.rs`), the GUI's theme handle and the `Input::Reported` copy in Core have no counterpart. The two stacks, and the theme choice and the loaded theme, are the committed and in-flight versions the design principles name apart: they differ while an item is in the root's inbox, and each rule judges only its own.

### Decisions made outside Core's running job

| Decision | Where | Facts | Sees them, in order? |
|---|---|---|---|
| Drop a `Say` older than the fence | the root | the `Say`'s `latest_key`; the newest press's cancel | yes: the hook's post precedes Core's `Say` on the one inbox |
| Hand on the next utterance, and which | the root | its queues; what the host owes | yes: its own |
| Interrupt and requeue | the root | its queues; the handed-on list; each mark reached | yes: the mark is the audio thread's, posted before any later event of the generation |
| Cut by `StopAllSpeech`, a press or `DropStaleSpeech` | the root | the items, in inbox order; Core judged staleness at its commit | yes |
| Requeue after the device's format change | the root | the mixer's `Unplayable` | yes |
| A host is hung, or has ended | the root | what it owes, whether its read is pending and since when; its pipe's end in turn with its frames | yes |
| Start, switch or fall back to a synthesizer | the root | `Launched`, `Ready`, the pipe's end; the stack's synthesizer; the dialog's request | yes, in the order posted |
| A speech lane is half free after being full | the audio thread | its own passes | yes: it alone takes from the lane, and the root alone writes |

### Mechanisms added to save calls, wake-ups or time

Handing on ahead of playback, kept from today: the next utterance is synthesized while the one before plays, saving the host's start in each gap between utterances. It adds no lifecycle: a handed-on utterance is the same record in the output's list, and the requeue it needs is the one the `Now` interrupt uses. The gap is measured at the build with eSpeak NG and OneCore on a say-all of long chunks.

### Lifecycle states added and removed

- Added, 30 variants in 13 enums: `Output` (3), `Fence` (2), `FromMark` (2), `Resent` (2), `Synth` (4), `Starting` (2), `Ring` (2), `Read` (2), `Owed` (3), `Asker` (2), `Ending` (2), `Words` (2), `Heard` (2); and the obligations `UtteranceEnd` and `HostOpen`, the latter Core's reused.
- Timers: a host's start deadline from `Launch`, its hang judged from `Read::Pending.since`, and its two ending deadlines; each held in the variant that needs it.
- Removed: the queue thread's and the synth thread's states, the lanes' per-priority states, the cancel generation's shared state, the waiters, the settings mirror, the copied focus, the per-utterance validity, the hosted driver's draining set and its `values_changed` flag, the room event's waits for the speech source, the GUI's theme handle, the silence fallback, and the state plan's `preempted` map, `WaitingForDuck` and `Ducking`, and the invariant on `Preempted`.

### Test tools

- **The scripted host** serves the host protocol on a real pipe. It can answer in any order its script says, which a real host cannot, so its script is written only from the host protocol's order, and the root ends a host that breaks it. It cannot produce a real engine's timing or a native crash, which the real-API matrix covers.
- **The scripted device** of the mixer's tests plays in steps the test sets, so it can be faster or slower than any real device, which changes only timing; it cannot produce a driver's stall, which the measurement covers.
- **Replay** uses the scripted host, its speech timed as the recording's NVDA speech shows; it cannot produce a host crash or a device loss, which the unit tests and end-to-end scenarios cover.

## Decided

Recorded as Claude's (2026-12-08), for Dickson to reverse: handing on ahead of playback kept, inside the one record per utterance; resumption and the expired-utterance rule as one requeue, in place of the `preempted` map; the voice in force at the mark computed at handing on; a failed utterance posting its last mark before `Ended`, a difference from NVDA recorded as pending; the resend after a host's end kept as one requeue from the last mark, an utterance failing at the second; the host protocol and the lane keyed by output generation, the mixer's cancel generation made the same number; the fence judged at arrival only, a fenced `Ring` keeping its step; a profile's values applied as `Profiles` arrives, and written at every `Ready`; the ring's words made by the root for Core's utterance; sounds outside an utterance on a lane no cut touches; Core owning the theme choice, told in order; the device's format change requeuing; no silence fallback outside `VERBATIM_TEST_AUDIO=null`, the device's state reported in its place; the `Room` event in place of room waits; a host's hang judged only while it owes and its read is pending; `SpeechStarted` once per utterance; the capture synth left out of Verbatim's own list; ducking and `Source` left to their phases.

## Open

Each is a decision of the kind Dickson takes ("Who decides"). The rest of the design does not wait on them.

1. **The speech root's messages beyond the four walked through** (a new kind of request in Core's speech boundary). `Say` gains `priority` and `say_all`; `Ring`, `Sound` and `Theme` are new items from Core's shell, `Sound` with a reply for the exit sound; the dialog's requests and `Latency` reach the root directly. Options: (a) as designed; (b) `Ring` as a request whose reply Core speaks, and the theme loaded by Core's shell, which adds a reply and a wait to Core; (c) no `Ring`, the ring commands held back until the settings rows. Recommended: (a), since it adds no reply or wait to Core and every utterance keeps its one `Ended`.
2. **Who reads a synthesizer host's pipe** (which thread runs which work). Options: (a) the shell I/O thread, as change 11 says, posting each frame with a token whose drop lets it read the next, one more post per frame, and a host's frames and its pipe's end coming from two threads in no shared order; (b) the speech root, reading its hosts' pipes on its own port, issuing the next read only when the lane has taken the frame. Recommended: (b), as the design is written (Claude, 2026-12-08, provisional), since it needs no token between threads and sees a host's frames and its end in one order.
3. **The settings-file key that turns off dropping stale focus speech**, NVDA's `cancelExpiredFocusSpeech` (a public contract; [the product phase](../roadmap/product.md), its setting row, asked by 2026-12-20). Options: (a) no key, always dropping, as Verbatim does today; (b) a boolean, on by default, under which Core sends no `DropStaleSpeech`; (c) NVDA's three values. NVDA's 0 means "default (yes)" and only 2 turns it off (`nvda/source/speech/manager.py` 34 to 36). Recommended: (b): every value a user can set in NVDA, in Verbatim's form, with nothing in the root.
