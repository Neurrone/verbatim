//! A closed list of names, and the one way to declare it.

use std::fmt::Debug;

/// A closed list of names.
pub trait Vocabulary: Copy + Debug + PartialEq {
    /// The value of this name, or `None` for a name that is not in the list.
    fn named(name: &str) -> Option<Self>;
    /// Every name, for a suggestion.
    fn names() -> Vec<String>;
    /// Whether it is of the design alone: nothing in Verbatim has it yet.
    fn is_planned(self) -> bool {
        false
    }
}

/// Declares closed lists of names, each an enum with its names in a rule file
/// and its [`Vocabulary`](crate::Vocabulary).
#[macro_export]
macro_rules! names {
    ($($(#[$meta:meta])* $kind:ident { $($variant:ident = $name:literal,)+ })+) => {$(
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum $kind {
            $(#[doc = concat!("`", $name, "`.")] $variant,)+
        }

        impl $kind {
            /// Every one, in the design's order.
            pub const ALL: &[Self] = &[$(Self::$variant),+];

            /// Its name in a rule file.
            #[must_use]
            pub const fn name(self) -> &'static str {
                match self { $(Self::$variant => $name),+ }
            }
        }

        impl $crate::Vocabulary for $kind {
            fn named(name: &str) -> Option<Self> {
                match name { $($name => Some(Self::$variant),)+ _ => None }
            }

            fn names() -> Vec<String> {
                Self::ALL.iter().map(|each| each.name().to_owned()).collect()
            }
        }
    )+};
}
