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
use crate::batch_lock::BatchLock;
use crate::label::Label;
use std::time::Duration;
use verbatim_e2e::scenario::{
    EXTENSIONS, REQUIRED_FOLDERS, REWRITE, refuse_beside_the_users_verbatim,
};
use xtask::workspace_root;

/// Which build a scenario runs.
#[derive(Debug, PartialEq, Eq)]
enum Build {
    /// This tree's development build.
    Debug,
    /// This tree's release build.
    Release,
    /// Another build's `verbatim-guardian.exe`, by its full path.
    Other(PathBuf),
}

impl Build {
    /// The build as a default label names it.
    fn name(&self) -> &'static str {
        match self {
            Self::Debug => "debug",
            Self::Release => "release",
            Self::Other(_) => "exe",
        }
    }

    /// The folder of its programs and their PDBs.
    fn folder(&self) -> PathBuf {
        match self {
            Self::Debug => workspace_root().join(r"target\debug"),
            Self::Release => workspace_root().join(r"target\release"),
            Self::Other(exe) => exe.parent().unwrap_or(Path::new("")).to_path_buf(),
        }
    }
}

/// What is asked of the trace about the threads of one name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum About {
    /// Which threads woke them.
    Wakers,
    /// Where they were readied from.
    Stacks,
    /// Where their processor time went.
    Samples,
}

impl About {
    /// The option that asks it, the command's and the reader's.
    fn flag(self) -> &'static str {
        match self {
            Self::Wakers => "--wakers",
            Self::Stacks => "--stacks",
            Self::Samples => "--samples",
        }
    }
}

/// What a command line asks.
#[derive(Debug, PartialEq, Eq)]
struct Asked {
    /// The scenario, one of the registry's.
    name: &'static str,
    /// From the start of the scenario's test to the trace's.
    after: Duration,
    /// How long the trace is.
    length: Duration,
    /// The build it runs.
    build: Build,
    /// Whether Verbatim is heard.
    audible: bool,
    /// The reports asked for beside those of every trace, each about the
    /// threads of a name.
    about: Vec<(About, String)>,
    /// Whether those reports take system code's names from Microsoft's server.
    symbol_server: bool,
    /// Whether the trace is kept.
    keep: bool,
    /// The folder in `target\perf`.
    label: Label,
}

/// What a run stages that is missing from `folder`: the rewrite's images,
/// then the folders.
fn missing_from(folder: &Path) -> Vec<&'static str> {
    REWRITE
        .staged()
        .chain(REQUIRED_FOLDERS)
        .chain([EXTENSIONS])
        .filter(|name| !folder.join(name).exists())
        .collect()
}

/// `cargo test` running scenario `name` against the agent, its output in
/// `folder` as `<name>.log`.
fn scenario(asked: &Asked, folder: &Path) -> Result<Child, String> {
    let name = asked.name;
    let log = fs::File::create(folder.join(format!("{name}.log")))
        .map_err(|error| format!("could not create the scenario's log: {error}"))?;
    let errors = log
        .try_clone()
        .map_err(|error| format!("could not share the scenario's log: {error}"))?;
    let mut command = Command::new(env!("CARGO"));
    command
        .current_dir(workspace_root())
        .args(["test", "-p", "verbatim-e2e", "--test", "e2e", "--"])
        .args(["--ignored", "--exact", name, "--test-threads=1"])
        .env("VERBATIM_E2E_ENDPOINT", ENDPOINT)
        .env("VERBATIM_E2E_RECORD", "off")
        .env_remove("VERBATIM_E2E_AUDIBLE")
        .env_remove("VERBATIM_E2E_VERBATIM_EXE")
        .stdout(log)
        .stderr(errors);
    if asked.audible {
        command.env("VERBATIM_E2E_AUDIBLE", "1");
    }
    match &asked.build {
        Build::Debug => {}
        Build::Release => {
            let exe = asked.build.folder().join(REWRITE.launched);
            command.env("VERBATIM_E2E_VERBATIM_EXE", exe);
        }
        Build::Other(exe) => {
            command.env("VERBATIM_E2E_VERBATIM_EXE", exe);
        }
    }
    command
        .spawn()
        .map_err(|error| format!("could not run cargo test: {error}"))
}

/// Whether the scenario whose output is `log` passed.
fn passed(log: &Path) -> bool {
    fs::read_to_string(log).is_ok_and(|text| text.contains("test result: ok. 1 passed"))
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

/// Runs what `args` ask, once there is nothing to refuse.
fn run_trace_scenario(args: &[String]) -> Result<(), String> {
    let asked = parse(
        args,
        std::env::var_os("VERBATIM_E2E_VERBATIM_EXE").is_some(),
    )?;
    let _batch = BatchLock::take(&workspace_root().join("target"))?;
    refuse_beside_the_users_verbatim().map_err(|error| error.to_string())?;
    let limit = crate::trace::limit()?;
    if asked.length >= limit {
        return Err(format!(
            "--seconds must be under {}, when Windows throws a recording away",
            limit.as_secs()
        ));
    }
    let name = asked.name;
    let folder = (asked.label).made_anew(&workspace_root().join("target").join("perf"))?;
    let reader = build_reader()?;

    let agent = Agent::start(workspace_root(), &folder, PORT)?;
    let mut test = scenario(&asked, &folder)?;
    // The window is time inside the scenario, chosen by the caller: a
    // trace that covers a scenario's start or end can leave File Explorer
    // stuck putting the focus on the Start button.
    thread::sleep(asked.after);
    let log = folder.join(format!("{name}.log"));
    still_runs(&mut test, "began", &log)?;
    println!("xtask trace scenario: {}", crate::trace::start()?);
    thread::sleep(asked.length);
    let covered = still_runs(&mut test, "ended", &log);
    let trace = crate::trace::stop();
    let _ = test.wait();
    drop(agent);
    let trace = trace?;
    if let Err(missed) = covered {
        crate::trace::delete(&trace);
        return Err(missed);
    }
    let ok = passed(&log);
    println!(
        "xtask trace scenario: {name} {}",
        if ok { "passed" } else { "FAILED" }
    );

    let reports = reader_reports(&asked.about, asked.symbol_server, &asked.build.folder());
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
    if asked.keep {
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

/// Fails when the scenario's `test`, whose output is `log`, has ended as the
/// trace `did` something, `began` or `ended`: the trace would hold an idle
/// desktop, whose figures read as a cheap run's.
fn still_runs(test: &mut Child, did: &str, log: &Path) -> Result<(), String> {
    match test.try_wait() {
        Ok(None) => Ok(()),
        Ok(Some(_)) => Err(format!(
            "the scenario had ended before the trace {did}: see {}, and give a window inside the scenario",
            log.display()
        )),
        Err(error) => Err(format!("could not ask whether the scenario runs: {error}")),
    }
}

/// What the command line `args` asks. An option it does not know is refused, as
/// is one given twice that takes one value. So is the command while
/// `VERBATIM_E2E_VERBATIM_EXE` is set (`variable_set`), since it chooses the
/// build itself.
fn parse(args: &[String], variable_set: bool) -> Result<Asked, String> {
    if variable_set {
        return Err(VARIABLE_SET.to_owned());
    }
    let usage = |why: String| format!("{why}\n{TRACE_SCENARIO_USAGE}");
    let mut args = args.iter().map(String::as_str);
    let name = args.next().filter(|name| !name.starts_with("--"));
    let name = name.ok_or_else(|| TRACE_SCENARIO_USAGE.to_owned())?;
    let found = verbatim_e2e::registry::find(name);
    let name = found
        .ok_or_else(|| format!("no scenario is named {name}"))?
        .name;
    let (mut after, mut length, mut exe, mut label) = (None, None, None, None);
    let (mut release, mut audible, mut symbol_server, mut keep) = (false, false, false, false);
    let mut about = Vec::new();
    while let Some(flag) = args.next() {
        let mut value = || {
            let value = args.next().filter(|value| !value.starts_with("--"));
            value.ok_or_else(|| usage(format!("{flag} takes a value")))
        };
        let given_before = match flag {
            "--after" => after.replace(value()?).is_some(),
            "--seconds" => length.replace(value()?).is_some(),
            "--verbatim-exe" => exe.replace(value()?).is_some(),
            "--label" => label.replace(Label::new(value()?)?).is_some(),
            "--release" => std::mem::replace(&mut release, true),
            "--audible" => std::mem::replace(&mut audible, true),
            "--symbol-server" => std::mem::replace(&mut symbol_server, true),
            "--keep" => std::mem::replace(&mut keep, true),
            _ => {
                let asked = [About::Wakers, About::Stacks, About::Samples];
                let asked = asked.into_iter().find(|asked| asked.flag() == flag);
                let asked = asked.ok_or_else(|| usage(format!("unknown option {flag}")))?;
                about.push((asked, value()?.to_owned()));
                false
            }
        };
        if given_before {
            return Err(usage(format!("{flag} is given twice")));
        }
    }
    let seconds = |flag: &str, value: Option<&str>| {
        let value = value.and_then(|value| value.parse().ok());
        let value = value.map(Duration::from_secs);
        value.ok_or_else(|| usage(format!("{flag} is needed, in whole seconds")))
    };
    let length = seconds("--seconds", length)?;
    if length.is_zero() {
        return Err(usage("--seconds takes a count above zero".to_owned()));
    }
    let build = match (exe, release) {
        (None, false) => Build::Debug,
        (None, true) => Build::Release,
        (Some(_), true) => {
            return Err("--verbatim-exe and --release cannot be combined".to_owned());
        }
        (Some(exe), false) => other_build(exe)?,
    };
    let label = match label {
        Some(label) => label,
        None => Label::new(&format!("{name}-{}-{}", build.name(), now_label()))?,
    };
    Ok(Asked {
        name,
        after: seconds("--after", after)?,
        length,
        build,
        audible,
        about,
        symbol_server,
        keep,
        label,
    })
}

/// The build of the `verbatim-guardian.exe` at `exe`, refused when its folder
/// lacks anything a run stages but [`EXTENSIONS`].
fn other_build(exe: &str) -> Result<Build, String> {
    // Absolute, because the scenarios run in `crates/verbatim-e2e`, not
    // where the command was given.
    let exe = std::path::absolute(exe).map_err(|error| format!("--verbatim-exe: {error}"))?;
    let build = Build::Other(exe);
    let folder = build.folder();
    let missing = missing_from(&folder);
    if missing.iter().any(|name| *name != EXTENSIONS) {
        return Err(format!(
            "{} lacks what a run stages: {}",
            folder.display(),
            missing.join(", ")
        ));
    }
    Ok(build)
}

const VARIABLE_SET: &str = "VERBATIM_E2E_VERBATIM_EXE is set, but this command chooses \
     the build itself; unset it, and use --verbatim-exe <path> to run another build";

/// The reports the command asks the reader for, each as
/// the file it is written to and the reader's arguments after the trace:
/// the waits and their totals by name, then one for each of `about`, where
/// code is named from the PDBs in `symbols` and, with `symbol_server`, from
/// Microsoft's.
fn reader_reports(
    about: &[(About, String)],
    symbol_server: bool,
    symbols: &Path,
) -> Vec<(String, Vec<String>)> {
    let mut reports: Vec<(String, Vec<String>)> = vec![
        ("waits.txt".to_owned(), Vec::new()),
        ("by-name.txt".to_owned(), vec!["--by-name".to_owned()]),
    ];
    for (about, thread) in about {
        let flag = about.flag();
        // A thread's name can hold what a file's cannot.
        let in_file = thread.replace([':', '\\', '/'], "_");
        let file = format!("{}-{in_file}.txt", flag.trim_start_matches('-'));
        let mut report = vec![flag.to_owned(), thread.clone()];
        if *about != About::Wakers {
            report.push("--symbols".to_owned());
            report.push(symbols.display().to_string());
            if symbol_server {
                report.push("--symbol-server".to_owned());
            }
        }
        reports.push((file, report));
    }
    reports
}

/// Builds `verbatim-trace-waits` in release, before anything is traced.
fn build_reader() -> Result<PathBuf, String> {
    let status = Command::new(env!("CARGO"))
        .current_dir(workspace_root())
        .args(["build", "--release", "-p", "verbatim-trace-waits"])
        .status()
        .map_err(|error| format!("could not run cargo: {error}"))?;
    if !status.success() {
        return Err("building verbatim-trace-waits failed".to_owned());
    }
    Ok(workspace_root().join(r"target\release\verbatim-trace-waits.exe"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stacks_report_names_frames_from_the_build_and_the_symbol_server() {
        let about = [(About::Stacks, "verbatim-worker".to_owned())];
        let reports = reader_reports(&about, true, Path::new(r"C:\build\target\debug"));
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

    /// The command line of a trace of `review_word`, with `more`.
    fn arguments(more: &[&str]) -> Vec<String> {
        let window = ["review_word", "--after", "5", "--seconds", "20"];
        (window.iter().chain(more))
            .map(|&arg| arg.to_owned())
            .collect()
    }

    /// Why the command line of a trace of `review_word` with `more` is refused.
    fn refused(more: &[&str]) -> String {
        parse(&arguments(more), false).expect_err("refused")
    }

    #[test]
    fn every_option_is_read() {
        let asked = parse(
            &arguments(&[
                "--release",
                "--audible",
                "--wakers",
                "a",
                "--samples",
                "b",
                "--stacks",
                "c",
                "--wakers",
                "d",
                "--symbol-server",
                "--keep",
                "--label",
                "before",
            ]),
            false,
        );
        let about = [
            (About::Wakers, "a"),
            (About::Samples, "b"),
            (About::Stacks, "c"),
            (About::Wakers, "d"),
        ];
        assert_eq!(
            asked,
            Ok(Asked {
                name: "review_word",
                after: Duration::from_secs(5),
                length: Duration::from_secs(20),
                build: Build::Release,
                audible: true,
                about: about.map(|(about, of)| (about, of.to_owned())).to_vec(),
                symbol_server: true,
                keep: true,
                label: Label::new("before").expect("a label"),
            })
        );
    }

    /// A word the command does not know, or cannot tell what to do with, is
    /// refused before anything is cleared or traced, a folder to clear that is
    /// not its own among them.
    #[test]
    fn a_command_line_that_is_not_understood_is_refused() {
        assert!(refused(&["--kept"]).starts_with("unknown option --kept"));
        assert!(refused(&["more"]).starts_with("unknown option more"));
        assert!(refused(&["--label", "--keep"]).starts_with("--label takes a value"));
        assert!(refused(&["--label"]).starts_with("--label takes a value"));
        assert!(refused(&["--after", "6"]).starts_with("--after is given twice"));
        assert!(refused(&["--label", r"..\.."]).contains("is no label"));
        let unknown = [r"..\..\x", "--after", "5", "--seconds", "20"].map(str::to_owned);
        assert!(parse(&unknown, false).is_err());
    }

    /// A trace is of a scenario that runs as it begins and as it ends.
    #[test]
    fn a_trace_that_missed_its_scenario_fails() {
        let mut waits = Command::new("sort");
        let waits = waits.stdin(std::process::Stdio::piped());
        let mut test = waits
            .stdout(std::process::Stdio::null())
            .spawn()
            .expect("a process that waits");
        let log = Path::new("review_word.log");
        still_runs(&mut test, "began", log).expect("it runs");
        drop(test.stdin.take());
        test.wait().expect("ends");
        let missed = still_runs(&mut test, "ended", log).expect_err("it has ended");
        assert!(missed.starts_with("the scenario had ended before the trace ended"));
    }

    #[test]
    fn the_variable_set_is_refused() {
        let result = parse(&arguments(&[]), true);
        assert_eq!(result.err(), Some(VARIABLE_SET.to_owned()));
    }

    #[test]
    fn another_build_with_release_is_refused() {
        assert_eq!(
            refused(&[
                "--verbatim-exe",
                r"C:\old\verbatim-guardian.exe",
                "--release"
            ]),
            "--verbatim-exe and --release cannot be combined"
        );
    }

    /// The refusal of a build in `folder`, which has only `there` of what a run stages.
    fn refusal(folder: &Path, there: &[&str]) -> String {
        let staged = REWRITE.staged();
        let staged = staged.chain(REQUIRED_FOLDERS).chain([EXTENSIONS]);
        let lacking: Vec<_> = staged.filter(|name| !there.contains(name)).collect();
        format!(
            "{} lacks what a run stages: {}",
            folder.display(),
            lacking.join(", ")
        )
    }

    /// A relative path is taken from where the command was given, as the
    /// scenarios, which run elsewhere, are handed it.
    #[test]
    fn a_relative_build_path_is_made_absolute() {
        let exe = r"no-such-build\verbatim-guardian.exe";
        let folder = std::env::current_dir()
            .expect("the current folder")
            .join("no-such-build");
        assert_eq!(refused(&["--verbatim-exe", exe]), refusal(&folder, &[]));
    }

    /// A worktree of a commit before the built-in modules can still be compared
    /// against.
    #[test]
    fn a_build_older_than_the_built_in_modules_is_run() {
        let folder = verbatim_test_temp::TempFolder::new("xtask-perf-older");
        for name in REWRITE.staged().chain(REQUIRED_FOLDERS) {
            fs::write(folder.join(name), b"").expect("write what is staged");
        }
        assert_eq!(missing_from(&folder), [EXTENSIONS]);
        let exe = folder.join("verbatim-guardian.exe");
        let args = arguments(&["--verbatim-exe", &exe.display().to_string()]);
        let asked = parse(&args, false).unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(asked.build, Build::Other(exe));
    }

    #[test]
    fn a_build_folder_missing_staged_items_is_refused_naming_each() {
        let folder = verbatim_test_temp::TempFolder::new("xtask-perf");
        fs::create_dir(folder.join("sounds")).expect("create the folder");
        let there = ["verbatim-guardian.exe", "text_box_form.exe", "sounds"];
        for program in &there[..2] {
            fs::write(folder.join(program), b"").expect("write a program");
        }
        let exe = folder.join("verbatim-guardian.exe").display().to_string();
        assert_eq!(
            refused(&["--verbatim-exe", &exe]),
            refusal(folder.path(), &there)
        );
    }
}
