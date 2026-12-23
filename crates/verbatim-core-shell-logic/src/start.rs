//! What Core's shell starts from, shared by the live shell and the replay
//! of its recordings, so that the two cannot differ: the settings parsed
//! from the settings file's read, which Core's `Start` holds, and the
//! keyboard hook's start from the settings, and the processes to ignore,
//! held.

use std::io;
use std::num::NonZeroU32;
use std::path::Path;

use verbatim_config::{ConfigError, ConfigStore, ConfigValue, Settings, SpeechConfig};
use verbatim_core_rewrite::features::gui::SHOW_GUI;
use verbatim_core_rewrite::{Integrity, Reducer};
use verbatim_input::{DecisionConfig, Tables};
use verbatim_log::Category;
use verbatim_model::pids::{BadPids, IGNORE_PIDS_ENV, parse_pids};
use verbatim_model::synth::{SettingId, SettingValue, SpeechSettings, SynthId};
use verbatim_model::{GestureId, GestureParseError, Message, Pid, ReaderSettings};
use verbatim_protocol::peer::{ProcessRun, Time};
use verbatim_windows_calls::api::{ProcessApi, Turn, Turns, Witnessed};
use verbatim_windows_calls::utf16::Utf16;

use crate::{RunOpened, Windows};
use verbatim_windows_calls::start::CoreStart;

/// What Core's reducer starts from: the `[reader]` and `[speech]` settings, Core's own
/// process and integrity level, and the recording's announcement. It is a
/// hand-off like any other, written in a `send` line by the thread that
/// builds Core's start and named by Core's thread's `take` before the
/// reducer's first step, which the replay reads back.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct Reducing {
    /// The `[reader]` settings.
    pub settings: ReaderSettings,
    /// The `[speech]` settings.
    pub speech: SpeechSettings,
    /// Core's own process, whose outpost the reducer opens.
    pub own: ProcessRun,
    /// Core's own integrity level, read once at its start, against which
    /// the hook's view holds keys.
    pub own_integrity: Integrity,
    /// The words the recording's level is announced with, owed to the
    /// first focus, or none when the generation records nothing.
    pub announcement: Option<Message>,
    /// The folder this generation records into from its start, if it records,
    /// for the shell alone.
    pub recording: Option<Utf16>,
}

/// Handed to Core's thread by the thread that starts it.
impl verbatim_windows_calls::api::HandOff for Reducing {
    fn route(&self) -> verbatim_windows_calls::api::route::Route {
        verbatim_windows_calls::api::route::Route::CoreStart
    }
}

impl Reducing {
    /// Core's reducer of `generation`, started in `turn`, the turn that took
    /// this, with the recording's announcement owed.
    ///
    /// # Errors
    ///
    /// A replayed turn holds no time.
    pub fn reducer<T: Turns>(
        self,
        turn: &mut Turn<'_, T>,
        generation: NonZeroU32,
    ) -> Result<Reducer, T::Miss> {
        let Self {
            settings,
            speech,
            own,
            own_integrity,
            announcement,
            recording: _,
        } = self;
        let now = Time(turn.next_time()?);
        let mut reducer = Reducer::new(now, (&settings, speech), own, generation, own_integrity);
        if let Some(said) = announcement {
            reducer.announce_recording(said);
        }
        reducer.speech_already_started();
        Ok(reducer)
    }
}

/// The speech section as Core holds it: each value as a synthesizer's setting
/// takes it, but a number beyond what one can take, which is left out with a
/// warning, so that the synthesizer keeps its own value.
#[must_use]
pub fn speech_settings(section: &SpeechConfig) -> SpeechSettings {
    let value = |synth: &str, id: &str, value: &ConfigValue| match value {
        ConfigValue::Integer(number) => {
            let taken = i32::try_from(*number).ok().map(SettingValue::Number);
            if taken.is_none() {
                verbatim_log::warning!(
                    Category::Speech,
                    synth,
                    setting = id,
                    number,
                    "a saved number is out of range; the synthesizer keeps its own value"
                );
            }
            taken
        }
        ConfigValue::Text(option) => Some(SettingValue::Choice(option.clone())),
        ConfigValue::Flag(flag) => Some(SettingValue::Toggle(*flag)),
    };
    let own = section.synth_settings.iter().map(|(synth, settings)| {
        let taken = settings
            .iter()
            .filter_map(|(id, written)| Some((SettingId::new(id), value(synth, id, written)?)));
        (SynthId::new(synth), taken.collect())
    });
    SpeechSettings {
        chosen: section.synthesizer.as_ref().map(SynthId::new),
        synths: own.collect(),
        drop_stale_focus_speech: section.drop_stale_focus_speech,
    }
}

/// The manual-reset event the end-to-end harness made before the launch,
/// which Core sets once it is ready: read by Core's start, and named in
/// Core's recorded `ready` call, which the replay makes where the shell
/// does.
pub const READY_EVENT: &str = "VERBATIM_READY_EVENT";

/// The name of the ready event `value`, [`READY_EVENT`]'s, gives: none when
/// it is unset.
///
/// # Errors
///
/// A value that names no event, a harness's mistake.
pub fn ready_name(value: Option<&Utf16>) -> Result<Option<String>, BadReadyName> {
    let Some(value) = value else {
        return Ok(None);
    };
    match String::from_utf16(value.units()) {
        Ok(name) if name.is_empty() => Err(BadReadyName::Empty),
        Ok(name) => Ok(Some(name)),
        Err(std::string::FromUtf16Error { .. }) => Err(BadReadyName::NotUnicode),
    }
}

/// Why a value of [`READY_EVENT`] names no event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadReadyName {
    /// It is empty.
    Empty,
    /// It is not Unicode.
    NotUnicode,
}

/// The settings `read` from the folder `root` holds: the defaults with the
/// error for a file that could not be read or parsed.
#[must_use]
pub fn settings_of(root: &Path, read: io::Result<Vec<u8>>) -> (Settings, Option<ConfigError>) {
    match ConfigStore::from_read(root, read) {
        Ok(store) => (store.settings().clone(), None),
        Err(error) => (Settings::default(), Some(error)),
    }
}

/// What the keyboard hook is started with, read from the settings at start.
#[derive(Debug)]
pub struct KeysStart {
    config: DecisionConfig,
    tables: Tables,
}

impl KeysStart {
    /// The hook as `settings` configure it: the Verbatim modifier keys,
    /// NVDA's two speech interrupt settings and the keyboard layout.
    ///
    /// # Errors
    ///
    /// The error of a gesture name that does not parse, a defect.
    pub fn new(settings: &Settings) -> Result<Self, GestureParseError> {
        let keyboard = &settings.keyboard;
        // The menu's gesture, which the hook swallows, is Core's command's.
        let menu = GestureId::parse(SHOW_GUI)?;
        Ok(Self {
            config: DecisionConfig {
                keys: settings.verbatim_keys,
                interrupt_for_characters: keyboard.speech_interrupt_for_characters,
                interrupt_for_enter: keyboard.speech_interrupt_for_enter,
                ..DecisionConfig::default()
            },
            tables: Tables::for_layout(keyboard.layout, menu),
        })
    }

    /// The decision machine's configuration and the gesture tables.
    #[must_use]
    pub fn into_parts(self) -> (DecisionConfig, Tables) {
        (self.config, self.tables)
    }
}

/// The processes the end-to-end harness named for Verbatim to ignore
/// entirely, each held open from Core's start, so that its pid names that
/// process and no other for as long as Core runs: Windows never gives a
/// process's id to another while a handle to it is open. The live shell
/// and the replay both hold them through Core's recorded process calls, so
/// the replay holds exactly the processes live held, and the set decides
/// the reducer's input for a program's opening alike.
/// A root part writes it with each process by its recording id.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ignored<P> {
    held: Vec<(Pid, P)>,
}

impl<P> Ignored<P> {
    /// No process ignored.
    #[must_use]
    pub const fn none() -> Self {
        Self { held: Vec::new() }
    }

    /// Holds each process `pids` names that runs now, through `api`; one
    /// that cannot be opened, or that has exited, is left out, as it can
    /// raise no event. A process whose exit cannot be read is held, and
    /// judged at each read, as the one rule for "ended" holds it.
    ///
    /// # Errors
    ///
    /// The miss of a call the replay's recording does not answer.
    pub fn hold<A: ProcessApi<Process = P> + Witnessed>(
        api: &mut A,
        pids: &[Pid],
    ) -> Result<Self, A::Miss> {
        let mut held: Vec<(Pid, P)> = Vec::new();
        for pid in pids {
            if held.iter().any(|(known, _)| known == pid) {
                continue;
            }
            let Ok(process) = api.open(pid)? else {
                continue;
            };
            // One whose exit cannot be read stays held.
            if api.has_exited(&process)? != Ok(true) {
                held.push((*pid, process));
            }
        }
        Ok(Self { held })
    }

    /// Whether `pid` names an ignored process.
    #[must_use]
    pub fn contains(&self, pid: Pid) -> bool {
        self.held.iter().any(|(held, _)| *held == pid)
    }

    /// Opens the program `run` for its outpost over `windows`, unless it is
    /// ignored, which is never opened.
    ///
    /// # Errors
    ///
    /// A read's miss, a replay's alone.
    pub fn open_run<W: Windows>(
        &self,
        windows: &mut W,
        run: ProcessRun,
    ) -> Result<RunOpened, W::Miss> {
        if self.contains(run.pid) {
            Ok(RunOpened::Ignored)
        } else {
            windows.open_run(run)
        }
    }

    /// The ignored pids, in the order they were held.
    #[must_use]
    pub fn pids(&self) -> Vec<Pid> {
        self.held.iter().map(|(pid, _)| *pid).collect()
    }
}

/// The processes Core's `start` read the harness's variable as naming.
///
/// # Errors
///
/// A value that is not a list of pids, a harness's mistake, which refuses
/// Core's start.
pub fn ignored_pids<C>(start: &CoreStart<C>) -> Result<Vec<Pid>, BadPids> {
    match start.variable(IGNORE_PIDS_ENV) {
        Some(list) => parse_pids(&list.lossy()),
        None => Ok(Vec::new()),
    }
}

#[cfg(test)]
mod tests {
    use verbatim_windows_calls::utf16::Utf16;

    use super::{BadReadyName, ready_name, settings_of, speech_settings};
    use verbatim_model::synth::{SettingId, SettingValue, SpeechSettings, SynthId};

    /// The speech section of the settings file `text`, as Core holds it.
    fn section(text: &str) -> SpeechSettings {
        let root = std::path::Path::new("root");
        let (settings, wrong) = settings_of(root, Ok(text.as_bytes().to_vec()));
        assert!(wrong.is_none(), "{wrong:?}");
        speech_settings(&settings.speech)
    }

    /// The reducer Core starts with asks for the synthesizers of the settings
    /// it was handed, and takes speech as started, so that its readiness
    /// waits for no answer that today's pipeline never gives.
    #[test]
    fn cores_reducer_asks_by_the_settings_it_was_handed() {
        use verbatim_core_rewrite::{Decision, Effect, Input, Integrity};
        use verbatim_model::synth::RunningSynth;
        use verbatim_protocol::peer::{ProcessRun, Time};
        let speech = SpeechSettings {
            chosen: Some(SynthId::new("onecore")),
            ..SpeechSettings::default()
        };
        let reducing = super::Reducing {
            settings: verbatim_model::ReaderSettings::default(),
            speech,
            own: ProcessRun {
                pid: verbatim_model::Pid::of::<4>(),
                created: 1,
            },
            own_integrity: Integrity::Unreadable,
            announcement: None,
            recording: None,
        };
        let generation = std::num::NonZeroU32::MIN;
        let Ok(mut reducer) =
            crate::serve::tests::started(|mut turn| reducing.reducer(&mut turn, generation));
        let now = Time(u64::MAX / 2);
        let effects = reducer.step(Input::Time, now);
        let Some(Effect::ApplySpeech {
            request,
            synthesizers,
        }) = effects.first()
        else {
            panic!("{effects:?}");
        };
        let asked = synthesizers.iter().map(|one| one.synthesizer.0.as_str());
        assert_eq!(asked.collect::<Vec<_>>(), ["onecore", "espeak"]);
        let answer = Input::SpeechApplied {
            request: *request,
            running: RunningSynth {
                synthesizer: SynthId::new("espeak"),
                settings: Vec::new(),
                values: Vec::new(),
            },
        };
        let effects = reducer.step(answer, now);
        assert!(
            matches!(effects.first(), Some(Effect::Log(None, Decision::Late(late))) if late == request),
            "{effects:?}"
        );
    }

    /// Each value of a synthesizer's section is taken as its kind, whether
    /// or not Verbatim has the synthesizer, and a file with no section, or
    /// without the key, drops stale focus speech.
    #[test]
    fn the_speech_section_is_taken_as_it_is_written() {
        assert_eq!(section(""), SpeechSettings::default());
        assert!(SpeechSettings::default().drop_stale_focus_speech);
        let taken = section(
            "[speech]\nsynthesizer = \"absent\"\ndrop_stale_focus_speech = false\n\
             [speech.synth_settings.absent]\nrate = 40\nrate_boost = true\nvariant = \"max\"\n",
        );
        let own = [
            (SettingId::new("rate"), SettingValue::Number(40)),
            (SettingId::new("rate_boost"), SettingValue::Toggle(true)),
            (
                SettingId::new("variant"),
                SettingValue::Choice("max".to_owned()),
            ),
        ];
        let expected = SpeechSettings {
            chosen: Some(SynthId::new("absent")),
            synths: [(SynthId::new("absent"), own.into())].into(),
            drop_stale_focus_speech: false,
        };
        assert_eq!(taken, expected);
    }

    /// A number the settings file holds beyond what a synthesizer's setting
    /// takes is left out, so that the synthesizer keeps its own value; the
    /// others are taken.
    #[test]
    fn a_saved_number_out_of_range_is_left_out() {
        let taken =
            section("[speech.synth_settings.espeak]\npitch = 2147483648\nrate = -2147483648\n");
        let own = [(SettingId::new("rate"), SettingValue::Number(i32::MIN))];
        assert_eq!(taken.synths, [(SynthId::new("espeak"), own.into())].into());
    }

    /// A ready event is named by text alone: an empty value, and one that is
    /// not Unicode, name none, live and replayed.
    #[test]
    fn a_ready_name_that_is_no_text_names_none() {
        assert_eq!(ready_name(None), Ok(None));
        assert_eq!(
            ready_name(Some(&Utf16::from("ready-1"))),
            Ok(Some("ready-1".to_owned()))
        );
        assert_eq!(ready_name(Some(&Utf16::from(""))), Err(BadReadyName::Empty));
        assert_eq!(
            ready_name(Some(&Utf16::new(vec![0x72, 0xD800]))),
            Err(BadReadyName::NotUnicode)
        );
    }
}
