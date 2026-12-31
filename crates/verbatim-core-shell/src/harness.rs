//! What the end-to-end harness gives Core through its environment, parsed
//! once in `main`.

use std::ffi::OsString;

use verbatim_live::core_shell::door::process::start_fault;
use verbatim_log::{self as log, Category};
use verbatim_recording::utf16::Utf16;
use verbatim_windows_calls::api::{ShellApi as _, TestFault};

pub use verbatim_live::core_shell::Acts;

pub use verbatim_core_shell_logic::start::READY_EVENT;
use verbatim_core_shell_logic::start::{BadReadyName, ready_name};

/// `null` plays speech through a silent device, in real time.
pub const TEST_AUDIO: &str = "VERBATIM_TEST_AUDIO";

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
    pub fn parse(value: Option<&Utf16>) -> Self {
        match ready_name(value) {
            Ok(Some(name)) => Self::Named(name),
            Ok(None) => Self::Unnamed,
            Err(BadReadyName::Empty) => {
                log::warning!(
                    Category::General,
                    "{READY_EVENT} is empty; no ready event is set"
                );
                Self::Unnamed
            }
            Err(BadReadyName::NotUnicode) => {
                log::warning!(
                    Category::General,
                    value = value.map(Utf16::lossy),
                    "{READY_EVENT} is not Unicode; no ready event is set"
                );
                Self::Unnamed
            }
        }
    }

    /// The event's name, as Core's recorded `ready` call gives it.
    #[must_use]
    pub fn name(&self) -> Option<Utf16> {
        match self {
            Self::Named(name) => Some(Utf16::from(name.as_str())),
            Self::Unnamed => None,
        }
    }
}

/// Where speech is played.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Audio {
    /// The default audio device.
    Device,
    /// A silent device, in real time.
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

/// `none` installs no keyboard hook: a test's Core beside the end-to-end
/// suite, which a test may suspend, so that its hook stalls no key sent to
/// the Verbatim under test.
pub const TEST_HOOK: &str = "VERBATIM_TEST_HOOK";

/// Whether Core installs its keyboard hook: the control plane's type,
/// since Core tells the plane as it starts it.
pub use verbatim_control::plane::Keyboard;

/// Parses [`TEST_HOOK`]: unset is hooked, `none` is unhooked; a release
/// build reads none, so a variable left set can never start a Verbatim
/// that hears no keys, or stop it starting.
///
/// # Errors
///
/// In a debug build, any other value, a harness's mistake, which ends
/// Core's start.
pub fn keyboard(value: Option<OsString>) -> Result<Keyboard, String> {
    keyboard_in(value, cfg!(debug_assertions))
}

fn keyboard_in(value: Option<OsString>, debug: bool) -> Result<Keyboard, String> {
    match value.filter(|_| debug) {
        None => Ok(Keyboard::Hooked),
        Some(value) if value == "none" => Ok(Keyboard::Unhooked),
        Some(value) => Err(format!(
            "{TEST_HOOK} is \"{}\"; only \"none\" is understood",
            value.display()
        )),
    }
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
/// A value that is empty or not Unicode, a harness's mistake that ends the
/// start, as [`Audio::parse`]'s does, rather than serve the user's pipe.
pub fn control_pipe(value: Option<OsString>) -> Result<String, String> {
    match value.map(OsString::into_string) {
        None => Ok(verbatim_control::protocol::PIPE_NAME.to_owned()),
        Some(Ok(name)) if name.is_empty() => Err(format!("{CONTROL_PIPE} is empty")),
        Some(Ok(name)) => Ok(name),
        Some(Err(value)) => Err(format!(
            "{CONTROL_PIPE} is not Unicode: {}",
            value.display()
        )),
    }
}

/// The variable naming a debug build's start fault, for the guardian's
/// tests of each way Core ends (ADR 0010, "The guardian"); Core takes a
/// value under `core:` ([`start_fault`]). A fault raised
/// in a running Core comes through the control protocol's `InjectFault`.
pub const TEST_FAULT: &str = start_fault::VARIABLE;

/// A fault armed at Core's start, taken before it reports its start or as
/// it exits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// None.
    None,
    /// Core's thread stuck before it reports its start: `core:hang-start`,
    /// taken by [`Fault::hold_start`].
    HangStart,
    /// An access violation on Core's thread once it has told its guardian
    /// it is exiting: `core:crash-at-exit`, taken by [`Fault::at_exit`].
    CrashAtExit,
    /// A fast fail on Core's thread once it has told its guardian it is
    /// exiting, with no crash handshake: `core:fast-fail-at-exit`, taken by
    /// [`Fault::at_exit`].
    FastFailAtExit,
    /// Each dump asked for, once it is written, held back from its asker
    /// until Core exits: `core:hold-dumps-to-exit`, taken by the shell's
    /// dumps, so that a test puts Core's quit before a dump's answer
    /// whatever the machine's speed.
    HoldDumpsToExit,
    /// Each dump asked for, once it is written, held back from its asker for
    /// good, as a write that never returns: `core:hold-dumps`, taken by the
    /// shell's dumps.
    HoldDumps,
}

impl Fault {
    /// Parses [`TEST_FAULT`] as Core's start read it; a release build reads
    /// none, so a variable left set can never stop Verbatim starting, and
    /// another process's value is none of Core's.
    ///
    /// # Errors
    ///
    /// In a debug build, a value under `core:` no fault has, or under no
    /// process's prefix, a harness's mistake, which ends Core's start.
    pub fn parse(value: Option<OsString>) -> Result<Self, String> {
        let value = value.filter(|_| cfg!(debug_assertions));
        let parsed = start_fault::parse(
            start_fault::Taker::Core,
            value.as_deref(),
            &[
                ("hang-start", Self::HangStart),
                ("crash-at-exit", Self::CrashAtExit),
                ("fast-fail-at-exit", Self::FastFailAtExit),
                ("hold-dumps-to-exit", Self::HoldDumpsToExit),
                ("hold-dumps", Self::HoldDumps),
            ],
        )?;
        Ok(parsed.unwrap_or(Self::None))
    }

    /// At `hang-start`, parks Core's thread for good, through `acts`,
    /// before it reports its start; any other fault passes.
    pub fn hold_start(self, acts: &mut Acts) {
        if self == Self::HangStart {
            act(acts, TestFault::Hang);
        }
    }

    /// At `crash-at-exit`, raises an access violation on Core's thread, as
    /// it exits, through `acts`, and at `fast-fail-at-exit` fails fast; any
    /// other fault passes.
    pub fn at_exit(self, acts: &mut Acts) {
        match self {
            Self::CrashAtExit => act(acts, TestFault::Crash),
            Self::FastFailAtExit => act(acts, TestFault::FastFail),
            Self::None | Self::HangStart | Self::HoldDumpsToExit | Self::HoldDumps => {}
        }
    }
}

/// Acts `fault` through `acts`, its `typed` line written first.
fn act(acts: &mut Acts, fault: TestFault) {
    let Ok(()) = acts.fault(&fault);
}

#[cfg(test)]
mod tests {
    use super::{Audio, Fault, Keyboard, ReadyEvent, control_pipe, keyboard_in};

    /// Core takes its own start faults, none of another process's, and
    /// refuses a fault under `core:` it has not, such as one now raised
    /// through `InjectFault`.
    #[test]
    fn core_takes_only_its_own_start_faults() {
        let parsed = |value: &str| Fault::parse(Some(value.into()));
        assert_eq!(parsed("core:hang-start"), Ok(Fault::HangStart));
        assert_eq!(parsed("core:crash-at-exit"), Ok(Fault::CrashAtExit));
        assert_eq!(parsed("core:fast-fail-at-exit"), Ok(Fault::FastFailAtExit));
        assert_eq!(
            parsed("core:hold-dumps-to-exit"),
            Ok(Fault::HoldDumpsToExit)
        );
        assert_eq!(parsed("core:hold-dumps"), Ok(Fault::HoldDumps));
        assert_eq!(parsed("guardian:panic"), Ok(Fault::None));
        assert_eq!(Fault::parse(None), Ok(Fault::None));
        assert!(parsed("core:panic-core").is_err());
    }

    #[test]
    fn the_ready_event_is_named_only_by_a_value() {
        assert_eq!(ReadyEvent::parse(None), ReadyEvent::Unnamed);
        assert_eq!(ReadyEvent::parse(Some(&"".into())), ReadyEvent::Unnamed);
        assert_eq!(
            ReadyEvent::parse(Some(&"ready-1".into())),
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

    /// The user's own pipe is served only where no value was given: a harness's
    /// mistake never has a test's Core serve it.
    #[test]
    fn a_control_pipe_is_named_or_refused() {
        use std::os::windows::ffi::OsStringExt as _;
        let users = verbatim_control::protocol::PIPE_NAME.to_owned();
        assert_eq!(control_pipe(None), Ok(users));
        assert_eq!(control_pipe(Some("own".into())), Ok("own".to_owned()));
        assert!(control_pipe(Some("".into())).is_err());
        let not_unicode = std::ffi::OsString::from_wide(&[0x72, 0xD800]);
        assert!(control_pipe(Some(not_unicode)).is_err());
    }

    #[test]
    fn a_release_build_is_hooked_whatever_test_hook_says() {
        for value in [None, Some("none".into()), Some("off".into())] {
            assert_eq!(keyboard_in(value, false), Ok(Keyboard::Hooked));
        }
    }

    #[test]
    fn test_hook_is_hooked_unhooked_or_refused() {
        assert_eq!(keyboard_in(None, true), Ok(Keyboard::Hooked));
        assert_eq!(
            keyboard_in(Some("none".into()), true),
            Ok(Keyboard::Unhooked)
        );
        assert_eq!(
            keyboard_in(Some("off".into()), true),
            Err("VERBATIM_TEST_HOOK is \"off\"; only \"none\" is understood".to_owned())
        );
    }
}
