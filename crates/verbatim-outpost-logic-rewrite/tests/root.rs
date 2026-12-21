//! The outpost's root as its shell steps it: each frame decoded by the
//! outpost's stage, its program's run held at its assignment through the
//! process calls, and the end it gives when the run cannot be held.

// Test code may panic, index, cast and compute freely.
#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::panic_in_result_fn,
    clippy::unwrap_used
)]

use std::collections::BTreeSet;
use std::convert::Infallible;
use std::num::NonZeroU64;

use serde::Serialize;

use verbatim_model::Pid;
use verbatim_outpost_logic_rewrite::Stage;
use verbatim_outpost_logic_rewrite::root::OutpostRoot;
use verbatim_protocol::peer::batch::Vitals;
use verbatim_protocol::peer::end::ReaderEnd;
use verbatim_protocol::peer::fixtures::{RUN, request, text};
use verbatim_protocol::peer::{
    Answer, Ask, Assignment, FromOutpost, Handled, HeldView, Outcome, OutpostAsk, OutpostResult,
    Position, Spent, Time, ToAssignedOutpost, ToUnassignedOutpost, WINDOW,
};
use verbatim_reader_rules_rewrite::reader::Effect;
use verbatim_reader_rules_rewrite::rig::Element;
use verbatim_reader_rules_rewrite::saved::{NotQuiet, Quiets, Saves};
use verbatim_reader_rules_rewrite::shell::{Root, ShellInput, Stop, Unstepped};
use verbatim_windows_calls::api::At;
use verbatim_windows_calls::api::{Objects, ProcessApi};
use verbatim_windows_calls::utf16::Utf16;

/// `E_ACCESSDENIED`.
const ACCESS_DENIED: i32 = 0x8007_0005_u32.cast_signed();

/// The program's process as Windows answers its opening: its creation
/// time, whether it has exited and its image, or the opening's failure.
#[derive(Debug)]
struct Program {
    opened: Result<(), i32>,
    created: u64,
    exited: bool,
    image: Result<&'static str, i32>,
}

/// The program [`RUN`] names, running.
const RUNNING: Program = Program {
    opened: Ok(()),
    created: RUN.created,
    exited: false,
    image: Ok(r"C:\Windows\notepad.exe"),
};

impl Objects for Program {
    type Element = Infallible;
    type Range = Infallible;
    type Object = Infallible;
    type Ia2 = Infallible;
    type Process = Pid;
    type Request = Infallible;
    type Walker = Infallible;
    type Condition = Infallible;
    type Pattern = Infallible;
    type Ending = Infallible;
    type Blob = Vec<u8>;
    type Miss = Infallible;
}

impl ProcessApi for Program {
    fn open(&mut self, pid: &Pid) -> Result<Result<Pid, i32>, Infallible> {
        assert_eq!(*pid, RUN.pid, "the outpost opens its program's process");
        Ok(self.opened.map(|()| *pid))
    }

    fn exit_code(&mut self, _: &Pid) -> Result<Result<u32, i32>, Infallible> {
        panic!("an outpost reads no exit code")
    }

    fn created(&mut self, _: &Pid) -> Result<Result<u64, i32>, Infallible> {
        Ok(Ok(self.created))
    }

    fn image(&mut self, _: &Pid) -> Result<Result<Utf16, i32>, Infallible> {
        Ok(self.image.map(Utf16::from))
    }

    fn has_exited(&mut self, _: &Pid) -> Result<Result<bool, i32>, Infallible> {
        Ok(Ok(self.exited))
    }

    fn integrity(&mut self, _: &Pid) -> Result<Option<u32>, Infallible> {
        panic!("an outpost reads no integrity level")
    }
}

type Outpost = OutpostRoot<Element, Program>;

/// A frame's body: the message as JSON, as Core writes it.
fn frame<M: Serialize>(message: &M) -> Vec<u8> {
    serde_json::to_vec(message).unwrap()
}

fn ping(number: u64) -> Vec<u8> {
    frame(&ToUnassignedOutpost::Ping {
        trace: verbatim_protocol::peer::fixtures::TRACE,
        number: request(number),
        deadline: None,
        handled: Handled::NoneYet,
    })
}

fn assign() -> Vec<u8> {
    frame(&ToUnassignedOutpost::Assign(Assignment { program: RUN }))
}

fn asked(number: u64) -> Vec<u8> {
    frame(&ToAssignedOutpost::Ask(Ask {
        trace: verbatim_protocol::peer::fixtures::TRACE,
        number: request(number),
        deadline: None,
        held: HeldView {
            handled: Handled::NoneYet,
            ids: BTreeSet::new(),
        },
        ask: OutpostAsk::Ping,
    }))
}

/// A `Ping`'s answer, `number`.
fn pong(number: u64) -> String {
    let answer = FromOutpost::Answer(Answer {
        number: request(number),
        outcome: Outcome::Result(OutpostResult::Pong(Vitals { abandoned: 0 })),
        spent: Spent::NoWorker,
    });
    text(&[Effect::<Element, FromOutpost>::Send(answer)])
}

const NOW: Time = Time(1_000);

/// Before its program the outpost decodes only what an unassigned outpost
/// takes, and after its assignment, which holds the program's run, only
/// what an assigned one takes.
#[test]
fn each_frame_is_decoded_by_the_outposts_stage() {
    let mut outpost = Outpost::new(RUNNING);
    assert_eq!(text(&outpost.start()), "[Start(WorkerId(0))]");
    assert_eq!(outpost.next_due(), None);
    let early = outpost.message(&asked(1), &mut At(NOW.0).turn());
    assert!(matches!(early, Err(Stop::Undecoded(_))), "{early:?}");
    assert_eq!(
        text(&outpost.message(&ping(2), &mut At(NOW.0).turn()).unwrap()),
        pong(2)
    );
    assert_eq!(
        text(&outpost.message(&assign(), &mut At(NOW.0).turn()).unwrap()),
        "[]"
    );
    assert_eq!(outpost.outpost().stage(), Stage::Assigned);
    let again = outpost.message(&assign(), &mut At(NOW.0).turn());
    assert!(matches!(again, Err(Stop::Undecoded(_))), "{again:?}");
    assert_eq!(
        text(&outpost.message(&asked(3), &mut At(NOW.0).turn()).unwrap()),
        pong(3)
    );
}

/// An assignment whose run has ended ends the outpost as its program
/// gone; one Windows will not open ends it as a start that failed.
#[test]
fn an_assignment_whose_run_cannot_be_held_ends_the_outpost() {
    let end = |program: Program| {
        let mut outpost = Outpost::new(program);
        outpost.start();
        match outpost.message(&assign(), &mut At(NOW.0).turn()) {
            Err(Stop::Ends(end)) => end,
            other => panic!("{other:?}"),
        }
    };
    let exited = Program {
        exited: true,
        ..RUNNING
    };
    assert_eq!(end(exited), ReaderEnd::ProgramGone);
    let reused = Program {
        created: RUN.created + 1,
        ..RUNNING
    };
    assert_eq!(end(reused), ReaderEnd::ProgramGone);
    let denied = Program {
        opened: Err(ACCESS_DENIED),
        ..RUNNING
    };
    assert_eq!(end(denied), ReaderEnd::StartFailed);
}

/// A program whose image Windows does not give is held all the same: its
/// name is the log's alone.
#[test]
fn a_program_whose_image_is_not_read_is_held() {
    let mut outpost = Outpost::new(Program {
        image: Err(ACCESS_DENIED),
        ..RUNNING
    });
    outpost.start();
    assert_eq!(
        text(&outpost.message(&assign(), &mut At(NOW.0).turn()).unwrap()),
        "[]"
    );
    assert_eq!(outpost.outpost().stage(), Stage::Assigned);
}

/// The outpost asks for no due, so a due its shell steps is the shell's
/// defect.
#[test]
fn a_due_is_the_shells_defect() {
    let mut outpost = Outpost::new(RUNNING);
    outpost.start();
    let due = outpost.step(ShellInput::Due, &mut At(NOW.0).turn());
    assert!(
        matches!(due, Err(Unstepped::Ends(ReaderEnd::Defect))),
        "{due:?}"
    );
}

/// A quiet outpost's part, its program's run held and more answers than
/// the window over what Core has stepped waiting in its outbox, restores
/// to a root that saves to the same bytes and goes on alike: Core's step of
/// the answers before them lets the rest go.
#[test]
fn a_quiet_outposts_part_restores_and_goes_on_alike() {
    type Saving = OutpostRoot<String, Program>;
    let mut outpost = Saving::new(RUNNING);
    // Its worker's start waits to be taken.
    assert_eq!(outpost.quiet().err(), Some(NotQuiet::Effects));
    outpost.start();
    outpost.message(&assign(), &mut At(NOW.0).turn()).unwrap();
    for number in 1..=WINDOW + 3 {
        outpost
            .message(&asked(number), &mut At(NOW.0).turn())
            .unwrap();
    }
    let saved = outpost.saved().unwrap().unwrap();
    let mut restored = Saving::restore(&saved, RUNNING, |_| {}).unwrap();
    assert_eq!(restored.saved().unwrap().unwrap(), saved);
    assert_eq!(text(restored.outpost()), text(outpost.outpost()));
    let handled = frame(&ToAssignedOutpost::HeldView(HeldView {
        handled: Handled::Through(Position(NonZeroU64::new(WINDOW).unwrap())),
        ids: BTreeSet::new(),
    }));
    let went = text(&outpost.message(&handled, &mut At(NOW.0).turn()).unwrap());
    assert_eq!(went.matches("Pong").count(), 3, "{went}");
    assert_eq!(
        text(&restored.message(&handled, &mut At(NOW.0).turn()).unwrap()),
        went
    );
}
