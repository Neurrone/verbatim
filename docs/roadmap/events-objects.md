# Events and objects

Event intake as NVDA queues it, and MSAA, UI Automation and window objects with sleep mode, built on the objects pack: roles and states generated from NVDA's list, one read set approved as a whole list, overlay tables from NVDA's maps, and NVDA's object speech with the phrase macro.

Rules: [Focus in Core](../../books/dev/src/explanation/design/focus-in-core.md), [the typed protocol](../design/typed-protocol.md) and [ADR 0002](../../books/dev/src/reference/adr/0002-no-screen-reader-per-outpost.md); NVDA's behaviour in [events](../nvda/events.md), [the object model](../nvda/object-model.md), [MSAA](../nvda/msaa.md) and [UI Automation](../nvda/uia.md).

Waiting for Dickson: the objects' read set, approved as one list (a new kind of request).

## The work

### First

- [ ] A change on a focused classic (MSAA) control is spoken. Today ticking a check box or moving a slider in a classic dialog says nothing, since every WinEvent but the caret's is taken as another object's (`crates/verbatim-core-rewrite/src/machinery/drain.rs`). At the event's turn Core compares its window, object and child ids with those of the committed focus and its MSAA ancestors, as NVDA's `liveNVDAObjectTable` does (`nvda/source/IAccessibleHandler/__init__.py:583`), with no call; only on a match it reads the control from its kept node and says what changed (`machinery/what/run.rs`, where an ancestor has no read yet). The comparison leaves room for IAccessible2's unique ids. It judges by the focus record, so it has a short design, and needs a recording of a user changing a control. With it, the test that sends a tree view item a UI Automation change, which cannot happen (`a_focused_tree_view_item_newly_expanded_says_how_many_items_it_holds_after_the_default`), is rewritten from a recording, and the two tree view tests in `src/tests/commands.rs` take a class UI Automation reads.
- [ ] Each event kind's fixed facts (urgency, acceptance class, job kind) in one table in Core, and the per-kind test fixtures written from `event_kinds!`, so a new kind with no behaviour touches about 5 files instead of 9.
- [ ] Each API trait in `crates/verbatim-windows-calls/src/api.rs` declares its own handle types (`UiaApi` its element, range, cache request, walker, condition and text pattern; `MsaaApi` its MSAA and IAccessible2 objects; `ProcessApi`, `MenuApi` and `FilesApi` theirs), and the shared `Objects` trait is deleted, so a new object kind touches only that API's implementations. The local branch `handle-types-prototype` shows that the shapes convert, with one handle trait per API that the API trait extends, and that the recording's lines do not change. Built before the first IAccessible2 interface after `IAccessible2` itself.
- [ ] The roles of NVDA's list that Verbatim lacks, as part of the objects pack: 73 of NVDA's 156 exist (`Role`, `crates/verbatim-model/src/tree.rs`; `nvda/source/controlTypes/role.py`), with no heading, paragraph or landmark among them. [Text with controls and formatting](text.md#text-with-controls-and-formatting) needs them.

### Event intake

- [ ] A job queues an event as NVDA's `queueEvent` does (`nvda/source/eventHandler.py:48`), at the back of Core's queue as an event of its kind on its object, so that it is judged and handled as one: a queued focus written as the last queued focus and run by the focus job; and a check for a pending event of a kind on an object, as `isPendingEvents(name, obj)` (`nvda/source/eventHandler.py:90`). Today `cx.queue` queues a job as `Kind::Other`, which no pending check sees. Built at the start of this area, before the native lists and text areas that need it.
- [ ] Event `desktopSwitch` from WinEvents: EVENT_SYSTEM_DESKTOPSWITCH raises `event_desktopSwitch`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:35`. Legacy: "The secure desktop and the lock state".
- [ ] Event `alert` from WinEvents: EVENT_SYSTEM_ALERT raises `event_alert`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:37`. Legacy: "Help balloons and progress bars".
- [x] Event `menuStart` from WinEvents: EVENT_SYSTEM_MENUSTART raises `event_menuStart`; EVENT_SYSTEM_MENUPOPUPSTART raises `event_menuStart`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:38`, `nvda/source/IAccessibleHandler/internalWinEventHandler.py:40`. Legacy: "Menus".
- [x] Event `menuEnd` from WinEvents: EVENT_SYSTEM_MENUEND raises `event_menuEnd`; EVENT_SYSTEM_MENUPOPUPEND raises `event_menuEnd`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:39`, `nvda/source/IAccessibleHandler/internalWinEventHandler.py:41`. Legacy: "Menus".
- [ ] Event `scrollingStart` from WinEvents: EVENT_SYSTEM_SCROLLINGSTART raises `event_scrollingStart`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:42`.
- [x] Event `switchEnd` from WinEvents: EVENT_SYSTEM_SWITCHEND raises `event_switchEnd`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:44`. Legacy: "Alt+Tab switcher".
- [ ] Event `show` from WinEvents: EVENT_OBJECT_SHOW raises `event_show`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:46`. Legacy: "Help balloons and progress bars".
- [x] Event `hide` from WinEvents: EVENT_OBJECT_HIDE raises `event_hide`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:47`.
- [ ] Event `destroy` from WinEvents: EVENT_OBJECT_DESTROY raises `event_destroy`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:48`.
- [ ] Event `descriptionChange` from WinEvents: EVENT_OBJECT_DESCRIPTIONCHANGE raises `event_descriptionChange`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:49`. Legacy: "Focus announcement".
- [x] Event `locationChange` from WinEvents: EVENT_OBJECT_LOCATIONCHANGE raises `event_locationChange`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:50`.
- [ ] Event `nameChange` from WinEvents: EVENT_OBJECT_NAMECHANGE raises `event_nameChange`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:51`. Legacy: "Focus announcement".
- [ ] Event `selection` from WinEvents: EVENT_OBJECT_SELECTION raises `event_selection`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:52`. Legacy: "Selection and controlled lists".
- [ ] Event `selectionAdd` from WinEvents: EVENT_OBJECT_SELECTIONADD raises `event_selectionAdd`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:53`.
- [ ] Event `selectionRemove` from WinEvents: EVENT_OBJECT_SELECTIONREMOVE raises `event_selectionRemove`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:54`.
- [ ] Event `selectionWithIn` from WinEvents: EVENT_OBJECT_SELECTIONWITHIN raises `event_selectionWithIn`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:55`.
- [ ] Event `stateChange` from WinEvents: EVENT_OBJECT_STATECHANGE raises `event_stateChange`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:56`. Legacy: "State changes".
- [ ] Event `valueChange` from WinEvents: EVENT_OBJECT_VALUECHANGE raises `event_valueChange`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:57`. Legacy: "Value changes and sliders".
- [ ] Event `caret` from WinEvents: IA2_EVENT_TEXT_CARET_MOVED raises `event_caret`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:59`. Legacy: "Caret keys".
- [ ] Event `liveRegionChange` from UIAEvent: UIA_LiveRegionChangedEventId raises `event_liveRegionChange`. `nvda/source/UIAHandler/__init__.py:259`.
- [ ] Event `UIA_elementSelected` from UIAEvent: UIA_SelectionItem_ElementSelectedEventId raises `event_UIA_elementSelected`. `nvda/source/UIAHandler/__init__.py:260`. Legacy: "Selection and controlled lists".
- [ ] Event `gainFocus` from UIAEvent: UIA_MenuOpenedEventId raises `event_gainFocus`. `nvda/source/UIAHandler/__init__.py:261`. Legacy: "Focus announcement".
- [ ] Event `stateChange` from UIAEvent: UIA_SelectionItem_ElementAddedToSelectionEventId raises `event_stateChange`; UIA_SelectionItem_ElementRemovedFromSelectionEventId raises `event_stateChange`; UIA_Drag_DragStartEventId raises `event_stateChange`; UIA_Drag_DragCancelEventId raises `event_stateChange`; UIA_Drag_DragCompleteEventId raises `event_stateChange`. `nvda/source/UIAHandler/__init__.py:262`, `nvda/source/UIAHandler/__init__.py:263`, `nvda/source/UIAHandler/__init__.py:271`, `nvda/source/UIAHandler/__init__.py:272`, `nvda/source/UIAHandler/__init__.py:273`. Legacy: "State changes".
- [ ] Event `UIA_toolTipOpened` from UIAEvent: UIA_ToolTipOpenedEventId raises `event_UIA_toolTipOpened`. `nvda/source/UIAHandler/__init__.py:265`.
- [ ] Event `UIA_window_windowOpen` from UIAEvent: UIA_Window_WindowOpenedEventId raises `event_UIA_window_windowOpen`. `nvda/source/UIAHandler/__init__.py:268`. Legacy: "Toasts".
- [ ] Event `UIA_systemAlert` from UIAEvent: UIA_SystemAlertEventId raises `event_UIA_systemAlert`. `nvda/source/UIAHandler/__init__.py:269`.
- [ ] Event `UIA_layoutInvalidated` from UIAEvent: UIA_LayoutInvalidatedEventId raises `event_UIA_layoutInvalidated`. `nvda/source/UIAHandler/__init__.py:270`.
- [ ] Event `nameChange` from UIAProperty: UIA_NamePropertyId raises `event_nameChange`. `nvda/source/UIAHandler/__init__.py:228`. Legacy: "Focus announcement".
- [ ] Event `descriptionChange` from UIAProperty: UIA_HelpTextPropertyId raises `event_descriptionChange`. `nvda/source/UIAHandler/__init__.py:229`. Legacy: "Focus announcement".
- [ ] Event `stateChange` from UIAProperty: UIA_ExpandCollapseExpandCollapseStatePropertyId raises `event_stateChange`; UIA_ToggleToggleStatePropertyId raises `event_stateChange`; UIA_IsEnabledPropertyId raises `event_stateChange`. `nvda/source/UIAHandler/__init__.py:230`, `nvda/source/UIAHandler/__init__.py:231`, `nvda/source/UIAHandler/__init__.py:232`. Legacy: "State changes".
- [ ] Event `valueChange` from UIAProperty: UIA_ValueValuePropertyId raises `event_valueChange`; UIA_RangeValueValuePropertyId raises `event_valueChange`. `nvda/source/UIAHandler/__init__.py:233`, `nvda/source/UIAHandler/__init__.py:234`. Legacy: "Value changes and sliders".
- [ ] Event `UIA_controllerFor` from UIAProperty: UIA_ControllerForPropertyId raises `event_UIA_controllerFor`. `nvda/source/UIAHandler/__init__.py:235`. Legacy: "Selection and controlled lists".
- [ ] Event `UIA_itemStatus` from UIAProperty: UIA_ItemStatusPropertyId raises `event_UIA_itemStatus`. `nvda/source/UIAHandler/__init__.py:236`.
- [ ] Event `UIA_dragDropEffect` from UIAProperty: UIA_DragDropEffectPropertyId raises `event_UIA_dragDropEffect`. `nvda/source/UIAHandler/__init__.py:237`.
- [ ] Event `UIA_dropTargetEffect` from UIAProperty: UIA_DropTargetDropTargetEffectPropertyId raises `event_UIA_dropTargetEffect`. `nvda/source/UIAHandler/__init__.py:238`.
- [ ] Setting `UIA.enabled`, `boolean(default=true)`. `nvda/source/config/configSpec.py:301`. covered: Verbatim chooses the backend per window. Legacy: "A window's backend". Generated.
- [ ] Setting `UIA.winConsoleImplementation`, `option("auto", "legacy", "UIA", default="auto")`. `nvda/source/config/configSpec.py:303`. covered: Verbatim chooses the backend per window. Legacy: "Console windows". Generated.
- [ ] Setting `UIA.eventRegistration`, `option("auto", "selective", "global", default="auto")`. `nvda/source/config/configSpec.py:304`. port: UI Automation event subscription choice. Generated.
- [ ] Setting `UIA.enhancedEventProcessing`, `featureFlag(optionsEnum="BoolFlag", behaviorOfDefault="enabled")`. `nvda/source/config/configSpec.py:309`. covered: Verbatim chooses the backend per window. Legacy: "A window's backend". Generated.

### MSAA objects

- [ ] Class `IA2TextTextInfo`: text read through IAccessible2's text interface. `nvda/source/NVDAObjects/IAccessible/__init__.py:233`.
- [ ] Class `IAccessible`: the MSAA and IAccessible2 object: its properties, events and position. `nvda/source/NVDAObjects/IAccessible/__init__.py:513`. Legacy: "Focus announcement".
- [ ] Class `ContentGenericClient`: a generic client area with content. `nvda/source/NVDAObjects/IAccessible/__init__.py:2288`. Verbatim has its choice and its unknown role, `Is::GenericClient`, built ahead of the objects row as a part of it (Claude, 2026-12-11; `books/dev/src/explanation/design/focus-in-core.md`, "Verbatim's own program"); its display-model text waits for the display model.
- [ ] Class `GenericWindow`: a generic window. `nvda/source/NVDAObjects/IAccessible/__init__.py:2301`.
- [ ] Class `WindowRoot`: the root of a top-level window. `nvda/source/NVDAObjects/IAccessible/__init__.py:2306`. Traversal: typed-protocol section A7. Built: its container, the group box it is in (`crates/verbatim-reader-rules-rewrite/src/node/group_box.rs`). Remaining: the rest of the class.
- [ ] A dialog's text reads inside option panes, panels, paragraphs, sections and text frames, once Verbatim has their roles. `nvda/source/NVDAObjects/behaviors.py:112`. Traversal: typed-protocol site 4.
- [ ] An MSAA client that NVDA makes a `Dialog` by its window class is one inside another dialog's text too, so that the focus in it ends that text. `nvda/source/NVDAObjects/behaviors.py:125`. Traversal: typed-protocol site 4.
- [ ] A read-only MSAA edit field in a dialog's text is read whole through its window's text, not as its value, once classic edit text is built. `nvda/source/NVDAObjects/behaviors.py:177`. Traversal: typed-protocol site 4.
- [ ] Class `Groupbox`: a group box, its label read for its first control. `nvda/source/NVDAObjects/IAccessible/__init__.py:2376`. Legacy: "Native controls". Traversal: typed-protocol site 9.
- [ ] Class `TrayClockWClass`: the taskbar clock. `nvda/source/NVDAObjects/IAccessible/__init__.py:2411`. Chosen by 2 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2851 to 2852).
- [x] Class `OutlineItem`: a tree item read through MSAA. `nvda/source/NVDAObjects/IAccessible/__init__.py:2437`.
- [ ] Class `List`: an MSAA list. `nvda/source/NVDAObjects/IAccessible/__init__.py:2446`. Chosen by 2 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2855 to 2859). Legacy: "Native controls".
- [ ] Class `SysLinkClient`: a SysLink control's client. `nvda/source/NVDAObjects/IAccessible/__init__.py:2457`.
- [ ] Class `SysLink`: a SysLink control, read as a link. `nvda/source/NVDAObjects/IAccessible/__init__.py:2467`. Chosen by 2 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2873 to 2874).
- [ ] Class `TaskList`: the legacy Alt+Tab task list, not presented as a focus ancestor. `nvda/source/NVDAObjects/IAccessible/__init__.py:2479`. Chosen by 2 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2875 to 2876). Legacy: "Alt+Tab switcher".
- [ ] Class `TaskListIcon`: an item of the legacy task list, read as an icon with its position. `nvda/source/NVDAObjects/IAccessible/__init__.py:2490`. Chosen by 2 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2877 to 2878). Legacy: "Alt+Tab switcher".
- [ ] Class `MenuItem`: a menu item. `nvda/source/NVDAObjects/IAccessible/__init__.py:2700`. Legacy: "Menus".
- [ ] Class `Taskbar`: the taskbar, its focus spoken. `nvda/source/NVDAObjects/IAccessible/__init__.py:2729`. Legacy: "Menus".
- [ ] Class `Button`: a push button. `nvda/source/NVDAObjects/IAccessible/__init__.py:2740`.
- [ ] Class `InaccessibleListBoxItem`: a list box item whose MSAA is incomplete. `nvda/source/NVDAObjects/IAccessible/__init__.py:2748`.
- [ ] Class `InaccessibleComboBox`: a combo box whose MSAA is incomplete. `nvda/source/NVDAObjects/IAccessible/__init__.py:2758`.
- [ ] Class `StaticText`: static text and status bars. `nvda/source/NVDAObjects/IAccessible/__init__.py:2768`. Chosen by 2 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2842 to 2843).
- [ ] Class `Titlebar`: a title bar. `nvda/source/NVDAObjects/IAccessible/__init__.py:2778`.
- [ ] Class `ReBarWindow32Client`: a rebar's client area. `nvda/source/NVDAObjects/IAccessible/__init__.py:2787`.
- [ ] Class `ListviewPane`: a list view pane. `nvda/source/NVDAObjects/IAccessible/__init__.py:2802`.
- [ ] Class `UIItem`: a DirectUI item. `nvda/source/NVDAObjects/IAccessible/__init__.py:2831`.
- [ ] `IAccessible.event_valueChange`: speaks a changed value. `nvda/source/NVDAObjects/IAccessible/__init__.py:2019`. Legacy: "Value changes and sliders".
- [ ] `IAccessible.event_alert`: speaks an alert. `nvda/source/NVDAObjects/IAccessible/__init__.py:2025`. Legacy: "Help balloons and progress bars". Traversal: typed-protocol site 5.
- [ ] `IAccessible.event_selectionAdd`: an item added to a selection. `nvda/source/NVDAObjects/IAccessible/__init__.py:2086`.
- [ ] `IAccessible.event_selectionRemove`: an item removed from a selection. `nvda/source/NVDAObjects/IAccessible/__init__.py:2089`.
- [ ] `IAccessible.event_selectionWithIn`: a change of the selection within a container. `nvda/source/NVDAObjects/IAccessible/__init__.py:2092`.
- [ ] `TaskList.event_gainFocus`: speaks the newly focused object. `nvda/source/NVDAObjects/IAccessible/__init__.py:2482`. Legacy: "Focus announcement".
- [ ] `MenuItem.event_gainFocus`: speaks the newly focused object. `nvda/source/NVDAObjects/IAccessible/__init__.py:2723`. Legacy: "Focus announcement".
- [ ] `Taskbar.event_gainFocus`: speaks the newly focused object. `nvda/source/NVDAObjects/IAccessible/__init__.py:2732`. Legacy: "Focus announcement".

### UI Automation objects

- [ ] Class `UIATextInfo`: text read through UI Automation's text pattern. `nvda/source/NVDAObjects/UIA/__init__.py:92`. Legacy: "Caret keys". The line a focus with text says is the skeleton's, with classic edit text.
- [ ] Class `UIA`: the UI Automation object: its properties, events and position. `nvda/source/NVDAObjects/UIA/__init__.py:1142`. Legacy: "Focus announcement".
- [ ] Class `XamlEditableText`: XAML editable text. `nvda/source/NVDAObjects/UIA/__init__.py:2597`.
- [ ] Class `TreeviewItem`: a UI Automation tree item, its level and expanded state. `nvda/source/NVDAObjects/UIA/__init__.py:2601`. Legacy: "State changes".
- [ ] Class `MenuItem`: a UI Automation menu item. `nvda/source/NVDAObjects/UIA/__init__.py:2622`. Legacy: "Menus".
- [ ] Class `UIColumnHeader`: a column header. `nvda/source/NVDAObjects/UIA/__init__.py:2665`.
- [ ] Class `UIItem`: a UI Automation item in a list. `nvda/source/NVDAObjects/UIA/__init__.py:2675`.
- [ ] Class `SensitiveSlider`: a slider whose value changes are spoken only while focused. `nvda/source/NVDAObjects/UIA/__init__.py:2708`. Legacy: "Value changes and sliders".
- [ ] Class `ControlPanelLink`: a Control Panel link. `nvda/source/NVDAObjects/UIA/__init__.py:2722`.
- [ ] Class `_NetFrameworkWinFormsComboBox`: a Windows Forms combo box. `nvda/source/NVDAObjects/UIA/__init__.py:2734`.
- [x] Class `ComboBoxWithoutValuePattern`: a combo box with no value pattern, its value from its selection. `nvda/source/NVDAObjects/UIA/__init__.py:2746`.
- [ ] Class `ListItem`: a UI Automation list item and its selection. `nvda/source/NVDAObjects/UIA/__init__.py:2769`. Legacy: "Selection and controlled lists". Moving through a closed combo box is silent today: selecting an item in a combo box with no value pattern, or one that raises no value change, speaks the combo box's new value (`ListItem.event_stateChange`, `nvda/source/NVDAObjects/UIA/__init__.py:2786`).
- [x] Class `Dialog`: a UI Automation dialog. `nvda/source/NVDAObjects/UIA/__init__.py:2807`. Legacy: "A dialog read once it is shown".
- [ ] Class `Toast_win8`: Windows 8 toasts. `nvda/source/NVDAObjects/UIA/__init__.py:2811`. not applicable: Windows 8 toasts (`ToastContentHost`, `NVDAObjects/UIA/__init__.py:1276`); Verbatim supports Windows 11 only.
- [ ] Class `Toast_win10`: Windows 10 and 11 toasts, with a repeat within a second dropped. `nvda/source/NVDAObjects/UIA/__init__.py:2815`. Legacy: "Toasts".
- [ ] Class `ToolTip`: a UI Automation tooltip. `nvda/source/NVDAObjects/UIA/__init__.py:2837`. Legacy: "Help balloons and progress bars".
- [ ] Class `WpfTextView`: a WPF text view, its name and state changes ignored. `nvda/source/NVDAObjects/UIA/__init__.py:2841`.
- [ ] Class `SearchField`: a search field with suggestions. `nvda/source/NVDAObjects/UIA/__init__.py:2855`. Legacy: "Selection and controlled lists".
- [ ] Class `SuggestionsList`: a suggestion list, its count spoken when its layout changes. `nvda/source/NVDAObjects/UIA/__init__.py:2861`. Legacy: "Selection and controlled lists".
- [ ] Class `SuggestionListItem`: a suggestion, spoken when selected. `nvda/source/NVDAObjects/UIA/__init__.py:2885`. Legacy: "Selection and controlled lists".
- [ ] Class `ProgressBar`: a UI Automation progress bar. `nvda/source/NVDAObjects/UIA/__init__.py:2933`. Legacy: "Progress bars as Core's asks".
- [x] `UIA.event_loseFocus`: ends what was kept for the focus that left. `nvda/source/NVDAObjects/UIA/__init__.py:1628`.
- [ ] `UIA.event_UIA_controllerFor`: notices a changed controlled element. `nvda/source/NVDAObjects/UIA/__init__.py:2505`. Legacy: "Selection and controlled lists".
- [ ] `UIA.event_UIA_elementSelected`: speaks the item selected. `nvda/source/NVDAObjects/UIA/__init__.py:2508`. Legacy: "Selection and controlled lists".
- [ ] `UIA.event_valueChange`: speaks a changed value. `nvda/source/NVDAObjects/UIA/__init__.py:2511`. Legacy: "Value changes and sliders".
- [ ] `UIA.event_UIA_systemAlert`: speaks a system alert. `nvda/source/NVDAObjects/UIA/__init__.py:2516`.
- [ ] `UIA.event_UIA_notification`: speaks a UI Automation notification. `nvda/source/NVDAObjects/UIA/__init__.py:2528`. Legacy: "UIA notifications".
- [ ] `UIA.event_UIA_dragDropEffect`: speaks a drag's drop effect. `nvda/source/NVDAObjects/UIA/__init__.py:2559`.
- [ ] `UIA.event_UIA_dropTargetEffect`: speaks a drop target's effect. `nvda/source/NVDAObjects/UIA/__init__.py:2566`.
- [ ] `SensitiveSlider.event_focusEntered`: speaks a container the focus entered. `nvda/source/NVDAObjects/UIA/__init__.py:2711`. Legacy: "Focus ancestry and window on switching".
- [ ] `SensitiveSlider.event_valueChange`: speaks a changed value. `nvda/source/NVDAObjects/UIA/__init__.py:2714`. Legacy: "Value changes and sliders".
- [ ] `ListItem.event_UIA_elementSelected`: speaks the item selected. `nvda/source/NVDAObjects/UIA/__init__.py:2770`. Legacy: "Selection and controlled lists".
- [ ] `ListItem.event_stateChange`: speaks a changed state. `nvda/source/NVDAObjects/UIA/__init__.py:2786`. Legacy: "State changes".
- [ ] `Toast_win10.event_UIA_window_windowOpen`: speaks a toast as its window opens. `nvda/source/NVDAObjects/UIA/__init__.py:2826`. Legacy: "Toasts".
- [ ] `WpfTextView.event_nameChange`: speaks a changed name. `nvda/source/NVDAObjects/UIA/__init__.py:2848`. Legacy: "Focus announcement".
- [ ] `WpfTextView.event_stateChange`: speaks a changed state. `nvda/source/NVDAObjects/UIA/__init__.py:2851`. Legacy: "State changes".
- [ ] `SuggestionsList.event_UIA_layoutInvalidated`: speaks the count of a changed suggestion list. `nvda/source/NVDAObjects/UIA/__init__.py:2867`.

### Window objects

- [ ] Class `WindowProcessHandleContainer`: a process handle kept for a window's reads. `nvda/source/NVDAObjects/window/__init__.py:45`.
- [ ] Class `Window`: a window object: class, handle, process and owner. `nvda/source/NVDAObjects/window/__init__.py:68`. Legacy: "Focus announcement".
- [x] Class `Desktop`: the desktop window. `nvda/source/NVDAObjects/window/__init__.py:409`.

### Applications and sleep mode

- [ ] `toggleCurrentAppSleepMode`: Toggles sleep mode on and off for the active application. `nvda/source/globalCommands.py:283`.

### Moved from the skeleton

- [ ] `msg!` phrases with the generated English file, and `verbatim-i18n`'s ids converted to them, with its guide rewritten.
- [ ] Sleep mode as a field of the application's record.
- [ ] The guide of `verbatim-uia` and `books/dev/src/explanation/design/listener-without-connections.md`, `uia-shapes.md`, `wake-ups.md` and `ownership.md` (on `legacy`) rewritten with the readers they describe.

### The old product's features

- [ ] Re-add: Core's event queue as the old product tested it: merging, the MSAA limiter, outposts' intake and arbitration, held told elements, a window's destruction, and the listener's and outposts' own checks, with the old product's tests from `legacy` where a test of the port does not already cover them: tests `legacy:old/verbatim-core/tests/alloc.rs`, `legacy:old/verbatim-core/tests/held_tokens.rs`, `legacy:old/verbatim-core/tests/merge.rs`, `legacy:old/verbatim-core/tests/support/readers.rs`, `legacy:old/verbatim-core/src/batch_tests.rs`, `legacy:old/verbatim-core/src/entries_tests.rs`, `legacy:old/verbatim-core/src/event_queue/limiter_tests.rs`, `legacy:old/verbatim-core/src/event_queue/outposts_tests.rs`, `legacy:old/verbatim-core/src/event_queue/tests.rs`, `legacy:old/verbatim-core/src/held_tokens.rs`, `legacy:old/verbatim-core/src/proven.rs`, `legacy:old/verbatim-core/src/window_destroyed_tests.rs`, `legacy:old/verbatim-listener/src/listener.rs`, `legacy:old/verbatim-listener/src/listener/asked.rs`, `legacy:old/verbatim-listener/src/listener/tells.rs`, `legacy:old/verbatim-listener/src/reading/tests.rs`, `legacy:old/verbatim-listener-logic/src/check.rs`, `legacy:old/verbatim-listener-logic/src/check_threads.rs`, `legacy:old/verbatim-listener-logic/src/kept.rs`, `legacy:old/verbatim-listener-logic/src/schedule/tests.rs`, `legacy:old/verbatim-listener-logic/src/tell.rs`, `legacy:old/verbatim-model-old/src/batch/tests.rs`, `legacy:old/verbatim-model-old/src/event_kind.rs`, `legacy:old/verbatim-model-old/src/matcher.rs`, `legacy:old/verbatim-model-old/src/protocol/tests.rs`, `legacy:old/verbatim-model-old/src/request.rs`, `legacy:old/verbatim-model-old/src/tell.rs`, `legacy:old/verbatim-outpost/src/arbitration.rs`, `legacy:old/verbatim-outpost/src/conversion_measure.rs`, `legacy:old/verbatim-outpost/src/gates.rs`, `legacy:old/verbatim-outpost/src/outpost/mod.rs`, `legacy:old/verbatim-outpost/src/outpost/outbound.rs`, `legacy:old/verbatim-outpost/src/outpost/read.rs`, `legacy:old/verbatim-outpost/src/outpost/shell.rs`, `legacy:old/verbatim-outpost/src/outpost/store/tests.rs`, `legacy:old/verbatim-outpost/src/outpost/window.rs`, `legacy:old/verbatim-outpost-logic/src/charge.rs`, `legacy:old/verbatim-outpost-logic/src/intake.rs`, `legacy:old/verbatim-outpost-logic/src/tests.rs`, `legacy:old/verbatim-outpost-logic/src/tests/asked.rs`, `legacy:old/verbatim-outpost-logic/src/waiting.rs`, `legacy:old/verbatim-reader-rules/src/class.rs`, `legacy:old/verbatim-reader-rules/src/window.rs`. With them, a task switcher's end (`switchEnd`) in the fake focus's tests (`crates/verbatim-core-rewrite/src/tests/startup.rs`), since no test of Core and no recording holds one.

## Verification

- Recordings of File Explorer, Settings, System Information's tree and a Windows Forms dialog, replayed; matrix cells for every read and event these objects use, by UI Automation plain and remote, MSAA and window messages.

## Exit

- Every event kind is queued and judged as NVDA's, and each object class is chosen as NVDA chooses it.
- Every item checked or ruled; each difference from NVDA's speech has its parity entry; the area's NVDA reference runs retired once its NVDA items are built.

## Progress

Parity: 10 of 116 NVDA items in scope done, with 1 more ruled not applicable.

Out of scope: 0 rows.
