//! What the declaration of a section of the settings file becomes. A row is a
//! setting: its docs, field, type and default, then how it stands to NVDA's or, for
//! what is itself a section, that one's own rows. A setting that nothing reads ends
//! with its mark, `until` and the work that will read it.

use std::collections::BTreeMap;

use verbatim_model::Bounded;

use crate::nvda::Against;
use crate::{OutOfRange, SpellingConfig};

/// Keys of the settings file.
pub(crate) type Keys = Vec<Key>;

/// A key of the settings file, as its row declares it.
pub(crate) struct Key {
    /// The key, with its sections'.
    pub(crate) name: String,
    /// How it stands to NVDA's.
    pub(crate) against: Against,
    /// The work that will read it, where nothing does.
    pub(crate) until: Option<&'static str>,
}

/// How a marked setting stands to NVDA's, and the work that will read it.
pub(crate) struct Unread(pub(crate) Against, pub(crate) &'static str);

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
        vec![Key {
            name: at.to_owned(),
            against: self,
            until: None,
        }]
    }
}

impl Stands for Unread {
    fn keys(self, at: &str) -> Keys {
        let Self(against, until) = self;
        vec![Key {
            name: at.to_owned(),
            against,
            until: Some(until),
        }]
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
/// [`Section`] and its [`Held`].
macro_rules! section {
    (@stands $stands:expr) => { $stands };
    (@stands $stands:expr, $until:expr) => { $crate::declare::Unread($stands, $until) };
    (
        $(#[$meta:meta])*
        $vis:vis struct $section:ident {
            $(
                $(#[$doc:meta])*
                $field:ident: $type:ty = $default:expr, $stands:expr $(, until $until:expr)?;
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

        impl $crate::declare::Section for $section {
            fn keys(at: &str) -> $crate::declare::Keys {
                let mut keys = Vec::new();
                $( keys.extend($crate::declare::Stands::keys(
                    $crate::declare::section!(@stands $stands $(, $until)?),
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

/// Declares the whole file: its two structs, each row in the one it begins with the
/// name of, and the file as it is written, a section whose rows are in the order
/// given here. There the section marked with `as` is of that type until the rest is
/// read.
macro_rules! file {
    (
        $(#[$meta:meta])*
        pub struct $file:ident, written $written:ident, its $keys:ident read last {
            $(#[$global_doc:meta])*
            global: $global:ident,
            $(#[$per_profile_doc:meta])*
            per_profile: $per_profile:ident,
        }
        $(
            $(#[$doc:meta])*
            $part:ident.$field:ident: $type:ty $(as $as:ty)? = $default:expr, $stands:expr;
        )*
    ) => {
        $(#[$meta])*
        pub struct $file {
            $(#[$global_doc])*
            pub global: $global,
            $(#[$per_profile_doc])*
            pub per_profile: $per_profile,
        }

        $crate::declare::file! {
            @parts
            [$(#[$global_doc])* $global] []
            [$(#[$per_profile_doc])* $per_profile] []
            $( $(#[$doc])* $part.$field: $type = $default; )*
        }

        $crate::declare::section! {
            /// [`Settings`] as the file writes them, each field as it is there, apart
            /// from the Verbatim keys, which are read by the file's keyboard layout.
            #[derive(Serialize, Deserialize)]
            #[serde(default)]
            pub(crate) struct $written {
                $(
                    $field: $crate::declare::file!(@written $type $(, $as)?)
                        = $crate::declare::file!(@default $default $(, $as)?),
                        $stands;
                )*
            }
        }

        impl $written {
            /// The settings it writes, its Verbatim keys read as `keys`.
            pub(crate) fn with(self, keys: $keys) -> $file {
                let mut file = $file::default();
                $(
                    file.$part.$field =
                        $crate::declare::file!(@read self.$field, keys $(, $as)?);
                )*
                file
            }
        }

        impl From<$file> for $written {
            fn from(file: $file) -> Self {
                Self {
                    $( $field: $crate::declare::file!(@write file.$part.$field $(, $as)?), )*
                }
            }
        }
    };
    // Each row joins its struct's, whose fields are in the file's order too.
    (
        @parts $global:tt [$($globals:tt)*] $per_profile:tt $per_profiles:tt
        $(#[$doc:meta])* global.$field:ident: $type:ty = $default:expr;
        $($rest:tt)*
    ) => {
        $crate::declare::file! {
            @parts
            $global [$($globals)* $(#[$doc])* $field: $type = $default;]
            $per_profile $per_profiles
            $($rest)*
        }
    };
    (
        @parts $global:tt $globals:tt $per_profile:tt [$($per_profiles:tt)*]
        $(#[$doc:meta])* per_profile.$field:ident: $type:ty = $default:expr;
        $($rest:tt)*
    ) => {
        $crate::declare::file! {
            @parts
            $global $globals
            $per_profile [$($per_profiles)* $(#[$doc])* $field: $type = $default;]
            $($rest)*
        }
    };
    (@parts $global:tt $globals:tt $per_profile:tt $per_profiles:tt) => {
        $crate::declare::file!(@part $global $globals);
        $crate::declare::file!(@part $per_profile $per_profiles);
    };
    (
        @part [$(#[$meta:meta])* $part:ident]
        [$( $(#[$doc:meta])* $field:ident: $type:ty = $default:expr; )*]
    ) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq)]
        pub struct $part {
            $( $(#[$doc])* pub $field: $type, )*
        }

        impl Default for $part {
            fn default() -> Self {
                Self { $( $field: $default, )* }
            }
        }
    };
    (@written $type:ty) => { $type };
    (@written $type:ty, $as:ty) => { $as };
    (@default $default:expr) => { $default };
    (@default $default:expr, $as:ty) => { <$as>::default() };
    (@read $value:expr, $keys:ident) => { $value };
    (@read $value:expr, $keys:ident, $as:ty) => { $keys };
    (@write $value:expr) => { $value };
    (@write $value:expr, $as:ty) => { <$as>::from($value) };
}
pub(crate) use file;

/// Makes `[reader]`'s section of the rows of [`reader_settings`](crate::reader_settings).
macro_rules! reader {
    (reader { $(
        $(#[$doc:meta])*
        $key:ident, $field:ident: $type:ty = $default:expr, $stands:expr
            $(, until $until:expr)?;
    )* }) => {
        $crate::declare::section! {
            /// The reader settings, with NVDA's defaults.
            #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
            #[serde(default)]
            pub struct ReaderSettings {
                $( $(#[$doc])* $field: $type = $default, $stands $(, until $until)?; )*
            }
        }
    };
}
pub(crate) use reader;
