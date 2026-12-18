# Faults in UI Automation

This file records the faults in Windows' UI Automation (UIA) that Verbatim has established by experiment: what triggers each, what a caller sees, what was tried against it, and whether NVDA meets it. A behaviour gets a heading here only once a test or a recorded experiment shows it; a suspicion stays in the design record or the roadmap until then. Where a statement is an inference rather than a measurement, it says so.

Every figure comes from the recorded output of the experiment named beside it, on Dickson's x64 development machine, a QEMU virtual machine under Proxmox with 12 virtual processors and 16 GB of memory, running Windows 11 Pro 25H2, build 26200, whose display adapter has no 3D acceleration, so the Desktop Window Manager composes on the processor, unless another machine is named. The experiments live in [`uia-facts/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/readme.md), one folder per fact, named after its heading here where there is one: each folder holds a program that reproduces the fact and the recorded outputs its figures cite; the design records cited hold the reasoning built on them. Tests that reproduce a fault or show a limitation, or show that Verbatim's workaround still holds, live in legacy:crates/mockapp/tests/uia_bugs/, one file per entry, named after its heading here; each entry's "Reproduction test" names them, or says why there is none.

Terms used throughout:

- A remote operation is a small program a UIA client sends into an application's process, where UIA runs it against the application's provider and returns the results in one round trip (`CoreAutomationRemoteOperation`, built in `verbatim-uia-rops`).
- A provider is the code in an application that answers UIA for its windows. A window with no provider of its own is read through a proxy: UIA's client side builds an element for it in the calling process, from the window's MSAA object or from the window itself (the MSAA proxy, named "MSAA Proxy" in an element's provider description).
- The listener is Verbatim's process that receives every application's focus events and judges and reads each focus; an outpost is the process that serves one application's events and reads; a spare outpost is one started in advance and given to a new application when one appears (`books/dev/src/explanation/architecture.md`, D9 and D13, and `books/dev/src/reference/glossary.md`).
- A lookup by handle is a new connection to a window by its window handle: `ElementFromHandle` or `ElementFromHandleBuildCache`. The provider probe is `UiaHasServerSideProvider`, which asks whether a window has a provider of its own.
- conhost is the console host, `conhost.exe`, which draws classic console windows (class `ConsoleWindowClass`) and provides their UIA. Windows Terminal is a different application and is named as such.
- A focus WinEvent is the system's `EVENT_OBJECT_FOCUS` notification, which UIA's client side also listens to.

## Faults in UI Automation

### A new connection fails while another process's remote operation is queued

Cause: the delay to every other call follows from the application's one UIA request reader ([UI Automation, inside the provider process](../explanation/windows/uia.md#inside-the-provider-process-the-one-request-reader)); why a new connection then answers wrongly instead of failing is not known ([Not known](../explanation/windows/uia.md#not-known)).

#### Trigger

Process A sends a remote operation into an application; while that operation waits to be evaluated there, from its arrival in the application until UIA begins evaluating it, process B makes a new connection by window handle to any window of that application, or walks up from an element it already holds into a window of that application. The wait is short while the application's UI thread pumps messages, longer for the first operation in the process because UIA sets itself up there first (about 7.5 ms on this machine), and as long as the UI thread is busy, which is how an application that is still starting makes it long.

- Any remote operation opens the window, not only the first in the process (`e1`).
- Every connection by handle is exposed, not only a client's first: a second probe from a client that had probed the same window before also failed (`e9`). A probe keeps nothing of the window between its calls; a process that holds the window's element through the operation is spared (Not affected).
- The whole process is exposed: a probe of a window on the application's other, idle UI thread failed too (`e16`, and with a 1-second busy period `e28d`, 3 of 3, after about 3,015 ms).
- The order does not matter: a connection sent first, and still waiting for the busy UI thread when the operation arrives, failed as well (`e31`, 6 of 6).
- A walk from a held element up into a window of another process fails the same way (`e24`, 6 of 6, the window proxy after about 2,045 ms), also when B already held an element of that process's main window (`e24b`, 6 of 6) and when A's operation went into another top-level window of the process (`e24c`, 3 of 3). So a held element spares the lookups of its own window and the walks down to it (Not affected), not a walk up into the process from another process's window.
- A walk down from the desktop root to the application's window fails in some trials when that window has a shown child window or a shown owned top-level window: the window proxy after 2.1 to 4.1 seconds, by a new client in a process that never connected to the application (9 of 54 with a child window, 3 of 54 with an owned window) and in one that looked the window up and released it before (10 of 54); the failures came in runs of consecutive trials, for a reason not known. With the window alone, as in `e33`, it did not (48 of 48). In Notepad, the end-to-end agent's walk from the root to Notepad's window, at the first caret key's evidence request, waited 3,021.0 to 3,029.5 ms before answering Notepad's own element in 3 of 5 `notepad_caret` runs (2026-12-18, `recorded/notepad-agent-probe.txt`).
- `AddFocusChangedEventHandler` meets it: the end-to-end agent's registration at a caret key's evidence request, beside Verbatim's outpost's caret operation in Notepad, waited in `ChannelBasedClientConnectionManager::CreateLowBoxChannelBasedClientConnection`, under `ProviderEntryPoint::GetNativeUiaNode` and `EventManager::AddEventRecord`, for 3,002 ms until a timer expired, in a trace of one `notepad_caret` run; with nothing held, the registration took 3,019.0 to 3,029.5 ms in 4 of the 25 requests of 5 `notepad_caret` runs, in 3 of the runs (2026-12-18, `recorded/agent-focus-registration.txt`).

#### Symptoms

The call fails without an error. `UiaHasServerSideProvider` answers "no" after about 3 seconds; `ElementFromHandle` and `ElementFromHandleBuildCache` return UIA's window proxy, named by the window's title, after about 2 seconds, in place of the application's own element (`e1`; in `e33`'s positive control, with a 300 ms busy period, after 2,300 to 2,337 ms in 6 of 6). A caller that trusts the answer reads the window through MSAA.

In Verbatim the operation was the listener's focus read and the connection an outpost's probe or lookup, or the reverse. About 3 in 100 Windows Terminal launches read the terminal's first focus through MSAA, spoken as "pane", or announced it twice, and about 1 in 25 Notepad openings did the same (measured 2026-10-17, before Verbatim kept its own calls from colliding). In one slow Windows Terminal launch the outpost's probe of the terminal's `InputSite` window waited 3,008 ms and answered "no" while the listener's focus read waited for the busy UI thread (the launches' logs, in git at commit e29c8f3a: [recorded/](https://github.com/Neurrone/verbatim/tree/e29c8f3a/uia-facts/a-new-connection-fails-while-another-processs-remote-operation-is-queued/recorded)).

A related cost that is not a failure: a remote operation waiting for one busy UI thread delays every other client's call into the process, on any thread, held elements included, by the same time (`e28`, 9 of 9 delayed to the end of a 1,000 ms busy period, against under 1.1 ms in the control `e28c`).

A second form needs new connections from two processes: a new connection waiting in a busy application fails in some trials (3 of 42; with the listener's implicit connection as one of them, the listener's read one connection timeout late in 5 of 42) when another process's new connection waits there too and a third process has a call pending. Two connections from two threads of one process beside a held call did not fail (12 of 12), nor did a connection beside another's that was waiting when its process ended (12 of 12).

A call that times out leaves its request queued in the application, which processes it when it wakes, so a connection made then by another process can still collide.

#### Not affected

- Two remote operations sent into the same application at the same time from different processes do not conflict with each other: in `e27`, B's operation into the application while A's waited, with B's first operation there and with one it had run before, read the provider's own element in 6 of 6 pairs, B's ending within a millisecond of A's.
- A plain property read or a tree walk sent to the busy application (`e5`).
- Calls on elements already held, which are only delayed (`e10`), including walks down into a child window's provider in the same process or another (`e25`, `e26`, `e26b`, 27 of 27), `FindAllBuildCache(TreeScope_Subtree, HasKeyboardFocus)` from a held window into its shown child window and its shown owned top-level window, each reaching the provider's own elements (30 of 30 each), `AddAutomationEventHandler(TreeScope_Subtree)` on a held element of a child window, whose event was then heard (30 of 30), and walks up within one process (`e23`, 6 of 6).
- New connections from a process that holds an element of the window: its lookup of that window by handle (48 of 48) and its walk down from the desktop root to it (48 of 48) answered the provider's own element, only delayed. A process that looked the window up and released the element before is not spared (above), nor is a holding process's walk up into the window from another process's window (`e24b`). In Notepad, the end-to-end agent holding the element of the scenario's Notepad window, looked up by handle before Verbatim's launch, with its requests' calls otherwise unchanged: none of its 100 UIA requests in 20 `notepad_caret` runs took 2 seconds or more, the hold itself taking 4.4 to 73.6 ms; with the hold skipped in the same build, a caret request waited 3,021.9 to 3,023.7 ms in 5 of 5 runs, 6 of 25 requests; in 20 `dialog_in_notepad` runs with the hold, none of 78 (2026-12-18, `recorded/agent-holds-notepad.txt`). An earlier probe holding every top-level window found the same, none of 180 requests in 20 `notepad_caret` and 20 `dialog_in_notepad` runs, against 4 of 25 requests in 3 of 5 `notepad_caret` runs with it off (`recorded/agent-focus-registration.txt`). Not shown either way: a lookup of another top-level window of a held process, such as its dialog, since `dialog_in_notepad`'s Open dialog met no 3-second wait in 5 runs with nothing held. The agent's requests make no walk from the desktop root, so they show nothing about root walks in Notepad.
- A walk down from the desktop root to the application's top-level window when it has no shown child or owned window, by sibling walk in the raw or control view, `FindFirst` or `FindAll` (`e33`, 24 of 24; 48 of 48 on 2026-12-18).
- The operating process's own lookups (`e12`), event registrations, and connections made once evaluation has begun (`e14`).
- MSAA calls, through UIA's bridge to the provider or the system's standard proxy (`e29`, 12 of 12).
- A raw `WM_GETOBJECT` with `UiaRootObjectId` sent to the window: it answered `0x10000` in 6 of 6 trials in which `UiaHasServerSideProvider`, sent at the same moment, answered "no" (`e34`).
- `GetFocusedElement` is unsettled: it failed in an earlier experiment and succeeded in 3 of 3 of the latest.

#### Workarounds that worked

- Only one process connects to an application during another process's operation: only an application's own outpost sends it a remote operation or makes a new UIA connection to it, and the focus listener reads every focus from elements it holds (`books/dev/src/explanation/design/listener-without-connections.md`, section 2). It covers only Verbatim's own processes: remote operations by other software, a request still queued after a timeout, the end-to-end agent's UIA requests into windows it does not hold, and UIA's own focus tracking in the listener's process are not covered.
- Holding an element of the application's window from before the operation: the holding process's later lookups of that window by handle and walks down from the desktop root to it in the fact program, and the end-to-end agent's desktop-wide focus registration in Notepad, were not exposed (above, "Not affected"). The end-to-end agent holds each window its scenario opened, in the processes it launched, before Verbatim's launch for that reason (`books/dev/src/reference/crates/verbatim-agent.md`); a window opened after the launch is not held, since a lookup then would itself be exposed.

#### Workarounds that didn't work

- UIA's setup done in each application by the listener before the application was given its outpost. A later remote operation collided just as the setup's had, so in Windows Terminal it did not prevent the 3-second probe failure and made it more frequent (4 of 12 launches against 0 of 10), and it held each new application 72 to 278 ms before its outpost was given.
- Making the connection first, so it is under way before the operation arrives: it failed in 6 of 6 (`e31`).
- Asking again: a later probe fails the same way while an operation is queued (`e9`), and every later operation opens the window again (`e1`).
- Walking down from the desktop root in place of a lookup by handle, in a process that holds nothing of the application: exposed when the window has a shown child or owned window (Trigger).

#### NVDA

No NVDA issue or capture records this fault. NVDA is one process, and a process's own lookups are not exposed to its own operations (`e12`), so NVDA alone is inferred not to meet it; beside another client that sends remote operations into the same application, it would be exposed like any other client (inferred, not measured).

#### Reproduction test

No test in legacy:crates/mockapp/tests/uia_bugs/ reproduces it; the fact program in [`uia-facts/a-new-connection-fails-while-another-processs-remote-operation-is-queued/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-new-connection-fails-while-another-processs-remote-operation-is-queued/readme.md) does, on uia-facts' provider program, whose busy thread names the messages that reach it. A test would have to wait for evidence that the operation is queued and that the probe has reached the stalled thread, which needs a mockapp stall that names the messages it is posted and sent, and mockapp has none. A test written against such a stall passed 20 of 20 runs, and its control with no operation queued 20 of 20; it found the probe's "no" about 3 seconds after the probe was made whatever the connection timeout (500, 1,000, 2,000 and 5,000 ms), and the element lookup's window proxy after about 2 seconds at 500 or 1,000 ms and after 5 seconds at 5,000 ms.

#### Evidence

[`uia-facts/a-new-connection-fails-while-another-processs-remote-operation-is-queued/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-new-connection-fails-while-another-processs-remote-operation-is-queued/readme.md): the collide tool's experiments `e1` to `e36` and the second form's frequency, as its recorded results, the Notepad and Windows Terminal launches that met the fault, kept in its `recorded/`, and the fact program that reproduces the collision, the spared calls, the reads in place of a new connection and the second form against uia-facts' provider program, the end-to-end agent's probe lines in Notepad of 2026-12-18 (`recorded/notepad-agent-probe.txt`), its focus registration's wait (`recorded/agent-focus-registration.txt`), and its requests with and without its holds (`recorded/agent-holds-notepad.txt`). The collide tool's patches, scripts and outputs are in git at fdfb63ae.

### UiaHasServerSideProvider says no for a new conhost window while another process has an event handler

#### Trigger

A client that has not connected to a conhost window calls `UiaHasServerSideProvider` on it moments after the window is created, while another process has any UIA event handler registered. One idle `ToolTipOpened` handler over the desktop root is enough. No remote operation, listener read, WinEvent hook, outpost registration or processor load is needed (`e38`). In `e38`'s script a second process, R, also looked the new window up by handle right after its raw probe, beside the probe: uia-facts' port of `e38-tooltip` answered "no" in 4 of 60 trials with R's lookup and 0 of 60 without it, and `e38-tooltip` rerun with its own tool at its commit answered "no" in 3 of 30 (2026-11-06; [uia-facts/uiahasserversideprovider-says-no-for-a-new-conhost-window-while-another-process-has-an-event-handler/](https://github.com/Neurrone/verbatim/blob/e29c8f3a/uia-facts/uiahasserversideprovider-says-no-for-a-new-conhost-window-while-another-process-has-an-event-handler/readme.md)). Beside an idle desktop-wide focus handler on a desktop of its own, with no second lookup, the program's probe answered "no" in 0 of 30.

#### Symptoms

The probe answers "no" after 3,022 to 3,058 ms, so the window is read through MSAA. In `e38` the rate was highest when the call reached conhost before its window thread first pumped messages, and it also happened up to 77 ms after the window was found: in phase 1, 7 "no" in the 24 trials at 0 ms and 4 in the 96 at other delays (0.3, 7.6, 46.2 and 77.3 ms). With every trial at 0 ms: a full listener stand-in, 4 of 30; a passive one, which registers Verbatim's handlers and reads nothing, 10 of 30; an idle tooltip handler alone, 7 of 30. The figures vary between runs: in `e39`, under the passive listener, the probe followed by a lookup gave no "no" in 120 trials without debugging hooks and 6 of 60 with them.

In the "no" trials of `e39`, conhost received UIA's request 24 to 31 ms after the window was found and answered `0x10000` in about 3.5 ms, as in the "yes" trials: the window answered, and UIA's client waited afterwards. A lookup by handle meets the same fault: `ElementFromHandleBuildCache` alone, at 0 ms under the trigger, returned UIA's MSAA proxy (its process id the console's client, not conhost) after 5,030 to 5,043 ms in 7 of 120 trials (`e39`).

In the end-to-end suite this is inferred to be why `conhost_two_windows` fails about 1 run in 20: each failing run's probe came from a spare outpost newly given the second console's conhost, 1 to 3 ms after the window's foreground event, with no Verbatim call pending in that conhost (three failing runs of 2026-10-17, cited in `e38`, in git at commit e29c8f3a: [kept-runs/](https://github.com/Neurrone/verbatim/tree/e29c8f3a/experiments/uiahasserversideprovider-says-no-for-a-new-conhost-window-while-another-process-has-an-event-handler/kept-runs)).

The same call, made by an outpost as its probe of other applications' new windows, also took about 3 seconds on File Explorer `DirectUIHWND` windows (the "Explorer Pane" and "Items View" windows), answering "no" in some of those runs.

#### Not affected

- With no other process holding a handler, no "no" in 110 trials (`e38`) and 180 (`e37`), at delays from 0 to 100 ms; another process that fetched the desktop root and registered nothing, 0 of 40.
- The raw probe: `SendMessageTimeoutW(WM_GETOBJECT, 0, UiaRootObjectId)` answered `0x10000` in all 360 raw probes of `e38`, and in the 40 trials with no `UiaHasServerSideProvider` from any process (`e38-rawpath`) the lookup that followed returned conhost's own element every time.
- A lookup by handle made right after a "no" from the same process: conhost's own element in 1.2 to 2.5 ms, 38 of 38 (`e38`).
- A conhost window 2 seconds old: every probe and lookup correct (`e37`'s controls, `e39`'s settled sets).

#### Workarounds that worked

- The raw probe, which the focus listener and the outposts make, so that Verbatim no longer calls `UiaHasServerSideProvider` (`verbatim_uia::raw_probe_parts` and the module doc of `crates/verbatim-uia/src/probe.rs`; `books/dev/src/explanation/design/listener-without-connections.md`, decision 2, the outposts' share decided by Dickson on 2026-10-20). The raw probe is one `SendMessageTimeoutW` sending `WM_GETOBJECT` with wParam 0 and lParam `UiaRootObjectId` sign-extended (as UIA itself sends it), where an answer of exactly `0x10000` means the window has a provider. Under the trigger at 0 ms, the raw probe and then the lookup were right in 120 of 120 trials, median 45.6 ms in all (37 to 56), against 39.2 ms for `UiaHasServerSideProvider` and then the lookup; on a settled conhost window 9.6 ms against 10.2 (`e39`). Across 88 windows of real applications it agreed with `UiaHasServerSideProvider` on every window that answered 0 or `0x10000`; 3 File Explorer child windows answered `0xffffffff80040201` where UIA said no, which is why only `0x10000` counts as yes. Costs and risks: Microsoft documents that [applications never send this message directly](https://learn.microsoft.com/en-us/windows/win32/winauto/wm-getobject) and documents no meaning for its answer; that the lookup after it succeeds because it starts after conhost has pumped is inferred, not shown.

#### Workarounds that didn't work

- The lookup by handle as the check, judging the window native when its element's main provider is not one of UIA's proxies: it returned the MSAA proxy after about 5 seconds in 7 of 120 trials under the trigger, and it misclassifies 11 File Explorer child windows that answer the raw probe but whose element has an MSAA or non-control proxy as its main provider (`e39`).
- Probing later: it lowers the rate but does not remove the fault, which occurred up to 77.3 ms after the window was found (`e38`); in `e39`, installing the debugging hooks first moved the probe to about 18 ms and gave no "no" in 60, which shows only a lower rate.
- A lock per application around Verbatim's colliding calls: it could not prevent this, since no Verbatim call is pending when it happens (`e38`; `conhost_two_windows` failed four times in eleven runs under it).

#### NVDA

NVDA asks the same question with the same call (`nvda/source/UIAHandler/__init__.py`, lines 1274 to 1286) and always has its own handlers registered, so it is inferred to be exposed; no NVDA capture shows it. Verbatim asks it with the raw probe instead, so it is not exposed where NVDA is inferred to be, and a new console window's first focus that NVDA might read through MSAA, Verbatim reads through UIA.

NVDA records a different fault of the same call: `UiaHasServerSideProvider` on a hung application blocks its caller, and NVDA's watchdog, which recovers by `CoCancelCall` on its main thread and by cancelling its own window messages, cannot cancel it, nor the UIA element lookups (`ElementFromHandleBuildCache`, `GetFocusedElementBuildCache`, `ElementFromPointBuildCache`). [NVDA #20170](https://github.com/nvaccess/nvda/pull/20170) (fixing [NVDA #20169](https://github.com/nvaccess/nvda/issues/20169), 2026-05-26, in the pinned source) runs those calls through `watchdog.cancellableExecute`, which abandons the thread making the call; its comment calls the probe "a blocking cross-process call that the watchdog cannot otherwise cancel". UIA's client calls in general are not cancelled by `CoCancelCall`: UIA's client waits for its answer on a channel of its own, not in a COM call, so the cancel finds nothing to end ([`uia-facts/nothing-cancels-a-uia-call/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/nothing-cancels-a-uia-call/readme.md)); Verbatim bounds such calls by abandoning the thread too: a reader's worker is abandoned when Core cancels its request because the user left the window, and from then on its call gate refuses every further call into an application, so the stuck call is the last it makes ([verbatim-live](crates/verbatim-live.md), "Workers").

#### Reproduction test

No test reproduces it reliably yet. The collide tool reproduced it in at most a third of trials, which is not enough for a test; a mockapp version would need a window stalled before its first pump (`crates/verbatim-uia/src/probe.rs`, "The judges").

#### Evidence

The kept `conhost_two_windows` failures and the raw probe's proposal, in git at commit e29c8f3a ([experiments/uiahasserversideprovider-says-no-for-a-new-conhost-window-while-another-process-has-an-event-handler/](https://github.com/Neurrone/verbatim/tree/e29c8f3a/experiments/uiahasserversideprovider-says-no-for-a-new-conhost-window-while-another-process-has-an-event-handler)); experiments `e37`, `e38` and `e39` are the recorded results of [uia-facts/uiahasserversideprovider-says-no-for-a-new-conhost-window-while-another-process-has-an-event-handler/](https://github.com/Neurrone/verbatim/blob/e29c8f3a/uia-facts/uiahasserversideprovider-says-no-for-a-new-conhost-window-while-another-process-has-an-event-handler/readme.md), in git at commit e29c8f3a, whose program probes new console windows beside another process's handler, and of [`uia-facts/the-raw-probe-answers-0x10000-for-a-window-with-a-uia-provider/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/the-raw-probe-answers-0x10000-for-a-window-with-a-uia-provider/readme.md); NVDA commit [961db0e66](https://github.com/nvaccess/nvda/commit/961db0e66cdb079144d49ca4b8b505a3a65741d3) ([NVDA #20170](https://github.com/nvaccess/nvda/pull/20170)).

### A hung window named in a system focus event holds a process's UIA events

Cause: UIA's focus tracking runs on the client process's event worker, which every other event waits behind; two client objects in a process were seen sharing that worker, and one per process is inferred ([UI Automation, events into the client](../explanation/windows/uia.md#events-into-the-client)).

#### Trigger

A process holds any UIA focus registration: a desktop-wide focus handler, or a focus event in an event handler group scoped to one window, even another application's. A focus WinEvent then names a window that does not answer UIA in time: one not answering messages, tested with mockapp's comctl32 tree view stalled on its window thread, or one that answers messages but whose provider answers slowly, tested with mockapp's MSAA and UIA backends answering every provider call 1 or 3 seconds late (`q3`).

#### Symptoms

That process's UIA event delivery waits, every application's events and not only focus, until the window answers or UIA gives up, and then the held events arrive; the one exception is below. UIA's client runs a process's event work on one work-item thread (`WorkItemQueue`), which its I/O thread creates when the first event arrives; the process's first registration, or the element lookup before it, starts UIA's WinEvent thread (`WinEventManager::ThreadProc`), the I/O thread (`OverlappedIOManager`) and a `NavigationHelperProxyOneCore` thread (`threads_name`, `threads_desk`). For the focus WinEvent, UIA's focus tracking (`FocusTracker::HandleFocusChange`) runs on the work-item thread and makes these calls to the window in turn, each waiting the connection timeout, while every other event waits behind it in the queue (`h1_base`, `h2_base`; the calls verified with cdb in `calls_focus`):

- `SendMessageTimeoutW(hwnd, WM_GETOBJECT, wParam, UiaRootObjectId, SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT, connection timeout)`, from `HwndUtils::SendWmGetObject` under `ProviderEntryPoint::GetNativeUiaNode`;
- only when that finds no provider of the window's own, `SendMessageTimeoutW(hwnd, RegisterWindowMessageW("UiaServerConnection_HookMessage"), 0, lParam, 0, connection timeout)`, from `PerformOperationOnHwndThread` under `ProviderEntryPoint::GetProxyUiaNode` and `UiaNodeFactory::InProcProxyFromHwnd`. Windows assigns the registered message's number when it is first registered, so it is not fixed: 0xC1AA in `calls_reg` on 2026-11-01, 0xC199 in `h2_base` on 2026-10-18.

What bounds the hold, and who meets it:

- The hold is twice the connection timeout per focus WinEvent, or until the window answers if sooner: 812 ms with the connection timeout at 500 ms; 3,806 to 3,821 ms at the default 2,000 ms; with 10,000 ms, 7,773 ms in an 8-second stall and 19,767 ms in a 20-second stall, each the end of the stall (`h3_*`).
- Once Windows has marked the window hung the hold is one connection timeout: on a real, unlocked desktop, 1,803 to 1,981 ms at 2,000 ms for a focus WinEvent 6.5 seconds into the stall, against 3,980 to 4,166 ms before the window was marked (`h7_*`). In uia-facts' provider program the same WinEvent 6.5 seconds in was held 2,541 to 2,589 ms, one 8.5 seconds in 2,003 to 2,014 ms, and one raised as soon as Windows marked the window one wait in 7 of 12 runs (2,002 to 2,016 ms) and two waits in 5 (4,015 to 4,023 ms), whatever the client settings ([`uia-facts/a-hung-window-named-in-a-system-focus-event-holds-a-processs-uia-events/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-hung-window-named-in-a-system-focus-event-holds-a-processs-uia-events/readme.md)). Windows marked a stalled window hung and showed its ghost window between 2 and 6.5 seconds into the stall (`h7_alttab_to_early`, `ghost`), which fits the 5 seconds Microsoft documents for `IsHungAppWindow`.
- A window that answers messages but whose provider is slow holds the same way: 3,800 to 6,817 ms at 2,000 ms (`q3`). An application raising its own focus while its provider was slow held up to 3,827 ms in some runs and nothing in others.
- Each focus WinEvent naming the hung window pays the full wait again: three held 5,814 ms at 1,000 ms, one held 1,824 ms.
- Each client object in the process that holds a focus registration runs its own focus tracking on the same thread: two client objects with a desktop handler each made four calls (1,820 ms at 500 ms).
- With the connection timeout at 10 seconds, a 15-second stall held 14,800 ms (E-hung-proxy), and a name change at a desktop-wide registration in the held process was delivered once the hold ended, with both windows shown (uia-facts' `desk-wide`).
- Verbatim's listener is held like any client. Verbatim sets the connection timeout to UIA's default 2 seconds (`UIA_CONNECTION_TIMEOUT`), so its hold is about 4 seconds per focus WinEvent; once Windows has marked the window hung it is 2 to 2.6 seconds, or up to two waits, about 4 seconds, for a focus WinEvent raised around the moment Windows marks the window. A UIA notification from another application reached the running listener 3,804 to 3,827 ms late with a new tree view mockapp stalled (`states`), and 3,815 to 3,829 ms late on the unlocked desktop (`both`); with a tree view mockapp that had run all evening under Verbatim, 7,821 to 7,834 ms late, and why that hold was twice as long is not known (`states`).

The exception: UIA raises focus for a newly opened or shown window, such as a menu's popup, on a thread-pool thread (`ClientEventManager::OpenShowWinEventCallbackThreadProc`, then `EventManager::AssociateWithRecord` and `RaiseLocalEvent`), and that focus is not held. In the same hold that kept another application's notification from the listener for 3.8 seconds, Notepad's File menu focus reached it 26 to 112 ms after Alt+F (`both`); in a stand-in client the menu's focus events arrived on a thread-pool thread while the work-item thread was held, and the next focus within the open menu, after Down, waited for the work-item thread with the name changes (`route1`, `route2`). So focus moving within an existing window, name changes and notifications are held. That route delivered 54 and 64 focus events to the stand-in's handler for one menu opening. An earlier series, which timed only the speech of Alt+F, 126 to 170 ms into the hold, seemed to show the listener unaffected because every focus it timed took that route (`altf`).

#### Not affected

- A name-change WinEvent for the hung window held nothing (2 to 3 ms); only the focus WinEvent triggers it (`e_hung_cause`), also in a process with a desktop-wide name-change registration and a cache request (`q1`).
- Alt+Tab away from a hung window, or back to it, held nothing (1 to 2 ms, `h7_alttab*`).
- A process with no focus registration of any kind: another application's name change arrived in 1 ms during the same stall (`e_hung_cause`; P4's `N_B`, 1 ms; in `e_cross`, a stand-in outpost's name and text events 0 to 1 ms).
- A hung application that no focus WinEvent names delays nothing (E-hung-proxy, 0 ms).
- Explicit reads on other threads of the held process: 1 ms throughout (E-hung-proxy).
- The held process's MSAA WinEvent hooks keep delivering: 0 ms (`e_cross`).
- A server-side provider held while raising its own event holds only its own events (E-delivery).

#### Workarounds that worked

- Verbatim's choice: only the listener holds a UIA focus registration; outposts hold none, so a hung window holds only the listener's UIA events (focus, element selected, menu opened and notifications, except Notepad's newly opened menu's focus, though a Win32 popup menu's focus was held), and every outpost's UIA events, explicit reads and MSAA hooks keep working (`e_cross`). While it lasts, UIA focus within an existing window is not announced, as in NVDA; announcing from MSAA meanwhile was considered and rejected by Dickson (2026-10-10), because live checks showed MSAA could stand in for only some UIA focus changes and would sound different.
- A shorter connection timeout bounds the hold, at two costs: it is one value for the whole process, so it also shortens every read there (see "The connection timeout applies to the whole process"); and a focus change in a window that stays busy past both of UIA's waits for it, each one connection timeout, is dropped, never delivered. In `h6_*`, an MSAA mockapp raised its focus from inside a 3-second stall: at 10,000 ms it arrived 3,003 ms into the stall, and at 500 ms and the default 2,000 ms it had not arrived 8 seconds after the stall began. A stall shorter than UIA's two waits together depends on the application: in a stall 1.5 times the connection timeout, `h6`'s 3 seconds at 2,000 ms, mockapp's focus was dropped, and the uia-facts provider program's MSAA window's, in 1.5 seconds at 1,000 ms, arrived as its stall ended ([`uia-facts/a-focus-change-in-a-window-busy-past-both-of-uias-waits-is-dropped/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-focus-change-in-a-window-busy-past-both-of-uias-waits-is-dropped/readme.md)).
- Emptying the client's proxy factory mapping (`ClearTable`) removes the second call and halves the hold (1,812 ms), but leaves that client with no proxies for any Win32 window, so it is not used.

#### Workarounds that didn't work

- Removing only the focus entries from the proxy factory mapping: 14,789 ms against 14,801 ms (`e_mapping`, `e_hung_cause`). The mapping maps focus only for `SysListView32`, so the tree view's entry was never involved; the cause is UIA's focus tracking, not the mapping.
- The transaction timeout: 3,810 ms at 500 ms (`h3_tto500`). The first measurement's "both timeouts at 1 second", identical at 14,803 ms, had been undone by a later client creation that set 10 seconds for the whole process.
- A separate client object for focus, on the same thread or a thread of its own (815 to 819 ms at 500 ms, the same as one object); a separate client object for other events (there is still one queue thread).
- A single-threaded apartment (3,809 ms); `ConnectionRecoveryBehavior` on or off (3,818 and 3,821 ms); `CoalesceEvents` on or off (3,814 and 3,819 ms); an empty cache request (3,806 ms); a group-scoped focus registration in place of the desktop handler (3,809 ms).
- The older `CUIAutomation` coclass: its second call waited until the window answered, and its objects have no `IUIAutomation2`, so its timeout cannot be set at all (`h2_cui`).
- `SMTO_ABORTIFHUNG` does nothing until Windows marks the window hung, which it had not done within the first 2 s on a real desktop (`h7_alttab_to_early`). Once the window is marked, the hold is one connection timeout (`h7_hung`), which fits the first call returning at once and the second, with flags 0, still waiting; no trace shows it.

#### NVDA

NVDA is inferred to meet it: it is one process with a desktop-wide focus registration and its focus mapping left on ([ADR 0001: Focus](adr/0001-focus.md), "Who reads a UI Automation focus"). No NVDA capture or issue records it.

#### Reproduction test

No test reproduces the hold, its absence in a process with no focus registration, Verbatim's workaround, or the dropped focus of `h6`: each would have to wait for evidence that UIA's two messages have reached the hung window, which needs a mockapp stall that names the messages it is sent, and mockapp has none. `a_provider_held_raising_its_event_holds_only_its_own_events`, in legacy:crates/mockapp/tests/uia_bugs/a_hung_window_named_in_a_system_focus_event_holds_a_processs_uia_events.rs, shows E-delivery's case under "Not affected", holding mockapp's provider in its call rather than stalling its thread; it passed 20 of 20 runs. The fact binary in [`uia-facts/a-hung-window-named-in-a-system-focus-event-holds-a-processs-uia-events/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-hung-window-named-in-a-system-focus-event-holds-a-processs-uia-events/readme.md) reproduces the hold, using a stall that logs the messages it is sent: its bounds, who is held, the client variants, and, on the unlocked desktop, the marking. Programs of their own, sharing its scene, reproduce the rest: [`uia-facts/a-process-with-no-uia-focus-registration-is-not-held-by-a-hung-window/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-process-with-no-uia-focus-registration-is-not-held-by-a-hung-window/readme.md) the outpost stand-in, not held; [`uia-facts/a-focus-change-in-a-window-busy-past-both-of-uias-waits-is-dropped/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-focus-change-in-a-window-busy-past-both-of-uias-waits-is-dropped/readme.md) the dropped focus of `h6`. The program that reproduces the open-and-show route on the unlocked desktop is in git at commit e29c8f3a ([uia-facts/focus-for-a-newly-opened-or-shown-window-is-not-held/](https://github.com/Neurrone/verbatim/blob/e29c8f3a/uia-facts/focus-for-a-newly-opened-or-shown-window-is-not-held/readme.md)).

#### Evidence

[`uia-facts/a-hung-window-named-in-a-system-focus-event-holds-a-processs-uia-events/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-hung-window-named-in-a-system-focus-event-holds-a-processs-uia-events/readme.md): `h3`, `h7`, P4, `q1`, `q3`, `states`, `both`, `altf` and `ghost`, and the October experiments E-delivery, E-hung-proxy, `e_mapping`, `e_hung_cause` and `e_cross`, whose code is in git at commit b0a1989; [`uia-facts/a-focus-change-in-a-window-busy-past-both-of-uias-waits-is-dropped/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-focus-change-in-a-window-busy-past-both-of-uias-waits-is-dropped/readme.md): `h6`; [uia-facts/uias-client-threads-and-focus-tracking-calls/](https://github.com/Neurrone/verbatim/blob/e29c8f3a/uia-facts/uias-client-threads-and-focus-tracking-calls/readme.md), in git at commit e29c8f3a, a debugger guide with the traces of `h1`, `h2`, `calls_reg`, `calls_focus`, `threads_name`, `threads_desk`, `route1` and `route2`; [ADR 0001: Focus](adr/0001-focus.md), "Who reads a UI Automation focus", for the decision taken from them.

### A flood of UIA events from one application stops all of a process's UIA events

Cause: every handler of a client process is called from its event worker, so one application's backlog holds them all; that the worker is one per process is inferred ([UI Automation, events into the client](../explanation/windows/uia.md#events-into-the-client)).

#### Trigger

One application raises UIA events at about 10,000 a second, name changes with event coalescing on or off, or text changed events with coalescing off, while a client process holds registrations for them. Tested with mockapp's `flood` command and a client that registers for the flooding application's name and text changes and another application's name changes, on one client object, with handlers that only copy and queue (`q2`, `q2long`).

#### Symptoms

After the first 83 to 110 events, delivered within about the first 110 ms, the process's UIA work-item thread delivers no further event to any of its handlers, the other application's included, and uses one processor core continuously: 90 seconds after a 3-second flood it had delivered none of the 349 name changes the other application raised meanwhile, and its processor time had grown by about 2 seconds every 2 seconds throughout (`q2long`, coalescing on; with coalescing off the 9 probes made before the run was cut short were not delivered either).

Below that rate the queue drains, at a cost to every other application's events in the process. At 1,000 name changes a second the other application's name changes in the same process were delayed 16 ms at the median (at most 43) with coalescing off and 41 ms (at most 100) with it on, against 1.8 and 3.8 ms for text changes at the same rate; at 2,000 to 5,000 a second, with coalescing on, every one of its events was delivered, and mockapp's flooding application's last event arrived 2.9 to 10.4 seconds after the flood ended (`q2`, `q2_thr`, the deliveries counted). At 2,000 a second the provider program's flood behaved the same; at 5,000 a second it stopped its client, which heard 272 to 279 of 15,000. At 100 a second nothing was delayed (1.2 to 1.4 ms).

A thread dump about 2 seconds after the flood, one with coalescing on and one with it off, caught the work-item thread in `WorkItemQueue::GetDuplicatedEventWorkItemCount`, `SavedEvent::GetWorkItemInfo`, `ProtobufHelper::GetEventArgs`, decoding a saved event's arguments (`q2long`). That this count decodes every queued event at each dequeue, so that the work grows with the square of the backlog, is inferred from the function names and the processor time, not shown.

#### Not affected

- Another process's handlers: with the other application's registration in a second client process, its name changes arrived in 1.4 to 1.8 ms at the median at every rate, while the flooded process stopped (`q2`, layout two).
- Text changed events at about 10,000 a second with coalescing on did not stop the thread in the one run of each layout: 2,529 and 2,641 of 30,000 delivered (`q2`).

#### Workarounds that worked

- Holding the flooding application's registrations in a process of their own, as above. Verbatim's choice: each application's event registrations are held by its own outpost (`books/dev/src/explanation/architecture.md`, D9), so a flood is inferred to stop only that application's outpost; the listener's desktop-wide registrations, focus, element selected, menu opened and notifications, are inferred to be exposed to a flood of those events from any application. Neither is measured.

#### Workarounds that didn't work

- Event coalescing (`IUIAutomation6::CoalesceEvents`) on: name changes stopped the thread with it on as with it off (`q2`, `q2long`).

#### NVDA

NVDA is one process holding UIA registrations for every application, so it is inferred to lose all its UIA events to such a flood; whether the reports below share this cause is not established, but they match its symptoms. [NVDA #11002](https://github.com/nvaccess/nvda/issues/11002) (2020): with UIA in the Windows console, printing in a loop made every UIA application inaccessible until NVDA was restarted; the reporter had also tried turning off coalescing and connection recovery. [NVDA #14888](https://github.com/nvaccess/nvda/pull/14888), merged on 2023-11-27, moved NVDA's UIA event handlers into C++, storing events for its main thread and merging duplicates, because a flood such as a console's text changes could make NVDA seem frozen or stop its UIA focus tracking. [NVDA #15850](https://github.com/nvaccess/nvda/issues/15850) (2023-11-28), "not fixed by #14888": large output in a console stopped all UIA in NVDA for one to five minutes. [NVDA #17602](https://github.com/nvaccess/nvda/issues/17602) (2025): busy web pages in Chrome, with NVDA's enhanced UIA event processing, broke focus tracking system-wide.

#### Reproduction test

No test reproduces it: it takes 90 seconds. mockapp's `flood` command (cb90020e) raises the flood; `uia_flood_raises_each_name_change` in legacy:crates/mockapp/tests/events.rs tests only the command. The fact binary in [`uia-facts/a-flood-of-uia-events-from-one-application-stops-all-of-a-processs-uia-events/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-flood-of-uia-events-from-one-application-stops-all-of-a-processs-uia-events/readme.md) reproduces it.

#### Evidence

[`uia-facts/a-flood-of-uia-events-from-one-application-stops-all-of-a-processs-uia-events/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-flood-of-uia-events-from-one-application-stops-all-of-a-processs-uia-events/readme.md): experiments `q2`, `q2_thr` and `q2long`, their outputs and logs, and the two thread dumps, with the binary that judges them.

### The connection timeout applies to the whole process

Cause: both timeouts are settings of the client process's UIA, not of a client object ([UI Automation, timeouts and cancelling](../explanation/windows/uia.md#timeouts-and-cancelling)).

#### Trigger

Any client object in a process sets `IUIAutomation2::ConnectionTimeout`.

#### Symptoms

The value applies to every client object in the process, and the most recent setting by any of them wins. An explicit read on a client object that had set 500 ms waited 10,013 ms after another client object in the process set 10,000 ms; the reverse case waited 508 ms (`h5_*`). A client object created later that sets nothing does not reset it. The transaction timeout behaves the same: a client set both to 1,000 ms, and a client created earlier on another thread then read 1,000 and 1,000, where it had read 10,000 and 20,000 before (E1).

So one client that sets a long timeout lengthens every other client's waits: a client creation that set 10 seconds explained a 10-second `GetFocusedElement` in File Explorer (E1).

#### Not affected

Not measured across processes; each process has its own value (inferred from the per-process results above).

#### Workarounds that worked

- Verbatim's choice: both timeouts are set once per process, to `UIA_CONNECTION_TIMEOUT` (2 seconds) and `UIA_TRANSACTION_TIMEOUT` (10 seconds), during UIA's first-time setup in `crates/verbatim-uia/src/client.rs`, and nothing else sets them. Tests that need a different value change it for the whole test process, which runs that test alone (mockapp's runner gives each test a process of its own, legacy:crates/mockapp/tests/common/harness.rs).

#### Workarounds that didn't work

- A shorter timeout per client or per call: any other client's setting replaces it (E1).

#### NVDA

NVDA leaves UIA's defaults, setting neither timeout in its source, so it does not meet this.

#### Reproduction test

These are in legacy:crates/mockapp/tests/uia_bugs/the_connection_timeout_applies_to_the_whole_process.rs; each passed 20 of 20 runs:

- `timeouts_set_through_one_client_are_read_by_another` reproduces E1: both timeouts set through one client are what a client made before, on another thread, reads.
- No test reproduces `h5`'s waits, a call on one client waiting the connection timeout another client set last: Dickson decided (2026-10-19) not to keep tests for them in this milestone. The fact binary in [`uia-facts/the-connection-timeout-applies-to-the-whole-process/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/the-connection-timeout-applies-to-the-whole-process/readme.md) times them.
- `the_first_client_in_a_process_has_verbatims_timeouts` and `making_a_client_keeps_the_timeouts_another_set` show that Verbatim's workaround holds. With the setup's setting removed, the first failed 20 of 20 runs, reading UIA's defaults of 2,000 and 20,000 ms; with client creation setting the timeouts as well, the second failed 20 of 20.

#### Evidence

[`uia-facts/the-connection-timeout-applies-to-the-whole-process/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/the-connection-timeout-applies-to-the-whole-process/readme.md): E1 and `h5`, their figures and the binary that reproduces `h5`; [ADR 0001: Focus](adr/0001-focus.md), "Time limits".

### Desktop-wide focus handlers in a second process deliver late

#### Trigger

Two or more processes each hold a desktop-wide `AddFocusChangedEventHandler`, and focus changes come from a window UIA proxies (mockapp's MSAA backend, a focus every 150 ms).

#### Symptoms

In most runs one process receives the focus events on time and every other process late, not always the first to register. With one process, at most 9 to 10 ms after the raise; with two, the second process at most 682 and 1,112 ms (two runs of two); with four, 670 to 2,677 ms for processes 2 to 4 (`p2c`, two runs of two). At a 500 ms pace the late processes showed waits of about 1,000, 1,500 and 2,000 ms, and some events had not arrived 0.5 s after the last raise (`p2b`); P2b's script, rerun five times at its commit on 2026-11-06, met that in 4 runs, and in the fourth (`p2b_rerun4.out`) two processes were on time. The cause is not known.

#### Not affected

The same number of handlers in one process were never late: 2 and 4 handlers, at most 9 to 11 ms.

#### Workarounds that worked

None was tried. Verbatim holds a desktop-wide focus handler in the listener only, so it is inferred not to meet this with itself; beside another screen reader, which holds one too, it is inferred to be exposed.

#### Workarounds that didn't work

None was tried.

#### NVDA

Not known. Whether it happens with a real Win32 application is not shown: focus WinEvents raised for a real window without the keyboard focus reached no desktop-wide handler at all (`p2d_real_win32.py`), so the real-application case needs real keyboard focus.

#### Reproduction test

No test reproduces it. The fact program that judges P2c's late processes as rates of runs and reproduces P2d is in git at commit e29c8f3a, since nothing in Verbatim rests on the fault ([uia-facts/desktop-wide-focus-handlers-in-a-second-process-deliver-late/](https://github.com/Neurrone/verbatim/blob/e29c8f3a/uia-facts/desktop-wide-focus-handlers-in-a-second-process-deliver-late/readme.md)).

#### Evidence

[uia-facts/desktop-wide-focus-handlers-in-a-second-process-deliver-late/](https://github.com/Neurrone/verbatim/blob/e29c8f3a/uia-facts/desktop-wide-focus-handlers-in-a-second-process-deliver-late/readme.md), in git at commit e29c8f3a: experiment P2's delivery timings, `p2b`, `p2c` and `p2d`, with the program that reproduces them.

### A new process's focus events reach the desktop-wide handler late or not at all

#### Trigger

A newly started application, a File Explorer folder window in its own process or the Settings app, moves its focus while a desktop-wide `AddFocusChangedEventHandler` is registered in another process, Verbatim's listener.

#### Symptoms

The listener's `WinEvent` hook sees the focus move, and UI Automation delivers the matching focus events late, or none of them: none of a new folder window's items, or none of its first 50 to 130, in some `measure_repeat_explorer` runs (`books/dev/src/explanation/design/listener-without-connections.md`, decision 2, risk 2); in `settings_system_page`, the `CoreWindow`'s focus `WinEvent`s (object ids -4 and 205) with no UIA focus in 14.5 seconds, where it usually follows within 1 to 35 ms. Delivered late, the events can arrive in a burst after their elements are gone, and every call on them fails with `UIA_E_ELEMENTNOTAVAILABLE` (risk 13). The cause is not known in general. In one case it is shown: in an `explorer_folder_window` run on 2026-11-07, a cold `explorer.exe` start brought its frame in front 2.7 seconds after the window opened, and UI Automation's own focus tracking for the frame's focus `WinEvent` held every UI Automation event delivered to the listener, from any process, for about 4.7 seconds ("A hung window named in a system focus event holds a process's UIA events"); the folder's focus arrived late by that hold.

#### Not affected

Not established. In steady state a UIA focus follows its `WinEvent` in the same millisecond at the median in File Explorer, but a running process was affected too: the first folder window of `measure_focus_explorer` had its UIA focus about a second after its `WinEvent` focus each time it took the focus back after a new window closed.

#### Workarounds that worked

None is kept: Verbatim speaks a focus UI Automation delivers late when it comes, and loses one it never delivers, as NVDA does. No recovery waits for the missing focus or reads it in its place.

#### Workarounds that didn't work

An early connection to the new window from another process (decision 2's `watchnew` runs) did not prevent the burst; an outpost's connection at its first sight of the window lowered its rate without removing it.

#### NVDA

By its source, NVDA loses these focuses: it drops a `WinEvent` focus in a native UIA window and a UIA focus whose element has no window (NVDA's `IAccessibleHandler/__init__.py` 577 and `UIAHandler/__init__.py` 887 and 1535 to 1537). Not captured.

#### Reproduction test

None: the fault does not reproduce reliably, and no mockapp simulation is built for such a fault. No recovery is kept: a focus UI Automation delivers late is spoken when it comes, and one it never delivers is lost, as in NVDA. The fact program that counts late and missing focus over 11 starts of the provider program, a tree it controls, on the unlocked desktop, and met none, is in git at commit e29c8f3a ([uia-facts/a-new-processs-focus-events-reach-the-desktop-wide-handler-late-or-not-at-all/](https://github.com/Neurrone/verbatim/blob/e29c8f3a/uia-facts/a-new-processs-focus-events-reach-the-desktop-wide-handler-late-or-not-at-all/readme.md)).

#### Evidence

None is kept in the repository; the fault was met in the end-to-end scenarios `measure_repeat_explorer`, `measure_focus_explorer` and `settings_system_page` (`books/dev/src/explanation/design/listener-without-connections.md`, decision 2, risks 2 and 13).

### A registration that times out reports success

#### Trigger

`AddEventHandlerGroup` on a window whose provider does not answer, because a provider call is held (in `FragmentRoot`) or the window thread takes no message (a stall), with a timeout shorter than the hold: the transaction timeout at 1 second in E-TT. In the test below, the registration's wait followed the connection timeout instead: 540 to 549 ms with the connection timeout at 500 ms and the transaction timeout at 5,000 ms, and 5,453 to 5,504 ms the other way round. A group holding UIA's focus event, registered during a stall, also returns after the connection timeout, whatever the transaction timeout: 532 to 551 ms at 500 ms, 2,190 to 2,226 ms at 2,000 ms, and 5,514 to 5,541 ms at 5,000 ms (e57).

#### Symptoms

The registration returned success after 1,089 ms, though the provider never answered (E-TT).

Such a registration delivers nothing until about 2 seconds after its call returned (1,981 to 2,001 ms), or until the stall ends if that is later, and then delivers every event raised. An event raised after the stall has ended but before that point is lost: in uia-facts' program it was not delivered, late or otherwise, by the end of the watch, 0.5 seconds after the last event raised and about 0.7 seconds after the gap. The point follows neither the connection timeout (500 and 2,000 ms) nor the transaction timeout (500 and 5,000 ms), and the next event raised does not bring it forward. A registration made in a second process behaves the same as one made in the test's own process. These figures come from e57, 180 trials, and its run on 2026-11-05 (7 of 7); uia-facts' fact program reproduces each of them (2026-11-05). The gap comes from the client's connection recovery, which Verbatim's client turns on as NVDA's does: with the same registration and stall and recovery off, every event raised from the stall's end was heard (uia-facts' fact program, 3 of 3, 2026-11-05).

The registration's own request waits for the stalled thread and runs as the stall ends: a provider that is told of registrations (`IRawElementProviderAdviseEvents`) was advised of it then, once, and no second advise came (e58, 10 trials). With no event raised, nothing reached the application in the 3 seconds after the stall's end: no advise, provider call, sent message or posted message (uia-facts' fact program, which watches 3 seconds; e58, 5 trials, watched 6). With a focus event raised every 100 ms, the registration began to deliver about 2 seconds after its call returned, and the events raised in the gap reached the application's UIA side, which made provider calls after each one (e58, 5 trials; uia-facts' fact program, 3 of 3). That those events are then lost in the registering client is inferred, not observed: nothing on the client's receiving side was watched, and state kept per client process in the application's UIA side would fit the same results.

The gap silences every registration the registering process has on that window, including one made before the stall on another client object, which loses the same events. A registration on another window in the same process, and one on the same window in another process, hear every event (e58, 5 trials).

During the gap, `RemoveEventHandlerGroup` on the registration fails at once with `UIA_E_TIMEOUT` and leaves it in place: its handler is not freed, and the registration delivers once the gap ends. Removed once it has delivered an event, it is removed at once and its handler released (e58, 5 trials each; uia-facts' fact program, [`uia-facts/a-timed-out-registration-silences-its-process-on-that-window/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-timed-out-registration-silences-its-process-on-that-window/readme.md)).

#### Not affected

Single reads under the same timeout fail as expected: `CurrentName` after 1,095 ms and `CurrentHasKeyboardFocus` after 1,092 ms, each with `UIA_E_TIMEOUT` (E-TT), with connection recovery off. With it on, as Verbatim's client has it, the first read still waits the timeout, but a read made right after one into the same application timed out fails at once, in 0.1 ms, from another thread and through another client object of the process alike, and reads go on failing at once until about 2 seconds after the application answers again (2,002 to 2,005 ms with a read every 10 ms) ([`uia-facts/a-call-waits-its-timeout-from-its-own-start/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-call-waits-its-timeout-from-its-own-start/readme.md), 2026-11-05 and 2026-11-06).

#### Workarounds that worked

None is built. With the outposts' connection timeout at 2 seconds, Verbatim's exposure was measured on new File Explorer windows, which are busy 2.7 to 3.9 seconds as they open: in 20 runs (`measure_repeat_explorer` and `explorer_folder_window`, 10 each, 2026-10-19) the outposts made 3,621 registrations, the longest 32 ms, and 3,602 removals, every one successful (`books/dev/src/explanation/design/listener-without-connections.md`, section 10, step 8), because an outpost registers on an element only once its focus has been read. Proposed: treat a registration that took longer than the timeout as failed and make it again (E-TT), or, for a hand-over of an application's focus, trust a registration only once its first event has arrived. The first leaves the failed registration to remove, and no safe time to remove it is known: a removal during the gap fails and leaves it delivering, nothing marks the gap's end, removal after the gap was tried only once the registration had delivered an event (e58 removed it 3 seconds after the stall's end), and whether a removal retried after `UIA_E_TIMEOUT` succeeds is not tested. Verbatim makes that retry once: a group a move failed to remove is kept and tried again when its registration closes (`Follower::close` in `crates/verbatim-uia/src/subscribe/follower.rs`), since removing every live group is what a close means; its outcome is untested for the same reason, and a failed removal is logged at warn whatever its time, so a group left live and delivering shows at the default level. The second rests on what e57 shows: a registration that timed out does start to deliver, and it loses no event raised after its first delivered one. That first event comes no sooner than about 2 seconds after the registration returned. Until then the registration loses every event raised, so whatever served the window before must go on serving it, and an application that raises no event never confirms the registration. Whether a second registration made after the stall ends delivers at once is not tested.

#### Workarounds that didn't work

None was tried.

#### NVDA

Not known.

#### Reproduction test

`a_group_registered_while_its_provider_is_held_reports_success` in legacy:crates/mockapp/tests/uia_bugs/a_registration_that_times_out_reports_success.rs reproduces it, with both timeouts at 500 ms: the registration returns success while mockapp still holds its provider in `FragmentRoot`. `a_read_while_its_provider_is_held_fails`, beside it, shows the case under "Not affected": a name read, held in `GetPropertyValue`, fails with `UIA_E_TIMEOUT` while mockapp still holds its provider, with the transaction timeout at 500 ms and the connection timeout set longer than the test waits, so the transaction timeout is what bounds a read on a held element (e59). Each passed 20 of 20 runs.

No test reproduces the loss of events raised after the stall. Nothing marks the end of the gap: with no event raised, nothing reached the application in the 3 seconds after the stall's end. So a test cannot wait for evidence that the gap is over, and without that it cannot tell an event lost in the gap from one delivered late. The fact program in [`uia-facts/a-registration-that-times-out-reports-success/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-registration-that-times-out-reports-success/readme.md) reproduces E-TT's registration and e57, and the one in [`uia-facts/a-timed-out-registration-silences-its-process-on-that-window/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-timed-out-registration-silences-its-process-on-that-window/readme.md) e58, one trial per client process, with the client made as Verbatim's is; they show the gap, its reach and the removal as above, and that without connection recovery there is no gap.

#### Evidence

[`uia-facts/a-registration-that-times-out-reports-success/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-registration-that-times-out-reports-success/readme.md): E-TT's registration and e57, their figures and outputs, and a run of the original e57 on 2026-11-05; [`uia-facts/a-timed-out-registration-silences-its-process-on-that-window/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-timed-out-registration-silences-its-process-on-that-window/readme.md): e58's; [ADR 0001: Focus](adr/0001-focus.md), "Time limits".

### A remote operation's keyboard focus read can differ from a plain read

#### Trigger

Windows Terminal raises a focus event for its terminal from its second identity (see "Windows Terminal raises focus from a second runtime identity"), here for a second window opened in its running process, and a client reads the sender's `HasKeyboardFocus` inside a remote operation.

#### Symptoms

Inside the remote operation the sender answered that it had the keyboard focus; a plain property read of the same element answered that it had not, as NVDA's read found 9 ms after it had taken the terminal's focus from its usual identity. The listener took the second identity as a new focus, and "terminal" was said twice (`windows_terminal_two_windows` in each of three runs, `windows_terminal_leave_flood` in one). That the imported element inside the operation is the provider's own and answers for itself, where the plain read is answered otherwise, is inferred, not shown.

#### Not affected

The usual identity's focus read the same both ways in those runs.

#### Workarounds that worked

- Verbatim's choice: the listener's worker, checking a focus event as it is delivered, reads the sender's keyboard focus with a plain property read, as NVDA does (`crates/verbatim-reader-rules-rewrite/src/event/check.rs`, `EventCheck::run`), and tells Core the answer, which drops the focus when it has none; one call more per focus (ab18245e; `books/dev/src/reference/performance.md`).

#### Workarounds that didn't work

None was tried.

#### NVDA

NVDA reads the sender's keyboard focus plainly in `shouldAllowUIAFocusEvent` (live since [NVDA #20764](https://github.com/nvaccess/nvda/pull/20764), from the event's cache before that), and the second identity answered no either way.

#### Reproduction test

No test reproduces it yet; mockapp has no second identity. legacy:crates/mockapp/tests/focus_reports.rs and `call_counts.rs` pin the plain read and its cost.

#### Evidence

[`experiments/windows-terminal-raises-focus-from-a-second-runtime-identity/`](https://github.com/Neurrone/verbatim/blob/main/experiments/windows-terminal-raises-focus-from-a-second-runtime-identity/readme.md); the handler's registration order in [verbatim-uia](crates/verbatim-uia.md), "Event registrations"; commit ab18245e.

### Inside a remote operation, conhost's window has no handle or title

#### Trigger

A remote operation reads the ancestors of a focus in conhost's text area, which has no window of its own, up to conhost's window element (runtime id `[42, hwnd]`).

#### Symptoms

Read inside the operation, the window element has no native window handle and no name; only the client side's window proxy supplies them. The outpost reported the focus with no window, so it was never treated as a terminal, which is decided by the console window's class, and Core ignored it (3f4dbb44); with the handle supplied, the window still had no name, so the outpost took it for layout and dropped it, and only "terminal" was spoken (`conhost_short_output`, 1b2e5420). Whether the fault is conhost's provider's or UIA's is not established.

#### Not affected

- mockapp's window elements, whose root provider names its host (`UiaHostProviderFromHwnd`): UIA merges the host's title and handle into a read inside the provider too (1b2e5420).
- The client side's read of the same window, through the proxy.

#### Workarounds that worked

- Verbatim's choice: the readers read every focus's ancestry by calls, through the client side, so its ancestors come through the window proxy; their remote programs read only a text's steps, never ancestry ([verbatim-live](crates/verbatim-live.md), "Remote programs"). A read of ancestry inside a remote operation, as `verbatim-uia-rops`' focus program makes, reads again through the window's proxy any ancestor that is a window's own element (runtime id `[42, handle]`) read without its handle, one `ElementFromHandleBuildCache`. Without it, such a read in `conhost_two_windows`'s second window reported the terminal with no ancestors, so the window went unannounced; a probe against a real console host showed the operation's window element nameless, with handle 0 and the disabled state, and the proxy's read of it named, with its handle, as the classic walk reads it.

#### Workarounds that didn't work

None was tried.

#### NVDA

NVDA reads the raw-view parent through the proxy (`nvda/source/NVDAObjects/UIA/__init__.py`, lines 2136 to 2141), so it is inferred not to meet it.

#### Reproduction test

No test reproduces it yet: mockapp's provider cannot produce an in-provider window element without its host's properties, and a root with no host provider fails UIA's own search of the window (1b2e5420). The read again is tested by its choice of ancestor (`a_window_element_read_without_its_handle_is_named_by_its_runtime_id` in legacy:crates/verbatim-uia-rops/src/batch/focus.rs). The fact program in [`uia-facts/inside-a-remote-operation-conhosts-window-has-no-handle-or-title/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/inside-a-remote-operation-conhosts-window-has-no-handle-or-title/readme.md) shows the fault in a console host started directly: inside an operation the window element has handle 0 and no name, and the client side's read has both.

#### Evidence

Commits 3f4dbb44 and 1b2e5420.

### A cache request fails while UIA's first-time setup runs on another thread

#### Trigger

In a process where UIA has not been used yet, several threads create clients and build cache requests at once, or one thread calls the provider probe while another builds a cache request.

#### Symptoms

While UIA's first-time setup runs on one thread, `CreateCacheRequest` on another fails with `E_FAIL`. With six threads creating clients at once in a fresh process, five failed nearly every time; it made a mockapp arbitration test fail about one run in five (7c402534). With Verbatim's workaround removed, on 2026-10-18, one fresh process racing from 2 to 16 threads met no failure in about one race in 10 to 30, and the test below, which races six threads in each of four fresh processes, failed 50 of 50 runs with `E_FAIL` (0x80004005).

#### Not affected

A call 50 ms later succeeded, and no call failed once a first client had built a cache request (7c402534).

#### Workarounds that worked

- Verbatim's choice: every client creation and the provider probe first wait for UIA's first-time setup, which creates a client and builds a cache request once, under a lock, on a thread of its own, with COM's multithreaded apartment kept for the life of the process (`ensure_ready` in `crates/verbatim-uia/src/client/setup.rs`).

#### Workarounds that didn't work

None was tried.

#### NVDA

NVDA creates its UIA client on one thread, so it is inferred not to meet it.

#### Reproduction test

`clients_created_at_once_in_a_fresh_process_all_build_cache_requests` in legacy:crates/mockapp/tests/uia_bugs/a_cache_request_fails_while_uias_first_time_setup_runs_on_another_thread.rs shows that the workaround holds: it passed 20 of 20 runs with it, and failed 50 of 50 without it. The fact binary in [`uia-facts/a-cache-request-fails-while-uias-first-time-setup-runs-on-another-thread/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-cache-request-fails-while-uias-first-time-setup-runs-on-another-thread/readme.md) shows the fault itself, with no workaround.

#### Evidence

Commit 7c402534.

### A process that used UIA can hang or crash as it exits

#### Trigger

A process that has connected to UIA providers as a client exits normally, running its DLLs' process-detach code.

#### Symptoms

The process sometimes hangs at full processor use, or crashes with an access violation, after its work is done. It happened in about 1 to 3 percent of runs of the arbitration tests, and failed CI on GitHub's runner. A crash captured under cdb with full page heap ([its transcript](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-process-that-used-uia-can-hang-or-crash-as-it-exits/recorded/providers-alive-fault.txt)) is in `UIAutomationCore.dll`'s own detach code: destroying its global telemetry object (`TelemetryUtility::m_instance`), walking the linked list of the object's per-provider connection records, it faulted destroying the list's head as if it were a record, before anything was freed: the stack runs from the list's `_Freenode` into `AppContainerInfo::~AppContainerInfo` and a `std::basic_string` destructor; the faulting read is at `[rcx-8]`, `rcx` holding the page heap's `0xc0` fill; and the page heap places `rbx` inside the head node that `TelemetryUtility`'s constructor allocated, still allocated. The hang is inferred to be the same walk looping in freed memory; none was captured under cdb.

Each new connection inserts a record into the object's map from a provider's process id to its record, on the thread that connects (`TelemetryUtility::StartConnection`), and UIA's I/O thread erases it when the provider's end of the pipe closes (`TelemetryUtility::CloseConnection`). In the captured child, three client threads were inside `StartConnection` at once; their three inserts left two records on the list, and the next insert, made alone, left the head's back link naming a node off the forward chain, which the destructor's walk then met. Inferred, not captured: that nothing locks the map (from `StartConnection`'s disassembly), that inserts made at once are what corrupt it, and, from the destructor's code, that it clears the next link of the node the head's back link names and frees forward until it meets a null, so that when that node is not on the chain the walk passes the head and goes on through freed memory. Erasing records as providers go is inferred to repair the links in some exits, from an earlier cdb run in which 6 of 150 children had an inconsistent list after the inserts and a consistent one at exit. The records show faults only with three or more client threads each connecting to provider processes of its own, and none in 230 children with two.

#### Not affected

A process that never connected to a provider, whose list stays empty, and one that never makes two connections at once (inferred from the mechanism; the second measured below).

#### Workarounds that worked

- Verbatim's choice: its processes end themselves with `TerminateProcess` once they have shut down, so the detach code never runs: outposts and the listener (`books/dev/src/explanation/architecture.md`, "Containment and ending"), and the mockapp test runner after printing its results (legacy:crates/mockapp/tests/common/harness.rs).
- Making connections one at a time: in uia-facts' `serial` case, each thread holding one lock of the process's while it connected and read, none of 1,050 children faulted, against 8 in 230 with connections made at once. Verbatim does not use it, since it would put one lock across every thread that connects.

#### Workarounds that didn't work

- Releasing every UIA object first: in uia-facts' `clean` case, removing every handler, releasing every UIA object and calling `CoUninitialize` on every thread before an ordinary exit left 5 faults in 120 children in each order of ending the providers, against 8 in 230 with no teardown.
- Waiting after every provider had gone: 12 seconds still left 2 hangs in 100 runs.
- Leaving the providers running through the exit, so no record is erased first: uia-facts' `providers-alive` case left 36 faults in 900 children.
- Fixing UIA's first-time setup race: the arbitration test binary hung in 1 run in 40 before and 1 in 100 after.
- `CoUninitialize`, which does not end UIA's own CoreMessaging thread.

In uia-facts' `candidates`, children connecting from one thread, from two threads to two provider processes, or from six threads to one provider process faulted in none of 230 each, while three, four, six or twelve threads, each connecting to provider processes of its own, faulted in 1 to 5 percent of children, even when each only read a window's name ([`uia-facts/a-process-that-used-uia-can-hang-or-crash-as-it-exits/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-process-that-used-uia-can-hang-or-crash-as-it-exits/readme.md)).

#### NVDA

NVDA exits the same way after releasing its UIA client, so it is inferred to be exposed.

#### Reproduction test

No test reproduces it reliably; at 1 to 3 percent of runs it is not a test.

#### Evidence

Commits 1f69859e and fed532be (2026-10-03), which recorded the fault and made the mockapp test runner end its process without detach code; the debugger guide and records in [`uia-facts/a-process-that-used-uia-can-hang-or-crash-as-it-exits/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-process-that-used-uia-can-hang-or-crash-as-it-exits/readme.md) (2026-11-06), which found what corrupts the list.

## Limitations

These are not faults: UIA works as designed, or as far as is known, but the design rules out something Verbatim would have used.

### Focus events cannot be limited to one application

The documented call is refused: `IUIAutomation::AddAutomationEventHandler` for `UIA_AutomationFocusChangedEventId` on one window fails with `E_INVALIDARG` and UIA's message "Focus events must be registered using IUIAutomation::AddFocusChangedEventHandler" (E-scope; P1, 3 of 3). Two undocumented routes are accepted: the focus event in an event handler group registered on a window's element with `TreeScope_Subtree`, and the core API's `UiaAddEvent` on a window's node. Each delivered that window's provider-raised focus events and no other application's (E-scope; P1, 3 of 3; P5, 2 of 2), but neither received any focus event of a window UIA reads through its proxy, where the desktop-wide handler received both in every run (P1, 3 of 3; P5). So a scoped focus registration cannot serve classic Win32 applications (inferred; confirming it needs a real application with real keyboard focus). Each registered process also adds about 47 to 49 provider calls per focus event, on the application's UI thread (P2; E-cost). Evidence: [`uia-facts/focus-events-cannot-be-limited-to-one-application/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/focus-events-cannot-be-limited-to-one-application/readme.md), experiments E-scope, E-cost, P1, P2 and P5, with the binary that counts P2's provider calls. Tests, in legacy:crates/mockapp/tests/uia_bugs/focus_events_cannot_be_limited_to_one_application.rs, each passing 20 of 20 runs: `a_focus_handler_on_one_window_is_refused`, `a_focus_event_in_a_group_on_one_window_hears_that_applications_focus_alone` and `a_focus_event_in_a_group_on_a_proxied_window_hears_none_of_its_focus`. The core API's route, which Verbatim does not call, is recorded by P5's kept outputs; its test is in git at commit e29c8f3a ([the test file then](https://github.com/Neurrone/verbatim/blob/e29c8f3a/crates/mockapp/tests/uia_bugs/focus_events_cannot_be_limited_to_one_application.rs)). E-cost's and P2's call counts vary from one event to the next, so no test pins them; the binary judges them against 40 to 60.

On a desktop where no window has the keyboard focus, as in mockapp's tests, desktop-wide focus registrations receive only the focus events UIA derives from a WinEvent, and scoped ones receive provider-raised focus (E-scope; P1).

### Elements cannot be passed to another process

`CoMarshalInterface` of an `IUIAutomationElement` with `MSHCTX_LOCAL` succeeded, but `CoUnmarshalInterface` of those bytes in another process failed with `E_FAIL`, in three runs; the free-threaded marshaler's in-process form failed there with `E_UNEXPECTED`. Within the owning process the same bytes gave a working proxy, and an event handler object of Verbatim's own marshaled to the other process worked until a call passed it an element. No route, documented or not, was found for giving another process an event's sender, so the process that receives a UIA event is the only one that can read from its element; this is why the listener judges and reads each focus itself. A sender stays usable in its own process for as long as the provider keeps the element (P3). Evidence: [`uia-facts/elements-cannot-be-passed-to-another-process/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/elements-cannot-be-passed-to-another-process/readme.md), experiments E-marshal and P3, with the binary that reads a kept sender 28 seconds after its event. Tests, in legacy:crates/mockapp/tests/uia_bugs/elements_cannot_be_passed_to_another_process.rs, each passing 20 of 20 runs: `an_element_marshaled_for_another_process_cannot_be_unmarshaled_there`, `an_element_marshaled_for_another_apartment_cannot_be_unmarshaled_in_another_process`, `an_object_passed_to_another_process_works_until_a_call_passes_it_an_element` and `a_kept_sender_is_read_live_until_its_provider_removes_it`, which pins P3's removal and exit; the binary reads a kept sender 0.6 and 28 seconds after its event.

### Ancestors cannot be cached or listened to

An event registration scoped to an element's ancestors alone (`TreeScope_Ancestors` or `TreeScope_Parent`) receives no ancestor's events, and adding the ancestors to an element's own scope hears nothing beyond what the element's scope alone hears. In uia-facts' provider program, registrations on a node with parent or ancestors scope, with or without the element, heard neither its parent's nor the root's name change, made as an event handler group and directly; in a tree view of that program whose item had the keyboard focus, registrations on the focused item with element and ancestors scope (NVDA's), element scope alone (Verbatim's) and ancestors scope heard none of the tree view's name changes, while UIA read the item's parent as the tree view. On Windows 11's taskbar, a registration on the clock button's child with ancestors scope alone never heard the button's name change, while registrations on the child with element scope alone and with element and ancestors scope heard it in the same minutes: the element and ancestors registration in 11 of 12 minutes recorded, and in each of the 10 minutes watched beside the element registration, both heard it. So NVDA's scope and Verbatim's hear the same ([`uia-facts/ancestors-cannot-be-cached-or-listened-to/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/ancestors-cannot-be-cached-or-listened-to/readme.md)). Microsoft's documentation of [`IUIAutomationCacheRequest::TreeScope`](https://learn.microsoft.com/en-us/windows/win32/api/uiautomationclient/nf-uiautomationclient-iuiautomationcacherequest-get_treescope) also excludes the parent and ancestors from a cache request, so an element's ancestors are read by a walk or a remote operation; Verbatim has not tested that restriction itself.

### A timeout bounds each request and window message, not an operation

Cause: each request and window message an operation makes waits on its own bound in turn, one of its window messages on the connection timeout in force when its start element was fetched ([UI Automation, timeouts and cancelling](../explanation/windows/uia.md#timeouts-and-cancelling)).

A search waits for each of its requests and window messages in turn, each on its own bound, and re-sends nothing ([UI Automation, timeouts and cancelling](../explanation/windows/uia.md#timeouts-and-cancelling); [`uia-facts/a-timeout-bounds-each-request-and-window-message-not-an-operation/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-timeout-bounds-each-request-and-window-message-not-an-operation/readme.md)). In E-TT, with both timeouts at 1 second set for the call and mockapp holding the search's first provider call, a `FindFirstBuildCache` over a window's descendants failed with `UIA_E_TIMEOUT` after 13,208 ms (13,195 to 13,211 ms in later runs, 13,196 to 13,220 ms against uia-facts' provider program on 2026-11-05), four waits on their own bounds, one of them the connection timeout in force when the root was fetched (10 seconds at that commit), not the 1 second set for the call. Single reads under the same hold failed after 1,082 to 1,095 ms (E-TT; [`uia-facts/a-call-waits-its-timeout-from-its-own-start/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-call-waits-its-timeout-from-its-own-start/readme.md), its `waits` case). Queued behind another client's held name read, a `FindFirst` failed after one wait, 1,083 to 1,106 ms: its first request, the root's runtime id read again, timed out, and that failure ends a search. With mockapp's window thread stalled so that it took no message, both timeouts set to the same value before the root's fetch, and connection recovery on (the test removed in 31d462fc), the search made the first three waits and failed without sending the `Find` at 100, 200 and 500 ms (332, 618 and 1,545 ms), and sent and waited for it at 1,000 ms (4,207 to 4,209 ms); with recovery on, the `Find` was sent only when the waits before it ended 3.1 seconds or more after the search began, and why is not known. A remote operation is one transaction, so the timeout bounds it as a whole (`a_stalled_provider_holds_execute_until_the_transaction_timeout` in legacy:crates/mockapp/tests/remote_ops.rs). An operation made of many calls has no bound of its own: the outpost's program it runs in has no deadline, Core stops waiting for its request at the request's due time, and its worker is abandoned only when Core cancels the request because the foreground moved away (`crates/verbatim-reader-rules-rewrite/src/reader.rs`, `Reader::cancel`). No test shows it: Dickson decided (2026-10-19) not to keep tests for this limitation in this milestone. The fact binary in [`uia-facts/a-timeout-bounds-each-request-and-window-message-not-an-operation/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-timeout-bounds-each-request-and-window-message-not-an-operation/readme.md) reproduces E-TT's search, its four waits with a 3-second fetch timeout, the queued search and the stall sweep; [`uia-facts/a-call-waits-its-timeout-from-its-own-start/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-call-waits-its-timeout-from-its-own-start/readme.md), its `waits` case, reproduces E3's held reads.

## Applications

Faults in applications' providers rather than in UIA, which Verbatim or NVDA has had to handle.

### File Explorer reuses a destroyed element's runtime ID

#### Trigger

Going back from a subfolder in File Explorer.

#### Symptoms

A new element took the runtime id of one File Explorer had destroyed: the parent folder's item Inner took the runtime id of the subfolder's item delta.txt. The outpost mapped it to delta.txt's node, Core took the focus for the one it already had and stayed silent, and the selection that followed spoke only "selected" (c67806c5). Of 100 items shown on going into a folder and back, 29 had a destroyed item's runtime id, and 47 in a run that kept references to the items. `CompareElements` says the two are the same element.

#### Not affected

A read of the destroyed element fails as unavailable, and never answers for the new one (77 of 77).

#### Workarounds that worked

- Verbatim's choice, as NVDA judges a duplicate: as it checks a UIA focus event, the listener's worker reads, with a plain property read, whether each element it keeps for Core from a focus event, but one its own check found without the keyboard focus, still has it: focused, not focused, or failed when the read fails (`crates/verbatim-reader-rules-rewrite/src/event/check.rs`, `EventCheck::run`). The tell carries those answers to Core, which takes the focus as a repeat only when the last focus accepted is still focused (`crates/verbatim-core-rewrite/src/machinery/focus.rs`, `drops`). The kept element is not replaced under the reused id, and Core keeps the node's caret and terminal state.


#### Workarounds that didn't work

Keeping a reference to the element does not keep its runtime id from being reused.

#### NVDA

NVDA treats a focus event as a duplicate only while the last focus still has the keyboard focus, read live, so it does not meet it.

#### Reproduction test

No test reproduces File Explorer's fault. mockapp's `take-runtime-id` command imitates it, and `share-runtime-id` gives a live element's runtime id to another. `a_focus_event_answers_for_each_kept_element_with_its_runtime_id` in `crates/verbatim-listener-logic-rewrite/tests/protocol/keeping.rs` tests the listener's read of each kept element, and `a_return_to_the_last_focus_accepted_behind_a_newer_focus_is_said` in `crates/verbatim-core-rewrite/src/tests/focus.rs` Core's judgement of a repeat.

#### Evidence

Commit c67806c5, and for the counts [the experiment](https://github.com/Neurrone/verbatim/blob/main/experiments/file-explorer-reuses-a-destroyed-items-runtime-id/readme.md).

### Windows Terminal raises focus from a second runtime identity

#### Trigger

Windows Terminal starting, or opening a second window in its running process.

#### Symptoms

Windows Terminal's XAML raises some focus events for its terminal from a second identity of the same control, a runtime id that starts 14 and carries a counter, instead of the usual one that starts 42 with the window's handle; `CompareElements` says the two differ, so a client announces it as a new focus, and "terminal" is said twice, or three times when the focus flips from the usual identity to the second and back. Measured with Verbatim's registration: raised in 2 of 150 launches and 19 of 150 second windows; NVDA receives it in second windows too, 6 times in 15 pairs. Locally the second identity's plain keyboard focus read almost always answers false; on GitHub's slower runner it answers true more often, and the flip is commoner there. An early second identity, raised before the terminal's island is joined to its window, has no window above it. Whether UIA delivers it at launch depends on the client's registration: a client whose focus handler is registered alone, or after its event handler group, received it at launch, and one registered in NVDA's order, the desktop root fetched first, then the focus handler, then the group on that root, did not.

#### Not affected

No registration prevents the second window's second identity: its rate was the same with NVDA's whole global group ([the experiment](https://github.com/Neurrone/verbatim/blob/main/experiments/windows-terminal-raises-focus-from-a-second-runtime-identity/readme.md), "Results").

#### Workarounds that worked

- The listener registers in NVDA's order (`crates/verbatim-uia/src/subscribe.rs`), drops a focus with no window above it, and drops one whose plain keyboard focus read answers no (see "A remote operation's keyboard focus read can differ from a plain read"). A focus veto in the Windows Terminal built-in drops every focus from a `TermControl` whose runtime id starts 14, planned for [the extensions phase](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/extension-host.md); until then the scenarios accept up to two repeats of "terminal" as an optional utterance (`LAUNCH_REPEATS` in `crates/verbatim-e2e/src/scenarios/terminal.rs`; `books/dev/src/reference/testing.md`).

#### Workarounds that didn't work

- Registering through one handler object for the focus handler and every part of the group, as NVDA does: 2 of 150 launches and 11 of 150 second windows, 2 launches announced twice.
- NVDA's whole global group on the root: none of 150 launches, but 19 of 150 second windows.
- Registering the group through a second client in the same process (received 3 times), and the client's age, NVDA's local groups, and making an element from each new window's handle as it appeared.

#### NVDA

NVDA receives it in second windows and takes none: its `shouldAllowUIAFocusEvent` finds that the second identity has no keyboard focus.

#### Reproduction test

No test reproduces it; mockapp has no second identity. The identity judge in its experiments folder measures it live.

#### Evidence

[`experiments/windows-terminal-raises-focus-from-a-second-runtime-identity/`](https://github.com/Neurrone/verbatim/blob/main/experiments/windows-terminal-raises-focus-from-a-second-runtime-identity/readme.md): the identity judge and its three 150-round runs; the handler's registration order in [verbatim-uia](crates/verbatim-uia.md), "Event registrations".

### UI Automation's copy of an element's runtime id lapses

#### Trigger

A client holds an element for longer than UI Automation keeps its copy of the element's runtime id, then makes a call that needs the runtime id, such as `AddEventHandlerGroup` on the element or a `GetRuntimeId` read.

#### Symptoms

The call fetches the runtime id from the provider again before doing its own work. On mockapp's button `First`, a cold `AddEventHandlerGroup` cost 9 provider calls where a warm one cost 3: `FragmentRoot`, `HostRawElementProvider`, `GetRuntimeId`, `FragmentRoot`, `HostRawElementProvider` and `ProviderOptions`, which is exactly what a `GetRuntimeId` read alone costs when the copy has lapsed, then the warm call's `FragmentRoot`, `HostRawElementProvider` and `FragmentRoot`. Moving a registration to the element it already follows, which costs nothing warm, cost `GetRuntimeId` 1, `ProviderOptions` 1, `HostRawElementProvider` 2 and `FragmentRoot` 2 when the copy had lapsed. The answers are the same; only the cost differs.

A `GetRuntimeId` read with no pause made no provider call, and one after a pause of 1 second made provider calls (uia-facts' provider program, 2026-11-05). The lapse is not a fixed lifetime: with pauses of 250 to 400 ms taken in turn, a move after a longer pause found the copy warm where one after a shorter pause had found it lapsed, so no pause below about a second can be relied on to stay warm, which is why the workaround below reads the runtime id just before the call. The copy is kept per element: reading the name of `First`, of another button or of the window, or registering on another button, leaves `First` cold.

An element built with a cache request, as every event's sender is, holds its runtime id itself: after a pause of 1 second `GetRuntimeId` made no provider call on the sender of any of 11 kinds of event raised on an object with a runtime id, where the same node found with nothing cached cost 6. Its cached property 30000 (`UIA_RuntimeIdPropertyId`) gave the same id with no provider call, in the callback and after the pause, for all 12 kinds tried, whether or not the event's request asked for it, and asking for it changed no event's provider calls. The exception is a simple MSAA child whose parent cannot be read, which has no runtime id: the cached property is not supported, and `GetRuntimeId` gives an empty array, in 1 provider call after the pause (uia-facts' provider program, 2026-12-16).

The same experiments found no provider call made after a registration, a removal or a read had returned: every call came before it returned, except `AdviseEventRemoved`, which comes late. So a test that counts provider calls right after one of them returns, as legacy:crates/mockapp/tests/call_counts.rs does, counts every call but a removal's `AdviseEventRemoved`.

#### Not affected

The answers of the calls; only their provider calls change.

#### Workarounds that worked

- Reading the cached property 30000 in place of `GetRuntimeId`, on an element built with a cache request: no provider call at any time. Verbatim's UI Automation handlers read their sender's runtime id so.
- Reading the element's runtime id (`GetRuntimeId`) just before the call renews the copy: with it, the registration cost the warm provider calls, and the move to the element already followed cost nothing, after a pause of 1 second, past the lapse (uia-facts' provider program, 2026-11-06). The read itself costs the 6 provider calls when the copy has lapsed, so it moves the cost rather than removing it.

#### Workarounds that didn't work

- Reading another property of the element, such as its name, or touching another element of the same provider: neither renews the copy.

#### NVDA

Not examined; the fault changes only what a call costs, not what it answers.

#### Reproduction test

No test reproduces the lapse, because reaching it needs a pause, which `books/dev/src/reference/testing.md` forbids in a test; the fact binary in [`uia-facts/uia-answers-some-calls-in-the-client/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/uia-answers-some-calls-in-the-client/readme.md) reproduces it. `call_counts::uia_event_registrations_cost_exactly` (legacy:crates/mockapp/tests/call_counts.rs) reads the runtime id before each of its two measured registration steps, so it pins the warm costs; it passed 50 of 50 runs alone and 5 of 5 with its binary. With a 1.5 s pause before each step, it passed 10 of 10 with the read and failed 5 of 5 without it, with the cold costs above.

#### Evidence

Experiments of 2026-11-03 that traced mockapp's provider hits in order between marker messages, whose code was not kept, for the call lists and the workaround; [`uia-facts/uia-answers-some-calls-in-the-client/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/uia-answers-some-calls-in-the-client/readme.md) for the moves and the pauses, the workaround again, and an event's sender.

### A Qt application's cached keyboard focus can be stale

#### Trigger

Page Up or Page Down in WeChat's conversation list, whose Qt UIA provider raises an intermediate focus event for the list container before the item's.

#### Symptoms

The keyboard focus cached with the container's event can still say it has the focus when the event is judged, so a client that judges by the cached value announces the container before the item ([NVDA #20764](https://github.com/nvaccess/nvda/pull/20764), fixing [NVDA #20763](https://github.com/nvaccess/nvda/issues/20763)).

#### Not affected

Up Arrow and Down Arrow ([NVDA #20764](https://github.com/nvaccess/nvda/pull/20764)).

#### Workarounds that worked

- NVDA reads the sender's keyboard focus live when it judges a focus event ([NVDA #20764](https://github.com/nvaccess/nvda/pull/20764), in the pinned source). Verbatim's listener reads it plainly too (ab18245e).

#### Workarounds that didn't work

None recorded.

#### NVDA

This is NVDA's record; Verbatim has not met it.

#### Reproduction test

No test reproduces it; Verbatim has no Qt application in its tests.

#### Evidence

NVDA commit [3ca80a5fa](https://github.com/nvaccess/nvda/commit/3ca80a5faaee941bb4deb76728088cef091012e0) ([NVDA #20764](https://github.com/nvaccess/nvda/pull/20764)).

### Excel 2016 freezes when asked for its provider in response to its own events

#### Trigger

In certain builds of Excel 2016, calling `UiaHasServerSideProvider` on the `EXCEL7` window in response to the MSAA WinEvents Windows proxies from Excel's UIA events.

#### Symptoms

A freeze of several seconds (NVDA's comment, `nvda/source/IAccessibleHandler/internalWinEventHandler.py`, lines 139 to 150).

#### Not affected

Not recorded.

#### Workarounds that worked

- NVDA drops proxied WinEvents for `EXCEL7` windows with a positive object id early, before asking.

#### Workarounds that didn't work

None recorded.

#### NVDA

This is NVDA's record; Verbatim has not met it.

#### Reproduction test

No test reproduces it.

#### Evidence

`nvda/source/IAccessibleHandler/internalWinEventHandler.py`, lines 139 to 150.
