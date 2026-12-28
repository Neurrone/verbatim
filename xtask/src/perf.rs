//! Performance measurement on this machine, against a locally running
//! agent:
//! `cargo xtask trace scenario` runs one scenario with a CPU trace of a
//! window inside it, read with `verbatim-trace-waits` (each thread's
//! wake-ups, processor time and ready waits; their totals by thread name;
//! and any `--wakers`, `--stacks` and `--samples` reports asked for), the
//! trace then deleted unless `--keep` is given.
//!
//! It takes over the desktop, as every end-to-end run does, and leaves its
//! output under `target\perf`. It does not build Verbatim: build first.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode};
use std::thread;

use crate::agent::{Agent, ENDPOINT, PORT};
use std::time::Duration;
use verbatim_e2e::scenario::REWRITE;

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask sits in the workspace")
        .to_path_buf()
}

/// `target\perf\<label>`, made fresh.
fn output_folder(label: &str) -> Result<PathBuf, String> {
    let folder = workspace().join("target").join("perf").join(label);
    if folder.exists() {
        fs::remove_dir_all(&folder)
            .map_err(|error| format!("could not clear {}: {error}", folder.display()))?;
    }
    fs::create_dir_all(&folder)
        .map_err(|error| format!("could not create {}: {error}", folder.display()))?;
    Ok(folder)
}

/// How a scenario is run: which build is staged, and whether it is heard.
struct RunOptions {
    release: bool,
    audible: bool,
    /// Another build's `verbatim-guardian.exe` to stage instead of this
    /// tree's (`--verbatim-exe`).
    verbatim_exe: Option<PathBuf>,
}

/// The built-in modules' folder, the one thing a run stages that a build may
/// lack: one older than they are is staged without it.
const EXTENSIONS: &str = "extensions";

/// What a run stages that is missing from `folder`: the rewrite's images,
/// then the folders.
fn missing_from(folder: &Path) -> Vec<&'static str> {
    REWRITE
        .staged()
        .chain(["espeak-ng-data", "sounds", EXTENSIONS])
        .filter(|name| !folder.join(name).exists())
        .collect()
}

/// `cargo test` running scenario `name` against the agent, its output in
/// `folder` as `<name>.log`.
fn scenario(name: &str, options: &RunOptions, folder: &Path) -> Result<Child, String> {
    let log = fs::File::create(folder.join(format!("{name}.log")))
        .map_err(|error| format!("could not create the scenario's log: {error}"))?;
    let errors = log
        .try_clone()
        .map_err(|error| format!("could not share the scenario's log: {error}"))?;
    let mut command = Command::new(env!("CARGO"));
    command
        .current_dir(workspace())
        .args(["test", "-p", "verbatim-e2e", "--test", "e2e", "--"])
        .args(["--ignored", "--exact", name, "--test-threads=1"])
        .env("VERBATIM_E2E_ENDPOINT", ENDPOINT)
        .env("VERBATIM_E2E_RECORD", "off")
        .env_remove("VERBATIM_E2E_AUDIBLE")
        .env_remove("VERBATIM_E2E_VERBATIM_EXE")
        .stdout(log)
        .stderr(errors);
    if options.audible {
        command.env("VERBATIM_E2E_AUDIBLE", "1");
    }
    if let Some(exe) = &options.verbatim_exe {
        command.env("VERBATIM_E2E_VERBATIM_EXE", exe);
    } else if options.release {
        command.env(
            "VERBATIM_E2E_VERBATIM_EXE",
            workspace().join(r"target\release").join(REWRITE.launched),
        );
    }
    command
        .spawn()
        .map_err(|error| format!("could not run cargo test: {error}"))
}

/// Whether the scenario whose output is `log` passed.
fn passed(log: &Path) -> bool {
    fs::read_to_string(log).is_ok_and(|text| text.contains("test result: ok. 1 passed"))
}

/// The value after `flag` in `args`, every time it appears.
fn values(args: &[String], flag: &str) -> Vec<String> {
    args.windows(2)
        .filter(|pair| pair[0] == flag)
        .map(|pair| pair[1].clone())
        .collect()
}

fn value(args: &[String], flag: &str) -> Option<String> {
    values(args, flag).into_iter().next()
}

/// The build a run stages, as a default label names it: `release`,
/// `debug`, or `exe` for another build's `verbatim-guardian.exe`, whose build the
/// command does not know.
fn build_name(options: &RunOptions) -> &'static str {
    if options.verbatim_exe.is_some() {
        "exe"
    } else if options.release {
        "release"
    } else {
        "debug"
    }
}

fn now_label() -> String {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    seconds.to_string()
}

/// Entry point for `cargo xtask trace scenario`.
pub(crate) fn trace_scenario(args: &[String]) -> ExitCode {
    match run_trace_scenario(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("xtask trace scenario: {message}");
            ExitCode::FAILURE
        }
    }
}

const TRACE_SCENARIO_USAGE: &str = "usage: cargo xtask trace scenario <name> --after <seconds> --seconds <seconds> \
     [--release | --verbatim-exe <path>] [--audible] [--wakers <thread>]... [--stacks <thread>]... \
     [--samples <thread>]... [--symbol-server] [--keep] [--label <label>]";

fn run_trace_scenario(args: &[String]) -> Result<(), String> {
    let name = args
        .first()
        .filter(|name| !name.starts_with("--"))
        .ok_or_else(|| TRACE_SCENARIO_USAGE.to_owned())?;
    let seconds_of = |flag: &str| -> Result<u64, String> {
        value(args, flag)
            .and_then(|value| value.parse().ok())
            .ok_or_else(|| format!("{flag} is needed\n{TRACE_SCENARIO_USAGE}"))
    };
    let after = seconds_of("--after")?;
    let seconds = seconds_of("--seconds")?;
    let options = run_options(
        args,
        std::env::var_os("VERBATIM_E2E_VERBATIM_EXE").is_some(),
    )?;
    let keep = args.iter().any(|arg| arg == "--keep");
    let label = value(args, "--label")
        .unwrap_or_else(|| format!("{name}-{}-{}", build_name(&options), now_label()));
    let folder = output_folder(&label)?;
    let reader = build_reader()?;

    let agent = Agent::start(&workspace(), &folder, PORT)?;
    let mut test = scenario(name, &options, &folder)?;
    // The window is time inside the scenario, chosen by the caller: a
    // trace that covers a scenario's start or end can leave File Explorer
    // stuck putting the focus on the Start button.
    thread::sleep(Duration::from_secs(after));
    crate::trace::start()?;
    thread::sleep(Duration::from_secs(seconds));
    let stopped = crate::trace::stop();
    let _ = test.wait();
    drop(agent);
    let trace = crate::trace::last_trace()?;
    stopped?;
    let ok = passed(&folder.join(format!("{name}.log")));
    println!(
        "xtask trace scenario: {name} {}",
        if ok { "passed" } else { "FAILED" }
    );

    let symbols = match &options.verbatim_exe {
        Some(exe) => exe.parent().unwrap_or(Path::new("")).to_path_buf(),
        None => workspace().join(if options.release {
            r"target\release"
        } else {
            r"target\debug"
        }),
    };
    let reports = reader_reports(args, &symbols);
    let mut unread = Vec::new();
    for (file, report) in &reports {
        let output = Command::new(&reader)
            .arg(&trace)
            .args(report)
            .output()
            .map_err(|error| format!("could not run the reader: {error}"))?;
        if !output.status.success() {
            unread.push(format!(
                "{file}: {}",
                String::from_utf8_lossy(&output.stderr).trim_end()
            ));
        }
        let mut report_text = output.stdout;
        report_text.extend(output.stderr);
        fs::write(folder.join(file), report_text).map_err(|error| error.to_string())?;
    }
    if keep {
        println!(
            "xtask trace scenario: the trace is kept at {}",
            trace.display()
        );
    } else {
        crate::trace::delete(&trace);
    }
    if let Ok(text) = fs::read_to_string(folder.join("by-name.txt")) {
        println!("{}", text.lines().take(25).collect::<Vec<_>>().join("\n"));
    }
    println!("xtask trace scenario: written to {}", folder.display());
    if !ok {
        unread.push(format!("{name} failed; see its log"));
    }
    if unread.is_empty() {
        Ok(())
    } else {
        Err(unread.join("\n"))
    }
}

/// `cargo xtask trace scenario`'s run options from `args`, refused when
/// `VERBATIM_E2E_VERBATIM_EXE` was set (`variable_set`), since the command
/// chooses the build itself; when `--verbatim-exe` is combined with
/// `--release`; or when the named build's folder lacks anything a run
/// stages but [`EXTENSIONS`].
fn run_options(args: &[String], variable_set: bool) -> Result<RunOptions, String> {
    if variable_set {
        return Err(VARIABLE_SET.to_owned());
    }
    let release = args.iter().any(|arg| arg == "--release");
    // Absolute, because the scenarios run in `crates/verbatim-e2e`, not
    // where the command was given.
    let verbatim_exe = value(args, "--verbatim-exe")
        .map(|exe| std::path::absolute(&exe))
        .transpose()
        .map_err(|error| format!("--verbatim-exe: {error}"))?;
    if let Some(exe) = &verbatim_exe {
        if release {
            return Err("--verbatim-exe and --release cannot be combined".to_owned());
        }
        let folder = exe.parent().unwrap_or(Path::new(""));
        let missing = missing_from(folder);
        if missing.iter().any(|name| *name != EXTENSIONS) {
            return Err(format!(
                "{} lacks what a run stages: {}",
                folder.display(),
                missing.join(", ")
            ));
        }
    }
    Ok(RunOptions {
        release,
        audible: args.iter().any(|arg| arg == "--audible"),
        verbatim_exe,
    })
}

const VARIABLE_SET: &str = "VERBATIM_E2E_VERBATIM_EXE is set, but this command chooses \
     the build itself; unset it, and use --verbatim-exe <path> to run another build";

/// The reports `cargo xtask trace scenario` asks the reader for, each as
/// the file it is written to and the reader's arguments after the trace:
/// the waits and their totals by name, then a report for each `--wakers`,
/// `--stacks` and `--samples` thread, the stacks and samples reports with
/// `--symbols <symbols>` and, when `--symbol-server` was given,
/// `--symbol-server`.
fn reader_reports(args: &[String], symbols: &Path) -> Vec<(String, Vec<String>)> {
    let symbol_server = args.iter().any(|arg| arg == "--symbol-server");
    let mut reports: Vec<(String, Vec<String>)> = vec![
        ("waits.txt".to_owned(), Vec::new()),
        ("by-name.txt".to_owned(), vec!["--by-name".to_owned()]),
    ];
    for (flag, kind) in [
        ("--wakers", "wakers"),
        ("--stacks", "stacks"),
        ("--samples", "samples"),
    ] {
        for thread in values(args, flag) {
            let file = format!("{kind}-{}.txt", thread.replace(':', "_"));
            let mut report = vec![flag.to_owned(), thread];
            if kind != "wakers" {
                report.push("--symbols".to_owned());
                report.push(symbols.display().to_string());
                if symbol_server {
                    report.push("--symbol-server".to_owned());
                }
            }
            reports.push((file, report));
        }
    }
    reports
}

/// Builds `verbatim-trace-waits` in release, before anything is traced.
fn build_reader() -> Result<PathBuf, String> {
    let status = Command::new(env!("CARGO"))
        .current_dir(workspace())
        .args(["build", "--release", "-p", "verbatim-trace-waits"])
        .status()
        .map_err(|error| format!("could not run cargo: {error}"))?;
    if !status.success() {
        return Err("building verbatim-trace-waits failed".to_owned());
    }
    Ok(workspace().join(r"target\release\verbatim-trace-waits.exe"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stacks_report_names_frames_from_the_build_and_the_symbol_server() {
        let args: Vec<String> = [
            "review_word",
            "--stacks",
            "verbatim-worker",
            "--symbol-server",
        ]
        .map(str::to_owned)
        .to_vec();
        let reports = reader_reports(&args, Path::new(r"C:\build\target\debug"));
        assert_eq!(
            reports.last(),
            Some(&(
                "stacks-verbatim-worker.txt".to_owned(),
                [
                    "--stacks",
                    "verbatim-worker",
                    "--symbols",
                    r"C:\build\target\debug",
                    "--symbol-server",
                ]
                .map(str::to_owned)
                .to_vec()
            ))
        );
    }

    fn arguments(list: &[&str]) -> Vec<String> {
        list.iter().map(|&arg| arg.to_owned()).collect()
    }

    #[test]
    fn the_variable_set_is_refused() {
        let result = run_options(&arguments(&["review_word"]), true);
        assert_eq!(result.err(), Some(VARIABLE_SET.to_owned()));
    }

    #[test]
    fn another_build_with_release_is_refused() {
        let args = arguments(&[
            "review_word",
            "--verbatim-exe",
            r"C:\old\verbatim-guardian.exe",
            "--release",
        ]);
        assert_eq!(
            run_options(&args, false).err(),
            Some("--verbatim-exe and --release cannot be combined".to_owned())
        );
    }

    /// A relative path is taken from where the command was given, as the
    /// scenarios, which run elsewhere, are handed it.
    #[test]
    fn a_relative_build_path_is_made_absolute() {
        let args = arguments(&[
            "review_word",
            "--verbatim-exe",
            r"no-such-build\verbatim-guardian.exe",
        ]);
        let folder = std::env::current_dir()
            .expect("the current folder")
            .join("no-such-build");
        assert_eq!(
            run_options(&args, false).err(),
            Some(format!(
                "{} lacks what a run stages: verbatim-guardian.exe, verbatim-core.exe, verbatim-outpost.exe, verbatim-listener.exe, verbatim-recorder.exe, verbatim-synth-host.exe, text_box_form.exe, espeak-ng-data, sounds, extensions",
                folder.display()
            ))
        );
    }

    /// A worktree of a commit before the built-in modules can still be compared
    /// against.
    #[test]
    fn a_build_older_than_the_built_in_modules_is_run() {
        let folder = verbatim_test_temp::TempFolder::new("xtask-perf-older");
        for name in REWRITE.staged().chain(["espeak-ng-data", "sounds"]) {
            fs::write(folder.join(name), b"").expect("write what is staged");
        }
        assert_eq!(missing_from(&folder), [EXTENSIONS]);
        let exe = folder.join("verbatim-guardian.exe");
        let args = arguments(&["review_word", "--verbatim-exe", &exe.display().to_string()]);
        let options = run_options(&args, false).unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(options.verbatim_exe, Some(exe));
    }

    #[test]
    fn a_build_folder_missing_staged_items_is_refused_naming_each() {
        let folder = verbatim_test_temp::TempFolder::new("xtask-perf");
        fs::create_dir(folder.join("sounds")).expect("create the folder");
        fs::write(folder.join("verbatim-guardian.exe"), b"").expect("write the guardian");
        fs::write(folder.join("text_box_form.exe"), b"").expect("write the text box form");
        let exe = folder.join("verbatim-guardian.exe").display().to_string();
        let args = arguments(&["review_word", "--verbatim-exe", &exe]);
        let result = run_options(&args, false);
        assert_eq!(
            result.err(),
            Some(format!(
                "{} lacks what a run stages: verbatim-core.exe, verbatim-outpost.exe, verbatim-listener.exe, verbatim-recorder.exe, verbatim-synth-host.exe, espeak-ng-data, extensions",
                folder.display()
            ))
        );
    }
}
