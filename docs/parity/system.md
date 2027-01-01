# System integration

Deliberate differences in starting and stopping, the settings dialog, profiles and other Windows integration.

### Replacing a running instance

NVDA posts the running NVDA `WM_QUIT`, waits four seconds for it to exit, ends it with `TerminateProcess` if it has not, and waits two seconds more; the old NVDA plays its exit sound to the end. Only when the old process cannot be opened for termination does it show the message box "Couldn't terminate existing NVDA process, abandoning start:" with the exception, titled "Error"; a process that does not exit after `TerminateProcess` gets no box (`nvda.pyw` 125 to 166).

Verbatim:

- The first wait is five seconds. **Approved**.
- A Verbatim being replaced plays no exit sound and stops at once, which saves about a second (the exit sound took 1.08 of the 1.4 seconds a replacement took); every other way Verbatim quits still plays it. **Approved**.
- When ending the old process fails, or it does not exit once ended, Verbatim shows the box "Couldn't end the running Verbatim, abandoning start." with the detail after it, as NVDA has the exception, and does not start. **Pending**: built with no recorded decision.
- A launch that cannot create or open the instance pipe, or cannot ask the running Verbatim, shows a box of the same form and does not start. So does one the running Verbatim declines because it could not check the launch's process: "Couldn't replace the running Verbatim, which is still running. Abandoning start." NVDA has no such pipe. **Approved** (Dickson, 2026-12-17).

### The menu's Exit

NVDA's menu's Exit, with `askToExit` on, its default (`config/configSpec.py` 26), shows its Exit dialog, and NVDA exits only from that dialog; with it off, Exit exits at once (`gui/__init__.py` 331 to 340).

Verbatim's Exit, the last item of its menu, cuts speech, plays the exit sound and exits at once, with no Exit dialog. The Exit dialog and `askToExit` are items of [the phase of Verbatim's own windows](../roadmap/own-windows.md).

**Pending** (Claude, 2026-12-10).

### A file dialog of the reader's own

While NVDA's add-on store asks for a file, quitting and opening the settings are refused as for a message box, since that dialog is counted as one (`gui/addonStoreGui/controls/storeDialog.py` 446 to 455; `displayDialogAsModal`, `gui/message.py` 78). Its log viewer's Save As is not counted, and refuses nothing (`gui/logViewer.py` 94).

Verbatim counts every file dialog of its own, so one rule holds for all.

**Approved**.

### The error sound

NVDA plays its error sound for a logged error only in its test versions: `playErrorSound` defaults to "only in test versions" (`config/configSpec.py` 373), and `shouldPlayErrorSound` then returns `buildVersion.isTestVersion` (`logHandler.py` 185 to 203), so a release plays nothing.

Verbatim plays the error sound, in every build, for every error logged on any thread of Core's process: the log's hook posts it to Core's thread, which plays it. An error in a reader or the synthesizer host plays nothing, nor does one when the log is filtered off.

**Approved**.

### The lock state's unknown value

NVDA's session query reads a failure or an unknown state as unlocked (`winAPI/sessionTracking.py` 167 to 182).

Verbatim counts an unknown state as locked, a security mitigation ([the security model](../design/security-model.md), B3). Nothing is judged below the lock screen until the installed copy phase's UIAccess, so nothing spoken differs yet.

**Pending**: who approved it is not recorded.

### Configuration profiles and triggers

NVDA reads each setting through its profile stack, the newest entered profile winning (`config/__init__.py` 895 to 902), and suspends its triggers only while one of its settings dialogs, its profiles dialog, the browse mode elements list and find dialog or its menu is open (`gui/settingsDialogs.py` 157, `gui/configProfiles.py` 20, `browseMode.py` 1482, `cursorManager.py` 56, `gui/__init__.py` 1015 to 1017, `appModuleHandler.py` 448 to 452).

Verbatim, in the rewrite's Core, reads each setting through a stack derived at each read: the user's choice, say-all's trigger, then an application profile for each program on the focus ancestry, the focus's program first, then the base ([verbatim-core](../../crates/deterministic/verbatim-core/src/machinery/settings_apps_and_rules/settings.rs)). What users hear:

- Say-all's profile and a program's both set a key, and the program changes during say-all, so the program's trigger is entered after say-all's. NVDA: the newest entered wins, so a program setting rate 60 over say-all's 40 reads on at rate 60. Verbatim: say-all's always wins, so it reads on at rate 40. **Approved**.
- Two programs on one focus ancestry both have profiles setting one key, and the outer was entered after the inner, as when a program's window comes to the focus ancestry inside another's after the inner's. NVDA: the outer, entered newest, wins, so the focus is read at the outer program's rate. Verbatim: the focus's program wins, the ancestry's order deciding, so it is read at the inner program's rate. **Pending** (Claude, 2026-12-05).
- Verbatim's settings window is opened from Notepad and left open, and the user switches to Word, whose profile sets a faster rate. NVDA: Word is read at Notepad's rate until the settings window closes. Verbatim: Word is read at its own faster rate at once, since the hold ends when the focus leaves Verbatim's windows. **Pending** (Claude, 2026-12-05); it ends when Verbatim's GUI tells Core as a holding window opens and closes, an input built with the first such window.
- Any window of Verbatim's own program holds the profiles. NVDA: only the windows listed above hold them, so in its other windows, such as a message box, its settings are read at its own program's profile. Verbatim: every one of its windows keeps the rate of the program it was opened from. **Pending** (Claude, 2026-12-05); it ends with the same input.

### A settings file that fails to load

NVDA resets a configuration file that fails to load and shows the box "Configuration File Error" before it takes any input (`config/__init__.py` 536 to 562, `core.py` 156 to 169); two captures on 2026-11-20 recorded no response to Insert+T, Insert+N, Insert+Control+G or Insert+Q while it was open. NVDA checks each value when it is read.

Verbatim:

- Takes input while the box is open, following the rule NVDA's source gives any modal message box: the menu opens, its Settings and Exit are refused, every box up is raised and the newest focused, and Verbatim says "Action unavailable while a dialog requires a response" (`gui/blockAction.py` 25 to 31, 55 to 59 and 100 to 104; `gui/message.py` 771 and 819 to 827). **Approved**.
- A bad file that cannot be moved to its backup, as while a backup program holds a good one open, is never written over: each save tries the backup first, and writes nothing and logs a warning while it fails. NVDA removes the older backup, fails to rename, and writes over the file at its next save (`config/__init__.py` 545 to 562 and 717 to 737). **Approved** (Dickson, 2026-12-27).
- Shows NVDA's box, in NVDA's words, once a synthesizer runs to say it. A page of the settings asked for before that opens then too, with the box over it, since the user asked before there was a box; one asked for while the box is up is refused as above. NVDA has its synthesizer before it shows any window, so no page can be asked for before the box. As in NVDA, the words are the same where another program only held the file. Such a file is left as it was while it is held, though the box says it was reset; the first save after that moves it to the backup. **Approved** (Dickson, 2026-12-28).
- One bad value fails the whole file, where NVDA keeps the other values; a number out of range costs only its own setting, used as the nearer end of the range. **Approved** (Dickson, 2026-12-28) until [the configuration profiles phase](../roadmap/profiles.md).

### A built-in module that fails to load

NVDA loads an application's module as it first meets the program, and says "Error in appModule explorer" at once, ahead of other speech, where that fails (`fetchAppModule`, `appModuleHandler.py` 291 to 319). The program then has the base module.

Verbatim reads every built-in module as it starts, and then says "Built-in module Excel failed to load" for each that is refused, or "Built-in modules failed to load" where their folder cannot be read, after the recording's announcement and before the first focus. The reasons are in the log. **Pending** (Claude, 2026-12-29).

### The language before one is chosen

NVDA follows Windows' language until the user chooses another (`general.language`, `Windows` by default, `config/configSpec.py` 24; `languageHandler.py` 336 to 337).

Verbatim uses English until `locale` in the settings file names a language, whatever Windows' language is.

**Approved** (Dickson, 2026-12-27), until Verbatim's translations ship; it then follows Windows' language, as NVDA does.

### Keys that open a window of the settings

NVDA has a key for each of several panels of its settings, among them NVDA+Control+G (General), NVDA+Control+V (Speech), NVDA+Control+U (Audio) and NVDA+Control+K (Keyboard), and NVDA+Control+S opens Select Synthesizer (`globalCommands.py` 3468 to 3552).

Verbatim has none of them: its settings are easy enough to reach by the menu's Settings item, and Select Synthesizer by "Change..." on their Speech page, so the keys are free for other commands. Until one takes them they go to the application, as any key with the Verbatim key that no command has.

**Approved** (Dickson, 2026-12-28).

### The settings dialog's speech controls

NVDA leaves a speech setting's control as the user set it when the driver refuses or clamps the value.

Verbatim: The changed control snaps back to the driver's value at once.

**Approved**.

### Dark mode

NVDA's windows are light whatever Windows' setting for applications says: nothing in its source asks for dark mode.

The settings dialog, Select Synthesizer, the message boxes and the Verbatim menu are dark where that setting is. A window that is open as the setting changes is drawn partly in both, and some of its text cannot be read until it is opened again. A contrast theme that is on as Verbatim starts wins over it, and they have the theme's colours; one turned on later, where that setting stays dark, is followed wholly from Verbatim's next start. What a screen reader says of them is the same.

**Approved** (Dickson, 2026-12-28).

### A minimized settings dialog

NVDA's settings dialog can be maximized and minimized (`gui/settingsDialogs.py` 231 to 233). When it is asked for while one is open, NVDA gives the open one the focus (`popupSettingsDialog`, `gui/__init__.py` 265 to 281), and nothing there restores one that is minimized.

Verbatim's has both buttons too. Chosen again in the menu, a minimized dialog is restored, maximized if it was, with the focus on the control that had it. It is restored too before a box or Select Synthesizer opens over it, since the focus comes back to it when that closes.

**Approved** (Dickson, 2027-01-01), with no second copy of the dialog opened.

### The Speech page's label and texts

NVDA's Speech panel explains none of its settings, and calls one "Delayed descriptions for characters on cursor movement" (`SpeechSettingsPanel`, `gui/settingsDialogs.py`).

Verbatim's page begins with a paragraph, as the Audio page does. Inflection, delayed descriptions, the capital pitch change and the spelling functionality have texts that explain them, each shown and said as the control is focused. The label of delayed descriptions says that they are phonetic, when they come and that the setting is of all synthesizers. The words are in `crates/verbatim-i18n/i18n/en/verbatim.ftl`.

**Approved** (Dickson, 2026-12-28).

### Enter in the settings dialog

NVDA: Enter anywhere activates OK, even on Cancel or Apply; Control+S applies ([NVDA's GUI and the settings framework](../nvda/gui-and-settings.md), "The settings dialog framework").

Verbatim: Enter on a focused button activates that button, so Enter on Cancel cancels and Enter on Apply applies and keeps the dialog open; Enter on the synthesizer's name opens Change; Enter elsewhere is OK. Control+S, Control+Tab and Control+Shift+Tab work from every control, as NVDA's do.

**Approved**.

### The focus after Apply

NVDA's Apply keeps the user waiting until every page is saved, then focuses the list of categories (`gui/settingsDialogs.py`, `postInit`, 687 to 695). Verbatim's does not, and its answer comes later where an audio device is slow to open. The focus then goes to the list too, unless the user has moved it since pressing Apply: it stays where they are, and they hear nothing.

**Approved** (Dickson, 2026-12-28).

### The Audio page's introduction

NVDA's Audio panel has no text before its controls: the focus entering it is said as "Audio  property page" and then the control (captured, 2026-12-28; `AudioPanel`, `gui/settingsDialogs.py` 3688 to 3760). Nothing there says that the volume of speech is on another panel.

Verbatim's Audio page begins with a paragraph, shown on the page and said once as the focus enters it, by Tab, Control+Tab or Alt+Tab (`audio-about` in `crates/verbatim-i18n/i18n/en/verbatim.ftl`). It is the page's accessible description, so NVDA, which was heard with this dialog entering by Tab, by Control+Shift+Tab and as the dialog opens at the page, says it in the same words, and Tab does not stop on it. Dickson asked for such explanations (2026-12-27). The volume of sounds following the voice and the awake time have texts that explain them, too.

**Approved** (Dickson, 2026-12-28).

### Skipping the effects of the audio device

NVDA has no such setting: its streams are opened as Windows opens any (`nvda/nvdaHelper/local/wasapi.cpp`, `open`).

Verbatim's Audio page ends with a check box, "Skip audio effects", off at first: "Stops effects like an equaliser from applying to Verbatim's audio. May reduce latency on some devices." On, speech, sounds and the white noise are played without the effects Windows or the driver adds, but for those a device always applies. The check box is there only while the output device shown on the page can play so, and what it holds is kept while it is not.

**Approved** (Dickson, 2026-12-28).

### The Keyboard page

NVDA's Keyboard panel (`KeyboardSettingsPanel`, `gui/settingsDialogs.py` 2044 to 2213) has the layout, the list "Select NVDA Modifier Keys", typed characters and words, two interruptions of speech by typing, skim reading, the lowercase beep, command keys, the sound for spelling errors, keys from other applications and the multiple key press timeout. The keys checked are the same in both layouts. OK or Apply with none checked saves nothing and shows the box "Invalid configuration": "At least one key must be used as the NVDA key.", with the category and the option (`isValid`, 2182 to 2195).

Verbatim's has the layout, "Select Verbatim Modifier Keys", the two interruptions and the timeout in NVDA's order and words, and the same box for the Verbatim key. What differs:

- The other controls are left out until their features are built ([the keys phase](../roadmap/keys.md)).
- After the list comes a check box NVDA does not have, "Share the Verbatim key with another screen reader", described each time it is focused as "Check this only while another screen reader is running. With none running, a Verbatim key also does its usual action, such as turning Caps Lock on or off."
- The list, the interruption by typed characters and the multiple key press timeout have texts that explain them, each shown and said as the focus enters the list or comes to the control.
- Until the user changes the list, the keys are the layout's default ones, so that choosing the laptop layout alone makes Caps Lock one too ("Spoken vocabulary and key layouts" in [input](input.md)). The list shows that only once the layout is kept, so the layout is described each time it is focused as "The laptop layout also makes Caps Lock a Verbatim key, unless you have changed which keys are checked below." Once the user has changed any of the three, even back again, the keys are theirs in both layouts, and only taking the three out of the settings file gives them back to the layout.

**Approved** (Dickson, 2026-12-28).

### The logging level's page and when it takes effect

NVDA has "Logging level:" in the "General" group of its Privacy and Security panel (`gui/settingsDialogs.py` 6522 to 6527), and a level saved there is used at once (`onSave`, 6568 to 6588). Choosing a level more detailed than info asks first, as OK or Apply is pressed, in a box titled "Warning": "Setting the logging level above info may record sensitive information such as typed input, speech output, or other private data in the log. Only enable higher logging levels temporarily while troubleshooting. Do you want to continue?" Yes has the focus as it opens, and Escape does nothing. After No, the rest of the page is saved, the level in use stays, and the control still shows the one chosen, so the next OK or Apply asks again (`_confirmLogLevelChange`, 6430 to 6463; `onSave`, 6568 to 6588). NVDA also offers "debug (unredacted)", with a stronger warning.

Verbatim has it on the General page, after the start and exit sounds, since it has no Privacy and Security page yet, and a new level is used at the next start. The control says so each time it is focused: "Logging level: combo box info collapsed The logging level takes effect the next time Verbatim starts. Alt+ o". Verbatim asks before a more detailed level as NVDA does, in the same words. It has no unredacted level.

**Approved** (Dickson, 2026-12-28).

### OK after a failed save

NVDA's OK and Apply change the settings in use and write no file: the file is written as NVDA exits, or by the menu's "Save configuration", which shows the box "Could not save configuration - probably read only file system" when it cannot (for any other error than a denied write it has another text, "Could not save configuration; see the log for more details.") (`gui/settingsDialogs.py` 767 to 801; `gui/__init__.py` 241 to 262).

Verbatim's OK and Apply write the file too. When that fails, the changes are in use, and Verbatim shows a box with the first of NVDA's texts, whatever the error, titled "Error", over the dialog, which stays open with the focus where it was: "Error dialog Could not save configuration - probably read only file system", "OK button". A further OK tries the save again, so the user is never left to think that a change was kept.

**Approved** (Dickson, 2026-12-28).

### A setting a command changes while the dialog is open

NVDA's OK and Apply write most controls of each panel that was opened, changed or not, those of the General and Audio panels among them (`GeneralSettingsPanel.onSave`, 1066 to 1075; `_saveAllPanels`, `gui/settingsDialogs.py` 767 to 769; `AudioPanel.onSave`, 3791 to 3822), so a value that a command changed after its panel was built goes back to what the control shows. The logging level is written only when the user chose another (`PrivacyAndSecuritySettingsPanel.onSave`, 6568 to 6588).

Verbatim sends only what the user changed in the dialog, so a value that a command changed meanwhile stays.

**Approved** (Dickson, 2026-12-28).

### The terminal settings

NVDA has no page of its own for terminals: "Speak passwords in all enhanced terminals" and the choice between diffing and Windows Terminal's notifications are in the Advanced panel, behind its warning, and "Report dynamic content changes" is in Object Presentation.

Verbatim: a Terminal page in the settings dialog, after Theme, with "Report new output", the flood policy's two limits ("Lines spoken in full" and "Last lines to speak"), which NVDA has no equivalent of, and "Speak passwords typed in terminals". Its changes wait for OK or Apply, as NVDA's panels write every control on save.

**Approved**.

### The system tray and taskbar list

NVDA's systrayList add-on clicks the center of the rectangle it recorded for the chosen icon when it made the list, so an icon that moved since, as tray icons do when another is added or removed, leaves a different icon, or none, under the click; it lists no button with no rectangle or an empty one.

Verbatim records no rectangles; a click walks the tray or taskbar again, and the dialog takes the button with the chosen item's runtime id, or else the only one with its name ([verbatim-gui](../../crates/verbatim-gui/src/lib.rs), `refind`). What users hear:

- An item that cannot be found this way, or is found off the screen since the list was made, is not clicked, and Verbatim says "is no longer there" after its name. **Approved**.
- When the request for where it is fails, nothing is clicked and Verbatim says "Could not click Clock, try again", with the item's name; the add-on has no such case. **Approved**.
- A button with no rectangle or an empty one is listed and not clicked, and Verbatim says "cannot be clicked" after its name. **Approved**.
- A taskbar that does not finish within 11.5 seconds gives no list. **Approved**.
