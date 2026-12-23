# Known failing and flaky tests

The one list of tests and scenarios known to fail intermittently, or consistently, for a known reason. Check it before debugging a failure, and before rerunning or running a baseline: a failure that matches an entry is already understood.

Each entry gives the exact name, how it fails, how often and where, the cause when known, and when the fix is expected. Failure counts are from the dates given, on the development machine ("locally") or GitHub's runner. When a fix lands, delete the entry; history lives in git. When a new failure is explained, add an entry here and link to the work that owns the fix. In the rewrite, a live failure that the replay of its world does not reproduce is triaged as [the rewrite's design](../books/dev/src/reference/adr/0007-the-rewrite.md) says, before it is entered here or rerun. Every entry is fixed, names the rewrite's phase that reaches its cause, or has its test taken out of GitHub's runs with the reason and what would let it run there again; a local-only scenario gives the same reason in its scenario file's `local-only` line.

## UI Automation focus never delivered on GitHub's runner

- Scenario: `explorer_focus`, the rewrite's (run 48535634044, 2026-12-10, at 97f1f1e66, its first run on GitHub's runner), local-only since (Claude, 2026-12-10): as the folder window opened, "File Explorer" was said for its pane 3.1 s after the event's trace began, and the list item "Inner", which the video shows focused and the agent read as the focus, was never said in 75 s. Core's focus stayed the pane, with nothing pending or asked (`focus.txt`), and the runner was idle (processor 6.6%, disks' queue 0). The run's logs are at info and the build keeps no input ring, so whether the listener received the item's focus is not shown. The process the harness dumped, 8028, is the guardian, not Core.
- Cause: UI Automation never delivered the focus to the listener's desktop-wide handler. This is the fault "A new process's focus events reach the desktop-wide handler late or not at all" ([UIA faults](../books/dev/src/reference/uia-bugs.md)); a focus UI Automation never delivers is lost, as in NVDA ([ADR 0001](../books/dev/src/reference/adr/0001-focus.md), its limits).
- Fix: none in Verbatim; a recurrence on GitHub is matched to this entry.

## NVDA repeats Notepad's title as it comes forward

- Run: an NVDA run of `switching_windows` (`cargo xtask scenario nvda`, run token `mxbbslpk`, 2026-12-06); NVDA's other runs of it that day said the title once.
- How: in the step that brings Notepad forward, NVDA queued Notepad's window title, then "Text editor document alpha beta", then the title again, all within 10 ms of each other and 44 ms after the window came forward. The second title cut the document's line, so the step's speech was the title twice.
- Cause: not yet known. NVDA's log is not at debug level and shows only a 0.5 s freeze 30 s earlier, so which event made NVDA say the title again is not shown.
- Fix: none yet. A recurrence in a reference run is read with NVDA's log at debug level.

## The Open dialog said without its text

- Scenario: `dialog_in_notepad`, the rewrite's, locally, 2 of 77 kept runs in the probe of 2026-12-19, after 1 of 10, 1 of 20 and 1 of 20 on 2026-12-17 and 2026-12-18.
- How: Control+O said "Open dialog" where the snapshot has "Open dialog File name:".
- Cause: Notepad cuts `AccessibleChildren` short while it lays the dialog out. In each failing run's recording the dialog's client answered `accChildCount` with 17 and `AccessibleChildren`, asked at once for 17, gave 8, so the "File name:" label was not among the children walked; in the runs that said the text, the same call gave all 17. The probe's recordings were scratch files and are not kept. NVDA makes the same two calls once (`_get_children`, `nvda/source/NVDAObjects/IAccessible/__init__.py` 1372 to 1417) and has the same exposure.
- Fix: none; accepted as Notepad's, as NVDA's (Claude, 2026-12-19). A read cut short logs a handled line, "AccessibleChildren answered fewer children than accChildCount", with both counts, so a recurrence is matched to this entry from the log.
- Why no wait: a capture on 2026-12-19 over 20 openings each of Notepad's Open and Save As dialogs, a message box and the Font dialog found no WinEvent or UI Automation event that reliably follows layout completion (`EVENT_SYSTEM_DIALOGSTART` came before completeness in 10 of 20 Open runs and after it in all 20 Save As runs; creates continued up to 344 ms after), and NVDA hooks none of `DIALOGSTART`, `REORDER` or `CREATE` (`nvda/source/IAccessibleHandler/internalWinEventHandler.py` 34 to 61), so the decision stands.

## Every guardian start held for seconds at once on the development machine

- Tests: any of `verbatim-guardian`'s that waits for a line or an exit, locally, three times on 2026-12-23, each within a minute of a build: at 00:20 about 20 tests of a whole run, at 00:53 three, and at 02:18 `a_video_has_the_sound_of_its_recording`, which saw no "Core started" in its 10 seconds.
- How: at 00:20 no process of some 15 separate launches wrote a line for 9.25 s, those already running included. At 00:53 three guardians wrote their first line within 25 ms of each other, just before their tests' limit.
- Cause: outside Verbatim, since separate programs that share nothing stopped together. What held them is not shown. The virtual machine's disk is suspected for two of the three: Windows' hourly latency record for F: (the ReFS operational log, event 170) has opens and last closes of up to 7 s in the hour of 00:53, and 193 writes of 2 to 10 s in that of 02:18, but nothing over 1 s in that of 00:20. Writing 4 GB at once, and starting programs just built or changed, did not bring it back.
- Fix: none in Verbatim. A recurrence is matched to this entry by separate launches' lines stopping together. The first line of a guardian started in it narrows the cause: `loaded` is the time from its creation to its `main`, and `logging` the time to its log's start, which holds `loaded`, the exit of a Verbatim it replaces and the making of its log folder. Event 170 for that hour says whether the disk was slow in it.

## A traced run's tests past their 10 seconds beside a build

- Tests: `verbatim-guardian`'s `mid_run::a_recording_begun_in_mid_run_replays_from_its_first_checkpoint` and `reader_checkpoints::each_reader_writes_whole_checkpoints_in_a_traced_run`, locally, in two whole runs in two worktrees on 2026-12-23, each beside other builds; the reruns passed.
- How: the test's child on a desktop of its own "did not end within 10s".
- Cause: the time the live processes take beside a build. Alone the first takes 4.3 s and the second 1.7 to 1.9 s. Beside a `cargo check` of 12 jobs, three runs each, the first took 8.5 to 9.3 s, and the second 8.9 s once and passed 10 s twice, its child having used 0.03 and 0.13 s of processor time. What grew most is the time in which Core is asked, one request after another, whether it is idle: each request goes to every reader and back.
- Fix: none yet; what to cut is the number of requests made one after another. The failure says the processor time the child used, which tells one that waited from one at work.

## A guardian's exit seen seconds after its last line

- Tests: `verbatim-guardian`'s `a_fast_fail_as_core_exits_stops_verbatim` and `a_killed_core_is_restarted`, locally, once each, in one whole run on 2026-12-23, beside other builds. Three later runs passed, as did three runs of each beside a `cargo check` of 12 jobs, in at most 3.4 s.
- How: the guardians wrote "the log ends" at 11:34:31.4 and 11:34:33.0, and the tests' 10 s waits for their exit ran out.
- Cause: not known. After that line the guardian waits only for its log's writer, at most 1.1 s, and returns from `main`. The machine did not stand still, since another worktree's build went on writing files, and no operation on F: took over 2.4 s in that hour (event 170 of the ReFS operational log).
- Fix: none yet. The failure names the threads the guardian still has: none or an unnamed one means that only Windows had yet to end it.

## A failed launch's copied guardian that cannot be removed

- Test: `verbatim-guardian`'s `logs::a_launch_that_fails_prunes_no_older_launch`, locally, four times on 2026-12-22: at 15:32, twice within ten seconds at 18:18 in two worktrees, and once in 20 runs of it alone.
- How: every assertion passes, then its folder's removal panics with "Access is denied. (os error 5)", and the copied `verbatim-guardian.exe` is left in it.
- Cause: Explorer had the copy in use. Asked throughout 20 runs which processes used the file (`FileProcessIdsUsingFileInformation`), Windows named only the guardian itself in 19, and `explorer.exe` too in one, from 9 ms before the guardian's exit was seen until at most 4 ms after it. That the failing runs are those where Explorer still had it at the removal is inferred: none failed while being asked. The test's own handles are not the cause: with them still open the copy was removed at the first try, 10 times of 10.
- Fix: none yet. The guardian shows its message box there, and the test closes it at once and removes the copy.

## A killed child's exit code missing from the agent's job

- Test: `verbatim-agent`'s `process::tests::killing_a_launched_child_ends_what_it_started_and_the_job_records_both_exits`, locally, once on 2026-12-09 during a guardian build's `cargo xtask check`; it passed on the rerun and in the check after.
- How: the recorded exit code was `None` where `Some(1)` was expected.
- Cause: not yet known; the test's code was not changed by the build in which it failed.
- Fix: none yet. A recurrence is read for the order of the job's exit notification and the test's read of the code.
