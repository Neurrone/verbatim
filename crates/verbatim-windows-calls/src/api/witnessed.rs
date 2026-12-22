//! The mark of an API whose every call a recording holds.

use super::replay::Replayed;
use super::{Gated, Recorded, Source};

mod sealed {
    /// Implemented by this module alone.
    pub trait Sealed {}
}

/// An API whose every call has its line in a recording: [`Recorded`], which
/// writes it, [`Replayed`], which is answered from it, and the gate over one
/// of them ([`Gated`]), and no other. A
/// body that the live process and the replay share takes its API by this, so
/// that Windows' own, whose answers no line would hold, does not compile
/// there. No other crate marks one of its own:
///
/// ```compile_fail,E0277
/// struct Raw;
/// impl verbatim_windows_calls::api::Witnessed for Raw {}
/// ```
///
/// Limit: a [`Recorded`] over a recorder that writes nothing has the mark
/// too, as that of a process that does not record must.
pub trait Witnessed: sealed::Sealed {}

impl<A> sealed::Sealed for Recorded<A> {}
impl<A> Witnessed for Recorded<A> {}

/// Its [`Gated::new`] takes only a marked API.
impl<A, C> sealed::Sealed for Gated<A, C> {}
impl<A, C> Witnessed for Gated<A, C> {}

impl<S: Source> sealed::Sealed for Replayed<S> {}
impl<S: Source> Witnessed for Replayed<S> {}
