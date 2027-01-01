# Logging and support tools

User-facing logging, the log viewer and its commands, the speech viewer, and the support tools beside them; and the rewrite's own checks and cleanup.

Rules: NVDA's behaviour in [logging](../nvda/logging.md); [the security model](../design/security-model.md), L3.

Designs: [logging and latency](../../books/dev/src/reference/adr/0011-logging-and-latency.md) for the levels, the categories, the line and each launch's log files; to be written, the in-memory ring, and the tracing spans and panic dumps brought into one log.

## The work

### Own work

- [x] User-facing log levels, `settings.toml`'s `log_level`, and categories, one typed call each ([verbatim-log](../../crates/deterministic/verbatim-log/src/lib.rs)).
- [x] Logging to a file: each launch's folder, with standard error and panic lines in `verbatim.log`.
- [ ] Settings that switch categories on, and one log for tracing and panic dumps.
- [ ] The log viewer readable with Verbatim at every level and category.
- [ ] Commands to open the log viewer, report the most recent error and cycle the log level at run time.
- [ ] The in-memory log ring and a minimal log viewer window, built during the extension host piece so that module failures and rule provenance can be read; the Verbatim+F1 focus report is `navigatorObject_devInfo` below.
- [ ] The installer carries the event recorder, `verbatim-event-record`, so a user can record what an application raises while Verbatim runs (Dickson, 2026-12-28). `verbatim-recorder`, which records a run's screen and sound, is another program.
- [ ] No content in logs at default levels ([security model](../design/security-model.md), L3), tested by scanning a full suite run's logs for planted text. Built: every scenario fails on its own random document text at the default level; a full suite run has not been scanned.
- [ ] A run's video goes on after a UAC prompt, a lock or a change of resolution, at the first of which it ends today.
- [ ] The clean-up of old launches' logs leaves a folder whose name is no process id, such as one kept by hand, which it deletes today (`crates/verbatim-process-record/src/launch_logs.rs`).

### Logging, the log viewer and support tools

- [ ] **`navigatorObject_devInfo`**: Logs information about the current navigator object which is useful to developers and activates the log viewer so the information can be examined. `nvda/source/globalCommands.py:3278`. NVDA shows a program's name and version as the program writes them (`nvda/source/appModuleHandler.py` 900 to 913), where a rule's `application-version` keeps the numbers alone, so the report needs the text: it asks for it as the command is pressed, by the request that a rule's version has, and no version is read at a focus for it.
- [ ] **`log_markStartThenCopy`**: Mark the current end of the log as the start of the fragment to be copied to clipboard by pressing again. `nvda/source/globalCommands.py:3304`.
- [ ] **`openUserConfigurationDirectory`**: Opens NVDA configuration directory for the current user. `nvda/source/globalCommands.py:3334`.
- [x] **Setting `general.loggingLevel`**: default string(default="INFO"). `nvda/source/config/configSpec.py:29`. not applicable: Verbatim's log levels are its own (`log_level`), and are not matched with NVDA's.
- [ ] **Setting `debugLog.hwIo`**: default boolean(default=false). `nvda/source/config/configSpec.py:336`. Generated.
- [ ] **Setting `debugLog.MSAA`**: default boolean(default=false). `nvda/source/config/configSpec.py:337`. Generated.
- [ ] **Setting `debugLog.UIA`**: default boolean(default=false). `nvda/source/config/configSpec.py:338`. Generated.
- [ ] **Setting `debugLog.audioDucking`**: default boolean(default=false). `nvda/source/config/configSpec.py:339`. Generated.
- [ ] **Setting `debugLog.timeSinceInput`**: default boolean(default=false). `nvda/source/config/configSpec.py:342`. Generated.
- [ ] **Setting `debugLog.speech`**: default boolean(default=false). `nvda/source/config/configSpec.py:344`. Generated.
- [ ] **Setting `debugLog.speechManager`**: default boolean(default=false). `nvda/source/config/configSpec.py:345`. Generated.
- [ ] **Setting `debugLog.synthDriver`**: default boolean(default=false). `nvda/source/config/configSpec.py:346`. Generated.
- [ ] **Setting `debugLog.nvwave`**: default boolean(default=false). `nvda/source/config/configSpec.py:347`. Generated.
- [ ] **Setting `debugLog.annotations`**: default boolean(default=false). `nvda/source/config/configSpec.py:348`. Generated.
- [ ] **Setting `debugLog.events`**: default boolean(default=false). `nvda/source/config/configSpec.py:349`. Generated.
- [ ] **Setting `debugLog.bdDetect`**: default boolean(default=False). `nvda/source/config/configSpec.py:353`. Generated.
- [ ] **Setting `featureFlag.playErrorSound`**: default integer(0, 2, default=0). `nvda/source/config/configSpec.py:372`. Generated.
- [ ] **Dialog `LogViewer`** `nvda/source/gui/logViewer.py:19`.
- [ ] **Menu item "View log"** `nvda/source/gui/__init__.py:679`.
- [ ] **Menu item "Refresh F5"** `nvda/source/gui/logViewer.py:51`.
- [ ] **Menu item "Save as Ctrl+S"** `nvda/source/gui/logViewer.py:54`.
- [ ] **Menu item "Exit"** `nvda/source/gui/logViewer.py:58`.
- [ ] **Menu item "Log"** `nvda/source/gui/logViewer.py:61`.

### Speech viewer

- [ ] **`toggleSpeechViewer`**: Toggles the NVDA Speech viewer, a floating window that allows you to view all the text that NVDA is currently speaking. `nvda/source/globalCommands.py:3786`.
- [ ] **Setting `speechViewer.showSpeechViewerAtStartup`**: default boolean(default=false). `nvda/source/config/configSpec.py:168`. Generated.
- [ ] **Setting `speechViewer.autoPositionWindow`**: default boolean(default=True). `nvda/source/config/configSpec.py:169`. Generated.
- [ ] **Setting `speechViewer.x`**: default integer(). `nvda/source/config/configSpec.py:173`. Generated.
- [ ] **Setting `speechViewer.y`**: default integer(). `nvda/source/config/configSpec.py:174`. Generated.
- [ ] **Setting `speechViewer.width`**: default integer(). `nvda/source/config/configSpec.py:175`. Generated.
- [ ] **Setting `speechViewer.height`**: default integer(). `nvda/source/config/configSpec.py:176`. Generated.
- [ ] **Setting `speechViewer.displays`**: default string_list(). `nvda/source/config/configSpec.py:177`. Generated.
- [ ] **Dialog `SpeechViewerFrame`** `nvda/source/speechViewer.py:21`.
- [ ] **Menu item "Speech viewer"** `nvda/source/gui/__init__.py:682`.

### The old product's features

- [ ] Re-add: What is left of the old product's trace: an outpost attached by hand to a running application (`--attach <pid>`), which tried a reader without Core by printing as lines of JSON what it would tell Core; the replay of a dump naming the commits that the dump's build and its own were made from, with a warning where they differ, one is unknown or either had uncommitted changes (`source_lines`, `legacy:crates/verbatim-replay/src/main.rs`); and whether the build had uncommitted changes, which the old dump's header said beside the commit. A log's header names the commit alone (`Header`, `crates/deterministic/verbatim-recording-line/src/line.rs`), and nothing reads the `VERBATIM_UNCOMMITTED_CHANGES` that `build-support/source_commit.rs` sets. Their old tests are those of `source_lines` and the header's round trip, `round_trips_header_base_state_and_inputs` in `legacy:crates/verbatim-core/src/dump.rs`; `--attach` had none. The rest is built, with its tests: [the ring, checkpoints and dumps](../../books/dev/src/explanation/design/dumps.md).

### Checks and cleanup

The rewrite's own tests, checks, test tooling and cleanup, which no feature depends on. They are done between phases, or when something needs one, and do not wait for this phase.

- [ ] Acrobat Reader and Notepad++ in the job that tests real applications on GitHub, once that job has proved reliable with VLC.
- [ ] The live scenarios marked `local-only` tried on GitHub (Dickson, 2026-12-26). Each that passes there repeatedly runs there on every push, and the rest keep the mark with the reason that the trial found:
  - *All of them on the Windows 11 ARM64 runner* (`windows-11-arm`), where the real-API matrix already runs and no live scenario has. It is Windows 11 Enterprise 25H2 with Edge, by [its software list](https://github.com/actions/runner-images/blob/main/images/windows/Windows11-Arm64-Readme.md). To learn first: whether it has Windows 11's Notepad, which the list does not say, and if not, whether the job can install it from the Microsoft Store by `winget`; and how long the synthesizer and a run take there. It would be the first live run on ARM64.
  - *`address_bar` and `web_page_lines` on Windows Server:* both passed there, and `address_bar` failed in 1 of its 2 runs with the present start, because that start minimizes Edge and waits for a control of the taskbar to take the focus, which did not happen within 5 seconds. They lose the mark once the start switches to a window of the harness's own, whose focus it can rely on, instead of the taskbar.
  - *`folder_options` on Windows Server:* its controls listed there and on Windows 11 and compared. If the General page's radio buttons, the check boxes and enough of the View page's tree are the same, the scenario uses only those and loses its mark. That they differ is so far a claim that nobody checked.
  - *The three that open a folder in File Explorer* fail on Windows Server for a cause not found ([flaky tests](../flaky-tests.md)).
- [ ] The phase-end architecture review of what changed since the layout audit, which is held and decided ([architecture](../../books/dev/src/explanation/architecture.md)).
- [x] The VM's crash-dump script (`vm/scripts/Enable-VerbatimCrashDumps.ps1`) rerun as administrator on the VM, now that it names the rewrite's processes.
- [x] `verbatim-process` no longer depends on the reader rules, so a change to them no longer rebuilds and retests the ten crates that reached them only through it. The rule for whether a run has ended, which both use, is `crates/deterministic/verbatim-windows-calls/src/ended.rs`.
- [ ] The end-to-end end-of-run check failing on a read error. Missing: the listing of the crash dumps made before the run, where an error counts as "not configured" and turns the dump check off in silence (`crash_dumps`, `crates/verbatim-e2e/src/scenario/collected.rs`).
- [ ] No scenario deleted without Dickson's approval, naming what still covers it. A standing rule.

Each kept crate is checked for unwritable invalid states, no value standing for a miss, and no hand-written concurrency:

- [x] `verbatim-agent`, `verbatim-term-sim`, `verbatim-test-console` and `verbatim-faults`.
- [x] The tools: `verbatim-inspect`, `workspace-hack` and the `cargo xtask` commands.
- [ ] `verbatim-trace-waits`, which reads a missing event field or an unknown thread as process or thread 0, Windows' idle process (`crates/verbatim-trace-waits/src/collect.rs`), and has no symbols of the system's DLLs in a trace made on ARM64 (`src/server.rs`).

## Exit

- A user reproduces a bug, opens the log viewer and reads what happened without developer tooling.
- Every item but those of "Checks and cleanup" checked or ruled; each difference from NVDA's speech has its parity entry; the area's NVDA reference runs retired once its NVDA items are built.

## Progress

Out of scope: 0 rows.
