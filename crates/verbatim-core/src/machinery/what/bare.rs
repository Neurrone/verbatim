//! The kinds that carry nothing.

use super::run::kept_behaviours;
use super::told::tell;
use super::{Carried, Made, On, RunKind, Runnable};
use crate::features::events as lists;
use crate::machinery::cx::Cx;
use crate::machinery::events::{Ended, Entry};
use crate::machinery::named::Named;
use crate::objects::behaviours::Judged;

/// Declares each kind that carries nothing by its name and its list: the name
/// as a variant of [`Bare`], and as the type its list's handlers are lent,
/// which only this module makes.
macro_rules! bare {
    ($($(#[$doc:meta])* $kind:ident => $list:ident,)*) => {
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
                const KIND: Named = Named::Bare(Bare::$kind);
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

bare! {
    /// An alert: `alert`.
    Alert => ALERT,
    /// A selection: `selection`.
    Selection => SELECTION,
    /// An addition to a selection: `selectionAdd`.
    SelectionAdd => SELECTION_ADD,
    /// A removal from a selection: `selectionRemove`.
    SelectionRemove => SELECTION_REMOVE,
    /// A change of the selection within a control: `selectionWithIn`.
    SelectionWithin => SELECTION_WITHIN,
    /// A control shown: `show`.
    Show => SHOW,
    /// A control hidden: `hide`.
    Hide => HIDE,
    /// A caret moved: `caret`.
    Caret => CARET,
    /// A change of text: `textChange`.
    TextChange => TEXT_CHANGE,
    /// A UI Automation element selected: `UIA_elementSelected`.
    ElementSelected => ELEMENT_SELECTED,
    /// A UI Automation window opened: `UIA_window_windowOpen`.
    WindowOpened => WINDOW_OPENED,
}
