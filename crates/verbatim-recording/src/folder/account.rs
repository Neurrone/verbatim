//! The recording process's account of a folder, `recorder.jsonl`:
//! what it finalized, sealed and
//! joined, written once by the recording process or the finalize command,
//! and read by whoever checks the folder, such as the end-to-end harness.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::ids::LogId;
use crate::video::VideoEnd;

/// The account's file in the recording's folder.
pub const ACCOUNT: &str = "recorder.jsonl";

/// A folder's account.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    /// Who finished the folder.
    pub by: By,
    /// What became of its logs.
    pub logs: Logs,
    /// What became of its video's join.
    pub video: Join,
}

/// Who finished a folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum By {
    /// The recording process, at the end of its run at `level`, with how
    /// the video's capture ended at `video` ("none" at `detailed`).
    Recorder {
        /// The level's name.
        level: String,
        /// How the capture ended.
        capture: Option<VideoEnd>,
    },
    /// The finalize command.
    FinalizeCommand,
}

/// What became of a folder's logs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Logs {
    /// Each log's outcome, and the seal's.
    Finished {
        /// Each log's.
        logs: Vec<LogOutcome>,
        /// The seal's.
        seal: Seal,
    },
    /// An earlier finisher sealed the folder, so no log was read, and what
    /// it had left of the files the database holds was deleted.
    SealedBefore(Sealed),
    /// The folder's logs could not be read or were refused, with why.
    Failed(String),
}

/// What became of one log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogOutcome {
    /// The log's name.
    pub log: String,
    /// What became of it.
    pub outcome: Outcome,
}

/// What became of one log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Finalized, with whether it is whole and its exit.
    Finalized {
        /// Why it ends before its process did; none for a whole one.
        short: Option<String>,
        /// How many lines its process wrote before its recording began in
        /// mid-run; none where it was recorded from its start.
        before: Option<u64>,
        /// Whether no replay can start in it: it lacks its process's start,
        /// and holds no checkpoint one may start at.
        startless: bool,
        /// Its process's exit.
        exit: String,
    },
    /// It holds no line of its own: its process, whose recording began in
    /// mid-run, wrote none after, so how many it wrote before is not known.
    Empty,
    /// It holds no line of its own though its process, whose recording began in
    /// mid-run, may have written some after, with why.
    Lost(String),
    /// It has none: its process, which another log or a file of its names, could
    /// not begin it, or ended before its start was written.
    NotRecorded,
    /// Left unfinalized, with why.
    Left(String),
    /// Could not be read, with why.
    Refused(String),
}

/// What became of the seal.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Seal {
    /// Sealed.
    Sealed(Sealed),
    /// Not sealed, with why.
    Failed(String),
}

/// A sealed folder, whose database is the whole recording.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sealed {
    /// Every file the database at this path holds was deleted.
    Clean(String),
    /// Some of those files could not be deleted.
    FilesLeftOver {
        /// The database's path.
        database: String,
        /// The files.
        files: Vec<LeftOver>,
    },
}

/// A file that a sealed folder's database holds and that could not be
/// deleted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeftOver {
    /// Its path.
    pub file: String,
    /// Why.
    pub why: String,
}

impl Sealed {
    /// The files left over, a problem for each.
    fn problems(&self) -> Vec<String> {
        match self {
            Self::Clean(_) => Vec::new(),
            Self::FilesLeftOver { files, .. } => files
                .iter()
                .map(|LeftOver { file, why }| {
                    format!("the recording was sealed and left over {file}: {why}")
                })
                .collect(),
        }
    }
}

/// What became of the video's join.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Join {
    /// Joined with this many sound files, others skipped.
    Joined {
        /// The sound files joined.
        joined: usize,
        /// What was skipped.
        skipped: Vec<Skipped>,
    },
    /// The join failed, with why.
    Failed {
        /// Why.
        why: String,
        /// What was skipped before.
        skipped: Vec<Skipped>,
    },
    /// No join: there was no video, with why.
    NoVideo(String),
    /// Joined by an earlier finisher.
    JoinedBefore,
    /// No video is made at the `detailed` level.
    NotAtThisLevel,
}

/// A folder entry the join skipped, and why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Skipped {
    /// The entry's name, or how it could not be read.
    pub entry: String,
    /// Why.
    pub why: String,
}

impl LogOutcome {
    /// Whether the log holds all its process wrote while it recorded, though it may be
    /// one no replay can start in, which [`LogOutcome::fault`] names too.
    #[must_use]
    pub const fn whole(&self) -> bool {
        match &self.outcome {
            Outcome::Finalized { short, .. } => short.is_none(),
            Outcome::Empty => true,
            Outcome::Lost(_) | Outcome::NotRecorded | Outcome::Left(_) | Outcome::Refused(_) => {
                false
            }
        }
    }

    /// Why the log is not whole or cannot be replayed; none for one that is and
    /// can.
    #[must_use]
    pub fn fault(&self) -> Option<String> {
        match &self.outcome {
            Outcome::Finalized {
                short, startless, ..
            } => short.clone().or_else(|| {
                startless.then(|| "it holds no checkpoint that a replay may start at".to_owned())
            }),
            Outcome::Empty => Some("it is empty".to_owned()),
            Outcome::Lost(why) => Some(format!("it holds none of its lines: {why}")),
            Outcome::NotRecorded => Some("it was not recorded".to_owned()),
            Outcome::Left(why) => Some(format!("it was left unfinalized: {why}")),
            Outcome::Refused(why) => Some(format!("it was refused: {why}")),
        }
    }
}

impl Account {
    /// Why its `folder` was not sealed, and what seals it; none where it was.
    #[must_use]
    pub fn unsealed(&self, folder: &Path) -> Option<String> {
        match &self.logs {
            Logs::Failed(why)
            | Logs::Finished {
                seal: Seal::Failed(why),
                ..
            } => Some(format!(
                "the recording was not sealed: {why}. {} keeps every file. Once the cause is gone, delete its recorder.jsonl and run verbatim-recorder --finalize on the folder",
                folder.display()
            )),
            Logs::SealedBefore(_)
            | Logs::Finished {
                seal: Seal::Sealed(_),
                ..
            } => None,
        }
    }

    /// What the video lacks, each under a file's name: the video, where it did not
    /// start, ended early or was not joined, and each sound file not in it.
    #[must_use]
    pub fn video_faults(&self) -> Vec<Skipped> {
        let video = |why: String| Skipped {
            entry: "video.mp4".to_owned(),
            why,
        };
        let mut faults = Vec::new();
        if let By::Recorder {
            capture: Some(VideoEnd::Failed(why)),
            ..
        } = &self.by
        {
            faults.push(video(format!("it ends early: {why}")));
        }
        match &self.video {
            Join::Joined { skipped, .. } => faults.extend(skipped.iter().cloned()),
            Join::Failed { why, skipped } => {
                faults.push(video(format!("it was not joined with its sound: {why}")));
                faults.extend(skipped.iter().cloned());
            }
            Join::NoVideo(why) => faults.push(video(why.clone())),
            Join::JoinedBefore | Join::NotAtThisLevel => {}
        }
        faults
    }

    /// What went wrong, for a checker: each log's fault ([`LogOutcome::fault`]), each begun later than the recording, a seal
    /// that failed, a file left over and, at `video`, a join that failed or joined no sound.
    #[must_use]
    pub fn problems(&self, video: bool) -> Vec<String> {
        let mut problems = Vec::new();
        match &self.logs {
            Logs::Failed(why) => {
                problems.push(format!("the recording's logs were not finalized: {why}"));
            }
            Logs::SealedBefore(sealed) => problems.extend(sealed.problems()),
            Logs::Finished { logs, seal } => {
                // One asked for while Verbatim ran begins in the middle of the
                // guardian's log, as only it does.
                let guardian = LogId::Guardian.to_string();
                let asked_for = logs.iter().any(|log| {
                    log.log == guardian
                        && matches!(
                            log.outcome,
                            Outcome::Finalized {
                                before: Some(_),
                                ..
                            }
                        )
                });
                for log in logs {
                    if let Outcome::Finalized {
                        before: Some(before),
                        ..
                    } = log.outcome
                        && !asked_for
                    {
                        let log = &log.log;
                        problems.push(format!("the recording began {before} lines into {log}"));
                    }
                    let fault = log.fault().into_iter();
                    problems.extend(
                        fault.map(|fault| format!("the recording's log of {}: {fault}", log.log)),
                    );
                }
                match seal {
                    Seal::Sealed(sealed) => problems.extend(sealed.problems()),
                    Seal::Failed(why) => {
                        problems.push(format!("the recording was not sealed: {why}"));
                    }
                }
            }
        }
        if video {
            match &self.video {
                Join::Joined { joined: 0, .. } => {
                    problems.push("the recording's video joined no speech".to_owned());
                }
                Join::Joined { .. } => {}
                other @ (Join::Failed { .. }
                | Join::NoVideo(_)
                | Join::JoinedBefore
                | Join::NotAtThisLevel) => {
                    problems.push(format!("the recording's video was not joined: {other:?}"));
                }
            }
        }
        problems
    }
}

#[cfg(test)]
mod tests {
    use super::{Account, By, Join, LeftOver, LogOutcome, Logs, Outcome, Seal, Sealed, Skipped};
    use crate::ids::LogId;
    use crate::video::VideoEnd;

    fn account(outcome: Outcome, seal: Seal, video: Join) -> Account {
        Account {
            by: By::FinalizeCommand,
            logs: Logs::Finished {
                logs: vec![LogOutcome {
                    log: "core-1-1".to_owned(),
                    outcome,
                }],
                seal,
            },
            video,
        }
    }

    /// A video that ended early, was not joined or never started, and each sound
    /// file left out, is named; one joined whole, and none asked for, is not.
    #[test]
    fn the_account_names_what_the_video_lacks() {
        let skipped = || Skipped {
            entry: "speech-core-1-1.wav".to_owned(),
            why: "it holds no audio".to_owned(),
        };
        let joined = |skipped| Join::Joined { joined: 1, skipped };
        let why = || "why".to_owned();
        let failed = Join::Failed {
            why: why(),
            skipped: vec![skipped()],
        };
        let early = VideoEnd::Failed(why());
        let sound = "speech-core-1-1.wav: it holds no audio";
        for (capture, join, named) in [
            (None, Join::NotAtThisLevel, vec![]),
            (Some(VideoEnd::Closed), joined(Vec::new()), vec![]),
            (Some(VideoEnd::Closed), joined(vec![skipped()]), vec![sound]),
            (
                Some(early),
                joined(Vec::new()),
                vec!["video.mp4: it ends early: why"],
            ),
            (
                Some(VideoEnd::Closed),
                failed,
                vec!["video.mp4: it was not joined with its sound: why", sound],
            ),
            (
                Some(VideoEnd::NotStarted(why())),
                Join::NoVideo(why()),
                vec!["video.mp4: why"],
            ),
        ] {
            let account = Account {
                by: By::Recorder {
                    level: "video".to_owned(),
                    capture,
                },
                logs: Logs::Failed(why()),
                video: join,
            };
            let faults = account.video_faults().into_iter();
            let faults: Vec<_> = faults
                .map(|each| format!("{}: {}", each.entry, each.why))
                .collect();
            assert_eq!(faults, named);
        }
    }

    /// A clean account has no problem; a log cut or missing, a log left, a failed seal, a file
    /// left over, a failed join and a join of no speech each are one; and the account reads
    /// back as it was written.
    #[test]
    fn the_account_names_what_went_wrong() {
        let clean = account(
            Outcome::Finalized {
                short: None,
                before: None,
                startless: false,
                exit: "Code(0)".to_owned(),
            },
            Seal::Sealed(Sealed::Clean("x".to_owned())),
            Join::Joined {
                joined: 1,
                skipped: Vec::new(),
            },
        );
        assert_eq!(clean.problems(true), Vec::<String>::new());
        let text = serde_json::to_string(&clean).unwrap();
        assert_eq!(serde_json::from_str::<Account>(&text).unwrap(), clean);
        for (outcome, problem) in [
            (
                Outcome::Finalized {
                    short: Some("early".to_owned()),
                    before: None,
                    startless: true,
                    exit: "Unknown".to_owned(),
                },
                "the recording's log of core-1-1: early",
            ),
            (
                Outcome::Finalized {
                    short: None,
                    before: None,
                    startless: true,
                    exit: "RanOn".to_owned(),
                },
                "the recording's log of core-1-1: it holds no checkpoint that a replay may start at",
            ),
            (
                Outcome::Empty,
                "the recording's log of core-1-1: it is empty",
            ),
            (
                Outcome::Lost("overrun".to_owned()),
                "the recording's log of core-1-1: it holds none of its lines: overrun",
            ),
            (
                Outcome::Finalized {
                    short: None,
                    before: Some(7),
                    startless: false,
                    exit: "Unknown".to_owned(),
                },
                "the recording began 7 lines into core-1-1",
            ),
            (
                Outcome::NotRecorded,
                "the recording's log of core-1-1: it was not recorded",
            ),
        ] {
            let mut lacking = clean.clone();
            let Logs::Finished { logs, .. } = &mut lacking.logs else {
                unreachable!("made finished")
            };
            logs[0].outcome = outcome;
            let whole = ["no checkpoint", "empty", "began 7 lines"];
            let whole = whole.iter().any(|whole| problem.contains(whole));
            assert_eq!(logs[0].whole(), whole, "{problem}");
            assert_eq!(lacking.problems(true), [problem]);
        }
        let mut asked_for = clean.clone();
        let Logs::Finished { logs, .. } = &mut asked_for.logs else {
            unreachable!("made finished")
        };
        let mid_run = |log: LogId| LogOutcome {
            log: log.to_string(),
            outcome: Outcome::Finalized {
                short: None,
                before: Some(7),
                startless: false,
                exit: "RanOn".to_owned(),
            },
        };
        let core = LogId::Core {
            pid: std::num::NonZeroU32::MIN,
            generation: std::num::NonZeroU32::MIN,
        };
        *logs = vec![mid_run(LogId::Guardian), mid_run(core)];
        assert_eq!(asked_for.problems(true), Vec::<String>::new());
        let broken = account(
            Outcome::Left("still ran".to_owned()),
            Seal::Failed("a log was left unfinalized".to_owned()),
            Join::Joined {
                joined: 0,
                skipped: Vec::new(),
            },
        );
        assert_eq!(broken.problems(true).len(), 3);
        assert_eq!(broken.problems(false).len(), 2);
        let unjoined = account(
            Outcome::Refused("unread".to_owned()),
            Seal::Sealed(Sealed::Clean("x".to_owned())),
            Join::Failed {
                why: "ffmpeg".to_owned(),
                skipped: Vec::new(),
            },
        );
        assert_eq!(unjoined.problems(true).len(), 2);
        let mut left_over = clean;
        left_over.logs = Logs::SealedBefore(Sealed::FilesLeftOver {
            database: "x".to_owned(),
            files: vec![LeftOver {
                file: "logs".to_owned(),
                why: "held".to_owned(),
            }],
        });
        assert_eq!(
            left_over.problems(true),
            ["the recording was sealed and left over logs: held"]
        );
    }
}
