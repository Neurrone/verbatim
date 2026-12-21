//! The shared body of Core's items over an outside that notes what it is
//! asked, in order.

use std::convert::Infallible;

use verbatim_core_rewrite::{
    DumpAnswer, FocusWindowRead, Idleness, InUse, Input, LaunchTicket, Leaving, Reply, StartWindow,
    WindowRead,
};
use verbatim_input::FromHook;
use verbatim_model::{Pid, WindowHandle};
use verbatim_protocol::peer::end::EndWhy;
use verbatim_protocol::peer::{PeerGeneration, ProcessRun};
use verbatim_recording::recorder::testing::by;
use verbatim_windows_calls::api::{Hands, MenuAt, MenuPosted, TestFault};

use super::take;
use crate::inbox::{Control, Item, LaunchedChild, Parts, Read, Stop, UnreadThread, Waking};
use crate::outside::{Defect, Outside, Told};
use crate::serve::{Lost, Steps, Taken};
use crate::start::Ignored;
use crate::{ExitRead, RunOpened, Windows};

#[derive(Debug)]
enum Noted {}

impl Parts for Noted {
    type Ticket = LaunchTicket;
    type Launched = LaunchedChild;
    type Exit = PeerGeneration;
    type Lost = UnreadThread;
    type Reply = ();
}

/// An outside whose one closing child is process 4, its code read as `code`.
struct Noting {
    code: ExitRead,
    closing: bool,
    ignored: Ignored<()>,
    seen: std::rc::Rc<std::cell::RefCell<Vec<String>>>,
    windows: Codes,
}

struct Codes {
    code: ExitRead,
    seen: std::rc::Rc<std::cell::RefCell<Vec<String>>>,
}

impl Noting {
    fn new(code: ExitRead, closing: bool) -> Self {
        let seen = std::rc::Rc::default();
        Self {
            code,
            closing,
            ignored: Ignored::none(),
            windows: Codes {
                code,
                seen: std::rc::Rc::clone(&seen),
            },
            seen,
        }
    }

    fn see(&self, what: impl std::fmt::Debug) {
        self.seen.borrow_mut().push(format!("{what:?}"));
    }

    /// What taking `woken` gives, and what was asked of it.
    fn takes(mut self, woken: Waking<Noted>) -> (Vec<Input>, Vec<String>) {
        let Ok(Taken::Inputs(inputs)) = take(&mut self, woken, &reducer(), &by()) else {
            panic!("no thread is lost");
        };
        (inputs, self.seen.take())
    }
}

fn reducer() -> verbatim_core_rewrite::Reducer {
    verbatim_core_rewrite::Reducer::new(
        verbatim_protocol::peer::Time(0),
        &verbatim_model::ReaderSettings::default(),
        RUN,
        std::num::NonZeroU32::MIN,
        verbatim_core_rewrite::Integrity::Unreadable,
    )
}

const RUN: ProcessRun = ProcessRun {
    pid: Pid::of::<7>(),
    created: 1,
};

fn generation() -> PeerGeneration {
    PeerGeneration(verbatim_protocol::peer::fixtures::request(1))
}

impl Windows for Codes {
    type Miss = Infallible;

    fn hung(&mut self, _: WindowHandle) -> Result<bool, Infallible> {
        panic!("no item asks")
    }

    fn in_use(&mut self) -> Result<Option<InUse>, Infallible> {
        panic!("no item asks")
    }

    fn event_window(
        &mut self,
        _: WindowHandle,
        _: &dyn Fn(Pid) -> bool,
    ) -> Result<WindowRead, Infallible> {
        panic!("no item asks")
    }

    fn focus_window(&mut self, _: StartWindow) -> Result<FocusWindowRead, Infallible> {
        panic!("no item asks")
    }

    fn foreground_window(&mut self) -> Result<Option<WindowHandle>, Infallible> {
        panic!("no item asks")
    }

    fn open_run(&mut self, _: ProcessRun) -> Result<RunOpened, Infallible> {
        panic!("no item asks")
    }

    fn exit_code(&mut self, pid: Pid) -> Result<ExitRead, Infallible> {
        self.seen.borrow_mut().push(format!("read {}", pid.get()));
        Ok(self.code)
    }
}

impl Outside for Noting {
    type Parts = Noted;
    type Miss = Infallible;
    type Windows = Codes;
    type Process = ();
    type Exited = Infallible;

    fn windows(&mut self) -> (&mut Codes, &Ignored<()>) {
        (&mut self.windows, &self.ignored)
    }

    fn show_menu(&mut self, at: MenuAt) -> Result<MenuPosted, Infallible> {
        self.see(at);
        Ok(MenuPosted::Taken)
    }

    fn ticket(&mut self, named: LaunchTicket) -> Result<LaunchTicket, Infallible> {
        Ok(named)
    }

    fn stray(&self) -> impl Fn(PeerGeneration) + Send + Sync + 'static {
        |_| {}
    }

    fn adopt(&mut self, _: PeerGeneration, launched: LaunchedChild, _: &impl Hands) -> Pid {
        launched.pid
    }

    fn exiting(&self, _: PeerGeneration) -> Option<Pid> {
        self.closing.then_some(Pid::of::<4>())
    }

    fn ended(&mut self, _: PeerGeneration, pid: Pid, read: ExitRead) {
        assert_eq!(read, self.code);
        self.see(format_args!("ended {}", pid.get()));
    }

    fn unwatch(&mut self, run: ProcessRun) {
        self.see(format_args!("unwatch {}", run.pid.get()));
    }

    fn close(&mut self, _: PeerGeneration, _: &impl Hands) {
        self.see(format_args!("close"));
    }

    fn end_child(&mut self, _: PeerGeneration, why: EndWhy) {
        self.see(why);
    }

    fn stop_keys(&mut self) {
        self.see(format_args!("stop keys"));
    }

    fn lost(&mut self, _: UnreadThread) -> Result<Lost, Infallible> {
        Ok(Lost::GuiLoopEnded)
    }

    fn read(&mut self, _: Read<()>, _: &impl Steps) {}

    fn idle(&mut self, (): ()) -> Reply<Idleness> {
        Reply::new(|_| {})
    }

    fn tree(&mut self, (): ()) -> Reply<DumpAnswer> {
        Reply::new(|_| {})
    }

    fn menu_told(&mut self, (): (), posted: MenuPosted) {
        self.see(posted);
    }

    fn dump(&mut self, (): ()) {}

    fn fault(&mut self, fault: &TestFault) -> Result<(), Infallible> {
        self.see(fault);
        Ok(())
    }

    fn tell(&mut self, told: Told) {
        self.see(told);
    }

    fn defect(&mut self, defect: Defect) {
        self.see(defect);
    }
}

/// A closing child's code is read before what it left is let go, which
/// frees its id; a code that cannot be read is an end that names the miss,
/// stepped at once.
#[test]
fn an_exits_code_is_read_before_the_child_is_let_go() {
    for (code, end) in [
        (ExitRead::Unopened(5), "Unread"),
        (ExitRead::Code(0), "PipeClosed"),
    ] {
        let (inputs, seen) =
            Noting::new(code, true).takes(Waking::Item(Item::Exited(generation())));
        let [Input::Exited(from, exited)] = inputs.as_slice() else {
            panic!("{inputs:?}");
        };
        assert_eq!(*from, generation());
        assert!(format!("{exited:?}").contains(end), "{exited:?}");
        assert_eq!(seen, ["read 4", "ended 4"]);
    }
}

/// An exit for no closing child is a defect and no input.
#[test]
fn an_exit_for_no_closing_child_is_a_defect_alone() {
    let woken = Waking::Item(Item::Exited(generation()));
    let (inputs, seen) = Noting::new(ExitRead::Code(0), false).takes(woken);
    assert!(inputs.is_empty(), "{inputs:?}");
    assert_eq!(
        seen,
        [format!("{:?}", Defect::NoClosingChild(generation()))]
    );
}

/// Each quit stops the hook, and says how Core leaves.
#[test]
fn every_quit_stops_the_hook() {
    for (item, leaving) in [
        (Item::Stop(Stop::Quit), Leaving::Quit),
        (Item::Stop(Stop::Replaced), Leaving::Replaced),
        (Item::Quit, Leaving::Quit),
        (Item::Control(Control::Quit), Leaving::Quit),
    ] {
        let (inputs, seen) = Noting::new(ExitRead::Code(0), false).takes(Waking::Item(item));
        assert!(
            matches!(inputs.as_slice(), [Input::Quit(left)] if *left == leaving),
            "{inputs:?}"
        );
        assert_eq!(seen.last().map(String::as_str), Some("stop keys"));
    }
}

/// A refused wake is said and steps nothing; a stray child is closed, then
/// ended as unwanted; a run's exit is an input whether or not it is watched.
#[test]
fn an_item_of_the_shells_own_steps_only_what_the_reducer_is_told() {
    let taken = |woken| Noting::new(ExitRead::Code(0), false).takes(woken);
    let refused = FromHook::WakeRefused { os_error: Some(8) };
    let (inputs, seen) = taken(Waking::Hooked(refused));
    assert!(inputs.is_empty(), "{inputs:?}");
    assert_eq!(seen, ["WakeRefused { os_error: Some(8) }"]);
    let (inputs, seen) = taken(Waking::Item(Item::Strayed(generation())));
    assert!(inputs.is_empty(), "{inputs:?}");
    assert_eq!(seen, ["close", "Unwanted"]);
    let (inputs, seen) = taken(Waking::Item(Item::ProgramExited(RUN)));
    assert!(
        matches!(inputs.as_slice(), [Input::ProgramExited(run)] if *run == RUN),
        "{inputs:?}"
    );
    assert_eq!(seen, ["unwatch 7"]);
}
