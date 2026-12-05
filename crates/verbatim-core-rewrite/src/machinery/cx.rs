//! What a job holds: its way to Core's records, and its waits. Only a wait
//! lets anything else happen; every other call acts at once.

use std::cell::RefCell;
use std::fmt;
use std::panic::Location;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::task::{Context, Poll};
use std::time::Duration;

use verbatim_model::peer::batch::{Known, Subject};
use verbatim_model::peer::plan::{Prepared, of_event};
use verbatim_model::peer::step::{Heard, Read};
use verbatim_model::peer::{
    AfterKey, Answers, Asks, IdRef, NoAnswer, Node, PropertySet, Tell, Token,
};
use verbatim_model::request::FollowGroup;

use super::driver::Shared;
#[cfg(any(test, feature = "sim"))]
use super::links::Peer;
use super::queue::Waits;
use super::speech::{Marked, Speech};
use super::thing::Thing;
use super::tickets::Ticket;
use super::work::{Blocking, WorkDone};
use crate::core::Core;
use crate::features::Job;

/// Hands blocking work's ending to the job.
pub(crate) type Worked = Box<dyn FnOnce(Result<WorkDone, NoAnswer>)>;

/// What a job may read from Core's records.
#[cfg(not(feature = "sim"))]
pub trait Readable: Send + 'static {}
#[cfg(not(feature = "sim"))]
impl<T: Send + 'static> Readable for T {}

/// What a job may read from Core's records. The simulator compares its text
/// with that of what the same read finds later, since references cannot be
/// compared.
#[cfg(feature = "sim")]
pub trait Readable: fmt::Debug + Send + 'static {}
#[cfg(feature = "sim")]
impl<T: fmt::Debug + Send + 'static> Readable for T {}

/// A job's context, and the driver's own. They are on one thread and take
/// turns, and no code that has a context runs while the state is borrowed:
/// what is run then is `Send` or captures nothing, and a context is neither.
pub struct Cx {
    pub(super) shared: Rc<RefCell<Shared>>,
}

impl fmt::Debug for Cx {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Cx")
    }
}

/// The driver's answer to a wait.
struct Reply<T>(Receiver<T>);

impl<T> Future for Reply<T> {
    type Output = T;

    fn poll(self: Pin<&mut Self>, _context: &mut Context<'_>) -> Poll<T> {
        // A job whose driver let go of its answer is ended by the driver,
        // which never polls it again.
        self.0.try_recv().map_or(Poll::Pending, Poll::Ready)
    }
}

/// A result that is to come, whose ticket a record must take before the job
/// waits, so that the result's own job finds it there.
#[must_use = "dropping it cancels the result"]
pub struct Unkept<'a> {
    cx: Lent<'a>,
    ticket: Ticket,
}

/// A job's context, lent until this is dropped: without a `Drop`, the loan
/// would end at its last use, and a job could hold an [`Unkept`] as it waits.
struct Lent<'a>(&'a mut Cx);

impl Drop for Lent<'_> {
    fn drop(&mut self) {}
}

impl Unkept<'_> {
    /// Puts the ticket in a record. One that takes the place of another
    /// cancels it, as NVDA's `callLater` does not (`core.py`), so results that
    /// must all come need a place each.
    pub fn keep(self, keep: impl FnOnce(&mut Core, Ticket) + Send + 'static) {
        let Self { cx, ticket } = self;
        cx.0.with(true, |shared| keep(&mut shared.core, ticket));
    }
}

impl fmt::Debug for Unkept<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.ticket.fmt(formatter)
    }
}

/// Fails to compile unless the function `F` captures nothing.
const fn captures_nothing<F>() {
    assert!(size_of::<F>() == 0, "give the fact's name to `read_for`");
}

impl Cx {
    /// Runs `run` on the driver's state. A job that `acts` first has what it
    /// let go of ended.
    pub(super) fn with<T>(&self, acts: bool, run: impl FnOnce(&mut Shared) -> T) -> T {
        let mut shared = self.shared.borrow_mut();
        #[cfg(feature = "sim")]
        shared.count_call();
        if acts {
            shared.take_notices();
            #[cfg(feature = "sim")]
            shared.log_carried();
        }
        run(&mut shared)
    }

    /// Waits for what `begin` has the driver send.
    async fn wait<T>(&mut self, acts: bool, begin: impl FnOnce(&mut Shared, Sender<T>)) -> T {
        let (answer, answered) = channel();
        self.with(acts, |shared| begin(shared, answer));
        Reply(answered).await
    }

    /// Reads a fact of Core's records. `read` captures nothing. A job that
    /// reads the fact again after a wait gives the same function by name,
    /// since the simulator takes each closure written for another fact.
    #[track_caller]
    pub fn read<T: Readable, F: Fn(&Core) -> T + Copy + 'static>(&self, read: F) -> T {
        const { captures_nothing::<F>() }
        self.read_for(move |core, &()| read(core), ())
    }

    /// Reads the fact of Core's records that `of` names, as [`Cx::read`]
    /// does.
    #[track_caller]
    #[cfg_attr(
        not(feature = "sim"),
        expect(clippy::needless_pass_by_value, reason = "the simulator keeps it")
    )]
    pub fn read_for<A, T, F>(&self, read: F, of: A) -> T
    where
        A: fmt::Debug + Send + 'static,
        T: Readable,
        F: Fn(&Core, &A) -> T + Copy + 'static,
    {
        const { captures_nothing::<F>() }
        #[cfg(feature = "sim")]
        let at = Location::caller();
        self.with(false, |shared| {
            let found = read(&shared.core, &of);
            #[cfg(feature = "sim")]
            shared.keep_read(super::reads::Read::new(at, read, of));
            found
        })
    }

    /// Changes Core's records.
    pub fn change(&mut self, change: impl FnOnce(&mut Core) + Send + 'static) {
        self.with(true, |shared| change(&mut shared.core));
    }

    /// Speaks, unless there is nothing to say.
    pub fn say(&mut self, speech: impl Into<Speech>) {
        let speech = speech.into();
        self.with(true, |shared| {
            if !speech.is_empty() {
                shared.say(speech);
            }
        });
    }

    /// Speaks, and queues the job of each mark once speech reaches it.
    pub fn say_marked(&mut self, speech: Marked) -> Unkept<'_> {
        let ticket = self.with(true, |shared| shared.say_marked(speech));
        let cx = Lent(self);
        Unkept { cx, ticket }
    }

    /// Queues `job`.
    pub fn queue(&mut self, job: impl Into<Job>) {
        let job = job.into();
        self.with(true, |shared| shared.queue(job));
    }

    /// Sends the program the job's key, if the hook still holds it, with every
    /// key ahead of it and those behind it up to the next held one. A key its
    /// job does not send goes as the job ends.
    ///
    /// # Errors
    ///
    /// Only when the key will never reach the program. One already sent, late
    /// or by this job, and one never held are no failure.
    pub fn send_key(&mut self) -> Result<(), NoAnswer> {
        self.with(true, Shared::send_key)
    }

    /// Sends the job's key as [`Cx::send_key`] does, and asks what it did to
    /// `about`. An error says why there is no answer: nothing is asked of a key
    /// that was already sent or never held, since the question's starting point
    /// was then read too late.
    #[track_caller]
    pub fn send_key_then_ask(
        &mut self,
        about: impl Into<Thing>,
        question: AfterKey,
    ) -> impl Future<Output = Result<Answers, NoAnswer>> {
        let at = Location::caller();
        let about = about.into();
        self.wait(true, move |shared, answer| {
            shared.send_key_then_ask(at, about, question, answer);
        })
    }

    /// Has the supervisor run `peer`, unless Core wants it run already. Only a
    /// test or the simulator does: a question runs the reader it goes to.
    #[cfg(any(test, feature = "sim"))]
    pub fn serve(&mut self, peer: Peer) {
        self.with(true, |shared| shared.run_peer(peer));
    }

    /// Asks about `about`, and goes on. The outcome becomes the job that `then`
    /// gives, which reads Core's records itself: what `then` captures may be out
    /// of date by then.
    pub fn call<B, J>(
        &mut self,
        about: impl Into<Thing>,
        asked: B,
        then: impl FnOnce(Result<B::Answer, NoAnswer>) -> J + Send + 'static,
    ) -> Unkept<'_>
    where
        B: Asks + Send + 'static,
        J: Into<Job>,
    {
        let about = about.into();
        let then = move |outcome| then(outcome).into();
        let ticket = self.with(true, |shared| shared.call(about, asked.prepare(), then));
        let cx = Lent(self);
        Unkept { cx, ticket }
    }

    /// Watches `node` for the events of `group`, each of which becomes the job
    /// that `each` gives. The watch lasts until its ticket is dropped. When it
    /// ends before, as when the node is gone, that is logged, and nothing more
    /// comes.
    pub fn watch<J: Into<Job>>(
        &mut self,
        node: &IdRef<Node>,
        group: FollowGroup,
        each: impl Fn(Tell) -> J + Send + 'static,
    ) -> Unkept<'_> {
        let each = Box::new(move |tell| each(tell).into());
        let ticket = self.with(true, |shared| shared.watch(node, group, each));
        let cx = Lent(self);
        Unkept { cx, ticket }
    }

    /// Queues the job that `job` gives once `delay` has passed. `job` captures
    /// nothing, so the job reads what is true when it runs.
    pub fn due_in<J: Into<Job>>(&mut self, delay: Duration, job: fn() -> J) -> Unkept<'_> {
        let job = job().into();
        let ticket = self.with(true, |shared| shared.due_in(delay, job));
        let cx = Lent(self);
        Unkept { cx, ticket }
    }

    /// Asks about `about`, and waits for the answer: an error says why there is
    /// none.
    #[track_caller]
    pub fn ask<B: Asks + Send + 'static>(
        &mut self,
        about: impl Into<Thing>,
        asked: B,
    ) -> impl Future<Output = Result<B::Answer, NoAnswer>> {
        self.pose(Location::caller(), about.into(), asked.prepare())
    }

    /// Asks `asked` about `about` at the line of code `at`.
    fn pose<A: Send + 'static>(
        &mut self,
        at: &'static Location<'static>,
        about: Thing,
        asked: Prepared<A>,
    ) -> impl Future<Output = Result<A, NoAnswer>> {
        self.wait(true, move |shared, answer| {
            shared.ask_front(at, about, asked, answer, Waits::Answer);
        })
    }

    /// Reads an event's element, which the reader that told the event keeps as
    /// `token`, and its
    /// ancestors up to one of `until`, at most `depth` of them. Anything more is
    /// asked of the program's own node of it, which [`Cx::find_focus`] gives.
    #[track_caller]
    pub fn read_event<S: PropertySet>(
        &mut self,
        token: &IdRef<Token>,
        until: Vec<Known>,
        depth: u32,
    ) -> impl Future<Output = Result<Heard<S>, NoAnswer>> {
        let asked = of_event(token, until, depth);
        self.pose(Location::caller(), Thing::element(token), asked)
    }

    /// The program's node of a focus event's element, if its program reports that
    /// element as focused.
    ///
    /// # Errors
    ///
    /// A job that has not yet said the focus ends for `Left` and `NotResponding`.
    /// For any other failure it says it without a node.
    // TODO(port): find the element by its path first, and its nearest ancestor
    // found when it is not there, where review and navigation then start (ADR
    // 0001, "The outpost's own element"). Until then a focus has no node when its
    // program reports another element as focused, as Start's search results do, or
    // when the focus has moved on. It is said, but a text's line is not. Nor does
    // the reader check that the focused element is its own program's before it
    // reads more of it (ADR 0005, "Checking where a call landed"); the runtime id
    // of another's differs, so nothing is taken from it.
    #[track_caller]
    pub fn find_focus<H>(
        &mut self,
        heard: &Heard<H>,
    ) -> impl Future<Output = Result<IdRef<Node>, NoAnswer>> {
        let element = &heard.element;
        let read = Read::<()>::of(Subject::Focus).with_node();
        let focus = self.ask(&element.window, read);
        async move {
            let focus = focus.await?;
            match (&element.identity, &focus.identity) {
                (Some(event), Some(focused)) if event.is(focused) => Ok(focus.node),
                _ => Err(NoAnswer::NotThere),
            }
        }
    }

    /// Runs what waits in the queue, as NVDA's event pump does, before
    /// going on.
    #[track_caller]
    pub fn run_pending(&mut self) -> impl Future<Output = ()> {
        let at = Location::caller();
        self.wait(false, move |shared, answer| shared.pause_front(at, answer))
    }

    /// Waits for blocking work of Core's own side: an error says that it
    /// failed, that it had not started in time, or that the user left what it
    /// was about.
    #[track_caller]
    pub fn blocking<W: Blocking>(
        &mut self,
        work: W,
    ) -> impl Future<Output = Result<W::Done, NoAnswer>> {
        let at = Location::caller();
        let work = work.work();
        self.wait(true, move |shared, answer| {
            let deliver: Worked = Box::new(move |outcome| {
                let outcome = outcome.and_then(|done| match done {
                    WorkDone::Failed => Err(NoAnswer::Failed),
                    done => W::done(done).ok_or(NoAnswer::Malformed),
                });
                let _ = answer.send(outcome);
            });
            shared.begin_work(at, work, deliver);
        })
    }
}
