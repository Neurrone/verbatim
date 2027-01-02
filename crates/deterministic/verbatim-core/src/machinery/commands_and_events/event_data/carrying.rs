//! The kinds whose handlers are lent what the event's tell brought.

use verbatim_model::{NotificationKind, NotificationProcessing};
use verbatim_protocol::peer::{DesktopEvent, ProcessKey};

use super::Carried;
use crate::core::Core;
use crate::features::events as lists;
use crate::machinery::commands_and_events::event::SourceEvent;
use crate::machinery::commands_and_events::event_judging::TakenFrom;
use crate::machinery::commands_and_events::event_names::{Named, nvda_events};
use crate::machinery::commands_and_events::events::Entry;

/// Gives each kind that carries data, from the `told` rows of [`nvda_events`], its list. The
/// data is the type of its name, made by its `brought`, and lent as that variant of
/// [`FeatureEvent`](super::FeatureEvent).
macro_rules! carrying {
    (
        bare: {$($bare:tt)*}
        told: {$($(#[$doc:meta])* $kind:ident $text:literal [$test:ident] => $list:ident,)*}
        untaken: {$($untaken:tt)*}
    ) => {
        $(impl Carried for $kind {
            const KIND: Named = Named::$kind;
            const LIST: &'static [Entry<Self>] = lists::$list;
        })*
    };
}
nvda_events!(carrying);

/// A UI Automation notification, as told.
#[derive(Debug)]
pub struct Notification {
    text: String,
    kind: NotificationKind,
    processing: NotificationProcessing,
    activity: String,
    spoken_in: SpokenIn,
}

/// Where the focus has to be for a notification to be spoken.
#[derive(Clone, Copy, Debug)]
pub(crate) enum SpokenIn {
    /// Anywhere, as a rule takes it from any source.
    AnyProgram,
    /// In the program that its element is of.
    Program(ProcessKey),
    /// Nowhere: the program that its element is of was not read.
    Nowhere,
}

impl SpokenIn {
    /// Whether the committed focus is there.
    pub(crate) fn has_focus(core: &Core, this: &Self) -> bool {
        match this {
            Self::AnyProgram => true,
            Self::Program(key) => {
                (core.focus().focused()).is_some_and(|focus| focus.program() == Some(*key))
            }
            Self::Nowhere => false,
        }
    }
}

impl Notification {
    /// What its tell brought.
    pub(super) fn brought(event: &SourceEvent) -> Option<Self> {
        let SourceEvent::UiaDesktop(taken) = event else {
            return None;
        };
        let event = taken.event();
        let DesktopEvent::Notification {
            text,
            kind,
            processing,
            activity,
        } = event.other()?
        else {
            return None;
        };
        Some(Self {
            text: text.clone(),
            kind: *kind,
            processing: *processing,
            activity: activity.clone(),
            spoken_in: match taken.from() {
                TakenFrom::AnySource => SpokenIn::AnyProgram,
                TakenFrom::ItsKinds => {
                    (event.program_key()).map_or(SpokenIn::Nowhere, SpokenIn::Program)
                }
            },
        })
    }

    /// Its text.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Its kind.
    #[must_use]
    pub const fn kind(&self) -> NotificationKind {
        self.kind
    }

    /// How it asks to be processed.
    #[must_use]
    pub const fn processing(&self) -> NotificationProcessing {
        self.processing
    }

    /// Its activity id.
    #[must_use]
    pub fn activity(&self) -> &str {
        &self.activity
    }

    /// Where the focus has to be for it to be spoken.
    pub(crate) const fn spoken_in(&self) -> SpokenIn {
        self.spoken_in
    }
}
