//! What Windows' callbacks give a reader's root: the UI Automation handlers
//! its registration thread registers ([`Registering`]) and the `WinEvent`
//! hooks of its hook thread, each building what it heard with the shared
//! builder and routing (`verbatim_reader_rules_rewrite::registration`,
//! `verbatim_reader_rules_rewrite::event`) and handing it to the root's
//! inbox (`books/dev/src/reference/crates/verbatim-reader-windows.md`,
//! "Callbacks and hooks").
//!
//! A callback decides nothing: it stamps what Windows says now and sends
//! it. Each runs on a thread of the apartment with a platform made for it
//! from the process's shared client ([`Hearing`]), an `AddRef`, so no
//! client is made per event. A panic in a UI Automation handler is caught
//! by the handler (`verbatim_uia`'s `com::guarded`), which logs it and
//! drops the event.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc;

use crate::Charge;
use crate::Live;
use verbatim_model::DEFECT_TARGET;
use verbatim_model::event_kind::EventKind;
use verbatim_protocol::api::InputWriter;
use verbatim_protocol::api::{Recorded, UiaSink, WinEventSink};
use verbatim_protocol::peer::{FromListener, FromOutpost, RequestNumber};
use verbatim_reader_rules_rewrite::event::{Heard, hooked_heard};
use verbatim_reader_rules_rewrite::platform::UnopenedElement;
use verbatim_reader_rules_rewrite::registration::{
    self, Desktop, FollowHeard, Following, Of, Registrar,
};
use verbatim_reader_rules_rewrite::role::{FollowRegistered, Hears, ListenerAnswer};
use verbatim_reader_rules_rewrite::win_event::{Hooked, set_hooks};
use verbatim_recording::recorder::Recorder;
use verbatim_uia::{InMta, Uia};
use verbatim_win32::calls;
use verbatim_win32::held_locks::CheckedLock;
use verbatim_win32::threads::{MayBlock, Mta};

use crate::reader::platform::{Element, WinApis};

/// Where callbacks hand what they heard, `D`: the root's inbox.
pub type Deliver<D> = Arc<dyn Fn(D) + Send + Sync>;

/// What every callback of a process shares: the process's one shared
/// client, which each callback holds again for its call (an `AddRef`), and
/// where it hands what it heard, the reader's own kind of delivery.
pub struct Hearing<D> {
    /// The shared client, locked only to take another hold on it.
    shared: Arc<CheckedLock<InMta<Uia>>>,
    deliver: Deliver<D>,
    /// The process's recorder.
    recorder: &'static Recorder,
    /// The writer each callback's platform records its calls through.
    writer: &'static InputWriter,
}

impl<D> Clone for Hearing<D> {
    fn clone(&self) -> Self {
        Self {
            shared: Arc::clone(&self.shared),
            deliver: Arc::clone(&self.deliver),
            recorder: self.recorder,
            writer: self.writer,
        }
    }
}

impl<D> std::fmt::Debug for Hearing<D> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Hearing").finish_non_exhaustive()
    }
}

impl<D> Hearing<D> {
    /// The process's shared client, made on this thread of the apartment,
    /// with callbacks handing what they hear to `deliver`, their calls
    /// recorded through `writer`, `recorder` the process's.
    ///
    /// # Errors
    ///
    /// The COM error when the client cannot be made.
    pub fn new(
        mta: &Mta,
        deliver: Deliver<D>,
        (recorder, writer): (&'static Recorder, &'static InputWriter),
    ) -> windows::core::Result<Self> {
        let shared = InMta::new(mta, Uia::new()?);
        Ok(Self {
            shared: Arc::new(CheckedLock::new(shared)),
            deliver,
            recorder,
            writer,
        })
    }

    /// The process's recorder.
    pub(crate) const fn recorder(&self) -> &'static Recorder {
        self.recorder
    }

    /// The writer the process's recorded calls are written through.
    pub(crate) const fn writer(&self) -> &'static InputWriter {
        self.writer
    }

    /// Another hold on the shared client, for this thread of the apartment.
    pub(crate) fn client(&self, mta: &Mta) -> Uia {
        let shared = self.shared.lock();
        shared.get(mta).share()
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
}

impl Registers for FromListener {
    /// The desktop's.
    type Registration = ();

    fn register(
        registrar: &mut Registrar<WinApis>,
        api: &mut WinApis,
        _: &MayBlock,
        hearing: &Hearing<Heard<Element>>,
        (): (),
    ) -> ListenerAnswer {
        ListenerAnswer::Registered(registrar.desktop(api, |kind| sink(hearing, Desktop, kind)))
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
}

/// The sink of a handler of `of`'s that hears events of `kind`: on UI
/// Automation's thread, with a platform made for the call from the
/// process's shared client, it builds what was heard by the shared routing
/// (`registration::heard`) and hands it to the root.
fn sink<O: Of + Send + Sync + 'static>(
    hearing: &Hearing<O::Delivered<Element>>,
    of: O,
    kind: EventKind,
) -> UiaSink<Element>
where
    O::Delivered<Element>: 'static,
{
    let hearing = hearing.clone();
    UiaSink::new(move |callback| {
        let mta = match Mta::join() {
            Ok(mta) => mta,
            Err(error) => {
                tracing::error!(target: DEFECT_TARGET, %error,
                    "a UI Automation callback's thread could not join the apartment");
                return;
            }
        };
        let uia = hearing.client(&mta);
        let mut platform =
            crate::reader::platform::shared(mta, uia, Charge::Unleased, hearing.writer());
        let delivered = registration::heard(&mut platform, of, kind, callback);
        crate::reader::platform::end(platform).leave();
        if let Some(delivered) = delivered {
            hearing.deliver(delivered);
        }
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
/// that must stay responsive dropped (`Apis::blocking`): each ask the root
/// makes runs there as work of that thread's, after everything asked of it
/// before, through the recorded API with the plan
/// (`registration::Registrar`), so that every handler is added and removed
/// on one thread and no worker waits for a registration
/// (`docs/design/protocol.md`, change 10). The registrar and its API live
/// in that thread's [`SERVED`], under the registrations' id, from the
/// start's work to the end's: a reader has one, a test process several.
pub struct Registering<S: Registers> {
    /// Its registrar's key on the registration thread.
    id: u64,
    /// Each callback's way to the root.
    hearing: Hearing<S::Delivered>,
    /// Where each registration's answer goes, from the registration thread.
    answer: Arc<dyn Fn(S::Answer) + Send + Sync>,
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

thread_local! {
    /// The registrars the registration thread serves, by their
    /// registrations' id, each put by its start's work and taken by its
    /// end's, run on that thread.
    static SERVED: RefCell<BTreeMap<u64, Served>> = const { RefCell::new(BTreeMap::new()) };
}

impl<S: Registers> Registering<S> {
    /// Has the registration thread make its client, and waits until it is
    /// made, so that the root's first registration waits for no start
    /// (`docs/design/protocol.md`, change 10); each answer goes to
    /// `answer`, from the thread.
    ///
    /// # Errors
    ///
    /// The thread could not start, or could not make its client.
    pub fn start(
        hearing: &Hearing<S::Delivered>,
        answer: impl Fn(S::Answer) + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        let (recorder, writer) = (hearing.recorder(), hearing.writer());
        let (ready, started) = mpsc::channel();
        verbatim_uia::Registration::run_queued(Box::new(move |_: &MayBlock| {
            let made = Mta::join().and_then(|mta| Live::new(mta, Charge::Unleased));
            let _ = ready.send(made.map(|live| {
                let served = Served {
                    registrar: Registrar::default(),
                    api: Recorded::new(live, writer),
                };
                // The thread's table mints the id, one past its last, so
                // that no live registrations share one.
                SERVED.with_borrow_mut(|registrars| {
                    let id = registrars
                        .last_key_value()
                        .map_or(1, |(last, _)| last.wrapping_add(1));
                    registrars.insert(id, served);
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
                recorder,
            }),
            Ok(Err(error)) => Err(std::io::Error::other(error)),
            Err(mpsc::RecvError) => Err(std::io::Error::other(
                "the registration thread ended before its client was made",
            )),
        }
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

    /// Writes `asked` in a `send` line, and has the thread take and make it,
    /// after everything asked of the thread before. Work the thread cannot
    /// take is kept, with its elements, never released on this thread.
    fn ask(&self, asked: Asked<S>) {
        let stamped = self.recorder.send(asked);
        let hearing = self.hearing.clone();
        let answer = Arc::clone(&self.answer);
        let (id, recorder) = (self.id, self.recorder);
        let work = move |may_block: &MayBlock| {
            SERVED.with_borrow_mut(|registrars| {
                let Some(Served { registrar, api }) = registrars.get_mut(&id) else {
                    tracing::error!(target: DEFECT_TARGET,
                        "a reader's ask reached the registration thread outside its registrations' life; it is kept");
                    std::mem::forget(stamped);
                    return;
                };
                take::<S>(registrar, api, may_block, &hearing, &*answer, recorder.take(stamped));
            });
        };
        if let Err(error) = verbatim_uia::Registration::run_queued(Box::new(work)) {
            // The thread ends only at the process's end.
            tracing::error!(target: DEFECT_TARGET, %error,
                "the registration thread ended before the reader's end; the ask is kept");
        }
    }

    /// Ends the registrations after everything asked before: every one
    /// removed, which waits for running callbacks, and waits for it.
    pub fn end(self) {
        let (ended, waited) = mpsc::channel();
        let id = self.id;
        let work = move |_: &MayBlock| {
            if let Some(Served { registrar, mut api }) =
                SERVED.with_borrow_mut(|registrars| registrars.remove(&id))
            {
                registrar.end(&mut api);
                crate::reader::platform::end_api(api).leave();
            } else {
                tracing::error!(target: DEFECT_TARGET,
                    "a reader's registrations were ended twice on the registration thread");
            }
            let _ = ended.send(());
        };
        match verbatim_uia::Registration::run_queued(Box::new(work)) {
            Ok(()) => {
                let _ = waited.recv();
            }
            Err(error) => tracing::error!(target: DEFECT_TARGET, %error,
                "the registration thread ended before the reader's end"),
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
            answer(S::register(
                registrar,
                api,
                may_block,
                hearing,
                registration,
            ));
        }
        Asked::Unregister(number) => registrar.unfollow(api, number),
        Asked::Release(elements) => {
            for element in elements {
                drop(element.open(may_block));
            }
        }
    }
}

pub use verbatim_reader_rules_rewrite::win_event::LISTENER_KINDS;

/// The hook thread: a message loop at the event thread's high priority,
/// whose hooks are the listener's kinds over the desktop, each set through
/// the recorded API with a sink that filters and builds what it heard with
/// window functions alone, its gate refusing every counted call
/// ([`Charge::Refusing`]). Dropping it ends the
/// thread, which removes the hooks. An outpost has none: the listener alone
/// watches a window's destruction (`docs/design/protocol.md`, change 8).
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
    /// desktop.
    ///
    /// # Errors
    ///
    /// Why the thread could not start or the hooks could not be set.
    pub fn start(hearing: &Hearing<Heard<Element>>) -> Result<Self, String> {
        let hearing = hearing.clone();
        let thread = verbatim_ia2::sink_hook::HookThread::spawn("verbatim-event", move || {
            let mta = Mta::join().map_err(|error| {
                format!("the hook thread could not join the apartment: {error}")
            })?;
            let uia = hearing.client(&mta);
            let platform = Rc::new(RefCell::new(crate::reader::platform::shared(
                mta,
                uia,
                Charge::Refusing,
                hearing.writer(),
            )));
            forbid_com();
            let sink = |hooked: Hooked| {
                let platform = Rc::clone(&platform);
                let hearing = hearing.clone();
                WinEventSink::new(move |callback| {
                    // Each event arrives from the loop, never inside
                    // another's handling or a hook's setting.
                    let Ok(mut platform) = platform.try_borrow_mut() else {
                        tracing::error!(target: DEFECT_TARGET,
                            "a WinEvent arrived while the hook thread's platform was in use; it is dropped");
                        return;
                    };
                    if let Some(heard) =
                        hooked_heard(&mut platform, hooked, LISTENER_KINDS, callback)
                    {
                        hearing.deliver(heard);
                    }
                })
            };
            let hooks = set_hooks(platform.borrow_mut().api(), LISTENER_KINDS, sink)
                .map_err(|failed| format!("the listener's hooks could not be set: {failed:?}"))?;
            // The hooks first, then the platform their sinks share.
            Ok((hooks, platform))
        })?;
        Ok(Self { _thread: thread })
    }
}

#[cfg(test)]
mod tests {
    use verbatim_ia2::{LISTENER_SUBSCRIPTIONS, WinEvent, tell_kind};

    use verbatim_reader_rules_rewrite::event::FOLLOWED;

    use super::{LISTENER_KINDS, forbid_com};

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
            let uia = verbatim_uia::Uia::new().expect("a client");
            let mut platform = crate::reader::platform::shared(
                mta,
                uia,
                crate::Charge::Unleased,
                &verbatim_protocol::api::UNRECORDED,
            );
            let api = platform.api();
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

    /// The outpost follows the focus's properties UI Automation's own list
    /// names, in its order.
    #[test]
    fn the_followed_properties_are_the_focus_properties() {
        let followed: Vec<i32> = FOLLOWED.iter().map(|(id, _)| *id).collect();
        let focus: Vec<i32> = verbatim_uia::FOCUS_PROPERTIES
            .iter()
            .map(|id| id.0)
            .collect();
        assert_eq!(followed, focus);
    }

    /// The listener hooks exactly the kinds it tells Core of, of those the
    /// hook knows.
    #[test]
    fn the_listener_hooks_every_kind_it_tells() {
        let told: Vec<_> = LISTENER_SUBSCRIPTIONS
            .iter()
            .copied()
            .filter(|&kind| {
                let event = WinEvent {
                    kind,
                    event: 0,
                    hwnd: 0,
                    id_object: 0,
                    id_child: 0,
                    thread: 0,
                    time: 0,
                    raised_ms_ago: 0,
                };
                tell_kind(&event).is_some()
            })
            .collect();
        assert_eq!(told, LISTENER_KINDS);
    }
}
