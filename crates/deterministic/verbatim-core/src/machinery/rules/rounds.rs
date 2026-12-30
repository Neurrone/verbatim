//! The rules on a focus, a foreground or a menu start that wait for its object, and
//! those on a focus about to be committed or on a change, that wait for its turn: judged by what the event brought and
//! what the control's one read told, and by a request of their own for the rest, made
//! only while a rule is still possible.
//!
//! The request is the job's own, and holds the job as its other reads do: it ends
//! with its answer, or with none as its outpost ends or its time is up. The rules
//! still open then do nothing, and nothing more is asked for them, so a focus that
//! Core takes is not refused for a slow answer, and a change is said. A focus that overtakes the job
//! meanwhile ends nothing here: who asked looks again once this has answered.

use std::collections::{BTreeMap, VecDeque};

use verbatim_model::class;
use verbatim_model::objects::{CHILDID_SELF, EventIds, objid};
use verbatim_model::property::PropertyValue;
use verbatim_model::property::props;
use verbatim_model::window::RawWindow;
use verbatim_model::{ProgramVersion, Role, StateSet};
use verbatim_protocol::peer::batch::Subject;
use verbatim_protocol::peer::set::PropertyReads;
use verbatim_protocol::peer::step::{Found, Read};
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{
    AppFailure, Cached, Failure, Identity, IdentityKey, MsaaNodeRef, NodeApi, NodeRef, NodeWindow,
    NotRead, ProcessKey, ProcessRun, ProgramOf, StepFailed, Unanswered, property_set,
};
use verbatim_rule_matcher::{
    Answer, Ask, Class, ControlNumber, Happened, HeldFacts, Judge, KnownWindow, Many, NamedChild,
    Outcome, Question, Questions, Table, Told,
};
use verbatim_rule_types::{
    ControlFlag, ControlType, EarlyRefusal, FocusFlag, FocusKind, ForPrograms, ModuleName,
    MsaaKind, Origin, Pattern, ProgramName, RuleId, Text, UiaPlainKind, window_facts,
};

use super::Generation;
use super::request::{Answered, Asked, Learned, Told as Learnt, is_focused, property};
use super::source::{AtArrival, Does, OnObject, done_on, further, of_window};
use crate::features::CandidateRead;
use crate::machinery::applications::Version;
use crate::machinery::cx::Cx;
use crate::machinery::failure::OrEmpty as _;
use crate::machinery::gate::{NearWindow, RuleOn};
use crate::machinery::object::Control;
use crate::machinery::queue::last_focus::ReadObject;
use crate::machinery::reducer::{ByRule, Decision, Defect, PlanFault, Ruled};
use crate::machinery::thing::Thing;
use crate::machinery::what::Silence;
use crate::objects::behaviours::UiaFacts;

mod changes;
mod controls;
mod gaining;
mod kind;

use crate::machinery::failure::GaveUp;
pub(in crate::machinery) use changes::{OfChange, refused_change};
pub(crate) use controls::{Corrections, MadeOf, RuledControl};
pub(in crate::machinery) use controls::{OnWalk, ToRule, Walked, gained, ruled};
pub(in crate::machinery) use gaining::{in_force, lets_repeat, redirected};

/// What a rule on a focus is judged of, beside its object: an MSAA focus, foreground or
/// menu start, or a UI Automation focus.
#[derive(Clone, Debug)]
pub(in crate::machinery) struct Tried<'a> {
    /// What the rules know of the event, or would have known of the focus Core
    /// read for itself.
    happened: Happened,
    /// The facts of its window, asked of the object where they are not here.
    window: Option<&'a WindowFacts>,
    /// The program its window is of.
    program: Option<&'a ProgramName>,
}

impl<'a> Tried<'a> {
    /// MSAA's event of `kind`, or a focus that Core read as one, on the object of `ids`
    /// if it has any.
    pub(in crate::machinery) fn msaa(
        kind: FocusKind,
        ids: Option<EventIds>,
        window: Option<&'a WindowFacts>,
        program: Option<&'a ProgramName>,
    ) -> Self {
        Self {
            happened: msaa_found(msaa_kind(kind), ids),
            window,
            program,
        }
    }

    /// A UI Automation focus.
    pub(in crate::machinery) const fn uia(
        window: Option<&'a WindowFacts>,
        program: Option<&'a ProgramName>,
    ) -> Self {
        Self {
            happened: Happened::Uia(UiaPlainKind::Focus),
            window,
            program,
        }
    }
}

/// The same among every kind of MSAA's events.
const fn msaa_kind(kind: FocusKind) -> MsaaKind {
    match kind {
        FocusKind::Focus => MsaaKind::Focus,
        FocusKind::Foreground => MsaaKind::Foreground,
        FocusKind::MenuStart => MsaaKind::MenuStart,
    }
}

/// MSAA's event `kind` on the object of `ids`, if it has any.
fn msaa_found(kind: MsaaKind, ids: Option<EventIds>) -> Happened {
    ids.map_or(Happened::MsaaUnnamed(kind), |ids| Happened::Msaa {
        kind,
        object_id: ids.object,
        child_id: ids.child,
    })
}

/// Whom the rules' requests ask.
#[derive(Debug)]
enum Asking {
    /// The object, and the others met by their numbers: the committed focus where it is
    /// another control that the same process serves and its node is held, and those
    /// that a way led to.
    Of {
        own: NodeRef,
        others: BTreeMap<ControlNumber, NodeRef>,
    },
    /// No one: the control's node was not found.
    NoNode,
    /// No one any more: a request had no answer.
    Failed,
}

property_set! {
    /// What a window is asked for the version of its program.
    struct VersionRead, VersionReadFields { version: props::ApplicationVersion }
}

/// What became of the questions of one round.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Put {
    Answered,
    /// A request had no answer, now or before.
    NoAnswer,
}

/// What the control was known by before any rule asked.
#[derive(Debug)]
enum Brought<'a> {
    /// What was read of it, a focus's object or a control of the ancestry.
    Read {
        /// The facts of its window, `None` where they are not known.
        facts: Option<&'a WindowFacts>,
        /// The window as the control's own read gave it, `None` where it gave none.
        raw: Option<RawWindow>,
    },
    /// What the event of its change carried, and its window.
    Change {
        window: NearWindow<'a>,
        cached: &'a Cached,
    },
}

/// A rule tried.
enum Trying<'a> {
    /// One that Core judges.
    Core(RuleOn<'a>),
    /// A refusal in the listener's form.
    Listener(ForPrograms<EarlyRefusal>),
}

impl Trying<'_> {
    fn judged(&self, judge: &Judge<'_>, own: ControlNumber, on: &Happened) -> Outcome<()> {
        match self {
            Self::Core(rule) => judge.event(own, &rule.rule.rule, on),
            Self::Listener(each) => judge.early(own, &each.rule.rule, on),
        }
    }
}

/// Which rules are tried together, which all do the same.
#[derive(Clone, Copy, Debug)]
enum Wanted {
    /// Those that refuse and waited for the object.
    ObjectRefusal,
    /// Those that refuse a change and waited for its turn.
    TurnRefusal,
    /// Every one that refuses, the listener's and those judged as an event arrives
    /// among them.
    AnyRefusal,
    /// Those that waited for the object and trust the focus.
    Trust,
    /// Those that let the focus repeat the last one: of an MSAA object they waited for it,
    /// and of an element, which a rule gave the focus to, none waits.
    Repeat,
    /// Those that waited for the object and put the content of a window inside in its
    /// place.
    InnerWindow,
    /// Those that leave out this much of a focus's own announcement.
    Silence(Silence),
}

impl Wanted {
    /// Whether one of Core's that does `does` is among them.
    const fn takes(self, does: Does) -> bool {
        match does {
            Does::AtArrival(AtArrival::Refuses) => matches!(self, Self::AnyRefusal),
            // The last is asked for the control that it gives the focus to
            // (`Rounds::target`).
            Does::AtArrival(AtArrival::AllowsAnySource) | Does::Redirects => false,
            Does::OnObject(OnObject::Refuses) => {
                matches!(self, Self::ObjectRefusal | Self::AnyRefusal)
            }
            Does::OnObject(OnObject::TrustsFocus) => matches!(self, Self::Trust),
            Does::AtArrival(AtArrival::AllowsRepeat) | Does::OnObject(OnObject::AllowsRepeat) => {
                matches!(self, Self::Repeat)
            }
            Does::OnObject(OnObject::UsesInnerWindow) => matches!(self, Self::InnerWindow),
            Does::RefusesAtTurn => matches!(self, Self::TurnRefusal | Self::AnyRefusal),
            Does::Silences(Silence::Everywhere) => {
                matches!(self, Self::Silence(Silence::Everywhere))
            }
            Does::Silences(Silence::InSpeech) => {
                matches!(self, Self::Silence(Silence::InSpeech))
            }
        }
    }
}

/// The rules on one focus, foreground or menu start, once its object is read.
#[derive(Debug)]
pub(in crate::machinery) struct FocusRounds<'a, N = NodeRef> {
    rounds: Rounds<'a>,
    tried: Tried<'a>,
    object: &'a Found<CandidateRead, N>,
}

/// The same of an object that no rule refused, which alone is tested further: a refusal
/// comes before the repeat, as the event it refuses never happened. Made only by
/// [`FocusRounds::refused`].
#[derive(Debug)]
pub(in crate::machinery) struct Unrefused<'a, N = NodeRef>(FocusRounds<'a, N>);

/// The rules on one control, of its focus or its change. What one asked serves the
/// others, whatever they do.
#[derive(Debug)]
struct Rounds<'a> {
    by: &'a Generation,
    happened: Happened,
    /// The program the control's window is of.
    program: Option<ProgramName>,
    brought: Brought<'a>,
    table: Table<Option<Identity>, IdentityKey>,
    own: ControlNumber,
    asking: Asking,
    /// Whether an ancestor of the object is focused, `None` until a rule's walk up has
    /// read the states.
    is_below_focused: Option<bool>,
}

/// The committed focus, as the rules of another may name it.
struct Held {
    identity: Option<Identity>,
    node: Option<NodeRef>,
}

impl<'a, N: Clone + Into<NodeRef>> FocusRounds<'a, N> {
    /// The rules of `by` on `tried`, whose object is `object`, with no request made.
    pub(in crate::machinery) fn of(
        cx: &Cx,
        by: &'a Generation,
        tried: Tried<'a>,
        object: &'a Found<CandidateRead, N>,
    ) -> Self {
        let node: NodeRef = object.node.clone().into();
        let api = NodeApi::of_held(&node);
        let read = &object.read;
        let brought = Brought::Read {
            facts: tried.window,
            raw: read.raw_window().or_empty().cloned(),
        };
        let about = (object.identity.clone(), &object.window, Some(node));
        let judged = (tried.happened.clone(), tried.program, brought);
        let mut rounds = Rounds::on(cx, by, judged, about);
        rounds.tell_kind(
            read.role().or_empty().copied(),
            read.states().or_empty().copied(),
        );
        if api == NodeApi::Uia {
            rounds.tell(element_texts([
                (Text::UiaClassName, read.class_name()),
                (Text::AutomationId, read.automation_id()),
                (Text::Framework, read.framework_id()),
            ]));
            rounds.tell([supports_text(read.text_pattern().or_empty().copied())]);
        }
        Self {
            rounds,
            tried,
            object,
        }
    }

    /// The object.
    pub(in crate::machinery) const fn object(&self) -> &'a Found<CandidateRead, N> {
        self.object
    }

    /// The rules on the same object and event, were its window the one of `facts`.
    pub(in crate::machinery) fn in_window<'b>(
        &self,
        cx: &Cx,
        facts: &'b WindowFacts,
    ) -> FocusRounds<'b, N>
    where
        'a: 'b,
    {
        let tried = Tried {
            window: Some(facts),
            ..self.tried.clone()
        };
        FocusRounds::of(cx, self.rounds.by, tried, self.object)
    }

    /// The object where no rule that waited for it refuses it, else the one that does.
    pub(in crate::machinery) async fn refused(
        mut self,
        cx: &mut Cx,
    ) -> Result<Result<Unrefused<'a, N>, ByRule>, Left> {
        Ok(
            match self.rounds.matching(cx, Wanted::ObjectRefusal).await? {
                Some(by) => Err(by),
                None => Ok(Unrefused(self)),
            },
        )
    }

    /// Any rule that refuses such a focus, the listener's and those judged as an event
    /// arrives among them.
    pub(in crate::machinery) async fn refused_at_all(
        mut self,
        cx: &mut Cx,
    ) -> Result<Option<ByRule>, Left> {
        self.rounds.matching(cx, Wanted::AnyRefusal).await
    }

    /// The rule that puts the content of a window inside in the object's place.
    pub(in crate::machinery) async fn uses_inner_window(
        &mut self,
        cx: &mut Cx,
    ) -> Result<Option<ByRule>, Left> {
        self.rounds.matching(cx, Wanted::InnerWindow).await
    }
}

impl<'a, N> Unrefused<'a, N> {
    /// The object.
    pub(in crate::machinery) const fn object(&self) -> &'a Found<CandidateRead, N> {
        self.0.object
    }

    /// The object as it is queued, by the rules that let it in.
    pub(in crate::machinery) fn queued(&self) -> ReadObject<N>
    where
        N: Clone + Into<NodeRef>,
    {
        ReadObject::of(self.0.object, self.0.rounds.by)
    }

    /// Whether an ancestor of the object is focused, where a rule's walk up told, so
    /// that the focused-state test walks no second time.
    pub(in crate::machinery) const fn is_below_focused(&self) -> Option<bool> {
        self.0.rounds.is_below_focused
    }

    /// Whether a rule takes the focus with no test of its focused state, with the line
    /// that says so.
    pub(in crate::machinery) async fn trusted(&mut self, cx: &mut Cx) -> Result<bool, Left> {
        self.lets(cx, Wanted::Trust, Ruled::Trusted).await
    }

    /// Whether a rule lets the focus repeat the last one, with the line that says so.
    pub(in crate::machinery) async fn lets_repeat(&mut self, cx: &mut Cx) -> Result<bool, Left> {
        self.lets(cx, Wanted::Repeat, Ruled::Repeats).await
    }

    /// Whether one of the rules `wanted` matches, with the line that it did `did`.
    async fn lets(&mut self, cx: &mut Cx, wanted: Wanted, did: Ruled) -> Result<bool, Left> {
        let Some(by) = self.0.rounds.matching(cx, wanted).await? else {
            return Ok(false);
        };
        cx.note(Decision::ByRule(by, did));
        Ok(true)
    }
}

/// What the read of `control`, an element of the facts `facts`, gave that no event of it
/// changes, each as a rule's own request would tell it, so that none asks it again.
fn element_told(facts: &UiaFacts, control: &Control) -> Vec<Told> {
    let texts = [
        (Text::UiaClassName, facts.class_name()),
        (Text::AutomationId, facts.automation_id()),
        (Text::Framework, facts.framework()),
    ];
    let texts = texts.map(|(text, read)| (text, read.as_ref().map(Option::as_ref)));
    let mut told: Vec<_> = element_texts(texts).into();
    told.push(supports_text(facts.text_pattern()));
    let has_window = facts.has_window().map(Answer::Is);
    told.extend(has_window.map(|is| Told::Flag(ControlFlag::IsWindowContent, is)));
    told.push(control_type(control.read.control_type().or_empty()));
    told
}

/// The control type of this number, unreadable for one of none.
fn control_type(number: Option<&i32>) -> Told {
    let is = number.and_then(|number| ControlType::numbered(*number));
    Told::ControlType(is.map_or(Answer::Unreadable, Answer::Is))
}

/// This role and these states as a rule's own request would tell them, a failed read of
/// either as none.
fn kind_told(role: Option<Role>, states: Option<StateSet>) -> [Told; 2] {
    [
        Told::Role(Answer::Is(role.unwrap_or(Role::Unknown))),
        Told::States(Answer::Is(states.unwrap_or_default())),
    ]
}

/// These texts of an element: one whose read failed is empty.
fn element_texts<const N: usize, E>(texts: [(Text, Result<Option<&String>, E>); N]) -> [Told; N] {
    texts.map(|(text, read)| {
        let is = read.map_or_else(|_| Some(String::new()), Option::<&_>::cloned);
        Told::Text(text, Answer::Is(is))
    })
}

/// Whether an element has a text pattern, which one whose read failed has not.
fn supports_text(read: Option<bool>) -> Told {
    Told::Supports(Pattern::Text, Answer::Is(read.unwrap_or(false)))
}

/// The user left the program that a question of the rules was put to: the job ends, and
/// nothing more is judged, committed or said for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::machinery) struct Left;

impl From<Left> for Unanswered {
    fn from(_left: Left) -> Self {
        Self::Left
    }
}

impl From<Left> for GaveUp {
    fn from(left: Left) -> Self {
        Unanswered::from(left).into()
    }
}

impl<'a> Rounds<'a> {
    /// The rules on a control of this identity, window and node, of which nothing is
    /// told yet but whether it is the committed focus.
    fn on(
        cx: &Cx,
        by: &'a Generation,
        (happened, program, brought): (Happened, Option<&ProgramName>, Brought<'a>),
        (identity, own_window, own_node): (Option<Identity>, &NodeWindow, Option<NodeRef>),
    ) -> Self {
        let (is_focus, in_its_window, held) = cx.with(false, |shared| {
            let focus = &shared.core.focus;
            let Some(focused) = focus.focused() else {
                return (false, false, None);
            };
            let window = &focused.lasting.window;
            let process = window.process.key();
            // One request reaches both only then.
            let is_near = process.is_some() && process == own_window.process.key();
            let held = is_near.then(|| Held {
                identity: focused.identity.clone(),
                node: focus.node().map(|node| node.control().node().clone()),
            });
            let in_its_window = window.handle == own_window.handle;
            (focus.is_focus(identity.as_ref()), in_its_window, held)
        });
        let node = held.as_ref().and_then(|held| held.node.clone());
        let mut table = Table::new(
            by.build(),
            |one: &Option<Identity>| one.as_ref().map_or_else(Vec::new, |one| one.keys().into()),
            |one: &Option<Identity>, other| Identity::same(one.as_ref(), other.as_ref()),
            held.map(|held| held.identity),
        );
        let focus = table.focus();
        let own = table.control(identity);
        for told in [
            Told::Focus(FocusFlag::IsCurrentFocus, Answer::Is(is_focus)),
            Told::Focus(FocusFlag::InCurrentFocusWindow, Answer::Is(in_its_window)),
        ] {
            table.tell(own, told);
        }
        let focus = focus.filter(|focus| *focus != own).zip(node);
        let mut rounds = Self {
            by,
            happened,
            program: program.cloned(),
            brought,
            table,
            own,
            asking: own_node.clone().map_or(Asking::NoNode, |own| Asking::Of {
                own,
                others: BTreeMap::new(),
            }),
            is_below_focused: None,
        };
        if let Some(node) = own_node {
            rounds.meet(own, node);
        }
        if let Some((focus, node)) = focus {
            rounds.meet(focus, node);
        }
        rounds
    }

    /// Keeps the role and the states that the control's own read gave.
    fn tell_kind(&mut self, role: Option<Role>, states: Option<StateSet>) {
        self.tell(kind_told(role, states));
    }

    /// Keeps what is known of the control with no request.
    fn tell(&mut self, all: impl IntoIterator<Item = Told>) {
        for told in all {
            self.table.tell(self.own, told);
        }
    }

    /// The rules that `wanted` names, on what happened and the program's.
    fn tried(&self, wanted: Wanted) -> Vec<Trying<'a>> {
        let program = self.program.as_ref();
        let of_listener = match wanted {
            Wanted::AnyRefusal => self.by.each(|module| &module.refusals),
            Wanted::ObjectRefusal
            | Wanted::TurnRefusal
            | Wanted::Trust
            | Wanted::Repeat
            | Wanted::InnerWindow
            | Wanted::Silence(_) => Vec::new(),
        };
        let of_listener = of_listener.into_iter();
        let of_listener = of_listener.filter(|each| each.programs.include(program));
        let of_core = self.by.event_rules(program).filter(|on| {
            done_on(&on.rule.rule, &self.happened).is_some_and(|does| wanted.takes(does))
        });
        let of_listener = of_listener.map(Trying::Listener);
        of_listener.chain(of_core.map(Trying::Core)).collect()
    }

    /// The first of the rules that `wanted` names that matches.
    async fn matching(&mut self, cx: &mut Cx, wanted: Wanted) -> Result<Option<ByRule>, Left> {
        let rules = self.tried(wanted);
        let judged = |judge: &Judge<'_>, own, happened: &Happened, rule: &Trying<'a>| {
            rule.judged(judge, own, happened)
        };
        let Some((rule, ())) = self.first(cx, &rules, judged).await? else {
            return Ok(None);
        };
        Ok(Some(match rule {
            Trying::Core(on) => self.by_rule(on.module, &on.rule.id),
            Trying::Listener(each) => self.by_rule(&each.rule.module, &each.rule.id),
        }))
    }

    /// The first of `rules` that applies as `judged` says of the control and what
    /// happened to it, with what that answers.
    /// Each turn answers all that the rules still possible asked, so it ends.
    async fn first<'r, R, T>(
        &mut self,
        cx: &mut Cx,
        rules: &'r [R],
        judged: impl Fn(&Judge<'_>, ControlNumber, &Happened, &R) -> Outcome<T>,
    ) -> Result<Option<(&'r R, T)>, Left> {
        loop {
            // Every module that loads yet is built in.
            let judge = Judge::new(&self.table, Origin::BuiltIn);
            let mut open: Option<Questions> = None;
            let mut add = |asked: Questions| {
                open = Some(match open.take() {
                    Some(open) => open.and(asked),
                    None => asked,
                });
            };
            for rule in rules {
                match judged(&judge, self.own, &self.happened, rule) {
                    Outcome::Matched(with) => return Ok(Some((rule, with))),
                    Outcome::Not | Outcome::Unjudged(_) => {}
                    Outcome::Open(asked) => add(asked),
                }
            }
            let Some(asked) = open else {
                return Ok(None);
            };
            if self.answer(cx, asked).await? == Put::NoAnswer {
                return Ok(None);
            }
        }
    }

    /// Answers `asked` by what is known of the window, and only where that is nothing by
    /// a request.
    async fn answer(&mut self, cx: &mut Cx, asked: Questions) -> Result<Put, Left> {
        if self.tell_window(&asked) {
            return Ok(Put::Answered);
        }
        Self::ask_all(cx, vec![(&mut *self, asked)]).await?;
        Ok(match self.asking {
            Asking::Of { .. } => Put::Answered,
            Asking::NoNode | Asking::Failed => Put::NoAnswer,
        })
    }

    /// Answers what is asked of the object's window from its facts, or from what
    /// its one read gave of it, and says whether that was anything.
    fn tell_window(&mut self, asked: &Questions) -> bool {
        let mut is_told = false;
        for question in asked.iter() {
            let Question::Fact(of, ask) = question else {
                continue;
            };
            if of == self.own
                && let Some(told) = self.brought(ask)
            {
                self.table.tell(of, told);
                is_told = true;
            }
        }
        is_told
    }

    /// What the event or the one read brought of the object answers `ask`, if it does.
    fn brought(&self, ask: Ask) -> Option<Told> {
        let (window, cached, raw) = match &self.brought {
            Brought::Read { facts, raw } => {
                let window = facts.map_or(NearWindow::NotFound, NearWindow::Of);
                (window, None, raw.as_ref())
            }
            Brought::Change { window, cached } => (*window, Some(*cached), None),
        };
        let window = (window, self.program.as_ref());
        let told = self.by.brought(window, cached, &self.happened, ask);
        told.or_else(|| self.of_raw(raw?, ask))
    }

    /// The rule `rule` of `module`, which decided about the object.
    fn by_rule(&mut self, module: &ModuleName, rule: &RuleId) -> ByRule {
        for ask in HeldFacts::ASKS {
            if let Some(told) = self.brought(ask) {
                self.table.tell(self.own, told);
            }
        }
        ByRule::new(module, rule, self.table.held(self.own))
    }

    /// Asks what is open of the rules on each of these controls, and keeps what the
    /// controls met told: nothing of one that did not answer. All that one outpost is to
    /// answer goes to it together, in one request while that has the room.
    async fn ask_all(cx: &mut Cx, mut open: Vec<(&mut Self, Questions)>) -> Result<(), Left> {
        Self::tell_versions(cx, &mut open).await?;
        let mut by_outpost: Vec<(NodeRef, Vec<(usize, Asked)>)> = Vec::new();
        for (place, (rounds, asked)) in open.iter_mut().enumerate() {
            let Asking::Of { own, .. } = &rounds.asking else {
                continue;
            };
            let about = own.clone();
            let (asked, known) = Asked::all(rounds.own, asked, |of| rounds.node(of));
            for known in known {
                rounds.learn(known);
            }
            let asked = asked.into_iter().map(|asked| (place, asked));
            let mut outposts = by_outpost.iter_mut();
            match outposts.find(|(one, _)| one.object().of() == about.object().of()) {
                Some((_, all)) => all.extend(asked),
                None => by_outpost.push((about, asked.collect())),
            }
        }
        for (about, asked) in by_outpost {
            let requests = match Asked::requests(asked) {
                Ok(requests) => requests,
                Err(no_place) => {
                    let fault = PlanFault::no_place(no_place);
                    cx.note(Decision::Defect(Defect::Plan(fault)));
                    let rounds = open.iter_mut().map(|(rounds, _)| &mut **rounds);
                    Self::unanswered(cx, Unanswered::Malformed, &about, rounds)?;
                    continue;
                }
            };
            let mut requests = VecDeque::from(requests);
            while let Some(request) = requests.pop_front() {
                match cx.ask_prepared(Thing::from(&about), request).await {
                    Ok(all) => {
                        for (place, answered) in all {
                            match answered {
                                Answered::Whole(learned) => {
                                    if let Some((rounds, _)) = open.get_mut(place) {
                                        rounds.learn(learned);
                                    }
                                }
                                Answered::Paused(rest) => requests.push_back(rest.request(place)),
                            }
                        }
                    }
                    Err(why) => {
                        let rounds = open.iter_mut().map(|(rounds, _)| &mut **rounds);
                        Self::unanswered(cx, why, &about, rounds)?;
                        break;
                    }
                }
            }
        }
        for (rounds, asked) in open {
            if matches!(rounds.asking, Asking::Of { .. }) {
                // What no control told is unreadable.
                rounds.table.round(asked, |_, _| {});
            }
        }
        Ok(())
    }

    /// The node of the control `of`, where there is one to ask.
    fn node(&self, of: ControlNumber) -> Option<&NodeRef> {
        match &self.asking {
            Asking::Of { own, others } if of != self.own => others.get(&of),
            Asking::Of { own, .. } => Some(own),
            Asking::NoNode | Asking::Failed => None,
        }
    }

    /// Answers what is asked of the versions of these controls' programs, each the one its
    /// window is of: from Core's record of the program, else by one request for each, and
    /// not one for each control. A rule asks for a version last, so one that needs it has
    /// nothing else left to ask in the same round. One that could not be read stays
    /// unreadable for these rules alone.
    async fn tell_versions(cx: &mut Cx, open: &mut [(&mut Self, Questions)]) -> Result<(), Left> {
        let mut programs: BTreeMap<ProcessRun, (NodeRef, Vec<_>)> = BTreeMap::new();
        for (place, (rounds, asked)) in open.iter().enumerate() {
            for question in asked.iter() {
                if let Question::Fact(of, Ask::ApplicationVersion) = question
                    && let Some(node) = rounds.node(of)
                    && let Some(window) = node.object().window()
                    && let ProgramOf::Owner(program) = &window.program
                    && let ProcessKey::Run(run) = program.key
                {
                    let of_program = programs.entry(run);
                    let (_, controls) = of_program.or_insert_with(|| (node.clone(), Vec::new()));
                    controls.push((place, of));
                }
            }
        }
        for (run, (about, controls)) in programs {
            let known = cx.with(false, |shared| shared.core.applications.version(run));
            let version = match known {
                Version::Is(known) => known,
                Version::NotKnown => match version_of(cx, &about).await {
                    Ok(read) => {
                        cx.with(true, |shared| {
                            let records = &mut shared.core.applications;
                            records.version_read(run, read.clone());
                        });
                        read
                    }
                    Err(NotRead::Step(_)) => continue,
                    Err(NotRead::Unanswered(why)) => {
                        let rounds = open.iter_mut().map(|(rounds, _)| &mut **rounds);
                        Self::unanswered(cx, why, &about, rounds)?;
                        continue;
                    }
                },
            };
            for (place, of) in controls {
                if let Some((rounds, _)) = open.get_mut(place) {
                    let told = Told::ApplicationVersion(Answer::Is(version.clone()));
                    rounds.table.tell(of, told);
                }
            }
        }
        Ok(())
    }

    /// A request to the outpost of `about` had no answer, for `why`: the rules of `all`
    /// ask nothing more of that one, or the job ends as the user left.
    fn unanswered<'r>(
        cx: &Cx,
        why: Unanswered,
        about: &NodeRef,
        all: impl Iterator<Item = &'r mut Self>,
    ) -> Result<(), Left>
    where
        'a: 'r,
    {
        cx.note(Decision::RulesUnjudged(why));
        if why == Unanswered::Left {
            return Err(Left);
        }
        for rounds in all {
            if let Asking::Of { own, .. } = &rounds.asking
                && own.object().of() == about.object().of()
            {
                rounds.asking = Asking::Failed;
            }
        }
        Ok(())
    }

    /// Keeps what one question had for an answer, and the controls it led to.
    fn learn(&mut self, learned: Learned) {
        let Learned { of, asks, told } = learned;
        let met = match told {
            Learnt::Own(met) => vec![(of, met.node, met.reads)],
            Learnt::At(step, None) => {
                self.table.reach(of, step, None);
                return;
            }
            Learnt::At(step, Some(met)) => {
                let there = self.table.reach(of, step, Some(met.identity));
                let there = there.map(|there| (there, met.node, met.reads));
                there.into_iter().collect()
            }
            Learnt::Named(by, None) => {
                self.table.name(of, by, None);
                return;
            }
            Learnt::Named(by, Some((met, parent))) => {
                let child = NamedChild {
                    child: met.identity,
                    parent: parent.map(Some),
                };
                let child = self.table.name(of, by, Some(child));
                let child = child.map(|child| (child, met.node, met.reads));
                child.into_iter().collect()
            }
            Learnt::Listed(many, met, end) => {
                if of == self.own && many == Many::Ancestors && asks.contains(&Ask::States) {
                    let mut above = met.iter().filter_map(|met| is_focused(&met.reads));
                    self.is_below_focused = Some(above.any(|is| is));
                }
                let (identities, rest): (Vec<_>, Vec<_>) = met
                    .into_iter()
                    .map(|met| (met.identity, (met.node, met.reads)))
                    .unzip();
                let numbers = self.table.list(of, many, identities, end).into_iter();
                let met = numbers.zip(rest);
                met.map(|(of, (node, reads))| (of, node, reads)).collect()
            }
        };
        for (of, node, reads) in met {
            let api = NodeApi::of_held(&node);
            self.meet(of, node);
            for ask in &asks {
                if let Some(told) = self.told(*ask, api, &reads) {
                    self.table.tell(of, told);
                }
            }
        }
    }

    /// Holds the node of a control met, to ask it more, and says whether it is its
    /// window's content, which an object that is no element tells by its ids.
    fn meet(&mut self, of: ControlNumber, node: NodeRef) {
        if NodeApi::of_held(&node) != NodeApi::Uia {
            let ids = self.table.identity(of).and_then(Option::as_ref);
            let ids = ids.and_then(Identity::event_ids);
            let is =
                ids.is_some_and(|ids| ids.object == objid::CLIENT && ids.child == CHILDID_SELF);
            let flag = ControlFlag::IsWindowContent;
            self.table.tell(of, Told::Flag(flag, Answer::Is(is)));
        }
        if of != self.own
            && let Asking::Of { others, .. } = &mut self.asking
        {
            others.entry(of).or_insert(node);
        }
    }

    /// What `reads`, of a control of `api` that answered, tell of `ask`. A call that
    /// failed is settled here ("Missing, empty and unreadable" in
    /// `docs/design/extension-rules.md`); `None` is that it is unreadable.
    fn told(&self, ask: Ask, api: NodeApi, reads: &PropertyReads) -> Option<Told> {
        let reading = &reads.answer(property(ask)?.id())?.value;
        let value = reading.as_ref().ok().and_then(Option::as_ref);
        let class = |name: &str| {
            let class = class::Class::of(name);
            let window = KnownWindow::OfClass(&class);
            self.by.class(self.program.as_ref(), window)
        };
        let name = match value {
            Some(PropertyValue::Text(name)) => Some(name),
            _ => None,
        };
        let is_true = value == Some(&PropertyValue::Flag(true));
        Some(match ask {
            Ask::RawWindowClass | Ask::WindowClass | window_facts! { of_window! {} } => {
                let PropertyValue::RawWindow(window) = value? else {
                    return None;
                };
                self.of_raw(window, ask)?
            }
            Ask::ParentWindowClass => {
                let parent = match reading.as_ref().ok()? {
                    Some(_) => Some(class(name?)?),
                    None => None,
                };
                Told::ParentWindowClass(Answer::Is(parent))
            }
            Ask::TopLevelWindowClass => Told::TopLevelWindowClass(Answer::Is(class(name?)?)),
            Ask::Text(text) => {
                let failed = reading.is_err() && api == NodeApi::Uia;
                let is = failed.then(String::new).or_else(|| name.cloned());
                Told::Text(text, Answer::Is(is))
            }
            Ask::Role => Told::Role(Answer::Is(match value {
                Some(PropertyValue::Role(role)) => *role,
                _ => Role::Unknown,
            })),
            Ask::States => Told::States(Answer::Is(match value {
                Some(PropertyValue::States(states)) => *states,
                _ => StateSet::default(),
            })),
            Ask::ControlType => {
                let PropertyValue::Integer(number) = value? else {
                    return None;
                };
                Told::ControlType(Answer::Is(ControlType::numbered(*number)?))
            }
            Ask::Supports(pattern) => Told::Supports(pattern, Answer::Is(is_true)),
            // An element with a window of its own.
            Ask::Flag(flag @ ControlFlag::IsWindowContent) => {
                Told::Flag(flag, Answer::Is(value.is_some()))
            }
            Ask::Focus(flag) => Told::Focus(flag, Answer::Is(is_true)),
            // Only an MSAA object can have them.
            Ask::Attributes if matches!(api, NodeApi::Uia | NodeApi::Window) => return None,
            Ask::Attributes => Told::Attributes(Answer::Is(match value {
                Some(PropertyValue::Attributes(attributes)) => attributes.0.clone(),
                _ => BTreeMap::new(),
            })),
            Ask::UnwrappedWindowClass | Ask::ApplicationVersion | Ask::Presentation => return None,
        })
    }

    /// What the read of a window tells of `ask`, `None` for what is not of the window
    /// itself.
    fn of_raw(&self, window: &RawWindow, ask: Ask) -> Option<Told> {
        let class = || -> Option<Class> {
            let window = KnownWindow::Read(window);
            self.by.class(self.program.as_ref(), window)
        };
        if ask == Ask::RawWindowClass {
            return Some(Told::RawWindowClass(Answer::Is(class()?.raw)));
        }
        if ask == Ask::WindowClass {
            return Some(Told::WindowClass(Answer::Is(class()?.seen)));
        }
        further(window, ask)
    }
}

/// The version of the program that the window of `about` is of, `None` for one that gives
/// none, asked of the window as its provider is.
async fn version_of(cx: &mut Cx, about: &NodeRef) -> Result<Option<ProgramVersion>, NotRead> {
    let unread = NotRead::Step(StepFailed::Failed(Failure::Call(AppFailure::Unreadable)));
    let window = about.object().window().ok_or(unread)?;
    let subject = Subject::<MsaaNodeRef>::window(window.handle);
    let read = cx.ask(about, Read::<VersionRead>::of(subject)).await?;
    match read.version() {
        Ok(None) => Ok(None),
        // The reader writes what it read as a version, so any other text is malformed.
        Ok(Some(text)) => match ProgramVersion::written(text) {
            Some(version) => Ok(Some(version)),
            None => Err(NotRead::Unanswered(Unanswered::Malformed)),
        },
        Err(why) => Err(NotRead::Step(StepFailed::Failed(Failure::Call(why)))),
    }
}
