//! Host-side artifacts one scenario run leaves behind under
//! [`artifacts_root`]: a [`ScenarioSummary`], and the interleaved
//! [`crate::timeline::Timeline`] and Verbatim's captured stderr log, on
//! every run, pass or fail. See
//! [`crate::scenario::Scenario::collect_run_artifacts`] for the timeline and
//! stderr pair, and [`crate::registry`] for where [`ScenarioSummary::write`]
//! is called.
//!
//! The commands that run scenarios as subprocesses (`cargo xtask e2e`,
//! `demo` and `nvda`) call the same [`artifacts_root`] and
//! [`scenario_dir`] functions a scenario subprocess used, so both sides
//! agree on where a run's artifacts are.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use verbatim_log::{ASSIGNED, Category, ENDED, LOG_ENDS, Line, LineKind};
use verbatim_model::TraceId;

use crate::speech::LatencyRow;

/// Environment variable overriding [`artifacts_root`]'s default. Read by both
/// a scenario subprocess (`crates/verbatim-e2e`) and, when set in the same
/// shell, the xtask command that spawned it (inherited into the subprocesses
/// it spawns), so the two always agree on where artifacts land without any explicit
/// wiring between the two binaries.
pub const ARTIFACTS_DIR_ENV: &str = "VERBATIM_E2E_ARTIFACTS_DIR";

/// File name [`ScenarioSummary::write`] writes, inside [`scenario_dir`].
const SUMMARY_FILE_NAME: &str = "summary.txt";

/// The root directory every scenario's artifacts (summary, timeline and
/// stderr log) are written under:
/// [`ARTIFACTS_DIR_ENV`] when set, otherwise `target/e2e-artifacts` under the
/// workspace root (computed from this crate's own manifest directory, so it
/// does not depend on the caller's working directory — the same pattern
/// [`crate::scenario`]'s own `workspace_root` uses for `target/e2e-stage`).
#[must_use]
pub fn artifacts_root() -> PathBuf {
    resolve_artifacts_root(std::env::var(ARTIFACTS_DIR_ENV).ok())
}

/// The pure resolution logic behind [`artifacts_root`], split out so it can
/// be unit tested without mutating the real process environment:
/// `override_path`, when given, wins outright, otherwise the default under
/// the workspace root.
fn resolve_artifacts_root(override_path: Option<String>) -> PathBuf {
    if let Some(path) = override_path {
        return PathBuf::from(path);
    }
    crate::scenario::workspace_root()
        .join("target")
        .join("e2e-artifacts")
}

/// The directory one scenario's artifacts live under: `root` joined with the
/// scenario's own name, which is also its `#[test]` function name and its
/// name on `cargo xtask e2e` — one identifier used
/// everywhere, per [`crate::registry`]'s own doc comment.
#[must_use]
pub fn scenario_dir(root: &Path, scenario_name: &str) -> PathBuf {
    root.join(scenario_name)
}

/// The one-line-per-fact result of running a single scenario: written by
/// [`ScenarioSummary::write`] at the end of every run (pass or fail), for
/// people and the workflow's summary to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScenarioSummary {
    /// The scenario's name, matching [`crate::registry::ScenarioDef::name`].
    pub name: String,
    /// Whether the scenario (setup, body, teardown, and the final clean
    /// quit) completed without error.
    pub passed: bool,
    /// How many of the run's utterances carry the time of the event behind
    /// them (the startup speech and the desktop's announcement carry none),
    /// the rows of `latency.csv`
    /// ([`crate::speech::SpeechCollector::latency_rows`]), read once
    /// Verbatim has quit. It counts utterances, not traces, so one trace's
    /// several utterances count several times. `None` when the run read no
    /// speech, as in compare mode.
    pub latency_records: Option<usize>,
    /// How many of those utterances started to play, the run's last one
    /// included.
    pub latency_reached_audio: Option<usize>,
    /// The worst event-to-queue latency (milliseconds) across those
    /// utterances, or `None` when there were none. This is the
    /// deterministic pipeline latency — event observed to speech queued —
    /// independent of the synthesizer.
    pub max_event_to_queue_ms: Option<u64>,
    /// The worst event-to-audio latency (milliseconds) across those
    /// utterances that played, or `None` when none did. An utterance's time
    /// to audio includes the time it waited while the speech queued before
    /// it played, so an utterance behind others in one step has a far
    /// larger figure than the first. Under the capture synth's instant sink
    /// this is close to the pipeline latency; under a real synth it
    /// includes synthesis and that waiting, and is the looser end-to-end
    /// smoke number.
    pub max_event_to_audio_ms: Option<u64>,
    /// The outposts that crashed during the run, whether or not its steps
    /// passed ([`crate::scenario::Scenario::outpost_crashes`]), or `None`
    /// when they could not be read. [`ScenarioSummary::new`] leaves it
    /// `None`; the run sets it once Verbatim has exited.
    pub outpost_crashes: Option<Vec<OutpostCrash>>,
    /// What became of each optional utterance the run asserted, in order,
    /// as [`crate::speech::OptionalOutcome`] displays it, such as
    /// `"Working on it..." after keys enter: cut off`.
    /// [`ScenarioSummary::new`] leaves it empty; the run sets it.
    pub optional_utterances: Vec<String>,
}

/// One outpost (a `verbatim-outpost.exe` or `verbatim-listener.exe`
/// process) that crashed during a scenario: it ended on an unhandled
/// exception or a fail-fast, which Windows reports as an abnormal exit or
/// an exit code that is an exception code, and the scenario did not end it
/// on purpose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutpostCrash {
    /// The process id it had.
    pub pid: u32,
    /// Its exit code, which for a crash is the exception code, such as
    /// `0xC0000005` for an access violation or `0xC0000409` for a
    /// fail-fast; `None` when it could not be read.
    pub exit_code: Option<i32>,
    /// Where its crash dump was copied on this machine, or `None` when no
    /// dump of it was written or it could not be copied.
    pub dump: Option<String>,
}

impl std::fmt::Display for OutpostCrash {
    /// `pid 1234, code 0xC0000005, dump <path>`, with `unknown` for an
    /// unread code and `none` for a missing dump: the form a summary line
    /// holds.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "pid {}, code ", self.pid)?;
        match self.exit_code {
            Some(code) => write!(f, "0x{:08X}", u32::from_ne_bytes(code.to_ne_bytes()))?,
            None => f.write_str("unknown")?,
        }
        write!(f, ", dump {}", self.dump.as_deref().unwrap_or("none"))
    }
}

impl ScenarioSummary {
    /// Builds a summary from a scenario's outcome and, when the run read
    /// its speech, the latency rows of every utterance it heard.
    #[must_use]
    pub fn new(name: &str, passed: bool, latency: Option<&[LatencyRow]>) -> Self {
        Self {
            name: name.to_owned(),
            passed,
            latency_records: latency.map(<[LatencyRow]>::len),
            latency_reached_audio: latency.map(|rows| {
                rows.iter()
                    .filter(|row| row.event_to_audio_ms.is_some())
                    .count()
            }),
            max_event_to_queue_ms: latency
                .and_then(|rows| rows.iter().map(|row| row.event_to_queue_ms).max()),
            max_event_to_audio_ms: latency
                .and_then(|rows| rows.iter().filter_map(|row| row.event_to_audio_ms).max()),
            outpost_crashes: None,
            optional_utterances: Vec::new(),
        }
    }

    /// Writes this summary to `dir` (created if missing) as
    /// [`SUMMARY_FILE_NAME`], plain `key: value` lines.
    ///
    /// # Errors
    ///
    /// Returns an error if `dir` cannot be created or the file cannot be
    /// written.
    pub fn write(&self, dir: &Path) -> io::Result<()> {
        fs::create_dir_all(dir)?;
        let mut text = String::new();
        let _ = writeln!(text, "name: {}", self.name);
        let _ = writeln!(
            text,
            "result: {}",
            if self.passed { "pass" } else { "fail" }
        );
        let _ = writeln!(
            text,
            "latency_records: {}",
            format_optional_count(self.latency_records)
        );
        let _ = writeln!(
            text,
            "latency_reached_audio: {}",
            format_optional_count(self.latency_reached_audio)
        );
        let _ = writeln!(
            text,
            "max_event_to_queue_ms: {}",
            format_optional_u64(self.max_event_to_queue_ms)
        );
        let _ = writeln!(
            text,
            "max_event_to_audio_ms: {}",
            format_optional_u64(self.max_event_to_audio_ms)
        );
        match &self.outpost_crashes {
            Some(crashes) => {
                let _ = writeln!(text, "outpost_crashes: {}", crashes.len());
                for crash in crashes {
                    let _ = writeln!(text, "outpost_crash: {crash}");
                }
            }
            None => {
                let _ = writeln!(text, "outpost_crashes: unknown");
            }
        }
        for outcome in &self.optional_utterances {
            let _ = writeln!(text, "optional_utterance: {outcome}");
        }
        fs::write(dir.join(SUMMARY_FILE_NAME), text)
    }
}

/// How many past runs of each scenario [`archive_run`] keeps.
const KEPT_RUNS_PER_SCENARIO: usize = 100;

/// Copies one finished scenario run's artifacts from `dir` into
/// `root\history\<scenario>\<UTC time>-<pass or fail>`, and removes all
/// but the newest [`KEPT_RUNS_PER_SCENARIO`] runs of that scenario. The
/// scenario's own directory under `root` always holds the latest run; the
/// history keeps the earlier ones, so an
/// intermittent failure is still there after later runs pass.
///
/// # Errors
///
/// Returns an error if the history directory cannot be created or a file
/// cannot be copied.
pub fn archive_run(root: &Path, scenario_name: &str, dir: &Path, passed: bool) -> io::Result<()> {
    let runs = root.join("history").join(scenario_name);
    let result = if passed { "pass" } else { "fail" };
    let target = runs.join(format!(
        "{}-{result}",
        utc_stamp(std::time::SystemTime::now())
    ));
    fs::create_dir_all(&target)?;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        // Videos are kept only for the latest run: at most one per scenario.
        let video = entry
            .path()
            .extension()
            .is_some_and(|extension| extension == "mp4");
        if entry.file_type()?.is_file() && !video {
            fs::copy(entry.path(), target.join(entry.file_name()))?;
        }
    }
    let mut kept: Vec<PathBuf> = fs::read_dir(&runs)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    // The names start with the time, so they sort oldest first.
    kept.sort();
    let excess = kept.len().saturating_sub(KEPT_RUNS_PER_SCENARIO);
    for old in &kept[..excess] {
        let _ = fs::remove_dir_all(old);
    }
    Ok(())
}

/// `time` as a sortable UTC timestamp, `2026-10-02T03-04-05.678Z`: hyphens
/// instead of colons, which Windows file names cannot hold.
fn utc_stamp(time: std::time::SystemTime) -> String {
    let since_epoch = time
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let seconds = since_epoch.as_secs();
    let days = i64::try_from(seconds / 86_400).unwrap_or(0);
    let (year, month, day) = civil_from_days(days);
    let of_day = seconds % 86_400;
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}-{:02}-{:02}.{:03}Z",
        of_day / 3600,
        of_day / 60 % 60,
        of_day % 60,
        since_epoch.subsec_millis()
    )
}

/// The date of `time` in UTC, `2026-10-15`, for compare mode's report.
pub(crate) fn utc_date(time: std::time::SystemTime) -> String {
    let seconds = time
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let (year, month, day) = civil_from_days(i64::try_from(seconds / 86_400).unwrap_or(0));
    format!("{year:04}-{month:02}-{day:02}")
}

/// The proleptic Gregorian date `days` after 1970-01-01, by Howard
/// Hinnant's `civil_from_days` algorithm.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = u32::try_from(day_of_year - (153 * month_index + 2) / 5 + 1).unwrap_or(1);
    let month = u32::try_from(if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    })
    .unwrap_or(1);
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// The lines a failure's report shows from the run's logs collected into
/// `dir`, in time order: every line carrying `trace` in Verbatim's
/// captured log and the outposts', listener's and synthesizer host's logs
/// (every `.log` file, [`lines_carrying`]), each prefixed with its file's
/// name.
///
/// # Errors
///
/// Returns an error if `dir` or a file in it cannot be read.
pub fn failure_lines(dir: &Path, trace: Option<TraceId>) -> io::Result<Vec<String>> {
    let mut sources = Vec::new();
    let mut found = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if path.extension().and_then(|extension| extension.to_str()) == Some("log") {
            let text = String::from_utf8_lossy(&fs::read(&path)?).into_owned();
            sources.push((name.to_owned(), text));
        }
    }
    sources.sort();
    if let Some(trace) = trace {
        found.extend(lines_carrying(trace, &sources));
    }
    found.sort_by_key(|(time, order, index, _)| (*time, *order, *index));
    Ok(found.into_iter().map(|(.., line)| line).collect())
}

/// A line found for a failure's report: its time in microseconds, its
/// file's place, its line's place in the file, and its text.
type Found = (Option<u64>, usize, usize, String);

/// Every line of `sources` (each a file's name and text) of `trace`, the
/// trace id each line of the log shows before its message, with its time.
/// Each file's place is its index in `sources`.
fn lines_carrying(trace: TraceId, sources: &[(String, String)]) -> Vec<Found> {
    let trace = trace.to_string();
    let mut found = Vec::new();
    for (order, (name, text)) in sources.iter().enumerate() {
        for (index, line) in text.lines().enumerate() {
            if let Some(read) = Line::parse(line)
                && read.head.trace == Some(&trace)
            {
                let time = parse_utc_us(read.head.time);
                found.push((time, order, index, format!("{name}: {line}")));
            }
        }
    }
    found
}

/// What `trace`, a focus's, is missing from among the logs collected into
/// `dir`: a line of the listener's, one of Core's and the latency record's,
/// each shown with the lines that do carry it; nothing when one search for
/// it finds all three. None is missing every one.
#[must_use]
pub fn untraced(dir: &Path, trace: Option<TraceId>) -> Option<String> {
    let Some(trace) = trace else {
        return Some("check traced: nothing with a trace was said last".to_owned());
    };
    let lines = match failure_lines(dir, Some(trace)) {
        Ok(lines) => lines,
        Err(error) => return Some(format!("check traced: the logs could not be read: {error}")),
    };
    let heads: Vec<_> = lines
        .iter()
        .filter_map(|line| Line::parse(line.split_once(": ")?.1))
        .map(|line| line.head)
        .collect();
    let cores = |latency: bool| {
        heads.iter().any(|head| {
            // Speech's one input and output line is the latency record
            // (`verbatim_log::latency!`).
            let recorded =
                head.kind == LineKind::InputOutput && head.about == Category::Speech.word();
            head.process.starts_with("core-") && recorded == latency
        })
    };
    let missing: Vec<&str> = [
        (
            "the listener's",
            heads.iter().any(|head| head.process == "listener"),
        ),
        ("Core's", cores(false)),
        ("the latency record's", cores(true)),
    ]
    .into_iter()
    .filter_map(|(whose, found)| (!found).then_some(whose))
    .collect();
    (!missing.is_empty()).then(|| {
        format!(
            "check traced: no line of {} carries {trace}; those that do:\n{}",
            missing.join(", "),
            lines.join("\n")
        )
    })
}

/// Every line of the log `text`, a file of Verbatim's named `file`, that
/// states a defect of Verbatim's own, each prefixed with the file's name:
/// a defect's line ([`LineKind::Defect`]), or a panic's, which every
/// process's panic hook writes (`thread '<name>'
/// panicked at <file>:<line>`), since a panic is a defect, caught or not. A
/// run whose logs hold one fails, so a defect does not pass unnoticed
/// behind speech that happened to come out right.
#[must_use]
pub fn defect_lines(file: &str, text: &str) -> Vec<String> {
    lines_where(file, text, |line| match Line::parse(line) {
        Some(read) => read.head.kind == LineKind::Defect,
        None => line.contains("' panicked at "),
    })
}

/// Every line of an outpost's log `text`, a file named `file`, that says
/// the outpost fell back from a remote operation to the classic calls or
/// marked a window for classic reading ([`LineKind::UiaClassicFallback`]),
/// which names the program, its error and the window, prefixed with the
/// file's name. A run whose logs hold one fails, so a fallback does not
/// pass unnoticed behind speech that came out right.
#[must_use]
pub fn fallback_lines(file: &str, text: &str) -> Vec<String> {
    lines_where(file, text, |line| {
        Line::parse(line).is_some_and(|read| read.head.kind == LineKind::UiaClassicFallback)
    })
}

/// Every line of the log `text`, a file of Verbatim's named `file`, that
/// holds `token`, the run's own random text in its documents' and windows'
/// names, at the default level, prefixed with the file's name. A log holds
/// no text a user typed, read or heard at that level
/// (`docs/design/logging-latency.md`, section 3.2), so a run whose logs
/// hold one fails (section 3.6).
#[must_use]
pub fn content_lines(file: &str, text: &str, token: &str) -> Vec<String> {
    lines_where(file, text, |line| {
        line.contains(token)
            && Line::parse(line).is_some_and(|read| read.head.kind.written_at_info())
    })
}

/// What the ends of a launch's processes say against its `logs`, each a
/// file's name and its text: a closing line whose count of lines lost is not
/// zero, and a process that ended deliberately whose log has no closing line
/// for that end (`docs/design/logging-latency.md`, section 3.4): each a line
/// says ended so, and those of `known`, which have no parent to say it. A
/// process ended by force is asked for none.
#[must_use]
pub fn end_problems(logs: &[(String, String)], known: &[&str]) -> Vec<String> {
    let mut problems = Vec::new();
    let mut ended: BTreeMap<&str, usize> = known.iter().map(|process| (*process, 1)).collect();
    let mut closed = BTreeMap::<&str, usize>::new();
    for (file, text) in logs {
        for line in text.lines() {
            let Some(read) = Line::parse(line) else {
                continue;
            };
            if let Some(fields) = read.said.strip_prefix(LOG_ENDS) {
                *closed.entry(read.head.process).or_default() += 1;
                if fields != " dropped=0" {
                    problems.push(format!("a log lost lines: {file}: {line}"));
                }
            } else if let Some(fields) = read.said.strip_prefix(ENDED) {
                match field(fields, "process") {
                    Some(process) => *ended.entry(process).or_default() += 1,
                    None => problems.push(format!("an end names no process: {file}: {line}")),
                }
            }
        }
    }
    for (process, ended) in ended {
        let closed = closed.get(process).copied().unwrap_or_default();
        if closed < ended {
            problems.push(format!(
                "{process} ended deliberately and its log has no closing line, so its last lines are lost (ends: {ended}, closing lines: {closed})"
            ));
        }
    }
    problems
}

/// The processes of a launch known to have ended deliberately though none in
/// its logs says so, having no parent there: the guardian, when its own exit
/// code is `guardian`'s 0, and with it the recording process of a run that
/// `recorded`, which ends once the guardian has.
#[must_use]
pub fn known_ends(guardian: Option<i32>, recorded: bool) -> &'static [&'static str] {
    match (guardian, recorded) {
        (Some(0), true) => &["guardian", "recorder"],
        (Some(0), false) => &["guardian"],
        (Some(_) | None, _) => &[],
    }
}

/// Whether `log`, an outpost's, says it was given the program whose process
/// id is `pid`.
#[must_use]
pub fn assigns(log: &str, pid: u32) -> bool {
    let pid = pid.to_string();
    log.lines().filter_map(Line::parse).any(|read| {
        read.said
            .strip_prefix(ASSIGNED)
            .is_some_and(|fields| field(fields, "pid") == Some(pid.as_str()))
    })
}

/// The value of the field `name` among `fields`, a line's after its
/// message, for a value of one word: the last so named, since the outpost's
/// `exe`, whose name can hold any word, comes before its other fields.
fn field<'a>(fields: &'a str, name: &str) -> Option<&'a str> {
    fields
        .split_whitespace()
        .rev()
        .find_map(|field| field.strip_prefix(name)?.strip_prefix('='))
}

/// The lines of `text`, a file named `file`, that `wanted` takes, each
/// prefixed with the file's name.
fn lines_where(file: &str, text: &str, wanted: impl Fn(&str) -> bool) -> Vec<String> {
    text.lines()
        .filter(|line| wanted(line))
        .map(|line| format!("{file}: {line}"))
        .collect()
}

/// What Verbatim's log `text` says of the native message box titled
/// `title`, in order: "shown" for each line saying it is about to show and
/// "returned" for each saying it returned (`verbatim_gui`'s
/// `log_native_modal`).
#[must_use]
pub fn native_modal_lines(text: &str, title: &str) -> Vec<&'static str> {
    let titled = format!("title=\"{title}\"");
    text.lines()
        .filter(|line| line.contains(&titled))
        .filter_map(|line| {
            if line.contains("a native message box is about to show") {
                Some("shown")
            } else if line.contains("a native message box returned") {
                Some("returned")
            } else {
                None
            }
        })
        .collect()
}

/// `2026-10-09T10:42:19.268605Z` as microseconds since the Unix epoch.
fn parse_utc_us(stamp: &str) -> Option<u64> {
    let stamp = stamp.strip_suffix('Z')?;
    let (date, time) = stamp.split_once('T')?;
    let mut date = date.split('-').map(str::parse::<i64>);
    let (year, month, day) = (date.next()?.ok()?, date.next()?.ok()?, date.next()?.ok()?);
    let (clock, fraction) = time.split_once('.').unwrap_or((time, "0"));
    let mut clock = clock.split(':').map(str::parse::<u64>);
    let (hours, minutes, seconds) = (
        clock.next()?.ok()?,
        clock.next()?.ok()?,
        clock.next()?.ok()?,
    );
    let micros: u64 = format!("{fraction:0<6}").get(..6)?.parse().ok()?;
    let days = u64::try_from(days_from_civil(year, month, day)).ok()?;
    Some((((days * 24 + hours) * 60 + minutes) * 60 + seconds) * 1_000_000 + micros)
}

/// The days from 1970-01-01 to the proleptic Gregorian date given, by
/// Howard Hinnant's `days_from_civil` algorithm, the inverse of
/// [`civil_from_days`].
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let month_index = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn format_optional_count(value: Option<usize>) -> String {
    value.map_or_else(|| "unknown".to_owned(), |count| count.to_string())
}

fn format_optional_u64(value: Option<u64>) -> String {
    value.map_or_else(|| "unknown".to_owned(), |ms| ms.to_string())
}

#[cfg(test)]
mod tests {
    use verbatim_test_temp::TempFolder;

    use super::*;

    /// The lines Verbatim's GUI logs around a native message box are read
    /// by title, in order.
    #[test]
    fn a_native_message_boxs_lines_are_read_by_its_title() {
        let log = "2026-11-21T08:20:25.507447Z core-1 input-output gui [-] a native message box is about to show title=\"Remove Theme\"\n\
                   2026-11-21T08:20:26.000000Z core-1 input-output gui [-] a native message box is about to show title=\"Error\"\n\
                   2026-11-21T08:20:30.675135Z core-1 input-output gui [-] a native message box returned title=\"Remove Theme\" returned_after_ms=5168\n";
        assert_eq!(
            native_modal_lines(log, "Remove Theme"),
            ["shown", "returned"]
        );
        assert_eq!(native_modal_lines(log, "Error"), ["shown"]);
    }

    #[test]
    fn a_failure_shows_its_trace_s_lines_in_time_order() {
        let [trace, other] = ["listener-1.2:1", "listener-1.2:2"]
            .map(|text| text.parse::<TraceId>().expect("a trace id"));
        let dir = temp_dir("failure-lines");
        fs::create_dir_all(&dir).expect("creates the directory");
        // Each line carrying the trace is shown, and the other trace's
        // lines are not.
        fs::write(
            dir.join("verbatim.log"),
            format!(
                "2026-10-09T09:59:55.500000Z core-1 input-output keyboard [{trace}] input\n\
                 2026-10-09T09:59:58.000000Z core-1 input-output keyboard [{other}] input\n\
                 2026-10-09T09:59:58.500000Z core-1 input-output keyboard [{trace}9] input\n"
            ),
        )
        .expect("writes");
        fs::write(
            dir.join("outpost-conhost-7.log"),
            format!("2026-10-09T09:59:58.200000Z outpost-7 debug uia [{trace}] a watch is open\n"),
        )
        .expect("writes");
        fs::write(dir.join("timeline.txt"), format!("trace_id={trace}\n")).expect("writes");

        let lines = failure_lines(&dir, Some(trace)).expect("reads the logs");
        assert_eq!(
            lines,
            [
                format!(
                    "verbatim.log: 2026-10-09T09:59:55.500000Z core-1 input-output keyboard [{trace}] input"
                ),
                format!(
                    "outpost-conhost-7.log: 2026-10-09T09:59:58.200000Z outpost-7 debug uia [{trace}] a watch is open"
                ),
            ]
        );
    }

    /// `check traced` passes when the listener, Core and the latency record
    /// each have a line of the trace, and names each that has none.
    #[test]
    fn a_focus_is_traced_when_each_process_and_the_latency_record_show_it() {
        let trace: TraceId = "listener-1.2:1".parse().expect("a trace id");
        let dir = temp_dir("traced");
        fs::create_dir_all(&dir).expect("creates the directory");
        let time = "2026-10-09T09:59:55.500000Z";
        let write = |name: &str, lines: &[&str]| {
            let lines: Vec<String> = lines
                .iter()
                .map(|head| format!("{time} {head} [{trace}] said\n"))
                .collect();
            fs::write(dir.join(name), lines.concat()).expect("writes");
        };
        write("listener.log", &["listener debug events"]);
        write(
            "verbatim.log",
            &["core-1 debug events", "core-1 input-output speech"],
        );
        assert_eq!(super::untraced(&dir, Some(trace)), None);
        write("listener.log", &[]);
        write("verbatim.log", &["core-1 input-output speech"]);
        let missing = super::untraced(&dir, Some(trace)).expect("two are missing");
        assert!(
            missing.starts_with("check traced: no line of the listener's, Core's carries"),
            "{missing}"
        );
        write("verbatim.log", &["core-1 debug events"]);
        let missing = super::untraced(&dir, Some(trace)).expect("the latency record is missing");
        assert!(
            missing.contains("the latency record's carries"),
            "{missing}"
        );
        assert!(super::untraced(&dir, None).is_some());
    }

    #[test]
    fn a_utc_stamp_names_the_date_and_time() {
        let time = std::time::UNIX_EPOCH + std::time::Duration::from_millis(1_790_907_458_585);
        assert_eq!(utc_stamp(time), "2026-10-02T02-17-38.585Z");
        assert_eq!(utc_stamp(std::time::UNIX_EPOCH), "1970-01-01T00-00-00.000Z");
    }

    #[test]
    fn archiving_keeps_each_run_and_only_the_newest_hundred() {
        let root = TempFolder::new("e2e-archive");
        let dir = root.join("demo");
        fs::create_dir_all(&dir).expect("creates the scenario directory");
        fs::write(dir.join("summary.txt"), "name: demo").expect("writes");
        let runs = root.join("history").join("demo");
        for old in 0..KEPT_RUNS_PER_SCENARIO {
            fs::create_dir_all(runs.join(format!("2000-01-01T00-00-{old:02}.000Z-pass")))
                .expect("creates an old run");
        }

        archive_run(&root, "demo", &dir, false).expect("archives");

        let names: Vec<String> = fs::read_dir(&runs)
            .expect("lists")
            .map(|entry| {
                entry
                    .expect("entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(names.len(), KEPT_RUNS_PER_SCENARIO);
        assert!(!names.contains(&"2000-01-01T00-00-00.000Z-pass".to_owned()));
        let newest = names
            .iter()
            .find(|name| name.ends_with("-fail"))
            .expect("the new run is kept");
        assert!(runs.join(newest).join("summary.txt").exists());
    }

    fn temp_dir(name: &str) -> TempFolder {
        TempFolder::new(&format!("e2e-artifacts-{name}"))
    }

    #[test]
    fn summary_round_trips_its_outpost_crashes() {
        let dir = temp_dir("round-trip-crashes");
        let mut summary = ScenarioSummary::new("conhost_leave_flood", false, None);
        summary.outpost_crashes = Some(vec![
            OutpostCrash {
                pid: 1234,
                exit_code: Some(i32::from_ne_bytes(0xC000_0005_u32.to_ne_bytes())),
                dump: Some(r"C:\artifacts\verbatim-outpost.exe.1234.dmp".to_owned()),
            },
            OutpostCrash {
                pid: 5678,
                exit_code: None,
                dump: None,
            },
        ]);
        summary.write(&dir).expect("writes the summary");

        let text = fs::read_to_string(dir.join(SUMMARY_FILE_NAME)).expect("reads the file");
        assert!(text.ends_with(concat!(
            "outpost_crashes: 2\n",
            r"outpost_crash: pid 1234, code 0xC0000005, dump C:\artifacts\verbatim-outpost.exe.1234.dmp",
            "\noutpost_crash: pid 5678, code unknown, dump none\n",
        )));
    }

    #[test]
    fn summary_round_trips_its_optional_utterances() {
        let dir = temp_dir("round-trip-optional");
        let mut summary = ScenarioSummary::new("explorer_folder_window", true, None);
        summary.optional_utterances = vec![
            "\"Working on it...\" after keys enter: cut off".to_owned(),
            "\"Working on it...\" after keys enter: absent".to_owned(),
        ];
        summary.write(&dir).expect("writes the summary");

        let text = fs::read_to_string(dir.join(SUMMARY_FILE_NAME)).expect("reads the file");
        assert!(text.ends_with(concat!(
            "optional_utterance: \"Working on it...\" after keys enter: cut off\n",
            "optional_utterance: \"Working on it...\" after keys enter: absent\n",
        )));
    }

    #[test]
    fn new_counts_reached_audio_among_the_records() {
        let records = sample_records();
        let summary = ScenarioSummary::new("scenario", true, Some(&records));
        assert_eq!(summary.latency_records, Some(3));
        assert_eq!(summary.latency_reached_audio, Some(2));
    }

    fn sample_records() -> Vec<LatencyRow> {
        vec![
            latency_row(Some(10)),
            latency_row(Some(20)),
            latency_row(None),
        ]
    }

    fn latency_row(event_to_audio_ms: Option<u64>) -> LatencyRow {
        LatencyRow {
            step: None,
            text: "OK button".to_owned(),
            event_to_queue_ms: 5,
            event_to_audio_ms,
        }
    }

    /// A defect and a panic are found, and a line of another kind is not,
    /// even one that names a defect's word in its text.
    #[test]
    fn a_log_s_defect_lines_are_found_with_their_file_and_nothing_else() {
        let defect = "2026-11-17T10:48:11.261423Z core-1 defect processes [-] an answer did not decode as its request's reply, the reader's fault number=request 4";
        let panic = "thread 'worker' panicked at crates/verbatim-live/src/reader/shell.rs:10:5:";
        let others = [
            "2026-11-17T10:48:12.000000Z outpost-7 warning processes [-] the target application's exit is not watched",
            "2026-11-17T10:48:13.000000Z core-1 input-output keyboard [7] input kb:NVDA+t",
            "2026-11-17T10:48:13.000000Z outpost-7 error uia [-] a message naming defect in its text",
        ];
        let log = [others[0], defect, others[1], panic, others[2]].join("\n");
        assert_eq!(
            defect_lines("verbatim.log", &log),
            [
                format!("verbatim.log: {defect}"),
                format!("verbatim.log: {panic}")
            ]
        );
        assert_eq!(
            defect_lines("verbatim.log", &others.join("\n")),
            Vec::<String>::new()
        );
    }

    /// The fallback lines of an outpost's log are found: a program's, and a
    /// window's marked for classic reading. A defect, a warning, and a line
    /// naming the word in its text are none.
    #[test]
    fn an_outpost_log_s_fallback_lines_are_found_with_their_file_and_nothing_else() {
        let program = "2026-11-21T08:14:52.466965Z outpost-4 uia-classic-fallback uia [-] a remote operation failed; read the classic way window=Some(393818) error=Catastrophic failure (0x8000FFFF)";
        let marked = "2026-11-21T08:14:52.467000Z outpost-4 uia-classic-fallback uia [-] a window is marked for classic reading window=393818";
        let log = [
            program,
            marked,
            "2026-11-21T08:14:52.468000Z outpost-4 defect uia [-] an answer did not decode as its request's reply",
            "2026-11-21T08:14:52.469000Z outpost-4 warning uia [-] the target application's exit is not watched",
            "2026-11-21T08:14:52.470000Z outpost-4 warning uia [-] a message naming uia-classic-fallback in its text",
        ]
        .join("\n");
        assert_eq!(
            fallback_lines("outpost-4.log", &log),
            [
                format!("outpost-4.log: {program}"),
                format!("outpost-4.log: {marked}")
            ]
        );
    }

    /// A log at `name` of the lines `said`, each as `process` writes it.
    fn log_of(name: &str, said: &[(&str, &str)]) -> (String, String) {
        let lines: Vec<String> = said
            .iter()
            .map(|(process, said)| {
                format!("2026-12-17T09:52:33.611204Z {process} info processes [-] {said}\n")
            })
            .collect();
        (name.to_owned(), lines.concat())
    }

    /// A launch each of whose deliberate ends has its closing line has no
    /// problem, a process ended by force among them: the host here, which
    /// no line says ended, and an outpost Core ended.
    #[test]
    fn a_launch_whose_logs_are_closed_has_no_end_problem() {
        let logs = [
            log_of(
                "verbatim.log",
                &[
                    ("core-1", "a process ended deliberately process=listener"),
                    (
                        "core-1",
                        "Core decided decision=Exited(PeerGeneration(RequestNumber(9)), EndedByCore)",
                    ),
                    ("core-1", "the log ends dropped=0"),
                    ("guardian", "a process ended deliberately process=core-1"),
                    ("guardian", "the log ends dropped=0"),
                    ("recorder", "the log ends dropped=0"),
                ],
            ),
            log_of("listener.log", &[("listener", "the log ends dropped=0")]),
            log_of("outpost-9.log", &[("outpost-9", "reading")]),
            log_of("synth-espeak.log", &[("synth-espeak", "ready")]),
        ];
        for recorded in [false, true] {
            let known = known_ends(Some(0), recorded);
            assert_eq!(end_problems(&logs, known), Vec::<String>::new());
        }
    }

    /// The guardian and the recording process lose every line they queued
    /// last, so nothing in the log says they ended: the harness requires
    /// their closing lines from the guardian's exit code, and none of a
    /// guardian ended by force.
    #[test]
    fn a_guardian_and_a_recorder_with_no_closing_lines_are_problems() {
        let logs = [log_of(
            "verbatim.log",
            &[("guardian", "Core started pid=4")],
        )];
        let missing = |process: &str| {
            format!(
                "{process} ended deliberately and its log has no closing line, so its last lines are lost (ends: 1, closing lines: 0)"
            )
        };
        assert_eq!(
            end_problems(&logs, known_ends(Some(0), true)),
            [missing("guardian"), missing("recorder")]
        );
        assert_eq!(
            end_problems(&logs, known_ends(Some(0), false)),
            [missing("guardian")]
        );
        for forced in [Some(1), None] {
            assert_eq!(
                end_problems(&logs, known_ends(forced, true)),
                Vec::<String>::new()
            );
        }
    }

    /// Lines lost fail a run, and so does a deliberate end with no closing
    /// line, counted for a name two processes had in turn.
    #[test]
    fn a_log_that_lost_lines_or_was_not_closed_is_a_problem() {
        let logs = [
            log_of(
                "verbatim.log",
                &[
                    ("core-1", "a process ended deliberately process=listener"),
                    ("core-1", "a process ended deliberately process=listener"),
                    ("core-1", "a process ended deliberately process=outpost-3"),
                    ("core-1", "the log ends dropped=0"),
                ],
            ),
            log_of("listener.log", &[("listener", "the log ends dropped=0")]),
            log_of("outpost-3.log", &[("outpost-3", "the log ends dropped=12")]),
        ];
        assert_eq!(
            end_problems(&logs, &[]),
            [
                "a log lost lines: outpost-3.log: 2026-12-17T09:52:33.611204Z outpost-3 info processes [-] the log ends dropped=12",
                "listener ended deliberately and its log has no closing line, so its last lines are lost (ends: 2, closing lines: 1)",
            ]
        );
    }

    /// An outpost is told by the program its log says it has.
    #[test]
    fn an_outpost_is_told_by_the_program_it_was_given() {
        let (_, log) = log_of(
            "outpost-7.log",
            &[(
                "outpost-7",
                "the outpost has its program exe=\"a pid=134 b.exe\" pid=29864 created=134",
            )],
        );
        assert!(assigns(&log, 29864));
        assert!(!assigns(&log, 2986));
        assert!(!assigns(&log, 129_864));
        assert!(!assigns(&log, 134));
        let (_, spare) = log_of("outpost-9.log", &[("outpost-9", "started pid=29864")]);
        assert!(!assigns(&spare, 29864));
    }

    /// The run's own text in a line written at the default level is found,
    /// and the same text in spoken text and routine detail is not.
    #[test]
    fn the_run_s_own_text_is_found_in_a_line_of_the_default_level() {
        let title = "verbatim-e2e-dialog_in_notepad-mxpybwaz";
        let line = |word: &str| {
            format!("2026-12-17T09:52:33.611204Z core-1 {word} speech [-] about \"{title}\"")
        };
        let log = LineKind::ALL.map(|kind| line(kind.word())).join("\n");
        assert_eq!(
            content_lines("verbatim.log", &log, "mxpybwaz"),
            ["defect", "error", "warning", "info"]
                .map(|word| format!("verbatim.log: {}", line(word)))
        );
        assert_eq!(
            content_lines("verbatim.log", &log, "another"),
            Vec::<String>::new()
        );
    }
}
