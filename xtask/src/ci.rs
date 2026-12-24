//! What `cargo xtask ci` runs: the repository checks, then cargo's steps, each
//! with a log of its own.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};
use std::{env, str};

use serde_json::Value;

#[cfg(not(windows))]
use crate::coverage;
use crate::{
    copies, docs, failures, file_length, markers, matrix, ownership, passed_trees, reach, replay,
    sealing, shapes, shared_state, test_features, tiers, uia_facts_trigger, waits, workspace_root,
};

/// The crates `ci` lints and tests on a host other than Windows, each
/// passed to cargo as `-p`: the vocabulary tier, the logic crates
/// and xtask itself, so
/// the unit tests of the documentation check and the scans run there too. Every crate here
/// must build on Linux, which GitHub's `ci-linux` job proves.
pub(super) const LINUX_CRATES: &[&str] = &[
    "verbatim-model",
    "verbatim-log",
    "verbatim-protocol",
    "verbatim-windows-calls",
    "verbatim-recording-line",
    "verbatim-names-ids",
    "verbatim-window-classes",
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
    "verbatim-reader-rules-rewrite",
    "verbatim-outpost-logic-rewrite",
    "verbatim-listener-logic-rewrite",
    "verbatim-scenario",
    "verbatim-scenario-replay",
    "xtask",
];

/// `cargo xtask ci`: every step runs, whichever fails, so one run reports
/// every failure; the run fails at the end, naming each failed step.
pub(super) fn ci() -> ExitCode {
    let root = workspace_root();
    let metadata = tiers::metadata(root);
    ci_after_metadata(root, metadata.as_ref())
}

/// `ci` on the workspace at `root` with its `cargo metadata` already read,
/// which `check` hands it when a change reaches everything.
pub(super) fn ci_after_metadata(
    root: &std::path::Path,
    metadata: Result<&Value, &String>,
) -> ExitCode {
    let before = passed_trees::working_tree(root);
    let mut failed = repository_checks("ci", root, metadata);

    // No step names a target: everything builds for the host's own
    // architecture, x64 on an x64 machine and ARM64 on an ARM64 one, into
    // `target/debug`, the same output the end-to-end suite and plain
    // `cargo test` use.
    let steps = if cfg!(windows) {
        // Metadata that does not read has failed the repository checks.
        let workspace = metadata.map_err(Clone::clone);
        let workspace = workspace.and_then(reach::Workspace::from_metadata);
        windows_steps(&workspace.unwrap_or_default().programs_run_by(None))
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
        record_passed("ci", root, before);
        ExitCode::SUCCESS
    } else {
        eprintln!("xtask ci: failed steps: {}", failed.join(", "));
        ExitCode::FAILURE
    }
}

/// Records the working tree `command`, `ci` or `check`, passed on
/// (`passed_trees`), which a push needs, if it is the tree it was, `before`, when the run started.
pub(super) fn record_passed(command: &str, root: &Path, before: Result<String, String>) {
    let after = passed_trees::working_tree(root);
    match (before, after) {
        (Ok(before), Ok(after)) if before == after => match passed_trees::record(root, &after) {
            Ok(file) => println!(
                "xtask {command}: tree {after} recorded as passed in {}",
                file.display()
            ),
            Err(error) => {
                eprintln!("xtask {command}: tree {after} could not be recorded as passed: {error}");
            }
        },
        (Ok(_), Ok(_)) => eprintln!(
            "xtask {command}: the files changed during the run, so no tree is recorded as passed; run it again to push"
        ),
        (Err(error), _) | (_, Err(error)) => {
            eprintln!("xtask {command}: no tree is recorded as passed: {error}");
        }
    }
}

/// One of the repository checks: its name and what it found, `Ok` holding
/// what a passed check reports, empty for most, and `Err` the findings.
pub(super) type Finding = (&'static str, Result<String, String>);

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
pub(super) fn repository_checks(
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
        Box::new(move || {
            vec![timed("the UIA facts workflow's crates", || {
                metadata
                    .map_err(Clone::clone)
                    .and_then(|metadata| uia_facts_trigger::check(root, metadata))
                    .map(|()| String::new())
            })]
        }),
        Box::new(move || {
            vec![timed("the features of verbatim-test-features", || {
                metadata
                    .map_err(Clone::clone)
                    .and_then(test_features::check)
                    .map(|()| String::new())
            })]
        }),
        one("waits in test code", waits::check),
        one("UIA cached reads through shapes", shapes::check),
        one("pure owners' names", ownership::check),
        one("shared state against its baseline", shared_state::check),
        one("sealed records", sealing::check),
        one("the length of Rust files", file_length::check),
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
                    "the crate tiers are broken (see the NVDA provenance and tiers section of CLAUDE.md):\n  {}",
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
pub(super) fn logs_folder(root: &Path) -> PathBuf {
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
/// log's path; the scenarios' replay, passed, also how long each took. Returns the name of each step that failed.
pub(super) fn run_steps(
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
            Ok(()) => {
                println!("passed ({took:.1} s)");
                for line in replay_times(&log) {
                    println!("  {line}");
                }
            }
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

/// The lines of a passed step's `log` that say how long the replay of a scenario's
/// recording took, and may take: only the scenarios' replay writes any.
fn replay_times(log: &Path) -> Vec<String> {
    let whole = std::fs::read_to_string(log).unwrap_or_default();
    let lines = whole.lines();
    lines
        .filter(|line| line.starts_with("replay time: "))
        .map(str::to_owned)
        .collect()
}

/// Runs cargo with `cargo_args`, its output and errors both written to
/// `log`, failing when it cannot start or exits with failure.
pub(super) fn cargo(cargo_args: &[String], log: &Path) -> Result<(), String> {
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
    "verbatim-uia",
    "mockapp",
    "verbatim-reader-rules-rewrite",
    "verbatim-live",
    "verbatim-gui",
];

/// The fault tests, each its package's and cargo's arguments naming them:
/// test targets with `required-features = ["faults"]`, which the ordinary
/// steps skip, and `verbatim-live`'s contained-panic tests, one of which arms
/// the replay's fault point.
#[cfg(windows)]
const FAULT_TESTS: &[(&str, &[&str])] = &[
    ("mockapp", &["--test", "failure_paths"]),
    ("mockapp", &["--test", "time_limits"]),
    ("verbatim-live", &["--lib", "reader::shell::contained"]),
    ("verbatim-gui", &["--test", "terminate"]),
];

/// The fault step's cargo invocations: clippy of each of [`FAULT_CRATES`]
/// with its `faults` feature, one package at a time so no feature reaches
/// a package that did not ask for it, then each of [`FAULT_TESTS`], all
/// into `target/debug`.
#[cfg(windows)]
pub(super) fn fault_steps() -> Vec<Step> {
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
    steps.extend(fault_test_steps());
    steps
}

/// Each of [`FAULT_TESTS`] as a step, the package with its `faults` feature
/// and the test target, for `ci` and a coverage run.
#[cfg(windows)]
pub(super) fn fault_test_steps() -> Vec<Step> {
    FAULT_TESTS
        .iter()
        .map(|(package, tests)| {
            let mut cargo_args = args(&["test", "-p", package, "--features", "faults"]);
            cargo_args.extend(args(tests));
            ("fault tests", cargo_args)
        })
        .collect()
}

/// `cargo xtask faults`: the fault step on its own.
#[cfg(windows)]
pub(super) fn faults() -> ExitCode {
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
pub(super) type Step = (&'static str, Vec<String>);

/// Turns a list of string literals into cargo's arguments.
pub(super) fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|arg| (*arg).to_owned()).collect()
}

/// The tests that run one at a time, after the rest, as a cargo-nextest
/// filter; `.config/nextest.toml` says why each is here.
pub(super) const SERIAL_TESTS: &str = concat!(
    "binary_id(verbatim-synth-host::protocol)",
    " | binary_id(verbatim-audio::mixer)",
    " | binary_id(verbatim-agent) | binary_id(verbatim-ia2)",
    " | binary_id(verbatim-win32)",
    " | binary_id(verbatim-guardian::guardian)",
);

/// Whether one of `packages` has a test among [`SERIAL_TESTS`].
#[cfg(windows)]
pub(super) fn has_serial_tests(packages: &BTreeSet<String>) -> bool {
    SERIAL_TESTS
        .split("binary_id(")
        .skip(1)
        .filter_map(|test| test.split([':', ')']).next())
        .any(|package| packages.contains(package))
}

/// Builds `programs`, those the tested packages' manifests declare that
/// they run (`[package.metadata.verbatim] runs`), before any test starts
/// one, from the packages `selection` names; none for none. Cargo builds a package's programs for its own
/// integration tests alone, so a program with none, as the recording
/// process has, was there only by chance. `selection`
/// has the programs built with the features, and so by the same
/// compilations, as the tests' own build.
pub(super) fn programs_step(selection: &[String], programs: &BTreeSet<String>) -> Option<Step> {
    if programs.is_empty() {
        return None;
    }
    let mut cargo_args = args(&["build"]);
    cargo_args.extend_from_slice(selection);
    for program in programs {
        cargo_args.extend(["--bin".to_owned(), program.clone()]);
    }
    Some(("programs the tests run", cargo_args))
}

/// The filter of the unit tests that run many at once: every test but
/// [`SERIAL_TESTS`].
pub(super) fn unit_test_filter() -> String {
    format!("not ({SERIAL_TESTS})")
}

/// One cargo-nextest run as a step: cargo's arguments `command` (`nextest
/// run` with its options), then the packages' `selection`, one test at a
/// time when `serial`, and `filter` as the filter expression.
pub(super) fn nextest_step(
    name: &'static str,
    command: &[&str],
    selection: &[String],
    filter: &str,
    serial: bool,
) -> Step {
    let mut cargo_args = args(command);
    cargo_args.extend_from_slice(selection);
    if serial {
        cargo_args.extend(args(&["--test-threads", "1"]));
    }
    cargo_args.extend(["-E".to_owned(), filter.to_owned()]);
    (name, cargo_args)
}

/// `ci`'s cargo steps on Windows: the workspace-hack checks, rustfmt, and
/// clippy, the whole workspace's unit tests ([`unit_test_steps`]), the
/// scenarios' plain replay ([`scenario_replay`]), then the doctests, which nextest does not run. The workspace-hack crate must
/// match what cargo-hakari would generate, and every package must depend on
/// it, or commands that select different packages build dependencies apart
/// again.
pub(super) fn windows_steps(programs: &BTreeSet<String>) -> Vec<Step> {
    let mut steps = vec![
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
    ];
    steps.extend(unit_test_steps(programs, &["nextest", "run"]));
    steps.push(scenario_replay(&[]));
    steps.push(("doctests", args(&["test", "--workspace", "--doc"])));
    steps
}

/// The whole workspace's unit tests on Windows, for `ci` and a coverage
/// run: the build of `programs`, those the tests run ([`programs_step`]),
/// then the tests under cargo-nextest, many at once, but for
/// [`SERIAL_TESTS`], which run after them, one at a time. `command` is
/// `nextest run` with its options.
pub(super) fn unit_test_steps(programs: &BTreeSet<String>, command: &[&str]) -> Vec<Step> {
    let workspace = args(&["--workspace"]);
    let mut steps = Vec::from_iter(programs_step(&args(&["--workspace", "--tests"]), programs));
    steps.extend([
        nextest_step(
            "unit tests",
            command,
            &workspace,
            &unit_test_filter(),
            false,
        ),
        nextest_step(
            "unit tests that run one at a time",
            command,
            &workspace,
            SERIAL_TESTS,
            true,
        ),
    ]);
    steps
}

/// `ci`'s cargo steps on any other host: clippy (warnings denied, all
/// targets) for [`LINUX_CRATES`] alone, and the scenarios' replay with
/// `--checks`, which one host's run is enough for; the unit
/// tests of those crates run after them, as the coverage gate. rustfmt and the workspace-hack checks read source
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
    vec![
        ("clippy", clippy),
        without_the_sim_feature(),
        scenario_replay(&["--checks"]),
    ]
}

/// The replay of every scenario's recording, as `cargo xtask scenario replay`
/// with no name and with `options` runs it (`replay::command`), which fails too where a scenario
/// has neither a recording nor a line in `awaiting-recording.txt`.
fn scenario_replay(options: &[&str]) -> Step {
    (
        "scenario replay",
        replay::command("verbatim-scenario-replay", &args(options)),
    )
}

/// Clippy of the rewrite's Core alone, its library only: the workspace's
/// build turns `sim` on for it, through the replay, Core's shell and its own
/// dev-dependency, and the product's does not. In an invocation of its own,
/// with no test target, no other package's features join it and no
/// `cfg(test)` code compiles.
pub(super) fn without_the_sim_feature() -> Step {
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

/// Clippy with the `faults` feature on of those of `packages` that have it
/// ([`FAULT_CRATES`]), in one command with `beside` among its packages;
/// none for none.
#[cfg(windows)]
pub(super) fn fault_clippy_of(packages: &BTreeSet<String>, beside: &str) -> Option<Step> {
    let faulty: Vec<&str> = FAULT_CRATES
        .iter()
        .copied()
        .filter(|package| packages.contains(*package))
        .collect();
    if faulty.is_empty() {
        return None;
    }
    let mut cargo_args = args(&["clippy"]);
    for package in faulty.into_iter().chain([beside]) {
        cargo_args.extend(args(&["-p", package]));
    }
    cargo_args.extend(args(&[
        "--features",
        "faults",
        "--all-targets",
        "--",
        "-D",
        "warnings",
    ]));
    Some(("fault clippy", cargo_args))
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

    /// Of a passed step's log, only how long each replay took is shown.
    #[test]
    fn a_passed_replays_times_are_shown() {
        let temp = verbatim_test_temp::TempFolder::new("xtask-replay-times");
        let log = temp.path().join("scenario-replay.log");
        let time = "replay time: menu: 900 ms of 30000 ms";
        std::fs::write(&log, format!("menu: same speech\n{time}\n")).expect("write the log");
        assert_eq!(replay_times(&log), [time]);
        assert_eq!(
            replay_times(&temp.path().join("none")),
            Vec::<String>::new()
        );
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
        for steps in [windows_steps(&BTreeSet::new()), other_host_steps()] {
            let names: Vec<&str> = steps.iter().map(|(name, _)| *name).collect();
            assert!(
                names.contains(&"clippy without the sim feature"),
                "{names:?}"
            );
        }
    }

    /// Both hosts replay every scenario's recording, with no name given: Windows
    /// plainly, and the other, GitHub's Linux job, with the checks of the saved
    /// states.
    #[test]
    fn both_hosts_replay_every_recording() {
        for (steps, options) in [
            (windows_steps(&BTreeSet::new()), ""),
            (other_host_steps(), " --checks"),
        ] {
            let replays: Vec<_> = steps
                .iter()
                .filter(|(name, _)| *name == "scenario replay")
                .map(|(_, cargo_args)| cargo_args.join(" "))
                .collect();
            assert_eq!(
                replays,
                [format!(
                    "run --quiet --package verbatim-scenario-replay --{options}"
                )]
            );
        }
    }
}
