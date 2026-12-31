//! What Windows' callbacks give a reader's root: the UI Automation handlers
//! its registration thread registers ([`Registering`]) and the `WinEvent`
//! hooks of its hook thread, each building what it heard with the shared
//! builder and routing (`verbatim_reader_rules::registration`,
//! `verbatim_reader_rules::event`) and handing it to the root's
//! inbox.
//!
//! A callback stamps what Windows says now and sends it. A hook's alone decides
//! anything: it drops a `WinEvent` that NVDA's callback drops, by the refusals its
//! thread holds, so that a flood of refused ones costs the root nothing. Each UI Automation handler runs on a thread of the apartment over
//! [`CallbackCalls`], which has its event's cache and Windows' own facts
//! and no call into an application; the hook thread runs over [`System`].
//! A panic in a UI Automation handler is caught
//! by the handler (`verbatim_uia`'s `com::guarded`), and one in the
//! `WinEvent` procedure by it (`verbatim_ia2::sink_hook`): each logs it and
//! drops the event. A panic in an item of the registration thread's is
//! caught there: the registrations are kept unclosed from then on, the
//! thread makes only releases, and the main thread is told, which ends the
//! reader (`books/dev/src/explanation/design/containment.md`, "A panic in a
//! reader").

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::num::NonZeroU64;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc;

use crate::Charge;
use crate::{CallbackCalls, Live, System};
use verbatim_ia2::event_clock;
use verbatim_ia2::sink_hook::HookThread;
use verbatim_log::{self as log, Category};
use verbatim_model::{Origin, Tenths};
use verbatim_process::panics::catching;
use verbatim_protocol::peer::EventKind;
use verbatim_reader_rules::callbacks::{self, Callbacks, HookCallbacks, Refusing};
use verbatim_reader_rules::event::{EventTraces, Listened};
use verbatim_reader_rules::job::{Catch, Unwound};
use verbatim_reader_rules::registration::{Asked, Of, Registers, Registrar, Serving};
use verbatim_reader_rules::saved::{Saved, Unsaved};
use verbatim_reader_rules::shell::Item;
use verbatim_reader_rules::win_event::{HookRefusals, set_hooks};
use verbatim_recording::line::{Apartment, Json, PartName};
use verbatim_recording::recorder::{Carrier, Parts as _, Recorder, carrier};
use verbatim_win32::calls;
use verbatim_win32::threads::{MayBlock, Mta};
use verbatim_windows_calls::api::{
    EventNumbers, Hands, LiveTurns, MsaaCallback, OutsideCall, Over, Recorded, Refusal, Stamped,
    Turn, UiaSink, UntilDropped, WinEventApi, WinEventSink,
};

use crate::reader::platform::{Element, WinApis};
use crate::reader::worker::InTurn;

/// Where callbacks hand what they heard, `D`: the root's inbox.
pub type Deliver<D> = Arc<dyn Fn(D) + Send + Sync>;

/// What every callback of a process shares: where it hands what it heard,
/// the reader's own kind of delivery, and the recorder.
pub struct Hearing<D> {
    deliver: Deliver<D>,
    /// The traces its events begin, one count for every callback.
    traces: Arc<EventTraces>,
    /// The process's recorder, which each callback's calls are recorded to.
    recorder: &'static Recorder,
}

impl<D> Clone for Hearing<D> {
    fn clone(&self) -> Self {
        Self {
            deliver: Arc::clone(&self.deliver),
            traces: Arc::clone(&self.traces),
            recorder: self.recorder,
        }
    }
}

impl<D> std::fmt::Debug for Hearing<D> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Hearing").finish_non_exhaustive()
    }
}

impl<D> Hearing<D> {
    /// Callbacks handing what they hear to `deliver`, each event a trace of
    /// `origin`'s, their calls recorded to `recorder`.
    #[must_use]
    pub fn new(deliver: Deliver<D>, origin: Origin, recorder: &'static Recorder) -> Self {
        Self {
            deliver,
            traces: Arc::new(EventTraces::new(origin)),
            recorder,
        }
    }

    /// The count its events are numbered from, which each of its sinks
    /// takes.
    fn numbers(&self) -> Arc<EventNumbers> {
        self.traces.numbers()
    }

    /// The process's recorder.
    pub(crate) const fn recorder(&self) -> &'static Recorder {
        self.recorder
    }

    /// Hands `delivered` to the root.
    pub fn deliver(&self, delivered: D) {
        (self.deliver)(delivered);
    }
}

/// Marks this thread as one that releases no COM object of an
/// application's (`verbatim_win32::calls::forbid_com`): a reader's main
/// thread, which holds no API that makes a counted call, and its hook
/// thread, whose gate refuses every counted call (`crate::Charge`).
pub fn forbid_com() {
    calls::forbid_com();
}

/// The callbacks of one handler, which hears events of `kind`, on UI
/// Automation's threads: each reads over an API made for the call, which
/// holds only the thread's proof of the apartment.
struct HandlerCallbacks<D> {
    hearing: Hearing<D>,
    /// What a test's fault selects.
    #[cfg(test)]
    kind: EventKind,
}

impl<D> Callbacks<D> for HandlerCallbacks<D> {
    type Api = Recorded<CallbackCalls>;

    fn traces(&self) -> &EventTraces {
        &self.hearing.traces
    }

    fn reading<T>(&self, read: impl FnOnce(&mut Self::Api) -> T) -> Result<T, Refusal> {
        #[cfg(test)]
        assert!(
            !verbatim_faults::hit(verbatim_faults::Fault::UiaCallbackPanics, &self.kind),
            "a UI Automation callback panics at its fault point"
        );
        let mta = match Mta::join() {
            Ok(mta) => mta,
            Err(error) => {
                log::defect!(Category::Events, %error,
                    "a UI Automation callback's thread could not join the apartment");
                return Err(Refusal::NoApartment);
            }
        };
        let mut api = Recorded::new(CallbackCalls::new(mta), self.hearing.recorder());
        let read = read(&mut api);
        api.into_api().end().leave();
        Ok(read)
    }

    fn hand(&self, heard: D) {
        self.hearing.deliver(heard);
    }
}

/// The sink of a handler of `of`'s that hears events of `kind`.
fn sink<O: Of<Delivered<Element> = D> + Send + Sync + 'static, D: 'static>(
    hearing: &Hearing<D>,
    of: O,
    kind: EventKind,
) -> UiaSink<Element> {
    let callbacks = HandlerCallbacks {
        hearing: hearing.clone(),
        #[cfg(test)]
        kind,
    };
    UiaSink::new(hearing.numbers(), move |callback, number| {
        callbacks::uia(&callbacks, (of, kind), callback, number)
    })
}

/// Where the registration thread tells what an item of its gave the root, in
/// the item's turn.
type Tell<S> = Arc<dyn Fn(Item<Element, S>, &InTurn<'_>) + Send + Sync>;

/// The registrations of the process, made on its one registration thread,
/// `verbatim_uia`'s registering thread, which also releases what a thread
/// that must stay responsive dropped (`CallbackApis::blocking`): each ask the root
/// makes runs there as work of that thread's, after everything asked of it
/// before, through the recorded API with the plan
/// (`registration::Registrar`), so that every handler is added and removed
/// on one thread and no worker waits for a registration.
/// What it does with each is [`Serving::take`], which the replay runs too.
/// A reader's registrations as it serves them live
/// in that thread's [`SERVED`], under the registrations' id, from the
/// start's work to the end's: a reader has one, a test process several.
pub struct Registering<S: Registers<Element>> {
    /// Its registrar's key on the registration thread.
    id: u64,
    /// Each callback's way to the root.
    hearing: Hearing<S::Delivered>,
    /// Where what the thread tells the root goes, from that thread.
    tell: Tell<S>,
    /// The process's recorder, which each part is written to.
    recorder: &'static Recorder,
}

impl<S: Registers<Element>> std::fmt::Debug for Registering<S> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Registering")
            .finish_non_exhaustive()
    }
}

thread_local! {
    /// The registrars the registration thread serves, kept there between its
    /// works by their registrations' id, each put by its start's work and
    /// taken by its end's; only the works run on that thread reach them.
    static SERVED: RefCell<BTreeMap<u64, Serving<WinApis>>> = const { RefCell::new(BTreeMap::new()) };
}

impl<S> Registering<S>
where
    S: Registers<
            Element,
            Delivered: Send + serde::Serialize + 'static,
            Registration: serde::Serialize + Send + 'static,
        > + 'static,
{
    /// Has the registration thread write its first line and make its client, and
    /// waits until it is made, so that the root's first registration waits for no start;
    /// what an item gives the root goes to `tell`, from the thread, in the
    /// item's turn.
    ///
    /// # Errors
    ///
    /// The thread could not start, or could not make its client.
    pub fn start(
        hearing: &Hearing<S::Delivered>,
        tell: impl Fn(Item<Element, S>, &InTurn<'_>) + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        let recorder = hearing.recorder();
        let (ready, started) = mpsc::channel();
        verbatim_uia::Registration::run_queued(Box::new(move |_: &MayBlock| {
            let name = verbatim_recording::threads::REGISTRATIONS;
            let _ = recorder.thread(name, "registration", Apartment::Mta);
            let outside = Carrier::<carrier::Outside>::of(recorder);
            let joined = outside.attempt(OutsideCall::JoinMta, Mta::join);
            let made = joined.and_then(|mta| {
                outside.attempt(OutsideCall::MakeClient, || Live::new(Charge::Unleased(mta)))
            });
            let _ = ready.send(made.map(|live| {
                let serving = Serving::new(Registrar::default(), Recorded::new(live, recorder));
                // The thread's table mints the id, one past its last, so
                // that no live registrations share one.
                SERVED.with_borrow_mut(|registrars| {
                    let id = registrars
                        .last_key_value()
                        .map_or(1, |(last, _)| last.wrapping_add(1));
                    registrars.insert(id, serving);
                    id
                })
            }));
        }))
        .map_err(std::io::Error::other)?;
        match started.recv() {
            Ok(Ok(id)) => Ok(Self {
                id,
                hearing: hearing.clone(),
                tell: Arc::new(tell),
                recorder,
            }),
            Ok(Err(error)) => Err(std::io::Error::other(error)),
            Err(mpsc::RecvError) => Err(std::io::Error::other(
                "the registration thread ended before its client was made",
            )),
        }
    }

    /// Its registrar's key on the registration thread, which a test's
    /// fault selects.
    #[cfg(test)]
    pub(crate) const fn id(&self) -> u64 {
        self.id
    }

    /// Has the thread write the registration part after everything asked
    /// before: the shell's unstamped `Checkpoint` item, which writes no
    /// `send` or `take` line, for the root part `root`. A registrar that panicked, or whose
    /// registrations have ended, writes none, and its checkpoint is left
    /// not whole.
    pub fn checkpoint(&self, root: NonZeroU64) {
        let (id, recorder) = (self.id, self.recorder);
        let work = move |_: &MayBlock| {
            SERVED.with_borrow(|registrars| {
                match registrars.get(&id).and_then(Serving::checkpoint) {
                    Some(saved) => registration_part(saved, root, recorder),
                    None => {
                        log::handled!(
                            Category::Events,
                            "a registrar that panicked or ended writes no part"
                        );
                    }
                }
            });
        };
        if let Err(error) = verbatim_uia::Registration::run_queued(Box::new(work)) {
            log::defect!(Category::Events, %error,
                "the registration thread ended before the reader's end; no part is written");
        }
    }

    /// Writes `asked` in a `send` line by `by`, and has the thread take it,
    /// after everything asked of the thread before ([`Serving::take`]). Work
    /// the thread cannot take is kept, with its elements, never released on
    /// this thread.
    ///
    /// The thread's turns are made for each item, over the recorder of the
    /// reader that asked, and end with it: the thread is one for its process,
    /// and a test process has several readers, each with its own log.
    pub fn ask(&self, asked: Asked<Element, S::Registration>, by: &impl Hands) {
        let stamped = by.send(asked);
        let hearing = self.hearing.clone();
        let tell = Arc::clone(&self.tell);
        let (id, recorder) = (self.id, self.recorder);
        let work = move |may_block: &MayBlock| {
            SERVED.with_borrow_mut(|registrars| {
                let Ok(mut turns) = LiveTurns::of_thread(System, Carrier::of(recorder)) else {
                    log::defect!(
                        Category::Events,
                        "a reader's ask reached the registration thread inside another item's turn; it is kept"
                    );
                    std::mem::forget(stamped);
                    return;
                };
                let Some(serving) = registrars.get_mut(&id) else {
                    log::defect!(
                        Category::Events,
                        "a reader's ask reached the registration thread outside its registrations' life; it is kept"
                    );
                    std::mem::forget(stamped);
                    return;
                };
                let Ok((asked, turn)) = Turn::start(&mut turns, stamped);
                let sink = |of, kind| sink(&hearing, of, kind);
                if let Some(told) = serving.take(asked, may_block, sink, Contained { id }) {
                    tell(told, &turn);
                }
            });
        };
        if let Err(error) = verbatim_uia::Registration::run_queued(Box::new(work)) {
            // The thread ends only at the process's end.
            log::defect!(Category::Events, %error,
                "the registration thread ended before the reader's end; the ask is kept");
        }
    }

    /// Ends the registrations after everything asked before, every one
    /// removed, and waits for it, though not for a callback still running
    /// (`uia-facts/a-client-processs-events-run-on-one-worker`, `removal`).
    pub fn end(self) {
        let (ended, waited) = mpsc::channel();
        let (id, recorder) = (self.id, self.recorder);
        let work = move |_: &MayBlock| {
            let serving = SERVED.with_borrow_mut(|registrars| registrars.remove(&id));
            match serving.map(Serving::end) {
                Some(Ok(api)) => {
                    let outside = Carrier::<carrier::Outside>::of(recorder);
                    let charge = outside.act(OutsideCall::EndClient, || {
                        crate::reader::platform::end_api(api)
                    });
                    outside.act(OutsideCall::LeaveApartment, || charge.leave());
                }
                Some(Err(unwound)) => {
                    log::handled!(
                        Category::Events,
                        "a reader's registrations are kept unclosed after a panic"
                    );
                    SERVED.with_borrow_mut(|registrars| registrars.insert(id, *unwound));
                }
                None => log::defect!(
                    Category::Events,
                    "a reader's registrations were ended twice on the registration thread"
                ),
            }
            // After its last removal, so that none is missing or extra unseen.
            let _after = Carrier::<carrier::Start>::of(recorder).over(&Over::Ended);
            let _ = ended.send(());
        };
        match verbatim_uia::Registration::run_queued(Box::new(work)) {
            Ok(()) => {
                let _ = waited.recv();
            }
            Err(error) => log::defect!(Category::Events, %error,
                "the registration thread ended before the reader's end"),
        }
    }
}

/// The registration thread's catch of an item's panic, of the registrations
/// `id`, which it logs as a defect.
struct Contained {
    #[cfg_attr(not(test), expect(dead_code, reason = "a test's fault selects by it"))]
    id: u64,
}

impl Catch for Contained {
    fn catch<T>(self, run: impl FnOnce() -> T) -> Result<T, Unwound> {
        catching("a reader's registration item", || {
            #[cfg(test)]
            assert!(
                !verbatim_faults::hit(verbatim_faults::Fault::RegistrationItemPanics, &self.id),
                "a registration item panics at its fault point"
            );
            run()
        })
        .map_err(|caught| {
            log::defect!(
                Category::Events,
                edge = caught.edge,
                message = caught.message(),
                "a registration item panicked; the reader ends, its registrations kept"
            );
            Unwound
        })
    }
}

/// Writes the registration part of the root part `root`, `saved`; one that could not be saved is a
/// defect, logged.
fn registration_part(saved: Result<Saved, Unsaved>, root: NonZeroU64, recorder: &'static Recorder) {
    let state = saved
        .map_err(|unsaved| unsaved.to_string())
        .and_then(|saved| {
            Json::parse(saved.as_str().as_bytes()).map_err(|error| error.to_string())
        });
    match state {
        // A lost line leaves the checkpoint not whole, which the loader
        // tells.
        Ok(state) => {
            let part = Carrier::<carrier::Part>::of(recorder);
            let _written = part.part(PartName::Registrations, root, state);
        }
        Err(why) => log::defect!(
            Category::Events,
            why,
            "the registration part was not written"
        ),
    }
}

/// The hook thread: a message loop at the event thread's high priority,
/// whose hooks are the listener's events over the desktop, each set through
/// the recorded API with a sink that filters what it heard by NVDA's
/// callback's reads alone, over [`System`], which has no call into an
/// application to make, and by the refusals the root sent the thread last.
/// Dropping it ends the
/// thread, which removes the hooks. An outpost has none: the listener alone
/// watches a window's destruction.
pub struct Hooks {
    /// The refusals the thread is to judge by next.
    refusals: mpsc::Sender<Stamped<HookRefusals>>,
    /// `None` only for a test's, which hears nothing and waits on the channel.
    thread: Option<HookThread>,
}

impl std::fmt::Debug for Hooks {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Hooks").finish_non_exhaustive()
    }
}

impl Hooks {
    /// Starts the hook thread and sets the listener's hooks, over the
    /// desktop, which judge by `refusals`. The thread hands `hearing`'s root each
    /// hook's event and
    /// recording id, which the root's part holds, before it hears an event.
    ///
    /// # Errors
    ///
    /// Why the thread could not start or the hooks could not be set.
    pub fn start(
        refusals: HookRefusals,
        hearing: &Hearing<Listened<Element>>,
    ) -> Result<Self, String> {
        let hearing = hearing.clone();
        let events = verbatim_recording::threads::EVENTS;
        let (sends, sent) = mpsc::channel();
        let set = move || HookSide::set_here(refusals, sent, hearing);
        let thread = HookThread::spawn(events, set, |side| {
            while let Ok(refusals) = side.sent.try_recv() {
                side.take(refusals);
            }
        })?;
        Ok(Self {
            refusals: sends,
            thread: Some(thread),
        })
    }

    /// Writes `refusals` in a `send` line by `by`, and has the thread judge by them
    /// once its queue holds no event ([`HookThread::wake`]), and hand the root
    /// [`Listened::RefusalsTaken`] as it does.
    ///
    /// # Errors
    ///
    /// Why the thread never takes them, so that the root would wait for ever.
    pub fn change(&self, refusals: HookRefusals, by: &impl Hands) -> Result<(), NotTaken> {
        let sent = self.refusals.send(by.send(refusals));
        sent.map_err(|_unsent| NotTaken::Ended)?;
        let woken = self.thread.as_ref().map_or(Ok(()), HookThread::wake);
        woken.map_err(NotTaken::Unwoken)
    }
}

/// Why the hook thread takes no more refusals.
#[derive(Debug, PartialEq, Eq)]
pub enum NotTaken {
    /// It has ended.
    Ended,
    /// Windows refused the message that wakes it, with this error.
    Unwoken(windows::core::Error),
}

/// What the hook thread holds until its loop is over: the hooks first, with the reads
/// their sinks share, and then the loop is over, with nothing of it left to be
/// removed.
struct HookSide {
    _hooks: Vec<<Recorded<System> as WinEventApi>::Hook>,
    _over: UntilDropped,
    /// What its sinks judge by.
    refusing: Rc<Refusing>,
    /// What the root sent it to judge by next.
    sent: mpsc::Receiver<Stamped<HookRefusals>>,
    turns: LiveTurns<System>,
    hearing: Hearing<Listened<Element>>,
}

impl HookSide {
    /// Sets the listener's hooks on the calling thread, the hook thread, and hands
    /// the root each one's event and recording id.
    fn set_here(
        refusals: HookRefusals,
        sent: mpsc::Receiver<Stamped<HookRefusals>>,
        hearing: Hearing<Listened<Element>>,
    ) -> Result<Self, String> {
        // Windows' and the processes' reads alone: no API here can make
        // a call into an application.
        let api = Rc::new(RefCell::new(Recorded::new(System, hearing.recorder())));
        let over = Carrier::<carrier::Start>::of(hearing.recorder()).until_dropped();
        let turns = LiveTurns::of_thread(System, Carrier::of(hearing.recorder()))
            .map_err(|_start| "the hook thread already has its turns".to_owned())?;
        let refusing = Rc::new(Refusing::new(refusals));
        forbid_com();
        let sink = || win_event_sink(&api, &refusing, &hearing);
        let (hooks, desktop) = set_hooks(&mut *api.borrow_mut(), sink)
            .map_err(|failed| format!("the listener's hooks could not be set: {failed:?}"))?;
        // Before the loop runs, so ahead of every event of theirs.
        hearing.deliver(Listened::HooksSet(desktop));
        Ok(Self {
            _hooks: hooks,
            _over: over,
            refusing,
            sent,
            turns,
            hearing,
        })
    }

    /// Has its sinks judge by `refusals`, a turn of the thread's, between two events.
    fn take(&mut self, refusals: Stamped<HookRefusals>) {
        let Ok((refusals, _turn)) = Turn::start(&mut self.turns, refusals);
        self.hearing.deliver(self.refusing.take(refusals));
    }
}

/// Sets the listener's hooks on a hook thread with no message loop, which Windows
/// delivers nothing to, for a test whose events must not depend on the desktop. The
/// thread takes the refusals it is sent, and holds the hooks until its `Hooks` are
/// dropped.
#[cfg(test)]
pub(super) fn set_unheard(refusals: HookRefusals, hearing: &Hearing<Listened<Element>>) -> Hooks {
    let hearing = hearing.clone();
    let (sends, sent) = mpsc::channel();
    let (set_tx, set) = mpsc::channel();
    let thread = std::thread::Builder::new().name(verbatim_recording::threads::EVENTS.to_owned());
    let sets = move || {
        let mut side = HookSide::set_here(refusals, sent, hearing).expect("the hooks are set");
        set_tx.send(()).expect("the test waits for them");
        while let Ok(refusals) = side.sent.recv() {
            side.take(refusals);
        }
    };
    let _thread = thread.spawn(sets).expect("the hook thread");
    set.recv().expect("the hooks set");
    Hooks {
        refusals: sends,
        thread: None,
    }
}

/// The callbacks of the listener's `WinEvent` hooks, on the hook thread,
/// over its one API.
struct WinEventCallbacks {
    api: Rc<RefCell<Recorded<System>>>,
    hearing: Hearing<Listened<Element>>,
}

impl Callbacks<Listened<Element>> for WinEventCallbacks {
    type Api = Recorded<System>;

    fn traces(&self) -> &EventTraces {
        &self.hearing.traces
    }

    fn reading<T>(&self, read: impl FnOnce(&mut Self::Api) -> T) -> Result<T, Refusal> {
        // An event arrives from the loop, but for one that Windows delivers
        // inside another's reads or a hook's setting.
        let Ok(mut api) = self.api.try_borrow_mut() else {
            log::defect!(
                Category::Events,
                "a WinEvent arrived while the hook thread's reads were in use; it is dropped"
            );
            return Err(Refusal::InUse);
        };
        Ok(read(&mut api))
    }

    fn hand(&self, heard: Listened<Element>) {
        self.hearing.deliver(heard);
    }
}

impl HookCallbacks<Listened<Element>> for WinEventCallbacks {
    fn received(&self, callback: MsaaCallback) -> impl FnOnce(bool) {
        let MsaaCallback::WinEvent {
            event,
            window,
            object,
            child,
            time,
            ..
        } = callback;
        // How long ago Windows raised it, which only the log shows: delivery
        // to an out-of-context hook waits for this thread's message loop.
        // Read here, so that it counts none of the filter's own calls.
        let raised_ago = Tenths(u64::from(event_clock().wrapping_sub(time)) * 1_000);
        move |kept| {
            log::debug!(
                Category::Events,
                event = format_args!("{event:#06x}"),
                hwnd = window,
                id_object = object,
                id_child = child,
                raised_ago_ms = %raised_ago,
                kept,
                "WinEvent received"
            );
        }
    }
}

/// The sink of one of the listener's `WinEvent` hooks: it filters each event
/// over `api`, hands the root one it keeps and `refusing` does not refuse, and writes
/// one line for each, kept or dropped, under the event's trace.
fn win_event_sink(
    api: &Rc<RefCell<Recorded<System>>>,
    refusing: &Rc<Refusing>,
    hearing: &Hearing<Listened<Element>>,
) -> WinEventSink {
    let callbacks = WinEventCallbacks {
        api: Rc::clone(api),
        hearing: hearing.clone(),
    };
    let refusing = Rc::clone(refusing);
    WinEventSink::new(hearing.numbers(), move |callback, number| {
        callbacks::win_event(&callbacks, &refusing, callback, number)
    })
}

#[cfg(test)]
mod tests;
