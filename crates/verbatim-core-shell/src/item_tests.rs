//! What Core's inbox writes of each item, read back as the replay reads it.

use super::control_tests::unstarted;
use super::{Item, Stop};
use verbatim_core::Posted;
use verbatim_core_shell_logic::recording::ToRecording;
use verbatim_model::{CallerUtteranceId, SpeechMark};
use verbatim_protocol::peer::Time;
use verbatim_protocol::speech::{FromSpeech, SpeechAnswer, SpeechProgress};

/// What the replay reads of an item's live parts, as its own `Parts` says
/// (`verbatim-scenario-replay`'s `core/read_back.rs`).
#[derive(Debug)]
enum Line {}

impl verbatim_core_shell_logic::inbox::Parts for Line {
    type Ticket<T: verbatim_core::Ticketed> = T::Name;
    type Launched = verbatim_core_shell_logic::inbox::LaunchedChild;
    type Exit = verbatim_protocol::peer::PeerGeneration;
    type Lost = verbatim_core_shell_logic::serve::Lost;
    type Reply = ();
}

/// Sorts every kind of item: those no test makes by itself, since their live parts
/// come from a real child or thread, and those the test below makes one of.
/// Each kind of [`FromSpeech`] and [`ToRecording`] stands by its name, since one that
/// an item or the other has too could be read back as that one. An example shows it
/// only where its content fits both.
macro_rules! kinds {
    (in a run { $($run:pat),+ $(,)? } made here { $($here:pat),+ $(,)? }) => {
        /// The kinds made here.
        const MADE_HERE: &[&str] = &[$(stringify!($here)),+];

        /// The kind of [`MADE_HERE`] that `item` is; none for one left to the runs.
        const fn made_here(item: &Item) -> Option<&'static str> {
            match item {
                $($run)|+ => None,
                $($here => Some(stringify!($here)),)+
            }
        }
    };
}

kinds! {
    in a run {
        Item::Launched(..),
        Item::LaunchFailed(_),
        Item::Exited(_),
        Item::ReleaseHeldKeys(_),
    }
    made here {
        Item::Ended(_),
        Item::ModulesRead { .. },
        Item::Strayed(_),
        Item::ProgramExited(_),
        Item::ProgramGone(_),
        Item::Unwaited(_),
        Item::Unjoined(_),
        Item::Posted(_),
        Item::Speech(FromSpeech::NoSpeech(_)),
        Item::Speech(FromSpeech::Answer(SpeechAnswer::Spoke(SpeechProgress::Mark { .. }))),
        Item::Speech(FromSpeech::Answer(SpeechAnswer::Spoke(SpeechProgress::Ended { .. }))),
        Item::Speech(FromSpeech::Answer(SpeechAnswer::SpeechApplied { .. })),
        Item::Control(_),
        Item::Stop(_),
        Item::Quit,
        Item::BlockedByBox,
        Item::Recording(ToRecording::Guardian(_)),
        Item::Recording(ToRecording::RestsSaved(_)),
        Item::Recording(ToRecording::RecordingBegun),
        Item::Recording(ToRecording::CopyingEnded),
    }
}

/// Each item Core writes reads back as the replay's item of the same form:
/// Core's and the replay's are one type, differing only in the parts a
/// line does not hold. The items left out are read back by the runs whose recordings
/// the replay reads.
#[test]
fn an_item_core_writes_is_read_back_in_the_same_form() {
    let generation = verbatim_protocol::peer::PeerGeneration(
        verbatim_protocol::peer::RequestNumber(std::num::NonZeroU64::new(5).unwrap()),
    );
    // What a folder of modules reads back as is the test of `modules`.
    let unread = Item::ModulesRead {
        ticket: verbatim_core::ModulesTicket::fixture(),
        modules: verbatim_core_shell_logic::modules::LoadedModules::Code(3),
    };
    let items = [
        unread,
        Item::Ended(generation),
        Item::Strayed(generation),
        Item::ProgramExited(verbatim_protocol::peer::ProcessRun {
            pid: verbatim_model::Pid::of::<40>(),
            created: 7,
        }),
        Item::ProgramGone(verbatim_protocol::peer::ProcessRun {
            pid: verbatim_model::Pid::of::<41>(),
            created: 8,
        }),
        Item::Unwaited(generation),
        Item::Unjoined(generation),
        // Each kind of it is read back where it is declared.
        Item::Posted(Posted::Hooked),
        Item::Speech(FromSpeech::Answer(SpeechAnswer::SpeechApplied {
            request: verbatim_protocol::peer::fixtures::request(1),
            running: verbatim_model::synth::RunningSynth {
                synthesizer: verbatim_model::synth::SynthId::new("espeak"),
                settings: vec![verbatim_model::synth::Setting::standard_number(
                    "rate",
                    "setting-rate",
                    50,
                )],
            },
        })),
        Item::Speech(FromSpeech::NoSpeech(vec![unstarted()])),
        Item::Speech(FromSpeech::Answer(SpeechAnswer::Spoke(
            SpeechProgress::Mark {
                utterance: CallerUtteranceId::FIRST,
                mark: SpeechMark(3),
                reached: Time(7),
            },
        ))),
        Item::Speech(FromSpeech::Answer(SpeechAnswer::Spoke(
            SpeechProgress::Ended {
                utterance: CallerUtteranceId::FIRST,
            },
        ))),
        Item::Stop(Stop::Replaced),
        Item::Control(crate::control::Control::Quit),
        Item::Quit,
        Item::BlockedByBox,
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
    ];
    let mut lacks = MADE_HERE.to_vec();
    for item in items {
        let kind = made_here(&item).expect("a kind made here");
        lacks.retain(|lacked| *lacked != kind);
        let written = serde_json::to_string(&item).unwrap();
        let read: verbatim_core_shell_logic::inbox::Item<Line> =
            serde_json::from_str(&written).unwrap();
        // Its line holds nothing of this ticket.
        let ticket = format!("{:?}", verbatim_core::ModulesTicket::fixture());
        let shown = format!("{item:?}").replace(&ticket, "()");
        assert_eq!(format!("{read:?}"), shown, "{written}");
    }
    assert_eq!(lacks, Vec::<&str>::new(), "kinds with no example above");
}
