# Resilience and security

Hung and flooding applications, outpost retirement on evidence, the security fixes that need no piece of their own, and what is left of containment, the guardian and the compile-time hardening.

Rules: [the security model](../design/security-model.md), [containment](../../books/dev/src/explanation/design/containment.md) and [lints and unsafe](../design/lints-and-unsafe.md).

Designs: outpost retirement, the states of Core's child records for retirement on evidence, backoff and the listener's restart.

## The work

### Verbatim's work

- [ ] NVDA's watchdog's triggers for a main thread stuck in a call: no focused window, an unacknowledged system menu, and the long wait for the window classes it counts safe (`nvda/source/watchdog.py:206`, `nvda/source/watchdog.py:60`).

### Hung and flooding applications

- [ ] A UI Automation call cannot be cancelled (`CoCancelCall` ends none), so the readers keep abandonment and Core's due time.
- [ ] An outpost's worker takes the event queue's requests ahead of the others; today it takes requests in the order they arrive ([ADR 0003](../../books/dev/src/reference/adr/0003-readers-tell-core-asks.md)).
- [ ] The event rates real applications reach measured first (a terminal's output, bursts of notifications), then a flood of about 10,000 UI Automation events a second, which stops UI Automation's delivery thread in the receiving process, detected in the listener and in an outpost.
- [ ] Waiting UI Automation tells coalesced in transit, as NVDA's limiter does (`nvda/nvdaHelper/local/UIAEventLimiter/rateLimitedEventHandler.cpp:30`, keyed as `eventRecord.h`): "Copying 1 of 3" then "Copying 2 of 3" raised while the queue is busy says only the second.
- [ ] The listener's cost per event measured.
- [ ] The listener held by a focus event naming the long-running `hung-msaa` window twice as long as by a new one: the cause found.
- [ ] The "not responding" sound, which Core plays as it judges that a stall begins, from the reports of events dropped for a hung window (Dickson, 2026-12-26): once, when the first window of an application joins the recovery set while the application holds attention; a window that joins while another of its application is there plays nothing (Claude, 2026-11-21). With it, the listener reports the window a ghost stands for: today it reports the ghost's own window, whose process is not the hung program's, so the sound would be judged against the wrong program. UI Automation holds the hung window's own event for about 2 seconds and then drops it, so its report comes only from the ghost. The Windows call that names the hung window is recorded, so a recording that holds a ghost may have to be made again. The real-API matrix has tests of both ghost calls and of `HungWindow`.
  - The sound rests on the recovery set, by which Core judges when a stall of an application begins and ends; nothing of it is built, and Core does nothing with a reader's report of a hung window. NVDA's speech and Verbatim's are in [focus events](../parity/focus-events.md), "A window that stops responding".
  - A window joins the set when Core stops waiting for a request because Windows reports the window hung, when Core refuses to send one for that reason, when a request runs out its due time (the item "Hung applications, floods and recovery as the old product had them", below), and when a reader reports an event from the hung window while its application holds attention.
  - While its application holds attention and the window lives, the half-second hung check goes on for it. When Windows no longer reports it hung, Core asks the application's outpost for its current focus and judges the answer as the read after a reader is replaced: the same focus is taken in silence and a different one is spoken. A focused terminal in that window is followed and read again. So the focus is spoken when the hang ends, as NVDA reads its focus once its call returns, at most about half a second and one read later.
  - A read of the focus NVDA makes itself, at startup, after a menu or popup ends and at the return from another input desktop, puts nothing in the set: it says NVDA's plain window, without the sound, and keeps no watch of the hung window ([ADR 0003](../../books/dev/src/reference/adr/0003-readers-tell-core-asks.md), "A frozen window"). The read after the listener is replaced, the recovery's own read and a UI Automation focus read again do put a window in it.
- [ ] A new console host window that stays hidden and not responding during an outpost's first call: what holds its thread found from the wait chains.
- [ ] An application named by a handle rather than a process id, a bound on outposts, and the background flood cap as a background class of the event queue (U7 to U9), tested by the hostile mockapp mode with a notification flood and a provider that hangs or crashes mid-call, asserting the exact speech, that another application keeps speaking within a stated time, and that memory stays under its cap.
- [ ] Threads that wake late while other processors are idle. In 19 scheduling traces of 2026-12-25, Windows often used one to five of the test machine's twelve processors, and a woken thread queued on those behind other threads while the rest stayed idle. That the idle ones were parked is inferred, from the Balanced power plan and the parking counter; the traces do not show it. Verbatim's threads of normal priority waited up to 84 ms in Notepad's Alt menu, an outpost's worker 69 ms, always with at least one processor idle, and the raised ones, Core's, speech's and the hook's, at most 7 ms. A recording of Notepad's Open dialog of that time has two reads that started 41 and 55 ms late on an outpost's normal-priority worker. Not explained: in two recordings Core's or speech's raised thread ran 25 to 111 ms late, so an Escape silenced speech 111 ms late, and no trace caught one. Left to decide: whether the outposts' workers are raised, measured first, since raising the threads that compute made typed echoes slower on 2026-10-13. That parking is the cause stays a suspicion, and the power plan is never changed. To do, in this order (Dickson, 2026-12-25): check which [quality of service level](https://learn.microsoft.com/en-us/windows/win32/procthread/quality-of-service) Windows gives Verbatim's threads, on mains and on battery, since an outpost has no visible window; if it is low, try opting out only the threads that handle keys, focus and speech, by `ThreadPowerThrottling` with execution speed off; and measure delay and power together on a laptop on battery, the figures going to Dickson before anything is kept.
- [ ] A focus whose reader process ended is found again when the first try fails, as while its program is still hung. Today Core tries once (`reattach`, `crates/verbatim-core-rewrite/src/machinery/focus.rs`), and the arrow keys then say nothing until the focus moves. The recovery above does it, for a UI Automation and an MSAA focus alike.
- [ ] With their features, the tests of the old fixes 6869fcf28 (a ghost window mapped to its hung window), 5b4d1ad83 (which events of a hung window are dropped) and b842c487b (a flood of MSAA value changes).

### Outpost retirement

- [ ] At most one outpost serves an application at any time: the replacement starts only once the old process has exited, the old one killed 1 second after its shutdown message; a unit test checks it.
- [ ] An outpost ends only when its application exits, when it fails or stops answering, or when Verbatim exits, never for being idle (confirmed 2026-11-16); outposts' memory is bounded without idle retirement.
- [ ] Core learns an application's exit once, from its own shell's wait on the program's run, since the shell already waits on its children and lives as long as Core (`crates/verbatim-core-shell/src/shell/children.rs`, `watch`).
- [ ] Retirement only on evidence that the fault is Verbatim's: an outpost that looks stuck checks itself with a fresh worker making one cheap call; only if that sticks does a one-shot check process make the same call; the check answering while the outpost is stuck means retire, the check stuck too means the application is at fault, and the outpost's threads are capped while it waits. Both observations are taken at the same time, so an application that recovers between them never gets a healthy outpost retired.
- [ ] Backoff that does not reset for a repeated failure of the same reason, and restarts stopping after a number of same-reason failures until the application comes to the foreground.
- [ ] Caps on the threads an outpost can abandon while an application is hung.
- [ ] Memory caps on Core and the readers (A2), once the product is near complete, each value measured in real use.
- [ ] The listener restarted with a backoff, and a listener whose WinEvent hook or UI Automation registration failed detected as blind rather than reported ready.
- [ ] A bound on what waits for a busy child.
- [ ] A mockapp test failing an outpost during a held remote operation, checking what its replacement reads.

### Security

From [the security model](../design/security-model.md), with the mitigation ids in brackets; each with the test that proves it, built as a few large builds with one design and review each.

- [ ] Developer mode: said at startup, never reaching secure screens; the control protocol's developer endpoint only in developer mode (C1, C1a); the extension developer folder and debug-level logging only in developer mode (C7, L3). Test: with developer mode off, every developer method is refused and the developer folder is not watched.
- [ ] The control pipe named per session and user, a pipe failure that never stops startup, and clients that check the server they reach (C2). Test: Verbatim starts and speaks while another session holds the old pipe name and while a Low-integrity process holds every pipe name it can create, and a client refuses a server that is not Verbatim.
- [ ] Size limits on the control pipe's and configuration's readers, and no fallback to the current directory (C3). Test: an oversized line and an oversized or malformed settings file each give the stated outcome.
- [ ] Keys injected from a lower integrity level never trigger gestures and are never held or re-sent (C5). Test: a gesture injected from Low integrity does nothing, and one injected at the user's level runs.
- [ ] Theme import's name check refusing reserved device names and names ending in a dot or space, writing relative to the staging folder's handle (X13). Test: a corpus of packages with `..`, drives, reserved names, trailing dots, alternate streams and a planted junction writes nothing outside the theme's folder.
- [ ] Characters typed into protected fields recorded as stars (L2). Test: after a scenario types known text into a password field and a forced native crash, no log, dump, trace or crash file holds the text.
- [ ] COM unmarshalling hardened with `EOAC_NO_CUSTOM_MARSHAL`, and the write-restricted token for outposts, which also stops an outpost writing into the user's other processes (X7). Test: mockapp and Notepad scenarios pass under both, and an object naming a custom unmarshaler is refused.
- [ ] The per-process mitigations applied at each child's start: control-flow guard, strict handle checks, the image load policy, the extension hosts' job limits, control-flow guard and shadow stacks at link time; never the Microsoft-only image policy for synthesizer hosts or outposts, and no extension-point policy for Core while the GUI is in Core. Test: each process's mitigations, read back from it, equal its stated list on x64 and ARM64.
- [ ] Pinned DLL search (X2): each executable calls `SetDefaultDllDirectories` with the system and application folders before anything else loads. Test: a DLL planted beside a portable copy is not loaded.
- [ ] `cargo deny` in `cargo xtask ci` (X10).

### Moved from the skeleton

- [ ] The hook's removal, a documented limit that nothing detects ([containment](../../books/dev/src/explanation/design/containment.md), "The hook's removal"), revisited once real use shows removals.
- [ ] The guardian's binary renamed `verbatim.exe`, now that no old app builds that name.
- [ ] Containment's and the guardian's tests: a panic or throw at each kind of edge; a native crash in each child leaving no Windows Error Reporting entry, its trace window in [a dump](../../books/dev/src/explanation/design/dumps.md#which-ends-are-dumped); each injected Core fault speaking the focus again; the breaker on the third crash in 120 seconds; a Low-integrity process unable to stop Verbatim; wake-ups and processor time before and after. Built: five of the six injected Core faults speaking the focus again, in the fault scenarios of `crates/verbatim-core-rewrite/src/features/focus/scenarios` (2026-12-20); the fast fail has no scenario, only the guardian's `a_core_that_fails_fast_or_is_ended_from_outside_is_restarted` (Claude, 2026-12-20). A panic or throw at each place on the GUI thread, in `verbatim-gui`'s `faults::tests` (2026-12-20). A Low-integrity process unable to stop Verbatim: refused the instance and control pipes, and Verbatim's processes, which take a label with no read, write or execute up, in the guardian's `low` test (2026-12-20).
- [ ] The outpost made two types, unassigned and assigned, so only an assigned one takes an `Ask`.
- [ ] The compile-time hardening ([lints and unsafe](../design/lints-and-unsafe.md), section 3).
 - [ ] Every other bug-only path removed, the audio mixer's fallbacks among them.
- [ ] The shared safe wrappers for the calls still made under a crate-level `unsafe` allow (design, section 5).
- [ ] Bounds on walks, lists and strings applications control (U2 to U4), tested against a hostile provider.
- [ ] Generated tests and a fuzz target in CI for each parser (X12).

### The old product's features

- [ ] Re-add: Hung applications, floods and recovery as the old product had them: the not-responding sound and the live hang check, a menu closed over a hung window, the return from a held application, an MSAA flood not holding another window's focus, liveness pings with replacement of a missed outpost or listener, the shutdown fallback through the job, an outpost's target exiting, an outpost started when its application is first asked something or comes to the front and kept while idle, messages of an ended outpost or listener dropped, a slow application waited for as NVDA waits, its focus let through where the listener's checks fail or time out, and the outpost lock check's test child (`VERBATIM_LOCK_CHECK_CHILD`), with the old product's tests from `legacy` where a test of the port does not already cover them: scenarios `crash_recovery`'s synthesizer host part (its listener and outpost parts are `readers_crash`, its read-line through a new outpost is the announcement port's, [objects](../design/objects.md)), `verbatim_lifecycle`, `msaa_flood_then_focus`, `return_from_a_held_application`, `menu_end_over_a_hung_window`; tests `legacy:old/verbatim-core/tests/hung_menu_end.rs`, `legacy:old/verbatim-core/tests/hung_theme_dialog.rs`, `legacy:old/verbatim-outpost/tests/target_exit.rs`, `legacy:old/verbatim-supervisor/tests/arrival_order.rs`, `legacy:old/verbatim-supervisor/tests/common/mod.rs`, `legacy:old/verbatim-supervisor/tests/fault_paths.rs`, `legacy:old/verbatim-supervisor/tests/idle_round.rs`, `legacy:old/verbatim-supervisor/tests/ignored_process.rs`, `legacy:old/verbatim-supervisor/tests/listener_destroyed.rs`, `legacy:old/verbatim-supervisor/tests/shutdown_fallback.rs`, `legacy:old/verbatim-supervisor/tests/spares.rs`, `legacy:old/verbatim-supervisor/tests/target_gone.rs`, `legacy:old/verbatim-app/src/hang_check.rs`, `legacy:old/verbatim-app/src/idle.rs`, `legacy:old/verbatim-core/src/supervisor/policy.rs`, `legacy:old/verbatim-model-old/src/hung.rs`, `legacy:old/verbatim-outpost/src/outpost/lock.rs`, `legacy:old/verbatim-supervisor/src/lib.rs`, `legacy:old/verbatim-supervisor/src/relay.rs`, `legacy:old/verbatim-supervisor/src/writer.rs`, `legacy:old/verbatim-core/tests/fixtures/hung_theme_dialog`. Legacy rows: "Outposts kept while idle", "Outpost generation record", "Slow application", "Hung application", "Synthesizer host crash". The recovery of a window (the recovery set, above) also looks for the element of a committed focus that is still looked for ([focus events](../parity/focus-events.md), "An application slow to answer"): the same focus read again is found and watched, its changes since are said, and an edit field's line is said if none was. So does it read again a control that already had the focus and whose change could not be read because its program hung, such as a check box ticked as it hangs ([changes and selection](../parity/changes-and-selection.md), "A program that stops answering as a control changes"): when the program answers, if the control is still the focus, it is read and its change is said. A window whose request ran out its due time joins the recovery as one reported hung does. Whether the desktop's focus is spoken before an exit through the menu cancels it depends on timing, as in NVDA, so `verbatim_lifecycle` asserted for that step only that the exit sound came last and the exit code was 0 (Dickson, 2026-11-03).

## Verification

- Each mitigation's own test, named on its item; the hostile mockapp mode for floods and hangs.

## Exit

- Each mitigation has its test.

## Progress

Out of scope: 0 rows.
