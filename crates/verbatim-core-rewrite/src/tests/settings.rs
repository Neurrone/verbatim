//! Settings through the profile stack: the layers derived from the choice,
//! say-all and the committed focus ancestry's program names, the write to the
//! top, the hold in Verbatim's own windows, and the stack told to speech.

use std::collections::BTreeMap;
use std::time::Duration;

use crate::tests::inputs::NodeRead;
use verbatim_model::{Format, Pid, ReaderSettings, TextUnit, TypingEcho};
use verbatim_protocol::peer::batch::{
    Done, FormattedText, ListedText, Piece, PlainText, ReaderCaretAt, ReaderChunk, ReaderChunks,
    ReaderFormattedChunks, StepOutcome, TextRun, UncheckedChunk,
};
use verbatim_protocol::peer::walk_answers::{ReaderCrossingWalkEnd, ReaderNodeAnswer};
use verbatim_protocol::peer::{
    FormattedTextNodeRef, FromListener, NonEmpty, ProcessKey, Program, ProgramOf, ServedBy,
    fixtures,
};
use verbatim_settings::{ConfigValue, Settings as SettingsFile, SpeechConfig};

use super::APP;
use super::inputs::windowed;
use super::inputs::{control, finds, focuses};
use super::rig::Did;
use super::rig::Rig;
use crate::commands::{Pressed, Resolved, SayAllAtPress, SayAllMode, SkimReading};
use crate::features::editable_text;
use crate::machinery::settings::{
    AllowSkimReadingInSayAll, AppName, Executable, FollowCaret, Hold, MultiPressTimeout, Profile,
    ProfileName, Setting as _, Settings, SpeakTypedWords, Stack, Trigger,
};
use crate::{Core, Input, Peer};

fn name(name: &str) -> ProfileName {
    ProfileName::new(name.to_owned())
}

fn app(name: &str) -> Trigger {
    Trigger::App(Executable::new(name).expect("a name"))
}

fn told(name: &str) -> AppName {
    AppName::of(name)
}

/// A program an answer names: its id, and the name its reader read.
pub(super) type Owner = (u32, &'static str);

/// The programs 50 to 53 of [`with_programs`], and Verbatim, 60.
pub(super) const NOTEPAD: Owner = (50, "notepad");
const EXPLORER: Owner = (51, "explorer");
const NOTEPAD_TOO: Owner = (52, "Notepad");
const WORDPAD: Owner = (53, "wordpad");
const VERBATIM: Owner = (60, "verbatim");

/// `owner` as its reader read it.
fn program((pid, name): Owner) -> Program {
    Program {
        key: ProcessKey::Run(super::rig::run(pid)),
        name: AppName::of(name),
    }
}

fn stack(names: &[&str]) -> Stack {
    Stack::new(names.iter().map(|it| name(it)).collect())
}

/// Words typed are spoken as `echo`.
pub(super) fn words(echo: TypingEcho) -> Profile {
    Profile::default().with::<SpeakTypedWords>(echo)
}

/// The listener tells of process `pid`'s run, which Core has it watch.
#[track_caller]
fn process(rig: &mut Rig, pid: u32) {
    let told = rig.tells(FromListener::Process(ProcessKey::Run(super::rig::run(pid))));
    assert_eq!(told, [format!("watch {pid} created 1")]);
}

/// Core's shell tells that process `pid`'s run exited, which Core tells
/// the listener.
#[track_caller]
fn exited(rig: &mut Rig, pid: u32) {
    let exited = rig.step(Input::ProgramExited(super::rig::run(pid)));
    assert_eq!(exited, [format!("exited Listener {pid}")]);
}

/// Control `number` in a window of `owner`, which serves it.
fn in_process(number: u64, owner: Owner) -> NodeRead {
    let program = program(owner);
    windowed(control(number, 1), |window| {
        window.process = ServedBy::Process(program.key);
        window.program = ProgramOf::Owner(program);
    })
}

/// A focus on control `number`, in a window of `owners[0]`, whose ancestors,
/// nearest first, are in windows of the rest, walked to the top: what Core
/// did.
#[track_caller]
pub(super) fn commit(rig: &mut Rig, number: u64, owners: &[Owner]) -> Did {
    let mut did = focuses(rig, number, 1);
    let ancestors = (1..)
        .zip(&owners[1..])
        .map(|(at, owner)| in_process(number * 10 + at, *owner));
    let steps = vec![
        StepOutcome::Done(Done::Read(in_process(number, owners[0]))),
        StepOutcome::Done(super::inputs::walk(
            ancestors.collect(),
            ReaderCrossingWalkEnd::Exhausted,
        )),
    ];
    did.push(rig.answer(Peer::Listener, super::inputs::answered(steps)));
    did.push(finds(rig, number, 1));
    did
}

/// The stack now.
fn layers(rig: &mut Rig) -> Stack {
    rig.read(|core| core.stack())
}

/// What a focus's commit at a window switch does, with the stack it tells,
/// if any, and the old focus's speech dropped as stale when `drops`; then
/// the foreground steps' read of the window in front, while which, when it
/// replaces a focus, its watch is cancelled; their cut; and the focus's
/// speech, `said`.
pub(super) fn committed(
    profiles: Option<&str>,
    (replaces, drops): (bool, bool),
    said: &str,
) -> Vec<String> {
    let mut did = vec![
        "ask Listener Read Ancestors",
        "ask 40 Read",
        "ask 40 Follow",
    ];
    did.extend(profiles);
    did.extend(drops.then_some("drop stale 1"));
    did.push("work FocusWindow(Foreground)");
    did.extend(replaces.then_some("cancel 40 Withdrawn"));
    did.push("stop all speech");
    let mut did: Vec<_> = did.into_iter().map(str::to_owned).collect();
    did.push(format!("say {said}"));
    did
}

/// A rig with a profile for each of `apps`, named after it, and the
/// programs 50 to 53 told: notepad, explorer, notepad again and wordpad.
pub(super) fn with_programs(apps: &[(&str, Profile)]) -> Rig {
    let mut rig = Rig::listening_with(&[APP]);
    for (pid, _) in [NOTEPAD, EXPLORER, NOTEPAD_TOO, WORDPAD] {
        process(&mut rig, pid);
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
    rig
}

#[test]
fn a_setting_is_read_newest_layer_first_then_the_base_then_its_default() {
    let file = ReaderSettings {
        speak_typed_words: TypingEcho::EditControls,
        ..ReaderSettings::default()
    };
    let mut settings = Settings::new(SettingsFile {
        reader: file,
        ..SettingsFile::default()
    });
    let ancestry = [told("notepad"), told("explorer")];
    let read = |settings: &Settings, say_all| {
        let words = settings.get::<SpeakTypedWords>(say_all, ancestry.iter());
        let skim = settings.get::<AllowSkimReadingInSayAll>(say_all, ancestry.iter());
        (settings.stack(say_all, ancestry.iter()), words, skim)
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
    settings.choose(Some(&name("explorer"))).expect("a profile");
    let chosen = (
        stack(&["explorer", "reading", "notepad"]),
        TypingEcho::Off,
        SkimReading::Off,
    );
    assert_eq!(read(&settings, true), chosen);
    // A choice of no profile is refused and leaves the choice.
    let missing = settings.choose(Some(&name("gone")));
    assert_eq!(missing.map_err(|it| it.0), Err(name("gone")));
    assert_eq!(read(&settings, true), chosen);
}

#[test]
fn a_choice_replaces_the_one_before_and_a_trigger_moves_to_its_new_profile() {
    let mut settings = Settings::new(SettingsFile::default());
    let ancestry = [told("notepad")];
    let read = |settings: &Settings| settings.stack(false, ancestry.iter());
    settings.add(name("first"), words(TypingEcho::Off), vec![app("notepad")]);
    settings.add(name("second"), words(TypingEcho::Always), vec![]);
    settings.choose(Some(&name("first"))).expect("a profile");
    settings.choose(Some(&name("second"))).expect("a profile");
    assert_eq!(read(&settings), stack(&["second", "first"]));
    // The program's trigger, given to another profile, leaves the first.
    settings.add(name("other"), Profile::default(), vec![app("notepad")]);
    assert_eq!(read(&settings), stack(&["second", "other"]));
    // A profile added again keeps the choice and its triggers.
    settings.add(name("second"), words(TypingEcho::Off), vec![]);
    settings.add(name("other"), Profile::default(), vec![app("notepad")]);
    assert_eq!(read(&settings), stack(&["second", "other"]));
    settings.choose(None).expect("none");
    assert_eq!(read(&settings), stack(&["other"]));
}

#[test]
fn a_write_goes_to_the_top_and_copies_no_value_a_lower_layer_gives() {
    let mut rig = with_programs(&[
        ("notepad", words(TypingEcho::Always)),
        ("wordpad", words(TypingEcho::Off)),
    ]);
    assert_eq!(
        rig.change(|core| {
            core.add_profile(name("mine"), Profile::default(), Vec::new());
            core.choose_profile(Some(&name("mine"))).expect("a profile");
        }),
        ["profiles mine"]
    );
    assert_eq!(
        commit(&mut rig, 1, &[NOTEPAD]),
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "profiles mine notepad",
            "work FocusWindow(Foreground)",
            "stop all speech",
            "say c1"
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
            (base.clone(), profiles, core.setting::<SpeakTypedWords>())
        })
    };
    let base = Settings::new(SettingsFile::default()).values().0.clone();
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
        commit(&mut rig, 2, &[WORDPAD]),
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "profiles mine wordpad",
            "work FocusWindow(Foreground)",
            "cancel 40 Withdrawn",
            "stop all speech",
            "say c2"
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
        commit(&mut rig, 3, &[EXPLORER]),
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "profiles ",
            "drop stale 1",
            "work FocusWindow(Foreground)",
            "cancel 40 Withdrawn",
            "stop all speech",
            "say c3"
        ]
    );
    let written = rig.does(move |cx| {
        cx.set_setting::<SpeakTypedWords>(TypingEcho::Always, &Pressed::fixture());
    });
    assert_eq!(written, ["save"]);
    let mut base = base;
    *SpeakTypedWords::slot_of_base(&mut base) = TypingEcho::Always;
    assert_eq!(values(&mut rig), (base, profiles, TypingEcho::Always));
}

/// A change of the base saves the whole file in the same step, every other
/// value as it was loaded, a number no synthesizer takes and one of a
/// synthesizer Verbatim lacks among them; a value the stack gives already
/// saves nothing. A write into a profile saves nothing either, as the test
/// above has it.
#[test]
fn a_change_of_the_base_saves_the_whole_file_as_loaded_but_for_it() {
    let own = [
        ("rate".to_owned(), ConfigValue::Integer(i64::MAX)),
        ("variant".to_owned(), ConfigValue::Text("max".to_owned())),
    ];
    let loaded = SettingsFile {
        locale: Some("de".to_owned()),
        speech: SpeechConfig {
            synthesizer: Some("absent".to_owned()),
            synth_settings: [("absent".to_owned(), own.into())].into(),
            ..SpeechConfig::default()
        },
        ..SettingsFile::default()
    };
    let mut rig = Rig::with(&[APP]);
    rig.change({
        let loaded = loaded.clone();
        |core| core.settings = Settings::new(loaded)
    })
    .nothing();
    let write = |rig: &mut Rig, follows| {
        rig.does(move |cx| cx.set_setting::<FollowCaret>(follows, &Pressed::fixture()))
    };
    write(&mut rig, true).nothing();
    assert_eq!(write(&mut rig, false), ["save"]);
    write(&mut rig, false).nothing();
    let mut expected = loaded;
    expected.reader.follow_caret = false;
    assert_eq!(rig.saved, [expected]);
}

#[test]
fn every_entry_of_the_ancestry_names_a_layer_the_focuss_program_first_each_once() {
    let mut rig = with_programs(&[
        ("notepad", words(TypingEcho::Always)),
        ("explorer", words(TypingEcho::Off)),
    ]);
    // Notepad, in Explorer, in another Notepad process.
    let did = commit(&mut rig, 1, &[NOTEPAD, EXPLORER, NOTEPAD_TOO]);
    assert_eq!(
        did,
        committed(Some("profiles notepad explorer"), (false, false), "c1")
    );
    assert_eq!(
        rig.read(|core| core.setting::<SpeakTypedWords>()),
        TypingEcho::Always
    );
    // Explorer, in Notepad: the ancestry's order decides.
    let did = commit(&mut rig, 2, &[EXPLORER, NOTEPAD]);
    assert_eq!(
        did,
        committed(Some("profiles explorer notepad"), (true, true), "c2")
    );
    assert_eq!(
        rig.read(|core| core.setting::<SpeakTypedWords>()),
        TypingEcho::Off
    );
}

#[test]
fn a_console_window_is_named_after_its_client_not_its_host() {
    let mut rig = with_programs(&[
        ("cmd", words(TypingEcho::Always)),
        ("conhost", words(TypingEcho::Off)),
    ]);
    process(&mut rig, 70);
    process(&mut rig, 71);
    // The console host serves the window; Windows names cmd its owner.
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
    let read = windowed(in_process(1, (70, "conhost")), |window| {
        window.program = ProgramOf::Owner(program((71, "cmd")));
    });
    let steps = vec![
        StepOutcome::Done(Done::Read(read)),
        StepOutcome::Done(super::inputs::walk(
            Vec::new(),
            ReaderCrossingWalkEnd::Exhausted,
        )),
    ];
    assert_eq!(
        rig.answer(Peer::Listener, super::inputs::answered(steps)),
        ["ask 40 Read"]
    );
    assert_eq!(
        finds(&mut rig, 1, 1),
        [
            "ask 40 Follow",
            "profiles cmd",
            "work FocusWindow(Foreground)",
            "stop all speech",
            "say c1"
        ]
    );
    assert_eq!(layers(&mut rig), stack(&["cmd"]));
}

#[test]
fn two_processes_under_one_name_share_its_trigger() {
    let mut rig = with_programs(&[("notepad", words(TypingEcho::Always))]);
    assert_eq!(
        commit(&mut rig, 1, &[NOTEPAD]),
        committed(Some("profiles notepad"), (false, false), "c1")
    );
    // The other Notepad process: the stack is the same, and not told again.
    assert_eq!(
        commit(&mut rig, 2, &[NOTEPAD_TOO]),
        committed(None, (true, false), "c2")
    );
    assert_eq!(layers(&mut rig), stack(&["notepad"]));
}

#[test]
fn a_process_id_used_again_enters_its_new_names_trigger() {
    let mut rig = with_programs(&[
        ("notepad", words(TypingEcho::Always)),
        ("calc", words(TypingEcho::Off)),
    ]);
    assert_eq!(
        commit(&mut rig, 1, &[NOTEPAD]),
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "profiles notepad",
            "work FocusWindow(Foreground)",
            "stop all speech",
            "say c1"
        ]
    );
    assert_eq!(layers(&mut rig), stack(&["notepad"]));
    exited(&mut rig, 50);
    process(&mut rig, 50);
    let did = commit(&mut rig, 2, &[(50, "calc")]);
    assert_eq!(did, committed(Some("profiles calc"), (true, false), "c2"));
}

#[test]
fn a_program_whose_name_was_not_read_enters_none() {
    let mut rig = with_programs(&[("notepad", words(TypingEcho::Always))]);
    // The focus's window's owner could not be read, and its ancestor's is
    // one Windows lets no one open, so its name was not read. The program
    // whose reader told the focus, 40, is Notepad, which names neither.
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
    let read = windowed(in_process(1, (54, "")), |window| {
        window.program = ProgramOf::Unreadable;
    });
    let unopenable = ProcessKey::Unopenable(Pid::of::<55>());
    let ancestor = windowed(in_process(11, (55, "")), |window| {
        window.process = ServedBy::Process(unopenable);
        window.program = ProgramOf::Owner(Program {
            key: unopenable,
            name: AppName::NotRead,
        });
    });
    let steps = vec![
        StepOutcome::Done(Done::Read(read)),
        StepOutcome::Done(super::inputs::walk(
            vec![ancestor],
            ReaderCrossingWalkEnd::Exhausted,
        )),
    ];
    assert_eq!(
        rig.answer(Peer::Listener, super::inputs::answered(steps)),
        ["ask 40 Read"]
    );
    assert_eq!(
        finds(&mut rig, 1, 1),
        [
            "ask 40 Follow",
            "work FocusWindow(Foreground)",
            "stop all speech",
            "say c1"
        ]
    );
    assert_eq!(layers(&mut rig), stack(&[]));
}

#[test]
fn a_profile_stays_in_force_after_its_process_ends_until_the_next_commit() {
    let mut rig = with_programs(&[("notepad", words(TypingEcho::Always))]);
    assert_eq!(
        commit(&mut rig, 1, &[NOTEPAD]),
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "profiles notepad",
            "work FocusWindow(Foreground)",
            "stop all speech",
            "say c1"
        ]
    );
    exited(&mut rig, 50);
    assert_eq!(layers(&mut rig), stack(&["notepad"]));
    let did = commit(&mut rig, 2, &[EXPLORER]);
    assert_eq!(did, committed(Some("profiles "), (true, false), "c2"));
    assert_eq!(layers(&mut rig), stack(&[]));
}

#[test]
fn a_fixture_commit_names_no_program() {
    let mut rig = with_programs(&[
        ("notepad", words(TypingEcho::Always)),
        ("wordpad", words(TypingEcho::Off)),
    ]);
    assert_eq!(
        commit(&mut rig, 1, &[NOTEPAD]),
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "profiles notepad",
            "work FocusWindow(Foreground)",
            "stop all speech",
            "say c1"
        ]
    );
    // A window of WordPad's, whose name its reader read.
    let wordpad = verbatim_protocol::peer::NodeWindow {
        process: ServedBy::Process(program(WORDPAD).key),
        program: ProgramOf::Owner(program(WORDPAD)),
        ..verbatim_protocol::peer::fixtures::window(2)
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
fn with_verbatim() -> Rig {
    let mut rig = with_programs(&[
        ("notepad", words(TypingEcho::Always)),
        ("verbatim", words(TypingEcho::Off)),
    ]);
    process(&mut rig, 60);
    rig
}

fn hold(rig: &mut Rig) -> Hold {
    rig.read(|core| core.settings.hold().clone())
}

#[test]
fn the_layers_are_held_while_the_focus_is_in_verbatims_own_windows() {
    let mut rig = with_verbatim();
    assert_eq!(
        commit(&mut rig, 1, &[NOTEPAD, EXPLORER]),
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "profiles notepad",
            "work FocusWindow(Foreground)",
            "stop all speech",
            "say c1"
        ]
    );
    // The settings window, opened from Notepad, keeps Notepad's profile.
    assert_eq!(
        commit(&mut rig, 2, &[VERBATIM]),
        committed(None, (true, true), "c2")
    );
    let held = Hold::Held {
        names: vec![told("notepad"), told("explorer")],
        say_all: false,
    };
    assert_eq!(hold(&mut rig), held);
    assert_eq!(layers(&mut rig), stack(&["notepad"]));
    // Another of its windows keeps the hold.
    assert_eq!(
        commit(&mut rig, 3, &[VERBATIM, VERBATIM]),
        committed(None, (true, true), "c3")
    );
    assert_eq!(hold(&mut rig), held);
}

#[test]
fn leaving_verbatims_windows_returns_to_the_ancestry_layers() {
    let mut rig = with_verbatim();
    assert_eq!(
        commit(&mut rig, 1, &[NOTEPAD]),
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "profiles notepad",
            "work FocusWindow(Foreground)",
            "stop all speech",
            "say c1"
        ]
    );
    assert_eq!(
        commit(&mut rig, 2, &[VERBATIM]),
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "work FocusWindow(Foreground)",
            "cancel 40 Withdrawn",
            "stop all speech",
            "say c2"
        ]
    );
    let did = commit(&mut rig, 3, &[EXPLORER]);
    assert_eq!(did, committed(Some("profiles "), (true, true), "c3"));
    assert_eq!(hold(&mut rig), Hold::FromAncestry);
    assert_eq!(layers(&mut rig), stack(&[]));
}

#[test]
fn a_first_focus_in_verbatims_windows_holds_nothing_and_takes_the_ancestry() {
    let mut rig = with_verbatim();
    let did = commit(&mut rig, 1, &[VERBATIM]);
    assert_eq!(
        did,
        committed(Some("profiles verbatim"), (false, false), "c1")
    );
    assert_eq!(hold(&mut rig), Hold::FromAncestry);
    // And a second there still takes the ancestry.
    assert_eq!(
        commit(&mut rig, 2, &[VERBATIM, NOTEPAD]),
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "profiles verbatim notepad",
            "work FocusWindow(Foreground)",
            "cancel 40 Withdrawn",
            "stop all speech",
            "say c2"
        ]
    );
    assert_eq!(hold(&mut rig), Hold::FromAncestry);
    assert_eq!(layers(&mut rig), stack(&["verbatim", "notepad"]));
}

#[test]
fn say_alls_trigger_is_held_the_same_way() {
    let mut settings = Settings::new(SettingsFile::default());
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
    let mut settings = Settings::new(SettingsFile::default());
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
    let mut rig = with_verbatim();
    assert_eq!(
        commit(&mut rig, 1, &[NOTEPAD]),
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "profiles notepad",
            "work FocusWindow(Foreground)",
            "stop all speech",
            "say c1"
        ]
    );
    super::say_all::reading(&mut rig).nothing();
    // Its settings window, opened from Notepad as say-all reads, whose
    // commit's cut then stops it.
    assert_eq!(
        commit(&mut rig, 2, &[VERBATIM]),
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "work FocusWindow(Foreground)",
            "cancel 40 Withdrawn",
            "stop all speech",
            "say c2"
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
    let mut rig = with_programs(&[(
        "notepad",
        Profile::default().with::<MultiPressTimeout>(Duration::from_millis(900)),
    )]);
    assert_eq!(
        commit(&mut rig, 1, &[NOTEPAD]),
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "profiles notepad",
            "work FocusWindow(Foreground)",
            "stop all speech",
            "say c1"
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
    let chunk = ReaderChunk::new(UncheckedChunk {
        unit: TextUnit::Line,
        text: text.to_owned(),
        start: fixtures::sent(3, 1),
        offset: 0,
        fields: (),
        first: true,
        last: true,
        truncated: false,
    });
    let chunk = chunk.expect("a chunk of its text");
    StepOutcome::Done(Done::ReadText(ReaderChunks {
        moved: 0,
        chunks: NonEmpty::one(chunk),
        padded: None,
        char_offset: None,
    }))
}

/// The same of a read with controls and formatting, as a text of UI Automation
/// that is spoken is read: one run in no control.
pub(super) fn spoken(text: &str) -> StepOutcome {
    let run = TextRun {
        end: u32::try_from(text.len()).expect("a short text"),
        format: Ok(Format::default()),
    };
    listed(text, vec![Piece::Run(run)])
}

/// The same with its controls and its runs.
pub(super) fn listed(
    text: &str,
    pieces: Vec<Piece<ReaderNodeAnswer<FormattedTextNodeRef>>>,
) -> StepOutcome {
    let listed = ListedText {
        text: text.to_owned(),
        pieces,
        outer_missing: false,
        truncated: false,
    };
    let plain = PlainText {
        text,
        offset: 0,
        truncated: false,
    };
    let (text, broken) = FormattedText::of(listed, plain);
    assert_eq!(broken, None);
    let chunk = ReaderChunk::with_controls(TextUnit::Line, text, fixtures::sent(3, 1), true);
    StepOutcome::Done(Done::ReadTextWithFormatting(ReaderFormattedChunks {
        chunks: NonEmpty::one(chunk),
        char_offset: None,
    }))
}

/// Where the caret is.
pub(super) fn caret() -> StepOutcome {
    StepOutcome::Done(Done::Caret(ReaderCaretAt {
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
        let mut rig = Rig::listening_with(&[APP]);
        rig.goes_to(&[1]);
        rig.focus_app();
        assert_eq!(
            rig.change(move |core| {
                let skims = Profile::default().with::<AllowSkimReadingInSayAll>(skim);
                core.add_profile(name("skims"), skims, Vec::new());
                core.choose_profile(Some(&name("skims")))
                    .expect("a profile");
            }),
            ["profiles skims"]
        );
        // The choice, a change in turn, is told.
        // Down pressed while say-all read by the caret.
        let job = rig.read(|core| {
            let on = core.focus().node().expect("a focus");
            let reading = SayAllAtPress::Running(SayAllMode::Caret);
            let press = Pressed::stamped(&editable_text::COMMANDS[0], reading);
            editable_text::Job::of(&on, TextUnit::Line, press)
        });
        let key = super::keys::held(1, rig.now);
        assert_eq!(
            rig.step(Input::Pressed(key, Resolved::Runs(job.into()))),
            ["ask 40 Caret ReadText"]
        );
        let steps = vec![caret(), line("alpha")];
        assert_eq!(
            rig.answer(APP, super::inputs::answered(steps)),
            ["keys held 1", super::caret::PASS]
        );
        let moved = rig.answer(APP, super::caret::moved());
        if let Some(said) = said {
            assert_eq!(moved, ["ask 40 ReadTextWithFormatting"], "{skim:?}");
            let steps = vec![spoken("beta")];
            assert_eq!(rig.answer(APP, super::inputs::answered(steps)), [said]);
        } else {
            moved.nothing();
        }
        assert!(rig.idle());
    }
}
