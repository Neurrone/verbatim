//! What Windows' callbacks give a reader's root: the UI Automation handlers
//! its registration thread registers ([`Registering`]) and the `WinEvent`
//! hooks of its hook thread, each building what it heard with the shared
//! builder and routing (`verbatim_reader_rules_rewrite::registration`,
//! `verbatim_reader_rules_rewrite::event`) and handing it to the root's
//! inbox.
//!
//! A callback decides nothing: it stamps what Windows says now and sends
//! it. Each UI Automation handler runs on a thread of the apartment over
//! [`CallbackCalls`], which has its event's cache and Windows' own facts
//! and no call into an application; the hook thread runs over [`System`].
//! A panic in a UI Automation handler is caught
//! by the handler (`verbatim_uia`'s `com::guarded`), and one in the
//! `WinEvent` procedure by it (`verbatim_ia2::sink_hook`): each logs it and
//! drops the event. A panic in an item of the registration thread's is
//! caught there: the registrations are kept unclosed from then on, the
//! thread makes only releases, and the main thread is told, which ends the
//! reader (containment's design, section 1.3).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::num::NonZeroU64;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc;

use crate::Charge;
use crate::{CallbackCalls, Live, System};
use verbatim_ia2::event_clock;
use verbatim_log::{self as log, Category, SpanKind};
use verbatim_model::{Origin, Tenths, TraceId};
use verbatim_process::panics::catching;
use verbatim_protocol::peer::{EventKind, FromListener, FromOutpost, RequestNumber};
use verbatim_reader_rules_rewrite::event::{EventTraces, Listened};
use verbatim_reader_rules_rewrite::platform::UnopenedElement;
use verbatim_reader_rules_rewrite::registration::{
    self, Desktop, FollowHeard, Following, Of, Registrar,
};
use verbatim_reader_rules_rewrite::role::{FollowRegistered, Hears, ListenerAnswer};
use verbatim_reader_rules_rewrite::win_event::{DesktopHook, hooked_tell, set_hooks};
use verbatim_recording::line::{Json, PartName};
use verbatim_recording::recorder::Recorder;
use verbatim_win32::calls;
use verbatim_win32::threads::{MayBlock, Mta};
use verbatim_windows_calls::api::{
    EventNumbers, LiveTurns, MsaaCallback, Recorded, Turn, UiaSink, WinEventSink,
};

use crate::reader::platform::{Element, WinApis};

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

    /// Runs `callback` for one event Windows delivers, numbered `number`
    /// as its sink was entered, with the event's trace, which each line it
    /// logs shows.
    fn event<T>(&self, number: NonZeroU64, callback: impl FnOnce(TraceId) -> T) -> T {
        let trace = self.traces.of(number);
        log::under(SpanKind::Event, trace, || callback(trace))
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

/// What a reader registers for events, by what its root writes Core: the
/// plan's registration it makes on the registration thread, and what its
/// callbacks hand the root.
pub trait Registers:
    Hears<Element, Delivered: Send + serde::Serialize + 'static> + Sized + 'static
{
    /// A registration its root asks for.
    type Registration: serde::Serialize + Send + 'static;

    /// Makes `registration` through `api`, on the registration thread, each
    /// handler's invocations handed to the root through `hearing`, and
    /// gives its answer.
    fn register(
        registrar: &mut Registrar<WinApis>,
        api: &mut WinApis,
        may_block: &MayBlock,
        hearing: &Hearing<Self::Delivered>,
        registration: Self::Registration,
    ) -> Self::Answer;

    /// The trace `registration` was asked for; `None` for the listener's,
    /// which its start asks.
    fn asked_for(registration: &Self::Registration) -> Option<TraceId>;
}

impl Registers for FromListener {
    /// The desktop's.
    type Registration = ();

    fn register(
        registrar: &mut Registrar<WinApis>,
        api: &mut WinApis,
        _: &MayBlock,
        hearing: &Hearing<Listened<Element>>,
        (): (),
    ) -> ListenerAnswer {
        ListenerAnswer::Registered(registrar.desktop(api, |kind| sink(hearing, Desktop, kind)))
    }

    fn asked_for((): &()) -> Option<TraceId> {
        None
    }
}

impl Registers for FromOutpost {
    type Registration = Following<Element>;

    fn register(
        registrar: &mut Registrar<WinApis>,
        api: &mut WinApis,
        may_block: &MayBlock,
        hearing: &Hearing<FollowHeard<Element>>,
        following: Following<Element>,
    ) -> FollowRegistered {
        registrar.follow(api, may_block, following, |of, kind| {
            sink(hearing, of, kind)
        })
    }

    fn asked_for(following: &Following<Element>) -> Option<TraceId> {
        Some(following.trace)
    }
}

/// The sink of a handler of `of`'s that hears events of `kind`: on UI
/// Automation's thread, over an API made for the call, which holds only the
/// thread's proof of the apartment, it builds what was heard by the shared
/// routing (`registration::heard`) and hands it to the root.
fn sink<O: Of + Send + Sync + 'static>(
    hearing: &Hearing<O::Delivered<Element>>,
    of: O,
    kind: EventKind,
) -> UiaSink<Element>
where
    O::Delivered<Element>: 'static,
{
    let hearing = hearing.clone();
    let recorder = hearing.recorder();
    let heard = move |callback, trace| {
        let mta = match Mta::join() {
            Ok(mta) => mta,
            Err(error) => {
                log::defect!(Category::Events, %error,
                    "a UI Automation callback's thread could not join the apartment");
                return None;
            }
        };
        let mut api = Recorded::new(CallbackCalls::new(mta), recorder);
        let delivered = registration::heard(&mut api, of, kind, callback, trace);
        api.into_api().end().leave();
        delivered
    };
    UiaSink::new(hearing.numbers(), move |callback, number| {
        hearing.event(number, |trace| {
            #[cfg(test)]
            assert!(
                !verbatim_faults::hit(verbatim_faults::Fault::UiaCallbackPanics, &kind),
                "a UI Automation callback panics at its fault point"
            );
            if let Some(delivered) = heard(callback, trace) {
                hearing.deliver(delivered);
            }
        });
    })
}

/// What the registration thread is asked, in order, stamped by the root's
/// `send` line, which its `take` names.
#[derive(serde::Serialize)]
#[serde(bound = "")]
enum Asked<S: Registers> {
    /// A registration the root asked for.
    Register(S::Registration),
    /// The removal of a follow's registrations.
    Unregister(RequestNumber),
    /// Elements no worker keeps, released here.
    Release(Vec<UnopenedElement<Element>>),
}

/// The registrations of the process, made on its one registration thread,
/// `verbatim_uia`'s registering thread, which also releases what a thread
/// that must stay responsive dropped (`CallbackApis::blocking`): each ask the root
/// makes runs there as work of that thread's, after everything asked of it
/// before, through the recorded API with the plan
/// (`registration::Registrar`), so that every handler is added and removed
/// on one thread and no worker waits for a registration.
/// The registrar and its API live
/// in that thread's [`SERVED`], under the registrations' id, from the
/// start's work to the end's: a reader has one, a test process several.
pub struct Registering<S: Registers> {
    /// Its registrar's key on the registration thread.
    id: u64,
    /// Each callback's way to the root.
    hearing: Hearing<S::Delivered>,
    /// Where each registration's answer goes, from the registration thread.
    answer: Arc<dyn Fn(S::Answer) + Send + Sync>,
    /// What the registration thread tells the main thread at a panic in
    /// one of its items.
    panicked: Arc<dyn Fn() + Send + Sync>,
    /// The process's recorder, which each ask is written to.
    recorder: &'static Recorder,
}

impl<S: Registers> std::fmt::Debug for Registering<S> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Registering")
            .finish_non_exhaustive()
    }
}

/// A reader's registrar on the registration thread and the recorded API
/// it registers through, kept there between its works.
struct Served {
    registrar: Registrar<WinApis>,
    api: WinApis,
}

/// Where a reader's registrar on the registration thread stands.
enum Serving {
    /// It makes what it is asked.
    Making(Served),
    /// An item of its panicked: what it registered is kept, never closed,
    /// since it is not trusted after the unwind, until the process ends;
    /// it makes only releases.
    Panicked(Served),
}

/// What the registration thread holds between its works.
struct Thread {
    /// Its turns, made at a reader's start over that reader's recorder: a
    /// process has one of each, and a test process, which has several, the
    /// last one's.
    turns: Option<LiveTurns<System>>,
    /// The registrars it serves, by their registrations' id, each put by
    /// its start's work and taken by its end's.
    registrars: BTreeMap<u64, Serving>,
}

thread_local! {
    /// What the registration thread holds, reached only by the works run on
    /// that thread.
    static SERVED: RefCell<Thread> = const {
        RefCell::new(Thread {
            turns: None,
            registrars: BTreeMap::new(),
        })
    };
}

impl<S: Registers> Registering<S> {
    /// Has the registration thread make its client, and waits until it is
    /// made, so that the root's first registration waits for no start;
    /// each answer goes to
    /// `answer`, from the thread.
    ///
    /// # Errors
    ///
    /// The thread could not start, or could not make its client.
    pub fn start(
        hearing: &Hearing<S::Delivered>,
        answer: impl Fn(S::Answer) + Send + Sync + 'static,
        panicked: impl Fn() + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        let recorder = hearing.recorder();
        let (ready, started) = mpsc::channel();
        verbatim_uia::Registration::run_queued(Box::new(move |_: &MayBlock| {
            let made = Mta::join().and_then(|mta| Live::new(mta, Charge::Unleased));
            let _ = ready.send(made.map(|live| {
                let served = Served {
                    registrar: Registrar::default(),
                    api: Recorded::new(live, recorder),
                };
                // The thread's table mints the id, one past its last, so
                // that no live registrations share one.
                SERVED.with_borrow_mut(|Thread { turns, registrars }| {
                    // An earlier reader's are let go first: a thread holds
                    // one at a time.
                    *turns = None;
                    *turns = LiveTurns::of_thread(System, recorder);
                    let id = registrars
                        .last_key_value()
                        .map_or(1, |(last, _)| last.wrapping_add(1));
                    registrars.insert(id, Serving::Making(served));
                    id
                })
            }));
        }))
        .map_err(std::io::Error::other)?;
        match started.recv() {
            Ok(Ok(id)) => Ok(Self {
                id,
                hearing: hearing.clone(),
                answer: Arc::new(answer),
                panicked: Arc::new(panicked),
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

    /// Has the thread make `registration`, after everything asked before.
    pub fn register(&self, registration: S::Registration) {
        self.ask(Asked::Register(registration));
    }

    /// Has the thread remove the follow `number`'s registrations, after
    /// everything asked before.
    pub fn unregister(&self, number: RequestNumber) {
        self.ask(Asked::Unregister(number));
    }

    /// Has the thread release `elements`, which no worker keeps, after
    /// everything asked before.
    pub fn release(&self, elements: Vec<UnopenedElement<Element>>) {
        self.ask(Asked::Release(elements));
    }

    /// Has the thread write the registration part after everything asked
    /// before: the shell's unstamped `Checkpoint` item, which writes no
    /// `send` or `take` line. A registrar that panicked, or whose
    /// registrations have ended, writes none, and its checkpoint is left
    /// not whole.
    pub fn checkpoint(&self) {
        let (id, recorder) = (self.id, self.recorder);
        let work = move |_: &MayBlock| {
            SERVED.with_borrow(|thread| match thread.registrars.get(&id) {
                Some(Serving::Making(served)) => registration_part(&served.registrar, recorder),
                Some(Serving::Panicked(_)) | None => {
                    log::handled!(
                        Category::Events,
                        "a registrar that panicked or ended writes no part"
                    );
                }
            });
        };
        if let Err(error) = verbatim_uia::Registration::run_queued(Box::new(work)) {
            log::defect!(Category::Events, %error,
                "the registration thread ended before the reader's end; no part is written");
        }
    }

    /// Writes `asked` in a `send` line, and has the thread take and make it,
    /// after everything asked of the thread before, under `catching`. Work
    /// the thread cannot take is kept, with its elements, never released on
    /// this thread. After a panic of an item, only releases are made.
    fn ask(&self, asked: Asked<S>) {
        let stamped = self.recorder.send(asked);
        let hearing = self.hearing.clone();
        let answer = Arc::clone(&self.answer);
        let panicked = Arc::clone(&self.panicked);
        let id = self.id;
        let work = move |may_block: &MayBlock| {
            SERVED.with_borrow_mut(|Thread { turns, registrars }| {
                let turns = turns.as_mut();
                let Some((serving, turns)) =
                    turns.and_then(|turns| Some((registrars.remove(&id)?, turns)))
                else {
                    log::defect!(
                        Category::Events,
                        "a reader's ask reached the registration thread outside its registrations' life; it is kept"
                    );
                    std::mem::forget(stamped);
                    return;
                };
                let Ok((asked, _turn)) = Turn::start(turns, stamped);
                let serving = match serving {
                    Serving::Making(mut served) => {
                        let made = catching("a reader's registration item", || {
                            #[cfg(test)]
                            assert!(
                                !verbatim_faults::hit(verbatim_faults::Fault::RegistrationItemPanics, &id),
                                "a registration item panics at its fault point"
                            );
                            let Served { registrar, api } = &mut served;
                            take::<S>(registrar, api, may_block, &hearing, &*answer, asked);
                        });
                        match made {
                            Ok(()) => Serving::Making(served),
                            Err(caught) => {
                                log::defect!(Category::Events, edge = caught.edge,
                                    message = caught.message(),
                                    "a registration item panicked; the reader ends, its registrations kept");
                                panicked();
                                Serving::Panicked(served)
                            }
                        }
                    }
                    Serving::Panicked(served) => {
                        released_only(asked, may_block);
                        Serving::Panicked(served)
                    }
                };
                registrars.insert(id, serving);
            });
        };
        if let Err(error) = verbatim_uia::Registration::run_queued(Box::new(work)) {
            // The thread ends only at the process's end.
            log::defect!(Category::Events, %error,
                "the registration thread ended before the reader's end; the ask is kept");
        }
    }

    /// Ends the registrations after everything asked before: every one
    /// removed, which waits for running callbacks, and waits for it.
    pub fn end(self) {
        let (ended, waited) = mpsc::channel();
        let id = self.id;
        let work = move |_: &MayBlock| {
            let serving = SERVED.with_borrow_mut(|thread| thread.registrars.remove(&id));
            if let Some(Serving::Making(Served { registrar, mut api })) = serving {
                registrar.end(&mut api);
                crate::reader::platform::end_api(api).leave();
            } else if let Some(panicked @ Serving::Panicked(_)) = serving {
                log::handled!(
                    Category::Events,
                    "a reader's registrations are kept unclosed after a panic"
                );
                SERVED.with_borrow_mut(|thread| thread.registrars.insert(id, panicked));
            } else {
                log::defect!(
                    Category::Events,
                    "a reader's registrations were ended twice on the registration thread"
                );
            }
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

/// Writes `registrar`'s part; one that could not be saved is a defect,
/// logged.
fn registration_part(registrar: &Registrar<WinApis>, recorder: &'static Recorder) {
    let state = registrar
        .save()
        .map_err(|unsaved| unsaved.to_string())
        .and_then(|saved| {
            Json::parse(saved.as_str().as_bytes()).map_err(|error| error.to_string())
        });
    match state {
        // A lost line leaves the checkpoint not whole, which the loader
        // tells.
        Ok(state) => drop(recorder.part(PartName::Registrations, state)),
        Err(why) => log::defect!(
            Category::Events,
            why,
            "the registration part was not written"
        ),
    }
}

/// Makes what of `asked` a registrar that panicked still makes: a release.
/// A registration or a removal is dropped, its elements straying to this
/// thread's releases.
fn released_only<S: Registers>(asked: Asked<S>, may_block: &MayBlock) {
    match asked {
        Asked::Release(elements) => {
            for element in elements {
                drop(element.open(may_block));
            }
        }
        dropped @ (Asked::Register(_) | Asked::Unregister(_)) => {
            log::handled!(
                Category::Events,
                "a registration asked after the registration thread panicked is dropped"
            );
            drop(dropped);
        }
    }
}

/// Makes `asked` on the registration thread.
fn take<S: Registers>(
    registrar: &mut Registrar<WinApis>,
    api: &mut WinApis,
    may_block: &MayBlock,
    hearing: &Hearing<S::Delivered>,
    answer: &dyn Fn(S::Answer),
    asked: Asked<S>,
) {
    match asked {
        Asked::Register(registration) => {
            let asked_for = S::asked_for(&registration);
            log::under(SpanKind::Job, asked_for, || {
                answer(S::register(
                    registrar,
                    api,
                    may_block,
                    hearing,
                    registration,
                ));
            });
        }
        Asked::Unregister(number) => registrar.unfollow(api, number),
        Asked::Release(elements) => {
            for element in elements {
                drop(element.open(may_block));
            }
        }
    }
}

/// The hook thread: a message loop at the event thread's high priority,
/// whose hooks are the listener's events over the desktop, each set through
/// the recorded API with a sink that filters what it heard by NVDA's
/// callback's reads alone, over [`System`], which has no call into an
/// application to make. Dropping it ends the
/// thread, which removes the hooks. An outpost has none: the listener alone
/// watches a window's destruction.
pub struct Hooks {
    _thread: verbatim_ia2::sink_hook::HookThread,
}

impl std::fmt::Debug for Hooks {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Hooks").finish_non_exhaustive()
    }
}

impl Hooks {
    /// Starts the hook thread and sets the listener's hooks, over the
    /// desktop, giving each hook's event and recording id, which the root's
    /// part holds.
    ///
    /// # Errors
    ///
    /// Why the thread could not start or the hooks could not be set.
    pub fn start(hearing: &Hearing<Listened<Element>>) -> Result<(Self, Vec<DesktopHook>), String> {
        let hearing = hearing.clone();
        let (set_tx, set) = mpsc::channel();
        let thread = verbatim_ia2::sink_hook::HookThread::spawn("verbatim-event", move || {
            // Windows' and the processes' reads alone: no API here can make
            // a call into an application.
            let api = Rc::new(RefCell::new(Recorded::new(System, hearing.recorder())));
            forbid_com();
            let hooks = set_hooks(&mut *api.borrow_mut(), || win_event_sink(&api, &hearing))
                .map_err(|failed| format!("the listener's hooks could not be set: {failed:?}"))?;
            let desktop = hooks.iter().map(|(event, hook)| DesktopHook {
                event: *event,
                hook: hook.id(),
            });
            set_tx
                .send(desktop.collect::<Vec<_>>())
                .map_err(|error| format!("the listener's start had ended: {error}"))?;
            // The hooks first, then the reads their sinks share.
            Ok((hooks, api))
        })?;
        // The thread sent them before it reported its start, which `spawn`
        // waited for.
        let set = set
            .try_recv()
            .map_err(|error| format!("the hook thread reported no hooks: {error}"))?;
        Ok((Self { _thread: thread }, set))
    }
}

/// The sink of one of the listener's `WinEvent` hooks: it filters each event
/// over `api`, hands the root one it keeps, and writes one line for each,
/// kept or dropped, under the event's trace.
fn win_event_sink(
    api: &Rc<RefCell<Recorded<System>>>,
    hearing: &Hearing<Listened<Element>>,
) -> WinEventSink {
    let api = Rc::clone(api);
    let hearing = hearing.clone();
    let heard = move |callback, trace| {
        // Each event arrives from the loop, never inside another's handling
        // or a hook's setting.
        let Ok(mut api) = api.try_borrow_mut() else {
            log::defect!(
                Category::Events,
                "a WinEvent arrived while the hook thread's reads were in use; it is dropped"
            );
            return None;
        };
        hooked_tell(&mut *api, callback, trace)
    };
    WinEventSink::new(hearing.numbers(), move |callback, number| {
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
        let raised_ago = Tenths(u64::from(event_clock().wrapping_sub(time)) * 1_000);
        hearing.event(number, |trace| {
            let tell = heard(callback, trace);
            log::debug!(
                Category::Events,
                event = format_args!("{event:#06x}"),
                hwnd = window,
                id_object = object,
                id_child = child,
                raised_ago_ms = %raised_ago,
                kept = tell.is_some(),
                "WinEvent received"
            );
            if let Some(tell) = tell {
                hearing.deliver(Listened::WinEvent(tell));
            }
        });
    })
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use verbatim_reader_rules_rewrite::event::Listened;

    use verbatim_windows_calls::api::{MsaaCallback, Recorded, UiaApi as _, WindowsApi};

    use verbatim_log::{self as log, Category};
    use verbatim_model::TraceId;
    use verbatim_model::objects::{FollowGroup, objid};
    use verbatim_protocol::peer::FromOutpost;
    use verbatim_protocol::peer::fixtures::{TRACE, request};
    use verbatim_reader_rules_rewrite::registration::{FollowHeard, Following, Registrar};
    use verbatim_recording::recorder::unrecorded;
    use verbatim_test_log::{Line, logged};
    use verbatim_win32::threads::{MayBlock, Mta};

    use windows::Win32::UI::WindowsAndMessaging::{
        EVENT_OBJECT_FOCUS, EVENT_OBJECT_LOCATIONCHANGE,
    };

    use super::{Asked, Hearing, forbid_com, take, win_event_sink};
    use crate::System;
    use crate::reader::platform::Element;

    /// Callbacks of a reader's, which hand what they hear nowhere.
    fn hearing() -> Hearing<FollowHeard<Element>> {
        Hearing::new(std::sync::Arc::new(|_| {}), TRACE.origin(), unrecorded())
    }

    /// The trace each of `lines` shows.
    fn traces(lines: &[Line]) -> Vec<Option<TraceId>> {
        lines.iter().map(|line| line.trace).collect()
    }

    /// What the callback of an event says of dropping it shows the event's
    /// own trace, the next event's another.
    #[test]
    fn a_dropped_events_line_shows_the_events_trace() {
        let hearing = hearing();
        let (begun, lines) = logged(|| {
            let numbers = hearing.numbers();
            [1, 2].map(|event| {
                hearing.event(numbers.next(), |trace| {
                    log::handled!(Category::Uia, event, "an event is dropped");
                    trace
                })
            })
        });
        assert_eq!(begun[0], TRACE);
        assert_ne!(begun[0], begun[1]);
        assert_eq!(traces(&lines), begun.map(Some));
    }

    /// Each `WinEvent` writes one line under its own trace, the one the
    /// listener's filter drops too: here a move of the desktop window's
    /// client, which it drops, then a focus on it, which it keeps.
    #[test]
    fn each_win_event_kept_or_dropped_writes_one_line_under_its_trace() {
        let (handed, kept) = std::sync::mpsc::channel();
        let hearing: Hearing<Listened<Element>> = Hearing::new(
            std::sync::Arc::new(move |heard| {
                if let Listened::WinEvent(tell) = heard {
                    let _ = handed.send(tell.trace);
                }
            }),
            TRACE.origin(),
            unrecorded(),
        );
        let Ok(desktop) = WindowsApi::desktop(&mut System);
        let desktop = desktop.expect("the desktop window");
        let window = isize::try_from(desktop.get()).expect("a handle");
        let api = Rc::new(RefCell::new(Recorded::new(System, unrecorded())));
        let sink = win_event_sink(&api, &hearing);
        let ((), lines) = logged(|| {
            for event in [EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_FOCUS] {
                sink.deliver(MsaaCallback::WinEvent {
                    event,
                    window,
                    object: objid::CLIENT,
                    child: 7,
                    thread: 0,
                    time: 0,
                });
            }
        });
        let said: Vec<_> = (lines.iter())
            .map(|line| {
                let kept = line.fields.iter().find(|(name, _)| *name == "kept");
                (line.message.as_str(), kept.map(|(_, kept)| kept.as_str()))
            })
            .collect();
        let received = "WinEvent received";
        assert_eq!(said, [(received, Some("false")), (received, Some("true"))]);
        let handed: Vec<_> = kept.try_iter().map(Some).collect();
        let traces = traces(&lines);
        assert_eq!(traces[0], Some(TRACE));
        assert_ne!(traces[0], traces[1]);
        assert_eq!(traces[1..], handed);
    }

    /// What is written while a follow is registered shows the trace it was
    /// asked for.
    #[test]
    fn a_registrations_lines_show_the_trace_that_asked() {
        let lines = MayBlock::spawn("registering".to_owned(), |may_block| {
            let mta = Mta::join().expect("the apartment");
            let live = crate::Live::new(mta, crate::Charge::Unleased).expect("a client");
            let mut api = Recorded::new(live, unrecorded());
            let following = Following {
                number: request(1),
                elements: Vec::new(),
                group: FollowGroup::Base,
                trace: TRACE,
            };
            let ((), lines) = logged(|| {
                take::<FromOutpost>(
                    &mut Registrar::default(),
                    &mut api,
                    may_block,
                    &hearing(),
                    &|_| log::info!(Category::Uia, "registered"),
                    Asked::Register(following),
                );
            });
            crate::reader::platform::end_api(api).leave();
            lines
        })
        .expect("a thread")
        .join()
        .expect("the registering thread");
        assert_eq!(traces(&lines), [Some(TRACE)]);
    }

    /// A panic in an item of the registration thread's tells the main
    /// thread once; from then on the registrar makes only releases, a
    /// registration asked after is dropped unanswered, and its end keeps
    /// what it registered.
    #[test]
    fn a_registration_items_panic_tells_the_main_thread_and_only_releases_follow() {
        use std::sync::mpsc;

        use verbatim_reader_rules_rewrite::platform::{
            ReadsBy, Runs, UnopenedElement, Windows as _,
        };
        use verbatim_recording::ids::{LogId, ReaderRole};
        use verbatim_recording::line::Kind;
        use verbatim_recording::memory::Memory;

        use super::Registering;
        use crate::reader::platform::{WinApis, end, worker};

        let memory = Memory::start(LogId::Reader {
            role: ReaderRole::Outpost,
            pid: std::num::NonZeroU32::MIN,
            generation: std::num::NonZeroU32::MIN,
            peer: std::num::NonZeroU64::MIN,
        })
        .expect("the test's recorder");
        let memory: &'static Memory = Box::leak(Box::new(memory));
        let recorder = memory.recorder;
        let release_lines = || {
            let log = memory.log().expect("the log");
            let lines = log.lines.into_iter().map(|numbered| numbered.line);
            lines
                .filter(|line| matches!(line.kind, Kind::Release(_)))
                .count()
        };
        let (answered, released, fault) = std::thread::spawn(move || {
            let mta = Mta::join().expect("the apartment");
            let hearing = Hearing::<FollowHeard<Element>>::new(
                std::sync::Arc::new(|_| {}),
                TRACE.origin(),
                recorder,
            );
            let (answer, answers) = mpsc::channel();
            let (told, panics) = mpsc::channel();
            let registering = Registering::<FromOutpost>::start(
                &hearing,
                move |made| {
                    let _ = answer.send(made);
                },
                // Told inside the item, on the registration thread.
                move || {
                    let held = super::LiveTurns::of_thread(System, recorder).is_none();
                    let _ = told.send(held);
                },
            )
            .expect("the registration thread");
            let id = registering.id;
            let fault = verbatim_faults::arm(
                verbatim_faults::Fault::RegistrationItemPanics,
                move |of: &u64| *of == id,
                1,
            );
            registering.unregister(request(1));
            // Bounded only so that a thread that unwound, which never tells,
            // fails the test rather than hanging it.
            let held = panics
                .recv_timeout(std::time::Duration::from_secs(10))
                .expect("the main thread is told");
            assert!(held, "the thread holds its own turns");
            registering.register(Following {
                number: request(2),
                elements: Vec::new(),
                group: FollowGroup::Base,
                trace: TRACE,
            });
            let (lease, leased) = crate::Lease::new();
            let joined = Mta::join().expect("the apartment");
            let mut platform =
                worker(joined, Runs::Outpost(ReadsBy::Calls), leased, recorder).expect("a client");
            let desktop = platform
                .desktop()
                .expect("a live read misses nothing")
                .expect("the desktop's window");
            let element = platform
                .window_element(desktop, &[])
                .expect("the desktop's element");
            let before = release_lines();
            registering.release(vec![UnopenedElement::of::<WinApis>(element)]);
            registering.end();
            let released = release_lines() - before;
            end(platform).leave();
            drop(lease);
            drop(hearing);
            mta.leave();
            (answers.try_recv().ok(), released, fault)
        })
        .join()
        .expect("the test's thread");
        assert!(answered.is_none(), "{answered:?}");
        assert_eq!(released, 1, "the release asked after the panic is made");
        drop(fault);
    }

    /// The environment variable that makes the test below its own child.
    const RELEASING: &str = "VERBATIM_TEST_RELEASE_ON_A_REFUSING_THREAD";

    /// An element released on a thread marked to release no COM object, as
    /// a reader's main thread is, ends the process in a debug build, with
    /// why on standard error; the same release on the thread before it is
    /// marked does not. The test runs itself as its
    /// child, which makes the release.
    #[test]
    fn an_element_released_on_a_refusing_thread_ends_the_process() {
        if std::env::var_os(RELEASING).is_some() {
            let mta = verbatim_win32::threads::Mta::join().expect("the apartment");
            let live = crate::Live::new(mta, crate::Charge::Unleased).expect("a client");
            let mut api = Recorded::new(live, verbatim_recording::recorder::unrecorded());
            let request = api.cache_request(&Vec::new()).unwrap().unwrap();
            let first = api
                .root_element(&request)
                .unwrap()
                .expect("the desktop's root");
            drop(request);
            let second = first.clone();
            drop(first);
            forbid_com();
            drop(second);
            println!("the release was let through");
            return;
        }
        let output = std::process::Command::new(std::env::current_exe().expect("this test binary"))
            .args([
                "--exact",
                "reader::events::tests::an_element_released_on_a_refusing_thread_ends_the_process",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(RELEASING, "1")
            .output()
            .expect("the child ran");
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        if cfg!(debug_assertions) {
            // `std::process::abort` ends the process by a fast fail.
            assert_eq!(
                output.status.code(),
                Some(0xC000_0409_u32.cast_signed()),
                "{stdout}{stderr}"
            );
            assert!(
                stderr.lines().any(|line| line
                    == "a COM object was released on the thread \"reader::events::tests::an_element_released_on_a_refusing_thread_ends_the_process\", which must stay responsive"),
                "{stderr}"
            );
            assert!(!stdout.contains("the release was let through"), "{stdout}");
        } else {
            assert!(output.status.success(), "{stdout}{stderr}");
        }
    }
}
