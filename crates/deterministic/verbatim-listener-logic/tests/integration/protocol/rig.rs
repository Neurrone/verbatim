//! The listener under test: its steps, its jobs' answers, and the check at its
//! end that no effect was left untaken.

use std::collections::{BTreeSet, VecDeque};
use std::num::NonZeroU64;
use std::sync::Arc;

use verbatim_listener_logic::{Input, Listener, StartFailed};
use verbatim_model::objects::{ElementKey, MsaaIds, Probe};
use verbatim_model::{Pid, WindowHandle};
use verbatim_protocol::peer::batch::{Batch, ListenerBatch, Op};
use verbatim_protocol::peer::fixtures::rules;
use verbatim_protocol::peer::fixtures::{request, text};
use verbatim_protocol::peer::{
    Addressed, AppName, Ask, Cached, Cancel, CancelReason, DesktopEvent, EventKind, EventThread,
    FromListener, Handled, HeldView, HungTell, Id, ListenerAsk, ListenerTell, Position, ProcessKey,
    ProcessRun, Program, Time, ToListener, WinEvent, WinEventTell, WorkerId,
};
use verbatim_reader_process::job::{Job, Outcome as Ran};
use verbatim_reader_process::rig::{Desk, Element, MayBlock, Taken, stepping, unopened};
use verbatim_reader_process::role::ListenerAsks;
use verbatim_reading::event::{About, CheckedEvent, DesktopSaid, EventCheck, Heard, Object};
use verbatim_reading::platform::Call;
use verbatim_reading::run::Run;
use verbatim_rule_types::ListenerRules;

use crate::protocol::{
    Did, HOST, NOTEPAD, PLAIN, PROCESS, event, in_front, job_worked, root, runtime_id,
};

/// The listener with the test's side of its process: its workers' jobs and
/// its asks of the registration thread, held for the test to answer, and its
/// effects, for the test to assert. A test's end fails on an effect never
/// taken (the rig's `Desk`), and on a job or an ask never answered: a
/// worker the test leaves in a call that never returns is taken by
/// [`Listening::hang`], which says so.
pub(super) struct Listening {
    listener: Listener<Element>,
    desk: Desk<FromListener>,
    /// The asks of the registration thread not yet answered, in order.
    asks: VecDeque<ListenerAsks>,
    /// The workers whose job the test took and has not answered.
    owed: Vec<WorkerId>,
    held: HeldView,
    pub(super) now: u64,
    /// The process the events come from, as the callback reads it.
    pub(super) process: (Pid, Option<Program>),
}

impl Drop for Listening {
    /// The test's end: every job and every ask was answered.
    #[expect(
        clippy::disallowed_methods,
        reason = "a test that already failed is not failed again: a second panic would abort every test"
    )]
    fn drop(&mut self) {
        if std::thread::panicking() {
            return;
        }
        let (waiting, owed) = (self.desk.waiting(), &self.owed);
        assert!(
            waiting == 0 && owed.is_empty(),
            "jobs never answered: {waiting} never taken, and those of {owed:?}"
        );
        assert!(self.asks.is_empty(), "asks never answered: {:?}", self.asks);
    }
}

/// Notepad's process, run `created`, as a callback reads it.
pub(super) fn running(created: u64) -> Program {
    Program {
        key: ProcessKey::Run(ProcessRun {
            pid: PROCESS,
            created,
        }),
        name: AppName::of("notepad"),
    }
}

/// The console host's process.
pub(super) fn conhost() -> (Pid, Option<Program>) {
    let program = Program {
        key: HOST,
        name: AppName::of("conhost"),
    };
    (Pid::of::<9000>(), Some(program))
}

impl Listening {
    /// One just started, which ignores `ignored` and tells the kinds the
    /// tests send: it asks for its hooks.
    pub(super) fn new(ignored: &[Pid]) -> Self {
        let ignored: BTreeSet<Pid> = ignored.iter().copied().collect();
        let (listener, started) = stepping(|| Listener::new(ignored, rules()));
        let mut listening = Self {
            listener,
            desk: Desk::default(),
            asks: VecDeque::new(),
            owed: Vec::new(),
            held: HeldView {
                handled: Handled::NoneYet,
                ids: BTreeSet::new(),
            },
            now: 0,
            process: (PROCESS, Some(running(1))),
        };
        listening.desk.take(started);
        assert_eq!(listening.did(), [Did::SetsHooks, Did::Started(PLAIN)]);
        listening
    }

    /// One whose hooks are set and whose registration is made.
    pub(super) fn started(ignored: &[Pid]) -> Self {
        let mut listening = Self::new(ignored);
        listening.hooks_set();
        listening.registered(Ok(()));
        assert_eq!(listening.did(), []);
        listening
    }

    #[track_caller]
    fn step(&mut self, input: Input<Element>) -> Result<(), StartFailed> {
        let effects = stepping(|| self.listener.step(input, Time(self.now)))?;
        self.desk.take(effects);
        Ok(())
    }

    #[track_caller]
    pub(super) fn input(&mut self, input: Input<Element>) {
        self.step(input).expect("its registration was made");
    }

    /// Every effect since this was last asked, for the test to assert. The
    /// asks of the registration thread among them wait for the test's
    /// answer.
    #[must_use = "a test asserts every effect"]
    pub(super) fn did(&mut self) -> Vec<Did> {
        let did = self.desk.did();
        for effect in &did {
            match effect {
                Did::RegistersDesktop | Did::SetsHooks | Did::ChangesRefusals(_) => {
                    self.asks.push_back(self.desk.asked());
                }
                // An outpost's asks, which the listener never makes, are
                // effects like any other: they fail the test's assertion.
                Did::Registers(_)
                | Did::Unregisters(_)
                | Did::Sent(_)
                | Did::Started(_)
                | Did::Gave(..)
                | Did::Ended(_)
                | Did::Abandoned(_)
                | Did::ReleasesOnRegistration(_)
                | Did::Recording(_)
                | Did::Logged(_)
                | Did::Defect(_)
                | Did::JobPanicked => {}
            }
        }
        did
    }

    /// The hook thread's word that the hooks are set: the registration is asked.
    #[track_caller]
    pub(super) fn hooks_set(&mut self) {
        match self.asks.pop_front() {
            Some(ListenerAsks::SetHooks(_)) => {}
            asked => panic!("no hooks were asked: {asked:?}"),
        }
        self.input(Input::HooksSet(Vec::new()));
        assert_eq!(self.did(), [Did::RegistersDesktop]);
    }

    /// The hook thread's word that it judges by the first refusals it was sent and has
    /// not taken.
    #[track_caller]
    pub(super) fn refusals_taken(&mut self) {
        match self.asks.pop_front() {
            Some(ListenerAsks::ChangeRefusals(refusals)) => {
                self.input(Input::RefusalsTaken(refusals.generation()));
            }
            asked => panic!("no refusals were sent: {asked:?}"),
        }
    }

    /// The registration thread's answer to the desktop's registration.
    #[track_caller]
    pub(super) fn registered(&mut self, made: Call<()>) {
        match self.asks.pop_front() {
            Some(ListenerAsks::RegisterDesktop) => {}
            asked => panic!("no registration was asked: {asked:?}"),
        }
        self.input(Input::Registered(made));
    }

    fn ask(&mut self, number: u64, ask: ListenerAsk) {
        let ask = ToListener::Ask(Ask::new(
            verbatim_protocol::peer::fixtures::head(number),
            self.held.clone(),
            ask,
        ));
        self.input(Input::Core(ask));
    }

    pub(super) fn ping(&mut self, number: u64) {
        self.ask(number, ListenerAsk::Ping);
    }

    pub(super) fn barrier(&mut self, number: u64) {
        self.ask(number, ListenerAsk::Barrier);
    }

    pub(super) fn steps(&mut self, number: u64, steps: Vec<Op>) {
        let batch = Batch::new(steps, Vec::new()).expect("a batch");
        let batch = ListenerBatch::from(Addressed::fixture(batch));
        self.ask(number, ListenerAsk::Steps(batch));
    }

    pub(super) fn cancel(&mut self, number: u64, reason: CancelReason) {
        let cancel = ToListener::Cancel(Cancel {
            cancelled: vec![(request(number), reason)],
            held: self.held.clone(),
        });
        self.input(Input::Core(cancel));
    }

    /// Core has stepped this many messages, and holds these ids.
    pub(super) fn hold(&mut self, stepped: u64, ids: &[Id]) {
        let stepped = NonZeroU64::new(stepped).map(Position);
        self.held = HeldView {
            handled: stepped.map_or(Handled::NoneYet, Handled::Through),
            ids: ids.iter().copied().collect(),
        };
        self.input(Input::Core(ToListener::HeldView(self.held.clone())));
    }

    /// What an event of `kind` says, from the test's process, heard now.
    pub(super) fn about(&self, kind: EventKind) -> About<DesktopSaid> {
        let said = if kind == EventKind::UiaFocus {
            DesktopSaid::Focus
        } else {
            DesktopSaid::Uia(DesktopEvent::example(kind).expect("a UI Automation event's kind"))
        };
        About {
            trace: verbatim_protocol::peer::fixtures::TRACE,
            said,
            process: self.process.0,
            program: self.process.1.clone(),
            at: Time(self.now),
            hung: None,
            cached: Cached::default(),
        }
    }

    /// A UI Automation event of `kind` on the element `element`, with the
    /// tests' runtime id; what it says is given back.
    pub(super) fn uia(&mut self, kind: EventKind, element: &'static str) -> About<DesktopSaid> {
        self.uia_with(self.about(kind), element, runtime_id())
    }

    /// A UI Automation event that says `about`, on `element`, whose runtime
    /// id is `runtime_id`.
    pub(super) fn uia_with(
        &mut self,
        about: About<DesktopSaid>,
        element: &'static str,
        runtime_id: ElementKey,
    ) -> About<DesktopSaid> {
        let heard = Heard {
            about: about.clone(),
            object: Object {
                element: unopened(element),
                runtime_id,
            },
        };
        self.input(Input::Heard(heard));
        about
    }

    /// The hook's `WinEvent` `event` of `object` of `window`, heard now on
    /// thread 41; the tell the hook builds is given back.
    pub(super) fn win_event(
        &mut self,
        event: WinEvent,
        (window, object): (WindowHandle, i32),
    ) -> WinEventTell {
        let tell = WinEventTell {
            event,
            ids: MsaaIds {
                window,
                object,
                child: 0,
            },
            thread: EventThread::of(41),
            stamp: verbatim_protocol::peer::fixtures::stamp_at(Time(self.now)),
        };
        self.input(Input::WinEvent(tell));
        tell
    }

    /// A UI Automation event of the test's process whose window was hung:
    /// it is dropped, its element released, and the hang told of the
    /// program `told` if any, after `process` if the listener learns it.
    #[track_caller]
    pub(super) fn hung(&mut self, told: Option<ProcessKey>, process: Option<ProcessKey>) {
        let about = About {
            hung: Some(in_front(NOTEPAD)),
            ..self.about(EventKind::UiaFocus)
        };
        self.uia_with(about, "focus", runtime_id());
        let mut did = vec![Did::ReleasesOnRegistration(1)];
        did.extend(process.map(crate::protocol::process));
        did.extend(told.map(|process| {
            event(ListenerTell::Hung(HungTell {
                window: in_front(NOTEPAD),
                process,
                stamp: verbatim_protocol::peer::fixtures::stamp_at(Time(self.now)),
            }))
        }));
        assert_eq!(self.did(), did);
    }

    /// The job given first, taken by the test as its worker takes it.
    #[track_caller]
    fn job(&mut self) -> Taken<FromListener> {
        let taken = self.desk.job();
        self.owed.push(taken.worker);
        taken
    }

    /// Worker `worker` posts what its job gave.
    #[track_caller]
    fn complete(&mut self, worker: u64, outcome: Ran<Element, FromListener>) {
        let worker = WorkerId::mint(worker);
        let place = self.owed.iter().position(|owed| *owed == worker);
        let place = place.unwrap_or_else(|| panic!("{worker:?} has no job taken"));
        self.owed.remove(place);
        self.input(Input::Completed(worker, outcome, job_worked()));
    }

    /// Takes the job given first: the calls of the event `about` on the
    /// element `element` with the tests' runtime id, on worker `worker`,
    /// with `probes` and lent the elements `lent`. Its worker opens the
    /// element and lets it go.
    #[track_caller]
    pub(super) fn check(
        &mut self,
        worker: u64,
        (about, element): (&About<DesktopSaid>, &'static str),
        probes: &[Probe],
        lent: &[Id],
    ) {
        self.check_of(worker, (about, element, runtime_id()), probes, lent);
    }

    /// The same, for an element whose runtime id is `runtime_id`.
    #[track_caller]
    pub(super) fn check_of(
        &mut self,
        worker: u64,
        (about, element, runtime_id): (&About<DesktopSaid>, &'static str, ElementKey),
        probes: &[Probe],
        lent: &[Id],
    ) {
        let taken = self.job();
        assert_eq!(taken.worker, WorkerId::mint(worker));
        assert_eq!(taken.lent, lent);
        let Job::Own(check) = taken.job else {
            panic!("not a check: {:?}", taken.job);
        };
        let expected = EventCheck {
            rules: Arc::new(rules()),
            about: about.clone(),
            element: unopened(element),
            runtime_id,
            probes: probes.iter().map(|probe| (probe.window, *probe)).collect(),
        };
        assert_eq!(text(&check), text(&expected));
        drop(expected.element.open(&MayBlock));
        drop(check.element.open(&MayBlock));
    }

    /// Takes the job given first, an event's check on worker `worker`, which
    /// the test answers: the rules it judges by.
    #[track_caller]
    pub(super) fn check_rules(&mut self, worker: u64) -> Arc<ListenerRules> {
        let taken = self.job();
        assert_eq!(taken.worker, WorkerId::mint(worker));
        let Job::Own(check) = taken.job else {
            panic!("not a check: {:?}", taken.job);
        };
        drop(check.element.open(&MayBlock));
        check.rules
    }

    /// Worker `worker`'s check found `found`.
    pub(super) fn checked(&mut self, worker: u64, found: impl Into<CheckedEvent<Element>>) {
        self.complete(worker, Ran::Own(Box::new(found.into())));
    }

    /// Takes the job given first: the steps of request `number`, on worker
    /// `worker`, lent the elements `lent`; the test answers its run.
    #[track_caller]
    pub(super) fn steps_job(&mut self, worker: u64, number: u64, lent: &[Id]) -> Run {
        let taken = self.job();
        assert_eq!(taken.worker, WorkerId::mint(worker));
        assert_eq!(taken.lent, lent);
        let Job::Steps(run) = taken.job else {
            panic!("not steps: {:?}", taken.job);
        };
        assert_eq!(run.number, request(number));
        run
    }

    /// Worker `worker` ran `run`'s steps.
    pub(super) fn ran(&mut self, worker: u64, run: Run) {
        self.complete(worker, Ran::Ran(run.returned()));
    }

    /// Worker `worker` runs the release given first, of `ids` objects it
    /// keeps and `elements` elements, and is done.
    #[track_caller]
    pub(super) fn release(&mut self, worker: u64, (ids, elements): (usize, usize)) {
        let taken = self.job();
        assert_eq!(taken.worker, WorkerId::mint(worker));
        let Job::Release(released, unkept) = taken.job else {
            panic!("not a release: {:?}", taken.job);
        };
        assert_eq!((released.len(), unkept.len()), (ids, elements));
        for element in unkept {
            drop(element.open(&MayBlock));
        }
        self.complete(worker, Ran::Done);
    }

    /// The job of worker `worker`, already taken, panics.
    pub(super) fn panics(&mut self, worker: u64) {
        let worker = WorkerId::mint(worker);
        self.owed.retain(|owed| *owed != worker);
        self.input(Input::Panicked(worker));
    }

    /// Takes the job given first, of request `number` on worker `worker`,
    /// lent the root's first element, whose call never returns: the test
    /// answers it never.
    #[track_caller]
    pub(super) fn hang(&mut self, worker: u64, number: u64) {
        let run = self.steps_job(worker, number, &[root(0)]);
        drop(run);
        let worker = WorkerId::mint(worker);
        self.owed.retain(|owed| *owed != worker);
    }
}
