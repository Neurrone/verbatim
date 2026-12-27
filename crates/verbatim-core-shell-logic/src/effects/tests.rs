//! The shared body of Core's effects over an outside that notes what it is
//! asked, in order.

use verbatim_core_rewrite::{Clipboard, Effect, Input, LaunchTicket, Reducer, ToChild, probe};
use verbatim_model::WindowHandle;
use verbatim_protocol::peer::fixtures::{TRACE, request};
use verbatim_protocol::peer::message::{
    Cancel, CancelReason, Handled, HeldView, ToListener, ToUnassignedOutpost,
};
use verbatim_protocol::peer::{PeerGeneration, Time};
use verbatim_recording::recorder::testing::by;
use verbatim_windows_calls::json::MAX_BODY_BYTES;

use super::apply;
use crate::ExitRead;
use crate::items::tests::{Noting, reducer};

/// An outside with nothing exiting, no window hung and each pipe open.
fn noting() -> Noting {
    Noting::new(ExitRead::Code(0), false)
}

/// What applying `effect` gives at once, and what was asked for it, without
/// the note of its trace, which comes first.
fn applied(outside: &mut Noting, effect: Effect) -> (Vec<Input>, Vec<String>) {
    let mut inline = Vec::new();
    apply(outside, effect, Time(1), None, &by(), &mut inline).expect("Core goes on");
    let mut seen = outside.seen();
    let trace = seen.remove(0);
    assert!(trace.starts_with("effect of"), "{trace}");
    (inline, seen)
}

/// A ping, of a request on a window, then its pipe's close.
fn ping() -> Vec<Effect> {
    let open = LaunchTicket::fixture(PeerGeneration(request(1))).launched(|_| {});
    let ping = ToChild::Unassigned(ToUnassignedOutpost::Ping {
        number: request(5),
        deadline: None,
        handled: Handled::NoneYet,
        trace: TRACE,
    });
    let mut effects = Vec::new();
    open.send(&mut effects, ping, Some(WindowHandle::of::<7>()));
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
        let mut outside = noting();
        outside.hung = hung;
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

/// What Windows took of the keys sent and released is told.
#[test]
fn keys_are_sent_and_released_and_told() {
    let mut outside = noting();
    assert_eq!(
        applied(&mut outside, Effect::SendKeys(Vec::new())).1,
        ["send 0", "KeysSent(All(1))"]
    );
    assert_eq!(
        applied(&mut outside, Effect::ReleaseAtExit(Vec::new())).1,
        ["release 0", "KeysReleased { named: 0, released: All(1) }"]
    );
}

/// Work of a kind the shell does not do yet is a defect, and is answered so.
#[test]
fn an_unbuilt_kind_of_work_is_a_defect() {
    let reads = probe::Job::new("reads", |mut cx| async move {
        let _ = cx.blocking(Clipboard::read()).await;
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
    assert_eq!(seen, ["UnbuiltWork(\"read the clipboard\")"]);
}
