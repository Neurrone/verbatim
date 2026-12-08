//! Dropping stale focus speech, no longer current: which control a focus
//! utterance is about, judged at each commit against the line it writes, as
//! NVDA's `FocusLossCancellableSpeechCommand` is (`eventHandler.py` 186 to
//! 309 and 388 to 400). One test per rule and per row of Core's states for a
//! sent utterance (`books/dev/src/reference/crates/verbatim-core-rewrite.md`,
//! "Speech"). The probe's entry, last in each list, says what each focus and
//! ancestor entered presents as its name.

use std::any::Any;
use std::cell::RefCell;

use verbatim_model::peer::Outcome;
use verbatim_model::peer::batch::{Ancestry, Done, NodeRead, Results, StepOutcome, WalkEnd};
use verbatim_model::property::{PropertyAnswer, PropertyId, PropertyValue, PropertyValues};
use verbatim_model::request::{HeldIds, MsaaIds};
use verbatim_model::{Role, UtteranceId, WindowHandle};

use super::Did;
use super::Rig;
use super::focus::{JOINED, control, finds, focuses, gains, identified};
use crate::probe::{self, EntryScript};
use crate::{Cx, Ended, Entered, FocusHandle, Gained, Input, On, Peer, SpeechProgress, Verdict};

/// What the probe's entry says of each focus and ancestor entered: the
/// focus's name about the focus, an ancestor's plain.
#[expect(clippy::unused_async, reason = "a script is a list's handler")]
async fn announces(cx: &mut Cx, on: &On, data: &dyn Any) -> Result<Verdict, Ended> {
    let name = if let Some(focus) = data.downcast_ref::<Gained>() {
        focus.presented().name()
    } else if let Some(ancestor) = data.downcast_ref::<Entered>() {
        ancestor.presented().name()
    } else {
        return Ok(Verdict::Pass);
    };
    let name = name.unwrap_or_default().to_owned();
    match on {
        On::Focus(focus) => {
            HANDLE.with_borrow_mut(|kept| *kept = Some(focus.clone()));
            cx.say_about(focus, name);
        }
        On::Ancestor(_) | On::Element(_) => cx.say(name),
    }
    Ok(Verdict::Pass)
}

thread_local! {
    /// The last focus the probe's entry was lent.
    static HANDLE: RefCell<Option<FocusHandle>> = const { RefCell::new(None) };
}

/// A rig with the listener and the application up, nothing focused, and the
/// probe's entries announcing what they are lent.
fn rig() -> Rig {
    let rig = super::focus::rig();
    let announce: EntryScript = |cx, on, data| Box::pin(announces(cx, on, data));
    probe::script([announce; 32]);
    rig
}

/// The speech root ends `utterance`.
#[track_caller]
fn ends(rig: &mut Rig, utterance: u64) -> Did {
    let utterance = UtteranceId(utterance);
    rig.step(Input::SpeechProgress(SpeechProgress::Ended { utterance }))
}

/// How many focus utterances Core keeps a subject of, and how many
/// utterances in all.
fn kept(rig: &Rig) -> (usize, usize) {
    let dump = rig.reducer.dump();
    (dump.subjects(), dump.utterances())
}

/// A focus on control 1 with ancestors 2 and 3: it cuts, then says the
/// ancestors plain, outermost first, as utterances 1 and 2, and the focus
/// about itself, as utterance 3.
fn first(rig: &mut Rig) {
    let did = gains(rig, 1, (&[2, 3], WalkEnd::Top), 1);
    let said = [
        "ask Listener Read Ancestors",
        "ask 40 Read",
        "ask 40 Follow",
        "stop all speech",
        "say c3",
        "say c2",
        "say c1",
    ];
    assert_eq!(did, said);
    assert_eq!(kept(rig), (1, 1));
}

/// A commit that meets the line: its read and watch, its drop of stale speech, the speech
/// `said`, and then the old watch's cancel, as its ticket's drop is taken.
fn joined(dropped: Option<&str>, said: &[&str]) -> Vec<String> {
    let [read, find, follow, cancel] = JOINED;
    let mut did: Vec<String> = [read, find, follow].map(str::to_owned).to_vec();
    did.extend(dropped.map(str::to_owned));
    did.extend(said.iter().map(|it| (*it).to_owned()));
    did.push(cancel.to_owned());
    did
}

#[test]
fn a_focus_that_leaves_the_line_drops_the_old_focus_speech_before_its_own() {
    let mut rig = rig();
    first(&mut rig);
    // Met at control 2: the line is 4, 5, 2, 3, without control 1.
    let did = gains(&mut rig, 4, (&[5], WalkEnd::Met(1)), 4);
    assert_eq!(did, joined(Some("drop stale 3"), &["say c5", "say c4"]));
    // Utterance 3 keeps its subject until its `Ended`; 6 is the new focus's.
    assert_eq!(kept(&rig), (2, 2));
    ends(&mut rig, 3).nothing();
    assert_eq!(kept(&rig), (1, 1));
}

/// NVDA keeps the speech of an ancestor of the focus
/// (`isAncestorOfCurrentFocus`), and of the focus itself (`isLastFocusObj`):
/// a focus inside the old one, and the same control committed again.
#[test]
fn a_focus_inside_the_old_focus_or_the_same_control_again_keeps_its_speech() {
    for (number, met) in [(4, 0), (1, 1)] {
        let mut rig = rig();
        first(&mut rig);
        let did = gains(&mut rig, number, (&[], WalkEnd::Met(met)), number);
        let said = format!("say c{number}");
        assert_eq!(did, joined(None, &[&said]), "{number}");
        assert_eq!(kept(&rig), (2, 2), "{number}");
    }
}

/// Stopping all speech has already ended every utterance dropping stale
/// speech would name.
#[test]
fn a_commit_that_stops_all_speech_drops_nothing_and_its_subjects_stay_until_they_end() {
    let mut rig = rig();
    first(&mut rig);
    let did = gains(&mut rig, 4, (&[], WalkEnd::Top), 4);
    let said = [
        "ask Listener Read Ancestors",
        "ask 40 Read",
        "ask 40 Follow",
        "stop all speech",
        "say c4",
        "cancel 40 Withdrawn",
    ];
    assert_eq!(did, said);
    assert_eq!(kept(&rig), (2, 2));
    ends(&mut rig, 3).nothing();
    assert_eq!(kept(&rig), (1, 1));
}

/// An utterance dropped as stale and judged again before its `Ended` is named again,
/// and the speech process ignores it; once ended it is named no more.
#[test]
fn an_utterance_dropped_as_stale_is_named_until_its_end_arrives() {
    let mut rig = rig();
    first(&mut rig);
    assert_eq!(
        gains(&mut rig, 4, (&[], WalkEnd::Met(1)), 4),
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "drop stale 3",
            "say c4",
            "cancel 40 Withdrawn"
        ]
    );
    // Utterance 3 is c1's, 4 is c4's; the walk from 6 meets control 2,
    // place 1 of the line 4, 2, 3.
    let did = gains(&mut rig, 6, (&[], WalkEnd::Met(1)), 6);
    assert_eq!(did, joined(Some("drop stale 3 4"), &["say c6"]));
    ends(&mut rig, 3).nothing();
    ends(&mut rig, 4).nothing();
    let did = gains(&mut rig, 7, (&[], WalkEnd::Met(1)), 7);
    assert_eq!(did, joined(Some("drop stale 5"), &["say c7"]));
    ends(&mut rig, 5).nothing();
    ends(&mut rig, 6).nothing();
    assert_eq!(kept(&rig), (0, 0));
}

/// Empty speech is not sent and has no subject; speech about a commit no
/// longer held is plain, as NVDA's object that never had the focus is
/// never cancelled.
#[test]
fn empty_speech_and_speech_about_an_older_commit_have_no_subject() {
    let mut rig = rig();
    first(&mut rig);
    let older = HANDLE
        .with_borrow(Clone::clone)
        .expect("the focus was lent");
    rig.does(move |cx| cx.say_about(&older, "")).nothing();
    assert_eq!(
        gains(&mut rig, 4, (&[], WalkEnd::Met(1)), 4),
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "drop stale 3",
            "say c4",
            "cancel 40 Withdrawn"
        ]
    );
    let older = HANDLE
        .with_borrow(Clone::clone)
        .expect("the focus was lent");
    assert_eq!(
        gains(&mut rig, 6, (&[], WalkEnd::Met(1)), 6),
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "drop stale 3 4",
            "say c6",
            "cancel 40 Withdrawn"
        ]
    );
    assert_eq!(kept(&rig), (3, 3));
    // `older` names c4's commit, which is no longer held.
    assert_eq!(
        rig.does(move |cx| cx.say_about(&older, "late")),
        ["say late"]
    );
    assert_eq!(kept(&rig), (3, 3));
}

/// The application's control `number` in window 1, which has no identity.
fn unidentified(number: u64) -> NodeRead {
    let mut read = control(number, 1);
    for answer in &mut read.values.0 {
        if answer.id == PropertyId::RuntimeId {
            answer.value = None;
        }
    }
    read
}

/// The listener answers the focus job's read: `read`, and `ancestors`,
/// nearest first, to `end`.
#[track_caller]
fn hears_read(rig: &mut Rig, read: NodeRead, ancestors: Vec<NodeRead>, end: WalkEnd) -> Did {
    let steps = vec![
        StepOutcome::Done(Done::Read(read)),
        StepOutcome::Done(Done::Ancestors(Ancestry {
            ancestors,
            end,
            probes: Vec::new(),
        })),
    ];
    rig.answer(Peer::Listener, Outcome::Result(Results { steps }))
}

/// A control with no identity is never current: nothing can show the new
/// line holds it, so even its own commit again drops it as stale (a difference
/// from NVDA, pending).
#[test]
fn speech_about_a_focus_with_no_identity_is_dropped_at_the_next_commit() {
    let mut rig = rig();
    first(&mut rig);
    // Control 8, with no identity, inside control 1.
    let mut did = focuses(&mut rig, 8, 1);
    did.push(hears_read(
        &mut rig,
        unidentified(8),
        Vec::new(),
        WalkEnd::Met(0),
    ));
    did.push(finds(&mut rig, 8, 1));
    // Its node is not found: its identity is not the one the application
    // reports.
    let unfound = [
        "ask Listener Read Ancestors",
        "ask 40 Read",
        "say c8",
        "cancel 40 Withdrawn",
    ];
    assert_eq!(did, unfound);
    assert_eq!(kept(&rig), (2, 2));
    // Control 1 again: c8's speech, utterance 4, is dropped as stale.
    // The unfound focus had no watch to cancel.
    let did = gains(&mut rig, 1, (&[], WalkEnd::Met(0)), 1);
    let [read, find, follow, _] = JOINED;
    assert_eq!(did, [read, find, follow, "drop stale 4", "say c1"]);
}

/// Control `number` in window 1 with a `role`: a UI Automation element, or
/// when `msaa` the MSAA object at object id `-number`.
fn menu_control(number: u64, role: Role, msaa: bool) -> NodeRead {
    let answer = |id, value| PropertyAnswer { id, value };
    let values = vec![
        answer(
            PropertyId::Name,
            Some(PropertyValue::Text(format!("c{number}"))),
        ),
        answer(PropertyId::Role, Some(PropertyValue::Role(role))),
        answer(PropertyId::Value, None),
        answer(PropertyId::States, None),
        answer(PropertyId::Description, None),
        answer(PropertyId::WindowClass, None),
        answer(PropertyId::HasTextPattern, None),
    ];
    let mut read = identified(number, 1, PropertyValues(values));
    if !msaa {
        return read;
    }
    let object = -i32::try_from(number).expect("a small number");
    let ids = MsaaIds {
        window: WindowHandle(1),
        object,
        child: 0,
    };
    let address = HeldIds {
        event: Some(ids),
        held_child: 0,
    };
    for answer in &mut read.values.0 {
        match answer.id {
            PropertyId::RuntimeId => answer.value = None,
            PropertyId::MsaaAddress => answer.value = Some(PropertyValue::MsaaAddress(address)),
            PropertyId::Name
            | PropertyId::Role
            | PropertyId::Value
            | PropertyId::States
            | PropertyId::Description
            | PropertyId::KeyboardShortcut
            | PropertyId::PositionInSet
            | PropertyId::SetSize
            | PropertyId::Level
            | PropertyId::Rect
            | PropertyId::ClassName
            | PropertyId::AutomationId
            | PropertyId::NativeWindow
            | PropertyId::Process
            | PropertyId::HasKeyboardFocus
            | PropertyId::HasTextPattern
            | PropertyId::RangeValue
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
            | PropertyId::WindowShown
            | PropertyId::IsContent
            | PropertyId::UiaProvider => {}
        }
    }
    read
}

/// A control read as a role, and whether it is an MSAA object.
type Read = (Role, bool);

/// Control 1, read as `item`, focused in a window, control 3, with control
/// 2, a popup menu read as `menu`, between them when `under`; then control
/// 2 focused, read as `menu`: what the second commit did.
fn item_then(item: Read, under: bool, menu: Read) -> Did {
    let mut rig = rig();
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
    let mut ancestors = vec![control(3, 1)];
    if under {
        ancestors.insert(0, menu_control(2, Role::Menu, menu.1));
    }
    assert_eq!(
        hears_read(
            &mut rig,
            menu_control(1, item.0, item.1),
            ancestors,
            WalkEnd::Top,
        ),
        ["ask 40 Read"]
    );
    // The first commit cuts and says the line, watching the item if it is an
    // element.
    let watched = (!item.1).then_some("ask 40 Follow");
    let menu_said = under.then_some("say c2");
    let first: Vec<_> = watched
        .into_iter()
        .chain(["stop all speech", "say c3"])
        .chain(menu_said)
        .chain(["say c1"])
        .collect();
    assert_eq!(finds(&mut rig, 1, 1), first);
    // The walk meets the window, the last entry a walk can stop at, which
    // follows each UI Automation element of the line.
    let uia = [!item.1, under && !menu.1];
    let window = uia.into_iter().filter(|it| *it).count();
    let window = u32::try_from(window).expect("a small number");
    let mut did = focuses(&mut rig, 2, 1);
    let read = menu_control(2, menu.0, menu.1);
    did.push(hears_read(&mut rig, read, Vec::new(), WalkEnd::Met(window)));
    did.push(finds(&mut rig, 2, 1));
    did
}

/// The second commit of [`item_then`], whose focus's node is not found,
/// saying `said`.
fn unfound(said: &[&str]) -> Vec<String> {
    let did = ["ask Listener Read Ancestors", "ask 40 Read"].into_iter();
    did.chain(said.iter().copied()).map(str::to_owned).collect()
}

const ITEM: Read = (Role::MenuItem, true);
const MENU: Read = (Role::Menu, true);

/// NVDA keeps a submenu's item announced before its menu is focused
/// (`isMenuItemOfCurrentFocus`, NVDA issues 12624 and 14550), and drops it as stale
/// when any condition fails: the old focus a menu item, the new a popup menu
/// above it, and both MSAA objects.
#[test]
fn an_msaa_menu_items_speech_is_kept_only_when_its_popup_menu_is_focused() {
    // The item, an element, was found and watched.
    let mut element_dropped = unfound(&["drop stale 3", "say c2"]);
    element_dropped.push("cancel 40 Withdrawn".to_owned());
    // The menu, an element, is found and watched.
    let [read, find, follow, _] = JOINED;
    let menu_dropped = [read, find, follow, "drop stale 3", "say c2"].map(str::to_owned);
    let cases = [
        ("kept", ITEM, true, MENU, unfound(&["say c2"])),
        (
            "another role focused",
            ITEM,
            true,
            (Role::List, true),
            unfound(&["drop stale 3", "say c2"]),
        ),
        (
            "not a menu item",
            (Role::ListItem, true),
            true,
            MENU,
            unfound(&["drop stale 3", "say c2"]),
        ),
        (
            "the menu not above it",
            ITEM,
            false,
            MENU,
            unfound(&["drop stale 2", "say c2"]),
        ),
        (
            "the item an element",
            (Role::MenuItem, false),
            true,
            MENU,
            element_dropped,
        ),
        (
            "the menu an element",
            ITEM,
            true,
            (Role::Menu, false),
            menu_dropped.to_vec(),
        ),
    ];
    for (case, item, above, menu, said) in cases {
        assert_eq!(item_then(item, above, menu), said, "{case}");
    }
}
