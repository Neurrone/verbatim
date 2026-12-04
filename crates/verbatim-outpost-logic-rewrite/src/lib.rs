//! The rewrite's outpost: the reader of one application, as one reducer
//! (`docs/design/rewrite/design.md`, "An outpost"). It answers Core's
//! batches in the order they arrive, follows the objects Core names, and
//! looks for the effects of caret keys.

mod watch;

use std::collections::BTreeMap;

use verbatim_model::WindowHandle;
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{Done, Op, StepOutcome, StepRefusal};
use verbatim_model::peer::{
    Ask, Asked, CancelReason, EndReason, Id, IdPlace, IdRef, Item, Outcome as Ending, Refusal,
    RequestNumber, Tell, Time, ToPeer, Told,
};
use verbatim_model::tell::TellWindow;
use verbatim_reader_rules_rewrite::arena::Lent;
use verbatim_reader_rules_rewrite::crew::{Slot, WorkerId};
use verbatim_reader_rules_rewrite::event::{Heard, Object};
use verbatim_reader_rules_rewrite::execute::of_worker;
use verbatim_reader_rules_rewrite::reader::{Effect, Reader};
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

/// A request Core awaits, or whose worker still runs.
#[derive(Debug)]
enum Request<E> {
    /// A batch with a job given or running.
    Running,
    /// A batch Core awaits no more, whose job runs.
    Withdrawn,
    /// A batch between two looks for a key's effect.
    Waiting(Watch, Box<Run<E>>),
    /// A batch whose look is given or running.
    Looking(Watch),
    /// A follow of this node.
    Following(Id),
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
            reading: reader.open(),
            registering: reader.open(),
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
                if let Some((slot, outcome)) = self.reader.completed(worker, outcome) {
                    self.completed(slot, outcome, now);
                }
            }
            Input::Heard(follow, window, heard) => self.heard(follow, window, heard),
            Input::Destroyed(window) => self.destroyed(window),
            Input::Stalled(stalled) => self.reader.stalled = stalled,
            Input::Due => {}
        }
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

    /// The parts it shares with the listener.
    #[must_use]
    pub const fn reader(&self) -> &Reader<E> {
        &self.reader
    }

    fn message(&mut self, message: ToPeer, now: Time) {
        match message {
            ToPeer::Ask(Ask {
                number,
                due,
                held,
                ask,
            }) => {
                self.reader.held(&held);
                match ask {
                    Asked::Batch(batch) => self.advance(Run::new(number, due, batch), now),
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
            ToPeer::Ack(held) => self.reader.held(&held),
        }
    }

    /// Takes a batch on: answers the steps that are the root's, and gives
    /// the next others to the worker.
    fn advance(&mut self, mut run: Run<E>, now: Time) {
        let number = run.number;
        for opened in std::mem::take(&mut run.opened) {
            self.follow(opened);
        }
        while let Some(op) = run.next() {
            if of_worker(op) {
                self.requests.insert(number, Request::Running);
                self.reader.give(self.reading, Job::Steps(run));
                return;
            }
            let outcome = match (run.unrun(), op) {
                (Some(outcome), _) => outcome,
                (None, Op::WaitForCaret(step)) => {
                    let waiting = Request::Waiting(Watch::new(&step.wait, now), Box::new(run));
                    self.requests.insert(number, waiting);
                    return;
                }
                (None, Op::Barrier(_)) => StepOutcome::Done(Done::Barrier(self.reader.vitals())),
                // The desktop's follow, which is the listener's.
                (None, _) => StepOutcome::Refused(StepRefusal::Unsupported),
            };
            run.answer(outcome);
        }
        self.requests.remove(&number);
        self.reader.answer(self.reading, run);
    }

    fn follow(&mut self, opened: Opened<E>) {
        let node = self.reader.bring(self.reading, opened.node).id;
        self.reader.ids.pin(node);
        self.requests
            .insert(opened.number, Request::Following(node));
        if !opened.elements.is_empty() {
            let on = Registering::Elements(opened.elements, opened.group);
            self.reader
                .give(self.registering, Job::Register(opened.number, on));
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
                self.requests.insert(number, Request::Looking(watch));
                self.reader.give(self.reading, Job::Look(*run, look));
            }
        }
    }

    fn completed(&mut self, slot: Slot, outcome: Outcome<E>, now: Time) {
        match outcome {
            Outcome::Ran(run) => match self.requests.remove(&run.number) {
                // The key has shown no effect yet.
                Some(Request::Looking(watch))
                    if matches!(run.next(), Some(Op::WaitForCaret(_))) =>
                {
                    let number = run.number;
                    let waiting = Request::Waiting(watch, Box::new(run));
                    self.requests.insert(number, waiting);
                }
                Some(Request::Running | Request::Looking(_)) => self.advance(run, now),
                _ => self.reader.discard(slot, run),
            },
            Outcome::Registered(number, Err(_)) => {
                if matches!(self.requests.get(&number), Some(Request::Following(_))) {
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
        if let Some(Request::Following(node)) = self.requests.remove(&number) {
            self.reader.ids.unpin(node);
            self.reader.give(self.registering, Job::Unregister(number));
        }
    }

    fn cancel(&mut self, number: RequestNumber, reason: CancelReason) {
        // What waits to be sent crossed the `Cancel`, as what was sent did.
        self.reader.forget(number);
        match self.requests.get(&number) {
            None | Some(Request::Withdrawn) => {}
            Some(Request::Following(_)) => self.unfollow(number),
            Some(Request::Waiting(..)) => {
                if let Some(Request::Waiting(_, run)) = self.requests.remove(&number) {
                    self.reader.discard(self.reading, *run);
                }
            }
            Some(Request::Running | Request::Looking(_)) => {
                if let Some((slot, run)) = self.reader.take(number) {
                    self.requests.remove(&number);
                    self.reader.discard(slot, run);
                } else if reason == CancelReason::ForegroundStop {
                    self.requests.remove(&number);
                    self.reader.abandon(self.reading);
                } else {
                    self.requests.insert(number, Request::Withdrawn);
                }
            }
        }
    }

    fn destroyed(&mut self, window: WindowHandle) {
        let requests = self.requests.iter();
        let ended = requests.filter_map(|(number, request)| match request {
            Request::Following(node) => {
                let of = self
                    .reader
                    .ids
                    .minted(*node)
                    .and_then(|minted| minted.window);
                of.is_some_and(|of| of.handle == window).then_some(*number)
            }
            _ => None,
        });
        for number in ended.collect::<Vec<_>>() {
            self.end_follow(number);
        }
        self.reader.ids.lose_windows(|of| of.handle == window);
    }

    /// Tells Core an event of a follow.
    // TODO(port): the report of a hung window's event, which is told all the
    // same (the product phase's hung applications).
    fn heard(&mut self, follow: RequestNumber, window: TellWindow, heard: Heard<E>) {
        let Heard { about, object } = heard;
        let node = match self.requests.get(&follow) {
            Some(Request::Following(node)) => self.reader.ids.minted(*node),
            _ => None,
        };
        let Some(node) = node else {
            if let Object::Uia { element, .. } = object {
                self.reader.release(self.registering, element);
            }
            self.reader.log("an event of a follow that has ended");
            return;
        };
        for request in self.requests.values_mut() {
            if let Request::Waiting(watch, _) | Request::Looking(watch) = request {
                watch.heard(about.at);
            }
        }
        let named = IdPlace {
            of: follow.0,
            at: 0,
        };
        let mut ids = Vec::new();
        let object = match object {
            Object::Uia {
                element,
                runtime_id,
            } => {
                let caret = about.kind == EventKind::UiaTextSelectionChanged;
                if let Some(window) = node.window.filter(|_| caret) {
                    // Core may read the caret in the element that told it.
                    let element = Lent { element, window };
                    let slot = self.registering;
                    ids.push(self.reader.ids.keep(slot, element, runtime_id.clone()));
                    Told::Element {
                        token: IdRef::at(named),
                        runtime_id,
                    }
                } else {
                    self.reader.release(self.registering, element);
                    Told::Followed { runtime_id }
                }
            }
            Object::Msaa(msaa) => Told::Msaa(msaa.ids),
        };
        let object = if about.kind == EventKind::TerminalChanged {
            ids.push(node);
            Told::Node(IdRef::at(named))
        } else {
            object
        };
        let tell = Tell {
            ids,
            kind: about.kind,
            process: about.process,
            thread: about.thread,
            at: about.at,
            object,
            cached: about.cached,
            payload: about.payload,
            window,
            owners: Vec::new(),
            checked: None,
        };
        self.reader.tell(follow, Item::Event(Box::new(tell)));
    }
}
