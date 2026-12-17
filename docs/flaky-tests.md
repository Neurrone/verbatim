# Known failing and flaky tests

The one list of tests and scenarios known to fail intermittently, or consistently, for a known reason. Check it before debugging a failure, and before rerunning or running a baseline: a failure that matches an entry is already understood.

Each entry gives the exact name, how it fails, how often and where, the cause when known, and when the fix is expected. Failure counts are from the dates given, on the development machine ("locally") or GitHub's runner. When a fix lands, delete the entry; history lives in git. When a new failure is explained, add an entry here and link to the work that owns the fix. In the rewrite, a live failure that the replay of its world does not reproduce is triaged as [the rewrite's design](design/rewrite/design.md#scenarios-and-recordings) says, before it is entered here or rerun. Every entry is fixed, names the rewrite's phase that reaches its cause, or has its test taken out of GitHub's runs with the reason and what would let it run there again; a local-only scenario gives the same reason in its scenario file's `local-only` line.

## UI Automation focus never delivered on GitHub's runner

- Scenario: `explorer_focus`, the rewrite's (run 48535634044, 2026-12-10, at 97f1f1e66, its first run on GitHub's runner), local-only since (Claude, 2026-12-10): as the folder window opened, "File Explorer" was said for its pane 3.1 s after the event's trace began, and the list item "Inner", which the video shows focused and the agent read as the focus, was never said in 75 s. Core's focus stayed the pane, with nothing pending or asked (`focus.txt`), and the runner was idle (processor 6.6%, disks' queue 0). The run's logs are at info and the build keeps no input ring, so whether the listener received the item's focus is not shown. The process the harness dumped, 8028, is the guardian, not Core.
- Cause: UI Automation never delivered the focus to the listener's desktop-wide handler. This is the fault "A new process's focus events reach the desktop-wide handler late or not at all" ([UIA faults](../books/dev/src/reference/uia-bugs.md)); a focus UI Automation never delivers is lost, as in NVDA ([ADR 0001](../books/dev/src/reference/adr/0001-focus.md), its limits).
- Fix: none in Verbatim; a recurrence on GitHub is matched to this entry.

## NVDA repeats Notepad's title as it comes forward

- Run: an NVDA run of `switching_windows` (`cargo xtask scenario nvda`, run token `mxbbslpk`, 2026-12-06); NVDA's other runs of it that day said the title once.
- How: in the step that brings Notepad forward, NVDA queued Notepad's window title, then "Text editor document alpha beta", then the title again, all within 10 ms of each other and 44 ms after the window came forward. The second title cut the document's line, so the step's speech was the title twice.
- Cause: not yet known. NVDA's log is not at debug level and shows only a 0.5 s freeze 30 s earlier, so which event made NVDA say the title again is not shown.
- Fix: none yet. A recurrence in a reference run is read with NVDA's log at debug level.

## The listener ends with a broken pipe as Verbatim quits

- Scenarios: `verbatim_menu_exit` and `explorer_focus`, the rewrite's, locally, each 1 of 3 runs on 2026-12-18.
- How: every step said what it should, then the run failed for the listener's exit code 5, `ReaderEnd::PipeBroke`.
- Cause: Core closes the listener's pipe as it quits, and in those runs an event, such as the closing menu's, was being written to it in the same millisecond. The write failed with "The pipe is being closed" (232) before the read saw the pipe's end, and the listener takes a failed write as a broken pipe (`listener.log`, 18:02:24.955 and 18:58:27.037 UTC). Outposts run the same shell (`exit_code` in `crates/verbatim-reader-rules-rewrite/src/shell.rs`), so one can end the same way.
- Fix: not yet built. The read alone decides how the pipe ended: a write that fails because the pipe is broken stops sending and waits for the read.

## The Open dialog said without its text

- Scenario: `dialog_in_notepad`, the rewrite's, locally, 1 of 10 runs and then 1 of 20 on 2026-12-17.
- How: Control+O said "Open dialog" where the snapshot has "Open dialog File name:".
- Cause: the dialog's text is read while Notepad is still building the dialog. In that run's recording the dialog's client answered `accChildCount` with 17 and `AccessibleChildren`, asked at once for 17, gave 8, so the "File name:" label was not among the children walked. In a run that said the text, the same call gave all 17. NVDA gathers a dialog's children by the same two calls (`_get_children`, `nvda/source/NVDAObjects/IAccessible/__init__.py` 1372 to 1417).
- Fix: none yet.

## A killed child's exit code missing from the agent's job

- Test: `verbatim-agent`'s `process::tests::killing_a_launched_child_ends_what_it_started_and_the_job_records_both_exits`, locally, once on 2026-12-09 during a guardian build's `cargo xtask check`; it passed on the rerun and in the check after.
- How: the recorded exit code was `None` where `Some(1)` was expected.
- Cause: not yet known; the test's code was not changed by the build in which it failed.
- Fix: none yet. A recurrence is read for the order of the job's exit notification and the test's read of the code.
