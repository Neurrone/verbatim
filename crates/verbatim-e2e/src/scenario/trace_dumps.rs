//! Verbatim's dumps folder in a run (`docs/design/trace.md`, "4. Dumps" and
//! "5. Load and replay"). Every entry new in it since the run's start is
//! copied into the run's artifacts, under [`ARTIFACTS_FOLDER`], and each
//! fails the run as a crash does, but those of a dump the scenario asked
//! for ([`Asked`]): one its `check dump` asked of the control plane's
//! `DumpRecorder`, as a user's tool asks it, which the reply names, and
//! those its `fault` steps make, the guardian's of the Core it faulted and
//! Core's of the readers it crashed. Each dump `check dump` asked for is
//! replayed once the run's artifacts are collected, by the replay's own
//! checks ([`check_dump`], which `cargo xtask scenario replay <folder>`
//! runs), and fails the run unless they pass from a root part of Core's,
//! holding speech to the run's own.
//!
//! A recorded run writes no dump into the folder: its dumps go into the
//! recording's folder, so only a traced run, `off` or `check dump`'s, adds
//! entries.

use std::io;
use std::path::Path;

use verbatim_control::client::ok_or_error;
use verbatim_control::protocol::{Frame, ReplyPayload, Request};
use verbatim_process::recording::dump::Kind;
use verbatim_recording::dump::owner;
use verbatim_scenario_replay::whole::{DumpChecked, Listed, check_dump};

use super::ScenarioRun;
use crate::agent_client::AgentClient;

/// The guardian's dumps folder, beside its executable
/// (`crates/verbatim-guardian/src/main.rs`, `Options::dumps`).
const DUMPS_FOLDER: &str = "dumps";

/// The folder of a run's artifacts its dumps are copied into.
pub(super) const ARTIFACTS_FOLDER: &str = "dumps";

/// The size of each section a `check dump` run traces a process on, in
/// bytes, which a debug build's parent reads from
/// [`verbatim_process::recording::trace::TEST_RING_BYTES`]: 512 KiB of it
/// the panic slots', leaving a ring of about 256 KiB, against the 64 MiB
/// of normal use. A few caret keys in Notepad wrap Core's ring, so its
/// replay starts at one of its checkpoints, which fall due each half ring.
/// It is also each traced process's commit (Core, the listener and each
/// outpost), resident as it fills.
pub(super) const DUMPED_RING_BYTES: &str = "786432";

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
        match parsed(dump) {
            Some((Kind::Core, pid, _)) => self.cores_faulted.contains(&pid),
            Some((Kind::Trace, pid, reason)) => {
                reason == CRASHED && self.readers_crashed_under.contains(&pid)
            }
            None => false,
        }
    }
}

/// The reason in the name of a dump of a crashed child.
const CRASHED: &str = "crashed";

/// A dump's name, `<kind>-<UTC time>-<pid>-<n>-<reason>`: its kind, its
/// writer's process id, or for the guardian's the dead Core's, and its
/// reason.
fn parsed(dump: &str) -> Option<(Kind, u32, &str)> {
    [Kind::Trace, Kind::Core].into_iter().find_map(|kind| {
        let rest = dump.strip_prefix(kind.prefix())?;
        let mut fields = rest.splitn(4, '-');
        let (_time, pid, _n, reason) = (
            fields.next()?,
            fields.next()?.parse().ok()?,
            fields.next()?,
            fields.next()?,
        );
        Some((kind, pid, reason))
    })
}

/// The dump the dumps folder's entry `entry` belongs to, if it is one's.
fn dump_of(entry: &str) -> Option<&str> {
    [Kind::Trace, Kind::Core]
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
            let whole = !entry.ends_with(verbatim_recording::dump::PART);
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
    /// replay's own checks, printing what each did. Returns a failure for
    /// each that does not pass them, or passes from Core's start or saying
    /// nothing, which holds no checkpoint or no speech to the run's.
    pub(crate) fn replay_asked_dumps(&self, dir: &Path) -> Vec<String> {
        let mut problems = Vec::new();
        for name in &self.asked_dumps {
            let checked = check_dump(&dir.join(ARTIFACTS_FOLDER).join(name));
            if let Ok(DumpChecked {
                base,
                checked:
                    verbatim_scenario_replay::whole::Checked {
                        outcome: Ok(listed),
                        ..
                    },
                not_run: _,
            }) = &checked
            {
                let from = base.map_or_else(
                    || "Core's start".to_owned(),
                    |base| format!("Core's root part at line {base}"),
                );
                println!(
                    "the dump {name} replayed from {from}: {} utterances, Core restored {} times and the readers {}, {} departures, {} excused",
                    listed.utterances,
                    listed.restores.core,
                    listed.restores.readers,
                    listed.departures.len(),
                    listed.excused.len()
                );
            }
            problems.extend(replay_problems(name, checked));
        }
        problems
    }
}

/// The failures of the replay of the dump `name`, `checked`: it did not
/// load or did not pass the replay's checks; or it passed from Core's start,
/// so no checkpoint of Core's was a start point; or the checkpoint check
/// restored Core nowhere; or it held no speech to the run's. Each reader the
/// replay did not run is one too, whatever the rest did: a `check dump`
/// scenario needs every reader its dump holds.
fn replay_problems(name: &str, checked: Result<DumpChecked, String>) -> Vec<String> {
    let checked = match checked {
        Ok(checked) => checked,
        Err(error) => return vec![format!("the dump {name} does not load: {error}")],
    };
    let mut problems: Vec<String> = checked
        .not_run
        .iter()
        .map(|reader| format!("the dump {name} is replayed in part: {reader}"))
        .collect();
    let listed: Listed = match checked.checked.outcome {
        Ok(listed) => listed,
        Err(text) => {
            problems.push(format!(
                "the dump {name} does not replay as the run went:\n{text}"
            ));
            return problems;
        }
    };
    if checked.base.is_none() {
        problems.push(format!(
            "Core's ring did not wrap in the dump {name}, so its replay started at Core's start, at none of its checkpoints"
        ));
    }
    if listed.restores.core == 0 {
        problems.push(format!(
            "the checkpoint check restored Core nowhere in the dump {name}"
        ));
    }
    if listed.utterances == 0 {
        problems.push(format!(
            "the replay of the dump {name} held no speech to the run's"
        ));
    }
    problems
}

#[cfg(test)]
mod tests {
    use std::num::{NonZeroU32, NonZeroU64};

    use verbatim_recording::ids::{LogId, ReaderRole};
    use verbatim_scenario_replay::checks::Restores;
    use verbatim_scenario_replay::dump::{NotRun, WhyNotRun};
    use verbatim_scenario_replay::whole::Checked;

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

    fn passed(base: Option<u64>, core: usize, utterances: usize) -> DumpChecked {
        DumpChecked {
            checked: Checked {
                generation: NonZeroU32::MIN,
                readers: 2,
                outcome: Ok(Listed {
                    departures: Vec::new(),
                    excused: Vec::new(),
                    utterances,
                    restores: Restores { core, readers: 1 },
                }),
            },
            base: base.and_then(NonZeroU64::new),
            not_run: Vec::new(),
        }
    }

    /// A reader the replay did not run fails the dump by name with its
    /// reason, beside what the rest did, passed or not.
    #[test]
    fn a_reader_not_run_fails_a_dump_the_rest_of_which_passes() {
        let reader = LogId::Reader {
            role: ReaderRole::Outpost,
            pid: NonZeroU32::MIN,
            generation: NonZeroU32::MIN,
            peer: NonZeroU64::MIN,
        };
        let mut part = passed(Some(90), 3, 4);
        part.not_run = vec![NotRun {
            reader,
            why: WhyNotRun::NotCopied("access denied".to_owned()),
        }];
        let not_run = format!(
            "the dump d is replayed in part: {reader} was not run: its section was not copied: access denied"
        );
        assert_eq!(replay_problems("d", Ok(part)), [not_run.as_str()]);
        let mut differs = passed(Some(90), 3, 4);
        differs.not_run = vec![NotRun {
            reader,
            why: WhyNotRun::NotCopied("access denied".to_owned()),
        }];
        differs.checked.outcome = Err("utterance 1".to_owned());
        assert_eq!(
            replay_problems("d", Ok(differs)),
            [
                not_run.as_str(),
                "the dump d does not replay as the run went:\nutterance 1"
            ]
        );
    }

    /// A dump the replay passes from a root part of Core's, restoring Core
    /// and saying something, fails nothing; one that does not load or
    /// differs fails with what the replay said; one passed from Core's
    /// start, restoring Core nowhere or saying nothing fails for each.
    #[test]
    fn a_dump_passes_only_from_a_checkpoint_restoring_core_and_saying_something() {
        assert_eq!(
            replay_problems("d", Ok(passed(Some(90), 3, 4))),
            Vec::<String>::new()
        );
        assert_eq!(
            replay_problems("d", Err("no record".to_owned())),
            ["the dump d does not load: no record"]
        );
        let mut differs = passed(Some(90), 3, 4);
        differs.checked.outcome = Err("utterance 1".to_owned());
        assert_eq!(
            replay_problems("d", Ok(differs)),
            ["the dump d does not replay as the run went:\nutterance 1"]
        );
        assert_eq!(
            replay_problems("d", Ok(passed(None, 0, 0))),
            [
                "Core's ring did not wrap in the dump d, so its replay started at Core's start, at none of its checkpoints",
                "the checkpoint check restored Core nowhere in the dump d",
                "the replay of the dump d held no speech to the run's",
            ]
        );
    }
}
