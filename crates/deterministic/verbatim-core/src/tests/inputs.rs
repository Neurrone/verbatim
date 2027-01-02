//! What a test gives the reducer: the readers' tells and answers, and the
//! controls they are about.

use std::sync::mpsc::channel;

use verbatim_model::objects::{HeldIds, MsaaIds, Probe, ProviderAnswer};
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{CallerUtteranceId, SpeechMark, UtteranceId, WindowHandle};
use verbatim_protocol::peer::batch::{Done, ReaderCaretAt, Results, StepOutcome, Subject, Vitals};
use verbatim_protocol::peer::walk_answers::{ReaderCrossingWalkEnd, ReaderPathAnswer};
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{
    Baseline, CoreRef, EventKind, FromListener, Id, ListenerTell, NoAnswer, NodeWindow, Outcome,
    PeerGeneration, ProcessKey, ProcessRun, PropertyRead, PropertyReads, ReaderChecked,
    ReaderDesktopElement, ReaderMsaaNodeRef, ReaderNodeRef, ReaderOutpostTell, ReaderRef, Reading,
    RequestNumber, Time, fixtures, step,
};
use verbatim_protocol::speech::{SpeechAnswer, SpeechProgress};
use verbatim_rule_types::RulesGeneration;

use super::effects::{Reply, Said, at, plan};
use super::rig::{Did, Rig, stray};
use super::{APP, child_of, keys};
use crate::features::{CandidateRead, DescriptionRead, NameRead, StatesRead, ValueRead};
use crate::machinery::commands_and_events::pump::PUMP_MAX_DELAY;
use crate::probe::{Focused, Job};
use crate::{AppOutpost, Cx, Decision, GaveUp, InUse, Input, LaunchTicket, Peer};

/// Speech's end of Core's utterance `utterance`.
pub(super) fn utterance_ended(utterance: u64) -> Input {
    let utterance = cores(utterance);
    Input::Speech(SpeechAnswer::Spoke(SpeechProgress::Ended { utterance }))
}

/// Playback's reaching, at `reached`, of `mark` in Core's utterance `utterance`.
pub(super) fn mark_reached(utterance: u64, mark: SpeechMark, reached: Time) -> Input {
    let utterance = cores(utterance);
    Input::Speech(SpeechAnswer::Spoke(SpeechProgress::Mark {
        utterance,
        mark,
        reached,
    }))
}

/// Core's utterance `id`.
fn cores(id: u64) -> CallerUtteranceId {
    UtteranceId(id).caller().expect("one of Core's")
}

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

    /// The same, which the listener told before as `first`: a newer event of
    /// that element, kept as another token.
    #[track_caller]
    pub(super) fn tell_again(&mut self, kind: EventKind, token: u64, first: u64) -> Did {
        let mut told = fixtures::tell(kind, token);
        let ListenerTell::Uia { tell, .. } = &mut told else {
            panic!("{kind:?} is of no element that merges")
        };
        let ReaderDesktopElement::Element { runtime_id, .. } = &mut tell.element else {
            unreachable!("the fixture keeps its element")
        };
        *runtime_id = fixtures::told(first).runtime_id().clone();
        self.heard(told)
    }

    /// The shell answers the acceptance work last begun with the facts of
    /// `windows`, each found.
    #[track_caller]
    pub(super) fn accepts(&mut self, windows: impl IntoIterator<Item = Box<WindowFacts>>) -> Did {
        let work = self.work.expect("a work was begun");
        let reads = windows.into_iter().map(|facts| {
            let handle = facts.window.handle;
            let program = crate::tests::rig::named(ProcessKey::Run(fixtures::RUN));
            (handle, crate::tests::rig::found(facts, program))
        });
        let done = crate::WorkDone::Acceptance(reads.collect());
        self.step(Input::worked(work, Ok(done)))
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
        let tell = Box::new(tell);
        self.tells(FromListener::Event {
            rules: RulesGeneration::FIRST,
            tell,
        })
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

    /// The requests sent to `peer`'s generation now serving, in order.
    pub(super) fn asked_of(&self, peer: impl Into<Peer>) -> Vec<RequestNumber> {
        let generation = self.reducer.serving(peer.into());
        let asked = self.asked.iter().filter(|(to, _)| Some(*to) == generation);
        asked.map(|(_, number)| *number).collect()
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

    /// Window 1, with no node found, is committed as the focus.
    pub(super) fn commits_window(&mut self) -> Did {
        self.change(|core| core.commit_focus_fixture(None, fixtures::window(1)))
    }

    /// Has Core's shell run `app`'s outpost, ready at once: opened, launched
    /// and assigned its program, or given an outpost of the pool, which is
    /// replaced.
    #[track_caller]
    pub(super) fn up(&mut self, app: AppOutpost) {
        self.knows(app);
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
        self.knows(app);
        self.does(move |cx| cx.serve(app.peer()))
    }

    /// Core knows `app`'s program, as from a read before that a test of its
    /// outpost need not make.
    pub(super) fn knows(&mut self, app: AppOutpost) {
        let program = crate::tests::rig::named(ProcessKey::Run(app.run()));
        self.reducer.knows(&program);
    }

    /// `app`'s outpost closes its pipe and exits, and its next one is launched,
    /// all of it logged, with the end of the focus's watch where that detached a
    /// focus whose node was found: what else Core did as the pipe closed.
    #[track_caller]
    pub(super) fn outpost_ends(&mut self, app: AppOutpost) -> Did {
        let outpost = self.generation(app);
        let found = self.reducer.core().focus().node().is_some();
        let mut did = self.step(Input::PipeEnded(outpost));
        let unwatched = found && self.reducer.core().focus().detached();
        assert_eq!(did.lines.first().map(String::as_str), Some("close gone"));
        did.lines.remove(0);
        let program = app.run().pid;
        let launched = [format!("open {program}"), "launch Outpost".to_owned()];
        assert_eq!(self.pass(std::time::Duration::ZERO), launched);
        let mut logged = self.decided();
        let ended = self
            .lines(&[Decision::Ended(app.peer(), outpost)])
            .remove(0);
        if unwatched {
            let watch = logged.remove(1);
            let of = ended.replacen("ended", "of", 1);
            let end = format!(" {of} ended Unanswered(ReaderEnded)");
            assert!(
                watch.starts_with("watch by request ") && watch.ends_with(&end),
                "{watch}"
            );
        }
        let exited = ended.replacen("ended", "exited", 1);
        assert_eq!(logged, [ended, format!("{exited} Deliberate(PipeClosed)")]);
        let ends = [format!("{program} Deliberate(PipeClosed)")];
        assert_eq!(self.ended(), ends);
        did
    }

    /// The outpost launched after [`Self::outpost_ends`] is up and serves `app`:
    /// what else Core did.
    #[track_caller]
    pub(super) fn outpost_runs_again(&mut self, app: AppOutpost) -> Did {
        let mut did = self.ready(app);
        let assigned = format!("assign {}", app.run().pid);
        assert_eq!(did.lines.first(), Some(&assigned));
        did.lines.remove(0);
        did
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
        self.child_runs(ticket.expect("its launch is held"))
    }

    /// Core's shell says the child of `ticket` runs: the one place that gives
    /// a launch's pipe the rig's [`stray`].
    pub(super) fn child_runs(&self, ticket: LaunchTicket) -> Input {
        let child = child_of(
            self.served(ticket.generation())
                .unwrap_or(Peer::UnassignedOutpost),
        );
        Input::Launched(ticket.launched(stray), child)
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

pub(crate) use crate::sim::entered;
pub(super) use crate::sim::{
    NodeRead, answered, answers, control_of, focus_of, has, identified, runtime, walk,
};

/// This file, where the rig's jobs, such as [`ask`], wait.
pub(super) const RIG_FILE: &str = file!();

/// A failed call's failure, as a reader answers a timed-out call.
pub(super) const TIMED_OUT: verbatim_protocol::peer::Failure =
    verbatim_protocol::peer::Failure::Call(verbatim_protocol::peer::AppFailure::TimedOut);

/// The same in window `window`, with the runtime id `[42, number]` and no
/// other value.
pub(super) fn control(number: u64, window: u64) -> NodeRead {
    identified(number, window, control_of(number, []))
}

/// `read` as a read of the program's focus answers it: its node and
/// identity, no property.
pub(super) fn as_found(mut read: NodeRead) -> NodeRead {
    let identity = |id: PropertyId| matches!(id, PropertyId::RuntimeId | PropertyId::MsaaAddress);
    read.values.0.retain(|answer| identity(answer.id));
    read
}

/// The one request a committed edit field's text is read with: its caret,
/// its selection's text and its caret's line.
pub(super) const FOCUS_TEXT: &str = "ask 40 Caret ReadRange ReadTextWithFormatting";

/// The same of a classic edit control, whose messages give no formatting.
pub(super) const CLASSIC_TEXT: &str = "ask 40 Caret ReadRange ReadText";

/// The application answers [`FOCUS_TEXT`]: no selection, and the caret's
/// line `text`.
#[track_caller]
pub(super) fn text_read(rig: &mut Rig, text: &str) -> Did {
    text_answered(rig, super::settings::spoken(text))
}

/// The application answers [`FOCUS_TEXT`] or [`CLASSIC_TEXT`]: no selection, and
/// `line` for the caret's line.
#[track_caller]
fn text_answered(rig: &mut Rig, line: StepOutcome) -> Did {
    let range = verbatim_protocol::peer::batch::RangeText {
        text: String::new(),
        truncated: false,
        characters: 0,
        padded: None,
    };
    let steps = [
        super::settings::caret(),
        StepOutcome::Done(Done::ReadRange(range)),
        line,
    ];
    rig.answer(APP, answered(steps))
}

/// `did`, a commit's, with its edit field's text read, when it asked for
/// it, answered as the caret's line `text`.
#[track_caller]
pub(super) fn with_text_read(rig: &mut Rig, mut did: Did, text: &str) -> Vec<String> {
    let mut lines = std::mem::take(&mut did.lines);
    let line = match lines.last().map(String::as_str) {
        Some(FOCUS_TEXT) => Some(super::settings::spoken(text)),
        Some(CLASSIC_TEXT) => Some(super::settings::line(text)),
        _ => None,
    };
    if let Some(line) = line {
        lines.pop();
        let mut read = text_answered(rig, line);
        lines.append(&mut read.lines);
    }
    lines
}

/// The answer of a commit's read of a focus, `read`.
pub(super) const fn committed_read(read: NodeRead) -> Done {
    Done::Read(read)
}

/// `read` as of the MSAA object `ids`: an MSAA node with its address,
/// holding the child the event named, in place of one read as none. Its runtime id, which a reader does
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
    read.values
        .0
        .retain(|each| each.id != PropertyId::MsaaAddress);
    read.values.0.push(PropertyRead {
        id: PropertyId::MsaaAddress,
        value: Ok(Some(PropertyValue::MsaaAddress(held))),
    });
    read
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
/// `token`.
pub(super) fn follow_change(kind: EventKind, token: u64) -> ReaderOutpostTell {
    let (property, _) = CHANGES
        .into_iter()
        .find(|(_, named)| *named == kind)
        .expect("a property's change");
    fixtures::followed(fixtures::changed(property), token)
}

/// What the application answers a change's read of the focus, control 1, of
/// the property `id` that changed: `value`, its role beside its states, and
/// nothing else.
pub(super) fn change_read(rig: &Rig, id: PropertyId, value: Reading) -> Outcome<Results> {
    let given = [PropertyRead { id, value }];
    let read = if id == PropertyId::Name {
        answers::<NameRead>(given)
    } else if id == PropertyId::Value {
        answers::<ValueRead>(given)
    } else if id == PropertyId::States {
        answers::<StatesRead>(given.into_iter().chain([role_held(rig, 0)]))
    } else {
        answers::<DescriptionRead>(given)
    };
    answered([StepOutcome::Done(Done::Read(identified(1, 1, read)))])
}

/// The role that Core holds of the focus, or of the ancestor at `place` from 1
/// for the nearest: what a control whose role did not change answers.
pub(super) fn role_held(rig: &Rig, place: usize) -> PropertyRead {
    let core = rig.reducer.core();
    let reads = core.focus().reads();
    let role = reads[place].role().expect("a role read").copied();
    PropertyRead {
        id: PropertyId::Role,
        value: Ok(role.map(PropertyValue::Role)),
    }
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
    use crate::machinery::commands_and_events::event::Said;
    use verbatim_protocol::peer::FollowedEvent;
    let Said::UiaFollowed(FollowedEvent::PropertyChanged(change)) = item.said() else {
        return item.kind();
    };
    let id = change.id();
    CHANGES
        .into_iter()
        .find(|(property, _)| *property == id)
        .map_or_else(|| item.kind(), |(_, named)| named)
}

/// The listener tells of a focus on control `number` in window `window`.
#[track_caller]
pub(super) fn focuses(rig: &mut Rig, number: u64, window: u64) -> Did {
    let tell = focus_tell(number, window, None);
    rig.heard(tell)
}

/// What the listener's check found of a focus: the element of `kept`
/// still focused or not, and the keyboard focus `keyboard_focus`.
pub(super) fn checked_with(
    kept: Vec<(u64, Result<bool, NoAnswer>)>,
    keyboard_focus: Option<Result<bool, NoAnswer>>,
) -> ReaderChecked {
    let kept = kept.into_iter();
    ReaderChecked {
        keyboard_focus,
        kept: kept
            .map(|(number, kept)| (fixtures::sent(number, 1), kept))
            .collect(),
        ..fixtures::checked()
    }
}

/// The listener answers the read of an event's element, control `number` in
/// window `window`, which has no parent.
#[track_caller]
pub(super) fn hears_element(rig: &mut Rig, number: u64, window: u64) -> Did {
    rig.answer(Peer::Listener, event_read(control(number, window)))
}

/// The answer of the read of an event's element, `read`, which has no parent.
pub(super) fn event_read(read: NodeRead) -> Outcome<Results> {
    let parent = Done::PathFrom(ReaderPathAnswer::Missed { at: 0 });
    answered([Done::Read(read), parent].map(StepOutcome::Done))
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
    let steps = vec![StepOutcome::Done(Done::Read(crate::sim::found(
        number, window,
    )))];
    rig.answer(APP, answered(steps))
}

/// The application answers a reattach's find as [`finds`] does, with what the rules
/// on a focus are judged by and no text read: a reattach speaks nothing.
#[track_caller]
pub(super) fn refinds(rig: &mut Rig, number: u64, window: u64) -> Did {
    let mut read = identified(number, window, answers::<CandidateRead>([]));
    read.node = fixtures::node(number.saturating_add(100), window);
    rig.answer(APP, answered([StepOutcome::Done(Done::Read(read))]))
}

/// A focus on control `number` in window 1, its walk given `ancestors` up to
/// `end`, and the application reporting control `focused`, which it answers as
/// the element of the focus's window too when that is asked for: what Core did.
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
    // One with an ancestor, in the same window here, has no window of its own.
    let own = ancestors.is_empty() && end == ReaderCrossingWalkEnd::Exhausted;
    if focused != number && own {
        did.push(finds(rig, focused, 1));
    }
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
    let mut found = cx.ask_node(question).await.expect("answered");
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
    rig.step(crate::sim::unheld(job, rig.now))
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
pub(super) fn watched(run: ProcessRun) -> String {
    format!("{} created {}", run.pid.get(), run.created)
}

/// `read` with the properties `ids` alone, and those of its identity, which
/// every read asks: what a change's read answers.
pub(super) fn with_only(mut read: NodeRead, ids: &[PropertyId]) -> NodeRead {
    let identity = [
        PropertyId::RuntimeId,
        PropertyId::MsaaAddress,
        PropertyId::Ia2UniqueId,
    ];
    let asked = |id| ids.contains(&id) || identity.contains(&id);
    read.values.0.retain(|value| asked(value.id));
    read
}
