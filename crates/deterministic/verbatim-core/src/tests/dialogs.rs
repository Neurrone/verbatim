//! The text of a dialog a focus enters, read once the focus is committed.
//! What of a dialog is text is `features::announcement::dialog`'s tests'; here
//! are the requests.

mod after_commit;
mod failed_roles;
mod ruled;

use verbatim_model::objects::{HeldIds, Probe, ProviderAnswer};
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{HANDLING_DEADLINE, Role, State, StateSet};
use verbatim_protocol::peer::batch::{Done, Missing, RangeText, Results, StepOutcome, StepRefusal};
use verbatim_protocol::peer::walk_answers::{
    PauseWhy, ReaderCrossingWalkEnd, ReaderTreeAnswer, ReaderTreeEnd, StopWhy, SubtreeAnswer,
    TreeNode,
};
use verbatim_protocol::peer::{
    AppFailure, EventKind, Failure, Outcome, PropertyReads, PropertySet, ReaderMsaaNodeRef,
    ReaderNodeRef, RequestNumber, fixtures,
};

use super::APP;
use super::behaviours::{commits_ancestry, control};
use super::inputs::{
    self, NodeRead, TIMED_OUT, answered, answers, control_of, finds, focuses, has, identified,
};
use super::rig::{Did, Rig};
use crate::Peer;
use crate::features::EnteredRead;
use crate::features::announcement::dialog::{BasicRead, ChildRead, NameRead};
use crate::machinery::commands_and_events::pump::PUMP_MAX_DELAY;
use crate::machinery::reducer::CHECK;

/// What the commit does before the text of a dialog that only the listener
/// read: its watch, then the text's first request, its window's element and the
/// walk; the old focus's watch ends with the step.
const COMMITS: [&str; 3] = [
    "ask 40 Follow",
    "ask 40 Read Subtree",
    "cancel 40 Withdrawn",
];

/// What follows the text.
const SAID: [&str; 1] = ["say c5 Button"];

fn text(text: &str) -> PropertyValue {
    PropertyValue::Text(text.to_owned())
}

/// A commit of the focus on button 5 entering dialog 4, inside the pane 1
/// that was focused: the text of the dialog is being asked for.
fn enters_a_dialog() -> Rig {
    enters_a_dialog_of(None)
}

/// The same, the dialog having the automation id `id`.
fn enters_a_dialog_of(id: Option<&str>) -> Rig {
    let pane = control(1, Role::Pane, "Pane", None);
    let (mut rig, _) = commits_ancestry(pane, Vec::new(), "c1");
    let button = has(PropertyId::Role, PropertyValue::Role(Role::Button));
    let mut dialog = vec![
        has(PropertyId::Name, text("Open")),
        has(PropertyId::Role, PropertyValue::Role(Role::Dialog)),
    ];
    dialog.extend(id.map(|id| has(PropertyId::AutomationId, text(id))));
    let dialog = answers::<EnteredRead>(dialog);
    assert_eq!(focuses(&mut rig, 5, 1), ["ask Listener Read Ancestors"]);
    let steps = [
        Done::Read(identified(5, 1, control_of(5, [button]))),
        inputs::walk(
            vec![identified(4, 1, dialog)],
            ReaderCrossingWalkEnd::Before(0),
        ),
    ];
    let did = rig.answer(Peer::Listener, done(steps));
    assert_eq!(did, ["ask 40 Read"]);
    assert_eq!(finds(&mut rig, 5, 1), COMMITS);
    rig
}

/// What the focus's record holds as the text of the dialog entered, which is
/// never written into what the application said of it.
#[track_caller]
fn description(rig: &mut Rig) -> Option<String> {
    let dialog = super::focus::held(rig).ancestry.swap_remove(1);
    let read = dialog.read;
    assert!(read.contains("description: Ok(None)"), "{read}");
    dialog.text
}

/// What the committed focus, a dialog, is presented as described by, from the
/// record.
fn kept_description(rig: &mut Rig) -> Option<String> {
    rig.read(|core| {
        let focus = core.focus().focus_handle().expect("a focus");
        let presented = crate::machinery::object::presented_at(core, &focus.at());
        presented.and_then(|it| it.description().map(str::to_owned))
    })
}

fn done(steps: impl IntoIterator<Item = Done>) -> Outcome<Results> {
    answered(steps.into_iter().map(StepOutcome::Done))
}

/// Element `root`, as the dialog's window's, and one part of its walk.
fn from_window(root: u64, part: ReaderTreeAnswer) -> Outcome<Results> {
    done([
        Done::Read(identified(root, 1, PropertyReads::default())),
        Done::Subtree(SubtreeAnswer::Tree(part)),
    ])
}

fn part(nodes: Vec<TreeNode>, end: ReaderTreeEnd) -> ReaderTreeAnswer {
    ReaderTreeAnswer {
        nodes,
        probes: Vec::new(),
        end,
    }
}

/// The walk paused, so, kept as 900.
fn paused(why: PauseWhy) -> ReaderTreeEnd {
    ReaderTreeEnd::Paused {
        why,
        walk: fixtures::sent(900, 1),
    }
}

/// Descendant `number` of `role` with `states`, under the one at `parent`.
fn child(number: u64, role: Role, states: &[State], parent: Option<u32>) -> TreeNode {
    let states = states.iter().copied().fold(StateSet::new(), StateSet::with);
    let values = answers::<ChildRead>([
        has(PropertyId::Role, PropertyValue::Role(role)),
        has(PropertyId::States, PropertyValue::States(states)),
    ]);
    TreeNode {
        node: identified(number, 1, values),
        parent,
    }
}

fn read_of<S: PropertySet>(given: Vec<(PropertyId, &str)>) -> NodeRead {
    let given = given.into_iter().map(|(id, value)| has(id, text(value)));
    identified(99, 1, answers::<S>(given))
}

/// The reads of the names `names`.
fn names(names: &[&str]) -> Outcome<Results> {
    let read = |name: &&str| Done::Read(read_of::<NameRead>(vec![(PropertyId::Name, *name)]));
    done(names.iter().map(read))
}

/// The reads of `count` texts with nothing but their names.
fn only_named(count: usize) -> Outcome<Results> {
    let steps = (0..count).flat_map(|_| {
        [
            StepOutcome::Done(Done::Read(read_of::<BasicRead>(Vec::new()))),
            StepOutcome::Refused(StepRefusal::NoText),
        ]
    });
    answered(steps)
}

/// A dialog only the listener read is walked from its window's element,
/// which is checked to be it, and the text is its description in the
/// ancestry, after NVDA's `Dialog._get_description`
/// (`NVDAObjects/behaviors.py` 184 to 189). A window's element that is not
/// the dialog gives it no text.
#[test]
fn an_entered_dialogs_text_is_its_description_in_the_ancestry() {
    let walked = || {
        let nodes = vec![
            child(6, Role::StaticText, &[], None),
            child(7, Role::Button, &[], None),
        ];
        part(nodes, ReaderTreeEnd::Done)
    };
    let mut rig = enters_a_dialog();
    assert_eq!(rig.answer(APP, from_window(4, walked())), ["ask 40 Read"]);
    assert_eq!(
        rig.answer(APP, names(&["Pick a file"])),
        ["ask 40 Read ReadRange"]
    );
    assert_eq!(rig.answer(APP, only_named(1)), SAID);
    assert_eq!(description(&mut rig).as_deref(), Some("Pick a file"));
    assert_eq!(rig.decided(), Vec::<String>::new());

    let mut rig = enters_a_dialog();
    assert_eq!(rig.answer(APP, from_window(8, walked())), SAID);
    assert_eq!(description(&mut rig), None);
    assert_eq!(rig.decided(), ["no dialog text NotTheWindows"]);
}

/// An object's own text, whole.
fn own_text(text: &str) -> StepOutcome {
    StepOutcome::Done(Done::ReadRange(RangeText {
        text: text.to_owned(),
        truncated: false,
        characters: u32::try_from(text.chars().count()).expect("a short text"),
        padded: None,
    }))
}

/// The dialog of an MSAA event is read by its ids and walked from the node
/// that read gave, not from its window's element.
#[test]
fn a_dialog_read_for_an_msaa_event_is_walked_from_its_node() {
    use crate::{Cx, Ended, On, Verdict};
    async fn runs(cx: &mut Cx, on: &On) -> Result<Verdict, Ended> {
        cx.run_event::<crate::DescriptionChange>(on).await?;
        Ok(Verdict::Pass)
    }
    let mut rig = Rig::listening_with(&[APP]);
    crate::probe::script([(|cx, on, _| Box::pin(runs(cx, on))) as crate::probe::EntryScript]);
    let ids = super::msaa::client(0);
    rig.heard(super::drain::win(EventKind::NameChange, ids))
        .nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), [super::drain::reads(&[9])]);
    assert_eq!(super::drain::accepts(&mut rig, &[9]), ["ask 40 Read"]);
    let role = has(PropertyId::Role, PropertyValue::Role(Role::Dialog));
    let dialog = fixtures::node_read(20, 9, control_of(20, [role]));
    let read = done([Done::Read(inputs::addressed(dialog, ids))]);
    assert_eq!(rig.answer(APP, read), ["ask 40 Subtree"]);
    let sent = rig.descended.clone().expect("a walk");
    assert!(sent.starts_with("Raw { start: Node(Msaa(Plain("), "{sent}");
}

/// A dialog whose node the outpost keeps is walked from it, an MSAA one
/// whose ids name no window too, as NVDA reads the text from the object
/// itself, and said with its text.
#[test]
fn a_dialog_the_outpost_read_is_walked_from_its_node() {
    let mut rig = Rig::listening_with(&[APP]);
    let ids = super::msaa::client(5);
    let asked = super::msaa::msaa_focus(&mut rig, ids, "Edit");
    assert_eq!(asked, ["ask 40 Read"]);
    super::msaa::drawn(&mut rig, 105, ids);
    let mut dialog = fixtures::node_read(
        106,
        9,
        control_of(
            106,
            [has(PropertyId::Role, PropertyValue::Role(Role::Dialog))],
        ),
    );
    dialog = inputs::addressed(dialog, ids);
    for value in &mut dialog.values.0 {
        if value.id == PropertyId::MsaaAddress {
            let ids = HeldIds {
                event: None,
                held_child: 0,
            };
            value.value = Ok(Some(PropertyValue::MsaaAddress(ids)));
        }
    }
    let steps = [
        inputs::committed_read(super::msaa::object(105, ids, true)),
        inputs::walk(vec![dialog], ReaderCrossingWalkEnd::Exhausted),
    ];
    let committed = [
        "work FocusWindow(Foreground)",
        "stop all speech",
        "ask 40 Subtree",
    ];
    assert_eq!(rig.answer(APP, done(steps)), committed);
    let sent = rig.descended.clone().expect("a walk");
    assert!(sent.starts_with("Raw { start: Node(Msaa(Plain("), "{sent}");
    assert!(sent.contains("106"), "{sent}");
    let values =
        answers::<ChildRead>([has(PropertyId::Role, PropertyValue::Role(Role::StaticText))]);
    let mut children = vec![TreeNode {
        node: inputs::addressed(fixtures::node_read(107, 9, values), super::msaa::client(6)),
        parent: None,
    }];
    // An edit control's, a rich edit control's and an `IAccessible2` one.
    children.extend([(108, 7), (109, 8), (110, 9)].map(|(number, id)| {
        let mut field = child(number, Role::EditableText, &[State::ReadOnly], None);
        field.node = inputs::addressed(field.node, super::msaa::client(id));
        if number == 110 {
            let sent = fixtures::sent(number, 1);
            field.node.node = ReaderNodeRef::Msaa(ReaderMsaaNodeRef::Ia2(sent));
        }
        field
    }));
    let walked = part(children, ReaderTreeEnd::Done);
    let walked = done([Done::Subtree(SubtreeAnswer::Tree(walked))]);
    assert_eq!(rig.answer(APP, walked), ["ask 40 Read Read Read Read"]);
    let own = names(&["Pick a file", "Folder", "About", "Page"]);
    // Each but the last could be the next one's label.
    assert_eq!(rig.answer(APP, own), ["ask 40 Read Read Read"]);
    let did = rig.answer(APP, names(&["Folder", "About", "Page"]));
    assert_eq!(
        did,
        ["ask 40 Read ReadRange Read ReadRange Read ReadRange Read"],
        "no step reads the text of an `IAccessible2` object"
    );
    let basic = |value| {
        let read = read_of::<BasicRead>(vec![(PropertyId::Value, value)]);
        StepOutcome::Done(Done::Read(read))
    };
    let no_text = || StepOutcome::Refused(StepRefusal::NoText);
    let texts = answered([
        basic(""),
        no_text(),
        basic("C:"),
        own_text("C:\\Windows"),
        basic("rich"),
        no_text(),
        basic("web"),
    ]);
    let said = [
        "say c106 Dialog Pick a file\nFolder\nC:\\Windows\nAbout\nrich\nPage\nweb",
        "say c105",
    ];
    assert_eq!(rig.answer(APP, texts), said);
}

/// The dialog as `number`, named so, with no description of its own.
fn dialog(number: u64) -> NodeRead {
    let role = has(PropertyId::Role, PropertyValue::Role(Role::Dialog));
    identified(number, 1, control_of(number, [role]))
}

/// The application answers the walk of the focused dialog, then the name of
/// its one text and the rest of it: what Core did then.
#[track_caller]
pub(super) fn one_text(rig: &mut Rig, name: &str) -> Did {
    let label = part(
        vec![child(6, Role::StaticText, &[], None)],
        ReaderTreeEnd::Done,
    );
    let walked = done([Done::Subtree(SubtreeAnswer::Tree(label))]);
    assert_eq!(rig.answer(APP, walked), ["ask 40 Read"]);
    assert_eq!(rig.answer(APP, names(&[name])), ["ask 40 Read ReadRange"]);
    rig.answer(APP, only_named(1))
}

/// The focus on the dialog, control 1, said with its one text, "Saving", and
/// its watch.
#[track_caller]
fn focused_dialog() -> (Rig, RequestNumber) {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
    let steps = [
        Done::Read(dialog(1)),
        inputs::walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted),
    ];
    assert_eq!(rig.answer(Peer::Listener, done(steps)), ["ask 40 Read"]);
    let committed = [
        "ask 40 Follow",
        "work FocusWindow(Foreground)",
        "stop all speech",
        "ask 40 Subtree",
    ];
    assert_eq!(finds(&mut rig, 1, 1), committed);
    let (_, watch) = rig.asked[rig.asked.len() - 2];
    assert_eq!(one_text(&mut rig, "Saving"), ["say c1 Dialog Saving"]);
    (rig, watch)
}

/// A read made for an event has a dialog's text as its description, as the
/// commit's read has, since NVDA's `Dialog._get_description` is the
/// property's one getter (`NVDAObjects/behaviors.py` 184 to 189): the text
/// said at the focus is heard, and another is said. Where its program does not
/// answer in time, the event is given up, and the text said stays.
#[test]
fn a_dialog_read_for_an_event_is_described_by_its_text() {
    let (mut rig, _) = focused_dialog();
    let asks_its_text = |rig: &mut Rig| {
        rig.does(|cx| {
            let focus = cx.focus().expect("a focus");
            cx.raise::<crate::DescriptionChange>(focus);
        })
        .nothing();
        assert_eq!(rig.pass(PUMP_MAX_DELAY), ["ask 40 Read"]);
        let read = inputs::with_only(dialog(1), &[PropertyId::Description]);
        let read = done([Done::Read(read)]);
        assert_eq!(rig.answer(APP, read), ["ask 40 Subtree"]);
    };
    asks_its_text(&mut rig);
    rig.answer(APP, Outcome::NotResponding).nothing();
    asks_its_text(&mut rig);
    one_text(&mut rig, "Saving").nothing();
    asks_its_text(&mut rig);
    assert_eq!(one_text(&mut rig, "Saved"), ["say Saved"]);
}

/// A dialog whose UI Automation description changes is said with it, and with
/// its text, read again, once the description is empty
/// (`NVDAObjects/behaviors.py` 184 to 194).
#[test]
fn a_dialog_whose_description_becomes_empty_is_described_by_its_text() {
    let (mut rig, watch) = focused_dialog();
    let described = |rig: &mut Rig, now: &str| {
        super::events::property_now(rig, watch, PropertyId::Description, text(now))
    };
    assert_eq!(kept_description(&mut rig).as_deref(), Some("Saving"));
    assert_eq!(described(&mut rig, "Own"), ["say Own"]);
    assert_eq!(kept_description(&mut rig).as_deref(), Some("Own"));
    assert_eq!(described(&mut rig, ""), ["ask 40 Subtree"]);
    assert_eq!(one_text(&mut rig, "Saved"), ["say Saved"]);
    assert_eq!(kept_description(&mut rig).as_deref(), Some("Saved"));
    // One that cannot be read is empty too.
    assert_eq!(described(&mut rig, "Own"), ["say Own"]);
    let failed = Err(AppFailure::TimedOut);
    let did = super::events::property_read(&mut rig, watch, PropertyId::Description, failed);
    assert_eq!(did, ["ask 40 Subtree"]);
    assert_eq!(one_text(&mut rig, "Saved"), ["say Saved"]);
    assert_eq!(kept_description(&mut rig).as_deref(), Some("Saved"));
    // Nor is the old text kept by one that has none any more.
    assert_eq!(described(&mut rig, ""), ["ask 40 Subtree"]);
    one_text(&mut rig, "").nothing();
    assert_eq!(kept_description(&mut rig), None);
}

/// A dialog with a description of its own is said with it, and its text is
/// never read (`NVDAObjects/behaviors.py` 184 to 189).
#[test]
fn a_dialog_with_a_description_of_its_own_is_said_with_it() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
    let given = [
        has(PropertyId::Role, PropertyValue::Role(Role::Dialog)),
        has(PropertyId::Description, text("Own")),
    ];
    let steps = [
        Done::Read(identified(1, 1, control_of(1, given))),
        inputs::walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted),
    ];
    assert_eq!(rig.answer(Peer::Listener, done(steps)), ["ask 40 Read"]);
    let committed = [
        "ask 40 Follow",
        "work FocusWindow(Foreground)",
        "stop all speech",
        "say c1 Dialog Own",
    ];
    assert_eq!(finds(&mut rig, 1, 1), committed);
    assert_eq!(super::focus::held(&mut rig).ancestry[0].text, None);
}

/// The dialog of an event outside the focus ancestry, which the listener
/// reads, is walked from its window's element, as one a commit enters is.
#[test]
fn a_dialog_outside_the_ancestry_read_for_an_event_is_walked_from_its_window() {
    use crate::{Cx, Ended, On, Verdict};
    async fn runs(cx: &mut Cx, on: &On) -> Result<Verdict, Ended> {
        cx.run_event::<crate::DescriptionChange>(on).await?;
        Ok(Verdict::Pass)
    }
    #[expect(clippy::unused_async, reason = "a script is a list's handler")]
    async fn says(cx: &mut Cx, data: &dyn std::any::Any) -> Result<Verdict, Ended> {
        let change = data.downcast_ref::<crate::DescriptionChange>();
        let change = change.expect("a description change");
        cx.say(format!("{:?}", change.presented().description()));
        Ok(Verdict::Pass)
    }
    let mut rig = Rig::listening_with(&[APP]);
    crate::probe::script([
        (|cx, on, _| Box::pin(runs(cx, on))) as crate::probe::EntryScript,
        |cx, _, data| Box::pin(says(cx, data)),
    ]);
    let read = rig.tell_pumped(EventKind::UiaWindowOpened, 1);
    assert_eq!(read, ["ask Listener Read PathFrom"]);
    let read = inputs::event_read(dialog(1));
    assert_eq!(rig.answer(Peer::Listener, read), ["ask 40 Read Subtree"]);
    let label = child(6, Role::StaticText, &[], None);
    let walked = from_window(1, part(vec![label], ReaderTreeEnd::Done));
    assert_eq!(rig.answer(APP, walked), ["ask 40 Read"]);
    let named = rig.answer(APP, names(&["Saved"]));
    assert_eq!(named, ["ask 40 Read ReadRange"]);
    assert_eq!(rig.answer(APP, only_named(1)), [r#"say Some("Saved")"#]);
}

/// The walk goes on from each pause that does not end the text: where its
/// budget ran out, and at a focused link of a pane, whose text is kept. The
/// parts are one tree, so a text of a later part lies in a container of an
/// earlier one.
#[test]
fn a_dialogs_walk_goes_on_through_each_pause() {
    let mut rig = enters_a_dialog();
    let first = vec![
        child(6, Role::Pane, &[], None),
        child(7, Role::StaticText, &[], Some(0)),
    ];
    let first = part(first, paused(PauseWhy::Budget));
    assert_eq!(rig.answer(APP, from_window(4, first)), ["ask 40 Resume"]);
    let resumed = |nodes, end| done([Done::Resume(SubtreeAnswer::Tree(part(nodes, end)))]);
    let second = vec![child(8, Role::Link, &[State::Focused], Some(0))];
    let second = resumed(second, paused(PauseWhy::Matched));
    assert_eq!(rig.answer(APP, second), ["ask 40 Resume"]);
    let third = vec![child(9, Role::StaticText, &[], None)];
    let third = resumed(third, ReaderTreeEnd::Done);
    assert_eq!(rig.answer(APP, third), ["ask 40 Read Read Read"]);
    let three = names(&["One", "Two", "Three"]);
    // A text before a link is compared with it.
    assert_eq!(rig.answer(APP, three), ["ask 40 Read"]);
    assert_eq!(
        rig.answer(APP, names(&["Two"])),
        ["ask 40 Read ReadRange Read ReadRange Read ReadRange"]
    );
    assert_eq!(rig.answer(APP, only_named(3)), SAID);
    assert_eq!(description(&mut rig).as_deref(), Some("One\nTwo\nThree"));
}

/// The focus in a property page of the dialog ends the whole text with none
/// as the walk gets to it, with no request more: the page is said itself
/// (`behaviors.py` 124 to 129).
#[test]
fn a_focus_in_a_property_page_of_a_dialog_gives_it_no_text() {
    let mut rig = enters_a_dialog();
    let nodes = vec![
        child(6, Role::StaticText, &[], None),
        child(7, Role::PropertyPage, &[], None),
        child(8, Role::CheckBox, &[State::Focused], Some(1)),
    ];
    let focused = part(nodes, paused(PauseWhy::Matched));
    assert_eq!(rig.answer(APP, from_window(4, focused)), SAID);
    assert_eq!(description(&mut rig), None);
    assert_eq!(rig.decided(), Vec::<String>::new());
}

/// A static text right in a suggestions list is a list item, as NVDA's
/// `SuggestionListItem` is (`NVDAObjects/UIA/__init__.py` 1425 to 1442, 2891), in a later
/// part of the walk too: it gives no text, and a container there is not descended into, nor
/// does the focus in one end the text, as it does in any other pane.
#[test]
fn a_suggestion_in_a_dialog_gives_no_text() {
    let walked = |id| {
        let mut rig = enters_a_dialog();
        let mut list = child(6, Role::Pane, &[], None);
        list.node = super::rules::telling(list.node, PropertyId::AutomationId, text(id));
        let nodes = vec![
            list,
            child(7, Role::StaticText, &[], Some(0)),
            child(8, Role::PropertyPage, &[], Some(0)),
            child(9, Role::PropertyPage, &[], Some(2)),
            child(10, Role::Button, &[State::Focused], Some(3)),
        ];
        let nodes = part(nodes, paused(PauseWhy::Matched));
        let did = rig.answer(APP, from_window(4, nodes)).all();
        (rig, did)
    };
    assert_eq!(walked("Results").1, SAID);
    let (mut rig, did) = walked("SuggestionsList");
    assert_eq!(did, ["ask 40 Resume"]);
    let later = vec![
        child(11, Role::StaticText, &[], Some(0)),
        child(12, Role::StaticText, &[], Some(2)),
        child(13, Role::StaticText, &[], None),
    ];
    let later = SubtreeAnswer::Tree(part(later, ReaderTreeEnd::Done));
    let did = rig.answer(APP, done([Done::Resume(later)]));
    assert_eq!(did, ["ask 40 Read"], "the last alone is a text");
}

/// So is a static text right in a dialog that is itself the suggestions list, and a group
/// there, which is so no container.
#[test]
fn a_suggestion_right_in_the_dialog_gives_no_text() {
    // The focus in it is one too, whose role is not said.
    for (id, does) in [
        ("SuggestionsList", ["say c5"]),
        ("Results", ["ask 40 Read Read"]),
    ] {
        let mut rig = enters_a_dialog_of(Some(id));
        let nodes = vec![
            child(6, Role::StaticText, &[], None),
            child(7, Role::Group, &[], None),
            child(8, Role::StaticText, &[], Some(1)),
        ];
        let nodes = part(nodes, ReaderTreeEnd::Done);
        assert_eq!(rig.answer(APP, from_window(4, nodes)), does, "{id}");
    }
}

/// A walk that ended at an element it had reached, or too deep, is logged,
/// and what it read before it is said.
#[test]
fn a_dialogs_walk_cut_short_keeps_its_text() {
    for why in [StopWhy::Repeated, StopWhy::TooDeep] {
        let mut rig = enters_a_dialog();
        let nodes = vec![child(6, Role::StaticText, &[], None)];
        let cut = part(nodes, ReaderTreeEnd::Stopped(why));
        assert_eq!(rig.answer(APP, from_window(4, cut)), ["ask 40 Read"]);
        let did = rig.answer(APP, names(&["Kept"]));
        assert_eq!(did, ["ask 40 Read ReadRange"]);
        assert_eq!(rig.answer(APP, only_named(1)), SAID);
        assert_eq!(description(&mut rig).as_deref(), Some("Kept"));
        assert_eq!(rig.decided(), [format!("dialog text cut {why:?}")]);
    }
}

/// A text longer than a step answers is said as far as it was read, and
/// logged.
#[test]
fn a_dialogs_text_cut_by_its_read_is_said_and_logged() {
    let mut rig = enters_a_dialog();
    let nodes = vec![child(6, Role::StaticText, &[], None)];
    let walked = from_window(4, part(nodes, ReaderTreeEnd::Done));
    assert_eq!(rig.answer(APP, walked), ["ask 40 Read"]);
    assert_eq!(
        rig.answer(APP, names(&["Licence"])),
        ["ask 40 Read ReadRange"]
    );
    let texts = done([
        Done::Read(read_of::<BasicRead>(Vec::new())),
        Done::ReadRange(RangeText {
            text: "its start".to_owned(),
            truncated: true,
            characters: 2_000_000,
            padded: None,
        }),
    ]);
    assert_eq!(rig.answer(APP, texts), SAID);
    assert_eq!(description(&mut rig).as_deref(), Some("its start"));
    assert_eq!(rig.decided(), ["dialog text too long"]);
}

/// Every request of a dialog's text shares the due of the focus's job, so a
/// dialog that takes longer, as one that gives new children without end, is
/// said without its text, and the focus is said.
#[test]
fn a_dialog_whose_text_takes_longer_than_the_focuss_due_is_said_without_it() {
    let mut rig = enters_a_dialog();
    let texts = |from: u64| {
        let nodes = vec![child(from, Role::StaticText, &[], None)];
        part(nodes, paused(PauseWhy::Budget))
    };
    let resumed = |from| done([Done::Resume(SubtreeAnswer::Tree(texts(from)))]);
    assert_eq!(rig.answer(APP, from_window(4, texts(6))), ["ask 40 Resume"]);
    let third = HANDLING_DEADLINE / 3;
    for number in [7, 8] {
        rig.pass(third).nothing();
        assert_eq!(rig.answer(APP, resumed(number)), ["ask 40 Resume"]);
    }
    assert_eq!(
        rig.pass(third + CHECK),
        ["say c5 Button", "cancel 40 Withdrawn"]
    );
    assert_eq!(description(&mut rig), None);
    assert_eq!(
        rig.decided(),
        ["no dialog text Unread(Unanswered(NotResponding))"]
    );
}

/// A text before a control that a label is said with is compared with it by
/// name, in one request for them all, and left out when it has its name
/// (`behaviors.py` 156 to 171); one with no name is not compared.
#[test]
fn a_label_of_the_next_control_is_left_out() {
    let mut rig = enters_a_dialog();
    let pair = |number: u64| {
        [
            child(number, Role::StaticText, &[], None),
            child(number + 1, Role::EditableText, &[], None),
        ]
    };
    let nodes = [10, 20, 30].into_iter().flat_map(pair).collect();
    let walked = from_window(4, part(nodes, ReaderTreeEnd::Done));
    assert_eq!(rig.answer(APP, walked), ["ask 40 Read Read Read"]);
    assert_eq!(
        rig.answer(APP, names(&["File name:", "", "Type:"])),
        ["ask 40 Read Read"]
    );
    assert_eq!(
        rig.answer(APP, names(&["File name:", "Other"])),
        ["ask 40 Read ReadRange Read ReadRange"]
    );
    assert_eq!(rig.answer(APP, only_named(2)), SAID);
    assert_eq!(description(&mut rig).as_deref(), Some("Type:"));
}

/// An object with a text of its own gives that, a link its name first;
/// with none, or a blank one, it gives its name, value and description
/// (`behaviors.py` 172 to 187).
#[test]
fn a_dialogs_texts_are_the_objects_own() {
    let mut rig = enters_a_dialog();
    let nodes = vec![
        child(6, Role::StaticText, &[], None),
        child(7, Role::Link, &[], None),
        child(8, Role::StaticText, &[], None),
        child(9, Role::EditableText, &[State::ReadOnly], None),
    ];
    let walked = from_window(4, part(nodes, ReaderTreeEnd::Done));
    assert_eq!(rig.answer(APP, walked), ["ask 40 Read Read Read Read"]);
    let four = names(&["Static", "Link", "Blank", "Edit"]);
    assert_eq!(rig.answer(APP, four), ["ask 40 Read Read"]);
    let did = rig.answer(APP, names(&["Link", "Edit"]));
    assert_eq!(did, [format!("ask 40 {}", ["Read ReadRange"; 4].join(" "))]);
    let basic = |value: &str| {
        let given = vec![
            (PropertyId::Value, value),
            (PropertyId::Description, "described"),
        ];
        StepOutcome::Done(Done::Read(read_of::<BasicRead>(given)))
    };
    let failed = StepOutcome::Failed(TIMED_OUT);
    let texts = [
        basic("v1"),
        own_text("its text"),
        basic("v2"),
        own_text("the link's"),
        basic("v3"),
        own_text(" "),
        basic("v4"),
        failed,
    ];
    assert_eq!(rig.answer(APP, answered(texts)), SAID);
    assert_eq!(
        description(&mut rig).as_deref(),
        Some("its text\nLink\nthe link's\nBlank v3 described\nEdit v4 described")
    );
}

/// A text whose element says that it has no text pattern is asked for no text
/// of its own; one that does not say so is.
#[test]
fn a_dialogs_text_without_a_text_pattern_is_asked_for_none() {
    let mut rig = enters_a_dialog();
    let texts = [(6, Some(false)), (7, Some(true)), (8, None)];
    let nodes = texts.map(|(number, has_text)| {
        let mut node = child(number, Role::StaticText, &[], None);
        for read in &mut node.node.values.0 {
            if let (PropertyId::HasTextPattern, Some(says)) = (read.id, has_text) {
                read.value = Ok(Some(PropertyValue::Flag(says)));
            }
        }
        node
    });
    let walked = from_window(4, part(nodes.into(), ReaderTreeEnd::Done));
    assert_eq!(rig.answer(APP, walked), ["ask 40 Read Read Read"]);
    let did = rig.answer(APP, names(&["Pick", "a", "file"]));
    assert_eq!(did, ["ask 40 Read Read ReadRange Read ReadRange"]);
    let basic = || StepOutcome::Done(Done::Read(read_of::<BasicRead>(Vec::new())));
    let own = [basic(), basic(), own_text("one"), basic(), own_text("two")];
    assert_eq!(rig.answer(APP, answered(own)), SAID);
    assert_eq!(description(&mut rig).as_deref(), Some("Pick\none\ntwo"));
}

/// A dialog of more texts than one request's steps is read by several.
#[test]
fn a_dialogs_texts_past_one_request_are_read_by_several() {
    let mut rig = enters_a_dialog();
    let nodes = (10..27).map(|number| child(number, Role::StaticText, &[], None));
    let walked = part(nodes.collect(), ReaderTreeEnd::Done);
    let asks = |steps: &str, count: usize| [format!("ask 40 {}", [steps].repeat(count).join(" "))];
    assert_eq!(rig.answer(APP, from_window(4, walked)), asks("Read", 16));
    assert_eq!(rig.answer(APP, names(&["n"; 16])), asks("Read", 1));
    assert_eq!(rig.answer(APP, names(&["last"])), asks("Read ReadRange", 8));
    assert_eq!(rig.answer(APP, only_named(8)), asks("Read ReadRange", 8));
    assert_eq!(rig.answer(APP, only_named(8)), asks("Read ReadRange", 1));
    assert_eq!(rig.answer(APP, only_named(1)), SAID);
    let said = format!("{}last", "n\n".repeat(16));
    assert_eq!(description(&mut rig), Some(said));
}

/// A dialog whose reads fail is said without its text, and why is logged:
/// its walk, a later part of it, or a whole request, also of a window that
/// does not answer.
#[test]
fn a_dialog_whose_reads_fail_is_said_without_its_text() {
    let mut rig = enters_a_dialog();
    let root = Done::Read(identified(4, 1, PropertyReads::default()));
    let failed = [StepOutcome::Done(root), StepOutcome::Failed(TIMED_OUT)];
    assert_eq!(rig.answer(APP, answered(failed)), SAID);
    assert_eq!(description(&mut rig), None);
    assert_eq!(
        rig.decided(),
        ["no dialog text Unread(Step(Failed(Call(TimedOut))))"]
    );

    let mut rig = enters_a_dialog();
    let first = vec![child(6, Role::StaticText, &[], None)];
    let first = part(first, paused(PauseWhy::Budget));
    assert_eq!(rig.answer(APP, from_window(4, first)), ["ask 40 Resume"]);
    let gone = answered([StepOutcome::NotThere(Missing::Id)]);
    assert_eq!(rig.answer(APP, gone), SAID);
    assert_eq!(description(&mut rig), None);
    assert_eq!(rig.decided(), ["no dialog text Unread(Step(NotThere))"]);

    let mut rig = enters_a_dialog();
    assert_eq!(rig.answer(APP, Outcome::NotThere), SAID);
    assert_eq!(
        rig.decided(),
        ["no dialog text Unread(Unanswered(NotThere))"]
    );

    let mut rig = enters_a_dialog();
    assert_eq!(rig.answer(APP, Outcome::NotResponding), SAID);
    assert_eq!(
        rig.decided(),
        ["no dialog text Unread(Unanswered(NotResponding))"]
    );
}

/// A text gone since the walk, or whose read failed, says nothing, as an
/// NVDA getter gives none; a read that a fault of Verbatim's own ended leaves the
/// dialog without its text, which would be cut anywhere.
#[test]
fn a_text_that_cannot_be_read_says_nothing_and_a_read_that_broke_ends_the_text() {
    let entered = || {
        let mut rig = enters_a_dialog();
        let nodes = [6, 7, 8].map(|number| child(number, Role::StaticText, &[], None));
        let walked = from_window(4, part(nodes.into(), ReaderTreeEnd::Done));
        assert_eq!(rig.answer(APP, walked), ["ask 40 Read Read Read"]);
        rig
    };
    let name = || Done::Read(read_of::<NameRead>(vec![(PropertyId::Name, "Read")]));
    let mut rig = entered();
    let some = answered([
        StepOutcome::NotThere(Missing::Object),
        StepOutcome::Done(name()),
        StepOutcome::Failed(TIMED_OUT),
    ]);
    let three = format!("ask 40 {}", ["Read ReadRange"; 3].join(" "));
    assert_eq!(rig.answer(APP, some), [three]);
    let gone = || StepOutcome::NotThere(Missing::Object);
    let basic = StepOutcome::Done(Done::Read(read_of::<BasicRead>(Vec::new())));
    let texts = [
        gone(),
        gone(),
        basic,
        StepOutcome::Refused(StepRefusal::NoText),
        gone(),
        gone(),
    ];
    assert_eq!(rig.answer(APP, answered(texts)), SAID);
    assert_eq!(description(&mut rig).as_deref(), Some("Read"));
    assert_eq!(rig.decided(), Vec::<String>::new());

    let mut rig = entered();
    let broken = answered([
        StepOutcome::Done(name()),
        StepOutcome::Failed(Failure::Defect),
        StepOutcome::Failed(Failure::Defect),
    ]);
    assert_eq!(rig.answer(APP, broken), SAID);
    assert_eq!(description(&mut rig), None);
    assert_eq!(
        rig.decided(),
        ["no dialog text Unread(Step(Failed(Defect)))"]
    );
}

/// The dialog's walk goes into child windows, and a probe it made as it
/// crossed into one is written as its answer arrives, so the next walk is
/// sent its verdict and that window is not probed again.
#[test]
fn a_dialog_walks_probe_is_written_as_its_answer_arrives() {
    let mut rig = enters_a_dialog();
    assert_eq!(rig.verdicts.as_deref(), Some("[]"));
    let probe: Probe = inputs::probe(9, ProviderAnswer::NoProvider, 0);
    let mut walked = part(Vec::new(), ReaderTreeEnd::Done);
    walked.probes = vec![probe];
    let did: Did = rig.answer(APP, from_window(4, walked));
    assert_eq!(did, SAID);
    assert_eq!(focuses(&mut rig, 6, 1), ["ask Listener Read Ancestors"]);
    assert_eq!(
        rig.verdicts.as_deref(),
        Some("[Verdict { window: WindowHandle(9), backend: Msaa }]")
    );
}
