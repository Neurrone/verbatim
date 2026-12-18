//! Making a told event's data.

use verbatim_model::StateSet;
use verbatim_model::property::{Number, Property, PropertyId, props};
use verbatim_protocol::peer::window::TellWindow;
use verbatim_protocol::peer::{AppFailure, Cached, EventKind, NoAnswer, NodeApi, UiaEvent};

use super::run::{kept_behaviours, reported};
use super::{
    Alert, Caret, DescriptionChange, ElementSelected, Hide, MadeByCore, NameChange, Notification,
    On, Selection, SelectionAdd, SelectionRemove, SelectionWithin, Show, StateChange, TextChange,
    ValueChange, What, WindowOpened,
};
use crate::features::announcement::{self, Presented, Reported};
use crate::features::{FocusRead, FocusReadFields, Placed};
use crate::machinery::cx::Cx;
use crate::machinery::event::{Event, Said};
use crate::machinery::failure::OrEmpty as _;
use crate::objects::behaviours::{self, ClassRead, Judged, Rules};

/// What a tell's kind becomes.
enum Becomes {
    /// A kind with values, made by its own constructor.
    Change(fn(Presented, Option<&Reported>) -> What),
    Bare(fn(MadeByCore) -> What),
    Notification,
    /// No list takes it: Core's own or not yet ported.
    Nothing,
}

impl What {
    /// The data of the event `event` tells, made at its turn from the values
    /// it carries and what the focus ancestry keeps, with no read, and its
    /// control's behaviours; `None` for a kind no list takes. A change told
    /// of a control of the focus ancestry updates what the ancestry keeps of it
    /// first. A control outside the ancestry is presented with only the values
    /// its tell carries, and its behaviours are chosen from them and its
    /// window's class.
    pub(crate) fn told(cx: &mut Cx, event: &Event<On>) -> Option<(Judged, Self)> {
        let made = MadeByCore(());
        let on = event.object();
        let change = match becomes(event) {
            Becomes::Change(change) => change,
            Becomes::Bare(what) => return Some((told_behaviours(cx, event), what(made))),
            Becomes::Notification => {
                // A notification's kind is said only with its data.
                let data = notification(event.said())?;
                return Some((told_behaviours(cx, event), Self::Notification(data)));
            }
            Becomes::Nothing => return None,
        };
        let told = match event.said() {
            Said::Uia(UiaEvent::PropertyChanged(change)) => event.cached().with(change),
            Said::Win(_) | Said::UiaFocus | Said::Uia(_) | Said::Terminal | Said::Hung => {
                event.cached().clone()
            }
        };
        let carries = Carries::of(&told);
        let at = on.ancestry_entry();
        let rules = Rules::loaded();
        let kept = cx.with(true, |shared| {
            let kept = at.and_then(|at| shared.core.focus.read_at_mut(&at));
            kept.map(|(read, placed, behaviours)| {
                *read = carries.update(read);
                let behaviours = Judged::chosen(behaviours);
                (Presented::of(read, placed, behaviours, &rules), behaviours)
            })
        });
        let (presented, behaviours) = kept.unwrap_or_else(|| {
            let read = carries.update(&nothing_read());
            let behaviours = chosen_told(event.window(), &told, &rules);
            (
                Presented::of(&read, &Placed::TOLD, behaviours, &rules),
                behaviours,
            )
        });
        let what = reported(cx, on, |reported| change(presented, reported));
        Some((behaviours, what))
    }
}

/// The behaviours of the control a told event of a kind with no values is
/// about: a focus-ancestry entry's, kept since its commit, or any other's,
/// chosen from the values its tell carries.
fn told_behaviours(cx: &Cx, event: &Event<On>) -> Judged {
    kept_behaviours(cx, event.object().ancestry_entry())
        .unwrap_or_else(|| chosen_told(event.window(), event.cached(), &Rules::loaded()))
}

/// The behaviours of a control outside the focus ancestry, chosen from the
/// values `told` with it, which every UI Automation kind caches as NVDA's
/// base cache request has them (`UIAHandler/__init__.py` 61 to 74 and 548 to
/// 555), and from the class of its tell's `window`: unread when the tell's
/// kind caches no role or text pattern, as an MSAA event's caches nothing, or
/// its window's walk failed.
pub(crate) fn chosen_told(window: &TellWindow, told: &Cached, rules: &Rules<'_>) -> Judged {
    class_told(window, told).map_or(Judged::UNREAD, |class| {
        Judged::chosen(behaviours::of(&class, rules))
    })
}

/// What [`chosen_told`] chooses from, `None` when it is unread.
fn class_told(window: &TellWindow, told: &Cached) -> Option<ClassRead> {
    let window_class = match window {
        Ok(Some(facts)) => facts.window.class.name().map(str::to_owned),
        Ok(None) => None,
        Err(NoAnswer::Gone | NoAnswer::Failed(_) | NoAnswer::Defect) => return None,
    };
    // Only UI Automation caches a text pattern, and its element has no MSAA
    // ids.
    Some(ClassRead::new(
        NodeApi::Uia,
        cached::<props::Role>(told).ok()?,
        window_class,
        cached::<props::HasTextPattern>(told).ok()?,
        None,
    ))
}

/// Its kind caches no value of the property.
struct Uncached;

/// The value of `P` cached in `told`.
fn cached<P: Property>(told: &Cached) -> Result<Option<P::Value>, Uncached> {
    match value::<P>(told) {
        announcement::Change::To(value) => Ok(value),
        announcement::Change::Keep => Err(Uncached),
    }
}

const STATES: Becomes =
    Becomes::Change(|presented, reported| StateChange::of(presented, reported).into());
const NAME: Becomes =
    Becomes::Change(|presented, reported| NameChange::of(presented, reported).into());
const VALUE: Becomes =
    Becomes::Change(|presented, reported| ValueChange::of(presented, reported).into());
const DESCRIPTION: Becomes =
    Becomes::Change(|presented, reported| DescriptionChange::of(presented, reported).into());

/// What the kind of `event` becomes.
fn becomes(event: &Event<On>) -> Becomes {
    match event.kind() {
        EventKind::StateChange => STATES,
        EventKind::NameChange => NAME,
        EventKind::ValueChange => VALUE,
        EventKind::DescriptionChange => DESCRIPTION,
        EventKind::UiaPropertyChanged => match event.said() {
            Said::Uia(UiaEvent::PropertyChanged(change)) => changed(change.property().id()),
            Said::Win(_) | Said::UiaFocus | Said::Uia(_) | Said::Terminal | Said::Hung => {
                Becomes::Nothing
            }
        },
        EventKind::Alert => Becomes::Bare(|made| Alert(made).into()),
        EventKind::Selection => Becomes::Bare(|made| Selection(made).into()),
        EventKind::SelectionAdd => Becomes::Bare(|made| SelectionAdd(made).into()),
        EventKind::SelectionRemove => Becomes::Bare(|made| SelectionRemove(made).into()),
        EventKind::SelectionWithin => Becomes::Bare(|made| SelectionWithin(made).into()),
        EventKind::Show => Becomes::Bare(|made| Show(made).into()),
        EventKind::Hide => Becomes::Bare(|made| Hide(made).into()),
        EventKind::SystemCaret | EventKind::UiaTextSelectionChanged => {
            Becomes::Bare(|made| Caret(made).into())
        }
        EventKind::UiaTextChanged => Becomes::Bare(|made| TextChange(made).into()),
        EventKind::UiaElementSelected => Becomes::Bare(|made| ElementSelected(made).into()),
        EventKind::UiaWindowOpened => Becomes::Bare(|made| WindowOpened(made).into()),
        EventKind::UiaNotification => Becomes::Notification,
        // Focuses, which Core's focus job takes.
        // TODO(port): the foreground, menus and the task switcher, as
        // focuses (ADR 0003, "A focus").
        EventKind::UiaFocus
        | EventKind::MsaaFocus
        | EventKind::Foreground
        | EventKind::MenuStart
        | EventKind::MenuEnd
        | EventKind::PopupStart
        | EventKind::PopupEnd
        | EventKind::SwitchEnd
        | EventKind::UiaMenuOpened
        // The machinery's own.
        | EventKind::DesktopSwitch
        | EventKind::Destroy
        | EventKind::HungWindow
        // TODO(port): the scroll's, live region's and IAccessible2's
        // events, with browse mode.
        | EventKind::ScrollingStart
        | EventKind::LiveRegionChange
        | EventKind::Ia2CaretMoved
        | EventKind::Ia2DocumentLoadComplete
        | EventKind::Ia2AttributeChanged
        | EventKind::Ia2PageChanged
        // TODO(port): the progress bar's and the terminal's intake.
        | EventKind::UiaProgress
        | EventKind::ConsoleCaret
        | EventKind::ConsoleUpdateRegion
        | EventKind::ConsoleUpdateSimple
        | EventKind::ConsoleUpdateScroll
        | EventKind::ConsoleLayout
        | EventKind::TerminalChanged => Becomes::Nothing,
    }
}

/// What a UI Automation property change becomes, by NVDA's
/// `UIAPropertyIdsToNVDAEventNames` (`UIAHandler/__init__.py` 227 to 239).
const fn changed(property: PropertyId) -> Becomes {
    match property {
        PropertyId::Name => NAME,
        PropertyId::Description => DESCRIPTION,
        PropertyId::Value | PropertyId::RangeValue => VALUE,
        PropertyId::States => STATES,
        PropertyId::Role
        | PropertyId::KeyboardShortcut
        | PropertyId::PositionInSet
        | PropertyId::SetSize
        | PropertyId::Level
        | PropertyId::Rect
        | PropertyId::ClassName
        | PropertyId::AutomationId
        | PropertyId::NativeWindow
        | PropertyId::Process
        | PropertyId::RuntimeId
        | PropertyId::HasKeyboardFocus
        | PropertyId::HasTextPattern
        | PropertyId::Cell
        | PropertyId::TableCounts
        | PropertyId::TextSummary
        | PropertyId::ValueFromSelection
        | PropertyId::Suggestions
        | PropertyId::HasValuePattern
        | PropertyId::WindowClass
        | PropertyId::ComboBoxList
        | PropertyId::ParentAutomationId
        | PropertyId::ChildCount
        | PropertyId::FocusedWithin
        | PropertyId::MsaaAddress
        | PropertyId::WindowShown
        | PropertyId::UiaProvider
        | PropertyId::ListShortcut
        | PropertyId::ClientChildCount
        | PropertyId::IsContent
        | PropertyId::SystemMenu => Becomes::Nothing,
    }
}

/// A notification's data, from what its tell said.
fn notification(said: &Said) -> Option<Notification> {
    match said {
        Said::Uia(UiaEvent::Notification {
            text,
            kind,
            processing,
            activity,
        }) => Some(Notification {
            text: text.clone(),
            kind: *kind,
            processing: *processing,
            activity: activity.clone(),
        }),
        Said::Win(_) | Said::UiaFocus | Said::Uia(_) | Said::Terminal | Said::Hung => None,
    }
}

/// A read with no property known.
const fn nothing_read() -> FocusRead {
    FocusRead::new(FocusReadFields {
        name: Ok(None),
        role: Ok(None),
        value: Ok(None),
        states: Ok(None),
        description: Ok(None),
        position_in_set: Ok(None),
        set_size: Ok(None),
        is_content: Ok(None),
        system_menu: Ok(None),
    })
}

/// The values a tell carries, each parsed once.
struct Carries {
    name: announcement::Change<Option<String>>,
    role: announcement::Change<Option<<props::Role as Property>::Value>>,
    value: announcement::Change<Option<String>>,
    states: announcement::Change<Option<StateSet>>,
    description: announcement::Change<Option<String>>,
}

impl Carries {
    /// What `told` carries.
    fn of(told: &Cached) -> Self {
        // A range value is the value only of a control with no Value
        // pattern, as NVDA's UIA `_get_value` rounds it only when `UIAValue`
        // is not supported (`NVDAObjects/UIA/__init__.py` 2370 to 2375). A
        // control with one, or not known to lack one, keeps what was known:
        // its Value's own change tells the value.
        let now = match value::<props::Value>(told) {
            announcement::Change::Keep => match cached::<props::HasValuePattern>(told) {
                Ok(Some(false)) => match range_value(told) {
                    announcement::Change::To(Some(range)) => announcement::Change::To(Some(range)),
                    announcement::Change::To(None) | announcement::Change::Keep => {
                        announcement::Change::Keep
                    }
                },
                Ok(Some(true) | None) | Err(Uncached) => announcement::Change::Keep,
            },
            carried @ announcement::Change::To(_) => carried,
        };
        Self {
            name: value::<props::Name>(told),
            role: value::<props::Role>(told),
            value: now,
            states: value::<props::States>(told),
            description: value::<props::Description>(told),
        }
    }

    /// `read`, with each property carried in place of its own, whatever
    /// its own read held, a failure included.
    fn update(&self, read: &FocusRead) -> FocusRead {
        FocusRead::new(FocusReadFields {
            name: carried(&self.name, read.name()),
            role: carried(&self.role, read.role()),
            value: carried(&self.value, read.value()),
            states: carried(&self.states, read.states()),
            description: carried(&self.description, read.description()),
            position_in_set: read.position_in_set().map(<Option<&_>>::copied),
            set_size: read.set_size().map(<Option<&_>>::copied),
            is_content: read.is_content().map(<Option<&_>>::copied),
            system_menu: read.system_menu().map(<Option<&_>>::copied),
        })
    }
}

/// The value `change` carries, or the read `kept` as it was.
fn carried<T: Clone>(
    change: &announcement::Change<Option<T>>,
    kept: Result<Option<&T>, AppFailure>,
) -> Result<Option<T>, AppFailure> {
    match change {
        announcement::Change::To(new) => Ok(new.clone()),
        announcement::Change::Keep => kept.map(<Option<&_>>::cloned),
    }
}

/// What `told` carries for `P`: `Keep` when it carries none, and `To(None)`
/// when the control has none or its read failed.
fn value<P: Property>(told: &Cached) -> announcement::Change<Option<P::Value>> {
    let Some(answer) = told.answer(P::ID) else {
        return announcement::Change::Keep;
    };
    // `Cached` holds each value as its property's kind, so it is taken.
    announcement::Change::To(answer.value.clone().or_empty().and_then(P::take))
}

/// The value a carried range value stands for, as NVDA writes it.
fn range_value(told: &Cached) -> announcement::Change<Option<String>> {
    match value::<props::RangeValue>(told) {
        announcement::Change::To(range) => announcement::Change::To(range.map(Number::rounded)),
        announcement::Change::Keep => announcement::Change::Keep,
    }
}
