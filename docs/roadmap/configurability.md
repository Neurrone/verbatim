# Phase: configurability

What users set and how they control Verbatim beyond the defaults: speech options (symbol levels and processing, speech dictionaries, automatic language switching, Unicode normalization, speech modes), document formatting and navigation options and their toggles, configuration profiles and their triggers, localization, the rest of input (input help, the input gestures dialog and remapping, layered commands, Sticky Keys, missing key names, mouse and touch, input composition and IME candidates), and audio formatting with audio themes, which carry NVDA's tone and beep settings.

It depends on the skeleton and product phases (settings, the speech reducer, the speech settings ring, key intake, themes), on browse for the injection helper that composed-text echo and IME reporting need, and on the extensions phase for layers and themes declared by extensions. Audio ducking waits for UIAccess from the installation phase, as NVDA offers it only in an installed copy with UIAccess (`nvda/source/audioDucking.py:180`) (Dickson, 2026-12-03).

## Rules that apply

- [The porting guide](../porting/readme.md): how each NVDA pattern is written in Verbatim, the planned records, and the rules every port follows; read it before porting any item.
- [The state plan](../porting/state.md): the planned records this phase builds (the profiles, the settings, the press tally, the mouse's last position and the IME as told); a record the plan lacks is shaped there first.
- [The rewrite's design](../design/rewrite/design.md): ["Core"](../design/rewrite/design.md#core) (the speech reducer holds the speech settings ring and the per-profile speech values), ["What lives in Core and what in extensions"](../design/rewrite/design.md#what-lives-in-core-and-what-in-extensions), ["Verification, end to end"](../design/rewrite/design.md#verification-end-to-end), ["How the port is run"](../design/rewrite/design.md#how-the-port-is-run) and ["Profiles and the highlight"](../design/rewrite/design.md#profiles-and-the-highlight).
- [ADR 0007](../../books/dev/src/reference/adr/0007-the-rewrite.md): ["The speech reducer"](../../books/dev/src/reference/adr/0007-the-rewrite.md#the-speech-reducer), ["Where state lives"](../../books/dev/src/reference/adr/0007-the-rewrite.md#where-state-lives), ["What lives in Core and what in extensions"](../../books/dev/src/reference/adr/0007-the-rewrite.md#what-lives-in-core-and-what-in-extensions) and ["Verification"](../../books/dev/src/reference/adr/0007-the-rewrite.md#verification).
- NVDA's behaviour in prose: [speech](../nvda/speech.md), [symbols and dictionaries](../nvda/symbols-and-dictionaries.md), [configuration and profiles](../nvda/config-and-profiles.md), [document formatting](../nvda/document-formatting.md), [input](../nvda/input.md), [mouse and touch](../nvda/mouse-and-touch.md), [sonification](../nvda/sonification.md), [audio](../nvda/audio.md).
- NVDA's non-English translations are never imported; its key layouts are matched (CLAUDE.md, "NVDA provenance").

## Designs needed before building

- **Profiles.** The layering of a profile over the base settings, NVDA's triggers (application, say-all, manual), and a profile's switch applied in order with speech; the per-profile speech values live in the speech reducer (design.md, "Core"). States the speech of a switch in each sequence it changes. The profile stack is Core's fact; the settings a read needs travel in its request, never pushed to the readers. The switch is a stage of the executed focus entry in NVDA's place: the old focus's lose-focus (`nvda/source/api.py:93`), then `handleAppSwitch` (`nvda/source/api.py:183`): the switch notification (`nvda/source/appModuleHandler.py:397`), the leaving modules' lose-focus (`nvda/source/appModuleHandler.py:400`), one atomic exit and enter of triggers (`nvda/source/appModuleHandler.py:430`), the arriving modules' gain-focus (`nvda/source/appModuleHandler.py:454`); then the commit (`nvda/source/api.py:185`). Entries behind a pending focus are judged under the old stack; a focus Core stops waiting for, or refuses, leaves it unchanged. The modules compared are those of the whole old and new focus, each with its ancestors (`nvda/source/api.py:102`, `nvda/source/api.py:150`), so a focus answer can carry each ancestor's application, and Core asks again in a chained request when a stack wants details its request did not fetch. It must answer which settings a profile carries, the say-all trigger (`nvda/source/speech/sayAll.py:243`), and which stack a focus request's settings come from before the answer names the new focus's ancestors. It must not preclude: a switch that changes UI Automation's selection settings clearing the backend cache (`nvda/source/config/configSpec.py:301`); an exited process's trigger kept until the next commit (`nvda/source/api.py:102`); the hook's view of the keyboard settings written by the switch stage; profiles prepared off Core's thread. Triggers are suspended while one of Verbatim's dialogs is shown, not only while it is focused, as NVDA's are (`nvda/source/gui/__init__.py:1008`): Verbatim's GUI tells Core when a window that holds the triggers opens and when it closes, a new input to Core built with the first such window, and the GUI's ending ends the hold (Dickson, 2026-12-05). Until then the hold lasts while the focus is in Verbatim's own program.
- **Speech text processing.** Symbol levels and symbol processing in flowing text, speech dictionaries (default, voice, temporary) with rules written as zero-width lookarounds, Unicode normalization, and where each stage runs. Automatic language switching: each run's language (UI Automation's culture per format run, IAccessible2's text attributes) carried through the text reads, Core and speech, and spoken in its language's voice by every synthesizer.
- **Layers and the gesture map.** A command layer in the input decision machine, active after its prefix key until one of its commands runs or Escape is pressed, named by input help, declared by extensions as data (Dickson, 2026-11-02), with input help and the active layer carried in the hook's view; remapping that keeps the binding a module declared, so its trigger still names it, and an extension's install dialog that offers to rebind each conflicting gesture (Dickson, 2026-11-09).
- **Mouse and touch.** Point-to-node and point-to-text resolution as batch steps, where mouse moves are taken in, and NVDA's text-unit speech under the pointer.
- **Input composition.** Reading composition, reading strings and candidates, through UI Automation where it serves and through the injection helper where NVDA reads from inside the application. It decides which source echoes typed characters (`nvda/source/keyboardHandler.py:178`); whether the helper's composition tells are synchronous (`nvda/nvdaHelper/remote/ime.cpp:418`, `nvda/nvdaHelper/remote/ime.cpp:432`); a password flag on a focus tell; the composition as a focus Core owns, updated at the tell (`nvda/source/NVDAHelper/__init__.py:419`), and caret keys inside it; candidate windows (`nvda/source/eventHandler.py:506`; `nvda/source/NVDAObjects/IAccessible/mscandui.py:78`, `nvda/source/NVDAObjects/IAccessible/mscandui.py:167`, `nvda/source/NVDAObjects/IAccessible/mscandui.py:281`), which the MSAA change rule drops today; and the helper's own hooks (`nvda/nvdaHelper/remote/tsf.cpp:568`). The helper's tells, from `nvda/nvdaHelper/interfaces/nvdaControllerInternal/nvdaControllerInternal.idl`: a typed character, a composition update (starting one), a composition's end with its text, a candidate list update and close, open status, conversion mode, and an input language or layout change. Until then compositions and candidates stay silent and typed characters come only from the hook.
- **Audio themes.** A theme maps span semantics to presentation: a role becomes an earcon plus shorter speech (a slider sound and "pitch 50" in place of "Pitch rate slider 50"), formatting on text runs becomes a sound (a spelling error under the cursor), and capitals, quotes and emphasis become pitch or voice changes. Themes are data, switched at run time with no restart, and later packaged by extensions.

Decided: the settings file format for profiles, triggers, the gesture map and themes, and the new batch steps for hit testing (point-to-node, point-to-text) and a run's language, are decided when this phase starts (Dickson, 2026-12-03).

Decisions waiting for Dickson:

- Which process runs symbol processing, dictionaries and language switching, and where mouse input is taken in.
- Extension interface additions: layers, gesture declarations, themes as packages, and reading the speech history.
- The controller call reporting whether speech is in progress (the control protocol, a public contract).

## The work

### Absorbed from the roadmap

- [ ] Automatic language switching with a setting to turn it off; terminal output switches language only where the terminal reports a language per line (decided 2026-10-07).
- [ ] Full pronunciation and symbol dictionaries and their configuration GUI.
- [ ] The built-in dictionary's letter-to-digit rule, a space wherever a digit follows a letter, built with the dictionaries once checked whether eSpeak NG and OneCore still need it (Dickson, 2026-10-15).
- [ ] Terminal output's symbol-only lines (vim's "~" rows, box-drawing rules) follow the user's symbol level, silent at the default level as NVDA's are (Dickson, 2026-10-08); at `windows_terminal_commands`'s first prompt Verbatim says "ready greater" at the "some" level, as NVDA does (Dickson, 2026-10-21).
- [ ] Speech history: reviewing recent utterances, moving back and forward through them and copying one (Dickson, 2026-11-02).
- [ ] A controller call reporting whether speech is in progress.
- [ ] Layered commands (Dickson, 2026-11-02).
- [ ] Input help mode, and the gesture remapping GUI with the install dialog's rebinding of conflicting gestures (Dickson, 2026-11-09).
- [ ] Sticky Keys.
- [ ] Key names Verbatim lacks: F13 to F24, media keys, numpad digits with Num Lock on, and punctuation other than period and plus.
- [ ] Typed-character echo of composed text from the injection helper, as NVDA speaks a composition's inserted and committed text and suppresses character messages after a composition ends (`nvda/nvdaHelper/remote/ime.cpp:496`, `nvda/nvdaHelper/remote/tsf.cpp:490`) (Windows' text-service keyboards outside Chinese, Japanese and Korean: Vietnamese Telex and VNI, the Indic Phonetic keyboards); until then Verbatim stays silent while such a keyboard is active rather than echoing raw keys (decided 2026-10-08).
- [x] Configuration profiles' stack in Core: the user's chosen profile, say-all's trigger and each program's on the focus line, read through at each setting's read (`crates/verbatim-core-rewrite/src/machinery/settings.rs`, `stack` and `get`).
- [ ] Configuration profiles' management: creating, renaming and deleting them, choosing their triggers, and suspending the triggers, with the dialogs and commands below.
- [ ] Localized UI shipped in at least two languages.
- [ ] Generated tests for loading and applying settings over arbitrary files and values: no panic, and every value used, clamped or refused with a warning (Dickson, 2026-11-05).
- [ ] An earcon theme beside the default theme, which matches NVDA's defaults plus Verbatim's own cues and the error sound for a spelling error (decided 2026-10-07).
- [ ] Themes switched at run time with no restart, and themes as packages from extensions.
- [ ] Pattern matching in dictionaries runs in linear time: only the `regex` crate, rules needing lookaround rewritten as two passes, patterns from users and extensions compiled with a size limit ([security model](../design/security-model.md), J2).
- [ ] Direction override and isolate characters in names, file names and link text are spoken (security model, S2).
- [ ] Speech copied to the clipboard from a protected field is marked to stay out of clipboard history and cloud sync (security model, L7).

NVDA's behaviours follow, by area. Document formatting settings map onto the theme's indications where one exists (D12); a setting with no indication is ported as a setting.

### Speech options, symbols, dictionaries and languages

- [ ] **`cycleSpeechAutomaticLanguageSwitching`**: Cycles through the possible choices for automatic language switching: off, language only and language and dialect. `nvda/source/globalCommands.py:1325`. Core: speech option, a Core setting. Verbatim: not yet.
- [ ] **`cycleSpeechSymbolLevel` (NVDA+p)**: Cycles through speech symbol levels which determine what symbols are spoken. `nvda/source/globalCommands.py:1349`. Core: speech option, a Core setting. Verbatim: not yet.
- [ ] **`speechMode` (NVDA+s, br(albatross):attribute2+attribute4)**: Cycles between speech modes. `nvda/source/globalCommands.py:2517`. Core: speech option, a Core setting. Verbatim: not yet.
- [ ] **`activateDefaultDictionaryDialog`**: Shows the NVDA default dictionary dialog. `nvda/source/globalCommands.py:3655`. Port: opens a configurability dialog. Verbatim: not yet.
- [ ] **`activateVoiceDictionaryDialog`**: Shows the NVDA voice-specific dictionary dialog. `nvda/source/globalCommands.py:3664`. Port: opens a configurability dialog. Verbatim: not yet.
- [ ] **`activateTemporaryDictionaryDialog`**: Shows the NVDA temporary dictionary dialog. `nvda/source/globalCommands.py:3673`. Port: opens a configurability dialog. Verbatim: not yet.
- [ ] **`activateSpeechSymbolsDialog`**: Shows the NVDA symbol pronunciation dialog. `nvda/source/globalCommands.py:3682`. Port: opens a configurability dialog. Verbatim: not yet.
- [ ] **`speech_cycleUnicodeNormalization`**: Cycle through the speech Unicode normalization states. `nvda/source/globalCommands.py:4936`. Core: speech option, a Core setting. Verbatim: not yet.
- [ ] **`reportCaretLanguage`**: Reports the language for the text under the caret. `nvda/source/globalCommands.py:5430`. Core: speech option, a Core setting. Verbatim: not yet.
- [ ] **Setting `speech.symbolLevel`**: default integer(default=100). `nvda/source/config/configSpec.py:38`. Port: speech option. Verbatim: today's product: partial ([speech and audio parity](../parity/speech-audio.md), "Symbol/punctuation processing, speech dictionaries, character descriptions").
- [ ] **Setting `speech.trustVoiceLanguage`**: default boolean(default=true). `nvda/source/config/configSpec.py:39`. Port: speech option. Verbatim: not yet.
- [ ] **Setting `speech.unicodeNormalization`**: default featureFlag(optionsEnum="BoolFlag", behaviorOfDefault="enabled"). `nvda/source/config/configSpec.py:40`. Port: speech option. Verbatim: not yet.
- [ ] **Setting `speech.reportNormalizedForCharacterNavigation`**: default boolean(default=true). `nvda/source/config/configSpec.py:41`. Port: speech option. Verbatim: not yet.
- [ ] **Setting `speech.symbolDictionaries`**: default string_list(default=list("cldr")). `nvda/source/config/configSpec.py:42`. Port: speech option. Verbatim: not yet.
- [ ] **Setting `speech.speechDictionaries`**: default string_list(default=list("default", "voice")). `nvda/source/config/configSpec.py:43`. Port: speech option. Verbatim: not yet.
- [ ] **Setting `speech.beepSpeechModePitch`**: default integer(default=10000,min=50,max=11025). `nvda/source/config/configSpec.py:44`. Port: speech option. Verbatim: not yet.
- [ ] **Setting `speech.autoLanguageSwitching`**: default boolean(default=true). `nvda/source/config/configSpec.py:45`. Port: speech option. Verbatim: not yet.
- [ ] **Setting `speech.autoDialectSwitching`**: default boolean(default=false). `nvda/source/config/configSpec.py:46`. Port: speech option. Verbatim: not yet.
- [ ] **Setting `speech.reportLanguage`**: default boolean(default=false). `nvda/source/config/configSpec.py:47`. Port: speech option. Verbatim: not yet.
- [ ] **Setting `speech.reportNotSupportedLanguage`**: default option("speech", "beep", "off", default="speech"). `nvda/source/config/configSpec.py:48`. Port: speech option. Verbatim: not yet.
- [ ] **Setting `speech.excludedSpeechModes`**: default int_list(default=list()). `nvda/source/config/configSpec.py:50`. Port: speech option. Verbatim: not yet.
- [ ] **Setting `featureFlag.speechDictsUseModernRegex`**: default featureFlag(optionsEnum="BoolFlag", behaviorOfDefault="disabled"). `nvda/source/config/configSpec.py:373`. Port: speech dictionaries. Verbatim: not yet.
- [ ] **Dialog `AddSymbolDialog`** `nvda/source/gui/settingsDialogs.py:6747`. Port: symbol pronunciation. Verbatim: not yet.
- [ ] **Dialog `SpeechSymbolsDialog`** `nvda/source/gui/settingsDialogs.py:6772`. Port: symbol pronunciation. Verbatim: not yet.
- [ ] **Dialog `DictionaryEntryDialog`** `nvda/source/gui/speechDict.py:23`. Port: speech dictionaries. Verbatim: not yet.
- [ ] **Dialog `DictionaryDialog`** `nvda/source/gui/speechDict.py:148`. Port: speech dictionaries. Verbatim: not yet.
- [ ] **Dialog `DefaultDictionaryDialog`** `nvda/source/gui/speechDict.py:350`. Port: speech dictionaries. Verbatim: not yet.
- [ ] **Dialog `VoiceDictionaryDialog`** `nvda/source/gui/speechDict.py:360`. Port: speech dictionaries. Verbatim: not yet.
- [ ] **Dialog `TemporaryDictionaryDialog`** `nvda/source/gui/speechDict.py:370`. Port: speech dictionaries. Verbatim: not yet.
- [ ] **Menu item "Default dictionary"**: A dialog where you can set default dictionary by adding dictionary entries to the list. `nvda/source/gui/__init__.py:780`. Port: speech dictionaries. Verbatim: not yet.
- [ ] **Menu item "Voice dictionary"**: A dialog where you can set voice-specific dictionary by adding dictionary entries to the list. `nvda/source/gui/__init__.py:788`. Port: speech dictionaries. Verbatim: not yet.
- [ ] **Menu item "Temporary dictionary"**: A dialog where you can set temporary dictionary by adding dictionary entries to the edit box. `nvda/source/gui/__init__.py:800`. Port: speech dictionaries. Verbatim: not yet.
- [ ] **Menu item "Speech dictionaries"**: submenu. `nvda/source/gui/__init__.py:666`. Port: speech dictionaries. Verbatim: not yet.
- [ ] **Menu item "Punctuation/symbol pronunciation"** `nvda/source/gui/__init__.py:668`. Port: symbol pronunciation. Verbatim: not yet.
- [ ] **Menu item "Edit"** `nvda/source/gui/speechDict.py:253`. Port: speech dictionaries. Verbatim: not yet.
- [ ] **Menu item "Remove"** `nvda/source/gui/speechDict.py:255`. Port: speech dictionaries. Verbatim: not yet.

### Document formatting and navigation

- [ ] **`toggleReportFontName`**: Toggles on and off the reporting of font changes. `nvda/source/globalCommands.py:688`. Core: document formatting toggle, a Core setting. Verbatim: not yet.
- [ ] **`toggleReportFontSize`**: Toggles on and off the reporting of font size changes. `nvda/source/globalCommands.py:704`. Core: document formatting toggle, a Core setting. Verbatim: not yet.
- [ ] **`toggleReportFontAttributes`**: Cycles font attribute reporting between speech, braille, speech and braille, and off. `nvda/source/globalCommands.py:722`. Core: document formatting toggle, a Core setting. Verbatim: not yet.
- [ ] **`toggleReportSuperscriptsAndSubscripts`**: Toggles on and off the reporting of superscripts and subscripts. `nvda/source/globalCommands.py:746`. Core: document formatting toggle, a Core setting. Verbatim: not yet.
- [ ] **`toggleReportRevisions`**: Toggles on and off the reporting of revisions. `nvda/source/globalCommands.py:764`. Core: document formatting toggle, a Core setting. Verbatim: not yet.
- [ ] **`toggleReportEmphasis`**: Toggles on and off the reporting of emphasis. `nvda/source/globalCommands.py:780`. Core: document formatting toggle, a Core setting. Verbatim: not yet.
- [ ] **`toggleReportHighlightedText`**: Toggles on and off the reporting of highlighted text. `nvda/source/globalCommands.py:796`. Core: document formatting toggle, a Core setting. Verbatim: not yet.
- [ ] **`toggleReportColor`**: Toggles on and off the reporting of colors. `nvda/source/globalCommands.py:812`. Core: document formatting toggle, a Core setting. Verbatim: not yet.
- [ ] **`toggleReportAlignment`**: Toggles on and off the reporting of text alignment. `nvda/source/globalCommands.py:828`. Core: document formatting toggle, a Core setting. Verbatim: not yet.
- [ ] **`toggleReportStyle`**: Toggles on and off the reporting of style changes. `nvda/source/globalCommands.py:844`. Core: document formatting toggle, a Core setting. Verbatim: not yet.
- [ ] **`toggleReportSpellingErrors`**: Cycles through options for how to report spelling or grammar errors. `nvda/source/globalCommands.py:860`. Core: document formatting toggle, a Core setting. Verbatim: not yet.
- [ ] **`toggleReportPage`**: Toggles on and off the reporting of pages. `nvda/source/globalCommands.py:951`. Core: document formatting toggle, a Core setting. Verbatim: not yet.
- [ ] **`toggleReportLineNumber`**: Toggles on and off the reporting of line numbers. `nvda/source/globalCommands.py:967`. Core: document formatting toggle, a Core setting. Verbatim: not yet.
- [ ] **`toggleReportLineIndentation`**: Cycles through line indentation settings. `nvda/source/globalCommands.py:983`. Core: document formatting toggle, a Core setting. Verbatim: not yet.
- [ ] **`toggleignoreBlankLinesForReportLineIndentation`**: Toggles on and off the ignoring of blank lines for line indentation reporting. `nvda/source/globalCommands.py:999`. Core: document formatting toggle, a Core setting. Verbatim: not yet.
- [ ] **`toggleReportParagraphIndentation`**: Toggles on and off the reporting of paragraph indentation. `nvda/source/globalCommands.py:1016`. Core: document formatting toggle, a Core setting. Verbatim: not yet.
- [ ] **`toggleReportLineSpacing`**: Toggles on and off the reporting of line spacing. `nvda/source/globalCommands.py:1032`. Core: document formatting toggle, a Core setting. Verbatim: not yet.
- [ ] **`toggleReportTables`**: Toggles on and off the reporting of tables. `nvda/source/globalCommands.py:1048`. Core: document formatting toggle, a Core setting. Verbatim: not yet.
- [ ] **`toggleReportTableHeaders`**: Cycle through the possible modes to report table row and column headers. `nvda/source/globalCommands.py:1064`. Core: document formatting toggle, a Core setting. Verbatim: not yet.
- [ ] **`toggleReportTableCellCoords`**: Toggles on and off the reporting of table cell coordinates. `nvda/source/globalCommands.py:1078`. Core: document formatting toggle, a Core setting. Verbatim: not yet.
- [ ] **`toggleReportCellBorders`**: Cycles through the cell border reporting settings. `nvda/source/globalCommands.py:1094`. Core: document formatting toggle, a Core setting. Verbatim: not yet.
- [ ] **`toggleReportLinks`**: Toggles on and off the reporting of links. `nvda/source/globalCommands.py:1108`. Core: document formatting toggle, a Core setting. Verbatim: not yet.
- [ ] **`toggleReportLinkType`**: Toggles on and off the reporting of link type. `nvda/source/globalCommands.py:1124`. Core: document formatting toggle, a Core setting. Verbatim: not yet.
- [ ] **`toggleReportGraphics`**: Toggles on and off the reporting of graphics. `nvda/source/globalCommands.py:1144`. Core: document formatting toggle, a Core setting. Verbatim: not yet.
- [ ] **`toggleReportComments`**: Toggles on and off the reporting of comments. `nvda/source/globalCommands.py:1160`. Core: document formatting toggle, a Core setting. Verbatim: not yet.
- [ ] **`toggleReportLists`**: Toggles on and off the reporting of lists. `nvda/source/globalCommands.py:1176`. Core: document formatting toggle, a Core setting. Verbatim: not yet.
- [ ] **`toggleReportHeadings`**: Toggles on and off the reporting of headings. `nvda/source/globalCommands.py:1192`. Core: document formatting toggle, a Core setting. Verbatim: not yet.
- [ ] **`toggleReportGroupings`**: Toggles on and off the reporting of groupings. `nvda/source/globalCommands.py:1208`. Core: document formatting toggle, a Core setting. Verbatim: not yet.
- [ ] **`toggleReportBlockQuotes`**: Toggles on and off the reporting of block quotes. `nvda/source/globalCommands.py:1224`. Core: document formatting toggle, a Core setting. Verbatim: not yet.
- [ ] **`toggleReportLandmarks`**: Toggles on and off the reporting of landmarks. `nvda/source/globalCommands.py:1240`. Core: document formatting toggle, a Core setting. Verbatim: not yet.
- [ ] **`toggleReportArticles`**: Toggles on and off the reporting of articles. `nvda/source/globalCommands.py:1256`. Core: document formatting toggle, a Core setting. Verbatim: not yet.
- [ ] **`toggleReportFrames`**: Toggles on and off the reporting of frames. `nvda/source/globalCommands.py:1272`. Core: document formatting toggle, a Core setting. Verbatim: not yet.
- [ ] **`toggleReportClickable`**: Toggles on and off reporting if clickable. `nvda/source/globalCommands.py:1288`. Core: document formatting toggle, a Core setting. Verbatim: not yet.
- [ ] **`toggleReportFigures`**: Toggles on and off the reporting of figures and captions. `nvda/source/globalCommands.py:1304`. Core: document formatting toggle, a Core setting. Verbatim: not yet.
- [ ] **`reportFormattingAtReview`**: Reports formatting info for the current review cursor position. `nvda/source/globalCommands.py:2773`. Core: formatting report; borderline, decided later. Verbatim: not yet.
- [ ] **`reportFormatting` (NVDA+shift+f, br(papenmeier_serial):reportf)**: Reports formatting info for the current review cursor position. `nvda/source/globalCommands.py:2794`. Core: formatting report; borderline, decided later. Verbatim: not yet.
- [ ] **`reportFormattingAtCaret`**: Reports formatting info for the text under the caret. `nvda/source/globalCommands.py:2807`. Core: formatting report; borderline, decided later. Verbatim: not yet.
- [ ] **`reportOrShowFormattingAtCaret` (NVDA+f)**: Reports formatting info for the text under the caret. `nvda/source/globalCommands.py:2828`. Core: formatting report; borderline, decided later. Verbatim: not yet.
- [ ] **`activateDocumentFormattingDialog` (NVDA+control+d)**: Shows NVDA's document formatting settings. `nvda/source/globalCommands.py:3610`. Port: opens a configurability dialog. Verbatim: not yet.
- [ ] **`toggleReportCLDR`**: Toggles on and off the reporting of CLDR characters, such as emojis. `nvda/source/globalCommands.py:4915`. Core: speech option, a Core setting. Verbatim: not yet.
- [ ] **`cycleParagraphStyle`**: Cycles through paragraph navigation styles. `nvda/source/globalCommands.py:5402`. Core: speech option, a Core setting. Verbatim: not yet.
- [ ] **Setting `documentFormatting.detectFormatAfterCursor`**: default boolean(default=false). `nvda/source/config/configSpec.py:241`. Port: document formatting option (test-coverage: Document formatting). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentFormatting.reportFontName`**: default boolean(default=false). `nvda/source/config/configSpec.py:242`. Port: document formatting option (test-coverage: Document formatting). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentFormatting.reportFontSize`**: default boolean(default=false). `nvda/source/config/configSpec.py:243`. Port: document formatting option (test-coverage: Document formatting). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentFormatting.fontAttributeReporting`**: default integer(0, 3, default=0). `nvda/source/config/configSpec.py:245`. Port: document formatting option (test-coverage: Document formatting). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentFormatting.reportRevisions`**: default boolean(default=true). `nvda/source/config/configSpec.py:246`. Port: document formatting option (test-coverage: Document formatting). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentFormatting.reportEmphasis`**: default boolean(default=false). `nvda/source/config/configSpec.py:247`. Port: document formatting option (test-coverage: Document formatting). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentFormatting.reportHighlight`**: default boolean(default=true). `nvda/source/config/configSpec.py:248`. Port: document formatting option (test-coverage: Document formatting). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentFormatting.reportSuperscriptsAndSubscripts`**: default boolean(default=false). `nvda/source/config/configSpec.py:249`. Port: document formatting option (test-coverage: Document formatting). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentFormatting.reportColor`**: default boolean(default=False). `nvda/source/config/configSpec.py:250`. Port: document formatting option (test-coverage: Document formatting). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentFormatting.reportTransparentColor`**: default boolean(default=False). `nvda/source/config/configSpec.py:251`. Port: document formatting option (test-coverage: Document formatting). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentFormatting.reportAlignment`**: default boolean(default=false). `nvda/source/config/configSpec.py:252`. Port: document formatting option (test-coverage: Document formatting). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentFormatting.reportLineSpacing`**: default boolean(default=false). `nvda/source/config/configSpec.py:253`. Port: document formatting option (test-coverage: Document formatting). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentFormatting.reportStyle`**: default boolean(default=false). `nvda/source/config/configSpec.py:254`. Port: document formatting option (test-coverage: Document formatting). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentFormatting.reportSpellingErrors2`**: default integer(min=0, max=7, default=1). `nvda/source/config/configSpec.py:257`. Port: document formatting option (test-coverage: Document formatting). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentFormatting.reportPage`**: default boolean(default=true). `nvda/source/config/configSpec.py:258`. Port: document formatting option (test-coverage: Document formatting). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentFormatting.reportLineNumber`**: default boolean(default=False). `nvda/source/config/configSpec.py:259`. Port: document formatting option (test-coverage: Document formatting). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentFormatting.reportLineIndentation`**: default integer(0, 3, default=0). `nvda/source/config/configSpec.py:261`. Port: document formatting option (test-coverage: Document formatting). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentFormatting.ignoreBlankLinesForRLI`**: default boolean(default=False). `nvda/source/config/configSpec.py:262`. Port: document formatting option (test-coverage: Document formatting). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentFormatting.indentToneDuration`**: default integer(min=10, max=2000, default=40). `nvda/source/config/configSpec.py:264`. Covered: audio themes' sounds (test-coverage: Themes and sounds). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentFormatting.reportParagraphIndentation`**: default boolean(default=False). `nvda/source/config/configSpec.py:265`. Port: document formatting option (test-coverage: Document formatting). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentFormatting.reportTables`**: default boolean(default=true). `nvda/source/config/configSpec.py:266`. Port: document formatting option (test-coverage: Document formatting). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentFormatting.includeLayoutTables`**: default boolean(default=False). `nvda/source/config/configSpec.py:267`. Port: document formatting option (test-coverage: Document formatting). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentFormatting.reportTableHeaders`**: default integer(0, 3, default=1). `nvda/source/config/configSpec.py:269`. Port: document formatting option (test-coverage: Document formatting). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentFormatting.reportTableCellCoords`**: default boolean(default=True). `nvda/source/config/configSpec.py:270`. Port: document formatting option (test-coverage: Document formatting). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentFormatting.reportCellBorders`**: default integer(0, 2, default=0). `nvda/source/config/configSpec.py:272`. Port: document formatting option (test-coverage: Document formatting). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentFormatting.reportLinks`**: default boolean(default=true). `nvda/source/config/configSpec.py:273`. Port: document formatting option (test-coverage: Document formatting). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentFormatting.reportLinkType`**: default boolean(default=true). `nvda/source/config/configSpec.py:274`. Port: document formatting option (test-coverage: Document formatting). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentFormatting.reportGraphics`**: default boolean(default=True). `nvda/source/config/configSpec.py:275`. Port: document formatting option (test-coverage: Document formatting). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentFormatting.reportComments`**: default boolean(default=true). `nvda/source/config/configSpec.py:276`. Port: document formatting option (test-coverage: Document formatting). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentFormatting.reportBookmarks`**: default boolean(default=true). `nvda/source/config/configSpec.py:277`. Port: document formatting option (test-coverage: Document formatting). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentFormatting.reportLists`**: default boolean(default=true). `nvda/source/config/configSpec.py:278`. Port: document formatting option (test-coverage: Document formatting). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentFormatting.reportHeadings`**: default boolean(default=true). `nvda/source/config/configSpec.py:279`. Port: document formatting option (test-coverage: Document formatting). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentFormatting.reportBlockQuotes`**: default boolean(default=true). `nvda/source/config/configSpec.py:280`. Port: document formatting option (test-coverage: Document formatting). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentFormatting.reportGroupings`**: default boolean(default=true). `nvda/source/config/configSpec.py:281`. Port: document formatting option (test-coverage: Document formatting). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentFormatting.reportLandmarks`**: default boolean(default=true). `nvda/source/config/configSpec.py:282`. Port: document formatting option (test-coverage: Document formatting). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentFormatting.reportArticles`**: default boolean(default=false). `nvda/source/config/configSpec.py:283`. Port: document formatting option (test-coverage: Document formatting). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentFormatting.reportFrames`**: default boolean(default=true). `nvda/source/config/configSpec.py:284`. Port: document formatting option (test-coverage: Document formatting). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentFormatting.reportFigures`**: default boolean(default=true). `nvda/source/config/configSpec.py:285`. Port: document formatting option (test-coverage: Document formatting). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentFormatting.reportClickable`**: default boolean(default=true). `nvda/source/config/configSpec.py:286`. Port: document formatting option (test-coverage: Document formatting). Verbatim: today's product: a theme indication where one exists.
- [ ] **Setting `documentNavigation.initWordSegForUnusedLang`**: default boolean(default=false). `nvda/source/config/configSpec.py:290`. Port: document navigation option. Verbatim: not yet.
- [ ] **Setting `documentNavigation.paragraphStyle`**: default featureFlag(optionsEnum="ParagraphNavigationFlag", behaviorOfDefault="application"). `nvda/source/config/configSpec.py:292`. Port: document navigation option. Verbatim: not yet.
- [ ] **Settings panel `DocumentFormattingPanel`**: the "Document Formatting" category of the settings dialog. `nvda/source/gui/settingsDialogs.py:3235`. Port: settings panel. Verbatim: not yet.
- [ ] **Settings panel `DocumentNavigationPanel`**: the "Document Navigation" category of the settings dialog. `nvda/source/gui/settingsDialogs.py:3638`. Port: settings panel. Verbatim: not yet.

### Profiles and configuration management

- [ ] **`reportActiveConfigurationProfile`**: Reports the name of the current NVDA configuration profile. `nvda/source/globalCommands.py:3710`. Core: profiles. Verbatim: not yet.
- [ ] **`revertConfiguration` (NVDA+control+r, br(brltty):prefload)**: Pressing once reverts the current configuration to the most recently saved state. `nvda/source/globalCommands.py:3743`. Core: profiles. Verbatim: not yet.
- [ ] **`activateConfigProfilesDialog` (NVDA+control+p)**: Shows the NVDA Configuration Profiles dialog. `nvda/source/globalCommands.py:4793`. Port: opens a configurability dialog. Verbatim: not yet.
- [ ] **`toggleConfigProfileTriggers`**: Toggles disabling of all configuration profile triggers. `nvda/source/globalCommands.py:4804`. Core: profiles. Verbatim: not yet.
- [ ] **Dialog `FactoryResetUndoDialog`** `nvda/source/gui/configManagement.py:22`. Port: factory reset. Verbatim: not yet.
- [ ] **Dialog `ProfilesDialog`** `nvda/source/gui/configProfiles.py:16`. Port: profiles. Verbatim: not yet.
- [ ] **Dialog `TriggersDialog`** `nvda/source/gui/configProfiles.py:391`. Port: profiles. Verbatim: not yet.
- [ ] **Dialog `NewProfileDialog`** `nvda/source/gui/configProfiles.py:483`. Port: profiles. Verbatim: not yet.
- [ ] **Dialog `RenameProfileDialog`** `nvda/source/gui/configProfiles.py:649`. Port: profiles. Verbatim: not yet.
- [ ] **Menu item "Configuration profiles"** `nvda/source/gui/__init__.py:813`. Port: profiles and configuration reset. Verbatim: not yet.
- [ ] **Menu item "Revert to saved configuration"**: Reset all settings to saved state. `nvda/source/gui/__init__.py:815`. Port: profiles and configuration reset. Verbatim: not yet.
- [ ] **Menu item "Reset configuration to factory defaults"**: Reset all settings to default state. `nvda/source/gui/__init__.py:823`. Port: profiles and configuration reset. Verbatim: not yet.
- [ ] **Menu item "New"** `nvda/source/gui/configProfiles.py:184`. Port: profiles and configuration reset. Verbatim: not yet.
- [ ] **Menu item "Triggers"** `nvda/source/gui/configProfiles.py:186`. Port: profiles and configuration reset. Verbatim: not yet.
- [ ] **Menu item "Rename"** `nvda/source/gui/configProfiles.py:199`. Port: profiles and configuration reset. Verbatim: not yet.
- [ ] **Menu item "Delete"** `nvda/source/gui/configProfiles.py:201`. Port: profiles and configuration reset. Verbatim: not yet.

### Localization

- [ ] **Setting `general.language`**: default string(default="Windows"). `nvda/source/config/configSpec.py:24`. Port: localization. Verbatim: today's product: a requested UI and speech language in `settings.toml` (`verbatim-config`).
- [ ] **Dialog `LanguageRestartDialog`** `nvda/source/gui/settingsDialogs.py:1140`. Port: localization. Verbatim: not yet.
- [ ] **Keyboard layout bindings of `fi` for keys NVDA leaves unbound**: kb(laptop):NVDA+[, kb(laptop):NVDA+], kb(laptop):NVDA+control+[, kb(laptop):NVDA+control+], kb(laptop):shift+NVDA+[, kb(laptop):shift+NVDA+], kb:NVDA+shift+=.  `nvda/source/locale/fi/gestures.ini:4`. Port: fi keyboard layout for unbound keys; key layouts are matched. Verbatim: not yet.
- [ ] **Keyboard layout bindings of `fr` for keys NVDA leaves unbound**: kb(laptop):nvda+[, kb(laptop):nvda+control+[, kb(laptop):shift+NVDA+[, kb(laptop):nvda+], kb(laptop):nvda+control+], kb(laptop):shift+NVDA+], kb(laptop):nvda+shift+., kb(laptop):nvda+., kb(laptop):nvda+control+., kb(laptop):nvda+control+shift+.  `nvda/source/locale/fr/gestures.ini:2`. Port: fr keyboard layout for unbound keys; key layouts are matched. Verbatim: not yet.
- [ ] **Keyboard layout bindings of `zh_CN` for keys NVDA leaves unbound**: '+nvda.  `nvda/source/locale/zh_CN/gestures.ini:7`. Port: zh_CN keyboard layout emulating kb:applications; key layouts are matched. Verbatim: not yet.

### Input help and gestures

- [ ] **`toggleInputHelp` (NVDA+1, br(braillenote):space+d2+d3+d6, br(braillenote):read+1, br(brltty):learn)**: Turns input help on or off. `nvda/source/globalCommands.py:266`. Core: intercepts every gesture before its script, what add-ons build on. Verbatim: not yet.
- [ ] **`activateInputGesturesDialog`**: Shows the NVDA input gestures dialog. `nvda/source/globalCommands.py:3691`. Port: opens a configurability dialog. Verbatim: not yet.
- [ ] **Dialog `InputGesturesDialog`** `nvda/source/gui/inputGestures.py:593`. Port: input gestures, the rest of input. Verbatim: not yet.
- [ ] **Menu item "Input gestures"** `nvda/source/gui/__init__.py:671`. Port: input gestures. Verbatim: not yet.
- [ ] **Menu item "Add"** `nvda/source/gui/inputGestures.py:684`. Port: input gestures. Verbatim: not yet.
- [ ] **Menu item "Change"** `nvda/source/gui/inputGestures.py:688`. Port: input gestures. Verbatim: not yet.
- [ ] **Menu item "Remove"** `nvda/source/gui/inputGestures.py:692`. Port: input gestures. Verbatim: not yet.

### Mouse

- [ ] **`leftMouseClick` (numpadDivide, kb(laptop):NVDA+[)**: Clicks the left mouse button once at the current mouse position. `nvda/source/globalCommands.py:333`. Core: mouse, the rest of input; borderline, decided later. Keyboard layouts that rebind it: `an`, `ar`, `bg`, `bs`, `ca`, `cs`, `da`, `de`, `es`, `es_CO`, `fa`, `fi`, `fr`, `gl`, `hr`, `hu`, `it`, `pt_PT`, `ru`, `sk`, `sl`, `sr`, `tr`, `uk` (`nvda/source/locale/an/gestures.ini` and the others). Verbatim: not yet.
- [ ] **`rightMouseClick` (numpadMultiply, kb(laptop):NVDA+])**: Clicks the right mouse button once at the current mouse position. `nvda/source/globalCommands.py:345`. Core: mouse, the rest of input; borderline, decided later. Keyboard layouts that rebind it: `an`, `ar`, `bg`, `bs`, `ca`, `cs`, `da`, `de`, `es`, `es_CO`, `fa`, `fi`, `fr`, `gl`, `hr`, `hu`, `it`, `pt_PT`, `ru`, `sk`, `sl`, `sr`, `tr`, `uk` (`nvda/source/locale/an/gestures.ini` and the others). Verbatim: not yet.
- [ ] **`toggleLeftMouseButton` (shift+numpadDivide, kb(laptop):NVDA+control+[)**: Locks or unlocks the left mouse button. `nvda/source/globalCommands.py:357`. Core: mouse, the rest of input; borderline, decided later. Keyboard layouts that rebind it: `an`, `ar`, `bg`, `bs`, `ca`, `cs`, `da`, `de`, `es`, `es_CO`, `fa`, `fi`, `fr`, `gl`, `hr`, `hu`, `it`, `pt_PT`, `ru`, `sk`, `sl`, `sr`, `tr`, `uk` (`nvda/source/locale/an/gestures.ini` and the others). Verbatim: not yet.
- [ ] **`toggleRightMouseButton` (shift+numpadMultiply, kb(laptop):NVDA+control+])**: Locks or unlocks the right mouse button. `nvda/source/globalCommands.py:369`. Core: mouse, the rest of input; borderline, decided later. Keyboard layouts that rebind it: `an`, `ar`, `bg`, `bs`, `ca`, `cs`, `da`, `de`, `es`, `es_CO`, `fa`, `fi`, `fr`, `gl`, `hr`, `hu`, `it`, `pt_PT`, `ru`, `sk`, `sl`, `sr`, `tr`, `uk` (`nvda/source/locale/an/gestures.ini` and the others). Verbatim: not yet.
- [ ] **`mouseScrollUp`**: Scroll up at the mouse position. `nvda/source/globalCommands.py:382`. Core: mouse, the rest of input; borderline, decided later. Verbatim: not yet.
- [ ] **`mouseScrollDown`**: Scroll down at the mouse position. `nvda/source/globalCommands.py:392`. Core: mouse, the rest of input; borderline, decided later. Verbatim: not yet.
- [ ] **`mouseScrollLeft`**: Scroll left at the mouse position. `nvda/source/globalCommands.py:402`. Core: mouse, the rest of input; borderline, decided later. Verbatim: not yet.
- [ ] **`mouseScrollRight`**: Scroll right at the mouse position. `nvda/source/globalCommands.py:412`. Core: mouse, the rest of input; borderline, decided later. Verbatim: not yet.
- [ ] **`moveMouseToNavigatorObject` (NVDA+numpadDivide, kb(laptop):NVDA+shift+m, br(albatross):home1+home2)**: Moves the mouse pointer to the current navigator object. `nvda/source/globalCommands.py:1385`. Core: mouse, moves Core's navigator or tracking. Verbatim: not yet.
- [ ] **`moveNavigatorObjectToMouse` (NVDA+numpadMultiply, kb(laptop):NVDA+shift+n, br(albatross):end1+end2)**: Sets the navigator object to the current object under the mouse pointer and speaks it. `nvda/source/globalCommands.py:1432`. Core: mouse, moves Core's navigator or tracking. Verbatim: not yet.
- [ ] **`toggleMouseTracking` (NVDA+m)**: Toggles the reporting of information as the mouse moves. `nvda/source/globalCommands.py:3150`. Core: mouse, moves Core's navigator or tracking. Verbatim: not yet.
- [ ] **`toggleMouseTextResolution`**: Toggles how much text will be spoken when the mouse moves. `nvda/source/globalCommands.py:3183`. Core: mouse, moves Core's navigator or tracking. Verbatim: not yet.
- [ ] **`activateMouseSettingsDialog` (NVDA+control+m)**: Shows NVDA's mouse settings. `nvda/source/globalCommands.py:3562`. Port: opens a configurability dialog. Verbatim: not yet.
- [ ] **`event_mouseMove` on `NVDAObject`**: the mouse moved over it. `nvda/source/NVDAObjects/__init__.py:1269`. Core: mouse tracking, the rest of input. Verbatim: not yet. The object under the mouse (`docs/design/traversal.md` (planned), site 8; `nvda/source/mouseHandler.py:215` to 237) is the hit test's, climbed by parent while it is transparent to the mouse, an overlay class fact of role and class.
- [ ] **Setting `mouse.enableMouseTracking`**: default boolean(default=True) #must be true for any of the other settings to work. `nvda/source/config/configSpec.py:154`. Port: mouse, the rest of input. Verbatim: not yet.
- [ ] **Setting `mouse.mouseTextUnit`**: default string(default="paragraph"). `nvda/source/config/configSpec.py:155`. Port: mouse, the rest of input. Verbatim: not yet.
- [ ] **Setting `mouse.reportObjectRoleOnMouseEnter`**: default boolean(default=False). `nvda/source/config/configSpec.py:156`. Port: mouse, the rest of input. Verbatim: not yet.
- [ ] **Setting `mouse.reportMouseShapeChanges`**: default boolean(default=false). `nvda/source/config/configSpec.py:164`. Port: mouse, the rest of input. Verbatim: not yet.
- [ ] **Setting `mouse.ignoreInjectedMouseInput`**: default boolean(default=false). `nvda/source/config/configSpec.py:165`. Port: mouse, the rest of input. Verbatim: not yet.
- [ ] **Setting `reviewCursor.followMouse`**: default boolean(default=False). `nvda/source/config/configSpec.py:298`. Port: mouse, the rest of input. Verbatim: not yet.
- [ ] **Settings panel `MouseSettingsPanel`**: the "Mouse" category of the settings dialog. `nvda/source/gui/settingsDialogs.py:2216`. Port: settings panel. Verbatim: not yet.

### Touch

- [ ] **`toggleTouchSupport` (NVDA+control+alt+t)**: Toggles the support of touch interaction. `nvda/source/globalCommands.py:4683`. Core: touch, the rest of input. Verbatim: not yet.
- [ ] **`touch_changeMode` (ts:3finger_tap)**: Cycles between available touch modes. `nvda/source/globalCommands.py:4706`. Core: touch, the rest of input. Verbatim: not yet.
- [ ] **`touch_newExplore` (ts:tap, ts:hoverDown)**: Reports the object and content directly under your finger. `nvda/source/globalCommands.py:4721`. Core: touch, the rest of input. Verbatim: not yet. The explorer (`docs/design/traversal.md` (planned), site 8; `nvda/source/screenExplorer.py:24` to 39) climbs from the hit test while transparent to the mouse, reads the result's `presentationType` and role, and may step back to the last skipped child.
- [ ] **`touch_explore` (ts:hover)**: Reports the new object or content under your finger if different to where your finger was last. `nvda/source/globalCommands.py:4732`. Core: touch, the rest of input. Verbatim: not yet.
- [ ] **`touch_hoverUp` (ts:hoverUp)** `nvda/source/globalCommands.py:4739`. Core: touch, the rest of input. Verbatim: not yet.
- [ ] **`touch_rightClick` (ts:tapAndHold)**: Clicks the right mouse button at the current touch position. `nvda/source/globalCommands.py:4759`. Core: touch, the rest of input. Verbatim: not yet.
- [ ] **Setting `touch.enabled`**: default boolean(default=true). `nvda/source/config/configSpec.py:233`. Port: touch, the rest of input. Verbatim: not yet.
- [ ] **Setting `touch.touchTyping`**: default boolean(default=False). `nvda/source/config/configSpec.py:234`. Port: touch, the rest of input. Verbatim: not yet.
- [ ] **Setting `touch.edgeGestures`**: default boolean(default=False). `nvda/source/config/configSpec.py:235`. Port: touch, the rest of input. Verbatim: not yet.
- [ ] **Settings panel `TouchInteractionPanel`**: the "Touch Interaction" category of the settings dialog. `nvda/source/gui/settingsDialogs.py:4236`. Port: settings panel. Verbatim: not yet.

### Input composition and IME candidates

- [ ] **`activateInputCompositionDialog`**: Shows NVDA's input composition settings. `nvda/source/globalCommands.py:3580`. Port: opens a configurability dialog. Verbatim: not yet.
- [ ] **`event_stateChange` on `MSCandUI_candidateListItem`**: a state changed. `nvda/source/NVDAObjects/IAccessible/mscandui.py:78`. Core: IME candidates, the rest of input. Verbatim: not yet.
- [ ] **`nextItem` (`MSCandUI21_candidateMenuItem`) (downArrow)** `nvda/source/NVDAObjects/IAccessible/mscandui.py:115`. Core: IME candidates, the rest of input. Verbatim: not yet.
- [ ] **`previousItem` (`MSCandUI21_candidateMenuItem`) (upArrow)** `nvda/source/NVDAObjects/IAccessible/mscandui.py:121`. Core: IME candidates, the rest of input. Verbatim: not yet.
- [ ] **`changePage` (`MSCandUI21_candidateMenuItem`) (pageDown, pageUp, leftArrow, rightArrow)** `nvda/source/NVDAObjects/IAccessible/mscandui.py:127`. Core: IME candidates, the rest of input. Verbatim: not yet.
- [ ] **`activate` (`MSCandUI21_candidateMenuItem`) (space, enter)** `nvda/source/NVDAObjects/IAccessible/mscandui.py:141`. Core: IME candidates, the rest of input. Verbatim: not yet.
- [ ] **`event_show` on `MSCandUI21`**: it was shown. `nvda/source/NVDAObjects/IAccessible/mscandui.py:167`. Core: IME candidates, the rest of input. Verbatim: not yet. It reads the simple first child; for a list, its first child then `next` to the selected item; for a menu button, the first child's next's next (`docs/design/traversal.md` (planned), site 19; `nvda/source/NVDAObjects/IAccessible/mscandui.py:167` to 183).
- [ ] **`event_show` on `MSCandUIWindow`**: it was shown. `nvda/source/NVDAObjects/IAccessible/mscandui.py:232`. Core: IME candidates, the rest of input. Verbatim: not yet.
- [ ] **`event_stateChange` on `ModernCandidateUICandidateItem`**: a state changed. `nvda/source/NVDAObjects/IAccessible/mscandui.py:281`. Core: IME candidates, the rest of input. Verbatim: not yet.
- [ ] **`CandidateItem` in `behaviors`**: a kind of NVDAObject. `nvda/source/NVDAObjects/behaviors.py:636`. Core: IME candidates, the rest of input. Verbatim: not yet. The visible candidates (`docs/design/traversal.md` (planned), site 19; `nvda/source/NVDAObjects/behaviors.py:688` to 711) are read sideways by `previous` then `next` from the item while each is a numbered candidate item and not invisible, reading class, states and name, in document order.
- [ ] **`BaseCandidateItem` in `mscandui`**: a kind of CandidateItemBehavior, IAccessible. `nvda/source/NVDAObjects/IAccessible/mscandui.py:37`. Core: IME candidates, the rest of input. Verbatim: not yet.
- [ ] **`MSCandUI_candidateListItem` in `mscandui`**: a kind of BaseCandidateItem. `nvda/source/NVDAObjects/IAccessible/mscandui.py:72`. Core: IME candidates, the rest of input. Verbatim: not yet.
- [ ] **`MSCandUI21_candidateMenuItem` in `mscandui`**: a kind of BaseCandidateItem. `nvda/source/NVDAObjects/IAccessible/mscandui.py:83`. Core: IME candidates, the rest of input. Verbatim: not yet.
- [ ] **`MSCandUI21` in `mscandui`**: a kind of IAccessible. `nvda/source/NVDAObjects/IAccessible/mscandui.py:163`. Core: IME candidates, the rest of input. Verbatim: not yet.
- [ ] **`MSCandUIWindow_candidateListItem` in `mscandui`**: a kind of MSCandUI_candidateListItem. `nvda/source/NVDAObjects/IAccessible/mscandui.py:194`. Core: IME candidates, the rest of input. Verbatim: not yet.
- [ ] **`MSCandUIWindow` in `mscandui`**: a kind of IAccessible. `nvda/source/NVDAObjects/IAccessible/mscandui.py:222`. Core: IME candidates, the rest of input. Verbatim: not yet.
- [ ] **`ModernCandidateUICandidateItem` in `mscandui`**: a kind of BaseCandidateItem. `nvda/source/NVDAObjects/IAccessible/mscandui.py:240`. Core: IME candidates, the rest of input. Verbatim: not yet.
- [ ] **`InputCompositionTextInfo` in `inputComposition`**: a kind of OffsetsTextInfo. `nvda/source/NVDAObjects/inputComposition.py:37`. Core: input composition, the rest of input. Verbatim: not yet.
- [ ] **`InputComposition` in `inputComposition`**: a kind of EditableTextWithAutoSelectDetection, Window. `nvda/source/NVDAObjects/inputComposition.py:55`. Core: input composition, the rest of input. Verbatim: not yet.
- [ ] **`CandidateList` in `inputComposition`**: a kind of Window. `nvda/source/NVDAObjects/inputComposition.py:129`. Core: input composition, the rest of input. Verbatim: not yet.
- [ ] **`CandidateItem` in `inputComposition`**: a kind of CandidateItemBehavior, Window. `nvda/source/NVDAObjects/inputComposition.py:148`. Core: input composition, the rest of input. Verbatim: not yet.
- [ ] **Setting `inputComposition.autoReportAllCandidates`**: default boolean(default=True). `nvda/source/config/configSpec.py:329`. Port: input composition, the rest of input. Verbatim: not yet.
- [ ] **Setting `inputComposition.announceSelectedCandidate`**: default boolean(default=True). `nvda/source/config/configSpec.py:330`. Port: input composition, the rest of input. Verbatim: not yet.
- [ ] **Setting `inputComposition.alwaysIncludeShortCharacterDescriptionInCandidateName`**: default boolean(default=True). `nvda/source/config/configSpec.py:331`. Port: input composition, the rest of input. Verbatim: not yet.
- [ ] **Setting `inputComposition.reportReadingStringChanges`**: default boolean(default=True). `nvda/source/config/configSpec.py:332`. Port: input composition, the rest of input. Verbatim: not yet.
- [ ] **Setting `inputComposition.reportCompositionStringChanges`**: default boolean(default=True). `nvda/source/config/configSpec.py:333`. Port: input composition, the rest of input. Verbatim: not yet.
- [ ] **Settings panel `InputCompositionPanel`**: the "Input Composition" category of the settings dialog. `nvda/source/gui/settingsDialogs.py:2341`. Port: settings panel. Verbatim: not yet.

### Audio and general options

- [ ] **`cycleAudioDuckingMode` (NVDA+shift+d)**: Cycles through audio ducking modes which determine when NVDA lowers the volume of other sounds. `nvda/source/globalCommands.py:242`. Core: audio option toggle, a Core setting; built once UIAccess is in place (Dickson, 2026-12-03). Verbatim: not yet.
- [ ] **Setting `general.preventDisplayTurningOff`**: default boolean(default=true). `nvda/source/config/configSpec.py:31`. Port: general option. Verbatim: the pre-rewrite app keeps the display on during say-all; the rewrite keeps that behaviour and adds the setting (Dickson, 2026-12-07).
- [ ] **Setting `audio.audioDuckingMode`**: default integer(default=0). `nvda/source/config/configSpec.py:64`. Port: audio option; built once UIAccess is in place (Dickson, 2026-12-03). Verbatim: not yet.

## Verification

- Scenarios, each run live with NVDA for the reference speech and with Verbatim, which records its run: cycling the symbol level and reading punctuation in text and in a terminal prompt; a speech dictionary entry applied; a page in two languages read with automatic language switching on and off; a profile triggered by an application and by say-all, and a manual profile; input help naming commands and a layer; a remapped gesture; each document formatting toggle reported; mouse tracking over a list and over text; an IME candidate list (Microsoft Pinyin or Japanese IME) and a composed Vietnamese Telex word; the earcon theme's slider earcon and spelling-error sound.
- Generated tests over settings files and values, as absorbed above.
- The real-API matrix cells this phase fills: UI Automation's culture per text range and IAccessible2's language attribute; point-to-element and point-to-text by UI Automation and MSAA; the IME's composition and candidate reads.
- Live applications: Notepad and a browser for languages and formatting, the Windows IMEs for composition, and Settings for touch where a touch screen or touch injection is on the runner.

## Exit

Every item above checked or ruled; the earcon theme ships beside the default theme, whose output is unchanged; Verbatim ships in at least two languages. Each area's NVDA reference runs are retired once all NVDA functionality in it is implemented.

## Progress

Parity: 0 of 206 NVDA items in scope done.

Delayed character descriptions, its command and the word segmentation standard are in `product`'s settings package (Dickson, 2026-10-08). Absorbed roadmap items: 0 of 19.

Out of scope: 0 rows.
