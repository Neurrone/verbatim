//! The rewrite's focus listener: what hears the events of every
//! application, as one reducer (`docs/design/rewrite/design.md`, "The
//! listener"). It makes the calls NVDA's handlers make as each event is
//! delivered, on a worker of the event's application, and tells Core.

mod foreground;

use std::collections::BTreeMap;

use verbatim_model::Pid;
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{
    Done, Filters, Follow, Followed, Following, Op, StepOutcome, StepRefusal,
};
use verbatim_model::peer::{
    Ask, Asked, CancelReason, Checked, EndReason, IdPlace, IdRef, Item, Outcome as Ending,
    ProcessKey, Refusal, RequestNumber, Tell, Time, ToPeer, Told,
};
use verbatim_model::property::RuntimeId;
use verbatim_model::request::{Probe, probe_stands};
use verbatim_model::tell::TellWindow;
use verbatim_reader_rules_rewrite::arena::Lent;
use verbatim_reader_rules_rewrite::crew::{Slot, WorkerId};
use verbatim_reader_rules_rewrite::event::{About, CheckedEvent, EventCheck, Heard, Msaa, Object};
use verbatim_reader_rules_rewrite::execute::of_worker;
use verbatim_reader_rules_rewrite::platform::Transit;
use verbatim_reader_rules_rewrite::reader::{Dump, Effect, Reader};
use verbatim_reader_rules_rewrite::run::Run;
use verbatim_reader_rules_rewrite::worker::{Job, Outcome, Registering};

pub use self::foreground::FOREGROUND_HOLD_US;
use self::foreground::Pending;

/// How many of an application's reading workers may be abandoned to calls
/// that never return.
const MOST_ABANDONED_EACH: usize = 2;

/// What the listener takes.
#[derive(Debug)]
pub enum Input<E> {
    /// A message from Core.
    Core(ToPeer),
    /// What a worker's job gave.
    Completed(WorkerId, Outcome<E>),
    /// An event.
    Heard(Heard<E>),
    /// A process exited.
    Exited(ProcessKey),
    /// Whether a thread of the process that must not stall has.
    Stalled(bool),
    /// What was due is.
    Due,
}

/// The desktop's follow.
#[derive(Debug)]
struct Desktop {
    number: RequestNumber,
    filters: Filters,
    /// Whether its registration is made.
    registered: bool,
}

/// The workers of an application whose elements are heard of.
#[derive(Debug)]
struct Workers {
    /// Where the calls are made as its events are delivered.
    check: Slot,
    /// Where its elements are read for Core, and released.
    reading: Slot,
    /// The probes of the last half second.
    probes: Vec<Probe>,
}

/// An application Core knows.
#[derive(Debug)]
struct ListenedApp {
    /// When its process was created.
    created: Option<u64>,
    workers: Option<Workers>,
}

/// The listener's root.
#[derive(Debug)]
pub struct Listener<E> {
    reader: Reader<E>,
    registering: Slot,
    /// The batches whose next step must wait, each with the slot of what it
    /// has brought.
    waiting: BTreeMap<RequestNumber, (Slot, Run<E>)>,
    desktop: Option<Desktop>,
    apps: BTreeMap<Pid, ListenedApp>,
    pending: Pending<(About, Msaa)>,
}

impl<E: Clone> Default for Listener<E> {
    fn default() -> Self {
        let mut reader = Reader::default();
        reader.crew.most_abandoned = Some(MOST_ABANDONED_EACH);
        Self {
            registering: reader.crew.open(),
            reader,
            waiting: BTreeMap::new(),
            desktop: None,
            apps: BTreeMap::new(),
            pending: Pending::Clear,
        }
    }
}

/// Whether NVDA takes a `WinEvent`, by what came with it
/// (`IAccessibleHandler/internalWinEventHandler.py`). It takes an event of a
/// window's own object as its client object's.
fn takes(kind: EventKind, msaa: &mut Msaa) -> bool {
    const WINDOW: i32 = 0;
    const CLIENT: i32 = -4;
    const CURSOR: i32 = -9;
    let ids = &mut msaa.ids;
    let of_window = ids.object == WINDOW && ids.child == 0;
    if kind == EventKind::Destroy {
        return of_window;
    }
    let TellWindow::Found(facts) = &msaa.window else {
        return false;
    };
    let taken = match kind {
        EventKind::NameChange => ids.object != CURSOR,
        // A window's is taken of the one in front alone (ADR 0003).
        EventKind::Show if of_window => msaa.front == Some(ids.window),
        EventKind::Show => ids.object == CLIENT || ids.object > 0,
        _ => true,
    };
    if of_window {
        ids.object = CLIENT;
    }
    taken && facts.window.class != "MSNHiddenWindowClass"
}

/// Whether an event of this kind is dropped when its window is hung.
const fn hang_tested(kind: EventKind) -> bool {
    !matches!(
        kind,
        EventKind::Destroy
            | EventKind::MenuEnd
            | EventKind::PopupEnd
            | EventKind::SwitchEnd
            | EventKind::SystemCaret
            | EventKind::DesktopSwitch
    )
}

impl<E: Clone> Listener<E> {
    /// Takes an input, and says what to do.
    pub fn step(&mut self, input: Input<E>, now: Time) -> Vec<Effect<E>> {
        match input {
            Input::Core(message) => self.message(message),
            Input::Completed(worker, outcome) => {
                if let Some((slot, outcome)) = self.reader.crew.completed(worker, outcome) {
                    self.completed(slot, outcome, now);
                }
            }
            Input::Heard(heard) => self.heard(heard, now),
            Input::Exited(process) => self.exited(process),
            Input::Stalled(stalled) => self.reader.stalled = stalled,
            Input::Due => {}
        }
        let due = self.pending.due(now);
        self.tell_held(due);
        for (slot, run) in std::mem::take(&mut self.waiting).into_values() {
            self.advance(slot, run);
        }
        self.reader.finish()
    }

    /// When it is next to be stepped with no other input.
    #[must_use]
    pub const fn next_due(&self) -> Option<Time> {
        self.pending.until()
    }

    /// Its state.
    #[must_use]
    pub fn dump(&self) -> Dump {
        self.reader.dump()
    }

    fn message(&mut self, message: ToPeer) {
        match message {
            ToPeer::Ask(Ask {
                number,
                due,
                held,
                ask,
            }) => {
                self.reader.held(&held);
                match ask {
                    // A batch no worker has run brings nothing.
                    Asked::Batch(batch) => {
                        self.advance(self.registering, Run::new(number, due, batch));
                    }
                    Asked::Serve(_) | Asked::Listen => {
                        self.reader
                            .end(number, Ending::Refused(Refusal::Unsupported));
                    }
                }
            }
            ToPeer::Cancel(cancel) => {
                for (number, reason) in cancel.cancelled {
                    self.unfollow(number);
                    if let Some((slot, run)) = self.waiting.remove(&number) {
                        self.reader.crew.discard(slot, run);
                    }
                    self.reader.cancel(number, reason);
                }
                self.reader.held(&cancel.held);
            }
            ToPeer::Ack(held) => self.reader.held(&held),
        }
    }

    /// Takes a batch on, which `slot` has run so far: answers the steps that
    /// are the root's, and gives the others to the worker that reads for the
    /// application its ids are of.
    fn advance(&mut self, slot: Slot, mut run: Run<E>) {
        while let Some(op) = run.next() {
            if of_worker(op) && !matches!(op, Op::Follow(_)) {
                if let Some(slot) = self.reader.ids.slot(run.batch()) {
                    return self.reader.crew.give(slot, Job::Steps(run));
                }
                // It reads what it heard, and nothing else.
                let ending = if run.batch().ids().is_empty() {
                    Ending::Refused(Refusal::Unsupported)
                } else {
                    Ending::NotThere
                };
                self.reader.end(run.number, ending);
                return self.reader.crew.discard(slot, run);
            }
            let outcome = match (run.unrun(), op) {
                (None, Op::Follow(step)) => self.follow(step),
                // TODO(port): a `Barrier` that waits for the checks begun
                // before it, once the message says whether it is to.
                (None, Op::Barrier(_)) => {
                    let held = self.pending.until().is_some();
                    (!held).then(|| StepOutcome::Done(Done::Barrier(self.reader.vitals())))
                }
                (outcome, _) => outcome.or(Some(StepOutcome::Refused(StepRefusal::Unsupported))),
            };
            let Some(outcome) = outcome else {
                self.waiting.insert(run.number, (slot, run));
                return;
            };
            run.answer(outcome);
        }
        self.reader.answer(slot, run);
    }

    /// Opens the desktop's follow, or takes its newer filters; `None` while
    /// its registration is being made.
    fn follow(&mut self, step: &Follow) -> Option<StepOutcome> {
        let Followed::Desktop(filters) = &step.of else {
            return Some(StepOutcome::Refused(StepRefusal::Unsupported));
        };
        let filters = filters.clone();
        let following = match &mut self.desktop {
            Some(desktop) if !desktop.registered => return None,
            Some(desktop) => {
                desktop.filters = filters;
                Following::Updated
            }
            None => {
                for process in &filters.known {
                    self.know(*process);
                }
                let job = Job::Register(step.number, Registering::Desktop);
                self.reader.crew.give(self.registering, job);
                self.desktop = Some(Desktop {
                    number: step.number,
                    filters,
                    registered: false,
                });
                Following::Opened
            }
        };
        Some(StepOutcome::Done(Done::Follow(following)))
    }

    /// Ends the desktop's follow, if it has this number; whether it did.
    fn unfollow(&mut self, number: RequestNumber) -> bool {
        let follow = self.desktop.take_if(|desktop| desktop.number == number);
        if follow.is_some() {
            let job = Job::Unregister(number);
            self.reader.crew.give(self.registering, job);
            // The updates that wait for its registration.
            for (_, run) in self.waiting.values_mut() {
                if matches!(run.next(), Some(Op::Follow(_))) {
                    run.answer(StepOutcome::Failed);
                }
            }
        }
        follow.is_some()
    }

    fn completed(&mut self, slot: Slot, outcome: Outcome<E>, now: Time) {
        match outcome {
            Outcome::Ran(run) => self.advance(slot, run),
            Outcome::Checked(checked) => self.checked(slot, *checked, now),
            Outcome::Registered(number, Ok(())) => {
                let desktop = self.desktop.as_mut();
                if let Some(desktop) = desktop.filter(|desktop| desktop.number == number) {
                    desktop.registered = true;
                }
            }
            Outcome::Registered(number, Err(_)) => {
                if self.unfollow(number) {
                    let over = Ending::Ended(EndReason::FollowEnded);
                    self.reader.end(number, over);
                }
            }
            Outcome::Done => {}
        }
    }

    /// The follow's number, for an event that passes its filters.
    fn passes(&self, kind: EventKind, process: Pid) -> Option<RequestNumber> {
        let desktop = self.desktop.as_ref()?;
        let filters = &desktop.filters;
        let passes = filters.kinds.contains(&kind) && !filters.ignored.contains(&process);
        passes.then_some(desktop.number)
    }

    /// Whether Core is told of an event. It knows the event's process first,
    /// unless that had ended as the event arrived.
    fn awaits(&mut self, about: &About) -> bool {
        let passes = self.passes(about.kind, about.process);
        if let (Some(number), Some(running)) = (passes, &about.running) {
            let process = ProcessKey {
                pid: about.process,
                created: running.created,
            };
            if self.know(process) {
                let identity = running.identity.clone();
                let item = Item::Process { process, identity };
                self.reader.tell(number, item);
            }
        }
        passes.is_some() && self.apps.contains_key(&about.process)
    }

    /// Watches a process for its exit; whether it is a new one. The process
    /// that had its id has then exited.
    fn know(&mut self, process: ProcessKey) -> bool {
        let ProcessKey { pid, created } = process;
        match self.apps.get(&pid).map(|app| app.created) {
            Some(known) if known == created => return false,
            Some(created) => self.exited(ProcessKey { pid, created }),
            None => {}
        }
        let workers = None;
        self.apps.insert(pid, ListenedApp { created, workers });
        self.reader.effect(Effect::Await(process));
        true
    }

    fn heard(&mut self, heard: Heard<E>, now: Time) {
        let Heard { about, mut object } = heard;
        let taken = match &mut object {
            Object::Uia { .. } => true,
            Object::Msaa(msaa) => takes(about.kind, msaa),
        };
        let awaited = taken && self.awaits(&about);
        let hang = about.hang().filter(|_| hang_tested(about.kind));
        match (object, hang) {
            (
                Object::Uia {
                    element,
                    runtime_id,
                },
                None,
            ) if awaited => self.check(about, element, runtime_id),
            (Object::Msaa(msaa), None) if awaited => {
                let event = (about.kind, msaa.ids.window);
                let front = msaa.front;
                let told = self.pending.place(event, front, now, (about, *msaa));
                self.tell_held(told);
            }
            (object, hang) => {
                if let Some(hang) = hang.filter(|_| awaited) {
                    self.tell(hang);
                }
                if let Object::Uia { element, .. } = object {
                    self.reader.crew.release(self.registering, vec![element]);
                }
            }
        }
    }

    /// Has the calls made that NVDA's handler for an event makes.
    fn check(&mut self, about: About, element: Transit<E>, runtime_id: RuntimeId) {
        let crew = &mut self.reader.crew;
        let Some(app) = self.apps.get_mut(&about.process) else {
            return crew.release(self.registering, vec![element]);
        };
        let workers = app.workers.get_or_insert_with(|| Workers {
            check: crew.open(),
            reading: crew.open(),
            probes: Vec::new(),
        });
        let check = EventCheck {
            kept: self.reader.ids.kept(&runtime_id),
            probes: workers.probes.clone(),
            about,
            element,
            runtime_id,
        };
        crew.check(workers.check, check);
    }

    /// Tells Core an event whose calls are made.
    fn checked(&mut self, slot: Slot, checked: CheckedEvent<E>, now: Time) {
        let CheckedEvent {
            mut about,
            runtime_id,
            element,
            place: of,
            window,
            probe,
            keyboard_focus,
            kept,
            previous_sibling,
        } = checked;
        let number = self.passes(about.kind, about.process);
        let app = self.apps.get_mut(&about.process);
        let workers = app.and_then(|app| app.workers.as_mut());
        // One that has exited since has other workers, or none.
        let workers = workers.filter(|workers| workers.check == slot);
        let (Some(number), Some(workers)) = (number, workers) else {
            return self.reader.crew.release(slot, vec![element]);
        };
        workers
            .probes
            .retain(|old| probe_stands(old.began_us, now.0) && Some(*old) != probe);
        workers.probes.extend(probe);
        // A progress bar's change is spoken from what came with it.
        let of = of.filter(|_| about.kind != EventKind::UiaProgress);
        let place = |at| IdPlace { of: number.0, at };
        let mut ids = Vec::new();
        let object = if let Some(window) = of {
            let lent = Lent { element, window };
            let token = self
                .reader
                .ids
                .keep(workers.reading, lent, runtime_id.clone());
            ids.push(token);
            let token = IdRef::at(place(0));
            Told::Element { token, runtime_id }
        } else {
            self.reader.crew.release(slot, vec![element]);
            Told::Followed { runtime_id }
        };
        let mut still = Vec::new();
        for (id, focus) in kept {
            // One released since is no one's last focus.
            if let (Some(minted), Ok(at)) = (self.reader.ids.minted(id), u16::try_from(ids.len())) {
                ids.push(minted);
                still.push((IdRef::at(place(at)), focus));
            }
        }
        if let TellWindow::Found(facts) = &window {
            about.thread = facts.window.thread;
        }
        let checked = Checked {
            probe,
            keyboard_focus,
            kept: still,
            previous_sibling,
        };
        self.tell(Tell {
            ids,
            checked: Some(checked),
            ..about.tell(object, window)
        });
    }

    /// Tells Core an event, unless its application has exited.
    fn tell(&mut self, tell: Tell) {
        let number = self.passes(tell.kind, tell.process);
        if let Some(number) = number.filter(|_| self.apps.contains_key(&tell.process)) {
            self.reader.tell(number, Item::Event(Box::new(tell)));
        }
    }

    /// Tells Core the MSAA events whose foreground has come, or whose wait
    /// is over.
    fn tell_held(&mut self, held: Vec<(About, Msaa)>) {
        for (about, msaa) in held {
            self.tell(Tell {
                owners: msaa.owners,
                ..about.tell(Told::Msaa(msaa.ids), msaa.window)
            });
        }
    }

    /// Drops all that was of a process, then tells Core that it exited.
    fn exited(&mut self, process: ProcessKey) {
        let ProcessKey { pid, created } = process;
        if self.apps.get(&pid).map(|app| app.created) != Some(created) {
            return;
        }
        let app = self.apps.remove(&pid);
        if let Some(Workers { check, reading, .. }) = app.and_then(|app| app.workers) {
            for number in self.reader.crew.requests(reading) {
                self.reader.cancel(number, CancelReason::Withdrawn);
                self.reader.end(number, Ending::NotThere);
            }
            self.reader.ids.lose(|slot, _| slot == reading);
            self.reader.crew.close(check);
            self.reader.crew.close(reading);
        }
        if let Some(desktop) = &self.desktop {
            let gone = Item::ProcessExited { pid };
            self.reader.tell(desktop.number, gone);
        }
    }
}
