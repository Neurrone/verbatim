# The audio device

What Verbatim does when the audio device goes, comes back, changes or cannot be opened. The rules are NVDA's, on the one mixer that plays speech and sounds alike; the mechanism is in the guide of the [mixer](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-audio/src/mixer/mod.rs), and what feeds it is in [Speech](speech.md). NVDA's citations are to `nvda/nvdaHelper/local/wasapi.cpp` unless another file is named.

## The model

NVDA looks at its device only as it feeds it audio. When it finds the stream invalidated or the default device changed, it opens another at once, once (380 to 402). If that fails, the audio fed is lost, the error is logged, and the next audio fed tries again (`nvda/source/nvwave.py` 350 to 361). Nothing retries by a timer, and nothing is noticed while nothing is said.

In Verbatim only the audio thread knows that a device exists. Everything is mixed in one format for the whole run (`MIX`, 48 kHz stereo), and Windows converts it for the device. So a device in another format is only another device, and no producer ever learns of a change.

The stream is one value the audio thread owns ([`state.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-audio/src/mixer/state.rs)):

- **Closed**: at the start, and after an open failed, or after a stream that was not playing failed.
- **Fresh**: opened for what is held now, and has played none of it.
- **Used**: has played, or has had nothing to play.
- **Reopening**: the last one failed as it played, and another is opened once, by a set time.

A source of the mixer, speech's or a sound's, **wants to play** when it is not paused and holds a part or a sound.

## The rules

- **One is opened only for something to play**, when none is open or the default device has changed since. Nothing is opened at the start or while idle, and an open stream is kept while idle. A part wants to play before its audio has come, so the open runs beside the synthesis.
- **Any failure ends a stream**, whatever its error, since a remote session's end gives codes no list holds (`nvda/source/nvwave.py` 351 to 353). Each source goes back to the first frame not yet heard.
- **A stream that failed as it played** is followed by one more, opened when Windows names another default device, or after 200 ms (`REOPEN_WAIT`), whichever is first. No other wake opens it. Windows may tell of a lost device before it has named the next, and a device being reconfigured refuses a stream for some 60 ms, so an open at once would lose speech that NVDA keeps. The 200 ms is the longest NVDA waits before it looks again (409 to 415) (Claude, 2026-12-23).
- **An open that fails, or a stream that fails before it has played**, was the one try. Everything that wanted to play is lost, with what stands behind it in the lanes. The mixer tells speech the newest generation lost and plays nothing at or below it later. No mark in it is told, so nothing seems heard that was not.
- **Paused speech is kept** through all of this, since it does not want to play. Its resume tries.
- **A loss ends everything speech holds**, so say-all stops where it was, on the line being read. The next thing said tries again. If a key had already let go of what was lost, the loss ends nothing said since.
- **A loss is a warning in the log, not an error.** An error plays the error sound, whose own open would fail and log another, without end.

**What bounds the opens.** A failed open leaves nothing that wants to play, so there is at most one for each thing said. A stream that fails again and again must have played something new each time, with a wait between unless the default changed too.

**What an open holds up** is the audio thread alone. A key's cut waits for an open under way; Core, the hook and speech's thread wait for none.

**One notice** is taken from Windows: that the default output device changed. It raises a count, which each open and pass compares, and wakes the audio thread, which may be waiting to open again with no stream to bring a pass (Claude, 2026-12-23). A device that arrives needs no notice, since the next open finds it.

A failed wait of the audio thread or the delivery thread, which only a broken handle causes, panics, so that Core is started again. A call into the device that takes too long is logged, and nothing watches for one that never returns ([ADR 0010](../../reference/adr/0010-the-guardian.md)).

## The queue

The device is asked to hold 80 ms (`DEVICE_QUEUE_MS`), and the silent device of the tests holds as much. NVDA asks for 400 (30). The length weighs two things, measured on 2026-12-24 on a silent and a real device, at least 20 runs a case, the lengths side by side:

- **Gaps.** With every processor busy, Windows at times does not run the audio thread for 40 to 60 ms, though it has Pro Audio priority and more speech at hand; a thread at the same priority that did nothing else was held up as long, in part at the same moments. At 40 ms, 11 of 80 runs had a gap, of at most 16 ms. None of 40 had one at 80 ms, nor any at 100, 200 or 400. The longest time between two passes was 113 ms, in a run of a longer queue, so 80 makes a gap rare, not impossible. An idle machine had none at 40.
- **A sound that starts while speech plays.** All sources share one stream, so what is queued plays first: such a sound is late by the queue's length, 35 ms at 40, 77 at 80 and 395 at 400. NVDA gives sounds a player of their own.

A key's cut stops and resets the device, so it takes the same at every length, 0.4 ms at the median, and what is said next is given to the device as soon.

To mix a new sound into what is queued, the device could be stopped, reset and refilled. That was tried and is not built: the engine at times takes a period during it, heard as a click or 10 ms of silence.

## What Windows does to the stream

Both are kept from the mixer, in [`verbatim-audio-wasapi`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-audio-wasapi/src/lib.rs), and both are NVDA's.

- **It fades in a stream that starts on a frame that is not silent**, over 10 ms. The mixer stops its stream whenever it has nothing to play, and leading silence is not played, so this took the first consonant of what is said after a pause. One silent frame is played first after each stop. The test [`heard`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-audio-wasapi/tests/heard/main.rs) captures what Windows plays; it needs a sound device and is run by hand.
- **It lowers every other program during a call.** Each stream opts out as it opens. A refusal is logged once and changes nothing else.

## Where it differs from NVDA

What a user hears differently is in [the parity entry](https://github.com/Neurrone/verbatim/blob/main/docs/parity/speech-audio.md), "An audio device lost or missing". Three things NVDA does are faults not ported:

- After a loss, speech that no key caused stays unspoken until a key is pressed, though a device is back. The speech manager believes the synthesizer still speaks (`nvda/source/speech/manager.py` 236 to 262 and 705 to 715), until a cancel resets it (220 to 234).
- A device lost while speech is paused resumes it, since the feed that opens the new stream starts it (448 to 458).
- Started with no device, NVDA stays silent once one arrives. eSpeak NG does not load without a player (`nvda/source/synthDrivers/_espeak.py` 382), and OneCore's driver never clears that it is busy (`nvda/source/synthDrivers/oneCore.py` 272 and 437 to 445).

The marks differ too. NVDA, when its reopen succeeds, tells every mark waiting on the old stream at once (333 to 337), though the audio before them was not heard. Verbatim tells a mark only once what is before it has been heard.

## Sequences a change must not break

Each is a case of the mixer's [`absent.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-audio/tests/mixer/absent.rs), [`devices.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-audio/tests/mixer/devices.rs) or [`parts.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-audio/tests/mixer/parts.rs), or of the module [`recover.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-audio/src/mixer/recover.rs).

- **Headphones unplugged as "Chapter two" is read, the speakers the new default.** It goes on in the speakers from where it stopped, as soon as Windows has named them. NVDA goes on too, less up to 400 ms.
- **The same, with Windows naming the speakers too late.** Speech stops. The next thing said is heard in the speakers.
- **The same while idle.** The next thing said is heard whole in the speakers.
- **The default device changed, or its format, while speech plays.** Speech goes on, and nothing is lost if the device is ready in time.
- **A key cuts what waits for the open.** What is said next is heard once the open is due.
- **The only device goes during say-all, and "Downloads folder" is said before one returns.** Both are lost, and say-all stays stopped. What is said once a device is back is heard, with no key needed first.
- **No device at the start.** Each thing said is lost after one open. What is said once a device arrives is heard.
- **Ten things said at once with no device.** All ten are lost after one open.
- **A device that opens and fails its first write each time.** Each thing said is lost after one open.
- **A loss during a pause.** Nothing is opened or lost. At the resume, speech goes on from where it stopped if a device opens. A sound played during the pause opens a stream for itself, and its failure leaves the paused speech.

## Limits

- What is said between a loss and speech's taking it, or given to the audio thread while the open that fails runs, ends with what was lost. Each is a few milliseconds.
- How long after an unplugged device fails Windows names the next default was not measured. If it is longer than the wait, what was being said is lost. NVDA has the same limit, and may lose less of a long line. A recording's lines show it: each stream opened or closed, and each change of the default.
- A sound whose open fails takes unpaused speech with it, and speech a sound, since both play through one stream.
- On a device not at 48 kHz speech is converted twice, by Verbatim and by Windows. On a device of more than two channels Windows places the two.
- Windows refuses the shorter periods of `IAudioClient3` to a stream it converts (tried 2026-12-23), so they could serve only devices at 48 kHz stereo.
