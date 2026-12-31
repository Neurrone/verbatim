//! What `cargo xtask ci` runs: the repository checks, then cargo's steps, each
//! with a log of its own.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};
use std::{env, str};

use serde_json::Value;

use crate::parts::{self, Part};
use crate::reach::Workspace;
use crate::{
    cached_reads, copies, coverage, docs, failures, file_length, markers, not_run, ownership,
    reach, replay, sealing,
    shared_state::{self, Stale},
    test_features, tiers, uia_facts_trigger, waits, workspace_root,
};

/// The tools `ci` lints and tests on a host other than Windows beside the
/// crates of the two tiers, so that the unit tests of the documentation check
/// and the scans, and the scenario files' checks and replay, run there too.
const LINUX_TOOLS: [&str; 4] = [
    "verbatim-matrix-scan",
    "verbatim-scenario",
    "verbatim-scenario-replay",
    "xtask",
];

/// Cargo's arguments that run the real-API matrix's scan, a program of its own
/// since it reads the readers' tables, so that a change to a reader does not
/// build xtask again before its commands start. It names no package, as
/// [`parts::replay_step`] does, so that the tests use what it builds.
pub(crate) const MATRIX_SCAN: [&str; 4] = ["run", "--quiet", "--bin", "verbatim-matrix-scan"];

/// The crates `ci` lints and tests on a host other than Windows, each
/// passed to cargo as `-p`: those of the vocabulary and logic tiers
/// ([`coverage::gate_crates`]) and [`LINUX_TOOLS`]. Every crate here
/// must build on Linux, which GitHub's `ci-linux` job proves.
pub(super) fn linux_crates() -> Vec<&'static str> {
    let mut crates = coverage::gate_crates();
    crates.extend(LINUX_TOOLS);
    crates
}

/// `cargo xtask ci [<part>]`, with every part ([`Part`]) for none: every step
/// runs, whichever fails, so one run reports every failure; the run fails at
/// the end, naming each failed step.
pub(super) fn ci(arguments: &[String]) -> ExitCode {
    let parts = match parts::named(arguments) {
        Ok(parts) => parts,
        Err(error) => {
            eprintln!("xtask ci: {error}");
            return ExitCode::FAILURE;
        }
    };
    let root = workspace_root();
    let metadata = tiers::metadata(root);
    ci_after_metadata(root, metadata.as_ref(), &parts)
}

/// `ci`'s `parts` on the workspace at `root` with its `cargo metadata` already
/// read, which `check` hands it, with every part, when a change reaches
/// everything.
pub(super) fn ci_after_metadata(
    root: &std::path::Path,
    metadata: Result<&Value, &String>,
    parts: &[Part],
) -> ExitCode {
    if let Err(error) = not_run::start() {
        eprintln!("xtask ci: the list of the tests that did not run: {error}");
        return ExitCode::FAILURE;
    }
    let mut failed = if parts.contains(&Part::Lints) {
        repository_checks("ci", root, metadata)
    } else {
        Vec::new()
    };

    // No step names a target: everything builds for the host's own
    // architecture, x64 on an x64 machine and ARM64 on an ARM64 one, into
    // `target/debug`, the same output the end-to-end suite and plain
    // `cargo test` use.
    let steps: Vec<Step> = if cfg!(windows) {
        let workspace = metadata.map_err(Clone::clone);
        let workspace = workspace.and_then(reach::Workspace::from_metadata);
        if let Err(error) = &workspace {
            eprintln!("xtask ci: the workspace's metadata does not read: {error}");
            failed.push("the workspace's metadata");
        }
        let workspace = workspace.unwrap_or_default();
        parts
            .iter()
            .flat_map(|part| part.steps(&workspace))
            .collect()
    } else {
        other_host_steps()
    };
    let logs = logs_folder(root);
    failed.extend(run_steps("ci", &logs, &steps, cargo));
    // On another host the unit tests run instrumented, as the coverage
    // gate (`xtask/src/coverage.rs`).
    #[cfg(not(windows))]
    {
        println!("xtask ci: unit tests and the coverage gate");
        if let Err(error) = coverage::gate() {
            eprintln!("xtask ci: step failed: unit tests and the coverage gate: {error}");
            failed.push("unit tests and the coverage gate");
        }
    }

    let not_run = not_run::finish("ci");
    if failed.is_empty() {
        println!("xtask ci: all steps passed{not_run}");
        ExitCode::SUCCESS
    } else {
        eprintln!("xtask ci: failed steps: {}{not_run}", failed.join(", "));
        ExitCode::FAILURE
    }
}

/// One of the repository checks: its name and what it found, `Ok` holding
/// what a passed check reports, empty for most, and `Err` the findings.
pub(super) type Finding = (&'static str, Result<String, String>);

/// A repository check's finding, with how long the check took.
type Timed = (Finding, Duration);

/// Runs [`MATRIX_SCAN`] over the workspace at `root`; its findings, or why it does
/// not build, are the error.
fn matrix_scan(root: &Path) -> Result<(), String> {
    let scan = Command::new(env!("CARGO"))
        .args(MATRIX_SCAN)
        .current_dir(root)
        .output()
        .map_err(|error| format!("could not run cargo {}: {error}", MATRIX_SCAN.join(" ")))?;
    if scan.status.success() {
        return Ok(());
    }
    let findings = String::from_utf8_lossy(&scan.stderr);
    match findings.trim_end() {
        "" => Err(format!("the scan ended with {}", scan.status)),
        findings => Err(findings.to_owned()),
    }
}

/// The repository checks, which read the sources and documents and build
/// nothing but the matrix's scan, each on a thread of its own, for `command_name` (`ci`,
/// `check` or `selfcheck`) on the workspace at `root` with its `cargo metadata`: the
/// crate tiers, then the determinism rule over the crates they cover, on
/// one thread, since the rule needs them, and every other scan on its own.
/// Each check prints one line, its name, passed or failed and its time, in
/// a fixed order once all have ended, so the output does not depend on
/// which ended first; a failed one also prints its findings
/// ([`printed_findings`]) and the path of its log under `target/logs`, which
/// holds them too. Returns the name of each check that failed.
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
        one("UI Automation cached reads", cached_reads::check),
        one("pure owners' names", ownership::check),
        Box::new(move || {
            vec![timed("shared state against its baseline", || {
                let stale = if on_github() {
                    Stale::Refused
                } else {
                    Stale::WrittenAndFailed
                };
                shared_state::check(root, stale)
            })]
        }),
        one("sealed records", sealing::check),
        one("the length of Rust files", file_length::check),
        one("the real-API matrix's test modules", matrix_scan),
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
                match written {
                    Ok(()) => print_failure(&printed_findings(&error, on_github()), &log, &whole),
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

/// The lines of a failed repository check's `findings` to print above its
/// log's path: every one but the blank, or none `on_github`, where
/// [`print_failure`] prints the whole log, which is the findings.
fn printed_findings(findings: &str, on_github: bool) -> Vec<String> {
    if on_github {
        return Vec::new();
    }
    let lines = findings.lines().filter(|line| !line.trim().is_empty());
    lines.map(str::to_owned).collect()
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
/// log's path. A step of unit tests also prints its [`SLOWEST`] slowest
/// ([`failures::slowest_tests`]), and the scenarios' replay, passed, how long
/// each took and how many await a recording. Returns the name of each step that failed.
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
        let whole = std::fs::read(&log).map_or_else(
            |read| format!("its log could not be read: {read}"),
            |bytes| String::from_utf8_lossy(&bytes).into_owned(),
        );
        let slowest = failures::slowest_tests(&whole, SLOWEST);
        match result {
            Ok(()) => {
                println!("passed ({took:.1} s)");
                print_slowest(&slowest);
                for line in replay_told(&log) {
                    println!("  {line}");
                }
            }
            Err(error) => {
                println!("failed ({took:.1} s): {error}");
                print_slowest(&slowest);
                print_failure(&failures::summary(&whole), &log, &whole);
                failed.push(*name);
            }
        }
    }
    failed
}

/// How many of a unit test step's slowest tests are printed.
const SLOWEST: usize = 5;

/// Prints a unit test step's `slowest` tests; nothing for another step's none.
fn print_slowest(slowest: &[String]) {
    if !slowest.is_empty() {
        println!("  slowest tests:");
    }
    for test in slowest {
        println!("    {test}");
    }
}

/// The lines of a passed step's `log` that say how long the replay of a scenario's
/// recording took, and may take, and how many were replayed: only the scenarios'
/// replay writes any.
fn replay_told(log: &Path) -> Vec<String> {
    let whole = std::fs::read_to_string(log).unwrap_or_default();
    let lines = whole.lines();
    lines
        .filter(|line| {
            line.starts_with("replay time: ") || line.starts_with("Recordings replayed: ")
        })
        .map(str::to_owned)
        .collect()
}

/// Cargo with `cargo_args`, whose tests list themselves where they do not run.
fn command(cargo_args: &[String]) -> Command {
    let mut command = Command::new(env!("CARGO"));
    command.args(cargo_args).envs([not_run::variable()]);
    command
}

/// Runs cargo with `cargo_args`, its output and errors both written to
/// `log`, failing when it cannot start or exits with failure. Each program that
/// a `cargo build` names with `--bin` is then started once ([`first_start`]).
pub(super) fn cargo(cargo_args: &[String], log: &Path) -> Result<(), String> {
    let file =
        File::create(log).map_err(|error| format!("could not write {}: {error}", log.display()))?;
    let errors = file
        .try_clone()
        .map_err(|error| format!("could not share {}: {error}", log.display()))?;
    let status = command(cargo_args)
        .stdout(file)
        .stderr(errors)
        .status()
        .map_err(|error| format!("could not run cargo: {error}"))?;
    if !status.success() {
        return Err(status.to_string());
    }
    #[cfg(windows)]
    {
        let target =
            xtask::target_dir(workspace_root(), env::var_os("CARGO_TARGET_DIR").as_deref());
        let lines = first_starts(cargo_args, &target)?;
        File::options()
            .append(true)
            .open(log)
            .and_then(|mut file| std::io::Write::write_all(&mut file, lines.as_bytes()))
            .map_err(|error| format!("could not write {}: {error}", log.display()))?;
    }
    Ok(())
}

/// Starts once each program that `cargo_args` built into the folder `target`
/// ([`built`], [`first_start`]): a line for each, of how long it took.
#[cfg(windows)]
pub(super) fn first_starts(cargo_args: &[String], target: &Path) -> Result<String, String> {
    built(cargo_args)
        .map(|program| {
            let took = first_start(&target.join("debug").join(format!("{program}.exe")))?;
            Ok(format!(
                "first start of {program}: {} ms\n",
                took.as_millis()
            ))
        })
        .collect()
}

/// The programs that `cargo_args` builds by name; none for another command.
#[cfg(windows)]
fn built(cargo_args: &[String]) -> impl Iterator<Item = &String> {
    let named = cargo_args.windows(2).filter(|pair| pair[0] == "--bin");
    let builds = cargo_args.first().is_some_and(|command| command == "build");
    named.map(|pair| &pair[1]).filter(move |_| builds)
}

/// Starts `program` and ends it before any of its code runs. Windows holds the
/// first start of a new program file inside `CreateProcess`, a second or more on a
/// busy machine, and a test of Verbatim's processes would spend its few seconds on
/// it (Claude, 2026-12-28; `docs/flaky-tests.md`). Gives how long the start took.
#[cfg(windows)]
fn first_start(program: &Path) -> Result<Duration, String> {
    use std::os::windows::process::CommandExt as _;

    /// Windows' `CREATE_SUSPENDED`.
    const CREATE_SUSPENDED: u32 = 4;
    let failed = |error: std::io::Error| format!("could not start {}: {error}", program.display());
    let mut command = Command::new(program);
    let begins = Instant::now();
    let mut started = command
        .creation_flags(CREATE_SUSPENDED)
        .spawn()
        .map_err(failed)?;
    let took = begins.elapsed();
    started.kill().map_err(failed)?;
    started.wait().map_err(failed)?;
    Ok(took)
}

/// One cargo invocation of `ci`: the step's name and cargo's arguments.
pub(super) type Step = (&'static str, Vec<String>);

/// Turns a list of string literals into cargo's arguments.
pub(super) fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|arg| (*arg).to_owned()).collect()
}

/// The tests that run one at a time, before the rest, as a cargo-nextest filter: those
/// that `.config/nextest.toml` keeps in the group `alone`, which says why each is there.
pub(super) const SERIAL_TESTS: &str = "group(alone)";

/// Whether one of `packages` may have a test among [`SERIAL_TESTS`]: a package that
/// nextest's settings name. One named there for something else costs an empty run.
#[cfg(windows)]
pub(super) fn has_serial_tests(packages: &BTreeSet<String>) -> bool {
    include_str!("../../.config/nextest.toml")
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

/// `ci`'s cargo steps on Windows that check the sources: the workspace-hack
/// checks, rustfmt, and clippy. The workspace-hack crate must match what
/// cargo-hakari would generate, and every package must depend on it, or
/// commands that select different packages build dependencies apart again.
pub(super) fn lint_steps(workspace: &Workspace) -> Vec<Step> {
    let mut steps = vec![
        ("workspace-hack", args(&["hakari", "generate", "--diff"])),
        (
            "workspace-hack dependencies",
            args(&["hakari", "manage-deps", "--dry-run"]),
        ),
    ];
    steps.extend(rustfmt_and_clippy());
    steps.push(without_the_test_features(&workspace.products()));
    steps
}

/// rustfmt and Clippy over the workspace, which `check` runs as well.
pub(super) fn rustfmt_and_clippy() -> [Step; 2] {
    [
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
    ]
}

/// Cargo's arguments selecting `packages` and, beside them, the crate that
/// has them built as the whole workspace's build does.
pub(super) fn selection(packages: &BTreeSet<String>) -> Vec<String> {
    packages
        .iter()
        .map(String::as_str)
        .chain([test_features::PACKAGE])
        .flat_map(|package| ["-p".to_owned(), package.to_owned()])
        .collect()
}

/// The unit tests of the packages `selection` names on Windows, for a part of
/// `ci` and a coverage run: `programs`, the build of those the tests run
/// ([`programs_step`]),
/// then the tests under cargo-nextest: [`SERIAL_TESTS`] one at a time, and
/// after them the rest, many at once. In this order because each Verbatim the
/// rest start gives Windows' compositor (`dwm.exe`) about 0.3 seconds of work,
/// and on this project's virtual machine it is still at that work up to
/// 14 seconds after them, or longer after several runs: until it is done the
/// window in front answers no message, and a listener's focus registration
/// waits for that window (Claude, 2026-12-24). `command` is `nextest run`
/// with its options.
pub(super) fn unit_test_steps(
    selection: &[String],
    programs: Option<Step>,
    command: &[&str],
) -> Vec<Step> {
    let mut steps = Vec::from_iter(programs);
    steps.extend([
        nextest_step(
            "unit tests that run one at a time",
            command,
            selection,
            SERIAL_TESTS,
            true,
        ),
        nextest_step("unit tests", command, selection, &unit_test_filter(), false),
    ]);
    steps
}

/// `ci`'s cargo steps on any other host: clippy (warnings denied, all
/// targets) for [`linux_crates`] alone, and the scenarios' replay with
/// `--checks`, which one host's run is enough for; the unit
/// tests of those crates run after them, as the coverage gate. rustfmt and the workspace-hack checks read source
/// and metadata the same way on every host, and the Windows jobs run every
/// crate's doctests, so the Windows jobs' run of them suffices.
fn other_host_steps() -> Vec<Step> {
    let packages: Vec<String> = linux_crates()
        .into_iter()
        .flat_map(|name| ["-p".to_owned(), name.to_owned()])
        .collect();
    let mut clippy = args(&["clippy", "--all-targets"]);
    clippy.extend(packages);
    clippy.extend(args(&["--", "-D", "warnings"]));
    vec![
        ("clippy", clippy),
        without_the_test_features(&BTreeSet::from(["verbatim-core".to_owned()])),
        (
            "scenario replay",
            replay::command("verbatim-scenario-replay", &args(&["--checks"])),
        ),
    ]
}

/// Clippy of `packages`' libraries and programs as the product builds them: any other
/// command over the workspace turns the test features on for them, through the tools and
/// the tests' own dependencies, so it passes product code that asks for what only a
/// test may have, such as `recorder::unrecorded`. In an invocation of its own, with no
/// test target, no other package's features join them and no `cfg(test)` code compiles.
pub(super) fn without_the_test_features(packages: &BTreeSet<String>) -> Step {
    let mut cargo_args = args(&["clippy"]);
    for package in packages {
        cargo_args.extend(["-p".to_owned(), package.clone()]);
    }
    cargo_args.extend(args(&["--lib", "--bins", "--", "-D", "warnings"]));
    ("clippy without the test features", cargo_args)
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
            ("unit tests", args(&["clippy"])),
            ("unit tests", args(&["nextest"])),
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
        assert_eq!(failed, ["rustfmt", "unit tests"]);
        for (file, text) in [
            ("rustfmt.log", "fmt"),
            ("unit-tests-1.log", "clippy"),
            ("unit-tests-2.log", "nextest"),
        ] {
            assert_eq!(
                std::fs::read_to_string(temp.path().join(file)).expect("the step's log"),
                text
            );
        }
    }

    /// A failed check prints every finding, and on GitHub none, since its
    /// whole log follows.
    #[test]
    fn every_finding_of_a_failed_check_is_printed_once() {
        let findings = "broken:\n  a.rs:1: one\n\n  b.rs:2: two\n";
        assert_eq!(
            printed_findings(findings, false),
            ["broken:", "  a.rs:1: one", "  b.rs:2: two"]
        );
        assert_eq!(printed_findings(findings, true), Vec::<String>::new());
    }

    /// Of a passed step's log, only how long each replay took and how many there
    /// were are shown.
    #[test]
    fn a_passed_replays_times_and_total_are_shown() {
        let temp = verbatim_test_temp::TempFolder::new("xtask-replay-times");
        let log = temp.path().join("scenario-replay.log");
        let time = "replay time: menu: 900 ms of 30000 ms";
        let total = "Recordings replayed: 1. Alike: 1. Not: 0. Scenarios awaiting a recording: 0.";
        std::fs::write(&log, format!("menu: same speech\n{time}\n{total}\n"))
            .expect("write the log");
        assert_eq!(replay_told(&log), [time, total]);
        assert_eq!(replay_told(&temp.path().join("none")), Vec::<String>::new());
    }

    /// Of cargo's commands, only a build's named programs are started once, none
    /// of whose code runs, and one that is not there fails the step.
    #[cfg(windows)]
    #[test]
    fn the_programs_a_build_names_are_started_once() {
        let names = |list: &[&str]| built(&args(list)).cloned().collect::<Vec<_>>();
        let build = ["build", "-p", "a", "--bin", "one", "--bin", "two"];
        assert_eq!(names(&build), ["one", "two"]);
        assert_eq!(names(&["run", "--quiet", "--bin", "one"]), [""; 0]);

        let temp = verbatim_test_temp::TempFolder::new("xtask-first-start");
        assert!(first_starts(&args(&build), temp.path()).is_err());
        let own = env::current_exe().expect("this test's program");
        assert!(first_start(&own).is_ok());
    }

    /// A log's name is its step's, lower case, with one `-` for each run of
    /// other characters, numbered when the name repeats.
    #[test]
    fn a_logs_name_is_its_steps() {
        assert_eq!(
            log_name("uia-facts' copies of the main workspace's settings", 1, 1),
            "uia-facts-copies-of-the-main-workspace-s-settings.log"
        );
        assert_eq!(log_name("unit tests", 3, 8), "unit-tests-3.log");
    }

    /// Without it, a run would end as if every test had run.
    #[test]
    fn a_steps_tests_are_told_where_to_say_they_did_not_run() {
        let (name, list) = not_run::variable();
        let command = command(&[]);
        let given: Vec<_> = command.get_envs().collect();
        assert_eq!(given, [(name.as_ref(), Some(list.as_os_str()))]);
    }

    /// Both hosts lint Core with `sim` off, which no other step builds.
    #[test]
    fn both_hosts_lint_core_without_the_test_features() {
        for steps in [lint_steps(&Workspace::default()), other_host_steps()] {
            let names: Vec<&str> = steps.iter().map(|(name, _)| *name).collect();
            assert!(
                names.contains(&"clippy without the test features"),
                "{names:?}"
            );
        }
    }

    /// GitHub's Linux job replays every scenario's recording, with no name
    /// given, with the checks of the saved states; Windows replays them
    /// plainly (`xtask/src/parts.rs`).
    #[test]
    fn the_other_host_replays_every_recording_with_the_checks() {
        let steps = other_host_steps();
        let replay = steps.iter().find(|(name, _)| *name == "scenario replay");
        assert_eq!(
            replay.map(|(_, command)| command.join(" ")).as_deref(),
            Some("run --quiet --package verbatim-scenario-replay -- --checks")
        );
    }
}
