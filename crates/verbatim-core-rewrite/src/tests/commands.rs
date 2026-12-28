//! Commands: what a press finds, layer by layer with the user's map first at
//! each, whether it may run, the press count, say-all's resume, and the
//! requests a command makes.

use std::time::Duration;

use verbatim_input::{
    DecisionConfig, GestureMap, HoldPermit, HookedKey, KeyEvent, KeyInput, KeySource, KeyUse,
    TestMachine,
};
use verbatim_model::stroke::Modifier;
use verbatim_model::{GestureId, KeySeq, KeyboardLayout, Role};
use verbatim_settings::Settings as SettingsFile;

use super::APP;
use super::behaviours::{commits_ancestry, control};
use super::classic;
use super::inputs::addressed;
use super::keys::press;
use super::msaa::client;
use super::rig::Did;
use super::rig::Rig;
use crate::commands::{
    AfterSayAll, AncestryNode, Chord, Command, Emulated, Flags, Gate, Help, Layer, Refused, Remap,
    RemapTo, Resolved, SayAllAtPress, SayAllMode, Scope, Session, SkimReading, Sleep, UserMap,
    may_run, resolve_in, resumes,
};
use crate::features::editable_text::{self, Script};
use crate::features::{self, CommandName, probe};
use crate::machinery::commands::Job as Machinery;
use crate::machinery::queue::Entry;
use crate::objects::behaviours::Is;
use crate::{
    Core, Cx, Input, KeySpeech, NeverSent, PointerMove, PointerMoved, Press, Pressed, ScreenPoint,
    ScreenRect, Shell, WorkDone, hooked,
};

/// A probe command's job, named `name`.
fn job(name: &'static str, press: Pressed) -> features::Job {
    probe::Job::command(name, press, |_cx, _press| async { Ok(()) }).into()
}

/// Commands at every layer, most of them for `kb:a`.
static LAYERS: &[Command] = &[
    // Never applies, so the next one does.
    Command::new(
        CommandName::Probe(1),
        Scope::Focus(Is::EditableText, |_focus, _press| None),
        (&["kb:a"], KeyUse::Swallowed),
        Flags::DEFAULT,
    ),
    Command::new(
        CommandName::Probe(2),
        Scope::Focus(Is::EditableText, |_focus, press| {
            Some(job("edit field", press))
        }),
        (&["kb:a", "kb:e"], KeyUse::Swallowed),
        Flags::DEFAULT,
    ),
    Command::new(
        CommandName::Probe(3),
        Scope::FocusOrAncestor(Is::TreeViewItem, |on, press| {
            let name = match on.at() {
                AncestryNode::Focus(_) => "tree item focus",
                AncestryNode::Ancestor(ancestor) if ancestor.place() == 1 => "tree item ancestor 1",
                AncestryNode::Ancestor(_) => "tree item ancestor further",
            };
            Some(job(name, press))
        }),
        (&["kb:a", "kb:b"], KeyUse::Swallowed),
        Flags::DEFAULT,
    ),
    Command::new(
        CommandName::Probe(4),
        Scope::Profiles("profiles", |_cx, _press| Box::pin(async { Ok(()) })),
        (&["kb:a", "kb:c"], KeyUse::Swallowed),
        Flags::DEFAULT,
    ),
    Command::new(
        CommandName::Probe(5),
        Scope::Global("global", |_cx, _press| Box::pin(async { Ok(()) })),
        (&["kb:a", "kb:c", "kb:d", "kb:shift"], KeyUse::Swallowed),
        Flags::DEFAULT,
    ),
    Command::new(
        CommandName::Probe(6),
        Scope::FocusOrAncestor(Is::EditableText, |on, press| {
            let name = match on.at() {
                AncestryNode::Focus(_) => "edit on focus",
                AncestryNode::Ancestor(_) => "edit on ancestor",
            };
            Some(job(name, press))
        }),
        (&["kb:y"], KeyUse::Swallowed),
        Flags::DEFAULT,
    ),
];

static COMMANDS: &[&[Command]] = &[LAYERS];

/// The gate of an unlocked session, awake, with input help off.
const OPEN: Gate = Gate::new(Session::Unlocked, Sleep::Awake, Help::Off);

fn gesture(raw: &str) -> GestureId {
    GestureId::parse(raw).expect("a gesture")
}

/// What a press of `raw` comes to among [`COMMANDS`]: the job's name and
/// its command, or what refused it.
fn found(core: &Core, raw: &str, map: &UserMap) -> String {
    named(resolve_in(core, &gesture(raw), COMMANDS, map, OPEN))
}

fn named(resolved: Resolved) -> String {
    match resolved {
        Resolved::Runs(job) => match (job.command(), job) {
            (Some(command), job) => format!("{} {command:?}", job.name()),
            (None, features::Job::Commands(job)) => format!("{job:?}"),
            (None, job) => panic!("{} is no command's job", job.name()),
        },
        Resolved::Refused(refused) => format!("{refused:?}"),
    }
}

/// An edit field focused, with no ancestor.
fn edit_field() -> Rig {
    commits_ancestry(
        control(1, Role::Document, "RichEditD2DPT", Some(true)),
        Vec::new(),
        "c1 Document alpha",
    )
    .0
}

/// A plain control focused in two tree view items, MSAA objects as every item
/// of a `SysTreeView32` is, then an edit field, then a plain control. No
/// recording has a focused tree view item inside another.
fn in_tree() -> Rig {
    let item = |number| {
        let item = control(number, Role::TreeItem, "SysTreeView32", None);
        let child = i32::try_from(number).expect("small");
        addressed(item, client(child))
    };
    let ancestors = vec![
        item(2),
        item(3),
        control(4, Role::Document, "RichEditD2DPT", Some(true)),
        control(5, Role::Pane, "Pane", None),
    ];
    commits_ancestry(
        control(1, Role::Button, "Button", None),
        ancestors,
        "c1 Button",
    )
    .0
}

fn remap(raw: &str, layer: Layer, to: RemapTo) -> Remap {
    Remap::new(gesture(raw), layer, to)
}

fn chord() -> Chord {
    Chord::new(vec![Modifier::Control], 0x46, 0x21, false)
}

/// Control+F's emulation, whose gesture runs no command.
fn emulated() -> Emulated {
    Emulated::new(gesture("kb:control+f"), chord())
}

#[test]
fn each_layer_finds_its_own_commands_in_nvdas_order() {
    let none = UserMap::default();
    let rig = edit_field();
    let core = rig.reducer.core();
    // The focus first, its first command that applies, then the profiles,
    // then the global commands.
    assert_eq!(found(&core, "kb:a", &none), "edit field Probe(2)");
    assert_eq!(found(&core, "kb:c", &none), "profiles Probe(4)");
    assert_eq!(found(&core, "kb:d", &none), "global Probe(5)");
    assert_eq!(found(&core, "kb:z", &none), "Unbound");
    // Gestures are matched normalized.
    assert_eq!(found(&core, "kb:E", &none), "edit field Probe(2)");
    drop(core);
    let rig = in_tree();
    let core = rig.reducer.core();
    // A command that propagates binds to the nearest ancestor with its
    // behaviour, and one of the focus's alone is not found above it, though
    // an ancestor has its behaviour.
    assert_eq!(found(&core, "kb:a", &none), "tree item ancestor 1 Probe(3)");
    assert_eq!(found(&core, "kb:b", &none), "tree item ancestor 1 Probe(3)");
    assert_eq!(found(&core, "kb:e", &none), "Unbound");
    assert_eq!(found(&core, "kb:y", &none), "edit on ancestor Probe(6)");
    drop(core);
    let rig = classic::item("SysTreeView32", Role::TreeItem);
    assert_eq!(
        found(&rig.reducer.core(), "kb:b", &none),
        "tree item focus Probe(3)"
    );
    // With no focus, only the profiles and the global commands.
    let rig = Rig::new();
    let core = rig.reducer.core();
    assert_eq!(found(&core, "kb:a", &none), "profiles Probe(4)");
    assert_eq!(found(&core, "kb:e", &none), "Unbound");
}

#[test]
fn the_users_map_is_checked_at_each_layer_before_its_own_commands() {
    let edit = Layer::Behaviour(Is::EditableText);
    let tree = Layer::Behaviour(Is::TreeViewItem);
    let rig = edit_field();
    let core = rig.reducer.core();
    // A gesture mapped to a command of the layer runs it.
    let map = UserMap::new(vec![remap(
        "kb:x",
        edit,
        RemapTo::Command(CommandName::Probe(2)),
    )]);
    assert_eq!(found(&core, "kb:x", &map), "edit field Probe(2)");
    // A gesture unbound at a layer goes on to the next.
    let map = UserMap::new(vec![remap("kb:a", edit, RemapTo::Unbound)]);
    assert_eq!(found(&core, "kb:a", &map), "profiles Probe(4)");
    let map = UserMap::new(vec![
        remap("kb:a", edit, RemapTo::Unbound),
        remap("kb:a", Layer::Profiles, RemapTo::Unbound),
    ]);
    assert_eq!(found(&core, "kb:a", &map), "global Probe(5)");
    let map = UserMap::new(vec![remap("kb:d", Layer::Global, RemapTo::Unbound)]);
    assert_eq!(found(&core, "kb:d", &map), "Unbound");
    // An entry for a layer the press does not reach is not read.
    let map = UserMap::new(vec![remap("kb:a", tree, RemapTo::Unbound)]);
    assert_eq!(found(&core, "kb:a", &map), "edit field Probe(2)");
    // A mapping to a command another layer holds runs it there.
    let map = UserMap::new(vec![remap(
        "kb:x",
        Layer::Global,
        RemapTo::Command(CommandName::Probe(5)),
    )]);
    assert_eq!(found(&core, "kb:x", &map), "global Probe(5)");
    // An emulation at the focus emulates its key.
    let map = UserMap::new(vec![remap("kb:a", edit, RemapTo::Emulates(emulated()))]);
    assert_eq!(
        found(&core, "kb:a", &map),
        format!("Emulate({:?})", emulated())
    );
    drop(core);
    // At an ancestor, an emulation does not apply, but a command does.
    let rig = in_tree();
    let core = rig.reducer.core();
    let map = UserMap::new(vec![remap("kb:z", tree, RemapTo::Emulates(emulated()))]);
    assert_eq!(found(&core, "kb:z", &map), "Unbound");
    let map = UserMap::new(vec![remap(
        "kb:z",
        tree,
        RemapTo::Command(CommandName::Probe(3)),
    )]);
    assert_eq!(found(&core, "kb:z", &map), "tree item ancestor 1 Probe(3)");
}

#[test]
fn an_ancestors_map_entry_decides_its_layer_as_nvdas_does() {
    let edit = Layer::Behaviour(Is::EditableText);
    let rig = in_tree();
    let core = rig.reducer.core();
    // The edit field, the third ancestor, holds a command of the focus's
    // alone: the entry takes the layer, which runs nothing, and its own
    // binding is not reached.
    let to_focus = RemapTo::Command(CommandName::Probe(2));
    let map = UserMap::new(vec![remap("kb:y", edit, to_focus)]);
    assert_eq!(found(&core, "kb:y", &map), "Unbound");
    // An emulation there does not propagate, and takes the layer too.
    let map = UserMap::new(vec![remap("kb:y", edit, RemapTo::Emulates(emulated()))]);
    assert_eq!(found(&core, "kb:y", &map), "Unbound");
    // An entry naming a command the layer does not hold goes on to the
    // next entry, then the layer's own binding.
    let to_global = RemapTo::Command(CommandName::Probe(5));
    let map = UserMap::new(vec![remap("kb:y", edit, to_global)]);
    assert_eq!(found(&core, "kb:y", &map), "edit on ancestor Probe(6)");
    let map = UserMap::new(vec![
        remap("kb:y", edit, RemapTo::Command(CommandName::Probe(5))),
        remap("kb:y", edit, RemapTo::Command(CommandName::Probe(6))),
    ]);
    assert_eq!(found(&core, "kb:y", &map), "edit on ancestor Probe(6)");
}

#[test]
fn a_modifier_runs_nothing_and_forgets_nothing() {
    let rig = Rig::new();
    let core = rig.reducer.core();
    assert_eq!(found(&core, "kb:shift", &UserMap::default()), "Passes");
    let help = Gate::new(Session::Unlocked, Sleep::Awake, Help::On);
    let resolved = resolve_in(
        &core,
        &gesture("kb:shift"),
        COMMANDS,
        &UserMap::default(),
        help,
    );
    assert_eq!(named(resolved), "Described");
}

#[test]
fn the_lock_screen_sleep_mode_and_input_help_decide_in_nvdas_order() {
    let safe = Flags::DEFAULT.safe_on_lock_screen();
    let wakes = safe.runs_in_sleep();
    let bypasses = wakes.runs_in_input_help();
    let locked = Gate::new(Session::Locked, Sleep::Awake, Help::Off);
    let asleep = Gate::new(Session::Unlocked, Sleep::Asleep, Help::Off);
    let full = Gate::new(Session::Unlocked, Sleep::Full, Help::Off);
    let help = Gate::new(Session::Unlocked, Sleep::Awake, Help::On);
    let locked_help = Gate::new(Session::Locked, Sleep::Awake, Help::On);
    let cases = [
        (Flags::DEFAULT, OPEN, Ok(())),
        (Flags::DEFAULT, locked, Err(Refused::Unbound)),
        (Flags::DEFAULT, locked_help, Err(Refused::Described)),
        (safe, locked, Ok(())),
        (safe, asleep, Err(Refused::Passes)),
        (wakes, asleep, Ok(())),
        (wakes, full, Err(Refused::Passes)),
        (wakes, help, Err(Refused::Described)),
        (bypasses, help, Ok(())),
        (bypasses, locked_help, Ok(())),
    ];
    for (flags, gate, runs) in cases {
        assert_eq!(may_run(flags, gate), runs, "{flags:?} {gate:?}");
    }
    let rig = edit_field();
    let core = rig.reducer.core();
    let none = UserMap::default();
    let resolved = |raw, gate| named(resolve_in(&core, &gesture(raw), COMMANDS, &none, gate));
    assert_eq!(resolved("kb:a", locked), "Unbound");
    assert_eq!(resolved("kb:z", asleep), "Passes");
    assert_eq!(resolved("kb:z", help), "Described");
}

#[test]
fn say_all_goes_on_after_a_command_only_in_its_own_mode_when_skimming() {
    let caret = AfterSayAll::Resumes(SayAllMode::Caret);
    let reading = SayAllAtPress::Running(SayAllMode::Caret);
    let review = SayAllAtPress::Running(SayAllMode::Review);
    let cases = [
        (caret, reading, SkimReading::On, Some(SayAllMode::Caret)),
        (caret, reading, SkimReading::Off, None),
        (caret, review, SkimReading::On, None),
        (caret, SayAllAtPress::NotRunning, SkimReading::On, None),
        (AfterSayAll::Stays, reading, SkimReading::On, None),
    ];
    for (after, at_press, skim, mode) in cases {
        assert_eq!(
            resumes(after, at_press, skim),
            mode,
            "{after:?} {at_press:?} {skim:?}"
        );
    }
    // Skim reading is off, NVDA's default, so no press resumes it.
    let line = &editable_text::COMMANDS[0];
    assert!(!Pressed::stamped(line, reading).will_say_all_resume(SkimReading::Off));
}

/// Two commands whose jobs say the press count.
pub(super) static COUNTED: &[Command] = &[
    Command::new(
        CommandName::Probe(1),
        Scope::Global("a", |_cx, _press| Box::pin(async { Ok(()) })),
        (&[], KeyUse::Swallowed),
        Flags::DEFAULT,
    ),
    Command::new(
        CommandName::Probe(2),
        Scope::Global("b", |_cx, _press| Box::pin(async { Ok(()) })),
        (&[], KeyUse::Swallowed),
        Flags::DEFAULT,
    ),
];

/// The job of `press`, which says the press count.
fn says_count(press: Pressed) -> probe::Job {
    probe::Job::command("count", press, |mut cx: Cx, _| async move {
        let count = cx.read(Core::press_count);
        cx.say(count.to_string());
        Ok(())
    })
}

/// A press of `command`, whose job says the press count.
#[track_caller]
pub(super) fn counted(rig: &mut Rig, command: &'static Command) -> Did {
    let job = says_count(Pressed::stamped(command, SayAllAtPress::NotRunning));
    let key = Press::new(
        KeySeq::new(1),
        crate::Goes::NOT_NOW,
        rig.now,
        KeySpeech::Untouched,
        false,
    );
    rig.step(Input::Pressed(key, Resolved::Runs(job.into())))
}

#[test]
fn a_command_run_again_within_the_timeout_is_counted() {
    let (a, b) = (&COUNTED[0], &COUNTED[1]);
    let mut rig = Rig::new();
    let mut said = rig.done();
    let mut step = |rig: &mut Rig, pass: u64, run: &mut dyn FnMut(&mut Rig) -> Did| {
        said.push(rig.pass(Duration::from_millis(pass)));
        said.push(run(rig));
    };
    step(&mut rig, 0, &mut |rig| counted(rig, a));
    step(&mut rig, 400, &mut |rig| counted(rig, a));
    step(&mut rig, 400, &mut |rig| counted(rig, a));
    // Past the timeout.
    step(&mut rig, 501, &mut |rig| counted(rig, a));
    // Another command.
    step(&mut rig, 0, &mut |rig| counted(rig, b));
    step(&mut rig, 0, &mut |rig| counted(rig, b));
    // A job that is no command's leaves the count.
    step(&mut rig, 0, &mut |rig| rig.probe(|_cx| async { Ok(()) }));
    step(&mut rig, 0, &mut |rig| counted(rig, b));
    // A key bound to nothing forgets the last command.
    step(&mut rig, 0, &mut |rig| {
        let key = Press::new(
            KeySeq::new(2),
            crate::Goes::NOT_NOW,
            rig.now,
            KeySpeech::Untouched,
            false,
        );
        rig.step(Input::Pressed(key, Resolved::Refused(Refused::Unbound)))
    });
    step(&mut rig, 0, &mut |rig| counted(rig, b));
    // A modifier forgets nothing, nor does a press input help describes.
    step(&mut rig, 0, &mut |rig| {
        let mut did = rig.done();
        for (number, refused) in [(3, Refused::Passes), (4, Refused::Described)] {
            let key = Press::new(
                KeySeq::new(number),
                crate::Goes::NOT_NOW,
                rig.now,
                KeySpeech::Untouched,
                false,
            );
            did.push(rig.step(Input::Pressed(key, Resolved::Refused(refused))));
        }
        did
    });
    step(&mut rig, 0, &mut |rig| counted(rig, b));
    let counts = ["0", "1", "2", "0", "0", "1", "2", "0", "1"];
    assert_eq!(said, counts.map(|count| format!("say {count}")));
    assert!(rig.idle());
}

/// What the keyboard hook tells Core of `keys` pressed, or let go of, one every
/// 50 milliseconds, with NVDA+T bound to a command whose job says the press count.
#[track_caller]
fn typed(keys: &[(u16, bool)]) -> Did {
    let gesture = GestureId::parse("kb:t+verbatim").expect("a gesture");
    let mut machine = TestMachine::new(
        DecisionConfig::of_test(),
        GestureMap::from_iter([(gesture, KeyUse::Swallowed)]),
    );
    let mut rig = Rig::new();
    let mut said = rig.done();
    let mut key = KeySeq::NONE_YET;
    for &(vk, pressed) in keys {
        said.push(rig.pass(Duration::from_millis(50)));
        let event = KeyEvent {
            vk,
            scan_code: 0,
            extended: vk == INSERT,
            injected: false,
            pressed,
        };
        let decision = machine.on_key(KeyInput {
            event,
            now: rig.now.0,
            num_lock: false,
            source: KeySource::User,
            permit: HoldPermit::None,
            may_mask: false,
            core: verbatim_model::CoreResponsiveness::Responsive,
        });
        if pressed {
            key = KeySeq::after(key);
        }
        let told = HookedKey::for_core(key, rig.now.0, event, KeySource::User, decision);
        let Some(told) = told else { continue };
        let counts = |_: &Core, _: &GestureId| {
            let press = Pressed::stamped(&COUNTED[0], SayAllAtPress::NotRunning);
            Resolved::Runs(says_count(press).into())
        };
        let inputs = hooked(&rig.reducer.core(), &told, counts);
        for input in inputs {
            said.push(rig.step(input));
        }
    }
    said
}

const INSERT: u16 = 0x2D;

/// The presses NVDA counts (`executeScript` and `getLastScriptRepeatCount`,
/// `scriptHandler.py` 284 to 292 and 302 to 311). A modifier between two presses
/// leaves the count, as its gesture ends before the last script is forgotten
/// (`inputCore.py` 629 to 630 and 651 to 654). Each auto-repeat of a held key
/// counts, as `internal_keyDownEvent` executes its gesture too
/// (`keyboardHandler.py` 312). Another key ends the count, and so does the modifier
/// tapped twice, whose second tap goes to the application as a key of its own
/// (`keyboardHandler.py` 249 to 263).
#[test]
fn a_press_is_counted_past_a_modifier_and_at_each_auto_repeat() {
    const T: u16 = 0x54;
    const SHIFT: u16 = 0xA0;
    const A: u16 = 0x41;
    let (down, up) = (|vk| (vk, true), |vk| (vk, false));
    let insert_again = [
        down(INSERT),
        down(T),
        up(T),
        up(INSERT),
        down(INSERT),
        down(T),
    ];
    assert_eq!(typed(&insert_again), ["say 0", "say 1"]);
    let shift_tapped = [
        down(INSERT),
        down(T),
        up(T),
        down(SHIFT),
        up(SHIFT),
        down(T),
    ];
    assert_eq!(typed(&shift_tapped), ["say 0", "say 1"]);
    let held = [down(INSERT), down(T), down(T), down(T)];
    assert_eq!(typed(&held), ["say 0", "say 1", "say 2"]);
    let another = [
        down(INSERT),
        down(T),
        up(T),
        up(INSERT),
        down(A),
        up(A),
        down(INSERT),
        down(T),
    ];
    assert_eq!(typed(&another), ["say 0", "say 0"]);
    let insert_tapped_twice = [
        down(INSERT),
        down(T),
        up(T),
        up(INSERT),
        down(INSERT),
        up(INSERT),
        down(INSERT),
        up(INSERT),
        down(INSERT),
        down(T),
    ];
    assert_eq!(typed(&insert_tapped_twice), ["say 0", "say 0"]);
}

#[test]
fn an_emulated_chord_follows_the_held_key_and_is_never_repeated() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(counted(&mut rig, &COUNTED[0]), ["say 0"]);
    let pressed = format!("press {:?}", chord());
    assert_eq!(
        press(
            &mut rig,
            1,
            probe::Job::new("emulate", |mut cx: Cx| async move {
                cx.press(chord())?;
                Ok(())
            }),
        ),
        ["keys held 1", &pressed]
    );
    assert_eq!(counted(&mut rig, &COUNTED[0]), ["say 0"]);
    assert!(rig.idle());
}

/// A press of the user's map entry's emulation of `emulated`.
#[track_caller]
fn emulates(rig: &mut Rig, emulated: Emulated) -> Did {
    let key = Press::new(
        KeySeq::new(2),
        crate::Goes::NOT_NOW,
        rig.now,
        KeySpeech::Untouched,
        false,
    );
    let job = Machinery::Emulate(emulated);
    rig.step(Input::Pressed(key, Resolved::Runs(job.into())))
}

#[test]
fn an_emulation_with_no_command_sends_its_chord_and_forgets_the_last() {
    let mut rig = Rig::new();
    assert_eq!(counted(&mut rig, &COUNTED[0]), ["say 0"]);
    let pressed = format!("press {:?}", chord());
    assert_eq!(emulates(&mut rig, emulated()), [pressed]);
    assert_eq!(counted(&mut rig, &COUNTED[0]), ["say 0"]);
    // A modifier's emulation runs nothing and is sent.
    let shift = Chord::new(Vec::new(), 0x10, 0x2A, false);
    assert_eq!(
        emulates(&mut rig, Emulated::new(gesture("kb:shift"), shift.clone())),
        [format!("press {shift:?}")]
    );
    assert!(rig.idle());
}

#[test]
fn an_emulation_runs_the_command_its_gesture_resolves_to_at_its_turn() {
    let mut rig = edit_field();
    let down = Chord::new(Vec::new(), 0x28, 0x50, true);
    assert_eq!(
        emulates(&mut rig, Emulated::new(gesture("kb:downarrow"), down)),
        ["ask 40 Caret ReadText"]
    );
    // The caret command reads where the caret is, and no chord is sent.
}

#[test]
fn a_chord_is_never_sent_once_its_key_was_dropped() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(
        rig.probe(|cx| super::inputs::ask(cx, APP, 1)),
        ["ask 40 Activate"]
    );
    press(
        &mut rig,
        1,
        probe::Job::new("emulate", |mut cx: Cx| async move {
            let sent = cx.press(chord());
            cx.say(format!("{sent:?}"));
            Ok(())
        }),
    )
    .nothing();
    super::keys::switch_away(&mut rig).nothing();
    assert_eq!(
        rig.answer(APP, super::inputs::activated()),
        ["say Ok(None)", &super::drain::reads(&[9])]
    );
    // The switch runs first, then the job finds its key dropped.
    let never = format!("say {:?}", Err::<(), _>(NeverSent));
    let then = [super::drain::SWITCHED.as_slice(), &[never.as_str()]].concat();
    assert_eq!(super::drain::accepts(&mut rig, &[9]), then);
    assert!(rig.idle());
}

#[test]
fn the_pointer_is_moved_by_the_shell_which_says_what_became_of_it() {
    let to = ScreenPoint::new(10, 20);
    let only_within = ScreenRect::new(0, 0, 100, 40);
    let work = PointerMove::new(to, only_within);
    let answers = [
        (
            Some(WorkDone::Pointer(PointerMoved::Moved)),
            "say Ok(Moved)",
        ),
        (
            Some(WorkDone::Pointer(PointerMoved::Outside)),
            "say Ok(Outside)",
        ),
        (Some(WorkDone::Failed), "say Err(Failed)"),
        (Some(WorkDone::NotBuilt), "say Err(NotBuilt)"),
    ];
    for (done, said) in answers {
        let mut rig = Rig::new();
        assert_eq!(
            rig.probe(move |mut cx: Cx| async move {
                let moved = cx.blocking(Shell::move_pointer(work)).await;
                cx.say(format!("{moved:?}"));
                Ok(())
            }),
            [format!("work MovePointer({work:?})")]
        );
        let number = rig.work.expect("work began");
        assert_eq!(rig.step(Input::worked(number, done)), [said]);
        assert!(rig.idle());
    }
}

#[test]
fn an_edit_fields_caret_keys_are_its_commands() {
    let rig = edit_field();
    let core = rig.reducer.core();
    let none = UserMap::default();
    let commands: &'static [&'static [Command]] = features::COMMANDS;
    let script = |raw| {
        let resolved = resolve_in(&core, &gesture(raw), commands, &none, OPEN);
        match resolved {
            Resolved::Runs(job) => job.command(),
            Resolved::Refused(_) => None,
        }
    };
    let by = |script| Some(CommandName::EditableText(script));
    for raw in ["kb:uparrow", "kb:downarrow", "kb:pageup", "kb:pagedown"] {
        assert_eq!(script(raw), by(Script::MoveByLine), "{raw}");
    }
    assert_eq!(script("kb:control+home"), by(Script::MoveByLine));
    assert_eq!(script("kb:control+end"), by(Script::MoveByLine));
    for raw in ["kb:leftarrow", "kb:rightarrow", "kb:home", "kb:end"] {
        assert_eq!(script(raw), by(Script::MoveByCharacter), "{raw}");
    }
    for raw in ["kb:control+leftarrow", "kb:control+rightarrow"] {
        assert_eq!(script(raw), by(Script::MoveByWord), "{raw}");
    }
    assert_eq!(script("kb:shift+downarrow"), None);
    drop(core);
    // Elsewhere they are not.
    let rig = in_tree();
    let core = rig.reducer.core();
    let resolved = resolve_in(&core, &gesture("kb:downarrow"), commands, &none, OPEN);
    assert_eq!(named(resolved), "Unbound");
}

/// Verbatim+V runs `script_showGui` wherever the focus is, whose job shows
/// the menu; under input help it is described, not run.
#[test]
fn verbatim_v_runs_show_gui_and_shows_the_menu() {
    let mut rig = Rig::new();
    let none = UserMap::default();
    let show = gesture(features::gui::SHOW_GUI);
    let resolved = |gate| resolve_in(&rig.reducer.core(), &show, features::COMMANDS, &none, gate);
    let help = Gate::new(Session::Unlocked, Sleep::Awake, Help::On);
    assert_eq!(named(resolved(help)), "Described");
    let runs = resolved(OPEN);
    let Resolved::Runs(job) = &runs else {
        panic!("{runs:?} runs no job");
    };
    assert_eq!(
        job.command(),
        Some(CommandName::Gui(features::gui::Script::ShowGui))
    );
    // The hook swallows the gesture its table binds, so holds nothing.
    let press = Press::new(
        KeySeq::new(1),
        crate::Goes::NOT_NOW,
        rig.now,
        KeySpeech::Cancels,
        false,
    );
    assert_eq!(rig.step(Input::Pressed(press, runs)), ["show menu"]);
    assert!(rig.idle());
}

/// NVDA's key for Select Synthesizer opens that window, and its keys for one page of the
/// settings are bound to nothing, so they go to the application.
#[test]
fn a_key_opens_select_synthesizer_and_none_a_page_of_the_settings() {
    let mut rig = super::speech_settings::runs(None, &[], &super::speech_settings::AT_START);
    let none = UserMap::default();
    let resolved = |rig: &Rig, keys| {
        let core = rig.reducer.core();
        resolve_in(&core, &gesture(keys), features::COMMANDS, &none, OPEN)
    };
    for keys in [
        "kb:control+g+verbatim",
        "kb:control+v+verbatim",
        "kb:control+u+verbatim",
        "kb:control+k+verbatim",
    ] {
        assert_eq!(named(resolved(&rig, keys)), "Unbound", "{keys}");
        for file in &*LAYOUTS {
            let mut every = features::COMMANDS.iter().flat_map(|feature| feature.iter());
            assert!(!every.any(|command| command.gestures(file).any(|bound| bound == keys)));
        }
    }
    let runs = resolved(&rig, "kb:control+s+verbatim");
    let press = Press::new(
        KeySeq::new(1),
        crate::Goes::NOT_NOW,
        rig.now,
        KeySpeech::Cancels,
        false,
    );
    let did = rig.step(Input::Pressed(press, runs));
    assert_eq!(did, ["dialog show synthesizer"]);
}

#[test]
fn every_commands_gestures_are_written_normalized() {
    let every = features::COMMANDS.iter().flat_map(|feature| feature.iter());
    for command in every {
        for raw in LAYOUTS.iter().flat_map(|file| command.gestures(file)) {
            assert_eq!(gesture(raw).as_str(), raw, "{raw}");
        }
    }
}

/// The settings file with each keyboard layout.
pub(super) static LAYOUTS: std::sync::LazyLock<[SettingsFile; 2]> =
    std::sync::LazyLock::new(|| {
        [KeyboardLayout::Desktop, KeyboardLayout::Laptop].map(|layout| {
            let mut file = SettingsFile::default();
            file.keyboard.layout = layout;
            file
        })
    });

/// Each field of the hook's configuration is a setting's: a change of that setting
/// alone changes that field, and no field is left over.
#[test]
fn each_field_of_the_hooks_configuration_is_a_settings() {
    type Change = fn(&mut SettingsFile);
    let config = |file: &SettingsFile| {
        let rules = crate::machinery::commands::hook_rules(file);
        let config = serde_json::to_value(rules.config).unwrap();
        config.as_object().unwrap().clone()
    };
    let changes: [(&str, Change); 5] = [
        ("keys", |file| {
            let caps_lock = verbatim_model::ModifierKeys::new(true, false, false).unwrap();
            file.verbatim_keys.keys = verbatim_settings::KeysChoice::Chosen(caps_lock);
        }),
        ("share_modifier", |file| {
            file.verbatim_keys.share_modifier = true;
        }),
        ("multi_press_timeout_us", |file| {
            file.keyboard.multi_press_timeout_ms = verbatim_settings::MultiPressMs::new(900);
        }),
        ("interrupt_for_characters", |file| {
            file.keyboard.speech_interrupt_for_characters = false;
        }),
        ("interrupt_for_enter", |file| {
            file.keyboard.speech_interrupt_for_enter = false;
        }),
    ];
    let before = config(&SettingsFile::default());
    let mut fields = std::collections::BTreeSet::new();
    for (field, change) in changes {
        let mut file = SettingsFile::default();
        change(&mut file);
        let after = config(&file);
        let changed = before.keys().filter(|name| before[*name] != after[*name]);
        assert_eq!(changed.collect::<Vec<_>>(), [field]);
        fields.insert(field);
    }
    let all: std::collections::BTreeSet<_> = before.keys().map(String::as_str).collect();
    assert_eq!(fields, all);
}

/// In each keyboard layout every command's gesture has the use its command
/// states, so no gesture has two; the hook's table holds those and no other,
/// and swallows no key of an edit field's; and keys the old product had
/// commands for pass.
#[test]
fn the_hooks_gestures_are_every_commands_each_with_one_use() {
    for file in LAYOUTS.iter() {
        one_use_each(file);
    }
}

fn one_use_each(file: &SettingsFile) {
    let hooked = crate::machinery::commands::hook_rules(file).gestures;
    let mut every = std::collections::BTreeSet::new();
    for command in features::COMMANDS.iter().flat_map(|feature| feature.iter()) {
        for raw in command.gestures(file) {
            assert_eq!(
                hooked.use_of(&gesture(raw)),
                Some(command.at_hook()),
                "{raw}"
            );
            every.insert(gesture(raw));
        }
    }
    let held: Vec<_> = hooked.iter().map(|(gesture, _)| gesture.clone()).collect();
    assert_eq!(held, every.into_iter().collect::<Vec<_>>());
    for (raw, key_use) in [
        ("kb:v+verbatim", Some(KeyUse::Swallowed)),
        ("kb:downarrow", Some(KeyUse::Held)),
        ("kb:control+rightarrow", Some(KeyUse::Held)),
        ("kb:downarrow+shift", Some(KeyUse::Observed)),
        ("kb:numpad7", None),
        ("kb:numpadhome", None),
        ("kb:f12+verbatim", None),
        ("kb:delete", None),
        ("kb:enter", None),
    ] {
        assert_eq!(hooked.use_of(&gesture(raw)), key_use, "{raw}");
    }
}

/// The gestures that mean two of `commands` at one layer, in the keyboard
/// layout of `file`. An edit field's and the global commands' of one gesture
/// are of two layers, of which the focus's comes first.
fn doubled(commands: &[&[Command]], file: &SettingsFile) -> Vec<String> {
    let mut found = std::collections::BTreeMap::new();
    let mut doubled = Vec::new();
    for command in commands.iter().flat_map(|feature| feature.iter()) {
        for raw in command.gestures(file) {
            let (name, layer) = (command.name(), command.layer());
            if let Some(other) = found.insert((format!("{layer:?}"), raw), name) {
                doubled.push(format!("{raw} at {layer:?}: {other:?} and {name:?}"));
            }
        }
    }
    doubled
}

/// No gesture means two commands in one keyboard layout, of which the first in
/// the source would always win.
#[test]
fn no_gesture_means_two_commands_in_one_layout() {
    static RING_TWICE: &[Command] = &[
        probe_by_layout(1, &["kb:a"], &["kb:b"]),
        // Each in the other's layout, which is no clash.
        probe_by_layout(2, &["kb:b"], &["kb:a"]),
        probe_by_layout(3, &["kb:c"], &["kb:b"]),
    ];
    let [desktop, laptop] = &*LAYOUTS;
    for file in [desktop, laptop] {
        assert_eq!(doubled(features::COMMANDS, file), [""; 0]);
    }
    assert_eq!(doubled(&[RING_TWICE], desktop), [""; 0]);
    assert_eq!(
        doubled(&[RING_TWICE], laptop),
        ["kb:b at Global: Probe(1) and Probe(3)"]
    );
}

const fn probe_by_layout(
    number: u8,
    desktop: &'static [&'static str],
    laptop: &'static [&'static str],
) -> Command {
    Command::new(
        CommandName::Probe(number),
        Scope::Global("by layout", |_cx, _press| Box::pin(async { Ok(()) })),
        (&[], KeyUse::Swallowed),
        Flags::DEFAULT,
    )
    .by_layout(desktop, laptop)
}

/// A gesture of one layout alone runs its command in that layout and nothing
/// in the other, by the hook's table as by Core.
#[test]
fn a_gesture_of_one_layout_is_none_in_the_other() {
    let next = CommandName::SynthSettingsRing(features::synth_settings_ring::Script::Next);
    let keys = [
        "kb:control+rightarrow+verbatim",
        "kb:control+rightarrow+shift+verbatim",
    ];
    for (own, file) in LAYOUTS.iter().enumerate() {
        let rig = Rig::starting_from(file.clone());
        let hooked = crate::machinery::commands::hook_rules(file).gestures;
        for (at, raw) in keys.into_iter().enumerate() {
            let resolved = crate::commands::resolve(&rig.reducer.core(), &gesture(raw));
            let (runs, hooks) = match resolved {
                Resolved::Runs(job) => (job.command(), Some(KeyUse::Swallowed)),
                Resolved::Refused(_) => (None, None),
            };
            assert_eq!(runs, (at == own).then_some(next), "{raw}");
            assert_eq!(hooked.use_of(&gesture(raw)), hooks, "{raw}");
        }
    }
}

#[test]
fn the_held_key_an_emulation_ran_is_consumed_and_its_chord_takes_its_place() {
    let mut rig = Rig::new();
    let job = Machinery::Emulate(emulated());
    assert_eq!(
        rig.step(Input::Pressed(
            super::keys::held(1, rig.now),
            Resolved::Runs(job.into()),
        )),
        ["press Chord { modifiers: [Control], vk: 70, scan_code: 33, extended: false }"]
    );
    // A key deferred behind the held one follows the chord.
    assert_eq!(rig.step(super::keys::deferred(2, true)), ["keys down 2"]);
    // Its release timer finds nothing to send.
    rig.pass(crate::machinery::keys::RELEASE_AFTER).nothing();
    assert!(rig.idle());
}
