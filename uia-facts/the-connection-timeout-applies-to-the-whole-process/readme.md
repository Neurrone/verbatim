# The connection timeout applies to the whole process

## Fact

Both UIA timeouts are settings of the client process, not of a client object: the value any client object in the process set last applies to every client object's calls, and a client object made later that sets nothing does not reset it (`books/dev/src/reference/uia-bugs.md`, the fault of that name). A read on a client object that set 500 ms waits the 1,000 ms another client object set after it, and the reverse waits 500 ms (10,013 and 508 ms in the original `h5` pair, which set 10,000 ms).

## The fault

### Trigger

Any client object in a process sets `IUIAutomation2::ConnectionTimeout`.

### Symptoms

The value applies to every client object in the process, and the most recent setting by any of them wins. An explicit read on a client object that had set 500 ms waited 10,013 ms after another client object in the process set 10,000 ms; the reverse case waited 508 ms (`h5_*`). A client object created later that sets nothing does not reset it. The transaction timeout behaves the same: a client set both to 1,000 ms, and a client created earlier on another thread then read 1,000 and 1,000, where it had read 10,000 and 20,000 before (E1).

So one client that sets a long timeout lengthens every other client's waits: a client creation that set 10 seconds explained a 10-second `GetFocusedElement` in File Explorer (E1).

### Not affected

Not measured across processes; each process has its own value (inferred from the per-process results above).

### Workarounds that worked

- Verbatim's choice: both timeouts are set once per process, to `UIA_CONNECTION_TIMEOUT` (2 seconds) and `UIA_TRANSACTION_TIMEOUT` (10 seconds), during UIA's first-time setup in `crates/verbatim-uia/src/client.rs`, and nothing else sets them. Tests that need a different value change it for the whole test process, which runs that test alone (mockapp's runner gives each test a process of its own, legacy:crates/mockapp/tests/common/harness.rs).

### Workarounds that didn't work

- A shorter timeout per client or per call: any other client's setting replaces it (E1).

### NVDA

NVDA leaves UIA's defaults, setting neither timeout in its source, so it does not meet this.

### Reproduction test

These are in legacy:crates/mockapp/tests/uia_bugs/the_connection_timeout_applies_to_the_whole_process.rs; each passed 20 of 20 runs:

- `timeouts_set_through_one_client_are_read_by_another` reproduces E1: both timeouts set through one client are what a client made before, on another thread, reads.
- No test reproduces `h5`'s waits, a call on one client waiting the connection timeout another client set last: Dickson decided (2026-10-19) not to keep tests for them in this milestone. The fact binary in [`uia-facts/the-connection-timeout-applies-to-the-whole-process/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/the-connection-timeout-applies-to-the-whole-process/readme.md) times them.
- `the_first_client_in_a_process_has_verbatims_timeouts` and `making_a_client_keeps_the_timeouts_another_set` show that Verbatim's workaround holds. With the setup's setting removed, the first failed 20 of 20 runs, reading UIA's defaults of 2,000 and 20,000 ms; with client creation setting the timeouts as well, the second failed 20 of 20.

### Evidence

[`uia-facts/the-connection-timeout-applies-to-the-whole-process/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/the-connection-timeout-applies-to-the-whole-process/readme.md): E1 and `h5`, their figures and the binary that reproduces `h5`; [Focus in Core](../../books/dev/src/explanation/design/focus-in-core.md), "Time limits".

## What Verbatim relies on

`set_process_timeouts` inside `ensure_ready` (`crates/verbatim-uia/src/client/setup.rs`), which sets both timeouts once per process, and every deadline built from `CONNECTION_TIMEOUT` and `TRANSACTION_TIMEOUT` (`crates/deterministic/verbatim-model/src/limits.rs`, which Core's waits and the outposts' tasks take, and legacy:old/verbatim-supervisor/src/retire.rs). If the timeouts became per client object, Verbatim's other client objects would run on UIA's defaults (a 20-second transaction timeout) and those deadlines would abandon calls still waiting.

## Method

The kept CI tests, in legacy:crates/mockapp/tests/uia_bugs/the_connection_timeout_applies_to_the_whole_process.rs, read the timeouts back: `timeouts_set_through_one_client_are_read_by_another` (E1), `the_first_client_in_a_process_has_verbatims_timeouts` and `making_a_client_keeps_the_timeouts_another_set`. The program shows what no test can, since it is a timed wait: that the value read back is the one a call waits by.

Each trial starts a new provider program, its one UIA window's UI thread busy until released. Client object A, on the main thread, sets the connection timeout; client object B, made on another thread, sets another; then A reads the busy window (`ElementFromHandle`, then `CurrentName`), which fails at the connection timeout in force.

- `whole-process`: A sets 500 ms and B then 1,000 ms; then A sets 1,000 ms and B 500 ms. The original pair, `h5_main500_other10000` and `h5_main10000_other500`, set 10,000 ms where this sets 1,000 ms, which shows the same with less waiting.

Judged: the HRESULT (deterministic) and the wait (a band from B's timeout).

## Recorded results

| Figure | Date | Machine | Source | Threshold |
|---|---|---|---|---|
| E1: a client object made first read 1,000 and 1,000 after another set both | 2026-10-10 | Build 26200 | the mockapp experiments, in git at b0a1989, now the CI tests | The tests |
| `h5_main500_other10000`: 10,013 ms; `h5_main10000_other500`: 508 ms; `h5_default` 2,014 ms; `h5_main500` 514 ms | 2026-10-18 | Build 26200 | `recorded/h5_*.out` | `UIA_E_TIMEOUT`; bands then 10,000 to 11,550 and 500 to 625 ms; the program now sets 2,000 ms, band 1,984 to 2,350 ms, and 484 to 625 ms |
| First uia-facts run, `whole-process`, B longer: `UIA_E_TIMEOUT` 5 of 5, 10,013 ms (10,010 to 10,019) | 2026-11-05 | Build 26200.9711, `UIAutomationCore.dll` 7.2.26100.9549, AMD Ryzen 7 5700G | c84ab856 | Pass |
| First uia-facts run, `whole-process`, B shorter: `UIA_E_TIMEOUT` 5 of 5, 506.9 ms (504.1 to 513.8) | 2026-11-05 | As above | As above | Pass |
| uia-facts run at 500 and 1,000 ms: `UIA_E_TIMEOUT`; B longer 1,015.8 ms, B shorter 500.8 ms | 2026-11-06 | Build 26200.9711, `UIAutomationCore.dll` 7.2.26100.9549, AMD Ryzen 7 5700G | ff23f81a | Pass |

## How to rerun

`uia-facts/build.ps1`, then `target\debug\the-connection-timeout-applies-to-the-whole-process.exe`, or one case with `--case`. No desktop, application or debugger. The tests: `cargo test -p mockapp --test uia_bugs -- --exact timeouts_set_through_one_client_are_read_by_another`, and the same with the other two names.

## Evidence kept

- `recorded/h5_default.out`, `h5_main500.out`, `h5_main500_other10000.out`, `h5_main10000_other500.out`: `h5`'s outputs. Cited: each read's outcome and wait.
