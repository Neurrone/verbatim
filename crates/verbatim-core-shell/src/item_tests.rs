//! What Core's inbox writes of each item, read back as the replay reads it.

use super::control_tests::unstarted;
use super::to_core::Exit;
use super::{Item, Stop};
use crate::launch::Resources;
use verbatim_core::{ChildKind, LaunchTicket, Posted};
use verbatim_core_shell_logic::inbox::LaunchedChild;
use verbatim_core_shell_logic::recording::ToRecording;
use verbatim_core_shell_logic::serve::{Lost, ThreadName};
use verbatim_model::{CallerUtteranceId, SpeechMark};
use verbatim_protocol::peer::Time;
use verbatim_protocol::speech::{FromSpeech, SpeechAnswer, SpeechProgress};

/// An item as the replay reads it.
type Read = verbatim_core_shell_logic::inbox::Item<verbatim_scenario_replay::core::Line>;

/// Every kind of item, each of which the tests below make one of.
/// Each kind of [`FromSpeech`] and [`ToRecording`] stands by its name, since one that
/// an item or the other has too could be read back as that one. An example shows it
/// only where its content fits both.
macro_rules! kinds {
    ($($kind:pat),+ $(,)?) => {
        /// The kinds.
        const KINDS: &[&str] = &[$(stringify!($kind)),+];

        /// The kind of [`KINDS`] that `item` is.
        const fn kind(item: &Item) -> &'static str {
            match item {
                $($kind => stringify!($kind),)+
            }
        }
    };
}

kinds! {
    Item::Launched(..),
    Item::LaunchFailed(_),
    Item::Exited(_),
    Item::ReleaseHeldKeys(_),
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

/// Each item Core writes reads back as the replay's item of the same form:
/// Core's and the replay's are one type, differing only in the parts a
/// line does not hold.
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
    let named = |thread| Item::ReleaseHeldKeys(Lost::Panicked { thread });
    let read_named = |shown: &str| {
        let thread = ThreadName::Named(shown.to_owned());
        Read::ReleaseHeldKeys(Lost::Panicked { thread })
    };
    let (commands, messages, child) = super::tests::pinging();
    let launched = LaunchedChild {
        pid: child.pid,
        kind: ChildKind::Outpost,
        recording: None,
    };
    let resources = Resources::of_parts(commands, messages, child, ChildKind::Outpost);
    // Those whose live part is read back as less than it is.
    let live = [
        (
            Item::Launched(LaunchTicket::fixture(generation), resources),
            Read::Launched(generation, launched),
        ),
        (
            Item::LaunchFailed(LaunchTicket::fixture(generation)),
            Read::LaunchFailed(generation),
        ),
        (Item::Exited(Exit(generation)), Read::Exited(generation)),
        (
            named(ThreadName::Named("speech".to_owned())),
            read_named("speech"),
        ),
        (
            named(ThreadName::Unnamed("ThreadId(7)".to_owned())),
            read_named("an unnamed thread, ThreadId(7)"),
        ),
    ]
    .map(|(item, read)| (item, format!("{read:?}")));
    let whole = [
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
    // Its line holds nothing of this ticket.
    let ticket = format!("{:?}", verbatim_core::ModulesTicket::fixture());
    let whole = whole.map(|item| {
        let shown = format!("{item:?}").replace(&ticket, "()");
        (item, shown)
    });
    let mut lacks = KINDS.to_vec();
    for (item, expected) in live.into_iter().chain(whole) {
        lacks.retain(|lacked| *lacked != kind(&item));
        let written = serde_json::to_string(&item).unwrap();
        let read: Read = serde_json::from_str(&written).unwrap();
        assert_eq!(format!("{read:?}"), expected, "{written}");
    }
    assert_eq!(lacks, Vec::<&str>::new(), "kinds with no example above");
}
