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
- **Lost**: ended unheard because no stream could be opened to play it.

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
- An audio device that goes, comes back or changes is handled as NVDA handles it. Speech with no device is lost, never kept for a later one nor played as silence, and say-all stops at about where the device went and stays stopped.

## The audio device

NVDA's rule (`nvda/nvdaHelper/local/wasapi.cpp`, `nvda/source/nvwave.py`): a stream keeps the synthesizer's format and Windows converts it (`wasapi.cpp` 286 to 288). As NVDA feeds audio it finds the stream invalidated or the default device changed, and opens again at once, once (380 to 402). If that fails, the audio fed is lost with a log line, and the next audio fed, the same utterance's or another's, tries again (`nvwave.py` 350 to 359). No timer runs, and while nothing is said nothing is noticed. NVDA looks only as it feeds: with the buffer over half full it first waits, up to 200 ms, for room, and a device that goes does not end that wait (409 to 415, 512 to 524). Verbatim's is the same, on one mixer for speech and sounds (Claude, 2026-12-23).

**One format, `MIX`**: 48 kHz, stereo, 32-bit float, a constant of `verbatim-audio` for the whole run. Every sound is converted to it once, a stream is opened in it, its channel mask front left and right, with `AUTOCONVERTPCM` and `SRC_DEFAULT_QUALITY` as today, and Windows converts it for the device: it inserts a channel matrixer and a sample rate converter between any uncompressed format and the engine's ([Microsoft's flags](https://learn.microsoft.com/en-us/windows/win32/coreaudio/audclnt-streamflags-xxx-constants)), so a mono, 5.1 or 8 kHz device and a remote session's take it alike. A device that refuses it, as one another program holds in exclusive mode does (`AUDCLNT_E_DEVICE_IN_USE`), is an open that failed. Only the audio thread knows a device exists; it reads the stream's buffer length and nothing else. The reducer, the producers and the run's sound file know `MIX` alone, so a device in another format is only another device.

**The stream** is one value the audio thread owns:

- `Closed`: at the start, and after an open, or a stream that was not playing, failed.
- `Fresh(buffer)`: opened for what is held now, and has played none of it.
- `Used(buffer)`: has played a frame, or has ended a pass with nothing wanting to play.
- `Reopening { due }`: the last stream failed while playing, and another is opened once, by `due`, 200 ms after the failure.

A source **wants to play** when it is not paused and holds a part or a sound. The rules, applied after a pass has read its controls, on the audio thread's recovery path as today:

- **Open.** When a source wants to play and the stream is `Closed`, or the default device has changed since it was opened, one is opened at once. A part wants to play from its `Register`, so an open runs beside its synthesis. Nothing is opened at the mixer's start or while idle, and an open stream is kept while idle. So the start sound, Core's first effect, pays the run's first open, where today that begins a moment earlier with the mixer; and the first thing said after the default changed or the device was reconfigured while idle pays an open, 11 to 13 ms in the probe below, less what its synthesis takes, where today the idle thread had already opened. NVDA pays it there too.
- **A stream fails** when any call on it does, whatever the error: a remote session's end gives codes no list holds (`nvwave.py` 351 to 353). It is closed, and each source goes back to the first frame not yet played, as at a pause. If it was `Fresh`, that was the one try, and counts as a failed open. If it was `Used` and was not running, the stream is `Closed`, so another is opened in the next pass if something wants to play: an idle one may have failed long before. If it was running, it is `Reopening`.
- **Opening again.** While `Reopening`, one stream is opened, once, by the first pass that finds the default changed or `due` reached; if the default had changed when the stream failed, that is the next pass. No other wake opens it: records, a key and a pause wake the thread at any time, and act as ever, and what is said meanwhile waits with what is held. With nothing left that wants to play the stream is `Closed`. This is the one timer. `due` is NVDA's longest look: it waits for half of its 400 ms buffer before it asks the device again (409 to 415). Without a wait the one try comes within a device period of the failure, so Verbatim would lose speech NVDA keeps: Windows may tell of a lost device before it has named the next default, a race [Microsoft's own sample](https://github.com/microsoft/Windows-classic-samples/blob/main/Samples/Win7Samples/multimedia/audio/RenderSharedEventDriven/WASAPIRenderer.cpp) names, and a device reconfigured in place took a new stream about 60 ms after it refused one (`WasapiDevice::open_stream`, `crates/verbatim-audio-wasapi/src/lib.rs`). (Claude, 2026-12-23)
- **An open fails**: everything held by the sources that want to play is lost, what still stands in their lanes with it, or each part there would try an open of its own, and one that succeeded would play until the reducer's stop came. One line is logged, a warning: an error would play the error sound, whose own open would fail and log another, without end. No mark of it is told. The audio thread posts `Lost { through }`, the newest generation lost, and drops every later record at or below it; the `Room` of all of it is given back. A lost sound outside an utterance is told as ended. Paused speech is kept, and its resume tries.
- **What bounds the opens**: a failed open leaves nothing that wants to play, so there is at most one for each part or sound given, and one for all the parts handed on at once. A stream that fails again and again must have played something new each time, and a wait stands between unless the default changed too, so there are about five a second at most, until the text or a key ends it. A default that changes again while an open runs brings one more open, its count read before the open.
- **What an open holds up**: only the audio thread. A key's cut waits for the open in progress, 11 to 13 ms where it succeeds; the reducer, the hook and Core wait for none. An open that never returned would leave Verbatim silent, with the reducer's five-second line as the sign ("Feeding the audio thread").

**One notice** is kept, "the default output device changed": a count that Windows' callback raises, and then wakes the audio thread, read before an open and compared in each pass. The wake is for `Reopening`: no stream runs then to bring a pass, and a producer whose source is full posts nothing, so without it the change would be found only at `due`. Idle, it costs one pass, which opens nothing (Claude, 2026-12-23). The callback still writes its `default changed` line, so a recording shows how long after a stream failed Windows named the next default. A pass runs each device period while something plays, and at the latest after 100 ms (`PLAYING_WAIT`). A device that arrives is found by the next open, so arrival, activation and property notices go, and the retry with them.

**A loss ends everything the reducer holds**, waiting or handed on, so say-all, whose next line comes only from a mark, stops. In NVDA too nothing more is said until a key (below), unless audio of the same utterance fed later finds a device. The next thing said tries again, key or no key.

**Which marks are told:**

- NVDA, when its one reopen succeeds: every mark waiting on the old stream, at once (`wasapi.cpp` 333 to 337), though up to 400 ms of audio before them was never heard.
- NVDA, when it fails: with eSpeak NG, the marks already waiting, since a clock that fails counts as played to the end (497 to 508, 485 to 495, and 620 to 635 as the utterance ends and `_espeak.py` calls `idle`; OneCore's driver calls none); never the one after the audio that failed, whose feed returns before `onDone` is kept (`nvwave.py` 350 to 361). A mark with no audio before it is a feed of 0 bytes, which skips the loop that finds the failure (`wasapi.cpp` 369) and is told if the player was playing.
- If a later piece of the same utterance finds a device, NVDA plays on from there, and the first index it reaches counts as reaching every one before it (`nvda/source/speech/manager.py` 675 to 684), so say-all goes on. eSpeak NG makes a line's pieces of up to 300 ms far faster than they play, so all that is left of a line is soon fed and lost.
- Otherwise NVDA then stays silent. The utterance's last index is still in `_indexesSpeaking`, so `_synthStillSpeaking` holds, and neither `speak` nor `_handleIndex` pushes anything more (`nvda/source/speech/manager.py` 236 to 262, 430 to 432, 705 to 715) until `cancel` calls `_reset` (220 to 234, 768 to 773).
- So where say-all stops, NVDA leaves its caret on the line being read, or on the next one if what was left of the line was already on the device.
- Verbatim tells a mark only once what is before it has been heard, in both cases. Its caret stays on the line being read. The two differ only for a device lost in about the last 400 ms of a line, where say-all started again repeats that line's end.

**Three things NVDA does here are not ported:**

- After a loss, speech that no key caused stays unspoken until a key cancels, though a device is back, by the lines above.
- A device lost while speech is paused resumes it: `feed` finds the loss as it waits for room, opens another stream and starts it (`wasapi.cpp` 409 to 415, 448 to 458), with no look at the pause.
- A program started with no device stays silent once one arrives. A new player that cannot open its device raises (`nvwave.py` 250, 298 to 305). eSpeak NG makes its player as it loads, so it does not load (`nvda/source/synthDrivers/_espeak.py` 382). OneCore makes it at its first audio, inside a callback, which then never clears `_isProcessing`, so nothing more is synthesized (`nvda/source/synthDrivers/oneCore.py` 272, 327, 437 to 445, 473). Verbatim's hosts need no device, so the first words after one arrives are heard.

**What else differs**, each from the one mixer:

- What was queued on a lost stream, 40 ms at most, plays on the new one, by the return to the first unplayed frame that a pause already needs. NVDA loses up to 400 ms.
- A sound whose open fails takes unpaused speech with it, and speech a sound. In NVDA each player would try its own open, on the same device.

**What the fixed format costs** (a silent probe of 2026-12-23, Windows 11 build 26300, two devices at 48 kHz stereo, ten runs a case, other builds running):

- On a device at 48 kHz stereo, as both were: nothing. Median from write to the device's clock 59.4 ms, against 59.5 ms opened as today; the same 10 ms period and 40 ms buffer. The latency figures are the first device's; on the second, the other builds' load hid any difference.
- Where Windows converts, from 44.1, 96 or 192 kHz: 0.4 to 0.7 ms more, the same period and buffer, and opens as long as the rest, 11 to 13 ms. The audio engine's process took 0 to 1.2% of one processor for a stream at 48 or 44.1 kHz stereo, and about 3% for eight channels at 192 kHz (three runs each).
- Not measured: a device itself at another format, since no setting may be changed. There, speech is converted twice, by Verbatim and by Windows at its default quality, NVDA's setting.
- Shorter periods (`IAudioClient3`, 128 frames here) are refused to any converted stream, by `UNSUPPORTED_FORMAT` or, with the convert flag, an invalid flag. Nothing uses them today; the roadmap's trial of the engine period could then serve only devices at 48 kHz stereo.
- On a device of more than two channels, Windows places the two, as for NVDA's player; today a mono sound is copied to every channel.

**Kept**: a failed wait of the audio or the delivery thread, which only an invalid handle causes, panics, so Core is restarted ([containment](containment.md), 1.5). A call into the audio client over 50 ms is logged by the delivery thread, and no watch is designed before that shows one is needed ([ADR 0010](../../books/dev/src/reference/adr/0010-the-guardian.md)). `VERBATIM_TEST_AUDIO=null` plays on `SilentDevice` by choice. (Claude, 2026-12-23)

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
| The delivery thread | keeps it and posts it ahead of its next, logging once; the end of a sound outside an utterance is logged and let go, and who waits for it goes on at its bound |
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
| Core's inbox, `Item::Spoke` | `Mark { utterance, mark, reached }`, `Ended { utterance }` |
| Core's inbox, `Item::SpeechApplied` | the request; what runs |
| Core's inbox, `Item::NoSpeech` | each synthesizer tried, with why; taken between turns, as `ReleaseHeldKeys` is, and never stepped, since it ends Core (Claude, 2026-12-23) |
| Core's inbox, `Item::Host` | `Launch { host, synthesizer }`, `ClosePipe(host)`, `EndChild(host, why)`, which Core's shell acts on and Core's reducer never sees |
| A host, `ToHost` | `Speak { generation, sequence }`, `Cancel(generation)`, `SetSetting { id, value }` |
| The audio thread | through the lane and its controls, below |
| The control plane | speech started, ended and paused, a finished `LatencyRecord`, the running synthesizer's id |

- `places_marks` and `changes_pitch` leave the host's description: both synthesizers do both.
- Synthesizers cross as ids. "Windows OneCore voices could not be started. Using eSpeak NG." becomes a phrase of two ids whose names the renderer finds.
- **Sounds outside an utterance** never reach the reducer: Core's shell plays them on the mixer's sounds lane, as now, so no stopping of speech touches them.

## The queue and handing on

One queue, first in, first out. `Say` carries no priority, since Core sends none (`Renderer` writes only `SpeechPriority::Queued`).

- **`hand_on` runs at the end of every step**, and is the one function that makes a part: for a first handing-on, a next piece and whatever was handed back. It acts when the host owes no `Speak` and fewer than 32 parts are handed on, half of what a source tracks (`TRACKED`). It takes the rest of the last utterance handed on, else the front of the queue. If the host is gone, it starts it again instead. A pause does not stop it.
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

- **Records**: `Register(generation)`, `Frames`, `Mark`, `Sound`, `Finish` and `Room(number)`, each but `Room` with its generation. There is no record of a failure or a cancel.
- **Controls**: the lowest live generation; the dropped range, both ends in one atomic value of two 32-bit numbers; the pause. Each is one store and a wake. The reducer writes them in that order and the pass reads them in the opposite order, before any record, so a pass that sees speech resumed or the range replaced also sees what was raised before it.
- **A pass drops** every record of a part that is not live, or that was lost, `Mark` and `Sound` with it. So no mark fires for audio that could not play. What it already holds of such a part it removes, from the middle where a range says so, and the device's queue is discarded only if it holds some of it.
- **The events** (`Played`):

| Event | What the reducer does |
|---|---|
| `Started { generation, at, clocked }`, `Heard { generation, at }` | tells the start; completes latency stages |
| `Mark { generation, mark, at }` | posts it to Core; moves the place |
| `Finished { generation, at }` | the part ended; the utterance too, if it was the last |
| `Room(number)` | gives back what it closed |
| `SoundEnded(id)` | passes on the end of the exit's sound |
| `Lost { through }` | below |

- **What has not come back is one count**, kept by the reducer across all parts and never reset. A `Room` closes a stretch: after each 250 ms of a part's audio, after its `Finish`, and, where it is dropped before that, at once. The reducer notes each stretch's records, audio and generation. The audio thread gives every `Room` back once: when what is before it has played, or as it takes it if it is dropped or lost.
- **The host is read on** only while less than one second of live audio, and few enough records of any kind that the largest read still fits the ring, have not come back. A part is handed on only while twice the largest read is free, so that a read in flight still fits beside it: while the audio thread gives nothing back, what is said waits, a key ends it, and the five-second line below is logged. The ring is therefore never full. If it is, the count is wrong, and the reducer panics, which restarts Core. A host that is starting is read whatever is out, since it sends no audio.
- **One second** is a starting value (Claude, 2026-12-23). The host writes a piece's audio on its one thread, so it starts the next only once the last chunk is taken, which today leaves about 80 ms unplayed (the mixer's 40 ms ahead and the device's 40 ms buffer). OneCore took 82 ms for 1,000 characters (main session, 2026-12-23: this machine, idle, Microsoft David, a median of five through PowerShell). The build's own measurement replaces both.
- **Only the lane holds it.** The mixer's store stays at 90 ms. In `MIX` a record of 480 samples is 5 ms, so a second is 200 records and the speech ring stays at 1,024, about 2 MB, with 256 kept free for the largest read (`LARGEST_READ`), whose 280 ms of audio is 56. A dropped ring is emptied in one pass, which the measured worst case then covers (`the_audio_pass_fits_a_device_period_at_its_worst`).
- **Leading silence** is trimmed at each part's start by the chunk's count of quiet frames (`Trimmer`).
- **A loss.** `Lost { through }` stops everything, each utterance ending as failed, if the first part held is at or below `through`: an earlier end of it would have come first, so it was lost. Otherwise a key or a drop has already let go of what was lost, and nothing is done. No input tells the reducer that a device opened or closed, and it waits for none.
- **Nothing reaching the device.** While speech is not paused, 5 seconds with a closed live stretch not come back and no event is logged once as a defect, and so is anything not come back while what is said waits for room. The time runs from the latest of the stretch's closing, the last event and the last resume. A host that stalls leaves its last stretch open, so the device is not blamed for it. The check does nothing else (Claude, 2026-12-23).

## The synthesizer's hosts

- **A start** tries the list in order: `Launch`, then `Ready`, then every setting's `SettingApplied`. All but the last share `SYNTHS_START_LIMIT`, counted from the first one's start, and the last has `LAST_SYNTH_START_LIMIT`, counted from its own, as today (`start_first_available`). A setting refused is logged and the host's own value stays. A host lost or too slow at a setting is given up for the next; the last one is started again without that setting and those after it, as the old start kept it, with `LAST_SYNTH_START_LIMIT` anew. Each such start gives at least one setting fewer, so they come to an end.
- **One given up for time** goes to `ending` as `Finishing`: its `Ready` closes its pipe. After 60 seconds it is ended (Claude, 2026-12-23).
- **None left**: `NoSpeech(tried)`.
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
- **Idle.** The harness needs every utterance's `Speech` frame before the answer. Core's shell posts that frame itself as it applies `Effect::Say`, before it hands speech the utterance, and idle is an ordinary `Effect::Answer` behind it on the plane's one inbox. An utterance the port refuses has its frame and then its failed end.
- **Latency.** The ledger's records live in the reducer with no lock ([ADR 0011](../../books/dev/src/reference/adr/0011-logging-and-latency.md)). The line's last key is the last Core took, carried in the `Say`, which its `send` line holds. The host's request is made and written in the step that asks for it, so the stage `SynthRequest` goes and its time is in `ToHost`. A `Heard` whose time cannot be placed on the run's clock carries none, and leaves the utterance no line.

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
| Shift in "Chapter two", whose host then crashes | nothing until Shift; then it goes on from its last mark or piece | a crash ends NVDA | `TogglePause`, the read's end |
| A host crash as "Line 3" is being synthesized | "Line 3" again from its last mark or piece; at a second crash it ends | an engine's crash ends NVDA | the read's end, `Launched`, `synth` answers |
| OneCore too slow at the start | what waited, in eSpeak NG, then the words that say so; a key drops them | waits; at a failure falls back in silence (`synthDriverHandler.py` 504 to 579) | `take` timer; `Launched`, `synth` answers |
| No synthesizer starts | the start sound, then a restart | its silent synthesizer | the same, and `NoSpeech`'s `send` |
| Quit while speaking | speech stops, the exit sound whole | the same | Core's `send`s and exit lines |

### The device's sequences

Each stream opened, closed or not opened is a `device` line of the audio thread, with its reason, written as the pass finds it. A loss is also the reducer's `take` of `Lost`, and each utterance's `Ended`.

| Sequence | Heard | Lost, and the marks | NVDA | The lines |
|---|---|---|---|---|
| Headphones unplugged as "Chapter two" is read, the speakers the new default | it goes on in the speakers from where it stopped, as soon as Windows has named them | nothing; marks as they are heard | goes on, less up to 400 ms; the marks there told at once | closed, opened |
| The same, Windows naming the speakers only after `due` | it stops; the next thing said, in the speakers | everything held; none of its marks | the same if it feeds before Windows names them and the line has nothing more to feed; else goes on | closed, open failed; `Lost`; opened at the next `Say` |
| The same while idle | the next thing said, whole, in the speakers | nothing | the same | none until something is said, then closed, opened |
| The default changed while it plays, the old device still there | it goes on in the new default | nothing | goes on, less up to 400 ms | closed, opened |
| The format changed while it plays, the device ready again some 60 ms later | it goes on after 200 ms, whatever is posted meanwhile | nothing | goes on, less up to 400 ms, if it next feeds after that | closed, opened |
| The same, the device ready only after `due` | it stops; the next thing said | everything held; none of its marks | the same if it feeds too early and has nothing more to feed, but only a key brings speech back | closed, open failed; `Lost`; opened at the next `Say` |
| A key cuts what waits for the open | what is said next, once the open is due | what the key cut, by the key alone | the same | closed; opened if something new waits |
| The only device goes in say-all; "Downloads folder" is said; a device comes back; "Documents folder" is said | "Documents folder" | the rest of the line, with everything behind it, then "Downloads folder"; no mark of either. Say-all stays stopped, the caret on that line | the same, the caret there or one line on; "Documents folder" only if a key came before it | closed, open failed, `Lost`; open failed, `Lost`; opened |
| No device at the start; one arrives; something is said | what is said after it arrived | each thing said before; no marks | nothing, then or later, by the lines above | open failed and `Lost` for each; opened |
| Ten items are said at once with no device | nothing | all ten, after one open | each chunk of the first tries an open; the other nine are never fed | open failed; `Lost` |
| A key cuts "Apples" as its open fails, and "Bananas" is said | "Bananas", if a device can be opened by then | "Apples", ended by the key alone; "Bananas" too if its part was given to the audio thread while that open ran | the same | open failed; `Lost`, which stops nothing when "Bananas" is above it; opened |
| A device that opens and fails its first write, each time | nothing | each thing said, after one open; no marks | each chunk fed is lost after one open | opened, closed; `Lost`, for each |
| A remote session takes the audio away, and later gives it back | it stops; what is said once audio is back | as with the only device gone, whatever the error's code | the same, by the same comment (`nvwave.py` 351 to 357), and a key first | closed, open failed, `Lost`; opened |

**Paused, in any of them**: nothing wants to play, so nothing is opened, lost or told, and no line is written. At Shift the pass finds the stream failed or the default changed and opens once: speech goes on from where it stopped, or, if that open fails, is lost as above. A sound during the pause opens a stream for itself; its failure loses the sound and leaves the paused speech. A `Say` during it stops everything first, as ever.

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
struct SpeechReducer { queue: VecDeque<Utterance>, handed: VecDeque<Handed>, pause: Pause, lowest: OutputGeneration, dropped: Option<Range<OutputGeneration>>, next: OutputGeneration, unreturned: Unreturned, latest_key: Option<KeySeq>, synth: Synth, ending: BTreeMap<HostNumber, Ending>, latency: Records, ends: Receiver<Traced>, _not_send: NotSend }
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
enum Ending { Finishing { due: Time }, Closing { due: Time }, Ended }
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
| What has played | the audio thread | its pass | the reducer, by events |
| The stream, `due` with it, and the newest generation lost | the audio thread | its pass | its pass; the reducer is told of a loss |
| How often the default device changed | Windows' callback, a count | the callback | the audio thread, beside the count its stream was opened at |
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
| Open a stream, or lose what is held | the audio thread | its errors, the default's count, its clock and what wants to play: yes |

### Mechanisms

| Added | Justified by |
|---|---|
| One second ahead, `Room` | the measurement in "Feeding the audio thread", made again by the build |
| Pieces | the ruling; bounds the memory and the time an abandoned synthesis holds a host |
| The dropped range | none for time: it keeps a valid utterance playing in front whole |
| `Reopening`'s wait before a stream that failed as it played is opened again | no speed: the failure that comes before the next default, and the device ready after 60 ms ("The audio device") |

Removed: the synth thread, the cancel token, the room event, `Fallback`, the settings mirror's locks, `Waiters`, the ledger's lock; the wait for a device, its retry, its format and its epochs.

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
| `Lost { through }` | nothing | everything held stops, as failed, if the first part held is at or below `through`; else nothing | off if it stops, else kept |

While the synthesizer is `Unasked`, before `ApplySpeech`, or `Starting`, items queue and nothing is handed on. `Failed` is left only by Core's end.

**Nothing but a drop needs to name the range.** A stop, a loss and a drop from the first part each raise the lowest live generation past every generation minted, `to` included, so the range covers nothing live. A failure and a host's end are themselves drops, which widen it or raise past it. `Finished` changes no control: what is before the range is still above the lowest. Every new part is minted at or above `to`.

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
| A loss ends nothing said after a key cut what was lost | the first part held is compared with `through` |
| No loss is taken before the end or the marks of what played before it, nor after anything of a later part | one outbound ring, filled by the audio thread in order |
| Nothing more of a lost part plays on a later stream | the audio thread drops what is at or below the newest generation lost, until the reducer's stop raises the lowest live one |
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
| An open fails, or a stream before it has played | `Lost`: every utterance held ends, as failed; a log line |
| A stream fails after it has played, or the default changes | one open, once the default changes or 200 ms after where it failed as it played; everything goes on from where it stopped |
| The ring full | a broken count: a panic |
| A sound that cannot be converted | not played; a `fault` line, as today |
| A panic on any of the three threads | Core's restart |

### Test tools

| Tool | Makes that the real one cannot | Cannot make |
|---|---|---|
| The reducer stepped in unit tests | an event or frame in an order no host or pass gives | anything of Windows; so each test's order is one that a recording or the real parts below show |
| `Rig`'s scripted device (`crates/verbatim-audio/tests/mixer/rig.rs`) | a failure at a chosen call, a count of the default's changes | a driver's stall; Windows' conversion |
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
| `Fallback`, `SpeechLane::write`, `SourceControl::generation`, the room event; `crates/verbatim-audio/tests/mixer/room.rs` | the lane above. `room.rs`'s tests go with the wait they test |
| `a_failed_device_wait_stops_the_mixer`, `a_failed_wait_ends_delivery` | the panic, tested in the containment step |
| The run recording's sound file, `VERBATIM_TEST_AUDIO`, `xtask warm-speech`, the hosts' logs and command line | unchanged |

**Size.** About 3,600 lines are replaced by an estimated 1,700 without tests; NVDA's `speech/manager.py`, `nvwave.py` and the synthesizer's change in `synthDriverHandler.py` are about 1,450.

## Tests

- **The reducer's cases**, stepped: each row of "Sequences" and each cell of the first States table; NVDA's in `nvda/tests/unit/test_speechManager/` that need no priority or profile, each citing its own; a late `Finished`, `Mark` and frame; a second drop with the first range above and below the first part held; a cut in text without spaces, inside a grapheme, in a grapheme over 1,000 characters and beside a mark; a piece's pitch; the count after many cuts comes back to nothing; a hang judged only while a read is in flight; a stalled host, or a resume after a long pause, not blamed on the device; an utterance's end dropped by mistake. Each check is seen failing once on a case broken on purpose.
- **The mixer**, on the rig: a range dropped from the middle while what is in front plays on, untouched in the device; each `Room` back once, played, dropped or lost; a dropped ring emptied in one pass; a pause ended with a stop in one pass.
- **The device**: a case for each row of "The device's sequences" on the rig, with the opens counted, and each again paused; on the reducer, a loss with the first part held at, below and above `through`, and one behind a drop.
- **Windows' API**, by the matrix: a real host launched, killed, frozen and closed by the shell's link; the port's order across posters and files, with a read that completes at once.
- **Measured**, at most 20 runs each, idle and with every processor busy, with eSpeak NG and OneCore: the audio left when a join's first frame arrives, and underruns; the silence at a join against the same text uncut where the cut falls at a sentence, a clause, a word and inside one; key press to first audio before and after; the audio client's stalls.
- **Scenarios**: none exists for Shift, a long line or a host's crash. The last step adds `pause_in_notepad` and `long_line_in_notepad`, the second with NVDA's speech beside it.

## Build steps

The steps up to "The device as NVDA handles it" change nothing a committed recording holds and land on `main` alone. The rest change it, so they are built in order on the branch, each passing its own tests, and reach `main` in one push once the scenarios are recorded again (Claude, 2026-12-23). File counts are estimates.

1. **The audio device's containment.** Built. What it holds of a device's state is replaced by "The device as NVDA handles it".
2. **The reducer's port takes files.** Built, in `verbatim-process` (`port_queue.rs`, `transport/port_reader.rs`): `Received::Io`, `take_one` and `read_on`.
3. **The guardian's tests speak with eSpeak NG.** Built.
4. **The control plane keeps the finished latency records and the synthesizer's name.** Built: `PlaneInbox::latency` and `PlaneInbox::synthesizer`, which today's pipeline posts to until the reducer does. A record is posted before the frame of the event that finished it.
5. **The reducer's decisions.** Built, with their cases, in `verbatim-speech` (`reducer/`) and `verbatim-text` (`pieces.rs`). Nothing calls them until speech runs on the reducer.
6. **The GUI owns its settings host.** Built: the trait and its answers are in `verbatim-gui`, and the old pipeline has no settings lane, change, commit, revert, `settle` or switch. It tells only which synthesizer started (`SpeechManager::synthesizer`). What was deleted is in [the phase file](../roadmap/speech-reducer.md), "Moved from the skeleton".
7. **Core's shell posts the `Speech` frame and answers idle, and the `Say` carries the last key.** Built, on the old pipeline, which takes the reducer's `Say` and writes it whole as its `send` line. The queue thread still writes each utterance's `queued` line, which `verbatim-scenario-replay` (`heard.rs`) and the guardian's tests read.
8. **The device as NVDA handles it.** Built, with `Lost` told to the reducer only once it runs. "The audio device" above, on today's pipeline, about 35 files with the documents. In this order, each compiling:
   1. `verbatim-audio`: `MIX`; `MixerBuilder::new` takes the format, so the rig keeps its 1 kHz mono; the store's and the sources' capacity from it (90 and 80 ms). `lane.rs`, `speech_lane.rs`, `records.rs`, `sound.rs`, `convert.rs`, `wav.rs`, `silent.rs` and `mixer/store*` lose the device's format. A sound file is made when it is asked for, and no format change ends one.
   2. `AudioDevice::open` takes nothing and returns the buffer's frames; `needs_reopen` returns whether the default changed. `mixer/state.rs`, `recover.rs` and `run.rs` hold the stream and its rules; `notices.rs` is deleted; `delivery.rs`, `timed.rs`, `passes.rs`, `builder.rs` and `measure.rs` follow, the last measuring `MIX` alone.
   3. `verbatim-audio-wasapi` opens `MIX`, and its watcher keeps the count and writes the `default changed` line.
   4. `verbatim-speech`: in `reducer/`, `Lost` for the device's events, `RING` 1,024 and `LARGEST_READ` 256, with a test that a read of marks alone fits it. `tests/sounds.rs`; `verbatim-core-shell`'s `passes_tests.rs`; `xtask/src/ownership.rs`'s list for the mixer.
   5. The documents named at this section's end.

   It goes: `State`, `Why`, `Stream`, `Published`, `pack_format`, `OpenOn`, `Refusal`, `OpenError`, `DeviceFormat`, `DeviceNotices`, `OPEN_RETRY`, `fits`, `Unplayable::FormatChanged`, the conversion of waiting sounds, `Record::Frames.format`; the reducer's `Epoch`, `Opened`, `DeviceState` and `Device`. Until the reducer runs, the audio thread fails the utterances it holds and those in the lanes, as `Absent` does today; the writer of a failed one goes on to its end unheard, its frames let go of as they are taken; and the old queue's next one tries its own open, so what waited there may still be heard; `Lost` is posted by the lane "Speech runs on the reducer" builds.

   Tests that go, each with what takes its place:

   | Test | In its place |
   |---|---|
   | `absent.rs`: `a_sound_and_an_utterance_wait_for_a_first_open_that_succeeds_late`, `a_mark_and_an_ending_with_nothing_before_them_wait_for_the_device`, `many_utterances_that_waited_for_the_device_all_end_once_it_opens`, `a_cut_and_a_pause_act_while_the_device_opens` | the wait is gone: a failed first open loses all that wants to play, and the next thing given opens again |
   | `a_device_opened_again_by_its_retry_goes_on_where_it_stopped`, `a_device_whose_retry_fails_too_cannot_play_until_a_later_one_succeeds`, `a_device_that_fails_before_it_has_played_is_opened_again_only_at_its_retry`; `recover.rs`'s `an_idle_stream_that_is_lost_is_opened_again_at_once` | one open after a stream that played, once the default changed or `due` is reached and on no other wake, or at once where the stream was not running; none after one that did not play; none while idle; each with the opens counted |
   | `a_pause_holds_nothing_once_no_device_can_play_and_a_cut_ends_nothing_twice` | a pause keeps its speech through a loss, and its resume tries; a cut ends nothing twice |
   | `devices.rs`: `a_device_that_comes_back_in_another_format_fails_the_unheard_utterance`, `an_utterance_whose_frames_were_converted_for_a_format_the_device_left_fails`, `a_device_refused_for_its_format_is_opened_again_when_its_properties_change`; `sounds.rs`: `a_sound_played_to_its_end_for_an_older_format_ends_at_once_with_nothing_written` | the mixer has one format; `a_reopened_device_is_given_again_what_had_not_played` stays |
   | `room.rs`: `a_write_waiting_for_the_first_open_is_released_by_all_that_ends_the_wait` | a write waits only for room, and a loss releases it |
   | `notices.rs`'s seven; the WASAPI crate's `an_open_that_finds_the_device_invalidated_is_tried_again_at_the_deadline` | a raised count makes `needs_reopen` true once, until the next open |
   | `wav.rs`: `a_file_asked_for_before_the_device_opens_is_made_once_it_has`, and the changed format and missing device in `a_stop_says_why_its_file_lacks_sound` | a file asked for with no device is whole, and silent |
   | The reducer's `speech_waits_for_the_device_to_open_first`, `a_device_back_in_another_format_has_speech_again_from_its_last_mark`, `speech_with_no_device_is_lost` | the cases of `Lost` |

   Changed and kept: `devices.rs`'s `a_failed_device_is_reopened_and_the_utterance_completes_only_once_heard`, which then sees the wait; the rest of `absent.rs`, `each_change_of_the_devices_state_is_recorded_once_with_its_reason` and `what_became_of_the_device_is_logged_once_each` among them; `a_sound_is_converted_to_the_device_format_once`, now to `MIX`; `with_no_device_speech_and_sounds_fail_and_what_is_said_after_one_opens_is_heard`. Run: these, the pass's measurement, and `sounds_in_notepads_dialog`.
9. **Core's side of speech's settings.** Built, as [the settings design](settings-owner.md), "Speech", says. Until the next step nothing answers `ApplySpeech`, which Core's shell only logs: `FellBack` stays the live answer, and `Reducer::speech_already_started`, called by `Reducing::reducer`, takes speech as started so that Core's `Ready` waits for no answer. The next step deletes both, with `ReadOnly` and `SpeechStart`'s settings.
10. **Speech runs on the reducer.** The lane is built: `MixerBuilder::parts` makes it with its controls (`mixer/part_lane.rs`, `mixer/store/parts.rs`), and it plays through the store and the pass that the old pipeline's lane still uses, each record and event keyed by a part or an utterance, so the old lane goes by deletion (Claude, 2026-12-24). The reducer takes `OutputGeneration`, `RoomNumber`, `Played` and `RING` from it. 

    The reducer's shell is built too, in `verbatim-core-shell`'s `speech/`, and nothing in the product starts it: `reducing.rs` is the thread with its port and its one wait, `links.rs` the hosts' pipes, `children.rs` the hosts' processes as Core's thread holds them, and `telling.rs` what goes to Core, the plane and the recording. It is tested with real hosts by `crates/verbatim-synth-host/tests/speaking.rs`. The hosts' protocol names parts, and `hosting.rs` holds its one form, which today's pipeline speaks until it goes. Launches and exits come to Core's thread as a `HostItem`, which the switch gives an item of Core's inbox. A sound in an utterance is told as played once its part has played to its end, since the audio thread has no event of its own for it (Claude, 2026-12-24).

    What remains: `verbatim-speech` (`manager*` and `inbox.rs` deleted, `hosting.rs`), `verbatim-core-shell` (`speech/`, `launch.rs`, `shell/`), `verbatim-core-shell-logic`, with `verbatim-synth-hosted` and `verbatim-synth-capture` deleted and small edits in `verbatim-synth-host`, `verbatim-guardian` and `xtask`; 34 files, 16 of them deleted. A sound inside an utterance that cannot be converted is told as `SoundUnplayed`, and a sound's line is written once it is known to have played. A reader dropped with a kept read leaves its posted wake behind, which comes for no reader and is ignored. Only `recv_timeout` is used on a queue with files, since `recv` and `try_recv` pass over a completion. Run: `dialog_in_notepad`, `switching_windows`, `sounds_in_notepads_dialog`, `verbatim_menu_exit`, `quit_with_the_verbatim_menu_open`; the measurements.
11. **The replay runs the reducer.** `verbatim-scenario-replay`, `verbatim-recording-line`, `verbatim-recording`, `verbatim-core-shell` (`shell/checkpoint.rs`); 16 files. Each fault that `commands.rs`'s deleted checks catch is first shown to be caught by the replay. Run: two scenarios recorded and replayed with their checks, one from a checkpoint.
12. **The scenarios recorded again**, once, with the two new ones.

**Beside each other**, one cargo build at a time: the port, the guardian's tests and the reducer's decisions touch no file of the containment's or of each other's. The control plane's step follows the containment, since both change Core's `speech.rs`. The GUI's follows the control plane's, for the same file, and the reducer's decisions, for the same crate. "The device as NVDA handles it" may be built beside Core's side of the settings, which changes none of its crates but `verbatim-core-shell`, where it changes one test file; it lands before "Speech runs on the reducer", which changes the same lane. On the branch, nothing else is beside anything.

Documents changed with them: ADR 0007 ("The speech reducer" gives the ring to the reducer, against the rulings above), ADR 0010 and 0011's limits, `trace.md` (Core's root part names speech's), `recording.md`, `replay-by-types.md`, `test-coverage.md`, the crates' `//!` docs, and the parity entries on pieces, stale speech (fixed) and the fallback's words. With "The device as NVDA handles it": the parity entry "An audio device lost or missing", `test-coverage.md`, `performance/core.md` ("The audio pass"), `copying-the-ring.md` and `recording.md` where they name the device's format, `books/dev/src/explanation/windows/audio.md`, and the `//!` docs of `verbatim-audio` and `verbatim-audio-wasapi`.

## For the second part

Not built now, since Core sends `ApplySpeech` once: `SetSpeechSetting`, a second `ApplySpeech`, and saving. Their rules:

- **Another synthesizer while one runs** stops all speech, as NVDA's profile switch does (`nvda/source/synthDriverHandler.py` 592 to 599), and starts beside the old one, which is closed at the new one's last `SettingApplied`. If none in the list starts, the running one stays and `SpeechApplied` holds the failure. A synthesizer the user picks is a list of one.
- **A second request** replaces one not yet applied, which is answered as replaced.
- **The same synthesizer with other values** gets a `SetSetting` for each that differs, applied from the next `Speak`, as `loadSettings(onlyChanged=True)`; the answer goes after the last.
- **Saving** must not save a value a start dropped, at the first start or a restart: `Running.values` then holds the synthesizer's own value for that setting, which is not the user's.
- **`Now` and `Next`**, for the notifications, add queues in front of this one and use the same drop.

## Limits

- What is said between a loss and the reducer's taking it, or given to the audio thread while the open that fails runs, a few milliseconds each, ends with what was lost.
- How long after an unplugged device's stream fails Windows names the next default was not measured. If it is longer than the 200 ms before the open, what was being said is lost. NVDA has the same limit, and may lose less of a long line. A recording's lines measure it.
- A join inside a sentence, where no better cut exists within 1,000 characters, is heard as a sentence's end.
- The reducer learns that a part ended a little after it did. A valid part that began in that time is said again from its start when something behind it is dropped.

## Open for Dickson

- The fallback's words said behind what waits, no longer before the first focus.
- The two lanes without a caller left out until the notifications' item.
