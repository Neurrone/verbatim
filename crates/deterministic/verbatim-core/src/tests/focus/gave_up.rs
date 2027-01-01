//! A proposed focus that gave up, by each way that one joins.

use verbatim_protocol::peer::batch::Done;
use verbatim_protocol::peer::{EventKind, Outcome};

use crate::Peer;
use crate::machinery::commands_and_events::pump::PUMP_MAX_DELAY;
use crate::tests::APP;
use crate::tests::drain::{FRONT, accepts, front_is, reads, win};
use crate::tests::inputs::{checked_with, focus_tell, focuses};
use crate::tests::msaa::{MSAA_READ, answers, candidate, client, drawn, msaa_focus};
use crate::tests::rig::Rig;
use crate::tests::startup;

const EVENT_READ: &str = "ask Listener Read Ancestors";

/// The object of the window in front is accepted and read, and its focus job asks for it
/// with its ancestors.
#[track_caller]
fn front_drawn(rig: &mut Rig, number: u64) {
    assert_eq!(accepts(rig, &[FRONT.window.get()]), ["ask 40 Read"]);
    let read = vec![Done::Read(candidate(number, FRONT, true))];
    assert_eq!(answers(rig, read), [MSAA_READ]);
}

/// A focus of each kind whose program does not answer the read of its job is said by
/// nothing, so the same one told again is read, though nothing else came between: a UI
/// Automation focus, an MSAA control that is no item of a list, the object with the
/// focus that Core found itself, and the object of a foreground.
#[test]
fn a_focus_of_each_kind_that_gave_up_is_read_when_told_again() {
    let msaa = |rig: &mut Rig, number| {
        assert_eq!(msaa_focus(rig, client(0), "Edit"), ["ask 40 Read"]);
        drawn(rig, number, client(0));
    };
    let gives_up = |rig: &mut Rig, peer: Peer| {
        rig.answer(peer, Outcome::NotResponding).nothing();
        let gave_up = "gave up focus after waiting: GaveUp(Unanswered(NotResponding))";
        assert_eq!(rig.decided(), [gave_up]);
    };

    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(focuses(&mut rig, 1, 1), [EVENT_READ]);
    gives_up(&mut rig, Peer::Listener);
    let still = checked_with(vec![(1, Ok(true))], None);
    assert_eq!(rig.heard(focus_tell(1, 1, Some(still))), [EVENT_READ]);

    let mut rig = Rig::listening_with(&[APP]);
    msaa(&mut rig, 20);
    gives_up(&mut rig, APP.into());
    msaa(&mut rig, 21);

    let mut rig = startup::reading("Edit");
    drawn(&mut rig, 20, client(0));
    gives_up(&mut rig, APP.into());
    msaa(&mut rig, 21);

    let mut rig = Rig::listening_with(&[APP]);
    let front = FRONT.window.get();
    rig.heard(win(EventKind::Foreground, FRONT)).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), ["work ForegroundWindow"]);
    assert_eq!(front_is(&mut rig, front), [reads(&[front])]);
    front_drawn(&mut rig, 20);
    // The limiter gives a foreground two places.
    assert_eq!(rig.decided(), ["skipped"]);
    gives_up(&mut rig, APP.into());
    let again = rig.heard(win(EventKind::MsaaFocus, FRONT));
    assert_eq!(again, [reads(&[front])]);
    front_drawn(&mut rig, 21);
}
