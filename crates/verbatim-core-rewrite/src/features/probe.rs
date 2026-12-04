//! The job and the record that stand in the features' place until the first
//! is built: a job given as an async function, and a record that holds
//! whatever the job gives it and keeps what it was woken with.

use std::convert::Infallible;

use verbatim_model::UtteranceId;
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::step::Found;
use verbatim_model::peer::{
    AbortedBy, Answers, IdName, IdRef, NamesIds as _, NamesPlaces, Node, PropertySet, SeenPlace,
    StepMiss, Tell, Token, Told, Unanswered,
};
use verbatim_model::property::{PropertyId, PropertyValues, SetMismatch};
use verbatim_names_ids::NamesIds;

use crate::machinery::cx::Cx;
use crate::machinery::ids::{Named, NotSend};
use crate::machinery::keys::HeldKey;
use crate::machinery::queue::{
    Arrival, Ended, Entry, Foreground, Policy, QueueView, Running, Stay, Tag,
};
use crate::machinery::speech::SpeechItem;
use crate::machinery::tickets::{Call, Due, Wake};

/// Where a probe waits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, NamesIds)]
pub enum Stage {
    /// Nothing aborts its read.
    Read,
    /// A queued command or focus does, as a caret key's.
    Caret,
    /// The foreground's leaving does.
    Hanging,
}

impl From<Stage> for crate::features::Stage {
    fn from(stage: Stage) -> Self {
        Self::Probe(stage)
    }
}

impl Stage {
    /// What aborts its read.
    #[must_use]
    pub const fn aborted_by(self) -> &'static [AbortedBy] {
        match self {
            Self::Read => &[],
            Self::Caret => &[AbortedBy::Command, AbortedBy::Focus],
            Self::Hanging => &[AbortedBy::ForegroundLeft],
        }
    }
}

/// What a probe does when it runs.
type Script = Box<dyn FnOnce(Cx, Option<HeldKey>) -> Running + Send>;

/// How a probe arrives.
type Arrive = Box<dyn Fn(&QueueView<'_>) -> Arrival + Send>;

/// A probe.
pub struct Job {
    name: &'static str,
    tag: Option<Tag>,
    policy: Policy,
    arrive: Arrive,
    leaves: Option<&'static str>,
    key: Option<HeldKey>,
    names: Vec<IdName>,
    script: Script,
}

/// Its script is a closure, which cannot be searched, so its ids are listed.
impl NamesPlaces for Job {
    fn names_places(&self, seen: &mut SeenPlace<'_>) {
        self.names.names_places(seen);
    }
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
    /// The probe `name`, which runs `script`. It lets its key go as it
    /// starts, if it is a press's.
    pub fn new<F: Future<Output = Ended> + Send + 'static>(
        name: &'static str,
        script: impl FnOnce(Cx) -> F + Send + 'static,
    ) -> Self {
        Self::of_key(name, |cx, _key| script(cx))
    }

    /// The probe `name` of a press, which runs `script` with its key if the
    /// hook held it.
    pub fn of_key<F: Future<Output = Ended> + Send + 'static>(
        name: &'static str,
        script: impl FnOnce(Cx, Option<HeldKey>) -> F + Send + 'static,
    ) -> Self {
        Self {
            name,
            tag: None,
            policy: Policy::KeepAll,
            arrive: Box::new(|queue| Arrival::Join(queue.back())),
            leaves: None,
            key: None,
            names: Vec::new(),
            script: Box::new(move |cx, key| Box::pin(script(cx, key))),
        }
    }

    /// Has this tag.
    #[must_use]
    pub const fn tagged(mut self, tag: Tag) -> Self {
        self.tag = Some(tag);
        self
    }

    /// Replaces the queued jobs with its tag.
    #[must_use]
    pub const fn superseding(mut self) -> Self {
        self.policy = Policy::SupersedeQueued;
        self
    }

    /// Names this node, as its script does.
    #[must_use]
    pub fn naming(mut self, node: &IdRef<Node>) -> Self {
        self.names.push(node.into());
        self
    }

    /// Arrives as `arrive` says.
    #[must_use]
    pub fn arriving(mut self, arrive: impl Fn(&QueueView<'_>) -> Arrival + Send + 'static) -> Self {
        self.arrive = Box::new(arrive);
        self
    }

    /// Ends, waiting, when the foreground changes, for this reason.
    #[must_use]
    pub const fn leaving(mut self, reason: &'static str) -> Self {
        self.leaves = Some(reason);
        self
    }

    /// Owns the held key of its press.
    pub(crate) fn owning(mut self, key: Option<HeldKey>) -> Self {
        self.key = key;
        self
    }
}

impl Entry for Job {
    fn tag(&self) -> Option<Tag> {
        self.tag
    }

    fn policy(&self) -> Policy {
        self.policy
    }

    fn arrive(&self, queue: &QueueView<'_>) -> Arrival {
        (self.arrive)(queue)
    }

    fn foreground_changed(&self, _foreground: &Foreground) -> Stay {
        self.leaves.map_or(Stay::Stay, Stay::End)
    }

    fn run(self, cx: Cx) -> Running {
        (self.script)(cx, self.key)
    }
}

/// The probe of an event: its record keeps the event's kind and element.
pub(crate) fn told(tell: Tell) -> Job {
    let focus = tell.kind == EventKind::UiaFocus;
    let job = Job::new("tell", move |mut cx: Cx| async move {
        cx.apply(move |core| {
            let token = match tell.object {
                Told::Element { token, .. } => core.name(token),
                _ => None,
            };
            core.features.probe.tell(tell.kind, token);
        })
        .await;
        Ended::Done
    });
    if focus { job.tagged(Tag::Focus) } else { job }
}

/// The probe that changes each fact of the record a job may read.
#[cfg(feature = "sim")]
pub(crate) fn disturbance() -> Job {
    Job::new("disturbance", |mut cx: Cx| async move {
        cx.apply(|core| {
            core.features.probe.tell(EventKind::Foreground, None);
            core.features.probe.keep_node(None);
        })
        .await;
        Ended::Done
    })
}

/// The number of the id `named` names.
fn number(named: &Named<Token>) -> Option<u64> {
    let mut found = None;
    named.names_ids(&mut |_, id| found = Some(id.number()));
    found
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

/// An event told, with the number of its element's id, which names nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, NamesIds)]
pub struct Happened {
    kind: EventKind,
    to: Option<u64>,
}

impl Happened {
    /// The event of `kind` on the element numbered `to`.
    #[must_use]
    pub const fn new(kind: EventKind, to: Option<u64>) -> Self {
        Self { kind, to }
    }

    /// The number of its element's id.
    #[must_use]
    pub const fn to(&self) -> Option<u64> {
        self.to
    }
}

/// What a probe was woken with.
#[derive(Clone, Debug, PartialEq, Eq, NamesIds)]
pub enum Woke {
    /// Its request answered.
    Answered,
    /// Its read answered with a node that has no id.
    Nameless,
    /// Its request ended with no answer.
    Unanswered(Unanswered),
    /// Its follow ended.
    FollowEnded(Unanswered),
    /// Its time came.
    Fired,
    /// An utterance reported.
    Spoken(UtteranceId, SpeechItem),
    /// Something it no longer holds.
    Nothing,
}

/// The probe's record.
#[derive(Debug, Default, NamesIds)]
pub struct Probe {
    /// The events told, in order.
    told: Vec<Happened>,
    /// What woke it, in order.
    woke: Vec<Woke>,
    /// The element of the last event.
    token: Option<Named<Token>>,
    /// A node it keeps.
    node: Option<Named<Node>>,
    /// A request it awaits.
    call: Option<Call<Answers>>,
    /// A node it reads.
    read: Option<Call<Result<Found<Nothing>, StepMiss>>>,
    /// A follow it keeps.
    follow: Option<Call<Infallible>>,
    /// A follow of the node it keeps.
    node_follow: Option<Call<Infallible>>,
    /// A time it awaits.
    due: Option<Due>,
    not_send: NotSend,
}

impl Probe {
    /// The events told, in order.
    #[must_use]
    pub fn told(&self) -> &[Happened] {
        &self.told
    }

    /// The element of the last event.
    #[must_use]
    pub const fn token(&self) -> Option<&Named<Token>> {
        self.token.as_ref()
    }

    /// The node it keeps.
    #[must_use]
    pub const fn node(&self) -> Option<&Named<Node>> {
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
    pub fn keep_node(&mut self, node: Option<Named<Node>>) {
        self.node = node;
    }

    /// Awaits this request in place of the last.
    pub fn keep_call(&mut self, call: Option<Call<Answers>>) {
        self.call = call;
    }

    /// Reads this node in place of the last.
    pub fn keep_read(&mut self, read: Call<Result<Found<Nothing>, StepMiss>>) {
        self.read = Some(read);
    }

    /// Whether it awaits an answer or a time.
    #[must_use]
    pub const fn awaits(&self) -> bool {
        self.call.is_some() || self.read.is_some() || self.due.is_some()
    }

    /// Whether it keeps a follow that has not ended.
    #[must_use]
    pub const fn follows(&self) -> bool {
        self.follow.is_some()
    }

    /// Keeps this follow in place of the last.
    pub fn keep_follow(&mut self, follow: Option<Call<Infallible>>) {
        self.follow = follow;
    }

    /// Keeps this node and its follow in place of the last.
    pub fn commit(&mut self, node: Option<Named<Node>>, follow: Call<Infallible>) {
        self.node = node;
        self.node_follow = Some(follow);
    }

    /// Awaits this time in place of the last.
    pub fn keep_due(&mut self, due: Option<Due>) {
        self.due = due;
    }

    /// Takes an event.
    fn tell(&mut self, kind: EventKind, token: Option<Named<Token>>) {
        let to = token.as_ref().and_then(number);
        self.told.push(Happened::new(kind, to));
        self.token = token;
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
                Some(Ok(answer)) => {
                    *node = answer.ok().and_then(|found| found.node);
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
pub(crate) async fn wake(wake: Wake, mut cx: Cx) -> Ended {
    cx.apply(move |core| {
        let mut node = None;
        let mut taken = core.features.probe.take(wake, &mut node);
        if let Some(node) = node {
            let named = core.name(node);
            if named.is_none() {
                taken = Woke::Nameless;
            }
            core.features.probe.keep_node(named);
        }
        core.features.probe.woke.push(taken);
    })
    .await;
    Ended::Done
}
