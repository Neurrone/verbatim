//! Verbatim's dumps folder in a run
//! (`books/dev/src/explanation/design/dumps.md`, "Dumps" and "Replaying a
//! dump"). Every entry new in it since the run's start is copied into the run's
//! artifacts, under [`ARTIFACTS_FOLDER`], and each fails the run as a crash
//! does, but those of a dump the scenario asked for ([`Asked`]): one its `check
//! dump` asked of the control plane's `DumpRecorder`, as a user's tool asks it,
//! which the reply names, and those its `fault` steps make, the guardian's of
//! the Core it faulted and Core's of the readers it crashed. Each dump `check
//! dump` asked for is replayed once the run's artifacts are collected, by the
//! replay's program, run with `--check-dump` within [`REPLAY_LIMIT`]
//! (`crates/verbatim-scenario-replay/src/main.rs`), and fails the run unless
//! that passes. It is a program, not a library this crate links, so that xtask,
//! which links this crate, builds none of Core.
//!
//! A recorded run writes no dump into the folder: its dumps go into the
//! recording's folder, so only a traced run, `off` or `check dump`'s, adds
//! entries.

use std::io::{self, Read as _};
use std::os::windows::process::CommandExt as _;
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use verbatim_control::client::ok_or_error;
use verbatim_control::protocol::{Frame, ReplyPayload, Request};
use verbatim_recording::dump::{DumpName, Kind, PART, owner};
use verbatim_recording::extra::DumpReason;

use super::ScenarioRun;
use super::images::dump_replay_path;
use crate::agent_client::AgentClient;

/// The guardian's dumps folder, beside its executable
/// (`crates/verbatim-guardian/src/main.rs`, `Options::dumps`).
const DUMPS_FOLDER: &str = "dumps";

/// The folder of a run's artifacts its dumps are copied into.
pub(super) const ARTIFACTS_FOLDER: &str = "dumps";

/// The sizes of the sections a `check dump` run traces Core and each reader
/// on, in bytes, which a debug build's parent reads from
/// [`verbatim_process::recording::trace::TEST_RING_BYTES`]: 512 KiB of each
/// the panic slots', leaving Core a ring of about 768 KiB and a reader one of
/// about 256 KiB, against the 64 MiB of normal use. The text box's outpost
/// wraps its ring, and Core its own, so both replay from a checkpoint.
///
/// The replay starts at Core's oldest checkpoint still whole in the ring, and
/// the scenario asks for speech after it. The newest may fall after the last
/// key's speech, so the ring must then hold the one before it too. That one
/// starts half a ring and its own length earlier, so half of Core's ring must
/// hold two checkpoints and what Core writes after its last speech, about
/// 45 KiB. A checkpoint holds every installed rule, and so grows with them, since
/// a scenario runs with those that ship: this ring does for one of up to about
/// 165 KiB, where one was 112 KB (2026-12-31).
///
/// Each section is also its process's commit, resident as it fills.
pub(super) const DUMPED_RING_BYTES: &str = "1310720,786432";

/// How long the replay of one dump may take, about ten times the 0.9 to 2.5
/// seconds it does in a debug build: a bound on a hang, as of a job of Core's
/// that goes on for ever without waiting.
const REPLAY_LIMIT: Duration = Duration::from_secs(20);

/// The dumps a scenario asked for.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Asked {
    /// Those `DumpRecorder` answered, by name.
    pub(super) named: Vec<String>,
    /// The process ids of the Cores a `fault` step ended, whose dumps the
    /// guardian writes.
    pub(super) cores_faulted: Vec<u32>,
    /// The process ids of the Cores whose readers a `fault` step crashed,
    /// each of which writes a dump of its readers' crash.
    pub(super) readers_crashed_under: Vec<u32>,
}

impl Asked {
    /// Whether the dump named `dump` is one the scenario asked for.
    fn holds(&self, dump: &str) -> bool {
        if self.named.iter().any(|named| named == dump) {
            return true;
        }
        let Some(name) = DumpName::parse(dump) else {
            return false;
        };
        match name.kind {
            Kind::Core => self.cores_faulted.contains(&name.pid),
            Kind::Trace => {
                name.reason == DumpReason::Crashed.word()
                    && self.readers_crashed_under.contains(&name.pid)
            }
        }
    }
}

/// The dump the dumps folder's entry `entry` belongs to, if it is one's.
fn dump_of(entry: &str) -> Option<&str> {
    Kind::ALL
        .into_iter()
        .find_map(|kind| owner(entry, kind.prefix()))
}

/// The entries of `after` that `before` lacks, each with whether it belongs
/// to a dump `asked` holds: none else is the scenario's, a part left
/// unfinished nor an entry of no dump.
fn new_entries<'a>(before: &[String], after: &'a [String], asked: &Asked) -> Vec<(&'a str, bool)> {
    after
        .iter()
        .filter(|entry| !before.contains(entry))
        .map(|entry| {
            let whole = !entry.ends_with(PART);
            let ours = whole && dump_of(entry).is_some_and(|dump| asked.holds(dump));
            (entry.as_str(), ours)
        })
        .collect()
}

/// The entries of a dumps folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Entries {
    /// Its files' names.
    files: Vec<String>,
    /// Its folders' names.
    folders: Vec<String>,
}

impl Entries {
    /// Every entry's name.
    fn names(&self) -> Vec<String> {
        self.files.iter().chain(&self.folders).cloned().collect()
    }
}

/// The entries of the dumps folder in `run_dir`; none where it is not there
/// yet, as before a run's first dump.
///
/// # Errors
///
/// The agent cannot list them.
pub(super) fn dumps_folder_entries(agent: &mut AgentClient, run_dir: &str) -> io::Result<Entries> {
    let folders = agent.list_folders(run_dir)?;
    if !folders
        .iter()
        .any(|name| name.eq_ignore_ascii_case(DUMPS_FOLDER))
    {
        return Ok(Entries::default());
    }
    let folder = format!(r"{run_dir}\{DUMPS_FOLDER}");
    Ok(Entries {
        files: agent.list_files(&folder)?,
        folders: agent.list_folders(&folder)?,
    })
}

impl ScenarioRun {
    /// Asks Verbatim for a dump through its control plane's `DumpRecorder`,
    /// as `verbatim-inspect dump-recorder` does, which the scenario then
    /// names as its own, and gives the dump's name.
    ///
    /// # Errors
    ///
    /// The request fails, or is answered with no dump in Verbatim's dumps
    /// folder, as a recorded run answers with its recording's folder.
    pub(crate) fn ask_dump(&mut self) -> io::Result<String> {
        let folder = format!(r"{}\{DUMPS_FOLDER}", self.run_dir);
        let control = self.control_client("ask for a dump (check dump)")?;
        let path = match ok_or_error(control.request(Request::DumpRecorder)?)? {
            Frame::Reply {
                payload: ReplyPayload::DumpRecorder { path },
                ..
            } => path,
            other @ (Frame::Reply { .. }
            | Frame::Error { .. }
            | Frame::JobStarted { .. }
            | Frame::SpeechQueued { .. }
            | Frame::SpeechStarted { .. }
            | Frame::SpeechEnded { .. }
            | Frame::OutpostEnded { .. }
            | Frame::Sound { .. }
            | Frame::SpeechPaused { .. }) => {
                return Err(io::Error::other(format!(
                    "unexpected reply to DumpRecorder: {other:?}"
                )));
            }
        };
        let name = match path.rsplit_once('\\') {
            Some((parent, name)) if parent.eq_ignore_ascii_case(&folder) => name.to_owned(),
            _ => {
                return Err(io::Error::other(format!(
                    "DumpRecorder answered {path}, which is no dump in {folder}"
                )));
            }
        };
        self.timeline.push_action("check", &format!("dump {name}"));
        self.asked_dumps.push(name.clone());
        Ok(name)
    }

    /// What the scenario asked of the dumps folder.
    fn asked(&self) -> Asked {
        Asked {
            named: self.asked_dumps.clone(),
            cores_faulted: self
                .restarts
                .iter()
                .map(super::restart::Restart::faulted)
                .collect(),
            readers_crashed_under: self
                .reader_crashes
                .iter()
                .map(super::reader_crash::ReaderCrashed::core_pid)
                .collect(),
        }
    }

    /// Copies each entry new in Verbatim's dumps folder since the run's
    /// start into `dir`'s [`ARTIFACTS_FOLDER`], once Verbatim has exited.
    /// Returns a failure for each the scenario did not ask for, and for each
    /// that could not be listed or copied; nothing in NVDA's reference run.
    pub(super) fn collect_trace_dumps(&mut self, dir: &Path) -> Vec<String> {
        let Some(before) = self.trace_dumps_before.as_ref().map(Entries::names) else {
            return Vec::new();
        };
        let after = match dumps_folder_entries(&mut self.agent, &self.run_dir) {
            Ok(after) => after,
            Err(error) => {
                return vec![format!(
                    "could not list Verbatim's dumps folder at the end of the run: {error}"
                )];
            }
        };
        let asked = self.asked();
        let into = dir.join(ARTIFACTS_FOLDER);
        let mut problems = Vec::new();
        let names = after.names();
        for (entry, ours) in new_entries(&before, &names, &asked) {
            let folder = after.folders.iter().any(|name| name == entry);
            let copied = self.copy_dumps_entry(entry, folder, &into);
            if !ours {
                problems.push(format!(
                    "Verbatim wrote a dump the scenario did not ask for: {entry}, copied into {}",
                    into.display()
                ));
            }
            if let Err(error) = copied {
                problems.push(format!(
                    "could not copy the dumps folder's {entry}: {error}"
                ));
            }
        }
        problems
    }

    /// Copies the dumps folder's `entry`, a dump's folder of files where
    /// `folder` holds, or a file, into `into`.
    fn copy_dumps_entry(&mut self, entry: &str, folder: bool, into: &Path) -> io::Result<()> {
        std::fs::create_dir_all(into)?;
        let remote = format!(r"{}\{DUMPS_FOLDER}\{entry}", self.run_dir);
        if !folder {
            return self.agent.copy_file(&remote, &into.join(entry));
        }
        let folder = into.join(entry);
        std::fs::create_dir_all(&folder)?;
        for name in self.agent.list_files(&remote)? {
            self.agent
                .copy_file(&format!(r"{remote}\{name}"), &folder.join(&name))?;
        }
        Ok(())
    }

    /// Replays each dump `check dump` asked for, copied into `dir`'s
    /// [`ARTIFACTS_FOLDER`] ([`ScenarioRun::collect_trace_dumps`]), by the
    /// replay's program, printing what each said. Returns a failure for
    /// each that did not pass, or had not ended at [`REPLAY_LIMIT`].
    pub(crate) fn replay_asked_dumps(&self, dir: &Path) -> Vec<String> {
        let mut problems = Vec::new();
        for name in &self.asked_dumps {
            let mut replay = Command::new(dump_replay_path());
            replay
                .creation_flags(crate::CREATE_NO_WINDOW)
                .arg("--check-dump")
                .arg(dir.join(ARTIFACTS_FOLDER).join(name))
                .stdin(Stdio::null());
            let ran = run_within(replay, REPLAY_LIMIT);
            if let Ok(Ran { said, .. }) = &ran {
                println!("the replay of the dump {name}:\n{said}");
            }
            problems.extend(replay_problem(name, ran));
        }
        problems
    }
}

/// A program run to its end or to a limit.
#[derive(Debug)]
struct Ran {
    /// How it ended; none where it had not at the limit, and was ended.
    ended: Option<ExitStatus>,
    /// What it wrote to its standard output and error, in order.
    said: String,
}

/// Runs `command`, ending the program where it has not ended itself within
/// `limit`.
///
/// # Errors
///
/// It could not be started, read or ended.
fn run_within(mut command: Command, limit: Duration) -> io::Result<Ran> {
    let (mut output, input) = io::pipe()?;
    command.stdout(input.try_clone()?).stderr(input);
    let mut child = command.spawn()?;
    // The program alone then holds the pipe's other end, so that its end is
    // the output's.
    drop(command);
    let (send, read) = mpsc::channel();
    thread::spawn(move || {
        let mut said = Vec::new();
        let read = output.read_to_end(&mut said).map(|_| said);
        // Nobody waits for it where the program could not be ended.
        let _ = send.send(read);
    });
    let gone = |error| io::Error::other(format!("its output's reader ended: {error}"));
    let (said, hung) = match read.recv_timeout(limit) {
        Ok(said) => (said, false),
        Err(mpsc::RecvTimeoutError::Timeout) => {
            child.kill()?;
            (read.recv().map_err(gone)?, true)
        }
        Err(error @ mpsc::RecvTimeoutError::Disconnected) => {
            return Err(io::Error::other(error));
        }
    };
    let status = child.wait()?;
    Ok(Ran {
        ended: (!hung).then_some(status),
        said: String::from_utf8_lossy(&said?).into_owned(),
    })
}

/// The failure of the replay of the dump `name`, `ran`, with all it said,
/// which names each check that failed; none where it passed.
fn replay_problem(name: &str, ran: io::Result<Ran>) -> Option<String> {
    match ran {
        Ok(Ran {
            ended: Some(status),
            ..
        }) if status.success() => None,
        Ok(Ran {
            ended: Some(status),
            said,
        }) => Some(format!(
            "the replay of the dump {name} failed ({status}):\n{said}"
        )),
        Ok(Ran { ended: None, said }) => Some(format!(
            "the replay of the dump {name} hung: it had not ended after {} s, and was ended, having said:\n{said}",
            REPLAY_LIMIT.as_secs()
        )),
        Err(error) => Some(format!(
            "the replay of the dump {name} could not be run: {error}"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASKED: &str = "trace-20261222T100000.000Z-40-0-asked";

    fn entries(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    /// Only the entries new since the start are judged, and of those only
    /// the entries of a dump the scenario asked for are its own: by the
    /// name `DumpRecorder` gave, its minidump and panicking input beside it
    /// among them; the guardian's of a Core a fault ended; and Core's of a
    /// crash of its readers. A part, another Core's dump, another reason
    /// and an entry of no dump are not.
    #[test]
    fn only_a_dump_the_scenario_asked_for_is_its_own() {
        let asked = Asked {
            named: entries(&[ASKED]),
            cores_faulted: vec![7],
            readers_crashed_under: vec![8],
        };
        let before = entries(&["trace-20261221T000000.000Z-40-0-asked"]);
        let after = entries(&[
            "trace-20261221T000000.000Z-40-0-asked",
            ASKED,
            &format!("{ASKED}.dmp"),
            &format!("{ASKED}-panicking-input-core-1-1-9.jsonl"),
            "core-20261222T100001.000Z-7-0-crash",
            "core-20261222T100001.000Z-7-0-crash.dmp",
            "trace-20261222T100002.000Z-8-1-crashed",
            "trace-20261222T100003.000Z-8-2-ended-by-core",
            "core-20261222T100004.000Z-9-0-crash",
            "trace-20261222T100005.000Z-40-3-asked",
            &format!("{ASKED}x.part"),
            "notes.txt",
        ]);
        let judged = new_entries(&before, &after, &asked);
        let ours: Vec<&str> = judged
            .iter()
            .filter(|(_, ours)| *ours)
            .map(|(entry, _)| *entry)
            .collect();
        let not: Vec<&str> = judged
            .iter()
            .filter(|(_, ours)| !*ours)
            .map(|(entry, _)| *entry)
            .collect();
        assert_eq!(
            ours,
            [
                ASKED,
                &format!("{ASKED}.dmp"),
                &format!("{ASKED}-panicking-input-core-1-1-9.jsonl"),
                "core-20261222T100001.000Z-7-0-crash",
                "core-20261222T100001.000Z-7-0-crash.dmp",
                "trace-20261222T100002.000Z-8-1-crashed",
            ]
        );
        assert_eq!(
            not,
            [
                "trace-20261222T100003.000Z-8-2-ended-by-core",
                "core-20261222T100004.000Z-9-0-crash",
                "trace-20261222T100005.000Z-40-3-asked",
                &format!("{ASKED}x.part"),
                "notes.txt",
            ]
        );
        assert!(
            new_entries(&before, &after, &Asked::default())
                .iter()
                .skip(1)
                .all(|(_, ours)| !*ours)
        );
    }

    /// `cmd.exe` running `script`.
    fn cmd(script: &str) -> Command {
        let mut command = Command::new("cmd.exe");
        command
            .creation_flags(crate::CREATE_NO_WINDOW)
            .args(["/d", "/c", script])
            .stdin(Stdio::null());
        command
    }

    /// A replay that passed is no failure, and one that failed is one with
    /// its status and all it said, on either stream.
    #[test]
    fn a_replay_that_fails_fails_the_run_with_what_it_said() {
        let run = |script| run_within(cmd(script), REPLAY_LIMIT);
        assert_eq!(replay_problem("d", run("echo same speech")), None);
        let problem = replay_problem("d", run("echo a reader& echo a panic 1>&2& exit 3"));
        let problem = problem.expect("a failure");
        for part in ["the dump d failed", "code: 3", "a reader", "a panic"] {
            assert!(problem.contains(part), "{part}: {problem}");
        }
        let missing = run_within(Command::new("no-such-program.exe"), REPLAY_LIMIT);
        let problem = replay_problem("d", missing).expect("a failure");
        assert!(problem.contains("could not be run"), "{problem}");
    }

    /// A replay that never ends is ended at the limit, and fails the run
    /// naming the dump whose replay hung. The program here waits for input
    /// that never comes, so only its being ended lets the run return, and a
    /// limit of no time is passed whatever the machine's load.
    #[test]
    fn a_replay_that_never_ends_is_ended_and_named() {
        let (input, _held) = io::pipe().unwrap();
        let mut waits = Command::new("sort.exe");
        waits.creation_flags(crate::CREATE_NO_WINDOW).stdin(input);
        let ran = run_within(waits, Duration::ZERO).unwrap();
        assert!(ran.ended.is_none(), "{ran:?}");
        let problem = replay_problem("d", Ok(ran)).expect("a failure");
        assert!(problem.contains("the dump d hung"), "{problem}");
    }
}
