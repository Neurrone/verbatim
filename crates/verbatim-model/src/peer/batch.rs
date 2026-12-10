//! A batch as it travels: steps from the one shared list, and each step's
//! outcome
//! (`docs/design/rewrite/design.md`, "What Core may ask"). Core writes one
//! through a [`Plan`](super::plan::Plan) of typed steps.
//!
//! Each step is declared once, with its answer, so a batch and the parse of
//! its answer cannot disagree.

use std::collections::BTreeSet;

use std::fmt;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use verbatim_names_ids::NamesIds;

use super::failure::{AppFailure, Failure, NoAnswer};
use super::ids::{Anchor, Baseline, IdRef, NamesIds, Node, SeenRef, Token, names_no_ids};
use super::message::Time;
use super::program::{NodeWindow, NonEmpty};
use super::read::PropertyReads;
pub use crate::batch::{
    Check, EffectTest, FoundText, Located, MAX_BOUND_US, MAX_DEPTH, MAX_FIND_CALLS,
    MAX_FIND_MATCHES, MAX_NODES, MAX_STEPS, MAX_UNITS, MAX_WHOLE_UNITS, MIN_POLL_US, RangeText,
    Relation, StepRefusal, View, Waited,
};
use crate::event_kind::EventKind;
use crate::matcher::Matcher;
use crate::property::{PropertyId, PropertyValue, RuntimeId};
use crate::request::{MsaaIds, Probe};
use crate::{
    ActionName, Backend, EditSelection, FormatRun, LanguageRun, MAX_CHUNK_BYTES,
    SelectionDifference, TerminalColourRun, TextDetails, TextMovement, TextUnit, WindowHandle,
};

/// A step's place in its batch, counted from 0. A later step names an
/// earlier one's answer by it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct StepPlace(pub u8);

/// How a step names its object.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub enum Subject {
    /// A node.
    Node(IdRef<Node>),
    /// An element the reader kept for a tell. Only the read of an event's
    /// element writes one ([`of_event`](super::plan::of_event)).
    Token(IdRef<Token>, #[serde(skip, default = "Sealed::new")] Sealed),
    /// An MSAA object, with or without NVDA's redirect of a focus event.
    Msaa {
        /// Its ids.
        ids: MsaaIds,
        /// Which redirect applies.
        redirect: Redirect,
    },
    /// A window's own object.
    Window {
        /// Which window.
        which: WindowOf,
        /// The backend it is read through.
        backend: Backend,
        /// Whether a hidden one is not there.
        visible: bool,
    },
    /// The program's focused object, which may not be the one an event names.
    /// Only the read of it writes one ([`focus_of`](super::plan::focus_of)).
    Focus(#[serde(skip, default = "Sealed::new")] Sealed),
    /// What an earlier step answered: one node, or every node of a list.
    Result(StepPlace),
    /// One node of an earlier step's list.
    Item {
        /// The earlier step.
        of: StepPlace,
        /// The node's place in its list.
        index: u32,
    },
}

/// Which window a [`Subject::Window`] names. A window found by a path of
/// classes comes with the shell phase (`docs/design/protocol.md`, change 7).
///
/// ```compile_fail,E0599
/// use verbatim_model::peer::batch::WindowOf;
///
/// let _ = WindowOf::ClassPath(Vec::new());
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WindowOf {
    /// This window.
    Handle(WindowHandle),
    /// The top-level window of this window (`GA_ROOT`).
    TopLevelOf(WindowHandle),
    /// The window with the keyboard focus.
    Focused,
    /// The foreground window.
    Foreground,
}

/// Whether a [`Subject::Msaa`] is read with NVDA's redirect of a focus event.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Redirect {
    /// None: the object the ids name.
    No,
    /// A focus event's: a list at child 0, or a client of a window whose
    /// class contains `SysListView32`, is taken as its focused child, when
    /// that is an integer child above 0 other than the event's
    /// (`docs/nvda/msaa.md`, "Pump-time processing"). The object read is
    /// held by the event's window and object with that child.
    ListChild,
}

/// Core's standing verdict on the API a window is read through, sent with
/// a walk so that it makes no probe of that window, as NVDA keeps its
/// verdicts for half a second (`docs/parity/backends.md`, "The UIA provider
/// probe").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Verdict {
    /// The window.
    pub window: WindowHandle,
    /// Its API.
    pub backend: Backend,
}

/// The proof that a [`Subject::Focus`] or [`Subject::Token`] was written by
/// one of the model's own reads, which name the program's focus or an
/// event's element for Core alone. Nothing else makes one:
///
/// ```compile_fail
/// use verbatim_model::peer::batch::{Sealed, Subject};
///
/// let _ = Subject::Focus(Sealed(()));
/// ```
///
/// ```compile_fail
/// use verbatim_model::peer::batch::Subject;
/// use verbatim_model::peer::step::Read;
///
/// let _ = Read::<()>::of(Subject::Focus);
/// ```
///
/// ```compile_fail
/// use verbatim_model::peer::batch::Sealed;
///
/// let _: Sealed = Default::default();
/// ```
///
/// A node is named by its reference:
///
/// ```
/// use verbatim_model::peer::{IdRef, Node, step::Read};
///
/// fn read(node: &IdRef<Node>) -> Read<()> {
///     Read::of(node)
/// }
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sealed(());

impl Sealed {
    /// Made only by the model's reads, and by serde, which never sends it.
    pub(super) const fn new() -> Self {
        Self(())
    }

    /// One for a test or a replay. A feature's file that names it fails
    /// the sealing check (`xtask/src/sealing.rs`).
    #[cfg(any(test, feature = "fixtures"))]
    #[must_use]
    pub const fn fixture() -> Self {
        Self(())
    }
}

names_no_ids!(Sealed);

impl From<&IdRef<Node>> for Subject {
    fn from(node: &IdRef<Node>) -> Self {
        Self::Node(node.clone())
    }
}

/// An ancestor Core already knows, at which a walk up the tree stops.
#[derive(Clone, Debug, Serialize, Deserialize, NamesIds)]
pub enum Known {
    /// An element, by its runtime id.
    Runtime(RuntimeId),
    /// A window.
    Window(WindowHandle),
    /// A node.
    Node(IdRef<Node>),
}

/// Where a walk up the tree ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WalkEnd {
    /// At the known ancestor at this place in the request's list, which is
    /// not among the ancestors.
    Met(u32),
    /// At the top.
    Top,
    /// At a window below the process boundary: the chain goes on by plain
    /// windows.
    ProcessBoundary,
    /// At a parent read that has no answer, so; the chain goes on from
    /// this window's object, `None` when the walk found no window to go
    /// on from.
    ParentFailed {
        /// Why the parent read has no answer.
        why: NoAnswer,
        /// The window to go on from.
        from: Option<WindowHandle>,
    },
    /// At its depth: the chain goes on by plain windows from this one.
    PlainFrom(WindowHandle),
    /// At a window read through MSAA, at which the listener's walk of a UI
    /// Automation focus stops: the program's outpost goes on from this
    /// window's client object (ADR 0003, "A UI Automation focus read").
    Msaa(WindowHandle),
}

/// Which point of an earlier step's answer a [`Point::Of`] names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PointOf {
    /// A [`Caret`]'s caret.
    Caret,
    /// A [`Caret`]'s selection start, its caret when nothing is selected.
    SelectionStart,
    /// A [`Caret`]'s selection end, its caret when nothing is selected.
    SelectionEnd,
    /// The start of a [`ReadText`]'s first chunk.
    ChunkStart,
    /// The end of a [`ReadText`]'s first chunk.
    ChunkEnd,
    /// The start of a [`Visible`]'s range.
    VisibleStart,
    /// The end of a [`Visible`]'s range.
    VisibleEnd,
    /// Where a [`Move`] landed.
    Moved,
}

impl PointOf {
    /// The kind of step that answers it.
    const fn kind(self) -> OpKind {
        match self {
            Self::Caret | Self::SelectionStart | Self::SelectionEnd => OpKind::Caret,
            Self::ChunkStart | Self::ChunkEnd => OpKind::ReadText,
            Self::VisibleStart | Self::VisibleEnd => OpKind::Visible,
            Self::Moved => OpKind::Move,
        }
    }
}

/// A point in a subject's text.
#[derive(Clone, Debug, Serialize, Deserialize, NamesIds)]
pub enum Point {
    /// The text's start.
    Start,
    /// The text's end.
    End,
    /// A byte offset into the text of the chunk that began at an anchor.
    Held {
        /// The anchor.
        anchor: IdRef<Anchor>,
        /// The offset.
        offset: u32,
    },
    /// A point of an earlier step's answer.
    Of(StepPlace, PointOf),
    /// An end of a selection held as a baseline by an earlier request, so
    /// that a caret key's later reads compare with the one before the key,
    /// as NVDA compares a bookmark (`editableText.py` 127 to 137; Claude,
    /// 2026-12-10).
    Baseline {
        /// The baseline.
        baseline: IdRef<Baseline>,
        /// Which end.
        end: SelectionEdge,
    },
}

/// An end of a selection, its start or its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SelectionEdge {
    /// Its start, the caret when nothing is selected.
    Start,
    /// Its end.
    End,
}

/// The points just past the characters at a range's two ends, so that it
/// runs through the character at its later end.
#[derive(Clone, Debug, Serialize, Deserialize, NamesIds)]
pub struct Through {
    /// Just past the character at the start.
    pub start: Point,
    /// Just past the character at the end.
    pub end: Point,
}

/// What a comparison of selections takes as the earlier one.
#[derive(Clone, Debug, Serialize, Deserialize, NamesIds)]
pub enum Before {
    /// A baseline Core holds.
    Baseline(IdRef<Baseline>),
    /// The selection an earlier [`Caret`] read.
    SelectionOf(StepPlace),
}

/// What the listener tells Core of.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Filters {
    /// The kinds of event.
    pub kinds: BTreeSet<EventKind>,
}

/// Declares the steps: each one's fields and its answer.
macro_rules! steps {
    ($(
        $(#[$doc:meta])*
        $step:ident [$guard:ty] {
            $( $(#[$field_doc:meta])* $field:ident : $type:ty ),* $(,)?
        } => $answer:ty
    ),+ $(,)?) => {
        $(
            $(#[$doc])*
            #[derive(Debug, Serialize, Deserialize, NamesIds)]
            pub struct $step {
                $( $(#[$field_doc])* pub $field: $type, )*
            }

            impl Conditioned for $step {
                type Condition = $guard;

                fn op(step: BatchStep<Self>) -> Op {
                    Op::$step(Box::new(step))
                }
            }
        )+

        /// A step's operation, with the condition its kind takes.
        #[derive(Debug, Serialize, Deserialize, NamesIds)]
        pub enum Op {
            $( $(#[$doc])* $step(Box<BatchStep<$step>>), )+
        }

        /// The kinds of step.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
        pub enum OpKind {
            $( $(#[$doc])* $step, )+
        }

        /// What a step answered, of its own kind.
        #[derive(Debug, Serialize, Deserialize, NamesIds)]
        pub enum Done {
            $( $(#[$doc])* $step($answer), )+
        }

        impl OpKind {
            /// Every kind, in declaration order, from the one list that
            /// declares them: the real-API matrix's step rows
            /// ([`crate::matrix`]).
            pub const ALL: &'static [OpKind] = &[$( OpKind::$step, )+];
        }

        impl Op {
            /// Its kind.
            #[must_use]
            pub const fn kind(&self) -> OpKind {
                match self { $( Self::$step(_) => OpKind::$step, )+ }
            }

            /// When it runs.
            #[must_use]
            pub fn when(&self) -> When<'_> {
                match self { $( Self::$step(step) => Guard::view(step.when.as_ref()), )+ }
            }
        }

        $(
            impl From<$step> for Op {
                fn from(step: $step) -> Self {
                    Self::$step(BatchStep::boxed(step))
                }
            }
        )+
    };
}

steps! {
    /// The subject's properties.
    Read [Condition] {
        /// The object.
        subject: Subject,
        /// The properties.
        set: Vec<PropertyId>,
    } => NodeRead,
    /// Whether the subject matches.
    Test [Condition] {
        /// The object.
        subject: Subject,
        /// The test.
        matcher: Matcher,
    } => Tested,
    /// The objects one step away from the subject.
    Related [Condition] {
        /// The object.
        subject: Subject,
        /// Which way.
        relation: Relation,
        /// The properties of each.
        set: Vec<PropertyId>,
    } => Vec<NodeRead>,
    /// The subject's ancestors, nearest first.
    Ancestors [Condition] {
        /// The object.
        subject: Subject,
        /// Where the walk stops; empty walks to the top.
        until: Vec<Known>,
        /// The most ancestors, at most [`MAX_DEPTH`].
        depth: u32,
        /// Whether the subject is the first of them, and may itself be met.
        include_subject: bool,
        /// Core's standing verdicts on the windows the walk may cross.
        verdicts: Vec<Verdict>,
        /// The properties of each.
        set: Vec<PropertyId>,
    } => Ancestry,
    /// The subject's descendants, in tree order.
    Descendants [Condition] {
        /// Where the walk starts.
        subject: Subject,
        /// How it walks.
        walk: Walk,
        /// The properties of each.
        set: Vec<PropertyId>,
    } => Descended,
    /// Which of the nodes Core names the subject is, by its place among
    /// them.
    IsOneOf [Condition] {
        /// The object.
        subject: Subject,
        /// The nodes, at least one.
        candidates: Candidates,
    } => Option<u32>,
    /// The subject's default action.
    Activate [Condition] {
        /// The object.
        subject: Subject,
    } => Option<ActionName>,
    /// Give the subject the keyboard focus: UI Automation's `SetFocus`,
    /// or MSAA's `accSelect` with `SELFLAG_TAKEFOCUS`, as NVDA's `setFocus`
    /// does (Dickson, 2026-12-05). The focus event it causes is told as any
    /// other.
    TakeFocus [Condition] {
        /// The object.
        subject: Subject,
    } => (),
    /// The caret and the selection.
    Caret [TextCondition] {
        /// The text subject.
        subject: Subject,
        /// The element of a caret tell, adopted when the node's own has no
        /// text.
        adopt: Option<IdRef<Token>>,
        /// Whether the caret's character offset is answered.
        char_offset: bool,
    } => CaretAt,
    /// Units of text from a point.
    ReadText [TextCondition] {
        /// The text subject.
        subject: Subject,
        /// Where it starts.
        at: Point,
        /// How it moves first, if at all.
        movement: Option<TextMovement>,
        /// The unit.
        unit: TextUnit,
        /// How many, 1 to [`MAX_UNITS`], or to [`MAX_WHOLE_UNITS`] when
        /// `whole`.
        count: u16,
        /// What it reads beyond the text.
        details: TextDetails,
        /// Whether the units are read as one span from the point itself.
        whole: bool,
        /// Whether each line loses the spaces at its end.
        trim: bool,
        /// Whether the first chunk's character offset is answered.
        char_offset: bool,
    } => Chunks,
    /// The text between two points.
    ReadRange [TextCondition] {
        /// The text subject.
        subject: Subject,
        /// One end.
        start: Point,
        /// The other end.
        end: Point,
        /// When set, the text runs through the character at the later end.
        through: Option<Through>,
        /// Whether each line loses the spaces at its end.
        trim: bool,
    } => RangeText,
    /// How the selection an earlier [`Caret`] read differs from another.
    CompareSelection [TextCondition] {
        /// The text subject.
        subject: Subject,
        /// The earlier one.
        before: Before,
        /// The [`Caret`].
        after: StepPlace,
    } => SelectionDifference,
    /// Select the text between two points; two equal ones move the caret.
    /// Answers when the selection began.
    Select [TextCondition] {
        /// The text subject.
        subject: Subject,
        /// One end.
        start: Point,
        /// The other end.
        end: Point,
        /// When set, the text runs through the character at the later end.
        through: Option<Through>,
    } => Time,
    /// Where a point is.
    Locate [TextCondition] {
        /// The text subject.
        subject: Subject,
        /// The point.
        at: Point,
    } => Located,
    /// Move the caret by sentence.
    MoveBySentence [TextCondition] {
        /// The text subject.
        subject: Subject,
        /// The starting point.
        from: IdRef<Anchor>,
        /// Forward, or else back.
        forward: bool,
        /// What it reads beyond the text.
        details: TextDetails,
    } => SentenceMoved,
    /// Wait for a key's effect on the caret.
    WaitForCaret [Condition] {
        /// The text subject.
        subject: Subject,
        /// How it waits.
        wait: CaretWait,
    } => Waited,
    /// The text shown on screen, the whole text when the provider shows
    /// none.
    Visible [TextCondition] {
        /// The text subject.
        subject: Subject,
    } => VisibleText,
    /// Move a point by units.
    Move [TextCondition] {
        /// The text subject.
        subject: Subject,
        /// Where it starts.
        at: Point,
        /// By how many of which unit.
        movement: TextMovement,
        /// Whether the landing's character offset is answered.
        char_offset: bool,
    } => Moved,
    /// Search the text from a point, the nearest match first.
    FindText [TextCondition] {
        /// The text subject.
        subject: Subject,
        /// Where it starts.
        at: Point,
        /// The text sought, with no line break.
        needle: String,
        /// Whether it searches toward the text's start.
        backward: bool,
        /// When set, only a match that starts a unit of this kind counts.
        unit_start: Option<TextUnit>,
        /// How many units of text each match answers.
        read: u8,
        /// The most matches, at most [`MAX_FIND_MATCHES`].
        limit: u8,
        /// The most calls, at most [`MAX_FIND_CALLS`].
        calls: u8,
    } => Vec<FoundText>,
    /// A terminal's colours, by its screen's rows.
    ReadColours [TextCondition] {
        /// The text subject.
        subject: Subject,
        /// The [`Visible`] of the screen.
        screen: StepPlace,
        /// The [`ReadText`] of its top line, whose length is a row's.
        top: StepPlace,
    } => Vec<Vec<TerminalColourRun>>,
    /// Whether a point lies before, at or after another.
    ComparePoints [TextCondition] {
        /// The text subject.
        subject: Subject,
        /// The point.
        point: Point,
        /// The other.
        than: Point,
    } => Order,
}

/// The nodes an [`IsOneOf`] names, at least one, so that it cannot ask about
/// none (`docs/design/protocol.md`, change 7):
///
/// ```compile_fail,E0560
/// use verbatim_model::peer::batch::{IsOneOf, Subject};
/// use verbatim_model::peer::{IdRef, Node};
///
/// fn none(node: &IdRef<Node>) -> IsOneOf {
///     IsOneOf { subject: Subject::Node(node.clone()), equal: None, at_address: Vec::new() }
/// }
/// ```
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub enum Candidates {
    /// The node met by NVDA's equality, at place 0, then those met only at
    /// their addresses.
    Equal(IdRef<Node>, Vec<IdRef<Node>>),
    /// Only nodes met at their addresses.
    AtAddress(NonEmpty<IdRef<Node>>),
}

impl Candidates {
    /// Each node in its place, with whether it is met only at its address.
    pub fn iter(&self) -> impl Iterator<Item = (&IdRef<Node>, bool)> {
        let (equal, at_address): (Option<&IdRef<Node>>, Vec<&IdRef<Node>>) = match self {
            Self::Equal(equal, at_address) => (Some(equal), at_address.iter().collect()),
            Self::AtAddress(at_address) => (None, at_address.iter().collect()),
        };
        let equal = equal.into_iter().map(|node| (node, false));
        equal.chain(at_address.into_iter().map(|node| (node, true)))
    }
}

/// A walk down the tree.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Walk {
    /// How deep it goes, at most [`MAX_DEPTH`].
    pub depth: u32,
    /// The view it walks.
    pub view: View,
    /// What a node must match to be answered.
    pub matcher: Option<Matcher>,
    /// What a node must match for its subtree to be left out.
    pub prune: Option<Matcher>,
    /// Whether the start is tested and answered too.
    pub include_subject: bool,
    /// The most nodes answered.
    pub limit: u32,
    /// The most nodes visited, at most [`MAX_NODES`].
    pub nodes: u32,
}

/// How a [`WaitForCaret`] compares the caret with its starting point. Its time
/// begins as the reader does, which is asked after the key was sent.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct CaretWait {
    /// The selection as it was.
    pub from: IdRef<Baseline>,
    /// The starting line's text.
    pub line: String,
    /// The caret's byte offset in it.
    pub offset: u32,
    /// The starting word, when the unit at the caret is compared.
    pub word: Option<String>,
    /// The other parts of the effect test.
    pub effect: EffectTest,
    /// How often it checks, at least [`MIN_POLL_US`].
    pub poll_us: u32,
    /// How long it looks, at most [`MAX_BOUND_US`].
    pub bound_us: u32,
    /// Whether an event heard soon after it begins brings a look forward.
    pub events: bool,
}

/// An object's properties as a reader read them.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct NodeRead {
    /// The node.
    pub node: IdRef<Node>,
    /// Its nearest window.
    pub window: NodeWindow,
    /// The properties.
    pub values: PropertyReads,
}

/// A [`Test`]'s answer.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct Tested {
    /// Whether the subject matched.
    pub matched: bool,
    /// The subject, with what the test read.
    pub node: NodeRead,
}

/// An [`Ancestors`]' answer.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct Ancestry {
    /// The ancestors, nearest first.
    pub ancestors: Vec<NodeRead>,
    /// Where the walk ended.
    pub end: WalkEnd,
    /// The provider probes it made of windows no class or verdict decided,
    /// for Core to write as its verdicts.
    pub probes: Vec<Probe>,
}

/// A node a walk down the tree answered.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct Descendant {
    /// The node.
    pub node: NodeRead,
    /// Its parent's place in the list, when answered.
    pub parent: Option<u32>,
    /// Which start it lies under.
    pub root: u32,
}

/// A [`Descendants`]' answer.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct Descended {
    /// The nodes, in tree order.
    pub nodes: Vec<Descendant>,
    /// Whether the walk visited every node it was asked to.
    pub complete: bool,
}

/// A selection's ends, held.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct HeldSelection {
    /// Its start.
    pub start: IdRef<Anchor>,
    /// Its end.
    pub end: IdRef<Anchor>,
    /// Whether its start is the text's.
    pub at_text_start: bool,
}

/// A [`Caret`]'s answer.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct CaretAt {
    /// The caret.
    pub caret: IdRef<Anchor>,
    /// The selection, when something is selected.
    pub selection: Option<HeldSelection>,
    /// The selection's range, the next baseline.
    pub held: IdRef<Baseline>,
    /// The selection's character offsets, where the text counts by them.
    pub offsets: Option<EditSelection>,
    /// The caret's character offset, when asked.
    pub char_offset: Option<u32>,
}

/// One unit of text. One whose offsets are not character boundaries of its
/// text does not decode.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
#[serde(try_from = "ChunkFields")]
pub struct Chunk {
    /// The unit.
    pub unit: TextUnit,
    /// The text, at most [`MAX_CHUNK_BYTES`].
    pub text: String,
    /// Its start.
    pub start: IdRef<Anchor>,
    /// The byte offset of the point the read was about.
    pub offset: u32,
    /// The languages of spans of it.
    pub languages: Vec<LanguageRun>,
    /// The formatting of stretches of it.
    pub formats: Vec<FormatRun>,
    /// Whether it is known to be the text's first.
    pub first: bool,
    /// Whether it is known to be the text's last.
    pub last: bool,
    /// Whether it was cut.
    pub truncated: bool,
}

/// A [`Chunk`] before its offsets are checked.
#[derive(Deserialize)]
struct ChunkFields {
    unit: TextUnit,
    text: String,
    start: IdRef<Anchor>,
    offset: u32,
    languages: Vec<LanguageRun>,
    formats: Vec<FormatRun>,
    first: bool,
    last: bool,
    truncated: bool,
}

impl TryFrom<ChunkFields> for Chunk {
    type Error = &'static str;

    fn try_from(fields: ChunkFields) -> Result<Self, Self::Error> {
        let at = |offset: u32| {
            usize::try_from(offset).is_ok_and(|offset| fields.text.is_char_boundary(offset))
        };
        let languages = fields.languages.iter().map(|run| (run.start, run.end));
        let formats = fields.formats.iter().map(|run| (run.start, run.end));
        if fields.text.len() > MAX_CHUNK_BYTES {
            return Err("a chunk is longer than the most one carries");
        }
        if !at(fields.offset)
            || languages
                .chain(formats)
                .any(|(start, end)| start > end || !at(start) || !at(end))
        {
            return Err("a chunk's offset is not a character boundary of its text");
        }
        Ok(Self {
            unit: fields.unit,
            text: fields.text,
            start: fields.start,
            offset: fields.offset,
            languages: fields.languages,
            formats: fields.formats,
            first: fields.first,
            last: fields.last,
            truncated: fields.truncated,
        })
    }
}

/// A [`ReadText`]'s answer.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct Chunks {
    /// How many units the movement went, signed as asked.
    pub moved: i32,
    /// The units, at least one: a read that finds none fails.
    pub chunks: NonEmpty<Chunk>,
    /// For a trimmed read, runs of lines of one padded length.
    pub padded: Option<Vec<(u32, u32)>>,
    /// The first chunk's character offset, when asked.
    pub char_offset: Option<u32>,
}

/// Where a move by sentence took the caret.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, NamesIds)]
pub enum Sentence {
    /// To this sentence.
    Moved(String),
    /// To the text's end, past its last sentence.
    End,
    /// Nowhere: it was at the text's start, whose first sentence this is.
    StayedAtStart(String),
}

/// A [`MoveBySentence`]'s answer.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct SentenceMoved {
    /// Where the caret went.
    pub to: Sentence,
    /// The line the caret is on.
    pub line: Chunk,
    /// The next selection baseline.
    pub baseline: IdRef<Baseline>,
}

/// A [`Visible`]'s answer.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct VisibleText {
    /// Its start.
    pub start: IdRef<Anchor>,
    /// Its end.
    pub end: IdRef<Anchor>,
    /// Whether it starts at the text's start.
    pub at_text_start: bool,
    /// Its text, each line without the spaces at its end.
    pub text: String,
    /// Runs of lines of one padded length.
    pub padded: Vec<(u32, u32)>,
}

/// A [`Move`]'s answer.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct Moved {
    /// How many units it went, signed as asked.
    pub moved: i32,
    /// Where it started.
    pub from: IdRef<Anchor>,
    /// Where it landed.
    pub to: IdRef<Anchor>,
    /// The landing's character offset, when asked.
    pub char_offset: Option<u32>,
}

/// Where a point lies by another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Order {
    /// Before it.
    Before,
    /// At it.
    Same,
    /// After it.
    After,
}

/// How many workers abandoned to calls that never returned end a peer.
pub const MOST_ABANDONED: u32 = 8;

/// How a peer is, as its [`Ping`] answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Vitals {
    /// Whether a thread of its own that must not stall has.
    pub stalled: bool,
    /// How many workers it has abandoned to calls that never returned.
    pub abandoned: u32,
}

/// What an earlier step found, as a condition tests it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepHolds {
    /// The step.
    pub on: StepPlace,
    /// What of it.
    pub check: Check,
}

/// What a [`TextCondition`] tests.
#[derive(Clone, Debug, Serialize, Deserialize, NamesIds)]
pub enum Holds {
    /// What an earlier step found.
    Step(StepHolds),
    /// Whether `point` lies at or before `than` in this step's text.
    NotAfter {
        /// The point.
        point: Point,
        /// The other.
        than: Point,
    },
}

/// What must hold, or when `negated` must not, for a step with no text to
/// run: only what an earlier step found, since it has no text to compare
/// points in (`docs/design/protocol.md`, change 7).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Condition {
    /// The test.
    pub test: StepHolds,
    /// Whether it must not hold.
    pub negated: bool,
}

/// What must hold, or when `negated` must not, for a text step to run:
/// what an earlier step found, or how two points of its text lie.
#[derive(Clone, Debug, Serialize, Deserialize, NamesIds)]
pub struct TextCondition {
    /// The test.
    pub test: Holds,
    /// Whether it must not hold.
    pub negated: bool,
}

impl From<Condition> for TextCondition {
    fn from(condition: Condition) -> Self {
        Self {
            test: Holds::Step(condition.test),
            negated: condition.negated,
        }
    }
}

/// When a step runs, as its kind's condition says.
#[derive(Clone, Copy, Debug)]
pub enum When<'a> {
    /// Whenever the steps it names are done.
    Always,
    /// A step with no text, under this condition.
    Step(&'a Condition),
    /// A text step, under this condition.
    Text(&'a TextCondition),
}

/// The kinds of condition: [`Condition`] and [`TextCondition`]. Only they
/// are.
pub trait Guard:
    Clone + fmt::Debug + Serialize + DeserializeOwned + NamesIds + guard::Sealed
{
    /// When a step under `when` runs.
    fn view(when: Option<&Self>) -> When<'_>;

    /// The earlier step it tests, `None` for one that compares points.
    fn tested(&self) -> Option<StepPlace>;
}

mod guard {
    /// What only the kinds of condition are.
    pub trait Sealed {}
}

impl guard::Sealed for Condition {}
impl guard::Sealed for TextCondition {}

impl Guard for Condition {
    fn view(when: Option<&Self>) -> When<'_> {
        when.map_or(When::Always, When::Step)
    }

    fn tested(&self) -> Option<StepPlace> {
        Some(self.test.on)
    }
}

impl Guard for TextCondition {
    fn view(when: Option<&Self>) -> When<'_> {
        when.map_or(When::Always, When::Text)
    }

    fn tested(&self) -> Option<StepPlace> {
        match &self.test {
            Holds::Step(holds) => Some(holds.on),
            Holds::NotAfter { .. } => None,
        }
    }
}

/// A step that travels, with the kind of condition it takes.
pub trait Conditioned: Sized {
    /// The condition it takes.
    type Condition: Guard;

    /// The operation of `step`.
    fn op(step: BatchStep<Self>) -> Op;
}

/// One step of a batch, with the condition its own kind takes, so that a
/// condition no step of its kind can run under cannot be written: a step
/// with no text compares no points,
///
/// ```compile_fail,E0308
/// use verbatim_model::peer::batch::{BatchStep, Holds, Point, Read, Subject, TextCondition};
/// use verbatim_model::peer::{IdRef, Node};
///
/// fn read(node: &IdRef<Node>) -> BatchStep<Read> {
///     let test = Holds::NotAfter { point: Point::Start, than: Point::End };
///     let when = TextCondition { test, negated: false };
///     let step = Read { subject: Subject::Node(node.clone()), set: Vec::new() };
///     BatchStep { step, when: Some(when) }
/// }
/// ```
///
/// A text step compares points:
///
/// ```
/// use verbatim_model::peer::batch::{BatchStep, Holds, Point, Subject, TextCondition, Visible};
/// use verbatim_model::peer::{IdRef, Node};
///
/// fn visible(node: &IdRef<Node>) -> BatchStep<Visible> {
///     let test = Holds::NotAfter { point: Point::Start, than: Point::End };
///     let when = TextCondition { test, negated: false };
///     BatchStep { step: Visible { subject: Subject::Node(node.clone()) }, when: Some(when) }
/// }
/// ```
#[derive(Debug, Serialize, Deserialize)]
#[serde(bound(serialize = "S: Serialize", deserialize = "S: Deserialize<'de>"))]
pub struct BatchStep<S: Conditioned> {
    /// The step.
    pub step: S,
    /// When it runs; `None` whenever the steps it names are done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<S::Condition>,
}

impl<S: Conditioned> BatchStep<S> {
    /// `step`, run whenever the steps it names are done.
    #[must_use]
    pub fn boxed(step: S) -> Box<Self> {
        Box::new(Self { step, when: None })
    }
}

impl<S: Conditioned> std::ops::Deref for BatchStep<S> {
    type Target = S;

    fn deref(&self) -> &S {
        &self.step
    }
}

impl<S: Conditioned> std::ops::DerefMut for BatchStep<S> {
    fn deref_mut(&mut self) -> &mut S {
        &mut self.step
    }
}

impl<S: Conditioned + NamesIds> NamesIds for BatchStep<S> {
    fn names_ids(&mut self, seen: &mut SeenRef<'_>) {
        self.step.names_ids(seen);
        self.when.names_ids(seen);
    }
}

impl<S: Conditioned> From<BatchStep<S>> for Op {
    fn from(step: BatchStep<S>) -> Self {
        S::op(step)
    }
}

/// A batch as it travels. One that breaks a rule of [`Batch::new`] does not
/// decode, so a reader's executor checks none of them again.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
#[serde(try_from = "BatchFields")]
pub struct Batch {
    steps: Vec<Op>,
}

/// A [`Batch`] before its rules are checked.
#[derive(Deserialize)]
struct BatchFields {
    steps: Vec<Op>,
}

impl TryFrom<BatchFields> for Batch {
    type Error = Malformed;

    fn try_from(fields: BatchFields) -> Result<Self, Malformed> {
        Self::new(fields.steps)
    }
}

/// Why a message's content breaks the protocol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Malformed {
    /// A batch has no steps or too many, or an answer not as many.
    StepCount,
    /// A step's count, depth or time is out of its bounds.
    Bounds,
    /// A step names a later one, or an answer its kind does not give.
    StepNamed,
    /// An answer is not of the kind its request asks.
    Kind,
    /// An answer's properties are not the ones its step asks.
    Properties,
    /// A walk down the tree names a parent that is not an earlier node
    /// under the same start, or its starts go back.
    Tree,
    /// A tell's found window names no thread, which a reader reads with
    /// the window (Claude, 2026-12-08).
    Window,
}

impl std::fmt::Display for Malformed {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::StepCount => "the number of steps is not one the request may have",
            Self::Bounds => "a step is out of its bounds",
            Self::StepNamed => "a step names an answer it cannot",
            Self::Kind => "an answer is not of its request's kind",
            Self::Properties => "an answer's properties are not its step's",
            Self::Tree => "a walk down the tree names a parent out of its place",
            Self::Window => "a tell's found window names no thread",
        })
    }
}

impl std::error::Error for Malformed {}

impl Batch {
    /// The batch of `steps`.
    ///
    /// # Errors
    ///
    /// When it has no steps or too many, a step is out of its bounds, or one
    /// names a later step or a kind of answer an earlier one does not give.
    pub fn new(steps: Vec<Op>) -> Result<Self, Malformed> {
        if steps.is_empty() || steps.len() > MAX_STEPS {
            return Err(Malformed::StepCount);
        }
        for (place, step) in steps.iter().enumerate() {
            if !step.within_bounds() {
                return Err(Malformed::Bounds);
            }
            if !step.names_earlier(steps.get(..place).unwrap_or_default()) {
                return Err(Malformed::StepNamed);
            }
        }
        Ok(Self { steps })
    }

    /// The steps.
    #[must_use]
    pub fn steps(&self) -> &[Op] {
        &self.steps
    }

    /// Whether the listener takes every step: it takes all but
    /// [`WaitForCaret`], the outpost's alone (`docs/design/protocol.md`,
    /// change 3).
    fn listener_takes(&self) -> bool {
        !self
            .steps
            .iter()
            .any(|step| matches!(step, Op::WaitForCaret(_)))
    }
}

/// A batch the listener takes: one with no step only an outpost takes, so
/// that the listener is never sent a step it does not take
/// (`docs/design/protocol.md`, change 3). One that has such a step does not
/// decode.
#[derive(Debug, Deserialize, NamesIds)]
#[serde(try_from = "Batch")]
pub struct ListenerBatch {
    batch: Batch,
}

impl Serialize for ListenerBatch {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.batch.serialize(serializer)
    }
}

impl TryFrom<Batch> for ListenerBatch {
    type Error = OutpostsAlone;

    fn try_from(batch: Batch) -> Result<Self, OutpostsAlone> {
        if batch.listener_takes() {
            Ok(Self { batch })
        } else {
            Err(OutpostsAlone(batch))
        }
    }
}

impl ListenerBatch {
    /// The batch.
    #[must_use]
    pub fn into_batch(self) -> Batch {
        self.batch
    }

    /// The steps.
    #[must_use]
    pub fn steps(&self) -> &[Op] {
        self.batch.steps()
    }
}

/// A batch with a step only an outpost takes, given back.
#[derive(Debug)]
pub struct OutpostsAlone(pub Batch);

impl std::fmt::Display for OutpostsAlone {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("a batch has a step only an outpost takes")
    }
}

impl Op {
    /// Whether its counts, depths and times are within their bounds.
    fn within_bounds(&self) -> bool {
        match self {
            Self::Ancestors(step) => step.depth <= MAX_DEPTH,
            Self::Descendants(step) => {
                let walk = &step.walk;
                walk.depth <= MAX_DEPTH && walk.nodes <= MAX_NODES && walk.limit <= walk.nodes
            }
            Self::ReadText(step) => {
                let most = if step.whole {
                    MAX_WHOLE_UNITS
                } else {
                    MAX_UNITS
                };
                (1..=most).contains(&step.count)
            }
            Self::WaitForCaret(step) => {
                step.wait.poll_us >= MIN_POLL_US && step.wait.bound_us <= MAX_BOUND_US
            }
            Self::FindText(step) => {
                step.read >= 1 && step.limit <= MAX_FIND_MATCHES && step.calls <= MAX_FIND_CALLS
            }
            Self::Read(_)
            | Self::Test(_)
            | Self::Related(_)
            | Self::IsOneOf(_)
            | Self::Activate(_)
            | Self::TakeFocus(_)
            | Self::Caret(_)
            | Self::ReadRange(_)
            | Self::CompareSelection(_)
            | Self::Select(_)
            | Self::Locate(_)
            | Self::MoveBySentence(_)
            | Self::Visible(_)
            | Self::Move(_)
            | Self::ReadColours(_)
            | Self::ComparePoints(_) => true,
        }
    }

    /// Its subject, `None` for a step that names no object.
    #[must_use]
    pub fn subject(&self) -> Option<&Subject> {
        Some(match self {
            Self::Read(step) => &step.subject,
            Self::Test(step) => &step.subject,
            Self::Related(step) => &step.subject,
            Self::Ancestors(step) => &step.subject,
            Self::Descendants(step) => &step.subject,
            Self::IsOneOf(step) => &step.subject,
            Self::Activate(step) => &step.subject,
            Self::TakeFocus(step) => &step.subject,
            Self::Caret(step) => &step.subject,
            Self::ReadText(step) => &step.subject,
            Self::ReadRange(step) => &step.subject,
            Self::CompareSelection(step) => &step.subject,
            Self::Select(step) => &step.subject,
            Self::Locate(step) => &step.subject,
            Self::MoveBySentence(step) => &step.subject,
            Self::WaitForCaret(step) => &step.subject,
            Self::Visible(step) => &step.subject,
            Self::Move(step) => &step.subject,
            Self::FindText(step) => &step.subject,
            Self::ReadColours(step) => &step.subject,
            Self::ComparePoints(step) => &step.subject,
        })
    }

    /// The points it names.
    fn points(&self) -> Vec<&Point> {
        fn range<'a>(
            start: &'a Point,
            end: &'a Point,
            past: Option<&'a Through>,
        ) -> Vec<&'a Point> {
            let mut points = vec![start, end];
            points.extend(past.into_iter().flat_map(|past| [&past.start, &past.end]));
            points
        }
        match self {
            Self::ReadText(step) => vec![&step.at],
            Self::Locate(step) => vec![&step.at],
            Self::Move(step) => vec![&step.at],
            Self::FindText(step) => vec![&step.at],
            Self::ReadRange(step) => range(&step.start, &step.end, step.through.as_ref()),
            Self::Select(step) => range(&step.start, &step.end, step.through.as_ref()),
            Self::ComparePoints(step) => vec![&step.point, &step.than],
            Self::Read(_)
            | Self::Test(_)
            | Self::Related(_)
            | Self::Ancestors(_)
            | Self::Descendants(_)
            | Self::IsOneOf(_)
            | Self::Activate(_)
            | Self::TakeFocus(_)
            | Self::Caret(_)
            | Self::CompareSelection(_)
            | Self::MoveBySentence(_)
            | Self::WaitForCaret(_)
            | Self::Visible(_)
            | Self::ReadColours(_) => Vec::new(),
        }
    }
}

impl Op {
    /// Whether each answer it names is one a step of `earlier` gives.
    fn names_earlier(&self, earlier: &[Self]) -> bool {
        let kind = |place: StepPlace| earlier.get(usize::from(place.0)).map(Self::kind);
        let answers =
            |holds: &StepHolds| kind(holds.on).is_some_and(|kind| kind.answers(holds.check));
        let mut points = self.points();
        let mut holds = match self.when() {
            When::Always => true,
            When::Step(when) => answers(&when.test),
            When::Text(when) => match &when.test {
                Holds::Step(holds) => answers(holds),
                Holds::NotAfter { point, than } => {
                    points.extend([point, than]);
                    true
                }
            },
        };
        if let Some(Subject::Result(of) | Subject::Item { of, .. }) = self.subject() {
            holds &= kind(*of).is_some_and(OpKind::gives_nodes);
        }
        match self {
            Op::ReadColours(step) => {
                holds &= kind(step.screen) == Some(OpKind::Visible)
                    && kind(step.top) == Some(OpKind::ReadText);
            }
            Op::CompareSelection(step) => {
                holds &= kind(step.after) == Some(OpKind::Caret);
                if let Before::SelectionOf(place) = step.before {
                    holds &= kind(place) == Some(OpKind::Caret);
                }
            }
            Op::Read(_)
            | Op::Test(_)
            | Op::Related(_)
            | Op::Ancestors(_)
            | Op::Descendants(_)
            | Op::IsOneOf(_)
            | Op::Activate(_)
            | Op::TakeFocus(_)
            | Op::Caret(_)
            | Op::ReadText(_)
            | Op::ReadRange(_)
            | Op::Select(_)
            | Op::Locate(_)
            | Op::MoveBySentence(_)
            | Op::WaitForCaret(_)
            | Op::Visible(_)
            | Op::Move(_)
            | Op::FindText(_)
            | Op::ComparePoints(_) => {}
        }
        holds
            && points.into_iter().all(|point| match point {
                Point::Of(place, of) => kind(*place) == Some(of.kind()),
                Point::Start | Point::End | Point::Held { .. } | Point::Baseline { .. } => true,
            })
    }
}

impl OpKind {
    /// Whether a step of this kind answers nodes.
    const fn gives_nodes(self) -> bool {
        matches!(
            self,
            Self::Read | Self::Test | Self::Related | Self::Ancestors | Self::Descendants
        )
    }

    /// Whether a step of this kind answers `check`.
    const fn answers(self, check: Check) -> bool {
        match check {
            Check::Matched => matches!(self, Self::Test),
            Check::Found => {
                self.gives_nodes()
                    || matches!(
                        self,
                        Self::IsOneOf | Self::Caret | Self::WaitForCaret | Self::Move
                    )
            }
        }
    }
}

/// What a step found not there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Missing {
    /// An object named by a reference, that the reader does not have or that
    /// is of another sort.
    Id,
    /// The object its subject names by no id, or the caret of a text that has
    /// none.
    Object,
}

/// One step's outcome.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub enum StepOutcome {
    /// Its answer.
    Done(Done),
    /// Refused.
    Refused(StepRefusal),
    /// What it names is not there.
    NotThere(Missing),
    /// It failed, so.
    Failed(Failure),
    /// Not run, since its condition does not hold or tests a step that has no
    /// answer.
    Skipped,
}

/// A batch's result: each step's outcome.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct Results {
    /// The outcomes, in the steps' order.
    pub steps: Vec<StepOutcome>,
}

impl Results {
    /// Every provider probe its steps made, for Core to write as its
    /// verdicts as the answer arrives: each walk's, and each read of
    /// [`PropertyId::UiaProvider`].
    #[must_use]
    pub fn probes(&self) -> Vec<Probe> {
        let done = self.steps.iter().filter_map(|step| match step {
            StepOutcome::Done(done) => Some(done),
            StepOutcome::Refused(_)
            | StepOutcome::NotThere(_)
            | StepOutcome::Failed(_)
            | StepOutcome::Skipped => None,
        });
        done.flat_map(Done::probes).collect()
    }
}

impl Done {
    /// The provider probes this answer carries.
    fn probes(&self) -> Vec<Probe> {
        match self {
            Self::Read(read) => read.probe().into_iter().collect(),
            Self::Test(tested) => tested.node.probe().into_iter().collect(),
            Self::Related(reads) => reads.iter().filter_map(NodeRead::probe).collect(),
            Self::Ancestors(ancestry) => {
                let read = ancestry.ancestors.iter().filter_map(NodeRead::probe);
                ancestry.probes.iter().copied().chain(read).collect()
            }
            Self::Descendants(descended) => {
                let nodes = descended.nodes.iter();
                nodes.filter_map(|each| each.node.probe()).collect()
            }
            Self::IsOneOf(_)
            | Self::Activate(_)
            | Self::TakeFocus(())
            | Self::Caret(_)
            | Self::ReadText(_)
            | Self::ReadRange(_)
            | Self::CompareSelection(_)
            | Self::Select(_)
            | Self::Locate(_)
            | Self::MoveBySentence(_)
            | Self::WaitForCaret(_)
            | Self::Visible(_)
            | Self::Move(_)
            | Self::FindText(_)
            | Self::ReadColours(_)
            | Self::ComparePoints(_) => Vec::new(),
        }
    }
}

impl NodeRead {
    /// Its read of [`PropertyId::UiaProvider`], when it made one.
    fn probe(&self) -> Option<Probe> {
        // A value of another kind, or a failed read, is malformed, which the
        // read's own parse refuses for the job that asked it; it holds no
        // probe to write.
        match &self.values.answer(PropertyId::UiaProvider)?.value {
            Ok(Some(PropertyValue::Probe(probe))) => Some(*probe),
            Ok(Some(_) | None)
            | Err(AppFailure::TimedOut | AppFailure::Unreadable | AppFailure::Code(_)) => None,
        }
    }
}

names_no_ids!(
    Check,
    Condition,
    SelectionEdge,
    StepHolds,
    Filters,
    FoundText,
    Located,
    Missing,
    Order,
    PointOf,
    RangeText,
    Redirect,
    Relation,
    StepPlace,
    StepRefusal,
    Vitals,
    View,
    Waited,
    Verdict,
    Walk,
    WalkEnd,
    WindowOf,
    EffectTest,
);
