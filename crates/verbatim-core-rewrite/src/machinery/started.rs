//! What Core says of each entry of its queue as the entry's job starts
//! running, for the control plane's event stream.
//! Nothing in Core decides from it.

use verbatim_control_protocol::JobPlace;
use verbatim_model::TraceId;
use verbatim_protocol::peer::{EventKind, NodeRef, NodeWindow, Time};

use super::event::Event;
use super::thing::window_of;

/// What an entry is about, as far as its job holds it as it starts: the control
/// protocol's own type, by the name the jobs give it.
pub(crate) use verbatim_control_protocol::JobPlace as StartedPlace;

/// An entry whose job starts running: told once, whatever it later waits for
/// or pauses in. It holds no text of an application.
#[derive(Clone, Copy, Debug)]
pub struct Started {
    pub(super) trace: TraceId,
    pub(super) at: Time,
    pub(super) job: &'static str,
    pub(super) event: Option<EventKind>,
    pub(super) place: JobPlace,
}

impl Started {
    /// An entry of `trace` whose job `job` started at `at`, come from `event`
    /// and about `place`, for a test of what reads one.
    #[cfg(feature = "sim")]
    #[must_use]
    pub const fn fixture(
        (trace, at): (TraceId, Time),
        job: &'static str,
        event: Option<EventKind>,
        place: JobPlace,
    ) -> Self {
        Self {
            trace,
            at,
            job,
            event,
            place,
        }
    }

    /// Its trace, the step it started in, its job, its event's kind and
    /// what it is about, taken apart. Each field is named, so that a field added does not compile until
    /// the shell writes it to the control protocol.
    #[must_use]
    pub const fn into_parts(self) -> (TraceId, Time, &'static str, Option<EventKind>, JobPlace) {
        let Self {
            trace,
            at,
            job,
            event,
            place,
        } = self;
        (trace, at, job, event, place)
    }

    /// The entry's trace.
    #[must_use]
    pub const fn trace(&self) -> TraceId {
        self.trace
    }

    /// The step its job started in, so entries of one step share it.
    #[must_use]
    pub const fn at(&self) -> Time {
        self.at
    }

    /// Its job's name.
    #[must_use]
    pub const fn job(&self) -> &'static str {
        self.job
    }

    /// The kind of the event it came from, `None` for one from no event.
    #[must_use]
    pub const fn event(&self) -> Option<EventKind> {
        self.event
    }

    /// What it is about.
    #[must_use]
    pub const fn place(&self) -> JobPlace {
        self.place
    }
}

/// Where `event` was told of.
pub(crate) fn place_of_event<O>(event: &Event<O>) -> StartedPlace {
    let program = event.program();
    match event.window() {
        Err(why) => StartedPlace::WindowUnread { program, why: *why },
        window @ Ok(_) => match window_of(window, program) {
            Some(window) => StartedPlace::Window {
                served_by: window.process,
                window: window.handle,
            },
            None => StartedPlace::Program(program),
        },
    }
}

/// The window `window`.
pub(crate) const fn place_of_window(window: &NodeWindow) -> StartedPlace {
    StartedPlace::Window {
        served_by: window.process,
        window: window.handle,
    }
}

/// The window of `node`.
pub(crate) fn place_of_node(node: &NodeRef) -> StartedPlace {
    match node.object().window() {
        Some(window) => StartedPlace::Window {
            served_by: window.process,
            window: window.handle,
        },
        None => StartedPlace::Nowhere,
    }
}
