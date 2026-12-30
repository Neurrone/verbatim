# Speech text processing

Symbol levels and processing, speech dictionaries, automatic language switching, Unicode normalization and speech modes.

Rules: NVDA's behaviour in [symbols and dictionaries](../nvda/symbols-and-dictionaries.md) and [speech](../nvda/speech.md); NVDA's non-English translations are never imported.

Designs: where each stage runs; dictionaries' rules as linear-time patterns; each run's language carried through the text reads, Core and speech, and spoken in its language's voice by every synthesizer.

Waiting for Dickson: which process runs symbol processing, dictionaries and language switching; the interface by which other programs ask Verbatim to speak (with the control protocol).

## The work

- [ ] Before any other work here starts: Dickson rules on each difference from NVDA still marked **Pending** in [speech-audio](../parity/speech-audio.md), shown to him with what each reader says (Dickson, 2026-12-27).

### Own work

- [ ] Automatic language switching with a setting to turn it off; terminal output switches language only where the terminal reports a language per line (decided 2026-10-07).
- [ ] Full pronunciation and symbol dictionaries and their configuration GUI.
- [ ] The built-in dictionary's letter-to-digit rule, a space wherever a digit follows a letter (`nvda/source/builtin.dic`), built with the dictionaries (Dickson, 2026-12-29). OneCore needs it: it leaves out much of a long run of letters and digits, such as a key or a hash, giving 17.7 s of audio for 100, 250 and 500 random ones alike. Check that the rule cures that, and whether eSpeak NG needs it.
- [ ] Terminal output's symbol-only lines (vim's "~" rows, box-drawing rules) follow the user's symbol level, silent at the default level as NVDA's are; at `windows_terminal_commands`'s first prompt Verbatim says "ready greater" at the "some" level, as NVDA does.
- [ ] Speech history: reviewing recent utterances, moving back and forward through them and copying one.
- [ ] Other programs can ask Verbatim to speak, to stop speaking and whether speech is in progress, as NVDA's controller interface allows (`nvdaController_speakText`, `nvdaController_cancelSpeech` and `nvdaController_isSpeaking`, `nvda/source/NVDAHelper/__init__.py:80`, 186 and 209). Not a priority, and after browse mode; its interface is a public contract, which Dickson decides with the control protocol.
- [ ] Pattern matching in dictionaries runs in linear time: only the `regex` crate, rules needing lookaround rewritten as two passes, patterns from users and extensions compiled with a size limit ([security model](../design/security-model.md), J2).
- [ ] Direction override and isolate characters in names, file names and link text are spoken (security model, S2).
- [ ] Speech copied to the clipboard from a protected field is marked to stay out of clipboard history and cloud sync (security model, L7).
- [ ] Before any text is marked with its language: a character's name is looked for in the text's own language first, then the user's, then English, and one that is nowhere is never spoken as an error text (`crates/verbatim-i18n/src/names.rs`).

### Speech options, symbols, dictionaries and languages

- [ ] **`cycleSpeechAutomaticLanguageSwitching`**: Cycles through the possible choices for automatic language switching: off, language only and language and dialect. `nvda/source/globalCommands.py:1325`.
- [ ] **`cycleSpeechSymbolLevel`**: Cycles through speech symbol levels which determine what symbols are spoken. `nvda/source/globalCommands.py:1349`.
- [ ] **`speechMode`**: Cycles between speech modes. `nvda/source/globalCommands.py:2517`.
- [ ] **`activateDefaultDictionaryDialog`**: Shows the NVDA default dictionary dialog. `nvda/source/globalCommands.py:3655`.
- [ ] **`activateVoiceDictionaryDialog`**: Shows the NVDA voice-specific dictionary dialog. `nvda/source/globalCommands.py:3664`.
- [ ] **`activateTemporaryDictionaryDialog`**: Shows the NVDA temporary dictionary dialog. `nvda/source/globalCommands.py:3673`.
- [ ] **`activateSpeechSymbolsDialog`**: Shows the NVDA symbol pronunciation dialog. `nvda/source/globalCommands.py:3682`.
- [ ] **`speech_cycleUnicodeNormalization`**: Cycle through the speech Unicode normalization states. `nvda/source/globalCommands.py:4936`.
- [ ] **`reportCaretLanguage`**: Reports the language for the text under the caret. `nvda/source/globalCommands.py:5430`.
- [ ] **Setting `speech.symbolLevel`**: default integer(default=100). `nvda/source/config/configSpec.py:38`. Legacy: partial ([speech and audio parity](../parity/speech-audio.md), "Symbol/punctuation processing, speech dictionaries, character descriptions"). Generated.
- [ ] **Setting `speech.trustVoiceLanguage`**: default boolean(default=true). `nvda/source/config/configSpec.py:39`. Generated.
- [ ] **Setting `speech.unicodeNormalization`**: default featureFlag(optionsEnum="BoolFlag", behaviorOfDefault="enabled"). `nvda/source/config/configSpec.py:40`. Generated.
- [ ] **Setting `speech.reportNormalizedForCharacterNavigation`**: default boolean(default=true). `nvda/source/config/configSpec.py:41`. Generated.
- [ ] **Setting `speech.symbolDictionaries`**: default string_list(default=list("cldr")). `nvda/source/config/configSpec.py:42`. Generated.
- [ ] **Setting `speech.speechDictionaries`**: default string_list(default=list("default", "voice")). `nvda/source/config/configSpec.py:43`. Generated.
- [ ] **Setting `speech.beepSpeechModePitch`**: default integer(default=10000,min=50,max=11025). `nvda/source/config/configSpec.py:44`. Generated.
- [ ] **Setting `speech.autoLanguageSwitching`**: default boolean(default=true). `nvda/source/config/configSpec.py:45`. Generated.
- [ ] **Setting `speech.autoDialectSwitching`**: default boolean(default=false). `nvda/source/config/configSpec.py:46`. Generated.
- [ ] **Setting `speech.reportLanguage`**: default boolean(default=false). `nvda/source/config/configSpec.py:47`. Generated.
- [ ] **Setting `speech.reportNotSupportedLanguage`**: default option("speech", "beep", "off", default="speech"). `nvda/source/config/configSpec.py:48`. Generated.
- [ ] **Setting `speech.excludedSpeechModes`**: default int_list(default=list()). `nvda/source/config/configSpec.py:50`. Generated.
- [ ] **Setting `featureFlag.speechDictsUseModernRegex`**: default featureFlag(optionsEnum="BoolFlag", behaviorOfDefault="disabled"). `nvda/source/config/configSpec.py:373`. Generated.
- [ ] **Dialog `AddSymbolDialog`** `nvda/source/gui/settingsDialogs.py:6747`.
- [ ] **Dialog `SpeechSymbolsDialog`** `nvda/source/gui/settingsDialogs.py:6772`.
- [ ] **Dialog `DictionaryEntryDialog`** `nvda/source/gui/speechDict.py:23`.
- [ ] **Dialog `DictionaryDialog`** `nvda/source/gui/speechDict.py:148`.
- [ ] **Dialog `DefaultDictionaryDialog`** `nvda/source/gui/speechDict.py:350`.
- [ ] **Dialog `VoiceDictionaryDialog`** `nvda/source/gui/speechDict.py:360`.
- [ ] **Dialog `TemporaryDictionaryDialog`** `nvda/source/gui/speechDict.py:370`.
- [ ] **Menu item "Default dictionary"**: A dialog where you can set default dictionary by adding dictionary entries to the list. `nvda/source/gui/__init__.py:780`.
- [ ] **Menu item "Voice dictionary"**: A dialog where you can set voice-specific dictionary by adding dictionary entries to the list. `nvda/source/gui/__init__.py:788`.
- [ ] **Menu item "Temporary dictionary"**: A dialog where you can set temporary dictionary by adding dictionary entries to the edit box. `nvda/source/gui/__init__.py:800`.
- [ ] **Menu item "Speech dictionaries"**: submenu. `nvda/source/gui/__init__.py:666`.
- [ ] **Menu item "Punctuation/symbol pronunciation"** `nvda/source/gui/__init__.py:668`.
- [ ] **Menu item "Edit"** `nvda/source/gui/speechDict.py:253`.
- [ ] **Menu item "Remove"** `nvda/source/gui/speechDict.py:255`.
- [ ] `review_currentSymbol`: Reports the symbol where the review cursor is positioned. Pressed twice, shows the symbol and the text used to speak it in browse mode. `nvda/source/globalCommands.py:2482`.

### NVDA's tests worth porting

- [ ] The 44 tests of `nvda/tests/unit/test_speechDictHandler.py` (each entry type's matching, exact strings) and the 8 complex-symbol tests of `nvda/tests/unit/test_characterProcessing.py`, pinning the rules the linear-time rewrite must keep.
- [ ] One comparison, then discarded: Verbatim's symbol and dictionary output against NVDA's `processSpeechSymbols` over every string spoken in the recording corpus at each symbol level, each difference fixed or given a parity entry.
- [ ] NVDA's `symbolPronunciationTests` system tests used as ideas for scenarios, never as expected speech.

## Verification

- Scenarios: cycling the symbol level and reading punctuation in text and a terminal prompt; a dictionary entry applied; a page in two languages with automatic language switching on and off.

## Exit

- Every item checked or ruled; each difference from NVDA's speech has its parity entry; the area's NVDA reference runs retired once its NVDA items are built.

## Progress

Out of scope: 0 rows.
