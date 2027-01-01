# UiaHasServerSideProvider says no for a new conhost window while another process has an event handler

No program reproduces this fault; this readme is its record, and its evidence is named below.

## The fault

### Trigger

A client that has not connected to a conhost window calls `UiaHasServerSideProvider` on it moments after the window is created, while another process has any UIA event handler registered. One idle `ToolTipOpened` handler over the desktop root is enough. No remote operation, listener read, WinEvent hook, outpost registration or processor load is needed (`e38`). In `e38`'s script a second process, R, also looked the new window up by handle right after its raw probe, beside the probe: uia-facts' port of `e38-tooltip` answered "no" in 4 of 60 trials with R's lookup and 0 of 60 without it, and `e38-tooltip` rerun with its own tool at its commit answered "no" in 3 of 30 (2026-11-06; [uia-facts/uiahasserversideprovider-says-no-for-a-new-conhost-window-while-another-process-has-an-event-handler/](https://github.com/Neurrone/verbatim/blob/e29c8f3a/uia-facts/uiahasserversideprovider-says-no-for-a-new-conhost-window-while-another-process-has-an-event-handler/readme.md)). Beside an idle desktop-wide focus handler on a desktop of its own, with no second lookup, the program's probe answered "no" in 0 of 30.

### Symptoms

The probe answers "no" after 3,022 to 3,058 ms, so the window is read through MSAA. In `e38` the rate was highest when the call reached conhost before its window thread first pumped messages, and it also happened up to 77 ms after the window was found: in phase 1, 7 "no" in the 24 trials at 0 ms and 4 in the 96 at other delays (0.3, 7.6, 46.2 and 77.3 ms). With every trial at 0 ms: a full listener stand-in, 4 of 30; a passive one, which registers Verbatim's handlers and reads nothing, 10 of 30; an idle tooltip handler alone, 7 of 30. The figures vary between runs: in `e39`, under the passive listener, the probe followed by a lookup gave no "no" in 120 trials without debugging hooks and 6 of 60 with them.

In the "no" trials of `e39`, conhost received UIA's request 24 to 31 ms after the window was found and answered `0x10000` in about 3.5 ms, as in the "yes" trials: the window answered, and UIA's client waited afterwards. A lookup by handle meets the same fault: `ElementFromHandleBuildCache` alone, at 0 ms under the trigger, returned UIA's MSAA proxy (its process id the console's client, not conhost) after 5,030 to 5,043 ms in 7 of 120 trials (`e39`).

In the end-to-end suite this is inferred to be why `conhost_two_windows` fails about 1 run in 20: each failing run's probe came from a spare outpost newly given the second console's conhost, 1 to 3 ms after the window's foreground event, with no Verbatim call pending in that conhost (three failing runs of 2026-10-17, cited in `e38`, in git at commit e29c8f3a: [kept-runs/](https://github.com/Neurrone/verbatim/tree/e29c8f3a/experiments/uiahasserversideprovider-says-no-for-a-new-conhost-window-while-another-process-has-an-event-handler/kept-runs)).

The same call, made by an outpost as its probe of other applications' new windows, also took about 3 seconds on File Explorer `DirectUIHWND` windows (the "Explorer Pane" and "Items View" windows), answering "no" in some of those runs.

### Not affected

- With no other process holding a handler, no "no" in 110 trials (`e38`) and 180 (`e37`), at delays from 0 to 100 ms; another process that fetched the desktop root and registered nothing, 0 of 40.
- The raw probe: `SendMessageTimeoutW(WM_GETOBJECT, 0, UiaRootObjectId)` answered `0x10000` in all 360 raw probes of `e38`, and in the 40 trials with no `UiaHasServerSideProvider` from any process (`e38-rawpath`) the lookup that followed returned conhost's own element every time.
- A lookup by handle made right after a "no" from the same process: conhost's own element in 1.2 to 2.5 ms, 38 of 38 (`e38`).
- A conhost window 2 seconds old: every probe and lookup correct (`e37`'s controls, `e39`'s settled sets).

### Workarounds that worked

- The raw probe, which the focus listener and the outposts make, so that Verbatim no longer calls `UiaHasServerSideProvider` (`verbatim_uia::raw_probe_parts` and the module doc of `crates/verbatim-uia/src/probe.rs`; `legacy:books/dev/src/explanation/design/listener-without-connections.md`, decision 2, the outposts' share decided by Dickson on 2026-10-20). The raw probe is one `SendMessageTimeoutW` sending `WM_GETOBJECT` with wParam 0 and lParam `UiaRootObjectId` sign-extended (as UIA itself sends it), where an answer of exactly `0x10000` means the window has a provider. Under the trigger at 0 ms, the raw probe and then the lookup were right in 120 of 120 trials, median 45.6 ms in all (37 to 56), against 39.2 ms for `UiaHasServerSideProvider` and then the lookup; on a settled conhost window 9.6 ms against 10.2 (`e39`). Across 88 windows of real applications it agreed with `UiaHasServerSideProvider` on every window that answered 0 or `0x10000`; 3 File Explorer child windows answered `0xffffffff80040201` where UIA said no, which is why only `0x10000` counts as yes. Costs and risks: Microsoft documents that [applications never send this message directly](https://learn.microsoft.com/en-us/windows/win32/winauto/wm-getobject) and documents no meaning for its answer; that the lookup after it succeeds because it starts after conhost has pumped is inferred, not shown.

### Workarounds that didn't work

- The lookup by handle as the check, judging the window native when its element's main provider is not one of UIA's proxies: it returned the MSAA proxy after about 5 seconds in 7 of 120 trials under the trigger, and it misclassifies 11 File Explorer child windows that answer the raw probe but whose element has an MSAA or non-control proxy as its main provider (`e39`).
- Probing later: it lowers the rate but does not remove the fault, which occurred up to 77.3 ms after the window was found (`e38`); in `e39`, installing the debugging hooks first moved the probe to about 18 ms and gave no "no" in 60, which shows only a lower rate.
- A lock per application around Verbatim's colliding calls: it could not prevent this, since no Verbatim call is pending when it happens (`e38`; `conhost_two_windows` failed four times in eleven runs under it).

### NVDA

NVDA asks the same question with the same call (`nvda/source/UIAHandler/__init__.py`, lines 1274 to 1286) and always has its own handlers registered, so it is inferred to be exposed; no NVDA capture shows it. Verbatim asks it with the raw probe instead, so it is not exposed where NVDA is inferred to be, and a new console window's first focus that NVDA might read through MSAA, Verbatim reads through UIA.

NVDA records a different fault of the same call: `UiaHasServerSideProvider` on a hung application blocks its caller, and NVDA's watchdog, which recovers by `CoCancelCall` on its main thread and by cancelling its own window messages, cannot cancel it, nor the UIA element lookups (`ElementFromHandleBuildCache`, `GetFocusedElementBuildCache`, `ElementFromPointBuildCache`). [NVDA #20170](https://github.com/nvaccess/nvda/pull/20170) (fixing [NVDA #20169](https://github.com/nvaccess/nvda/issues/20169), 2026-05-26, in the pinned source) runs those calls through `watchdog.cancellableExecute`, which abandons the thread making the call; its comment calls the probe "a blocking cross-process call that the watchdog cannot otherwise cancel". UIA's client calls in general are not cancelled by `CoCancelCall`: UIA's client waits for its answer on a channel of its own, not in a COM call, so the cancel finds nothing to end ([`uia-facts/nothing-cancels-a-uia-call/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/nothing-cancels-a-uia-call/readme.md)); Verbatim bounds such calls by abandoning the thread too: a reader's worker is abandoned when Core cancels its request because the user left the window, and from then on its call gate refuses every further call into an application, so the stuck call is the last it makes ([verbatim-reader-live](../../crates/verbatim-reader-live/src/reader/worker.rs)).

### Reproduction test

No test reproduces it reliably yet. The collide tool reproduced it in at most a third of trials, which is not enough for a test; a mockapp version would need a window stalled before its first pump (`crates/verbatim-uia/src/probe.rs`, "The judges").

### Evidence

The kept `conhost_two_windows` failures and the raw probe's proposal, in git at commit e29c8f3a ([experiments/uiahasserversideprovider-says-no-for-a-new-conhost-window-while-another-process-has-an-event-handler/](https://github.com/Neurrone/verbatim/tree/e29c8f3a/experiments/uiahasserversideprovider-says-no-for-a-new-conhost-window-while-another-process-has-an-event-handler)); experiments `e37`, `e38` and `e39` are the recorded results of [uia-facts/uiahasserversideprovider-says-no-for-a-new-conhost-window-while-another-process-has-an-event-handler/](https://github.com/Neurrone/verbatim/blob/e29c8f3a/uia-facts/uiahasserversideprovider-says-no-for-a-new-conhost-window-while-another-process-has-an-event-handler/readme.md), in git at commit e29c8f3a, whose program probes new console windows beside another process's handler, and of [`uia-facts/the-raw-probe-answers-0x10000-for-a-window-with-a-uia-provider/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/the-raw-probe-answers-0x10000-for-a-window-with-a-uia-provider/readme.md); NVDA commit [961db0e66](https://github.com/nvaccess/nvda/commit/961db0e66cdb079144d49ca4b8b505a3a65741d3) ([NVDA #20170](https://github.com/nvaccess/nvda/pull/20170)).
