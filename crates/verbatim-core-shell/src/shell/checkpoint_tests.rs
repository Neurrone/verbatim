//! Core's checkpoints: the shell writes Core's root part once the sink took
//! half its window, only at a quiet turn, and the part restores Core to
//! the same saved form.

use std::num::{NonZeroU32, NonZeroU64};
use std::sync::Arc;

use verbatim_core_rewrite::{Input, Reducer, Restoring, Saved, Unsaved};
use verbatim_model::Pid;
use verbatim_protocol::peer::{ProcessRun, Time};
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Checkpoint, Kind, Part};
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::recorder::testing::by;
use verbatim_recording::recorder::{Carrier, Checkpoints, Parts as _, Window, carrier};
use verbatim_windows_calls::api::{Turn, Turns};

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

/// A reducer that is quiet, giving `saved`, or busy, giving none.
struct Quietly(Option<Saved>);

impl Steps for Quietly {
    fn step<T: Turns>(
        &mut self,
        input: Input,
        _: &mut Turn<'_, T>,
    ) -> Result<(verbatim_core_rewrite::Stepped, Time), T::Miss> {
        panic!("this test steps no reducer: {input:?}")
    }

    fn next_due(&self) -> Option<verbatim_core_rewrite::Wake> {
        None
    }

    fn hook_view(&self) -> Option<verbatim_model::HookForeground> {
        None
    }

    fn voice_volume(&self) -> Option<verbatim_config::SoundVolume> {
        None
    }

    fn key(&self, hooked: &verbatim_input::HookedKey) -> Vec<Input> {
        panic!("this test takes no key: {hooked:?}")
    }

    fn status(&self) -> verbatim_core_rewrite::Status {
        panic!("this test forwards no request")
    }

    fn focus_report(&self) -> verbatim_core_rewrite::Committed {
        panic!("this test forwards no request")
    }

    fn queue_report(&self) -> verbatim_core_rewrite::QueueReport {
        panic!("this test forwards no request")
    }

    fn saved(&self) -> Option<Result<Saved, Unsaved>> {
        self.0.clone().map(Ok)
    }
}

/// Below half the window the shell writes no root part; at it, a busy
/// reducer gets none written, and the first quiet turn writes one, which
/// starts the count again, so the next turn writes none.
#[test]
fn a_root_part_is_written_at_half_the_window_at_a_quiet_turn_alone() {
    let memory = memory();
    let shell =
        super::super::tests::detached_into(crate::harness::ReadyEvent::Unnamed, memory.recorder);
    let saved = Saved::from_text(r#"{"objects":[],"core":1}"#.to_owned());
    let quiet = Quietly(Some(saved));
    shell.checkpoint(&quiet);
    assert!(parts(&memory).is_empty(), "below half the window");
    fill(&memory);
    shell.checkpoint(&Quietly(None));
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
    let state: serde_json::Value = serde_json::from_str(state.text()).expect("JSON");
    assert_eq!(
        state,
        serde_json::json!({
            "core": {"objects": [], "core": 1},
            "shell": {"children": [], "recording": "Off", "ignored": {"held": []}, "renderer": {
                "theme": {
                    "theme": null,
                    "options": verbatim_config::ThemeOptions::default(),
                    "volume": verbatim_config::SoundSettings::default(),
                    "sounds": {},
                },
                "language": null,
                "next": verbatim_model::UtteranceId::PIPELINE_FIRST,
            }, "table": 1},
        })
    );
    shell.checkpoint(&quiet);
    assert_eq!(parts(&memory).len(), 1, "the count starts again");
}

/// The state Core's root part holds, read back.
type Read<'a> =
    verbatim_core_shell_logic::checkpoint::RootRead<'a, verbatim_recording::ids::ObjectId>;

/// A real Core's root part loads back, and Core restored from it saves to
/// the same bytes.
#[test]
fn a_root_part_restores_core_to_the_same_saved_form() {
    let memory = memory();
    let shell =
        super::super::tests::detached_into(crate::harness::ReadyEvent::Unnamed, memory.recorder);
    let own = ProcessRun {
        pid: Pid::of::<4>(),
        created: 1,
    };
    let mut reducer = Reducer::new(
        Time(1_000),
        verbatim_config::Settings::default(),
        own,
        NonZeroU32::MIN,
        verbatim_core_rewrite::Integrity::Level(0x2000),
        None,
    );
    let _effects = reducer.step(Input::Time, Time(1_000));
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
    assert_eq!(read.shell.children, []);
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

/// A reducer whose saves fail, a defect, counting its attempts and the
/// error sounds its steps play.
struct Failing {
    reducer: Reducer,
    attempts: std::cell::Cell<u32>,
    errors: usize,
}

impl Steps for Failing {
    fn step<T: Turns>(
        &mut self,
        input: Input,
        turn: &mut Turn<'_, T>,
    ) -> Result<(verbatim_core_rewrite::Stepped, Time), T::Miss> {
        let (stepped, now) = Steps::step(&mut self.reducer, input, turn)?;
        let error = |effect: &&verbatim_core_rewrite::Effect| {
            matches!(
                effect,
                verbatim_core_rewrite::Effect::Play(verbatim_model::Earcon::Error, _)
            )
        };
        let (effects, end) = stepped.into_parts();
        self.errors += effects.iter().filter(error).count();
        Ok((verbatim_core_rewrite::Stepped::made(effects, end), now))
    }

    fn next_due(&self) -> Option<verbatim_core_rewrite::Wake> {
        self.reducer.next_due()
    }

    fn hook_view(&self) -> Option<verbatim_model::HookForeground> {
        self.reducer.hook_view()
    }

    fn voice_volume(&self) -> Option<verbatim_config::SoundVolume> {
        self.reducer.voice_volume()
    }

    fn key(&self, hooked: &verbatim_input::HookedKey) -> Vec<Input> {
        self.reducer.key(hooked)
    }

    fn status(&self) -> verbatim_core_rewrite::Status {
        self.reducer.status()
    }

    fn focus_report(&self) -> verbatim_core_rewrite::Committed {
        self.reducer.focus_report()
    }

    fn queue_report(&self) -> verbatim_core_rewrite::QueueReport {
        self.reducer.queue_report()
    }

    /// A saved form that is not JSON, so the root part is not written.
    fn saved(&self) -> Option<Result<Saved, Unsaved>> {
        self.attempts.set(self.attempts.get() + 1);
        Some(Ok(Saved::from_text("not JSON".to_owned())))
    }
}

/// A failed attempt logs one defect, whose error sound wakes Core as the
/// log's hook posts it; the turn after that wake makes no second attempt,
/// so no second defect and no second error sound: a failure retried at
/// every turn woke itself forever. The next comes half a window later.
#[test]
fn a_failed_attempt_is_not_made_again_at_the_turn_its_error_sound_wakes() {
    use crate::{Shell as _, Taken, Waits as _};
    let memory = memory();
    let mut shell =
        super::super::tests::detached_into(crate::harness::ReadyEvent::Unnamed, memory.recorder);
    let own = ProcessRun {
        pid: Pid::of::<4>(),
        created: 1,
    };
    let mut failing = Failing {
        reducer: Reducer::new(
            Time(1_000),
            verbatim_config::Settings::default(),
            own,
            NonZeroU32::MIN,
            verbatim_core_rewrite::Integrity::Level(0x2000),
            None,
        ),
        attempts: std::cell::Cell::new(0),
        errors: 0,
    };
    fill(&memory);
    let defects = crate::tests::defect_lines(|| shell.between(&failing));
    assert_eq!(defects.len(), 1, "{defects:?}");
    assert_eq!(failing.attempts.get(), 1);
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
        let Ok(Taken::Inputs(inputs)) = shell.take(item, &failing, &by()) else {
            panic!("no thread is lost");
        };
        crate::tests::started(memory.recorder, |mut turn| {
            for input in inputs {
                let Ok(_stepped) = failing.step(input, &mut turn);
            }
        });
    }
    assert_eq!(failing.errors, 1, "the defect's error sound");
    let defects = crate::tests::defect_lines(|| shell.between(&failing));
    assert_eq!(defects, Vec::<String>::new(), "the next turn");
    assert_eq!(failing.attempts.get(), 1, "no second attempt");
    assert_eq!(failing.errors, 1, "one error sound");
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
    let shell =
        super::super::tests::detached_into(crate::harness::ReadyEvent::Unnamed, memory.recorder);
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
        verbatim_core_shell_logic::checkpoint::ShellFacts {
            recording: &verbatim_core_shell_logic::recording::Recording::<(), ()>::Off,
            children,
            ignored: &shell.ignored,
            renderer: &shell.renderer,
            table: verbatim_input::TableGeneration::FIRST,
        },
    )
    .expect("written");
    let read: Read<'_> = serde_json::from_str(state.text()).expect("the state reads back");
    let pipes: Vec<(LogId, u32, bool)> = read
        .shell
        .children
        .into_iter()
        .map(|child| (child.log, child.next.get(), child.closed))
        .collect();
    assert_eq!(pipes, [(reader(1), 3, false), (reader(2), 5, true)]);
}
