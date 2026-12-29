//! What a rule can name of a window beside its classes. A new fact is a row of
//! [`window_facts`](crate::window_facts), which its form in a rule file, its
//! test and its place among a judgement's facts are made from. Who tells the
//! answer to a judgement is by the row's group.

use serde::{Deserialize, Serialize};

use crate::list::OneOrMore;
use crate::names;

/// Each fact a rule can name of a window beside its classes, handed to the
/// macro `$then` after `$with`. The group it stands in is its [`ToldBy`]:
///
/// - `Window`: its last part is the field of
///   [`RawWindow`](verbatim_model::window::RawWindow) that holds it, and the row
///   is all that a judgement needs.
/// - `Program`: it is asked for last. The row alone is never answered: whoever
///   judges a window must also be told that a rule waits for it, and tell it.
///   The compiler asks for the first, in `OpenWindow::ask` of
///   `verbatim-rule-matcher`; the second is a field of its `WindowJudge`, told
///   in `WindowJudge::table`.
/// - `Windows`: no control is asked, and each table of answers is made with it.
///
/// A row is the fact's name in a rule file, how it is tested, and the answer. A
/// fact that a window can lack is tested by an [`OrMissing`](crate::OrMissing)
/// and answered by an `Option`.
#[macro_export]
macro_rules! window_facts {
    ($then:ident! { $($with:tt)* }) => {
        $then! {
            $($with)*
            Window {
                /// The window's control id, 0 for a window without one.
                WindowControlId = "window-control-id":
                    $crate::OneOrMore<$crate::NumberTest>, control_id: i32;
            }
            Program {
                /// The version of the program that owns the window, if it has
                /// one.
                ApplicationVersion = "application-version":
                    $crate::OrMissing<$crate::VersionTest>,
                    application_version: Option<::verbatim_model::ProgramVersion>;
            }
            Windows {
                /// Windows' build.
                WindowsBuild = "windows-build":
                    $crate::OneOrMore<$crate::NumberTest>, windows_build: u32;
            }
        }
    };
}

/// The tests of a fact that a window can lack.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OrMissing<T> {
    /// It has one, which passes every one of these.
    Is(OneOrMore<T>),
    /// It has none.
    Missing,
}

/// Who tells a fact of a window beside its classes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToldBy {
    /// Windows, with the window itself, so whoever judges the window has it.
    Window,
    /// The file of the window's program, which is opened for it.
    Program,
    /// Windows, of itself.
    Windows,
}

/// How a fact of a window is tested.
trait FactTest: Sized {
    /// The test that there is none, for a fact that can be missing.
    const MISSING: Option<Self>;
}

impl<T> FactTest for OneOrMore<T> {
    const MISSING: Option<Self> = None;
}

impl<T> FactTest for OrMissing<T> {
    const MISSING: Option<Self> = Some(Self::Missing);
}

macro_rules! declare {
    ($($group:ident { $(
        $(#[doc = $doc:literal])+
        $fact:ident = $name:literal: $test:ty, $field:ident: $answer:ty;
    )+ })+) => {
        names! {
            /// The name of a fact of a window beside its classes.
            FurtherName { $($($fact = $name,)+)+ }
        }

        /// A test of what is known of a window beside its classes.
        #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
        pub enum FurtherFact {
            $($($(#[doc = $doc])+ $fact($test),)+)+
        }

        impl FurtherFact {
            /// Which fact it tests.
            #[must_use]
            pub const fn name(&self) -> FurtherName {
                match self {
                    $($(Self::$fact(_) => FurtherName::$fact,)+)+
                }
            }
        }

        impl FurtherName {
            /// Who tells it.
            #[must_use]
            pub const fn told_by(self) -> ToldBy {
                match self {
                    $($(Self::$fact => ToldBy::$group,)+)+
                }
            }

            /// The test that there is none, or `None` for a fact that is never
            /// missing.
            #[must_use]
            pub fn missing(self) -> Option<FurtherFact> {
                match self {
                    $($(Self::$fact => {
                        <$test as FactTest>::MISSING.map(FurtherFact::$fact)
                    })+)+
                }
            }
        }
    };
}

window_facts! { declare! {} }
