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

use verbatim_model::WindowHandle;
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{Done, Followed, Op, StepOutcome, StepRefusal};
use verbatim_model::peer::{
    Ask, Asked, CancelReason, EndReason, Id, Item, Outcome as Ending, Refusal, RequestNumber, Time,
    ToPeer, Told,
};
use verbatim_model::tell::TellWindow;
use verbatim_reader_rules_rewrite::arena::Lent;
use verbatim_reader_rules_rewrite::crew::{Slot, WorkerId};
use verbatim_reader_rules_rewrite::event::{Heard, Object};
use verbatim_reader_rules_rewrite::execute::of_worker;
use verbatim_reader_rules_rewrite::reader::{Dump, Effect, Reader};
use verbatim_reader_rules_rewrite::run::{Opened, Run};
use verbatim_reader_rules_rewrite::worker::{Job, Outcome, Registering};

use self::watch::Watch;

/// What an outpost takes.
#[derive(Debug)]
pub enum Input<E> {
    /// A message from Core.
    Core(ToPeer),
    /// What a worker's job gave.
    Completed(WorkerId, Outcome<E>),
    /// An event of a follow, with the facts of its window.
    Heard(RequestNumber, TellWindow, Heard<E>),
    /// A window of the application was destroyed.
    Destroyed(WindowHandle),
    /// Whether a thread of the process that must not stall has.
    Stalled(bool),
    /// What was due is.
    Due,
}

/// A request Core awaits that is more than a job.
#[derive(Debug)]
enum Request<E> {
    /// A batch between two looks for a key's effect.
    Waiting(Watch, Box<Run<E>>),
    /// A batch whose look is given or running, from the place of its step.
    Looking(Watch, usize),
    /// A batch at its `Barrier`.
    Held(Box<Run<E>>),
    /// A follow of this node, from when it arrives.
    Following(Id, Follow),
}

/// Where a follow stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Follow {
    /// The batch that opens it runs: nothing is registered.
    Opening,
    /// Its registration is given to the worker, so its end owes an
    /// `Unregister`, which the worker takes after it: even one that failed
    /// may have registered some of its elements.
    Registered,
    /// It follows an MSAA object, whose events the listener hears: nothing
    /// is registered.
    Unheard,
}

/// An outpost's root.
#[derive(Debug)]
pub struct Outpost<E> {
    reader: Reader<E>,
    reading: Slot,
    registering: Slot,
    requests: BTreeMap<RequestNumber, Request<E>>,
}

impl<E: Clone> Default for Outpost<E> {
    fn default() -> Self {
        let mut reader = Reader::default();
        Self {
            reading: reader.crew.open(),
            registering: reader.crew.open(),
            reader,
            requests: BTreeMap::new(),
        }
    }
}

impl<E: Clone> Outpost<E> {
    /// Takes an input, and says what to do.
    pub fn step(&mut self, input: Input<E>, now: Time) -> Vec<Effect<E>> {
        match input {
            Input::Core(message) => self.message(message, now),
            Input::Completed(worker, outcome) => {
                if let Some((_, outcome)) = self.reader.crew.completed(worker, outcome) {
                    self.completed(outcome, now);
                }
            }
            Input::Heard(follow, window, heard) => self.heard(follow, window, heard),
            Input::Destroyed(window) => self.destroyed(window),
            Input::Stalled(stalled) => self.reader.stalled = stalled,
            Input::Due => {}
        }
        self.go_on(now);
        self.look(now);
        self.reader.finish()
    }

    /// When it is next to be stepped with no other input.
    #[must_use]
    pub fn next_due(&self) -> Option<Time> {
        let requests = self.requests.values();
        let due = requests.filter_map(|request| match request {
            Request::Waiting(watch, _) => Some(watch.next),
            _ => None,
        });
        due.min()
    }

    /// Its state.
    #[must_use]
    pub fn dump(&self) -> Dump {
        self.reader.dump()
    }

    fn message(&mut self, message: ToPeer, now: Time) {
        match message {
            ToPeer::Ask(Ask {
                number,
                deadline,
                held,
                ask,
            }) => {
                self.reader.held(&held);
                match ask {
                    Asked::Batch(batch) => {
                        match batch.watch() {
                            Some(Followed::Object { node, .. }) => {
                                // Core holds the node as long as the follow
                                // lasts.
                                let following = Request::Following(node.id(), Follow::Opening);
                                self.requests.insert(number, following);
                            }
                            // The desktop's, which is the listener's.
                            Some(_) => {
                                let refused = Ending::Refused(Refusal::Unsupported);
                                return self.reader.end(number, refused);
                            }
                            None => {}
                        }
                        self.advance(Run::new(number, deadline, batch), now);
                    }
                    Asked::Serve(_) | Asked::Listen => {
                        self.reader
                            .end(number, Ending::Refused(Refusal::Unsupported));
                    }
                }
            }
            ToPeer::Cancel(cancel) => {
                for (number, reason) in cancel.cancelled {
                    self.cancel(number, reason);
                }
                self.reader.held(&cancel.held);
            }
            ToPeer::HeldView(held) => self.reader.held(&held),
            // The listener's alone.
            ToPeer::Watch(_) => self.reader.effect(Effect::Log("a watch of programs")),
        }
    }

    /// Takes a batch on: answers the steps that are the root's, and gives
    /// the next others to the worker.
    fn advance(&mut self, mut run: Run<E>, now: Time) {
        let number = run.number;
        while let Some(op) = run.next() {
            if of_worker(op) {
                self.reader.crew.give(self.reading, Job::Steps(run));
                return;
            }
            let outcome = match op {
                Op::WaitForCaret(step) => {
                    if let Some(outcome) = run.unless(step.when.as_ref()) {
                        outcome
                    } else {
                        let watch = Watch::new(step, now);
                        let waiting = Request::Waiting(watch, Box::new(run));
                        self.requests.insert(number, waiting);
                        return;
                    }
                }
                Op::Ping(_) => StepOutcome::Done(Done::Ping(self.reader.vitals())),
                Op::Barrier(_) => {
                    self.requests.insert(number, Request::Held(Box::new(run)));
                    return;
                }
                // A change of the desktop's follow, which is the listener's.
                _ => StepOutcome::Refused(StepRefusal::Unsupported),
            };
            run.answer(outcome);
        }
        self.reader.answer(self.reading, run);
    }

    /// Registers a follow on what the worker found, or ends it with why it
    /// found nothing.
    fn opened(&mut self, mut run: Run<E>) {
        let number = run.number;
        let Some(Request::Following(_, follow)) = self.requests.get_mut(&number) else {
            return self.reader.crew.discard(self.reading, run);
        };
        if let Some(Opened { elements, group }) = run.opened.take() {
            // An MSAA object has none: the listener hears its events.
            if elements.is_empty() {
                *follow = Follow::Unheard;
            } else {
                *follow = Follow::Registered;
                let on = Registering::Elements(elements, group);
                let job = Job::Register(number, on);
                self.reader.crew.give(self.registering, job);
            }
            return;
        }
        self.requests.remove(&number);
        let why = match run.finish().pop() {
            Some(StepOutcome::Refused(_)) => Ending::Refused(Refusal::Unsupported),
            Some(StepOutcome::NotThere(_)) => Ending::NotThere,
            _ => Ending::Ended(EndReason::FollowEnded),
        };
        self.reader.end(number, why);
    }

    /// Takes on each batch held at its `Barrier`, while no work is left.
    fn go_on(&mut self, now: Time) {
        loop {
            let mut requests = self.requests.values();
            let watched = requests.any(|request| matches!(request, Request::Waiting(..)));
            if watched || self.reader.crew.unfinished() {
                return;
            }
            let held =
                |_: &RequestNumber, request: &mut Request<E>| matches!(request, Request::Held(_));
            let Some((_, Request::Held(mut run))) = self.requests.extract_if(.., held).next()
            else {
                return;
            };
            run.answer(StepOutcome::Done(Done::Barrier(())));
            self.advance(*run, now);
        }
    }

    /// Gives each look that is due to the worker.
    fn look(&mut self, now: Time) {
        let requests = self.requests.iter();
        let due = requests.filter_map(|(number, request)| match request {
            Request::Waiting(watch, _) if watch.next <= now => Some(*number),
            _ => None,
        });
        for number in due.collect::<Vec<_>>() {
            if let Some(Request::Waiting(mut watch, run)) = self.requests.remove(&number) {
                let look = watch.look(now);
                let step = run.place();
                self.requests.insert(number, Request::Looking(watch, step));
                self.reader.crew.give(self.reading, Job::Look(*run, look));
            }
        }
    }

    fn completed(&mut self, outcome: Outcome<E>, now: Time) {
        match outcome {
            Outcome::Ran(run) if run.watch().is_some() => self.opened(run),
            Outcome::Ran(run) => match self.requests.remove(&run.number) {
                // The key has shown no effect yet.
                Some(Request::Looking(watch, step)) if run.place() == step => {
                    let number = run.number;
                    let waiting = Request::Waiting(watch, Box::new(run));
                    self.requests.insert(number, waiting);
                }
                _ => self.advance(run, now),
            },
            Outcome::Registered(number, Err(_)) => {
                if matches!(self.requests.get(&number), Some(Request::Following(..))) {
                    self.end_follow(number);
                }
            }
            Outcome::Registered(_, Ok(())) | Outcome::Checked(_) | Outcome::Done => {}
        }
    }

    /// Ends a follow whose object has gone, or cannot be followed.
    fn end_follow(&mut self, number: RequestNumber) {
        self.unfollow(number);
        self.reader
            .end(number, Ending::Ended(EndReason::FollowEnded));
    }

    fn unfollow(&mut self, number: RequestNumber) {
        if let Some(Request::Following(_, follow)) = self.requests.get(&number) {
            let owed = *follow == Follow::Registered;
            self.requests.remove(&number);
            if owed {
                self.reader
                    .crew
                    .give(self.registering, Job::Unregister(number));
            }
        }
    }

    fn cancel(&mut self, number: RequestNumber, reason: CancelReason) {
        self.unfollow(number);
        let request = self.requests.remove(&number);
        if let Some(Request::Waiting(_, run) | Request::Held(run)) = request {
            self.reader.crew.discard(self.reading, *run);
        }
        self.reader.cancel(number, reason);
    }

    fn destroyed(&mut self, window: WindowHandle) {
        let requests = self.requests.iter();
        let ended = requests.filter_map(|(number, request)| match request {
            Request::Following(node, _) => {
                let of = self.reader.ids.window(*node);
                of.is_some_and(|of| of.handle == window).then_some(*number)
            }
            _ => None,
        });
        for number in ended.collect::<Vec<_>>() {
            self.end_follow(number);
        }
        self.reader
            .ids
            .lose(|_, of| of.is_some_and(|of| of.handle == window));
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
                self.reader.crew.release(self.registering, vec![element]);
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
            self.reader.tell(follow, Item::Event(Box::new(hang)));
        }
        for request in self.requests.values_mut() {
            if let Request::Waiting(watch, _) | Request::Looking(watch, _) = request {
                watch.heard(about.kind, node.id(), about.at);
            }
        }
        let object = match object {
            Object::Uia {
                element,
                runtime_id,
            } => {
                let caret = about.kind == EventKind::UiaTextSelectionChanged;
                if let Some(window) = self.reader.ids.window(node.id()).filter(|_| caret) {
                    // Core may read the caret in the element that told it.
                    let element = Lent { element, window };
                    let slot = self.registering;
                    let token = self.reader.ids.keep(slot, element, runtime_id.clone());
                    Told::Element { token, runtime_id }
                } else {
                    self.reader.crew.release(self.registering, vec![element]);
                    Told::Followed { runtime_id }
                }
            }
            Object::Msaa(msaa) => Told::Msaa(msaa.ids),
        };
        let object = if about.kind == EventKind::TerminalChanged {
            Told::Node(node)
        } else {
            object
        };
        let tell = about.tell(program, object, window);
        self.reader.tell(follow, Item::Event(Box::new(tell)));
    }
}
