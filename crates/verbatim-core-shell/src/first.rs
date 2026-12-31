//! What Core reads of the system as it starts, read once before its log's
//! writer and so its recorder start, into its `Start`, which its log's
//! `process` line holds: its command line, its own folder, the
//! settings file's read and each environment variable it reads. Its own
//! process is read after, unrecorded: the reducer's start, which holds it,
//! is a recorded hand-off.

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt as _, OsStringExt as _};
use std::path::{Path, PathBuf};

use verbatim_config::{ConfigStore, Loaded};
use verbatim_live::core_shell::door::before;
use verbatim_model::pids::IGNORE_PIDS_ENV;
use verbatim_recording::start::{CoreStart, Variable};
use verbatim_recording::utf16::Utf16;

/// Every environment variable Core reads, each once, at its start.
pub const VARIABLES: [&str; 7] = [
    verbatim_live::core_shell::door::run::FOLDER_VARIABLE,
    crate::harness::TEST_AUDIO,
    crate::harness::TEST_HOOK,
    crate::harness::TEST_FAULT,
    crate::harness::CONTROL_PIPE,
    crate::harness::READY_EVENT,
    IGNORE_PIDS_ENV,
];

/// The folder Core's executable is in, beside which the readers are, and
/// the settings file.
///
/// # Errors
///
/// Windows could not say where the executable is, or it has no folder.
pub fn own_folder() -> std::io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    exe.parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| std::io::Error::other(format!("{} has no folder", exe.display())))
}

/// A value from the system as its UTF-16 code units.
fn wide(value: &std::ffi::OsStr) -> Utf16 {
    Utf16::new(value.encode_wide().collect())
}

/// What Core reads at its start, given its `arguments` after its
/// executable and its own `folder`: the settings file there, read once, and each of [`VARIABLES`].
#[must_use]
pub fn read_start(arguments: &[OsString], folder: &Path) -> CoreStart<Vec<u8>> {
    let variables = VARIABLES.iter().map(|name| Variable {
        name: (*name).to_owned(),
        value: std::env::var_os(name).as_deref().map(wide),
    });
    CoreStart {
        arguments: arguments.iter().map(|argument| wide(argument)).collect(),
        folder: wide(folder.as_os_str()),
        settings: before::file_read(&folder.join(ConfigStore::SETTINGS_FILE)),
        variables: variables.collect(),
    }
}

/// What `start`'s read of the settings file in `folder` gave.
#[must_use]
pub fn loaded(start: &CoreStart<Vec<u8>>, folder: &Path) -> Loaded {
    Loaded::of(folder, start.settings.read())
}

/// The variable `name` as `start` read it, as `std` gives it.
#[must_use]
pub fn variable<C>(start: &CoreStart<C>, name: &str) -> Option<OsString> {
    start
        .variable(name)
        .map(|value| OsString::from_wide(value.units()))
}
