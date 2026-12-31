# Speech and audio

Deliberate differences in speech, say-all, synthesizer settings and sounds.

### Say-all's empty last line

NVDA queues an empty utterance for the empty line after the text's final line break.

Verbatim leaves it out.

**Approved** (Dickson, 2026-12-24).

### Speech settings model

NVDA (`synthDriverHandler.py`; [Synth drivers](../nvda/synth-drivers.md), "Loading settings and falling back") applies the refusal fallback to the voice only and fails a synthesizer on any other refused setting; when a synthesizer fails to load it goes back to the previous one, or else tries its `defaultSynthPriorityList`, OneCore, then eSpeak, then silence (501, 548 to 572), so it always starts; it writes a corrected voice back to the configuration at once; and its default voice is one matching its or Windows' language.

Verbatim:

- skips any refused setting, logging it, and starts the synthesizer with its own value;
- when the configured synthesizer cannot start, tries the other registered synthesizers, eSpeak NG first, and does not start when none can, having no silent synthesizer;
- counts a synthesizer as unable to start when it has not started with its saved settings within a limit, where NVDA waits for as long as it takes: each has 5 seconds from when it is tried, and the last one left has 7, at a start and at a switch alike, so one hung synthesizer does not keep Verbatim silent; a slow one is given up too, and the other is used until Verbatim starts again or the user chooses another (Claude, 2026-12-27);
- counts it as unable to start too when its host crashes or hangs on a saved setting, at a start and at a switch; the last one left is kept instead, speaking without that setting and those after it (Claude, 2026-12-23);
- at a switch, ends the old synthesizer before it starts the new one, and starts the old one again if the new one fails, as NVDA does (529 to 533 and 548 to 558); a saved value it is then lost at is left out, as at a start. **Approved** (Dickson, 2026-12-27);
- says once, when it starts with another synthesizer than the configured one, "Windows OneCore voices could not be started. Using eSpeak NG.", in the voice that did start, after the recording's announcement and before the first focus where that synthesizer has started by then, else behind what waits, the first focus among it, where NVDA says nothing and only logs it (`setSynth`, 539 and 551 to 559); a configured name that no synthesizer has is said as it is written. **Approved** (Dickson, 2026-12-23; that the words may come after the first focus, 2026-12-24);
- does not write a corrected voice back: a value the synthesizer refused is logged, and the settings file keeps what the user wrote. So it is with a value changed while Verbatim runs and refused, where NVDA's ring writes the voice that runs into the configuration (`synthSettingsRing.py` 92 to 98). That extension is **Approved** (Dickson, 2026-12-27);
- uses the synthesizer's own default voice; where that OneCore voice cannot be read or is not installed, one of Windows' language and country, then of its language, then any, as NVDA's OneCore driver chooses every default (`_getDefaultVoice`, `synthDrivers/oneCore.py` 605 to 639), but without looking first for one of the reader's own language when that is set to another than Windows'. That last difference is **Pending** (Claude, 2026-12-25).

**Approved** (Dickson, 2026-12-24).

### A value the synthesizer crashed at

NVDA runs its synthesizers' engines in its own process, so a value that crashes one ends NVDA.

Verbatim drops a new value that two hosts are lost at, and one the synthesizer refuses, and puts back the last value that ran. Chosen again at once, a dropped value is said, as "Rate 75", and skipped: the voice stays as it was until a different value is chosen for that setting.

**Approved** (Dickson, 2026-12-27).

### A line the synthesizer fails at

NVDA runs its synthesizers' engines in its own process, so one that crashes ends NVDA. A OneCore call that never returns leaves NVDA silent, since its driver waits for it before it speaks again (`synthDrivers/oneCore.py` 324 to 328 and 425 to 445). One that returns an error is logged, and the next line is said (447 to 457).

Verbatim plays what the synthesizer gave of the line, leaves out the rest, and says what comes next, with a new process of the synthesizer where the last one crashed or hung. A hang is judged after ten seconds. After an error it does the same, as NVDA does. The line is not tried again.

**Approved** (Dickson, 2026-12-28).

### The gap between two utterances

NVDA leaves a longer gap between two utterances that follow each other, such as a dialog's title and its first control. Measured from a dialog's title to what follows, two readings each (2026-12-29): 369 ms with OneCore and 35 to 36 ms with eSpeak NG.

Verbatim's gap is shorter: at most 18 ms with OneCore, and 8 to 9 ms with eSpeak NG.

**Approved** (Dickson, 2026-12-28).

### The settings ring while a synthesizer loads

NVDA's main thread waits as a synthesizer loads, so a key of the ring pressed meanwhile acts after it.

Verbatim says and does nothing for such a key, and the ring does not move. "No settings" is said only of a synthesizer that has none, as in NVDA.

**Approved** (Dickson, 2026-12-27).

### The synthesizer before one is chosen

NVDA starts with Windows OneCore until the user chooses a synthesizer (`speech.synth`, `auto` by default, `config/configSpec.py` 36; `defaultSynthPriorityList`, `synthDriverHandler.py` 501 and 526 to 528).

Verbatim starts with eSpeak NG.

**Approved** (Dickson, 2026-12-27).

### eSpeak NG's default rate, pitch and inflection

NVDA's driver starts eSpeak NG at rate 30, pitch 40 and inflection 75 (`synthDrivers/espeak.py` 85 to 87).

Verbatim starts it at rate 50, pitch 50 and inflection 80.

**Approved** (Dickson, 2026-12-27).

### eSpeak NG's rate boost in the settings ring

NVDA's ring has a rate boost between eSpeak NG's rate and its pitch (`synthDrivers/espeak.py` 35 to 43), so its next setting after the rate says "Rate boost off".

Verbatim has no rate boost for eSpeak NG yet: the next setting after the rate is the pitch. It comes with [the synthesizers' phase](../roadmap/synthesizers.md).

**Approved** (Dickson, 2026-12-27).

### eSpeak NG's pitch or inflection stepped from 50

NVDA turns a percentage into eSpeak NG's own 0 to 99 and reads it back, rounding both ways (`autoSettingsUtils/utils.py` 10 to 32; `synthDrivers/_espeak.py` 33 and 34), so a pitch or inflection of 50 reads back as 51, the only value of either that changes. The ring's next step starts from 51: "Pitch 56" or "Pitch 46".

Verbatim keeps the value it was given: "Pitch 55" or "Pitch 45".

**Approved** (Dickson, 2026-12-27).

### A setting changed just before Verbatim quits

NVDA's ring writes a changed value into its configuration in memory at once (`synthSettingsRing.py` 63 to 65), and saves that as it exits.

Verbatim saves a change once the synthesizer's host has answered that it runs. One made just before a quit is lost where that answer has not been taken: usually a moment, but longer while the host starts or finishes the words it is saying. A change not yet answered when a switch of synthesizer begins is lost in the same way. So is the first of two quick changes of one setting where the synthesizer refuses the second: the first is heard, and the file keeps the older value. A step of the ring not yet answered is lost too where the settings dialog's slider then tries the same setting and Escape undoes that.

**Approved** (Dickson, 2026-12-27 and, for the two quick changes and the step lost to a slider, 2026-12-28).

### An audio device lost or missing

NVDA opens its device again once, at once, when what it plays on is invalidated or the default changes; when that open fails, the audio fed is lost, with its marks, the error is only logged, and the next audio fed tries again (`feed` and `reopenUsingNewDev`, `nvdaHelper/local/wasapi.cpp` 326 to 341 and 375 to 405; `nvwave.py` 342 to 358). What it had queued on the old device is not played again, though its marks are told. It looks for a loss only as it feeds, up to 200 ms after the device went. After a loss say-all stops at about the line being read, and stays stopped when a device returns, unless audio of the same utterance fed later finds a device: the mark after the lost audio is never told (`nvwave.py` 350 to 361), so the speech manager believes the synthesizer still speaks and pushes nothing more until a key cancels speech (`speech/manager.py` 236 to 262 and 705 to 715, `_reset` 220 to 234).

By the same lines, speech that no key caused stays unspoken after the loss until a key is pressed, though a device is back. That is a fault of NVDA's, not ported: in Verbatim the next thing said tries the device again.

NVDA started with no device stays silent once one arrives, since a player that cannot open its device raises (`nvwave.py` 250 and 298 to 305): eSpeak NG then does not load (`synthDrivers/_espeak.py` 382), and OneCore never clears `_isProcessing`, so it synthesizes nothing more (`synthDrivers/oneCore.py` 272 and 437 to 445). That is not ported either: in Verbatim the first words after a device arrives are heard.

Verbatim:

- opens a stream only when something is to play and none is open on the default device, once. When none opens, or one fails before it has played, what is held and waiting is lost with its marks, a warning is logged, and the next thing said tries again; one more try before that is for the device alone ("The audio device kept awake"). A device that returns plays only what is said from then on, and say-all stops where it was and stays stopped, both as in NVDA. That speech is lost is **Approved** (Dickson, 2026-12-23);
- after a stream that failed as it played, opens another as soon as Windows names another default device, or 200 ms after, the longest NVDA waits before it looks. What was cut short goes on from where it stopped, where NVDA loses up to 400 ms, and a mark is told only once what is before it has been heard;
- keeps paused speech, whose resume tries again, where NVDA's player starts it as it finds the loss (`wasapi.cpp` 409 to 415, 448 to 458).

**Approved** (Dickson, 2026-12-24): these differences, of which the first words after a loss heard with no key first, the first after a device arrives, and a pause that a loss does not end, are faults of NVDA's not ported. [The audio device](../../books/dev/src/explanation/design/audio-device.md), "Where it differs from NVDA", gives each with NVDA's lines.

### The chosen output device lost or returned

While the device chosen as "Audio output device" is not there, NVDA plays on the default one. As it next feeds audio after a device's state has changed, it looks for the chosen one and opens it if it is back (`open`, 266 to 280, and `didPreferredDeviceBecomeAvailable`, 567 to 580, `nvdaHelper/local/wasapi.cpp`). It looks for a loss as it next feeds, up to 200 ms after, and opens another at once. In both it loses what it had queued, up to 400 ms, and tells its marks.

Verbatim plays on the same device in each case, and goes on from where it stopped, as "An audio device lost or missing" says of a new default. When the chosen device is lost as it plays, Verbatim always waits 200 ms before it opens another.

**Approved** (Dickson, 2026-12-27).

### Speech and sounds as the audio device is changed

When the output device is changed in its settings, NVDA loads its synthesizer again, which ends what is being said (`gui/settingsDialogs.py` 3792 to 3798; `synthDriverHandler.py` 529 to 533). A sound that plays ends on the old device, since each sound has a player of its own (`playWaveFile`, `nvwave.py`). In Verbatim speech ends too, but a sound tied to no utterance, such as the exit's, goes on, on the new device; one of an utterance ends with it. Paused speech is kept, and its resume plays on the new device.

**Approved** (Dickson, 2026-12-28).

### A new audio device that cannot be opened

NVDA saves the choice first. With eSpeak NG it then says that the synthesizer could not be loaded (`gui/settingsDialogs.py` 3795 to 3798; `synthDrivers/_espeak.py` 382), and with OneCore nothing, since that makes its player with its first audio (`synthDrivers/oneCore.py` 272). Verbatim says that the audio device could not be opened, goes on with the device it had, and keeps that in the settings.

**Approved** (Dickson, 2026-12-28).

### Audio devices that Windows cannot list

NVDA handles no error of Windows' as it lists the devices for its Audio page (`getOutputDevices`, `utils/mmdevice.py`; `AudioPanel.makeSettings`, `gui/settingsDialogs.py`). In Verbatim the page opens with that one control unavailable, its paragraph says that the devices could not be listed, and OK leaves the device as it was.

**Approved** (Dickson, 2026-12-28).

### Sounds that follow the voice's volume

With "Volume of NVDA sounds follows voice volume" on, NVDA reads the synthesizer's volume as each sound is played (`_setVolumeFromConfig`, `nvwave.py` 456 to 466). The start sound is played before a synthesizer is loaded and the exit sound of a quit after it is ended, so both keep the sounds' own volume (`core.py` 737 to 741, 1128 and 1138 to 1145).

Verbatim does the same with `[audio] sound_volume_follows_voice`, but for four cases:

- a sound within an utterance is as loud as the volume was when the utterance was given to speech, not when its place is reached. The ring's keys cut speech, so the two differ only for an utterance given between the key and its command;
- Verbatim goes on while its synthesizer starts, where NVDA waits for it. An error sound in that time keeps the sounds' own volume;
- a restart of a crashed synthesizer may drop the volume that it crashed with. Sounds keep to that volume until the next change of a setting of the voice, though the voice is back at the synthesizer's own. In NVDA such a crash ends NVDA;
- when Windows ends the session, NVDA plays its exit sound with its synthesizer still loaded, so that one follows the voice (`onEndSession`, `core.py` 662 to 677). Verbatim plays no exit sound then: the guardian ends every process at once (`session_ended`, `crates/verbatim-guardian/src/run.rs`). Closed by Restart Manager alone, it quits as it does from its menu, with the exit sound at the sounds' own volume.

**Approved** (Dickson, 2026-12-27).

### An exit sound that is missing

With no `exit.wav`, NVDA exits at once and says nothing: opening the file fails (`playWaveFile`, `nvwave.py` 93) and the error is swallowed (`core.py` 1138 to 1145).

Verbatim says "Exiting Verbatim", as it says the words of any indication whose sound is missing, and exits once they are heard, or after 2 seconds at the most. Where no synthesizer could start, it exits at once.

**Approved**.

### The audio device kept awake

NVDA keeps the device awake after speech with a second player of silence, or of white noise (`SilencePlayer`, `nvdaHelper/local/wasapi.cpp` 723 to 836). It looks at its device at least every 200 ms, so it goes on in another within that of any loss (`feed`, 375 to 402). While none opens it tries again and again until the time is over (`run`, 798 to 818).

Verbatim opens another as Windows tells of a new default device, or of the chosen one's loss or return. Two things differ, and after either a device that sleeps may lose the start of the next thing said:

- A device that does not open, or is lost before anything plays on it, is tried once more, after 200 ms or at such a notice, and then only at the next notice or for the next thing said, where NVDA tries without a pause. So another program that holds the device alone does not keep a processor busy.
- Verbatim is not told when only the format of the chosen device is changed, which ends its stream, so it opens the device again only for the next thing said. With white noise on it looks every 200 ms, as NVDA does.

**Approved** (Dickson, 2026-12-27).

### A long text is synthesized in pieces

NVDA gives the synthesizer an utterance's text whole, however long: OneCore as one SSML document (`synthDrivers/oneCore.py`, `speak`, 304 to 322), eSpeak NG in one call (`synthDrivers/espeak.py` 243 and 244; `synthDrivers/_espeak.py`, `_speak`, 228 to 241).

Verbatim gives it a text over 1,000 characters in pieces of at most 1,000, cut at the last sentence end, else clause, else word, else between two characters, and asks for a piece only as the audio before it nears its end. So the first words of a long line are not held up by the synthesis of all of it, and a cut inside a sentence is heard as a sentence's end. With OneCore a sentence's end that falls at a cut has a pause of about 50 ms, against 450 ms in the same text whole, and a cut between two words has some 40 ms more; both stay until the second part of [the speech reducer's phase](../roadmap/speech-reducer.md).

**Approved** (Dickson, 2026-12-24).

### A line over 64 KB

NVDA reads a line's text whole, with no limit (`_getTextFromUIARange`, `NVDAObjects/UIA/__init__.py` 653 to 658, `getText(-1)`).

Verbatim reads at most 64 KB of UTF-8 of one line, or of any other unit of text (`MAX_CHUNK_BYTES`), cut at a character boundary, so that one unit cannot grow without bound what crosses between its processes. The rest of the line is not spoken, and the user is not told.

**Approved** (Dickson, 2026-12-24).

### Settings dialog during a synthesizer switch

NVDA's Select Synthesizer dialog's OK calls `setSynth` on the GUI thread (`SynthesizerSelectionDialog.onOk`, `gui/settingsDialogs.py` 1293 to 1313), which starts the new synthesizer and sets the configured one before it returns (`synthDriverHandler.py` 504 to 547), so the settings dialog's OK and Cancel can never be pressed while a switch is under way.

Verbatim: the switch does not block the GUI thread, since a synthesizer host can take its time limit to start, so the settings dialog can be used and closed meanwhile. OK in Select Synthesizer saves the choice once the synthesizer chosen runs, and the settings dialog's OK, Apply and Cancel neither save nor undo it. Where another runs in its place, the choice in the file stays as it was. Values tried of the synthesizer that ran end unsaved, as NVDA's do when `setSynth` ends the driver.

**Approved** (Dickson, 2026-12-28).

### The Speech page while another synthesizer starts to run

NVDA makes its whole Voice group again from the configuration when the synthesizer changes (`AutoSettingsMixin.refreshGui`, `gui/settingsDialogs.py`), so what the user changed in it and has not kept is lost, "Delayed descriptions for characters on cursor movement" among it.

Verbatim: only what is the synthesizer's own changes: the controls of its settings are made again, and the capital pitch, "cap" and spelling settings show the new synthesizer's values. An edit of any other control stays until OK, Apply or Cancel. The focus stays where it is, or goes to the first of the synthesizer's settings where it was on one of those.

**Approved** (Dickson, 2026-12-28).

### Select Synthesizer while it switches

NVDA's Select Synthesizer cannot answer until the switch has ended (above). A synthesizer that does not load is named by its id: "Could not load the sapi5 synthesizer." (`_synthWarningDialog`, `gui/settingsDialogs.py`). OK with the one that runs starts it again.

Verbatim: OK leaves the window open with "Switching synthesizer" shown under the list, which is shown and not said, since nothing can speak until it is no longer true. Escape closes the window, and the switch goes on; a failure is then told in the same box, over the settings dialog if that is still open. The box names the synthesizer as the list does: "Could not load the Windows OneCore voices synthesizer." OK with the one that runs saves the choice, which a fallback's was not, and starts nothing. The settings dialog asked for meanwhile opens once a synthesizer runs, under the box if the switch failed. A synthesizer that the settings file names and Verbatim does not have is in the list, by its id; NVDA lists only those it has (`getSynthList`, `synthDriverHandler.py` 456 to 483).

The window is modal over the settings dialog, as NVDA's (`onChangeSynth`, `gui/settingsDialogs.py`). The menu's Settings item, chosen while it is open, opens nothing, and nothing is said of that: the focus goes to Select Synthesizer. NVDA's rule against opening a dialog is for message boxes alone (`gui/blockAction.py`), so it does not refuse either; it asks for the focus on its settings dialog (`popupSettingsDialog`, `gui/__init__.py`), which is disabled then.

**Approved** (Dickson, 2026-12-28).

### Sonification

NVDA reports a spelling error by speech alone by default ([Sonification](../nvda/sonification.md), "The inventory"), and lets an in-stream sound already playing finish when a key cancels speech.

Verbatim:

- In the default theme a spelling error is reported by speech and sound: where an error starts the sound plays and then "spelling error" is spoken; where it ends only the words "out of spelling error" are spoken. **Approved**.
- A key press that cancels speech also stops an in-stream sound already playing. **Approved** (Dickson, 2026-12-24).

### Which text attributes are fetched

NVDA fetches every attribute its settings ask for, on every read, whatever the control supports ([Document formatting reporting](../nvda/document-formatting.md), "UIA providers").

Verbatim fetches the attributes the theme's indications ask for, among those the focused control supports, learned from the control itself: an attribute a line answers "not supported" for, while its support is not yet known, is not asked again while the outpost keeps the node. Annotation types are asked of a line once, and of its stretches only when it has some. Hidden text (`IsHidden`) is never read.

**Approved**.

Where a provider gives an attribute as a type of number that Windows does not pass on, such as a single-precision or 64-bit one, `GetAttributeValues` fails for all the attributes asked. By NVDA's code nothing catches that (`BulkUIATextRangeAttributeValueFetcher`, `UIAHandler/utils.py` 259 to 266; `getTextWithFields`, `NVDAObjects/UIA/__init__.py` 1037 to 1041; `speech/speech.py` 1602), so its read of the text ends there. Verbatim says the text without its formatting. Verbatim's side was run against mockapp (`contract/facts/faults.rs`); NVDA's was read from its source, not run.

**Approved** (Dickson, 2026-12-31).

### The pause of a delayed description a character has none of

With "Delayed descriptions for characters on cursor movement" on, NVDA follows a character the caret moved to by an utterance that is a break of a second and the description, and by the break alone where the character has none, such as a comma (`getSingleCharDescription`, `speech/speech.py` 558 to 594). So speech that no key caused, such as a focus change, waits out that second. Where there is a description, such speech waits until it is said: NVDA's user guide says that other text cancels the description, but in a live run (2026-12-27) "Fine button", queued in the pause after "b", was said after "Bravo".

Verbatim says a description as NVDA does, and has neither the second utterance nor the pause for a character with none, so what comes next is said at once.

**Approved** (Dickson, 2026-12-27).

### Symbol/punctuation processing, speech dictionaries, character descriptions

NVDA processes symbols in everything it speaks, so a classic edit control's masked text of six stars is "6 star", and a line of a WPF `PasswordBox`'s circles is dropped at its default level, "circle" being a "most" level symbol ([Symbols, dictionaries, and character processing](../nvda/symbols-and-dictionaries.md); "Protected (password) fields" in [Editable text and terminals](../nvda/editable-text-and-terminals.md)).

Verbatim has no symbol processing in flowing text yet, so a protected field's masked text is spoken as its characters: six stars, and a line of circles; one circle on its own is "circle" in both (`text_box_password` and `wpf_password`).

NVDA's built-in dictionary puts a space before a digit that follows a letter (`nvda/source/builtin.dic`). Verbatim does not yet, and OneCore leaves out much of a long run of letters and digits given to it whole.

**Pending**: until symbol processing and the dictionaries are built.
