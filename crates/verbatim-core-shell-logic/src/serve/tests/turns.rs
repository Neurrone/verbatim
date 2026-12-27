//! The order of [`turn`](super::super::turn), over a real reducer and the
//! real recorder's log: when the reducer's own timer is checked, the time
//! each step is made at, and when each item's line is written.

use std::sync::atomic::AtomicU64;

use verbatim_core_rewrite::commands::Resolved;
use verbatim_core_rewrite::{KeySpeech, Press, probe};
use verbatim_model::KeySeq;
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Kind, Take};
use verbatim_recording::memory::Memory;

use verbatim_windows_calls::api::Over;

use super::super::turn;
use super::*;

/// The time a test sets, which both the reads and the lines take, moving on
/// one microsecond at each.
#[derive(Clone)]
struct Set(Arc<AtomicU64>);

impl Set {
    fn read(&self) -> u64 {
        self.0.fetch_add(1, Ordering::Relaxed)
    }
}

impl ClockApi for Set {
    type Unread = Infallible;

    fn now(&mut self) -> Result<u64, Infallible> {
        Ok(self.read())
    }
}

/// A real reducer, noting each input it steps with the step's time.
struct Noted {
    reducer: Reducer,
    steps: Vec<(String, u64)>,
}

impl Steps for Noted {
    fn step<T: Turns>(
        &mut self,
        input: Input,
        turn: &mut Turn<'_, T>,
    ) -> Result<(verbatim_core_rewrite::Stepped, Time), T::Miss> {
        let shown = format!("{input:?}");
        let (effects, now) = Steps::step(&mut self.reducer, input, turn)?;
        self.steps.push((shown, now.0));
        Ok((effects, now))
    }

    fn next_due(&self) -> Option<Wake> {
        self.reducer.next_due()
    }

    fn hook_view(&self) -> Option<HookForeground> {
        self.reducer.hook_view()
    }

    fn voice_volume(&self) -> Option<verbatim_config::SoundVolume> {
        self.reducer.voice_volume()
    }

    fn key(&self, hooked: &HookedKey) -> Vec<Input> {
        Steps::key(&self.reducer, hooked)
    }

    fn status(&self) -> Status {
        self.reducer.status()
    }

    fn focus_report(&self) -> Committed {
        self.reducer.focus_report()
    }

    fn queue_report(&self) -> QueueReport {
        self.reducer.queue_report()
    }

    fn saved(
        &self,
    ) -> Option<Result<verbatim_core_rewrite::Saved, verbatim_core_rewrite::Unsaved>> {
        Steps::saved(&self.reducer)
    }
}

pub(super) fn a_reducer() -> Reducer {
    Reducer::new(
        Time(1_000),
        verbatim_config::Settings::default(),
        ProcessRun {
            pid: Pid::of::<4>(),
            created: 1,
        },
        NonZeroU32::MIN,
        Integrity::Level(0x2000),
        None,
    )
}

const LOG: LogId = LogId::Core {
    pid: NonZeroU32::MIN,
    generation: NonZeroU32::MIN,
};

/// The lines of `memory`'s thread's turns, each with its time.
fn lines(memory: &Memory) -> Vec<(&'static str, u64)> {
    let log = memory.log().expect("the log loads");
    let lines = log.lines.iter();
    lines
        .filter_map(|numbered| {
            let name = if let Kind::Take(take) = &numbered.line.kind {
                if matches!(take, Take::Timer { .. }) {
                    "timer"
                } else {
                    "take"
                }
            } else if matches!(numbered.line.kind, Kind::Clock(_)) {
                "clock"
            } else if matches!(numbered.line.kind, Kind::Due(_)) {
                "due"
            } else {
                return None;
            };
            Some((name, numbered.line.t))
        })
        .collect()
}

/// What a test counts, each with its time from the end of a sleep.
type Timed<T> = Vec<(T, i64)>;

/// What an item, or none and so the timer's own wake, comes to `past`
/// microseconds after the end of a sleep: the steps with their times, and
/// the lines written with theirs, each counted from that end.
fn woken_near_a_due(past: i64, item: Option<Input>) -> (Timed<String>, Timed<&'static str>) {
    let clock = Set(Arc::new(AtomicU64::new(1_000)));
    let read = clock.clone();
    let memory = Memory::clocked(LOG, Box::new(move || read.read())).unwrap();
    let mut turns =
        LiveTurns::of_thread(clock.clone(), Carrier::of(memory.recorder)).expect("the one");
    let mut noted = Noted {
        reducer: a_reducer(),
        steps: Vec::new(),
    };
    let mut shell = Recording::default();
    let sleeps = probe::Job::new("sleeps", |mut cx| async move {
        cx.sleep(std::time::Duration::from_millis(5)).await;
        Ok(())
    });
    let press = Press::new(
        KeySeq::new(1),
        verbatim_core_rewrite::Goes::NOT_NOW,
        Time(1_000),
        KeySpeech::Untouched,
        false,
    );
    let pressed = Input::Pressed(press, Resolved::Runs(sleeps.into()));
    turn(&mut noted, &mut shell, &mut turns, came(pressed)).expect("the press steps");
    let Some(Wake::Sleep(due)) = noted.next_due() else {
        panic!("the job sleeps: {:?}", noted.next_due());
    };
    noted.steps.clear();
    let before = lines(&memory).len();
    let set = due.0.checked_add_signed(past).unwrap();
    clock.0.store(set, Ordering::Relaxed);
    let woken = item.map_or_else(|| Untaken::due(due.0), came);
    turn(&mut noted, &mut shell, &mut turns, woken).expect("the wake is taken");
    let after = |at: u64| at.checked_signed_diff(due.0).unwrap();
    let steps = noted.steps.into_iter();
    let written = lines(&memory).into_iter().skip(before);
    (
        steps.map(|(input, at)| (input, after(at))).collect(),
        written.map(|(name, at)| (name, after(at))).collect(),
    )
}

/// An item that comes as the reducer's timer falls due steps `Time` once,
/// at the time of the item's own line, then the item at a read of its own,
/// after the timer's `due` line.
#[test]
fn an_item_as_the_timer_falls_due_has_one_check() {
    let (steps, lines) = woken_near_a_due(0, Some(Input::Hooked));
    assert_eq!(steps, [("Time".to_owned(), 0), ("Hooked".to_owned(), 2)]);
    // The read is made at 2, and its line written after it.
    assert_eq!(lines, [("take", 0), ("due", 1), ("clock", 3)]);
}

/// An item just before the timer's due is stepped alone, at its line's
/// time.
#[test]
fn an_item_before_the_due_is_stepped_alone() {
    let (steps, lines) = woken_near_a_due(-1, Some(Input::Hooked));
    assert_eq!(steps, [("Hooked".to_owned(), -1)]);
    assert_eq!(lines, [("take", -1)]);
}

/// The timer's own wake at its due is one line and one step, at the line's
/// time; one that came early steps nothing and writes no line.
#[test]
fn a_timers_wake_is_taken_only_once_due() {
    let (steps, lines) = woken_near_a_due(0, None);
    // The due is checked at 0, and its line written after it.
    assert_eq!(steps, [("Time".to_owned(), 1)]);
    assert_eq!(lines, [("timer", 1)]);
    assert_eq!(woken_near_a_due(-1, None), (Vec::new(), Vec::new()));
}

/// Two keys drained at once are each written only as they are stepped: a
/// panic in the first's step leaves the second with no line, so a log says
/// what Core took and no more.
#[test]
fn a_key_after_a_panic_has_no_take() {
    let memory = Memory::start(LOG).unwrap();
    let mut turns = LiveTurns::of_thread(Still, Carrier::of(memory.recorder)).expect("the one");
    let Ok(((), start)) = Turn::start(&mut turns, Stamped::made(Stamp::Off, ()));
    let key = |place, input| Stamped::made(Stamp::Key { seq: 7, place }, Woke(input));
    let mut shell = PanicsAtTheErrorSound {
        wakes: [Untaken::items([
            key(0, Input::ErrorLogged(None)),
            key(1, Input::Hooked),
        ])]
        .into(),
    };
    let (ended, _) = serve_to_end(a_reducer(), &mut shell, start);
    assert!(matches!(ended, Ended::Panicked(_)), "{ended:?}");
    let log = memory.log().unwrap();
    let lines = log.lines.iter();
    let taken: Vec<u32> = lines
        .filter_map(|numbered| {
            if let Kind::Take(Take::Key { seq: 7, place, .. }) = &numbered.line.kind {
                Some(*place)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(taken, [0]);
}

/// A failed wait is Core's thread's last input, a `halt` line with Windows'
/// failure, and then its loop is over, for that reason.
#[test]
fn a_failed_wait_is_cores_last_input() {
    use verbatim_recording::line::Halt;
    use verbatim_windows_calls::api::CoreStop;
    let memory = Memory::start(LOG).unwrap();
    let mut turns = LiveTurns::of_thread(Still, Carrier::of(memory.recorder)).expect("the one");
    let Ok(((), start)) = Turn::start(&mut turns, Stamped::made(Stamp::Off, ()));
    let (ended, _) = serve_to_end(a_reducer(), &mut Recording::default(), start);
    let Ended::WaitFailed(error) = ended else {
        panic!("{ended:?}");
    };
    let ended: Ended<verbatim_core_rewrite::Exit> = Ended::WaitFailed(error);
    let ended = ended.leaving(turns, |_, _| panic!("no exit was asked"));
    assert!(matches!(ended, Ended::WaitFailed(_)), "{ended:?}");
    let log = memory.log().unwrap();
    let [.., halt, over] = log.lines.as_slice() else {
        panic!("too few lines: {log:?}");
    };
    let Kind::Halt(Halt::Wait(error)) = &halt.line.kind else {
        panic!("{halt:?}");
    };
    assert_eq!(error.text, "the test's end");
    let why = Over::Stopped(CoreStop::WaitFailed);
    assert_eq!(over.line.kind, Kind::Over(why));
}

/// A thread whose turns are over still writes what it takes, and opens no turn
/// again; one whose turns were only let go may.
#[test]
fn a_thread_whose_turns_are_over_opens_none_again() {
    let memory = Memory::start(LOG).unwrap();
    let opened = || LiveTurns::of_thread(Still, Carrier::of(memory.recorder));
    drop(opened().expect("the one"));
    let after = opened().expect("the one, let go before").over(&Over::Exit);
    let posted = Stamped::made(Stamp::Key { seq: 7, place: 0 }, "an item");
    assert_eq!(after.take(posted), "an item");
    assert!(opened().is_err());
    let log = memory.log().unwrap();
    let kinds = log.lines.iter().map(|numbered| &numbered.line.kind);
    let takes = kinds.filter(|kind| matches!(kind, Kind::Take(Take::Key { seq: 7, .. })));
    assert_eq!(takes.count(), 1);
}
