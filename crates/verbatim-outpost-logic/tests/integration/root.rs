//! The outpost's root as its shell steps it: each frame decoded by the
//! outpost's stage, its program's run held at its assignment through the
//! process calls, and the end it gives when the run cannot be held.

use std::collections::BTreeSet;
use std::num::{NonZeroU32, NonZeroU64};
use std::sync::Arc;

use serde::Serialize;

use verbatim_outpost_logic::Stage;
use verbatim_outpost_logic::root::OutpostRoot;
use verbatim_protocol::peer::batch::Vitals;
use verbatim_protocol::peer::end::ReaderEnd;
use verbatim_protocol::peer::fixtures::{RUN, request, text};
use verbatim_protocol::peer::{
    Answer, AppName, Ask, Assignment, FromOutpost, Handled, HeldView, Outcome, OutpostAsk,
    OutpostResult, Position, Spent, Time, ToAssignedOutpost, ToUnassignedOutpost, WINDOW,
};
use verbatim_reader_rules::reader::Effect;
use verbatim_reader_rules::rig::Element;
use verbatim_reader_rules::saved::{NotQuiet, Quiets, Saves};
use verbatim_reader_rules::shell::{Root, ShellInput, Stop, Unstepped};
use verbatim_rule_types::RulesGeneration;
use verbatim_windows_calls::api::others::ProcessCall;
use verbatim_windows_calls::api::route::Route;
use verbatim_windows_calls::api::{Asked, At, Call, Replayed, ReplayedSink, Source, WinEventSink};
use verbatim_windows_calls::blob::Hash;
use verbatim_windows_calls::json::Json;
use verbatim_windows_calls::object::{ObjectId, ThreadNo};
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

/// The process the program's opening gives.
const OPENED: ObjectId = ObjectId {
    thread: ThreadNo(NonZeroU32::MIN),
    n: NonZeroU32::MIN,
};

/// It answers the process calls an outpost makes to hold its program's run.
impl Source for Program {
    fn answer(&mut self, call: &Call) -> Option<Json> {
        let Call::Process(call) = call else {
            panic!("an outpost's root asks of processes alone, not {call:?}")
        };
        let answer = match call {
            ProcessCall::Open { pid } => {
                assert_eq!(*pid, RUN.pid, "the outpost opens its program's process");
                Json::of(&self.opened.map(|()| OPENED))
            }
            ProcessCall::Created { .. } => Json::of(&Ok::<_, i32>(self.created)),
            ProcessCall::Image { .. } => Json::of(&self.image.map(Utf16::from)),
            ProcessCall::HasExited { .. } => Json::of(&Ok::<_, i32>(self.exited)),
            ProcessCall::ExitCode { .. } => panic!("an outpost reads no exit code"),
            ProcessCall::Integrity { .. } => panic!("an outpost reads no integrity level"),
        };
        Some(answer.unwrap())
    }

    fn unparsed(&mut self, call: &Call, error: &serde_json::Error) {
        panic!("{call:?}: {error}")
    }

    fn now(&mut self) -> Option<u64> {
        panic!("the turn gives the time")
    }

    fn began(&mut self) -> Option<u64> {
        panic!("the turn gives the time")
    }

    fn timer(&mut self, due: u64) -> bool {
        panic!("no timer, due at {due}");
    }

    fn due(&mut self, _: Option<u64>) -> bool {
        false
    }

    fn dropped(&mut self) -> Option<verbatim_windows_calls::api::Refusal> {
        None
    }

    fn hooked(&mut self, _: ObjectId, _: WinEventSink) {
        panic!("no hook")
    }

    fn handled(&mut self, _: ObjectId, _: ReplayedSink) {
        panic!("no handler")
    }

    fn registering(&mut self, asked: &Asked) -> Option<ObjectId> {
        panic!("no registration is asked for: {asked:?}");
    }

    fn handed(&self, route: Route, _: &str) -> Option<std::num::NonZeroU64> {
        panic!("the turn hands on, not this on {route:?}")
    }

    fn refused(&mut self) -> bool {
        panic!("no gate")
    }

    fn unwritten(&mut self, _: NonZeroU32) -> Option<std::io::Error> {
        panic!("no write to Core")
    }

    fn blob(&mut self, call: &Call, _: Hash) -> Option<Arc<[u8]>> {
        panic!("{call:?}: no blob")
    }
}

type Outpost = OutpostRoot<Element, Replayed<Program>>;

/// An outpost whose program answers as `program`.
fn outpost(program: Program) -> Outpost {
    Outpost::new(Replayed::new(program))
}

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
    frame(&ToUnassignedOutpost::Assign(Assignment {
        program: RUN,
        rules: verbatim_rule_types::WindowRules {
            generation: RulesGeneration::FIRST.next().expect("a second"),
            rules: Vec::new(),
        },
    }))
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
    let mut outpost = outpost(RUNNING);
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
        let mut outpost = outpost(program);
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

/// The outpost names its program by the image of the process it holds, as the
/// listener names one, so that both judge its windows by the same rules. One
/// whose image Windows does not give is held all the same, with no name.
#[test]
fn an_outposts_program_is_named_by_its_image() {
    let unread = Program {
        image: Err(ACCESS_DENIED),
        ..RUNNING
    };
    for (program, name) in [
        (RUNNING, AppName::of("notepad")),
        (unread, AppName::NotRead),
    ] {
        let mut outpost = outpost(program);
        outpost.start();
        assert_eq!(
            text(&outpost.message(&assign(), &mut At(NOW.0).turn()).unwrap()),
            "[]"
        );
        assert_eq!(outpost.outpost().stage(), Stage::Assigned);
        let held = text(outpost.outpost());
        assert!(held.contains(&format!("name: {name:?}")), "{held}");
    }
}

/// The outpost asks for no due, so a due its shell steps is the shell's
/// defect.
#[test]
fn a_due_is_the_shells_defect() {
    let mut outpost = outpost(RUNNING);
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
    type Saving = OutpostRoot<String, Replayed<Program>>;
    let mut outpost = Saving::new(Replayed::new(RUNNING));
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
    let held = text(outpost.outpost());
    assert!(held.contains("RulesGeneration(2)"), "its rules: {held}");
    let mut restored = Saving::restore(&saved, Replayed::new(RUNNING), |_| {}).unwrap();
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
