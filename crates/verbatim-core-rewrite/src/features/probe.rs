//! The job and the record that stand in the features' place until the first
//! is built: a job given as an async function, and a record that holds
//! whatever the job gives it and keeps what it was woken with.

use std::collections::BTreeSet;
use std::convert::Infallible;

use verbatim_model::UtteranceId;
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::Filters;
use verbatim_model::peer::step::Found;
use verbatim_model::peer::{Answers, IdRef, NoAnswer, Node, PropertySet, Tell, Token, Told};
use verbatim_model::property::{PropertyId, PropertyValues, RuntimeId, SetMismatch};

use crate::core::NotSend;
use crate::machinery::cx::Cx;
use crate::machinery::queue::{Entry, Running};
use crate::machinery::speech::SpeechItem;
use crate::machinery::tickets::{Call, Due, Wake};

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
pub(crate) fn told(tell: Tell) -> Job {
    Job::new("tell", move |mut cx: Cx| async move {
        let element = match tell.object {
            Told::Element { token, runtime_id } => Some((token, runtime_id)),
            _ => None,
        };
        cx.change(move |core| core.features.probe.tell(tell.kind, element));
        Ok(())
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

/// An event's element, with its runtime id.
pub type Element = (IdRef<Token>, RuntimeId);

/// What a probe was woken with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Woke {
    /// Its request answered.
    Answered,
    /// Its request ended with no answer.
    Unanswered(NoAnswer),
    /// Its follow ended.
    FollowEnded(NoAnswer),
    /// Its time came.
    Fired,
    /// An utterance reported.
    Spoken(UtteranceId, SpeechItem),
    /// Something it no longer holds.
    Nothing,
}

/// The probe's record.
#[derive(Debug)]
pub struct Probe {
    /// What it wants told, and the processes ignored.
    filters: Filters,
    /// The events told, in order.
    told: Vec<Happened>,
    /// What woke it, in order.
    woke: Vec<Woke>,
    /// The elements of the last two events, in order.
    elements: Vec<Element>,
    /// A node it keeps, which stands for the announced focus.
    node: Option<IdRef<Node>>,
    /// A request it awaits.
    call: Option<Call<Answers>>,
    /// A node it reads.
    read: Option<Call<Found<Nothing>>>,
    /// A follow it keeps.
    follow: Option<Call<Infallible>>,
    /// A follow of the node it keeps.
    node_follow: Option<Call<Infallible>>,
    /// A time it awaits.
    due: Option<Due>,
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
            node: None,
            call: None,
            read: None,
            follow: None,
            node_follow: None,
            due: None,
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
    pub const fn node(&self) -> Option<&IdRef<Node>> {
        self.node.as_ref()
    }

    /// What woke it since [`Probe::take_woke`], in order.
    #[must_use]
    pub fn woke(&self) -> &[Woke] {
        &self.woke
    }

    /// What woke it since this was last asked, in order.
    #[must_use]
    pub fn take_woke(&mut self) -> Vec<Woke> {
        std::mem::take(&mut self.woke)
    }

    /// Keeps this node in place of the last.
    pub fn keep_node(&mut self, node: Option<IdRef<Node>>) {
        self.node = node;
    }

    /// Awaits this request in place of the last.
    pub fn keep_call(&mut self, call: Option<Call<Answers>>) {
        self.call = call;
    }

    /// Reads this node in place of the last.
    pub fn keep_read(&mut self, read: Call<Found<Nothing>>) {
        self.read = Some(read);
    }

    /// Whether it awaits an answer or a time.
    #[must_use]
    pub const fn awaits(&self) -> bool {
        self.call.is_some() || self.read.is_some() || self.due.is_some()
    }

    /// Keeps this follow in place of the last.
    pub fn keep_follow(&mut self, follow: Option<Call<Infallible>>) {
        self.follow = follow;
    }

    /// Keeps this node and its follow in place of the last.
    pub fn commit(&mut self, node: Option<IdRef<Node>>, follow: Call<Infallible>) {
        self.node = node;
        self.node_follow = Some(follow);
    }

    /// Awaits this time in place of the last.
    pub fn keep_due(&mut self, due: Option<Due>) {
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

    /// What `wake` brings the request or the time it still holds, and the
    /// node a read found.
    fn take(&mut self, wake: Wake, node: &mut Option<IdRef<Node>>) -> Woke {
        if let Some((utterance, item)) = wake.spoken() {
            return Woke::Spoken(utterance, item);
        }
        if let Some(due) = self.due.take_if(|due| due.woke(&wake)) {
            return due.take_fired(wake).map_or(Woke::Nothing, |()| Woke::Fired);
        }
        let follows = [&mut self.follow, &mut self.node_follow];
        let mut ended = follows
            .into_iter()
            .filter_map(|follow| follow.take_if(|follow| follow.woke(&wake)));
        if let Some(follow) = ended.next() {
            return match follow.take(wake) {
                Some(Err(why)) => Woke::FollowEnded(why),
                Some(Ok(never)) => match never {},
                None => Woke::Nothing,
            };
        }
        if let Some(read) = self.read.take_if(|read| read.woke(&wake)) {
            return match read.take(wake) {
                Some(Ok(found)) => {
                    *node = Some(found.node);
                    Woke::Answered
                }
                Some(Err(why)) => Woke::Unanswered(why),
                None => Woke::Nothing,
            };
        }
        let Some(call) = self.call.take_if(|call| call.woke(&wake)) else {
            return Woke::Nothing;
        };
        match call.take(wake) {
            Some(Ok(_answer)) => Woke::Answered,
            Some(Err(why)) => Woke::Unanswered(why),
            None => Woke::Nothing,
        }
    }
}

/// The record's wake.
pub(crate) fn wake(wake: Wake, mut cx: Cx) -> Running {
    Box::pin(async move {
        cx.change(move |core| {
            let mut node = None;
            let taken = core.features.probe.take(wake, &mut node);
            if node.is_some() {
                core.features.probe.keep_node(node);
            }
            core.features.probe.woke.push(taken);
        });
        Ok(())
    })
}
