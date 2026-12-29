//! What the declaration of a section of the settings file becomes. A row is a
//! setting: its docs, field, type and default, then how it stands to NVDA's or, for
//! what is itself a section, that one's own rows.

use std::collections::BTreeMap;

use verbatim_model::{Bounded, ReaderSettings};

use crate::nvda::Against;
use crate::{OutOfRange, SpellingConfig};

/// Keys of the settings file, each with its sections', and how each stands to
/// NVDA's.
pub(crate) type Keys = Vec<(String, Against)>;

/// A section of the settings file, or the file.
pub(crate) trait Section {
    /// Its keys in the file's order, `at` being its own, which is empty for the file.
    fn keys(at: &str) -> Keys;
}

/// What stands in a row after its default.
pub(crate) trait Stands {
    /// The keys that the row whose key is `at` adds to its section's.
    fn keys(self, at: &str) -> Keys;
}

impl Stands for Against {
    fn keys(self, at: &str) -> Keys {
        vec![(at.to_owned(), self)]
    }
}

/// A section's, [`Section::keys`] of its type.
impl<F: FnOnce(&str) -> Keys> Stands for F {
    fn keys(self, at: &str) -> Keys {
        self(at)
    }
}

/// What the settings file has at a key. A type of setting has to say how its
/// numbers are judged, so a plain number, which has no range, is none.
pub(crate) trait Held {
    /// Adds each number in it that is beyond its setting's range to `told`, `key`
    /// being its own key with its section's.
    fn beyond(&self, key: &str, told: &mut Vec<OutOfRange>);
}

impl<const LEAST: i16, const MOST: i16> Held for Bounded<LEAST, MOST> {
    fn beyond(&self, key: &str, told: &mut Vec<OutOfRange>) {
        told.extend(Self::beyond(*self).map(|written| OutOfRange {
            setting: key.to_owned(),
            written,
            used: self.get(),
        }));
    }
}

impl Held for BTreeMap<String, SpellingConfig> {
    fn beyond(&self, key: &str, told: &mut Vec<OutOfRange>) {
        for (synth, spelling) in self {
            spelling.beyond(&format!("{key}.{synth}"), told);
        }
    }
}

/// Says of each type that it holds no number the settings file judges.
macro_rules! no_number {
    ($($type:ty),+ $(,)?) => {$(
        impl $crate::declare::Held for $type {
            fn beyond(&self, _key: &str, _told: &mut Vec<$crate::OutOfRange>) {}
        }
    )+};
}
pub(crate) use no_number;

/// `field`'s key in the section `section`, which is empty for the file.
pub(crate) fn key(section: &str, field: &str) -> String {
    if section.is_empty() {
        field.to_owned()
    } else {
        format!("{section}.{field}")
    }
}

/// Declares a section as a type with a field for each row, its default, its
/// [`Section`] and its [`Held`]. `of` does the last two alone, for a type declared
/// elsewhere.
macro_rules! section {
    (
        $(#[$meta:meta])*
        $vis:vis struct $section:ident {
            $(
                $(#[$doc:meta])*
                $field:ident: $type:ty = $default:expr, $stands:expr;
            )*
        }
    ) => {
        $(#[$meta])*
        $vis struct $section {
            $( $(#[$doc])* $vis $field: $type, )*
        }

        impl Default for $section {
            fn default() -> Self {
                Self { $( $field: $default, )* }
            }
        }

        $crate::declare::section!(of $section { $( $field, $stands; )* });
    };
    (of $section:ident { $( $field:ident, $stands:expr; )* }) => {
        impl $crate::declare::Section for $section {
            fn keys(at: &str) -> $crate::declare::Keys {
                let mut keys = Vec::new();
                $( keys.extend($crate::declare::Stands::keys(
                    $stands,
                    &$crate::declare::key(at, stringify!($field)),
                )); )*
                keys
            }
        }

        impl $crate::declare::Held for $section {
            fn beyond(&self, key: &str, told: &mut Vec<$crate::OutOfRange>) {
                $( $crate::declare::Held::beyond(
                    &self.$field,
                    &$crate::declare::key(key, stringify!($field)),
                    told,
                ); )*
            }
        }
    };
}
pub(crate) use section;

/// Declares a section some of whose settings go to their reader together, as one
/// field of it, though the file has them beside the others: the section's type, the
/// type of those, and the section as the file has it. Rows are in the file's order,
/// and `in` names the field for one of those.
///
/// The section is read as the file has it so that a value of the wrong type is told
/// of at its own line, which serde's `flatten` would lose.
macro_rules! grouped_section {
    (
        $(#[$meta:meta])*
        pub struct $section:ident, written $written:ident;
        $(#[$group_field_meta:meta])*
        $group:ident:
        $(#[$group_meta:meta])*
        pub struct $group_type:ident;
        { $($rows:tt)* }
    ) => {
        $crate::declare::grouped_section!(@rows [
            [$(#[$meta])*] $section, $written,
            [$(#[$group_field_meta])*] $group: [$(#[$group_meta])*] $group_type
        ] [] [] [] $($rows)*);
    };
    (@rows $head:tt [$($all:tt)*] [$($own:tt)*] [$($grouped:tt)*]
        $(#[$doc:meta])* in $group:ident $field:ident: $type:ty = $default:expr, $stands:expr;
        $($rest:tt)*
    ) => {
        $crate::declare::grouped_section!(@rows $head
            [$($all)* { $field: $type = $default, $stands }]
            [$($own)*]
            [$($grouped)* { $group [$(#[$doc])*] $field: $type }]
            $($rest)*);
    };
    (@rows $head:tt [$($all:tt)*] [$($own:tt)*] [$($grouped:tt)*]
        $(#[$doc:meta])* $field:ident: $type:ty = $default:expr, $stands:expr;
        $($rest:tt)*
    ) => {
        $crate::declare::grouped_section!(@rows $head
            [$($all)* { $field: $type = $default, $stands }]
            [$($own)* { [$(#[$doc])*] $field: $type }]
            [$($grouped)*]
            $($rest)*);
    };
    (@rows [
            [$(#[$meta:meta])*] $section:ident, $written:ident,
            [$(#[$group_field_meta:meta])*] $group:ident:
            [$(#[$group_meta:meta])*] $group_type:ident
        ]
        [$({ $field:ident: $type:ty = $default:expr, $stands:expr })*]
        [$({ [$(#[$own_doc:meta])*] $own:ident: $own_type:ty })*]
        [$({ $in:ident [$(#[$grouped_doc:meta])*] $grouped:ident: $grouped_type:ty })*]
    ) => {
        $crate::declare::section! {
            #[derive(Serialize, Deserialize)]
            #[serde(default)]
            struct $written {
                $( $field: $type = $default, $stands; )*
            }
        }

        $(#[$meta])*
        pub struct $section {
            $( $(#[$own_doc])* pub $own: $own_type, )*
            $(#[$group_field_meta])*
            pub $group: $group_type,
        }

        $(#[$group_meta])*
        pub struct $group_type {
            $( $(#[$grouped_doc])* pub $grouped: $grouped_type, )*
        }

        impl Default for $section {
            fn default() -> Self {
                $written::default().into()
            }
        }

        impl Default for $group_type {
            fn default() -> Self {
                $section::default().$group
            }
        }

        impl From<$section> for $written {
            fn from(section: $section) -> Self {
                Self {
                    $( $own: section.$own, )*
                    $( $grouped: section.$in.$grouped, )*
                }
            }
        }

        impl From<$written> for $section {
            fn from(written: $written) -> Self {
                Self {
                    $( $own: written.$own, )*
                    $group: $group_type { $( $grouped: written.$grouped, )* },
                }
            }
        }

        impl $crate::declare::Held for $section {
            fn beyond(&self, key: &str, told: &mut Vec<$crate::OutOfRange>) {
                $crate::declare::Held::beyond(&$written::from(self.clone()), key, told);
            }
        }

        impl $crate::declare::Section for $section {
            fn keys(at: &str) -> $crate::declare::Keys {
                <$written as $crate::declare::Section>::keys(at)
            }
        }
    };
}
pub(crate) use grouped_section;

/// Declares the whole file: its type, and the file as it is written, in which the
/// section marked with `as` is of that type until the rest is read.
macro_rules! file {
    (
        $(#[$meta:meta])*
        pub struct $file:ident, written $written:ident, its $keys:ident read last {
            $(
                $(#[$doc:meta])*
                $field:ident: $type:ty $(as $as:ty)? = $default:expr, $stands:expr;
            )*
        }
    ) => {
        $crate::declare::section! {
            $(#[$meta])*
            pub struct $file {
                $( $(#[$doc])* $field: $type = $default, $stands; )*
            }
        }

        /// [`Settings`] as the file writes them, each field as it is there, apart
        /// from the Verbatim keys, which are read by the file's keyboard layout.
        #[derive(Deserialize)]
        #[serde(default)]
        pub(crate) struct $written {
            $( pub(crate) $field: $crate::declare::file!(@written $type $(, $as)?), )*
        }

        impl Default for $written {
            fn default() -> Self {
                Self { $( $field: $crate::declare::file!(@default $default $(, $as)?), )* }
            }
        }

        impl $written {
            /// The settings it writes, its Verbatim keys read as `keys`.
            pub(crate) fn with(self, keys: $keys) -> $file {
                $file { $( $field: $crate::declare::file!(@read self.$field, keys $(, $as)?), )* }
            }
        }
    };
    (@written $type:ty) => { $type };
    (@written $type:ty, $as:ty) => { $as };
    (@default $default:expr) => { $default };
    (@default $default:expr, $as:ty) => { <$as>::default() };
    (@read $value:expr, $keys:ident) => { $value };
    (@read $value:expr, $keys:ident, $as:ty) => { $keys };
}
pub(crate) use file;

/// The rows of `[reader]`, which `verbatim-model` declares.
macro_rules! reader {
    (reader { $(
        $(#[$doc:meta])*
        $key:ident, $field:ident: $type:ty = $default:expr, $stands:expr;
    )* }) => {
        section!(of ReaderSettings { $( $field, $stands; )* });
    };
}

mod reader {
    use super::ReaderSettings;
    use crate::nvda::{Against, Nvda, TYPING_ECHO, Values, same};

    verbatim_model::reader_settings!(reader);
}
