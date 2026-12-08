//! Core's shell in a run, and what a run is checked by: after each step of
//! Core's, and once all is quiet.

use std::collections::{BTreeSet, VecDeque};

use verbatim_core_rewrite::probe::Woke;
use verbatim_core_rewrite::{
    Decision, Defect, Dump, Effect, InUse, Input, KeyState, Peer, ShellWork, ToChild, WorkDone,
};
use verbatim_model::peer::{PeerGeneration, RequestNumber, Time, fixtures};
use verbatim_model::{KeySeq, SegmentContent, WindowHandle};

use crate::Process;
use crate::check::{Broken, MOST_KEPT, Report, Rule, Wrong};
use crate::choices::Stream;
use crate::fake::{Fake, Heard, Sent, Shown};
use crate::run::{CALLS, Fault, Later, PIPES, Running, Sim, after, put};

/// How long after its window hung a request may still be awaited.
const HUNG_FOR: u64 = 1_000_000;

/// Whether no job runs or waits.
fn idle(dump: &Dump) -> bool {
    dump.front().is_none() && dump.waiting() == 0 && dump.paused().is_empty()
}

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
            self.judged = matches!(input, Input::Checked(..)).then(|| (self.read, self.focus()));
            let before = self.core.dump().awaited();
            let effects = self.core.step(input, self.now);
            self.log.push(format!("{effects:?}"));
            self.take_reports();
            // A job asks and waits, so what it let go it let go before. One asked
            // in an earlier step may have waited for its peer to start.
            let awaited = self.core.dump().awaited();
            let awaited = awaited.filter(|_| awaited != before);
            let mut asked = false;
            for effect in effects {
                match &effect {
                    Effect::Send(_, message, _) => {
                        asked |= message.asks().is_some_and(|number| awaited == Some(number));
                    }
                    Effect::SendKeys(keys) if asked => {
                        self.broke(Rule::Keys, format!("{keys:?} follow a later request"));
                    }
                    _ => {}
                }
                inputs.extend(self.effect(effect));
            }
            // The shell's wait reads Core's next wake after each step, as a
            // wrong shell misreads it.
            self.wake_at = match (self.profile.wrong, self.core.next_due()) {
                (Some(Wrong::NeverWakes), _) => None,
                (Some(Wrong::WakesEarly), Some(Time(at))) => Some(Time(at.saturating_sub(1))),
                (Some(Wrong::WakesLate), Some(at)) => Some(after(at, 1_000)),
                (_, at) => at,
            };
            if idle(&self.core.dump()) {
                self.idle_at = self.told.len();
            }
        }
        self.check();
    }

    /// Does `effect`, and returns what Core's shell says of it at once.
    fn effect(&mut self, effect: Effect) -> Option<Input> {
        match effect {
            Effect::Send(to, message, window) => return self.sends(to, message, window),
            Effect::ClosePipe(open) => self.closes(open.generation()),
            Effect::Open(generation, run) => self.opens(generation, run),
            Effect::Launch(ticket, kind) => self.launches(ticket.generation(), kind),
            Effect::EndChild(generation) => self.ends(generation),
            Effect::Say(utterance, fence, speech) => {
                self.spoken.insert(utterance, 0);
                let mut segments = speech.segments().iter();
                if segments.any(|segment| matches!(segment.content, SegmentContent::Mark(_))) {
                    self.awaited.push(utterance);
                }
                self.write(self.speech, Heard::Say(utterance, fence));
            }
            Effect::SendKeys(keys) => {
                if let Some(how) = self.keyboard.sent(&keys) {
                    self.broke(Rule::Keys, how);
                }
            }
            Effect::Check(windows) => self.answer_check(windows),
            Effect::Work(number, work, not_after) => self.work(number, &work, not_after),
            Effect::Log(Decision::Defect(defect @ Defect::Carried(..))) => {
                self.broke(Rule::Carried, format!("{defect:?}"));
            }
            Effect::Log(
                decision @ (Decision::Defect(_) | Decision::Malformed(..) | Decision::Untaken(_)),
            ) => {
                self.broke(Rule::Defects, format!("{decision:?}"));
            }
            // The simulator's speech process is not cut or culled: it ends
            // each utterance as it was told. No simulator job presses a chord, and
            // the simulator gains no rules (Dickson, 2026-12-05). Its speech
            // process reads no profiles. Its Core runs no outpost of its own
            // and has no keyboard hook, so it is never ready.
            Effect::Cut
            | Effect::Cull(_)
            | Effect::AbandonWork(_)
            | Effect::Log(_)
            | Effect::Press(_)
            | Effect::Profiles(_)
            | Effect::Ready => {}
        }
        None
    }

    fn sends(
        &mut self,
        to: PeerGeneration,
        message: ToChild,
        window: Option<WindowHandle>,
    ) -> Option<Input> {
        let mut message = Sent::from(message);
        match &message {
            Sent::Ask {
                number, deadline, ..
            } => {
                if window.is_some_and(|window| self.hung(window)) {
                    self.reached.insert(Fault::Refused);
                    return Some(Input::RefusedHung(*number));
                }
                if let (Some(due), Some(window)) = (deadline, window) {
                    self.dues.insert(*number, (*due, window));
                    self.about.insert(*number, window.0);
                }
            }
            // The listener's events come under no follow, so no cancel ends
            // them.
            Sent::Cancel(cancel) => {
                for took in self.told.iter_mut().skip(self.idle_at) {
                    let mut cancelled = cancel.cancelled.iter();
                    let named = cancelled.any(|(number, _)| Some(*number) == took.watch);
                    took.dropped |= named && took.from == to;
                }
            }
            Sent::Held(_) | Sent::Other => {}
        }
        if let Some(peer) = self.peers.get_mut(&to)
            && let Err(how) = message.read(&mut peer.side)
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
        let core = self.core.core();
        Some(core.focus().window()?.handle.0)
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
        let done = (*work == ShellWork::ReadClipboard).then_some(WorkDone::Read(text));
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
                Report::Left(window) => self.gave_up(window),
                Report::Unknown(window) => {
                    if self.app(window).is_some() {
                        self.broke(Rule::Named, "a node just read is not there");
                    }
                }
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
        let mut open = self.peers.values().flat_map(|peer| peer.side.open.iter());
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
        let idle = idle(&dump);
        let outposts = self
            .apps
            .iter()
            .map(|app| Peer::Outpost(crate::jobs::run(app.pid)));
        let used: BTreeSet<PeerGeneration> = outposts
            .chain([Peer::Listener])
            .filter_map(|peer| self.core.serving(peer))
            .collect();
        let up = used.len() == self.apps.len().saturating_add(1)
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
        let core = self.core.core();
        let probe = &core.features.probe;
        // Speech that was cut off leaves its ticket.
        let mut speech = probe.speech().keys();
        if probe.awaits() || speech.any(|mark| self.reached_marks.contains(mark)) {
            return Some(Broken::new(Rule::Woken, "the record waits on"));
        }
        let runs = self.runs();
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
        let core = self.core.core();
        let probe = &core.features.probe;
        let woke = probe.woke().iter();
        let marks: Vec<u64> = woke
            .filter_map(|woke| match woke {
                Woke::Spoken(mark) => Some(*mark),
                _ => None,
            })
            .collect();
        let seen = probe.told().iter();
        // A disturbance tells of nothing.
        let seen = seen.filter(|told| told.to().is_some());
        let mut ran = seen.peekable();
        let lost = self.told.iter().find(|took| {
            let missing = ran.next_if_eq(&&took.event).is_none();
            missing && !took.dropped && self.peers.contains_key(&took.from)
        });
        let lost = lost.map(|lost| format!("{:?} did not reach its job", lost.event));
        let told = lost.or_else(|| ran.next().map(|told| format!("{told:?} came out of turn")));
        drop(core);
        if let Some(how) = told {
            self.broke(Rule::Told, how);
        }
        if marks != self.reached_marks || dump.utterances() > 0 {
            let how = format!("reached {:?}, and {marks:?} ran", self.reached_marks);
            self.broke(Rule::Woken, how);
        }
    }

    /// The key the hook saw last.
    pub(crate) fn pressed(&mut self, key: KeySeq) {
        self.hear(self.speech, Heard::Pressed(key));
    }
}
