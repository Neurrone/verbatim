# Speech

How what Core says reaches the ear: one thread that decides, a synthesizer in a process of its own, and one audio thread. NVDA's citations are to the pinned source under `nvda/`. The decisions, with the options weighed, are in [ADR 0007](../../reference/adr/0007-the-rewrite.md), "The speech reducer". What happens when the audio device goes, comes back or changes is in [The audio device](audio-device.md).

Terms used here:

- **Speech reducer**, or reducer: the decisions of speech's thread, one pure step ([`reducer.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-speech/src/reducer.rs)). It owns everything said from Core's `Say` to the audio thread, and the running synthesizer.
- **Host**: a `verbatim-synth-host.exe`, which runs one synthesizer.
- **Part**: a stretch of one utterance, given to the host as one request.
- **Place**: the start of an utterance, a point inside its text, or just after one of its marks.
- **Output generation**: the number each part gets as it is handed on, never reused. The host's messages and the audio thread's records and events all name it.
- **Live**: a part the audio thread still keeps. It is at or above the lowest live generation, and outside the dropped range.
- **Dropped range**: the one range of generations dropped behind a part that plays on.

## Threads

- **Speech's thread**, `verbatim-speech`, takes every fact of speech in one order from one completion port, steps the reducer with each, and carries out what the step gives ([`reducing.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-core-shell/src/speech/reducing.rs)). It waits only on that port.
- **The audio thread** mixes and plays. A **delivery thread** beside it posts what it did to speech's port.
- **The sounds' thread** plays the sounds tied to no utterance, on a stream of its own, and posts each one's end there too ([The audio device](audio-device.md), "The sounds tied to no utterance").
- **Core's thread** launches the hosts, holds their processes and learns of their exits. Speech's thread holds their pipes.

The port is a queue in which each packet is the item, so everyone who posts shares one order. The rule of the latest key rests on it: the keyboard hook posts a key's cut before it tells Core of the key, so nothing Core says because of a key can be taken ahead of that key's cut. An inbox whose wake drains a channel would lose that order.

Two more rules keep a cut quick:

- One read of a host is taken at a time, and a read that completes at once is taken only after what was posted before it. So a cut waits behind at most one read of each host.
- Nothing speech's thread does waits for another thread: writes to hosts are overlapped, and the audio thread's lane never answers.

Only a system out of memory refuses a post. One of Core's thread's, a launch's or the delivery thread's that is refused ends Core by a panic that says what it was, and the guardian starts Core again, since whoever waits for what was lost could wait for ever. Refused to Core's thread as it quits, it starts Core again too, as any panic there does. The hook, which neither waits nor panics, keeps its post and makes it ahead of its next.

## The messages

`ToSpeech` and `Effect` in [`messages.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-speech/src/reducer/messages.rs) hold them all. What goes between Core and speech is declared once, in [`speech.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-protocol/src/speech.rs) of `verbatim-protocol`, and is the same value from one's reducer to the other's: `SpeechAsk`, what Core asks of speech beside the utterances it says, and `FromSpeech`, what speech tells Core. What each side decides:

- **Core** says utterances, stops all speech, names stale utterances, and says what synthesizer it wants in one message, `ApplySpeech`, as it starts and at every change. The message is always whole: the synthesizers in order, each with every value Core has for it, and whether leading silence is left out. A setting it does not name is to have the synthesizer's own value, since Core learns which settings there are only from speech's first answer. The one that runs comes first, so that a change of a setting never starts another; only a switch will put another first. Core merges the profiles and chooses the fallbacks by what it lists. The reducer knows no profile and is never asked for one.
- **The keyboard hook** posts a key that cuts speech, and Shift pressed alone, which pauses.
- **The reducer** tells Core of each mark reached, the end of each utterance, and which synthesizer runs, with all its values, or that none started. It tells the control plane of speech started, ended and paused, and of each finished latency record, which the control plane keeps and answers for.

An utterance reaches speech rendered: its words, pitch, marks and sounds were decided on Core's thread by the `Renderer`. How loud a sound is, one function decides there (`sound_gain`, `verbatim-config`): it takes the theme's gains and the loudness, which is the `[audio]` settings' volume or, where sounds follow the voice, the running synthesizer's (`SoundSettings::heard_at`). The `Renderer` holds no setting: Core makes one `Rendering` for each utterance and sound as it is said or played (`Core::rendering`), with the loudness, how characters are said, the options that go with the theme, and whether say-all is reading. So a sound keeps the volume it was asked at, whatever a later command changes. The sound of an event outside any utterance, such as the start sound, never reaches the reducer. Core's thread plays it on a lane of its own, so no cut touches it.

## The queue

There is one queue, first in, first out. At the end of every step one function, `hand_on`, gives the next part to the host and the audio thread, whether it is the first of an utterance, a later piece or something taken back. It acts while the host owes no part, few enough parts are out, and there is room for a read beside the part. A pause does not stop it.

- **Pieces.** A text over 1,000 characters goes to the synthesizer in parts of at most that, cut at the last sentence end, else clause, else word, else between two characters as a reader sees them. So the first words of a long line do not wait for all of it, and a synthesis given up is short. A part starts with the pitch in force at its place. Marks, sounds and pitch changes are never cut. In Chinese the words are ICU's, since the dictionary used elsewhere is slow to load on this thread (Claude, 2026-12-23).
- **A part with no words** is not given to the host. Its marks and sounds go straight to the audio thread, in their place. One with a sound starts and ends with it as a part with words does with its words, so its start is told and its latency measured, from the time the sound went to the mixer. What is said next does not wait for the sound: it is mixed over it, and the part ends as that begins (Claude, 2026-12-28).
- **The latest key.** An utterance caused by a key older than the newest cut ends at once, unspoken. One that no key caused is not judged.
- **Stopping** ends everything held, waiting or handed on, and a pause with it.
- **Taking back** some of what is handed on is one function, `drop_from`. With nothing unfinished in front, it raises the lowest live generation past everything. Otherwise it drops a range, so the part in front plays on untouched. Utterances with no part left go back to the front of the queue, in order, at the last place reached, and are handed on again under new generations. One whose synthesis failed ends as failed there instead.
- **Stale speech.** Core names the utterances about a control the focus has left. Those waiting leave the queue; from the first one handed on, everything is taken back, and what is not stale is said again whole. A valid utterance playing in front is never touched. NVDA judges each utterance at its turn (`nvda/source/speech/manager.py` 481 to 510 and 565 to 580), a [difference](https://github.com/Neurrone/verbatim/blob/main/docs/parity/focus-events.md) heard only in a race.
- **Pause** belongs to speech, not to an utterance, so it survives everything that takes speech back. Shift pressed before the first utterance held is heard does nothing, so words about to begin are said. NVDA's player does nothing only while its stream is stopped (`nvda/nvdaHelper/local/wasapi.cpp` 650 to 653), as after a cut, so between two utterances its Shift holds the next, a [difference](https://github.com/Neurrone/verbatim/blob/main/docs/parity/focus-events.md). New speech while paused ends what was held first (`nvda/source/speech/speech.py` 1159 to 1160). It ends when nothing is held.
- **Endings.** Every utterance ends exactly once, as completed, cancelled or failed. The duty to say so is a value, `UtteranceEnd`, given up as the end is told. Dropping it by mistake still tells the end, and logs a defect.
- **Marks** are told only once what is before them has been heard, and move the utterance's place. The last mark is also told at the end, if playback skipped it or the synthesis failed before it, as NVDA handles a skipped index once a later one comes (`nvda/source/speech/manager.py` 670 to 715). So whatever reads on by marks, as say-all does, goes on past a line that failed. An utterance that was stopped, that no synthesizer was given, that failed and is taken back, or that waits for its next piece as the host does not start again, tells only its end, which lets go of what waits for its marks.

There is one range because one is enough: a stop or a loss raises the lowest live generation past every part, and a second drop either widens the range or first covers the old one by raising the lowest to its end.

## Feeding the audio thread

The lane to the audio thread never answers and never makes the reducer wait. What the audio thread did comes back only as events (`Played`), so a replay needs nothing else.

- **Records** go through a ring: a part registered, its audio, marks, sounds and finish, and a request to be told when everything before it has played or been dropped, called a **room**.
- **Each thing given wakes the audio thread once**, however many records it fills. It is not left out while something plays, since only the audio thread knows whether it would look by itself: a stopped or awake device brings it nothing, and there a part's audio, its finish and a room each need the wake as much as its first record. A second event, waited for only then, would save little: while the device plays, its own event brings a pass every 10 ms, and a piece of audio adds one or two (Claude, 2026-12-28).
- **Controls** are three values: the lowest live generation, the dropped range, whose two ends change in one store, and the pause. The reducer writes them in that order, and a pass, one round of the audio thread, reads them in the opposite order, before any record. So a pass that sees speech resumed also sees what was cut before it.
- **One count** says what has not come back. A stretch of a part's audio is closed by a room; each room comes back once, whether its audio played, was dropped or was lost. The count is never reset.
- **A host is read on** only while less than a second of live audio (`AHEAD`, Claude, 2026-12-23) has not come back and the largest read still fits the ring. The host, blocked on its pipe, then synthesizes no further ahead. The next piece must be ready before the last one ends, which is what the second is for.
- **The ring is therefore never full.** If it is, the count is wrong, and speech's thread panics, which restarts Core.
- **Silence before a part's first sound** is not played, as in NVDA (`nvda/nvdaHelper/local/wasapi.cpp` 343 to 365), unless the setting `trim_leading_silence` is off or the part has a break before its first words, whose silence was asked for (`nvda/source/nvwave.py` 336 to 339 and 526 to 535).
- **A delayed character description** is an utterance of its own behind the character's, on the same key, and begins with a break of a second. So no timer waits for it, and what cuts the character cuts it.
- **A device from which nothing comes back** for some seconds (`STALLED`) while speech is not paused is logged once as a defect. A host that stalls is not blamed on the device, since its last stretch is still open. Nor is a sound alone in its part, once it has begun, since nothing comes back before it ends; words behind it are still judged. Nothing else is done (Claude, 2026-12-23).

## The synthesizer's hosts

A synthesizer runs in a process of its own, so its crash or hang ends no more than one utterance ([`hosts.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-speech/src/reducer/hosts.rs)).

**A start**, Core's or a switch's, tries Core's list in order. A host is launched, says it is ready, and answers each saved setting before it is given any words.

- Each has its own time, from when it is tried (`SYNTH_START_LIMIT`), and the last a longer one (`LAST_SYNTH_START_LIMIT`), so one hung synthesizer does not keep Verbatim silent, nor use up the time of the next.
- A setting refused is logged, and the synthesizer keeps its own value.
- A host lost or too slow at a setting is given up for the next synthesizer. The last one is started again without that setting and those after it, since speech with default settings is better than none.
- A value left out before, as below, is not given.
- One given up before it was ready is left to finish starting and is then closed, or ended after a minute. Nothing changes over to it by itself.
- With none left, the reducer tells Core, which ends, and the guardian starts Core again until its breaker stops it. All that waits, and all that is said after, ends as failed, so nothing waits for words that no one will say.
- Core asks for no change until the answer, so nothing waits in speech. The keys of the settings ring say and do nothing until then. A request that came all the same would change nothing and is logged as a defect.

**A running host ends** when its pipe ends or fails, it answers out of turn, or it is hung. Hung means it has owed an answer for `HANG_TIMEOUT` with a read of its pipe in flight. While the reducer holds back its read, no clock runs, so a host is not blamed for waiting. A completed read is taken before the clock is judged.

- A part it was synthesizing has failed, as one whose synthesis returns an error has. What was given of it plays to its end, as in NVDA, and the utterance ends there as failed. The rest is not said, and none of it is given to a synthesizer again (Dickson, 2026-12-28), since the same words may well end the next host too. The next utterance is said.
- A part it was given and had not come to, behind a setting or the end of a part that was cut, is no cause of its end, so the next host says it.
- The next host is started only when there is something to say, with the values the last one ran. If that fails, the utterance it was started for ends as failed, once what plays of it has ended, and the next one tries again. No other synthesizer is tried.
- A restart lost at a setting that has run costs that value alone. One too slow costs it nothing, since a busy machine is no fault of a setting (Claude, 2026-12-23). So an engine that dies at every setting still ends up speaking. A value just asked for has a rule of its own, below.

**A changed setting** ([`changing.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-speech/src/reducer/hosts/changing.rs)) comes in a later request with the running synthesizer first. The reducer goes through that synthesizer's settings in its own order, voice first, as NVDA's `loadSettings` does (`nvda/source/synthDriverHandler.py` 386 to 415).

- A value that differs from the one held, or from the synthesizer's own where the request does not name it, is held as the next host's and given to the one that runs, ahead of all words not yet given to it: those already waiting are said with the new value too. One a setting cannot have is logged and not given. Trimming that differs is used from the next part on.
- Only the newest request is answered, with all that runs, those of the requests it replaced included. That is once a host that has started owes no setting: at once where nothing differs, and after the part it is speaking, if any, where something does.
- With no host up, none is started for a value alone. The next words start it, and the request is answered then.
- A new value, one that no host has answered for, is dropped at its second failure: a host that dies, hangs or is too slow at it. The next host is given it again after the first, since that may not be the value's fault. So it is too where the first host given it was one starting again (Claude, 2026-12-27). A value the host refuses, or answers with another in its place, is dropped at once.
- A new value keeps beside it the last one a host ran, which is held again, and given to the host, as soon as the new one is dropped. With the rate at 70, a step to 75 that loses two hosts leaves the voice at 70. A value that had already run and then fails gives way to the synthesizer's own.
- A dropped value is remembered as left out (`State::left_out`, at most one for each setting of each synthesizer), since Core may name it at every later change. It is neither given nor logged again until a different value has been asked for that setting (Dickson, 2026-12-27): chosen again at once, it is said and skipped. A value put back is not a choice, and neither a host's restart nor a switch away and back forgets what was left out. The end of speech's thread does. Only one value is remembered for a setting, so a saved one that was left out is tried again, as a new value, after another was refused in its place.

**A switch** is a request with another synthesizer first. The reducer ends everything said and waiting, closes the old host's pipe, and starts the list, in which the old synthesizer comes next: it is started again if the new one fails, as in NVDA (`nvda/source/synthDriverHandler.py` 529 to 558). No second host is kept alive meanwhile (Dickson, 2026-12-27). What is said after the request waits for the one that starts. An old host still being launched has no pipe yet, so it is let go of as one given up. Core asks for one when the user chooses another synthesizer in Select Synthesizer (`machinery/settings/speech.rs`, `Switching`).

**A host exits** when its pipe is closed; Core's shell ends one that has not exited within a second. Its pipe's memory is kept until the read in flight has completed.

## Core's start

Nothing waits for a synthesizer but Core's report that it is ready, which the end-to-end harness reads. The guardian reads an earlier one, so a slow synthesizer is never judged a hung Core.

- The threads start first. Core's first effect is its list of synthesizers.
- What Core says before a synthesizer runs waits in the queue, and a key drops it as any speech.
- When another synthesizer than the first listed runs, Core says so: before the first focus if the answer came by then, else behind what waits.

## Quit, idle and latency

- **Quit.** Core posts that it quits, then plays the exit sound or says the exit's words, and waits for that one's end within `EXIT_LIMIT`. Speech's thread posts each end to Core's inbox, so this wait is also the one for the readers' exits, and it goes on serving the synthesizer's hosts: words that wait for a host that is starting are said once it is up. The end of an earlier sound is no answer. Once it has come, Core ends speech's thread and waits for its last recorded line; at the bound it leaves without either.
- **Idle.** Core's thread posts each utterance's frame to the control plane before it gives speech the utterance, and answers "idle" by the same inbox. So the answer never overtakes a frame.
- **Latency.** The records in progress are the reducer's, without a lock ([ADR 0011](../../reference/adr/0011-logging-and-latency.md)). A finished record is posted ahead of the frame of the event that finished it.

## Order that must hold

- A key's cut is posted before Core is told of the key.
- In one step, a control comes before every part made after it, a part's registering before its request to the host, and the lowest live generation before the pause.
- Only the last setting's answer makes a host one that can be given words.
- The control plane knows the synthesizer's name before Core has its answer, and an utterance's end before Core has it.
- One ring brings back what the audio thread did, so a loss is never taken before the end or the marks of what played before it.

## Sequences a change must not break

NVDA does the same unless it is said. The reducer's cases are in [`reducer/tests/`](https://github.com/Neurrone/verbatim/tree/main/crates/verbatim-speech/src/reducer/tests), and those with real hosts in [`speaking.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-synth-host/tests/speaking.rs).

- **A key pressed as "OK button" plays its last frame.** It is heard to its end or cut, whichever the port brought first, and then the next item is heard.
- **A key's cut taken before the words of the key before it.** Only the later key's words are heard.
- **A focus moves on while its announcement plays.** "Name edit" stops, and "Password edit" is heard.
- **"Save As dialog" plays, and "File name edit" behind it becomes stale.** The title is heard to its end, then the new focus. A second stale one behind a valid one leaves the valid one to be heard once.
- **A stale "Saved" plays with a valid "Chapter two" behind it.** "Saved" stops, and "Chapter two" is heard once, whole.
- **A line of 100,000 characters.** It is heard piece by piece and stops at a key. NVDA gives the synthesizer the whole of it (`nvda/source/synthDrivers/oneCore.py` 304 to 322), an approved [difference](https://github.com/Neurrone/verbatim/blob/main/docs/parity/speech-audio.md).
- **Shift, then a focus change.** The pause is heard, then only the new focus.
- **A pause during which the host crashes.** Nothing is heard until Shift. Then what the host gave is heard to its end, and the next utterance after it.
- **A host crashes as a line is synthesized.** The line is heard as far as it was synthesized, and then the next utterance. In NVDA an engine's crash ends NVDA.
- **A step of the rate crashes two hosts.** The words for it end unsaid, and what is said next is heard at the rate before the step. In NVDA the crash ends NVDA.
- **OneCore is too slow at the start.** What waited is heard in eSpeak NG, with the words that say so. NVDA waits, and falls back without a word (`nvda/source/synthDriverHandler.py` 504 to 579).

## Recording and replay

Speech's thread is recorded and replayed as Core's is ([Recording and replay](recording.md)). Three things make its decisions repeatable:

- Every input has a line that holds it whole, and is read back as the reducer's own type. A step's time is its input's.
- What a step gives is written before it is carried out, by the one body that the live thread and the replay both run ([`speech.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-core-shell-logic/src/speech.rs)). An effect with no line does not compile.
- The reducer's state is plain data. It holds hosts by number and no handle, so a checkpoint can hold it after any step.

The hosts and the audio thread are not run again: what they told speech is taken from the recording. The reducer decides on a chunk of audio by its rate, its length and how much of its start is silent, never by its samples, so the recording leaves those out.

## Limits

- A host that ends for another reason just as it is given a part takes that part with it, since the reducer is not told whether the host had begun it. So does one that ended before, unnoticed because its pipe is not read while enough audio waits to be played.
- A cut inside a sentence, where 1,000 characters hold no better place, is heard as a sentence's end.
- The reducer learns that a part ended a little after it did. A valid part that began in that time is said again from its start when something behind it is dropped.
- A loop inside a step of the reducer is not judged a hang ([ADR 0010](../../reference/adr/0010-the-guardian.md)).
- The synthesizer's own values are those its host told before it was given any. A driver whose voice changed another setting's value would have that put back at the next request. None does.
