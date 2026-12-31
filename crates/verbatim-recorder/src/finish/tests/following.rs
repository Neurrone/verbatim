//! Folders whose logs are read while they grow.

use std::path::{Path, PathBuf};

use verbatim_recording::load::Log;
use verbatim_recording_db::{DATABASE_PART, FolderState};
use verbatim_test_temp::TempFolder;
use verbatim_win32::token::Token;

use super::{copied, created, each_kind, logs};
use crate::finish::{By, Following, GuardianExit, Join, Running, finalize_command, finish};

/// `folder`, begun to be followed.
fn followed(folder: &TempFolder) -> Following {
    let Ok(FolderState::Unsealed(unsealed)) = FolderState::of(folder.path()) else {
        panic!("it is not sealed");
    };
    Following::begin(unsealed)
}

/// Finishes `following`, of `folder`: what became of it, its account and, where it was
/// sealed, its logs, the time their last lines were written left out.
fn finished(folder: &TempFolder, following: Option<Following>) -> (Result<(), String>, Vec<Log>) {
    let done = match following {
        None => finalize_command(folder.path()),
        Some(following) => {
            let token = Token::take(&folder.path().join("recorder.jsonl.part"), false).unwrap();
            let ready = following.finish(&GuardianExit::NotHeld, Running::Stopped);
            finish(ready, token, By::FinalizeCommand, |_, _| {
                Join::NoVideo("none was made".to_owned())
            })
        }
    };
    let database = folder.path().join(verbatim_recording_db::DATABASE);
    if done.is_err() {
        assert!(!database.exists() && !folder.path().join(DATABASE_PART).exists());
        return (done, Vec::new());
    }
    let mut logs = verbatim_recording_db::load(&database).unwrap().logs;
    for log in &mut logs {
        for numbered in &mut log.lines {
            if numbered.line.th == verbatim_recording::line::Origin::Finalizer {
                numbered.line.t = 0;
            }
        }
    }
    (done, logs)
}

/// The account in `folder`, its name left out.
fn account(folder: &TempFolder) -> serde_json::Value {
    let text = super::account(folder);
    let name = serde_json::to_string(&folder.path().display().to_string()).unwrap();
    let mut account: serde_json::Value =
        serde_json::from_str(&text.replace(name.trim_matches('"'), "folder")).unwrap();
    // Whether ffmpeg was asked is not what is compared.
    account["video"] = serde_json::Value::Null;
    account
}

/// The files of the logs in `folder`, by name.
fn files(folder: &TempFolder) -> Vec<(PathBuf, Vec<u8>)> {
    let listed = std::fs::read_dir(logs(folder)).unwrap();
    let paths = listed.map(|file| file.unwrap().path());
    let held = paths.map(|path| {
        (
            path.file_name().unwrap().into(),
            std::fs::read(&path).unwrap(),
        )
    });
    held.collect()
}

/// Whether `file` is a frames file, not a rest.
fn grows(file: &Path) -> bool {
    file.extension().is_some_and(|kind| kind == "frames")
}

/// Every kind of log, followed as each file grows by a part of itself, the rests
/// coming only at the end, is sealed as one read at once, with the same account.
#[test]
fn a_folder_followed_as_it_grows_is_sealed_as_one_read_at_once() {
    let once = TempFolder::new("follow-once");
    each_kind(&once);
    let files = files(&once);
    let whole = finished(&once, None);
    assert_eq!(whole.0, Ok(()));
    for parts in [1_usize, 2, 7, 50] {
        let folder = TempFolder::new("follow-parts");
        let logs = logs(&folder);
        let mut following = followed(&folder);
        for part in 1..=parts {
            for (name, bytes) in files.iter().filter(|(name, _)| grows(name)) {
                let upto = bytes.len().saturating_mul(part).div_euclid(parts);
                std::fs::write(logs.join(name), &bytes[..upto]).unwrap();
            }
            following.look(|| false);
        }
        assert!(following.writes());
        for (name, bytes) in &files {
            std::fs::write(logs.join(name), bytes).unwrap();
        }
        assert_eq!(finished(&folder, Some(following)), whole, "{parts} parts");
        assert_eq!(account(&folder), account(&once), "{parts} parts");
    }
}

/// A look ends as soon as the recording has, and what it left is read at the end.
#[test]
fn a_look_ends_with_the_recording() {
    let folder = TempFolder::new("follow-ended");
    let ended = created().saturating_sub(1);
    copied(&folder, 1, ended, true);
    copied(&folder, 2, ended, true);
    let mut following = followed(&folder);
    let asked = std::cell::Cell::new(0_u32);
    following.look(|| {
        asked.set(u32::saturating_add(asked.get(), 1));
        asked.get() > 1
    });
    let read = following.logs.values().map(|(log, _)| log.begun());
    assert_eq!(read.collect::<Vec<_>>(), [true, false]);
    let (done, logs) = finished(&folder, Some(following));
    assert_eq!((done, logs.len()), (Ok(()), 2));
}

/// A database that can no longer be written ends the following, with nothing left of it;
/// the end says why, names every log and keeps every file, and `--finalize` then seals
/// the folder.
#[test]
fn a_database_that_fails_ends_the_following_and_keeps_every_file() {
    let folder = TempFolder::new("follow-failed");
    each_kind(&folder);
    let kept = files(&folder);
    let mut following = followed(&folder);
    // As a full disk does, at the first page that is written.
    following.fail("the disk is full");
    following.look(|| false);
    assert!(!following.writes());
    assert!(!folder.path().join(DATABASE_PART).exists());
    let (done, _) = finished(&folder, Some(following));
    assert!(done.unwrap_err().contains("the disk is full"));
    let failed = account(&folder);
    assert_eq!(files(&folder), kept);
    std::fs::remove_file(folder.path().join("recorder.jsonl")).unwrap();
    assert_eq!(finished(&folder, None).0, Ok(()));
    let logs = |account: serde_json::Value| account["logs"]["finished"]["logs"].clone();
    assert_eq!(logs(failed), logs(account(&folder)));
}

/// A log whose process ran on at the deadline is left with what a look read of it
/// told to nobody, as where no look was made.
#[test]
fn what_was_read_of_a_log_left_running_names_no_other() {
    let accounts = [false, true].map(|looks| {
        let folder = TempFolder::new("follow-left");
        copied(&folder, 1, created(), true);
        let mut following = followed(&folder);
        if looks {
            following.look(|| false);
        }
        let token = Token::take(&folder.path().join("recorder.jsonl.part"), false).unwrap();
        let running = Running::WaitUntil(std::time::Instant::now());
        let ready = following.finish(&GuardianExit::NotHeld, running);
        let none = |_: &_, _| Join::NotAtThisLevel;
        assert!(finish(ready, token, By::FinalizeCommand, none).is_err());
        assert_eq!(files(&folder).len(), 2);
        super::account(&folder).replace(&folder.path().display().to_string(), "")
    });
    assert!(
        accounts[0].contains("still ran at the deadline"),
        "{}",
        accounts[0]
    );
    let outcomes = |account: &str| account.matches("outcome").count();
    assert_eq!(
        outcomes(&accounts[0]),
        outcomes(&accounts[1]),
        "{accounts:?}"
    );
}
