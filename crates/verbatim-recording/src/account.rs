//! The recording process's account of a folder, `recorder.jsonl`:
//! what it finalized, sealed and
//! joined, written once by the recording process or the finalize command,
//! and read by whoever checks the folder, such as the end-to-end harness.

use serde::{Deserialize, Serialize};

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
        capture: Option<String>,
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
        /// Its process's exit.
        exit: String,
    },
    /// It holds no line of its own: its process, whose recording began in
    /// mid-run, wrote none after, so how many it wrote before is not known.
    Empty,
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

impl Account {
    /// What went wrong, for a checker: each log short, begun in mid-run, empty, missing, left or refused, a seal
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
                for log in logs {
                    match &log.outcome {
                        Outcome::Finalized { short, before, .. } => {
                            // Every recording so far is asked for at its
                            // processes' start.
                            problems.extend(before.map(|before| {
                                format!("the recording began {before} lines into {}", log.log)
                            }));
                            problems.extend(
                                short
                                    .as_ref()
                                    .map(|why| format!("the recording cut {}: {why}", log.log)),
                            );
                        }
                        Outcome::Empty => {
                            problems.push(format!("the recording's log of {} is empty", log.log));
                        }
                        Outcome::NotRecorded => {
                            problems.push(format!("the recording holds no log of {}", log.log));
                        }
                        Outcome::Left(why) => {
                            problems
                                .push(format!("the recording left {} unfinalized: {why}", log.log));
                        }
                        Outcome::Refused(why) => {
                            problems.push(format!("the recording refused {}: {why}", log.log));
                        }
                    }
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
    use super::{Account, By, Join, LeftOver, LogOutcome, Logs, Outcome, Seal, Sealed};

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

    /// A clean account has no problem; a log cut or missing, a log left, a failed seal, a file
    /// left over, a failed join and a join of no speech each are one; and the account reads
    /// back as it was written.
    #[test]
    fn the_account_names_what_went_wrong() {
        let clean = account(
            Outcome::Finalized {
                short: None,
                before: None,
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
                    exit: "Unknown".to_owned(),
                },
                "the recording cut core-1-1: early",
            ),
            (
                Outcome::Finalized {
                    short: None,
                    before: Some(7),
                    exit: "Unknown".to_owned(),
                },
                "the recording began 7 lines into core-1-1",
            ),
            (Outcome::Empty, "the recording's log of core-1-1 is empty"),
            (
                Outcome::NotRecorded,
                "the recording holds no log of core-1-1",
            ),
        ] {
            let mut lacking = clean.clone();
            let Logs::Finished { logs, .. } = &mut lacking.logs else {
                unreachable!("made finished")
            };
            logs[0].outcome = outcome;
            assert_eq!(lacking.problems(true), [problem]);
        }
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
