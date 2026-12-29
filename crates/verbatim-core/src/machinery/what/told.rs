//! Making a told event's data.

use verbatim_model::property::{Property, props};
use verbatim_protocol::peer::window::TellWindow;
use verbatim_protocol::peer::{AppFailure, Cached, EventKind, NoAnswer, NodeApi, tell};
use verbatim_rule_matcher::{KnownWindow, SeenClass};

use super::carrying::Carrying;
use super::run::{kept, kept_behaviours, reported};
use super::{Bare, DescriptionChange, NameChange, On, StateChange, ValueChange};
use crate::features::announcement::Presented;
use crate::features::{FocusRead, FocusReadFields, Placed};
use crate::machinery::cx::Cx;
use crate::machinery::event::{Event, EventObject};
use crate::machinery::events::{self, Ended, Start};
use crate::machinery::named::{ChangedProperty, Named, nvda_events};
use crate::machinery::rules::ProgramRules;
use crate::objects::behaviours::{self, ClassRead, Judged, Rules, UiaFacts};

/// What a tell's kind becomes.
#[derive(Debug)]
enum Becomes {
    /// A change of this property.
    Change(ChangedProperty),
    /// A kind that carries nothing.
    Bare(Bare),
    /// A kind that carries what its tell brought.
    Carrying(Carrying),
    /// No list takes it: Core's own or not yet ported.
    Nothing,
}

/// Declares what an event becomes by NVDA's name for it, from the group of its row in
/// [`nvda_events`].
macro_rules! becomes {
    (
        bare: {$($(#[$bdoc:meta])* $bare:ident $btext:literal [$btest:ident] => $blist:ident,)*}
        told: {$($(#[$tdoc:meta])* $told:ident $ttext:literal [$ttest:ident] => $tlist:ident,)*}
        untaken: {$($(#[$udoc:meta])* $untaken:ident $utext:literal [$utest:ident],)*}
    ) => {
        impl Becomes {
            /// What an event of this name becomes.
            const fn of(named: Named) -> Self {
                match named {
                    Named::Change(changed) => Self::Change(changed),
                    $(Named::$bare => Self::Bare(Bare::$bare),)*
                    $(Named::$told => Self::Carrying(Carrying::$told),)*
                    $(Named::$untaken)|* => Self::Nothing,
                }
            }
        }
    };
}
nvda_events!(becomes);

/// Runs the event `event` tells from the top of its list, its data made at its
/// turn with no read: nothing for a kind no list takes and for an event NVDA
/// gives up, as what it needs could not be read. A change that is read
/// (`events::read_now`) does not come here.
pub(crate) async fn told(cx: &mut Cx, event: &Event<On>) -> Result<(), Ended> {
    let on = event.object();
    match becomes(event.kind(), event.changed()) {
        Becomes::Change(changed) => {
            let Some((presented, behaviours)) = told_presented(cx, event) else {
                return Ok(());
            };
            let said = reported(cx, on);
            match changed {
                ChangedProperty::States => {
                    tell(cx, on, behaviours, StateChange::new(presented, said)).await
                }
                ChangedProperty::Name => {
                    tell(cx, on, behaviours, NameChange::new(presented, said)).await
                }
                ChangedProperty::Value => {
                    tell(cx, on, behaviours, ValueChange::new(presented, said)).await
                }
                ChangedProperty::Description => {
                    tell(cx, on, behaviours, DescriptionChange::new(presented, said)).await
                }
            }
        }
        Becomes::Bare(kind) => match told_behaviours(cx, event) {
            Some(behaviours) => kind.told(cx, on, behaviours).await,
            None => Ok(()),
        },
        Becomes::Carrying(kind) => kind.told(cx, event).await,
        Becomes::Nothing => Ok(()),
    }
}

/// Runs an event of `data` told about `on`, a control with `behaviours`.
pub(super) async fn tell<E: super::Carried>(
    cx: &mut Cx,
    on: &On,
    behaviours: Judged,
    data: E,
) -> Result<(), Ended> {
    let number = cx.nesting.number();
    events::run(cx, on, data, behaviours, Start::Top, number).await
}

/// What a control whose told change is not read is presented as, with its
/// behaviours; nothing of the change is said. One of the focus ancestry, an
/// edit field's value, is presented as the ancestry keeps it, and one outside
/// it with the role its tell was cached with alone, its behaviours chosen from
/// the cached values and its window's class. `None` as [`chosen_told`].
fn told_presented(cx: &Cx, event: &Event<On>) -> Option<(Presented, Judged)> {
    if let Some(kept) = kept(cx, event.object().ancestry_entry()) {
        return Some(kept);
    }
    let rules = Rules::loaded();
    let behaviours = chosen_told(event.window(), event.cached(), seen_by(event), &rules)?;
    let read = role_told(event.cached());
    let presented = Presented::of(&read, None, &Placed::TOLD, behaviours, &rules);
    Some((presented, behaviours))
}

/// The behaviours of the control a told event of a kind with no values is
/// about: a focus-ancestry entry's, kept since its commit, or any other's,
/// chosen from the values its tell carries; `None` as [`chosen_told`].
pub(super) fn told_behaviours(cx: &Cx, event: &Event<On>) -> Option<Judged> {
    kept_behaviours(cx, event.object().ancestry_entry()).or_else(|| {
        chosen_told(
            event.window(),
            event.cached(),
            seen_by(event),
            &Rules::loaded(),
        )
    })
}

/// The behaviours of a control outside the focus ancestry, chosen from the
/// values `told` with it, which every UI Automation kind caches as NVDA's
/// base cache request has them (`UIAHandler/__init__.py` 61 to 74 and 548 to
/// 555), and from the class its tell's `window` is seen as by
/// `seen_by`: unread when the tell's
/// kind caches not all of them, as an MSAA event's caches nothing, or
/// its window's walk failed. `None` when the event is given up
/// ([`Unclassed::Failed`]).
pub(crate) fn chosen_told(
    window: &TellWindow,
    told: &Cached,
    seen_by: ProgramRules<'_>,
    rules: &Rules<'_>,
) -> Option<Judged> {
    let window_class = match window {
        Ok(Some(facts)) => seen_by.seen(KnownWindow::Read(&facts.window.raw)),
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

/// The rules a told event was judged by, on the program its control's window is
/// of: its element's placed window says which, and an element the reader keeps
/// nothing for names none.
fn seen_by(event: &Event<On>) -> ProgramRules<'_> {
    let window = match event.object() {
        On::Element(EventObject::Element(element)) => element.token().object().window(),
        On::Element(EventObject::Followed(_) | EventObject::Msaa(_))
        | On::Focus(_)
        | On::Ancestor(_) => None,
    };
    event
        .generation()
        .on(window.and_then(|window| window.program.name()))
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
/// window's class as it is seen.
///
/// # Errors
///
/// [`Unclassed`].
pub(crate) fn class_cached(
    window_class: Option<SeenClass>,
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

/// What an event of `kind`, telling the change `told` when it is a
/// property's change, becomes, by NVDA's name for it.
fn becomes(kind: EventKind, told: Option<tell::Changed>) -> Becomes {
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
    Becomes::of(Named::of(kind, told))
}

/// A read of the role alone, as `told` carries it.
fn role_told(told: &Cached) -> FocusRead {
    let role = match carried::<props::Role>(told) {
        Carried::Read(role) => role,
        Carried::Failed | Carried::Nothing => None,
    };
    FocusRead::new(FocusReadFields {
        role: Ok(role),
        ..FocusReadFields::unread()
    })
}

#[cfg(test)]
mod tests {
    use verbatim_protocol::peer::EventKind as K;
    use verbatim_protocol::peer::tell::{Changed, EVENT_KINDS, StateBy};

    use super::{Becomes, ChangedProperty, Named, becomes};

    /// Handlers are run for each kind told whose name has any, but for these, which are
    /// not yet ported, and for each property that NVDA names a change of.
    #[test]
    fn handlers_are_run_for_each_kind_whose_name_has_any_but_those_left_out() {
        let nothing = |becomes| matches!(becomes, Becomes::Nothing);
        let left_out = |kind: &K| {
            nothing(becomes(*kind, None)) && !nothing(Becomes::of(Named::of(*kind, None)))
        };
        let left_out: Vec<_> = EVENT_KINDS.iter().copied().filter(left_out).collect();
        let expected = [
            K::Ia2CaretMoved,
            K::ConsoleCaret,
            K::UiaProgress,
            K::UiaSelectionAdded,
            K::UiaSelectionRemoved,
            K::UiaDragStarted,
            K::UiaDragCancelled,
            K::UiaDragCompleted,
        ];
        assert_eq!(left_out, expected);
        for (property, change) in [
            (Changed::Name, Some(ChangedProperty::Name)),
            (Changed::Description, Some(ChangedProperty::Description)),
            (Changed::Value, Some(ChangedProperty::Value)),
            (
                Changed::States(StateBy::IsEnabled),
                Some(ChangedProperty::States),
            ),
            (Changed::ItemStatus, None),
            (Changed::Suggestions, None),
        ] {
            let told = match becomes(K::UiaPropertyChanged, Some(property)) {
                Becomes::Change(change) => Some(change),
                Becomes::Bare(_) | Becomes::Carrying(_) | Becomes::Nothing => None,
            };
            assert_eq!(told, change, "{property:?}");
        }
    }
}
