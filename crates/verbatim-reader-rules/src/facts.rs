//! The facts whose read is a rule of its own, a file for each with its reads for
//! every API and its tests. A plain read, UI Automation's ids and a conversion or one
//! call of MSAA's, is said in the property's line of the property table instead.
//!
//! A new fact with a rule is a property of `verbatim_model::property`, a line of
//! `facts!` below and a file here. The line says of each API how the fact is
//! read, or that it is not, so that none is left out unseen:
//!
//! - `rule`: by the file's impl for the API ([`OfObject`], [`OfIa2`], or [`OfPlain`]
//!   for a window that is read plain). UI Automation has two: `cache` for one from
//!   the element's cache and Windows' own facts alone ([`OfCache`]), so that an
//!   event can bring it, and `calls` for one that may call the application
//!   ([`OfElement`]).
//! - `row`: by its line of the property table, or for `IAccessible2` its row of
//!   [`crate::api_reads`].
//! - `no`: not at all.
//!
//! The line makes each rule's id, a variant of [`CacheRule`], [`ElementRule`],
//! [`ObjectRule`], [`Ia2Rule`] or [`PlainRule`], and nothing else does. So a rule
//! with no impl does not compile, and neither does an impl whose line names no rule
//! for its API ([`HasRule`]), or asking an API's rule of a fact that has none there.
//! A line that disagrees with the property's `apis`, or with whether a plain window
//! is read for it ([`plain_row`]), stops the build, and so does a rule for an API
//! that has a row too.
//!
//! ```
//! use verbatim_reader_rules::facts::ObjectRule;
//!
//! let _ = ObjectRule::Name;
//! ```
//!
//! MSAA has no rule for an automation id:
//!
//! ```compile_fail,E0599
//! use verbatim_reader_rules::facts::ObjectRule;
//!
//! let _ = ObjectRule::AutomationId;
//! ```

mod child_count;
mod client_child_count;
mod combo_box_list;
mod containing_grid;
mod controller_for;
mod focus_inside;
pub(crate) mod header_text;
mod ia2_attributes;
mod list_shortcut;
mod name;
pub(crate) mod place;
pub(crate) mod role;
mod runtime_id;
mod selected_in_container;
mod states;
mod suggestions;
mod text_can_be_selected;
mod value;
mod value_from_selection;
mod window_line_count;

use verbatim_model::property::{Property, PropertyId, PropertyValue, props};
use verbatim_protocol::peer::CommonProperty;
use verbatim_windows_calls::api::Witnessed;
use verbatim_windows_calls::api::uia::UiaPropertyId;

use crate::api_reads::plain_row;
use crate::platform::{Apis, Call, CallbackApis};
use crate::values::{Cached, Msaa, Plain, Uia};

/// What a rule of UI Automation reads from the element's cache, which its request
/// fills. Neither has a default, so that a rule cannot forget what it asks:
///
/// ```
/// use verbatim_reader_rules::facts::Reads;
/// use verbatim_reader_rules::values::uia;
///
/// let _ = Reads { ids: &[uia::NAME], also: &[] };
/// ```
///
/// ```compile_fail,E0063
/// use verbatim_reader_rules::facts::Reads;
/// use verbatim_reader_rules::values::uia;
///
/// let _ = Reads { ids: &[uia::NAME] };
/// ```
#[derive(Clone, Copy, Debug)]
pub struct Reads {
    /// The ids the fact is read from.
    pub ids: &'static [UiaPropertyId],
    /// What its rule asks beyond them, such as what a role it judges by is read
    /// from.
    pub also: &'static [UiaPropertyId],
}

/// What a rule of MSAA says of its read.
#[derive(Clone, Copy, Debug)]
pub struct ObjectSays {
    /// Whether it is a call to the object itself
    /// ([`crate::api_reads::MsaaRead::calls_the_object`]).
    pub calls_the_object: bool,
    /// Whether it can find no value while its object is there
    /// ([`crate::api_reads::MsaaRead::can_miss`]).
    pub can_miss: bool,
}

impl ObjectSays {
    /// Of a read that calls the object and can find no value.
    pub(crate) const CALLS_AND_CAN_MISS: Self = Self {
        calls_the_object: true,
        can_miss: true,
    };
}

/// A fact whose line names a rule of `Rule`'s API. Only `facts!` implements it, so
/// that a rule its line leaves out, which nothing would call, does not compile.
#[diagnostic::on_unimplemented(
    message = "the line of `{Self}` in `facts!` names no rule for this API",
    note = "`{Rule}` is made of the lines that name one"
)]
pub(crate) trait HasRule<Rule>: Property {}

/// A fact read from an element's cache and Windows' own facts alone, by a rule.
pub(crate) trait OfCache: HasRule<CacheRule> {
    const READS: Reads;

    fn read<A: CallbackApis + Witnessed>(from: &mut Cached<'_, A>) -> Call<Option<Self::Value>>;
}

/// A fact read from an element by a rule, which may call the application.
pub(crate) trait OfElement: HasRule<ElementRule> {
    const READS: Reads;

    fn read<P: Apis>(from: &mut Uia<'_, P>) -> Call<Option<Self::Value>>;
}

/// A fact read from an MSAA object by a rule, which asks an `IAccessible2` object
/// through that too.
pub(crate) trait OfObject: HasRule<ObjectRule> {
    const SAYS: ObjectSays;

    fn read<P: Apis>(from: &mut Msaa<'_, P>) -> Call<Option<Self::Value>>;
}

/// A fact that only `IAccessible2` has, read by a rule of an object that is one.
pub(crate) trait OfIa2: HasRule<Ia2Rule> {
    fn read<P: Apis>(from: &mut Msaa<'_, P>) -> Call<Option<Self::Value>>;
}

/// A fact of a window as NVDA's plain `Window` has it, read by a rule.
pub(crate) trait OfPlain: HasRule<PlainRule> {
    fn read<P: Apis>(from: &mut Plain<'_, P>) -> Call<Option<Self::Value>>;
}

/// Makes the rules of one API, `$rule`, of the facts whose lines name one.
macro_rules! api_rules {
    ($(#[$doc:meta])* $rule:ident, $of:ident, $from:ident: $($bound:path),+; [$($id:ident)*]) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $rule {
            $(
                #[doc = concat!("[`PropertyId::", stringify!($id), "`]'s.")]
                $id,
            )*
        }

        $(impl HasRule<$rule> for props::$id {})*

        impl $rule {
            /// The rule of `id`, `None` when it has none here.
            #[must_use]
            pub const fn of(id: PropertyId) -> Option<Self> {
                match id {
                    $(PropertyId::$id => Some(Self::$id),)*
                    _ => None,
                }
            }

            /// Its property.
            #[must_use]
            pub const fn id(self) -> PropertyId {
                match self {
                    $(Self::$id => PropertyId::$id,)*
                }
            }

            /// The property, read by its rule.
            pub(crate) fn read<P: $($bound +)+>(
                self,
                from: &mut $from<'_, P>,
            ) -> Call<Option<PropertyValue>> {
                Ok(match self {
                    $(Self::$id => <props::$id as $of>::read(from)?.map(props::$id::give),)*
                })
            }
        }
    };
}

/// What each rule of an API states beside its read.
macro_rules! stated {
    ($rule:ident, $of:ident, $says:ident: $type:ty; [$($id:ident)*]) => {
        impl $rule {
            /// What it states of its read.
            #[must_use]
            pub const fn about(self) -> $type {
                match self {
                    $(Self::$id => <props::$id as $of>::$says,)*
                }
            }
        }
    };
}

/// Picks, of the facts' lines, those that name a rule of an API, and makes its
/// rules of them. A word that is none of an API's does not compile.
macro_rules! pick {
    (cache $picked:tt) => {
        api_rules! {
            /// A rule that reads a fact from an element's cache.
            CacheRule, OfCache, Cached: CallbackApis, Witnessed; $picked
        }
        stated!(CacheRule, OfCache, READS: Reads; $picked);
    };
    (calls $picked:tt) => {
        api_rules! {
            /// A rule that reads a fact from an element, by calls where it must.
            ElementRule, OfElement, Uia: Apis; $picked
        }
        stated!(ElementRule, OfElement, READS: Reads; $picked);
    };
    (msaa $picked:tt) => {
        api_rules! {
            /// A rule that reads a fact from an MSAA object.
            ObjectRule, OfObject, Msaa: Apis; $picked
        }
        stated!(ObjectRule, OfObject, SAYS: ObjectSays; $picked);
    };
    (ia2 $picked:tt) => {
        api_rules! {
            /// A rule that reads a fact only `IAccessible2` has.
            Ia2Rule, OfIa2, Msaa: Apis; $picked
        }
    };
    (plain $picked:tt) => {
        api_rules! {
            /// A rule that reads a fact of a window read plain.
            PlainRule, OfPlain, Plain: Apis; $picked
        }
    };
    (cache [$($id:ident)*] cache $new:ident, $($rest:tt)*) => {
        pick!(cache [$($id)* $new] $($rest)*);
    };
    (calls [$($id:ident)*] calls $new:ident, $($rest:tt)*) => {
        pick!(calls [$($id)* $new] $($rest)*);
    };
    (cache $picked:tt calls $new:ident, $($rest:tt)*) => { pick!(cache $picked $($rest)*); };
    (calls $picked:tt cache $new:ident, $($rest:tt)*) => { pick!(calls $picked $($rest)*); };
    (msaa [$($id:ident)*] rule $new:ident, $($rest:tt)*) => {
        pick!(msaa [$($id)* $new] $($rest)*);
    };
    (ia2 [$($id:ident)*] rule $new:ident, $($rest:tt)*) => {
        pick!(ia2 [$($id)* $new] $($rest)*);
    };
    (plain [$($id:ident)*] rule $new:ident, $($rest:tt)*) => {
        pick!(plain [$($id)* $new] $($rest)*);
    };
    ($api:ident $picked:tt row $new:ident, $($rest:tt)*) => { pick!($api $picked $($rest)*); };
    ($api:ident $picked:tt no $new:ident, $($rest:tt)*) => { pick!($api $picked $($rest)*); };
}

/// Whether a word of a line says that its API reads the fact.
macro_rules! is_read {
    (no) => {
        false
    };
    ($by:ident) => {
        true
    };
}

/// Declares the facts, a line for each, as the module says.
macro_rules! facts {
    ($($id:ident, uia $uia:ident, msaa $msaa:ident, ia2 $ia2:ident, plain $plain:ident;)+) => {
        pick!(cache [] $($uia $id,)+);
        pick!(calls [] $($uia $id,)+);
        pick!(msaa [] $($msaa $id,)+);
        pick!(ia2 [] $($ia2 $id,)+);
        pick!(plain [] $($plain $id,)+);

        // Each line agrees with its property's `apis`, and with what a plain window
        // is read for: of the common properties, which alone it is asked, those with
        // a rule or a row.
        const _: () = {
            $(
                let id = PropertyId::$id;
                let apis = id.entry().apis;
                assert!(
                    apis.uia.is_some() == is_read!($uia),
                    concat!("the line of ", stringify!($id), " is wrong of `uia`")
                );
                assert!(
                    apis.msaa == is_read!($msaa),
                    concat!("the line of ", stringify!($id), " is wrong of `msaa`")
                );
                assert!(
                    apis.ia2 == is_read!($ia2),
                    concat!("the line of ", stringify!($id), " is wrong of `ia2`")
                );
                let asked_plain = CommonProperty::of_const(id).is_some();
                let read_plain = PlainRule::of(id).is_some() || plain_row(id).is_some();
                assert!(
                    (asked_plain && read_plain) == is_read!($plain),
                    concat!("the line of ", stringify!($id), " is wrong of `plain`")
                );
            )+
        };
    };
}

facts! {
    Name, uia row, msaa rule, ia2 no, plain rule;
    Role, uia cache, msaa rule, ia2 no, plain rule;
    Value, uia calls, msaa rule, ia2 no, plain no;
    States, uia cache, msaa rule, ia2 no, plain rule;
    PositionInSet, uia row, msaa rule, ia2 no, plain no;
    SetSize, uia row, msaa rule, ia2 no, plain no;
    Level, uia row, msaa rule, ia2 no, plain no;
    RuntimeId, uia calls, msaa no, ia2 no, plain no;
    ValueFromSelection, uia cache, msaa no, ia2 no, plain no;
    Suggestions, uia calls, msaa no, ia2 no, plain no;
    ComboBoxList, uia cache, msaa no, ia2 no, plain no;
    ChildCount, uia no, msaa rule, ia2 no, plain no;
    ListShortcut, uia cache, msaa rule, ia2 no, plain no;
    ClientChildCount, uia no, msaa rule, ia2 no, plain no;
    SelectedInContainer, uia calls, msaa no, ia2 no, plain no;
    TextCanBeSelected, uia calls, msaa no, ia2 no, plain no;
    WindowLineCount, uia calls, msaa rule, ia2 no, plain no;
    ContainingGrid, uia calls, msaa no, ia2 no, plain no;
    RowHeaderText, uia calls, msaa no, ia2 no, plain no;
    ColumnHeaderText, uia calls, msaa no, ia2 no, plain no;
    ControllerFor, uia calls, msaa no, ia2 no, plain no;
    Ia2Attributes, uia no, msaa no, ia2 rule, plain no;
    FocusInside, uia no, msaa rule, ia2 no, plain no;
}
