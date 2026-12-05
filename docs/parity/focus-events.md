# Focus events

Deliberate differences in how focus events are accepted, deduplicated and ordered, how slow and hung applications are met, and when speech is cut off.

### Duplicate focus suppression

NVDA has a duplicate test for each backend, the MSAA one by event address and the UIA one by `CompareElements` while the last focus queued still has the keyboard focus, read live; it compares with the one last focus queued from any backend and application ([Event handling](../nvda/events.md), [The UIA client](../nvda/uia.md)).

Verbatim judges both tests in Core, against the readers' last focus, with three differences:

- File Explorer raises a second MSAA focus on some items, a menu item of a classic list view (`SysListView32`, the start menu's Places and frequently used programs) and an item of the desktop's list, when the focus moves to it (NVDA's #474) and when the desktop comes back from another application (#2988). NVDA's Explorer app module refuses a focus whose window, object and child ids equal the last queued focus's of the same class, whatever came between (`SysListView32EmittingDuplicateFocusEvents`, `appModules/explorer.py` 56 to 72, chosen at 265 to 272). Verbatim has no such rule: it says the second focus on the same item once, with no key between, and reads a focus at the same ids after a key. After Delete on the desktop the list raises a focus at the deleted item's child id, where the next item now is (recording of 2026-11-18, 5 of 5 runs): NVDA says nothing, and Verbatim says the next item ("zz-verbatim-rec-c.txt 15 of 15"). **Approved** (Dickson, 2026-11-18: "I do want it to read").
- The return to a focus after the user went to another top-level window and back is always spoken, with the window's title, as the same switch is when the other application's focus was taken. NVDA is silent there: its last queued focus is still the one returned to, so the foreground event is a descendant of it and the UIA focus a duplicate. The same holds after a splash or tray window that takes the foreground and reports no focus. **Approved** (Dickson, 2026-11-02).
- The identity check: a later MSAA focus is not spoken when, with no key between, the object it reaches has the ids of the readers' last focus and reads as it does (states, role, position and set size where the control gives them with no walk, name and value). NVDA's duplicate test never holds for a child id above 0, as child ids are positions (`NVDAObjects/IAccessible/__init__.py` 863 to 872). Verbatim's settings dialog raises its list's own focus twice after the menu check read its item, and mockapp's list raises its own focus then its item's on a mouse return; NVDA says the item two or three times there, Verbatim once. Its limits: a different object at reused ids that reads the same, such as an identical item deleted and another added at once, and a tree view item's twin, whose position is not compared, are not spoken where NVDA speaks them; a stale candidate refused between a pair says the item twice; a click whose candidate is refused with no read keeps the fence, so the return to the list is not spoken. **Approved** (Dickson, 2026-11-18).

### While a focus is pending

NVDA runs its event queue inside a script with `flushQueue`, which takes the head of the queue `qsize() + 1` times (`queueHandler.py` 61 to 63), so one event that arrived meanwhile can run too.

Verbatim, in the rewrite's Core: a pump runs only the entries that were waiting when it began. An event that arrives while a command pumps the queue so runs after the command, where NVDA can run one such event within it.

**Approved** (Dickson, 2026-12-04).

### A slow read the user has moved on from

NVDA's watchdog waits only half a second for a main thread stuck in a call when the evidence says the user has moved on, including when the active window is no longer the focus object's (`watchdog.py`, `_shouldRecoverAfterMinTimeout`, 206 to 232); the focus being read is then dropped ([Main loop and watchdog](../nvda/main-loop-and-watchdog.md)).

Verbatim, in the rewrite's Core: at a half-second check, Core asks Windows which window is in front and stops waiting for a read that has taken half a second if neither its own window nor the committed focus's is in use (Dickson, 2026-12-04). By case:

- A slow first read of the new window is not dropped, where NVDA cancels it. **Pending**: built with no recorded decision.
- With no window in front, as on the lock screen, nothing is dropped, where NVDA starts cancelling. **Pending**: built with no recorded decision.

Verbatim, in today's Core (`verbatim-core`): a read is stopped as soon as a foreground report names a window that does not hold the read's window, with no half-second wait, and a read for an event accepted without the foreground, such as a notification or a toast, is exempt and runs on. **Pending**: built with no recorded decision.

### An application slow to answer

NVDA waits for a frozen core up to its watchdog's 10 seconds (`watchdog.py` 50) unless the user has moved on, leaves UIA's transaction timeout at UIA's default of 20 seconds, and reads the caret with no limit but its watchdog.

Verbatim waits for a slow application up to each request's due time, with no shorter limit of its own ([How focus works](../../books/dev/src/explanation/design/focus.md), "Slow and hung applications"). What users hear:

- A text focus whose element only a slow classic walk finds waits for it, and is lost if its read passes the focus read's due time, where NVDA speaks it when the read ends. **Approved** (Dickson, 2026-11-06).
- A shell items walk, as the taskbar list makes, that could not read every button fails whole, where NVDA's walk gives what it read. **Pending** (Claude, 2026-11-08).

### A window that stops responding

NVDA's UIA handlers and its MSAA intake drop an event from a hung window as it arrives (`_shouldSkipEventForHungWindow`, `UIAHandler/utils.py` 438 to 455; `winEventToNVDAEvent`, `IAccessibleHandler/__init__.py` 570), and it plays no sound for a hung application ([Main loop and watchdog](../nvda/main-loop-and-watchdog.md)).

Verbatim stops waiting for a request whose window Windows reports hung, and watches the window until it answers ([ADR 0003](../../books/dev/src/reference/adr/0003-readers-tell-core-asks.md), "A frozen window"). What users hear:

- A key, command or focus whose request is stopped or refused as hung plays the "not responding" sound while its application holds attention, where NVDA plays nothing. **Approved** (Dickson, 2026-11-04). It plays once, for the first window of its application to join the recovery set, and a window joining while another of its application is there plays nothing. **Pending** (Claude, 2026-11-21).
- A window whose events are dropped as hung is reported to Core, where NVDA says nothing. While the application holds attention, "not responding" plays once, and the window's focus is read when it answers. The incident was `theme_panel` on GitHub (run 44883440325): the Remove Theme confirmation's events arrived while Verbatim's own GUI thread was flagged hung, and NVDA's drops left 75 s of silence. NVDA's speech there: nothing. Verbatim's: "not responding", then "Remove Theme dialog Remove the theme Default copy? This cannot be undone." and "No button Alt+N" about half a second after the window answers. An application in front whose UI thread updates its focused progress bar 20 times during a 20 s loop says "not responding" once, at the first change, where NVDA is silent. **Approved** (Dickson, 2026-11-21).

### Reads of the focus NVDA makes itself

NVDA reads the focus itself at the fake focus 50 ms after a menu or popup end that no valid focus followed, at the return from the secure desktop and at its start. When the window in front is the ghost Windows shows for a hung window, it makes a plain `Window` of it, says "hungwin (Not Responding)  window" with no sound, and object navigation from it reaches the desktop and the neighbouring top-level windows (`NVDAObjects/window/__init__.py` 255 to 267, 287 to 293).

Verbatim commits the ghost as NVDA does ([ADR 0003](../../books/dev/src/reference/adr/0003-readers-tell-core-asks.md), "A frozen window"). What users hear:

- A move to the plain window's parent or siblings meets the edge, "No containing object", "No next" or "No previous", where NVDA reaches the desktop and the neighbouring top-level windows, which Core does not read. **Approved** (Dickson, 2026-11-19).
- The task switcher's end over a ghost plays the sound, where NVDA is silent, and the application's answering again then says its window, where NVDA says nothing (Capture 3, case 4). **Pending**: built with no recorded decision.

### The foreground window in the focus's line

NVDA takes a foreground event on a window with no focus pending inside it as a focus on that window's object (`IAccessibleHandler/internalWinEventHandler.py` 36, `IAccessibleHandler/__init__.py` 816 to 894), so the focus inside that follows meets it in its line, and `focusEntered` runs only for the objects below it (`eventHandler.py` 402 to 419). Bringing Notepad to the front, NVDA says "{run}.txt - Notepad", then "Text editor document alpha beta" (`switching_windows`, step 3).

Verbatim has no foreground record yet, so the focus's walk meets nothing above the text box: its line enters Notepad's window object and Notepad's client, both titled "{run}.txt - Notepad" (`switching_windows_commits_each_focus_and_enters_what_it_did_not_meet`). Focus speech is not yet ported, so nothing is said for either; once it is, the title would be said for each entry NVDA does not enter. **Pending** (Claude, 2026-12-06): matching needs the foreground record, new state, not a straight port.

### A focus whose element is gone before its read

NVDA waits for every call of a focus's read, and loses the name of File Explorer's placeholder element when a main-loop pass comes between the event and its handling.

Verbatim:

- A walk step that times out, in an application Windows does not report hung, and whose continuation from the parent window times out again, passes Core's due time for a focus read (`FOCUS_READ_DEADLINE`), and the focus is lost ([ADR 0001](../../books/dev/src/reference/adr/0001-focus.md), "When an application's call fails"). **Approved** (Dickson, 2026-11-07).
- File Explorer's placeholder element, which can answer its properties after it has left the tree, is spoken without its list and always with its name. No capture of NVDA exists for this case. **Pending**: built with no recorded decision.

### When speech is cut off, and cancellation of expired focus speech

NVDA culls speech for a focus no longer current on each focus change (`FocusLossCancellableSpeechCommand`), testing the object of every utterance still waiting, and keeps speech for a menu item when the focus has moved to a popup menu above it (NVDA issues 12624 and 14550, MSAA only); Shift alone pauses and resumes speech ([Speech](../nvda/speech.md), "Expired focus speech"; [Keyboard input](../nvda/input.md), "What a key press does to speech").

Verbatim:

- Only in a race: a second Shift pressed before NVDA's main thread has applied the first pause pauses again, so speech stays paused, where Verbatim always resumes. **Pending**: built with no recorded decision.
- Core judges focus speech at each commit, not at its turn, so a later commit that makes the subject current again before its waiting speech's turn comes too late: after focuses on A, then B, then A or a descendant of A, while A's first announcement waits behind other speech at B's commit, NVDA says A's first announcement at its turn, and Verbatim culls it at B's commit and says only what follows. **Pending** (Claude, 2026-12-06).
- A focus with no identity, then its child focused or the same object committed again: NVDA keeps its announcement, by `==`, as the focus's ancestor or the focus; Verbatim culls it at the next commit, and says only the next focus's announcement. **Pending** (Claude, 2026-12-06).
- The foreground object's speech is not kept: Core has no foreground record yet. It differs only for speech about the old foreground object when that object has left the new line and the walk met something: NVDA says it in full, and Verbatim culls it. **Pending** (Claude, 2026-12-06).
- The menu-item exception judges the line as of the item's commit, where NVDA walks the item's parents live, and only for the focus just replaced; a check or radio menu item counts only by its MSAA role, `ROLE_SYSTEM_MENUITEM`, since its IAccessible2 role, which NVDA prefers, is not read. Where they differ, NVDA keeps the item's announcement and Verbatim culls it. **Pending** (Claude, 2026-12-06).
- No setting turns the cull off: NVDA's advanced setting `cancelExpiredFocusSpeech` would be a settings-file entry, a public contract. NVDA with it off says every expired announcement in full; Verbatim always culls. **Pending** (Claude, 2026-12-06).
