//! The review position in the navigator's record: each commit starts
//! it unset, a write for an older commit is dropped, and a caret key's follow
//! unsets it while the review cursor follows the caret.

use verbatim_model::TextUnit;
use verbatim_protocol::peer::step::Caret;
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;

use super::APP;
use super::inputs::{caret_read, ids};
use super::inputs::{first, gains, joined, refinds};
use super::rig::Did;
use super::rig::Rig;
use crate::commands::Pressed;
use crate::machinery::settings_apps_and_rules::settings::FollowCaret;
use crate::{Core, Cx, Decision, FocusNode, HeldRange, NotKept, Review, TextPos};

/// The review position, as a word.
fn review(rig: &mut Rig) -> &'static str {
    rig.read(|core| match core.review() {
        Some(Review::Unset) => "unset",
        Some(Review::Text { .. }) => "text",
        None => "none",
    })
}

/// Has the application read the caret of `focus`, and writes a range there
/// as `focus`'s review position. What the caret's read did.
#[track_caller]
fn stores_a_range(rig: &mut Rig, focus: FocusNode) -> Did {
    let asked = rig.probe(|mut cx: Cx| async move {
        let mut question = focus.plan();
        let caret = question
            .about_text(|subject| Caret {
                subject,
                char_offset: false,
            })
            .expect("the focus has a text");
        let mut got = cx.ask_node(question).await?;
        let range = HeldRange::collapsed(TextPos::new(got.get(caret)?.caret, 0));
        cx.review_to(
            &focus,
            Review::Text {
                range: Box::new(range),
            },
        );
        Ok(())
    });
    assert_eq!(asked, ["ask 40 Caret"]);
    rig.answer(APP, caret_read())
}

/// The committed focus's node, carried out of the job that read it.
fn focus_node(rig: &mut Rig) -> FocusNode {
    let focus = rig.read(|core| core.focus().node());
    focus.expect("a focus")
}

/// Whether the application is told Core holds the caret's anchor, as
/// [`caret_read`] answers it.
fn holds_anchor(rig: &mut Rig) -> bool {
    rig.kept(APP).contains(&ids(&[1])[0])
}

#[test]
fn each_commit_of_the_same_object_or_another_starts_the_review_position_unset() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    assert_eq!(review(&mut rig), "unset");
    for number in [1, 4] {
        let focus = focus_node(&mut rig);
        stores_a_range(&mut rig, focus).nothing();
        assert_eq!(review(&mut rig), "text");
        assert!(holds_anchor(&mut rig));
        // The same control again, then another.
        let did = gains(
            &mut rig,
            number,
            (&[], ReaderCrossingWalkEnd::Before(1)),
            number,
        );
        // Leaving control 1 drops what was said of it.
        let dropped: &[u64] = if number == 1 { &[] } else { &[1, 2] };
        assert_eq!(did, joined(dropped, &format!("c{number}")));
        assert_eq!(review(&mut rig), "unset", "control {number}");
        assert!(!holds_anchor(&mut rig), "control {number}");
    }
}

#[test]
fn a_range_for_an_older_commit_is_dropped_and_logged_and_a_follow_unlogged() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    let older = focus_node(&mut rig);
    assert_eq!(
        gains(&mut rig, 4, (&[], ReaderCrossingWalkEnd::Before(1)), 4),
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "drop stale 1",
            "say c4",
            "cancel 40 Withdrawn"
        ]
    );
    stores_a_range(&mut rig, older.clone()).nothing();
    assert_eq!(review(&mut rig), "unset");
    assert_eq!(
        rig.decided(),
        rig.lines(&[Decision::NotFocused(NotKept::Review)])
    );
    assert!(!holds_anchor(&mut rig));
    // The newer commit's range, then an unset for the older: left, unlogged.
    let newer = focus_node(&mut rig);
    stores_a_range(&mut rig, newer).nothing();
    rig.does(move |cx| cx.review_to(&older, Review::Unset))
        .nothing();
    assert_eq!(review(&mut rig), "text");
    assert_eq!(rig.decided(), [""; 0]);
}

/// The text of a review position ends with its reader, and the focus, attached again, starts
/// with none. A range read before is dropped, though the navigator is on the focus still.
#[test]
fn a_reader_s_end_unsets_the_review_position() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    let focus = focus_node(&mut rig);
    stores_a_range(&mut rig, focus.clone()).nothing();
    let range = rig.read(|core| core.review().cloned());
    rig.outpost_ends(APP).nothing();
    assert_eq!(review(&mut rig), "unset");
    for attached in [false, true] {
        if attached {
            assert_eq!(rig.outpost_runs_again(APP), ["ask 40 Read"]);
            assert_eq!(refinds(&mut rig, 1, 1), ["ask 40 Follow"]);
        }
        assert_eq!(review(&mut rig), "unset");
        let (of, range) = (focus.clone(), range.clone().expect("a range"));
        rig.does(move |cx| cx.review_to(&of, range)).nothing();
        assert_eq!(review(&mut rig), "unset", "{attached}");
        let dropped = rig.lines(&[Decision::NotFocused(NotKept::Review)]);
        assert_eq!(rig.decided(), dropped);
    }
}

/// A range for the focus is dropped while the navigator is elsewhere (`review.py` 165 to
/// 176).
#[test]
fn a_range_of_the_focus_is_dropped_while_the_navigator_is_on_another_object() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    let focus = focus_node(&mut rig);
    rig.reducer.change_ahead(Core::navigate_to_outermost);
    stores_a_range(&mut rig, focus).nothing();
    assert_eq!(review(&mut rig), "unset");
    let dropped = rig.lines(&[Decision::NotFocused(NotKept::Review)]);
    assert_eq!(rig.decided(), dropped);
}

/// A caret key moves the caret in the focus, which holds a range as its
/// review position: what that is once the key's job has ended.
fn after_a_caret_key(follows: bool) -> &'static str {
    let mut rig = super::caret::edit_field();
    // On is what the file has already, so only off is saved.
    let saved: &[&str] = if follows { &[] } else { &["save"] };
    assert_eq!(
        rig.does(move |cx| cx.set_setting::<FollowCaret>(follows, &Pressed::fixture())),
        *saved
    );
    let focus = focus_node(&mut rig);
    stores_a_range(&mut rig, focus).nothing();
    let (mut rig, said) = super::caret::moves_onto(rig, TextUnit::Line, "beta");
    assert_eq!(said, ["say beta"]);
    assert!(rig.idle());
    review(&mut rig)
}

#[test]
fn a_caret_key_unsets_the_review_position_only_while_the_review_cursor_follows_the_caret() {
    assert_eq!(after_a_caret_key(true), "unset");
    assert_eq!(after_a_caret_key(false), "text");
}
