# Focus events

Deliberate differences in how focus events are accepted, deduplicated and ordered, how slow and hung applications are met, and when speech is cut off.

### Duplicate focus suppression

NVDA has a duplicate test for each backend, the MSAA one by event address and the UIA one by `CompareElements` while the last focus queued still has the keyboard focus, read live; it compares with the one last focus queued from any backend and application ([Event handling](../nvda/events.md), [The UIA client](../nvda/uia.md)).

NVDA's UIA test reads its last queued focus's element and then the event's own. Verbatim's listener does not know which element Core queued last, so it reads, before the event's own, each element it keeps that could be that one, and Core uses the answer of the one it is. An element kept for another event than a focus, or whose own check answered that it has no keyboard focus, is not read, since Core takes no focus on it, so it is never the last queued focus. Once more than one was asked, Core tells the listener at once which it still holds, so a control told 30 times over has at most a few to ask. Each further read between the two gives a focus that has just left its element time to come back, and Core then takes the repeat for a new focus and says it again.

Verbatim judges both tests in Core, against the last queued focus, as NVDA does. The differences:

- File Explorer raises a second MSAA focus on some items, a menu item of a classic list view (`SysListView32`, the start menu's Places and frequently used programs) and an item of the desktop's list, when the focus moves to it (NVDA's #474) and when the desktop comes back from another application (#2988). NVDA's Explorer app module refuses a focus whose window, object and child ids equal the last queued focus's of the same class, whatever came between (`SysListView32EmittingDuplicateFocusEvents`, `appModules/explorer.py` 56 to 72, chosen at 265 to 272). Approved without such a rule: by the identity check below, the item said once where no key came between, and a focus at the same ids read after a key. After Delete on the desktop the list raises a focus at the deleted item's child id, where the next item now is (recording of 2026-11-18, 5 of 5 runs): NVDA says nothing, and Verbatim says the next item ("zz-verbatim-rec-c.txt 15 of 15"). **Approved**.
- The identity check ([how it works](../../books/dev/src/explanation/design/focus-in-core.md), "A list item focused twice"). A later MSAA focus is not spoken when, with no key and no failed try between, the object it reaches has the ids of the last queued focus, the committed one, and reads as it does (states, role, position and set size where the control gives them with no walk, name and value). NVDA's duplicate test never holds for a child id above 0, as child ids are positions (`NVDAObjects/IAccessible/__init__.py` 863 to 872). Verbatim's settings dialog shows it (`settings_dialog`): Apply focuses its list of pages, which raises its own focus and then its item's within a millisecond, and Core often drains them apart; and as the menu's item opens the dialog, the focus read 50 ms after the menu closed can meet the list's own. Without the check Verbatim said "General 1 of 2" twice. NVDA, hearing the same dialog, said the item once each time (14 of 14, 2026-12-28), as its source gives where one pump takes both focuses; where two do, it says the item twice. The check's limits: a different object at reused ids that reads the same, such as an identical item deleted and another added at once, is not spoken where NVDA speaks it; a stale candidate refused between a pair says the item twice; a click whose candidate is refused by its window alone, and which brings no other window to the front, leaves the check open, so the return to the list is not spoken. **Approved**.
- The identity check, for a focus that a rule hands on. Qt 5 tells of a focus on an item and 0.1 ms later of one on its list, which `qt-container-focus` hands on to the item; the first pump has often begun by then. Where the control that gets the focus is the committed focus by NVDA's own `==` (`NVDAObjects/IAccessible/__init__.py` 906 to 959: place, role and name, as Qt gives no identity) and reads as it does, with no key and no other focus between, it is not said again. NVDA says the item once where one pump takes both focuses, as heard in VLC 3's playlist, and by its source twice where two do. **Approved** (Dickson, 2026-12-30): saying the control once is the behaviour wanted, and saying it twice is a fault of NVDA's.
- A key between the two focuses that came after the first was raised but before Core queued it does not end the check. NVDA says the item twice; Verbatim says it once, after the key, since the first focus's speech is not cut by that key. Very rare: the key has to come within the drain. **Approved** (Dickson, 2026-12-28).
- A click on the taskbar or the desktop that brings no focus, then a click back on the item: NVDA says the item again, since it has no such check, and Verbatim says nothing. Neither hears the foreground of the taskbar or the desktop, whose events NVDA drops (`IAccessibleHandler/internalWinEventHandler.py` 164 to 173) and Verbatim's listener too, so nothing ends the check. By source: whether a click on an empty part of either brings a focus was not heard. **Approved** (Dickson, 2026-12-28).
- Another control's focus that waits with a newer focus on the item, as when Core was held by a slow program through both clicks, is skipped untried, as in NVDA, so it does not end the check: NVDA says the item again and Verbatim says nothing. **Approved** (Dickson, 2026-12-28).

### A focus told again while it is read

NVDA makes a focus the last one queued as it queues it (`nvda/source/eventHandler.py` 171 to 183) and nothing takes that back. So the same focus told again while the first is read is refused as a repeat (`nvda/source/IAccessibleHandler/__init__.py` 762 to 783; `nvda/source/UIAHandler/__init__.py` 902 to 922), but for an item of an MSAA list, which has a child id above 0 and which neither reader refuses so. The first is still handled once its calls answer, and is then said, unless an error that no one catches ends its event.

Verbatim refuses the second the same way, and reads the first. When the first then gives up, as when its program stops answering, Core forgets that it was told, so a third telling is read, but the second is gone. What users hear: nothing of that control until it is told again, where NVDA says it late.

**Approved** (Dickson, 2027-01-02) until [the recovery from hung programs](../roadmap/resilience.md#hung-and-flooding-applications), which asks for the program's focus once it answers and would say it, is built.

### A focus told while its window's foreground is read

NVDA judges a foreground once, against its last queued focus, before it builds the foreground's object, and then queues it (`processForegroundWinEvent`, `IAccessibleHandler/__init__.py` 816 to 895: the rules at 842 to 867, the object at 880 to 886, the queue at 894). A UI Automation focus inside that window that its other thread queues in between is not seen, so the foreground runs after it. When Escape closes Notepad's Open dialog in that order, NVDA says "a.txt - Notepad", then "Text editor document", cut, then "a.txt - Notepad" again. When the document's focus is then told again, as Notepad tells it, NVDA says "Text editor document" again, since its last queued focus is by then the foreground's object.

Verbatim: judges the foreground by the same rules again in the step that queues it, and drops it when the last queued focus is by then inside its window. It says "a.txt - Notepad", then "Text editor document", each once, the document's focus told again being a repeat. A foreground with no focus inside its window, or with one that arrives after it was queued, is said as NVDA says it ([Focus in Core](../../books/dev/src/explanation/design/focus-in-core.md), "The foreground"). **Approved** (Dickson, 2026-12-17).

What else a user can hear, since the dropped foreground says nothing:

- The focus that dropped the foreground is gone before its job reads it. NVDA says "a.txt - Notepad". Verbatim says nothing, and the window goes unsaid until another focus arrives. NVDA has the same silence only when the focus was queued before the foreground was judged. **Approved** (Dickson, 2026-12-17).
- That focus is read but its ancestors are not. NVDA says "a.txt - Notepad" after the focus. Verbatim says "Text editor document" without the title. **Approved** (Dickson, 2026-12-17).
- An older MSAA focus waited with the foreground, and it or an ancestor still answers that it is focused. NVDA skips it, since it queued the newer foreground. Verbatim tries it, as NVDA does after a foreground it drops, and says it after "Text editor document", which it cuts, or alone when the document is gone. A focus of the document told again after that is no repeat, and is said again. Each older focus tried costs at least one object read. **Approved** (Dickson, 2026-12-17).

### A window's own focus after a focus inside it

NVDA queues a UI Automation focus once it has built its object, so an MSAA focus on the window that arrives meanwhile is still compared with the window's foreground, repeats it, and is dropped (`processFocusNVDAEvent`, `IAccessibleHandler/__init__.py` 762 to 783, the repeat at 773 to 777). Had it come after the UI Automation focus was queued, it would be queued too, if the window still answered that it is focused. As Notepad opens, NVDA says "a.txt - Notepad", then "Text editor document".

Verbatim: makes the same tests, but queues the document's focus as it arrives, so the window's focus a few milliseconds later can be taken as new. In 2 of 20 openings of Notepad on 2026-12-17 it said "a.txt - Notepad", then "Text editor document", cut, then both again; NVDA did so in none of 20. On 2026-12-20 it did so in 1 of 20 openings. No rule refuses the window's focus, because such a rule would also silence a window that takes the focus when the control inside it is removed or disabled. **Approved** (Dickson, 2026-12-17).

### A focus told again on the object Core read itself

NVDA reads the object with the focus itself at startup, 50 ms after a menu's end that no focus followed, and 200 ms after a return to the user's desktop, and makes it the last queued focus. When that object is a UI Automation element and a focus is told on it, NVDA drops that focus if the last queued focus's element is the same and still has the keyboard focus (`UIAHandler/__init__.py` 902 to 922). So an "OK" button told as the focus during the read, found by it, and told once more after it is said twice. Told only after it, it is said once.

Verbatim: the listener, which checks focus events, holds no element of the object Core read, so nothing answers whether that one still has the keyboard focus. Core drops the focus told when it has the keyboard focus and the object's runtime id, and the object is by then committed with the same role and name. The names are compared because File Explorer gives a new item the runtime id of one it destroyed ([the experiment](../../experiments/file-explorer-reuses-a-destroyed-items-runtime-id/readme.md)); NVDA's read of the destroyed element fails, so it says the new one. In both cases above Verbatim says "OK button" as often as NVDA. What differs, **Approved** (Dickson, 2026-12-23):

- The focus is told after the object is read but before it is said, or after its name or role changed and before Core has read that change: Verbatim says it again, cutting the first, where NVDA says it once. A name Core has read since, as it does for each change told, is the one compared.
- A new element takes the runtime id, role and name of the object read, with no focus told in between: Verbatim says nothing, where NVDA says it.

### A focus on a page's document after an unnumbered object in it

An IAccessible2 object that NVDA reaches from another, as the object with the focus at startup or after a menu's end, was named by no event, so NVDA gives it its window's client object and its unique id as its event ids (`NVDAObjects/IAccessible/__init__.py` 829 to 838). When that unique id is 0, or could not be read and its child id is 0, those are the ids of the page's own document, and a focus event that then comes for the document is dropped as a repeat (`isDuplicateIAccessibleEvent`, 863 to 872).

Verbatim: gives such an object no identity (`crates/deterministic/verbatim-protocol/src/peer/identity.rs`), so the document's focus is spoken.

What users hear: the document's name and role, where NVDA says nothing. No browser has been seen to answer 0.

**Approved** (Dickson, 2026-12-25).

### A focus that a rule refuses and that repeats the last one

NVDA tests whether an MSAA focus repeats the last queued one before it asks the object whether to allow it (`processFocusNVDAEvent`, `IAccessibleHandler/__init__.py` 767 to 779). A repeat counts as handled, so the older focuses gathered with it are not tried (1061 to 1092).

Verbatim: a rule's `refuse` is judged first, as the event it refuses never happened ([the rules of extensions](../design/extension-rules.md), "When each rule is judged"), so the older focuses gathered with it are tried.

What users hear: nothing of the refused control in either. If another control's focus was gathered just before it, Verbatim says that control and NVDA says nothing. No program has been seen to send the two in that order.

**Approved** (Dickson, 2026-12-30).

### A focus that a rule lets repeat

NVDA asks the last queued focus whether the new one repeats it: `isDuplicateIAccessibleEvent` is the last object's (`IAccessibleHandler/__init__.py` 773 to 777), and so is `shouldAllowDuplicateUIAFocusEvent` (`UIAHandler/__init__.py` 902 to 910).

Verbatim: asks the `allow-repeat` rules of the new focus, once it is known to repeat the last one, so that no other focus is asked. Of one that a rule hands on (`redirect-focus`) it asks them of the control that reported it, as NVDA, which tests for a repeat before it hands the focus on, and of the control that gets it. The two differ only where one control at those ids matches the rule and the other does not. Of the rules shipped, only `date-picker-focus-is-never-a-repeat` can, since the others for MSAA name only the window and the ids, and a UI Automation repeat is the same element.

What users hear: in Outlook's date picker, if the focus goes from a day to a control with the same ids that is no table cell, NVDA says it and Verbatim says nothing. The other way round, Verbatim says the day and NVDA says nothing. By source: Outlook is not installed where this was written, and whether such a control is there was not seen.

**Approved** (Dickson, 2026-12-30).

### A focus that a rule gives to an ancestor

NVDA climbs four parents at most from Office's empty menu item to the menu that gets its focus (`NVDAObjects/UIA/__init__.py` 2910 to 2919).

Verbatim: `redirect-focus = "ancestor"` looks at every ancestor in the same program that is read with the focus, at most 99.

What users hear: in a menu more than four levels above such an item, Verbatim says the menu, and NVDA the empty item. By source: Office is not installed where this was written.

**Approved** (Dickson, 2026-12-25).

### The item that a Qt list gives its focus to

NVDA goes through the children in order and takes the first that is focused or selected, since Qt's own answer for the focused child was wrong (`NVDAObjects/IAccessible/qt.py` 13 to 34).

Verbatim: `active-child` asks the list which child has the focus, then which is selected, and takes an answer that is a child of the list and itself says that it is focused or selected. Only then does it go through the children, as NVDA does.

What users hear: in a list where several rows can be selected, with a selected row above the focused one, Verbatim says the focused row and NVDA the selected one above it. Where the list names no focused child that is right, and the focused row is above a selected one, Verbatim says the selected row and NVDA the focused one. Elsewhere both say the same row. By source: not heard yet.

**Approved** (Dickson, 2026-12-30).

### A focus read by NVDA itself that gives its focus away

NVDA hands on every `gainFocus` as it runs (`focusRedirect`, `eventHandler.py` 329 to 332). A focus it reads itself, at its start, after a menu and on the return from the secure desktop, it hands on twice: as it reads it (`objectWithFocus`, `NVDAObjects/__init__.py` 351 to 368), before its tests of it and as its last queued focus, and again as that `gainFocus` runs.

Verbatim: `redirect-focus` hands a focus on once however it was found. The tests of a focus, and the last queued focus, are of the control that reported it.

What users hear: if the focus is on a pane of Qt 4 that holds a list alone as the reader starts, NVDA says the list's item and Verbatim the list. By source: not heard yet.

**Pending** (Claude, 2026-12-30): Dickson rules on it by its own item of [the focus phase](../roadmap/focus.md).

### A document's focus as Acrobat's window comes to the front

NVDA lets in a focus on Acrobat's document unless the focus is already in that window and the document says that something inside it has the focus (`Document._get_shouldAllowIAccessibleFocusEvent`, `NVDAObjects/IAccessible/adobeAcrobat.py` 259 to 269). It takes the newest focus of each group of events that no other event divides, and tests them all before any becomes the current focus (`pumpAll`, `IAccessibleHandler/__init__.py`).

Verbatim: the rule `acrobat-document-before-its-field` makes the same test at the same moment. In the run recorded, a change of the window's title divided the field's focus from the document's, so both were let in, and the second cut the first after 11 ms. By NVDA's source the same events would do so there too; in its run Acrobat focused another field, and no document's focus was let in.

What users hear, one run each on 2026-12-30, with Alt+Tab to a form of one page in Acrobat Reader: NVDA said "Trial form - Adobe Acrobat Reader (64-bit)", then "document" with the file's path and "1 pages". Verbatim said the same title, "pane", the same document, "Your city edit xy", and then "document 1/1" with the path and "1 pages". Both then went on to a tip of Acrobat's. The word "pane" does not come from this rule.

**Approved**.

### While a focus is pending

NVDA runs its event queue inside a script with `flushQueue`, which takes the head of the queue `qsize() + 1` times (`queueHandler.py` 61 to 63), so one event that arrived meanwhile can run too.

Verbatim: a pump runs only the entries that were waiting when it began. An event that arrives while a command pumps the queue so runs after the command, where NVDA can run one such event within it.

**Approved**.

### A slow read the user has moved on from

NVDA's watchdog waits only half a second for a main thread stuck in a call when the evidence says the user has moved on, including when the active window is no longer the focus object's (`watchdog.py`, `_shouldRecoverAfterMinTimeout`, 206 to 232); the focus being read is then dropped ([Main loop and watchdog](../nvda/main-loop-and-watchdog.md)).

Verbatim: at a half-second check, Core asks Windows which window is in front and stops waiting for a read that has taken half a second if neither its own window nor the committed focus's is in use. By case:

- A read of a focus that is not committed yet is also dropped where its own window is not in use and a newer focus or foreground event, told of a window that is in use, waits already. Windows and then Escape: the search box's read can take 2 seconds in one call, and nothing of the window that the user is back in is said meanwhile. With this, the text box is said about 0.6 seconds after Escape where that read took 1.9. NVDA waits by its source, since the active window is still the focus object's. With nothing newer waiting, the focus is waited for, as its window may be about to come to the front. **Approved** (Dickson, 2026-12-30).
- What waits is not judged yet, so a focus can be lost: one that Verbatim accepts from a program whose window is not in front for over half a second, when an event of the program in use, in between, is one that Verbatim refuses. NVDA says that focus, since it waits. **Approved** (Dickson, 2026-12-30).
- A newer event that the running pump took together with the slow focus is not looked for, so that read is waited for whole, as in NVDA. A pump tries the newest first, so this needs an event of another kind between the two, such as a name change.
- A slow first read of the new window is not dropped, where NVDA cancels it. **Approved** (Dickson, 2026-12-30).
- With no window in front, as on the lock screen, nothing is dropped, where NVDA starts cancelling. **Approved** (Dickson, 2026-12-30).

### An application slow to answer

NVDA waits for a frozen core up to its watchdog's 10 seconds (`watchdog.py` 50) unless the user has moved on, leaves UIA's transaction timeout at UIA's default of 20 seconds, and reads the caret with no limit but its watchdog.

Verbatim waits for a slow application up to each request's due time, with no shorter limit of its own ([ADR 0003](../../books/dev/src/reference/adr/0003-readers-tell-core-asks.md), "A frozen window"). What users hear:

- A focus the listener has read whole, whose own element is not found by the focus read's due time, as one that only a slow classic walk finds, is said without its line, and its first caret key after the application answers says the line, where NVDA speaks the focus with its line when its read ends. A focus not read whole by then is lost. **Approved**.
- A focus of any other kind whose element was not found, such as a check box, is looked for again by the first key pressed in it that is no command, and by its being told again; then its changes are told, and what changed since it was said is said at once. One search is out at a time and nothing waits for it, so keys typed at a silent program delay no command and no focus elsewhere, as NVDA asks nothing for them. A change with no key before it stays unsaid, where NVDA says it. **Approved** (Dickson, 2026-12-30) until [the recovery from hung programs](../roadmap/resilience.md#hung-and-flooding-applications), which can look again once the program answers.
- A focus not read whole, told again by its program once it answers, is read as a new one, where NVDA has said it already, or lost it. **Approved** (Dickson, 2026-12-30).

### A slow application's calls are not cancelled

NVDA makes every application call on its one core thread. Its watchdog waits up to 10 seconds for that thread, or half a second once the foreground has moved on, and then cancels the thread's calls until it runs again (`watchdog.py` 47 to 50 and 151 to 232); its timer restarts as each queued item starts, so an item's slow calls are timed together (`queueHandler.py` 60 to 68, `flushQueue`).

Verbatim cancels no application call. A call waits in its application's outpost, up to 10 seconds a call and 11 seconds a task, and a task of several slow calls may run past that; a window found hung during a call is waited for, never abandoned for its hang (`crates/deterministic/verbatim-model/src/limits.rs`). Core's thread never waits on an application: it stops waiting for the request instead, at its due time, at a hung report or at the half-second check that finds the user has left ([ADR 0003](../../books/dev/src/reference/adr/0003-readers-tell-core-asks.md), "A frozen window"). Cancelling protects a single core thread, which Verbatim does not have. What users hear:

- An item whose calls take longer than NVDA's wait: NVDA cancels them and says nothing of it; Verbatim says nothing of it either, once Core stops waiting, and the call runs on in the outpost to its own limit.
- While a call is slow, requests outside Core's event queue, such as Verbatim's own dialogs and a terminal's output reads, are still answered, where NVDA's core thread runs nothing else until the call returns or is cancelled.

**Approved** (2026-12-19).

### A window that stops responding

NVDA's UIA handlers and its MSAA intake drop an event from a hung window as it arrives (`_shouldSkipEventForHungWindow`, `UIAHandler/utils.py` 438 to 455; `winEventToNVDAEvent`, `IAccessibleHandler/__init__.py` 570), and it plays no sound for a hung application ([Main loop and watchdog](../nvda/main-loop-and-watchdog.md)).

Verbatim stops waiting for a request whose window Windows reports hung, and says nothing for it, then or when the window answers again. An event a reader hears from a hung window is reported to Core, which does nothing with it.

- A UI Automation focus that the listener has read, whose program then stops answering before Core has its element, is said at once by its name and role, "Text editor document", without its line, and without the ancestors above an MSAA window that only the program could give; its caret keys and those that select go to the application unsaid until it answers. The first of either after that finds its element: a caret key then says what it says in NVDA, and a selecting key, which is not held, is silent, and the changes after it are told. NVDA waits for its reads and says the control with its line, or nothing when a read fails; its focus is the new control either way. NVDA's speech for it is not captured. **Approved**.

What users are to hear, decided and not built yet ([the resilience phase](../roadmap/resilience.md#hung-and-flooding-applications), the recovery set):

- A key, command or focus whose request is stopped or refused as hung plays the "not responding" sound while its application holds attention, where NVDA plays nothing. **Approved**. It plays once, for the first window of its application to join the recovery set, and a window joining while another of its application is there plays nothing. **Approved** (Dickson, 2026-12-30).
- A window whose events are dropped as hung is reported to Core, where NVDA says nothing. While the application holds attention, "not responding" plays once, and the window's focus is read when it answers. The incident was `theme_panel` on GitHub (run 44883440325): the Remove Theme confirmation's events arrived while Verbatim's own GUI thread was flagged hung, and NVDA's drops left 75 s of silence. NVDA's speech there: nothing. Verbatim's: "Application not responding", then "Remove Theme dialog Remove the theme Default copy? This cannot be undone." and "No button Alt+N" about half a second after the window answers. An application in front whose UI thread updates its focused progress bar 20 times during a 20 s loop says "Application not responding" once, at the first change, where NVDA is silent. **Approved**.

### An MSAA focus judged by its ancestors

NVDA refuses an MSAA focus that has neither the focused state itself nor an ancestor with it, looking up its parents with no limit (`shouldAllowIAccessibleFocusEvent`, `NVDAObjects/IAccessible/__init__.py` 874 to 892).

Verbatim: looks at most 99 parents up (`MOST_ANCESTORS`, `docs/design/security-model.md`, U2), so a focus whose only focused ancestor is further up is refused and not said, where NVDA says it. **Approved** (Dickson, 2026-12-16).

### Reads of the focus NVDA makes itself

NVDA reads the focus itself at the fake focus 50 ms after a menu or popup end that no valid focus followed, at the return from the secure desktop and at its start. When the window in front is the ghost Windows shows for a hung window, it makes a plain `Window` of it, says "hungwin (Not Responding)  window" with no sound, and object navigation from it reaches the desktop and the neighbouring top-level windows (`NVDAObjects/window/__init__.py` 255 to 267, 287 to 293).

Verbatim's focus listener reads the ghost, the desktop window and a hung window as NVDA's plain `Window`, calling into no application, so no sound plays; it keeps no watch of the hung window behind a ghost, as NVDA keeps none, so the application's answering again says nothing unless its own events speak (Capture 3, case 4). What users hear:

- A hung window in front with no ghost, as Windows leaves a program that called `DisableProcessWindowsGhosting`, is said as NVDA says it, at all three reads. At the start NVDA says "hungwin title window", and with the focus in a child window "hungwin title window", "middle pane window", "inner child window" (3 of 3 runs each, 2026-12-24); at the fake focus, with a context menu that closed while its application did not answer, "hungwin title window" (3 of 3 runs, 2026-12-24); and so does Verbatim. The return from the secure desktop is not captured: it follows from NVDA's source, where `_handleUserDesktop` and `_fakeFocus` read the focus by the same `objectWithFocus` as the start. The read Verbatim makes after its focus listener is replaced, which NVDA has none of, leaves a hung window unread ([ADR 0003](../../books/dev/src/reference/adr/0003-readers-tell-core-asks.md), "A frozen window").
- A hung window whose class NVDA knows as an edit field (`Edit`, the rich edits, AkelEdit, Scintilla) is an edit field in both, since NVDA adds those classes to a plain `Window` too (`findOverlayClasses`, `NVDAObjects/window/__init__.py` 123 to 143; `EditBase`, `NVDAObjects/window/edit.py` 1021 to 1034). With the focus in a hung Edit whose text is "some words" NVDA says "hungwin title window", "some words edit blank", and in a rich edit "hungwin title window", "edit multi line blank" (3 of 3 runs each, 2026-12-24); Verbatim says the same without "blank". NVDA asks the control for its caret's line by messages that Windows ends at once for a hung window (`SMTO_ABORTIFHUNG`, `nvdaHelper/local/nvdaHelperLocal.cpp` 61 to 101), and says the empty answer as an empty line, over a field that holds text; Verbatim asks a hung application nothing. **Approved** (Dickson, 2026-12-24).
- A hung window of any other class that holds its thread's blinking caret is an edit field to NVDA (`DisplayModelEditableText`, 149 to 157), which says "some words edit blank" (3 of 3 runs, 2026-12-24), and a window to Verbatim, "some words window": Windows' read of the caret's window is not among those Verbatim makes. **Approved** (Dickson, 2026-12-24).
- Once the application of such an edit field answers again, and before any focus event, a caret key in it is a caret command to NVDA, whose plain `Edit` has them (`NVDAObjects/window/edit.py` 1037), and says nothing in Verbatim, which gives a plain window no edit field's behaviours. NVDA's speech for it is not captured. **Approved** (Dickson, 2026-12-30) until [the focus phase](../roadmap/focus.md) matches NVDA, which is heard first.
- A window above the hung one whose own thread answers is read by NVDA through its API (`_get_parent`, 287 to 293), and by Verbatim plain, so a dialog there is said by its title and "window". NVDA's speech for it is not captured. **Approved** (Dickson, 2026-12-30).
- At the start, a window in front that goes while it is read is followed by one more read, unless a focus was told meanwhile, and the object it finds is said, where NVDA reads once and says nothing until the next focus event (`_setInitialFocus`, `core.py` 422 to 435). The same read follows where the window stays and only the object with the focus in it has gone, since the reader's answer is the same for both, and is at most one more a start. **Approved** (Dickson, 2026-12-24).
- At the start, NVDA waits for its UI Automation handlers for two seconds at most, then hears windows and reads the focus (`UIAHandler/__init__.py` 467, `core.py` 896 and 904). Verbatim waits until its registration is made ([why](../../books/dev/src/explanation/design/focus-in-core.md), "The startup focus"): under 80 ms, but about 6 seconds with a program in front that does not answer. A listener that has not registered 11 seconds after it came up is replaced, and windows are heard once the next one has its hooks. That can be up to 23 seconds later still, since the old one is given that long to end while a call of its registration does not return. What users hear: with such a program in front as the reader starts, no window or control before then, also of a program that they switch to, and no "Secure Desktop". By source: not heard yet. **Approved** (Dickson, 2026-12-30).
- A move to the plain window's parent or siblings meets the edge, "No containing object", "No next" or "No previous", where NVDA reaches the desktop and the neighbouring top-level windows, which Core does not read. **Approved**.
- A ghost that comes to the front, apart from the three reads above, plays the "not responding" sound once, where NVDA plays no sound. **Approved** (Dickson, 2026-12-24). Not built yet, with the recovery set ("not responding" above).

### The fake focus and the caret redirect

NVDA, 50 ms after a menu, popup or task switcher end that no valid focus followed, reads the object with the focus and says it when it has changed (`IAccessibleHandler/__init__.py` 976 to 1006). It sends an MSAA caret's location change or show to its last queued focus as a caret event, and drops it when that focus is a UI Automation Word document or an IAccessible2 object (634 to 667).

Verbatim does the same, with these differences:

- An MSAA caret event is dropped for a focus read by IAccessible2, as NVDA does (655 to 660), and also, where NVDA takes it, for a focus read by UI Automation whose nearest window's own object is an IAccessible2 one. The first such event after a focus asks that window. So a control read by UI Automation takes the event as in NVDA when its window's object is none, as Visual Studio's text needs (#13098), and a page in Edge, which NVDA reads by IAccessible2 unless it is set otherwise, takes none. A browser moves the MSAA caret as it draws it, up to 60 ms before the text it gives a reader has the new caret, so a caret key whose wait took the event said the line before, in 7 of 80 keys (`an_msaa_caret_event_leaves_an_ia2_controls_wait_to_its_own_events`). What the key says is what NVDA says by default. **Approved** (Dickson, 2026-12-30).
- A caret event sent to a focus that Core then refuses, because its object could not be read at its turn, is dropped while another control is the committed focus. NVDA makes every queued focus its focus object (`setFocusObject`, `api.py` 80), so it runs the event on that one. Nothing is heard today. Once caret events are spoken, NVDA could say a selection change in a control whose focus Verbatim did not say, and Verbatim says nothing. The control could not be read, and the event must not run on another. **Approved** (Dickson, 2026-12-25).
- A caret event sent to a focus, when an event handler has since executed a focus on the same control at once, runs. NVDA drops it, and every later one until another focus is queued, as its focus object is then another object for that control (`event_caret`, `NVDAObjects/__init__.py` 1424 to 1429). Nothing is heard today. Once caret events are spoken, Verbatim says a selection change in the control the user is in, where NVDA is silent. The event is about the control with the focus. **Approved** (Dickson, 2026-12-25).

### The secure desktop

NVDA, at a switch away from the user's desktop, cancels speech and says "Secure Desktop" at priority `NOW` (`winAPI/secureDesktop.py` 35 to 70); at a switch back it reads the focus 200 ms later, once for each switch (`IAccessibleHandler/__init__.py` 796, 809 to 812).

Verbatim:

- "Secure Desktop" is said after the cut at normal priority, since its speech has no priorities yet; nothing is queued ahead of it at that point, so it is heard at once. **Approved**.
- Two switches back within 200 ms read and say the focus once, 200 ms after the second, where NVDA says it twice. **Approved**.

### A focus whose element is gone before its read

NVDA waits for every call of a focus's read, and loses the name of File Explorer's placeholder element when a main-loop pass comes between the event and its handling.

Verbatim:

- A walk step that times out, in an application Windows does not report hung, ends the walk, and the focus is said with the ancestors below it. Where Core's due time for a focus read passes first (`HANDLING_DEADLINE`, which every request of the focus's job shares), the focus is lost ([ADR 0001](../../books/dev/src/reference/adr/0001-focus.md), "When an application's call fails"). **Approved**.
- File Explorer's placeholder element, which can answer its properties after it has left the tree, is spoken without its list and always with its name. No capture of NVDA exists for this case. **Approved** (Dickson, 2026-12-30), since the real item's focus follows.

### A focus whose outpost ended before its turn

NVDA reads every object in its own process, so a focus its pump queued is always spoken when its turn comes: closing a dialog, NVDA says "Untitled - Notepad" then "Text editor document".

Verbatim: a drawn focus joins as the last queued focus when its candidate's read answers, and reads its ancestry at its job's turn from the outpost of the object's program. If that outpost ends, by a crash, between the two reads, the turn's read answers that the reader ended and nothing is said. The same control told again is normally said, but a later foreground of the same window is refused as a focus within it (`drops_foreground`, `crates/deterministic/verbatim-core/src/machinery/focus/last_queued_focus.rs`), so the focus is said only when the application tells one again or the user moves it.

**Approved** (Dickson, 2026-12-30) until [the recovery from hung programs](../roadmap/resilience.md#hung-and-flooding-applications) reads the focus again once the new reader is up.

### When speech is cut off, and cancellation of expired focus speech

NVDA drops speech for a focus no longer current on each focus change (`FocusLossCancellableSpeechCommand`), testing the object of every utterance still waiting, and keeps speech for a menu item when the focus has moved to a popup menu above it (NVDA issues 12624 and 14550, MSAA only); Shift alone pauses and resumes speech ([Speech](../nvda/speech.md), "Expired focus speech"; [Keyboard input](../nvda/input.md), "What a key press does to speech").

Verbatim:

- NVDA's `cancelExpiredFocusSpeech` (`nvda/source/config/configSpec.py` 371) is `drop_stale_focus_speech` in the settings file, on by default. Off, neither drops the announcement of a focus that has been left, and both say one made after the focus left it (`nvda/source/eventHandler.py` 296 to 309); a key, or a change of window, still stops it. No difference.
- Stale focus speech is dropped at each focus commit, where NVDA judges a waiting focus utterance when its turn to speak comes (`nvda/source/speech/manager.py` 496 to 510). So when the focus moves to A, then B, then back to A before A's first announcement plays, NVDA finds that announcement valid again and speaks it, while Verbatim has already dropped it at B's commit and gives the return to A its own fresh announcement. Matching NVDA would need the speech reducer to ask Core at each utterance's turn, a new kind of message and a round trip on the speech path. **Approved**.
- Whether an utterance's control is an item of the popup menu focused is judged at each focus commit for every focus utterance not yet ended, and at the `Say` for one about a control the focus has left. NVDA walks up from the item's object as it judges (`nvda/source/eventHandler.py` 281 to 293), by the parents kept as the item was focused and by calls above those; Verbatim goes only by what the item's own focus found above it, so it makes no call. An utterance about a control the focus left before it is said, which NVDA drops as its turn comes, is not handed to speech at all. No difference in what is heard is known.
- Speech about a control that nothing tells from another is kept while the control is the focus, an ancestor of it or the foreground object, also once its focus was told again and not said, as NVDA first asks whether it is the same object (`nvda/source/eventHandler.py` 208 to 242). No difference.
- Only in a race: a second Shift pressed before NVDA's main thread has applied the first pause pauses again, so speech stays paused, where Verbatim always resumes. **Approved** (Dickson, 2026-12-30).
- Shift pressed after a key has cut speech and before the next words begin does nothing in either, and they are said. NVDA still counts speech as paused (`nvda/source/speech/speech.py` 239), so new speech ends those words first (1159 to 1160). Nor does a Shift pause them once they have begun: it asks for a resume (`nvda/source/keyboardHandler.py` 737), which fails on a stream that runs (`AUDCLNT_E_NOT_STOPPED`, `nvda/nvdaHelper/local/wasapi.cpp` 661 to 670), before NVDA counts speech as no longer paused. In Verbatim the next Shift pauses them, and new speech follows them. **Approved** (Dickson, 2026-12-29). With no key pressed, NVDA's Shift does nothing before the next words also once ten seconds or more have passed with nothing played (`nvda/source/nvwave.py` 194 and 484 to 512), where Verbatim's holds them. **Approved** (Dickson, 2026-12-29).

### The value of a Windows Forms combo box as the user arrows through it

While the focus is a Windows Forms combo box, NVDA asks for the selection events of its list's window and says each new value (`NVDAObjects/UIA/__init__.py` 2734 to 2784; `eventHandler.py` 481 to 599).

Verbatim refuses that event, since its acceptance is given an empty list of requested events (`crates/deterministic/verbatim-core/src/machinery/commands_and_events/event_judging.rs`), and says nothing of the new value.

**Approved** (Dickson, 2026-12-30) until [events and objects](../roadmap/events-objects.md) matches NVDA.

### A list item an Office dialog reports without the keyboard, in Outlook

NVDA takes any focus on a list, tree or their items in Outlook without asking whether it is focused (`appModules/outlook.py` 203 to 209).

Verbatim: the rule `lists-are-trusted` does the same, but `sdm-focus-elsewhere` refuses first an item of Office's older dialogs whose window does not have the keyboard, and a refusal beats trust.

What users hear: NVDA says the item, though the keyboard is elsewhere; Verbatim says nothing for it.

**Pending** (Claude, 2026-12-24): Dickson rules when the rules are tried in Outlook ([Word and Outlook](../roadmap/office-word-outlook.md)).
