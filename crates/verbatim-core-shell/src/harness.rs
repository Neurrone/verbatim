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
