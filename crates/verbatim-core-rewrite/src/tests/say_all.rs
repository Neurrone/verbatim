//! Say-all's record and what stops it: its node kept past the focus's
//! commits, a key's cut, the focus job's cut, the modifier's carry-over to
//! the next key's stamp, and the profile stack told as it starts and stops.

use std::time::Duration;

use verbatim_input::{
    DecisionConfig, DecisionMachine, GestureMap, HoldPermit, HookedKey, KeyEvent, KeyInput,
    KeySource,
};
use verbatim_model::{KeySeq, UtteranceId};
use verbatim_protocol::peer::step::Caret;
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;

use super::APP;
use super::inputs::{caret_read, says};
use super::inputs::{first, gains, joined};
use super::rig::Did;
use super::rig::Rig;
use crate::commands::{
    self, Command, Flags, Gate, Help, Refused, Resolved, SayAllAtPress, SayAllMode, Scope, Session,
    SkimReading, Sleep, UserMap, resolve_in,
};
use crate::features::{self, CommandName, probe};
use crate::machinery::pump::PUMP_MAX_DELAY;
use crate::machinery::settings::{Profile, ProfileName, Trigger};
use crate::{Cx, HeldRange, Input, KeptNode, KeySpeech, Press, Pressed, TextPos, hooked};

/// How long the ticket say-all keeps waits for its job.
const MINUTE: Duration = Duration::from_secs(60);

/// Say-all by the caret starts over the focus, reading from its caret, and
/// keeps the ticket of one utterance not yet spoken: a timer's a minute
/// away, which says "unspoken" unless its ticket is dropped. What its
/// caret's read did.
#[track_caller]
pub(super) fn reading(rig: &mut Rig) -> Did {
    let asked = rig.probe(|mut cx: Cx| async move {
        let focus = cx.read(|core| core.focus().node()).expect("a focus");
        let mut question = focus.plan();
        let caret = question
            .about_text(|subject| Caret {
                subject,
                char_offset: false,
            })
            .expect("the focus has a text");
        let mut got = cx.ask_focus(question).await?;
        let at = got.get(caret)?.caret;
        let reader = HeldRange::collapsed(TextPos::new(at, 0));
        let node = focus.keep();
        cx.change(move |core| core.features.say_all.start(SayAllMode::Caret, node, reader));
        cx.queue_after(MINUTE, || says("unspoken"))
            .keep(|core, ticket| core.features.say_all.keep(UtteranceId(1), ticket));
        Ok(())
    });
    assert_eq!(asked, ["ask 40 Caret"]);
    rig.answer(APP, caret_read())
}

/// A focus on control 1 with ancestors 2 and 3, found, read by say-all.
fn read_in_focus() -> Rig {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    reading(&mut rig).nothing();
    rig
}

/// Whether say-all reads, and how many of its utterances it awaits.
fn state(rig: &mut Rig) -> (SayAllAtPress, usize) {
    rig.read(|core| {
        let say_all = &core.features.say_all;
        (say_all.reads(), say_all.awaited())
    })
}

const RUNNING: (SayAllAtPress, usize) = (SayAllAtPress::Running(SayAllMode::Caret), 1);
const IDLE: (SayAllAtPress, usize) = (SayAllAtPress::NotRunning, 0);

/// Key `key` is pressed, doing `speech` to speech, a `modifier` or not, and
/// comes to `resolved`.
#[track_caller]
fn press(
    rig: &mut Rig,
    key: u64,
    (speech, modifier): (KeySpeech, bool),
    resolved: Resolved,
) -> Did {
    let press = Press::new(
        KeySeq::new(key),
        crate::Goes::NOT_NOW,
        rig.now,
        speech,
        modifier,
    );
    rig.step(Input::Pressed(press, resolved))
}

/// A key that is no modifier and cuts speech, and one that is.
const CUTS: (KeySpeech, bool) = (KeySpeech::Cancels, false);
const MODIFIER_CUTS: (KeySpeech, bool) = (KeySpeech::Cancels, true);

/// A command's job that says nothing.
fn command() -> Resolved {
    let job = probe::Job::command("command", Pressed::fixture(), |_cx, _press| async {
        Ok(())
    });
    Resolved::Runs(job.into())
}

#[test]
fn a_commit_leaves_say_all_reading_its_kept_node() {
    let mut rig = read_in_focus();
    // Another control, inside the same window: no cut.
    let did = gains(&mut rig, 4, (&[], ReaderCrossingWalkEnd::Before(1)), 4);
    assert_eq!(did, joined(&[1], "c4"));
    assert_eq!(state(&mut rig), RUNNING);
    // Its node is asked about, the old focus's, not the new one's.
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let node = cx.read(|core| core.features.say_all.node().map(KeptNode::plan));
            let mut plan = node.expect("say-all reads");
            plan.about(verbatim_protocol::peer::step::Read::<crate::probe::Nothing>::of);
            let (about, plan) = plan.asked();
            let asked = cx.ask(about, plan).await;
            cx.say(format!("{:?}", asked.map(|_| ())));
            Ok(())
        }),
        ["ask 40 Read"]
    );
    assert_eq!(rig.named, super::inputs::ids(&[101]));
}

#[test]
fn a_question_about_its_node_once_the_reader_ended_is_answered_not_there_unsent() {
    let mut rig = read_in_focus();
    assert_eq!(
        rig.step(Input::PipeEnded(rig.generation(APP))),
        ["close gone"]
    );
    // Core's shell runs the reader again, as after any end.
    assert_eq!(rig.pass(Duration::ZERO), ["open 40", "launch Outpost"]);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let node = cx.read(|core| core.features.say_all.node().map(KeptNode::plan));
            let mut plan = node.expect("say-all reads");
            plan.about(verbatim_protocol::peer::step::Read::<crate::probe::Nothing>::of);
            let (about, plan) = plan.asked();
            let asked = cx.ask(about, plan).await;
            cx.say(format!("{:?}", asked.map(|_| ())));
            Ok(())
        }),
        ["say Err(NotThere)"]
    );
    assert_eq!(
        rig.decided(),
        [
            "ended 40 6",
            "watch 10 ended Unanswered(ReaderEnded)",
            "exited 6 Deliberate(PipeClosed)"
        ]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// Whether say-all keeps the ticket of another utterance, as it does only
/// while it runs: a timer's a second away, which says "another", at the pump
/// its job asks for, unless its ticket is dropped.
fn takes_another(rig: &mut Rig) -> bool {
    rig.probe(|mut cx: Cx| async move {
        cx.queue_after(SECOND, || says("another"))
            .keep(|core, ticket| core.features.say_all.keep(UtteranceId(2), ticket));
        Ok(())
    })
    .nothing();
    let said = rig.pass(SECOND + PUMP_MAX_DELAY);
    if said == ["say another"] {
        true
    } else {
        said.nothing();
        false
    }
}

const SECOND: Duration = Duration::from_secs(1);

#[test]
fn at_its_last_unit_say_all_finishes_while_its_utterances_are_unspoken() {
    let mut rig = read_in_focus();
    rig.change(|core| core.features.say_all.finish()).nothing();
    // Still reading, as NVDA's `isRunning`, awaiting its first utterance,
    // and keeping no more.
    assert_eq!(state(&mut rig), RUNNING);
    assert!(!takes_another(&mut rig));
    assert_eq!(rig.pass(MINUTE), ["say unspoken"]);
    // With none unspoken, it is done.
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let focus = cx.read(|core| core.focus().node()).expect("a focus");
            let mut question = focus.plan();
            let caret = question
                .about_text(|subject| Caret {
                    subject,
                    char_offset: false,
                })
                .expect("the focus has a text");
            let mut got = cx.ask_focus(question).await?;
            let reader = HeldRange::collapsed(TextPos::new(got.get(caret)?.caret, 0));
            let node = focus.keep();
            cx.change(move |core| {
                core.features.say_all.start(SayAllMode::Caret, node, reader);
                core.features.say_all.finish();
            });
            Ok(())
        }),
        ["ask 40 Caret"]
    );
    rig.answer(APP, caret_read()).nothing();
    assert_eq!(state(&mut rig), IDLE);
}

#[test]
fn a_key_that_cuts_stops_say_all_running_or_finishing_and_drops_its_tickets() {
    for finishing in [false, true] {
        let passing = || Resolved::Refused(Refused::Unbound);
        for resolved in [command as fn() -> Resolved, passing] {
            let mut rig = read_in_focus();
            if finishing {
                rig.change(|core| core.features.say_all.finish()).nothing();
                assert!(!takes_another(&mut rig), "it finishes");
            }
            assert_eq!(state(&mut rig), RUNNING);
            press(&mut rig, 1, CUTS, resolved()).nothing();
            assert_eq!(state(&mut rig), IDLE, "finishing {finishing}");
            // Its utterance's ticket went with it.
            rig.pass(MINUTE + PUMP_MAX_DELAY).nothing();
            assert!(rig.idle());
        }
    }
    // While it does not read, the cut changes nothing.
    let mut rig = Rig::listening_with(&[APP]);
    press(&mut rig, 1, CUTS, command()).nothing();
    assert_eq!(state(&mut rig), IDLE);
}

#[test]
fn shift_and_a_key_that_leaves_speech_alone_leave_say_all_reading() {
    let mut rig = read_in_focus();
    // Shift pauses, as the shell has done, and a volume key passes.
    press(
        &mut rig,
        1,
        (KeySpeech::TogglesPause, true),
        Resolved::Refused(Refused::Passes),
    )
    .nothing();
    press(
        &mut rig,
        2,
        (KeySpeech::Untouched, false),
        Resolved::Refused(Refused::Unbound),
    )
    .nothing();
    assert_eq!(state(&mut rig), RUNNING);
    // The job a time queues waits for the pump it asks for.
    assert_eq!(rig.pass(MINUTE + PUMP_MAX_DELAY), ["say unspoken"]);
    // Running, it keeps another utterance's ticket.
    assert!(takes_another(&mut rig));
}

#[test]
fn the_focus_jobs_cut_stops_say_all() {
    let mut rig = read_in_focus();
    // A focus that meets nothing of the ancestry cuts speech.
    assert_eq!(
        gains(&mut rig, 7, (&[], ReaderCrossingWalkEnd::Exhausted), 7),
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "drop stale 1",
            "work FocusWindow(Foreground)",
            "cancel 40 Withdrawn",
            "stop all speech",
            "say c7"
        ]
    );
    assert_eq!(state(&mut rig), IDLE);
}

/// A command for Down, with and without the Verbatim modifier, that resumes
/// say-all by the caret, whose job says whether say-all goes on after it,
/// as skim reading lets it: whether the press was stamped in say-all.
static RESUMES: &[Command] = &[Command::new(
    CommandName::Probe(7),
    Scope::Global(stamped),
    &["kb:downarrow", "kb:downarrow+verbatim"],
    Flags::DEFAULT.resumes_say_all(SayAllMode::Caret),
)];

static COMMANDS: &[&[Command]] = &[RESUMES];

fn stamped(press: Pressed) -> features::Job {
    let job = probe::Job::command("stamped", press, |mut cx: Cx, press| async move {
        let resumes = press.will_say_all_resume(SkimReading::On);
        cx.say(format!("in say-all {resumes}"));
        Ok(())
    });
    job.into()
}

/// What a press of `raw` resolves to now, among [`COMMANDS`].
fn resolves(rig: &Rig, raw: &str) -> Resolved {
    let gesture = verbatim_model::GestureId::parse(raw).expect("a gesture");
    let open = Gate::new(Session::Unlocked, Sleep::Awake, Help::Off);
    let core = rig.reducer.core();
    resolve_in(&core, &gesture, COMMANDS, &UserMap::default(), open)
}

#[test]
fn a_key_pressed_with_a_modifier_pressed_in_say_all_is_stamped_in_it() {
    let mut rig = read_in_focus();
    // Control's own cut stops say-all.
    let control = resolves(&rig, "kb:control");
    press(&mut rig, 1, MODIFIER_CUTS, control).nothing();
    assert_eq!(state(&mut rig), IDLE);
    // A second modifier, pressed once it has stopped, keeps the first's.
    let alt = resolves(&rig, "kb:alt");
    press(&mut rig, 2, MODIFIER_CUTS, alt).nothing();
    let down = resolves(&rig, "kb:downarrow");
    assert_eq!(press(&mut rig, 3, CUTS, down), ["say in say-all true"]);
    // The key took what was carried: the next is stamped by the record.
    let down = resolves(&rig, "kb:downarrow");
    assert_eq!(press(&mut rig, 4, CUTS, down), ["say in say-all false"]);
}

/// What a press of Insert comes to in share mode, as the hook decides it.
fn shared_modifier(rig: &Rig) -> Resolved {
    let mut config = DecisionConfig::default();
    config.keys.share_modifier = true;
    let event = KeyEvent {
        vk: 0x2D,
        scan_code: 0,
        extended: true,
        injected: false,
        pressed: true,
    };
    let decision = DecisionMachine::new(config, GestureMap::default()).on_test_key(KeyInput {
        event,
        now: rig.now.0,
        num_lock: false,
        source: KeySource::User,
        permit: HoldPermit::None,
        may_mask: false,
        core: verbatim_model::CoreResponsiveness::Responsive,
    });
    let told = HookedKey::for_core(KeySeq::new(2), rig.now.0, event, KeySource::User, decision);
    let mut inputs = hooked(
        &rig.reducer.core(),
        &told.expect("the key passes"),
        commands::resolve,
    );
    match (inputs.pop(), inputs.pop()) {
        (Some(Input::Pressed(_, resolved)), None) => resolved,
        other => panic!("one press: {other:?}"),
    }
}

#[test]
fn in_share_mode_the_verbatim_modifier_is_a_modifier_that_keeps_the_carry() {
    let mut rig = read_in_focus();
    let control = resolves(&rig, "kb:control");
    press(&mut rig, 1, MODIFIER_CUTS, control).nothing();
    // Insert passes in share mode, named no gesture, and is a modifier.
    let insert = shared_modifier(&rig);
    assert!(
        matches!(insert, Resolved::Refused(Refused::Passes)),
        "{insert:?}"
    );
    press(&mut rig, 2, MODIFIER_CUTS, insert).nothing();
    let down = resolves(&rig, "kb:downarrow+verbatim");
    assert_eq!(press(&mut rig, 3, CUTS, down), ["say in say-all true"]);
}

#[test]
fn a_key_is_stamped_by_say_alls_record() {
    let mut rig = read_in_focus();
    let down = resolves(&rig, "kb:downarrow");
    // A key that leaves speech alone, so that say-all reads at its turn.
    assert_eq!(
        press(&mut rig, 1, (KeySpeech::Untouched, false), down),
        ["say in say-all true"]
    );
    rig.change(|core| core.features.say_all.stop()).nothing();
    let down = resolves(&rig, "kb:downarrow");
    assert_eq!(
        press(&mut rig, 2, (KeySpeech::Untouched, false), down),
        ["say in say-all false"]
    );
}

#[test]
fn tapping_the_verbatim_modifier_alone_stops_say_all_and_fences_off_nothing_after_it() {
    let mut rig = read_in_focus();
    // Swallowed with no gesture, it runs nothing.
    press(
        &mut rig,
        5,
        MODIFIER_CUTS,
        Resolved::Refused(Refused::Passes),
    )
    .nothing();
    assert_eq!(state(&mut rig), IDLE);
    assert_eq!(rig.step(Input::Probe(says("next"))), ["say next"]);
    // Spoken behind the modifier's cut, not before it.
    assert_eq!(rig.latest_key, KeySeq::new(5));
}

/// Say-all's profile, "reading", which nothing else enters.
fn with_reading_profile(rig: &mut Rig) {
    rig.change(|core| {
        let name = ProfileName::new("reading".to_owned());
        core.add_profile(name, Profile::default(), vec![Trigger::SayAll]);
    })
    .nothing();
}

#[test]
fn say_alls_start_and_a_keys_stop_tell_the_stack_before_any_later_speech() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    with_reading_profile(&mut rig);
    assert_eq!(reading(&mut rig), ["profiles reading"]);
    assert_eq!(press(&mut rig, 1, CUTS, command()), ["profiles "]);
    assert_eq!(rig.step(Input::Probe(says("after"))), ["say after"]);
}

#[test]
fn in_one_call_that_starts_say_all_and_speaks_the_stack_is_told_first() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    with_reading_profile(&mut rig);
    assert_eq!(reading(&mut rig), ["profiles reading"]);
    assert_eq!(
        rig.change(|core| core.features.say_all.stop()),
        ["profiles "]
    );
    // Started again, with speech, in one call.
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let focus = cx.read(|core| core.focus().node()).expect("a focus");
            let mut question = focus.plan();
            let caret = question
                .about_text(|subject| Caret {
                    subject,
                    char_offset: false,
                })
                .expect("the focus has a text");
            let mut got = cx.ask_focus(question).await?;
            let reader = HeldRange::collapsed(TextPos::new(got.get(caret)?.caret, 0));
            let node = focus.keep();
            cx.change_and_say(
                move |core| core.features.say_all.start(SayAllMode::Caret, node, reader),
                "first",
            );
            Ok(())
        }),
        ["ask 40 Caret"]
    );
    assert_eq!(
        rig.answer(APP, caret_read()),
        ["profiles reading", "say first"]
    );
}

#[test]
fn a_focus_job_that_commits_and_cuts_ends_with_the_stack_told_without_say_all() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    with_reading_profile(&mut rig);
    assert_eq!(reading(&mut rig), ["profiles reading"]);
    let did = gains(&mut rig, 7, (&[], ReaderCrossingWalkEnd::Exhausted), 7);
    let told = [
        "ask Listener Read Ancestors",
        "ask 40 Read",
        "ask 40 Follow",
        "drop stale 1",
        "work FocusWindow(Foreground)",
        "cancel 40 Withdrawn",
        "stop all speech",
        "profiles ",
        "say c7",
    ];
    assert_eq!(did, told);
}
