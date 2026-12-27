//! What Core's shell starts from, shared by the live shell and the replay
//! of its recordings, so that the two cannot differ: the reducer's start, the
//! keyboard hook's start from the settings, and the processes to ignore,
//! held.

use std::num::NonZeroU32;

#[cfg(doc)]
use verbatim_config::{ConfigValue, Loaded};
use verbatim_config::{FileRead, Settings};
use verbatim_core_rewrite::commands::hook_gestures;
use verbatim_core_rewrite::{Integrity, Reducer, ReducerStart};
use verbatim_input::{DecisionConfig, HookTable, ToHook};
use verbatim_log::Category;
use verbatim_model::pids::{BadPids, IGNORE_PIDS_ENV, parse_pids};
use verbatim_model::{Message, Pid};
use verbatim_protocol::peer::{ProcessRun, Time};
use verbatim_windows_calls::api::{Hands, ProcessApi, Turn, Turns, Witnessed};
use verbatim_windows_calls::utf16::Utf16;

use crate::act::{Act, Acted};
use crate::{RunOpened, Windows};
use verbatim_windows_calls::start::CoreStart;

/// What Core's reducer starts from but for the settings file, which live and
/// replay each parse from the read in Core's `Start` ([`Loaded::of`]): Core's
/// own process and integrity level, and the recording's announcement. It is a
/// hand-off like any other, written in a `send` line by the thread that
/// builds Core's start and named by Core's thread's `take` before the
/// reducer's first step, which the replay reads back.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct Reducing {
    /// Core's own process, whose outpost the reducer opens.
    pub own: ProcessRun,
    /// Core's own integrity level, read once at its start, against which
    /// the hook's view holds keys.
    pub own_integrity: Integrity,
    /// The build of the Windows Core runs on, read once at its start: none when
    /// it could not be read.
    pub windows: Option<u32>,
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
    /// Core's reducer of `generation` over the settings file `settings`, started
    /// in `turn`, the turn that took this, with the recording's announcement
    /// owed.
    ///
    /// # Errors
    ///
    /// A replayed turn holds no time.
    pub fn reducer<T: Turns>(
        self,
        turn: &mut Turn<'_, T>,
        generation: NonZeroU32,
        settings: Settings,
    ) -> Result<Reducer, T::Miss> {
        let Self {
            own,
            own_integrity,
            windows,
            announcement,
            recording: _,
        } = self;
        let now = Time(turn.next_time()?);
        let start = ReducerStart {
            settings,
            own,
            own_integrity,
            windows,
            generation,
            announcement,
        };
        Ok(Reducer::new(now, start))
    }
}

/// Warns of each number of the settings file beyond its setting's range, which
/// is read as the nearer end of it ([`Settings::out_of_range`]), and of each
/// beyond what a synthesizer's setting can take, which Core leaves out
/// ([`ConfigValue::taken`]), so that the synthesizer keeps its own value; and of
/// a file that turns every Verbatim key off.
pub fn warn_of_values(read: &FileRead) {
    let FileRead {
        settings,
        no_verbatim_key,
    } = read;
    if *no_verbatim_key {
        verbatim_log::warning!(
            Category::Processes,
            "the settings file turns every Verbatim key off; the keyboard layout's default ones are used"
        );
    }
    for number in settings.out_of_range() {
        verbatim_log::warning!(
            Category::Processes,
            setting = number.setting.as_str(),
            written = number.written,
            used = number.used,
            "a number in the settings file is out of range"
        );
    }
    for (synth, settings) in &settings.speech.synth_settings {
        for (id, value) in settings {
            if value.taken().is_none() {
                verbatim_log::warning!(
                    Category::Speech,
                    synth,
                    setting = id,
                    ?value,
                    "a saved number is out of range; the synthesizer keeps its own value"
                );
            }
        }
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

/// What the keyboard hook is started with, read from the settings at start.
#[derive(Debug)]
pub struct KeysStart {
    config: DecisionConfig,
    table: HookTable,
}

impl KeysStart {
    /// The hook as `settings` configure it: the Verbatim modifier keys, NVDA's
    /// two speech interrupt settings and its multi-press time; and its first table, of
    /// every command Core has, by the settings' keyboard layout.
    #[must_use]
    pub fn new(settings: &Settings) -> Self {
        let keyboard = &settings.keyboard;
        Self {
            config: DecisionConfig {
                keys: settings.verbatim_keys.keys.in_layout(keyboard.layout),
                share_modifier: settings.verbatim_keys.share_modifier,
                interrupt_for_characters: keyboard.speech_interrupt_for_characters,
                interrupt_for_enter: keyboard.speech_interrupt_for_enter,
                multi_press_timeout: keyboard.multi_press_timeout(),
            },
            table: HookTable::first(hook_gestures(settings)),
        }
    }

    /// The decision machine's configuration and the first table, whose line it
    /// writes by `by` first: there is no other way to either, so no hook is
    /// installed with a table the recording lacks.
    pub fn tell(self, by: &impl Hands) -> (DecisionConfig, HookTable) {
        // Its line is all that is made of it here: the hook is not there yet.
        let _: Acted = Act::Hook(ToHook::HookTable(self.table.clone())).told(by);
        (self.config, self.table)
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

    use super::{BadReadyName, ready_name, warn_of_values};
    use verbatim_config::{FileRead, Loaded};
    use verbatim_core_rewrite::{Effect, Input, Integrity};
    use verbatim_model::synth::{SettingId, SettingValue, SynthId, SynthRequest, Wanted};
    use verbatim_protocol::peer::{ProcessRun, Time};
    use verbatim_protocol::speech::SpeechAsk;

    /// What the file `text` reads as.
    fn file(text: &str) -> FileRead {
        let read = Ok(text.as_bytes().to_vec());
        match Loaded::of(std::path::Path::new("root"), read) {
            Loaded::File(read) => read,
            other => panic!("{other:?}"),
        }
    }

    /// The synthesizers Core's reducer asks for first, started with the file
    /// `text`.
    fn asked(text: &str) -> Vec<Wanted> {
        let reducing = super::Reducing {
            own: ProcessRun {
                pid: verbatim_model::Pid::of::<4>(),
                created: 1,
            },
            own_integrity: Integrity::Unreadable,
            windows: Some(26100),
            announcement: None,
            recording: None,
        };
        let generation = std::num::NonZeroU32::MIN;
        let settings = file(text).settings;
        let Ok(mut reducer) = crate::serve::tests::started(|mut turn| {
            reducing.reducer(&mut turn, generation, settings)
        });
        assert_eq!(reducer.windows(), Some(26100));
        let mut effects = reducer.step(Input::Time, Time(u64::MAX / 2)).into_effects();
        let Effect::Speech(SpeechAsk::ApplySpeech { asked, .. }) = effects.remove(0) else {
            panic!("{effects:?}");
        };
        let SynthRequest {
            first,
            mut fallbacks,
            ..
        } = asked;
        fallbacks.insert(0, first);
        fallbacks
    }

    /// The reducer Core starts with knows the Windows it runs on, and asks for
    /// the synthesizers of the settings file it was started with, each value
    /// taken as its kind, whether or not Verbatim has the synthesizer.
    #[test]
    fn cores_reducer_asks_by_the_file_it_was_started_with() {
        let taken = asked(
            "[speech]\nsynthesizer = \"absent\"\n\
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
        let first = Wanted {
            synthesizer: SynthId::new("absent"),
            settings: own.into_iter().collect(),
        };
        assert_eq!(taken.first(), Some(&first));
        let named = taken.iter().map(|one| one.synthesizer.0.as_str());
        assert_eq!(named.collect::<Vec<_>>(), ["absent", "espeak", "onecore"]);
        assert!(file("").settings.speech.drop_stale_focus_speech);
    }

    /// A number the settings file holds beyond what a synthesizer's setting
    /// takes is left out, with one warning, so that the synthesizer keeps its
    /// own value; the others are taken.
    #[test]
    fn a_saved_number_out_of_range_is_left_out() {
        let text = "[speech.synth_settings.espeak]\npitch = 2147483648\nrate = -2147483648\n";
        let taken = asked(text);
        let own = [(SettingId::new("rate"), SettingValue::Number(i32::MIN))];
        let espeak = taken.first().map(|one| one.settings.clone());
        assert_eq!(espeak, Some(own.into_iter().collect()));
        let ((), log) = verbatim_test_log::logged(|| warn_of_values(&file(text)));
        assert_eq!(log.len(), 1, "{log:?}");
    }

    /// A file that turns every Verbatim key off, a missing one counted as the
    /// layout has it, is warned of once; one that leaves any is not.
    #[test]
    fn a_file_with_no_verbatim_key_is_warned_of() {
        for (keys, warned) in [
            (
                "caps_lock = false\ninsert = false\nnumpad_insert = false\n",
                1,
            ),
            ("insert = false\nnumpad_insert = false\n", 1),
            ("caps_lock = false\n", 0),
            ("", 0),
        ] {
            let read = file(&format!("[verbatim_keys]\n{keys}"));
            let ((), log) = verbatim_test_log::logged(|| warn_of_values(&read));
            assert_eq!(log.len(), warned, "{keys}: {log:?}");
        }
    }

    /// Each number of a section beyond its range is warned of by its key, and
    /// the file's other settings are read.
    #[test]
    fn a_number_out_of_range_is_warned_of_by_its_setting() {
        let text = "[speech.spelling.onecore]\ncapital_pitch_change = -101\n\
                    say_cap_for_capitals = true\n\
                    [audio]\nsound_volume = 300\nawake_seconds = 3601\n\
                    white_noise_volume = 101\n[reader]\n\
                    terminal_full_lines = 0\nfollow_caret = false\n";
        let read = file(text);
        let ((), log) = verbatim_test_log::logged(|| warn_of_values(&read));
        let settings = read.settings;
        assert!(!settings.reader.follow_caret);
        let fields = log.iter().map(|line| format!("{line:?}"));
        let fields: Vec<_> = fields.collect();
        assert_eq!(fields.len(), 5, "{fields:?}");
        let spelling = settings.speech.spelling_of("onecore");
        assert_eq!(spelling.capital_pitch_change.get(), -100);
        assert!(spelling.say_cap_for_capitals && spelling.use_spelling_functionality);
        assert!(
            fields[0].contains("speech.spelling.onecore.capital_pitch_change"),
            "{fields:?}"
        );
        assert_eq!(settings.audio.player.awake_seconds.get(), 3_600);
        assert!(fields[1].contains("audio.sound_volume"), "{fields:?}");
        assert!(fields[2].contains("audio.awake_seconds"), "{fields:?}");
        assert!(fields[3].contains("audio.white_noise_volume"), "{fields:?}");
        assert!(
            fields[4].contains("reader.terminal_full_lines"),
            "{fields:?}"
        );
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
