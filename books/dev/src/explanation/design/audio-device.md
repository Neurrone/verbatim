# The audio device

What Verbatim does when the audio device goes, comes back, changes or cannot be opened. The rules are NVDA's, on the mixer that plays speech and the sounds in it; a sound tied to no utterance plays beside it, by rules of its own ("The sounds tied to no utterance"). The mechanism is in the guide of the [mixer](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-audio/src/mixer/mod.rs), and what feeds it is in [Speech](speech.md). NVDA's citations are to `nvda/nvdaHelper/local/wasapi.cpp` unless another file is named.

## The model

NVDA looks at its device only as it feeds it audio. When it finds the stream invalidated, the default device changed or the chosen one back, it opens another at once, once (380 to 402). If that fails, the audio fed is lost, the error is logged, and the next audio fed tries again (`nvda/source/nvwave.py` 350 to 361). Nothing retries by a timer, and nothing is noticed while nothing is said.

In Verbatim only the threads that play know that a device exists: the audio thread, whose stream the next sections are about, and the thread of the sounds tied to no utterance. Everything is mixed in one format for the whole run (`MIX`, 48 kHz stereo), and Windows converts it for the device. So a device in another format is only another device, and no producer ever learns of a change.

The stream is one value the audio thread owns ([`state.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-audio/src/mixer/state.rs)):

- **Closed**: at the start, and after a failure or once the awake time is over, with nothing to be kept awake.
- **Fresh**: opened for what is held now, to be kept awake, or as another device chosen, and has played nothing.
- **Rested**: the same, once there was nothing to play.
- **Used**: has played, or was given something once it had rested.
- **Reopening**: the last one failed as it played, and another is opened once, by a set time.
- **Retrying**: the first try at a stream failed, and the second is made once, by a set time, to keep the device awake.
- **Missing**: both tries failed, and the time the device is to be kept awake is not over.

What an open stream does is one value too (`Device`, in [`run.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-audio/src/mixer/run.rs)):

- **Running**: it plays what it was given.
- **Awake**: it is started and has nothing to play, until a set time.
- **Stopped**: it was never started, or its awake time is over.

Speech, the mixer's one source, **wants to play** when it is not paused and holds a part.

## The rules

- **One is opened for something to play**, when none is open or a notice of Windows' has since asked for another ("The output device"), or to go on keeping the device awake ("Keeping the device awake"). Nothing is opened at the start or once the awake time is over, but for another device chosen, and an open stream is kept while idle. A part wants to play before its audio has come, so the open runs beside the synthesis.
- **Any failure ends a stream**, whatever its error, since a remote session's end gives codes no list holds (`nvda/source/nvwave.py` 351 to 353). Each source goes back to the first frame not yet heard.
- **A stream that failed as it played** is followed by one more, opened when such a notice comes, or after 200 ms (`REOPEN_WAIT`), whichever is first. No other wake opens it. Windows may tell of a lost device before it has named the next, and a device being reconfigured refuses a stream for some 60 ms, so an open at once would lose speech that NVDA keeps. The 200 ms is the longest NVDA waits before it looks again (409 to 415) (Claude, 2026-12-23).
- **An open that fails, or a stream that fails before it has played**, was the one try of what wanted to play. Everything that wanted to play is lost, with what stands behind it in the lanes. The mixer plays nothing at or below the newest generation lost, and tells speech of that one once the lanes hold no more to lose, so that what is said once speech knows has a try of its own. No mark in it is told, so nothing seems heard that was not.
- **Paused speech is kept** through all of this, since it does not want to play. Its resume tries.
- **A loss ends everything speech holds**, so say-all stops where it was, on the line being read. The next thing said tries again. What was lost is not kept for the second try, which is for the device alone (Dickson, 2026-12-27; "Keeping the device awake"). If a key had already let go of what was lost, the loss ends nothing said since.
- **A loss is a warning in the log, not an error.** An error plays the error sound, whose own open would fail and log another, without end.

**What bounds the opens.** A failed open leaves nothing that wants to play, so there is one for each thing said. A choice adds its own try. To keep the device awake there is one for each notice, and one for the loss of a stream that had played. After any of these fails, at most one more follows by itself, and a stream lost before anything played on it is such a failure. A stream that fails again and again must have played something new each time, with a wait between unless a notice came too.

**What an open of the mixer's holds up** is the audio thread alone. A key's cut waits for an open under way; Core, the hook and speech's thread wait for none.

**Three notices** are taken from Windows: that the default output device changed, that the chosen one can be played on again, and that it no longer can. Each raises a count, which each open and pass compares, and wakes the audio thread, which may be waiting to open again with no stream to bring a pass (Claude, 2026-12-23). The third is a failure of the stream on the chosen device, which nothing else tells of while nothing plays (Claude, 2026-12-27). Any other device that arrives needs no notice, since the next open finds it.

A failed wait of the audio thread, the delivery thread or the sounds' thread, which only a broken handle causes, panics, so that Core is started again. A call of the audio thread's into its device that takes too long is logged, as is a sound that begins late, and nothing watches for one that never returns ([ADR 0010](../../reference/adr/0010-the-guardian.md)).

## The sounds tied to no utterance

The start and exit sounds, the error sound and any other played at once for an event have a thread, `verbatim-sounds`, and a stream of their own, which Windows mixes with speech's ([`sounds.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-audio/src/mixer/sounds.rs)) (Dickson, 2026-12-28). So one is heard some 16 ms after it is given, whatever is queued of speech, and speech neither waits behind it nor changes. A sound of an utterance, an indication's with its words among them, stays in speech's stream, in its place, and is cancelled with it.

The thread may block, allocate and free, which the audio thread may not, so it needs no states: it takes a sound, plays it to its end or until the next, and waits.

- **A new sound stops the last**, as NVDA's `playWaveFile` does (`nvda/source/nvwave.py`). Of several given at once, or as a stream opens, the last alone is heard.
- **The stream is held, stopped, between sounds**, since an open takes 8 to 10 ms. The first sound opens it.
- **It looks at its stream as a sound begins and at each period of one.** Where that was lost, or the default device changed or another was chosen, it opens another, once, and the sound goes on there (Dickson, 2026-12-28). With none to open, the sound fails with a warning. No notice wakes it.
- **Both streams follow one choice of output device** and one count of Windows' notices ([`notices.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-audio-wasapi/src/notices.rs)), which whichever opens first asks Windows for.
- **Each sound's end is told once**, whether it played, was cut, failed or the mixer stopped. Verbatim's exit waits for its sound's.
- **The mixer's device is kept awake after a sound as after speech.** As a sound is given the audio thread is told when it will end, and counts the awake time from the later of that and the end of speech. A device that sleeps, or is not open, is started for it, given nothing.
- **A recording's sound file has each sound where it was heard**: its writer is given one as it ends, with how much of it was heard, and adds it to what the file holds there ([`wav.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-audio/src/wav.rs)). A `device` line of the log says when each began.

## The output device

`output_device` of `[audio]` is `default`, as at first, or the ID Windows gives an output device, as NVDA's "Audio output device". Speech and sounds are played on it alike, each by a stream of its own. It is read as Verbatim starts, and the audio thread can be asked for another while it runs ("Its settings"). The rules are [`output.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-audio/src/output.rs)'s, which the tests' device goes by too:

- **Each open looks for the chosen device first**, and takes the default one while it is not there: unplugged, disabled, unknown, or a recording device (NVDA's `getPreferredDevice`, 526 to 565). So an ID that names nothing costs nothing but the choice. The log and the recording say which of the two a stream was opened on.
- **While a stream is open on the chosen device no notice asks for another**, so a new default device moves nothing.
- **Once the chosen device failed a try**, its loss asks for another, which is the default one, and so does its return. A new default device does not: the chosen one is still there and would only be tried again (Claude, 2026-12-27).
- **On the default device in its place**, a new default is gone to, as with none chosen, and so is the chosen device once it returns: at once if something plays or the device is kept awake, else for the next thing said.
- **The return is Windows' notice that a device can be played on, of the chosen one's ID.** NVDA counts every such notice and then asks Windows whether the chosen device is there (567 to 580). The audio thread here asks nothing before it opens (Claude, 2026-12-27).
- **The chosen device lost as it plays** is waited for the whole 200 ms, though a new default is named sooner: it may only be changing its format, and another default says nothing of that (Claude, 2026-12-27).
- **A chosen device that is there and refuses a stream**, as while another program holds it alone, is an open that fails. The default one is not tried, as in NVDA (283 to 299).

### Without effects

With `skip_audio_effects` on, every stream, the white noise's too, is opened as a raw one (`IAudioClient2::SetClientProperties`, `AUDCLNT_STREAMOPTIONS_RAW`), which passes by the effects Windows or the driver adds, but for those a device always applies (Dickson, 2026-12-28). It and the device are one choice ([`OutputChoice`](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-model/src/settings.rs)) wherever the device goes, so a change of either or both is one request with one answer.

- **Whether a device can** is the boolean `System.Devices.AudioDevice.RawProcessingSupported` in its property store (`IMMDevice::OpenPropertyStore`), read at each open with the setting on, and for the page's list. One that lacks it, or whose property cannot be read, is taken as one that cannot, and the log says so.
- **On a device that cannot**, its streams are opened as without the setting.
- **One that can and then refuses** is an open that fails, with no second try (Claude, 2027-01-01).

## Its settings

The audio thread is made with three values: the output, which is the device and whether its effects are left out, the awake time and the white noise's volume. The first two can change while it runs, each by a message from the lane that carries sounds ([`lane.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-audio/src/mixer/lane.rs)). Core asks for both as the settings dialog keeps them. The Audio page lists the devices itself: as it is first shown the GUI's thread asks Windows ([`listing.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-audio-wasapi/src/listing.rs)), and it keeps the list until the dialog closes. What Core does with the answer about a device is in [The settings and their dialog](settings.md), "Another audio device".

**Another device** cuts speech and starts afresh, while a sound tied to no utterance goes on, on the new device, between two passes (`recover.rs`, `change_over`) (Dickson, 2026-12-28). So does leaving out the effects, or not:

- **What speech plays and what waits of it is lost**, as by an open that fails, so say-all stops. Speech is told before the device is opened, so nothing waits for it. Paused speech is kept, as through any loss, and its resume plays on the device then in use (Dickson, 2026-12-28).
- **The new device is opened at once, as at the start**: with nothing to play too, so that one that cannot open is told of, and left stopped. The awake time ends with the old stream, and runs again after the next thing said or sound given, or after a sound that goes on from the old device (Claude, 2026-12-28).
- **If it does not open**, the old one is chosen again, with its effects as they were, and opened for the next thing said.
- **What is said while it opens** waits, and is heard on whichever device is then in use.
- **Each choice has one answer**, opened or not, by a token whose drop is the second. The delivery thread gives it, after it has written what became of the streams. A choice that finds its lane full or the mixer stopped is answered at once. Only a failed open is a failure: a device that opens and gives no sound is not looked for.

**Another awake time** holds at once, for what is playing too. Only one that already runs, with nothing playing, keeps its end, as in NVDA (`nvda/source/nvwave.py` 364 to 368).

## Keeping the device awake

Some devices, wireless ones above all, sleep when nothing plays and lose the start of what comes next. So the stream stays started for `awake_seconds` of `[audio]` after the last thing heard, speech or a sound, 30 by default and at most an hour, as NVDA's "Time to keep audio device awake after speech". With 0 it stops as soon as it has nothing to play.

NVDA has a second player write silence for that time (`SilencePlayer`, 723 to 836). Verbatim leaves its stream started and writes nothing. Windows gives the device silence for a started stream that has none, and nothing for one that is stopped. Tried on 2026-12-27 on a virtual machine's sound device, for up to 30 seconds without a write:

- the engine went on giving the device a period every 10 ms, all of it silence, with no error, and the sound before and after was captured frame for frame as given;
- the stream's clock stood at what had been written and went on from there with the next write, so what has been heard is worked out as before;
- what was written next began up to one 10 ms period later than on a stopped stream, whose start has the engine begin at once, about 3 to 8 ms at the median. With a second stream kept started, as in NVDA, it began as late.

That machine's device never sleeps, so that one that does stays awake was not seen.

The rules:

- **The time runs from when the device has nothing left to play**, or from the cut or pause that took back what it held. Only more speech, or a sound that ends later, puts its end off.
- **Awake, the audio thread waits for its wake event and the time's end alone**, not for the stream's event, which goes on with each period.
- **A cut stops and resets the stream as it always does**, so silence comes as soon. The stream is then started again with nothing to play but its silent frame, which holds up the audio thread alone: from the cut to its next wait took 0.77 ms at the median, and 0.41 without.
- **A new default device, or the chosen one returned, is opened at once** and kept awake for what is left of the time, as NVDA's silence player goes on in it, so it is awake before the next words (Dickson, 2026-12-27).
- **A device lost while awake was playing nothing**, so if its stream had played before, another is opened as soon as the loss is found, with no wait, and kept awake in the same way. If what a lost device was playing is cut or paused before another is opened, the time runs from then, and one is opened at once.
- **One that does not open or start, or is lost before anything played on it, is tried at most twice**, whatever it was opened for (Dickson, 2026-12-27). The second try comes after 200 ms (`REOPEN_WAIT`), or sooner with a notice, one that came during the first among them. It plays nothing: it has the device awake for the next words, for what is left of the time, or for the whole of it from the loss of something said where none ran. If it fails too, nothing is tried until the next notice or the next thing said, each of which begins its own two. So a device that another program holds alone keeps no processor busy.
- **What is said before the second try** opens the device at once, by a first try of its own, as does what is said while a try to keep the device awake runs and fails.
- **Once the time is over nothing is opened** until something is said, so no second try is waited for that would come later, and with `awake_seconds` 0 there is none. If it ends as a device is opened, that one stays open and stopped.

### White noise

Some devices sleep through silence too. With `white_noise_volume` of `[audio]` above 0, faint white noise takes the place of silence, as with NVDA's `audio.whiteNoiseVolume`, which its settings dialog does not show. It is 0 by default, up to 100, and is played only where the device is kept awake.

- **It is on from the first frame played to the awake time's end**, under speech and sounds and through every cut and pause. NVDA asks its player for more at each piece of audio fed (`nvda/source/nvwave.py` 364 to 368), so it does the same.
- **It has a stream of its own**, as in NVDA, on the device the mixer's stream was just opened on. In one stream each cut would break it off, and what is said next would wait behind the noise already queued (Claude, 2026-12-27).
- **The audio thread writes it**, where NVDA has another thread: 400 ms are held, and more is written every 200 ms while nothing plays. So it wakes five times a second while awake, for well under a millisecond of processor time each. At 0 there is no such stream, wake or write.
- **It is as loud as NVDA's**: samples of the same spread, in the same format of one channel, which Windows spreads over the device's.
- **If it fails, only the noise ends**, until a device is next opened. The failure has the audio thread look at the mixer's stream, so a lost device is found within 200 ms.
- **It is not in a recording's sound**, which holds what the mixer played.

## The queue

The device is asked to hold 80 ms (`DEVICE_QUEUE_MS`), and the silent device of the tests holds as much. NVDA asks for 400 (30). The length weighs two things, measured on 2026-12-24 on a silent and a real device, at least 20 runs a case, the lengths side by side:

- **Gaps.** With every processor busy, Windows at times does not run the audio thread for 40 to 60 ms, though it has Pro Audio priority and more speech at hand; a thread at the same priority that did nothing else was held up as long, in part at the same moments. At 40 ms, 11 of 80 runs had a gap, of at most 16 ms. None of 40 had one at 80 ms, nor any at 100, 200 or 400. The longest time between two passes was 113 ms, in a run of a longer queue, so 80 makes a gap rare, not impossible. An idle machine had none at 40.
- **A sound that starts while speech plays**, in one stream with it, as a sound of an utterance is: what is queued plays first, so it is late by the queue's length, 35 ms at 40, 77 at 80 and 395 at 400. The sounds tied to no utterance are not in it.

A key's cut stops and resets the device, so silence takes the same at every length, 0.4 ms at the median, and what is said next is given to the device as soon.

A new sound could also be mixed into what is queued by stopping, resetting and refilling the device. That was tried and is not built: the engine at times takes a period during it, heard as a click or 10 ms of silence.

## What Windows does to the stream

Both are kept from the mixer, in [`verbatim-audio-wasapi`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-audio-wasapi/src/lib.rs), and both are NVDA's.

- **It fades in a stream that starts on a frame that is not silent**, over 10 ms. Leading silence is not played, unless `trim_leading_silence` is off, so this took the first consonant of what is said on a stream that had been stopped. One silent frame is played first after each stop. A stream that is awake is not faded in. The test [`heard`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-audio-wasapi/tests/heard/main.rs) captures what Windows plays; it needs a sound device and is run by hand.
- **It lowers every other program during a call.** Each stream opts out as it opens. A refusal is logged once and changes nothing else.

## Where it differs from NVDA

What a user hears differently is in [the parity entry](https://github.com/Neurrone/verbatim/blob/main/docs/parity/speech-audio.md), "An audio device lost or missing". Three things NVDA does are faults not ported:

- After a loss, speech that no key caused stays unspoken until a key is pressed, though a device is back. The speech manager believes the synthesizer still speaks (`nvda/source/speech/manager.py` 236 to 262 and 705 to 715), until a cancel resets it (220 to 234).
- A device lost while speech is paused resumes it, since the feed that opens the new stream starts it (448 to 458).
- Started with no device, NVDA stays silent once one arrives. eSpeak NG does not load without a player (`nvda/source/synthDrivers/_espeak.py` 382), and OneCore's driver never clears that it is busy (`nvda/source/synthDrivers/oneCore.py` 272 and 437 to 445).

The marks differ too. NVDA, when its reopen succeeds, tells every mark waiting on the old stream at once (333 to 337), though the audio before them was not heard. Verbatim tells a mark only once what is before it has been heard.

## Sequences a change must not break

Each is a case of the mixer's [`lone.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-audio/tests/mixer/lone.rs), [`choice.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-audio/tests/mixer/choice.rs), [`absent.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-audio/tests/mixer/absent.rs), [`awake.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-audio/tests/mixer/awake.rs), [`chosen.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-audio/tests/mixer/chosen.rs), [`devices.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-audio/tests/mixer/devices.rs) or [`parts.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-audio/tests/mixer/parts.rs), or of the module [`recover.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-audio/src/mixer/recover.rs). A chosen device's return, its loss while awake or stopped, and a new default beside it, are held in two parts: which notice asks for another device by [`output.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-audio/src/output.rs), and what the mixer then does in each state by `awake.rs`, with the default device.

- **Headphones unplugged as "Chapter two" is read, the speakers the new default.** It goes on in the speakers from where it stopped, as soon as Windows has named them. NVDA goes on too, less up to 400 ms.
- **The same, with Windows naming the speakers too late.** Speech stops. The next thing said is heard in the speakers.
- **The same within the awake time.** The speakers are opened at once and kept awake for the rest of it.
- **The same once that is over.** The next thing said is heard whole in the speakers.
- **While awake, the new device does not open.** It is awake after the second try if that opens, 200 ms later. What is said next is heard if one opens then, and so is what is said while the open runs.
- **The default device changed, or its format, while speech plays.** Speech goes on, and nothing is lost if the device is ready in time.
- **A key cuts what waits for the open.** What is said next is heard once the open is due.
- **The only device goes during say-all, and "Downloads folder" is said before one returns.** Both are lost, and say-all stays stopped. What is said once a device is back is heard, with no key needed first.
- **No device at the start.** Each thing said is lost after one open, and one more follows for the device alone. What is said once a device arrives is heard.
- **Ten things said at once with no device.** All ten are lost after one open.
- **A device that opens and fails its first write each time.** Each thing said is lost after one open.
- **A loss during a pause.** Nothing is opened or lost. At the resume, speech goes on from where it stopped if a device opens. A sound played during the pause is heard on its own stream, and leaves the paused speech.
- **A cut, a pause, a loss, a new default device or Verbatim's exit**, each while the device is running, awake and stopped.
- **Headphones chosen, and not there at the start.** Everything is heard on the default device. They are switched on as a line is read, and the rest of it is heard in them.
- **The chosen headphones unplugged as "Chapter two" is read.** 200 ms later it goes on in the default device from where it stopped.
- **The chosen device lost, returned, or left alone by a new default**, each while the device is running, awake and stopped.
- **Another device chosen as say-all reads**, which opens or does not. Say-all stops, and what is said next is heard, though it was said while the device opened.
- **A sound as speech plays, as another sound does, or several at once.** The last is heard whole, and speech unbroken.
- **The device lost, changed or chosen as a sound plays**, or between two. The sound goes on, or the next is whole, on another stream; with none to open it fails, and speech goes on.
- **Verbatim's exit as a sound waits, opens its stream or plays.** Its end is told, once.
- **A sound while the device is running, awake, stopped, never opened or given up.** The device is awake until the awake time after it.
- **Another device chosen**, which opens or does not, while the device is awake, never opened, paused, or being waited for after a loss; as an open for something said fails; and as the mixer ends.

## Limits

- A driver that hangs in the open of a chosen device leaves speech silent, as in any open.
- What is said between a loss, a choice's among them, and speech's taking it, or given to the audio thread while an open runs that fails or has a choice waiting behind it, ends with what was lost. The first is a few milliseconds, the second as long as the open.
- How long after an unplugged device fails Windows names the next default was not measured. If it is longer than the wait, what was being said is lost. NVDA has the same limit, and may lose less of a long line. A recording's lines show it: each stream opened or closed, and each change of the default.
- A sound that goes on in another stream lacks what the old one had queued, at most 80 ms, which the recording's file has. NVDA loses up to 400.
- A sound that plays as its device is lost fails if Windows cannot open another at once, as while one is reconfigured in place. NVDA tries once too.
- A sound that plays as a device that refuses is chosen most likely fails, since its thread looks at the choice before it is taken back.
- An open for a sound that hangs holds up every sound after it, and Verbatim's exit until its bound. Speech goes on, unless it is the first open of all, which registers for Windows' notices.
- A recording that is stopped, or whose Core dies, as a sound plays lacks that sound in its file.
- While another program holds the chosen device alone, everything said is lost, as in NVDA.
- A chosen device that returns and then refuses a stream, or goes again before it has played, takes with it what the default one was playing in its place. The next thing said tries again.
- A device kept awake whose stream Windows ends without one of the three notices, as when the format of the chosen one is changed, is found lost only by the next thing said, and may lose the start of that if it sleeps. With white noise it is found within 200 ms.
- A device that refuses both tries sleeps until the next notice or the next thing said. NVDA goes on trying while the awake time runs.
- Where Windows refuses its notices, the chosen device's return is found only by the next open, which something else must bring.
- On a device not at 48 kHz speech is converted twice, by Verbatim and by Windows. On a device of more than two channels Windows places the two.
- Windows refuses the shorter periods of `IAudioClient3` to a stream it converts (tried 2026-12-23), so they could serve only devices at 48 kHz stereo.
