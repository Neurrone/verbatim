//! The rewrite's focus listener: what hears the events of every
//! application, as one reducer (`docs/design/rewrite/design.md`, "The
//! listener"). It makes the calls NVDA's handlers make as each event is
//! delivered, on a worker of the event's application, and tells Core.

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

mod foreground;

use std::collections::BTreeMap;
use std::num::NonZeroU32;

use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{
    Done, Filters, Follow, Followed, Missing, Op, StepOutcome, StepRefusal,
};
use verbatim_model::peer::{
    Ask, Asked, CancelReason, Checked, EndReason, Item, Outcome as Ending, ProcessKey, Refusal,
    RequestNumber, Running, Tell, Time, ToPeer, Told,
};
use verbatim_model::property::RuntimeId;
use verbatim_model::request::{MsaaIds, Probe, probe_stands};
use verbatim_model::tell::TellWindow;
use verbatim_model::{Pid, WindowHandle};
use verbatim_reader_rules_rewrite::arena::Lent;
use verbatim_reader_rules_rewrite::crew::{Slot, WorkerId};
use verbatim_reader_rules_rewrite::event::{
    About, CheckedEvent, EventCheck, Front, Heard, Msaa, Object, Programs,
};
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
    /// What was due is, with what is in front.
    Due(Front),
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
    /// The probes of the last half second, by window.
    probes: BTreeMap<WindowHandle, Probe>,
}

/// An application Core knows.
#[derive(Debug)]
struct ListenedApp {
    /// When its process was created.
    created: Option<u64>,
    workers: Option<Workers>,
}

/// An MSAA event that waits for its foreground.
type HeldEvent = (About, MsaaIds, TellWindow);

/// The listener's root.
#[derive(Debug)]
pub struct Listener<E> {
    reader: Reader<E>,
    registering: Slot,
    /// The batches whose next step must wait, each with the slot of what is
    /// kept for it.
    waiting: BTreeMap<RequestNumber, (Slot, Run<E>)>,
    desktop: Option<Desktop>,
    apps: BTreeMap<Pid, ListenedApp>,
    pending: Pending<HeldEvent>,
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
        EventKind::Show if of_window => msaa.front.window == ids.window,
        EventKind::Show => ids.object == CLIENT || ids.object > 0,
        _ => true,
    };
    if of_window {
        ids.object = CLIENT;
    }
    taken && takes_of_class(kind, ids.object, &facts.window.class)
}

/// Whether NVDA takes an event of `kind` about `object` in a window of
/// `class`, by the drops it makes by its window's class
/// (`IAccessibleHandler/internalWinEventHandler.py` 137 to 170).
fn takes_of_class(kind: EventKind, object: i32, class: &str) -> bool {
    let menu = matches!(
        kind,
        EventKind::MenuStart | EventKind::MenuEnd | EventKind::PopupStart | EventKind::PopupEnd
    );
    let foreground = matches!(kind, EventKind::Foreground | EventKind::ShellForeground);
    match class {
        "MSNHiddenWindowClass" => false,
        // Excel's UI Automation events, proxied into `WinEvent`s, 145 to 150.
        "EXCEL7" => object <= 0,
        // The IME candidate window's menu events, 156 to 162.
        "Microsoft.IME.UIManager.CandidateWindow.Host" => !menu,
        // Program Manager's and the taskbar's foreground, 163 to 170.
        "Progman" | "Shell_TrayWnd" => !foreground,
        _ => true,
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
            Input::Due(front) => {
                let due = self.pending.due(now);
                self.tell_held(due, front);
            }
        }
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
                    Asked::Batch(batch) => match batch.watch() {
                        Some(Followed::Desktop { filters, known }) if self.desktop.is_none() => {
                            self.follow(number, filters.clone(), known);
                        }
                        Some(_) => {
                            self.reader
                                .end(number, Ending::Refused(Refusal::Unsupported));
                        }
                        // Nothing is kept for a batch no worker has run.
                        None => {
                            let run = Run::reading_owners(number, due, batch);
                            self.advance(self.registering, run);
                        }
                    },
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
    /// application that has what it names.
    fn advance(&mut self, slot: Slot, mut run: Run<E>) {
        while let Some(op) = run.next() {
            if of_worker(op) {
                if let Some(slot) = self.reader.ids.slot(run.ids()) {
                    return self.reader.crew.give(slot, Job::Steps(run));
                }
                // It reads what it heard, and nothing else.
                let ending = if run.ids().is_empty() {
                    Ending::Refused(Refusal::Unsupported)
                } else {
                    Ending::NotThere
                };
                self.reader.end(run.number, ending);
                return self.reader.crew.discard(slot, run);
            }
            let outcome = match (run.unrun(), op) {
                (None, Op::Follow(step)) => self.change(step),
                (None, Op::Ping(_)) => Some(StepOutcome::Done(Done::Ping(self.reader.vitals()))),
                (None, Op::Barrier(_)) => {
                    let works = self.pending.until().is_some() || self.reader.crew.unfinished();
                    (!works).then_some(StepOutcome::Done(Done::Barrier(())))
                }
                (outcome, _) => outcome.or(Some(StepOutcome::Refused(StepRefusal::Unsupported))),
            };
            let Some(outcome) = outcome else {
                self.waiting.insert(run.number, (slot, run));
                return;
            };
            run.answer(outcome);
        }
        let programs = run.take_programs();
        self.know_programs(programs);
        self.reader.answer(slot, run);
    }

    /// Opens the desktop's follow.
    fn follow(&mut self, number: RequestNumber, filters: Filters, known: &[ProcessKey]) {
        for process in known {
            self.know(*process);
        }
        let job = Job::Register(number, Registering::Desktop);
        self.reader.crew.give(self.registering, job);
        self.desktop = Some(Desktop {
            number,
            filters,
            registered: false,
        });
    }

    /// Takes the newer filters of the desktop's follow; `None` while its
    /// registration is being made.
    fn change(&mut self, step: &Follow) -> Option<StepOutcome> {
        let Followed::Filters(filters) = &step.of else {
            return Some(StepOutcome::Refused(StepRefusal::Unsupported));
        };
        Some(match &mut self.desktop {
            Some(desktop) if !desktop.registered => return None,
            Some(desktop) => {
                desktop.filters = filters.clone();
                StepOutcome::Done(Done::Follow(()))
            }
            None => StepOutcome::NotThere(Missing::Object),
        })
    }

    /// Ends the desktop's follow, if it has this number; whether it did.
    fn unfollow(&mut self, number: RequestNumber) -> bool {
        let follow = self.desktop.take_if(|desktop| desktop.number == number);
        if follow.is_some() {
            let job = Job::Unregister(number);
            self.reader.crew.give(self.registering, job);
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
            self.tell_process(number, about.process, running);
        }
        passes.is_some() && self.apps.contains_key(&about.process)
    }

    /// Knows the processes that windows about to be sent name as their
    /// owners, as it knows an event's: a console window's is its client,
    /// which may never be an event's process. A worker read them before
    /// what this root has taken since, so of one whose id it knows, only a
    /// read of a process created later replaces it, the one it knew having
    /// exited, as Windows gives an ended process's id to a later one. One
    /// that has exited since it was read is known again, and its wait
    /// reports the exit at once ([`Effect::Await`]).
    fn know_programs(&mut self, programs: Programs) {
        let Some(desktop) = &self.desktop else {
            return;
        };
        let number = desktop.number;
        let ignored = &desktop.filters.ignored;
        let apps = &self.apps;
        let new = programs.into_iter();
        let newer = |pid: &Pid, running: &Running| match (apps.get(pid), running) {
            (None, _) => true,
            (Some(known), Running::Opened { created, .. }) => {
                known.created.is_some_and(|known| *created > known)
            }
            (Some(_), Running::Unopenable) => false,
        };
        let new: Vec<_> = new
            .filter(|(pid, running)| !ignored.contains(pid) && newer(pid, running))
            .collect();
        for (pid, running) in new {
            self.tell_process(number, pid, &running);
        }
    }

    /// Tells Core of a process it does not know, before what names it.
    fn tell_process(&mut self, number: RequestNumber, pid: Pid, running: &Running) {
        if self.know(ProcessKey::of(pid, running)) {
            let running = running.clone();
            self.reader.tell(number, Item::Process { pid, running });
        }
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
                let held = (about, msaa.ids, msaa.window);
                let told = self.pending.place(event, front.window, now, held);
                self.tell_held(told, front);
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
            probes: BTreeMap::new(),
        });
        let check = EventCheck {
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
            programs,
            window,
            probe,
            keyboard_focus,
            kept,
            previous_sibling,
        } = checked;
        let passes = self.passes(about.kind, about.process).is_some();
        let app = self.apps.get_mut(&about.process);
        let workers = app.and_then(|app| app.workers.as_mut());
        // One that has exited since has other workers, or none.
        let workers = workers.filter(|workers| passes && workers.check == slot);
        let Some(workers) = workers else {
            return self.reader.crew.release(slot, vec![element]);
        };
        workers
            .probes
            .retain(|_, old| probe_stands(old.began_us, now.0));
        let probed = probe.map(|probe| (probe.window, probe));
        workers.probes.extend(probed);
        // A progress bar's change is spoken from what came with it.
        let of = of.filter(|_| about.kind != EventKind::UiaProgress);
        let object = if let Some(window) = of {
            let lent = Lent { element, window };
            let ids = &mut self.reader.ids;
            let token = ids.keep(workers.reading, lent, runtime_id.clone());
            Told::Element { token, runtime_id }
        } else {
            self.reader.crew.release(slot, vec![element]);
            Told::Followed { runtime_id }
        };
        // One released since is no one's last focus.
        let kept = kept.into_iter();
        let kept = kept.filter_map(|(id, focus)| Some((self.reader.ids.reference(id)?, focus)));
        let kept = kept.collect();
        if let TellWindow::Found(facts) = &window {
            about.thread = NonZeroU32::new(facts.window.thread);
        }
        let checked = Checked {
            probe,
            keyboard_focus,
            kept,
            previous_sibling,
        };
        self.know_programs(programs);
        self.tell(Tell {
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
    /// is over, judged by what is in front now.
    fn tell_held(&mut self, held: Vec<HeldEvent>, front: Front) {
        for (about, ids, mut window) in held {
            if let TellWindow::Found(facts) = &mut window {
                front.judge(facts);
            }
            self.tell(about.tell(Told::Msaa(ids), window));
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

#[cfg(test)]
mod tests {
    use verbatim_model::event_kind::EventKind;

    use super::takes_of_class;

    /// NVDA's drops by the window's class
    /// (`IAccessibleHandler/internalWinEventHandler.py` 145 to 170), each
    /// with an event it keeps beside it.
    #[test]
    fn events_are_dropped_by_their_windows_class_as_nvda_drops_them() {
        let cases = [
            ("EXCEL7", EventKind::NameChange, 3, false),
            ("EXCEL7", EventKind::NameChange, -4, true),
            (
                "Microsoft.IME.UIManager.CandidateWindow.Host",
                EventKind::PopupStart,
                -4,
                false,
            ),
            (
                "Microsoft.IME.UIManager.CandidateWindow.Host",
                EventKind::MenuEnd,
                -4,
                false,
            ),
            (
                "Microsoft.IME.UIManager.CandidateWindow.Host",
                EventKind::NameChange,
                -4,
                true,
            ),
            ("Progman", EventKind::Foreground, -4, false),
            ("Shell_TrayWnd", EventKind::ShellForeground, -4, false),
            ("Shell_TrayWnd", EventKind::NameChange, -4, true),
            ("MSNHiddenWindowClass", EventKind::NameChange, -4, false),
            ("Notepad", EventKind::Foreground, 3, true),
        ];
        for (class, kind, object, taken) in cases {
            assert_eq!(
                takes_of_class(kind, object, class),
                taken,
                "{class} {kind:?} {object}"
            );
        }
    }
}
