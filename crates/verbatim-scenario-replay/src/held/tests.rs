//! A piece of held work's thread, recorded by the body it runs and replayed.

use std::collections::BTreeMap;
use std::convert::Infallible;

use verbatim_core::{ClipboardText, Held, HeldDone, HeldWork, Posted, ReadClipboard, ShellAct};
use verbatim_core_shell_logic::act::ShellActLine;
use verbatim_core_shell_logic::held;
use verbatim_protocol::peer::fixtures::request;
use verbatim_recording::ids::LogId;
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::recorder::{Carrier, Stamp};
use verbatim_recording::threads::HELD_WORK;
use verbatim_windows_calls::api::route::Route;
use verbatim_windows_calls::api::{
    ClipboardApi, ClipboardRead, ClockApi, HandOff as _, Live, LiveTurns, Misses, Recorded,
};

use crate::core::Item;
use crate::recording::Process;
use crate::testing::{Threads, world_over};
use crate::turns;

struct Holds;

impl Misses for Holds {
    type Miss = Infallible;
}

impl Live for Holds {}

impl ClipboardApi for Holds {
    fn text(&mut self, limit: &usize) -> Result<Result<ClipboardRead, i32>, Infallible> {
        Ok(Ok(ClipboardRead::of("a word".to_owned(), *limit)))
    }
}

struct Clock;

impl ClockApi for Clock {
    type Unread = Infallible;

    fn now(&mut self) -> Result<u64, Infallible> {
        Ok(1)
    }
}

/// The misses and the departures of a replay whose Core asked for the text with `limit`, or
/// for nothing, where the recorded thread, asked with 8, posted what `posts` makes of its
/// answer.
fn replays(limit: Option<usize>, posts: fn(HeldDone) -> HeldDone) -> (Vec<String>, Vec<String>) {
    let work = |limit| HeldWork::fixture(request(1), Held::ReadClipboard(ReadClipboard(limit)));
    let memory = Memory::start(LogId::Core {
        pid: std::num::NonZeroU32::MIN,
        generation: std::num::NonZeroU32::MIN,
    })
    .unwrap();
    let mut threads = Threads::new(memory.recorder);
    let stamped = threads.on("asks", move |recorder| {
        let act = ShellAct::Work(work(8));
        let line = ShellActLine(&act);
        recorder.send(line.route(), line).map(drop)
    });
    let Stamp::Line(number) = stamped.stamp() else {
        panic!("it is written");
    };
    threads.on(HELD_WORK, move |recorder| {
        let mut live = LiveTurns::of_thread(Clock, Carrier::of(recorder)).unwrap();
        let given = stamped.map(|()| Held::ReadClipboard(ReadClipboard(8)));
        let Ok(done) = held::does(&mut live, &mut Recorded::new(Holds, recorder), given);
        let done = done.ok().map(posts);
        let request = request(1);
        let item: Item = Item::Posted(Posted::Worked { request, done });
        drop(recorder.send(Route::CoreInbox, item));
    });
    let process = std::rc::Rc::new(Process::of(memory.log().unwrap()));
    let (world, judge) = world_over(std::rc::Rc::clone(&process));
    let mut given = limit
        .map(|limit| (number, work(limit)))
        .into_iter()
        .collect::<BTreeMap<_, _>>();
    let mut ran = 0;
    for turn in turns(std::slice::from_ref(&process)) {
        super::turn(&world, (turn.thread, turn.place), &mut given);
        ran += 1;
    }
    assert_eq!(ran, 1);
    world.borrow_mut().every_line_used();
    let judge = judge.borrow();
    let departures = judge.departures.iter();
    let departures = departures.map(|departure| format!("{departure:?}"));
    (judge.misses.clone(), departures.collect())
}

/// The thread's take, call and answer are made again, and each is held against its line;
/// work asked for before the replay began is passed over.
#[test]
fn a_held_works_thread_replays() {
    let none = (Vec::new(), Vec::new());
    assert_eq!(replays(Some(8), |done| done), none);
    assert_eq!(replays(None, |done| done), none);
    let (misses, departures) = replays(Some(3), |done| done);
    assert!(misses.concat().contains("limit: 3"), "{misses:?}");
    assert_eq!(departures, none.1);
    let long = |_| HeldDone::ReadClipboard(ClipboardText::Long(9));
    let (misses, departures) = replays(Some(8), long);
    assert_eq!(misses, none.0);
    assert!(departures.concat().contains("a word"), "{departures:?}");
}
