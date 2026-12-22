//! What each request and answer about a recording comes to in each state, over
//! an outside that notes what it is asked.

use verbatim_core_rewrite::{ChildKind, LaunchTicket, ToChild};
use verbatim_model::Pid;
use verbatim_protocol::peer::recording::{
    FromGuardian, ShortLog, Started, Stopped, ToReader, VideoOf,
};
use verbatim_protocol::peer::{ToAssignedOutpost, ToListener, ToUnassignedOutpost};
use verbatim_recording::recorder::testing::by;
use verbatim_windows_calls::utf16::Utf16;

use super::{Answered, NOT_RECORDING, RECORDING_ALREADY, Recording};
use crate::ExitRead;
use crate::inbox::{Control, Item, LaunchedChild, Waking};
use crate::items::tests::{Noted, Noting, generation, reducer};
use crate::outside::Defect;

const FOLDER: &str = r"C:\recording";

fn folder() -> Utf16 {
    Utf16::from(FOLDER)
}

fn start() -> Item<Noted> {
    let folder = FOLDER.to_owned();
    Item::Control(Control::StartRecording { folder, reply: () })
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
            copying: (),
            reply: (),
        },
    ]
}

/// What `state` comes to as `item` is taken, and what was asked meanwhile.
fn takes(state: Recording<(), ()>, item: Item<Noted>) -> (String, Vec<String>) {
    let mut outside = Noting::new(ExitRead::Code(0), false);
    outside.recording = state;
    let taken = crate::items::take(&mut outside, Waking::Item(item), &reducer(), &by());
    assert!(taken.is_ok(), "no thread is lost");
    (format!("{:?}", outside.recording), outside.seen())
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
    assert_eq!(asked, ["begin copying".to_owned(), told, answer]);

    let (state, asked) = takes(on, stop());
    assert_eq!(state, is_stopping);
    assert_eq!(asked, ["save rests"]);
    let (state, asked) = takes(stopping, Item::RestsSaved);
    assert_eq!(state, is_stopping);
    assert_eq!(asked, ["tell StopRecording", "StopRecording"]);

    let short = vec![ShortLog {
        log: "core-1-1".to_owned(),
        why: "cut".to_owned(),
    }];
    let [.., stopping] = states();
    let (state, asked) = takes(stopping, sealed(short.clone()));
    assert_eq!(state, is_off);
    assert_eq!(asked, [format!("{:?}", Answered::Stopped(folder(), short))]);
}

/// A request in any state but the one it is for is refused, and changes nothing;
/// a refusal of the guardian's ends its start or its stop, with its reason.
#[test]
fn a_request_out_of_its_state_is_refused() {
    let refused = |why: &str| [format!("{:?}", Answered::Refused(why.to_owned()))];
    for (at, state) in states().into_iter().enumerate() {
        let was = format!("{state:?}");
        if at != 0 {
            assert_eq!(
                takes(state, start()),
                (was, refused(RECORDING_ALREADY).to_vec())
            );
        }
    }
    for (at, state) in states().into_iter().enumerate() {
        let was = format!("{state:?}");
        if at != 2 {
            assert_eq!(takes(state, stop()), (was, refused(NOT_RECORDING).to_vec()));
        }
    }
    let why = || "why".to_owned();
    let [_, starting, _, stopping] = states();
    let off = "Off".to_owned();
    let ended = takes(starting, Item::Guardian(Started::Refused(why()).into()));
    assert_eq!(ended, (off.clone(), refused("why").to_vec()));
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
    let taken = takes(off, Item::RestsSaved);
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
