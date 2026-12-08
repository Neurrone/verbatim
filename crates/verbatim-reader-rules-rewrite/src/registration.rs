//! What a root has registered for events: made on the process's
//! registration thread, which waits on each call, so that no worker waits
//! for a registration (`docs/design/protocol.md`, change 10). The root asks
//! with an effect of its role's and takes the answer as an input; each
//! registration has the one answer, which its process gives even when the
//! registration thread ends before it. The listener registers for the
//! desktop's events ([`crate::role::ListenerAsks::RegisterDesktop`]), an
//! outpost for a follow's ([`Following`]).

use verbatim_model::peer::RequestNumber;
use verbatim_model::request::FollowGroup;

use crate::run::FollowedElement;

/// An outpost's follow to register: the events of each element, judged by
/// its nearest window, for a group, under the follow's number.
#[derive(Debug)]
pub struct Following<E> {
    /// The follow's request.
    pub number: RequestNumber,
    /// The elements, each with its nearest window, which the reading worker
    /// found and the registration thread takes.
    pub elements: Vec<FollowedElement<E>>,
    /// Their group.
    pub group: FollowGroup,
}
