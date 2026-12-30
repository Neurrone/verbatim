//! The rules on a focus, a foreground or a menu start that wait for its object, and
//! those on a change that wait for its turn: judged by what the event brought and
//! what the control's one read told, and by a request of their own for the rest, made
//! only while a rule is still possible.
//!
//! The request is the job's own, and holds the job as its other reads do: it ends
//! with its answer, or with none as its outpost ends or its time is up. The rules
//! still open then do nothing, and nothing more is asked for them, so a focus that
//! Core takes is not refused for a slow answer, and a change is said. A focus that overtakes the job
//! meanwhile ends nothing here: who asked looks again once this has answered.

use std::collections::{BTreeMap, VecDeque};

use verbatim_extension_rules::{EventWord, OnEvent};
use verbatim_model::class;
use verbatim_model::objects::{CHILDID_SELF, EventIds, objid};
use verbatim_model::property::PropertyValue;
use verbatim_model::window::RawWindow;
use verbatim_model::{Role, StateSet};
use verbatim_protocol::peer::set::PropertyReads;
use verbatim_protocol::peer::step::Found;
use verbatim_protocol::peer::tell::{Changed, StateBy};
use verbatim_protocol::peer::{
    Cached, Identity, IdentityKey, NoAnswer, NodeApi, NodeRef, NodeWindow, UiaEvent,
};
use verbatim_rule_matcher::{
    Answer, Ask, Class, ControlNumber, Happened, Judge, KnownWindow, Many, NamedChild, Outcome,
    Question, Questions, Table, Told,
};
use verbatim_rule_types::{
    ControlFlag, ControlType, FocusFlag, ModuleName, MsaaKind, Origin, ProgramName, Property,
    RuleId, Text, window_facts,
};

use super::Generation;
use super::request::{Answered, Asked, Learned, Told as Learnt, is_focused, property};
use super::source::{
    further, is_of_outpost, of_window, on_focus_read, waits_for_object, waits_for_turn,
};
use crate::features::CandidateRead;
use crate::machinery::cx::Cx;
use crate::machinery::event::{Event, Said};
use crate::machinery::failure::OrEmpty as _;
use crate::machinery::gate::{InWindow, RuleOn};
use crate::machinery::reducer::Decision;
use crate::machinery::thing::Thing;
use crate::machinery::what::On;

/// What a rule on a focus is judged of, beside its object.
#[derive(Clone, Debug)]
pub(in crate::machinery) struct Tried<'a> {
    /// What the rules know of the event, or would have known of the focus Core
    /// read for itself; `None` for an object that no event could name, on which no
    /// rule is tried.
    pub(in crate::machinery) happened: Option<Happened>,
    /// Its window, whose facts are asked of the object where they are not here.
    pub(in crate::machinery) window: InWindow<'a>,
    /// The program its window is of.
    pub(in crate::machinery) program: Option<&'a ProgramName>,
}

/// MSAA's event `kind` on an object that Core found itself, by its ids if it has any.
pub(in crate::machinery) fn msaa_found(kind: MsaaKind, ids: Option<EventIds>) -> Happened {
    ids.map_or(Happened::MsaaUnnamed(kind), |ids| {
        msaa(kind, ids.object, ids.child)
    })
}

/// MSAA's event `kind` of these ids.
pub(in crate::machinery) const fn msaa(kind: MsaaKind, object_id: i32, child_id: i32) -> Happened {
    Happened::Msaa {
        kind,
        object_id,
        child_id,
    }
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

/// Which rules on an event are tried.
#[derive(Clone, Copy, Debug)]
enum Which {
    /// Those that waited for its object, the others being judged as it arrived.
    Waiting,
    /// All of them, of a focus that no event told.
    All,
    /// Those of a change that were not judged as it arrived.
    AtTurn,
}

/// The rules on one focus, foreground, menu start or change, once its object is read. What
/// one asked serves the others, whatever they do.
#[derive(Debug)]
pub(in crate::machinery) struct Rounds<'a> {
    by: &'a Generation,
    tried: Tried<'a>,
    /// What a change brought of its element, `None` for one that brought nothing.
    cached: Option<&'a Cached>,
    /// The window of the object, as its one read gave it.
    raw: Option<RawWindow>,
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

impl<'a> Rounds<'a> {
    /// The rules of `by` on `tried`, whose object is `object`, with no request made.
    pub(in crate::machinery) fn of(
        cx: &Cx,
        by: &'a Generation,
        tried: Tried<'a>,
        object: &Found<CandidateRead>,
    ) -> Self {
        let node = Some(object.node.clone());
        let mut rounds = Self::on(
            cx,
            by,
            tried,
            (object.identity.clone(), &object.window, node),
        );
        let (own, read) = (rounds.own, &object.read);
        rounds.raw = read.raw_window().or_empty().cloned();
        rounds.tell_kind(
            read.role().or_empty().copied(),
            read.states().or_empty().copied(),
        );
        if NodeApi::of_held(&object.node) == NodeApi::Uia {
            for (text, read) in [
                (Text::UiaClassName, read.class_name()),
                (Text::AutomationId, read.automation_id()),
            ] {
                let is = read.map_or_else(|_| Some(String::new()), Option::<&_>::cloned);
                rounds.table.tell(own, Told::Text(text, Answer::Is(is)));
            }
        }
        rounds
    }

    /// The line that names the rule which refuses `event`, a change of a control of
    /// the focus ancestry that Core has just read: with `states`, if it was read for
    /// them. What the event brought answers first, so a rule that this rules out asks
    /// nothing; while one is possible, each of its steps to another control is one
    /// request more.
    pub(in crate::machinery) async fn refused_change(
        cx: &mut Cx,
        event: &'a Event<On>,
        states: Option<StateSet>,
    ) -> Option<Decision> {
        let at = event.object().ancestry_entry()?;
        let (identity, own_window, role, node) = cx.with(false, |shared| {
            let focus = &shared.core.focus;
            let control = focus.entry(&at)?.control();
            let node = focus.node_at(&at)?.if_found();
            Some((
                control.identity.clone(),
                control.window().clone(),
                control.read.role().or_empty().copied(),
                node.map(|node| node.node().clone()),
            ))
        })?;
        let window = match event.window() {
            Ok(Some(facts)) => InWindow::Of(facts),
            Ok(None) => InWindow::None,
            Err(NoAnswer::Gone | NoAnswer::Failed(_)) => InWindow::NotFound,
            Err(NoAnswer::Defect) => return None,
        };
        let tried = Tried {
            happened: Some(changed(event, identity.as_ref())?),
            window,
            program: own_window.program.name(),
        };
        let mut rounds = Rounds::on(cx, event.generation(), tried, (identity, &own_window, node));
        rounds.cached = Some(event.cached());
        if states.is_some() {
            rounds.tell_kind(role, states);
        }
        rounds.matching(cx, EventWord::Refuse, Which::AtTurn).await
    }

    /// The same on a control of this identity, window and node, of which nothing is
    /// told yet but whether it is the committed focus.
    fn on(
        cx: &Cx,
        by: &'a Generation,
        tried: Tried<'a>,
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
            |one: &Option<Identity>| one.as_ref().map_or_else(Vec::new, Identity::keys),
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
            tried,
            cached: None,
            raw: None,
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

    /// Whether an ancestor of the object is focused, where a rule's walk up told, so
    /// that the focused-state test walks no second time.
    pub(in crate::machinery) const fn is_below_focused(&self) -> Option<bool> {
        self.is_below_focused
    }

    /// The line that names the rule which waited for the object and refuses it.
    pub(in crate::machinery) async fn refused(&mut self, cx: &mut Cx) -> Option<Decision> {
        self.matching(cx, EventWord::Refuse, Which::Waiting).await
    }

    /// The same of any rule that refuses such a focus, the listener's and those
    /// judged as an event arrives among them.
    pub(in crate::machinery) async fn refused_at_all(&mut self, cx: &mut Cx) -> Option<Decision> {
        self.matching(cx, EventWord::Refuse, Which::All).await
    }

    /// The line that names the rule which puts the content of a window inside in the
    /// object's place.
    pub(in crate::machinery) async fn uses_inner_window(
        &mut self,
        cx: &mut Cx,
    ) -> Option<Decision> {
        let does = EventWord::UseInnerWindow;
        self.matching(cx, does, Which::Waiting).await
    }

    /// Whether a rule takes the focus with no test of its focused state.
    pub(in crate::machinery) async fn trusted(&mut self, cx: &mut Cx) -> bool {
        let rule = self.matching(cx, EventWord::TrustFocus, Which::Waiting);
        rule.await.is_some()
    }

    /// Whether a rule lets the focus repeat the last one.
    pub(in crate::machinery) async fn lets_repeat(&mut self, cx: &mut Cx) -> bool {
        let rule = self.matching(cx, EventWord::AllowRepeat, Which::Waiting);
        rule.await.is_some()
    }

    /// The line that names the first of those rules that does `does` and matches.
    /// Each turn answers all that the rules still possible asked, so it ends.
    async fn matching(&mut self, cx: &mut Cx, does: EventWord, which: Which) -> Option<Decision> {
        let happened = self.tried.happened.clone()?;
        let rules = self.by.event_rules(self.tried.program);
        let rules: Vec<RuleOn<'a>> = rules
            .filter(|on| on_focus_read(&on.rule.rule.action) == Some(does))
            .filter(|on| match which {
                Which::Waiting => waits_for_object(&on.rule.rule, &happened),
                Which::AtTurn => waits_for_turn(&on.rule.rule, &happened),
                Which::All => true,
            })
            .collect();
        let early = match which {
            Which::Waiting => Vec::new(),
            Which::AtTurn if !is_of_outpost(happened.event()) => Vec::new(),
            Which::AtTurn | Which::All => self.by.each(|module| &module.refusals),
        };
        let early: Vec<_> = early
            .iter()
            .filter(|each| each.programs.include(self.tried.program))
            .map(|each| &each.rule)
            .collect();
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
            for rule in &early {
                match judge.early(self.own, &rule.rule, &happened) {
                    Outcome::Matched(()) => return Some(by_rule(&rule.module, &rule.id, does)),
                    Outcome::Not | Outcome::OverLimit => {}
                    Outcome::Open(asked) => add(asked),
                }
            }
            for on in &rules {
                match judge.event(self.own, &on.rule.rule, &happened) {
                    Outcome::Matched(_) => return Some(by_rule(on.module, &on.rule.id, does)),
                    Outcome::Not | Outcome::OverLimit => {}
                    Outcome::Open(asked) => add(asked),
                }
            }
            let asked = open?;
            if self.tell_window(&asked, &happened) {
                continue;
            }
            self.ask(cx, &asked).await?;
            // What no control told is unreadable.
            self.table.round(asked, |_, _| {});
        }
    }

    /// Answers what is asked of the object's window from its facts, or from what
    /// its one read gave of it, and says whether that was anything.
    fn tell_window(&mut self, asked: &Questions, happened: &Happened) -> bool {
        let mut is_told = false;
        for question in asked.iter() {
            let Question::Fact(of, ask) = question else {
                continue;
            };
            let window = (self.tried.window, self.tried.program);
            if of == self.own
                && let Some(told) = self
                    .by
                    .brought(window, self.cached, happened, ask)
                    .or_else(|| self.of_raw(self.raw.as_ref()?, ask))
            {
                self.table.tell(of, told);
                is_told = true;
            }
        }
        is_told
    }

    /// Asks the controls met what is asked of each, and keeps what they told:
    /// nothing of one that did not answer. `None` when a request had no answer, now
    /// or before.
    async fn ask(&mut self, cx: &mut Cx, asked: &Questions) -> Option<()> {
        let Asking::Of { own, others } = &self.asking else {
            return None;
        };
        let about = Thing::from(own);
        let asked = Asked::all(self.own, asked, |of| {
            if of == self.own {
                Some(own)
            } else {
                others.get(&of)
            }
        });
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
        let reading = &reads.answer(property(ask)?)?.value;
        let value = reading.as_ref().ok().and_then(Option::as_ref);
        let class = |name: &str| {
            let class = class::Class::of(name);
            let window = KnownWindow::OfClass(&class);
            self.by.class(self.tried.program, window)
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
            self.by.class(self.tried.program, window)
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

/// What the rules know of `event`, a change of the control `identity`, `None` for a
/// kind that none is judged on.
fn changed(event: &Event<On>, identity: Option<&Identity>) -> Option<Happened> {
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

fn by_rule(module: &ModuleName, rule: &RuleId, does: EventWord) -> Decision {
    Decision::ByRule {
        module: module.clone(),
        rule: rule.clone(),
        does: OnEvent::Word(does),
    }
}
