//! What Core started with, read from its log's `Start` as Core parsed it.

use verbatim_core_shell_logic::start;
use verbatim_model::Pid;
use verbatim_recording::start::{CoreStart, Start};
use verbatim_settings::{Begins, Loaded};
use verbatim_windows_calls::utf16::Utf16;

use crate::recording::Process;

/// What Core started with, from its log's `Start`, parsed as Core parsed
/// it: what it begins with of its settings file, and the processes it ignores.
#[derive(Debug)]
pub struct Started {
    /// The folder of its executable, its settings, themes and languages.
    pub folder: std::path::PathBuf,
    /// What it begins with of its settings file.
    pub begins: Begins,
    /// The processes the harness named for it to ignore, which its main
    /// thread holds.
    pub ignored: Vec<Pid>,
    /// The harness's ready event it sets at readiness, when one was named.
    pub ready: Option<Utf16>,
    /// The performance counter's frequency its log's header gives, by
    /// which the hook's reads of Core's busy stamp are judged.
    pub frequency: std::num::NonZeroU64,
    /// The profile of the build that recorded, from the same header, by which the
    /// hook read a harness's fault tag or did not.
    pub profile: verbatim_recording::line::Profile,
}

/// What Core started with ([`Started`]).
///
/// # Errors
///
/// The log holds no Core `Start`, or one whose ignored processes do not
/// parse, which refused Core's start.
pub fn started(process: &Process) -> Result<Started, String> {
    let start = core_start(process)?;
    let folder = std::path::PathBuf::from(start.folder.lossy());
    // The loader read each blob the log names, so the settings' bytes are
    // there whenever the log loaded.
    let read = start.settings.clone().try_map(|hash| {
        process.blobs.get(&hash).cloned().ok_or_else(|| {
            format!("Core's settings name the blob {hash}, which the recording does not hold")
        })
    })?;
    let begins = Loaded::of(&folder, read.read()).begins();
    let ignored = start::ignored_pids(start).map_err(|bad| bad.to_string())?;
    let named = start::ready_name(start.variable(start::READY_EVENT));
    let ready = named.ok().flatten().map(|name| name.as_str().into());
    Ok(Started {
        folder,
        begins,
        ignored,
        ready,
        frequency: process.frequency,
        profile: process.profile,
    })
}

/// Core's `Start`, from its log's `process` line.
///
/// # Errors
///
/// The log holds no Core `Start`.
pub fn core_start(process: &Process) -> Result<&CoreStart, String> {
    match process.start() {
        Some(Start::Core(start)) => Ok(start),
        Some(other @ (Start::Listener { .. } | Start::Outpost { .. } | Start::Unreplayed)) => {
            Err(format!("Core's log starts as another process's: {other:?}"))
        }
        None => Err("Core's log holds no process line".to_owned()),
    }
}
