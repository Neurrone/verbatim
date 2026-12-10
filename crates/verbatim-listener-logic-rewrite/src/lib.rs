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

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Debug;

use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::NoAnswer;
use verbatim_model::peer::batch::Filters;
use verbatim_model::peer::window::{Class, TellWindow};
use verbatim_model::peer::{
    Answer, Ask, CancelReason, Checked, FromListener, ListenerAsk, ListenerResult,
    Outcome as Ending, ProcessKey, ProcessRun, RequestNumber, Spent, Tell, Time, ToListener, Told,
    Worked,
};
use verbatim_model::property::RuntimeId;
use verbatim_model::request::{MsaaIds, Probe, probe_stands};
use verbatim_model::{Pid, WindowHandle};
use verbatim_reader_rules_rewrite::crew::{Slot, WorkerId};
use verbatim_reader_rules_rewrite::event::{
    About, CheckedElement, CheckedEvent, EventCheck, Front, Heard, Msaa, Object, Programs,
};
use verbatim_reader_rules_rewrite::platform::{Call, CallError, UnopenedElement};
use verbatim_reader_rules_rewrite::reader::{Dump, Effect, Reader};
use verbatim_reader_rules_rewrite::role::ListenerAsks;
use verbatim_reader_rules_rewrite::run::Run;
use verbatim_reader_rules_rewrite::worker::{Completed, Job, Outcome};

pub use self::foreground::FOREGROUND_HOLD_US;
use self::foreground::Pending;

/// How many of an application's reading workers may be abandoned to calls
/// that never return.
const MOST_ABANDONED_EACH: usize = 2;

/// What the listener takes.
#[derive(Debug)]
pub enum Input<E: Debug> {
    /// A message from Core.
    Core(ToListener),
    /// What a worker's job gave, and the job's figures, which its thread
    /// took around it (`docs/design/logging-latency.md`, section 5).
    Completed(WorkerId, Outcome<E, FromListener>, Worked),
    /// Whether a registration was made.
    Registered(Call<()>),
    /// An event.
    Heard(Heard<E>),
    /// A watched run exited, or was gone as its watch opened.
    Exited(ProcessRun),
    /// A watched run that cannot be opened to wait on, which is watched no
    /// more and whose exit is never told, as an `Unopenable` program's is
    /// not (`docs/design/protocol.md`, change 4).
    Unopenable(ProcessRun),
    /// Whether a thread of the process that must not stall has.
    Stalled(bool),
    /// What was due is, with what is in front.
    Due(Front),
}

/// The listener's desktop registration, made at its start
/// (`docs/design/protocol.md`, change 4).
#[derive(Debug)]
enum Desktop {
    /// The registration thread makes it: the `SetFilters` asks that wait for
    /// it, in the order they came, each with the filters it applies as it is
    /// answered. A `Barrier` waits for it as for any work left.
    Registering(Vec<(RequestNumber, Filters)>),
    /// It is made: a `SetFilters` is applied and answered at once.
    Registered,
}

/// The listener's desktop registration failed, so it cannot hear what it
/// is for: the shell ends the process with `ReaderEnd::StartFailed`, whose
/// pipe's end answers every request it holds, and steps it no more
/// (`docs/design/protocol.md`, change 4).
#[derive(Debug, PartialEq, Eq)]
pub struct StartFailed;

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

/// The listener's record of a process id: the run it names now, made as Core
/// is told of it, changed only to a run created later, and dropped at that
/// run's exit (`docs/design/protocol.md`, change 4).
#[derive(Debug)]
struct ListenedApp {
    /// The run, as every message names it.
    key: ProcessKey,
    workers: Option<Workers>,
}

/// An MSAA event that waits for its foreground, with the program it names.
type HeldEvent = (About, ProcessKey, MsaaIds, TellWindow);

/// How a batch ends that names no element a worker keeps: the listener
/// reads what it heard, and nothing else.
fn unreachable(run: &Run) -> Ending<verbatim_model::peer::batch::Results> {
    if run.ids().is_empty() {
        Ending::Refused
    } else {
        Ending::NotThere
    }
}

/// The listener's root: always listening, from its start to its end
/// (`docs/design/protocol.md`, change 4).
#[derive(Debug)]
pub struct Listener<E: Debug> {
    reader: Reader<E, FromListener>,
    /// The processes whose events and programs are never told, from the
    /// launch line, the same for the whole run (change 5).
    ignored: BTreeSet<Pid>,
    desktop: Desktop,
    /// The filters applied, by the last `SetFilters` answered: none until
    /// the first, so that only what is told whatever the filters is told.
    /// Those still waiting for the registration are in [`Desktop`].
    filters: Filters,
    /// The `Barrier`s, each answered once no work is left.
    barriers: BTreeSet<RequestNumber>,
    /// By the id Windows names in an event.
    apps: BTreeMap<Pid, ListenedApp>,
    /// The runs Core has it watch, each until it reports the run's exit.
    watched: BTreeSet<ProcessRun>,
    pending: Pending<HeldEvent>,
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
    let Ok(Some(facts)) = &msaa.window else {
        return false;
    };
    let taken = match kind {
        EventKind::NameChange => ids.object != CURSOR,
        // A window's is taken of the one in front alone (ADR 0003), so of
        // none with nothing in front.
        EventKind::Show if of_window => msaa.front.window() == Some(ids.window),
        EventKind::Show => ids.object == CLIENT || ids.object > 0,
        EventKind::MsaaFocus
        | EventKind::Foreground
        | EventKind::ShellForeground
        | EventKind::MenuStart
        | EventKind::MenuEnd
        | EventKind::PopupStart
        | EventKind::PopupEnd
        | EventKind::SwitchEnd
        | EventKind::DesktopSwitch
        | EventKind::Alert
        | EventKind::ValueChange
        | EventKind::StateChange
        | EventKind::DescriptionChange
        | EventKind::Selection
        | EventKind::SelectionAdd
        | EventKind::SelectionRemove
        | EventKind::SelectionWithin
        | EventKind::Hide
        | EventKind::Destroy
        | EventKind::SystemCaret
        | EventKind::UiaFocus
        | EventKind::UiaMenuOpened
        | EventKind::UiaElementSelected
        | EventKind::UiaWindowOpened
        | EventKind::UiaNotification
        | EventKind::UiaProgress
        | EventKind::UiaPropertyChanged
        | EventKind::UiaTextChanged
        | EventKind::UiaTextSelectionChanged
        | EventKind::ConsoleCaret
        | EventKind::ConsoleUpdateRegion
        | EventKind::ConsoleUpdateSimple
        | EventKind::ConsoleUpdateScroll
        | EventKind::ConsoleLayout
        | EventKind::TerminalChanged
        | EventKind::HungWindow => true,
    };
    if of_window {
        ids.object = CLIENT;
    }
    taken && takes_of_class(kind, ids.object, &facts.window.class)
}

/// Whether NVDA takes an event of `kind` about `object` in a window of
/// `class`, by the drops it makes by its window's class
/// (`IAccessibleHandler/internalWinEventHandler.py` 137 to 170).
fn takes_of_class(kind: EventKind, object: i32, class: &Class) -> bool {
    let menu = matches!(
        kind,
        EventKind::MenuStart | EventKind::MenuEnd | EventKind::PopupStart | EventKind::PopupEnd
    );
    let foreground = matches!(kind, EventKind::Foreground | EventKind::ShellForeground);
    match class.name() {
        Some("MSNHiddenWindowClass") => false,
        // Excel's UI Automation events, proxied into `WinEvent`s, 145 to 150.
        Some("EXCEL7") => object <= 0,
        // The IME candidate window's menu events, 156 to 162.
        Some("Microsoft.IME.UIManager.CandidateWindow.Host") => !menu,
        // Program Manager's and the taskbar's foreground, 163 to 170.
        Some("Progman" | "Shell_TrayWnd") => !foreground,
        // NVDA drops no other class, and an unnamed one is none of these.
        Some(_) | None => true,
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

impl<E: Clone + Debug> Listener<E> {
    /// A listener that never tells of the processes `ignored`, its launch
    /// line's `--ignore-pids`, with what it does at its start: it has its
    /// desktop handlers registered before it answers anything, the
    /// registration thread's first command (`docs/design/protocol.md`,
    /// changes 4 and 10).
    #[must_use]
    pub fn new(ignored: BTreeSet<Pid>) -> (Self, Vec<Effect<E, FromListener>>) {
        let mut reader = Reader::default();
        reader.crew.most_abandoned = Some(MOST_ABANDONED_EACH);
        reader.effect(Effect::Own(ListenerAsks::RegisterDesktop));
        let mut listener = Self {
            reader,
            ignored,
            desktop: Desktop::Registering(Vec::new()),
            filters: Filters {
                kinds: BTreeSet::new(),
            },
            barriers: BTreeSet::new(),
            apps: BTreeMap::new(),
            watched: BTreeSet::new(),
            pending: Pending::Clear,
        };
        let started = listener.reader.finish();
        (listener, started)
    }

    /// Takes an input, and says what to do.
    ///
    /// # Errors
    ///
    /// Its desktop registration failed: the process ends.
    pub fn step(
        &mut self,
        input: Input<E>,
        now: Time,
    ) -> Result<Vec<Effect<E, FromListener>>, StartFailed> {
        match input {
            Input::Core(message) => self.message(message),
            Input::Completed(worker, outcome, figures) => {
                if let Some((slot, outcome)) = self.reader.crew.completed(worker, outcome) {
                    self.completed(slot, outcome, figures, now);
                }
            }
            Input::Registered(Ok(())) => self.registered(),
            Input::Registered(Err(
                CallError::Gone | CallError::Failed(_) | CallError::Refused | CallError::Defect,
            )) => {
                return Err(StartFailed);
            }
            Input::Heard(heard) => self.heard(heard, now),
            Input::Exited(process) => self.exited(process),
            Input::Unopenable(run) => {
                self.watched.remove(&run);
            }
            Input::Stalled(stalled) => self.reader.stalled = stalled,
            Input::Due(front) => {
                let due = self.pending.due(now);
                self.tell_held(due, &front);
            }
        }
        self.go_on();
        Ok(self.reader.finish())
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

    fn message(&mut self, message: ToListener) {
        match message {
            ToListener::Ask(Ask {
                number,
                deadline,
                held,
                ask,
            }) => {
                self.reader.held(&held);
                match ask {
                    ListenerAsk::Steps(batch) => {
                        let run = Run::reading_owners(number, deadline, batch.into_batch());
                        self.start(run);
                    }
                    ListenerAsk::SetFilters(filters) => match &mut self.desktop {
                        Desktop::Registering(waiting) => waiting.push((number, filters)),
                        Desktop::Registered => self.set_filters(number, filters),
                    },
                    ListenerAsk::Ping => {
                        let vitals = self.reader.vitals();
                        self.answer(number, ListenerResult::Pong(vitals));
                    }
                    ListenerAsk::Barrier => {
                        self.barriers.insert(number);
                    }
                }
            }
            ToListener::Cancel(cancel) => {
                for (number, reason) in cancel.cancelled {
                    self.barriers.remove(&number);
                    if let Desktop::Registering(waiting) = &mut self.desktop {
                        waiting.retain(|(waiting, _)| *waiting != number);
                    }
                    self.reader.cancel(number, reason);
                }
                self.reader.held(&cancel.held);
            }
            ToListener::HeldView(held) => self.reader.held(&held),
            ToListener::Watch(runs) => {
                for run in runs.iter() {
                    // A second watch of a run does nothing.
                    if self.watched.insert(*run) {
                        self.reader.effect(Effect::Own(ListenerAsks::Await(*run)));
                    }
                }
            }
        }
    }

    /// Answers a request with its result.
    /// Answers a request with its result, which no worker job gave.
    fn answer(&mut self, number: RequestNumber, result: ListenerResult) {
        let outcome = Ending::Result(result);
        let spent = Spent::NoWorker;
        self.reader.send(FromListener::Answer(Answer {
            number,
            outcome,
            spent,
        }));
    }

    /// Applies filters, and answers the `SetFilters` that set them.
    fn set_filters(&mut self, number: RequestNumber, filters: Filters) {
        self.filters = filters;
        self.answer(number, ListenerResult::FiltersSet);
    }

    /// Answers each `Barrier`, while no work is left: no event held, no
    /// worker's job but a release, and the desktop registered.
    fn go_on(&mut self) {
        let registering = matches!(self.desktop, Desktop::Registering(_));
        let works = registering || self.pending.until().is_some() || self.reader.crew.unfinished();
        if works {
            return;
        }
        for number in std::mem::take(&mut self.barriers) {
            self.answer(number, ListenerResult::Idle);
        }
    }

    /// Takes on a batch no worker has run, which holds nothing: every step
    /// the listener takes is a worker's, and a batch has one at least, so it
    /// gives the batch to the worker that reads for the application that has
    /// what it names.
    fn start(&mut self, run: Run) {
        match self.reader.ids.slot(run.ids()) {
            Some(slot) => self.reader.crew.give(slot, Job::Steps(run)),
            None => self
                .reader
                .end(run.number, unreachable(&run), Spent::NoWorker),
        }
    }

    /// Takes on a batch the worker in `slot` has run part of: gives its next
    /// step to the worker that reads for what it names, or answers it once
    /// every step has its outcome. The slot releases what it kept for it.
    /// The job that ran its part is `worked`, which answers it when it is
    /// its last; a batch whose next steps go to another worker is answered
    /// with that worker's job.
    fn advance(&mut self, slot: Slot, mut run: Run, worked: Worked) {
        let spent = Spent::Worker(worked);
        if run.next().is_none() {
            let programs = run.take_programs();
            self.know_programs(programs);
            return self.reader.answer(slot, run, spent);
        }
        if let Some(next) = self.reader.ids.slot(run.ids()) {
            return self.reader.crew.give(next, Job::Steps(run));
        }
        self.reader.end(run.number, unreachable(&run), spent);
        self.reader.crew.discard(slot, run);
    }

    /// The desktop registration is made: applies and answers the
    /// `SetFilters` that waited for it, in the order they came.
    fn registered(&mut self) {
        match std::mem::replace(&mut self.desktop, Desktop::Registered) {
            Desktop::Registering(waiting) => {
                for (number, filters) in waiting {
                    self.set_filters(number, filters);
                }
            }
            Desktop::Registered => {
                let twice = "a second desktop registration";
                self.reader.effect(Effect::Defect(twice));
            }
        }
    }

    fn completed(
        &mut self,
        slot: Slot,
        outcome: Completed<E, FromListener>,
        worked: Worked,
        now: Time,
    ) {
        match outcome {
            Completed::Ran(run) => self.advance(slot, run, worked),
            Completed::Own(checked) => self.checked(slot, *checked, worked, now),
            Completed::Done => {}
        }
    }

    /// Releases an element of an event not checked: on its application's
    /// check worker, or on the registration thread when it has none.
    fn release(&mut self, process: Pid, element: UnopenedElement<E>) {
        let workers = self.apps.get(&process).and_then(|app| app.workers.as_ref());
        if let Some(workers) = workers {
            self.reader.crew.release(workers.check, vec![element]);
        } else {
            let unkept = Effect::ReleaseOnRegistration(vec![element]);
            self.reader.effect(unkept);
        }
    }

    /// Whether an event is told: never one of an ignored process; a
    /// window's destruction whatever the filters, and any other kind once
    /// they allow it (`docs/design/protocol.md`, change 4).
    fn passes(&self, kind: EventKind, process: Pid) -> bool {
        let allowed = kind == EventKind::Destroy || self.filters.kinds.contains(&kind);
        allowed && !self.ignored.contains(&process)
    }

    /// The program an event is told of, `None` when Core is not told of it.
    /// Its process is known first, by the run read as it arrived; one that
    /// had ended by then is named by the record of its id.
    fn awaits(&mut self, about: &About) -> Option<ProcessKey> {
        if !self.passes(about.kind, about.process) {
            return None;
        }
        match &about.program {
            Some(program) => self.learn(program.key),
            None => self.apps.get(&about.process).map(|app| app.key),
        }
    }

    /// Knows the programs that windows about to be sent name, as it knows
    /// an event's, whatever the filters: a console window's owner is its
    /// client, which may never be an event's process.
    fn know_programs(&mut self, programs: Programs) {
        let new: Vec<_> = programs
            .into_iter()
            .filter(|key| !self.ignored.contains(&key.pid()))
            .collect();
        for key in new {
            self.learn(key);
        }
    }

    /// Takes a read of a process, made before what this root has taken
    /// since: the key that names what was read, `None` for a run older
    /// than the one recorded, which has exited. The record of its id changes
    /// only to a run created later, or from an unopenable run to an opened
    /// one, and Core is told of the change before what names it. No exit is
    /// told from a read: the replaced run's own wait tells it.
    fn learn(&mut self, read: ProcessKey) -> Option<ProcessKey> {
        let pid = read.pid();
        let held = self.apps.get(&pid).map(|app| app.key);
        match (held, read) {
            (None, _) => {}
            (Some(held), read) if held == read => return Some(held),
            (Some(ProcessKey::Run(held)), ProcessKey::Run(run)) if run.created < held.created => {
                return None;
            }
            // A failed read cannot show the opened run to have exited.
            (Some(held @ ProcessKey::Run(_)), ProcessKey::Unopenable(_)) => return Some(held),
            (Some(_), _) => self.forget(pid),
        }
        let workers = None;
        self.apps.insert(pid, ListenedApp { key: read, workers });
        self.reader.send(FromListener::Process(read));
        Some(read)
    }

    fn heard(&mut self, heard: Heard<E>, now: Time) {
        let Heard { about, mut object } = heard;
        let taken = match &mut object {
            Object::Uia { .. } => true,
            Object::Msaa(msaa) => takes(about.kind, msaa),
        };
        let awaited = if taken { self.awaits(&about) } else { None };
        let hang = awaited.and_then(|key| about.hang(key));
        let hang = hang.filter(|_| hang_tested(about.kind));
        match (object, hang, awaited) {
            (
                Object::Uia {
                    element,
                    runtime_id,
                },
                None,
                Some(_),
            ) => self.check(about, element, runtime_id),
            (Object::Msaa(msaa), None, Some(key)) => {
                let event = (about.kind, msaa.ids.window);
                let front = msaa.front;
                let held = (about, key, msaa.ids, msaa.window);
                let told = self.pending.place(event, front.window(), now, held);
                self.tell_held(told, &front);
            }
            (object, hang, _) => {
                if let Some(hang) = hang {
                    self.tell(hang);
                }
                if let Object::Uia { element, .. } = object {
                    self.release(about.process, element);
                }
            }
        }
    }

    /// Has the calls made that NVDA's handler for an event makes.
    fn check(&mut self, about: About, element: UnopenedElement<E>, runtime_id: RuntimeId) {
        let crew = &mut self.reader.crew;
        let Some(app) = self.apps.get_mut(&about.process) else {
            let unkept = Effect::ReleaseOnRegistration(vec![element]);
            return self.reader.effect(unkept);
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

    /// Tells Core an event whose calls are made, by the worker job `worked`.
    fn checked(&mut self, slot: Slot, checked: CheckedEvent<E>, worked: Worked, now: Time) {
        let CheckedEvent {
            about,
            runtime_id,
            element,
            programs,
            window,
            probe,
            keyboard_focus,
            kept,
        } = checked;
        // Judged before its element is kept, as `tell` judges it, so that no
        // element is kept for a message not sent.
        let passes = self.passes(about.kind, about.process) && !self.root_ignored(&window);
        let app = self.apps.get_mut(&about.process);
        let app = app.and_then(|app| Some((app.key, app.workers.as_mut()?)));
        // One that has exited since has other workers, or none, as has one
        // whose record changed to a later run.
        let app = app.filter(|(_, workers)| passes && workers.check == slot);
        let Some((key, workers)) = app else {
            return self.reader.crew.release(slot, vec![element.into_element()]);
        };
        workers
            .probes
            .retain(|_, old| probe_stands(old.began_us, now.0));
        let probed = probe.map(|probe| (probe.window, probe));
        workers.probes.extend(probed);
        // A progress bar's change is spoken from what came with it.
        let element = match element {
            CheckedElement::Placed(lent) if about.kind != EventKind::UiaProgress => Ok(lent),
            element @ (CheckedElement::Placed(_) | CheckedElement::Unplaced(_)) => {
                Err(element.into_element())
            }
        };
        let reading = workers.reading;
        // One released since is no one's last focus.
        let kept = kept.into_iter();
        let kept = kept.filter_map(|(id, focus)| Some((self.reader.ids.reference(id)?, focus)));
        let kept = kept.collect();
        let checked = Checked {
            probe,
            keyboard_focus,
            kept,
            worked,
        };
        self.know_programs(programs);
        let tell = |object| {
            FromListener::Event(Box::new(Tell {
                checked: Some(checked),
                ..about.tell(key, object, window)
            }))
        };
        // Told whenever it is checked: `passes` judged it as `tell` would,
        // and its process's record is the run it names.
        match element {
            Ok(lent) => {
                let kept = self.reader.ids.keep(reading, lent, runtime_id.clone());
                self.reader
                    .send_kept(kept, |token| tell(Told::Element { token, runtime_id }));
            }
            Err(element) => {
                self.reader.crew.release(slot, vec![element]);
                self.reader.send(tell(Told::Followed { runtime_id }));
            }
        }
    }

    /// Tells Core an event, unless the run it names is no longer the one its
    /// id is recorded as, since it has exited, or its window's top-level
    /// window is an ignored process's (`docs/design/protocol.md`, change 5).
    fn tell(&mut self, tell: Tell) {
        let pid = tell.process.pid();
        let current = self
            .apps
            .get(&pid)
            .is_some_and(|app| app.key == tell.process);
        if self.passes(tell.kind, pid) && current && !self.root_ignored(&tell.window) {
            self.reader.send(FromListener::Event(Box::new(tell)));
        }
    }

    /// Whether an event's window's top-level window is an ignored process's.
    fn root_ignored(&self, window: &TellWindow) -> bool {
        match window {
            Ok(Some(facts)) => facts
                .root
                .process
                .is_some_and(|root| self.ignored.contains(&root)),
            Ok(None) | Err(NoAnswer::Gone | NoAnswer::Failed(_) | NoAnswer::Defect) => false,
        }
    }

    /// Tells Core the MSAA events whose foreground has come, or whose wait
    /// is over, judged by what is in front now.
    fn tell_held(&mut self, held: Vec<HeldEvent>, front: &Front) {
        for (about, key, ids, mut window) in held {
            if let Ok(Some(facts)) = &mut window {
                front.judge(facts);
            }
            self.tell(about.tell(key, Told::Msaa(ids), window));
        }
    }

    /// A watched run exited: drops all that was of it, then tells Core.
    fn exited(&mut self, run: ProcessRun) {
        if !self.watched.remove(&run) {
            return;
        }
        let pid = run.pid;
        if self
            .apps
            .get(&pid)
            .is_some_and(|app| app.key == ProcessKey::Run(run))
        {
            self.forget(pid);
        }
        self.reader.send(FromListener::ProcessExited(run));
    }

    /// Drops the record of the id `pid` and all that was of its run.
    fn forget(&mut self, pid: Pid) {
        let app = self.apps.remove(&pid);
        if let Some(Workers { check, reading, .. }) = app.and_then(|app| app.workers) {
            for number in self.reader.crew.requests(reading) {
                self.reader.cancel(number, CancelReason::Withdrawn);
                self.reader.end(number, Ending::NotThere, Spent::NoWorker);
            }
            self.reader.ids.lose(|slot, _| slot == reading);
            self.reader.crew.close(check);
            self.reader.crew.close(reading);
        }
    }
}

#[cfg(test)]
mod tests {
    use verbatim_model::event_kind::EventKind;

    use super::{Class, takes_of_class};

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
                takes_of_class(kind, object, &Class::of(class)),
                taken,
                "{class} {kind:?} {object}"
            );
        }
    }
}
