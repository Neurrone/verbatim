//! Core's checkpoints: the shell writes Core's root part once the sink took
//! half its window, only at a quiet turn, and the part restores Core to
//! the same saved form.

use std::num::{NonZeroU32, NonZeroU64};
use std::sync::Arc;

use verbatim_core_rewrite::{Input, Reducer, Restoring, Saved, Unsaved};
use verbatim_core_shell_logic::checkpoint::ChildFacts;
use verbatim_model::{Pid, ReaderSettings};
use verbatim_protocol::peer::{ProcessRun, Time};
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Checkpoint, Kind, Part};
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::Window;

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
    while !memory.recorder.checkpoint_due() {
        memory.recorder.clock(1);
    }
}

/// A reducer that is quiet, giving `saved`, or busy, giving none.
struct Quietly(Option<Saved>);

impl Steps for Quietly {
    fn step(&mut self, input: Input, _: Time) -> Vec<verbatim_core_rewrite::Effect> {
        panic!("this test steps no reducer: {input:?}")
    }

    fn next_due(&self) -> Option<verbatim_core_rewrite::Wake> {
        None
    }

    fn hook_view(&self) -> Option<verbatim_model::HookForeground> {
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
            part: Part::Root { threads, state },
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
            "shell": {"children": [], "ignored": {"held": []}},
        })
    );
    shell.checkpoint(&quiet);
    assert_eq!(parts(&memory).len(), 1, "the count starts again");
}

/// The state Core's root part holds, read back.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Read<'a> {
    #[serde(borrow)]
    core: &'a serde_json::value::RawValue,
    shell: Shell,
}

/// The shell's facts, read back.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Shell {
    children: Vec<ChildFacts>,
    ignored: verbatim_core_shell_logic::start::Ignored<verbatim_recording::ids::ObjectId>,
}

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
        &ReaderSettings::default(),
        own,
        NonZeroU32::MIN,
        verbatim_core_rewrite::Integrity::Level(0x2000),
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
    let part = Saved::from_text(read.core.get().to_owned());
    assert_eq!(part, saved);
    let restored = Reducer::restore(&part, Restoring::new(Arc::new(|_| {}), Arc::new(|_, _| {})))
        .expect("Core restores");
    let again = restored
        .saved()
        .expect("a restored Core is quiet")
        .expect("it saves");
    assert_eq!(again.as_str(), part.as_str());
}
