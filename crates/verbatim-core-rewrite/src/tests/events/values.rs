//! What each kind of event carries, and how a change is told from what was said.

use std::any::Any;

use verbatim_model::property::{Number, PropertyId, PropertyValue};
use verbatim_model::{State, StateSet};
use verbatim_protocol::peer::{
    AppFailure, Cached, EventKind, PropertyRead, PropertyReads, ReaderOutpostTell, ReaderUiaTell,
    RequestNumber, fixtures,
};

use super::lists::runs_list;
use super::{passed, probe_passed, ran, rig, runs, top};
use crate::machinery::events::{Entry, HookAnswer, Hooked};
use crate::probe::{self, EntryScript};
use crate::tests::APP;
use crate::tests::inputs::hears_element;
use crate::tests::rig::{Did, Rig};
use crate::{Change, Cx, Ended, HookId, On, Rewrite, Start, StateChange, ValueChange, Verdict};

/// The application tells, on the focus's watch `watch`, a change of states
/// to `states`.
#[track_caller]
pub(in crate::tests) fn states_now(rig: &mut Rig, watch: RequestNumber, states: &[State]) -> Did {
    let states = PropertyValue::States(states.iter().copied().collect());
    let changed = fixtures::changed(PropertyId::States, Ok(Some(states)));
    let tell = ReaderUiaTell {
        cached: Cached::default(),
        ..fixtures::uia(changed, 7)
    };
    rig.followed_pumped(crate::tests::APP, watch, ReaderOutpostTell::Uia(tell))
}

#[expect(clippy::unused_async, reason = "a script is a list's handler")]
async fn says_diff(cx: &mut Cx, _on: &On, data: &dyn Any) -> Result<Verdict, Ended> {
    let change = data.downcast_ref::<StateChange>().expect("a state change");
    cx.say(format!(
        "gained {:?} lost {:?}",
        change.gained(),
        change.lost()
    ));
    Ok(Verdict::Pass)
}

#[test]
fn a_change_of_the_focus_is_diffed_against_what_was_said_of_it_before_the_default_runs() {
    let mut rig = Rig::listening_with(&[APP]);
    crate::tests::inputs::first(&mut rig);
    let watch = rig.last(crate::tests::APP);
    let says: EntryScript = |cx, on, data| Box::pin(says_diff(cx, on, data));
    probe::script([says; 3]);
    let none = StateSet::new();
    let checked = StateSet::from_iter([State::Checked]);
    // The commit said the focus with no states. Each probe runs after the
    // default, which said the states, yet sees the diff made before it.
    let said = [
        "say Checked".to_owned(),
        format!("say gained {checked:?} lost {none:?}"),
        format!("say gained {none:?} lost {none:?}"),
        format!("say gained {none:?} lost {checked:?}"),
    ];
    let mut did = states_now(&mut rig, watch, &[State::Checked]);
    did.push(states_now(&mut rig, watch, &[State::Checked]));
    did.push(states_now(&mut rig, watch, &[]));
    assert_eq!(did, said);
}

/// The application tells, on the focus's watch `watch`, that `property`
/// became `value`, of a control that the tell says has a Value pattern or
/// not, by `has_value`.
#[track_caller]
fn told_now(
    rig: &mut Rig,
    watch: RequestNumber,
    has_value: Option<bool>,
    (property, value): (PropertyId, PropertyValue),
) -> Did {
    let cached = PropertyReads(vec![PropertyRead {
        id: PropertyId::HasValuePattern,
        value: Ok(has_value.map(PropertyValue::Flag)),
    }]);
    let tell = ReaderUiaTell {
        cached: Cached::new(cached).expect("of its kind"),
        ..fixtures::uia(fixtures::changed(property, Ok(Some(value))), 7)
    };
    rig.followed_pumped(crate::tests::APP, watch, ReaderOutpostTell::Uia(tell))
}

/// The application tells, on the focus's watch `watch`, that `property`
/// became `value`, of a control with no Value pattern.
#[track_caller]
pub(in crate::tests) fn property_now(
    rig: &mut Rig,
    watch: RequestNumber,
    property: PropertyId,
    value: PropertyValue,
) -> Did {
    told_now(rig, watch, Some(false), (property, value))
}

#[expect(clippy::unused_async, reason = "a script is a list's handler")]
async fn says_value(cx: &mut Cx, _on: &On, data: &dyn Any) -> Result<Verdict, Ended> {
    let change = data.downcast_ref::<ValueChange>().expect("a value change");
    cx.say(format!("value {:?}", change.now()));
    Ok(Verdict::Pass)
}

#[test]
fn a_range_value_told_is_the_value_now_rounded_half_to_even() {
    let mut rig = Rig::listening_with(&[APP]);
    crate::tests::inputs::first(&mut rig);
    let watch = rig.last(crate::tests::APP);
    let says: EntryScript = |cx, on, data| Box::pin(says_value(cx, on, data));
    probe::script([says; 3]);
    // NVDA's UIA `_get_value` writes `f"{round(x)}"`: Python rounds half to
    // even, and writes a negative zero as "0".
    // The default says each new value first.
    for (range, value) in [(42.6, "43"), (2.5, "2"), (-0.4, "0")] {
        let told = property_now(
            &mut rig,
            watch,
            PropertyId::RangeValue,
            PropertyValue::Number(Number::finite(range).expect("finite")),
        );
        let said = [format!("say {value}"), format!("say value Some({value:?})")];
        assert_eq!(told, said);
    }
}

/// NVDA's UIA `_get_value` gives the Value pattern's value whenever the
/// control has one, and a range value only when it does not
/// (`NVDAObjects/UIA/__init__.py` 2370 to 2375); its `valueChange` for either
/// property reads that value (`UIAHandler/__init__.py` 227 to 239). So a
/// slider whose Value says "medium" stays "medium" when its range moves, and
/// so does a control not told to lack the pattern.
#[test]
fn a_range_value_told_of_a_control_with_a_value_keeps_its_value() {
    let mut rig = Rig::listening_with(&[APP]);
    crate::tests::inputs::first(&mut rig);
    let watch = rig.last(crate::tests::APP);
    let says: EntryScript = |cx, on, data| Box::pin(says_value(cx, on, data));
    probe::script([says; 3]);
    let medium = PropertyValue::Text("medium".to_owned());
    let mut did = told_now(&mut rig, watch, Some(true), (PropertyId::Value, medium));
    let range = || {
        (
            PropertyId::RangeValue,
            PropertyValue::Number(Number::finite(51.0).expect("finite")),
        )
    };
    did.push(told_now(&mut rig, watch, Some(true), range()));
    did.push(told_now(&mut rig, watch, None, range()));
    // The default says the value once, as it changed only then.
    let probed = r#"say value Some("medium")"#;
    assert_eq!(did, ["say medium", probed, probed, probed]);
}

/// A change whose new value could not be read is given up, as NVDA's is, whose
/// `_get_UIAValue` catches no failure (`NVDAObjects/UIA/__init__.py` 2358): the
/// value said last is held, so the same one told next is not said again. One
/// told as none is held as none.
#[test]
fn a_value_told_as_failed_leaves_the_value_said_last() {
    let mut rig = Rig::listening_with(&[APP]);
    crate::tests::inputs::first(&mut rig);
    let watch = rig.last(crate::tests::APP);
    let says: EntryScript = |cx, on, data| Box::pin(says_value(cx, on, data));
    probe::script([says; 4]);
    let mut told = |value| {
        let tell = fixtures::followed(fixtures::changed(PropertyId::Value, value), 7);
        rig.followed_pumped(crate::tests::APP, watch, tell)
    };
    let on = || Ok(Some(PropertyValue::Text("50".to_owned())));
    assert_eq!(told(on()), ["say 50", r#"say value Some("50")"#]);
    told(Err(AppFailure::TimedOut)).nothing();
    assert_eq!(told(on()), [r#"say value Some("50")"#]);
    assert_eq!(told(Ok(None)), ["say value None"]);
    assert_eq!(told(on()), ["say 50", r#"say value Some("50")"#]);
    assert_eq!(rig.decided(), [""; 0]);
}

/// A range value that is not a finite number comes as failed, and leaves the
/// value as it was: nothing is said, as in NVDA, whose `round` raises before
/// it says anything (`NVDAObjects/UIA/__init__.py` 2370 to 2375), and no
/// decision is logged.
#[test]
fn a_range_value_told_as_failed_says_nothing() {
    let mut rig = Rig::listening_with(&[APP]);
    crate::tests::inputs::first(&mut rig);
    let watch = rig.last(crate::tests::APP);
    let range = |value| PropertyValue::Number(Number::finite(value).expect("finite"));
    let told = property_now(&mut rig, watch, PropertyId::RangeValue, range(42.0));
    assert_eq!(told, ["say 42"]);
    let cached = PropertyReads(vec![PropertyRead {
        id: PropertyId::HasValuePattern,
        value: Ok(Some(PropertyValue::Flag(false))),
    }]);
    let failed = fixtures::changed(PropertyId::RangeValue, Err(AppFailure::Unreadable));
    let tell = ReaderUiaTell {
        cached: Cached::new(cached).expect("of its kind"),
        ..fixtures::uia(failed, 7)
    };
    let tell = ReaderOutpostTell::Uia(tell);
    rig.followed_pumped(crate::tests::APP, watch, tell)
        .nothing();
    let told = property_now(&mut rig, watch, PropertyId::RangeValue, range(42.0));
    told.nothing();
    assert_eq!(rig.decided(), [""; 0]);
}

/// A hung window and a terminal's change an outpost tells on the focus's
/// watch are items of that watch, and a hung window the listener tells is
/// an event of no element; each runs its list and says nothing, as neither
/// kind becomes anything yet (the terminal's intake is a `TODO(port)`).
#[test]
fn hung_windows_and_terminal_changes_run_their_lists_saying_nothing() {
    use crate::machinery::event::Said;
    use verbatim_protocol::peer::{HungTell, ListenerTell, ProcessKey, ReaderTerminalTell, Time};
    let mut rig = Rig::listening_with(&[APP]);
    crate::tests::inputs::first(&mut rig);
    let watch = rig.last(crate::tests::APP);
    let hung = || HungTell {
        trace: fixtures::TRACE,
        window: fixtures::window_of_class(1, "Window"),
        process: ProcessKey::Run(fixtures::RUN),
        at: Time(0),
    };
    let terminal = ReaderTerminalTell {
        trace: fixtures::TRACE,
        node: fixtures::sent(9, 1),
        cached: Cached::default(),
        window: Ok(None),
        process: ProcessKey::Run(fixtures::RUN),
        at: Time(0),
    };
    let mut did = rig.followed_pumped(crate::tests::APP, watch, ReaderOutpostTell::Hung(hung()));
    did.push(rig.followed_pumped(
        crate::tests::APP,
        watch,
        ReaderOutpostTell::Terminal(terminal),
    ));
    did.push(rig.heard_pumped(ListenerTell::Hung(hung())));
    did.nothing();
    assert_eq!(rig.decided(), [""; 0]);
    let probe = &rig.reducer.core().features.probe;
    let watched: Vec<&Said> = probe
        .watched()
        .iter()
        .map(crate::probe::Watched::said)
        .collect();
    assert!(
        matches!(watched[..], [Said::Hung, Said::Terminal]),
        "{watched:?}"
    );
    assert_eq!(
        probe.told(),
        [crate::probe::Happened::new(EventKind::HungWindow, None)]
    );
}

/// Each kind that carries nothing, run as an executed event on the told
/// event's control, runs its own list under NVDA's name for it, with no
/// read.
#[test]
fn each_kind_that_carries_nothing_runs_its_own_list_by_its_name() {
    use crate::{
        Alert, Caret, ElementSelected, Selection, SelectionAdd, SelectionRemove, SelectionWithin,
        TextChange, WindowOpened,
    };
    async fn runs_each(cx: &mut Cx, on: &On, _: &dyn Any) -> Result<Verdict, Ended> {
        cx.run_event::<Alert>(on).await?;
        cx.run_event::<Selection>(on).await?;
        cx.run_event::<SelectionAdd>(on).await?;
        cx.run_event::<SelectionRemove>(on).await?;
        cx.run_event::<SelectionWithin>(on).await?;
        cx.run_event::<Caret>(on).await?;
        cx.run_event::<TextChange>(on).await?;
        cx.run_event::<ElementSelected>(on).await?;
        cx.run_event::<WindowOpened>(on).await?;
        Ok(Verdict::Pass)
    }
    let mut rig = rig(&[|cx, on, data| Box::pin(runs_each(cx, on, data))]);
    rig.tell_pumped(EventKind::UiaWindowOpened, 1).nothing();
    let [rules, hooks, _] = top(1);
    let mut expected = vec![rules, hooks];
    let kinds = [
        "alert",
        "selection",
        "selectionAdd",
        "selectionRemove",
        "selectionWithIn",
        "caret",
        "textChange",
        "UIA_elementSelected",
        "UIA_window_windowOpen",
    ];
    for (event, kind) in (2..).zip(kinds) {
        expected.push(runs(event, 1, kind, Start::Top));
        // The caret's list has no hooks (`features/events.rs`).
        expected.push(passed(event, "rules"));
        if kind != "caret" {
            expected.push(passed(event, "hooks"));
        }
        // Each handled as a change of states, which reads nothing of a control
        // that is neither the focus nor an ancestor.
        let selection = match kind {
            "selection" => Some("default::selection"),
            "selectionAdd" => Some("default::selection_add"),
            "selectionRemove" => Some("default::selection_remove"),
            "selectionWithIn" => Some("default::selection_within"),
            _ => None,
        };
        expected.extend(selection.map(|name| passed(event, name)));
        expected.push(probe_passed(event));
    }
    expected.push(probe_passed(1));
    assert_eq!(ran(&mut rig), expected);
}

/// A UI Automation notification told of an element runs the notification's
/// list with its text, kind, processing and activity as told.
#[test]
fn a_told_notification_carries_what_it_said() {
    use crate::Notification;
    use verbatim_model::{NotificationKind, NotificationProcessing};
    use verbatim_protocol::peer::{ListenerTell, UiaEvent};
    #[expect(clippy::unused_async, reason = "a script is a list's handler")]
    async fn says_it(cx: &mut Cx, _on: &On, data: &dyn Any) -> Result<Verdict, Ended> {
        let told = data.downcast_ref::<Notification>().expect("a notification");
        cx.say(format!(
            "{} {:?} {:?} {}",
            told.text(),
            told.kind(),
            told.processing(),
            told.activity()
        ));
        Ok(Verdict::Pass)
    }
    let mut rig = rig(&[|cx, on, data| Box::pin(says_it(cx, on, data))]);
    let event = UiaEvent::Notification {
        text: "Saved".to_owned(),
        kind: NotificationKind::ActionCompleted,
        processing: NotificationProcessing::ImportantMostRecent,
        activity: "save".to_owned(),
    };
    let tell = ListenerTell::Uia {
        tell: fixtures::uia(event, 1),
        checked: fixtures::checked(),
    };
    assert_eq!(
        rig.heard_pumped(tell),
        ["say Saved ActionCompleted ImportantMostRecent save"]
    );
    assert_eq!(ran(&mut rig), top(1));
}

/// A name and a description told of the focus are its new values, each
/// said by the default first, and heard as new once and as said after.
#[test]
fn a_name_and_a_description_told_of_the_focus_are_new_then_heard() {
    use crate::{DescriptionChange, NameChange};
    #[expect(clippy::unused_async, reason = "a script is a list's handler")]
    async fn says_name(cx: &mut Cx, _on: &On, data: &dyn Any) -> Result<Verdict, Ended> {
        let change = data.downcast_ref::<NameChange>().expect("a name change");
        let now = change
            .now()
            .and_then(crate::features::announcement::Name::text);
        cx.say(format!("name {now:?} {:?}", change.heard()));
        Ok(Verdict::Pass)
    }
    #[expect(clippy::unused_async, reason = "a script is a list's handler")]
    async fn says_description(cx: &mut Cx, _on: &On, data: &dyn Any) -> Result<Verdict, Ended> {
        let change = data
            .downcast_ref::<DescriptionChange>()
            .expect("a description change");
        cx.say(format!(
            "description {:?} {:?}",
            change.now(),
            change.heard()
        ));
        Ok(Verdict::Pass)
    }
    let mut rig = Rig::listening_with(&[APP]);
    crate::tests::inputs::first(&mut rig);
    let watch = rig.last(crate::tests::APP);
    let name: EntryScript = |cx, on, data| Box::pin(says_name(cx, on, data));
    let description: EntryScript = |cx, on, data| Box::pin(says_description(cx, on, data));
    probe::script([name, name, description, description]);
    let text = |text: &str| PropertyValue::Text(text.to_owned());
    let mut did = property_now(&mut rig, watch, PropertyId::Name, text("renamed"));
    did.push(property_now(
        &mut rig,
        watch,
        PropertyId::Name,
        text("renamed"),
    ));
    did.push(property_now(
        &mut rig,
        watch,
        PropertyId::Description,
        text("tip"),
    ));
    did.push(property_now(
        &mut rig,
        watch,
        PropertyId::Description,
        text("tip"),
    ));
    assert_eq!(
        did,
        [
            "say renamed",
            r#"say name Some("renamed") New"#,
            r#"say name Some("renamed") Already"#,
            "say tip",
            r#"say description Some("tip") New"#,
            r#"say description Some("tip") Already"#,
        ]
    );
}

/// Each kind with values, run as an executed event on a control outside
/// the focus ancestry, reads the control once and presents what it read, never
/// said before; the default says nothing of a control that is not the
/// focus.
#[test]
fn each_kind_with_values_reads_the_control_it_runs_on() {
    use crate::{DescriptionChange, Entered, NameChange};
    async fn runs_each(cx: &mut Cx, on: &On, _: &dyn Any) -> Result<Verdict, Ended> {
        cx.run_event::<NameChange>(on).await?;
        cx.run_event::<ValueChange>(on).await?;
        cx.run_event::<DescriptionChange>(on).await?;
        cx.run_event::<StateChange>(on).await?;
        cx.run_event::<Entered>(on).await?;
        Ok(Verdict::Pass)
    }
    #[expect(clippy::unused_async, reason = "a script is a list's handler")]
    async fn says_name(cx: &mut Cx, _on: &On, data: &dyn Any) -> Result<Verdict, Ended> {
        let change = data.downcast_ref::<NameChange>().expect("a name change");
        let now = change
            .now()
            .and_then(crate::features::announcement::Name::text);
        cx.say(format!("name {now:?} {:?}", change.heard()));
        Ok(Verdict::Pass)
    }
    #[expect(clippy::unused_async, reason = "a script is a list's handler")]
    async fn says_value(cx: &mut Cx, _on: &On, data: &dyn Any) -> Result<Verdict, Ended> {
        let change = data.downcast_ref::<ValueChange>().expect("a value change");
        let states = change.states();
        cx.say(format!(
            "value {:?} {:?} {states:?}",
            change.now(),
            change.heard()
        ));
        Ok(Verdict::Pass)
    }
    #[expect(clippy::unused_async, reason = "a script is a list's handler")]
    async fn says_description(cx: &mut Cx, _on: &On, data: &dyn Any) -> Result<Verdict, Ended> {
        let change = data
            .downcast_ref::<crate::DescriptionChange>()
            .expect("a description change");
        cx.say(format!(
            "description {:?} {:?}",
            change.now(),
            change.heard()
        ));
        Ok(Verdict::Pass)
    }
    #[expect(clippy::unused_async, reason = "a script is a list's handler")]
    async fn says_states(cx: &mut Cx, _on: &On, data: &dyn Any) -> Result<Verdict, Ended> {
        let change = data.downcast_ref::<StateChange>().expect("a state change");
        let presented = change.presented().states();
        cx.say(format!("states {:?} {presented:?}", change.now()));
        Ok(Verdict::Pass)
    }
    #[expect(clippy::unused_async, reason = "a script is a list's handler")]
    async fn says_entered(cx: &mut Cx, _on: &On, data: &dyn Any) -> Result<Verdict, Ended> {
        let entered = data.downcast_ref::<crate::Entered>().expect("an entered");
        let name = entered
            .presented()
            .name()
            .and_then(crate::features::announcement::Name::text);
        cx.say(format!("entered {name:?}"));
        Ok(Verdict::Pass)
    }
    let mut rig = rig(&[
        |cx, on, data| Box::pin(runs_each(cx, on, data)),
        |cx, on, data| Box::pin(says_name(cx, on, data)),
        |cx, on, data| Box::pin(says_value(cx, on, data)),
        |cx, on, data| Box::pin(says_description(cx, on, data)),
        |cx, on, data| Box::pin(says_states(cx, on, data)),
        |cx, on, data| Box::pin(says_entered(cx, on, data)),
    ]);
    let read = "ask Listener Read PathFrom";
    assert_eq!(rig.tell_pumped(EventKind::UiaWindowOpened, 1), [read]);
    let none = StateSet::new();
    let said = [
        r#"say name Some("c1") New"#.to_owned(),
        format!("say value None New {none:?}"),
        "say description None New".to_owned(),
        format!("say states {none:?} {none:?}"),
        r#"say entered Some("c1")"#.to_owned(),
    ];
    let last = said.len() - 1;
    for (turn, says) in said.iter().enumerate() {
        let did = hears_element(&mut rig, 1, 1);
        if turn < last {
            assert_eq!(did, [says.as_str(), read], "turn {turn}");
        } else {
            assert_eq!(did, [says.as_str()], "turn {turn}");
        }
    }
    assert!(rig.idle());
}

/// A hook that presents its control's name as "renamed", its value as
/// "50" and its description as "tip".
const fn renames<E: crate::Carried>() -> Entry<E> {
    Entry::hooks_from(|_, _, _| {
        let rewrite = Rewrite::new(
            Change::To(Some("renamed".to_owned())),
            Change::To(Some("50".to_owned())),
            Change::Keep,
            Change::To(Some("tip".to_owned())),
        );
        vec![(
            HookId::new(4),
            Hooked::Answered(HookAnswer::Rewrite(rewrite)),
        )]
    })
}

const RENAMED: &[Entry<crate::NameChange>] =
    &[renames(), crate::machinery::events::entry!(probe::scripted)];
const REVALUED: &[Entry<ValueChange>] =
    &[renames(), crate::machinery::events::entry!(probe::scripted)];
const REDESCRIBED: &[Entry<crate::DescriptionChange>] =
    &[renames(), crate::machinery::events::entry!(probe::scripted)];
const REENTERED: &[Entry<crate::Entered>] =
    &[renames(), crate::machinery::events::entry!(probe::scripted)];

/// A hook's rewrite of a name, a value or a description makes that
/// change's diff again: each is presented as rewritten and, never said of
/// a control outside the focus ancestry, heard as new; an entered control is
/// presented as rewritten.
#[test]
fn a_rewrite_of_a_name_value_or_description_makes_its_diff_again() {
    use crate::{DescriptionChange, Entered, NameChange};
    async fn runs_each(cx: &mut Cx, on: &On, _: &dyn Any) -> Result<Verdict, Ended> {
        assert_eq!(runs_list(cx, on, RENAMED).await?, Verdict::Pass);
        assert_eq!(runs_list(cx, on, REVALUED).await?, Verdict::Pass);
        assert_eq!(runs_list(cx, on, REDESCRIBED).await?, Verdict::Pass);
        runs_list(cx, on, REENTERED).await
    }
    #[expect(clippy::unused_async, reason = "a script is a list's handler")]
    async fn says_name(cx: &mut Cx, _on: &On, data: &dyn Any) -> Result<Verdict, Ended> {
        let change = data.downcast_ref::<NameChange>().expect("a name change");
        let now = change
            .now()
            .and_then(crate::features::announcement::Name::text);
        cx.say(format!("name {now:?} {:?}", change.heard()));
        Ok(Verdict::Pass)
    }
    #[expect(clippy::unused_async, reason = "a script is a list's handler")]
    async fn says_value(cx: &mut Cx, _on: &On, data: &dyn Any) -> Result<Verdict, Ended> {
        let change = data.downcast_ref::<ValueChange>().expect("a value change");
        cx.say(format!("value {:?} {:?}", change.now(), change.heard()));
        Ok(Verdict::Pass)
    }
    #[expect(clippy::unused_async, reason = "a script is a list's handler")]
    async fn says_description(cx: &mut Cx, _on: &On, data: &dyn Any) -> Result<Verdict, Ended> {
        let change = data
            .downcast_ref::<DescriptionChange>()
            .expect("a description change");
        cx.say(format!(
            "description {:?} {:?}",
            change.now(),
            change.heard()
        ));
        Ok(Verdict::Pass)
    }
    #[expect(clippy::unused_async, reason = "a script is a list's handler")]
    async fn says_entered(cx: &mut Cx, _on: &On, data: &dyn Any) -> Result<Verdict, Ended> {
        let entered = data.downcast_ref::<Entered>().expect("an entered");
        let presented = entered.presented();
        let name = presented
            .name()
            .and_then(crate::features::announcement::Name::text);
        cx.say(format!("entered {name:?} {:?}", presented.value()));
        Ok(Verdict::Pass)
    }
    let mut rig = rig(&[
        |cx, on, data| Box::pin(runs_each(cx, on, data)),
        |cx, on, data| Box::pin(says_name(cx, on, data)),
        |cx, on, data| Box::pin(says_value(cx, on, data)),
        |cx, on, data| Box::pin(says_description(cx, on, data)),
        |cx, on, data| Box::pin(says_entered(cx, on, data)),
    ]);
    let read = "ask Listener Read PathFrom";
    assert_eq!(rig.tell_pumped(EventKind::UiaWindowOpened, 1), [read]);
    let said = [
        r#"say name Some("renamed") New"#,
        r#"say value Some("50") New"#,
        r#"say description Some("tip") New"#,
        r#"say entered Some("renamed") Some("50")"#,
    ];
    let last = said.len() - 1;
    for (turn, says) in said.into_iter().enumerate() {
        let did = hears_element(&mut rig, 1, 1);
        if turn < last {
            assert_eq!(did, [says, read], "turn {turn}");
        } else {
            assert_eq!(did, [says], "turn {turn}");
        }
    }
    assert!(rig.idle());
}
