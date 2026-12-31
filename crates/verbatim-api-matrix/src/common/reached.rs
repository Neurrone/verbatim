//! What an API reached: an element, a window, or a child by its number.

use verbatim_model::objects::MsaaIds;
use verbatim_protocol::peer::batch::{Earlier, Redirect, StepPlace, Subject};
use verbatim_protocol::peer::reference::{
    CoreRef, MsaaNodeRef, NodeRef, ReaderRef, TextNodeRef, UiaNode,
};

/// How a step names a child the matrix reached: under UI Automation the
/// node an earlier step answered, or the element the worker keeps; under
/// MSAA the object by its ids. Each makes a new subject per step, of any
/// node, a text's or an act's; a text step is asked only of an element.
#[derive(Clone, Debug)]
pub enum Reached {
    /// The node the step at this place answered.
    Answered(StepPlace),
    /// An element the worker keeps.
    Element(ReaderRef<UiaNode>),
    /// An MSAA object, by its ids.
    Object(MsaaIds),
}

impl Reached {
    /// A subject naming it as an element, for a text step or an act.
    ///
    /// # Panics
    ///
    /// When it is an MSAA object, which has no text a step reads.
    #[must_use]
    pub fn text(&self) -> Subject<TextNodeRef> {
        match self {
            Self::Answered(place) => Subject::earlier(Earlier::fixture(*place, None)),
            Self::Element(node) => Subject::from(node),
            Self::Object(ids) => panic!("a text step of the MSAA object {ids:?}"),
        }
    }

    /// The element the worker keeps.
    ///
    /// # Panics
    ///
    /// When it was reached in another way.
    #[must_use]
    pub fn element(&self) -> &ReaderRef<UiaNode> {
        match self {
            Self::Element(node) => node,
            Self::Answered(_) | Self::Object(_) => panic!("no element is kept: {self:?}"),
        }
    }

    /// A subject naming it as an element, for a step of UI Automation's own
    /// trees.
    ///
    /// # Panics
    ///
    /// When it is an MSAA object.
    #[must_use]
    pub fn uia(&self) -> Subject<CoreRef<UiaNode>> {
        match self {
            Self::Answered(place) => Subject::earlier(Earlier::fixture(*place, None)),
            Self::Element(node) => Subject::from(node),
            Self::Object(ids) => panic!("a step of elements of the MSAA object {ids:?}"),
        }
    }
}

impl From<Reached> for Subject<NodeRef> {
    fn from(reached: Reached) -> Self {
        match reached {
            Reached::Answered(place) => Self::earlier(Earlier::fixture(place, None)),
            Reached::Element(node) => Subject::<CoreRef<UiaNode>>::from(&node).into(),
            Reached::Object(ids) => Subject::<MsaaNodeRef>::event(ids, Redirect::No).into(),
        }
    }
}

impl From<Reached> for Subject<TextNodeRef> {
    fn from(reached: Reached) -> Self {
        reached.text()
    }
}

/// A child of the fixture's window, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Child {
    /// The text field, named, described, with two lines of text.
    Notes,
    /// The slider, valued.
    Level,
    /// The group, with no name, value, description or state.
    Bare,
}

impl Child {
    /// Its id in the fixture.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Notes => "notes",
            Self::Level => "level",
            Self::Bare => "bare",
        }
    }

    /// Its MSAA child id, and how many siblings UI Automation's title bar
    /// element and the fixture's earlier children put before it.
    pub const fn place(self) -> (i32, u8) {
        match self {
            Self::Notes => (1, 1),
            Self::Level => (2, 2),
            Self::Bare => (3, 3),
        }
    }
}
