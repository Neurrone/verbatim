//! Making a told event's data.

use verbatim_protocol::peer::{AppFailure, EventKind, NodeApi, tell};
use verbatim_rule_matcher::{KnownWindow, SeenClass};

use super::carrying::Carrying;
use super::run::{kept, kept_behaviours, reported};
use super::{Bare, DescriptionChange, NameChange, On, StateChange, ValueChange};
use crate::control_behaviours::behaviours::{self, ClassRead, Judged, UiaFacts};
use crate::features::announcement::Presented;
use crate::features::{FocusRead, FocusReadFields, FocusedRead, role_kept};
use crate::machinery::commands_and_events::event::Event;
use crate::machinery::commands_and_events::event_judging::NearWindow;
use crate::machinery::commands_and_events::event_names::{ChangedProperty, Named, nvda_events};
use crate::machinery::commands_and_events::events::{self, Ended, Start};
use crate::machinery::commands_and_events::job_kinds::{Facts, Runs};
use crate::machinery::commands_and_events::uia_events::ElementFacts;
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
pub(crate) async fn told(cx: &mut Cx, event: &Event, on: &On) -> Result<(), Ended> {
    match becomes(event.kind(), event.changed()) {
        Becomes::Change(changed) => {
            let Some((presented, behaviours)) = told_presented(cx, event, on) else {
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
        Becomes::Bare(kind) => match told_behaviours(cx, event, on) {
            Some(behaviours) => kind.told(cx, on, behaviours).await,
            None => Ok(()),
        },
        Becomes::Carrying(kind) => kind.told(cx, event, on).await,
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
/// it with the role its event brought alone, its behaviours chosen from
/// what it brought and its window's class. `None` as [`chosen_told`].
fn told_presented(cx: &Cx, event: &Event, on: &On) -> Option<(Presented, Judged)> {
    if let Some(kept) = kept(cx, on.ancestry_entry()) {
        return Some(kept);
    }
    let behaviours = chosen(event)?;
    let presented = Presented::told(&role_told(event), behaviours);
    Some((presented, behaviours))
}

/// The behaviours of the control `on`, which a told event of a kind with no values is
/// about: a focus-ancestry entry's, kept since its commit, or any other's,
/// chosen from what its event brought; `None` as [`chosen_told`].
pub(super) fn told_behaviours(cx: &Cx, event: &Event, on: &On) -> Option<Judged> {
    kept_behaviours(cx, on.ancestry_entry()).or_else(|| chosen(event))
}

/// The behaviours of a control outside the focus ancestry, chosen from the
/// `facts` told with it, which every UI Automation kind brings as NVDA's
/// base cache request has them (`UIAHandler/__init__.py` 61 to 74 and 548 to
/// 555), and from the class its event's `window` is seen as by
/// `seen_by`: unread when the event brings none, as an MSAA event does, or
/// its window's walk failed. `None` when the event is given up ([`class_told`]).
// TODO(port): the rules of extensions on behaviours, for a progress bar outside the focus,
// once it is reported (`docs/roadmap/focus.md`, "Background progress bar reporting"): no
// rule makes one, or keeps one from being so, by these facts alone.
pub(crate) fn chosen_told(
    window: NearWindow<'_>,
    facts: Option<&ElementFacts>,
    seen_by: ProgramRules<'_>,
) -> Option<Judged> {
    let window_class = match window {
        NearWindow::Of(facts) => seen_by.seen(KnownWindow::Read(&facts.window.raw)),
        NearWindow::None => None,
        NearWindow::NotFound => return Some(Judged::UNREAD),
    };
    let Some(facts) = facts else {
        return Some(Judged::UNREAD);
    };
    let class = class_told(window_class, facts).ok()?;
    Some(Judged::chosen(behaviours::of(&class)))
}

/// [`chosen_told`] of what `event` is about.
fn chosen(event: &Event) -> Option<Judged> {
    let seen_by = event.generation().on(event.program());
    chosen_told(event.window(), event.facts(), seen_by)
}

/// What an element is told apart by, from the `facts` told with it and its
/// window's class as it is seen.
///
/// # Errors
///
/// A failed read that NVDA makes no object without, giving the event up: of the window an
/// element is, as it makes the object (`NVDAObjects/UIA/__init__.py` 1596), and of the
/// control type, the class name and the framework, as it chooses its classes (1222, 1223
/// and 1446).
pub(crate) fn class_told(
    window_class: Option<SeenClass>,
    facts: &ElementFacts,
) -> Result<ClassRead, AppFailure> {
    let has_window = facts.own_window?.is_some();
    // The role may be judged with no control type, as a dialog's is.
    facts.control_type?;
    // No event brings a parent's automation id, so a suggestion outside the focus ancestry
    // is told with its own role.
    Ok(ClassRead::of_element(
        facts.role?,
        window_class,
        UiaFacts::new(
            facts.has_text.or_empty(),
            Some(has_window),
            Ok(facts.class_name.clone()?),
            // One that failed is empty (1866 to 1871).
            facts.automation_id.clone(),
            Ok(facts.framework.clone()?),
        ),
    ))
}

/// `read`, of the focus that an event told with `facts`, with the type that came with the
/// event where Core's own read of it failed, the role as [`role_kept`] has it. A value that
/// fails with the type is only left out, and the control type, which the rules of extensions
/// see, says nothing by itself and is true.
pub(crate) fn with_type_told(read: FocusedRead, facts: &ElementFacts) -> FocusedRead {
    let control = read.control();
    let role = control.role().map(Option::<&_>::copied);
    let made_with = facts.role.ok().flatten();
    let role = role_kept(NodeApi::Uia, role, control.states(), made_with);
    let control_type = control.control_type().map(Option::<&_>::copied);
    let control_type = match facts.control_type {
        Ok(told) => control_type.or(Ok(told)),
        Err(_) => control_type,
    };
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

/// A read of the role alone, as `event` brought it.
fn role_told(event: &Event) -> FocusRead {
    let role = event.facts().and_then(|facts| facts.role.ok().flatten());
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
