//! What a test gives the reducer: the readers' tells and answers, and the
//! controls they are about.

use std::sync::mpsc::channel;

use verbatim_model::objects::{HeldIds, MsaaIds, Probe, ProviderAnswer, RuntimeId};
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{KeySeq, WindowHandle};
use verbatim_protocol::peer::batch::{Done, ReaderCaretAt, Results, StepOutcome, Subject, Vitals};
use verbatim_protocol::peer::walk_answers::{
    ReaderCrossingWalkAnswer, ReaderCrossingWalkEnd, ReaderNodeAnswer,
};
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{
    Baseline, CoreRef, EventKind, FromListener, Id, ListenerTell, NodeRef, NodeWindow, NonEmpty,
    Outcome, PeerGeneration, ProcessKey, ProcessRun, PropertyRead, PropertyReads, PropertySet,
    ReaderChecked, ReaderMsaaNodeRef, ReaderNodeRef, ReaderOutpostTell, ReaderRef, ReaderTold,
    ReaderUiaFocusTell, RequestNumber, fixtures, step,
};

use super::effects::{Reply, Said, at, plan};
use super::rig::{Did, Rig, stray};
use super::{APP, CHILD, keys};
use crate::commands::Resolved;
use crate::features::{ControlRead, EnteredRead};
use crate::machinery::pump::PUMP_MAX_DELAY;
use crate::probe::{Focused, Job};
use crate::{AppOutpost, Cx, GaveUp, InUse, Input, KeySpeech, Peer, Press};

impl Rig {
    /// Runs a probe that never waits.
    #[track_caller]
    pub(super) fn does(&mut self, script: impl FnOnce(&mut Cx) + Send + 'static) -> Did {
        self.doing(script);
        self.done()
    }

    /// Runs a probe that never waits, as part of the step under way.
    pub(super) fn doing<T: Send + 'static>(
        &mut self,
        script: impl FnOnce(&mut Cx) -> T + Send + 'static,
    ) -> T {
        let (made, result) = channel();
        self.run(Input::Probe(Job::new("probe", move |mut cx| async move {
            let _ = made.send(script(&mut cx));
            Ok(())
        })));
        result.try_recv().expect("the queue is free")
    }

    /// The listener tells the event of `kind` on the element it keeps as
    /// `token`.
    #[track_caller]
    pub(super) fn tell(&mut self, kind: EventKind, token: u64) -> Did {
        self.heard(fixtures::tell(kind, token))
    }

    /// The shell answers the acceptance work last begun with the facts of
    /// `windows`, each found.
    #[track_caller]
    pub(super) fn accepts(&mut self, windows: impl IntoIterator<Item = Box<WindowFacts>>) -> Did {
        let work = self.work.expect("a work was begun");
        let reads = windows.into_iter().map(|facts| {
            let handle = facts.window.handle;
            let program = ProcessKey::Run(fixtures::RUN);
            (handle, crate::WindowRead::Found { facts, program })
        });
        let done = crate::WorkDone::Acceptance(reads.collect());
        self.step(Input::worked(work, Some(done)))
    }

    /// What `did` did, and then what the pump its step asked for did once
    /// its delay passed: a job a result, a time or another job queued waits
    /// for that pump (`queueHandler.py`'s `queueFunction` asks for a delayed
    /// pump).
    #[track_caller]
    pub(super) fn pumped(&mut self, did: Did) -> Did {
        did.and(self.pass(PUMP_MAX_DELAY))
    }

    /// The listener tells an event of `kind`, which is no focus, about
    /// element `token`: it waits for the pump's delay, and this is what the
    /// pump then did.
    #[track_caller]
    pub(super) fn tell_pumped(&mut self, kind: EventKind, token: u64) -> Did {
        self.tell(kind, token).nothing();
        self.pass(PUMP_MAX_DELAY)
    }

    /// The listener tells `tell`, which is no focus: it waits for the
    /// pump's delay, and this is what the pump then did.
    #[track_caller]
    pub(super) fn heard_pumped(&mut self, tell: ListenerTell) -> Did {
        self.heard(tell).nothing();
        self.pass(PUMP_MAX_DELAY)
    }

    /// The listener tells `tell`.
    #[track_caller]
    pub(super) fn heard(&mut self, tell: ListenerTell) -> Did {
        self.tells(FromListener::Event(Box::new(tell)))
    }

    /// The listener writes `message`.
    #[track_caller]
    pub(super) fn tells(&mut self, message: FromListener) -> Did {
        self.send(self.generation(Peer::Listener), message)
    }

    /// `app`'s outpost tells `tell`, an event of its follow `follow`: it
    /// waits for the pump's delay, and this is what the pump then did.
    #[track_caller]
    pub(super) fn followed_pumped(
        &mut self,
        app: AppOutpost,
        follow: RequestNumber,
        tell: ReaderOutpostTell,
    ) -> Did {
        self.followed(app, follow, tell).nothing();
        self.pass(PUMP_MAX_DELAY)
    }

    /// `app`'s outpost tells `tell`, an event of its follow `follow`.
    #[track_caller]
    pub(super) fn followed(
        &mut self,
        app: AppOutpost,
        follow: RequestNumber,
        tell: ReaderOutpostTell,
    ) -> Did {
        let followed = app.follow_event(&self.reducer, follow, tell);
        let (from, event) = followed.expect("it is served");
        self.send(from, event)
    }

    /// The user goes to the first of `windows`, which the others own, nearest
    /// first.
    pub(super) fn goes_to(&mut self, windows: &[u64]) {
        let root_owner = fixtures::window(windows[windows.len() - 1]).handle;
        let thread = fixtures::window(windows[0]).thread;
        self.front = Some(InUse::new(root_owner, thread));
    }

    /// The last request sent to `peer`.
    pub(super) fn last(&self, peer: impl Into<Peer>) -> RequestNumber {
        let generation = self.reducer.serving(peer.into());
        let mut asked = self.asked.iter().rev();
        let last = asked.find(|(to, _)| Some(*to) == generation);
        last.expect("a request was sent").1
    }

    /// `from` sends `said`, as its side of the protocol allows.
    #[track_caller]
    pub(super) fn send(&mut self, from: PeerGeneration, said: impl Into<Said>) -> Did {
        self.sending(from, said.into());
        self.done()
    }

    /// `peer` answers the request last sent to it.
    #[track_caller]
    pub(super) fn answer(&mut self, peer: impl Into<Peer>, reply: impl Into<Reply>) -> Did {
        self.answering(peer.into(), reply.into());
        self.done()
    }

    /// `peer` answers the request `number`, whichever peer it was sent to
    /// and whether or not it has ended.
    #[track_caller]
    pub(super) fn answers(
        &mut self,
        peer: impl Into<Peer>,
        number: RequestNumber,
        reply: impl Into<Reply>,
    ) -> Did {
        let from = self.generation(peer);
        let said = super::effects::reply(from, self, number, reply.into());
        self.send(from, said)
    }

    /// `peer` answers the request last sent to it, as part of the step
    /// under way.
    #[track_caller]
    pub(super) fn answering(&mut self, peer: Peer, reply: Reply) {
        let number = self.last(peer);
        let from = self.generation(peer);
        let said = super::effects::reply(from, self, number, reply);
        self.sending(from, said);
    }

    /// Has Core's shell run `app`'s outpost, ready at once: opened, launched
    /// and assigned its program, or given an outpost of the pool, which is
    /// replaced.
    #[track_caller]
    pub(super) fn up(&mut self, app: AppOutpost) {
        self.doing(move |cx| cx.serve(app.peer()));
        let generation = self.generation(app);
        let pid = app.run().pid.get();
        if self.pooled.contains(&generation) {
            let taken = [
                format!("open {pid}"),
                format!("assign {pid}"),
                "launch Outpost".to_owned(),
            ];
            assert_eq!(self.done(), taken);
            return;
        }
        let launched = self.launched(generation);
        self.run(launched);
        let did_start = [
            format!("open {pid}"),
            "launch Outpost".to_owned(),
            format!("assign {pid}"),
        ];
        assert_eq!(self.done(), did_start);
    }

    /// Has a job ask for `app`'s outpost, as a request about its program
    /// would.
    #[track_caller]
    pub(super) fn serve(&mut self, app: AppOutpost) -> Did {
        self.does(move |cx| cx.serve(app.peer()))
    }

    /// Core's shell says `peer`'s process runs, and it answers its first
    /// `Ping` at once.
    #[track_caller]
    pub(super) fn ready(&mut self, peer: impl Into<Peer>) -> Did {
        let launched = self.launched(self.generation(peer));
        self.step(launched)
    }

    /// Core's shell says the child `generation`, whose launch it holds,
    /// runs.
    #[track_caller]
    pub(super) fn launched(&mut self, generation: PeerGeneration) -> Input {
        let ticket = self.launches.remove(&generation);
        Input::Launched(ticket.expect("its launch is held").launched(stray), CHILD)
    }

    /// Core's shell says the launch of `generation`, which it holds,
    /// failed.
    #[track_caller]
    pub(super) fn launch_failed(&mut self, generation: PeerGeneration) -> Did {
        let ticket = self.launches.remove(&generation);
        self.step(Input::LaunchFailed(ticket.expect("its launch is held")))
    }

    /// Brings the listener, launched at the start, up and ready at once: it
    /// is asked the `Barrier` that follows its desktop registration, which
    /// only a listener that does not answer it by itself shows.
    #[track_caller]
    pub(super) fn listening(&mut self) {
        self.listening_asking([]);
    }

    /// The same, with `after` done in the same step.
    #[track_caller]
    pub(super) fn listening_asking<const N: usize>(&mut self, after: [&str; N]) {
        self.doing(|cx| cx.serve(Peer::Listener));
        let generation = self.generation(Peer::Listener);
        let launched = self.launched(generation);
        self.run(launched);
        let did = self.done();
        let registration = self
            .deaf
            .contains(&generation)
            .then(|| "ask Listener Barrier".to_owned());
        let expected: Vec<String> = registration
            .into_iter()
            .chain(after.map(str::to_owned))
            .collect();
        assert_eq!(did, expected);
    }
}

/// This file, where the rig's jobs, such as [`ask`], wait.
pub(super) const RIG_FILE: &str = file!();

/// A failed call's failure, as a reader answers a timed-out call.
pub(super) const TIMED_OUT: verbatim_protocol::peer::Failure =
    verbatim_protocol::peer::Failure::Call(verbatim_protocol::peer::AppFailure::TimedOut);

/// A reader's answer of `steps`, in order.
pub(super) fn answered(steps: impl IntoIterator<Item = StepOutcome>) -> Outcome<Results> {
    let steps = steps.into_iter().collect();
    Outcome::Result(Results { steps })
}

/// What a reader read of a node.
pub(super) type NodeRead = ReaderNodeAnswer<NodeRef>;

/// A walk's answer: `ancestors`, nearest first, ending at `end`, with no
/// window probed on the way. A focus's ancestry is walked with [`EnteredRead`],
/// so an ancestor given as a reader answers [`ControlRead`] is answered with
/// that set's values ([`entered`]).
pub(super) fn walk(ancestors: Vec<NodeRead>, end: ReaderCrossingWalkEnd) -> Done {
    let probes = Vec::new();
    Done::Ancestors(ReaderCrossingWalkAnswer {
        nodes: ancestors.into_iter().map(entered).collect(),
        end,
        probes,
    })
}

/// `read`, when it answers [`ControlRead`], as the reader answers
/// [`EnteredRead`] of the same control: its values of that set, a list's
/// shortcut none since no test's ancestor is a list with one. A value the
/// smaller set does not read must be none, so that no test gives an
/// ancestor a fact its read no longer reads.
pub(crate) fn entered(mut read: NodeRead) -> NodeRead {
    let set = ControlRead::PROPERTIES.len();
    let ids: Vec<_> = read.values.0.iter().map(|answer| answer.id).collect();
    if ids.get(..set) != Some(ControlRead::PROPERTIES) {
        return read;
    }
    let mut given = std::mem::take(&mut read.values.0);
    let identity = given.split_off(set);
    let dropped = given
        .iter()
        .filter(|answer| !EnteredRead::PROPERTIES.contains(&answer.id));
    let valued: Vec<_> = dropped.filter(|answer| answer.value != Ok(None)).collect();
    assert_eq!(
        valued,
        Vec::<&PropertyRead>::new(),
        "a value the ancestry's read does not read"
    );
    given.retain(|answer| EnteredRead::PROPERTIES.contains(&answer.id));
    read.values = answers::<EnteredRead>(given);
    read.values.0.extend(identity);
    read
}

/// What a reader answers a read of the set `S` with: each of `given`, and
/// no value for every other property of the set, in the set's order, so
/// that a test's read is always one the set parses.
pub(super) fn answers<S: PropertySet>(
    given: impl IntoIterator<Item = PropertyRead>,
) -> PropertyReads {
    let mut given: Vec<_> = given.into_iter().collect();
    let values = S::PROPERTIES.iter().map(|id| {
        let place = given.iter().position(|answer| answer.id == *id);
        place.map_or(
            PropertyRead {
                id: *id,
                value: Ok(None),
            },
            |place| given.remove(place),
        )
    });
    let values = PropertyReads(values.collect());
    assert_eq!(given, [], "values the set does not read");
    values
}

/// A property's answer with a value.
pub(super) fn has(id: PropertyId, value: PropertyValue) -> PropertyRead {
    let value = Some(value);
    PropertyRead {
        id,
        value: Ok(value),
    }
}

/// The application's control `number`, named after it, as a reader answers
/// its read of [`ControlRead`]: with `given`, and no value for the rest.
pub(super) fn control_of(
    number: u64,
    given: impl IntoIterator<Item = PropertyRead>,
) -> PropertyReads {
    let name = has(PropertyId::Name, PropertyValue::Text(format!("c{number}")));
    answers::<ControlRead>(std::iter::once(name).chain(given))
}

/// The same in window `window`, with the runtime id `[42, number]` and no
/// other value.
pub(super) fn control(number: u64, window: u64) -> NodeRead {
    identified(number, window, control_of(number, []))
}

/// `read` as of the MSAA object `ids`: an MSAA node with its address,
/// holding the child the event named. Its runtime id, which a reader does
/// not ask of an MSAA object, is dropped as it is answered
/// ([`fixtures::answered_as_read`]).
pub(super) fn addressed(mut read: NodeRead, ids: MsaaIds) -> NodeRead {
    read.node = ReaderNodeRef::Msaa(ReaderMsaaNodeRef::Plain(ReaderRef::sent(
        read.node.id(),
        read.node.window(),
    )));
    let held = HeldIds {
        event: Some(ids.event_ids()),
        held_child: ids.child,
    };
    read.values.0.push(PropertyRead {
        id: PropertyId::MsaaAddress,
        value: Ok(Some(PropertyValue::MsaaAddress(held))),
    });
    read
}

/// The read of control `number`, its `values` then its identity.
pub(super) fn identified(number: u64, window: u64, values: PropertyReads) -> NodeRead {
    let mut read = fixtures::node_read(number, window, values);
    let runtime_id = RuntimeId(vec![42, runtime(number)]);
    for answer in &mut read.values.0 {
        if answer.id == PropertyId::RuntimeId {
            answer.value = Ok(Some(PropertyValue::RuntimeId(runtime_id.clone())));
        }
    }
    read
}

/// The second part of control `number`'s runtime id.
pub(super) fn runtime(number: u64) -> i32 {
    i32::try_from(number).expect("a small number")
}

/// Control `number` in window `window` as a tell names it: by its token and
/// the runtime id `[42, number]`.
pub(super) fn element(number: u64, window: u64) -> ReaderTold {
    ReaderTold::Element {
        token: fixtures::sent(number, window),
        runtime_id: fixtures::element_key(&[42, runtime(number)]),
    }
}

/// The listener's probe of window `window`'s provider, which answered
/// `answer`, begun at `began_us`.
pub(super) fn probe(window: u64, answer: ProviderAnswer, began_us: u64) -> Probe {
    Probe {
        window: WindowHandle::try_from(window).expect("a window"),
        thread: verbatim_model::ThreadId::new(41).unwrap(),
        answer,
        began_us,
    }
}

/// What the listener checked of a tell: only its probe of the window's
/// provider, when it made one.
pub(super) fn checked(probe: Option<Probe>) -> ReaderChecked {
    ReaderChecked {
        worked: fixtures::worked(0, 0, 0),
        probe,
        keyboard_focus: None,
        kept: std::iter::empty().collect(),
    }
}

/// The tell of a UI Automation focus on control `number` of the application,
/// in window `window`, with what the listener `checked`.
pub(super) fn focus_tell(number: u64, window: u64, checked: Option<ReaderChecked>) -> ListenerTell {
    ListenerTell::UiaFocus(focus_of(number, window, checked))
}

/// An outpost's tell, on a follow, of a UI Automation change of the
/// property NVDA names as an event of `kind`, on the element kept as token
/// `token`: a name change to control 1's own name, "c1", so a focus ancestry it
/// updates keeps its name, or a value, state or description change to
/// none.
pub(super) fn follow_change(kind: EventKind, token: u64) -> ReaderOutpostTell {
    let (property, _) = CHANGES
        .into_iter()
        .find(|(_, named)| *named == kind)
        .expect("a property's change");
    let value = (property == PropertyId::Name).then(|| PropertyValue::Text("c1".to_owned()));
    fixtures::followed(fixtures::changed(property, Ok(value)), token)
}

/// The properties whose changes NVDA names as its own events.
const CHANGES: [(PropertyId, EventKind); 4] = [
    (PropertyId::Name, EventKind::NameChange),
    (PropertyId::Value, EventKind::ValueChange),
    (PropertyId::States, EventKind::StateChange),
    (PropertyId::Description, EventKind::DescriptionChange),
];

/// The event NVDA names a watch's item as, by [`CHANGES`].
pub(super) fn change_named(item: &crate::probe::Watched) -> EventKind {
    use crate::machinery::event::Said;
    use verbatim_protocol::peer::UiaEvent;
    let Said::Uia(UiaEvent::PropertyChanged(change)) = item.said() else {
        return item.kind();
    };
    let id = change.property().id();
    CHANGES
        .into_iter()
        .find(|(property, _)| *property == id)
        .map_or_else(|| item.kind(), |(_, named)| named)
}

/// [`focus_tell`]'s focus.
pub(super) fn focus_of(
    number: u64,
    window: u64,
    checked: Option<ReaderChecked>,
) -> ReaderUiaFocusTell {
    ReaderUiaFocusTell {
        element: element(number, window),
        checked: checked.unwrap_or_else(fixtures::checked),
        ..fixtures::focus(number)
    }
}

/// The listener tells of a focus on control `number` in window `window`.
#[track_caller]
pub(super) fn focuses(rig: &mut Rig, number: u64, window: u64) -> Did {
    let tell = focus_tell(number, window, None);
    rig.heard(tell)
}

/// The listener answers the read of an event's element, control `number` in
/// window `window`.
#[track_caller]
pub(super) fn hears_element(rig: &mut Rig, number: u64, window: u64) -> Did {
    let read = Done::Read(control(number, window));
    rig.answer(Peer::Listener, answered([StepOutcome::Done(read)]))
}

/// The listener answers the focus job's read: the element `number` and the
/// ancestors walked, nearest first, to `end`.
#[track_caller]
pub(super) fn hears(
    rig: &mut Rig,
    number: u64,
    window: u64,
    ancestors: &[u64],
    end: ReaderCrossingWalkEnd,
) -> Did {
    let ancestors = ancestors.iter().map(|each| control(*each, window));
    let ancestry = walk(ancestors.collect(), end);
    let steps = vec![
        StepOutcome::Done(Done::Read(control(number, window))),
        StepOutcome::Done(ancestry),
    ];
    rig.answer(Peer::Listener, answered(steps))
}

/// The application answers the find: its focused element is control `number`,
/// its node numbered 100 more.
#[track_caller]
pub(super) fn finds(rig: &mut Rig, number: u64, window: u64) -> Did {
    let mut read = identified(number, window, PropertyReads::default());
    read.node = fixtures::node(number + 100, window);
    let steps = vec![StepOutcome::Done(Done::Read(read))];
    rig.answer(APP, answered(steps))
}

/// A focus on control `number` in window 1, its walk given `ancestors` up to
/// `end`, and the application reporting control `focused`: what Core did.
#[track_caller]
pub(super) fn gains(
    rig: &mut Rig,
    number: u64,
    (ancestors, end): (&[u64], ReaderCrossingWalkEnd),
    focused: u64,
) -> Did {
    let mut did = focuses(rig, number, 1);
    did.push(hears(rig, number, 1, ancestors, end));
    did.push(finds(rig, focused, 1));
    did
}

/// A focus on control 1 in a window with ancestors 2 and 3, found.
pub(super) fn first(rig: &mut Rig) {
    let did = gains(rig, 1, (&[2, 3], ReaderCrossingWalkEnd::Exhausted), 1);
    assert_eq!(did, FOUND);
    reacted(rig);
}

/// What the probe's reactions saw, since this was last asked.
#[track_caller]
pub(super) fn reacted(rig: &mut Rig) -> Vec<Focused> {
    rig.read(|core| core.features.probe.take_focused())
}

/// A first focus found: watched, the window in front read and speech cut
/// by the foreground steps, and the focus said.
pub(super) const FOUND: [&str; 6] = [
    "ask Listener Read Ancestors",
    "ask 40 Read",
    "ask 40 Follow",
    "work FocusWindow(Foreground)",
    "stop all speech",
    "say c1",
];

/// A later focus that meets the ancestry: its reads and watch, then the
/// utterances `dropped` as stale, about controls that left the ancestry; then
/// the focus said, `said`, and the old watch dropped. No foreground steps
/// run, so nothing is cut.
pub(super) fn joined(dropped: &[u64], said: &str) -> Vec<String> {
    let mut did: Vec<String> = JOINED[..3].iter().map(|line| (*line).to_owned()).collect();
    if !dropped.is_empty() {
        let ids: Vec<String> = dropped.iter().map(u64::to_string).collect();
        did.push(format!("drop stale {}", ids.join(" ")));
    }
    did.push(format!("say {said}"));
    did.push(JOINED[3].to_owned());
    did
}

/// The requests of a later focus that meets the ancestry, with no speech.
pub(super) const JOINED: [&str; 4] = [
    "ask Listener Read Ancestors",
    "ask 40 Read",
    "ask 40 Follow",
    "cancel 40 Withdrawn",
];
/// The read of node `number` in window 1, with no identity.
pub(super) fn node_found(number: u64) -> Outcome<Results> {
    let read = fixtures::node_read(number, 1, PropertyReads::default());
    answered(vec![StepOutcome::Done(Done::Read(read))])
}

/// `read` as a plain window's, as the focus listener's plain worker
/// reads it: served by no program, in its node's window too.
pub(super) fn plain(read: NodeRead) -> NodeRead {
    let mut read = windowed(read, |window| {
        window.process = verbatim_protocol::peer::ServedBy::Plain;
        window.program = verbatim_protocol::peer::ProgramOf::Unreadable;
    });
    read.node = ReaderNodeRef::Window(ReaderRef::sent(read.node.id(), read.node.window()));
    read
}

/// `read` with its nearest window as `change` leaves it.
pub(super) fn windowed(mut read: NodeRead, change: impl FnOnce(&mut NodeWindow)) -> NodeRead {
    fn sent<T>(node: &ReaderRef<T>, change: impl FnOnce(&mut NodeWindow)) -> ReaderRef<T> {
        let mut window = node.window().expect("a node in a window");
        change(&mut window);
        ReaderRef::sent(node.id(), Some(window))
    }
    read.node = match read.node {
        ReaderNodeRef::Uia(node) => ReaderNodeRef::Uia(sent(&node, change)),
        ReaderNodeRef::Msaa(ReaderMsaaNodeRef::Plain(node)) => {
            ReaderNodeRef::Msaa(ReaderMsaaNodeRef::Plain(sent(&node, change)))
        }
        ReaderNodeRef::Msaa(ReaderMsaaNodeRef::Ia2(node)) => {
            ReaderNodeRef::Msaa(ReaderMsaaNodeRef::Ia2(sent(&node, change)))
        }
        ReaderNodeRef::Window(node) => ReaderNodeRef::Window(sent(&node, change)),
    };
    read
}

/// Its answer.
pub(super) fn activated() -> Outcome<Results> {
    answered(vec![StepOutcome::Done(Done::Activate(None))])
}

/// The ids of a reader's objects `numbers`.
pub(super) fn ids(numbers: &[u64]) -> Vec<Id> {
    let sent = numbers.iter().map(|number| fixtures::node(*number, 1));
    sent.map(|sent| sent.id()).collect()
}

/// A ping's answer.
pub(super) fn vitals(abandoned: u32) -> Reply {
    Reply::Pong(Vitals { abandoned })
}

/// Asks `app` about window `handle`, and says how that ended.
pub(super) async fn ask(mut cx: Cx, app: AppOutpost, handle: u64) -> Result<(), GaveUp> {
    let (plan, activate) = plan();
    let said = match cx.ask(&at(app, handle), plan).await {
        Ok(mut got) => format!("{:?}", got.get(activate)),
        Err(why) => format!("{why:?}"),
    };
    cx.say(said);
    Ok(())
}

/// Has the application read where the caret of the focus is, which
/// [`Rig::focus_app`] committed.
pub(super) async fn baseline(cx: &mut Cx) -> CoreRef<Baseline> {
    let focus = cx
        .read(|core| core.focus().node())
        .expect("a focus is committed");
    let mut question = focus.plan();
    let caret = question
        .about_text(|subject| step::Caret {
            subject,
            char_offset: false,
        })
        .expect("the focus has a text");
    let mut found = cx.ask_focus(question).await.expect("answered");
    found.get(caret).expect("read").held
}

/// Its answer.
pub(super) fn caret_read() -> Outcome<Results> {
    let caret = ReaderCaretAt {
        caret: fixtures::sent(1, 1),
        selection: None,
        held: fixtures::sent(2, 1),
        offsets: None,
        char_offset: None,
    };
    answered(vec![StepOutcome::Done(Done::Caret(caret))])
}

/// A read of the caret of `subject`.
pub(super) const fn caret_step(
    subject: Subject<verbatim_protocol::peer::TextNodeRef>,
) -> step::Caret {
    step::Caret {
        subject,
        char_offset: false,
    }
}

/// Sends its key and asks one pass's read of the caret of the focus, and
/// says how that ended; `_from` is the read before the key.
pub(super) async fn watch(cx: &mut Cx, _from: CoreRef<Baseline>) {
    let said = match cx.send_caret_key() {
        Ok(()) => {
            let focus = cx
                .read(|core| core.focus().node())
                .expect("a focus is committed");
            let mut question = focus.plan();
            let caret = question
                .about_text(caret_step)
                .expect("the focus has a text");
            match cx.caret_pass(question).await {
                Ok(mut got) => format!("{:?}", got.get(caret).map(|_at| ())),
                Err(why) => format!("{why:?}"),
            }
        }
        Err(why) => format!("{why:?}"),
    };
    cx.say(said);
}

/// Reads where the caret is, and then watches it.
pub(super) async fn watches(mut cx: Cx) -> Result<(), GaveUp> {
    let from = baseline(&mut cx).await;
    watch(&mut cx, from).await;
    Ok(())
}

/// A caret key that the hook holds for `script`.
#[track_caller]
pub(super) fn caret_key<F: Future<Output = Result<(), GaveUp>> + 'static>(
    rig: &mut Rig,
    script: impl FnOnce(Cx) -> F + Send + 'static,
) -> Did {
    keys::press(rig, 1, Job::new("probe", script))
}

/// A press that no key is held for.
#[track_caller]
pub(super) fn unheld(rig: &mut Rig, job: Job) -> Did {
    let press = Press::new(KeySeq::new(9), None, rig.now, KeySpeech::Untouched, false);
    rig.step(Input::Pressed(press, Resolved::Runs(job.into())))
}

/// A probe that only says `text`.
pub(super) fn says(text: &'static str) -> Job {
    Job::new(text, move |mut cx: Cx| async move {
        cx.say(text);
        Ok(())
    })
}

/// The answer of the listener's first `Barrier`, once its desktop
/// registration is made.
pub(super) const fn registered() -> Reply {
    Reply::Idle
}

/// Why each request a cancel names was cancelled.
pub(super) fn reasons(cancel: &verbatim_protocol::peer::Cancel) -> String {
    let reasons = cancel.cancelled.iter().map(|(_, reason)| reason);
    let reasons: Vec<_> = reasons.map(|it| format!("{it:?}")).collect();
    reasons.join(" ")
}

/// The runs a listener is to watch, as a test names them.
pub(super) fn watched(runs: &NonEmpty<ProcessRun>) -> String {
    let runs = runs.iter();
    let runs = runs.map(|run| format!("{} created {}", run.pid.get(), run.created));
    runs.collect::<Vec<_>>().join(", ")
}
