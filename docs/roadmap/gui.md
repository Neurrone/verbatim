# The GUI

The settings dialog and what every later window stands on, built before the features whose settings it shows, so that each new setting arrives with its control and is tested with it (Dickson, 2026-12-27). [Verbatim's own windows and everyday settings](own-windows.md) keeps the themes, the old product's other windows and the pages of settings that no feature reads yet.

Rules: [the GUI thread's](../../crates/verbatim-gui/src/lib.rs) ("The GUI thread's rules"), three of which are not wholly built; [the settings and their dialog](../../books/dev/src/explanation/design/settings.md) and [the parity ledger's system entries](../parity/system.md); NVDA's behaviour in [its GUI and settings](../nvda/gui-and-settings.md). Core alone holds the settings; the dialog shows them and asks. Every new settings-file key is Dickson's.

How the messages, the pages and the dialog's state work, and how a setting, a control or a page is added, is in [the settings and their dialog](../../books/dev/src/explanation/design/settings.md).

## The work

### The base

- [x] Messages between the dialog and Core whose number does not grow with the settings: a setting goes by its name and value. A setting heard at once, such as the rate, is asked for as it changes; the others go together on OK or Apply; Cancel has Core ask for the earlier values again.
- [ ] A page described as data: its controls, each with its setting, its label and its kind, one of a check box, a choice, a number, a list of check boxes, a text or a button. The dialog builds the controls from it, a synthesizer's own settings among them. Built, but for a text, which no setting of Verbatim's needs, and a button that stands by itself: the one there is goes with the name of what it changes.
- [ ] Explanations, which NVDA's dialogs do not have (Dickson, 2026-12-27): a paragraph may introduce a page or a group of settings, and a control may have a text that says what changing it does. Both are part of the page's description, an extension's page included, and both are shown on the screen as well as spoken. A control's text is its accessible description, so any screen reader says it with the control. The design settles how a paragraph is heard by someone who moves through the page with Tab. Built: a page's paragraph, which the Audio page has, and the text of a check box, a choice or a slider. Missing: a group's paragraph, and the text of a typed number, which is shown and not heard, of a check box in a list and of a name with its button.
- [ ] Ready for extensions' pages and windows (Dickson, 2026-12-27). An extension can add its own pages to Verbatim's settings dialog, so that users control it where they control everything else, and later show windows of its own. It gives a page's description and is told of answers, with no window calls; it has only the kinds of control Verbatim offers, as intended. So nothing in the description or the messages supposes that a page is Verbatim's: each page and window says whose it is, and an extension's values are kept apart from Verbatim's settings. A page in the settings dialog is part of Verbatim's own window, which no installed extension's rules or hooks change; a window made for an extension may be corrected ([the extension system](../design/extensions.md)). OK, Apply and Cancel never wait for an extension. The API itself is decided and built with [the extension host](extension-host.md). Built: each page and setting in the messages says whose it is. Missing: how an extension's description of a page reaches the GUI, and its windows.
- [x] A check that every setting of the settings file has a control or a stated reason for none, over the list that the check against NVDA uses (`SETTINGS`, `crates/verbatim-settings/src/nvda.rs`).
- [ ] The pages of the settings Verbatim has today, together with a control of every kind. Built: General, Speech, Audio and Keyboard. The settings with no control yet are in `NO_CONTROL` (`crates/verbatim-settings/src/pages.rs`), each with the work its control comes with.
- [x] Changing the synthesizer while one runs, from the Select Synthesizer dialog, with the message box when it does not start.
- [x] An error box when saving fails on the user's command.
- [x] The settings file that fails to load: kept as a backup, the defaults used, and NVDA's Configuration File Error box shown.
- [x] After a voice change the other speech controls refresh from the driver, as NVDA's (`nvda/source/gui/settingsDialogs.py:1601`).
- [ ] Protocol change 14, the GUI's rewiring: it talks to other reducers only by posted messages of plain serializable types. Built for all that the product opens. Missing: the old app's Theme and Terminal pages, which still call their hosts (`ThemeHost`, `TerminalHost`) and which nothing opens.

### NVDA's settings dialog

- [ ] `activateGeneralSettingsDialog`: Shows NVDA's general settings. `nvda/source/globalCommands.py:3475`. not applicable: no key opens one page ([parity](../parity/system.md#keys-that-open-a-window-of-the-settings)).
- [ ] `activateSynthesizerDialog`: Shows the NVDA synthesizer selection dialog. `nvda/source/globalCommands.py:3485`. not applicable: no key opens it ([parity](../parity/system.md#keys-that-open-a-window-of-the-settings)).
- [ ] `activateVoiceDialog`: Shows NVDA's speech settings. `nvda/source/globalCommands.py:3495`. not applicable: no key opens one page ([parity](../parity/system.md#keys-that-open-a-window-of-the-settings)).
- [ ] `activateAudioSettingsDialog`: Shows NVDA's audio settings. `nvda/source/globalCommands.py:3524`. not applicable: no key opens one page ([parity](../parity/system.md#keys-that-open-a-window-of-the-settings)).
- [ ] `activateKeyboardSettingsDialog`: Shows NVDA's keyboard settings. `nvda/source/globalCommands.py:3552`. not applicable: no key opens one page ([parity](../parity/system.md#keys-that-open-a-window-of-the-settings)).
- [x] `saveConfiguration`: Saves the current NVDA configuration. `nvda/source/globalCommands.py:3731`. Legacy: "Settings persistence".
- [ ] Dialog `MessageDialog` (bases: DpiScalingHelperMixinWithoutInit, ContextHelpMixin, wx.Dialog). `nvda/source/gui/message.py:390`. port: generic message box.
- [ ] Dialog `MessageDialog` (bases: gui.message.MessageDialog). `nvda/source/gui/nvdaControls.py:274`. port: generic message box.
- [ ] Dialog `_ContinueCancelDialog` (bases: MessageDialog). `nvda/source/gui/nvdaControls.py:331`. port: generic message box.
- [ ] Dialog `SettingsDialog`. `nvda/source/gui/settingsDialogs.py:117`. port: settings dialog. Built: OK, Cancel, Apply and their keys, and one window at a time. Missing: help for the focused control by F1.
- [ ] Dialog `MultiCategorySettingsDialog`. `nvda/source/gui/settingsDialogs.py:508`. port: settings dialog. Built: the list of categories and moving between them. Missing: the same help, for a category.
- [ ] Settings panel `GeneralSettingsPanel` (General). `nvda/source/gui/settingsDialogs.py:804`. port: settings panel. Built: the start and exit sounds; the page also has the logging level, which NVDA has under Privacy and Security. Its other controls come with their features.
- [ ] Settings panel `SpeechSettingsPanel` (Speech). `nvda/source/gui/settingsDialogs.py:1179`. port: settings panel. Built: the synthesizer, its own settings, delayed descriptions and the three spelling settings. Its other controls come with their features, but for "Beep for capitals", which the themes' indication of capitals covers.
- [x] Dialog `SynthesizerSelectionDialog` (Select Synthesizer). `nvda/source/gui/settingsDialogs.py:1262`. port: synthesizer switching. Legacy: "Synthesizer switching".
- [ ] Settings panel `VoiceSettingsPanel` (Voice). `nvda/source/gui/settingsDialogs.py:1654`. port: settings panel. Built on the Speech page, as in NVDA, whose entry above says what is missing.
- [ ] Settings panel `KeyboardSettingsPanel` (Keyboard). `nvda/source/gui/settingsDialogs.py:2044`. port: settings panel. Built: the layout, the Verbatim keys, the two interruptions by typing and the multiple key press timeout. Its other controls come with their features.
- [ ] Settings panel `AudioPanel` (Audio). `nvda/source/gui/settingsDialogs.py:3688`. port: settings panel. Built: the output device, the sounds' volume and whether it follows the voice, and the awake time. Missing: audio ducking, and the sound split with its modes.
- [ ] Dialog `NVDASettingsDialog` (NVDA Settings). `nvda/source/gui/settingsDialogs.py:6666`. port: settings dialog. Built: the four pages above, and the page's name in the title. Missing: the other pages, with their features, and the profile in the title, with the profiles.
- [x] Menu item `Settings...` (NVDA settings). `nvda/source/gui/__init__.py:656`. port: the Verbatim menu.
- [ ] Menu item `Preferences`. `nvda/source/gui/__init__.py:674`. port: the Verbatim menu. Missing: the submenu; Settings is on the menu itself.
- [ ] Menu item `Save configuration` (Write the current configuration to nvda.ini). `nvda/source/gui/__init__.py:834`. port: settings persistence. Missing: the item; the command is built.

## Verification

- Scenarios: a page with a control of every kind, a group's introduction and a control's explanation by the keyboard, then OK, Apply and Cancel; choosing a synthesizer, and one that does not start; NVDA's own dialog heard beside each.
- Unit tests: a page of another owner in the settings dialog beside Verbatim's, with OK, Apply and Cancel, and its owner gone or not answering; and a save that fails at each step.

## Exit

- Every setting that Verbatim reads can be changed in the dialog, or has its stated reason.
- Every item checked or ruled; each difference from NVDA's speech has its parity entry.
