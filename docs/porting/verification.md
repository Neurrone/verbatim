# Tests, scenarios and recordings

Part of [the porting guide](readme.md). What a ported behaviour carries to prove it. [The testing standard](../../books/dev/src/reference/testing.md) governs every test; the decisions are [the rewrite's design](../design/rewrite/design.md)'s "Verification, end to end", and their reasons ADR 0007's "Verification".

## Each layer covers one kind of fact

- Compile-time checks cover structure: sealed records, `NamesIds`, typed answers, exhaustive matches.
- Record tests cover a rule's combinations.
- The simulator covers Verbatim's own interleavings and failures.
- Recordings, with their snapshots, cover speech.
- The real-API matrix covers what Windows and applications answer.
- Live end-to-end scenarios cover what only a desktop shows.

Assert each fact once, at the cheapest layer that runs the real code and can catch its failure.

## What a ported item carries

- Record tests beside the code, built from the record's one `fixture`, never a struct literal, covering each branch of NVDA's rule that the item ports. Tests drive whole jobs, not their stages.
- At least one scenario in the folder's `scenarios/` for each sequence the item changes, as one file that drives NVDA's two recording runs, with the recorder beside NVDA capturing the world Verbatim replays, and the live run, in [the scenario format](../design/rewrite/scenarios.md). Common setups are named fixtures; speech is compared from the first step of the scenario's body.
- NVDA's speech recorded live before the expectation is written, twice, always, in the batch's NVDA runs, with Verbatim not running ([the design](../design/rewrite/design.md#scenarios-and-recordings)).
- Verbatim's snapshot, its own expected speech, stored beside NVDA's. CI checks Verbatim against its snapshot exactly. Each difference between the snapshot and NVDA's speech is explained by a parity ledger entry; NVDA's speech is a reference, never Verbatim's expectation. A difference users hear is recorded as pending until Dickson approves it (CLAUDE.md, "Who decides").
- A real-API matrix cell, supported, planned or not applicable, for every step, read, event and action the item adds, for each backend; a remote-program kind it adds gets a contract-suite case.
- For an application, live end-to-end scenarios before it counts as supported.
- Its row in `books/dev/src/reference/test-coverage.md`.

## Running them

- Locally: the record tests, the simulator, and the replay of only the recordings the change touches; end-to-end runs only for changes to the shells, the hook, audio, the GUI, timing, threads and event subscriptions. The full corpus replays, and every scenario runs live, on every push to GitHub, so keep recordings and scenarios short.
- A miss on a new recording blocks the feature's commit ([the design's "World capture"](../design/rewrite/design.md#world-capture)).
- A live run whose speech differs from the snapshot, where the replay of that run's captured world reproduces it, has met a new world: a rare situation becomes a new recording with a reviewed expectation; drift is re-recorded. Ordering differences with the same speech are ignored.
- A live failure the replay does not reproduce follows the triage path in [the design's "Scenarios and recordings"](../design/rewrite/design.md#scenarios-and-recordings); it is never rerun on chance.
- A failure is grouped by where speech first differs; a failing generated world is shrunk and its seed stored with the commit.

## The scenario format

The scenario file, the recording's markers, named fixtures, the speech files and the real-API matrix's file are in [the scenario format's design](../design/rewrite/scenarios.md).
