//! The table of deliveries, made from logs a recorder wrote.

use std::num::{NonZeroU32, NonZeroU64};
use std::rc::Rc;
use verbatim_windows_calls::api::route::Route;

use verbatim_recording::ids::{Dir, LogId, PipeId, PipePlace, ReaderRole};
use verbatim_recording::line::Kind;
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::testing::TestLines as _;

use super::{At, Deliveries};
use crate::delivery::{Delivery, Why};
use crate::recording::Process;

const CORE: LogId = LogId::Core {
    pid: NonZeroU32::MIN,
    generation: NonZeroU32::MIN,
};

/// The listener of process id `pid`, of peer generation 1.
fn reader(pid: u32) -> LogId {
    LogId::Reader {
        role: ReaderRole::Listener,
        pid: NonZeroU32::new(pid).unwrap(),
        generation: NonZeroU32::MIN,
        peer: NonZeroU64::MIN,
    }
}

/// The place `place` on the pipe of the reader of process id `pid`, `dir`
/// its direction.
fn at(pid: u32, dir: Dir, place: u32) -> PipePlace {
    PipePlace {
        pipe: PipeId {
            child: reader(pid),
            dir,
        },
        place: NonZeroU32::new(place).unwrap(),
    }
}

/// The log of `id`, which `write` writes after one clock read.
fn log(id: LogId, write: impl FnOnce(&Memory)) -> Rc<Process> {
    let memory = Memory::start(id).unwrap();
    memory.recorder.clock(5);
    write(&memory);
    Rc::new(Process::of(memory.log().unwrap()))
}

/// What becomes of the message at `at` in `processes`, every line in a turn
/// the replay runs.
fn delivered(processes: &[Rc<Process>], at: PipePlace) -> Option<Delivery> {
    Deliveries::of_part(processes, |_, _| true).of(At::Pipe(at))
}

/// A reader's message that Core read past on its pipe, which it reads in
/// order, is broken; one it read none after is in flight as the logs end.
#[test]
fn core_read_past_a_message_only_where_it_read_a_later_one_of_its_pipe() {
    let sent = at(7, Dir::ToCore, 2);
    let reader = log(reader(7), |memory| memory.recorder.pipe_send(sent));
    let other = at(8, Dir::ToCore, 3);
    let core = log(CORE, |memory| {
        memory.recorder.receive(at(7, Dir::ToCore, 1), ());
        memory.recorder.receive(other, ());
    });
    let in_flight = delivered(&[Rc::clone(&core), Rc::clone(&reader)], sent);
    assert_eq!(in_flight, Some(Delivery::InFlight));
    let past = log(CORE, |memory| {
        let read = memory.recorder.receive(at(7, Dir::ToCore, 3), ());
        memory.recorder.take(read);
    });
    let skipped = delivered(&[past, reader], sent);
    assert_eq!(skipped, Some(Delivery::Broken(Why::Skipped)));
}

/// Core's message on a pipe Core closed first, as it took the child's exit,
/// is never taken, and nothing lists it; with no close, its reader's read of
/// a later one breaks it.
#[test]
fn a_message_on_a_pipe_core_closed_first_is_never_taken() {
    let sent = at(7, Dir::ToChild, 1);
    let later = |memory: &Memory| {
        memory.recorder.receive(at(7, Dir::ToChild, 2), ());
    };
    let closed = log(CORE, |memory| {
        memory.recorder.pipe_send(sent);
        memory
            .recorder
            .send(Route::CoreInbox, serde_json::json!({ "Unwaited": 1 }));
    });
    let unread = log(reader(7), |_| {});
    let never = delivered(&[closed, Rc::clone(&unread)], sent);
    assert_eq!(never, Some(Delivery::NeverTaken(Why::PipeClosed)));
    assert!(!never.unwrap().missed());
    let open = log(CORE, |memory| memory.recorder.pipe_send(sent));
    let skipped = delivered(&[open, log(reader(7), later)], sent);
    assert_eq!(skipped, Some(Delivery::Broken(Why::Skipped)));
}

/// A reader's read of Core's message that no line of Core's whole log holds
/// is broken; where Core's log ends before the read, as a dump's earlier
/// copy of it does, the read is delivered from its recorded content.
#[test]
fn a_read_of_a_message_cores_whole_log_never_sent_is_broken() {
    let sent = at(7, Dir::ToChild, 1);
    let core = log(CORE, |_| {});
    let read = log(reader(7), |memory| {
        memory.recorder.clock(9);
        memory.recorder.receive(sent, ());
    });
    let recorded = delivered(&[Rc::clone(&core), Rc::clone(&read)], sent);
    assert_eq!(recorded, Some(Delivery::Recorded), "Core's log ends first");
    let whole = log(CORE, |memory| {
        memory.recorder.clock(1);
        memory.recorder.clock(1_000_000_000);
    });
    let broken = delivered(&[whole, read], sent);
    assert_eq!(broken, Some(Delivery::Broken(Why::TakenUnsent)));
}

/// Core's pipe thread reads a reader's messages before Core's thread takes
/// them: one read and never taken is in flight as the logs end, or never
/// taken on a pipe Core closed; only Core's thread's take of a later place
/// reads past it.
#[test]
fn a_message_cores_pipe_thread_read_and_its_thread_never_took_is_not_skipped() {
    let first = at(7, Dir::ToCore, 1);
    let second = at(7, Dir::ToCore, 2);
    let reader = log(reader(7), |memory| {
        memory.recorder.pipe_send(first);
        memory.recorder.pipe_send(second);
    });
    for (closes, expected) in [
        (false, Delivery::InFlight),
        (true, Delivery::NeverTaken(Why::PipeClosed)),
    ] {
        let core = log(CORE, |memory| {
            let _ = memory.recorder.receive(first, ());
            let _ = memory.recorder.receive(second, ());
            if closes {
                let _ = memory
                    .recorder
                    .send(Route::CoreInbox, serde_json::json!({ "Unwaited": 1 }));
            }
        });
        for place in [first, second] {
            let got = delivered(&[Rc::clone(&core), Rc::clone(&reader)], place);
            assert_eq!(got, Some(expected), "{place:?}, closed {closes}");
        }
    }
    let past = log(CORE, |memory| {
        let _ = memory.recorder.receive(first, ());
        let read = memory.recorder.receive(second, ());
        memory.recorder.take(read);
    });
    let skipped = delivered(&[past, reader], first);
    assert_eq!(skipped, Some(Delivery::Broken(Why::Skipped)));
}

/// The log of `id` that `write` writes, its ring wrapped just before its
/// first `send`: the loader numbers the lines from it on past numbers the
/// ring overwrote.
fn wrapped(id: LogId, write: impl FnOnce(&Memory)) -> Rc<Process> {
    let memory = Memory::start(id).unwrap();
    memory.recorder.clock(5);
    write(&memory);
    let mut whole = memory.log().unwrap();
    let first = whole
        .lines
        .iter()
        .position(|numbered| matches!(numbered.line.kind, Kind::Send(_)));
    for numbered in whole.lines.iter_mut().skip(first.unwrap()) {
        numbered.n = numbered.n.checked_add(100).unwrap();
    }
    Rc::new(Process::of(whole))
}

/// A message Core took whose `send` the reader's wrapped ring lacks is
/// lost only where the ring may have begun after it was sent: a ring that
/// holds the send of an earlier place on its pipe began before it, so its
/// send is absent and its taking broken.
#[test]
fn a_send_a_wrapped_ring_lacks_is_lost_only_if_the_ring_began_after_it() {
    let earlier = at(7, Dir::ToCore, 1);
    let lacked = at(7, Dir::ToCore, 2);
    let later = at(7, Dir::ToCore, 3);
    let core = log(CORE, |memory| {
        memory.recorder.clock(9);
        let read = memory.recorder.receive(lacked, ());
        memory.recorder.take(read);
    });
    let ring = |sent: PipePlace| {
        wrapped(reader(7), |memory| {
            memory.recorder.pipe_send(sent);
            // Its log goes on past Core's take, each line a step of the clock.
            for _ in 0..4 {
                memory.recorder.clock(1);
            }
        })
    };
    let after = delivered(&[Rc::clone(&core), ring(earlier)], lacked);
    assert_eq!(after, Some(Delivery::Broken(Why::TakenUnsent)));
    let before = delivered(&[core, ring(later)], lacked);
    assert_eq!(before, Some(Delivery::Recorded));
}
