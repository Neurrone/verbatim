# Windows built-ins and global commands

The built-in extensions for Windows, each porting its NVDA module or script: window and focus reports, time and battery, spoken text and the clipboard, the tray lists, File Explorer, the input panel, Calculator, Start, the inbox applications, common controls and UI toolkits.

Rules: as the extension host's.

## The work

### Window and focus reports

A global module with the commands that report the foreground window and the focus. Report the status bar stays in Core; if the extension design moves it out of Core, it joins this extension.

- [ ] Report title (Verbatim+T): speaks the foreground window's title, falling back to the application's name and then "No title"; twice spells it; three times copies it and says so; refuses below the lock screen while Windows is locked (`nvda/source/globalCommands.py:3210`).
- [ ] Report focus (Verbatim+Tab): speaks Core's committed focus, as NVDA's script does; twice spells it; three times spells it with character descriptions (`nvda/source/globalCommands.py:2956`, 2957 to 2979). Legacy: "Report focus"; Verbatim+Tab then Tab at once is captured with NVDA first.
- [ ] Report the focus's shortcut key (Shift+Numpad 2, laptop Verbatim+Control+Shift+Period, and the Arabic, French, Russian and Ukrainian layouts' own keys): speaks the focused object's keyboard shortcut (`nvda/source/globalCommands.py:3133`; `nvda/source/locale/ar/gestures.ini:9`, `nvda/source/locale/fr/gestures.ini:6`, `nvda/source/locale/ru/gestures.ini:9`, `nvda/source/locale/uk/gestures.ini:11`).
- [ ] Read the active window (Verbatim+B): reads every control in the foreground window (`nvda/source/globalCommands.py:3239`). It is Core's own command, built with say all in [review](review.md), and waits for no extension. Traversal: typed-protocol site 17.

### Time, date and battery

A global module with the commands that report the system's clock and power.

- [ ] Speak time and date (Verbatim+F12): the time on a first press, the date on a second (`nvda/source/globalCommands.py:486`). Legacy: "Speak time and date". The time and date come as text in the user's own format, from [the extension host](extension-host.md)'s phase.
- [ ] Battery status (Verbatim+Shift+B): speaks the battery's charge and, off mains power, the time remaining (`nvda/source/globalCommands.py:3427`). The charge and the time left come from [the extension host](extension-host.md)'s phase.

### Spoken text and the clipboard

A global module with the commands that speak, show or copy text Verbatim holds or the clipboard holds.

- [ ] Report clipboard text (Verbatim+C): speaks the clipboard's text; twice spells it; three times with descriptions (`nvda/source/globalCommands.py:4101`).
- [ ] Repeat last spoken information (Verbatim+X): speaks the last utterance again; twice shows it in a browseable message (`nvda/source/globalCommands.py:5566`). Speech history is built into Verbatim, so this and the copy below are Core's own commands and wait for no extension.
- [ ] Copy last spoken information (Verbatim+Control+X) to the clipboard (`nvda/source/globalCommands.py:5589`).

### System tray and taskbar lists

- [ ] The system tray and taskbar lists (Verbatim+F11, once and twice) as a global module, reading the MSAA children of the taskbar's `Windows.UI.Input.InputSite.WindowClass` window and its buttons, and clicking an item at its location, as the `systrayList` add-on does. Legacy: "System tray list and task bar".
  - Commit 49ce891c1 is the last of main that holds the old dialog, in `49ce891c1:crates/verbatim-gui/src/tray_list.rs`, `shell_items.rs` and `list_dialog.rs` there, `ListDialogWindow` in `crates/verbatim-gui/cpp/gui.cpp`, `49ce891c1:crates/verbatim-model/src/shell.rs`, and `Phrase::ShellItemGone` and its two neighbours, for an item that could not be clicked, in `crates/deterministic/verbatim-model/src/speech.rs`. Worth porting: `refind` in `shell_items.rs`, which finds the item chosen again as it is clicked, so that a click never lands on another that took its place or name. Not to be ported: its clicks sent the left button for a left click and the right for a right one whatever the user's setting, where NVDA exchanges the two for a user who has swapped them (`nvda/source/mouseHandler.py` 310 to 330).

### File Explorer

The module `explorer` (`nvda/source/appModules/explorer.py:1`), class choice at `nvda/source/appModules/explorer.py:231`; the extension also holds the `dllhost` module's properties window class, which NVDA takes from the `explorer` module. The old product had the shell staging windows' silence, the Alt+Tab switcher and the folder window in Core. Legacy: "Shell staging windows", "Alt+Tab switcher", "File Explorer folder window".

- [ ] The Alt+Tab switcher: items spoken alone while Alt is held, and the frame's own focus dropped (`nvda/source/appModules/explorer.py:35`, `nvda/source/appModules/explorer.py:40`).
- [ ] The search band's redundant MSAA focus refused (`nvda/source/appModules/explorer.py:48`).
- [ ] A list view's duplicate focus on its parent dropped (`nvda/source/appModules/explorer.py:56`). Core's duplicate-focus test, verified against a capture; a rule only if Core's test does not drop it.
- [ ] The notification area: its focus redirected to the focused icon, said nothing while a focus is pending, and the mouse moved out of the way (`nvda/source/appModules/explorer.py:75`, `nvda/source/appModules/explorer.py:80`). Gap: the mouse move, which comes with Office's second set's mouse imports. Core's request for it, `MovePointer`, is approved already and is added with this item: the shell moves the pointer, only when it is inside a rectangle where one is given, which it judges as it runs, and answers whether it moved. Traversal: typed-protocol site 39.
- [ ] The Start button as a button whose selected state is not spoken (`nvda/source/appModules/explorer.py:158`).
- [ ] Details view columns without left-to-right and right-to-left marks in their values (`nvda/source/appModules/explorer.py:176`).
- [ ] Read-only edit boxes in properties windows without those marks (`nvda/source/appModules/explorer.py:188`); the same class chosen by the `dllhost` module for older properties windows (`nvda/source/appModules/dllhost.py:18`, `nvda/source/appModules/dllhost.py:19`). For every program, a text spoken by more than one character leaves out direction marks, as names and values do already; by character they are named. So no extension is needed: it is built with reading text, and until then whether the marks are heard depends on the voice. It is wider than [the difference approved](../parity/text.md#direction-marks-in-names-and-values), so it is pending there once built.
- [ ] Metadata edit fields read as rich edit text (`nvda/source/appModules/explorer.py:200`).
- [ ] The desktop's WorkerW focus dropped, so "pane" is not said when minimizing (`nvda/source/appModules/explorer.py:207`, `nvda/source/appModules/explorer.py:208`).
- [ ] Object fix-ups: the taskbar group menu's name "Application" cleared, context menus unnamed, the address bar's progress bar made layout, and the module's other initial fix-ups (`nvda/source/appModules/explorer.py:396`).
- [ ] The menu bar's exit focus dropped while another focus is pending, and the shell staging windows (`ForegroundStaging`, `LauncherTipWnd`, `ApplicationManager_DesktopShellWindow`) silent (`nvda/source/appModules/explorer.py:428`). The exit is a focus hook that answers `handled` while another focus waits. With the staging windows silent, the Alt+Tab step comes back to the scenario `settings_dialog`, which leaves it out since they are said as "unknown" in some runs; until then no scenario uses the tool's rule for Alt+Tab.
- [ ] Tab switches spoken as a focus when a tab in `TabListView` is selected (`nvda/source/appModules/explorer.py:499`).
- [ ] Snap layout results notifications accepted (`nvda/source/appModules/explorer.py:537`).
- [ ] A window open in the input panel's process re-sent to its own module (`nvda/source/appModules/explorer.py:484`). Built-in with the emoji panel below. Gap: a verdict handing an event to another application's module.
- [ ] The emoji panel's `ApplicationFrameWindow` read through UI Automation (`nvda/source/appModules/explorer.py:453`). The shell roots are built: the rule `shell-windows-use-uia`.
- [ ] The module's own application version (`nvda/source/appModules/explorer.py:214`).
- [ ] File Explorer's status bar found by its UI Automation walker and read from its children and grandchildren (`nvda/source/appModules/explorer.py:315` to 389). By the `status-bar` hook, answering with the text.

### The input panel

The emoji panel, clipboard history, the modern keyboard and the input method candidate window, all NVDA's one module for the input panel's process.

- [ ] The emoji panel, clipboard history and modern keyboard: the module, with browse mode off for clipboard history (`nvda/source/appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py:1`, `nvda/source/appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py:167`, `nvda/source/appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py:404`). When clipboard history closes, Windows is asked again which control has the focus, by the request that [the extension host](extension-host.md)'s phase builds; without this, the focus stays with the panel and the control you came back to is not said (`nvda/source/appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py:391`).
- [ ] The input method candidate window: the current page and selected candidate spoken when shown and when focus enters it (`nvda/source/appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py:29`, `nvda/source/appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py:35`, `nvda/source/appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py:54`). On Windows 11 the first child of `IME_Prediction_Window` is another window, so the candidate is one level lower; without this, suggestions for a hardware keyboard are silent as they appear (`nvda/source/appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py:42`).
- [ ] Candidate items: numbered, named and described, duplicate selections ignored, a new page spoken whole (`nvda/source/appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py:63`, `nvda/source/appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py:104`). The parent of the candidates is named "Candidate" and has no description, by a rule on the parent, checked when the panel is built; without this, the list has no such name (`nvda/source/appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py:81`). On Windows 11 a selected candidate is not spoken from its selection when the focus is already in the candidate window, since its focus speaks it; without this, each candidate is said twice (`nvda/source/appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py:120`).
- [ ] Emoji panel category items: selection handled around focus restored, repeated or stuck (`nvda/source/appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py:132`, `nvda/source/appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py:140`). Gap: moving Core's navigator from a hook.
- [ ] Selections in the panel: the new category spoken first, the candidate list itself not spoken, "no emoji" on an empty search (`nvda/source/appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py:175`). If what was selected is a skin tone, NVDA goes on to the control after the list of skin tones, or else to the first child of that list's parent; without this, a skin tone is said in place of the emoji found (`nvda/source/appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py:202`).
- [ ] The panel's opening: the most recently used emoji, hardware keyboard suggestions, dictation and clipboard history each announced as they open (`nvda/source/appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py:250`). For the people emoji the first item is the list of skin tones, so the next one is taken; without this, that list is said and not the most recent emoji (`nvda/source/appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py:297`).
- [ ] Name changes in the panel left to the candidate items (`nvda/source/appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py:321`).
- [ ] The modern keyboard's notifications spoken (`nvda/source/appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py:372`).
- [ ] Focus stuck in the modern keyboard after clipboard history closes, released (`nvda/source/appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py:391`).
- [ ] Clipboard history's closing live region not spoken (`nvda/source/appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py:439`).

### Calculator

- [ ] Calculator: the module itself, with its name-change cache (`nvda/source/appModules/calculator.py:1`, `nvda/source/appModules/calculator.py:45`).
- [ ] Calculator: history and memory items named from their children (`nvda/source/appModules/calculator.py:52`).
- [ ] Calculator: typed characters echoed whenever typing echo is "edit controls only" (`nvda/source/appModules/calculator.py:61`). With it ships the `typing-echo` declaration for Calculator in `docs/porting/rules/apps-a-to-l.rules.toml`.
- [ ] Calculator: name changes spoken at once except for results, expressions and a difference between dates, whose own event speaks it (`nvda/source/appModules/calculator.py:72`).
- [ ] Calculator: the display's update notification, speaking the result unless a digit was typed (`nvda/source/appModules/calculator.py:94`). Traversal: typed-protocol site 36.
- [ ] Calculator: Enter, Escape and Delete only go to the program, and nothing is built for them: from version 10.1908 on, so on Windows 11, the display's notification above speaks the result, and a command that spoke it too would say it twice (`nvda/source/appModules/calculator.py:157`).
- [ ] Calculator: the digit and operator keys set the flag that stops the result being spoken (`nvda/source/appModules/calculator.py:188`).

### Start and search

- [ ] Start and search: the search field's text not spoken when Start closes, suggestion names and ancestry fixed (`nvda/source/appModules/searchui.py:1`, `nvda/source/appModules/searchui.py:21`, `nvda/source/appModules/searchui.py:54`, `nvda/source/appModules/searchui.py:55`, `nvda/source/appModules/searchui.py:68`).
- [ ] Start and search: the results document's stray focus refused: its `Chrome_RenderWidgetHostHWND` window is not read through UI Automation (`nvda/source/appModules/searchui.py:90`), and its IAccessible2 focus is refused unless an ancestor is focused (`nvda/source/appModules/searchui.py:32`). It ships with Start's results ([IAccessible2 and the injection helper](ia2-helper.md)). Until then typing in Start's search may say "Search document" about a quarter of a second after the first letter (three of four runs, 2026-12-30), and Down in the results says nothing. That the letters themselves are not said is the echo of typed characters, which no program has yet ([text](text.md)). Setting the focus in that window through UI Automation freezes (`nvda/source/appModules/searchui.py:91`).

### Other Windows inbox applications

Each application here is one extension, named at the start of its item: Notepad, Settings, Task Manager, Quick Settings, Open With, Voice access and Windows Terminal. NVDA's modules for them share no code.

- [ ] Notepad: tab switches announced on selection, the status bar found for Notepad 11, and the "go to line" field not taken for a dialog (`nvda/source/appModules/notepad.py:1`, `nvda/source/appModules/notepad.py:24`, `nvda/source/appModules/notepad.py:25`, `nvda/source/appModules/notepad.py:81`). Traversal: typed-protocol site 36.
- [ ] Settings: the sound page's volume meters not read as progress bars (`nvda/source/appModules/systemsettings.py:1`, `nvda/source/appModules/systemsettings.py:12`, `nvda/source/appModules/systemsettings.py:13`). The old product had the pages themselves in Core. Legacy: "Settings app". A bar a rule excludes costs one read the first time it is seen, and Core keeps the verdict until the bar's window is destroyed; otherwise the meter beeps many times a second. The output meter is a rule, `output-volume-meter`; the input meter, known only by the previous control that is not layout, needs `on-node`.
- [ ] Task Manager: layout children of a row read as content, its row icons skipped, and its bad UI Automation windows (`nvda/source/appModules/taskmgr.py:1`, `nvda/source/appModules/taskmgr.py:25`, `nvda/source/appModules/taskmgr.py:30`, `nvda/source/appModules/taskmgr.py:31`). Read end to end once the installed copy's UIAccess lets Verbatim read an elevated window; `mockapp` stands in until then. Traversal: typed-protocol site 37. With it ships the rule `row-contents-are-content`.
- [ ] Quick Settings: in the calendar, a day's column header is the header's name, the whole weekday, since its text is only two letters (the day itself is not changed); toggle buttons' repeated item status and value suppressed (`nvda/source/appModules/shellexperiencehost.py:1`, `nvda/source/appModules/shellexperiencehost.py:21`, `nvda/source/appModules/shellexperiencehost.py:31`, `nvda/source/appModules/shellexperiencehost.py:38`, `nvda/source/appModules/shellexperiencehost.py:41`, `nvda/source/appModules/shellexperiencehost.py:58`).
- [ ] Open With: unlabelled application tiles named from their second child, and the flyout given focus when focus enters it (`nvda/source/appModules/openwith.py:1`, `nvda/source/appModules/openwith.py:15`, `nvda/source/appModules/openwith.py:25`, `nvda/source/appModules/openwith.py:30`, `nvda/source/appModules/openwith.py:35`). Gap: a node action to focus, from Office's second set's node actions. NVDA marks the forced focus as a workaround for Windows 8 (`nvda/source/appModules/openwith.py:28`), so Windows 11 is tried first.
- [ ] Voice access: its main window read through UI Automation and its notifications always processed and spoken (`nvda/source/appModules/voiceaccess.py:1`, `nvda/source/appModules/voiceaccess.py:19`, `nvda/source/appModules/voiceaccess.py:38`).
- [ ] Windows Terminal's second identity as a focus veto rule of the Terminal built-in, judged in the listener: a focus event from a `TermControl` whose runtime id starts 14 is dropped, so only the identity starting 42 is announced; where the 14 comes first, "terminal" is said when the 42 arrives. Node matchers gain the runtime id, exact and prefix. Tests: the terminal announced once for each order, and with two panes. Evidence: `experiments/windows-terminal-raises-focus-from-a-second-runtime-identity/`.

Not a built-in extension:

- [ ] Hosted applications (`wwahost`) named by the application they host, their content not taken for a browse document (`nvda/source/appModules/wwahost.py:1`, `nvda/source/appModules/wwahost.py:41`).

Ruled not applicable:

- The Client Server Runtime process's module (`nvda/source/appModules/csrss.py:1`, `nvda/source/appModules/csrss.py:16`): it works around NVDA's own check of whether a process is alive, which Verbatim does not make.

### Self-voicing applications

One extension of `sleep-mode` declarations for applications with speech of their own.

- [ ] Sleep mode on by default for Cicero, DocTTS, Dosvox, EsySuite and OBU, applications with speech of their own (`nvda/source/appModules/cicero.py:6`, `nvda/source/appModules/doctts.py:4`, `nvda/source/appModules/dosvox.py:4`, `nvda/source/appModules/esysuite.py:16`, `nvda/source/appModules/obu.py:12`). With it ship the `sleep-mode` declarations of `docs/porting/rules/apps-a-to-l.rules.toml` and `apps-m-to-z.rules.toml`.

### Windows common controls

Global modules for NVDA's overlays on standard Windows controls, chosen by window class.

- [ ] The month calendar: read as a calendar with its date as the value, and the date spoken after each arrow, Home, End, Page Up and Page Down (`nvda/source/NVDAObjects/IAccessible/SysMonthCal32.py:11`, `nvda/source/NVDAObjects/IAccessible/SysMonthCal32.py:21`, `nvda/source/NVDAObjects/IAccessible/SysMonthCal32.py:40`, `nvda/source/NVDAObjects/IAccessible/__init__.py:2889`). With it ships the rule `calendar-date-is-its-value`.
- [ ] The HTML Help keyword list: no sibling navigation, and its focused item spoken when the list gains focus (`nvda/source/NVDAObjects/IAccessible/hh.py:13`, `nvda/source/NVDAObjects/IAccessible/hh.py:45`, `nvda/source/NVDAObjects/IAccessible/__init__.py:2890`). The move to the selected keyword is a rule, `help-keyword-list-focus`. Asking the list for a sibling moves the focus, so Core must never ask; no hook can prevent that, so it comes with browse documents.

### UI toolkits

Global modules for NVDA's overlays on the Delphi, Qt and DevExpress toolkits, chosen by window or element class.

- [ ] Delphi: rich views read without a name as static text or edit fields, group boxes as groupings, forms as dialogs, tab sheets as property pages (`nvda/source/NVDAObjects/IAccessible/delphi.py:6`, `nvda/source/NVDAObjects/IAccessible/delphi.py:14`, `nvda/source/NVDAObjects/IAccessible/delphi.py:22`, `nvda/source/NVDAObjects/IAccessible/delphi.py:27`, `nvda/source/NVDAObjects/IAccessible/delphi.py:31`, `nvda/source/NVDAObjects/IAccessible/delphi.py:35`, `nvda/source/NVDAObjects/IAccessible/__init__.py:2853` to 2883).
- [ ] Qt: a client with one widget redirects focus to it, containers and table rows bounce focus to their active child, a menu's late focus refused, layered panes and the application's description fixed (`nvda/source/NVDAObjects/IAccessible/qt.py:35`, `nvda/source/NVDAObjects/IAccessible/qt.py:60`, `nvda/source/NVDAObjects/IAccessible/qt.py:76`, `nvda/source/NVDAObjects/IAccessible/qt.py:109`, `nvda/source/NVDAObjects/IAccessible/qt.py:115`, `nvda/source/NVDAObjects/IAccessible/qt.py:121`, `nvda/source/NVDAObjects/IAccessible/qt.py:127`, `nvda/source/NVDAObjects/IAccessible/__init__.py:2898` to 2910). Traversal: typed-protocol site 24. Rules carry all of it, the client with one widget included (`qt-client-with-one-widget`). VirtualBox's Qt answers a control as its own next, so for every program a walk by next ends when a control repeats; without this, the walk never ends (`nvda/source/NVDAObjects/IAccessible/qt.py:22`). With it ships the rule `qt-tree-item`.
- [ ] Qt table cells: Tab and the arrows move by column and speak the newly focused cell (`nvda/source/NVDAObjects/IAccessible/qt.py:84`, `nvda/source/NVDAObjects/IAccessible/qt.py:87`, `nvda/source/NVDAObjects/IAccessible/qt.py:94`). Waits for commands on one control, in Office's second set.
- [ ] DevExpress rich edit: its text pattern used only if it gives a document range, since some versions' pattern is broken; a rule that never used it would silence every DevExpress editor that works (`nvda/source/NVDAObjects/UIA/__init__.py:2921`). Waits for the text phase's choice of reader for a control, `read-text-with`; until then its text may not be read.
- [ ] The other corrections that need code in every program: the older interface's description of a Windows Forms menu item, and a Control Panel link's description without its first line outside Control Panel itself (`ControlPanelLink`, `nvda/source/NVDAObjects/UIA/__init__.py:2722`). `docs/porting/rules/hooks.tsv` has each NVDA function.

### Visual Studio

- [ ] Visual Studio IntelliSense: the selected item spoken at once, the list's live region silenced, completion tool tips' duplicate opens dropped (`nvda/source/NVDAObjects/UIA/VisualStudio.py:18`, `nvda/source/NVDAObjects/UIA/VisualStudio.py:22`, `nvda/source/NVDAObjects/UIA/VisualStudio.py:41`, `nvda/source/NVDAObjects/UIA/VisualStudio.py:44`, `nvda/source/NVDAObjects/UIA/VisualStudio.py:61`, `nvda/source/NVDAObjects/UIA/VisualStudio.py:69`). The names and the live region are rules, `completion-names` and `live-text-repeats-the-selection`; the selection and the tool tips are hooks.

### The old product's features

- [ ] Re-add: The Windows built-ins the old product had in Core: Report focus (Verbatim+Tab), the time and date (Verbatim+F12), the system tray and taskbar items dialog with Left Click, Left Double Click and Right Click (Verbatim+F11), the Alt+Tab switcher's items without their containers, the shell's staging windows taking focus silently, Program Manager's and the taskbar's foreground saying no title, the Windows+X menu, a File Explorer folder window and the Settings app's pages, lists, combo boxes and search suggestions, with the old product's tests from `legacy` where a test of the port does not already cover them: scenarios `speak_time_and_date`, `alt_tab_switcher`, `quick_link_menu`, `explorer_folder_window`, `settings_combo_box_expanded`, `settings_search_suggestions_reentered`; tests `legacy:old/verbatim-app/src/datetime.rs`, `legacy:old/verbatim-core/src/report_focus_tests.rs`. Legacy rows: "Shell staging windows", "File Explorer folder window", "Settings app". Two things here vary with the application's timing, so their scenarios wait for evidence or leave the span out. File Explorer gives its "Working on it..." placeholder the focus for a moment, or not, as a folder loads, before or after the list is entered and, as the window opens, before or after its title. Settings sometimes raises the search box's ControllerFor change twice, about a millisecond apart, as Escape closes the suggestions, and NVDA plays the closing sound for each it receives (`nvda/source/NVDAObjects/behaviors.py`, lines 205 to 236), so the second sound can come before or after the next key is sent.

## Verification

- Recordings and live scenarios for Report title, time and date, Report focus, the shortcut key report, clipboard text, the tray and taskbar lists, File Explorer, Notepad's tabs and status bar, Calculator, Settings, Quick Settings, Open With, Task Manager once UIAccess exists, and Start search after browse mode; the tray lists use transcripts Dickson approves.

## Exit

- The inbox built-ins' scenarios pass against NVDA's reference.
- Every item checked or ruled; each difference from NVDA's speech has its parity entry; the area's NVDA reference runs retired once its NVDA items are built.

## Progress

Out of scope: 0 rows.
