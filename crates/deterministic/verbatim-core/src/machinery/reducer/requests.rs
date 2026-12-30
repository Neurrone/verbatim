//! The requests out: each one sent, withdrawn, answered or refused, and its
//! answer delivered to what asked it.

use verbatim_model::TraceId;
use verbatim_model::objects::Probe;
use verbatim_protocol::cause::Began;
use verbatim_protocol::peer::batch::Malformed;
use verbatim_protocol::peer::{
    CancelReason, HeldView, PeerGeneration, ProcessKey, RequestHead, RequestNumber, Spent, Time,
    Unanswered,
};

use super::acts::Tell;
use super::decisions::{Decision, Defect, PlanFault, Unsendable, WatchEnd};
use super::inputs::Effect;
use super::launches::EndedBy;
use super::{Readiness, Shared};
use crate::machinery::focus;
use crate::machinery::links::{
    Asking, Child, ChildState, Deliver, Delivered, Ending, GenerationRecord, Halt, Out, Owner,
    Pair, Paired, Peer, Posed, Replied, Unsent, most_held,
};
use crate::machinery::thing::Reader;
use crate::machinery::tickets::{Awaited, Timed};

impl Shared {
    // Requests.

    /// Ends the request `number` from Core's side.
    pub(super) fn withdraw(&mut self, number: RequestNumber, reason: CancelReason, why: Halt) {
        self.settle(number, EndedBy::Core(reason), Err(why));
    }

    /// Ends the request `number`, if it is out, and hands its owner that
    /// ending.
    pub(super) fn settle(&mut self, number: RequestNumber, by: EndedBy, ending: Ending) {
        let Some((out, sent_to)) = self.core.links.take(number) else {
            return;
        };
        let (from, spent) = match by {
            EndedBy::Peer(from, spent) => {
                // A bare "not there" can come while the call is still stuck.
                if let (Ok(_), Some(about), Some(up)) =
                    (&ending, out.about(), self.core.links.up(from))
                {
                    up.returned(number, &about);
                }
                (Some(from), Some(spent))
            }
            EndedBy::Core(reason) => {
                self.cancel(&out, number, sent_to, reason);
                (None, None)
            }
            EndedBy::Shell => (None, None),
        };
        self.deliver(out, number, (from, spent), ending);
    }

    /// Has the peer told, at the end of the step, that Core no longer
    /// awaits `out`.
    pub(super) fn cancel(
        &mut self,
        out: &Out,
        number: RequestNumber,
        sent_to: Option<PeerGeneration>,
        reason: CancelReason,
    ) {
        if let Some(up) = sent_to.and_then(|generation| self.core.links.up(generation)) {
            // A follow may be open, and have no call: stopping it then does
            // nothing.
            if let (CancelReason::Withdrawn, Some(about)) = (reason, out.about()) {
                up.withdrawn.push((number, about));
            }
            up.cancels.push((number, reason));
        }
    }

    /// Hands a request's owner its one ending, with the peer that answered
    /// and what it spent on it, if one did: the front entry and the reducer
    /// at once, the front entry's figures counting it, a record by a job. A
    /// watch's is logged alone.
    pub(super) fn deliver(
        &mut self,
        out: Out,
        number: RequestNumber,
        (from, spent): (Option<PeerGeneration>, Option<Spent>),
        ending: Ending,
    ) {
        let asked = out.trace;
        match out.owner {
            Owner::Front(deliver, turn) => {
                let (delivered, probes) = self.parse(deliver, (from, out.program, asked), ending);
                let malformed = delivered.malformed;
                self.core.verdicts.write(probes, self.core.now);
                self.refused(from, asked, malformed);
                let mut turn = turn.borrow_mut();
                if let Some(answered) = turn.run.waits.answered() {
                    turn.run.waits = answered;
                }
                let counted = turn.delivered(out.sent, self.core.now, spent);
                drop(turn);
                self.spoiled(asked, counted);
            }
            Owner::Call(deliver) => {
                let (Delivered { outcome, malformed }, probes) =
                    self.parse(deliver, (from, out.program, asked), ending);
                // Before the request's job resumes, whether or not the job
                // reads them.
                self.core.verdicts.write(probes, self.core.now);
                self.refused(from, asked, malformed);
                let cause = self.cause_joined(Began::Core(self.core.now), asked);
                self.result(Awaited::Request(number), outcome, cause);
            }
            Owner::Watch(_) => {
                let how = match ending {
                    Err(Halt::Ended) => WatchEnd::Followed,
                    Err(Halt::Refused) => WatchEnd::Refused,
                    Err(Halt::Unanswered(why)) => WatchEnd::Unanswered(why),
                    Ok(_) | Err(Halt::Withdrawn) => {
                        self.refused(from, asked, Some(Malformed::Kind));
                        WatchEnd::Unanswered(Unanswered::Malformed)
                    }
                };
                self.log_of(asked, Decision::WatchEnded(number, how));
            }
            Owner::Ping(probed) => self.judge(probed, asked, &ending),
            Owner::Registration(_) if matches!(ending, Ok(Replied::Idle)) => {
                if let Readiness::Waiting { registered, .. } = &mut self.core.reducer.readiness {
                    *registered = true;
                }
                // The listener lets go of a focus that comes before its registration is
                // made, so a focus known by then, or read then, can be older than one no
                // one told. With none, the start's own read finds it.
                let focus_is_older = self.core.peers.has_failed(Peer::Listener)
                    || self.core.focus.focused().is_some()
                    || self.jobs.focus_waits()
                    || self.jobs.round_runs(&self.core.queue);
                if focus_is_older {
                    self.queue(focus::Job::retake(focus::RetakenAfter::NewListener).into());
                }
            }
            Owner::Registration(listener) => self.registration_failed(listener, asked, &ending),
            Owner::Barrier(reader) => {
                let answered = match &ending {
                    Ok(Replied::Idle) | Err(Halt::Unanswered(Unanswered::ReaderEnded)) => true,
                    Ok(Replied::Steps(_) | Replied::Pong(_)) => {
                        self.refused(from, asked, Some(Malformed::Kind));
                        false
                    }
                    Err(Halt::Unanswered(_) | Halt::Ended | Halt::Refused | Halt::Withdrawn) => {
                        false
                    }
                };
                self.barrier_ended(reader, answered);
            }
            Owner::Control(deliver) => {
                let (Delivered { outcome, malformed }, _) =
                    self.parse(deliver, (from, out.program, asked), ending);
                self.refused(from, asked, malformed);
                self.effects.push(Effect::Answer(outcome));
            }
        }
    }

    /// Has `deliver` parse what the request of the program `program`, of
    /// trace `trace`, ended with, the references in its steps' results held as the objects of
    /// the peer that answered, `from`, with the probes the answer says were
    /// made: none of one that did not parse.
    fn parse<T>(
        &mut self,
        deliver: Deliver<T>,
        (from, program, trace): (Option<PeerGeneration>, Option<ProcessKey>, TraceId),
        ending: Ending,
    ) -> (Delivered<T>, Vec<Probe>) {
        let halt = match (ending, from) {
            (Ok(Replied::Steps(results)), Some(from)) => {
                if let Some(linked) = self.core.links.linked(from) {
                    let probes = results.probes();
                    let delivered = deliver(Ok((results, linked.objects.holding(program))));
                    let parsed = delivered.malformed.is_none();
                    return (delivered, if parsed { probes } else { Vec::new() });
                }
                self.log_of(trace, Decision::Defect(Defect::NoLink(from)));
                Unanswered::Malformed.into()
            }
            // No result of another kind answers steps, and none comes of no
            // peer.
            (Ok(Replied::Pong(_) | Replied::Idle | Replied::Steps(_)), _) => Halt::Refused,
            (Err(halt), _) => halt,
        };
        (deliver(Err(halt)), Vec::new())
    }

    fn refused(
        &mut self,
        from: Option<PeerGeneration>,
        trace: TraceId,
        malformed: Option<Malformed>,
    ) {
        if let (Some(from), Some(malformed)) = (from, malformed) {
            self.log_of(trace, Decision::Malformed(from, Some(malformed)));
        }
    }

    /// The run of `reader` to ask, with its pair, which is started if it is
    /// a program's that is not run.
    fn run_of(&mut self, reader: Reader) -> Result<(PeerGeneration, Pair), Unanswered> {
        let peer = match reader {
            // No outpost can be opened in a process no one can open.
            Reader::None | Reader::Program(ProcessKey::Unopenable(_)) => {
                return Err(Unanswered::NotThere);
            }
            // A generation whose pipe is closed keeps nothing, whether or
            // not its child has exited yet.
            Reader::Run(run) => {
                let child = self.core.links.child(run);
                let open = child.filter(|(_, child)| !child.ending());
                return open
                    .map(|(peer, _)| (run, Pair::of(peer)))
                    .ok_or(Unanswered::NotThere);
            }
            Reader::Program(ProcessKey::Run(run)) => Peer::Outpost(run),
            Reader::Plain => Peer::Listener,
        };
        // Its ending child is no one's to wait for: the address's next run
        // starts at its exit, and serves the next request.
        if self.core.links.ends(peer) {
            return Err(Unanswered::ReaderEnded);
        }
        self.run_peer(peer);
        let run = self
            .core
            .links
            .serving(peer)
            .ok_or(Unanswered::ReaderEnded)?;
        Ok((run, Pair::of(peer)))
    }

    /// Asks `reader` what the running job posed, whose results `owner` takes,
    /// on the trace `trace`, which the request takes. It is awaited until
    /// `due`, or for as long as it lasts.
    pub(in crate::machinery) fn ask<T>(
        &mut self,
        (reader, trace): (Reader, TraceId),
        posed: Posed<T>,
        due: Option<Time>,
        owner: impl FnOnce(T) -> Owner,
    ) {
        let run = self.run_of(reader);
        let peer = run
            .as_ref()
            .ok()
            .and_then(|(run, _)| Some(self.core.links.child(*run)?.0));
        let mut names = Vec::new();
        let asked = run.map_err(NotAsked::Unanswered).and_then(|(to, pair)| {
            let question = posed.asked.map_err(NotAsked::Malformed)?;
            let (asking, taken) = question.to(to);
            if taken.unheld {
                let unheld = Defect::Unheld(posed.number);
                self.log_of(trace, Decision::Defect(unheld));
            }
            names = taken.holds;
            Ok((to, pair.ask(asking)))
        });
        let window = names.iter().find_map(|object| object.window().cloned());
        let program = peer.and_then(Peer::program);
        let program = program.or_else(|| names.first()?.program());
        let mut out = Out {
            owner: owner(posed.deliver),
            _names: names,
            program,
            // A plain window is read with no call into its application, so
            // no hang check judges it.
            window: posed
                .window
                .or(window)
                .filter(|window| !window.process.is_plain()),
            sent: self.core.now,
            due: None,
            trace,
        };
        match asked {
            Ok((generation, Ok(paired))) => {
                let timer = |at| self.core.timers.at(at, Timed::Request(posed.number));
                out.due = due.map(timer);
                let unsent = Unsent {
                    number: posed.number,
                    deadline: due,
                    ask: paired,
                    out,
                };
                self.post(generation, unsent);
            }
            // As the reader would refuse it.
            Ok((_, Err(Asking::Steps(_) | Asking::Follow(_)))) => {
                let unsent = PlanFault::unsent(posed.number, Unsendable::Unpaired);
                self.log_of(trace, Decision::Defect(Defect::Plan(unsent)));
                self.deliver(out, posed.number, (None, None), Err(Halt::Refused));
            }
            Err(NotAsked::Malformed(malformed)) => {
                let why = Unsendable::Malformed(malformed);
                let unsent = PlanFault::unsent(posed.number, why);
                self.log_of(trace, Decision::Defect(Defect::Plan(unsent)));
                let why = Unanswered::Malformed;
                self.deliver(out, posed.number, (None, None), Err(why.into()));
            }
            Err(NotAsked::Unanswered(why)) => {
                self.deliver(out, posed.number, (None, None), Err(why.into()));
            }
        }
    }

    /// Asks for the reducer itself, on a trace it begins here.
    pub(in crate::machinery) fn post_own(
        &mut self,
        generation: PeerGeneration,
        ask: Paired,
        owner: Owner,
        at: Option<Time>,
    ) -> RequestNumber {
        let number = self.core.mint();
        let due = at.map(|at| self.core.timers.at(at, Timed::Request(number)));
        let unsent = Unsent {
            number,
            deadline: at,
            ask,
            out: Out {
                owner,
                _names: Vec::new(),
                program: None,
                window: None,
                sent: self.core.now,
                due,
                trace: self.own_cause().trace(),
            },
        };
        self.post(generation, unsent);
        number
    }

    /// Sends a request, or keeps it until its peer is ready.
    pub(super) fn post(&mut self, generation: PeerGeneration, unsent: Unsent) {
        if let Some((
            _,
            Child {
                state: ChildState::Starting { requests, .. },
                ..
            },
        )) = self.core.links.child(generation)
        {
            requests.push(unsent);
            return;
        }
        self.send(generation, unsent);
    }

    /// Sends a request to the linked child `generation` as its pair's
    /// message, the one place an ask becomes one; ends it as one whose
    /// reader ended when the child has no pipe.
    pub(super) fn send(&mut self, generation: PeerGeneration, unsent: Unsent) {
        let Unsent {
            number,
            deadline,
            ask,
            mut out,
        } = unsent;
        // The wait for its reader to start, if it waited, counts for the
        // job that awaits it, before its time is overwritten.
        if let Owner::Front(_, turn) = &out.owner {
            let mut turn = turn.borrow_mut();
            let counted = turn.started_reader(out.sent, self.core.now);
            drop(turn);
            self.spoiled(out.trace, counted);
        }
        out.sent = self.core.now;
        let window = out.judged_by().map(|window| window.handle);
        let Some((_, linked, open)) = self.core.links.sending(generation) else {
            let ended = Unanswered::ReaderEnded.into();
            self.deliver(out, number, (None, None), Err(ended));
            return;
        };
        let head = RequestHead {
            number,
            deadline,
            trace: out.trace,
        };
        let held = match window {
            // The shell may refuse to send it, so it tells the peer nothing
            // for certain.
            Some(_) => held(generation, linked, &mut self.effects),
            None => tell_held(generation, linked, &mut self.effects),
        };
        linked.out.insert(number, out);
        let message = ask.message(head, held);
        open.send(&mut self.effects, message, window);
    }
}

/// What Core holds of the objects of `generation`, whose link is `linked`,
/// as a message is sent it; a reader's first count past the most it may hold
/// is logged in `effects`.
pub(super) fn held(
    generation: PeerGeneration,
    linked: &mut GenerationRecord,
    effects: &mut Vec<Effect>,
) -> HeldView {
    linked.objects.prune();
    let ids = linked.objects.ids();
    let handled = linked.counted.through();
    let many = ids.len() > most_held();
    if many && !std::mem::replace(&mut linked.crowded, true) {
        let many = Decision::ManyHeld(generation, ids.len());
        effects.push(Effect::Tell(Tell::Decided(None, many)));
    }
    HeldView { handled, ids }
}

/// The same, in a message sure to be sent, which then tells the reader
/// what Core has stepped.
pub(super) fn tell_held(
    generation: PeerGeneration,
    linked: &mut GenerationRecord,
    effects: &mut Vec<Effect>,
) -> HeldView {
    let held = held(generation, linked, effects);
    linked.told = held.handled;
    linked.asks_stale = false;
    held
}

/// The requests that waited for a starting child, by their numbers.
pub(super) fn unsent(requests: Vec<Unsent>) -> impl Iterator<Item = (RequestNumber, Out)> {
    requests
        .into_iter()
        .map(|unsent| (unsent.number, unsent.out))
}

/// A child's message Core does not take.
pub(super) struct NotTaken;

/// Why a posed plan was not asked of its reader.
enum NotAsked {
    /// No reader serves it, for this reason.
    Unanswered(Unanswered),
    /// It breaks this rule of the protocol.
    Malformed(Malformed),
}
