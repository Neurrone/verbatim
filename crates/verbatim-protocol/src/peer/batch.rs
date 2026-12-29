//! A batch as it travels: steps from the one shared list, and each step's
//! outcome
//! (ADR 0007, "The rewrite", "How Core asks the readers"). Core writes one
//! through a [`Plan`](super::plan::Plan) of typed steps.
//!
//! Each step is declared once, with its answer, so a batch and the parse of
//! its answer cannot disagree.

use std::num::NonZeroU8;

use serde::{Deserialize, Serialize};
use verbatim_names_ids::NamesIds;

pub use super::condition::{
    BatchStep, Condition, Conditioned, Guard, Holds, StepHolds, TextCondition, When,
};
use super::declare::{Field, Ruled, Rules, job_step, no_probes, only_points, steps, unbounded};
pub use super::fields::{
    ControlStart, EndEdge, FormattedText, Inner, ListedText, MAX_CONTROLS, MAX_OPENING, MAX_RUNS,
    Piece, PlainText, ReaderFields, ReaderFormattedChunks, StartEdge, TextRun,
};
use super::ids::names_no_ids;
pub use super::matcher::Matcher;
use super::message::Time;
use super::outcome::Probes as _;
pub use super::outcome::{Missing, Results, StepOutcome};
use super::program::NonEmpty;
pub use super::properties::ReadSet;
use super::reference::{
    ActionNodeRef, Addressed, Anchor, Baseline, CoreRef, FormattedTextNodeRef, NodeRef,
    ReaderNodeRef, ReaderRef, TextNodeRef, UiaNode,
};
pub use super::subject::{Earlier, Named, Subject, SubjectSeal};
pub use super::text_answers::{
    CaretAt, Chunk, Chunks, HeldSelection, Moved, ReaderCaretAt, ReaderChunk, ReaderChunks,
    ReaderHeldSelection, ReaderMoved, ReaderSentenceMoved, ReaderVisibleText, Sentence,
    SentenceMoved, UncheckedChunk, VisibleText,
};
use super::walk::{Ancestors, PathFrom, Resume, Subtree, UiaControllerFor};
use super::walk_answers::{
    ReaderCrossingWalkAnswer, ReaderNodeAnswer, ReaderPathAnswer, ReaderTested, SubtreeAnswer,
    Tested,
};
pub use verbatim_model::Order;
use verbatim_model::objects::{Probe, RuntimeId};
pub use verbatim_model::steps::{
    Check, EffectTest, FoundText, Located, MAX_FIND_CALLS, MAX_FIND_MATCHES, MAX_STEPS, MAX_UNITS,
    MAX_WHOLE_UNITS, RangeText, StepRefusal,
};
use verbatim_model::{
    ActionName, Backend, FormatSet, SelectionDifference, TerminalColourRun, TextMovement, TextUnit,
    WindowHandle,
};

/// A step's place in its batch, counted from 0. A later step names an
/// earlier one's answer by it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct StepPlace(pub u8);

/// Whether an MSAA event's subject ([`Subject::event`]) is read with
/// NVDA's redirect of a focus event.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Redirect {
    /// None: the object the ids name.
    No,
    /// A focus event's: a list at child 0, or a client of a window whose
    /// class contains `SysListView32`, is taken as its focused child, when
    /// that is an integer child above 0 other than the event's
    /// (`IAccessibleHandler/__init__.py` 741 to 758). The object read is
    /// held by the event's window and object with that child.
    ListChild,
    /// NVDA's `objectWithFocus` in an MSAA window: the client object's
    /// `accFocus` followed until it names nothing, or the object it was
    /// asked of (`NVDAObjects/IAccessible/__init__.py` 542 to 560). The
    /// object read is the last one named, held by its own ids.
    FocusChain,
}

/// Core's standing verdict on the API a window is read through, sent with
/// a batch so that its walks make no probe of that window, as NVDA keeps its
/// verdicts for half a second (`docs/parity/backends.md`, "The UIA provider
/// probe").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Verdict {
    /// The window.
    pub window: WindowHandle,
    /// Its API.
    pub backend: Backend,
}

/// An ancestor Core already knows, at which a walk up the tree stops.
#[derive(Clone, Debug, Serialize, Deserialize, NamesIds)]
pub enum Known {
    /// An element, by its runtime id, as the focus ancestry holds an entry
    /// whose identity has one ([`Identity::known`](super::Identity::known)).
    Runtime(RuntimeId),
    /// A node.
    Node(ReaderNodeRef),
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
    /// The start of the first chunk of a [`ReadText`] or a
    /// [`ReadTextWithFormatting`].
    ChunkStart,
    /// The end of the first chunk of a [`ReadText`] or a
    /// [`ReadTextWithFormatting`].
    ChunkEnd,
    /// The start of a [`Visible`]'s range.
    VisibleStart,
    /// The end of a [`Visible`]'s range.
    VisibleEnd,
    /// Where a [`Move`] landed.
    Moved,
}

impl PointOf {
    /// Whether a step of kind `kind` answers it.
    pub(super) const fn answered_by(self, kind: OpKind) -> bool {
        match self {
            Self::Caret | Self::SelectionStart | Self::SelectionEnd => {
                matches!(kind, OpKind::Caret)
            }
            Self::ChunkStart | Self::ChunkEnd => {
                matches!(kind, OpKind::ReadText | OpKind::ReadTextWithFormatting)
            }
            Self::VisibleStart | Self::VisibleEnd => matches!(kind, OpKind::Visible),
            Self::Moved => matches!(kind, OpKind::Move),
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
        anchor: ReaderRef<Anchor>,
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
        baseline: ReaderRef<Baseline>,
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
    Baseline(ReaderRef<Baseline>),
    /// The selection an earlier [`Caret`] read.
    SelectionOf(StepPlace),
}

steps! {
    objects [Condition] {
        /// The subject's properties.
        Read {
            /// The object.
            subject: Subject<NodeRef>,
            /// The properties.
            set: ReadSet<NodeRef>,
        } => ReaderNodeAnswer<NodeRef> [by_hand]: Rules {
            within: unbounded,
            needs: only_points,
            gives: Gives::Nodes,
            probes: |read| read.probe().into_iter().collect(),
            acts: false,
        },
        /// Whether the subject matches.
        Test {
            /// The object.
            subject: Subject<NodeRef>,
            /// The test.
            matcher: Matcher,
        } => ReaderTested [turned Tested]: Rules {
            within: unbounded,
            needs: only_points,
            gives: Gives::Nodes,
            probes: |tested| tested.node.probe().into_iter().collect(),
            acts: false,
        },
        /// Which of the nodes Core names the subject is, by its place among
        /// them.
        IsOneOf {
            /// The object.
            subject: Subject<NodeRef>,
            /// The nodes, at least one.
            candidates: Candidates,
        } => Option<u32> [same]: Rules {
            within: unbounded,
            needs: only_points,
            gives: Gives::Found,
            probes: no_probes,
            acts: false,
        },
        /// The subject's default action.
        Activate {
            /// The object.
            subject: Subject<ActionNodeRef>,
        } => Option<ActionName> [same]: Rules::acts(),
        /// Give the subject the keyboard focus: UI Automation's `SetFocus`,
        /// or MSAA's `accSelect` with `SELFLAG_TAKEFOCUS`, as NVDA's `setFocus`
        /// does. The focus event it causes is told as any
        /// other.
        TakeFocus {
            /// The object.
            subject: Subject<ActionNodeRef>,
        } => () [same]: Rules::acts(),
    }
    text [TextCondition] {
        /// The caret and the selection.
        Caret {
            /// The text subject.
            subject: Subject<TextNodeRef>,
            /// Whether the caret's character offset is answered.
            char_offset: bool,
        } => ReaderCaretAt [turned CaretAt]: Rules {
            within: unbounded,
            needs: only_points,
            gives: Gives::Found,
            probes: no_probes,
            acts: false,
        },
        /// Units of text from a point.
        ReadText {
            /// The text subject.
            subject: Subject<TextNodeRef>,
            /// Where it starts.
            at: Point,
            /// How it moves first, if at all.
            movement: Option<TextMovement>,
            /// The unit.
            unit: TextUnit,
            /// How many, 1 to [`MAX_UNITS`], or to [`MAX_WHOLE_UNITS`] when
            /// `whole`.
            count: u16,
            /// Whether the units are read as one span from the point itself.
            whole: bool,
            /// Whether each line loses the spaces at its end.
            trim: bool,
            /// Whether the first chunk's character offset is answered.
            char_offset: bool,
        } => ReaderChunks [turned Chunks]: Rules {
            within: |step| (1..=if step.whole { MAX_WHOLE_UNITS } else { MAX_UNITS }).contains(&step.count),
            needs: only_points,
            gives: Gives::Nothing,
            probes: no_probes,
            acts: false,
        },
        /// Units of text with the controls they are in and their formatting:
        /// NVDA's `getTextWithFields` (`textInfos/__init__.py` 449).
        ReadTextWithFormatting {
            /// The text's element: UI Automation alone has formatting today
            /// ([`TextNodeRef`] says what no other node can be written).
            subject: Subject<FormattedTextNodeRef>,
            /// Where it starts.
            at: Point,
            /// The unit.
            unit: TextUnit,
            /// How many, 1 to [`MAX_UNITS`].
            count: u16,
            /// The formatting read, beside the language.
            formats: FormatSet,
            /// What is read of each control.
            controls: ReadSet<FormattedTextNodeRef>,
            /// Whether the first chunk's character offset is answered.
            char_offset: bool,
        } => ReaderFormattedChunks [by_hand]: Rules {
            within: |step| (1..=MAX_UNITS).contains(&step.count),
            needs: only_points,
            gives: Gives::Nothing,
            probes: |read| read.probes(),
            acts: false,
        },
        /// The text between two points.
        ReadRange {
            /// The text subject.
            subject: Subject<TextNodeRef>,
            /// One end.
            start: Point,
            /// The other end.
            end: Point,
            /// When set, the text runs through the character at the later end.
            through: Option<Through>,
            /// Whether each line loses the spaces at its end.
            trim: bool,
        } => RangeText [same]: Rules::reads(),
        /// How the selection an earlier [`Caret`] read differs from the one
        /// held before it.
        CompareSelection {
            /// The text subject.
            subject: Subject<TextNodeRef>,
            /// The earlier one.
            before: Before,
            /// The [`Caret`].
            after: StepPlace,
            /// Whether the whole new selection is read too, for the general
            /// words, once an end has moved.
            whole: bool,
        } => SelectionDifference [same]: Rules {
            within: unbounded,
            needs: |step| {
                let before = match step.before {
                    Before::SelectionOf(place) => Some((place, OpKind::Caret)),
                    Before::Baseline(_) => None,
                };
                [(step.after, OpKind::Caret)].into_iter().chain(before).collect()
            },
            gives: Gives::Nothing,
            probes: no_probes,
            acts: false,
        },
        /// Select the text between two points; two equal ones move the caret.
        /// Answers when the selection began.
        Select {
            /// The text subject.
            subject: Subject<TextNodeRef>,
            /// One end.
            start: Point,
            /// The other end.
            end: Point,
            /// When set, the text runs through the character at the later end.
            through: Option<Through>,
        } => Time [same]: Rules::acts(),
        /// Where a point is.
        Locate {
            /// The text subject.
            subject: Subject<TextNodeRef>,
            /// The point.
            at: Point,
        } => Located [same]: Rules::reads(),
        /// Move the caret by sentence.
        MoveBySentence {
            /// The text subject.
            subject: Subject<TextNodeRef>,
            /// The starting point.
            from: ReaderRef<Anchor>,
            /// Forward, or else back.
            forward: bool,
        } => ReaderSentenceMoved [turned SentenceMoved]: Rules::acts(),
        /// The text shown on screen, the whole text when the provider shows
        /// none.
        Visible {
            /// The text subject.
            subject: Subject<TextNodeRef>,
        } => ReaderVisibleText [turned VisibleText]: Rules::reads(),
        /// Move a point by units.
        Move {
            /// The text subject.
            subject: Subject<TextNodeRef>,
            /// Where it starts.
            at: Point,
            /// By how many of which unit.
            movement: TextMovement,
            /// Whether the landing's character offset is answered.
            char_offset: bool,
        } => ReaderMoved [turned Moved]: Rules {
            within: unbounded,
            needs: only_points,
            gives: Gives::Found,
            probes: no_probes,
            acts: false,
        },
        /// Search the text from a point, the nearest match first.
        FindText {
            /// The text subject.
            subject: Subject<TextNodeRef>,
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
            /// The most matches, at least one and at most
            /// [`MAX_FIND_MATCHES`].
            limit: NonZeroU8,
            /// The most calls, at least one and at most [`MAX_FIND_CALLS`].
            calls: NonZeroU8,
        } => Vec<FoundText> [same]: Rules {
            within: |step| {
                step.read >= 1
                    && step.limit.get() <= MAX_FIND_MATCHES
                    && step.calls.get() <= MAX_FIND_CALLS
            },
            needs: only_points,
            gives: Gives::Nothing,
            probes: no_probes,
            acts: false,
        },
        /// A terminal's colours, by its screen's rows, read through UI
        /// Automation's text alone (`matrix.txt`, its row), so its subject is an
        /// element ([`TextNodeRef`] says what no other node can be written).
        ReadColours {
            /// The terminal's element.
            subject: Subject<CoreRef<UiaNode>>,
            /// The [`Visible`] of the screen.
            screen: StepPlace,
            /// The [`ReadText`] of its top line, whose length is a row's.
            top: StepPlace,
        } => Vec<Vec<TerminalColourRun>> [same]: Rules {
            within: unbounded,
            needs: |step| vec![(step.screen, OpKind::Visible), (step.top, OpKind::ReadText)],
            gives: Gives::Nothing,
            probes: no_probes,
            acts: false,
        },
        /// Whether a point lies before, at or after another.
        ComparePoints {
            /// The text subject.
            subject: Subject<TextNodeRef>,
            /// The point.
            point: Point,
            /// The other.
            than: Point,
        } => Order [same]: Rules::reads(),
    }
    walks {
        /// The node at the end of a path from a start.
        PathFrom => ReaderPathAnswer<NodeRef>,
        /// The elements a UI Automation element's controller-for relation names.
        UiaControllerFor => Vec<ReaderNodeAnswer<CoreRef<UiaNode>>>,
        /// A start's ancestors, nearest first.
        Ancestors => ReaderCrossingWalkAnswer,
        /// The nodes below a start.
        Subtree => SubtreeAnswer,
        /// A paused walk, resumed.
        Resume => SubtreeAnswer,
    }
}

/// What an answer of the kind can be asked by a later step of its batch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Gives {
    /// Nodes, which it may have found or not.
    Nodes,
    /// Whether it found something.
    Found,
    /// Nothing.
    Nothing,
}

/// The nodes an [`IsOneOf`] names, at least one, so that it cannot ask about
/// none.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub enum Candidates {
    /// The node met by NVDA's equality, at place 0, then those met only at
    /// their addresses.
    Equal(ReaderNodeRef, Vec<ReaderNodeRef>),
    /// Only nodes met at their addresses.
    AtAddress(NonEmpty<ReaderNodeRef>),
}

impl Candidates {
    /// Each node in its place, with whether it is met only at its address.
    pub fn iter(&self) -> impl Iterator<Item = (&ReaderNodeRef, bool)> {
        let (equal, at_address): (Option<&ReaderNodeRef>, Vec<&ReaderNodeRef>) = match self {
            Self::Equal(equal, at_address) => (Some(equal), at_address.iter().collect()),
            Self::AtAddress(at_address) => (None, at_address.iter().collect()),
        };
        let equal = equal.into_iter().map(|node| (node, false));
        equal.chain(at_address.into_iter().map(|node| (node, true)))
    }
}

/// How many workers abandoned to calls that never returned end a peer.
pub const MOST_ABANDONED: u32 = 8;

/// How a peer is, as its [`Ping`] answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Vitals {
    /// How many workers it has abandoned to calls that never returned.
    pub abandoned: u32,
}

/// A batch as it travels. One that breaks a rule of [`Batch::new`] does not
/// decode, so a reader's executor checks none of them again.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
#[serde(try_from = "BatchFields")]
pub struct Batch {
    steps: Vec<Op>,
    /// Core's standing verdicts on the windows its walks may cross.
    verdicts: Vec<Verdict>,
}

/// A [`Batch`] before its rules are checked.
#[derive(Deserialize)]
struct BatchFields {
    steps: Vec<Op>,
    verdicts: Vec<Verdict>,
}

impl TryFrom<BatchFields> for Batch {
    type Error = Malformed;

    fn try_from(fields: BatchFields) -> Result<Self, Malformed> {
        Self::new(fields.steps, fields.verdicts)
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
    /// A walk's answer names a place that its request or an earlier node
    /// does not have.
    Walk,
    /// A node's reference carries no window.
    Windowless,
    /// A subject is in a sealed form its slot's type of reference has no
    /// constructor for.
    Subject,
    /// An event names a generation of the rules that Core does not hold.
    Generation,
}

impl std::fmt::Display for Malformed {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::StepCount => "the number of steps is not one the request may have",
            Self::Bounds => "a step is out of its bounds",
            Self::StepNamed => "a step names an answer it cannot",
            Self::Kind => "an answer is not of its request's kind",
            Self::Properties => "an answer's properties are not its step's",
            Self::Walk => "a walk's answer names a place there is not",
            Self::Windowless => "a node's reference carries no window",
            Self::Subject => "a subject is in a form its step does not take",
            Self::Generation => "an event names a generation of the rules there is not",
        })
    }
}

impl std::error::Error for Malformed {}

impl Batch {
    /// The batch of `steps`, sent `verdicts`.
    ///
    /// # Errors
    ///
    /// When it has no steps or too many, a step is out of its bounds, or one
    /// names a later step or a kind of answer an earlier one does not give.
    pub fn new(steps: Vec<Op>, verdicts: Vec<Verdict>) -> Result<Self, Malformed> {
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
        Ok(Self { steps, verdicts })
    }

    /// The steps.
    #[must_use]
    pub fn steps(&self) -> &[Op] {
        &self.steps
    }

    /// Core's standing verdicts on the windows its walks may cross.
    #[must_use]
    pub fn verdicts(&self) -> &[Verdict] {
        &self.verdicts
    }
}

/// A batch sent to the listener, which takes every step since no step is
/// an outpost's alone.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
#[serde(transparent)]
pub struct ListenerBatch {
    batch: Addressed<Batch>,
}

impl From<Addressed<Batch>> for ListenerBatch {
    fn from(batch: Addressed<Batch>) -> Self {
        Self { batch }
    }
}

impl ListenerBatch {
    /// The batch.
    #[must_use]
    pub fn into_batch(self) -> Batch {
        self.batch.question()
    }

    /// The batch, as it stands.
    #[must_use]
    pub fn as_batch(&self) -> &Batch {
        self.batch.as_question()
    }
}

names_no_ids!(
    SelectionEdge,
    FoundText,
    Located,
    Order,
    PointOf,
    RangeText,
    Redirect,
    StepPlace,
    Vitals,
    Verdict,
    EffectTest,
);
