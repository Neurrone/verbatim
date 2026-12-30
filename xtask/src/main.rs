//! Workspace automation, invoked as `cargo xtask <command>`.
//!
//! xtask builds on every host, but only `ci`, `docs`, `map`,
//! `parity`, `recording`, `scenario replay`, `e2e-plan`, `coverage` and `ownership`
//! exist on all of them; every other command, with its module and
//! dependencies, exists on Windows alone (`#[cfg(windows)]`), and on
//! another host it gets the usage text, which lists only those.
//!
//! `ci` is the standard check for both local runs and GitHub Actions, so
//! the two cannot drift. On every host it runs the check of the crate
//! tiers (`xtask/src/tiers.rs`) and the scans that test code waits for evidence
//! (`xtask/src/waits.rs`), that UI Automation caches are read in one place
//! (`xtask/src/cached_reads.rs`), and that the pure owners name nothing impure
//! (`xtask/src/ownership.rs`), that shared state matches its baseline
//! (`xtask/src/shared_state.rs`), that records are sealed
//! (`xtask/src/sealing.rs`), that no Rust file is over its length
//! (`xtask/src/file_length.rs`), the count of the port markers per crate
//! (`xtask/src/markers.rs`), then the check of the scenario files and the
//! documentation check. On Windows it
//! then runs the workspace-hack checks, rustfmt, and clippy (warnings
//! denied), and unit tests, the scenarios' replay and doctests for the
//! whole workspace, in parts that GitHub Actions runs in a job each and
//! that `ci <part>` runs alone (`xtask/src/parts.rs`); on any other host,
//! clippy for [`linux_crates`](crate::ci::linux_crates) alone, then their unit tests instrumented
//! as the coverage gate (`coverage gate`), which GitHub Actions runs as
//! the `ci-linux` job. On both, clippy of the rewrite's Core's library
//! alone builds it without its `sim` feature, which every
//! other step turns on. Everything builds for the host's own
//! architecture.
//!
//! Every step of `ci` runs whichever fails before it, and `ci` fails at the
//! end naming each step that failed. Each step prints one line, and its whole output goes to
//! `target/logs` ([`run_steps`](crate::ci::run_steps)). The tier check and the scans, which build nothing, run at
//! once, each on a thread of its own ([`repository_checks`](crate::ci::repository_checks)).
//!
//! `e2e-plan`, on every host, prints how many groups the CI `e2e` job
//! runs the end-to-end suite in, as the job's matrix. See
//! `xtask/src/plan.rs`.
//!
//! `coverage`, on every host, measures line coverage per test level with
//! cargo-llvm-cov, and reports and merges a coverage run's levels.
//! See `xtask/src/coverage.rs`.
//!
//! `parity`, on every host, prints each phase's parity with NVDA, computed
//! from its phase file's checklist. See `xtask/src/parity.rs`.
//!
//! `docs` checks the repository's Markdown documents: that every relative
//! link and every backticked repository path names something that exists,
//! that `docs/readme.md` indexes every document under `docs/`, and that
//! each published book under `books/` lists every page in its summary and
//! links nothing outside itself. See `xtask/src/docs.rs`.
//!
//! `map` prints each module of the crates with its line count and its doc's
//! first line. See `xtask/src/map.rs`.
//!
//! The commands below exist on Windows only.
//!
//! `check` is the quick local check: the repository checks, Clippy, and the
//! tests of only the packages a branch changed, or the whole of `ci` when a
//! build setting changed. See `xtask/src/check.rs` and `xtask/src/reach.rs`.
//!
//! `clean-targets` deletes the `target` folder of each worktree whose work
//! is on main, the main checkout's stale build output and the old folders
//! tests left in the system's temp folder. `clean-targets --unused`, for a
//! worktree whose `target` has grown and where nothing builds, deletes from
//! that worktree's `target` only what the usual commands no longer use. `flaky`
//! matches a GitHub Actions run's failed tests to the known failures. See
//! `xtask/src/clean_targets.rs` and `xtask/src/flaky.rs`.
//!
//! `selfcheck` is the builder's self-check: the repository checks, then, over
//! the same change, the patterns the rules name that no Clippy lint catches, merge-conflict
//! markers in every tracked file, and the builder's checklist to answer.
//! See `xtask/src/selfcheck.rs`.
//!
//! `nvda` builds the NVDA transcript add-on, captures what NVDA speaks, and
//! compares an end-to-end scenario with NVDA.
//! See `xtask/src/nvda.rs`.
//!
//! `scenario nvda` records NVDA's two runs of a scenario file, and `scenario
//! accept` writes a scenario's snapshot.
//! See `xtask/src/scenario.rs`. `scenario replay` replays the recordings
//! headless, and compares what Verbatim says with NVDA's speech
//! (`xtask/src/replay.rs`).
//!
//! `e2e-group` prints the end-to-end scenarios of one of the CI `e2e`
//! job's groups, and `e2e-durations` rewrites the table of scenario
//! durations the groups are sized by. See `xtask/src/group.rs` and
//! `xtask/src/durations.rs`. `e2e-cut-short` finalizes the recording a
//! scenario's run cut short left on the stage and copies it to the
//! scenario's artifacts (`verbatim_e2e::cut_short`).
//!
//! `windows-terminal` downloads and unpacks the pinned portable Windows
//! Terminal the terminal scenarios drive (`verbatim_e2e::windows_terminal`), and `vlc` the
//! pinned VLC that an `application vlc` fixture opens (`verbatim_e2e::vlc`).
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
//! `reload-rules [module]` copies the rules in `extensions/builtin` beside the
//! Verbatim that runs and has it read them again. See
//! `xtask/src/reload_rules.rs`.
//!
//! `record-terminal-streams` records what real programs write to a
//! terminal, from the recipes beside that corpus, as streams of it. See
//! `xtask/src/record.rs`.
//!
//! `trace start` and `trace stop` record a WPR trace of the CPU's
//! scheduling through two elevated tasks. See `xtask/src/trace.rs`.

#![cfg_attr(test, allow(clippy::wildcard_enum_match_arm))]
// Its commands poll external processes and pace measurements.
// A developer's tool, never shipped or run by Verbatim, held to the
// test code's rules.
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

// The portable modules, built on every host.
mod cached_reads;
mod ci;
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
mod file_length;
mod items;
mod map;
mod markers;
mod matrix;
mod not_run;
mod ownership;
mod parity;
mod parts;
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
mod shared_state;
mod test_features;
mod tiers;
mod uia_facts_trigger;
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
mod contain;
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
mod reload_rules;
#[cfg(windows)]
mod scenario;
#[cfg(windows)]
mod selfcheck;
#[cfg(windows)]
mod trace;

use std::env;
use std::process::ExitCode;
#[cfg(windows)]
use std::time::{Duration, Instant};

#[cfg(windows)]
use windows::Media::SpeechSynthesis::SpeechSynthesizer;
#[cfg(windows)]
use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
#[cfg(windows)]
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

use ci::ci;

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
        Some("ci") => ci(&args[1..]),
        Some("docs") => docs::run(),
        Some("map") => map::run(&args[1..]),
        Some("parity") => parity::run(&args[1..]),
        Some("scenario") if args.get(1).is_some_and(|verb| verb == "replay") => {
            replay::run("verbatim-scenario-replay", &args[2..])
        }
        Some("recording")
            if args
                .get(1)
                .is_some_and(|verb| ["print", "batches", "focus"].contains(&verb.as_str())) =>
        {
            replay::run("verbatim-recording-db", &args[1..])
        }
        Some("recording") if args.get(1).is_some_and(|verb| verb == "compare") => {
            let compare = std::iter::once("--compare".to_owned()).chain(args[2..].iter().cloned());
            replay::run("verbatim-scenario-replay", &compare.collect::<Vec<_>>())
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
        Some("park") => park::run(),
        #[cfg(windows)]
        Some("trace") => trace::run(&args[1..]),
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
        Some("e2e-cut-short") => cut_short(),
        #[cfg(windows)]
        Some("windows-terminal") => unpack(&verbatim_e2e::windows_terminal::RELEASE),
        #[cfg(windows)]
        Some("vlc") => unpack(&verbatim_e2e::vlc::RELEASE),
        #[cfg(windows)]
        Some("warm-speech") => warm_speech(),
        #[cfg(windows)]
        Some("reload-rules") => reload_rules::run(&args[1..]),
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
        "  ci    crate tier check, source scans, documentation check, workspace-hack checks, rustfmt, and clippy and unit tests for the workspace, for the host's architecture; with a part's name, that part alone (cargo xtask ci [lints|units|programs]; xtask/src/parts.rs)"
    );
    #[cfg(not(windows))]
    eprintln!(
        "  ci    crate tier check, source scans, documentation check, and clippy and unit tests for the crates `linux_crates` gives on another host (xtask/src/ci.rs), for the host's architecture"
    );
    eprintln!(
        "  e2e-plan  print the CI e2e job's matrix of groups, sized by xtask/e2e-durations.txt (--coverage for a coverage run's instrumented build)"
    );
    eprintln!(
        "  coverage  line coverage of the unit tests into target/coverage; report <name> <profiles> and merge <dir> for a coverage run (books/dev/src/how-to/coverage.md)"
    );
    eprintln!(
        "  docs  check that the documents' links and backticked repository paths exist, that docs/readme.md indexes every document under docs, and that each book under books lists its pages and links nothing outside itself"
    );
    eprintln!(
        "  map  print each module of the crates, or of one, with its line count and its doc's first line (cargo xtask map [<crate>])"
    );
    eprintln!(
        "  parity  print each phase's parity with NVDA from its phase file's checklist (xtask/src/parity.rs)"
    );
    eprintln!(
        "  ownership  check shared state against xtask/ownership-baseline/shared-state.txt, as ci does; --update-baseline rewrites it from the code; either way, also check the pure owners' names, as ci does"
    );
    eprintln!(
        "  recording print  say which extra files a sealed recording has and whether each lies beside it, on the standard error, then write its lines, a scenario's markers among them by time, as JSON Lines, for jq (cargo xtask recording print <recording.sqlite or its folder>); for questions in SQL see books/dev/src/how-to/recordings.md"
    );
    eprintln!(
        "  recording batches  the ten batches of UI Automation calls that the outposts made for one input each and that a remote program would have shortened most, over all the recordings given (cargo xtask recording batches <recording.sqlite or its folder>...)"
    );
    eprintln!(
        "  recording compare  how what two recordings say differs, or those of the same paths in two folders, and how many are alike; it fails where any differ (cargo xtask recording compare <old> <new>)"
    );
    eprintln!(
        "  recording focus  the focus events and foreground changes of recordings in order, a line each: when, which kind, the name and role where the event holds them, the program and the window (cargo xtask recording focus <recording.sqlite or its folder>...)"
    );
    eprintln!(
        "  recording open  say which extra files a sealed recording has, as recording print does, and what it holds for debugging, then replay it as scenario replay does, for as long as it takes (cargo xtask recording open <recording.sqlite or its folder, or a dump's folder> [--checks]); to look inside it see books/dev/src/how-to/recordings.md"
    );
    eprintln!(
        "  scenario replay  replay scenarios' recordings of Verbatim's own runs, four at once, and fail on a miss or a departure, or where a recording's speech is not its scenario's snapshot; --checks also restores Core and the readers from their own saved states, which must change nothing (cargo xtask scenario replay [<name>...] [--checks])"
    );
    #[cfg(windows)]
    eprintln!(
        "  check  ci's steps over only the packages the branch's change reaches since its merge base with origin/main, or the whole of ci when a build setting changed (cargo xtask check [--base <commit>]; xtask/src/check.rs)"
    );
    #[cfg(windows)]
    eprintln!(
        "  selfcheck  the repository checks, as check runs them, then the builder's self-check over the same change: exact hits (merge-conflict markers in any tracked file, catch-all error arms, missing backticked paths, dated amendment notes, arrows in prose) fail it; prompts are printed to fix or answer; then the builder's checklist to answer in the report (cargo xtask selfcheck [--base <commit>]; xtask/src/selfcheck.rs)"
    );
    #[cfg(windows)]
    eprintln!(
        "  clean-targets  delete the target folder of each worktree whose branch is on main, unless it is locked, clear the main checkout's stale build output except eSpeak NG's and wxWidgets', and the folders tests left in the system's temp folder over two days ago, and print the space freed; or with --unused, when this worktree's own target has grown and nothing builds in it, delete from it only the build output the usual commands no longer use (cargo xtask clean-targets [--unused] [--dry-run]; xtask/src/clean_targets.rs)"
    );
    #[cfg(windows)]
    eprintln!(
        "  flaky  match a GitHub Actions run's failed tests and scenarios to docs/flaky-tests.md by exact name, changing nothing (cargo xtask flaky <run-id>; xtask/src/flaky.rs)"
    );
    #[cfg(windows)]
    eprintln!(
        "  scenario  nvda <name>...: NVDA's runs of scenario files, today two alone and two recorded, until the run recording replaces the recorded ones; accept <name>: write its snapshot from its last live run"
    );
    #[cfg(windows)]
    eprintln!(
        "  nvda  build the NVDA transcript add-on, or capture what NVDA speaks; run `cargo xtask nvda` alone for its verbs"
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
        "  e2e   run end-to-end scenarios against this machine with an agent it starts and ends (cargo xtask e2e <scenario>... [--runs <n>]); --keep-recording keeps each scenario's recording of one run where nothing refuses it, and --failing-replay adds every scenario whose recording fails its replay (cargo xtask e2e [<scenario>...] --keep-recording [--failing-replay], or cargo xtask e2e <scenario> --keep-recording --into <folder>)"
    );
    #[cfg(windows)]
    eprintln!(
        "  e2e-group  print the end-to-end scenarios of one of the CI e2e job's groups, or the applications job's (cargo xtask e2e-group <index>/<count>, or applications)"
    );
    #[cfg(windows)]
    eprintln!(
        "  e2e-durations  rewrite xtask/e2e-durations.txt from the e2e jobs of the last <runs> CI runs on main (cargo xtask e2e-durations <runs>)"
    );
    #[cfg(windows)]
    eprintln!(
        "  e2e-cut-short  finalize the recording a scenario's run cut short left in target/e2e-stage, and copy it to the scenario's artifacts"
    );
    #[cfg(windows)]
    eprintln!(
        "  windows-terminal  download and unpack the terminal scenarios' pinned portable Windows Terminal into target/e2e-stage"
    );
    #[cfg(windows)]
    eprintln!(
        "  vlc  download and unpack the pinned VLC that an application vlc fixture opens into target/e2e-stage"
    );
    #[cfg(windows)]
    eprintln!(
        "  reload-rules [module]  copy the rules in extensions/builtin, or one module's, beside the Verbatim that runs, have it read them again, and print what came of each module"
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
///
/// On GitHub's runners the activation usually takes 0.7 to 1.4 seconds on
/// x64 and 1.2 to 2.3 on ARM64, and in a few runs up to 5 on either (runs
/// read on 2026-12-23).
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

/// Keeps the recording of the scenario's run that was cut short, if one was.
#[cfg(windows)]
fn cut_short() -> ExitCode {
    match verbatim_e2e::cut_short::keep_left() {
        Ok(Some(scenario)) => {
            println!("{scenario} was cut short; its recording is with its artifacts");
            ExitCode::SUCCESS
        }
        Ok(None) => {
            println!("no scenario's run was cut short");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("could not keep the recording of a run cut short: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Downloads, checks, and unpacks a program's pinned release into the
/// runner-direct stage, as the first run that needs it would: CI runs it as a
/// step of its own, so a failed download is reported before a scenario starts.
#[cfg(windows)]
fn unpack(release: &verbatim_e2e::portable::Release) -> ExitCode {
    let stage = verbatim_e2e::scenario::stage_directory();
    match verbatim_e2e::portable::prepare(release, &stage) {
        Ok(folder) => {
            println!(
                "{} {} is ready, in portable mode, in {}",
                release.name,
                release.version,
                folder.display()
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!(
                "could not prepare {} {}: {error}",
                release.name, release.version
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
/// (`xtask/src/shared_state.rs`), or with `--update-baseline`, its list
/// rewritten from the code, what is new too; then `ci`'s check of the pure
/// owners' names ([`ownership::check`]), whether the first passed or not.
fn ownership_command(rest: &[String]) -> ExitCode {
    let root = workspace_root();
    let shared_state = match rest {
        [] => shared_state::check(root, shared_state::Stale::Written),
        [flag] if flag == "--update-baseline" => shared_state::update(root),
        _ => {
            eprintln!("usage: cargo xtask ownership [--update-baseline]");
            return ExitCode::from(2);
        }
    };
    let names = ownership::check(root).map(|()| String::new());
    let mut code = ExitCode::SUCCESS;
    for result in [shared_state, names] {
        match result {
            Ok(report) if report.is_empty() => {}
            Ok(report) => println!("xtask ownership: {report}"),
            Err(error) => {
                eprintln!("xtask ownership: {error}");
                code = ExitCode::FAILURE;
            }
        }
    }
    code
}
