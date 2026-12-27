//! A fault armed at a process's start, for the tests of how Verbatim
//! contains each way one of its processes ends: the environment variable
//! [`VARIABLE`], read once at the start of a debug build and never by a
//! release build, so that a variable left set can never stop Verbatim.
//!
//! Its value names the process that takes it and the fault, as
//! `core:crash-at-exit`. Every child inherits the variable, so each process
//! takes only a value under its own prefix ([`Taker`]): one given to a
//! whole run never stops another process starting. A value under a
//! process's own prefix that names no fault of its, or under no process's
//! prefix, is a harness's mistake, which ends that start.
//!
//! Which faults come from here and which through the control protocol's
//! `InjectFault`, and why: `books/dev/src/explanation/design/containment.md`,
//! "Faults raised for the tests".

use std::ffi::OsStr;

/// The variable naming a test's start fault.
pub const VARIABLE: &str = "VERBATIM_TEST_FAULT";

/// A process that takes a start fault, named by its value's prefix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Taker {
    /// Core: `core:`.
    Core,
    /// The guardian: `guardian:`.
    Guardian,
    /// The focus listener: `listener:`.
    Listener,
    /// An outpost: `outpost:`.
    Outpost,
    /// The recording process: `recorder:`.
    Recorder,
    /// A synthesizer host: `synth:`.
    Synth,
}

impl Taker {
    /// Every taker.
    const EVERY: [Self; 6] = [
        Self::Core,
        Self::Guardian,
        Self::Listener,
        Self::Outpost,
        Self::Recorder,
        Self::Synth,
    ];

    /// The prefix of its values, without the colon.
    #[must_use]
    pub const fn prefix(self) -> &'static str {
        match self {
            Self::Core => "core",
            Self::Guardian => "guardian",
            Self::Listener => "listener",
            Self::Outpost => "outpost",
            Self::Recorder => "recorder",
            Self::Synth => "synth",
        }
    }
}

/// The fault `value` arms for `taker`, of its `faults`, each a name and the
/// fault: none for no value or another process's.
///
/// # Errors
///
/// A value under `taker`'s prefix that names none of `faults`, or under no
/// process's prefix, with why.
pub fn parse<F: Copy>(
    taker: Taker,
    value: Option<&OsStr>,
    faults: &[(&str, F)],
) -> Result<Option<F>, String> {
    let Some(value) = value.filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    let refused = || {
        format!(
            "{VARIABLE} is \"{}\"; no process's fault has it",
            value.display()
        )
    };
    let (prefix, fault) = value
        .to_str()
        .and_then(|value| value.split_once(':'))
        .ok_or_else(refused)?;
    let Some(named) = Taker::EVERY.into_iter().find(|t| t.prefix() == prefix) else {
        return Err(refused());
    };
    if named != taker {
        return Ok(None);
    }
    faults
        .iter()
        .find(|(name, _)| *name == fault)
        .map(|(_, fault)| Some(*fault))
        .ok_or_else(|| {
            format!(
                "{VARIABLE} is \"{}\"; {prefix} has no fault \"{fault}\"",
                value.display()
            )
        })
}

/// [`parse`] of this process's [`VARIABLE`] in a debug build; none in a
/// release build, which reads no variable.
///
/// # Errors
///
/// As [`parse`].
pub fn read<F: Copy>(taker: Taker, faults: &[(&str, F)]) -> Result<Option<F>, String> {
    if !cfg!(debug_assertions) {
        return Ok(None);
    }
    parse(taker, std::env::var_os(VARIABLE).as_deref(), faults)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::{Taker, parse};

    const FAULTS: [(&str, u8); 2] = [("crash", 1), ("hang", 2)];

    fn parsed(taker: Taker, value: &str) -> Result<Option<u8>, String> {
        parse(taker, Some(OsStr::new(value)), &FAULTS)
    }

    /// A process takes a fault under its own prefix, and none for no value.
    #[test]
    fn a_process_takes_its_own_fault() {
        assert_eq!(parsed(Taker::Listener, "listener:crash"), Ok(Some(1)));
        assert_eq!(parsed(Taker::Core, "core:hang"), Ok(Some(2)));
        assert_eq!(parse(Taker::Core, None, &FAULTS), Ok(None));
        assert_eq!(parsed(Taker::Core, ""), Ok(None));
    }

    /// Another process's value is ignored, whatever its fault, so that one
    /// variable given to a whole run stops no other process's start.
    #[test]
    fn another_processs_value_is_ignored() {
        for taker in Taker::EVERY {
            for other in Taker::EVERY.into_iter().filter(|other| *other != taker) {
                let value = format!("{}:panic", other.prefix());
                assert_eq!(parsed(taker, &value), Ok(None), "{taker:?} given {value}");
            }
        }
    }

    /// An unknown fault under a process's own prefix, or a value under no
    /// process's prefix, ends its start, saying which.
    #[test]
    fn an_unknown_value_ends_the_start() {
        let unknown = |value: &str, fault: &str| {
            Err(format!(
                "VERBATIM_TEST_FAULT is \"{value}\"; outpost has no fault \"{fault}\""
            ))
        };
        assert_eq!(
            parsed(Taker::Outpost, "outpost:panic"),
            unknown("outpost:panic", "panic")
        );
        assert_eq!(parsed(Taker::Outpost, "outpost:"), unknown("outpost:", ""));
        let refused = |value: &str| {
            Err(format!(
                "VERBATIM_TEST_FAULT is \"{value}\"; no process's fault has it"
            ))
        };
        for value in ["crash", "reader:crash"] {
            assert_eq!(parsed(Taker::Outpost, value), refused(value), "{value}");
        }
    }
}
