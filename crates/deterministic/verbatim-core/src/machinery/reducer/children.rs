//! What follows from each piece of news of a child, its crash among them: its
//! effects, its log lines, its requests' endings, its jobs and the state it is
//! kept in next. Which state the news is of, and what the child held in it, is
//! `processes::links`' to say; how one that ended is run again is `peers`'.

use verbatim_model::{HANDLING_DEADLINE, Pid};
use verbatim_protocol::peer::end::{
    ChildEnd, EndWhy, ReaderEnd, SHUTDOWN_LIMIT, SNAPSHOT_LIMIT, TERMINATED_BOUND,
};
use verbatim_protocol::peer::{PeerGeneration, ProcessKey, ProcessRun, Time, ToUnstartedListener};

use super::peers::{self, Became};
use super::{
    Decision, Defect, Dropped, Effect, POOL, PROBED_FOR, SILENT_FOR, Shared, ShellAct, Tell,
    Unopened, write,
};
use crate::machinery::focus;
use crate::machinery::jobs::tickets::{Timed, after};
use crate::machinery::processes::links::{
    Bound, ChildKind, ChildProcess, ChildState, Closing, Deadline, Integrity, Launch, LaunchTicket,
    Open, Peer, ToChild,
};
use crate::machinery::requests::{Backlog, Ended, Gone, Pair, RunRequests};
use crate::machinery::settings_apps_and_rules::applications;

impl Shared {
    // Its start.

    /// Runs `peer`, unless Core wants it run already.
    pub(in crate::machinery) fn run_peer(&mut self, peer: Peer) {
        if !self.core.peers.wants(peer) {
            self.run_anew(peer);
        }
    }

    /// Runs `peer` anew, at its empty address: the listener is launched,
    /// and a program's outpost opens its program first.
    pub(super) fn run_anew(&mut self, peer: Peer) {
        // A quitting Core runs no child.
        if self.core.links.holds(peer) || self.quitting() {
            return;
        }
        self.core.peers.served(peer, self.core.now);
        let generation = PeerGeneration(self.core.mint());
        match peer {
            Peer::Listener => self.launch(peer, generation, Backlog::default()),
            Peer::Outpost(run) => {
                self.effects.push(Effect::Open(generation, run));
                self.starts(peer, generation, Backlog::default(), Launch::Opening);
            }
            // The pool's rule launches them, at the end of the step.
            Peer::UnassignedOutpost => {}
        }
    }

    /// Has `peer`'s child `generation`, for which `requests` wait, launched.
    fn launch(&mut self, peer: Peer, generation: PeerGeneration, requests: Backlog) {
        let kind = match peer {
            Peer::Listener => ChildKind::Listener,
            Peer::Outpost(_) | Peer::UnassignedOutpost => ChildKind::Outpost,
        };
        self.effects.push(Effect::Act(ShellAct::Launch {
            ticket: LaunchTicket::new(generation),
            kind,
        }));
        self.starts(peer, generation, requests, Launch::Pending);
    }

    /// Keeps `peer`'s child `generation` as one that starts now: one not up a
    /// due time from now is ended.
    fn starts(
        &mut self,
        peer: Peer,
        generation: PeerGeneration,
        requests: Backlog,
        launch: Launch,
    ) {
        let at = after(self.core.now, HANDLING_DEADLINE);
        let deadline = Deadline {
            at,
            _timer: self.core.timers.at(at, Timed::Start(generation)),
        };
        let state = ChildState::Starting {
            requests,
            deadline,
            launch,
        };
        self.core.links.put(peer, generation, state);
    }

    /// The pool's rule, run at the end of every step: while Verbatim's own
    /// outpost is up and the pool waits out no failure, it holds two
    /// outposts with no program, an ending one counted until its exit.
    pub(super) fn fill_pool(&mut self) {
        if !self.core.links.is_up(Peer::Outpost(self.core.own)) || self.quitting() {
            return;
        }
        let pool = Peer::UnassignedOutpost;
        while self.core.peers.runs(pool) && self.core.links.pool().0 < POOL {
            let generation = PeerGeneration(self.core.mint());
            self.launch(pool, generation, Backlog::default());
        }
    }

    /// The program of the outpost `generation` was opened: the oldest
    /// outpost of the pool that is up is given it and what waited, or one is
    /// launched, its assignment owed.
    pub(super) fn opened(
        &mut self,
        generation: PeerGeneration,
        run: ProcessRun,
        integrity: Integrity,
    ) {
        let peer = Peer::Outpost(run);
        if self.core.links.serving(peer) != Some(generation) {
            return;
        }
        let Some((_, requests)) = self.core.links.take(generation, ChildState::opened) else {
            return;
        };
        self.core.peers.opened(run, integrity);
        // A program that only an outpost's answer named is told of here first:
        // it is recorded as any, so that its exit is watched.
        let key = ProcessKey::Run(run);
        if !self.core.applications.holds(key) {
            self.queue(applications::Job(applications::Told::Started(key)).into());
        }
        let Some((generation, open)) = self.core.links.assign(run) else {
            return self.launch(peer, generation, requests);
        };
        let rules = self.core.rules.newest().window_rules();
        open.send(&mut self.effects, ToChild::assignment(run, rules), None);
        for unsent in requests.into_unsent() {
            self.post(generation, unsent);
        }
        self.queue(focus::Job::reattach(run).into());
    }

    /// The program of the outpost `generation` could not be opened: it is
    /// gone, and so is what Core wants of it.
    pub(super) fn unopened(&mut self, generation: PeerGeneration, why: Unopened) {
        // One given up as it was opened has ended already.
        let Some((peer, requests)) = self.core.links.take(generation, ChildState::opened) else {
            return;
        };
        self.log_own(Decision::NotOpened(peer, generation, why));
        self.all_ended(requests.reader_gone(Gone::Program));
        if let Peer::Outpost(run) = peer {
            self.queue(peers::Job(Became::Gone(run)).into());
        }
    }

    /// The child `generation`'s process runs: a listener is told its rules, an
    /// outpost its program with the rules, if it has one, and it is then
    /// asked whether it is up. One Core no longer holds pending is ended
    /// unwritten: its launch's ticket comes back once, so a child held is
    /// pending, and any other is ended rather than left running.
    pub(super) fn launched(&mut self, open: Open, child: Pid) {
        let generation = open.generation();
        let held = self.core.links.take(generation, ChildState::launched);
        let Some((peer, (requests, deadline))) = held else {
            self.effects.push(Effect::ClosePipe(open));
            self.effects.push(Effect::Act(ShellAct::EndChild {
                generation,
                why: EndWhy::Unwanted,
            }));
            return;
        };
        let probe = self.core.mint();
        // An outpost launched at its program's address is written its
        // program before any request; the pool's are given one as taken.
        let first = match peer {
            // It hears nothing before its rules, so none of its events is
            // judged by others than those Core holds.
            Peer::Listener => {
                let rules = self.core.rules.for_new_listener().listener_rules();
                let rules = ToUnstartedListener::Rules(rules);
                Some(ToChild::UnstartedListener(rules))
            }
            Peer::Outpost(program) => {
                let rules = self.core.rules.newest().window_rules();
                Some(ToChild::assignment(program, rules))
            }
            Peer::UnassignedOutpost => None,
        };
        if let Some(first) = first {
            open.send(&mut self.effects, first, None);
        }
        let ping = (probe, Pair::of(peer).ping());
        let made = (self.own_cause().trace(), self.core.now);
        // Its deadline is the start's, whose own timer ends it.
        let (link, ping) = RunRequests::of(generation, ping, deadline.at, made);
        write(&open, ping, &mut self.effects);
        let state = ChildState::Starting {
            requests,
            deadline,
            launch: Launch::Launched(Box::new(ChildProcess { link, child, open })),
        };
        self.core.links.put(peer, generation, state);
    }

    /// The child `generation` answered its first `Ping`: it is up, and sent
    /// what waited for it.
    pub(super) fn ready(&mut self, generation: PeerGeneration) {
        let held = self.core.links.take(generation, ChildState::answered);
        let Some((peer, (requests, mut process))) = held else {
            return;
        };
        let at = after(self.core.now, SILENT_FOR);
        let silent = self.core.timers.at(at, Timed::Silent(generation));
        process.link.lives(silent);
        self.core
            .links
            .put(peer, generation, ChildState::Up(process));
        for unsent in requests.into_unsent() {
            self.post(generation, unsent);
        }
        if let Peer::Outpost(run) = peer {
            self.queue(focus::Job::reattach(run).into());
        }
        if peer == Peer::Listener {
            self.ask_registration(generation);
        }
    }

    /// Counts a message of `from`'s, which shows that it lives.
    pub(super) fn count(&mut self, from: PeerGeneration) {
        if let Some(linked) = self.core.links.linked(from) {
            linked.count();
        }
        if let Some(up) = self.core.links.up(from) {
            up.heard(|ping| {
                let (within, timed) = match ping {
                    None => (SILENT_FOR, Timed::Silent(from)),
                    Some(ping) => (PROBED_FOR, Timed::Request(ping)),
                };
                let at = after(self.core.now, within);
                self.core.timers.at(at, timed)
            });
        }
    }

    // Its end.

    /// Ends a peer judged dead.
    pub(in crate::machinery) fn kill(&mut self, generation: PeerGeneration) {
        self.close(generation, Gone::Reader);
    }

    /// The listener told that `run` exited: its outpost is forgotten, so
    /// that its exit counts no failure and runs none again, and its child,
    /// in any state but ending, is ended with its requests answered as
    /// asking of a program that is not there.
    pub(super) fn program_exited(&mut self, run: ProcessRun) {
        self.queue(peers::Job(Became::Gone(run)).into());
        if let Some(generation) = self.core.links.serving(Peer::Outpost(run)) {
            self.close(generation, Gone::Program);
        }
    }

    /// Closes the child `generation`'s pipe, for its pipe's end, Core's
    /// judgement, its program's exit, its launch's failure or its start's
    /// deadline, its requests ended by `why`: the generation's half of its
    /// end, and the focus detached. The address's half waits for its exit.
    /// One with no process yet is dropped at once with both halves of its
    /// end, and one that is ending or has ended is left as it is.
    pub(super) fn close(&mut self, generation: PeerGeneration, why: Gone) {
        let ended = self.core.now;
        let held = self.core.links.take(generation, ChildState::closed);
        let Some((peer, (process, waiting))) = held else {
            return;
        };
        let Some(process) = process else {
            self.log_own(Decision::Ended(peer, generation));
            self.all_ended(waiting.reader_gone(why));
            return self.exited_at(peer, ended);
        };
        let at = after(ended, SHUTDOWN_LIMIT);
        let bound = Bound::Closed {
            _until: self.core.timers.at(at, Timed::Ending(generation)),
        };
        let state = ChildState::Ending(Closing { ended, bound });
        self.core.links.put(peer, generation, state);
        let ChildProcess { open, link, .. } = *process;
        self.effects.push(Effect::ClosePipe(open));
        self.log_own(Decision::Ended(peer, generation));
        if peer == Peer::Listener {
            self.listener_ended(generation);
        }
        self.all_ended(link.reader_gone(why).chain(waiting.reader_gone(why)));
        self.queue(peers::Job(Became::Closed(peer, generation)).into());
    }

    /// The listener `generation` ended: its token of the last queued focus
    /// and its unsorted events go, so no record names its ids, and a reload
    /// waits for it no more.
    fn listener_ended(&mut self, generation: PeerGeneration) {
        self.core.queue.last_focus.listener_ended(generation);
        for cause in self.core.queue.drop_unsorted_of(generation) {
            self.log_of(cause.trace(), Decision::Dropped(Dropped::ReaderEnded));
        }
        let changed = self.listener_with_rules_ended(generation);
        self.rules_changed(changed);
    }

    /// Queues the address's half of `peer`'s end, its pipe ended at `ended`.
    /// The pool's own is decided at once, since the reducer's pool rule reads
    /// the pool's record at the end of this step, and would launch with no
    /// backoff where the job had not run by then (Claude, 2026-12-08).
    fn exited_at(&mut self, peer: Peer, ended: Time) {
        match peer {
            Peer::UnassignedOutpost => {
                let trace = self.own_cause().trace();
                self.peer_ended(trace, (peer, ended));
            }
            Peer::Listener | Peer::Outpost(_) => {
                self.queue(peers::Job(Became::Exited(peer, ended)).into());
            }
        }
    }

    /// An ending child's time is up: it is ended, and then dropped as if it
    /// had exited, since no thread of it runs. Its end waits for its
    /// snapshot, at most [`SNAPSHOT_LIMIT`], so the bound on its exit starts
    /// after that.
    pub(super) fn ending_due(&mut self, generation: PeerGeneration) {
        let held = self.core.links.take(generation, ChildState::exited);
        let Some((peer, Closing { ended, bound })) = held else {
            return;
        };
        match bound {
            Bound::Closed { .. } => {
                let bound = SNAPSHOT_LIMIT.saturating_add(TERMINATED_BOUND);
                let at = after(self.core.now, bound);
                let bound = Bound::Terminated {
                    _until: self.core.timers.at(at, Timed::Ending(generation)),
                };
                let state = ChildState::Ending(Closing { ended, bound });
                self.core.links.put(peer, generation, state);
                self.effects.push(Effect::Act(ShellAct::EndChild {
                    generation,
                    why: EndWhy::Hung,
                }));
            }
            Bound::Terminated { .. } => {
                self.log_own(Decision::Defect(Defect::NeverExited(generation)));
                self.exited_at(peer, ended);
            }
        }
    }

    /// The child `generation` exited: the address's half of its end, which
    /// counts a failure at its pipe's end's time, but for a program gone.
    pub(super) fn exited(&mut self, generation: PeerGeneration, end: ChildEnd) {
        self.log_own(Decision::Exited(generation, end));
        if end == ChildEnd::Deliberate(ReaderEnd::Malformed) {
            self.log_own(Decision::Defect(Defect::WroteMalformed(generation)));
        }
        // The shell waits for an exit only once Core has closed the pipe,
        // but the exit alone ends the record: a child still up is closed
        // here, and one already ending is left as it is.
        self.close(generation, Gone::Reader);
        let held = self.core.links.take(generation, ChildState::exited);
        // With no ending child of it, the shell releases its resources.
        let Some((peer, Closing { ended, .. })) = held else {
            return;
        };
        if let Peer::Outpost(run) = peer {
            self.effects
                .push(Effect::Tell(Tell::OutpostEnded(run, end)));
            if end.program_gone() {
                return self.queue(peers::Job(Became::Gone(run)).into());
            }
        }
        self.exited_at(peer, ended);
    }

    /// Gives each request of a child that ended its ending. A job that names
    /// one of the child's objects runs, and what it asks is not sent.
    fn all_ended(&mut self, ended: impl Iterator<Item = Ended>) {
        for ended in ended {
            self.ended(ended);
        }
    }
}
