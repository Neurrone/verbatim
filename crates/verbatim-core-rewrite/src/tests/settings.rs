//! Settings through the profile stack: the layers derived from the choice,
//! say-all and the committed focus line's program names, the write to the
//! top, the hold in Verbatim's own windows, and the stack told to speech
//! (`books/dev/src/reference/crates/verbatim-core-rewrite.md`, "Settings").

use std::collections::BTreeMap;
use std::time::Duration;

use verbatim_model::peer::batch::{
    Ancestry, CaretAt, Chunk, Chunks, Done, NodeRead, Results, StepOutcome, Waited, WalkEnd,
};
use verbatim_model::peer::{Item, Outcome, RequestNumber, Running, fixtures};
use verbatim_model::request::ProgramOf;
use verbatim_model::{Pid, ReaderSettings, TextUnit, TypingEcho};

use super::Did;
use super::focus::{control, finds, focuses, rig};
use super::{APP, Rig};
use crate::commands::{Pressed, Resolved, SayAllAtPress, SayAllMode, SkimReading};
use crate::features::editable_text;
use crate::machinery::settings::{
    AllowSkimReadingInSayAll, AppName, Executable, Hold, MultiPressTimeout, Profile, ProfileName,
    Settings, SpeakTypedWords, Stack, Trigger,
};
use crate::{Core, Input, Peer};

fn name(name: &str) -> ProfileName {
    ProfileName::new(name.to_owned())
}

fn app(name: &str) -> Trigger {
    Trigger::App(Executable::new(name).expect("a name"))
}

fn told(name: &str) -> AppName {
    AppName::of(&opened(name, 1))
}

/// A process that opened, created at `created`, named `identity`.
fn opened(identity: &str, created: u64) -> Running {
    Running::Opened {
        created,
        identity: identity.to_owned(),
    }
}

fn stack(names: &[&str]) -> Stack {
    Stack::new(names.iter().map(|it| name(it)).collect())
}

/// Words typed are spoken as `echo`.
fn words(echo: TypingEcho) -> Profile {
    Profile::default().with::<SpeakTypedWords>(echo)
}

/// The listener tells of process `pid`, named `identity`.
#[track_caller]
fn process(rig: &mut Rig, follow: RequestNumber, pid: u32, identity: &str) -> Did {
    let running = opened(identity, u64::from(pid));
    let pid = Pid(pid);
    rig.item(Peer::Listener, follow, Item::Process { pid, running })
}

/// The listener tells that process `pid` exited.
fn exited(rig: &mut Rig, follow: RequestNumber, pid: u32) {
    rig.item(
        Peer::Listener,
        follow,
        Item::ProcessExited { pid: Pid(pid) },
    )
    .nothing();
}

/// Control `number` in a window of process `pid`, which serves it.
fn in_process(number: u64, pid: u32) -> NodeRead {
    let mut read = control(number, 1);
    read.window.process = Some(Pid(pid));
    read.window.program = ProgramOf::Owner(Pid(pid));
    read
}

/// A focus on control `number`, in a window of `pids[0]`, whose ancestors,
/// nearest first, are in windows of the rest, walked to the top: what Core
/// did.
#[track_caller]
fn commit(rig: &mut Rig, follow: RequestNumber, number: u64, pids: &[u32]) -> Did {
    let mut did = focuses(rig, follow, number, 1);
    let ancestors = (1..)
        .zip(&pids[1..])
        .map(|(at, pid)| in_process(number * 10 + at, *pid));
    let steps = vec![
        StepOutcome::Done(Done::Read(in_process(number, pids[0]))),
        StepOutcome::Done(Done::Ancestors(Ancestry {
            ancestors: ancestors.collect(),
            end: WalkEnd::Top,
            probes: Vec::new(),
        })),
    ];
    did.push(rig.answer(Peer::Listener, Outcome::Result(Results { steps })));
    did.push(finds(rig, number, 1));
    did
}

/// The stack now.
fn layers(rig: &mut Rig) -> Stack {
    rig.read(|core| core.stack())
}

/// What a focus's commit does, with the stack it tells, if any, in order
/// with the cut, and, when it replaces a focus, the cancel of its watch.
fn committed(profiles: Option<&str>, replaces: bool) -> Vec<String> {
    let mut did = vec![
        "ask Listener Read Ancestors",
        "ask 40 Read",
        "ask 40 Follow",
    ];
    did.extend(profiles);
    did.push("cut");
    did.extend(replaces.then_some("cancel 40 Withdrawn"));
    did.into_iter().map(str::to_owned).collect()
}

/// A rig with a profile for each of `apps`, named after it, and the
/// programs 50 to 53 told: notepad, explorer, notepad again and wordpad.
fn with_programs(apps: &[(&str, Profile)]) -> (Rig, RequestNumber) {
    let (mut rig, follow) = rig();
    for (pid, identity) in [
        (50, "notepad"),
        (51, "explorer"),
        (52, "Notepad"),
        (53, "wordpad"),
    ] {
        process(&mut rig, follow, pid, identity).nothing();
    }
    let apps: Vec<_> = apps
        .iter()
        .map(|(it, values)| (name(it), app(it), values.clone()))
        .collect();
    rig.change(move |core| {
        for (it, trigger, values) in apps {
            core.add_profile(it, values, vec![trigger]);
        }
    })
    .nothing();
    (rig, follow)
}

#[test]
fn a_setting_is_read_newest_layer_first_then_the_base_then_its_default() {
    let file = ReaderSettings {
        speak_typed_words: TypingEcho::EditControls,
        ..ReaderSettings::default()
    };
    let mut settings = Settings::new(&file);
    let line = [told("notepad"), told("explorer")];
    let read = |settings: &Settings, say_all| {
        let words = settings.get::<SpeakTypedWords>(say_all, line.iter());
        let skim = settings.get::<AllowSkimReadingInSayAll>(say_all, line.iter());
        (settings.stack(say_all, line.iter()), words, skim)
    };
    // The base is the file's; a key it has no field for is NVDA's default.
    let base = (stack(&[]), TypingEcho::EditControls, SkimReading::Off);
    assert_eq!(read(&settings, false), base);
    settings.add(
        name("explorer"),
        words(TypingEcho::Off),
        vec![app("explorer")],
    );
    let skims = Profile::default().with::<AllowSkimReadingInSayAll>(SkimReading::On);
    settings.add(name("notepad"), skims, vec![app("notepad")]);
    // The focus's program first; a key it leaves comes from the next.
    let apps = (
        stack(&["notepad", "explorer"]),
        TypingEcho::Off,
        SkimReading::On,
    );
    assert_eq!(read(&settings, false), apps);
    // Say-all's over the programs', only while it reads.
    let reading = words(TypingEcho::Always).with::<AllowSkimReadingInSayAll>(SkimReading::Off);
    settings.add(name("reading"), reading, vec![Trigger::SayAll]);
    assert_eq!(read(&settings, false), apps);
    let said = (
        stack(&["reading", "notepad", "explorer"]),
        TypingEcho::Always,
        SkimReading::Off,
    );
    assert_eq!(read(&settings, true), said);
    // The choice over all, and a profile that is in the stack twice once.
    settings.choose(Some(name("explorer"))).expect("a profile");
    let chosen = (
        stack(&["explorer", "reading", "notepad"]),
        TypingEcho::Off,
        SkimReading::Off,
    );
    assert_eq!(read(&settings, true), chosen);
    // A choice of no profile is refused and leaves the choice.
    let missing = settings.choose(Some(name("gone")));
    assert_eq!(missing.map_err(|it| it.0), Err(name("gone")));
    assert_eq!(read(&settings, true), chosen);
}

#[test]
fn a_write_goes_to_the_top_and_copies_no_value_a_lower_layer_gives() {
    let (mut rig, follow) = with_programs(&[
        ("notepad", words(TypingEcho::Always)),
        ("wordpad", words(TypingEcho::Off)),
    ]);
    assert_eq!(
        rig.change(|core| {
            core.add_profile(name("mine"), Profile::default(), Vec::new());
            core.choose_profile(Some(name("mine"))).expect("a profile");
        }),
        ["profiles mine"]
    );
    assert_eq!(
        commit(&mut rig, follow, 1, &[50]),
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "profiles mine notepad",
            "cut"
        ]
    );
    assert_eq!(layers(&mut rig), stack(&["mine", "notepad"]));
    // Notepad's profile gives it: nothing is written.
    let write = |rig: &mut Rig, echo| {
        rig.does(move |cx| cx.set_setting::<SpeakTypedWords>(echo, &Pressed::fixture()))
            .nothing();
    };
    write(&mut rig, TypingEcho::Always);
    let values = |rig: &mut Rig| {
        rig.read(|core| {
            let (base, profiles) = core.settings.values();
            (
                base.clone(),
                profiles.clone(),
                core.setting::<SpeakTypedWords>(),
            )
        })
    };
    let base = Settings::new(&ReaderSettings::default()).values().0.clone();
    let mut profiles = BTreeMap::from([
        (name("mine"), Profile::default()),
        (name("notepad"), words(TypingEcho::Always)),
        (name("wordpad"), words(TypingEcho::Off)),
    ]);
    assert_eq!(
        values(&mut rig),
        (base.clone(), profiles.clone(), TypingEcho::Always)
    );
    // So in WordPad its own profile's value is read.
    assert_eq!(
        commit(&mut rig, follow, 2, &[53]),
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "profiles mine wordpad",
            "cut",
            "cancel 40 Withdrawn"
        ]
    );
    assert_eq!(
        values(&mut rig),
        (base.clone(), profiles.clone(), TypingEcho::Off)
    );
    // A value no layer gives goes into the top, the choice.
    write(&mut rig, TypingEcho::EditControls);
    profiles.insert(name("mine"), words(TypingEcho::EditControls));
    assert_eq!(
        values(&mut rig),
        (base.clone(), profiles.clone(), TypingEcho::EditControls)
    );
    // With no profile in force, into the base.
    assert_eq!(
        rig.change(|core| core.choose_profile(None).expect("none")),
        ["profiles wordpad"]
    );
    assert_eq!(
        commit(&mut rig, follow, 3, &[51]),
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "profiles ",
            "cut",
            "cancel 40 Withdrawn"
        ]
    );
    write(&mut rig, TypingEcho::Always);
    let base = base.with::<SpeakTypedWords>(TypingEcho::Always);
    assert_eq!(values(&mut rig), (base, profiles, TypingEcho::Always));
}

#[test]
fn every_entry_of_the_line_names_a_layer_the_focuss_program_first_each_once() {
    let (mut rig, follow) = with_programs(&[
        ("notepad", words(TypingEcho::Always)),
        ("explorer", words(TypingEcho::Off)),
    ]);
    // Notepad, in Explorer, in another Notepad process.
    let did = commit(&mut rig, follow, 1, &[50, 51, 52]);
    assert_eq!(did, committed(Some("profiles notepad explorer"), false));
    assert_eq!(
        rig.read(|core| core.setting::<SpeakTypedWords>()),
        TypingEcho::Always
    );
    // Explorer, in Notepad: the line's order decides.
    let did = commit(&mut rig, follow, 2, &[51, 50]);
    assert_eq!(did, committed(Some("profiles explorer notepad"), true));
    assert_eq!(
        rig.read(|core| core.setting::<SpeakTypedWords>()),
        TypingEcho::Off
    );
}

#[test]
fn a_console_window_is_named_after_its_client_not_its_host() {
    let (mut rig, follow) = with_programs(&[
        ("cmd", words(TypingEcho::Always)),
        ("conhost", words(TypingEcho::Off)),
    ]);
    process(&mut rig, follow, 70, "conhost").nothing();
    process(&mut rig, follow, 71, "cmd").nothing();
    // The console host serves the window; Windows names cmd its owner.
    assert_eq!(
        focuses(&mut rig, follow, 1, 1),
        ["ask Listener Read Ancestors"]
    );
    let mut read = in_process(1, 70);
    read.window.program = ProgramOf::Owner(Pid(71));
    let steps = vec![
        StepOutcome::Done(Done::Read(read)),
        StepOutcome::Done(Done::Ancestors(Ancestry {
            ancestors: Vec::new(),
            end: WalkEnd::Top,
            probes: Vec::new(),
        })),
    ];
    assert_eq!(
        rig.answer(Peer::Listener, Outcome::Result(Results { steps })),
        ["ask 40 Read"]
    );
    assert_eq!(
        finds(&mut rig, 1, 1),
        ["ask 40 Follow", "profiles cmd", "cut"]
    );
    assert_eq!(layers(&mut rig), stack(&["cmd"]));
}

#[test]
fn two_processes_under_one_name_share_its_trigger() {
    let (mut rig, follow) = with_programs(&[("notepad", words(TypingEcho::Always))]);
    assert_eq!(
        commit(&mut rig, follow, 1, &[50]),
        committed(Some("profiles notepad"), false)
    );
    // The other Notepad process: the stack is the same, and not told again.
    assert_eq!(commit(&mut rig, follow, 2, &[52]), committed(None, true));
    assert_eq!(layers(&mut rig), stack(&["notepad"]));
}

#[test]
fn a_process_id_used_again_enters_its_new_names_trigger() {
    let (mut rig, follow) = with_programs(&[
        ("notepad", words(TypingEcho::Always)),
        ("calc", words(TypingEcho::Off)),
    ]);
    assert_eq!(
        commit(&mut rig, follow, 1, &[50]),
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "profiles notepad",
            "cut"
        ]
    );
    assert_eq!(layers(&mut rig), stack(&["notepad"]));
    exited(&mut rig, follow, 50);
    process(&mut rig, follow, 50, "calc").nothing();
    let did = commit(&mut rig, follow, 2, &[50]);
    assert_eq!(did, committed(Some("profiles calc"), true));
}

#[test]
fn a_program_whose_name_was_never_told_enters_none() {
    let (mut rig, follow) = with_programs(&[("notepad", words(TypingEcho::Always))]);
    // Process 54 is never told; 55 is told with no name, as one Windows lets
    // no one open. The program whose reader told the focus, 40, is Notepad,
    // which names neither window.
    process(&mut rig, follow, 55, "").nothing();
    process(&mut rig, follow, 40, "notepad").nothing();
    let did = commit(&mut rig, follow, 1, &[54, 55]);
    assert_eq!(did, committed(None, false));
    assert_eq!(layers(&mut rig), stack(&[]));
}

#[test]
fn a_profile_stays_in_force_after_its_process_ends_until_the_next_commit() {
    let (mut rig, follow) = with_programs(&[("notepad", words(TypingEcho::Always))]);
    assert_eq!(
        commit(&mut rig, follow, 1, &[50]),
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "profiles notepad",
            "cut"
        ]
    );
    exited(&mut rig, follow, 50);
    assert_eq!(layers(&mut rig), stack(&["notepad"]));
    let did = commit(&mut rig, follow, 2, &[51]);
    assert_eq!(did, committed(Some("profiles "), true));
    assert_eq!(layers(&mut rig), stack(&[]));
}

#[test]
fn a_fixture_commit_names_no_program() {
    let (mut rig, follow) = with_programs(&[
        ("notepad", words(TypingEcho::Always)),
        ("wordpad", words(TypingEcho::Off)),
    ]);
    assert_eq!(
        commit(&mut rig, follow, 1, &[50]),
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "profiles notepad",
            "cut"
        ]
    );
    // A window of WordPad's, whose name only the program record holds.
    let wordpad = verbatim_model::request::NodeWindow {
        process: Some(Pid(53)),
        program: ProgramOf::Owner(Pid(53)),
        ..verbatim_model::peer::fixtures::window(2)
    };
    assert_eq!(
        rig.change(move |core| core.commit_focus_fixture(None, wordpad)),
        ["profiles ", "cancel 40 Withdrawn"]
    );
    // It enters no program's profile, and its change is told as any
    // change in turn is.
    assert_eq!(layers(&mut rig), stack(&[]));
}

/// Programs 50 (notepad) and 60 (Verbatim), each with a profile.
fn with_verbatim() -> (Rig, RequestNumber) {
    let (mut rig, follow) = with_programs(&[
        ("notepad", words(TypingEcho::Always)),
        ("verbatim", words(TypingEcho::Off)),
    ]);
    process(&mut rig, follow, 60, "verbatim").nothing();
    (rig, follow)
}

fn hold(rig: &mut Rig) -> Hold {
    rig.read(|core| core.settings.hold().clone())
}

#[test]
fn the_layers_are_held_while_the_focus_is_in_verbatims_own_windows() {
    let (mut rig, follow) = with_verbatim();
    assert_eq!(
        commit(&mut rig, follow, 1, &[50, 51]),
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "profiles notepad",
            "cut"
        ]
    );
    // The settings window, opened from Notepad, keeps Notepad's profile.
    assert_eq!(commit(&mut rig, follow, 2, &[60]), committed(None, true));
    let held = Hold::Held {
        names: vec![told("notepad"), told("explorer")],
        say_all: false,
    };
    assert_eq!(hold(&mut rig), held);
    assert_eq!(layers(&mut rig), stack(&["notepad"]));
    // Another of its windows keeps the hold.
    assert_eq!(
        commit(&mut rig, follow, 3, &[60, 60]),
        committed(None, true)
    );
    assert_eq!(hold(&mut rig), held);
}

#[test]
fn leaving_verbatims_windows_returns_to_the_lines_layers() {
    let (mut rig, follow) = with_verbatim();
    assert_eq!(
        commit(&mut rig, follow, 1, &[50]),
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "profiles notepad",
            "cut"
        ]
    );
    assert_eq!(
        commit(&mut rig, follow, 2, &[60]),
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "cut",
            "cancel 40 Withdrawn"
        ]
    );
    let did = commit(&mut rig, follow, 3, &[51]);
    assert_eq!(did, committed(Some("profiles "), true));
    assert_eq!(hold(&mut rig), Hold::FromLine);
    assert_eq!(layers(&mut rig), stack(&[]));
}

#[test]
fn a_first_focus_in_verbatims_windows_holds_nothing_and_takes_the_line() {
    let (mut rig, follow) = with_verbatim();
    let did = commit(&mut rig, follow, 1, &[60]);
    assert_eq!(did, committed(Some("profiles verbatim"), false));
    assert_eq!(hold(&mut rig), Hold::FromLine);
    // And a second there still takes the line.
    assert_eq!(
        commit(&mut rig, follow, 2, &[60, 50]),
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "profiles verbatim notepad",
            "cut",
            "cancel 40 Withdrawn"
        ]
    );
    assert_eq!(hold(&mut rig), Hold::FromLine);
    assert_eq!(layers(&mut rig), stack(&["verbatim", "notepad"]));
}

#[test]
fn say_alls_trigger_is_held_the_same_way() {
    let mut settings = Settings::new(&ReaderSettings::default());
    settings.add(
        name("reading"),
        words(TypingEcho::Always),
        vec![Trigger::SayAll],
    );
    let notepad = vec![told("notepad")];
    let verbatim = [told("verbatim")];
    // Say-all read as the focus entered Verbatim's window: its profile stays
    // though say-all has since stopped.
    settings.committed(Some(notepad.clone()), &told("verbatim"), true);
    let held = Hold::Held {
        names: notepad.clone(),
        say_all: true,
    };
    assert_eq!(settings.hold(), &held);
    assert_eq!(settings.stack(false, verbatim.iter()), stack(&["reading"]));
    // And it did not: it stays out though say-all has since begun.
    let mut settings = Settings::new(&ReaderSettings::default());
    settings.add(
        name("reading"),
        words(TypingEcho::Always),
        vec![Trigger::SayAll],
    );
    settings.committed(Some(notepad), &told("verbatim"), false);
    assert_eq!(settings.stack(true, verbatim.iter()), stack(&[]));
}

#[test]
fn the_hold_takes_whether_say_all_reads_from_its_record() {
    let (mut rig, follow) = with_verbatim();
    assert_eq!(
        commit(&mut rig, follow, 1, &[50]),
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "profiles notepad",
            "cut"
        ]
    );
    super::say_all::reading(&mut rig).nothing();
    // Its settings window, opened from Notepad as say-all reads, whose
    // commit's cut then stops it.
    assert_eq!(
        commit(&mut rig, follow, 2, &[60]),
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "cut",
            "cancel 40 Withdrawn"
        ]
    );
    let held = Hold::Held {
        names: vec![told("notepad")],
        say_all: true,
    };
    assert_eq!(hold(&mut rig), held);
}

#[test]
fn a_press_is_counted_again_within_the_multi_press_timeout_of_the_profile() {
    let (mut rig, follow) = with_programs(&[(
        "notepad",
        Profile::default().with::<MultiPressTimeout>(Duration::from_millis(900)),
    )]);
    assert_eq!(
        commit(&mut rig, follow, 1, &[50]),
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "profiles notepad",
            "cut"
        ]
    );
    let count = |rig: &mut Rig| rig.read(|core: &mut Core| core.press_count());
    assert_eq!(
        super::commands::counted(&mut rig, &super::commands::COUNTED[0]),
        ["say 0"]
    );
    rig.pass(Duration::from_millis(700)).nothing();
    // Counted again at the entry's start, under 900 ms, not NVDA's 500.
    assert_eq!(
        super::commands::counted(&mut rig, &super::commands::COUNTED[0]),
        ["say 1"]
    );
    // And still read so, 700 ms after it.
    rig.pass(Duration::from_millis(700)).nothing();
    assert_eq!(count(&mut rig), 1);
    rig.pass(Duration::from_millis(201)).nothing();
    assert_eq!(count(&mut rig), 0);
}

/// A line of text at the caret.
pub(super) fn line(text: &str) -> StepOutcome {
    let chunk = Chunk {
        unit: TextUnit::Line,
        text: text.to_owned(),
        start: fixtures::sent(3, 1),
        offset: 0,
        languages: Vec::new(),
        formats: Vec::new(),
        first: true,
        last: true,
        truncated: false,
    };
    StepOutcome::Done(Done::ReadText(Chunks {
        moved: 0,
        chunks: vec![chunk],
        padded: None,
        char_offset: None,
    }))
}

/// Where the caret is.
pub(super) fn caret() -> StepOutcome {
    StepOutcome::Done(Done::Caret(CaretAt {
        caret: fixtures::sent(1, 1),
        selection: None,
        held: fixtures::sent(2, 1),
        offsets: None,
        char_offset: None,
    }))
}

#[test]
fn a_caret_command_leaves_say_all_to_read_on_when_the_profile_lets_it_skim() {
    for (skim, said) in [
        (SkimReading::On, None),
        (SkimReading::Off, Some("say beta")),
    ] {
        let mut rig = Rig::new();
        rig.listening();
        rig.up(APP);
        rig.goes_to(&[1]);
        rig.focus_app();
        assert_eq!(
            rig.change(move |core| {
                let skims = Profile::default().with::<AllowSkimReadingInSayAll>(skim);
                core.add_profile(name("skims"), skims, Vec::new());
                core.choose_profile(Some(name("skims"))).expect("a profile");
            }),
            ["profiles skims"]
        );
        // The choice, a change in turn, is told.
        // Down pressed while say-all read by the caret.
        let job = rig.read(|core| {
            let on = core.focus().node().expect("a focus");
            let reading = SayAllAtPress::Running(SayAllMode::Caret);
            let press = Pressed::stamped(&editable_text::COMMANDS[0], reading);
            editable_text::Job::of(on, TextUnit::Line, press)
        });
        let key = super::keys::held(1, rig.now);
        assert_eq!(
            rig.step(Input::Pressed(key, Resolved::Runs(job.into()))),
            ["ask 40 Caret ReadText"]
        );
        let steps = vec![caret(), line("alpha")];
        assert_eq!(
            rig.answer(APP, Outcome::Result(Results { steps })),
            ["keys held 1", "ask 40 WaitForCaret Caret ReadText"]
        );
        let moved = StepOutcome::Done(Done::WaitForCaret(Waited::Effect));
        let steps = vec![moved, caret(), line("beta")];
        let moved = rig.answer(APP, Outcome::Result(Results { steps }));
        assert_eq!(moved, Vec::from_iter(said), "{skim:?}");
        assert!(rig.idle());
    }
}
