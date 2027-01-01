//! The rewrite's focus listener: what hears the events of every
//! application, as one reducer (ADR 0007, "The rewrite", "Where state lives"). It makes the calls NVDA's handlers make as each event is
//! delivered, on a worker of the event's application, and tells Core.
//!
//! Tier: logic. The rewrite's listener, which hears the events of every application, as one reducer whose parts are `verbatim-reader-process`'s. `Listener::step` runs in the listener process's reducer thread; its workers read and its registration thread registers. Start reading at `Listener::step` and `root::ListenerRoot`, the listener as the shell's neutral half steps it, live and in the replay alike.
//!
//! - The desktop's follow is one value, `Desktop`; a second is refused.
//! - Each application heard from through UI Automation has two workers, so a stuck one holds up no other: one makes the calls for its events, the other reads its elements for Core. A plain-slot worker, tied to no application and never closed, runs every batch that reads a window as NVDA's plain `Window`, with calls to Windows alone, so a hung application cannot hold it.
//! - Core is told of a process, by its key, before its first event, and of a window's owner before the first event or answer that names the window. The listener keeps one record per process id and is never told an exit by a read; Core tells it a run's exit, and it forgets the record only if it is that run.
//! - Every `WinEvent` is told as the hook heard it, after NVDA's callback drops, with no read of its window but its class: those by the class are rules, which the hook's thread judges by the refusals the root sends it, as the check of a UI Automation event does by the root's before its other calls. Core's drain reads the window and defers a foreground whose window is not in front yet, as NVDA does. The listener sets no timer.
//! - A UI Automation focus is told only once its window was found, and names an element that the listener keeps, since Core asks about it next.
//! - It reads only elements it was told of: a batch that names none is refused. A UI Automation event from a hung window is dropped and reported as `HungWindow`.
//! - Its root has a stage before its rules, which takes them and a recording's messages alone, and one after: it hears nothing without rules, since setting the desktop's hooks, and then registering for UI Automation, is what it does as they come. It tells no UI Automation event that comes before the registration is made. A UI Automation event is told with the generation of the rules the root had as it took the event, and its check holds those rules itself, so one that waits behind a stuck check keeps them. A `WinEvent` is told with the generation whose refusals the hook's thread judged it by, which can be older until that thread has taken the newest.
//! - Its root's part, written only by its `Saves::saved`, which pairs the root's own quiet token with its save, holds the listener with its rules, which of them Core knows it uses, its probes and its desktop's `WinEvent` hooks, which the event thread sets once; neither the root nor the listener has a `Serialize` of its own, and neither is quiet until those hooks are set.

// Unit tests may panic, index, cast and compute freely.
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
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]

pub mod root;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Debug;
use std::sync::Arc;

use verbatim_model::objects::ElementKey;
use verbatim_model::objects::{Probe, probe_stands};
use verbatim_model::window::ServingProcess;
use verbatim_model::{Pid, WindowHandle};
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{
    Answer, CancelReason, EventKind, EventStamp, FromListener, HungTell, ListenerAsk,
    ListenerResult, ListenerTell, Outcome as Ending, ProcessKey, Program, ReaderChecked,
    ReaderKept, ReaderTold, ReaderUiaFocusTell, ReaderUiaTell, RequestNumber, Spent, Time,
    ToListener, WinEventTell, Worked,
};
use verbatim_reader_process::crew::{Retired, Slot, WorkerId};
use verbatim_reader_process::job::{Completed, Job, Outcome};
use verbatim_reader_process::quiet::{NotQuiet, Quiet, Scoped};
use verbatim_reader_process::reader::{Dump, Effect, Reader};
use verbatim_reader_process::role::ListenerAsks;
use verbatim_reader_process::win_event::{DesktopHook, HookRefusals};
use verbatim_reading::event::{
    About, CheckedEvent, EventCheck, FoundEvent, Heard, Object, Programs, Said, UnplacedEvent,
};
use verbatim_reading::platform::{Call, CallError, UnopenedElement};
use verbatim_reading::run::Run;
use verbatim_rule_types::{ListenerRules, RulesGeneration, RulesInUse};

/// How many of an application's reading workers may be abandoned to calls
/// that never return.
const MOST_ABANDONED_EACH: usize = 2;

/// What the listener takes.
#[derive(Debug)]
pub enum Input<E: Debug> {
    /// A message from Core.
    Core(ToListener),
    /// What a worker's job gave, and the job's figures, which its thread
    /// took around it (ADR 0011, "Logging and latency").
    Completed(WorkerId, Outcome<E, FromListener>, Worked),
    /// A worker's job panicked: the worker is retired
    /// (`Reader::retire`).
    Panicked(WorkerId),
    /// Whether a registration was made.
    Registered(Call<()>),
    /// A UI Automation event.
    Heard(Heard<E>),
    /// A `WinEvent` the hook kept and no rule refused, told at once: Core's drain
    /// reads its window.
    WinEvent(WinEventTell),
    /// Its desktop's hooks are set: these.
    HooksSet(Vec<DesktopHook>),
    /// The hook thread judges by the refusals of this generation from here on.
    RefusalsTaken(RulesGeneration),
}

/// What the listener hears the desktop by, made as it starts: its hooks, and
/// then its registration (ADR 0005, "The listener's start"). A `Barrier` waits
/// for both as for any work left, so Core's readiness, which waits on its first
/// `Barrier`, follows them.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
enum Desktop {
    /// The hook thread sets its hooks. Nothing is saved, since a replay would
    /// not know them.
    Hooking,
    /// Its hooks are set, never to change, and the registration thread
    /// registers for UI Automation's events.
    Registering(Vec<DesktopHook>),
    /// Both are made.
    Registered(Vec<DesktopHook>),
}

/// The listener's desktop registration failed, so it cannot hear what it
/// is for: the shell ends the process with `ReaderEnd::StartFailed`, whose
/// pipe's end answers every request it holds, and steps it no more.
#[derive(Debug, PartialEq, Eq)]
pub struct StartFailed;

/// The workers of an application whose elements are heard of.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct Workers {
    /// Where the calls are made as its events are delivered.
    check: Slot,
    /// Where its elements are read for Core, and released.
    reading: Slot,
    /// The probes of the last half second, by window, saved with the root
    /// as plain data.
    #[serde(with = "verbatim_reading::saved::pairs")]
    probes: BTreeMap<WindowHandle, Probe>,
}

/// The listener's record of a process id: the run it names now, made as Core
/// is told of it, and changed only to a run created later, which drops all
/// that was of the earlier run. It ends, with its workers, at Core's
/// `Exited` of its run, which Core's shell watches, or the listener's end;
/// an unopenable run's exit is never told, so its record ends only at a
/// read of an opened run of its id.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct ListenedApp {
    /// The run, as every message names it.
    key: ProcessKey,
    workers: Option<Workers>,
}

/// How a batch ends that names no element a worker keeps: the listener
/// reads what it heard, and nothing else.
fn unreachable(run: &Run) -> Ending<verbatim_protocol::peer::batch::Results> {
    if run.ids().is_empty() {
        Ending::Refused
    } else {
        Ending::NotThere
    }
}

/// The listener's root: always listening, from its start to its end. It
/// has no `Serialize` of its own: its root saves it, given the root's own
/// quiet token ([`root::ListenerRoot`]'s `Saves`).
#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(
    remote = "Self",
    bound(
        serialize = "E: serde::Serialize",
        deserialize = "E: verbatim_reading::saved::Element"
    )
)]
pub struct Listener<E: Debug> {
    /// First, so a save or a restore outside its scope is refused before
    /// any other record is written or read.
    #[serde(with = "verbatim_reader_process::quiet::scope")]
    scoped: Scoped,
    reader: Reader<E, FromListener>,
    /// The processes whose events and programs are never told, from the
    /// launch line, the same for the whole run.
    ignored: BTreeSet<Pid>,
    /// The rules it judges by, the newest.
    rules: Arc<ListenerRules>,
    /// The generation whose refusals judged the `WinEvent`s it takes now, which the
    /// hook thread's word changes, behind the last event judged by older ones.
    hook_uses: RulesGeneration,
    /// What Core knows of the rules it uses: its first alone, or what it last
    /// told.
    in_use: RulesInUse,
    desktop: Desktop,
    /// The `Barrier`s, each answered once no work is left.
    barriers: BTreeSet<RequestNumber>,
    /// By the id Windows names in an event.
    #[serde(with = "verbatim_reading::saved::pairs")]
    apps: BTreeMap<Pid, ListenedApp>,
    /// The worker that reads windows as NVDA's plain `Window`, tied to no
    /// application and never closed, so a hung application cannot hold it.
    plain: Slot,
}

impl<E: Clone + Debug> Listener<E> {
    /// A listener that never tells of the processes `ignored`, its launch
    /// line's `--ignore-pids`, and judges by `rules`, with what it does at its
    /// start: its hooks are set, and its registration follows them.
    #[must_use]
    pub fn new(
        ignored: BTreeSet<Pid>,
        rules: ListenerRules,
    ) -> (Self, Vec<Effect<E, FromListener>>) {
        let mut reader = Reader::default();
        reader.crew.most_abandoned = Some(MOST_ABANDONED_EACH);
        reader.effect(Effect::Own(ListenerAsks::SetHooks(HookRefusals::of(
            &rules,
        ))));
        let plain = reader.crew.open();
        let mut listener = Self {
            scoped: Scoped::default(),
            reader,
            ignored,
            in_use: RulesInUse::only(rules.windows.generation),
            hook_uses: rules.windows.generation,
            rules: Arc::new(rules),
            desktop: Desktop::Hooking,
            barriers: BTreeSet::new(),
            apps: BTreeMap::new(),
            plain,
        };
        let started = listener.reader.finish();
        (listener, started)
    }

    /// The token it is saved with, given only when no post holds a job
    /// ([`Crew::quiet`](verbatim_reader_process::crew::Crew::quiet)), its
    /// hooks are set and they judge by its newest rules.
    ///
    /// # Errors
    ///
    /// [`NotQuiet`]: a job is under way, effects wait, or its hooks are being
    /// set or judge by older rules.
    pub fn quiet(&self) -> Result<Quiet<'_>, NotQuiet> {
        match self.desktop {
            Desktop::Hooking => Err(NotQuiet::Starting),
            Desktop::Registering(_) | Desktop::Registered(_) if self.hook_is_behind() => {
                Err(NotQuiet::Refusals)
            }
            Desktop::Registering(_) | Desktop::Registered(_) => self.reader.crew.quiet(),
        }
    }

    /// Its desktop's hooks, none while they are being set.
    #[must_use]
    pub fn hooks(&self) -> &[DesktopHook] {
        match &self.desktop {
            Desktop::Hooking => &[],
            Desktop::Registering(hooks) | Desktop::Registered(hooks) => hooks,
        }
    }

    /// Whether its hook thread still judges by older refusals than the newest.
    fn hook_is_behind(&self) -> bool {
        self.hook_uses != self.rules.windows.generation
    }

    /// What its hooks refuse, by its newest rules: what its hook thread holds of a
    /// quiet one.
    #[must_use]
    pub fn hook_refusals(&self) -> HookRefusals {
        HookRefusals::of(&self.rules)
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
            // Its requests keep no record beyond the crew's, so its answer
            // is the reader's alone.
            Input::Panicked(worker) => {
                self.reader.retire(worker, Retired::Panicked);
            }
            Input::Registered(Ok(())) => self.registered(),
            Input::Registered(Err(
                CallError::Gone(_)
                | CallError::Failed(_)
                | CallError::Refused
                | CallError::Defect
                | CallError::Missed(_),
            )) => {
                return Err(StartFailed);
            }
            Input::Heard(heard) => self.heard(heard),
            // Every `WinEvent` handed on is told, its window's facts, run, hang
            // and ignored process Core's drain's to read.
            Input::WinEvent(tell) => self.tell(self.hook_uses, ListenerTell::WinEvent(tell)),
            Input::HooksSet(hooks) => self.hooked(hooks),
            Input::RefusalsTaken(generation) => self.refusals_taken(generation),
        }
        self.tell_rules_in_use();
        self.go_on();
        Ok(self.reader.finish())
    }

    /// Tells Core which rules it uses as that changes, behind each event the
    /// step told: the oldest is that of a check or of the hook thread's refusals. It is
    /// worked out only while one of them may have older rules than the newest.
    fn tell_rules_in_use(&mut self) {
        let newest = self.rules.windows.generation;
        if self.in_use == RulesInUse::only(newest) {
            return;
        }
        // A check has the rules of its event's time, never newer ones.
        let check = self.reader.crew.oldest_check();
        let oldest = check.map_or(self.hook_uses, |check| check.min(self.hook_uses));
        let used = RulesInUse::new(newest, oldest);
        let used = used.unwrap_or(RulesInUse::only(newest));
        if self.in_use != used {
            self.in_use = used;
            self.reader.send(FromListener::RulesInUse(used));
        }
    }

    /// Tells Core of an event judged by the rules of the generation `rules`.
    fn tell(&mut self, rules: RulesGeneration, tell: ListenerTell) {
        self.reader.send(event_told(rules, tell));
    }

    /// Its state.
    #[must_use]
    pub fn dump(&self) -> Dump {
        self.reader.dump()
    }

    /// The number of the next worker it starts.
    #[must_use]
    pub const fn next_worker(&self) -> u64 {
        self.reader.crew.next_worker()
    }

    /// The workers it abandoned, whose calls had not returned: each is
    /// still to be sent its end.
    pub fn abandoned_workers(&self) -> impl Iterator<Item = WorkerId> {
        self.reader.crew.abandoned_workers()
    }

    fn message(&mut self, message: ToListener) {
        match message {
            ToListener::Ask(asked) => {
                let head = asked.head();
                let number = head.number;
                self.reader.held(&asked.held);
                match asked.ask {
                    ListenerAsk::Steps(batch) => {
                        let run = Run::reading_owners(
                            head,
                            batch.into_batch(),
                            Arc::clone(&self.rules.windows),
                        );
                        self.start(run);
                    }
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
                    self.reader.cancel(number, reason);
                }
                self.reader.held(&cancel.held);
            }
            ToListener::HeldView(held) => self.reader.held(&held),
            ToListener::Recording(message) => {
                self.reader.effect(Effect::Recording(message));
            }
            // At once: what Core asks after them is read by them. The hook thread
            // takes its refusals between two events.
            ToListener::Rules(rules) => {
                self.rules = Arc::new(rules);
                let changes = ListenerAsks::ChangeRefusals(self.hook_refusals());
                self.reader.effect(Effect::Own(changes));
            }
            // Only the run that exited: a later run of its id stays.
            ToListener::Exited(run) => {
                let held = self.apps.get(&run.pid).map(|app| app.key);
                if held == Some(ProcessKey::Run(run)) {
                    self.forget(run.pid);
                }
            }
        }
    }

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

    /// Answers each `Barrier`, while no work is left: no event held, no
    /// worker's job but a release, the desktop registered, and its hooks judging by
    /// the newest rules.
    fn go_on(&mut self) {
        let works = !matches!(self.desktop, Desktop::Registered(_))
            || self.hook_is_behind()
            || self.reader.crew.unfinished();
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
            // A plain read names no application's object.
            None if run.names_plain() => self.reader.crew.give(self.plain, Job::Steps(run)),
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

    /// The desktop's hooks are set: `hooks`. The registration follows.
    fn hooked(&mut self, hooks: Vec<DesktopHook>) {
        match &self.desktop {
            Desktop::Hooking => {
                self.desktop = Desktop::Registering(hooks);
                let registers = ListenerAsks::RegisterDesktop;
                self.reader.effect(Effect::Own(registers));
            }
            Desktop::Registering(_) | Desktop::Registered(_) => {
                let twice = "the desktop's hooks set a second time";
                self.reader.effect(Effect::Defect(None, twice));
            }
        }
    }

    /// The hook thread took the refusals of `generation`: every `WinEvent` after this
    /// was judged by them. It takes each it was sent once, in order.
    fn refusals_taken(&mut self, generation: RulesGeneration) {
        if generation > self.hook_uses && generation <= self.rules.windows.generation {
            self.hook_uses = generation;
        } else {
            let unsent = "the hook thread took refusals it was not sent";
            self.reader.effect(Effect::Defect(None, unsent));
        }
    }

    /// The desktop registration is made: the `Barrier`s may be answered
    /// once no other work is left.
    fn registered(&mut self) {
        match &mut self.desktop {
            Desktop::Registering(hooks) => {
                self.desktop = Desktop::Registered(std::mem::take(hooks));
            }
            Desktop::Hooking => {
                let unasked = "a desktop registration nothing asked for";
                self.reader.effect(Effect::Defect(None, unasked));
            }
            Desktop::Registered(_) => {
                let twice = "a second desktop registration";
                self.reader.effect(Effect::Defect(None, twice));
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
            Completed::Ran(run, rules) => {
                if let Some(run) = self
                    .reader
                    .goes_on(slot, *run, rules, Spent::Worker(worked))
                {
                    self.advance(slot, run, worked);
                }
            }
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

    /// The program a UI Automation event is told of, `None` when Core is
    /// not told of it: never one of an ignored process.
    /// Its process is known first, by
    /// the run read as it arrived; one that had ended by then is named by
    /// the record of its id.
    fn awaits(&mut self, about: &About) -> Option<ProcessKey> {
        if self.ignored.contains(&about.process) {
            return None;
        }
        match &about.program {
            Some(program) => self.learn(program),
            None => self.apps.get(&about.process).map(|app| app.key),
        }
    }

    /// Knows the programs that windows about to be sent name, as it knows
    /// an event's, whatever their kinds: a console window's owner is its
    /// client, which may never be an event's process.
    fn know_programs(&mut self, programs: Programs) {
        let new: Vec<_> = programs
            .into_iter()
            .filter(|program| !self.ignored.contains(&program.key.pid()))
            .collect();
        for program in new {
            self.learn(&program);
        }
    }

    /// Takes a read of a process, made before what this root has taken
    /// since: the key that names what was read, `None` for a run older
    /// than the one recorded, which has exited. The record of its id changes
    /// only to a run created later, or from an unopenable run to an opened
    /// one, and Core is told of the change, with the program's name, before
    /// what names it. No exit is
    /// told from a read: Core's shell's wait on the replaced run tells it.
    fn learn(&mut self, program: &Program) -> Option<ProcessKey> {
        let read = program.key;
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

    /// Has a UI Automation event checked, unless its process is ignored or
    /// its window hung, which is told in its place, or its registration is not
    /// made yet.
    fn heard(&mut self, heard: Heard<E>) {
        let Heard {
            about,
            object: Object {
                element,
                runtime_id,
            },
        } = heard;
        match self.desktop {
            // NVDA hears none until all its handlers are added
            // (`MTAThreadInitEvent`, `UIAHandler/__init__.py` 877 to 881 for the
            // focus). As one is added UI Automation tells what a program last
            // gave the focus, though another window is in front since: the
            // taskbar's Start button after its menu closed. The focus of now is
            // read by Core once the registration is made.
            Desktop::Hooking | Desktop::Registering(_) => {
                return self.release(about.process, element);
            }
            Desktop::Registered(_) => {}
        }
        let awaited = self.awaits(&about);
        let hang = awaited.and_then(|key| about.hang(key));
        match (hang, awaited) {
            (None, Some(_)) => self.check(about, element, runtime_id),
            (hang, _) => {
                if let Some(hang) = hang {
                    self.tell_hung(hang);
                }
                self.release(about.process, element);
            }
        }
    }

    /// Has the calls made that NVDA's handler for an event makes.
    fn check(&mut self, about: About, element: UnopenedElement<E>, runtime_id: ElementKey) {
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
            rules: Arc::clone(&self.rules),
            probes: workers.probes.clone(),
            about,
            element,
            runtime_id,
        };
        crew.check(workers.check, check);
    }

    /// Tells Core an event whose calls are made, by the worker job `worked`.
    fn checked(&mut self, slot: Slot, checked: CheckedEvent<E>, worked: Worked, now: Time) {
        match checked {
            CheckedEvent::Refused { element, .. } => {
                self.reader.crew.release(slot, vec![element]);
            }
            CheckedEvent::InNoWindow(event) => self.in_no_window(slot, event, worked, now),
            CheckedEvent::Found(event) => self.found(slot, event, worked, now),
        }
    }

    /// Tells Core an event whose element is in no window that its check found, and
    /// releases the element, which Core could ask nothing of. A focus is not told: NVDA's
    /// focus handler takes none outside a window it found (`UIAHandler/__init__.py` 874 to
    /// 958), nor does Core.
    fn in_no_window(&mut self, slot: Slot, event: UnplacedEvent<E>, worked: Worked, now: Time) {
        let UnplacedEvent {
            rules,
            about,
            runtime_id,
            element,
            why,
        } = event;
        let Some((process, _)) = self.judged_for(slot, &about, None, now) else {
            return self.reader.crew.release(slot, vec![element]);
        };
        let stamp = about.stamp();
        match about.said {
            Said::Focus => {
                let unplaced = "a focus in no window found is not told";
                self.reader.effect(Effect::Log(Some(stamp.trace), unplaced));
                self.reader.crew.release(slot, vec![element]);
            }
            Said::Uia(event) => {
                self.reader.crew.release(slot, vec![element]);
                let tell = ReaderUiaTell {
                    event,
                    element: ReaderTold::Followed { runtime_id },
                    cached: about.cached,
                    window: why.told(),
                    process,
                    stamp,
                };
                let checked = ReaderChecked {
                    probe: None,
                    keyboard_focus: None,
                    kept: ReaderKept::from_iter([]),
                    worked,
                };
                self.tell(rules, ListenerTell::Uia { tell, checked });
            }
            Said::Terminal => self.terminal_heard(slot, stamp, element),
        }
    }

    /// Tells Core an event whose element its check found in a window, and keeps the
    /// element for Core to name.
    fn found(&mut self, slot: Slot, event: FoundEvent<E>, worked: Worked, now: Time) {
        let FoundEvent {
            rules,
            about,
            runtime_id,
            element,
            probe,
            keyboard_focus,
            kept,
        } = event;
        // Judged before its element is kept, so that no element is kept for
        // a message not sent.
        let judged = Some((element.window(), probe));
        let Some((process, reading)) = self.judged_for(slot, &about, judged, now) else {
            return (self.reader.crew).release(slot, vec![element.into_element()]);
        };
        // One released since is no one's last focus.
        let kept = kept.into_iter();
        let kept = kept.filter_map(|(id, focus)| Some((self.reader.ids.reference(id)?, focus)));
        let checked = ReaderChecked {
            probe,
            keyboard_focus,
            kept: kept.collect(),
            worked,
        };
        let (lent, window, programs) = element.into_kept();
        self.know_programs(programs);
        let stamp = about.stamp();
        let About { said, cached, .. } = about;
        match said {
            Said::Focus => {
                // The last queued focus, the one element a repeat test is of, is
                // always of a focus event, and never of one whose element answered
                // that it has no keyboard focus, which Core takes no focus on
                // (`NVDAObjects/UIA/__init__.py` 1632 to 1636). NVDA reads that one alone (`UIAHandler/__init__.py` 902 to
                // 922), just before the sender: another read between the two lets
                // the focus come back, and a repeat is then said twice.
                let asked = keyboard_focus != Some(Ok(false));
                let asked_as = asked.then(|| runtime_id.clone());
                let kept = self.reader.ids.keep(reading, lent, asked_as);
                self.reader.send_kept(kept, |token| {
                    let tell = ReaderUiaFocusTell {
                        token,
                        runtime_id,
                        cached,
                        window,
                        checked,
                        process,
                        stamp,
                    };
                    event_told(rules, ListenerTell::UiaFocus(tell))
                });
            }
            Said::Uia(event) => {
                // A progress bar's change is spoken from what came with it.
                let spoken_as_it_is = event.kind() == EventKind::UiaProgress;
                let tell = |element| {
                    let tell = ReaderUiaTell {
                        event,
                        element,
                        cached,
                        window: Ok(Some(window)),
                        process,
                        stamp,
                    };
                    event_told(rules, ListenerTell::Uia { tell, checked })
                };
                if spoken_as_it_is {
                    (self.reader.crew).release(slot, vec![lent.into_element()]);
                    self.reader.send(tell(ReaderTold::Followed { runtime_id }));
                } else {
                    let kept = self.reader.ids.keep(reading, lent, None);
                    self.reader.send_kept(kept, |token| {
                        tell(ReaderTold::Element { token, runtime_id })
                    });
                }
            }
            Said::Terminal => self.terminal_heard(slot, stamp, lent.into_element()),
        }
    }

    /// The program that Core is told the checked event `about` of, and the worker that
    /// keeps its elements, `None` for one not to be told: its process, or that of its
    /// window's top-level window, is ignored, or the process has exited since, and so has
    /// other workers than `slot`, or none, as has one whose record changed to a later run.
    /// `found` is the window its element was found in, with the probe made of it, which
    /// is kept for the checks after.
    fn judged_for(
        &mut self,
        slot: Slot,
        about: &About,
        found: Option<(&WindowFacts, Option<Probe>)>,
        now: Time,
    ) -> Option<(ProcessKey, Slot)> {
        let root_ignored = found.is_some_and(|(window, _)| self.root_ignored(window));
        if root_ignored || self.ignored.contains(&about.process) {
            return None;
        }
        let app = self.apps.get_mut(&about.process)?;
        let workers = app.workers.as_mut()?;
        if workers.check != slot {
            return None;
        }
        workers
            .probes
            .retain(|_, old| probe_stands(old.began_us, now.0));
        let probed = found.and_then(|(_, probe)| probe);
        workers
            .probes
            .extend(probed.map(|probe| (probe.window, probe)));
        Some((app.key, workers.reading))
    }

    /// Logs that a check was of a terminal's change, and releases its element.
    fn terminal_heard(&mut self, slot: Slot, stamp: EventStamp, element: UnopenedElement<E>) {
        let terminal = "the listener heard a terminal's change, which only a follow hears";
        self.reader
            .effect(Effect::Defect(Some(stamp.trace), terminal));
        self.reader.crew.release(slot, vec![element]);
    }

    /// Tells Core that a UI Automation event's window is hung, unless its
    /// window's top-level window is an ignored process's.
    fn tell_hung(&mut self, hung: HungTell) {
        if !self.root_ignored(&hung.window) {
            self.tell(self.rules.windows.generation, ListenerTell::Hung(hung));
        }
    }

    /// Whether the top-level window of the window `facts` are of is an ignored
    /// process's.
    fn root_ignored(&self, facts: &WindowFacts) -> bool {
        match facts.root.process {
            ServingProcess::Process(root) => self.ignored.contains(&root),
            ServingProcess::UnreadConsole => false,
        }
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

/// What tells Core the event `tell`, judged by the rules of `rules`.
fn event_told(rules: RulesGeneration, tell: ListenerTell) -> FromListener {
    FromListener::Event {
        rules,
        tell: Box::new(tell),
    }
}
