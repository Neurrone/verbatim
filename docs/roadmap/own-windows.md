# Verbatim's own windows and everyday settings

The menu, the settings dialogs and exit, over the saved settings; the settings everyday use needs; and Verbatim's own features.

Rules: [the settings design](../design/settings-owner.md) and [the parity ledger's system entries](../parity/system.md); NVDA's behaviour in [its GUI and settings](../nvda/gui-and-settings.md). Every existing feature is kept unless Dickson authorizes its removal; every new settings-file key is his.

## The work

- [ ] Before any other work here starts: Dickson rules on each difference from NVDA still marked **Pending** in [system](../parity/system.md), but for those on configuration profiles, which wait for [their phase](profiles.md), shown to him with what each reader says (Dickson, 2026-12-27).

### NVDA's menu, settings and exit

- [ ] `quit`: Quits NVDA!. `nvda/source/globalCommands.py:2620`. Legacy: "Starting and exiting".
- [ ] `restart`: Restarts NVDA!. `nvda/source/globalCommands.py:2627`.
- [ ] `showGui`: Shows the NVDA menu. `nvda/source/globalCommands.py:2636`. Legacy: "Show menu".
- [ ] `activateGeneralSettingsDialog`: Shows NVDA's general settings. `nvda/source/globalCommands.py:3475`. port: opens a settings panel. Legacy: "Settings dialog keys".
- [ ] `activateSynthesizerDialog`: Shows the NVDA synthesizer selection dialog. `nvda/source/globalCommands.py:3485`. port: opens a settings panel. Legacy: "Synthesizer switching".
- [ ] `activateVoiceDialog`: Shows NVDA's speech settings. `nvda/source/globalCommands.py:3495`. port: opens a settings panel. Legacy: "Settings dialog keys".
- [ ] `activateAudioSettingsDialog`: Shows NVDA's audio settings. `nvda/source/globalCommands.py:3524`. port: opens a settings panel.
- [ ] `activateKeyboardSettingsDialog`: Shows NVDA's keyboard settings. `nvda/source/globalCommands.py:3552`. port: opens a settings panel.
- [ ] `activateReviewCursorDialog`: Shows NVDA's review cursor settings. `nvda/source/globalCommands.py:3571`. port: opens a settings panel.
- [ ] `activateObjectPresentationDialog`: Shows NVDA's object presentation settings. `nvda/source/globalCommands.py:3590`. port: opens a settings panel.
- [ ] `activateAdvancedSettings`: Shows NVDA's Advanced settings. `nvda/source/globalCommands.py:3646`. port: opens a settings panel.
- [ ] `saveConfiguration`: Saves the current NVDA configuration. `nvda/source/globalCommands.py:3731`. Legacy: "Settings persistence".
- [ ] Setting `.schemaVersion`, `integer(min=0, default={latestSchemaVersion})`. `nvda/source/config/configSpec.py:22`. covered: Verbatim's settings file has its own format (Dickson's contract). Generated.
- [ ] Setting `general.saveConfigurationOnExit`, `boolean(default=True)`. `nvda/source/config/configSpec.py:25`. port: general setting. Generated.
- [ ] Setting `general.askToExit`, `boolean(default=true)`. `nvda/source/config/configSpec.py:26`. port: general setting. Generated.
- [ ] Setting `general.playStartAndExitSounds`, `boolean(default=true)`. `nvda/source/config/configSpec.py:27`. port: general setting. Legacy: "Starting and exiting". Generated.
- [ ] Dialog `MainFrame` (bases: wx.Frame). `nvda/source/gui/__init__.py:142`. port: the Verbatim menu.
- [ ] Dialog `ExitDialog` (bases: wx.Dialog). `nvda/source/gui/exit.py:61`. port: exit.
- [ ] Dialog `MessageDialog` (bases: DpiScalingHelperMixinWithoutInit, ContextHelpMixin, wx.Dialog). `nvda/source/gui/message.py:390`. port: generic message box.
- [ ] Dialog `DPIScaledDialog` (bases: wx.Dialog, DpiScalingHelperMixin). `nvda/source/gui/nvdaControls.py:258`. not applicable: wxPython helper; Verbatim's GUI toolkit has its own scaling.
- [ ] Dialog `MessageDialog` (bases: gui.message.MessageDialog). `nvda/source/gui/nvdaControls.py:274`. port: generic message box.
- [ ] Dialog `_ContinueCancelDialog` (bases: MessageDialog). `nvda/source/gui/nvdaControls.py:331`. port: generic message box.
- [ ] Dialog `SettingsDialog`. `nvda/source/gui/settingsDialogs.py:117`. port: settings dialog.
- [ ] Dialog `MultiCategorySettingsDialog`. `nvda/source/gui/settingsDialogs.py:508`. port: settings dialog.
- [ ] Settings panel `GeneralSettingsPanel` (General). `nvda/source/gui/settingsDialogs.py:804`. port: settings panel.
- [ ] Settings panel `SpeechSettingsPanel` (Speech). `nvda/source/gui/settingsDialogs.py:1179`. port: settings panel.
- [ ] Dialog `SynthesizerSelectionDialog` (Select Synthesizer). `nvda/source/gui/settingsDialogs.py:1262`. port: synthesizer switching. Legacy: "Synthesizer switching".
- [ ] Settings panel `VoiceSettingsPanel` (Voice). `nvda/source/gui/settingsDialogs.py:1654`. port: settings panel.
- [ ] Settings panel `KeyboardSettingsPanel` (Keyboard). `nvda/source/gui/settingsDialogs.py:2044`. port: settings panel.
- [ ] Settings panel `ReviewCursorPanel` (Review Cursor). `nvda/source/gui/settingsDialogs.py:2303`. port: settings panel.
- [ ] Settings panel `ObjectPresentationPanel` (Object Presentation). `nvda/source/gui/settingsDialogs.py:2438`. port: settings panel.
- [ ] Settings panel `AudioPanel` (Audio). `nvda/source/gui/settingsDialogs.py:3688`. port: settings panel.
- [ ] Settings panel `AdvancedPanel` (Advanced). `nvda/source/gui/settingsDialogs.py:4969`. port: settings panel.
- [ ] Dialog `NVDASettingsDialog` (NVDA Settings). `nvda/source/gui/settingsDialogs.py:6666`. port: settings dialog.
- [ ] Menu item `Settings...` (NVDA settings). `nvda/source/gui/__init__.py:656`. port: the Verbatim menu.
- [ ] Menu item `Preferences`. `nvda/source/gui/__init__.py:674`. port: the Verbatim menu.
- [ ] Menu item `Tools`. `nvda/source/gui/__init__.py:728`. port: the Verbatim menu.
- [ ] Menu item `Exit` (Exit NVDA). `nvda/source/gui/__init__.py:743`. port: the Verbatim menu.
- [ ] Menu item `Save configuration` (Write the current configuration to nvda.ini). `nvda/source/gui/__init__.py:834`. port: settings persistence.

### Not applicable: NVDA's own windows

- [ ] Class `NvdaDialog`: NVDA's own dialogs. `nvda/source/appModules/nvda.py:30`. not applicable: NVDA's own windows; Verbatim's GUI is its own.
- [ ] Class `NvdaDialogEmptyDescription`: NVDA's own dialogs. `nvda/source/appModules/nvda.py:44`. not applicable: NVDA's own windows; Verbatim's GUI is its own.
- [ ] Class `AppModule`: NVDA's own application module. `nvda/source/appModules/nvda.py:167`. not applicable: NVDA's own windows; Verbatim's GUI is its own.
- [ ] `AppModule.event_appModule_loseFocus`: the application lost focus. `nvda/source/appModules/nvda.py:181`. not applicable: NVDA's own windows; Verbatim's GUI is its own.
- [ ] `AppModule.event_NVDAObject_init`: adjusts objects as they are created. `nvda/source/appModules/nvda.py:198`. not applicable: NVDA's own windows; Verbatim's GUI is its own.
- [ ] `AppModule.event_gainFocus`: speaks the newly focused object. `nvda/source/appModules/nvda.py:204`. not applicable: NVDA's own windows; Verbatim's GUI is its own. Legacy: "Focus announcement".
- [ ] `AppModule.event_foreground`: speaks the new foreground window. `nvda/source/appModules/nvda.py:212`. not applicable: NVDA's own windows; Verbatim's GUI is its own. Legacy: "Focus ancestry and window on switching".
- [ ] `AppModule.event_nameChange`: speaks a changed name. `nvda/source/appModules/nvda.py:219`. not applicable: NVDA's own windows; Verbatim's GUI is its own. Legacy: "Focus announcement".
- [ ] Overlay choice `NvdaDialog` in `nvda`. `nvda/source/appModules/nvda.py:247`. not applicable: NVDA's own windows; Verbatim's GUI is its own.
- [ ] Overlay choice `NvdaDialogEmptyDescription` in `nvda`. `nvda/source/appModules/nvda.py:247`. not applicable: NVDA's own windows; Verbatim's GUI is its own.
- [ ] Application module `nvda`. `nvda/source/appModules/nvda.py:1`. not applicable: NVDA's own windows; Verbatim's GUI is its own.

### Verbatim's own features

Features today's product has that NVDA lacks, rebuilt with their current speech.

- [ ] Audio themes and theme management (import, export, removal), with the capital and suggestion sounds NVDA gives by setting.
- [ ] The settings file that fails to load: kept as a backup, the defaults used, and NVDA's Configuration File Error box shown.

### Settings everyday use needs

- [ ] The settings package: the settings for behaviour Verbatim has (OneCore's pause after punctuation, the audio output device, sounds' volume following the voice, handling keys from other applications, the multiple key press timeout, the review cursor following focus, reporting tooltips, reporting notifications, the word segmentation standard, cancelling speech for expired focus events, trimming leading silence); dialog controls for the settings that exist only in `settings.toml`; and one small feature, the spelling-error sound while typing. The review cursor follows focus and the caret by default, each with NVDA's setting to turn it off. Each NVDA setting for a feature not yet built lands with that feature's phase. The word segmentation standard is as [text](text.md)'s setting says under Dickson's ruling on words ([Text and documents](../parity/text.md), "Text is segmented by Unicode's rules"): `verbatim-text`'s ICU rules, not NVDA's Uniscribe.
- [ ] After a voice change the other speech controls refresh from the driver, as NVDA's (`nvda/source/gui/settingsDialogs.py:1601`).

### Moved from the skeleton

- [ ] Protocol change 14, the GUI's rewiring.
- [ ] The protocol as [its design](../../books/dev/src/reference/adr/0003-readers-tell-core-asks.md) has it.
- [ ] The hidden frame's window property removed: `verbatim-gui` sets it and nothing reads it.
- [ ] The old app's Windows shims re-added from `legacy`: clipboard, date and time, strokes, session lock, the screen-reader flag and the error sound. The strokes are built (the stroke sender in `verbatim-live`). Legacy rows: "Windows' screen reader flag".

Each kept crate is checked for unwritable invalid states, no value standing for a miss, and no hand-written concurrency:

- [ ] `verbatim-gui`: `g_wake_window` copying `Shell.frame`.

### The old product's features

- [ ] Re-add: Verbatim's own windows as the old product had them: the settings dialog with its Speech, Terminal and Theme pages, OK, Cancel and Apply, its key routing, the Select Synthesizer dialog and synthesizer errors, the saver writing `settings.toml`, a settings file that fails to load kept as `settings.toml.corrupted.bak` with a message box, the settings dialog or Exit refused under a modal message box, quitting inside Verbatim's dialogs and menu, and the reader settings no rewrite behaviour uses yet with `keyboard.layout`, with the old product's tests from `legacy` where a test of the port does not already cover them: scenarios `menu_and_settings_dialog`, `rapid_tabbing_in_settings`, `quit_inside_a_modal_dialog`, `quit_inside_the_verbatim_menu`, `quit_inside_the_remove_theme_confirmation`, `quit_inside_a_file_dialog`, `settings_dialog_keys`, `terminal_settings_page`, `demo_settings_dialog_keys`; tests `legacy:old/verbatim-core/tests/shell.rs`, `legacy:old/verbatim-app/src/main.rs`, `legacy:old/verbatim-app/src/saver.rs`, `legacy:old/verbatim-core/src/shell.rs`. Legacy rows: "Speech settings", "Settings and Exit refused under a message box", "A settings file that fails to load", "Quitting with a modal dialog open", "Quitting with a message box open", "Quitting with a file dialog open".
- [ ] Re-add: Themes as the old product had them: the Theme page choosing the theme, setting each indication's sound, words and voice, resetting, previewing; new, copy, rename, remove, import and export, adding a WAV sound; sound volume, sounds during say-all and speaking sounded indications set from the page, with the old product's tests from `legacy` where a test of the port does not already cover them: scenarios `theme_panel`. Legacy rows: "Theme management".
- [ ] Re-add: The Windows shims the old product's app process held: the session lock state, the strokes, the date and time, the requests and the live loop, with the old product's tests from `legacy` where a test of the port does not already cover them: tests `legacy:old/verbatim-app/src/live.rs`, `legacy:old/verbatim-app/src/requests.rs`, `legacy:old/verbatim-app/src/session_lock.rs`, `legacy:old/verbatim-app/src/strokes.rs`. The strokes are built, with `strokes.rs`' tests.

## Verification

- Scenarios: the menu, every settings page and its keys, the theme page, and quitting inside each of Verbatim's dialogs.
- A settings file that fails to load has no scenario until the harness can start Verbatim over a raw file: today it writes the file from the settings type (`crates/verbatim-e2e/src/scenario/settings.rs`).

## Exit

- Each of the old product's windows and settings is restored with its tests.
- Every item checked or ruled; each difference from NVDA's speech has its parity entry; the area's NVDA reference runs retired once its NVDA items are built.

## Progress

Out of scope: 0 rows.
