//! What Core does outside its thread, held against its own lines: a launch, a
//! read of the modules, an end of a child, a close of its pipe, a program watched and no longer watched,
//! the keyboard hook's view, table and stop, the GUI told, and the settings file saved.

use std::num::NonZeroU64;
use std::rc::Rc;

use verbatim_core::{
    BuiltInModules, ChildKind, ClipboardText, Effect, Held, HeldDone, HeldWork, Input,
    LaunchTicket, ModulesTicket, Posted, ReadClipboard, Reducer, ReducerStart, Save, ShellAct,
    ToAudio,
};
use verbatim_core_shell_logic::act::{OwnAct, ShellActLine};
use verbatim_core_shell_logic::inbox::{Item, Waking};
use verbatim_core_shell_logic::outside::Outside as _;
use verbatim_core_shell_logic::serve::{Shell, Steps as _, Taken};
use verbatim_input::{GestureMap, HookRules, HookTable, KeyUse, TableGeneration, ToHook};
use verbatim_model::{FocusTextKind, HookForeground, Pid, WindowHandle};
use verbatim_protocol::peer::end::EndWhy;
use verbatim_protocol::peer::{PeerGeneration, ProcessRun, RequestNumber, Time};
use verbatim_recording::line::Kind;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::recorder::{Carrier, Recorder, carrier};
use verbatim_settings::dialog::{
    ChangeNumber, Notice, Problem, SaveFailure, SettingAt, ToDialog, WaitingKeep,
};
use verbatim_settings::gui::{MenuAt, ToGui};
use verbatim_settings::{AwakeSeconds, Settings};
use verbatim_windows_calls::api::desk::{Desk, NO_PROCESS, Process};
use verbatim_windows_calls::api::route::Route;
use verbatim_windows_calls::api::{HandOff as _, ProcessApi as _, Recorded};
use verbatim_windows_calls::ended::run_state;

use super::read_back::Line;
use super::stop_tests::{CHILD, GENERATION, running_to};
use super::{Core, State, Stopped};
use std::sync::Arc;

/// `E_ACCESSDENIED`.
const ACCESS_DENIED: i32 = 0x8007_0005_u32.cast_signed();

const OTHER: PeerGeneration = PeerGeneration(RequestNumber(NonZeroU64::MAX));

/// An act as a test names it: made anew each time it is recorded or done, since one
/// may carry a ticket, of which there is one.
#[derive(Clone)]
struct Act(Arc<dyn Fn() -> Made + Send + Sync>);

/// What an [`Act`] makes.
#[derive(Debug)]
enum Made {
    /// One that the shell is handed whole.
    Shell(ShellAct),
    /// One with a method of its own.
    Own(OwnAct),
}

impl std::fmt::Debug for Act {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (self.0)().fmt(f)
    }
}

impl Act {
    /// Writes its line, and for a program to watch what opening one that refuses
    /// it does.
    fn recorded(&self, recorder: &'static Recorder) {
        match (self.0)() {
            Made::Shell(ShellAct::Watch(run)) => {
                watched(recorder, run, Process::refused(ACCESS_DENIED));
            }
            Made::Shell(act) => {
                let line = ShellActLine(&act);
                let _ = recorder.send(line.route(), line);
            }
            Made::Own(act) => drop(recorder.send(act.route(), act)),
        }
    }
}

/// Writes what Core's thread does to have the exit of `run` watched for, where
/// Windows says `process` of the process of its id.
fn watched(recorder: &'static Recorder, run: ProcessRun, process: Process) {
    let act = ShellAct::Watch(run);
    let line = ShellActLine(&act);
    let _ = recorder.send(line.route(), line);
    let desk = Desk::new().running(run.pid, process);
    let by = Carrier::<carrier::Start>::of(recorder);
    let _ = verbatim_core_shell_logic::watch::watch::<Line, _>(
        &mut Recorded::new(desk, recorder),
        run,
        &by,
    );
}

fn act(make: impl Fn() -> ShellAct + Send + Sync + 'static) -> Act {
    Act(Arc::new(move || Made::Shell(make())))
}

fn own(own: OwnAct) -> Act {
    Act(Arc::new(move || Made::Own(own.clone())))
}

fn read_modules() -> Act {
    act(|| ShellAct::ReadModules(ModulesTicket::fixture()))
}

fn close(generation: PeerGeneration) -> Act {
    own(OwnAct::ClosePipe(generation))
}

fn stop_keys() -> Act {
    own(OwnAct::Hook(ToHook::StopKeys))
}

fn launch(kind: ChildKind) -> Act {
    act(move || {
        let ticket = LaunchTicket::fixture(GENERATION);
        ShellAct::Launch { ticket, kind }
    })
}

fn end(generation: PeerGeneration, why: EndWhy) -> Act {
    act(move || ShellAct::EndChild { generation, why })
}

fn run(created: u64) -> ProcessRun {
    let pid = Pid::of::<4>();
    ProcessRun { pid, created }
}

fn watch(created: u64) -> Act {
    act(move || ShellAct::Watch(run(created)))
}

fn unwatch(created: u64) -> Act {
    own(OwnAct::Unwatch(run(created)))
}

fn view(focus_text: FocusTextKind) -> Act {
    own(OwnAct::Hook(ToHook::HookView(Some(HookForeground {
        window: WindowHandle::of::<1>(),
        holds_keys: true,
        focus_text,
        keyboard_thread: None,
        desktop_switches: 0,
    }))))
}

/// The hook's second table, of `gestures`.
fn table(gestures: &[(&str, KeyUse)]) -> Act {
    own(OwnAct::Hook(ToHook::HookTable(HookTable {
        generation: TableGeneration::FIRST.next(),
        rules: HookRules::of_test(GestureMap::of(gestures)),
    })))
}

/// Has `core` do `act` by its shell's shared body, as a step of its loop does.
fn does(core: &mut Core, act: &Act) {
    let effect = match (act.0)() {
        Made::Own(OwnAct::Unwatch(run)) => return takes(core, Item::ProgramExited(run)),
        Made::Shell(act) => Effect::Act(act),
        Made::Own(OwnAct::Hook(ToHook::HookTable(table))) => {
            Effect::KeyTable(Box::new(table.rules))
        }
        Made::Own(OwnAct::Hook(ToHook::HookView(view))) => {
            return Shell::publish(&mut core.shell, view, &core.turns);
        }
        Made::Own(OwnAct::ClosePipe(generation)) => {
            // Its own child, so that the close is of an open pipe.
            core.shell.launched(generation, CHILD);
            Effect::ClosePipe(LaunchTicket::fixture(generation).launched(|_| ()))
        }
        Made::Own(OwnAct::Hook(ToHook::StopKeys)) => return takes(core, Item::Quit),
    };
    let applied = core
        .shell
        .apply(effect, Time(0), &core.turns, &mut Vec::new());
    assert!(applied.is_ok(), "{applied:?}");
}

/// Has `core`'s shell take `item`.
fn takes(core: &mut Core, item: Item<Line>) {
    let State::Running(reducer) = &core.state else {
        panic!("it runs: {:?}", core.state);
    };
    let taken = (core.shell).take(Waking::Item(item), &**reducer, &core.turns);
    assert!(matches!(taken, Ok(Taken::Inputs(_))));
}

/// What the replay lists of a turn whose log holds `recorded`, after a send
/// posted there from outside the turn, and in which its Core does `done`: its
/// misses, its departures, and whether its thread's next turn finds a line of the
/// turn left.
fn listed(recorded: &[Act], done: &[Act]) -> (usize, usize, bool) {
    let recorded = recorded.to_vec();
    let records = move |recorder: &'static Recorder| {
        for act in recorded {
            act.recorded(recorder);
        }
    };
    listed_of(records, |core| {
        for act in done {
            does(core, act);
        }
    })
}

/// [`listed`], of a turn whose own lines `records` writes and whose Core does
/// what `does` has it do.
fn listed_of(
    records: impl FnOnce(&'static Recorder) + Send + 'static,
    does: impl FnOnce(&mut Core),
) -> (usize, usize, bool) {
    let (misses, departures, unused) = missed(records, does);
    (misses.len(), departures, unused)
}

/// [`listed_of`], its misses as they are written.
fn missed(
    records: impl FnOnce(&'static Recorder) + Send + 'static,
    does: impl FnOnce(&mut Core),
) -> (Vec<String>, usize, bool) {
    let (mut core, judge) = running_to(false, move |recorder| {
        recorder.input();
        let posted = serde_json::json!({ "ReleaseHeldKeys": "GuiLoopEnded" });
        let _ = recorder.send(Route::CoreInbox, posted);
        records(recorder);
        // The thread goes on to another turn.
        recorder.input();
    });
    let world = Rc::clone(core.world());
    let take = {
        let world = world.borrow();
        let mut lines = world.process().lines.iter();
        lines.position(|line| matches!(line.kind, Kind::Take(_)))
    }
    .unwrap();
    let thread = world.borrow().process().thread_of(take).unwrap();
    world.borrow_mut().enter(thread, take);
    does(&mut core);
    let next = {
        let world = world.borrow();
        let mut lines = world.process().lines.iter();
        lines.rposition(|line| matches!(line.kind, Kind::Take(_)))
    };
    let misses = judge.borrow().misses.clone();
    world.borrow_mut().enter(thread, next.unwrap());
    let unused = judge.borrow().misses.len() > misses.len();
    let judge = judge.borrow();
    assert!(judge.notes.is_empty(), "{judge:?}");
    (misses, judge.departures.len(), unused)
}

/// Acts done as recorded list nothing, though no thread takes one, and a view
/// that the hook has is no act: it needs no line.
#[test]
fn acts_done_as_recorded_list_nothing() {
    let recorded = [
        view(FocusTextKind::Field),
        launch(ChildKind::Outpost),
        read_modules(),
        end(GENERATION, EndWhy::Hung),
        view(FocusTextKind::None),
        end(OTHER, EndWhy::Unwanted),
        watch(1),
        unwatch(1),
        close(OTHER),
        awake(5),
        device(1, "one"),
        reads_clipboard(1, 8),
        menu(MenuAt::CentreOfDesktop),
        notice(Notice::SettingsFileFailed),
        table(&[("kb:a", KeyUse::Held)]),
        stop_keys(),
    ];
    assert_eq!(listed(&recorded, &recorded), (0, 0, false));
    let [first, ..] = recorded;
    assert_eq!(
        listed(
            std::slice::from_ref(&first),
            &[first.clone(), first.clone()]
        ),
        (0, 0, false)
    );
}

/// An act that differs from its line is a departure: another child ended, or
/// for another reason, another child's pipe closed, or a pipe closed where the
/// process was ended, another kind launched, another program watched or no longer
/// watched, another view or a stop, and the GUI told something else.
#[test]
fn an_act_that_differs_departs() {
    for (recorded, done) in [
        (end(GENERATION, EndWhy::Hung), end(OTHER, EndWhy::Hung)),
        (
            end(GENERATION, EndWhy::Hung),
            end(GENERATION, EndWhy::Unwanted),
        ),
        (launch(ChildKind::Listener), launch(ChildKind::Outpost)),
        (view(FocusTextKind::Field), view(FocusTextKind::None)),
        (view(FocusTextKind::Field), stop_keys()),
        (watch(1), watch(2)),
        (unwatch(1), unwatch(2)),
        (awake(5), awake(6)),
        (device(1, "one"), device(1, "two")),
        (device(1, "one"), device(2, "one")),
        (reads_clipboard(1, 8), reads_clipboard(2, 8)),
        (reads_clipboard(1, 8), reads_clipboard(1, 9)),
        (menu(MenuAt::CentreOfDesktop), menu(MenuAt::Pointer)),
        (
            menu(MenuAt::CentreOfDesktop),
            notice(Notice::SettingsFileFailed),
        ),
        (
            notice(Notice::SettingsFileFailed),
            notice(Notice::NotSaved(SaveFailure::Other)),
        ),
        (close(GENERATION), close(OTHER)),
        (end(GENERATION, EndWhy::Unwanted), close(GENERATION)),
    ] {
        let listed = listed(&[recorded], std::slice::from_ref(&done));
        assert_eq!(listed, (0, 1, false), "{done:?}");
    }
}

/// What Windows says of the program of [`run`] 70 as it is opened to be watched:
/// one that runs, one that has exited, one whose id a later run holds or no process
/// does, and one that cannot be opened.
fn found() -> [(&'static str, Process); 5] {
    let exited = Process {
        exit: Some(Ok(0)),
        ..Process::runs(70)
    };
    [
        ("runs", Process::runs(70)),
        ("exited", exited),
        ("another run", Process::runs(71)),
        ("no process", Process::refused(NO_PROCESS)),
        ("refused", Process::refused(ACCESS_DENIED)),
    ]
}

/// A program is opened to be watched as it was live, whatever Windows said of it,
/// and what is posted for one already gone is the recording's.
#[test]
fn a_program_to_watch_is_opened_from_the_recording() {
    for (name, process) in found() {
        let missed = missed(
            move |recorder| watched(recorder, run(70), process),
            |core| does(core, &watch(70)),
        );
        assert_eq!(missed, (Vec::new(), 0, false), "{name}");
    }
}

/// A recording that lacks the opening, or holds one that the replay does not make,
/// fails the replay.
#[test]
fn an_opening_the_replay_lacks_or_leaves_is_a_miss() {
    let lacks = |recorder: &'static Recorder| {
        let _ = recorder.send(Route::CoreWatches, ShellAct::Watch(run(70)));
    };
    let (misses, departures, _) = listed_of(lacks, |core| does(core, &watch(70)));
    assert_eq!((misses, departures), (1, 0));
    let twice = |recorder: &'static Recorder| {
        watched(recorder, run(70), Process::runs(70));
        let mut windows = Recorded::new(
            Desk::new().running(run(70).pid, Process::runs(70)),
            recorder,
        );
        let _ = windows.open(&run(70).pid);
    };
    let left = listed_of(twice, |core| does(core, &watch(70)));
    assert_eq!(left, (0, 0, true));
}

/// An answer altered in the recording, so that a program live found running reads
/// as gone, or one gone as running, is found by what Core posts itself.
#[test]
fn an_altered_answer_of_an_opening_is_found() {
    let [(_, runs), (_, exited), ..] = found();
    let opens = |recorder: &'static Recorder, altered| {
        let _ = recorder.send(Route::CoreWatches, ShellAct::Watch(run(70)));
        let desk = Desk::new().running(run(70).pid, altered);
        let _ = run_state(&mut Recorded::new(desk, recorder), run(70).pid, 70);
    };
    let ran = move |recorder: &'static Recorder| opens(recorder, exited);
    let (misses, departures, _) = listed_of(ran, |core| does(core, &watch(70)));
    assert_eq!((misses, departures), (1, 0), "it ran");
    let gone = move |recorder: &'static Recorder| {
        opens(recorder, runs);
        let _ = recorder.send(Route::CoreToItself, Item::<Line>::ProgramGone(run(70)));
    };
    let listed = listed_of(gone, |core| does(core, &watch(70)));
    assert_eq!(listed, (0, 0, true), "it was gone");
}

/// An act the log lacks is listed, and one that only the log has is left
/// unused.
#[test]
fn an_extra_or_a_missing_act_is_listed() {
    for act in [
        launch(ChildKind::Outpost),
        read_modules(),
        end(GENERATION, EndWhy::Hung),
        view(FocusTextKind::Field),
        watch(1),
        unwatch(1),
        close(GENERATION),
        awake(5),
        device(1, "one"),
        reads_clipboard(1, 8),
        menu(MenuAt::CentreOfDesktop),
        table(&[]),
        stop_keys(),
    ] {
        let (misses, departures, unused) = listed(&[], std::slice::from_ref(&act));
        assert_eq!((misses + departures, unused), (1, false), "{act:?}");
        assert_eq!(
            listed(std::slice::from_ref(&act), &[]),
            (0, 0, true),
            "{act:?}"
        );
    }
}

/// That the GUI is to pop the menu, here.
fn menu(at: MenuAt) -> Act {
    act(move || ShellAct::Gui(ToGui::Menu(at)))
}

/// That the GUI is to show the box of `notice`.
fn notice(notice: Notice) -> Act {
    act(move || ShellAct::Gui(ToDialog::Notice(notice).into()))
}

/// That the device is to be kept awake for `seconds`.
fn awake(seconds: i64) -> Act {
    act(move || ShellAct::Audio(ToAudio::KeepAwake(AwakeSeconds::new(seconds))))
}

/// That the device of `id` is to be opened, in this `request`.
fn device(request: u64, id: &str) -> Act {
    let request = verbatim_protocol::peer::fixtures::request(request);
    let output = verbatim_model::OutputChoice {
        device: verbatim_model::OutputDevice::Chosen(id.to_owned()),
        ..verbatim_model::OutputChoice::default()
    };
    act(move || {
        let output = output.clone();
        ShellAct::Audio(ToAudio::OpenDevice { request, output })
    })
}

/// That the clipboard is to be read, in this `request`.
fn reads_clipboard(request: u64, limit: usize) -> Act {
    let request = verbatim_protocol::peer::fixtures::request(request);
    act(move || {
        let read = Held::ReadClipboard(ReadClipboard(limit));
        ShellAct::Work(HeldWork::fixture(request, read))
    })
}

/// Two pieces of held work are out: each answer reaches Core from its line under its
/// own number, whichever comes first, and none is held against what was asked, since
/// Core judges by the number whether a job still waits for it.
#[test]
fn held_works_answers_reach_core_under_their_own_numbers() {
    let asks = [reads_clipboard(1, 8), reads_clipboard(2, 8)];
    let recorded = asks.clone();
    let records = move |recorder: &'static Recorder| {
        for ask in &recorded {
            ask.recorded(recorder);
        }
    };
    let none = listed_of(records, |core| {
        for ask in &asks {
            does(core, ask);
        }
        for (number, done, given) in [
            (
                2,
                serde_json::json!({ "ReadClipboard": { "Long": 9 } }),
                Some(9),
            ),
            (1, serde_json::Value::Null, None),
        ] {
            let line =
                serde_json::json!({ "Posted": { "Worked": { "request": number, "done": done } } });
            let item: Item<Line> = serde_json::from_value(line).unwrap();
            let State::Running(reducer) = &core.state else {
                panic!("it runs: {:?}", core.state);
            };
            let taken = (core.shell).take(Waking::Item(item), &**reducer, &core.turns);
            let Ok(Taken::Inputs(inputs)) = taken else {
                panic!("it is taken");
            };
            let [Input::Posted(Posted::Worked { request, done })] = inputs.as_slice() else {
                panic!("{inputs:?}");
            };
            assert_eq!(*request, verbatim_protocol::peer::fixtures::request(number));
            let given = given.map(|long| HeldDone::ReadClipboard(ClipboardText::Long(long)));
            assert_eq!(*done, given);
        }
    });
    assert_eq!(none, (0, 0, false));
}

/// The settings a test's Core saves.
fn german() -> Settings {
    let mut settings = Settings::default();
    settings.global.locale = Some("de".to_owned());
    let reader = &mut settings.per_profile.reader;
    reader.follow_caret = !reader.follow_caret;
    settings
}

/// What the replay lists of a Core that saves [`german`] as often as `saves`
/// says, in a turn that recorded each save of `recorded`.
fn saves(recorded: Vec<serde_json::Value>, saves: usize) -> (usize, usize, bool) {
    saves_for(None, recorded, saves)
}

/// As [`saves`], each save for the change `keep`.
fn saves_for(
    keep: Option<&WaitingKeep>,
    recorded: Vec<serde_json::Value>,
    saves: usize,
) -> (usize, usize, bool) {
    let records = move |recorder: &'static Recorder| {
        for saved in recorded {
            let _ = recorder.send(Route::CoreToSaver, saved);
        }
    };
    listed_of(records, |core| {
        for _ in 0..saves {
            let save = Effect::Act(ShellAct::Save(Save::new(Box::new(german()), keep.cloned())));
            let applied = core
                .shell
                .apply(save, Time(0), &core.turns, &mut Vec::new());
            assert!(applied.is_ok(), "{applied:?}");
        }
    })
}

/// A save is held whole against its line: the same settings list nothing,
/// though the line lacks a setting Verbatim has since, where Core saves that
/// one's default; and another value, a setting only the line has, and one the
/// line lacks whose saved value is not the default each depart.
#[test]
fn a_save_is_held_against_its_line_as_settings() {
    let line = |change: &dyn Fn(&mut serde_json::Value)| {
        let mut line = serde_json::to_value(german()).unwrap();
        change(&mut line);
        saves(vec![line], 1)
    };
    let drop = |section: &str, key: &str| {
        line(&|line| {
            let section = line.pointer_mut(section).unwrap().as_object_mut();
            assert!(section.unwrap().remove(key).is_some());
        })
    };
    let (same, departs) = ((0, 0, false), (0, 1, false));
    assert_eq!(line(&|_| {}), same);
    assert_eq!(drop("", "windows_crash_dumps"), same);
    assert_eq!(drop("/general", "keep_display_on"), same);
    assert_eq!(drop("/reader", "follow_caret"), departs);
    assert_eq!(line(&|line| line["locale"] = "fr".into()), departs);
    assert_eq!(line(&|line| line["locale"] = 1.into()), departs);
    assert_eq!(line(&|line| line["reader"]["gone"] = true.into()), departs);
}

/// The change a save is for is held against its line: another one's number, a
/// number where the line has none, and none where it has one each depart, as does
/// one whose device was refused where the line's was not, and the other way round.
#[test]
fn a_save_is_held_against_the_change_its_line_is_for() {
    let number = |number| ChangeNumber(NonZeroU64::new(number).unwrap());
    let (first, second) = (WaitingKeep::Whole(number(1)), WaitingKeep::Whole(number(2)));
    let refused = WaitingKeep::ButDevice {
        number: number(1),
        device: Box::new(Problem::NotRunning(SettingAt::output_device())),
    };
    let alone = || serde_json::to_value(german()).unwrap();
    let for_first = || serde_json::json!({ "keep": 1, "settings": alone() });
    let (same, departs) = ((0, 0, false), (0, 1, false));
    // A keep's line is its number alone, as in recordings from before a device could
    // be refused.
    assert_eq!(serde_json::to_value(&first).unwrap(), 1);
    let for_refused = || serde_json::json!({ "keep": refused, "settings": alone() });
    assert_eq!(saves_for(Some(&first), vec![for_first()], 1), same);
    assert_eq!(saves_for(Some(&refused), vec![for_refused()], 1), same);
    assert_eq!(saves_for(Some(&second), vec![for_first()], 1), departs);
    assert_eq!(saves_for(Some(&refused), vec![for_first()], 1), departs);
    assert_eq!(saves_for(Some(&first), vec![for_refused()], 1), departs);
    assert_eq!(saves_for(None, vec![for_first()], 1), departs);
    assert_eq!(saves_for(Some(&first), vec![alone()], 1), departs);
}

/// What was read of the modules is the replayed Core's as its line holds it, for
/// a read that Core asked and once: another is listed, and stops it.
#[test]
fn the_modules_read_are_taken_for_a_read_that_core_asked() {
    let line = serde_json::json!({ "ModulesRead": { "modules": { "listed": [
        { "name": "Notepad", "file": { "text": "applications = \"any\"\n" } },
    ] } } });
    let item = || serde_json::from_value::<Item<Line>>(line.clone()).unwrap();
    let records = |recorder: &Recorder| {
        let _ = recorder.send(
            Route::CoreToLoader,
            ShellAct::ReadModules(ModulesTicket::fixture()),
        );
    };
    let (misses, departures, unused) = missed(records, |core| {
        does(core, &read_modules());
        let State::Running(reducer) = &core.state else {
            panic!("it runs: {:?}", core.state);
        };
        let mut take = || (core.shell).take(Waking::Item(item()), &**reducer, &core.turns);
        let Ok(Taken::Inputs(inputs)) = take() else {
            panic!("it is taken");
        };
        let [Input::ModulesRead(_, BuiltInModules::Listed(read))] = inputs.as_slice() else {
            panic!("{inputs:?}");
        };
        let [notepad] = read.as_slice() else {
            panic!("{read:?}");
        };
        assert_eq!(notepad.folder(), "Notepad");
        assert!(notepad.outcome().is_ok(), "{notepad:?}");
        assert!(matches!(take(), Err(Stopped::Unread)));
    });
    assert_eq!((misses.len(), departures, unused), (1, 0, false));
    let named = "an answer to a read of the modules, which Core never asked";
    assert!(misses[0].contains(named), "{misses:?}");
}

/// An answer gives back the ticket of the act it names, whichever was asked first, and
/// once: another is listed.
#[test]
fn an_answer_gives_back_its_own_acts_ticket_once() {
    let launches = || {
        [GENERATION, OTHER].map(|generation| {
            act(move || ShellAct::Launch {
                ticket: LaunchTicket::fixture(generation),
                kind: ChildKind::Outpost,
            })
        })
    };
    let records = move |recorder: &'static Recorder| {
        for launch in launches() {
            launch.recorded(recorder);
        }
    };
    let (misses, departures, unused) = missed(records, |core| {
        for launch in launches() {
            does(core, &launch);
        }
        let mut ticket = |named| core.shell.ticket::<LaunchTicket>(named);
        for generation in [OTHER, GENERATION] {
            assert_eq!(
                ticket(generation).ok(),
                Some(LaunchTicket::fixture(generation))
            );
        }
        assert!(ticket(OTHER).is_err());
    });
    assert_eq!((misses.len(), departures, unused), (1, 0, false));
    let named = format!(
        "an answer to a launch of generation {}, which Core never asked",
        OTHER.0.0
    );
    assert!(misses[0].contains(&named), "{misses:?}");
}

/// A launch that is out as Core is saved is answered once in the Core restored from it,
/// which the replay's shell never did.
#[test]
fn a_restored_cores_pending_launch_is_answered_once() {
    let mut quiet = Reducer::new(Time(1_000), ReducerStart::of_test());
    let launches: Vec<_> = (quiet
        .step(Input::Time, Time(1_000))
        .into_effects()
        .into_iter())
    .filter_map(|effect| match effect {
        Effect::Act(ShellAct::Launch { ticket, .. }) => Some(ticket),
        _ => None,
    })
    .collect();
    assert!(!launches.is_empty(), "a new Core launches its children");
    let saved = quiet.saved().unwrap().unwrap();
    let none = listed_of(
        |_| {},
        |core| {
            assert!(core.shell.restored(&saved).is_ok());
            for launch in launches {
                let given = core.shell.ticket::<LaunchTicket>(launch.generation());
                assert_eq!(given.ok(), Some(launch));
            }
        },
    );
    assert_eq!(none, (0, 0, false));
}
