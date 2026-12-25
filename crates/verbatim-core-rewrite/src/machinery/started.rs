//! What Core says of each entry of its queue as the entry's job starts
//! running, for the control plane's event stream.
//! Nothing in Core decides from it.

use verbatim_model::{TraceId, WindowHandle};
use verbatim_protocol::peer::{
    EventKind, NoAnswer, NodeRef, NodeWindow, ProcessKey, ServedBy, Time,
};

use super::event::Event;
use super::thing::window_of;

/// An entry whose job starts running: told once, whatever it later waits for
/// or pauses in. It holds no text of an application.
#[derive(Clone, Copy, Debug)]
pub struct Started {
    pub(super) trace: TraceId,
    pub(super) at: Time,
    pub(super) job: &'static str,
    pub(super) event: Option<EventKind>,
    pub(super) place: StartedPlace,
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
        place: StartedPlace,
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
    pub const fn into_parts(
        self,
    ) -> (TraceId, Time, &'static str, Option<EventKind>, StartedPlace) {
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
    pub const fn place(&self) -> StartedPlace {
        self.place
    }
}

/// What an entry is about, as far as its job holds it as it starts.
#[derive(Clone, Copy, Debug)]
pub enum StartedPlace {
    /// A window, and what serves it.
    Window {
        /// What serves it.
        program: ServedBy,
        /// The window.
        window: WindowHandle,
    },
    /// A program, with no window named.
    Program(ProcessKey),
    /// A program whose event's window could not be read.
    WindowUnread {
        /// The program.
        program: ProcessKey,
        /// Why.
        why: NoAnswer,
    },
    /// The job holds no program and no window.
    Nowhere,
}

impl StartedPlace {
    /// Where `event` was told of.
    pub(crate) fn of_event<O>(event: &Event<O>) -> Self {
        let program = event.program();
        match event.window() {
            Err(why) => Self::WindowUnread { program, why: *why },
            window @ Ok(_) => match window_of(window, program) {
                Some(window) => Self::Window {
                    program: window.process,
                    window: window.handle,
                },
                None => Self::Program(program),
            },
        }
    }

    /// The window `window`.
    pub(crate) const fn of_window(window: &NodeWindow) -> Self {
        Self::Window {
            program: window.process,
            window: window.handle,
        }
    }

    /// The window of `node`.
    pub(crate) fn of_node(node: &NodeRef) -> Self {
        match node.object().window() {
            Some(window) => Self::Window {
                program: window.process,
                window: window.handle,
            },
            None => Self::Nowhere,
        }
    }
}
