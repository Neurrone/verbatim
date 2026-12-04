//! Core's shell in a run, and what a run is checked by: after each step of
//! Core's, and once all is quiet.

use std::collections::{BTreeSet, VecDeque};

use verbatim_core_rewrite::probe::Woke;
use verbatim_core_rewrite::{
    Decision, Defect, Effect, InUse, Input, KeyState, Peer, ShellWork, SpeechItem, WorkDone,
};
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::{
    AbortedBy, Asked, Bound, Item, Part, PeerGeneration, RequestNumber, Time, ToPeer, fixtures,
};
use verbatim_model::{KeySeq, UtteranceId, WindowHandle};

use crate::Process;
use crate::check::{Broken, MOST_KEPT, Report, Rule, Wrong};
use crate::choices::Stream;
use crate::fake::{Fake, Heard, Shown};
use crate::run::{CALLS, Fault, Later, PIPES, Running, Sim, after, put};

/// How long after its window hung a request may still be awaited.
const HUNG_FOR: u64 = 1_000_000;

impl Sim {
    /// Hands Core `input`, and then each request its shell refuses to send.
    pub(crate) fn feed(&mut self, input: Input) {
        let late = self.dues.iter().find(|(_, (due, _))| *due < self.now);
        if let Some(how) = late.map(|late| format!("{late:?} is still awaited")) {
            self.broke(Rule::DueTimes, how);
        }
        let mut inputs = VecDeque::from([input]);
        while let Some(input) = inputs.pop_front() {
            let due = self.core.next_due();
            let early = due.is_none_or(|due| due > self.now);
            if matches!(input, Input::Time) && early && self.now > Time(0) {
                self.broke(Rule::Wakes, format!("woken with the next timer at {due:?}"));
            }
            self.log.push(format!("{:?} {input:?}", self.now));
            let aborts = self.aborts(&input);
            self.judged = matches!(input, Input::Checked(..)).then(|| (self.read, self.focus()));
            let before = self.core.dump().awaited();
            let effects = self.core.step(input, self.now);
            self.log.push(format!("{effects:?}"));
            self.take_reports();
            if let Some((number, cause)) = aborts
                && self.core.dump().requests().contains(&number)
            {
                self.broke(
                    Rule::Aborts,
                    format!("{number:?} waits on past a {cause:?}"),
                );
            }
            // A job asks and waits, so what it let go it let go before. One asked
            // in an earlier step may have waited for its peer to start.
            let awaited = self.core.dump().awaited();
            let awaited = awaited.filter(|_| awaited != before);
            let mut asked = false;
            for effect in effects {
                match &effect {
                    Effect::Send(_, ToPeer::Ask(ask), _) => asked |= awaited == Some(ask.number),
                    Effect::SendKeys(keys) if asked => {
                        self.broke(Rule::Keys, format!("{keys:?} follow a later request"));
                    }
                    _ => {}
                }
                inputs.extend(self.effect(effect));
            }
        }
        self.check();
    }

    /// The read of the running job's that `input` must end, and why.
    fn aborts(&self, input: &Input) -> Option<(RequestNumber, AbortedBy)> {
        let dump = self.core.dump();
        let number = dump.awaited()?;
        let cause = match input {
            // Another job than the simulator's may be no command.
            Input::Pressed(..) if self.profile.press.is_none() => AbortedBy::Command,
            Input::Answer(from, answer) => {
                let Part::Item {
                    item: Item::Event(tell),
                    ..
                } = &answer.part
                else {
                    return None;
                };
                let open = &self.peers.get(from)?.side.open;
                match tell.kind {
                    EventKind::UiaFocus if open.contains(&answer.number) => AbortedBy::Focus,
                    _ => return None,
                }
            }
            _ => return None,
        };
        let declared = dump.front()?.aborted_by().contains(&cause);
        declared.then_some((number, cause))
    }

    /// Does `effect`, and returns what Core's shell says of it at once.
    fn effect(&mut self, effect: Effect) -> Option<Input> {
        match effect {
            Effect::Send(to, message, window) => return self.sends(to, message, window),
            Effect::ClosePipe(peer) => {
                self.judge_end(peer);
                self.peers.remove(&peer);
            }
            Effect::Say(utterance, fence, _) => {
                self.spoken.insert(utterance, 0);
                if let Some(speech) = self.core.serving(Peer::Speech) {
                    self.write(speech, Heard::Say(utterance, fence));
                }
            }
            Effect::SendKeys(keys) => {
                if let Some(how) = self.keyboard.sent(&keys) {
                    self.broke(Rule::Keys, how);
                }
            }
            Effect::Check(windows) => self.answer_check(windows),
            Effect::Work(number, work, not_after) => self.work(number, &work, not_after),
            Effect::WakeAt(at) => {
                self.wake_at = match (self.profile.wrong, at) {
                    (Some(Wrong::NeverWakes), _) => None,
                    (Some(Wrong::WakesEarly), Some(Time(at))) => Some(Time(at - 1)),
                    (Some(Wrong::WakesLate), Some(at)) => Some(after(at, 1_000)),
                    _ => at,
                }
            }
            Effect::Log(Decision::Defect(defect @ Defect::Carried(..))) => {
                self.broke(Rule::Carried, format!("{defect:?}"));
            }
            Effect::Log(
                decision @ (Decision::Defect(_) | Decision::Malformed(..) | Decision::Untaken(_)),
            ) => {
                self.broke(Rule::Defects, format!("{decision:?}"));
            }
            Effect::AbandonWork(_) | Effect::Log(_) => {}
        }
        None
    }

    fn sends(
        &mut self,
        to: PeerGeneration,
        mut message: ToPeer,
        window: Option<WindowHandle>,
    ) -> Option<Input> {
        match &message {
            ToPeer::Ask(ask) => {
                if window.is_some_and(|window| self.hung(window)) {
                    self.reached.insert(Fault::Refused);
                    return Some(Input::RefusedHung(ask.number));
                }
                if let (Bound::At(due), Asked::Batch(_), Some(window)) = (ask.due, &ask.ask, window)
                {
                    self.dues.insert(ask.number, (due, window));
                    self.about.insert(ask.number, window.0);
                }
            }
            ToPeer::Cancel(_) | ToPeer::Ack(_) => {}
        }
        if let Some(peer) = self.peers.get_mut(&to)
            && let Err(how) = peer.side.read(&mut message)
        {
            self.broke(Rule::Protocol, how);
        }
        self.write(to, Heard::Message(message));
        None
    }

    /// Answers a check with what Windows says now.
    fn answer_check(&mut self, windows: Vec<(RequestNumber, WindowHandle)>) {
        let hung = windows.into_iter();
        let hung = hung.filter(|(_, window)| self.hung(*window));
        let hung: Vec<_> = hung.map(|(number, _)| number).collect();
        if !hung.is_empty() {
            self.reached.insert(Fault::Hung);
        }
        let before = std::mem::replace(&mut self.read, self.front);
        let stale = self.profile.wrong == Some(Wrong::StaleFront);
        let front = if stale { before } else { self.front };
        let in_use = front.map(|front| {
            let front = fixtures::window(front);
            InUse::new(front.root_owner, front.thread)
        });
        let at = after(self.now, self.chooser.pick(Stream::Shell, &PIPES));
        let checked = Input::Checked(hung, in_use);
        self.later.push((at, Later::Core(checked)));
    }

    /// The window of the focus Core has announced.
    fn focus(&self) -> Option<u64> {
        let node = self.core.core().features.probe.node()?;
        Some(node.object()?.window()?.handle.0)
    }

    /// Core gave up a wait about `window`, 0 for blocking work.
    fn gave_up(&mut self, window: u64) {
        self.reached.insert(Fault::Left);
        let left = match self.judged {
            Some((Some(front), focus)) => front != window && focus != Some(front),
            // With no focus, time alone ends blocking work.
            Some((None, focus)) => window == 0 && focus.is_none(),
            None => false,
        };
        if !left {
            let how = format!("a wait about {window} was given up, with {:?}", self.judged);
            self.broke(Rule::Left, how);
        }
    }

    /// Does blocking work, which another program may hold up.
    fn work(&mut self, number: RequestNumber, work: &ShellWork, not_after: Time) {
        self.worked = Some(number);
        if self.profile.wrong == Some(Wrong::LosesWork) {
            return;
        }
        let text = Some(number.0.to_string());
        let done = (*work == ShellWork::ReadClipboard).then_some(WorkDone::Read(Ok(text)));
        let held = if self.profile.faults {
            self.chooser.draw(Stream::Shell, 8)
        } else {
            0
        };
        let (at, done) = match held {
            6 => (after(self.now, 3_000_000), done),
            7 => (not_after, None),
            _ => (
                after(self.now, self.chooser.pick(Stream::Shell, &CALLS)),
                done,
            ),
        };
        let done = Input::Worked(number, done);
        self.later.push((at, Later::Core(done)));
    }

    /// Writes to a peer's pipe, which takes as long as the shell chooses.
    fn write(&mut self, to: PeerGeneration, heard: Heard) {
        let at = after(self.now, self.chooser.pick(Stream::Shell, &PIPES));
        if let Some(peer) = self.peers.get_mut(&to) {
            put(&mut peer.to, at, heard);
        }
    }

    /// Core ends a process, which only one that no longer works may meet.
    pub(crate) fn judge_end(&mut self, generation: PeerGeneration) {
        let Some(peer) = self.peers.get(&generation) else {
            return;
        };
        let exited = peer.stream == Stream::Outposts && self.app(peer.window).is_none();
        let works = |fake: &Fake| !peer.frozen && !exited && !fake.dump().abandoned;
        if peer.fake.as_ref().is_some_and(works) {
            self.broke(
                Rule::Processes,
                format!("{generation:?} works, and is ended"),
            );
        }
    }

    /// Takes what Core's jobs have told, before what they went on to do.
    fn take_reports(&mut self) {
        while let Ok(report) = self.found.1.try_recv() {
            match report {
                Report::Broke(Broken { rule, how }) => self.broke(rule, how),
                Report::Passes(key) => self.keyboard.passed(key),
                Report::Ended(key) => {
                    self.keyboard.let_go(key);
                    let state = self.core.core().keys().state(key);
                    if state != KeyState::Sent {
                        let how = format!("the job of {key:?} has ended, and it is {state:?}");
                        self.broke(Rule::Keys, how);
                    }
                }
                Report::Awaits(utterance) => self.awaited.push(utterance),
                Report::Left(window) => self.gave_up(window),
                Report::Silent(window) => {
                    if !self.profile.faults {
                        self.broke(Rule::Sent, format!("a read about {window} had no answer"));
                    }
                }
                Report::Worked(text) => {
                    let begun = self.worked.map(|number| number.0.to_string());
                    if text != begun {
                        let how = format!("the work {begun:?} was answered {text:?}");
                        self.broke(Rule::Work, how);
                    }
                }
            }
        }
    }

    // What holds after each step.

    fn check(&mut self) {
        if let Some(how) = self.keyboard.late(self.now) {
            self.broke(Rule::Keys, how);
        }
        let waits = |peer: &Running| {
            let waits = peer.fake.as_ref().is_some_and(Fake::waits);
            !peer.frozen && waits && peer.to.is_empty() && peer.from.is_empty()
        };
        let stuck = self.peers.iter().find(|(_, peer)| waits(peer));
        if let Some(how) = stuck.map(|(peer, _)| format!("{peer:?} waits for nothing on its way")) {
            self.broke(Rule::Windows, how);
        }
        let due = self.core.next_due();
        let mistimes = [Some(Wrong::WakesEarly), Some(Wrong::WakesLate)];
        if !mistimes.contains(&self.profile.wrong) && due != self.wake_at {
            let how = format!(
                "a timer is due at {due:?}, and Core wakes at {:?}",
                self.wake_at
            );
            self.broke(Rule::Wakes, how);
        }
        self.check_requests();
    }

    fn check_requests(&mut self) {
        let dump = self.core.dump();
        let requests = dump.requests();
        self.dues.retain(|number, _| requests.contains(number));
        let hung = self.dues.iter().find(|(_, (_, window))| {
            let app = self.app(window.0);
            let since = app.and_then(|app| app.hung_since(window.0, self.now));
            since.is_some_and(|since| self.now > after(since, HUNG_FOR))
        });
        if let Some(how) = hung.map(|hung| format!("{hung:?} is awaited, its window hung")) {
            self.broke(Rule::DueTimes, how);
        }
        // A batch stands for the follow it may open.
        let mut open = self.peers.values().flat_map(|peer| {
            let opens: Vec<_> = peer.side.opens.values().collect();
            let open = peer.side.open.iter();
            open.filter(move |number| !opens.contains(number))
        });
        if let Some(number) = open.find(|number| !requests.contains(number)) {
            let how = format!("{number:?} is awaited no more, and its peer is not told");
            self.broke(Rule::SameRequests, how);
        }
    }

    // What holds once all is quiet.

    /// Whether everything has settled, checking what holds then.
    pub(crate) fn settled(&mut self) -> bool {
        let Some(by) = self.settle_by else {
            return false;
        };
        match self.unsettled() {
            None => {
                self.check_settled();
                true
            }
            Some(Broken { rule, how }) if self.now > by => {
                self.broke(rule, how);
                true
            }
            Some(_) => false,
        }
    }

    fn fakes(&self) -> impl Iterator<Item = Shown> {
        let fakes = self.peers.values().filter_map(|peer| peer.fake.as_ref());
        fakes.map(Process::dump)
    }

    /// What has yet to come about, now that nothing more happens.
    fn unsettled(&self) -> Option<Broken> {
        let dump = self.core.dump();
        let idle = dump.front().is_none() && dump.waiting() == 0 && dump.paused().is_empty();
        let outposts = self.apps.iter().map(|app| Peer::Outpost(app.pid));
        let used: BTreeSet<PeerGeneration> = outposts
            .chain([Peer::Listener])
            .filter_map(|peer| self.core.serving(peer))
            .collect();
        let up = used.len() == self.apps.len() + 1
            && used.iter().all(|peer| self.peers.contains_key(peer));
        let thawed = self.peers.values().all(|peer| !peer.frozen);
        if !(idle && up && thawed) {
            let how = format!("idle {idle}, every peer up {up}, none frozen {thawed}: {dump:?}");
            return Some(Broken::new(Rule::Drains, how));
        }
        // Core says what it released with its next message.
        let leaks = |(kept, named): &(usize, usize)| kept > named || *named > MOST_KEPT;
        if let Some((kept, named)) = self.fakes().map(|fake| fake.kept).find(leaks) {
            let how = format!("{kept} ids are kept, {named} of them named");
            return Some(Broken::new(Rule::Leaks, how));
        }
        let pipes = |peer: &Running| peer.to.is_empty() && peer.from.is_empty();
        let quiet = self.later.is_empty() && self.peers.values().all(pipes);
        if !quiet {
            return Some(Broken::new(Rule::Drains, "messages never stop"));
        }
        if self.core.core().features.probe.awaits() {
            return Some(Broken::new(Rule::Woken, "the record waits on"));
        }
        // An exit no listener heard leaves its outpost.
        let missed = self.missed.iter().map(|pid| Peer::Outpost(*pid));
        let mut runs = self.runs();
        for peer in missed.filter_map(|peer| self.core.serving(peer)) {
            runs.remove(&peer);
        }
        (runs != used).then(|| {
            let how = format!("{runs:?} run, and Core uses {used:?}");
            Broken::new(Rule::Processes, how)
        })
    }

    fn check_settled(&mut self) {
        let dump = self.core.dump();
        let awaited: BTreeSet<RequestNumber> = dump.requests().iter().copied().collect();
        let open: BTreeSet<RequestNumber> = self.fakes().flat_map(|fake| fake.open).collect();
        if awaited != open {
            let how = format!("Core awaits {awaited:?}, and its peers have {open:?}");
            self.broke(Rule::SameRequests, how);
        }
        let wrong = self.spoken.iter().find(|(_, endings)| **endings != 1);
        if let Some(how) = wrong.map(|(which, times)| format!("{which:?} ended {times} times")) {
            self.broke(Rule::Utterances, how);
        }
        let probe = &self.core.core().features.probe;
        let woke = probe.woke().iter();
        let ended: Vec<UtteranceId> = woke
            .filter_map(|woke| match woke {
                Woke::Spoken(utterance, SpeechItem::Ended) => Some(*utterance),
                _ => None,
            })
            .collect();
        let seen = probe.told().iter();
        // A disturbance tells of nothing.
        let seen = seen.filter(|told| told.to().is_some());
        let mut ran = seen.peekable();
        let lost = self
            .told
            .iter()
            .find(|(by, told)| ran.next_if_eq(&told).is_none() && self.peers.contains_key(by));
        let lost = lost.map(|lost| format!("{lost:?} did not reach its job"));
        let told = lost.or_else(|| ran.next().map(|told| format!("{told:?} came out of turn")));
        if let Some(how) = told {
            self.broke(Rule::Told, how);
        }
        if ended.len() != self.awaited.len() || dump.utterances() > 0 {
            let how = format!("awaited {:?}, woken by {ended:?}", self.awaited);
            self.broke(Rule::Woken, how);
        }
    }

    /// The key the hook saw last.
    pub(crate) fn pressed(&mut self, key: KeySeq) {
        if let Some(speech) = self.core.serving(Peer::Speech) {
            self.hear(speech, Heard::Pressed(key));
        }
    }
}
