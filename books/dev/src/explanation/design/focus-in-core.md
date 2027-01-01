# Focus in Core: NVDA's focus rules ported

Core judges and speaks every focus as NVDA does, from NVDA's own functions: which events are accepted, which focus is queued, what the foreground object is, and what is said. This page gives the shape and the reasons; the mechanism is in Core's [focus](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-core/src/machinery/focus.rs) and [speech](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-core/src/machinery/commands_and_events/speech.rs) modules, the pump that drains MSAA events in [Core's pump, drain and waits](pump.md), and the differences from NVDA in the parity entries for [focus events](https://github.com/Neurrone/verbatim/blob/main/docs/parity/focus-events.md) and [focus announcement](https://github.com/Neurrone/verbatim/blob/main/docs/parity/focus-announcement.md).

NVDA's citations here are to the pinned source under `nvda/source/`.

## Acceptance

`should_accept` (`machinery/commands_and_events/acceptance.rs`) ports `shouldAcceptEvent` (`eventHandler.py` 481 to 599) rule for rule, as a pure function over the event's name, its window's facts and the modules' rules that matched it. NVDA's lists of the windows whose shows and toasts are heard from anywhere are such rules, with the action `allow-any-source`, in `extensions/builtin/every-program/module.toml`. It is judged where NVDA judges it: a UI Automation event's as it arrives, from the facts the listener read at delivery; an MSAA event's at the drain, from window facts Core's shell reads then. A window the reader could not read is mapped to NVDA's behaviour before the rule runs, and a reader's broken rule is logged and the event dropped, never taken as an answer.

## The last queued focus

`LastQueuedFocus` (`machinery/focus/last_queued_focus.rs`) is NVDA's `lastQueuedFocusObject`, written as a focus joins the queue, as `queueEvent` writes it (`eventHandler.py` 177 to 183). Every focus joins through one call, `Shared::join_focus`, so the judgement and the write are one step. A UI Automation focus is judged in NVDA's order, the repeat test included, as it arrives; MSAA focus and foreground events are judged by the drain. A foreground never empties it, so a return to a window whose focus did not change is silent, as in NVDA. It hands out no value: its readers judge through its methods at the moment they decide. It also holds which focus it is (`Instance`), a number each queued or executed focus gets and its commit keeps, which stands for the object NVDA makes for each `gainFocus`. An MSAA caret event carries that number and the focus's identity, and at its turn one rule judges it (`FocusView::is_control`): it runs when the committed focus is that very focus, or another focus of the same control, and is dropped otherwise. The second half is for a focus refused at its turn, since NVDA makes every queued focus the focus object, while Core keeps the one before (Claude, 2026-12-25). A focus read again after the listener restarts, and found to be the one held, is written under the number it was committed by.

### A list item focused twice

A list and its item each raise a focus, and the read after a menu can find the item beside both. NVDA's test finds no repeat of an item, since a list gives a deleted item's child id to the next (`NVDAObjects/IAccessible/__init__.py` 863 to 872), so it says the item for each focus it queues. Verbatim says it once ([ADR 0004](../../reference/adr/0004-focus-validity.md), "MSAA candidates"):

- **As it joins,** an MSAA focus event, or the read after a menu, may repeat the last queued focus when that is an object Core read, held by a child id above 0, at the same ids, with no key press between the two joins and the check not ended (`Repeatable`). Its job then carries that focus's `Instance`.
- **At its turn** it is read as any focus is. When the committed focus is the one named, still has its node, and both read the same states, role, position, set size, name and value, the job ends: nothing is cut, committed or said (`Focus::repeated`). Two values both answered as none are the same; one that failed is the same as nothing. In that step the committed focus takes the later one's `Instance`, as NVDA makes the later object its focus, and drops the late results a commit of the same control would, the waiting read after a menu among them.
- **A focus on another control,** with no key press between the two joins and the check not ended, carries that `Instance` too, for the one case where a rule hands it on (`redirect-focus`), as Qt 5's list does right after its item (`MayRepeat`). At its turn, once the control that gets the focus is read, that control's reader is asked in one request more whether it is the committed focus, by NVDA's `==`, and the six values decide as above. Where no rule hands it on, nothing more is asked and it is said.
- **What ends the check,** so that the return to the item is said: a focus or a menu that was tried and did not join, but for a repeat, the read after a menu or after a secure desktop that found nothing, the listener's end, and a foreground of another window than the last queued focus's that the listener tells, whatever became of it, unless the limiter's caps dropped it. The taskbar's and the desktop's are never told, as in NVDA, so only a focus there ends it. A focus refused by its window or its event alone, with its object not asked for, leaves it open: a hung window's, an MSAA one of a UI Automation window, one past the drain's due. `Refusal::leaves_repeats` says it for each refusal.
- **A rule that lets the focus repeat** (`allow-repeat`) is asked only of a focus that would otherwise go unsaid, so no other pays for it. One that repeats the last by its ids alone is asked of as it joins, and one let in so is said with no more asked at its turn (`MayRepeat::Allowed`). Of the others, one that this check finds, or that a rule handed on to the control that has the focus, is asked of at its turn, once the six values were compared: first the rules on the control that reported it, then those on the control that it goes to, by the rules in force and each control's own ids.

It is judged at the turn and not in the drain because what the item was read as is known only once the first focus is committed, and the six values are in the read made there, so no call is added for a focus that no rule hands on. It compares with what the item last read as, so a change told before the second focus is said and the item is not; one told behind it is read by the second focus, and the item is said with it, as NVDA does. The key is the newest as a focus *joined*, the one its speech is cut by, so a focus goes unsaid only where no key since could have cut the first.

## The table of controls

Each control that Core tracks is one entry of a table, `TrackedControls` (`machinery/tracked_controls.rs`): what was read of it, what was last said of it, and its node, by which its program's outpost is asked about it. The focus's ancestry, the foreground object and the navigator, NVDA's navigator object with the review position in it (`machinery/navigator.rs`), hold entries and keep no copy of what is in them, so a fact of a control has one place, whichever record is asked.

- **An entry goes with its last holder.** A record holds one by a token that counts itself (`HeldControl`, or `HeldRead` for a control that was read whole). `Holders::change` is the one way to change a record that holds any, and removes what nobody holds as it returns. So a request sent later in the same step already tells the reader that the node is gone.
- **A node goes with its entry, or as its reader's run ends.** The run's end takes the node from every entry that it gave one. What was read and said stays, so a focus that is attached again says nothing twice.
- **What only names a control keeps nothing.** An event, a job or an utterance has its `ControlNumber`, which finds the control while it is kept. A token is not `Send`, and `Holders::change` gives back only what is, so a job gets none as its answer.
- **A saved state has each holder as a number.** A restore refuses a state in which a number that is held has no entry.

Each ancestor gets a number as it enters the ancestry, and keeps it while later commits keep the ancestor: this stands for the object that NVDA's walk makes.

## The foreground

`Foreground` (`machinery/focus/foreground_object.rs`) holds NVDA's foreground object, `api.getForegroundObject()`, not the window Windows has in front. Only the commit's foreground steps write it, when the new focus's difference level is at most 1 (`eventHandler.py` 402 to 413): read the object in front, store it, then cut speech as `event_foreground` does. Where that object cannot be read, the outermost ancestor is the foreground object, as in NVDA, and both records hold its one entry. The commit's stale-speech judge keeps the foreground object's speech, as `isForegroundObject` does.

A foreground the drain chooses joins as a focus on its window's object, as NVDA queues `gainFocus` on it, and is dropped as it joins when a UI Automation focus inside the window was told while its object was read: that focus says the window's title itself (Dickson, 2026-12-17). Every object NVDA builds and queues as `gainFocus` reads, before the join, only what its judgements need, and reads its ancestry at its job's turn, so a focus queued while it waited is never judged against an ancestry read before.

## Focus speech

Focus speech ports `getObjectPropertiesSpeech`, `_objectSpeech_calculateAllowedProps`, `getPropertiesSpeech` and `processAndLabelStates` in their order and names (`features/announcement/speech.rs`; the order of the properties is its `ORDER`), with the keyboard shortcut spelled key by key as `getKeyboardShortcutsSpeech` does. Each presentable ancestor the focus enters is spoken outermost first, as `event_focusEntered` speaks each for which `isPresentableFocusAncestor` holds (`NVDAObjects/__init__.py` 1358 to 1363). An entered ancestor is read with `EnteredRead`, which holds only what its speech, presentation and behaviours need, since an entered ancestor says no value, level or shortcut but a list's.

## Changes of a classic control

An MSAA control's changes reach Core as WinEvents, each with a window, object and child id. At the event's turn `FocusView::named_by` (`machinery/focus/record/named.rs`) compares them with those of the committed focus, then asks the table for the newest control made with them, as NVDA finds an event's object in `liveNVDAObjectTable` (`IAccessibleHandler/__init__.py` 583), and goes on only where that is an ancestor with a node. It makes no call, so a change of any other object costs none.

- States are said of the focus and its ancestors; a name, value or description of the focus alone. The four selection events are changes of states, as NVDA's handlers make them. The foreground object says nothing, since NVDA makes a new object for it that is no focus ancestor: it is entered in the table after the ancestors, so the ids are its own.
- Only the property that changed is read again, from the node the focus record keeps. A dialog's text is walked again only for a change of its description.
- A text field's value is not said, since its caret tells what was typed.
- Controls enter the table in the order in which NVDA makes their objects, the focus first and the outermost ancestor last. So of two ancestors with the same ids, the outermost is meant.
- A container that the last focus and this one share says nothing, as NVDA replaces its object in the table when it walks up from the new focus. Core makes no second object, so the commit has the container give up its ids (`TrackedControls::give_up_ids`). An ancestor that is the foreground object gives them up too, where the focus before had an ancestry cut below it, since NVDA's would have held it.

## The desktop switch

A desktop switch is drained in its place among the MSAA events and runs at the front of the queue. Its job (`machinery/focus/desktop.rs`) ports `processDesktopSwitchWinEvent` (`IAccessibleHandler/__init__.py` 791 to 813): the switch away cuts speech and says "Secure Desktop"; the return reads the object with the focus 200 ms later, as NVDA's `callLater(200, ...)`, a second return within that time replacing the first. One drained during a caret key's wait ends the wait with no unit said, by Dickson's ruling.

## The startup focus

At its start, and at the return from a secure desktop and the fake focus, Core reads the object with the focus as NVDA's `objectWithFocus` does (`NVDAObjects/__init__.py` 351 to 368; `machinery/focus/with_focus.rs`): the foreground window, else the desktop window; its thread's focus window; that window's API, or a plain window for the desktop window, a ghost or a hung window; then, for an API, the object, UI Automation's focused element or MSAA's client object followed by `accFocus`. The startup's job runs behind a focus that waits, and reads nothing once one is committed, as `_setInitialFocus` reads nothing once one is queued (`core.py` 422 to 435). A focus whose job gave up was not said, so the startup then reads.

Until the first listener answers that its registration is made, Core takes no MSAA event (`awaits_first_registration`, `machinery/reducer/readiness.rs`), but for dropping the keys it holds when the desktop is switched. The listener lets go of the UI Automation events that come before then, so a window told of by its hooks would stand for the focus inside it, which no one told. The startup's read waits for the answer and finds what has the focus by then. NVDA has the same by its order: it adds its UI Automation handlers, waiting two seconds at most, and only then sets its hooks (`core.py` 896 and 904). A listener that ends with no answer, at the latest once it has not registered within `HANDLING_DEADLINE`, is replaced, and the events of the next are taken at once.

Nothing reads the focus again after the startup's read until the next focus event, so that read alone does one thing more: where the window, or the object with the focus in it, has gone by any read up to that object's, the focus is read once more, never a third time and not where a focus was told meanwhile ([ADR 0003](../../reference/adr/0003-readers-tell-core-asks.md), "A frozen window").

## The focus after the listener is replaced or changes its rules

A focus that moved while no listener heard was told by no one. So once a listener that replaced another has answered that its registration is made, Core reads the object with the focus again, by the startup's read (`retake`, `machinery/focus/with_focus.rs`). NVDA has one process and no such moment.

The same read is made each time the listener says that its use of the rules of extensions changed, since the two events of one focus can have been refused, one by each side's rules ([the rules](https://github.com/Neurrone/verbatim/blob/main/docs/design/extension-rules.md), "After a change"). No event was missed then, so it never writes the last queued focus unless it queues the object found: an event that a hung application held back is still compared with it.

Both are made during Core's start too, but for a change of rules before the first registration is answered, when no event had been taken. Where one finds a focus, the startup reads none, so it is said once; where it finds none and none is committed, the startup still reads.

- The committed object is kept in silence, with no cut and no new commit: the user has lost nothing. A plain window is known by its handle. An element is known by its runtime id alone here, so a new File Explorer item that took the id of the committed one while no listener heard is not said.
- An MSAA menu that is still open keeps the focus too. Windows gives a menu no window's focus, so the object found would be the control behind it. Core first asks the committed menu whether it is visible, or the committed item whether it is focused.
- Any other object is said as a focus move.
- A focus told during the read is newer, so it alone is said. One queued before the read can be older, drawn by a read begun before the listener ended, so the job runs behind it.
- Where no object is found, such as in a hung window, no focus is said. After a replacement the last queued focus is then emptied, so the next focus told is said whatever it is on.

A listener's end takes its token out of the last queued focus, which stays there by its identity. So the new listener's tell of it is a repeat if it was committed, before the end or since, and is said if it was not, since its read may have ended with the listener.

A UI Automation focus told on an object Core read itself, here, at startup, after a menu or on the desktop's return, is a repeat while it has the keyboard focus, has the committed focus's runtime id and reads the same role and name. The runtime id alone does not tell, since File Explorer gives a new item the id of one it destroyed.

## Objects no application serves

The desktop window, a ghost and a hung window with the windows above it are read as NVDA's plain `Window`, with calls to Windows alone, by the focus listener in a slot of its own whose one thread runs only plain reads. Core decides when one is read. The walk of the windows above ends at a plain window of the ancestry held, met by its handle as in NVDA, so a second read of the same hung window says the focus alone. So every object NVDA makes is a reader's node, Core holds no copy of facts Windows owns, and no hung application can hold the read. As in NVDA, the read that finds a ghost keeps no watch of the hung window behind it.

## Kept facts

A fact one record owns, kept by other code across a wait or in another record, is an `AsOf<Owner, T>` (`machinery/focus/still_current.rs`): the value stamped with its owner's generation, made and opened only by the owner's record module, with no equality. A job judges one only through `Cx::is`, NVDA's `obj == api.getFocusObject()`, which holds again once the same object is committed again, or `Cx::still`, unchanged since; each is a recorded read. So a stale focus cannot be compared as the current one, the bug class of a copied fact judged later. The committed focus is the one owner so far; the last queued focus and the foreground object hand out no value at all. `xtask`'s sealing check keeps what privacy cannot.

## Verbatim's own program

Verbatim's own program gets what NVDA's own app module does for NVDA (`appModules/nvda.py` 198 to 210). Its tray menu is named "Verbatim", as NVDA names its own "NVDA": the menu of Core's own process has a behaviour of its own, `Is::OwnMenu`, whose override names it. A focus on an invisible object of unknown role says nothing, and neither does a change of its states, by two rules of the built-in module `verbatim`, for the application of that name. They silence Verbatim's hidden frame too, whose client object, of role client with no children, is NVDA's `ContentGenericClient`, of unknown role, so pressing the Verbatim menu's key says "Verbatim menu" alone, as NVDA says "NVDA menu".

## The rules the readers hold

The rules NVDA writes as class methods, a simple child's parent at child 0 with no call, an MSAA list or tree item's place and level, the relations, are ported where a control is read (`node.rs` and `values/` in `crates/deterministic/verbatim-reading/src`), run by the reader that reads the object's facts in the same read, so the focus ancestry and every later read get them. An item's place is chosen by the classes NVDA's `_staticMap` chooses, by the window class and the MSAA role, never by the child id alone, so a list view's scroll bar is no item.

## A dialog's text

An entered dialog says its text, NVDA's `Dialog._get_description`: its own description, or what a rule sets or clears it to, else `getDialogText`, which Core runs over the nodes the reader's walk down answers (`features/announcement/dialog.rs`). Each of those is judged by the control rules, all in one table, so that what several rules or controls need is asked once (`machinery/focus/rule_rounds/controls/walked.rs`); the focus and its containers are what they were made as they were committed. A control that only a rule makes a container is walked by itself, since the reader enters by what the application says; so is a whole MSAA object whose role cannot be read, which is the unknown role in NVDA, a container. An object held by a child id has no children, so nothing is asked of it. The text is kept beside what the dialog said of itself (`Control::text`, `machinery/object.rs`), since `Control::read` holds only what was read of it. Each entered dialog's text is read once the focus is committed, just before the dialog is said, so while it is read the old speech has stopped and a key acts on the new focus. The texts share the 11 seconds of the focus's job, and once any was asked for the focus has 11 of its own, so a slow text costs the dialogs their text and leaves the focus time for its own. A focus in a text field whose own text is not answered in that time is not said, as in NVDA, which says nothing of an object until its text is read (`speech/speech.py` 850 to 934). The walk crosses into a child window by that window's API, as NVDA's children do, so a static text's next child is the control's window, as NVDA sees it. On Notepad's Open dialog that says "Open dialog File name:", as NVDA does; the walk took 382 ms and 1,949 calls for 46 nodes in one live run (2026-12-16, debug build), most of it in UI Automation's own walker.

## A cell's table and a selected item

Which table a UI Automation cell is in, and its headers' texts, are asked of its application's outpost once the focus is committed, just before anything of the commit is said, by one request for the focus and the ancestors it enters (`machinery/focus/cells.rs`). Nothing is asked of tables when none of them is a cell. The listener does not read them with the focus, because it runs no remote program and makes one to four calls for each header, where the outpost reads all headers by one program. The request shares the time of the dialogs' texts, and a cell whose headers are not answered is said without them. They are not said yet ([the roadmap](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/focus.md), "Table cells").

The same request asks how many items are selected in the container of a UI Automation focus that says "selected", which is left out when it is the only one, as in NVDA. It is asked only of a focus that is selectable, focusable and selected and whose role does not leave the word out already. A container or count that is not told leaves it said.

## Time limits

UI Automation's connection and transaction timeouts are settings of the whole process, so each reader sets them once at its start: 2 seconds and 10 seconds. The transaction timeout is below Core's due time for a request (`HANDLING_DEADLINE`, [`limits.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-model/src/limits.rs)), so a slow call fails and the worker carries on. A read that blocks is bounded by Core's due time for its request ([ADR 0003](../../reference/adr/0003-readers-tell-core-asks.md), "A frozen window"), and the listener keeps no watchdog thread of its own.

## Spare outposts

Two outposts are kept started and waiting, and one is given to an application when an outpost would otherwise be started for it; a replacement starts as one is given or has failed, unless repeated failures of spares are being waited out, and an outpost once given never returns. An application that finds no spare up has an outpost started for it at once, whatever the spares wait for. Starting an outpost takes about 40 ms before it can take its first event, at the threshold of being noticed, so a new application's first focus does not wait for it. Verbatim's readiness waits for the two spares, so every scenario's applications take a spare. Every outpost failure takes one path, whatever the cause; nothing is ever given up, and repeated failures are spaced by an exponential backoff up to 30 seconds, started again by a failure that comes a minute or more after the last start. The spares' failures are counted together, so two that fail at once count as two.

## Limits

- What else a replaced listener's gap held is not asked for: the names, states and values of MSAA objects, and destroyed windows.
- The read after a replacement finds the program's focused element, so on a Start menu search result, whose program reports its search box, it says the search box.
- An item of an MSAA list is known by its place, so one that took a deleted item's place during the gap is not said. One whose focus the new listener hears just before the read is said twice, and so is one told after it, since what came between is not known.
- The moment an event reaches Core is the listener's pipe's, not NVDA's message loop's.
- An item that takes a deleted one's ids with no key between, and reads the same in all six values, is not said.
- `requestEvents`, Excel's duplicate allowance, the Chromium rule, acceptance's UI Automation rule 13, and the web and app-module overrides of `isPresentableFocusAncestor` and `presentationType` wait for their phases, each a `TODO(port)`.
- Of NVDA's object properties, only those Verbatim reads are spoken.
- The sleeping focus behind a secure desktop waits for its item in [the secure screens phase](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/secure-screens.md).
- A dialog's text reads the children `AccessibleChildren` gives, even when it gives fewer than `accChildCount` reported, as NVDA's one read does; Notepad's Open dialog sometimes does so while it lays itself out, and the dialog is then said without "File name:". The read logs a handled line with both counts ([the flaky-test entry](https://github.com/Neurrone/verbatim/blob/main/docs/flaky-tests.md)).
- A reader that ends between a focus's drain and its turn: nothing is said until a focus that is not a repeat, where NVDA says the focus. [The recovery from hung programs](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/resilience.md#hung-and-flooding-applications) is to read the focus again once the new reader is up.
