//! The cull of focus speech no longer current: which control a focus
//! utterance is about, judged at each commit against the line it writes, as
//! NVDA's `FocusLossCancellableSpeechCommand` is (`eventHandler.py` 186 to
//! 309 and 388 to 400). One test per rule and per row of Core's states for a
//! sent utterance (`books/dev/src/reference/crates/verbatim-core-rewrite.md`,
//! "Speech"). The probe's entry, last in each list, says what each focus and
//! ancestor entered presents as its name.

use std::any::Any;
use std::cell::RefCell;

use verbatim_model::peer::batch::{Ancestry, Done, NodeRead, Results, StepOutcome, WalkEnd};
use verbatim_model::peer::{Item, Outcome, RequestNumber};
use verbatim_model::property::{PropertyAnswer, PropertyId, PropertyValue, PropertyValues};
use verbatim_model::request::{HeldIds, MsaaIds};
use verbatim_model::{Role, UtteranceId, WindowHandle};

use super::Rig;
use super::focus::{JOINED, control, finds, focuses, gains, identified};
use crate::probe::{self, EntryScript};
use crate::{Cx, Ended, Entered, FocusHandle, Gained, On, Peer, Verdict};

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
fn rig() -> (Rig, RequestNumber) {
    let (rig, follow) = super::focus::rig();
    let announce: EntryScript = |cx, on, data| Box::pin(announces(cx, on, data));
    probe::script([announce; 32]);
    (rig, follow)
}

/// The speech process ends `utterance`.
fn ends(rig: &mut Rig, utterance: u64) {
    let listen = rig.last(Peer::Speech);
    let utterance = UtteranceId(utterance);
    rig.item(Peer::Speech, listen, Item::Ended { utterance });
}

/// How many focus utterances Core keeps a subject of, and how many
/// utterances in all.
fn kept(rig: &Rig) -> (usize, usize) {
    let dump = rig.driver.dump();
    (dump.subjects(), dump.utterances())
}

/// A focus on control 1 with ancestors 2 and 3: it cuts, then says the
/// ancestors plain, outermost first, as utterances 1 and 2, and the focus
/// about itself, as utterance 3.
fn first(rig: &mut Rig, follow: RequestNumber) {
    let did = gains(rig, follow, 1, (&[2, 3], WalkEnd::Top), 1);
    let said = [
        "ask Listener Read Ancestors",
        "ask 40 Read",
        "ask 40 Follow",
        "cut",
        "say c3",
        "say c2",
        "say c1",
    ];
    assert_eq!(did, said);
    assert_eq!(kept(rig), (1, 1));
}

/// A commit that meets the line: its read and watch, its cull, the speech
/// `said`, and then the old watch's cancel, as its ticket's drop is taken.
fn joined(cull: Option<&str>, said: &[&str]) -> Vec<String> {
    let [read, find, follow, cancel] = JOINED;
    let mut did: Vec<String> = [read, find, follow].map(str::to_owned).to_vec();
    did.extend(cull.map(str::to_owned));
    did.extend(said.iter().map(|it| (*it).to_owned()));
    did.push(cancel.to_owned());
    did
}

#[test]
fn a_focus_that_leaves_the_line_culls_the_old_focus_speech_before_its_own() {
    let (mut rig, follow) = rig();
    first(&mut rig, follow);
    // Met at control 2: the line is 4, 5, 2, 3, without control 1.
    let did = gains(&mut rig, follow, 4, (&[5], WalkEnd::Met(1)), 4);
    assert_eq!(did, joined(Some("cull 3"), &["say c5", "say c4"]));
    // Utterance 3 keeps its subject until its `Ended`; 6 is the new focus's.
    assert_eq!(kept(&rig), (2, 2));
    ends(&mut rig, 3);
    assert_eq!(kept(&rig), (1, 1));
}

/// NVDA keeps the speech of an ancestor of the focus (`isAncestorOfCurrentFocus`).
#[test]
fn a_focus_inside_the_old_focus_keeps_its_speech() {
    let (mut rig, follow) = rig();
    first(&mut rig, follow);
    let did = gains(&mut rig, follow, 4, (&[], WalkEnd::Met(0)), 4);
    assert_eq!(did, joined(None, &["say c4"]));
    assert_eq!(kept(&rig), (2, 2));
}

/// NVDA keeps the speech of the focus itself (`isLastFocusObj`).
#[test]
fn the_same_control_committed_again_keeps_its_speech() {
    let (mut rig, follow) = rig();
    first(&mut rig, follow);
    let did = gains(&mut rig, follow, 1, (&[], WalkEnd::Met(1)), 1);
    assert_eq!(did, joined(None, &["say c1"]));
    assert_eq!(kept(&rig), (2, 2));
}

/// A cut has already ended every utterance a cull would name.
#[test]
fn a_commit_that_cuts_culls_nothing_and_its_subjects_stay_until_they_end() {
    let (mut rig, follow) = rig();
    first(&mut rig, follow);
    let did = gains(&mut rig, follow, 4, (&[], WalkEnd::Top), 4);
    let said = [
        "ask Listener Read Ancestors",
        "ask 40 Read",
        "ask 40 Follow",
        "cut",
        "say c4",
        "cancel 40 Withdrawn",
    ];
    assert_eq!(did, said);
    assert_eq!(kept(&rig), (2, 2));
    ends(&mut rig, 3);
    assert_eq!(kept(&rig), (1, 1));
}

/// An utterance culled and judged again before its `Ended` is named again,
/// and the speech process ignores it; once ended it is named no more.
#[test]
fn an_utterance_culled_is_named_until_its_end_arrives() {
    let (mut rig, follow) = rig();
    first(&mut rig, follow);
    gains(&mut rig, follow, 4, (&[], WalkEnd::Met(1)), 4);
    // Utterance 3 is c1's, 4 is c4's; the walk from 6 meets control 2,
    // place 1 of the line 4, 2, 3.
    let did = gains(&mut rig, follow, 6, (&[], WalkEnd::Met(1)), 6);
    assert_eq!(did, joined(Some("cull 3 4"), &["say c6"]));
    ends(&mut rig, 3);
    ends(&mut rig, 4);
    let did = gains(&mut rig, follow, 7, (&[], WalkEnd::Met(1)), 7);
    assert_eq!(did, joined(Some("cull 5"), &["say c7"]));
    ends(&mut rig, 5);
    ends(&mut rig, 6);
    assert_eq!(kept(&rig), (0, 0));
}

/// Empty speech is not sent and has no subject; speech about a commit no
/// longer held is plain, as NVDA's object that never had the focus is
/// never cancelled.
#[test]
fn empty_speech_and_speech_about_an_older_commit_have_no_subject() {
    let (mut rig, follow) = rig();
    first(&mut rig, follow);
    let older = HANDLE
        .with_borrow(Clone::clone)
        .expect("the focus was lent");
    rig.does(move |cx| cx.say_about(&older, ""));
    assert_eq!(rig.took(), Vec::<String>::new());
    gains(&mut rig, follow, 4, (&[], WalkEnd::Met(1)), 4);
    let older = HANDLE
        .with_borrow(Clone::clone)
        .expect("the focus was lent");
    gains(&mut rig, follow, 6, (&[], WalkEnd::Met(1)), 6);
    assert_eq!(kept(&rig), (3, 3));
    // `older` names c4's commit, which is no longer held.
    rig.does(move |cx| cx.say_about(&older, "late"));
    assert_eq!(rig.took(), ["say late"]);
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
fn hears_read(rig: &mut Rig, read: NodeRead, ancestors: Vec<NodeRead>, end: WalkEnd) {
    let steps = vec![
        StepOutcome::Done(Done::Read(read)),
        StepOutcome::Done(Done::Ancestors(Ancestry {
            ancestors,
            end,
            probes: Vec::new(),
        })),
    ];
    rig.answer(Peer::Listener, Outcome::Result(Results { steps }));
}

/// A control with no identity is never current: nothing can show the new
/// line holds it, so even its own commit again culls it (a difference
/// from NVDA, pending).
#[test]
fn speech_about_a_focus_with_no_identity_is_culled_at_the_next_commit() {
    let (mut rig, follow) = rig();
    first(&mut rig, follow);
    // Control 8, with no identity, inside control 1.
    focuses(&mut rig, follow, 8, 1);
    hears_read(&mut rig, unidentified(8), Vec::new(), WalkEnd::Met(0));
    finds(&mut rig, 8, 1);
    // Its node is not found: its identity is not the one the application
    // reports.
    let unfound = [
        "ask Listener Read Ancestors",
        "ask 40 Read",
        "say c8",
        "cancel 40 Withdrawn",
    ];
    assert_eq!(rig.took(), unfound);
    assert_eq!(kept(&rig), (2, 2));
    // Control 1 again: c8's speech, utterance 4, is culled.
    // The unfound focus had no watch to cancel.
    let did = gains(&mut rig, follow, 1, (&[], WalkEnd::Met(0)), 1);
    let [read, find, follow, _] = JOINED;
    assert_eq!(did, [read, find, follow, "cull 4", "say c1"]);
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
            _ => {}
        }
    }
    read
}

/// A control read as a role, and whether it is an MSAA object.
type Read = (Role, bool);

/// Control 1, read as `item`, focused in a window, control 3, with control
/// 2, a popup menu read as `menu`, between them when `under`; then control
/// 2 focused, read as `menu`: what the second commit did.
fn item_then(item: Read, under: bool, menu: Read) -> Vec<String> {
    let (mut rig, follow) = rig();
    focuses(&mut rig, follow, 1, 1);
    let mut ancestors = vec![control(3, 1)];
    if under {
        ancestors.insert(0, menu_control(2, Role::Menu, menu.1));
    }
    hears_read(
        &mut rig,
        menu_control(1, item.0, item.1),
        ancestors,
        WalkEnd::Top,
    );
    finds(&mut rig, 1, 1);
    rig.took();
    // The walk meets the window, the last entry a walk can stop at, which
    // follows each UI Automation element of the line.
    let uia = [!item.1, under && !menu.1];
    let window = uia.into_iter().filter(|it| *it).count();
    let window = u32::try_from(window).expect("a small number");
    focuses(&mut rig, follow, 2, 1);
    let read = menu_control(2, menu.0, menu.1);
    hears_read(&mut rig, read, Vec::new(), WalkEnd::Met(window));
    finds(&mut rig, 2, 1);
    rig.took()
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
/// (`isMenuItemOfCurrentFocus`, NVDA issues 12624 and 14550).
#[test]
fn an_msaa_menu_items_speech_is_kept_when_its_popup_menu_is_focused() {
    assert_eq!(item_then(ITEM, true, MENU), unfound(&["say c2"]));
}

/// The new focus must be a popup menu.
#[test]
fn a_menu_items_speech_is_culled_when_another_role_above_it_is_focused() {
    let list = (Role::List, true);
    assert_eq!(item_then(ITEM, true, list), unfound(&["cull 3", "say c2"]));
}

/// The old focus must be a menu item.
#[test]
fn another_roles_speech_is_culled_when_a_popup_menu_above_it_is_focused() {
    let item = (Role::ListItem, true);
    assert_eq!(item_then(item, true, MENU), unfound(&["cull 3", "say c2"]));
}

/// The popup menu must be an ancestor of the old focus.
#[test]
fn a_menu_items_speech_is_culled_when_a_popup_menu_not_above_it_is_focused() {
    assert_eq!(item_then(ITEM, false, MENU), unfound(&["cull 2", "say c2"]));
}

/// NVDA's rule is for MSAA objects only: the item, and the menu.
#[test]
fn a_menu_items_speech_is_culled_unless_both_are_msaa_objects() {
    let item = (Role::MenuItem, false);
    let mut culled = unfound(&["cull 3", "say c2"]);
    // The item, an element, was found and watched.
    culled.push("cancel 40 Withdrawn".to_owned());
    assert_eq!(item_then(item, true, MENU), culled);
    let menu = (Role::Menu, false);
    // The menu, an element, is found and watched.
    let [read, find, follow, _] = JOINED;
    let culled = [read, find, follow, "cull 3", "say c2"];
    assert_eq!(item_then(ITEM, true, menu), culled);
}
