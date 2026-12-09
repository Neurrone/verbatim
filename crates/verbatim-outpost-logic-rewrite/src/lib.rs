//! The rewrite's outpost: the reader of one application, as one reducer
//! (`docs/design/rewrite/design.md`, "An outpost"). It answers Core's
//! batches in the order they arrive, follows the objects Core names, and
//! looks for the effects of caret keys.

// Unit tests may panic, index, cast and compute freely
// (`docs/design/lints-and-unsafe.md`, section 1).
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::exit,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::string_slice,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used
    )
)]

mod watch;

use std::collections::BTreeMap;
use std::fmt::Debug;

use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::Op;
use verbatim_model::peer::window::TellWindow;
use verbatim_model::peer::{
    Answer, Ask, Assignment, CancelReason, FromOutpost, HeldView, Id, Outcome as Ending,
    OutpostAsk, OutpostResult, RequestNumber, Spent, Time, ToAssignedOutpost, ToUnassignedOutpost,
    Told, Worked,
};
use verbatim_reader_rules_rewrite::arena::Lent;
use verbatim_reader_rules_rewrite::crew::{Slot, WorkerId};
use verbatim_reader_rules_rewrite::event::{Heard, Object};
use verbatim_reader_rules_rewrite::execute::Unanswered;
use verbatim_reader_rules_rewrite::platform::CallError;
use verbatim_reader_rules_rewrite::reader::{Dump, Effect, Reader};
use verbatim_reader_rules_rewrite::registration::Following;
use verbatim_reader_rules_rewrite::role::{FollowRegistered, OutpostAsks};
use verbatim_reader_rules_rewrite::run::{Opened, Run};
use verbatim_reader_rules_rewrite::worker::{
    Completed, Job, OpenedFollow, Opening, Outcome, OutpostJob,
};

use self::watch::Watch;

/// What an outpost takes besides Core's messages, which it takes by its
/// state ([`Outpost::unassigned`], [`Outpost::assigned`]).
#[derive(Debug)]
pub enum Input<E: Debug> {
    /// What a worker's job gave, and the job's figures, which its thread
    /// took around it (`docs/design/logging-latency.md`, section 5).
    Completed(WorkerId, Outcome<E, FromOutpost>, Worked),
    /// Whether a follow's registration was made.
    Registered(FollowRegistered),
    /// An event of a follow, with the facts of its window.
    Heard(RequestNumber, TellWindow, Heard<E>),
    /// Whether a thread of the process that must not stall has.
    Stalled(bool),
    /// What was due is.
    Due,
}

/// A request Core awaits that is more than a job.
#[derive(Debug)]
enum Request {
    /// A batch between two looks for a key's effect.
    Waiting(Watch, Box<Run>),
    /// A batch whose look is given or running, from the place of its step.
    Looking(Watch, usize),
    /// A `Barrier`, answered once no work is left.
    Barrier,
    /// A follow of this node, from when it arrives.
    Following(Id, Follow),
}

/// Where a follow stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Follow {
    /// The job that finds what it registers on runs: nothing is
    /// registered.
    Opening,
    /// The registration thread makes its registration, which a `Barrier`
    /// waits for. Its end owes an `Unregister`, which the thread takes after
    /// the registration.
    Registering,
    /// Its registration is made, so its end owes an `Unregister`: even one
    /// that failed may have registered some of its elements.
    Registered,
    /// It follows an MSAA object, whose events the listener hears: nothing
    /// is registered.
    Unheard,
}

/// Whether an outpost has its program, which decides the messages it takes
/// (`docs/design/protocol.md`, change 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// It has none: it is asked how it is, and given one.
    Unassigned,
    /// It has its program, whose requests it answers.
    Assigned,
}

/// A message of Core's that the outpost's state cannot take, after which
/// it ends `Malformed`.
#[derive(Debug, PartialEq, Eq)]
pub struct Untaken(pub Stage);

/// Why an outpost with no program did not take a message of Core's.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused<X> {
    /// Its state cannot take it.
    Untaken(Untaken),
    /// It is an `Assign` whose program could not be held, for this reason.
    Unheld(X),
}

/// Its program, held as `R`, from its `Assign`: what its process holds of
/// the program's run, so that the run's id names no other process.
#[derive(Debug)]
enum Program<R> {
    /// It has none.
    Unassigned,
    /// It has its program.
    Assigned {
        #[expect(dead_code, reason = "held for the outpost's life, for its drop")]
        run: R,
    },
}

/// Holds nothing of an assigned program's run: for a root with no process
/// of its own, such as a replay's.
///
/// # Errors
///
/// Never.
#[must_use = "it is a hold"]
pub const fn hold_nothing(_: &Assignment) -> Result<(), std::convert::Infallible> {
    Ok(())
}

/// An outpost's root, which holds its program's run as `R`.
#[derive(Debug)]
pub struct Outpost<E: Debug, R = ()> {
    reader: Reader<E, FromOutpost>,
    reading: Slot,
    program: Program<R>,
    /// The requests Core awaits that are more than a job, none while it is
    /// unassigned, which is asked none.
    requests: BTreeMap<RequestNumber, Request>,
}

impl<E: Clone + Debug, R> Default for Outpost<E, R> {
    fn default() -> Self {
        let mut reader = Reader::default();
        Self {
            reading: reader.crew.open(),
            reader,
            program: Program::Unassigned,
            requests: BTreeMap::new(),
        }
    }
}

impl<E: Clone + Debug, R> Outpost<E, R> {
    /// Takes an input, and says what to do.
    pub fn step(&mut self, input: Input<E>, now: Time) -> Vec<Effect<E, FromOutpost>> {
        match input {
            Input::Completed(worker, outcome, figures) => {
                if let Some((_, outcome)) = self.reader.crew.completed(worker, outcome) {
                    self.completed(outcome, figures, now);
                }
            }
            Input::Registered(registered) => self.registered(registered),
            Input::Heard(follow, window, heard) => self.heard(follow, window, heard),
            Input::Stalled(stalled) => self.reader.stalled = stalled,
            Input::Due => {}
        }
        self.finish(now)
    }

    /// Which messages it takes now.
    #[must_use]
    pub const fn stage(&self) -> Stage {
        match self.program {
            Program::Unassigned => Stage::Unassigned,
            Program::Assigned { .. } => Stage::Assigned,
        }
    }

    /// Takes a message of Core's to an outpost with no program; an
    /// `Assign` holds its program's run by `hold` first.
    ///
    /// # Errors
    ///
    /// It has its program, so it takes none; or `hold` could not hold the
    /// run an `Assign` names.
    pub fn unassigned<X>(
        &mut self,
        message: &ToUnassignedOutpost,
        now: Time,
        hold: impl FnOnce(&Assignment) -> Result<R, X>,
    ) -> Result<Vec<Effect<E, FromOutpost>>, Refused<X>> {
        if let Program::Assigned { .. } = self.program {
            return Err(Refused::Untaken(Untaken(Stage::Assigned)));
        }
        let unheld = |handled| HeldView {
            handled,
            ids: std::collections::BTreeSet::new(),
        };
        match message {
            ToUnassignedOutpost::Assign(assignment) => {
                let run = hold(assignment).map_err(Refused::Unheld)?;
                self.program = Program::Assigned { run };
            }
            &ToUnassignedOutpost::Ping {
                number, handled, ..
            } => {
                self.reader.held(&unheld(handled));
                self.pong(number);
            }
            &ToUnassignedOutpost::Handled(handled) => self.reader.held(&unheld(handled)),
        }
        Ok(self.finish(now))
    }

    /// Takes a message of Core's to an outpost with its program.
    ///
    /// # Errors
    ///
    /// It has no program, so it takes none.
    pub fn assigned(
        &mut self,
        message: ToAssignedOutpost,
        now: Time,
    ) -> Result<Vec<Effect<E, FromOutpost>>, Untaken> {
        if let Program::Unassigned = self.program {
            return Err(Untaken(Stage::Unassigned));
        }
        self.message(message, now);
        Ok(self.finish(now))
    }

    fn finish(&mut self, now: Time) -> Vec<Effect<E, FromOutpost>> {
        self.go_on();
        self.look(now);
        self.reader.finish()
    }

    /// Answers how it is, at once.
    fn pong(&mut self, number: RequestNumber) {
        let outcome = Ending::Result(OutpostResult::Pong(self.reader.vitals()));
        let spent = Spent::NoWorker;
        self.reader.send(FromOutpost::Answer(Answer {
            number,
            outcome,
            spent,
        }));
    }

    /// When it is next to be stepped with no other input.
    #[must_use]
    pub fn next_due(&self) -> Option<Time> {
        let requests = self.requests.values();
        let due = requests.filter_map(|request| match request {
            Request::Waiting(watch, _) => Some(watch.next),
            Request::Looking(..) | Request::Barrier | Request::Following(..) => None,
        });
        due.min()
    }

    /// Its state.
    #[must_use]
    pub fn dump(&self) -> Dump {
        self.reader.dump()
    }

    fn message(&mut self, message: ToAssignedOutpost, now: Time) {
        match message {
            ToAssignedOutpost::Ask(Ask {
                number,
                deadline,
                held,
                ask,
            }) => {
                self.reader.held(&held);
                match ask {
                    OutpostAsk::Steps(batch) => {
                        let run = Run::new(number, deadline, batch);
                        self.advance(run, now, Spent::NoWorker);
                    }
                    OutpostAsk::Follow(follow) => {
                        // Core holds the node as long as the follow lasts.
                        let following = Request::Following(follow.node.id(), Follow::Opening);
                        self.requests.insert(number, following);
                        let opening = Opening::new(number, follow);
                        self.reader
                            .crew
                            .give(self.reading, Job::Own(OutpostJob::Open(opening)));
                    }
                    OutpostAsk::Ping => self.pong(number),
                    OutpostAsk::Barrier => {
                        self.requests.insert(number, Request::Barrier);
                    }
                }
            }
            ToAssignedOutpost::Cancel(cancel) => {
                for (number, reason) in cancel.cancelled {
                    self.cancel(number, reason);
                }
                self.reader.held(&cancel.held);
            }
            ToAssignedOutpost::HeldView(held) => self.reader.held(&held),
        }
    }

    /// Takes a batch on: answers the steps that are the root's, and gives
    /// the next others to the worker.
    /// `spent` is what was spent on it so far: the worker job that ran its
    /// last part, or none, which answers it when no step is left.
    fn advance(&mut self, mut run: Run, now: Time, spent: Spent) {
        let number = run.number;
        while let Some(op) = run.next() {
            // A wait is the root's alone; every other step is a worker's.
            let Op::WaitForCaret(step) = op else {
                self.reader.crew.give(self.reading, Job::Steps(run));
                return;
            };
            let Some(outcome) = run.unless(step.when.as_ref()) else {
                let watch = Watch::new(step, now);
                let waiting = Request::Waiting(watch, Box::new(run));
                self.requests.insert(number, waiting);
                return;
            };
            run.answer(outcome);
        }
        self.reader.answer(self.reading, run, spent);
    }

    /// Registers a follow on what the worker found, or ends it with why it
    /// found nothing.
    fn opened(&mut self, OpenedFollow { number, opened }: OpenedFollow<E>, worked: Worked) {
        let Some(Request::Following(_, follow)) = self.requests.get_mut(&number) else {
            if let Ok(Opened { elements, .. }) = opened {
                let elements = elements.into_iter().map(|followed| followed.element);
                self.reader.crew.release(self.reading, elements.collect());
            }
            return;
        };
        match opened {
            // An MSAA object has none: the listener hears its events.
            Ok(Opened { elements, .. }) if elements.is_empty() => *follow = Follow::Unheard,
            Ok(Opened { elements, group }) => {
                *follow = Follow::Registering;
                let following = Following {
                    number,
                    elements,
                    group,
                };
                self.reader
                    .effect(Effect::Own(OutpostAsks::Register(following)));
            }
            Err(outcome) => {
                self.requests.remove(&number);
                let why = match outcome {
                    Unanswered::Refused(_) => Ending::Refused,
                    Unanswered::NotThere(_) => Ending::NotThere,
                    // The worker logged the failure as it took it.
                    Unanswered::Failed(_) | Unanswered::Skipped => Ending::Ended,
                    // A live worker's gate is never dead, and an abandoned
                    // worker's opening is dropped by the crew.
                    Unanswered::Abandoned => {
                        let refused = "a live worker's opening of a follow was refused";
                        self.reader.effect(Effect::Defect(refused));
                        Ending::Ended
                    }
                };
                self.reader.end(number, why, Spent::Worker(worked));
            }
        }
    }

    /// Answers each `Barrier`, while no work is left: no watch waiting, no
    /// registration being made, and no worker's job but a release.
    fn go_on(&mut self) {
        let mut requests = self.requests.values();
        let watched = requests.any(|request| {
            matches!(
                request,
                Request::Waiting(..) | Request::Following(_, Follow::Registering)
            )
        });
        if watched || self.reader.crew.unfinished() {
            return;
        }
        let held = |_: &RequestNumber, request: &mut Request| matches!(request, Request::Barrier);
        let barriers: Vec<_> = self.requests.extract_if(.., held).collect();
        for (number, _) in barriers {
            let outcome = Ending::Result(OutpostResult::Idle);
            let spent = Spent::NoWorker;
            self.reader.send(FromOutpost::Answer(Answer {
                number,
                outcome,
                spent,
            }));
        }
    }

    /// Gives each look that is due to the worker.
    fn look(&mut self, now: Time) {
        let requests = self.requests.iter();
        let due = requests.filter_map(|(number, request)| match request {
            Request::Waiting(watch, _) if watch.next <= now => Some(*number),
            Request::Waiting(..)
            | Request::Looking(..)
            | Request::Barrier
            | Request::Following(..) => None,
        });
        for number in due.collect::<Vec<_>>() {
            if let Some(Request::Waiting(mut watch, run)) = self.requests.remove(&number) {
                let look = watch.look(now);
                let step = run.place();
                self.requests.insert(number, Request::Looking(watch, step));
                self.reader
                    .crew
                    .give(self.reading, Job::Own(OutpostJob::Look(*run, look)));
            }
        }
    }

    fn completed(&mut self, outcome: Completed<E, FromOutpost>, worked: Worked, now: Time) {
        match outcome {
            Completed::Own(opened) => self.opened(opened, worked),
            Completed::Ran(run) => match self.requests.remove(&run.number) {
                // The key has shown no effect yet.
                Some(Request::Looking(watch, step)) if run.place() == step => {
                    let number = run.number;
                    let waiting = Request::Waiting(watch, Box::new(run));
                    self.requests.insert(number, waiting);
                }
                _ => self.advance(run, now, Spent::Worker(worked)),
            },
            Completed::Done => {}
        }
    }

    /// A follow's registration is made, or failed, which ends the follow;
    /// one that has ended since owes its `Unregister` already.
    fn registered(&mut self, FollowRegistered { number, made }: FollowRegistered) {
        let Some(Request::Following(_, follow)) = self.requests.get_mut(&number) else {
            return;
        };
        match (*follow, made) {
            (Follow::Registering, Ok(())) => *follow = Follow::Registered,
            (
                Follow::Registering,
                Err(
                    CallError::Gone | CallError::Failed(_) | CallError::Refused | CallError::Defect,
                ),
            ) => self.end_follow(number),
            // One answer per registration, given while it is made.
            (Follow::Opening | Follow::Registered | Follow::Unheard, _) => {
                let twice = "a registration's answer for no registration";
                self.reader.effect(Effect::Defect(twice));
            }
        }
    }

    /// Ends a follow whose object has gone, or cannot be followed.
    fn end_follow(&mut self, number: RequestNumber) {
        self.unfollow(number);
        self.reader.end(number, Ending::Ended, Spent::NoWorker);
    }

    fn unfollow(&mut self, number: RequestNumber) {
        if let Some(Request::Following(_, follow)) = self.requests.get(&number) {
            let owed = matches!(follow, Follow::Registering | Follow::Registered);
            self.requests.remove(&number);
            if owed {
                self.reader
                    .effect(Effect::Own(OutpostAsks::Unregister(number)));
            }
        }
    }

    fn cancel(&mut self, number: RequestNumber, reason: CancelReason) {
        self.unfollow(number);
        let request = self.requests.remove(&number);
        if let Some(Request::Waiting(_, run)) = request {
            self.reader.crew.discard(self.reading, *run);
        }
        self.reader.cancel(number, reason);
    }

    /// Tells Core an event of a follow, and that its window is hung.
    fn heard(&mut self, follow: RequestNumber, window: TellWindow, heard: Heard<E>) {
        let Heard { about, object } = heard;
        let node = match self.requests.get(&follow) {
            Some(Request::Following(node, _)) => self.reader.ids.reference(*node),
            _ => None,
        };
        // Its program is named by the run read as it arrived.
        let program = about.program.as_ref().map(|program| program.key);
        let (Some(node), Some(program)) = (node, program) else {
            if let Object::Uia { element, .. } = object {
                self.reader.crew.release(self.reading, vec![element]);
            }
            let dropped = if program.is_some() {
                "an event of a follow that has ended"
            } else {
                "an event of a program that had ended"
            };
            self.reader.effect(Effect::Log(dropped));
            return;
        };
        if let Some(hang) = about.hang(program) {
            let tell = Box::new(hang);
            self.reader.send(FromOutpost::Event { follow, tell });
        }
        for request in self.requests.values_mut() {
            if let Request::Waiting(watch, _) | Request::Looking(watch, _) = request {
                watch.heard(about.kind, node.id(), about.at);
            }
        }
        let terminal = about.kind == EventKind::TerminalChanged;
        let caret = about.kind == EventKind::UiaTextSelectionChanged;
        let tell = |object| FromOutpost::Event {
            follow,
            tell: Box::new(about.tell(program, object, window)),
        };
        let object = match object {
            Object::Uia {
                element,
                runtime_id,
            } => {
                let kept = self.reader.ids.kept_node(node.id());
                if let Some(kept) = kept.filter(|_| caret && !terminal) {
                    // Core may read the caret in the element that told it,
                    // which the reading worker releases.
                    let lent = Lent::of_kept(element, &kept);
                    let slot = self.reading;
                    let kept = self.reader.ids.keep(slot, lent, runtime_id.clone());
                    let told = |token| tell(Told::Element { token, runtime_id });
                    return self.reader.send_kept(kept, told);
                }
                self.reader.crew.release(self.reading, vec![element]);
                Told::Followed { runtime_id }
            }
            Object::Msaa(msaa) => Told::Msaa(msaa.ids),
        };
        let object = if terminal { Told::Node(node) } else { object };
        self.reader.send(tell(object));
    }
}
