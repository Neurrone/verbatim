//! What the readers tell: each event judged, and queued or refused.

use std::sync::Arc;

use verbatim_model::synth::{RunningSynth, SynthId};
use verbatim_model::{Phrase, SegmentContent, TraceId};
use verbatim_protocol::cause::{Began, Cause, Check};
use verbatim_protocol::peer::batch::{MOST_ABANDONED, Malformed};
use verbatim_protocol::peer::{
    Answer, EventKind, FromListener, FromOutpost, IntoCore, ListenerTell, PeerGeneration,
    ProcessKey, ProcessRun, ReaderOutpostTell, RequestNumber, ToListener, WinEvent, WinEventTell,
};
use verbatim_protocol::speech::{SpeechAnswer, SpeechProgress};

use super::decisions::{Decision, Defect, Refusal};
use super::requests::NotTaken;
use super::{SILENT_FOR, Shared};
use crate::features::Job;
use crate::machinery::commands_and_events::acceptance::Background;
use crate::machinery::commands_and_events::event::{Event, SourceEvent};
use crate::machinery::commands_and_events::event_judging;
use crate::machinery::commands_and_events::events as lists;
use crate::machinery::commands_and_events::job_kinds::{Facts, JobKind, Kind, Teller};
use crate::machinery::commands_and_events::message;
use crate::machinery::commands_and_events::msaa_events::ordered_win_event_limiter::Heard;
use crate::machinery::commands_and_events::pump::{PUMP_MAX_DELAY, Unsorted};
use crate::machinery::commands_and_events::uia_events::{self, UiaDesktopEvent, UiaFocus};
use crate::machinery::focus::last_queued_focus::Joining;
use crate::machinery::focus::{self, RetakenAfter};
use crate::machinery::jobs::queue::{self, Arrival, Awaiting};
use crate::machinery::jobs::tickets::{Awaited, Timed, after};
use crate::machinery::processes::links::{Peer, ToChild};
use crate::machinery::requests::{Halt, Pair, Replied, Reply};
use crate::machinery::settings_apps_and_rules::applications;
use crate::machinery::settings_apps_and_rules::rules::Generation;
use crate::machinery::settings_apps_and_rules::rules::reload::Changed;
use crate::machinery::settings_apps_and_rules::settings::ReportBackgroundProgressBars;
use crate::machinery::settings_apps_and_rules::settings::speech::{self, SpeechSettings};
use verbatim_jobs::Urgency;

impl Shared {
    /// Takes a message of the listener's: an answer, or what it tells
    /// whatever it is asked, from its launch on.
    pub(super) fn listener_said(&mut self, from: PeerGeneration, message: FromListener) {
        let of = match &message {
            FromListener::Answer(answer) => Some(answer.number),
            FromListener::Event { .. } | FromListener::Process(_) | FromListener::RulesInUse(_) => {
                None
            }
        };
        if self.taken(from, Pair::Listener, of).is_err() {
            return;
        }
        match message {
            FromListener::Answer(answer) => self.run_answered(from, answer),
            FromListener::Event { rules, tell } => {
                if let Some(rules) = self.core.rules.held(rules) {
                    let rules = Arc::clone(rules);
                    self.listener_event(from, *tell, rules);
                } else {
                    // Its rules are not known, so nothing can judge it.
                    let why = Decision::Malformed(from, Some(Malformed::Generation));
                    self.log_of(tell.stamp().trace, why);
                }
            }
            FromListener::RulesInUse(used) => {
                let changed = self.rules_in_use(from, used);
                self.rules_changed(changed);
            }
            FromListener::Process(key) => {
                let made = applications::Job(applications::Told::Started(key));
                self.queue(made.into());
            }
        }
    }

    /// A watched run exited: its record is dropped in turn, the answers
    /// withdrawn for it are forgotten, the listener is told, whose pipe is
    /// open, so that it drops its record of the run, and its outpost ends.
    pub(super) fn run_exited(&mut self, run: ProcessRun) {
        let key = ProcessKey::Run(run);
        let dropped = applications::Job(applications::Told::Exited(key));
        self.queue(dropped.into());
        for (_, up) in self.core.links.all_up() {
            up.program_gone(key);
        }
        // A listener ending has its requests answered by its end, and one
        // not launched yet holds no record.
        if let Some(generation) = self.core.links.serving(Peer::Listener)
            && let Some((_, _, open)) = self.core.links.sending(generation)
        {
            let exited = ToChild::Listener(ToListener::Exited(run));
            open.send(&mut self.effects, exited, None);
        }
        self.program_exited(run);
    }

    /// Takes a message of an outpost's: an answer, or an event of a follow.
    pub(super) fn outpost_said(&mut self, from: PeerGeneration, message: FromOutpost) {
        let of = match &message {
            FromOutpost::Answer(answer) => answer.number,
            FromOutpost::Event { follow, .. } => *follow,
        };
        if self.taken(from, Pair::Assigned, Some(of)).is_err() {
            return;
        }
        match message {
            FromOutpost::Answer(answer) => self.run_answered(from, answer),
            FromOutpost::Event { follow, tell } => {
                self.followed(from, follow, *tell);
            }
        }
    }

    /// Ends the request `answer` names, which is out to `from`, as `from`
    /// answered it.
    fn run_answered<R: Into<Replied>>(&mut self, from: PeerGeneration, answer: Answer<R>) {
        let (number, spent) = (answer.number, answer.spent);
        let outcome = answer.outcome.map(Into::into);
        let linked = self.core.links.linked(from);
        if let Some(ended) = linked.and_then(|run| run.answered(number, spent, outcome)) {
            self.ended(ended);
        }
    }

    /// Whether a message of `pair`'s from `from`, of the request `of` if it
    /// names one, is taken. An ending child's frames are dropped unparsed, since its requests are
    /// ended; a message of another pair's than its child's, or naming a
    /// request a starting child was never sent, is malformed.
    fn taken(
        &mut self,
        from: PeerGeneration,
        pair: Pair,
        of: Option<RequestNumber>,
    ) -> Result<(), NotTaken> {
        let Some((peer, child)) = self.core.links.child(from) else {
            // Its generation was judged dead, and its pipe closed.
            if let Some(number) = of {
                self.log_own(Decision::Late(number));
            }
            return Err(NotTaken);
        };
        if child.ending() {
            return Err(NotTaken);
        }
        // An outpost writes one message set in either of its states.
        let wrote = match peer {
            Peer::Listener => Pair::Listener,
            Peer::Outpost(_) | Peer::UnassignedOutpost => Pair::Assigned,
        };
        let Some(linked) = self.core.links.linked(from).filter(|_| wrote == pair) else {
            // One of another pair's, or of a child with no pipe yet, which
            // wrote nothing.
            self.log_own(Decision::Malformed(from, Some(Malformed::Kind)));
            return Err(NotTaken);
        };
        let Some(number) = of else {
            return Ok(());
        };
        if linked.has(number) {
            return Ok(());
        }
        // A starting child is asked only its first `Ping`, so any other
        // message about a request of its is malformed.
        if self.core.links.up(from).is_none() {
            self.log_own(Decision::Malformed(from, Some(Malformed::Kind)));
        } else {
            self.log_own(Decision::Late(number));
        }
        Err(NotTaken)
    }

    /// Judges a probed peer by how its `Ping` ended: a healthy answer keeps
    /// it, and brings a starting one up. Its `Ping` was of trace `trace`.
    pub(super) fn judge(&mut self, probed: PeerGeneration, trace: TraceId, reply: &Reply) {
        let at = after(self.core.now, SILENT_FOR);
        if self.core.links.linked(probed).is_none() {
            // Its end is what ended the probe.
            return;
        }
        match reply {
            Ok(Replied::Pong(vitals)) if vitals.abandoned < MOST_ABANDONED => {
                let heard = self.core.timers.at(at, Timed::Silent(probed));
                match self.core.links.up(probed) {
                    Some(up) => up.lives(heard),
                    None => self.ready(probed),
                }
            }
            Ok(Replied::Pong(_))
            | Err(Halt::Unanswered(_) | Halt::Refused | Halt::Ended | Halt::Withdrawn) => {
                self.kill(probed);
            }
            Ok(Replied::Steps(_) | Replied::Idle) => {
                self.log_of(trace, Decision::Malformed(probed, Some(Malformed::Kind)));
                self.kill(probed);
            }
        }
    }

    /// Ends a listener whose first `Barrier` was not answered `Idle`, as
    /// its desktop registration was not made.
    pub(super) fn registration_failed(
        &mut self,
        listener: PeerGeneration,
        trace: TraceId,
        reply: &Reply,
    ) {
        if self.core.links.up(listener).is_none() {
            // Its end is what ended the request.
            return;
        }
        if reply.is_ok() {
            self.log_of(trace, Decision::Malformed(listener, Some(Malformed::Kind)));
        }
        self.kill(listener);
    }

    /// Takes what speech told.
    pub(super) fn speech_told(&mut self, answer: SpeechAnswer) {
        match answer {
            SpeechAnswer::Spoke(progress) => self.speech_progress(&progress),
            SpeechAnswer::SpeechApplied { request, running } => {
                self.speech_applied(request, running);
            }
        }
    }

    /// Takes what speech reached.
    fn speech_progress(&mut self, progress: &SpeechProgress) {
        match *progress {
            SpeechProgress::Mark {
                utterance,
                mark,
                reached,
            } => {
                let utterance = utterance.id();
                let mut cause = None;
                while let Some((job, said)) = self.core.utterances.reached(utterance, mark) {
                    let cause =
                        *cause.get_or_insert_with(|| self.cause_joined(Began::Mark(reached), said));
                    self.result(Awaited::Utterance(utterance), job, cause);
                }
            }
            // The jobs of the marks it reached stay in the queue.
            SpeechProgress::Ended { utterance } => self.core.utterances.ended(utterance.id()),
        }
    }

    /// Takes the answer to `request`, that `running` runs: the first at once,
    /// since Core's readiness waits for it and no job turns on it, and a later
    /// one in its job's turn.
    fn speech_applied(&mut self, request: RequestNumber, running: RunningSynth) {
        match self.core.reducer.speech_settings {
            SpeechSettings::Starting { request: first, .. } if first == request => {}
            SpeechSettings::Starting { .. } => return self.log_own(Decision::Late(request)),
            SpeechSettings::Runs(_) | SpeechSettings::Switching(_) => {
                return self.queue(speech::Job { request, running }.into());
            }
        }
        let used = running.synthesizer.clone();
        self.speech_runs(running);
        let first = self.core.settings.first_synthesizer();
        if used != first {
            self.fell_back(first, used);
        }
    }

    /// Has it said that `used` speaks since `chosen` could not be started.
    fn fell_back(&mut self, chosen: SynthId, used: SynthId) {
        let said = Phrase::SynthesizerNotStarted { chosen, used };
        self.say_in_turn(SegmentContent::Phrase(said));
    }

    /// Has `said` said: owed to the first focus, whose commit cuts what was
    /// said before it, or once one is committed in the queue's turn.
    pub(in crate::machinery) fn say_in_turn(&mut self, said: SegmentContent) {
        if self.core.focus().focused().is_some() {
            self.queue(message::Job(said).into());
        } else {
            self.core.reducer.owed.push(said);
        }
    }

    /// Has each of `said` said in turn.
    pub(in crate::machinery) fn say_all_in_turn(&mut self, said: Vec<Phrase>) {
        for said in said {
            self.say_in_turn(SegmentContent::Phrase(said));
        }
    }

    /// Follows what the rules say they changed. Once the listener uses others the
    /// focus is read again, since a pair of events split across the change can have
    /// been refused by both sides, and that read has what is said said after the
    /// focus it finds, which would cut it off. Before the first registration is
    /// answered no event is taken, so there is none to read for, and a focus read
    /// then would keep the start from its own read. After a listener's end the next
    /// one's registration reads the focus.
    pub(in crate::machinery) fn rules_changed(&mut self, changed: Changed) {
        match changed {
            Changed::InUse(said) if !self.awaits_first_registration() => {
                self.queue(focus::Job::retake(RetakenAfter::Reload(said)).into());
            }
            Changed::InUse(said) | Changed::NotInUse(said) => self.say_all_in_turn(said),
        }
    }

    /// Queues the job of an event of the follow `follow`, a watch's.
    fn followed(&mut self, from: PeerGeneration, follow: RequestNumber, tell: ReaderOutpostTell) {
        // An outpost's event names no generation: it is of those in force.
        let rules = Arc::clone(self.core.rules.newest());
        let up = self.core.links.up(from);
        let watch = up.and_then(|up| up.watch(follow, tell.program()));
        let stamp = tell.stamp();
        let Some((watcher, mut holding)) = watch else {
            // Only a watch is a follow, whose events these are.
            self.log_of(
                stamp.trace,
                Decision::Malformed(from, Some(Malformed::Kind)),
            );
            return;
        };
        let kind = Kind::of_event(Teller::Follow(follow), tell.kind(), tell.merge_key());
        let tell = tell.into_core(&mut holding);
        let broke = uia_events::broke_finding_window(&tell);
        let job = watcher.job(tell, rules);
        if broke {
            self.log_of(stamp.trace, Decision::Defect(Defect::FollowedWindow));
        }
        match job {
            Ok(Some(job)) => {
                let cause = self.told_cause(stamp, Check::Unchecked);
                self.arrive(Arrival {
                    kind,
                    job,
                    awaits: Awaiting::Result(Awaited::Request(follow)),
                    cause,
                });
            }
            Ok(None) => self.log_of(stamp.trace, Decision::Untaken(follow)),
            Err(why) => self.log_of(stamp.trace, why),
        }
    }

    /// Queues the job of an event the listener told: a `WinEvent` into the
    /// unsorted events, which the drain judges; a UI Automation event as the
    /// arrival judges it. The listener judged it by `rules`, which it holds
    /// from here on.
    fn listener_event(&mut self, from: PeerGeneration, tell: ListenerTell, rules: Arc<Generation>) {
        let teller = Teller::Listener(from);
        let background = if self.core.setting::<ReportBackgroundProgressBars>() {
            Background::Reported
        } else {
            Background::NotReported
        };
        match tell {
            ListenerTell::WinEvent(tell) => self.win_event(from, tell, rules),
            ListenerTell::UiaFocus(tell) => {
                let Some(tell) = self.turned(from, (tell.process, tell.stamp.trace), tell) else {
                    return;
                };
                if tell.checked.kept.several()
                    && let Some(linked) = self.core.links.linked(from)
                {
                    linked.asks_stale();
                }
                self.core.verdicts.write(tell.checked.probe, self.core.now);
                let check = Check::Checked(tell.checked.worked);
                let cause = self.told_cause(tell.stamp, check);
                let trace = cause.trace();
                let (focus, checked) = match UiaFocus::told(tell) {
                    Ok(told) => told,
                    Err(why) => {
                        self.core.queue.last_focus.not_joined(&why);
                        return self.log_of(trace, why);
                    }
                };
                let joining = Joining::Arrived {
                    focus,
                    checked,
                    rules,
                    background,
                };
                if let Err(why) = self.join_focus(joining, cause) {
                    self.log_of(trace, why);
                }
            }
            ListenerTell::Uia { tell, checked } => {
                let kind = Kind::of_event(teller, tell.event.kind(), tell.merge_key());
                let Some(tell) = self.turned(from, (tell.process, tell.stamp.trace), tell) else {
                    return;
                };
                self.core.verdicts.write(checked.probe, self.core.now);
                let check = Check::Checked(checked.worked);
                let cause = self.told_cause(tell.stamp, check);
                let event = UiaDesktopEvent::in_window(tell);
                self.uia_heard((kind, cause), event, rules, background);
            }
            ListenerTell::UiaInNoWindow(tell) => {
                let kind = Kind::of_event(teller, tell.event.kind(), tell.merge_key());
                let cause = self.told_cause(tell.stamp, Check::Checked(tell.worked));
                let event = UiaDesktopEvent::in_no_window(tell);
                self.uia_heard((kind, cause), event, rules, background);
            }
            ListenerTell::Hung(tell) => {
                let cause = self.told_cause(tell.stamp, Check::Unchecked);
                let kind = Kind::of_event(teller, EventKind::HungWindow, tell.merge_key());
                let event = Event::new(uia_events::hung(tell), rules);
                self.arrive(Arrival {
                    kind,
                    job: lists::Job::new(event).into(),
                    awaits: Awaiting::Nothing,
                    cause,
                });
            }
        }
    }

    /// Queues the job of `event`, the listener's UI Automation event, as the gate takes it,
    /// or logs why it does not, or why its message made none.
    fn uia_heard(
        &mut self,
        (kind, cause): (Kind, Cause),
        event: Result<UiaDesktopEvent, Decision>,
        rules: Arc<Generation>,
        background: Background,
    ) {
        let mut did = Vec::new();
        let judged = event.and_then(|event| {
            let from = event_judging::uia_event(&event, &rules, background, &mut did)?;
            Ok(SourceEvent::UiaDesktop(event, from))
        });
        for did in did {
            self.log_of(cause.trace(), did);
        }
        let event = match judged {
            Ok(event) => event,
            Err(why) => return self.log_of(cause.trace(), why),
        };
        let event = Event::new(event, rules);
        self.arrive(Arrival {
            kind,
            job: lists::Job::new(event).into(),
            awaits: Awaiting::Nothing,
            cause,
        });
    }

    /// What `message`, a tell of `from`'s about the program `program` on the
    /// trace `trace`, is to Core, its references held.
    fn turned<M: IntoCore>(
        &mut self,
        from: PeerGeneration,
        (program, trace): (ProcessKey, TraceId),
        message: M,
    ) -> Option<M::Core> {
        let Some(linked) = self.core.links.linked(from) else {
            self.log_of(trace, Decision::Defect(Defect::NoLink(from)));
            return None;
        };
        Some(message.into_core(&mut linked.holding(Some(program))))
    }

    /// Takes a `WinEvent` the listener's hook told: into the unsorted
    /// events, which the drain judges, but for a destroy, which Core keeps
    /// nothing for, and any that comes before the first registration is answered
    /// ([`Self::awaits_first_registration`]).
    fn win_event(&mut self, from: PeerGeneration, tell: WinEventTell, rules: Arc<Generation>) {
        let cause = self.told_cause(tell.stamp, Check::Unchecked);
        let trace = cause.trace();
        let kind = tell.event.kind();
        if kind == EventKind::Destroy {
            return self.log_of(trace, Decision::Refused(Refusal::Destroy));
        }
        if let WinEvent::DesktopSwitch {
            input_desktop_open: false,
        } = tell.event
        {
            // The keys held were not for the desktop in front.
            self.core.keys.switched_away();
        }
        if self.awaits_first_registration() {
            return self.log_of(trace, Decision::Refused(Refusal::Unregistered));
        }
        let asks = Facts::of(kind).job.urgency();
        let core = &mut self.core;
        let at = after(core.now, PUMP_MAX_DELAY);
        let timer = || core.timers.at(at, Timed::Pump);
        let heard = Heard::new(tell, rules, cause);
        let add = |unsorted| Unsorted::with(unsorted, from, heard);
        let added = self
            .jobs
            .ask_pump_for(&mut core.queue.order, asks, timer, add);
        if added.menu_bar() {
            self.log_of(trace, Decision::Refused(Refusal::MenuBar));
        }
        if added.lost() {
            self.log_of(trace, Decision::Defect(Defect::LimiterLost));
        }
        for older in added.into_replaced() {
            self.log_of(older.trace(), Decision::Replaced(Teller::Listener(from)));
        }
    }

    /// Queues `job`, a result of `of`, on the trace of `cause`.
    pub(super) fn result(&mut self, of: Awaited, job: Job, cause: Cause) {
        self.arrive(Arrival {
            kind: Kind::Other,
            job,
            awaits: Awaiting::Result(of),
            cause,
        });
    }

    /// Queues `arrival`, and drops the jobs it replaces, each logged on its
    /// own trace.
    pub(in crate::machinery) fn arrive(&mut self, arrival: Arrival) {
        // An event asks as its job says ([`JobKind::urgency`]), and a key at
        // once (`inputCore.py` 583 to 604); so does Core's own bookkeeping of
        // its peers, which stands for work NVDA does in place (Claude,
        // 2026-12-10); any other entry within the pump's delay.
        let asks = match arrival.kind {
            Kind::Command => Urgency::Now,
            Kind::Focus => JobKind::Focus.urgency(),
            Kind::Other if arrival.job.is_bookkeeping() => Urgency::Now,
            Kind::Event(_, event, _) => Facts::of(event).job.urgency(),
            Kind::Other => Urgency::Delayed,
        };
        self.arrive_asking(asks, arrival);
    }

    /// Queues `arrival` as [`Shared::arrive`] does, asking for a pump as
    /// `asks` says.
    pub(in crate::machinery) fn arrive_asking(&mut self, asks: Urgency, arrival: Arrival) {
        self.ask_pump(asks);
        let teller = match arrival.kind {
            Kind::Event(teller, ..) => Some(teller),
            // It replaces none.
            Kind::Command | Kind::Focus | Kind::Other => None,
        };
        let waiting = self.core.queue.waiting(arrival, self.core.now);
        let replaced = queue::join(&mut self.jobs, &mut self.core.queue, waiting);
        if let Some(teller) = teller {
            for trace in replaced {
                self.log_of(trace, Decision::Replaced(teller));
            }
        }
    }

    /// Queues `job`, a desktop switch the drain chose, ahead of every
    /// waiting entry, where NVDA handles it inside its drain: it runs in
    /// the round that runs, and asks for no pump.
    pub(in crate::machinery) fn arrive_front(&mut self, job: Job, cause: Cause) {
        let arrival = Arrival {
            kind: Kind::Focus,
            job,
            awaits: Awaiting::Nothing,
            cause,
        };
        let waiting = self.core.queue.waiting(arrival, self.core.now);
        self.jobs.join_first(&mut self.core.queue.order, waiting);
    }

    /// Asks for a pump, as `asks` says, NVDA's `requestPump`.
    pub(in crate::machinery) fn ask_pump(&mut self, asks: Urgency) {
        let core = &mut self.core;
        let at = after(core.now, PUMP_MAX_DELAY);
        let timer = || core.timers.at(at, Timed::Pump);
        self.jobs.ask_pump(&mut core.queue.order, asks, timer);
    }
}
