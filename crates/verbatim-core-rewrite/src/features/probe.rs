//! The jobs and the record that stand in the features' place until the first
//! is built: a job given as an async function, and a record that holds
//! whatever the job gives it and keeps which results came.

use std::collections::{BTreeMap, BTreeSet};

use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::Filters;
use verbatim_model::peer::step::Found;
use verbatim_model::peer::{
    Answers, IdRef, Identity, NoAnswer, Node, PropertySet, Tell, Token, Told,
};
use verbatim_model::property::{PropertyId, PropertyValues, SetMismatch};

use crate::core::NotSend;
use crate::machinery::cx::Cx;
use crate::machinery::queue::{Entry, Running};
use crate::machinery::tickets::Ticket;

/// What a probe does when it runs.
type Script = Box<dyn FnOnce(Cx) -> Running + Send>;

/// A probe.
pub struct Job {
    name: &'static str,
    script: Script,
}

impl std::fmt::Debug for Job {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.name)
    }
}

impl From<Job> for crate::features::Job {
    fn from(job: Job) -> Self {
        Self::Probe(job)
    }
}

impl Job {
    /// The probe `name`, which runs `script`.
    pub fn new<F: Future<Output = Result<(), NoAnswer>> + 'static>(
        name: &'static str,
        script: impl FnOnce(Cx) -> F + Send + 'static,
    ) -> Self {
        Self {
            name,
            script: Box::new(move |cx| Box::pin(script(cx))),
        }
    }
}

impl Entry for Job {
    fn name(&self) -> &'static str {
        self.name
    }

    fn run(self, cx: Cx) -> Running {
        (self.script)(cx)
    }
}

/// The probe of an event: its record keeps the event's kind and element.
#[must_use]
pub fn told(tell: Tell) -> Job {
    Job::new("tell", move |mut cx: Cx| async move {
        let identity = tell.identity();
        let element = match tell.object {
            Told::Element { token, .. } => identity.map(|identity| (token, identity)),
            _ => None,
        };
        cx.change(move |core| core.features.probe.tell(tell.kind, element));
        Ok(())
    })
}

/// The probe named `name` that records `woke`, and then lets go as `lets_go`
/// says.
fn woken(name: &'static str, woke: Woke, lets_go: impl FnOnce(&mut Probe) + Send + 'static) -> Job {
    Job::new(name, move |mut cx: Cx| async move {
        cx.change(move |core| {
            core.features.probe.woke.push(woke);
            lets_go(&mut core.features.probe);
        });
        Ok(())
    })
}

/// The probe of the outcome of the request that [`Probe::keep_call`] keeps.
#[must_use]
pub fn answered(outcome: Result<Answers, NoAnswer>) -> Job {
    let woke = outcome.map_or_else(Woke::Unanswered, |_answers| Woke::Answered);
    woken("answered", woke, |probe| probe.call = None)
}

/// The probe of the outcome of the read that [`Probe::keep_read`] keeps, whose
/// node the record then keeps.
#[must_use]
pub fn found(outcome: Result<Found<Nothing>, NoAnswer>) -> Job {
    let (woke, node) = match outcome {
        Ok(found) => (Woke::Answered, Some(found.node)),
        Err(why) => (Woke::Unanswered(why), None),
    };
    woken("found", woke, |probe| {
        probe.read = None;
        if node.is_some() {
            probe.keep_node(node);
        }
    })
}

/// The probe of the time that [`Probe::keep_due`] keeps.
#[must_use]
pub fn fired() -> Job {
    woken("fired", Woke::Fired, |probe| probe.due = None)
}

/// The probe of mark `mark`, which lets go of the speech kept by that number.
#[must_use]
pub fn spoken(mark: u64) -> Job {
    woken("spoken", Woke::Spoken(mark), move |probe| {
        probe.speech.remove(&mark);
    })
}

/// The probe that changes each fact of the record a job may read, which its
/// filters are not.
#[cfg(feature = "sim")]
pub(crate) fn disturbance() -> Job {
    Job::new("disturbance", |mut cx: Cx| async move {
        cx.change(|core| {
            core.features.probe.tell(EventKind::Foreground, None);
            core.features.probe.elements.clear();
            core.features.probe.keep_node(None);
        });
        Ok(())
    })
}

/// The read of a node and nothing else.
#[derive(Debug)]
pub struct Nothing;

impl PropertySet for Nothing {
    const PROPERTIES: &'static [PropertyId] = &[];

    fn parse(_values: PropertyValues) -> Result<Self, SetMismatch> {
        Ok(Self)
    }
}

/// An event told, with its element as text, which keeps nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Happened {
    kind: EventKind,
    to: Option<String>,
}

impl Happened {
    /// The event of `kind` on the element whose reference shows as `to`.
    #[must_use]
    pub const fn new(kind: EventKind, to: Option<String>) -> Self {
        Self { kind, to }
    }

    /// Its element.
    #[must_use]
    pub fn to(&self) -> Option<&str> {
        self.to.as_deref()
    }
}

/// An event's element, with its identity.
pub type Element = (IdRef<Token>, Identity);

/// Which result's job ran.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Woke {
    /// Its request answered.
    Answered,
    /// Its request ended with no answer.
    Unanswered(NoAnswer),
    /// Its time came.
    Fired,
    /// Speech reached the mark of this number.
    Spoken(u64),
}

/// The node the record keeps, with its watch if it has one.
#[derive(Debug)]
struct Focus {
    node: IdRef<Node>,
    _watch: Option<Ticket>,
}

/// The probe's record.
#[derive(Debug)]
pub struct Probe {
    /// What it wants told, and the processes ignored.
    filters: Filters,
    /// The events told, in order.
    told: Vec<Happened>,
    /// The results whose jobs ran, in order.
    woke: Vec<Woke>,
    /// The elements of the last two events, in order.
    elements: Vec<Element>,
    /// A node it keeps, which stands for the announced focus.
    focus: Option<Focus>,
    /// A request it awaits.
    call: Option<Ticket>,
    /// A node it reads.
    read: Option<Ticket>,
    /// A watch it keeps.
    follow: Option<Ticket>,
    /// A time it awaits.
    due: Option<Ticket>,
    /// The speech it awaits, each by the number of its last mark.
    speech: BTreeMap<u64, Ticket>,
    _not_send: NotSend,
}

impl Default for Probe {
    fn default() -> Self {
        Self {
            filters: Filters {
                kinds: BTreeSet::from([EventKind::UiaFocus]),
                ignored: BTreeSet::new(),
            },
            told: Vec::new(),
            woke: Vec::new(),
            elements: Vec::new(),
            focus: None,
            call: None,
            read: None,
            follow: None,
            due: None,
            speech: BTreeMap::new(),
            _not_send: NotSend::default(),
        }
    }
}

impl Probe {
    /// What it wants told, and the processes ignored.
    #[must_use]
    pub const fn filters(&self) -> &Filters {
        &self.filters
    }

    /// Wants these told in place of the last.
    pub fn set_filters(&mut self, filters: Filters) {
        self.filters = filters;
    }

    /// The events told, in order.
    #[must_use]
    pub fn told(&self) -> &[Happened] {
        &self.told
    }

    /// The elements of the last two events, in order.
    #[must_use]
    pub fn elements(&self) -> &[Element] {
        &self.elements
    }

    /// The node it keeps.
    #[must_use]
    pub fn node(&self) -> Option<&IdRef<Node>> {
        self.focus.as_ref().map(|focus| &focus.node)
    }

    /// The results whose jobs ran since [`Probe::take_woke`], in order.
    #[must_use]
    pub fn woke(&self) -> &[Woke] {
        &self.woke
    }

    /// The results whose jobs ran since this was last asked, in order.
    #[must_use]
    pub fn take_woke(&mut self) -> Vec<Woke> {
        std::mem::take(&mut self.woke)
    }

    /// Keeps this node in place of the last, whose watch ends.
    pub fn keep_node(&mut self, node: Option<IdRef<Node>>) {
        self.focus = node.map(|node| Focus { node, _watch: None });
    }

    /// Awaits this request in place of the last.
    pub fn keep_call(&mut self, call: Option<Ticket>) {
        self.call = call;
    }

    /// Reads this node in place of the last.
    pub fn keep_read(&mut self, read: Ticket) {
        self.read = Some(read);
    }

    /// Whether it has the ticket of an answer or a time.
    #[must_use]
    pub const fn awaits(&self) -> bool {
        self.call.is_some() || self.read.is_some() || self.due.is_some()
    }

    /// The speech it awaits, each by the number of its last mark.
    #[must_use]
    pub const fn speech(&self) -> &BTreeMap<u64, Ticket> {
        &self.speech
    }

    /// Awaits speech whose last mark has this number.
    pub fn keep_speech(&mut self, last: u64, speech: Ticket) {
        self.speech.insert(last, speech);
    }

    /// Keeps this watch in place of the last.
    pub fn keep_follow(&mut self, follow: Option<Ticket>) {
        self.follow = follow;
    }

    /// Keeps this node and its watch in place of the last.
    pub fn commit(&mut self, node: Option<IdRef<Node>>, follow: Ticket) {
        self.focus = node.map(|node| Focus {
            node,
            _watch: Some(follow),
        });
    }

    /// Awaits this time in place of the last.
    pub fn keep_due(&mut self, due: Option<Ticket>) {
        self.due = due;
    }

    /// Takes an event.
    fn tell(&mut self, kind: EventKind, element: Option<Element>) {
        let to = element.as_ref().map(|element| format!("{:?}", element.0));
        self.told.push(Happened::new(kind, to));
        if self.elements.len() == 2 {
            self.elements.remove(0);
        }
        self.elements.extend(element);
    }
}
