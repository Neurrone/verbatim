//! The job and the record that stand in the features' place until the first
//! is built: a job given as an async function, and a record that holds
//! whatever the job gives it and keeps what it was woken with.

use std::convert::Infallible;

use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::{Answers, EndCause, Node, Tell, Token, Told, Unanswered};
use verbatim_model::{KeySeq, UtteranceId};
use verbatim_names_ids::NamesIds;

use crate::machinery::cx::Cx;
use crate::machinery::ids::{Named, NotSend};
use crate::machinery::queue::{
    Arrival, Ended, EndedWaiting, Entry, Foreground, QueueView, Running, Stay,
};
use crate::machinery::speech::SpeechItem;
use crate::machinery::tickets::{Call, Due, Wake};
use crate::machinery::turn::EndCx;

/// Where a probe waits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, NamesIds)]
pub enum Stage {
    /// Nothing withdraws its request.
    Read,
    /// A later key or a pending focus does, as a caret key's.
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
    /// What may withdraw its request.
    #[must_use]
    pub const fn ends_on(self) -> &'static [EndCause] {
        match self {
            Self::Read => &[],
            Self::Caret => &[EndCause::LaterKey, EndCause::PendingFocus],
            Self::Hanging => &[EndCause::ForegroundLeft],
        }
    }
}

/// What a probe does when it runs.
type Script = Box<dyn FnOnce(Cx) -> Running + Send>;

/// How a probe arrives.
type Arrive = Box<dyn Fn(&QueueView<'_>) -> Arrival + Send>;

/// A probe.
pub struct Job {
    name: &'static str,
    cause: Option<EndCause>,
    arrive: Arrive,
    leaves: Option<&'static str>,
    held: Option<KeySeq>,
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
    pub fn new<F: Future<Output = Ended> + Send + 'static>(
        name: &'static str,
        script: impl FnOnce(Cx) -> F + Send + 'static,
    ) -> Self {
        Self {
            name,
            cause: None,
            arrive: Box::new(|queue| Arrival::Join(queue.back())),
            leaves: None,
            held: None,
            script: Box::new(move |cx| Box::pin(script(cx))),
        }
    }

    /// Makes `cause` hold while it waits.
    #[must_use]
    pub fn raising(mut self, cause: EndCause) -> Self {
        self.cause = Some(cause);
        self
    }

    /// Arrives as `arrive` says.
    #[must_use]
    pub fn arriving(mut self, arrive: impl Fn(&QueueView<'_>) -> Arrival + Send + 'static) -> Self {
        self.arrive = Box::new(arrive);
        self
    }

    /// Ends, waiting, when the foreground changes, for this reason, and
    /// passes the held key `held`.
    #[must_use]
    pub fn leaving(mut self, reason: &'static str, held: KeySeq) -> Self {
        self.leaves = Some(reason);
        self.held = Some(held);
        self
    }

    pub(crate) fn raises(&self, cause: EndCause) -> bool {
        self.cause == Some(cause)
    }
}

impl Entry for Job {
    fn arrive(&self, queue: &QueueView<'_>) -> Arrival {
        (self.arrive)(queue)
    }

    fn foreground_changed(&self, _foreground: &Foreground) -> Stay {
        self.leaves.map_or(Stay::Stay, Stay::End)
    }

    fn ended_waiting(self, _why: EndedWaiting, cx: &mut EndCx<'_>) {
        if let Some(key) = self.held {
            cx.pass(key);
        }
    }

    fn run(self, cx: Cx) -> Running {
        (self.script)(cx)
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
    if focus {
        job.raising(EndCause::PendingFocus)
    } else {
        job
    }
}

/// What a probe was woken with.
#[derive(Clone, Debug, PartialEq, Eq, NamesIds)]
pub enum Woke {
    /// Its request answered.
    Answered,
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
    /// The kinds of event told, in order.
    told: Vec<EventKind>,
    /// What woke it, in order.
    woke: Vec<Woke>,
    /// The element of the last event.
    token: Option<Named<Token>>,
    /// A node it keeps.
    node: Option<Named<Node>>,
    /// A request it awaits.
    call: Option<Call<Answers>>,
    /// A follow it keeps.
    follow: Option<Call<Infallible>>,
    /// A time it awaits.
    due: Option<Due>,
    not_send: NotSend,
}

impl Probe {
    /// The kinds of event told, in order.
    #[must_use]
    pub fn told(&self) -> &[EventKind] {
        &self.told
    }

    /// The element of the last event.
    #[must_use]
    pub const fn token(&self) -> Option<&Named<Token>> {
        self.token.as_ref()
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

    /// Keeps this follow in place of the last.
    pub fn keep_follow(&mut self, follow: Option<Call<Infallible>>) {
        self.follow = follow;
    }

    /// Awaits this time in place of the last.
    pub fn keep_due(&mut self, due: Option<Due>) {
        self.due = due;
    }

    /// Takes an event.
    fn tell(&mut self, kind: EventKind, token: Option<Named<Token>>) {
        self.told.push(kind);
        self.token = token;
    }

    /// Takes `wake` as what it brings.
    fn wake(&mut self, wake: Wake) {
        let taken = self.take(wake);
        self.woke.push(taken);
    }

    /// What `wake` brings the request or the time it still holds.
    fn take(&mut self, wake: Wake) -> Woke {
        if let Some((utterance, item)) = wake.spoken() {
            return Woke::Spoken(utterance, item);
        }
        if self.due.as_ref().is_some_and(|due| due.take_fired(&wake)) {
            self.due = None;
            return Woke::Fired;
        }
        if let Some(follow) = self.follow.take_if(|follow| follow.woke(&wake)) {
            return match follow.take(wake) {
                Some(Err(why)) => Woke::FollowEnded(why),
                Some(Ok(never)) => match never {},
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
        core.features.probe.wake(wake);
    })
    .await;
    Ended::Done
}
