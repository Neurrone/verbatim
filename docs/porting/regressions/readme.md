# Regression cases to carry

Part of [the porting guide](../readme.md). Every test of today's Core, readers, supervisor and replay crates, and of mockapp, with what it protects and where its case goes in the rewrite. A test is deleted only once its case is carried or ruled obsolete ([the skeleton phase](../../roadmap/skeleton.md), "Placement and machinery").

`rulings.tsv` has one row per test: its file, its name, the behaviour it protects, the ruling (`scenario`, `record-test`, `simulator`, `matrix`, `kept` or `obsolete`), the phase that needs it (`slice` or `later`) and, where one is needed, the reason.

- A ruling is a proposal, most of them made from the test's name and its assertions' first lines. Read the test's body before deleting it, and correct its row. A `simulator` row becomes `scenario` or `record-test`.
- `python -I docs/porting/regressions/list.py . <tests.jsonl>` lists the tests as they stand, and `python -I docs/porting/regressions/check.py <tests.jsonl> docs/porting/regressions/rulings.tsv` fails on a test with no row or a row with no test. A carried test's row is deleted with the test.

## Who carries the slice's rows

The rows of Core's queue, requests, held ids and peers that its machinery alone can express are carried, in `crates/verbatim-core-rewrite/src/tests/`. Each other `slice` row is carried by an item of [the skeleton phase](../../roadmap/skeleton.md):

- "Records as the state plan shapes them": the focus rules, the caret and review keys, say-all, terminals, announcements and text, in Core's `focus/`, `keys/`, `terminal/` and `terminal_model/` and its other test files not named below. So are the probe verdicts and the reads of a plain node in `event_queue/tests.rs`, and the held ids of a committed focus in `tests/held_tokens.rs`.
- "Transport": `event_queue/limiter_tests.rs`, `tests/merge.rs`, and the supervisor crate's `relay.rs` and `writer.rs`.
- "Core's shell launches, holds and ends its children": the spares in `supervisor/policy.rs`, the rows of `event_queue/outposts_tests.rs` where the foreground or Verbatim's own window starts an outpost, and the supervisor crate's `lib.rs`.
- "Reader reducers and workers": the listener's, the outposts' and the reader rules' crates, and mockapp's tests ruled `record-test` or `simulator`.
- "The real-API matrix with its build check": mockapp's tests ruled `matrix` or `kept`.
- "A dump replays across all processes in scenario replay": `dump.rs`, `flight_recorder.rs`, `recorder.rs`, the checkpoint rows of `event_queue/tests.rs`, `tests/replay_fixture.rs`, `tests/replay_validity.rs` and the replay crate.
- "The real shells": `tests/shell.rs`, and the keys named at exit in `keys/strokes.rs`.
