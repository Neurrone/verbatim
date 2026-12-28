//! Dropping stale focus speech, no longer current: which control a focus
//! utterance is about, judged at each commit against the ancestry it writes, as
//! NVDA's `FocusLossCancellableSpeechCommand` is (`eventHandler.py` 186 to
//! 309 and 388 to 400). One test per rule and per row of Core's states for a
//! sent utterance. The default says each focus about itself; the probe's entry,
//! last in each list, says what each ancestor entered presents as its name,
//! plain.

use std::any::Any;
use std::cell::RefCell;

use crate::tests::inputs::NodeRead;
use verbatim_model::objects::MsaaIds;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Role, WindowHandle};
use verbatim_protocol::peer::batch::{Done, StepOutcome};
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_settings::SpeechConfig;

use super::APP;
use super::inputs::{JOINED, control, finds, focuses, gains, identified};
use super::inputs::{control_of, has};
use super::rig::Did;
use super::rig::Rig;
use crate::probe::{self, EntryScript};
use crate::{
    AncestorNode, Cx, Decision, Ended, Entered, FocusHandle, Gained, NotKept, On, Peer, Verdict,
};

/// What the probe's entry does of each focus and ancestor entered: keeps
/// the focus's handle, which the default has said, and an ancestor's, whose
/// name it says plain.
#[expect(clippy::unused_async, reason = "a script is a list's handler")]
async fn announces(cx: &mut Cx, on: &On, data: &dyn Any) -> Result<Verdict, Ended> {
    if data.downcast_ref::<Gained>().is_some() {
        if let On::Focus(focus) = on {
            HANDLE.with_borrow_mut(|kept| *kept = Some(focus.clone()));
        }
        return Ok(Verdict::Pass);
    }
    let Some(ancestor) = data.downcast_ref::<Entered>() else {
        return Ok(Verdict::Pass);
    };
    if let On::Ancestor(entered) = on {
        ENTERED.with_borrow_mut(|kept| *kept = Some(entered.clone()));
    }
    let name = ancestor.presented().name().and_then(|name| name.text());
    let name = name.unwrap_or_default().to_owned();
    cx.say(name);
    Ok(Verdict::Pass)
}

thread_local! {
    /// The last focus the probe's entry was lent.
    static HANDLE: RefCell<Option<FocusHandle>> = const { RefCell::new(None) };

    /// The last ancestor entered the probe's entry was lent.
    static ENTERED: RefCell<Option<AncestorNode>> = const { RefCell::new(None) };
}

/// A rig with the listener and the application up, nothing focused, and the
/// probe's entries announcing what they are lent.
fn rig() -> Rig {
    announcing(Rig::listening_with(&[APP]))
}

/// `rig` with the probe's entries announcing what they are lent.
fn announcing(rig: Rig) -> Rig {
    let announce: EntryScript = |cx, on, data| Box::pin(announces(cx, on, data));
    probe::script([announce; 32]);
    rig
}

/// The speech root ends `utterance`.
#[track_caller]
pub(super) fn ends(rig: &mut Rig, utterance: u64) -> Did {
    rig.step(super::inputs::utterance_ended(utterance))
}

/// How many focus utterances Core keeps a subject of, and how many
/// utterances in all.
fn kept(rig: &Rig) -> (usize, usize) {
    let dump = rig.reducer.dump();
    (dump.subjects(), dump.utterances())
}

/// A focus on control 1 with ancestors 2 and 3: the foreground steps cut,
/// then the probe says the ancestors plain, outermost first, as utterances
/// 1 and 2, and the default says the focus about itself, as utterance 3.
fn first(rig: &mut Rig) {
    opens(rig);
    assert_eq!(kept(rig), (1, 1));
}

/// The same, whatever Core keeps of what it said.
fn opens(rig: &mut Rig) {
    let did = gains(rig, 1, (&[2, 3], ReaderCrossingWalkEnd::Exhausted), 1);
    let said = [
        "ask Listener Read Ancestors",
        "ask 40 Read",
        "ask 40 Follow",
        "work FocusWindow(Foreground)",
        "stop all speech",
        "say c3",
        "say c2",
        "say c1",
    ];
    assert_eq!(did, said);
}

/// A commit that meets the ancestry: its read and watch, its drop of stale
/// speech, the speech `said`, and then the old watch's cancel, as its ticket's
/// drop is taken.
fn joined(dropped: Option<&str>, said: &[&str]) -> Vec<String> {
    let [read, find, follow, cancel] = JOINED;
    let mut did: Vec<String> = [read, find, follow].map(str::to_owned).to_vec();
    did.extend(dropped.map(str::to_owned));
    did.extend(said.iter().map(|it| (*it).to_owned()));
    did.push(cancel.to_owned());
    did
}

#[test]
fn a_focus_that_leaves_the_ancestry_drops_the_old_focus_speech_before_its_own() {
    let mut rig = rig();
    first(&mut rig);
    // Met at control 2: the ancestry is 4, 5, 2, 3, without control 1.
    let did = gains(&mut rig, 4, (&[5], ReaderCrossingWalkEnd::Before(1)), 4);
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
        let did = gains(
            &mut rig,
            number,
            (&[], ReaderCrossingWalkEnd::Before(met)),
            number,
        );
        let said = format!("say c{number}");
        assert_eq!(did, joined(None, &[&said]), "{number}");
        assert_eq!(kept(&rig), (2, 2), "{number}");
    }
}

/// A commit at a window switch drops the stale speech, then its foreground
/// steps stop all speech, as NVDA's `doPreGainFocus` removes the cancelled
/// commands before `event_foreground` cancels speech (`eventHandler.py` 388
/// to 413); the subjects stay until their ends arrive.
#[test]
fn a_window_switch_drops_stale_speech_then_stops_all_speech() {
    let mut rig = rig();
    first(&mut rig);
    let did = gains(&mut rig, 4, (&[], ReaderCrossingWalkEnd::Exhausted), 4);
    let said = [
        "ask Listener Read Ancestors",
        "ask 40 Read",
        "ask 40 Follow",
        "drop stale 3",
        "work FocusWindow(Foreground)",
        "cancel 40 Withdrawn",
        "stop all speech",
        "say c4",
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
        gains(&mut rig, 4, (&[], ReaderCrossingWalkEnd::Before(1)), 4),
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
    // place 1 of the ancestry 4, 2, 3.
    let did = gains(&mut rig, 6, (&[], ReaderCrossingWalkEnd::Before(1)), 6);
    assert_eq!(did, joined(Some("drop stale 3 4"), &["say c6"]));
    ends(&mut rig, 3).nothing();
    ends(&mut rig, 4).nothing();
    let did = gains(&mut rig, 7, (&[], ReaderCrossingWalkEnd::Before(1)), 7);
    assert_eq!(did, joined(Some("drop stale 5"), &["say c7"]));
    ends(&mut rig, 5).nothing();
    ends(&mut rig, 6).nothing();
    assert_eq!(kept(&rig), (0, 0));
}

/// Speech about a control kept from an older commit is marked about it, as
/// NVDA's `wasGainFocusObj` is (`eventHandler.py` 204), while the control is
/// the focus, committed again, or one of its ancestors (`_checkIfValid`,
/// 208 to 218).
#[test]
fn speech_about_a_control_committed_again_or_now_an_ancestor_is_marked() {
    let mut rig = rig();
    first(&mut rig);
    let one = HANDLE
        .with_borrow(Clone::clone)
        .expect("the focus was lent");
    let did = gains(&mut rig, 1, (&[], ReaderCrossingWalkEnd::Before(1)), 1);
    assert_eq!(did, joined(None, &["say c1"]));
    assert_eq!(kept(&rig), (2, 2));
    let again = one.clone();
    assert_eq!(
        rig.does(move |cx| cx.say_about(&again, "again")),
        ["say again"]
    );
    assert_eq!(kept(&rig), (3, 3));
    // Control 4 is inside control 1: the ancestry is 4, 1, 2, 3.
    let did = gains(&mut rig, 4, (&[], ReaderCrossingWalkEnd::Before(0)), 4);
    assert_eq!(did, joined(None, &["say c4"]));
    assert_eq!(kept(&rig), (4, 4));
    assert_eq!(
        rig.does(move |cx| cx.say_about(&one, "above")),
        ["say above"]
    );
    assert_eq!(kept(&rig), (5, 5));
    // Control 6 meets control 2: the ancestry is 6, 2, 3, so every utterance
    // about control 1 or control 4 is dropped, the two said since included.
    let did = gains(&mut rig, 6, (&[], ReaderCrossingWalkEnd::Before(2)), 6);
    assert_eq!(did, joined(Some("drop stale 3 4 5 6 7"), &["say c6"]));
}

/// Empty speech is not sent and has no subject; speech about a control the
/// focus left before it was said is dropped at the Say, and logged, as
/// NVDA's object announced while it was the focus keeps `wasGainFocusObj`
/// (`eventHandler.py` 204, 234 to 235) and its manager drops the utterance
/// whose command is cancelled as it reaches it (`speech/manager.py` 501).
#[test]
fn empty_speech_and_speech_about_a_control_the_focus_left_are_not_said() {
    let mut rig = rig();
    first(&mut rig);
    let older = HANDLE
        .with_borrow(Clone::clone)
        .expect("the focus was lent");
    rig.does(move |cx| cx.say_about(&older, "")).nothing();
    assert_eq!(
        gains(&mut rig, 4, (&[], ReaderCrossingWalkEnd::Before(1)), 4),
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
        gains(&mut rig, 6, (&[], ReaderCrossingWalkEnd::Before(1)), 6),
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
    // `older` names c4, which the focus left: neither the focus nor an
    // ancestor of the ancestry 6, 2, 3.
    rig.does(move |cx| cx.say_about(&older, "late")).nothing();
    assert_eq!(
        rig.decided(),
        super::effects::lines(&[Decision::NotFocused(NotKept::Speech)])
    );
    assert_eq!(kept(&rig), (3, 3));
}

/// With the setting off, no focus's announcement is dropped: neither one
/// waiting or playing, nor one made about a control the focus has left; and a
/// window switch still cuts, as NVDA's `event_foreground` does whatever
/// `cancelExpiredFocusSpeech` is.
#[test]
fn with_the_setting_off_a_focus_left_keeps_its_speech() {
    let speech = SpeechConfig {
        drop_stale_focus_speech: false,
        ..SpeechConfig::default()
    };
    let mut rig = announcing(Rig::speaking_with(speech, &[APP]));
    opens(&mut rig);
    let older = HANDLE
        .with_borrow(Clone::clone)
        .expect("the focus was lent");
    let did = gains(&mut rig, 4, (&[5], ReaderCrossingWalkEnd::Before(1)), 4);
    assert_eq!(did, joined(None, &["say c5", "say c4"]));
    // Control 1 is no longer in the ancestry 4, 5, 2, 3.
    assert_eq!(
        rig.does(move |cx| cx.say_about(&older, "late")),
        ["say late"]
    );
    assert_eq!(kept(&rig), (0, 0));
    let did = gains(&mut rig, 6, (&[], ReaderCrossingWalkEnd::Exhausted), 6);
    let said = [
        "ask Listener Read Ancestors",
        "ask 40 Read",
        "ask 40 Follow",
        "work FocusWindow(Foreground)",
        "cancel 40 Withdrawn",
        "stop all speech",
        "say c6",
    ];
    assert_eq!(did, said);
    // So is one about an ancestor entered: control 5, which the focus left.
    let above = ENTERED
        .with_borrow(Clone::clone)
        .expect("an ancestor was lent");
    assert_eq!(
        rig.does(move |cx| cx.say_about_ancestor(&above, "late above")),
        ["say late above"]
    );
    assert_eq!(kept(&rig), (0, 0));
}

/// The application's control `number` in window 1, which has no identity.
fn unidentified(number: u64) -> NodeRead {
    let mut read = control(number, 1);
    for answer in &mut read.values.0 {
        if answer.id == PropertyId::RuntimeId {
            answer.value = Ok(None);
        }
    }
    read
}

/// The listener answers the focus job's read: `read`, and `ancestors`,
/// nearest first, to `end`.
#[track_caller]
fn hears_read(
    rig: &mut Rig,
    read: NodeRead,
    ancestors: Vec<NodeRead>,
    end: ReaderCrossingWalkEnd,
) -> Did {
    let steps = vec![
        StepOutcome::Done(Done::Read(read)),
        StepOutcome::Done(super::inputs::walk(ancestors, end)),
    ];
    rig.answer(Peer::Listener, super::inputs::answered(steps))
}

/// A control with no identity is never current: nothing can show the new
/// ancestry holds it, so even its own commit again drops it as stale (a
/// difference from NVDA, pending).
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
        ReaderCrossingWalkEnd::Before(0),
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
    let did = gains(&mut rig, 1, (&[], ReaderCrossingWalkEnd::Before(0)), 1);
    let [read, find, follow, _] = JOINED;
    assert_eq!(did, [read, find, follow, "drop stale 4", "say c1"]);
}

/// Control `number` in window 1 with a `role`: a UI Automation element, or
/// when `msaa` the MSAA object at object id `-number`.
fn menu_control(number: u64, role: Role, msaa: bool) -> NodeRead {
    let role = has(PropertyId::Role, PropertyValue::Role(role));
    let read = identified(number, 1, control_of(number, [role]));
    if !msaa {
        return read;
    }
    let object = -i32::try_from(number).expect("a small number");
    let window = WindowHandle::of::<1>();
    super::inputs::addressed(
        read,
        MsaaIds {
            window,
            object,
            child: 0,
        },
    )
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
            ReaderCrossingWalkEnd::Exhausted,
        ),
        ["ask 40 Read"]
    );
    // The first commit cuts and says the ancestry, watching the item if it is
    // an element; the popup menu entered cuts speech again, as NVDA's
    // `event_focusEntered` does for a menu.
    let watched = (!item.1).then_some("ask 40 Follow");
    let menu_said = under.then_some(["stop all speech", "say c2"]);
    let said = if item.0 == Role::CheckMenuItem {
        "say c1 not Checked"
    } else if item.0 == Role::RadioMenuItem {
        "say c1 RadioMenuItem"
    } else {
        "say c1"
    };
    let first: Vec<_> = watched
        .into_iter()
        .chain(["work FocusWindow(Foreground)", "stop all speech", "say c3"])
        .chain(menu_said.into_iter().flatten())
        .chain([said])
        .collect();
    // An element whose identity is an MSAA object's is not found: the
    // program's focus does not have it, and its window is its ancestors' too.
    assert_eq!(finds(&mut rig, 1, 1), first);
    // The walk meets the window, the last entry a walk can stop at, which
    // follows each UI Automation element of the ancestry.
    let uia = [!item.1, under && !menu.1];
    let window = uia.into_iter().filter(|it| *it).count();
    let window = u32::try_from(window).expect("a small number");
    let mut did = focuses(&mut rig, 2, 1);
    let read = menu_control(2, menu.0, menu.1);
    did.push(hears_read(
        &mut rig,
        read,
        Vec::new(),
        ReaderCrossingWalkEnd::Before(window),
    ));
    did.push(finds(&mut rig, 2, 1));
    did
}

/// The second commit of [`item_then`], whose focus's node is not found,
/// saying `said`.
fn unfound(said: &[&str]) -> Vec<String> {
    let did = ["ask Listener Read Ancestors", "ask 40 Read"];
    did.into_iter()
        .chain(said.iter().copied())
        .map(str::to_owned)
        .collect()
}

const ITEM: Read = (Role::MenuItem, true);
const MENU: Read = (Role::Menu, true);

/// NVDA keeps a submenu's item announced before its menu is focused
/// (`isMenuItemOfCurrentFocus`, NVDA issues 12624 and 14550), and drops it as stale
/// when any condition fails: the old focus a menu item, the new a popup menu
/// above it, and both MSAA objects.
#[test]
fn an_msaa_menu_items_speech_is_kept_only_when_its_popup_menu_is_focused() {
    // The default says the menu focused, its name and role. The item, an
    // element, was found and watched.
    let mut element_dropped = unfound(&["drop stale 3", "say c2 Menu"]);
    element_dropped.push("cancel 40 Withdrawn".to_owned());
    // The menu, an element, is found and watched.
    let [read, find, follow, _] = JOINED;
    let menu_dropped = [read, find, follow, "drop stale 3", "say c2 Menu"].map(str::to_owned);
    let cases = [
        ("kept", ITEM, true, MENU, unfound(&["say c2 Menu"])),
        (
            "a check item",
            (Role::CheckMenuItem, true),
            true,
            MENU,
            unfound(&["say c2 Menu"]),
        ),
        (
            "a radio item",
            (Role::RadioMenuItem, true),
            true,
            MENU,
            unfound(&["say c2 Menu"]),
        ),
        (
            "another role focused",
            ITEM,
            true,
            (Role::List, true),
            unfound(&["drop stale 3", "say c2 List"]),
        ),
        (
            "not a menu item",
            (Role::ListItem, true),
            true,
            MENU,
            unfound(&["drop stale 3", "say c2 Menu"]),
        ),
        (
            "the menu not above it",
            ITEM,
            false,
            MENU,
            unfound(&["drop stale 2", "say c2 Menu"]),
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

/// Control `number` focused, read as `read`, below the MSAA popup menus `menus`,
/// nearest first, all in the window, control 3: what it did.
fn focused_below(rig: &mut Rig, number: u64, read: Read, menus: &[u64], met: bool) -> Did {
    let mut did = focuses(rig, number, 1);
    let menu = |number: &u64| menu_control(*number, MENU.0, MENU.1);
    let mut ancestors: Vec<_> = menus.iter().map(menu).collect();
    let end = if met {
        ReaderCrossingWalkEnd::Before(0)
    } else {
        ancestors.push(control(3, 1));
        ReaderCrossingWalkEnd::Exhausted
    };
    let read = menu_control(number, read.0, read.1);
    did.push(hears_read(rig, read, ancestors, end));
    did.push(finds(rig, number, 1));
    did
}

/// An item's speech is judged by what was above the item as it was read, whatever
/// was focused since: a menu above it, then the menu above that. It is dropped
/// once the focus is no menu of its own. NVDA walks up from the object of each
/// utterance that waits (`eventHandler.py` 281 to 293).
#[test]
fn a_menu_items_speech_is_kept_while_any_menu_above_it_is_focused() {
    let mut rig = rig();
    let did = focused_below(&mut rig, 1, ITEM, &[2, 4], false);
    let said = [
        "work FocusWindow(Foreground)",
        "stop all speech",
        "say c3",
        "stop all speech",
        "say c4",
        "stop all speech",
        "say c2",
        "say c1",
    ];
    assert_eq!(did, unfound(&said));
    // Each menu's own speech is dropped once another is focused, and utterance 4,
    // the item's, is not.
    let did = focused_below(&mut rig, 2, MENU, &[4], true);
    assert_eq!(did, unfound(&["stop all speech", "say c4", "say c2 Menu"]));
    let did = focused_below(&mut rig, 4, MENU, &[], true);
    assert_eq!(did, unfound(&["drop stale 6", "say c4 Menu"]));
    let did = focused_below(&mut rig, 5, MENU, &[], true);
    assert_eq!(did, unfound(&["drop stale 4 6 7", "say c5 Menu"]));
}

/// Speech about an item said after the focus left it for the menu above it is
/// said, and kept while that menu is focused; for a control not above it, it is
/// not said.
#[test]
fn speech_about_a_menu_item_the_focus_left_is_said_while_its_menu_is_focused() {
    let mut rig = rig();
    let did = focused_below(&mut rig, 1, ITEM, &[2], false);
    let said = [
        "work FocusWindow(Foreground)",
        "stop all speech",
        "say c3",
        "stop all speech",
        "say c2",
        "say c1",
    ];
    assert_eq!(did, unfound(&said));
    let item = HANDLE.with_borrow(Clone::clone).expect("the item was lent");
    let did = focused_below(&mut rig, 2, MENU, &[], true);
    assert_eq!(did, unfound(&["say c2 Menu"]));
    let late = item.clone();
    assert_eq!(
        rig.does(move |cx| cx.say_about(&late, "late")),
        ["say late"]
    );
    assert_eq!(kept(&rig), (3, 3));
    let did = focused_below(&mut rig, 5, MENU, &[], true);
    assert_eq!(did, unfound(&["drop stale 3 4 5", "say c5 Menu"]));
    rig.does(move |cx| cx.say_about(&item, "later")).nothing();
    assert_eq!(
        rig.decided(),
        super::effects::lines(&[Decision::NotFocused(NotKept::Speech)])
    );
}

/// What is above an item takes in the ancestors its walk met in the ancestry
/// already held: its menu, read when a control beside the item was focused.
#[test]
fn a_menu_item_knows_the_menu_its_walk_met_in_the_ancestry_held() {
    let mut rig = rig();
    let mut did = focuses(&mut rig, 5, 1);
    let element = |number| menu_control(number, Role::Button, false);
    let ancestors = vec![element(6), menu_control(2, MENU.0, MENU.1), control(3, 1)];
    let end = ReaderCrossingWalkEnd::Exhausted;
    did.push(hears_read(&mut rig, element(5), ancestors, end));
    did.push(finds(&mut rig, 5, 1));
    let said = [
        "ask Listener Read Ancestors",
        "ask 40 Read",
        "ask 40 Follow",
        "work FocusWindow(Foreground)",
        "stop all speech",
        "say c3",
        "stop all speech",
        "say c2",
        "say c6",
        "say c5 Button",
    ];
    assert_eq!(did, said);
    // The item's walk meets control 6, and the menu's the window.
    let item = ["drop stale 4", "say c1", "cancel 40 Withdrawn"];
    let menu = ["drop stale 4", "say c2 Menu"];
    for (number, read, said) in [(1, ITEM, &item[..]), (2, MENU, &menu)] {
        let mut did = focuses(&mut rig, number, 1);
        let read = menu_control(number, read.0, read.1);
        let end = ReaderCrossingWalkEnd::Before(1);
        did.push(hears_read(&mut rig, read, Vec::new(), end));
        did.push(finds(&mut rig, number, 1));
        assert_eq!(did, unfound(said), "{number}");
    }
}
