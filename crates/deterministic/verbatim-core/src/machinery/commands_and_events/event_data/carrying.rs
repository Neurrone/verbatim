//! The kinds whose handlers are lent what the event's tell brought.

use verbatim_model::{NotificationKind, NotificationProcessing};
use verbatim_protocol::peer::DesktopEvent;

use super::told::{tell, told_behaviours};
use super::{Carried, On};
use crate::features::events as lists;
use crate::machinery::commands_and_events::event::{Event, SourceEvent};
use crate::machinery::commands_and_events::event_names::{Named, nvda_events};
use crate::machinery::commands_and_events::events::{Ended, Entry};
use crate::machinery::cx::Cx;

/// Declares each kind that carries data from the `told` rows of [`nvda_events`], as a
/// variant of [`Carrying`]. The data is the type of its name, made by its `brought`.
macro_rules! carrying {
    (
        bare: {$($bare:tt)*}
        told: {$($(#[$doc:meta])* $kind:ident $text:literal [$test:ident] => $list:ident,)*}
        untaken: {$($untaken:tt)*}
    ) => {
        /// A kind that carries what its tell brought, by its name.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(super) enum Carrying {
            $($(#[$doc])* $kind,)*
        }

        $(impl Carried for $kind {
            const KIND: Named = Named::$kind;
            const LIST: &'static [Entry<Self>] = lists::$list;
        })*

        impl Carrying {
            /// Runs the event of it that `event` tells, nothing where the tell brought
            /// none of its data.
            pub(super) async fn told(
                self,
                cx: &mut Cx,
                event: &Event,
                on: &On,
            ) -> Result<(), Ended> {
                match self {
                    $(Self::$kind => {
                        let Some(data) = $kind::brought(event.source()) else {
                            return Ok(());
                        };
                        let Some(behaviours) = told_behaviours(cx, event, on) else {
                            return Ok(());
                        };
                        tell(cx, on, behaviours, data).await
                    })*
                }
            }
        }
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
}

impl Notification {
    /// What its tell brought.
    fn brought(event: &SourceEvent) -> Option<Self> {
        let SourceEvent::UiaDesktop(event) = event else {
            return None;
        };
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
}
