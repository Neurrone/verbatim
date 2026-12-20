//! [`Request::InjectFault`](crate::protocol::Request::InjectFault) as the
//! plane takes it: refused by a release build, so that Core is never handed
//! a fault there; the keyboard hook's panic raised by a key the plane sends
//! itself, so that no message reaches the hook thread from another thread;
//! and every other fault handed to Core.

use crate::protocol::InjectedFault;

/// What the plane answers `InjectFault` in a release build.
pub const FAULTS_REFUSED: &str = "a release build injects no fault";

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
    /// To the keyboard hook, by the fault key the plane sends.
    Hook,
    /// To Core, forwarded.
    Core(CoreFault),
}

/// Where `fault` goes in a build of kind `build`.
pub(super) const fn injecting(fault: InjectedFault, build: BuildKind) -> Injecting {
    if let BuildKind::Release = build {
        return Injecting::Refused;
    }
    match fault {
        InjectedFault::PanicHook => Injecting::Hook,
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

    /// A release build refuses every fault, raising none.
    #[test]
    fn a_release_build_refuses_every_fault() {
        for fault in EVERY {
            assert_eq!(
                injecting(fault, BuildKind::Release),
                Injecting::Refused,
                "{fault:?}"
            );
        }
    }

    /// A debug build sends the hook's panic to the hook and every other
    /// fault to Core, as itself.
    #[test]
    fn a_debug_build_sends_each_fault_to_its_raiser() {
        let sent: Vec<Injecting> = EVERY
            .iter()
            .map(|fault| injecting(*fault, BuildKind::Debug))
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
}
