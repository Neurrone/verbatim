//! A reader's workers over the world server, run one job at a time when a
//! test says, with what the root sent Core.

use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;

use verbatim_model::Pid;
use verbatim_model::peer::Answer;
use verbatim_world::{LoadError, Server, SimTime, World};

use crate::crew::WorkerId;
use crate::reader::Effect;
use crate::worker::{Job, Outcome, Worker};
use crate::world::{Element, WorldPlatform};

/// The workers, and what their root asked for.
#[derive(Debug)]
pub struct Bench {
    /// The world.
    pub server: Rc<RefCell<Server>>,
    /// The workers running.
    pub workers: BTreeMap<WorkerId, Worker<WorldPlatform>>,
    /// The jobs given and not run, in order.
    pub jobs: VecDeque<(WorkerId, Job<Element>)>,
    /// What was sent to Core.
    pub sent: Vec<Answer>,
    /// The processes whose exits are awaited.
    pub awaited: Vec<Pid>,
    /// What was dropped.
    pub logged: Vec<&'static str>,
}

impl Bench {
    /// A bench over a recorded world.
    ///
    /// # Errors
    ///
    /// When the world does not load.
    pub fn new(world: &str) -> Result<Self, LoadError> {
        Ok(Self {
            server: Rc::new(RefCell::new(Server::new(World::load(world)?))),
            workers: BTreeMap::new(),
            jobs: VecDeque::new(),
            sent: Vec::new(),
            awaited: Vec::new(),
            logged: Vec::new(),
        })
    }

    /// A platform over the world, making its calls at `now`.
    #[must_use]
    pub fn platform(&self, now: u64) -> WorldPlatform {
        let mut platform = WorldPlatform::new(Rc::clone(&self.server));
        platform.now = SimTime(now);
        platform
    }

    /// Does what a root asked.
    pub fn take(&mut self, effects: Vec<Effect<Element>>) {
        for effect in effects {
            match effect {
                Effect::Send(answer) => self.sent.push(answer),
                Effect::Start(id) => {
                    let worker = Worker::new(id, self.platform(0));
                    self.workers.insert(id, worker);
                }
                Effect::Job(id, job) => self.jobs.push_back((id, job)),
                Effect::End(id, _) => {
                    self.workers.remove(&id);
                }
                Effect::Await(process) => self.awaited.push(process),
                Effect::Log(what) => self.logged.push(what),
            }
        }
    }

    /// Runs the job given first, at `now`, and says what its worker posts.
    pub fn run(&mut self, now: u64) -> Option<(WorkerId, Outcome<Element>)> {
        let (id, job) = self.jobs.pop_front()?;
        let worker = self.workers.get_mut(&id)?;
        worker.platform.now = SimTime(now);
        Some((id, worker.run(job)))
    }
}
