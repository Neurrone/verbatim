//! The review position in the committed focus's record: each commit starts
//! it unset, a write for an older commit is dropped, the reader's end drops
//! it, and a caret key's follow unsets it while the review cursor follows
//! the caret (`books/dev/src/reference/crates/verbatim-core-rewrite.md`,
//! "The focus").

use verbatim_model::TextUnit;
use verbatim_model::peer::Outcome;
use verbatim_model::peer::batch::{Done, Results, StepOutcome, Waited, WalkEnd};
use verbatim_model::peer::step::Caret;

use super::Did;
use super::focus::{JOINED, first, gains, rig};
use super::settings::{caret, line};
use super::{APP, Rig, caret_read, ids};
use crate::commands::{Pressed, Resolved, SayAllAtPress};
use crate::features::editable_text;
use crate::machinery::settings::FollowCaret;
use crate::{Cx, Decision, FocusNode, HeldRange, Input, NotKept, Review, TextPos};

/// The review position of the committed focus, as a word.
fn review(rig: &mut Rig) -> &'static str {
    rig.read(|core| match core.focus().review() {
        Some((_, Review::Unset)) => "unset",
        Some((_, Review::Text { .. })) => "text",
        None => "none",
    })
}

/// Has the application read the caret of `focus`, and writes a range there
/// as `focus`'s review position. What the caret's read did.
#[track_caller]
fn stores_a_range(rig: &mut Rig, focus: FocusNode) -> Did {
    let asked = rig.probe(|mut cx: Cx| async move {
        let mut question = focus.plan();
        let caret = question.about(|subject| Caret {
            subject,
            adopt: None,
            char_offset: false,
        });
        let mut got = cx.ask_focus(question).await?;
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
    let (mut rig, follow) = rig();
    first(&mut rig, follow);
    assert_eq!(review(&mut rig), "unset");
    for number in [1, 4] {
        let focus = focus_node(&mut rig);
        stores_a_range(&mut rig, focus).nothing();
        assert_eq!(review(&mut rig), "text");
        assert!(holds_anchor(&mut rig));
        // The same control again, then another.
        let did = gains(&mut rig, follow, number, (&[], WalkEnd::Met(1)), number);
        assert_eq!(did, JOINED);
        assert_eq!(review(&mut rig), "unset", "control {number}");
        assert!(!holds_anchor(&mut rig), "control {number}");
    }
}

/// The review positions dropped because the focus had moved.
fn not_focused(rig: &Rig) -> Vec<&Decision> {
    let decisions = rig.decisions.iter();
    decisions
        .filter(|it| matches!(it, Decision::NotFocused(_)))
        .collect()
}

#[test]
fn a_range_for_an_older_commit_is_dropped_and_logged_and_a_follow_unlogged() {
    let (mut rig, follow) = rig();
    first(&mut rig, follow);
    let older = focus_node(&mut rig);
    assert_eq!(
        gains(&mut rig, follow, 4, (&[], WalkEnd::Met(1)), 4),
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "cancel 40 Withdrawn"
        ]
    );
    stores_a_range(&mut rig, older.clone()).nothing();
    assert_eq!(review(&mut rig), "unset");
    assert_eq!(not_focused(&rig), [&Decision::NotFocused(NotKept::Review)]);
    assert!(!holds_anchor(&mut rig));
    // The newer commit's range, then an unset for the older: left, unlogged.
    let newer = focus_node(&mut rig);
    stores_a_range(&mut rig, newer).nothing();
    rig.does(move |cx| cx.review_to(&older, Review::Unset))
        .nothing();
    assert_eq!(review(&mut rig), "text");
    assert_eq!(not_focused(&rig), [&Decision::NotFocused(NotKept::Review)]);
}

/// Asserting that `Focus::review` is `None` once detached would pass by
/// construction, so the anchors the reader is told Core holds are checked
/// while it runs, and the record once it ended.
#[test]
fn the_end_of_the_focuss_reader_drops_the_review_position() {
    let (mut rig, follow) = rig();
    first(&mut rig, follow);
    let focus = focus_node(&mut rig);
    stores_a_range(&mut rig, focus).nothing();
    assert!(holds_anchor(&mut rig));
    rig.step(Input::PipeEnded(rig.generation(APP))).nothing();
    let serves = ["ask Supervisor Serve Outpost(ProcessRun { pid: Pid(40), created: 1 })"];
    assert_eq!(rig.pass(std::time::Duration::ZERO), serves);
    assert_eq!(review(&mut rig), "none");
    assert!(rig.read(|core| core.focus().detached()));
}

/// A caret key moves the caret in the focus, which holds a range as its
/// review position: what that is once the key's job has ended.
fn after_a_caret_key(follows: bool) -> &'static str {
    let mut rig = Rig::new();
    rig.listening();
    rig.up(APP);
    rig.goes_to(&[1]);
    rig.focus_app();
    rig.does(move |cx| cx.set_setting::<FollowCaret>(follows, &Pressed::fixture()))
        .nothing();
    let focus = focus_node(&mut rig);
    stores_a_range(&mut rig, focus.clone()).nothing();
    let press = Pressed::stamped(&editable_text::COMMANDS[0], SayAllAtPress::NotRunning);
    let job = editable_text::Job::of(focus, TextUnit::Line, press);
    assert_eq!(
        rig.step(Input::Pressed(
            super::keys::held(1, rig.now),
            Resolved::Runs(job.into()),
        )),
        ["ask 40 Caret ReadText"]
    );
    let steps = vec![caret(), line("alpha")];
    assert_eq!(
        rig.answer(APP, Outcome::Result(Results { steps })),
        ["keys held 1", "ask 40 WaitForCaret Caret ReadText"]
    );
    let moved = StepOutcome::Done(Done::WaitForCaret(Waited::Effect));
    let steps = vec![moved, caret(), line("beta")];
    assert_eq!(
        rig.answer(APP, Outcome::Result(Results { steps })),
        ["say beta"]
    );
    assert!(rig.idle());
    review(&mut rig)
}

#[test]
fn a_caret_key_unsets_the_review_position_only_while_the_review_cursor_follows_the_caret() {
    assert_eq!(after_a_caret_key(true), "unset");
    assert_eq!(after_a_caret_key(false), "text");
}
