//! What stops a replayed Core where its recording does not hold what its
//! shell read, and what a turn does with an item that names it.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::convert::Infallible;
use std::num::{NonZeroU32, NonZeroU64};
use std::rc::Rc;
use verbatim_windows_calls::api::route::Route;

use verbatim_config::Settings;
use verbatim_core_rewrite::{Integrity, Reducer};
use verbatim_core_shell_logic::outside::Outside as _;
use verbatim_model::Pid;
use verbatim_model::stroke::{HeldStroke, SentTransition, Stroke};
use verbatim_protocol::peer::{PeerGeneration, ProcessRun, RequestNumber, Time};
use verbatim_recording::ids::{LogId, ReaderRole};
use verbatim_recording::line::Kind;
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::Recorder;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::threads;
use verbatim_windows_calls::api::{Call, Injected, ShellCall, Signalled, TestFault};
use verbatim_windows_calls::utf16::Utf16;

use super::{Core, From, Spoken, Started, State};
use verbatim_core_shell_logic::start::KeysStart;
use verbatim_recording::recorder::{Carrier, carrier};

use crate::judge::{Judge, Lack, Note, StoppedAt};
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

/// A running Core over the lines `write` wrote on its thread, which went on
/// to another turn, with one launched child, and its judge.
pub(super) fn running(write: impl FnOnce(&'static Recorder) + Send) -> (Core, Rc<RefCell<Judge>>) {
    running_to(true, write)
}

/// Has `core`'s child's pipe closed, as an earlier turn left it.
fn closed(core: &mut Core) {
    let _ = core.shell.children.close(GENERATION, |_| Some(()));
}

/// [`running`], its thread going on to another turn only where it `went_on`.
pub(super) fn running_to(
    went_on: bool,
    write: impl FnOnce(&'static Recorder) + Send,
) -> (Core, Rc<RefCell<Judge>>) {
    let write = |recorder| {
        first_table(recorder);
        write(recorder);
    };
    running_from(went_on, write)
}

/// Writes the line of the hook's first table, as Core's start does.
pub(super) fn first_table(recorder: &'static Recorder) {
    let before = Carrier::<carrier::Start>::of(recorder);
    let _ = KeysStart::new(&Settings::default()).tell(&before);
}

/// [`running_to`], where `write` writes the hook's first table too.
pub(super) fn running_from(
    went_on: bool,
    write: impl FnOnce(&'static Recorder) + Send,
) -> (Core, Rc<RefCell<Judge>>) {
    let memory = Memory::start(CORE).unwrap();
    let recorder = memory.recorder;
    std::thread::scope(|scope| {
        let core = std::thread::Builder::new().name(threads::CORE.to_owned());
        let writes = core.spawn_scoped(scope, move || {
            write(recorder);
            if went_on {
                recorder.take(recorder.send(Route::CoreStart, "Hooked"));
            }
        });
        writes.unwrap().join().unwrap();
    });
    let process = Process::of(memory.log().unwrap());
    let thread = process.named(threads::CORE).unwrap();
    let judge = Rc::new(RefCell::new(Judge::default()));
    let world = Rc::new(RefCell::new(World::new(
        Rc::new(process),
        Rc::clone(&judge),
    )));
    let started = Started {
        folder: std::path::PathBuf::new(),
        settings: Settings::default(),
        ignored: Vec::new(),
        ready: None,
        frequency: NonZeroU64::MIN,
        profile: verbatim_recording::line::Profile::Debug,
    };
    let from = (From::Start, false);
    let mut core = Core::holding(
        (CORE, thread),
        world,
        started,
        from,
        Ok(super::Held::nothing()),
    );
    core.shell.launched(GENERATION, CHILD);
    core.state = State::Running(Box::new(Reducer::new(
        Time(0),
        verbatim_config::Settings::default(),
        ProcessRun {
            pid: Pid::of::<7>(),
            created: 1,
        },
        NonZeroU32::MIN,
        Integrity::Unreadable,
        None,
    )));
    (core, judge)
}

/// Runs the turn of the first `take` line of the log.
fn wake(core: &mut Core) {
    let take = {
        let world = core.world().borrow();
        let lines = &world.process().lines;
        lines
            .iter()
            .position(|line| matches!(line.kind, Kind::Take(_)))
            .unwrap()
    };
    core.woken(take, &mut BTreeMap::new(), &mut BTreeMap::new());
}

/// A read Core's turn lacks is a note only where that turn is its thread's
/// last, whether a dump's cut, a kill or a crash ended it, and nothing recorded
/// is still ahead of it.
#[test]
fn a_read_past_cores_last_line_is_a_note() {
    for (went_on, ahead) in [(false, false), (true, false), (false, true)] {
        let (mut core, judge) = running_to(went_on, |recorder| {
            taken(recorder, serde_json::json!({ "Exited": 1 }));
            if ahead {
                drop(recorder.send(
                    Route::ToSpeech,
                    serde_json::json!({ "DropStaleSpeech": [1] }),
                ));
            }
        });
        closed(&mut core);
        wake(&mut core);
        let judge = judge.borrow();
        let listed = usize::from(went_on || ahead);
        assert_eq!(
            (judge.misses.len(), judge.notes.len()),
            (listed, 1 - listed),
            "{judge:?}"
        );
    }
}

/// A client's requests to start and to stop a recording, which the trace a dump holds
/// may have, list nothing: the replay asks no guardian and answers no client.
#[test]
fn a_request_for_a_recording_lists_nothing() {
    let (mut core, judge) = running(|recorder| {
        let start = serde_json::json!({ "StartRecording": { "folder": "C:\\r", "video": true } });
        taken(recorder, serde_json::json!({ "Control": start }));
        taken(recorder, serde_json::json!({ "Control": "StopRecording" }));
    });
    let takes: Vec<usize> = {
        let world = core.world().borrow();
        let lines = world.process().lines.iter().enumerate();
        let takes = lines.filter(|(_, line)| matches!(line.kind, Kind::Take(_)));
        takes.map(|(place, _)| place).take(2).collect()
    };
    for take in takes {
        core.woken(take, &mut BTreeMap::new(), &mut BTreeMap::new());
    }
    assert_eq!(judge.borrow().misses, Vec::<String>::new());
    assert_eq!(judge.borrow().departures, Vec::<String>::new());
}

/// The word that no synthesizer could be started ends Core as it ended the
/// live one, with nothing listed.
#[test]
fn no_synthesizer_ends_core() {
    use verbatim_recording::line::{CoreStop, Over};
    let (mut core, judge) = running_to(false, |recorder| {
        let tried = serde_json::json!([{ "synthesizer": "espeak", "step": "a step", "why": "no" }]);
        taken(recorder, serde_json::json!({ "NoSpeech": tried }));
        recorder.line(&Kind::Over(Over::Stopped(CoreStop::NoSpeech)));
    });
    core.shell.view = None;
    wake(&mut core);
    assert!(matches!(core.state, State::Exited), "{:?}", core.state);
    core.world().borrow_mut().every_line_used();
    assert_eq!(*judge.borrow(), Judge::default());
}

/// What speech told Core and Core takes past its end, stepping nothing, lists
/// nothing. Where it was made and is not there to take, it is a miss.
#[test]
fn what_speech_told_core_is_taken_past_its_end() {
    let spoke = serde_json::json!({ "Spoke": { "Ended": { "utterance": 1 } } });
    for lost in [false, true] {
        let item = spoke.clone();
        let (mut core, judge) = running_to(false, move |recorder| {
            let speech = std::thread::Builder::new().name(threads::SPEECH.to_owned());
            let tells = move || {
                taken(recorder, serde_json::json!("StopAllSpeech"));
                recorder.send(Route::SpeechToCore, item)
            };
            recorder.take(speech.spawn(tells).unwrap().join().unwrap());
        });
        let State::Running(reducer) = std::mem::replace(&mut core.state, State::Exited) else {
            unreachable!("running");
        };
        core.state = State::Leaving(reducer);
        let (take, sent) = {
            let mut world = core.world().borrow_mut();
            let speech = world.named(threads::SPEECH).unwrap();
            let thread = |thread| world.process().threads[&thread].lines.clone();
            let takes = |place: &usize| matches!(world.process().lines[*place].kind, Kind::Take(_));
            let take = thread(core.thread).into_iter().find(takes).unwrap();
            let turn = thread(speech).into_iter().find(takes).unwrap();
            assert!(world.enter(speech, turn));
            let sent = world.match_send(Route::SpeechToCore, &spoke.to_string());
            (take, sent.unwrap())
        };
        let mut told = BTreeMap::new();
        if !lost {
            let item = serde_json::from_value(spoke.clone()).unwrap();
            told.insert(sent, core.turns.given(item));
        }
        core.woken(take, &mut BTreeMap::new(), &mut told);
        assert!(told.is_empty(), "taken");
        assert!(matches!(core.state, State::Leaving(_)), "{:?}", core.state);
        let judge = judge.borrow();
        assert_eq!(judge.misses.len(), usize::from(lost), "{judge:?}");
        assert_eq!(judge.departures, Vec::<String>::new());
    }
}

/// A failed wait, Core's last input, ends the replayed Core as it ended the
/// live one, with nothing listed.
#[test]
fn a_failed_wait_ends_core() {
    use verbatim_recording::line::{CoreStop, Halt, IoFailure, Over};
    let (mut core, judge) = running_to(false, |recorder| {
        let error = std::io::Error::from_raw_os_error(6);
        recorder.line(&Kind::Halt(Halt::Wait(IoFailure::of(&error))));
        recorder.line(&Kind::Over(Over::Stopped(CoreStop::WaitFailed)));
    });
    core.shell.view = None;
    let halt = {
        let world = core.world().borrow();
        let mut lines = world.process().lines.iter();
        lines.position(|line| matches!(line.kind, Kind::Halt(_)))
    };
    core.woken(halt.unwrap(), &mut BTreeMap::new(), &mut BTreeMap::new());
    assert!(matches!(core.state, State::Exited), "{:?}", core.state);
    core.world().borrow_mut().every_line_used();
    assert_eq!(*judge.borrow(), Judge::default());
}

/// What a turn of Core's says before it panics live, as at a time overdue before the
/// item it took, the replay says too, and it is held against the recording's.
#[test]
fn what_a_turn_says_before_it_panics_is_compared() {
    use verbatim_core_shell_logic::{Composing, Windows as _};
    use verbatim_recording::line::{Backtrace, CoreStop, Over, PanicCatch};
    use verbatim_recording::recorder::Waits;
    use verbatim_windows_calls::api::Recorded;
    let (mut core, judge) = running_to(false, |recorder| {
        taken(recorder, serde_json::json!({ "Exited": 1 }));
        let windows = Recorded::new(crate::world::tests::Fake::default(), recorder);
        Composing::new(windows).exit_code(Pid::of::<1>()).unwrap();
        // The reducer's first step, which says the start.
        starts(recorder);
        recorder.panic(
            ("a defect", "a.rs:1:1"),
            PanicCatch::Uncaught,
            || Backtrace::NotCaptured,
            Waits::ForTheLock,
        );
        recorder.line(&Kind::Over(Over::Stopped(CoreStop::Panicked)));
    });
    core.shell.view = None;
    closed(&mut core);
    wake(&mut core);
    core.world().borrow_mut().every_line_used();
    assert_eq!(judge.borrow().misses, Vec::<String>::new());
    assert_eq!(judge.borrow().departures, Vec::<String>::new());
    let says = |spoken: Vec<(u64, Spoken)>| -> Vec<Spoken> {
        let spoken = spoken.into_iter().map(|(_, spoken)| spoken);
        spoken.filter(|it| matches!(it, Spoken::Say(..))).collect()
    };
    let spoken = says(core.spoken());
    assert_eq!(spoken.len(), 1, "{spoken:?}");
    let world = core.world().borrow();
    let processes = [Rc::clone(world.process())];
    let recorded = crate::recorded_speech(&processes, |_, place| world.runs_line(place));
    assert_eq!(says(recorded), spoken);
}

/// Core's end sends its unsent keys after its own panic too, each held against
/// what the live one sent there: other keys are listed, and so are those it
/// never sent, and what it sends where the live one sent nothing is a note.
#[test]
fn the_keys_cores_end_sends_after_a_panic_are_checked() {
    use verbatim_recording::line::{Backtrace, CoreStop, Over, PanicCatch};
    use verbatim_recording::recorder::Waits;
    use verbatim_windows_calls::api::{Recorded, ShellApi as _};
    let control = |pressed| {
        let stroke = Stroke {
            vk: 0x11,
            scan_code: 0,
            extended: false,
            sequence: 2,
        };
        SentTransition::Deferred { stroke, pressed }
    };
    let down = SentTransition::Held(held_down());
    for (sent, found) in [
        (
            Some(vec![down.clone(), control(true), control(false)]),
            (0, 0),
        ),
        (Some(vec![down.clone()]), (1, 0)),
        (None, (0, 1)),
    ] {
        let (mut core, judge) = running_to(false, |recorder| {
            taken(recorder, serde_json::json!({ "Exited": 1 }));
            recorder.panic(
                ("a defect", "a.rs:1:1"),
                PanicCatch::Uncaught,
                || Backtrace::NotCaptured,
                Waits::ForTheLock,
            );
            recorder.line(&Kind::Over(Over::Stopped(CoreStop::Panicked)));
            if let Some(sent) = &sent {
                let mut acts = Recorded::new(crate::world::tests::Fake::default(), recorder);
                acts.send_keys(sent).unwrap();
            }
        });
        if let State::Running(reducer) = &mut core.state {
            hold_keys(reducer, [control(true), control(false)]);
        }
        closed(&mut core);
        wake(&mut core);
        core.world().borrow_mut().every_line_used();
        let mut judge = judge.borrow_mut();
        // The turn's own work, which read what its live one never got to.
        judge.notes.retain(|each| {
            matches!(
                each,
                Note::Stopped(StoppedAt {
                    lack: Lack::Call(Call::Shell(ShellCall::SendKeys { .. })),
                    ..
                })
            )
        });
        let listed = (judge.misses.len(), judge.notes.len());
        assert_eq!(listed, found, "{sent:?}: {judge:?}, {:?}", core.state);
    }
}

/// A held Down's press.
fn held_down() -> HeldStroke {
    HeldStroke {
        stroke: Stroke {
            vk: 0x28,
            scan_code: 0,
            extended: false,
            sequence: 1,
        },
        modifiers: Vec::new(),
    }
}

/// Has `reducer` hold Down's press behind a job that ends only long after the
/// test, with `behind` deferred after it.
fn hold_keys(reducer: &mut Reducer, behind: [SentTransition; 2]) {
    use verbatim_core_rewrite::commands::Resolved;
    use verbatim_core_rewrite::{Input, KeySpeech, Press, probe};
    let behind = behind.map(|key| match key {
        SentTransition::Deferred { stroke, pressed } => Input::Deferred {
            stroke,
            pressed,
            key: None,
        },
        SentTransition::Held(held) => panic!("a deferred key: {held:?}"),
    });
    let waits = probe::Job::new("waits", |mut cx| async move {
        cx.sleep(std::time::Duration::from_secs(60)).await;
        Ok(())
    });
    let press = Press::new(
        verbatim_model::KeySeq::new(1),
        verbatim_core_rewrite::Goes::held(held_down()),
        Time(0),
        KeySpeech::Untouched,
        false,
    );
    for input in [
        Input::Time,
        Input::Pressed(press, Resolved::Runs(waits.into())),
    ]
    .into_iter()
    .chain(behind)
    {
        drop(reducer.step(input, Time(0)));
    }
}

/// Writes `item` handed on and taken.
fn taken(recorder: &Recorder, item: serde_json::Value) {
    let sent = recorder.send(Route::CoreInbox, item);
    recorder.take(sent);
}

/// A closing child's exit whose code the recording does not hold stops Core there:
/// the read's miss is listed once, and nothing is stepped on it.
#[test]
fn an_exit_whose_code_the_recording_lacks_stops_core() {
    let (mut core, judge) = running(|recorder| {
        taken(recorder, serde_json::json!({ "Exited": 1 }));
    });
    closed(&mut core);
    wake(&mut core);
    assert!(matches!(core.state, State::Missed(_)), "{:?}", core.state);
    assert_eq!(
        judge.borrow().misses.len(),
        1,
        "{:?}",
        judge.borrow().misses
    );
}

/// The end of a child whose pipe the recorded Core closed and the replayed
/// one did not is listed, not stepped as a closing child's: its exit, its
/// code recorded, and the end of one whose exit could not be waited for.
/// One the replayed Core closed too lists nothing, and is taken once.
#[test]
fn an_end_of_a_child_the_replayed_core_never_closed_is_a_miss() {
    use verbatim_core_shell_logic::{Composing, Windows as _};
    use verbatim_windows_calls::api::Recorded;
    for (item, closes) in [
        ("Exited", false),
        ("Unwaited", false),
        ("Exited", true),
        ("Unwaited", true),
    ] {
        let (mut core, judge) = running(|recorder| {
            taken(recorder, serde_json::json!({ item: 1 }));
            let windows = Recorded::new(crate::world::tests::Fake::default(), recorder);
            let mut windows = Composing::new(windows);
            if item == "Exited" {
                windows.exit_code(Pid::of::<1>()).unwrap();
            }
            // What the reducer's first step has the shell play and read.
            starts(recorder);
            let own = ProcessRun {
                pid: Pid::of::<7>(),
                created: 1,
            };
            windows.open_run(own).unwrap();
            watches(recorder, own);
            recorder.clock(5);
            if item == "Unwaited" {
                launches(recorder, 3, verbatim_core_rewrite::ChildKind::Outpost);
            }
        });
        if closes {
            closed(&mut core);
        }
        wake(&mut core);
        let misses = judge.borrow().misses.len();
        assert_eq!(misses, usize::from(!closes), "{item}: {:?}", judge.borrow());
        assert_eq!(core.shell.exiting(GENERATION), None, "{item}");
    }
}

/// Writes that Core has the exit of `run` watched for.
fn watches(recorder: &'static Recorder, run: ProcessRun) {
    let act = verbatim_core_shell_logic::act::Act::Watch(run);
    let _ = recorder.send(Route::CoreWatches, act);
}

/// Writes what Core's first step does: it asks speech for a synthesizer, reports
/// its start and launches the listener.
fn starts(recorder: &'static Recorder) {
    use verbatim_core_rewrite::ChildKind;
    use verbatim_recording::recorder::{Carrier, carrier};
    let synths =
        ["espeak", "onecore"].map(|id| serde_json::json!({"synthesizer": id, "settings": []}));
    let [first, fallback] = synths;
    let asked = serde_json::json!({"ApplySpeech": {
        "request": 1, "asked": {
            "first": first, "fallbacks": [fallback], "trim_leading_silence": true
        }
    }});
    let _ = recorder.send(Route::ToSpeech, asked);
    let mut renderer = verbatim_speech::Renderer::builtin();
    let trace = "core-1:1".parse().unwrap();
    let start = renderer.event(
        verbatim_model::Earcon::Start,
        trace,
        None,
        &Carrier::<carrier::Start>::of(recorder),
    );
    let words = verbatim_speech::reducer::ToSpeech::Say(Box::new(verbatim_speech::reducer::Say {
        handed: start.words.unwrap(),
        measured: None,
    }));
    let words = serde_json::to_value(&words).unwrap();
    let _ = recorder.send(Route::ToSpeech, words);
    launches(recorder, 2, ChildKind::Listener);
}

/// Writes the launch of the child `number`, of this kind.
fn launches(recorder: &'static Recorder, number: u64, kind: verbatim_core_rewrite::ChildKind) {
    use verbatim_core_shell_logic::act::Act;
    use verbatim_windows_calls::api::HandOff as _;
    let generation = PeerGeneration(RequestNumber(NonZeroU64::new(number).unwrap()));
    let launch = Act::Launch { generation, kind };
    let _ = recorder.send(launch.route(), launch);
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
/// Core there: the replayed Core ends with the call a note, and what its end
/// drops is no output of its. One that returned, such as a panic asked of
/// another thread, ends nothing.
#[test]
fn a_fault_ends_core_where_its_call_has_no_answer() {
    for (returns, fault) in [(false, TestFault::Hang), (true, TestFault::PanicThread)] {
        let (mut core, judge) = running_to(returns, |recorder| {
            taken(
                recorder,
                serde_json::json!({ "Control": { "InjectFault": fault } }),
            );
            fault_line(recorder, fault, returns);
        });
        wake(&mut core);
        assert_eq!(core.reducer().is_some(), returns, "{:?}", core.state);
        let judge = judge.borrow();
        assert_eq!(judge.notes.len(), usize::from(!returns), "{judge:?}");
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

impl verbatim_windows_calls::api::Misses for FaultActs {
    type Miss = Infallible;
}

impl verbatim_windows_calls::api::Live for FaultActs {}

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

/// A Core to be broken in a turn it never takes says so, and does not pass for
/// one that was broken.
#[test]
fn a_core_broken_in_a_turn_it_never_takes_is_a_miss() {
    let (mut core, judge) =
        running(|recorder| taken(recorder, serde_json::json!({"Control": "DumpRecorder"})));
    core.broken_nowhere();
    assert_eq!(judge.borrow().misses, Vec::<String>::new());
    core.break_in(NonZeroU64::new(1_000));
    wake(&mut core);
    core.broken_nowhere();
    let misses = &judge.borrow().misses;
    assert!(
        matches!(misses.as_slice(), [miss] if miss.contains("which it never took")),
        "{misses:?}"
    );
}

/// A key that reached Core otherwise than its `take` recorded is listed once,
/// and Core goes on from the recorded one: the next key's `take`, and the read
/// of a child's exit that the one after it brings, replay with nothing more
/// listed and no line left unused.
#[test]
fn core_goes_on_from_the_recorded_key_past_a_listed_miss() {
    use verbatim_core_shell_logic::{Composing, Windows as _};
    use verbatim_input::{FromHook, HookedKey};
    use verbatim_model::CoreReading;
    use verbatim_recording::recorder::{Carrier, KeyLines as _, Stamp, Stamped, carrier};
    use verbatim_windows_calls::api::Recorded;
    let swallowed = serde_json::json!({"decision": "swallow", "act": "swallowed"});
    let records =
        [1, 2].map(|seq| crate::keys::tests::insert(seq, CoreReading::Waiting, &swallowed));
    let mut keys = crate::keys::tests::keys_as(&Settings::default());
    let decided = [&records[0], &records[1]].map(|record| {
        keys.decide(record).unwrap();
        keys.take().unwrap()
    });
    let mut told = serde_json::to_value(&decided[0]).unwrap();
    told["at_us"] = serde_json::json!(2);
    let otherwise: HookedKey = serde_json::from_value(told).unwrap();
    for (first, listed) in [(decided[0].clone(), 0), (otherwise, 1)] {
        let takes = [first.clone(), decided[1].clone()];
        let (mut core, judge) = running_to(false, |recorder| {
            let windows = Recorded::new(crate::world::tests::Fake::default(), recorder);
            let mut windows = Composing::new(windows);
            for record in &records {
                Carrier::<carrier::Keys>::of(recorder).key(|| Ok(record.clone()));
            }
            for (seq, key) in (1..).zip(takes) {
                recorder.take(Stamped::made(
                    Stamp::Key { seq, place: 1 },
                    FromHook::Key(key),
                ));
                if seq == 1 {
                    // What the reducer's first step has the shell read.
                    starts(recorder);
                    let own = ProcessRun {
                        pid: Pid::of::<7>(),
                        created: 1,
                    };
                    windows.open_run(own).unwrap();
                    watches(recorder, own);
                    recorder.clock(5);
                    launches(recorder, 3, verbatim_core_rewrite::ChildKind::Outpost);
                }
            }
            // Handed on by another thread, as the one that waits for it is.
            let exited = || recorder.send(Route::CoreInbox, serde_json::json!({ "Exited": 1 }));
            let exited = std::thread::spawn(exited).join().unwrap();
            recorder.take(exited);
            windows.exit_code(Pid::of::<1>()).unwrap();
        });
        closed(&mut core);
        let turns: Vec<usize> = {
            let world = core.world().borrow();
            let lines = world.process().lines.iter().enumerate();
            let turns = lines.filter(|(_, line)| matches!(line.kind, Kind::Key(_) | Kind::Take(_)));
            turns.map(|(place, _)| place).collect()
        };
        for place in turns {
            core.woken(place, &mut BTreeMap::new(), &mut BTreeMap::new());
        }
        core.world().borrow_mut().every_line_used();
        assert!(core.reducer().is_some(), "{:?} {judge:?}", core.state);
        let judge = judge.borrow();
        assert!(
            judge.departures.is_empty() && judge.notes.is_empty(),
            "{judge:?}"
        );
        assert_eq!(judge.misses.len(), listed, "{judge:?}");
        let key = |miss: &String| miss.contains("key 1 reached Core otherwise");
        assert!(judge.misses.iter().all(key), "{judge:?}");
    }
}
