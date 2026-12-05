//! Sets of properties fixed at compile time: what a read asks, and the one
//! type its answer parses into (`docs/design/rewrite/design.md`,
//! "Properties").

pub use crate::peer_property_set as property_set;
pub use crate::property::{PropertyId, PropertyValues, SetMismatch, answers_in_order, props};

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
    fn parse(values: PropertyValues) -> Result<Self, SetMismatch>;
}

/// The set that reads nothing.
impl PropertySet for () {
    const PROPERTIES: &'static [PropertyId] = &[];

    fn parse(values: PropertyValues) -> Result<Self, SetMismatch> {
        answers_in_order(Self::PROPERTIES, values).map(|_none| ())
    }
}

/// Declares a set of properties as a sealed struct: its fields are read
/// through one accessor each, and it is built by `new` from a struct of
/// named fields, the type named after it.
///
/// ```
/// use verbatim_model::peer::set::{property_set, props};
///
/// property_set! {
///     /// What a test reads of a button.
///     pub struct Button, ButtonFields { name: props::Name, value: props::Value }
/// }
///
/// let button = Button::new(ButtonFields { name: Some("Save".to_owned()), value: None });
/// assert_eq!(button.name().map(String::as_str), Some("Save"));
/// assert_eq!(button.value(), None);
/// ```
///
/// A property the set does not name cannot be read:
///
/// ```compile_fail
/// use verbatim_model::peer::set::{property_set, props};
///
/// property_set! {
///     /// What a test reads of a button.
///     pub struct Button, ButtonFields { name: props::Name }
/// }
///
/// let button = Button::new(ButtonFields { name: None });
/// button.value();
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
        #[derive(Clone, Debug)]
        $vis struct $fields {
            $(
                $(#[$field_doc])*
                #[doc = ::core::concat!("`", ::core::stringify!($property), "`, `None` when the object has none.")]
                pub $field: ::core::option::Option<
                    <$property as $crate::property::Property>::Value
                >,
            )+
        }

        $(#[$doc])*
        // Clone, so that Core's focus job can lend reactions a copy of what
        // its focus line holds (`docs/design/rewrite/design.md`, "Core's
        // queue and its async rules", rule 3).
        #[derive(Clone, Debug)]
        $vis struct $set {
            fields: $fields,
        }

        impl $set {
            /// The set holding `fields`.
            #[must_use]
            $vis const fn new(fields: $fields) -> Self {
                Self { fields }
            }

            $(
                $(#[$field_doc])*
                #[doc = ::core::concat!("`", ::core::stringify!($property), "`, `None` when the object has none.")]
                #[must_use]
                $vis const fn $field(
                    &self,
                ) -> ::core::option::Option<&<$property as $crate::property::Property>::Value> {
                    self.fields.$field.as_ref()
                }
            )+
        }

        impl $crate::peer::set::PropertySet for $set {
            const PROPERTIES: &'static [$crate::property::PropertyId] = &[
                $( <$property as $crate::property::Property>::ID ),+
            ];

            fn parse(
                values: $crate::property::PropertyValues,
            ) -> ::core::result::Result<Self, $crate::property::SetMismatch> {
                let mut answers =
                    $crate::property::answers_in_order(Self::PROPERTIES, values)?.into_iter();
                ::core::result::Result::Ok(Self::new($fields {
                    $( $field: $crate::peer::set::take::<$property>(answers.next())?, )+
                }))
            }
        }
    };
}

/// The next answer of a set as the value of `P`.
///
/// # Errors
///
/// [`SetMismatch`] when there is none, or it is of another type.
pub fn take<P: crate::property::Property>(
    answer: Option<Option<crate::property::PropertyValue>>,
) -> Result<Option<P::Value>, SetMismatch> {
    let Some(value) = answer.ok_or(SetMismatch::Missing(P::ID))? else {
        return Ok(None);
    };
    let found = value.kind();
    match P::take(value) {
        Some(value) => Ok(Some(value)),
        None => Err(SetMismatch::WrongKind { id: P::ID, found }),
    }
}
