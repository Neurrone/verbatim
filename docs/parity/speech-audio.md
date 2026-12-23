# Speech and audio

Deliberate differences in speech, say-all, synthesizer settings and sounds.

### Say-all's empty last line

NVDA queues an empty utterance for the empty line after the text's final line break.

Verbatim leaves it out.

**Pending**: built with no recorded decision.

### Speech settings model

NVDA (`synthDriverHandler.py`; [Synth drivers](../nvda/synth-drivers.md), "Loading settings and falling back") applies the refusal fallback to the voice only and fails a synthesizer on any other refused setting; when a synthesizer fails to load it goes back to the previous one, or else tries its `defaultSynthPriorityList`, OneCore, then eSpeak, then silence (501, 548 to 572), so it always starts; it writes a corrected voice back to the configuration at once; and its default voice is one matching its or Windows' language.

Verbatim:

- skips any refused setting, logging it, and starts the synthesizer with its own value;
- when the configured synthesizer cannot start, tries the other registered synthesizers, eSpeak NG first, and does not start when none can, having no silent synthesizer;
- counts a synthesizer as unable to start when it has not started with its saved settings within a limit, where NVDA waits for as long as it takes: the synthesizers tried as Verbatim starts share 5 seconds, and the last one left has 7 of its own, so one hung synthesizer does not keep Verbatim silent; a slow one is given up too, and the other is used until Verbatim starts again (Claude, 2026-12-23);
- counts it as unable to start too when its host crashes or hangs on a saved setting, at a start and at a switch, where the previous synthesizer stays; at a start the last one left is kept instead, speaking without that setting and those after it (Claude, 2026-12-23);
- says once, when it starts with another synthesizer than the configured one, "Windows OneCore voices could not be started. Using eSpeak NG.", in the voice that did start, after the recording's announcement and before the first focus, where NVDA says nothing and only logs it (`setSynth`, 539 and 551 to 559); a configured name that no synthesizer has is said as it is written. **Approved** (Dickson, 2026-12-23);
- saves a corrected voice with the next commit of the settings dialog;
- uses the synthesizer's own default voice.

**Pending**: built with no recorded decision, but where one is given.

### Settings dialog during a synthesizer switch

NVDA's Select Synthesizer dialog's OK calls `setSynth` on the GUI thread (`SynthesizerSelectionDialog.onOk`, `gui/settingsDialogs.py` 1293 to 1313), which starts the new synthesizer and sets the configured one before it returns (`synthDriverHandler.py` 504 to 547), so the settings dialog's OK and Cancel can never be pressed while a switch is under way.

Verbatim: the switch does not block the GUI thread, since a synthesizer host can take its time limit to start, so the settings dialog can be closed meanwhile, and the switch's outcome decides what is saved: OK or Apply saves the synthesizer the switch ended with; Cancel restores the previous synthesizer's committed values when the switch fails, while a synthesizer that started keeps the values it started with.

**Pending**: chosen 2026-10-08; who chose it is not recorded.

### Sonification

NVDA reports a spelling error by speech alone by default ([Sonification](../nvda/sonification.md), "The inventory"), and lets an in-stream sound already playing finish when a key cancels speech.

Verbatim:

- In the default theme a spelling error is reported by speech and sound: where an error starts the sound plays and then "spelling error" is spoken; where it ends only the words "out of spelling error" are spoken. **Approved**.
- A key press that cancels speech also stops an in-stream sound already playing. **Pending**: built with no recorded decision.

### Which text attributes are fetched

NVDA fetches every attribute its settings ask for, on every read, whatever the control supports ([Document formatting reporting](../nvda/document-formatting.md), "UIA providers").

Verbatim fetches the attributes the theme's indications ask for, among those the focused control supports, learned from the control itself: an attribute a line answers "not supported" for, while its support is not yet known, is not asked again while the outpost keeps the node. Annotation types are asked of a line once, and of its stretches only when it has some. Hidden text (`IsHidden`) is never read.

**Approved**.

### Symbol/punctuation processing, speech dictionaries, character descriptions

NVDA processes symbols in everything it speaks, so a classic edit control's masked text of six stars is "6 star", and a line of a WPF `PasswordBox`'s circles is dropped at its default level, "circle" being a "most" level symbol ([Symbols, dictionaries, and character processing](../nvda/symbols-and-dictionaries.md); "Protected (password) fields" in [Editable text and terminals](../nvda/editable-text-and-terminals.md)).

Verbatim has no symbol processing in flowing text yet, so a protected field's masked text is spoken as its characters: six stars, and a line of circles; one circle on its own is "circle" in both (`text_box_password` and `wpf_password`).

**Pending**: until symbol processing is built.
