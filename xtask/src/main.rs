//! Workspace automation, invoked as `cargo xtask <command>`.
//!
//! xtask builds on every host, but only `ci`, `docs`, `parity`, `replay`,
//! `scenario replay`, `e2e-plan` and `coverage` exist on all of them; every
//! other command, with its module and dependencies, exists on Windows alone
//! (`#[cfg(windows)]`), and on another host it gets the usage text, which
//! lists only those eight.
//!
//! `ci` is the standard check for both local runs and GitHub Actions, so
//! the two cannot drift. On every host it runs the check of the crate
//! tiers (`xtask/src/tiers.rs`) and the scans that test code waits for evidence
//! (`xtask/src/waits.rs`), that UIA caches are read through shapes alone
//! (`xtask/src/shapes.rs`), and that the pure owners name nothing impure
//! (`xtask/src/ownership.rs`), that shared state matches its baseline
//! (`xtask/src/shared_state.rs`), that records are sealed
//! (`xtask/src/sealing.rs`), the count of the port markers per crate
//! (`xtask/src/markers.rs`), then the check of the scenario files and the
//! documentation check. On Windows it
//! then runs the workspace-hack checks, rustfmt, and clippy (warnings
//! denied) and unit tests for the whole workspace; on any other host,
//! clippy for [`LINUX_CRATES`] alone, then their unit tests instrumented
//! as the coverage gate (`coverage gate`), which GitHub Actions runs as
//! the `ci-linux` job. On both, clippy of the rewrite's Core's library
//! alone builds it without its `sim` feature, which every
//! other step turns on. Everything builds for the host's own
//! architecture.
//!
//! On Windows `ci` ends with the fault step, [`faults`]. Every step runs
//! whichever fails before it, and `ci` fails at the end naming each step
//! that failed. Each step prints one line, and its whole output goes to
//! `target/logs` ([`run_steps`]). The tier check and the scans, which build nothing, run at
//! once, each on a thread of its own ([`repository_checks`]).
//!
//! `e2e-plan`, on every host, prints how many groups the CI `e2e` job
//! runs the end-to-end suite in, as the job's matrix. See
//! `xtask/src/plan.rs`.
//!
//! `coverage`, on every host, measures line coverage per test level with
//! cargo-llvm-cov, and reports and merges a coverage run's levels
//! (`books/dev/src/how-to/coverage.md`). See `xtask/src/coverage.rs`.
//!
//! `parity`, on every host, prints each phase's parity with NVDA, computed
//! from its phase file's checklist, and with `--write` writes each phase
//! file's parity line, which `docs` checks. See `xtask/src/parity.rs`.
//!
//! `docs` checks the repository's Markdown documents: that every relative
//! link and every backticked repository path names something that exists,
//! that `docs/readme.md` indexes every document under `docs/`, and that
//! each published book under `books/` lists every page in its summary and
//! links nothing outside itself. See `xtask/src/docs.rs`.
//!
//! The commands below exist on Windows only.
//!
//! `check` is the fast local check: `ci`'s steps over only the packages a
//! branch's change reaches, or the whole of `ci` when a build setting
//! changed. See `xtask/src/check.rs` and `xtask/src/reach.rs`.
//!
//! `clean-targets` deletes the `target` folder of each worktree whose work
//! is on main, and `flaky` matches a GitHub Actions run's failed tests to
//! the known failures. See `xtask/src/clean_targets.rs` and
//! `xtask/src/flaky.rs`.
//!
//! `selfcheck` is the builder's self-check over the same change: the
//! patterns the rules name that no Clippy lint catches, and merge-conflict
//! markers in every tracked file. See `xtask/src/selfcheck.rs`.
//!
//! `faults` builds and runs the fault tests (`books/dev/src/reference/testing.md`, and
//! `books/dev/src/reference/crates/verbatim-faults.md`, "Failure paths"): clippy
//! of every crate with a `faults` feature with that feature on, one package
//! at a time, then each fault test target, into `target/debug`. No other
//! command turns a `faults` feature on, so the ordinary steps build and
//! lint exactly the shipped configuration.
//!
//! `demo` records one end-to-end scenario on this machine as a video for
//! the repository's `videos` folder: a test scenario's in `videos/tests`,
//! a demonstration's in `videos/demos`. See `xtask/src/demo.rs`.
//!
//! `nvda` builds the NVDA transcript add-on, captures what NVDA speaks, and
//! compares an end-to-end scenario with NVDA (`books/dev/src/how-to/nvda.md`).
//! See `xtask/src/nvda.rs`.
//!
//! `scenario nvda` records NVDA's two runs of a scenario file, and `scenario
//! accept` writes a scenario's snapshot (`docs/design/rewrite/scenarios.md`).
//! See `xtask/src/scenario.rs`. `scenario replay` replays the recordings
//! headless, and compares what Verbatim says with NVDA's speech
//! (`xtask/src/replay.rs`).
//!
//! `e2e-group` prints the end-to-end scenarios of one of the CI `e2e`
//! job's groups, and `e2e-durations` rewrites the table of scenario
//! durations the groups are sized by. See `xtask/src/group.rs` and
//! `xtask/src/durations.rs`.
//!
//! `windows-terminal` downloads and unpacks the pinned portable Windows
//! Terminal the terminal scenarios drive (`verbatim_e2e::windows_terminal`).
//!
//! `park` moves this Remote Desktop session onto the machine's console, so a
//! local end-to-end run keeps working with no RDP client connected. See
//! `xtask/src/park.rs`.
//!
//! `warm-speech` activates the Windows speech platform once, synthesizes one
//! short utterance, and reports how long each took, so a CI job pays the
//! platform's cold first synthesis before the tests that start synthesizer
//! hosts in parallel.
//!
//! `regenerate-terminal-conformance-expectations` records what the real
//! console host and Windows Terminal answer to the simulated terminal's
//! corpus, running `conformance-player` in each. See
//! `xtask/src/conformance.rs`.
//!
//! `record-terminal-streams` records what real programs write to a
//! terminal, from the recipes beside that corpus, as streams of it. See
//! `xtask/src/record.rs`.
//!
//! `trace start` and `trace stop` record a WPR trace of the CPU's
//! scheduling through two elevated tasks. See `xtask/src/trace.rs`.

// Its commands poll external processes and pace measurements.
// A developer's tool, never shipped or run by Verbatim, held to the
// test code's rules (`docs/design/lints-and-unsafe.md`, section 1).
#![allow(
    unsafe_code,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::disallowed_methods,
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

use std::collections::BTreeMap;
use std::env;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::str;
use std::time::{Duration, Instant};

use serde_json::Value;

#[cfg(windows)]
use windows::Media::SpeechSynthesis::SpeechSynthesizer;
#[cfg(windows)]
use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
#[cfg(windows)]
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

// The portable modules, built on every host.
// uia-facts' own comparison of its copied settings, so that their rules
// stay in one file (`uia-facts/readme.md`, "The workspace").
#[path = "../../uia-facts/check-copies/src/copies.rs"]
#[expect(
    dead_code,
    reason = "the lock's comparison needs the lock uia-facts' build derives, so only check-copies runs it"
)]
mod copies;
mod coverage;
mod docs;
mod failures;
mod items;
mod markers;
mod matrix;
mod ownership;
mod parity;
mod plan;
mod port_list;
// Every host checks the `runs` declarations; only `check`, on Windows,
// plans a run from them.
#[cfg_attr(
    not(windows),
    expect(dead_code, reason = "the plan is `check`'s, which is Windows-only")
)]
mod reach;
mod replay;
mod sealing;
mod shapes;
mod shared_state;
mod tiers;
mod waits;

// The Windows-only commands' modules: each is gated whole, never single
// functions inside it, so a Windows module never keeps a branch for
// another host compiling.
#[cfg(windows)]
mod agent;
#[cfg(windows)]
mod check;
#[cfg(windows)]
mod clean_targets;
#[cfg(windows)]
mod conformance;
#[cfg(windows)]
mod contain;
#[cfg(windows)]
mod demo;
#[cfg(windows)]
mod durations;
#[cfg(windows)]
mod flaky;
#[cfg(windows)]
mod group;
#[cfg(windows)]
mod local_e2e;
#[cfg(windows)]
mod notepads;
#[cfg(windows)]
mod nvda;
#[cfg(windows)]
mod park;
#[cfg(windows)]
mod perf;
#[cfg(windows)]
mod record;
#[cfg(windows)]
mod scenario;
#[cfg(windows)]
mod selfcheck;
#[cfg(windows)]
mod trace;

/// The crates `ci` lints and tests on a host other than Windows, each
/// passed to cargo as `-p`: the vocabulary tier, the logic crates
/// and xtask itself, so
/// the unit tests of the documentation check and the scans run there too
/// (`books/dev/src/reference/crates/readme.md`). Every crate here
/// must build on Linux, which GitHub's `ci-linux` job proves.
const LINUX_CRATES: &[&str] = &[
    "verbatim-model",
    "verbatim-model-old",
    "verbatim-protocol",
    "verbatim-windows-calls",
    "verbatim-recording-line",
    "verbatim-names-ids",
    "verbatim-window-classes",
    "verbatim-core",
    "verbatim-core-rewrite",
    "verbatim-speech",
    "verbatim-config",
    "verbatim-i18n",
    "verbatim-input",
    "verbatim-audio",
    "verbatim-text",
    "verbatim-recording",
    "verbatim-recording-db",
    "verbatim-core-shell-logic",
    "verbatim-ext-api",
    "verbatim-reader-rules",
    "verbatim-reader-rules-rewrite",
    "verbatim-outpost-logic",
    "verbatim-outpost-logic-rewrite",
    "verbatim-listener-logic",
    "verbatim-listener-logic-rewrite",
    "verbatim-replay",
    "verbatim-scenario",
    "verbatim-scenario-replay",
    "xtask",
];

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    // Everything a command starts ends with it, on every path (`contain`).
    // The handle is never closed here: closed as `main` returns, it would
    // end this process too, before its exit code is set, so every command
    // exited 0. Windows closes it as the process exits, once the code is
    // set.
    #[cfg(windows)]
    match contain::this_process() {
        Ok(job) => std::mem::forget(job),
        Err(error) => {
            eprintln!("could not place this command in a job: {error}");
            return ExitCode::FAILURE;
        }
    }
    match args.first().map(String::as_str) {
        Some("ci") => ci(),
        Some("docs") => docs::run(),
        Some("parity") => parity::run(&args[1..]),
        Some("replay") => replay::run("verbatim-replay", &args[1..]),
        Some("scenario") if args.get(1).is_some_and(|verb| verb == "replay") => {
            replay::run("verbatim-scenario-replay", &args[2..])
        }
        Some("recording") if args.get(1).is_some_and(|verb| verb == "print") => {
            replay::run("verbatim-recording-db", &args[1..])
        }
        Some("recording") if args.get(1).is_some_and(|verb| verb == "open") => {
            replay::run("verbatim-scenario-replay", &args[2..])
        }
        Some("e2e-plan") => plan::run(&args[1..]),
        Some("coverage") => coverage::run(&args[1..]),
        Some("ownership") => ownership_command(&args[1..]),
        #[cfg(windows)]
        Some("check") => check::run(&args[1..]),
        #[cfg(windows)]
        Some("selfcheck") => selfcheck::run(&args[1..]),
        #[cfg(windows)]
        Some("clean-targets") => clean_targets::run(&args[1..]),
        #[cfg(windows)]
        Some("flaky") => flaky::run(&args[1..]),
        #[cfg(windows)]
        Some("faults") => faults(),
        #[cfg(windows)]
        Some("park") => park::run(),
        #[cfg(windows)]
        Some("trace") => trace::run(&args[1..]),
        #[cfg(windows)]
        Some("measure") => perf::measure(&args[1..]),
        #[cfg(windows)]
        Some("demo") => demo::run(&args[1..]),
        #[cfg(windows)]
        Some("nvda") => nvda::run(&args[1..]),
        #[cfg(windows)]
        Some("scenario") => scenario::run(&args[1..]),
        #[cfg(windows)]
        Some("e2e") => local_e2e::run(&args[1..]),
        #[cfg(windows)]
        Some("e2e-group") => group::run(&args[1..]),
        #[cfg(windows)]
        Some("e2e-durations") => durations::run(&args[1..]),
        #[cfg(windows)]
        Some("windows-terminal") => windows_terminal(),
        #[cfg(windows)]
        Some("warm-speech") => warm_speech(),
        #[cfg(windows)]
        Some("regenerate-terminal-conformance-expectations") => conformance::regenerate(&args[1..]),
        #[cfg(windows)]
        Some("conformance-player") => conformance::player(&args[1..]),
        #[cfg(windows)]
        Some("record-terminal-streams") => record::run(&args[1..]),
        _ => {
            usage();
            ExitCode::from(2)
        }
    }
}

/// Prints the commands this host has.
fn usage() {
    eprintln!("usage: cargo xtask <command>");
    eprintln!("commands:");
    #[cfg(windows)]
    eprintln!(
        "  ci    crate tier check, source scans, documentation check, workspace-hack checks, rustfmt, and clippy and unit tests for the workspace, for the host's architecture"
    );
    #[cfg(not(windows))]
    eprintln!(
        "  ci    crate tier check, source scans, documentation check, and clippy and unit tests for the crates in LINUX_CRATES (xtask/src/main.rs), for the host's architecture"
    );
    eprintln!(
        "  e2e-plan  print the CI e2e job's matrix of groups, sized by xtask/e2e-durations.txt (--coverage for a coverage run's instrumented build)"
    );
    eprintln!(
        "  coverage  line coverage of the unit, mockapp and fault tests into target/coverage; report <name> <profiles> and merge <dir> for a coverage run (books/dev/src/how-to/coverage.md)"
    );
    eprintln!(
        "  docs  check that the documents' links and backticked repository paths exist, that docs/readme.md indexes every document under docs, and that each book under books lists its pages and links nothing outside itself"
    );
    eprintln!(
        "  parity  print each phase's parity with NVDA from its phase file's checklist; --write writes each phase file's parity line (xtask/src/parity.rs)"
    );
    eprintln!(
        "  ownership  check shared state against xtask/ownership-baseline/shared-state.txt, as ci does; --update-baseline rewrites it from the code"
    );
    eprintln!(
        "  replay  replay a flight-recorder dump through Core's reducer and print each input with its effects (cargo xtask replay <flight-recorder.jsonl> [--from <line>] [--to <line>])"
    );
    eprintln!(
        "  recording print  write a sealed recording's lines as JSON Lines, for jq (cargo xtask recording print <recording.sqlite or its folder>)"
    );
    eprintln!(
        "  recording open  replay a sealed recording with the scenario replay's checks (cargo xtask recording open <recording.sqlite or its folder>)"
    );
    eprintln!(
        "  scenario replay  replay scenarios' recordings of Verbatim's own runs, twice each, and fail on a miss or where the two replays differ (cargo xtask scenario replay [<name>...] [--exact])"
    );
    #[cfg(windows)]
    eprintln!(
        "  check  ci's steps over only the packages the branch's change reaches since its merge base with origin/main, or the whole of ci when a build setting changed (cargo xtask check [--base <commit>]; xtask/src/check.rs)"
    );
    #[cfg(windows)]
    eprintln!(
        "  selfcheck  the builder's self-check over the same change as check: exact hits (merge-conflict markers in any tracked file, catch-all error arms, missing backticked paths, dated amendment notes, arrows in prose) fail it; prompts are printed to fix or answer (cargo xtask selfcheck [--base <commit>]; xtask/src/selfcheck.rs)"
    );
    #[cfg(windows)]
    eprintln!(
        "  clean-targets  delete the target folder of each worktree whose branch is on main, unless it is locked, and print the space freed (cargo xtask clean-targets [--dry-run]; xtask/src/clean_targets.rs)"
    );
    #[cfg(windows)]
    eprintln!(
        "  flaky  match a GitHub Actions run's failed tests and scenarios to docs/flaky-tests.md by exact name, changing nothing (cargo xtask flaky <run-id>; xtask/src/flaky.rs)"
    );
    #[cfg(windows)]
    eprintln!(
        "  faults  clippy with the faults feature, then the fault tests, into target/debug (books/dev/src/reference/testing.md)"
    );
    #[cfg(windows)]
    eprintln!(
        "  demo  record one scenario on this machine as a video in videos/tests, or a demonstration in videos/demos (cargo xtask demo <scenario> [--name <name>])"
    );
    #[cfg(windows)]
    eprintln!(
        "  scenario  nvda <name>...: NVDA's runs of scenario files, today two alone and two recorded, until the run recording replaces the recorded ones; accept <name>: write its snapshot from its last live run"
    );
    #[cfg(windows)]
    eprintln!(
        "  nvda  build the NVDA transcript add-on, capture what NVDA speaks, or compare a scenario with NVDA; run `cargo xtask nvda` alone for its verbs"
    );
    #[cfg(windows)]
    eprintln!(
        "  park  move this Remote Desktop session to the console, unlocked, for unattended local runs"
    );
    #[cfg(windows)]
    eprintln!(
        "  trace  WPR traces of the CPU's scheduling: start, stop, waits <trace.etl>, or scenario <name> to trace a window inside one scenario and read it (books/dev/src/how-to/measuring.md)"
    );
    #[cfg(windows)]
    eprintln!(
        "  measure  run the measure set on this machine and report each latency stage's distribution (cargo xtask measure [--release | --verbatim-exe <path>]; books/dev/src/how-to/measuring.md)"
    );
    #[cfg(windows)]
    eprintln!(
        "  e2e   run end-to-end scenarios against this machine with an agent it starts and ends (cargo xtask e2e <scenario>... [--runs <n>])"
    );
    #[cfg(windows)]
    eprintln!(
        "  e2e-group  print the end-to-end scenarios of one of the CI e2e job's groups (cargo xtask e2e-group <index>/<count>)"
    );
    #[cfg(windows)]
    eprintln!(
        "  e2e-durations  rewrite xtask/e2e-durations.txt from the e2e jobs of the last <runs> CI runs on main (cargo xtask e2e-durations <runs>)"
    );
    #[cfg(windows)]
    eprintln!(
        "  windows-terminal  download and unpack the terminal scenarios' pinned portable Windows Terminal into target/e2e-stage"
    );
    #[cfg(windows)]
    eprintln!(
        "  warm-speech  activate the Windows speech platform, synthesize one utterance, and print how long each took and the default voice"
    );
}

/// Activates the Windows speech platform once through the binding
/// Verbatim's synthesizer in `verbatim-synth-onecore` uses: COM
/// initialized as MTA as that synthesizer does, one `SpeechSynthesizer`
/// constructed, its voice's display name read, one short SSML utterance
/// synthesized to its end, and the synthesizer dropped. It prints how long
/// the activation and the synthesis each took, so a CI job's log shows the
/// platform's cold cost, and fails when any step fails. The synthesis is
/// part of the warm-up because hosted synthesizers' first utterances on a
/// fresh runner, after a warm-up that only constructed a synthesizer, sent
/// nothing for the host's ten-second hang bound (runs 41267826098 and
/// 41853488071): `verbatim-synth-onecore` gets no audio until a whole
/// utterance is synthesized, so the first synthesis carries the cold cost.
#[cfg(windows)]
fn warm_speech() -> ExitCode {
    let started = Instant::now();
    match activate_speech() {
        Ok((voice, activated, bytes)) => {
            println!(
                "the Windows speech platform activated in {} ms, default voice {voice}; \
                 its first utterance synthesized to its end in {} ms, {bytes} bytes",
                activated.as_millis(),
                started.elapsed().saturating_sub(activated).as_millis()
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!(
                "xtask warm-speech: the Windows speech platform failed to activate after {} ms: {error}",
                started.elapsed().as_millis()
            );
            ExitCode::FAILURE
        }
    }
}

/// Constructs a speech synthesizer and synthesizes one short utterance to
/// its end; returns the voice's display name, how long the activation took
/// and the size of the utterance's stream.
#[cfg(windows)]
fn activate_speech() -> Result<(String, Duration, u64), String> {
    let started = Instant::now();
    // SAFETY: no reserved parameter; COM stays initialized for the process.
    let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    if hr.is_err() && hr != RPC_E_CHANGED_MODE {
        return Err(format!("CoInitializeEx failed: {:#010x}", hr.0));
    }
    let synth = SpeechSynthesizer::new().map_err(|error| format!("create synthesizer: {error}"))?;
    let voice = synth
        .Voice()
        .and_then(|voice| voice.DisplayName())
        .map_err(|error| format!("read the voice's name: {error}"))?;
    let activated = started.elapsed();
    let ssml = windows::core::HSTRING::from(
        "<speak version='1.0' xmlns='http://www.w3.org/2001/10/synthesis' xml:lang='en-US'>ready</speak>",
    );
    let stream = synth
        .SynthesizeSsmlToStreamAsync(&ssml)
        .and_then(|operation| operation.join())
        .map_err(|error| format!("synthesize the first utterance: {error}"))?;
    let bytes = stream
        .Size()
        .map_err(|error| format!("read the first utterance's size: {error}"))?;
    Ok((voice.to_string(), activated, bytes))
}

/// Downloads, checks, and unpacks the pinned portable Windows Terminal the
/// terminal scenarios drive into the runner-direct stage, as the suite's
/// first launch would: CI runs it as a step of its own, so a failed
/// download is reported before the suite starts.
#[cfg(windows)]
fn windows_terminal() -> ExitCode {
    let stage = verbatim_e2e::scenario::stage_directory();
    match verbatim_e2e::windows_terminal::prepare(&stage) {
        Ok(folder) => {
            println!(
                "Windows Terminal {} is ready, in portable mode, in {}",
                verbatim_e2e::windows_terminal::VERSION,
                folder.display()
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!(
                "could not prepare Windows Terminal {}: {error}",
                verbatim_e2e::windows_terminal::VERSION
            );
            ExitCode::FAILURE
        }
    }
}

/// The workspace root, the folder above xtask's.
fn workspace_root() -> &'static std::path::Path {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives in the workspace root")
}

/// `cargo xtask ownership`: the shared-state ratchet, as `ci` runs it
/// (`xtask/src/shared_state.rs`), or with `--update-baseline`, its counts
/// rewritten from the code.
fn ownership_command(rest: &[String]) -> ExitCode {
    let root = workspace_root();
    let result = match rest {
        [] => shared_state::check(root),
        [flag] if flag == "--update-baseline" => shared_state::update(root),
        _ => {
            eprintln!("usage: cargo xtask ownership [--update-baseline]");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("xtask ownership: {error}");
            ExitCode::FAILURE
        }
    }
}

/// `cargo xtask ci`: every step runs, whichever fails, so one run reports
/// every failure; the run fails at the end, naming each failed step.
fn ci() -> ExitCode {
    let root = workspace_root();
    let metadata = tiers::metadata(root);
    ci_after_metadata(root, metadata.as_ref())
}

/// `ci` on the workspace at `root` with its `cargo metadata` already read,
/// which `check` hands it when a change reaches everything.
fn ci_after_metadata(root: &std::path::Path, metadata: Result<&Value, &String>) -> ExitCode {
    let mut failed = repository_checks("ci", root, metadata);

    // No step names a target: everything builds for the host's own
    // architecture, x64 on an x64 machine and ARM64 on an ARM64 one, into
    // `target/debug`, the same output the end-to-end suite and plain
    // `cargo test` use.
    let steps = if cfg!(windows) {
        windows_steps()
    } else {
        other_host_steps()
    };
    let logs = logs_folder(root);
    failed.extend(run_steps("ci", &logs, &steps, cargo));
    #[cfg(windows)]
    failed.extend(run_steps("ci", &logs, &fault_steps(), cargo));
    // On another host the unit tests run instrumented, as the coverage
    // gate (`xtask/src/coverage.rs`).
    #[cfg(not(windows))]
    {
        println!("xtask ci: unit tests and the coverage gate");
        if coverage::run(&args(&["gate"])) != ExitCode::SUCCESS {
            eprintln!("xtask ci: step failed: unit tests and the coverage gate");
            failed.push("unit tests and the coverage gate");
        }
    }

    if failed.is_empty() {
        println!("xtask ci: all steps passed");
        ExitCode::SUCCESS
    } else {
        eprintln!("xtask ci: failed steps: {}", failed.join(", "));
        ExitCode::FAILURE
    }
}

/// One of the repository checks: its name and what it found, `Ok` holding
/// what a passed check reports, empty for most, and `Err` the findings.
type Finding = (&'static str, Result<String, String>);

/// A repository check's finding, with how long the check took.
type Timed = (Finding, Duration);

/// The repository checks, which read the sources and documents and build
/// nothing, each on a thread of its own, for `command_name` (`ci` or
/// `check`) on the workspace at `root` with its `cargo metadata`: the
/// crate tiers, then the determinism rule over the crates they cover, on
/// one thread, since the rule needs them, and every other scan on its own.
/// Each check prints one line, its name, passed or failed and its time, in
/// a fixed order once all have ended, so the output does not depend on
/// which ended first; a failed one also prints its first finding and the
/// path of its log under `target/logs`, which holds all of them. Returns
/// the name of each check that failed.
fn repository_checks(
    command_name: &str,
    root: &std::path::Path,
    metadata: Result<&Value, &String>,
) -> Vec<&'static str> {
    type Check<'a> = Box<dyn FnOnce() -> Vec<Timed> + Send + 'a>;
    let one = |name: &'static str, check: fn(&std::path::Path) -> Result<(), String>| -> Check {
        Box::new(move || vec![timed(name, || check(root).map(|()| String::new()))])
    };
    let checks: Vec<Check> = vec![
        Box::new(move || tiers_and_determinism(root, metadata)),
        Box::new(move || {
            vec![timed("the programs each package runs", || {
                metadata
                    .map_err(Clone::clone)
                    .and_then(|metadata| reach::check_runs(root, metadata))
                    .map(|()| String::new())
            })]
        }),
        one("waits in test code", waits::check),
        one("UIA cached reads through shapes", shapes::check),
        one("pure owners' names", ownership::check),
        one("shared state against its baseline", shared_state::check),
        one("sealed records", sealing::check),
        one("the real-API matrix's test modules", matrix::check),
        Box::new(move || vec![timed("port markers", || markers::check(root))]),
        one(
            "uia-facts' copies of the main workspace's settings",
            |root| {
                let mut failures = Vec::new();
                copies::tables(&root.join("uia-facts"), root, &mut failures)?;
                if failures.is_empty() {
                    Ok(())
                } else {
                    Err(failures.join(
                        "
",
                    ))
                }
            },
        ),
        one("scenario files", |root| {
            verbatim_scenario::files::check(root).map_err(|problems| problems.join("\n"))
        }),
        one("documents' links and paths", |root| {
            let violations = docs::violations(root)?;
            if violations.is_empty() {
                Ok(())
            } else {
                Err(format!(
                    "{}\n{} violations",
                    violations.join("\n"),
                    violations.len()
                ))
            }
        }),
    ];
    let ended: Vec<Vec<Timed>> = std::thread::scope(|scope| {
        let running: Vec<_> = checks.into_iter().map(|check| scope.spawn(check)).collect();
        running
            .into_iter()
            .map(|thread| match thread.join() {
                Ok(ended) => ended,
                Err(panic) => std::panic::resume_unwind(panic),
            })
            .collect()
    });
    let logs = logs_folder(root);
    if let Err(error) = std::fs::create_dir_all(&logs) {
        eprintln!(
            "xtask {command_name}: could not make {}: {error}",
            logs.display()
        );
    }
    let mut failed = Vec::new();
    for ((name, result), took) in ended.into_iter().flatten() {
        let took = took.as_secs_f64();
        let log = logs.join(log_name(name, 1, 1));
        let whole = match &result {
            Ok(report) => report.clone(),
            Err(error) => format!("{error}\n"),
        };
        let written = std::fs::write(&log, &whole);
        match (result, written) {
            // A report's last line is its total; the rest is in the log.
            (Ok(report), Ok(())) => match report.lines().next_back() {
                Some(total) => println!(
                    "xtask {command_name}: {name}: passed ({took:.1} s): {}",
                    total.trim()
                ),
                None => println!("xtask {command_name}: {name}: passed ({took:.1} s)"),
            },
            (Ok(report), Err(error)) => println!(
                "xtask {command_name}: {name}: passed ({took:.1} s), but its log could not be written ({error}):\n{report}"
            ),
            (Err(error), written) => {
                println!("xtask {command_name}: {name}: failed ({took:.1} s)");
                // A check's findings each name their file and line; the
                // first is printed.
                let first = error.lines().find(|line| !line.trim().is_empty());
                let details: Vec<String> = first.map(str::to_owned).into_iter().collect();
                match written {
                    Ok(()) => print_failure(&details, &log, &whole),
                    // The findings have no file to go to, so all are printed.
                    Err(write) => println!(
                        "  its log could not be written ({write}), so here is all of it:\n{whole}"
                    ),
                }
                failed.push(name);
            }
        }
    }
    failed
}

/// The crate tiers over `metadata`, then the determinism rule over the
/// crates they cover, which only the graph the tier check read names.
fn tiers_and_determinism(root: &std::path::Path, metadata: Result<&Value, &String>) -> Vec<Timed> {
    let started = Instant::now();
    let tiers = metadata.map_err(Clone::clone).and_then(tiers::check);
    let took = started.elapsed();
    match tiers {
        Ok((covered, offences)) => {
            let tiers = if offences.is_empty() {
                Ok(String::new())
            } else {
                Err(format!(
                    "the crate tiers are broken (see the NVDA provenance section of CLAUDE.md):\n  {}",
                    offences.join("\n  ")
                ))
            };
            vec![
                (("crate tiers", tiers), took),
                timed("determinism of the crates on a reducer's path", || {
                    ownership::determinism(root, &covered).map(|()| String::new())
                }),
            ]
        }
        Err(error) => vec![(("crate tiers", Err(error)), took)],
    }
}

/// `check`'s finding under `name`, with how long it took.
fn timed(name: &'static str, check: impl FnOnce() -> Result<String, String>) -> Timed {
    let started = Instant::now();
    let result = check();
    ((name, result), started.elapsed())
}

/// Where `ci` and `check` write each step's whole output, one file a step,
/// overwritten each run: `target/logs` under the workspace at `root`.
fn logs_folder(root: &Path) -> PathBuf {
    root.join("target").join("logs")
}

/// A step's log's file name: its name with every run of characters other
/// than letters and digits made one `-`, and its `number` of `count` when
/// more than one step has the name.
fn log_name(name: &str, number: usize, count: usize) -> String {
    let mut slug = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_matches('-');
    if count > 1 {
        format!("{slug}-{number}.log")
    } else {
        format!("{slug}.log")
    }
}

/// Whether the run is GitHub Actions', which sets `GITHUB_ACTIONS`: its
/// log then also carries each failed step's whole output.
fn on_github() -> bool {
    env::var_os("GITHUB_ACTIONS").is_some()
}

/// Prints a failed step's `details`, one line each, the path of its whole
/// output, `log`, and on GitHub Actions that output, `whole`.
fn print_failure(details: &[String], log: &Path, whole: &str) {
    for detail in details {
        println!("  {detail}");
    }
    println!("  full log: {}", log.display());
    if on_github() {
        println!("{whole}");
    }
}

/// Runs each of `steps` in turn as `command_name`'s, through `run`, which
/// writes the step's whole output to the log file it is given, under
/// `logs`, and returns why the step failed; goes on after a failure. Each
/// step prints one line, its name, passed or failed and its time, and a
/// failed one also what its log names ([`failures::summary`]) and the
/// log's path. Returns the name of each step that failed.
fn run_steps(
    command_name: &str,
    logs: &Path,
    steps: &[Step],
    mut run: impl FnMut(&[String], &Path) -> Result<(), String>,
) -> Vec<&'static str> {
    let mut failed = Vec::new();
    if let Err(error) = std::fs::create_dir_all(logs) {
        eprintln!(
            "xtask {command_name}: could not make {}: {error}",
            logs.display()
        );
        return steps.iter().map(|(name, _)| *name).collect();
    }
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    for (name, cargo_args) in steps {
        let count = steps.iter().filter(|(other, _)| other == name).count();
        let number = {
            let seen = seen.entry(name).or_insert(0);
            *seen += 1;
            *seen
        };
        let label = if count > 1 {
            format!("{name} ({number} of {count})")
        } else {
            (*name).to_owned()
        };
        let log = logs.join(log_name(name, number, count));
        print!("xtask {command_name}: {label}: ");
        // The line ends when the step does; its start shows what runs.
        std::io::Write::flush(&mut std::io::stdout()).ok();
        let started = Instant::now();
        let result = run(cargo_args, &log);
        let took = started.elapsed().as_secs_f64();
        match result {
            Ok(()) => println!("passed ({took:.1} s)"),
            Err(error) => {
                println!("failed ({took:.1} s): {error}");
                let whole = std::fs::read(&log).map_or_else(
                    |read| format!("its log could not be read: {read}"),
                    |bytes| String::from_utf8_lossy(&bytes).into_owned(),
                );
                print_failure(&failures::summary(&whole), &log, &whole);
                failed.push(*name);
            }
        }
    }
    failed
}

/// Runs cargo with `cargo_args`, its output and errors both written to
/// `log`, failing when it cannot start or exits with failure.
fn cargo(cargo_args: &[String], log: &Path) -> Result<(), String> {
    let file =
        File::create(log).map_err(|error| format!("could not write {}: {error}", log.display()))?;
    let errors = file
        .try_clone()
        .map_err(|error| format!("could not share {}: {error}", log.display()))?;
    let status = Command::new(env!("CARGO"))
        .args(cargo_args)
        .stdout(file)
        .stderr(errors)
        .status()
        .map_err(|error| format!("could not run cargo: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(status.to_string())
    }
}

/// The crates with a `faults` feature, each linted with it on.
#[cfg(windows)]
const FAULT_CRATES: &[&str] = &[
    "verbatim-audio",
    "verbatim-uia",
    "verbatim-uia-rops",
    "verbatim-ia2",
    "verbatim-outpost",
    "verbatim-supervisor",
    "mockapp",
];

/// The fault test targets, each its package's and its name: test targets
/// with `required-features = ["faults"]`, which the ordinary steps skip,
/// and `verbatim-audio`'s `mixer`, whose tests that wait on the mixer's
/// observation point are compiled only with the feature.
#[cfg(windows)]
const FAULT_TESTS: &[(&str, &str)] = &[
    ("verbatim-audio", "mixer"),
    ("verbatim-supervisor", "fault_paths"),
    ("mockapp", "batch_faults"),
    ("mockapp", "executors_agree"),
    ("mockapp", "failure_paths"),
    ("mockapp", "shutdown"),
    ("mockapp", "time_limits"),
    ("mockapp", "window_messages"),
];

/// The fault step's cargo invocations: clippy of each of [`FAULT_CRATES`]
/// with its `faults` feature, one package at a time so no feature reaches
/// a package that did not ask for it, then each of [`FAULT_TESTS`], all
/// into `target/debug`.
#[cfg(windows)]
fn fault_steps() -> Vec<Step> {
    let mut steps: Vec<Step> = FAULT_CRATES
        .iter()
        .map(|package| {
            (
                "fault clippy",
                args(&[
                    "clippy",
                    "-p",
                    package,
                    "--features",
                    "faults",
                    "--all-targets",
                    "--",
                    "-D",
                    "warnings",
                ]),
            )
        })
        .collect();
    steps.extend(fault_test_steps(&["test"]));
    steps
}

/// Each of [`FAULT_TESTS`] as a step, cargo's arguments `prefix` and then
/// the package with its `faults` feature and the test target: `test` for
/// `ci`, `llvm-cov test` for a coverage run.
#[cfg(windows)]
fn fault_test_steps(prefix: &[&str]) -> Vec<Step> {
    FAULT_TESTS
        .iter()
        .map(|(package, test)| {
            let mut cargo_args = args(prefix);
            cargo_args.extend(args(&[
                "-p",
                package,
                "--features",
                "faults",
                "--test",
                test,
            ]));
            ("fault tests", cargo_args)
        })
        .collect()
}

/// `cargo xtask faults`: the fault step on its own.
#[cfg(windows)]
fn faults() -> ExitCode {
    let failed = run_steps(
        "faults",
        &logs_folder(workspace_root()),
        &fault_steps(),
        cargo,
    );
    if failed.is_empty() {
        println!("xtask faults: all steps passed");
        ExitCode::SUCCESS
    } else {
        eprintln!("xtask faults: failed steps: {}", failed.join(", "));
        ExitCode::FAILURE
    }
}

/// One cargo invocation of `ci`: the step's name and cargo's arguments.
type Step = (&'static str, Vec<String>);

/// Turns a list of string literals into cargo's arguments.
fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|arg| (*arg).to_owned()).collect()
}

/// The tests that run one at a time, after the rest, as a cargo-nextest
/// filter; `.config/nextest.toml` says why each is here.
const SERIAL_TESTS: &str = concat!(
    "binary_id(verbatim-synth-host::hosting) | binary_id(verbatim-synth-host::protocol)",
    " | binary_id(verbatim-audio::mixer)",
    " | binary_id(verbatim-agent) | binary_id(verbatim-ia2)",
    " | binary_id(verbatim-listener) | binary_id(verbatim-win32)",
    " | binary_id(verbatim-guardian::guardian)",
);

/// The filter of the unit tests that run many at once: every test but
/// [`SERIAL_TESTS`].
fn unit_test_filter() -> String {
    format!("not ({SERIAL_TESTS})")
}

/// One cargo-nextest run of the workspace's tests as a step: cargo's
/// arguments `command` (`nextest run`, or `cargo llvm-cov`'s `llvm-cov
/// nextest` with its options), then `--workspace`, one test at a time when
/// `serial`, and `filter` as the filter expression.
fn nextest_step(name: &'static str, command: &[&str], filter: &str, serial: bool) -> Step {
    let mut cargo_args = args(command);
    cargo_args.push("--workspace".to_owned());
    if serial {
        cargo_args.extend(args(&["--test-threads", "1"]));
    }
    cargo_args.extend(["-E".to_owned(), filter.to_owned()]);
    (name, cargo_args)
}

/// `ci`'s cargo steps on Windows: the workspace-hack checks, rustfmt, and
/// clippy and unit tests for the whole workspace. The workspace-hack crate
/// must match what cargo-hakari would generate, and every package must
/// depend on it, or commands that select different packages build
/// dependencies apart again (`books/dev/src/how-to/setup.md`, "The workspace-hack
/// crate"). The unit tests run under cargo-nextest, many at once, but for
/// [`SERIAL_TESTS`], which run after them, one at a time; then the
/// doctests, which nextest does not run.
fn windows_steps() -> Vec<Step> {
    vec![
        ("workspace-hack", args(&["hakari", "generate", "--diff"])),
        (
            "workspace-hack dependencies",
            args(&["hakari", "manage-deps", "--dry-run"]),
        ),
        ("rustfmt", args(&["fmt", "--all", "--check"])),
        (
            "clippy",
            args(&[
                "clippy",
                "--workspace",
                "--all-targets",
                "--",
                "-D",
                "warnings",
            ]),
        ),
        without_the_sim_feature(),
        nextest_step(
            "unit tests",
            &["nextest", "run"],
            &unit_test_filter(),
            false,
        ),
        nextest_step(
            "unit tests that run one at a time",
            &["nextest", "run"],
            SERIAL_TESTS,
            true,
        ),
        ("doctests", args(&["test", "--workspace", "--doc"])),
    ]
}

/// `ci`'s cargo steps on any other host: clippy (warnings denied, all
/// targets) for [`LINUX_CRATES`] alone; their unit tests run after it, as
/// the coverage gate. rustfmt and the workspace-hack checks read source
/// and metadata the same way on every host, and the Windows jobs run every
/// crate's doctests, so the Windows jobs' run of them suffices.
fn other_host_steps() -> Vec<Step> {
    let packages: Vec<String> = LINUX_CRATES
        .iter()
        .flat_map(|name| ["-p".to_owned(), (*name).to_owned()])
        .collect();
    let mut clippy = args(&["clippy", "--all-targets"]);
    clippy.extend(packages);
    clippy.extend(args(&["--", "-D", "warnings"]));
    vec![("clippy", clippy), without_the_sim_feature()]
}

/// Clippy of the rewrite's Core alone, its library only: the workspace's
/// build turns `sim` on for it, through the replay, Core's shell and its own
/// dev-dependency, and the product's does not. In an invocation of its own,
/// with no test target, no other package's features join it and no
/// `cfg(test)` code compiles.
fn without_the_sim_feature() -> Step {
    (
        "clippy without the sim feature",
        args(&[
            "clippy",
            "-p",
            "verbatim-core-rewrite",
            "--lib",
            "--",
            "-D",
            "warnings",
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A failed step neither stops the run nor hides a later failure, and
    /// each step, a repeated name's each time, writes a log of its own.
    #[test]
    fn every_step_runs_after_one_fails() {
        let temp = verbatim_test_temp::TempFolder::new("xtask-run-steps");
        let steps: Vec<Step> = vec![
            ("rustfmt", args(&["fmt"])),
            ("fault clippy", args(&["clippy"])),
            ("fault clippy", args(&["nextest"])),
        ];
        let mut ran = Vec::new();
        let failed = run_steps("ci", temp.path(), &steps, |cargo_args, log| {
            ran.push(cargo_args[0].clone());
            std::fs::write(log, &cargo_args[0]).expect("write the log");
            if cargo_args[0] == "nextest" {
                Ok(())
            } else {
                Err("exit code: 1".to_owned())
            }
        });
        assert_eq!(ran, ["fmt", "clippy", "nextest"]);
        assert_eq!(failed, ["rustfmt", "fault clippy"]);
        for (file, text) in [
            ("rustfmt.log", "fmt"),
            ("fault-clippy-1.log", "clippy"),
            ("fault-clippy-2.log", "nextest"),
        ] {
            assert_eq!(
                std::fs::read_to_string(temp.path().join(file)).expect("the step's log"),
                text
            );
        }
    }

    /// A log's name is its step's, lower case, with one `-` for each run of
    /// other characters, numbered when the name repeats.
    #[test]
    fn a_logs_name_is_its_steps() {
        assert_eq!(
            log_name("uia-facts' copies of the main workspace's settings", 1, 1),
            "uia-facts-copies-of-the-main-workspace-s-settings.log"
        );
        assert_eq!(log_name("fault tests", 3, 8), "fault-tests-3.log");
    }

    /// Both hosts lint the rewrite's Core with `sim` off, which no other
    /// step builds.
    #[test]
    fn both_hosts_lint_the_core_without_the_sim_feature() {
        for steps in [windows_steps(), other_host_steps()] {
            let names: Vec<&str> = steps.iter().map(|(name, _)| *name).collect();
            assert!(
                names.contains(&"clippy without the sim feature"),
                "{names:?}"
            );
        }
    }
}
