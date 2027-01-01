//! A message to a child, sent only through its open pipe.

use verbatim_protocol::peer::PeerGeneration;

use super::Effect;
use crate::machinery::processes::links::{Open, ToChild};

impl Open {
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
    /// # use verbatim_core::{Effect, LaunchTicket, ToChild};
    /// # use verbatim_protocol::peer::{PeerGeneration, RequestNumber};
    /// # let generation = PeerGeneration(RequestNumber(NonZeroU64::MIN));
    /// let open = LaunchTicket::fixture(generation).launched(|_| {});
    /// let mut effects = Vec::new();
    /// let ping = ToChild::Unassigned(verbatim_protocol::peer::fixtures::ping(2));
    /// open.send(&mut effects, ping, None);
    /// effects.push(Effect::ClosePipe(open));
    /// ```
    ///
    /// A send after the close does not compile, nor does a copy of an earlier send
    /// made again after the close, nor a send made without its `Open`.
    pub fn send(
        &self,
        effects: &mut Vec<Effect>,
        message: ToChild,
        window: Option<verbatim_model::WindowHandle>,
    ) {
        let sending = Sending {
            generation: self.generation(),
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
