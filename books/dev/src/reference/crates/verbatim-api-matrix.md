# verbatim-api-matrix

The real-API matrix's tests: a Windows-tier test crate whose modules each test one `supported <module>` cell of the matrix's file, `crates/verbatim-model/matrix.txt`, whose format and rows are in [verbatim-model](verbatim-model.md) ("The real-API matrix"). The design is [The real-API matrix](https://github.com/Neurrone/verbatim/blob/main/docs/design/rewrite/scenarios.md#the-real-api-matrix).

Its modules are `src/uia/` and `src/msaa/`, one per supported cell, named after the row (`step_read`, `read_name`). Each test calls through `WinPlatform<CallsOnly>` ([verbatim-reader-windows](verbatim-reader-windows.md)), against mockapp's provider over `fixtures/focus.json`, and the `step Read` cells also against the shell's taskbar, a real application's window. `src/common.rs` holds what they share:

- A batch runs as one job of a worker on the test's thread, which then releases everything the answer named and checks that its arena keeps nothing.
- Under UI Automation a node is reached by steps from the window's first child, since UI Automation puts the title bar's element first; under MSAA by its child id, with the client area answering as Windows' own does (mockapp's `client-identity`).
- `gone` disconnects the node where it stands (mockapp's `disconnect`) after reaching it, then runs the step on it. UI Automation answers a gone element's parent and text pattern as none, with no error, so on that API a walk from it ends at the top with nothing above it, and a text step fails as it would on an element with no text. An MSAA object is named by its window and ids, so a read that makes no call into the application, such as its window's class, answers for a gone one as before, and UI Automation registers a follow on a gone element as on any other.
- `hang` runs a job on a worker of its own thread, holds the job's first provider call (mockapp's `hold`), lets go of the worker's lease while the call is held, and releases it: the step answers once the call returns, every later call refused. A step's job has ten steps: a read of the desktop window, which calls nothing of mockapp's, the step, held, and the same step eight times more, each of which fails at its first call, refused by the gate, where a call made would have answered.
- A follow's cells run the follow's job and then its registration's (`Job::Register`), whose callbacks hand what they heard to the test through the worker's `Hearing`.
- A `WaitForCaret` cell runs one look (`Job::Look`) against the baseline an earlier `Caret` step held, the last of its wait, so the caret where it was is the wait's bound.
- Each test holds one lock for its whole run, so the tests run one at a time: mockapp's `hold` holds any client's call, and a process whose threads connect to UI Automation at once can hang as it exits ([Faults in UI Automation](../uia-bugs.md), "A process that used UIA can hang or crash as it exits").

`src/contract/` is the remote-program contract suite, the `uia-remote` column's `supported contract` cells: a module per kind of step the outposts' emitter table runs as a program (`step_caret`, `step_read_text`), each with the one case `contract`. A case runs its steps on mockapp's text field through `WinPlatform<Contract>`, whose `Programs` asks `programs::next` as an outpost's worker does and, for each step a program read, reads it again by calls (`Segment::read_by_calls`) and answers it from the calls' read. It fails unless each program answered all its steps without falling back, each program's read is the calls' (ranges compared by their ends, everything else exactly), and each program executed no more instructions than its steps declare, counted by `verbatim_uia_rops::counting`. The cases read a caret before the steps that start from its points, so a program holds steps that depend on each other.

The tests are ignored by default, since they need the desktop, and run under the desktop rules with `cargo build -p mockapp` and then `cargo test -p verbatim-api-matrix -- --ignored`.

`cargo xtask ci` holds the modules and the cells to each other (`xtask/src/matrix.rs`):

- A cell `supported a::b` names the module at `src/a/b.rs` or `src/a/b/mod.rs`.
- That module holds a `#[test]` function named after each outcome its row's kind requires: `value`, `missing` and `gone` for a read; `value`, `gone` and `hang` for a step; `delivered` and `order` for an event; `effect` and `gone` for an act.
- Every test in the crate is in a module a cell names, under one of its row kind's outcomes.
- Each `live:` line of the file names a heading of [Faults in UI Automation](../uia-bugs.md).
- Each kind of the emitter table (`crates/verbatim-reader-windows/src/programs/table.rs`) has its row's `uia-remote` cell `supported contract` and the case `contract` in `src/contract/step_<kind>.rs`, and each `supported contract` cell's kind is in the table, so a new kind of program cannot reach the outposts without its case.
