//! The shared body of Core's effects over an outside that notes what it is
//! asked, in order.

use verbatim_core::{Acceptance, Effect, Input, LaunchTicket, Reducer, ToChild, probe, sim};
use verbatim_model::stroke::Stroke;
use verbatim_protocol::peer::fixtures::request;
use verbatim_protocol::peer::message::{Cancel, CancelReason, Handled, HeldView, ToListener};
use verbatim_protocol::peer::{PeerGeneration, Time};
use verbatim_recording::recorder::testing::by;
use verbatim_windows_calls::json::MAX_BODY_BYTES;

use super::apply;
use crate::ExitRead;
use crate::items::tests::{Noting, WINDOW, reducer};

/// An outside with nothing exiting, no window hung and each pipe open.
fn noting() -> Noting {
    Noting::new(ExitRead::Code(0), false)
}

/// What applying `effect` gives at once, and what was asked for it, without
/// the note of its trace, which comes first.
fn applied(outside: &mut Noting, effect: Effect) -> (Vec<Input>, Vec<String>) {
    let mut inline = Vec::new();
    apply(outside, effect, Time(1), &by(), &mut inline).expect("Core goes on");
    let mut seen = outside.seen();
    let trace = seen.remove(0);
    assert!(trace.starts_with("effect of"), "{trace}");
    (inline, seen)
}

/// A ping, of a request on a window, then its pipe's close.
fn ping() -> Vec<Effect> {
    let open = LaunchTicket::fixture(PeerGeneration(request(1))).launched(|_| {});
    let ping = ToChild::Unassigned(verbatim_protocol::peer::fixtures::ping(5));
    let mut effects = Vec::new();
    open.send(&mut effects, ping, Some(WINDOW));
    effects.push(Effect::ClosePipe(open));
    effects
}

/// A message that does not encode, being longer than a frame may be, is a
/// defect and is never written, so it takes no place on the pipe.
#[test]
fn a_message_that_does_not_encode_is_not_written() {
    let (inline, seen) = applied(&mut noting(), too_long_for_a_frame());
    assert!(inline.is_empty(), "{inline:?}");
    let [unencodable] = seen.as_slice() else {
        panic!("{seen:?}");
    };
    assert!(unencodable.contains("Unencodable"), "{unencodable}");
}

/// A cancel of more requests than a frame has room to name.
fn too_long_for_a_frame() -> Effect {
    let each = (request(u64::MAX), CancelReason::ForegroundStop);
    let named = serde_json::to_vec(&each).expect("JSON").len();
    let cancel = ToChild::Listener(ToListener::Cancel(Cancel {
        cancelled: vec![each; MAX_BODY_BYTES / named],
        held: HeldView {
            handled: Handled::NoneYet,
            ids: std::collections::BTreeSet::new(),
        },
    }));
    let open = LaunchTicket::fixture(PeerGeneration(request(1))).launched(|_| {});
    let mut effects = Vec::new();
    open.send(&mut effects, cancel, None);
    effects.swap_remove(0)
}

/// A request is written unless its window is hung, and the refusal is an
/// input at once.
#[test]
fn a_request_to_a_hung_window_is_refused_unwritten() {
    for hung in [false, true] {
        let mut outside = noting().hung(hung);
        let (inline, seen) = applied(&mut outside, ping().swap_remove(0));
        if hung {
            assert!(
                matches!(inline.as_slice(), [Input::RefusedHung(number)] if *number == request(5)),
                "{inline:?}"
            );
            assert_eq!(seen, Vec::<String>::new());
        } else {
            assert!(inline.is_empty(), "{inline:?}");
            assert_eq!(seen, ["write"]);
        }
    }
}

/// A message to a child with no open pipe, and a close of it, are defects.
#[test]
fn a_child_with_no_open_pipe_takes_nothing() {
    let mut outside = noting();
    outside.open = false;
    let seen: Vec<String> = ping()
        .into_iter()
        .flat_map(|effect| applied(&mut outside, effect).1)
        .collect();
    assert_eq!(
        seen,
        [
            "write",
            "Unwritten(PeerGeneration(RequestNumber(1)))",
            "close",
            "NoOpenPipe(PeerGeneration(RequestNumber(1)))",
        ]
    );
}

/// Core's readiness is told, then its harness's event is set when it names
/// one.
#[test]
fn readiness_sets_the_event_its_harness_names() {
    let mut outside = noting();
    assert_eq!(applied(&mut outside, Effect::Ready).1, ["Ready"]);
    outside.ready = Some("ready-1".into());
    let (_, seen) = applied(&mut outside, Effect::Ready);
    assert_eq!(seen.len(), 3, "{seen:?}");
    assert_eq!(seen[..2], ["Ready", "set ready-1"]);
    assert!(seen[2].starts_with("ReadySet("), "{seen:?}");
}

/// The keys of an effect reach Windows, each of them, and what Windows took of them
/// is told: a caret key lost here leaves the caret where it was, and a stroke lost at
/// the exit leaves its key down.
#[test]
fn keys_are_sent_and_released_and_told() {
    let mut outside = noting();
    let (_, [key, ..]) = sim::unsent_keys(Time(1));
    assert_eq!(
        applied(&mut outside, Effect::SendKeys(vec![key])).1,
        ["send 1", "KeysSent(All(1))"]
    );
    let stroke = |vk| Stroke {
        vk,
        scan_code: 0,
        extended: false,
        sequence: 1,
    };
    let strokes = vec![stroke(0x10), stroke(0x11)];
    assert_eq!(
        applied(&mut outside, Effect::ReleaseAtExit(strokes)).1,
        ["release 2", "KeysReleased { named: 2, released: All(1) }"]
    );
}

/// Local work is answered at once.
#[test]
fn work_is_answered_at_once() {
    let reads = probe::Job::new("reads", |mut cx| async move {
        let _ = cx.blocking(Acceptance(Vec::new())).await;
        Ok(())
    });
    let effects = Reducer::step(&mut reducer(), Input::Probe(reads), Time(0));
    let work = effects
        .into_effects()
        .into_iter()
        .find(|effect| matches!(effect, Effect::Work(_)))
        .expect("the job asks for its work");
    let (inline, seen) = applied(&mut noting(), work);
    assert!(
        matches!(inline.as_slice(), [Input::Worked(_)]),
        "{inline:?}"
    );
    assert_eq!(seen, [""; 0]);
}
