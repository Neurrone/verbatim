//! What a judgement can still ask, and in which order.

use std::collections::BTreeSet;

use verbatim_rule_types::{ChildCount, OneStep};

use super::table::Ask;

/// A control in one [`Table`](super::Table), which alone gives these.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ControlNumber(pub(super) usize);

/// One thing a rule still needs. Each is answered into the table by the method
/// of its shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Question {
    /// A fact of a control: [`Table::tell`](super::Table::tell).
    Fact(ControlNumber, Ask),
    /// Which controls a way from this one leads to.
    Way(ControlNumber, Way),
    /// This fact of each of them. It is always asked with its
    /// [`Question::Way`], so that one request can answer both.
    There(ControlNumber, Way, Ask),
}

/// A way from a control to others.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Way {
    /// To the one at a place: [`Table::reach`](super::Table::reach).
    One(OneStep),
    /// To the child it names: [`Table::name`](super::Table::name).
    Named(NamedBy),
    /// To several: [`Table::list`](super::Table::list).
    Many(Many),
}

/// What a control is asked for to name one of its children.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum NamedBy {
    /// The child that has the focus; UI Automation names none.
    Focus,
    /// The first that is selected.
    Selection,
}

/// Several controls near one, in the order a rule looks at them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Many {
    /// Those above it that its own program shows, the nearest first.
    Ancestors,
    /// The windows above the top one of those, past the edge of that program, the
    /// nearest first. It is asked from that top one, or from the control itself
    /// where it has none above it.
    AncestorsPastEdge,
    /// Its children.
    Children,
    /// Its children, of which none after the first that is focused or selected
    /// is needed.
    ChildrenToActive,
    /// Its children, of which none is needed past one more than this many.
    ChildrenPast(ChildCount),
}

/// What an answer costs beside the others: a rule asks for the dearer only
/// once the cheaper leave it possible.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Price {
    /// A fact of the control itself.
    Own,
    /// Another control, or a fact read on demand.
    Nearby,
    /// The program's version, whose file is opened.
    Version,
}

impl Price {
    pub(super) const ALL: [Self; 3] = [Self::Own, Self::Nearby, Self::Version];

    /// That of a fact of the control, by whether it is read on demand.
    pub(super) const fn of(is_on_demand: bool) -> Self {
        if is_on_demand {
            Self::Nearby
        } else {
            Self::Own
        }
    }
}

/// The questions a rule asks next, at least one, for
/// [`Table::round`](super::Table::round) to end.
#[must_use]
#[derive(Debug, PartialEq, Eq)]
pub struct Questions(BTreeSet<Question>);

impl Questions {
    pub(super) fn one(question: Question) -> Self {
        Self([question].into())
    }

    /// These and those of another rule, or of another control, each once.
    pub fn and(mut self, others: Self) -> Self {
        self.0.extend(others.0);
        self
    }

    /// Each of them; a [`Question::Way`] before what is asked
    /// [there](Question::There).
    pub fn iter(&self) -> impl Iterator<Item = Question> {
        self.0.iter().copied()
    }
}

impl IntoIterator for Questions {
    type Item = Question;
    type IntoIter = std::collections::btree_set::IntoIter<Question>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}
