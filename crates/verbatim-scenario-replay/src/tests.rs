//! The replay's whole-recording checks.

use std::num::{NonZeroU32, NonZeroU64};
use std::rc::Rc;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::recorder::{Carrier, Parts as _, carrier};

use verbatim_recording::ids::{Dir, LogId, PipeId, PipePlace, ReaderRole};
use verbatim_recording::line::{Gap, Kind, Line};
use verbatim_recording::memory::Memory;

use super::{Unread, as_read, in_flight_at_cut, lost, never_read};
use crate::judge::Judge;
use crate::recording::Process;

/// A process whose log a recorder wrote one clock read into.
fn written() -> Process {
    let memory = Memory::start(LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    })
    .unwrap();
    memory.recorder.clock(5);
    Process::of(memory.log().unwrap())
}

/// A log that lost lines in a `gap` fails the scenario, and one that lost
/// none does not.
#[test]
fn a_gap_is_a_miss() {
    let whole = written();
    let mut judge = Judge::default();
    lost(&[Rc::new(whole)], &mut judge);
    assert!(judge.misses.is_empty(), "{:?}", judge.misses);

    let mut gapped = written();
    let last = gapped.lines.last().unwrap().clone();
    gapped.lines.push(Line {
        kind: Kind::Gap(Gap {
            lost: NonZeroU64::new(3).unwrap(),
        }),
        ..last
    });
    lost(&[Rc::new(gapped)], &mut judge);
    assert_eq!(judge.misses.len(), 1, "{:?}", judge.misses);
    assert!(
        judge.misses[0].contains("lost 3 lines"),
        "{:?}",
        judge.misses
    );
}

/// A message to Core on the pipe of the reader of process id `pid`, at
/// `place`.
fn unread(pid: u32, place: u32) -> Unread {
    Unread {
        process: 1,
        at: PipePlace {
            pipe: PipeId {
                child: LogId::Reader {
                    role: ReaderRole::Listener,
                    pid: NonZeroU32::new(pid).unwrap(),
                    generation: NonZeroU32::MIN,
                    peer: NonZeroU64::MIN,
                },
                dir: Dir::ToCore,
            },
            place: NonZeroU32::new(place).unwrap(),
        },
    }
}

/// A reader's message that Core never read is no departure when Core
/// closed the reader's pipe, as it does at its quit, dropping what it had
/// not read; one on a pipe Core never closed is a departure.
#[test]
fn a_message_core_never_read_departs_only_on_a_pipe_it_never_closed() {
    let closed = unread(7, 4);
    let open = unread(8, 2);
    let departed = never_read(vec![closed, open], |child| child == closed.at.pipe.child);
    assert_eq!(departed, [open]);
}

/// A replayed reader's message is taken as Core read it: where the
/// recording says the frame did not decode, as that failure, else as the
/// message.
#[test]
fn a_message_core_could_not_decode_is_taken_as_undecoded() {
    use verbatim_core_rewrite::Input;
    use verbatim_protocol::peer::{PeerGeneration, RequestNumber};
    let generation = PeerGeneration(RequestNumber(NonZeroU64::new(5).unwrap()));
    let frame = serde_json::json!({ "generation": 5, "undecoded": "\"not a note\"" });
    let taken = as_read(Some(frame), Input::Hooked);
    assert!(
        matches!(taken, Input::Undecoded(from) if from == generation),
        "{taken:?}"
    );
    let message = serde_json::json!({ "Process": null });
    let taken = as_read(Some(message), Input::Hooked);
    assert!(matches!(taken, Input::Hooked), "{taken:?}");
}

/// Core's log `core` with a `receive` of the message `at`.
fn received(mut core: Process, at: Unread) -> Process {
    use verbatim_recording::line::{Json, Receive};
    let last = core.lines.last().unwrap().clone();
    core.lines.push(Line {
        kind: Kind::Receive(Receive {
            at: at.at,
            item: Json::of(&serde_json::json!({})).unwrap(),
        }),
        ..last
    });
    core
}

/// A reader's message Core's log holds no `receive` of was in flight when
/// the log was cut at a dump's common window and Core read no later message
/// on its pipe; Core reads each pipe in order, so one it read past before
/// the cut departs, as does any a log that was not cut lacks.
#[test]
fn a_message_core_never_read_was_in_flight_only_past_its_last_receive_of_a_cut_core() {
    let message = unread(7, 2);
    let earlier = unread(7, 1);
    let later = unread(7, 3);
    let other = unread(8, 3);
    let mut core = received(received(written(), earlier), other);
    assert!(!in_flight_at_cut(&core, message.at), "never cut");
    core.cut = true;
    assert!(in_flight_at_cut(&core, message.at));
    let mut past = received(written(), later);
    past.cut = true;
    assert!(!in_flight_at_cut(&past, message.at), "read past");
}

/// A thread whose `thread` line a dump's window lost is named by the root
/// part's thread table, which holds every thread numbered before it.
#[test]
fn a_thread_whose_thread_line_was_lost_is_named_by_the_root_parts_table() {
    use verbatim_recording::line::{Apartment, Json, Origin};
    use verbatim_recording::recorder::{Checkpoints, Window};
    let id = LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    };
    let memory = Memory::windowed(id, Window::Bytes(NonZeroU64::new(400).unwrap())).unwrap();
    let recorder = memory.recorder;
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let _ = recorder.thread("worker", "worker", Apartment::None);
            recorder.clock(1);
        });
    });
    loop {
        match Carrier::<carrier::Part>::of(recorder).due() {
            Checkpoints::Counting(_) => recorder.clock(7),
            Checkpoints::Due(due) => {
                let state = Json::of(&serde_json::json!({})).unwrap();
                assert!(due.write(state, Vec::new()).is_some());
                break;
            }
            Checkpoints::Never => panic!("no checkpoint will be due"),
        }
    }
    let mut log = memory.log().unwrap();
    let lost = log
        .lines
        .iter()
        .position(|line| {
            matches!(&line.line.kind, Kind::Thread(start) if start.name.as_deref() == Some("worker"))
        })
        .unwrap();
    let Origin::Thread(worker) = log.lines[lost].line.th else {
        panic!("a thread's line");
    };
    log.lines.remove(lost);
    let process = Process::of(log);
    assert_eq!(process.threads[&worker].name.as_deref(), Some("worker"));
}
