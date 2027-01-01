//! The kinds that carry nothing.

use super::run::kept_behaviours;
use super::told::tell;
use super::{Carried, Made, On, RunKind, Runnable};
use crate::control_behaviours::behaviours::Judged;
use crate::features::events as lists;
use crate::machinery::commands_and_events::event_names::{Named, nvda_events};
use crate::machinery::commands_and_events::events::{Ended, Entry};
use crate::machinery::cx::Cx;

/// Declares each kind that carries nothing from the `bare` rows of [`nvda_events`]: its
/// name as a variant of [`Bare`], and as the type its list's handlers are lent, which
/// only this module makes.
macro_rules! bare {
    (
        bare: {$($(#[$doc:meta])* $kind:ident $text:literal [$test:ident] => $list:ident,)*}
        told: {$($told:tt)*}
        untaken: {$($untaken:tt)*}
    ) => {
        /// A kind that carries nothing, by its name.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
        pub enum Bare {
            $($(#[$doc])* $kind,)*
        }

        $(
            $(#[$doc])*
            #[derive(Debug)]
            pub struct $kind(());

            impl Carried for $kind {
                const KIND: Named = Named::$kind;
                const LIST: &'static [Entry<Self>] = lists::$list;
            }

            /// Made with no read: a focus-ancestry entry's behaviours are those
            /// kept since its commit, and any other control's are unread, since
            /// nothing tells them.
            impl Runnable for $kind {
                const RUNS: RunKind = RunKind::Bare(Bare::$kind);

                fn make<'a>(cx: &'a mut Cx, on: &'a On) -> Made<'a, Self> {
                    let kept = kept_behaviours(cx, on.ancestry_entry());
                    Box::pin(async move { Ok((kept.unwrap_or(Judged::UNREAD), Self(()))) })
                }
            }
        )*

        impl Bare {
            /// NVDA's name for it.
            pub(super) const fn named(self) -> Named {
                match self { $(Self::$kind => Named::$kind,)* }
            }

            /// Runs an event of it about `on`, as [`Cx::run_event`] does.
            pub(super) async fn run(self, cx: &mut Cx, on: &On) -> Result<(), Ended> {
                match self {
                    $(Self::$kind => cx.run_event::<$kind>(on).await,)*
                }
            }

            /// Runs a told event of it about `on`, a control with `behaviours`.
            pub(super) async fn told(
                self,
                cx: &mut Cx,
                on: &On,
                behaviours: Judged,
            ) -> Result<(), Ended> {
                match self {
                    $(Self::$kind => tell(cx, on, behaviours, $kind(())).await,)*
                }
            }
        }
    };
}

nvda_events!(bare);
