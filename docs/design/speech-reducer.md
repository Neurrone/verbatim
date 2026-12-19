# The speech reducer

The design for the speech reducer, in [the product phase](../roadmap/speech-reducer.md) ("Speech and audio"), over the rewrite's records ([the state plan](../porting/state.md), "The speech reducer") and the speech boundary below. It decides how the speech reducer orders, hands on, stops, resumes and ends utterances, how it feeds the audio thread from a synthesizer host without waiting, how it starts, replaces and judges hosts, how it holds and changes the speech settings, and which of the audio thread's events it takes. What a panic does is [containment](containment.md)'s, section 1.5; why the audio thread carries no watch is [the guardian](../../books/dev/src/reference/adr/0010-the-guardian.md)'s, section 6. Nothing here is built.

Terms used here:

- **Speech reducer**: the reducer, on its own thread in Core's process, that owns everything said from Core's `Say` to the audio thread, and the speech settings. Each process of the rewrite has one reducer; this is Core's process's second.
- **Utterance**: one `Say` of Core's, named by the `UtteranceId` Core minted, carrying the speech sequence Core's shell rendered.
- **Handed on**: written to the synthesizer host and registered in the speech lane. Several utterances can be handed on at once; the first of them is the one playing.
- **Output generation**: the number the speech reducer gives each handing-on of an utterance, or of its rest after a mark. The host's requests and frames, and the speech lane's registrations and events, are keyed by it, so an event of an earlier handing-on of the same utterance is told apart and dropped.
- **Lowest live generation**: the number below which the speech lane plays nothing; raising it stops every utterance handed on under a lower number.
- **Requeue**: taking every handed-on utterance back into the fronts of its queues, each from its last mark reached, with the audio already handed on stopped.
- **Latest key**: the newest key press whose cancel the speech reducer has taken.
- **Host**: a synthesizer host process, `verbatim-synth-host.exe` until the extensions phase, launched by Core's shell for the speech reducer.

## The speech boundary in Core's process


- The speech reducer runs on its own thread in Core's process, with no shared locks, and its own audio thread. Core's shell posts it `Say`, `ApplySpeech`, `StopAllSpeech` and `DropStaleSpeech`; it posts Core `SpeechProgress { Mark { utterance, mark }, Ended { utterance } }` and `SpeechApplied`, inputs of Core's reducer. `ApplySpeech` carries the profile stack's speech values, and `SpeechApplied` answers it and each speech setting's change, so that Core, the one owner of every setting, takes a value in effect and saves it only once applied ([the settings design](settings-owner.md), "The apply step").
- The profile stack last told is one reducer field, `told_stack: Stack`, set to Core's starting stack.
- The speech reducer carries no busy stamp; the build measures how often an audio driver's call stalls on the audio thread, the one that calls the driver, and a watch on that thread is designed only if it shows stalls ([the guardian](../../books/dev/src/reference/adr/0010-the-guardian.md), section 6). A panic on it or the audio thread is a panic in Core, which restarts Core. At `Synth::Failed` the speech reducer posts Core, which exits with `CoreEnd::NoSpeech` (books/dev/src/reference/adr/0010-the-guardian.md, "Decisions").
- Synthesizers are extensions in hosts launched by Core's shell for the speech reducer: it posts `Launch`, `ClosePipe` and `EndChild` for its own numbers to Core's shell thread, which posts back `Launched`, `LaunchFailed` and `Exited`. Who reads a host's pipe, and the host's link and its end, are sections 2 and 7 below. Until the extensions phase, today's `verbatim-synth-host` is launched this way.

## The problem

Today's speech pipeline (`crates/verbatim-speech/src/manager.rs`) runs a queue thread and a synth thread with shared locks (its cancel state, utterance counter, waiters and theme lock), per-priority lanes that let two lanes be speaking at once, and an observer whose callbacks run on three threads. It judges stale focus speech at each utterance's turn from a copy of where the focus is, and dropping one stale utterance handed on ahead stops every utterance handed on after it. ADR 0007 ("The speech reducer") replaces it with one reducer that has no shared locks, and Dickson ruled that stale focus speech is dropped at each focus commit, by Core (2026-12-08).

## 1. What this design covers

From the product phase's "Speech and audio" list: the speech reducer itself (its first item), with one record per utterance and one way to stop speech; the audio device's containment, its first build (section 8); handing on again the still-valid utterances when one handed on has expired; the interrupting priority that resumes; dropping stale focus speech at each commit; and the start and exit sounds, which the skeleton phase requires of the shell (`docs/roadmap/skeleton.md`, "The start and exit sounds"), with every other sound outside an utterance (section 7). Left to their own items: the long utterance's piece size and OneCore's first activation, decided later from measurements; the audio stream kept awake; the earcon re-mix; device choice; ducking, which waits for UIAccess ([the configurability phase](../roadmap/installed-copy.md)); the speech-text stage for translators; and Remote's speech.

## 2. Threads

- **The speech reducer** runs on its own thread in Core's process at `Highest` priority, as the threads that move messages do (Claude, 2026-12-08). It waits on its own completion port, a `RootPort` as Core's is (`crates/verbatim-process/src/link/root_port.rs`), which carries its inbox and the read ends of its hosts' pipes. Every call it makes returns at once or is posted elsewhere; it reads no file after its start. Reason: the hook's cancel must take effect at once, and the guardian judges no stamp of this thread ([the guardian](../../books/dev/src/reference/adr/0010-the-guardian.md), section 6).
- **Who reads a host's pipe** is the speech reducer. Reason: the reducer issues a host's next read only once the lane has taken the last frame, so pacing needs no token between threads, and a host's frames and the end of its pipe arrive in one order on one port.
- **The audio thread**, `verbatim-audio`, owns the mixer and the device, as today ([verbatim-audio](../../crates/verbatim-audio/src/lib.rs)). It is the only thread that calls the audio client, and the only one that may stall in it; its calls and waits are timed, as the guardian's design measures.
- **The device-events thread**, today's `verbatim-audio-events` delivery thread, takes the audio thread's outbound ring. It posts the speech reducer the events of section 9, and nothing else; it logs the device's state and answers a sound's reply itself.
- **Core's thread** renders each `Say`'s segments into a speech sequence with the theme as its shell executes the effect, and posts sounds outside an utterance straight to the mixer's sounds lane (section 7). A theme's files are loaded by a worker of Core's shell, off Core's thread.
- **Others that post to the speech reducer's inbox**, none of them waiting: Core's shell (Core's effects, and a host's `Launched`, `LaunchFailed` and `Exited`), the hook thread through `KeyPorts` (a press's cancel and Shift's pause), the GUI thread (the settings dialog), and the control plane's thread (`Latency`).

The reducer's state is one value with a `NotSend` marker, made on its thread, so no other thread can hold it.

## 3. Messages

What the speech reducer takes and gives. The four of Core's that were walked through with Dickson are marked; the rest are this design's, and the set is as Dickson ruled (2026-12-08).

| From | Item | What it does |
|---|---|---|
| Core's shell | `Say { utterance, latest_key, priority, sequence, path }` (walked through, with `priority` added, and the rendered `sequence` in place of segments) | queues or drops an utterance (section 4) |
| Core's shell | `Profiles(Stack)` (walked through) | applies the profile stack's speech values (section 7) |
| Core's shell | `StopAllSpeech` (walked through) | stops everything held |
| Core's shell | `DropStaleSpeech(Vec<UtteranceId>)` (walked through) | stops the named utterances it still holds (section 4) |
| Core's shell and the GUI | `ChangeSpeechSetting { setting, change, from }` | the one path that changes a speech setting's value, for the settings ring's keys and the dialog's controls alike (section 7) |
| Core's shell | `SelectSpeechSetting { step, utterance, latest_key }` | moves the settings ring to the next or previous setting and speaks it |
| Core's shell | `Launched`, `LaunchFailed`, `Exited` for its host numbers | moves a host's link (section 7) |
| A host's pipe, on the reducer's port | each frame of `FromHost`, and the read's end | a host's audio, marks and answers (section 6) |
| Hook, by `KeyPorts` | `Pressed(KeySeq)` | a key press's cancel: stops everything held and moves the latest key |
| Hook, by `KeyPorts` | `TogglePause` | Shift alone: pauses or resumes |
| Device-events thread | `Played { generation, event, at }` and `Writable` | the events section 9 keeps |
| GUI thread | `Describe`, `Switch(SynthId)`, `Commit { from: Dialog }`, `Revert`, each with its `Responder` | the settings dialog (section 7) |
| Core's shell | `Commit { from: Configuration }` | the configuration's save writes the applied values (section 7) |
| Control plane | `Latency(Reply)` | answered from its records ([logging and latency](../../books/dev/src/reference/adr/0011-logging-and-latency.md), section 6) |

| To | Item |
|---|---|
| Core's reducer | `SpeechProgress::Mark { utterance, mark, reached }` and `SpeechProgress::Ended { utterance }` (walked through); `NoSpeech(tried)` at `Synth::Failed`, which ends Core with `CoreEnd::NoSpeech` (protocol change 11) |
| Core's shell thread | `Launch`, `ClosePipe` and `EndChild` for its host numbers |
| A host | `Speak { generation, sequence }`, `Cancel(generation)`, `SetSetting { id, value }` |
| The audio thread | registrations, frames, marks, finishes and failures, each of an output generation, through the `SpeechLane`; stopping and pausing through the `SourceControl` |
| The GUI thread | the answer to each request, through its `Responder` |
| The saver thread | the speech section of `settings.toml`, through its section writer, which posts and never waits |
| The control plane | the speech frames it fans out today, `Speech`, `SpeechStarted` and `SpeechEnded`, posted to its thread |

**The host's protocol changes key.** Today every request and frame names an `UtteranceId` (`crates/verbatim-speech/src/hosting.rs` 32 to 112); here each names the output generation, so that a resumed utterance's frames are never confused with those of its stopped earlier handing-on. This is a change to the pipe the extensions phase will type, made inside Verbatim's own two binaries.

**A refused post.** Every inbox here is a `RootPort` inbox: an item goes on the channel first and the wake after, so a refused wake leaves the item waiting for the receiver's next wake, and only a dropped port, the receiver's process ending, gives it back (`Inbox::send` in `crates/verbatim-process/src/link/root_port.rs` and `ReadSet::serve` in `crates/verbatim-process/src/link/read_set.rs`). A `Say` whose wake the port refused is therefore taken at the reducer's next wake, which the next item, frame or playback event brings, and gets its one `Ended` then. The same holds for the reducer's posts to Core.

## 4. Order, priorities and handing on

The rules, each NVDA's unless marked:

- **Three queues by priority**, `Normal`, `Next` and `Now`, NVDA's three (`nvda/source/speech/priorities.py` 10 to 32). The next utterance handed on is the front of the highest non-empty queue (`nvda/source/speech/manager.py` 438 to 446).
- **Handing on ahead of playback.** An utterance is handed on as soon as the host owes no `Speak`, so the next is synthesized while the one before plays, as today's synth thread takes its next job when the last one's synthesis ends (Claude, 2026-12-08, keeping today's behaviour). The handed-on utterances are one list in the order they were handed on, the first of them playing; the list is bounded by the lane's room, since a host whose frames the lane cannot take does not finish its `Speak`. NVDA hands the next utterance to its synthesizer at the last one's end index (`manager.py` 698 to 715), so its gap between utterances includes the synthesizer's start; Verbatim's does not.
- **`Now` interrupts.** A `Now` arriving while the `Now` queue is empty and the playing utterance is of a lower priority requeues every handed-on utterance and hands on the `Now`; a `Now` behind another `Now` waits (`manager.py` 288 to 290). A `Next` never interrupts.
- **Requeue** is one function, used by the `Now` interrupt, by `DropStaleSpeech` naming a handed-on utterance, by a host's end and by the device's format change. It raises the speech source's lowest live generation past every handed-on generation, writes `Cancel` for each the host still owes, and puts each handed-on utterance back at the front of its own queue, in handed-on order, from where it is: `FromMark::Start`, or `FromMark::After(mark)`, the last mark playback reached. NVDA keeps the interrupted queue's sequences from the last index reached (`manager.py` 404 to 411). So resumption is a queue entry, not a separate record, and the state plan's `preempted` map and its invariant go (Claude, 2026-12-08).
- **A resumed utterance starts with the voice in force at its mark.** Handed on from `After(mark)`, its sequence begins with the parameter commands (language, rate, pitch, volume, inflection) that stood at the mark, read from the sequence before the mark, as NVDA's `_buildNextUtterance` applies "any parameters changed before the preemption" (`manager.py` 452 to 456). It is computed at handing on, so no tracker is kept.
- **Stale speech.** `DropStaleSpeech` ends the named utterances that wait in a queue, and, if it names any handed-on one, requeues the handed-on list, ending the named ones and keeping the rest, so a valid say-all chunk handed on behind a stale one is never stopped or spoken twice ([the product phase](../roadmap/speech-reducer.md)). Names the reducer no longer holds are ignored: they have ended already. Whether Core sends `DropStaleSpeech` at all follows an on/off settings key, on by default, NVDA's `cancelExpiredFocusSpeech`, which the speech reducer never reads.
- **The latest key.** A `Say` whose `latest_key` is older than the latest key is dropped as it arrives, with `Ended`, unheard. Only at arrival: any press that moves the latest key also stops everything held, so nothing held is older than it. Reason: the hook posts a press's cancel to this inbox before it reports the press to Core, and Core's shell posts its `Say` to the same inbox after, so a `Say` said after a press always follows that press's cancel; the rule makes a `Say` said before the press, but arriving after its cancel, end as if it had come first ([verbatim-speech](../../crates/verbatim-speech/src/manager.rs), "When speech is cut off"; [Keyboard input](../nvda/input.md), "What a key press does to speech"). A settings key's change older than the latest key is applied and its words dropped, since NVDA runs both scripts of two fast presses and stops only the first one's words (`nvda/source/globalCommands.py` 538 to 544).
- **Stopping** ends every utterance it names with `Ended` at once: those waiting are removed; the handed-on ones are stopped by raising the lowest live generation and writing `Cancel` to the host. `StopAllSpeech` and a press stop everything held (`nvda/source/speech/speech.py` 217 to 233, `manager.py` 768 to 773). No stopping touches a sound outside an utterance, which never passes through the speech reducer (section 7).
- **Pause.** Shift alone pauses the playing utterance, its audio and playback events held where they are (`SourceControl::pause`), and resumes it again (`speech.py` 236 to 240). Stopping ends the pause. A `Say`, or a settings change with words, arriving while paused stops everything first, as NVDA's `speak` cancels while paused (`speech.py` 1159 to 1160). With nothing handed on there is nothing to pause, and Shift does nothing, which a listener cannot tell from NVDA's paused silence, since NVDA's next speech cancels that pause.

## 5. Marks and endings

- Each mark of a handed-on utterance is posted to Core as playback reaches it, with the time the audio thread read: `SpeechProgress::Mark { utterance, mark, reached }`. A voice can skip a mark with no text before the next; Core queues every job up to the mark posted (the rewrite's design, "Items"), as NVDA's `_handleIndex` handles skipped indexes (`manager.py` 672 to 680).
- **Every utterance gets exactly one `Ended`**, posted as the utterance stops being held: when it is stopped, dropped by the latest key, completed, or failed.
- **An utterance played to its end** posts its last mark, if playback has not reached it, then `Ended`, as NVDA ensures every utterance ends with an index (`manager.py` 293 to 322).
- **A failed utterance** (the host's `Failed`, or a second host end while it was handed on) ends as a stopped one does, with `Ended` alone and no last mark, so say-all goes no further, as NVDA's say-all moves on only from index callbacks and a synthesizer that fails mid-chunk leaves it waiting. Core needs nothing new for it: `Ended` forgets the utterance and the jobs at its unreached marks (`Utterances::ended`, `crates/verbatim-core-rewrite/src/machinery/speech.rs` 278 to 281), exactly as after a stop, and say-all's run keeps its ticket for the utterance and stays running, NVDA's `isRunning`, until a key or `StopAllSpeech` stops it (`crates/verbatim-core-rewrite/src/features/say_all.rs` 25 to 46 and 82 to 86).
- **A stopped utterance** posts no further mark, only `Ended`.
- **`SpeechStarted`** to the control plane is posted once per utterance, at its first audio, which its latency record holds; a resumed utterance's later starts are not posted again, so the control protocol is unchanged.
- Events of an output generation below the lowest live generation are late, and dropped.

## 6. Feeding the audio thread

- An utterance is registered in the speech lane under its output generation, then written to the host as `Speak { generation, sequence }`. The reducer reads the host's pipe on its port. Each `Pcm` frame is converted and offered to the lane; each `Mark` and each sound inside the utterance is placed at the end of the audio written so far; at `Done` the generation is finished in the lane. Leading silence is trimmed before the first write, as today (`crates/verbatim-speech/src/trim.rs`).
- **The lane never makes the reducer wait.** Its write becomes an offer, which takes what fits and hands back the rest (`SpeechLane::offer` (planned) in place of the blocking `write`). A frame that does not fit is held in the host's link, and no next read of that pipe is issued, so the host's next write waits and its synthesizer pauses in its own push, the host's pipe buffer being 4096 bytes, as today ([verbatim-synth-hosted](../../crates/verbatim-synth-hosted/src/lib.rs), "Backpressure crosses the process boundary").
- **Freed space comes as a playback event.** The audio thread, which alone takes from the lane, pushes one `Writable` record to its outbound ring when a pass first leaves at most half full a speech lane or source that an earlier pass saw full; the device-events thread posts it, and the reducer offers the held frame again and issues the next read. Reason: an offer that hands back a rest leaves the lane full, so the next pass sees it full; the audio thread judges from its own observations, and no thread-pool wait, token or waiter is added (Claude, 2026-12-08). A `Writable` with no frame held is dropped.
- **Late frames.** A host's frames arrive on the reducer's port in pipe order, ended by the read's end, so a frame is never seen after its host's end. A frame of a generation the host owes as stopped (`Owed::Drain`) is dropped until its `Done`.
- The lowest live generation is the mixer's cancel generation made one number with the output generation: `SourceControl::stop_below(generation)` (planned) ends every registration below it (Claude, 2026-12-08).

## 7. Hosts, settings, rendering and sounds

### Hosts

- `Synth` is one value: `Starting(Attempt)`, `Running(Running)`, `Switching { running, to, asked }`, `Failed { tried }`. A start tries the configured synthesizer, then eSpeak NG, then OneCore, each bounded by the host's hang limit, `HANG_TIMEOUT`, from its `Launch` to its `Ready`, as Core's children's start deadline is armed at `Launch`, since a launch can stick in `CreateProcess`. At `Failed` the reducer posts `NoSpeech` and Core exits with `CoreEnd::NoSpeech`.
- **An attempt's link** is `Launching { number, deadline }` or `Awaiting { open, deadline }`; `Ready` moves the attempt to `Running` with an `Up` link. `open` is the host's open pipe, discharged only by `ClosePipe`, Core's `Open` reused (`crates/verbatim-core-rewrite/src/machinery/links/open.rs`).
- **At each `Ready`**, of a first host, a restarted one or a switch's, the reducer writes `SetSetting` before the first `Speak`: to a restarted host, the values its predecessor had applied, so an unsaved change outlives the crash; to a first host or a switch's, the saved values (`wanted`) of the stack in force over the base, and records `applied` from the answers. Today a new host is given the last host's values (`crates/verbatim-synth-hosted/src/lib.rs` 225 to 239).
- **An ended host** waits in the reducer's `ending` map as `Ending::Closing { deadline }` until Core's shell posts its `Exited`; at the deadline the reducer posts `EndChild`, and a second deadline drops it with a defect log, as Core's children's `Ending` does. A `Launched` for a number in `ending`, an attempt replaced while launching, is closed at once.
- **The hang judge counts only time the host owes something and the reducer is not holding it.** An `Up` link's read is `Pending { since }` or `Held(frame)`; `since` is the later of the read's issue and the first request written to a host that owed nothing. A host is hung when it owes something, its read is `Pending`, and `HANG_TIMEOUT` has passed since `since`; while the reducer holds a frame, because the lane is full while paused, while the device is unavailable or while playback is behind, no clock runs, as today's hosted synthesizer leaves that time out (`crates/verbatim-synth-hosted/src/lib.rs` 28 to 30). The reducer's wait has a timeout only while some host can be hung, starting or ending.
- **A host's end** while `Up`, seen at its read's end or a failed write, requeues the handed-on utterances and starts the same synthesizer again. Each requeued utterance is handed on to the new host from its last mark once; one handed on a second time when a host ends ends as failed (section 5), so an utterance that crashes its engine is tried twice in all, as today's hosted synthesizer sends an utterance once more to a fresh host (`crates/verbatim-synth-hosted/src/lib.rs` 563 to 586). Today's resend covers only an utterance of which nothing was relayed; this one resumes any from its mark, with the same requeue a `Now` uses, and so adds no mechanism. A host that keeps ending is the extensions phase's backoff ([containment](containment.md), section 1.5).
- **A switch**, from the settings dialog or a profile whose synthesizer differs, stops everything held, as NVDA's profile switch to another synthesizer cancels speech first (`nvda/source/synthDriverHandler.py` 592 to 599), then starts the new host while the old one runs (`Switching`). `asked` is `Dialog(Responder)` or `Profile`. At the new host's `Ready` the old one is closed and the asker answered. A dialog's switch tries only the synthesizer asked for; if it cannot start, the old one stays and the `Responder` is answered with the failure, as today. A profile's switch that cannot start goes on to eSpeak NG and OneCore, as a start does. A second switch before `Ready` replaces the first: the first attempt's link goes to `ending` and its `Responder` is answered as replaced. The old host's end during `Switching` makes the attempt the start, with eSpeak NG and OneCore left behind it.

### Settings, and one path to change one

- **Two versions, named apart** ([the state plan](../porting/state.md)): `wanted`, the saved values, loaded from `settings.toml` at the reducer's start and written back through the saver; and the running host's settings, each its descriptor from `Ready`, in display order, with what was applied: `Accepted(T)`, `Refused { wanted, kept }`, or `Unsupported`, read from the host's `SettingApplied` answers. NVDA keeps the same two: the synthesizer's live values and the configuration's saved ones (`nvda/source/autoSettingsUtils/autoSettings.py` 173 to 221). `settings.toml` has no profile sections yet (`crates/verbatim-config/src/lib.rs` 133 to 141), so `wanted` is the base alone until the configuration's profiles item designs them.
- **The profile stack** Core tells by `Profiles(Stack)` is the reducer's stack in force from the step that takes it: its saved values (`wanted`) over the base are compared with `applied`, replacing any unsaved change, as NVDA's profile switch loads the configuration's values (`synthDriverHandler.py` 600), and each difference is written to the host as `SetSetting`, behind the `Speak` already written, so it applies from the next utterance handed on. NVDA applies a profile's settings to the synthesizer at the switch (`synthDriverHandler.py` 600), with the same effect on speech already queued. A stack whose synthesizer differs is a switch, above; a stack taken while no host is `Up` is written at the next `Ready`.
- **One path changes a value**: `ChangeSpeechSetting { setting, change, from }`, sent by Core's shell for the settings ring's keys and by the GUI for the dialog's controls, as NVDA's ring and its dialog's slider both set the synthesizer's attribute (`nvda/source/synthSettingsRing.py` 63 to 64; `nvda/source/gui/settingsDialogs.py` 1316 to 1330).
  - `setting` is `Selected`, the ring's selected setting, or `Named(SettingId)`, a dialog control's.
  - `change` is `Step { by, large }`, within the descriptor's bounds and by its step or its large step, or `To(value)`.
  - `from` is `Key { utterance, latest_key }` or `Dialog(Responder)`. A key's change speaks NVDA's message, the setting's name and value, or NVDA's "no settings" message when the synthesizer has none (`globalCommands.py` 538 to 544), as the utterance Core minted, at `Normal` priority, with its one `Ended`; a dialog's is answered by its `Responder` with what was applied. One answer path each.
  - The value is applied to the host at once and changes only the applied version; `wanted` is written only by `Commit`, from a key's change as from a dialog's, as NVDA's ring and slider change only what the synthesizer runs with and saving the configuration writes it (`autoSettings.py` 48).
- **The ring's position**, which setting is selected, is the reducer's: `Selection::{NoSettings, At(SettingIndex)}` over the running host's settings, made again at each `Ready`, as NVDA's ring is rebuilt from the synthesizer's supported settings (`synthSettingsRing.py`). `SelectSpeechSetting` moves it and speaks the new setting's name and value as Core's utterance, NVDA's `script_nextSynthSetting` (`globalCommands.py` 592 to 601). Reason: the position indexes the running synthesizer's settings, which only the reducer holds.
- **The dialog's other requests**, each with a `Responder` (`crates/verbatim-model/src/responder.rs`) whose drop unanswered answers it as gone:
  - `Describe`, kept: the dialog builds its controls from the running synthesizer's descriptors in display order, as NVDA's panel builds them from the synthesizer's supported settings (`settingsDialogs.py` 1423 to 1460).
  - `Switch(SynthId)`, kept: choosing the synthesizer is not a setting's value but a host's replacement.
  - `Commit { from }`, kept, the one path that saves: it writes the applied values into `wanted` and posts the speech section to the saver. `from` is `Dialog(Responder)`, the dialog's OK, as NVDA's `onSave` (`settingsDialogs.py` 1631 to 1632), or `Configuration`, sent by Core's shell when the configuration is saved, by the save command or at exit, as NVDA's `pre_configSave` saves the synthesizer's values (`autoSettings.py` 48). The dialog's is answered by its `Responder`; the configuration's needs no answer, since the saver orders its sections' writes.
  - `Revert`, kept: the dialog's Cancel writes `wanted` to the host again, as NVDA's `onDiscard` reloads the configuration's values (`settingsDialogs.py` 1621 to 1629).
  - The dialog reads only what its answers carry, so no view of the reducer's state is shared.

### Rendering moves to Core's shell

- **Core's shell renders a `Say`.** NVDA builds the spoken sequence, its role and state labels included, before its speech manager sees it: `getPropertiesSpeech` makes the labels (`nvda/source/speech/speech.py` 2013, the role's at 2063), and `speak` hands the finished sequence to the manager (`speech.py` 1233). So the theme presenter runs on Core's thread as Core's shell executes `Effect::Say`, and `Say` carries the rendered sequence, sounds inside the utterance included (Claude, 2026-12-08). Reason: Core owns the theme choice and the details it reports, which its reading follows, so rendering where the choice is keeps one owner, and the speech reducer neither copies the choice nor reads files.
- **The cost on Core's thread**: one pass over each `Say`'s segments with a lookup per segment in the loaded theme, a few microseconds per utterance, where today the queue thread spends it; no call into another process, no lock and no wake.
- **A theme change** is blocking work of Core's shell, `Work(LoadTheme)`, run on a worker off Core's thread. Core's shell installs the loaded theme as it hands the `Worked` answer to Core's reducer, which commits the new choice in the same step, so every `Say` after that step is rendered with it and none before. A theme that cannot be loaded leaves the last one in force, logged, and the GUI's answer says so.

### Sounds outside an utterance

- A sound outside an utterance goes from Core's shell straight to the mixer's sounds lane, never through the speech reducer, since no stopping of speech touches it: the start sound as Core starts, before the focus is spoken, as the guardian's restart relies on ([the guardian](../../books/dev/src/reference/adr/0010-the-guardian.md), section 2); the exit sound at Core's exit; Core's earcons, such as an application not responding; and the theme page's previews, which go to Core as they go through the reducer today. Where the theme gives words for an earcon instead of a sound, Core says them as an ordinary `Say`.
- The exit sound is played with a reply, answered by the device-events thread when the audio thread hands the sound back played or unplayable; Core's shell's exit waits for it, within the guardian's clean-exit wait. The reply's drop answers "not heard", so the exit never waits on a lost answer.

## 8. The device

- **The device lost mid-utterance** is the mixer's, as today: it rewinds to what had played and reopens on the system's notice. Reopened in the same format, playback goes on with nothing for the speech reducer to do. Reopened in another format, the mixer reports the playing generation `Unplayable`, and the reducer requeues, so the utterance is handed on again from its last mark (Claude, 2026-12-08). Reason: the device, not the utterance, failed, so the user hears the sentence rather than losing it.
- **No device, or a device in a format the mixer cannot hold** (none present, the default held in exclusive mode, or a format `fits` refuses, `crates/verbatim-audio/src/mixer/recover.rs` 20 to 30): the mixer holds every source, playing nothing, until a notice of a device it can open, in place of today's real-time silence, which made speech look heard (`crates/verbatim-audio/src/fallback.rs`), as the product phase's audio item asks ("never falling back to silence"). The handed-on utterances stay, their marks wait, so say-all waits rather than races through the document; a key still stops speech. The speech reducer is not told: it decides nothing on the device's state, and its frames simply wait for room.
- **The liveness check** is the audio side's: the audio thread reports the device's state, `Unavailable` with its reason (`Absent`, `Exclusive`, `Refused(format)` or `Failed(error)`) or `Playing`, through its outbound ring, and the device-events thread logs each change and keeps it for the control plane's state, so speech requested with no frames reaching the device is noticed in the log and by the harness. A stall of the audio thread inside the audio client is not judged here: every call into it and every wait for the device's buffer event while a stream plays is timed, as the guardian's design says, and a watch is designed only if the measurement shows stalls.
- Under `VERBATIM_TEST_AUDIO=null` the silent device is the device, as today, read by the speech reducer at its start.

## 9. What the audio side tells the speech reducer

Each event the audio thread and the device-events thread could send, with the speech decision that reads it (what only the audio thread needs stays there).

| Event | Speech decision that reads it | Kept or removed |
|---|---|---|
| `Played::Started` | whether this is the utterance's first audio across its handings-on, for `SpeechStarted` once and the latency record's first-audio stage (section 5) | kept: only the reducer maps a generation to its utterance |
| `Played::Heard` | none: the device clock's report for the latency record's heard stage, which Dickson placed in the speech reducer (2026-12-07; [logging and latency](../../books/dev/src/reference/adr/0011-logging-and-latency.md), section 6) | kept, for that ruling alone; it goes if the records move |
| `Played::Mark` | the mark posted to Core and the utterance's `resume_at` (sections 4 and 5) | kept |
| `Played::Finished` | the playing utterance completed, its last mark and `Ended` posted, and the next handed on (section 5) | kept |
| `Played::Unplayable` | requeue after the device's format change (section 8) | kept |
| `Writable` | the held frame offered again and the host's next read issued (section 6) | kept |
| `Device(state)` | none | removed: the device-events thread logs it and keeps it for the control plane (section 8) |
| `SoundEnded` | none | removed with sounds: the device-events thread answers the exit sound's reply (section 7) |
| Underruns, the format and the device's latency | none | removed: they stay the audio side's, read by the control plane and the ledger from the mixer as today (`Mixer::underruns`, `Mixer::format`) |
| A stopped generation's ending (`Ended(Cancelled)` today) | none: the reducer stopped it and has posted its `Ended` already | removed |

## 10. Speech in each sequence this design changes

Each gives what is heard, and NVDA's speech beside it where it differs.

1. **A press's cancel racing an utterance's end.** "OK button" plays its last frame as the user presses Down Arrow. If the device-events thread's `Finished` is taken first, "OK button" ends completed and the press stops what is handed on after it; if the press is taken first, it stops "OK button", whose `Finished` arrives late and is dropped. Either way "OK button" is heard to its end or within one mixer pass of it, Core gets one `Ended`, and the list item is spoken next. NVDA's cancel is likewise queued behind what is already playing.
2. **A press while its predecessor's job is still speaking.** Down Arrow (press 5) moves to "Apples"; Down Arrow (press 6) comes before Core's `Say` of "Apples" reaches the reducer. The hook's cancel of press 6 arrives first, so the `Say` with `latest_key` 5 is dropped as it arrives, with `Ended`, and only "Bananas" is heard. NVDA runs press 6's cancel behind press 5's script, so "Apples" is stopped at once: the same.
3. **Focus A, then B, then A again before A's first announcement plays.** B's commit drops A's first announcement; A's second commit drops B's; the second A announcement is heard, once. NVDA finds A's first announcement valid again at its turn and speaks it. The difference is approved ([the focus parity entry](../parity/focus-events.md), "When speech is cut off").
4. **The focus moves while its announcement plays.** "Name edit" plays when the focus moves to "Password edit": Core's commit sends `DropStaleSpeech([name])`, the reducer requeues, ending "Name edit", and "Password edit" is heard. NVDA's `removeCancelledSpeechCommands` stops the utterance being spoken the same way (`manager.py` 565 to 580).
5. **A stale utterance handed on ahead of a valid say-all chunk.** A status-bar change's "Saved" plays, and say-all's chunk "Chapter two" is handed on behind it; the focus moves and Core drops "Saved". The reducer requeues: "Saved" ends, "Chapter two" goes back to the front of its queue from its start and is handed on again under a new generation; it is heard once, whole. NVDA's speech manager pushes the still-valid speech again the same way (`manager.py` 565 to 580).
6. **`DropStaleSpeech` naming an utterance already ended.** "Name edit" plays to its end; its `Ended` is on its way to Core when Core's commit, made before Core took the `Ended`, names it. The reducer holds no such utterance and does nothing. Nothing is heard twice or lost.
7. **A `Now` notification during say-all.** Say-all's chunk "Le monde est grand. Il fait beau.", in French, plays, its mark at "Il" reached, with the next chunk handed on behind it. A `Now` "Download complete" requeues both; "Download complete" is heard; the first chunk resumes from the mark with its French language command first, and "Il fait beau." is heard in French, then the next chunk. NVDA resumes the interrupted queue from its last index with the parameters in force (`manager.py` 404 to 411, 452 to 456).
8. **A profile switch during say-all.** Say-all starts, and Core's stack gains the say-all profile, whose rate is 80: Core tells the stack before the first chunk's `Say`, so the first chunk is heard at that rate. If the say-all profile names another synthesizer, the switch stops what is held, here speech said before say-all began, and the first chunk waits for the new host's `Ready`. Say-all's stack ends with the job of the last chunk's end mark, so the last chunk is heard whole before the stack changes back, as NVDA delays its trigger's exit to a callback after the last speech (`nvda/source/speech/sayAll.py` 394 to 407). A `Now` arriving meanwhile is said under the say-all stack, since NVDA's say-all trigger is entered globally (`sayAll.py` 246).
9. **The device lost mid-utterance.** Headphones are unplugged while "Downloads folder" plays. The mixer reopens on the speakers; in the same format the rest plays from where it was; in another format the utterance is requeued and, having no mark, heard again whole. With no device left, nothing is heard until one arrives, and the log says why.
10. **A host crash mid-utterance.** The host ends while "Line 3 of the document" plays: the reducer requeues, starts the host again, writes it the settings in force, and "Line 3 of the document" is heard again from its last mark, its start here. If the host ends again while it plays, it ends as failed, with `Ended` alone, and say-all reads no further until a key stops it, as NVDA's does after a synthesizer's failure.
11. **Shift, then a focus change.** Shift pauses "Documents folder"; the focus moves and Core says "Pictures folder": the `Say` arrives while paused, so the reducer stops "Documents folder", ends the pause and speaks "Pictures folder". NVDA's `speak` cancels while paused the same way.
12. **Two fast ring steps.** NVDA+Control+Up Arrow twice fast: press 9's cancel arrives before press 8's `ChangeSpeechSetting`, so press 8's step raises the rate to 55 unspoken, and press 9's raises it to 60 and says "rate 60". NVDA raises it twice and stops the first message (`globalCommands.py` 538 to 544).
13. **A slider in the dialog.** The user drags the rate slider from 50 to 70 while the dialog's preview speaks: each `ChangeSpeechSetting { Named(rate), To(value), Dialog }` applies at once, heard from the next utterance handed on; Cancel sends `Revert`, and the next utterance is at 50 again. NVDA's dialog applies and discards the same way (`settingsDialogs.py` 1316 to 1330, 1621 to 1629).
14. **Exit.** The user exits; the exit sound plays on the sounds lane while Core's shell waits for its reply, then Core ends. A key pressed during it does not stop it.

## 11. What the types hold

The patterns are this week's (Claude, 2026-12-08): a lifecycle is one enum whose variants carry only what is valid in them; an obligation is a value consumed by its one discharge, whose drop is the answer or the defect, as `Open` and `ClosePipe` are; a thread's confinement is a `!Send` value, as `MayBlock` and `NotSend` are; a child is held as one `Kept`, by Core's shell; the hook's outputs are `KeyPorts`; a host's pipe read is an `InFlight`; and a lock, where one stays outside the reducer, is a `CheckedLock`. The speech reducer takes no lock. Types are plain enums and structs, with no generic associated types and no emulated higher-kinded types, and the tests are scripted, never generated.

### Lifecycles

```rust
struct SpeechReducer { queues: Queues, output: Output, latest_key: LatestKey, synth: Synth, ending: BTreeMap<HostNumber, Ending>, wanted: Values, in_force: Stack, lanes: Lanes, _not_send: NotSend }
struct Queues { normal: VecDeque<Utterance>, next: VecDeque<Utterance>, now: VecDeque<Utterance> }
struct Utterance { end: UtteranceEnd, priority: Priority, sequence: SpeechSequence, resume_at: FromMark, resent: Resent }
enum FromMark { Start, After(SpeechMark) }
enum Resent { No, Once }
enum Output { Silent, Speaking(NonEmpty<Handed>), Paused(NonEmpty<Handed>) }
struct Handed { utterance: Utterance, generation: OutputGeneration }
enum LatestKey { NoPress, Pressed(KeySeq) }
enum Synth { Starting(Attempt), Running(Running), Switching { running: Running, to: Attempt, asked: Asker }, Failed { tried: NonEmpty<(SynthId, StartError)> } }
struct Attempt { trying: SynthId, left: Vec<SynthId>, tried: Vec<(SynthId, StartError)>, link: Starting }
enum Starting { Launching { number: HostNumber, deadline: Due }, Awaiting { open: HostOpen, deadline: Due } }
struct Running { synth: SynthId, link: Up, settings: Vec<Setting>, selection: Selection }
struct Setting { descriptor: SettingDescriptor, applied: Applied<SettingValue> }
enum Selection { NoSettings, At(SettingIndex) }
struct Up { open: HostOpen, read: Read, owes: Vec<Owed> }
enum Read { Pending { read: InFlight<PipeRead, HostNumber>, since: Time }, Held(HostFrame) }
enum Owed { Speak(OutputGeneration), Drain(OutputGeneration), Setting(SettingId) }
enum Asker { Dialog(Responder<SwitchAnswer>), Profile }
enum Ending { Closing { deadline: Due }, Ended { deadline: Due } }
struct ChangeSpeechSetting { setting: Which, change: Change, from: From }
enum Which { Selected, Named(SettingId) }
enum Change { Step { by: i32, large: bool }, To(SettingValue) }
enum From { Key { utterance: UtteranceEnd, latest_key: KeySeq }, Dialog(Responder<Applied<SettingValue>>) }
```

- `UtteranceEnd` is the obligation to post one `Ended`: `end(self)` posts it, `complete(self, last)` posts the last mark if unreached and then it, and `mark(&self, mark)` posts a mark while it lives. Its drop anywhere else posts `Ended` and logs a defect, so the answer is never lost. Each held utterance holds exactly one, in a queue, in `Handed`, or in a key's `From::Key`; `resume_at` is the one position of an utterance, advanced by each mark reached.
- Whether the host has finished synthesizing a handed-on generation is read from `owes` alone: a generation not owed as `Speak` is synthesized.
- `HostOpen` is the host's open pipe, Core's `Open` reused, discharged only by `ClosePipe`; its drop hands its number to a stray that ends the host and logs a defect.
- `Ending::Closing` waits for `Exited` after `ClosePipe`; at its deadline the reducer posts `EndChild` and it becomes `Ended`, whose deadline drops it with a defect log, as Core's children's `Ending` does.
- Not in this build: `WaitingForDuck` and `Ducking` (the configurability phase), the state plan's `Source` (Remote's phase), its `preempted` map (resumption is a queue entry), and `LastReported<Lang>`, which no item of this design reports.

### States: invalid values a type can still hold

| Type | Invalid value it can hold | Why no type removes it |
|---|---|---|
| `Queues` and `Output` | an utterance twice | each `Utterance` owns its `UtteranceEnd`, which is not `Clone`, so no second copy can be made; the position is not a type |
| `Utterance.resume_at` | a mark the sequence does not hold | marks come from the audio thread and are checked against the sequence as they arrive: one not in it is a defect, logged |
| `Up.owes` | an order unlike the pipe's | the pipe's order is the host's; a host answering out of order is malformed and ended |
| `Read::Pending.since` | a time before the host's first owed request | `since` is reset when a request is written to a host that owed nothing; one function writes requests |
| `LatestKey` | older than a `latest_key` Core stamped | the two are written by two threads, ordered only by the port; section 4 gives why the order holds |
| `Selection::At` | an index past the settings | the index is made only from the settings vector, which changes only at `Ready`, where the selection is made again |
| `Change::Step` or `To` | a value past the descriptor's bounds | clamped to the descriptor's bounds when applied, as NVDA's ring clamps; the GUI's value is parsed against the descriptor it was given |

### Order

| Rule | What keeps it |
|---|---|
| Every utterance gets exactly one `Ended` | `UtteranceEnd`, consumed by `end` or `complete`, its drop answering (a consumed token) |
| No mark after `Ended`, and the last mark before it | `mark` borrows the live `UtteranceEnd`, `complete` consumes it after posting the mark (a consumed token) |
| Stopping or a requeue raises the lowest live generation before it writes the host's `Cancel` | one function, `stop_handed`, in that order; run-time, inside one function, as the mixer's ordering rule requires ([verbatim-audio](../../crates/verbatim-audio/src/mixer/mod.rs), "Ordering") |
| A generation is registered in the lane before its `Speak` is written | one function, `hand_on`, which mints the generation; run-time, inside one function |
| A `Say` older than the latest key is dropped | judged once, in `arrive`; run-time, since the latest key is a value from the hook |
| A host's settings are written before its first `Speak` | `Ready` makes `Running` only through `start_running`, which writes them (typestate: no `Up` link exists before it) |
| A held frame is offered again before any later frame of its host | `Read::Held` holds the frame, and no read is pending, so no later frame exists (typestate) |
| A host's pipe is closed once, and only after its launch | `HostOpen`, made from the `Launched` item and consumed by `ClosePipe` (a consumed token) |
| A profile's values reach the host before the next `Speak` | `Profiles` is applied in the step that takes it, and the host's pipe keeps order; run-time, in turn |
| A switch answers its asker once | `Asker::Dialog`'s `Responder`, consumed at the switch's end or its replacement, its drop answering gone |
| A setting's change answers once | `From`: a key's `UtteranceEnd` or a dialog's `Responder`, consumed by the change (a consumed token) |
| A theme applies to every `Say` after its commit and none before | Core's shell installs it in the step whose input commits it; run-time, in turn on Core's thread |

### Threads

| Resource | Used on | Blocked on | Dropped on |
|---|---|---|---|
| `SpeechReducer`, its lanes and `SourceControl` | the reducer's thread; `NotSend` | never | the reducer's thread |
| The reducer's port, its inbox and its hosts' pipe reads | posted from every thread in section 2; completions taken on the reducer's thread | the reducer's thread, in its one wait | the reducer's thread |
| The loaded theme and its presenter | Core's thread, rendering; a worker of Core's shell, loading | the worker, reading files | Core's thread |
| The sounds lane | Core's thread pushes; the audio thread plays | never | at Core's end |
| The audio device: its client, render client, enumerator and notification client | the audio thread, which makes it; not `Send` | the audio thread, in calls into the audio client and its buffer-event wait, the measured stalls | the audio thread |
| `DeviceNotices` | the system's notification threads call `notify`, which never waits | never | the audio thread |
| The outbound ring, with the device's state | the audio thread pushes; the device-events thread pops, logs and posts | the device-events thread, on its own event | the mixer's drop |
| A host's process and job | Core's shell thread, as one `Kept` per child | never | Core's shell thread, at its `Exited` |
| A dialog request's `Responder`, `Latency`'s `Reply` | made on the asking thread, answered on the reducer's | never | the reducer's thread |
| The exit sound's reply | made on Core's thread, answered on the device-events thread | Core's shell at exit only | the device-events thread |
| The last key | the hook thread writes it; the reducer reads it for its latency records ([logging and latency](../../books/dev/src/reference/adr/0011-logging-and-latency.md), section 6) | never | at Core's end |

### Lifetimes

| Resource | Owner | Ends |
|---|---|---|
| An utterance | the reducer, in a queue or handed on | when it is stopped, dropped by the latest key, completed or failed |
| An output generation | its `Handed` | at its `Finished`, or when the lowest live generation passes it |
| A held frame | its host's `Read::Held` | when the lane takes it at `Writable`, or when its generation is stopped |
| A host's link | `Synth` | at its pipe's end, a switch's close, or a hang; then `Ending` until its `Exited` |
| A host process | Core's shell, as a child of the reducer | at its exit, or with Core |
| The mixer and its threads | the reducer, from its start | at Core's end |
| A sound outside an utterance | the sounds lane | at its end, its failure, or Core's end, when an unanswered reply answers "not heard" |
| The latency records | the reducer ([logging and latency](../../books/dev/src/reference/adr/0011-logging-and-latency.md), section 6) | at each record's end, or the ring's bound |

### Failures

Each is parsed once into a variant naming the miss; none is defaulted.

| Failure | Parsed into | What it becomes |
|---|---|---|
| `LaunchFailed` for a host | `StartError::Launch(io::Error)` | the next synthesizer is tried; none left is `Synth::Failed` |
| No `Launched` or no `Ready` by the deadline | `StartError::Silent` | the host is ended or closed when it launches, the next tried |
| A host's `Unavailable(reason)` | `StartError::Unavailable(reason)` | the same |
| A host's `Failed(generation, reason)` | `Synthesis(reason)` for that generation | the utterance ends as failed, with `Ended` alone (section 5); logged at warning |
| A malformed or out-of-turn frame | `HostEnd::Malformed` | the host is ended, as at a crash |
| A host owing, with its read pending, for `HANG_TIMEOUT` | `HostEnd::Hung` | the host is ended with `EndChild` |
| A host's pipe ending, or a write failing | `HostEnd::PipeClosed(io::Error)` | requeue; the same synthesizer starts again |
| A host's exit | its exit code, parsed by Core's shell into `ChildEnd` | logged with the code; its `Ending` is dropped |
| The device reopened in another format | `Played::Unplayable` | requeue |
| No device, or none the mixer can hold | the audio side's `DeviceState::Unavailable(reason)` | sources held; logged by the device-events thread at each change |
| A device write or wait failing | the mixer's `AudioError` | rewind and reopen, as today |
| A theme that cannot be loaded | `ActiveTheme`'s load error, as today, in the worker's answer | the last theme stays; logged |
| A theme sound that cannot be decoded | `ActiveTheme`'s problems, as today | spoken instead, logged |
| A sound outside an utterance that cannot play | the sounds lane's failure | its reply, if any, answered "not heard"; logged |
| A post's wake refused by a port | `Unposted::Wake` | the item waits for the receiver's next wake; logged as a fault (section 3) |
| A post whose port is gone | `Unposted::Gone` | the receiving reducer has ended, so Core's process is ending; the speech reducer ends |

### One answer path per request

- **An utterance**: its `UtteranceEnd`, above, including a key's settings change and selection.
- **A host's request**: each is an `Owed` in pipe order, answered by the host's frame or, at the host's end, all at once: a `Speak` requeues its utterance, a `SetSetting` leaves its setting as it was applied.
- **A dialog request**: its `Responder`. A switch's lives in `Asker`, a change's in `From`.
- **`Latency`** and **the exit sound**: each its `Reply`, whose drop answers.
- **A launch**: Core's shell answers `Launched` or `LaunchFailed` once, as its launch `Reply` does today.

### No path only a bug could reach

The remaining checks each guard a value from another thread or process: a late event below the lowest live generation, a `DropStaleSpeech` id already ended, a `Writable` with no frame held, and a `Launched` for an ending number are real orders, taken by ordinary arms; a mark outside its sequence and a host answer out of pipe order are the two defects, the first logged and the second ending the host. The mixer's report of a stopped generation's ending, which only the reducer can cause, is removed rather than checked.

## 12. The replaced code, mapped

Read from the public items of `crates/verbatim-speech`, `crates/verbatim-audio`, `crates/verbatim-audio-wasapi`, `crates/verbatim-synth-hosted`, `crates/verbatim-synth-host` and `crates/verbatim-synth-capture`, and from every use of them in legacy:old/verbatim-app, `crates/verbatim-gui`, `crates/verbatim-input-windows`, legacy:old/verbatim-replay, `crates/verbatim-scenario-replay` and `xtask`. The audio, WASAPI and synthesizer crates and speech's synthesizer contract, escapes and theme presenter are kept after their check ([the product phase](../roadmap/focus.md), "The work"); what this design changes in them is listed.

### Inputs

| What the old code takes | Where | Maps to |
|---|---|---|
| `SpeechManagerConfig`: registry, initial synthesizer, settings store, mixer builder, observer, theme, inbox | `SpeechManagerConfig` in `manager.rs` | the reducer's start: the speech section, the audio mode, the recording path, the section writer; the theme to Core's shell |
| `SpeechInbox`, `SpeechInboxTaker`, `channel_inbox` | `inbox.rs` 89 to 117 | the reducer's `RootPort` inbox |
| `SpeechManager::speak` with `Utterance { trace_id, priority, segments, source, validity, say_all }` | `SpeechManager::speak` in `manager.rs` | `Say`: `trace_id` in `path`; `segments` rendered by Core's shell into `sequence`, `say_all` read there by the theme's option for sounds during say-all; `validity` gone, Core judging stale speech; `source` with the positional sound item of the configurability phase |
| `SpeechPriority::{Interrupt, Next, Queued}` | `verbatim-model` | `Priority::{Normal, Next, Now}`; `Interrupt` is Core's `StopAllSpeech` then a `Say` |
| `speak_for_key(utterance, KeySeq)` | `SpeechManager::speak_for_key` in `manager.rs` | `Say.latest_key` and the latest key |
| `after_queued(done)`, which answers the harness's barrier | `SpeechManager::after_queued` in `manager.rs` | Core's own accounting: the idle report waits for every `Ended` (the rewrite's design, "What each ask means") |
| `play_earcon`, `play_earcon_heard`, `EarconHeard::wait_until` and `Lane::play_to_end`, the exit sound's | `manager.rs` and `manager/observer.rs`; `Lane::play_to_end` in `crates/verbatim-audio/src/mixer/lane.rs` | Core's shell playing on the sounds lane, the exit sound with its reply (section 7) |
| The GUI's `Input::PreviewSpeech` and `Input::PreviewEarcon`, and its `Lane` to the mixer for a theme's sound files | legacy:old/verbatim-app/src/themes.rs 77 to 106 | messages to Core, which sends a `Say` or plays a sound; the GUI's lane goes |
| The GUI's `Input::Reported`, the theme's reported details sent to Core | legacy:old/verbatim-app/src/themes.rs 141 to 167 | derived in Core from its theme choice, committed with the loaded theme (section 7) |
| `themes()`: `ThemeHandle` get, set, set options, used by the GUI, legacy:old/verbatim-replay/src/lib.rs 36 | `theme.rs` | the theme choice, a setting of Core's, and the loaded theme in Core's shell; replay renders as Core's shell does |
| `SpeechControl::cancel`, `cancel_through`, `is_open`, `toggle_pause`, `drop_utterances` | `manager/control.rs` | `StopAllSpeech`; `Pressed(KeySeq)`; the inbox's `Unposted::Gone`; `TogglePause`; `DropStaleSpeech` |
| `QueueItem::cancel_through`, `toggle_pause`, `cancels_through`, `speaks`, and the hook's `Poster<QueueItem>` | `inbox.rs`; `crates/verbatim-input-windows/src/ports.rs` | the reducer's input type, sent by `KeyPorts` through the reducer's inbox, whose refused wake keeps the item in order, so `KeyPorts` keeps no refused speech post; `xtask/src/ownership.rs`'s hook rule names the new type in place of `QueueItem` |
| The `SpeechPostRefused` fault point and the test `a_refused_utterance_ends_failed_with_its_marks` | `crates/verbatim-faults/src/lib.rs`; legacy:old/verbatim-app/src/main.rs 2725 to 2800 | the fault point refuses the reducer inbox's wake, and the test becomes "a `Say` whose wake was refused is spoken at the reducer's next wake, with its one `Ended`" |
| `SpeechSettingsHost`: `synthesizers`, `active_synthesizer`, `switch_synthesizer(SwitchDone)`, `settings`, `setting`, `set_setting(change)`, `commit`, `revert`, `answer_to` | `lib.rs` 99 | `Describe`, `Switch`, `ChangeSpeechSetting` from the dialog, `Commit`, `Revert`, each with its `Responder`; descriptors and values only in answers |
| The ring's commands, today the reducer's effects on the manager's ring | `crates/verbatim-speech/src/host.rs` | `ChangeSpeechSetting` from a key and `SelectSpeechSetting` |
| `SpeechSettingsStore::saved` and `persist(synth, chosen, values)` | `host.rs` | `wanted`, loaded at start, and the saver's section writer (legacy:old/verbatim-app/src/saver.rs); `chosen` as the configured synthesizer in the section |
| `settle(deadline)`, at exit | `SpeechManager::settle` in `manager.rs` | nothing: every commit is posted to the saver at once, and the saver flushes at its exit |
| `SynthRegistry` and `SynthFactory`, the capture synth registered under `VERBATIM_TEST_AUDIO=null` | `registry.rs`; legacy:old/verbatim-app/src/main.rs 683 to 803 | the reducer's list of host synthesizers, eSpeak NG and OneCore; the in-process capture synth is not in it, since the end-to-end suite speaks through eSpeak NG ([verbatim-synth-capture](../../crates/verbatim-synth-capture/src/lib.rs)), and stays for the synthesizer contract's tests; the settings round-trip scenario that names it (`Settings::for_e2e("capture")`) names eSpeak NG |
| `VERBATIM_TEST_AUDIO=null` and `VERBATIM_RECORD_AUDIO=<file>`, writing the WAV and its `.start` file | legacy:old/verbatim-app/src/main.rs 594 and 703 | read by the reducer at its start, as the protocol's design says; the same tap, given to the mixer the reducer builds |
| `RUST_LOG` and `logs\<pid>\synth-<id>.log` for a host | [verbatim-synth-host](../../crates/verbatim-synth-host/src/lib.rs) | the same, set by Core's shell's launch with the logging design's one setup |
| `--pipe-in`, `--pipe-out`, `--synth` on the host's command line | `crates/verbatim-synth-host/src/lib.rs` | the same, given by Core's shell's `Launch` |
| Settings keys `[speech] synthesizer`, `[speech.synth_settings.<synth>]`, `[theme]` id, sound volume, say-all sounds, speaking sounded indications | `crates/verbatim-config/src/lib.rs` 133 to 165 | unchanged, read into `wanted` by the reducer and into the theme choice by Core |
| `xtask warm-speech` | `xtask/src/main.rs` | unchanged |

### Outputs

| What the old code gives | Who relies on it | Maps to |
|---|---|---|
| `SpeechEvents::utterance_queued(text)`, `audio_started`, `audio_heard`, `synthesis_started`, `synthesizer_audio`, `synth_timing`, `audio_to_mixer` | the latency ledger (legacy:old/verbatim-app/src/latency.rs) | the reducer's latency records, from its own inputs ([logging and latency](../../books/dev/src/reference/adr/0011-logging-and-latency.md), section 6) |
| `mark_reached` | old Core's say-all, as `QueueInput::MarkReached` | `SpeechProgress::Mark` |
| `marks_cancelled`, `marks_failed` | old Core, as `UtteranceCancelled` and `UtteranceFailed` | `Ended` alone, for a stopped and a failed utterance alike (section 5) |
| `utterance_ended(UtteranceEnding)` | the ledger; the control plane's `SpeechEnded` | the control plane frame, posted by the reducer with how it ended; `Ended` to Core |
| `sound_played`, `speech_paused` | the control plane's report of sounds; the ledger | Core's shell as it plays a sound; the reducer as it pauses |
| `Frame::Speech`, `SpeechStarted`, `SpeechEnded` to control-plane clients, the end-to-end harness among them | `Broadcast::speech`, `speech_started` and `speech_ended` in `crates/verbatim-control/src/plane/posting.rs` | the same frames, once per utterance (section 5), a public contract unchanged, posted to the control plane's thread |
| The `SpeakToken`, one speaker | "Only the reducer speaks" | Core alone mints utterances; the speech reducer is the only producer on the speech lane |
| Threads `verbatim-speech-queue` and `verbatim-synth` | thread priorities, the ownership check | the speech reducer's one thread |
| The mirror of descriptors and values, read by the GUI under a lock | `crates/verbatim-speech/src/host.rs` | gone: answers carry them |
| `HostedSynth`: lazy host start, the resend once to a new host, `HANG_TIMEOUT` judged when a request or wait runs, a new host's refused values, which the manager reads after each utterance | `crates/verbatim-synth-hosted/src/lib.rs` 550 to 586 | host links in the reducer; the resend kept as a requeue once from the last mark; the hang judged from `Read::Pending`; a new host's refused values read from its answers at `Ready` |
| The host protocol keyed by `UtteranceId` | `crates/verbatim-speech/src/hosting.rs` 32 to 112 | keyed by `OutputGeneration` (section 3) |
| The mark fallback, splitting a sequence for a synthesizer that cannot place marks, and the pitch fallback for one that cannot change pitch | `crates/verbatim-speech/src/manager.rs` | the extensions phase's synthesizer contract suite: no built-in synthesizer needs either, both placing marks and changing pitch themselves |
| `SourceControl`'s cancel counter, `SpeechLane::{register, mark, finish}` keyed by `UtteranceId`, `write` blocking on the room event, `Fallback` to real-time silence, `PlaybackEvent::Ended(Cancelled or Failed(String))` | `crates/verbatim-audio/src/mixer/mod.rs`, `mixer/builder.rs`, `mixer/lane.rs` and `mixer/speech_lane.rs` | `stop_below(generation)` as the one number; the lane keyed by `OutputGeneration`; `offer` and the `Writable` event; no silence fallback (section 8); the events section 9 keeps |
| `Mixer::format` and `underruns` mirrored into atomics, the running and ran-dry flags | the skeleton's kept-crate check | that check's fixes, unchanged by this design; read from the audio side (section 9) |

What other code relied on each deleted part is covered by a test that passes on the old code first: the latest key's rule, the one ending per utterance, a mark's job run when the voice skips a mark, the pause ended by stopping, a valid utterance behind a dropped one heard once, the resend to a new host, and a refused post spoken late, each written against today's manager before it goes (section 13).

## 13. Tests

Chosen from the rewrite's three kinds ([the rewrite's design](../../books/dev/src/reference/adr/0007-the-rewrite.md), "Three kinds of test"), each scripted.

- **Unit tests of the speech reducer**, logic that needs no recording, over the reducer stepped with a scripted host on a pipe pair, served by a test thread from the host protocol's order (a `Speak`'s frames, then `Done` or `Failed`; a cancel's `Done`), and the real mixer on the scripted device of `crates/verbatim-audio/tests/mixer/rig.rs`, with exact postconditions after each step: each sequence of section 10; a `Now` behind a `Now`; a `Next` behind the playing one; stopping while a frame is held; late `Finished`, `Mark` and `Pcm` of a stopped generation of the same utterance dropped; `DropStaleSpeech` of a waiting, a handed-on, a resumed and an ended utterance; the latest key at its boundary, `latest_key` equal to it kept; a host owing while the reducer holds its frame for longer than `HANG_TIMEOUT`, not ended, and one owing with its read pending, ended at its due and at no other wake; a launch that never answers; a switch replaced by a second; `Profiles` writing only the differences, and a restarted host given the stack's values; `ChangeSpeechSetting` from a key and from the dialog, by step and by value, at the bounds, older than the latest key, and with no settings; `Commit` and `Revert`. Each check is first run against a case broken on purpose: a second `Ended`, a mark after `Ended`, a `Say` older than the latest key spoken, a resumed utterance missing its language command.
- **Unit tests of Core's shell**: a theme change's `Say`s rendered with the old theme before the `Worked` step and the new after; the exit sound's reply answered at its end and at its failure.
- **Replay tests** over recordings of real applications: the speech reducer runs in the replay behind Core with the same scripted host on its pipe, timed as the recording's NVDA speech shows, so the replay enters the reducer by the one path production uses; its output with its stopping is compared with NVDA's delivered speech ("Comparison"). The recordings this design leans on: Notepad's caret keys typed fast, File Explorer's focus steps, a say-all in Notepad interrupted by a `Now` notification, and Shift during speech.
- **The real-API matrix**: WASAPI on a real device, a write after the device is removed, a reopen in another format, and the default held in exclusive mode; eSpeak NG and OneCore in their hosts, with a cancel during synthesis and a crash.
- **End-to-end scenarios**: a key stopping speech in Notepad; say-all interrupted by a notification and resumed; Shift's pause and a focus change; the synthesizer switched in the settings dialog while speaking; the rate changed by the ring and by the dialog's slider, then the dialog cancelled; a host killed mid-utterance; the start and exit sounds heard.

Measured at the build: key press to first audio, against today's; the gap between two utterances with eSpeak NG and OneCore; the speech reducer's wakes per second of speech; rendering's time on Core's thread per `Say`; the audio thread's calls into the audio client and its buffer waits, as the guardian's design says.

## 14. Costs and size

- **Speech path**: per utterance, rendering on Core's thread (a few microseconds, moved from the queue thread), one post to the speech reducer, one registration and one write to the host. Per host frame, one completion on the reducer's port, as today's synth thread read the pipe itself. While the lane is full, one `Writable` event per half lane through the device-events thread, where today the room event woke the synth thread. Per mark and per ending, one hop more than today: the device-events thread posts to the reducer, which posts to Core, where today it posted to Core directly. Device-state changes, sound endings and stopped generations' endings no longer reach the reducer. No lock.
- **Idle**: none. The reducer's wait has a timeout only while a host is starting, can be hung or is ending.
- **Memory**: one held frame per host at most, and the lane's capacity, as today.
- **Size**: NVDA's lines for this behaviour are about 1,681: `speech/manager.py` 773, `speech/priorities.py` 32, `synthSettingsRing.py` 240 and `synthDriverHandler.py` 636. Verbatim's estimate before the build is about 2,000, a ratio of about 1.2, a figure and not a gate; today's `manager.rs` and `HostedSynth` alone are 2,371.

## 15. Limitations

- A panic on the speech reducer or the audio thread restarts Core, about a second of silence, as [containment](containment.md) says; the utterance in progress is lost.
- With no audio device, speech waits silently; the log and the control plane's state say why, but the user is not told until a device arrives.
- An utterance that crashes its engine is heard from its last mark up to twice before it fails and say-all waits for a key; a host that keeps crashing is the extensions phase's backoff.
- A `Say` whose wake a port refused, which only a system out of memory does, waits for the reducer's next wake; with nothing playing that is the next item posted to it.
- A theme change takes effect only when its files are loaded, so speech in the meantime keeps the old theme.

## 16. Tables

### Facts

| Fact | Owner and one writer | Readers |
|---|---|---|
| Waiting and handed-on utterances, each one record | the speech reducer | the speech reducer |
| Each utterance's ending, once | the speech reducer, by its `UtteranceEnd` | Core's reducer |
| The latest key | the speech reducer, from the hook's `Pressed` | the speech reducer, at each `Say`'s and key change's arrival |
| The output generations and the lowest live generation | the speech reducer | the speech reducer, against the audio thread's events and the host's frames; the audio thread, through `SourceControl` |
| Playback's position: what has played, each mark reached | the audio thread | the speech reducer, through the device-events thread |
| The device's state, underruns and format | the audio thread | the device-events thread's log; the control plane |
| Speech settings saved (`wanted`) | the speech reducer, written only by `Commit` | the speech reducer, at `Revert`, at each `Ready` and when merging a stack; the saver, through the section writer |
| Settings applied by the running host, with its descriptors | the speech reducer, from the host's answers | the speech reducer; the dialog, through its answers |
| The ring's selection | the speech reducer | the speech reducer |
| The profile stack sent, in flight or applied | Core's reducer, `told_stack`, as the protocol has it | Core's reducer, to send a changed stack once |
| The profile stack in force for speech | the speech reducer, from each `Profiles` it takes | the speech reducer, to merge the saved values |
| The theme choice, and the details it reports | Core's reducer, committed at the theme's load | Core's reading |
| The loaded theme | Core's shell, installed in the step that commits the choice | Core's shell, rendering and playing sounds |
| Each host's link, its read and what it owes | the speech reducer | the speech reducer |
| Each host's process and job | Core's shell, as a child it launched for the speech reducer | Core's shell |
| The latency records, with each utterance's first audio | the speech reducer | the control plane, through `Latency`; `SpeechStarted` |
| The last key | the hook thread | the speech reducer's latency records |

No fact is held twice, checked by grep of the code this replaces: the old mirror (`crates/verbatim-speech/src/host.rs`), the GUI's theme handle and the `Input::Reported` copy in Core have no counterpart; the queue thread keeps no copy of where the focus is. The two stacks are the committed and in-flight versions the design principles name apart: they differ while a `Profiles` item is in the reducer's inbox, and each rule judges only its own. The theme choice and the loaded theme change in one step on one thread.

### Decisions made outside Core's running job

| Decision | Where | Facts | Sees them, in order? |
|---|---|---|---|
| Drop a `Say` older than the latest key | the speech reducer | the `Say`'s `latest_key`; the newest press's cancel | yes: the hook's post precedes Core's `Say` on the one inbox |
| Hand on the next utterance, and which | the speech reducer | its queues; what the host owes | yes: its own |
| Interrupt and requeue | the speech reducer | its queues; the handed-on list; each mark reached | yes: the mark is the audio thread's, posted before any later event of the generation |
| Stop by `StopAllSpeech`, a press or `DropStaleSpeech` | the speech reducer | the items, in inbox order; Core judged staleness at its commit | yes |
| Requeue after the device's format change | the speech reducer | the mixer's `Unplayable` | yes |
| A host is hung, or has ended | the speech reducer | what it owes, whether its read is pending and since when; its pipe's end in turn with its frames | yes |
| Start, switch or fall back to a synthesizer | the speech reducer | `Launched`, `Ready`, the pipe's end; the stack's synthesizer; the dialog's request | yes, in the order posted |
| Apply a setting's change, and which setting | the speech reducer | the change; the selection; the running host's descriptors | yes: its own |
| A speech lane is half free after being full | the audio thread | its own passes | yes: it alone takes from the lane, and the speech reducer alone writes |

### Mechanisms added to save calls, wake-ups or time

Handing on ahead of playback, kept from today: the next utterance is synthesized while the one before plays, saving the host's start in each gap between utterances. It adds no lifecycle: a handed-on utterance is the same record in the output's list, and the requeue it needs is the one the `Now` interrupt uses. The gap is measured at the build with eSpeak NG and OneCore on a say-all of long chunks.

### Lifecycle states added and removed

- Added, 26 variants in 11 enums: `Output` (3), `LatestKey` (2), `FromMark` (2), `Resent` (2), `Synth` (4), `Starting` (2), `Selection` (2), `Read` (2), `Owed` (3), `Asker` (2), `Ending` (2); the obligations `UtteranceEnd` and `HostOpen`, the latter Core's reused; and the message `ChangeSpeechSetting`'s three choices, `Which`, `Change` and `From`, which are parsed requests, not lifecycles.
- Timers: a host's start deadline from `Launch`, its hang judged from `Read::Pending.since`, and its two ending deadlines; each held in the variant that needs it.
- Removed: the queue thread's and the synth thread's states, the lanes' per-priority states, the cancel generation's shared state, the waiters, the settings mirror, the copied focus, the per-utterance validity, the hosted synthesizer's draining set, the room event's waits for the speech source, the GUI's theme handle and lane, the silence fallback, the dialog's separate `Set` path, and the state plan's `preempted` map, `WaitingForDuck` and `Ducking`, and the invariant on `Preempted`.

### Test tools

- **The scripted host** serves the host protocol on a real pipe. It can answer in any order its script says, which a real host cannot, so its script is written only from the host protocol's order, and the reducer ends a host that breaks it. It cannot produce a real engine's timing or a native crash, which the real-API matrix covers.
- **The scripted device** of the mixer's tests plays in steps the test sets, so it can be faster or slower than any real device, which changes only timing; it cannot produce a stall in the audio client, which the measurement covers.
- **Replay** uses the scripted host, its speech timed as the recording's NVDA speech shows; it cannot produce a host crash or a device loss, which the unit tests and end-to-end scenarios cover.

## Decided

Dickson's (2026-12-08): the names "speech reducer" and `ChangeSpeechSetting`'s one path; the on/off key for dropping stale focus speech, on by default; the audio side keeping what only it needs; a failed utterance ended as a stopped one is, as NVDA's; the message set as designed, with no `Theme` and no `Sound` item, rendering and sounds outside an utterance in Core's shell; and the speech reducer reading its hosts' pipes on its own port, in place of change 11's shell I/O thread.

Recorded as Claude's (2026-12-08), for Dickson to reverse: handing on ahead of playback kept, inside the one record per utterance; resumption and the expired-utterance rule as one requeue, in place of the `preempted` map; the voice in force at the mark computed at handing on; the resend after a host's end kept as one requeue from the last mark, an utterance failing at the second; the host protocol and the lane keyed by output generation, the mixer's cancel generation made the same number; the latest key judged at arrival only, an older key's settings change applied and its words dropped; a profile's values applied as `Profiles` arrives, and written at every `Ready`; the ring's selection held by the speech reducer; rendering in Core's shell, the theme loaded by its worker; sounds outside an utterance from Core's shell straight to the sounds lane; the device's format change requeuing; no silence fallback outside `VERBATIM_TEST_AUDIO=null`, the device's state logged by the audio side in its place; the `Writable` event in place of room waits; a host's hang judged only while it owes and its read is pending; `SpeechStarted` once per utterance; the capture synth left out of Verbatim's own list; ducking and `Source` left to their phases.
