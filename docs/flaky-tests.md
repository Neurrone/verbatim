# Known failing and flaky tests

The one list of tests and scenarios known to fail intermittently, or consistently, for a known reason. Check it before debugging a failure, and before rerunning or running a baseline: a failure that matches an entry is already understood.

Each entry gives the exact name, how it fails, how often and where, the cause when known, and when the fix is expected. Failure counts are from the dates given, on the development machine ("locally") or GitHub's runner. When a fix lands, delete the entry; history lives in git. When a new failure is explained, add an entry here and link to the work that owns the fix. In the rewrite, a live failure that the replay of its world does not reproduce is triaged as [the end-to-end suite](../books/dev/src/explanation/design/e2e.md#the-files-a-scenario-keeps) says, before it is entered here or rerun. Every entry is fixed, names the rewrite's phase that reaches its cause, or has its test taken out of GitHub's runs with the reason and what would let it run there again; a local-only scenario gives the same reason in its scenario file's `local-only` line.

## UI Automation focus never delivered on GitHub's runner

- Scenarios: `explorer_items`, `windows_in_turn` and `readers_crash`, local-only for it (Claude, 2026-12-10). It was seen in the first run on GitHub's runner of a scenario over the same folder (run 48535634044, 2026-12-10, at 97f1f1e66): as the folder window opened, "File Explorer" was said for its pane 3.1 s after the event's trace began, and the list item "Inner", which the video shows focused and the agent read as the focus, was never said in 75 s. Core's focus stayed the pane, with nothing pending or asked (`focus.txt`), and the runner was idle (processor 6.6%, disks' queue 0). The run's logs are at info and the build keeps no input ring, so whether the listener received the item's focus is not shown. The process the harness dumped, 8028, is the guardian, not Core.
- Cause: UI Automation never delivered the focus to the listener's desktop-wide handler. This is the fault "A new process's focus events reach the desktop-wide handler late or not at all" ([UIA faults](../books/dev/src/reference/uia-bugs.md)); a focus UI Automation never delivers is lost, as in NVDA ([ADR 0001](../books/dev/src/reference/adr/0001-focus.md), its limits).
- Fix: none in Verbatim; a recurrence on GitHub is matched to this entry.

## A folder's focused item not said while File Explorer is busy

- Scenario: `theme_sounds`, at its first `front explorer-folder`, locally, once in two runs on 2026-12-29. `explorer_items`, `windows_in_turn` and `readers_crash` open such a folder too.
- How: the folder window's title is said, then nothing, and the wait ends with "nothing was queued for 20s".
- Cause: the item's focus reached the listener, in two events, while File Explorer answered slowly (Core's reads of the title took 2.2 s). The listener's walk to each event's window timed out, so each was dropped: `listener.log` has "a call into an application failed why=TimedOut taken="the walk to the event's window"", then "a focus in no window found is not told". NVDA's focus handler takes no focus outside a window it found either (`nvda/source/UIAHandler/__init__.py` 874 to 958). Why File Explorer was slow is not shown.
- Fix: none yet. A recurrence is matched to this entry by those two lines; without them it is the entry above.

## NVDA repeats Notepad's title as it comes forward

- Run: one NVDA run (`cargo xtask scenario nvda`, run token `mxbbslpk`, 2026-12-06) of a scenario that brought Notepad forward from File Explorer; NVDA's other runs of it that day said the title once. Again on 2027-01-02, in 4 of 10 runs that brought Notepad forward: 2 of 2 from File Explorer Options, and 2 of 8 from File Explorer. Then NVDA also takes the window, and not its text, for the focus: "to focus" says the window's title, and next from there "No next". Each scenario of simple review therefore has one window, in front before NVDA starts.
- The same with File Explorer's folder window, 2027-01-02: 2 of 6 runs from File Explorer Options, and 1 of 6 from Notepad.
- How: in the step that brings Notepad forward, NVDA queued Notepad's window title, then "Text editor document alpha beta", then the title again, all within 10 ms of each other and 44 ms after the window came forward. The second title cut the document's line, so the step's speech was the title twice.
- Cause: not yet known. NVDA's log is not at debug level and shows only a 0.5 s freeze 30 s earlier, so which event made NVDA say the title again is not shown.
- Fix: none yet. A recurrence in a reference run is read with NVDA's log at debug level.

## The text box's title said before its text as it comes forward

- Scenario: `hang_at_focus`, at its last `front text-box`, locally, once in 10 runs on 2026-12-25 and 2026-12-26. Closing Verbatim's settings dialog over the text box said the title in 5 of 15 closes (five runs, 2026-12-28), with the two events 0 to 3 ms apart, so `settings_dialog` closes nothing. Any step that brings the text box forward is exposed: those of `readers_crash`, `theme_sounds` and `windows_in_turn` have not been seen to fail so.
- How: the window's title, then "Text edit multi line gamma delta", where the snapshot has only the text.
- Cause: two WinEvents of the text box's program, its window coming forward and its text taking the focus, came 7 ms apart, against 2.5 ms in a run that passed, so Core drained them in two passes. Both speeches are NVDA's. Of the events drained together it takes the newest that is valid, the text's (`pumpAll`, `nvda/source/IAccessibleHandler/__init__.py` 1019 to 1092); a window coming forward drained alone it queues as a focus, which says the title (`processForegroundWinEvent`, 816 to 895).
- Fix: none in Verbatim. The scenario format has no way to leave out what this race decides: `unheard front` would say the text only, but through the focus Core reads after a new listener starts, which `readers_crash` checks, and not through the program's own events once it goes on. A recurrence is matched to this entry by the title alone being added.

## Notepad's text said twice as Notepad opens

- Scenario: `hang_at_focus`, as Notepad opens, locally, once in two tries on 2026-12-27.
- How: "Text editor document alpha beta" said twice, where the snapshot has it once.
- Cause: the window's own MSAA focus came between two UI Automation focuses of the text, so the second was no repeat. The run's recording was not kept: the order in it was read then and cannot be read again.
- Fix: none; the behaviour is approved ([A window's own focus after a focus inside it](parity/focus-events.md#a-windows-own-focus-after-a-focus-inside-it)). A recurrence is matched to this entry by the text said again.

## The Open dialog said without its text

- Scenarios: `notepad_keys` and `theme_sounds`, which open Notepad's Open dialog. Seen locally in the same step of an earlier scenario, in 2 of 77 kept runs in the probe of 2026-12-19, after 1 of 10, 1 of 20 and 1 of 20 on 2026-12-17 and 2026-12-18.
- How: Control+O said "Open dialog" where the snapshot has "Open dialog File name:".
- Cause: Notepad cuts `AccessibleChildren` short while it lays the dialog out. In each failing run's recording the dialog's client answered `accChildCount` with 17 and `AccessibleChildren`, asked at once for 17, gave 8, so the "File name:" label was not among the children walked; in the runs that said the text, the same call gave all 17. The probe's recordings were scratch files and are not kept. NVDA makes the same two calls once (`_get_children`, `nvda/source/NVDAObjects/IAccessible/__init__.py` 1372 to 1417) and has the same exposure.
- Fix: none; accepted as Notepad's, as NVDA's (Claude, 2026-12-19). A read cut short logs a handled line, "AccessibleChildren answered fewer children than accChildCount", with both counts, so a recurrence is matched to this entry from the log.
- Why no wait: a capture on 2026-12-19 over 20 openings each of Notepad's Open and Save As dialogs, a message box and the Font dialog found no WinEvent or UI Automation event that reliably follows layout completion (`EVENT_SYSTEM_DIALOGSTART` came before completeness in 10 of 20 Open runs and after it in all 20 Save As runs; creates continued up to 344 ms after), and NVDA hooks none of `DIALOGSTART`, `REORDER` or `CREATE` (`nvda/source/IAccessibleHandler/internalWinEventHandler.py` 34 to 61), so the decision stands.

## The recorder's trial of Windows' encoder ends at its limit on GitHub's ARM64 runner

- Test: `verbatim-recorder`'s `encoder::tests::the_encoder_is_the_one_a_trial_shows`, twice in three runs, in `ci-arm64 (units)` (runs 52095664915 and 52098068506, 2026-12-27).
- How: the trial gave `Ffmpeg` where the test wants `Windows`, with nothing in the trial's log, and the test took 5.3 s each time, held to the product's `TRIAL_LIMIT`.
- Cause: ffmpeg's trial of `aac_mf` had not ended within `TRIAL_LIMIT`, 5 seconds, beside the other unit tests. What held it is not shown. The recorder then takes ffmpeg's encoder, as it should.
- Fix: the test alone gives the trial that is to succeed 20 seconds (Dickson, 2026-12-27); the product keeps its 5, and so does the test's trial at a rate the encoder refuses, so that both end within nextest's 30 seconds. A failure of either names how long its trial took. The first at 20 seconds is an encoder that hangs, and a slow one passes and is among the slowest tests that its step prints; the refused trial at 5 seconds, with nothing in its log, is this entry's again and does not tell the two apart. This entry goes once either has shown which it is.

## A hung window's focus event never heard on GitHub

- Test: `verbatim-api-matrix`'s `uia::event_hung_window::delivered`, once, on GitHub's x64 runner (run 52816274693, 2026-12-30, at daa98f948), in 142 runs of it there, x64 and ARM64. Not brought back locally in 16 runs on 2026-12-31.
- How: "0 of 1 events came: timed out waiting on channel; all: []", 18.3 s into the test. The wait of 10 s began 8.3 s in, and the ghost, here as in every run timed, stands 5.1 to 5.5 s in, so it is taken to be the wait for the focus of "level" and not the one for the ghost's opening. No UI Automation event of any program came in it.
- Cause: not shown. Known of these steps on the development machine: "level" was heard within 2 ms of being raised, at any moment of the hang, unless the window's own focus was raised before it; UI Automation then held both for up to 2.2 s, its connection timeout, and lost no "level". The ghost's opening comes at once or 2.2 s late, 6.1 to 6.6 s in three runs, because UI Automation first asks the hung window, which Windows hides as it shows the ghost, for its provider (a stack of the test's process: `ClientEventManager::HideCloseReparentWinEventCallbackThreadProc` waiting in `ChannelBasedClientConnection::WaitForResponse`). On GitHub this test alone varies: four other runs took 5.2, 9.0, 10.9 and 12.3 s where the rest took 7.2 to 7.6, and `order`, the same but for the window's own focus, never did. So a hold by that focus of over 10 s is likely, and what would make it so long is not known.
- For the product: nothing is said that should not be. A focus that UI Automation never delivers is lost, as in NVDA ([ADR 0001](../books/dev/src/reference/adr/0001-focus.md), its limits), and Core does nothing yet with the report of a hung window.
- Fix: none yet. A failure now names the events awaited, how long the window had hung, its state and its ghost's, and the focuses heard once it answers: "level" among them was held by UI Automation, and "notes" alone means that it was lost.

## A list item's focus event is the agent's last, though the focus went on

- Test: the scenario `settings_dialog`, locally, in one of six runs on 2027-01-01, at the first Control+Shift+Tab.
- How: "until focus Keyboard layout:: waited 20s, a bound reached, and it was "Keyboard"", the item of the list of pages. Verbatim had said the page and its combo box, "Keyboard layout:", 230 ms after the key.
- Cause: the key gives the focus to the list and then into the page in one step, and the last UI Automation focus event that the test agent was given was the list's. The agent takes the focus from its latest event, never by a lookup (`crates/verbatim-agent/src/evidence/follower.rs`). Both events were raised, and in order: Windows gave them to Verbatim's listener 4 ms apart, and UI Automation gave that the list item and then the combo box, 61 ms apart. In the agent's process the second did not come, or came with no element, which the agent's handler drops. One that came before the list item's is unlikely, since a handler that stays registered is called on one thread, in order ([the fact](../uia-facts/a-client-processs-events-run-on-one-worker/readme.md)). Why is not shown.
- Fix: none yet. The agent's log, `agent.err.log`, now has each focus event's time and name, and one with no element as such, so it tells which of the two a recurrence was. A recurrence is matched to this entry only where the run's speech has the control waited for.

## The hosted agent's console is in front once the Start menu closes

- Step: "Clear the desktop" (`.github/actions/clear-desktop/action.yml`), in `ci-arm64 (units)`, once (run 52650972653, 2026-12-30). No test had started.
- How: "Start: opened, and closed with Escape", then "the desktop is not in front", naming `hosted-compute-agent`, class `ConsoleWindowClass`.
- Cause: Windows gave the foreground to the console of GitHub's own agent, and not to the desktop, as Start closed. Why it chose that window this time is not shown.
- Fix: none yet; the job is run again. A recurrence is matched to this entry by the window's name. If it comes back often, the step minimizes that console before it presses Escape.

## The recording's video tests find no window in front

- Tests: `verbatim-guardian`'s `asked::video::a_crash_leaves_its_sound_and_the_next_cores_in_one_video` and `asked::video::a_video_has_the_sound_of_its_recording`, locally, in two runs on 2026-12-27.
- How: each fails within 50 ms at `Front::new` with "in front: None".
- Cause: the Remote Desktop session had no foreground window at all, with no test running either: `GetForegroundWindow` gave 0. Windows then lets no test bring its window to the front. Why the session had none is not shown.
- Fix: none in Verbatim. They run on GitHub at every push; locally, run them once a window is in front again.

## A Core on the user's desktop that is never ready

- Test: `verbatim-guardian`'s `asked::video::a_video_has_the_sound_of_its_recording`, locally, once on 2026-12-27, in one of 16 runs of the `asked` tests with the one of a hung Core, and in none of five whole runs.
- How: "no line holding ... Core is ready" 9 seconds after its start. The log's last line, 1.2 s after "Core is starting", is the launch of an outpost for `explorer.exe`. Core never opened the test's own window's program, which it does in every run that passes.
- Cause: not shown. The run was `cargo test`, which runs this test beside the others' Verbatims, where the window in front answers no message for seconds and the listener's registration waits for it (`.config/nextest.toml`); `cargo xtask ci` runs it alone. The outpost for `explorer.exe` was launched anew, so neither of the two outposts Core keeps with no program was up by then. The log does not say whether they came up later. Before it reads the first focus, Core waits for them, its own outpost, the hook and the listener's registration, and any of these may be what was missing.
- Fix: none yet. Twelve runs made for it did not bring it back. A recurrence is read for which of these had not come.

## Every guardian start held for seconds at once on the development machine

- Tests: any of `verbatim-guardian`'s that waits for a line or an exit, locally, three times on 2026-12-23, each within a minute of a build: at 00:20 about 20 tests of a whole run, at 00:53 three, and at 02:18 `a_video_has_the_sound_of_its_recording`, which saw no "Core started" in its 10 seconds.
- How: at 00:20 no process of some 15 separate launches wrote a line for 9.25 s, those already running included. At 00:53 three guardians wrote their first line within 25 ms of each other, just before their tests' limit.
- Cause: outside Verbatim, since separate programs that share nothing stopped together. What held them is not shown. The virtual machine's disk is suspected for two of the three: Windows' hourly latency record for F: (the ReFS operational log, event 170) has opens and last closes of up to 7 s in the hour of 00:53, and 193 writes of 2 to 10 s in that of 02:18, but nothing over 1 s in that of 00:20. Writing 4 GB at once, and starting programs just built or changed, did not bring it back.
- Some of it is the entry on the first run after a build, whose hold of a new program stops every test that starts it: all three were within a minute of a build. That entry does not explain processes already running that stopped too.
- Fix: none in Verbatim. A recurrence is matched to this entry by separate launches' lines stopping together. The first line of a guardian started in it narrows the cause: `loaded` is the time from its creation to its `main`, and `logging` the time to its log's start, which holds `loaded`, the exit of a Verbatim it replaces and the making of its log folder. Event 170 for that hour says whether the disk was slow in it.

## A guardian test out of time in the first run after a build

- Tests: any of `verbatim-guardian`'s that starts a Verbatim, locally, in the first whole run after its programs were built, where `cargo xtask check` or `ci` did not run it. Seen on 2026-12-27 in `a_hung_core_is_judged_ended_and_dumped` and `asked::a_quit_saves_a_recording_first`, and on 2026-12-28 in 12 and in 48 tests of one run, and as `a_gui_loop_that_ends_unasked_restarts_core_with_its_line` ended by nextest after 40 s with no output.
- How: one of its waits runs out within the test's 9 seconds, which all its waits share, for a line of the start or for an exit, with 0.3 s or more between "Verbatim's guardian starting" and "Core is starting", where it takes 0.02 to 0.05 s in later runs. A guardian itself held fails as "the start of the guardian, held by Windows inside CreateProcess, did not come within".
- Cause: Windows Defender scans a new program file at its first start, and its filter driver, `WdFilter.sys`, holds that start inside `CreateProcess` until `MsMpEng.exe` answers (traced 2026-12-28; each of twelve first starts was held so). One scan takes 0.3 s for the guardian to 0.6 to 1.0 s for a debug build's Core on a quiet machine; 1.1 to 2.3 s for that Core beside ten busy processes, and up to 20 s once other new programs are also being started there, as other builds do. Every other start of the file waits for the same scan, and one after it takes under 10 ms, as does one by a new hard link. A scan whose starter is ended begins again for the next one waiting, so while a scan is longer than a test's limit, each wave of tests ends the scan it waits for, and none finishes.
- Fix: none in Verbatim. `cargo xtask check`, `ci` and `coverage` start each program once, suspended, between its build and the tests, and wait for it: about 3 s on a quiet machine. Beside ten busy processes and eight threads starting new programs, `ci programs` then passed straight after a build. A `cargo nextest run` by hand has no such step. A recurrence is matched to this entry by those times in the failure's log. A failed wait for an exit also says how much of the 9 seconds it had, and what the process was doing. For the recording process, a log with no "the recording is finished" means it had not yet seen the guardian's end or a stop; one with that line and no `recorder.jsonl` means it was still waiting for the run's processes to end, or sealing. One that had seconds, its own code still running, after fast starts is not this entry: read the log's times for the step that took them.

## A reader's minidump still being written after ten seconds

- Test: `verbatim-core-shell`'s `shell::crash_tests::two_children_that_crash_together_each_leave_their_stacks`, once, on GitHub's x64 runner (run 52538517728, 2026-12-29, at 948cf066d). `an_uncaught_panic_leaves_its_stacks` and `a_crash_after_a_caught_panic_leaves_its_stacks`, running beside it, took 11.7 and 12.5 s and passed.
- How: the folder's removal failed with "being used by another process", naming a `.dmp.part` open in the test's own process. The first dump's write had begun 10 s before.
- Cause: not shown. The time was inside `MiniDumpWriteDump`, which opens the file of every module the crashed process had loaded, about 30, nearly all before it writes a byte. A hung child's dump, 1.3 s for its whole test, has almost no modules to open. The same job's later dumps mostly took 20 to 45 ms. Not brought back locally in 14 runs, with new copies of the programs among them, where the write took 23 to 38 ms.
- Fix: none. A recurrence is matched to this entry by the `.dmp.part` named in the failure.

## A guardian's exit seen seconds after its last line

- Tests: `verbatim-guardian`'s that wait for the guardian's exit, seen in `a_fast_fail_as_core_exits_stops_verbatim` and in the test of a killed Core, now part of `a_core_that_fails_fast_or_is_ended_from_outside_is_restarted`, locally, once each in one whole run on 2026-12-23 beside other builds, and three more times that day in about 4,000 runs made to bring it back, 12 at once beside programs writing and flushing files. `logs::a_launch_the_running_verbatim_declines_shows_why` failed with the same words, locally, once on 2027-01-01 beside another build, and passed on the rerun, but its process's code had ended only 7 ms before the wait ran out.
- How: the guardian wrote "the log ends", and the tests' 10 s wait for its exit ran out. In the runs that brought it back Windows signalled the exit 10.5, 14.6 and 43.8 s after that line.
- Cause: outside Verbatim. Windows had set the guardian's exit time within 3 ms of its last line, which it does once a process's last thread begins to exit, so none of its code was left to run; a debugger could no longer attach. That thread stayed in one wait in the kernel, without one switch to it. In a shorter case, 0.45 s, caught with more facts, a request to a file was pending on it, its log file was still open, and 13 threads of Windows Defender, at priority 4, stood ready without a processor. So Windows most likely waited to close the log until Defender had looked at it; that is inferred, since seeing the wait itself needs administrator rights. It was not F: itself: no operation there took 10 s in that hour (event 170 of the ReFS operational log).
- Fix: none in Verbatim. A recurrence is matched to this entry by the failure's words "its own code ended ... ago, and Windows has yet to finish ending it", with seconds in the gap; with milliseconds they do not show that Windows held the exit, and the log's times say what took the test's time. The words "its own code still runs" mean something else: with little time in "did not exit within", the test's earlier waits took it, and the log's times say which; with seconds, it is not this entry: the log's times say which step took them, and lines of separate launches stopping together are the entry on every guardian start held at once.

## Core's closing line missing after a stall

- Test: `verbatim-guardian`'s `logs::a_launch_s_folder_holds_every_log`, locally, once in one whole run under heavy load on 2026-12-28.
- How: Core's log has "Core has quit; the process ends" and no "the log ends" after it.
- Cause: the log's writer did not write the line within the 1.1 seconds Core waits for it (`finish` in `crates/verbatim-process-record/src/log.rs`). The guardian saw Core's exit 1.30 s after the line before, and no launch of the run whose log was kept wrote a line for 0.76 s of that. What held the writer is not shown.
- Fix: none; the bound is what keeps a stuck disk from holding a quit. A recurrence is matched to this entry by more than 1.1 s between "Core has quit" and the guardian's "Core exited". Less than that is not this entry.

## Readers' exits not seen by Core's exit bound

- Test: `verbatim-guardian`'s `recorded::core_leaves_in_order_and_records_each_readers_exit`, locally, once in one whole run under heavy load on 2026-12-28. Another launch of that run reached the same bound.
- How: the quit's lines hold no "exit code", and Core's log says "a reader had not exited by Core's exit bound".
- Cause: outside Verbatim for the two readers the log shows. Their logs had ended 2 s before the bound, and the guardian still found them in the job after Core's exit and saw them exit 2.18 s after their last lines, of which their own code can take 1 s. What held Windows is not shown; it may be what the entry on a guardian's exit seen seconds after its last line describes.
- Fix: none in Verbatim. A recurrence is matched to this entry by the readers' "the log ends" lines standing well over a second before Core's warning. A reader with no such line was still running, and is not this entry.

## A guardian test's folder kept as its processes have just exited

- Tests: `verbatim-guardian`'s `logs::the_end_of_the_session_writes_the_guardian_s_last_lines`, twice (run 51924481993, 2026-12-26, at acadee1e6, and run 52253163033, 2026-12-28, at 7f3f38f0c), and `asked::a_start_is_withdrawn_with_the_core_that_asked_for_it`, twice (run 53181841004, 2027-01-01, at 339c885c0, and run 53190095054, 2027-01-01), each on GitHub's ARM64 runner. Not brought back locally in runs made for it, four and eight at once.
- How: its assertions passed, then the removal of its folder failed with "The process cannot access the file because it is being used by another process. (os error 32)".
- Cause: inferred, not proven. `provjobd.exe`, which is no program of Verbatim's or of the tests', had Core's program open in all three failures that name who did, and in the two of 2027-01-01 the test's second Core had started about 0.1 seconds before: it seems to open the program of each new process for a moment without sharing its removal. A test's programs are hard links to the build's (`crates/verbatim-guardian/tests/guardian/copies.rs`), and Windows lists the users of the file, not of one link, so other tests' programs are named beside it. They say nothing of the failed test: only a holder of the link itself refuses its removal.
- Fix: since 2027-01-02 a removal waits, for at most 2 seconds, while a program from outside the tests holds a file (`crates/verbatim-test-temp/src/lib.rs`), and every other holder still fails the test at once. Not yet seen to meet `provjobd.exe` on GitHub. A recurrence is read for what follows that program's name. "from outside the tests" means that it held the file for all of the 2 seconds, or that another holder, named too, failed the test. Without those words it was created after the test, so it does not run all the time as the fix assumes. A failure that says nothing was kept any more means that the holder let go between the refusal and the look, and could not be told from one of Verbatim's. The failure also names read-only files and programs that run, neither of which stops a removal.

## A test's program held by Task Manager as it has just ended

- Test: `verbatim-test-temp`'s `a_folder_kept_says_which_file_and_by_which_process`, locally, once in one whole run on 2026-12-31, with Task Manager open.
- How: the last removal of its folder, just after the copied program was ended, failed with "Access is denied. (os error 5)".
- Cause: outside Verbatim. The test's own output names who had the program's file open a moment before: `Taskmgr.exe`, beside the program itself. Task Manager looks at each process it lists, and any test that removes a program it just ran can meet it.
- Fix: none; close Task Manager before a whole run. A recurrence is matched to this entry only by `Taskmgr.exe` among the processes that the failure names.

## A guardian test's link to eSpeak NG's data refused

- Test: `verbatim-guardian`'s `launches::a_launch_that_never_asks_does_not_hold_the_instance`, locally, once on 2027-01-01 in the second half of the unit tests of a `cargo xtask check`. The launch tests passed twice by themselves after it.
- How: before any program started, the 64th file of the test's own copy of `espeak-ng-data`, `la_dict`, could not be linked (`copy_folder`, `crates/verbatim-guardian/tests/guardian/copies.rs`): "Access is denied. (os error 5)".
- Cause: not shown. Links to one file made and removed by twelve threads at once, 3,389 of them, were all accepted, so that alone is not it. The other tests' synthesizer hosts read the same files, through their own links, at that time.
- Fix: none yet. A recurrence is read for the file named, the next in the folder after the last one linked.

## A killed child's exit code missing from the agent's job

- Test: `verbatim-agent`'s `process::tests::killing_a_launched_child_ends_what_it_started_and_the_job_records_both_exits`, locally, once on 2026-12-09 during a guardian build's `cargo xtask check`; it passed on the rerun and in the check after.
- How: the recorded exit code was `None` where `Some(1)` was expected.
- Cause: not yet known; the test's code was not changed by the build in which it failed.
- Fix: none yet. A recurrence is read for the order of the job's exit notification and the test's read of the code.

## Windows refuses to launch a program file just built

- Scenario: any, locally, soon after a build: `text_box_keys` on 2026-12-29, about 15 s after one, and `settings_dialog` on 2026-12-31, seconds after one, with 5 GB free on F:.
- How: both starts of `verbatim-synth-host.exe`, 2 ms apart, failed with "The file or directory is corrupted and unreadable (0x80070570)", so Core had no synthesizer and ended. Seen so far for that program alone, though Core, the recorder and the guardian started from the same folder in the same second. The runner may name the failure only as "(exited before it could be opened)": Core's log holds the error, and `target/e2e-stage/logs` keeps it after a rerun empties `target/e2e-runs`.
- Cause: not known. The staged file was byte for byte the built one and launched in the next runs; the F: drive is a ReFS developer volume, reported healthy; copying a program and starting it at once, 20 times, never failed.
- Fix: none yet. A recurrence is matched by the error's number, and the failed run's folder is kept before a rerun empties it.

## The guardian's cut run cannot ask Core to quit

- Test: `verbatim-guardian`'s `cut_turns::a_run_cut_at_every_line_replays`, locally, under load, once in about 1,770 runs (2027-01-01).
- How: it panics in `quit`, which connects to Core's control pipe (`crates/verbatim-guardian/tests/guardian.rs` 551). "did not end within 10s" beside it only means that the scoped `AwaitIdle` held the child.
- Cause: not known; the panic's message was not kept.
- Fix: none yet. A recurrence is matched to this entry by the panic's place, and the text after "panicked at" with that place says why the connection failed.

## Core's thread is stuck in a turn

- Scenario: `address_bar`, locally, once, in the run whose guardian started at 18:23:28 UTC on 2026-12-31, before any key was pressed.
- How: "the speech connection failed: Verbatim closed the connection". The guardian logged "Core's thread is stuck in a turn; it is ended" for Core's first generation, and started another. Core's own warning, "a turn of Core's thread ran past the Core activity limit", gave the turn 18.9 s, and one 16 s before it 3.2 s.
- Cause: not proven. A stalled disk is suspected: Windows recorded 57 writes to F: of 31 to 52 s, by another worktree's build, all ending at 18:22:47, 41 s before that guardian started (the ReFS operational log, event 147). It recorded none of over 30 s during the turn. A later run replaced the dump and the recording before they were read.
- Fix: none yet. A failed run's folder under `target/e2e-artifacts/history/address_bar` now keeps its `recording`, which a recurrence is read from:
  - `crash-core-<pid>-1-hang.dmp`, in cdb. `~0k 40` shows where Core's thread was, if `.time` puts the dump within the turn. `!runaway 7` gives the processor time of each thread since it started: less than the turn took means that the thread waited for the rest.
  - `recording.sqlite`: the last call of Core's thread before the warning, and how long it took, by the views `calls` and `unanswered`. A gap between two lines with no call open is no call of Windows' that Core makes, as a page read from the disk is not.
  - Events 147 and 170 of the ReFS operational log, for the disk at that time.
