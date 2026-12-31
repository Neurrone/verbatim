//! A recording's folder, as the guardian and a launch reach it: each look and each
//! making is a call of `RecordingFolderApi`, written by the recorder it is asked with.

use std::io;
use std::path::{Path, PathBuf};

use verbatim_recording::account::ACCOUNT;
use verbatim_recording::copying::{LOGS, stop_saved};
use verbatim_recording::ids::LogId;
use verbatim_recording::recorder::Recorder;
use verbatim_windows_calls::api::passed::RecordingFolderApi;
use verbatim_windows_calls::api::{Live, Misses, Recorded, Told};

use super::args::FolderRefused;

/// The calls on a recording's folder, each written by `recorder`.
#[must_use]
pub fn folders(
    recorder: &'static Recorder,
) -> impl RecordingFolderApi<Refused = FolderRefused, Log = OfLog> {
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
        stop_saved(&logs, log.0)
    }

    fn account(&mut self, folder: PathBuf) -> io::Result<String> {
        std::fs::read_to_string(folder.join(ACCOUNT))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
