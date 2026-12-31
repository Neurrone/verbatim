//! [`Request::InjectFault`](crate::protocol::Request::InjectFault) as the
//! plane takes it: refused by a release build, so that Core is never handed
//! a fault there; the keyboard hook's panic raised by a key the plane sends
//! itself, so that no message reaches the hook thread from another thread;
//! and every other fault handed to Core. What each answers is
//! [`Request::InjectFault`](crate::protocol::Request::InjectFault)'s.

use crate::protocol::{CoreFault, InjectedFault};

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

    /// A debug build sends the hook's panic to the hook, or refuses it where
    /// there is none, and every other fault to Core, as itself.
    #[test]
    fn with_no_hook_only_the_hooks_panic_is_refused() {
        for (keyboard, of_the_hook) in [
            (Keyboard::Hooked, Injecting::Hook),
            (Keyboard::Unhooked, Injecting::NoHook),
        ] {
            for fault in EVERY {
                let sent = injecting(fault, BuildKind::Debug, keyboard);
                if fault == InjectedFault::PanicHook {
                    assert_eq!(sent, of_the_hook);
                } else {
                    // Core's fault has the name of the fault asked for.
                    assert_eq!(format!("{sent:?}"), format!("Core({fault:?})"));
                }
            }
        }
    }
}
