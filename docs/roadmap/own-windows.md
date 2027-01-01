# Verbatim's own windows and everyday settings

The menu, the settings dialogs and exit, over the saved settings; the settings everyday use needs; and Verbatim's own features.

Rules: [the settings and their dialog](../../books/dev/src/explanation/design/settings.md) and [the parity ledger's system entries](../parity/system.md); NVDA's behaviour in [its GUI and settings](../nvda/gui-and-settings.md). Every existing feature is kept unless Dickson authorizes its removal; every new settings-file key is his.

## The work

- [ ] Before any other work here starts: Dickson rules on each difference from NVDA still marked **Pending** in [system](../parity/system.md), but for those on configuration profiles, which wait for [their phase](profiles.md), shown to him with what each reader says (Dickson, 2026-12-27).

### NVDA's menu, settings and exit

- [ ] `quit`: Quits NVDA!. `nvda/source/globalCommands.py:2620`. Legacy: "Starting and exiting".
- [ ] `restart`: Restarts NVDA!. `nvda/source/globalCommands.py:2627`.
- [ ] `showGui`: Shows the NVDA menu. `nvda/source/globalCommands.py:2636`. Legacy: "Show menu".
- [ ] `activateReviewCursorDialog`: Shows NVDA's review cursor settings. `nvda/source/globalCommands.py:3571`. port: opens a settings panel.
- [ ] `activateObjectPresentationDialog`: Shows NVDA's object presentation settings. `nvda/source/globalCommands.py:3590`. port: opens a settings panel.
- [ ] `activateAdvancedSettings`: Shows NVDA's Advanced settings. `nvda/source/globalCommands.py:3646`. port: opens a settings panel.
- [ ] Setting `.schemaVersion`, `integer(min=0, default={latestSchemaVersion})`. `nvda/source/config/configSpec.py:22`. covered: Verbatim's settings file has its own format (Dickson's contract). Generated.
- [ ] Setting `general.saveConfigurationOnExit`, `boolean(default=True)`. `nvda/source/config/configSpec.py:25`. port: general setting. Generated.
- [ ] Setting `general.askToExit`, `boolean(default=true)`. `nvda/source/config/configSpec.py:26`. port: general setting. Generated.
- [x] Setting `general.playStartAndExitSounds`, `boolean(default=true)`. `nvda/source/config/configSpec.py:27`. port: general setting. Legacy: "Starting and exiting". Generated.
- [ ] Dialog `MainFrame` (bases: wx.Frame). `nvda/source/gui/__init__.py:142`. port: the Verbatim menu.
- [ ] Dialog `ExitDialog` (bases: wx.Dialog). `nvda/source/gui/exit.py:61`. port: exit.
- [ ] Dialog `DPIScaledDialog` (bases: wx.Dialog, DpiScalingHelperMixin). `nvda/source/gui/nvdaControls.py:258`. not applicable: wxPython helper; Verbatim's GUI toolkit has its own scaling.
- [ ] Settings panel `ReviewCursorPanel` (Review Cursor). `nvda/source/gui/settingsDialogs.py:2303`. port: settings panel.
- [ ] Settings panel `ObjectPresentationPanel` (Object Presentation). `nvda/source/gui/settingsDialogs.py:2438`. port: settings panel.
- [ ] Settings panel `AdvancedPanel` (Advanced). `nvda/source/gui/settingsDialogs.py:4969`. port: settings panel.
- [ ] Menu item `Tools`. `nvda/source/gui/__init__.py:728`. port: the Verbatim menu.
- [ ] Menu item `Exit` (Exit NVDA). `nvda/source/gui/__init__.py:743`. port: the Verbatim menu.
- [ ] With its feature, the test of the old fix c60ae1e35 (settings and Exit refused while the Configuration File Error box is up).
- [ ] The first command that uses the clipboard or opens something, in whichever phase it comes. A hung program can hold such a call, so each runs on a short-lived thread of Core's shell (Dickson, 2026-12-29), which is built, with a read of the clipboard's text as its one kind (`works!` in `crates/deterministic/verbatim-core/src/machinery/jobs/work.rs`, `crates/verbatim-core-shell/src/held.rs`).
  - A new kind is a row of `works!` under `held`, which says that a program can hold it and never how it is done, with its call in `held.rs`. Its answer's line holds only what Core uses. A write or an opening is one kind for the whole act, with its row in the real-API matrix.
  - Each clipboard call opens the clipboard with a window of its own, as `crates/verbatim-win32/src/clipboard.rs` does, so that Windows refuses a second at once while one hangs.
  - Before anything is opened: a program started from Core joins Core's job, which ends what is in it as Core ends, so the opened program would close with Core. Its thread also gives `SEE_MASK_NOASYNC`.
  - Differences from NVDA for the parity ledger, with the first command: Verbatim goes on once the user leaves the window of a hung call; the command pressed again during one fails at once; and a result that comes after a check has seen that the user left, within about a second, or after `HANDLING_DEADLINE` with no focus, is not said.
- [ ] Before the Theme page lets users set words: an indication with several kinds, such as a link and the end of one, keeps them apart when a theme gives it words of its own, which it does not today (`crates/verbatim-speech/src/theme/presenter.rs`).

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

- [ ] Audio themes and theme management (import, export, removal), with the capital and suggestion sounds NVDA gives by setting. A change of the theme while Verbatim runs: the theme is loaded by blocking work on a worker of Core's shell, whose one answer is the change's, since loading reads files. One that loads is in effect and saved; one that fails leaves the last choice, is logged, and saves nothing.

### Settings everyday use needs

- [ ] The settings package: the settings for behaviour Verbatim has (OneCore's pause after punctuation, the audio output device, sounds' volume following the voice, handling keys from other applications, the multiple key press timeout, the review cursor following focus, reporting tooltips, reporting notifications, the word segmentation standard, cancelling speech for expired focus events, trimming leading silence); dialog controls for them; and one small feature, the spelling-error sound while typing. The review cursor follows focus and the caret by default, each with NVDA's setting to turn it off. Each NVDA setting for a feature not yet built lands with that feature's phase. The word segmentation standard is as [text](text.md)'s setting says under Dickson's ruling on words ([Text and documents](../parity/text.md), "Text is segmented by Unicode's rules"): `verbatim-text`'s ICU rules, not NVDA's Uniscribe.

### Moved from the skeleton

- [ ] The protocol as [its design](../../books/dev/src/reference/adr/0003-readers-tell-core-asks.md) has it.
- [ ] The old app's Windows shims re-added from `legacy`: clipboard, date and time, strokes, session lock, the screen-reader flag and the error sound. The strokes are built (the stroke sender in `verbatim-core-live`). Legacy rows: "Windows' screen reader flag".

Each kept crate is checked for unwritable invalid states, no value standing for a miss, and no hand-written concurrency:

- [ ] `verbatim-gui`: `g_wake_window` copying `Shell.frame`.

### The old product's features

- [ ] Re-add: Verbatim's own windows as the old product had them, on the base [the GUI phase](gui.md) builds, which takes the parts and tests of this item that it needs: the settings dialog with its Speech, Terminal and Theme pages, OK, Cancel and Apply, its key routing, the Select Synthesizer dialog and synthesizer errors, the saver writing `settings.toml`, a settings file that fails to load kept as `settings.toml.corrupted.bak` with a message box, the settings dialog or Exit refused under a modal message box, quitting inside Verbatim's dialogs and menu, and the reader settings no rewrite behaviour uses yet with `keyboard.layout`, with the old product's tests from `legacy` where a test of the port does not already cover them: scenarios `menu_and_settings_dialog`, `rapid_tabbing_in_settings`, `quit_inside_a_modal_dialog`, `quit_inside_the_verbatim_menu`, `quit_inside_the_remove_theme_confirmation`, `quit_inside_a_file_dialog`, `settings_dialog_keys`, `terminal_settings_page`, `demo_settings_dialog_keys`; tests `legacy:old/verbatim-core/tests/shell.rs`, `legacy:old/verbatim-app/src/main.rs`, `legacy:old/verbatim-app/src/saver.rs`, `legacy:old/verbatim-core/src/shell.rs`. Legacy rows: "Speech settings", "Settings and Exit refused under a message box", "A settings file that fails to load", "Quitting with a modal dialog open", "Quitting with a message box open", "Quitting with a file dialog open". Which controls a fast burst of Tab announces depends on timing, as in NVDA, so `rapid_tabbing_in_settings` asserted that speech only to have been cut off, and the last control's announcement and all after it exactly (Dickson).
  - The Terminal page: commit 49ce891c1 is the last of main that holds the old one, in `49ce891c1:crates/verbatim-gui/src/terminal_panel.rs`, `TerminalPanel` in `crates/verbatim-gui/cpp/gui.cpp`, and `terminal_labels` in `crates/verbatim-i18n/src/messages.rs`. Only its labels are worth porting: its settings are in the file, and its controls are lines of `crates/deterministic/verbatim-settings/src/pages.rs`.
- [ ] Re-add: Themes as the old product had them: the Theme page choosing the theme, setting each indication's sound, words and voice, resetting, previewing; new, copy, rename, remove, import and export, adding a WAV sound; sound volume, sounds during say-all and speaking sounded indications set from the page, with the old product's tests from `legacy` where a test of the port does not already cover them: scenarios `theme_panel`. Legacy rows: "Theme management".
  - The Theme page: commit 49ce891c1 is the last of main that holds the old one, in `49ce891c1:crates/verbatim-gui/src/theme_panel.rs` and its folder, `ThemePanel` in `crates/verbatim-gui/cpp/gui.cpp`, `49ce891c1:crates/verbatim-config/src/themes/edit.rs` (making, renaming and removing a theme, and adding a sound to one), `IndicationCategory` in `49ce891c1:crates/verbatim-config/src/theme/indication.rs`, and its words in `crates/verbatim-i18n`: `src/messages.rs`, `src/names.rs`, `theme_problem_text` in `src/format.rs`, and `i18n/en/verbatim.ftl`. Reading, checking, saving and packaging themes are in `crates/verbatim-themes/src/installed.rs` and its folder; saving and packaging are built for tests alone until this page uses them.
  - A sound played as the user tries it out. The first part of the speech reducer deleted it with the old pipeline (`PreviewLane`, in `crates/verbatim-speech` at commit 7045f3abe), and it had no test.
  - Worth porting from it: the rules in `editing.rs` and `list.rs` (a change of the built-in theme first makes a new one, a name already taken, the theme configured against the one selected), `preview_of` in `preview.rs`, and the file operations of `edit.rs`. Not its `ThemeHost`, which works on files on the GUI's thread.
  - What its tests held: the built-in theme is listed first and the configured one selected; the tree lists each category and names each setting; a change of the built-in theme is made in a new theme once that is named; the controls follow the setting; Apply saves the theme and the choice, and Cancel restores them; previews are as loud as the voice, as sounds are; a configured theme that is not installed is listed and kept until another is chosen; a failed save is reported and keeps the edit; a sound is chosen from the list the controls showed; the configured theme cannot be removed and another can; renaming, exporting and importing act on the themes folder; a preview speaks a sample and reports an event; every event previews as itself and everything else is spoken; and each error has its words. Those of `edit.rs`: a new theme copies its base and its sounds and gets a free id; a file that could not be looked for is never written over; and a sound is added under a free name, and only a WAV file.
- [ ] Re-add: The Windows shims the old product's app process held: the session lock state, the strokes, the date and time, the requests and the live loop, with the old product's tests from `legacy` where a test of the port does not already cover them: tests `legacy:old/verbatim-app/src/live.rs`, `legacy:old/verbatim-app/src/requests.rs`, `legacy:old/verbatim-app/src/session_lock.rs`, `legacy:old/verbatim-app/src/strokes.rs`. The strokes are built, with `strokes.rs`' tests.

## Verification

- Scenarios: the menu, every settings page and its keys, the theme page, and quitting inside each of Verbatim's dialogs.
- A settings file that fails to load has no scenario, because what is said around its box as Verbatim starts depends on which of the two comes first. The guardian's test over the real processes (`crates/verbatim-guardian/tests/guardian/settings_file.rs`) holds the backup, the defaults and that the box is asked for, and a unit test the box's words (`crates/verbatim-gui/src/dialog/window.rs`).

## Exit

- Each of the old product's windows and settings is restored with its tests.
- Every item checked or ruled; each difference from NVDA's speech has its parity entry; the area's NVDA reference runs retired once its NVDA items are built.

## Progress

Out of scope: 0 rows.
