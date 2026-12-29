//! The `WinEvent` hook's filter, in neutral code: the event each raw
//! `WinEvent` is told as, which events NVDA's tests before any window's class
//! drop, the object an event is delivered on, and the rules that refuse one; and the
//! listener's hooks, each set through the recorded API with a sink that runs the filter there. The
//! filter's reads go through `WindowsApi`, recorded live and answered from
//! a recording in replay, so one copy of each rule runs live and replayed.

use std::convert::Infallible;

use verbatim_log::{self as log, Category};
use verbatim_model::class::Class;
use verbatim_model::objects::{MsaaIds, objid};
use verbatim_model::{TraceId, WindowHandle};
use verbatim_protocol::peer::{EventStamp, EventThread, Time, WinEvent as Told, WinEventTell};
use verbatim_rule_matcher::{
    Answer as FactAnswer, EarlyEvent, EarlyWindow, Happened, WindowJudge, WindowOutcome,
};
use verbatim_rule_types::{
    Applications, EarlyRefusal, Event, ListenerRules, MsaaKind, Named, RulesGeneration,
};
use verbatim_windows_calls::api::msaa::numbers::event;
use verbatim_windows_calls::api::route::Route;
use verbatim_windows_calls::api::{
    ClockApi, HandOff, Held, HookScope, Missed, MsaaCallback, WinEventApi, WinEventSink,
    WindowsApi, Witnessed,
};

use verbatim_windows_calls::object::ObjectId;

use crate::platform::Read;

/// `CHILDID_SELF`.
pub const CHILDID_SELF: i32 = 0;

/// `IA2_EVENT_DOCUMENT_LOAD_COMPLETE` (`AccessibleEventID.idl`).
pub const IA2_EVENT_DOCUMENT_LOAD_COMPLETE: u32 = 0x105;
/// `IA2_EVENT_OBJECT_ATTRIBUTE_CHANGED`.
pub const IA2_EVENT_OBJECT_ATTRIBUTE_CHANGED: u32 = 0x110;
/// `IA2_EVENT_PAGE_CHANGED`.
pub const IA2_EVENT_PAGE_CHANGED: u32 = 0x111;
/// `IA2_EVENT_TEXT_CARET_MOVED`.
pub const IA2_EVENT_TEXT_CARET_MOVED: u32 = 0x11B;

/// A `WinEvent` as Windows delivered it to a hook, raw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawWinEvent {
    /// Its raw event id.
    pub event: u32,
    /// Its window.
    pub hwnd: isize,
    /// Its `idObject`.
    pub id_object: i32,
    /// Its `idChild`.
    pub id_child: i32,
}

/// The refusals a hook of the listener's judges a `WinEvent` by, made of the rules the
/// listener was given: those for any program, whose program the hook does not know,
/// that name a kind of MSAA's.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HookRefusals {
    generation: RulesGeneration,
    refusals: Vec<Named<EarlyRefusal>>,
}

/// The refusals a hand-over from the listener's root to its hook thread carries.
impl HandOff for HookRefusals {
    fn route(&self) -> Route {
        Route::RootToHooks
    }
}

/// An outpost sets no hook, and so has none.
impl From<Infallible> for HookRefusals {
    fn from(none: Infallible) -> Self {
        match none {}
    }
}

impl HookRefusals {
    /// Those of `rules`.
    #[must_use]
    pub fn of(rules: &ListenerRules) -> Self {
        let any = |programs: &Applications| *programs == Applications::Any;
        let refusals = rules.refusals.iter();
        let refusals = refusals.filter(|each| any(&each.programs) && names_msaa(&each.rule.rule));
        Self {
            generation: rules.windows.generation,
            refusals: refusals.map(|each| each.rule.clone()).collect(),
        }
    }

    /// The generation of the rules they are of.
    #[must_use]
    pub const fn generation(&self) -> RulesGeneration {
        self.generation
    }

    /// Whether a rule refuses the event `told` of `ids`, whose window's real class is
    /// `class`, with no call. One that a rule cannot decide by those is told:
    /// `Core::supported` lets no rule ask for more.
    fn refuse(&self, told: Told, ids: MsaaIds, class: &Class) -> bool {
        if self.refusals.is_empty() {
            return false;
        }
        let Some(happened) = happened(told, ids) else {
            return false;
        };
        let event = EarlyEvent {
            happened: &happened,
            window: EarlyWindow::Raw(class),
            texts: &[],
        };
        let judge = WindowJudge {
            rules: std::iter::empty(),
            windows_build: FactAnswer::Unreadable,
            version: None,
        };
        matches!(
            judge.refusal(event, self.refusals.iter()),
            WindowOutcome::Judged(Some(_))
        )
    }
}

/// Whether a refusal names a kind of MSAA's events.
fn names_msaa(refusal: &EarlyRefusal) -> bool {
    match refusal {
        EarlyRefusal::ByWindow { events, .. } => {
            events.iter().any(|event| matches!(event, Event::Msaa(_)))
        }
        EarlyRefusal::ByMsaa { .. } => true,
        EarlyRefusal::ByUia { .. } => false,
    }
}

/// What the rules know of the event `told` of `ids`, `None` for a kind that no rule
/// is judged on (a destroy, by `Core::supported`, or one that none can name), which a
/// rule for `any` kind leaves too, where NVDA's drops by class alone take it. None of
/// these has an object id above 0 in an Excel window, where a caret's and a scroll
/// bar's are below it, and a console's window has a class of its own.
const fn happened(told: Told, ids: MsaaIds) -> Option<Happened> {
    let kind = match told {
        Told::Focus => MsaaKind::Focus,
        Told::Foreground => MsaaKind::Foreground,
        Told::MenuStart | Told::PopupStart => MsaaKind::MenuStart,
        Told::MenuEnd | Told::PopupEnd => MsaaKind::MenuEnd,
        Told::Alert => MsaaKind::Alert,
        Told::NameChange => MsaaKind::NameChange,
        Told::ValueChange => MsaaKind::ValueChange,
        Told::StateChange => MsaaKind::StateChange,
        Told::DescriptionChange => MsaaKind::DescriptionChange,
        Told::Selection => MsaaKind::Selection,
        Told::SelectionAdd => MsaaKind::SelectionAdd,
        Told::SelectionRemove => MsaaKind::SelectionRemove,
        Told::SelectionWithin => MsaaKind::SelectionWithin,
        Told::Show => MsaaKind::Show,
        Told::Hide => MsaaKind::Hide,
        Told::LiveRegionChange => MsaaKind::LiveRegionChange,
        Told::DesktopSwitch { .. }
        | Told::Destroy
        | Told::ScrollingStart
        | Told::SwitchEnd
        | Told::SystemCaret
        | Told::Ia2CaretMoved
        | Told::Ia2DocumentLoadComplete
        | Told::Ia2AttributeChanged
        | Told::Ia2PageChanged
        | Told::ConsoleCaret
        | Told::ConsoleUpdateRegion
        | Told::ConsoleUpdateSimple
        | Told::ConsoleUpdateScroll
        | Told::ConsoleLayout => return None,
    };
    Some(Happened::Msaa {
        kind,
        object_id: ids.object,
        child_id: ids.child,
    })
}

/// The `WinEvent`s the listener hooks, each by its raw id with the event it
/// is told as: every event of NVDA's map
/// (`IAccessibleHandler/internalWinEventHandler.py` 34 to 63, 217), its
/// location change taken for the system caret's alone. A desktop switch's
/// input desktop is read as it is heard ([`listened`]). The virtual
/// desktop's name is a name change of the desktop window
/// (`GetDesktopWindow`), which csrss.exe raises at each switch.
pub const LISTENER_EVENTS: [(u32, Told); 27] = [
    (
        event::SYSTEM_DESKTOPSWITCH,
        Told::DesktopSwitch {
            input_desktop_open: false,
        },
    ),
    (event::SYSTEM_FOREGROUND, Told::Foreground),
    (event::SYSTEM_ALERT, Told::Alert),
    (event::SYSTEM_MENUSTART, Told::MenuStart),
    (event::SYSTEM_MENUEND, Told::MenuEnd),
    (event::SYSTEM_MENUPOPUPSTART, Told::PopupStart),
    (event::SYSTEM_MENUPOPUPEND, Told::PopupEnd),
    (event::SYSTEM_SCROLLINGSTART, Told::ScrollingStart),
    (event::SYSTEM_SWITCHEND, Told::SwitchEnd),
    (event::OBJECT_FOCUS, Told::Focus),
    (event::OBJECT_SHOW, Told::Show),
    (event::OBJECT_HIDE, Told::Hide),
    (event::OBJECT_DESTROY, Told::Destroy),
    (event::OBJECT_DESCRIPTIONCHANGE, Told::DescriptionChange),
    (event::OBJECT_LOCATIONCHANGE, Told::SystemCaret),
    (event::OBJECT_NAMECHANGE, Told::NameChange),
    (event::OBJECT_SELECTION, Told::Selection),
    (event::OBJECT_SELECTIONADD, Told::SelectionAdd),
    (event::OBJECT_SELECTIONREMOVE, Told::SelectionRemove),
    (event::OBJECT_SELECTIONWITHIN, Told::SelectionWithin),
    (event::OBJECT_STATECHANGE, Told::StateChange),
    (event::OBJECT_VALUECHANGE, Told::ValueChange),
    (event::OBJECT_LIVEREGIONCHANGED, Told::LiveRegionChange),
    (IA2_EVENT_TEXT_CARET_MOVED, Told::Ia2CaretMoved),
    (
        IA2_EVENT_DOCUMENT_LOAD_COMPLETE,
        Told::Ia2DocumentLoadComplete,
    ),
    (
        IA2_EVENT_OBJECT_ATTRIBUTE_CHANGED,
        Told::Ia2AttributeChanged,
    ),
    (IA2_EVENT_PAGE_CHANGED, Told::Ia2PageChanged),
];

// Each raw id is hooked once, so each has one event.
const _: () = {
    let mut rest = LISTENER_EVENTS.as_slice();
    while let [(event, _), after @ ..] = rest {
        let mut others = after;
        while let [(other, _), more @ ..] = others {
            assert!(*event != *other);
            others = more;
        }
        rest = after;
    }
};

/// The reads NVDA's `WinEvent` callback makes, each one call that sends no
/// application a message, and the desktop switch's input desktop, which
/// NVDA's pump reads (`IAccessibleHandler/__init__.py` 786 to 813).
pub trait HookReads {
    /// `IsWindow`.
    ///
    /// # Errors
    ///
    /// [`Missed`] for a replayed read the recording lacks, which stops the
    /// filter.
    fn is_window(&mut self, window: WindowHandle) -> Read<bool>;
    /// `GetDesktopWindow`, none for none.
    ///
    /// # Errors
    ///
    /// [`Missed`] for a replayed read the recording lacks, which stops the
    /// filter.
    fn desktop(&mut self) -> Read<Option<WindowHandle>>;
    /// The window's class, or Windows' code where it gives none, as for a window
    /// that is gone.
    ///
    /// # Errors
    ///
    /// [`Missed`] for a replayed read the recording lacks, which stops the
    /// filter.
    fn class(&mut self, window: WindowHandle) -> Read<Result<Class, i32>>;
    /// Whether the input desktop can be opened: the user's, not a secure
    /// one.
    ///
    /// # Errors
    ///
    /// [`Missed`] for a replayed read the recording lacks, which stops the
    /// filter.
    fn input_desktop_opens(&mut self) -> Read<bool>;
}

/// What the listener's hook tells of the raw `WinEvent` `raw`, by NVDA's
/// callback (`IAccessibleHandler/internalWinEventHandler.py` 66 to 196) in
/// its order: no object at or past `OBJID_ALERT`; a location change of the
/// caret's alone; a destroy, which reads nothing, of a window's own object
/// alone, the one NVDA acts on (`processDestroyWinEvent`,
/// `IAccessibleHandler/__init__.py` 911 to 940); a window's own object
/// taken as its client's; no window, or a gone window of an end, taken as
/// the desktop, and any other gone window's event dropped. `None` for an
/// event dropped, or of an id the listener does not hook. The window's class
/// goes with it, `None` for a destroy: NVDA's drops by it are rules, which the
/// hook judges next ([`HookRefusals`]). Every other fact of the window is
/// Core's drain's to read.
///
/// The class is read first, and `IsWindow` asked only where it cannot be, where
/// NVDA asks `IsWindow` first (113) and then the class (138): Windows gives a class
/// exactly for a window that is there, so one read answers both. Only a window
/// that ends between the two reads is met otherwise, and then its event is as one
/// just before or just after its end.
///
/// # Errors
///
/// A read's [`Missed`], which ends the filter at that read.
pub fn listened(
    raw: RawWinEvent,
    reads: &mut impl HookReads,
) -> Read<Option<(Told, MsaaIds, Option<Class>)>> {
    let RawWinEvent {
        event,
        hwnd,
        id_object,
        id_child,
    } = raw;
    let Some((_, told)) = LISTENER_EVENTS.iter().find(|(id, _)| *id == event) else {
        return Ok(None);
    };
    if id_object <= objid::ALERT {
        return Ok(None);
    }
    if event == event::OBJECT_LOCATIONCHANGE && id_object != objid::CARET {
        return Ok(None);
    }
    let window_itself = id_object == objid::WINDOW && id_child == CHILDID_SELF;
    let window = WindowHandle::new(hwnd);
    if event == event::OBJECT_DESTROY {
        let ids = |window| MsaaIds {
            window,
            object: objid::WINDOW,
            child: CHILDID_SELF,
        };
        return Ok(window
            .filter(|_| window_itself)
            .map(|window| (Told::Destroy, ids(window), None)));
    }
    let object = if window_itself {
        objid::CLIENT
    } else {
        id_object
    };
    let ends = matches!(
        event,
        event::SYSTEM_SWITCHEND | event::SYSTEM_MENUEND | event::SYSTEM_MENUPOPUPEND
    );
    let there = match window {
        Some(window) => match reads.class(window)? {
            Ok(class) => Some((window, class)),
            Err(code) => {
                if reads.is_window(window)? {
                    Some((window, unnamed(code)))
                } else if ends {
                    None
                } else {
                    return Ok(None);
                }
            }
        },
        None => None,
    };
    let (window, class) = if let Some(there) = there {
        there
    } else {
        let Some(desktop) = reads.desktop()? else {
            return Ok(None);
        };
        (desktop, reads.class(desktop)?.unwrap_or_else(unnamed))
    };
    let told = if let Told::DesktopSwitch { .. } = told {
        Told::DesktopSwitch {
            input_desktop_open: reads.input_desktop_opens()?,
        }
    } else {
        *told
    };
    let ids = MsaaIds {
        window,
        object,
        child: id_child,
    };
    Ok(Some((told, ids, Some(class))))
}

/// No class, of a window that is there and whose class Windows does not give, with
/// `code`, as NVDA's `getClassName` gives an empty name.
fn unnamed(code: i32) -> Class {
    log::handled!(
        Category::Events,
        code,
        "a window's class could not be read, taken as none"
    );
    Class::Unnamed
}

/// What a sink of the listener's hooks hands the root of `callback`, which
/// began `trace`: the event [`listened`] keeps and none of `refusals` refuses, stamped with the time and
/// the thread that raised it, a console window's real thread, where
/// `GetWindowThreadProcessId` names its client's (NVDA's
/// `consoleWindowsToThreadIDs`); nothing
/// for an event dropped or refused, for which no clock is read, or one whose filter stopped at a replayed read the
/// recording lacks, which the replay listed.
pub(crate) fn hooked_tell<A: WindowsApi + ClockApi + Witnessed>(
    api: &mut A,
    callback: MsaaCallback,
    trace: TraceId,
    refusals: &HookRefusals,
) -> Option<WinEventTell> {
    let MsaaCallback::WinEvent {
        event,
        window,
        object,
        child,
        thread,
        ..
    } = callback;
    let raw = RawWinEvent {
        event,
        hwnd: window,
        id_object: object,
        id_child: child,
    };
    let (told, ids, class) = listened(raw, &mut ApiReads::new(api)).ok()??;
    if class.is_some_and(|class| refusals.refuse(told, ids, &class)) {
        return None;
    }
    Some(WinEventTell {
        event: told,
        ids,
        thread: EventThread::of(thread),
        stamp: EventStamp {
            at: Time(api.now().ok()?),
            trace,
        },
    })
}

/// Why the listener's hooks could not be set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HooksFailed {
    /// Windows refused the hook of `event`.
    Refused {
        /// The event.
        event: u32,
    },
    /// A replayed registration the recording lacks, listed.
    Missed(Missed),
}

/// One of the listener's desktop hooks, as its root's part holds it: the
/// raw event it is set for, over every process, and its recording id,
/// none in a process that records nothing, which writes no part. They are
/// set once at the listener's start and never change, so the root holds
/// them, and a replay's restore seeds its hooks from them. A saved hook
/// with no recording id is refused at the restore, never read as a hook
/// the replay cannot seed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "SavedHook")]
pub struct DesktopHook {
    /// The raw event.
    pub event: u32,
    /// The hook's recording id.
    pub hook: Option<ObjectId>,
}

/// A desktop hook as its saved form reads, before its id is checked.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SavedHook {
    event: u32,
    hook: Option<ObjectId>,
}

impl TryFrom<SavedHook> for DesktopHook {
    type Error = String;

    fn try_from(saved: SavedHook) -> Result<Self, String> {
        match saved.hook {
            Some(hook) => Ok(Self {
                event: saved.event,
                hook: Some(hook),
            }),
            None => Err(format!(
                "the desktop hook for event {:#x} has no recording id",
                saved.event
            )),
        }
    }
}

/// A hook's recording id, which its [`DesktopHook`] holds.
pub trait HookId {
    /// Its id; none in a process that records nothing.
    fn hook_id(&self) -> Option<ObjectId>;
}

impl<H> HookId for Held<H> {
    fn hook_id(&self) -> Option<ObjectId> {
        self.id()
    }
}

impl HookId for ObjectId {
    fn hook_id(&self) -> Option<ObjectId> {
        Some(*self)
    }
}

/// Sets the listener's hooks through `api`, one per raw event of
/// [`LISTENER_EVENTS`] over every process, as NVDA sets one per event
/// (`IAccessibleHandler/internalWinEventHandler.py` 214 to 224), each with
/// the sink `sink` makes: the hooks, held for their lives, and what the
/// root's part holds of them. On a failure the hooks already set are
/// removed, as they are dropped.
///
/// # Errors
///
/// [`HooksFailed`].
pub fn set_hooks<A: WinEventApi<Hook: HookId> + Witnessed>(
    api: &mut A,
    sink: impl Fn() -> WinEventSink,
) -> Result<(Vec<A::Hook>, Vec<DesktopHook>), HooksFailed> {
    let mut hooks = Vec::new();
    let mut desktop = Vec::new();
    for (event, _) in LISTENER_EVENTS {
        let set = api.set_win_event_hook(event, HookScope::AllProcesses, sink());
        let hook = set.map_err(|miss| HooksFailed::Missed(miss.into()))?;
        let hook = hook.ok_or(HooksFailed::Refused { event })?;
        desktop.push(DesktopHook {
            event,
            hook: hook.hook_id(),
        });
        hooks.push(hook);
    }
    Ok((hooks, desktop))
}

/// The hook's reads through `api`'s [`WindowsApi`], each passing a
/// replay's miss on; a live read never misses.
pub struct ApiReads<'a, A> {
    api: &'a mut A,
}

impl<'a, A: WindowsApi + Witnessed> ApiReads<'a, A> {
    /// The reads through `api`.
    pub const fn new(api: &'a mut A) -> Self {
        Self { api }
    }
}

impl<A: WindowsApi> HookReads for ApiReads<'_, A> {
    fn is_window(&mut self, window: WindowHandle) -> Read<bool> {
        self.api.is_window(&window).map_err(Into::into)
    }

    fn desktop(&mut self) -> Read<Option<WindowHandle>> {
        self.api.desktop().map_err(Into::into)
    }

    fn class(&mut self, window: WindowHandle) -> Read<Result<Class, i32>> {
        let class = self.api.class_name(&window).map_err(Into::<Missed>::into)?;
        Ok(class.map(|class| Class::of(class.lossy())))
    }

    fn input_desktop_opens(&mut self) -> Read<bool> {
        self.api.input_desktop_opens().map_err(Into::into)
    }
}

#[cfg(test)]
#[path = "win_event_hooks_tests.rs"]
mod hooks_tests;

#[cfg(test)]
#[path = "win_event_filter_tests.rs"]
mod filter_tests;
