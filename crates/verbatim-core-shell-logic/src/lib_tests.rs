//! Core's shell's reads composed over a stand-in for Windows' window and
//! process reads: a desktop of windows and processes that answers each raw
//! call from its state, as Windows does, so each test names the desktop
//! and the read it makes of it.

use std::collections::BTreeMap;
use std::convert::Infallible;

use verbatim_core_rewrite::{
    FocusWindowRead, InUse, Input, Integrity, StartWindow, Unopened, WindowRead,
};
use verbatim_model::window::ServingProcess;
use verbatim_model::{Pid, ThreadId, WindowHandle};
use verbatim_protocol::peer::end::ChildEnd;
use verbatim_protocol::peer::fixtures::request;
use verbatim_protocol::peer::{PeerGeneration, ProcessKey, ProcessRun};
use verbatim_recording::recorder::unrecorded;
use verbatim_windows_calls::api::{
    Ancestor, GuiThreadOf, Misses, ProcessApi, ProcessObjects, Recorded, ThreadWindows,
    WindowOwner, WindowsApi,
};
use verbatim_windows_calls::utf16::Utf16;

use super::{Composing, ExitRead, RunOpened, Windows, check, live};

/// `E_ACCESSDENIED`.
const ACCESS_DENIED: i32 = 0x8007_0005_u32.cast_signed();
/// `ERROR_INVALID_PARAMETER` as an `HRESULT`: no process has the id.
const NO_PROCESS: i32 = 0x8007_0057_u32.cast_signed();
/// `ERROR_GEN_FAILURE` as an `HRESULT`: a failure that says nothing of
/// whether the process runs.
const GEN_FAILURE: i32 = 0x8007_001F_u32.cast_signed();

const DESKTOP: WindowHandle = WindowHandle::of::<0x10>();

fn thread(id: u32) -> ThreadId {
    ThreadId::new(id).unwrap()
}

/// A window on the stand-in desktop.
#[derive(Clone, Debug)]
struct Window {
    class: &'static str,
    owner: WindowOwner,
    root: WindowHandle,
    root_owner: WindowHandle,
    /// The ghost Windows shows in its place, when its application is hung.
    ghost: Option<WindowHandle>,
    hung: bool,
}

/// A process on the stand-in desktop.
#[derive(Clone, Copy, Debug)]
struct Process {
    /// `OpenProcess`'s failure, when it fails.
    refused: Option<i32>,
    created: u64,
    exited: bool,
    code: Result<u32, i32>,
    integrity: Option<u32>,
}

/// The stand-in desktop: the windows, the ghosts standing for hung ones,
/// the window in front, each thread's focus window, and the processes.
#[derive(Debug, Default)]
struct Desk {
    windows: BTreeMap<WindowHandle, Window>,
    /// Each ghost window and the hung window it stands for.
    ghosts: BTreeMap<WindowHandle, WindowHandle>,
    foreground: Option<WindowHandle>,
    focus: BTreeMap<ThreadId, WindowHandle>,
    processes: BTreeMap<Pid, Process>,
}

impl Desk {
    /// A desktop whose desktop window exists, owned by thread 1 of
    /// process 1.
    fn new() -> Self {
        let mut desk = Self::default();
        desk.windows.insert(DESKTOP, top("#32769", 1, 1, DESKTOP));
        desk
    }

    fn with(mut self, handle: WindowHandle, window: Window) -> Self {
        self.windows.insert(handle, window);
        self
    }

    fn in_front(mut self, window: WindowHandle) -> Self {
        self.foreground = Some(window);
        self
    }

    fn focused(mut self, on: ThreadId, window: WindowHandle) -> Self {
        self.focus.insert(on, window);
        self
    }

    fn ghosted(mut self, ghost: WindowHandle, hung: WindowHandle) -> Self {
        self.windows.get_mut(&hung).unwrap().ghost = Some(ghost);
        self.ghosts.insert(ghost, hung);
        self
    }

    fn running(mut self, pid: Pid, process: Process) -> Self {
        self.processes.insert(pid, process);
        self
    }

    fn window(&self, window: WindowHandle) -> Option<&Window> {
        self.windows.get(&window)
    }
}

/// A top-level window of class `class`, owned by `thread` of `process`.
fn top(class: &'static str, thread_id: u32, process: u32, handle: WindowHandle) -> Window {
    Window {
        class,
        owner: WindowOwner {
            thread: thread(thread_id),
            process: Pid::try_from(process).expect("a process"),
        },
        root: handle,
        root_owner: handle,
        ghost: None,
        hung: false,
    }
}

/// A process created at `created` that runs.
const fn runs(created: u64) -> Process {
    Process {
        refused: None,
        created,
        exited: false,
        code: Ok(259),
        integrity: Some(0x2000),
    }
}

impl Misses for Desk {
    type Miss = Infallible;
}

impl verbatim_windows_calls::api::Live for Desk {}

impl ProcessObjects for Desk {
    type Process = Pid;
}

impl WindowsApi for Desk {
    fn is_window(&mut self, window: &WindowHandle) -> Result<bool, Infallible> {
        Ok(self.windows.contains_key(window))
    }

    fn class_name(&mut self, window: &WindowHandle) -> Result<Result<Utf16, i32>, Infallible> {
        Ok(Ok(Utf16::from(self.window(*window).unwrap().class)))
    }

    fn owner(&mut self, window: &WindowHandle) -> Result<Option<WindowOwner>, Infallible> {
        Ok(self.window(*window).map(|window| window.owner))
    }

    fn console_host(&mut self, _: &Pid) -> Result<Option<Pid>, Infallible> {
        // A console host no client's read can name.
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

    fn control_id(&mut self, _: &WindowHandle) -> Result<i32, Infallible> {
        Ok(0)
    }

    fn text(&mut self, _: &WindowHandle) -> Result<Result<Utf16, i32>, Infallible> {
        Ok(Ok(Utf16::from("")))
    }

    fn ancestor(
        &mut self,
        window: &WindowHandle,
        which: &Ancestor,
    ) -> Result<Option<WindowHandle>, Infallible> {
        Ok(self.window(*window).and_then(|window| match which {
            Ancestor::Parent => (window.root != DESKTOP).then_some(DESKTOP),
            Ancestor::Root => Some(window.root),
            Ancestor::RootOwner => Some(window.root_owner),
        }))
    }

    fn previous_window(&mut self, _: &WindowHandle) -> Result<Option<WindowHandle>, Infallible> {
        Ok(None)
    }

    fn next_window(&mut self, _: &WindowHandle) -> Result<Option<WindowHandle>, Infallible> {
        Ok(None)
    }

    fn top_child(&mut self, _: &WindowHandle) -> Result<Option<WindowHandle>, Infallible> {
        Ok(None)
    }

    fn desktop(&mut self) -> Result<Option<WindowHandle>, Infallible> {
        Ok(Some(DESKTOP))
    }

    fn foreground(&mut self) -> Result<Option<WindowHandle>, Infallible> {
        Ok(self.foreground)
    }

    fn gui_thread(&mut self, of: &GuiThreadOf) -> Result<Option<ThreadWindows>, Infallible> {
        let on = match of {
            GuiThreadOf::Of(on) => Some(*on),
            GuiThreadOf::Foreground => self
                .foreground
                .and_then(|front| self.window(front))
                .map(|front| front.owner.thread),
        };
        Ok(on.map(|on| ThreadWindows {
            active: self.foreground,
            focus: self.focus.get(&on).copied(),
            blinking_caret: None,
        }))
    }

    fn ghost_of(&mut self, window: &WindowHandle) -> Result<Option<WindowHandle>, Infallible> {
        Ok(self.window(*window).and_then(|window| window.ghost))
    }

    fn hung_of_ghost(&mut self, window: &WindowHandle) -> Result<Option<WindowHandle>, Infallible> {
        Ok(self.ghosts.get(window).copied())
    }

    fn hung_app(&mut self, window: &WindowHandle) -> Result<bool, Infallible> {
        Ok(self.window(*window).is_some_and(|window| window.hung))
    }

    fn input_desktop_opens(&mut self) -> Result<bool, Infallible> {
        Ok(true)
    }
}

impl ProcessApi for Desk {
    fn open(&mut self, pid: &Pid) -> Result<Result<Pid, i32>, Infallible> {
        Ok(match self.processes.get(pid) {
            None => Err(NO_PROCESS),
            Some(Process {
                refused: Some(code),
                ..
            }) => Err(*code),
            Some(_) => Ok(*pid),
        })
    }

    fn exit_code(&mut self, pid: &Pid) -> Result<Result<u32, i32>, Infallible> {
        Ok(self.processes[pid].code)
    }

    fn created(&mut self, pid: &Pid) -> Result<Result<u64, i32>, Infallible> {
        Ok(Ok(self.processes[pid].created))
    }

    fn image(&mut self, pid: &Pid) -> Result<Result<Utf16, i32>, Infallible> {
        Ok(Ok(Utf16::from(
            format!("C:\\Programs\\App{}.exe", pid.get()).as_str(),
        )))
    }

    fn has_exited(&mut self, pid: &Pid) -> Result<Result<bool, i32>, Infallible> {
        Ok(Ok(self.processes[pid].exited))
    }

    fn integrity(&mut self, pid: &Pid) -> Result<Option<u32>, Infallible> {
        Ok(self.processes[pid].integrity)
    }
}

const EDITOR: WindowHandle = WindowHandle::of::<0x100>();
const DIALOG: WindowHandle = WindowHandle::of::<0x200>();
const GHOST: WindowHandle = WindowHandle::of::<0x300>();
const EDIT: WindowHandle = WindowHandle::of::<0x400>();
const GONE: WindowHandle = WindowHandle::of::<0x999>();

/// The reads composed over `desk`, whose calls are recorded nowhere.
fn composing(desk: Desk) -> Composing<Recorded<Desk>> {
    Composing::new(Recorded::new(desk, unrecorded()))
}

/// An editor of thread 5 of process 7 in front, with a dialog it owns, of
/// the same thread, holding the keyboard focus.
fn editor_with_dialog() -> Desk {
    let mut dialog = top("#32770", 5, 7, DIALOG);
    dialog.root_owner = EDITOR;
    Desk::new()
        .with(EDITOR, top("Notepad", 5, 7, EDITOR))
        .with(DIALOG, dialog)
        .in_front(DIALOG)
        .focused(thread(5), DIALOG)
        .running(Pid::of::<7>(), runs(70))
}

/// A hung window is hung whether it is asked of itself or of the ghost
/// Windows shows in its place; a readable window and one gone are not.
#[test]
fn a_ghost_is_judged_hung_as_the_window_it_stands_for() {
    let mut hung = top("Notepad", 5, 7, EDITOR);
    hung.hung = true;
    let desk = Desk::new()
        .with(EDITOR, hung)
        .with(GHOST, top("Ghost", 2, 1, GHOST))
        .ghosted(GHOST, EDITOR)
        .with(DIALOG, top("#32770", 6, 8, DIALOG));
    let mut windows = composing(desk);
    assert_eq!(
        [EDITOR, GHOST, DIALOG, GONE].map(|window| live(windows.hung(window))),
        [true, true, false, false]
    );
}

/// What is in use is the root owner of the window in front and the thread
/// of the window with the keyboard focus.
#[test]
fn in_use_is_the_front_windows_root_owner_and_the_focus_thread() {
    // The focus is a window of another thread, as in a process whose
    // dialog runs its own thread.
    let desk = editor_with_dialog()
        .with(EDIT, top("Edit", 9, 7, EDIT))
        .focused(thread(5), EDIT);
    assert_eq!(
        live(composing(desk).in_use()),
        Some(InUse::new(EDITOR, thread(9)))
    );
}

/// With no focus window, the thread in use is the front window's own; with
/// no window in front, nothing is in use.
#[test]
fn in_use_with_no_focus_window_is_the_front_windows_thread() {
    let mut desk = editor_with_dialog();
    desk.focus.clear();
    assert_eq!(
        live(composing(desk).in_use()),
        Some(InUse::new(EDITOR, thread(5)))
    );
    let mut desk = editor_with_dialog();
    desk.foreground = None;
    assert_eq!(live(composing(desk).in_use()), None);
}

/// A ghost in front is in use as the hung window it stands for.
#[test]
fn a_ghost_in_front_is_in_use_as_its_hung_window() {
    let desk = Desk::new()
        .with(EDITOR, top("Notepad", 5, 7, EDITOR))
        .with(GHOST, top("Ghost", 2, 1, GHOST))
        .ghosted(GHOST, EDITOR)
        .in_front(GHOST);
    assert_eq!(
        live(composing(desk).in_use()),
        Some(InUse::new(EDITOR, thread(5)))
    );
}

/// A check answers the numbers of the requests whose windows are hung,
/// in the order asked, with what is in use.
#[test]
fn a_check_names_the_requests_whose_windows_are_hung() {
    let mut dialog = top("#32770", 5, 7, DIALOG);
    dialog.root_owner = EDITOR;
    dialog.hung = true;
    let desk = Desk::new()
        .with(EDITOR, top("Notepad", 5, 7, EDITOR))
        .with(DIALOG, dialog)
        .in_front(EDITOR);
    let asked = vec![
        (request(1), EDITOR),
        (request(2), DIALOG),
        (request(3), GONE),
        (request(4), DIALOG),
    ];
    let checked = live(check(&mut composing(desk), asked));
    assert_eq!(
        format!("{checked:?}"),
        format!(
            "{:?}",
            Input::Checked(
                vec![request(2), request(4)],
                Some(InUse::new(EDITOR, thread(5)))
            )
        )
    );
}

fn run(created: u64) -> ProcessRun {
    ProcessRun {
        pid: Pid::of::<7>(),
        created,
    }
}

/// An opening finds the run asked for running with its level, and tells
/// apart a run that ended, a process another run holds, a refusal and a
/// failure.
#[test]
fn an_opening_tells_each_way_a_run_stands() {
    let open = |process: Option<Process>, created| {
        let mut desk = Desk::new();
        if let Some(process) = process {
            desk = desk.running(Pid::of::<7>(), process);
        }
        live(composing(desk).open_run(run(created)))
    };
    assert_eq!(open(Some(runs(70)), 70), RunOpened::Running(Some(0x2000)));
    let unreadable = Process {
        integrity: None,
        ..runs(70)
    };
    assert_eq!(open(Some(unreadable), 70), RunOpened::Running(None));
    // The id is held by a later run.
    assert_eq!(open(Some(runs(71)), 70), RunOpened::Gone);
    let exited = Process {
        exited: true,
        ..runs(70)
    };
    assert_eq!(open(Some(exited), 70), RunOpened::Gone);
    assert_eq!(open(None, 70), RunOpened::Gone);
    let refused = Process {
        refused: Some(ACCESS_DENIED),
        ..runs(70)
    };
    assert_eq!(open(Some(refused), 70), RunOpened::Refused);
    let failed = Process {
        refused: Some(GEN_FAILURE),
        ..runs(70)
    };
    assert_eq!(open(Some(failed), 70), RunOpened::Failed(GEN_FAILURE));
}

/// Each opening is the reducer's input for it.
#[test]
fn an_opening_is_the_reducers_input() {
    let generation = PeerGeneration(request(3));
    let input = |opened: RunOpened| format!("{:?}", opened.input(generation, run(70)));
    let expected = |input: Input| format!("{input:?}");
    assert_eq!(
        [
            RunOpened::Ignored,
            RunOpened::Running(Some(0x2000)),
            RunOpened::Running(None),
            RunOpened::Gone,
            RunOpened::Refused,
            RunOpened::Failed(GEN_FAILURE),
        ]
        .map(input),
        [
            Input::Unopened(generation, Unopened::Ignored),
            Input::Opened(generation, run(70), Integrity::Level(0x2000)),
            Input::Opened(generation, run(70), Integrity::Unreadable),
            Input::Unopened(generation, Unopened::Gone),
            Input::Unopened(generation, Unopened::Refused),
            Input::Unopened(generation, Unopened::Failed),
        ]
        .map(expected)
    );
}

/// A child's exit code is read through its process, opened by its id, and
/// a failed opening or read is told with its code.
#[test]
fn a_childs_exit_code_is_read_or_its_failure_told() {
    let exit = |process: Option<Process>| {
        let mut desk = Desk::new();
        if let Some(process) = process {
            desk = desk.running(Pid::of::<7>(), process);
        }
        live(composing(desk).exit_code(Pid::of::<7>()))
    };
    let exited = Process {
        exited: true,
        code: Ok(3),
        ..runs(70)
    };
    assert_eq!(exit(Some(exited)), ExitRead::Code(3));
    assert_eq!(exit(None), ExitRead::Unopened(NO_PROCESS));
    let unread = Process {
        code: Err(ACCESS_DENIED),
        ..exited
    };
    assert_eq!(exit(Some(unread)), ExitRead::Unread(ACCESS_DENIED));
}

/// An exit code is the child's end; a code not read is an end unread.
#[test]
fn an_exit_read_is_the_childs_end() {
    assert_eq!(ExitRead::Code(3).end(), ChildEnd::parse(3));
    assert_eq!(
        [
            ExitRead::Unopened(NO_PROCESS),
            ExitRead::Unread(ACCESS_DENIED)
        ]
        .map(ExitRead::end),
        [ChildEnd::Unread, ChildEnd::Unread]
    );
}

/// The window NVDA's `objectWithFocus` starts from: the front window's
/// thread's focus, read with its facts and the program serving it.
#[test]
fn the_focus_window_is_the_front_threads_focus_with_its_program() {
    let read = live(composing(editor_with_dialog()).focus_window(StartWindow::Focus));
    let FocusWindowRead::Program { facts, program } = read else {
        panic!("{read:?}");
    };
    assert_eq!(
        (
            facts.window.handle,
            facts.root_owner.handle,
            facts.window.thread
        ),
        (DIALOG, EDITOR, thread(5))
    );
    assert!(
        matches!(facts.window.process, ServingProcess::Process(pid) if pid == Pid::of::<7>()),
        "{:?}",
        facts.window.process
    );
    assert_eq!(program, ProcessKey::Run(run(70)));
}

/// Asked for the foreground window, the read starts from the window in
/// front, not its thread's focus.
#[test]
fn the_foreground_start_is_the_front_window() {
    let desk = editor_with_dialog()
        .in_front(EDITOR)
        .focused(thread(5), DIALOG);
    let read = live(composing(desk).focus_window(StartWindow::Foreground));
    let FocusWindowRead::Program { facts, .. } = read else {
        panic!("{read:?}");
    };
    assert_eq!(facts.window.handle, EDITOR);
}

/// NVDA's plain arms: with no window in front the desktop, a ghost, and a
/// hung window, each told without its facts.
#[test]
fn the_focus_window_tells_the_desktop_a_ghost_and_a_hung_window() {
    let read = |desk: Desk| live(composing(desk).focus_window(StartWindow::Focus));
    let desktop = read(Desk::new());
    assert!(
        matches!(desktop, FocusWindowRead::Desktop(DESKTOP)),
        "{desktop:?}"
    );
    let ghosted = Desk::new()
        .with(EDITOR, top("Notepad", 5, 7, EDITOR))
        .with(GHOST, top("Ghost", 2, 1, GHOST))
        .ghosted(GHOST, EDITOR)
        .in_front(GHOST);
    let ghost = read(ghosted);
    assert!(
        matches!(
            ghost,
            FocusWindowRead::Ghost {
                window: GHOST,
                stands_for: EDITOR
            }
        ),
        "{ghost:?}"
    );
    let mut hung = editor_with_dialog();
    hung.windows.get_mut(&DIALOG).unwrap().hung = true;
    let hung = read(hung);
    assert!(matches!(hung, FocusWindowRead::Hung(DIALOG)), "{hung:?}");
}

/// A window whose program has ended is gone, and a console window whose
/// host cannot be read is told so.
#[test]
fn the_focus_window_of_an_ended_program_or_unread_console_host() {
    let read = |desk: Desk| live(composing(desk).focus_window(StartWindow::Focus));
    let mut ended = editor_with_dialog();
    ended.processes.clear();
    let gone = read(ended);
    assert!(matches!(gone, FocusWindowRead::Gone), "{gone:?}");
    let console = Desk::new()
        .with(EDITOR, top("ConsoleWindowClass", 5, 7, EDITOR))
        .in_front(EDITOR)
        .running(Pid::of::<7>(), runs(70));
    let unread = read(console);
    assert!(
        matches!(unread, FocusWindowRead::ConsoleHostUnread(EDITOR)),
        "{unread:?}"
    );
}

/// A `WinEvent`'s window: its facts with its program, or that it has gone
/// or is ignored.
#[test]
fn an_event_window_reads_its_facts_and_program_or_its_end() {
    let mut windows = composing(editor_with_dialog());
    let none = |_| false;
    let found = live(windows.event_window(DIALOG, &none));
    let WindowRead::Found { facts, program } = found else {
        panic!("{found:?}");
    };
    assert_eq!(
        (facts.window.handle, facts.root.handle, facts.desktop),
        (DIALOG, DIALOG, false)
    );
    assert!(matches!(program, ProcessKey::Run(_)), "{program:?}");
    let gone = live(windows.event_window(GONE, &none));
    assert!(matches!(gone, WindowRead::Gone), "{gone:?}");
    let all = |_| true;
    let ignored = live(windows.event_window(DIALOG, &all));
    assert!(matches!(ignored, WindowRead::Ignored), "{ignored:?}");
}

/// A `WinEvent`'s window that is hung is told so with its facts and
/// program; one whose program has ended, or a console window whose host
/// cannot be read, is served by none.
#[test]
fn an_event_window_hung_or_of_no_program_is_told_so() {
    let none = |_| false;
    let mut hung = editor_with_dialog();
    hung.windows.get_mut(&DIALOG).unwrap().hung = true;
    let read = live(composing(hung).event_window(DIALOG, &none));
    let WindowRead::Hung { facts, program } = read else {
        panic!("{read:?}");
    };
    assert_eq!(facts.window.handle, DIALOG);
    assert!(matches!(program, ProcessKey::Run(_)), "{program:?}");
    let mut ended = editor_with_dialog();
    ended.processes.clear();
    let unserved = live(composing(ended).event_window(DIALOG, &none));
    assert!(matches!(unserved, WindowRead::Unserved), "{unserved:?}");
    let console = Desk::new()
        .with(EDITOR, top("ConsoleWindowClass", 5, 7, EDITOR))
        .running(Pid::of::<7>(), runs(70));
    let unread = live(composing(console).event_window(EDITOR, &none));
    assert!(matches!(unread, WindowRead::Unserved), "{unread:?}");
}

/// The processes to ignore are each held once, from Core's start: one
/// that cannot be opened, or has exited, is left out, as it can raise no
/// event.
#[test]
fn the_ignored_processes_held_are_those_that_run() {
    use crate::start::Ignored;
    let desk = Desk::new()
        .running(Pid::of::<7>(), runs(70))
        .running(
            Pid::of::<8>(),
            Process {
                exited: true,
                ..runs(80)
            },
        )
        .running(
            Pid::of::<9>(),
            Process {
                refused: Some(ACCESS_DENIED),
                ..runs(90)
            },
        )
        .running(Pid::of::<10>(), runs(100));
    let mut desk = Recorded::new(desk, unrecorded());
    let Ok(ignored) = Ignored::hold(
        &mut desk,
        &[
            Pid::of::<10>(),
            Pid::of::<7>(),
            Pid::of::<8>(),
            Pid::of::<9>(),
            Pid::of::<10>(),
        ],
    );
    assert_eq!(ignored.pids(), [Pid::of::<10>(), Pid::of::<7>()]);
    assert_eq!(
        [7, 8, 9, 10, 11].map(|pid| ignored.contains(Pid::try_from(pid).expect("a process"))),
        [true, false, false, true, false]
    );
    // An ignored program is never opened; another is.
    let mut windows = Composing::new(desk);
    assert_eq!(
        live(ignored.open_run(&mut windows, run(70))),
        RunOpened::Ignored
    );
    let other = ProcessRun {
        pid: Pid::of::<8>(),
        created: 80,
    };
    assert_eq!(live(ignored.open_run(&mut windows, other)), RunOpened::Gone);
    assert_eq!(Ignored::<Pid>::none().pids(), []);
}

/// The harness's variable names the processes to ignore; none without it,
/// and a value that is no list of pids refuses the start.
#[test]
fn the_ignored_pids_are_read_from_the_harnesss_variable() {
    use crate::start::ignored_pids;
    use verbatim_model::pids::IGNORE_PIDS_ENV;
    use verbatim_windows_calls::start::{CoreStart, FileRead, Variable};
    let start = |value: Option<&str>| CoreStart::<Vec<u8>> {
        arguments: Vec::new(),
        folder: Utf16::from("C:\\Verbatim"),
        settings: FileRead::Code(2),
        variables: vec![Variable {
            name: IGNORE_PIDS_ENV.to_owned(),
            value: value.map(Utf16::from),
        }],
    };
    assert_eq!(
        ignored_pids(&start(Some("12,34"))),
        Ok(vec![Pid::of::<12>(), Pid::of::<34>()])
    );
    assert_eq!(ignored_pids(&start(None)), Ok(Vec::new()));
    assert!(ignored_pids(&start(Some("twelve"))).is_err());
}

/// The keyboard hook starts with the settings' Verbatim keys, the keyboard
/// layout's default ones while none is chosen, whether it shares them, and NVDA's
/// two speech interrupt settings.
#[test]
fn the_hook_starts_with_the_settings_keys_and_interrupts() {
    use verbatim_config::{KeyboardLayout, KeysChoice, ModifierKeys};
    use verbatim_recording::recorder::{Carrier, Recorder, carrier};

    use crate::start::KeysStart;
    let started = |settings: &verbatim_config::Settings| {
        let off = Carrier::<carrier::Start>::of(&Recorder::Off);
        KeysStart::new(settings).tell(&off).0
    };
    let mut settings = verbatim_config::Settings::default();
    settings.keyboard.speech_interrupt_for_enter = false;
    settings.keyboard.speech_interrupt_for_characters = true;
    settings.verbatim_keys.share_modifier = true;
    let config = started(&settings);
    assert_eq!(
        (
            config.share_modifier,
            config.interrupt_for_characters,
            config.interrupt_for_enter
        ),
        (true, true, false)
    );
    let caps_lock = ModifierKeys::new(true, false, false).unwrap();
    for (layout, default) in [
        (
            KeyboardLayout::Desktop,
            ModifierKeys::new(false, true, true),
        ),
        (KeyboardLayout::Laptop, ModifierKeys::new(true, true, true)),
    ] {
        settings.keyboard.layout = layout;
        settings.verbatim_keys.keys = KeysChoice::OfLayout;
        assert_eq!(Some(started(&settings).keys), default, "{layout:?}");
        settings.verbatim_keys.keys = KeysChoice::Chosen(caps_lock);
        assert_eq!(started(&settings).keys, caps_lock, "{layout:?}");
    }
}

/// The hook's first table is written whole, as generation 1 with every gesture
/// of Core's commands, by the one body that gives it to who installs the hook.
#[test]
fn the_hooks_first_table_is_given_only_with_its_line_written() {
    use verbatim_input::TableGeneration;
    use verbatim_recording::ids::LogId;
    use verbatim_recording::memory::Memory;
    use verbatim_recording::recorder::{Carrier, carrier};

    let one = std::num::NonZeroU32::MIN;
    let memory = Memory::start(LogId::Core {
        pid: one,
        generation: one,
    })
    .unwrap();
    let before = Carrier::<carrier::Start>::of(memory.recorder);
    let start = crate::start::KeysStart::new(&verbatim_config::Settings::default());
    let (_config, table) = start.tell(&before);
    assert_eq!(table.generation, TableGeneration::FIRST);
    assert_eq!(
        table.gestures,
        verbatim_core_rewrite::commands::hook_gestures(&verbatim_config::Settings::default())
    );
    assert!(table.gestures.iter().next().is_some());
    let written = memory.written().unwrap();
    let whole = serde_json::to_string(&table).unwrap();
    let sends: Vec<_> = written.iter().filter(|(kind, _)| *kind == "send").collect();
    let [(_, line)] = sends.as_slice() else {
        panic!("one line: {written:?}");
    };
    assert!(
        line.contains(&format!(r#"{{"HookTable":{whole}}}"#)),
        "{line}"
    );
}
