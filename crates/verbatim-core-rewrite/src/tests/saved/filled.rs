//! Core saved at quiet turns that hold what its hand-written saved forms
//! write: each restored saves the same, and goes on as the Core it was
//! saved from.

use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use verbatim_model::objects::MsaaIds;
use verbatim_model::{KeySeq, SpeechMark, UtteranceId};
use verbatim_protocol::cause::SeenKey;
use verbatim_protocol::peer::end::{ChildEnd, ReaderEnd};
use verbatim_protocol::peer::step::Caret;
use verbatim_protocol::peer::{EventKind, Executable, Time, fixtures};
use verbatim_settings::SpeechConfig;

use super::{alike, ends_alike, restore_into, restoring};
use crate::commands::{Refused, Resolved, SayAllAtPress, SayAllMode};
use crate::features::gui;
use crate::machinery::commands::{self, Unbound};
use crate::machinery::pump::PUMP_MAX_DELAY;
use crate::machinery::settings::{Profile, ProfileName, Trigger};
use crate::tests::control::await_idle;
use crate::tests::drain::win;
use crate::tests::effects::Reply as Said;
use crate::tests::inputs::{caret_read, first, mark_reached, registered};
use crate::tests::peers::{opening, starts};
use crate::tests::pool::pooled;
use crate::tests::rig::Rig;
use crate::tests::settings::{layers, stack};
use crate::tests::settings_dialog;
use crate::tests::speech_settings;
use crate::tests::speech_tries;
use crate::tests::switching;
use crate::tests::{APP, rig};
use crate::{
    Answered, Cx, HeldRange, Idleness, Input, KeySpeech, Peer, Press, Pressed, Restoring, Speech,
    TextPos, probe,
};

/// The rig `make` makes, twice: the first kept, the second given the
/// reducer restored from the first's saved form, which holds `holds`.
#[track_caller]
fn twins(make: impl Fn() -> Rig, holds: &[&str]) -> (Rig, Rig) {
    let kept = make();
    let mut restored = make();
    restore_into(&kept, &mut restored, holds, restoring());
    (kept, restored)
}

/// The ids of client object `child` of window 9.
fn client(child: i32) -> MsaaIds {
    crate::tests::drain::ids(9, -4, child)
}

/// The job of a press that opens the menu, which a timer, the direct table
/// or a mark holds, and Core saves.
fn shows_menu() -> commands::Job {
    let press = Pressed::stamped(&gui::COMMANDS[0], SayAllAtPress::NotRunning);
    commands::Job::Runs(Unbound::of(press).expect("bound to no control"))
}

#[test]
fn msaa_events_waiting_for_the_pump_in_each_cache() {
    let make = || {
        let mut rig = Rig::listening_with(&[APP]);
        rig.heard(win(EventKind::Foreground, client(0))).nothing();
        rig.heard(win(EventKind::MenuStart, client(1))).nothing();
        rig.heard(win(EventKind::NameChange, client(2))).nothing();
        rig
    };
    let holds = [r#""pump":{"Asked":{"by":{"At""#, r#""menu":{"#];
    let (mut kept, mut restored) = twins(make, &holds);
    let pumped = alike(kept.pass(PUMP_MAX_DELAY), restored.pass(PUMP_MAX_DELAY));
    assert!(
        pumped.first().is_some_and(|line| line.starts_with("work")),
        "{pumped:?}"
    );
    ends_alike(&mut kept, &mut restored);
}

#[test]
fn an_idle_waiter_with_a_round_out_and_one_waiting_for_its_key() {
    let make = || {
        let mut rig = Rig::listening_with(&[APP]);
        let (input, first) = await_idle(None, Duration::from_mins(1));
        let round = ["ask Listener Barrier", "ask 40 Barrier"];
        assert_eq!(rig.step(input), round);
        let (input, second) = await_idle(Some(3), Duration::from_mins(1));
        rig.step(input).nothing();
        (rig, [first, second])
    };
    let (mut kept, answers) = make();
    let (mut restored, _unread) = make();
    let (answer, restored_answers) = channel();
    let answer = Mutex::new(answer);
    let supplied = Restoring::new(
        Arc::new(rig::stray),
        Arc::new(move |number, answered| {
            let _ = answer.lock().expect("one test").send((number, answered));
        }),
    );
    let holds = [
        r#""waiters":[["#,
        r#""Asking""#,
        r#""Barrier""#,
        r#""Idle""#,
    ];
    restore_into(&kept, &mut restored, &holds, supplied);
    for _ in 0..2 {
        for rig in [&mut kept, &mut restored] {
            rig.answer(Peer::Listener, Said::Idle).nothing();
        }
        alike(
            kept.answer(APP, Said::Idle),
            restored.answer(APP, Said::Idle),
        )
        .clear();
    }
    let given: Vec<_> = answers.iter().map(|each| each.try_recv().ok()).collect();
    assert_eq!(given, [Some(Answered::Given(Idleness::Idle)), None]);
    let mut restored_given: Vec<_> = restored_answers.try_iter().collect();
    restored_given.sort_by_key(|(number, _)| *number);
    let restored_given: Vec<_> = restored_given
        .into_iter()
        .map(|(_, answered)| answered)
        .collect();
    assert_eq!(restored_given, [Answered::Given(Idleness::Idle)]);
    ends_alike(&mut kept, &mut restored);
}

#[test]
fn a_timed_job_and_a_direct_job_holding_presses() {
    const SOON: Duration = Duration::from_millis(10);
    let make = || {
        let mut rig = Rig::new();
        rig.does(|cx| {
            cx.run_ahead_after(SOON, shows_menu);
            cx.queue_after(SOON * 2, shows_menu)
                .keep(|core, due| core.features.probe.keep_due(Some(due)));
        })
        .nothing();
        rig
    };
    let holds = [r#""direct":[{"Timed""#, r#""Runs""#, r#""Gui":"ShowGui""#];
    let (mut kept, mut restored) = twins(make, &holds);
    let direct = alike(kept.pass(SOON), restored.pass(SOON));
    assert_eq!(direct, ["show menu"]);
    // The press count, written as a pressed command's entry starts.
    let pressed = |rig: &mut Rig| {
        let press = Press::new(
            KeySeq::new(1),
            crate::Goes::NOT_NOW,
            rig.now,
            KeySpeech::Untouched,
            false,
        );
        rig.step(Input::Pressed(press, Resolved::Runs(shows_menu().into())))
    };
    alike(pressed(&mut kept), pressed(&mut restored)).clear();
    restore_into(&kept, &mut restored, &[r#""tally":{"Last""#], restoring());
    let timed = |rig: &mut Rig| {
        let fired = rig.pass(SOON);
        fired.and(rig.pass(PUMP_MAX_DELAY))
    };
    assert_eq!(alike(timed(&mut kept), timed(&mut restored)), ["show menu"]);
    ends_alike(&mut kept, &mut restored);
}

/// The newest press is saved with its time, so that what the restored Core
/// says is timed from it.
#[test]
fn the_newest_press_with_its_time() {
    let make = || {
        let mut rig = Rig::with(&[APP]);
        let press = Press::new(
            KeySeq::new(3),
            crate::Goes::NOT_NOW,
            Time(7),
            KeySpeech::Untouched,
            false,
        );
        let unbound = Resolved::Refused(Refused::Unbound);
        rig.step(Input::Pressed(press, unbound)).nothing();
        rig
    };
    let (mut kept, mut restored) = twins(make, &[r#""newest_press":[3,7]"#]);
    let says = |rig: &mut Rig| {
        rig.does(|cx| {
            cx.say("said");
        })
    };
    alike(says(&mut kept), says(&mut restored)).clear();
    for rig in [&kept, &restored] {
        assert_eq!(rig.last_key, SeenKey::Pressed(Time(7)));
    }
    ends_alike(&mut kept, &mut restored);
}

/// Say-all reads from the focus's caret, in a profile it enters, and keeps
/// the ticket of a timer's job a minute away, as of an utterance unspoken.
fn reading(rig: &mut Rig) {
    rig.change(|core| {
        let name = ProfileName::new("reading".to_owned());
        let app = Trigger::App(Executable::new("notepad").expect("a name"));
        core.add_profile(name, Profile::default(), vec![Trigger::SayAll, app]);
    })
    .nothing();
    let asked = rig.probe(|mut cx: Cx| async move {
        let focus = cx.read(|core| core.focus().node()).expect("a focus");
        let mut question = focus.plan();
        let caret = question
            .about_text(|subject| Caret {
                subject,
                char_offset: false,
            })
            .expect("the focus has a text");
        let mut got = cx.ask_node(question).await?;
        let at = got.get(caret)?.caret;
        let reader = HeldRange::collapsed(TextPos::new(at, 0));
        let node = focus.keep();
        cx.change(move |core| core.features.say_all.start(SayAllMode::Caret, node, reader));
        cx.queue_after(Duration::from_mins(1), shows_menu)
            .keep(|core, ticket| core.features.say_all.keep(UtteranceId(1), ticket));
        Ok(())
    });
    assert_eq!(asked, ["ask 40 Caret"]);
    rig.answer(APP, caret_read()).nothing();
    assert_eq!(layers(rig), stack(&["reading"]));
}

#[test]
fn say_all_running_with_its_ticket_and_its_range_in_a_profile() {
    let make = || {
        let mut rig = Rig::listening_with(&[APP]);
        first(&mut rig);
        reading(&mut rig);
        rig
    };
    let holds = [r#""Running""#, r#""reading""#, r#""apps":{"notepad""#];
    let (mut kept, mut restored) = twins(make, &holds);
    let pressed = |rig: &mut Rig| {
        let press = Press::new(
            KeySeq::new(1),
            crate::Goes::NOT_NOW,
            rig.now,
            KeySpeech::Cancels,
            false,
        );
        let job = probe::Job::command("command", crate::Pressed::fixture(), |_cx, _press| async {
            Ok(())
        });
        rig.step(Input::Pressed(press, Resolved::Runs(job.into())))
    };
    let stopped = alike(pressed(&mut kept), pressed(&mut restored));
    assert_eq!(stopped, [""; 0]);
    for rig in [&mut kept, &mut restored] {
        assert_eq!(layers(rig), stack(&[]));
    }
    let minute = Duration::from_mins(1);
    alike(kept.pass(minute), restored.pass(minute)).clear();
    ends_alike(&mut kept, &mut restored);
}

#[test]
fn an_utterance_sent_with_a_mark() {
    let make = || {
        let mut rig = Rig::listening_with(&[APP]);
        let said = rig.does(|cx| {
            cx.say_marked(Speech::at_mark(shows_menu()).then("text"))
                .keep(|core, speech| core.features.probe.keep_speech(5, speech));
        });
        assert_eq!(said, ["say text"]);
        rig
    };
    let (mut kept, mut restored) = twins(make, &[r#""Plain""#]);
    let reached = |rig: &mut Rig| rig.step(mark_reached(1, SpeechMark(1), rig.now));
    alike(reached(&mut kept), reached(&mut restored)).clear();
    let shown = alike(kept.pass(PUMP_MAX_DELAY), restored.pass(PUMP_MAX_DELAY));
    assert_eq!(shown, ["show menu"]);
    ends_alike(&mut kept, &mut restored);
}

#[test]
fn a_child_closing_then_starting_and_the_pool() {
    let ends = |rig: &Rig| pooled(rig)[0];
    let closing = || {
        let mut rig = Rig::pooled();
        rig.hold_pool = true;
        let ends = ends(&rig);
        rig.lingering.insert(ends);
        assert_eq!(rig.step(Input::PipeEnded(ends)), ["close unassigned"]);
        rig
    };
    let (mut kept, mut restored) = twins(closing, &[r#""Ending""#]);
    let exited = |rig: &mut Rig| {
        let ended = *rig.lingering.iter().next().expect("one ends");
        let closed = ChildEnd::Deliberate(ReaderEnd::PipeClosed);
        rig.step(Input::Exited(ended, closed))
    };
    let launched = alike(exited(&mut kept), exited(&mut restored));
    assert_eq!(launched, ["launch Outpost"]);
    restore_into(&kept, &mut restored, &[r#""Starting""#], restoring());
    let minute = Duration::from_mins(1);
    alike(kept.pass(minute), restored.pass(minute)).clear();
    ends_alike(&mut kept, &mut restored);
}

#[test]
fn a_ping_out_to_an_outpost_of_the_pool() {
    let make = || {
        let mut rig = Rig::pooled();
        let oldest = pooled(&rig)[0];
        rig.silent.insert(oldest);
        let pinged = rig.pass(crate::machinery::reducer::SILENT_FOR);
        assert_eq!(pinged, ["ask unassigned Ping"]);
        rig
    };
    let (mut kept, mut restored) = twins(make, &[r#""Ping""#, r#""pool":{"5""#]);
    for rig in [&mut kept, &mut restored] {
        let oldest = pooled(rig)[0];
        let ping = rig.asked.last().copied().expect("a ping");
        let answer =
            crate::tests::effects::reply(oldest, rig, ping.1, crate::tests::inputs::vitals(0));
        rig.sending(oldest, answer);
    }
    alike(kept.done(), restored.done()).clear();
    ends_alike(&mut kept, &mut restored);
}

#[test]
fn a_listener_launched_and_not_yet_heard() {
    let make = || {
        let mut rig = Rig::new();
        let listener = rig.generation(Peer::Listener);
        rig.silent.insert(listener);
        rig.ready(Peer::Listener).lines.clear();
        rig
    };
    let (mut kept, mut restored) = twins(make, &[r#""Launched""#]);
    let minute = Duration::from_mins(1);
    alike(kept.pass(minute), restored.pass(minute)).clear();
    ends_alike(&mut kept, &mut restored);
}

#[test]
fn a_listeners_registration_out() {
    let make = || {
        let mut rig = Rig::new();
        assert_eq!(starts(&mut rig), opening());
        rig
    };
    let (mut kept, mut restored) = twins(make, &[r#""Registration""#]);
    let answered = alike(
        kept.answer(Peer::Listener, registered()),
        restored.answer(Peer::Listener, registered()),
    );
    assert_eq!(answered, [""; 0]);
    let minute = Duration::from_mins(1);
    alike(kept.pass(minute), restored.pass(minute)).clear();
    ends_alike(&mut kept, &mut restored);
}

#[test]
fn the_messages_owed_and_core_ready() {
    let owed = || {
        let mut rig = Rig::starting(crate::ReducerStart {
            announcement: Some(verbatim_model::Message::RecordingVideoEnabled),
            ..crate::ReducerStart::of_test()
        });
        rig.synthesizer = crate::tests::rig::Synthesizer::Awaited;
        let mut rig = rig.pool_up("apply speech espeak, onecore");
        rig.listening();
        rig.step(crate::tests::effects::runs(fixtures::request(1), "onecore"))
            .nothing();
        rig
    };
    let both = [
        r#""owed":[{"Message":"RecordingVideoEnabled"}"#,
        r#""SynthesizerNotStarted""#,
    ];
    let (mut kept, mut restored) = twins(owed, &both);
    let hooked = alike(kept.step(Input::Hooked), restored.step(Input::Hooked));
    assert_eq!(hooked, ["work FocusWindow(Focus)"]);
    ends_alike(&mut kept, &mut restored);
    // The answer to come is kept too: Core is ready once it comes.
    let unanswered = || {
        let mut rig = Rig::starting_pooled(SpeechConfig::default());
        rig.synthesizer = crate::tests::rig::Synthesizer::Awaited;
        let mut rig = rig.pool_up("apply speech espeak, onecore");
        rig.listening();
        assert_eq!(rig.step(Input::Hooked), ["work FocusWindow(Focus)"]);
        crate::tests::startup::finds_none(&mut rig);
        let commit = |core: &mut crate::Core| core.commit_focus_fixture(None, fixtures::window(1));
        rig.change(commit).nothing();
        rig
    };
    let (mut kept, mut restored) = twins(
        unanswered,
        &[r#""speech_settings":{"Starting":{"request":1,"notice":null,"open":null}}"#],
    );
    let answer = || crate::tests::effects::runs(fixtures::request(1), "espeak");
    let did = alike(kept.step(answer()), restored.step(answer()));
    assert_eq!(did, ["ready"]);
    ends_alike(&mut kept, &mut restored);
    // So are the steps asked, and the dialog's try: the answer to come saves the
    // step that runs, here the one replaced, and answers the try.
    let asked = || {
        let mut rig = speech_settings::runs(None, &[], &speech_settings::AT_START);
        assert_eq!(speech_settings::asks(&mut rig, "rate", "55"), 9);
        assert_eq!(speech_settings::asks(&mut rig, "rate", "60"), 10);
        let did = speech_tries::tries(&mut rig, 1, &[("pitch", "40")]);
        let asked = "apply speech espeak pitch Number(40) rate Number(60), onecore";
        assert_eq!(did, [asked]);
        rig
    };
    let holds = [concat!(
        r#""over":{"Asked":{"request":11,"owed":1,"claims":{"pitch":{"Tried":{"change":1,"value":{"Number":40}}},"#,
        r#""rate":{"Stepped":{"replaced":[{"Number":55}],"newest":{"Number":60}}}}}}"#
    )];
    let (mut kept, mut restored) = twins(asked, &holds);
    let values = speech_settings::but(&[("rate", "55"), ("pitch", "40")]);
    let did = alike(
        speech_settings::answer(&mut kept, 11, &values),
        speech_settings::answer(&mut restored, 11, &values),
    );
    assert_eq!(did, [""; 0]);
    let did = alike(kept.pass(PUMP_MAX_DELAY), restored.pass(PUMP_MAX_DELAY));
    assert_eq!(did, ["save", "dialog answer 1"]);
    assert_eq!(kept.saved, restored.saved);
    let not = "not taken espeak rate Number(60), runs Some(Number(55))";
    assert_eq!(kept.decided(), [not]);
    assert_eq!(restored.decided(), [not]);
    ends_alike(&mut kept, &mut restored);
    // So is a switch, with the page that waits for it.
    let (mut kept, mut restored) = twins(
        || {
            let mut rig = speech_settings::runs(None, &[], &speech_settings::AT_START);
            assert_eq!(
                switching::chooses(&mut rig, 1, "onecore"),
                ["apply speech onecore, espeak"]
            );
            settings_dialog::opens(&mut rig, "audio").nothing();
            rig
        },
        &[concat!(
            r#""speech_settings":{"Switching":{"request":9,"to":"onecore","number":1,"#,
            r#""open":{"owner":"Verbatim","name":"audio"}}}"#
        )],
    );
    let values = &speech_settings::AT_START;
    let did = alike(
        switching::now_runs(&mut kept, "onecore", values),
        switching::now_runs(&mut restored, "onecore", values),
    );
    assert_eq!(did, ["save for 1", "dialog show audio"]);
    ends_alike(&mut kept, &mut restored);
    // So is an audio device the audio thread has still to answer.
    let holds = [r#""device_asked":{"request":9,"number":1,"device":"speakers"}"#];
    let (mut kept, mut restored) = twins(settings_dialog::a_device_is_out, &holds);
    let did = alike(
        settings_dialog::device_answered(&mut kept, 9, true),
        settings_dialog::device_answered(&mut restored, 9, true),
    );
    assert_eq!(did, ["save for 1"]);
    ends_alike(&mut kept, &mut restored);
    let ready = || {
        let mut rig = Rig::pooled();
        rig.listening();
        assert_eq!(rig.step(Input::Hooked), ["work FocusWindow(Focus)"]);
        crate::tests::startup::finds_none(&mut rig);
        let commit = |core: &mut crate::Core| core.commit_focus_fixture(None, fixtures::window(1));
        assert_eq!(rig.change(commit), ["ready"]);
        rig
    };
    let (mut kept, mut restored) = twins(ready, &[r#""readiness":"Said""#]);
    let commit = |core: &mut crate::Core| core.commit_focus_fixture(None, fixtures::window(1));
    alike(kept.change(commit), restored.change(commit)).clear();
    ends_alike(&mut kept, &mut restored);
}
