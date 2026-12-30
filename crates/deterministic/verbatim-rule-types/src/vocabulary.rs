//! A closed list of names, and the one way to declare it.

use std::fmt::Debug;

use verbatim_model::{Role, State};

/// A closed list of names.
pub trait Vocabulary: Copy + Debug + PartialEq {
    /// The value of this name, or `None` for a name that is not in the list.
    fn named(name: &str) -> Option<Self>;
    /// Every name, for a suggestion.
    fn names() -> Vec<String>;
}

impl Vocabulary for Role {
    fn named(name: &str) -> Option<Self> {
        Self::named(name)
    }

    fn names() -> Vec<String> {
        Self::ALL.into_iter().map(Self::name).collect()
    }
}

impl Vocabulary for State {
    fn named(name: &str) -> Option<Self> {
        Self::named(name)
    }

    fn names() -> Vec<String> {
        Self::ALL.into_iter().map(Self::name).collect()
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The names in backticks on the design's line that starts so.
    fn listed(start: &str) -> Vec<String> {
        let design = include_str!("../../../../docs/design/extension-rules.md");
        let line = design
            .lines()
            .find(|line| line.starts_with(start))
            .unwrap_or_else(|| panic!("the design has no line starting {start}"));
        let names = line.split('`').skip(1).step_by(2);
        sorted(names.map(str::to_owned).collect())
    }

    fn sorted(mut names: Vec<String>) -> Vec<String> {
        names.sort();
        names
    }

    #[test]
    fn the_roles_and_states_are_those_the_design_lists() {
        assert_eq!(sorted(Role::names()), listed("- *Roles:*"));
        assert_eq!(sorted(State::names()), listed("- *States:*"));
    }
}
