# Tests, scenarios and recordings

Part of [the porting guide](readme.md). What a ported behaviour carries to prove it. [The testing standard](../../books/dev/src/reference/testing.md) governs every test; the decisions and their reasons are in [ADR 0007](../../books/dev/src/reference/adr/0007-the-rewrite.md), "Verification", and [ADR 0008](../../books/dev/src/reference/adr/0008-verification-without-recordings-of-nvda.md).

## Each layer covers one kind of fact

- Compile-time checks cover structure: sealed records, `NamesIds`, typed answers, exhaustive matches.
- Record tests, the unit tests of a feature, cover logic that needs no recording.
- Verbatim's recordings of its live runs, replayed against live NVDA's speech, cover speech.
- The real-API matrix covers what Windows and applications answer.
- Live end-to-end scenarios cover what only a desktop shows.

Assert each fact once, at the cheapest layer that runs the real code and can catch its failure.

## What a ported item carries

A correction that is only a rule carries [what a rule needs before it ships](extensions.md#before-a-rule-ships) instead.

- Record tests beside the code, built from the record's one `fixture`, never a struct literal. Tests drive whole jobs, not their stages.
- At least one scenario in the folder's `scenarios/` for each sequence the item changes, in [the scenario format](../../books/dev/src/explanation/design/e2e.md).
- NVDA's speech from a live NVDA run of the scenario, taken before the expectation is written, in the batch's NVDA runs, with Verbatim not running.
- Verbatim's snapshot, its own expected speech, stored beside NVDA's. Each difference between the two is explained by a parity ledger entry, pending until Dickson approves it (CLAUDE.md, "Who decides").
- A real-API matrix cell, supported, planned or not applicable, for every step, read, event and action the item adds, for each backend, but for a read that every API reading it is tested for, which needs its tests alone; a remote-program kind it adds gets a contract-suite case.
- Every setting, command and key binding it reads, with NVDA's name, default, range and keys at the pinned commit, and none that nothing reads yet; a difference has its parity entry.
- For an application, live end-to-end scenarios before it counts as supported; Edge and WebView2 hosts need matrix tests alone ([the testing standard](../../books/dev/src/reference/testing.md#web-pages)).
- For a case no test reaches, an item with the reason in the roadmap file whose work will close it, even when the feature is built.

## Replaying a recording

`cargo xtask scenario replay <name>` runs the real Core, listener and readers over the scenario's recording of a live run of Verbatim, with no desktop, and holds what the recording said in each step to the scenario's snapshot. A recording is made and kept by `cargo xtask e2e <name> --keep-recording`, which keeps it only where its own build replays it exactly. `cargo xtask ci` replays every one on each push; while you work, replay only the recordings your change touches. `--checks` also restores Core and the readers from their own saved states, which must change nothing: pass it after a change to what they save. `cargo xtask recording open <path>` replays any other recording, or a dump, of any length.

- Each recording prints `same speech, no miss` with its departures and notes, each note a thread whose replay stopped at its last recorded line, or `FAILED` with each miss and each step whose speech differs. Start at the first.
- A miss is a read or an action of Verbatim's that the recording has no answer for, because Verbatim's code now asks something its recorded run did not ask. If NVDA's code does not make it there, correct yours; otherwise the scenario is recorded again, as [the recording's page](../../books/dev/src/explanation/design/recording.md) says under "What a changed build is tested on". Never edit the recording, the replay or the world crate to get past it. One before step 1 fails nothing.
- `the run stopped` gives a panic's message. If it names something the replay does not handle, report that too.

What a live run checks, and what it means that its replay says something else, is in [the end-to-end suite](../../books/dev/src/explanation/design/e2e.md#the-files-a-scenario-keeps); how to read a failure is in [its guide](../../books/dev/src/how-to/e2e.md#reading-a-failure). A failure is never rerun on chance.
