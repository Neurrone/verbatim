//! A reader started at a whole checkpoint, over logs the real recorder
//! writes from the reader's own named threads: which of its threads' turns
//! the replay runs, and the hand-offs of the others, delivered from their
//! recorded content.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::convert::Infallible;
use std::num::{NonZeroU32, NonZeroU64};
use std::rc::Rc;
use std::sync::mpsc;
use std::thread::JoinHandle;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::recorder::{Carrier, Parts as _, carrier};
use verbatim_windows_calls::api::route::Route;

use verbatim_listener_logic::root::ListenerRoot;
use verbatim_model::WindowHandle;
use verbatim_protocol::peer::batch::{Batch, BatchStep, Op, Read, ReadSet, Subject};
use verbatim_protocol::peer::fixtures::{TRACE, request, window};
use verbatim_protocol::peer::{
    Addressed, Ask, Cancel, CancelReason, CoreRef, FromListener, Handled, HeldView, Id, Keeper,
    ListenerAsk, ListenerTell, PlainWindow, Time, ToListener, ToUnstartedListener, Worked,
};
use verbatim_reader_rules::bench::Element;
use verbatim_reader_rules::crew::WorkerId;
use verbatim_reader_rules::event::Listened;
use verbatim_reader_rules::job::ToWorker;
use verbatim_reader_rules::platform::ReplayMayBlock;
use verbatim_reader_rules::reader::Effect;
use verbatim_reader_rules::registration::Registrar;
use verbatim_reader_rules::role::ListenerAnswer;
use verbatim_reader_rules::saved::{RootPart, Saves, ShellFacts};
use verbatim_reader_rules::shell::{self, Item, Left, Root, ShellInput};
use verbatim_reader_rules::win_event::DesktopHook;
use verbatim_reader_rules::worker::{Job, Outcome, Worker};
use verbatim_recording::ids::{Dir, PipeId, PipePlace};
use verbatim_recording::line::{Checkpoint, Json, Kind, Part, PartName};
use verbatim_recording::load::Log;
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::{Checkpoints, Recorder, Stamped, Window};
use verbatim_recording::start::Start;
use verbatim_recording::threads::{EVENTS, MAIN, REGISTRATIONS, worker};
use verbatim_windows_calls::api::At;
use verbatim_windows_calls::api::{
    HookScope, MsaaCallback, Recorded, Replayed, WinEventApi, WinEventSink, WindowsApi as _,
};
use verbatim_windows_calls::object::ObjectId;

use super::super::Reader;
use super::{LISTENER, bench, heard_focus, world_of};
use crate::judge::Judge;
use crate::recording::{Process, Role};
use crate::starts::{ReaderStart, ThreadStart};
use crate::turns;
use crate::world::tests::Fake;
use crate::world::{Turns, World};

/// The time every step is given.
const NOW: Time = Time(1_000);

/// A focus `WinEvent`, as Windows calls a hook back.
const FOCUSED: MsaaCallback = MsaaCallback::WinEvent {
    event: 0x8005,
    window: 0x10,
    object: 0,
    child: 0,
    thread: 3,
    time: 99,
};

/// A focus event in [`Fake`]'s window in front, which a hook's callback keeps.
const FRONT_FOCUSED: MsaaCallback = MsaaCallback::WinEvent {
    event: 0x8005,
    window: 10,
    object: 0,
    child: 0,
    thread: 3,
    time: 99,
};

/// What a thread of [`Threads`] runs.
type Run = Box<dyn FnOnce() + Send>;

/// A reader's named threads, each of which runs what it is given and waits
/// for more, so that a test writes their lines in one order.
struct Threads {
    recorder: &'static Recorder,
    named: BTreeMap<String, (mpsc::Sender<Run>, JoinHandle<()>)>,
    /// The root part written last, which a part names.
    root: Option<NonZeroU64>,
}

impl Threads {
    fn new(recorder: &'static Recorder) -> Self {
        Self {
            recorder,
            named: BTreeMap::new(),
            root: None,
        }
    }

    /// Runs `run` on the thread `name`, started if it is not, to its end.
    fn on<T: Send + 'static>(
        &mut self,
        name: &str,
        run: impl FnOnce(&'static Recorder) -> T + Send + 'static,
    ) -> T {
        let (thread, _) = self.named.entry(name.to_owned()).or_insert_with(|| {
            let (to, runs) = mpsc::channel::<Run>();
            let thread = std::thread::Builder::new().name(name.to_owned());
            (
                to,
                thread
                    .spawn(move || runs.iter().for_each(|run| run()))
                    .unwrap(),
            )
        });
        let recorder = self.recorder;
        let (gave, given) = mpsc::channel();
        let run = Box::new(move || gave.send(run(recorder)).unwrap());
        thread.send(run).unwrap();
        given.recv().unwrap()
    }

    /// Hands `content` on `route` from the thread `name`.
    fn send(
        &mut self,
        name: &str,
        route: Route,
        content: serde_json::Value,
    ) -> Stamped<serde_json::Value> {
        self.on(name, move |recorder| recorder.send(route, content))
    }

    /// The thread `name` takes `sent`.
    fn take(&mut self, name: &str, sent: Stamped<serde_json::Value>) {
        self.on(name, move |recorder| drop(recorder.take(sent)));
    }

    /// The main thread writes its root part, once one is due, whose root's
    /// saved form is `root`, naming `workers` and the registrations.
    fn root_part(&mut self, root: String, workers: &[u64]) {
        let mut parts: Vec<PartName> = workers
            .iter()
            .map(|worker| PartName::Worker { worker: *worker })
            .collect();
        parts.push(PartName::Registrations);
        self.root = self.on(MAIN, move |recorder| {
            let root = serde_json::value::RawValue::from_string(root).unwrap();
            let shell = ShellFacts {
                received: NonZeroU32::MIN,
                sent: NonZeroU32::MIN,
            };
            let state = Json::of(&RootPart { root: &root, shell }).unwrap();
            loop {
                match Carrier::<carrier::Part>::of(recorder).due() {
                    Checkpoints::Counting(_) => recorder.clock(1),
                    Checkpoints::Due(due) => {
                        return due.write(state, parts);
                    }
                    Checkpoints::Never => panic!("no checkpoint will be due"),
                }
            }
        });
    }

    /// The thread `name` writes its part, `part`, whose saved form is
    /// `state`.
    fn part(&mut self, name: &str, part: PartName, state: String) {
        let root = self.root.expect("its root part is written");
        self.on(name, move |recorder| {
            let state = serde_json::value::RawValue::from_string(state).unwrap();
            let lines = Carrier::<carrier::Part>::of(recorder);
            lines.part(part, root, Json::of(&state).unwrap()).unwrap();
        });
    }
}

/// A recorder whose log keeps every line and on which a checkpoint falls due.
fn recorder() -> &'static Memory {
    let window = Window::Bytes(NonZeroU64::new(4096).unwrap());
    Box::leak(Box::new(Memory::windowed(LISTENER, window).unwrap()))
}

thread_local! {
    /// The sink of the hook this thread set.
    static SINK: RefCell<Option<WinEventSink>> = const { RefCell::new(None) };
    /// Whether Windows refuses this thread's hooks.
    pub(super) static REFUSES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Whether Windows runs this thread's hooks inside their registration.
    pub(super) static CALLS_BACK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A hook whose sink its thread keeps, for a test to call back.
impl WinEventApi for Fake {
    type Hook = u32;

    fn set_win_event_hook(
        &mut self,
        event: u32,
        _: HookScope,
        sink: WinEventSink,
    ) -> Result<Option<u32>, Infallible> {
        if REFUSES.get() {
            return Ok(None);
        }
        if CALLS_BACK.get() {
            sink.deliver(FRONT_FOCUSED);
        }
        SINK.with(|kept| kept.replace(Some(sink)));
        Ok(Some(event))
    }
}

/// The event thread sets its hook, for the focus event, whose recording id
/// it gives.
fn hooked(threads: &mut Threads) -> ObjectId {
    threads.on(EVENTS, |recorder| {
        let mut api = Recorded::new(Fake::default(), recorder);
        // What the live sink reads and hands on is the test's own to write.
        let sink = WinEventSink::new(std::sync::Arc::default(), |_, _| Ok(()));
        let hook = api
            .set_win_event_hook(0x8005, HookScope::AllProcesses, sink)
            .unwrap()
            .unwrap();
        let id = hook.id().unwrap();
        // Kept to the process's end, as the live thread keeps it.
        std::mem::forget(hook);
        id
    })
}

/// The event thread's hook is called back, which writes its `delivered`
/// line and begins its turn.
fn called_back(threads: &mut Threads) {
    threads.on(EVENTS, |_| called_back_here());
}

/// The hook the calling thread set is called back.
pub(super) fn called_back_here() {
    SINK.with(|sink| sink.borrow().as_ref().unwrap().deliver(FOCUSED));
}

/// `item` as its thread's `send` writes it.
fn content(item: &Item<Element, FromListener>) -> serde_json::Value {
    serde_json::to_value(item).unwrap()
}

/// What the message `message` of Core's has `root` do.
fn told(
    root: &mut ListenerRoot<Element>,
    message: &ToListener,
) -> Vec<Effect<Element, FromListener>> {
    let body = serde_json::to_vec(message).unwrap();
    root.message(&body, &mut At(NOW.0).turn()).unwrap()
}

/// Core's word that it holds nothing and stepped nothing.
fn nothing_held() -> HeldView {
    HeldView {
        handled: Handled::NoneYet,
        ids: BTreeSet::new(),
    }
}

/// Core's request `number` of a plain read.
fn plain_ask(number: u64) -> ToListener {
    let plain = Op::Read(BatchStep::boxed(Read {
        subject: Subject::<CoreRef<PlainWindow>>::plain(WindowHandle::of::<10>()).into(),
        set: ReadSet::new(),
    }));
    let batch = Batch::new(vec![plain], Vec::new()).unwrap();
    ToListener::Ask(Ask {
        trace: TRACE,
        number: request(number),
        deadline: None,
        held: nothing_held(),
        ask: ListenerAsk::Steps(Addressed::fixture(batch).into()),
    })
}

/// `root` gives a plain read, request `number`, to its plain worker, and
/// abandons that worker at the request's foreground stop: the worker, its
/// job as its root's `send` writes it, and what the worker hands its root
/// late, its next call refused.
fn abandoned(
    root: &mut ListenerRoot<Element>,
    number: u64,
) -> (WorkerId, serde_json::Value, Item<Element, FromListener>) {
    let asked = plain_ask(number);
    let given = told(root, &asked).into_iter().find_map(|effect| {
        if let Effect::Job(posted, job, names) = effect {
            Some((posted.worker(), job, names))
        } else {
            None
        }
    });
    let (worker, job, names) = given.expect("the plain worker is given the read");
    let lent: Vec<_> = names.iter().collect();
    let sent = serde_json::json!({ "Job": [job, lent] });
    let cancel = ToListener::Cancel(Cancel {
        cancelled: vec![(request(number), CancelReason::ForegroundStop)],
        held: nothing_held(),
    });
    let stopped = told(root, &cancel);
    assert!(
        stopped
            .iter()
            .any(|effect| matches!(effect, Effect::Abandon(of) if *of == worker)),
        "{stopped:?}"
    );
    let Job::Steps(run) = job else {
        panic!("a batch's job: {job:?}");
    };
    let figures = Worked::between(NOW, NOW, 0).unwrap();
    let late = Item::Completed(worker, Outcome::Abandoned(run.returned()), figures);
    (worker, sent, late)
}

/// The start at the log's one root part.
fn start_of(process: &Process) -> ReaderStart {
    let root = process.lines.iter().position(|line| {
        matches!(
            line.kind,
            Kind::Checkpoint(Checkpoint {
                part: Part::Root { .. },
                ..
            })
        )
    });
    ReaderStart::of(process, root.unwrap()).unwrap()
}

/// What a listener restored at `log`'s one root part did in every turn the
/// replay runs: how many items its root took from their recorded content,
/// its messages to Core, how many workers it still holds abandoned, and
/// what was found.
struct Replay {
    from_recorded: usize,
    written: Vec<serde_json::Value>,
    abandoned: u32,
    judge: Judge,
}

fn replayed(log: Log) -> Replay {
    let process = Rc::new(Process::of(log));
    let start = start_of(&process);
    let judge = Rc::new(RefCell::new(Judge::default()));
    let mut world = World::new(Rc::clone(&process), Rc::clone(&judge));
    world.start_threads(start.process, start.threads());
    let world = Rc::new(RefCell::new(world));
    let started = Start::Listener {
        windows_crash_dumps: false,
        ignored: Vec::new(),
    };
    let mut reader = Reader::restore(
        (&process, &started),
        TRACE.origin(),
        (&world, false),
        &start,
    )
    .unwrap();
    let mut written = Vec::new();
    for turn in turns(std::slice::from_ref(&process)) {
        if world.borrow().turn_before_start(turn.place) {
            continue;
        }
        let Role::Reader(ran) = process.threads[&turn.thread].role else {
            continue;
        };
        let kind = &process.lines[turn.place].kind;
        let made = reader.turn((ran, kind), (turn.thread, turn.place));
        written.extend(
            made.into_iter()
                .map(|(_, content, _)| serde_json::from_str(&content).unwrap()),
        );
    }
    world.borrow_mut().every_line_used();
    let Reader::Listener(reading, _) = &reader else {
        unreachable!("a listener");
    };
    let abandoned = reading.root.dump().vitals.abandoned;
    let judge = std::mem::take(&mut *judge.borrow_mut());
    Replay {
        from_recorded: reader.from_recorded(),
        written,
        abandoned,
        judge,
    }
}

/// A listener's log around one checkpoint: worker 0 hangs in its first job
/// from before the root part, worker 1 is given its first job before it and
/// takes it only after, both abandoned at their foreground stops, and the
/// focus hook is called back before the root part. The three hand on what
/// they made after the last part, and the root takes them. With the number
/// of the callback's `delivered` line, the last before worker 1's job.
fn around_a_checkpoint() -> (Log, NonZeroU64) {
    around_a_checkpoint_where(serde_json::json!([]))
}

/// The same, the plain worker keeping `held` as it wrote its part.
fn around_a_checkpoint_where(held: serde_json::Value) -> (Log, NonZeroU64) {
    let memory = recorder();
    let mut threads = Threads::new(memory.recorder);
    let hook = DesktopHook {
        event: 0x8005,
        hook: Some(hooked(&mut threads)),
    };
    let mut root = listening(vec![hook]);
    let registered = ShellInput::Answered(ListenerAnswer::Registered(Ok(())));
    drop(root.step(registered, &mut At(NOW.0).turn()).unwrap());

    let (hung, job, late) = abandoned(&mut root, 2);
    assert_eq!(hung, WorkerId::mint(0));
    let hung_late = late;
    let job = threads.send(MAIN, Route::RootToWorker(0), job);
    threads.take(&worker(0), job);
    called_back(&mut threads);
    let began = memory.log().unwrap().lines.last().unwrap().n;
    let (slow, job, late) = abandoned(&mut root, 3);
    assert_eq!(slow, WorkerId::mint(1));
    let slow_late = late;
    let slow_job = threads.send(MAIN, Route::RootToWorker(1), job);

    let saved = root.saved().unwrap().unwrap();
    threads.root_part(saved.as_str().to_owned(), &[2]);
    let empty = world_of(|_| {});
    let platform = bench(&empty.world).platform();
    let plain = Worker::new(WorkerId::mint(2), platform, ReplayMayBlock);
    let part = plain.checkpoint().unwrap();
    let mut part: serde_json::Value = serde_json::from_str(part.as_str()).unwrap();
    part["arena"]["held"] = held;
    threads.part(&worker(2), PartName::Worker { worker: 2 }, part.to_string());
    let registrar = Registrar::<Replayed<Turns>>::default();
    threads.part(
        REGISTRATIONS,
        PartName::Registrations,
        registrar.save().unwrap().as_str().to_owned(),
    );

    threads.take(&worker(1), slow_job);
    let event = threads.send(EVENTS, Route::CallbackToRoot, content(&heard_focus(1)));
    let slow_sent = threads.send(&worker(1), Route::WorkerToRoot, content(&slow_late));
    let hung_sent = threads.send(&worker(0), Route::WorkerToRoot, content(&hung_late));
    let mut written = 0;
    for (sent, item) in [
        (event, heard_focus(1)),
        (slow_sent, slow_late),
        (hung_sent, hung_late),
    ] {
        threads.take(MAIN, sent);
        let input = if let Item::Completed(worker, outcome, figures) = item {
            ShellInput::Completed(worker, Box::new(outcome), figures)
        } else if let Item::Delivered(heard) = item {
            ShellInput::Delivered(heard)
        } else {
            panic!("no such item is handed: {item:?}");
        };
        // What the root hands on, as its shell writes it.
        for effect in root.step(input, &mut At(NOW.0).turn()).unwrap() {
            if let Effect::Send(_) = effect {
                written += 1;
                let at = PipePlace {
                    pipe: PipeId {
                        child: LISTENER,
                        dir: Dir::ToCore,
                    },
                    place: NonZeroU32::new(written).unwrap(),
                };
                threads.on(MAIN, move |recorder| recorder.pipe_send(at));
            } else if let Effect::End(worker, outcome) = effect {
                let end = ToWorker::<Element, FromListener>::end(worker, outcome);
                drop(threads.send(
                    MAIN,
                    Route::RootToWorker(worker.get()),
                    serde_json::to_value(&end).unwrap(),
                ));
            }
        }
    }
    (memory.log().unwrap(), began)
}

/// Checks that `log`'s replay delivers its three hand-offs once each, from
/// their recorded content, and finds nothing.
fn delivered_once(log: Log) {
    let replayed = replayed(log);
    assert_eq!(replayed.judge.misses, Vec::<String>::new());
    assert_eq!(replayed.judge.departures, Vec::<String>::new());
    assert_eq!(replayed.from_recorded, 3);
    assert_eq!(replayed.abandoned, 0, "each late answer let its worker go");
    let [told] = replayed.written.as_slice() else {
        panic!("the event told once: {:?}", replayed.written);
    };
    let Item::Delivered(Listened::WinEvent(heard)) = heard_focus(1) else {
        unreachable!("an event");
    };
    let tell = serde_json::to_value(ListenerTell::WinEvent(heard)).unwrap();
    assert_eq!(told["Event"]["tell"], tell);
    assert_eq!(told["Event"]["rules"], 1);
}

/// What turns begun before a reader's start point hand its root after it is
/// delivered once, from its recorded content: a callback's event, a hung
/// worker's late answer, and that of an abandoned worker that took its job
/// only after the checkpoint, which is not re-run, since the restored root
/// gives it no job.
#[test]
fn hand_offs_of_turns_not_re_run_are_delivered_from_recorded_content() {
    let (log, _) = around_a_checkpoint();
    delivered_once(log);
}

/// An object a worker keeps that its root, quiet, does not is listed once, at the
/// first turn that leaves the root so, though the root is quiet after each of its
/// three.
#[test]
fn an_object_a_worker_keeps_and_its_root_does_not_is_a_miss() {
    let kept = Id::mint(Keeper::Worker(WorkerId::mint(2)), 0);
    let object = serde_json::json!({ "Object": { "Plain": window(10) } });
    let (log, _) = around_a_checkpoint_where(serde_json::json!([[kept, object]]));
    let process = Process::of(log.clone());
    let main = &process.threads[&process.named(MAIN).unwrap()];
    let took = |place: &&usize| matches!(process.lines[**place].kind, Kind::Take(_));
    let first = process.numbers[*main.lines.iter().find(took).unwrap()];
    let judge = replayed(log).judge;
    let leak = format!("at line {first}, worker 2 still keeps {kept:?}");
    assert!(
        matches!(judge.misses.as_slice(), [miss] if miss.contains(&leak)),
        "{leak}: {:?}",
        judge.misses
    );
}

/// A reader restored at a checkpoint holds the workers its root had
/// abandoned, which wrote no part, so that their end, sent after it, is no
/// defect of the shell's.
#[test]
fn a_restored_reader_holds_the_workers_its_root_abandoned() {
    let (log, _) = around_a_checkpoint();
    let process = Rc::new(Process::of(log));
    let start = start_of(&process);
    let judge = Rc::new(RefCell::new(Judge::default()));
    let world = Rc::new(RefCell::new(World::new(Rc::clone(&process), judge)));
    let started = Start::Listener {
        windows_crash_dumps: false,
        ignored: Vec::new(),
    };
    let how = (&world, false);
    let mut reader = Reader::restore((&process, &started), TRACE.origin(), how, &start).unwrap();
    let Reader::Listener(reading, _) = &mut reader else {
        unreachable!("a listener");
    };
    let start = reading.bench.before();
    let held = [0, 1, 2, 3].map(|worker| {
        let end = Effect::End(WorkerId::mint(worker), Outcome::Done);
        shell::make(&mut reading.bench, vec![end], &start, &mut Left::default()).is_ok()
    });
    assert_eq!(
        held,
        [true, true, true, false],
        "two abandoned, one with a part"
    );
}

/// A listener's root given its rules, whose hooks `hooks` are set, all it did
/// for them taken.
pub(super) fn listening(hooks: Vec<DesktopHook>) -> ListenerRoot<Element> {
    listening_by(verbatim_protocol::peer::fixtures::rules(), hooks)
}

/// The same, given `rules`.
fn listening_by(
    rules: verbatim_rule_types::ListenerRules,
    hooks: Vec<DesktopHook>,
) -> ListenerRoot<Element> {
    let mut root = ListenerRoot::<Element>::new(BTreeSet::new());
    let rules = ToUnstartedListener::Rules(rules);
    let rules = serde_json::to_vec(&rules).unwrap();
    drop(root.message(&rules, &mut At(NOW.0).turn()).unwrap());
    let set = ShellInput::Delivered(verbatim_reader_rules::event::Listened::HooksSet(hooks));
    drop(root.step(set, &mut At(NOW.0).turn()).unwrap());
    root
}

/// The effects by which a new root gives its plain worker a read, request
/// `number`: the worker, started, and its job.
pub(super) fn plain_read(number: u64) -> Vec<Effect<Element, FromListener>> {
    let mut root = listening(Vec::new());
    let asked = plain_ask(number);
    let mut effects = told(&mut root, &asked);
    effects.retain(|effect| matches!(effect, Effect::Job(..)));
    effects
}

/// The same when the ring has overwritten the hung worker's `take` and the
/// callback's `delivered` line, and all before them: their turns began
/// before the window.
#[test]
fn hand_offs_are_delivered_when_the_ring_lost_their_turns_first_lines() {
    let (mut log, began) = around_a_checkpoint();
    log.lines.retain(|line| line.n > began);
    delivered_once(log);
}

/// Four workers and the event thread around one root part: worker 5, named
/// in it; workers 1 and 4, let go before it, one of which takes its job only after
/// the parts; and worker 6, which its root starts after it.
#[test]
fn a_worker_starts_at_its_part_at_its_first_line_or_never() {
    let memory = recorder();
    let mut threads = Threads::new(memory.recorder);
    let job = || serde_json::json!({ "Job": [] });
    let hung = threads.send(MAIN, Route::RootToWorker(4), job());
    threads.take(&worker(4), hung);
    let took = memory.log().unwrap().lines.last().unwrap().n;
    let named = threads.send(MAIN, Route::RootToWorker(5), job());
    threads.take(&worker(5), named);
    let early = threads.send(MAIN, Route::RootToWorker(1), job());
    hooked(&mut threads);
    threads.root_part("{}".to_owned(), &[5]);
    let part = PartName::Worker { worker: 5 };
    threads.part(&worker(5), part, "{}".to_owned());
    let later = threads.send(MAIN, Route::RootToWorker(6), job());
    threads.take(&worker(6), later);
    threads.part(REGISTRATIONS, PartName::Registrations, "{}".to_owned());
    threads.take(&worker(1), early);
    drop(threads.send(&worker(4), Route::WorkerToRoot, job()));

    let mut log = memory.log().unwrap();
    log.lines.retain(|line| line.n > took);
    let process = Process::of(log);
    let start = start_of(&process);
    let judge = Rc::new(RefCell::new(Judge::default()));
    let mut world = World::new(Rc::new(process), judge);
    world.start_threads(start.process, start.threads());
    // Its root starts worker 6 next.
    world.start_workers(6);
    let process = world.process();
    let thread = |name: &str| process.named(name).unwrap();
    let of = |name: &str| world.start_of(thread(name));
    let place = |name| {
        process.lines.iter().position(|line| {
            matches!(&line.kind, Kind::Checkpoint(checkpoint) if checkpoint.part.name() == Some(name))
        })
    };
    let registrations = place(PartName::Registrations).unwrap();
    assert_eq!(
        of(&worker(5)),
        ThreadStart::At(place(PartName::Worker { worker: 5 }).unwrap())
    );
    let sixth = process.threads[&thread(&worker(6))].lines[0];
    assert!(sixth < registrations, "before the process's start point");
    assert_eq!(of(&worker(6)), ThreadStart::At(sixth));
    assert_eq!(of(&worker(1)), ThreadStart::Never);
    assert_eq!(of(&worker(4)), ThreadStart::Never);
    assert_eq!(of(EVENTS), ThreadStart::At(registrations));
}

/// A hand-off a re-run turn makes otherwise than it was recorded is held
/// against that turn's own `send`, never against one of a turn before the
/// start point, which no replayed thread is to make.
#[test]
fn a_differing_hand_off_is_not_matched_to_a_send_before_the_start_point() {
    let memory = recorder();
    let mut threads = Threads::new(memory.recorder);
    hooked(&mut threads);
    called_back(&mut threads);
    drop(threads.send(EVENTS, Route::CallbackToRoot, content(&heard_focus(1))));
    threads.root_part("{}".to_owned(), &[]);
    threads.part(REGISTRATIONS, PartName::Registrations, "{}".to_owned());
    called_back(&mut threads);
    drop(threads.send(EVENTS, Route::CallbackToRoot, content(&heard_focus(2))));

    let process = Process::of(memory.log().unwrap());
    let start = start_of(&process);
    let events = process.named(EVENTS).unwrap();
    let last = process.numbers[*process.threads[&events].lines.last().unwrap()];
    let mut lines = process.threads[&events].lines.iter().rev();
    let last_turn = *lines.find(|at| process.begins_turn_at(**at)).unwrap();
    let judge = Rc::new(RefCell::new(Judge::default()));
    let mut world = World::new(Rc::new(process), Rc::clone(&judge));
    world.start_threads(start.process, start.threads());
    let differing = content(&heard_focus(3)).to_string();
    world.enter(events, last_turn);
    assert_eq!(
        world.match_send(Route::CallbackToRoot, &differing),
        NonZeroU64::new(last)
    );
    assert_eq!(judge.borrow().departures.len(), 1);
    // The one sent before the start point is matched to none.
    let before = content(&heard_focus(1)).to_string();
    assert_eq!(world.match_send(Route::CallbackToRoot, &before), None);
}

/// A hand-off that a thread's recorded `send` holds, in a turn the replay
/// runs, and that the replayed thread does not make is listed, by that line,
/// though the root, whose log says it took it, is given what was recorded.
#[test]
fn a_hand_off_a_replayed_thread_does_not_make_is_listed() {
    let memory = recorder();
    let mut threads = Threads::new(memory.recorder);
    let hook = DesktopHook {
        event: 0x8005,
        hook: Some(hooked(&mut threads)),
    };
    let mut root = listening(vec![hook]);
    let registered = ShellInput::Answered(ListenerAnswer::Registered(Ok(())));
    drop(root.step(registered, &mut At(NOW.0).turn()).unwrap());
    let saved = root.saved().unwrap().unwrap();
    threads.root_part(saved.as_str().to_owned(), &[]);
    let registrar = Registrar::<Replayed<Turns>>::default();
    threads.part(
        REGISTRATIONS,
        PartName::Registrations,
        registrar.save().unwrap().as_str().to_owned(),
    );
    // The replayed callback drops the event, whose window is no more.
    called_back(&mut threads);
    threads.on(EVENTS, |recorder| {
        let mut api = Recorded::new(Fake::default(), recorder);
        let gone = WindowHandle::of::<0x10>();
        assert_eq!(api.class_name(&gone), Ok(Err(1400)));
        assert_eq!(api.is_window(&gone), Ok(false));
    });
    let unmade = threads.send(EVENTS, Route::CallbackToRoot, content(&heard_focus(2)));
    let line = memory.log().unwrap().lines.last().unwrap().n;
    threads.take(MAIN, unmade);
    let told = PipePlace {
        pipe: PipeId {
            child: LISTENER,
            dir: Dir::ToCore,
        },
        place: NonZeroU32::MIN,
    };
    threads.on(MAIN, move |recorder| recorder.pipe_send(told));

    let Replay { judge, written, .. } = replayed(memory.log().unwrap());
    assert_eq!(written.len(), 1, "the event told: {written:?}");
    assert_eq!(judge.departures, Vec::<String>::new());
    let unused = format!("a recorded line the replay never used: line {line},");
    let [listed] = judge.misses.as_slice() else {
        panic!("one miss: {:?}", judge.misses);
    };
    assert!(listed.contains(&unused), "{listed}");
}

/// A hand-off that the replayed thread made, and that its receiver was not given,
/// is listed, but not one that a callback made before it panicked live, since the
/// replay does not run it again.
#[test]
fn a_hand_off_lost_on_the_way_is_listed_but_not_a_panicked_callbacks() {
    use verbatim_recording::line::{Backtrace, PanicCatch};
    use verbatim_recording::recorder::Waits;
    for panicked in [false, true] {
        let memory = recorder();
        let mut threads = Threads::new(memory.recorder);
        threads.on(EVENTS, move |recorder| {
            let sink = WinEventSink::new(std::sync::Arc::default(), move |_, _| {
                drop(recorder.send(Route::CallbackToRoot, content(&heard_focus(1))));
                if panicked {
                    let what = ("a defect", "a.rs:1:1");
                    let backtrace = || Backtrace::NotCaptured;
                    recorder.panic(what, PanicCatch::Uncaught, backtrace, Waits::ForTheLock);
                }
                Ok(())
            });
            let mut api = Recorded::new(Fake::default(), recorder);
            let hook = api.set_win_event_hook(0x8005, HookScope::AllProcesses, sink);
            // Kept to the process's end, as the live thread keeps it.
            std::mem::forget(hook.unwrap().unwrap());
            called_back_here();
        });
        let process = Process::of(memory.log().unwrap());
        let events = process.named(EVENTS).unwrap();
        let is = |is: fn(&Kind) -> bool| process.lines.iter().position(|line| is(&line.kind));
        let delivered = is(|kind| matches!(kind, Kind::Delivered(_))).unwrap();
        let sent = is(|kind| matches!(kind, Kind::Send(_))).unwrap();
        let judge = Rc::new(RefCell::new(Judge::default()));
        let mut world = World::new(Rc::new(process), Rc::clone(&judge));
        world.start_thread(events, delivered);
        assert!(world.enter(events, delivered));
        let runs = world.number_of(delivered).is_some();
        assert_eq!(runs, !panicked);
        if runs {
            let made = content(&heard_focus(1)).to_string();
            assert!(world.match_send(Route::CallbackToRoot, &made).is_some());
        }
        world.not_given(sent);
        let misses = &judge.borrow().misses;
        assert_eq!(misses.len(), usize::from(!panicked), "{misses:?}");
    }
}

/// What a callback inside a job's call handed on is judged where the callback returned
/// and its job panicked after it, since the replay runs both again up to the panic.
#[test]
fn a_hand_off_of_a_callback_whose_job_panicked_after_it_is_listed() {
    use verbatim_recording::line::{Backtrace, PanicCatch};
    use verbatim_recording::recorder::Waits;
    let memory = recorder();
    Threads::new(memory.recorder).on(EVENTS, |recorder| {
        let sink = WinEventSink::new(std::sync::Arc::default(), move |_, _| {
            drop(recorder.send(Route::CallbackToRoot, content(&heard_focus(1))));
            Ok(())
        });
        recorder.input();
        CALLS_BACK.set(true);
        let mut api = Recorded::new(Fake::default(), recorder);
        let hook = api.set_win_event_hook(0x8005, HookScope::AllProcesses, sink);
        // Kept to the process's end, as the live thread keeps it.
        std::mem::forget(hook.unwrap().unwrap());
        let what = ("a defect", "a.rs:1:1");
        let backtrace = || Backtrace::NotCaptured;
        recorder.panic(what, PanicCatch::Uncaught, backtrace, Waits::ForTheLock);
    });
    let process = Process::of(memory.log().unwrap());
    let events = process.named(EVENTS).unwrap();
    let is = |is: fn(&Kind) -> bool| process.lines.iter().position(|line| is(&line.kind));
    let sent = is(|kind| matches!(kind, Kind::Send(_))).unwrap();
    let take = is(|kind| matches!(kind, Kind::Take(_))).unwrap();
    assert_eq!(process.began(sent), Some(take), "inside the job's call");
    let judge = Rc::new(RefCell::new(Judge::default()));
    let mut world = World::new(Rc::new(process), Rc::clone(&judge));
    assert!(world.enter(events, take));
    world.not_given(sent);
    let misses = &judge.borrow().misses;
    assert_eq!(misses.len(), 1, "{misses:?}");
}

mod refusals;
