# Changes and selection

Deliberate differences in what is spoken when something changes on or near the focus.

### State changes after the focus has left

NVDA has one queue, so a UI Automation change and a focus are handled in the order the application raised them.

Verbatim: a change comes from the outpost following the element and a focus from the focus listener, two processes with no order between them, so the change can reach Core before a focus raised before it. Two orders across the two pipes cannot be matched without NVDA's single queue.

What users hear:

- An application drops a focused UI Automation button's keyboard focus before raising a change that comes first: NVDA says "unavailable", "OK, button"; Verbatim says "OK button".
- A change raised just after a new focus, whose tell reaches Core before that focus is committed, is spoken by Verbatim as the old focus's or an ancestor's, where NVDA, given it after its focus moved, is silent.

**Approved** (Dickson, 2026-12-28).

### A queued state change whose object left the focus's ancestry and came back

NVDA: an event queued with `queueEvent` holds the object it was queued on. Its state change is spoken only while that very object is the focus or a focus ancestor (`event_stateChange`, `NVDAObjects/__init__.py` 1341 to 1356). When the object left the ancestry and came back before the event's turn, `setFocusObject` holds a new object for it (`api.py` 104 to 140), so NVDA says nothing.

Verbatim (the rewrite's Core): the event finds its object again by identity in the ancestry held at its turn, so its changed states are spoken. NVDA's silence comes from which Python object it holds, not from a rule about what the user should hear, and the state spoken is read at that moment and is true. Each ancestor has a number that tells one stay in the ancestry from the next (`ControlNumber`), so matching NVDA would compare that number alone.

No feature can cause it yet: it needs one that queues a state change of the focus or an ancestor, and two focus changes that run before it. A user would then hear "expanded" of a group they left and came back to, where NVDA is silent.

**Approved** (Dickson, 2026-12-25).

### A state change of event ids that two ancestors have

NVDA: each MSAA object made takes its event ids in `liveNVDAObjectTable` (`NVDAObjects/IAccessible/__init__.py` 861), and the walk up from the focus makes the outermost ancestor last (`api.py` 109 to 147). So a change told of the ids is the outermost's.

Verbatim: the same. The ancestors enter Core's table of controls in that order, and the newest made with the ids is meant. No difference.

### A state change of an ancestor that the focus went back into

NVDA: where the window in front cannot be read, the outermost ancestor is the foreground object (`eventHandler.py` 404 to 408). The ancestry always reaches the desktop, so a later focus inside that ancestor meets it there, and the walk makes a second object of it that takes its event ids and is no ancestor (`api.py` 109 to 139, `NVDAObjects/IAccessible/__init__.py` 861). From then on its state changes are silent.

Verbatim: the same, also where the focus between the two had its walk cut at a process boundary below that ancestor, so that Core's ancestry did not hold it. No difference.

### Selection in a list the focus controls

NVDA speaks the first suggestion, which the Settings app selects itself as its list opens, with the name its event's element carried, which Settings has not set yet: "list item 1 of 22".

Verbatim: speaks it with the name read when the selection is handled, "Sound settings 1 of 22", since NVDA's words tell the user nothing. The name comes from the listener's fresh read of the item's ancestors, so it costs no call.

**Approved**.

### Suggestions opening before their notification

NVDA, captured on the Settings app's search box, says the "Suggestions available" notification before it plays the first suggestions-opened sound.

Verbatim: plays the sound first. The notification reaches Core from the focus listener, after its check walks to the window, about 70 ms after it was raised; the ControllerFor change comes from the outpost at once, and tells from two processes have no order between them (ADR 0003's limit on the order between the listener's and an outpost's events).

What users hear: the sound, the notification cut off by the first suggestion, the second sound, then the suggestion.

**Approved**.

### Two quick arrows on a collapsed combo box

NVDA reads the combo box's current selection when it handles each selection event (`ComboBoxWithoutValuePattern._get_value`, `NVDAObjects/UIA/__init__.py` 2762 to 2767).

Verbatim: the value is the event's own item, so that each item the user passed is said, as each arrow's answer.

What users hear: two quick arrows select A and then B before A's event is handled. NVDA says "B", "B"; Verbatim says "A", "B".

**Approved** (Dickson, 2026-12-28).

### A focused progress bar

NVDA beeps higher as a progress bar fills, by default, and says its percentage only when the user chose words (`ProgressBar.event_valueChange`, `NVDAObjects/behaviors.py` 43 to 86).

Verbatim (the rewrite's Core): neither beeps nor says a percentage, since tones and the setting are not built ([focus](../roadmap/focus.md)). A value that is no number is said, as NVDA says it.

What users hear: a focused progress bar fills in silence.

**Approved** (Dickson, 2026-12-28) until [the focus phase](../roadmap/focus.md) matches NVDA.

### A program that stops answering as a control changes

NVDA reads the control when it handles the change, and waits for a program that answers late, up to its watchdog's limit. It then says "checked".

Verbatim (the rewrite's Core): the read of the change, through MSAA or UI Automation, is given up as any request to a hung window is, and nothing is said or remembered. The next change is compared with what was last said.

What users hear: a program hangs as a check box is ticked, then answers. NVDA says "checked", and "not checked" when it is cleared; Verbatim says nothing of either, since the box then has the states last said.

To be fixed by the item "Hung applications, floods and recovery as the old product had them" of [the resilience phase](../roadmap/resilience.md#the-old-products-features), which reads the control again when the program answers.

**Approved** (Dickson, 2026-12-28) until that item is built.

### A selection change told again after another change

The selection of the focused UI Automation text field changes, then its name, then its selection again, all before the first change is handled.

- NVDA: its UI Automation rate limiter, when it merges the two selection changes, leaves them in the first one's place (`nvdaHelper/local/UIAEventLimiter/rateLimitedEventHandler.cpp` 46 to 51), so the selection is said and then the name.
- Verbatim (the rewrite's Core): merges them into the later place, so the name is said and then the selection.

What users hear: the same words in the other order. Found by reading the code; not heard in an application.

To be matched by its item in [the text phase](../roadmap/text.md).

**Approved** (Dickson, 2026-12-28) until that item is built.

### Typing in a classic text field Verbatim cannot read yet

NVDA says the new value of a field with the edit role, in a window class it does not know, that has neither IAccessible2 text nor a system caret (`IAccessible.event_valueChange`, `NVDAObjects/IAccessible/__init__.py` 2019 to 2023).

Verbatim (the rewrite's Core): says nothing of the value of any MSAA field with the edit role, since the caret is what tells NVDA such a field from one it reads as text, and that test is not ported. Saying it would say the whole text at each key in the fields that do have a caret.

What users hear: typing "hel" in such a field, NVDA says "h", "he", "hel"; Verbatim says nothing of the value.

**Approved** (Dickson, 2026-12-28) until [the text phase](../roadmap/text.md) matches NVDA.

### A state change of a focused UI Automation control whose type cannot be read

NVDA reads the focus's states by the role it already holds, so a control whose control type fails to be read as its state changes still has the new state said.

- NVDA: reads each state alone, a failed one left out, and the role once (`NVDAObjects/UIA/__init__.py`, `_get_states`).
- Verbatim: reads the role with the states, and keeps the role it held when that cannot be read. But the reader turns the states of a control that has a toggle state or can be selected by its control type, so it answers none when that read fails: nothing is said, and what was said before is kept. The next change is read again. A control type that changed is used as it is now, where NVDA keeps the first.

Seen in no application; found by reading the code.

**Approved** (Dickson, 2026-12-26).

### The address bar in Edge

Both readers read it through UI Automation. What each says of it (`address_bar`), with the profile's suggestions off, so that the list which Edge opens under the bar holds the search for what was typed and nothing else:

- Alt+D. NVDA: the window's title with "region", "App bar navigation landmark", then "Address and search bar search landmark collapsed" with the placeholder, the shortcut and the selected address, since an element of Edge's has the role its ARIA role names, which is the window's region (`NVDAObjects/UIA/web.py` 358), and one that is a landmark says so in place of its role (`web.py` 420, `NVDAObjects/__init__.py` 502). Verbatim: "App bar tool bar", then "Address and search bar edit collapsed" with the same rest.
- "z" typed over the address, as the list opens. NVDA: "z", "z unselected" and "expanded" are cut off by the list's selected row, "z, Bing search 1 of 1" (`event_selection`, `NVDAObjects/__init__.py` 1314), with the sound of suggestions opening. Verbatim: "z unselected" and "expanded" to their end, with neither the row, the sound nor the letter ([input](input.md), "Typed-character echo").
- Backspace over the "q" typed next. NVDA: "q". Verbatim: nothing. Edge then refuses to compare the selection held with the one now: NVDA logs an error, whose sound a test version of NVDA plays, and Verbatim takes the two for no selection of one text, which is silent.
- Escape. NVDA: the sound of suggestions closing, then "collapsed" (`InputFieldWithSuggestions`, `NVDAObjects/behaviors.py` 205). Verbatim: "collapsed".

**Approved** (Dickson, 2027-01-01): temporary, until `UIAWeb`, which has these roles ([browse mode](../roadmap/browse.md)), `NVDAObject.event_selection` and `InputFieldWithSuggestions` ([the focus phase](../roadmap/focus.md)) and `EditableText.caret_backspaceCharacter` ([text](../roadmap/text.md)) are built.
