# Scenarios, recordings and the real-API matrix

The skeleton phase's design of the scenario file, the recording's markers, named fixtures, the files a scenario produces, how the runner finds scenarios, how today's scenarios convert, and the real-API matrix's file with its build check. The rules it serves are [the design](design.md)'s "Scenarios and recordings", "World capture", "Verifying extensions" and "Three kinds of test", and [the testing standard](../../../books/dev/src/reference/testing.md); they are not repeated here.

Every choice in this document is Claude's (Claude, 2026-12-03), unless a line is dated otherwise. The scenario and recording formats become public contracts only in the extensions phase, with Dickson's approval then; until that phase, a verb, an evidence kind or a fixture is added here as a scenario needs it.

## The scenario file

One plain-text file per scenario, `<name>.scenario`, in the `scenarios/` folder of the feature or built-in extension whose behaviour it exercises. The name is the file's stem, unique across the repository; it names the scenario everywhere (`cargo xtask e2e <name>`, its artifacts folder, its video). The same file drives NVDA's two recording runs, each with the recorder beside NVDA capturing the world, and Verbatim's live run with video.

The format is line-based, so it reads in source as a list:

- One statement per line. A line starting with `#` is a comment; blank lines are ignored.
- The header comes first: fields, then fixtures.
- Then optional setup steps under a line reading `setup`, the body's steps under a line reading `body`, and optional teardown steps under a line reading `teardown`.
- A step is a verb and its argument. The line below it, indented and starting with `until`, names the evidence that ends it.
- Text arguments run to the end of the line. Text with a leading or trailing space, or empty text, is written as a JSON string in double quotes.

Reason for this form over TOML or Rust: a step reads as what a person would do, one per line, with no punctuation to step over; and the event recorder's steps file (`crates/verbatim-event-record/src/steps.rs`) already uses it, so the recorder that runs beside NVDA reads the same steps.

### Header fields

- `reference nvda`, the default, or `reference none <reason>`: whether NVDA records the scenario. `none` is for what NVDA has no counterpart of, such as Verbatim's own menu and settings dialog, or a setting NVDA lacks, and for every terminal flood scenario, since a flood crashes NVDA (Dickson, 2026-12-03). A `none` scenario's world comes from Verbatim's live run ("Where Verbatim's own world is used").
- `parity <link>`: the parity ledger entry the scenario exercises, as a path with its anchor; optional, and repeated for several.
- `local-only <reason>`: as today's registry, the one record that a scenario is off GitHub's runs, with what would let it back.
- `group suite`, the default, `group demo` or `group measure`: as today's groups. A measure scenario has no snapshot and no NVDA runs; a demonstration has both.
- `setting <key> <value>`: a Verbatim setting changed from the fixed end-to-end settings. The runner's one table maps each setting to NVDA's configuration key; a setting with no entry there needs `reference none`.
- `start body`: only in the startup and exit scenario, where the reader's start is the body's first step and its exit the last.
- `fixture <name> [<key>=<value>]...`: a named setup ("Fixtures"), in the order they run.

### Steps

Each verb maps to one request the end-to-end agent already serves, so every run drives the application identically:

- `press <keys>`: one key combination, in today's key names (`downarrow`, `shift+rightarrow`, `numpaddelete`). `verbatim+<key>` is a reader gesture: the Verbatim modifier in Verbatim's runs, Insert in NVDA's, as compare mode presses it today.
- `type <text>`: typed text.
- `invoke <automation id>`: UI Automation's invoke on an element of the foreground window.
- `focus <automation id>`: set the focus to an element, as the harness's `FocusByAutomationId`.
- `launch <image> [<argument>]...`, with `launch-minimized` and `launch-without-foreground` as the harness launches terminals, mockapp and folders today.
- `front <image>=<title>`: bring a window forward as its taskbar button does.
- `close <title>`: close a window the scenario opened, by its handle, with `WM_CLOSE`.
- `write <path> <file>`: write a file in the harness folder from a file beside the scenario.
- `start-reader` and `quit-reader`: only in the startup and exit scenario.
- `check <fact> <value>`: a fact of Verbatim's own run that is not speech, such as `check exit-code 0` or `check toggled capslock on`. Checked in Verbatim's runs only, from a fixed list in the runner.

A verb a converted scenario needs and this list lacks is added here, with its agent request, before that scenario converts.

### How a step ends

A step ends on two conditions, in order (Dickson, 2026-12-03): the application's evidence, then the screen reader going quiet. Its end is saved as a marker ("The recording's markers").

The evidence is read by the agent, independently of either screen reader, so it is the same in every run. Every body step names one with `until`; the checker refuses a body step without one. The kinds:

- `until caret <offset>` or `until caret +<n>` and `-<n>`: the focused edit's caret, by character offset, absolute or relative to before the step (the agent's `EditCharacterPosition` and `UiaCharacterPosition`).
- `until focus <name>`: the focused element's name (`FocusedElement`).
- `until front <image>=<title>`: the foreground window (`WaitForWindow`).
- `until gone <title>`: a window the scenario opened has closed.
- `until file <path>`: a file exists, such as the one a terminal's shell writes at its first prompt (`WaitForFile`).
- `until exit`: the reader's process has exited (`quit-reader` and a quit through Verbatim's menu).
- `until next`: the step changes nothing the agent can see, as a key an application ignores. It has no end of its own: it and the following step are one unit, compared together, as today's rule that a key saying nothing is followed by one whose words show nothing came between.

Setup and teardown steps carry their verb's own evidence (a launch waits for its window, `front` for the foreground), and a `until` may add to it.

Quiet, per reader:

- Verbatim: once the evidence holds, the control protocol's idle report for the step's input: Core has handled every key the harness numbered and its queue and speech are done, as today's harness waits.
- NVDA: compare mode's settling rule, kept: nothing requested for the quiet period, by default 1,000 ms and never under the 500 ms multi-press timeout, counted after a window-opening step from NVDA's first speech in it. NVDA's quiet is a time, accepted for the reference only; its second run shows the noise.
- Before the body's first step, the runner waits for quiet after the setup, so that no setup speech is counted in the body.

Each wait is bounded by a timeout that bounds a hang, never a budget. A setup step whose evidence never comes is the harness's failure, reported apart (the design's triage); a body step's is the scenario's failure.

### Fixtures and the desktop's state

Every run starts from one desktop: every window minimized as Show Desktop leaves it, the harness files of earlier runs deleted, the keyboard layout and sticky keys checked against the world header's fixed values, and each reader's settings pinned (Verbatim's fixed end-to-end settings, and NVDA's pinned configuration folder). A run on a desktop that fails the check fails as the harness's, before setup.

A fixture is a named, common setup, implemented once in the runner in Rust with its cleanup, and run identically in every run. A fixture has up to three parts: what must exist before the reader starts (a document written, an application opened that should not be announced as launched), what runs after the reader is ready (bringing a window forward), and its cleanup (closing by process or handle, a Windows 11 Notepad document by its tab, as today). The first fixtures are today's setup helpers, one each:

- `notepad text=<file>`: Windows 11 Notepad with a harness document holding the text of a file beside the scenario, or `text="..."` inline, opened before the reader and brought forward after it.
- `text-box text=<file>`: the Windows Forms text box the harness creates.
- `console` and `windows-terminal`: a shell at its first prompt in a fresh harness folder.
- `explorer-folder files=<folder>`: a File Explorer window on a harness folder filled from a folder beside the scenario.
- `settings-page uri=<ms-settings uri>`: a page of the Settings app.
- `mockapp mode=<mode>`: mockapp in one of its scripted modes.

Every window the harness opens has a title holding the harness marker and the run's token, as today. Both speech files write the token as `{run}`, found as written and as spoken, so that runs compare.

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

Its snapshot, `notepad_typing_and_left/snapshot.txt`, written by Verbatim's replay over the first of NVDA's two worlds, checked on both, and reviewed against `nvda.txt` beside it (the speech here shows the layout, not a capture):

```text
# Verbatim's expected speech for notepad_typing_and_left, from the body's first step.

step 1: type cat
say c
say a
say t

step 2: press leftarrow
say t
```

## The runs

One recording serves both screen readers (Dickson, 2026-12-03):

- NVDA's recording runs, twice, always, with Verbatim not running: the runner starts the recorder as a recording-only process (the readers' capture code with no Core, no speech and no keyboard hook, the successor to `verbatim-event-record`), starts the pinned NVDA with its pinned configuration, runs setup, body and teardown, then exits NVDA and the recorder. Each run gives a world and NVDA's speech, captured at the harness's capture points (the design's harness rule 8) by a capture loaded into live NVDA, which replaces the transcript add-on.
- Verbatim's replay: Verbatim runs headless over both worlds, and its speech must equal the snapshot on each. There is no Verbatim recording run.
- The live run, with video, on every push, with world capture on: the same run with Verbatim, checked against the snapshot.
- A batch's NVDA runs come first, serially, on the desktop; headless work runs beside and after them (Dickson, 2026-12-03).

## The recording's markers

A recording is the whole run, setup and teardown included (Dickson, 2026-12-03). The world capture's `step` line carries the markers, and two line kinds join it:

- `step { t, n, part, action, target, until }`: written as the step's input is sent. `n` counts every step of the run from 1; `part` is `setup`, `body` or `teardown`. The body's first step is the first line whose `part` is `body`: speech is compared from its `t`.
- `end { t, n, evidence_t, quiet_t }`: the step's end, with when its evidence held and when the reader that ran went quiet (NVDA in an NVDA world, Verbatim in a live run's world). A step joined by `until next` has no `end` of its own.
- `reader { t, reader, event }`: the reader started, ready, or exited, so the startup and exit scenario has its body in the world.

The recorder writes the markers, since the runner tells it each step as it sends it. In replay, each step's input is released at its recorded `t`, and the speech attributed to a step is what is said from its `t` to the next step's. Speech in the recorded run after a step's `end` and before the next step means the quiet ended too early, and the recording is not admitted.

## The files a scenario produces

In the scenario's folder, committed:

- `<name>.scenario`: the scenario.
- `<name>/world-1.jsonl` and `<name>/world-2.jsonl`: the worlds of NVDA's two runs.
- `<name>/nvda.txt`: NVDA's speech per body step, both runs, written by the runner and never edited.
- `<name>/snapshot.txt`: Verbatim's expected speech per body step, written by `cargo xtask scenario accept` from the replay, reviewed, and owned by the developer. It must hold on both worlds.
- `<name>/live.txt`: only where a live run needs an allowance (below), edited by hand.
- `<name>/world-verbatim.jsonl`: only where Verbatim's own world is used (below), taken from a live run.
- `<name>/variant-<what differs>/`: a variant recording, made when a live failure met a different world (the design's triage), holding that live run's `world-verbatim.jsonl`, its `snapshot.txt`, and an `nvda.txt` from headless NVDA on that world, since live NVDA cannot be put into it, which says so in its first line.

In `target/e2e-artifacts/<name>/<run>/`, not committed, with `<run>` one of `nvda-1`, `nvda-2` and `live`: the video, the timeline, the logs, the trace dumps, NVDA's raw speech stream with times, and the live run's captured world. Losing one fails the run, as today.

### The speech files

`nvda.txt` and `snapshot.txt` share one layout, so they read side by side. A heading line per body step, `step <n>: <the step as in the scenario>`, with a unit's joined steps as consecutive headings; under it, one line per utterance:

- `say <text>`: heard in full.
- `cut <text>`: started and cut off.
- `sound <name>` and `tone <hertz> <milliseconds>`: a sound or a beep on its own.
- `nothing`: the step said nothing, written so that silence is never an omission.

In `nvda.txt`, when the two runs differ on a step, its lines are given twice, under `run 1` and `run 2`.

`snapshot.txt` adds:

- `differs <parity link>`: on each step whose lines differ from NVDA's (from either run when they disagree), the parity entry that explains it, pending until Dickson rules (Dickson, 2026-12-03). A step equal to NVDA's carries none, so a stale citation fails.
- `world verbatim`: the step is judged on `world-verbatim.jsonl` alone, since Verbatim misses on NVDA's worlds there after one widening.

The script that regenerates the known-differences list reads the `differs` lines.

`snapshot.txt` is the exact speech, and every replay must equal it: it has no optional or unread lines, since a recording's speech is the same on every replay (Dickson, 2026-12-04).

`live.txt`, only in a scenario that needs it, holds the allowances a live run may use, because a live run's speech can differ between runs where a replay's cannot. Under each body step's heading:

- `optional <text>` or `optional up to <n> <text>`: a live run may omit that utterance of the snapshot, or say it up to n times, by the testing standard's rule ("Optional utterances").
- `any` or `any cut`, with the span's first and last utterance: a live run may take that span unread, or unread and each cut off, for the testing standard's three owner-approved exceptions.
- `allowed-by <entry>`: required on each allowance, naming the testing standard's entry that approves it.

The replay never reads `live.txt`.

### Checks on the files

`cargo xtask ci` checks, on every host, with no NVDA:

- Each scenario parses, names a unique stem, and has an `until` on each body step.
- Each recording's worlds load in the current format, and their `step` lines match the scenario's steps.
- A `reference none` scenario has no `nvda.txt` and no NVDA worlds; a scenario with a `world verbatim` step has `world-verbatim.jsonl`.
- `snapshot.txt` and `nvda.txt` have the scenario's body steps as headings, in order.
- Each step differing from NVDA's cites a parity entry that exists, and no equal step does.
- Each allowance in `live.txt` names an utterance or span in the snapshot and has its `allowed-by`.
- The replay of each touched recording gives its snapshot exactly on each of its worlds (on GitHub, of every recording).

## Where Verbatim's own world is used

A world from Verbatim's live run, which always has capture on, is committed as `world-verbatim.jsonl` only in these cases (Dickson, 2026-12-03):

- Steps where Verbatim still misses on NVDA's worlds after the capture policy widens once and NVDA's runs are re-recorded: the steps are named in the snapshot by a `world verbatim` line, and are judged on Verbatim's world alone.
- Behaviour NVDA lacks: every `reference none` scenario, terminal floods included.
- Each family's replay-honesty check: one scenario per family, whose live speech must equal Verbatim's replay of that live run's own world (the design's "Three kinds of test").

On an NVDA world, a Verbatim miss on a step NVDA read without one is the main check (the design's "World capture"); on a Verbatim world, a miss by headless NVDA is a world failure.

## How the runner finds scenarios

The runner walks two roots, Core's `features/` and `extensions/builtin/` (planned), and in each reads every `<feature>/scenarios/*.scenario`, sorted by path, as the porting guide's map says ([Where NVDA's code goes](../../porting/map.md)). It skips nothing else and reads no list: a scenario added to a folder is found. Two files with one stem fail the walk, naming both.

- The end-to-end test binary is a `harness = false` test whose `main` walks the roots and runs the scenarios named, so `cargo test -p verbatim-e2e --test e2e <name>` still selects one.
- `cargo xtask e2e-plan` sizes GitHub's groups from the walk and the durations table.
- The central registry (`crates/verbatim-e2e/src/registry.rs`) is deleted when the last of today's scenarios converts (the skeleton phase's "Replaced and removed").

The commands, all Windows-only except `replay` and `accept`:

- `cargo xtask scenario nvda <name>...`: NVDA's two runs of each with the recorder beside it, serially, on the desktop.
- `cargo xtask scenario replay [<name>...]`: headless replay of the recordings named, or of those the change touches.
- `cargo xtask scenario accept <name>`: writes `snapshot.txt` from the replay, keeping its `differs` lines where their steps are unchanged; `live.txt` is edited by hand. It then prints two diffs per step, which the author and the reviewer read: the snapshot against `nvda.txt`, each difference with the parity entry its `differs` line cites, and the snapshot against `live.txt`'s allowances, each with the utterance or span it loosens. The same comparisons run as checks in CI (below), so a drift fails even where no one reads the diff (Dickson, 2026-12-04).
- `cargo xtask e2e <name>... --runs <n>`: live runs, as today, with world capture on; `--keep-world` commits the run's world as `world-verbatim.jsonl` for the cases above.

## Converting today's scenarios

Today's 122 registry entries convert mechanically, area by area, and none is deleted in the move without Dickson's approval (Dickson, 2026-11-21).

1. A conversion run: each scenario runs once live with a conversion setting on, in which `Scenario`'s and `SpeechCollector`'s public methods log every action and assertion, in order, with the setup helper each came from. Before and after each step the agent reads the foreground window, the focused element's name and the caret.
2. `cargo xtask scenario convert <name>` writes the scenario file from the log. A setup helper becomes its fixture; the rest of setup becomes setup steps; each body action becomes a step. Its `until` is the first of the foreground, the focus and the caret that changed in the step, or `until next` when none did. Loops and helpers unroll, since bodies already never branch on Verbatim's answers. An action with no verb fails the conversion, naming it, and its verb is added here first.
3. Each step's assertions become the starting `snapshot.txt`: `expect` texts as `say` lines, `cut_off` as `cut`, `optional` and `optional_up_to` as `live.txt` allowances with their `allowed-by`, and the three exceptions' unasserted spans as `any` allowances; once the scenario's worlds exist, the snapshot takes the replay's exact speech. The startup speech each scenario asserts today is dropped, and kept only in the startup and exit scenario (Dickson, 2026-12-03). Each allowlisted difference in compare mode's list (`crates/verbatim-e2e/src/compare.rs`) becomes a `differs` line citing its parity entry.
4. A table, written once and reviewed, maps each of today's scenario modules to its feature folder; the module's doc comment becomes the file's leading comment.
5. Until its NVDA worlds exist, a converted scenario runs live against its starting snapshot. They are made in the next batch's NVDA runs (none for a terminal flood scenario); Verbatim's replay over them must equal the starting snapshot, and a difference is reviewed as any snapshot change.
6. Each converted scenario is checked for timing races, each fixed by evidence, never a longer bound (the skeleton's checklist).

Verbatim-only scenarios (the quit scenarios, the settings dialog, the Verbatim menu) convert with `reference none`. The demonstrations and the measure set convert with their groups.

## The real-API matrix

### The file

`crates/verbatim-model/matrix.txt` (planned), beside the lists its rows mirror, in the same line-based form. A row per batch step, read, event and act, each a block: a heading line naming its kind and its name as the model names it, then one line per column, in a fixed order:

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

- The rows come from four lists in `verbatim-model`, each a `const` the compiler holds complete by an exhaustive match: the batch steps (`Op`'s kinds), the property table (`PropertyId`), the event kinds and the acts outside the batch (a held stroke's send, forcing the foreground). Their names are the build's.
- The columns: `uia`, `uia-remote`, `msaa`, `messages`, `ia2`, `java` and `office` (Office's object models).
- A cell is `supported <test module>`, `supported contract` (the `uia-remote` column only), `planned <phase>`, naming a phase file in `docs/roadmap/`, or `not applicable, <reason>`.

A new property is its table line, its parse in each backend and its seven cells, the allowed outside touches the design names.

### Its build check

In `cargo xtask ci`, on every host:

- A unit test in `verbatim-model` reads the file with `include_str!` and fails unless its rows are exactly the four lists' members, each with the seven columns in order, each cell well formed, and each planned phase a file in `docs/roadmap/`.
- An `xtask` scan fails unless each `supported <module>` names a module in the matrix crate holding the outcome tests its row kind requires (below), and each test there is named by a cell.
- The contract suite's check, from the design: a kind of remote program the builder's emitter table allows with no case in the suite fails the build; a `supported contract` cell needs its row's emitter in that table.

### How each supported cell is tested

The tests are in `crates/verbatim-api-matrix` (planned), a Windows-specific, GPL-tier test crate classed in `xtask/src/tiers.rs`, run by the matrix job on GitHub's Windows runners, x64 and ARM64, and locally under the desktop rules, with no Verbatim running. Each test makes one targeted call through Verbatim's Windows `Platform`, against mockapp's scripted provider for each outcome and against a real application where a supported application uses the cell. The outcomes each row kind requires, one test each:

- A read: `value` (the parsed answer against the target's known value), `missing` (a property not supported parses to its miss variant, never a default) and `gone` (an element no longer available).
- A step: `value`, `gone`, and `hang` where it calls into the application (mockapp's hang mode, ending in the step's timeout outcome).
- An event: `delivered` (its sender and cached values) and `order` (against the change it reports, recorded, not timed).
- An act: `effect` (read back by another call) and `gone`.

Every test ends by checking its arena empty, so a COM object kept past its job fails. A `supported contract` cell is tested by the contract suite as the design states it: each program kind runs against the real UI Automation core and real providers, and its result must equal the same reads made by ordinary calls on the same element at once. A difference from what recordings assume becomes a recorder fix or an entry in `books/dev/src/reference/uia-bugs.md`.

The skeleton fills the focus slice's cells (the focus read, ancestors, the foreground and follow, by UI Automation plain and remote and MSAA, and every program kind in the contract suite); every other cell starts `planned` with its phase, or `not applicable`.

## Limits

- NVDA's quiet is a time, so a step whose speech comes later than the quiet period is cut short in NVDA's run; the second run exposes it, and the fix is a longer quiet for that step's kind, not for the run.
- The recorder beside NVDA is a second UI Automation client reading on the application's thread at each event, so NVDA's reference runs under a load users do not have. The world records what happened under that load, so the replay stays consistent with NVDA's speech; the skeleton's disturbance experiment measures whether the speech itself changes.
- Evidence covers the caret, the focus, the foreground, windows, files and exits. A step whose effect is none of these, such as a value changing in place, joins the next step with `until next` until a kind is added.
- World files are committed as JSON Lines. Their size is measured on the first recordings; a storage change that adopts a dependency, such as Git LFS, is Dickson's.

## Waiting for Dickson

- The testing standard is his file. It needs, when this lands: startup speech asserted only in the startup and exit scenario; optional utterances and the three exceptions written as allowances in `live.txt`, which only live runs read; and the compare-mode paragraph replaced by the snapshot beside NVDA's speech.
- Whether Verbatim's quiet must also cover events a reader has raised but not yet told Core. If it must, the idle report needs a round trip through each reader, a new kind of request, his under CLAUDE.md's "Who decides"; until then the idle report is today's.
