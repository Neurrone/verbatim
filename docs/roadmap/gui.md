# The GUI

The settings dialog and what every later window stands on, built before the features whose settings it shows, so that each new setting arrives with its control and is tested with it (Dickson, 2026-12-27). [Verbatim's own windows and everyday settings](own-windows.md) keeps the themes, the old product's other windows and the pages of settings that no feature reads yet.

Rules: [the GUI thread's](../../crates/verbatim-gui/src/lib.rs) ("The GUI thread's rules"), two of which are not wholly built; [the settings and their dialog](../../books/dev/src/explanation/design/settings.md) and [the parity ledger's system entries](../parity/system.md); NVDA's behaviour in [its GUI and settings](../nvda/gui-and-settings.md). Core alone holds the settings; the dialog shows them and asks. Every new settings-file key is Dickson's.

How the messages, the pages and the dialog's state work, and how a setting, a control or a page is added, is in [the settings and their dialog](../../books/dev/src/explanation/design/settings.md).

## The work

### The base

- [x] Messages between the dialog and Core whose number does not grow with the settings: a setting goes by its name and value. A setting heard at once, such as the rate, is asked for as it changes; the others go together on OK or Apply; Cancel has Core ask for the earlier values again.
- [x] A page described as data: its controls, each with its setting, its label and its kind, one of a check box, a choice, a number, a list of check boxes, a text or a button. The dialog builds the controls from it, a synthesizer's own settings among them. A text and a button that stands by itself, which no setting of Verbatim's needs, come with [the extension host](extension-host.md): the one button there is goes with the name of what it changes.
- [ ] Explanations, which NVDA's dialogs do not have (Dickson, 2026-12-27): a paragraph may introduce a page or a group of settings, and a control may have a text that says what changing it does. Both are part of the page's description, an extension's page included, and both are shown on the screen as well as spoken. A control's text is its accessible description, so any screen reader says it with the control. The design settles how a paragraph is heard by someone who moves through the page with Tab. Built: a page's paragraph, which the Audio page has, and the text of a check box, a choice or a slider. Missing: a group's paragraph, and the text of a typed number, which is shown and not heard, of a check box in a list and of a name with its button.
  - The texts to add, in these words and no others (Dickson, 2026-12-28):
    - Speech page, its paragraph: "Changes to the voice settings are heard at once, and Cancel undoes them. Each synthesizer keeps its own settings."
    - Inflection: "How much the voice rises and falls as it speaks."
    - Delayed descriptions, whose label becomes "Delayed phonetic descriptions when moving by character (all synthesizers)", an approved difference from NVDA's: "Says the letter's phonetic description after one second, such as Bravo for b."
    - Capital pitch change: "How much higher the voice says a capital letter. A negative number makes it lower, and 0 leaves it unchanged."
    - Use spelling functionality: "Lets the synthesizer say a single letter as a letter, not as a word, such as the letter a. Turn this off only if letters sound wrong."
    - Audio page, its paragraph in place of today's: "The output device where Verbatim plays audio. Use the Speech page to configure speech volume."
    - Volume of sounds follows voice volume: "Sounds use the synthesizer's volume instead of the volume below."
    - Time to keep the audio device awake: "Raise this if the first words are cut off after silence, common with Bluetooth headphones. A longer time may use more battery. Use 0 to disable."
    - Verbatim keys: "Hold one of the checked keys with other keys to give Verbatim commands. At least one must be checked."
    - Speech interrupt for typed characters: "Typing stops speech, and pressing Shift alone pauses it. When this is off, neither affects speech."
    - Multiple key press timeout: "How quickly you must press a key again for it to count as a double press. Raise this if your double presses are missed."
    - The texts of the logging level, the keyboard layout and sharing the Verbatim key stay as they are. No other control has one.
- [ ] "Skip audio effects" on the Audio page, a check box beyond NVDA, off by default, saved as `skip_audio_effects` of `[audio]` (Dickson, 2026-12-28): all of Verbatim's audio, speech and sounds, is played without the effects Windows or the driver adds (`AUDCLNT_STREAMOPTIONS_RAW`). Its text: "Stops effects like an equaliser from applying to Verbatim's audio. May reduce latency on some devices." It is hidden while the chosen device does not support it, which Windows tells (`System.Devices.AudioDevice.RawProcessingSupported`), and comes and goes as another device is chosen on the page. The value is kept while it is hidden, and has no effect on such a device. It is done once built, with no listening test.
- [x] Ready for extensions' pages and windows (Dickson, 2026-12-27). An extension can add its own pages to Verbatim's settings dialog, so that users control it where they control everything else, and later show windows of its own. It gives a page's description and is told of answers, with no window calls; it has only the kinds of control Verbatim offers, as intended. So nothing in the description or the messages supposes that a page is Verbatim's: each page and window says whose it is, and an extension's values are kept apart from Verbatim's settings. A page in the settings dialog is part of Verbatim's own window, which no installed extension's rules or hooks change; a window made for an extension may be corrected ([the extension system](../design/extensions.md)). OK, Apply and Cancel never wait for an extension. The API itself is decided and built with [the extension host](extension-host.md). Built: each page and setting in the messages says whose it is. How an extension's description of a page reaches the GUI, and its windows, are that phase's.
- [x] A check that every setting of the settings file has a control, a stated reason for none or the mark of one that nothing reads, over the list that the check against NVDA uses (`settings`, `crates/deterministic/verbatim-settings/src/nvda.rs`).
- [x] The pages of the settings Verbatim has today, together with a control of every kind. Built: General, Speech, Audio and Keyboard. The settings that are read and have no control yet are in `NO_CONTROL` (`crates/deterministic/verbatim-settings/src/pages.rs`), each with the work its control comes with; those that nothing reads are marked in their rows.
- [x] Changing the synthesizer while one runs, from the Select Synthesizer dialog, with the message box when it does not start.
- [x] An error box when saving fails on the user's command.
- [x] The settings file that fails to load: kept as a backup, the defaults used, and NVDA's Configuration File Error box shown.
- [x] After a voice change the other speech controls refresh from the driver, as NVDA's (`nvda/source/gui/settingsDialogs.py:1601`).
- [x] Protocol change 14, the GUI's rewiring: it talks to other reducers only by posted messages of plain serializable types.
- [ ] A menu item is one row of a table; today one is written in seven places.
- [x] `verbatim-windows-calls` does not depend on `verbatim-settings`. An edit of a setting made cargo check 42 of Verbatim's crates again by that dependency, and 18 without it. So what Core tells the GUI is an act of Core's (`ShellAct::Gui`), not a recorded call.
- [x] The hidden frame's window property, which nothing read, is gone.
- [ ] Verbatim's dialogs open in the centre of the screen, as NVDA's do (`CentreOnScreen`, `nvda/source/gui/settingsDialogs.py` 280, and again at 562 once the size is set). Ours call wxWidgets' `Centre()` (`crates/verbatim-gui/cpp/gui.cpp`), which goes by the parent window; the parent is the hidden frame, for which NVDA centres on the screen too (`nvda/source/gui/message.py` 987 to 991). Whoever builds it compares each dialog's place and size on the screen with NVDA's.
- [ ] The settings dialog's first and least size, and the space around controls, follow the display's scaling, as NVDA's do (`scaleSize`, `nvda/source/gui/settingsDialogs.py` 559 and 560). They are fixed pixels today, 880 by 620 and 520 by 360 (`crates/verbatim-gui/cpp/gui.cpp`), so at 200 per cent the dialog opens at half its size. The rest is done: Core's manifest asks for per-monitor scaling, and the sizes that use `FromDIP` follow it.
- [ ] The dialogs, the menu and the message boxes follow the system's dark mode, beyond NVDA (Dickson, 2026-12-28), also when it changes while one is open, and a contrast theme still wins over it. wxWidgets 3.3 has a dark mode for Windows (`wxApp::SetAppearance`); which controls it leaves light, and whether it changes what a screen reader reads of them, is looked for first.

### NVDA's settings dialog

- [x] `activateGeneralSettingsDialog`: Shows NVDA's general settings. `nvda/source/globalCommands.py:3475`. not applicable: no key opens one page ([parity](../parity/system.md#keys-that-open-a-window-of-the-settings)).
- [x] `activateSynthesizerDialog`: Shows the NVDA synthesizer selection dialog. `nvda/source/globalCommands.py:3485`. not applicable: no key opens it ([parity](../parity/system.md#keys-that-open-a-window-of-the-settings)).
- [x] `activateVoiceDialog`: Shows NVDA's speech settings. `nvda/source/globalCommands.py:3495`. not applicable: no key opens one page ([parity](../parity/system.md#keys-that-open-a-window-of-the-settings)).
- [x] `activateAudioSettingsDialog`: Shows NVDA's audio settings. `nvda/source/globalCommands.py:3524`. not applicable: no key opens one page ([parity](../parity/system.md#keys-that-open-a-window-of-the-settings)).
- [x] `activateKeyboardSettingsDialog`: Shows NVDA's keyboard settings. `nvda/source/globalCommands.py:3552`. not applicable: no key opens one page ([parity](../parity/system.md#keys-that-open-a-window-of-the-settings)).
- [x] `saveConfiguration`: Saves the current NVDA configuration. `nvda/source/globalCommands.py:3731`. Legacy: "Settings persistence".
- [x] Dialog `SettingsDialog`. `nvda/source/gui/settingsDialogs.py:117`. port: settings dialog. Built: OK, Cancel, Apply and their keys, and one window at a time. Help by F1 is [its own phase](help.md)'s.
- [x] Dialog `MultiCategorySettingsDialog`. `nvda/source/gui/settingsDialogs.py:508`. port: settings dialog. Built: the list of categories and moving between them. Help for a category is [the help phase](help.md)'s.
- [x] Settings panel `GeneralSettingsPanel` (General). `nvda/source/gui/settingsDialogs.py:804`. port: settings panel. Built: the start and exit sounds; the page also has the logging level, which NVDA has under Privacy and Security. Its other controls come with their features.
- [x] Settings panel `SpeechSettingsPanel` (Speech). `nvda/source/gui/settingsDialogs.py:1179`. port: settings panel. Built: the synthesizer, its own settings, delayed descriptions and the three spelling settings. Its other controls come with their features, but for "Beep for capitals", which the themes' indication of capitals covers.
- [x] Dialog `SynthesizerSelectionDialog` (Select Synthesizer). `nvda/source/gui/settingsDialogs.py:1262`. port: synthesizer switching. Legacy: "Synthesizer switching".
- [x] Settings panel `VoiceSettingsPanel` (Voice). `nvda/source/gui/settingsDialogs.py:1654`. port: settings panel. Built on the Speech page, as in NVDA.
- [x] Settings panel `KeyboardSettingsPanel` (Keyboard). `nvda/source/gui/settingsDialogs.py:2044`. port: settings panel. Built: the layout, the Verbatim keys, the two interruptions by typing and the multiple key press timeout. Its other controls come with their features.
- [x] Settings panel `AudioPanel` (Audio). `nvda/source/gui/settingsDialogs.py:3688`. port: settings panel. Built: the output device, the sounds' volume and whether it follows the voice, and the awake time. Audio ducking comes with [the audio themes](audio-themes.md), the sound split and its modes with [positional sound](positional-sound.md).
- [x] Dialog `NVDASettingsDialog` (NVDA Settings). `nvda/source/gui/settingsDialogs.py:6666`. port: settings dialog. Built: the four pages above, and the page's name in the title. The other pages come with their features, and the profile in the title with [the profiles](profiles.md).
- [x] Menu item `Settings...` (NVDA settings). `nvda/source/gui/__init__.py:656`. port: the Verbatim menu.
- [ ] Menu item `Preferences`. `nvda/source/gui/__init__.py:674`. port: the Verbatim menu. Missing: the submenu; Settings is on the menu itself.
- [ ] Menu item `Save configuration` (Write the current configuration to nvda.ini). `nvda/source/gui/__init__.py:834`. port: settings persistence. Missing: the item; the command is built.

## Verification

- Scenarios: a page with a control of every kind, a group's introduction and a control's explanation by the keyboard, then OK, Apply and Cancel; choosing a synthesizer, and one that does not start; NVDA's own dialog heard beside each.
- Unit tests: a page of another owner in the settings dialog beside Verbatim's, with OK, Apply and Cancel, and its owner gone or not answering; and a save that fails at each step.

## Exit

- Every setting that Verbatim reads can be changed in the dialog, or has its stated reason.
- Every item checked or ruled; each difference from NVDA's speech has its parity entry.
