//! The requests out as the reducer makes and ends them: which reader each goes
//! to, its message written, and its ending given to what asked it. What is out,
//! and how each ends once, is [`requests`](crate::machinery::requests)'.

use verbatim_model::TraceId;
use verbatim_protocol::cause::Began;
use verbatim_protocol::peer::batch::Malformed;
use verbatim_protocol::peer::{
    HeldView, PeerGeneration, ProcessKey, RequestNumber, Time, Unanswered,
};

use super::acts::Tell;
use super::decisions::{Decision, Defect, PlanFault, WatchEnd};
use super::inputs::Effect;
use super::{Readiness, Shared};
use crate::machinery::focus;
use crate::machinery::jobs::tickets::{Awaited, Timed};
use crate::machinery::processes::links::{ChildState, Open, Peer};
use crate::machinery::processes::question_subject::Reader;
use crate::machinery::requests::{
    Ended, Ending, Given, Gone, Halt, Holds, Owner, Pair, Paired, Posed, Probes, Replied, Sent,
    Turned, Unsent,
};

impl Shared {
    // Requests.

    /// Ends the request `number`, if it is out, as `ending` says.
    pub(super) fn end(&mut self, number: RequestNumber, ending: Ending) {
        if let Some(ended) = self.core.links.end(number, ending) {
            self.ended(ended);
        }
    }

    /// Gives what awaited the request `ended` its one ending: the front entry
    /// and the reducer at once, the front entry's figures counting it, a
    /// record by a job. A watch's is logged alone.
    pub(in crate::machinery) fn ended(&mut self, ended: Ended) {
        let (trace, now) = (ended.trace, self.core.now);
        let from = ended.answered.map(|(from, _)| from);
        match ended.given {
            Given::Front(probes, turn) => {
                self.probed(from, trace, probes);
                self.answered(ended.number);
                let spent = ended.answered.map(|(_, spent)| spent);
                let counted = turn.borrow_mut().delivered(ended.sent, now, spent);
                self.spoiled(trace, counted);
            }
            Given::Call((job, probes)) => {
                // Before the request's job resumes, whether or not the job
                // reads them.
                self.probed(from, trace, probes);
                let cause = self.cause_joined(Began::Core(now), trace);
                self.result(Awaited::Request(ended.number), job, cause);
            }
            Given::Control((answer, probes)) => {
                self.refused(from, trace, probes.err());
                self.effects.push(Effect::Answer(answer));
            }
            Given::Watch(reply) => {
                let how = match reply {
                    Err(Halt::Ended) => WatchEnd::Followed,
                    Err(Halt::Refused) => WatchEnd::Refused,
                    Err(Halt::Unanswered(why)) => WatchEnd::Unanswered(why),
                    Ok(_) | Err(Halt::Withdrawn) => {
                        self.refused(from, trace, Some(Malformed::Kind));
                        WatchEnd::Unanswered(Unanswered::Malformed)
                    }
                };
                self.log_of(trace, Decision::WatchEnded(ended.number, how));
            }
            Given::Ping(run, reply) => self.judge(run, trace, &reply),
            Given::Registration(_, Ok(Replied::Idle)) => {
                if let Readiness::Waiting { registered, .. } = &mut self.core.reducer.readiness {
                    *registered = true;
                }
                // What the first one let go of before this, the start's own read finds,
                // which waits for it.
                if self.core.peers.has_failed(Peer::Listener) {
                    self.queue(focus::Job::retake(focus::RetakenAfter::NewListener).into());
                }
            }
            Given::Registration(listener, reply) => {
                self.registration_failed(listener, trace, &reply);
            }
            Given::Barrier(reader, reply) => {
                let answered = match &reply {
                    Ok(Replied::Idle) | Err(Halt::Unanswered(Unanswered::ReaderEnded)) => true,
                    Ok(Replied::Steps(_) | Replied::Pong(_)) => {
                        self.refused(from, trace, Some(Malformed::Kind));
                        false
                    }
                    Err(Halt::Unanswered(_) | Halt::Ended | Halt::Refused | Halt::Withdrawn) => {
                        false
                    }
                };
                self.barrier_ended(reader, answered);
            }
        }
    }

    /// Writes the verdicts of `probes`, which an answer of `from` says were
    /// made, or logs why the answer did not parse.
    fn probed(&mut self, from: Option<PeerGeneration>, trace: TraceId, probes: Probes) {
        let malformed = probes.as_ref().err().copied();
        self.core
            .verdicts
            .write(probes.unwrap_or_default(), self.core.now);
        self.refused(from, trace, malformed);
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

    /// The run of `reader` to ask, with its peer, which is started if it is
    /// a program's that is not run.
    fn run_of(&mut self, reader: Reader) -> Result<(PeerGeneration, Peer), Gone> {
        let peer = match reader {
            // No outpost can be opened in a process no one can open.
            Reader::None | Reader::Program(ProcessKey::Unopenable(_)) => {
                return Err(Gone::Program);
            }
            // A generation whose pipe is closed keeps nothing, whether or
            // not its child has exited yet.
            Reader::Run(run) => {
                let child = self.core.links.child(run);
                let open = child.filter(|(_, child)| !child.ending());
                return open.map(|(peer, _)| (run, peer)).ok_or(Gone::Program);
            }
            Reader::Program(ProcessKey::Run(run)) => Peer::Outpost(run),
            Reader::Plain => Peer::Listener,
        };
        // Its ending child is no one's to wait for: the address's next run
        // starts at its exit, and serves the next request.
        if self.core.links.ends(peer) {
            return Err(Gone::Reader);
        }
        self.run_peer(peer);
        let run = self.core.links.serving(peer).ok_or(Gone::Reader)?;
        Ok((run, peer))
    }

    /// Asks `reader` what the running job posed, on the trace `trace`, which the
    /// request takes. It is awaited until `due`, or for as long as it lasts.
    pub(in crate::machinery) fn ask(
        &mut self,
        (reader, trace): (Reader, TraceId),
        posed: Posed,
        due: Option<Time>,
    ) {
        let (run, peer) = match self.run_of(reader) {
            Ok(to) => to,
            Err(why) => {
                let made = (trace, self.core.now);
                return self.ended(posed.unasked(made, Ending::ReaderGone(why)));
            }
        };
        let number = posed.number;
        let timers = &mut self.core.timers;
        let limit = || due.map(|at| (at, timers.at(at, Timed::Request(number))));
        let Turned { unheld, unsent } = posed.to(
            (run, Pair::of(peer)),
            peer.program(),
            (trace, self.core.now),
            limit,
        );
        if unheld {
            self.log_of(trace, Decision::Defect(Defect::Unheld(number)));
        }
        match unsent {
            Ok(unsent) => self.post(run, unsent),
            Err((why, ended)) => {
                let fault = PlanFault::unsent(number, why);
                self.log_of(trace, Decision::Defect(Defect::Plan(fault)));
                self.ended(ended);
            }
        }
    }

    /// Asks for the reducer itself, on a trace it begins here, awaited until
    /// `at`.
    pub(in crate::machinery) fn post_own(
        &mut self,
        generation: PeerGeneration,
        ask: Paired,
        owner: Owner,
        at: Time,
    ) -> RequestNumber {
        let number = self.core.mint();
        let timer = self.core.timers.at(at, Timed::Request(number));
        let made = (self.own_cause().trace(), self.core.now);
        self.post(
            generation,
            Unsent::own((number, at, timer), ask, owner, made),
        );
        number
    }

    /// Sends a request, or keeps it until its peer is ready; ends it as one
    /// whose reader ended when its child has no pipe.
    pub(in crate::machinery) fn post(&mut self, generation: PeerGeneration, unsent: Unsent) {
        let now = self.core.now;
        if let Some((_, child)) = self.core.links.child(generation)
            && let ChildState::Starting { requests, .. } = &mut child.state
        {
            return requests.push(unsent);
        }
        // The wait for its reader to start, if it waited, counts for the
        // job that awaits it.
        if let Some((turn, made, trace)) = unsent.front() {
            let counted = turn.borrow_mut().started_reader(made, now);
            self.spoiled(trace, counted);
        }
        let Some((_, linked, open)) = self.core.links.sending(generation) else {
            return self.ended(unsent.reader_gone(Gone::Reader));
        };
        write(open, linked.send(unsent, now), &mut self.effects);
    }
}

/// Writes the request `sent` through `open`, as its pair's message: the one
/// place an ask becomes one.
pub(in crate::machinery) fn write(open: &Open, sent: Sent, effects: &mut Vec<Effect>) {
    let held = told(sent.holds, effects);
    open.send(effects, sent.ask.message(sent.head, held), sent.window);
}

/// What a message tells its run that Core holds of its objects; a run's first
/// count past the most it may hold is logged in `effects`.
pub(super) fn told(holds: Holds, effects: &mut Vec<Effect>) -> HeldView {
    let Holds { view, crowded } = holds;
    if let Some(run) = crowded {
        let many = Decision::ManyHeld(run, view.ids.len());
        effects.push(Effect::Tell(Tell::Decided(None, many)));
    }
    view
}

/// A child's message Core does not take.
pub(super) struct NotTaken;
