//! What Core reads of the system as it starts, recorded
//! (`docs/design/recording.md`, section 3.10): its own folder and the
//! settings file, read before its log's writer and so its recorder start,
//! are written as `call` lines with their raw answers once the recorder
//! has started, before any other thread's line; its own process and the
//! ignored processes' variable, read after, are recorded where they are
//! read.

use std::ffi::OsString;
use std::os::windows::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};

use verbatim_config::{ConfigError, ConfigStore, Settings};
use verbatim_process::held::{BadPids, IGNORE_PIDS_ENV, IgnoredProcesses};
use verbatim_recording::raw::{Bytes, Raw};
use verbatim_recording::recorder;
use verbatim_recording::utf16::Utf16;
use verbatim_win32::process::{ProcessRead, read_process};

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

/// The settings file, read once and never written, as it was read: its
/// bytes or the read's error, raw, kept to be recorded once the recorder
/// has started.
#[derive(Debug)]
pub struct SettingsRead(Raw);

/// The settings file in `folder`, read once and never written: its
/// settings, the defaults with the error for a file that could not be read
/// or parsed, and the read as it was.
#[must_use]
pub fn read_settings(folder: &Path) -> (Settings, Option<ConfigError>, SettingsRead) {
    let read = std::fs::read(folder.join(ConfigStore::SETTINGS_FILE));
    let raw = match &read {
        Ok(bytes) => Raw::Bytes(Bytes(bytes.clone())),
        Err(error) => io_raw(error),
    };
    let (settings, error) = match ConfigStore::from_read(folder, read) {
        Ok(store) => (store.settings().clone(), None),
        Err(error) => (Settings::default(), Some(error)),
    };
    (settings, error, SettingsRead(raw))
}

/// A path, raw, as its UTF-16 code units.
fn path_raw(path: &Path) -> Raw {
    Raw::Str(Utf16::new(path.as_os_str().encode_wide().collect()))
}

/// An I/O failure, raw: the Win32 error code Windows gave, or its text
/// where it has none.
fn io_raw(error: &std::io::Error) -> Raw {
    match error.raw_os_error() {
        Some(code) => Raw::Int(i64::from(code)),
        None => Raw::Str(Utf16::from(error.to_string().as_str())),
    }
}

/// Writes the reads Core made before its recorder started, `folder` and
/// `settings`, as `call` lines with their raw answers: called once the
/// recorder has started, before any other thread starts.
pub fn record_before(folder: &Path, settings: &SettingsRead) {
    let recorder = recorder::get();
    recorder.call("own folder", Vec::new, || (), |()| path_raw(folder));
    recorder.call(
        "settings file",
        || vec![path_raw(&folder.join(ConfigStore::SETTINGS_FILE))],
        || (),
        |()| settings.0.clone(),
    );
}

/// What Windows says of Core's own process, `pid`, recorded as a `call`
/// line whose answer is the process's creation time and image, or the
/// read's outcome.
#[must_use]
pub fn own_process(pid: u32) -> ProcessRead {
    recorder::get().call(
        "process",
        || vec![Raw::Uint(u64::from(pid))],
        || read_process(pid),
        |read| match read {
            ProcessRead::Running { created, image } => Raw::List(vec![
                Raw::Uint(*created),
                Raw::Str(Utf16::from(image.as_str())),
            ]),
            ProcessRead::Refused => Raw::Str(Utf16::from("refused")),
            ProcessRead::Ended => Raw::Str(Utf16::from("ended")),
            ProcessRead::Failed(error) => Raw::Hresult(error.code().0),
        },
    )
}

/// The processes Verbatim ignores, from their environment variable, read
/// as a `call` line whose answer is the variable's value, null when it is
/// not set.
///
/// # Errors
///
/// As [`IgnoredProcesses::parse`].
pub fn ignored() -> Result<IgnoredProcesses, BadPids> {
    let value: Option<OsString> = recorder::get().call(
        "environment variable",
        || vec![Raw::Str(Utf16::from(IGNORE_PIDS_ENV))],
        || std::env::var_os(IGNORE_PIDS_ENV),
        |value| {
            value.as_ref().map_or(Raw::Null, |value| {
                Raw::Str(Utf16::new(value.encode_wide().collect()))
            })
        },
    );
    IgnoredProcesses::parse(value)
}
