//! A control held across a wait, the questions asked about one, and the
//! subjects they name.

use std::marker::PhantomData;

use verbatim_model::{FormatSet, TextUnit};
use verbatim_protocol::peer::batch::{Chunk, Point, PointOf, StepPlace, StepRefusal, Subject};
use verbatim_protocol::peer::plan::Prepared;
use verbatim_protocol::peer::step::{
    Caret, Fields, GivesNodes, ReadText, ReadTextWithFormatting, Step,
};
use verbatim_protocol::peer::{
    ActionNodeRef, Answers, Asks, CoreRef, Earlier, FormattedTextNodeRef, Handle, Identity,
    MsaaNodeRef, NoPlace, NodeRef, NodeWindow, NotRead, Plan, ProcessKey, StepFailed, TextNodeRef,
    UiaNode,
};

use super::focus::{FocusNode, MenuItem};
use crate::core::Core;
use crate::features::TextControl;
use crate::machinery::cx::Cx;
use crate::machinery::processes::question_subject::Thing;
use crate::machinery::settings_apps_and_rules::settings::ReportFormats;

/// What of a control, beside its identity, does not change while it is waited for:
/// a [`Control`](super::object::Control) as it was read and the [`ControlRef`]
/// that outlives a wait both have it whole, so that a fact added here is in both.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) struct Lasting {
    /// What only a control of its own interface has.
    special: Special,
    /// The window it is in.
    pub(in crate::machinery) window: NodeWindow,
}

/// What a control of one interface alone has.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
enum Special {
    /// Nothing that is known: any other control, an element in a console window, which is
    /// of the program that owns the window, and an element that an outpost read, which does
    /// not say which process serves it.
    Nothing,
    /// An MSAA menu item of the focus ancestry has what is above it: set as its commit is
    /// made, once the walk has read its ancestors.
    MenuItem(MenuItem),
    /// A UI Automation element that the listener told as the focus has the process that
    /// serves it, which may be another than its window's, as a web page's in a host is.
    Element(ProcessKey),
}

impl Lasting {
    /// Of a control just read in `window`.
    pub(in crate::machinery) const fn read_in(window: NodeWindow) -> Self {
        Self {
            special: Special::Nothing,
            window,
        }
    }

    /// It is the menu item `item`.
    pub(in crate::machinery) fn is_item(&mut self, item: MenuItem) {
        self.special = Special::MenuItem(item);
    }

    /// It is an element of the program `program`, whether or not that one owns its window.
    pub(in crate::machinery) fn is_element_of(&mut self, program: ProcessKey) {
        self.special = Special::Element(program);
    }

    /// The program it is of, NVDA's `processID`: an element's own, and any other's its
    /// window's owner (`NVDAObjects/UIA/__init__.py` 2336, `NVDAObjects/window/__init__.py`
    /// 243). `None` where that was not read.
    // TODO(port): an element that an outpost read is of its window's owner here, until a
    // read of the focus says which process serves it.
    pub(in crate::machinery) const fn program(&self) -> Option<ProcessKey> {
        match &self.special {
            Special::Element(program) => Some(*program),
            Special::Nothing | Special::MenuItem(_) => self.window.program.key(),
        }
    }

    /// What it is of a menu, `None` when it is no MSAA menu item.
    const fn menu_item(&self) -> Option<&MenuItem> {
        match &self.special {
            Special::MenuItem(item) => Some(item),
            Special::Nothing | Special::Element(_) => None,
        }
    }
}

/// A control held across a wait: which it is, what of it lasts, and its
/// node, `N`, or why it has none. It holds nothing else that was read of the
/// control, which whoever holds one reads again. `I` is its identity, or `None` when
/// nothing tells it from another; one that is searched for has it for certain.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ControlRef<N = HeldNode, I = Option<Identity>> {
    identity: I,
    #[serde(flatten)]
    lasting: Box<Lasting>,
    node: N,
}

/// A node that is known, saved as every reference of Core's is.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct HeldNode(#[serde(with = "crate::machinery::saved::held")] NodeRef);

/// The node of a control, or why there is none.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub enum Reached {
    /// Its node.
    Node(HeldNode),
    /// None was found, no reader keeps one, or its reader ended.
    NoNode,
    /// Its program stopped answering before it was found, so it is looked for
    /// again.
    Unanswered,
}

impl From<Option<NodeRef>> for Reached {
    fn from(node: Option<NodeRef>) -> Self {
        node.map_or(Self::NoNode, |node| Self::Node(HeldNode(node)))
    }
}

impl<N> ControlRef<N> {
    pub(in crate::machinery) fn new(identity: Option<Identity>, lasting: Lasting, node: N) -> Self {
        Self {
            identity,
            lasting: Box::new(lasting),
            node,
        }
    }

    /// Its identity, `None` when nothing tells it from another.
    pub(in crate::machinery) const fn identity(&self) -> Option<&Identity> {
        self.identity.as_ref()
    }

    /// What it is of a menu, `None` when it is no MSAA menu item.
    pub(in crate::machinery) const fn menu_item(&self) -> Option<&MenuItem> {
        self.lasting.menu_item()
    }

    /// The same control with `node`.
    fn with<M>(&self, node: M) -> ControlRef<M> {
        ControlRef {
            identity: self.identity.clone(),
            lasting: self.lasting.clone(),
            node,
        }
    }

    /// The same control, found as `node`.
    pub(in crate::machinery) fn found(&self, node: NodeRef) -> ControlRef {
        self.with(HeldNode(node))
    }
}

impl ControlRef<Reached> {
    /// It with its node, `None` when it has none.
    pub(in crate::machinery) fn if_found(&self) -> Option<ControlRef> {
        match &self.node {
            Reached::Node(node) => Some(self.with(node.clone())),
            Reached::NoNode | Reached::Unanswered => None,
        }
    }

    /// It to be searched for, when its node is still looked for and an identity
    /// can show that an element is it.
    pub(in crate::machinery) fn sought(&self) -> Option<ControlRef<(), Identity>> {
        match &self.node {
            Reached::Unanswered => Some(ControlRef {
                identity: self.identity.clone()?,
                lasting: self.lasting.clone(),
                node: (),
            }),
            Reached::Node(_) | Reached::NoNode => None,
        }
    }
}

impl<N, I> ControlRef<N, I> {
    /// Its window.
    pub(in crate::machinery) const fn window(&self) -> &NodeWindow {
        &self.lasting.window
    }
}

impl ControlRef<(), Identity> {
    /// The identity it is told by.
    pub(in crate::machinery) const fn told_by(&self) -> &Identity {
        &self.identity
    }

    /// The same control, found as `node`.
    pub(in crate::machinery) fn found(&self, node: NodeRef) -> ControlRef {
        ControlRef {
            identity: Some(self.identity.clone()),
            lasting: self.lasting.clone(),
            node: HeldNode(node),
        }
    }
}

impl ControlRef {
    /// Its node.
    pub(in crate::machinery) const fn node(&self) -> &NodeRef {
        &self.node.0
    }

    /// The same, for what may hold a control with no node.
    pub(in crate::machinery) fn maybe_found(&self) -> ControlRef<Reached> {
        self.with(Reached::Node(self.node.clone()))
    }

    /// A question about it.
    #[must_use]
    pub fn plan(&self) -> NodePlan {
        NodePlan::of(self.node().clone())
    }
}

/// Say-all's control: the committed focus without the number of its commit, so
/// that no code judges the focus by it, nor by its identity, which this keeps
/// to itself. It is NVDA's `self.reader.obj` (`speech/sayAll.py` 240 to 249),
/// the object say-all reads until it stops, whatever is focused since.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct KeptNode(ControlRef);

impl FocusNode {
    /// It without its stamp, for say-all to read whatever is focused since.
    #[must_use]
    pub fn keep(self) -> KeptNode {
        KeptNode(self.control().clone())
    }
}

impl KeptNode {
    /// A question about it.
    #[must_use]
    pub fn plan(&self) -> NodePlan {
        self.0.plan()
    }
}

/// A question about one node: a plan whose steps name it through
/// [`NodePlan::about`]. Made only by a control that has one, and for the API matrix
/// by `caret::pass_batch`, and asked with [`Cx::ask_node`](crate::Cx::ask_node).
#[derive(Debug)]
pub struct NodePlan {
    node: NodeRef,
    plan: Plan,
}

impl NodePlan {
    /// A question about `node`, with no step yet.
    pub(in crate::machinery) fn of(node: NodeRef) -> Self {
        Self {
            node,
            plan: Plan::new(),
        }
    }

    /// Adds a step about the node: `step` is given a subject naming
    /// it, a new one for each step. Moving that subject into
    /// another question works against this, and no review allows it.
    pub fn about<S: Step>(&mut self, step: impl FnOnce(Subject<NodeRef>) -> S) -> Handle<S> {
        let subject = Subject::from(&self.node);
        self.plan.add(step(subject))
    }

    /// Adds a step about the node's text, as [`about`](Self::about).
    ///
    /// # Errors
    ///
    /// The refusal a reader answers a text step of a node with no
    /// text a step reads ([`text_subject`]), and no step is added.
    pub fn about_text<S: Step>(
        &mut self,
        step: impl FnOnce(Subject<TextNodeRef>) -> S,
    ) -> Result<Handle<S>, StepFailed> {
        let subject = text_subject(&self.node)?;
        Ok(self.plan.add(step(subject)))
    }

    /// Adds a step acting on the node, as [`about`](Self::about).
    ///
    /// # Errors
    ///
    /// The refusal a reader answers an act on a node with no action
    /// ([`action_subject`]), and no step is added.
    pub fn about_action<S: Step>(
        &mut self,
        step: impl FnOnce(Subject<ActionNodeRef>) -> S,
    ) -> Result<Handle<S>, StepFailed> {
        let subject = action_subject(&self.node)?;
        Ok(self.plan.add(step(subject)))
    }

    /// Adds a step that names something else, such as an earlier
    /// step's answer.
    pub fn add<S: Step>(&mut self, step: S) -> Handle<S> {
        self.plan.add(step)
    }

    /// How a later step names the step of `handle`.
    ///
    /// # Errors
    ///
    /// [`NoPlace`] when `handle` names no step of this plan, which a
    /// job passes up as a defect.
    pub fn place<S>(&self, handle: &Handle<S>) -> Result<StepPlace, NoPlace> {
        self.plan.place(handle)
    }

    /// What the step of `handle` answers, as a later step's subject.
    ///
    /// # Errors
    ///
    /// As `place`.
    pub fn earlier<S: GivesNodes>(&self, handle: &Handle<S>) -> Result<Earlier<S::Node>, NoPlace> {
        self.plan.earlier(handle)
    }

    /// A point of what the step of `handle` answers.
    ///
    /// # Errors
    ///
    /// As `place`.
    pub fn point<S>(&self, handle: &Handle<S>, of: PointOf) -> Result<Point, NoPlace> {
        self.plan.point(handle, of)
    }

    /// Adds the read of the caret and the selection of its text.
    ///
    /// # Errors
    ///
    /// As [`about_text`](Self::about_text).
    pub(crate) fn caret(&mut self) -> Result<Handle<Caret>, StepFailed> {
        self.about_text(|subject| Caret {
            subject,
            char_offset: false,
        })
    }

    /// Adds the read of the one `unit` of its text at `at`, to compare.
    ///
    /// # Errors
    ///
    /// As [`about_text`](Self::about_text).
    pub(crate) fn unit(
        &mut self,
        at: Point,
        unit: TextUnit,
    ) -> Result<Handle<ReadText>, StepFailed> {
        self.about_text(|subject| ReadText {
            subject,
            at,
            unit,
            movement: None,
            count: 1,
            whole: false,
            trim: false,
            char_offset: false,
        })
    }

    /// Adds the read of one `unit` of the node's text at `at` that is to be
    /// spoken, with the `formats` the settings report. A text that is only
    /// compared is read by `ReadText`.
    ///
    /// # Errors
    ///
    /// As [`about_text`](Self::about_text).
    pub(crate) fn spoken_text(
        &mut self,
        at: Point,
        unit: TextUnit,
        formats: FormatSet,
    ) -> Result<SpokenText, StepFailed> {
        if let NodeRef::Uia(element) = &self.node {
            let subject = Subject::<FormattedTextNodeRef>::from(element);
            return Ok(SpokenText::Formatted(self.plan.add(
                ReadTextWithFormatting {
                    subject,
                    at,
                    unit,
                    count: 1,
                    formats,
                    char_offset: false,
                    set: PhantomData,
                },
            )));
        }
        self.unit(at, unit).map(SpokenText::Plain)
    }

    /// What it is about, and the request.
    pub(in crate::machinery) fn prepare(self) -> (Thing, Prepared<Answers>) {
        (Thing::from(&self.node), self.plan.prepare())
    }
}

/// The subject of a text step about `node`: a UI Automation element, or a
/// plain MSAA object, whose text the reader reads when it is an edit
/// control's client object, as NVDA's `Edit` gives `EditTextInfo`
/// (`NVDAObjects/window/edit.py` 1037 to 1045), and refuses as no text
/// otherwise. An `IAccessible2` object is refused as no text, as no text
/// step reads one until the `IAccessible2` text item, and a plain window,
/// which has no object, as a reader refuses any step that needs one.
///
/// # Errors
///
/// That refusal.
pub(crate) fn text_subject(node: &NodeRef) -> Result<Subject<TextNodeRef>, StepFailed> {
    match node {
        NodeRef::Uia(node) => Ok(Subject::<TextNodeRef>::from(node)),
        NodeRef::Msaa(MsaaNodeRef::Plain(node)) => Ok(Subject::<TextNodeRef>::from(node)),
        // TODO(port): `IAccessible2`'s text, the `IAccessible2` text item.
        NodeRef::Msaa(MsaaNodeRef::Ia2(_)) => Err(StepFailed::Refused(StepRefusal::NoText)),
        NodeRef::Window(_) => Err(StepFailed::Refused(StepRefusal::Unsupported)),
    }
}

/// The subject of an act on `node`: a UI Automation element or an MSAA
/// object. A plain window, which has no object, is refused as a reader
/// refuses an act on one.
///
/// # Errors
///
/// That refusal.
pub(crate) fn action_subject(node: &NodeRef) -> Result<Subject<ActionNodeRef>, StepFailed> {
    match node {
        NodeRef::Uia(node) => Ok(Subject::<CoreRef<UiaNode>>::from(node).into()),
        NodeRef::Msaa(node) => Ok(Subject::<MsaaNodeRef>::from(node).into()),
        NodeRef::Window(_) => Err(StepFailed::Refused(StepRefusal::Unsupported)),
    }
}

/// A unit of a node's text that is to be spoken, asked by
/// [`NodePlan::spoken_text`].
#[derive(Debug)]
pub(crate) enum SpokenText {
    /// Of UI Automation: its controls and formatting are read with it.
    Formatted(Handle<ReadTextWithFormatting<TextControl>>),
    /// Of a classic edit control, whose messages tell of neither.
    Plain(Handle<ReadText>),
}

impl SpokenText {
    /// The unit, with the controls it is in and its formatting: one run in no
    /// control, of formatting not given, for a classic edit control.
    ///
    /// # Errors
    ///
    /// Why it has none.
    pub(crate) fn of(self, got: &mut Answers) -> Result<Chunk<Fields<TextControl>>, StepFailed> {
        Ok(match self {
            Self::Formatted(read) => got.get(read)?.chunks.into_last(),
            Self::Plain(read) => got.get(read)?.chunks.into_last().unformatted(),
        })
    }
}

impl Cx {
    /// Reads the one `unit` of the text of the node that `plan`, with no step yet, asks
    /// about, at `at`, that is to be spoken, with the formats the settings report.
    pub(crate) async fn one_text(
        &mut self,
        mut plan: NodePlan,
        at: Point,
        unit: TextUnit,
    ) -> Result<Chunk<Fields<TextControl>>, NotRead> {
        let formats = self.read(Core::setting::<ReportFormats>);
        let text = plan.spoken_text(at, unit, formats).map_err(NotRead::Step)?;
        let mut got = self.ask_node(plan).await?;
        text.of(&mut got).map_err(NotRead::Step)
    }
}
