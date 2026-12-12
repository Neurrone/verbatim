//! The matcher a step tests one node with, typed by the API of each property
//! it reads (`docs/design/typed-protocol.md`, section 3.2): its own forms
//! test the common properties, and a branch per API, which holds of a node
//! of that API alone, tests that API's, as NVDA's class-specific tests run
//! only on their class. The node subset of the extension matcher grammar
//! (`books/extensions/src/reference/matchers.md`); an extension's matcher
//! decodes through the same parse as the wire's.
//!
//! The evaluator reads lazily, through a callback, in the matcher's order,
//! and stops at the first value that decides: `All` at its first false,
//! `Any` at its first true. A property is read at most once per evaluation.

use std::fmt;

use serde::{Deserialize, Serialize};

use super::NodeRef;
use super::ids::{SeenRef, names_no_ids};
use super::program::NonEmpty;
use super::properties::{CommonProperty, Ia2Property, MsaaProperty, NodeApi, ReadSet, UiaProperty};
use verbatim_model::State;
use verbatim_model::property::{Property, PropertyId, PropertyValue, ValueKind};

/// Why a value cannot be tested against a property: it is of another kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WrongKind {
    /// The property.
    pub id: PropertyId,
    /// The value's kind.
    pub found: ValueKind,
}

impl fmt::Display for WrongKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let entry = self.id.entry();
        write!(
            formatter,
            "{} is tested against a {:?}, its kind being {:?}",
            entry.name, self.found, entry.kind
        )
    }
}

impl std::error::Error for WrongKind {}

/// Checks that `value` is of `id`'s kind.
pub(super) fn of_kind(id: PropertyId, value: &PropertyValue) -> Result<(), WrongKind> {
    if value.kind() == id.entry().kind {
        Ok(())
    } else {
        Err(WrongKind {
            id,
            found: value.kind(),
        })
    }
}

/// A property of an API, as a matcher's leaf names it.
pub trait Leaf: Copy + fmt::Debug + PartialEq + Serialize + for<'de> Deserialize<'de> {
    /// The property.
    fn id(self) -> PropertyId;

    /// `set`, reading this property of a node of its API too.
    fn read_in(self, set: ReadSet<NodeRef>) -> ReadSet<NodeRef>;
}

impl Leaf for CommonProperty {
    fn id(self) -> PropertyId {
        Self::id(self)
    }

    fn read_in(self, set: ReadSet<NodeRef>) -> ReadSet<NodeRef> {
        set.common(self)
    }
}

impl Leaf for UiaProperty {
    fn id(self) -> PropertyId {
        Self::id(self)
    }

    fn read_in(self, set: ReadSet<NodeRef>) -> ReadSet<NodeRef> {
        set.uia(self)
    }
}

impl Leaf for MsaaProperty {
    fn id(self) -> PropertyId {
        Self::id(self)
    }

    fn read_in(self, set: ReadSet<NodeRef>) -> ReadSet<NodeRef> {
        set.msaa(self)
    }
}

impl Leaf for Ia2Property {
    fn id(self) -> PropertyId {
        Self::id(self)
    }

    fn read_in(self, set: ReadSet<NodeRef>) -> ReadSet<NodeRef> {
        set.ia2(self)
    }
}

/// That a property has a value, of the property's own kind: made only by
/// [`Is::new`], which the typed constructors and the decoding call.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "(P, PropertyValue)", into = "(P, PropertyValue)")]
#[serde(bound(serialize = "P: Leaf", deserialize = "P: Leaf"))]
pub struct Is<P> {
    property: P,
    value: PropertyValue,
}

impl<P: Leaf> Is<P> {
    /// That `property` has `value`.
    ///
    /// # Errors
    ///
    /// [`WrongKind`] when `value` is not of the property's kind.
    pub fn new(property: P, value: PropertyValue) -> Result<Self, WrongKind> {
        of_kind(property.id(), &value)?;
        Ok(Self { property, value })
    }

    /// The property.
    #[must_use]
    pub const fn property(&self) -> P {
        self.property
    }

    /// The value.
    #[must_use]
    pub const fn value(&self) -> &PropertyValue {
        &self.value
    }
}

impl<P: Leaf> TryFrom<(P, PropertyValue)> for Is<P> {
    type Error = WrongKind;

    fn try_from((property, value): (P, PropertyValue)) -> Result<Self, WrongKind> {
        Self::new(property, value)
    }
}

impl<P> From<Is<P>> for (P, PropertyValue) {
    fn from(is: Is<P>) -> Self {
        (is.property, is.value)
    }
}

/// That a property has one of some values, each of the property's own kind.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    try_from = "(P, NonEmpty<PropertyValue>)",
    into = "(P, NonEmpty<PropertyValue>)"
)]
#[serde(bound(serialize = "P: Leaf", deserialize = "P: Leaf"))]
pub struct IsAnyOf<P> {
    property: P,
    values: NonEmpty<PropertyValue>,
}

impl<P: Leaf> IsAnyOf<P> {
    /// That `property` has one of `values`.
    ///
    /// # Errors
    ///
    /// [`WrongKind`] for the first value not of the property's kind.
    pub fn new(property: P, values: NonEmpty<PropertyValue>) -> Result<Self, WrongKind> {
        for value in values.iter() {
            of_kind(property.id(), value)?;
        }
        Ok(Self { property, values })
    }
}

impl<P: Leaf> TryFrom<(P, NonEmpty<PropertyValue>)> for IsAnyOf<P> {
    type Error = WrongKind;

    fn try_from((property, values): (P, NonEmpty<PropertyValue>)) -> Result<Self, WrongKind> {
        Self::new(property, values)
    }
}

impl<P> From<IsAnyOf<P>> for (P, NonEmpty<PropertyValue>) {
    fn from(is: IsAnyOf<P>) -> Self {
        (is.property, is.values)
    }
}

/// A test on one node's common properties, with a branch per API that
/// holds of a node of that API alone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Matcher {
    /// The property has this value.
    Is(Is<CommonProperty>),
    /// The node has no value for the property.
    Absent(CommonProperty),
    /// The property has one of these values.
    IsAnyOf(IsAnyOf<CommonProperty>),
    /// The node's states hold this state.
    HasState(State),
    /// Every matcher holds.
    All(Box<NonEmpty<Matcher>>),
    /// Some matcher holds.
    Any(Box<NonEmpty<Matcher>>),
    /// The matcher does not hold.
    Not(Box<Matcher>),
    /// The node is a UI Automation element, and this holds of it.
    Uia(Box<UiaMatcher>),
    /// The node is an MSAA object, `IAccessible2` or not, and this holds of
    /// it.
    Msaa(Box<MsaaMatcher>),
    /// The node is an `IAccessible2` object, and this holds of it.
    Ia2(Box<Ia2Matcher>),
}

/// A test on one node's properties of one API: a branch of [`Matcher`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(bound(serialize = "P: Leaf", deserialize = "P: Leaf"))]
pub enum ApiMatcher<P> {
    /// The property has this value.
    Is(Is<P>),
    /// The node has no value for the property.
    Absent(P),
    /// The property has one of these values.
    IsAnyOf(IsAnyOf<P>),
    /// The node's states hold this state.
    HasState(State),
    /// Every matcher holds.
    All(Box<NonEmpty<ApiMatcher<P>>>),
    /// Some matcher holds.
    Any(Box<NonEmpty<ApiMatcher<P>>>),
    /// The matcher does not hold.
    Not(Box<ApiMatcher<P>>),
}

/// A UI Automation element's test.
pub type UiaMatcher = ApiMatcher<UiaProperty>;
/// An MSAA object's test.
pub type MsaaMatcher = ApiMatcher<MsaaProperty>;
/// An `IAccessible2` object's test.
pub type Ia2Matcher = ApiMatcher<Ia2Property>;

/// The common property `P`, checked as the constant is evaluated, so that a
/// typed constructor of a property one API alone reads does not compile.
#[expect(
    clippy::panic,
    reason = "evaluated only in a constant block, so the panic is a compile error"
)]
const fn common<P: Property>() -> CommonProperty {
    match CommonProperty::of_const(P::ID) {
        Some(property) => property,
        None => panic!("a matcher's own form tests a common property alone"),
    }
}

impl Matcher {
    /// That property `P` has `value`, of `P`'s kind by its type.
    #[must_use]
    pub fn is<P: Property>(value: P::Value) -> Self {
        let property = const { common::<P>() };
        Self::Is(Is {
            property,
            value: P::give(value),
        })
    }

    /// That property `P` has one of `values`, of `P`'s kind by their type.
    #[must_use]
    pub fn is_any_of<P: Property>(values: NonEmpty<P::Value>) -> Self {
        let property = const { common::<P>() };
        Self::IsAnyOf(IsAnyOf {
            property,
            values: values.map(P::give),
        })
    }

    /// That the node has no value for property `P`.
    #[must_use]
    pub const fn absent<P: Property>() -> Self {
        Self::Absent(const { common::<P>() })
    }

    /// That every one of `matchers` holds.
    #[must_use]
    pub fn all(matchers: NonEmpty<Self>) -> Self {
        Self::All(Box::new(matchers))
    }

    /// That one of `matchers` holds.
    #[must_use]
    pub fn any(matchers: NonEmpty<Self>) -> Self {
        Self::Any(Box::new(matchers))
    }

    /// What it reads of a node of any API: its own forms' common
    /// properties, and each branch's of its API, each once.
    #[must_use]
    pub fn reads(&self) -> ReadSet<NodeRef> {
        let mut set = ReadSet::new();
        self.each(&mut |matcher| {
            let taken = std::mem::take(&mut set);
            set = match matcher {
                Self::Is(is) => taken.common(is.property),
                Self::Absent(property) => taken.common(*property),
                Self::IsAnyOf(is) => taken.common(is.property),
                Self::HasState(_) => taken.common(states()),
                Self::Uia(branch) => branch.read_in(taken),
                Self::Msaa(branch) => branch.read_in(taken),
                Self::Ia2(branch) => branch.read_in(taken),
                Self::All(_) | Self::Any(_) | Self::Not(_) => taken,
            };
        });
        set
    }

    /// Whether it holds of a node of `api` whose properties `read` reads:
    /// `Ok(None)` for a property the node has none of. A branch of another
    /// API does not hold, and reads nothing.
    ///
    /// # Errors
    ///
    /// The first error `read` gives; nothing after it is read.
    pub fn evaluate<E>(
        &self,
        api: NodeApi,
        read: &mut dyn FnMut(PropertyId) -> Result<Option<PropertyValue>, E>,
    ) -> Result<bool, E> {
        self.holds(
            api,
            &mut Reads {
                read,
                known: Vec::new(),
            },
        )
    }

    fn holds<E>(&self, api: NodeApi, values: &mut Reads<'_, E>) -> Result<bool, E> {
        Ok(match self {
            Self::Is(is) => values.is(is.property.id(), &is.value)?,
            Self::Absent(property) => values.absent(property.id())?,
            Self::IsAnyOf(is) => values.is_any_of(is.property.id(), &is.values)?,
            Self::HasState(state) => values.has_state(*state)?,
            Self::All(list) => {
                for matcher in list.iter() {
                    if !matcher.holds(api, values)? {
                        return Ok(false);
                    }
                }
                true
            }
            Self::Any(list) => {
                for matcher in list.iter() {
                    if matcher.holds(api, values)? {
                        return Ok(true);
                    }
                }
                false
            }
            Self::Not(matcher) => !matcher.holds(api, values)?,
            Self::Uia(branch) => match api {
                NodeApi::Uia => branch.holds(values)?,
                NodeApi::Msaa | NodeApi::Ia2 | NodeApi::Window => false,
            },
            Self::Msaa(branch) => match api {
                NodeApi::Msaa | NodeApi::Ia2 => branch.holds(values)?,
                NodeApi::Uia | NodeApi::Window => false,
            },
            Self::Ia2(branch) => match api {
                NodeApi::Ia2 => branch.holds(values)?,
                NodeApi::Uia | NodeApi::Msaa | NodeApi::Window => false,
            },
        })
    }

    /// Calls `visit` on this matcher and every matcher of its own forms
    /// inside it, in the order they are evaluated.
    fn each<'a>(&'a self, visit: &mut dyn FnMut(&'a Self)) {
        visit(self);
        match self {
            Self::All(list) | Self::Any(list) => {
                for matcher in list.iter() {
                    matcher.each(visit);
                }
            }
            Self::Not(matcher) => matcher.each(visit),
            Self::Is(_)
            | Self::Absent(_)
            | Self::IsAnyOf(_)
            | Self::HasState(_)
            | Self::Uia(_)
            | Self::Msaa(_)
            | Self::Ia2(_) => {}
        }
    }
}

/// The states, a common property.
fn states() -> CommonProperty {
    const { common::<verbatim_model::property::props::States>() }
}

impl<P: Leaf> ApiMatcher<P> {
    /// `set`, reading what it reads of a node of its API too: each leaf's
    /// property, and the states, which every API reads, for a state's test.
    #[must_use]
    pub fn read_in(&self, mut set: ReadSet<NodeRef>) -> ReadSet<NodeRef> {
        self.each(&mut |matcher| {
            let taken = std::mem::take(&mut set);
            set = match matcher {
                Self::Is(is) => is.property.read_in(taken),
                Self::Absent(property) => property.read_in(taken),
                Self::IsAnyOf(is) => is.property.read_in(taken),
                Self::HasState(_) => taken.common(states()),
                Self::All(_) | Self::Any(_) | Self::Not(_) => taken,
            };
        });
        set
    }

    fn holds<E>(&self, values: &mut Reads<'_, E>) -> Result<bool, E> {
        Ok(match self {
            Self::Is(is) => values.is(is.property.id(), &is.value)?,
            Self::Absent(property) => values.absent(property.id())?,
            Self::IsAnyOf(is) => values.is_any_of(is.property.id(), &is.values)?,
            Self::HasState(state) => values.has_state(*state)?,
            Self::All(list) => {
                for matcher in list.iter() {
                    if !matcher.holds(values)? {
                        return Ok(false);
                    }
                }
                true
            }
            Self::Any(list) => {
                for matcher in list.iter() {
                    if matcher.holds(values)? {
                        return Ok(true);
                    }
                }
                false
            }
            Self::Not(matcher) => !matcher.holds(values)?,
        })
    }

    fn each<'a>(&'a self, visit: &mut dyn FnMut(&'a Self)) {
        visit(self);
        match self {
            Self::All(list) | Self::Any(list) => {
                for matcher in list.iter() {
                    matcher.each(visit);
                }
            }
            Self::Not(matcher) => matcher.each(visit),
            Self::Is(_) | Self::Absent(_) | Self::IsAnyOf(_) | Self::HasState(_) => {}
        }
    }
}

/// One evaluation's reads: the callback, and each value it gave.
struct Reads<'a, E> {
    read: &'a mut dyn FnMut(PropertyId) -> Result<Option<PropertyValue>, E>,
    known: Vec<(PropertyId, Option<PropertyValue>)>,
}

impl<E> Reads<'_, E> {
    /// The value of `id`, read on its first use.
    fn value(&mut self, id: PropertyId) -> Result<Option<&PropertyValue>, E> {
        let place = if let Some(place) = self.known.iter().position(|(known, _)| *known == id) {
            place
        } else {
            let value = (self.read)(id)?;
            self.known.push((id, value));
            self.known.len().saturating_sub(1)
        };
        Ok(self.known.get(place).and_then(|(_, value)| value.as_ref()))
    }

    fn is(&mut self, id: PropertyId, value: &PropertyValue) -> Result<bool, E> {
        Ok(self.value(id)? == Some(value))
    }

    fn absent(&mut self, id: PropertyId) -> Result<bool, E> {
        Ok(self.value(id)?.is_none())
    }

    fn is_any_of(&mut self, id: PropertyId, values: &NonEmpty<PropertyValue>) -> Result<bool, E> {
        Ok(self
            .value(id)?
            .is_some_and(|found| values.iter().any(|value| value == found)))
    }

    fn has_state(&mut self, state: State) -> Result<bool, E> {
        Ok(matches!(
            self.value(PropertyId::States)?,
            Some(PropertyValue::States(states)) if states.contains(state)
        ))
    }
}

impl std::ops::Not for Matcher {
    type Output = Self;

    /// The same, not holding.
    fn not(self) -> Self {
        Self::Not(Box::new(self))
    }
}

impl super::ids::NamesIds for Matcher {
    fn names_ids(&mut self, _seen: &mut SeenRef<'_>) {}
}

names_no_ids!(WrongKind);
