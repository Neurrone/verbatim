# The speech reducer

The design for the first part of [the speech reducer's phase](../roadmap/speech-reducer.md) ("Order of the work"): the audio device's containment, the reducer that replaces the speech pipeline's two threads and shared locks, Core's side of the speech settings ([the settings design](settings-owner.md), "Speech") and the replay that runs the reducer. Claims about the code are of 26324403c, before any of it was built.

Terms:

- **Reducer**: the speech reducer, which owns everything said from Core's `Say` to the audio thread, and the running synthesizer.
- **Host**: a `verbatim-synth-host.exe`, one synthesizer in its own process, named by the `HostNumber` the reducer gives it.
- **Part**: a stretch of one utterance written to the host as one `Speak`, of at most 1,000 characters.
- **Place**: the start of an utterance, a point inside its text, or just after one of its marks.
- **Output generation**: the number each part gets as it is handed on, never reused. The host's requests and frames and the audio thread's records and events are keyed by it.
- **Live**: at or above the lowest live generation and outside the dropped range. The audio thread drops every record that is not.
- **Dropped range**: the one range of generations, `from..to`, dropped behind a part that plays on.
- **Epoch**: the number of one stretch in which audio converted for the device can play. It changes with the device's format and after an absence.

## Rulings

Dickson's:

- Core sends `ApplySpeech { request, synthesizers }`, `Say`, `StopAllSpeech` and `DropStaleSpeech`. The synthesizers are in the order to try, each with its final settings. Core merges the profiles and decides the fallbacks by what it lists; the reducer knows no profile.
- The reducer sends Core `SpeechApplied { request, running }`, `NoSpeech(tried)`, marks and endings. `running` is the running synthesizer with its settings and their values. Core says from it that the chosen synthesizer could not start.
- The hook sends `KeyPressed(key number)` and `TogglePause`.
- A host's `SettingApplied` carries every value the host now runs.
- Core's shell launches, closes and ends the hosts for the reducer. The extensions phase replaces the hosting, so nothing general is added for it.
- The reducer keeps the latency records in progress and posts each finished `LatencyRecord` to the control plane, which keeps the last 100 and answers `Latency` itself.
- Only messages with a caller now are built.
- A text over 1,000 characters goes to the synthesizer in pieces of at most 1,000, cut at the last sentence end, else clause, else word, else at the 1,000th character on a grapheme boundary. A piece is asked for only as the audio before it nears its end. NVDA does not split; the difference is pending, with a comparison of the pause at a join against uncut speech.
- `SYNTHS_START_LIMIT` stays. When OneCore passes it, eSpeak NG speaks and Core says why; OneCore's host is left to finish starting and is then closed, and nothing changes over by itself.
- `drop_stale_focus_speech`, in the settings file's `[speech]` section and `true` by default, is read by Core, never by the reducer.
- Speech with no audio device is lost, as in NVDA. It is never kept for a later device, nor played as silence.

## The device's containment

Built (`crates/verbatim-audio/src/mixer/state.rs`, `recover.rs`). Nothing plays silence in a device's place, since that made speech look heard and moved say-all on unheard.

- **The device's state** is one value the audio thread owns (Claude, 2026-12-23):
  - `Opening`: before the first open, or after a loss, until an open succeeds, Windows says there is no device (`E_NOTFOUND`), or the retry (`OPEN_RETRY`, one second after the first failed open, however many notices bring another between) fails too. Speech and sounds wait, no mark or end is told as reached, and cancels and pauses act.
  - `Playing(DeviceFormat)`.
  - `Absent(why)`: no device, a format the mixer cannot hold, or a failed open. The audio thread discards what it holds as it enters it. Everything held or new ends as failed with no mark reached, a sound outside an utterance is refused, and a pause ends. A notice or the retry can still open a device.
- **No busy reopen.** A stream that fails before it has played a frame, less than `OPEN_RETRY` after it opened, counts as a failed open. Any other loss reopens at once.
- **A failed wait** of the audio thread or the delivery thread, which only an invalid handle causes, panics, so Core is restarted ([containment](containment.md), 1.5) (Claude, 2026-12-23).
- **Stalls are measured.** The audio thread times each call into the audio client and hands any over 50 ms to the delivery thread, which logs it (Claude, 2026-12-23). No watch is designed before that shows one is needed ([ADR 0010](../../books/dev/src/reference/adr/0010-the-guardian.md)).
- **`VERBATIM_TEST_AUDIO=null`** plays on `SilentDevice` by choice, as now.

NVDA tries one reopen at a loss and then loses that audio (`nvda/source/nvwave.py` 293 to 358, `nvda/nvdaHelper/local/wasapi.cpp` 380 to 405). The second in `Opening` is Verbatim's own: the first reopen after a format change fails, and one moments later succeeds.

## Threads and the reducer's one wait

**`verbatim-speech`**, the reducer's thread, replaces `verbatim-speech-queue` and `verbatim-synth`, at `Highest` as the delivery thread is. **`verbatim-audio`** plays, and the delivery thread posts what it reports.

One completion port carries everything the reducer takes: `PortQueue<ToSpeech>` (`crates/verbatim-process/src/port_queue.rs`), today's speech queue, extended so that it also associates files and gives back their completions, `Received::Io(completion)`. Its files' keys start above its two own.

- The hook's post stays exactly today's: `Poster::send`, one `PostQueuedCompletionStatus` carrying a boxed item, with no lock and no wait, stamped by key and place (`HookStamp`).
- A `RootPort` inbox is not used. Any of its wakes drains its whole channel, so a `Say` could be taken ahead of a cut posted first. In a `PortQueue` the packet is the item, so all posters share one order, on which the latest key's rule rests.
- **A cut is never behind more than one read a host.** `PortReader::take` makes up to 16 reads a turn. One read a turn is `take_one` and `read_on`: `take_one` hands on the frames of a completed read and starts no other; `read_on` starts the next. If that read completes at once, `read_on` keeps what it brought and posts the reader's own key, as `Reading::Yielded` does, so the frames come at a later turn, behind whatever was posted before.

**A refused post**, which only a system out of memory causes:

| Poster | What it does |
|---|---|
| The hook | keeps it and posts it ahead of its next key's, as today (`Posts::flush`) |
| Core's shell, a `Say` | posts itself `Item::Unsaid(utterance)`, whose job is the utterance's `Ended`, and tells the plane it failed |
| Core's shell, `ApplySpeech` | Core ends with `CoreEnd::NoSpeech` |
| Core's shell, another item | logs a defect; a `Launched` not posted ends its host |
| The delivery thread | keeps it and posts it ahead of its next, logging once |
| The reducer, to Core | nothing: Core's inbox is a `RootPort`, whose channel holds the item though its wake was refused, so Core takes it at its next wake |
| The reducer, to the plane | logs it, as today's posts to the plane |

## Messages

| From | Item (`ToSpeech`) | Holds |
|---|---|---|
| Core's shell | `Say` | the utterance, its rendered `SpeechSequence`, the latest key as it was said if a key caused it, its latency path, the last key Core took |
| Core's shell | `ApplySpeech` | the request; synthesizers to try, each its `SynthId` and settings |
| Core's shell | `StopAllSpeech`, `DropStaleSpeech(ids)` | |
| Core's shell | `Launched { host, ends }`, `LaunchFailed { host, why }`, `Exited { host, end }` | the pipe's ends are no content of the line |
| Core's shell | `Quitting(channel)`, `Checkpoint(root part)` | the channel is no content of the line |
| Hook | `KeyPressed(KeySeq)`, `TogglePause` | |
| Delivery thread | `Played` | the event, below |
| A host's pipe | `FromHost` | today's (`crates/verbatim-speech/src/hosting.rs`) keyed by generation, with `SettingApplied { refused, values }` |

| To | Item |
|---|---|
| Core's inbox, `Item::Spoke` | `Mark { utterance, mark, reached }`, `Ended { utterance }`, `SpeechApplied { request, running }`, `NoSpeech(tried)` |
| Core's inbox, `Item::Host` | `Launch { host, synthesizer }`, `ClosePipe(host)`, `EndChild(host, why)`, which Core's shell acts on and Core's reducer never sees |
| A host, `ToHost` | `Speak { generation, sequence }`, `Cancel(generation)`, `SetSetting { id, value }` |
| The audio thread | through the lane and its controls, below |
| The control plane | speech started, ended and paused, a finished `LatencyRecord`, the running synthesizer's id |

- `places_marks` and `changes_pitch` leave the host's description: both synthesizers do both.
- Synthesizers cross as ids. "Windows OneCore voices could not be started. Using eSpeak NG." becomes a phrase of two ids whose names the renderer finds.
- **Sounds outside an utterance** never reach the reducer: Core's shell plays them on the mixer's sounds lane, as now, so no stopping of speech touches them.

## The queue and handing on

One queue, first in, first out. `Say` carries no priority, since Core sends none (`Renderer` writes only `SpeechPriority::Queued`).

- **`hand_on` runs at the end of every step**, and is the one function that makes a part: for a first handing-on, a next piece and whatever was handed back. It acts when the device has a format, the host owes no `Speak`, and fewer than 32 parts are handed on, half of what a source tracks (`TRACKED`). It takes the rest of the last utterance handed on, else the front of the queue. If the host is gone, it starts it again instead. A pause does not stop it.
- **A part** starts with the pitch in force at its place and keeps the sequence's language, the only other voice command a `SpeechSequence` has, as NVDA restores its parameters (`nvda/source/speech/manager.py` 448 to 456). `hand_on` mints its generation, registers it in the lane, then writes `Speak`. A part with no words is not given to the host: its marks and sounds and its `Finish` are pushed at once, behind the part before, which the host has given whole.
- **A cut** looks only at the next 1,000 characters (Unicode scalar values) of the text, spaces after a cut going with the piece before. `verbatim-text`'s `Segmenter` is given that window alone, and the window's last sentence or word range is no end, since the text goes on past it. A clause ends at a comma, semicolon or colon followed by white space, or its full-width form. A word ends by ICU's rules, in Chinese too, since jieba's dictionary, which other words in Chinese come from, took 80 ms to load on this thread and ICU's under 1 ms (Claude, 2026-12-23). A grapheme longer than the window is cut at the 1,000th character, so every piece makes progress. No cut falls inside a mark, a sound or a pitch change.
- **The latest key.** A `Say` whose key is older than the newest `KeyPressed` ends at once, unspoken; one that no key caused is not judged. `KeyPressed` also stops everything held. The hook posts it before it tells Core of the key, so no later `Say` overtakes it.
- **Stopping** ends each utterance held with one `Ended`, raises the lowest live generation past every part, writes `Cancel` for the part the host owes, and ends a pause.
- **Dropping from a part on** is the one way to take back part of what is handed on (Claude, 2026-12-23):
  - With no unfinished part before it, the lowest live generation is raised past every part, as in stopping.
  - Otherwise the dropped range becomes `from..to`, `from` the part's generation and `to` the next one to be minted. If the range in force still lies above the first part held, `from` is the lower of the two starts, so there is only ever one range. If it lies below, the lowest live generation is first raised to the first part held, which covers it.
  - Every part from there on is let go. An utterance none of whose parts is left goes back to the front of the queue, in order, at its last place reached; one with a part left goes on from the end of that part. Their new parts come at once, above `to`.
- **Stale speech.** `DropStaleSpeech` removes the named utterances waiting and drops from the first part of the first one handed on; each named ends, and the rest are handed on again. So a valid utterance playing in front is never touched, as in NVDA, which judges each utterance at its turn (481 to 510, 565 to 580).
- **A failed synthesis**, `Failed(generation)`, drops from its utterance's first part and ends it; what was unheard is not heard, as today.
- **Pause** is a fact of its own, not of what is handed on, so it survives everything that hands speech back. Shift sets it while anything waits or is handed on, and clears it. A `Say` while paused stops everything first (`nvda/source/speech/speech.py` 1159 to 1160). A step that leaves nothing waiting and nothing handed on clears it.
- **Marks and endings.** A mark reached is posted with the audio thread's time and moves the utterance's place. At the last part's end the utterance's last mark is posted if it stands in that part and was not reached, and then `Ended`; one in an earlier part, which playback skipped, is not told. A failed or stopped utterance gets `Ended` alone. An event of a generation no longer held is dropped.
- **An utterance's start** is told once, at its first part's.

## Feeding the audio thread

The lane never answers the reducer and never makes it wait. What the audio thread did comes back only as posted events, so the replay needs nothing else.

- **Records**: `Register { generation, epoch }`, `Frames`, `Mark`, `Sound`, `Finish` and `Room(number)`, each but `Room` with its generation. There is no record of a failure or a cancel.
- **Controls**: the lowest live generation; the dropped range, both ends in one atomic value of two 32-bit numbers; the pause. Each is one store and a wake. The reducer writes them in that order and the pass reads them in the opposite order, before any record, so a pass that sees speech resumed or the range replaced also sees what was raised before it.
- **A pass drops** every record of a part that is not live or whose epoch is not the device's, `Mark` and `Sound` with it. So no mark fires for audio that could not play. What it already holds of such a part it removes, from the middle where a range says so, and the device's queue is discarded only if it holds some of it.
- **The events** (`Played`):

| Event | What the reducer does |
|---|---|
| `Started { generation, at, clocked }`, `Heard { generation, at }` | tells the start; completes latency stages |
| `Mark { generation, mark, at }` | posts it to Core; moves the place |
| `Finished { generation, at }` | the part ended; the utterance too, if it was the last |
| `Room(number)` | gives back what it closed |
| `SoundEnded(id)` | passes on the end of the exit's sound |
| `Device(Opening)`, `Device(Playing { format, epoch })`, `Device(Absent)` | below |

- **What has not come back is one count**, kept by the reducer across all parts and never reset. A `Room` closes a stretch: after each 250 ms of a part's audio, after its `Finish`, and, where it is dropped before that, at once. The reducer notes each stretch's records, audio and generation. The audio thread gives every `Room` back once: when what is before it has played, or as it takes it if it is dropped, with no device too.
- **The host is read on** only while less than one second of live audio, and few enough records of any kind that the largest read still fits the ring, have not come back. The ring is therefore never full. If it is, the count is wrong, and the reducer panics, which restarts Core. A host that is starting is read whatever is out, since it sends no audio.
- **One second** is a starting value (Claude, 2026-12-23). The host writes a piece's audio on its one thread, so it starts the next only once the last chunk is taken, which today leaves about 80 ms unplayed (the mixer's 40 ms ahead and the device's 40 ms buffer). OneCore took 82 ms for 1,000 characters (main session, 2026-12-23: this machine, idle, Microsoft David, a median of five through PowerShell). The build's own measurement replaces both.
- **Only the lane holds it.** The mixer's store stays at 90 ms, since `source_capacity` also decides which formats fit (`fits`). The speech ring goes from 1,024 to 4,096 records of 480 samples, about 8 MB, which is 1.28 seconds in the largest format, eight channels at 192 kHz. A dropped ring is emptied in one pass, which the measured worst case then covers (`the_audio_pass_fits_a_device_period_at_its_worst`).
- **Leading silence** is trimmed at each part's start by the chunk's count of quiet frames (`Trimmer`).
- **The device.** Nothing is handed on before the first `Playing`, whose format the reducer converts to. The same epoch after `Opening` changes nothing: the audio thread goes on where it stopped. A new epoch drops from the first part, so what was handed on is handed on again. `Absent` stops everything, each utterance ending as failed, and each `Say` until the next `Playing` ends so at once. An open after an absence has a new epoch, so nothing left of an ended utterance plays.
- **Nothing reaching the device.** While the device is `Playing` and speech is not paused, 5 seconds with a closed live stretch not come back and no event is logged once as a defect. The time runs from the latest of the stretch's closing, the last event and the last resume. A host that stalls leaves its last stretch open, so the device is not blamed for it. The check does nothing else (Claude, 2026-12-23).

## The synthesizer's hosts

- **A start** tries the list in order: `Launch`, then `Ready`, then every setting's `SettingApplied`. All but the last share `SYNTHS_START_LIMIT`, counted from the first one's start, and the last has `LAST_SYNTH_START_LIMIT`, counted from its own, as today (`start_first_available`). A setting refused is logged and the host's own value stays. A host lost or too slow at a setting is given up for the next; the last one is started again without that setting and those after it, as the old start kept it, with `LAST_SYNTH_START_LIMIT` anew. Each such start gives at least one setting fewer, so they come to an end.
- **One given up for time** goes to `ending` as `Finishing`: its `Ready` closes its pipe. After 60 seconds it is ended (Claude, 2026-12-23).
- **None left**: `NoSpeech(tried)`.
- **An exit told before its pipe's end** is kept as `Ending::Exited`: what the host had sent is still read, and at the pipe's end no exit is waited for.
- **A running host ends** when its read ends, a write fails, a frame is malformed or out of turn, or it is hung. The part it owed is dropped from there on and handed back. What it had already sent whole plays on, so nothing heard is said twice.
- **It is started again** when `hand_on` next has something for it, as today, with the values it ran. The start has `LAST_SYNTH_START_LIMIT` in all (Claude, 2026-12-23) and answers no request. If it fails or passes its limit, the utterance it was started for ends as failed, and the next one tries again; no other synthesizer is tried. An utterance outlives one host's end: at a second while its part is owed, it ends as failed.
- **What a restart costs the settings** (Claude, 2026-12-23). One that passes its limit costs none, since a busy machine is no fault of a setting: the next start gives every value again. One whose host is lost with settings unanswered costs the first of them, which is what the host was at, and no other. So an engine that dies at every setting ends one utterance for each, and then runs with its own values.
- **What a start drops is named**: a warning lists the settings, and the plane is told `Unstarted`, whose step names the setting the host was at.
- **Hung** means that `HANG_TIMEOUT` (10 seconds) has passed since the later of the issue of the read in flight and the time the host first owed something. While the reducer holds back its next read, no clock runs.
- **Closing.** On `ClosePipe` the reducer's shell closes its writer, cancels the read in flight (`PortReader::cancel`) and keeps the reader until that read's completion has come (`settle`), when it drops both ends. Core's shell starts the wait for the exit, which comes as `Exited`; not within a second, `EndChild`.
- **In Core's shell** a host is a second kind of child in its table: launched on a launch thread like a reader's (`launch.rs`), its pipe's ends handed to the reducer, its exit waited for and its code read as a reader's is. It is no `Peer` of Core's reducer.

## Core's start

Today `Speech::start` runs on Core's thread, before the hook is installed and before the reducer is made, for up to 12 seconds, inside the guardian's 14.

- `Devices::start` makes the port, the lane and the threads and returns. The hook is installed at once.
- `ApplySpeech` is the first effect of `Reducer::new`, sent once. What Core says meanwhile waits in the reducer's queue; a key drops it, as any speech.
- **Core's `Ready`** also waits for `SpeechApplied`, so that the end-to-end harness starts as late as today. `started`, which the guardian reads, does not.
- **The guardian's start limit** then covers only Core's own start. It stays 14 seconds; the compile-time check that it exceeds the synthesizers' limits goes. A slow synthesizer is no longer judged a hung Core.
- **`NoSpeech`** ends Core with `CoreEnd::NoSpeech`, which exists and nothing makes: today it is `CoreEnd::Defect`. The guardian counts either and restarts Core, up to the breaker's third in two minutes.
- **The fallback's words** are said before the first focus where the answer comes first, as today, else when it comes, behind what waits.

## Quit, idle and latency

- **Quit** keeps its order (`CoreShell::wind_down`), all within `EXIT_LIMIT`, 2 seconds. As it starts, the shell makes a channel, posts one end in `Quitting`, then plays the exit sound or, where the theme gives words, posts a `Say`, and notes the id. From `Quitting` on the reducer's shell sends each ending of an utterance that is not Core's, and each `SoundEnded`, on that channel; Core's shell waits, until its bound, for the id it noted, so the end of an earlier sound is no answer. A sound refused is not waited for. This replaces `EarconHeard` and its lock. Hosts end with Core's job.
- **Idle.** The harness needs every utterance's `Speech` frame before the answer. Core's shell posts that frame itself as it applies `Effect::Say`, so `Effect::AnswerAfterSpeech` becomes an ordinary `Effect::Answer` and `after_queued` goes.
- **Latency.** The ledger's records live in the reducer with no lock ([ADR 0011](../../books/dev/src/reference/adr/0011-logging-and-latency.md)). The line's last key is today an atomic the hook writes, `LastKey`, which no line of the reducer holds. It becomes the last key Core took, carried in the `Say`; a key still on its way to Core is not counted (Claude, 2026-12-23). The host's request is made and written in the step that asks for it, so the stage `SynthRequest` goes and its time is in `ToHost`. A `Heard` whose time cannot be placed on the run's clock carries none, and leaves the utterance no line.

## Sequences

The recorded lines are the reducer's own thread's unless named. NVDA says the same unless stated.

| Sequence | Heard | NVDA | What holds each input |
|---|---|---|---|
| A press as "OK button" plays its last frame | it to its end or cut within a pass, then the next item | the same (`speech.py` 217 to 233, `manager.py` 768 to 773) | `take` of `KeyPressed` or `Finished`, whichever came first |
| Press 6's cut before the `Say` of press 5's "Apples" | only "Bananas" | the same | the `KeyPressed` take, then the `Say`'s, with its key |
| A focus moves on by itself while its announcement plays | "Name edit" stops, "Password edit" | the same (565 to 580) | `take` of `DropStaleSpeech`; the place from `Mark` takes |
| "Save As dialog" plays, "File name edit" is behind it and becomes stale | the title to its end, then the new focus | the same (481 to 510). Today Verbatim cuts the title too | the same |
| The same; then a second stale one behind a valid one, the title still playing | the title, the valid one, the newest | the same | both takes; the wider range follows from them |
| "Saved", stale, plays with a valid "Chapter two" behind | "Saved" stops, "Chapter two" once, whole | the same. Today "Chapter two" is lost ([the focus parity entry](../parity/focus-events.md)) | the same |
| A line of 100,000 characters, stopped after a minute | the text, with a join each 1,000 characters | sends it whole, OneCore synthesizing it all before the first sound (`synthDrivers/oneCore.py` 304 to 322, 459 to 504) | the `Say`'s line; `Room` takes; `synth` answers |
| Shift, then a focus change | the pause, then only the new focus | the same | `TogglePause` and `Say` takes |
| Shift in "Chapter two", whose host then crashes, or whose device returns in another format | nothing until Shift; then it goes on from its last mark or piece | the format: the same; a crash ends NVDA | `TogglePause`, the read's end or `Device` |
| The device lost and back within a second, same format | goes on where it stopped | the same (`wasapi.cpp` 380 to 405) | `Device` takes |
| The same, in another format | the utterance again from its last mark or piece | goes on where it stopped; pending | `Device` take with its epoch |
| No device: "Downloads folder" is said, then headphones go in | nothing; the next announcement is heard | the same (`nvwave.py` 293 to 358) | `Device` and `Say` takes |
| A host crash as "Line 3" is being synthesized | "Line 3" again from its last mark or piece; at a second crash it ends | an engine's crash ends NVDA | the read's end, `Launched`, `synth` answers |
| OneCore too slow at the start | what waited, in eSpeak NG, then the words that say so; a key drops them | waits; at a failure falls back in silence (`synthDriverHandler.py` 504 to 579) | `take` timer; `Launched`, `synth` answers |
| No synthesizer starts | the start sound, then a restart | its silent synthesizer | the same, and `NoSpeech`'s `send` |
| Quit while speaking | speech stops, the exit sound whole | the same | Core's `send`s and exit lines |

## The recording and the replay

The reducer's thread is a replayed thread on the same `Turns` as Core's (`crates/verbatim-windows-calls`), named in `threads.rs`.

| Input or output | Line | Missing today |
|---|---|---|
| Core's items | the `send` on `ToSpeech` in Core's turn; the reducer's `take` names it | the `take`; in the `Say`, its latency path, which `Handed` leaves out, and the last key |
| The hook's items | `Take::Key`, with content | the `take` |
| The delivery thread's | `Take::Pass`, with the pass's number and content; it exists and no live code makes it | the pass's number in the event |
| A host's frame | its `synth` answer, written as it is taken, named by the `take`; a chunk's audio as rate, channels, samples, quiet frames and hash | the host's number, the generation, the `take`; the loader lets a `take` name an answer |
| A read's end or a failed write | a `synth` answer `Ended` with its reason | all of it, today a log line |
| Its timer | `Take::Timer` | the `take` |
| Its clock | the input's line's own time; `clock` for each later step of the turn | the lines |
| To a host | a `synth` command | the generation |
| To Core | `send` on `SpeechToCore` | nothing |
| To the lane and its controls | `send` on a new route, `SpeechToAudio`: every record but `Frames`, which the answers determine | the route and lines |
| What it tells the plane | the `speech` lines, as now | nothing |
| Its state | `Part::Speech` at its `Checkpoint` item, named by Core's root part, which names none today | the part; a sound inside an utterance is written as which it is and not read back (`SpeechItem::Sound`), so the replay reads it as an id with no samples |

- **The replay runs the reducer's own code** over these takes, and its Core's: `SpeechToCore` stops being a route from outside, so Core takes the replayed reducer's marks and endings. Each thing it hands on is held against its thread's next line; a difference is a departure.
- **Samples are opaque.** The reducer decides on a chunk's format, count and quiet frames only. Its shell converts and pushes; the replay's lane keeps nothing.
- **The audio thread is not run.** Its events are its takes. One that names a generation or a `Room` the replayed reducer never gave is a miss.
- **`commands.rs`** (`crates/verbatim-scenario-replay/src/`) keeps the whole-run checks that no replayed code makes: an utterance that never ended though a later one was heard, one heard that no host was given, and an event's sound with no line that it was played. Its comparisons of commands, order and endings go, since the replay makes those again.
- The line format's `VERSION` goes to 2. No older recording is read.

## Types

```rust
struct SpeechReducer { queue: VecDeque<Utterance>, handed: VecDeque<Handed>, pause: Pause, lowest: OutputGeneration, dropped: Option<Range<OutputGeneration>>, next: OutputGeneration, unreturned: Unreturned, latest_key: Option<KeySeq>, synth: Synth, ending: BTreeMap<HostNumber, Ending>, device: Device, latency: Records, ends: Receiver<Traced>, _not_send: NotSend }
struct Utterance { end: UtteranceEnd, language: Option<String>, items: Vec<SpeechItem>, from: Place, started: Started, handed_back: HandedBack }
struct Handed { utterance: Utterance, parts: NonEmpty<Part>, rest: Option<Place> }
struct Part { generation: OutputGeneration, from: Place }
enum Pause { Off, On }
struct Unreturned { stretches: BTreeMap<RoomNumber, Closed>, open: Option<Stretch>, next: RoomNumber, watch: Watch }
struct Stretch { generation: OutputGeneration, records: u32, audio: Duration }
struct Closed { stretch: Stretch, at: Time }
enum Watch { Since(Time), Logged }
enum Synth { Unasked, Starting(Attempt), Running(Running), Failed }
struct Attempt { request: RequestNumber, trying: Wanted, left: VecDeque<Wanted>, tried: Vec<Unstarted>, due: Time, link: StartingLink }
struct Running { synthesizer: SynthId, values: Values, host: Host }
enum Host { Up(Up), Gone, Restarting { due: Time, link: StartingLink } }
enum StartingLink { Launching(HostNumber), Awaiting(Up), Applying(Applying) }
struct Applying { up: Up, description: HostDescription }
struct Up { host: HostNumber, read: Read, owes: Owes }
enum Read { InFlight { since: Time }, HeldBack }
enum Owes { Nothing, Since { first: Time, owed: NonEmpty<Owed> } }
enum Owed { Ready, Speak { generation: OutputGeneration, leading: Leading }, Drain(OutputGeneration), Setting(SettingId) }
enum Leading { Silence, Passed }
enum Ending { Finishing { due: Time }, Closing { due: Time }, Ended, Exited }
enum Device { Opening(Option<Opened>), Playing(Opened), Absent }
struct Opened { format: DeviceFormat, epoch: Epoch }
```

- **`UtteranceEnd`** is the duty to post one `Ended`, not `Clone`, consumed as it is posted. Its drop sends its utterance on the channel the reducer holds as `ends`, as Core's `Ticket` sends its `Notice` (`crates/verbatim-core-rewrite/src/machinery/tickets.rs`). The step drains `ends` last, posts each `Ended` and logs a defect. The sender is not saved, so what is read back is a state of another type, whose utterances hold their number and trace alone; `State::restored` makes the reducer's state of it with the reducer's new sender.
- `HostNumber` names a pipe the reducer's shell holds. The reducer holds no handle, so its whole state is data and any turn's end can be saved.
- The reducer is a pure step, `step(ToSpeech or frame or time) -> Vec<Effect>`, in `verbatim-speech`, a logic crate. Its shell, with the port, pipes and lane, is in `verbatim-core-shell`.

## Tables

### Facts

| Fact | Owner | Writers | Readers |
|---|---|---|---|
| What waits, what is handed on, each utterance's place | the reducer | its step | its step |
| Whether speech is paused | the reducer, `pause` | its step | its step; the pass, as a control |
| The newest key whose cut speech took | the reducer, `latest_key` | `KeyPressed` | the `Say`'s judgement |
| The newest key as something was said | Core | its keys | the `Say` |
| What the host runs: synthesizer, values | the reducer, `Running` | the host's answers | a restarted host; Core and the plane through its messages |
| Which synthesizer runs, as answered `Status` | the control plane | the reducer's post | `Status` |
| What has not come back from the audio thread | the reducer, `unreturned` | its pushes; `Room` | reading the host on; the five-second check |
| Which generations are live | the reducer; the audio thread applies them | the reducer | the pass |
| What has played; the device's state and epoch | the audio thread | its pass and recovery | the reducer, by events |
| A host's process and exit wait | Core's shell | the shell | the shell |
| Latency records in progress; the last 100 finished | the reducer; the control plane | each its own | `Latency` |

### Decisions

| Decision, outside Core's job | Who | Facts, and whether it sees them in order |
|---|---|---|
| Speak, drop or stop | the reducer | its queue and the hook's and Core's items: yes, one port |
| Which synthesizer runs | the reducer | Core's list, launches, hosts' frames, its clock: yes |
| Which utterance is stale | Core | the focus: yes; the reducer only carries it out |
| When to read a host on | the reducer | its pushes and `Room`: yes |
| What plays in a pass | the audio thread | controls and records, compared by number: yes |
| Reopen the device, or call it absent | the audio thread | its errors and Windows' notices: yes |

### Mechanisms

| Added | Justified by |
|---|---|
| One second ahead, `Room` | the measurement in "Feeding the audio thread", made again by the build |
| Pieces | the ruling; bounds the memory and the time an abandoned synthesis holds a host |
| The dropped range | none for time: it keeps a valid utterance playing in front whole |

Removed: the synth thread, the cancel token, the room event, `Fallback`, the settings mirror's locks, `Waiters`, the ledger's lock, `after_queued`.

### States

What each input does; `hand_on` then runs, and a step that leaves nothing held clears the pause:

| Input | Nothing handed on | Something handed on | Pause |
|---|---|---|---|
| `Say` | queue | queue | if on, everything held stops first, and it goes off |
| `KeyPressed`, `StopAllSpeech` | the queue ends | everything held stops | off |
| `TogglePause` | acts if something waits | acts | turns over |
| `DropStaleSpeech` | named ones leave the queue | drop from the first named part | kept |
| `Failed` | cannot be: the part was dropped, so it is drained | drop from its utterance's first part, which ends | kept |
| A host's end | `Gone` | its owed part handed back, or its utterance failed at the second; `Gone` | kept |
| A restart that fails | the front of the queue ends as failed | the last one handed on ends if it has a rest, else the front of the queue | kept |
| `Finished` | dropped | the part goes; `Ended` at the last | kept |
| `Device(Playing)`, new epoch | the format is taken | drop from the first part | kept |
| `Device(Playing)`, same epoch, or `Opening` | the format stands | nothing | kept |
| `Device(Absent)` | the queue ends as failed | everything held stops, as failed | off |

While the synthesizer is `Unasked`, before `ApplySpeech`, or `Starting`, or the device is `Opening` for the first time, items queue and nothing is handed on. While `Absent`, nothing is held. `Failed` is left only by Core's end.

**Nothing but a drop needs to name the range.** A stop, `Absent`, a new epoch, and a drop from the first part each raise the lowest live generation past every generation minted, `to` included, so the range covers nothing live. A failure and a host's end are themselves drops, which widen it or raise past it. `Finished` changes no control: what is before the range is still above the lowest. Every new part is minted at or above `to`.

Invalid values the types still hold:

| Type | Invalid value | Why |
|---|---|---|
| `Place` | past its sequence's end | an index; only the sequence's own functions make one, unit-tested |
| `Handed.rest` | on any but the last handed on | `hand_on` takes the rest before the queue, and a drop leaves a rest only on what is then last |
| `Pause::On` | with nothing held | cleared at each step's end, in one place |
| `dropped` | a range below the lowest live generation | harmless: it names nothing live |
| `Owes::Since.owed` | an order the host would not answer in | the pipe's order; a frame out of turn ends the host |

### Order

| Rule | Kept by |
|---|---|
| A cut is taken before any `Say` said after it | the hook posts it before Core's item; one port, first in, first out |
| One `Ended` for each utterance | `UtteranceEnd`, consumed |
| A part is registered before its `Speak` | `hand_on` alone mints a generation |
| Settings before the first `Speak` | only the last `SettingApplied` makes a host `Up`, and `hand_on` takes one |
| What is let go is dropped before anything new plays | in a step no control follows a part's registering or its `Speak`: `hand_on` runs last; the pass reads the controls before the records |
| The plane has the synthesizer's name before Core has `SpeechApplied`, and an utterance's end before Core has it | the order of the step's effects |
| A latency record before the frame of the event that finished it | the order of the step's effects, at a start and at an end |
| Nothing stopped plays as a pause ends | the lowest live generation is stored before the pause and read after it |
| A range is replaced only when its generations are below the lowest live one, or inside the new range | the drop's one function; the range is stored after the lowest and read before it |
| `Device(Playing)` before any record of the new epoch | the reducer converts to an epoch only once it has taken it |
| Every event of an epoch before the next `Device` | one outbound ring, filled by the audio thread in order |
| No `Mark` of audio converted for an old epoch | its part's epoch, compared as the record is taken and as the device opens |
| The `Speech` frame before the idle answer | both are Core's thread's posts to the plane |
| `ApplySpeech` before the first `Say` | the first effect of Core's first step |
| `Quitting` before the exit's `Say` | two posts of Core's thread to one port; the sound's end comes by the same port, and it plays after |

### Threads

| Resource | Uses | Blocks on it | Drops it |
|---|---|---|---|
| The reducer's port | any thread posts | the reducer | the process's end |
| Hosts' pipes | the reducer | none: overlapped | the reducer, once the read in flight has completed |
| Hosts' processes, jobs and waits | Core's thread | none | Core's thread |
| The lane, the controls | the reducer | none | the reducer |
| The audio client | the audio thread | the audio thread | the audio thread |
| The outbound ring | the audio thread fills, the delivery thread empties | the delivery thread | the mixer |
| The exit's channel | the reducer sends, Core's thread takes | Core's thread, until its bound | Core's end |

### Lifetimes

| Resource | Owner | Until |
|---|---|---|
| An utterance and its sounds | the reducer; samples also in the lane's record | its `Ended`; the record's return by the outbound ring |
| A host | the reducer decides, Core's shell holds | `Exited` |
| A generation | the reducer | its `Finished`, or its drop |
| A stretch not come back | the reducer | its `Room`, which every one has |
| A latency record | the reducer | finished and posted, or the utterance's end; the oldest leaves past 256 |

### Failures

| Failure | Becomes |
|---|---|
| A launch fails, or none by its due | `LaunchFailed`, or the timer: the next synthesizer; at a restart, the utterance's end |
| `Unavailable` | the next synthesizer; at a restart, the utterance's end |
| A host lost at a setting | the next synthesizer, or the last again without that setting and those after it; at a restart, the utterance's end, and the next start without that setting alone |
| A start too slow at a setting | the same at the first start; at a restart, the utterance's end, and the next start with every setting |
| `Failed(generation)` | that utterance's `Ended`; a warning |
| The pipe ends or fails; a malformed frame; a hang | the host's end: its owed part handed back, once |
| No device, or one refused | `Device(Absent)`: every utterance's `Ended`, as failed |
| Another format | a new epoch: handed on again |
| The ring full | a broken count: a panic |
| A sound that cannot be converted | not played; a `fault` line, as today |
| A panic on any of the three threads | Core's restart |

### Test tools

| Tool | Makes that the real one cannot | Cannot make |
|---|---|---|
| The reducer stepped in unit tests | an event or frame in an order no host or pass gives | anything of Windows; so each test's order is one that a recording or the real parts below show |
| `Rig`'s scripted device (`crates/verbatim-audio/tests/mixer/rig.rs`) | a failure at a chosen call | a driver's stall |
| The scripted host driver over real pipes (`crates/verbatim-synth-host/tests/protocol.rs`) | a hang, a crash or a refusal at a chosen point | an engine's timing |

## What the replaced code did

The uses were found by grep over `crates/` and `xtask/`. "A case" is a unit test of the reducer; each old test passes on the old code before its case is written.

| Old | Becomes, with its test |
|---|---|
| `SpeechManager`, its two threads, `QueueEvent`, `CoreCommand`, `SpeechInbox` | the reducer and `ToSpeech`. `xtask/src/ownership.rs`'s hook rule names it |
| Lanes `Next` and `Interrupt`; `interrupt_cancels_current_and_queued_each_exactly_once` | no caller but the old GUI's theme preview; `SpeechPriority` leaves `Utterance` for the preview's own call. "Each exactly once" is a stop's case. Open, below |
| `next_lane_jumps_ahead_of_queued_and_each_completes_once_played` | "each completes once played" is a case; the lane's half is named in the phase file's notifications item |
| `speech_an_earlier_key_caused_is_dropped_after_a_later_keys_cancel`, `a_pause_holds_speech_until_resumed_and_new_speech_cancels_it`, `failed_synthesis_ends_the_utterance_as_failed_and_speech_carries_on` | cases |
| `utterances_with_marks_cut_off_are_reported_with_their_marks`, `an_utterance_with_marks_that_fails_is_reported_as_failed` | cases: one `Ended` and no mark. The marks unreached need no report, as Core drops their jobs at `Ended` (`Utterances::ended`) |
| `named_stale_utterances_are_dropped_where_the_queue_holds_them` | a case, what follows them kept |
| `a_cancel_wakes_a_driver_waiting_for_its_synthesizer` | a case: `Cancel` is written in the cut's step. The host's half stays, `a_cancel_stops_a_synthesis_that_never_completes` |
| `what_runs_after_the_queued_follows_each_announced_queued` | a test of Core's shell: the plane gets each `Speech` frame before the idle answer |
| `renders_tokens_through_capture_synth` | a case: the `Say`'s rendered text is the `Speak`'s. The rendering has its own tests (`crates/verbatim-speech/src/theme/tests.rs`) |
| `a_spelled_capital_is_spoken_at_a_raised_pitch`, `a_synth_that_places_marks_gets_the_whole_sequence_in_one_call` | one case: marks and pitch changes reach the host in one `Speak`. The host's half stays, `onecore_speaks_a_raised_capital_within_one_utterance` |
| `a_synth_that_cannot_place_marks_gets_the_sequence_split_and_marks_stay_exact`; the split at marks and pitch | gone with the capture synthesizer, the only one that cannot |
| `SynthDriver` in Core's process, `verbatim-synth-capture` | gone; `SynthDriver` stays, for the hosts. Silent test audio still registers the capture synthesizer. No guardian's test speaks through it any more: those that copy Verbatim (`crates/verbatim-guardian/tests/guardian/copies.rs`) copy the host and eSpeak NG's data too |
| `crates/verbatim-speech/tests/sounds.rs`, all on the capture synthesizer | `a_sound_plays_at_its_place_between_the_words_and_the_synth_never_sees_it`: a case, the host given a mark in its place; `an_event_without_a_sound_to_play_is_spoken_instead` and `an_events_sound_plays_at_the_volume_of_its_line`: tests of Core's shell and the lane; the two of waiting for an event and `an_events_sound_the_mixer_refuses_is_told_and_not_waited_for`: tests of the exit's channel, with an earlier sound's end among them |
| `HostedSynth`, the whole crate `verbatim-synth-hosted` | host links in the reducer, pipes in its shell. The cases of `hosting.rs` and `protocol.rs` that decide become the reducer's; those of a real host run against the shell's link. Two things change: an utterance partly heard as its host dies is said again from its last place, where today it fails; and a restart lost at a setting costs that setting, where today every value is kept for the next host, which an engine that dies at one would never survive. One too slow keeps them all, as today |
| `start_first_available` and its four tests in `manager/synth.rs`; `startup_falls_back_in_registration_order_when_the_configured_synth_cannot_start` | cases; the order is Core's list. `the_last_synthesizer_lost_at_a_saved_setting_is_kept` pins that the first start goes on without the settings after the one lost at too, so that rule stays apart from a restart's |
| `a_refused_saved_setting_keeps_the_synths_value_and_the_others_apply` | a case |
| `values_a_driver_changes_by_itself_reach_the_mirror_and_are_saved` | gone with the mirror. That the driver answers with its new host's own value stays `a_value_a_new_host_refuses_is_answered_as_the_new_hosts_own`, and becomes a case: `SettingApplied`'s values replace those kept. Saving is the second part's |
| `the_active_synthesizer_is_named_as_the_registry_names_it` | the phrase's test, of two ids |
| `a_fallback_synth_is_not_saved_as_the_users_choice` | nothing is saved in this part; named in the phase file's second part |
| `a_change_and_a_commit_during_a_switch_save_the_synth_the_switch_started`, `a_revert_during_a_switch_that_fails_restores_the_committed_values`, `a_commit_after_a_refused_change_saves_the_drivers_value`, `a_refused_change_is_answered_with_the_drivers_value`, `settings_host_get_set_commit_revert`; the switch's three | gone with what they test, which the product does not call; named in the phase file's second part |
| `Mirror`, `SettingsHost`, `PreviewLane` | gone, with no caller in the product. `SpeechSettingsHost`, its answers and `Setting`, a setting with its label, are `verbatim-gui`'s (`speech_host.rs`), whose settings pages, not opened now, compile against them |
| `a_failed_synthesis_is_logged_on_its_utterances_trace` | a case: the step runs in the utterance's trace |
| `ReadOnly`, `SpeechStart`'s section | Core's values ([the settings design](settings-owner.md)) |
| `SpeechEvents`, `ToCoreEvents`; `a_mark_and_the_end_of_cores_utterance_are_told_to_core_in_order`, `an_utterances_progress_is_written_as_speech_lines` | the reducer's effects, as cases; the plane is still told an end before Core |
| `Ledger` and its tests (`latency_tests.rs`); `SynthTiming` | the reducer's records with the same tests; the times are read from the host's frame |
| `Fallback`, `SpeechLane::write`, `Published`, `SourceControl::generation`, the room event; `crates/verbatim-audio/tests/mixer/room.rs` | the device's state, the lane above. `room.rs`'s tests go with the wait they test |
| `a_failed_device_wait_stops_the_mixer`, `a_failed_wait_ends_delivery` | the panic, tested in the containment step |
| `a_device_that_comes_back_in_another_format_fails_the_unheard_utterance`, `an_utterance_whose_frames_were_converted_for_a_format_the_device_left_fails` | the audio thread drops the old epoch's part with no mark, a mixer test; a case hands it on again |
| The run recording's sound file, `VERBATIM_TEST_AUDIO`, `xtask warm-speech`, the hosts' logs and command line | unchanged |

**Size.** About 3,600 lines are replaced by an estimated 1,700 without tests; NVDA's `speech/manager.py`, `nvwave.py` and the synthesizer's change in `synthDriverHandler.py` are about 1,450.

## Tests

- **The reducer's cases**, stepped: each row of "Sequences" and each cell of the first States table; NVDA's in `nvda/tests/unit/test_speechManager/` that need no priority or profile, each citing its own; a late `Finished`, `Mark` and frame; a second drop with the first range above and below the first part held; a cut in text without spaces, inside a grapheme, in a grapheme over 1,000 characters and beside a mark; a piece's pitch; the count after many cuts comes back to nothing; a hang judged only while a read is in flight; a stalled host, or a resume after a long pause, not blamed on the device; an utterance's end dropped by mistake. Each check is seen failing once on a case broken on purpose.
- **The mixer**, on the rig: a range dropped from the middle while what is in front plays on, untouched in the device; each `Room` back once, played, dropped or with no device; a dropped ring emptied in one pass; a pause ended with a stop in one pass.
- **Windows' API**, by the matrix: a real host launched, killed, frozen and closed by the shell's link; the port's order across posters and files, with a read that completes at once.
- **Measured**, at most 20 runs each, idle and with every processor busy, with eSpeak NG and OneCore: the audio left when a join's first frame arrives, and underruns; the silence at a join against the same text uncut where the cut falls at a sentence, a clause, a word and inside one; key press to first audio before and after; the audio client's stalls.
- **Scenarios**: none exists for Shift, a long line or a host's crash. The last step adds `pause_in_notepad` and `long_line_in_notepad`, the second with NVDA's speech beside it.

## Build steps

The first six change nothing a committed recording holds and land on `main` alone. The rest change it, so they are built in order on the branch, each passing its own tests, and reach `main` in one push once the scenarios are recorded again (Claude, 2026-12-23). File counts are estimates.

1. **The audio device's containment.** Built. Until the reducer, a blocked `write` waits in `Opening` and fails the utterance in `Absent`.
2. **The reducer's port takes files.** Built, in `verbatim-process` (`port_queue.rs`, `transport/port_reader.rs`): `Received::Io`, `take_one` and `read_on`.
3. **The guardian's tests speak with eSpeak NG.** Built.
4. **The control plane keeps the finished latency records and the synthesizer's name.** Built: `PlaneInbox::latency` and `PlaneInbox::synthesizer`, which today's pipeline posts to until the reducer does. A record is posted before the frame of the event that finished it.
5. **The reducer's decisions.** Built, with their cases, in `verbatim-speech` (`reducer/`) and `verbatim-text` (`pieces.rs`). Nothing calls them until speech runs on the reducer.
6. **The GUI owns its settings host.** Built: the trait and its answers are in `verbatim-gui`, and the old pipeline has no settings lane, change, commit, revert, `settle` or switch. It tells only which synthesizer started (`SpeechManager::synthesizer`). What was deleted is in [the phase file](../roadmap/speech-reducer.md), "Moved from the skeleton".
7. **Core's shell posts the `Speech` frame and answers idle, and the `Say` carries the last key.** `verbatim-core-rewrite`, `verbatim-core-shell-logic`, `verbatim-core-shell`, `verbatim-input-windows`; 20 files. On the old pipeline. Deletes `after_queued` and `LastKey`.
8. **Core's side of speech's settings.** [The settings design](settings-owner.md), "Speech", lists it: `verbatim-model`, `verbatim-config`, `verbatim-core-rewrite`, `verbatim-core-shell-logic`; 16 files. Core's shell logs `ApplySpeech`, and `FellBack` stays the live answer until the next step.
9. **Speech runs on the reducer.** `verbatim-audio` (the lane), `verbatim-speech` (`manager*` and `inbox.rs` deleted, `hosting.rs`), `verbatim-core-shell` (`speech/`, `launch.rs`, `shell/`), `verbatim-core-shell-logic`, with `verbatim-synth-hosted` and `verbatim-synth-capture` deleted and small edits in `verbatim-synth-host`, `verbatim-guardian` and `xtask`; 34 files, 16 of them deleted. A sound inside an utterance that cannot be converted, or whose format changed, is told as `SoundUnplayed`, and a sound's line is written once it is known to have played. A reader dropped with a kept read leaves its posted wake behind, which comes for no reader and is ignored. Only `recv_timeout` is used on a queue with files, since `recv` and `try_recv` pass over a completion. Run: `dialog_in_notepad`, `switching_windows`, `sounds_in_notepads_dialog`, `verbatim_menu_exit`, `quit_with_the_verbatim_menu_open`; the measurements.
10. **The replay runs the reducer.** `verbatim-scenario-replay`, `verbatim-recording-line`, `verbatim-recording`, `verbatim-core-shell` (`shell/checkpoint.rs`); 16 files. Each fault that `commands.rs`'s deleted checks catch is first shown to be caught by the replay. Run: two scenarios recorded and replayed with their checks, one from a checkpoint.
11. **The scenarios recorded again**, once, with the two new ones.

**Beside each other**, one cargo build at a time: the port, the guardian's tests and the reducer's decisions touch no file of the containment's or of each other's. The control plane's step follows the containment, since both change Core's `speech.rs`. The GUI's follows the control plane's, for the same file, and the reducer's decisions, for the same crate. On the branch, nothing is beside anything.

Documents changed with them: ADR 0007 ("The speech reducer" gives the ring to the reducer, against the rulings above), ADR 0010 and 0011's limits, `trace.md` (Core's root part names speech's), `recording.md`, `replay-by-types.md`, `test-coverage.md`, the crates' `//!` docs, and the parity entries on pieces, the second in `Opening`, another format, stale speech (fixed) and the fallback's words.

## For the second part

Not built now, since Core sends `ApplySpeech` once: `SetSpeechSetting`, a second `ApplySpeech`, and saving. Their rules:

- **Another synthesizer while one runs** stops all speech, as NVDA's profile switch does (`nvda/source/synthDriverHandler.py` 592 to 599), and starts beside the old one, which is closed at the new one's last `SettingApplied`. If none in the list starts, the running one stays and `SpeechApplied` holds the failure. A synthesizer the user picks is a list of one.
- **A second request** replaces one not yet applied, which is answered as replaced.
- **The same synthesizer with other values** gets a `SetSetting` for each that differs, applied from the next `Speak`, as `loadSettings(onlyChanged=True)`; the answer goes after the last.
- **Saving** must not save a value a start dropped, at the first start or a restart: `Running.values` then holds the synthesizer's own value for that setting, which is not the user's.
- **`Now` and `Next`**, for the notifications, add queues in front of this one and use the same drop.

## Limits

- A join inside a sentence, where no better cut exists within 1,000 characters, is heard as a sentence's end.
- The reducer learns that a part ended a little after it did. A valid part that began in that time is said again from its start when something behind it is dropped.

## Open for Dickson

- The fallback's words said behind what waits, no longer before the first focus.
- The two lanes without a caller left out until the notifications' item.
- The device: a second of `Opening` before speech is lost, sounds included, and a pause ended by an absence.
