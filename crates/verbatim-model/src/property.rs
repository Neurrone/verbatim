//! The property table: every property a reader reads for Core, declared
//! once, in one line of `property/table.rs`, with its name, its type and which
//! APIs can read it (ADR 0003, "Properties, event kinds and requests"). How each API reads a property
//! is the readers' (`verbatim-reader-rules-rewrite`'s `api_reads`), which
//! the compiler holds to agree with this table's `apis`.
//!
//! A read names a set of properties fixed at compile time: a struct that
//! [`property_set!`](crate::property_set) declares, with one typed field
//! per property of the set. The reader is sent the set's
//! [`PropertySet::PROPERTIES`], builds its cache request from them, and
//! answers [`PropertyValues`], which Core parses once, at the boundary,
//! into the set's struct ([`PropertySet::parse`]), so a rule reads only the
//! fields its read asked for and the compiler checks it. Extensions name
//! entries of the same table at run time ([`PropertyId::named`]) and read
//! [`PropertyValues`] as they are.

mod table;
mod value;

use serde::{Deserialize, Serialize};

pub use crate::objects::RuntimeId;

pub use table::{PROPERTIES, PropertyId, props};
pub use value::{
    Attribute, Attributes, Number, PropertyAnswer, PropertyValue, PropertyValues, SetMismatch,
};

impl PropertyId {
    /// The property whose entry is named `name`, as an extension names it
    /// at run time; `None` for a name the table does not declare.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        PROPERTIES
            .iter()
            .find(|entry| entry.name == name)
            .map(|entry| entry.id)
    }
}

/// The type of a property's value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ValueKind {
    /// A string.
    Text,
    /// A [`Role`](crate::tree::Role).
    Role,
    /// A [`StateSet`](crate::tree::StateSet).
    States,
    /// A count or a one-based position.
    Count,
    /// A whole number that is a name rather than a count, such as a control
    /// type or a control id.
    Integer,
    /// Yes or no.
    Flag,
    /// A [`Rect`](crate::tree::Rect).
    Rect,
    /// A [`WindowHandle`](crate::event::WindowHandle).
    Window,
    /// A [`Pid`](crate::event::Pid).
    Process,
    /// A [`RuntimeId`].
    RuntimeId,
    /// Several of them.
    RuntimeIds,
    /// A [`LiveSetting`](crate::LiveSetting).
    LiveSetting,
    /// A [`Number`].
    Number,
    /// A [`CellPosition`](crate::tree::CellPosition).
    Cell,
    /// A [`TableCounts`](crate::tree::TableCounts).
    TableCounts,
    /// A [`HeldIds`](crate::objects::HeldIds).
    MsaaAddress,
    /// A [`Probe`](crate::objects::Probe).
    Probe,
    /// `IAccessible2`'s attributes.
    Attributes,
}

/// Which APIs can read a property: a name-level fact, by which a read is
/// typed by the API of the node it asks ([`PropertyEntry::apis`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PropertyApis {
    /// How UI Automation reads it, `None` when it does not.
    pub uia: Option<UiaBy>,
    /// MSAA reads it.
    pub msaa: bool,
    /// `IAccessible2` reads it. None does until `IAccessible2` is read
    /// (milestone M7).
    pub ia2: bool,
}

/// How UI Automation reads a property.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UiaBy {
    /// From an element's cache and the windows' own facts alone, with no call
    /// into the application, so that an event's tell can carry it.
    Cache,
    /// By a rule of its own, which may call into the application.
    Rule,
}

impl PropertyApis {
    /// UI Automation, by a rule of its own, and MSAA.
    pub const UIA_RULE_AND_MSAA: Self = Self {
        uia: Some(UiaBy::Rule),
        ..Self::UIA_AND_MSAA
    };
    /// UI Automation alone, by a rule of its own.
    pub const UIA_RULE: Self = Self {
        uia: Some(UiaBy::Rule),
        ..Self::UIA
    };
    /// UI Automation, from the cache, and MSAA.
    pub const UIA_AND_MSAA: Self = Self {
        uia: Some(UiaBy::Cache),
        msaa: true,
        ia2: false,
    };
    /// UI Automation alone, from the cache.
    pub const UIA: Self = Self {
        uia: Some(UiaBy::Cache),
        msaa: false,
        ia2: false,
    };
    /// `IAccessible2` alone.
    pub const IA2: Self = Self {
        uia: None,
        msaa: false,
        ia2: true,
    };
    /// MSAA alone.
    pub const MSAA: Self = Self {
        uia: None,
        msaa: true,
        ia2: false,
    };
}

/// One property's entry: everything about it, declared in one place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PropertyEntry {
    /// The property.
    pub id: PropertyId,
    /// Its name, as an extension names it.
    pub name: &'static str,
    /// The type of its value.
    pub kind: ValueKind,
    /// Which APIs can read it.
    pub apis: PropertyApis,
    /// The setting that switches it, `None` for one every read that names
    /// it takes: a read leaves it out while its setting is off.
    pub detail: Option<NodeDetail>,
}

/// A node detail a setting switches: a read leaves out the properties of
/// one whose setting is off, so its call is not made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum NodeDetail {
    /// The description.
    Description,
    /// The keyboard shortcut.
    KeyboardShortcut,
    /// The position in the set and the set's size.
    Position,
    /// The nesting level.
    Level,
    /// A table cell's row and column.
    Cell,
}

impl NodeDetail {
    /// Every detail, in declaration order.
    pub const ALL: [Self; 5] = [
        Self::Description,
        Self::KeyboardShortcut,
        Self::Position,
        Self::Level,
        Self::Cell,
    ];

    const fn bit(self) -> u8 {
        match self {
            Self::Description => 1 << 0,
            Self::KeyboardShortcut => 1 << 1,
            Self::Position => 1 << 2,
            Self::Level => 1 << 3,
            Self::Cell => 1 << 4,
        }
    }
}

/// A set of [`NodeDetail`]s, stored as a bitmask: the details the settings
/// ask for, from which Core builds a read's property set
/// ([`NodeDetailSet::choose`]), and the details a read's property set
/// names ([`NodeDetailSet::named_by`]), which the reader fetches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NodeDetailSet(u8);

impl NodeDetailSet {
    /// No detail.
    pub const NONE: Self = Self(0);
    /// Every detail.
    pub const ALL: Self = Self::of(&NodeDetail::ALL);

    /// The set of `details`.
    #[must_use]
    pub const fn of(mut details: &[NodeDetail]) -> Self {
        let mut bits = 0;
        while let [first, rest @ ..] = details {
            bits |= first.bit();
            details = rest;
        }
        Self(bits)
    }

    /// Whether `detail` is in the set.
    #[must_use]
    pub const fn contains(self, detail: NodeDetail) -> bool {
        self.0 & detail.bit() != 0
    }

    /// This set without `detail`.
    #[must_use]
    pub const fn without(self, detail: NodeDetail) -> Self {
        Self(self.0 & !detail.bit())
    }

    /// The details `set` names: each whose properties it holds one of.
    #[must_use]
    pub fn named_by(set: &[PropertyId]) -> Self {
        Self(
            set.iter()
                .filter_map(|id| id.entry().detail)
                .fold(0, |bits, detail| bits | detail.bit()),
        )
    }

    /// `base` less the properties of the details not in this set: the
    /// property set a read takes under the settings this set holds.
    #[must_use]
    pub fn choose(self, base: &[PropertyId]) -> Vec<PropertyId> {
        base.iter()
            .copied()
            .filter(|id| id.entry().detail.is_none_or(|detail| self.contains(detail)))
            .collect()
    }
}

/// One property as a type, so that a set's field has the property's value
/// type. Implemented by the markers in [`props`].
pub trait Property {
    /// The property.
    const ID: PropertyId;
    /// The type of its value.
    type Value;
    /// `value` as this property's value, `None` when it is of another
    /// type.
    fn take(value: PropertyValue) -> Option<Self::Value>;
    /// This property's value as it travels.
    fn give(value: Self::Value) -> PropertyValue;
}

/// A property UI Automation reads from its cache, as [`PropertyApis`] says of
/// its line of the table, which alone implements this.
pub trait CachedProperty: Property {}

/// A set of properties fixed at compile time, declared with
/// [`property_set!`](crate::property_set): a struct with one field per
/// property, each `None` when the object has no value for it.
pub trait PropertySet: Sized {
    /// The set's properties, in the order of its fields.
    const PROPERTIES: &'static [PropertyId];

    /// The answer to a read of this set, parsed once: every property of
    /// the set answered exactly once, with a value of its type, and
    /// nothing else.
    ///
    /// # Errors
    ///
    /// [`SetMismatch`] when `values` are not that answer.
    fn parse(values: PropertyValues) -> Result<Self, SetMismatch>;

    /// The set's values as they travel.
    fn into_values(self) -> PropertyValues;
}

/// Checks that `values` answer exactly `properties`, each once and of its
/// declared type, and returns them in the order of `properties`.
///
/// # Errors
///
/// [`SetMismatch`] when they do not.
pub fn answers_in_order(
    properties: &[PropertyId],
    values: PropertyValues,
) -> Result<Vec<Option<PropertyValue>>, SetMismatch> {
    let mut slots: Vec<Option<Option<PropertyValue>>> = vec![None; properties.len()];
    for answer in values.0 {
        let place = properties
            .iter()
            .position(|id| *id == answer.id)
            .ok_or(SetMismatch::Unasked(answer.id))?;
        if let Some(value) = &answer.value {
            let declared = answer.id.entry().kind;
            if value.kind() != declared {
                return Err(SetMismatch::WrongKind {
                    id: answer.id,
                    found: value.kind(),
                });
            }
        }
        let slot = slots
            .get_mut(place)
            .ok_or(SetMismatch::Unasked(answer.id))?;
        if slot.is_some() {
            return Err(SetMismatch::Repeated(answer.id));
        }
        *slot = Some(answer.value);
    }
    properties
        .iter()
        .zip(slots)
        .map(|(id, slot)| slot.ok_or(SetMismatch::Missing(*id)))
        .collect()
}

/// Declares a set of properties fixed at compile time: a struct with one
/// field per property, typed by the property's value, and its
/// [`PropertySet`] implementation.
///
/// ```
/// use verbatim_model::property::{PropertySet, props};
///
/// verbatim_model::property_set! {
///     /// What a rule reads.
///     pub struct Named {
///         name: props::Name,
///         role: props::Role,
///     }
/// }
///
/// assert_eq!(Named::PROPERTIES.len(), 2);
/// ```
#[macro_export]
macro_rules! property_set {
    (
        $(#[$doc:meta])*
        $vis:vis struct $set:ident {
            $( $(#[$field_doc:meta])* $field:ident : $property:ty ),+ $(,)?
        }
    ) => {
        $(#[$doc])*
        #[derive(Clone, Debug, PartialEq)]
        $vis struct $set {
            $(
                $(#[$field_doc])*
                pub $field: ::core::option::Option<
                    <$property as $crate::property::Property>::Value
                >,
            )+
        }

        impl $crate::property::PropertySet for $set {
            const PROPERTIES: &'static [$crate::property::PropertyId] = &[
                $( <$property as $crate::property::Property>::ID ),+
            ];

            fn parse(
                values: $crate::property::PropertyValues,
            ) -> ::core::result::Result<Self, $crate::property::SetMismatch> {
                let mut answers =
                    $crate::property::answers_in_order(Self::PROPERTIES, values)?.into_iter();
                ::core::result::Result::Ok(Self {
                    $(
                        $field: match answers.next() {
                            ::core::option::Option::Some(::core::option::Option::Some(value)) => {
                                let found = value.kind();
                                ::core::option::Option::Some(
                                    <$property as $crate::property::Property>::take(value)
                                        .ok_or($crate::property::SetMismatch::WrongKind {
                                            id: <$property as $crate::property::Property>::ID,
                                            found,
                                        })?,
                                )
                            }
                            ::core::option::Option::Some(::core::option::Option::None) => {
                                ::core::option::Option::None
                            }
                            ::core::option::Option::None => {
                                return ::core::result::Result::Err(
                                    $crate::property::SetMismatch::Missing(
                                        <$property as $crate::property::Property>::ID,
                                    ),
                                );
                            }
                        },
                    )+
                })
            }

            fn into_values(self) -> $crate::property::PropertyValues {
                $crate::property::PropertyValues(::std::vec![
                    $(
                        $crate::property::PropertyAnswer {
                            id: <$property as $crate::property::Property>::ID,
                            value: self.$field.map(
                                <$property as $crate::property::Property>::give,
                            ),
                        }
                    ),+
                ])
            }
        }
    };
}

#[cfg(test)]
mod tests;
