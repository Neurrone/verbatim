//! A child Core's shell opens: its launch's ticket, and its open pipe.

use verbatim_protocol::peer::PeerGeneration;

/// What kind of process a launch starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ChildKind {
    /// The focus listener.
    Listener,
    /// An outpost, which is told its program once it runs.
    Outpost,
}

/// A launch's one answer, given in [`ShellAct::Launch`](crate::ShellAct::Launch) and handed back
/// once: as the [`Open`] pipe of its child, or in its failure. Only the
/// reducer makes one, for a generation it has just minted, so no
/// generation is launched twice.
#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct LaunchTicket(PeerGeneration);

impl LaunchTicket {
    /// The launch of `generation`, which the reducer has just minted.
    pub(in crate::machinery) const fn new(generation: PeerGeneration) -> Self {
        Self(generation)
    }

    /// The generation it launches.
    #[must_use]
    pub const fn generation(&self) -> PeerGeneration {
        self.0
    }

    /// Its child runs: its pipe is open, until [`Effect::ClosePipe`](crate::Effect::ClosePipe)
    /// takes it. `stray` is what a drop of the pipe undischarged does
    /// ([`Open`]).
    #[must_use]
    pub fn launched(self, stray: impl FnOnce(PeerGeneration) + Send + 'static) -> Open {
        Open {
            generation: self.0,
            stray: Some(Box::new(stray)),
        }
    }
}

/// Only a test of a shell, which runs no reducer, launches by itself.
#[cfg(feature = "sim")]
impl LaunchTicket {
    /// The launch of `generation`, which no reducer asked for.
    #[must_use]
    pub const fn fixture(generation: PeerGeneration) -> Self {
        Self(generation)
    }
}

/// A launched child's open pipe, made only from its launch's ticket and
/// taken by the one [`Effect::ClosePipe`](crate::Effect::ClosePipe) that closes it, so that no pipe
/// is closed twice or before its child runs.
///
/// Its one way out is [`Open::close`], as its pipe is closed. Dropped
/// anywhere else, it would leave its child running with nothing to end it:
/// that is a defect, and the drop hands its generation to the `stray` its
/// maker gave ([`LaunchTicket::launched`]), which in Core's shell logs the
/// defect and ends the child, and in a test fails the test.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Open {
    generation: PeerGeneration,
    /// What its drop does, until [`Open::close`] discharges it.
    #[serde(with = "crate::machinery::saved::stray")]
    stray: Option<Stray>,
}

/// What a drop of an [`Open`] undischarged does, given its generation.
type Stray = Box<dyn FnOnce(PeerGeneration) + Send>;

impl Open {
    /// The generation of the child.
    #[must_use]
    pub const fn generation(&self) -> PeerGeneration {
        self.generation
    }

    /// Discharges it, as its pipe is closed, and gives its generation.
    #[must_use]
    pub fn close(mut self) -> PeerGeneration {
        self.stray = None;
        self.generation
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        if let Some(stray) = self.stray.take() {
            stray(self.generation);
        }
    }
}

impl PartialEq for Open {
    fn eq(&self, other: &Self) -> bool {
        self.generation == other.generation
    }
}

impl Eq for Open {}

impl std::fmt::Debug for Open {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_tuple("Open")
            .field(&self.generation)
            .finish()
    }
}
