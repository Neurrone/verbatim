# Focus and announcements

The committed focus's announcements, dialogs, menus, toasts and progress bars, the navigator record and the had-focus mark, and the small parity items.

Rules: [ADR 0001](../../books/dev/src/reference/adr/0001-focus.md), [ADR 0004](../../books/dev/src/reference/adr/0004-focus-validity.md) and [Focus in Core](../../books/dev/src/explanation/design/focus-in-core.md); NVDA's behaviour in [focus and the navigator](../nvda/focus-and-navigator.md).

## The work

### One walk for an MSAA focus

First in this phase, because it changes messages and so the focus recordings.

- [ ] A trial: an MSAA focus is judged and announced from one walk of its ancestors. Today Core walks once to find the focused state on the object or an ancestor (`crates/verbatim-core-rewrite/src/machinery/focus/candidate.rs`), and again at the focus job's turn to read what is announced. NVDA keeps the parents its test finds (`shouldAllowIAccessibleFocusEvent`, in NVDAObjects/IAccessible). Kept only if speech stays the same and it is measurably faster. First compare, in the existing recordings, the role and states each candidate answers with the later read of the same object: a state that changes between the two without an event would be spoken old.

### NVDA's focus and announcements

- [ ] Class `NVDAObjectTextInfo`: text of an object with no text interface: its name, value and description as text. `nvda/source/NVDAObjects/__init__.py:54`.
- [x] Class `InvalidNVDAObject`: the error raised when an object cannot be built. `nvda/source/NVDAObjects/__init__.py:82`.
- [ ] Class `DynamicNVDAObjectType`: Python's run-time composition of overlay classes. `nvda/source/NVDAObjects/__init__.py:89`. not applicable: Python's dynamic overlay classes; on the translation guide's don't-translate list.
- [ ] Class `NVDAObject`: the base object: role, states, name, value, position, ancestry and the default event handlers. `nvda/source/NVDAObjects/__init__.py:207`. Legacy: "Focus announcement".
- [ ] Class `ProgressBar`: progress bar reporting by beep or speech at the setting's interval. `nvda/source/NVDAObjects/behaviors.py:41`. Chosen by 2 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2856 to 2887). Legacy: "Progress bars as Core's asks".
- [x] Class `Dialog`: a dialog's text read when it gains focus. `nvda/source/NVDAObjects/behaviors.py:89`. Chosen by 4 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2847 to 2884). Legacy: "A dialog read once it is shown".
- [ ] Class `InputFieldWithSuggestions`: an input field whose suggestions open and close. `nvda/source/NVDAObjects/behaviors.py:205`. Legacy: "Selection and controlled lists".
- [ ] Class `EditableTextBase`: the base of editable text: typed character and word echo. `nvda/source/NVDAObjects/behaviors.py:239`. Legacy: "Caret keys".
- [ ] Class `EditableTextWithSuggestions`: editable text with suggestions. `nvda/source/NVDAObjects/behaviors.py:317`.
- [ ] Class `EditableText`: editable text with the caret scripts. `nvda/source/NVDAObjects/behaviors.py:323`. Legacy: "Caret keys".
- [ ] Class `EditableTextWithAutoSelectDetection`: editable text whose selection changes are found from caret and text events. `nvda/source/NVDAObjects/behaviors.py:331`. Legacy: "Selecting with Shift".
- [ ] Class `EditableTextWithoutAutoSelectDetection`: editable text whose selection changes are found by the selection scripts. `nvda/source/NVDAObjects/behaviors.py:361`. Legacy: "Selecting with Shift".
- [ ] Class `LiveText`: text watched for changes, new lines spoken (the terminal's loop). `nvda/source/NVDAObjects/behaviors.py:372`. Legacy: "New output and floods".
- [ ] Class `Terminal`: a terminal: live text while focused. `nvda/source/NVDAObjects/behaviors.py:511`. Legacy: "New output and floods".
- [ ] Class `EnhancedTermTypedCharSupport`: terminal typing: characters held and echoed once the terminal shows them. `nvda/source/NVDAObjects/behaviors.py:540`. Legacy: "Typing in terminals".
- [ ] Class `KeyboardHandlerBasedTypedCharSupport`: typed characters taken from the keyboard rather than the application. `nvda/source/NVDAObjects/behaviors.py:622`. Legacy: "Typing in terminals".
- [ ] Class `RowWithFakeNavigation`: a list view row read as a table row, with column and row commands. `nvda/source/NVDAObjects/behaviors.py:713`. Legacy: "Table cells". Traversal: typed-protocol site 18.
- [ ] Class `RowWithoutCellObjects`: a row whose cells are not objects, read by column. `nvda/source/NVDAObjects/behaviors.py:861`. Legacy: "Table cells".
- [ ] Class `_FakeTableCell`: a made-up table cell for a row without cell objects. `nvda/source/NVDAObjects/behaviors.py:913`. Legacy: "Table cells".
- [ ] Class `FocusableUnfocusableContainer`: a focusable container that passes focus to its first child. `nvda/source/NVDAObjects/behaviors.py:971`. Traversal: typed-protocol site 20.
- [ ] Class `ToolTip`: tooltips, spoken when reporting tooltips is on. `nvda/source/NVDAObjects/behaviors.py:985`. Legacy: "Help balloons and progress bars".
- [ ] Class `Notification`: help balloons and toasts, spoken as alerts. `nvda/source/NVDAObjects/behaviors.py:1002`. Legacy: "Help balloons and progress bars".
- [ ] `toggleProgressBarOutput`: Toggles between beeps, speech, beeps and speech, and off, for reporting progress bar updates. `nvda/source/globalCommands.py:3345`.
- [ ] `NVDAObject.event_liveRegionChange`: speaks a live region's changed text. `nvda/source/NVDAObjects/__init__.py:1238`.
- [ ] `NVDAObject.event_typedCharacter`: echoes a typed character and word. `nvda/source/NVDAObjects/__init__.py:1256`. Legacy: "Typed character echo".
- [ ] `NVDAObject.event_selection`: speaks a newly selected item. `nvda/source/NVDAObjects/__init__.py:1314`. Legacy: "Selection and controlled lists".
- [ ] `NVDAObject.event_stateChange`: speaks a changed state. `nvda/source/NVDAObjects/__init__.py:1341`. Legacy: "State changes".
- [x] `NVDAObject.event_focusEntered`: speaks a container the focus entered. `nvda/source/NVDAObjects/__init__.py:1358`. Legacy: "Focus ancestry and window on switching". Traversal: typed-protocol site 2.
- [ ] `NVDAObject.event_loseFocus`: ends what was kept for the focus that left. `nvda/source/NVDAObjects/__init__.py:1374`.
- [ ] `NVDAObject.event_focusExited`: a container the focus left. `nvda/source/NVDAObjects/__init__.py:1378`. Missing: the event itself, raised for each ancestor the focus left, innermost first (`nvda/source/api.py:191`), which Excel's tables need.
- [x] `NVDAObject.event_foreground`: speaks the new foreground window. `nvda/source/NVDAObjects/__init__.py:1382`. Legacy: "Focus ancestry and window on switching".
- [ ] `NVDAObject.event_becomeNavigatorObject`: runs when the object becomes the navigator. `nvda/source/NVDAObjects/__init__.py:1390`.
- [ ] `NVDAObject.event_valueChange`: speaks a changed value. `nvda/source/NVDAObjects/__init__.py:1403`. Legacy: "Value changes and sliders".
- [ ] `NVDAObject.event_nameChange`: speaks a changed name. `nvda/source/NVDAObjects/__init__.py:1409`. Legacy: "Focus announcement".
- [ ] `NVDAObject.event_descriptionChange`: speaks a changed description. `nvda/source/NVDAObjects/__init__.py:1415`. Legacy: "Focus announcement".
- [x] `NVDAObject.event_controllerForChange`: notices a change of the element it controls. `nvda/source/NVDAObjects/__init__.py:1421`. Legacy: "Selection and controlled lists".
- [ ] `ProgressBar.event_valueChange`: speaks a changed value. `nvda/source/NVDAObjects/behaviors.py:44`. Legacy: "Value changes and sliders".
- [ ] `InputFieldWithSuggestions.event_suggestionsOpened`: suggestions opened (sound or speech). `nvda/source/NVDAObjects/behaviors.py:212`. Legacy: "Themes and sounds" (suggestion sounds).
- [ ] `InputFieldWithSuggestions.event_suggestionsClosed`: suggestions closed (sound). `nvda/source/NVDAObjects/behaviors.py:223`. Legacy: "Themes and sounds" (suggestion sounds).
- [ ] `InputFieldWithSuggestions.event_controllerForChange`: notices a change of the element it controls. `nvda/source/NVDAObjects/behaviors.py:231`. Legacy: "Selection and controlled lists".
- [ ] `ToolTip.event_show`: speaks a shown tooltip or balloon. `nvda/source/NVDAObjects/behaviors.py:992`. Legacy: "Help balloons and progress bars".
- [ ] `Notification.event_alert`: speaks an alert. `nvda/source/NVDAObjects/behaviors.py:1008`. Legacy: "Help balloons and progress bars".
- [ ] Setting `presentation.reportKeyboardShortcuts`, `boolean(default=true)`. `nvda/source/config/configSpec.py:136`. port: object presentation. Generated.
- [ ] Setting `presentation.reportObjectPositionInformation`, `boolean(default=true)`. `nvda/source/config/configSpec.py:137`. port: object presentation. Generated.
- [ ] Setting `presentation.guessObjectPositionInformationWhenUnavailable`, `boolean(default=false)`. `nvda/source/config/configSpec.py:138`. port: object presentation. Traversal: typed-protocol site 22. Generated.
- [ ] Setting `presentation.reportMultiSelect`, `boolean(default=false)`. `nvda/source/config/configSpec.py:139`. port: object presentation. Generated.
- [ ] Setting `presentation.reportTooltips`, `boolean(default=false)`. `nvda/source/config/configSpec.py:140`. port: object presentation. Generated.
- [ ] Setting `presentation.reportHelpBalloons`, `boolean(default=true)`. `nvda/source/config/configSpec.py:141`. port: object presentation. Generated.
- [ ] Setting `presentation.reportObjectDescriptions`, `boolean(default=True)`. `nvda/source/config/configSpec.py:142`. port: object presentation. Generated.
- [ ] Setting `presentation.reportDynamicContentChanges`, `boolean(default=True)`. `nvda/source/config/configSpec.py:143`. port: object presentation. Legacy: "Report new output". Generated.
- [ ] Setting `presentation.reportAutoSuggestionsWithSound`, `boolean(default=True)`. `nvda/source/config/configSpec.py:144`. covered: audio themes' sounds. Legacy: "Themes and sounds". Generated.
- [ ] Setting `presentation/progressBarUpdates.reportBackgroundProgressBars`, `boolean(default=false)`. `nvda/source/config/configSpec.py:146`. port: progress bars. Legacy: "A value change accepted by the background setting". Generated.
- [ ] Setting `presentation/progressBarUpdates.progressBarOutputMode`, `string(default="beep")`. `nvda/source/config/configSpec.py:148`. port: progress bars. Generated.
- [ ] Setting `presentation/progressBarUpdates.speechPercentageInterval`, `integer(default=10)`. `nvda/source/config/configSpec.py:149`. port: progress bars. Generated.
- [ ] Setting `presentation/progressBarUpdates.beepPercentageInterval`, `integer(default=1)`. `nvda/source/config/configSpec.py:150`. covered: audio themes' sounds. Legacy: "Themes and sounds". Generated.
- [ ] Setting `presentation/progressBarUpdates.beepMinHZ`, `integer(default=110)`. `nvda/source/config/configSpec.py:151`. covered: audio themes' sounds. Legacy: "Themes and sounds". Generated.
- [x] Setting `featureFlag.cancelExpiredFocusSpeech`, `integer(0, 2, default=0)`. `nvda/source/config/configSpec.py:370`. port: dropping stale focus speech; its settings-file key, `drop_stale_focus_speech`, is an on/off key, on by default. Generated.

### Verbatim's work

- [ ] A slow application's UI Automation focus no longer replaces a newer one. Today, when an application stops answering during the last reads of its focus and the user moves to another, the new focus is announced, then cut off by the old one, and commands act on the old one. The last queued focus keeps a UI Automation focus's event time and refuses an older one (`crates/verbatim-core-rewrite/src/machinery/queue/last_focus/arrival.rs`), comparing with no MSAA focus, as NVDA. This qualifies ADR 0001's "no report is ordered by stamps", so Dickson sees it before it is built; [windows and processes](../parity/windows-and-processes.md), "A window and its content in two processes", is corrected with it.
- [ ] Repeated focus events on one element no longer re-read every kept copy of it. One press of Alt made 472 reads of the keyboard focus, and the next focus in that application can be spoken up to about 80 ms late. The listener reads each copy it keeps (`crates/verbatim-reader-rules-rewrite/src/event/check.rs`), where NVDA reads only its last queued focus; Core sends it the existing bare held view when a step drops one of its focus tokens, so the copy is released. ADR 0007's line that ties that message to the window gains this use.
- [ ] The navigator apart from the focus, NVDA's navigator object (`nvda/source/api.py:189` to 190 and 317 to 334), and the had-focus mark, `WAS_GAIN_FOCUS_OBJ_ATTR_NAME` (`nvda/source/eventHandler.py:196` to 211 and 234 to 235), both shaped in [the state plan](../porting/state.md). The review position's object is kept apart from the navigator (`nvda/source/api.py:275` to 278); say-all's `updateCaret` moves both to the line it reads (`nvda/source/speech/sayAll.py:436` to 437); the lock saves the navigator. The had-focus mark keeps speech about the navigator, spoken with reason `FOCUS` (`nvda/source/globalCommands.py:1683`).
- [ ] Dropping stale speech keeps the announcement of a focus with no identity while it is the focus or its ancestor, as NVDA's `_checkIfValid` judges by `==` (`nvda/source/eventHandler.py:208` to 218): the utterance's subject keeps its node, judged with `IsOneOf` or the ancestry's kept nodes. Asking at the commit crosses to another process, so it has a short design first.
- [ ] The menu-item exception to dropping stale speech walks the item's parents live at the commit, as NVDA's `isMenuItemOfCurrentFocus` does (`nvda/source/eventHandler.py:216`), rather than judging the ancestry as of the item's commit; a check or radio menu item counts by its IAccessible2 role, which NVDA prefers, once the IAccessible2 backend reads it. Traversal: typed-protocol site 13.
- [ ] Progress bars have one owner: Core asks, the listener tells, and a background application's bar is asked for only with the background setting on. ADR 0001's "each window has one backend verdict" names the listener's verdict for bars. Spoken progress comes every 10 percent, as NVDA's does.
- [ ] Background progress bar reporting with its setting, off by default as NVDA's.
- [ ] A dialog's text is gathered again after a visit to a window that raised no focus. Traversal: typed-protocol site 4, `nvda/source/NVDAObjects/behaviors.py:92`.
- [x] A fake focus after a menu or the task switcher ends is spoken once, also when the real focus's read outlasts the 50 ms grace.
- [ ] A UI Automation menu opening while a focus is pending is judged at its turn, counting only accepted focuses as NVDA does (`nvda/source/UIAHandler/__init__.py`).
- [ ] Entering a top-level window without a system menu through an ancestor walk says the window, as NVDA's `objectInForeground` does.
- [x] A changed description equal to the name is spoken, as NVDA speaks it ([NVDA's speech](../nvda/speech.md)).
- [ ] A focus read on request carries the application and the Alt state, so the Alt+Tab switcher's rule applies to it.
- [ ] NVDA's speech for the edge cases of MSAA object equality, captured once against mockapp's `object_equality.json` fixture.
- [ ] Toasts read from UI Automation's window-opened event, and NVDA's rule dropping MSAA alert and show events from native UI Automation windows. The `toast` scenario turns Do Not Disturb off for its run and restores what it found.
- [ ] Selection in a list the focus controls, checked against live NVDA: a stale selection after a second replacement of the list, a selection in a second controlled element, and one raised on the controlled list itself ([changes and selection](../parity/changes-and-selection.md), "Selection in a list the focus controls"). Traversal: typed-protocol site 28, `nvda/source/NVDAObjects/__init__.py:1314`.
- [ ] Table cells: header texts, spans and a cell's coordinates text, with an unchanged row or column within one table left out ([focus announcement](../parity/focus-announcement.md), "Table cell coordinates"), which brings back the table a cell is in, removed from a cell's read on 2026-12-19. Traversal: typed-protocol site 21, `nvda/source/NVDAObjects/IAccessible/__init__.py:1713`.
- [ ] A hung window's ghost coming to the front plays the "not responding" sound once, where NVDA plays none, and nothing is said on its release ([focus events](../parity/focus-events.md), "Reads of the focus NVDA makes itself"); the ghost is world data a recording captures. Tested live, since a ghost needs a real foreground desktop, also where the ghost comes to the front while the focus listener's read of the focus waits, which is told as its hung window's hang, once. Once the ghost is destroyed, a plain window committed from it stays the focus with no name and the invisible state, and Report focus says "window invisible" (Dickson, 2026-11-19).
- [ ] File Explorer's checks in its recordings: the listener's first nearest-window lookup on a busy File Explorer measured on GitHub's runner; an item's window title lagging its folder; a late focus on the `DirectUIHWND` pane, captured with NVDA first if heard.
- [x] An MSAA focus's `accFocus` asked again until it answers the same object, as NVDA's focus handling does (`nvda/source/IAccessibleHandler/__init__.py:746`).
- [x] A run of MSAA focus events that another kind of event ends handled as NVDA's event pump does, the newest first until one is valid (`nvda/source/IAccessibleHandler/__init__.py:1064`).
- [x] Foreground events for Program Manager and the taskbar's window dropped by class, so returning to the desktop does not say "Program Manager" (`nvda/source/IAccessibleHandler/internalWinEventHandler.py:166`).
- [ ] "selected" left unsaid on a selectable item that is its container's only selected item, the count from UI Automation's `ItemCount` (`nvda/source/speech/speech.py:812`, `nvda/source/NVDAObjects/UIA/__init__.py:1718`).
- [ ] A UI Automation element's read-only state taken from its text pattern's document range when it does not support `ValueIsReadOnly` (`nvda/source/NVDAObjects/UIA/__init__.py:2106`).
- [ ] Notepad's window said again when its title changes to the file it opened, and the tab that takes a closed tab's place said.
- [ ] Switching virtual desktops speaks the new desktop's name, as NVDA does. A scenario must first keep the harness's own windows from moving with the desktop.

### Documents

- [ ] `legacy:books/dev/src/explanation/design/focus.md` and `focus-validity.md` rewritten over the committed focus.

### The old product's features

- [ ] The outpost's own element by runtime ids, ADR 0001's route, not built today (`TODO(port)` in `crates/verbatim-core-rewrite/src/machinery/focus.rs`). Today a focus whose focused-element read names another element, or whose focus moved on before that read, is committed unfound: spoken without its text, and its caret keys pass to the application unspoken (`crates/verbatim-core-rewrite/src/features/editable_text.rs`). The pending parity entry "Text on focus" in [focus announcement](../parity/focus-announcement.md) gains the silent caret keys; its Start search results example cites no recording. Dickson's rulings of 2026-12-20: the focused-element read stays first and the walk runs only when it gives no node of the event's element, provided the speech is the same; the walk is its own step kind, `UiaDescendantByRuntimeIds`, its input `RuntimeIdPath`, answered only with a UI Automation node or a miss; how the outpost searches (one remote operation with a measured bound, paused and resumed by Core as `Subtree` is, or `FindFirstBuildCache` on each level's children by a runtime-id condition, on which Microsoft's documentation is silent) is decided by an API matrix measurement on a 10,000-row mockapp list. Open before the build: whether UI Automation's window proxy, answered under the new-connection fault (`books/dev/src/reference/uia-bugs.md`), has the window's own runtime id, settled by a `uia-facts` case, since a match would let the proxy be taken as the focus by either read; and ADR 0001's report-first split for a focus with no text, recommended deferred. The same search finds a dialog that is an element inside another element's window, whose text is never spoken today: Core looks for a dialog the listener read only as its window's own element (`text_of`, `machinery/focus/dialogs.rs`, `NotTheWindows`), so the design takes an ancestor as the target as well as the focus, and one real dialog is captured first.
- [ ] Core's start-up and fake-focus reads take the application's focused element with no event to compare it with, and `GetFocusedElement` answers for the whole desktop: when the focus moves to another program between Core's read of the focus window and the outpost's read, the first program's outpost holds the second's element, against ADR 0001's own-process rule, and the focus detaches when that outpost ends. The read refuses a node whose window is not the asked program's, and the next focus event delivers it.
- [ ] Whether a focused element that is not native is dropped at start-up, as NVDA's `UIA` object does (`nvda/source/NVDAObjects/UIA/__init__.py:1545`), where Core judges only the shell's focus window.
- [ ] A UI Automation focus whose runtime id cannot be read is committed unfound and its text never read; checked against NVDA, which builds its object from the event's sender.
- [x] Notepad's document said twice in full when its window's own focus comes between two focuses on the document as it opens. Closed: the behaviour is approved in [focus events](../parity/focus-events.md), "A window's own focus after a focus inside it".
- [ ] A possible parity difference, not yet recorded: Core takes two nodes with the same window as one container whichever interface read them (`crates/verbatim-model/src/tree.rs`, the node's `window` field), while NVDA's `NVDAObject.__eq__` holds two objects of different types unequal (`nvda/source/NVDAObjects/__init__.py:397` to 403), so a UI Automation object and an MSAA object for one window are two containers and NVDA may announce the container again. Confirmed with a recording before anything is decided.
- [ ] Re-add: Focus and the foreground as the old product tested them: acceptance, duplicates, retakes, validity, menus, an owned dialog across processes, the input desktop and focus speech, with the old product's tests from `legacy` where a test of the port does not already cover them: scenarios `second_application_and_verbatim_menu`, `twin_item_at_a_deleted_items_ids`, `owned_dialog_across_processes`, `measure_focus_windows_terminal`, `measure_focus_windows_terminal_tabs`, `measure_focus_text_box`, `measure_focus_new_application`, `measure_focus_return`, `measure_focus_return_retitled`, `measure_focus_flood`; tests `legacy:old/verbatim-core/tests/desk/mod.rs`, `legacy:old/verbatim-core/tests/foreground.rs`, `legacy:old/verbatim-core/tests/reduce.rs`, `legacy:old/verbatim-core/tests/replay_fixture.rs`, `legacy:old/verbatim-core/tests/replay_validity.rs`, `legacy:old/verbatim-core/src/focus/acceptance.rs`, `legacy:old/verbatim-core/src/focus/backend.rs`, `legacy:old/verbatim-core/src/focus/duplicate.rs`, `legacy:old/verbatim-core/src/focus/follow_tests.rs`, `legacy:old/verbatim-core/src/focus/identity_tests.rs`, `legacy:old/verbatim-core/src/focus/menus_tests.rs`, `legacy:old/verbatim-core/src/focus/plain_tests.rs`, `legacy:old/verbatim-core/src/focus/retake_tests.rs`, `legacy:old/verbatim-core/src/focus/validity_tests.rs`, `legacy:old/verbatim-core/src/focus/versions_tests.rs`, `legacy:old/verbatim-core/src/focus_rules.rs`, `legacy:old/verbatim-core/src/focus_speech_tests.rs`, `legacy:old/verbatim-core/src/foreground.rs`, `legacy:old/verbatim-core/src/input_desktop_tests.rs`, `legacy:old/verbatim-core/src/outside_tests.rs`, `legacy:old/verbatim-listener-logic/src/foreground.rs`, `legacy:old/verbatim-outpost/src/outpost/focus_path.rs`, `legacy:old/verbatim-reader-rules/src/dialog.rs`, `legacy:old/verbatim-core/tests/fixtures`, `legacy:old/verbatim-core/tests/fixtures/recordings`, `legacy:old/verbatim-core/tests/fixtures/run_dialog_tab`. Not brought back: the read of a hidden dialog postponed to its show, with `shown_tests.rs` and the `hidden_dialog` fixtures, since a hidden dialog is read at its focus's turn as NVDA reads it ([focus context](../parity/focus-context.md)).
- [ ] Re-add: Announcements as the old product had them: MSAA alerts, UI Automation notifications, selections and a list the focus controls, shown elements, toasts, the focus read again at the return to the user's desktop, the virtual desktop's name, suggestions' opened and closed sounds, progress bars' tones in the foreground and, with the setting, the background, table cell coordinates, a combo box's expansion, and the session's lock state told to Core, with the old product's tests from `legacy` where a test of the port does not already cover them: scenarios `toast`, `foreground_progress_bar`, `background_progress_bar`, `background_progress_bar_off`, `controlled_list_selections`, `table_cells`; tests `legacy:old/verbatim-core/tests/replay_announcements.rs`, `legacy:old/verbatim-core/src/announcements/tests.rs`, `legacy:old/verbatim-core/src/changes_tests.rs`, `legacy:old/verbatim-core/src/progress_tests.rs`. Legacy rows: "Combo box opened", "A foreground UIA progress bar that is not the focus", "The desktop's return and the virtual desktop's name".

## Verification

- Scenarios in File Explorer, the Settings app, System Information's tree, a Windows Forms dialog and the Alt+Tab switcher: menus, dialogs, toasts, progress bars, state and value changes, selection and table cells.

## Exit

- The focus scenarios match NVDA's reference.
- Every item checked or ruled; each difference from NVDA's speech has its parity entry; the area's NVDA reference runs retired once its NVDA items are built.

## Progress

Out of scope: 0 rows.
