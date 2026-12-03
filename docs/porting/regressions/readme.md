# Regression cases to carry

Part of [the porting guide](../readme.md). Every test of today's Core, readers, supervisor and replay crates, and of mockapp, with what it protects and where its case goes in the rewrite. A test is deleted only once its case is carried or ruled obsolete ([the skeleton phase](../../roadmap/skeleton.md), "Placement and machinery").

`rulings.tsv` has one row per test: its file, its name, the behaviour it protects, the ruling (`scenario`, `record-test`, `simulator`, `matrix`, `kept` or `obsolete`), the phase that needs it (`slice` or `later`) and, where one is needed, the reason.

- A ruling is a proposal, most of them made from the test's name and its assertions' first lines. Read the test's body before deleting it, and correct its row.
- `python -I docs/porting/regressions/list.py . <tests.jsonl>` lists the tests as they stand, and `python -I docs/porting/regressions/check.py <tests.jsonl> docs/porting/regressions/rulings.tsv` fails on a test with no row or a row with no test. A carried test's row is deleted with the test.
