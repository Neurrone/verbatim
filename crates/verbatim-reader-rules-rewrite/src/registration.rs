//! What a root has registered for events, and its answer: made on the
//! process's registration thread, which waits on each call, so that no
//! worker waits for a registration (`docs/design/protocol.md`, change 10).
//! The root asks with an effect and takes the answer as an input; each
//! registration has the one answer, which its process gives even when the
//! registration thread ends before it.

use verbatim_model::peer::RequestNumber;
use verbatim_model::request::FollowGroup;

use crate::platform::Call;
use crate::run::FollowedElement;

/// A registration a root asks for.
#[derive(Debug)]
pub enum Registering<E> {
    /// The listener's events of the whole desktop, at its start.
    Desktop,
    /// An outpost's follow: the events of each element, judged by its
    /// nearest window, for a group, under the follow's number.
    Follow {
        /// The follow's request.
        number: RequestNumber,
        /// The elements, each with its nearest window, which the reading
        /// worker found and the registration thread takes.
        elements: Vec<FollowedElement<E>>,
        /// Their group.
        group: FollowGroup,
    },
}

impl<E> Registering<E> {
    /// The answer it is given.
    #[must_use]
    pub const fn answered(&self, made: Call<()>) -> Registered {
        match self {
            Self::Desktop => Registered::Desktop(made),
            Self::Follow { number, .. } => Registered::Follow(*number, made),
        }
    }
}

/// Whether a registration was made: its one answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Registered {
    /// The desktop's, the listener's.
    Desktop(Call<()>),
    /// A follow's, an outpost's. Even one that failed may have registered
    /// some of its elements, so its follow still owes its removal.
    Follow(RequestNumber, Call<()>),
}
