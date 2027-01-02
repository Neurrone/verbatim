//! Making a told event's data.

use verbatim_protocol::peer::{AppFailure, EventKind, NodeApi};
use verbatim_rule_matcher::{KnownWindow, SeenClass};

use super::run::{kept, kept_behaviours, reported};
use super::{Bare, DescriptionChange, NameChange, On, StateChange, ValueChange};
use crate::control_behaviours::behaviours::{self, ClassRead, Judged, UiaFacts};
use crate::features::announcement::Presented;
use crate::features::{FocusRead, FocusReadFields, FocusedRead, role_kept};
use crate::machinery::commands_and_events::event::{Event, SourceEvent};
use crate::machinery::commands_and_events::event_judging::NearWindow;
use crate::machinery::commands_and_events::event_names::{ChangedProperty, Named, nvda_events};
use crate::machinery::commands_and_events::events::{self, Ended, Start};
use crate::machinery::commands_and_events::job_kinds::{Facts, Runs};
use crate::machinery::commands_and_events::uia_events::ElementFacts;
use crate::machinery::cx::Cx;
use crate::machinery::jobs::failure::OrEmpty;
use crate::machinery::settings_apps_and_rules::rules::ProgramRules;

/// Declares [`FeatureEvent`] and what an event is as one, by NVDA's name for it, from the
/// group of its row in [`nvda_events`].
macro_rules! feature_event {
    (
        bare: {$($(#[$bdoc:meta])* $bare:ident $btext:literal [$btest:ident] => $blist:ident,)*}
        told: {$($(#[$tdoc:meta])* $told:ident $ttext:literal [$ttest:ident] => $tlist:ident,)*}
        untaken: {$($(#[$udoc:meta])* $untaken:ident $utext:literal [$utest:ident],)*}
    ) => {
        /// A queued event as features see it, whichever source told it.
        #[derive(Debug)]
        pub(crate) enum FeatureEvent {
            /// A change of this property.
            Change(ChangedProperty),
            /// An event that carries nothing.
            Bare(Bare),
            $($(#[$tdoc])* $told(super::$told),)*
        }

        impl FeatureEvent {
            /// The event `source` of `kind`, which goes by `named`: `None` where no handler
            /// takes it, as one of Core's own or one not ported yet.
            pub(in crate::machinery) fn of(
                kind: EventKind,
                named: Named,
                source: &SourceEvent,
            ) -> Option<Self> {
                match Facts::of(kind).runs {
                    Runs::NoneYet => return None,
                    Runs::ItsNames => {}
                }
                match named {
                    Named::Change(changed) => Some(Self::Change(changed)),
                    $(Named::$bare => Some(Self::Bare(Bare::$bare)),)*
                    $(Named::$told => super::$told::brought(source).map(Self::$told),)*
                    $(Named::$untaken)|* => None,
                }
            }

            /// Runs it, which `event` is, about `on` from the top of its list, its data made
            /// with no read: nothing for an event NVDA gives up, as what it needs could not
            /// be read. A change that is read (`events::read_now`) does not come here.
            pub(in crate::machinery) async fn told(
                self,
                cx: &mut Cx,
                event: &Event,
                on: &On,
            ) -> Result<(), Ended> {
                match self {
                    Self::Change(changed) => told_change(cx, changed, event, on).await,
                    Self::Bare(kind) => match told_behaviours(cx, event, on) {
                        Some(behaviours) => kind.told(cx, on, behaviours).await,
                        None => Ok(()),
                    },
                    $(Self::$told(data) => match told_behaviours(cx, event, on) {
                        Some(behaviours) => tell(cx, on, behaviours, data).await,
                        None => Ok(()),
                    },)*
                }
            }
        }
    };
}
nvda_events!(feature_event);

/// Runs the change of `changed` that `event` tells of `on`, whose control is not read.
async fn told_change(
    cx: &mut Cx,
    changed: ChangedProperty,
    event: &Event,
    on: &On,
) -> Result<(), Ended> {
    let Some((presented, behaviours)) = told_presented(cx, event, on) else {
        return Ok(());
    };
    let said = reported(cx, on);
    match changed {
        ChangedProperty::States => {
            tell(cx, on, behaviours, StateChange::new(presented, said)).await
        }
        ChangedProperty::Name => tell(cx, on, behaviours, NameChange::new(presented, said)).await,
        ChangedProperty::Value => tell(cx, on, behaviours, ValueChange::new(presented, said)).await,
        ChangedProperty::Description => {
            tell(cx, on, behaviours, DescriptionChange::new(presented, said)).await
        }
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
    let (role, behaviours) = event.brought_alone()?;
    let role = FocusRead::new(FocusReadFields {
        role: Ok(role),
        ..FocusReadFields::unread()
    });
    let presented = Presented::told(&role, behaviours);
    Some((presented, behaviours))
}

/// The behaviours of the control `on`, which a told event of a kind with no values is
/// about: a focus-ancestry entry's, kept since its commit, or any other's,
/// chosen from what its event brought; `None` as [`chosen_told`].
fn told_behaviours(cx: &Cx, event: &Event, on: &On) -> Option<Judged> {
    kept_behaviours(cx, on.ancestry_entry()).or_else(|| Some(event.brought_alone()?.1))
}

/// The behaviours of a control outside the focus ancestry, chosen from the
/// `facts` told with it, which every UI Automation kind brings as NVDA's
/// base cache request has them (`UIAHandler/__init__.py` 61 to 74 and 548 to
/// 555), and from the class its event's `window` is seen as by
/// `seen_by`: unread when its window's walk failed. `None` when the event is given up ([`class_told`]).
// TODO(port): the rules of extensions on behaviours, for a progress bar outside the focus,
// once it is reported (`docs/roadmap/focus.md`, "Background progress bar reporting"): no
// rule makes one, or keeps one from being so, by these facts alone.
pub(crate) fn chosen_told(
    window: NearWindow<'_>,
    facts: &ElementFacts,
    seen_by: ProgramRules<'_>,
) -> Option<Judged> {
    let window_class = match window {
        NearWindow::Of(facts) => seen_by.seen(KnownWindow::Read(&facts.window.raw)),
        NearWindow::None => None,
        NearWindow::NotFound => return Some(Judged::UNREAD),
    };
    let class = class_told(window_class, facts).ok()?;
    Some(Judged::chosen(behaviours::of(&class)))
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
    let control_type = control_type.or_else(|why| facts.control_type.or(Err(why)));
    read.typed(role, control_type)
}

#[cfg(test)]
mod tests {
    use verbatim_protocol::peer::tell::EVENT_KINDS;

    use crate::machinery::commands_and_events::event_names::{Named, nvda_events};
    use crate::machinery::commands_and_events::job_kinds::{Facts, Runs};

    macro_rules! untaken {
        (
            bare: {$($bare:tt)*}
            told: {$($told:tt)*}
            untaken: {$($(#[$doc:meta])* $untaken:ident $text:literal [$test:ident],)*}
        ) => {
            /// The names that no handler is run for.
            const UNTAKEN: &[Named] = &[$(Named::$untaken),*];
        };
    }
    nvda_events!(untaken);

    /// A kind is marked as not ported yet only while its name has handlers, which it
    /// would run without the mark: on the kind of a name with none, the mark would
    /// silence the handlers that the name comes to have.
    #[test]
    fn a_kind_marked_as_not_ported_has_a_name_with_handlers() {
        for kind in EVENT_KINDS.iter().copied() {
            if Facts::of(kind).runs == Runs::NoneYet {
                assert!(!UNTAKEN.contains(&Named::of(kind)), "{kind:?}");
            }
        }
    }
}
