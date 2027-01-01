//! Making a told event's data.

use verbatim_model::property::{Property, props};
use verbatim_protocol::peer::window::TellWindow;
use verbatim_protocol::peer::{AppFailure, Cached, EventKind, NoAnswer, tell};
use verbatim_rule_matcher::{KnownWindow, SeenClass};

use super::carrying::Carrying;
use super::run::{kept, kept_behaviours, reported};
use super::{Bare, DescriptionChange, NameChange, On, StateChange, ValueChange};
use crate::control_behaviours::behaviours::{self, ClassRead, Judged, UiaFacts};
use crate::features::announcement::Presented;
use crate::features::{FocusRead, FocusReadFields, FocusedRead};
use crate::machinery::commands_and_events::event::{Event, EventObject};
use crate::machinery::commands_and_events::event_names::{ChangedProperty, Named, nvda_events};
use crate::machinery::commands_and_events::events::{self, Ended, Start};
use crate::machinery::commands_and_events::job_kinds::{Facts, Runs};
use crate::machinery::cx::Cx;
use crate::machinery::jobs::failure::OrEmpty;
use crate::machinery::settings_apps_and_rules::rules::ProgramRules;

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
    let behaviours = chosen_told(event.window(), event.cached(), seen_by(event))?;
    let read = role_told(event.cached());
    let presented = Presented::told(&read, behaviours);
    Some((presented, behaviours))
}

/// The behaviours of the control a told event of a kind with no values is
/// about: a focus-ancestry entry's, kept since its commit, or any other's,
/// chosen from the values its tell carries; `None` as [`chosen_told`].
pub(super) fn told_behaviours(cx: &Cx, event: &Event<On>) -> Option<Judged> {
    kept_behaviours(cx, event.object().ancestry_entry())
        .or_else(|| chosen_told(event.window(), event.cached(), seen_by(event)))
}

/// The behaviours of a control outside the focus ancestry, chosen from the
/// values `told` with it, which every UI Automation kind caches as NVDA's
/// base cache request has them (`UIAHandler/__init__.py` 61 to 74 and 548 to
/// 555), and from the class its tell's `window` is seen as by
/// `seen_by`: unread when the tell's
/// kind caches not all of them, as an MSAA event's caches nothing, or
/// its window's walk failed. `None` when the event is given up
/// ([`Unclassed::Failed`]).
// TODO(port): the rules of extensions on behaviours, for a progress bar outside the focus,
// once it is reported (`docs/roadmap/focus.md`, "Background progress bar reporting"): no
// rule makes one, or keeps one from being so, by these facts alone.
pub(crate) fn chosen_told(
    window: &TellWindow,
    told: &Cached,
    seen_by: ProgramRules<'_>,
) -> Option<Judged> {
    let window_class = match window {
        Ok(Some(facts)) => seen_by.seen(KnownWindow::Read(&facts.window.raw)),
        Ok(None) => None,
        Err(NoAnswer::Gone | NoAnswer::Failed(_) | NoAnswer::Defect) => {
            return Some(Judged::UNREAD);
        }
    };
    match class_cached(window_class, told) {
        Ok(class) => Some(Judged::chosen(behaviours::of(&class))),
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
    let has_window = match carried::<props::NativeWindow>(told) {
        Carried::Failed(_) => return Err(Unclassed::Failed),
        Carried::Nothing => None,
        Carried::Read(window) => Some(window.is_some()),
    };
    if matches!(carried::<props::ControlType>(told), Carried::Failed(_)) {
        return Err(Unclassed::Failed);
    }
    // Only UI Automation caches these. No cache holds a parent's automation id, so
    // a suggestion outside the focus ancestry is told with its own role.
    Ok(ClassRead::of_element(
        carried::<props::Role>(told).or_fail()?,
        window_class,
        UiaFacts::new(
            carried::<props::HasTextPattern>(told).or_unset()?,
            has_window,
            Ok(carried::<props::ClassName>(told).or_fail()?),
            // One that failed is empty (1866 to 1871).
            carried::<props::AutomationId>(told).answered()?,
            Ok(carried::<props::FrameworkId>(told).or_fail()?),
        ),
    ))
}

/// What a tell carries of a property. A read that failed is no answer, so no
/// `?` opens this: each use says what a failure does, as the readers'
/// `values::Asked` does.
enum Carried<T> {
    /// Nothing: its kind caches none.
    Nothing,
    /// A read that failed.
    Failed(AppFailure),
    /// Its value, `None` when the control has none.
    Read(Option<T>),
}

impl<T> Carried<T> {
    /// The value, none when its read failed.
    fn or_unset(self) -> Result<Option<T>, Unclassed> {
        self.answered().map(OrEmpty::or_empty)
    }

    /// The read, a failed one with it.
    fn answered(self) -> Result<Result<Option<T>, AppFailure>, Unclassed> {
        match self {
            Self::Nothing => Err(Unclassed::Uncached),
            Self::Failed(why) => Ok(Err(why)),
            Self::Read(value) => Ok(Ok(value)),
        }
    }

    /// The value that was read with the event, where Core's own `read` of it failed.
    fn or_told(self, read: Result<Option<T>, AppFailure>) -> Result<Option<T>, AppFailure> {
        match self {
            Self::Read(told) => read.or(Ok(told)),
            Self::Nothing | Self::Failed(_) => read,
        }
    }

    /// The value, the event given up when its read failed.
    fn or_fail(self) -> Result<Option<T>, Unclassed> {
        match self {
            Self::Nothing => Err(Unclassed::Uncached),
            Self::Failed(_) => Err(Unclassed::Failed),
            Self::Read(value) => Ok(value),
        }
    }
}

/// What `told` carries of `P`.
fn carried<P: Property>(told: &Cached) -> Carried<P::Value> {
    match told.answer(P::ID).map(|answer| &answer.value) {
        None => Carried::Nothing,
        Some(Err(why)) => Carried::Failed(*why),
        // `Cached` holds each value as its property's kind, so it is taken.
        Some(Ok(value)) => Carried::Read(value.clone().and_then(P::take)),
    }
}

/// `read`, of the focus that an event `told`, with the type that came with the event where
/// Core's own read of it failed: NVDA keeps the control type that its element was made with
/// (`NVDAObjects/UIA/__init__.py` 1898 to 1902).
///
/// The role stands in only where the states were read. The reader makes the states of a
/// control with a toggle state, or that can be selected, by its type, so they fail with it,
/// and the role said without them would be false: a check box that is checked would be
/// "not checked". A value that fails with the type is only left out, and the control type,
/// which the rules of extensions see, says nothing by itself and is true.
pub(crate) fn with_type_told(read: FocusedRead, told: &Cached) -> FocusedRead {
    let control = read.control();
    let role = control.role().map(Option::<&_>::copied);
    let role = if control.states().is_ok() {
        carried::<props::Role>(told).or_told(role)
    } else {
        role
    };
    let control_type = control.control_type().map(Option::<&_>::copied);
    let control_type = carried::<props::ControlType>(told).or_told(control_type);
    read.typed(role, control_type)
}

/// What an event of `kind`, telling the change `told` when it is a
/// property's change, becomes, by NVDA's name for it.
fn becomes(kind: EventKind, told: Option<tell::Changed>) -> Becomes {
    match Facts::of(kind).runs {
        Runs::ItsNames => Becomes::of(Named::of(kind, told)),
        Runs::NoneYet => Becomes::Nothing,
    }
}

/// A read of the role alone, as `told` carries it.
fn role_told(told: &Cached) -> FocusRead {
    let role = match carried::<props::Role>(told) {
        Carried::Read(role) => role,
        Carried::Failed(_) | Carried::Nothing => None,
    };
    FocusRead::new(FocusReadFields {
        role: Ok(role),
        ..FocusReadFields::unread()
    })
}

#[cfg(test)]
mod tests {
    use verbatim_protocol::peer::tell::EVENT_KINDS;

    use super::{Becomes, Facts, Named, Runs, becomes};

    /// A kind is marked as not ported yet only while its name has handlers, which it
    /// would run without the mark: on the kind of a name with none, the mark would
    /// silence the handlers that the name comes to have. With it, none are run.
    #[test]
    fn a_kind_marked_as_not_ported_runs_none_of_the_handlers_its_name_has() {
        for kind in EVENT_KINDS.iter().copied() {
            if Facts::of(kind).runs == Runs::NoneYet {
                let named = Becomes::of(Named::of(kind, None));
                assert!(!matches!(named, Becomes::Nothing), "{kind:?}");
                assert!(matches!(becomes(kind, None), Becomes::Nothing), "{kind:?}");
            }
        }
    }
}
