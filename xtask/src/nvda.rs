//! `cargo xtask nvda`: the NVDA transcript add-on and its client
//! (`books/dev/src/how-to/nvda.md`).
//!
//! `build` packs `nvda-addon/src` into the committed
//! `nvda-addon/verbatimTranscript.nvda-addon`, and a unit test, so part of
//! `cargo xtask ci`, checks that the committed file is what `build` would
//! write, so the installable
//! add-on never drifts from its source. The package is a zip archive with
//! every entry stored uncompressed, sorted by path, dated 1980-01-01, and
//! with line endings normalized to LF, so the same source gives the same
//! bytes on every machine and checkout.
//!
//! `capture` and `compare` build, start and end their own agent
//! (`crate::agent`) unless `--agent` names one, and refuse an NVDA that is
//! not the build the `nvda` submodule pins.
//!
//! `capture` drives the NVDA running in the agent's session: it runs each
//! step through the agent (a key pressed through real OS input, a program
//! launched, or a window brought to the foreground), waits for NVDA's
//! speech to settle, and prints what NVDA queued for speech after it. With
//! `--verbatim`, it prints what the Verbatim running on this machine queued
//! instead, read from its control pipe, so the same steps give two
//! transcripts that can be compared line by line. With `--json`, every
//! step and entry is printed as one JSON object per line instead, for a
//! script comparing transcripts, since spoken text can hold a line break.
//!
//! `compare` runs one end-to-end scenario in the harness's compare mode
//! (`verbatim_e2e::compare`): its own setup and body against the NVDA
//! running in the agent's session instead of Verbatim, asserting nothing,
//! and prints the report setting what the scenario expects Verbatim to say
//! beside what NVDA said, step by step.
//!
//! The add-on's client itself is `verbatim_e2e::nvda`, shared with the
//! end-to-end harness.

mod capture;
mod package;
mod steps;

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Instant;

use serde_json::{Value, json};

use crate::agent::{self, Agent};
use verbatim_control::client::{Client as ControlClient, ok_or_error};
use verbatim_control::protocol::{Frame, PIPE_NAME, Request};
use verbatim_e2e::agent_client::AgentClient;
use verbatim_e2e::nvda::{Transcript, TranscriptEvent, session_port};
use verbatim_e2e::{artifacts, compare as compare_mode};
use verbatim_model::UtteranceEnding;

use capture::capture;
use package::PACKAGE;
use package::SOURCE_DIR;
use package::build;

/// The image `--front` takes to mean whichever program's window has the
/// title given.
const ANY_IMAGE: &str = "*";

/// Runs `cargo xtask nvda <verb>`.
pub fn run(args: &[String]) -> ExitCode {
    let result = match args.first().map(String::as_str) {
        Some("build") => build(),
        Some("capture") => capture(&args[1..]),
        Some("compare") => compare(&args[1..]),
        _ => {
            eprintln!("usage: cargo xtask nvda <verb>");
            eprintln!("verbs:");
            eprintln!("  build    write {PACKAGE} from {SOURCE_DIR}");
            eprintln!(
                "  capture  [--agent <address>, or one it starts] [--quiet-ms <ms>] [--timeout-ms <ms>] [--verbatim] \
                 [--json] <step>...: run each step through the agent and print what NVDA (or, \
                 with --verbatim, the local Verbatim) speaks after it, as JSON lines with \
                 --json; a step is a key, --launch <program> [--arg <arg>]... (or \
                 --launch-minimized, as the end-to-end harness launches a terminal, or \
                 --launch-without-foreground, as it opens a File Explorer folder), \
                 --wait-file <path>, --front \
                 <image>[=<title>] (* for any image), --await-front <image>=<title> (waits \
                 for that window to take the foreground by itself, shown or not yet \
                 shown, and presses the next keys in it), --batch <key>,<key>... (the \
                 keys in one injection, the window checked once before it), --type <text>, --hold <key> or \
                 --release <key> (a key held down across the steps between them, released \
                 when the capture ends or fails), or --open-menu (opens the local \
                 Verbatim's menu, as a click on its tray icon does); --then before a step \
                 runs it at once after the step before, without waiting for speech to settle"
            );
            eprintln!(
                "  compare  [--agent <address>, or one it starts] [--quiet-ms <ms>] <scenario>: \
                 run an end-to-end scenario against the NVDA running in the agent's session, \
                 asserting nothing, and print what the scenario expects Verbatim to say beside \
                 what NVDA said, step by step: for exploration only, never run in CI, and its \
                 reports never committed or checked (books/dev/src/how-to/nvda.md, \
                 \"Comparing a scenario\")"
            );
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("xtask nvda: {error}");
            ExitCode::FAILURE
        }
    }
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask sits one level below the workspace root")
        .to_path_buf()
}

/// Where `capture` reads speech from.
enum Source {
    /// NVDA's transcript add-on: the connection, the last sequence number
    /// read, and the moment the add-on's clock started.
    Nvda {
        transcript: Transcript,
        last_seq: u64,
        started: Instant,
    },
    /// The local Verbatim's speech subscription, read on a thread of its
    /// own, each frame with the moment it was read, each queued utterance's
    /// text, to name one cut off, and the moment the entries' times count
    /// from.
    Verbatim {
        frames: Receiver<(Instant, io::Result<Frame>)>,
        texts: HashMap<u64, String>,
        started: Instant,
    },
}

impl Source {
    /// NVDA's transcript in the agent's session, once NVDA is found to be
    /// the pinned build.
    fn nvda(agent: &mut AgentClient) -> io::Result<Self> {
        let session_id = agent.session_info()?.session_id;
        let (transcript, hello) = Transcript::connect(session_port(session_id)?)?;
        let started = Instant::now();
        let version = hello["nvda_version"]
            .as_str()
            .unwrap_or("(unknown version)");
        println!("NVDA {version} in session {}", hello["session_id"]);
        require_pinned_nvda(version)?;
        Ok(Self::Nvda {
            transcript,
            last_seq: 0,
            started,
        })
    }

    /// The speech of the Verbatim on this machine.
    fn verbatim() -> io::Result<Self> {
        Self::verbatim_on(PIPE_NAME)
    }

    /// The speech queued from now on by the Verbatim whose control pipe is
    /// `pipe`.
    fn verbatim_on(pipe: &str) -> io::Result<Self> {
        let mut control = ControlClient::connect_pipe_named(pipe)?;
        let started = Instant::now();
        ok_or_error(control.request(Request::SubscribeSpeech)?)?;
        // The first speech subscriber is sent the startup speech kept so
        // far, ahead of this reply; `request` discards it, so that speech
        // from before the capture is not timed as the first step's.
        ok_or_error(control.request(Request::Status)?)?;
        let (sender, frames) = mpsc::channel();
        thread::spawn(move || {
            loop {
                let frame = control.next_frame();
                let failed = frame.is_err();
                if sender.send((Instant::now(), frame)).is_err() || failed {
                    return;
                }
            }
        });
        println!("Verbatim on its control pipe");
        Ok(Self::Verbatim {
            frames,
            texts: HashMap::new(),
            started,
        })
    }

    /// Milliseconds on the clock this source stamps its entries with.
    fn now_ms(&self) -> i64 {
        match self {
            Self::Nvda { started, .. } | Self::Verbatim { started, .. } => {
                millis_between(*started, Instant::now())
            }
        }
    }

    /// The entries recorded since the last call, each with its time on
    /// this source's clock: for Verbatim's, when its frame was read, so that
    /// no time of its run's clock is compared with the one here.
    fn poll(&mut self) -> io::Result<Vec<(i64, Entry)>> {
        match self {
            Self::Nvda {
                transcript,
                last_seq,
                ..
            } => {
                let entries = transcript.entries_after(*last_seq)?;
                entries
                    .into_iter()
                    .map(|entry| {
                        *last_seq = entry.seq;
                        let ms = i64::try_from(entry.ms).map_err(io::Error::other)?;
                        Ok((ms, describe(&entry.event)))
                    })
                    .collect()
            }
            Self::Verbatim {
                frames,
                texts,
                started,
            } => {
                let mut lines = Vec::new();
                while let Ok((read, frame)) = frames.try_recv() {
                    let ms = millis_between(*started, read);
                    match frame? {
                        Frame::Speech {
                            utterance, text, ..
                        } => {
                            texts.insert(utterance.0, text.clone());
                            lines.push((
                                ms,
                                Entry::Speech {
                                    tag: utterance.to_string(),
                                    text,
                                },
                            ));
                        }
                        Frame::SpeechEnded { utterance, ending } => {
                            let text = texts.remove(&utterance.0).unwrap_or_default();
                            let how = match ending {
                                UtteranceEnding::Completed => continue,
                                UtteranceEnding::Cancelled => "cancelled".to_owned(),
                                UtteranceEnding::Failed(why) => format!("failed ({why})"),
                            };
                            lines.push((
                                ms,
                                Entry::Ended {
                                    how,
                                    tag: utterance.to_string(),
                                    text,
                                },
                            ));
                        }
                        Frame::Sound { indication, .. } => {
                            lines.push((ms, Entry::Sound(indication)));
                        }
                        Frame::Reply { .. }
                        | Frame::Error { .. }
                        | Frame::Event { .. }
                        | Frame::SpeechStarted { .. }
                        | Frame::OutpostEnded { .. }
                        | Frame::SpeechPaused { .. } => {}
                    }
                }
                Ok(lines)
            }
        }
    }
}

/// The whole milliseconds from `started` to `at`, which is not before it.
fn millis_between(started: Instant, at: Instant) -> i64 {
    i64::try_from(at.duration_since(started).as_millis()).unwrap_or(i64::MAX)
}

/// What `compare` runs: the scenario, the agent, and the quiet period
/// when one is given.
struct CompareOptions {
    /// The agent to run through, or none for one the command starts.
    agent: Option<String>,
    quiet_ms: Option<u64>,
    scenario: String,
}

fn parse_compare_args(args: &[String]) -> io::Result<CompareOptions> {
    let mut agent = None;
    let mut quiet_ms = None;
    let mut scenario = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = || {
            args.next()
                .ok_or_else(|| io::Error::other(format!("{arg} needs a value")))
        };
        match arg.as_str() {
            "--agent" => agent = Some(value()?.clone()),
            "--quiet-ms" => {
                let text = value()?;
                quiet_ms = Some(text.parse::<u64>().map_err(|_| {
                    io::Error::other(format!("not a number of milliseconds: {text}"))
                })?);
            }
            name if scenario.is_none() && !name.starts_with("--") => {
                scenario = Some(name.to_owned());
            }
            other => return Err(io::Error::other(format!("unexpected argument {other}"))),
        }
    }
    let scenario = scenario.ok_or_else(|| io::Error::other("compare needs the scenario to run"))?;
    Ok(CompareOptions {
        agent,
        quiet_ms,
        scenario,
    })
}

/// Runs `compare`: checks the scenario can be compared and the agent is
/// reachable, deletes the report an earlier run left, runs the scenario's
/// test in compare mode, and prints the report when the run wrote one;
/// otherwise only the error.
fn compare(args: &[String]) -> io::Result<()> {
    let options = parse_compare_args(args)?;
    let def = verbatim_e2e::registry::find(&options.scenario)
        .ok_or_else(|| io::Error::other(format!("no scenario named {:?}", options.scenario)))?;
    if let verbatim_e2e::registry::Compare::Refused(why) = def.compare {
        return Err(io::Error::other(format!(
            "{} cannot be compared with NVDA: {why}",
            def.name
        )));
    }
    // The agent presses the keys and finds NVDA's session, as for a
    // capture, and the NVDA there must be the pinned build.
    let (address, _agent) = agent_for(options.agent.as_deref())?;
    Source::nvda(&mut AgentClient::connect(address.as_str())?)?;
    let report = artifacts::scenario_dir(&artifacts::artifacts_root(), def.name)
        .join(compare_mode::REPORT_FILE_NAME);
    remove_earlier_report(&report)?;
    let mut command = Command::new(env!("CARGO"));
    command
        .args([
            "test",
            "-p",
            "verbatim-e2e",
            "--test",
            "e2e",
            "--",
            "--ignored",
            "--exact",
            def.name,
            "--test-threads=1",
        ])
        .env(verbatim_e2e::ENDPOINT_ENV, &address)
        .env(compare_mode::ENV, def.name)
        .current_dir(workspace_root());
    if let Some(quiet_ms) = options.quiet_ms {
        command.env(compare_mode::QUIET_ENV, quiet_ms.to_string());
    }
    println!(
        "xtask nvda: comparing {} with NVDA; the desktop belongs to it until it ends",
        def.name
    );
    let status = command.status()?;
    if let Ok(text) = fs::read_to_string(&report) {
        println!("\n{}:\n{text}", report.display());
    }
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "the comparison of {} stopped on a harness error ({status})",
            def.name
        )))
    }
}

/// The agent a capture or comparison runs through: the one at `given`,
/// or, with none given, one this command builds and starts, ended when the
/// returned [`Agent`] is dropped.
fn agent_for(given: Option<&str>) -> io::Result<(String, Option<Agent>)> {
    if let Some(address) = given {
        return Ok((address.to_owned(), None));
    }
    let root = workspace_root();
    agent::build(&root).map_err(io::Error::other)?;
    let logs = root.join("target").join("nvda-agent");
    fs::create_dir_all(&logs)?;
    let started = Agent::start(&root, &logs, agent::PORT).map_err(io::Error::other)?;
    Ok((agent::ENDPOINT.to_owned(), Some(started)))
}

/// Fails unless the running NVDA, whose build is `version`, is the build
/// the `nvda` submodule pins ([`verbatim_e2e::compare::submodule_pin`]),
/// since expectations come from captures and ported code from the pinned
/// source, and both must describe one NVDA.
fn require_pinned_nvda(version: &str) -> io::Result<()> {
    match verbatim_e2e::compare::submodule_pin(&workspace_root(), version) {
        (_, Some(true)) => Ok(()),
        (pin, Some(false)) => Err(io::Error::other(format!(
            "the running NVDA is {version}, not the pinned build {pin}; install the pinned build first"
        ))),
        (pin, None) => Err(io::Error::other(format!(
            "the running NVDA's version, {version}, names no build to compare with the pinned {pin}"
        ))),
    }
}

/// Deletes `report`, a comparison's report an earlier run left, if there
/// is one, so it is never printed as this run's.
fn remove_earlier_report(report: &Path) -> io::Result<()> {
    match fs::remove_file(report) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(io::Error::other(format!(
            "could not delete the earlier report {}: {error}",
            report.display()
        ))),
    }
}

/// One thing a transcript records after a step.
#[derive(Debug, PartialEq, Eq)]
enum Entry {
    /// Text queued for speech, tagged with NVDA's priority or Verbatim's
    /// utterance id.
    Speech { tag: String, text: String },
    /// Any other event NVDA records, such as a cancellation, by its name.
    Event(String),
    /// A Verbatim utterance that ended without being heard in full: how it
    /// ended, its id, and its text.
    Ended {
        how: String,
        tag: String,
        text: String,
    },
    /// A sound Verbatim played, by its indication.
    Sound(String),
    /// Something the capture itself has to say about the step.
    Note(String),
}

impl Entry {
    /// The entry as a line for reading.
    fn line(&self) -> String {
        match self {
            Self::Speech { tag, text } => format!("[{tag}] {text}"),
            Self::Event(name) | Self::Note(name) => name.clone(),
            Self::Ended { how, tag, text } => format!("{how} [{tag}] {text}"),
            Self::Sound(indication) => format!("sound: {indication}"),
        }
    }

    /// The entry as one JSON object: the step it follows, its time since
    /// that step was sent (absent for a note), its kind, and its fields.
    fn to_json(&self, step: usize, ms: Option<i64>) -> Value {
        let mut value = match self {
            Self::Speech { tag, text } => json!({"kind": "speech", "tag": tag, "text": text}),
            Self::Event(name) => json!({"kind": "event", "text": name}),
            Self::Ended { how, tag, text } => {
                json!({"kind": "ended", "how": how, "tag": tag, "text": text})
            }
            Self::Sound(indication) => json!({"kind": "sound", "text": indication}),
            Self::Note(note) => json!({"kind": "note", "text": note}),
        };
        value["step"] = json!(step);
        if let Some(ms) = ms {
            value["ms"] = json!(ms);
        }
        value
    }
}

/// The entry for one of the add-on's events: the speech text with its
/// priority, or a cancellation, by its name.
fn describe(event: &TranscriptEvent) -> Entry {
    match event {
        TranscriptEvent::Speech { priority, text } => Entry::Speech {
            tag: priority.clone(),
            text: text.clone(),
        },
        TranscriptEvent::Cancel => Entry::Event("cancel".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use verbatim_control::plane::{Answer, Broadcast, ControlPlane, CoreStatus, Forwarded};
    use verbatim_model::{Pid, UtteranceId};
    use verbatim_protocol::peer::Time;

    use super::*;

    /// The first speech subscriber is sent the startup speech, which a
    /// capture leaves out.
    #[test]
    fn speech_from_before_a_capture_is_left_out() {
        let pipe = format!(r"\\.\pipe\verbatim-xtask-nvda-{}", std::process::id());
        let core = |forwarded| {
            if let Forwarded::Status(reply) = forwarded {
                reply.answer(Answer::Status(CoreStatus {
                    pid: Pid::of::<5>(),
                    version: String::new(),
                    outposts: Vec::new(),
                    ready: true,
                }));
            }
        };
        let plane = ControlPlane::start_on(&pipe, Box::new(core)).expect("the plane starts");
        let says = |utterance, text: &str| {
            let trace = "core-1:1".parse().expect("a trace id");
            let speech = Broadcast::speech(
                UtteranceId(utterance),
                trace,
                text.to_owned(),
                None,
                Time(0),
            );
            plane.inbox().post(speech).expect("posted");
        };
        says(1, "before");
        let source = Source::verbatim_on(&pipe).expect("subscribes");
        says(2, "after");
        let Source::Verbatim { frames, .. } = source else {
            panic!("it reads Verbatim");
        };
        let (_, frame) = frames
            .recv_timeout(Duration::from_secs(10))
            .expect("a frame is read");
        let Ok(Frame::Speech { text, .. }) = frame else {
            panic!("speech, not {frame:?}");
        };
        assert_eq!(text, "after");
    }

    #[test]
    fn an_earlier_report_is_deleted_and_none_is_no_error() {
        let folder = verbatim_test_temp::TempFolder::new("xtask-compare");
        let report = folder.join(compare_mode::REPORT_FILE_NAME);
        fs::write(&report, "an earlier run's report").expect("writes the report");
        remove_earlier_report(&report).expect("deletes it");
        assert!(!report.exists());
        remove_earlier_report(&report).expect("none to delete is no error");
    }

    #[test]
    fn an_entry_reads_the_same_as_a_line_and_as_json() {
        let speech = describe(&TranscriptEvent::Speech {
            priority: "normal".to_owned(),
            text: "a\nb".to_owned(),
        });
        assert_eq!(speech.line(), "[normal] a\nb");
        assert_eq!(
            speech.to_json(3, Some(-5)),
            json!({"kind": "speech", "tag": "normal", "text": "a\nb", "step": 3, "ms": -5})
        );
        assert_eq!(
            describe(&TranscriptEvent::Cancel),
            Entry::Event("cancel".to_owned())
        );
        assert_eq!(
            Entry::Note("late".to_owned()).to_json(0, None),
            json!({"kind": "note", "text": "late", "step": 0})
        );
    }
}
