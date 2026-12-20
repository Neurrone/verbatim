//! [`Request::InjectFault`](crate::protocol::Request::InjectFault) as the
//! plane takes it: refused by a release build, so that Core is never handed
//! a fault there; the keyboard hook's panic raised by a key the plane sends
//! itself, so that no message reaches the hook thread from another thread;
//! and every other fault handed to Core. What each answers is
//! [`Request::InjectFault`](crate::protocol::Request::InjectFault)'s.

use crate::protocol::InjectedFault;

/// What the plane answers `InjectFault` in a release build.
pub const FAULTS_REFUSED: &str = "a release build injects no fault";

/// What the plane answers `InjectFault { fault: PanicHook }` of a Core
/// with no keyboard hook, whose fault key nothing would take.
pub const NO_HOOK: &str = "Core has no keyboard hook to panic";

/// Whether Core installs its keyboard hook, which Core tells the plane as
/// it starts it, and the plane reads only for `PanicHook`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keyboard {
    /// It does, as Verbatim always does.
    Hooked,
    /// It does not: a test's Core, which takes no key.
    Unhooked,
}

/// A fault Core raises in the turn that takes it: an
/// [`InjectedFault`] but the hook's, which never reaches Core.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoreFault {
    /// A panic on Core's thread.
    PanicCore,
    /// A panic on a new thread of Core's.
    PanicThread,
    /// An access violation on Core's thread.
    Crash,
    /// A fast fail on Core's thread.
    FastFail,
    /// Core's thread parked for good in its turn.
    Hang,
}

/// The kind of build the plane is, which alone decides whether it injects
/// a fault.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BuildKind {
    Debug,
    Release,
}

impl BuildKind {
    /// This build's kind, the one `cfg!(debug_assertions)` every test
    /// setting of Verbatim's reads.
    pub(super) const THIS: Self = if cfg!(debug_assertions) {
        Self::Debug
    } else {
        Self::Release
    };
}

/// Where the plane sends an injected fault.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Injecting {
    /// Nowhere: the build is a release build, answered [`FAULTS_REFUSED`].
    Refused,
    /// Nowhere: the hook's panic, of a Core with no hook, answered
    /// [`NO_HOOK`] before any key is sent.
    NoHook,
    /// To the keyboard hook, by the fault key the plane sends.
    Hook,
    /// To Core, forwarded.
    Core(CoreFault),
}

/// Where `fault` goes in a build of kind `build`, of a Core whose hook is
/// as `keyboard` says.
pub(super) const fn injecting(
    fault: InjectedFault,
    build: BuildKind,
    keyboard: Keyboard,
) -> Injecting {
    if let BuildKind::Release = build {
        return Injecting::Refused;
    }
    match fault {
        InjectedFault::PanicHook => match keyboard {
            Keyboard::Hooked => Injecting::Hook,
            Keyboard::Unhooked => Injecting::NoHook,
        },
        InjectedFault::PanicCore => Injecting::Core(CoreFault::PanicCore),
        InjectedFault::PanicThread => Injecting::Core(CoreFault::PanicThread),
        InjectedFault::Crash => Injecting::Core(CoreFault::Crash),
        InjectedFault::FastFail => Injecting::Core(CoreFault::FastFail),
        InjectedFault::Hang => Injecting::Core(CoreFault::Hang),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVERY: [InjectedFault; 6] = [
        InjectedFault::PanicCore,
        InjectedFault::PanicThread,
        InjectedFault::PanicHook,
        InjectedFault::Crash,
        InjectedFault::FastFail,
        InjectedFault::Hang,
    ];

    /// A release build refuses every fault, raising none, hooked or not.
    #[test]
    fn a_release_build_refuses_every_fault() {
        for fault in EVERY {
            for keyboard in [Keyboard::Hooked, Keyboard::Unhooked] {
                assert_eq!(
                    injecting(fault, BuildKind::Release, keyboard),
                    Injecting::Refused,
                    "{fault:?} {keyboard:?}"
                );
            }
        }
    }

    /// A debug build sends the hook's panic to the hook and every other
    /// fault to Core, as itself.
    #[test]
    fn a_debug_build_sends_each_fault_to_its_raiser() {
        let sent: Vec<Injecting> = EVERY
            .iter()
            .map(|fault| injecting(*fault, BuildKind::Debug, Keyboard::Hooked))
            .collect();
        assert_eq!(
            sent,
            [
                Injecting::Core(CoreFault::PanicCore),
                Injecting::Core(CoreFault::PanicThread),
                Injecting::Hook,
                Injecting::Core(CoreFault::Crash),
                Injecting::Core(CoreFault::FastFail),
                Injecting::Core(CoreFault::Hang),
            ]
        );
    }

    /// A debug build's Core with no hook has the hook's panic refused, and
    /// every other fault sent to Core as a hooked one's is.
    #[test]
    fn with_no_hook_only_the_hooks_panic_is_refused() {
        for fault in EVERY {
            let hooked = injecting(fault, BuildKind::Debug, Keyboard::Hooked);
            let expected = match hooked {
                Injecting::Hook => Injecting::NoHook,
                Injecting::Refused | Injecting::NoHook | Injecting::Core(_) => hooked,
            };
            assert_eq!(
                injecting(fault, BuildKind::Debug, Keyboard::Unhooked),
                expected,
                "{fault:?}"
            );
        }
    }
}
