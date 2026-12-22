//! What each request and answer about a recording comes to in each state, over
//! an outside that notes what it is asked.

use verbatim_core_rewrite::{ChildKind, Input, LaunchTicket, ToChild};
use verbatim_model::Pid;
use verbatim_protocol::peer::recording::{
    FromGuardian, ShortLog, Started, Stopped, ToReader, VideoOf,
};
use verbatim_protocol::peer::{ToAssignedOutpost, ToListener, ToUnassignedOutpost};
use verbatim_recording::recorder::testing::by;
use verbatim_windows_calls::utf16::Utf16;

use super::{
    Answered, NOT_RECORDING, RECORDING_ALREADY, RECORDING_STARTS, RECORDING_STOPS, Recording,
};
use crate::ExitRead;
use crate::inbox::{Control, Item, LaunchedChild, Waking};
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

fn ready() -> Item<Noted> {
    Item::Guardian(Started::Ready(VideoOf::NotAsked).into())
}

fn sealed(short: Vec<ShortLog>) -> Item<Noted> {
    Item::Guardian(Stopped::Sealed(short).into())
}

fn states() -> [Recording<(), ()>; 4] {
    let folder = folder();
    [
        Recording::Off,
        Recording::Starting {
            folder: folder.clone(),
            reply: (),
        },
        Recording::On {
            folder: folder.clone(),
            copying: (),
        },
        Recording::Stopping {
            folder,
            sound: None,
            reply: Some(()),
        },
    ]
}

/// A recording that stops with nobody asking, its rests being saved.
fn stopping_itself() -> Recording<(), ()> {
    Recording::Stopping {
        folder: folder(),
        sound: None,
        reply: None,
    }
}

/// What `state` comes to as `item` is taken, what was asked meanwhile, and what
/// the reducer is given to say then.
fn takes(state: Recording<(), ()>, item: Item<Noted>) -> (String, Vec<String>) {
    let mut outside = Noting::new(ExitRead::Code(0), false);
    outside.recording = state;
    let taken = crate::items::take(&mut outside, Waking::Item(item), &reducer(), &by());
    let Ok(Taken::Inputs(inputs)) = taken else {
        panic!("no thread is lost");
    };
    let said = inputs.iter().filter_map(|input| {
        let Input::Say(message) = input else {
            return None;
        };
        Some(format!("say {message:?}"))
    });
    let mut seen = outside.seen();
    seen.extend(said);
    (format!("{:?}", outside.recording), seen)
}

/// Core begins its copying before it tells a reader, and answers last; a stop has
/// every rest saved before it tells anyone.
#[test]
fn a_recording_starts_with_core_and_stops_after_its_rests() {
    let [off, starting, on, stopping] = states();
    let named = |state: &Recording<(), ()>| format!("{state:?}");
    let [is_off, is_starting, is_on, is_stopping] = states().map(|state| named(&state));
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

    let (state, asked) = takes(on, stop());
    assert_eq!(state, is_stopping);
    assert_eq!(asked, ["save rests"]);
    let (state, asked) = takes(stopping, Item::RestsSaved(None));
    assert_eq!(state, is_stopping);
    let told = ["tell StopRecording", "StopRecording"];
    assert_eq!(asked, [told[0], told[1], "say RecordingStopped"]);

    let short = vec![ShortLog {
        log: "core-1-1".to_owned(),
        why: "cut".to_owned(),
    }];
    let [.., stopping] = states();
    let (state, asked) = takes(stopping, sealed(short.clone()));
    assert_eq!(state, is_off);
    assert_eq!(asked, [format!("{:?}", Answered::Stopped(folder(), short))]);
}

/// A start with a video asks for one, and Core records its sound once it runs,
/// after its own copying began and before it answers. A stop's answer names what
/// the sound file lacks after what the guardian names.
#[test]
fn a_video_has_cores_sound_while_it_runs() {
    let [off, starting, _, stopping] = states();
    let video = Item::Control(Control::StartRecording {
        folder: FOLDER.to_owned(),
        video: true,
        reply: (),
    });
    let (_, asked) = takes(off, video);
    let request = format!("StartRecording {{ level: Video, folder: {FOLDER:?} }}");
    assert_eq!(asked, [request]);

    let running = Item::Guardian(Started::Ready(VideoOf::Running).into());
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
    take(Item::RestsSaved(Some(named("speech-core-1-1.wav"))));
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
        let (_, asked) = takes(starting, Item::Guardian(Started::Ready(video).into()));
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
    let named = |state: &Recording<(), ()>| format!("{state:?}");
    for (at, state) in states().into_iter().enumerate() {
        let was = named(&state);
        let taken = takes(state, Item::CopyingEnded);
        if at == 2 {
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
    let (state, asked) = takes(stopping_itself(), Item::RestsSaved(None));
    assert_eq!(state, named(&stopping_itself()));
    assert_eq!(asked, ["tell StopRecording", "StopRecording"]);
    let answers = [
        (sealed(Vec::new()), Answered::Stopped(folder(), Vec::new())),
        (
            Item::Guardian(Stopped::Unsealed("why".to_owned()).into()),
            Answered::Refused("why".to_owned()),
        ),
    ];
    for (item, logged) in answers {
        let (state, asked) = takes(stopping_itself(), item);
        assert_eq!(state, "Off");
        assert_eq!(asked, [format!("log {logged:?}")]);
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
        if at != 2 {
            assert_eq!(takes(state, stop()), (was, refused(why[at]).to_vec()));
        }
    }
    let why = || "why".to_owned();
    let [_, starting, _, stopping] = states();
    let off = "Off".to_owned();
    let ended = takes(starting, Item::Guardian(Started::Refused(why()).into()));
    let [answer] = refused("why");
    let said = "say RecordingFailed".to_owned();
    assert_eq!(ended, (off.clone(), vec![answer, said]));
    let ended = takes(stopping, Item::Guardian(Stopped::Unsealed(why()).into()));
    assert_eq!(ended, (off, refused("why").to_vec()));
}

/// An answer, or rests, that nothing asked for change nothing, and are a defect.
#[test]
fn what_nothing_asked_for_is_a_defect() {
    let answers: [FromGuardian; 2] = [
        Started::Ready(VideoOf::NotAsked).into(),
        Stopped::Sealed(Vec::new()).into(),
    ];
    // The state each is for.
    for (answer, asked) in answers.into_iter().zip([1, 3]) {
        for (at, state) in states().into_iter().enumerate() {
            let was = format!("{state:?}");
            let defect = format!("{:?}", Defect::UnaskedAnswer(answer.clone()));
            let taken = takes(state, Item::Guardian(answer.clone()));
            assert_eq!(taken == (was, vec![defect]), at != asked, "{at}: {taken:?}");
        }
    }
    let [off, ..] = states();
    let defect = format!("{:?}", Defect::UnaskedRests);
    let taken = takes(off, Item::RestsSaved(None));
    assert_eq!(taken, ("Off".to_owned(), vec![defect]));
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
