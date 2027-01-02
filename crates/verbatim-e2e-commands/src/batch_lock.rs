//! One command that runs scenarios in this checkout at a time.
//!
//! [`BatchLock`] is `target/e2e-batch.lock`, which the command holds from before
//! it builds until it ends. Each scenario's test process holds the run lock
//! (`verbatim_e2e::cut_short`) for its own run alone, so between two scenarios
//! nothing else says that a batch is under way, and a second command would
//! replace the programs the first stages and delete the results of its runs, and
//! a trace started by hand would take the place of the one it makes.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::path::Path;

/// The checkout's lock of a batch of runs. Windows frees it as the process that
/// took it ends, however it ends: no child inherits the handle.
#[derive(Debug)]
pub struct BatchLock {
    /// Holds the lock while it is open.
    _file: File,
}

impl BatchLock {
    /// Takes the lock in the folder `target`, or says that another command
    /// holds it.
    pub fn take(target: &Path) -> Result<Self, String> {
        let path = target.join("e2e-batch.lock");
        let file = fs::create_dir_all(target)
            .and_then(|()| {
                OpenOptions::new()
                    .create(true)
                    .truncate(false)
                    .write(true)
                    .open(&path)
            })
            .map_err(|error| format!("could not open {}: {error}", path.display()))?;
        match file.try_lock() {
            Ok(()) => Ok(Self { _file: file }),
            Err(TryLockError::WouldBlock) => Err(format!(
                "another command that runs scenarios, or starts or stops a trace, in this checkout holds {}; run this one when it has ended",
                path.display()
            )),
            Err(TryLockError::Error(error)) => {
                Err(format!("could not lock {}: {error}", path.display()))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A second command is refused while the first holds the lock, and not once
    /// that has ended.
    #[test]
    fn a_second_batch_is_refused_until_the_first_ends() {
        let target = verbatim_test_temp::TempFolder::new("xtask-batch-lock");
        let first = BatchLock::take(&target).expect("free");
        let refused = BatchLock::take(&target).expect_err("held");
        assert!(refused.starts_with("another command"), "{refused}");
        drop(first);
        BatchLock::take(&target).expect("free again");
    }
}
