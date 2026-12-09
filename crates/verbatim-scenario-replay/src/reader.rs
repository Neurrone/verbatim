//! One reader: its real root, with workers over the recorded world. The
//! listener and an outpost are each their own type, given only their own
//! pair's inputs, so no reader can be given the other kind's.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use verbatim_core_rewrite::Input;
use verbatim_listener_logic_rewrite::{self as listener, Listener};
use verbatim_model::event_kind::EventKind as Kind;
use verbatim_model::peer::{
    FromListener, FromOutpost, Id, PeerGeneration, Time, ToAssignedOutpost, ToListener,
    ToUnassignedOutpost, Worked,
};
use verbatim_outpost_logic_rewrite::{self as outpost, Outpost};
use verbatim_reader_rules_rewrite::bench::{Bench, Did, Pair};
use verbatim_reader_rules_rewrite::crew::WorkerId;
use verbatim_reader_rules_rewrite::event::Front;
use verbatim_reader_rules_rewrite::role::ListenerAnswer;
use verbatim_reader_rules_rewrite::worker::Outcome;
use verbatim_reader_rules_rewrite::world::{Element, stepping};
use verbatim_world::format::{Event, EventKind};
use verbatim_world::{Server, SimTime};

use super::event;

/// What a reader's own threads give it back: what a worker's calls gave,
/// or the registration thread's answer, of its own pair `M`, so it goes
/// back to a reader of its kind only.
#[derive(Debug)]
pub(crate) enum Back<M: Pair> {
    /// What a worker's calls gave, with the job's figures, which the bench
    /// derives from the step's time: it runs a job in no time and counts no
    /// calls.
    Completed(WorkerId, Outcome<Element, M>, Worked),
    /// The registration thread's answer.
    Answered(M::Answer),
}

/// What the listener is given.
#[derive(Debug)]
pub(crate) enum ListenerGiven {
    /// A message from Core.
    Message(ToListener),
    /// What its own threads gave back.
    Back(Back<FromListener>),
    /// What was due is.
    Due,
}

/// What an outpost is given.
#[derive(Debug)]
pub(crate) enum OutpostGiven {
    /// A message from Core before its program.
    Unassigned(ToUnassignedOutpost),
    /// A message from Core once it has its program.
    Assigned(ToAssignedOutpost),
    /// What its own threads gave back.
    Back(Back<FromOutpost>),
    /// What was due is.
    Due,
}

/// The listener: its root with its bench, and the kinds of event it hears.
#[derive(Debug)]
pub(crate) struct Listening {
    root: Box<Listener<Element>>,
    kinds: BTreeSet<Kind>,
    bench: Bench<FromListener>,
}

/// An outpost: its root with its bench.
#[derive(Debug)]
pub(crate) struct Outposting {
    root: Box<Outpost<Element>>,
    bench: Bench<FromOutpost>,
}

/// What a reader did, its own threads' answers of its pair `M`.
pub(crate) struct Done<M: Pair> {
    /// The messages it wrote Core, as Core takes them.
    pub(crate) sent: Vec<Input>,
    /// Every other effect, as text for the trace.
    pub(crate) did: Vec<String>,
    /// What its workers' calls gave, each with whether the job only let go
    /// of objects, which takes no call.
    pub(crate) completed: Vec<(bool, Back<M>)>,
    /// What its registration thread made.
    pub(crate) registered: Vec<Back<M>>,
}

/// Why a reader cannot go on as it would live.
pub(crate) type Stopped = String;

impl Listening {
    /// The ids Core may hold of its objects, lost or not.
    pub(crate) fn kept(&self) -> BTreeSet<Id> {
        self.root.dump().ids.into_iter().map(|(id, _)| id).collect()
    }

    /// The listener, which registers at its start
    /// (`docs/design/protocol.md`, change 4). The replay's runs ignore no
    /// process: the recording holds none of Verbatim's own.
    pub(crate) fn new(server: &Rc<RefCell<Server>>) -> Self {
        let mut bench = Bench::over(Rc::clone(server));
        let (root, effects) = stepping(|| Listener::new(BTreeSet::new()));
        bench.take(effects);
        Self {
            root: Box::new(root),
            kinds: BTreeSet::new(),
            bench,
        }
    }

    /// Has it hear these kinds of event in place of the last.
    pub(crate) fn hook(&mut self, to: &BTreeSet<Kind>) {
        self.kinds.clone_from(to);
    }

    /// When it is next to be given `Due`.
    pub(crate) fn next_due(&self) -> Option<Time> {
        self.root.next_due()
    }

    /// Steps its root, whose effects its bench takes.
    ///
    /// # Errors
    ///
    /// When its start failed.
    pub(crate) fn step(&mut self, given: ListenerGiven, now: SimTime) -> Result<(), Stopped> {
        let input = match given {
            ListenerGiven::Message(message) => listener::Input::Core(message),
            ListenerGiven::Back(Back::Completed(worker, outcome, figures)) => {
                listener::Input::Completed(worker, outcome, figures)
            }
            ListenerGiven::Back(Back::Answered(ListenerAnswer::Registered(made))) => {
                listener::Input::Registered(made)
            }
            ListenerGiven::Back(Back::Answered(ListenerAnswer::Exited(run))) => {
                listener::Input::Exited(run)
            }
            ListenerGiven::Back(Back::Answered(ListenerAnswer::Unopenable(run))) => {
                listener::Input::Unopenable(run)
            }
            ListenerGiven::Due => {
                listener::Input::Due(Front::read(&mut self.bench.platform(now.0)))
            }
        };
        let effects = stepping(|| self.root.step(input, Time(now.0)));
        self.bench
            .take(effects.map_err(|failed| format!("the listener {failed:?}"))?);
        Ok(())
    }

    /// Gives its root a recorded event, if it hears its kind.
    ///
    /// # Errors
    ///
    /// When its start failed.
    pub(crate) fn hear(&mut self, event: (usize, &Event), now: SimTime) -> Result<(), Stopped> {
        if let Some(heard) = event::heard(&self.bench.server, now, &self.kinds, event, None) {
            let effects = stepping(|| self.root.step(listener::Input::Heard(heard), Time(now.0)));
            self.bench
                .take(effects.map_err(|failed| format!("the listener {failed:?}"))?);
        }
        Ok(())
    }

    /// Runs its workers' jobs at `now`, and says what it did, its messages
    /// as `id`'s.
    pub(crate) fn work(&mut self, id: PeerGeneration, now: SimTime) -> Done<FromListener> {
        done(&mut self.bench, now, |message| Input::Listener(id, message))
    }
}

impl Outposting {
    /// The ids Core may hold of its objects, lost or not.
    pub(crate) fn kept(&self) -> BTreeSet<Id> {
        self.root.dump().ids.into_iter().map(|(id, _)| id).collect()
    }

    pub(crate) fn new(server: &Rc<RefCell<Server>>) -> Self {
        Self {
            root: Box::default(),
            bench: Bench::over(Rc::clone(server)),
        }
    }

    /// When it is next to be given `Due`.
    pub(crate) fn next_due(&self) -> Option<Time> {
        self.root.next_due()
    }

    /// Steps its root, whose effects its bench takes.
    ///
    /// # Errors
    ///
    /// When it was sent a message its state does not take.
    pub(crate) fn step(&mut self, given: OutpostGiven, now: SimTime) -> Result<(), Stopped> {
        let at = Time(now.0);
        let root = &mut self.root;
        let effects = match given {
            OutpostGiven::Unassigned(message) => {
                let taken = stepping(|| root.unassigned(&message, at, outpost::hold_nothing));
                taken.map_err(|refused| match refused {
                    outpost::Refused::Untaken(untaken) => untaken,
                    outpost::Refused::Unheld(never) => match never {},
                })
            }
            OutpostGiven::Assigned(message) => stepping(|| root.assigned(message, at)),
            OutpostGiven::Back(Back::Completed(worker, outcome, figures)) => {
                let input = outpost::Input::Completed(worker, outcome, figures);
                Ok(stepping(|| root.step(input, at)))
            }
            OutpostGiven::Back(Back::Answered(registered)) => {
                let input = outpost::Input::Registered(registered);
                Ok(stepping(|| root.step(input, at)))
            }
            OutpostGiven::Due => Ok(stepping(|| root.step(outpost::Input::Due, at))),
        };
        self.bench
            .take(effects.map_err(|untaken| format!("an outpost {untaken:?}"))?);
        Ok(())
    }

    /// Gives its root a recorded event under each watch on the event's
    /// element itself.
    pub(crate) fn hear(&mut self, event: (usize, &Event), now: SimTime) {
        let at = Time(now.0);
        let EventKind::Uia { sender, .. } = &event.1.kind else {
            return;
        };
        let watches = self.bench.registered();
        let watches = watches.filter(|(element, ..)| *element == sender);
        let watches: Vec<_> = watches
            .map(|(_, watch, window, group)| (watch, window, group))
            .collect();
        let mut effects = Vec::new();
        for (watch, window, group) in watches {
            let of = (window, group);
            if let Some((window, heard)) = event::watched(&self.bench.server, now, of, event) {
                let input = outpost::Input::Heard(watch, window, heard);
                effects.extend(stepping(|| self.root.step(input, at)));
            }
        }
        self.bench.take(effects);
    }

    /// Runs its workers' jobs at `now`, and says what it did, its messages
    /// as `id`'s.
    pub(crate) fn work(&mut self, id: PeerGeneration, now: SimTime) -> Done<FromOutpost> {
        done(&mut self.bench, now, |message| Input::Outpost(id, message))
    }
}

/// A replayed job's figures: it takes no time and makes no call.
#[expect(clippy::expect_used, reason = "a time is never before itself")]
fn replayed(now: Time) -> Worked {
    Worked::between(now, now, 0).expect("a time is never before itself")
}

fn done<M: Pair>(bench: &mut Bench<M>, now: SimTime, input: impl Fn(M) -> Input) -> Done<M> {
    let completed = std::iter::from_fn(|| bench.run(now.0));
    let completed: Vec<_> = completed
        .map(|(worker, outcome)| {
            let let_go = matches!(outcome, Outcome::Done);
            let worked = replayed(Time(now.0));
            (let_go, Back::Completed(worker, outcome, worked))
        })
        .collect();
    let registered = std::iter::from_fn(|| bench.register(now.0));
    let registered: Vec<_> = registered.map(Back::Answered).collect();
    let mut sent = Vec::new();
    let mut did = Vec::new();
    for each in bench.did() {
        match each {
            Did::Sent(message) => sent.push(input(message)),
            each @ (Did::Started(_)
            | Did::Gave(..)
            | Did::Ended(_)
            | Did::Abandoned(_)
            | Did::Awaits(_)
            | Did::RegistersDesktop
            | Did::Registers(_)
            | Did::Unregisters(_)
            | Did::ReleasesOnRegistration(_)
            | Did::Logged(_)
            | Did::Defect(_)) => did.push(format!("{each:?}")),
        }
    }
    Done {
        sent,
        did,
        completed,
        registered,
    }
}
