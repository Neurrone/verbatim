//! What each kind of event carries, and how a change is told from what was said.

use std::any::Any;

use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{State, StateSet};
use verbatim_protocol::peer::{
    Cached, EventKind, ReaderOutpostTell, Reading, RequestNumber, fixtures,
};

use super::lists::runs_list;
use super::{passed, ran, rig, top};
use crate::features::announcement::Name;
use crate::machinery::commands_and_events::events::{Entry, HookAnswer, Hooked};
use crate::machinery::commands_and_events::pump::PUMP_MAX_DELAY;
use crate::probe::{self, EntryScript};
use crate::tests::APP;
use crate::tests::drain;
use crate::tests::inputs::{change_read, hears_element};
use crate::tests::rig::{Did, Rig};
use crate::{
    Change, Cx, DescriptionChange, Ended, Entered, HookId, NameChange, On, Rewrite, StateChange,
    ValueChange, Verdict,
};

/// The application tells, on the focus's watch `watch`, a change of states,
/// which are read as `states`.
#[track_caller]
pub(in crate::tests) fn states_now(rig: &mut Rig, watch: RequestNumber, states: &[State]) -> Did {
    let states = PropertyValue::States(states.iter().copied().collect());
    property_now(rig, watch, PropertyId::States, states)
}

/// The application tells, on the focus's watch `watch`, a change of `property`,
/// which Core has not handled yet.
#[track_caller]
pub(super) fn changes(rig: &mut Rig, watch: RequestNumber, property: PropertyId) {
    let tell = fixtures::followed(fixtures::changed(property), 7);
    rig.followed(APP, watch, tell).nothing();
}

/// The application answers the change's one read of `property` with `value`.
#[track_caller]
pub(super) fn reads(rig: &mut Rig, property: PropertyId, value: Reading) -> Did {
    let read = change_read(rig, property, value);
    rig.answer(APP, read)
}

/// The application tells, on the focus's watch `watch`, a change of
/// `property`, which is read as `value`: what Core then did.
#[track_caller]
pub(in crate::tests) fn property_now(
    rig: &mut Rig,
    watch: RequestNumber,
    property: PropertyId,
    value: PropertyValue,
) -> Did {
    property_read(rig, watch, property, Ok(Some(value)))
}

/// As [`property_now`], whose read answers `value`, or fails.
#[track_caller]
pub(in crate::tests) fn property_read(
    rig: &mut Rig,
    watch: RequestNumber,
    property: PropertyId,
    value: Reading,
) -> Did {
    changes(rig, watch, property);
    assert_eq!(rig.pass(PUMP_MAX_DELAY), ["ask 40 Read"]);
    reads(rig, property, value)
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

#[expect(clippy::unused_async, reason = "a script is a list's handler")]
async fn says_name(cx: &mut Cx, _on: &On, data: &dyn Any) -> Result<Verdict, Ended> {
    let change = data.downcast_ref::<NameChange>().expect("a name change");
    let now = change.presented().name().and_then(Name::text);
    cx.say(format!("name {now:?} {:?}", change.heard()));
    Ok(Verdict::Pass)
}

#[expect(clippy::unused_async, reason = "a script is a list's handler")]
async fn says_value(cx: &mut Cx, _on: &On, data: &dyn Any) -> Result<Verdict, Ended> {
    let change = data.downcast_ref::<ValueChange>().expect("a value change");
    let now = change.presented();
    let (value, states) = (now.value(), now.states());
    cx.say(format!("value {value:?} {:?} {states:?}", change.heard()));
    Ok(Verdict::Pass)
}

#[expect(clippy::unused_async, reason = "a script is a list's handler")]
async fn says_description(cx: &mut Cx, _on: &On, data: &dyn Any) -> Result<Verdict, Ended> {
    let change = data.downcast_ref::<DescriptionChange>();
    let change = change.expect("a description change");
    let now = change.presented().description();
    cx.say(format!("description {now:?} {:?}", change.heard()));
    Ok(Verdict::Pass)
}

#[expect(clippy::unused_async, reason = "a script is a list's handler")]
async fn says_entered(cx: &mut Cx, _on: &On, data: &dyn Any) -> Result<Verdict, Ended> {
    let entered = data.downcast_ref::<Entered>().expect("an entered");
    let now = entered.presented();
    let name = now.name().and_then(Name::text);
    cx.say(format!("entered {name:?} {:?}", now.value()));
    Ok(Verdict::Pass)
}

/// Each says what the change it is handed holds, and whether that was said before.
const SAYS_NAME: EntryScript = |cx, on, data| Box::pin(says_name(cx, on, data));
const SAYS_VALUE: EntryScript = |cx, on, data| Box::pin(says_value(cx, on, data));
const SAYS_DESCRIPTION: EntryScript = |cx, on, data| Box::pin(says_description(cx, on, data));
const SAYS_ENTERED: EntryScript = |cx, on, data| Box::pin(says_entered(cx, on, data));
/// It says the states that the change gained and lost.
pub(super) const SAYS_DIFF: EntryScript = |cx, on, data| Box::pin(says_diff(cx, on, data));

#[test]
fn a_change_of_the_focus_is_diffed_against_what_was_said_of_it_before_the_default_runs() {
    let mut rig = Rig::listening_with(&[APP]);
    crate::tests::inputs::first(&mut rig);
    let watch = rig.last(crate::tests::APP);
    probe::script([SAYS_DIFF; 3]);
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

/// A hung window and a terminal's change an outpost tells on the focus's
/// watch and a hung window the listener tells say nothing: the terminal's is an item of
/// that watch, whose kind becomes nothing yet (its intake is a `TODO(port)`), and a hung
/// window, whoever tells it, is about no control.
#[test]
fn hung_windows_and_terminal_changes_run_their_lists_saying_nothing() {
    use verbatim_protocol::peer::{HungTell, ListenerTell, ProcessKey, ReaderTerminalTell};
    let mut rig = Rig::listening_with(&[APP]);
    crate::tests::inputs::first(&mut rig);
    let watch = rig.last(crate::tests::APP);
    let hung = || HungTell {
        window: fixtures::window_of_class(1, "Window"),
        process: ProcessKey::Run(fixtures::RUN),
        stamp: fixtures::STAMP,
    };
    let terminal = ReaderTerminalTell {
        node: fixtures::sent(9, 1),
        cached: Cached::default(),
        window: Ok(None),
        process: ProcessKey::Run(fixtures::RUN),
        stamp: fixtures::STAMP,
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
    let watched = probe.watched().iter().map(crate::probe::Watched::kind);
    assert_eq!(watched.collect::<Vec<_>>(), [EventKind::TerminalChanged]);
    let hang = || crate::probe::Happened::new(EventKind::HungWindow, None);
    assert_eq!(probe.told(), [hang(), hang()]);
}

/// A UI Automation notification told of an element runs the notification's
/// list with its text, kind, processing and activity as told, though its window is
/// in the background, as NVDA never tests this kind ([`EventKind::UiaNotification`]).
#[test]
fn a_told_notification_carries_what_it_said() {
    use crate::Notification;
    use verbatim_model::{NotificationKind, NotificationProcessing};
    use verbatim_protocol::peer::{DesktopEvent, ListenerTell};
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
    let event = DesktopEvent::Notification {
        text: "Saved".to_owned(),
        kind: NotificationKind::ActionCompleted,
        processing: NotificationProcessing::ImportantMostRecent,
        activity: "save".to_owned(),
    };
    let mut tell = fixtures::uia(event, 1);
    tell.window = drain::window(9, 9, drain::TOP);
    let tell = ListenerTell::Uia {
        tell,
        checked: fixtures::checked(),
    };
    assert_eq!(
        rig.heard_pumped(tell),
        ["say Saved ActionCompleted ImportantMostRecent save"]
    );
    let [hooks, probes] = top(1);
    assert_eq!(
        ran(&mut rig),
        [hooks, passed(1, "uia::notification"), probes]
    );
}

/// A name and a description that changed of the focus are its new values, each
/// said by the default first, and heard as new once and as said after.
#[test]
fn a_name_and_a_description_told_of_the_focus_are_new_then_heard() {
    let mut rig = Rig::listening_with(&[APP]);
    crate::tests::inputs::first(&mut rig);
    let watch = rig.last(crate::tests::APP);
    probe::script([SAYS_NAME, SAYS_NAME, SAYS_DESCRIPTION, SAYS_DESCRIPTION]);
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

/// A kind marked as not ported yet comes to its turn and runs none of the handlers that
/// its name has. No rig has a console host, which tells one of them.
#[test]
fn a_kind_marked_as_not_ported_runs_none_of_its_names_handlers() {
    use crate::machinery::commands_and_events::job_kinds::Facts;
    use verbatim_protocol::peer::tell::{EVENT_KINDS, Teller};
    let ran: EntryScript = |cx, _, _| {
        cx.say("ran");
        Box::pin(async { Ok(Verdict::Pass) })
    };
    let marked = EVENT_KINDS
        .iter()
        .copied()
        .filter(|kind| Facts::of(*kind).is_not_yet() && kind.entry().teller != Teller::ConsoleHost);
    for kind in marked {
        let mut rig = rig(&[ran]);
        let mut did = rig.tell_pumped(kind, 1);
        if did == [drain::reads(&[1])] {
            did = drain::accepts(&mut rig, &[1]);
        }
        assert_eq!(did.said(), [""; 0], "{kind:?}");
        assert_eq!(super::ran(&mut rig), [], "{kind:?}");
        let told = rig.reducer.core().features.probe.told().len();
        assert_eq!(told, 1, "{kind:?} came to its turn");
    }
}

/// Each kind with values, run as an executed event on a control outside
/// the focus ancestry, reads the control once and presents what it read, never
/// said before; the default says nothing of a control that is not the
/// focus.
#[test]
fn each_kind_with_values_reads_the_control_it_runs_on() {
    async fn runs_each(cx: &mut Cx, on: &On, _: &dyn Any) -> Result<Verdict, Ended> {
        cx.run_event::<NameChange>(on).await?;
        cx.run_event::<ValueChange>(on).await?;
        cx.run_event::<DescriptionChange>(on).await?;
        cx.run_event::<StateChange>(on).await?;
        cx.run_event::<Entered>(on).await?;
        Ok(Verdict::Pass)
    }
    let mut rig = rig(&[
        |cx, on, data| Box::pin(runs_each(cx, on, data)),
        SAYS_NAME,
        SAYS_VALUE,
        SAYS_DESCRIPTION,
        SAYS_DIFF,
        SAYS_ENTERED,
    ]);
    let read = "ask Listener Read PathFrom";
    assert_eq!(rig.tell_pumped(EventKind::UiaWindowOpened, 1), [read]);
    let none = StateSet::new();
    let said = [
        r#"say name Some("c1") New"#.to_owned(),
        format!("say value None New {none:?}"),
        "say description None New".to_owned(),
        format!("say gained {none:?} lost {none:?}"),
        r#"say entered Some("c1") None"#.to_owned(),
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

const RENAMED: &[Entry<NameChange>] = &[
    renames(),
    crate::machinery::commands_and_events::events::entry!(probe::scripted),
];
const REVALUED: &[Entry<ValueChange>] = &[
    renames(),
    crate::machinery::commands_and_events::events::entry!(probe::scripted),
];
const REDESCRIBED: &[Entry<DescriptionChange>] = &[
    renames(),
    crate::machinery::commands_and_events::events::entry!(probe::scripted),
];
const REENTERED: &[Entry<Entered>] = &[
    renames(),
    crate::machinery::commands_and_events::events::entry!(probe::scripted),
];

/// A hook's rewrite of a name, a value or a description makes that
/// change's diff again: each is presented as rewritten and, never said of
/// a control outside the focus ancestry, heard as new; an entered control is
/// presented as rewritten.
#[test]
fn a_rewrite_of_a_name_value_or_description_makes_its_diff_again() {
    async fn runs_each(cx: &mut Cx, on: &On, _: &dyn Any) -> Result<Verdict, Ended> {
        assert_eq!(runs_list(cx, on, RENAMED).await?, Verdict::Pass);
        assert_eq!(runs_list(cx, on, REVALUED).await?, Verdict::Pass);
        assert_eq!(runs_list(cx, on, REDESCRIBED).await?, Verdict::Pass);
        runs_list(cx, on, REENTERED).await
    }
    let mut rig = rig(&[
        |cx, on, data| Box::pin(runs_each(cx, on, data)),
        SAYS_NAME,
        SAYS_VALUE,
        SAYS_DESCRIPTION,
        SAYS_ENTERED,
    ]);
    let read = "ask Listener Read PathFrom";
    assert_eq!(rig.tell_pumped(EventKind::UiaWindowOpened, 1), [read]);
    let value = format!(r#"say value Some("50") New {:?}"#, StateSet::new());
    let said = [
        r#"say name Some("renamed") New"#,
        value.as_str(),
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
