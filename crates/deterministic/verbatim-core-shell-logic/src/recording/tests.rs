//! What each request and answer about a recording comes to in each state, over
//! an outside that notes what it is asked.

use verbatim_core::{ChildKind, Effect, Input, LaunchTicket, Posted, Span, Speech, ToChild};
use verbatim_model::{Message, Pid, UtteranceId};
use verbatim_protocol::peer::recording::{
    FromGuardian, Named, ShortLog, Started, Stopped, ToReader, VideoOf,
};
use verbatim_protocol::peer::{Time, ToAssignedOutpost, ToListener, ToUnassignedOutpost};
use verbatim_protocol::speech::{FromSpeech, SpeechAnswer, SpeechProgress};
use verbatim_recording::recorder::testing::by;
use verbatim_windows_calls::utf16::Utf16;

use super::{
    Answered, Began, LastWords, NOT_RECORDING, QUIT_WAITS, RECORDING_ALREADY, RECORDING_STARTS,
    RECORDING_STOPS, Recording, STILL_SAVING, Stage, Then, ToRecording,
};
use crate::ExitRead;
use crate::inbox::{Control, Item, LaunchedChild, Stop, Waking};
use crate::items::tests::{Noted, Noting, generation, reducer};
use crate::outside::Defect;
use crate::serve::Taken;

const FOLDER: &str = r"C:\recording";

fn folder() -> Utf16 {
    Utf16::from(FOLDER)
}

fn start() -> Item<Noted> {
    let folder = FOLDER.to_owned();
    Item::Control(Control::StartRecording {
        folder,
        video: false,
        reply: (),
    })
}

fn stop() -> Item<Noted> {
    Item::Control(Control::StopRecording(()))
}

fn guardian(answer: FromGuardian) -> Item<Noted> {
    Item::Recording(ToRecording::Guardian(answer))
}

fn rests_saved(lacks: Option<ShortLog>) -> Item<Noted> {
    Item::Recording(ToRecording::RestsSaved(lacks))
}

fn ready() -> Item<Noted> {
    guardian(Started::Ready(VideoOf::NotAsked).into())
}

/// The guardian sealed it, these lacking a part.
fn sealed(short: Vec<ShortLog>) -> Item<Noted> {
    let named = short.into_iter().map(Named::Lacking);
    guardian(Stopped::Sealed(named.collect()).into())
}

/// Every state; the third is one Core was launched to make, the fifth one asked for.
fn states() -> [Recording<(), ()>; 6] {
    let folder = folder();
    [
        Recording::Off,
        Recording::Starting {
            folder: folder.clone(),
            reply: (),
        },
        Recording::On {
            folder: folder.clone(),
            began: Began::Launched,
            copying: (),
        },
        stopping(Then::Answer(())),
        Recording::On {
            folder,
            began: Began::Asked,
            copying: (),
        },
        quitting(),
    ]
}

/// A quit whose last words, that the recording is saved, are not said yet.
fn quitting() -> Recording<(), ()> {
    Recording::Quitting(LastWords::Queued(Message::RecordingSaved))
}

/// A recording that stops, its rests being saved.
fn stopping(then: Then<()>) -> Recording<(), ()> {
    Recording::Stopping {
        folder: folder(),
        stage: Stage::Saving,
        then,
    }
}

/// A recording that stops, its rests saved and its sound lacking nothing: the guardian
/// seals it.
fn sealing(then: Then<()>) -> Recording<(), ()> {
    Recording::Stopping {
        folder: folder(),
        stage: Stage::Sealing { sound: None },
        then,
    }
}

fn named(state: &Recording<(), ()>) -> String {
    format!("{state:?}")
}

/// A recording that stops with nobody asking, its rests being saved.
fn stopping_itself() -> Recording<(), ()> {
    stopping(Then::Nothing)
}

/// What `state` comes to as `item` is taken, what was asked meanwhile, and what
/// the reducer is given then.
fn takes(state: Recording<(), ()>, item: Item<Noted>) -> (String, Vec<String>) {
    let mut outside = Noting::new(ExitRead::Code(0), false);
    outside.recording = state;
    let taken = crate::items::take(&mut outside, Waking::Item(item), &reducer(), &by());
    let Ok(Taken::Inputs(inputs)) = taken else {
        panic!("no thread is lost");
    };
    let mut seen = outside.seen();
    seen.extend(inputs.iter().filter_map(given));
    (named(&outside.recording), seen)
}

/// What the reducer is given of a recording.
fn given(input: &Input) -> Option<String> {
    if let Input::Say(message) = input {
        Some(format!("say {message:?}"))
    } else if let Input::Remind(within) = input {
        Some(format!("remind {within:?}"))
    } else if let Input::Quit(leaving) = input {
        Some(format!("quit {leaving:?}"))
    } else {
        None
    }
}

/// `asked`, as texts.
fn seen<const N: usize>(asked: [&str; N]) -> Vec<String> {
    asked.map(str::to_owned).to_vec()
}

/// Core begins its copying before it tells a reader, and answers last; a stop has
/// every rest saved before it tells anyone.
#[test]
fn a_recording_starts_with_core_and_stops_after_its_rests() {
    let [off, starting, _, stopping, on, _] = states();
    let [is_off, is_starting, _, is_stopping, is_on, _] = states().map(|state| named(&state));
    let (state, asked) = takes(off, start());
    assert_eq!(state, is_starting);
    let request = format!("StartRecording {{ level: Detailed, folder: {FOLDER:?} }}");
    assert_eq!(asked, [request]);

    let (state, asked) = takes(starting, ready());
    assert_eq!(state, is_on);
    let told = format!("tell {:?}", ToReader::StartRecording(folder()));
    let answer = format!("{:?}", Answered::Started(folder(), VideoOf::NotAsked));
    let said = "say RecordingEnabled".to_owned();
    assert_eq!(asked, ["begin copying".to_owned(), told, answer, said]);

    let [_, _, launched, ..] = states();
    for on in [on, launched] {
        let (state, asked) = takes(on, stop());
        assert_eq!(state, is_stopping);
        assert_eq!(asked, ["save rests"]);
    }
    let (state, asked) = takes(stopping, rests_saved(None));
    assert_eq!(state, named(&sealing(Then::Answer(()))));
    let told = ["tell StopRecording", "StopRecording"];
    assert_eq!(asked, [told[0], told[1], "say RecordingSaving"]);

    let short = vec![ShortLog {
        log: "core-1-1".to_owned(),
        why: "cut".to_owned(),
    }];
    let (state, asked) = takes(sealing(Then::Answer(())), sealed(short.clone()));
    assert_eq!(state, is_off);
    let answer = format!("{:?}", Answered::Stopped(folder(), short));
    assert_eq!(asked, [answer, "say RecordingPartlySaved".to_owned()]);
}

/// A start with a video asks for one, and Core records its sound once it runs,
/// after its own copying began and before it answers. A stop's answer names what
/// the sound file lacks after what the guardian names.
#[test]
fn a_video_has_cores_sound_while_it_runs() {
    let [off, starting, _, stopping, ..] = states();
    let video = Item::Control(Control::StartRecording {
        folder: FOLDER.to_owned(),
        video: true,
        reply: (),
    });
    let (_, asked) = takes(off, video);
    let request = format!("StartRecording {{ level: Video, folder: {FOLDER:?} }}");
    assert_eq!(asked, [request]);

    let running = guardian(Started::Ready(VideoOf::Running).into());
    let (_, asked) = takes(starting, running);
    assert_eq!(asked[..2], ["begin copying", "record sound"]);

    let named = |log: &str| ShortLog {
        log: log.to_owned(),
        why: "cut".to_owned(),
    };
    let mut outside = Noting::new(ExitRead::Code(0), false);
    outside.recording = stopping;
    let mut take = |item| {
        let taken = crate::items::take(&mut outside, Waking::Item(item), &reducer(), &by());
        assert!(taken.is_ok(), "no thread is lost");
        outside.seen()
    };
    take(rests_saved(Some(named("speech-core-1-1.wav"))));
    let short = vec![named("core-1-1"), named("speech-core-1-1.wav")];
    let answer = format!("{:?}", Answered::Stopped(folder(), short));
    assert_eq!(take(sealed(vec![named("core-1-1")])).last(), Some(&answer));
}

/// A start says what is recorded, as a Core's launch does.
#[test]
fn a_start_says_what_became_of_its_video() {
    for (video, said) in [
        (VideoOf::NotAsked, "say RecordingEnabled"),
        (VideoOf::Running, "say RecordingVideoEnabled"),
        (VideoOf::Failed, "say RecordingVideoFailed"),
    ] {
        let [_, starting, ..] = states();
        let (_, asked) = takes(starting, guardian(Started::Ready(video).into()));
        assert_eq!(asked.last().map(String::as_str), Some(said));
        let sound = asked.iter().any(|asked| asked == "record sound");
        assert_eq!(sound, video == VideoOf::Running);
    }
}

/// Core's own copying that ended early stops the recording as a request does, said
/// at once and answered to nobody; in any other state it changes nothing, as where
/// a client's stop was taken first, which says it once.
#[test]
fn a_recording_that_ends_early_stops_by_itself_and_is_said_once() {
    for (at, state) in states().into_iter().enumerate() {
        let was = named(&state);
        let taken = takes(state, Item::Recording(ToRecording::CopyingEnded));
        if [2, 4].contains(&at) {
            let asked = ["save rests", "say RecordingStopped"].map(str::to_owned);
            assert_eq!(taken, (named(&stopping_itself()), asked.to_vec()));
        } else {
            assert_eq!(taken, (was, Vec::new()));
        }
    }
    let (_, asked) = takes(stopping_itself(), stop());
    assert_eq!(
        asked,
        [format!(
            "{:?}",
            Answered::Refused(RECORDING_STOPS.to_owned())
        )]
    );
    let (state, asked) = takes(stopping_itself(), rests_saved(None));
    assert_eq!(state, named(&sealing(Then::Nothing)));
    assert_eq!(asked, ["tell StopRecording", "StopRecording"]);
    let answers = [
        (
            sealed(Vec::new()),
            Answered::Stopped(folder(), Vec::new()),
            "say RecordingSaved",
        ),
        (
            guardian(Stopped::Unsealed("why".to_owned()).into()),
            Answered::Refused("why".to_owned()),
            "say RecordingNotSaved",
        ),
    ];
    for (item, logged, said) in answers {
        let (state, asked) = takes(sealing(Then::Nothing), item);
        assert_eq!(state, "Off");
        assert_eq!(asked, [format!("log {logged:?}"), said.to_owned()]);
    }
}

/// A request in any state but the one it is for is refused, and changes nothing;
/// a refusal of the guardian's ends its start, which is said, or its stop, with
/// its reason.
#[test]
fn a_request_out_of_its_state_is_refused() {
    let why = [
        NOT_RECORDING,
        RECORDING_STARTS,
        RECORDING_ALREADY,
        RECORDING_STOPS,
        RECORDING_ALREADY,
        RECORDING_STOPS,
    ];
    let refused = |why: &str| [format!("{:?}", Answered::Refused(why.to_owned()))];
    for (at, state) in states().into_iter().enumerate() {
        let was = format!("{state:?}");
        if at != 0 {
            assert_eq!(takes(state, start()), (was, refused(why[at]).to_vec()));
        }
    }
    for (at, state) in states().into_iter().enumerate() {
        let was = format!("{state:?}");
        if ![2, 4].contains(&at) {
            assert_eq!(takes(state, stop()), (was, refused(why[at]).to_vec()));
        }
    }
    let why = || "why".to_owned();
    let [_, starting, ..] = states();
    let off = "Off".to_owned();
    let ended = takes(starting, guardian(Started::Refused(why()).into()));
    let [answer] = refused("why");
    let said = "say RecordingFailed".to_owned();
    assert_eq!(ended, (off.clone(), vec![answer, said]));
    let unsealed = guardian(Stopped::Unsealed(why()).into());
    let ended = takes(sealing(Then::Answer(())), unsealed);
    let [answer] = refused("why");
    let said = "say RecordingNotSaved".to_owned();
    assert_eq!(ended, (off, vec![answer, said]));
}

/// The user's two ways to exit, by the menu and by a client.
fn exits() -> [Item<Noted>; 2] {
    [Item::Quit, Item::Control(Control::Quit)]
}

/// The waits of a quit.
fn remind() -> String {
    format!("remind {QUIT_WAITS:?}")
}

/// What was seen but that Exit was chosen, which either exit does its own way.
fn quits((state, mut asked): (String, Vec<String>)) -> (String, Vec<String>) {
    asked.retain(|asked| asked != "ExitChosen");
    (state, asked)
}

/// The user's exit stops a recording that was asked for, as a request does, and has what
/// came of it said before Core quits; one that stops already is waited for, with its
/// client answered. Every other exit quits at once: with no recording, one that starts,
/// one Core was launched to make, and the second in a row.
#[test]
fn an_exit_saves_a_recording_that_was_asked_for_first() {
    let at_once = |was: String| (was, seen(["stop keys", "quit Quit"]));
    for which in [0, 1] {
        let exit = || exits().into_iter().nth(which).expect("an exit");
        for (at, state) in states().into_iter().enumerate() {
            let was = named(&state);
            let taken = quits(takes(state, exit()));
            let then = |then, asked: &[String]| (named(&stopping(then)), asked.to_vec());
            let expected = match at {
                3 => then(Then::Quit(Some(())), &[remind()]),
                4 => then(Then::Quit(None), &["save rests".to_owned(), remind()]),
                _ => at_once(was),
            };
            assert_eq!(taken, expected, "{at}");
        }
        let taken = quits(takes(stopping_itself(), exit()));
        assert_eq!(taken, (named(&stopping(Then::Quit(None))), vec![remind()]));
        for (then, reply) in [(Then::Nothing, None), (Then::Answer(()), Some(()))] {
            let taken = quits(takes(sealing(then), exit()));
            assert_eq!(taken, (named(&sealing(Then::Quit(reply))), vec![remind()]));
        }
        for reply in [None, Some(())] {
            for stops in [stopping, sealing] {
                let was = named(&stops(Then::Quit(reply)));
                let taken = quits(takes(stops(Then::Quit(reply)), exit()));
                assert_eq!(taken, at_once(was));
            }
        }
    }
    // The guardian's word that Windows asks, and that a new Verbatim replaces this one.
    for (why, quit) in [(Stop::Quit, "quit Quit"), (Stop::Replaced, "quit Replaced")] {
        let [.., asked_for, _] = states();
        let (_, asked) = takes(asked_for, Item::Stop(why));
        assert_eq!(asked[asked.len() - 2..], ["stop keys", quit]);
        assert!(
            !asked.iter().any(|asked| asked == "save rests"),
            "{asked:?}"
        );
    }
}

/// A quit that waits says that the recording is being saved, then what came of it, and
/// answers who asked for the stop before it.
#[test]
fn a_quit_says_what_came_of_the_recording() {
    let (_, asked) = takes(stopping(Then::Quit(None)), rests_saved(None));
    let told = ["tell StopRecording", "StopRecording", "say RecordingSaving"];
    assert_eq!(asked, told);
    let short = || ShortLog {
        log: "core-1-1".to_owned(),
        why: "why".to_owned(),
    };
    let sealed = |named| Stopped::Sealed(vec![named]);
    for (stopped, said) in [
        (Stopped::Sealed(Vec::new()), Message::RecordingSaved),
        (sealed(Named::Whole(short())), Message::RecordingSaved),
        (
            sealed(Named::Lacking(short())),
            Message::RecordingPartlySaved,
        ),
        (
            Stopped::Unsealed("why".to_owned()),
            Message::RecordingNotSaved,
        ),
    ] {
        let answer = match &stopped {
            Stopped::Sealed(named) => {
                let short = named.iter().cloned().map(Named::log);
                Answered::Stopped(folder(), short.collect())
            }
            Stopped::Unsealed(why) => Answered::Refused(why.clone()),
        };
        for (reply, answer) in [
            (None, format!("log {answer:?}")),
            (Some(()), format!("{answer:?}")),
        ] {
            let item = guardian(stopped.clone().into());
            let (state, asked) = takes(sealing(Then::Quit(reply)), item);
            assert_eq!(state, format!("Quitting(Queued({said:?}))"));
            assert_eq!(asked, [answer, remind(), format!("say {said:?}")]);
        }
    }
    // It waits no longer: the rests are still for the guardian to seal, unsaid.
    let (_, asked) = takes(quitting(), rests_saved(None));
    assert_eq!(asked, told[..2]);
}

/// An answer that is taken as the wait for it is over, its timer not fired yet, still has
/// its words said: the old wait does not end the new one.
#[test]
fn an_answer_as_the_wait_ends_is_still_said() {
    let mut reducer = reducer();
    let end = u64::try_from(QUIT_WAITS.as_micros()).expect("a time");
    let _ = reducer.step(Input::Remind(QUIT_WAITS), Time(0));
    let mut outside = Noting::new(ExitRead::Code(0), false);
    outside.recording = sealing(Then::Quit(None));
    let item = Waking::Item(sealed(Vec::new()));
    let Ok(Taken::Inputs(inputs)) = crate::items::take(&mut outside, item, &reducer, &by()) else {
        panic!("no thread is lost");
    };
    let mut reminded = |input, at| {
        let effects = reducer.step(input, Time(at));
        effects
            .into_effects()
            .iter()
            .any(|effect| matches!(effect, Effect::Reminded))
    };
    for input in inputs {
        assert!(!reminded(input, end));
    }
    assert!(
        reminded(Input::Posted(Posted::Hooked), end * 2),
        "the words have their own time"
    );
}

/// Core quits as its last words end, and not as others do, whichever way they end; and
/// where they do not, or the recording is not saved, once each has had its time.
#[test]
fn a_quit_ends_with_its_last_words_or_its_time() {
    let mut outside = Noting::new(ExitRead::Code(0), false);
    outside.recording = quitting();
    let spoken = |outside: &mut Noting, number| {
        let utterance = UtteranceId(number).caller().expect("one of Core's");
        let ended = SpeechAnswer::Spoke(SpeechProgress::Ended { utterance });
        let ended = Item::Speech(FromSpeech::Answer(ended));
        let taken = crate::items::take(outside, Waking::Item(ended), &reducer(), &by());
        let Ok(Taken::Inputs(inputs)) = taken else {
            panic!("no thread is lost");
        };
        inputs.iter().filter_map(given).collect::<Vec<_>>()
    };
    let says = |message| Speech::from([Span::message(message)]);
    super::saying(&mut outside, UtteranceId(1), &says(Message::NoCaret));
    assert_eq!(spoken(&mut outside, 1), Vec::<String>::new());
    super::saying(&mut outside, UtteranceId(2), &says(Message::RecordingSaved));
    super::saying(&mut outside, UtteranceId(3), &says(Message::NoCaret));
    assert_eq!(spoken(&mut outside, 3), Vec::<String>::new());
    assert_eq!(spoken(&mut outside, 2), ["quit Quit"]);

    let reminded = |state| {
        let mut outside = Noting::new(ExitRead::Code(0), false);
        outside.recording = state;
        let mut inline = Vec::new();
        let now = Time(0);
        let applied =
            crate::effects::apply(&mut outside, Effect::Reminded, now, &by(), &mut inline);
        assert!(applied.is_ok(), "Core goes on");
        let mut seen = outside.seen();
        seen.retain(|seen| !seen.contains("effect of"));
        seen.extend(inline.iter().filter_map(given));
        (named(&outside.recording), seen)
    };
    let refused = Answered::Refused(STILL_SAVING.to_owned());
    for (reply, answer) in [
        (None, format!("log {refused:?}")),
        (Some(()), format!("{refused:?}")),
    ] {
        let said = "say RecordingStillSaving".to_owned();
        let quitting = "Quitting(Queued(RecordingStillSaving))".to_owned();
        assert_eq!(
            reminded(stopping(Then::Quit(reply))),
            (quitting, vec![answer, remind(), said])
        );
    }
    for (at, state) in states().into_iter().enumerate() {
        let was = named(&state);
        let asked = if at == 5 {
            seen(["stop keys", "quit Quit"])
        } else {
            Vec::new()
        };
        assert_eq!(reminded(state), (was, asked), "{at}");
    }
}

/// Each state is read back from a checkpoint as it was, its tokens left out.
#[test]
fn every_state_reads_back_from_a_checkpoint() {
    let quits = stopping(Then::Quit(None));
    let lacking = Recording::Stopping {
        folder: folder(),
        stage: Stage::Sealing {
            sound: Some(ShortLog {
                log: "speech-core-1-1.wav".to_owned(),
                why: "cut".to_owned(),
            }),
        },
        then: Then::Nothing,
    };
    let stops = [stopping_itself(), quits, lacking];
    for state in states().into_iter().chain(stops) {
        let written = serde_json::to_string(&state).expect("its text");
        let read: Recording<(), ()> = serde_json::from_str(&written).expect(&written);
        assert_eq!(named(&read), named(&state));
    }
}

/// An answer, or rests, that nothing asked for change nothing, and are a defect.
#[test]
fn what_nothing_asked_for_is_a_defect() {
    let answers: [FromGuardian; 2] = [
        Started::Ready(VideoOf::NotAsked).into(),
        Stopped::Sealed(Vec::new()).into(),
    ];
    // The states each is for.
    for (answer, asked) in answers.into_iter().zip([&[1][..], &[5]]) {
        for (at, state) in states().into_iter().enumerate() {
            let was = format!("{state:?}");
            let defect = format!("{:?}", Defect::UnaskedAnswer(answer.clone()));
            let taken = takes(state, guardian(answer.clone()));
            let is_defect = taken == (was, vec![defect]);
            assert_eq!(is_defect, !asked.contains(&at), "{at}: {taken:?}");
        }
    }
    let (state, _) = takes(sealing(Then::Answer(())), sealed(Vec::new()));
    assert_eq!(state, "Off");
    let [off, ..] = states();
    let defect = format!("{:?}", Defect::UnaskedRests);
    for state in [off, sealing(Then::Answer(()))] {
        let was = named(&state);
        let taken = takes(state, rests_saved(None));
        assert_eq!(taken, (was, vec![defect.clone()]));
    }
}

/// A reader that was starting as a recording began or ended, or both, is told as
/// its pipe opens; one launched into the recording that runs, or into none as none
/// does, is told nothing.
#[test]
fn a_reader_that_was_starting_is_told_what_changed() {
    let other = Utf16::from(r"C:\earlier");
    let starts = || Some(ToReader::StartRecording(folder()));
    let stops = Some(ToReader::StopRecording);
    for (into, state, told) in [
        (None, 0, None),
        (None, 2, starts()),
        (Some(folder()), 2, None),
        (Some(other), 2, starts()),
        (Some(folder()), 0, stops.clone()),
        (Some(folder()), 3, stops),
        (None, 1, None),
        (None, 3, None),
        (None, 4, starts()),
        (Some(folder()), 5, Some(ToReader::StopRecording)),
    ] {
        let launched = LaunchedChild {
            pid: Pid::of::<9>(),
            kind: ChildKind::Outpost,
            recording: into,
        };
        let item = Item::Launched(LaunchTicket::fixture(generation()), launched);
        let mut states = states().into_iter();
        let (_, asked) = takes(states.nth(state).expect("a state"), item);
        let told: Vec<String> = told.iter().map(|told| format!("tell {told:?}")).collect();
        let asked: Vec<String> = asked
            .into_iter()
            .filter(|asked| asked.starts_with("tell"))
            .collect();
        assert_eq!(asked, told, "state {state}");
    }
}

/// Core writes one message for any reader, since a pipe's outpost may be assigned
/// or not as it is written: each kind reads it as its own.
#[test]
fn every_kind_of_reader_reads_what_core_tells_it() {
    for told in [ToReader::StartRecording(folder()), ToReader::StopRecording] {
        let message = ToChild::Recording(told.clone());
        let written = serde_json::to_string(&crate::child::Carried(&message));
        let written = written.expect("its text");
        let listener = serde_json::from_str(&written).expect("a listener's");
        assert!(matches!(listener, ToListener::Recording(read) if read == told));
        let unassigned = serde_json::from_str(&written).expect("a spare outpost's");
        assert!(matches!(unassigned, ToUnassignedOutpost::Recording(read) if read == told));
        let assigned = serde_json::from_str(&written).expect("an outpost's");
        assert!(matches!(assigned, ToAssignedOutpost::Recording(read) if read == told));
    }
}
