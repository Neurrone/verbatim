# Product

The product phase rebuilds today's Verbatim on the skeleton, area by area against NVDA: focus and announcements; text and editing over the text interface; review and navigation, with the review key; say-all; terminals, with terminal reading in Core and terminal output; keys, with Core's key line sending the held caret key (Dickson, 2026-12-04); the speech and audio pipeline as one root; hung and flooding applications; outpost retirement; the settings everyday use needs; the small parity items; and the security fixes that need no phase of their own. At its end Verbatim does everything today's product does, with every NVDA behaviour in these areas ported or ruled. It depends on the [skeleton](skeleton.md).

## Rules that apply

- [The porting guide](../porting/readme.md): how each NVDA pattern is written in Verbatim, the planned records, and the rules every port follows; read it before porting any item.
- [The state plan](../porting/state.md): the planned records this phase builds (the committed focus with each line entry's behaviours and their facts, the navigator, the start marker, say-all, menus, the typed word, `Application` with its hung windows, terminals and progress bars, `Foreground`, `Keys`' strokes, the speech process and the settings); a record the plan lacks is shaped there first.
- [The rewrite's design](../design/rewrite/design.md), above all "Core's state", "Core's queue and its async rules", "What Core may ask", "Verification, end to end", "What lives in Core and what in extensions" and "Source organization".
- [ADR 0007, the rewrite](../../books/dev/src/reference/adr/0007-the-rewrite.md): "Where state lives", "Input handled out of turn", "The speech process", "How the source is organized" and "Verification".
- [ADR 0002](../../books/dev/src/reference/adr/0002-no-screen-reader-per-outpost.md): Core stays the one judge of keys and focus.
- The borderline commands (review, navigation, status bar, say-all, caret report) stay in Core, their placement decided later (Dickson, 2026-12-03).
- Every existing feature is kept unless Dickson authorizes its removal.
- [The testing standard](../../books/dev/src/reference/testing.md) for every test.

## Designs needed before building

A design comes first only for complex work beyond NVDA; a straight port follows the porting guide with no design (design.md, "How the port is run"). The text interface's design is the skeleton's. This phase's designs:

- Terminals: the rebuild on NVDA's loop, starting from [the terminal rebuild study](../design/terminal-rebuild.md) and [the terminal model](../../books/dev/src/explanation/design/terminal-model.md), with its state table, one adversarial review and Dickson's approval. It must decide the `owed` field's shape (Claude's), and how the monitor learns that one Windows Terminal tab has ended, since a terminal's model is dropped when its terminal ends (Dickson, 2026-12-04) and no message says a tab closed.
- Keys: every caret and editing key beyond the prototype's one, on the prototype's form, where Core's process sends every key: the hook holds a caret key, Core reads the caret, Core's key line sends the key and Core asks the watch, with the hook's 150 ms release covering every case (Dickson, 2026-12-04; skeleton phase, "The prototype").
- The speech process as one root: one record per utterance, one form of cancel, the interrupt-and-resume priority, and say-all's resumption.
- Outpost retirement: the supervisor root's states for retirement on evidence, backoff and the listener's restart.

Decided: the integrity guard on held keys stays for standard users, since a standard user's UIAccess program runs at medium integrity and cannot reach elevated windows, as Microsoft documents and as holds for NVDA (Dickson, 2026-12-03).

Decisions waiting for Dickson:

- Terminals: removing exact skip counts and memory across focus changes; reading only the last two screens; the two edge differences from NVDA (a read begun before a key and answered after it is spoken; a read out when the focus moves is dropped).
- Terminals: whether a key's ownership of output rests on firmer evidence than its time window, given a program's status row redrawn within 300 ms of a silent key is spoken ahead of the queued output ([the evidence](../../experiments/a-redraw-in-a-keys-window-is-spoken-as-its-answer/readme.md)); and Windows Terminal's typed "." shown 472 ms late, read as output and spoken "." rather than echoed "dot" (Claude, 2026-11-04, pending Dickson's acceptance).
- Speech: the size of a long utterance's piece, a latency budget; what Verbatim does when the first OneCore activation after logon passes the synthesizer host's ten-second hang bound.
- The lock and logon screens, a trust boundary: their placement waits for Dickson (Dickson, 2026-12-03).
- Every new settings-file key, a public contract; `[reader] caret_move_timeout_ms` is approved (Dickson, 2026-11-19).

## The work

The areas, in the order their prerequisites land (Dickson, 2026-12-06), each with its lane ([the roadmap](../roadmap.md), "Lanes and schedule") and what its old code on the `pre-rewrite` tag is: "reuse after check" for code kept once it passes the check the skeleton's "Kept after a check" describes, "reference only" for code read for its rules and written again. Verbatim's own features go with the area each belongs to.

- Event intake, with applications and sleep mode: the Core lane, after the skeleton's live focus. Reference only: the old listener's NVDA-matched WinEvent filters.
- MSAA, UI Automation and window objects: the Core lane, after the Windows `Platform`. Reuse after check: the object maps in `verbatim-ia2` and `verbatim-uia`.
- Focus and announcements, with dialogs: the Core lane, after the objects. Reference only: old Core's announcements, changes, progress bars and focus rules, and the old reader rules' dialog text.
- Text and editing, on the text interface's product half: the Core lane, after the prototype's half. Reuse after check: old Core's pure text functions, `verbatim-text`'s segmentation, and the text calls in `verbatim-ia2` and `verbatim-uia-rops`. Reference only: old Core's editing.
- Native lists, trees and tables: the Core lane, after window-message text and MSAA objects. Reuse after check: `verbatim-ia2`'s list view. Reference only: old Core's details.
- Review and navigation, with the review key: the Core lane, after the text interface's product half and the navigator's record, which the state plan shapes first. Reference only: old Core's review text and navigator.
- Say-all: the Core lane, after the speech process with say-all's resumption. Reference only: old Core's say-all.
- Keys and typing: the Core lane, after the keys design. Reuse after check: `verbatim-input` and `verbatim-input-windows`.
- Terminals, with terminal output: the Core lane, after the terminal monitor (the skeleton's records) and the keys design. Reference only: `verbatim-text`'s terminal reading, for the kept features; today's row model is not reused.
- Speech and audio, the speech process as one root: the Windows lane, after the skeleton wires in today's `verbatim-speech`. Reuse after check: the audio, WASAPI and synthesizer crates, and speech's driver contract, escapes and theme presenter. Reference only: speech's manager.
- Hung and flooding applications, and outpost retirement: the Windows lane, after the supervisor's root. Reuse after check: the supervisor's process launch. Reference only: its retirement and old Core's supervisor policy.
- Verbatim's own windows and the settings everyday use needs: the Windows lane, after the live shells. Reuse after check: `verbatim-gui` and `verbatim-config`.
- Security: the Windows lane, after containment. Reuse after check: `verbatim-process` and `verbatim-control`.
- Small parity items: the Core lane, after review.

### NVDA's behaviour

Generated from the port list. Each item names NVDA's source, its disposition and where Verbatim has it today; "Verbatim has it" names today's `pre-rewrite` feature, which this phase rebuilds.

#### Event intake

- [ ] Event `desktopSwitch` from WinEvents: EVENT_SYSTEM_DESKTOPSWITCH raises `event_desktopSwitch`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:35`. Core: event intake (hot path). Verbatim has it: test-coverage "The secure desktop and the lock state".
- [ ] Event `alert` from WinEvents: EVENT_SYSTEM_ALERT raises `event_alert`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:37`. Core: event intake (hot path). Verbatim has it: test-coverage "Help balloons and progress bars".
- [ ] Event `menuStart` from WinEvents: EVENT_SYSTEM_MENUSTART raises `event_menuStart`; EVENT_SYSTEM_MENUPOPUPSTART raises `event_menuStart`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:38`, `nvda/source/IAccessibleHandler/internalWinEventHandler.py:40`. Core: event intake (hot path). Verbatim has it: test-coverage "Menus".
- [ ] Event `menuEnd` from WinEvents: EVENT_SYSTEM_MENUEND raises `event_menuEnd`; EVENT_SYSTEM_MENUPOPUPEND raises `event_menuEnd`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:39`, `nvda/source/IAccessibleHandler/internalWinEventHandler.py:41`. Core: event intake (hot path). Verbatim has it: test-coverage "Menus".
- [ ] Event `scrollingStart` from WinEvents: EVENT_SYSTEM_SCROLLINGSTART raises `event_scrollingStart`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:42`. Core: event intake (hot path). Not in Verbatim yet.
- [ ] Event `switchEnd` from WinEvents: EVENT_SYSTEM_SWITCHEND raises `event_switchEnd`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:44`. Core: event intake (hot path). Verbatim has it: test-coverage "Alt+Tab switcher".
- [ ] Event `show` from WinEvents: EVENT_OBJECT_SHOW raises `event_show`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:46`. Core: event intake (hot path). Verbatim has it: test-coverage "Help balloons and progress bars".
- [ ] Event `hide` from WinEvents: EVENT_OBJECT_HIDE raises `event_hide`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:47`. Core: event intake (hot path). Not in Verbatim yet.
- [ ] Event `destroy` from WinEvents: EVENT_OBJECT_DESTROY raises `event_destroy`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:48`. Core: event intake (hot path). Not in Verbatim yet.
- [ ] Event `descriptionChange` from WinEvents: EVENT_OBJECT_DESCRIPTIONCHANGE raises `event_descriptionChange`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:49`. Core: event intake (hot path). Verbatim has it: test-coverage "Focus announcement".
- [ ] Event `locationChange` from WinEvents: EVENT_OBJECT_LOCATIONCHANGE raises `event_locationChange`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:50`. Core: event intake (hot path). Not in Verbatim yet.
- [ ] Event `nameChange` from WinEvents: EVENT_OBJECT_NAMECHANGE raises `event_nameChange`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:51`. Core: event intake (hot path). Verbatim has it: test-coverage "Focus announcement".
- [ ] Event `selection` from WinEvents: EVENT_OBJECT_SELECTION raises `event_selection`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:52`. Core: event intake (hot path). Verbatim has it: test-coverage "Selection and controlled lists".
- [ ] Event `selectionAdd` from WinEvents: EVENT_OBJECT_SELECTIONADD raises `event_selectionAdd`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:53`. Core: event intake (hot path). Not in Verbatim yet.
- [ ] Event `selectionRemove` from WinEvents: EVENT_OBJECT_SELECTIONREMOVE raises `event_selectionRemove`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:54`. Core: event intake (hot path). Not in Verbatim yet.
- [ ] Event `selectionWithIn` from WinEvents: EVENT_OBJECT_SELECTIONWITHIN raises `event_selectionWithIn`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:55`. Core: event intake (hot path). Not in Verbatim yet.
- [ ] Event `stateChange` from WinEvents: EVENT_OBJECT_STATECHANGE raises `event_stateChange`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:56`. Core: event intake (hot path). Verbatim has it: test-coverage "State changes".
- [ ] Event `valueChange` from WinEvents: EVENT_OBJECT_VALUECHANGE raises `event_valueChange`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:57`. Core: event intake (hot path). Verbatim has it: test-coverage "Value changes and sliders".
- [ ] Event `caret` from WinEvents: IA2_EVENT_TEXT_CARET_MOVED raises `event_caret`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:59`. Core: event intake (hot path). Verbatim has it: test-coverage "Caret keys".
- [ ] Event `liveRegionChange` from UIAEvent: UIA_LiveRegionChangedEventId raises `event_liveRegionChange`. `nvda/source/UIAHandler/__init__.py:259`. Core: event intake (hot path). Not in Verbatim yet.
- [ ] Event `UIA_elementSelected` from UIAEvent: UIA_SelectionItem_ElementSelectedEventId raises `event_UIA_elementSelected`. `nvda/source/UIAHandler/__init__.py:260`. Core: event intake (hot path). Verbatim has it: test-coverage "Selection and controlled lists".
- [ ] Event `gainFocus` from UIAEvent: UIA_MenuOpenedEventId raises `event_gainFocus`. `nvda/source/UIAHandler/__init__.py:261`. Core: event intake (hot path). Verbatim has it: test-coverage "Focus announcement".
- [ ] Event `stateChange` from UIAEvent: UIA_SelectionItem_ElementAddedToSelectionEventId raises `event_stateChange`; UIA_SelectionItem_ElementRemovedFromSelectionEventId raises `event_stateChange`; UIA_Drag_DragStartEventId raises `event_stateChange`; UIA_Drag_DragCancelEventId raises `event_stateChange`; UIA_Drag_DragCompleteEventId raises `event_stateChange`. `nvda/source/UIAHandler/__init__.py:262`, `nvda/source/UIAHandler/__init__.py:263`, `nvda/source/UIAHandler/__init__.py:271`, `nvda/source/UIAHandler/__init__.py:272`, `nvda/source/UIAHandler/__init__.py:273`. Core: event intake (hot path). Verbatim has it: test-coverage "State changes".
- [ ] Event `UIA_toolTipOpened` from UIAEvent: UIA_ToolTipOpenedEventId raises `event_UIA_toolTipOpened`. `nvda/source/UIAHandler/__init__.py:265`. Core: event intake (hot path). Not in Verbatim yet.
- [ ] Event `UIA_window_windowOpen` from UIAEvent: UIA_Window_WindowOpenedEventId raises `event_UIA_window_windowOpen`. `nvda/source/UIAHandler/__init__.py:268`. Core: event intake (hot path). Verbatim has it: test-coverage "Toasts".
- [ ] Event `UIA_systemAlert` from UIAEvent: UIA_SystemAlertEventId raises `event_UIA_systemAlert`. `nvda/source/UIAHandler/__init__.py:269`. Core: event intake (hot path). Not in Verbatim yet.
- [ ] Event `UIA_layoutInvalidated` from UIAEvent: UIA_LayoutInvalidatedEventId raises `event_UIA_layoutInvalidated`. `nvda/source/UIAHandler/__init__.py:270`. Core: event intake (hot path). Not in Verbatim yet.
- [ ] Event `nameChange` from UIAProperty: UIA_NamePropertyId raises `event_nameChange`. `nvda/source/UIAHandler/__init__.py:228`. Core: event intake (hot path). Verbatim has it: test-coverage "Focus announcement".
- [ ] Event `descriptionChange` from UIAProperty: UIA_HelpTextPropertyId raises `event_descriptionChange`. `nvda/source/UIAHandler/__init__.py:229`. Core: event intake (hot path). Verbatim has it: test-coverage "Focus announcement".
- [ ] Event `stateChange` from UIAProperty: UIA_ExpandCollapseExpandCollapseStatePropertyId raises `event_stateChange`; UIA_ToggleToggleStatePropertyId raises `event_stateChange`; UIA_IsEnabledPropertyId raises `event_stateChange`. `nvda/source/UIAHandler/__init__.py:230`, `nvda/source/UIAHandler/__init__.py:231`, `nvda/source/UIAHandler/__init__.py:232`. Core: event intake (hot path). Verbatim has it: test-coverage "State changes".
- [ ] Event `valueChange` from UIAProperty: UIA_ValueValuePropertyId raises `event_valueChange`; UIA_RangeValueValuePropertyId raises `event_valueChange`. `nvda/source/UIAHandler/__init__.py:233`, `nvda/source/UIAHandler/__init__.py:234`. Core: event intake (hot path). Verbatim has it: test-coverage "Value changes and sliders".
- [ ] Event `UIA_controllerFor` from UIAProperty: UIA_ControllerForPropertyId raises `event_UIA_controllerFor`. `nvda/source/UIAHandler/__init__.py:235`. Core: event intake (hot path). Verbatim has it: test-coverage "Selection and controlled lists".
- [ ] Event `UIA_itemStatus` from UIAProperty: UIA_ItemStatusPropertyId raises `event_UIA_itemStatus`. `nvda/source/UIAHandler/__init__.py:236`. Core: event intake (hot path). Not in Verbatim yet.
- [ ] Event `UIA_dragDropEffect` from UIAProperty: UIA_DragDropEffectPropertyId raises `event_UIA_dragDropEffect`. `nvda/source/UIAHandler/__init__.py:237`. Core: drag and drop, a small parity item. Not in Verbatim yet.
- [ ] Event `UIA_dropTargetEffect` from UIAProperty: UIA_DropTargetDropTargetEffectPropertyId raises `event_UIA_dropTargetEffect`. `nvda/source/UIAHandler/__init__.py:238`. Core: drag and drop, a small parity item. Not in Verbatim yet.
- [ ] Setting `UIA.enabled`, `boolean(default=true)`. `nvda/source/config/configSpec.py:301`. covered: Verbatim chooses the backend per window. Verbatim has it: test-coverage "A window's backend".
- [ ] Setting `UIA.winConsoleImplementation`, `option("auto", "legacy", "UIA", default="auto")`. `nvda/source/config/configSpec.py:303`. covered: Verbatim chooses the backend per window. Verbatim has it: test-coverage "Console windows".
- [ ] Setting `UIA.eventRegistration`, `option("auto", "selective", "global", default="auto")`. `nvda/source/config/configSpec.py:304`. port: UI Automation event subscription choice. Not in Verbatim yet.
- [ ] Setting `UIA.enhancedEventProcessing`, `featureFlag(optionsEnum="BoolFlag", behaviorOfDefault="enabled")`. `nvda/source/config/configSpec.py:309`. covered: Verbatim chooses the backend per window. Verbatim has it: test-coverage "A window's backend".

#### Focus and announcements

- [ ] Class `NVDAObjectTextInfo`: text of an object with no text interface: its name, value and description as text. `nvda/source/NVDAObjects/__init__.py:54`. Core: base object behaviour, what add-ons build on. Not in Verbatim yet.
- [ ] Class `InvalidNVDAObject`: the error raised when an object cannot be built. `nvda/source/NVDAObjects/__init__.py:82`. Core: base object behaviour, what add-ons build on. Not in Verbatim yet.
- [ ] Class `DynamicNVDAObjectType`: Python's run-time composition of overlay classes. `nvda/source/NVDAObjects/__init__.py:89`. not applicable: Python's dynamic overlay classes; on the translation guide's don't-translate list. Not in Verbatim yet.
- [ ] Class `NVDAObject`: the base object: role, states, name, value, position, ancestry and the default event handlers. `nvda/source/NVDAObjects/__init__.py:207`. Core: base object behaviour, what add-ons build on. Verbatim has it: test-coverage "Focus announcement".
- [ ] Class `ProgressBar`: progress bar reporting by beep or speech at the setting's interval. `nvda/source/NVDAObjects/behaviors.py:41`. Chosen by 2 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2856 to 2887). Core: base behaviours, event speech (extensions-first.md). Verbatim has it: test-coverage "Progress bars as Core's asks".
- [ ] Class `Dialog`: a dialog's text read when it gains focus. `nvda/source/NVDAObjects/behaviors.py:89`. Chosen by 4 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2847 to 2884). Core: base behaviours, event speech (extensions-first.md). Verbatim has it: test-coverage "A dialog read once it is shown".
- [ ] Class `InputFieldWithSuggestions`: an input field whose suggestions open and close. `nvda/source/NVDAObjects/behaviors.py:205`. Core: base behaviours, event speech (extensions-first.md). Verbatim has it: test-coverage "Selection and controlled lists".
- [ ] Class `EditableTextBase`: the base of editable text: typed character and word echo. `nvda/source/NVDAObjects/behaviors.py:239`. Core: base behaviours, event speech (extensions-first.md). Verbatim has it: test-coverage "Caret keys".
- [ ] Class `EditableTextWithSuggestions`: editable text with suggestions. `nvda/source/NVDAObjects/behaviors.py:317`. Core: base behaviours, event speech (extensions-first.md). Not in Verbatim yet.
- [ ] Class `EditableText`: editable text with the caret scripts. `nvda/source/NVDAObjects/behaviors.py:323`. Core: base behaviours, event speech (extensions-first.md). Verbatim has it: test-coverage "Caret keys".
- [ ] Class `EditableTextWithAutoSelectDetection`: editable text whose selection changes are found from caret and text events. `nvda/source/NVDAObjects/behaviors.py:331`. Core: base behaviours, event speech (extensions-first.md). Verbatim has it: test-coverage "Selecting with Shift".
- [ ] Class `EditableTextWithoutAutoSelectDetection`: editable text whose selection changes are found by the selection scripts. `nvda/source/NVDAObjects/behaviors.py:361`. Core: base behaviours, event speech (extensions-first.md). Verbatim has it: test-coverage "Selecting with Shift".
- [ ] Class `LiveText`: text watched for changes, new lines spoken (the terminal's loop). `nvda/source/NVDAObjects/behaviors.py:372`. Core: base behaviours, event speech (extensions-first.md). Verbatim has it: test-coverage "Terminals: New output and floods".
- [ ] Class `Terminal`: a terminal: live text while focused. `nvda/source/NVDAObjects/behaviors.py:511`. Core: base behaviours, event speech (extensions-first.md). Verbatim has it: test-coverage "Terminals".
- [ ] Class `EnhancedTermTypedCharSupport`: terminal typing: characters held and echoed once the terminal shows them. `nvda/source/NVDAObjects/behaviors.py:540`. Core: base behaviours, event speech (extensions-first.md). Verbatim has it: test-coverage "Typing in terminals".
- [ ] Class `KeyboardHandlerBasedTypedCharSupport`: typed characters taken from the keyboard rather than the application. `nvda/source/NVDAObjects/behaviors.py:622`. Core: base behaviours, event speech (extensions-first.md). Verbatim has it: test-coverage "Typing in terminals".
- [ ] Class `RowWithFakeNavigation`: a list view row read as a table row, with column and row commands. `nvda/source/NVDAObjects/behaviors.py:713`. Core: list-view rows as tables. Verbatim has it: test-coverage "Table cells".
- [ ] Class `RowWithoutCellObjects`: a row whose cells are not objects, read by column. `nvda/source/NVDAObjects/behaviors.py:861`. Core: list-view rows as tables. Verbatim has it: test-coverage "Table cells".
- [ ] Class `_FakeTableCell`: a made-up table cell for a row without cell objects. `nvda/source/NVDAObjects/behaviors.py:913`. Core: list-view rows as tables. Verbatim has it: test-coverage "Table cells".
- [ ] Class `FocusableUnfocusableContainer`: a focusable container that passes focus to its first child. `nvda/source/NVDAObjects/behaviors.py:971`. Core: base behaviours, event speech (extensions-first.md). Not in Verbatim yet.
- [ ] Class `ToolTip`: tooltips, spoken when reporting tooltips is on. `nvda/source/NVDAObjects/behaviors.py:985`. Chosen by 1 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2845 to 2845). Core: base behaviours, event speech (extensions-first.md). Verbatim has it: test-coverage "Help balloons and progress bars".
- [ ] Class `Notification`: help balloons and toasts, spoken as alerts. `nvda/source/NVDAObjects/behaviors.py:1002`. Chosen by 1 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2846 to 2846). Core: base behaviours, event speech (extensions-first.md). Verbatim has it: test-coverage "Help balloons and progress bars".
- [ ] `toggleProgressBarOutput`: Toggles between beeps, speech, beeps and speech, and off, for reporting progress bar updates. Keys: `kb:NVDA+u`. `nvda/source/globalCommands.py:3345`. Core: toggle of a hot-path feature (extensions-first.md). Not in Verbatim yet.
- [ ] `NVDAObject.event_liveRegionChange`: speaks a live region's changed text. `nvda/source/NVDAObjects/__init__.py:1238`. Core: base object behaviour, what add-ons build on. Not in Verbatim yet.
- [ ] `NVDAObject.event_typedCharacter`: echoes a typed character and word. `nvda/source/NVDAObjects/__init__.py:1256`. Core: base object behaviour, what add-ons build on. Verbatim has it: test-coverage "Typed character echo".
- [ ] `NVDAObject.event_selection`: speaks a newly selected item. `nvda/source/NVDAObjects/__init__.py:1314`. Core: base object behaviour, what add-ons build on. Verbatim has it: test-coverage "Selection and controlled lists".
- [ ] `NVDAObject.event_stateChange`: speaks a changed state. `nvda/source/NVDAObjects/__init__.py:1341`. Core: base object behaviour, what add-ons build on. Verbatim has it: test-coverage "State changes".
- [ ] `NVDAObject.event_focusEntered`: speaks a container the focus entered. `nvda/source/NVDAObjects/__init__.py:1358`. Core: base object behaviour, what add-ons build on. Verbatim has it: test-coverage "Focus ancestry and window on switching".
- [ ] `NVDAObject.event_loseFocus`: ends what was kept for the focus that left. `nvda/source/NVDAObjects/__init__.py:1374`. Core: base object behaviour, what add-ons build on. Not in Verbatim yet.
- [ ] `NVDAObject.event_focusExited`: a container the focus left. `nvda/source/NVDAObjects/__init__.py:1378`. Core: base object behaviour, what add-ons build on. Not in Verbatim yet.
- [ ] `NVDAObject.event_foreground`: speaks the new foreground window. `nvda/source/NVDAObjects/__init__.py:1382`. Core: base object behaviour, what add-ons build on. Verbatim has it: test-coverage "Focus ancestry and window on switching".
- [ ] `NVDAObject.event_becomeNavigatorObject`: runs when the object becomes the navigator. `nvda/source/NVDAObjects/__init__.py:1390`. Core: base object behaviour, what add-ons build on. Not in Verbatim yet.
- [ ] `NVDAObject.event_valueChange`: speaks a changed value. `nvda/source/NVDAObjects/__init__.py:1403`. Core: base object behaviour, what add-ons build on. Verbatim has it: test-coverage "Value changes and sliders".
- [ ] `NVDAObject.event_nameChange`: speaks a changed name. `nvda/source/NVDAObjects/__init__.py:1409`. Core: base object behaviour, what add-ons build on. Verbatim has it: test-coverage "Focus announcement".
- [ ] `NVDAObject.event_descriptionChange`: speaks a changed description. `nvda/source/NVDAObjects/__init__.py:1415`. Core: base object behaviour, what add-ons build on. Verbatim has it: test-coverage "Focus announcement".
- [ ] `NVDAObject.event_controllerForChange`: notices a change of the element it controls. `nvda/source/NVDAObjects/__init__.py:1421`. Core: base object behaviour, what add-ons build on. Verbatim has it: test-coverage "Selection and controlled lists".
- [ ] `ProgressBar.event_valueChange`: speaks a changed value. `nvda/source/NVDAObjects/behaviors.py:44`. Core: base behaviours, event speech (extensions-first.md). Verbatim has it: test-coverage "Value changes and sliders".
- [ ] `InputFieldWithSuggestions.event_suggestionsOpened`: suggestions opened (sound or speech). `nvda/source/NVDAObjects/behaviors.py:212`. Core: base behaviours, event speech (extensions-first.md). Verbatim has it: test-coverage "Themes and sounds (suggestion sounds)".
- [ ] `InputFieldWithSuggestions.event_suggestionsClosed`: suggestions closed (sound). `nvda/source/NVDAObjects/behaviors.py:223`. Core: base behaviours, event speech (extensions-first.md). Verbatim has it: test-coverage "Themes and sounds (suggestion sounds)".
- [ ] `InputFieldWithSuggestions.event_controllerForChange`: notices a change of the element it controls. `nvda/source/NVDAObjects/behaviors.py:231`. Core: base behaviours, event speech (extensions-first.md). Verbatim has it: test-coverage "Selection and controlled lists".
- [ ] `ToolTip.event_show`: speaks a shown tooltip or balloon. `nvda/source/NVDAObjects/behaviors.py:992`. Core: base behaviours, event speech (extensions-first.md). Verbatim has it: test-coverage "Help balloons and progress bars".
- [ ] `Notification.event_alert`: speaks an alert. `nvda/source/NVDAObjects/behaviors.py:1008`. Core: base behaviours, event speech (extensions-first.md). Verbatim has it: test-coverage "Help balloons and progress bars".
- [ ] Setting `presentation.reportKeyboardShortcuts`, `boolean(default=true)`. `nvda/source/config/configSpec.py:136`. port: object presentation. Not in Verbatim yet.
- [ ] Setting `presentation.reportObjectPositionInformation`, `boolean(default=true)`. `nvda/source/config/configSpec.py:137`. port: object presentation. Not in Verbatim yet.
- [ ] Setting `presentation.guessObjectPositionInformationWhenUnavailable`, `boolean(default=false)`. `nvda/source/config/configSpec.py:138`. port: object presentation. Not in Verbatim yet.
- [ ] Setting `presentation.reportMultiSelect`, `boolean(default=false)`. `nvda/source/config/configSpec.py:139`. port: object presentation. Not in Verbatim yet.
- [ ] Setting `presentation.reportTooltips`, `boolean(default=false)`. `nvda/source/config/configSpec.py:140`. port: object presentation. Not in Verbatim yet.
- [ ] Setting `presentation.reportHelpBalloons`, `boolean(default=true)`. `nvda/source/config/configSpec.py:141`. port: object presentation. Not in Verbatim yet.
- [ ] Setting `presentation.reportObjectDescriptions`, `boolean(default=True)`. `nvda/source/config/configSpec.py:142`. port: object presentation. Not in Verbatim yet.
- [ ] Setting `presentation.reportDynamicContentChanges`, `boolean(default=True)`. `nvda/source/config/configSpec.py:143`. port: object presentation. Verbatim has it: test-coverage "Report new output".
- [ ] Setting `presentation.reportAutoSuggestionsWithSound`, `boolean(default=True)`. `nvda/source/config/configSpec.py:144`. covered: audio themes' sounds. Verbatim has it: test-coverage "Themes and sounds".
- [ ] Setting `presentation/progressBarUpdates.reportBackgroundProgressBars`, `boolean(default=false)`. `nvda/source/config/configSpec.py:146`. port: progress bars. Verbatim has it: test-coverage "A value change accepted by the background setting".
- [ ] Setting `presentation/progressBarUpdates.progressBarOutputMode`, `string(default="beep")`. `nvda/source/config/configSpec.py:148`. port: progress bars. Not in Verbatim yet.
- [ ] Setting `presentation/progressBarUpdates.speechPercentageInterval`, `integer(default=10)`. `nvda/source/config/configSpec.py:149`. port: progress bars. Not in Verbatim yet.
- [ ] Setting `presentation/progressBarUpdates.beepPercentageInterval`, `integer(default=1)`. `nvda/source/config/configSpec.py:150`. covered: audio themes' sounds. Verbatim has it: test-coverage "Themes and sounds".
- [ ] Setting `presentation/progressBarUpdates.beepMinHZ`, `integer(default=110)`. `nvda/source/config/configSpec.py:151`. covered: audio themes' sounds. Verbatim has it: test-coverage "Themes and sounds".
- [ ] Setting `featureFlag.cancelExpiredFocusSpeech`, `integer(0, 2, default=0)`. `nvda/source/config/configSpec.py:370`. covered: Core's focus judging and abort causes (parity/focus-events.md). Verbatim has it: test-coverage "Duplicate and ordered focus events".

#### MSAA objects

- [ ] Class `IA2TextTextInfo`: text read through IAccessible2's text interface. `nvda/source/NVDAObjects/IAccessible/__init__.py:233`. Core: MSAA and IAccessible2 backend. Not in Verbatim yet.
- [ ] Class `IAccessible`: the MSAA and IAccessible2 object: its properties, events and position. `nvda/source/NVDAObjects/IAccessible/__init__.py:513`. Core: MSAA and IAccessible2 backend. Verbatim has it: test-coverage "Focus announcement".
- [ ] Class `ContentGenericClient`: a generic client area with content. `nvda/source/NVDAObjects/IAccessible/__init__.py:2288`. Core: MSAA and IAccessible2 backend. Not in Verbatim yet.
- [ ] Class `GenericWindow`: a generic window. `nvda/source/NVDAObjects/IAccessible/__init__.py:2301`. Core: MSAA and IAccessible2 backend. Not in Verbatim yet.
- [ ] Class `WindowRoot`: the root of a top-level window. `nvda/source/NVDAObjects/IAccessible/__init__.py:2306`. Core: MSAA and IAccessible2 backend. Not in Verbatim yet.
- [ ] Class `Groupbox`: a group box, its label read for its first control. `nvda/source/NVDAObjects/IAccessible/__init__.py:2376`. Chosen by 1 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2850 to 2850). Core: MSAA and IAccessible2 backend. Verbatim has it: test-coverage "Native controls".
- [ ] Class `TrayClockWClass`: the taskbar clock. `nvda/source/NVDAObjects/IAccessible/__init__.py:2411`. Chosen by 2 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2851 to 2852). Core: taskbar clock. Not in Verbatim yet.
- [ ] Class `OutlineItem`: a tree item read through MSAA. `nvda/source/NVDAObjects/IAccessible/__init__.py:2437`. Chosen by 1 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2854 to 2854). Core: MSAA and IAccessible2 backend. Not in Verbatim yet.
- [ ] Class `List`: an MSAA list. `nvda/source/NVDAObjects/IAccessible/__init__.py:2446`. Chosen by 2 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2855 to 2859). Core: MSAA and IAccessible2 backend. Verbatim has it: test-coverage "Native controls".
- [ ] Class `SysLinkClient`: a SysLink control's client. `nvda/source/NVDAObjects/IAccessible/__init__.py:2457`. Chosen by 1 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2872 to 2872). Core: MSAA and IAccessible2 backend. Not in Verbatim yet.
- [ ] Class `SysLink`: a SysLink control, read as a link. `nvda/source/NVDAObjects/IAccessible/__init__.py:2467`. Chosen by 2 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2873 to 2874). Core: MSAA and IAccessible2 backend. Not in Verbatim yet.
- [ ] Class `TaskList`: the legacy Alt+Tab task list, not presented as a focus ancestor. `nvda/source/NVDAObjects/IAccessible/__init__.py:2479`. Chosen by 2 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2875 to 2876). Core: MSAA and IAccessible2 backend. Verbatim has it: test-coverage "Alt+Tab switcher".
- [ ] Class `TaskListIcon`: an item of the legacy task list, read as an icon with its position. `nvda/source/NVDAObjects/IAccessible/__init__.py:2490`. Chosen by 2 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2877 to 2878). Core: MSAA and IAccessible2 backend. Verbatim has it: test-coverage "Alt+Tab switcher".
- [ ] Class `MenuItem`: a menu item. `nvda/source/NVDAObjects/IAccessible/__init__.py:2700`. Chosen by 1 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2885 to 2885). Core: MSAA and IAccessible2 backend. Verbatim has it: test-coverage "Menus".
- [ ] Class `Taskbar`: the taskbar, its focus spoken. `nvda/source/NVDAObjects/IAccessible/__init__.py:2729`. Chosen by 1 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2911 to 2911). Core: MSAA and IAccessible2 backend. Verbatim has it: test-coverage "Menus".
- [ ] Class `Button`: a push button. `nvda/source/NVDAObjects/IAccessible/__init__.py:2740`. Chosen by 1 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2844 to 2844). Core: MSAA and IAccessible2 backend. Not in Verbatim yet.
- [ ] Class `InaccessibleListBoxItem`: a list box item whose MSAA is incomplete. `nvda/source/NVDAObjects/IAccessible/__init__.py:2748`. Core: MSAA and IAccessible2 backend. Not in Verbatim yet.
- [ ] Class `InaccessibleComboBox`: a combo box whose MSAA is incomplete. `nvda/source/NVDAObjects/IAccessible/__init__.py:2758`. Core: MSAA and IAccessible2 backend. Not in Verbatim yet.
- [ ] Class `StaticText`: static text and status bars. `nvda/source/NVDAObjects/IAccessible/__init__.py:2768`. Chosen by 2 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2842 to 2843). Core: MSAA and IAccessible2 backend. Not in Verbatim yet.
- [ ] Class `Titlebar`: a title bar. `nvda/source/NVDAObjects/IAccessible/__init__.py:2778`. Core: MSAA and IAccessible2 backend. Not in Verbatim yet.
- [ ] Class `ReBarWindow32Client`: a rebar's client area. `nvda/source/NVDAObjects/IAccessible/__init__.py:2787`. Chosen by 1 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2841 to 2841). Core: MSAA and IAccessible2 backend. Not in Verbatim yet.
- [ ] Class `ListviewPane`: a list view pane. `nvda/source/NVDAObjects/IAccessible/__init__.py:2802`. Chosen by 1 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2913 to 2913). Core: MSAA and IAccessible2 backend. Not in Verbatim yet.
- [ ] Class `UIItem`: a DirectUI item. `nvda/source/NVDAObjects/IAccessible/__init__.py:2831`. Chosen by 1 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2863 to 2863). Core: MSAA and IAccessible2 backend. Not in Verbatim yet.
- [ ] `IAccessible.event_valueChange`: speaks a changed value. `nvda/source/NVDAObjects/IAccessible/__init__.py:2019`. Core: MSAA and IAccessible2 backend. Verbatim has it: test-coverage "Value changes and sliders".
- [ ] `IAccessible.event_alert`: speaks an alert. `nvda/source/NVDAObjects/IAccessible/__init__.py:2025`. Core: MSAA and IAccessible2 backend. Verbatim has it: test-coverage "Help balloons and progress bars".
- [ ] `IAccessible.event_selectionAdd`: an item added to a selection. `nvda/source/NVDAObjects/IAccessible/__init__.py:2086`. Core: MSAA and IAccessible2 backend. Not in Verbatim yet.
- [ ] `IAccessible.event_selectionRemove`: an item removed from a selection. `nvda/source/NVDAObjects/IAccessible/__init__.py:2089`. Core: MSAA and IAccessible2 backend. Not in Verbatim yet.
- [ ] `IAccessible.event_selectionWithIn`: a change of the selection within a container. `nvda/source/NVDAObjects/IAccessible/__init__.py:2092`. Core: MSAA and IAccessible2 backend. Not in Verbatim yet.
- [ ] `TaskList.event_gainFocus`: speaks the newly focused object. `nvda/source/NVDAObjects/IAccessible/__init__.py:2482`. Core: MSAA and IAccessible2 backend. Verbatim has it: test-coverage "Focus announcement".
- [ ] `MenuItem.event_gainFocus`: speaks the newly focused object. `nvda/source/NVDAObjects/IAccessible/__init__.py:2723`. Core: MSAA and IAccessible2 backend. Verbatim has it: test-coverage "Focus announcement".
- [ ] `Taskbar.event_gainFocus`: speaks the newly focused object. `nvda/source/NVDAObjects/IAccessible/__init__.py:2732`. Core: MSAA and IAccessible2 backend. Verbatim has it: test-coverage "Focus announcement".

#### UI Automation objects

- [ ] Class `UIATextInfo`: text read through UI Automation's text pattern. `nvda/source/NVDAObjects/UIA/__init__.py:92`. Core: UI Automation backend. Verbatim has it: test-coverage "Caret keys".
- [ ] Class `UIA`: the UI Automation object: its properties, events and position. `nvda/source/NVDAObjects/UIA/__init__.py:1142`. Core: UI Automation backend. Verbatim has it: test-coverage "Focus announcement".
- [ ] Class `XamlEditableText`: XAML editable text. `nvda/source/NVDAObjects/UIA/__init__.py:2597`. Core: UI Automation backend. Not in Verbatim yet.
- [ ] Class `TreeviewItem`: a UI Automation tree item, its level and expanded state. `nvda/source/NVDAObjects/UIA/__init__.py:2601`. Core: UI Automation backend. Verbatim has it: test-coverage "State changes".
- [ ] Class `MenuItem`: a UI Automation menu item. `nvda/source/NVDAObjects/UIA/__init__.py:2622`. Core: UI Automation backend. Verbatim has it: test-coverage "Menus".
- [ ] Class `UIColumnHeader`: a column header. `nvda/source/NVDAObjects/UIA/__init__.py:2665`. Core: UI Automation backend. Not in Verbatim yet.
- [ ] Class `UIItem`: a UI Automation item in a list. `nvda/source/NVDAObjects/UIA/__init__.py:2675`. Core: UI Automation backend. Not in Verbatim yet.
- [ ] Class `SensitiveSlider`: a slider whose value changes are spoken only while focused. `nvda/source/NVDAObjects/UIA/__init__.py:2708`. Core: UI Automation backend. Verbatim has it: test-coverage "Value changes and sliders".
- [ ] Class `ControlPanelLink`: a Control Panel link. `nvda/source/NVDAObjects/UIA/__init__.py:2722`. Core: UI Automation backend. Not in Verbatim yet.
- [ ] Class `_NetFrameworkWinFormsComboBox`: a Windows Forms combo box. `nvda/source/NVDAObjects/UIA/__init__.py:2734`. Core: UI Automation backend. Not in Verbatim yet.
- [ ] Class `ComboBoxWithoutValuePattern`: a combo box with no value pattern, its value from its selection. `nvda/source/NVDAObjects/UIA/__init__.py:2746`. Core: UI Automation backend. Not in Verbatim yet.
- [ ] Class `ListItem`: a UI Automation list item and its selection. `nvda/source/NVDAObjects/UIA/__init__.py:2769`. Core: UI Automation backend. Verbatim has it: test-coverage "Selection and controlled lists".
- [ ] Class `Dialog`: a UI Automation dialog. `nvda/source/NVDAObjects/UIA/__init__.py:2807`. Core: UI Automation backend. Verbatim has it: test-coverage "A dialog read once it is shown".
- [ ] Class `Toast_win8`: Windows 8 toasts. `nvda/source/NVDAObjects/UIA/__init__.py:2811`. not applicable: Windows 8 toasts (`ToastContentHost`, `NVDAObjects/UIA/__init__.py:1276`); Verbatim supports Windows 11 only. Not in Verbatim yet.
- [ ] Class `Toast_win10`: Windows 10 and 11 toasts, with a repeat within a second dropped. `nvda/source/NVDAObjects/UIA/__init__.py:2815`. Core: UI Automation backend. Verbatim has it: test-coverage "Toasts".
- [ ] Class `ToolTip`: a UI Automation tooltip. `nvda/source/NVDAObjects/UIA/__init__.py:2837`. Core: UI Automation backend. Verbatim has it: test-coverage "Help balloons and progress bars".
- [ ] Class `WpfTextView`: a WPF text view, its name and state changes ignored. `nvda/source/NVDAObjects/UIA/__init__.py:2841`. Core: UI Automation backend. Not in Verbatim yet.
- [ ] Class `SearchField`: a search field with suggestions. `nvda/source/NVDAObjects/UIA/__init__.py:2855`. Core: UI Automation backend. Verbatim has it: test-coverage "Selection and controlled lists".
- [ ] Class `SuggestionsList`: a suggestion list, its count spoken when its layout changes. `nvda/source/NVDAObjects/UIA/__init__.py:2861`. Core: UI Automation backend. Verbatim has it: test-coverage "Selection and controlled lists".
- [ ] Class `SuggestionListItem`: a suggestion, spoken when selected. `nvda/source/NVDAObjects/UIA/__init__.py:2885`. Core: UI Automation backend. Verbatim has it: test-coverage "Selection and controlled lists".
- [ ] Class `ProgressBar`: a UI Automation progress bar. `nvda/source/NVDAObjects/UIA/__init__.py:2933`. Core: UI Automation backend. Verbatim has it: test-coverage "Progress bars as Core's asks".
- [ ] `UIA.event_loseFocus`: ends what was kept for the focus that left. `nvda/source/NVDAObjects/UIA/__init__.py:1628`. Core: UI Automation backend. Not in Verbatim yet.
- [ ] `UIA.event_UIA_controllerFor`: notices a changed controlled element. `nvda/source/NVDAObjects/UIA/__init__.py:2505`. Core: UI Automation backend. Verbatim has it: test-coverage "Selection and controlled lists".
- [ ] `UIA.event_UIA_elementSelected`: speaks the item selected. `nvda/source/NVDAObjects/UIA/__init__.py:2508`. Core: UI Automation backend. Verbatim has it: test-coverage "Selection and controlled lists".
- [ ] `UIA.event_valueChange`: speaks a changed value. `nvda/source/NVDAObjects/UIA/__init__.py:2511`. Core: UI Automation backend. Verbatim has it: test-coverage "Value changes and sliders".
- [ ] `UIA.event_UIA_systemAlert`: speaks a system alert. `nvda/source/NVDAObjects/UIA/__init__.py:2516`. Core: UI Automation backend. Not in Verbatim yet.
- [ ] `UIA.event_UIA_notification`: speaks a UI Automation notification. `nvda/source/NVDAObjects/UIA/__init__.py:2528`. Core: UI Automation backend. Verbatim has it: test-coverage "UIA notifications".
- [ ] `UIA.event_UIA_dragDropEffect`: speaks a drag's drop effect. `nvda/source/NVDAObjects/UIA/__init__.py:2559`. Core: UI Automation backend. Not in Verbatim yet.
- [ ] `UIA.event_UIA_dropTargetEffect`: speaks a drop target's effect. `nvda/source/NVDAObjects/UIA/__init__.py:2566`. Core: UI Automation backend. Not in Verbatim yet.
- [ ] `SensitiveSlider.event_focusEntered`: speaks a container the focus entered. `nvda/source/NVDAObjects/UIA/__init__.py:2711`. Core: UI Automation backend. Verbatim has it: test-coverage "Focus ancestry and window on switching".
- [ ] `SensitiveSlider.event_valueChange`: speaks a changed value. `nvda/source/NVDAObjects/UIA/__init__.py:2714`. Core: UI Automation backend. Verbatim has it: test-coverage "Value changes and sliders".
- [ ] `ListItem.event_UIA_elementSelected`: speaks the item selected. `nvda/source/NVDAObjects/UIA/__init__.py:2770`. Core: UI Automation backend. Verbatim has it: test-coverage "Selection and controlled lists".
- [ ] `ListItem.event_stateChange`: speaks a changed state. `nvda/source/NVDAObjects/UIA/__init__.py:2786`. Core: UI Automation backend. Verbatim has it: test-coverage "State changes".
- [ ] `Toast_win10.event_UIA_window_windowOpen`: speaks a toast as its window opens. `nvda/source/NVDAObjects/UIA/__init__.py:2826`. Core: UI Automation backend. Verbatim has it: test-coverage "Toasts".
- [ ] `WpfTextView.event_nameChange`: speaks a changed name. `nvda/source/NVDAObjects/UIA/__init__.py:2848`. Core: UI Automation backend. Verbatim has it: test-coverage "Focus announcement".
- [ ] `WpfTextView.event_stateChange`: speaks a changed state. `nvda/source/NVDAObjects/UIA/__init__.py:2851`. Core: UI Automation backend. Verbatim has it: test-coverage "State changes".
- [ ] `SuggestionsList.event_UIA_layoutInvalidated`: speaks the count of a changed suggestion list. `nvda/source/NVDAObjects/UIA/__init__.py:2867`. Core: UI Automation backend. Not in Verbatim yet.

#### Window objects

- [ ] Class `WindowProcessHandleContainer`: a process handle kept for a window's reads. `nvda/source/NVDAObjects/window/__init__.py:45`. Core: window objects. Not in Verbatim yet.
- [ ] Class `Window`: a window object: class, handle, process and owner. `nvda/source/NVDAObjects/window/__init__.py:68`. Core: window objects. Verbatim has it: test-coverage "Focus announcement".
- [ ] Class `Desktop`: the desktop window. `nvda/source/NVDAObjects/window/__init__.py:409`. Core: window objects. Not in Verbatim yet.

#### Native lists, trees and tables

- [ ] Class `ListViewWindowStyle`: the list view's window style flags. `nvda/source/NVDAObjects/IAccessible/sysListView32.py:71`. Core: native list views. Not in Verbatim yet.
- [ ] Class `List`: a native list view (SysListView32), read through its window messages. `nvda/source/NVDAObjects/IAccessible/sysListView32.py:228`. Chosen by 2 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2860 to 2861). Its window-message structures: `LVITEM`, `LVITEM64`, `LVCOLUMN`, `LVCOLUMN64`, `AutoFreeBSTR` (`nvda/source/NVDAObjects/IAccessible/sysListView32.py:132`, `nvda/source/NVDAObjects/IAccessible/sysListView32.py:155`, `nvda/source/NVDAObjects/IAccessible/sysListView32.py:175`, `nvda/source/NVDAObjects/IAccessible/sysListView32.py:194`, `nvda/source/NVDAObjects/IAccessible/sysListView32.py:210`). Core: native list views. Verbatim has it: test-coverage "Native controls".
- [ ] Class `GroupingItem`: a list view group header. `nvda/source/NVDAObjects/IAccessible/sysListView32.py:396`. Core: native list views. Verbatim has it: test-coverage "Native controls".
- [ ] Class `ListItemWithoutColumnSupport`: a list view item read without columns. `nvda/source/NVDAObjects/IAccessible/sysListView32.py:443`. Chosen by 1 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2864 to 2864). Core: native list views. Verbatim has it: test-coverage "Native controls".
- [ ] Class `ListItem`: a list view item read by column. `nvda/source/NVDAObjects/IAccessible/sysListView32.py:473`. Chosen by 4 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2862 to 2886). Core: native list views. Verbatim has it: test-coverage "Selection and controlled lists".
- [ ] Class `TreeView`: a native tree view (SysTreeView32). `nvda/source/NVDAObjects/IAccessible/sysTreeView32.py:37`. Chosen by 1 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2866 to 2866). Core: native tree views. Verbatim has it: test-coverage "Tree view navigation".
- [ ] Class `TreeViewItem`: a native tree view item, level and position read by messages. `nvda/source/NVDAObjects/IAccessible/sysTreeView32.py:46`. Chosen by 2 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2867 to 2868). Core: native tree views. Verbatim has it: test-coverage "Tree view navigation".
- [ ] Class `BrokenCommctrl5Item`: a tree item from the broken common controls 5. `nvda/source/NVDAObjects/IAccessible/sysTreeView32.py:229`. Chosen by 1 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2869 to 2869). Core: native tree views. Verbatim has it: test-coverage "Tree view navigation".
- [ ] Class `SysListViewList`: a native list view through UI Automation. `nvda/source/NVDAObjects/UIA/sysListView32.py:32`. Core: native list views through UI Automation. Verbatim has it: test-coverage "Native controls".
- [ ] Class `SysListViewItem`: a native list view item through UI Automation. `nvda/source/NVDAObjects/UIA/sysListView32.py:35`. Core: native list views through UI Automation. Verbatim has it: test-coverage "Native controls".
- [ ] `RowWithFakeNavigation.moveToNextColumn`: Moves the navigator object to the next column. Keys: `kb:control+alt+rightArrow`. `nvda/source/NVDAObjects/behaviors.py:743`. Core: list-view rows as tables. Verbatim has it: test-coverage "Table cells (announcement only; no column commands)".
- [ ] `RowWithFakeNavigation.moveToPreviousColumn`: Moves the navigator object to the previous column. Keys: `kb:control+alt+leftArrow`. `nvda/source/NVDAObjects/behaviors.py:762`. Core: list-view rows as tables. Verbatim has it: test-coverage "Table cells (announcement only; no column commands)".
- [ ] `RowWithFakeNavigation.moveToNextRow`: Moves the navigator object and focus to the next row. Keys: `kb:control+alt+downArrow`. `nvda/source/NVDAObjects/behaviors.py:795`. Core: list-view rows as tables. Verbatim has it: test-coverage "Table cells (announcement only; no column commands)".
- [ ] `RowWithFakeNavigation.moveToPreviousRow`: Moves the navigator object and focus to the previous row. Keys: `kb:control+alt+upArrow`. `nvda/source/NVDAObjects/behaviors.py:804`. Core: list-view rows as tables. Verbatim has it: test-coverage "Table cells (announcement only; no column commands)".
- [ ] `RowWithFakeNavigation.moveToFirstColumn`: Moves the navigator object to the first column. Keys: `kb:Control+Alt+Home`. `nvda/source/NVDAObjects/behaviors.py:815`. Core: list-view rows as tables. Verbatim has it: test-coverage "Table cells (announcement only; no column commands)".
- [ ] `RowWithFakeNavigation.moveToLastColumn`: Moves the navigator object to the last column. Keys: `kb:Control+Alt+End`. `nvda/source/NVDAObjects/behaviors.py:829`. Core: list-view rows as tables. Verbatim has it: test-coverage "Table cells (announcement only; no column commands)".
- [ ] `RowWithFakeNavigation.moveToFirstRow`: Moves the navigator object and focus to the first row. Keys: `kb:Control+Alt+PageUp`. `nvda/source/NVDAObjects/behaviors.py:846`. Core: list-view rows as tables. Verbatim has it: test-coverage "Table cells (announcement only; no column commands)".
- [ ] `RowWithFakeNavigation.moveToLastRow`: Moves the navigator object and focus to the last row. Keys: `kb:Control+Alt+PageDown`. `nvda/source/NVDAObjects/behaviors.py:857`. Core: list-view rows as tables. Verbatim has it: test-coverage "Table cells (announcement only; no column commands)".
- [ ] `List.event_gainFocus`: speaks the newly focused object. `nvda/source/NVDAObjects/IAccessible/sysListView32.py:254`. Core: native list views. Verbatim has it: test-coverage "Focus announcement".
- [ ] `GroupingItem.collapseOrExpand`: Left and Right on a list view group: collapses or expands it and speaks the state. Keys: `kb:leftArrow`, `kb:rightArrow`. `nvda/source/NVDAObjects/IAccessible/sysListView32.py:434`, `nvda/source/NVDAObjects/IAccessible/sysListView32.py:409`. Core: native list views. Verbatim has it: test-coverage "Native controls".
- [ ] `ListItemWithoutColumnSupport.event_stateChange`: speaks a changed state. `nvda/source/NVDAObjects/IAccessible/sysListView32.py:468`. Core: native list views. Verbatim has it: test-coverage "State changes".
- [ ] `TreeViewItem.event_stateChange`: speaks a changed state. `nvda/source/NVDAObjects/IAccessible/sysTreeView32.py:216`. Core: native tree views. Verbatim has it: test-coverage "State changes".

#### Text and editing

- [ ] Class `Scintilla`: a Scintilla editor, read through its window messages. `nvda/source/NVDAObjects/IAccessible/scintilla.py:11`. Chosen by 2 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2891 to 2892). Core: caret reads on the hot path, a window-message text provider like Edit. Not in Verbatim yet.
- [ ] Class `EditTextInfo`: Edit and RichEdit text read through window messages. `nvda/source/NVDAObjects/window/edit.py:166`. Its window-message structures: `PointLStruct`, `CharRangeStruct`, `TextRangeStruct`, `CharFormat2WStruct`, `CharFormat2AStruct`, `getTextExStruct`, `getTextLengthExStruct` (`nvda/source/NVDAObjects/window/edit.py:56`, `nvda/source/NVDAObjects/window/edit.py:63`, `nvda/source/NVDAObjects/window/edit.py:70`, `nvda/source/NVDAObjects/window/edit.py:91`, `nvda/source/NVDAObjects/window/edit.py:116`, `nvda/source/NVDAObjects/window/edit.py:121`, `nvda/source/NVDAObjects/window/edit.py:131`). Core: Edit and RichEdit text. Verbatim has it: test-coverage "Native controls' window messages".
- [ ] Class `ITextDocumentTextInfo`: RichEdit text read through its own object model (`ITextDocument`). `nvda/source/NVDAObjects/window/edit.py:669`. Core: Edit and RichEdit text. Not in Verbatim yet.
- [ ] Class `EditBase`: the base of Edit controls. `nvda/source/NVDAObjects/window/edit.py:1021`. Core: Edit and RichEdit text. Verbatim has it: test-coverage "Native controls' window messages".
- [ ] Class `Edit`: a classic Edit control. `nvda/source/NVDAObjects/window/edit.py:1037`. Chosen by 26 class map entries (`nvda/source/NVDAObjects/window/__init__.py`, lines 445 to 488). Core: Edit and RichEdit text. Verbatim has it: test-coverage "Native controls' window messages".
- [ ] Class `RichEdit`: a RichEdit 1 control. `nvda/source/NVDAObjects/window/edit.py:1087`. Chosen by 2 class map entries (`nvda/source/NVDAObjects/window/__init__.py`, lines 458 to 471). Core: Edit and RichEdit text. Verbatim has it: test-coverage "Native controls' window messages".
- [ ] Class `RichEdit20`: a RichEdit 2 control. `nvda/source/NVDAObjects/window/edit.py:1103`. Chosen by 14 class map entries (`nvda/source/NVDAObjects/window/__init__.py`, lines 449 to 489). Core: Edit and RichEdit text. Verbatim has it: test-coverage "Native controls' window messages".
- [ ] Class `RichEdit30`: a RichEdit 3 control. `nvda/source/NVDAObjects/window/edit.py:1107`. Core: Edit and RichEdit text. Verbatim has it: test-coverage "Native controls' window messages".
- [ ] Class `RichEdit50`: a RichEdit 5 control. `nvda/source/NVDAObjects/window/edit.py:1111`. Chosen by 2 class map entries (`nvda/source/NVDAObjects/window/__init__.py`, lines 479 to 487). Core: Edit and RichEdit text. Verbatim has it: test-coverage "Native controls' window messages".
- [ ] Class `UnidentifiedEdit`: an edit control of unknown kind. `nvda/source/NVDAObjects/window/edit.py:1115`. Core: Edit and RichEdit text. Not in Verbatim yet.
- [ ] Class `ScintillaTextInfo`: Scintilla's text read through its window messages. `nvda/source/NVDAObjects/window/scintilla.py:69`. Its window-message structures: `CharacterRangeStruct` (`nvda/source/NVDAObjects/window/scintilla.py:62`). Core: caret reads on the hot path, a window-message text provider like Edit. Not in Verbatim yet.
- [ ] Class `Scintilla`: a Scintilla editor, read through its window messages. `nvda/source/NVDAObjects/window/scintilla.py:324`. Chosen by 1 class map entries (`nvda/source/NVDAObjects/window/__init__.py`, lines 486 to 486). Core: caret reads on the hot path, a window-message text provider like Edit. Not in Verbatim yet.
- [ ] `EditableText.caret_newLine`: Enter in a text field: speaks the new line once the caret moves. Keys: `kb:enter`, `kb:numpadEnter`. `nvda/source/editableText.py:208`, `nvda/source/NVDAObjects/behaviors.py:252`, `nvda/source/NVDAObjects/behaviors.py:253`. Core: caret and editing (hot path). Verbatim has it: test-coverage "Enter in a text field".
- [ ] `EditableText.caret_moveByCharacter`: Left, Right, Home and End: moves the caret and speaks the character. Keys: `kb:leftArrow`, `kb:rightArrow`, `kb:home`, `kb:end`. `nvda/source/editableText.py:272`. Core: caret and editing (hot path). Verbatim has it: test-coverage "Caret keys".
- [ ] `EditableText.caret_moveByWord`: Control+Left and Control+Right: moves the caret and speaks the word. Keys: `kb:control+leftArrow`, `kb:control+rightArrow`. `nvda/source/editableText.py:275`. Core: caret and editing (hot path). Verbatim has it: test-coverage "Caret keys".
- [ ] `EditableText.caret_moveByParagraph`: moves the caret by paragraph and speaks it. `nvda/source/editableText.py:278`. Core: caret and editing (hot path). Verbatim has it: test-coverage "Caret keys".
- [ ] `EditableText.caret_previousSentence`: Alt+Up: moves to the previous sentence and speaks it. Keys: `kb:alt+upArrow`. `nvda/source/editableText.py:283`. Core: caret and editing (hot path). Verbatim has it: test-coverage "Moving by sentence".
- [ ] `EditableText.caret_nextSentence`: Alt+Down: moves to the next sentence and speaks it. Keys: `kb:alt+downArrow`. `nvda/source/editableText.py:288`. Core: caret and editing (hot path). Verbatim has it: test-coverage "Moving by sentence".
- [ ] `EditableText.caret_backspaceCharacter`: Backspace: speaks the character erased. Keys: `kb:backspace`, `kb:shift+backspace`. `nvda/source/editableText.py:323`. Core: caret and editing (hot path). Verbatim has it: test-coverage "Backspace and Delete".
- [ ] `EditableText.caret_backspaceWord`: Control+Backspace: speaks the word erased. Keys: `kb:control+backspace`. `nvda/source/editableText.py:326`. Core: caret and editing (hot path). Verbatim has it: test-coverage "Backspace and Delete".
- [ ] `EditableText.caret_deleteCharacter`: Delete: speaks the character now at the caret. Keys: `kb:delete`, `kb:shift+delete`, `kb:numpadDelete`, `kb:shift+numpadDelete`. `nvda/source/editableText.py:344`. Core: caret and editing (hot path). Verbatim has it: test-coverage "Backspace and Delete".
- [ ] `EditableText.caret_deleteWord`: Control+Delete: speaks the word now at the caret. Keys: `kb:control+delete`, `kb:control+numpadDelete`. `nvda/source/editableText.py:347`. Core: caret and editing (hot path). Verbatim has it: test-coverage "Backspace and Delete".
- [ ] `EditableText.caret_previousParagraph`: Control+Up: moves to the previous paragraph and speaks it. Keys: `kb:control+upArrow`. `nvda/source/editableText.py:377`. Core: caret and editing (hot path). Verbatim has it: test-coverage "Caret keys".
- [ ] `EditableText.caret_nextParagraph`: Control+Down: moves to the next paragraph and speaks it. Keys: `kb:control+downArrow`. `nvda/source/editableText.py:382`. Core: caret and editing (hot path). Verbatim has it: test-coverage "Caret keys".
- [ ] `EditableTextWithoutAutoSelectDetection.caret_changeSelection`: Shift with a movement key: speaks what was selected and unselected. Keys: `kb:shift+upArrow`, `kb:shift+downArrow`, `kb:shift+leftArrow`, `kb:shift+rightArrow`, `kb:shift+pageUp`, `kb:shift+pageDown`, `kb:shift+control+leftArrow`, `kb:shift+control+rightArrow`, `kb:shift+control+upArrow`, `kb:shift+control+downArrow`, `kb:shift+home`, `kb:shift+end`, `kb:shift+control+home`, `kb:shift+control+end`, `kb:control+a`. Local layouts (5 bindings: an, ca, es, es_CO, gl), matched as NVDA's key layouts, the `gestures.ini` file of each NVDA locale folder. `nvda/source/editableText.py:480`, `nvda/source/editableText.py:514`. Core: caret and editing (hot path). Verbatim has it: test-coverage "Selecting with Shift".
- [ ] `reportCurrentLine`: Reports the current line under the application cursor. Pressing this key twice will spell the current line. Pressing three times will spell the line using character descriptions. Keys: `kb(desktop):NVDA+upArrow`, `kb(laptop):NVDA+l`. `nvda/source/globalCommands.py:308`. Core: caret report command; borderline, decided later. Not in Verbatim yet.
- [ ] `reportCurrentSelection`: Announces the current selection in edit controls and documents. Pressing twice spells this information. Pressing three times spells it using character descriptions. Pressing four times shows it in a browsable message. Keys: `kb(desktop):NVDA+shift+upArrow`, `kb(laptop):NVDA+shift+s`. `nvda/source/globalCommands.py:427`. Core: caret report command; borderline, decided later. Not in Verbatim yet.
- [ ] `reportCaretLocation`: Reports information about the location of the text at the caret, or location of the currently focused object if there is no caret. `nvda/source/globalCommands.py:1608`. Core: review and navigation command; borderline, decided later. Verbatim has it: test-coverage "Caret location (with "Not supported" and "No caret" where NVDA falls back)".
- [ ] `reportFocusObjectLocation`: Reports information about the location of the currently focused object. `nvda/source/globalCommands.py:1622`. Core: review and navigation command; borderline, decided later. Not in Verbatim yet.
- [ ] `caretPos_currentDimensions`: Reports information about the location of the text or object at the position of system caret. Pressing twice may provide further detail. Keys: `kb:NVDA+numpadDelete`, `kb(laptop):NVDA+delete`. `nvda/source/globalCommands.py:1653`. Core: review and navigation command; borderline, decided later. Verbatim has it: test-coverage "Caret location".
- [ ] `EditableTextBase.event_typedCharacter`: echoes a typed character and word. `nvda/source/NVDAObjects/behaviors.py:303`. Core: base behaviours, event speech (extensions-first.md). Verbatim has it: test-coverage "Typed character echo".
- [ ] `EditableTextWithAutoSelectDetection.event_gainFocus`: speaks the newly focused object. `nvda/source/NVDAObjects/behaviors.py:338`. Core: base behaviours, event speech (extensions-first.md). Verbatim has it: test-coverage "Focus announcement".
- [ ] `EditableTextWithAutoSelectDetection.event_loseFocus`: ends what was kept for the focus that left. `nvda/source/NVDAObjects/behaviors.py:342`. Core: base behaviours, event speech (extensions-first.md). Not in Verbatim yet.
- [ ] `EditableTextWithAutoSelectDetection.event_caret`: speaks the caret's movement. `nvda/source/NVDAObjects/behaviors.py:346`. Core: base behaviours, event speech (extensions-first.md). Verbatim has it: test-coverage "Caret keys".
- [ ] `EditableTextWithAutoSelectDetection.event_textChange`: reads and speaks new text. `nvda/source/NVDAObjects/behaviors.py:351`. Core: base behaviours, event speech (extensions-first.md). Verbatim has it: test-coverage "Terminals: New output and floods".
- [ ] `EditableTextWithAutoSelectDetection.event_textInsert`: text inserted. `nvda/source/NVDAObjects/behaviors.py:354`. Core: base behaviours, event speech (extensions-first.md). Not in Verbatim yet.
- [ ] `EditableTextWithAutoSelectDetection.event_textRemove`: text removed. `nvda/source/NVDAObjects/behaviors.py:357`. Core: base behaviours, event speech (extensions-first.md). Not in Verbatim yet.
- [ ] `Edit.event_caret`: speaks the caret's movement. `nvda/source/NVDAObjects/window/edit.py:1068`. Core: Edit and RichEdit text. Verbatim has it: test-coverage "Caret keys".
- [ ] `Edit.event_valueChange`: speaks a changed value. `nvda/source/NVDAObjects/window/edit.py:1083`. Core: Edit and RichEdit text. Verbatim has it: test-coverage "Value changes and sliders".
- [ ] Setting `documentNavigation.wordSegmentationStandard`, `featureFlag(optionsEnum="WordNavigationUnitFlag", behaviorOfDefault="Auto")`. `nvda/source/config/configSpec.py:291`. port: the settings package (M4.3's, Dickson, 2026-10-08): word segmentation standard. Not in Verbatim yet.

#### Terminals

- [ ] Class `EnhancedLegacyWinConsole`: a legacy console with enhanced typed character support. `nvda/source/NVDAObjects/IAccessible/winConsole.py:15`. Core: console windows. Not in Verbatim yet.
- [ ] Class `LegacyWinConsole`: a legacy console read without UI Automation. `nvda/source/NVDAObjects/IAccessible/winConsole.py:26`. Core: console windows. Not in Verbatim yet.
- [ ] Class `ConsoleUIATextInfo`: the console host's text, with its range quirks. `nvda/source/NVDAObjects/UIA/winConsoleUIA.py:39`. Core: terminals. Verbatim has it: test-coverage "Console windows".
- [ ] Class `ConsoleUIATextInfoWorkaroundEndInclusive`: the older console host's end-inclusive ranges. `nvda/source/NVDAObjects/UIA/winConsoleUIA.py:130`. Core: terminals. Verbatim has it: test-coverage "Console windows".
- [ ] Class `consoleUIAWindow`: the console window around the console's text. `nvda/source/NVDAObjects/UIA/winConsoleUIA.py:356`. Core: terminals. Verbatim has it: test-coverage "Console windows".
- [ ] Class `WinConsoleUIA`: a console read through UI Automation. `nvda/source/NVDAObjects/UIA/winConsoleUIA.py:361`. Core: terminals. Verbatim has it: test-coverage "Console windows".
- [ ] Class `_WinTerminalUIATextInfo`: Windows Terminal's text. `nvda/source/NVDAObjects/UIA/winConsoleUIA.py:450`. Core: terminals. Verbatim has it: test-coverage "Terminals".
- [ ] Class `_DiffBasedWinTerminalUIA`: Windows Terminal read by comparing its text. `nvda/source/NVDAObjects/UIA/winConsoleUIA.py:463`. Core: terminals. Verbatim has it: test-coverage "Terminals".
- [ ] Class `_NotificationsBasedWinTerminalUIA`: Windows Terminal read from its notifications. `nvda/source/NVDAObjects/UIA/winConsoleUIA.py:479`. Core: terminals. Not in Verbatim yet.
- [ ] Class `WinConsole`: a legacy console window. `nvda/source/NVDAObjects/window/winConsole.py:16`. Core: console windows. Not in Verbatim yet.
- [ ] `toggleReportDynamicContentChanges`: Toggles on and off the reporting of dynamic content changes, such as new text in dos console windows. Keys: `kb:NVDA+5`. `nvda/source/globalCommands.py:3374`. Core: toggle of a hot-path feature (extensions-first.md). Verbatim has it: test-coverage "Report new output".
- [ ] `Terminal.event_gainFocus`: speaks the newly focused object. `nvda/source/NVDAObjects/behaviors.py:519`. Core: base behaviours, event speech (extensions-first.md). Verbatim has it: test-coverage "Focus announcement".
- [ ] `Terminal.event_loseFocus`: ends what was kept for the focus that left. `nvda/source/NVDAObjects/behaviors.py:523`. Core: base behaviours, event speech (extensions-first.md). Not in Verbatim yet.
- [ ] `LiveText.event_textChange`: reads and speaks new text. `nvda/source/NVDAObjects/behaviors.py:420`. Core: terminals. Verbatim has it: test-coverage "Terminals: New output and floods".
- [ ] `Terminal.event_textChange`: reads and speaks new text. `nvda/source/NVDAObjects/behaviors.py:532`. Core: terminals. Verbatim has it: test-coverage "Terminals: New output and floods".
- [ ] `EnhancedTermTypedCharSupport.event_typedCharacter`: echoes a typed character and word. `nvda/source/NVDAObjects/behaviors.py:572`. Core: base behaviours, event speech (extensions-first.md). Verbatim has it: test-coverage "Typed character echo".
- [ ] `EnhancedTermTypedCharSupport.event_textChange`: reads and speaks new text. `nvda/source/NVDAObjects/behaviors.py:591`. Core: base behaviours, event speech (extensions-first.md). Verbatim has it: test-coverage "Terminals: New output and floods".
- [ ] `EnhancedTermTypedCharSupport.flush_queuedChars`: Enter, Tab and the like in a terminal: speaks the typed characters held back. Keys: `kb:enter`, `kb:numpadEnter`, `kb:tab`, `kb:control+c`, `kb:control+d`, `kb:control+pause`. `nvda/source/NVDAObjects/behaviors.py:605`. Core: base behaviours, event speech (extensions-first.md). Verbatim has it: test-coverage "Typing in terminals".
- [ ] `WinConsoleUIA.event_UIA_notification`: speaks a UI Automation notification. `nvda/source/NVDAObjects/UIA/winConsoleUIA.py:431`. Core: terminals. Verbatim has it: test-coverage "UIA notifications".
- [ ] `_DiffBasedWinTerminalUIA.event_UIA_notification`: speaks a UI Automation notification. `nvda/source/NVDAObjects/UIA/winConsoleUIA.py:474`. Core: terminals. Verbatim has it: test-coverage "UIA notifications".
- [ ] `_NotificationsBasedWinTerminalUIA.event_UIA_notification`: speaks a UI Automation notification. `nvda/source/NVDAObjects/UIA/winConsoleUIA.py:494`. Core: terminals. Verbatim has it: test-coverage "UIA notifications".
- [ ] `WinConsole.event_becomeNavigatorObject`: runs when the object becomes the navigator. `nvda/source/NVDAObjects/window/winConsole.py:48`. Core: console windows. Not in Verbatim yet.
- [ ] `WinConsole.event_gainFocus`: speaks the newly focused object. `nvda/source/NVDAObjects/window/winConsole.py:59`. Core: console windows. Verbatim has it: test-coverage "Focus announcement".
- [ ] `WinConsole.event_loseFocus`: ends what was kept for the focus that left. `nvda/source/NVDAObjects/window/winConsole.py:66`. Core: console windows. Not in Verbatim yet.
- [ ] `WinConsole.event_nameChange`: speaks a changed name. `nvda/source/NVDAObjects/window/winConsole.py:71`. Core: console windows. Verbatim has it: test-coverage "Focus announcement".
- [ ] `WinConsole.caret_backspaceCharacter`: Backspace: speaks the character erased. `nvda/source/NVDAObjects/window/winConsole.py:77`. Core: console windows. Verbatim has it: test-coverage "Backspace and Delete".
- [ ] `WinConsole.close`: Alt+F4 in a console window: closes it. Keys: `kb:alt+f4`. `nvda/source/NVDAObjects/window/winConsole.py:84`. Core: console windows. Verbatim has it: test-coverage "Console windows".
- [ ] `WinConsole.flush_queuedChars`: Enter, Tab and the like in a terminal: speaks the typed characters held back. Keys: `kb:enter`, `kb:numpadEnter`, `kb:tab`, `kb:control+c`, `kb:control+d`, `kb:control+pause`. `nvda/source/NVDAObjects/window/winConsole.py:107`. Core: console windows. Verbatim has it: test-coverage "Typing in terminals".
- [ ] Setting `terminals.speakPasswords`, `boolean(default=false)`. `nvda/source/config/configSpec.py:316`. port: terminal setting. Verbatim has it: test-coverage "Terminal settings".
- [ ] Setting `terminals.keyboardSupportInLegacy`, `boolean(default=True)`. `nvda/source/config/configSpec.py:317`. port: terminal setting. Not in Verbatim yet.
- [ ] Setting `terminals.diffAlgo`, `option("auto", "dmp", "difflib", default="auto")`. `nvda/source/config/configSpec.py:318`. covered: Verbatim's terminal model (parity/terminals.md). Verbatim has it: test-coverage "Terminals".
- [ ] Setting `terminals.wtStrategy`, `featureFlag(optionsEnum="WindowsTerminalStrategyFlag", behaviorOfDefault="diffing")`. `nvda/source/config/configSpec.py:319`. covered: Verbatim's terminal model (parity/terminals.md). Verbatim has it: test-coverage "Terminals".

#### Keys and typing

- [ ] `toggleKeyboardLayout`: Toggles between desktop and laptop keyboard layout. `nvda/source/globalCommands.py:621`. Core: key intake (hot path). Verbatim has it: test-coverage "Laptop layout (the layout itself; no toggle command)".
- [ ] `toggleSpeakTypedCharacters`: Cycles through options for when to speak typed characters. Keys: `kb:NVDA+2`. `nvda/source/globalCommands.py:640`. Core: toggle of a hot-path feature (extensions-first.md). Verbatim has it: test-coverage "Speak typed characters".
- [ ] `toggleSpeakTypedWords`: Cycles through options for when to speak typed words. Keys: `kb:NVDA+3`. `nvda/source/globalCommands.py:656`. Core: toggle of a hot-path feature (extensions-first.md). Verbatim has it: test-coverage "Speak typed words".
- [ ] `toggleSpeakCommandKeys`: Toggles on and off the speaking of command keys. Keys: `kb:NVDA+4`. `nvda/source/globalCommands.py:672`. Core: toggle of a hot-path feature (extensions-first.md). Not in Verbatim yet.
- [ ] `passNextKeyThrough`: The next key that is pressed will not be handled at all by NVDA, it will be passed directly through to Windows. Keys: `kb:NVDA+f2`. `nvda/source/globalCommands.py:3439`. Core: key intake (hot path). Not in Verbatim yet.
- [ ] Setting `keyboard.NVDAModifierKeys`, `integer(1, 7, default=6)`. `nvda/source/config/configSpec.py:200`. port: keyboard setting. Verbatim has it: test-coverage "Verbatim key choices and share mode".
- [ ] Setting `keyboard.keyboardLayout`, `string(default="desktop")`. `nvda/source/config/configSpec.py:201`. port: keyboard setting. Verbatim has it: test-coverage "Laptop layout".
- [ ] Setting `keyboard.speakTypedCharacters`, `integer(default=1,min=0,max=2)`. `nvda/source/config/configSpec.py:203`. port: keyboard setting. Verbatim has it: test-coverage "Speak typed characters".
- [ ] Setting `keyboard.speakTypedWords`, `integer(default=0,min=0,max=2)`. `nvda/source/config/configSpec.py:205`. port: keyboard setting. Verbatim has it: test-coverage "Speak typed words".
- [ ] Setting `keyboard.beepForLowercaseWithCapslock`, `boolean(default=true)`. `nvda/source/config/configSpec.py:206`. port: NVDA's Caps Lock lowercase beep. Not in Verbatim yet.
- [ ] Setting `keyboard.speakCommandKeys`, `boolean(default=false)`. `nvda/source/config/configSpec.py:207`. port: keyboard setting. Not in Verbatim yet.
- [ ] Setting `keyboard.speechInterruptForCharacters`, `boolean(default=true)`. `nvda/source/config/configSpec.py:208`. port: keyboard setting. Verbatim has it: test-coverage "Speech interrupt settings".
- [ ] Setting `keyboard.speechInterruptForEnter`, `boolean(default=true)`. `nvda/source/config/configSpec.py:209`. port: keyboard setting. Verbatim has it: test-coverage "Speech interrupt settings".
- [ ] Setting `keyboard.allowSkimReadingInSayAll`, `boolean(default=False)`. `nvda/source/config/configSpec.py:210`. port: keyboard setting. Not in Verbatim yet.
- [ ] Setting `keyboard.alertForSpellingErrors`, `boolean(default=True)`. `nvda/source/config/configSpec.py:211`. port: keyboard setting. Not in Verbatim yet.
- [ ] Setting `keyboard.handleInjectedKeys`, `boolean(default=true)`. `nvda/source/config/configSpec.py:212`. port: keyboard setting. Not in Verbatim yet.
- [ ] Setting `keyboard.multiPressTimeout`, `integer(default=500, min=100, max=20000)`. `nvda/source/config/configSpec.py:213`. port: keyboard setting. Not in Verbatim yet.
- [ ] Setting `editableText.caretMoveTimeoutMs`, `integer(min=0, max=2000, default=100)`. `nvda/source/config/configSpec.py:363`. port: caret watch timing. Not in Verbatim yet.

#### Speech and audio

- [ ] `firstValueSynthRing`: Set the first value of the current setting in the synth settings ring. `nvda/source/globalCommands.py:511`. Core: the speech settings ring is the speech process's (design.md, "Core"). Not in Verbatim yet.
- [ ] `lastValueSynthRing`: Set the last value of the current setting in the synth settings ring. `nvda/source/globalCommands.py:524`. Core: the speech settings ring is the speech process's (design.md, "Core"). Not in Verbatim yet.
- [ ] `increaseSynthSetting`: Increases the currently active setting in the synth settings ring. Keys: `kb(desktop):NVDA+control+upArrow`, `kb(laptop):NVDA+shift+control+upArrow`. `nvda/source/globalCommands.py:538`. Core: the speech settings ring is the speech process's (design.md, "Core"). Not in Verbatim yet.
- [ ] `increaseLargeSynthSetting`: Increases the currently active setting in the synth settings ring in a larger step. Keys: `kb(desktop):NVDA+control+pageUp`, `kb(laptop):NVDA+shift+control+pageUp`. `nvda/source/globalCommands.py:552`. Core: the speech settings ring is the speech process's (design.md, "Core"). Not in Verbatim yet.
- [ ] `decreaseSynthSetting`: Decreases the currently active setting in the synth settings ring. Keys: `kb(desktop):NVDA+control+downArrow`, `kb(laptop):NVDA+control+shift+downArrow`. `nvda/source/globalCommands.py:566`. Core: the speech settings ring is the speech process's (design.md, "Core"). Not in Verbatim yet.
- [ ] `decreaseLargeSynthSetting`: Decreases the currently active setting in the synth settings ring in a larger step. Keys: `kb(desktop):NVDA+control+pageDown`, `kb(laptop):NVDA+control+shift+pageDown`. `nvda/source/globalCommands.py:580`. Core: the speech settings ring is the speech process's (design.md, "Core"). Not in Verbatim yet.
- [ ] `nextSynthSetting`: Moves to the next available setting in the synth settings ring. Keys: `kb(desktop):NVDA+control+rightArrow`, `kb(laptop):NVDA+shift+control+rightArrow`. `nvda/source/globalCommands.py:594`. Core: the speech settings ring is the speech process's (design.md, "Core"). Not in Verbatim yet.
- [ ] `previousSynthSetting`: Moves to the previous available setting in the synth settings ring. Keys: `kb(desktop):NVDA+control+leftArrow`, `kb(laptop):NVDA+shift+control+leftArrow`. `nvda/source/globalCommands.py:608`. Core: the speech settings ring is the speech process's (design.md, "Core"). Not in Verbatim yet.
- [ ] `toggleDelayedCharacterDescriptions`: Toggles on and off delayed descriptions for characters on cursor movement. `nvda/source/globalCommands.py:1368`. Core: toggle of the settings package's delayed character descriptions. Not in Verbatim yet.
- [ ] Setting `speech.synth`, `string(default=auto)`. `nvda/source/config/configSpec.py:36`. port: synthesizer choice. Verbatim has it: test-coverage "Synthesizer switching".
- [ ] Setting `speech.delayedCharacterDescriptions`, `boolean(default=false)`. `nvda/source/config/configSpec.py:49`. port: the settings package (M4.3's, Dickson, 2026-10-08): delayed character descriptions. Not in Verbatim yet.
- [ ] Setting `speech.trimLeadingSilence`, `boolean(default=true)`. `nvda/source/config/configSpec.py:51`. port: speech and audio pipeline. Not in Verbatim yet.
- [ ] Setting `speech.sayAllReadingUnit`, `featureFlag(optionsEnum="SayAllReadingUnitFlag", behaviorOfDefault="sentence")`. `nvda/source/config/configSpec.py:53`. port: say all settings. Verbatim has it: test-coverage "Say all settings".
- [ ] Setting `speech/__many__.capPitchChange`, `integer(default=30,min=-100,max=100)`. `nvda/source/config/configSpec.py:56`. port: capitals and spelling. Not in Verbatim yet.
- [ ] Setting `speech/__many__.sayCapForCapitals`, `boolean(default=false)`. `nvda/source/config/configSpec.py:57`. port: the settings package's say "cap" before capitals (Dickson, 2026-10-08). Not in Verbatim yet.
- [ ] Setting `speech/__many__.beepForCapitals`, `boolean(default=false)`. `nvda/source/config/configSpec.py:58`. covered: themes' capital indication by word or sound. Verbatim has it: test-coverage "Themes and sounds".
- [ ] Setting `speech/__many__.useSpellingFunctionality`, `boolean(default=true)`. `nvda/source/config/configSpec.py:59`. port: capitals and spelling. Verbatim has it: test-coverage "Spelling, capitals and character descriptions".
- [ ] Setting `audio.outputDevice`, `string(default=default)`. `nvda/source/config/configSpec.py:63`. port: audio pipeline. Not in Verbatim yet.
- [ ] Setting `audio.soundVolumeFollowsVoice`, `boolean(default=false)`. `nvda/source/config/configSpec.py:65`. port: audio pipeline. Not in Verbatim yet.
- [ ] Setting `audio.soundVolume`, `integer(default=100, min=0, max=100)`. `nvda/source/config/configSpec.py:66`. port: audio pipeline. Not in Verbatim yet.
- [ ] Setting `audio.audioAwakeTime`, `integer(default=30, min=0, max=3600)`. `nvda/source/config/configSpec.py:67`. port: audio pipeline. Not in Verbatim yet.
- [ ] Setting `audio.whiteNoiseVolume`, `integer(default=0, min=0, max=100)`. `nvda/source/config/configSpec.py:68`. port: audio pipeline. Not in Verbatim yet.

#### Review and navigation (Core, decided later)

- [ ] `reviewMode_next`: Switches to the next review mode (e.g. object, document or screen) and positions the review position at the point of the navigator object. Keys: `kb:NVDA+numpad7`, `kb(laptop):NVDA+pageUp`. `nvda/source/globalCommands.py:1455`. Core: review and navigation command; borderline, decided later. Not in Verbatim yet.
- [ ] `reviewMode_previous`: Switches to the previous review mode (e.g. object, document or screen) and positions the review position at the point of the navigator object. Keys: `kb:NVDA+numpad1`, `kb(laptop):NVDA+pageDown`. `nvda/source/globalCommands.py:1476`. Core: review and navigation command; borderline, decided later. Not in Verbatim yet.
- [ ] `toggleSimpleReviewMode`: Toggles simple review mode on and off. `nvda/source/globalCommands.py:1493`. Core: toggle of a hot-path feature (extensions-first.md). Not in Verbatim yet.
- [ ] `navigatorObject_current`: Reports the current navigator object. Pressing twice spells this information, and pressing three times Copies name and value of this object to the clipboard. Keys: `kb:NVDA+numpad5`, `kb(laptop):NVDA+shift+o`. `nvda/source/globalCommands.py:1515`. Core: review and navigation command; borderline, decided later. Verbatim has it: test-coverage "Report current object". The second and third presses read the selection or the caret's line only for an edit field, a document or a terminal, where NVDA reads them for any object with a text interface (`nvda/source/globalCommands.py:1530` to 1557; `docs/parity/review.md`, "Report current object pressed again").
- [ ] `reportReviewCursorLocation`: Reports information about the location of the text at the review cursor, or location of the navigator object if there is no text under review cursor. `nvda/source/globalCommands.py:1584`. Core: review and navigation command; borderline, decided later. Verbatim has it: test-coverage "Review location".
- [ ] `reportCurrentNavigatorObjectLocation`: Reports information about the location of the current navigator object. `nvda/source/globalCommands.py:1595`. Core: review and navigation command; borderline, decided later. Not in Verbatim yet.
- [ ] `navigatorObject_currentDimensions`: Reports information about the location of the text or object at the review cursor. Pressing twice may provide further detail. Keys: `kb:NVDA+shift+numpadDelete`, `kb(laptop):NVDA+shift+delete`. `nvda/source/globalCommands.py:1635`. Core: review and navigation command; borderline, decided later. Verbatim has it: test-coverage "Review location".
- [ ] `navigatorObject_toFocus`: Sets the navigator object to the current focus, and the review cursor to the position of the caret inside it, if possible. Keys: `kb:NVDA+numpadMinus`, `kb(laptop):NVDA+backspace`. `nvda/source/globalCommands.py:1668`. Core: review and navigation command; borderline, decided later. Verbatim has it: test-coverage "To focus".
- [ ] `navigatorObject_moveFocus`: Pressed once sets the keyboard focus to the navigator object, pressed twice sets the system caret to the position of the review cursor. Keys: `kb:NVDA+shift+numpadMinus`, `kb(laptop):NVDA+shift+backspace`. `nvda/source/globalCommands.py:1694`. Core: review and navigation command; borderline, decided later. Not in Verbatim yet.
- [ ] `navigatorObject_parent`: Moves the navigator object to the object containing it. Keys: `kb:NVDA+numpad8`, `kb(laptop):NVDA+shift+upArrow`. `nvda/source/globalCommands.py:1738`. Core: review and navigation command; borderline, decided later. Verbatim has it: test-coverage "Parent".
- [ ] `navigatorObject_next`: Moves the navigator object to the next object. Keys: `kb:NVDA+numpad6`, `kb(laptop):NVDA+shift+rightArrow`. `nvda/source/globalCommands.py:1769`. Core: review and navigation command; borderline, decided later. Verbatim has it: test-coverage "Next sibling".
- [ ] `navigatorObject_previous`: Moves the navigator object to the previous object. Keys: `kb:NVDA+numpad4`, `kb(laptop):NVDA+shift+leftArrow`. `nvda/source/globalCommands.py:1799`. Core: review and navigation command; borderline, decided later. Verbatim has it: test-coverage "Previous sibling".
- [ ] `navigatorObject_firstChild`: Moves the navigator object to the first object inside it. Keys: `kb:NVDA+numpad2`, `kb(laptop):NVDA+shift+downArrow`. `nvda/source/globalCommands.py:1828`. Core: review and navigation command; borderline, decided later. Verbatim has it: test-coverage "First child".
- [ ] `review_activate`: Performs the default action on the current navigator object (example: presses it if it is a button). Keys: `kb:NVDA+numpadEnter`, `kb(laptop):NVDA+enter`. `nvda/source/globalCommands.py:1862`. Core: review and navigation command; borderline, decided later. Verbatim has it: test-coverage "Activate".
- [ ] `review_top`: Moves the review cursor to the top line of the current navigator object and speaks it. Keys: `kb:shift+numpad7`, `kb(laptop):NVDA+control+home`. `nvda/source/globalCommands.py:1913`. Core: review and navigation command; borderline, decided later. Verbatim has it: test-coverage "Top".
- [ ] `review_previousLine`: Moves the review cursor to the previous line of the current navigator object and speaks it. Keys: `kb:numpad7`, `kb(laptop):NVDA+upArrow`. `nvda/source/globalCommands.py:1939`. Core: review and navigation command; borderline, decided later. Verbatim has it: test-coverage "Previous line".
- [ ] `review_currentLine`: Reports the line of the current navigator object where the review cursor is situated. If this key is pressed twice, the current line will be spelled. Pressing three times will spell the line using character descriptions. Keys: `kb:numpad8`, `kb(laptop):NVDA+shift+.`. `nvda/source/globalCommands.py:1975`. Core: review and navigation command; borderline, decided later. Verbatim has it: test-coverage "Current line".
- [ ] `review_nextLine`: Moves the review cursor to the next line of the current navigator object and speaks it. Keys: `kb:numpad9`, `kb(laptop):NVDA+downArrow`. `nvda/source/globalCommands.py:2001`. Core: review and navigation command; borderline, decided later. Verbatim has it: test-coverage "Next line".
- [ ] `review_previousPage`: Moves the review cursor to the previous page of the current navigator object and speaks it. Keys: `kb:NVDA+pageUp`, `kb(laptop):NVDA+shift+pageUp`. `nvda/source/globalCommands.py:2040`. Core: review and navigation command; borderline, decided later. Verbatim has it: test-coverage "Review previous and next page".
- [ ] `review_nextPage`: Moves the review cursor to the next page of the current navigator object and speaks it. Keys: `kb:NVDA+pageDown`, `kb(laptop):NVDA+shift+pageDown`. `nvda/source/globalCommands.py:2074`. Core: review and navigation command; borderline, decided later. Verbatim has it: test-coverage "Review previous and next page".
- [ ] `review_bottom`: Moves the review cursor to the bottom line of the current navigator object and speaks it. Keys: `kb:shift+numpad9`, `kb(laptop):NVDA+control+end`. `nvda/source/globalCommands.py:2112`. Core: review and navigation command; borderline, decided later. Verbatim has it: test-coverage "Bottom".
- [ ] `review_previousWord`: Moves the review cursor to the previous word of the current navigator object and speaks it. Keys: `kb:numpad4`, `kb(laptop):NVDA+control+leftArrow`. `nvda/source/globalCommands.py:2137`. Core: review and navigation command; borderline, decided later. Verbatim has it: test-coverage "Previous word".
- [ ] `review_currentWord`: Speaks the word of the current navigator object where the review cursor is situated. Pressing twice spells the word. Pressing three times spells the word using character descriptions. Keys: `kb:numpad5`, `kb(laptop):NVDA+control+.`. Local layouts (5 bindings: ar, fa, fr, ru, uk), matched as NVDA's key layouts, the `gestures.ini` file of each NVDA locale folder. `nvda/source/globalCommands.py:2173`. Core: review and navigation command; borderline, decided later. Verbatim has it: test-coverage "Current word".
- [ ] `review_nextWord`: Moves the review cursor to the next word of the current navigator object and speaks it. Keys: `kb:numpad6`, `kb(laptop):NVDA+control+rightArrow`. `nvda/source/globalCommands.py:2199`. Core: review and navigation command; borderline, decided later. Verbatim has it: test-coverage "Next word".
- [ ] `review_startOfLine`: Moves the review cursor to the first character of the line where it is situated in the current navigator object and speaks it. Keys: `kb:shift+numpad1`, `kb(laptop):NVDA+home`. `nvda/source/globalCommands.py:2238`. Core: review and navigation command; borderline, decided later. Verbatim has it: test-coverage "Start of line".
- [ ] `review_previousCharacter`: Moves the review cursor to the previous character of the current navigator object and speaks it. Keys: `kb:numpad1`, `kb(laptop):NVDA+leftArrow`. `nvda/source/globalCommands.py:2266`. Core: review and navigation command; borderline, decided later. Verbatim has it: test-coverage "Previous character".
- [ ] `review_currentCharacter`: Reports the character of the current navigator object where the review cursor is situated. Pressing twice reports a description or example of that character. Pressing three times reports the numeric value of the character in decimal and hexadecimal. Keys: `kb:numpad2`, `kb(laptop):NVDA+.`. Local layouts (5 bindings: ar, fa, fr, ru, uk), matched as NVDA's key layouts, the `gestures.ini` file of each NVDA locale folder. `nvda/source/globalCommands.py:2306`. Core: review and navigation command; borderline, decided later. Verbatim has it: test-coverage "Current character".
- [ ] `review_nextCharacter`: Moves the review cursor to the next character of the current navigator object and speaks it. Keys: `kb:numpad3`, `kb(laptop):NVDA+rightArrow`. `nvda/source/globalCommands.py:2351`. Core: review and navigation command; borderline, decided later. Verbatim has it: test-coverage "Next character".
- [ ] `review_endOfLine`: Moves the review cursor to the last character of the line where it is situated in the current navigator object and speaks it. Keys: `kb:shift+numpad3`, `kb(laptop):NVDA+end`. `nvda/source/globalCommands.py:2389`. Core: review and navigation command; borderline, decided later. Verbatim has it: test-coverage "End of line".
- [ ] `review_startOfSelection`: Moves the review cursor to the first character of the selection, and speaks it. Keys: `kb:NVDA+alt+home`. `nvda/source/globalCommands.py:2417`. Core: review and navigation command; borderline, decided later. Verbatim has it: test-coverage "Selection start and end".
- [ ] `review_endOfSelection`: Moves the review cursor to the last character of the selection, and speaks it. Keys: `kb:NVDA+alt+end`. `nvda/source/globalCommands.py:2445`. Core: review and navigation command; borderline, decided later. Verbatim has it: test-coverage "Selection start and end".
- [ ] `review_currentSymbol`: Reports the symbol where the review cursor is positioned. Pressed twice, shows the symbol and the text used to speak it in browse mode. `nvda/source/globalCommands.py:2482`. Core: review and navigation command; borderline, decided later. Not in Verbatim yet.
- [ ] `review_sayAll`: Reads from the review cursor up to the end of the current text, moving the review cursor as it goes. Keys: `kb:numpadPlus`, `kb(laptop):NVDA+shift+a`. `nvda/source/globalCommands.py:2649`. Core: say-all command; borderline, decided later. Verbatim has it: test-coverage "Say all from review".
- [ ] `sayAll`: Reads from the system caret up to the end of the text, moving the caret as it goes. Keys: `kb(desktop):NVDA+downArrow`, `kb(laptop):NVDA+a`. `nvda/source/globalCommands.py:2661`. Core: say-all command; borderline, decided later. Verbatim has it: test-coverage "Say all from caret".
- [ ] `readStatusLine`: Reads the current application status bar. `nvda/source/globalCommands.py:3038`. Core: status bar; borderline, decided later. Not in Verbatim yet.
- [ ] `spellStatusLine`: Spells the current application status bar. `nvda/source/globalCommands.py:3056`. Core: status bar; borderline, decided later. Not in Verbatim yet.
- [ ] `copyStatusLine`: Copies content of the status bar of current application to the clipboard. `nvda/source/globalCommands.py:3073`. Core: status bar; borderline, decided later. Not in Verbatim yet.
- [ ] `reviewCursorToStatusLine`: Reads the current application status bar and moves navigator object into it. `nvda/source/globalCommands.py:3090`. Core: status bar; borderline, decided later. Not in Verbatim yet.
- [ ] `reportStatusLine`: Reads the current application status bar. If pressed twice, spells the information. If pressed three times, copies the status bar to the clipboard. Keys: `kb(desktop):NVDA+end`, `kb(laptop):NVDA+shift+end`. `nvda/source/globalCommands.py:3111`. Core: status bar; borderline, decided later. Verbatim has it: test-coverage "Report status bar".
- [ ] `toggleCaretMovesReviewCursor`: Toggles on and off the movement of the review cursor due to the caret moving. Keys: `kb:NVDA+6`. `nvda/source/globalCommands.py:3391`. Core: toggle of a hot-path feature (extensions-first.md). Verbatim has it: test-coverage "Follow caret toggle".
- [ ] `toggleFocusMovesNavigatorObject`: Toggles on and off the movement of the navigator object due to focus changes. Keys: `kb:NVDA+7`. `nvda/source/globalCommands.py:3408`. Core: toggle of a hot-path feature (extensions-first.md). Not in Verbatim yet.
- [ ] `review_markStartForCopy`: Marks the current position of the review cursor as the start of text to be selected or copied. Keys: `kb:NVDA+f9`. `nvda/source/globalCommands.py:4139`. Core: review and navigation command; borderline, decided later. Verbatim has it: test-coverage "Set start marker".
- [ ] `review_moveToStartMarkedForCopy`: Move the review cursor to the position marked as the start of text to be selected or copied. Keys: `kb:NVDA+shift+F9`. `nvda/source/globalCommands.py:4157`. Core: review and navigation command; borderline, decided later. Verbatim has it: test-coverage "Move to start marker".
- [ ] `review_copy`: If pressed once, the text from the previously set start marker up to and including the current position of the review cursor is selected. If pressed twice, the text is copied to the clipboard. Keys: `kb:NVDA+f10`. `nvda/source/globalCommands.py:4190`. Core: review and navigation command; borderline, decided later. Verbatim has it: test-coverage "Select then copy".
- [ ] `navigatorObject_nextInFlow`: Moves to the next object in a flattened view of the object navigation hierarchy. Keys: `kb:NVDA+numpad3`, `kb(laptop):shift+NVDA+]`. Local layouts (15 bindings: ar, bs, ca, da, de, es, fi, fr, gl, hr, it, pt_PT, sr, tr, uk), matched as NVDA's key layouts, the `gestures.ini` file of each NVDA locale folder. `nvda/source/globalCommands.py:4616`. Core: review and navigation command; borderline, decided later. Not in Verbatim yet.
- [ ] `navigatorObject_previousInFlow`: Moves to the previous object in a flattened view of the object navigation hierarchy. Keys: `kb:NVDA+numpad9`, `kb(laptop):shift+NVDA+[`. Local layouts (15 bindings: ar, bs, ca, da, de, es, fi, fr, gl, hr, it, pt_PT, sr, tr, uk), matched as NVDA's key layouts, the `gestures.ini` file of each NVDA locale folder. `nvda/source/globalCommands.py:4654`. Core: review and navigation command; borderline, decided later. Not in Verbatim yet.
- [ ] Local layouts for `review_currentLine` (its command is above): `kb(laptop):shift+NVDA+ز` (ar), `kb(laptop):NVDA+shift+.` (fa), `kb(laptop):nvda+shift+;` (fr), `kb(laptop):NVDA+shift+ю` (ru), `kb(laptop):NVDA+shift+ю` (uk); the `gestures.ini` file of each NVDA locale folder. port: key layouts are matched for familiarity.
- [ ] Setting `reviewCursor.simpleReviewMode`, `boolean(default=True)`. `nvda/source/config/configSpec.py:295`. port: review cursor. Not in Verbatim yet.
- [ ] Setting `reviewCursor.followFocus`, `boolean(default=True)`. `nvda/source/config/configSpec.py:296`. port: review cursor. Not in Verbatim yet.
- [ ] Setting `reviewCursor.followCaret`, `boolean(default=True)`. `nvda/source/config/configSpec.py:297`. port: review cursor. Verbatim has it: test-coverage "Follow caret toggle".

#### Applications and sleep mode

- [ ] `toggleCurrentAppSleepMode`: Toggles sleep mode on and off for the active application. Keys: `kb(desktop):NVDA+shift+s`, `kb(laptop):NVDA+shift+z`. `nvda/source/globalCommands.py:283`. Core: sleep mode is a field of the application's record (design.md, "Core's state"). Not in Verbatim yet.

#### Verbatim's own windows: menu, settings and exit

- [ ] `quit`: Quits NVDA!. Keys: `kb:NVDA+q`. `nvda/source/globalCommands.py:2620`. Core: Verbatim's lifecycle and menu. Verbatim has it: test-coverage "Starting and exiting".
- [ ] `restart`: Restarts NVDA!. `nvda/source/globalCommands.py:2627`. Core: Verbatim's lifecycle and menu. Not in Verbatim yet.
- [ ] `showGui`: Shows the NVDA menu. Keys: `kb:NVDA+n`. `nvda/source/globalCommands.py:2636`. Core: Verbatim's lifecycle and menu. Verbatim has it: test-coverage "Show menu".
- [ ] `activateGeneralSettingsDialog`: Shows NVDA's general settings. Keys: `kb:NVDA+control+g`. `nvda/source/globalCommands.py:3475`. port: opens a settings panel. Verbatim has it: test-coverage "Settings dialog keys".
- [ ] `activateSynthesizerDialog`: Shows the NVDA synthesizer selection dialog. Keys: `kb:NVDA+control+s`. `nvda/source/globalCommands.py:3485`. port: opens a settings panel. Verbatim has it: test-coverage "Synthesizer switching".
- [ ] `activateVoiceDialog`: Shows NVDA's speech settings. Keys: `kb:NVDA+control+v`. `nvda/source/globalCommands.py:3495`. port: opens a settings panel. Verbatim has it: test-coverage "Settings dialog keys".
- [ ] `activateAudioSettingsDialog`: Shows NVDA's audio settings. Keys: `kb:NVDA+control+u`. `nvda/source/globalCommands.py:3524`. port: opens a settings panel. Not in Verbatim yet.
- [ ] `activateKeyboardSettingsDialog`: Shows NVDA's keyboard settings. Keys: `kb:NVDA+control+k`. `nvda/source/globalCommands.py:3552`. port: opens a settings panel. Not in Verbatim yet.
- [ ] `activateReviewCursorDialog`: Shows NVDA's review cursor settings. `nvda/source/globalCommands.py:3571`. port: opens a settings panel. Not in Verbatim yet.
- [ ] `activateObjectPresentationDialog`: Shows NVDA's object presentation settings. Keys: `kb:NVDA+control+o`. `nvda/source/globalCommands.py:3590`. port: opens a settings panel. Not in Verbatim yet.
- [ ] `activateAdvancedSettings`: Shows NVDA's Advanced settings. `nvda/source/globalCommands.py:3646`. port: opens a settings panel. Not in Verbatim yet.
- [ ] `saveConfiguration`: Saves the current NVDA configuration. Keys: `kb:NVDA+control+c`. `nvda/source/globalCommands.py:3731`. Core: settings persistence. Verbatim has it: test-coverage "Settings persistence".
- [ ] Setting `.schemaVersion`, `integer(min=0, default={latestSchemaVersion})`. `nvda/source/config/configSpec.py:22`. covered: Verbatim's settings file has its own format (Dickson's contract). Not in Verbatim yet.
- [ ] Setting `general.saveConfigurationOnExit`, `boolean(default=True)`. `nvda/source/config/configSpec.py:25`. port: general setting. Not in Verbatim yet.
- [ ] Setting `general.askToExit`, `boolean(default=true)`. `nvda/source/config/configSpec.py:26`. port: general setting. Not in Verbatim yet.
- [ ] Setting `general.playStartAndExitSounds`, `boolean(default=true)`. `nvda/source/config/configSpec.py:27`. port: general setting. Verbatim has it: test-coverage "Starting and exiting".
- [ ] Dialog `MainFrame` (bases: wx.Frame). `nvda/source/gui/__init__.py:142`. port: the Verbatim menu. Not in Verbatim yet.
- [ ] Dialog `ExitDialog` (bases: wx.Dialog). `nvda/source/gui/exit.py:61`. port: exit. Not in Verbatim yet.
- [ ] Dialog `MessageDialog` (bases: DpiScalingHelperMixinWithoutInit, ContextHelpMixin, wx.Dialog). `nvda/source/gui/message.py:390`. port: generic message box. Not in Verbatim yet.
- [ ] Dialog `DPIScaledDialog` (bases: wx.Dialog, DpiScalingHelperMixin). `nvda/source/gui/nvdaControls.py:258`. not applicable: wxPython helper; Verbatim's GUI toolkit has its own scaling. Not in Verbatim yet.
- [ ] Dialog `MessageDialog` (bases: gui.message.MessageDialog). `nvda/source/gui/nvdaControls.py:274`. port: generic message box. Not in Verbatim yet.
- [ ] Dialog `_ContinueCancelDialog` (bases: MessageDialog). `nvda/source/gui/nvdaControls.py:331`. port: generic message box. Not in Verbatim yet.
- [ ] Dialog `SettingsDialog`. `nvda/source/gui/settingsDialogs.py:117`. port: settings dialog. Not in Verbatim yet.
- [ ] Dialog `MultiCategorySettingsDialog`. `nvda/source/gui/settingsDialogs.py:508`. port: settings dialog. Not in Verbatim yet.
- [ ] Settings panel `GeneralSettingsPanel` (General). `nvda/source/gui/settingsDialogs.py:804`. port: settings panel. Not in Verbatim yet.
- [ ] Settings panel `SpeechSettingsPanel` (Speech). `nvda/source/gui/settingsDialogs.py:1179`. port: settings panel. Not in Verbatim yet.
- [ ] Dialog `SynthesizerSelectionDialog` (Select Synthesizer). `nvda/source/gui/settingsDialogs.py:1262`. port: synthesizer switching (test-coverage). Not in Verbatim yet.
- [ ] Settings panel `VoiceSettingsPanel` (Voice). `nvda/source/gui/settingsDialogs.py:1654`. port: settings panel. Not in Verbatim yet.
- [ ] Settings panel `KeyboardSettingsPanel` (Keyboard). `nvda/source/gui/settingsDialogs.py:2044`. port: settings panel. Not in Verbatim yet.
- [ ] Settings panel `ReviewCursorPanel` (Review Cursor). `nvda/source/gui/settingsDialogs.py:2303`. port: settings panel. Not in Verbatim yet.
- [ ] Settings panel `ObjectPresentationPanel` (Object Presentation). `nvda/source/gui/settingsDialogs.py:2438`. port: settings panel. Not in Verbatim yet.
- [ ] Settings panel `AudioPanel` (Audio). `nvda/source/gui/settingsDialogs.py:3688`. port: settings panel. Not in Verbatim yet.
- [ ] Settings panel `AdvancedPanel` (Advanced). `nvda/source/gui/settingsDialogs.py:4969`. port: settings panel. Not in Verbatim yet.
- [ ] Dialog `NVDASettingsDialog` (NVDA Settings). `nvda/source/gui/settingsDialogs.py:6666`. port: settings dialog. Not in Verbatim yet.
- [ ] Menu item `Settings...` (NVDA settings). `nvda/source/gui/__init__.py:656`. port: the Verbatim menu. Not in Verbatim yet.
- [ ] Menu item `Preferences`. `nvda/source/gui/__init__.py:674`. port: the Verbatim menu. Not in Verbatim yet.
- [ ] Menu item `Tools`. `nvda/source/gui/__init__.py:728`. port: the Verbatim menu. Not in Verbatim yet.
- [ ] Menu item `Exit` (Exit NVDA). `nvda/source/gui/__init__.py:743`. port: the Verbatim menu. Not in Verbatim yet.
- [ ] Menu item `Save configuration` (Write the current configuration to nvda.ini). `nvda/source/gui/__init__.py:834`. port: settings persistence. Not in Verbatim yet.

#### Not applicable: NVDA's own windows

- [ ] Class `NvdaDialog`: NVDA's own dialogs. `nvda/source/appModules/nvda.py:30`. not applicable: NVDA's own windows; Verbatim's GUI is its own. Not in Verbatim yet.
- [ ] Class `NvdaDialogEmptyDescription`: NVDA's own dialogs. `nvda/source/appModules/nvda.py:44`. not applicable: NVDA's own windows; Verbatim's GUI is its own. Not in Verbatim yet.
- [ ] Class `AppModule`: NVDA's own application module. `nvda/source/appModules/nvda.py:167`. not applicable: NVDA's own windows; Verbatim's GUI is its own. Not in Verbatim yet.
- [ ] `AppModule.event_appModule_loseFocus`: the application lost focus. `nvda/source/appModules/nvda.py:181`. not applicable: NVDA's own windows; Verbatim's GUI is its own. Not in Verbatim yet.
- [ ] `AppModule.event_NVDAObject_init`: adjusts objects as they are created. `nvda/source/appModules/nvda.py:198`. not applicable: NVDA's own windows; Verbatim's GUI is its own. Not in Verbatim yet.
- [ ] `AppModule.event_gainFocus`: speaks the newly focused object. `nvda/source/appModules/nvda.py:204`. not applicable: NVDA's own windows; Verbatim's GUI is its own. Verbatim has it: test-coverage "Focus announcement".
- [ ] `AppModule.event_foreground`: speaks the new foreground window. `nvda/source/appModules/nvda.py:212`. not applicable: NVDA's own windows; Verbatim's GUI is its own. Verbatim has it: test-coverage "Focus ancestry and window on switching".
- [ ] `AppModule.event_nameChange`: speaks a changed name. `nvda/source/appModules/nvda.py:219`. not applicable: NVDA's own windows; Verbatim's GUI is its own. Verbatim has it: test-coverage "Focus announcement".
- [ ] Overlay choice `NvdaDialog` in `nvda`. `nvda/source/appModules/nvda.py:247`. not applicable: NVDA's own windows; Verbatim's GUI is its own.
- [ ] Overlay choice `NvdaDialogEmptyDescription` in `nvda`. `nvda/source/appModules/nvda.py:247`. not applicable: NVDA's own windows; Verbatim's GUI is its own.
- [ ] Application module `nvda`. `nvda/source/appModules/nvda.py:1`. not applicable: NVDA's own windows; Verbatim's GUI is its own.

### Verbatim's own features

Features today's product has that NVDA lacks, rebuilt with their current speech.

- [ ] Previous and next command in a terminal (Verbatim+Alt+Up, Verbatim+Alt+Down).
- [ ] Report status bar on a terminal's status rows (Verbatim+End).
- [ ] The terminal's own reading features: keys owning the changes they cause, lists and colours (fzf, tig, Microsoft Edit), holding reads while speech waits during a flood, an unfinished word held, volatile rows (Dickson, 2026-11-19).
- [ ] Audio themes and theme management (import, export, removal), with the capital and suggestion sounds NVDA gives by setting.
- [ ] Share mode for the Verbatim key and the menu guard that masks a gesture's modifiers.
- [ ] Status cues: every indication in the theme's Events group (start and exit, error, application not responding, browse and focus mode, suggestions opened and closed, progress) plays through key presses; indications in every other group are content and are cut off; built-in behaviour defined by the group, not a setting (Dickson, 2026-10-08).
- [ ] Sound-only announcements: an announcement a theme reports by sound alone is queued, timed, measured and cancelled exactly like a spoken one; the start-up sound is one (Dickson, 2026-10-08).
- [ ] The settings file that fails to load: kept as a backup, the defaults used, and NVDA's Configuration File Error box shown.

### Focus and announcements

- [ ] Progress bars have one owner: Core asks, the listener tells, and a background application's bar is asked for only with the background setting on (Dickson, 2026-11-20). ADR 0001's "each window has one backend verdict" names the listener's verdict for bars. Spoken progress comes every 10 percent, as NVDA's does.
- [ ] Background progress bar reporting with its setting, off by default as NVDA's (Dickson, 2026-10-10).
- [ ] The dialog read once shown is built by postponement (Dickson, 2026-11-20); a dialog's text is gathered again after a visit to a window that raised no focus.
- [ ] A fake focus after a menu or the task switcher ends is spoken once, also when the real focus's read outlasts the 50 ms grace.
- [ ] A UI Automation menu opening while a focus is pending is judged at its turn, counting only accepted focuses as NVDA does (`nvda/source/UIAHandler/__init__.py`).
- [ ] Entering a top-level window without a system menu through an ancestor walk says the window, as NVDA's `objectInForeground` does.
- [ ] A changed description equal to the name is spoken, as NVDA speaks it ([NVDA's speech](../nvda/speech.md)).
- [ ] A focus read on request carries the application and the Alt state, so the Alt+Tab switcher's rule applies to it.
- [ ] NVDA's speech for the edge cases of MSAA object equality, captured once against mockapp's `object_equality.json` fixture.
- [ ] Toasts read from UI Automation's window-opened event, and NVDA's rule dropping MSAA alert and show events from native UI Automation windows. The `toast` scenario turns Do Not Disturb off for its run and restores what it found (Dickson, 2026-11-03).
- [ ] Selection in a list the focus controls, checked against live NVDA: a stale selection after a second replacement of the list, a selection in a second controlled element, and one raised on the controlled list itself ([changes and selection](../parity/changes-and-selection.md), "Selection in a list the focus controls").
- [ ] Table cells: header texts, spans and a cell's coordinates text, with an unchanged row or column within one table left out ([focus announcement](../parity/focus-announcement.md), "Table cell coordinates").
- [ ] MSAA live-region change events (design.md, "Functionality in scope").
- [ ] A window's ghost taking the foreground is silent then and on release, as NVDA's capture of 2026-11-07 shows; the ghost is world data a recording captures.
- [ ] File Explorer's checks in its recordings: the listener's first nearest-window lookup on a busy File Explorer measured on GitHub's runner (Dickson, 2026-10-21); an item's window title lagging its folder; a late focus on the `DirectUIHWND` pane, captured with NVDA first if heard.
- [ ] An MSAA focus's `accFocus` asked again until it answers the same object, as NVDA's focus handling does (`nvda/source/IAccessibleHandler/__init__.py:746`).
- [ ] A run of MSAA focus events that another kind of event ends handled as NVDA's event pump does, the newest first until one is valid (`nvda/source/IAccessibleHandler/__init__.py:1064`).
- [ ] Foreground events for Program Manager and the taskbar's window dropped by class, so returning to the desktop does not say "Program Manager" (`nvda/source/IAccessibleHandler/internalWinEventHandler.py:166`).
- [ ] "selected" left unsaid on a selectable item that is its container's only selected item, the count from UI Automation's `ItemCount` (`nvda/source/speech/speech.py:812`, `nvda/source/NVDAObjects/UIA/__init__.py:1718`).
- [ ] A UI Automation element's read-only state taken from its text pattern's document range when it does not support `ValueIsReadOnly` (`nvda/source/NVDAObjects/UIA/__init__.py:2106`).
- [ ] Notepad's window said again when its title changes to the file it opened, and the tab that takes a closed tab's place said.
- [ ] NVDA's watchdog's triggers for a main thread stuck in a call: no focused window, an unacknowledged system menu, and the long wait for the window classes it counts safe (`nvda/source/watchdog.py:206`, `nvda/source/watchdog.py:60`).

### Text and editing

- [ ] The text interface built from its design, and every caret, selection, review and say-all read moved onto it.
- [ ] A rich edit control read through its own object model (`ITextDocument`) as NVDA reads it whenever it can get the model (`nvda/source/NVDAObjects/window/edit.py:1041`): its paragraphs for Control+Up and Control+Down, its sentences for Alt+Up, Alt+Down and say-all, its embedded objects named, its alignment and links ([text](../parity/text.md), "TextInfo-equivalent layer").
- [ ] Formatting in classic edit controls, plain and rich, as NVDA reads it.
- [ ] Formatting in review commands and say-all.
- [ ] NVDA's negative for an attribute that disappears ("no bold", `nvda/source/speech/speech.py:2909`).
- [ ] Formatting raising caret events of its own, each told and read once.
- [ ] Where NVDA's say-all starts, settled from NVDA's speech log before any say-all expectation changes.
- [ ] Notepad's Find box (Control+F) matched to NVDA's capture: "Popup window", then "Find edit selected beta" as one utterance, then the notification; settled with a capture that does not depend on the text Notepad remembers.
- [ ] A selection change spoken as NVDA orders it: every text selected, then every text unselected (`nvda/source/speech/speech.py:1367`).
- [ ] A classic edit control's caret event whose selection offsets equal the last one's dropped, as NVDA's (`nvda/source/NVDAObjects/window/edit.py:1068`).
- [ ] Scintilla's rule that a caret being shown or hidden is not a caret event (`shouldAcceptShowHideCaretEvent`, `nvda/source/NVDAObjects/IAccessible/scintilla.py:15`).
- [ ] The remote caret program leaves out its two comparisons of the old and new selections' ends when the old selection is known at build time to hold nothing.
- [ ] Location commands fall back as NVDA's (Dickson, 2026-11-19): report caret location gives the text's start with no caret, the focus object's location with no text location ("Object edges positioned 20.0 percent from left edge of screen, ...", `nvda/source/NVDAObjects/__init__.py:650`), and "No location information" with neither; report review cursor location falls back to the navigator object's location the same way; NVDA's navigator and focus object location commands come with it, with NVDA's gestures. The wording is taken from an NVDA capture on a button and on a field with no caret first.
- [ ] The spelling check after a word ends, NVDA's 50 ms (`nvda/source/NVDAObjects/behaviors.py:260`), a request a record owns, reading later than NVDA's.
- [ ] Alt+Up and Alt+Down speaking the line when the application moves the caret, settled by a capture.
- [ ] Control+Delete over a selection and Control+V in the Windows Forms text box, each a scenario step, as NVDA speaks them.
- [ ] A double-click inside a word says the word selected.
- [ ] The selection keys in a control with no automatic selection detection, speaking the selection as NVDA's script does (`EditableTextWithoutAutoSelectDetection`, `nvda/source/editableText.py:468`).
- [ ] [The text parity entries](../parity/text.md) brought in line as each feature lands.
- [ ] [NVDA's speech](../nvda/speech.md) corrected where it says say-all detects a changed document.

### Terminals

- [ ] Terminal reading in Core's `features/terminal/` on NVDA's loop (`nvda/source/NVDAObjects/behaviors.py:372` to 636, with `diffHandler.py` and `NVDAObjects/UIA/winConsoleUIA.py`): wait for a change, read, compare with the one previous text, queue the inserted lines' speech. Core keeps the one previous text, at most one read out and whether a change was told since it began; the outpost reads at Core's request and keeps nothing; the inserted lines join the event queue with the queue's own fence.
- [ ] The rebuild's structural rules: the reading lives in the facts of the committed focus's `Terminal` behaviour, so no second reset path exists; the terminal stores no fence, cut time, spoken flag or follow token and asks the queue at its entry's turn; every answer and queue policy names the terminal's case with no catch-all; reading never waits on speech, nor speech on reading.
- [ ] Before the build: a recording confirming the screen ends at the document's end in both terminals, and NVDA captures for every expectation that moves to NVDA's speech.
- [ ] The skip count exact where that is easy and cheap, otherwise an estimate (Dickson, 2026-11-20).
- [ ] The comparison of an old and a new screen bounded below quadratic time (U5), with generated invariant tests: it gives back the new screen exactly.
- [ ] The cases each scenario or test pins: a lost read answered by one whole-document read; Enter erasing a grey suggestion not speaking the input line again; Up Arrow then "e" typed before the recalled line is read; Backspace erasing "o", Control+Backspace erasing "tw", and tab completion; a caret ahead of the typing; a trimmed caret line taller than the kept screen; late colours; a review command's history read placed by its start.
- [ ] The console host's say-all repeating one row: a unit that does not contain its point taken as the end of the text, judged by a unit test, a mockapp provider whose expansion clamps, and a console host step from a fresh NVDA capture.
- [ ] A console host write that leaves the cursor in place raises no text change: confirmed on the installed build, then NVDA followed, which has the same gap.
- [ ] An unsettled terminal read with nothing queued behind it is retried, so an empty new console says "blank".
- [ ] Windows Terminal raising no `TextChanged` for a typed character: settled with about 60 runs and a second, independent UI Automation client listening.
- [ ] A key Windows Terminal takes for itself (Control+Shift+Tab) opens no caret watch that waits on its tab switcher (Dickson, 2026-11-04).
- [ ] `conhost_long_lines` hearing "r" after Enter, `conhost_typing` missing a typed "o", and Windows Terminal's launch focus without "window": each cause found ([the known failures](../flaky-tests.md)).
- [ ] The hosted end-to-end failures of `windows_terminal_two_windows` and `windows_terminal_leave_flood` root-caused from GitHub's run logs; `line_key_flood`, which once read a half-written line, repeated on GitHub's runner (Dickson, 2026-10-21); the "hellook1" heard in the recorded hand streams explained.
- [ ] A console window read through MSAA: NVDA's legacy console overlay with the terminal role (`nvda/source/NVDAObjects/IAccessible/__init__.py:731`) where Verbatim says "pane". The legacy console stays in scope (Dickson, 2026-12-03): conhost is still reachable on Windows 11 (Win+R, `conhost`), and NVDA uses its legacy console when the console's UI Automation level is below formatted or its setting forces it (`nvda/source/UIAHandler/utils.py:337`).
- [ ] The console host's line feed confirmed with a recording: its default output mode turns a bare line feed into a carriage return and line feed.
- [ ] An outpost crash inside UI Automation's saved-event delivery (`ProtobufHelper::GetCacheResponse` reading a null element reference): its kept dump read and the cause found.
- [ ] A stuck flood console is cleaned up when its scenario ends.
- [ ] End-to-end scenarios: cargo's build bar below its output; the landing rule's keys; Control+W, Control+U and Control+K; tab completion; suggestions; a completion list; menu completion; history search; output while typing; pasting; slow echo; a spinner with a message; several progress lines; resizing; a list shown by colour; a checkbox list; a refreshing full-screen script; fzf-like filtering; the review cursor kept through a footer redraw and moved with its text through a scroll; output just after the focus with an interactive shell; the console host's real password prompt; and Pi in both modes. Then Verbatim's streaming program (`verbatim-stream-test`) at up to 60 frames a second in each way programs stream, with a footer, a header and a middle status row, speaking the streamed text once, in order, with no word split, whatever the reads' timing.
- [ ] Pi's regular mode in the moving-by-command and status bar scenarios once Pi is installed; an fzf recording once Dickson installs it; Pi resized once a recording can capture a resize (Dickson, 2026-10-25); htop dropped (Dickson, 2026-10-25).
- [ ] The measurements in [performance](../../books/dev/src/reference/performance.md) for typing, a 20,000-line flood, a Pi stream at its recorded pace, a clock ticking once a second and a full-screen program refreshing rows: processor time, wake-ups, change-to-speech time and memory.
- [ ] [The terminals parity entry](../parity/terminals.md) and the terminal model's explanation brought in line.

### Keys and typing

- [ ] Every key has one sender, Core's process, as today (Dickson, 2026-12-04): the hook holds a caret key, Core reads the caret, Core's key line sends the key, and Core asks the outpost's watch; the hook's 150 ms release, a due in the key line from the press, covers every case, a caret key still waiting in Core's queue included ([the design](../design/rewrite/design.md), "What Core may ask"). Sending to higher-privilege windows relies on UIAccess.
- [ ] A held key's evidence has one clock, and a read withdrawn after it started never becomes the next key's baseline.
- [ ] The watchdog: the keyboard hook lets keys through while Core is stalled past one second, since the 150 ms release runs on Core's thread.
- [ ] A dead key typed behind a held key composes its character as it does with no screen reader running.
- [ ] NVDA's Caps Lock lowercase beep (`keyboard.beepForLowercaseWithCapslock` above), not built today.
- [ ] Typed characters echoed from the application's typed-character event, as NVDA does, rather than from the hook, so a letter typed within about 40 ms of Tab is echoed (Dickson, 2026-10-10).
- [ ] Tab into a protected field followed at once by a character: NVDA captured first, then matched (Dickson, 2026-11-10).
- [ ] Typed characters judged against the focus they were typed in (L9), tested by a password field that closes on its last character.
- [ ] The caret-move timeout setting as NVDA's (Dickson, 2026-11-19): `[reader] caret_move_timeout_ms`, default 100, clamped to 0 to 2000 (`nvda/source/config/configSpec.py:364`), a spin control in the settings dialog's Advanced panel (`nvda/source/gui/settingsDialogs.py:4720`), three times the bound in Windows Terminal (`nvda/source/NVDAObjects/UIA/winConsoleUIA.py:486`); a file without the key loads with 100.
- [ ] Key holding's cases: a word read in a rich edit control; left and right Shift, Control and Alt kept apart; a key whose release is never seen leaves no key recorded as down.

### Speech and audio

- [ ] The speech process as one root with no shared locks, holding the speech settings ring and the per-profile speech values; its output one value naming the current utterance; one record per utterance from waiting to handed on to stopping, and one form of cancel.
- [ ] Its first build, the audio device's containment: every error contained at the device edge, no busy loop reopening the device after a write fails, and a liveness check noticing speech requested with no frames reaching the device, never falling back to silence.
- [ ] An audit of the speech and audio pipeline against NVDA: for each step the rule, the order, what happens on a slow or failed engine and what is heard, across priorities and cancellation, the culling of expired focus speech, index marks and say-all's continuation, the synthesizer host and the mixer.
- [ ] When anything handed on has expired, everything handed on stops and the still-valid utterances are handed on again, as NVDA's speech manager does, so a valid say-all chunk never ends cancelled or twice (Dickson, 2026-10-29).
- [ ] The culling's menu-item clause judged for every waiting utterance, as NVDA does.
- [ ] An interrupting priority that resumes: a MostRecent or ImportantMostRecent UI Automation notification during say-all is spoken at once and say-all resumes where it was, as NVDA's NOW priority (`nvda/source/NVDAObjects/UIA/__init__.py:2546`, `nvda/source/speech/priorities.py:22`, `nvda/source/speech/manager.py:257`) (Dickson, 2026-11-03); say-all pauses in the same step that emits the notification.
- [ ] An MSAA alert (an alert-role object raising its alert event) spoken at NOW priority, interrupting queued speech (`nvda/source/NVDAObjects/IAccessible/__init__.py:2025`; Dickson, 2026-11-19).
- [ ] Long utterances: with OneCore and eSpeak NG, the time to first audio, the host's memory and that cancelling stops it, measured for a text of 100,000 characters; if that confirms OneCore synthesizing a whole utterance first, long utterances go to the synthesizer in pieces split at sentence or clause boundaries, each synthesized while the one before plays, every piece keeping its marks (Dickson, 2026-11-09).
- [ ] The audio stream stays awake after speech, writing silence, for a configurable period, 30 seconds by default as NVDA's, and keeps running while an utterance is unfinished; a push wakes the audio thread only for an utterance's first record, a cancel or a pause (Dickson, 2026-10-08).
- [ ] The mixer's decisions tested pass by pass on the fake device, with generated invariants (every utterance ends once, a cancel ends only older ones, nothing plays after its cancel, marks in order, a waiting producer always woken); threading tests stay on the real threads, waiting only on evidence; the producer's room check made exact.
- [ ] Key press to first audio measured for NVDA and Verbatim on one machine; then a larger device buffer (NVDA asks for 400 ms, `nvda/nvdaHelper/local/wasapi.cpp`, against Verbatim's 40 ms) and the 10 ms start threshold, which NVDA lacks, tried; cancelling keeps Stop and Reset; the engine period trial.
- [ ] The earcon re-mix: speech that starts while an earcon plays is mixed into audio not yet played, so an indication's sound and its speech start together and cancelling an utterance cancels both; the latency ledger stops counting earlier speech's tail as "mixer and device".
- [ ] The device running dry in the middle of an utterance, logged in passing runs, explained.
- [ ] Generated tests for OneCore's WAV and mark parsing (any bytes: no panic, no read past the end) and eSpeak NG's mark splitting (every sample delivered once, marks in order).
- [ ] Speech moved to another audio device while the default refuses Verbatim (A5), tested with the default held in exclusive mode; a cut string known to speech (U4).
- [ ] Synthesizer escapes covering control and NUL characters (J1), tested with SSML, NULs and control characters spoken as text by both built-in drivers.

### Hung and flooding applications

- [ ] A UI Automation call cannot be cancelled (`CoCancelCall` ends none), so the readers keep abandonment and Core's due time.
- [ ] The event rates real applications reach measured first (a terminal's output, bursts of notifications), then a flood of about 10,000 UI Automation events a second, which stops UI Automation's delivery thread in the receiving process, detected in the listener and in an outpost.
- [ ] Waiting UI Automation tells coalesced in transit, as NVDA's limiter does (`nvda/nvdaHelper/local/UIAEventLimiter/rateLimitedEventHandler.cpp:30`, keyed as `eventRecord.h`; Dickson, 2026-11-19): "Copying 1 of 3" then "Copying 2 of 3" raised while the queue is busy says only the second.
- [ ] The listener's cost per event measured.
- [ ] The listener held by a focus event naming the long-running `hung-msaa` window twice as long as by a new one: the cause found.
- [ ] A new console host window that stays hidden and not responding during an outpost's first call: what holds its thread found from the wait chains.
- [ ] An application named by a handle rather than a process id, a bound on outposts, and the background flood cap as a background class of the event queue (U7 to U9), tested by the hostile mockapp mode with a notification flood and a provider that hangs or crashes mid-call, asserting the exact speech, that another application keeps speaking within a stated time, and that memory stays under its cap.

### Outpost retirement

- [ ] At most one outpost serves an application at any time (Dickson, 2026-10-29): the replacement starts only once the old process has exited, the old one killed 1 second after its shutdown message (Dickson, 2026-11-06); a unit test checks it.
- [ ] An outpost ends only when its application exits, when it fails or stops answering, or when Verbatim exits, never for being idle (Dickson, 2026-11-10, confirmed 2026-11-16); outposts' memory is bounded without idle retirement.
- [ ] The supervisor learns an application's exit once.
- [ ] Retirement only on evidence that the fault is Verbatim's (Dickson, 2026-11-05): an outpost that looks stuck checks itself with a fresh worker making one cheap call; only if that sticks does a one-shot check process make the same call; the check answering while the outpost is stuck means retire, the check stuck too means the application is at fault, and the outpost's threads are capped while it waits. Both observations are taken at the same time, so an application that recovers between them never gets a healthy outpost retired.
- [ ] Backoff that does not reset for a repeated failure of the same reason, and restarts stopping after a number of same-reason failures until the application comes to the foreground (Dickson, 2026-11-05).
- [ ] Caps on the threads an outpost can abandon while an application is hung.
- [ ] The listener restarted with a backoff, and a listener whose WinEvent hook or UI Automation registration failed detected as blind rather than reported ready.
- [ ] A bound on what waits for a busy child.
- [ ] A mockapp test failing an outpost during a held remote operation, checking what its replacement reads.

### Settings everyday use needs

- [ ] The settings package (Dickson, 2026-10-08): the settings for behaviour Verbatim has (capital pitch change, OneCore's pause after punctuation, the audio output device, sounds' volume following the voice, handling keys from other applications, the multiple key press timeout, the review cursor following focus, reporting tooltips, reporting notifications, the word segmentation standard, cancelling speech for expired focus events, trimming leading silence); dialog controls for the settings that exist only in `settings.toml`; and three small features (say "cap" before capitals, delayed character descriptions, the spelling-error sound while typing). The review cursor follows focus and the caret by default, each with NVDA's setting to turn it off. Each NVDA setting for a feature not yet built lands with that feature's phase.
- [ ] After a voice change the other speech controls refresh from the driver, as NVDA's (`nvda/source/gui/settingsDialogs.py:1601`).

### Small parity items

- [ ] The review cursor on objects that no longer exist: review commands read live from the application; a gone answer for the navigator's node re-seeds it from the focus, or says "No navigator object" when the dead node is the focus; held MSAA nodes are forgotten with their window; in both terminals a reviewed line stays on its text as new output is written below it (once the history is full, staying on the same row is acceptable); flat review's current-line command does not move the review position; object navigation from a node whose element is gone says what NVDA says ("No next", "No objects inside", or the window for a parent step, `nvda/source/NVDAObjects/UIA/__init__.py:2136`), settled against a capture.

### Security

From [the security model](../design/security-model.md), with the mitigation ids in brackets; each with the test that proves it, built as a few large builds with one design and review each.

- [ ] Developer mode: said at startup, never reaching secure screens; the control protocol's developer endpoint only in developer mode (C1, C1a); the extension developer folder and debug-level logging only in developer mode (C7, L3). Test: with developer mode off, every developer method is refused and the developer folder is not watched.
- [ ] The control pipe named per session and user, a pipe failure that never stops startup, and clients that check the server they reach (C2). Test: Verbatim starts and speaks while another session holds the old pipe name and while a Low-integrity process holds every pipe name it can create, and a client refuses a server that is not Verbatim.
- [ ] Size limits on the control pipe's and configuration's readers, and no fallback to the current directory (C3). Test: an oversized line and an oversized or malformed settings file each give the stated outcome.
- [ ] Keys injected from a lower integrity level never trigger gestures and are never held or re-sent (C5). Test: a gesture injected from Low integrity does nothing, and one injected at the user's level runs.
- [ ] Theme import's name check refusing reserved device names and names ending in a dot or space, writing relative to the staging folder's handle (X13). Test: a corpus of packages with `..`, drives, reserved names, trailing dots, alternate streams and a planted junction writes nothing outside the theme's folder.
- [ ] Characters typed into protected fields recorded as stars (L2). Test: after a scenario types known text into a password field and a forced native crash, no log, dump, trace or crash file holds the text.
- [ ] COM unmarshalling hardened with `EOAC_NO_CUSTOM_MARSHAL`, and the write-restricted token for outposts, which also stops an outpost writing into the user's other processes (X7). Test: mockapp and Notepad scenarios pass under both, and an object naming a custom unmarshaler is refused.
- [ ] The per-process mitigations applied at each child's start: control-flow guard, strict handle checks, the image load policy, the extension hosts' job limits, control-flow guard and shadow stacks at link time; never the Microsoft-only image policy for synthesizer hosts or outposts, and no extension-point policy for Core while the GUI is in Core. Test: each process's mitigations, read back from it, equal its stated list on x64 and ARM64.
- [ ] Pinned DLL search (X2): each executable calls `SetDefaultDllDirectories` with the system and application folders before anything else loads. Test: a DLL planted beside a portable copy is not loaded.
- [ ] `cargo deny` in `cargo xtask ci` (X10).

## Verification

- Scenarios, each one file recorded with NVDA and with Verbatim and run live: focus and announcements in File Explorer, the Settings app, System Information's tree, a Windows Forms dialog and the Alt+Tab switcher; menus, dialogs, toasts, progress bars, state and value changes, selection and table cells; Notepad and the Windows Forms text box for every caret key, selection, typed echo, review command and say-all; the console host and Windows Terminal for the terminal list above; key holding with a busy Core; speech cancel, pause and say-all with an interrupting notification; a hung application, a flood and an outpost failure; the settings dialog.
- Recordings: each area's NVDA recordings before its expectations change, made twice, always (design.md, "Scenarios and recordings").
- Matrix cells: every batch step, read, event and action this phase uses, by UI Automation plain and remote, MSAA and window messages (Edit, RichEdit with `ITextDocument`, Scintilla, the list view and tree view messages), and the console host's and Windows Terminal's providers; the WASAPI device by loopback capture, with one local audible scenario family.
- Live applications that need end-to-end scenarios before they count as supported: File Explorer, Notepad, the Settings app, System Information, the console host, Windows Terminal and mockapp's dialogs.

## Exit

- Every item above is checked or ruled.
- Each area's NVDA recordings are retired once every NVDA item in that area is implemented; mockapp's tests that drive Core in that area are removed once its recordings pass and the matrix covers its calls.
- Parity with today's Verbatim (Dickson, 2026-12-03): each re-recorded scenario starts from today's scenario's asserted speech as its snapshot; the parity ledger's rulings carry over; and every row of [the test coverage table](../../books/dev/src/reference/test-coverage.md) is covered again, a row dropped only with Dickson's yes, except the rows whose features move to built-in extensions and are covered in [the extensions phase](extensions.md): Report focus, Speak time and date, and the system tray list and taskbar. Nothing runs today's product live; the `pre-rewrite` branch is reference only.

## Progress

Parity: 0 of 396 NVDA items in scope (14 more ruled not applicable).

Out of scope: 0 rows of this phase fall under the rulings of 2026-12-03 (discontinued applications' modules, the add-on store, usage statistics).
