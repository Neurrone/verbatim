# verbatim-gui

The GUI (decision D4): the hidden main frame, the
tray icon and Verbatim menu, the NVDA-style settings dialog, and the
systrayList replica. It runs as one of two GUIs: the old app's, with the
full menu (Settings, then Exit) and its pages, and the rewrite's Core's,
with the exit-only menu, Exit alone, and no pages
([the design](https://github.com/Neurrone/verbatim/blob/main/docs/design/shell-tray-and-sounds.md),
section 4.3). The widgets are wxWidgets, built by a small C++ layer
(`cpp/gui.cpp`) that the crate's build script compiles against static
wxWidgets; Rust keeps `main`, the event loop's lifetime, and every
decision.

Public API:

- `menu()` — the rewrite's Core's GUI, as both ends of its channel, made
  before Core's thread so a post made before the loop runs is taken as it
  starts. `MenuHandle` is Core's thread's end: `show(Placement)` asks for
  the menu and `end()` asks the GUI to end, each a post to the channel
  that wakes the loop. `show` answers `Posted::Taken`, or `Posted::Ended`
  once the loop has returned and dropped its receiver; `end` answers an
  `Ending`, whose `wait(deadline)` is `Ended::Gone` once the GUI has
  carried out the shutdown (the shutdown's token, a sender of a channel
  that carries nothing, is dropped then, and a post refused drops it at
  once) or `Ended::TimedOut` at the deadline. `MenuLoop::run(quit)` runs
  the exit-only GUI on the calling thread, the process's main thread, and
  returns how its loop ended: `LoopEnd::Asked` after `end`'s shutdown, or
  `LoopEnd::Unasked` when it ended without one, such as on a replacing
  instance's `WM_QUIT`; its Exit calls `quit`, a `Quit` closure that
  posts Core's quit. It fails with `GuiError` when wxWidgets cannot start.
- `Placement` — where a menu pops: `CentreOfDesktop`, NVDA's `showGui`,
  which moves the pointer to the desktop window's centre first, for
  Verbatim+V; or `Pointer`, for a click on the tray icon and the control
  plane's `OpenMenu`.
- `GuiCommand` (`ShowMessage`, `ShowMenu(Placement)`, `OpenSettings`,
  `OpenShellItemList(ShellItemKind)`, `Shutdown`) and `GuiEvent`
  (`QuitRequested`; `ShellItemGone` and `ShellItemUnclickable` with the
  name of a tray icon or taskbar button the list dialog could not click,
  and `ShellItemClickFailed` with the name of an item whose place could
  not be read, which the app speaks; and `BlockedByMessageBox`, the settings dialog or
  Exit refused while a modal message box is up, which the app says) — the
  two seams to the application. The GUI never exits the process; Exit
  raises `QuitRequested` and the app decides.
- `GuiHandle::send(command)` — cloneable, callable from any thread;
  sends the command down the GUI's own channel and wakes the event loop,
  which drains the channel on the GUI thread.
- `run_gui(settings_host, theme_host, terminal_host, events, on_ready)` —
  runs the event
  loop on the calling thread (the app calls it from the process main thread); once the
  frame and tray exist, `on_ready` hands out the `GuiHandle`. It returns
  when the loop ends: after `Shutdown`, or when a replacing instance posts
  `WM_QUIT` to the hidden frame's thread. A `Shutdown` that arrives inside
  a nested loop ends that loop: Verbatim's own modal dialog with
  `EndModal`, the popped menu with Win32 `EndMenu`, and each system dialog
  on the GUI thread (a `#32770` window wxWidgets does not own) by a means it
  honours: the Remove Theme confirmation, a task dialog with Yes and No and
  no Cancel, which ignores `WM_CLOSE`, by clicking No with
  `TDM_CLICK_BUTTON`, and an OK-only message box or a file dialog with a
  posted `WM_CLOSE`, which it takes as Cancel; it then schedules the main loop's
  exit, which follows once the nested loops return. It runs once per process; a
  second call fails, since wxWidgets cannot start again after it ends.
- `shell_items` — the system tray and taskbar items the systrayList
  replica lists. `ShellItemsHost` (trait) is how the GUI gets them: its
  `request(kind, ask)` returns at once, and the
  `verbatim_model::responder::Responder` that `ask` holds answers once, on
  another thread, whatever becomes of the request: dropped unanswered
  anywhere, it answers `None`. `ShellAsk::Items` asks for the surface's
  items, answered as the items or `None` for a failure;
  `ShellAsk::Position` asks where an item chosen from an earlier list is
  now, answered as the `ShellCandidates` the outpost found, the buttons
  with its runtime id or name and their positions, with whether the walk
  read every button, or `None` when the request failed.
  `refind(chosen, name_unique, found)` is the decision of which candidate
  is the item: the one with its runtime id, or else the only one with its
  name, taken only when `name_unique` (no other item of the list it was
  chosen from had its name) and the walk was complete, so a click never
  lands on the other of two "Volume" icons when the chosen one has gone.
  `usable_position` is a candidate's rectangle when it is on the screen
  and not empty. The app implements the host by asking the outpost of the
  process that owns the taskbar, which reads the items, or the candidates
  and their positions, within its own application, so the GUI makes no
  UIA connection into the shell's windows
  (`books/dev/src/explanation/design/listener-without-connections.md`, decision 9), and the GUI
  sends a list's outcome down its channel to the GUI thread. `run_gui`
  takes the host. `ShellItemKind` picks the surface (the notification
  area plus the overflow flyout window while visible, or the taskbar with
  the notification area's subtree excluded) and `ShellItem` is a name and
  a UIA runtime id, with no position, both re-exported from
  `verbatim-model`; `center_of` is the click target.

- `ThemeHost` (trait) — what the Theme page needs from the app: the themes
  and sounds folders, the theme the configuration names with its options
  (`configured`), `activate` (make a theme the one speech presents with,
  live, and tell the reducer what it wants fetched), `set_options`,
  `persist` (save the choice), `play`, `speak`, and `play_earcon` for
  previews. The page lists the sound files and reads a sound to play
  directly, through neither `FilesApi` nor the recording, since the GUI is
  not replayed. The app implements it over its configuration store and
  speech manager.
- `TerminalHost` (trait) and `TerminalChange` — what the Terminal page
  needs from the app: `reader_settings`, the reader settings as they are
  now, and `change`, which writes a `TerminalChange` into Core's reader
  settings and saves them. A `TerminalChange` carries the page's four
  values (`report_output`, `full_lines`, `last_lines`,
  `speak_passwords`), and `apply_to` writes them into a
  `ReaderSettings`, leaving the rest alone. The app implements the host
  over its configuration store and the reducer thread.

The private modules:

- `bridge` — the cxx bridge. Rust calls C++ to run the event loop
  (`run_event_loop`), wake it from any thread (`wake_event_loop`, a window
  message posted to the hidden frame, whose window procedure drains the
  channel, guarded by a mutex and the frame's handle, which is cleared at
  shutdown and when the loop ends; a window message because every modal
  loop on the thread dispatches it, a popped menu's and a message box's
  included, whereas wxWidgets' `CallAfter` wakes only through an event
  object its own loop waits on), show and hide the frame, pop the menu as
  its `PopAt` says (`pop_menu`, which for the desktop's centre moves the
  pointer there with `SetCursorPos` and then pops the menu at the
  pointer, NVDA's placement), open, raise, and focus a dialog, read a
  window's native handle, and shut down. The menu is built from the item
  list Rust hands over in `ShellText`, with a separator before Exit when
  an item comes before it. C++ calls methods of the opaque `GuiCore` for
  the frame and menu: `ready`, with whether the tray icon was added and
  the error a refusal left; a
  menu choice; a tray click, from either button, as NVDA binds both to
  `onActivate`; a dialog closing; and the settings and list dialogs, which
  only the old app opens, call methods of the opaque `Pages`, which C++
  asks `GuiCore::pages` for, `Menu::Full`'s alone, the exit-only GUI
  aborting there: a setting change, commit, revert, the Select
  Synthesizer choice, a list dialog button, every control of the Theme
  and Terminal pages. Two pure functions cross too, the key router and
  category cycling. Pages cross as shared structs Rust fills and C++ only
  reads: `SettingsDialog` and its `Category` list, `SpeechPage` and its
  `SettingControl`s, `SynthesizerPicker`, `ListDialog`, and for the Theme
  page `ThemePage` (with its `ThemePrompts`), `ThemeTreeCategory` and
  `ThemeTreeItem`, `IndicationControls`, and `ThemeEdit`, what became of a
  change to an indication; `SettingsCommit`, what became of OK or Apply;
  and for the Terminal page `TerminalPage`. Every
  string crosses resolved, so
  C++ never sees a Fluent message id; text is UTF-8 and C++ converts it
  explicitly, keeping its own narrow literals ASCII. The thread rule is
  enforced by types: every C++ function except `wake_event_loop` is
  declared `unsafe fn`, and Rust calls them only through the safe methods
  of `GuiThread`, a token of the same names that is neither `Send` nor
  `Sync`. `run_gui` makes the one token, by an `unsafe` constructor whose
  contract is being on the GUI thread, before it runs the loop there.
  A panic in a Rust method C++ calls aborts Core, on purpose: cxx aborts
  rather than unwind across the boundary by design, and a panic in GUI
  state should end Core visibly rather than leave it running half-broken.
- `GuiCore` (in `lib.rs`) — the GUI's Rust half. It lives on `run_gui`'s
  or `MenuLoop::run`'s stack for the whole loop and is used only on the
  GUI thread; it keeps the `GuiThread` token, which also keeps it on that
  thread. Its `Menu` says which GUI it is: `Full` with the old app's
  `Pages`, or `ExitOnly` with the `Quit` closure, so the exit-only GUI
  holds no page state and no code path can open a page under it. `ready`
  marks the frame, logs a warning when the tray icon was not added, hands
  the old app its handle, and wakes the loop, which drains what was
  posted before it: the channel both menus have first, which carries
  `ShowMenu` and the shutdown, so a shutdown is carried out before a page
  command posted beside it, which the shut-down GUI then ignores; then the
  old app's pages' channel. The two channels keep no order between them
  otherwise. Exit under
  the full menu raises `QuitRequested`; under the exit-only menu it calls
  `quit`, and a refusal there is logged as a defect, since that GUI shows
  no modal box.
- `pages` — the old app's pages, `Pages`: the settings, theme, terminal
  and shell item hosts, the open pages' models, the old app's events and
  its channel of `PageMessage`s (its `ShowMessage`, `OpenSettings` and
  `OpenShellItemList` commands, the shell's items, a synthesizer switch's
  outcome and a settings answer), with the callbacks the dialogs make.
  It goes when the old app is deleted, with `Menu::Full` and `run_gui`. Menus and
  modal dialogs run nested event loops that call back into it, so every
  method takes `&self`, its state sits in `RefCell`s, and no borrow is
  ever held across a call into C++. Every native modal box the C++ layer
  shows, a message box, a task dialog or the system's file dialog, is
  shown inside a `NativeModal` guard that calls `native_modal_shown` and
  `native_modal_returned`, the latter with the milliseconds it took on the
  steady clock. Both log the box, so a stall of the GUI thread around one
  can be measured in Verbatim's log; the box is counted in the lifecycle
  on that one path, as the `BoxShown` that `native_modal_shown` returns
  and the guard hands back to `native_modal_returned`, so none can be
  shown uncounted or return twice, as NVDA counts every
  box it shows modally, its file dialog included; and its return hides the
  frame when nothing needs it any more, so the last of nested boxes to
  return hides it. wxWidgets' own dialogs (the Select Synthesizer dialog,
  a name prompt) are not counted.
- `lifecycle` — the menu's and dialogs' lifecycle as one tested state
  machine, one stage value (running, with what is open, or shutting
  down) beside the count of boxes up, which is the holders of one shared
  `Rc` beyond the lifecycle's own, each `BoxShown` holding one. The module
  is public and hidden from the documentation only so its `compile_fail`
  doctests can name `BoxShown`. The menu is popped once at a time; the settings dialog and the
  shell item list are singletons, a second request focusing the open one;
  a list request during an enumeration is dropped; while a modal message
  box is up (`ShowMessage`'s, or any the C++ layer shows itself, such as
  the Synthesizer Error, a theme error, the Remove Theme confirmation or
  the Import and Export file dialogs),
  counted since one can open inside another's
  loop, the settings dialog and Exit are refused, each box raised and
  the newest focused before the app says why (`refuse`; the C++ layer
  learns each box's window from a thread hook set while it is made, as
  `wxMessageBox` does not give it), and the menu opens, as
  NVDA refuses them (`docs/parity/system.md`, "A settings file that fails
  to load"); requests and results after shutdown are ignored; and the
  hidden frame is hidden after a popup
  only once neither the menu, an open dialog nor a message box needs it
  as its visible owner.
- `settings` — the settings dialog's model, pure apart from reading the
  host: the categories (Speech, Theme, then Terminal), the Speech page
  generated
  from the host's settings, each control built from its `Setting` and
  the driver's value (a value that does not fit its setting is logged as
  the driver's error and the control shown empty; a setting the speech
  manager parsed as unlabelled is shown by its id), `SpeechControls`, which turns
  a change reported by control index into a setting value (changes from a
  replaced set of controls, identified by a generation number, are
  ignored), the Select Synthesizer choice, which switches only to a
  different synthesizer, and `switch_outcome`, what the dialog is told
  when the switch ends, a failure in NVDA's words.
- `keys` — what a key does in the settings dialog (`route_key`, from the
  key and the focused control, with tests).
- `theme_panel` — the Theme page's model (`ThemePanel`), described below,
  pure apart from the theme files (through `verbatim_config::themes`) and
  its `ThemeHost`; unit tested against a fake host over temporary
  folders.
- `terminal_panel` — the Terminal page's model (`TerminalPanel`),
  described below, pure apart from its `TerminalHost`; unit tested
  against a fake host.
- `list_dialog` — the reusable list dialog component: a title, a
  static label above a single-selection list box around 550 by 250, and a
  configurable row of buttons plus an automatic Cancel. Callers describe
  the dialog as data: `ListDialogSpec` carries items as display strings
  whose index is the opaque payload key, and each `ListDialogButton` is a
  resolved label plus a callback returning a `ButtonVerdict` (close or
  keep open). `split` turns the spec into the model C++ builds and the
  callbacks Rust keeps. Escape and window close dismiss; Enter or a double
  click on a list item triggers the default button; activation only ever
  runs against a selected item. The systrayList replica presents through
  it and the browse phase's elements list will present through the same one.
- `plan` — `accessible_name` strips ampersand mnemonics for accessible names (a
  check box otherwise announces as a bare "check"), `cycle_index`
  implements category wraparound, and `initial_list_selection` picks the
  list dialog's starting selection.
- `tray_list` — the system tray and taskbar items dialog, NVDA's
  systrayList add-on's: the list, its click actions and the pointer moves
  they make.
- `foreground` — taking the foreground for the menu and dialogs, NVDA's
  `prePopup` and `postPopup`.
- `hidden_frame` — the window property that marks the hidden frame.
- `tray` — the tray icon: whether the shell took it, and the warning a
  refusal is logged with.

The tray icon: wxWidgets' `wxTaskBarIcon` adds it with
`Shell_NotifyIconW`, and adds it again whenever the shell broadcasts
`TaskbarCreated`, as Microsoft's taskbar guide asks. `Shell_NotifyIconW`
returns only FALSE on a refusal and documents no cause, so the native
layer reads the thread's last error straight after the call, with
wxWidgets' logging off so that nothing changes it first, and `ready` logs
`tray_icon` beside the readiness line and, on a refusal, a warning with
that error, whether `Shell_TrayWnd` and the shell's window exist, the
`TaskbarCreated` message, the session, the window station, the GUI
thread's desktop and the desktop taking input. The menu still opens by
its gesture without the icon. Limit: GitHub's `windows-11-arm` image
refuses every tray icon. There `Shell_NotifyIconW` returns FALSE with
0x80004005 (`E_FAIL`) with Explorer's taskbar up in the job's own session
(2) and desktop (`WinSta0\Default`), and a probe that is not Verbatim's
was refused the same way for the system's application icon, a fully
transparent icon and no icon, before and after the tests (run
48481872667, 2026-12-10), while the x64 image and the development machine
take all three. So the `ci-arm64` job sets
`VERBATIM_SHELL_REFUSES_TRAY_ICONS`, and the guardian's GUI-loss test
expects that refusal there and the icon everywhere else.

The build: `build/wx.rs` builds wxWidgets 3.3.3's base and core libraries
statically, adapted from wxdragon-sys's recipe: the pinned archive is
downloaded with the `curl.exe` that ships with Windows and its SHA-256
checked, then CMake builds the `wxcore` target against the release C
runtime in `RelWithDebInfo`, with debug information embedded in the
libraries; x64 uses Ninja, ARM64 the Visual Studio generator (with the
ARM64-hosted toolset on an ARM64 machine). The result goes to a fixed
directory, `<root>/3.3.3-<architecture>`, where `<root>` is
`VERBATIM_WX_DIR` or else `wxwidgets` in the main tree's `target`, which its worktrees share; only
the headers, the libraries, and a stamp naming the recipe are kept, and a
lock file serializes concurrent builds. CI caches the directory, keyed on
`build/wx.rs`. `build.rs` then compiles the bridge and `cpp/gui.cpp` with
`cxx_build` and links the libraries.

Implementation notes: the hidden one-by-one frame titled
`verbatim_model::HIDDEN_FRAME_TITLE` ("Verbatim", never localized), which
the single-instance check also reads, is the single-instance rendezvous
and dialog parent. It is stamped, once the GUI
is up, with the `verbatim_model::HIDDEN_FRAME_WINDOW_PROP` window property
(`hidden_frame::mark`, `SetPropW`) and unstamped at shutdown
(`hidden_frame::unmark`, `RemovePropW`) — the marker an outpost reads as a fact of each focus's window and Core
judges, dropping a focus on the frame's own object
([verbatim-core](verbatim-core.md)), so the frame's transit through real focus during the popup dance
below is never spoken as a nameless "Verbatim" window with role unknown.
Closing the frame hides it; only shutdown destroys it. Verbatim+V's menu
and the tray icon's have the same items: Settings and Exit in the old
app, Exit alone in the rewrite's Core.
Showing the menu or a dialog shows the frame, raises it, as NVDA's
`prePopup` does, and forces it to the foreground through the native
window handle, because a popup from a hidden background window never receives
foreground or keyboard focus, and no outpost would ever be watching it
(D9: outposts are per-application, spawned or re-announced by Core's
foreground trigger). `force_foreground` tries `SetForegroundWindow`
directly first, but a gesture that arrived via the control plane (no
physical input, as every E2E test and any future remote session sends)
fails Windows' foreground-lock heuristic outright; a bare `VK_CONTROL` tap
injected first satisfies it, and `AttachThreadInput` remains for when it
does not; Alt is not used, since a lone Alt press activates menu bars.
The frame hides again after the menu closes or the last dialog is
dismissed; when the foreground window is then not visible, or there is
none, the frame is shown and hidden once more
(`foreground::foreground_visible`), as NVDA's `postPopup` does, because a closing dialog makes its owner, the frame, the
foreground just before the frame hides, and the previous application
could then take the foreground with no foreground event.

The settings dialog mirrors NVDA's shape: a labeled single-column report
list of categories on the left, a lazily built page on the right, OK,
Cancel, and Apply buttons, and a title that tracks the active category.
The Speech page is generated from the settings host's descriptors; every
control change applies live, OK and Apply persist, and Cancel reverts.
The page numbers each change it sends and keeps it as outstanding until
the synth thread answers it with the driver's values (`SpeechControls`,
`books/dev/src/explanation/design/ownership.md`); it takes from an answer only the settings with no later change
of its own outstanding, so an older answer never overwrites a newer
request, and when the driver refused or clamped a value, the changed
control snaps back to the driver's value at once (`set_speech_control`,
which sets the widget without reporting a change). NVDA leaves the
control as set; that is a deliberate departure (Dickson, 2026-10-31).
The other controls are not refreshed after a voice change, where NVDA
refreshes them.
Escape and the close box arrive as a click on Cancel. One `wxEVT_CHAR_HOOK`
on the dialog sees every key from every child, the Speech page's controls
included, and asks `keys` what to do: Enter on a button activates that
button, so Enter on Cancel cancels and Enter on Apply applies; Enter on
the synthesizer's name opens Change; Enter elsewhere is OK; Control+Tab and
Control+Shift+Tab change category and Control+S applies, from any control.
Other keys go on to the focused control. The Change button runs the modal
Select Synthesizer dialog. Its OK starts the switch to the chosen
synthesizer and returns at once (`GuiCore::choose_synthesizer`): the GUI
thread never waits for a synthesizer, and the time limit is where the
synthesizer host is waited for ([verbatim-synth-hosted](verbatim-synth-hosted.md)).
The dialog then says "Switching synthesizer" under the list, and stays
open; a second OK meanwhile does nothing. The outcome comes back through
the GUI's channel (`PageMessage::SynthesizerSwitched`) to
`synthesizer_switched` in the C++ layer: on success the generated controls
are destroyed and rebuilt from a fresh page and the dialog closes, so focus
returns to the Change button only once the new synthesizer is active; on
failure NVDA's message box says "Could not load the ... synthesizer.",
titled "Synthesizer Error" (NVDA's `_synthWarningDialog` in
`gui/settingsDialogs.py`), the previous synthesizer stays, and the dialog
stays open, as NVDA's does. Cancel closes the dialog without waiting; a
switch still under way then ends the same way, the message box parented
to the settings dialog. The
dialog has no check list box; one added later needs its own accessible,
and must not notify on toggle itself, since wxWidgets 3.3.2 and later
already do.

The Theme page.
From top to bottom, which is also the tab order: "Theme", a combo box of
the installed themes, the built-in default first (moving through it
applies each theme at once), and last, when the theme the configuration
names is not installed (its folder deleted or renamed, or its manifest
broken), that theme as "<id> (not installed)", selected on opening;
"Description", a read-only multi-line field
with the theme's description, author, and the problems found loading it;
"Sound volume", a slider from 0 to 100 that plays a short tone as it
moves; the "Play sounds during say all" and "Also speak indications that
play a sound" check boxes; "Find", a field filtering the tree; and
"Indications", a tree of the six categories, each item named with its
setting ("link: speech", "spelling error: speech and sound
(textError.wav)", and ", changed" after it when it differs from the
default theme). Beside the tree are the selected indication's "Report as"
(off, speech, sound, speech and sound), "Sound" (none, its tone if it has
one, every WAV file in the theme's folder and the shared sounds, and
"Browse..." to copy a file into the theme), "Words", and "Voice" (default
or one of the theme's voice styles), and the Preview and Reset buttons.
"Sound" is disabled unless the indication plays a sound, and "Words" and
"Voice" unless it is spoken. Choosing a sound plays it, and Space on the
sound choice plays it again. Preview speaks a sample with the indication
in it through the theme (a sample object with the role, state, or
property, misspelled sample text, a capital letter), or reports the event
itself for an event. Along the bottom: "New theme based on this...",
"Rename...", "Import...", "Export...", and "Remove" (asking first, and
disabled for the built-in theme and for the theme the configuration
uses).

Every change applies at once through the host; OK and Apply save the
changed themes and persist the choice and its settings, and Cancel
restores the theme and settings last applied. Whether the configured theme is listed as not installed, and which entry
is selected, are one value (`Selection`), so the list and its selection
cannot disagree. While the configured theme is not installed and selected, the
page shows and speech uses the built-in default theme in its place, as at
startup, its description first says so, and OK and Apply keep the
configured theme as the choice, so only a theme the user chose replaces
it; it leaves the list once another theme is applied (Claude,
2026-11-28). A theme that cannot be saved keeps its changes on the page,
unsaved, and the dialog shows "Failed to save theme" and each reason in a
message box over it, as it shows a synthesizer that could not start; OK
then leaves the dialog open, so a later Apply or OK can save them and
Cancel drops them. The sound choice's options are kept as the controls
last showed them, and a choice is mapped through that list, not one read
from the folders again. File operations act on the
themes folder at once, and Export writes the theme as saved. A change to
an indication of the built-in theme asks for a name (a `ThemeEdit` with
`needs_name`), makes a new theme based on it, and is made there; with the
prompt cancelled, nothing changes. In C++ the page asks Rust for the
page, the tree, and the indication's controls after every change and
updates only what differs (`SetChoice` and `SetValue`), so a focused
control is not rebuilt under the user; the tree is rebuilt only when the
find field changes what it lists, keeping the selected indication. The
rebuild clears the selection through wxWidgets before deleting the items:
deleting the selected item makes the native tree select another, and
wxMSW treats that unrequested change as a click and focuses the tree,
which would take the focus from the find field as the user types. Enter
on any button activates that button (`KeyAction::ActivateFocused`).
Every label is created just before its control, so each control is named
by it; the check boxes carry their names. The dialog title names the
category. A
failed file operation is reported in a message box with
the error worded through Fluent, one message for each `ThemeError` variant.

The Terminal page (`docs/parity/system.md`, "The terminal
settings"). From top to bottom, which is also the tab
order: "Report new output", a check box; "Lines spoken in full" and "Last
lines to speak", sliders from 1 to 10,000 (`MAX_TERMINAL_LINES`) that move by
one with the arrow keys and by ten with Page Up and Page Down, so the
limits cannot be set outside their range; and "Speak passwords typed in
terminals", a check box. Sliders rather than spin controls, because
Verbatim already reads a slider's value as it moves (the Speech page's
rate) and NVDA reads them too. Each slider is named by the label made
just before it, and the check boxes carry their names. A standard
trackbar's MSAA value is its position as a percentage of its range, which
would read 30 lines as 29 on a range from 1, so each slider carries a
`wxAccessible` (`SliderPositionAccessible` in `gui.cpp`) whose value is
its position, leaving everything else to the trackbar's own answers. The page is built
from the reader settings as they are when it is first shown, so a
Verbatim+5 toggle made earlier is shown. Unlike the Speech and Theme
pages, a change here waits for OK, Apply, or Control+S, as in NVDA's
panels; applying writes all four values, as NVDA's panels write every
control on save, so a Verbatim+5 pressed while the dialog is open is
undone by OK if the page still shows the setting on, and Cancel drops
what was not applied, which Core never saw.
The page joins the Control+Tab cycle as the third category.

The systrayList replica: `OpenShellItemList` focuses the existing
dialog when one is open, drops the request when an enumeration is already
in flight, and otherwise starts one; when the results arrive on the GUI
thread, presentation shows and raises the frame as for settings and
builds the dialog through `list_dialog` — a label over the item names with
Left Click, Left Double Click, Right Click, and Cancel, where each click
action closes the dialog and asks the host where the selected item is
now (`ShellAsk::Position`), and on the thread that receives the answer
moves the pointer to the center of that rectangle (`SetCursorPos`) and
injects the matching mouse events (`SendInput`; left down and up, twice
for the double click, right down and up). Icons move when another is
added or removed, so a rectangle recorded when the list was made could
lie under a different icon by then, and the list carries none. An item
`refind` cannot find, or one found off the screen when it was on it as the
list was made (judged once, by `target`), clicks nothing and raises
`GuiEvent::ShellItemGone`, which the app speaks ("Volume is no longer
there"); a request that fails (the outpost timed out, ended or dropped
it), parsed as `Missed::Failed` where its answer arrives, clicks nothing
and raises `GuiEvent::ShellItemClickFailed` ("Could not click Volume, try
again", Dickson, 2026-11-28), so a failed request is never taken for a
missing button; an item found with no rectangle or an empty one, which
the list cannot leave out since it reads no rectangles, clicks nothing
and raises `GuiEvent::ShellItemUnclickable` ("Volume cannot be
clicked"). Each dialog closes through one path in C++, which
destroys it and tells `GuiCore`, and the deferred frame hide
only happens once nothing still needs the frame as its visible owner.
