# ADR 0003: Readers tell, Core asks

Status: decided, 2026-11-13, by Dickson; the model and every ruling in it are his unless marked. [ADR 0007](0007-the-rewrite.md) amends it: what the inbox takes at once is applied in turn.

This record keeps why Verbatim's readers stop reading on their own and read only when Core asks: the problem, the decisions with their reasons, the options weighed, and the limits accepted. How it works today is in [Focus in Core](../../explanation/design/focus-in-core.md), [Core's pump](../../explanation/design/pump.md), [holding caret keys](../../explanation/design/key-holding.md) and the code's documentation; the messages are in [`message.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-protocol/src/peer/message.rs); the terms are in [the glossary](../glossary.md); the differences from NVDA are in [the parity ledger](https://github.com/Neurrone/verbatim/blob/main/docs/parity/readme.md).

## The problem

NVDA handles an event as one function on one thread: it reads the application, consults its own focus and its queue between reads, and speaks. Verbatim reads each application from another process, so a reader that read on its own made its reads before Core had seen the event. Each feature then decided in the reader what to read, on a guess about Core's state; avoided reading too much with a cache of a fact that is Core's; and tied the read back to its cause afterwards with stamps, notes and markers. One interaction kept state in two or three processes, and each hand-off between them became a waiting state.

The cost showed in the fixes. Of 519 defect fixes in the month to 2026-11-10, 71 were bookkeeping of a waiting state, 40 were ordering across a hand-off, and 16 were a fact judged away from its owner.

## Decisions

### Readers tell, Core asks

- Every event a reader hears is told to Core in one shape, whatever its interface, and every call into an application is made for a request from Core, which carries what it needs and gets exactly one answer. Reason: Core sees every event in one order before anything is read, so no reader guesses at Core's state and no read has to be tied back to its cause.
- A reader drops an event only by NVDA's local checks that cannot hang, such as an invalid or hung window, or by a built-in rule that refuses it by what the event brought and its window's classes, such as a terminal's notifications ([the design of rules](https://github.com/Neurrone/verbatim/blob/main/docs/design/extension-rules.md), "When each rule is judged"). The refusals of `WinEvent`s are judged on the hook's own thread (Dickson, 2026-12-29), since at the root a flood of refused events costs a hand-off each and holds back the focus behind it.
- One exception to asking first: the listener's check thread makes, as a UI Automation event is delivered and before its tell is sent, the calls NVDA's handler for that event makes, and Core judges their results. Reason: checks made inside the asked read run behind the previous read, so in a burst they miss focuses NVDA speaks.
- A reader keeps nothing for Core between requests but held objects, the requests it has not answered and the check thread's short cache of probes, and judges nothing about them.
- Every change of a terminal is told, and the outpost keeps no flag of its own. Reason: a flag beside Core's own fact disagreed with it in five sequences, each leaving a terminal silent, while telling every change costs Core little. A prototype of 2026-11-14 kept up with a console's flood, about 3,000 tells a second, and with 4,000 a second from the scripted provider; those were the rates raised, not Core's limit. On 2026-12-29 Core took `WinEvent`s at over 30,000 a second with none waiting ([a flood of WinEvents](../performance/readers.md#a-flood-of-winevents-before-a-focus)). A terminal's own changes have not been measured at such a rate.
- A property's change names the property alone, and Core reads it as it handles the change, as NVDA reads the control again (Dickson, 2026-12-26). Telling the cached value was rejected: it saves a request, but says a value the control no longer has, or does not have yet where a program raises the change first.

### Core holds every rule

Core holds every rule that decides what is spoken, written to read like NVDA's, and its thread never blocks on an application. An outpost does mechanical work on objects it holds, only on Core's request and with the objects named by id. Reason: NVDA's rules are defined on one order, which only Core has ([ADR 0002](0002-no-screen-reader-per-outpost.md)).

### Who holds what

- The listener holds every desktop-wide registration: UI Automation's focus handler and global event group, and every WinEvent hook. Reason: one desktop-wide hook keeps Windows' order of events across applications, as in NVDA, and leaves no hand-over between two routes. It has a check thread for each application, so a hung one stalls only its own.
- An outpost holds no WinEvent hook, except that a console host's is to keep the console's five events (not built yet). It follows, through UI Automation, only the objects Core names. Reason: each kind of event has exactly one teller, so no event reaches Core twice by two routes with no order between them. NVDA registers the focus's ancestors too, but says nothing for their changes: it makes a new object for the ancestor (`UIAHandler/__init__.py` 1041), and `event_stateChange` speaks only for the very objects of the focus and its ancestors (`NVDAObjects/__init__.py` 1341 to 1354).
- For a console host, the listener also hooks those five events until a foreground event names the console's thread, only to name that thread to the keyboard hook. Not built yet ([the terminals phase](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/terminals.md)).
- An outpost has one worker making every call into its application, one at a time, and one thread making its UI Automation registrations, as Microsoft's guidance asks. Reason: a stuck cross-process call can only be abandoned (D9), and a fresh thread helps only when another window can use it.
- A reader's one worker is a thread in a single-threaded apartment (STA), for its MSAA and its UI Automation calls alike, as NVDA's core thread is; it answers its thread's messages while it waits for a job. The registration, main and callback threads are in the multithreaded apartment (MTA) (Dickson, 2026-12-31). Reason: COM lets only an STA ask an object which window it is in, so for a thread in the MTA oleacc starts a thread with a window for each such question. An STA has one hidden window for the worker's life, and UI Automation costs the same from either ([COM](../../explanation/windows/com.md), "Apartments: the threading model").
- A follow names its element by runtime id and window. The registration thread asks UI Automation for the focused element itself and registers on it when the id is the one named, and finds a parent followed with it from there (Dickson, 2026-12-31). Reason: some elements an STA made answer on that thread alone. NVDA checks the same, so an element the focus has left is followed by neither (`UIAHandler/__init__.py` 701 to 712). No worker waits for this call, but the program answers it like any other, so a read of the same program can wait behind it. It goes to the program that has the focus, so after a switch to one that does not answer, the program left can be followed again only once the call ends, each of its requests bounded by UI Automation's timeouts.
- A request that waits on an event, as a follow does, stays with the outpost until it is answered or Core cancels it, where nothing of Core's is needed between its checks. Reason: otherwise each check is a message to Core and a wake of Core. A caret key's wait needs Core's facts between its checks, so it runs from Core ("Keys and commands").
- Objects a reader holds sit behind ids Core names, each carrying the generation of the store that holds it, and are released when Core releases them. Reason: elements and text ranges cannot cross a process, and an id means something only to the generation that made it.
- The in-process helper, not built yet, is part of its application's outpost and talks only to it (mitigation X8 of [the security model](https://github.com/Neurrone/verbatim/blob/main/docs/design/security-model.md)); what it sends reaches Core as the outpost's tells and answers. Reason: the outpost is the validator of what a possibly compromised application sends.

### Properties, event kinds and requests

- Properties and event kinds are each declared once, and extensions name entries of the same tables. A read names a set of properties fixed at compile time, or, for a question of the rules alone, one chosen as Core runs, since which facts a rule names is known only once its file is loaded; from the set the cached request and the remote program are built. Reason: a new property is one entry instead of a change to about twenty files, and the compiler checks that a rule uses only what its read asked for.
- One request list is shared by Core's own features and the extension surface: properties, navigation, find a descendant by property, and text reads. Reason: a new command is then its gesture and its handler, and adds no kind of request.
- A classic edit control's text is read by window messages in its outpost's worker, as NVDA's `EditTextInfo` reads a version 0 control, but a line's text by itself, with `EM_GETLINE`, where NVDA slices it from the whole text (Claude, 2026-12-19). Reason: offsets have one representation, in the process that reads them; what users hear matches NVDA, whose whole read only finds the line; and a caret pass takes the same time at any length of text ([classic edit text](../../explanation/design/classic-edit.md)).

What review, text, keys and the recovery from hung programs need beyond properties, each because NVDA has it, or because a user would otherwise hear nothing. Each is approved and none is built yet:

- **Asked of an application:** the control at a point of the screen, a new form of a step's subject, by which NVDA finds a status bar (`nvda/source/api.py:447`).
- **Done by Core's own process:** copying text to the clipboard and a click at a point, both of which a command waits for; keeping the display on during say-all; and one Verbatim window for long text, given a title and the text.
- **Told to Core:** a window that came to the front with no event; the keyboard layout or input language that changed, once a short test shows that it can be heard from outside the application; and a reader's own end because its events stopped, after which Core replaces it as any other.

### Core's inbox and the event queue

- Everything enters Core's inbox in arrival order. Every application event, key and command, and every entry Core makes itself, joins one event queue and is handled in arrival order. Only the front entry may have a request out. Reason: this is NVDA's one queue, so keys and events are judged against the focus NVDA would have.
- Core's own bookkeeping is taken at once and applied in turn ([ADR 0007](0007-the-rewrite.md), "Input handled out of turn").
- Requests from Verbatim's own dialogs, the control plane, an extension host's reads and a terminal's reads for its output stay outside the event queue and hold no key; a terminal read's speech joins the queue in order. Neither the terminal's nor the host's are built yet. Reason: a stuck tray list or a tool must not hold the keyboard, and a host's read must not wait behind the entry whose hook asked it. NVDA reads a terminal on a thread of its own and queues only the speech; a read held behind the queue's front would speak output written before a cut that NVDA's cut silences.
- Those requests keep their due time and the live hung check, and an outpost's worker is to take the event queue's requests ahead of them (not built yet: it takes requests in the order they arrive). The user leaving their window does not end them; Core stops one only when it holds up a newer request about another window of its program and its own is not in use. Reason: the notification-area list sends its click-position read as its dialog closes, after which Windows activates another window, so a foreground stop would always stop the click.

### Keys and commands

How keys are held and sent, and what of this waits for its command, is in [holding caret keys](../../explanation/design/key-holding.md); the caret key's wait is in [Core's pump](../../explanation/design/pump.md), "The caret wait".

- A key or command takes its place in the event queue behind what arrived before it, with no time limit of its own. Reason: Verbatim matches NVDA; the escape is on the stuck read, not on the key.
- A key's action is chosen at the press, against the focus Core has then, and run at its turn. Only an action bound to the focused object uses the object chosen at the press; a global command resolves its object when it runs. Reason: NVDA binds a script at the press, and a gesture swallowed at the press must run the command chosen then.
- A caret key the hook holds is released to the application 150 ms after its press and then says nothing. Reason: a stuck or slow read must not hold the user's typing. The last key of a burst has no exception.
- The hook holds a caret key, Core decides and waits for its effect, and the outpost reads what Core asks. The hook's view of the window in front is derived from Core's records after every step, never kept as a copy, and names the window of NVDA's foreground object, which the focus's commit writes (Claude, 2026-12-18). Reason: one owner for each fact, and the window cannot be named ahead of its focus's commit.
- Core runs the wait for a caret key's effect as NVDA's loop does, one request to the outpost a pass (2026-12-09). Reason: NVDA drains its events between checks and judges a waiting focus there, from facts only Core holds; a pass costs a round trip of about 1 to 2 ms, within the bound set for it.
- Enter in a text field other than a terminal is a held caret key; in a terminal it is typed text. Reason: NVDA's new-line script reads the caret before sending Enter, and a read after an unheld Enter comes after the move, so the new line could not be judged.
- Selection keys are not held: Core speaks the difference between each caret answer's selection and the one it last spoke from. Reason: that is NVDA's rule for controls that detect selection changes. The caret event each key raises therefore costs one more caret read, as in NVDA, because dropping it would miss a selection change something else made.
- A move by sentence, not built yet, is one request the outpost runs whole.
- Typed characters that waited behind a stuck entry are echoed when Core stops waiting for it, late and together, as NVDA echoes its queued characters. Reason: no rule is needed.

### A frozen window

- Only Core stops waiting: when Windows reports the request's window hung, at the request's due time (`HANDLING_DEADLINE`, one for a job's whole chain of requests, counted from when Core decides to ask), or at a half-second check that finds the user has left its window and the focus's, or, for a focus not committed yet, has left its window while a newer focus or foreground event of a window in use waits (Dickson, 2026-12-30). A notification whose own read is slow can be lost this way, as in NVDA; one that waits behind a slow read is still spoken. The readers keep no deadline and no rule of their own. Reason: a frozen application must not hold the user's keys, which wait behind the front entry, and attention and waiting are Core's facts. NVDA's watchdog recovers by a like test (`watchdog.py` 206 to 232).
- A focus whose dialogs' texts used up its due time has a second one for its own text, once (Claude, 2026-12-25). Reason: the dialogs' texts are no part of what the focus needs.
- "Hung" is always judged live and never stored: by a reader as a UI Automation event arrives, and by Core's shell as the pump sorts an MSAA event, before each request is sent and every half second while one is out. Reason: NVDA checks each time, and a stored mark would stop requests to an application's other windows. A window that is slow but not reported hung waits out its due time.
- A reader reports each UI Automation event it drops or hears from a hung window, reports of one window merge in Core's queue, and Core alone judges when a stall begins and ends (for an outpost's report, Claude, 2026-12-04). Core does nothing with a report yet.
- Beside those checks and the window facts of an MSAA event ("Acceptance judged in Core"), Core's shell reads Windows for two decisions about the user's place: whether the user has left, with the half-second check, and which window is in front at the check after a menu, popup or switcher ends. Reason: the listener's foreground report can reach Core after that check, and NVDA asks Windows for the foreground window when its timer runs.
- Giving a request up abandons no thread. Core has a reader abandon one only when its call is in a newer request's way and its window is not in use. Reason: a fresh thread helps only when another window can use it.
- Every late answer, of every kind, is dropped by its request's number. Reason: one path, in place of a late policy for each kind of request.
- When a window Core gave up on as hung answers again, Core reads its application's focus, so the focus is spoken when the hang ends, as NVDA reads its focus once its call returns. The "not responding" sound plays as the stall begins. Decided and not built; the rule is in [the resilience phase](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/resilience.md#hung-and-flooding-applications).
- A read of the focus NVDA makes itself, at startup, after a menu or popup ends and at the return from another input desktop, commits NVDA's plain window for a ghost, a hung window or the desktop window, spoken, with no sound and no watch of the hung window. The focus listener reads it, with calls to Windows only, on a thread that runs only such reads. Reason: NVDA makes a plain window there with no call into the application and speaks it (`NVDAObjects/window/__init__.py` 83 to 98, 162 to 181; `IAccessibleHandler/__init__.py` 976 to 1002), heard in 20 of 20 captures. The read after the listener is replaced, which NVDA has none of, leaves a hung window unread.
- The read at startup alone is made once more where the window or object it was reading has gone. Reason: nothing reads the focus again before the next focus event, so Verbatim would stay silent and not ready.

### The two versions of the focus

Core keeps the committed focus and the readers' last focus as separate facts, as NVDA keeps its focus object apart from its last queued focus, and every rule says which it judges: the duplicate tests, the refusals and the system caret's target judge the last focus; commands, the narrow rule and typed echo judge the committed focus.

Core can also commit a focus no reader read: the sleeping focus while the secure desktop is up, and later an expression explored in maths, an object a module makes, or a recognition result; none is built yet. Reason: one mechanism serves every feature that needs such a focus.

### The ancestors Core already knows and leaving a window

- A focus walk reads up until it reaches one of the committed focus's ancestors, which Core sends with the request, as NVDA walks until it meets its own focus's ancestors. No reader keeps an earlier ancestry. Reason: nothing above the meeting point is reused, so no stale window title can be spoken.
- A foreground change empties nothing: the last focus is kept, as NVDA keeps `lastQueuedFocusObject`, so a return to a window whose focus did not change says nothing. Reason: emptying it made a startup focus said twice and a caret event refused that NVDA sends on.
- Verbatim's own windows have no exception and are read by an ordinary outpost. Reason: an exception put two requests out at once and needed a fact "own" read by several rules.

### Acceptance judged in Core

Whether an event's window counts is judged in Core, as a pure rule over facts about that window and the foreground. The facts are read where NVDA judges: a UI Automation event's by the listener as it is delivered, an MSAA event's by Core's shell as the pump sorts it (Dickson, 2026-12-09). Whoever reads them judges nothing with them. Reason: one judge for each rule, on the facts NVDA judges it on ([Focus in Core](../../explanation/design/focus-in-core.md), "Acceptance").

### A UI Automation focus read

A UI Automation focus is read in two ordinary requests under one due time: the listener reads the element it kept and answers a snapshot and the element's route; with that answer Core asks the application's outpost to complete the read (node ids, the ancestors from a window at which the listener's walk stopped, one read through MSAA or one whose element it does not hold, and the chain above the process boundary). Reason: only the listener holds the element and only the outpost connects to its application, and two ordinary requests need no message or lifetime rule of their own.

### The narrow ordering rule

The listener's events and an outpost's UI Automation events come from two processes with no order between them. When a focus answer arrives whose ancestors include the committed focus, Core first runs the waiting items of the committed focus's watch, in their order, then takes the new focus. Reason: a combo box's "expanded" must be heard before the item focused inside it, and one outpost's items keep their own order.

### Extensions

- Core calls every hook; an outpost never calls one and never waits on a host.
- An extension's reads travel through Core as ordinary requests from the shared list, outside the event queue; Core's own requests to an outpost are served first, and an extension has one read outstanding at a time.
- A hook that holds the event queue gets a short bound counted from when Core sends the call; past it, Core goes on with the default, cancels the call and ignores a late answer. The bound's figure is set with the extensions phase's design.
- A focus is committed before its hooks run, as NVDA; the application-switch hooks run before the commit.
- A built-in module does not read across its application's boundary; an exception is decided with the extensions phase.

Reason: an outpost waiting on a host would let one extension hold an application's reads, and Core already has the order the hooks are judged in.

Four changes to these rules are recommended and wait for Dickson: [the extension host phase](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/extension-host.md), "Waiting for Dickson".

### Progress bars

A bar's change joins the event queue like any other change, a classic bar is read by an ordinary request at its turn, and Core judges it by the acceptance rule and the background setting. Reason: both are Core's, so a reader that judged a bar needed copies of them and a deadline, limits and a backend judge of its own. The read is not sent outside the queue, because no measurement showed a key waiting behind it (Dickson, 2026-12-04).

Whether a bar is in front is judged at its turn from the window facts read with its event, not from Core's own record of the foreground, which can lag behind them. Not built yet, since only the focused bar's change is handled ([the focus phase](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/focus.md)). NVDA asks Windows at that moment (`NVDAObjects/behaviors.py` 60).

Limits: a window switch between that read and the bar's turn, a few milliseconds, is judged by the facts read. A bar's read of an application that hangs during it holds that application's one worker, so its other reads, its focus among them, wait for the call to return or for Core to have the worker abandoned ("A frozen window"); other applications are unaffected.

### Flood limiters and the merge

- A limiter in a reader makes no guess about the focus: it merges only waiting events of one object, kind and raising thread, and caps their number only if a measurement misses the budget (no cap is built). NVDA's whole MSAA limiter runs in Core, where the focus is known, on the events waiting for a pump. Reason: a limiter that guessed the focus could drop the focused object's change, and the backlog behind a slow read builds in Core's queue, not on the listener's pipe.
- Core's queue merges a kind only where NVDA, handling both events, says what the newer says. So property changes, caret tells and selections of one element merge (selections, Dickson, 2026-12-25, since NVDA cuts all but the last), while focuses, notifications, alerts, tooltips, live regions and drag and drop effects do not. Reason: NVDA's event queue merges nothing. Where each kind merges is declared with it ([`EVENT_KINDS`](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-protocol/src/peer/tell/event_kinds.rs)).

### The secure desktop and the lock state

- A switch to or from the secure desktop is handled ahead of the event queue, as in NVDA. On a switch away, Core cuts speech, asks the old application nothing and commits the sleeping focus, so every key passes to Windows; the sleeping focus is not built yet. On a return, Core asks the application in front for its focus 200 ms later. Entries already queued run as NVDA's do, so a focus that was waiting is spoken after the switch. Reason: no added rule.
- Core holds the session's lock state, from the shell's session notifications and a query at startup, an unknown answer counting as locked (security mitigation B3). Reason: every rule in Core reads it, so Core holds it rather than calling Windows at each decision. Not built yet.
- No object is judged below the lock screen while Verbatim lacks UIAccess, as NVDA judges none without it; the test comes with UIAccess, on a fact gathered as the event arrives, since Core itself makes no Windows call. Reason: until then it would find nothing.

### Core's code is async functions

Core's logic is written as async functions run on Core's thread, under five rules: only a request to a reader can be awaited; each request names the type of its answer, which the queue decodes once; every request gets exactly one outcome, so no paused function outlives its entry; the recorder's checkpoint is the state at the front entry's start plus the inputs since, so replay stays exact; and a state dump shows each entry, the answers it has had and the request out. Reason: a feature's handling reads top to bottom like NVDA's and keeps its code in one place, while the dumps and exact replay the project relies on are kept. Limits: a copied fact held across a wait is not caught by the compiler and is checked in review; the checkpoint copies Core's state at entry boundaries, whose cost grows with the application.

## Weighed and rejected

- Readers reading and judging on their own. Each reader reads when the event arrives and decides what to read from its own observations, with Core checking afterwards. Rejected: each feature needs its own cache, stamps and repair when Core disagrees, and a reader's guess about Core's focus can change what is spoken.
- A queue per application in Core, one request out per application. Rejected: keys have one order across every application, so a queue per application either breaks the order of keys or stops being per application, and a long read would hold that application's keys.
- The screen reader's logic in each outpost, Core keeping only the hook, speech and attention. Rejected: an outpost would judge facts that are Core's, such as whether the focus has been elsewhere, from notices that reach it by another route, so a return to an application could be judged a repeat and stay silent.
- A keyboard hook in each outpost, so keys and reads meet beside the application. Rejected: a key must be ordered across applications, only one hook sees every key before any application does, and Windows calls every low-level hook in turn on each key.
- All readers in one process, the listener and the outposts merged. Rejected: when a focus event names a hung window, UI Automation holds every event to the process registered for focus for seconds, so every application's UI Automation events would stop while one application hangs, and Verbatim would be little better than NVDA there.
- No UI Automation focus registration, the focus taken from WinEvents alone. Rejected: NVDA takes a UI Automation window's focus from UI Automation's own event, and a focus change that raises no WinEvent would go unspoken; nothing shows that every application raises both.
- The outpost watching for a caret key's effect, checking the caret on a timer beside the application and answering once. Rejected 2026-12-09: it saves a round trip and a wake of Core per check, but NVDA drains its events between checks and judges a waiting focus there, from facts only Core holds, so the watch could not match what NVDA says; the round trip costs about 1 to 2 ms.
- The listener reading bars unasked, judging them with copies of Core's setting and acceptance rule. Rejected 2026-11-20: it needed its own deadline, limits and backend judge, about 24 times NVDA's lines.
- Only focus events moved to the listener, the other MSAA events left in each outpost. Rejected: an application's focus and its other events would arrive by two routes with no order, so a state change raised before a focus could be handled after it and go unsaid.
- A time limit on how long a key waits for a focus ahead of it. Rejected: NVDA has none, and a key pressed after a slow focus would act from the old position where NVDA acts from the new one.
- A stored not-responding mark per application. Rejected: one hung window stopped requests to the application's other windows that still answer, the mark had no clean way to end, and NVDA checks each window live each time.
- Core's sequences written as step functions in a reducer, each wait a named stage. Rejected: a chain of requests is split across several functions, where async functions read top to bottom like NVDA's and keep a feature's handling in one place.
- The hook's view kept as a copy in Core, told to the shell when it changes, or sent as an effect of every step. Rejected: the copy is a second representation of facts Core already holds, and an effect of every step repeats the same value in every recorded step.
- The view's window taken from the window each listener tell carries. Rejected: it can name a window before its focus is committed, and it needs a record of the latest window in front beside the foreground object.
- Core's own level taken from its own outpost's open. Rejected: holding in any window would depend on Verbatim's own outpost being up.
- A reader's worker in the MTA. Rejected: a thread and a window are made and thrown away for each question about an object's window, dozens in a short use of VLC, and each raises events that every program listening for them hears.
- An STA thread for MSAA beside a worker in the MTA for UI Automation. Rejected: one more thread to cancel and end in each reader, an order to keep between the reads of the two, and one hung program could hold both; many programs need both kinds of call, and UI Automation gains nothing from the MTA.
- The apartment chosen by program. Rejected for the same reason: a program that needs both kinds of call has no right answer, and both kinds of wait would be kept.
- An object's window learnt without asking. Rejected: some programs, such as VLC, give no other answer, an ancestor's window can be another one, and oleacc asks of itself where an object is placed.
- A follow registering on the worker's own element, refused where UI Automation's description of the provider shows that only its maker may call it. Rejected: that description's text is not documented, so a change in it would stop the registration thread with no sign.
- A logic thread waiting on each request beside an inbox thread. Rejected: it needs a second thread inside Core, which the determinism rule forbids, and each question about the queue becomes a round trip between threads.

## Limits accepted

The limits of the event pump and of the caret key's wait are in [Core's pump](../../explanation/design/pump.md), those of held keys, the 150 ms release among them, in [holding caret keys](../../explanation/design/key-holding.md), "Limitations", and the cost of a return to an application in [ADR 0001](0001-focus.md), "Reusing an earlier ancestry".

- Commands are silent behind a frozen window until the stop. A key, command or typed character behind a stuck entry waits until Windows reports the window hung (its threshold is about 5 seconds, an estimate, plus up to half a second to the next check), the due time passes, or the user leaves. A window slow but never reported hung, such as one whose application opens a dialog inside an activation, holds them for the whole due time. Held caret keys still reach the application after 150 ms. NVDA queues scripts the same way; while its watchdog recovers, keys pass to the application unhandled.
- The order between the listener's events and an outpost's UI Automation events is not guaranteed: a UI Automation focus usually follows its WinEvent by 1 to 35 ms and sometimes by seconds. The narrow rule repairs the old focus's own state changes when the new focus is inside it; a state change of the old focus arriving after a focus elsewhere is unsaid. NVDA has two arrival paths with no order between them too.
- Every background event reaches Core: derived figures of about 1,100 tells a second for a File Explorer in the background, and about 30,000 more tells for a run of the console flood. A backlog delays a key's report, and so the 150 ms release. NVDA hooks the same events desktop-wide in one process. The ruled fallback, if the budget is missed, is that the listener filters change events by the foreground's processes.
- A listener replacement loses every event of every application until the new listener's registrations are in: a listener that stops answering is replaced 9 to 12 seconds after its last answer, a crashed one at once, and its UI Automation registration can take about 6 more seconds on an application that does not answer. Core then reads the focus once. NVDA, with one process, has no such gap.
- Two more crossings for each event-driven read: a tell to Core and a request back before the first call, and one more wake of Core for each UI Automation focus. A burst of focus events is read one round trip at a time; for the console flood of 1,911 reads, about 3,800 more crossings and 1,900 more wakes of Core.
- With a focus change between two selections of one element, NVDA may say the element before the focus, and Verbatim does not.
- A classic edit control's selection change is said in general terms ("selection removed") when a value change of the control waits as Core judges it; behind a flood of events the value change can arrive later, and the detailed report is spoken.

## What would reopen this

A measured fact that removes one of its reasons: a way for a reader to act on an event in Core's order without asking Core, a way for a key to be ordered with an application's reads outside Core, or a measurement showing that every background event reaching Core misses the budget even with the ruled fallback.
