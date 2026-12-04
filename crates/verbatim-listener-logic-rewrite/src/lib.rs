//! The rewrite's focus listener: what hears the events of every
//! application, as one reducer (`docs/design/rewrite/design.md`, "The
//! listener"). It makes the calls NVDA's handlers make as each event is
//! delivered, on a worker of the event's application, and tells Core.

mod foreground;

use std::collections::BTreeMap;

use verbatim_model::Pid;
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{
    Done, Filters, Followed, Following, Op, StepOutcome, StepRefusal,
};
use verbatim_model::peer::{
    Ask, Asked, CancelReason, Checked, EndReason, IdPlace, IdRef, Item, Outcome as Ending, Refusal,
    RequestNumber, Tell, Time, ToPeer, Told,
};
use verbatim_model::request::{Probe, probe_stands};
use verbatim_model::tell::TellWindow;
use verbatim_reader_rules_rewrite::arena::Lent;
use verbatim_reader_rules_rewrite::crew::{Slot, WorkerId};
use verbatim_reader_rules_rewrite::event::{About, CheckedEvent, EventCheck, Heard, Msaa, Object};
use verbatim_reader_rules_rewrite::execute::of_worker;
use verbatim_reader_rules_rewrite::platform::Transit;
use verbatim_reader_rules_rewrite::reader::{Effect, Reader};
use verbatim_reader_rules_rewrite::run::Run;
use verbatim_reader_rules_rewrite::worker::{Job, Outcome, Registering};

pub use self::foreground::FOREGROUND_HOLD_US;
use self::foreground::Pending;

/// How many of an application's reading workers may be abandoned to calls
/// that never return.
const MAX_ABANDONED: usize = 2;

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
    Exited(Pid),
    /// Whether a thread of the process that must not stall has.
    Stalled(bool),
    /// What was due is.
    Due,
}

/// A batch Core awaits, or whose worker still runs.
#[derive(Debug)]
enum Request<E> {
    /// Its job, over this application's elements, is given or running.
    Running(Pid),
    /// Core awaits it no more, and its job runs.
    Withdrawn,
    /// Its next step is a `Barrier`, behind held events.
    Barrier(Run<E>),
}

/// The desktop's follow.
#[derive(Debug)]
enum Desktop<E> {
    /// Core has asked none.
    None,
    /// Its registration is being made. The updates wait for it, in order.
    Registering {
        number: RequestNumber,
        filters: Filters,
        updates: Vec<(Run<E>, Filters)>,
    },
    /// Events are heard.
    Following {
        number: RequestNumber,
        filters: Filters,
    },
}

/// An application whose events are heard.
#[derive(Debug)]
struct ListenedApp {
    /// Where the calls are made as its events are delivered.
    check: Slot,
    /// Where its elements are read for Core.
    reading: Slot,
    /// The probes of the last half second.
    probes: Vec<Probe>,
}

/// The listener's root.
#[derive(Debug)]
pub struct Listener<E> {
    reader: Reader<E>,
    registering: Slot,
    requests: BTreeMap<RequestNumber, Request<E>>,
    desktop: Desktop<E>,
    apps: BTreeMap<Pid, ListenedApp>,
    pending: Pending<(About, Msaa)>,
}

impl<E: Clone> Default for Listener<E> {
    fn default() -> Self {
        let mut reader = Reader::default();
        Self {
            registering: reader.open(),
            reader,
            requests: BTreeMap::new(),
            desktop: Desktop::None,
            apps: BTreeMap::new(),
            pending: Pending::Clear,
        }
    }
}

/// Whether NVDA drops a `WinEvent` by what came with it
/// (`IAccessibleHandler/internalWinEventHandler.py`).
fn dropped(kind: EventKind, msaa: &Msaa) -> bool {
    const WINDOW: i32 = 0;
    const CLIENT: i32 = -4;
    const CURSOR: i32 = -9;
    let ids = msaa.ids;
    let class = match &msaa.window {
        TellWindow::Found(facts) => facts.window.class.as_str(),
        // A destroyed window's facts may have gone with it.
        _ if kind == EventKind::Destroy => "",
        _ => return true,
    };
    class == "MSNHiddenWindowClass"
        || match kind {
            EventKind::Destroy => ids.object != WINDOW || ids.child != 0,
            EventKind::NameChange => ids.object == CURSOR,
            EventKind::Show => ids.object != CLIENT && ids.object <= 0,
            _ => false,
        }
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

/// An event with no id and nothing found.
fn tell(about: About, object: Told, window: TellWindow) -> Tell {
    Tell {
        ids: Vec::new(),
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
    }
}

impl<E: Clone> Listener<E> {
    /// Takes an input, and says what to do.
    pub fn step(&mut self, input: Input<E>, now: Time) -> Vec<Effect<E>> {
        match input {
            Input::Core(message) => self.message(message),
            Input::Completed(worker, outcome) => {
                if let Some((slot, outcome)) = self.reader.completed(worker, outcome) {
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
        self.reader.finish()
    }

    /// When it is next to be stepped with no other input.
    #[must_use]
    pub const fn next_due(&self) -> Option<Time> {
        self.pending.until()
    }

    /// The parts it shares with the outposts.
    #[must_use]
    pub const fn reader(&self) -> &Reader<E> {
        &self.reader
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
                    Asked::Batch(batch) => self.advance(Run::new(number, due, batch)),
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

    /// The application whose elements a batch names.
    fn app_of(&self, run: &Run<E>) -> Option<Pid> {
        let mut named = run.batch().ids().iter();
        named.find_map(|(_, id)| self.reader.ids.minted(*id)?.window?.process)
    }

    /// Takes a batch on: answers the steps that are the root's, and gives
    /// the others to its application's reading worker.
    fn advance(&mut self, mut run: Run<E>) {
        let number = run.number;
        while let Some(op) = run.next() {
            if of_worker(op) {
                let process = self.app_of(&run);
                let app = process.and_then(|process| Some((process, self.apps.get(&process)?)));
                if let Some((process, app)) = app {
                    self.requests.insert(number, Request::Running(process));
                    self.reader.give(app.reading, Job::Steps(run));
                    return;
                }
                // It reads what it heard, and nothing else.
                let ending = if run.batch().ids().is_empty() {
                    Ending::Refused(Refusal::Unsupported)
                } else {
                    Ending::NotThere
                };
                self.requests.remove(&number);
                self.reader.end(number, ending);
                return;
            }
            let outcome = match (run.unrun(), op) {
                (Some(outcome), _) => outcome,
                (None, Op::Barrier(_)) => {
                    if self.pending.until().is_some() {
                        self.requests.insert(number, Request::Barrier(run));
                        return;
                    }
                    StepOutcome::Done(Done::Barrier(self.reader.vitals()))
                }
                (None, Op::Follow(step)) => match &step.of {
                    Followed::Desktop(filters) => {
                        let (follow, filters) = (step.number, filters.clone());
                        match self.follow(follow, filters, run) {
                            Some((answered, outcome)) => {
                                run = answered;
                                outcome
                            }
                            None => return,
                        }
                    }
                    Followed::Object { .. } => StepOutcome::Refused(StepRefusal::Unsupported),
                },
                (None, _) => StepOutcome::Refused(StepRefusal::Unsupported),
            };
            run.answer(outcome);
        }
        let app = match self.requests.remove(&number) {
            Some(Request::Running(process)) => self.apps.get(&process),
            _ => None,
        };
        // A batch no worker ran brings no object.
        let slot = app.map_or(self.registering, |app| app.reading);
        self.reader.answer(slot, run);
    }

    /// Opens the desktop's follow, or takes its newer filters. An update
    /// before the registration is made waits for it.
    fn follow(
        &mut self,
        number: RequestNumber,
        filters: Filters,
        run: Run<E>,
    ) -> Option<(Run<E>, StepOutcome)> {
        let opened = match &mut self.desktop {
            Desktop::None => {
                let job = Job::Register(number, Registering::Desktop);
                self.reader.give(self.registering, job);
                self.desktop = Desktop::Registering {
                    number,
                    filters,
                    updates: Vec::new(),
                };
                Following::Opened
            }
            Desktop::Registering { updates, .. } => {
                updates.push((run, filters));
                return None;
            }
            Desktop::Following { filters: own, .. } => {
                *own = filters;
                Following::Updated
            }
        };
        Some((run, StepOutcome::Done(Done::Follow(opened))))
    }

    fn registered(&mut self, made: bool) {
        match std::mem::replace(&mut self.desktop, Desktop::None) {
            Desktop::Registering {
                number,
                filters,
                updates,
            } => {
                if made {
                    self.desktop = Desktop::Following { number, filters };
                } else {
                    self.reader.give(self.registering, Job::Unregister(number));
                    self.reader
                        .end(number, Ending::Ended(EndReason::FollowEnded));
                }
                for (mut run, newer) in updates {
                    let outcome = if let Desktop::Following { filters, .. } = &mut self.desktop {
                        *filters = newer;
                        StepOutcome::Done(Done::Follow(Following::Updated))
                    } else {
                        StepOutcome::Failed
                    };
                    run.answer(outcome);
                    self.advance(run);
                }
            }
            desktop => self.desktop = desktop,
        }
    }

    fn completed(&mut self, slot: Slot, outcome: Outcome<E>, now: Time) {
        match outcome {
            Outcome::Ran(run) => {
                if let Some(Request::Running(_)) = self.requests.get(&run.number) {
                    self.advance(run);
                } else {
                    self.requests.remove(&run.number);
                    self.reader.discard(slot, run);
                }
            }
            Outcome::Checked(checked) => self.checked(slot, *checked, now),
            Outcome::Registered(number, made) => {
                // One made for a follow that has ended says nothing of a
                // later one.
                if self.number() == Some(number) {
                    self.registered(made.is_ok());
                }
            }
            Outcome::Done => {}
        }
    }

    fn cancel(&mut self, number: RequestNumber, reason: CancelReason) {
        self.reader.forget(number);
        if self.number() == Some(number) {
            self.reader.give(self.registering, Job::Unregister(number));
            let desktop = std::mem::replace(&mut self.desktop, Desktop::None);
            if let Desktop::Registering { updates, .. } = desktop {
                for (mut run, _) in updates {
                    run.answer(StepOutcome::Failed);
                    self.advance(run);
                }
            }
        }
        if let Desktop::Registering { updates, .. } = &mut self.desktop {
            updates.retain(|(run, _)| run.number != number);
        }
        match self.requests.get(&number) {
            None | Some(Request::Withdrawn) => {}
            Some(Request::Barrier(_)) => {
                self.requests.remove(&number);
            }
            Some(Request::Running(_)) => {
                if let Some((slot, run)) = self.reader.take(number) {
                    self.requests.remove(&number);
                    self.reader.discard(slot, run);
                    return;
                }
                let stopped = self.reader.running(number);
                let stopped = stopped.filter(|_| reason == CancelReason::ForegroundStop);
                match stopped {
                    Some(slot) if self.reader.abandoned(slot) < MAX_ABANDONED => {
                        self.requests.remove(&number);
                        self.reader.abandon(slot);
                    }
                    _ => {
                        self.requests.insert(number, Request::Withdrawn);
                    }
                }
            }
        }
    }

    /// The number of the desktop's follow.
    const fn number(&self) -> Option<RequestNumber> {
        match &self.desktop {
            Desktop::None => None,
            Desktop::Registering { number, .. } | Desktop::Following { number, .. } => {
                Some(*number)
            }
        }
    }

    /// The follow's number, for an event that passes its filters.
    fn passes(&self, about: &About) -> Option<RequestNumber> {
        let (Desktop::Registering {
            number, filters, ..
        }
        | Desktop::Following { number, filters }) = &self.desktop
        else {
            return None;
        };
        let passes =
            filters.kinds.contains(&about.kind) && !filters.ignored.contains(&about.process);
        passes.then_some(*number)
    }

    fn heard(&mut self, heard: Heard<E>, now: Time) {
        let Heard { about, object } = heard;
        // TODO(port): the report of the hung window (the product phase's
        // hung applications), which no message carries yet.
        let hung = about.hung && hang_tested(about.kind);
        let passes = self.passes(&about).filter(|_| !hung);
        match (passes, object) {
            (
                Some(number),
                Object::Uia {
                    element,
                    runtime_id,
                },
            ) => {
                self.know(number, &about);
                self.check(about, element, runtime_id);
            }
            (Some(number), Object::Msaa(msaa)) if !dropped(about.kind, &msaa) => {
                self.know(number, &about);
                let event = (about.kind, msaa.ids.window);
                let front = msaa.front;
                let told = self.pending.place(event, front, now, (about, *msaa));
                self.tell_held(told);
            }
            (_, Object::Uia { element, .. }) => self.reader.release(self.registering, element),
            (_, Object::Msaa(_)) => {}
        }
    }

    /// Tells Core of a process before the first event naming it.
    fn know(&mut self, number: RequestNumber, about: &About) {
        if !self.apps.contains_key(&about.process) {
            let app = ListenedApp {
                check: self.reader.open(),
                reading: self.reader.open(),
                probes: Vec::new(),
            };
            self.apps.insert(about.process, app);
            self.reader.await_exit(about.process);
            let item = Item::Process {
                pid: about.process,
                identity: about.identity.clone(),
            };
            self.reader.tell(number, item);
        }
    }

    fn check(
        &mut self,
        about: About,
        element: Transit<E>,
        runtime_id: verbatim_model::property::RuntimeId,
    ) {
        let Some(app) = self.apps.get(&about.process) else {
            return;
        };
        let check = EventCheck {
            kept: self.reader.ids.kept(&runtime_id),
            probes: app.probes.clone(),
            about,
            element,
            runtime_id,
        };
        self.reader.give(app.check, Job::Check(Box::new(check)));
    }

    /// Tells Core an event whose calls are made.
    fn checked(&mut self, slot: Slot, checked: CheckedEvent<E>, now: Time) {
        let CheckedEvent {
            mut about,
            runtime_id,
            element,
            window,
            probe,
            keyboard_focus,
            kept,
            previous_sibling,
        } = checked;
        if let Some(app) = self.apps.get_mut(&about.process) {
            app.probes
                .retain(|old| probe_stands(old.began_us, now.0) && Some(*old) != probe);
            app.probes.extend(probe);
        }
        let number = self.passes(&about);
        // A progress bar's change is spoken from what came with it.
        let keeps = number.is_some() && about.kind != EventKind::UiaProgress;
        let token = match element {
            Ok(lent) if keeps => Some(self.reader.ids.keep(slot, lent, runtime_id.clone())),
            Ok(Lent { element, .. }) | Err(element) => {
                self.reader.release(slot, element);
                None
            }
        };
        let Some(number) = number else {
            return;
        };
        let place = |at| IdPlace { of: number.0, at };
        let mut ids = Vec::from_iter(token);
        let object = if ids.is_empty() {
            Told::Followed { runtime_id }
        } else {
            let token = IdRef::at(place(0));
            Told::Element { token, runtime_id }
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
        let tell = Tell {
            ids,
            checked: Some(checked),
            ..tell(about, object, window)
        };
        self.reader.tell(number, Item::Event(Box::new(tell)));
    }

    /// Tells Core the MSAA events whose foreground has come, or whose wait
    /// is over, and then answers the barriers behind them.
    fn tell_held(&mut self, held: Vec<(About, Msaa)>) {
        for (about, msaa) in held {
            if let Some(number) = self.passes(&about) {
                let tell = Tell {
                    owners: msaa.owners,
                    ..tell(about, Told::Msaa(msaa.ids), msaa.window)
                };
                self.reader.tell(number, Item::Event(Box::new(tell)));
            }
        }
        if self.pending.until().is_none() {
            let requests = self.requests.iter();
            let behind = requests.filter(|(_, request)| matches!(request, Request::Barrier(_)));
            let behind: Vec<_> = behind.map(|(number, _)| *number).collect();
            for number in behind {
                if let Some(Request::Barrier(run)) = self.requests.remove(&number) {
                    self.advance(run);
                }
            }
        }
    }

    fn exited(&mut self, process: Pid) {
        let Some(app) = self.apps.remove(&process) else {
            return;
        };
        let requests = self.requests.iter();
        let ended = requests.filter_map(|(number, request)| match request {
            Request::Running(of) if *of == process => Some(*number),
            _ => None,
        });
        for number in ended.collect::<Vec<_>>() {
            if let Some((slot, run)) = self.reader.take(number) {
                self.requests.remove(&number);
                self.reader.discard(slot, run);
            } else {
                self.requests.insert(number, Request::Withdrawn);
            }
            self.reader.end(number, Ending::NotThere);
        }
        self.reader
            .ids
            .lose_windows(|window| window.process == Some(process));
        self.reader.close(app.check);
        self.reader.close(app.reading);
        if let Some(number) = self.number() {
            self.reader
                .tell(number, Item::ProcessExited { pid: process });
        }
    }
}
