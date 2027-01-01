//! The timers, and what jobs do at once: speak, queue, sleep, send a key, watch
//! and call.

use std::panic::Location;
use std::sync::mpsc::Sender;
use std::time::Duration;

use verbatim_model::objects::FollowGroup;
use verbatim_model::{HANDLING_DEADLINE, KeySeq, TraceId, UtteranceId};
use verbatim_protocol::cause::Began;
use verbatim_protocol::peer::plan::Prepared;
use verbatim_protocol::peer::{
    Cancel, CancelReason, Follow, ListenerAsk, NodeRef, PeerGeneration, ServedBy, Unanswered,
    WINDOW,
};
use verbatim_protocol::speech::SpeechAsk;

use super::decisions::{Decision, Defect, NotKept};
use super::inputs::{Effect, Saying};
use super::requests::tell_held;
use super::{PROBED_FOR, Shared};
use crate::features::Job;
use crate::machinery::commands_and_events::commands::Chord;
use crate::machinery::commands_and_events::job_kinds::Kind;
use crate::machinery::commands_and_events::keys::KeyState;
use crate::machinery::commands_and_events::speech::{Marked, Speech};
use crate::machinery::focus::{AncestorNode, AncestryEntry, FocusHandle, Subject};
use crate::machinery::jobs::failure::NeverSent;
use crate::machinery::jobs::queue::{Arrival, Awaiting, SharedTurn, Turn, Waits};
use crate::machinery::jobs::tickets::{Awaited, Notice, Ticket, Timed, TimerNumber, after};
use crate::machinery::processes::links::{Life, Owner, Pair, Paired, Posed, Watcher};
use crate::machinery::processes::question_subject::Thing;

impl Shared {
    // Timers and dropped tickets.

    pub(super) fn fired(&mut self, by: TimerNumber, timed: Timed) {
        match timed {
            Timed::Job(job, asked) => {
                let cause = self.cause_joined(Began::Core(self.core.now), asked);
                self.result(Awaited::Timer(by), job, cause);
            }
            Timed::Request(number) => {
                let why = Unanswered::NotResponding.into();
                self.withdraw(number, CancelReason::Withdrawn, why);
            }
            // Its timer is its link's, which only a child up holds.
            Timed::Silent(generation) => {
                if let Some(pair) = self.core.links.pair(generation) {
                    let at = after(self.core.now, PROBED_FOR);
                    let owner = Owner::Ping(generation);
                    let ping = self.post_own(generation, pair.ping(), owner, Some(at));
                    if let Some(up) = self.core.links.up(generation) {
                        up.life = Life::Probed(ping);
                    }
                }
            }
            Timed::Key(key) => self.let_go(key),
            // Its timer is its starting state's, so the child is starting.
            Timed::Start(generation) => self.close(generation, Unanswered::ReaderEnded),
            Timed::Ending(generation) => self.ending_due(generation),
            Timed::Check => self.ask_check(),
            Timed::Idle(key) => self.idle_due(key),
            Timed::Sleep => self.slept(by),
            Timed::Direct => {
                let cause = self.own_cause();
                if let Some(asked) = self.core.queue.direct_due(by, cause, self.core.now) {
                    self.log_of(cause.trace(), Decision::Joined(vec![asked]));
                }
            }
            Timed::Pump => self.core.queue.pump_due(by),
            Timed::Reminder => self.effects.push(Effect::Reminded),
        }
    }

    /// The sleep of timer `by` ended: the front job, which sleeps on it, can
    /// go on, its chain of requests ended, as another kind of wait ends it.
    fn slept(&mut self, by: TimerNumber) {
        let now = self.core.now;
        let woken = self.jobs.front().and_then(|front| {
            let mut turn = front.turn.borrow_mut();
            let (slept_at, wake) = turn.run.waits.take_sleep(by)?;
            let counted = turn.slept(slept_at, now);
            Some((wake, turn.trace(), counted))
        });
        match woken {
            Some((wake, trace, counted)) => {
                // The job waits at its sleep, holding the receiver.
                let _ = wake.send(());
                self.spoiled(trace, counted);
            }
            // Only the front holds a sleep's timer, and dropping it cancels
            // the timer before any fires.
            None => self.log_own(Decision::Defect(Defect::StraySleep)),
        }
    }

    pub(in crate::machinery) fn take_notices(&mut self) {
        while let Ok(notice) = self.notices.try_recv() {
            match notice {
                Notice::Due(timer) => self.core.timers.cancel(timer),
                Notice::Key(key) => self.let_go(key),
                Notice::Ticket(of) => self.unwanted(of),
                Notice::Misread(number) => self.log_own(Decision::Defect(Defect::Misread(number))),
            }
        }
    }

    /// The ticket of `of` was dropped: what is to come is cancelled, and what
    /// has come leaves the queue.
    fn unwanted(&mut self, of: Awaited) {
        match of {
            Awaited::Request(number) => {
                if let Some((out, sent_to)) = self.core.links.take(number) {
                    self.cancel(&out, number, sent_to, CancelReason::Withdrawn);
                }
            }
            Awaited::Timer(timer) => self.core.timers.cancel(timer),
            Awaited::Utterance(utterance) => self.core.utterances.unwanted(utterance),
        }
        self.jobs.forget(of);
    }

    fn ticket(&self, of: Awaited) -> Ticket {
        Ticket::new(of, self.core.timers.drops())
    }

    // What jobs do at once.

    /// Speaks for the running job of `turn`, whose entry arrived when its
    /// latest key was the newest key. The last key is the newest as it is
    /// said, which may have come since the entry arrived.
    pub(in crate::machinery) fn say(&mut self, turn: &Turn, speech: Speech) -> UtteranceId {
        let utterance = self.core.utterances.mint();
        self.effects.push(Effect::Say(Saying {
            id: utterance,
            key: turn.latest_key,
            speech,
            rendering: self.core.rendering(),
            unsaid: turn.unsaid(),
            last_key: self.core.queue.last_key(),
        }));
        utterance.id()
    }

    /// The same, and awaits the speech's marks.
    pub(in crate::machinery) fn say_marked(&mut self, turn: &Turn, speech: Marked) -> Ticket {
        let (speech, marks) = speech.apart();
        let utterance = self.say(turn, speech);
        self.core.utterances.expect(utterance, marks, turn.trace());
        self.ticket(Awaited::Utterance(utterance))
    }

    /// Speaks the announcement of the focus `focus`, keeping which control
    /// it is about, so that a later commit drops it as stale; speech whose
    /// control is already stale is dropped unsaid, and logged
    /// (`Focus::mark`). With the setting `drop_stale_focus_speech` off it is
    /// said as speech about nothing, so that only what stops all speech cuts
    /// it, a key or a change of window, as NVDA then gives it no command to
    /// cancel it by (`eventHandler.py` 296 to 309,
    /// `_getFocusLossCancellableSpeechCommand`).
    pub(in crate::machinery) fn say_about(
        &mut self,
        turn: &Turn,
        focus: &FocusHandle,
        speech: Speech,
    ) {
        let subject = self.core.focus.mark(focus);
        self.say_of(turn, subject, speech);
    }

    /// Speaks `speech` about `subject`, none when the focus has left it.
    fn say_of(&mut self, turn: &Turn, subject: Option<Subject>, speech: Speech) {
        if !self.core.settings.drops_stale_speech() {
            self.say(turn, speech);
            return;
        }
        let Some(subject) = subject else {
            self.log_of(turn.trace(), Decision::NotFocused(NotKept::Speech));
            return;
        };
        let utterance = self.say(turn, speech);
        self.core.utterances.about(utterance, subject);
    }

    /// Speaks `speech` about the focus's ancestor `ancestor`, as
    /// [`Shared::say_about`] does about the focus.
    pub(in crate::machinery) fn say_about_ancestor(
        &mut self,
        turn: &Turn,
        ancestor: &AncestorNode,
        speech: Speech,
    ) {
        let entry = self.core.focus.entry(ancestor);
        let subject = entry.map(AncestryEntry::subject);
        self.say_of(turn, subject, speech);
    }

    /// Stops all speech, and stops say-all, as NVDA's `cancelSpeech` stops
    /// it (`speech/speech.py` 217 to 222).
    pub(in crate::machinery) fn stop_all_speech(&mut self) {
        self.effects.push(Effect::Speech(SpeechAsk::StopAllSpeech));
        self.core.features.say_all.stop();
    }

    /// Drops the stale focus utterances `expired`.
    pub(in crate::machinery) fn drop_stale_speech(&mut self, expired: Vec<UtteranceId>) {
        self.effects
            .push(Effect::Speech(SpeechAsk::DropStaleSpeech(expired)));
    }

    /// Queues `job`, a job of Core's own, which begins its own trace.
    pub(in crate::machinery) fn queue(&mut self, job: Job) {
        let cause = self.own_cause();
        self.arrive(Arrival {
            kind: Kind::Other,
            job,
            awaits: Awaiting::Nothing,
            cause,
        });
    }

    /// Has the job of `turn` sleep for `delay`, waiting at `at` for
    /// `wake`.
    pub(in crate::machinery) fn sleep(
        &mut self,
        turn: &SharedTurn,
        at: &'static Location<'static>,
        delay: Duration,
        wake: Sender<()>,
    ) {
        let now = self.core.now;
        let due = self.core.timers.at(after(now, delay), Timed::Sleep);
        let mut turn = turn.borrow_mut();
        turn.at = Some(at);
        turn.run.waits = Waits::Sleep {
            due,
            slept_at: now,
            wake,
        };
    }

    /// Puts `job` in the direct table, to run `delay` from now, ahead of
    /// the waiting entries, for the job of trace `asked`.
    pub(in crate::machinery) fn run_ahead_after(
        &mut self,
        asked: TraceId,
        delay: Duration,
        job: Job,
    ) {
        let due = self
            .core
            .timers
            .at(after(self.core.now, delay), Timed::Direct);
        self.core.queue.run_ahead(due, job, asked);
    }

    /// Queues `job` once `delay` has passed, for the job of trace `asked`.
    pub(in crate::machinery) fn queue_after(
        &mut self,
        asked: TraceId,
        delay: Duration,
        job: Job,
    ) -> Ticket {
        let at = after(self.core.now, delay);
        let timer = self.core.timers.add(at, Timed::Job(job, asked));
        self.ticket(Awaited::Timer(timer))
    }

    /// Sends the running job's key `key`, if the hook holds it, then
    /// `chord`.
    pub(in crate::machinery) fn press(
        &mut self,
        key: Option<KeySeq>,
        chord: Chord,
    ) -> Result<(), NeverSent> {
        self.send_key(key)?;
        self.effects.push(Effect::Press(chord));
        Ok(())
    }

    /// Sends the running job's key `key`, `None` when the hook held none.
    pub(in crate::machinery) fn send_key(&mut self, key: Option<KeySeq>) -> Result<(), NeverSent> {
        match self.pass_key(key) {
            Some(KeyState::Dropped) => Err(NeverSent),
            Some(KeyState::Held | KeyState::Sent) | None => Ok(()),
        }
    }

    /// Sends the running job's key `key` if the hook still holds it. What
    /// had become of it, `None` if the hook never held it.
    pub(in crate::machinery) fn pass_key(&mut self, key: Option<KeySeq>) -> Option<KeyState> {
        let key = key?;
        let state = self.core.keys.state(key);
        let sent = self.core.keys.pass(key);
        self.send_keys(sent);
        Some(state)
    }

    /// Asks `asked` about `about` for the job of trace `trace`, whose
    /// outcome becomes the job `then` gives.
    pub(in crate::machinery) fn call<A: 'static, F: From<Unanswered> + 'static>(
        &mut self,
        trace: TraceId,
        about: Thing,
        asked: Prepared<A, F>,
        then: impl FnOnce(Result<A, F>) -> Job + Send + 'static,
    ) -> Ticket {
        let number = self.core.mint();
        let drops = self.core.timers.drops();
        let asked = asked.with_verdicts(|| self.core.walk_verdicts());
        let posed = Posed::new(asked, about.window, number, drops, || None, then);
        let due = after(self.core.now, HANDLING_DEADLINE);
        self.ask((about.reader, trace), posed, Some(due), Owner::Call);
        self.ticket(Awaited::Request(number))
    }

    /// Watches `node`, for the job of trace `trace`, for the events of `group`,
    /// each of which becomes the job `each` gives. Only a UI Automation element
    /// is followed, since a follow registers handlers on elements alone and the
    /// listener hears an MSAA object's events; an MSAA object's watch, and a
    /// plain window's node's, which no program serves, send no follow, and such
    /// a ticket ends with its holder as any.
    pub(in crate::machinery) fn watch(
        &mut self,
        trace: TraceId,
        node: &NodeRef,
        group: FollowGroup,
        watcher: Watcher,
    ) -> Ticket {
        let number = self.core.mint();
        if let NodeRef::Uia(element) = node {
            let plain = element
                .object()
                .window()
                .is_some_and(|window| match window.process {
                    ServedBy::Plain => true,
                    ServedBy::Process(_) | ServedBy::Unreadable => false,
                });
            if !plain {
                let about = Thing::from(node);
                let posed = Posed::watch(Follow::of(element, group), about.window, number, watcher);
                self.ask((about.reader, trace), posed, None, Owner::Watch);
            }
        }
        self.ticket(Awaited::Request(number))
    }

    /// Asks the listener up, `listener`, for a `Barrier`, which it answers
    /// once its desktop registration is made and no work is left: a fact
    /// of Core's readiness, and one it is ended without.
    pub(in crate::machinery) fn ask_registration(&mut self, listener: PeerGeneration) {
        let at = after(self.core.now, HANDLING_DEADLINE);
        let barrier = Paired::Listener(ListenerAsk::Barrier);
        self.post_own(listener, barrier, Owner::Registration(listener), Some(at));
    }

    /// Ends the step: sends what is owed the peers, and says when to wake.
    pub(super) fn write(&mut self) {
        self.fill_pool();
        self.say_ready();
        self.idle_rules();
        self.exit_rule();
        // Each generation named is linked, as the list was taken in this call.
        for (generation, cancelled) in self.core.links.take_cancels() {
            let Some((pair, linked, open)) = self.core.links.sending(generation) else {
                continue;
            };
            // An outpost with no program is asked only its `Ping`s, which
            // end with it, so it is told no cancel.
            if pair == Pair::Unassigned {
                continue;
            }
            let held = tell_held(generation, linked, &mut self.effects);
            if let Some(cancel) = pair.cancel(Cancel { cancelled, held }) {
                open.send(&mut self.effects, cancel, None);
            }
        }
        for generation in self.core.links.unacknowledged(WINDOW) {
            let Some((pair, linked, open)) = self.core.links.sending(generation) else {
                continue;
            };
            let held = tell_held(generation, linked, &mut self.effects);
            open.send(&mut self.effects, pair.held_view(held), None);
        }
        self.plan_check();
        self.take_notices();
    }
}
