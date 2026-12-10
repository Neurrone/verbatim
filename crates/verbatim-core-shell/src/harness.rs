//! What the end-to-end harness gives Core through its environment, parsed
//! once in `main` (`books/dev/src/reference/crates/verbatim-core-shell.md`,
//! "The control plane").

use std::ffi::OsString;
use std::path::PathBuf;

/// The manual-reset event the harness made before the launch, which Core
/// sets once it is ready.
pub const READY_EVENT: &str = "VERBATIM_READY_EVENT";

/// `null` plays speech through a silent device, in real time, with the
/// capture synthesizer registered.
pub const TEST_AUDIO: &str = "VERBATIM_TEST_AUDIO";

/// A `.wav` file that records everything Verbatim plays, as heard.
pub const RECORD_AUDIO: &str = "VERBATIM_RECORD_AUDIO";

/// The event to set at readiness.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReadyEvent {
    /// The event of this name.
    Named(String),
    /// None was named.
    Unnamed,
}

impl ReadyEvent {
    /// Parses the variable's value: unset names none, and an empty or
    /// non-Unicode value, which the harness never sets, is logged and names
    /// none.
    #[must_use]
    pub fn parse(value: Option<OsString>) -> Self {
        let Some(value) = value else {
            return Self::Unnamed;
        };
        match value.into_string() {
            Ok(name) if !name.is_empty() => Self::Named(name),
            Ok(_) => {
                tracing::warn!("{READY_EVENT} is empty; no ready event is set");
                Self::Unnamed
            }
            Err(value) => {
                tracing::warn!(
                    ?value,
                    "{READY_EVENT} is not Unicode; no ready event is set"
                );
                Self::Unnamed
            }
        }
    }

    /// Sets the event, logging a failure.
    pub fn set(&self) {
        let Self::Named(name) = self else {
            return;
        };
        match verbatim_process::event::set_named(name) {
            Ok(()) => tracing::info!(event = name, "the ready event is set"),
            Err(error) => tracing::error!(event = name, %error, "the ready event could not be set"),
        }
    }
}

/// Where speech is played.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Audio {
    /// The default audio device.
    Device,
    /// A silent device, in real time, with the capture synthesizer.
    Silent,
}

impl Audio {
    /// Parses [`TEST_AUDIO`]: unset is the device, `null` is silent.
    ///
    /// # Errors
    ///
    /// Any other value, a harness's mistake, which ends Core's start.
    pub fn parse(value: Option<OsString>) -> Result<Self, String> {
        match value {
            None => Ok(Self::Device),
            Some(value) if value == "null" => Ok(Self::Silent),
            Some(value) => Err(format!(
                "{TEST_AUDIO} is \"{}\"; only \"null\" is understood",
                value.display()
            )),
        }
    }
}

/// Parses [`RECORD_AUDIO`]: the file to record to, or none when unset or
/// empty.
#[must_use]
pub fn record_audio(value: Option<OsString>) -> Option<PathBuf> {
    value.filter(|path| !path.is_empty()).map(PathBuf::from)
}

/// The control pipe Core serves, in place of
/// `verbatim_control::protocol::PIPE_NAME`, so that a test's Core serves a
/// pipe of its own beside a running Verbatim.
pub const CONTROL_PIPE: &str = "VERBATIM_CONTROL_PIPE";

/// The pipe to serve: [`CONTROL_PIPE`]'s value when it names one, else the
/// well-known pipe.
///
/// # Errors
///
/// A value that is not Unicode, a harness's mistake that ends the start,
/// as [`Audio::parse`]'s does, rather than serve the user's pipe.
pub fn control_pipe(value: Option<OsString>) -> Result<String, String> {
    match value.map(OsString::into_string) {
        Some(Ok(name)) if !name.is_empty() => Ok(name),
        Some(Ok(_)) | None => Ok(verbatim_control::protocol::PIPE_NAME.to_owned()),
        Some(Err(value)) => Err(format!(
            "{CONTROL_PIPE} is not Unicode: {}",
            value.display()
        )),
    }
}

/// A fault a debug build's Core injects as its first wait returns, for the
/// guardian's tests of each way Core ends (`docs/design/guardian.md`,
/// section 11); a release build reads no fault.
pub const TEST_FAULT: &str = "VERBATIM_TEST_FAULT";

/// A fault Core injects as its first wait returns, so that a hang starts
/// from idle and its stamp is the one that wait set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// None.
    None,
    /// A panic on Core's thread: `panic-core`.
    PanicCore,
    /// A panic on another thread of Core's: `panic-thread`.
    PanicThread,
    /// An access violation on Core's thread: `crash`.
    Crash,
    /// A fast fail, as a double panic's abort: `fast-fail`.
    FastFail,
    /// Core's thread stuck in its turn: `hang`.
    Hang,
    /// Core's thread stuck before it reports its start: `hang-start`,
    /// taken by [`Fault::hold_start`] rather than injected.
    HangStart,
    /// An access violation on Core's thread once it has told its guardian
    /// it is exiting: `crash-at-exit`, taken by [`Fault::at_exit`] rather
    /// than injected.
    CrashAtExit,
    /// A fast fail on Core's thread once it has told its guardian it is
    /// exiting, with no crash handshake: `fast-fail-at-exit`, taken by
    /// [`Fault::at_exit`] rather than injected.
    FastFailAtExit,
}

impl Fault {
    /// Parses [`TEST_FAULT`]; a release build reads none, so a variable
    /// left set can never stop Verbatim starting.
    ///
    /// # Errors
    ///
    /// In a debug build, a value no fault has, a harness's mistake, which
    /// ends Core's start.
    pub fn parse(value: Option<OsString>) -> Result<Self, String> {
        let Some(value) = value.filter(|_| cfg!(debug_assertions)) else {
            return Ok(Self::None);
        };
        Ok(match value.to_str() {
            Some("panic-core") => Self::PanicCore,
            Some("panic-thread") => Self::PanicThread,
            Some("crash") => Self::Crash,
            Some("fast-fail") => Self::FastFail,
            Some("hang") => Self::Hang,
            Some("hang-start") => Self::HangStart,
            Some("crash-at-exit") => Self::CrashAtExit,
            Some("fast-fail-at-exit") => Self::FastFailAtExit,
            _ => {
                return Err(format!(
                    "{TEST_FAULT} is \"{}\"; no fault has it",
                    value.display()
                ));
            }
        })
    }

    /// At `hang-start`, parks Core's thread for good before it reports its
    /// start; any other fault passes.
    pub fn hold_start(self) {
        if self == Self::HangStart {
            verbatim_process::guardian::page::crash::park_forever();
        }
    }

    /// Whether the fault is taken at Core's exit, so kept for it.
    #[must_use]
    pub const fn waits_for_exit(self) -> bool {
        match self {
            Self::CrashAtExit | Self::FastFailAtExit => true,
            Self::None
            | Self::PanicCore
            | Self::PanicThread
            | Self::Crash
            | Self::FastFail
            | Self::Hang
            | Self::HangStart => false,
        }
    }

    /// At `crash-at-exit`, raises an access violation on Core's thread as it
    /// exits, and at `fast-fail-at-exit` fails fast; any other fault passes.
    pub fn at_exit(self) {
        match self {
            Self::CrashAtExit => verbatim_process::guardian::page::crash::raise_access_violation(),
            Self::FastFailAtExit => std::process::abort(),
            Self::None
            | Self::PanicCore
            | Self::PanicThread
            | Self::Crash
            | Self::FastFail
            | Self::Hang
            | Self::HangStart => {}
        }
    }

    /// Injects the fault, on Core's thread.
    ///
    /// # Panics
    ///
    /// At `panic-core`, the fault itself.
    #[expect(clippy::panic, reason = "the injected panic is the fault itself")]
    pub fn inject(self) {
        match self {
            Self::None | Self::HangStart | Self::CrashAtExit | Self::FastFailAtExit => {}
            Self::PanicCore => panic!("the injected fault panic-core"),
            Self::PanicThread => {
                let spawned = std::thread::Builder::new()
                    .name("verbatim-fault".to_owned())
                    .spawn(|| panic!("the injected fault panic-thread"));
                if let Err(error) = spawned {
                    tracing::error!(%error, "the faulting thread could not start");
                }
            }
            Self::Crash => verbatim_process::guardian::page::crash::raise_access_violation(),
            Self::FastFail => std::process::abort(),
            Self::Hang => verbatim_process::guardian::page::crash::park_forever(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::path::PathBuf;

    use super::{Audio, ReadyEvent, record_audio};

    #[test]
    fn the_ready_event_is_named_only_by_a_value() {
        assert_eq!(ReadyEvent::parse(None), ReadyEvent::Unnamed);
        assert_eq!(
            ReadyEvent::parse(Some(OsString::new())),
            ReadyEvent::Unnamed
        );
        assert_eq!(
            ReadyEvent::parse(Some("ready-1".into())),
            ReadyEvent::Named("ready-1".to_owned())
        );
    }

    #[test]
    fn test_audio_is_the_device_silent_or_refused() {
        assert_eq!(Audio::parse(None), Ok(Audio::Device));
        assert_eq!(Audio::parse(Some("null".into())), Ok(Audio::Silent));
        assert_eq!(
            Audio::parse(Some("quiet".into())),
            Err("VERBATIM_TEST_AUDIO is \"quiet\"; only \"null\" is understood".to_owned())
        );
    }

    #[test]
    fn the_recording_is_a_file_only_when_named() {
        assert_eq!(record_audio(None), None);
        assert_eq!(record_audio(Some(OsString::new())), None);
        assert_eq!(
            record_audio(Some("run.wav".into())),
            Some(PathBuf::from("run.wav"))
        );
    }
}
