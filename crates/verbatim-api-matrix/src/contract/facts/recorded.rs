//! A text read by remote programs, recorded and taken back: the replay finds
//! each run, and the elements and ranges in its answer, by what the reader asks.

use std::cell::RefCell;
use std::num::{NonZeroU32, NonZeroU64};
use std::rc::Rc;

use verbatim_live::reader::platform;
use verbatim_live::reader::worker::Lease;
use verbatim_protocol::peer::FromOutpost;
use verbatim_protocol::peer::batch::{Op, Subject};
use verbatim_protocol::peer::fixtures::{TRACE, request};
use verbatim_protocol::peer::walk::StepMove;
use verbatim_reader_rules::arena::Names;
use verbatim_reader_rules::crew::WorkerId;
use verbatim_reader_rules::platform::{Apis, Platform, ReadsBy, ReplayMayBlock, Runs};
use verbatim_reader_rules::run::Run;
use verbatim_reader_rules::worker::{Job, Outcome, Worker};
use verbatim_recording::ids::{LogId, ReaderRole};
use verbatim_recording::memory::Memory;
use verbatim_scenario_replay::judge::Judge;
use verbatim_scenario_replay::recording::Process;
use verbatim_scenario_replay::world::{Turns, World};
use verbatim_win32::threads::{MayBlock, Mta};
use verbatim_windows_calls::api::Replayed;

use crate::common::{MockApp, batch, element, path, window};
use crate::uia::step_read_text_with_formatting::{lines_with, of_uia};

const RUNS: Runs = Runs::Outpost(ReadsBy::Programs);
const WORKER: WorkerId = WorkerId::mint(1);

/// Reads the page that `reached` leads to, lent little, so that some lines take
/// several runs.
fn read<A: Apis<MayBlock = B>, B>(worker: &mut Worker<A>, reached: Op) -> String
where
    FromOutpost: verbatim_reader_rules::role::Role<A::Element>,
{
    worker.platform.lend_at_most(1_000);
    let mut ran = |steps| {
        let run = Run::new(
            request(1),
            None,
            batch(steps),
            TRACE,
            verbatim_extension_rules::built_in_window_rules(),
            verbatim_reader_rules::run::AnswerPrograms::default(),
        );
        match worker.run(Job::<_, FromOutpost>::Steps(run), Names::new()) {
            Outcome::Ran(run) => run.finish(),
            outcome @ (Outcome::Own(_) | Outcome::Done | Outcome::Abandoned(_)) => {
                panic!("the steps gave {outcome:?}")
            }
        }
    };
    let found = ran(vec![reached]);
    let page = Subject::from(&element(found.last().expect("the page's outcome")));
    format!("{:#?}", ran(vec![lines_with(page, 9, &of_uia())]))
}

/// A page's lines read again from the recording of their read answer the same,
/// with nothing the recording lacks, and with what each control lacks: the
/// recording has the value a program told, not the default its cache held.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn a_recorded_read_is_taken_back_with_its_elements() {
    let app = MockApp::start_joins();
    let reached = || path(window(&app), &[StepMove::LastChild], &[]);
    let (asked, asked_again) = (reached(), reached());
    let memory = Memory::start(LogId::Reader {
        role: ReaderRole::Outpost,
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
        peer: NonZeroU64::MIN,
    })
    .expect("a memory recorder");
    let recorder = memory.recorder;
    let live = MayBlock::spawn("recorded".to_owned(), move |may_block| {
        let mta = Mta::join().expect("the apartment");
        let (lease, leased) = Lease::new();
        let platform = platform::worker(mta, RUNS, leased, recorder).expect("a platform");
        let mut worker = Worker::new(WORKER, platform, may_block.clone());
        let read = read(&mut worker, asked);
        platform::end(worker.end()).leave();
        drop(lease);
        read
    });
    let live = live.expect("a thread").join().expect("the worker's thread");
    assert!(live.contains("glast"), "{live}");

    let process = Rc::new(Process::of(memory.log().expect("the log loads")));
    let thread = *process.threads.keys().last().expect("the worker's thread");
    let judge = Rc::new(RefCell::new(Judge::default()));
    let mut world = World::new(Rc::clone(&process), Rc::clone(&judge));
    world.from_start(thread);
    let turns = Turns(Rc::new(RefCell::new(world)));
    let platform = Platform::new(Replayed::new(turns), RUNS);
    let mut worker = Worker::new(WORKER, platform, ReplayMayBlock);
    let replayed = read(&mut worker, asked_again);
    assert_eq!(judge.borrow().misses, Vec::<String>::new());
    assert_eq!(replayed, live);
}
