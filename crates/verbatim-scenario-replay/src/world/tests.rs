//! The replay's matching of a typed call to its recorded answer
//! (`docs/design/recording.md`, section 5.1), over a log a recorded API
//! wrote.

use std::cell::RefCell;
use std::convert::Infallible;
use std::num::NonZeroU32;
use std::rc::Rc;

use verbatim_core_rewrite::{FocusWindowRead, Relation};
use verbatim_core_shell_logic::{Composing, ExitRead, Windows};
use verbatim_model::Pid;
use verbatim_protocol::api::{
    LinkApi, MenuApi, MenuAt, MenuEnded, MenuPosted, Objects, ProcessApi, Recorded, Replayed,
    WindowsApi,
};
use verbatim_protocol::peer::end::ChildEnd;
use verbatim_recording::ids::LogId;
use verbatim_recording::memory::Memory;
use verbatim_recording::utf16::Utf16;

use super::{Turns, World};
use crate::judge::Judge;
use crate::recording::Process;

/// Processes whose image names their id, and which a second open finds
/// created later, as a process id reused.
#[derive(Debug, Default)]
struct Fake {
    opened: u64,
}

impl Objects for Fake {
    type Element = u32;
    type Range = u32;
    type Object = u32;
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
    fn open(&mut self, pid: &u32) -> Result<Result<u32, i32>, Infallible> {
        self.opened += 1;
        Ok(if *pid == 0 { Err(-1) } else { Ok(*pid) })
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

    fn wait(&mut self, _: &u32, _: &u32) -> Result<Result<bool, i32>, Infallible> {
        Ok(Ok(false))
    }

    fn integrity(&mut self, _: &u32) -> Result<Option<u32>, Infallible> {
        Ok(Some(0x2000))
    }
}

/// The desktop, 1, and one window in front, 10, of thread 5 in process 7,
/// its own root and root owner.
impl WindowsApi for Fake {
    fn is_window(&mut self, window: &isize) -> Result<bool, Infallible> {
        Ok(matches!(window, 1 | 10))
    }

    fn class_name(&mut self, window: &isize) -> Result<Utf16, Infallible> {
        Ok(Utf16::from(if *window == 1 { "#32769" } else { "Notepad" }))
    }

    fn owner(&mut self, _: &isize) -> Result<(u32, u32), Infallible> {
        Ok((5, 7))
    }

    fn console_host(&mut self, _: &u32) -> Result<Option<u32>, Infallible> {
        Ok(None)
    }

    fn visible(&mut self, _: &isize) -> Result<bool, Infallible> {
        Ok(true)
    }

    fn ex_style(&mut self, _: &isize) -> Result<u32, Infallible> {
        Ok(0)
    }

    fn style(&mut self, _: &isize) -> Result<isize, Infallible> {
        Ok(0x1000_0000)
    }

    fn text(&mut self, _: &isize) -> Result<Utf16, Infallible> {
        Ok(Utf16::from("Untitled"))
    }

    fn ancestor(&mut self, window: &isize, which: &u32) -> Result<isize, Infallible> {
        Ok(if *which == 1 { 1 } else { *window })
    }

    fn desktop(&mut self) -> Result<isize, Infallible> {
        Ok(1)
    }

    fn foreground(&mut self) -> Result<isize, Infallible> {
        Ok(10)
    }

    fn gui_thread(&mut self, _: &u32) -> Result<Option<(isize, isize)>, Infallible> {
        Ok(Some((10, 10)))
    }

    fn ghost_of(&mut self, _: &isize) -> Result<isize, Infallible> {
        Ok(0)
    }

    fn hung_of_ghost(&mut self, _: &isize) -> Result<isize, Infallible> {
        Ok(0)
    }

    fn hung_app(&mut self, _: &isize) -> Result<bool, Infallible> {
        Ok(false)
    }

    fn input_desktop_opens(&mut self) -> Result<bool, Infallible> {
        Ok(true)
    }
}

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
        api.open(&7).unwrap().unwrap();
        assert!(api.abandoned().unwrap());
    });
    let mut replayed = Replayed::new(turns);
    assert!(!replayed.abandoned().unwrap(), "no refusal before the open");
    assert!(replayed.open(&7).unwrap().is_ok());
    assert!(replayed.abandoned().unwrap(), "the refusal after it");
    assert!(!replayed.abandoned().unwrap(), "used once");
    let judge = judge.borrow();
    assert!(judge.misses.is_empty(), "{:?}", judge.misses);
    assert!(judge.departures.is_empty(), "{:?}", judge.departures);
}

/// What a session reads: process 7 opened twice, each with its creation
/// time, and a process that cannot be opened.
fn session<A: ProcessApi>(api: &mut A) -> Result<(u64, u64, i32), A::Miss> {
    let first = api.open(&7)?.unwrap();
    let created = api.created(&first)?.unwrap();
    drop(first);
    let again = api.open(&7)?.unwrap();
    let later = api.created(&again)?.unwrap();
    let refused = api.open(&0)?.unwrap_err();
    Ok((created, later, refused))
}

/// The world over what `record` wrote through a recorded API, with its
/// judge, in a turn of the writing thread that holds every line.
fn replaying(record: impl FnOnce(Recorded<Fake>)) -> (Turns, Rc<RefCell<Judge>>) {
    let (memory, lines) = Memory::start(LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    })
    .unwrap();
    record(Recorded::new(
        Fake::default(),
        Box::leak(Box::new(verbatim_protocol::api::InputWriter::new(lines))),
    ));
    let process = Process::of(memory.log(&verbatim_protocol::api::Lines).unwrap());
    let thread = *process.threads.keys().next().unwrap();
    let judge = Rc::new(RefCell::new(Judge::default()));
    let mut world = World::new(Rc::new(process), Rc::clone(&judge));
    world.resume(thread, 0);
    (Turns(Rc::new(RefCell::new(world))), judge)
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
        api.open(&7).unwrap().unwrap();
    });
    let mut replayed = Replayed::new(turns);
    assert!(replayed.open(&7).unwrap().is_ok());
    assert!(
        replayed.open(&7).is_err(),
        "a second open was never recorded"
    );
    assert!(replayed.open(&8).is_err(), "process 8 was never opened");
    assert_eq!(
        judge.borrow().misses.len(),
        2,
        "{:?}",
        judge.borrow().misses
    );
}

/// Core's window reads replay through the typed calls as they ran: the
/// window in front, read for the focus, is process 7's program, with no
/// miss and no departure.
#[test]
fn cores_window_reads_replay_as_they_ran() {
    let read = |windows: &mut dyn FnMut() -> FocusWindowRead| format!("{:?}", windows());
    let mut recorded = None;
    let (turns, judge) = replaying(|api| {
        let mut windows = Composing::new(api);
        recorded = Some(read(&mut || windows.focus_window(Relation::Focus)));
    });
    let recorded = recorded.unwrap();
    assert!(recorded.starts_with("Program"), "{recorded}");
    let mut windows = Composing::new(Replayed::new(turns));
    assert_eq!(
        read(&mut || windows.focus_window(Relation::Focus)),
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
    let read = |windows: &mut dyn Windows| [windows.exit_code(Pid(7)), windows.exit_code(Pid(0))];
    let mut recorded = None;
    let (turns, judge) = replaying(|api| recorded = Some(read(&mut Composing::new(api))));
    assert_eq!(
        recorded,
        Some([ExitRead::Code(259), ExitRead::Unopened(-1)])
    );
    assert_eq!(
        Some(read(&mut Composing::new(Replayed::new(turns)))),
        recorded
    );
    let judge = judge.borrow();
    assert!(judge.misses.is_empty(), "{:?}", judge.misses);
    assert!(judge.departures.is_empty(), "{:?}", judge.departures);
}

/// An exit read the log lacks, of a child the shell never read, is a miss,
/// listed, and the child's end is unread, never a code.
#[test]
fn an_exit_code_the_log_lacks_is_a_miss() {
    let (turns, judge) = replaying(|api| {
        Composing::new(api).exit_code(Pid(7));
    });
    let read = Composing::new(Replayed::new(turns)).exit_code(Pid(8));
    assert_eq!(read, ExitRead::Missed);
    assert_eq!(read.end(), ChildEnd::Unread);
    assert_eq!(
        judge.borrow().misses.len(),
        1,
        "{:?}",
        judge.borrow().misses
    );
}
