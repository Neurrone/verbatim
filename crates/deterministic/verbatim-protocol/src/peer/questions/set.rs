//! Sets of properties fixed at compile time: what a read asks, and the one
//! type its answer parses into (ADR 0007, "The rewrite", "How the source is organized").

use std::fmt;
use std::marker::PhantomData;

use super::super::properties::{NodeApi, ReadSet};
use super::super::reference::NodeRef;

pub use super::super::read::{PropertyRead, PropertyReads, SetMismatch, answers_in_order};
pub use crate::peer_property_set as property_set;
use verbatim_model::property::OF_IDENTITY;
pub use verbatim_model::property::{BesideIdentity, PropertyId, props};

/// A set of properties, declared with [`property_set!`].
pub trait PropertySet: Sized + Send + 'static {
    /// The set's properties, in its fields' order.
    const PROPERTIES: &'static [PropertyId];

    /// The answer to a read of this set.
    ///
    /// # Errors
    ///
    /// [`SetMismatch`] unless `values` answer every property of the set
    /// once, with a value of its type, and nothing else.
    fn parse(values: PropertyReads) -> Result<Self, SetMismatch>;
}

/// What a step reads each node it answers as: a [`PropertySet`], or
/// [`Chosen`](super::step::Chosen).
pub trait ReadAs: Sized + Send + 'static {
    /// What says which properties are read. The step holds it, and its answer is
    /// parsed by the same.
    type Asked: Clone + fmt::Debug + Send + 'static;

    /// The properties asked of a node, with those of its identity.
    fn properties(asked: &Self::Asked) -> Vec<PropertyId>;

    /// The answer of a node of `api`, whose `values` are those that such a node
    /// is asked: one its API has no read for is none to the set.
    ///
    /// # Errors
    ///
    /// [`SetMismatch`] unless `values` answer each of the others once, with a
    /// value of its type, and nothing else.
    fn of_node(
        asked: &Self::Asked,
        api: NodeApi,
        values: PropertyReads,
    ) -> Result<Self, SetMismatch>;
}

/// Its type alone says what is read.
impl<S: PropertySet> ReadAs for S {
    type Asked = PhantomData<fn() -> S>;

    fn properties(_asked: &Self::Asked) -> Vec<PropertyId> {
        [S::PROPERTIES, identity_asked(S::PROPERTIES)].concat()
    }

    fn of_node(
        _asked: &Self::Asked,
        api: NodeApi,
        values: PropertyReads,
    ) -> Result<Self, SetMismatch> {
        S::parse(of_node(S::PROPERTIES, api, values)?)
    }
}

/// The properties of a node's identity asked beside `set`. A window asked its
/// provider or its program's version alone is told by its address: an
/// `IAccessible2` object's unique id needs that object, which only a call into
/// the application fetches.
fn identity_asked(set: &[PropertyId]) -> &'static [PropertyId] {
    match set {
        [PropertyId::UiaProvider | PropertyId::ApplicationVersion] => {
            &[PropertyId::RuntimeId, PropertyId::MsaaAddress]
        }
        _ => &OF_IDENTITY,
    }
}

/// What a node of `api` answered of `properties`, in their order, with none for
/// each that its API has no read for.
///
/// # Errors
///
/// [`SetMismatch`] unless `values` answer each of the others once, with a value
/// of its type, and nothing else.
pub(super) fn of_node(
    properties: &[PropertyId],
    api: NodeApi,
    values: PropertyReads,
) -> Result<PropertyReads, SetMismatch> {
    let asked = ReadSet::<NodeRef>::of(properties).asked_of(api);
    let mut answers: Vec<_> = answers_in_order(&asked, values)?
        .into_iter()
        .map(Some)
        .collect();
    let mut all = Vec::with_capacity(properties.len());
    for &id in properties {
        let value = match asked.iter().position(|each| *each == id) {
            Some(place) => answers
                .get_mut(place)
                .and_then(Option::take)
                .ok_or(SetMismatch::Missing(id))?,
            None => Ok(None),
        };
        all.push(PropertyRead { id, value });
    }
    Ok(PropertyReads(all))
}

/// The set that reads nothing.
impl PropertySet for () {
    const PROPERTIES: &'static [PropertyId] = &[];

    fn parse(values: PropertyReads) -> Result<Self, SetMismatch> {
        answers_in_order(Self::PROPERTIES, values).map(|_none| ())
    }
}

/// Declares a set of properties as a sealed struct: its fields are read
/// through one accessor each, and it is built by `new` from a struct of
/// named fields, the type named after it. Each field is the property's
/// value, `Ok(None)` when the object has none, or why its read failed.
///
/// ```
/// use verbatim_protocol::peer::set::{property_set, props};
///
/// property_set! {
///     /// What a test reads of a button.
///     pub struct Button, ButtonFields { name: props::Name, value: props::Value }
/// }
///
/// let button = Button::new(ButtonFields { name: Ok(Some("Save".to_owned())), value: Ok(None) });
/// assert_eq!(button.name().map(|name| name.map(String::as_str)), Ok(Some("Save")));
/// assert_eq!(button.value(), Ok(None));
/// ```
///
/// A property the set does not name cannot be read. One of a node's identity cannot be
/// named, since each read asks for those already:
///
/// ```compile_fail,E0080
/// use verbatim_protocol::peer::set::{property_set, props};
///
/// property_set! {
///     /// Which element it is.
///     struct Which, WhichFields { runtime_id: props::RuntimeId }
/// }
/// ```
#[macro_export]
macro_rules! peer_property_set {
    (
        $(#[$doc:meta])*
        $vis:vis struct $set:ident, $fields:ident {
            $( $(#[$field_doc:meta])* $field:ident : $property:ty ),+ $(,)?
        }
    ) => {
        #[doc = ::core::concat!("The fields of a [`", ::core::stringify!($set), "`], by name.")]
        #[derive(Clone, Debug, ::serde::Serialize, ::serde::Deserialize)]
        $vis struct $fields {
            $(
                $(#[$field_doc])*
                #[doc = ::core::concat!(
                    "`", ::core::stringify!($property),
                    "`, `Ok(None)` when the object has none, or why its read failed."
                )]
                pub $field: ::core::result::Result<
                    ::core::option::Option<<$property as $crate::model::property::Property>::Value>,
                    $crate::peer::AppFailure,
                >,
            )+
        }

        impl $fields {
            /// Nothing read: each is missing.
            #[must_use]
            #[allow(dead_code, reason = "a set made only of what was read leaves it unused")]
            $vis const fn unread() -> Self {
                Self { $( $field: ::core::result::Result::Ok(::core::option::Option::None), )+ }
            }
        }

        $(#[$doc])*
        #[derive(Debug, ::serde::Serialize, ::serde::Deserialize)]
        $vis struct $set {
            fields: $fields,
        }

        impl $set {
            /// The set holding `fields`.
            #[must_use]
            $vis const fn new(fields: $fields) -> Self {
                Self { fields }
            }

            /// A copy of its fields, to change.
            #[must_use]
            #[allow(dead_code, reason = "a set no caller remakes leaves it unused")]
            $vis fn copied(&self) -> $fields {
                self.fields.clone()
            }

            /// What was read of `property`: none for one with no value, whose read
            /// failed or that the set does not name.
            #[must_use]
            #[allow(dead_code, reason = "a set asked by its fields alone leaves it unused")]
            $vis fn value_of(
                &self,
                property: $crate::model::property::PropertyId,
            ) -> ::core::option::Option<$crate::model::property::PropertyValue> {
                $(
                    if property == <$property as $crate::model::property::Property>::ID {
                        return ::core::clone::Clone::clone(&self.fields.$field)
                            .ok()
                            .flatten()
                            .map(<$property as $crate::model::property::Property>::give);
                    }
                )+
                ::core::option::Option::None
            }

            /// Its fields, to make another set from.
            #[must_use]
            #[allow(dead_code, reason = "a set no caller remakes leaves it unused")]
            $vis fn into_fields(self) -> $fields {
                self.fields
            }

            $(
                $(#[$field_doc])*
                #[doc = ::core::concat!(
                    "`", ::core::stringify!($property),
                    "`, `Ok(None)` when the object has none, or why its read failed."
                )]
                #[must_use]
                $vis const fn $field(
                    &self,
                ) -> ::core::result::Result<
                    ::core::option::Option<&<$property as $crate::model::property::Property>::Value>,
                    $crate::peer::AppFailure,
                > {
                    match &self.fields.$field {
                        ::core::result::Result::Ok(value) => {
                            ::core::result::Result::Ok(value.as_ref())
                        }
                        ::core::result::Result::Err(why) => ::core::result::Result::Err(*why),
                    }
                }
            )+
        }

        impl $crate::peer::set::PropertySet for $set {
            const PROPERTIES: &'static [$crate::model::property::PropertyId] = &[
                $( $crate::peer::set::BesideIdentity::of::<$property>().id() ),+
            ];

            fn parse(
                values: $crate::peer::set::PropertyReads,
            ) -> ::core::result::Result<Self, $crate::peer::set::SetMismatch> {
                let mut answers =
                    $crate::peer::set::answers_in_order(Self::PROPERTIES, values)?.into_iter();
                ::core::result::Result::Ok(Self::new($fields {
                    $( $field: $crate::peer::set::take::<$property>(answers.next())?, )+
                }))
            }
        }
    };
}

/// The next answer of a set as the value of `P`; a failed read is kept as
/// it is.
///
/// # Errors
///
/// [`SetMismatch`] when there is none, or it is of another type.
pub fn take<P: verbatim_model::property::Property>(
    answer: Option<super::super::read::Reading>,
) -> Result<Result<Option<P::Value>, super::super::AppFailure>, SetMismatch> {
    let value = match answer.ok_or(SetMismatch::Missing(P::ID))? {
        Ok(Some(value)) => value,
        Ok(None) => return Ok(Ok(None)),
        Err(why) => return Ok(Err(why)),
    };
    let found = value.kind();
    match P::take(value) {
        Some(value) => Ok(Ok(Some(value))),
        None => Err(SetMismatch::WrongKind { id: P::ID, found }),
    }
}
