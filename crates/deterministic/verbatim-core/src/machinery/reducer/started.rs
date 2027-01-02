//! What Core says of each entry of its queue as the entry's job starts
//! running, for the control plane's event stream.
//! Nothing in Core decides from it.

use verbatim_control_protocol::JobPlace;
use verbatim_model::TraceId;
use verbatim_protocol::peer::{EventKind, NodeRef, NodeWindow, ProgramOf, Time};

use crate::machinery::commands_and_events::event::ToldIn;
use crate::machinery::processes::question_subject::served;

/// What a job is about, as far as it holds it as it starts.
#[derive(Clone, Copy, Debug)]
pub struct About {
    /// The kind of the event it came from, `None` for one from no event.
    pub(in crate::machinery) event: Option<EventKind>,
    /// The window or program it is about.
    pub(in crate::machinery) place: JobPlace,
}

impl About {
    /// Of a job that came from no event and names no window and no program.
    pub(crate) const NOTHING: Self = Self::place(JobPlace::Nowhere);

    /// Of a job that came from no event, about `place`.
    pub(crate) const fn place(place: JobPlace) -> Self {
        Self { event: None, place }
    }

    /// Of a job of an event of `kind`, which was told in `window`, or in none, served by
    /// `process`.
    pub(in crate::machinery) fn told(kind: EventKind, (window, process): ToldIn<'_>) -> Self {
        let place = match window {
            Err(why) => JobPlace::WindowUnread {
                program: process,
                why,
            },
            Ok(Some(facts)) => place_of_window(&served(facts, process, ProgramOf::NotRead)),
            Ok(None) => JobPlace::Program(process),
        };
        Self {
            event: Some(kind),
            place,
        }
    }
}

/// An entry whose job starts running: told once, whatever it later waits for
/// or pauses in. It holds no text of an application.
#[derive(Clone, Copy, Debug)]
pub struct Started {
    pub(super) trace: TraceId,
    pub(super) at: Time,
    pub(super) job: &'static str,
    pub(super) about: About,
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
            about: About { event, place },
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
            about: About { event, place },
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
        self.about.event
    }

    /// What it is about.
    #[must_use]
    pub const fn place(&self) -> JobPlace {
        self.about.place
    }
}

/// The window `window`.
pub(crate) const fn place_of_window(window: &NodeWindow) -> JobPlace {
    JobPlace::Window {
        served_by: window.process,
        window: window.handle,
    }
}

/// The window of `node`.
pub(crate) fn place_of_node(node: &NodeRef) -> JobPlace {
    match node.object().window() {
        Some(window) => JobPlace::Window {
            served_by: window.process,
            window: window.handle,
        },
        None => JobPlace::Nowhere,
    }
}
