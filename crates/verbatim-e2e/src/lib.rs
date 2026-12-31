//! The end-to-end suite: the scenario files run against a real Verbatim.
//!
//! This crate is dev-only: it drives a real, running Verbatim (and target
//! applications such as Notepad) through the test agent
//! (`verbatim-agent`, `verbatim_agent::protocol`) and, once tunneled
//! through it, Verbatim's own control plane (`verbatim_control`). It is a
//! library so the suite's one test binary, `tests/e2e.rs`, and the xtask
//! commands that plan and record scenarios can read it.
//!
//! [`registry`] is the entry point: every live scenario is a named
//! [`registry::ScenarioDef`] made from its scenario file
//! ([`scenario_file`]). [`registry::run_named`] is what each scenario's
//! test in `crates/verbatim-e2e/tests/e2e.rs` calls. [`run_recording`]
//! collects and checks the recording Verbatim makes of each run.
//! [`artifacts`] is the host-side artifacts (a summary, the timeline and
//! Verbatim's logs, kept for every run) both sides of that process boundary
//! agree on without any argument passing between them.
//!
//! Every live scenario needs an already-running agent to connect to. None
//! of them start one: `cargo test` and `cargo xtask ci` must stay green
//! with no agent and no Verbatim anywhere, so every live test is ignored, listed as ignored by a workspace test run, and the
//! end-to-end job runs them with `--ignored`. Run that way without
//! [`endpoint`] set, [`registry::run_named`] fails rather than reporting a
//! pass. `session_info` (`agent_reports_an_interactive_window_station` in
//! `crates/verbatim-e2e/tests/e2e.rs`) is
//! not a scenario, a precondition check every scenario depends on, so it
//! stays a plain ignored test outside the registry, failing the same
//! way without [`endpoint`].
//!
//! Local verification: build `verbatim-agent` (debug),
//! start the agent, which listens on loopback by default (its default port,
//! `verbatim_agent::protocol::DEFAULT_PORT`, is deliberately not in the
//! 47000s — see that constant's doc comment for why), export
//! `VERBATIM_E2E_ENDPOINT=127.0.0.1:44001`, and run
//! `cargo test -p verbatim-e2e -- --ignored --test-threads=1`. Tests run strictly
//! serially by design (documented on [`scenario::ScenarioRun`]): this suite
//! launches a real Verbatim on the developer's live desktop, and
//! `--test-threads=1` is how both a local run and CI honor that.
//!
//! Tier: tool; dev-only. The suite is one test binary, `tests/e2e.rs`, with its own `main`, which runs each scenario on a thread of its own. Start reading at `registry`, then `scenario`.
//!
//! - Every live test is ignored and fails when no endpoint is set, so a scenario that cannot reach an agent has not passed.
//! - A scenario is taken off GitHub's runs only by its file's `local-only` line, which cannot be written without a reason, or by an `application` or `web-page` fixture, which moves it to the `applications` job.
//! - The workspace's run lock, `target/e2e-run.lock`, allows one live run at a time.
//! - A `fault` step's waits each end on evidence within a bound: the control connection's end, a new Core in Verbatim's job, its readiness event. Any frame on the control connection before its end fails the step. From then on, the exits of every process that joined Verbatim's job before the new Core, is no longer running and had not exited before the request are expected; the new Core is the first to join that the agent was not told of, by its join, so a reused pid is told apart. The logs are checked without the guardian's lines the fault must write of the faulted Core, its message and exit kind, which are required, the faulted Core's own lines from the request on, and the panic line carrying the fault's own message (Claude, 2026-12-20). The time from Core's end, read from the guardian's line, to the new Core's focus utterance, with the recording's announcement it waited behind, is written to the run's `restarts.txt` and printed, never asserted (`scenario::restart`). A `fault crash-listener` or `fault crash-outposts` step instead crashes every running reader of the kind through the agent's `CrashProcess`, waits for each to exit with `STATUS_ACCESS_VIOLATION` and for a replacement in Verbatim's job; their exits are expected, and Core's defect line of each end is taken out of the logs (`scenario::reader_crash`, Claude, 2026-12-20). An `unheard` step first suspends the listener through the agent's `SuspendProcess`, acts, waits for its evidence, and then crashes the listener the same way.
//! - Every entry new in Verbatim's dumps folder is copied into the run's artifacts, and each fails the run as a crash does but a dump the scenario asked for: `check dump`'s, which `DumpRecorder`'s reply names, and those its `fault` steps make. A `check dump` scenario runs Verbatim traced on small sections whatever level is asked (`scenario::Keeping`), and its dump must pass the replay's own checks from a root part of Core's, run as a program within a limit, so that xtask, which links this crate, builds none of Core (`verbatim-scenario-replay --check-dump`, `scenario::trace_dumps`, Claude, 2026-12-22).

#![cfg_attr(test, allow(clippy::wildcard_enum_match_arm))]
// A test-only crate, which may panic as test code does.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::exit,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::map_err_ignore,
    clippy::panic,
    clippy::panic_in_result_fn,
    clippy::string_slice,
    clippy::unreachable,
    clippy::unwrap_in_result,
    clippy::unwrap_used
)]
#![forbid(unsafe_code)]

pub mod agent_client;
pub mod artifacts;
pub mod command_line;
pub mod cut_short;
pub mod nvda;
mod nvda_capture;
pub mod nvda_pin;
pub mod nvda_run;
mod nvda_settings;
pub mod portable;
pub mod registry;
pub mod run_recording;
pub mod run_summary;
pub mod scenario;
pub mod scenario_file;
mod scenarios;
pub mod speech;
pub mod timeline;
pub mod vlc;
pub mod windows_terminal;

pub use agent_client::AgentClient;
pub use scenario::ScenarioRun;
pub use speech::SpeechCollector;
pub use timeline::Timeline;

/// Environment variable naming the endpoint (`host:port`) of an already
/// running `verbatim-agent`. Every live test in this crate checks
/// [`endpoint`] first and fails when it is unset.
pub const ENDPOINT_ENV: &str = "VERBATIM_E2E_ENDPOINT";

/// `CREATE_NO_WINDOW`, the process creation flag every console program the
/// harness starts itself (cargo, `curl.exe`, `tar.exe`) is started with:
/// it gets a console with no window, writing to the standard handles it
/// inherits, so a harness run without a console of its own never has
/// Windows give one a new console, which Windows would hand to the default
/// terminal application, the user's own Windows Terminal.
pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Reads [`ENDPOINT_ENV`], which every live test in this crate checks
/// first. `None` means "no agent is reachable", and the live test fails.
#[must_use]
pub fn endpoint() -> Option<String> {
    std::env::var(ENDPOINT_ENV)
        .ok()
        .filter(|value| !value.is_empty())
}
