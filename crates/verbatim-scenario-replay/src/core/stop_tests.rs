//! What stops a replayed Core where its recording does not hold what its
//! shell read, and what a turn does with an item that names it.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::convert::Infallible;
use std::num::{NonZeroU32, NonZeroU64};
use std::rc::Rc;

use verbatim_config::Settings;
use verbatim_core_rewrite::{Integrity, Reducer};
use verbatim_model::stroke::{SentTransition, Stroke};
use verbatim_model::{Pid, ReaderSettings};
use verbatim_protocol::peer::{PeerGeneration, ProcessRun, RequestNumber, Time};
use verbatim_recording::ids::{LogId, ReaderRole};
use verbatim_recording::line::Kind;
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::Recorder;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_windows_calls::api::{Injected, Signalled, TestFault};
use verbatim_windows_calls::utf16::Utf16;

use super::replaying::Child;
use super::{Core, From, Started, State};
use crate::judge::Judge;
use crate::recording::Process;
use crate::world::World;

const CORE: LogId = LogId::Core {
    pid: NonZeroU32::MIN,
    generation: NonZeroU32::MIN,
};

pub(super) const GENERATION: PeerGeneration = PeerGeneration(RequestNumber(NonZeroU64::MIN));

pub(super) const CHILD: LogId = LogId::Reader {
    role: ReaderRole::Outpost,
    pid: NonZeroU32::MIN,
    generation: NonZeroU32::MIN,
    peer: NonZeroU64::MIN,
};

/// A running Core over the lines `write` wrote on its thread, with one
/// launched child, and its judge.
pub(super) fn running(write: impl FnOnce(&'static Recorder)) -> (Core, Rc<RefCell<Judge>>) {
    let memory = Memory::start(CORE).unwrap();
    write(memory.recorder);
    let process = Process::of(memory.log().unwrap());
    let thread = *process.threads.keys().next().unwrap();
    let judge = Rc::new(RefCell::new(Judge::default()));
    let world = Rc::new(RefCell::new(World::new(
        Rc::new(process),
        Rc::clone(&judge),
    )));
    let started = Started {
        settings: Settings::default(),
        ignored: Vec::new(),
        ready: None,
        frequency: NonZeroU64::MIN,
    };
    let from = (From::Start, false, BTreeMap::new());
    let mut core = Core::new((CORE, thread), world, started, from).unwrap();
    core.shell.children.insert(GENERATION, Child::new(CHILD));
    core.state = State::Running(Box::new(Reducer::new(
        Time(0),
        &ReaderSettings::default(),
        ProcessRun {
            pid: Pid::of::<7>(),
            created: 1,
        },
        NonZeroU32::MIN,
        Integrity::Unreadable,
    )));
    (core, judge)
}

/// Runs the turn of the last `take` line of the log.
fn wake(core: &mut Core) {
    let take = {
        let world = core.world().borrow();
        let lines = &world.process().lines;
        lines
            .iter()
            .rposition(|line| matches!(line.kind, Kind::Take(_)))
            .unwrap()
    };
    core.woken(take, &mut BTreeMap::new());
}

/// Writes `item` handed on and taken.
fn taken(recorder: &Recorder, item: serde_json::Value) {
    let sent = recorder.send(item);
    recorder.take(sent);
}

/// A child's exit whose code the recording does not hold stops Core there:
/// the read's miss is listed once, and nothing is stepped on it.
#[test]
fn an_exit_whose_code_the_recording_lacks_stops_core() {
    let (mut core, judge) = running(|recorder| {
        taken(recorder, serde_json::json!({ "Exited": 1 }));
    });
    wake(&mut core);
    assert!(matches!(core.state, State::Missed(_)), "{:?}", core.state);
    assert_eq!(
        judge.borrow().misses.len(),
        1,
        "{:?}",
        judge.borrow().misses
    );
}

/// A menu's post the recording does not hold stops Core there.
#[test]
fn a_menu_the_recording_lacks_stops_core() {
    let (mut core, judge) = running(|recorder| {
        taken(recorder, serde_json::json!({ "Control": "OpenMenu" }));
    });
    wake(&mut core);
    assert!(matches!(core.state, State::Missed(_)), "{:?}", core.state);
    let judge = judge.borrow();
    assert!(
        matches!(judge.misses.as_slice(), [miss] if miss.contains("Pointer")),
        "{:?}",
        judge.misses
    );
}

/// A fault acted by Core's shell whose recorded call has no answer ended
/// Core there: the replayed Core ends with nothing listed, and what its end
/// drops is no output of its. One that returned, such as a panic asked of
/// another thread, ends nothing.
#[test]
fn a_fault_ends_core_where_its_call_has_no_answer() {
    for (returns, fault) in [(false, TestFault::Hang), (true, TestFault::Crash)] {
        let (mut core, judge) = running(|recorder| {
            taken(
                recorder,
                serde_json::json!({ "Control": { "InjectFault": fault } }),
            );
            fault_line(recorder, fault, returns);
        });
        wake(&mut core);
        assert_eq!(core.reducer().is_some(), returns, "{:?}", core.state);
        let judge = judge.borrow();
        assert_eq!(judge.misses, Vec::<String>::new());
        assert_eq!(judge.departures, Vec::<String>::new());
    }
}

/// Writes the `call` line of `fault`, and its answer when it `returns`.
fn fault_line(recorder: &'static Recorder, fault: TestFault, returns: bool) {
    use verbatim_windows_calls::api::{Recorded, ShellApi as _};
    let mut acts = Recorded::new(FaultActs { returns }, recorder);
    let acted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| acts.fault(&fault)));
    assert_eq!(acted.is_ok(), returns);
}

/// Acts a fault by returning, or by a panic in place of the process's end.
struct FaultActs {
    returns: bool,
}

impl verbatim_windows_calls::api::Objects for FaultActs {
    type Element = Infallible;
    type Range = Infallible;
    type Object = Infallible;
    type Ia2 = Infallible;
    type Process = Infallible;
    type Request = Infallible;
    type Walker = Infallible;
    type Condition = Infallible;
    type Pattern = Infallible;
    type Ending = Infallible;
    type Blob = Vec<u8>;
    type Miss = Infallible;
}

impl verbatim_windows_calls::api::ShellApi for FaultActs {
    fn ready(&mut self, _: &Utf16) -> Result<Signalled, Infallible> {
        unreachable!("a fault alone is acted")
    }

    fn fault(&mut self, fault: &TestFault) -> Result<(), Infallible> {
        assert!(self.returns, "{fault:?} ends the process");
        Ok(())
    }

    fn send_keys(&mut self, _: &Vec<SentTransition>) -> Result<Injected, Infallible> {
        unreachable!("a fault alone is acted")
    }

    fn release_at_exit(&mut self, _: &Vec<Stroke>) -> Result<Injected, Infallible> {
        unreachable!("a fault alone is acted")
    }
}
