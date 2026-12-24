//! The run under way, and the recording of one that ended before it could
//! collect it.
//!
//! [`RunLock`] is `target/e2e-run.lock`, held by the test process for the
//! whole of one scenario's run. It holds the scenario's name from when the
//! run has deleted the recordings earlier runs left on the stage
//! ([`RunLock::clear_stage`]) until the run ends, passed or failed. A name
//! still there once no process holds the lock is therefore of a run cut
//! short: its test process died, or was ended as the suite's time ran out,
//! and what is recorded on the stage is that run's. [`keep_left`],
//! which is `cargo xtask e2e-cut-short`, finalizes that and copies it to the
//! scenario's artifacts, and a run whose Verbatim did not start does the same
//! for itself ([`keep`]).

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read as _, Seek as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::artifacts;
use crate::scenario::{stage_directory, workspace_root};

/// The note [`keep`] leaves in the scenario's artifacts.
pub const NOTE: &str = "cut-short.txt";

/// The workspace's run lock, held for the run under way.
#[derive(Debug)]
pub struct RunLock {
    file: File,
    /// The scenario whose recording the run leaves on this machine's stage, or
    /// empty for a run that leaves none.
    scenario: String,
}

impl RunLock {
    /// Takes the lock in the folder `target` for a run of `scenario`, or of
    /// none where the run leaves no recording on this machine's stage.
    /// Another run's test process holding it fails, as two runs at once
    /// share the desktop, the stage and the artifacts, and a second run
    /// started while a first was saving its recording deleted the first's
    /// artifacts folder under it. The in-process lock (`ScenarioRun`'s) does
    /// not cover this, since each `cargo test` is its own process.
    ///
    /// # Errors
    ///
    /// The lock is held, or its file cannot be opened or written.
    pub(crate) fn hold(target: &Path, scenario: &str) -> Result<Self, String> {
        let mut lock = Self::take(target)?;
        scenario.clone_into(&mut lock.scenario);
        lock.write("")
            .map_err(|error| format!("could not write the run lock: {error}"))?;
        Ok(lock)
    }

    /// Deletes the recordings earlier runs left on `stage`, then writes the
    /// run's scenario in the lock: written before, a run cut short in between
    /// would be given an earlier run's recording as its own.
    ///
    /// # Errors
    ///
    /// A recording cannot be deleted, as while a process still holds it, or
    /// the lock cannot be written.
    pub(crate) fn clear_stage(&mut self, stage: &Path) -> io::Result<()> {
        clear(stage)?;
        let scenario = self.scenario.clone();
        self.write(&scenario)
    }

    /// Takes the lock in the folder `target`, as it was left.
    fn take(target: &Path) -> Result<Self, String> {
        let path = target.join("e2e-run.lock");
        // `target` is missing when cargo builds elsewhere (`CARGO_TARGET_DIR`).
        let file = fs::create_dir_all(target)
            .and_then(|()| {
                OpenOptions::new()
                    .create(true)
                    .truncate(false)
                    .read(true)
                    .write(true)
                    .open(&path)
            })
            .map_err(|error| format!("could not open the run lock {}: {error}", path.display()))?;
        match file.try_lock() {
            Ok(()) => Ok(Self {
                file,
                scenario: String::new(),
            }),
            Err(TryLockError::WouldBlock) => Err(format!(
                "another scenario run in this workspace holds {}; scenarios run one at a time, so wait for that run's test process to exit",
                path.display()
            )),
            Err(TryLockError::Error(error)) => Err(format!(
                "could not take the run lock {}: {error}",
                path.display()
            )),
        }
    }

    /// Makes `name` the whole of the file.
    fn write(&mut self, name: &str) -> io::Result<()> {
        self.file.set_len(0)?;
        self.file.rewind()?;
        self.file.write_all(name.as_bytes())
    }
}

/// The run has ended in order, passed or failed: a panic drops the lock too.
impl Drop for RunLock {
    fn drop(&mut self) {
        if let Err(error) = self.write("") {
            eprintln!(
                "could not empty the run lock, whose run will be taken for one cut short: {error}"
            );
        }
    }
}

/// The recordings on `stage`, in name order: `recording`, and `recording-2`
/// for a second Verbatim's.
fn recordings(stage: &Path) -> io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(stage)? {
        let entry = entry?;
        if entry.file_type()?.is_dir()
            && entry.file_name().to_string_lossy().starts_with("recording")
        {
            found.push(entry.path());
        }
    }
    found.sort();
    Ok(found)
}

/// Deletes the recordings on `stage`.
///
/// # Errors
///
/// One cannot be deleted, as while a process still holds it.
fn clear(stage: &Path) -> io::Result<()> {
    if !stage.exists() {
        return Ok(());
    }
    for folder in recordings(stage)? {
        fs::remove_dir_all(&folder).map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("could not delete {}: {error}", folder.display()),
            )
        })?;
    }
    Ok(())
}

/// Finalizes the recordings on this workspace's stage and copies them, with
/// a note, into the artifacts `dir` of the run they are of, which ended as
/// `why` says. Verbatim has ended by now: a folder that running processes
/// write is refused.
///
/// # Errors
///
/// A recording could not be finalized, copied or noted. One that could not be
/// finalized is copied as it is.
pub(crate) fn keep(dir: &Path, why: &str) -> Result<(), String> {
    let stage = stage_directory();
    let recorder = stage.join("verbatim-recorder.exe");
    keep_from(&stage, dir, why, |folder| finalize(&recorder, folder))
}

/// [`keep`], from the folder `stage`, by `finalize`.
fn keep_from(
    stage: &Path,
    dir: &Path,
    why: &str,
    finalize: impl Fn(&Path) -> Result<(), String>,
) -> Result<(), String> {
    let folders = if stage.exists() {
        recordings(stage).map_err(|error| format!("could not list {}: {error}", stage.display()))?
    } else {
        Vec::new()
    };
    let mut note = vec![why.to_owned()];
    let mut problems = Vec::new();
    if folders.is_empty() {
        note.push("It had not begun a recording.".to_owned());
    }
    for folder in folders {
        let name = folder.file_name().unwrap_or_default().to_string_lossy();
        // The recording process's last act.
        let finished = folder.join("recorder.jsonl").exists();
        match if finished { Ok(()) } else { finalize(&folder) } {
            Ok(()) => note.push(format!(
                "{name} holds what was recorded until then, finalized."
            )),
            Err(error) => {
                note.push(format!("{name} could not be finalized: {error}"));
                problems.push(format!("{name} could not be finalized: {error}"));
            }
        }
        if let Err(error) = copy_folder(&folder, &dir.join(name.as_ref())) {
            problems.push(format!("could not copy {}: {error}", folder.display()));
        }
    }
    if let Err(error) =
        fs::create_dir_all(dir).and_then(|()| fs::write(dir.join(NOTE), note.join("\n") + "\n"))
    {
        problems.push(format!("could not write {NOTE}: {error}"));
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("; "))
    }
}

/// Runs `recorder` as `--finalize <folder>`, whose finishing has no bound of
/// its own: the caller's step bounds it.
fn finalize(recorder: &Path, folder: &Path) -> Result<(), String> {
    let output = Command::new(recorder)
        .arg(verbatim_process::recording::link::FINALIZE)
        .arg(folder)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("{} did not start: {error}", recorder.display()))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "{}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

/// Copies the folder `from`, and those in it, to `to`.
fn copy_folder(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_folder(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// Keeps the recording of the run that was cut short, if one was, and gives
/// its scenario's name. The run lock says which: it is held while that is
/// done, and emptied after, so a second call finds none.
///
/// # Errors
///
/// A test process still holds the run lock, the name in it is no scenario's,
/// or the recording could not be kept ([`keep`]).
pub fn keep_left() -> Result<Option<String>, String> {
    let mut lock = RunLock::take(&workspace_root().join("target"))?;
    let mut name = String::new();
    lock.file
        .read_to_string(&mut name)
        .map_err(|error| format!("could not read the run lock: {error}"))?;
    if name.is_empty() {
        return Ok(None);
    }
    if crate::registry::find(&name).is_none() {
        return Err(format!("the run lock names no scenario: {name:?}"));
    }
    let dir = artifacts::scenario_dir(&artifacts::artifacts_root(), &name);
    keep(
        &dir,
        "This run was cut short: its test process ended before the run did, so it has no result.",
    )
    .map_err(|error| format!("{name}: {error}"))?;
    Ok(Some(name))
}

#[cfg(test)]
mod tests {
    use verbatim_test_temp::TempFolder;

    use super::*;

    /// What the lock's file holds once nobody holds the lock.
    fn left(target: &Path) -> String {
        fs::read_to_string(target.join("e2e-run.lock")).unwrap()
    }

    /// Leaves `lock` as a process that ends with no unwinding does: its
    /// handle closes, and nothing is dropped.
    fn cut_short(target: &Path, lock: RunLock) {
        let mut lock = std::mem::ManuallyDrop::new(lock);
        drop(std::mem::replace(
            &mut lock.file,
            File::open(target.join("e2e-run.lock")).unwrap(),
        ));
    }

    /// A run cut short leaves its name only once no earlier run's recording is
    /// on the stage, so none is taken for its own.
    #[test]
    fn a_run_that_ends_takes_its_name_out_and_one_cut_short_leaves_it() {
        let target = TempFolder::new("e2e-run-lock");
        let stage = target.join("stage");
        fs::create_dir_all(stage.join("recording")).unwrap();
        let mut lock = RunLock::hold(target.path(), "a_longer_name").unwrap();
        lock.clear_stage(&stage).unwrap();
        assert!(
            RunLock::hold(target.path(), "second")
                .unwrap_err()
                .contains("another scenario run")
        );
        drop(lock);
        assert_eq!(left(target.path()), "");

        let run = target.path().to_owned();
        let ended = std::thread::spawn(move || {
            let mut lock = RunLock::hold(&run, "failed").unwrap();
            lock.clear_stage(&run.join("stage")).unwrap();
            panic!("the run failed");
        });
        assert!(ended.join().is_err());
        assert_eq!(left(target.path()), "");

        fs::create_dir_all(stage.join("recording")).unwrap();
        cut_short(
            target.path(),
            RunLock::hold(target.path(), "early").unwrap(),
        );
        assert_eq!(left(target.path()), "");
        assert!(stage.join("recording").exists());

        let mut lock = RunLock::hold(target.path(), "short").unwrap();
        lock.clear_stage(&stage).unwrap();
        cut_short(target.path(), lock);
        assert_eq!(left(target.path()), "short");
        assert_eq!(recordings(&stage).unwrap(), Vec::<PathBuf>::new());
    }

    #[test]
    fn a_left_recording_is_finalized_and_copied_with_a_note() {
        let root = TempFolder::new("e2e-cut-short");
        let (stage, dir) = (root.join("stage"), root.join("demo"));
        fs::create_dir_all(stage.join("recording").join("logs")).unwrap();
        fs::write(stage.join("recording").join("logs").join("core-1"), "x").unwrap();
        // One its own recording process finished.
        fs::create_dir_all(stage.join("recording-2")).unwrap();
        fs::write(stage.join("recording-2").join("recorder.jsonl"), "").unwrap();

        keep_from(&stage, &dir, "Why.", |folder| {
            assert!(folder.ends_with("recording"), "{}", folder.display());
            fs::write(folder.join("recorder.jsonl"), "").map_err(|error| error.to_string())
        })
        .unwrap();

        assert!(dir.join("recording").join("recorder.jsonl").exists());
        assert!(dir.join("recording-2").join("recorder.jsonl").exists());
        assert_eq!(
            fs::read_to_string(dir.join(NOTE)).unwrap(),
            "Why.\nrecording holds what was recorded until then, finalized.\nrecording-2 holds what was recorded until then, finalized.\n"
        );

        clear(&stage).unwrap();
        assert_eq!(recordings(&stage).unwrap(), Vec::<PathBuf>::new());
    }

    /// What could not be finalized is an error, and is copied all the same.
    #[test]
    fn a_recording_that_cannot_be_finalized_is_copied_as_it_is() {
        let root = TempFolder::new("e2e-cut-short-refused");
        let (stage, dir) = (root.join("stage"), root.join("demo"));
        fs::create_dir_all(stage.join("recording").join("logs")).unwrap();
        fs::write(stage.join("recording").join("logs").join("core-1"), "x").unwrap();

        let error = keep_from(&stage, &dir, "Why.", |_| Err("refused".to_owned())).unwrap_err();

        assert_eq!(error, "recording could not be finalized: refused");
        assert!(dir.join("recording").join("logs").join("core-1").exists());
        assert!(
            fs::read_to_string(dir.join(NOTE))
                .unwrap()
                .contains("could not be finalized: refused")
        );
    }
}
