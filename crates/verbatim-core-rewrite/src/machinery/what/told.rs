//! Making a told event's data.

use verbatim_model::property::{Property, PropertyId, props};
use verbatim_protocol::peer::window::TellWindow;
use verbatim_protocol::peer::{AppFailure, Cached, EventKind, NoAnswer, NodeApi, UiaEvent};

use super::run::{kept, kept_behaviours, reported};
use super::{
    Alert, Caret, DescriptionChange, ElementSelected, Hide, MadeByCore, NameChange, Notification,
    On, Selection, SelectionAdd, SelectionRemove, SelectionWithin, Show, StateChange, TextChange,
    ValueChange, What, WindowOpened,
};
use crate::features::announcement::{Presented, Reported};
use crate::features::{FocusRead, FocusReadFields, Placed};
use crate::machinery::cx::Cx;
use crate::machinery::event::{Event, Said};
use crate::machinery::named::{ChangedProperty, Named};
use crate::objects::behaviours::{self, ClassRead, Judged, Rules, UiaFacts};

/// What a tell's kind becomes.
enum Becomes {
    /// A change of this property.
    Change(ChangedProperty),
    Bare(fn(MadeByCore) -> What),
    Notification,
    /// No list takes it: Core's own or not yet ported.
    Nothing,
}

impl What {
    /// The data of the event `event` tells, made at its turn with no read, and
    /// its control's behaviours; `None` for a kind no list takes and for an
    /// event NVDA gives up, as what it needs could not be read. A change that
    /// is read (`events::read_now`) does not come here. Any other is of a
    /// control whose change is not said: one of the focus ancestry, an edit
    /// field's value, is presented as the ancestry keeps it, and one outside it
    /// with the role its tell was cached with alone, its behaviours chosen from
    /// the cached values and its window's class.
    pub(crate) fn told(cx: &mut Cx, event: &Event<On>) -> Option<(Judged, Self)> {
        let made = MadeByCore(());
        let on = event.object();
        let changed = match becomes(event.kind(), event.property()) {
            Becomes::Change(changed) => changed,
            Becomes::Bare(what) => return Some((told_behaviours(cx, event)?, what(made))),
            Becomes::Notification => {
                // A notification's kind is said only with its data.
                let data = notification(event.said())?;
                return Some((told_behaviours(cx, event)?, Self::Notification(data)));
            }
            Becomes::Nothing => return None,
        };
        let (presented, behaviours) = if let Some(kept) = kept(cx, on.ancestry_entry()) {
            kept
        } else {
            let rules = Rules::loaded();
            let behaviours = chosen_told(event.window(), event.cached(), &rules)?;
            let read = role_told(event.cached());
            let presented = Presented::of(&read, &Placed::TOLD, behaviours, &rules);
            (presented, behaviours)
        };
        let said = reported(cx, on);
        Some((behaviours, Self::change(changed, presented, said)))
    }

    /// A change of `changed` of a control presented as `presented`, `said` last
    /// said of it.
    fn change(changed: ChangedProperty, presented: Presented, said: Option<Reported>) -> Self {
        match changed {
            ChangedProperty::States => StateChange::new(presented, said).into(),
            ChangedProperty::Name => NameChange::new(presented, said).into(),
            ChangedProperty::Value => ValueChange::new(presented, said).into(),
            ChangedProperty::Description => DescriptionChange::new(presented, said).into(),
        }
    }
}

/// The behaviours of the control a told event of a kind with no values is
/// about: a focus-ancestry entry's, kept since its commit, or any other's,
/// chosen from the values its tell carries; `None` as [`chosen_told`].
fn told_behaviours(cx: &Cx, event: &Event<On>) -> Option<Judged> {
    kept_behaviours(cx, event.object().ancestry_entry())
        .or_else(|| chosen_told(event.window(), event.cached(), &Rules::loaded()))
}

/// The behaviours of a control outside the focus ancestry, chosen from the
/// values `told` with it, which every UI Automation kind caches as NVDA's
/// base cache request has them (`UIAHandler/__init__.py` 61 to 74 and 548 to
/// 555), and from the class of its tell's `window`: unread when the tell's
/// kind caches not all of them, as an MSAA event's caches nothing, or
/// its window's walk failed. `None` when the event is given up
/// ([`Unclassed::Failed`]).
pub(crate) fn chosen_told(window: &TellWindow, told: &Cached, rules: &Rules<'_>) -> Option<Judged> {
    let window_class = match window {
        Ok(Some(facts)) => facts.window.class.name().map(str::to_owned),
        Ok(None) => None,
        Err(NoAnswer::Gone | NoAnswer::Failed(_) | NoAnswer::Defect) => {
            return Some(Judged::UNREAD);
        }
    };
    match class_cached(window_class, told) {
        Ok(class) => Some(Judged::chosen(behaviours::of(&class, rules))),
        Err(Unclassed::Uncached) => Some(Judged::UNREAD),
        Err(Unclassed::Failed) => None,
    }
}

/// Why an element cannot be told apart from its tell.
#[derive(Debug)]
pub(crate) enum Unclassed {
    /// The tell's kind caches no value of a property.
    Uncached,
    /// The read of one failed that NVDA makes no object without, giving the
    /// event up: the window an element is, as it makes the object
    /// (`NVDAObjects/UIA/__init__.py` 1596), and the control type, the class
    /// name and the framework, as it chooses its classes (1222, 1223 and 1446).
    Failed,
}

/// What an element is told apart by, from the values `told` with it and its
/// window's class.
///
/// # Errors
///
/// [`Unclassed`].
pub(crate) fn class_cached(
    window_class: Option<String>,
    told: &Cached,
) -> Result<ClassRead, Unclassed> {
    // The role may be judged with no control type, as a dialog's is.
    if matches!(carried::<props::NativeWindow>(told), Carried::Failed)
        || matches!(carried::<props::ControlType>(told), Carried::Failed)
    {
        return Err(Unclassed::Failed);
    }
    // Only UI Automation caches these, and its element has no MSAA ids.
    Ok(ClassRead::new(
        NodeApi::Uia,
        carried::<props::Role>(told).or_fail()?,
        window_class,
        UiaFacts::new(
            carried::<props::HasTextPattern>(told).or_unset()?,
            carried::<props::ClassName>(told).or_fail()?,
            // One that failed is empty (1866 to 1871).
            carried::<props::AutomationId>(told).or_unset()?,
            carried::<props::FrameworkId>(told).or_fail()?,
            // No cache holds a parent's, so a suggestion outside the focus
            // ancestry is told with its own role.
            None,
        ),
        None,
        None,
        None,
    ))
}

/// What a tell carries of a property. A read that failed is no answer, so no
/// `?` opens this: each use says what a failure does, as the readers'
/// `values::Asked` does.
enum Carried<T> {
    /// Nothing: its kind caches none.
    Nothing,
    /// A read that failed.
    Failed,
    /// Its value, `None` when the control has none.
    Read(Option<T>),
}

impl<T> Carried<T> {
    /// The value, none when its read failed.
    fn or_unset(self) -> Result<Option<T>, Unclassed> {
        match self {
            Self::Failed => Ok(None),
            read @ (Self::Nothing | Self::Read(_)) => read.or_fail(),
        }
    }

    /// The value, the event given up when its read failed.
    fn or_fail(self) -> Result<Option<T>, Unclassed> {
        match self {
            Self::Nothing => Err(Unclassed::Uncached),
            Self::Failed => Err(Unclassed::Failed),
            Self::Read(value) => Ok(value),
        }
    }
}

/// What `told` carries of `P`.
fn carried<P: Property>(told: &Cached) -> Carried<P::Value> {
    match told.answer(P::ID).map(|answer| &answer.value) {
        None => Carried::Nothing,
        Some(Err(AppFailure::TimedOut | AppFailure::Unreadable | AppFailure::Code(_))) => {
            Carried::Failed
        }
        // `Cached` holds each value as its property's kind, so it is taken.
        Some(Ok(value)) => Carried::Read(value.clone().and_then(P::take)),
    }
}

/// What an event of `kind`, telling a change of `property` when it is a
/// property's change, becomes, by NVDA's name for it.
fn becomes(kind: EventKind, property: Option<PropertyId>) -> Becomes {
    // TODO(port): IAccessible2's caret, with browse mode; the console's
    // intake; an addition to and a removal from a selection, and a drag's
    // start and end, which NVDA names `stateChange` and whose states a read
    // finds; and the progress bar's. A focused bar's value is told twice, by
    // this and by the change its follow hears, so its intake leaves out the
    // focus.
    if matches!(
        kind,
        EventKind::Ia2CaretMoved
            | EventKind::ConsoleCaret
            | EventKind::UiaProgress
            | EventKind::UiaSelectionAdded
            | EventKind::UiaSelectionRemoved
            | EventKind::UiaDragStarted
            | EventKind::UiaDragCancelled
            | EventKind::UiaDragCompleted
    ) {
        return Becomes::Nothing;
    }
    match Named::of(kind, property) {
        Named::Change(changed) => Becomes::Change(changed),
        Named::Alert => Becomes::Bare(|made| Alert(made).into()),
        Named::Selection => Becomes::Bare(|made| Selection(made).into()),
        Named::SelectionAdd => Becomes::Bare(|made| SelectionAdd(made).into()),
        Named::SelectionRemove => Becomes::Bare(|made| SelectionRemove(made).into()),
        Named::SelectionWithin => Becomes::Bare(|made| SelectionWithin(made).into()),
        Named::Show => Becomes::Bare(|made| Show(made).into()),
        Named::Hide => Becomes::Bare(|made| Hide(made).into()),
        Named::Caret => Becomes::Bare(|made| Caret(made).into()),
        Named::TextChange => Becomes::Bare(|made| TextChange(made).into()),
        Named::ElementSelected => Becomes::Bare(|made| ElementSelected(made).into()),
        Named::WindowOpened => Becomes::Bare(|made| WindowOpened(made).into()),
        Named::Notification => Becomes::Notification,
        // Focuses, which Core's focus job takes.
        // TODO(port): the foreground, menus and the task switcher, as
        // focuses (ADR 0003, "A focus").
        Named::GainFocus
        | Named::FocusEntered
        | Named::MenuStart
        | Named::MenuEnd
        | Named::SwitchEnd
        // The machinery's own.
        | Named::DesktopSwitch
        | Named::Destroy
        // TODO(port): the scroll's, live region's and IAccessible2's
        // events, with browse mode.
        | Named::ScrollingStart
        | Named::LiveRegionChange
        | Named::DocumentLoadComplete
        | Named::Ia2AttributeChange
        | Named::PageChange
        // TODO(port): UI Automation's desktop-wide events that nothing uses
        // yet, the item status, with the rules of extensions, and the active
        // text position, with browse mode.
        | Named::ItemStatus
        | Named::ToolTipOpened
        | Named::SystemAlert
        | Named::LayoutInvalidated
        | Named::DragDropEffect
        | Named::DropTargetEffect
        | Named::ActiveTextPositionChanged
        // A hung window, a property NVDA names no change of, and the
        // terminal's.
        // TODO(port): the terminal's intake.
        | Named::Unnamed => Becomes::Nothing,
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

/// A read of the role alone, as `told` carries it.
fn role_told(told: &Cached) -> FocusRead {
    let role = match carried::<props::Role>(told) {
        Carried::Read(role) => role,
        Carried::Failed | Carried::Nothing => None,
    };
    FocusRead::new(FocusReadFields {
        name: Ok(None),
        role: Ok(role),
        value: Ok(None),
        states: Ok(None),
        description: Ok(None),
        position_in_set: Ok(None),
        set_size: Ok(None),
        is_content: Ok(None),
        system_menu: Ok(None),
        automation_id: Ok(None),
        ia2_attributes: Ok(None),
    })
}

#[cfg(test)]
mod tests {
    use verbatim_model::property::PropertyId;
    use verbatim_protocol::peer::Cached;
    use verbatim_protocol::peer::EventKind as K;
    use verbatim_protocol::peer::tell::EVENT_KINDS;

    use super::{Becomes, MadeByCore, What, becomes, role_told};
    use crate::features::Placed;
    use crate::features::announcement::Presented;
    use crate::objects::behaviours::{Judged, Rules};

    /// The variant of `What` an event becomes, `None` for none.
    fn data(kind: K, property: Option<PropertyId>) -> Option<String> {
        let what = match becomes(kind, property) {
            Becomes::Change(change) => {
                let rules = Rules::loaded();
                let read = role_told(&Cached::default());
                let presented = Presented::of(&read, &Placed::TOLD, Judged::UNREAD, &rules);
                What::change(change, presented, None)
            }
            Becomes::Bare(what) => what(MadeByCore(())),
            Becomes::Notification => return Some("Notification".to_owned()),
            Becomes::Nothing => return None,
        };
        let what = format!("{what:?}");
        what.split('(').next().map(str::to_owned)
    }

    /// What each kind told becomes, the kinds not listed nothing.
    #[test]
    fn each_kind_told_becomes_its_own_data() {
        let expected = [
            (K::Alert, "Alert"),
            (K::NameChange, "NameChange"),
            (K::ValueChange, "ValueChange"),
            (K::StateChange, "StateChange"),
            (K::DescriptionChange, "DescriptionChange"),
            (K::Selection, "Selection"),
            (K::SelectionAdd, "SelectionAdd"),
            (K::SelectionRemove, "SelectionRemove"),
            (K::SelectionWithin, "SelectionWithin"),
            (K::Show, "Show"),
            (K::Hide, "Hide"),
            (K::SystemCaret, "Caret"),
            (K::UiaElementSelected, "ElementSelected"),
            (K::UiaWindowOpened, "WindowOpened"),
            (K::UiaNotification, "Notification"),
            (K::UiaTextChanged, "TextChange"),
            (K::UiaTextSelectionChanged, "Caret"),
        ];
        let told = EVENT_KINDS
            .iter()
            .copied()
            .filter_map(|kind| Some((kind, data(kind, None)?)));
        let told: Vec<_> = told.collect();
        let expected = expected.map(|(kind, what)| (kind, what.to_owned()));
        assert_eq!(told, expected);
        for (property, what) in [
            (PropertyId::Name, Some("NameChange")),
            (PropertyId::Description, Some("DescriptionChange")),
            (PropertyId::Value, Some("ValueChange")),
            (PropertyId::States, Some("StateChange")),
            (PropertyId::ItemStatus, None),
            (PropertyId::Rect, None),
        ] {
            let told = data(K::UiaPropertyChanged, Some(property));
            assert_eq!(told.as_deref(), what, "{property:?}");
        }
    }
}
