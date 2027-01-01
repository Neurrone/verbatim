# Focus announcement

Deliberate differences in what a focus announcement contains and in what order.

### Focus announcement content and property order

NVDA says an empty web field's placeholder and then "blank" (`speech/speech.py` 834 to 848). Only web fields have a placeholder (`NVDAObjects/__init__.py` 1212; `NVDAObjects/IAccessible/ia2Web.py` 183; `NVDAObjects/IAccessible/MSHTML.py` 603; `NVDAObjects/UIA/web.py` 416).

Verbatim: a placeholder is not read, so such a field says "blank" where its text is read.

**Approved** (Dickson, 2026-12-30) until [the IAccessible2 phase](../roadmap/ia2-helper.md) matches NVDA.

### Text on focus

NVDA reads an edit field's selection or the line at the caret in place of its value (`speech/speech.py` 905 to 923). When the program fails to say where the caret is, NVDA says the text's first line, which may not be the user's (`NVDAObjects/UIA/__init__.py` 488 to 496).

Verbatim says such a field's name and role alone (`focus_text`, `crates/deterministic/verbatim-core/src/machinery/focus/text.rs`). The error sound is to go with them ([the focus phase](../roadmap/focus.md)).

**Approved** (Dickson, 2026-12-30).

A text that answers null for its selection, which Microsoft documents for one with no caret (`ITextProvider::GetSelection`), is said with its first line, as one that answers an empty list is by both. By NVDA's code a null fails with a `ValueError` that nothing there catches (`NVDAObjects/UIA/__init__.py` 493, `speech/speech.py` 905 to 908), so it would not say the focus at all. Verbatim's reading of null was run against mockapp (`contract/facts/faults.rs`); what NVDA says was read from its source, not run.

**Approved** (Dickson, 2026-12-31).

A UI Automation focus inside a larger window, such as one of Start's search results, whose element Verbatim cannot find is said without its text, and its caret keys say nothing: [backends](backends.md), "Focus elements an outpost cannot find".

### Table cell coordinates

NVDA says a cell's row and column, and leaves out one the same as the last it spoke in that table: "Smith row 2 column 3" (`speech/speech.py` 2085 to 2135; [Speech](../nvda/speech.md), "Table cell coordinates").

Verbatim says neither: "Smith". A UI Automation cell's table and headers are read before it is said, and nothing is said of them yet.

**Approved** (Dickson, 2026-12-30) until [the focus phase](../roadmap/focus.md) matches NVDA ("Table cells").

### Dialog text, which NVDA reads on entering a dialog

NVDA's `Dialog` class, chosen for an MSAA dialog, alert or property page, an `MsiDialogCloseClass` client and a UI Automation dialog, gives a dialog with no description of its own its text as its description, read when its speech asks for it: `getDialogText` over its children, descending into containers, keeping static text, links and read-only single-line edits, and skipping hidden and unavailable children, a grouping's description and a label for the next control (`NVDAObjects/behaviors.py` 89 to 194).

Verbatim, in the rewrite's Core, does as NVDA, reading each entered dialog's text, and the focus's when it is one, just before saying it, once the focus is committed, by the same rules (`features/announcement/dialog.rs`), and each control in it is what the rules of extensions make of it, as an NVDA object is what its classes make of it. Its differences:

- The text of an MSAA edit field in a rich edit control or an IAccessible2 object is its value, not the text NVDA's text info reads, until a text step reads one there (a `TODO(port)`).
- The walk ends at an object more than 100 levels below the dialog, and what was read so far is spoken, where NVDA goes as deep as the tree does (`NVDAObjects/behaviors.py` 100 to 146) until Python's recursion fails. Ruled by Dickson, 2026-12-16.
- The walk ends at an element it has already visited, its text so far spoken: a guard against a provider whose tree loops (`docs/design/security-model.md`, U2), which NVDA would walk until its recursion fails. Ruled by Dickson, 2026-12-16. A looping MSAA tree is usually not recognised as a repeat, its objects having no address, so it is walked to 100 levels, and a text inside the loop can be spoken up to about 100 times. An element is recognised as visited only within one walk, so a container that a rule of an extension made one, which is walked by itself, and that has itself below it is walked again down to the same 100 levels.
- The texts of the dialogs a focus enters share the 11 seconds of the focus's job (`HANDLING_DEADLINE`). When they run out, as with a dialog that has new children without end or a very large tree, or when the window stops responding or the user leaves it, Verbatim says that dialog and any other entered without their text, then the focus, which has 11 seconds of its own whenever a dialog's text was asked for. A focus in a text field whose own text is not answered in them either is not said, as in NVDA, which builds the whole of an object's speech, its text last, before it says any (`speech/speech.py` 850 to 934). NVDA's watchdog cancels a slow MSAA read, which loses that dialog's whole announcement and not the focus's, since each entered container is an event of its own (`eventHandler.py`, `executeEvent`); a UI Automation read is not cancelled, and NVDA goes on reading ([backends](backends.md), "A focus whose ancestors take longer than 11 seconds"). **Approved** (Dickson, 2026-12-25).
- A text longer than 1 MiB (`MAX_RANGE_BYTES`) is spoken as far as that, and an MSAA object gives at most its first 10,000 children (`MAX_CHILDREN`, `crates/verbatim-ia2/src/accessible.rs`).

**Approved** (Dickson, 2026-12-16): the edit field until it is built ([events and objects](../roadmap/events-objects.md)), the rest as they are. The texts that run out of time were approved apart, above.

A window read through MSAA that is a child of a UI Automation element is entered at its client object, as an MSAA parent's child window is in both readers. NVDA enters it at its window object (`NVDAObjects/IAccessible/__init__.py` 572 to 575) and goes down through its title bar, menus, scroll bars and client, each asked of the application. The text is the same, but for two of NVDA's rules that compare a text with the control beside it (`NVDAObjects/behaviors.py` 150 to 177): a text that is the next control's name, and a text after a grouping, are left out by Verbatim there and said by NVDA, which sees two windows. By the code of both; no recording holds such a dialog.

**Approved** (Dickson, 2026-12-27): a dialog's text is found by the same rules whether it is read through UI Automation or MSAA.

A text read through UI Automation that goes after its parent's children were listed and before the walk reaches it is left out by Verbatim, which reads each child as it reaches it, and the dialog is said with its other texts. NVDA has the text's name and role from the call that lists the children (`NVDAObjects/UIA/__init__.py` 2211 to 2231) and takes the states it can no longer read as unset (1984 to 2028), but then asks the element for its value (`NVDAObjects/__init__.py` 1450 to 1458, from `NVDAObjects/behaviors.py` 177). That read fails with an error nothing catches (`NVDAObjects/UIA/__init__.py` 2358 to 2362 and 2370 to 2375) before `executeEvent` logs it (`eventHandler.py` 358 to 359), so NVDA says nothing of the dialog. By the code of both; no recording holds such a dialog.

**Approved** (Dickson, 2026-12-31): Verbatim goes on saying the dialog without the text that went.

A UI Automation control in the dialog whose control type cannot be read is left out by Verbatim, with any text in it, and the dialog is said with its other texts. NVDA fails as it makes the object of such a control (`NVDAObjects/UIA/__init__.py` 1222). It then goes through the children one by one and fails at the same control again, which nothing catches (2220 to 2232 and 2185 to 2196, `NVDAObjects/__init__.py` 734 to 747), so it says nothing of the dialog. By the code of both; no recording holds such a dialog.

| Case | NVDA | Verbatim |
|---|---|---|
| A dialog named Save holds the text "Save the file?" and a group whose type cannot be read, with the text "Name" in it | nothing | "Save dialog Save the file?" |

**Pending** (Claude, 2027-01-02): Dickson rules; recommended, since the rest of the dialog's text is worth hearing.

### A value that is not a finite number

NVDA rounds a UI Automation control's range value with Python's `round` (`NVDAObjects/UIA/__init__.py` 2370 to 2375, and for a progress bar 2939 to 2950), which raises for infinity or not a number. `getObjectPropertiesSpeech` catches only `NotImplementedError` (`speech/speech.py` 745 to 750), so `executeEvent` logs the exception and drops the rest of the event (`eventHandler.py` 358 to 359). On a focus, NVDA has said the containers entered by then (417 to 419) and says nothing of the control.

Verbatim's reader answers such a value as one it could not read, and the rest of the control is said.

| Case | NVDA | Verbatim |
|---|---|---|
| Focus on a slider named Volume whose value is not a number | nothing | "Volume slider" |
| The focused slider's value changes to one that is not a number | nothing | nothing |

**Approved** (Dickson, 2026-12-17).

### A value or a shortcut whose read fails

NVDA catches no failure of a UI Automation control's value, of the range a progress bar's percentage is made of, or of its access and accelerator keys (`NVDAObjects/UIA/__init__.py` 1934 to 1949, 2358 to 2375 and 2939 to 2952), so a focus on the control says nothing of it, as for a value that is not a finite number. Verbatim says the rest of the control.

| Case | NVDA | Verbatim |
|---|---|---|
| Focus on a slider named Volume whose value cannot be read | nothing | "Volume slider" |
| The focused slider's value, "50", changes to one that cannot be read, then to "50" | nothing | nothing |

**Approved** (Dickson, 2026-12-25), as for a value that is not a finite number. NVDA's side is read in its source and not heard.

### A count of selected items that fails

Both readers leave "selected" out of a focus that is the only item selected in its container. Where the container cannot be had, both say the focus with "selected". Where the container is there and the count of what is selected in it fails, NVDA catches nothing (`NVDAObjects/UIA/__init__.py` 1718 to 1722 and 1727 to 1746; `speech/speech.py` 797 to 816), so it says nothing of the focus. Verbatim says it with "selected".

| Case | NVDA | Verbatim |
|---|---|---|
| Focus on the selected tab General, whose count of selected tabs cannot be read | nothing | "General tab selected" |

**Pending** (Claude, 2027-01-02): Dickson rules; recommended as for "A value or a shortcut whose read fails". NVDA's side is read in its source and not heard.

### A focus whose type cannot be read after its event told it

NVDA keeps the control type that came with the focus event (`NVDAObjects/UIA/__init__.py` 1898 to 1902) and reads each state by itself (`_get_states` there), so it says the role and the states though the type can no longer be read. Verbatim reads the type again with the rest, and uses the one that the event told where that read fails. But the states of a control that has a toggle state, or that can be selected, are made by the type, so they fail with it. The role alone would then say a checked check box as "not checked", so such a control is said without its role and states. In both cases its value, which is also read by the type, is left out.

| Case | NVDA | Verbatim |
|---|---|---|
| Focus on the checked check box Wrap, whose type and states fail | "Wrap check box checked" | "Wrap" |
| The same with no name | "check box checked" | "unknown" |
| Focus on the slider Volume at 50, whose type fails and whose states are read | "Volume slider 50" | "Volume slider" |

**Pending** (Claude, 2027-01-02): Dickson rules; recommended, since nothing false is said. Seen in no application; NVDA's side is read in its source and not heard.

### A container whose type cannot be read

NVDA makes no object of a UI Automation control whose control type cannot be read (`NVDAObjects/UIA/__init__.py` 1222). Where such a control is a new container of the focus, NVDA fails as it goes up from the focus (`NVDAObjects/UIA/__init__.py` 2154, `api.py` 145), which is caught only as the whole event is given up (`eventHandler.py` 358 to 359), so it says nothing of the focus either. Verbatim says the focus, and the container only where a rule of an extension has it announced: by its name and states, or as "unknown" before its states where it has neither a name nor a value.

| Case | NVDA | Verbatim |
|---|---|---|
| Focus on the button OK in a container whose type fails | nothing | "OK button" |
| The same, the container expanded, with no name and announced by a rule | nothing | "unknown expanded", then "OK button" |

**Pending** (Claude, 2027-01-02): Dickson rules; recommended, since the focus is worth hearing. Seen in no application; NVDA's side is read in its source and not heard.

### Entered containers

An entered dialog says its name, its role and its text in both ("Dialog text, which NVDA reads on entering a dialog" above). Three other containers differ:

- **An MSAA group box whose first control is a label.** NVDA takes the label's text as the box's description (`Groupbox`, `NVDAObjects/IAccessible/__init__.py` 2376 to 2398). Verbatim says the box without that text, and nothing for a box with no name.
- **A pane that fills a titled window.** NVDA says nothing for it, since its test needs the role "client" (`NVDAObjects/IAccessible/__init__.py` 2095 to 2106). Verbatim says its name, because its role map merges client and pane.
- **A static text around the focus, with no name.** NVDA can name it from the text drawn on the screen (`NVDAObjects/IAccessible/__init__.py` 2768 to 2776). Verbatim says nothing for it.

**Approved** (Dickson, 2026-12-30) until each matches NVDA: the group box in [events and objects](../roadmap/events-objects.md), the pane in [the focus phase](../roadmap/focus.md) and the static text in [the display model](../roadmap/display-model.md).

### The place and level of an MSAA item

NVDA says an MSAA item's place in its set and its level by the class it gives the item (`NVDAObjects/IAccessible/__init__.py` 2862 to 2886): a Win32 list view's item by its child id and `LVM_GETITEMCOUNT` (`NVDAObjects/IAccessible/sysListView32.py` 463 to 466), and a Win32 tree view's item by its `accValue` as its level and its siblings counted by `TVM_GETNEXTITEM` (`NVDAObjects/IAccessible/sysTreeView32.py` 189 to 214). So a desktop icon is "Recycle Bin 1 of 5", and a Win32 tree view's item says "level 2" first when its level changed. Verbatim reads the same, by the same classes and messages (`crates/deterministic/verbatim-reading/src/facts/place.rs`).

An IAccessible2 object's place and level are its group position, with its attribute `level` where that gives none, as NVDA's (`NVDAObjects/IAccessible/__init__.py` 1781 to 1802). NVDA gives no place to an object that answers `IAccessibleTableCell`. Verbatim does not ask for that, and gives none to an object whose role is a cell's, a row header's or a column header's (Claude, 2026-12-25), so a cell with another role in a page's markup could say a place that NVDA leaves out, where its browser gives it one.

Not ported, each a `TODO(port)` in the reader: the encoded descriptions of the Qt class and the app modules that set them; and the child id with its parent's child count, which NVDA uses only for classes that allow it and for `guessObjectPositionInformationWhenUnavailable`, off by default and not in Verbatim's settings file (`NVDAObjects/IAccessible/__init__.py` 1782 to 1816).

### The states a page's attributes tell

NVDA adds draggable, dragging, drop target and sorted to an IAccessible2 object's states by its attributes (`NVDAObjects/IAccessible/__init__.py` 1117 to 1135), and says "draggable" and "sorted ascending" on a focus.

Verbatim reads the attributes of a focus and its ancestors and makes no states of them yet (a `TODO(port)` in `crates/deterministic/verbatim-reading/src/facts/states.rs`), so it says neither.

**Approved** (Dickson, 2026-12-25).

### Keyboard shortcuts

NVDA spells each key of a shortcut it says, a single character as a character and a longer key as text, joining the keys and the shortcuts as it found them (`speech/shortcutKeys.py` 25 to 151): "Alt+n" is "Alt+" then the character "n". Verbatim splits it the same way, each one-character key a character segment, which speech says by its name in the character table and as itself otherwise.

### The name of the field in an Office dialog

In Office's old dialogs NVDA puts the field with the keyboard in the place of the dialog's item that reports the focus, with that item's name and shortcut (`NVDAObjects/IAccessible/msOffice.py` 67 to 85). It sets them on the field's object, so they stay whatever the field's window reports later. From Word 2010 on, the spelling field keeps its own name (`parentSDMCanOverrideName`, `NVDAObjects/IAccessible/winword.py:525`).

Verbatim does the same by the rule `office-dialog-field`, for the spelling field too, and with the place on the screen MSAA gives. The name and the shortcut are the focus's as it is read, and a later report of a new name reads the field's own.

What users hear: in Word's spelling window NVDA says the field's own name, and Verbatim the dialog's label for it. If a field's window reports a new name while it has the focus, NVDA says nothing, and Verbatim says that name. No such report has been seen, since Office is not installed where this was written. To match it, the committed focus would have to keep which of its properties were replaced, and every later read of it to leave those out. [The rules of extensions](../design/extension-rules.md), "A window inside a dialog", has the rest.

**Approved** (Dickson, 2026-12-30).

### A list inside an Office dialog whose focused item has the number of the dialog's own

When an item of Office's old dialogs reports the focus and the window inside is a list with a focused item, NVDA goes on to that item and refuses it, and the list's own event says it. It goes on only if the item's number in the list differs from the number of the event's child (`IAccessibleHandler/__init__.py` 743 to 760). That test is there for a list that reports its own items, and here it compares numbers of two different windows.

Verbatim refuses the focus whatever the numbers are.

What users hear: where the two numbers happen to be the same, NVDA says the list and then its item, and Verbatim the item alone. No such case has been seen, since Office is not installed where this was written.

**Pending** (Claude, 2026-12-30): Dickson rules when the rule is tried in an Office program ([Word and Outlook](../roadmap/office-word-outlook.md)).

### The focused cell of Microsoft Management Console's disk view

NVDA moves the focus from the table to its first selected cell (`appModules/mmc.py` 16 to 22, 60 to 62).

Verbatim: not built. The rule `graphical-table-to-its-selected-cell` will take a focused cell before a selected one.

What users hear: where the two differ, NVDA says the selected cell and Verbatim the focused one. No such case has been seen.

**Pending** (Claude, 2026-12-24): Dickson rules when the rule is tried ([third-party built-ins](../roadmap/third-party-builtins.md)).

### A web page's figure whose tag is written in mixed case

In Chromium, NVDA calls a grouping a figure by its tag, whatever the letters' case (`NVDAObjects/IAccessible/chromium.py:197`).

Verbatim: the rule `web-figure` compares the tag as the page's attributes give it, and takes "figure" and "FIGURE".

What users hear: for a tag such as "Figure", NVDA says "figure" as the focus enters it and Verbatim "grouping".

**Pending** (Claude, 2026-12-24): Dickson rules when the rule is tried in Chrome ([browse mode](../roadmap/browse.md)).
