//! What a fact's row says of it beside its name: when each interface has it,
//! and what it says of the control.

/// The earliest that a fact of a UI Automation element is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiaKnown {
    /// As an event of the element arrives, which brings it.
    Event,
    /// At the event's turn, when it is read.
    Turn,
}

/// The earliest that a fact of an MSAA object is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MsaaKnown {
    /// As an event of the object arrives.
    Event,
    /// By the one read before a focus is accepted.
    Focus,
    /// At the event's turn, when it is read.
    Turn,
}

/// Whether UI Automation gives a text that is spoken for every element, so that
/// a rule judged there cannot ask for one that lacks it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiaGives {
    /// For every element, an empty one where the program gives none.
    Always,
    /// Only for some elements.
    Sometimes,
}

/// Which request answers a fact of a control.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Request {
    /// The one that the control's other facts come with.
    Shared,
    /// One of its own.
    Own,
}

impl Request {
    pub(crate) const fn is_own(self) -> bool {
        match self {
            Self::Shared => false,
            Self::Own => true,
        }
    }
}

/// What a test of a fact says of the control a rule is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Says {
    /// Which controls it is about, so that a fact read on demand is not asked
    /// of others.
    Which,
    /// Where to look for it, so that a rule for every application is quick to
    /// find.
    Where,
    /// Both.
    WhichAndWhere,
    /// Neither.
    Nothing,
    /// Neither, and it is itself read on demand, so another that says which must
    /// stand beside it. A fact keeps this word whatever it costs at some
    /// moment, so that no file that loads is refused for it later.
    Asks,
}

impl Says {
    /// Whether it says which controls a rule is about.
    #[must_use]
    pub const fn is_which(self) -> bool {
        match self {
            Self::Which | Self::WhichAndWhere => true,
            Self::Where | Self::Nothing | Self::Asks => false,
        }
    }

    /// Whether it says where to look for them.
    #[must_use]
    pub const fn is_where(self) -> bool {
        match self {
            Self::Where | Self::WhichAndWhere => true,
            Self::Which | Self::Nothing | Self::Asks => false,
        }
    }
}
