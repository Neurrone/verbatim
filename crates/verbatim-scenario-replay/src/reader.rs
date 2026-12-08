//! One reader: its real root, with workers over the recorded world.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use verbatim_core_rewrite::{Input, ToChild};
use verbatim_listener_logic_rewrite::{self as listener, Listener};
use verbatim_model::event_kind::EventKind as Kind;
use verbatim_model::peer::{FromListener, FromOutpost, Id, PeerGeneration, Time};
use verbatim_outpost_logic_rewrite::{self as outpost, Outpost};
use verbatim_reader_rules_rewrite::bench::{Bench, Did};
use verbatim_reader_rules_rewrite::crew::WorkerId;
use verbatim_reader_rules_rewrite::event::Front;
use verbatim_reader_rules_rewrite::role::{FollowRegistered, ListenerAnswer};
use verbatim_reader_rules_rewrite::worker::Outcome;
use verbatim_reader_rules_rewrite::world::{Element, stepping};
use verbatim_world::format::{Event, EventKind};
use verbatim_world::{Server, SimTime};

use super::event;

/// What a reader is given.
#[derive(Debug)]
pub(crate) enum Given {
    /// A message from Core, of its pair's.
    Message(ToChild),
    /// What a worker's calls gave.
    Completed(Worked),
    /// The registration thread's answer.
    Answered(Answered),
    /// What was due is.
    Due,
}

/// What a worker's calls gave, the outcome of its reader's kind.
#[derive(Debug)]
pub(crate) enum Worked {
    Listener(WorkerId, Outcome<Element, FromListener>),
    Outpost(WorkerId, Outcome<Element, FromOutpost>),
}

impl Worked {
    /// Whether the job only let go of objects, which takes no call.
    pub(crate) const fn let_go(&self) -> bool {
        matches!(
            self,
            Self::Listener(_, Outcome::Done) | Self::Outpost(_, Outcome::Done)
        )
    }
}

/// The registration thread's answer, of its reader's kind.
#[derive(Debug)]
pub(crate) enum Answered {
    Listener(ListenerAnswer),
    Outpost(FollowRegistered),
}

/// A reader's root with its bench, which writes its pair's messages.
#[derive(Debug)]
enum Root {
    /// The listener's, with the kinds of event it hears.
    Listener {
        root: Box<Listener<Element>>,
        kinds: BTreeSet<Kind>,
        bench: Bench<FromListener>,
    },
    Outpost {
        root: Box<Outpost<Element>>,
        bench: Bench<FromOutpost>,
    },
}

/// A reader.
#[derive(Debug)]
pub(crate) struct Reader {
    root: Root,
}

/// What a reader did.
pub(crate) struct Done {
    /// The messages it wrote Core, as Core takes them.
    pub(crate) sent: Vec<Input>,
    /// Every other effect, as text for the trace.
    pub(crate) did: Vec<String>,
    /// What its workers' calls gave.
    pub(crate) completed: Vec<Worked>,
    /// What its registration thread made.
    pub(crate) registered: Vec<Answered>,
}

/// Why a reader cannot go on as it would live.
pub(crate) type Stopped = String;

impl Reader {
    /// The ids Core may hold of its objects, lost or not.
    pub(crate) fn kept(&self) -> BTreeSet<Id> {
        let dump = match &self.root {
            Root::Listener { root, .. } => root.dump(),
            Root::Outpost { root, .. } => root.dump(),
        };
        dump.ids.into_iter().map(|(id, _)| id).collect()
    }

    /// The listener, which registers at its start
    /// (`docs/design/protocol.md`, change 4). The replay's runs ignore no
    /// process: the recording holds none of Verbatim's own.
    pub(crate) fn listener(server: &Rc<RefCell<Server>>) -> Self {
        let mut bench = Bench::over(Rc::clone(server));
        let (root, effects) = stepping(|| Listener::new(BTreeSet::new()));
        bench.take(effects);
        Self {
            root: Root::Listener {
                root: Box::new(root),
                kinds: BTreeSet::new(),
                bench,
            },
        }
    }

    pub(crate) fn outpost(server: &Rc<RefCell<Server>>) -> Self {
        let bench = Bench::over(Rc::clone(server));
        Self {
            root: Root::Outpost {
                root: Box::default(),
                bench,
            },
        }
    }

    /// Has the listener hear these kinds of event in place of the last.
    pub(crate) fn hook(&mut self, to: &BTreeSet<Kind>) {
        if let Root::Listener { kinds, .. } = &mut self.root {
            kinds.clone_from(to);
        }
    }

    /// When it is next to be given `Given::Due`.
    pub(crate) fn next_due(&self) -> Option<Time> {
        match &self.root {
            Root::Listener { root, .. } => root.next_due(),
            Root::Outpost { root, .. } => root.next_due(),
        }
    }

    /// Steps its root, whose effects its bench takes.
    ///
    /// # Errors
    ///
    /// When the listener's start failed, or an outpost was sent a message
    /// its state does not take.
    pub(crate) fn step(&mut self, given: Given, now: SimTime) -> Result<(), Stopped> {
        let at = Time(now.0);
        match &mut self.root {
            Root::Listener { root, bench, .. } => {
                let input = match given {
                    Given::Message(ToChild::Listener(message)) => listener::Input::Core(message),
                    Given::Message(message) => {
                        return Err(format!("the listener was sent {message:?}"));
                    }
                    Given::Completed(Worked::Listener(worker, outcome)) => {
                        listener::Input::Completed(worker, outcome)
                    }
                    Given::Answered(Answered::Listener(ListenerAnswer::Registered(made))) => {
                        listener::Input::Registered(made)
                    }
                    Given::Answered(Answered::Listener(ListenerAnswer::Exited(run))) => {
                        listener::Input::Exited(run)
                    }
                    Given::Answered(Answered::Listener(ListenerAnswer::Unopenable(run))) => {
                        listener::Input::Unopenable(run)
                    }
                    Given::Completed(Worked::Outpost(..))
                    | Given::Answered(Answered::Outpost(_)) => {
                        return Err(format!("the listener was given an outpost's {given:?}"));
                    }
                    Given::Due => listener::Input::Due(Front::read(&mut bench.platform(now.0))),
                };
                let effects = stepping(|| root.step(input, at));
                bench.take(effects.map_err(|failed| format!("the listener {failed:?}"))?);
            }
            Root::Outpost { root, bench } => {
                let effects = match given {
                    Given::Message(ToChild::Unassigned(message)) => {
                        stepping(|| root.unassigned(&message, at))
                    }
                    Given::Message(ToChild::Assigned(message)) => {
                        stepping(|| root.assigned(message, at))
                    }
                    Given::Message(message) => {
                        return Err(format!("an outpost was sent {message:?}"));
                    }
                    Given::Completed(Worked::Outpost(worker, outcome)) => {
                        let input = outpost::Input::Completed(worker, outcome);
                        Ok(stepping(|| root.step(input, at)))
                    }
                    Given::Answered(Answered::Outpost(registered)) => {
                        let input = outpost::Input::Registered(registered);
                        Ok(stepping(|| root.step(input, at)))
                    }
                    Given::Completed(Worked::Listener(..))
                    | Given::Answered(Answered::Listener(_)) => {
                        return Err(format!("an outpost was given the listener's {given:?}"));
                    }
                    Given::Due => Ok(stepping(|| root.step(outpost::Input::Due, at))),
                };
                bench.take(effects.map_err(|untaken| format!("an outpost {untaken:?}"))?);
            }
        }
        Ok(())
    }

    /// Gives its root a recorded event, if it hears it: the listener by its
    /// kind, and an outpost under each watch on the event's element itself.
    pub(crate) fn hear(&mut self, event: (usize, &Event), now: SimTime) -> Result<(), Stopped> {
        let at = Time(now.0);
        match &mut self.root {
            Root::Listener { root, kinds, bench } => {
                if let Some(heard) = event::heard(&bench.server, now, kinds, event, None) {
                    let effects = stepping(|| root.step(listener::Input::Heard(heard), at));
                    bench.take(effects.map_err(|failed| format!("the listener {failed:?}"))?);
                }
            }
            Root::Outpost { root, bench } => {
                let EventKind::Uia { sender, .. } = &event.1.kind else {
                    return Ok(());
                };
                let watches = bench.registered();
                let watches = watches.filter(|(element, ..)| *element == sender);
                let watches: Vec<_> = watches
                    .map(|(_, watch, window, group)| (watch, window, group))
                    .collect();
                let mut effects = Vec::new();
                for (watch, window, group) in watches {
                    let of = (window, group);
                    if let Some((window, heard)) = event::watched(&bench.server, now, of, event) {
                        let input = outpost::Input::Heard(watch, window, heard);
                        effects.extend(stepping(|| root.step(input, at)));
                    }
                }
                bench.take(effects);
            }
        }
        Ok(())
    }

    /// Runs its workers' jobs at `now`, and says what it did, its messages
    /// as `id`'s.
    pub(crate) fn work(&mut self, id: PeerGeneration, now: SimTime) -> Done {
        match &mut self.root {
            Root::Listener { bench, .. } => done(
                bench,
                now,
                (|message| Input::Listener(id, message), Worked::Listener),
                Answered::Listener,
            ),
            Root::Outpost { bench, .. } => done(
                bench,
                now,
                (|message| Input::Outpost(id, message), Worked::Outpost),
                Answered::Outpost,
            ),
        }
    }
}

fn done<M: verbatim_reader_rules_rewrite::bench::Pair>(
    bench: &mut Bench<M>,
    now: SimTime,
    (input, worked): (
        impl Fn(M) -> Input,
        impl Fn(WorkerId, Outcome<Element, M>) -> Worked,
    ),
    answered: impl Fn(M::Answer) -> Answered,
) -> Done {
    let completed = std::iter::from_fn(|| bench.run(now.0));
    let completed: Vec<_> = completed
        .map(|(worker, outcome)| worked(worker, outcome))
        .collect();
    let registered = std::iter::from_fn(|| bench.register(now.0));
    let registered: Vec<_> = registered.map(answered).collect();
    let mut sent = Vec::new();
    let mut did = Vec::new();
    for each in bench.did() {
        match each {
            Did::Sent(message) => sent.push(input(message)),
            each => did.push(format!("{each:?}")),
        }
    }
    Done {
        sent,
        did,
        completed,
        registered,
    }
}
