//! Making a told event's data.

use std::convert::Infallible;

use verbatim_model::property::{Number, Property, PropertyId, props};
use verbatim_model::{State, StateSet};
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
use crate::machinery::named::Named;
use crate::objects::behaviours::{self, ClassRead, Judged, Rules, UiaFacts};
use crate::objects::uia;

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
    /// control's behaviours; `None` for a kind no list takes and for an event
    /// NVDA gives up, as what it needs could not be read. A change told
    /// of a control of the focus ancestry updates what the ancestry keeps of it
    /// first. A control outside the ancestry is presented with only the values
    /// its tell carries, and its behaviours are chosen from them and its
    /// window's class.
    pub(crate) fn told(cx: &mut Cx, event: &Event<On>) -> Option<(Judged, Self)> {
        let made = MadeByCore(());
        let on = event.object();
        let change = match becomes(event.kind(), event.property()) {
            Becomes::Change(change) => change,
            Becomes::Bare(what) => return Some((told_behaviours(cx, event)?, what(made))),
            Becomes::Notification => {
                // A notification's kind is said only with its data.
                let data = notification(event.said())?;
                return Some((told_behaviours(cx, event)?, Self::Notification(data)));
            }
            Becomes::Nothing => return None,
        };
        let told = match event.said() {
            Said::Uia(UiaEvent::PropertyChanged(change)) => event.cached().with(change),
            Said::Win(_) | Said::UiaFocus | Said::Uia(_) | Said::Terminal | Said::Hung => {
                event.cached().clone()
            }
        };
        let carries = Carries::of(&told, event.property(), Whose::of(on))?;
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
        let (presented, behaviours) = if let Some(kept) = kept {
            kept
        } else {
            let read = carries.update(&nothing_read());
            let behaviours = chosen_told(event.window(), &told, &rules)?;
            let presented = Presented::of(&read, &Placed::TOLD, behaviours, &rules);
            (presented, behaviours)
        };
        let what = reported(cx, on, |reported| change(presented, reported));
        Some((behaviours, what))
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

const STATES: Becomes =
    Becomes::Change(|presented, reported| StateChange::of(presented, reported).into());
const NAME: Becomes =
    Becomes::Change(|presented, reported| NameChange::of(presented, reported).into());
const VALUE: Becomes =
    Becomes::Change(|presented, reported| ValueChange::of(presented, reported).into());
const DESCRIPTION: Becomes =
    Becomes::Change(|presented, reported| DescriptionChange::of(presented, reported).into());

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
        Named::StateChange => STATES,
        Named::NameChange => NAME,
        Named::ValueChange => VALUE,
        Named::DescriptionChange => DESCRIPTION,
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

/// A read with no property known.
const fn nothing_read() -> FocusRead {
    FocusRead::new(nothing_read_fields())
}

/// The fields of [`nothing_read`].
const fn nothing_read_fields() -> FocusReadFields {
    FocusReadFields {
        name: Ok(None),
        role: Ok(None),
        value: Ok(None),
        states: Ok(None),
        description: Ok(None),
        position_in_set: Ok(None),
        set_size: Ok(None),
        is_content: Ok(None),
        system_menu: Ok(None),
        automation_id: Ok(None),
        ia2_attributes: Ok(None),
    }
}

/// Whose change a tell tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Whose {
    /// The focus's, whose object NVDA tells of it (`UIAHandler/__init__.py`
    /// 1012), with what it holds of it.
    Focus,
    /// Another control's, an ancestor of the focus among them, of which NVDA
    /// makes a new object.
    Other,
}

impl Whose {
    const fn of(on: &On) -> Self {
        match on {
            On::Focus(_) => Self::Focus,
            On::Ancestor(_) | On::Element(_) => Self::Other,
        }
    }
}

/// The values a tell carries, each parsed once.
struct Carries {
    name: announcement::Change<Option<String>>,
    role: announcement::Change<Option<<props::Role as Property>::Value>>,
    value: announcement::Change<Option<String>>,
    states: announcement::Change<Option<StateSet>>,
    description: announcement::Change<Option<String>>,
    /// Whether its control's role could not be read: its states are then told
    /// as of no known role, and are made those of the role kept.
    role_unread: bool,
    /// Whether the control's states can leave out that its document is
    /// read-only: it has a text, or did not say, and its Value pattern does
    /// not say, a read of it that failed included. The
    /// reader asks the document with a call (`_getReadOnlyState`,
    /// `NVDAObjects/UIA/__init__.py` 2105 to 2119), which no event's handler may
    /// make, so what a read found is kept through a told change of the rest.
    document_unasked: bool,
}

impl Carries {
    /// What `told` carries, with a change of `changed` when it tells a
    /// property's. A name is taken only as the change itself, since every event
    /// has its control's cached and a new one is told by its own change.
    /// `None` when the change's own read failed and NVDA, which reads the
    /// property again, gives the event up: its getters answer an empty name and
    /// description for one that failed (`NVDAObjects/UIA/__init__.py` 1883 to
    /// 1932), and do not catch the value's (2358 to 2375). For the states, it
    /// catches all but the control's type, by which it makes an object of any
    /// control but the focus (1222 and 1223).
    fn of(told: &Cached, changed: Option<PropertyId>, whose: Whose) -> Option<Self> {
        let failed = changed.is_some_and(|id| told.answer(id).is_some_and(|it| it.value.is_err()));
        if failed && !matches!(changed, Some(PropertyId::Name | PropertyId::Description)) {
            return None;
        }
        let role_unread = matches!(carried::<props::Role>(told), Carried::Failed);
        if role_unread && changed == Some(PropertyId::States) && whose == Whose::Other {
            return None;
        }
        let name = if changed == Some(PropertyId::Name) {
            value::<props::Name>(told, changed)
        } else {
            announcement::Change::Keep
        };
        // A range value is the value only of a control with no Value
        // pattern, as NVDA's UIA `_get_value` rounds it only when `UIAValue`
        // is not supported (`NVDAObjects/UIA/__init__.py` 2370 to 2375). A
        // control with one, or not known to lack one, keeps what was known:
        // its Value's own change tells the value.
        let now = match value::<props::Value>(told, changed) {
            announcement::Change::Keep => match carried::<props::HasValuePattern>(told) {
                Carried::Read(Some(false)) => match range_value(told, changed) {
                    announcement::Change::To(Some(range)) => announcement::Change::To(Some(range)),
                    announcement::Change::To(None) | announcement::Change::Keep => {
                        announcement::Change::Keep
                    }
                },
                Carried::Read(Some(true) | None) | Carried::Failed | Carried::Nothing => {
                    announcement::Change::Keep
                }
            },
            announcement::Change::To(value) => {
                let class = match carried::<props::ClassName>(told) {
                    Carried::Read(class) => class,
                    Carried::Failed | Carried::Nothing => None,
                };
                let Ok(value) =
                    uia::value_of(NodeApi::Uia, class.as_deref(), Ok::<_, Infallible>(value));
                announcement::Change::To(value)
            }
        };
        Some(Self {
            name,
            role: value::<props::Role>(told, changed),
            value: now,
            states: value::<props::States>(told, changed),
            description: value::<props::Description>(told, changed),
            role_unread,
            document_unasked: matches!(
                carried::<props::HasTextPattern>(told),
                Carried::Failed | Carried::Read(Some(true))
            ) && !matches!(
                carried::<props::ValueIsReadOnly>(told),
                Carried::Read(Some(_))
            ),
        })
    }

    /// `read`, with each property carried in place of its own, whatever
    /// its own read held, a failure included.
    fn update(&self, read: &FocusRead) -> FocusRead {
        FocusRead::new(FocusReadFields {
            name: updated(&self.name, read.name()),
            role: updated(&self.role, read.role()),
            value: updated(&self.value, read.value()),
            states: self.states(read),
            description: updated(&self.description, read.description()),
            position_in_set: read.position_in_set().map(<Option<&_>>::copied),
            set_size: read.set_size().map(<Option<&_>>::copied),
            is_content: read.is_content().map(<Option<&_>>::copied),
            system_menu: read.system_menu().map(<Option<&_>>::copied),
            automation_id: read.automation_id().map(<Option<&_>>::cloned),
            ia2_attributes: read.ia2_attributes().map(<Option<&_>>::cloned),
        })
    }
}

impl Carries {
    /// The states of `read` as the tell leaves them.
    fn states(&self, read: &FocusRead) -> Result<Option<StateSet>, AppFailure> {
        let mut states = updated(&self.states, read.states());
        if self.role_unread
            && matches!(self.states, announcement::Change::To(_))
            && let (Ok(Some(states)), Ok(Some(role))) = (&mut states, read.role())
        {
            *states = states.of_role(*role);
        }
        if self.document_unasked
            && matches!(read.states(), Ok(Some(was)) if was.contains(State::ReadOnly))
            && let Ok(Some(states)) = &mut states
        {
            states.insert(State::ReadOnly);
        }
        states
    }
}

/// The value `change` carries, or the read `kept` as it was.
fn updated<T: Clone>(
    change: &announcement::Change<Option<T>>,
    kept: Result<Option<&T>, AppFailure>,
) -> Result<Option<T>, AppFailure> {
    match change {
        announcement::Change::To(new) => Ok(new.clone()),
        announcement::Change::Keep => kept.map(<Option<&_>>::cloned),
    }
}

/// What `told` carries for `P` with a change of `changed`: `Keep` when it
/// carries none, and `To(None)` when the control has none. A read that failed
/// beside another property's change is `Keep`, as it would clear the one kept;
/// the change's own is `To(None)`, for the texts whose event is not given up
/// ([`Carries::of`]).
fn value<P: Property>(
    told: &Cached,
    changed: Option<PropertyId>,
) -> announcement::Change<Option<P::Value>> {
    match carried::<P>(told) {
        Carried::Failed if changed == Some(P::ID) => announcement::Change::To(None),
        Carried::Failed | Carried::Nothing => announcement::Change::Keep,
        Carried::Read(value) => announcement::Change::To(value),
    }
}

/// The value a carried range value stands for, as NVDA writes it.
fn range_value(told: &Cached, changed: Option<PropertyId>) -> announcement::Change<Option<String>> {
    match value::<props::RangeValue>(told, changed) {
        announcement::Change::To(range) => announcement::Change::To(range.map(Number::rounded)),
        announcement::Change::Keep => announcement::Change::Keep,
    }
}

#[cfg(test)]
mod tests {
    use verbatim_model::property::{PropertyId, PropertyValue};
    use verbatim_model::{State, StateSet};
    use verbatim_protocol::peer::EventKind as K;
    use verbatim_protocol::peer::tell::EVENT_KINDS;
    use verbatim_protocol::peer::{AppFailure, Cached, PropertyRead, PropertyReads};

    use super::{Becomes, Carries, MadeByCore, Whose, becomes, nothing_read, nothing_read_fields};
    use crate::features::announcement::Presented;
    use crate::features::{FocusRead, FocusReadFields, Placed};
    use crate::objects::behaviours::{Judged, Rules};

    /// A change of states is told from the event's cache, which cannot say that
    /// a document is read-only. One read so stays so, told of a text whose Value
    /// pattern does not say whether it is, or whose read of that failed; told of
    /// any other control the states are as told. NVDA,
    /// which reads the states again, finds both
    /// (`NVDAObjects/UIA/__init__.py` 2105 to 2119).
    #[test]
    fn a_document_read_as_read_only_stays_so_through_a_told_change_of_states() {
        type Flag = (PropertyId, Result<Option<bool>, AppFailure>);
        let told = |states: &[State], flags: &[Flag]| {
            let states = PropertyValue::States(states.iter().copied().collect());
            let flags = flags
                .iter()
                .map(|(id, flag)| (*id, flag.map(|flag| flag.map(PropertyValue::Flag))));
            let reads = [(PropertyId::States, Ok(Some(states)))]
                .into_iter()
                .chain(flags);
            let reads = reads.map(|(id, value)| PropertyRead { id, value });
            let cached = Cached::new(PropertyReads(reads.collect())).expect("of their kinds");
            Carries::of(&cached, Some(PropertyId::States), Whose::Focus).expect("not given up")
        };
        let text = |has| (PropertyId::HasTextPattern, has);
        let value = |says| (PropertyId::ValueIsReadOnly, says);
        let (yes, no) = (Ok(Some(true)), Ok(Some(false)));
        let failed = Err(AppFailure::TimedOut);
        let after = |was: &[State], flags: &[Flag]| {
            let read = told(was, &[]).update(&nothing_read());
            let read = told(&[State::Expanded], flags).update(&read);
            read.states().expect("as told").copied()
        };
        let set = |states: &[State]| Some(states.iter().copied().collect::<StateSet>());
        let read_only = [State::ReadOnly];
        let kept = set(&[State::ReadOnly, State::Expanded]);
        let as_told = set(&[State::Expanded]);
        for unsaid in [Ok(None), failed] {
            assert_eq!(after(&read_only, &[text(yes), value(unsaid)]), kept);
            assert_eq!(after(&read_only, &[text(failed), value(unsaid)]), kept);
            assert_eq!(after(&read_only, &[text(no), value(unsaid)]), as_told);
            assert_eq!(after(&[], &[text(yes), value(unsaid)]), as_told);
        }
        assert_eq!(after(&read_only, &[text(yes)]), kept);
        assert_eq!(after(&read_only, &[text(yes), value(no)]), as_told);
    }

    /// What the change of each property costs when its own read fails, the
    /// others answering: NVDA, which reads it again, takes a name and a
    /// description as empty, and gives up the event of a value or of states
    /// (`NVDAObjects/UIA/__init__.py` 1883 to 1932, 2358 to 2375 and 1898 to
    /// 1902), after which what was held is held still.
    #[test]
    fn a_changes_own_failed_read_clears_a_text_and_gives_up_a_value_and_states() {
        let expected = [
            (PropertyId::Name, Some((None, Some("Kept description")))),
            (PropertyId::Description, Some((Some("Kept name"), None))),
            (PropertyId::Value, None),
            (PropertyId::RangeValue, None),
            (PropertyId::States, None),
        ];
        for (id, cost) in expected {
            let mut reads = vec![PropertyRead {
                id,
                value: Err(AppFailure::TimedOut),
            }];
            if id != PropertyId::Value {
                reads.push(PropertyRead {
                    id: PropertyId::Value,
                    value: Ok(Some(PropertyValue::Text("Kept value".to_owned()))),
                });
            }
            reads.push(PropertyRead {
                id: PropertyId::HasValuePattern,
                value: Ok(Some(PropertyValue::Flag(false))),
            });
            let told = Cached::new(PropertyReads(reads)).expect("of their kinds");
            let after =
                Carries::of(&told, Some(id), Whose::Focus).map(|carries| carries.update(&kept()));
            let after = after.as_ref().map(|read| {
                assert_eq!(read.value(), kept().value(), "{id:?}");
                assert_eq!(read.states(), kept().states(), "{id:?}");
                let text = |text: Result<Option<&String>, _>| text.expect("read").cloned();
                (text(read.name()), text(read.description()))
            });
            let owned = |text: Option<&str>| text.map(str::to_owned);
            let cost = cost.map(|(name, described)| (owned(name), owned(described)));
            assert_eq!(after, cost, "{id:?}");
        }
    }

    /// A toggle button held not pressed, pressed and released while its control
    /// type cannot be read: told as of no known role, its states are made those
    /// of the button NVDA holds (`UIAHandler/__init__.py` 1012), and the change
    /// of any other control is given up.
    #[test]
    fn a_change_of_the_focuss_states_with_its_role_unread_is_told_by_the_role_kept() {
        let told = |states: &[State]| {
            let states = states.iter().copied().collect();
            let reads = vec![
                PropertyRead {
                    id: PropertyId::Role,
                    value: Err(AppFailure::Unreadable),
                },
                PropertyRead {
                    id: PropertyId::States,
                    value: Ok(Some(PropertyValue::States(states))),
                },
            ];
            Cached::new(PropertyReads(reads)).expect("of their kinds")
        };
        let toggle = |states: &[State]| {
            FocusRead::new(FocusReadFields {
                role: Ok(Some(verbatim_model::Role::ToggleButton)),
                states: Ok(Some(states.iter().copied().collect())),
                ..nothing_read_fields()
            })
        };
        let changed = Some(PropertyId::States);
        let pressed = told(&[State::Focused, State::Checkable, State::Checked]);
        let released = told(&[State::Focused, State::Checkable]);
        let mut held = toggle(&[State::Focused]);
        for (told, now) in [
            (&pressed, toggle(&[State::Focused, State::Pressed])),
            (&released, toggle(&[State::Focused])),
        ] {
            let carries = Carries::of(told, changed, Whose::Focus).expect("not given up");
            held = carries.update(&held);
            assert_eq!(held.states(), now.states());
            assert_eq!(held.role(), now.role());
            assert!(Carries::of(told, changed, Whose::Other).is_none());
        }
    }

    /// What a read of the focus found, each text one that would be heard.
    fn kept() -> FocusRead {
        FocusRead::new(FocusReadFields {
            name: Ok(Some("Kept name".to_owned())),
            role: Ok(Some(verbatim_model::Role::EditableText)),
            value: Ok(Some("Kept value".to_owned())),
            states: Ok(Some([State::ReadOnly].into_iter().collect())),
            description: Ok(Some("Kept description".to_owned())),
            ..nothing_read_fields()
        })
    }

    /// A name cached beside another property's change is not taken, whatever
    /// its read held, so a failed one clears nothing; a changed name is.
    #[test]
    fn a_name_is_taken_only_as_the_change_itself() {
        let named = |name| {
            let id = PropertyId::Name;
            let reads = PropertyReads(vec![PropertyRead { id, value: name }]);
            Cached::new(reads).expect("of its kind")
        };
        let text = |name: &str| Ok(Some(PropertyValue::Text(name.to_owned())));
        let after = |name, changed| {
            let of =
                |told, changed| Carries::of(&told, changed, Whose::Focus).expect("not given up");
            let kept = of(named(text("Kept")), Some(PropertyId::Name));
            let read = of(named(name), changed).update(&kept.update(&nothing_read()));
            read.name().expect("read").cloned()
        };
        let kept = Some("Kept".to_owned());
        let (value, name) = (Some(PropertyId::Value), Some(PropertyId::Name));
        assert_eq!(after(Err(AppFailure::TimedOut), value), kept);
        assert_eq!(after(text("New"), value), kept);
        assert_eq!(after(text("New"), name), Some("New".to_owned()));
    }

    /// Each value a property's change carries, its read failing beside the
    /// change, clears nothing of what a read of the focus found.
    #[test]
    fn a_failed_read_beside_a_change_clears_nothing() {
        let text = |text: &str| Ok(Some(PropertyValue::Text(text.to_owned())));
        let range = verbatim_model::property::Number::finite(5.0).expect("finite");
        let new = [
            (PropertyId::Name, text("new")),
            (PropertyId::Value, text("new")),
            (
                PropertyId::RangeValue,
                Ok(Some(PropertyValue::Number(range))),
            ),
            (PropertyId::Description, text("new")),
            (
                PropertyId::States,
                Ok(Some(PropertyValue::States(StateSet::default()))),
            ),
        ];
        let cached = K::UiaPropertyChanged.entry().cached.iter();
        let mut failing: Vec<PropertyId> = cached.map(|id| id.id()).collect();
        failing.extend(new.iter().map(|(id, _)| *id));
        failing.dedup();
        for (changed, value) in &new {
            for id in failing.iter().filter(|id| *id != changed) {
                let mut reads = vec![(*changed, value.clone())];
                for (flag, set) in [
                    (PropertyId::HasTextPattern, true),
                    (PropertyId::HasValuePattern, false),
                ] {
                    if flag != *id {
                        reads.push((flag, Ok(Some(PropertyValue::Flag(set)))));
                    }
                }
                reads.push((*id, Err(AppFailure::TimedOut)));
                let reads = reads.into_iter();
                let reads = reads.map(|(id, value)| PropertyRead { id, value });
                let told = Cached::new(PropertyReads(reads.collect())).expect("of their kinds");
                let after = Carries::of(&told, Some(*changed), Whose::Focus).expect("not given up");
                let after = after.update(&kept());
                let what = format!("{id:?} failing beside {changed:?}");
                let kept = kept();
                assert_eq!(after.role(), kept.role(), "{what}");
                assert_eq!(after.states(), kept.states(), "{what}");
                if *changed != PropertyId::Name {
                    assert_eq!(after.name(), kept.name(), "{what}");
                }
                if *changed != PropertyId::Description {
                    assert_eq!(after.description(), kept.description(), "{what}");
                }
                if !matches!(changed, PropertyId::Value | PropertyId::RangeValue) {
                    assert_eq!(after.value(), kept.value(), "{what}");
                }
            }
        }
    }

    /// A change of the value of an item in File Explorer's items view, its name
    /// again, leaves it with none, as its focus had (NVDA's `UIItem`), so that
    /// nothing is said; another control's is told.
    #[test]
    fn a_changed_value_of_an_items_view_item_is_none() {
        let text = |text: &str| Ok(Some(PropertyValue::Text(text.to_owned())));
        for (class, value) in [("UIItem", None), ("Edit", Some("Notes"))] {
            let reads = [(PropertyId::Value, "Notes"), (PropertyId::ClassName, class)];
            let reads = reads.map(|(id, value)| PropertyRead {
                id,
                value: text(value),
            });
            let told = Cached::new(PropertyReads(reads.into())).expect("of their kinds");
            let carries = Carries::of(&told, Some(PropertyId::Value), Whose::Focus);
            let after = carries.expect("not given up").update(&nothing_read());
            assert_eq!(after.value().expect("read").map(String::as_str), value);
        }
    }

    /// The variant of `What` an event becomes, `None` for none.
    fn data(kind: K, property: Option<PropertyId>) -> Option<String> {
        let what = match becomes(kind, property) {
            Becomes::Change(change) => {
                let rules = Rules::loaded();
                let read = nothing_read();
                let presented = Presented::of(&read, &Placed::TOLD, Judged::UNREAD, &rules);
                change(presented, None)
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
            (PropertyId::RangeValue, Some("ValueChange")),
            (PropertyId::States, Some("StateChange")),
            (PropertyId::ItemStatus, None),
            (PropertyId::Rect, None),
        ] {
            let told = data(K::UiaPropertyChanged, Some(property));
            assert_eq!(told.as_deref(), what, "{property:?}");
        }
    }
}
