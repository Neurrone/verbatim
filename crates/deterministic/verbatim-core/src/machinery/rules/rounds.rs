//! The rules on a focus, a foreground or a menu start that wait for its object, and
//! those on a change, or on a focus about to be committed, that wait for its turn: judged by what the event brought and
//! what the control's one read told, and by a request of their own for the rest, made
//! only while a rule is still possible.
//!
//! The request is the job's own, and holds the job as its other reads do: it ends
//! with its answer, or with none as its outpost ends or its time is up. The rules
//! still open then do nothing, and nothing more is asked for them, so a focus that
//! Core takes is not refused for a slow answer, and a change is said. A focus that overtakes the job
//! meanwhile ends nothing here: who asked looks again once this has answered.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use verbatim_model::class;
use verbatim_model::objects::{CHILDID_SELF, EventIds, objid};
use verbatim_model::property::PropertyValue;
use verbatim_model::window::RawWindow;
use verbatim_model::{Role, StateSet};
use verbatim_protocol::peer::set::PropertyReads;
use verbatim_protocol::peer::step::Found;
use verbatim_protocol::peer::tell::{Changed, StateBy};
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{
    Cached, Identity, IdentityKey, NodeApi, NodeRef, NodeWindow, UiaEvent,
};
use verbatim_rule_matcher::{
    Answer, Ask, Class, ControlNumber, Happened, HeldFacts, Judge, KnownWindow, Many, NamedChild,
    Outcome, Question, Questions, Table, Told,
};
use verbatim_rule_types::{
    ControlFlag, ControlType, EarlyRefusal, FocusFlag, FocusKind, ForPrograms, MsaaKind, Origin,
    ProgramName, Property, Text, UiaPlainKind, window_facts,
};

use super::Generation;
use super::request::{Answered, Asked, Learned, Told as Learnt, is_focused, property};
use super::source::{AtArrival, Does, OnObject, done_on, further, is_of_outpost, of_window};
use crate::features::CandidateRead;
use crate::machinery::as_of::AsOf;
use crate::machinery::cx::Cx;
use crate::machinery::event::{Event, Said};
use crate::machinery::failure::OrEmpty as _;
use crate::machinery::focus::{Focus, NewFocus, Place};
use crate::machinery::gate::{NearWindow, RuleOn};
use crate::machinery::named::{ChangedProperty, Named};
use crate::machinery::reducer::{ByRule, Decision};
use crate::machinery::thing::Thing;
use crate::machinery::what::{On, Silence};
use crate::objects::behaviours::UiaFacts;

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

/// A change of a control of the focus ancestry, on which alone a rule waits for the
/// turn.
#[derive(Debug)]
pub(in crate::machinery) struct OfChange<'a> {
    /// The control's entry there.
    at: AsOf<Focus, Place>,
    came: Came<'a>,
}

/// Where a change came from.
#[derive(Clone, Copy, Debug)]
enum Came<'a> {
    /// A reader told it, by whose rules it is judged.
    Told(&'a Event<On>),
    /// Core made it, of this property, and it is judged by the rules in force.
    Made(ChangedProperty),
}

impl<'a> OfChange<'a> {
    /// The change that a reader told as `event`, `None` for one of another control.
    pub(in crate::machinery) fn told(event: &'a Event<On>) -> Option<Self> {
        let at = event.object().ancestry_entry()?;
        let came = Came::Told(event);
        Some(Self { at, came })
    }

    /// A change of `changed` that Core made of `on`: a selection's event, which NVDA
    /// handles as a change of states, or one of a focus found late. `None` for one of
    /// another control.
    pub(in crate::machinery) fn made(on: &On, changed: ChangedProperty) -> Option<Self> {
        let at = on.ancestry_entry()?;
        let came = Came::Made(changed);
        Some(Self { at, came })
    }
}

/// What Core keeps of the control of a change.
struct Kept {
    through: Through,
    identity: Option<Identity>,
    window: NodeWindow,
    raw: Option<RawWindow>,
    role: Option<Role>,
    states: Option<StateSet>,
}

/// The API that such a control is read through.
enum Through {
    Msaa,
    /// UI Automation, with what it alone answered.
    Uia(Element),
    /// NVDA's plain window.
    Window,
}

/// What Core keeps of an element that no event of it changes.
struct Element {
    facts: UiaFacts,
    control_type: Option<ControlType>,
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
    /// No one: a request had no answer, or the control's node was not found.
    Failed,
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
    /// Those that waited for the object and let the focus repeat the last one.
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
            Does::AtArrival(AtArrival::AllowsAnySource | AtArrival::AllowsRepeat) => false,
            Does::OnObject(OnObject::Refuses) => {
                matches!(self, Self::ObjectRefusal | Self::AnyRefusal)
            }
            Does::OnObject(OnObject::TrustsFocus) => matches!(self, Self::Trust),
            Does::OnObject(OnObject::AllowsRepeat) => matches!(self, Self::Repeat),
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
    program: Option<&'a ProgramName>,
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
        let own = rounds.own;
        rounds.tell_kind(
            read.role().or_empty().copied(),
            read.states().or_empty().copied(),
        );
        if api == NodeApi::Uia {
            for (text, read) in [
                (Text::UiaClassName, read.class_name()),
                (Text::AutomationId, read.automation_id()),
            ] {
                let is = read.map_or_else(|_| Some(String::new()), Option::<&_>::cloned);
                rounds.table.tell(own, Told::Text(text, Answer::Is(is)));
            }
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
    ) -> Result<Unrefused<'a, N>, ByRule> {
        match self.rounds.matching(cx, Wanted::ObjectRefusal).await {
            Some(by) => Err(by),
            None => Ok(Unrefused(self)),
        }
    }

    /// Any rule that refuses such a focus, the listener's and those judged as an event
    /// arrives among them.
    pub(in crate::machinery) async fn refused_at_all(mut self, cx: &mut Cx) -> Option<ByRule> {
        self.rounds.matching(cx, Wanted::AnyRefusal).await
    }

    /// The rule that puts the content of a window inside in the object's place.
    pub(in crate::machinery) async fn uses_inner_window(&mut self, cx: &mut Cx) -> Option<ByRule> {
        self.rounds.matching(cx, Wanted::InnerWindow).await
    }
}

impl<'a, N> Unrefused<'a, N> {
    /// The object.
    pub(in crate::machinery) const fn object(&self) -> &'a Found<CandidateRead, N> {
        self.0.object
    }

    /// Whether an ancestor of the object is focused, where a rule's walk up told, so
    /// that the focused-state test walks no second time.
    pub(in crate::machinery) const fn is_below_focused(&self) -> Option<bool> {
        self.0.rounds.is_below_focused
    }

    /// Whether a rule takes the focus with no test of its focused state.
    pub(in crate::machinery) async fn trusted(&mut self, cx: &mut Cx) -> bool {
        self.0.rounds.matching(cx, Wanted::Trust).await.is_some()
    }

    /// Whether a rule lets the focus repeat the last one.
    pub(in crate::machinery) async fn lets_repeat(&mut self, cx: &mut Cx) -> bool {
        self.0.rounds.matching(cx, Wanted::Repeat).await.is_some()
    }
}

/// The rule that refuses this change of a control of the focus ancestry, once Core has
/// made the read that it makes for one. What the event brought answers first, so a rule
/// that this rules out asks nothing; while one is possible, its facts of the control are
/// one request more, and each of its steps to another control is one.
pub(in crate::machinery) async fn refused_change(
    cx: &mut Cx,
    change: OfChange<'_>,
) -> Option<ByRule> {
    let OfChange { at, came } = change;
    let (kept, node) = cx.with(false, |shared| {
        let focus = &shared.core.focus;
        let control = focus.entry(&at)?.control();
        let kept = Kept {
            identity: control.identity.clone(),
            window: control.window().clone(),
            raw: control.read.raw_window().or_empty().cloned(),
            role: control.read.role().or_empty().copied(),
            states: control.read.states().or_empty().copied(),
            through: match control.class.uia() {
                Some(facts) => Through::Uia(Element {
                    facts: facts.clone(),
                    control_type: control
                        .read
                        .control_type()
                        .or_empty()
                        .and_then(|number| ControlType::numbered(*number)),
                }),
                None if control.api() == NodeApi::Window => Through::Window,
                None => Through::Msaa,
            },
        };
        let node = focus.node_at(&at)?.if_found();
        Some((kept, node.map(|node| node.node().clone())))
    })?;
    let in_force = cx.with(false, |shared| Arc::clone(shared.core.rules.newest()));
    let (by, named, happened, brought) = match came {
        Came::Told(event) => {
            let brought = Brought::Change {
                window: NearWindow::told(event.window())?,
                cached: event.cached(),
            };
            let happened = told(event, kept.identity.as_ref())?;
            (event.generation(), event.named(), happened, brought)
        }
        Came::Made(changed) => {
            let happened = made(changed, &kept.through, kept.identity.as_ref())?;
            let brought = Brought::Read {
                facts: None,
                raw: kept.raw,
            };
            (&*in_force, Named::Change(changed), happened, brought)
        }
    };
    // The gate and the listener judged none of these as it arrived.
    let is_ungated = match came {
        Came::Told(_) => is_of_outpost(happened.event()),
        Came::Made(_) => true,
    };
    let judged = (happened, kept.window.program.name(), brought);
    let about = (kept.identity, &kept.window, node);
    let mut rounds = Rounds::on(cx, by, judged, about);
    if let (Came::Made(_), Through::Uia(element)) = (came, kept.through) {
        rounds.tell_element(element, kept.role);
    }
    // Core has just read both for a change of the states, and neither for another.
    if named == Named::Change(ChangedProperty::States) {
        rounds.tell_kind(kept.role, kept.states);
    }
    let wanted = if is_ungated {
        Wanted::AnyRefusal
    } else {
        Wanted::TurnRefusal
    };
    rounds.matching(cx, wanted).await
}

/// The rule that leaves out the announcement of `focus`, which is about to be made
/// the focus, with how much it leaves out. `node` is its node, where it was found.
/// The rules in force judge it, by the control that the focus goes to: its ids are the
/// control's own, not those of an event on the list around it. The committed focus is
/// still the one before.
///
/// The rules that leave out the more are asked first, since theirs stands where both match.
pub(in crate::machinery) async fn silenced(
    cx: &mut Cx,
    focus: &NewFocus,
    node: Option<NodeRef>,
) -> Option<(ByRule, Silence)> {
    let (focus, kind) = (focus.control(), focus.kind());
    let api = focus.api();
    let happened = match api {
        NodeApi::Uia => Happened::Uia(UiaPlainKind::Focus),
        NodeApi::Msaa | NodeApi::Ia2 => {
            let ids = focus.identity.as_ref().and_then(Identity::event_ids);
            msaa_found(msaa_kind(kind), ids)
        }
        // No event names NVDA's plain window.
        NodeApi::Window => return None,
    };
    let by = cx.with(false, |shared| Arc::clone(shared.core.rules.newest()));
    let (read, window) = (&focus.read, focus.window());
    let brought = Brought::Read {
        facts: None,
        raw: read.raw_window().or_empty().cloned(),
    };
    let judged = (happened, window.program.name(), brought);
    let about = (focus.identity.clone(), window, node);
    let mut rounds = Rounds::on(cx, &by, judged, about);
    rounds.tell_kind(
        read.role().or_empty().copied(),
        read.states().or_empty().copied(),
    );
    for (text, read) in [
        (Text::Name, read.name()),
        (Text::Value, read.value()),
        (Text::Description, read.description()),
    ] {
        let is = match read {
            Err(_) if api == NodeApi::Uia => Some(String::new()),
            read => read.or_empty().cloned(),
        };
        let own = rounds.own;
        rounds.table.tell(own, Told::Text(text, Answer::Is(is)));
    }
    for silence in [Silence::Everywhere, Silence::InSpeech] {
        if let Some(by) = rounds.matching(cx, Wanted::Silence(silence)).await {
            return Some((by, silence));
        }
    }
    None
}

impl<'a> Rounds<'a> {
    /// The rules on a control of this identity, window and node, of which nothing is
    /// told yet but whether it is the committed focus.
    fn on(
        cx: &Cx,
        by: &'a Generation,
        (happened, program, brought): (Happened, Option<&'a ProgramName>, Brought<'a>),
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
            program,
            brought,
            table,
            own,
            asking: own_node.clone().map_or(Asking::Failed, |own| Asking::Of {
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

    /// Keeps the role and the states that the control's own read gave, a failed read of
    /// either as none.
    fn tell_kind(&mut self, role: Option<Role>, states: Option<StateSet>) {
        for told in [
            Told::Role(Answer::Is(role.unwrap_or(Role::Unknown))),
            Told::States(Answer::Is(states.unwrap_or_default())),
        ] {
            self.table.tell(self.own, told);
        }
    }

    /// Tells of the control, an element whose change Core made itself, what each event of
    /// it brings and Core holds: `element` and its role, but not its name, which can have
    /// changed since. What was not read is asked.
    fn tell_element(&mut self, element: Element, role: Option<Role>) {
        let Element {
            facts,
            control_type,
        } = element;
        for (text, read) in [
            (Text::UiaClassName, facts.class_name()),
            (Text::AutomationId, facts.automation_id()),
            (Text::Framework, facts.framework()),
        ] {
            if let Ok(is) = read {
                self.table
                    .tell(self.own, Told::Text(text, Answer::Is(is.clone())));
            }
        }
        if let Some(role) = role {
            self.table.tell(self.own, Told::Role(Answer::Is(role)));
        }
        if let Some(is) = control_type {
            self.table.tell(self.own, Told::ControlType(Answer::Is(is)));
        }
    }

    /// The rules that `wanted` names, on what happened and the program's.
    fn tried(&self, wanted: Wanted) -> Vec<Trying<'a>> {
        let program = self.program;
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
    /// Each turn answers all that the rules still possible asked, so it ends.
    async fn matching(&mut self, cx: &mut Cx, wanted: Wanted) -> Option<ByRule> {
        let rules = self.tried(wanted);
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
            for rule in &rules {
                let judged = match rule {
                    Trying::Core(on) => {
                        match judge.event(self.own, &on.rule.rule, &self.happened) {
                            Outcome::Matched(_) => Outcome::Matched(()),
                            Outcome::Not => Outcome::Not,
                            Outcome::OverLimit => Outcome::OverLimit,
                            Outcome::Open(asked) => Outcome::Open(asked),
                        }
                    }
                    Trying::Listener(each) => {
                        judge.early(self.own, &each.rule.rule, &self.happened)
                    }
                };
                match judged {
                    Outcome::Matched(()) => return Some(self.by_rule(rule)),
                    Outcome::Not | Outcome::OverLimit => {}
                    Outcome::Open(asked) => add(asked),
                }
            }
            let asked = open?;
            if self.tell_window(&asked) {
                continue;
            }
            self.ask(cx, &asked).await?;
            // What no control told is unreadable.
            self.table.round(asked, |_, _| {});
        }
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
        let window = (window, self.program);
        let told = self.by.brought(window, cached, &self.happened, ask);
        told.or_else(|| self.of_raw(raw?, ask))
    }

    /// `rule`, which decided about the object.
    fn by_rule(&mut self, rule: &Trying<'_>) -> ByRule {
        for ask in HeldFacts::ASKS {
            if let Some(told) = self.brought(ask) {
                self.table.tell(self.own, told);
            }
        }
        let of = self.table.held(self.own);
        match rule {
            Trying::Core(on) => ByRule::new(on.module, &on.rule.id, of),
            Trying::Listener(each) => ByRule::new(&each.rule.module, &each.rule.id, of),
        }
    }

    /// Asks the controls met what is asked of each, and keeps what they told:
    /// nothing of one that did not answer. `None` when a request had no answer, now
    /// or before.
    async fn ask(&mut self, cx: &mut Cx, asked: &Questions) -> Option<()> {
        let Asking::Of { own, others } = &self.asking else {
            return None;
        };
        let about = Thing::from(own);
        let (asked, known) = Asked::all(self.own, asked, |of| {
            if of == self.own {
                Some(own)
            } else {
                others.get(&of)
            }
        });
        for known in known {
            self.learn(known);
        }
        let mut requests = VecDeque::from(Asked::requests(asked));
        while let Some(request) = requests.pop_front() {
            match cx.ask_prepared(about.clone(), request).await {
                Ok(all) => {
                    for answered in all {
                        match answered {
                            Answered::Whole(learned) => self.learn(learned),
                            Answered::Paused(rest) => requests.push_back(rest.request()),
                        }
                    }
                }
                Err(why) => {
                    cx.note(Decision::RulesUnjudged(why));
                    self.asking = Asking::Failed;
                    return None;
                }
            }
        }
        Some(())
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
            self.by.class(self.program, window)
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
            self.by.class(self.program, window)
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

/// What the rules know of a change of `changed` that Core made of the control
/// `identity`, read through `through`, as the reader of that API tells one: which property
/// of an element's states changed is not known. `None` for a plain window, which tells
/// none.
fn made(
    changed: ChangedProperty,
    through: &Through,
    identity: Option<&Identity>,
) -> Option<Happened> {
    match through {
        Through::Msaa => {
            let kind = match changed {
                ChangedProperty::Name => MsaaKind::NameChange,
                ChangedProperty::Value => MsaaKind::ValueChange,
                ChangedProperty::States => MsaaKind::StateChange,
                ChangedProperty::Description => MsaaKind::DescriptionChange,
            };
            Some(msaa_found(kind, identity.and_then(Identity::event_ids)))
        }
        Through::Uia(_) => Some(match changed {
            ChangedProperty::Name => Happened::UiaChange(Property::Name),
            ChangedProperty::Value => Happened::UiaChange(Property::Value),
            ChangedProperty::States => Happened::UiaStatesChange,
            ChangedProperty::Description => Happened::UiaChange(Property::HelpText),
        }),
        Through::Window => None,
    }
}

/// What the rules know of `event`, a change of the control `identity`, `None` for a
/// kind that none is judged on.
fn told(event: &Event<On>, identity: Option<&Identity>) -> Option<Happened> {
    let changed = match event.said() {
        Said::Win(win) => {
            let ids = identity.and_then(Identity::event_ids);
            return Some(msaa_found(win.rule_kind()?, ids));
        }
        Said::Uia(UiaEvent::PropertyChanged(changed)) => changed,
        Said::Uia(_) | Said::UiaFocus | Said::Terminal | Said::Hung => return None,
    };
    Some(Happened::UiaChange(match changed {
        Changed::Name => Property::Name,
        Changed::Value => Property::Value,
        Changed::Description => Property::HelpText,
        Changed::ItemStatus => Property::ItemStatus,
        Changed::States(StateBy::ToggleState) => Property::ToggleState,
        Changed::States(StateBy::IsEnabled) => Property::IsEnabled,
        Changed::States(StateBy::ExpandState) => Property::ExpandState,
        Changed::Suggestions => return None,
    }))
}
