//! A child Core's shell opens: its launch's ticket, its open pipe, and the
//! sending of one message.

use verbatim_protocol::peer::PeerGeneration;

use super::pair::ToChild;
use crate::machinery::reducer::Effect;

/// What kind of process a launch starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ChildKind {
    /// The focus listener.
    Listener,
    /// An outpost, which is told its program once it runs.
    Outpost,
}

/// A launch's one answer, given in [`Effect::Launch`] and handed back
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

    /// Its child runs: its pipe is open, until [`Effect::ClosePipe`]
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
/// taken by the one [`Effect::ClosePipe`] that closes it, so that no pipe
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

    /// Has Core's shell send its child `message`, unless `window`, the
    /// window of the request it asks, is hung: the one way an
    /// [`Effect::Send`] is made, pushed onto `effects` in the same call, its
    /// [`Sending`] made by nothing else and copied by nothing. So a send is
    /// made only while the pipe is open: once [`Effect::ClosePipe`] has
    /// taken the `Open`, nothing can make one for its child. What the types
    /// leave open is a reorder: a send already made, moved behind the close
    /// in the list, which Core never does, as it only appends to its
    /// effects.
    ///
    /// ```
    /// # use std::num::NonZeroU64;
    /// # use verbatim_core_rewrite::{Effect, LaunchTicket, ToChild};
    /// # use verbatim_protocol::peer::message::{Handled, ToUnassignedOutpost};
    /// # use verbatim_protocol::peer::{PeerGeneration, RequestNumber};
    /// # let generation = PeerGeneration(RequestNumber(NonZeroU64::MIN));
    /// # let number = RequestNumber(NonZeroU64::MIN);
    /// # let handled = Handled::NoneYet;
    /// # let trace = verbatim_protocol::peer::fixtures::TRACE;
    /// let open = LaunchTicket::fixture(generation).launched(|_| {});
    /// let mut effects = Vec::new();
    /// let ping = ToUnassignedOutpost::Ping { number, deadline: None, handled, trace };
    /// let ping = ToChild::Unassigned(ping);
    /// open.send(&mut effects, ping, None);
    /// effects.push(Effect::ClosePipe(open));
    /// ```
    ///
    /// A send after the close does not compile:
    ///
    /// ```compile_fail,E0382
    /// # use std::num::NonZeroU64;
    /// # use verbatim_core_rewrite::{Effect, LaunchTicket, ToChild};
    /// # use verbatim_protocol::peer::message::{Handled, ToUnassignedOutpost};
    /// # use verbatim_protocol::peer::{PeerGeneration, RequestNumber};
    /// # let generation = PeerGeneration(RequestNumber(NonZeroU64::MIN));
    /// # let number = RequestNumber(NonZeroU64::MIN);
    /// # let handled = Handled::NoneYet;
    /// # let trace = verbatim_protocol::peer::fixtures::TRACE;
    /// let open = LaunchTicket::fixture(generation).launched(|_| {});
    /// let mut effects = Vec::new();
    /// let ping = ToUnassignedOutpost::Ping { number, deadline: None, handled, trace };
    /// let ping = ToChild::Unassigned(ping);
    /// effects.push(Effect::ClosePipe(open));
    /// open.send(&mut effects, ping, None);
    /// ```
    ///
    /// Nor does a copy of an earlier send, made again after the close:
    ///
    /// ```compile_fail,E0507
    /// # use std::num::NonZeroU64;
    /// # use verbatim_core_rewrite::{Effect, LaunchTicket, ToChild};
    /// # use verbatim_protocol::peer::message::{Handled, ToUnassignedOutpost};
    /// # use verbatim_protocol::peer::{PeerGeneration, RequestNumber};
    /// # let generation = PeerGeneration(RequestNumber(NonZeroU64::MIN));
    /// # let number = RequestNumber(NonZeroU64::MIN);
    /// # let handled = Handled::NoneYet;
    /// # let trace = verbatim_protocol::peer::fixtures::TRACE;
    /// let open = LaunchTicket::fixture(generation).launched(|_| {});
    /// let mut effects = Vec::new();
    /// let ping = ToUnassignedOutpost::Ping { number, deadline: None, handled, trace };
    /// let ping = ToChild::Unassigned(ping);
    /// open.send(&mut effects, ping, None);
    /// let Some(Effect::Send(sending)) = effects.first() else {
    ///     return;
    /// };
    /// let copy = *sending;
    /// effects.push(Effect::ClosePipe(open));
    /// effects.push(Effect::Send(copy));
    /// ```
    ///
    /// Nor does a send made without its `Open`:
    ///
    /// ```compile_fail,E0451
    /// # use std::num::NonZeroU64;
    /// # use verbatim_core_rewrite::{Effect, Sending, ToChild};
    /// # use verbatim_protocol::peer::message::{Handled, ToUnassignedOutpost};
    /// # use verbatim_protocol::peer::{PeerGeneration, RequestNumber};
    /// # let generation = PeerGeneration(RequestNumber(NonZeroU64::MIN));
    /// # let number = RequestNumber(NonZeroU64::MIN);
    /// # let handled = Handled::NoneYet;
    /// # let trace = verbatim_protocol::peer::fixtures::TRACE;
    /// let ping = ToUnassignedOutpost::Ping { number, deadline: None, handled, trace };
    /// let message = ToChild::Unassigned(ping);
    /// let send = Effect::Send(Sending { generation, message, window: None });
    /// ```
    pub fn send(
        &self,
        effects: &mut Vec<Effect>,
        message: ToChild,
        window: Option<verbatim_model::WindowHandle>,
    ) {
        let sending = Sending {
            generation: self.generation,
            message,
            window,
        };
        effects.push(Effect::Send(sending));
    }
}

/// What an [`Effect::Send`] sends, which only [`Open::send`] makes: the
/// child, its message, and the window of the request it asks, if any.
pub struct Sending {
    generation: PeerGeneration,
    message: ToChild,
    window: Option<verbatim_model::WindowHandle>,
}

impl Sending {
    /// The child's generation, whose pipe Core's shell writes to.
    #[must_use]
    pub const fn generation(&self) -> PeerGeneration {
        self.generation
    }

    /// The message.
    #[must_use]
    pub const fn message(&self) -> &ToChild {
        &self.message
    }

    /// The window of the request it asks, which is not written if hung.
    #[must_use]
    pub const fn window(&self) -> Option<verbatim_model::WindowHandle> {
        self.window
    }

    /// Its child's generation, its message and its window, for the shell
    /// that sends it.
    #[must_use]
    pub fn into_parts(
        self,
    ) -> (
        PeerGeneration,
        ToChild,
        Option<verbatim_model::WindowHandle>,
    ) {
        (self.generation, self.message, self.window)
    }
}

impl std::fmt::Debug for Sending {
    /// As the three fields of the tuple variant it replaced, so that a log
    /// of `Effect::Send` reads `Send(generation, message, window)`.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "{:?}, {:?}, {:?}",
            self.generation, self.message, self.window
        )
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
