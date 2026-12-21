//! The replay's matching of a typed call to its recorded answer,
//! over a log a recorded API
//! wrote.

use std::cell::RefCell;
use std::convert::Infallible;
use std::num::{NonZeroU32, NonZeroU64};
use std::rc::Rc;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::recorder::{Carrier, Parts as _, carrier};
use verbatim_windows_calls::api::route::Route;

use verbatim_core_rewrite::{FocusWindowRead, StartWindow};
use verbatim_core_shell_logic::start::Ignored;
use verbatim_core_shell_logic::{Composing, ExitRead, Windows, live};
use verbatim_model::stroke::{SentTransition, Stroke};
use verbatim_model::{Pid, ThreadId, WindowHandle};
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Json, Kind, Line};
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::{Checkpoints, Recorder, Window};
use verbatim_recording::threads;
use verbatim_recording::utf16::Utf16;
use verbatim_windows_calls::api::program::{Ends, Shape as Step, Shapes, Spot};
use verbatim_windows_calls::api::{
    Ancestor, GuiThreadOf, Injected, LinkApi, MenuApi, MenuAt, MenuEnded, MenuPosted, Objects,
    ProcessApi, Recorded, Replayed, ShellApi, Signalled, TestFault, ThreadWindows, WindowOwner,
    WindowsApi,
};
use verbatim_windows_calls::api::{Call, UiaCall};
use verbatim_windows_calls::object::ObjectId;

use super::{Turns, World};
use crate::judge::Judge;
use crate::recording::Process;

/// The process [`Fake`] refuses to open.
const REFUSED: Pid = Pid::of::<9>();

/// The process [`Fake`] opens as exited.
const EXITED: Pid = Pid::of::<11>();

/// Processes whose image names their id, and which a second open finds
/// created later, as a process id reused.
#[derive(Debug, Default)]
pub(crate) struct Fake {
    opened: u64,
}

impl Objects for Fake {
    type Element = u32;
    type Range = u32;
    type Object = u32;
    type Ia2 = u32;
    type Process = u32;
    type Request = u32;
    type Walker = u32;
    type Condition = u32;
    type Pattern = u32;
    type Ending = ();
    type Blob = Vec<u8>;
    type Miss = Infallible;
}

impl ProcessApi for Fake {
    fn open(&mut self, pid: &Pid) -> Result<Result<u32, i32>, Infallible> {
        self.opened += 1;
        Ok(if *pid == REFUSED {
            Err(-1)
        } else {
            Ok(pid.get())
        })
    }

    fn exit_code(&mut self, _: &u32) -> Result<Result<u32, i32>, Infallible> {
        Ok(Ok(259))
    }

    fn created(&mut self, _: &u32) -> Result<Result<u64, i32>, Infallible> {
        Ok(Ok(self.opened))
    }

    fn image(&mut self, pid: &u32) -> Result<Result<Utf16, i32>, Infallible> {
        Ok(Ok(Utf16::from(format!("{pid}.exe").as_str())))
    }

    fn has_exited(&mut self, process: &u32) -> Result<Result<bool, i32>, Infallible> {
        Ok(Ok(*process == EXITED.get()))
    }

    fn integrity(&mut self, _: &u32) -> Result<Option<u32>, Infallible> {
        Ok(Some(0x2000))
    }
}

/// The desktop, [`DESKTOP`], and one window in front, [`FRONT`], of thread
/// 5 in process 7, its own root and root owner.
impl WindowsApi for Fake {
    fn is_window(&mut self, window: &WindowHandle) -> Result<bool, Infallible> {
        Ok(*window == DESKTOP || *window == FRONT)
    }

    fn class_name(&mut self, window: &WindowHandle) -> Result<Result<Utf16, i32>, Infallible> {
        Ok(Ok(Utf16::from(if *window == DESKTOP {
            "#32769"
        } else {
            "Notepad"
        })))
    }

    fn owner(&mut self, _: &WindowHandle) -> Result<Option<WindowOwner>, Infallible> {
        Ok(Some(WindowOwner {
            thread: ThreadId::new(5).unwrap(),
            process: Pid::of::<7>(),
        }))
    }

    fn console_host(&mut self, _: &Pid) -> Result<Option<Pid>, Infallible> {
        Ok(None)
    }

    fn visible(&mut self, _: &WindowHandle) -> Result<bool, Infallible> {
        Ok(true)
    }

    fn ex_style(&mut self, _: &WindowHandle) -> Result<Result<u32, i32>, Infallible> {
        Ok(Ok(0))
    }

    fn style(&mut self, _: &WindowHandle) -> Result<Result<isize, i32>, Infallible> {
        Ok(Ok(0x1000_0000))
    }

    fn text(&mut self, _: &WindowHandle) -> Result<Result<Utf16, i32>, Infallible> {
        Ok(Ok(Utf16::from("Untitled")))
    }

    fn ancestor(
        &mut self,
        window: &WindowHandle,
        which: &Ancestor,
    ) -> Result<Option<WindowHandle>, Infallible> {
        Ok(Some(if *which == Ancestor::Parent {
            DESKTOP
        } else {
            *window
        }))
    }

    fn previous_window(&mut self, _: &WindowHandle) -> Result<Option<WindowHandle>, Infallible> {
        Ok(None)
    }

    fn desktop(&mut self) -> Result<Option<WindowHandle>, Infallible> {
        Ok(Some(DESKTOP))
    }

    fn foreground(&mut self) -> Result<Option<WindowHandle>, Infallible> {
        Ok(Some(FRONT))
    }

    fn gui_thread(&mut self, _: &GuiThreadOf) -> Result<Option<ThreadWindows>, Infallible> {
        Ok(Some(ThreadWindows {
            active: Some(FRONT),
            focus: Some(FRONT),
        }))
    }

    fn ghost_of(&mut self, _: &WindowHandle) -> Result<Option<WindowHandle>, Infallible> {
        Ok(None)
    }

    fn hung_of_ghost(&mut self, _: &WindowHandle) -> Result<Option<WindowHandle>, Infallible> {
        Ok(None)
    }

    fn hung_app(&mut self, _: &WindowHandle) -> Result<bool, Infallible> {
        Ok(false)
    }

    fn input_desktop_opens(&mut self) -> Result<bool, Infallible> {
        Ok(true)
    }
}

/// [`Fake`]'s desktop window.
const DESKTOP: WindowHandle = WindowHandle::of::<1>();

/// [`Fake`]'s window in front.
const FRONT: WindowHandle = WindowHandle::of::<10>();

/// A worker abandoned once it has opened a process.
impl LinkApi for Fake {
    fn abandoned(&mut self) -> Result<bool, Infallible> {
        Ok(self.opened > 0)
    }
}

/// The gate's reads replay where they were made: a read let through wrote
/// nothing and replays open, and a refusal wrote its `refused` line, which
/// the replay's gate answers at that place and once.
#[test]
fn a_refusal_replays_where_it_was_recorded() {
    let (turns, judge) = replaying(|mut api| {
        assert!(!api.abandoned().unwrap());
        api.open(&Pid::of::<7>()).unwrap().unwrap();
        assert!(api.abandoned().unwrap());
    });
    let mut replayed = Replayed::new(turns);
    assert!(!replayed.abandoned().unwrap(), "no refusal before the open");
    assert!(replayed.open(&Pid::of::<7>()).unwrap().is_ok());
    assert!(replayed.abandoned().unwrap(), "the refusal after it");
    assert!(!replayed.abandoned().unwrap(), "used once");
    let judge = judge.borrow();
    assert!(judge.misses.is_empty(), "{:?}", judge.misses);
    assert!(judge.departures.is_empty(), "{:?}", judge.departures);
}

/// What a session reads: process 7 opened twice, each with its creation
/// time, and a process that cannot be opened.
fn session<A: ProcessApi>(api: &mut A) -> Result<(u64, u64, i32), A::Miss> {
    let first = api.open(&Pid::of::<7>())?.unwrap();
    let created = api.created(&first)?.unwrap();
    drop(first);
    let again = api.open(&Pid::of::<7>())?.unwrap();
    let later = api.created(&again)?.unwrap();
    let refused = api.open(&REFUSED)?.unwrap_err();
    Ok((created, later, refused))
}

/// The world over what `record` wrote through a recorded API, with its
/// judge, in a turn of the writing thread that holds every line and that
/// another turn follows, so that whatever it lacks is listed.
fn replaying(record: impl FnOnce(Recorded<Fake>)) -> (Turns, Rc<RefCell<Judge>>) {
    replaying_to(true, record)
}

/// [`replaying`], over what `write` writes itself, on Core's thread, whose
/// every turn the replay runs.
fn replaying_lines(write: fn(&'static Recorder)) -> (Turns, Rc<RefCell<Judge>>) {
    let memory = Memory::start(LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    })
    .unwrap();
    let recorder = memory.recorder;
    let core = std::thread::Builder::new().name(threads::CORE.to_owned());
    let writes = move || {
        write(recorder);
        taken(recorder);
    };
    core.spawn(writes).unwrap().join().unwrap();
    over(&memory)
}

/// [`replaying`], another turn following only where it `went_on`.
fn replaying_to(went_on: bool, record: impl FnOnce(Recorded<Fake>)) -> (Turns, Rc<RefCell<Judge>>) {
    let memory = Memory::start(LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    })
    .unwrap();
    record(Recorded::new(Fake::default(), memory.recorder));
    if went_on {
        taken(memory.recorder);
    }
    over(&memory)
}

/// Writes an item's hand-off, by another thread than the turn's, and its take.
fn taken(recorder: &'static Recorder) {
    let handed = std::thread::spawn(move || recorder.send(Route::CoreInbox, "next"));
    let _ = recorder.take(handed.join().unwrap());
}

/// The world over `memory`'s log, in the first turn of its first thread, with
/// its judge.
fn over(memory: &Memory) -> (Turns, Rc<RefCell<Judge>>) {
    let process = Process::of(memory.log().unwrap());
    let thread = *process.threads.keys().next().unwrap();
    let judge = Rc::new(RefCell::new(Judge::default()));
    let mut world = World::new(Rc::new(process), Rc::clone(&judge));
    world.from_start(thread);
    (Turns(Rc::new(RefCell::new(world))), judge)
}

/// Has the thread of [`replaying`]'s turn go on to the next, and the replay
/// end.
fn ended(turns: &Turns) {
    let mut world = turns.0.borrow_mut();
    let lines = &world.process().lines;
    let taken = lines
        .iter()
        .rposition(|line| matches!(line.kind, Kind::Take(_)))
        .unwrap();
    let thread = world.process().thread_of(taken).unwrap();
    world.enter(thread, taken);
    world.every_line_used();
}

/// Each call takes the next unused recorded call equal to it, so the
/// second of two equal opens takes the second's answer, and the session
/// replays as it ran, with no miss and no departure.
#[test]
fn each_call_takes_the_next_unused_equal_call() {
    let mut recorded = None;
    let (turns, judge) = replaying(|mut api| recorded = Some(session(&mut api).unwrap()));
    let replayed = session(&mut Replayed::new(turns)).unwrap();
    assert_eq!(Some(replayed), recorded);
    assert_eq!(replayed.0 + 1, replayed.1, "the second open's own answer");
    let judge = judge.borrow();
    assert!(judge.misses.is_empty(), "{:?}", judge.misses);
    assert!(judge.departures.is_empty(), "{:?}", judge.departures);
}

/// A call the recording lacks, or one past the recorded count, is a miss,
/// listed, never a default.
#[test]
fn a_call_past_the_recorded_ones_is_a_miss() {
    let (turns, judge) = replaying(|mut api| {
        api.open(&Pid::of::<7>()).unwrap().unwrap();
    });
    let mut replayed = Replayed::new(turns);
    assert!(replayed.open(&Pid::of::<7>()).unwrap().is_ok());
    assert!(
        replayed.open(&Pid::of::<7>()).is_err(),
        "a second open was never recorded"
    );
    assert!(
        replayed.open(&Pid::of::<8>()).is_err(),
        "process 8 was never opened"
    );
    assert_eq!(
        judge.borrow().misses.len(),
        2,
        "{:?}",
        judge.borrow().misses
    );
}

/// A clone's calls and hand-offs replay in a window that lost its `copy`
/// line, in a turn begun after it, by the object's id, which a restored part
/// holds, with no miss and no departure.
#[test]
fn a_clone_whose_copy_the_ring_lost_replays_by_its_object() {
    let memory = Memory::start(LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    })
    .unwrap();
    let mut recorded = Recorded::new(Fake::default(), memory.recorder);
    let process = recorded.open(&Pid::of::<7>()).unwrap().unwrap();
    let object = process.id().unwrap();
    let clone = process.clone();
    drop(process);
    let job = memory
        .recorder
        .send(Route::RootToWorker, serde_json::json!("job"));
    let _ = memory.recorder.take(job);
    let created = recorded.created(&clone).unwrap();
    drop(
        memory
            .recorder
            .send(Route::WorkerToRoot, serde_json::json!([&clone])),
    );
    let mut log = memory.log().unwrap();
    let copy = |kind: &Kind| matches!(kind, Kind::Copy(_));
    let at = log.lines.iter().position(|line| copy(&line.line.kind));
    log.lines.drain(..=at.unwrap());
    let process = Process::of(log);
    let thread = *process.threads.keys().next().unwrap();
    let taken = |line: &verbatim_recording::line::Line| matches!(line.kind, Kind::Take(_));
    let taken = process.lines.iter().position(taken).unwrap();
    let judge = Rc::new(RefCell::new(Judge::default()));
    let mut world = World::new(Rc::new(process), Rc::clone(&judge));
    world.enter(thread, taken);
    let world = Rc::new(RefCell::new(world));
    let mut replayed = Replayed::new(Turns(Rc::clone(&world)));
    assert_eq!(replayed.created(&object).unwrap(), created);
    let handed = serde_json::json!([object]);
    assert!(
        world
            .borrow_mut()
            .match_send(Route::WorkerToRoot, &handed)
            .is_some()
    );
    let judge = judge.borrow();
    assert!(judge.misses.is_empty(), "{:?}", judge.misses);
    assert!(judge.departures.is_empty(), "{:?}", judge.departures);
}

/// What a thread's last turn does past its last recorded call, no line says:
/// it is excused. A call made with a recorded one still ahead is listed, as is
/// any in a turn another follows.
#[test]
fn past_its_last_line_a_thread_does_what_no_line_says() {
    let (seven, eight) = (Pid::of::<7>(), Pid::of::<8>());
    let found = |went_on: bool, calls: &[Pid]| {
        let (turns, judge) = replaying_to(went_on, |mut api| {
            api.open(&seven).unwrap().unwrap();
        });
        let mut replayed = Replayed::new(turns);
        for call in calls {
            let _ = replayed.open(call);
        }
        let judge = judge.borrow();
        (judge.misses.len(), judge.excused.len())
    };
    assert_eq!(found(false, &[seven, eight]), (0, 1), "past the last call");
    assert_eq!(found(false, &[eight]), (1, 0), "before the last call");
    assert_eq!(
        found(true, &[seven, eight]),
        (1, 0),
        "a turn another follows"
    );
    // A job stopped between its two clock reads has no second time, and none is
    // made up for it.
    let (turns, judge) = replaying_to(false, |_| {});
    let world = Rc::clone(&turns.0);
    assert_eq!(world.borrow_mut().now(), None);
    assert_eq!(judge.borrow().excused.len(), 1);
}

/// Core's window reads replay through the typed calls as they ran: the
/// window in front, read for the focus, is process 7's program, with no
/// miss and no departure.
#[test]
fn cores_window_reads_replay_as_they_ran() {
    let read = |read: FocusWindowRead| format!("{read:?}");
    let mut recorded = None;
    let (turns, judge) = replaying(|api| {
        let mut windows = Composing::new(api);
        recorded = Some(read(live(windows.focus_window(StartWindow::Focus))));
    });
    let recorded = recorded.unwrap();
    assert!(recorded.starts_with("Program"), "{recorded}");
    let mut windows = Composing::new(Replayed::new(turns));
    assert_eq!(
        read(windows.focus_window(StartWindow::Focus).unwrap()),
        recorded
    );
    let judge = judge.borrow();
    assert!(judge.misses.is_empty(), "{:?}", judge.misses);
    assert!(judge.departures.is_empty(), "{:?}", judge.departures);
}

impl MenuApi for Fake {
    fn show(&mut self, _: &MenuAt) -> Result<MenuPosted, Infallible> {
        Ok(MenuPosted::Taken)
    }

    fn end(&mut self, _: &std::time::Duration) -> Result<(), Infallible> {
        Ok(())
    }

    fn ended(&mut self, (): &()) -> Result<MenuEnded, Infallible> {
        Ok(MenuEnded::Gone)
    }
}

/// What Core's shell asks of the GUI: the menu popped at `at`, then the
/// GUI's end asked for and waited for.
fn menu_session<A: MenuApi>(api: &mut A, at: MenuAt) -> Result<(MenuPosted, MenuEnded), A::Miss> {
    let posted = api.show(&at)?;
    let ending = api.end(&std::time::Duration::from_secs(2))?;
    Ok((posted, api.ended(&ending)?))
}

/// The GUI's menu calls replay where Core's shell made them, answered from
/// the log; one the log lacks, the menu popped elsewhere, is a miss.
#[test]
fn cores_menu_calls_replay_as_they_ran() {
    let mut recorded = None;
    let (turns, judge) = replaying(|mut api| {
        recorded = Some(menu_session(&mut api, MenuAt::Pointer).unwrap());
    });
    let mut replayed = Replayed::new(turns);
    assert_eq!(
        Some(menu_session(&mut replayed, MenuAt::Pointer).unwrap()),
        recorded
    );
    assert!(
        judge.borrow().misses.is_empty(),
        "{:?}",
        judge.borrow().misses
    );
    assert!(
        replayed.show(&MenuAt::CentreOfDesktop).is_err(),
        "the menu was never popped at the desktop's centre"
    );
    assert_eq!(
        judge.borrow().misses.len(),
        1,
        "{:?}",
        judge.borrow().misses
    );
}

/// A child's exit code is read through Core's process calls, as its shell
/// reads it, so the replay answers it from the log: the code of child 7,
/// and the failed open of a process that cannot be opened, with no miss.
#[test]
fn an_exit_code_replays_as_the_shell_read_it() {
    fn read<W: Windows>(windows: &mut W) -> [Result<ExitRead, W::Miss>; 2] {
        [
            windows.exit_code(Pid::of::<7>()),
            windows.exit_code(REFUSED),
        ]
    }
    let mut recorded = None;
    let (turns, judge) = replaying(|api| recorded = Some(read(&mut Composing::new(api)).map(live)));
    assert_eq!(
        recorded,
        Some([ExitRead::Code(259), ExitRead::Unopened(-1)])
    );
    assert_eq!(
        Some(read(&mut Composing::new(Replayed::new(turns))).map(Result::unwrap)),
        recorded
    );
    let judge = judge.borrow();
    assert!(judge.misses.is_empty(), "{:?}", judge.misses);
    assert!(judge.departures.is_empty(), "{:?}", judge.departures);
}

/// An exit read the log lacks, of a child the shell never read, is a miss,
/// listed, and the read is that miss, never a code or an end.
#[test]
fn an_exit_code_the_log_lacks_is_a_miss() {
    let (turns, judge) = replaying(|api| {
        live(Composing::new(api).exit_code(Pid::of::<7>()));
    });
    let read = Composing::new(Replayed::new(turns)).exit_code(Pid::of::<8>());
    assert!(read.is_err(), "{read:?}");
    assert_eq!(
        judge.borrow().misses.len(),
        1,
        "{:?}",
        judge.borrow().misses
    );
}

/// A call recorded in an earlier turn is never answered from it: entered
/// after the first of two opens' answers, the turn holds only the second,
/// so a third open is a miss, though the first is unused.
#[test]
fn a_call_from_another_turn_is_a_miss() {
    let (turns, judge) = replaying(|mut api| {
        api.open(&Pid::of::<7>()).unwrap().unwrap();
        api.open(&Pid::of::<7>()).unwrap().unwrap();
    });
    let (thread, first_answer) = {
        let world = turns.0.borrow();
        let process = world.process();
        let (thread, lines) = process.threads.iter().next().unwrap();
        let first_call = lines
            .lines
            .iter()
            .copied()
            .find(|place| process.answer_of(*place).is_some())
            .unwrap();
        (*thread, process.answer_of(first_call).unwrap())
    };
    turns.0.borrow_mut().enter(thread, first_answer);
    let mut replayed = Replayed::new(turns);
    assert!(
        replayed.open(&Pid::of::<7>()).unwrap().is_ok(),
        "the second open"
    );
    assert!(
        replayed.open(&Pid::of::<7>()).is_err(),
        "the first open is in an earlier turn"
    );
    let judge = judge.borrow();
    assert_eq!(judge.misses.len(), 1, "{:?}", judge.misses);
    assert!(judge.departures.is_empty(), "{:?}", judge.departures);
}

/// A turn entered at a place its thread has no line at is a miss, and
/// ends the turn, so a call after it takes no answer from the turn before.
#[test]
fn entering_at_a_place_the_thread_lacks_is_a_miss() {
    let (turns, judge) = replaying(|mut api| {
        api.open(&Pid::of::<7>()).unwrap().unwrap();
    });
    let thread = *turns.0.borrow().process().threads.keys().next().unwrap();
    turns.0.borrow_mut().enter(thread, usize::MAX);
    assert_eq!(
        judge.borrow().misses.len(),
        1,
        "{:?}",
        judge.borrow().misses
    );
    assert!(
        Replayed::new(turns).open(&Pid::of::<7>()).is_err(),
        "no turn to answer from"
    );
    assert_eq!(
        judge.borrow().misses.len(),
        2,
        "{:?}",
        judge.borrow().misses
    );
}

/// Core's shell's acts, each Windows taking all it was given.
impl ShellApi for Fake {
    fn ready(&mut self, _: &Utf16) -> Result<Signalled, Infallible> {
        Ok(Signalled::Set)
    }

    fn fault(&mut self, _: &TestFault) -> Result<(), Infallible> {
        Ok(())
    }

    fn send_keys(&mut self, keys: &Vec<SentTransition>) -> Result<Injected, Infallible> {
        Ok(Injected::All(u32::try_from(keys.len()).unwrap()))
    }

    fn release_at_exit(&mut self, strokes: &Vec<Stroke>) -> Result<Injected, Infallible> {
        Ok(Injected::All(u32::try_from(strokes.len()).unwrap()))
    }
}

/// The right arrow's press, or its release, deferred behind a held key and
/// sent by Core.
fn right_arrow(pressed: bool) -> Vec<SentTransition> {
    let stroke = Stroke {
        vk: 0x27,
        scan_code: 0x4d,
        extended: true,
        sequence: 1,
    };
    vec![SentTransition::Deferred { stroke, pressed }]
}

/// A recorded deed the replay never makes fails the scenario at the
/// replay's end, named by its call: Core sent the right arrow's press and
/// its release, the replay only the press, so the release is the one miss.
/// A read the replay never made, the open between them, is none.
#[test]
fn a_deed_the_replay_never_made_is_a_miss() {
    let (turns, judge) = replaying(|mut api| {
        api.send_keys(&right_arrow(true)).unwrap();
        api.open(&Pid::of::<7>()).unwrap().unwrap();
        api.send_keys(&right_arrow(false)).unwrap();
    });
    let mut replayed = Replayed::new(turns.clone());
    assert_eq!(replayed.send_keys(&right_arrow(true)), Ok(Injected::All(1)));
    ended(&turns);
    let misses = judge.borrow().misses.clone();
    assert_eq!(misses.len(), 1, "{misses:?}");
    assert!(
        misses[0].contains("a recorded line the replay never used")
            && misses[0].contains("SendKeys")
            && misses[0].contains("pressed: false"),
        "{misses:?}"
    );
}

/// Each recorded line of a turn that was run again and that the replay never
/// used is listed at its end, by what it is: a hand-off, a clock read or a call
/// that only reads departs, and an act is a miss. The rest of them, a callback
/// never delivered among them, are
/// `lacks::an_unused_take_callback_or_refusal_is_listed`'s.
#[test]
fn each_line_the_replay_never_used_is_listed() {
    let judged = |write: fn(&'static Recorder)| {
        let (turns, judge) = replaying_lines(write);
        ended(&turns);
        let judge = judge.borrow();
        (judge.misses.len(), judge.departures.len())
    };
    assert_eq!(judged(|_| {}), (0, 0));
    assert_eq!(judged(|recorder| recorder.clock(1)), (0, 1));
    assert_eq!(
        judged(|recorder| {
            let _ = recorder.send(Route::CoreInbox, "item");
        }),
        (0, 1)
    );
    assert_eq!(
        judged(|recorder| {
            let _ = Recorded::new(Fake::default(), recorder).open(&Pid::of::<7>());
        }),
        (0, 1)
    );
    assert_eq!(
        judged(|recorder| {
            let _ = Recorded::new(Fake::default(), recorder).send_keys(&right_arrow(true));
        }),
        (1, 0)
    );
}

/// A replayed hand-off is held against its recorded `send`'s route as well
/// as its content: one made on another route departs.
#[test]
fn a_hand_off_on_another_route_than_its_recorded_one_departs() {
    for (route, departs) in [(Route::RootToWorker, 0), (Route::WorkerToRoot, 1)] {
        let memory = Memory::start(LogId::Core {
            pid: NonZeroU32::MIN,
            generation: NonZeroU32::MIN,
        })
        .unwrap();
        memory.recorder.clock(1);
        let _ = memory.recorder.send(Route::RootToWorker, "job");
        let (turns, judge) = over(&memory);
        let mut world = turns.0.borrow_mut();
        assert!(world.now().is_some());
        assert!(world.match_send(route, &serde_json::json!("job")).is_some());
        drop(world);
        let departures = judge.borrow().departures.clone();
        assert_eq!(departures.len(), departs, "{route:?}: {departures:?}");
    }
}

/// In a thread's last turn, a call made while a recorded hand-off is still
/// ahead is listed: the live thread went on past it without that call.
#[test]
fn an_extra_call_before_a_recorded_send_is_listed() {
    for (sent, listed) in [(false, 0), (true, 1)] {
        let memory = Memory::start(LogId::Core {
            pid: NonZeroU32::MIN,
            generation: NonZeroU32::MIN,
        })
        .unwrap();
        memory.recorder.clock(1);
        if sent {
            let _ = memory.recorder.send(Route::CoreInbox, "item");
        }
        let (turns, judge) = over(&memory);
        let world = Rc::clone(&turns.0);
        assert!(world.borrow_mut().now().is_some());
        assert!(Replayed::new(turns).open(&Pid::of::<7>()).is_err());
        let judge = judge.borrow();
        assert_eq!(
            (judge.misses.len(), judge.excused.len()),
            (listed, 1 - listed),
            "{judge:?}"
        );
    }
}

/// A deed Core's thread did after a root part and before its next take is no
/// turn's before the start point there, so a replay that starts there and
/// never makes it lists it; one done before the part is in the restored
/// state, and is not listed.
#[test]
fn a_deed_between_a_start_point_and_the_next_take_is_checked() {
    let id = LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    };
    let window = Window::Bytes(NonZeroU64::new(400).unwrap());
    let memory = Memory::windowed(id, window).unwrap();
    let mut api = Recorded::new(Fake::default(), memory.recorder);
    loop {
        match Carrier::<carrier::Part>::of(memory.recorder).due() {
            Checkpoints::Counting(_) => drop(api.send_keys(&right_arrow(true)).unwrap()),
            Checkpoints::Due(due) => {
                let state = Json::of(&serde_json::json!({})).unwrap();
                assert!(due.write(state, Vec::new()).is_some());
                break;
            }
            Checkpoints::Never => panic!("no checkpoint will be due"),
        }
    }
    api.send_keys(&right_arrow(false)).unwrap();
    let process = Process::of(memory.log().unwrap());
    let is_part = |line: &Line| matches!(line.kind, Kind::Checkpoint(_));
    let part = process.lines.iter().position(is_part).unwrap();
    let judge = Rc::new(RefCell::new(Judge::default()));
    let mut world = World::new(Rc::new(process), Rc::clone(&judge));
    world.start_at(part);
    world.every_line_used();
    let misses = judge.borrow().misses.clone();
    assert_eq!(misses.len(), 1, "{misses:?}");
    assert!(misses[0].contains("pressed: false"), "{misses:?}");
}

/// A replay that makes every recorded deed where it was made lists none at
/// its end.
#[test]
fn deeds_made_as_recorded_are_no_miss() {
    let (turns, judge) = replaying(|mut api| {
        api.send_keys(&right_arrow(true)).unwrap();
        api.release_at_exit(&Vec::new()).unwrap();
    });
    let mut replayed = Replayed::new(turns.clone());
    assert_eq!(replayed.send_keys(&right_arrow(true)), Ok(Injected::All(1)));
    assert_eq!(replayed.release_at_exit(&Vec::new()), Ok(Injected::All(0)));
    ended(&turns);
    let judge = judge.borrow();
    assert!(judge.misses.is_empty(), "{:?}", judge.misses);
}

/// The processes to ignore are held in the replay exactly as live held
/// them, by the recorded opens: process 7 held, the one that refused its
/// opening and the one that had exited left out, and a repeat held once.
#[test]
fn the_replay_holds_the_ignored_processes_live_held() {
    let named = [Pid::of::<7>(), REFUSED, EXITED, Pid::of::<7>()];
    let mut live = None;
    let (turns, judge) = replaying(|mut api| {
        live = Some(Ignored::hold(&mut api, &named).unwrap().pids());
    });
    assert_eq!(live, Some(vec![Pid::of::<7>()]));
    let replayed = Ignored::hold(&mut Replayed::new(turns), &named).unwrap();
    assert_eq!(Some(replayed.pids()), live);
    assert!(!replayed.contains(REFUSED));
    let judge = judge.borrow();
    assert!(judge.misses.is_empty(), "{:?}", judge.misses);
}

/// The world of a log whose one typed call is `call`: a recorded open with
/// its call changed to `call`, so its line is as the recorder writes one.
fn world_of_call(call: Call) -> (World, Rc<RefCell<Judge>>) {
    let memory = Memory::start(LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    })
    .unwrap();
    let mut api = Recorded::new(Fake::default(), memory.recorder);
    api.open(&Pid::of::<7>()).unwrap().unwrap();
    let mut process = Process::of(memory.log().unwrap());
    let typed = process
        .lines
        .iter_mut()
        .find(|line| matches!(line.kind, Kind::Typed(_)))
        .unwrap();
    typed.kind = Kind::Typed(verbatim_recording::line::Typed(call));
    let judge = Rc::new(RefCell::new(Judge::default()));
    (World::new(Rc::new(process), Rc::clone(&judge)), judge)
}

/// A remote program run over the whole text with `step` as its one step.
fn program_of(step: Step) -> Call {
    let mut shapes = Shapes::new();
    shapes.push(step).unwrap();
    Call::Uia(UiaCall::Run {
        element: "o1.1".parse::<ObjectId>().unwrap(),
        ranges: Vec::new(),
        shapes,
    })
}

/// A remote program that selects in the application is a deed, so one the
/// replay never runs is a miss; one that only reads is no miss.
#[test]
fn a_program_that_selects_is_a_deed_and_one_that_reads_is_not() {
    let ends = Ends {
        start: Spot::Start,
        end: Spot::End,
        through: None,
    };
    let (world, judge) = world_of_call(program_of(Step::Select(ends)));
    world.every_line_used();
    let misses = judge.borrow().misses.clone();
    assert_eq!(misses.len(), 1, "{misses:?}");
    assert!(
        misses[0].contains("a recorded line the replay never used")
            && misses[0].contains("Uia(Run")
            && misses[0].contains("Select"),
        "{misses:?}"
    );
    let (world, judge) = world_of_call(program_of(Step::ReadRange(ends)));
    world.every_line_used();
    let judge = judge.borrow();
    assert!(judge.misses.is_empty(), "{:?}", judge.misses);
}

/// The world over a turn whose live thread opened processes 7 and 8 and
/// then panicked, its `panic` line written by the recorder as the hook
/// writes it, with its judge.
fn past_a_panic() -> (Turns, Rc<RefCell<Judge>>) {
    use verbatim_recording::line::{Backtrace, PanicCatch};
    use verbatim_recording::recorder::Waits;
    let memory = Memory::start(LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    })
    .unwrap();
    let mut api = Recorded::new(Fake::default(), memory.recorder);
    api.open(&Pid::of::<7>()).unwrap().unwrap();
    api.open(&Pid::of::<8>()).unwrap().unwrap();
    memory.recorder.panic(
        ("a job's defect", "job.rs:1:1"),
        PanicCatch::Caught {
            edge: "a reader's worker job".to_owned(),
        },
        || Backtrace::NotCaptured,
        Waits::ForTheLock,
    );
    let process = Process::of(memory.log().unwrap());
    let thread = *process.threads.keys().next().unwrap();
    let judge = Rc::new(RefCell::new(Judge::default()));
    let mut world = World::new(Rc::new(process), Rc::clone(&judge));
    world.from_start(thread);
    (Turns(Rc::new(RefCell::new(world))), judge)
}

/// What the replay's code does past a live panic is excused only once it has
/// used every call before the panic: a call the turn lacks, made after both
/// recorded opens.
#[test]
fn a_call_past_the_live_panic_is_excused() {
    let (turns, judge) = past_a_panic();
    let mut replayed = Replayed::new(turns);
    assert!(replayed.open(&Pid::of::<7>()).unwrap().is_ok());
    assert!(replayed.open(&Pid::of::<8>()).unwrap().is_ok());
    assert!(replayed.open(&Pid::of::<9>()).is_err());
    let judge = judge.borrow();
    assert!(judge.misses.is_empty(), "{:?}", judge.misses);
    assert_eq!(judge.excused.len(), 1, "{:?}", judge.excused);
}

/// A call the turn lacks, made before the replay reached the live panic,
/// with the open of process 8 before it still unused, is a departure the
/// live thread never made, so it is listed.
#[test]
fn a_call_before_the_live_panic_is_listed() {
    let (turns, judge) = past_a_panic();
    let mut replayed = Replayed::new(turns);
    assert!(replayed.open(&Pid::of::<7>()).unwrap().is_ok());
    assert!(replayed.open(&Pid::of::<9>()).is_err());
    let judge = judge.borrow();
    assert_eq!(judge.misses.len(), 1, "{:?}", judge.misses);
    assert_eq!(judge.excused.len(), 0, "{:?}", judge.excused);
}

mod lacks;
mod proofs;
