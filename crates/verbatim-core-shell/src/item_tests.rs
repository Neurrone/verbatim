//! What Core's inbox writes of each item, read back as the replay reads it.

use super::control_tests::unstarted;
use super::{Item, Stop};
use verbatim_core_shell_logic::recording::ToRecording;

/// What the replay reads of an item's live parts, as its own `Parts` says
/// (`verbatim-scenario-replay`'s `core/read_back.rs`).
#[derive(Debug)]
enum Line {}

impl verbatim_core_shell_logic::inbox::Parts for Line {
    type Ticket = verbatim_protocol::peer::PeerGeneration;
    type Launched = verbatim_core_shell_logic::inbox::LaunchedChild;
    type Exit = verbatim_protocol::peer::PeerGeneration;
    type Lost = verbatim_core_shell_logic::serve::Lost;
    type Reply = ();
}

/// Whether `item` is one no test makes by itself, since its live parts come
/// from a real child, thread or speech: a new kind is asked for here.
const fn in_a_run(item: &Item) -> bool {
    match item {
        Item::Launched(..)
        | Item::LaunchFailed(_)
        | Item::Exited(_)
        | Item::Spoke(_)
        | Item::ReleaseHeldKeys(_) => true,
        Item::Ended(_)
        | Item::Strayed(_)
        | Item::ProgramExited(_)
        | Item::Unwaited(_)
        | Item::Unjoined(_)
        | Item::Hooked
        | Item::SpeechApplied { .. }
        | Item::NoSpeech(_)
        | Item::Control(_)
        | Item::Stop(_)
        | Item::Quit
        | Item::ErrorLogged { .. } => false,
        // Each by its name, since one that an item above has too would be read
        // back as that item, which only its place in the list below shows.
        Item::Recording(told) => match told {
            ToRecording::Guardian(_)
            | ToRecording::RestsSaved(_)
            | ToRecording::RecordingBegun
            | ToRecording::CopyingEnded => false,
        },
    }
}

/// Each item Core writes reads back as the replay's item of the same form:
/// Core's and the replay's are one type, differing only in the parts a
/// line does not hold. [`in_a_run`] names the items this leaves to the runs
/// whose recordings the replay reads.
#[test]
fn an_item_core_writes_is_read_back_in_the_same_form() {
    let generation = verbatim_protocol::peer::PeerGeneration(
        verbatim_protocol::peer::RequestNumber(std::num::NonZeroU64::new(5).unwrap()),
    );
    let items = [
        Item::Ended(generation),
        Item::Strayed(generation),
        Item::ProgramExited(verbatim_protocol::peer::ProcessRun {
            pid: verbatim_model::Pid::of::<40>(),
            created: 7,
        }),
        Item::Unwaited(generation),
        Item::Unjoined(generation),
        Item::Hooked,
        Item::SpeechApplied {
            request: verbatim_protocol::peer::fixtures::request(1),
            running: verbatim_model::synth::RunningSynth {
                synthesizer: verbatim_model::synth::SynthId::new("espeak"),
                settings: vec![verbatim_model::synth::SettingDescriptor::standard_numeric(
                    "rate",
                    "setting-rate",
                )],
                values: vec![(
                    verbatim_model::synth::SettingId::new("rate"),
                    verbatim_model::synth::SettingValue::Number(50),
                )],
            },
        },
        Item::NoSpeech(vec![unstarted()]),
        Item::Stop(Stop::Replaced),
        Item::Control(crate::control::Control::Quit),
        Item::Quit,
        Item::Recording(ToRecording::Guardian(
            verbatim_protocol::peer::recording::Started::Refused("why".to_owned()).into(),
        )),
        Item::Recording(ToRecording::RestsSaved(None)),
        Item::Recording(ToRecording::RestsSaved(Some(
            verbatim_protocol::peer::recording::ShortLog {
                log: "speech-core-1-1.wav".to_owned(),
                why: "why".to_owned(),
            },
        ))),
        Item::Recording(ToRecording::RecordingBegun),
        Item::Recording(ToRecording::CopyingEnded),
        Item::ErrorLogged {
            line: Some("listener-1.1:7".parse().expect("a trace id")),
        },
    ];
    for item in items {
        assert!(!in_a_run(&item), "{item:?}");
        let written = serde_json::to_string(&item).unwrap();
        let read: verbatim_core_shell_logic::inbox::Item<Line> =
            serde_json::from_str(&written).unwrap();
        assert_eq!(format!("{read:?}"), format!("{item:?}"), "{written}");
    }
}
