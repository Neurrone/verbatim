//! The jobs and the record that stand in the features' place until the first
//! is built: a job given as an async function, and a record that holds
//! whatever the job gives it and keeps which results came.

use std::collections::BTreeMap;

use verbatim_model::property::PropertyId;
use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::step::Found;
use verbatim_protocol::peer::tell::Changed;
use verbatim_protocol::peer::{Answers, NotRead, PropertySet, Time, Unanswered};
#[cfg(any(test, feature = "sim"))]
use verbatim_protocol::peer::{CoreRef, FollowedTell, Identity, OutpostTell, Token, Told};
use verbatim_protocol::peer::{PropertyReads, SetMismatch};

use crate::core::NotSend;
use crate::machinery::commands_and_events::commands::Pressed;
#[cfg(any(test, feature = "sim"))]
use crate::machinery::commands_and_events::event::{Event, EventObject};
#[cfg(any(test, feature = "sim"))]
use crate::machinery::commands_and_events::event_data::{Entered, Gained, On};
#[cfg(any(test, feature = "sim"))]
use crate::machinery::commands_and_events::events::{Ended, Verdict};
use crate::machinery::cx::Cx;
use crate::machinery::jobs::failure::GaveUp;
use crate::machinery::jobs::queue::{Entry, Running};
use crate::machinery::jobs::tickets::Ticket;
use crate::machinery::reducer::started::About;

/// What a probe does when it runs.
type Script = Box<dyn FnOnce(Cx) -> Running + Send>;

/// A command's script, given its press.
type CommandScript = Box<dyn FnOnce(Cx, Pressed) -> Running + Send>;

/// A probe.
pub struct Job {
    name: &'static str,
    runs: Runs,
}

/// What a probe runs.
enum Runs {
    /// A script.
    Script(Script),
    /// A command's script, with the press it was bound to.
    Command(Pressed, CommandScript),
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
    pub fn new<F: Future<Output = Result<(), GaveUp>> + 'static>(
        name: &'static str,
        script: impl FnOnce(Cx) -> F + Send + 'static,
    ) -> Self {
        Self {
            name,
            runs: Runs::Script(Box::new(move |cx| Box::pin(script(cx)))),
        }
    }

    /// The probe `name`, a command's job bound to `press`, which runs
    /// `script` with it.
    pub fn command<F: Future<Output = Result<(), GaveUp>> + 'static>(
        name: &'static str,
        press: Pressed,
        script: impl FnOnce(Cx, Pressed) -> F + Send + 'static,
    ) -> Self {
        let script: CommandScript = Box::new(move |cx, press| Box::pin(script(cx, press)));
        Self {
            name,
            runs: Runs::Command(press, script),
        }
    }

    /// The press it was bound to, if it is a command's.
    pub(crate) const fn pressed(&self) -> Option<&Pressed> {
        match &self.runs {
            Runs::Command(press, _) => Some(press),
            Runs::Script(_) => None,
        }
    }
}

impl Entry for Job {
    fn name(&self) -> &'static str {
        self.name
    }

    fn about(&self) -> About {
        About::NOTHING
    }

    fn run(self, cx: Cx) -> Running {
        match self.runs {
            Runs::Script(script) => script(cx),
            Runs::Command(press, script) => script(cx, press),
        }
    }
}

/// The probe of an item of a watch a test or a replay opened: its record
/// keeps the item's kind and element, as [`told`] does.
#[cfg(any(test, feature = "sim"))]
#[must_use]
pub fn watched(tell: OutpostTell) -> Job {
    Job::new("watched", move |mut cx: Cx| async move {
        let kind = tell.kind();
        match &tell {
            OutpostTell::Uia(FollowedTell { element, .. }) => {
                let identity = element.identity();
                let token = match element {
                    Told::Element { token, .. } => Some(token),
                    Told::Followed { .. } => None,
                };
                happened(&mut cx, kind, token.map(|token| (token, &identity)));
            }
            OutpostTell::Terminal(_) | OutpostTell::Hung(_) => happened(&mut cx, kind, None),
        }
        Ok(())
    })
}

/// Keeps an event of `kind` on `element` in the probe's record. The record
/// keeps the element's text and not its counted reference, which only this
/// crate's own tests keep: with it, Core would release the element at the
/// reader later than the product does, so another crate's test, or a replay
/// built with it, would meet questions no product asks.
#[cfg(any(test, feature = "sim"))]
fn happened(cx: &mut Cx, kind: EventKind, element: Option<(&CoreRef<Token>, &Identity)>) {
    #[cfg(test)]
    {
        let element = element.map(|(token, identity)| (token.clone(), identity.clone()));
        cx.change(move |core| core.features.probe.tell(kind, element));
    }
    #[cfg(not(test))]
    {
        let happened = Happened::new(kind, element.map(|(token, _)| format!("{token:?}")));
        cx.change(move |core| core.features.probe.told.push(happened));
    }
}

/// Keeps what an event a reader told was about, before its list runs: its
/// kind and element, or for an item of the focus's watch when it came, its
/// kind and what it brought.
#[cfg(any(test, feature = "sim"))]
pub(crate) fn took(cx: &mut Cx, event: &Event, on: Option<&On>) {
    let kind = event.kind();
    match on {
        Some(On::Focus(_)) => {
            let watched = Watched {
                at: cx.cause().began().at(),
                kind,
                changed: event.changed(),
            };
            cx.change(move |core| core.features.probe.watched.push(watched));
        }
        Some(On::Element(object)) => {
            let element = match object {
                EventObject::Element(element) => Some((element.token(), element.identity())),
                EventObject::Followed(_) | EventObject::Msaa(_) => None,
            };
            happened(cx, kind, element);
        }
        None if kind == EventKind::HungWindow => happened(cx, kind, None),
        Some(On::Ancestor(_)) | None => {}
    }
}

/// The probe's entry for an ancestor the focus entered: its record keeps
/// the ancestor's name.
#[cfg(any(test, feature = "sim"))]
pub(crate) async fn entered(cx: &mut Cx, _on: &On, ancestor: &Entered) -> Result<Verdict, Ended> {
    let name = ancestor.presented().name().map(shown);
    cx.change(move |core| core.features.probe.focused.push(Focused::Entered(name)));
    Ok(Verdict::Pass)
}

/// The probe's entry for the focus committed: its record keeps the focus's
/// name, and whether its node was found.
#[cfg(any(test, feature = "sim"))]
pub(crate) async fn gained(cx: &mut Cx, on: &On, focus: &Gained) -> Result<Verdict, Ended> {
    let name = focus.presented().name().map(shown);
    let found = matches!(on, On::Focus(focus) if focus.node().is_some());
    cx.change(move |core| {
        core.features
            .probe
            .focused
            .push(Focused::Gained(name, found));
    });
    Ok(Verdict::Pass)
}

/// Why the probe stopped an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// A test's script said so.
    Scripted,
}

/// What a test has the probe's last entry of a list do, given the event's
/// data: one script for each entry run, in order.
#[cfg(test)]
pub(crate) type EntryScript =
    for<'a> fn(
        &'a mut Cx,
        &'a On,
        &'a dyn std::any::Any,
    ) -> crate::machinery::commands_and_events::events::Ruling<'a>;

#[cfg(test)]
thread_local! {
    /// The scripts a test gave, the next first.
    static SCRIPTS: std::cell::RefCell<std::collections::VecDeque<EntryScript>> =
        const { std::cell::RefCell::new(std::collections::VecDeque::new()) };
}

/// Has the probe's entries run `scripts`, one for each entry run, in order;
/// an entry run with none left passes.
#[cfg(test)]
pub(crate) fn script(scripts: impl IntoIterator<Item = EntryScript>) {
    SCRIPTS.with_borrow_mut(|queued| *queued = scripts.into_iter().collect());
}

/// The probe's entry last in each list, which runs the test's next script.
#[cfg(test)]
pub(crate) async fn scripted<E: std::any::Any>(
    cx: &mut Cx,
    on: &On,
    data: &E,
) -> Result<Verdict, Ended> {
    let next = SCRIPTS.with_borrow_mut(std::collections::VecDeque::pop_front);
    match next {
        Some(script) => script(cx, on, data).await,
        None => Ok(Verdict::Pass),
    }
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
pub fn answered(outcome: Result<Answers, Unanswered>) -> Job {
    let woke = outcome.map_or_else(
        |why| Woke::Unanswered(why.into()),
        |_answers| Woke::Answered,
    );
    woken("answered", woke, |probe| probe.call = None)
}

/// The probe of the outcome of the read that [`Probe::keep_read`] keeps,
/// which has what was found until it ends.
#[must_use]
pub fn found(outcome: Result<Found<Nothing>, NotRead>) -> Job {
    let (woke, found) = match outcome {
        Ok(found) => (Woke::Answered, Some(found)),
        Err(why) => (Woke::Unanswered(why), None),
    };
    woken("found", woke, move |probe| {
        drop(found);
        probe.read = None;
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

/// The read of a node and nothing else.
#[derive(Debug)]
pub struct Nothing;

impl PropertySet for Nothing {
    const PROPERTIES: &'static [PropertyId] = &[];

    fn parse(_values: PropertyReads) -> Result<Self, SetMismatch> {
        Ok(Self)
    }
}

/// An event told, with its element as text, which keeps nothing.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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
#[cfg(test)]
pub type Element = (CoreRef<Token>, Identity);

/// What the probe's focus reactions saw, in order.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Focused {
    /// An ancestor entered, by its name.
    Entered(Option<String>),
    /// The focus committed, by its name, and whether its node was found.
    Gained(Option<String>, bool),
}

/// An item of the focus's watch: when, and what it said.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Watched {
    at: Time,
    kind: EventKind,
    changed: Option<Changed>,
}

impl Watched {
    /// When its reader received it.
    #[must_use]
    pub const fn at(&self) -> Time {
        self.at
    }

    /// What happened.
    #[must_use]
    pub const fn kind(&self) -> EventKind {
        self.kind
    }

    /// What changed, for a property's change, which the tests read.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn changed(&self) -> Option<Changed> {
        self.changed
    }
}

/// Which result's job ran.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Woke {
    /// Its request answered.
    Answered,
    /// Its request, or its one step, ended with no answer.
    Unanswered(NotRead),
    /// Its time came.
    Fired,
    /// Speech reached the mark of this number.
    Spoken(u64),
}

/// The probe's record.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Probe {
    /// The events told, in order.
    told: Vec<Happened>,
    /// The results whose jobs ran, in order.
    woke: Vec<Woke>,
    /// The elements of the last two events, in order, which only this
    /// crate's own tests keep (`happened`).
    #[cfg(test)]
    #[serde(with = "crate::machinery::saved::held")]
    elements: Vec<Element>,
    /// What its focus reactions saw, in order.
    focused: Vec<Focused>,
    /// The items of the focus's watch, in order.
    watched: Vec<Watched>,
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

impl Probe {
    /// The events told, in order.
    #[must_use]
    pub fn told(&self) -> &[Happened] {
        &self.told
    }

    /// The elements of the last two events, in order.
    #[cfg(test)]
    #[must_use]
    pub fn elements(&self) -> &[Element] {
        &self.elements
    }

    /// What its focus reactions saw, in order.
    #[must_use]
    pub fn focused(&self) -> &[Focused] {
        &self.focused
    }

    /// What its focus reactions saw since this was last asked, in order.
    pub fn take_focused(&mut self) -> Vec<Focused> {
        std::mem::take(&mut self.focused)
    }

    /// The items of the focus's watch, in order.
    #[must_use]
    pub fn watched(&self) -> &[Watched] {
        &self.watched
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

    /// Awaits this time in place of the last.
    pub fn keep_due(&mut self, due: Option<Ticket>) {
        self.due = due;
    }

    /// Takes an event, and keeps its element, letting go of the one two
    /// events before.
    #[cfg(test)]
    pub(crate) fn tell(&mut self, kind: EventKind, element: Option<Element>) {
        let to = element.as_ref().map(|element| format!("{:?}", element.0));
        self.told.push(Happened::new(kind, to));
        if self.elements.len() == 2 {
            self.elements.remove(0);
        }
        self.elements.extend(element);
    }
}

/// A presented name as the probe's record keeps it.
#[cfg(any(test, feature = "sim"))]
fn shown(name: &crate::features::announcement::Name) -> String {
    match (name.text(), name.phrase()) {
        (Some(text), _) => text.to_owned(),
        (None, phrase) => format!("{phrase:?}"),
    }
}
