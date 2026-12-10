//! What Windows' callbacks give a reader's root: the UI Automation handlers
//! of its registrations and the `WinEvent` hooks of its hook thread, each
//! building what it heard with the shared builder
//! (`verbatim_reader_rules_rewrite::event`) and handing it to the root's
//! inbox (`books/dev/src/reference/crates/verbatim-reader-windows.md`,
//! "Callbacks and hooks").
//!
//! A callback decides nothing: it stamps what Windows says now and sends
//! it. Each runs on a thread of the apartment with a platform made for it
//! from the process's shared client ([`Hearing`]), an `AddRef`, so no
//! client is made per event. A panic in a UI Automation handler is caught
//! by the registration's handler (`verbatim_uia`'s `com::guarded`), which
//! logs it and drops the event.

use std::sync::Arc;

use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    IUIAutomationElement, UIA_ControllerForPropertyId,
    UIA_ExpandCollapseExpandCollapseStatePropertyId, UIA_HelpTextPropertyId,
    UIA_IsEnabledPropertyId, UIA_NamePropertyId, UIA_RangeValueValuePropertyId,
    UIA_ToggleToggleStatePropertyId, UIA_ValueValuePropertyId,
};
use windows::core::AgileReference;

use verbatim_ia2::{WinEvent, WinEventKind};
use verbatim_model::event_kind::{EventKind, Source as KindSource, Teller};
use verbatim_model::peer::RequestNumber;
use verbatim_model::peer::window::TellWindow;
use verbatim_model::peer::{AppFailure, FollowGroup, MsaaIds};
use verbatim_model::property::PropertyId;
use verbatim_model::{DEFECT_TARGET, WindowHandle};
use verbatim_reader_rules_rewrite::event::{
    Heard, NotHeard, acceptance, uia_cache, uia_heard, win_heard,
};
use verbatim_reader_rules_rewrite::platform::{Call, CallError, UnopenedElement, Value};
use verbatim_reader_rules_rewrite::registration::Following;
use verbatim_reader_rules_rewrite::role::FollowRegistered;
use verbatim_uia::{
    ById, Group, InMta, Keyed, Part, Registration, Reply, Scope, Subscription, Uia,
};
use verbatim_win32::calls::{self, Charge};
use verbatim_win32::held_locks::CheckedLock;
use verbatim_win32::threads::{MayBlock, Mta};

use crate::platform::{CallsOnly, Element, UIA, WinPlatform, failure};

/// What an outpost's callback hands its root: an event of an element it
/// follows under request `number`, with the facts of its nearest window.
/// The listener's callbacks hand the event alone.
#[derive(serde::Serialize, Debug)]
pub struct FollowHeard {
    /// The follow's request.
    pub number: RequestNumber,
    /// The facts of the followed element's nearest window.
    pub window: TellWindow,
    /// The event.
    pub heard: Heard<Element>,
}

/// Where callbacks hand what they heard, `D`: the root's inbox.
pub type Deliver<D> = Arc<dyn Fn(D) + Send + Sync>;

/// What every callback of a process shares: the process's one shared
/// client, which each callback holds again for its call (an `AddRef`), and
/// where it hands what it heard, the reader's own kind of delivery.
pub struct Hearing<D> {
    /// The shared client, locked only to take another hold on it.
    shared: Arc<CheckedLock<InMta<Uia>>>,
    deliver: Deliver<D>,
}

impl<D> Clone for Hearing<D> {
    fn clone(&self) -> Self {
        Self {
            shared: Arc::clone(&self.shared),
            deliver: Arc::clone(&self.deliver),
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
    /// with callbacks handing what they hear to `deliver`.
    ///
    /// # Errors
    ///
    /// The COM error when the client cannot be made.
    pub fn new(mta: &Mta, deliver: Deliver<D>) -> windows::core::Result<Self> {
        let shared = InMta::new(mta, Uia::new()?);
        Ok(Self {
            shared: Arc::new(CheckedLock::new(shared)),
            deliver,
        })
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

/// A call gate whose charge is always dead: installed on a thread that must
/// stay responsive, such as the root's and the hook thread's, so that a
/// call into an application from one fails with the gate's error rather
/// than blocking it. Window functions are not counted calls, and pass. The
/// gate is asked only before a counted call, so each refusal is a defect
/// and is logged as one: no path of these threads makes such a call.
#[derive(Debug)]
pub struct Refusing;

impl Charge for Refusing {
    fn is_dead(&self) -> bool {
        true
    }

    fn refused(&self) {
        tracing::error!(target: DEFECT_TARGET,
            thread = std::thread::current().name().unwrap_or(""),
            "a counted call on a thread that must stay responsive was refused");
    }
}

/// Installs the refusing gate ([`Refusing`]) on this thread, and marks it
/// as one that releases no COM object of an application's
/// (`calls::forbid_com`).
pub fn refuse_calls() {
    calls::install(Arc::new(Refusing));
    calls::forbid_com();
}

/// Whom a UI Automation handler's events are about, which names what its
/// callback hands the root.
trait Of: Copy + Send + Sync + 'static {
    /// What the callback hands the root.
    type Delivered;

    /// Builds what was heard of `sender`, on the callback's thread.
    fn heard(
        self,
        platform: &mut WinPlatform<CallsOnly>,
        kind: EventKind,
        sender: Element,
        change: Option<(PropertyId, Result<Value, AppFailure>)>,
    ) -> Result<Self::Delivered, NotHeard>;
}

/// The desktop's registration, the listener's.
#[derive(Clone, Copy, Debug)]
struct Desktop;

impl Of for Desktop {
    type Delivered = Heard<Element>;

    fn heard(
        self,
        platform: &mut WinPlatform<CallsOnly>,
        kind: EventKind,
        sender: Element,
        change: Option<(PropertyId, Result<Value, AppFailure>)>,
    ) -> Result<Heard<Element>, NotHeard> {
        uia_heard(platform, kind, (sender, None), change)
    }
}

/// An outpost's follow, by its request, of an element in this nearest
/// window.
#[derive(Clone, Copy, Debug)]
struct Follow(RequestNumber, WindowHandle);

impl Of for Follow {
    type Delivered = FollowHeard;

    fn heard(
        self,
        platform: &mut WinPlatform<CallsOnly>,
        kind: EventKind,
        sender: Element,
        change: Option<(PropertyId, Result<Value, AppFailure>)>,
    ) -> Result<FollowHeard, NotHeard> {
        let Self(number, window) = self;
        let facts = Ok(acceptance(platform, window));
        let heard = uia_heard(platform, kind, (sender, Some(window)), change)?;
        Ok(FollowHeard {
            number,
            window: facts,
            heard,
        })
    }
}

/// The properties an outpost follows on the focus, each by UI Automation's
/// id, with the property Core is told of when it changes
/// (`verbatim_uia::FOCUS_PROPERTIES`, NVDA's local group's properties).
const FOLLOWED: [(i32, PropertyId); 8] = [
    (UIA_NamePropertyId.0, PropertyId::Name),
    (UIA_ValueValuePropertyId.0, PropertyId::Value),
    (UIA_RangeValueValuePropertyId.0, PropertyId::RangeValue),
    (UIA_ToggleToggleStatePropertyId.0, PropertyId::States),
    (UIA_IsEnabledPropertyId.0, PropertyId::States),
    (
        UIA_ExpandCollapseExpandCollapseStatePropertyId.0,
        PropertyId::States,
    ),
    (UIA_HelpTextPropertyId.0, PropertyId::Description),
    (UIA_ControllerForPropertyId.0, PropertyId::Suggestions),
];

/// UI Automation's event id of a kind that comes from one.
fn uia_event(kind: EventKind) -> Option<i32> {
    match kind.entry().source {
        KindSource::Uia(event) => Some(event),
        KindSource::WinEvent(_)
        | KindSource::WinEventOfObject { .. }
        | KindSource::UiaPropertyOf(_)
        | KindSource::TerminalSignals
        | KindSource::HungWindow => None,
    }
}

/// The ids an event of `kind` telling a change of each of `changed` is
/// cached with: what [`uia_heard`] reads.
fn cache(kind: EventKind, changed: &[PropertyId]) -> Arc<[i32]> {
    let mut ids = uia_cache(kind, None);
    for property in changed {
        ids.extend(uia_cache(kind, Some(*property)));
    }
    ids.sort_unstable();
    ids.dedup();
    ids.into()
}

/// What a UI Automation handler does with an event of `kind` whose sender
/// is `raw`, filled by a cache request of `ids`: builds what was heard on
/// this callback thread, with a platform made for the call, and hands it
/// to the root. It makes no call into the application: the sender's
/// properties come from the event's cache, and a follow's window is the
/// one its registration was given, whose facts are window functions'.
fn heard_uia<O: Of>(
    hearing: &Hearing<O::Delivered>,
    of: O,
    (kind, ids): (EventKind, &[i32]),
    raw: &IUIAutomationElement,
    change: Option<(PropertyId, Result<Value, AppFailure>)>,
) {
    let mta = match Mta::join() {
        Ok(mta) => mta,
        Err(error) => {
            tracing::error!(target: DEFECT_TARGET, %error,
                "a UI Automation callback's thread could not join the apartment");
            return;
        }
    };
    let mut platform = WinPlatform::shared(mta, hearing, CallsOnly);
    let sender = platform.delivered(ById::delivered(raw.clone(), ids));
    let delivered = of.heard(&mut platform, kind, sender, change);
    platform.end().leave();
    match delivered {
        Ok(delivered) => hearing.deliver(delivered),
        // A refusal on a callback thread, which has no gate, is a defect.
        Err(NotHeard::NoRuntimeId(CallError::Refused)) => {
            tracing::error!(target: DEFECT_TARGET, ?kind,
                "a read of an event's sender's runtime id was refused; the event is dropped");
        }
        Err(NotHeard::NoRuntimeId(
            error @ (CallError::Gone | CallError::Failed(_) | CallError::Defect),
        )) => {
            tracing::debug!(?kind, ?error, "an event's sender's runtime id was not read");
        }
        Err(NotHeard::NoProcess) => {
            tracing::debug!(?kind, "Windows names no process for an event's sender");
        }
        Err(NotHeard::Gone) => {
            tracing::debug!(?kind, "an event's sender was gone as its cache was read");
        }
        Err(NotHeard::Refused) => {
            tracing::error!(target: DEFECT_TARGET, ?kind,
                "a read of an event's cache was refused; the event is dropped");
        }
        // Logged on the defect target where it was found.
        Err(NotHeard::Defect) => {
            tracing::debug!(?kind, "an event whose cache read was a defect is dropped");
        }
    }
}

/// What a failed registration says, logged here, where the registration
/// thread answers it (`books/dev/src/reference/crates/verbatim-reader-windows.md`, "The Windows `Platform`").
fn registration_failed(error: &windows::core::Error) -> CallError {
    let error = failure(UIA, error);
    error.log_taken("a registration failed; its maker is answered");
    error
}

/// A part that hears automation event `kind`.
fn event_part<O: Of>(hearing: &Hearing<O::Delivered>, of: O, kind: EventKind) -> Option<Part> {
    let event = uia_event(kind)?;
    let ids = cache(kind, &[]);
    let hearing = hearing.clone();
    let cached = Arc::clone(&ids);
    let callback = Arc::new(move |element: &IUIAutomationElement| {
        heard_uia(&hearing, of, (kind, &cached), element, None);
    });
    let subscription = Subscription::Event {
        event: windows::Win32::UI::Accessibility::UIA_EVENT_ID(event),
        callback,
    };
    Some(Part::by_ids(subscription, &ids))
}

/// The parts of the desktop's registration, the listener's: the focus
/// handler and the global group's automation events.
// TODO(port): the global group's notifications and progress bars' range
// values, whose payloads the shared builder makes none of yet, as the
// replay tells none of them (the slices after the focus slice).
fn desktop_parts(hearing: &Hearing<Heard<Element>>) -> Vec<Part> {
    let mut parts = Vec::new();
    let focus_ids = cache(EventKind::UiaFocus, &[]);
    let focused = hearing.clone();
    let cached = Arc::clone(&focus_ids);
    let focus = Subscription::Focus {
        callback: Arc::new(move |element: &IUIAutomationElement| {
            heard_uia(
                &focused,
                Desktop,
                (EventKind::UiaFocus, &cached),
                element,
                None,
            );
        }),
    };
    parts.push(Part::by_ids(focus, &focus_ids));
    let global = verbatim_model::event_kind::EVENT_KINDS
        .iter()
        .filter(|entry| entry.teller == Teller::ListenerGlobalGroup)
        .filter(|entry| matches!(entry.source, KindSource::Uia(_)))
        .filter(|entry| entry.kind != EventKind::UiaNotification);
    parts.extend(global.filter_map(|entry| event_part(hearing, Desktop, entry.kind)));
    parts
}

/// The parts of an outpost's follow under request `number` of an element
/// whose nearest window is `window`: the followed properties' changes, the
/// caret's, and the text's, which only the extended groups hold.
// TODO(port): a terminal's signals (`Source::TerminalSignals`), with the
// terminal phase.
fn follow_parts(
    hearing: &Hearing<FollowHeard>,
    number: RequestNumber,
    window: WindowHandle,
) -> Vec<Part> {
    let of = Follow(number, window);
    let changed: Vec<PropertyId> = FOLLOWED.iter().map(|(_, property)| *property).collect();
    let ids = cache(EventKind::UiaPropertyChanged, &changed);
    let heard = hearing.clone();
    let cached = Arc::clone(&ids);
    let callback = Arc::new(
        move |element: &IUIAutomationElement, id: i32, value: &VARIANT| {
            let Some((_, property)) = FOLLOWED.iter().find(|(each, _)| *each == id) else {
                return;
            };
            // A value of a type the readers do not read tells the change
            // with its value unread.
            let value = crate::platform::new_value(value);
            let kind = EventKind::UiaPropertyChanged;
            heard_uia(
                &heard,
                of,
                (kind, &cached),
                element,
                Some((*property, value)),
            );
        },
    );
    let properties = FOLLOWED
        .iter()
        .map(|(id, _)| windows::Win32::UI::Accessibility::UIA_PROPERTY_ID(*id));
    let watched = Subscription::PropertyValues {
        properties: properties.collect(),
        callback,
    };
    let mut parts = vec![Part::by_ids(watched, &ids)];
    if let Some(caret) = event_part(hearing, of, EventKind::UiaTextSelectionChanged) {
        parts.push(caret.text_events());
    }
    if let Some(text) = event_part(hearing, of, EventKind::UiaTextChanged) {
        parts.push(text.extended().text_events());
    }
    parts
}

/// The group a follow's element is given.
const fn group(group: FollowGroup) -> Group {
    match group {
        FollowGroup::Base => Group::Base,
        FollowGroup::Extended | FollowGroup::Terminal { console: false } => Group::Extended,
        FollowGroup::Terminal { console: true } => Group::ExtendedWithoutTextEvents,
    }
}

/// The key of the listener's one desktop registration, made at its start:
/// no follow's, whose request numbers are never 0.
const DESKTOP_KEY: u64 = 0;

/// Has the process's registration thread make the desktop's registration,
/// the listener's, by its key, after everything asked of it before,
/// without waiting, and gives its one answer to `answer`
/// (`docs/design/protocol.md`, change 10).
pub fn register_desktop(
    hearing: &Hearing<Heard<Element>>,
    answer: impl FnOnce(Call<()>) + Send + 'static,
) {
    let hearing = hearing.clone();
    let reply = Reply::new(move |made: windows::core::Result<()>| {
        answer(made.map_err(|error| registration_failed(&error)));
    });
    let prepare = move |_: &Mta, _: &MayBlock| {
        let parts = desktop_parts(&hearing);
        let (scope, group) = (Scope::Desktop, Group::Base);
        Ok(vec![Keyed {
            parts,
            scope,
            group,
        }])
    };
    Registration::open_answering(DESKTOP_KEY, prepare, reply);
}

/// Has the process's registration thread make an outpost's follow by its
/// number, each element with its nearest window, after everything asked
/// of it before, without waiting, and gives its one answer to `answer`
/// (`docs/design/protocol.md`, change 10). The registration thread takes
/// every followed element before it makes any agile reference, so that
/// one that fails leaves none unopened, and releases them, so the
/// calling thread makes no UI Automation call and releases no object.
pub fn register_follow(
    hearing: &Hearing<FollowHeard>,
    following: Following<Element>,
    answer: impl FnOnce(FollowRegistered) + Send + 'static,
) {
    let hearing = hearing.clone();
    let Following {
        number,
        elements,
        group: followed,
    } = following;
    let reply = Reply::new(move |made: windows::core::Result<()>| {
        answer(FollowRegistered {
            number,
            made: made.map_err(|error| registration_failed(&error)),
        });
    });
    let prepare = move |mta: &Mta, may_block: &MayBlock| {
        let arrived: Vec<_> = elements
            .into_iter()
            .map(|followed| (followed.window, followed.element.open(may_block)))
            .collect();
        let each = arrived.into_iter().map(|(window, element)| {
            let agile = AgileReference::new(element.of(mta).element())?;
            Ok(Keyed {
                parts: follow_parts(&hearing, number, window),
                scope: Scope::Elements(vec![agile]),
                group: group(followed),
            })
        });
        each.collect()
    };
    Registration::open_answering(number.0.get(), prepare, reply);
}

/// Has the registration thread remove the follow `number`'s registration,
/// after everything asked of it before, without waiting.
pub fn unregister(number: RequestNumber) {
    Registration::close_key_queued(number.0.get());
}

/// Has the registration thread release `elements`, which no worker keeps,
/// after everything asked of it before, without waiting.
pub fn release(elements: Vec<UnopenedElement<Element>>) {
    Registration::release_queued(Box::new(move |may_block: &MayBlock| {
        for element in elements {
            drop(element.open(may_block));
        }
    }));
}

/// The `WinEvent` kinds the listener hooks: every kind it tells Core of
/// (`verbatim_ia2::tell_kind`). The console host's events, which the
/// consoles' thread watch hooks, are later work with the terminal phase.
pub const LISTENER_KINDS: &[WinEventKind] = &[
    WinEventKind::Focus,
    WinEventKind::Foreground,
    WinEventKind::ValueChange,
    WinEventKind::StateChange,
    WinEventKind::NameChange,
    WinEventKind::DescriptionChange,
    WinEventKind::Selection,
    WinEventKind::SelectionAdd,
    WinEventKind::SelectionRemove,
    WinEventKind::SelectionWithin,
    WinEventKind::MenuStart,
    WinEventKind::MenuPopupStart,
    WinEventKind::MenuPopupEnd,
    WinEventKind::MenuEnd,
    WinEventKind::SwitchEnd,
    WinEventKind::Destroy,
    WinEventKind::Alert,
    WinEventKind::Show,
    WinEventKind::OtherShow,
    WinEventKind::Hide,
    WinEventKind::Caret,
    WinEventKind::ShellForeground,
    WinEventKind::DesktopSwitch,
];

/// The hook thread: `verbatim_ia2`'s event thread, at its high priority,
/// with the listener's kinds over the desktop, its callbacks building what
/// they heard with window functions alone, under the refusing gate.
/// Dropping it ends the thread. An outpost has none: the listener alone
/// watches a window's destruction (`docs/design/protocol.md`, change 8).
pub struct Hooks {
    _thread: verbatim_ia2::event_thread::EventThread,
}

impl std::fmt::Debug for Hooks {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Hooks").finish_non_exhaustive()
    }
}

impl Hooks {
    /// Starts the hook thread and installs the listener's hooks, over the
    /// desktop.
    ///
    /// # Errors
    ///
    /// The hooks' error when they cannot be installed.
    pub fn start(hearing: &Hearing<Heard<Element>>) -> Result<Self, String> {
        let hearing = hearing.clone();
        let make = Arc::new(move || {
            let hearing = hearing.clone();
            let platform = Mta::join().map(|mta| WinPlatform::shared(mta, &hearing, CallsOnly));
            let platform = match platform {
                Ok(platform) => Some(std::cell::RefCell::new(platform)),
                Err(error) => {
                    tracing::error!(target: DEFECT_TARGET, %error,
                        "the hook thread could not join the apartment; it hears nothing");
                    None
                }
            };
            refuse_calls();
            let win_event: verbatim_ia2::WinEventCallback = Box::new(move |event, _| {
                let Some(platform) = &platform else {
                    return;
                };
                if let Some(heard) = heard_win(&mut platform.borrow_mut(), &event) {
                    hearing.deliver(heard);
                }
            });
            verbatim_ia2::event_thread::EventHandlers {
                win_event,
                nudge: None,
                timer: None,
            }
        });
        let thread = verbatim_ia2::event_thread::EventThread::spawn(LISTENER_KINDS, make)
            .map_err(|error| format!("the hook thread could not start: {error}"))?;
        // Process 0: every process's events.
        thread.hook(0)?;
        Ok(Self { _thread: thread })
    }
}

/// What the listener's `WinEvent` callback hands the root, if anything.
fn heard_win(platform: &mut WinPlatform<CallsOnly>, event: &WinEvent) -> Option<Heard<Element>> {
    let kind = verbatim_ia2::tell_kind(event)?;
    let ids = MsaaIds {
        window: WindowHandle::from(event.hwnd),
        object: event.id_object,
        child: event.id_child,
    };
    win_heard(platform, kind, ids)
}

#[cfg(test)]
mod tests {
    use verbatim_ia2::{LISTENER_SUBSCRIPTIONS, WinEvent, tell_kind};

    use super::{FOLLOWED, LISTENER_KINDS, refuse_calls};
    use crate::platform::Element;

    /// The environment variable that makes the test below its own child.
    const RELEASING: &str = "VERBATIM_TEST_RELEASE_ON_A_REFUSING_THREAD";

    /// An element released on a thread under the refusing gate, as a
    /// reader's main thread is, ends the process in a debug build, with
    /// why on standard error; the same release on a thread without the
    /// gate, before it is installed, does not. The test runs itself as its
    /// child, which makes the release.
    #[test]
    fn an_element_released_on_a_refusing_thread_ends_the_process() {
        if std::env::var_os(RELEASING).is_some() {
            let mta = verbatim_win32::threads::Mta::join().expect("the apartment");
            let uia = verbatim_uia::Uia::new().expect("a client");
            let root = uia.root_element().expect("the desktop's root");
            let first = Element::new(&mta, verbatim_uia::ById::delivered(root, &[]));
            let second = first.clone();
            drop(first);
            refuse_calls();
            drop(second);
            println!("the release was let through");
            return;
        }
        let output = std::process::Command::new(std::env::current_exe().expect("this test binary"))
            .args([
                "--exact",
                "events::tests::an_element_released_on_a_refusing_thread_ends_the_process",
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
                    == "a COM object was released on the thread \"events::tests::an_element_released_on_a_refusing_thread_ends_the_process\", which must stay responsive"),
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
