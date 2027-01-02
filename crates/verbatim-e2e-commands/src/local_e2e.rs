//! `cargo xtask e2e <scenario>... [--local-only] [--runs <n>] [--keep-recording [--failing-replay] [--into <folder>]]`: runs end-to-end scenarios
//! against this machine, each `n` times, with an agent this command starts
//! and ends. The
//! agent is this command's child, inside its job (`xtask/src/contain.rs`), so
//! stopping the command, by any means, ends the agent, and the agent's
//! launches end with it; no agent is left listening for the next run.
//!
//! With `--endpoint <host:port> --verbatim-dir <folder>`, the scenarios run
//! instead against an agent already started on another machine, launching
//! the Verbatim in that machine's folder; no agent is built or started here.
//!
//! `--local-only` adds every scenario the registry marks local-only, those
//! GitHub's runner leaves out, that is not named already and has a snapshot.
//! One with none has nothing to hold its speech to, as while it uses features
//! not built yet, so it is named as left out and runs only by its own name.
//!
//! Each run is its own `cargo test` of the one scenario, so each has its
//! own log, `target/e2e-runs/<scenario>-<run>.log`. The suite writes a
//! scenario's artifacts to one folder that its next run replaces, so a
//! failed run's folder is moved to `target/e2e-runs/<scenario>-<run>`,
//! where the runs after it cannot overwrite it. The command empties
//! `target/e2e-runs` as it starts, so everything there is from its own
//! runs, and refuses to start while another command runs scenarios in this
//! checkout ([`crate::batch_lock`]). A line per run, with how long it took, is printed as it ends, and
//! the command fails when any run failed. Verbatim's executables are built
//! before the first run, so the build the suite makes in its first scenario
//! finds nothing to do (Claude, 2026-12-20). The first run after a build
//! is still slower than the rest: it is the first launch of each new
//! executable, each of Verbatim's processes starting later.
//!
//! `--keep-recording` runs each scenario once on this machine, recorded at
//! `detailed`, and has `verbatim-scenario-replay --keep` keep each that passes
//! as its scenario's recording, or name each reason it may not
//! (`books/dev/src/explanation/design/recording.md`, "Keeping a recording for
//! a scenario"): the
//! build that ran it replays it, so more runs, another machine
//! or another level are refused. One that is not kept stops none after it, is
//! named again at the end, and stays in its run's artifacts.
//! `--failing-replay` adds every scenario whose recording fails its replay by
//! this build, which `verbatim-scenario-replay --failing` names. `--into <folder>`
//! keeps the one scenario's recording there instead of beside it.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::Instant;

use verbatim_e2e::artifacts::RunResult;
use verbatim_e2e::scenario::{REWRITE, SHARED_PACKAGES, refuse_beside_the_users_verbatim};
use xtask::workspace_root;

use crate::agent::{Agent, ENDPOINT, PORT};
use crate::batch_lock::BatchLock;

/// An agent's address on another machine, and the folder there holding the
/// Verbatim it launches.
type Remote = (String, String);

/// What a command line asks.
#[derive(Debug, PartialEq, Eq)]
struct Asked {
    /// The scenarios, in order.
    scenarios: Vec<String>,
    /// How many times each runs.
    runs: u32,
    /// The other machine's agent and Verbatim folder, if they are named.
    remote: Option<Remote>,
    /// Where to keep each run's recording, if they are kept.
    keep: Option<Kept>,
    /// Whether every scenario whose recording fails its replay runs too.
    failing: bool,
}

/// Where a run's recording is kept.
#[derive(Debug, PartialEq, Eq)]
enum Kept {
    /// Beside its scenario, as the scenario's recording.
    Beside,
    /// In this folder, the recording of one scenario.
    Into(String),
}

/// The level a kept recording is made at.
const KEPT_LEVEL: &str = "detailed";

/// Runs the scenarios.
pub fn run(args: &[String]) -> ExitCode {
    let level = std::env::var(verbatim_e2e::run_recording::RECORD_ENV).ok();
    let asked = match parse(args)
        .and_then(known)
        .and_then(|asked| kept_at(asked, level.as_deref()))
    {
        Ok(asked) => asked,
        Err(message) => {
            eprintln!("{message}");
            eprintln!(
                "usage: cargo xtask e2e <scenario>... [--local-only] [--runs <n>] [--endpoint <host:port> --verbatim-dir <folder>] [--keep-recording [--failing-replay] [--into <folder>]]"
            );
            return ExitCode::from(2);
        }
    };
    match run_all(&asked) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

/// What the command line `args` asks.
fn parse(args: &[String]) -> Result<Asked, String> {
    let mut scenarios = Vec::new();
    let mut runs = None;
    let (mut endpoint, mut verbatim_dir) = (None, None);
    let (mut keep, mut failing, mut into, mut local_only) = (false, false, None, false);
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if arg == "--keep-recording" {
            keep = true;
        } else if arg == "--failing-replay" {
            failing = true;
        } else if arg == "--into" {
            into = Some(args.next().ok_or("--into takes a folder")?.clone());
        } else if arg == "--endpoint" {
            endpoint = Some(args.next().ok_or("--endpoint takes an address")?.clone());
        } else if arg == "--verbatim-dir" {
            verbatim_dir = Some(args.next().ok_or("--verbatim-dir takes a folder")?.clone());
        } else if arg == "--runs" {
            runs = Some(
                args.next()
                    .and_then(|value| value.parse().ok())
                    .filter(|runs| *runs > 0)
                    .ok_or("--runs takes a count above zero")?,
            );
        } else if arg == "--local-only" {
            local_only = true;
        } else if arg.starts_with('-') {
            return Err(format!("unknown option {arg}"));
        } else {
            scenarios.push(arg.clone());
        }
    }
    if local_only {
        add_local_only(&mut scenarios)?;
    }
    if scenarios.is_empty() && !failing {
        return Err("name at least one scenario".to_owned());
    }
    let remote = match (endpoint, verbatim_dir) {
        (Some(endpoint), Some(verbatim_dir)) => Some((endpoint, verbatim_dir)),
        (None, None) => None,
        _ => return Err("--endpoint and --verbatim-dir are given together".to_owned()),
    };
    let keep = match (keep, into) {
        (false, Some(_)) => return Err("--into goes with --keep-recording".to_owned()),
        (false, None) if failing => {
            return Err("--failing-replay goes with --keep-recording".to_owned());
        }
        (false, None) => None,
        (true, into) => {
            if local_only {
                return Err(
                    "--keep-recording takes the scenarios' names or --failing-replay".to_owned(),
                );
            }
            if into.is_some() && (scenarios.len() != 1 || failing) {
                return Err("--into takes one scenario's recording".to_owned());
            }
            // Its own build must replay the recording, so it is made here, once.
            if runs.is_some_and(|runs| runs > 1) {
                return Err(
                    "--keep-recording keeps one run's recording of each scenario".to_owned(),
                );
            }
            if remote.is_some() {
                return Err(
                    "--keep-recording keeps a run on this machine, which this build replays"
                        .to_owned(),
                );
            }
            let dumped = |name: &&String| {
                verbatim_e2e::registry::find(name).is_some_and(|def| {
                    def.found.scenario.check == Some(verbatim_scenario::scenario::Check::Dump)
                })
            };
            if let Some(dumped) = scenarios.iter().find(dumped) {
                return Err(format!(
                    "--keep-recording keeps a recorded run, and {dumped}'s check dump runs Verbatim traced"
                ));
            }
            Some(into.map_or(Kept::Beside, Kept::Into))
        }
    };
    Ok(Asked {
        scenarios,
        runs: runs.unwrap_or(1),
        remote,
        keep,
        failing,
    })
}

/// Adds to `scenarios` each local-only one that has a snapshot and is not among
/// them, and prints the name of each that has none.
fn add_local_only(scenarios: &mut Vec<String>) -> Result<(), String> {
    for def in verbatim_e2e::registry::every().filter(|def| def.local_only.is_some()) {
        if scenarios.iter().any(|named| named == def.name) {
            continue;
        }
        if def.found.snapshot()?.is_some() {
            scenarios.push(def.name.to_owned());
        } else {
            println!("left out, with no snapshot: {}", def.name);
        }
    }
    Ok(())
}

/// `asked`, unless it names a scenario that there is not: each name becomes
/// that of a log and of the folders a run's artifacts are moved between.
fn known(asked: Asked) -> Result<Asked, String> {
    let unknown = |name: &&String| verbatim_e2e::registry::find(name).is_none();
    match asked.scenarios.iter().find(unknown) {
        Some(name) => Err(format!("no scenario is named {name}")),
        None => Ok(asked),
    }
}

/// `asked`, unless it keeps a recording and `level`, the level the
/// environment asks for, is another than [`KEPT_LEVEL`].
fn kept_at(asked: Asked, level: Option<&str>) -> Result<Asked, String> {
    match level {
        Some(level) if asked.keep.is_some() && level != KEPT_LEVEL => Err(format!(
            "--keep-recording records at {KEPT_LEVEL}, and {}={level}",
            verbatim_e2e::run_recording::RECORD_ENV
        )),
        Some(_) | None => Ok(asked),
    }
}

/// Builds, starts the agent unless `asked` names one, and runs each
/// scenario as many times as it asks, round after round, keeping the
/// recordings it asks to keep; true when every run passed and every recording
/// was kept.
fn run_all(asked: &Asked) -> Result<bool, String> {
    let Asked {
        scenarios,
        runs,
        remote,
        keep,
        failing,
    } = asked;
    let (runs, remote) = (*runs, remote.as_ref());
    let root = workspace_root();
    let _batch = BatchLock::take(&root.join("target"))?;
    if remote.is_none() {
        refuse_beside_the_users_verbatim().map_err(|error| error.to_string())?;
        crate::agent::build(root)?;
        // The images the suite builds for a scenario run on this machine
        // (`verbatim_e2e`'s `build_default_source_binaries`), with the same
        // arguments, so its build inside the first timed run is a no-op.
        let mut build = vec!["build"];
        let packages = REWRITE.packages.iter().chain(&SHARED_PACKAGES);
        build.extend(packages.flat_map(|package| ["-p", package]));
        cargo(root, &build)?;
    }
    cargo(
        root,
        &["test", "-p", "verbatim-e2e", "--test", "e2e", "--no-run"],
    )?;
    let logs = root.join(r"target\e2e-runs");
    match fs::remove_dir_all(&logs) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(format!("could not empty {}: {error}", logs.display())),
    }
    let mut scenarios = scenarios.clone();
    if *failing {
        for name in failing_replay(root)? {
            if !scenarios.contains(&name) {
                scenarios.push(name);
            }
        }
        println!("to record: {}", scenarios.join(" "));
    }
    fs::create_dir_all(&logs)
        .map_err(|error| format!("could not create {}: {error}", logs.display()))?;
    let artifacts = verbatim_e2e::artifacts::artifacts_root();
    let _agent = remote
        .is_none()
        .then(|| Agent::start(root, &logs, PORT))
        .transpose()?;
    let mut all_passed = true;
    let mut not_kept = Vec::new();
    for run in 1..=runs {
        for scenario in &scenarios {
            let log = logs.join(format!("{scenario}-{run}.log"));
            let started = Instant::now();
            let passed = run_one(root, scenario, &log, remote, keep.is_some())?;
            let seconds = started.elapsed().as_secs();
            all_passed &= passed;
            // Every run's artifacts are kept, its timeline with them, so a
            // passing run's time can be explained as a failing one's.
            let written = verbatim_e2e::artifacts::scenario_dir(&artifacts, scenario);
            let result = verbatim_e2e::artifacts::read_result(&written);
            let kept = logs.join(format!("{scenario}-{run}"));
            keep_artifacts(&written, &kept)?;
            println!(
                "run {run} {scenario}: {} in {seconds} s ({}, artifacts in {})",
                outcome(passed, result.as_ref(), &log),
                log.display(),
                kept.display()
            );
            if let Some(kept_as) = keep {
                // A run with no snapshot has nothing to hold its speech to.
                let held = passed && result == Some(RunResult::Pass);
                if !held || !keep_recording(root, scenario, &kept, kept_as)? {
                    not_kept.push(scenario.as_str());
                }
            }
        }
    }
    if keep.is_some() {
        println!(
            "recordings kept: {} of {}",
            scenarios.len().saturating_sub(not_kept.len()),
            scenarios.len()
        );
    }
    if !not_kept.is_empty() {
        println!("not kept: {}", not_kept.join(" "));
    }
    Ok(all_passed && not_kept.is_empty())
}

/// Each scenario whose recording fails its replay by this build, by name. What
/// the replays said is on standard error.
fn failing_replay(root: &Path) -> Result<Vec<String>, String> {
    let command = xtask::replay::command("verbatim-scenario-replay", &["--failing".to_owned()]);
    let output = Command::new(env!("CARGO"))
        .args(&command)
        .current_dir(root)
        .stderr(Stdio::inherit())
        .output()
        .map_err(|error| format!("could not run cargo {}: {error}", command.join(" ")))?;
    if !output.status.success() {
        return Err(format!(
            "cargo {} failed ({})",
            command.join(" "),
            output.status
        ));
    }
    let names = String::from_utf8_lossy(&output.stdout);
    Ok(names.lines().map(|name| name.trim().to_owned()).collect())
}

/// Has `verbatim-scenario-replay` keep the one recording among a run's
/// artifacts, `kept`, where `kept_as` says; whether it was kept.
fn keep_recording(
    root: &Path,
    scenario: &str,
    kept: &Path,
    kept_as: &Kept,
) -> Result<bool, String> {
    let folders = recordings(kept)?;
    let [folder] = folders.as_slice() else {
        println!(
            "NOT KEPT: the recording of {scenario}: the run made {} recordings, and one is kept",
            folders.len()
        );
        return Ok(false);
    };
    let folder = folder.display().to_string();
    let mut args = vec!["--keep", scenario, &folder];
    if let Kept::Into(into) = kept_as {
        args.extend(["--into", into]);
    }
    let mut command = vec![
        "run",
        "--quiet",
        "--package",
        "verbatim-scenario-replay",
        "--",
    ];
    command.extend(args);
    let status = Command::new(env!("CARGO"))
        .args(&command)
        .current_dir(root)
        .status()
        .map_err(|error| format!("could not run cargo {}: {error}", command.join(" ")))?;
    Ok(status.success())
}

/// The folders in `artifacts` that hold a sealed recording.
fn recordings(artifacts: &Path) -> Result<Vec<PathBuf>, String> {
    let entries = match fs::read_dir(artifacts) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("{}: {error}", artifacts.display())),
    };
    let mut folders = Vec::new();
    for entry in entries {
        let path = entry
            .map_err(|error| format!("{}: {error}", artifacts.display()))?
            .path();
        if path.join("recording.sqlite").is_file() {
            folders.push(path);
        }
    }
    Ok(folders)
}

/// What a batch line says of a run: its summary's result, with a failure's
/// first error line; a run that wrote no summary, as one that failed to
/// start, by its test process's status and the first line of the panic in
/// its `log`. A run whose test process failed is never said to pass.
fn outcome(passed: bool, result: Option<&RunResult>, log: &Path) -> String {
    match (passed, result) {
        (true, Some(result @ (RunResult::Pass | RunResult::NoSnapshot))) => {
            result.word().to_owned()
        }
        (_, Some(RunResult::Fail { first_error, .. })) => format!("fail: {first_error}"),
        (true, None) => "pass, with no summary".to_owned(),
        (false, _) => match fs::read_to_string(log) {
            Ok(text) => format!("fail: {}", first_panic_line(&text)),
            Err(error) => format!("fail: its log could not be read: {error}"),
        },
    }
}

/// The first line of the first panic's message in a test's output.
fn first_panic_line(output: &str) -> &str {
    let mut lines = output.lines();
    lines
        .by_ref()
        .find(|line| line.contains("panicked at"))
        .and_then(|_| lines.find(|line| !line.trim().is_empty()))
        .map_or("(no panic message in the log)", str::trim)
}

/// Moves a run's artifacts folder, `written`, to `kept`. A run that failed
/// before writing any artifacts leaves no folder, and nothing is moved.
fn keep_artifacts(written: &Path, kept: &Path) -> Result<(), String> {
    match fs::rename(written, kept) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!(
            "could not move {} to {}: {error}",
            written.display(),
            kept.display()
        )),
    }
}

/// Runs `cargo` with `args` in `root`, failing unless it succeeds.
fn cargo(root: &Path, args: &[&str]) -> Result<(), String> {
    let status = Command::new(env!("CARGO"))
        .args(args)
        .current_dir(root)
        .status()
        .map_err(|error| format!("could not run cargo {}: {error}", args.join(" ")))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("cargo {} failed ({status})", args.join(" ")))
    }
}

/// Runs `scenario` once, its output in `log`, against the agent `remote`
/// names or this machine's, at [`KEPT_LEVEL`] where it is to be kept; true
/// when it passed.
fn run_one(
    root: &Path,
    scenario: &str,
    log: &Path,
    remote: Option<&Remote>,
    kept: bool,
) -> Result<bool, String> {
    let file = fs::File::create(log)
        .map_err(|error| format!("could not create {}: {error}", log.display()))?;
    let errors = file
        .try_clone()
        .map_err(|error| format!("could not open {}: {error}", log.display()))?;
    let mut command = Command::new(env!("CARGO"));
    command.env(
        "VERBATIM_E2E_ENDPOINT",
        remote.map_or(ENDPOINT, |(endpoint, _)| endpoint.as_str()),
    );
    if kept {
        command.env(verbatim_e2e::run_recording::RECORD_ENV, KEPT_LEVEL);
    }
    if let Some((_, folder)) = remote {
        let exe = Path::new(folder).join("verbatim.exe");
        command
            .env("VERBATIM_E2E_REMOTE", "1")
            .env("VERBATIM_E2E_VERBATIM_EXE", exe);
    }
    let status = command
        .args([
            "test",
            "-q",
            "-p",
            "verbatim-e2e",
            "--test",
            "e2e",
            "--",
            "--ignored",
            "--exact",
            scenario,
            "--test-threads=1",
        ])
        .current_dir(root)
        .stdout(Stdio::from(file))
        .stderr(Stdio::from(errors))
        .status()
        .map_err(|error| format!("could not run {scenario}: {error}"))?;
    Ok(status.success())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{
        Asked, KEPT_LEVEL, Kept, RunResult, keep_artifacts, kept_at, known, outcome, parse,
        recordings,
    };

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|&value| value.to_owned()).collect()
    }

    /// What a run of `scenarios` asks, `runs` times, on this machine.
    fn asked(scenarios: &[&str], runs: u32) -> Asked {
        Asked {
            scenarios: args(scenarios),
            runs,
            remote: None,
            keep: None,
            failing: false,
        }
    }

    #[test]
    fn scenarios_and_runs_are_read_in_any_order() {
        assert_eq!(
            parse(&args(&["a", "--runs", "3", "b"])),
            Ok(asked(&["a", "b"], 3))
        );
    }

    /// A name that is no scenario's, which could be a path to a folder to move,
    /// is refused.
    #[test]
    fn a_name_that_is_no_scenarios_is_refused() {
        let named = asked(&["review_word"], 1);
        assert_eq!(known(named), Ok(asked(&["review_word"], 1)));
        let path = asked(&["review_word", r"..\..\crates"], 1);
        assert_eq!(
            known(path),
            Err(r"no scenario is named ..\..\crates".to_owned())
        );
    }

    /// Each local-only scenario runs once, one that is named too included, and
    /// one with no snapshot only by its name.
    #[test]
    fn local_only_adds_each_scenario_with_a_snapshot_once() {
        let local: Vec<_> = verbatim_e2e::registry::every()
            .filter(|def| def.local_only.is_some())
            .collect();
        let has_snapshot = |def: &verbatim_e2e::registry::ScenarioDef| {
            def.found.snapshot().expect("reads").is_some()
        };
        let named = local
            .iter()
            .rfind(|def| has_snapshot(def))
            .expect("one with a snapshot")
            .name;
        for line in [[named, "--local-only"], ["--local-only", named]] {
            let asked = parse(&args(&line)).expect("parses");
            for def in &local {
                let times = asked.scenarios.iter().filter(|name| *name == def.name);
                assert_eq!(
                    times.count(),
                    usize::from(has_snapshot(def)),
                    "{}",
                    def.name
                );
            }
        }
    }

    /// A recording is kept of each scenario's one run on this machine, at the
    /// level the replay is held to, beside the scenario or, of one, where
    /// `--into` says; with `--failing-replay`, of those that fail their replay
    /// too.
    #[test]
    fn a_recording_is_kept_of_each_scenarios_one_run_here() {
        let keep = |into: Option<&str>| Asked {
            keep: Some(into.map_or(Kept::Beside, |into| Kept::Into(into.to_owned()))),
            ..asked(&["a"], 1)
        };
        assert_eq!(parse(&args(&["a", "--keep-recording"])), Ok(keep(None)));
        assert_eq!(
            parse(&args(&["--keep-recording", "a", "--into", "f"])),
            Ok(keep(Some("f")))
        );
        assert_eq!(
            parse(&args(&["a", "--keep-recording", "--runs", "1"])),
            Ok(keep(None))
        );
        assert_eq!(
            parse(&args(&["a", "b", "--keep-recording"])),
            Ok(Asked {
                keep: Some(Kept::Beside),
                ..asked(&["a", "b"], 1)
            })
        );
        for named in [&[][..], &["a"]] {
            let line = [named, &["--keep-recording", "--failing-replay"]].concat();
            assert_eq!(
                parse(&args(&line)),
                Ok(Asked {
                    keep: Some(Kept::Beside),
                    failing: true,
                    ..asked(named, 1)
                })
            );
        }
        for refused in [
            &["a", "b", "--keep-recording", "--into", "f"][..],
            &["a", "--keep-recording", "--failing-replay", "--into", "f"],
            &["a", "--failing-replay"],
            &["--keep-recording"],
            &["a", "--keep-recording", "--runs", "2"],
            &["a", "--keep-recording", "--local-only"],
            &[
                "a",
                "--keep-recording",
                "--endpoint",
                "h:1",
                "--verbatim-dir",
                "v",
            ],
            &["a", "--into", "f"],
        ] {
            assert!(parse(&args(refused)).is_err(), "{refused:?}");
        }
        assert!(kept_at(keep(None), Some("video")).is_err());
        assert_eq!(kept_at(keep(None), Some(KEPT_LEVEL)), Ok(keep(None)));
        assert_eq!(kept_at(keep(None), None), Ok(keep(None)));
        // A traced run's scenario has no recording to keep.
        assert_eq!(
            parse(&args(&["trace_dump", "--keep-recording"])),
            Err("--keep-recording keeps a recorded run, and trace_dump's check dump runs Verbatim traced".to_owned())
        );
        assert_eq!(
            kept_at(asked(&["a"], 1), Some("video")),
            Ok(asked(&["a"], 1))
        );
    }

    /// The recordings of a run are the folders among its artifacts that hold
    /// a sealed one.
    #[test]
    fn a_runs_recordings_are_its_sealed_folders() {
        let root = verbatim_test_temp::TempFolder::new("xtask-recordings");
        assert_eq!(recordings(&root.join("none")), Ok(Vec::new()));
        fs::create_dir_all(root.join("recording")).unwrap();
        fs::create_dir_all(root.join("unsealed")).unwrap();
        fs::write(root.join("recording").join("recording.sqlite"), "").unwrap();
        fs::write(root.join("summary.txt"), "").unwrap();
        assert_eq!(recordings(&root), Ok(vec![root.join("recording")]));
    }

    #[test]
    fn an_endpoint_needs_its_folder() {
        assert_eq!(
            parse(&args(&[
                "a",
                "--endpoint",
                "10.0.0.2:44001",
                "--verbatim-dir",
                r"C:\Verbatim"
            ])),
            Ok(Asked {
                remote: Some(("10.0.0.2:44001".to_owned(), r"C:\Verbatim".to_owned())),
                ..asked(&["a"], 1)
            })
        );
        assert!(parse(&args(&["a", "--endpoint", "10.0.0.2:44001"])).is_err());
        assert!(parse(&args(&["a", "--verbatim-dir", r"C:\Verbatim"])).is_err());
    }

    #[test]
    fn no_scenario_or_a_zero_count_is_refused() {
        assert!(parse(&args(&["--runs", "2"])).is_err());
        let local = parse(&args(&["--local-only"])).unwrap().scenarios;
        assert!(local.iter().any(|name| name == "notepad_keys"), "{local:?}");
        assert!(
            !local.iter().any(|name| name == "verbatim_menu_exit"),
            "{local:?}"
        );
        assert!(parse(&args(&["a", "--runs", "0"])).is_err());
    }

    #[test]
    fn a_batch_line_gives_the_result_and_a_failures_first_line() {
        let folder = verbatim_test_temp::TempFolder::new("local-e2e-log");
        let log = &folder.join("run.log");
        assert_eq!(
            outcome(true, Some(&RunResult::NoSnapshot), log),
            "no snapshot"
        );
        assert_eq!(outcome(true, Some(&RunResult::Pass), log), "pass");
        let failed = RunResult::failed("step 1: until caret 3");
        assert_eq!(
            outcome(false, Some(&failed), log),
            "fail: step 1: until caret 3"
        );
        // A failed test process is never a pass, whatever its summary says.
        let failed = || outcome(false, Some(&RunResult::Pass), log);
        assert!(failed().starts_with("fail: its log could not be read: "));
        folder.write(
            "run.log",
            "ok\nthread 'x' panicked at a.rs:1:2:\n\nscenario \"a\": starting the run failed\nmore",
        );
        assert_eq!(failed(), "fail: scenario \"a\": starting the run failed");
    }

    #[test]
    fn a_failed_runs_artifacts_move_out_of_the_next_runs_way() {
        let root = verbatim_test_temp::TempFolder::new("xtask-keep-artifacts");
        let written = root.join("scenario");
        let kept = root.join("scenario-2");
        fs::create_dir_all(&written).unwrap();
        fs::write(written.join("summary.txt"), "result: fail").unwrap();

        keep_artifacts(&written, &kept).unwrap();

        assert!(!written.exists());
        assert_eq!(
            fs::read_to_string(kept.join("summary.txt")).unwrap(),
            "result: fail"
        );
        // A failed run that wrote no folder leaves nothing to move.
        keep_artifacts(&written, &root.join("scenario-3")).unwrap();
        assert!(!root.join("scenario-3").exists());
    }
}
