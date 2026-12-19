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
//! `capture` builds, starts and ends its own agent
//! (`crate::agent`) unless `--agent` names one, and refuse an NVDA that is
//! not the build the `nvda` submodule pins.
//!
//! `capture` drives the NVDA running in the agent's session: it runs each
//! step through the agent (a key pressed through real OS input, a program
//! launched, or a window brought to the foreground), waits for NVDA's
//! speech to settle, and prints what NVDA queued for speech after it. With
//! `--json`, every
//! step and entry is printed as one JSON object per line instead, for a
//! script reading the transcript, since spoken text can hold a line break.
//!
//! The add-on's client itself is `verbatim_e2e::nvda`, shared with the
//! end-to-end harness.

mod capture;
mod package;
mod steps;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use serde_json::{Value, json};

use crate::agent::{self, Agent};
use verbatim_e2e::agent_client::AgentClient;
use verbatim_e2e::nvda::{Transcript, TranscriptEvent, session_port};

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
        _ => {
            eprintln!("usage: cargo xtask nvda <verb>");
            eprintln!("verbs:");
            eprintln!("  build    write {PACKAGE} from {SOURCE_DIR}");
            eprintln!(
                "  capture  [--agent <address>, or one it starts] [--quiet-ms <ms>] [--timeout-ms <ms>] \
                 [--json] <step>...: run each step through the agent and print what NVDA \
                 speaks after it, as JSON lines with --json; a step is a key, --launch <program> [--arg <arg>]... (or \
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

/// Where `capture` reads speech from: NVDA's transcript add-on, the last
/// sequence number read, and the moment the add-on's clock started.
struct Source {
    transcript: Transcript,
    last_seq: u64,
    started: Instant,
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
        Ok(Self {
            transcript,
            last_seq: 0,
            started,
        })
    }

    /// Milliseconds on the clock this source stamps its entries with.
    fn now_ms(&self) -> i64 {
        millis_between(self.started, Instant::now())
    }

    /// The entries recorded since the last call, each with its time on
    /// the add-on's clock.
    fn poll(&mut self) -> io::Result<Vec<(i64, Entry)>> {
        let entries = self.transcript.entries_after(self.last_seq)?;
        entries
            .into_iter()
            .map(|entry| {
                self.last_seq = entry.seq;
                let ms = i64::try_from(entry.ms).map_err(io::Error::other)?;
                Ok((ms, describe(&entry.event)))
            })
            .collect()
    }
}

/// The whole milliseconds from `started` to `at`, which is not before it.
fn millis_between(started: Instant, at: Instant) -> i64 {
    i64::try_from(at.duration_since(started).as_millis()).unwrap_or(i64::MAX)
}

/// The agent a capture runs through: the one at `given`,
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
/// the `nvda` submodule pins ([`verbatim_e2e::nvda_pin::submodule_pin`]),
/// since expectations come from captures and ported code from the pinned
/// source, and both must describe one NVDA.
fn require_pinned_nvda(version: &str) -> io::Result<()> {
    match verbatim_e2e::nvda_pin::submodule_pin(&workspace_root(), version) {
        (_, Some(true)) => Ok(()),
        (pin, Some(false)) => Err(io::Error::other(format!(
            "the running NVDA is {version}, not the pinned build {pin}; install the pinned build first"
        ))),
        (pin, None) => Err(io::Error::other(format!(
            "the running NVDA's version, {version}, names no build to compare with the pinned {pin}"
        ))),
    }
}

/// One thing a transcript records after a step.
#[derive(Debug, PartialEq, Eq)]
enum Entry {
    /// Text queued for speech, tagged with NVDA's priority.
    Speech { tag: String, text: String },
    /// Any other event NVDA records, such as a cancellation, by its name.
    Event(String),
    /// Something the capture itself has to say about the step.
    Note(String),
}

impl Entry {
    /// The entry as a line for reading.
    fn line(&self) -> String {
        match self {
            Self::Speech { tag, text } => format!("[{tag}] {text}"),
            Self::Event(name) | Self::Note(name) => name.clone(),
        }
    }

    /// The entry as one JSON object: the step it follows, its time since
    /// that step was sent (absent for a note), its kind, and its fields.
    fn to_json(&self, step: usize, ms: Option<i64>) -> Value {
        let mut value = match self {
            Self::Speech { tag, text } => json!({"kind": "speech", "tag": tag, "text": text}),
            Self::Event(name) => json!({"kind": "event", "text": name}),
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
    use super::*;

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
