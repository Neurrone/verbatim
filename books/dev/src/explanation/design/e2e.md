# The end-to-end suite

How Verbatim's scenarios run against real applications: the scenario file, how a step ends, the desktop each run starts from, the files a scenario keeps and their checks, the real-API matrix, and the limits. [Running the suite](../../how-to/e2e.md) gives the commands. The rules it serves are [the testing standard](../../reference/testing.md) and [ADR 0008](../../reference/adr/0008-verification-without-recordings-of-nvda.md); the format of each file is in the code that parses it: [`verbatim-scenario`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-scenario/src/lib.rs) for the scenario and speech files, [`verbatim-e2e`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-e2e/src/lib.rs) for the live runs, and the [matrix file's header](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-protocol/matrix.txt) for the real-API matrix.

The scenario and speech formats become public contracts only in the extensions phase; until then a verb, an evidence kind or a fixture is added as a scenario needs it.

## Scenarios

A scenario is one plain-text file, `<feature>/scenarios/<name>.scenario`, under Core's features or the built-in extensions. Its stem names it everywhere: its test, its artifacts folder and its video. The runner finds scenarios by walking those folders, reading no list, so a scenario added to a folder is found, and two files with one stem fail the walk. The format is one statement per line, a step being a verb and its argument with its evidence on an indented `until` line below it, so a step reads as what a person would do.

The same file drives three runs: NVDA's reference run for the speech Verbatim is compared with, Verbatim's live run with its video, in which Verbatim records everything that reaches it from outside ([recording and replay](recording.md)), and the replay of that recording with no desktop. A scenario of what NVDA has no counterpart of, such as Verbatim's own menu, says `reference none`, and its snapshot stands alone.

Input is sent only while a window a fixture opened, or one of its dialogs, is in front, checked before each input; otherwise the run fails. A reader gesture is sent whatever is in front, since the reader's hook takes it before any application. A step's `then` lines act once the reader has begun to speak of what came before; the whole is one step with one evidence, because speech cut off cannot be told apart by what cut it.

The startup and exit scenarios say `start body`: the reader starts as the body's first step, so its startup speech is that step's. Such a scenario opens at most one fixture, a text box, so that the focus the reader starts on is known and the same on every machine. Every other scenario discards what is said before its body, so startup speech is asserted only there.

## How a step ends

A step ends on the application's evidence, then on the reader's speech having settled, never on a guessed timer. The test agent reads the evidence (the caret, the focus, a terminal's last line, the reader's exit) independently of either screen reader, so it is the same in every run. A step whose keys only move a caret while a text fixture is in front must wait on the caret, even for a key that moves nothing, so a caret the agent cannot read fails the step. A step that changes nothing the agent can read, such as a reader gesture or a lock key, ends `until handled`, on the reader's report that it handled the input. A `fault` step raises a fault in Verbatim's Core through its control plane and ends `until handled` too: on the control connection's end, a new Core in Verbatim's job and its readiness, then that Core's idle report, its speech held to the snapshot as any step's. Its scenario says `reference none`, since NVDA has no restart of this kind, and the time from Core's end, read from the guardian's line, to the new Core's focus utterance, with the recording's announcement it waited behind, is reported in the run's `restarts.txt`, never asserted. The guardian's lines each fault must write of the faulted Core are required, so a fault that took another path fails the run, and only exits recorded after the request, of processes gone before the new Core, are the fault's (Claude, 2026-12-20). A `fault crash-listener` or `fault crash-outposts` step crashes every running reader of the kind instead, through the agent, which starts a thread in each that raises an access violation, so the reader's own exception filter ends it; the step waits for each to exit with that exception's code and for a replacement in Verbatim's job, then for Core's idle report. Those exits, and Core's defect line of each end, are the crash's (Claude, 2026-12-20).

Settling differs by reader:

- **Verbatim's run:** once the evidence holds, the runner waits for the step's speech in the snapshot, then for the control protocol's idle report for the step's input: Core has handled every numbered key, every reader has answered a barrier, and its queue and speech are done. It never waits for idle alone, because idle can come before a late event reaches Core, as a File Explorer focus 2.08 s late did. Speech beyond the snapshot falls into the next step and fails there.
- **NVDA's run:** a capture loaded into NVDA reports when NVDA has executed the event carrying the evidence, or for `until handled` the script or pass-through of the input, with its event and speech queues empty. Each wait still ends no sooner than NVDA's 500 ms multi-press timeout after its last speech, so a key is not taken as a double press. A run in which NVDA speaks after a step's end and before the next step, or ignores a key it took for one it was sending, is refused and run again.

## The desktop each run starts from

Every run starts from one desktop, set without injecting input: what an earlier run left is closed (processes the agent launched by their own handles, harness windows, Notepad's harness tabs as tabs), every window is minimized as Show Desktop does, and the desktop is brought forward. A shown window that could not be minimized, such as a message box, fails the run at setup, because it would take the foreground whenever the window in front closed; a `WS_EX_NOACTIVATE` window, such as Windows 11's Widgets board, is the exception, since Windows never brings it to the foreground. Every window the harness opens has a title holding the run's token, written `{run}` in the speech files so runs compare.

A fixture is a named setup implemented once in the runner, with up to three parts: what exists before the reader starts, what runs once it is ready, and its cleanup.

The suite never runs against a developer's own build or settings. A local run first builds Verbatim's executables (`cargo build -p verbatim-guardian -p verbatim-core-shell -p verbatim-reader-windows -p verbatim-recorder -p verbatim-synth-host`, once per test binary), so it cannot stage one older than its source, then copies them, the Windows Forms text box and their data into `target/e2e-stage` and writes a fresh `settings.toml` there (`Settings::for_e2e`). Every run speaks through eSpeak NG into a silent device that plays at real-time speed (`VERBATIM_TEST_AUDIO=null`), so silent and audible runs differ only in the device and each utterance takes its real duration. The guardian restarts a Core stuck in one turn, as in normal use ([ADR 0010](../../reference/adr/0010-the-guardian.md)).

Windows Terminal runs every window of an installation in one process, which once crashed in UI Automation and ended every session in it. So the terminal scenarios drive a pinned portable copy whose window class and mutex differ from an installed one's; every program the harness starts without a console gets none (`CREATE_NO_WINDOW`), so none opens in the developer's terminal; and the agent names every other Windows Terminal process and its console hosts to Verbatim in `VERBATIM_IGNORE_PIDS`, whose events Core refuses. UI Automation's own work for any desktop-wide client still runs inside those processes, as it does for NVDA.

A run holds the workspace's run lock, `target/e2e-run.lock`, from before it clears its artifacts until it has archived them, so two runs cannot delete each other's files. Every xtask command runs in a job object that ends everything it started when the command exits (`xtask/src/contain.rs`).

## The files a scenario keeps

Committed beside the scenario, in the folder named after it: `recording.jsonl`, Verbatim's recording of a live run; `nvda.txt`, NVDA's reference speech, written by the runner and never edited; and `snapshot.txt`, Verbatim's expected speech, written by `cargo xtask scenario accept` and reviewed.

The two speech files share one layout so they read side by side: a heading per body step, then a line per utterance, `say` heard in full, `cut` not heard to its end, `sound` and `tone`, and `nothing` so that silence is never an omission. The snapshot is exact, since a recording's speech is the same on every replay. A step where it differs from NVDA's speech carries a `differs` line citing the parity entry that explains it; a step equal to NVDA's carries none, so a stale citation fails.

Each live run is judged against the replay of its own recording: a run whose replay differs from its live speech is a defect in the replay or the recording, found to its root cause. `cargo xtask scenario replay` holds a scenario's recording to its snapshot, by the comparison the live run uses (`verbatim_scenario::held`), and never reads `nvda.txt`; `cargo xtask e2e <scenario> --keep-recording` keeps a run's recording only where that holds and the replay is exact.

`cargo xtask ci` checks on every host, with no NVDA: each scenario parses with evidence on every body step and a unique stem; each speech file's headings are the scenario's body steps in order; a `reference none` scenario has no `nvda.txt`; and each `differs` line cites a parity entry that exists, on a step that differs.

A live run's artifacts, not committed, are in `target/e2e-artifacts/<name>`, and losing one fails the run. A failed run also records what the desktop was doing: the wait chains of the windows involved, the machine's load, and minidumps of Verbatim's processes and of any application not responding, all within one 60-second deadline, the minute GitHub's step limit leaves. None of this is a retry: a failed scenario is reported once and never rerun.

A scenario also fails after its body for every remote-operation fallback in an outpost's log, since each fallback until then passed unseen behind speech that came out right.

## How CI runs the suite

CI's `e2e` job runs the scenarios in groups on separate runners at once. The `plan` job chooses the fewest groups whose estimates are each within 9 minutes, from the median durations in `xtask/e2e-durations.txt`, so the 11-minute step limit leaves a minute's margin and a minute for a failure's dumps; nobody edits the count, and a single scenario over 9 minutes fails the plan. A coverage run multiplies every estimate by its measured slowdown (`COVERAGE_SLOWDOWN`, `xtask/src/plan.rs`) and gets more groups rather than longer ones. Each group checks that the test binary's scenarios are the plan's, so none is dropped silently.

A local-only scenario, one needing what GitHub's Windows Server runner lacks such as Windows 11 Notepad, says so with its reason in its `local-only` line, the one place this is recorded. CI leaves it out and sets `VERBATIM_E2E_SKIP_LOCAL_ONLY=1`, so one run there anyway fails rather than passes; the skip never comes from detecting the machine, so a local run cannot lose a scenario silently.

## The recording of a run

Every run is recorded by Verbatim itself unless turned off: the guardian starts its recording process, which at the `video` level copies the screen into ffmpeg, before it starts Core. The recording's audio is Verbatim's own rendering, not a capture of an audio device, so a run can be heard live over Remote Desktop while it is recorded. The runner marks each step in the recording before it sends the step's input, so the recording says which step what followed belongs to. After the run the harness checks the recording: it loads, nothing failed to seal, and the video's frames reach the end of the body. [Recording and replay](recording.md) gives the recording process's rules.

## The real-API matrix

`crates/verbatim-protocol/matrix.txt` says, for every batch step, ask, read, event and act in `verbatim-model`'s lists, whether each Windows API column supports it, with the test module that proves it, or plans it in a named roadmap phase, or does not apply with a reason. A row adds a `live:` line for each quirk of its call in [the UIA faults](../../reference/uia-bugs.md) that needs a second client, which the matrix's single-client tests cannot produce. `cargo xtask ci` holds the rows to the lists, the cells to the test modules and the remote-program emitter table to the contract suite ([`verbatim-api-matrix`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-api-matrix/src/lib.rs)).

Each supported cell has one test per outcome its row's kind requires, against mockapp's scripted provider and, where a supported application uses the cell, a real one: a read's value, its miss variant and its element gone; a step's value, gone and hang; an event's delivery and order; an act's effect and gone. A read that cannot miss through its API has no miss test, and a read whose failure is its column's `step Read`'s is tested there once. Every test ends by checking its arena empty, so a COM object kept past its job fails. The tests need the desktop, so they are ignored and run by hand.

## Limits

- Speech NVDA says after its own report and the multi-press timeout is counted in the next step; only a difference between NVDA's two runs or in `nvda.txt`'s diff shows it. None came in the 10 seconds measured runs waited (2026-12-17).
- NVDA's speech in `switching_windows` varies from run to run, saying a window's title again or "not selected" where the committed runs do not; the cause is not established, so `nvda.txt`'s diff is read before it is committed.
- A step whose effect the agent cannot read, such as a value changing in place, ends on the reader's report and settling alone.
