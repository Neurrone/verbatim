# Scenarios, recordings and the real-API matrix

The format, the runner's NVDA runs and live runs, and the files' checks are built ([the crate's guide](../../../books/dev/src/reference/crates/verbatim-scenario.md)); the headless replay is built but for `accept`; the real-API matrix's file, its rows' check and its test crate's scan are built, with 29 cells `supported` and the rest planned or not applicable; the contract suite and its check are built, and the converter is not, and what else is marked planned below is written with the first scenario that needs it (Claude, 2026-12-04).

The skeleton phase's design of the scenario file, the recording's markers, named fixtures, the files a scenario produces, how the runner finds scenarios, how today's scenarios convert, and the real-API matrix's file with its build check. The rules it serves are [the design](design.md)'s "Scenarios and recordings", "World capture", "Verifying extensions" and "Three kinds of test", and [the testing standard](../../../books/dev/src/reference/testing.md); they are not repeated here.

Every choice in this document is Claude's (Claude, 2026-12-03), unless a line is dated otherwise. The scenario and recording formats become public contracts only in the extensions phase, with Dickson's approval then; until that phase, a verb, an evidence kind or a fixture is added here as a scenario needs it.

## The scenario file

One plain-text file per scenario, `<name>.scenario`, in the `scenarios/` folder of the feature or built-in extension whose behaviour it exercises. The name is the file's stem, unique across the repository; it names the scenario everywhere (`cargo xtask e2e <name>`, its artifacts folder, its video). The same file drives NVDA's two recording runs, each with the recorder beside NVDA capturing the world, and Verbatim's live run with video.

The format is line-based, so it reads in source as a list:

- One statement per line. A line starting with `#` is a comment; blank lines are ignored.
- The header comes first: fields, then fixtures.
- Then the body's steps under a line reading `body`. Optional setup steps come before them under a line reading `setup`, and optional teardown steps after them under a line reading `teardown` (both planned).
- A step is a verb and its argument. The line below it, indented and starting with `until`, names the evidence that ends it.
- Text arguments run to the end of the line. Text with a leading or trailing space, or empty text, is written as a JSON string in double quotes.

Reason for this form over TOML or Rust: a step reads as what a person would do, one per line, with no punctuation to step over; and the event recorder's steps file (`crates/verbatim-event-record/src/steps.rs`) already uses it, so the recorder that runs beside NVDA reads the same steps.

### Header fields

- `reference nvda`, the default, or `reference none <reason>` (planned): whether NVDA records the scenario. `none` is for what NVDA has no counterpart of, such as Verbatim's own menu and settings dialog, or a setting NVDA lacks, and for every terminal flood scenario (the design's "Scenarios and recordings"). A `none` scenario's world comes from Verbatim's live run ("Where Verbatim's own world is used").
- `parity <link>`: the parity ledger entry the scenario exercises, as a path with its anchor; optional, and repeated for several.
- `local-only <reason>`: as today's registry, the one record that a scenario is off GitHub's runs, with what would let it back.
- `group suite`, the default, `group demo` or `group measure` (planned): as today's groups. A measure scenario has no snapshot and no NVDA runs; a demonstration has both.
- `setting <key> <value>` (planned): a Verbatim setting changed from the fixed end-to-end settings. The runner's one table maps each setting to NVDA's configuration key; a setting with no entry there needs `reference none`.
- `start body` (planned): only in the startup and exit scenario, where the reader's start is the body's first step and its exit the last.
- `fixture <name> [<key>=<value>]...`: a named setup ("Fixtures"), in the order they run.

### Steps

Each verb maps to one request the end-to-end agent already serves, so every run drives the application identically. Input is sent only while a window the fixtures opened, or a dialog of one, is in front, which is checked before each input; otherwise the run fails:

- `press <keys> [<keys>]...`: key combinations, in today's key names (`downarrow`, `shift+rightarrow`, `numpaddelete`), pressed back to back, so that a key comes before the reader has spoken of the one before, or a reader gesture is pressed twice. NVDA can take such a key for one it is sending on itself and ignore it, and a recording where it did is refused: run it again, and report it if it is refused twice. `verbatim+<key>` is a reader gesture: the Verbatim modifier in Verbatim's runs, Insert in NVDA's, as compare mode presses it today.
- `hold <key> <times>`: one key held until Windows' default auto-repeat has pressed it that many times.
- `type <text>`: typed text.
- `invoke <automation id>` (planned): UI Automation's invoke on an element of the foreground window.
- `focus <automation id>` (planned): set the focus to an element, as the harness's `FocusByAutomationId`.
- `launch <image> [<argument>]...` (planned), with `launch-minimized` and `launch-without-foreground` as the harness launches terminals, mockapp and folders today.
- `front <fixture>`: bring a fixture's window forward by minimizing and restoring it. None of a File Explorer folder's items then has the focus, so the checker refuses one brought forward `until focus`; a folder comes forward with its focus when the window in front of it closes (Claude, 2026-12-05).
- `close`: close the application in front, as the harness's cleanup closes it, which waits for it to exit. The checker refuses it of Notepad, whose other tabs would change what is said (Claude, 2026-12-04). Other endings, and hangs, are faults scenario replay adds when the recording is replayed.
- `write <path> <file>` (planned): write a file in the harness folder from a file beside the scenario.
- `start-reader` and `quit-reader` (planned): only in the startup and exit scenario.
- `check <fact> <value>` (planned): a fact of Verbatim's own run that is not speech, such as `check exit-code 0` or `check toggled capslock on`. Checked in Verbatim's runs only, from a fixed list in the runner.

A step can do more while the reader speaks: an indented line `then <verb> ...` below it does the next thing once the reader has begun to speak of what came before it. The whole is one step, with one evidence, since speech that is cut off cannot be told apart by what caused it (Claude, 2026-12-04):

```text
press verbatim+downarrow
  then press control
  until handled
```

A verb a converted scenario needs and this list lacks is added here, with its agent request, before that scenario converts.

### How a step ends

A step ends as the design's "Scenarios and recordings" rules: on the application's evidence, then on the reader's speech having settled. Its end is saved as a marker ("The recording's markers"). No step ends on a guessed timer (Claude, 2026-12-04).

The application's evidence is read by the agent, independently of either screen reader, so it is the same in every run. Every body step names its evidence with `until`; the checker refuses a body step without one. The kinds:

- `until caret <offset>`, or `until caret +<n>` and `-<n>` (planned): the focused edit's caret, by character offset, absolute or relative to before the step (the agent's `CaretOffset`, through UI Automation).
- `until focus <name>`: the focused element's name (`FocusNamed`).
- `until front <image>=<title>` (planned): the foreground window (`WaitForWindow`).
- `until gone <title>` (planned): a window the scenario opened has closed.
- `until last-line <text>`: the focused terminal's last shown line (`WaitForLastShownLine`).
- `until file <path>` (planned): a file exists, such as the one a terminal's shell writes at its first prompt (`WaitForFile`).
- `until exit` (planned): the reader's process has exited (`quit-reader` and a quit through Verbatim's menu).
- `until handled`: the step changes nothing the agent can read, as a reader gesture, a lock key or a value changing in place, so its evidence is the reader's report that it handled the step's input (below).
- `until next` (planned): only on a step that says nothing, in both NVDA runs and in the snapshot, as a key an application ignores. It has no end of its own: it and the following step are one unit, compared together, as today's rule that a key saying nothing is followed by one whose words show nothing came between. The checker refuses it on a step whose speech is not `nothing`, since a step that speaks always ends on its own (Claude, 2026-12-04).

Setup and teardown steps (planned) carry their verb's own evidence (a launch waits for its window, `front` for the foreground), and a `until` may add to it.

Settling, per reader:

- Verbatim's live run: once the evidence holds, the runner waits for the step's speech in one of the scenario's known worlds' snapshots (with `live.txt`'s spans, planned) to arrive, then for the control protocol's idle report for the step's input (Core has handled every key the harness numbered, has had every reader answer a `Barrier`, which a reader answers once it has no work left, and its queue and speech are done). This is today's harness: every step waits for its expected speech (`expect_sequence_within`, `crates/verbatim-e2e/src/speech.rs`) and then for idle, never for idle alone, since idle can come before a late event reaches Core, as a File Explorer focus 2.08 s late did (`docs/flaky-tests.md`, "UI Automation focus never delivered on GitHub's runner"). For `until handled` the idle report is the evidence. Speech beyond the snapshot falls into the next step's span, or the run's end, which also waits for idle, and fails there.
- NVDA's runs: once the evidence holds, the capture loaded into NVDA reports when NVDA has executed the event that carries the evidence (the focus event for the element named, the caret script or caret event for the key, the foreground event for the window) or, for `until handled`, the script or pass-through of the step's input, and its event and speech queues are empty, as NVDA itself answers. The step ends after the settle time for its kind with nothing requested since. A late event therefore delays the end rather than slipping into the next step.
- The settle time is measured, never chosen: the first batch's NVDA runs wait a long bound after each step, and the settle time for each step kind (by its last verb and evidence kind) is the longest gap the batch shows from the capture's report to that step's last speech, kept in the runner's table with the batch that measured it, and never under NVDA's 500 ms multi-press timeout, so that a key is not taken as a double press. A kind not yet measured waits 10 seconds, and its run prints the gap.
- Before the body's first step, the runner waits for the setup's last step to settle, so that no setup speech is counted in the body.

Each wait's timeout is the testing standard's ("Waits are for evidence"). A setup step whose evidence never comes is the harness's failure (the design's triage); a body step's is the scenario's.

### Fixtures and the desktop's state

Every run starts from one desktop: every window minimized as Show Desktop leaves it, the harness files of earlier runs deleted, the keyboard layout and sticky keys checked against the world header's fixed values, and each reader's settings pinned (Verbatim's fixed end-to-end settings, and NVDA's pinned configuration folder). A run on a desktop that fails the check fails as the harness's, before setup.

A fixture is a named, common setup, implemented once in the runner in Rust with its cleanup, and run identically in every run. A fixture has up to three parts: what must exist before the reader starts (a document written, an application opened that should not be announced as launched), what runs after the reader is ready (bringing a window forward), and its cleanup (closing by process or handle, a Windows 11 Notepad document by its tab, as today). The first fixtures are today's setup helpers, one each:

- `notepad text=<file>`: Windows 11 Notepad with a harness document holding the text of a file beside the scenario, or `text="..."` inline, opened before the reader and brought forward after it.
- `text-box text=<file>`: the Windows Forms text box the harness creates.
- `windows-terminal`, and `console` (planned): a shell at its first prompt in a fresh harness folder.
- `explorer-folder files=<folder>`: a File Explorer window on a harness folder filled from a folder beside the scenario.
- `settings-page uri=<ms-settings uri>` (planned): a page of the Settings app.
- `mockapp mode=<mode>`: mockapp over UI Automation in one of its scripted modes, the fixture of that name in `crates/mockapp/tests/fixtures`, its root named with the window's title, opened after the reader is ready, and waited on until the reader says its focused element; the checks on the files fail on a mode with no fixture file or a fixture with no focused element.

A scenario has at most one fixture of each name. Every window the harness opens has a title holding the harness marker and the run's token, as today. Both speech files write the token as `{run}`, found as written and as spoken, so that runs compare.

### Worked example

`features/editable_text/scenarios/notepad_typing_and_left.scenario` (planned):

```text
# Typing a word in Windows 11 Notepad echoes each character, and Left Arrow
# reads the character the caret moves onto.
parity docs/parity/text.md
local-only Windows 11 Notepad is not on GitHub's Windows Server runner, which has classic Notepad.
fixture notepad text=""

body
type cat
  until caret 3
press leftarrow
  until caret 2
```

Its snapshot, `notepad_typing_and_left/snapshot.txt`, written by Verbatim's replay over each of NVDA's two worlds, which agree here so each step's lines are written once, and reviewed against `nvda.txt` beside it (the speech here shows the layout, not a capture):

```text
# Verbatim's expected speech for notepad_typing_and_left.

step 1: type cat
say c
say a
say t

step 2: press leftarrow
say t
```

## The runs

The runs, and which reader runs in each, are the design's ("Scenarios and recordings" and "World capture"). This document adds only the order inside one of NVDA's runs: the runner starts the recorder, then the pinned NVDA with its pinned configuration, runs setup, body and teardown, then exits NVDA and the recorder. It refuses to start while NVDA or Verbatim runs or a lock key is on, and says which. NVDA's speech is taken at the harness's capture points (the design's harness rule 8) by a capture loaded into NVDA, which does not need the transcript add-on and also reports when NVDA has handled a step ("How a step ends").

Before each recorded run, the scenario runs with NVDA alone, with a recorder that reads nothing. A recorded run is kept only if, in every step, NVDA said the words it said in one of the runs alone, in their order, because reading an application as NVDA does can make it say less: the recorder froze NVDA each time Notepad's Open dialog opened (Claude, 2026-12-05).

## The recording's markers

A recording is the whole run, setup and teardown included (Dickson, 2026-12-03). The world capture's `step` line carries the markers, and two line kinds join it:

- `step { t, n, part, action, target, until }`: written as the step's input is sent. `n` counts every step of the run from 1; `part` is `setup`, `body` or `teardown`. The body's first step is the first line whose `part` is `body`: speech is compared from its `t`.
- `end { t, n, evidence_t, handled_t }`: the step's end, with when its evidence held and when the reader that ran reported the step handled (NVDA's capture in an NVDA world, Verbatim's idle report after the step's speech in a live run's world). A step joined by `until next` (planned) has no `end` of its own.
- `reader { t, reader, event }`: the reader started, ready, or exited, so the startup and exit scenario has its body in the world.

The recorder writes the markers, since the runner tells it each step as it sends it. In replay, each step's input is released at its recorded `t`, and the speech attributed to a step is what is said from its `t` to the next step's. A recording is not admitted when NVDA's capture shows speech after a step's `end` and before the next step, or within 10 seconds after the last step's, since its settle time was too short for that kind and is measured again.

## The files a scenario produces

In the scenario's folder, committed:

- `<name>.scenario`: the scenario.
- `<name>/world-1.jsonl` and `<name>/world-2.jsonl`: the worlds of NVDA's two runs.
- `<name>/nvda.txt`: NVDA's speech per body step, both runs, written by the runner and never edited.
- `<name>/snapshot.txt`: Verbatim's expected speech per body step on each of NVDA's worlds, written by `cargo xtask scenario accept` from the replays, reviewed, and owned by the developer.
- `<name>/live.txt` (planned): only where a live run's speech is left to Verbatim's own timing (below), edited by hand.
- `<name>/world-verbatim.jsonl` (planned): only where Verbatim's own world is used (below), taken from a live run.
- `<name>/variant-<what differs>/` (planned): a variant recording, made when a live run met a new world (the design's triage), holding that live run's `world-verbatim.jsonl`, its `snapshot.txt`, and an `nvda.txt` from headless NVDA on that world, since live NVDA cannot be put into it, which says so in its first line.

In `target/e2e-artifacts`, not committed, in `<name>` for the live run and `<name>-nvda-1` and `<name>-nvda-2` for NVDA's: the video, the timeline, the logs, the trace dumps, NVDA's raw speech stream with times, and the live run's captured world. Losing one fails the run, as today.

### The speech files

`nvda.txt` and `snapshot.txt` share one layout, so they read side by side. A heading line per body step, `step <n>: <the step as in the scenario>`, with a unit's joined steps as consecutive headings (planned); under it, one line per utterance:

- `say <text>`: heard in full. The white space around an utterance is left out, since NVDA removes its own before speaking.
- `cut <text>`: not heard to its end, whether or not it had started.
- `sound <name>` and `tone <hertz> <milliseconds>`: a sound or a beep on its own.
- `nothing`: the step said nothing, written so that silence is never an omission.

In `nvda.txt`, when the two runs differ on a step, its lines are given twice, under `run 1` and `run 2`.

The snapshot is one per NVDA world, each exact (Claude, 2026-12-04): Verbatim's replay over world 1 must equal snapshot 1, and over world 2 snapshot 2, since the application can behave differently between NVDA's two runs (in `explorer_folder_window` the "Working on it..." placeholder takes the focus in some runs and not others), and no one exact snapshot can then hold on both. Both are kept in `snapshot.txt`: a step's lines are written once where the two replays agree, and otherwise twice, under `world 1` and `world 2`, as `nvda.txt`'s runs are. Neither has optional or unread lines, since a recording's speech is the same on every replay (Dickson, 2026-12-04).

`snapshot.txt` adds:

- `differs <parity link>`: on each step where Verbatim's lines on world k differ from NVDA's run k, for either k, the parity entry that explains it, pending until Dickson rules (Dickson, 2026-12-03). Verbatim on world k is compared only with NVDA's run k, the run that world was recorded in. A step equal to NVDA's on both worlds carries none, so a stale citation fails.
- `world verbatim` (planned): the step is judged on `world-verbatim.jsonl` alone, since Verbatim misses on NVDA's worlds there after one widening.

The script that regenerates the known-differences list reads the `differs` lines.

A live run passes two checks (Dickson, 2026-12-04; the design's "Scenarios and recordings"). First, the replay of the run's own captured world must equal its live speech exactly, outside `live.txt`'s spans. Then the captured world, compared step by step by its events and its answers with timing ignored, must match one of the scenario's known worlds (NVDA's two, `world-verbatim.jsonl` and each variant), whose snapshot CI already holds the replay to. A run that meets a new world fails and is triaged; a run whose replay differs from its live speech is a defect in the world server, the reaction model or the capture, investigated to its root cause.

An utterance that some runs say and others do not is not an allowance: the runs that say it met a different world from those that do not, and each world is known, with its own exact snapshot. `live.txt` (planned), only in a scenario that needs it, holds only the spans left to Verbatim's own timing, which the replay of the run's own world does not reproduce. Under each body step's heading:

- `any` or `any cut`, with the span's first and last utterance, each in double quotes: a live run may take that span unread, or unread and each cut off, for the testing standard's three owner-approved exceptions.
- `allowed-by <entry>`, on the line below it: required on each span, naming the testing standard's entry that approves it.

The replay never reads `live.txt`.

### Checks on the files

`cargo xtask ci` checks, on every host, with no NVDA:

- Each scenario parses, names a unique stem, and has an `until` on each body step.
- Each recording's worlds load in the current format, and their `step` lines match the scenario's steps.
- (planned) A `reference none` scenario has no `nvda.txt` and no NVDA worlds; a scenario with a `world verbatim` step has `world-verbatim.jsonl`.
- `snapshot.txt` and `nvda.txt` have the scenario's body steps as headings, in order.
- A line of NVDA's that needs a piece Verbatim does not have yet is in `NOT_BUILT` (`crates/verbatim-scenario/src/files.rs`), with the piece. It is taken out of NVDA's speech here and in `scenario replay`, so the step cites no parity entry for it. The entry is removed with the change that builds its piece, and one whose line NVDA did not say fails (Claude, 2026-12-05).
- Each step where Verbatim on some world differs from NVDA's run of that world cites a parity entry that exists, and no step equal on both does.
- (planned) Each span in `live.txt` names a span in the snapshot and has its `allowed-by`.
- (planned) The replay of each touched recording over each of its worlds gives that world's snapshot exactly (on GitHub, of every recording).
- (planned) `until next` stands only on a step whose lines are `nothing` in the snapshot and in both of NVDA's runs.

## Where Verbatim's own world is used

This is planned. The cases are the design's ("Scenarios and recordings"), and its misses are judged by "World capture"'s rules. Here, such a world is committed as `world-verbatim.jsonl`, kept from a live run by `--keep-world`; a step judged on it alone carries `world verbatim` in the snapshot, and a `reference none` scenario's snapshot is that world's replay.

## How the runner finds scenarios

The runner walks two roots, Core's `features/` and `extensions/builtin/` (planned), and in each reads every `<feature>/scenarios/*.scenario`, sorted by path, as the porting guide's map says ([Where NVDA's code goes](../../porting/map.md)). It skips nothing else and reads no list: a scenario added to a folder is found. Two files with one stem fail the walk, naming both.

- The end-to-end test binary walks the roots and has a test for each scenario beside the registry's, so `cargo test -p verbatim-e2e --test e2e <name>` still selects one.
- `cargo xtask e2e-plan` sizes GitHub's groups from the walk and the durations table.
- The central registry (`crates/verbatim-e2e/src/registry.rs`) is deleted when the last of today's scenarios converts (the skeleton phase's "Replaced and removed").

The commands, all Windows-only except `replay` and `accept`:

- `cargo xtask scenario nvda <name>...`: NVDA's two recorded runs of each and its two runs alone, serially, on the desktop. It refuses a recording in which the recorder changed what NVDA says, and shows each step that differs.
- `cargo xtask scenario replay [<name>...]`: replays both worlds of the scenarios named to Verbatim, headless, or of every scenario with recordings. It compares what Verbatim says in each step on a world with NVDA's run of that world in `nvda.txt`, and never reads `snapshot.txt`. It prints each step that differs, or that read what the recording does not hold, and fails if there is one (Claude, 2026-12-05).
- `cargo xtask scenario accept <name>`: writes `snapshot.txt` from the replays over each world, keeping its `differs` lines where their steps are unchanged; `live.txt` (planned) is edited by hand. Until it takes its speech from the replay it takes the speech of the scenario's last live run, `said.txt` in its artifacts (Claude, 2026-12-04). It then prints two diffs per step, which the author and the reviewer read: each world's snapshot against NVDA's run of that world in `nvda.txt`, each difference with the parity entry its `differs` line cites, and, once there is a `live.txt`, the snapshot against its spans, each with the utterances it loosens. The same comparisons run as checks in CI (below), so a drift fails even where no one reads the diff (Dickson, 2026-12-04).
- `cargo xtask e2e <name>... --runs <n>`: live runs, as today; with world capture on, once Verbatim's readers capture one, `--keep-world` commits the run's world as `world-verbatim.jsonl` for the cases above.

## Converting today's scenarios

Today's 122 registry entries convert area by area, mechanically where they can, and none is deleted in the move without Dickson's approval (Dickson, 2026-11-21). The converter converts what it can map exactly and lists every scenario it cannot, with why, for an agent to finish by hand (Claude, 2026-12-04); it never writes a guess.

1. A conversion run: each scenario runs once live with a conversion setting on, in which `Scenario`'s and `SpeechCollector`'s public methods log every action and assertion, in order, with the setup helper each came from. Before and after each step the agent reads the foreground window, the focused element's name and the caret.
2. `cargo xtask scenario convert <name>` writes the scenario file from the log. A setup helper becomes its fixture; the rest of setup becomes setup steps; each body action becomes a step. Its `until` is the first of the foreground, the focus and the caret that changed in the step; when none did, `until next` if the step asserts no speech and `until handled` if it does; a reader gesture pressed twice inside the multi-press timeout becomes one `press` step of both. Loops and helpers unroll, since bodies already never branch on Verbatim's answers.
3. Each step's assertions become the starting `snapshot.txt`: `expect` texts as `say` lines, `cut_off` as `cut`, the three exceptions' unasserted spans as `any` spans in `live.txt` with their `allowed-by`; `optional` and `optional_up_to` are not converted, and the converter lists each such scenario, whose run that omits or repeats the utterance becomes a known world of its own once captured; once the scenario's worlds exist, the snapshot takes the replay's exact speech. The startup speech each scenario asserts today is dropped, and kept only in the startup and exit scenario (Dickson, 2026-12-03). Each allowlisted difference in compare mode's list (`crates/verbatim-e2e/src/compare.rs`) becomes a `differs` line citing its parity entry.
4. A table, written once and reviewed, maps each of today's scenario modules to its feature folder; the module's doc comment becomes the file's leading comment.
5. Until its NVDA worlds exist, a converted scenario runs live against its starting snapshot. They are made in the next batch's NVDA runs (none for a terminal flood scenario); Verbatim's replay over them must equal the starting snapshot, and a difference is reviewed as any snapshot change.
6. Each converted scenario is checked for timing races, each fixed by evidence, never a longer bound (the skeleton's checklist).

Verbatim-only scenarios (the quit scenarios, the settings dialog, the Verbatim menu) convert with `reference none`. The demonstrations and the measure set convert with their groups.

The converter lists a scenario for an agent to finish, naming the log line, when it meets any of these (found by converting `explorer_folder_window`, `review_cursor`, `lock_key_announcements`, `speak_time_and_date` and `crash_recovery` by hand):

- Setup speech the body asserts: `explorer_folder_window` asserts the folder's opening speech (`expect_after_load`) from its setup helper, which a fixture would discard as setup speech; the opening must become a body step.
- An assertion that is not a `Scenario` or `SpeechCollector` call, such as a count: `expect_after_load`'s plain `assert!` that the placeholder is said at most twice in all, which no snapshot or span expresses.
- Speech that depends on the run: the clock in `speak_time_and_date` (the agent's `local_clock`) and a lock key's "on" or "off" from its starting state in `lock_key_announcements`. Each becomes a named pattern rule in the runner, filled from the world or the live run as `{run}` is, and is written when the first such scenario converts.
- A key whose meaning differs between the readers: Caps Lock is the Verbatim modifier under the suite's settings and Insert is NVDA's, so `lock_key_announcements`' Caps Lock presses are delivered differently in NVDA's runs and Verbatim's.
- An action with no verb or a wait with no evidence kind: `crash_recovery`'s `end_verbatim_process` and its wait on Core's `OutpostEnded`; `hold_key`, `release_key`, `send_keys_paced`, `repeat_key` and `write_stdin`. Each verb or kind is added here, with its agent request or the reader report it reads, before the scenario converts.

## The real-API matrix

### The file

`crates/verbatim-model/matrix.txt`, beside the lists its rows mirror, in the same line-based form. A row per batch step, read, event and act, each a block: a heading line naming its kind and its name as the model names it, then one line per column, in a fixed order:

```text
read Name
  uia: supported uia::read_name
  uia-remote: supported contract
  msaa: supported msaa::read_name
  messages: not applicable, read by UI Automation or MSAA, never by a window message
  ia2: planned browse
  java: planned java
  office: not applicable, not an object model property
```

- The rows come from four lists in `verbatim-model`: the batch steps (`Op`'s kinds), the property table (`PropertyId`), the event kinds and the acts outside the batch. The acts are every act on Windows the rewritten Core makes outside the batch, kept complete by an exhaustive match in `verbatim-core-rewrite` from each of its effects and shell work to its act (Claude, 2026-12-07): `SendInput` of a held stroke and of an emulated chord, writing the clipboard, opening a file, folder or address, and moving the mouse pointer. Their names are the build's.
- The columns: `uia`, `uia-remote`, `msaa`, `messages`, `ia2`, `java` and `office` (Office's object models).
- A cell is `supported <test module>`, `supported contract` (the `uia-remote` column only), `planned <phase>`, naming a phase file in `docs/roadmap/`, or `not applicable, <reason>`.
- A row adds a line `live: <uia-bugs.md heading>` for each quirk of its call that needs a second client, which the matrix's single-client tests cannot produce, so the live runs cover it (Claude, 2026-12-04). Today these are "UiaHasServerSideProvider says no for a new conhost window while another process has an event handler" and "A new connection fails while another process's remote operation is queued" in `books/dev/src/reference/uia-bugs.md`, both found only by live runs.

A new property is its table line, its parse in each backend and its seven cells, the allowed outside touches the design names.

### Its build check

In `cargo xtask ci`, on every host:

- A unit test in `verbatim-model` reads the file with `include_str!` and fails unless its rows are exactly the four lists' members, each with the seven columns in order, each cell well formed, and each planned phase a file in `docs/roadmap/`.
- An `xtask` scan fails unless each `supported <module>` names a module in the matrix crate holding the outcome tests its row kind requires (below), each test there is named by a cell, and each `live:` line names a heading in `books/dev/src/reference/uia-bugs.md`.
- The contract suite's check, from the design: a kind of remote program the builder's emitter table allows with no case in the suite fails the build; a `supported contract` cell needs its row's emitter in that table.

### How each supported cell is tested

The tests are in `crates/verbatim-api-matrix`, a Windows-specific, GPL-tier test crate classed in `xtask/src/tiers.rs`, run only by hand on the desktop, under the desktop rules and with no Verbatim running: every test is ignored, and no CI job runs them until the real-API matrix's job, planned in [the skeleton phase](../../roadmap/skeleton.md), "CI's jobs changed for the rewrite". Each test makes one targeted call through Verbatim's Windows `Platform`, against mockapp's scripted provider for each outcome and against a real application where a supported application uses the cell. The outcomes each row kind requires, one test each:

- A read: `value` (the parsed answer against the target's known value), `missing` (a property not supported parses to its miss variant, never a default) and `gone` (an element no longer available), with three exceptions (Claude, 2026-12-07). A read that cannot miss through the cell's API, which the property table marks (a read of its window's facts from Windows), is absent only when its object is gone, so it has no `missing`. A read whose `gone` is its column's `step Read`'s has no `gone`, and that row's cell in its column must be supported: through UI Automation every read of an element first fills its cache in one call, whatever property it names, and through MSAA a read that is a call to the object fails as every such call does; how each such failure becomes the step's outcome is a unit test's (`a_read_of_any_one_property_of_a_node_gone_is_not_there`). A read of a property the `step Read` module's `SET` holds has no `value`, since that module's `value` test reads and asserts it.
- A step: `value`, `gone`, and `hang` where it calls into the application (mockapp's hang mode, ending in the step's timeout outcome).
- An event: `delivered` (its sender and cached values) and `order` (against the change it reports, recorded, not timed).
- An act: `effect` (read back by another call) and `gone`.

Every test ends by checking its arena empty, so a COM object kept past its job fails. A `supported contract` cell is tested by the contract suite (the design's "Remote operations in the replay").

The skeleton fills the focus slice's cells (the focus read, ancestors, the foreground and follow, by UI Automation plain and remote and MSAA, and every program kind in the contract suite); every other cell starts `planned` with its phase, or `not applicable`.

## Limits

- NVDA's settle time is measured per step kind, so speech later than every gap measured for its kind lands in the next step of NVDA's run; the admission check refuses that recording, and the kind is measured again, never given a longer guess.
- The recorder beside NVDA is a second UI Automation client, listening as NVDA listens and reading on the application's thread when the focus moves and at the events of what it reads, and never while a key is held, so NVDA's reference runs under a load users do not have. The world records what happened under that load, so the replay stays consistent with NVDA's speech; the skeleton's disturbance experiment measures whether the speech itself changes or comes later than the design's limits of world capture allow.
- The application's evidence covers the caret, the focus, the foreground, windows, files and exits. A step whose effect is none of these, such as a value changing in place, ends on `until handled`, so its end rests on the reader's report and settling alone.
- World files are committed as JSON Lines. Their size is measured on the first recordings; a storage change that adopts a dependency, such as Git LFS, is Dickson's.

## Waiting for Dickson

- The testing standard is his file. It needs, when this lands: startup speech asserted only in the startup and exit scenario; optional utterances replaced by known worlds, each with its exact snapshot, as the live-run checks rule (Dickson, 2026-12-04); the three exceptions written as spans in `live.txt`, which only live runs read; and the compare-mode paragraph replaced by the snapshot beside NVDA's speech.
