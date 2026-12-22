//! The shared body of Core's items over an outside that notes what it is
//! asked, in order.

use std::convert::Infallible;

use verbatim_core_rewrite::{
    ChildKind, DumpAnswer, FocusWindowRead, IdleAnswer, Idleness, InUse, Input, LaunchTicket,
    Leaving, Path, Reply, Speech, StartWindow, ToChild, WindowRead,
};
use verbatim_input::FromHook;
use verbatim_model::stroke::{SentTransition, Stroke};
use verbatim_model::{
    CallerUtteranceId, Earcon, HookForeground, KeySeq, Pid, TraceId, UtteranceId, WindowHandle,
};
use verbatim_protocol::peer::end::EndWhy;
use verbatim_protocol::peer::recording::ToGuardian;
use verbatim_protocol::peer::{PeerGeneration, ProcessRun};
use verbatim_recording::recorder::testing::by;
use verbatim_recording::recorder::unrecorded;
use verbatim_windows_calls::api::{
    Hands, Injected, MenuAt, MenuPosted, Objects, Recorded, Sends, ShellApi, Signalled, TestFault,
};
use verbatim_windows_calls::json::Body;
use verbatim_windows_calls::utf16::Utf16;

use super::take;
use crate::inbox::{Control, Item, LaunchedChild, Parts, Read, Stop, Waking};
use crate::outside::{Defect, NotOpen, Outside, Told};
use crate::recording::{Answered, Recording};
use crate::serve::{ExitAsked, Lost, Steps, Taken};
use crate::start::Ignored;
use crate::{ExitRead, RunOpened, Windows};

#[derive(Debug)]
pub(crate) enum Noted {}

impl Parts for Noted {
    type Ticket = LaunchTicket;
    type Launched = LaunchedChild;
    type Exit = PeerGeneration;
    type Lost = Lost;
    type Reply = ();
}

/// An outside whose one closing child is process 4, its code read as `code`,
/// whose windows are all `hung` or none, and whose children's pipes are all
/// `open` or none.
pub(crate) struct Noting {
    code: ExitRead,
    closing: bool,
    pub(crate) hung: bool,
    pub(crate) open: bool,
    pub(crate) ready: Option<Utf16>,
    pub(crate) recording: Recording<(), ()>,
    ignored: Ignored<()>,
    seen: Seen,
    windows: Codes,
    acts: Recorded<Acts>,
}

/// What an outside was asked, in order.
type Seen = std::rc::Rc<std::cell::RefCell<Vec<String>>>;

pub(crate) struct Codes {
    code: ExitRead,
    hung: bool,
    seen: Seen,
}

/// Acts that note each, and of which Windows takes one key.
pub(crate) struct Acts {
    seen: Seen,
}

impl Objects for Acts {
    type Element = Infallible;
    type Range = Infallible;
    type Object = Infallible;
    type Ia2 = Infallible;
    type Process = Infallible;
    type Request = Infallible;
    type Walker = Infallible;
    type Condition = Infallible;
    type Pattern = Infallible;
    type Ending = Infallible;
    type Blob = Vec<u8>;
    type Miss = Infallible;
}

impl ShellApi for Acts {
    fn ready(&mut self, name: &Utf16) -> Result<Signalled, Infallible> {
        self.seen.borrow_mut().push(format!("set {}", name.lossy()));
        Ok(Signalled::Set)
    }

    fn fault(&mut self, _: &TestFault) -> Result<(), Infallible> {
        panic!("no effect is a fault")
    }

    fn send_keys(&mut self, keys: &Vec<SentTransition>) -> Result<Injected, Infallible> {
        self.seen.borrow_mut().push(format!("send {}", keys.len()));
        Ok(Injected::All(1))
    }

    fn release_at_exit(&mut self, strokes: &Vec<Stroke>) -> Result<Injected, Infallible> {
        let released = format!("release {}", strokes.len());
        self.seen.borrow_mut().push(released);
        Ok(Injected::All(1))
    }
}

impl Noting {
    pub(crate) fn new(code: ExitRead, closing: bool) -> Self {
        let seen = Seen::default();
        Self {
            code,
            closing,
            hung: false,
            open: true,
            ready: None,
            recording: Recording::Off,
            ignored: Ignored::none(),
            windows: Codes {
                code,
                hung: false,
                seen: Seen::clone(&seen),
            },
            acts: Recorded::new(
                Acts {
                    seen: Seen::clone(&seen),
                },
                unrecorded(),
            ),
            seen,
        }
    }

    fn see(&self, what: impl std::fmt::Debug) {
        self.seen.borrow_mut().push(format!("{what:?}"));
    }

    /// What was asked since the last call.
    pub(crate) fn seen(&self) -> Vec<String> {
        self.seen.take()
    }

    /// What taking `woken` gives, and what was asked of it.
    fn takes(mut self, woken: Waking<Noted>) -> (Vec<Input>, Vec<String>) {
        let Ok(Taken::Inputs(inputs)) = take(&mut self, woken, &reducer(), &by()) else {
            panic!("no thread is lost");
        };
        (inputs, self.seen.take())
    }
}

pub(crate) fn reducer() -> verbatim_core_rewrite::Reducer {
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

pub(crate) fn generation() -> PeerGeneration {
    PeerGeneration(verbatim_protocol::peer::fixtures::request(1))
}

impl Windows for Codes {
    type Miss = Infallible;

    fn hung(&mut self, _: WindowHandle) -> Result<bool, Infallible> {
        Ok(self.hung)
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
    type Acts = Recorded<Acts>;
    type Copying = ();
    type Exited = ExitAsked;

    fn stepped(&mut self) {
        panic!("no item or effect is a step")
    }

    fn published(&self) -> Option<HookForeground> {
        panic!("no item or effect publishes")
    }

    fn publish(&mut self, _: Option<HookForeground>) {
        panic!("no item or effect publishes")
    }

    fn applying(
        &mut self,
        trace: Option<TraceId>,
        apply: impl FnOnce(&mut Self) -> Result<(), ExitAsked>,
    ) -> Result<(), ExitAsked> {
        self.see(format_args!("effect of {trace:?}"));
        apply(self)
    }

    fn acts(&mut self) -> &mut Recorded<Acts> {
        &mut self.acts
    }

    fn ready_event(&self) -> Option<Utf16> {
        self.ready.clone()
    }

    fn windows(&mut self) -> (&mut Codes, &Ignored<()>) {
        self.windows.hung = self.hung;
        (&mut self.windows, &self.ignored)
    }

    fn show_menu(&mut self, at: MenuAt) -> Result<MenuPosted, Infallible> {
        self.see(at);
        Ok(MenuPosted::Taken)
    }

    fn ticket(&mut self, named: LaunchTicket) -> Result<LaunchTicket, ExitAsked> {
        Ok(named)
    }

    fn stray(&self) -> impl Fn(PeerGeneration) + Send + Sync + 'static {
        |_| {}
    }

    fn adopt(
        &mut self,
        _: PeerGeneration,
        launched: LaunchedChild,
        _: &impl Hands,
    ) -> (Pid, Option<Utf16>) {
        (launched.pid, launched.recording)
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

    fn watch(&mut self, run: ProcessRun, _: &impl Hands) {
        self.see(format_args!("watch {}", run.pid.get()));
    }

    fn close(&mut self, _: PeerGeneration, _: &impl Hands) -> Result<(), NotOpen> {
        self.see(format_args!("close"));
        if self.open { Ok(()) } else { Err(NotOpen) }
    }

    fn launch(&mut self, _: LaunchTicket, kind: ChildKind) {
        self.see(kind);
    }

    fn write(
        &mut self,
        _: PeerGeneration,
        message: ToChild,
        _: &Body,
        _: &impl Sends,
    ) -> Result<(), NotOpen> {
        match message {
            ToChild::Recording(told) => self.see(format_args!("tell {told:?}")),
            ToChild::Listener(_) | ToChild::Unassigned(_) | ToChild::Assigned(_) => {
                self.see(format_args!("write"));
            }
        }
        if self.open { Ok(()) } else { Err(NotOpen) }
    }

    fn say(&mut self, id: CallerUtteranceId, _: KeySeq, _: Speech, _: Path, _: &impl Hands) {
        self.see(id);
    }

    fn stop_speech(&mut self, _: &impl Hands) {
        self.see(format_args!("stop speech"));
    }

    fn drop_speech(&mut self, ids: Vec<UtteranceId>, _: &impl Hands) {
        self.see(ids);
    }

    fn after_speech(&mut self, _: IdleAnswer, _: &impl Hands) {
        self.see(format_args!("after speech"));
    }

    fn play(&mut self, earcon: Earcon, _: TraceId, _: &impl Hands) {
        self.see(earcon);
    }

    fn end_child(&mut self, _: PeerGeneration, why: EndWhy) {
        self.see(why);
    }

    fn stop_keys(&mut self) {
        self.see(format_args!("stop keys"));
    }

    fn lost(&mut self, _: Lost) -> Result<Lost, ExitAsked> {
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

    fn recording(&mut self) -> &mut Recording<(), ()> {
        &mut self.recording
    }

    fn open_readers(&self) -> Vec<PeerGeneration> {
        vec![generation()]
    }

    fn ask_guardian(&mut self, request: ToGuardian) {
        self.see(request);
    }

    fn begin_copying(&mut self, _: &Utf16, _: &impl Hands) {
        self.see(format_args!("begin copying"));
    }

    fn save_rests(&mut self, _: &Utf16) {
        self.see(format_args!("save rests"));
    }

    fn recording_told(&mut self, (): (), answer: Answered) {
        self.see(answer);
    }

    fn fault(&mut self, fault: &TestFault) -> Result<(), ExitAsked> {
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

/// Finalizing a recording reads the readers that ran as it began from the state
/// of Core's root part, but for one that Core had closed.
#[test]
fn a_root_part_names_its_readers_logs_to_finalizing() {
    use crate::checkpoint::{ChildFacts, ShellFacts, root_state};
    use verbatim_recording::ids::{LogId, ReaderRole};

    let one = std::num::NonZeroU32::MIN;
    let child = |pid, closed| ChildFacts {
        generation: generation(),
        log: LogId::Reader {
            role: ReaderRole::Outpost,
            pid: std::num::NonZeroU32::new(pid).expect("not zero"),
            generation: one,
            peer: generation().0.0,
        },
        next: one,
        closed,
    };
    let (open, closed) = (child(7, false), child(8, true));
    let runs = open.log;
    let state = root_state(
        &verbatim_core_rewrite::Saved::from_text(r#"{"core":1}"#.to_owned()),
        ShellFacts {
            recording: Recording::Off,
            children: vec![open, closed],
            ignored: &crate::start::Ignored::<u32>::none(),
        },
    )
    .expect("written");
    let children = verbatim_recording::finalize::children;
    assert_eq!(children(state.text()).expect("it reads"), [runs]);
    // A form of it that finalizing does not know is told, never read as none.
    let renamed = state.text().replace("closed", "shut");
    children(&renamed).expect_err("it says of no child whether it is closed");
}

/// Finalizing a recording reads a launch's item by its text alone, so it knows
/// each reader Core launched: the item is written as it reads it.
#[test]
fn a_launch_names_its_readers_log_to_finalizing() {
    use verbatim_recording::finalize::launched;
    use verbatim_recording::ids::{LogId, ReaderRole};

    let one = std::num::NonZeroU32::MIN;
    for (kind, role) in [
        (ChildKind::Listener, ReaderRole::Listener),
        (ChildKind::Outpost, ReaderRole::Outpost),
    ] {
        let peer = generation();
        let pid = Pid::of::<9>();
        let item = Item::<Noted>::Launched(
            LaunchTicket::fixture(peer),
            LaunchedChild {
                pid,
                kind,
                recording: None,
            },
        );
        let text = serde_json::to_string(&item).expect("its text");
        let id = LogId::Reader {
            role,
            pid: pid.into(),
            generation: one,
            peer: peer.0.0,
        };
        assert_eq!(launched(one, &text), Some(id));
    }
    let ended = Item::<Noted>::Ended(generation());
    let text = serde_json::to_string(&ended).expect("its text");
    assert_eq!(launched(one, &text), None);
}
