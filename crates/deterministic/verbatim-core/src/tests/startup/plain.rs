//! Speech about a plain window, which only its handle tells, at a later commit.

use verbatim_model::objects::objid;
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;

use super::*;
use crate::tests::inputs::{finds, focuses, hears};

/// Speech about a plain window is kept while the window is an ancestor of the
/// focus, here once its application answers again and a control in it takes the
/// focus: NVDA finds two plain windows of one handle equal (`Window._isEqual`,
/// `NVDAObjects/window/__init__.py` 187 to 188), so the window it announced is among
/// the focus's ancestors (`isAncestorOfCurrentFocus`, `eventHandler.py` 237 to 238).
/// A focus beside the window drops it, and keeps the speech about the plain
/// window in front (`isForegroundObject`, 240 to 242).
#[test]
fn speech_about_a_plain_window_is_kept_while_it_is_an_ancestor() {
    let class = "VerbatimHungStart";
    for (met, dropped) in [(0, None), (1, Some("drop stale 2"))] {
        let mut rig = returned();
        assert_eq!(rig.pass(RETURN), [READS]);
        let hung = FocusWindowRead::Hung(WindowHandle::of::<9>());
        assert_eq!(answered(&mut rig, hung), ["ask Listener Read"]);
        let asked = ["ask Listener Read Ancestors"];
        let did = rig.answer(Peer::Listener, plain_candidate(9, class));
        assert_eq!(did, asked);
        let above = ReaderCrossingWalkEnd::PlainFrom(WindowHandle::of::<7>());
        let focus = plain_read_below::<FocusedRead>(9, class, "inner child", above);
        assert_eq!(rig.answer(Peer::Listener, focus), asked);
        let top = ReaderCrossingWalkEnd::Exhausted;
        let title = plain_read_below::<EnteredRead>(7, class, "hungwin title", top);
        let said = [
            "work FocusWindow(Foreground)",
            "stop all speech",
            "say hungwin title Window",
            "say inner child Window",
        ];
        assert_eq!(rig.answer(Peer::Listener, title), said);

        let mut did = focuses(&mut rig, 4, 9);
        did.push(hears(
            &mut rig,
            4,
            9,
            &[],
            ReaderCrossingWalkEnd::Before(met),
        ));
        did.push(finds(&mut rig, 4, 9));
        let mut lines = vec![
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
        ];
        lines.extend(dropped);
        lines.push("say c4");
        assert_eq!(did, lines, "{met}");
    }
}

/// A second read that finds the same hung window, as a menu's end makes while
/// the first one's words are still being said, says the focus and drops none of
/// them: NVDA finds the focus equal to the one said (`isLastFocusObj`,
/// `eventHandler.py` 229 to 232).
#[test]
fn a_second_read_of_a_hung_window_keeps_the_words_of_the_first() {
    let mut rig = menu_ended();
    let reads = |rig: &mut Rig| {
        assert_eq!(rig.pass(FAKE), [READS]);
        let hung = FocusWindowRead::Hung(WindowHandle::of::<9>());
        assert_eq!(answered(rig, hung), ["ask Listener Read"]);
        let did = rig.answer(Peer::Listener, plain_candidate(9, "Hung"));
        assert_eq!(did, ["ask Listener Read Ancestors"]);
        rig.answer(Peer::Listener, plain_read(9, "Hung", "hungwin title"))
    };
    let said = [
        "work FocusWindow(Foreground)",
        "stop all speech",
        "say hungwin title Window",
    ];
    assert_eq!(reads(&mut rig), said);
    // The words of the focus before, which that stop cut.
    crate::tests::stale_speech::ends(&mut rig, 1).nothing();
    let end = crate::tests::drain::win(
        EventKind::MenuEnd,
        crate::tests::drain::ids(9, objid::CLIENT, 0),
    );
    assert_eq!(rig.heard_pumped(end), [crate::tests::drain::reads(&[9])]);
    crate::tests::drain::accepts(&mut rig, &[9]).nothing();
    assert_eq!(rig.decided(), ["faked"]);
    assert_eq!(reads(&mut rig), ["say hungwin title Window"]);
}
