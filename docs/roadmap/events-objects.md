# Events and objects

Event intake as NVDA queues it, and MSAA, UI Automation and window objects with sleep mode, built on the objects pack: [the skeleton](../roadmap.md#skeleton)'s roles and common reads, states generated from NVDA's list, overlay tables from NVDA's maps, and NVDA's object speech with the phrase macro.

Rules: [Focus in Core](../../books/dev/src/explanation/design/focus-in-core.md), [the typed protocol](../design/typed-protocol.md) and [ADR 0002](../../books/dev/src/reference/adr/0002-no-screen-reader-per-outpost.md); NVDA's behaviour in [events](../nvda/events.md), [the object model](../nvda/object-model.md), [MSAA](../nvda/msaa.md) and [UI Automation](../nvda/uia.md).

## The work

- [ ] Before any other work here starts: Dickson rules on each difference from NVDA still marked **Pending** in [alerts](../parity/alerts.md), [backends](../parity/backends.md) and [changes-and-selection](../parity/changes-and-selection.md), shown to him with what each reader says (Dickson, 2026-12-27).

### One place for each fact

So that a new fact read from an application changes few files. The first two come before the corrections are moved, the rest after them:

- [ ] The reader rules' `WindowFacts` becomes `WindowNow`, the one description of a window as read, holding the protocol's own type for each fact.
- [ ] One file for each fact with a rule of its own in `verbatim-reader-rules-rewrite`: a row declares a property, and a rule's file holds its reads for each API and its tests. The compiler refuses a rule that leaves an API out by oversight, and only a row can make a rule's id.
- [ ] A table of plain property reads for each API in the real-API matrix, in place of a file for each, and mockapp's plain answers from its fixture, typed by the property's row. Each cell keeps a named test. Tests of the matrix that repeat another's check merge then.
- [ ] One macro writes what `verbatim-live` only passes on to Windows' APIs.
- [ ] What every event carries (its time and trace) is one value, and so is the head of every request (its number, trace and deadline).
- [ ] NVDA's states that Verbatim lacks, 20 of them, added in one change, with their order, labels and rules of silence, before the first control that needs one, so that a feature then only has its reader answer the state. With them, "has comment" and "dragging" are said, which Verbatim reads and leaves out (`TODO(port)`, `crates/verbatim-core-rewrite/src/features/announcement/speech.rs`).
- [ ] A UI Automation focus and every other focus share one ending, from where the walk met the held ancestry to the commit; today it is written twice (`gain_element` and `read_and_commit`). Before the first step that judges a focus. With it goes the handling of `PastDue` in reads, which never give it.
- [ ] Whether a control is presented is a table of behaviours, as its name, role and states are, before the first class that overrides it. The set of behaviours, 64 at most, says so at compile time.
- [ ] A fact read once for each program has one owner in the readers. Integer window messages are declared once.
- [ ] `Subtree::Uia` goes, with its resumed form and its tests (Dickson, 2026-12-28): the walk below a control by a UI Automation walker, which Core never asks for. `Subtree::Raw` walks UI Automation's children too, and no site of [the typed protocol](../design/typed-protocol.md) needs the other, whose two sentences on it are corrected.

### Rules for corrections

Built first, so that this phase's corrections for applications and UI frameworks are written once, as built-in extensions. The format and its meaning are in [the rules of extensions](../design/extension-rules.md); NVDA's corrections written in it, none of them tried in its program, are in [their own folder](../porting/rules/readme.md).

What must exist before the rules are judged:

- [x] The identity check for a repeated focus ([how it works](../../books/dev/src/explanation/design/focus-in-core.md), "A list item focused twice"): `settings_dialog` hears its list's item once.
- [x] The relatives NVDA takes by window (`crates/verbatim-reader-rules-rewrite/src/node/windows.rs`): a window reached by a relation, NVDA's usable windows as siblings, and an MSAA parent that skips its own window's object. The desktop is a parent that has none, which `context-menu-has-no-name` asks for.
- [ ] A walk past the edge of the program. `walk_step` ends at `ProcessBoundary`; Start's search results need the windows above described from Windows' state in the same request. NVDA asks that window itself, by either interface, so both answers are compared on a real Start menu.

The rules:

- [x] The rule types and the parser of `module.toml` with its load checks (`crates/verbatim-extension-rules`), which say when each rule is judged and what it reads. Its tests hold the cases of `docs/porting/rules/check_rules.py` and load every rule under `docs/porting/rules/`.
- [ ] The matcher, with the built-in files compiled into Verbatim and what the loader says of each rule logged ([the extension system](../design/extensions.md), "What is built when", which lists what this build settles). Loading installed files stays with [the extension host](extension-host.md). What else it needs:
  - *`application-version`,* which five of the rules use and nothing in Verbatim reads yet. The process that reads from the program reads it on demand ([the rules of extensions](../design/extension-rules.md), "What can be matched"), with this build or with the first rule that needs it, and it must be in the recording. It is a property of the control's window, asked in three places: by Core of the outpost before it judges an MSAA focus, by the listener's check worker for a UI Automation focus, and by the outpost as it chooses the interface. The program is the one that owns the window: the application inside a Store app's frame, not the frame. Office's four rules test only for versions that every supported Office reaches (10 and 16), so without those tests the fact is needed for `object-tree-level` alone, in Visual Studio and Management Studio, until [Word's module](office-word-outlook.md). For `windows-version` Core holds the build of Windows from its start (`Reducer::windows`).
  - *The limit of 1,000 other controls* a rule may look at ("Relatives are what Verbatim's reader gives" in the rules). The parser holds the number (`MOST_CONTROLS_SEEN`); the matcher counts, does nothing at the limit, and logs the rule and the control.
  - *Each control asked for each fact once in one read,* whichever rules, paths or judged controls want it, those the read already holds among them. Otherwise `parent.child` on each of 500 controls in a dialog asks 250,000 times.
  - *What a `redirect-focus` costs.* `Rule::reads` in `crates/verbatim-extension-rules/src/moment.rs` leaves out where the focus goes, so for `"active-child"`, which may look through 1,000 children, the log would say that nothing more is read.
  - *Long rows of siblings,* which `child`, `child-count` and `active-child` ask for: a remote program may read them in place of calls, by the two rules under "Rows of siblings" in [the extension system](../design/extensions.md), "What is built when".
  - *A parity entry for `redirect-focus = "ancestor"`,* which looks further than NVDA's four parents ("When the focus goes to an ancestor" in the rules; approved by Dickson, 2026-12-25).
- [ ] The facts by which a rule refuses a focus before the commit, carried by the candidate's one read ("Refusing a focus" in the rules of extensions). They cover NVDA's `shouldAllowIAccessibleFocusEvent` overrides in its application and toolkit code. What the build has to join (Dickson, 2026-12-25: with the matcher, since nothing asks for them before):
  - *Built already.* The candidate's read is `CandidateRead` (`crates/verbatim-core-rewrite/src/features.rs`), asked in `machinery/focus/candidate.rs` and, for a menu and for a focus Core looks for itself, in `machinery/focus/with_focus.rs`. The readers answer, for an MSAA object, `PropertyId::FocusInside` (the rules' `focus-inside`) and `PropertyId::WindowFocused` (`window-focused`) in any read, and `active-child` as `Relation::Names` with `NamedChild::Focused` or `Selected`, in a `PathFrom` step. All three have their cases in the real-API matrix, and no request of Core's names them yet. `Test` and `Condition` (`crates/verbatim-protocol/src/peer/condition.rs`) already let one step run only if an earlier one found an object with given values.
  - *Core first judges what the event itself carries,* the program, window and ids. For the rules still possible it adds to that one request the `ancestor`, `child`, `child-count`, `focus-inside`, `attributes`, `window-focused` or `current-focus` states they name, each under a condition that leaves its rule possible. With no such rule the request is as it is today, so no recording changes. A request holds 16 steps.
  - *Core checks a named child,* since some controls name a wrong one: that it is a child of the control, and says that it is focused or selected.
  - *Not read yet:* the child that a UI Automation element names as selected. `Relation::Names` answers "not there" for an element.
  - *Not reachable yet:* an ancestor in another program, which Start's results need; it waits for the walk past the edge of the program, above.
  - *To show in the tests:* that a control no rule names costs no further call, by the counts of a focus's calls, and the calls of each kind of rule against "What it costs" in the rules of extensions.
- [ ] The ten rules to try first, each in its program, since each rests on a different part of the format:
  - `office-dialog-field` with `sdm-focus-elsewhere`, in Word's Font dialog;
  - `list-view-unfocused-state-change`, Select All in a long list view, which must cause no read;
  - `qt-application-focus-proves-nothing`, `qt-container-is-trusted` and `qt-container-focus`, in a Qt 5 list, with their time behind a key;
  - `acrobat-document-before-its-field`, tabbing through a form;
  - `results-not-really-focused`, in Start's search;
  - `desktop-background-is-silent`, by Windows+D;
  - `list-focus-every-second`, in uTorrent;
  - `drop-down-is-named-by-its-label`, in Office's Options;
  - `help-keyword-list-focus`, in HTML Help's index;
  - `web-block-quote`, in Firefox and Chrome, and `chromium-figure`, in Chrome and Visual Studio Code. In a dialog's text both read IAccessible2's attributes, which the walk does not ask of its controls: a request of their own, of its sections and groups, brings them.
- [ ] The rest moved from `docs/porting/rules/` into their modules under `extensions/builtin/` (planned), each as it is tried in its program.

Corrections in code today. The code goes in the change that ships its rule, or one fact has two owners; every recording replays unchanged.

- [ ] `crates/verbatim-window-classes/src/lib.rs`:
  - `CLASS_MAP`, `inner_name` and `normalize`: `windows-forms-class`, `atl-class`, `toolkit-edit-class`, `toolkit-rich-edit-class`, `toolkit-rich-edit-20-class`, `rich-edit-50-class` and `scintilla-class`;
  - `GOOD`, `BAD` and `SHELL_ROOTS`: `windows-read-by-uia`, `windows-read-by-msaa` and `shell-windows-use-uia`. Core applies the last in every process, the rule in Explorer only.
- [ ] `provider_used` in `crates/verbatim-reader-rules-rewrite/src/node/choice.rs`: `list-views-by-msaa`. The code asks for the prefix `WindowsForms10.`, the rule for `WindowsForms`.
- [ ] The listener's drops in `crates/verbatim-reader-rules-rewrite/src/win_event.rs`: `excel-cells-proxied-events`, `ime-candidate-menus`, `desktop-and-taskbar-foreground` and `messenger-hidden-window`.
- [ ] `crates/verbatim-reader-rules-rewrite/src/values/uia_values.rs`: `dialogs-known-by-class`, `terminals-are-terminals` (not the console's half), `looping-selector-value`, and `search-fields-are-edit-fields` in part.
- [ ] `value_of` in `crates/verbatim-core-rewrite/src/objects/uia.rs`: `items-view-value-uia`. The reader answers the value, which a dump of the tree shows, and Core leaves it out, of the focus, its ancestors, a dialog's texts and a change of the value. `text_of` in `crates/verbatim-reader-rules-rewrite/src/values/table_facts.rs` leaves it out of a cell's header text too, which the reader joins.
- [ ] `read_place` in `crates/verbatim-reader-rules-rewrite/src/values/msaa_values.rs`: items of the window classes `ATL:SysListView32` and `TPTShellList` have a place in their list. No rule covers it.
- [ ] `plain_field` in `crates/verbatim-reader-rules-rewrite/src/values.rs`: `AkelEditW`, `AkelEditA` and `TScintilla` are edit fields. `scintilla-class` covers the last; AkelPad's has a rule that is not shipped, since AkelPad is out of scope (`akel-edit-is-an-edit-field` in `docs/porting/rules/not-shipped.rules.toml`).
- [ ] `TOAST_PARENT` in `crates/verbatim-core-rewrite/src/machinery/acceptance.rs` and `SHOW_CLASSES` in `verbatim-window-classes`: `notices-are-heard-to-appear` and `toasts-are-heard`.
- [ ] `focus_event`'s test of `bosa_sdm` in `crates/verbatim-core-rewrite/src/machinery/drain.rs`: `sdm-child-windows-are-not-focused`.
- [ ] `crates/verbatim-core-rewrite/src/objects/iaccessible.rs`: `tree-menu-item-is-a-tree-item`, in part, and `msi-dialog`. `is_generic_client` there names about 40 window classes whose clients are no generic ones; once rules or Core claim those clients, that they are claimed is the test, not their names.
- [ ] `ChromiumToggleButton` in `crates/verbatim-core-rewrite/src/objects/behaviours.rs`: `chromium-toggle-button-not-checkable`.
- [ ] `is_word_document` in `crates/verbatim-core-rewrite/src/objects/behaviours.rs`: a Word document is known by the class `_WwG` or by its automation id, and an input method's caret events on it are dropped. No rule covers it.
- [ ] `crates/verbatim-core-rewrite/src/features/own_program.rs`: `own-invisible-unknowns` and `own-invisible-unknowns-state`. Core tests its own process, the rule a program's name.

Decided, and not wired into the rewrite:

- [ ] A terminal's notifications, which repeat its output, are dropped in the listener (ADR 0003). `console-notifications` and `terminal-notifications` are the one place.
- [ ] Direction marks are removed from every name, value and description ([the parity ledger](../parity/text.md#direction-marks-in-names-and-values)). No reader does it today; they must, by `verbatim_text::strip_bidi_controls`, since no rule does.
- [ ] What Windows answers for `window-focused` when another program is in front, tested before the matcher uses it. The matrix's test does not bring one in front, and another test suggests that the claim in the rules of extensions, that the fact stays true, is wrong; the three texts that say so are then corrected.
- [ ] `Rule::reads` names every read a rule costs before a focus is accepted, `attributes`, `window-focused`, `current-focus` states and `application-version` among them, and a new fact does not compile until it is placed. A program's version is read from the numbers its text starts with.
- [ ] An attribute's `missing = true` or `blank = true` does not count as the identifying fact that some rules need beside them ([the rules of extensions](../design/extension-rules.md), "What can be matched"; Dickson, 2026-12-28); the loader counts it today (`crates/verbatim-extension-rules/src/raw.rs`).

### Event intake

- [ ] Two matrix tests of events Verbatim already hears, each large (Dickson, 2026-12-26): a real Alt+Tab, whose end is `EVENT_SYSTEM_SWITCHEND`, heard in the scenario `windows_in_turn`; and a switch to the secure desktop and back, `EVENT_SYSTEM_DESKTOPSWITCH`, across which the keyboard hook is given no release of a key held down and the input desktop does not open.
- [x] A changed property read again where NVDA does, whichever API told it (`read_now` in `crates/verbatim-core-rewrite/src/machinery/events.rs`), so that Verbatim's own menu keeps its name after a change of it, and a dialog's text is read again once its description is empty (`Dialog._get_description`, `nvda/source/NVDAObjects/behaviors.py:189`).
- [ ] Event `desktopSwitch` from WinEvents: EVENT_SYSTEM_DESKTOPSWITCH raises `event_desktopSwitch`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:35`. Legacy: "The secure desktop and the lock state".
- [ ] Event `alert` from WinEvents: EVENT_SYSTEM_ALERT raises `event_alert`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:37`. Legacy: "Help balloons and progress bars".
- [x] Event `menuStart` from WinEvents: EVENT_SYSTEM_MENUSTART raises `event_menuStart`; EVENT_SYSTEM_MENUPOPUPSTART raises `event_menuStart`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:38`, `nvda/source/IAccessibleHandler/internalWinEventHandler.py:40`. Legacy: "Menus".
- [x] Event `menuEnd` from WinEvents: EVENT_SYSTEM_MENUEND raises `event_menuEnd`; EVENT_SYSTEM_MENUPOPUPEND raises `event_menuEnd`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:39`, `nvda/source/IAccessibleHandler/internalWinEventHandler.py:41`. Legacy: "Menus".
- [ ] Event `scrollingStart` from WinEvents: EVENT_SYSTEM_SCROLLINGSTART raises `event_scrollingStart`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:42`.
- [x] Event `switchEnd` from WinEvents: EVENT_SYSTEM_SWITCHEND raises `event_switchEnd`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:44`. Legacy: "Alt+Tab switcher".
- [ ] Event `show` from WinEvents: EVENT_OBJECT_SHOW raises `event_show`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:46`. Legacy: "Help balloons and progress bars".
- [x] Event `hide` from WinEvents: EVENT_OBJECT_HIDE raises `event_hide`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:47`.
- [ ] Event `destroy` from WinEvents: EVENT_OBJECT_DESTROY raises `event_destroy`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:48`.
- [x] Event `descriptionChange` from WinEvents: EVENT_OBJECT_DESCRIPTIONCHANGE raises `event_descriptionChange`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:49`. Legacy: "Focus announcement".
- [x] Event `locationChange` from WinEvents: EVENT_OBJECT_LOCATIONCHANGE raises `event_locationChange`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:50`.
- [x] Event `nameChange` from WinEvents: EVENT_OBJECT_NAMECHANGE raises `event_nameChange`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:51`. Legacy: "Focus announcement".
- [x] Event `selection` from WinEvents: EVENT_OBJECT_SELECTION raises `event_selection`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:52`. Legacy: "Selection and controlled lists".
- [x] Event `selectionAdd` from WinEvents: EVENT_OBJECT_SELECTIONADD raises `event_selectionAdd`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:53`.
- [x] Event `selectionRemove` from WinEvents: EVENT_OBJECT_SELECTIONREMOVE raises `event_selectionRemove`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:54`.
- [x] Event `selectionWithIn` from WinEvents: EVENT_OBJECT_SELECTIONWITHIN raises `event_selectionWithIn`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:55`.
- [x] Event `stateChange` from WinEvents: EVENT_OBJECT_STATECHANGE raises `event_stateChange`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:56`. Legacy: "State changes".
- [x] Event `valueChange` from WinEvents: EVENT_OBJECT_VALUECHANGE raises `event_valueChange`. `nvda/source/IAccessibleHandler/internalWinEventHandler.py:57`. Legacy: "Value changes and sliders".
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
- [ ] Event `stateChange` from UIAProperty: UIA_ExpandCollapseExpandCollapseStatePropertyId raises `event_stateChange`; UIA_ToggleToggleStatePropertyId raises `event_stateChange`; UIA_IsEnabledPropertyId raises `event_stateChange`. `nvda/source/UIAHandler/__init__.py:230`, `nvda/source/UIAHandler/__init__.py:231`, `nvda/source/UIAHandler/__init__.py:232`. Legacy: "State changes". A toggle button's pressed state, and a focus's new name, are built and only their unit tests have heard them: both are heard beside NVDA in one scenario with this phase's other UI Automation controls.
- [ ] Event `valueChange` from UIAProperty: UIA_ValueValuePropertyId raises `event_valueChange`; UIA_RangeValueValuePropertyId raises `event_valueChange`. `nvda/source/UIAHandler/__init__.py:233`, `nvda/source/UIAHandler/__init__.py:234`. Legacy: "Value changes and sliders".
- [ ] Event `UIA_controllerFor` from UIAProperty: UIA_ControllerForPropertyId raises `event_UIA_controllerFor`. `nvda/source/UIAHandler/__init__.py:235`. Legacy: "Selection and controlled lists".
- [ ] Event `UIA_itemStatus` from UIAProperty: UIA_ItemStatusPropertyId raises `event_UIA_itemStatus`. `nvda/source/UIAHandler/__init__.py:236`. The focus's change is told to Core by this name; no rule or command acts on it yet.
- [ ] Event `UIA_dragDropEffect` from UIAProperty: UIA_DragDropEffectPropertyId raises `event_UIA_dragDropEffect`. `nvda/source/UIAHandler/__init__.py:237`.
- [ ] Event `UIA_dropTargetEffect` from UIAProperty: UIA_DropTargetDropTargetEffectPropertyId raises `event_UIA_dropTargetEffect`. `nvda/source/UIAHandler/__init__.py:238`.
- [ ] Setting `UIA.enabled`, `boolean(default=true)`. `nvda/source/config/configSpec.py:301`. covered: Verbatim chooses the backend per window. Legacy: "A window's backend". Generated.
- [ ] Setting `UIA.winConsoleImplementation`, `option("auto", "legacy", "UIA", default="auto")`. `nvda/source/config/configSpec.py:303`. covered: Verbatim chooses the backend per window. Legacy: "Console windows". Generated.
- [ ] Setting `UIA.eventRegistration`, `option("auto", "selective", "global", default="auto")`. `nvda/source/config/configSpec.py:304`. port: UI Automation event subscription choice. Generated.
- [ ] Setting `UIA.enhancedEventProcessing`, `featureFlag(optionsEnum="BoolFlag", behaviorOfDefault="enabled")`. `nvda/source/config/configSpec.py:309`. covered: Verbatim chooses the backend per window. Legacy: "A window's backend". Generated.
- [ ] Before the first capture, the event recorder (`verbatim-event-record`) keeps what the phase needs: the drag and drop effects, a notification's kind, processing and activity, and the elements a `ControllerFor` change names. A how-to says how to use it.
- [ ] Text that Windows gives with an unpaired surrogate is kept whole, as the other reads keep it: MSAA text, a window's text and class, a notification's text and a program's path.
- [ ] With the features they protect, the tests of the old fixes b85340dfb (a menu item's checked state from its older interface) and 08252555d (text changes followed only in Word's document and terminals).

### MSAA objects

- [ ] Class `IA2TextTextInfo`: text read through IAccessible2's text interface. `nvda/source/NVDAObjects/IAccessible/__init__.py:233`. A character's rectangle with no width and no height, as Gecko and Chromium can answer, counts as no place; without this, the highlight and the mouse go to a corner of the screen or of the control (`nvda/source/NVDAObjects/IAccessible/__init__.py:256`). A selection of nothing is set by moving the caret, since Chrome otherwise selects a whole table cell (`nvda/source/NVDAObjects/IAccessible/__init__.py:347`). A character of two UTF-16 units is widened to both, since Gecko and Chromium answer one of them; without this, half an emoji is read (`nvda/source/NVDAObjects/IAccessible/__init__.py:396`, issue 8953). A word that does not hold the offset asked for is replaced by the one offset; without this, moving by word reads a wrong word or stands still (`nvda/source/NVDAObjects/IAccessible/__init__.py:412`). Its text with controls and formatting is answered as [the one list that UI Automation's is](../../books/dev/src/explanation/design/text-with-formatting.md): `FormattedTextNodeRef` gains the variant `Ia2`, and the step's lists of IAccessible2 and MSAA properties are filled for such a text alone, `attributes` among them, so no other text's request changes. A property of the set that an interface cannot read is not asked of it. It ports `_getText` and `_iterRecursiveText` (`nvda/source/NVDAObjects/IAccessible/ia2TextMozilla.py:356` and 302), going into each embedded object character; a picture there is a `StandIn`. A run whose attributes cannot be read has that failure as its formatting. The source works out an offset in a chunk that joins several objects itself. An object with no unique id has no identity.
- [ ] Class `IAccessible`: the MSAA and IAccessible2 object: its properties, events and position. `nvda/source/NVDAObjects/IAccessible/__init__.py:513`. Legacy: "Focus announcement".
- [ ] Class `ContentGenericClient`: a generic client area with content. `nvda/source/NVDAObjects/IAccessible/__init__.py:2288`. Verbatim has its choice and its unknown role, `Is::GenericClient`, built ahead of the objects row as a part of it (Claude, 2026-12-11; `books/dev/src/explanation/design/focus-in-core.md`, "Verbatim's own program"); its display-model text waits for the display model.
- [ ] Class `GenericWindow`: a generic window. `nvda/source/NVDAObjects/IAccessible/__init__.py:2301`.
- [ ] Class `WindowRoot`: the root of a top-level window. `nvda/source/NVDAObjects/IAccessible/__init__.py:2306`. Traversal: typed-protocol section A7. Built: its container, the group box it is in (`crates/verbatim-reader-rules-rewrite/src/node/group_box.rs`). Remaining: the rest of the class.
- [x] A dialog's text reads inside option panes, panels, paragraphs, sections and text frames. `nvda/source/NVDAObjects/behaviors.py:112`. Traversal: typed-protocol site 4.
- [ ] An MSAA client that NVDA makes a `Dialog` by its window class is one inside another dialog's text too, so that the focus in it ends that text. `nvda/source/NVDAObjects/behaviors.py:125`. Traversal: typed-protocol site 4.
- [x] A read-only MSAA edit field in a dialog's text is read whole through its window's text, not as its value (`crates/verbatim-core-rewrite/src/machinery/object/dialogs.rs`). A rich edit control's is still its value. `nvda/source/NVDAObjects/behaviors.py:177`. Traversal: typed-protocol site 4.
- [ ] Class `Groupbox`: a group box, its label read for its first control. `nvda/source/NVDAObjects/IAccessible/__init__.py:2376`. Legacy: "Native controls". Traversal: typed-protocol site 9. Its description is slow to read, so whether it is announced as an ancestor is worked out once for each object (`nvda/source/NVDAObjects/IAccessible/__init__.py:2400`).
- [ ] Class `TrayClockWClass`: the taskbar clock. `nvda/source/NVDAObjects/IAccessible/__init__.py:2411`. Chosen by 2 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2851 to 2852).
- [x] Class `OutlineItem`: a tree item read through MSAA. `nvda/source/NVDAObjects/IAccessible/__init__.py:2437`.
- [ ] Class `List`: an MSAA list. `nvda/source/NVDAObjects/IAccessible/__init__.py:2446`. Chosen by 2 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2855 to 2859). Legacy: "Native controls".
- [ ] Class `SysLinkClient`: a SysLink control's client. `nvda/source/NVDAObjects/IAccessible/__init__.py:2457`.
- [ ] Class `SysLink`: a SysLink control, read as a link. `nvda/source/NVDAObjects/IAccessible/__init__.py:2467`. Chosen by 2 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2873 to 2874). Its name ends at the first null character, since Explorer answers a wrong length; without this, garbage follows the name (`nvda/source/NVDAObjects/IAccessible/__init__.py:2468`, issue 451).
- [ ] Class `TaskList`: the legacy Alt+Tab task list, not presented as a focus ancestor. `nvda/source/NVDAObjects/IAccessible/__init__.py:2479`. Chosen by 2 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2875 to 2876). Legacy: "Alt+Tab switcher".
- [ ] Class `TaskListIcon`: an item of the legacy task list, read as an icon with its position. `nvda/source/NVDAObjects/IAccessible/__init__.py:2490`. Chosen by 2 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2877 to 2878). Legacy: "Alt+Tab switcher".
- [ ] Class `MenuItem`: a menu item. `nvda/source/NVDAObjects/IAccessible/__init__.py:2700`. Legacy: "Menus". An item with no name is named by the text drawn at its place, so the place converted for a scaled screen ([the screen curtain and highlight](curtain.md)) serves the name too; without this, such items in 32-bit programs, such as Dev-C++ and Balabolka, get a wrong name or none (`nvda/source/NVDAObjects/IAccessible/__init__.py:2700` and 2720, issues 19225 and 20158).
- [ ] Class `Taskbar`: the taskbar, its focus spoken. `nvda/source/NVDAObjects/IAccessible/__init__.py:2729`. Legacy: "Menus".
- [ ] Class `Button`: a push button. `nvda/source/NVDAObjects/IAccessible/__init__.py:2740`.
- [ ] Class `InaccessibleListBoxItem`: a list box item whose MSAA is incomplete. `nvda/source/NVDAObjects/IAccessible/__init__.py:2748`.
- [ ] Class `InaccessibleComboBox`: a combo box whose MSAA is incomplete. `nvda/source/NVDAObjects/IAccessible/__init__.py:2758`.
- [ ] Class `StaticText`: static text and status bars. `nvda/source/NVDAObjects/IAccessible/__init__.py:2768`. Chosen by 2 class map entries (`nvda/source/NVDAObjects/IAccessible/__init__.py`, lines 2842 to 2843).
- [ ] Class `Titlebar`: a title bar. `nvda/source/NVDAObjects/IAccessible/__init__.py:2778`.
- [ ] Class `ReBarWindow32Client`: a rebar's client area. `nvda/source/NVDAObjects/IAccessible/__init__.py:2787`. Its first and last child come from its child windows, since `accNavigate` does not work there and its list of children holds stray buttons beside each window; without this, object navigation meets buttons that lead nowhere (`nvda/source/NVDAObjects/IAccessible/__init__.py:2793`).
- [ ] Class `ListviewPane`: a list view pane. `nvda/source/NVDAObjects/IAccessible/__init__.py:2802`.
- [ ] Class `UIItem`: a DirectUI item. `nvda/source/NVDAObjects/IAccessible/__init__.py:2831`.
- [ ] `IAccessible.event_valueChange`: speaks a changed value. `nvda/source/NVDAObjects/IAccessible/__init__.py:2019`. Legacy: "Value changes and sliders".
- [ ] `IAccessible.event_alert`: speaks an alert. `nvda/source/NVDAObjects/IAccessible/__init__.py:2025`. Legacy: "Help balloons and progress bars". Traversal: typed-protocol site 5.
- [x] `IAccessible.event_selectionAdd`: an item added to a selection. `nvda/source/NVDAObjects/IAccessible/__init__.py:2086`.
- [x] `IAccessible.event_selectionRemove`: an item removed from a selection. `nvda/source/NVDAObjects/IAccessible/__init__.py:2089`.
- [x] `IAccessible.event_selectionWithIn`: a change of the selection within a container. `nvda/source/NVDAObjects/IAccessible/__init__.py:2092`.
- [ ] `TaskList.event_gainFocus`: speaks the newly focused object. `nvda/source/NVDAObjects/IAccessible/__init__.py:2482`. Legacy: "Focus announcement".
- [ ] `MenuItem.event_gainFocus`: speaks the newly focused object. `nvda/source/NVDAObjects/IAccessible/__init__.py:2723`. Legacy: "Focus announcement".
- [ ] `Taskbar.event_gainFocus`: speaks the newly focused object. `nvda/source/NVDAObjects/IAccessible/__init__.py:2732`. Legacy: "Focus announcement".

### UI Automation objects

- [ ] Class `UIATextInfo`: text read through UI Automation's text pattern. `nvda/source/NVDAObjects/UIA/__init__.py:92`. Legacy: "Caret keys". The line a focus with text says is the skeleton's, with classic edit text.
- [ ] Class `UIA`: the UI Automation object: its properties, events and position. `nvda/source/NVDAObjects/UIA/__init__.py:1142`. Legacy: "Focus announcement".
- [ ] Class `XamlEditableText`: XAML editable text. `nvda/source/NVDAObjects/UIA/__init__.py:2597`.
- [ ] Class `TreeviewItem`: a UI Automation tree item, its level and expanded state. `nvda/source/NVDAObjects/UIA/__init__.py:2601`. Legacy: "State changes".
- [ ] Class `MenuItem`: a UI Automation menu item. `nvda/source/NVDAObjects/UIA/__init__.py:2622`. Legacy: "Menus". Some Windows Forms menu items say that they are checked, and what they do, only by their older MSAA state and description. Core reads both (`legacy_state` and `legacy_description` in `crates/verbatim-core-rewrite/src/features.rs`) and does not speak them yet; without this, "checked" is never heard.
- [ ] Class `UIColumnHeader`: a column header. `nvda/source/NVDAObjects/UIA/__init__.py:2665`. Its description is its help text and then its item status, which in File Explorer tells the sort order; without the status, the order is not said (`nvda/source/NVDAObjects/UIA/__init__.py:2666`).
- [ ] Class `UIItem`: a UI Automation item in a list. `nvda/source/NVDAObjects/UIA/__init__.py:2675`.
- [ ] Class `SensitiveSlider`: a slider that gives the focus to its thumb. The slider is said as the focus enters it, and a change of its value is spoken while the focus is on a thumb that is its child. `nvda/source/NVDAObjects/UIA/__init__.py:2708`. Legacy: "Value changes and sliders".
- [ ] Class `ControlPanelLink`: a Control Panel link. `nvda/source/NVDAObjects/UIA/__init__.py:2722`.
- [ ] Class `_NetFrameworkWinFormsComboBox`: a Windows Forms combo box. `nvda/source/NVDAObjects/UIA/__init__.py:2734`.
- [x] Class `ComboBoxWithoutValuePattern`: a combo box with no value pattern, its value from its selection. `nvda/source/NVDAObjects/UIA/__init__.py:2746`.
- [ ] Class `ListItem`: a UI Automation list item and its selection. `nvda/source/NVDAObjects/UIA/__init__.py:2769`. Legacy: "Selection and controlled lists". Moving through a closed combo box is silent today: selecting an item in a combo box with no value pattern, or one that raises no value change, speaks the combo box's new value (`ListItem.event_stateChange`, `nvda/source/NVDAObjects/UIA/__init__.py:2786`), which for a combo box with no value pattern is the name of the item selected in it (`ComboBoxWithoutValuePattern._get_value`, line 2762). Verbatim reads that name at the focus, not yet as it changes.
- [x] Class `Dialog`: a UI Automation dialog. `nvda/source/NVDAObjects/UIA/__init__.py:2807`. Legacy: "A dialog read once it is shown".
- [ ] Class `Toast_win8`: Windows 8 toasts. `nvda/source/NVDAObjects/UIA/__init__.py:2811`. not applicable: Windows 8 toasts (`ToastContentHost`, `NVDAObjects/UIA/__init__.py:1276`); Verbatim supports Windows 11 only.
- [ ] Class `Toast_win10`: Windows 10 and 11 toasts, with a repeat within a second dropped. `nvda/source/NVDAObjects/UIA/__init__.py:2815`. Legacy: "Toasts".
- [ ] Class `ToolTip`: a UI Automation tooltip. `nvda/source/NVDAObjects/UIA/__init__.py:2837`. Legacy: "Help balloons and progress bars".
- [ ] Class `WpfTextView`: a WPF text view, its name and state changes ignored. `nvda/source/NVDAObjects/UIA/__init__.py:2841`. Reading a text attribute makes it raise them too, so no read may follow from them (`nvda/source/NVDAObjects/UIA/__init__.py:2842`).
- [ ] Class `SearchField`: a search field with suggestions. `nvda/source/NVDAObjects/UIA/__init__.py:2855`. Legacy: "Selection and controlled lists".
- [ ] Class `SuggestionsList`: a suggestion list, its count spoken when its layout changes. `nvda/source/NVDAObjects/UIA/__init__.py:2861`. Legacy: "Selection and controlled lists". Earlier speech is stopped before each count, since the Microsoft Store's search raises the change over and over; without this, "5 suggestions" queues up (`nvda/source/NVDAObjects/UIA/__init__.py:2867` to 2882).
- [ ] Class `SuggestionListItem`: a suggestion, spoken when selected. `nvda/source/NVDAObjects/UIA/__init__.py:2885`. Legacy: "Selection and controlled lists". Its role and states are built (`suggestion_item`, `crates/verbatim-core-rewrite/src/objects/uia.rs`). A check box with no Toggle pattern is said "not checked" there, found by reading only: every check box is made checkable, where NVDA makes one so only by its toggle state (`nvda/source/NVDAObjects/UIA/__init__.py:2067` to 2086).
- [ ] Class `ProgressBar`: a UI Automation progress bar. `nvda/source/NVDAObjects/UIA/__init__.py:2933`. Legacy: "Progress bars as Core's asks".
- [x] `UIA.event_loseFocus`: ends what was kept for the focus that left. `nvda/source/NVDAObjects/UIA/__init__.py:1628`.
- [ ] `UIA.event_UIA_controllerFor`: notices a changed controlled element. `nvda/source/NVDAObjects/UIA/__init__.py:2505`. Legacy: "Selection and controlled lists".
- [ ] `UIA.event_UIA_elementSelected`: speaks the item selected. `nvda/source/NVDAObjects/UIA/__init__.py:2508`. Legacy: "Selection and controlled lists".
- [ ] `UIA.event_valueChange`: speaks a changed value. `nvda/source/NVDAObjects/UIA/__init__.py:2511`. Legacy: "Value changes and sliders".
- [ ] `UIA.event_UIA_systemAlert`: speaks a system alert. `nvda/source/NVDAObjects/UIA/__init__.py:2516`.
- [ ] `UIA.event_UIA_notification`: speaks a UI Automation notification. `nvda/source/NVDAObjects/UIA/__init__.py:2528`. Legacy: "UIA notifications". While say all runs, a notification marked "most recent" is spoken at once and say all goes on; without this, "Loading complete" in Edge ends the reading of a page (`nvda/source/NVDAObjects/UIA/__init__.py:2552`).
- [ ] `UIA.event_UIA_dragDropEffect`: speaks a drag's drop effect. `nvda/source/NVDAObjects/UIA/__init__.py:2559`.
- [ ] `UIA.event_UIA_dropTargetEffect`: speaks a drop target's effect. `nvda/source/NVDAObjects/UIA/__init__.py:2566`. Where the sender's own effect is empty, the one of the nearest focus ancestor that has one is spoken; without this, a drag can say nothing (`nvda/source/NVDAObjects/UIA/__init__.py:2575`).
- [ ] `SensitiveSlider.event_focusEntered`: speaks a container the focus entered. `nvda/source/NVDAObjects/UIA/__init__.py:2711`. Legacy: "Focus ancestry and window on switching".
- [ ] `SensitiveSlider.event_valueChange`: speaks a changed value. `nvda/source/NVDAObjects/UIA/__init__.py:2714`. Legacy: "Value changes and sliders". The slider is the parent of the focused thumb, and its change reaches Core by no way today: the follow is of the focus alone, and the listener drops the range value of anything but a progress bar (`unwanted`, `crates/verbatim-reader-rules-rewrite/src/event.rs`). It needs the focus's parent followed too, or that drop narrowed.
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
- [ ] Event acceptance as NVDA's `shouldAcceptEvent` (`nvda/source/eventHandler.py` 481 to 599). Built: `machinery/acceptance.rs`. Remaining: the windowless Chromium rule, which needs a design, and the Windows Forms combo box.
- [ ] Port NVDA's exact-output tests as tests of the existing ports: `nvda/tests/unit/test_speechShortcutKeys.py` (10) and the four of `nvda/tests/unit/test_controlTypes.py` in `TestProcessStates` and `TestStateOrder`.
- [ ] Sleep mode as a field of the application's record.
- [ ] The guide of `verbatim-uia` and `books/dev/src/explanation/design/listener-without-connections.md`, `uia-shapes.md`, `wake-ups.md` and `ownership.md` (on `legacy`) rewritten with the readers they describe.

### The old product's features

- [ ] Re-add: Core's event queue as the old product tested it: merging, the MSAA limiter, outposts' intake and arbitration, held told elements, a window's destruction, and the listener's and outposts' own checks, with the old product's tests from `legacy` where a test of the port does not already cover them: tests `legacy:old/verbatim-core/tests/alloc.rs`, `legacy:old/verbatim-core/tests/held_tokens.rs`, `legacy:old/verbatim-core/tests/merge.rs`, `legacy:old/verbatim-core/tests/support/readers.rs`, `legacy:old/verbatim-core/src/batch_tests.rs`, `legacy:old/verbatim-core/src/entries_tests.rs`, `legacy:old/verbatim-core/src/event_queue/limiter_tests.rs`, `legacy:old/verbatim-core/src/event_queue/outposts_tests.rs`, `legacy:old/verbatim-core/src/event_queue/tests.rs`, `legacy:old/verbatim-core/src/held_tokens.rs`, `legacy:old/verbatim-core/src/proven.rs`, `legacy:old/verbatim-core/src/window_destroyed_tests.rs`, `legacy:old/verbatim-listener/src/listener.rs`, `legacy:old/verbatim-listener/src/listener/asked.rs`, `legacy:old/verbatim-listener/src/listener/tells.rs`, `legacy:old/verbatim-listener/src/reading/tests.rs`, `legacy:old/verbatim-listener-logic/src/check.rs`, `legacy:old/verbatim-listener-logic/src/check_threads.rs`, `legacy:old/verbatim-listener-logic/src/kept.rs`, `legacy:old/verbatim-listener-logic/src/schedule/tests.rs`, `legacy:old/verbatim-listener-logic/src/tell.rs`, `legacy:old/verbatim-model-old/src/batch/tests.rs`, `legacy:old/verbatim-model-old/src/event_kind.rs`, `legacy:old/verbatim-model-old/src/matcher.rs`, `legacy:old/verbatim-model-old/src/protocol/tests.rs`, `legacy:old/verbatim-model-old/src/request.rs`, `legacy:old/verbatim-model-old/src/tell.rs`, `legacy:old/verbatim-outpost/src/arbitration.rs`, `legacy:old/verbatim-outpost/src/conversion_measure.rs`, `legacy:old/verbatim-outpost/src/gates.rs`, `legacy:old/verbatim-outpost/src/outpost/mod.rs`, `legacy:old/verbatim-outpost/src/outpost/outbound.rs`, `legacy:old/verbatim-outpost/src/outpost/read.rs`, `legacy:old/verbatim-outpost/src/outpost/shell.rs`, `legacy:old/verbatim-outpost/src/outpost/store/tests.rs`, `legacy:old/verbatim-outpost/src/outpost/window.rs`, `legacy:old/verbatim-outpost-logic/src/charge.rs`, `legacy:old/verbatim-outpost-logic/src/intake.rs`, `legacy:old/verbatim-outpost-logic/src/tests.rs`, `legacy:old/verbatim-outpost-logic/src/tests/asked.rs`, `legacy:old/verbatim-outpost-logic/src/waiting.rs`, `legacy:old/verbatim-reader-rules/src/class.rs`, `legacy:old/verbatim-reader-rules/src/window.rs`. With them, a task switcher's end (`switchEnd`) in the fake focus's tests (`crates/verbatim-core-rewrite/src/tests/startup.rs`), since no test of Core and no recording holds one. Legacy rows: "Window destruction".

## Verification

- Recordings of File Explorer, Settings, System Information's tree and a Windows Forms dialog, replayed; matrix cells for every read and event these objects use, by UI Automation plain and remote, MSAA and window messages.

## Exit

- Every event kind is queued and judged as NVDA's, and each object class is chosen as NVDA chooses it.
- Every item checked or ruled; each difference from NVDA's speech has its parity entry; the area's NVDA reference runs retired once its NVDA items are built.

## Progress

Out of scope: 0 rows.
