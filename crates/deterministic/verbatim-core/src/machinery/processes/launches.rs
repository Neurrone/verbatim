//! The readers' lives: each one launched, opened, assigned to a program, closed
//! and run again.

use std::collections::BTreeMap;

use verbatim_model::{HANDLING_DEADLINE, Pid};
use verbatim_protocol::peer::end::{
    ChildEnd, EndWhy, ReaderEnd, SHUTDOWN_LIMIT, SNAPSHOT_LIMIT, TERMINATED_BOUND,
};
use verbatim_protocol::peer::{
    CancelReason, Counted, Handled, HeldObjects, Outcome, PeerGeneration, ProcessKey, ProcessRun,
    RequestNumber, Spent, Time, ToUnstartedListener, Unanswered,
};

use super::links::{
    Bound, Child, ChildKind, ChildState, Closing, Deadline, Ending, GenerationRecord, Halt,
    Integrity, Launch, LaunchTicket, Launched, Life, Open, Out, Owner, Pair, Peer, Pooled, Replied,
    ToChild, Unsent,
};
use super::peers::{self, Became};
use crate::machinery::focus;
use crate::machinery::jobs::tickets::{Timed, after};
use crate::machinery::reducer::{
    Decision, Defect, Dropped, Effect, POOL, Readiness, SILENT_FOR, Shared, ShellAct, Tell,
    Unopened, unsent,
};
use crate::machinery::settings_apps_and_rules::applications;

impl Shared {
    // Peers.

    /// Runs `peer`, unless Core wants it run already.
    pub(in crate::machinery) fn run_peer(&mut self, peer: Peer) {
        if !self.core.peers.wants(peer) {
            self.run_anew(peer);
        }
    }

    /// Runs `peer` anew, at its empty address: the listener is launched,
    /// and a program's outpost opens its program first.
    pub(in crate::machinery) fn run_anew(&mut self, peer: Peer) {
        // A quitting Core runs no child.
        if self.core.links.holds(peer) || self.quitting() {
            return;
        }
        self.core.peers.served(peer, self.core.now);
        let generation = PeerGeneration(self.core.mint());
        let launch = match peer {
            Peer::Listener => {
                self.effects.push(Effect::Act(ShellAct::Launch {
                    ticket: LaunchTicket::new(generation),
                    kind: ChildKind::Listener,
                }));
                Launch::Pending
            }
            Peer::Outpost(run) => {
                self.effects.push(Effect::Open(generation, run));
                Launch::Opening
            }
            // The pool's rule launches them, at the end of the step.
            Peer::UnassignedOutpost => return,
        };
        let state = ChildState::Starting {
            requests: Vec::new(),
            deadline: self.start_deadline(generation),
            launch,
        };
        self.core.links.start(peer, Child { generation, state });
    }

    /// The deadline of a child started now: a process not ready a due
    /// time after its launch is ended.
    fn start_deadline(&mut self, generation: PeerGeneration) -> Deadline {
        let at = after(self.core.now, HANDLING_DEADLINE);
        Deadline {
            at,
            _timer: self.core.timers.at(at, Timed::Start(generation)),
        }
    }

    /// The pool's rule, run at the end of every step: while Verbatim's own
    /// outpost is up and the pool waits out no failure, it holds two
    /// outposts with no program, an ending one counted until its exit.
    pub(in crate::machinery) fn fill_pool(&mut self) {
        if !self.core.links.is_up(Peer::Outpost(self.core.own)) || self.quitting() {
            return;
        }
        while self.core.peers.runs(Peer::UnassignedOutpost) && self.core.links.pool().0 < POOL {
            let generation = PeerGeneration(self.core.mint());
            self.effects.push(Effect::Act(ShellAct::Launch {
                ticket: LaunchTicket::new(generation),
                kind: ChildKind::Outpost,
            }));
            let state = ChildState::Starting {
                requests: Vec::new(),
                deadline: self.start_deadline(generation),
                launch: Launch::Pending,
            };
            let child = Child { generation, state };
            self.core.links.start(Peer::UnassignedOutpost, child);
        }
    }

    /// Says Core is ready, once, when every fact of its readiness holds;
    /// checked at the end of every step, since children come up out of turn.
    pub(in crate::machinery) fn say_ready(&mut self) {
        if self.core.reducer.readiness == Readiness::Focusing
            && self.core.reducer.speech_settings.runs()
            && self.up()
            && self.core.focus.focused().is_some()
        {
            self.core.reducer.readiness = Readiness::Said;
            self.effects.push(Effect::Ready);
        }
    }

    /// Whether Core's own outpost and two of the pool are up.
    fn up(&self) -> bool {
        let links = &self.core.links;
        links.is_up(Peer::Outpost(self.core.own)) && links.pool().1 >= POOL
    }

    /// Whether the first listener has yet to answer its registration, before which no
    /// focus is taken from an event: the listener lets go of the UI Automation ones, so
    /// a window told of then would stand for the focus in it, which no one told. The
    /// start's own read, which waits for the answer, finds what has the focus by then.
    /// NVDA sets its hooks only once its handlers are added, and waits two seconds at
    /// most for that (`core.py` 896 and 904, `UIAHandler/__init__.py` 568 to 574); here
    /// a registration not made by its deadline ends the listener, and the next one's
    /// events are taken at once.
    pub(in crate::machinery) fn awaits_first_registration(&self) -> bool {
        let waits = matches!(
            self.core.reducer.readiness,
            Readiness::Waiting {
                registered: false,
                ..
            }
        );
        waits && !self.core.peers.has_failed(Peer::Listener)
    }

    /// Queues the startup focus job once every fact of readiness but the
    /// committed focus holds, as NVDA queues `_setInitialFocus` once its
    /// handlers are up, behind any focus already queued (`core.py` 983).
    /// Checked as each step's input is taken, since those facts change only
    /// by inputs, so the job runs in that step.
    pub(in crate::machinery) fn queue_initial_focus(&mut self) {
        let waiting = Readiness::Waiting {
            hooked: true,
            registered: true,
        };
        if self.core.reducer.readiness == waiting && self.up() {
            self.core.reducer.readiness = Readiness::Focusing;
            self.queue(focus::Job::initial().into());
        }
    }

    /// The program of the outpost `generation` was opened: the oldest
    /// outpost of the pool that is up is given it, or one is launched, its
    /// assignment owed.
    pub(in crate::machinery) fn opened(
        &mut self,
        generation: PeerGeneration,
        run: ProcessRun,
        integrity: Integrity,
    ) {
        let opening = |child: &Child| {
            matches!(
                child.state,
                ChildState::Starting {
                    launch: Launch::Opening,
                    ..
                }
            )
        };
        let held = self.core.links.child(generation);
        if !held.is_some_and(|(peer, child)| peer == Peer::Outpost(run) && opening(child)) {
            return;
        }
        self.core.peers.opened(run, integrity);
        // A program that only an outpost's answer named is told of here first:
        // it is recorded as any, so that its exit is watched.
        let key = ProcessKey::Run(run);
        if !self.core.applications.holds(key) {
            self.queue(applications::Job(applications::Told::Started(key)).into());
        }
        if let Some(taken) = self.core.links.take_unassigned() {
            return self.assign(generation, run, taken);
        }
        let deadline = self.start_deadline(generation);
        let Some((
            _,
            Child {
                state:
                    ChildState::Starting {
                        launch,
                        deadline: due,
                        ..
                    },
                ..
            },
        )) = self.core.links.child(generation)
        else {
            return;
        };
        *launch = Launch::Pending;
        *due = deadline;
        self.effects.push(Effect::Act(ShellAct::Launch {
            ticket: LaunchTicket::new(generation),
            kind: ChildKind::Outpost,
        }));
    }

    /// Gives the program `run`, opened for the child `opening`, the outpost
    /// `taken` from the pool, in one transition: it
    /// becomes the program's child, is written its assignment and then what
    /// waited for `opening`, which is dropped unlaunched.
    fn assign(&mut self, opening: PeerGeneration, run: ProcessRun, taken: Pooled) {
        // What waited for the opening child moves to the outpost taken; with
        // none, the taken outpost goes back to the pool, its open pipe kept.
        let Some((
            _,
            Child {
                state: ChildState::Starting { requests, .. },
                ..
            },
        )) = self.core.links.remove(opening)
        else {
            return self.core.links.put_back(taken);
        };
        let rules = self.core.rules.newest().window_rules();
        let links = &mut self.core.links;
        let generation = links.assign(taken, (run, rules), &mut self.effects);
        for unsent in requests {
            self.post(generation, unsent);
        }
        self.queue(focus::Job::reattach(run).into());
    }

    /// The program of the outpost `generation` could not be opened: it is
    /// gone, and so is what Core wants of it.
    pub(in crate::machinery) fn unopened(&mut self, generation: PeerGeneration, why: Unopened) {
        // One given up as it was opened has ended already.
        let Some((peer, Child { generation, state })) = self.core.links.remove(generation) else {
            return;
        };
        let requests = match state {
            ChildState::Starting {
                requests,
                launch: Launch::Opening,
                ..
            } => requests,
            state @ (ChildState::Starting { .. }
            | ChildState::Up { .. }
            | ChildState::Ending(_)) => {
                return self.core.links.start(peer, Child { generation, state });
            }
        };
        self.log_own(Decision::NotOpened(peer, generation, why));
        self.answer_all(unsent(requests).collect(), Unanswered::NotThere);
        if let Peer::Outpost(run) = peer {
            self.queue(peers::Job(Became::Gone(run)).into());
        }
    }

    /// The child `generation`'s process runs: a listener is told its rules, an
    /// outpost its program with the rules, if it has one, and it is then
    /// asked whether it is up. One Core no longer holds pending is ended
    /// unwritten: its launch's ticket comes back once, so a child held is
    /// pending, and any other is ended rather than left running.
    pub(in crate::machinery) fn launched(&mut self, open: Open, pid: Pid) {
        let generation = open.generation();
        let held = self.core.links.remove(generation);
        let (peer, requests, deadline) = match held {
            Some((
                peer,
                Child {
                    state:
                        ChildState::Starting {
                            requests,
                            deadline,
                            launch: Launch::Pending,
                        },
                    ..
                },
            )) => (peer, requests, deadline),
            held => {
                if let Some((peer, child)) = held {
                    self.core.links.start(peer, child);
                }
                self.effects.push(Effect::ClosePipe(open));
                self.effects.push(Effect::Act(ShellAct::EndChild {
                    generation,
                    why: EndWhy::Unwanted,
                }));
                return;
            }
        };
        let probe = self.core.mint();
        let link = GenerationRecord {
            out: BTreeMap::new(),
            counted: Counted::default(),
            told: Handled::NoneYet,
            withdrawn: Vec::new(),
            cancels: Vec::new(),
            objects: HeldObjects::of(generation),
            asks_stale: false,
            crowded: false,
            life: Life::Probed(probe),
        };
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
        let due = deadline.at;
        let launch = Launch::Launched(Box::new(Launched {
            child: pid,
            open,
            link,
        }));
        let state = ChildState::Starting {
            requests,
            deadline,
            launch,
        };
        self.core.links.start(peer, Child { generation, state });
        let trace = self.own_cause().trace();
        // Its deadline is the start's, whose own timer ends it.
        let ping = Unsent {
            number: probe,
            deadline: Some(due),
            ask: Pair::of(peer).ping(),
            out: Out {
                owner: Owner::Ping(generation),
                _names: Vec::new(),
                program: None,
                window: None,
                sent: self.core.now,
                due: None,
                trace,
            },
        };
        self.send(generation, ping);
    }

    /// The child `generation` answered its first `Ping`: it is up, and sent
    /// what waited for it.
    pub(in crate::machinery) fn ready(&mut self, generation: PeerGeneration) {
        let at = after(self.core.now, SILENT_FOR);
        let Some((peer, child)) = self.core.links.remove(generation) else {
            return;
        };
        let ChildState::Starting {
            requests,
            launch: Launch::Launched(launched),
            ..
        } = child.state
        else {
            return self.core.links.start(peer, child);
        };
        let Launched {
            child: pid,
            open,
            mut link,
        } = *launched;
        link.life = Life::Heard(self.core.timers.at(at, Timed::Silent(generation)));
        let state = ChildState::Up {
            link,
            child: pid,
            open,
        };
        self.core.links.start(peer, Child { generation, state });
        for unsent in requests {
            self.post(generation, unsent);
        }
        if let Peer::Outpost(run) = peer {
            self.queue(focus::Job::reattach(run).into());
        }
        if peer == Peer::Listener {
            self.ask_registration(generation);
        }
    }

    /// Ends a peer judged dead.
    pub(in crate::machinery) fn kill(&mut self, generation: PeerGeneration) {
        self.close(generation, Unanswered::ReaderEnded);
    }

    /// The listener told that `run` exited: its outpost is forgotten, so
    /// that its exit counts no failure and runs none again, and its child,
    /// in any state but ending, is ended with its requests answered as
    /// asking of a program that is not there.
    pub(in crate::machinery) fn program_exited(&mut self, run: ProcessRun) {
        let peer = Peer::Outpost(run);
        self.queue(peers::Job(Became::Gone(run)).into());
        if let Some(generation) = self.core.links.serving(peer) {
            self.close(generation, Unanswered::NotThere);
        }
    }

    /// Closes the child `generation`'s pipe, for its pipe's end, Core's
    /// judgement, its program's exit, its launch's failure or its start's
    /// deadline, its requests answered `why`: the generation's half of its
    /// end, and the focus detached. The address's half waits for its exit.
    /// One with no process yet is dropped at once with both halves of its
    /// end, and one ending already is left as it is.
    pub(in crate::machinery) fn close(&mut self, generation: PeerGeneration, why: Unanswered) {
        let ended = self.core.now;
        let at = after(ended, SHUTDOWN_LIMIT);
        // A generation no child holds has ended already.
        let Some((peer, Child { generation, state })) = self.core.links.remove(generation) else {
            return;
        };
        let (open, out) = match state {
            ChildState::Ending(closing) => {
                let state = ChildState::Ending(closing);
                return self.core.links.start(peer, Child { generation, state });
            }
            ChildState::Starting {
                requests,
                launch: Launch::Opening | Launch::Pending,
                ..
            } => {
                self.log_own(Decision::Ended(peer, generation));
                self.answer_all(unsent(requests).collect(), why);
                return self.exited_at(peer, ended);
            }
            ChildState::Starting {
                requests,
                launch: Launch::Launched(launched),
                ..
            } => {
                let Launched { open, link, .. } = *launched;
                let mut out: Vec<_> = link.out.into_iter().collect();
                out.extend(unsent(requests));
                (open, out)
            }
            ChildState::Up { link, open, .. } => (open, link.out.into_iter().collect()),
        };
        let bound = Bound::Closed {
            _until: self.core.timers.at(at, Timed::Ending(generation)),
        };
        let state = ChildState::Ending(Closing { ended, bound });
        self.core.links.start(peer, Child { generation, state });
        self.effects.push(Effect::ClosePipe(open));
        self.log_own(Decision::Ended(peer, generation));
        if peer == Peer::Listener {
            self.listener_ended(generation);
        }
        self.answer_all(out, why);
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
        self.listener_with_rules_ended(generation);
    }

    /// Queues the address's half of `peer`'s end, its pipe ended at `ended`.
    /// The pool's own is decided at once, since only the reducer's pool rule
    /// reads the pool's record, which would otherwise run before the job and
    /// launch with no backoff (Claude, 2026-12-08).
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
    pub(in crate::machinery) fn ending_due(&mut self, generation: PeerGeneration) {
        let at = after(
            self.core.now,
            SNAPSHOT_LIMIT.saturating_add(TERMINATED_BOUND),
        );
        let Some((_, child)) = self.core.links.child(generation) else {
            return;
        };
        let ChildState::Ending(Closing { bound, .. }) = &mut child.state else {
            return;
        };
        if matches!(bound, Bound::Closed { .. }) {
            *bound = Bound::Terminated {
                _until: self.core.timers.at(at, Timed::Ending(generation)),
            };
            self.effects.push(Effect::Act(ShellAct::EndChild {
                generation,
                why: EndWhy::Hung,
            }));
            return;
        }
        self.log_own(Decision::Defect(Defect::NeverExited(generation)));
        self.drop_exited(generation, None);
    }

    /// The child `generation` exited: the address's half of its end.
    pub(in crate::machinery) fn exited(&mut self, generation: PeerGeneration, end: ChildEnd) {
        self.log_own(Decision::Exited(generation, end));
        if end == ChildEnd::Deliberate(ReaderEnd::Malformed) {
            self.log_own(Decision::Defect(Defect::WroteMalformed(generation)));
        }
        // The shell waits for an exit only once Core has closed the pipe,
        // but the exit alone ends the record: a child still up is closed
        // here, and one already ending is left as it is.
        self.close(generation, Unanswered::ReaderEnded);
        self.drop_exited(generation, Some(end));
    }

    /// Drops the ending child `generation`, and queues the address's half
    /// of its end: a program gone takes its `Gone` path, and any other end
    /// counts a failure at its pipe's end's time.
    fn drop_exited(&mut self, generation: PeerGeneration, end: Option<ChildEnd>) {
        let Some((peer, ended)) = self.core.links.remove_ending(generation) else {
            // A generation no ending child holds: the shell releases its
            // resources.
            return;
        };
        if let (Peer::Outpost(run), Some(end)) = (peer, end) {
            self.effects
                .push(Effect::Tell(Tell::OutpostEnded(run, end)));
        }
        match peer {
            Peer::Outpost(run) if end.is_some_and(ChildEnd::program_gone) => {
                self.queue(peers::Job(Became::Gone(run)).into());
            }
            Peer::Outpost(_) | Peer::Listener | Peer::UnassignedOutpost => {
                self.exited_at(peer, ended);
            }
        }
    }

    /// Answers every request `out` of a child that ended with `why`. A job
    /// that names one of its objects runs, and what it asks is not sent.
    fn answer_all(&mut self, out: Vec<(RequestNumber, Out)>, why: Unanswered) {
        for (number, out) in out {
            self.deliver(out, number, (None, None), Err(why.into()));
        }
    }
}

/// What ended a request.
#[derive(Clone, Copy)]
pub(in crate::machinery) enum EndedBy {
    /// Its peer answered it, having spent this on it.
    Peer(PeerGeneration, Spent),
    /// The shell did not send it.
    Shell,
    /// Core no longer awaits it, for this reason, which its peer is told.
    Core(CancelReason),
}

/// How a request ended, by its outcome.
pub(in crate::machinery) fn ending(outcome: Outcome<Replied>) -> Ending {
    Err(match outcome {
        Outcome::Result(replied) => return Ok(replied),
        Outcome::Refused => Halt::Refused,
        Outcome::NotThere => Unanswered::NotThere.into(),
        Outcome::NotResponding => Unanswered::NotResponding.into(),
        Outcome::Ended => Halt::Ended,
    })
}
