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

#[cfg(test)]
use verbatim_model::objects::FollowGroup;
use verbatim_protocol::cause::Cause;
#[cfg(test)]
use verbatim_protocol::peer::OutpostTell;
use verbatim_protocol::peer::plan::{Prepared, of_event, of_token};
use verbatim_protocol::peer::step::{Found, Heard, Step};
use verbatim_protocol::peer::walk::WalkStop;
use verbatim_protocol::peer::{
    Answers, Asks, NodeApi, NodeRef, NotRead, PropertySet, StepFailed, Subject, Time, Unanswered,
};

use verbatim_settings::dialog::{FromDialog, PageId};

use super::as_of::{AsOf, JudgesIs, JudgesStill};
use super::commands::{Chord, Emulated};
use super::control::{ControlRef, NodePlan};
use super::drain::{Drain, drain_unsorted};
use super::event::EventElement;
use super::events::Nesting;
use super::failure::{KeyEffect, NeverSent, WorkFailed};
use super::focus::{AncestorNode, FocusCommit, FocusHandle, FocusNode};
use super::kinds::Kind;
#[cfg(any(test, feature = "sim"))]
use super::links::Peer;
use super::queue::last_focus::{JoinRule, Joining, QueuedObject};
use super::queue::{Arrival, Awaiting, Jobs, Pause, SharedTurn, Waits};
use super::reducer::runner::WaitsFor;
use super::reducer::{Decision, Effect, Shared};
use super::speech::{Marked, Speech};
use super::thing::Thing;
use super::tickets::Ticket;
use super::work::{Blocking, WorkDone};
use crate::core::Core;
use crate::features::{FocusSlot, Job};

/// Hands blocking work's ending to the job.
pub(crate) type Worked = Box<dyn FnOnce(Result<WorkDone, WorkFailed>)>;

/// What a job may read from Core's records.
#[cfg(not(feature = "sim"))]
pub trait Readable: Send + 'static {}
#[cfg(not(feature = "sim"))]
impl<T: Send + 'static> Readable for T {}

/// What a job may read from Core's records. The world-change check compares its text
/// with that of what the same read finds later, since references cannot be
/// compared.
#[cfg(feature = "sim")]
pub trait Readable: fmt::Debug + Send + 'static {}
#[cfg(feature = "sim")]
impl<T: fmt::Debug + Send + 'static> Readable for T {}

/// A job's context. The job and the reducer are on one thread and take
/// turns, and no code that has a context runs while the state is borrowed:
/// what is run then is `Send` or captures nothing, and a context is neither.
pub struct Cx {
    pub(super) shared: Rc<RefCell<Shared>>,
    /// The job's own turn, on which its calls act.
    turn: SharedTurn,
    /// The events the job runs, nested in one another.
    pub(super) nesting: Nesting,
}

impl fmt::Debug for Cx {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Cx")
    }
}

/// The reducer's answer to a wait.
struct Reply<T>(Receiver<T>);

impl<T> Future for Reply<T> {
    type Output = T;

    fn poll(self: Pin<&mut Self>, _context: &mut Context<'_>) -> Poll<T> {
        // A job whose reducer let go of its answer is ended by the reducer,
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

/// A result about the focus that is to come, whose ticket only the focus's
/// record can take, before the job waits.
#[must_use = "dropping it cancels the result"]
pub struct UnkeptFocus<'a> {
    cx: Lent<'a>,
    ticket: Ticket,
    of: FocusCommit,
}

impl UnkeptFocus<'_> {
    /// Puts the ticket in `slot` of the committed focus, in place of any
    /// there, if the focus asked about is still the one committed. Otherwise
    /// the result is cancelled, and that is logged: the user has left the
    /// control it was about, as NVDA's `_fakeFocus` finds
    /// (`IAccessibleHandler/__init__.py` 988 to 994).
    pub fn keep_for(self, slot: FocusSlot) {
        let Self { cx, ticket, of } = self;
        cx.0.with_turn(true, |shared, turn| {
            let trace = turn.borrow().trace();
            shared.keep_for(trace, &of, slot, ticket);
        });
    }
}

/// What lets a kept fact's owner judge it: made only here, so only
/// [`Cx::is`] and [`Cx::still`] ask an owner, as reads the world-change
/// check records.
#[derive(Debug)]
pub struct Judging(());

/// A kept fact, and where it was judged, as a recorded read's key.
type JudgedAt<K> = (&'static Location<'static>, K);

impl fmt::Debug for UnkeptFocus<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.ticket.fmt(formatter)
    }
}

/// Fails to compile unless the function `F` captures nothing.
const fn captures_nothing<F>() {
    assert!(size_of::<F>() == 0, "give the fact's name to `read_for`");
}

impl Cx {
    /// Drains the MSAA events Core has heard and no drain has taken, and,
    /// with [`Drain::Flush`], runs what waits in the queue, as NVDA's
    /// `processPendingEvents` does, before going on.
    #[track_caller]
    pub fn drain(&mut self, drain: Drain<'_>) -> impl Future<Output = ()> {
        let at = std::panic::Location::caller();
        let flush = matches!(drain, Drain::Flush(_));
        async move {
            drain_unsorted(self).await;
            if flush {
                self.wait(false, move |_shared, turn, answer| {
                    turn.borrow_mut().pause(at, Pause::Round, answer);
                })
                .await;
            }
        }
    }

    /// A job's context on `shared`, its turn `turn`.
    pub(super) fn new(shared: Rc<RefCell<Shared>>, turn: SharedTurn) -> Self {
        Self {
            shared,
            turn,
            nesting: Nesting::default(),
        }
    }

    /// Runs `run` on the reducer's state. A job that `acts` first has what it
    /// let go of ended.
    pub(super) fn with<T>(&self, acts: bool, run: impl FnOnce(&mut Shared) -> T) -> T {
        self.with_turn(acts, |shared, _turn| run(shared))
    }

    /// Reads the queue's jobs: what waits, which a job's next step may turn
    /// on. They are no record of Core's, so the world-change check takes no
    /// read of them.
    pub(crate) fn queued<T>(&self, read: impl FnOnce(&Jobs) -> T) -> T {
        self.with(false, |shared| read(&shared.jobs))
    }

    /// Runs `run` on the reducer's state and the job's own turn, as
    /// [`Cx::with`] does.
    pub(super) fn with_turn<T>(
        &self,
        acts: bool,
        run: impl FnOnce(&mut Shared, &SharedTurn) -> T,
    ) -> T {
        let mut shared = self.shared.borrow_mut();
        #[cfg(feature = "sim")]
        shared.count_call();
        if acts {
            shared.take_notices();
            #[cfg(feature = "sim")]
            shared.log_carried(&mut self.turn.borrow_mut());
        }
        run(&mut shared, &self.turn)
    }

    /// Logs `decision` on the job's trace, as an act of the job's.
    pub(in crate::machinery) fn log(&self, decision: Decision) {
        self.with_turn(true, |shared, turn| {
            shared.log_of(turn.borrow().trace(), decision);
        });
    }

    /// Logs `decision` on the job's trace, without acting.
    pub(in crate::machinery) fn note(&self, decision: Decision) {
        self.with_turn(false, |shared, turn| {
            shared.log_of(turn.borrow().trace(), decision);
        });
    }

    /// Waits for what `begin` has the reducer send.
    pub(super) async fn wait<T>(
        &mut self,
        acts: bool,
        begin: impl FnOnce(&mut Shared, &SharedTurn, Sender<T>),
    ) -> T {
        let (answer, answered) = channel();
        self.with_turn(acts, |shared, turn| begin(shared, turn, answer));
        Reply(answered).await
    }

    /// Reads a fact of Core's records. `read` captures nothing. A job that
    /// reads the fact again after a wait gives the same function by name,
    /// since the world-change check takes each closure written for another fact.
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
        expect(
            clippy::needless_pass_by_value,
            reason = "the world-change check keeps it"
        )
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
        self.with_turn(false, |shared, turn| {
            let found = read(&shared.core, &of);
            #[cfg(feature = "sim")]
            turn.borrow_mut()
                .run
                .reads
                .made(super::reads::Read::new(at, read, of));
            #[cfg(not(feature = "sim"))]
            let _ = turn;
            found
        })
    }

    /// Whether `kept` is its owner's current value, NVDA's `==` with the
    /// object it names now, such as `obj == api.getFocusObject()`
    /// (`NVDAObjects/__init__.py` 397 to 411): it holds again once the same
    /// object is written again. Asked of the owner now, and recorded as a
    /// read keyed by its call, so that a job that acts on the answer after
    /// a wait without asking again is logged.
    #[track_caller]
    pub fn is<O, T>(&self, kept: &AsOf<O, T>) -> bool
    where
        O: JudgesIs<T> + 'static,
        T: Clone + Send + 'static,
    {
        let at = Location::caller();
        self.read_for(
            |core, (_, kept): &JudgedAt<AsOf<O, T>>| O::record(core).is(kept, &Judging(())),
            (at, kept.clone()),
        )
    }

    /// Whether `kept`'s owner has written nothing since `kept` was handed
    /// out: for a value that means something only in the version it came
    /// from, such as a place in one commit's ancestry. Asked and recorded as
    /// [`Cx::is`] is. It says nothing of the value's own lifetime: a focus
    /// detached since is still of its commit, though the reader of its node
    /// has ended.
    #[track_caller]
    pub fn still<O, T>(&self, kept: &AsOf<O, T>) -> bool
    where
        O: JudgesStill<T> + 'static,
        T: Clone + Send + 'static,
    {
        let at = Location::caller();
        self.read_for(
            |core, (_, kept): &JudgedAt<AsOf<O, T>>| O::record(core).still(kept, &Judging(())),
            (at, kept.clone()),
        )
    }

    /// Decides from the fact of Core's records that `of` names, at the job's
    /// first turn, before any wait: what it gives is the job's own input from
    /// then on, as its entry's data is, so the world-change check
    /// does not log it (ADR 0007, "The rewrite", "How a feature's control flow is written"). A decision after a wait is a defect.
    #[track_caller]
    pub fn decide<A, T, F>(&self, read: F, of: &A) -> T
    where
        T: Readable,
        F: Fn(&Core, &A) -> T + Copy + 'static,
    {
        const { captures_nothing::<F>() }
        #[cfg(feature = "sim")]
        let at = Location::caller();
        self.with_turn(false, |shared, turn| {
            #[cfg(feature = "sim")]
            shared.check_decided(&turn.borrow(), at);
            #[cfg(not(feature = "sim"))]
            let _ = turn;
            read(&shared.core, of)
        })
    }

    /// What became of the job's key, `None` if the hook held none. Only a
    /// test or a replay asks: a job learns it as it sends the key.
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub fn key_state(&self) -> Option<crate::KeyState> {
        self.with_turn(false, |shared, turn| {
            Some(shared.core.keys().state(turn.borrow().key()?))
        })
    }

    /// What began the running job's trace.
    #[must_use]
    pub fn cause(&self) -> Cause {
        self.turn.borrow().cause
    }

    /// Changes Core's records.
    pub fn change(&mut self, change: impl FnOnce(&mut Core) + Send + 'static) {
        self.with(true, |shared| change(&mut shared.core));
    }

    /// Speaks, unless there is nothing to say.
    pub fn say(&mut self, speech: impl Into<Speech>) {
        let speech = speech.into();
        self.with_turn(true, |shared, turn| {
            if !speech.is_empty() {
                shared.say(&turn.borrow(), speech);
            }
        });
    }

    /// What the job says from now on belongs to the newest key that went to
    /// the application and is no modifier, whose effect the answer it was just
    /// given may show: a change that only this read saw is then not lost to
    /// that key's cut, while a modifier alone, which changes nothing, still
    /// cuts it, and so does a key the application has not had
    /// (`docs/parity/text.md`, "Speech cut off by a modifier"). Called in the
    /// step that got the answer, before any other wait.
    pub(crate) fn saw_later_keys(&mut self) {
        self.with_turn(true, |shared, turn| {
            let newest = shared.core.keys.newest_sent();
            let mut turn = turn.borrow_mut();
            turn.latest_key = turn.latest_key.max(newest);
        });
    }

    /// Opens Verbatim's menu, as NVDA's `gui.showGui` does
    /// (`gui/__init__.py` 202 to 207, 939 to 940).
    pub fn show_menu(&mut self) {
        self.with(true, |shared| shared.effects.push(Effect::ShowMenu));
    }

    /// Opens the window of settings that `page` names, as NVDA's `popupSettingsDialog`
    /// does (`gui/__init__.py` 265 to 281).
    pub fn open_settings(&mut self, page: PageId) {
        self.with_turn(true, |shared, turn| {
            let trace = turn.borrow().trace();
            shared.dialog_said(trace, FromDialog::Open { page });
        });
    }

    /// Speaks the announcement of the committed focus `focus`, unless there
    /// is nothing to say: speech the next commit drops as stale once `focus` is
    /// neither the focus nor one of its ancestors, as NVDA's
    /// `FocusLossCancellableSpeechCommand` (`eventHandler.py` 186 to 309).
    /// Speech about a control already stale by that test is dropped here,
    /// and logged, where NVDA's manager drops an utterance whose command is
    /// cancelled as it reaches it (`speech/manager.py` 501). With the setting
    /// `drop_stale_focus_speech` off, neither is dropped.
    pub fn say_about(&mut self, focus: &FocusHandle, speech: impl Into<Speech>) {
        let speech = speech.into();
        self.with_turn(true, |shared, turn| {
            if !speech.is_empty() {
                shared.say_about(&turn.borrow(), focus, speech);
            }
        });
    }

    /// Speaks `speech` about the ancestor `ancestor` of the focus, as
    /// [`Cx::say_about`] speaks about the focus: dropped as stale by a later
    /// commit whose ancestry no longer holds it.
    pub fn say_about_ancestor(&mut self, ancestor: &AncestorNode, speech: impl Into<Speech>) {
        let speech = speech.into();
        self.with_turn(true, |shared, turn| {
            if !speech.is_empty() {
                shared.say_about_ancestor(&turn.borrow(), ancestor, speech);
            }
        });
    }

    /// Stops all speech, and say-all, NVDA's `speech.cancelSpeech()`
    /// (`speech/speech.py` 217 to 233).
    pub fn stop_all_speech(&mut self) {
        self.with(true, Shared::stop_all_speech);
    }

    /// Speaks, and queues the job of each mark once speech reaches it.
    pub fn say_marked(&mut self, speech: Marked) -> Unkept<'_> {
        let ticket = self.with_turn(true, |shared, turn| {
            shared.say_marked(&turn.borrow(), speech)
        });
        let cx = Lent(self);
        Unkept { cx, ticket }
    }

    /// Queues `job`, on the running job's trace.
    pub fn queue(&mut self, job: impl Into<Job>) {
        let job = job.into();
        self.with_turn(true, |shared, turn| {
            let cause = turn.borrow().cause;
            shared.arrive(Arrival {
                kind: Kind::Other,
                job,
                awaits: Awaiting::Nothing,
                cause,
            });
        });
    }

    /// Sends the program the job's key, if the hook still holds it, with every
    /// key ahead of it and those behind it up to the next held one. A key its
    /// job does not send goes as the job ends.
    ///
    /// # Errors
    ///
    /// Only when the key will never reach the program. One already sent, late
    /// or by this job, and one never held are no failure.
    pub fn send_key(&mut self) -> Result<(), NeverSent> {
        self.with_turn(true, |shared, turn| shared.send_key(turn.borrow().key()))
    }

    /// Has the program sent `chord`, as NVDA's `gesture.send()` of a gesture
    /// it made: the job's own key first, if the hook holds it, then the
    /// chord, ahead of every key the hook still holds behind it, through
    /// Core's unsent keys, the one sender of keys.
    ///
    /// # Errors
    ///
    /// Only when the chord will never reach the program: the job's key was
    /// dropped with the other unsent keys.
    // TODO(port): also when the input desktop is not the user's, once Core
    // is told of the secure desktop.
    pub fn press(&mut self, chord: Chord) -> Result<(), NeverSent> {
        self.with_turn(true, |shared, turn| {
            shared.press(turn.borrow().key(), chord)
        })
    }

    /// Runs a user's map entry's emulation: what its gesture resolves to now
    /// is queued, or its chord sent through [`Cx::press`] when it resolves
    /// to no command, as NVDA's `emulateGesture` (`inputCore.py` 767 to 781).
    ///
    /// # Errors
    ///
    /// As [`Cx::press`], when the chord is sent.
    pub(in crate::machinery) fn emulate(&mut self, emulated: &Emulated) -> Result<(), NeverSent> {
        self.with_turn(true, |shared, turn| {
            let turn = turn.borrow();
            shared.emulate((turn.key(), turn.cause), emulated)
        })
    }

    /// Sends the job's key for a caret key's wait, as NVDA's
    /// `_caretMovementScriptHelper` sends it before `_hasCaretMoved`
    /// (`editableText.py` 181 to 192).
    ///
    /// # Errors
    ///
    /// Why the key's effect is not to be waited for: the hook had sent it
    /// already, as its 150 ms release does, so the starting read came too
    /// late, or it will never be sent.
    pub fn send_caret_key(&mut self) -> Result<(), KeyEffect> {
        self.with_turn(true, Shared::send_caret_key)
    }

    /// Asks `question` of the focus for one pass of a caret key's wait: a
    /// command that joins while it is out ends it at once, as the next pass
    /// would end the wait.
    #[track_caller]
    pub(crate) fn caret_pass(
        &mut self,
        question: NodePlan,
    ) -> impl Future<Output = Result<Answers, KeyEffect>> {
        let at = Location::caller();
        let (about, question) = question.prepare();
        self.wait(true, move |shared, turn, answer| {
            shared.caret_pass(turn, at, about, question, answer);
        })
    }

    /// Has Core's shell run `peer`, unless Core wants it run already. Only a
    /// test or a replay does: a question runs the reader it goes to.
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
        then: impl FnOnce(Result<B::Answer, B::Failure>) -> J + Send + 'static,
    ) -> Unkept<'_>
    where
        B: Asks + Send + 'static,
        J: Into<Job>,
    {
        let about = about.into();
        let then = move |outcome| then(outcome).into();
        let ticket = self.with_turn(true, |shared, turn| {
            let trace = turn.borrow().trace();
            shared.call(trace, about, asked.prepare(), then)
        });
        let cx = Lent(self);
        Unkept { cx, ticket }
    }

    /// Asks the focus `of` the steps that `ask` adds, and goes on. The outcome
    /// becomes the job that `then` gives, from it and what `ask` gave, such as
    /// the steps' handles. Only [`UnkeptFocus::keep_for`] keeps its ticket, so
    /// that the next commit of another control drops it and its job.
    ///
    /// # Errors
    ///
    /// Why `ask` could add no step, and nothing is asked.
    pub fn call_focus<A: Send + 'static, J: Into<Job>>(
        &mut self,
        of: &FocusNode,
        ask: impl FnOnce(&mut NodePlan) -> Result<A, StepFailed>,
        then: impl FnOnce(A, Result<Answers, Unanswered>) -> J + Send + 'static,
    ) -> Result<UnkeptFocus<'_>, StepFailed> {
        let mut plan = of.plan();
        let steps = ask(&mut plan)?;
        let (about, asked) = plan.prepare();
        let then = move |outcome| then(steps, outcome).into();
        let ticket = self.with_turn(true, |shared, turn| {
            let trace = turn.borrow().trace();
            shared.call(trace, about, asked, then)
        });
        let cx = Lent(self);
        let of = of.commit();
        Ok(UnkeptFocus { cx, ticket, of })
    }

    /// Watches `node` for the events of `group`, each of which becomes the job
    /// that `each` gives. The watch lasts until its ticket is dropped. When it
    /// ends before, as when the node is gone, that is logged, and nothing more
    /// comes. Only the focus's commit watches in the product, by data
    /// ([`Watcher`](super::links::Watcher)): a test watches with this, by a
    /// closure, which no saved form holds.
    #[cfg(test)]
    pub fn watch<J: Into<Job>>(
        &mut self,
        node: &NodeRef,
        group: FollowGroup,
        each: impl Fn(OutpostTell) -> J + Send + 'static,
    ) -> Unkept<'_> {
        let each = super::links::Watcher::Test(Box::new(move |tell| Some(each(tell).into())));
        let ticket = self.with_turn(true, |shared, turn| {
            let trace = turn.borrow().trace();
            shared.watch(trace, node, group, each)
        });
        let cx = Lent(self);
        Unkept { cx, ticket }
    }

    /// The job's own clock, NVDA's `time.time()`: the time stamped on the
    /// input whose step resumed the job, the same however often it is read
    /// in one turn. It is not a read the world-change check logs, as the
    /// step, not Core's records, gives it.
    #[must_use]
    pub fn now(&self) -> Time {
        self.with(false, |shared| shared.core.now)
    }

    /// Sleeps for `delay`, NVDA's `time.sleep` on its main thread: the job
    /// keeps the front, so nothing else of the queue runs, while the reducer
    /// goes on taking inputs; its timer's firing wakes it, and Core's shell
    /// times that on a high-resolution timer. It ends the job's chain of
    /// requests, as another kind of wait does.
    #[track_caller]
    pub fn sleep(&mut self, delay: Duration) -> impl Future<Output = ()> {
        let at = Location::caller();
        self.wait(false, move |shared, turn, wake| {
            shared.sleep(turn, at, delay, wake);
        })
    }

    /// Runs the job that `job` gives once `delay` has passed, at the next
    /// point where no job runs, ahead of every waiting entry, as NVDA's
    /// `wx.CallLater`; [`Cx::queue_after`] queues it behind them instead, as
    /// `core.callLater`. `job` captures nothing, so the job reads what is
    /// true when it runs; nothing cancels it, as the direct table owns its
    /// timer.
    pub fn run_ahead_after<J: Into<Job>>(&mut self, delay: Duration, job: fn() -> J) {
        let job = job().into();
        self.with_turn(true, |shared, turn| {
            let trace = turn.borrow().trace();
            shared.run_ahead_after(trace, delay, job);
        });
    }

    /// Queues the job that `job` gives once `delay` has passed. `job` captures
    /// nothing, so the job reads what is true when it runs.
    pub fn queue_after<J: Into<Job>>(&mut self, delay: Duration, job: fn() -> J) -> Unkept<'_> {
        let job = job().into();
        let ticket = self.with_turn(true, |shared, turn| {
            let trace = turn.borrow().trace();
            shared.queue_after(trace, delay, job)
        });
        let cx = Lent(self);
        Unkept { cx, ticket }
    }

    /// Queues the job that `job` gives once `delay` has passed, as
    /// [`Cx::queue_after`] does, about the commit `of`: only
    /// [`UnkeptFocus::keep_for`] keeps its ticket, so that the next commit
    /// drops it and its job.
    pub fn queue_after_focus<J: Into<Job>>(
        &mut self,
        delay: Duration,
        of: FocusCommit,
        job: fn() -> J,
    ) -> UnkeptFocus<'_> {
        let job = job().into();
        let ticket = self.with_turn(true, |shared, turn| {
            let trace = turn.borrow().trace();
            shared.queue_after(trace, delay, job)
        });
        let cx = Lent(self);
        UnkeptFocus { cx, ticket, of }
    }

    /// Asks about `about`, and waits for the answer: an error says why there is
    /// none.
    #[track_caller]
    pub fn ask<B: Asks + Send + 'static>(
        &mut self,
        about: impl Into<Thing>,
        asked: B,
    ) -> impl Future<Output = Result<B::Answer, B::Failure>> {
        self.pose(Location::caller(), about.into(), asked.prepare())
    }

    /// Asks the node `asked` is about, and waits for the answer: an error says
    /// why there is none, "not there", unsent, once the node's reader has ended.
    #[track_caller]
    pub fn ask_node(
        &mut self,
        asked: NodePlan,
    ) -> impl Future<Output = Result<Answers, Unanswered>> {
        let (about, asked) = asked.prepare();
        self.pose(Location::caller(), about, asked)
    }

    /// Asks one step of the focus, such as the read of a property, and waits
    /// for what it answers.
    #[track_caller]
    pub(crate) fn one<S: Step + Send + 'static>(
        &mut self,
        focus: &FocusNode,
        step: impl FnOnce(Subject<NodeRef>) -> S,
    ) -> impl Future<Output = Result<S::Answer, NotRead>> {
        self.one_of(focus.control(), step)
    }

    /// As [`Self::one`], of any `control` the machinery holds.
    #[track_caller]
    pub(in crate::machinery) fn one_of<S: Step + Send + 'static>(
        &mut self,
        control: &ControlRef,
        step: impl FnOnce(Subject<NodeRef>) -> S,
    ) -> impl Future<Output = Result<S::Answer, NotRead>> {
        let node = control.node();
        self.ask(node, step(Subject::from(node)))
    }

    /// Asks the machinery's own request about `about`.
    #[track_caller]
    pub(in crate::machinery) fn ask_prepared<A: Send + 'static, F>(
        &mut self,
        about: Thing,
        asked: Prepared<A, F>,
    ) -> impl Future<Output = Result<A, F>>
    where
        F: From<Unanswered> + Send + 'static,
    {
        self.pose(Location::caller(), about, asked)
    }

    /// Asks `asked` about `about` at the line of code `at`.
    fn pose<A: Send + 'static, F: From<Unanswered> + Send + 'static>(
        &mut self,
        at: &'static Location<'static>,
        about: Thing,
        asked: Prepared<A, F>,
    ) -> impl Future<Output = Result<A, F>> {
        self.wait(true, move |shared, turn, answer| {
            let waits: WaitsFor<F> = (|number, began| Waits::Answer { number, began }, || None);
            shared.ask_front(turn, at, about, asked, answer, waits);
        })
    }

    /// Reads an event's element, of set `S`, and its parent, of set `P`, `None`
    /// when it was not read.
    #[track_caller]
    pub fn read_event<S: PropertySet, P: PropertySet>(
        &mut self,
        element: &EventElement,
    ) -> impl Future<Output = Result<(Found<S, NodeApi>, Option<P>), NotRead>> {
        let token = element.token();
        self.pose(Location::caller(), Thing::element(token), of_token(token))
    }

    /// Reads a focus event's element, of set `S`, and its ancestors, of set
    /// `A`, ended as `stop` says.
    #[track_caller]
    pub(super) fn read_focus_event<S: PropertySet, A: PropertySet>(
        &mut self,
        element: &EventElement,
        stop: WalkStop,
    ) -> impl Future<Output = Result<Heard<S, A>, NotRead>> {
        let token = element.token();
        let asked = of_event(token, stop);
        self.pose(Location::caller(), Thing::element(token), asked)
    }

    /// Queues `object`, of `node`, as a focus and makes it the last queued
    /// focus, as NVDA's `queueEvent("gainFocus", ...)` outside a drain, with
    /// no test against a focus queued meanwhile ([`JoinRule::Unjudged`]). The
    /// caller read `object`, and decided from that read that it is a focus.
    ///
    /// The native lists use it first among features, for a group, whose
    /// focus Windows tells of its list (`sysListView32.py` 270).
    pub(crate) fn queue_focus(&mut self, object: QueuedObject, node: NodeRef) {
        self.queue_focus_by(JoinRule::Unjudged, object, node);
    }

    /// The same, joining by `rule`.
    pub(super) fn queue_focus_by(&mut self, rule: JoinRule, object: QueuedObject, node: NodeRef) {
        let joined = self.with_turn(true, |shared, turn| {
            let cause = turn.borrow().cause;
            let joining = Joining::Drawn {
                rule,
                object,
                node,
                event: None,
            };
            shared.join_focus(joining, cause)
        });
        if let Err(why) = joined {
            self.note(why);
        }
    }

    /// Hands the reducer what a drain chose, which it joins with its kind.
    pub(super) fn queued_event(&mut self, drained: super::drain::Drained) {
        self.with(true, |shared| shared.drained(drained));
    }

    /// Carries the job's chain of requests on from `start`, a drain's own
    /// start, after a wait of the drain's that ended it: the job goes on in
    /// the drain's chain, as NVDA's watchdog counts from
    /// `processPendingEvents` (`api.py` 388). The focus job begins a second
    /// chain so for the focus's own event, once it read a dialog's text.
    pub(super) fn chain_from(&mut self, start: Time) {
        self.with_turn(false, |_shared, turn| {
            let mut turn = turn.borrow_mut();
            if let Waits::Nothing { chain } = &mut turn.run.waits {
                *chain = Some(start);
            }
        });
    }

    /// Runs the waiting items of the watch `of` that were queued before this
    /// call, in their order, and nothing else: the narrow ordering rule's
    /// pump, which only the focus job makes (ADR 0003, "The narrow ordering
    /// rule").
    #[track_caller]
    pub(in crate::machinery) fn run_watch_pending(
        &mut self,
        of: super::focus::WatchPump,
    ) -> impl Future<Output = ()> {
        let at = Location::caller();
        self.wait(false, move |_shared, turn, answer| {
            turn.borrow_mut().pause(at, Pause::Of(of), answer);
        })
    }

    /// Waits for blocking work of Core's own side: an error says that it
    /// failed, that it had not started in time, or that the user left what it
    /// was about.
    #[track_caller]
    pub fn blocking<W: Blocking>(
        &mut self,
        work: W,
    ) -> impl Future<Output = Result<W::Done, WorkFailed>> {
        let at = Location::caller();
        let work = work.work();
        self.wait(true, move |shared, turn, answer| {
            let deliver: Worked = Box::new(move |outcome| {
                let outcome = outcome.and_then(|done| match done {
                    WorkDone::Failed => Err(WorkFailed::Failed),
                    WorkDone::NotBuilt => Err(WorkFailed::NotBuilt),
                    done @ (WorkDone::Read(_)
                    | WorkDone::Written(())
                    | WorkDone::Opened(())
                    | WorkDone::Foreground(_)
                    | WorkDone::KeyState(_)
                    | WorkDone::Hung(_)
                    | WorkDone::Pointer(_)
                    | WorkDone::Acceptance(_)
                    | WorkDone::FocusWindow(_)) => W::done(done).ok_or(WorkFailed::Malformed),
                });
                let _ = answer.send(outcome);
            });
            shared.begin_work(turn, at, work, deliver);
        })
    }
}
