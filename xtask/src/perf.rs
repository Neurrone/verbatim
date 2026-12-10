//! Performance measurement on this machine, against a locally running
//! agent (`books/dev/src/how-to/measuring.md`, "Measuring performance"):
//!
//! - `cargo xtask measure`: the measure set's scenarios, one after another,
//!   then each latency stage's distribution over every announcement, with
//!   each count a stage carries and the line's own totals (`stages.txt`).
//! - `cargo xtask trace scenario`: one scenario with a CPU trace of a
//!   window inside it, read with `verbatim-trace-waits` (each thread's
//!   wake-ups, processor time and ready waits; their totals by thread name;
//!   and any `--wakers`, `--stacks` and `--samples` reports asked for), the
//!   trace then deleted unless `--keep` is given.
//!
//! Both take over the desktop, as every end-to-end run does, and leave
//! their output under `target\perf`. Neither builds Verbatim: build first
//! (`books/dev/src/how-to/measuring.md`).

use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode};
use std::thread;

use crate::agent::{Agent, ENDPOINT, PORT};
use std::time::Duration;
use verbatim_e2e::registry::{self, Group};
use verbatim_e2e::scenario::{READER_ENV, ReaderChoice, images, reader_asked};

/// `reader` as `--reader` and [`READER_ENV`] name it.
const fn reader_flag(reader: ReaderChoice) -> &'static str {
    match reader {
        ReaderChoice::OldApp => "old",
        ReaderChoice::Rewrite => "rewrite",
    }
}

/// The scenario a silent run leaves out of the measure set: it needs a
/// real device and an audible run, so it is asked for by name.
const AUDIBLE_ONLY: &str = "measure_speech_real";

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
    /// Another build's `verbatim.exe` to stage instead of this tree's
    /// (`--verbatim-exe`), or its `verbatim-guardian.exe` with
    /// `--reader rewrite`.
    verbatim_exe: Option<PathBuf>,
    /// The reader every scenario launches (`--reader old|rewrite`), or
    /// each its own when not given.
    reader: Option<ReaderChoice>,
}

/// The executables and folders a run stages from the folder of the
/// `verbatim.exe` it is given, as `verbatim-e2e`'s staging copies them.
const STAGED: &[&str] = &[
    "verbatim.exe",
    "verbatim-outpost.exe",
    "verbatim-listener.exe",
    "verbatim-synth-host.exe",
    "mockapp.exe",
    "text_box_form.exe",
    "forms_password.exe",
    "wpf_password.exe",
    "espeak-ng-data",
    "sounds",
];

/// What a run of `reader` stages that is missing from `folder`: the old
/// app's in [`STAGED`]'s order, or the rewrite's images with the folders.
fn missing_from(folder: &Path, reader: Option<ReaderChoice>) -> Vec<&'static str> {
    let staged: Vec<&'static str> = match reader {
        None | Some(ReaderChoice::OldApp) => STAGED.to_vec(),
        Some(ReaderChoice::Rewrite) => images(ReaderChoice::Rewrite)
            .staged()
            .chain(["espeak-ng-data", "sounds"])
            .collect(),
    };
    staged
        .into_iter()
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
    command.env_remove(READER_ENV);
    if let Some(reader) = options.reader {
        command.env(READER_ENV, reader_flag(reader));
    }
    if let Some(exe) = &options.verbatim_exe {
        command.env("VERBATIM_E2E_VERBATIM_EXE", exe);
    } else if options.release {
        let launched = images(options.reader.unwrap_or(ReaderChoice::OldApp)).launched;
        command.env(
            "VERBATIM_E2E_VERBATIM_EXE",
            workspace().join(r"target\release").join(launched),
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
/// `debug`, or `exe` for another build's `verbatim.exe`, whose build the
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

/// Entry point for `cargo xtask measure`.
pub(crate) fn measure(args: &[String]) -> ExitCode {
    match run_measure(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("xtask measure: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run_measure(args: &[String]) -> Result<(), String> {
    if args.iter().any(|arg| arg == "--help") {
        println!(
            "usage: cargo xtask measure [--release | --verbatim-exe <path>] [--reader old|rewrite] \
             [--audible] [--scenario <name>]... [--label <label>]"
        );
        return Ok(());
    }
    let options = run_options(
        args,
        std::env::var_os("VERBATIM_E2E_VERBATIM_EXE").is_some(),
    )?;
    let mut names = values(args, "--scenario");
    if names.is_empty() {
        names = registry::every()
            .filter(|def| def.group == Group::Measure && def.name != AUDIBLE_ONLY)
            .map(|def| def.name.to_owned())
            .collect();
    }
    let label = value(args, "--label")
        .unwrap_or_else(|| format!("measure-{}-{}", build_name(&options), now_label()));
    let folder = output_folder(&label)?;
    let agent = Agent::start(&workspace(), &folder, PORT)?;
    let mut results = String::new();
    let mut outcomes = Vec::new();
    for name in &names {
        let mut test = scenario(name, &options, &folder)?;
        let _ = test.wait();
        let ok = passed(&folder.join(format!("{name}.log")));
        outcomes.push((name.as_str(), ok));
        let _ = writeln!(results, "{name}: {}", if ok { "passed" } else { "FAILED" });
        println!(
            "xtask measure: {name}: {}",
            if ok { "passed" } else { "FAILED" }
        );
        // Each run's artifacts are replaced by the next; keep its logs:
        // Core's, which the stages report reads, and every child's, whose
        // per-hop lines say where a request's time went.
        let artifacts = workspace().join(r"target\e2e-artifacts").join(name);
        let kept = folder.join("artifacts").join(name);
        let _ = fs::create_dir_all(&kept);
        if let Ok(entries) = fs::read_dir(&artifacts) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().is_some_and(|extension| extension == "log") {
                    let _ = fs::copy(&path, kept.join(entry.file_name()));
                }
            }
        }
    }
    drop(agent);
    fs::write(folder.join("results.txt"), &results).map_err(|error| error.to_string())?;
    let report = stages_report(&folder.join("artifacts"));
    fs::write(folder.join("stages.txt"), &report).map_err(|error| error.to_string())?;
    println!("{report}");
    println!("xtask measure: written to {}", folder.display());
    verdict(&outcomes)
}

/// The run's verdict from each scenario's outcome: an error naming every
/// scenario that failed, since its stages are missing from the report.
fn verdict(outcomes: &[(&str, bool)]) -> Result<(), String> {
    let failed: Vec<&str> = outcomes
        .iter()
        .filter(|(_, ok)| !ok)
        .map(|(name, _)| *name)
        .collect();
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!("failed: {}", failed.join(", ")))
    }
}

/// Every `verbatim::latency` line under `folder`'s `stderr.log` files, as
/// each figure's distribution, a stage's, a count's or one of the line's
/// totals: count, median, 99th and 99.9th percentiles, maximum, and the
/// share over 1 and 2; and the lines that could not be read, each named.
fn stages_report(folder: &Path) -> String {
    let mut stages: Vec<(String, Vec<f64>)> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut lines = 0usize;
    let mut unread = Vec::new();
    let mut add = |stages: &mut Vec<(String, Vec<f64>)>, label: &str, ms: f64| {
        let at = *index.entry(label.to_owned()).or_insert_with(|| {
            stages.push((label.to_owned(), Vec::new()));
            stages.len() - 1
        });
        stages[at].1.push(ms);
    };
    for log in stderr_logs(folder) {
        let text = fs::read_to_string(&log).unwrap_or_default();
        for line in text.lines() {
            match latency_entries(line) {
                None => {}
                Some(Err(why)) => unread.push(format!("{}: {why}: {line}", log.display())),
                Some(Ok(entries)) => {
                    lines += 1;
                    for (label, figure) in &entries {
                        add(&mut stages, label, *figure);
                    }
                }
            }
        }
    }
    let mut report = format!("{lines} announcements\n");
    for line in &unread {
        let _ = writeln!(report, "unread: {line}");
    }
    for (label, mut values) in stages {
        values.sort_by(f64::total_cmp);
        let at = |percent: f64| {
            let last = values.len() - 1;
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                clippy::cast_precision_loss,
                reason = "an index into a list of announcements"
            )]
            let index = ((percent / 100.0) * last as f64).round() as usize;
            values[index.min(last)]
        };
        #[expect(
            clippy::cast_precision_loss,
            reason = "a count of announcements, far below f64's precision"
        )]
        let share = |limit: f64| {
            values.iter().filter(|&&value| value > limit).count() as f64 * 100.0
                / values.len() as f64
        };
        let _ = writeln!(
            report,
            "{label}: n={} median={:.2} p99={:.2} p99.9={:.2} max={:.2} over1ms={:.2}% over2ms={:.2}%",
            values.len(),
            at(50.0),
            at(99.0),
            at(99.9),
            values.last().copied().unwrap_or(0.0),
            share(1.0),
            share(2.0),
        );
    }
    report
}

fn stderr_logs(folder: &Path) -> Vec<PathBuf> {
    let mut logs = Vec::new();
    let Ok(entries) = fs::read_dir(folder) else {
        return logs;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            logs.extend(stderr_logs(&path));
        } else if path.file_name().is_some_and(|name| name == "stderr.log") {
            logs.push(path);
        }
    }
    logs.sort();
    logs
}

/// `line` without the terminal's colour codes (`ESC [ ... m`), which the
/// log's console output carries between a line's target and its colon.
fn without_colours(line: &str) -> String {
    let mut plain = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(character) = chars.next() {
        if character == '\u{1b}' {
            for code in chars.by_ref() {
                if code.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            plain.push(character);
        }
    }
    plain
}

/// The label `stages.txt` gives a latency line's closing sentence, the time
/// from the last key to the speech being queued.
const LAST_KEY: &str = "from the last key to speech";

/// The labels of a latency line's totals, from its opening sentence.
const TOTAL: &str = "total";
const TO_SPEECH: &str = "total to speech";
const TO_SOUND: &str = "total to sound";
const BEHIND: &str = "waiting behind earlier speech";

/// A latency line's figures, `None` for a line that is no latency line:
/// `... verbatim::latency: 12.3 ms for "a": 9.5 ms to speech and 2.8 ms to
/// sound, not counting 0.0 ms waiting behind earlier speech. Event: a 0.1,
/// b 2.0 (3 calls). Speech: c 1.0.` gives its totals as [`TOTAL`],
/// [`TO_SPEECH`], [`TO_SOUND`] and [`BEHIND`], each stage as (stage,
/// milliseconds), each count beside a stage as (`stage: unit`, count), and,
/// when the line closes with ` From the last key to speech 3.5, a key that
/// typed text.`, that time as [`LAST_KEY`].
///
/// # Errors
///
/// A latency line whose opening sentence or a count does not read: a
/// count is a whole number with no comma (`docs/design/logging-latency.md`,
/// section 4.5).
fn latency_entries(line: &str) -> Option<Result<Vec<(String, f64)>, String>> {
    let line = without_colours(line);
    let rest = &line[line.find("verbatim::latency:")? + "verbatim::latency:".len()..];
    let opening = &rest[..rest.find(" Event: ")?];
    let event = &rest[rest.find(" Event: ")? + " Event: ".len()..];
    let (event, speech) = event.split_once(". Speech: ")?;
    Some(entries_of(opening, event, speech))
}

/// The figures of a latency line's opening sentence and stage lists.
fn entries_of(opening: &str, event: &str, speech: &str) -> Result<Vec<(String, f64)>, String> {
    let mut entries = totals(opening)?;
    // The speech stages end at their full stop; a stage's time has a
    // decimal point but never a space after it.
    let (speech, after) = speech.split_once(". ").unwrap_or((speech, ""));
    let speech = speech.trim_end();
    let speech = speech.strip_suffix('.').unwrap_or(speech);
    if let Some(time) = after
        .trim_start()
        .strip_prefix("From the last key to speech ")
        .and_then(|rest| rest.split(',').next())
        .and_then(|time| time.parse::<f64>().ok())
    {
        entries.push((LAST_KEY.to_owned(), time));
    }
    for part in event.split(", ").chain(speech.split(", ")) {
        let part = part.trim();
        let (part, count) = match part
            .strip_suffix(')')
            .and_then(|part| part.rsplit_once(" ("))
        {
            Some((part, count)) => (part, Some(count)),
            None => (part, None),
        };
        let Some((label, ms)) = part.rsplit_once(' ') else {
            continue;
        };
        if let Ok(ms) = ms.parse::<f64>() {
            entries.push((label.to_owned(), ms));
            if let Some(count) = count {
                let (number, unit) = count
                    .split_once(' ')
                    .ok_or_else(|| format!("the count {count:?} names no unit"))?;
                let number: u32 = number
                    .parse()
                    .map_err(|error| format!("the count {count:?} does not read: {error}"))?;
                entries.push((format!("{label}: {unit}"), f64::from(number)));
            }
        }
    }
    Ok(entries)
}

/// The totals of a latency line's opening sentence: `12.3 ms for "a": 9.5
/// ms to speech and 2.8 ms to sound, not counting 0.0 ms waiting behind
/// earlier speech.`, or, in an old line, `54.9 ms for "a": 0.4 ms to
/// speech.`, whose other totals it does not give.
fn totals(opening: &str) -> Result<Vec<(String, f64)>, String> {
    let unread = || format!("the opening sentence does not read: {opening:?}");
    let number = |text: &str| text.trim().parse::<f64>().map_err(|_| unread());
    let (total, _) = opening.split_once(" ms for ").ok_or_else(unread)?;
    let mut entries = vec![(TOTAL.to_owned(), number(total)?)];
    let at = opening.rfind(" ms to speech").ok_or_else(unread)?;
    let (_, to_speech) = opening[..at].rsplit_once(' ').ok_or_else(unread)?;
    entries.push((TO_SPEECH.to_owned(), number(to_speech)?));
    let after = &opening[at + " ms to speech".len()..];
    if let Some(after) = after.strip_prefix(" and ") {
        let (to_sound, after) = after
            .split_once(" ms to sound, not counting ")
            .ok_or_else(unread)?;
        entries.push((TO_SOUND.to_owned(), number(to_sound)?));
        let (behind, _) = after
            .split_once(" ms waiting behind earlier speech")
            .ok_or_else(unread)?;
        entries.push((BEHIND.to_owned(), number(behind)?));
    }
    Ok(entries)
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
     [--release | --verbatim-exe <path>] [--reader old|rewrite] [--audible] [--wakers <thread>]... [--stacks <thread>]... \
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
    // stuck putting the focus on the Start button (`books/dev/src/how-to/measuring.md`).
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
    for (file, report) in &reports {
        let output = Command::new(&reader)
            .arg(&trace)
            .args(report)
            .output()
            .map_err(|error| format!("could not run the reader: {error}"))?;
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
    if ok {
        Ok(())
    } else {
        Err(format!("{name} failed; see its log"))
    }
}

/// `cargo xtask trace scenario`'s and `cargo xtask measure`'s run options
/// from `args`, refused when
/// `VERBATIM_E2E_VERBATIM_EXE` was set (`variable_set`), since the command
/// chooses the build itself; when `--verbatim-exe` is combined with
/// `--release`; or when the named build's folder lacks anything a run
/// stages.
fn run_options(args: &[String], variable_set: bool) -> Result<RunOptions, String> {
    if variable_set {
        return Err(VARIABLE_SET.to_owned());
    }
    let release = args.iter().any(|arg| arg == "--release");
    let reader = value(args, "--reader")
        .map(|asked| {
            reader_asked(&asked).ok_or_else(|| format!("--reader {asked}: name old or rewrite"))
        })
        .transpose()?;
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
        let missing = missing_from(folder, reader);
        if !missing.is_empty() {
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
        reader,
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
            "measure_keys_text_box",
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

    #[test]
    fn measure_fails_naming_each_failed_scenario() {
        assert_eq!(
            verdict(&[
                ("measure_a", true),
                ("measure_b", false),
                ("measure_c", false)
            ]),
            Err("failed: measure_b, measure_c".to_owned())
        );
        assert_eq!(verdict(&[("measure_a", true)]), Ok(()));
    }

    fn arguments(list: &[&str]) -> Vec<String> {
        list.iter().map(|&arg| arg.to_owned()).collect()
    }

    #[test]
    fn the_variable_set_is_refused() {
        let result = run_options(&arguments(&["measure_keys_text_box"]), true);
        assert_eq!(result.err(), Some(VARIABLE_SET.to_owned()));
    }

    #[test]
    fn another_build_with_release_is_refused() {
        let args = arguments(&[
            "measure_keys_text_box",
            "--verbatim-exe",
            r"C:\old\verbatim.exe",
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
            "measure_keys_text_box",
            "--verbatim-exe",
            r"no-such-build\verbatim.exe",
        ]);
        let folder = std::env::current_dir()
            .expect("the current folder")
            .join("no-such-build");
        assert_eq!(
            run_options(&args, false).err(),
            Some(format!(
                "{} lacks what a run stages: verbatim.exe, verbatim-outpost.exe, verbatim-listener.exe, verbatim-synth-host.exe, mockapp.exe, text_box_form.exe, forms_password.exe, wpf_password.exe, espeak-ng-data, sounds",
                folder.display()
            ))
        );
    }

    #[test]
    fn a_build_folder_missing_staged_items_is_refused_naming_each() {
        let folder = verbatim_test_temp::TempFolder::new("xtask-perf");
        fs::create_dir(folder.join("sounds")).expect("create the folder");
        fs::write(folder.join("verbatim.exe"), b"").expect("write verbatim.exe");
        fs::write(folder.join("mockapp.exe"), b"").expect("write mockapp.exe");
        let exe = folder.join("verbatim.exe").display().to_string();
        let args = arguments(&["measure_keys_text_box", "--verbatim-exe", &exe]);
        let result = run_options(&args, false);
        assert_eq!(
            result.err(),
            Some(format!(
                "{} lacks what a run stages: verbatim-outpost.exe, verbatim-listener.exe, verbatim-synth-host.exe, text_box_form.exe, forms_password.exe, wpf_password.exe, espeak-ng-data",
                folder.display()
            ))
        );
    }

    /// `--reader rewrite` with another build checks that build's folder
    /// for the rewrite's images, and a reader that is neither is refused.
    #[test]
    fn the_reader_asked_decides_what_a_build_folder_must_hold() {
        let folder = verbatim_test_temp::TempFolder::new("xtask-perf-reader");
        let exe = folder.join("verbatim-guardian.exe").display().to_string();
        let args = arguments(&[
            "measure_keys_text_box",
            "--verbatim-exe",
            &exe,
            "--reader",
            "rewrite",
        ]);
        assert_eq!(
            run_options(&args, false).err(),
            Some(format!(
                "{} lacks what a run stages: verbatim-guardian.exe, verbatim-core-rewrite.exe, verbatim-outpost-rewrite.exe, verbatim-listener-rewrite.exe, verbatim-recorder.exe, verbatim-synth-host.exe, mockapp.exe, text_box_form.exe, forms_password.exe, wpf_password.exe, espeak-ng-data, sounds",
                folder.display()
            ))
        );
        let args = arguments(&["measure_keys_text_box", "--reader", "nvda"]);
        assert_eq!(
            run_options(&args, false).err(),
            Some("--reader nvda: name old or rewrite".to_owned())
        );
        let args = arguments(&["measure_keys_text_box", "--release", "--reader", "rewrite"]);
        let options = run_options(&args, false).expect("the options");
        assert_eq!(options.reader, Some(ReaderChoice::Rewrite));
    }

    /// `entries` with each label owned, in the shape `latency_entries`
    /// answers a line that reads.
    #[expect(clippy::unnecessary_wraps, reason = "the shape it is compared with")]
    fn owned(entries: &[(&str, f64)]) -> Option<Result<Vec<(String, f64)>, String>> {
        let entries = entries
            .iter()
            .map(|(label, figure)| ((*label).to_owned(), *figure));
        Some(Ok(entries.collect()))
    }

    /// An old line's opening gives the totals it has; a count beside a
    /// stage is a figure of its own.
    #[test]
    fn a_coloured_latency_line_reads_as_its_stages_and_counts() {
        let line = "\u{1b}[2m2026-10-13T06:31:21.330982Z\u{1b}[0m \u{1b}[32m INFO\u{1b}[0m \
                    \u{1b}[2mverbatim::latency\u{1b}[0m\u{1b}[2m:\u{1b}[0m 54.9 ms for \"Desktop list\": \
                    0.4 ms to speech. Event: verbatim.exe 0.0, outpost read 19.1 (99 calls). \
                    Speech: to speech 0.4, mixer and device 54.4.";
        assert_eq!(
            latency_entries(line),
            owned(&[
                (TOTAL, 54.9),
                (TO_SPEECH, 0.4),
                ("verbatim.exe", 0.0),
                ("outpost read", 19.1),
                ("outpost read: calls", 99.0),
                ("to speech", 0.4),
                ("mixer and device", 54.4),
            ])
        );
    }

    /// A line closing with the time from the last key reads that time as
    /// its own figure, and leaves the last speech stage as it is, as
    /// `verbatim-app`'s ledger writes it (`latency.rs`, the line's format).
    #[test]
    fn the_last_key_sentence_is_its_own_figure_not_part_of_a_stage() {
        let line = "2026-11-14T05:20:01.150652Z  INFO verbatim::latency: 12.8 ms for \"b\": \
                    4.3 ms to speech and 8.5 ms to sound, not counting 0.0 ms waiting behind \
                    earlier speech. Event: to speech 4.3. Speech: synthesizer request 0.0, \
                    mixer and device 8.2, device clock 9.9. From the last key to speech 4.6, \
                    a key that typed text.";
        assert_eq!(
            latency_entries(line),
            owned(&[
                (TOTAL, 12.8),
                (TO_SPEECH, 4.3),
                (TO_SOUND, 8.5),
                (BEHIND, 0.0),
                (LAST_KEY, 4.6),
                ("to speech", 4.3),
                ("synthesizer request", 0.0),
                ("mixer and device", 8.2),
                ("device clock", 9.9),
            ])
        );
    }

    /// Core's line, with its trace's field after it and its asks counted,
    /// reads to the same totals' labels as the old app's line above.
    #[test]
    fn cores_line_reads_with_its_counts_and_the_old_lines_totals() {
        let line = "2026-12-10T05:20:01.150652Z  INFO verbatim::latency: 12.3 ms for \"Voice combo box\": \
                    9.5 ms to speech and 2.8 ms to sound, not counting 0.0 ms waiting behind earlier \
                    speech. Event: hook to Core 0.1, waiting in Core's queue 0.0, to the readers 0.3 \
                    (1 asks), reads 8.6 (36 calls), back from the readers 0.2, reducer 0.1, to speech \
                    0.2. Speech: synthesis 0.6, leading silence 0.1, mixer and device 2.0. From the \
                    last key to speech 9.5, a key that typed nothing. trace=17";
        assert_eq!(
            latency_entries(line),
            owned(&[
                (TOTAL, 12.3),
                (TO_SPEECH, 9.5),
                (TO_SOUND, 2.8),
                (BEHIND, 0.0),
                (LAST_KEY, 9.5),
                ("hook to Core", 0.1),
                ("waiting in Core's queue", 0.0),
                ("to the readers", 0.3),
                ("to the readers: asks", 1.0),
                ("reads", 8.6),
                ("reads: calls", 36.0),
                ("back from the readers", 0.2),
                ("reducer", 0.1),
                ("to speech", 0.2),
                ("synthesis", 0.6),
                ("leading silence", 0.1),
                ("mixer and device", 2.0),
            ])
        );
        let without_key = "INFO verbatim::latency: 2.0 ms for \"a\": 1.0 ms to speech and 1.0 ms to \
                    sound, not counting 0.0 ms waiting behind earlier speech. Event: reducer 1.0. \
                    Speech: mixer and device 1.0. trace=18";
        assert_eq!(
            latency_entries(without_key),
            owned(&[
                (TOTAL, 2.0),
                (TO_SPEECH, 1.0),
                (TO_SOUND, 1.0),
                (BEHIND, 0.0),
                ("reducer", 1.0),
                ("mixer and device", 1.0),
            ])
        );
    }

    /// A count with a comma in it is no count, and the line reads as
    /// unread rather than as a stage it is not.
    #[test]
    fn a_count_with_a_comma_does_not_read() {
        let line = "INFO verbatim::latency: 3.5 ms for \"a\": 3.5 ms to speech. Event: reads \
                    2.0 (1,036 calls). Speech: .";
        assert_eq!(
            latency_entries(line),
            Some(Err(
                "the count \"1,036 calls\" does not read: invalid digit found in string".to_owned()
            ))
        );
    }

    /// A line whose stage lists are both empty, as a key's own line can be,
    /// still reads its last key's time.
    #[test]
    fn empty_stage_lists_still_read_the_last_key() {
        let line = "INFO verbatim::latency: 3.5 ms for \"a\": 3.5 ms to speech and 0.0 ms \
                    to sound, not counting 0.0 ms waiting behind earlier speech. Event: . \
                    Speech: . From the last key to speech 3.5, a key that typed nothing.";
        assert_eq!(
            latency_entries(line),
            owned(&[
                (TOTAL, 3.5),
                (TO_SPEECH, 3.5),
                (TO_SOUND, 0.0),
                (BEHIND, 0.0),
                (LAST_KEY, 3.5)
            ])
        );
    }

    #[test]
    fn a_line_that_is_not_a_latency_line_reads_as_none() {
        assert_eq!(latency_entries("INFO verbatim: started"), None);
    }
}
