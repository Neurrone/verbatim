//! One reader: its real root, with workers over the recorded world.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use verbatim_listener_logic_rewrite::{self as listener, Listener};
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::{Time, ToPeer};
use verbatim_outpost_logic_rewrite::{self as outpost, Outpost};
use verbatim_reader_rules_rewrite::bench::Bench;
use verbatim_reader_rules_rewrite::crew::WorkerId;
use verbatim_reader_rules_rewrite::event::{Front, Heard};
use verbatim_reader_rules_rewrite::worker::Outcome;
use verbatim_reader_rules_rewrite::world::{Element, stepping};
use verbatim_world::{Server, SimTime};

/// What a reader is given.
#[derive(Debug)]
pub(crate) enum Given {
    /// A message from Core.
    Message(ToPeer),
    /// What a worker's calls gave.
    Completed(WorkerId, Outcome<Element>),
    /// An event, which the listener alone hears.
    Heard(Box<Heard<Element>>),
    /// What was due is.
    Due,
}

#[derive(Debug)]
enum Root {
    /// The listener's, with the kinds of event it hears.
    Listener(Box<Listener<Element>>, BTreeSet<EventKind>),
    Outpost(Box<Outpost<Element>>),
}

/// A reader.
#[derive(Debug)]
pub(crate) struct Reader {
    root: Root,
    pub(crate) bench: Bench,
}

impl Reader {
    pub(crate) fn listener(server: &Rc<RefCell<Server>>) -> Self {
        Self::new(server, Root::Listener(Box::default(), BTreeSet::new()))
    }

    pub(crate) fn outpost(server: &Rc<RefCell<Server>>) -> Self {
        Self::new(server, Root::Outpost(Box::default()))
    }

    fn new(server: &Rc<RefCell<Server>>, root: Root) -> Self {
        let bench = Bench::over(Rc::clone(server));
        Self { root, bench }
    }

    /// The kinds of event it hears, for the listener.
    pub(crate) const fn hooked(&self) -> Option<&BTreeSet<EventKind>> {
        match &self.root {
            Root::Listener(_, kinds) => Some(kinds),
            Root::Outpost(_) => None,
        }
    }

    /// Has the listener hear these kinds of event in place of the last.
    pub(crate) fn hook(&mut self, to: &BTreeSet<EventKind>) {
        if let Root::Listener(_, kinds) = &mut self.root {
            kinds.clone_from(to);
        }
    }

    /// When it is next to be given `Given::Due`.
    pub(crate) fn next_due(&self) -> Option<Time> {
        match &self.root {
            Root::Listener(listener, _) => listener.next_due(),
            Root::Outpost(outpost) => outpost.next_due(),
        }
    }

    /// Steps its root, whose effects its bench takes.
    pub(crate) fn step(&mut self, given: Given, now: SimTime) {
        let at = Time(now.0);
        let effects = match &mut self.root {
            Root::Listener(root, _) => {
                let input = match given {
                    Given::Message(message) => listener::Input::Core(message),
                    Given::Completed(worker, outcome) => {
                        listener::Input::Completed(worker, outcome)
                    }
                    Given::Heard(heard) => listener::Input::Heard(*heard),
                    Given::Due => {
                        listener::Input::Due(Front::read(&mut self.bench.platform(now.0)))
                    }
                };
                stepping(|| root.step(input, at))
            }
            Root::Outpost(root) => {
                let input = match given {
                    Given::Message(message) => outpost::Input::Core(message),
                    Given::Completed(worker, outcome) => outpost::Input::Completed(worker, outcome),
                    Given::Heard(heard) => panic!("an outpost was given {heard:?}"),
                    Given::Due => outpost::Input::Due,
                };
                stepping(|| root.step(input, at))
            }
        };
        self.bench.take(effects);
    }
}
