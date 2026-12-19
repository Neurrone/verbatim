//! The recording process's account of a folder, `recorder.jsonl`
//! (`books/dev/src/explanation/design/recording.md`, "The recording process"): what it finalized, sealed and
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
    /// Finalized, with how and its exit.
    Finalized {
        /// How finalizing ended.
        how: String,
        /// Its process's exit.
        exit: String,
    },
    /// Left unfinalized, with why.
    Left(String),
    /// Could not be read, with why.
    Refused(String),
}

/// What became of the seal.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Seal {
    /// Sealed, at this path.
    Sealed(String),
    /// Not sealed, with why.
    Failed(String),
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
    /// What went wrong, for a checker: each log left or refused, a seal
    /// that failed and, at `video`, a join that failed or joined no sound.
    #[must_use]
    pub fn problems(&self, video: bool) -> Vec<String> {
        let mut problems = Vec::new();
        match &self.logs {
            Logs::Failed(why) => {
                problems.push(format!("the recording's logs were not finalized: {why}"));
            }
            Logs::Finished { logs, seal } => {
                for log in logs {
                    match &log.outcome {
                        Outcome::Finalized { .. } => {}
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
                    Seal::Sealed(_) => {}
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
    use super::{Account, By, Join, LogOutcome, Logs, Outcome, Seal};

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

    /// A clean account has no problem; a log left, a failed seal, a failed
    /// join and a join of no speech each are one; and the account reads
    /// back as it was written.
    #[test]
    fn the_account_names_what_went_wrong() {
        let clean = account(
            Outcome::Finalized {
                how: "Finalized".to_owned(),
                exit: "Code(0)".to_owned(),
            },
            Seal::Sealed("x".to_owned()),
            Join::Joined {
                joined: 1,
                skipped: Vec::new(),
            },
        );
        assert_eq!(clean.problems(true), Vec::<String>::new());
        let text = serde_json::to_string(&clean).unwrap();
        assert_eq!(serde_json::from_str::<Account>(&text).unwrap(), clean);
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
            Seal::Sealed("x".to_owned()),
            Join::Failed {
                why: "ffmpeg".to_owned(),
                skipped: Vec::new(),
            },
        );
        assert_eq!(unjoined.problems(true).len(), 2);
    }
}
