//! Settings through the profile stack: the layers derived from the choice,
//! say-all and the committed focus ancestry's program names, the write to the
//! top, and the hold in Verbatim's own windows.

use std::collections::BTreeMap;
use std::time::Duration;

use crate::tests::inputs::NodeRead;
use verbatim_model::{Format, Pid, TextUnit};
use verbatim_protocol::peer::batch::{
    Done, FormattedText, ListedText, Piece, PlainText, ReaderCaretAt, ReaderChunk, ReaderChunks,
    ReaderFormattedChunks, StepOutcome, TextRun, UncheckedChunk,
};
use verbatim_protocol::peer::walk_answers::{ReaderCrossingWalkEnd, ReaderNodeAnswer};
use verbatim_protocol::peer::{
    FormattedTextNodeRef, FromListener, NonEmpty, ProcessKey, Program, ProgramOf, ServedBy,
    fixtures,
};
use verbatim_rule_types::ProgramName;
use verbatim_settings::{ConfigValue, Settings as SettingsFile, SpeechConfig};

use super::APP;
use super::inputs::windowed;
use super::inputs::{control, finds, focuses};
use super::rig::Rig;
use crate::commands::{Pressed, SkimReading};
use crate::core::StackedBy;
use crate::machinery::settings_apps_and_rules::settings::{
    AllowSkimReadingInSayAll, AppName, DelayedCharacterDescriptions, FollowCaret, FollowFocus,
    Hold, Profile, ProfileName, Settings, Trigger,
};
use crate::{Core, Input, Peer};

fn name(name: &str) -> ProfileName {
    ProfileName::new(name.to_owned())
}

fn app(name: &str) -> Trigger {
    Trigger::App(ProgramName::new(name).expect("a name"))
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

pub(super) fn stack(names: &[&str]) -> Vec<ProfileName> {
    names.iter().map(|it| name(it)).collect()
}

/// Whether the review cursor follows the caret, which it does in the base.
fn follows(follows: bool) -> Profile {
    Profile::default().with::<FollowCaret>(follows)
}

/// Whether a character is described after a pause, which it is not in the base.
fn describes(describes: bool) -> Profile {
    Profile::default().with::<DelayedCharacterDescriptions>(describes)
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

/// The focus before a commit, and what was said of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Before {
    NoFocus,
    /// The speech is current still, since it is about the object in front.
    Current,
    /// An utterance is about a control that is neither in front nor in the new
    /// focus's ancestry.
    Stale,
}

/// A focus is committed on control `number`, in a window of `owners[0]`, whose
/// ancestors, nearest first, are in windows of the rest, walked to the top. Stale
/// speech is dropped, the foreground steps' read of the window in front is asked,
/// the watch of the focus `before` is cancelled, speech is cut and the focus said.
#[track_caller]
fn commits(rig: &mut Rig, number: u64, owners: &[Owner], before: Before) {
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

    let mut committed = vec![
        "ask Listener Read Ancestors",
        "ask 40 Read",
        "ask 40 Follow",
    ];
    committed.extend((before == Before::Stale).then_some("drop stale 1"));
    committed.push("work FocusWindow(Foreground)");
    committed.extend((before != Before::NoFocus).then_some("cancel 40 Withdrawn"));
    let said = format!("say c{number}");
    committed.extend(["stop all speech", &said]);
    assert_eq!(did, committed);
}

/// The stack now.
pub(super) fn layers(rig: &mut Rig) -> Vec<ProfileName> {
    rig.read(|core| core.stack())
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
    let mut base = SettingsFile::default();
    base.per_profile.reader.follow_caret = false;
    let mut settings = Settings::new(base);
    let ancestry = [told("notepad"), told("explorer")];
    let read = |settings: &Settings, say_all| {
        let by = StackedBy::fixture(ancestry.to_vec(), say_all);
        let follows = settings.get::<FollowCaret>(&by);
        let describes = settings.get::<DelayedCharacterDescriptions>(&by);
        let skim = settings.get::<AllowSkimReadingInSayAll>(&by);
        let stack = settings.stack(&by);
        (stack, (follows, describes), skim)
    };
    // The base is the file's; a key it has no field for is NVDA's default.
    let base = (stack(&[]), (false, false), SkimReading::Off);
    assert_eq!(read(&settings, false), base);
    settings.add(
        name("explorer"),
        follows(true).with::<DelayedCharacterDescriptions>(true),
        vec![app("explorer")],
    );
    let skims = Profile::default().with::<AllowSkimReadingInSayAll>(SkimReading::On);
    settings.add(name("notepad"), skims, vec![app("notepad")]);
    // The focus's program first; a key it leaves comes from the next.
    let apps = (
        stack(&["notepad", "explorer"]),
        (true, true),
        SkimReading::On,
    );
    assert_eq!(read(&settings, false), apps);
    // Say-all's over the programs', only while it reads; a key it leaves is theirs.
    let reading = follows(false).with::<AllowSkimReadingInSayAll>(SkimReading::Off);
    settings.add(name("reading"), reading, vec![Trigger::SayAll]);
    assert_eq!(read(&settings, false), apps);
    let said = (
        stack(&["reading", "notepad", "explorer"]),
        (false, true),
        SkimReading::Off,
    );
    assert_eq!(read(&settings, true), said);
    // The choice over all, and a profile that is in the stack twice once.
    settings.choose(Some(&name("explorer"))).expect("a profile");
    let chosen = (
        stack(&["explorer", "reading", "notepad"]),
        (true, true),
        SkimReading::Off,
    );
    assert_eq!(read(&settings, true), chosen);
    // A choice of no profile is refused and leaves the choice.
    let missing = settings.choose(Some(&name("gone")));
    assert_eq!(missing.map_err(|it| it.0), Err(name("gone")));
    assert_eq!(read(&settings, true), chosen);
}

/// Core reads and writes by whether say-all reads at that moment, with the
/// focus's programs under it.
#[test]
fn say_alls_profile_is_in_the_stack_only_while_say_all_reads() {
    let mut rig = with_programs(&[("notepad", follows(false))]);
    rig.change(|core| core.add_profile(name("reading"), describes(true), vec![Trigger::SayAll]))
        .nothing();
    let read = |rig: &mut Rig| {
        rig.read(|core| {
            let describes = core.setting::<DelayedCharacterDescriptions>();
            (core.setting::<FollowCaret>(), describes)
        })
    };
    commits(&mut rig, 1, &[NOTEPAD], Before::NoFocus);
    assert_eq!(layers(&mut rig), stack(&["notepad"]));
    assert_eq!(read(&mut rig), (false, false));
    super::say_all::reading(&mut rig).nothing();
    assert_eq!(layers(&mut rig), stack(&["reading", "notepad"]));
    assert_eq!(read(&mut rig), (false, true));
    rig.does(|cx| cx.set_setting::<FollowCaret>(true, &Pressed::fixture()))
        .nothing();
    assert_eq!(read(&mut rig), (true, true));
    // The commit's cut stops it, and what was written stayed with its profile.
    commits(&mut rig, 2, &[NOTEPAD_TOO], Before::Current);
    assert_eq!(layers(&mut rig), stack(&["notepad"]));
    assert_eq!(read(&mut rig), (false, false));
}

#[test]
fn a_write_goes_to_the_top_and_copies_no_value_a_lower_layer_gives() {
    // Each sets what the other leaves to the base, and not as the base has it.
    let mut rig = with_programs(&[("notepad", follows(false)), ("wordpad", describes(true))]);
    rig.change(|core| {
        core.add_profile(name("mine"), Profile::default(), Vec::new());
        core.choose_profile(Some(&name("mine"))).expect("a profile");
    })
    .nothing();
    assert_eq!(layers(&mut rig), stack(&["mine"]));
    commits(&mut rig, 1, &[NOTEPAD], Before::NoFocus);
    assert_eq!(layers(&mut rig), stack(&["mine", "notepad"]));
    // Notepad's profile gives it: nothing is written.
    let unfollow =
        |rig: &mut Rig| rig.does(|cx| cx.set_setting::<FollowCaret>(false, &Pressed::fixture()));
    unfollow(&mut rig).nothing();
    let values = |rig: &mut Rig| {
        rig.read(|core| {
            let (base, profiles) = core.settings.values();
            let follows = core.setting::<FollowCaret>();
            let describes = core.setting::<DelayedCharacterDescriptions>();
            (base.clone(), profiles, (follows, describes))
        })
    };
    let base = Settings::new(SettingsFile::default()).values().0.clone();
    let mut profiles = BTreeMap::from([
        (name("mine"), Profile::default()),
        (name("notepad"), follows(false)),
        (name("wordpad"), describes(true)),
    ]);
    assert_eq!(
        values(&mut rig),
        (base.clone(), profiles.clone(), (false, false))
    );
    // So in WordPad its own profile's value is read, and the base's for the rest.
    commits(&mut rig, 2, &[WORDPAD], Before::Current);
    assert_eq!(layers(&mut rig), stack(&["mine", "wordpad"]));
    assert_eq!(
        values(&mut rig),
        (base.clone(), profiles.clone(), (true, true))
    );
    // A value no layer gives goes into the top, the choice.
    unfollow(&mut rig).nothing();
    profiles.insert(name("mine"), follows(false));
    assert_eq!(
        values(&mut rig),
        (base.clone(), profiles.clone(), (false, true))
    );
    // So does one unlike what a lower profile gives, which that keeps.
    rig.does(|cx| cx.set_setting::<DelayedCharacterDescriptions>(false, &Pressed::fixture()))
        .nothing();
    let both = follows(false).with::<DelayedCharacterDescriptions>(false);
    profiles.insert(name("mine"), both);
    assert_eq!(
        values(&mut rig),
        (base.clone(), profiles.clone(), (false, false))
    );
    // With no profile in force, into the base.
    rig.change(|core| core.choose_profile(None).expect("none"))
        .nothing();
    assert_eq!(layers(&mut rig), stack(&["wordpad"]));
    commits(&mut rig, 3, &[EXPLORER], Before::Stale);
    assert_eq!(layers(&mut rig), stack(&[]));
    assert_eq!(unfollow(&mut rig), ["save"]);
    let base = base.with::<FollowCaret>(false);
    assert_eq!(values(&mut rig), (base, profiles, (false, false)));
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
    let mut loaded = SettingsFile::default();
    loaded.global.locale = Some("de".to_owned());
    loaded.per_profile.speech = SpeechConfig {
        synthesizer: Some("absent".to_owned()),
        synth_settings: [("absent".to_owned(), own.into())].into(),
        ..SpeechConfig::default()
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
    expected.per_profile.reader.follow_caret = false;
    assert_eq!(rig.saved, [expected]);
}

#[test]
fn every_entry_of_the_ancestry_names_a_layer_the_focuss_program_first_each_once() {
    let mut rig = with_programs(&[("notepad", follows(false)), ("explorer", follows(true))]);
    // Notepad, in Explorer, in another Notepad process.
    commits(
        &mut rig,
        1,
        &[NOTEPAD, EXPLORER, NOTEPAD_TOO],
        Before::NoFocus,
    );
    assert_eq!(layers(&mut rig), stack(&["notepad", "explorer"]));
    assert!(!rig.read(|core| core.setting::<FollowCaret>()));
    // Explorer, in Notepad: the ancestry's order decides.
    commits(&mut rig, 2, &[EXPLORER, NOTEPAD], Before::Stale);
    assert_eq!(layers(&mut rig), stack(&["explorer", "notepad"]));
    assert!(rig.read(|core| core.setting::<FollowCaret>()));
}

#[test]
fn a_console_window_is_named_after_its_client_not_its_host() {
    let mut rig = with_programs(&[("cmd", follows(false)), ("conhost", follows(true))]);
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
            "work FocusWindow(Foreground)",
            "stop all speech",
            "say c1"
        ]
    );
    assert_eq!(layers(&mut rig), stack(&["cmd"]));
}

#[test]
fn a_process_id_used_again_enters_its_new_names_trigger() {
    let mut rig = with_programs(&[("notepad", follows(false)), ("calc", follows(true))]);
    commits(&mut rig, 1, &[NOTEPAD], Before::NoFocus);
    assert_eq!(layers(&mut rig), stack(&["notepad"]));
    exited(&mut rig, 50);
    process(&mut rig, 50);
    commits(&mut rig, 2, &[(50, "calc")], Before::Current);
    assert_eq!(layers(&mut rig), stack(&["calc"]));
}

#[test]
fn a_program_whose_name_was_not_read_enters_none() {
    let mut rig = with_programs(&[("notepad", follows(false))]);
    // The focus's window's owner could not be read, and its ancestor's is
    // one Windows lets no one open, so its name was not read. The reader that
    // finds the focus's node names Notepad as the owner, which names neither.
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
    let found = windowed(crate::sim::found(1, 1), |window| {
        window.program = ProgramOf::Owner(program(NOTEPAD));
    });
    let steps = vec![StepOutcome::Done(Done::Read(found))];
    assert_eq!(
        rig.answer(APP, super::inputs::answered(steps)),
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
    let mut rig = with_programs(&[("notepad", follows(false))]);
    commits(&mut rig, 1, &[NOTEPAD], Before::NoFocus);
    assert_eq!(layers(&mut rig), stack(&["notepad"]));
    exited(&mut rig, 50);
    assert_eq!(layers(&mut rig), stack(&["notepad"]));
    commits(&mut rig, 2, &[EXPLORER], Before::Current);
    assert_eq!(layers(&mut rig), stack(&[]));
}

/// Programs 50 (notepad) and 60 (Verbatim), each with a profile.
fn with_verbatim() -> Rig {
    let mut rig = with_programs(&[("notepad", follows(false)), ("verbatim", follows(true))]);
    process(&mut rig, 60);
    rig
}

fn hold(rig: &mut Rig) -> Hold {
    rig.read(|core| core.settings.hold().clone())
}

#[test]
fn the_layers_are_held_while_the_focus_is_in_verbatims_own_windows() {
    let mut rig = with_verbatim();
    commits(&mut rig, 1, &[NOTEPAD, EXPLORER], Before::NoFocus);
    assert_eq!(layers(&mut rig), stack(&["notepad"]));
    // The settings window, opened from Notepad, keeps Notepad's profile.
    commits(&mut rig, 2, &[VERBATIM], Before::Stale);
    let names = vec![told("notepad"), told("explorer")];
    let held = Hold::Held(StackedBy::fixture(names, false));
    assert_eq!(hold(&mut rig), held);
    assert_eq!(layers(&mut rig), stack(&["notepad"]));
    // Another of its windows keeps the hold.
    commits(&mut rig, 3, &[VERBATIM, VERBATIM], Before::Stale);
    assert_eq!(hold(&mut rig), held);
}

/// The navigator follows a focus by the settings in force for that focus, and not by those
/// of the one before: NVDA switches profiles first (`api.py` 183 to 190).
#[test]
fn the_navigator_follows_a_focus_by_the_settings_of_its_own_program() {
    let stays = Profile::default().with::<FollowFocus>(false);
    // Verbatim's own windows are under the settings of the program they were opened from.
    for focuses in [
        &[(EXPLORER, true), (NOTEPAD, false), (VERBATIM, false)][..],
        &[(NOTEPAD, false), (WORDPAD, true)],
    ] {
        let mut rig = with_programs(&[("notepad", stays.clone())]);
        process(&mut rig, VERBATIM.0);
        let before = [Before::NoFocus, Before::Current, Before::Stale];
        for ((number, before), (owner, follows)) in (1..).zip(before).zip(focuses) {
            commits(&mut rig, number, &[*owner], before);
            let on_focus = rig.reducer.core().navigator_is_focus();
            assert_eq!(on_focus, *follows, "{owner:?}");
        }
    }
}

#[test]
fn leaving_verbatims_windows_returns_to_the_ancestry_layers() {
    let mut rig = with_verbatim();
    commits(&mut rig, 1, &[NOTEPAD], Before::NoFocus);
    assert_eq!(layers(&mut rig), stack(&["notepad"]));
    commits(&mut rig, 2, &[VERBATIM], Before::Current);
    commits(&mut rig, 3, &[EXPLORER], Before::Stale);
    assert_eq!(hold(&mut rig), Hold::FromAncestry);
    assert_eq!(layers(&mut rig), stack(&[]));
}

#[test]
fn a_first_focus_in_verbatims_windows_holds_nothing_and_takes_the_ancestry() {
    let mut rig = with_verbatim();
    commits(&mut rig, 1, &[VERBATIM], Before::NoFocus);
    assert_eq!(layers(&mut rig), stack(&["verbatim"]));
    assert_eq!(hold(&mut rig), Hold::FromAncestry);
    // And a second there still takes the ancestry.
    commits(&mut rig, 2, &[VERBATIM, NOTEPAD], Before::Current);
    assert_eq!(hold(&mut rig), Hold::FromAncestry);
    assert_eq!(layers(&mut rig), stack(&["verbatim", "notepad"]));
}

#[test]
fn say_alls_trigger_is_held_the_same_way() {
    let mut settings = Settings::new(SettingsFile::default());
    settings.add(name("reading"), follows(false), vec![Trigger::SayAll]);
    let notepad = |say_all| StackedBy::fixture(vec![told("notepad")], say_all);
    let verbatim = |say_all| StackedBy::fixture(vec![told("verbatim")], say_all);
    // Say-all read as the focus entered Verbatim's window: its profile stays
    // though say-all has since stopped.
    settings.committed(Some(notepad(true)), &told("verbatim"));
    assert_eq!(settings.hold(), &Hold::Held(notepad(true)));
    assert_eq!(settings.stack(&verbatim(false)), stack(&["reading"]));
    // And it did not: it stays out though say-all has since begun.
    let mut settings = Settings::new(SettingsFile::default());
    settings.add(name("reading"), follows(false), vec![Trigger::SayAll]);
    settings.committed(Some(notepad(false)), &told("verbatim"));
    assert_eq!(settings.stack(&verbatim(true)), stack(&[]));
}

#[test]
fn the_hold_takes_whether_say_all_reads_from_its_record() {
    let mut rig = with_verbatim();
    commits(&mut rig, 1, &[NOTEPAD], Before::NoFocus);
    assert_eq!(layers(&mut rig), stack(&["notepad"]));
    super::say_all::reading(&mut rig).nothing();
    // Its settings window, opened from Notepad as say-all reads, whose
    // commit's cut then stops it.
    commits(&mut rig, 2, &[VERBATIM], Before::Current);
    let held = Hold::Held(StackedBy::fixture(vec![told("notepad")], true));
    assert_eq!(hold(&mut rig), held);
}

#[test]
fn a_press_is_counted_again_within_the_multi_press_timeout_of_the_file() {
    let mut file = SettingsFile::default();
    file.per_profile.keyboard.multi_press_timeout_ms = verbatim_settings::MultiPressMs::new(900);
    let mut rig = Rig::starting_from(file).pool_up("apply speech espeak, onecore");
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
fn a_caret_command_during_say_all_says_no_line_when_the_profile_lets_it_skim() {
    for (skim, said) in [
        (SkimReading::On, None),
        (SkimReading::Off, Some("say beta")),
    ] {
        let mut rig = super::caret::edit_field();
        rig.change(move |core| {
            let skims = Profile::default().with::<AllowSkimReadingInSayAll>(skim);
            core.add_profile(name("skims"), skims, Vec::new());
            core.choose_profile(Some(&name("skims")))
                .expect("a profile");
        })
        .nothing();
        assert_eq!(layers(&mut rig), stack(&["skims"]));
        super::say_all::reading(&mut rig).nothing();
        let down = super::caret::caret_key(&mut rig, 1, TextUnit::Line);
        assert_eq!(down, ["ask 40 Caret ReadText"]);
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
