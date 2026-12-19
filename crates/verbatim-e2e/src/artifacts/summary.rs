//! What a run's speech and outposts came to, as files: its summary,
//! `summary.txt`, and its latency report, `latency.csv`.

use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::Path;

use verbatim_model::Tenths;

use crate::speech::{AfterEvent, LatencyRow, micros_backwards};

/// File name [`ScenarioSummary::write`] writes, inside [`scenario_dir`](super::scenario_dir).
const SUMMARY_FILE_NAME: &str = "summary.txt";

/// How a run ended, as its summary's `result:` line says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunResult {
    /// Every step held to its snapshot, and nothing after the body failed.
    Pass,
    /// A local-only scenario with no snapshot ran every step and nothing
    /// failed, but nothing it said was held to anything: a measurement, or
    /// a scenario whose snapshot is still to be accepted. Neither a pass
    /// nor a failure.
    NoSnapshot,
    /// The run failed; the first line of its first error.
    Fail {
        /// That line.
        first_error: String,
    },
}

impl RunResult {
    /// The word a summary and a batch line give it.
    #[must_use]
    pub fn word(&self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::NoSnapshot => "no snapshot",
            Self::Fail { .. } => "fail",
        }
    }

    /// The failure of `message`, by its first line that says anything.
    #[must_use]
    pub fn failed(message: &str) -> Self {
        let first = message.lines().find(|line| !line.trim().is_empty());
        Self::Fail {
            first_error: first.unwrap_or("(no message)").trim().to_owned(),
        }
    }
}

/// The result `summary.txt` in `dir` records, or `None` when the run wrote
/// none, as a run that failed to start does.
#[must_use]
pub fn read_result(dir: &Path) -> Option<RunResult> {
    let text = fs::read_to_string(dir.join(SUMMARY_FILE_NAME)).ok()?;
    let field = |name: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix(": "))
    };
    match field("result")? {
        "pass" => Some(RunResult::Pass),
        "no snapshot" => Some(RunResult::NoSnapshot),
        "fail" => Some(RunResult::Fail {
            first_error: field("first_error").unwrap_or("(none recorded)").to_owned(),
        }),
        _ => None,
    }
}

/// The one-line-per-fact result of running a single scenario: written by
/// [`ScenarioSummary::write`] at the end of every run (pass or fail), for
/// people and the workflow's summary to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScenarioSummary {
    /// The scenario's name, matching [`crate::registry::ScenarioDef::name`].
    pub name: String,
    /// How the scenario (setup, body, teardown, and the final clean quit)
    /// ended.
    pub result: RunResult,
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
    /// The worst event-to-queue latency (microseconds, shown as
    /// milliseconds to a tenth) across those utterances, or `None` when
    /// there were none. This is the deterministic pipeline latency — event
    /// observed to speech queued — independent of the synthesizer.
    pub max_event_to_queue_us: Option<u64>,
    /// The worst event-to-audio latency (microseconds, shown as
    /// milliseconds to a tenth) across those
    /// utterances that played, or `None` when none did. An utterance's time
    /// to audio includes the time it waited while the speech queued before
    /// it played, so an utterance behind others in one step has a far
    /// larger figure than the first. Under the capture synth's instant sink
    /// this is close to the pipeline latency; under a real synth it
    /// includes synthesis and that waiting, and is the looser end-to-end
    /// smoke number.
    pub max_event_to_audio_us: Option<u64>,
    /// How many of those utterances were stamped as queued or played before
    /// their event, a defect of Verbatim's: such a time is in neither
    /// maximum.
    pub latency_out_of_order: Option<usize>,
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

/// The latency report, `latency.csv`: one line per utterance that carries
/// the time of the event behind it, with the step it answered, each time
/// in milliseconds to a tenth.
pub(crate) fn latency_csv(rows: &[LatencyRow]) -> String {
    let quote = |text: &str| format!("\"{}\"", text.replace('"', "\"\""));
    let time = |after: AfterEvent| match after {
        Ok(us) => Tenths(us).to_string(),
        Err(stamps) => format!("out of order by {} ms", Tenths(micros_backwards(stamps))),
    };
    let mut csv = String::from("step,utterance,event_to_queue_ms,event_to_audio_ms\n");
    for row in rows {
        let _ = writeln!(
            csv,
            "{},{},{},{}",
            quote(row.step.as_deref().unwrap_or("")),
            quote(&row.text),
            time(row.event_to_queue_us),
            row.event_to_audio_us.map_or_else(String::new, time)
        );
    }
    csv
}

impl ScenarioSummary {
    /// Builds a summary from a scenario's outcome and, when the run read
    /// its speech, the latency rows of every utterance it heard.
    #[must_use]
    pub fn new(name: &str, result: RunResult, latency: Option<&[LatencyRow]>) -> Self {
        Self {
            name: name.to_owned(),
            result,
            latency_records: latency.map(<[LatencyRow]>::len),
            latency_reached_audio: latency.map(|rows| {
                rows.iter()
                    .filter(|row| row.event_to_audio_us.is_some())
                    .count()
            }),
            max_event_to_queue_us: latency.and_then(|rows| {
                rows.iter()
                    .filter_map(|row| row.event_to_queue_us.ok())
                    .max()
            }),
            max_event_to_audio_us: latency.and_then(|rows| {
                rows.iter()
                    .filter_map(|row| row.event_to_audio_us?.ok())
                    .max()
            }),
            latency_out_of_order: latency.map(|rows| {
                rows.iter()
                    .filter(|row| {
                        row.event_to_queue_us.is_err()
                            || row.event_to_audio_us.is_some_and(|audio| audio.is_err())
                    })
                    .count()
            }),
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
        let _ = writeln!(text, "result: {}", self.result.word());
        if let RunResult::Fail { first_error } = &self.result {
            let _ = writeln!(text, "first_error: {first_error}");
        }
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
            format_optional_tenths(self.max_event_to_queue_us)
        );
        let _ = writeln!(
            text,
            "max_event_to_audio_ms: {}",
            format_optional_tenths(self.max_event_to_audio_us)
        );
        let _ = writeln!(
            text,
            "latency_out_of_order: {}",
            format_optional_count(self.latency_out_of_order)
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

fn format_optional_count(value: Option<usize>) -> String {
    value.map_or_else(|| "unknown".to_owned(), |count| count.to_string())
}

/// Microseconds as milliseconds to a tenth, or `unknown`.
fn format_optional_tenths(value: Option<u64>) -> String {
    value.map_or_else(|| "unknown".to_owned(), |us| Tenths(us).to_string())
}

#[cfg(test)]
mod tests {
    use verbatim_protocol::peer::{Backwards, Time};
    use verbatim_test_temp::TempFolder;

    use super::*;

    #[test]
    fn summary_round_trips_its_outpost_crashes() {
        let dir = TempFolder::new("e2e-artifacts-round-trip-crashes");
        let mut summary = ScenarioSummary::new("conhost_leave_flood", RunResult::failed("x"), None);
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
        let dir = TempFolder::new("e2e-artifacts-round-trip-optional");
        let mut summary = ScenarioSummary::new("explorer_folder_window", RunResult::Pass, None);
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
    fn each_result_reads_back_with_a_failures_first_line() {
        let dir = TempFolder::new("e2e-artifacts-round-trip-result");
        assert_eq!(read_result(&dir), None);
        let failed = RunResult::failed("\nstep 1: press a: until caret 3\nmore detail\n");
        assert_eq!(
            failed,
            RunResult::Fail {
                first_error: "step 1: press a: until caret 3".to_owned()
            }
        );
        for result in [RunResult::Pass, RunResult::NoSnapshot, failed] {
            ScenarioSummary::new("scenario", result.clone(), None)
                .write(&dir)
                .expect("writes the summary");
            assert_eq!(read_result(&dir), Some(result));
        }
    }

    #[test]
    fn new_counts_reached_audio_among_the_records() {
        let records = sample_records();
        let summary = ScenarioSummary::new("scenario", RunResult::Pass, Some(&records));
        assert_eq!(summary.latency_records, Some(3));
        assert_eq!(summary.latency_reached_audio, Some(2));
    }

    fn sample_records() -> Vec<LatencyRow> {
        vec![
            latency_row(Some(10_000)),
            latency_row(Some(20_000)),
            latency_row(None),
        ]
    }

    fn latency_row(event_to_audio_us: Option<u64>) -> LatencyRow {
        LatencyRow {
            step: None,
            text: "OK button".to_owned(),
            event_to_queue_us: Ok(5_040),
            event_to_audio_us: event_to_audio_us.map(Ok),
        }
    }

    /// A time out of order is said in the report and counted in the
    /// summary, and is in no maximum; every time reads as milliseconds to a
    /// tenth, though the rows hold microseconds.
    #[test]
    fn a_time_out_of_order_is_reported_as_one() {
        let row = LatencyRow {
            step: Some("keys enter".to_owned()),
            event_to_queue_us: Err(Backwards {
                earlier: Time(2_250),
                later: Time(1_000),
            }),
            ..latency_row(Some(20_460))
        };
        let rows = [row, latency_row(None)];
        assert_eq!(
            latency_csv(&rows),
            "step,utterance,event_to_queue_ms,event_to_audio_ms\n\
             \"keys enter\",\"OK button\",out of order by 1.3 ms,20.5\n\
             \"\",\"OK button\",5.0,\n"
        );
        let summary = ScenarioSummary::new("scenario", RunResult::Pass, Some(&rows));
        assert_eq!(summary.latency_out_of_order, Some(1));
        assert_eq!(summary.max_event_to_queue_us, Some(5_040));
        assert_eq!(summary.max_event_to_audio_us, Some(20_460));
        let dir = TempFolder::new("e2e-artifacts-latency-maxima");
        summary.write(&dir).expect("writes the summary");
        let text = fs::read_to_string(dir.join(SUMMARY_FILE_NAME)).expect("reads the file");
        assert!(
            text.contains("max_event_to_queue_ms: 5.0\nmax_event_to_audio_ms: 20.5\n"),
            "{text}"
        );
    }
}
