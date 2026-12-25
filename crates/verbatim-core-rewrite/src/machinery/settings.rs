//! Settings: each key a type, the profiles, and the stack every read goes
//! through, derived when it is read and never stored (NVDA's
//! `config.conf`, `config/__init__.py` 1178 to 1240 for a read and 1355 to
//! 1446 for a write).
//!
//! The stack is, newest first: the profile the user chose, say-all's
//! trigger's, then each application profile named by the committed focus
//! ancestry, the focus's program first, then the base. A key no layer sets has
//! NVDA's default.

use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

use verbatim_model::FormatSet;
use verbatim_model::synth::{SpeechSettings, SynthId, Wanted, ids};
use verbatim_model::{ReaderSettings, SayAllUnit, TerminalLines, TypingEcho};
pub(crate) use verbatim_protocol::peer::{AppName, Executable};

use super::commands::{Pressed, SayAllAtPress, SkimReading};
use super::cx::Cx;
use super::focus::Focus;
use crate::core::NotSend;
use crate::features::Features;

/// A setting's key, declared once by `settings!`.
pub trait Setting {
    /// Its value.
    type Value: Copy + PartialEq + fmt::Debug + Send + 'static;
    /// NVDA's default, which a key no layer sets has.
    fn default() -> Self::Value;
    /// Its value in `profile`, if that sets it.
    fn of(profile: &Profile) -> Option<Self::Value>;
    /// Its place in `profile`, to write.
    fn slot(profile: &mut Profile) -> &mut Option<Self::Value>;
}

/// Declares each key as a type with its value and default, and
/// [`Profile`], which holds one optional value for each.
macro_rules! settings {
    ($( $(#[$doc:meta])* $key:ident, $field:ident: $ty:ty = $default:expr; )*) => {
        $(
            $(#[$doc])*
            #[derive(Debug)]
            pub enum $key {}

            impl Setting for $key {
                type Value = $ty;
                fn default() -> $ty {
                    $default
                }
                fn of(profile: &Profile) -> Option<$ty> {
                    profile.$field
                }
                fn slot(profile: &mut Profile) -> &mut Option<$ty> {
                    &mut profile.$field
                }
            }
        )*

        /// One profile's values: each key it sets, and `None` for each it
        /// leaves to the layers under it.
        #[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
        pub struct Profile {
            $( $field: Option<$ty>, )*
        }
    };
}

settings! {
    /// Speak typed characters (`keyboard.speakTypedCharacters`).
    SpeakTypedCharacters, speak_typed_characters: TypingEcho =
        ReaderSettings::default().speak_typed_characters;
    /// Speak typed words (`keyboard.speakTypedWords`).
    SpeakTypedWords, speak_typed_words: TypingEcho = ReaderSettings::default().speak_typed_words;
    /// The review cursor follows the caret (`reviewCursor.followCaret`).
    FollowCaret, follow_caret: bool = ReaderSettings::default().follow_caret;
    /// The unit say-all reads by.
    SayAllBy, say_all_unit: SayAllUnit = ReaderSettings::default().say_all_unit;
    /// Keep the display on while say-all reads.
    KeepDisplayOn, keep_display_on: bool = ReaderSettings::default().keep_display_on;
    /// Speak passwords in terminals (`terminals.speakPasswords`).
    SpeakTerminalPasswords, speak_terminal_passwords: bool =
        ReaderSettings::default().speak_terminal_passwords;
    /// Speak new output in terminals.
    ReportTerminalOutput, report_terminal_output: bool =
        ReaderSettings::default().report_terminal_output;
    /// Lines of terminal output spoken in full.
    TerminalFullLines, terminal_full_lines: TerminalLines =
        ReaderSettings::default().terminal_full_lines;
    /// The last lines of terminal output spoken.
    TerminalLastLines, terminal_last_lines: TerminalLines =
        ReaderSettings::default().terminal_last_lines;
    /// Report progress bars in background windows
    /// (`presentation.progressBarUpdates.reportBackgroundProgressBars`).
    ReportBackgroundProgressBars, report_background_progress_bars: bool =
        ReaderSettings::default().report_background_progress_bars;
    /// How long after a command its next press counts as pressed again
    /// (`keyboard.multiPressTimeout`, `config/configSpec.py` 214: 500 ms).
    MultiPressTimeout, multi_press_timeout: Duration = Duration::from_millis(500);
    /// Whether say-all goes on after a command that moves the caret
    /// (`keyboard.allowSkimReadingInSayAll`, `config/configSpec.py` 211: off).
    AllowSkimReadingInSayAll, allow_skim_reading: SkimReading = SkimReading::Off;
    /// The formatting read of a text that is spoken (`documentFormatting`).
    // TODO(port): the theme's own choice (`Theme::reported`), with the text
    // phase's settings of formatting.
    ReportFormats, report_formats: FormatSet = FormatSet::BY_DEFAULT;
}

impl Profile {
    /// The base: the settings file's fields. A key the file has no field
    /// for is left to its default.
    fn base(file: &ReaderSettings) -> Self {
        // Named whole, so a field the file gains is not forgotten here.
        let ReaderSettings {
            speak_typed_characters,
            speak_typed_words,
            follow_caret,
            say_all_unit,
            keep_display_on,
            speak_terminal_passwords,
            report_terminal_output,
            terminal_full_lines,
            terminal_last_lines,
            report_background_progress_bars,
        } = *file;
        Self {
            speak_typed_characters: Some(speak_typed_characters),
            speak_typed_words: Some(speak_typed_words),
            follow_caret: Some(follow_caret),
            say_all_unit: Some(say_all_unit),
            keep_display_on: Some(keep_display_on),
            speak_terminal_passwords: Some(speak_terminal_passwords),
            report_terminal_output: Some(report_terminal_output),
            terminal_full_lines: Some(terminal_full_lines),
            terminal_last_lines: Some(terminal_last_lines),
            report_background_progress_bars: Some(report_background_progress_bars),
            multi_press_timeout: None,
            allow_skim_reading: None,
            report_formats: None,
        }
    }

    /// The same profile, setting `S` to `value`.
    #[must_use]
    pub fn with<S: Setting>(mut self, value: S::Value) -> Self {
        *S::slot(&mut self) = Some(value);
        self
    }
}

/// A profile's name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub struct ProfileName(String);

impl ProfileName {
    /// The profile named `name`.
    #[must_use]
    pub const fn new(name: String) -> Self {
        Self(name)
    }

    /// The name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The executable that hosts Verbatim's own windows, `verbatim.exe`, in
/// which `verbatim-gui` runs. NVDA's is `nvda`
/// (`appModuleHandler.py` 150 to 153).
const VERBATIM: &str = "verbatim";

/// Whether a program's name, as an application profile's trigger names it
/// (NVDA's `appName`, `appModuleHandler.py` 158 to 176, read with its key by
/// the reader that names it), is Verbatim's own. A name not read enters no
/// trigger.
fn is_verbatim(name: &AppName) -> bool {
    matches!(name, AppName::Read(name) if name.as_str() == VERBATIM)
}

/// The profile stack as derived at one moment: the names of the layers
/// over the base, newest first, each once. What the speech process is
/// sent, which reads its own values through the same profiles.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Stack(Vec<ProfileName>);

impl Stack {
    /// The stack of `names`, newest first.
    #[must_use]
    pub const fn new(names: Vec<ProfileName>) -> Self {
        Self(names)
    }

    /// The layers' names, newest first.
    #[must_use]
    pub fn names(&self) -> &[ProfileName] {
        &self.0
    }
}

/// Which application names the stack takes, written only by the focus
/// commit (`appModuleHandler.py` 418 to 428 and 448 to 452, where NVDA
/// suspends its triggers while its own settings windows are shown).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Hold {
    /// The committed focus ancestry's.
    #[default]
    FromAncestry,
    /// The committed focus is in Verbatim's own program: those of the last
    /// ancestry outside it, focus first, and whether say-all read then.
    Held { names: Vec<AppName>, say_all: bool },
}

/// The settings: the base, the profiles with their triggers, the user's
/// choice and the hold, which only `Core::setting` reads; and speech's, which
/// no profile changes yet.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct Settings {
    /// The settings file's values, under every profile.
    base: Profile,
    /// Every profile, with its name.
    profiles: Profiles,
    /// Each program name's profile, one per name, as NVDA's one profile
    /// per trigger.
    apps: BTreeMap<Executable, Key>,
    /// Say-all's profile.
    say_all: Option<Key>,
    /// The profile the user chose.
    chosen: Option<Key>,
    /// Whether the application names are held.
    hold: Hold,
    /// The settings file's speech section.
    speech: SpeechSettings,
    _not_send: NotSend,
}

use profiles::{Key, Profiles};

/// The profiles, each at a place its [`Key`] names.
mod profiles {
    use super::{Profile, ProfileName};

    /// A profile's place. Only [`Profiles::add`] makes one, and
    /// [`Profiles`] has no way to remove or move a profile, so a key always
    /// names its profile.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
    pub(super) struct Key(usize);

    /// Every profile, in the order added, with its key.
    #[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
    pub(super) struct Profiles {
        held: Vec<(ProfileName, Profile, Key)>,
    }

    impl Profiles {
        /// Adds `name` with `values`, or gives a profile of that name
        /// `values` in its place, and its key.
        #[cfg(test)]
        pub(super) fn add(&mut self, name: ProfileName, values: Profile) -> Key {
            if let Some((_, held, key)) = self.held.iter_mut().find(|(held, ..)| *held == name) {
                *held = values;
                return *key;
            }
            let key = Key(self.held.len());
            self.held.push((name, values, key));
            key
        }

        /// The key of the profile `name`, if one has it.
        #[cfg(test)]
        pub(super) fn find(&self, name: &ProfileName) -> Option<Key> {
            let held = self.held.iter().find(|(held, ..)| held == name);
            held.map(|(.., key)| *key)
        }

        /// The profile `key` names, with its name.
        #[expect(
            clippy::indexing_slicing,
            reason = "only `add` makes a key, as it pushes, and nothing else can make one or shrink the list"
        )]
        pub(super) fn get(&self, Key(at): Key) -> (&ProfileName, &Profile) {
            let (name, values, _) = &self.held[at];
            (name, values)
        }

        /// The profile `key` names, to write.
        #[expect(
            clippy::indexing_slicing,
            reason = "only `add` makes a key, as it pushes, and nothing else can make one or shrink the list"
        )]
        pub(super) fn get_mut(&mut self, Key(at): Key) -> &mut Profile {
            &mut self.held[at].1
        }

        /// Every profile, with its name, for a test.
        #[cfg(test)]
        pub(super) fn iter(&self) -> impl Iterator<Item = (&ProfileName, &Profile)> {
            self.held.iter().map(|(name, values, _)| (name, values))
        }
    }
}

/// What enters a layer of the stack.
#[derive(Clone, Copy, Debug)]
enum Enters<'a> {
    /// The user's choice.
    Chosen,
    /// Say-all.
    SayAll,
    /// A program's name.
    App(&'a Executable),
}

/// A trigger for a profile, as the test or the future settings file gives
/// it.
#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Trigger {
    /// A program's name (NVDA's `app:` trigger).
    App(Executable),
    /// Say-all (NVDA's `sayAll` trigger).
    SayAll,
}

/// A profile name no profile has.
#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NoProfile(pub(crate) ProfileName);

impl Settings {
    /// The settings file's values, with no profile.
    pub(crate) fn new(file: &ReaderSettings, speech: SpeechSettings) -> Self {
        Self {
            base: Profile::base(file),
            profiles: Profiles::default(),
            apps: BTreeMap::new(),
            say_all: None,
            chosen: None,
            hold: Hold::FromAncestry,
            speech,
            _not_send: NotSend::default(),
        }
    }

    /// The synthesizer the user chose, or eSpeak NG.
    pub(crate) fn first_synthesizer(&self) -> SynthId {
        let chosen = self.speech.chosen.clone();
        chosen.unwrap_or_else(|| SynthId::new(ids::ESPEAK))
    }

    /// The synthesizers to try, in order: the first, eSpeak NG and Windows
    /// `OneCore`, each once with its own settings.
    pub(crate) fn synthesizers(&self) -> Vec<Wanted> {
        let first = self.first_synthesizer();
        let others = [ids::ESPEAK, ids::ONECORE].map(SynthId::new);
        let others = others.into_iter().filter(|id| *id != first);
        let mut tried: Vec<SynthId> = others.collect();
        tried.insert(0, first);
        let wanted = tried.into_iter().map(|synthesizer| {
            let own = self.speech.synths.get(&synthesizer).into_iter().flatten();
            Wanted {
                settings: own.map(|(id, value)| (id.clone(), value.clone())).collect(),
                synthesizer,
            }
        });
        wanted.collect()
    }

    /// Whether a focus's announcement is dropped once the focus has left it.
    pub(crate) const fn drops_stale_speech(&self) -> bool {
        self.speech.drop_stale_focus_speech
    }

    /// Adds the profile `name` with `values`, entered by each of
    /// `triggers`, each of which it takes from any profile that had it, as
    /// NVDA's one profile per trigger.
    #[cfg(test)]
    pub(crate) fn add(&mut self, name: ProfileName, values: Profile, triggers: Vec<Trigger>) {
        // A profile added again keeps its key, so its triggers and the
        // choice.
        let key = self.profiles.add(name, values);
        for trigger in triggers {
            match trigger {
                Trigger::App(app) => {
                    self.apps.insert(app, key);
                }
                Trigger::SayAll => self.say_all = Some(key),
            }
        }
    }

    /// The user chooses `name`, or none, in place of any choice before.
    ///
    /// # Errors
    ///
    /// If no profile has the name; the choice is then left.
    #[cfg(test)]
    pub(crate) fn choose(&mut self, name: Option<&ProfileName>) -> Result<(), NoProfile> {
        self.chosen = match name {
            None => None,
            Some(name) => {
                let key = self.profiles.find(name);
                Some(key.ok_or_else(|| NoProfile(name.clone()))?)
            }
        };
        Ok(())
    }

    /// What enters each layer over the base, newest first, with repeats:
    /// the choice, say-all when `say_all` reads, then each application name
    /// of `ancestry`, the focus's first, unless the hold holds others.
    fn order<'a>(
        hold: &'a Hold,
        say_all: bool,
        ancestry: impl Iterator<Item = &'a AppName> + 'a,
    ) -> impl Iterator<Item = Enters<'a>> + 'a {
        let (say_all, names): (bool, Box<dyn Iterator<Item = &'a AppName>>) = match hold {
            Hold::FromAncestry => (say_all, Box::new(ancestry)),
            Hold::Held { names, say_all } => (*say_all, Box::new(names.iter())),
        };
        let apps = names.filter_map(|name| match name {
            AppName::Read(app) => Some(Enters::App(app)),
            AppName::NotRead => None,
        });
        let said = say_all.then_some(Enters::SayAll);
        std::iter::once(Enters::Chosen).chain(said).chain(apps)
    }

    /// The profile `enters` enters, if any.
    fn key(&self, enters: Enters<'_>) -> Option<Key> {
        match enters {
            Enters::Chosen => self.chosen,
            Enters::SayAll => self.say_all,
            Enters::App(app) => self.apps.get(app).copied(),
        }
    }

    /// The layers' keys over the base, newest first, with repeats, in
    /// [`order`](Self::order).
    fn keys<'a>(
        &'a self,
        say_all: bool,
        ancestry: impl Iterator<Item = &'a AppName> + 'a,
    ) -> impl Iterator<Item = Key> + 'a {
        Self::order(&self.hold, say_all, ancestry).filter_map(|enters| self.key(enters))
    }

    /// The layers over the base, newest first, with repeats.
    fn layers<'a>(
        &'a self,
        say_all: bool,
        ancestry: impl Iterator<Item = &'a AppName> + 'a,
    ) -> impl Iterator<Item = (&'a ProfileName, &'a Profile)> + 'a {
        let keys = self.keys(say_all, ancestry);
        keys.map(|key| self.profiles.get(key))
    }

    /// The stack's names, newest first, each once.
    pub(crate) fn stack<'a>(
        &'a self,
        say_all: bool,
        ancestry: impl Iterator<Item = &'a AppName> + 'a,
    ) -> Stack {
        let mut stack: Vec<ProfileName> = Vec::new();
        for (name, _) in self.layers(say_all, ancestry) {
            if !stack.contains(name) {
                stack.push(name.clone());
            }
        }
        Stack(stack)
    }

    /// `S` as the stack gives it, newest first, then the base, then its
    /// default.
    pub(crate) fn get<'a, S: Setting>(
        &'a self,
        say_all: bool,
        ancestry: impl Iterator<Item = &'a AppName> + 'a,
    ) -> S::Value {
        let mut layers = self.layers(say_all, ancestry);
        let set = layers.find_map(|(_, profile)| S::of(profile));
        set.or_else(|| S::of(&self.base)).unwrap_or_else(S::default)
    }

    /// Writes `value` into the stack's newest layer, or the base when there
    /// is none.
    pub(crate) fn write<'a, S: Setting>(
        &mut self,
        say_all: bool,
        ancestry: impl Iterator<Item = &'a AppName>,
        value: S::Value,
    ) {
        // The names as borrowed for this read only, not for `'a`, so that the
        // profiles can be written after it.
        #[expect(clippy::map_identity, reason = "the map shortens the borrow")]
        let top = self.keys(say_all, ancestry.map(|name| name)).next();
        let profile = match top {
            Some(key) => self.profiles.get_mut(key),
            None => &mut self.base,
        };
        *S::slot(profile) = Some(value);
    }

    /// The focus commit moved the focus from an ancestry whose names were
    /// `before`, when one was committed, to one whose focus's program is
    /// `focus`, with say-all as `say_all`: the hold begins as the focus
    /// enters Verbatim's own program from outside it, and ends as it
    /// leaves.
    pub(crate) fn committed(
        &mut self,
        before: Option<Vec<AppName>>,
        focus: &AppName,
        say_all: bool,
    ) {
        self.hold = match (std::mem::take(&mut self.hold), before) {
            _ if !is_verbatim(focus) => Hold::FromAncestry,
            (held @ Hold::Held { .. }, _) => held,
            (Hold::FromAncestry, Some(names))
                if names.first().is_some_and(|it| !is_verbatim(it)) =>
            {
                Hold::Held { names, say_all }
            }
            // A first focus inside it, with none outside before: the ancestry.
            (Hold::FromAncestry, _) => Hold::FromAncestry,
        };
    }

    /// The hold, for a test.
    #[cfg(test)]
    pub(crate) const fn hold(&self) -> &Hold {
        &self.hold
    }

    /// The base and every profile, for a test.
    #[cfg(test)]
    pub(crate) fn values(&self) -> (&Profile, BTreeMap<ProfileName, Profile>) {
        let profiles = self.profiles.iter();
        let profiles = profiles.map(|(name, values)| (name.clone(), values.clone()));
        (&self.base, profiles.collect())
    }
}

/// The profile stack of `settings`, by say-all's record in `features` and
/// the focus's ancestry in `focus`: the one rule Core's stack is derived by,
/// at its start and after.
pub(crate) fn stack_of(settings: &Settings, features: &Features, focus: &Focus) -> Stack {
    settings.stack(says_all(features), focus.app_names())
}

/// Whether say-all reads, by its record in `features`, for its trigger.
const fn says_all(features: &Features) -> bool {
    matches!(features.say_all.reads(), SayAllAtPress::Running(_))
}

impl crate::Core {
    /// `S` as the profile stack gives it now, NVDA's `config.conf[...]`.
    /// Read where it is used, never kept.
    #[must_use]
    pub fn setting<S: Setting>(&self) -> S::Value {
        self.settings
            .get::<S>(self.say_all_reads(), self.focus.app_names())
    }

    /// The profile stack now, newest first.
    #[must_use]
    pub fn stack(&self) -> Stack {
        stack_of(&self.settings, &self.features, &self.focus)
    }

    /// Whether say-all reads, for its trigger.
    fn say_all_reads(&self) -> bool {
        says_all(&self.features)
    }

    /// Writes `value` of `S` into the top of the stack, unless the stack
    /// already gives it, as NVDA's `__setitem__` leaves a value it already
    /// reads, so no profile takes a copy of a lower layer's
    /// (`config/__init__.py` 1355 to 1366 and 1442 to 1446).
    pub(crate) fn set_setting<S: Setting>(&mut self, value: S::Value) {
        if self.setting::<S>() == value {
            return;
        }
        let say_all = self.say_all_reads();
        self.settings
            .write::<S>(say_all, self.focus.app_names(), value);
    }

    /// Adds a profile, for a test: no profile is loaded
    /// from the settings file until it holds them.
    #[cfg(test)]
    pub(crate) fn add_profile(
        &mut self,
        name: ProfileName,
        values: Profile,
        triggers: Vec<Trigger>,
    ) {
        self.settings.add(name, values, triggers);
    }

    // TODO(port): the settings dialog's choice, and NVDA's profile
    // activation commands, whose change in turn is told as any is.
    /// The user chooses a profile, or none, for a test.
    ///
    /// # Errors
    ///
    /// If no profile has the name.
    #[cfg(test)]
    pub(crate) fn choose_profile(&mut self, name: Option<&ProfileName>) -> Result<(), NoProfile> {
        self.settings.choose(name)
    }
}

impl Cx {
    /// Writes `value` of `S` into the top of the profile stack, unless the
    /// stack already gives it. Only a command writes, so it takes the
    /// command's press.
    pub fn set_setting<S: Setting>(&mut self, value: S::Value, _press: &Pressed) {
        self.change(move |core| core.set_setting::<S>(value));
    }
}
