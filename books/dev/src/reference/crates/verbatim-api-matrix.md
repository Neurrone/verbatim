# verbatim-api-matrix

The real-API matrix's tests: a Windows-tier test crate whose modules each test one `supported <module>` cell of the matrix's file, `crates/verbatim-model/matrix.txt`, whose format and rows are in [verbatim-model](verbatim-model.md) ("The real-API matrix"). The design is [The real-API matrix](https://github.com/Neurrone/verbatim/blob/main/docs/design/rewrite/scenarios.md#the-real-api-matrix).

Its modules are `src/uia/` and `src/msaa/`, one per supported cell, named after the row (`step_read`, `read_name`). Each test calls through `WinPlatform<CallsOnly>` ([verbatim-reader-windows](verbatim-reader-windows.md)), against mockapp's provider over `fixtures/focus.json`, and the `step Read` cells also against the shell's taskbar, a real application's window. `src/common.rs` holds what they share:

- A batch runs as one job of a worker on the test's thread, which then releases everything the answer named and checks that its arena keeps nothing.
- Under UI Automation a node is reached by steps from the window's first child, since UI Automation puts the title bar's element first; under MSAA by its child id, with the client area answering as Windows' own does (mockapp's `client-identity`).
- `gone` disconnects the node where it stands (mockapp's `disconnect`) after reaching it, then runs the step on it. UI Automation answers a gone element's parent and text pattern as none, with no error, so on that API a walk from it ends at the top with nothing above it, and a text step fails as it would on an element with no text.
- `hang` runs the step on a worker of its own thread, holds the step's first provider call (mockapp's `hold`), lets go of the worker's lease while the call is held, and releases it: the step answers once the call returns, every later call refused.
- Each test holds one lock for its whole run, so the tests run one at a time: mockapp's `hold` holds any client's call, and a process whose threads connect to UI Automation at once can hang as it exits ([Faults in UI Automation](../uia-bugs.md), "A process that used UIA can hang or crash as it exits").

The tests are ignored by default, since they need the desktop, and run under the desktop rules with `cargo build -p mockapp` and then `cargo test -p verbatim-api-matrix -- --ignored`.

`cargo xtask ci` holds the modules and the cells to each other (`xtask/src/matrix.rs`):

- A cell `supported a::b` names the module at `src/a/b.rs` or `src/a/b/mod.rs`.
- That module holds a `#[test]` function named after each outcome its row's kind requires: `value`, `missing` and `gone` for a read; `value`, `gone` and `hang` for a step; `delivered` and `order` for an event; `effect` and `gone` for an act.
- Every test in the crate is in a module a cell names, under one of its row kind's outcomes.
- Each `live:` line of the file names a heading of [Faults in UI Automation](../uia-bugs.md).
