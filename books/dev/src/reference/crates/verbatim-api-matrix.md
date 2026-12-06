# verbatim-api-matrix

The real-API matrix's tests: a Windows-tier test crate whose modules each test one `supported <module>` cell of the matrix's file, `crates/verbatim-model/matrix.txt`, whose format and rows are in [verbatim-model](verbatim-model.md) ("The real-API matrix"). The design is [The real-API matrix](https://github.com/Neurrone/verbatim/blob/main/docs/design/rewrite/scenarios.md#the-real-api-matrix).

It holds no module yet: the Windows `Platform` its tests call through is not built, so every cell is planned or not applicable.

`cargo xtask ci` holds the modules and the cells to each other (`xtask/src/matrix.rs`):

- A cell `supported a::b` names the module at `src/a/b.rs` or `src/a/b/mod.rs`.
- That module holds a `#[test]` function named after each outcome its row's kind requires: `value`, `missing` and `gone` for a read; `value`, `gone` and `hang` for a step; `delivered` and `order` for an event; `effect` and `gone` for an act.
- Every test in the crate is in a module a cell names, under one of its row kind's outcomes.
- Each `live:` line of the file names a heading of [Faults in UI Automation](../uia-bugs.md).
