//! What the tests of several modules share: a world over a log with its judge, and
//! a process's threads, by which a test writes a log.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::num::{NonZeroU32, NonZeroU64};
use std::rc::Rc;
use std::sync::mpsc;
use std::thread::JoinHandle;

use verbatim_reader_process::quiet::{RootPart, ShellFacts};
use verbatim_recording::line::{Json, PartName};
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::recorder::{Carrier, Checkpoints, Parts as _, Recorder, Stamped, carrier};
use verbatim_recording::threads::MAIN;
use verbatim_windows_calls::api::route::Route;

use crate::judge::Judge;
use crate::recording::Process;
use crate::world::World;

/// The world over `process`, with its judge.
pub(crate) fn world_over(
    process: impl Into<Rc<Process>>,
) -> (Rc<RefCell<World>>, Rc<RefCell<Judge>>) {
    let judge = Rc::new(RefCell::new(Judge::default()));
    let world = World::new(process.into(), Rc::clone(&judge));
    (Rc::new(RefCell::new(world)), judge)
}

/// What a thread of [`Threads`] runs.
type Run = Box<dyn FnOnce() + Send>;

/// A process's named threads, each of which runs what it is given and waits
/// for more, so that a test writes their lines in one order.
pub(crate) struct Threads {
    recorder: &'static Recorder,
    named: BTreeMap<String, (mpsc::Sender<Run>, JoinHandle<()>)>,
    /// The root part written last, which a part names.
    root: Option<NonZeroU64>,
}

impl Threads {
    pub(crate) fn new(recorder: &'static Recorder) -> Self {
        Self {
            recorder,
            named: BTreeMap::new(),
            root: None,
        }
    }

    /// Runs `run` on the thread `name`, started if it is not, to its end.
    pub(crate) fn on<T: Send + 'static>(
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
    pub(crate) fn send(
        &mut self,
        name: &str,
        route: Route,
        content: serde_json::Value,
    ) -> Stamped<serde_json::Value> {
        self.on(name, move |recorder| recorder.send(route, content))
    }

    /// The thread `name` takes `sent`.
    pub(crate) fn take(&mut self, name: &str, sent: Stamped<serde_json::Value>) {
        self.on(name, move |recorder| drop(recorder.take(sent)));
    }

    /// The main thread writes its root part, once one is due, whose root's
    /// saved form is `root`, naming `workers` and the registrations.
    pub(crate) fn root_part(&mut self, root: String, workers: &[u64]) {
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
    pub(crate) fn part(&mut self, name: &str, part: PartName, state: String) {
        let root = self.root.expect("its root part is written");
        self.on(name, move |recorder| {
            let state = serde_json::value::RawValue::from_string(state).unwrap();
            let lines = Carrier::<carrier::Part>::of(recorder);
            lines.part(part, root, Json::of(&state).unwrap()).unwrap();
        });
    }
}
