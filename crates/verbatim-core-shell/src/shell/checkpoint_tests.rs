//! Core's checkpoints: the shell writes Core's root part once the sink took
//! half its window, only at a quiet turn, and the part restores Core to
//! the same saved form.

use std::num::{NonZeroU32, NonZeroU64};
use std::sync::Arc;

use verbatim_core_rewrite::probe::Job;
use verbatim_core_rewrite::{
    Effect, Input, Reducer, ReducerStart, Restoring, Saved, Shell, StartWindow,
};
use verbatim_core_shell_logic::checkpoint::{RootState, ShellFacts};
use verbatim_faults::{Fault, arm};
use verbatim_model::Earcon;
use verbatim_protocol::peer::Time;
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Checkpoint, Kind, Part};
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::recorder::testing::by;
use verbatim_recording::recorder::{Carrier, Checkpoints, Parts as _, Window, carrier};

use crate::Steps;

/// A Core log in memory whose sink's window is 64 KiB.
fn memory() -> Memory {
    Memory::windowed(
        LogId::Core {
            pid: NonZeroU32::MIN,
            generation: NonZeroU32::MIN,
        },
        Window::Bytes(NonZeroU64::new(64 << 10).expect("not zero")),
    )
    .expect("a memory recorder")
}

/// The root parts the log holds, in order.
fn parts(memory: &Memory) -> Vec<Checkpoint> {
    memory
        .log()
        .expect("the log loads")
        .lines
        .into_iter()
        .filter_map(|numbered| {
            if let Kind::Checkpoint(checkpoint) = numbered.line.kind {
                Some(checkpoint)
            } else {
                None
            }
        })
        .collect()
}

/// Writes lines until a checkpoint is due.
fn fill(memory: &Memory) {
    loop {
        match Carrier::<carrier::Part>::of(memory.recorder).due() {
            Checkpoints::Counting(_) => memory.recorder.clock(1),
            Checkpoints::Due(due) => break due.later(),
            Checkpoints::Never => panic!("no checkpoint will be due"),
        }
    }
}

/// A Core's reducer at its first step, which leaves it quiet.
fn quiet() -> Reducer {
    let mut reducer = Reducer::new(Time(1_000), ReducerStart::of_test());
    let _effects = reducer.step(Input::Time, Time(1_000));
    reducer
}

/// Below half the window the shell writes no root part; at it, a busy
/// reducer gets none written, and the first quiet turn writes one, which
/// starts the count again, so the next turn writes none.
#[test]
fn a_root_part_is_written_at_half_the_window_at_a_quiet_turn_alone() {
    let memory = memory();
    let mut shell = super::super::tests::detached_into(memory.recorder);
    // A table after the first, so that the part's number is seen to be the one in
    // force.
    super::super::Devices::hook(
        &mut shell.devices,
        verbatim_input::ToHook::HookTable(verbatim_input::HookTable {
            generation: verbatim_input::TableGeneration::FIRST.next(),
            gestures: verbatim_core_rewrite::commands::hook_gestures(
                &verbatim_config::Settings::default(),
            ),
        }),
    );
    let quiet = quiet();
    shell.checkpoint(&quiet);
    assert!(parts(&memory).is_empty(), "below half the window");
    fill(&memory);
    let mut busy = Reducer::new(Time(1_000), ReducerStart::of_test());
    let reads = Job::new("reads the window in front", |mut cx| async move {
        let read = cx.blocking(Shell::focus_window(StartWindow::Focus));
        let _read = read.await;
        Ok(())
    });
    // Its work unanswered, the job is under way for as long as this is held.
    let _under_way = busy.step(Input::Probe(reads), Time(1_000));
    shell.checkpoint(&busy);
    assert!(parts(&memory).is_empty(), "a busy reducer");
    shell.checkpoint(&quiet);
    let written = parts(&memory);
    let [
        Checkpoint {
            part: Part::Root { threads, state, .. },
            ..
        },
    ] = written.as_slice()
    else {
        panic!("one root part: {written:?}");
    };
    assert_ne!(threads.len(), 0, "{threads:?}");
    let saved = quiet.saved().expect("it is quiet").expect("it saves");
    let core: serde_json::Value = serde_json::from_str(saved.as_str()).expect("JSON");
    let state: serde_json::Value = serde_json::from_str(state.text()).expect("JSON");
    assert_eq!(
        state,
        serde_json::json!({
            "core": core,
            "children": [],
            "shell": {"recording": "Off", "ignored": {"held": []}, "renderer": {
                "theme": {
                    "theme": null,
                    "sounds": {},
                },
                "language": null,
                "next": verbatim_model::UtteranceId::PIPELINE_FIRST,
            }},
            "table": 2,
        })
    );
    shell.checkpoint(&quiet);
    assert_eq!(parts(&memory).len(), 1, "the count starts again");
}

/// The state Core's root part holds, read back.
type Read<'a> = RootState<'a, ShellFacts<verbatim_recording::ids::ObjectId, (), ()>>;

/// A real Core's root part loads back, and Core restored from it saves to
/// the same bytes.
#[test]
fn a_root_part_restores_core_to_the_same_saved_form() {
    let memory = memory();
    let shell = super::super::tests::detached_into(memory.recorder);
    let reducer = quiet();
    let saved = reducer
        .saved()
        .expect("a new Core is quiet")
        .expect("it saves");
    fill(&memory);
    shell.checkpoint(&reducer);
    let written = parts(&memory);
    let [
        Checkpoint {
            part: Part::Root { state, .. },
            ..
        },
    ] = written.as_slice()
    else {
        panic!("one root part: {written:?}");
    };
    let read: Read<'_> = serde_json::from_str(state.text()).expect("the state reads back");
    assert_eq!(read.children, []);
    assert_eq!(read.shell.ignored.pids(), []);
    let part = read.saved();
    assert_eq!(part, saved);
    let restored = Reducer::restore(&part, Restoring::new(Arc::new(|_| {}), Arc::new(|_, _| {})))
        .expect("Core restores")
        .into_parts()
        .0;
    let again = restored
        .saved()
        .expect("a restored Core is quiet")
        .expect("it saves");
    assert_eq!(again.as_str(), part.as_str());
}

/// A failed attempt logs one defect, whose error sound wakes Core as the
/// log's hook posts it; the turn after that wake makes no second attempt,
/// so no second defect and no second error sound: a failure retried at
/// every turn woke itself forever. The next comes half a window later.
#[test]
fn a_failed_attempt_is_not_made_again_at_the_turn_its_error_sound_wakes() {
    use crate::{Shell as _, Taken, Waits as _};
    let memory = memory();
    let mut shell = super::super::tests::detached_into(memory.recorder);
    let mut reducer = quiet();
    let thread = std::thread::current().id();
    let fault = arm(
        Fault::RootPartUnwritten,
        move |at: &std::thread::ThreadId| *at == thread,
        1,
    );
    let mut errors = 0;
    fill(&memory);
    let defects = crate::tests::defect_lines(|| shell.between(&reducer));
    assert_eq!(defects.len(), 1, "{defects:?}");
    assert_eq!(fault.fired(), 1);
    // As the log's hook posts each error line (`shell.rs`).
    shell
        .inbox
        .outside()
        .send(super::super::Item::ErrorLogged { line: None });
    let due = Time(crate::tests::now().0 + 5_000_000);
    let woken = shell
        .wait(Some(verbatim_core_rewrite::Wake::Timer(due)))
        .expect("the wait");
    for brought in crate::tests::opened(memory.recorder, woken) {
        let crate::tests::Brought::Item(item) = brought else {
            panic!("the wait's bound passed");
        };
        let Ok(Taken::Inputs(inputs)) = shell.take(item, &reducer, &by()) else {
            panic!("no thread is lost");
        };
        crate::tests::started(memory.recorder, |mut turn| {
            for input in inputs {
                let Ok((stepped, _)) = Steps::step(&mut reducer, input, &mut turn);
                let effects = stepped.into_effects();
                let error = |effect: &&Effect| matches!(effect, Effect::Play(played) if played.earcon() == Earcon::Error);
                errors += effects.iter().filter(error).count();
            }
        });
    }
    assert_eq!(errors, 1, "the defect's error sound");
    let defects = crate::tests::defect_lines(|| shell.between(&reducer));
    assert_eq!(defects, Vec::<String>::new(), "the next turn");
    // A second attempt, which no fault meets, would write it.
    assert!(parts(&memory).is_empty(), "no second attempt");
    assert!(
        matches!(
            Carrier::<carrier::Part>::of(memory.recorder).due(),
            Checkpoints::Counting(_)
        ),
        "the count starts again"
    );
}

/// A held child's facts in Core's root part: its log, its pipe's next place,
/// broken or not, and whether Core closed it; a writer with no places, as
/// while Core does not record, has none.
#[test]
fn a_root_part_names_each_childs_log_writing_or_broken() {
    use verbatim_live::core_shell::door::launch::{End, Flow, pipe};
    use verbatim_live::core_shell::door::link::{PipeWriter, RootPort};
    use verbatim_protocol::peer::PeerGeneration;
    use verbatim_recording::ids::{Dir, PipeId, Places, ReaderRole};

    use super::super::to_core::{Writer, WritingEnd};
    use super::child_facts;

    let memory = memory();
    let shell = super::super::tests::detached_into(memory.recorder);
    let reader = |peer: u64| LogId::Reader {
        role: ReaderRole::Outpost,
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
        peer: NonZeroU64::new(peer).expect("not zero"),
    };
    let generation = |n: u64| PeerGeneration(verbatim_protocol::peer::fixtures::request(n));
    let mut port = RootPort::<()>::new().expect("a port");
    let (ours, _theirs) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
    let places = |peer: u64, sent: u32| {
        let mut places = Places::new(PipeId {
            child: reader(peer),
            dir: Dir::ToChild,
        });
        for _ in 0..sent {
            let _sent = places.next_place();
        }
        Some(places)
    };
    let writing = Writer {
        places: places(1, 2),
        end: WritingEnd::Pipe(PipeWriter::new(port.associate(ours).expect("joined"))),
    };
    let broken = |places| Writer {
        places,
        end: WritingEnd::Broken,
    };
    let children = vec![
        child_facts(generation(1), &writing, false).expect("a log"),
        child_facts(generation(2), &broken(places(2, 4)), true).expect("a log"),
    ];
    assert_eq!(child_facts(generation(3), &broken(None), false), None);
    let saved = Saved::from_text(r#"{"core":1}"#.to_owned());
    let state = verbatim_core_shell_logic::checkpoint::root_state(
        &saved,
        children,
        &shell.facts,
        verbatim_input::TableGeneration::FIRST,
    )
    .expect("written");
    let read: Read<'_> = serde_json::from_str(state.text()).expect("the state reads back");
    let pipes: Vec<(LogId, u32, bool)> = read
        .children
        .into_iter()
        .map(|child| (child.log, child.next.get(), child.closed))
        .collect();
    assert_eq!(pipes, [(reader(1), 3, false), (reader(2), 5, true)]);
}
