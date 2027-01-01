//! A recording's folder, as the guardian and a launch reach it: each look and each
//! making is a call of `RecordingFolderApi`, written by the recorder it is asked with.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use verbatim_recording::account::{ACCOUNT, Account, Logs, Seal};
use verbatim_recording::copying::{LOGS, Rest, rest_file};
use verbatim_recording::ids::LogId;
use verbatim_recording::recorder::Recorder;
use verbatim_windows_calls::api::passed::RecordingFolderApi;
use verbatim_windows_calls::api::{Live, Misses, Recorded, Told};

/// Why a recording's folder cannot be used.
#[derive(Debug)]
pub enum FolderRefused {
    /// It exists and holds something.
    NotEmpty(PathBuf),
    /// It does not exist, and neither does its parent.
    NoParent(PathBuf),
    /// It could not be read.
    Unread(PathBuf, std::io::Error),
}

impl fmt::Display for FolderRefused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotEmpty(path) => {
                write!(f, "the recording's folder {} is not empty", path.display())
            }
            Self::NoParent(path) => write!(
                f,
                "the recording's folder {} does not exist, and neither does its parent",
                path.display()
            ),
            Self::Unread(path, error) => {
                write!(
                    f,
                    "the recording's folder {} cannot be read: {error}",
                    path.display()
                )
            }
        }
    }
}

/// The calls on a recording's folder, each written by `recorder`.
#[must_use]
pub fn folders(
    recorder: &'static Recorder,
) -> impl RecordingFolderApi<Refused = FolderRefused, Log = OfLog, Account = AccountRead> {
    Recorded::new(Disk, recorder)
}

/// The log a stop is looked for of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OfLog(pub LogId);

impl Told for OfLog {
    fn told(&self) -> serde_json::Value {
        self.0.to_string().into()
    }
}

/// The account that the recording process left in a folder.
#[derive(Debug)]
pub struct AccountRead {
    /// The bytes it was read from.
    bytes: usize,
    /// What it says.
    pub account: Account,
}

/// Its size, and what a stop is answered by: why the folder is not sealed, and each log
/// and part of the video at fault. The rest stays in its file.
impl Told for AccountRead {
    fn told(&self) -> serde_json::Value {
        let logs = match &self.account.logs {
            Logs::Failed(why) => serde_json::json!({ "failed": why }),
            Logs::SealedBefore(_) => "sealed_before".into(),
            Logs::Finished { logs, seal } => {
                let unsealed = match seal {
                    Seal::Sealed(_) => None,
                    Seal::Failed(why) => Some(why),
                };
                let faults = logs.iter().filter_map(|log| {
                    let why = log.fault()?;
                    Some(serde_json::json!({ "log": log.log, "whole": log.whole(), "why": why }))
                });
                let faults: Vec<_> = faults.collect();
                serde_json::json!({ "finished": { "unsealed": unsealed, "faults": faults } })
            }
        };
        let video = self.account.video_faults();
        serde_json::json!({ "bytes": self.bytes, "logs": logs, "video": video })
    }
}

impl Told for FolderRefused {
    fn told(&self) -> serde_json::Value {
        self.to_string().into()
    }
}

/// The live calls.
struct Disk;

impl Misses for Disk {
    type Miss = std::convert::Infallible;
}

impl Live for Disk {}

impl RecordingFolderApi for Disk {
    type Refused = FolderRefused;
    type Log = OfLog;
    type Account = AccountRead;

    fn check(&mut self, folder: PathBuf) -> Result<(), FolderRefused> {
        match std::fs::read_dir(&folder) {
            Ok(mut entries) => match entries.next() {
                None => Ok(()),
                Some(_) => Err(FolderRefused::NotEmpty(folder.clone())),
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                match folder.parent().map(Path::is_dir) {
                    Some(true) => Ok(()),
                    Some(false) | None => Err(FolderRefused::NoParent(folder.clone())),
                }
            }
            Err(error) => Err(FolderRefused::Unread(folder.clone(), error)),
        }
    }

    fn make(&mut self, folder: PathBuf) -> io::Result<()> {
        match std::fs::create_dir(&folder) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            made => made?,
        }
        std::fs::create_dir(folder.join(LOGS))
    }

    fn stop_saved(&mut self, logs: PathBuf, log: OfLog) -> io::Result<bool> {
        logs.join(rest_file(log.0, Rest::Stopped)).try_exists()
    }

    fn account(&mut self, folder: PathBuf) -> io::Result<AccountRead> {
        let read = std::fs::read(folder.join(ACCOUNT))?;
        Ok(AccountRead {
            bytes: read.len(),
            account: serde_json::from_slice(&read)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use verbatim_recording::account::{By, Join, LogOutcome, Outcome, Sealed};
    use verbatim_recording::video::VideoEnd;

    use super::*;

    /// An account's line holds its size and what a stop is answered by, each part once,
    /// and nothing of the logs that are whole; a file that is no account is an error.
    #[test]
    fn an_accounts_line_holds_its_size_and_what_is_decided_by() {
        let folder = verbatim_test_temp::TempFolder::new("account-line");
        let finalized = |log: &str, short: Option<&str>| LogOutcome {
            log: log.to_owned(),
            outcome: Outcome::Finalized {
                short: short.map(str::to_owned),
                before: None,
                startless: false,
                exit: "Code(0)".to_owned(),
            },
        };
        let account = Account {
            by: By::Recorder {
                level: "video".to_owned(),
                capture: Some(VideoEnd::Closed),
            },
            logs: Logs::Finished {
                logs: vec![
                    finalized("guardian", None),
                    finalized("core-1-1", Some("cut")),
                ],
                seal: Seal::Sealed(Sealed::Clean("x".to_owned())),
            },
            video: Join::NoVideo("no ffmpeg".to_owned()),
        };
        let text = serde_json::to_vec(&account).unwrap();
        std::fs::write(folder.join(ACCOUNT), &text).unwrap();
        let read = Disk.account(folder.path().to_owned()).unwrap();
        assert_eq!(read.account, account);
        let line = serde_json::json!({
            "bytes": text.len(),
            "logs": { "finished": {
                "unsealed": null,
                "faults": [{ "log": "core-1-1", "whole": false, "why": "cut" }],
            } },
            "video": [{ "entry": "video.mp4", "why": "no ffmpeg" }],
        });
        assert_eq!(read.told(), line);
        std::fs::write(folder.join(ACCOUNT), b"{").unwrap();
        assert!(Disk.account(folder.path().to_owned()).is_err());
    }

    #[test]
    fn a_folder_is_checked_without_being_made() {
        let base = verbatim_test_temp::TempFolder::new("record-check");
        let check = |folder: &Path| Disk.check(folder.to_owned());
        let missing = base.join("new");
        check(&missing).unwrap();
        assert!(!missing.exists());
        assert!(matches!(
            check(&base.join("no").join("new")),
            Err(FolderRefused::NoParent(_))
        ));
        std::fs::create_dir(&missing).unwrap();
        check(&missing).unwrap();
        std::fs::write(missing.join("x"), b"x").unwrap();
        assert!(matches!(check(&missing), Err(FolderRefused::NotEmpty(_))));
    }
}
