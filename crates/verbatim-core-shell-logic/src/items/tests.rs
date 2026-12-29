//! The shared body of Core's items over an outside that notes what it is
//! asked, in order.

use std::convert::Infallible;

use verbatim_config::dialog::{
    ChangeNumber, FromDialog, SaveFailure, SaveOutcome, ToDialog, WaitingKeep,
};
use verbatim_core::{
    ChildKind, DumpAnswer, Idleness, Input, LaunchTicket, Leaving, ReloadAnswer, Reply, ToChild,
};
use verbatim_input::FromHook;
use verbatim_input::{TableGeneration, ToHook};
use verbatim_model::stroke::{SentTransition, Stroke};
use verbatim_model::{HookForeground, Pid, ThreadId, TraceId, WindowHandle};
use verbatim_protocol::peer::end::EndWhy;
use verbatim_protocol::peer::{PeerGeneration, ProcessRun};
use verbatim_recording::recorder::testing::by;
use verbatim_recording::recorder::unrecorded;
use verbatim_speech::reducer::FromCore;
use verbatim_speech::{EventSound, Renderer};
use verbatim_windows_calls::api::desk::{Desk, Process, Window};
use verbatim_windows_calls::api::{
    Hands, Injected, MenuAt, MenuPosted, Misses, Recorded, Sends, ShellApi, Signalled, TestFault,
    WindowOwner,
};
use verbatim_windows_calls::json::Body;
use verbatim_windows_calls::utf16::Utf16;

use super::take;
use crate::act::{Acted, ToAudio};
use crate::inbox::{Control, Item, LaunchedChild, Parts, Read, Stop, Waking};
use crate::outside::{Defect, NotOpen, Outside, Told};
use crate::recording::{Recording, RecordingAct};
use crate::serve::{Lost, Steps, Taken};
use crate::start::Ignored;
use crate::{Composing, ExitRead};
use verbatim_core::{Exit, ModulesTicket};

#[derive(Debug)]
pub(crate) enum Noted {}

impl Parts for Noted {
    type Ticket = LaunchTicket;
    type ModulesTicket = ModulesTicket;
    type Launched = LaunchedChild;
    type Exit = PeerGeneration;
    type Lost = Lost;
    type Reply = ();
}

/// An outside whose one closing child is process 4, its code read as `code`,
/// whose window [`WINDOW`] is not hung, and whose children's pipes are all
/// `open` or none.
pub(crate) struct Noting {
    code: ExitRead,
    closing: bool,
    pub(crate) open: bool,
    pub(crate) ready: Option<Utf16>,
    pub(crate) recording: Recording<(), ()>,
    ignored: Ignored<()>,
    pub(crate) renderer: Renderer,
    pub(crate) given: Given,
    /// The gain of each sound played or said, in order.
    pub(crate) gains: Vec<f64>,
    seen: Seen,
    windows: Reads,
    acts: Recorded<Acts>,
}

/// How a test gives an outside its items and effects.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Given {
    /// One at a time, so none steps or publishes.
    Singly,
    /// By Core's loop, each step's effects after it.
    InSteps,
}

/// What an outside was asked, in order.
type Seen = std::rc::Rc<std::cell::RefCell<Vec<String>>>;

/// Core's reads over a scripted desktop.
type Reads = Composing<Recorded<Desk>>;

/// The window a test's request is on.
pub(crate) const WINDOW: WindowHandle = WindowHandle::of::<7>();

/// A desktop of [`WINDOW`], hung or not, and of the closing child, its code read
/// as `code`, whose opening is noted in `seen`; Core's own program is refused.
fn desk(code: ExitRead, hung: bool, seen: &Seen) -> Reads {
    let owner = WindowOwner {
        thread: ThreadId::new(5).expect("not zero"),
        process: RUN.pid,
    };
    let window = Window {
        hung,
        ..Window::top("Notepad", owner, WINDOW)
    };
    let runs = Process::runs(1);
    let child = match code {
        ExitRead::Code(code) => Process {
            exit: Some(Ok(code)),
            ..runs
        },
        ExitRead::Unopened(code) => Process::refused(code),
        ExitRead::Unread(code) => Process {
            exit: Some(Err(code)),
            ..runs
        },
    };
    let seen = Seen::clone(seen);
    let desk = Desk::new()
        .with(WINDOW, window)
        .running(CHILD, child)
        .running(RUN.pid, Process::refused(ACCESS_DENIED))
        .telling_opened(move |pid| {
            if pid == CHILD {
                seen.borrow_mut().push(format!("read {}", pid.get()));
            }
        });
    Composing::new(Recorded::new(desk, unrecorded()))
}

/// Acts that note each, and of which Windows takes one key.
pub(crate) struct Acts {
    seen: Seen,
}

impl Misses for Acts {
    type Miss = Infallible;
}

impl verbatim_windows_calls::api::Live for Acts {}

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
            open: true,
            ready: None,
            recording: Recording::Off,
            ignored: Ignored::none(),
            renderer: Renderer::builtin(),
            given: Given::Singly,
            gains: Vec::new(),
            windows: desk(code, false, &seen),
            acts: Recorded::new(
                Acts {
                    seen: Seen::clone(&seen),
                },
                unrecorded(),
            ),
            seen,
        }
    }

    /// With [`WINDOW`] hung or not.
    pub(crate) fn hung(mut self, hung: bool) -> Self {
        self.windows = desk(self.code, hung, &self.seen);
        self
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

pub(crate) fn reducer() -> verbatim_core::Reducer {
    reducer_of(verbatim_config::Settings::default())
}

/// Core with the settings file `settings`.
pub(crate) fn reducer_of(settings: verbatim_config::Settings) -> verbatim_core::Reducer {
    let start = verbatim_core::ReducerStart {
        settings,
        ..verbatim_core::ReducerStart::of_test()
    };
    verbatim_core::Reducer::new(verbatim_protocol::peer::Time(0), start)
}

/// `E_ACCESSDENIED`.
const ACCESS_DENIED: i32 = 0x8007_0005_u32.cast_signed();

/// The closing child's process.
const CHILD: Pid = Pid::of::<4>();

const RUN: ProcessRun = ProcessRun {
    pid: Pid::of::<7>(),
    created: 1,
};

pub(crate) fn generation() -> PeerGeneration {
    PeerGeneration(verbatim_protocol::peer::fixtures::request(1))
}

impl Outside for Noting {
    type Parts = Noted;
    type Miss = Infallible;
    type Windows = Reads;
    type Process = ();
    type Acts = Recorded<Acts>;
    type Copying = ();
    type Judged = ();
    type Exited = Exit;

    fn stepped(&mut self) {
        assert_eq!(self.given, Given::InSteps, "no item or effect is a step");
    }

    fn published(&self) -> Option<HookForeground> {
        assert_eq!(self.given, Given::InSteps, "no item or effect publishes");
        None
    }

    fn table_generation(&self) -> TableGeneration {
        TableGeneration::FIRST
    }

    fn hook(&mut self, told: ToHook, _: Acted) {
        match told {
            ToHook::HookView(_) => panic!("no item or effect publishes"),
            ToHook::HookTable(table) => self.see(format_args!("table {}", table.generation)),
            ToHook::StopKeys => self.see(format_args!("stop keys")),
        }
    }

    fn applying(
        &mut self,
        trace: Option<TraceId>,
        apply: impl FnOnce(&mut Self) -> Result<(), Exit>,
    ) -> Result<(), Exit> {
        self.see(format_args!("effect of {trace:?}"));
        apply(self)
    }

    fn acts(&mut self) -> &mut Recorded<Acts> {
        &mut self.acts
    }

    fn ready_event(&self) -> Option<Utf16> {
        self.ready.clone()
    }

    fn windows(&mut self) -> (&mut Reads, &Ignored<()>) {
        (&mut self.windows, &self.ignored)
    }

    fn show_menu(&mut self, at: MenuAt) -> Result<MenuPosted, Infallible> {
        self.see(at);
        Ok(MenuPosted::Taken)
    }

    fn tell_dialog(&mut self, told: Box<ToDialog>) -> Result<MenuPosted, Infallible> {
        self.see(told);
        Ok(MenuPosted::Taken)
    }

    fn ticket(&mut self, named: LaunchTicket) -> Result<LaunchTicket, Exit> {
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
        self.closing.then_some(CHILD)
    }

    fn ended(&mut self, _: PeerGeneration, pid: Pid, read: ExitRead) {
        assert_eq!(read, self.code);
        self.see(format_args!("ended {}", pid.get()));
    }

    fn unwatch(&mut self, run: ProcessRun, _: Acted) {
        self.see(format_args!("unwatch {}", run.pid.get()));
    }

    fn watch(&mut self, run: ProcessRun, _: Acted, _: &impl Hands) {
        self.see(format_args!("watch {}", run.pid.get()));
    }

    fn close(&mut self, _: PeerGeneration, _: Acted, _: &impl Hands) -> Result<(), NotOpen> {
        self.see(format_args!("close"));
        if self.open { Ok(()) } else { Err(NotOpen) }
    }

    fn launch(&mut self, _: LaunchTicket, kind: ChildKind, _: Acted) {
        self.see(kind);
    }

    fn read_modules(&mut self, _: ModulesTicket, _: Acted) {
        self.see("read modules");
    }

    fn modules_ticket(&mut self, named: ModulesTicket) -> Result<ModulesTicket, Exit> {
        Ok(named)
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
            ToChild::UnstartedListener(_)
            | ToChild::Listener(_)
            | ToChild::Unassigned(_)
            | ToChild::Assigned(_) => {
                self.see(format_args!("write"));
            }
        }
        if self.open { Ok(()) } else { Err(NotOpen) }
    }

    fn renderer(&mut self) -> &mut Renderer {
        &mut self.renderer
    }

    fn speech(&mut self, told: FromCore, _: &impl Hands) {
        let said = match told {
            FromCore::Say(said) => said,
            FromCore::Asked(ask) => return self.see(ask),
        };
        self.see(said.handed.id());
        let said = serde_json::to_value(&said.handed).expect("plain data");
        let items = said.pointer("/sequence/items").and_then(|it| it.as_array());
        let gain = |item: &serde_json::Value| item.pointer("/Sound/gain")?.as_f64();
        self.gains
            .extend(items.into_iter().flatten().filter_map(gain));
    }

    fn save(&mut self, settings: verbatim_config::Settings, keep: Option<WaitingKeep>, _: Acted) {
        self.see(format_args!("save {settings:?} for {keep:?}"));
    }

    fn play(&mut self, sound: EventSound) {
        self.see(sound.indication());
        self.gains.push(sound.cue().gain.into());
    }

    fn audio(&mut self, told: ToAudio, _: Acted) {
        self.see(told);
    }

    fn end_child(&mut self, _: PeerGeneration, why: EndWhy, _: Acted) {
        self.see(why);
    }

    fn lost(&mut self, _: Lost) -> Result<Lost, Exit> {
        Ok(Lost::GuiLoopEnded)
    }

    fn read(&mut self, _: Read<()>, _: &impl Steps) {}

    fn idle(&mut self, (): ()) -> Reply<Idleness> {
        Reply::new(|_| {})
    }

    fn tree(&mut self, (): ()) -> Reply<DumpAnswer> {
        Reply::new(|_| {})
    }

    fn reload(&mut self, (): ()) -> Reply<ReloadAnswer> {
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

    fn begin_copying(&mut self, _: &Utf16, _: &impl Hands) -> ((), ()) {
        self.see(format_args!("begin copying"));
        ((), ())
    }

    fn record(&mut self, act: RecordingAct<(), ()>) {
        match act {
            RecordingAct::AskGuardian(request) => self.see(request),
            RecordingAct::RecordSound(_) => self.see(format_args!("record sound")),
            RecordingAct::SaveRests { .. } => self.see(format_args!("save rests")),
            RecordingAct::Told { reply, answer } => match reply {
                Some(()) => self.see(answer),
                None => self.see(format_args!("log {answer:?}")),
            },
        }
    }

    fn fault(&mut self, fault: &TestFault) -> Result<(), Exit> {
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

/// What the settings dialog says, and the saver's and the audio thread's words on its
/// changes, are the reducer's as they came.
#[test]
fn the_dialogs_items_are_the_reducers() {
    let taken = |item| Noting::new(ExitRead::Code(0), false).takes(Waking::Item(item));
    let (inputs, _) = taken(Item::Dialog(FromDialog::Cancel));
    assert!(
        matches!(inputs.as_slice(), [Input::Dialog(FromDialog::Cancel)]),
        "{inputs:?}"
    );
    let (inputs, _) = taken(Item::BlockedByBox);
    assert!(
        matches!(
            inputs.as_slice(),
            [Input::Say(verbatim_model::Message::DialogRequiresResponse)]
        ),
        "{inputs:?}"
    );
    let waited = verbatim_protocol::peer::NonEmpty::one(WaitingKeep::Whole(ChangeNumber(
        std::num::NonZeroU64::MIN,
    )));
    let (inputs, _) = taken(Item::Saved {
        keeps: waited.clone(),
        written: SaveOutcome::Failed(SaveFailure::Other),
    });
    assert!(
        matches!(inputs.as_slice(), [Input::Saved { keeps, written: SaveOutcome::Failed(SaveFailure::Other) }] if *keeps == waited),
        "{inputs:?}"
    );
    let request = verbatim_protocol::peer::fixtures::request(3);
    for opened in [true, false] {
        let (inputs, _) = taken(Item::DeviceOpened { request, opened });
        assert!(
            matches!(
                inputs.as_slice(),
                [Input::DeviceOpened { request: of, opened: came }] if (*of, *came) == (request, opened)
            ),
            "{inputs:?}"
        );
    }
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
