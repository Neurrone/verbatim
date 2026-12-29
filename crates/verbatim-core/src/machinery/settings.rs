//! Settings: each key a type, the profiles, and the stack every read goes
//! through, derived when it is read and never stored (NVDA's
//! `config.conf`, `config/__init__.py` 1178 to 1240 for a read and 1355 to
//! 1446 for a write).
//!
//! The stack is, newest first: the profile the user chose, say-all's
//! trigger's, then each application profile named by the committed focus
//! ancestry, the focus's program first, then the base, which is the whole
//! settings file and has a value for every key. A change to the base is saved
//! in the step that makes it ([`ShellAct::Save`]).

use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

#[cfg(test)]
use verbatim_model::FormatAttribute;
use verbatim_model::FormatSet;
use verbatim_model::synth::{SettingId, SettingValue, SynthId, SynthRequest, Wanted, ids};
use verbatim_model::{ReaderSettings, SayAllUnit, TerminalLines, TypingEcho};
pub(crate) use verbatim_protocol::peer::AppName;
use verbatim_rule_types::ProgramName;
use verbatim_settings::Settings as SettingsFile;
use verbatim_settings::dialog::WaitingKeep;
#[cfg(test)]
use verbatim_settings::nvda::{Against, Nvda};

use super::commands::{Pressed, SayAllAtPress, SkimReading, hook_rules};
use super::cx::Cx;
use super::reducer::{Effect, Save, Shared, ShellAct, ToAudio};
use crate::core::NotSend;

mod device;
pub(crate) mod dialog;
pub(crate) mod speech;

/// A setting's key, declared once by `settings!`.
pub trait Setting {
    /// Its value.
    type Value: Copy + PartialEq + fmt::Debug + Send + 'static;
    /// Its value in `profile`, if that sets it.
    fn of(profile: &Profile) -> Option<Self::Value>;
    /// Its place in `profile`, to write.
    fn slot(profile: &mut Profile) -> &mut Option<Self::Value>;
    /// Its value in the base, which has one for every key.
    fn of_base(base: &Base) -> Self::Value;
}

/// A [`Setting`] the settings file has a field for, which alone a command may
/// write: no save would hold another, so such a write does not compile.
pub trait Filed: Setting {
    /// Its place in the file, to write.
    fn slot_of_file(file: &mut SettingsFile) -> &mut Self::Value;
}

/// Declares each key as a type with its value, [`Profile`], which holds one
/// optional value for each, and [`Unfiled`]. The keys of `file` are the
/// settings file's `[reader]` fields, all of them, by the same names, each
/// [`Filed`]; those of
/// `unfiled` are the ones it has no field for yet, each with NVDA's default.
macro_rules! settings {
    (
        file { $( $(#[$doc:meta])* $key:ident, $field:ident: $ty:ty; )* }
        unfiled { $( $(#[$udoc:meta])* $ukey:ident, $ufield:ident: $uty:ty = $default:expr; )* }
    ) => {
        $( settings!(@key [$(#[$doc])*] $key, $field: $ty, [.file().reader]); )*
        $( impl Filed for $key {
            fn slot_of_file(file: &mut SettingsFile) -> &mut $ty {
                &mut file.reader.$field
            }
        } )*
        $( settings!(@key [$(#[$udoc])*] $ukey, $ufield: $uty, [.unfiled()]); )*

        /// One profile's values: each key it sets, and `None` for each it
        /// leaves to the layers under it.
        #[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
        pub struct Profile {
            $( $field: Option<$ty>, )*
            $( $ufield: Option<$uty>, )*
        }

        /// The base's values of the keys the settings file has no field for,
        /// which no save writes.
        #[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
        struct Unfiled {
            $( $ufield: $uty, )*
        }

        impl Default for Unfiled {
            fn default() -> Self {
                Self { $( $ufield: $default, )* }
            }
        }

        // The file's section named whole, so that a field it gains has a key.
        const _: fn(ReaderSettings) = |ReaderSettings { $( $field: _, )* }| ();
    };
    (@key [$(#[$doc:meta])*] $key:ident, $field:ident: $ty:ty, [$($place:tt)+]) => {
        $(#[$doc])*
        #[derive(Debug)]
        pub enum $key {}

        impl Setting for $key {
            type Value = $ty;
            fn of(profile: &Profile) -> Option<$ty> {
                profile.$field
            }
            fn slot(profile: &mut Profile) -> &mut Option<$ty> {
                &mut profile.$field
            }
            fn of_base(base: &Base) -> $ty {
                base $($place)+.$field
            }
        }
    };
}

settings! {
    file {
        /// Speak typed characters (`keyboard.speakTypedCharacters`).
        SpeakTypedCharacters, speak_typed_characters: TypingEcho;
        /// Speak typed words (`keyboard.speakTypedWords`).
        SpeakTypedWords, speak_typed_words: TypingEcho;
        /// The review cursor follows the caret (`reviewCursor.followCaret`).
        FollowCaret, follow_caret: bool;
        /// Describe a character after a pause as the caret moves by one
        /// (`speech.delayedCharacterDescriptions`).
        DelayedCharacterDescriptions, delayed_character_descriptions: bool;
        /// The unit say-all reads by.
        SayAllBy, say_all_unit: SayAllUnit;
        /// Keep the display on while say-all reads.
        KeepDisplayOn, keep_display_on: bool;
        /// Speak passwords in terminals (`terminals.speakPasswords`).
        SpeakTerminalPasswords, speak_terminal_passwords: bool;
        /// Speak new output in terminals.
        ReportTerminalOutput, report_terminal_output: bool;
        /// Lines of terminal output spoken in full.
        TerminalFullLines, terminal_full_lines: TerminalLines;
        /// The last lines of terminal output spoken.
        TerminalLastLines, terminal_last_lines: TerminalLines;
        /// Report progress bars in background windows
        /// (`presentation.progressBarUpdates.reportBackgroundProgressBars`).
        ReportBackgroundProgressBars, report_background_progress_bars: bool;
    }
    unfiled {
        /// Whether say-all goes on after a command that moves the caret
        /// (`keyboard.allowSkimReadingInSayAll`, `config/configSpec.py` 211: off).
        AllowSkimReadingInSayAll, allow_skim_reading: SkimReading = SkimReading::Off;
        /// The formatting read of a text that is spoken (`documentFormatting`).
        // TODO(port): the theme's own choice (`Theme::reported_formats`), with the text
        // phase's settings of formatting.
        ReportFormats, report_formats: FormatSet = FormatSet::BY_DEFAULT;
    }
}

/// Each setting no file holds yet, by its key: how it stands to NVDA's, and
/// whether what it says is on by default. One left out does not compile.
#[cfg(test)]
pub(crate) fn unfiled() -> Vec<(String, Against, bool)> {
    let Unfiled {
        allow_skim_reading,
        report_formats,
    } = Unfiled::default();
    let same = |name| Against::Nvda(Nvda::same(name));
    let skims = matches!(allow_skim_reading, SkimReading::On);
    let mut unfiled = vec![(
        "allow_skim_reading".to_owned(),
        same("keyboard.allowSkimReadingInSayAll"),
        skims,
    )];
    unfiled.extend(FormatAttribute::ALL.map(|attribute| {
        let on = report_formats.contains(attribute);
        (
            format!("report_formats {attribute:?}"),
            format(attribute),
            on,
        )
    }));
    unfiled
}

/// The setting of NVDA's document formatting that has `attribute` read.
#[cfg(test)]
const fn format(attribute: FormatAttribute) -> Against {
    Against::Nvda(Nvda::same(match attribute {
        FormatAttribute::FontName => "documentFormatting.reportFontName",
        FormatAttribute::FontSize => "documentFormatting.reportFontSize",
        FormatAttribute::Color | FormatAttribute::BackgroundColor => {
            "documentFormatting.reportColor"
        }
        FormatAttribute::FontAttributes
        | FormatAttribute::Strikethrough
        | FormatAttribute::UnderlineStyle => "documentFormatting.fontAttributeReporting",
        FormatAttribute::BulletStyle => return Against::Own,
        FormatAttribute::SpellingErrors | FormatAttribute::GrammarErrors => {
            "documentFormatting.reportSpellingErrors2"
        }
        FormatAttribute::Links => "documentFormatting.reportLinks",
        FormatAttribute::Position => "documentFormatting.reportSuperscriptsAndSubscripts",
        FormatAttribute::Indentation => "documentFormatting.reportParagraphIndentation",
        FormatAttribute::Alignment => "documentFormatting.reportAlignment",
        FormatAttribute::LineSpacing => "documentFormatting.reportLineSpacing",
        FormatAttribute::Style => "documentFormatting.reportStyle",
        FormatAttribute::Headings => "documentFormatting.reportHeadings",
        FormatAttribute::Comments => "documentFormatting.reportComments",
        FormatAttribute::Revisions => "documentFormatting.reportRevisions",
        FormatAttribute::Bookmarks => "documentFormatting.reportBookmarks",
        FormatAttribute::Highlight => "documentFormatting.reportHighlight",
        FormatAttribute::Pages => "documentFormatting.reportPage",
        FormatAttribute::LineNumbers => "documentFormatting.reportLineNumber",
        FormatAttribute::Tables => "documentFormatting.reportTables",
        FormatAttribute::LayoutTables => "documentFormatting.includeLayoutTables",
        FormatAttribute::CellBorders => "documentFormatting.reportCellBorders",
        FormatAttribute::Lists => "documentFormatting.reportLists",
        FormatAttribute::Graphics => "documentFormatting.reportGraphics",
    }))
}

pub use base::Base;

/// The base, whose file only [`Shared::replace_file`] changes.
mod base {
    use super::{Effect, SettingsFile, Shared, ShellAct, ToAudio, Unfiled, hook_rules};

    /// The base of the stack: the whole settings file, the sections no key names
    /// among it, kept as they were loaded so that a save writes them back.
    #[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct Base {
        file: SettingsFile,
        unfiled: Unfiled,
    }

    impl Base {
        pub(super) fn new(file: SettingsFile) -> Self {
            Self {
                file,
                unfiled: Unfiled::default(),
            }
        }

        pub(super) const fn file(&self) -> &SettingsFile {
            &self.file
        }

        pub(super) const fn unfiled(&self) -> &Unfiled {
            &self.unfiled
        }

        /// The same base, its file setting `S` to `value`.
        #[cfg(test)]
        #[must_use]
        pub(crate) fn with<S: super::Filed>(mut self, value: S::Value) -> Self {
            *S::slot_of_file(&mut self.file) = value;
            self
        }
    }

    impl Shared {
        /// Puts `file` in the place of the settings file, for a command, speech's
        /// answer and the settings dialog alike: the one way it changes, since no
        /// other code can write the field, and only Core's start makes the settings
        /// whole. The keyboard hook is given the rules it makes, and the audio thread how
        /// long its device is kept awake, where they are others. Saving it is its
        /// caller's.
        pub(in crate::machinery::settings) fn replace_file(&mut self, file: SettingsFile) {
            let in_place = &mut self.core.settings.base.file;
            let rules_before = hook_rules(in_place);
            let awake_before = in_place.audio.player.awake_seconds;
            *in_place = file;
            let rules = hook_rules(in_place);
            let awake = in_place.audio.player.awake_seconds;
            if rules != rules_before {
                self.effects.push(Effect::KeyTable(Box::new(rules)));
            }
            if awake != awake_before {
                self.effects
                    .push(Effect::Act(ShellAct::Audio(ToAudio::KeepAwake(awake))));
            }
        }
    }
}

/// What a write of a setting changes.
#[must_use = "a change to the base is still to be made and saved"]
#[derive(Debug)]
enum Wrote {
    /// The base: the settings file with the change, still to be put in its place
    /// ([`Shared::replace_file`]) and saved.
    Base(Box<SettingsFile>),
    /// A profile, which has it, and which the file holds none of yet, so nothing is saved.
    // TODO(port): saved with the profiles in the file (docs/roadmap/profiles.md).
    Profile,
    /// Nothing: the stack gives the value already.
    Unchanged,
}

impl Profile {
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

/// The name every reader gives Verbatim's own program, whose file is
/// `verbatim-core.exe` (`app_name` in `verbatim_reader_rules::answers::windows`)
/// and in which `verbatim-gui` runs. NVDA's is `nvda`
/// (`appModuleHandler.py` 150 to 153).
const VERBATIM: &str = "verbatim";

/// Whether a program's name, as an application profile's trigger names it
/// (NVDA's `appName`, `appModuleHandler.py` 158 to 176, read with its key by
/// the reader that names it), is Verbatim's own. A name not read enters no
/// trigger.
fn is_verbatim(name: &AppName) -> bool {
    matches!(name, AppName::Read(name) if name.as_str() == VERBATIM)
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
/// choice and the hold, which only `Core::setting` reads.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct Settings {
    /// The settings file, under every profile.
    base: Base,
    /// Every profile, with its name.
    profiles: Profiles,
    /// Each program name's profile, one per name, as NVDA's one profile
    /// per trigger.
    apps: BTreeMap<ProgramName, Key>,
    /// Say-all's profile.
    say_all: Option<Key>,
    /// The profile the user chose.
    chosen: Option<Key>,
    /// Whether the application names are held.
    hold: Hold,
    /// The audio device asked for and not answered yet, if one is.
    device_asked: Option<device::DeviceAsked>,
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
    App(&'a ProgramName),
}

/// A trigger for a profile, as the test or the future settings file gives
/// it.
#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Trigger {
    /// A program's name (NVDA's `app:` trigger).
    App(ProgramName),
    /// Say-all (NVDA's `sayAll` trigger).
    SayAll,
}

/// A profile name no profile has.
#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NoProfile(pub(crate) ProfileName);

impl Settings {
    /// The settings of `file`, with no profile.
    pub(crate) fn new(file: SettingsFile) -> Self {
        Self {
            base: Base::new(file),
            profiles: Profiles::default(),
            apps: BTreeMap::new(),
            say_all: None,
            chosen: None,
            hold: Hold::FromAncestry,
            device_asked: None,
            _not_send: NotSend::default(),
        }
    }

    /// The whole settings file as it is now, the base: what a save writes.
    pub(crate) const fn file(&self) -> &SettingsFile {
        self.base.file()
    }

    /// The synthesizer the user chose, or eSpeak NG.
    pub(crate) fn first_synthesizer(&self) -> SynthId {
        let chosen = self.file().speech.synthesizer.as_ref();
        SynthId::new(chosen.map_or(ids::ESPEAK, String::as_str))
    }

    /// All that Core wants of speech. Listed each once: those of `before`, then the
    /// one the user chose, eSpeak NG and Windows `OneCore`. The one that runs is
    /// `before` them, so that a change of a setting never starts another in its
    /// place, and the one switched to is before that. Each has its own settings of
    /// the file, and the first those of `over` in their place, asked of it or
    /// tried. A number beyond what a setting can take is not named, so that the
    /// synthesizer keeps its own value.
    pub(crate) fn speech_wanted(
        &self,
        before: &[&SynthId],
        over: &[(&SettingId, &SettingValue)],
    ) -> SynthRequest {
        let own = |synthesizer: SynthId, over: &[(&SettingId, &SettingValue)]| {
            let file = self.file().speech.synth_settings.get(&synthesizer.0);
            let mut settings: BTreeMap<_, _> = file
                .into_iter()
                .flatten()
                .filter_map(|(id, value)| Some((SettingId::new(id), value.taken()?)))
                .collect();
            let over = over.iter();
            settings.extend(over.map(|&(id, value)| (id.clone(), value.clone())));
            Wanted {
                synthesizer,
                settings: settings.into_iter().collect(),
            }
        };
        let chosen = self.first_synthesizer();
        let first = before.first().map_or(&chosen, |first| *first).clone();
        let mut others: Vec<SynthId> = Vec::new();
        let before = before.iter().copied().cloned();
        for id in before.chain([chosen]).chain(ids::ALL.map(SynthId::new)) {
            if id != first && !others.contains(&id) {
                others.push(id);
            }
        }
        SynthRequest {
            first: own(first, over),
            fallbacks: others.into_iter().map(|id| own(id, &[])).collect(),
            whole: self.file().speech.whole(),
        }
    }

    /// How soon a press counts with the one before it. The hook's double tap
    /// is counted by the same of the file.
    // TODO(port): NVDA's profiles hold it, so a profile's comes back with the
    // rest of `[keyboard]`, for the hook and Core together
    // (docs/roadmap/profiles.md).
    pub(crate) fn multi_press_timeout(&self) -> Duration {
        self.file().keyboard.multi_press_timeout()
    }

    /// Whether a focus's announcement is dropped once the focus has left it.
    pub(crate) const fn drops_stale_speech(&self) -> bool {
        self.base.file().speech.drop_stale_focus_speech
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

    /// The stack's names, newest first, each once, for a test.
    #[cfg(test)]
    pub(crate) fn stack<'a>(
        &'a self,
        say_all: bool,
        ancestry: impl Iterator<Item = &'a AppName> + 'a,
    ) -> Vec<ProfileName> {
        let mut stack: Vec<ProfileName> = Vec::new();
        for (name, _) in self.layers(say_all, ancestry) {
            if !stack.contains(name) {
                stack.push(name.clone());
            }
        }
        stack
    }

    /// `S` as the stack gives it, newest first, then the base.
    pub(crate) fn get<'a, S: Setting>(
        &'a self,
        say_all: bool,
        ancestry: impl Iterator<Item = &'a AppName> + 'a,
    ) -> S::Value {
        let mut layers = self.layers(say_all, ancestry);
        let set = layers.find_map(|(_, profile)| S::of(profile));
        set.unwrap_or_else(|| S::of_base(&self.base))
    }

    /// Writes `value` into the stack's newest layer, or gives the base's file with it
    /// when there is none.
    fn write<'a, S: Filed>(
        &mut self,
        say_all: bool,
        ancestry: impl Iterator<Item = &'a AppName>,
        value: S::Value,
    ) -> Wrote {
        // The names as borrowed for this read only, not for `'a`, so that the
        // profiles can be written after it.
        #[expect(clippy::map_identity, reason = "the map shortens the borrow")]
        let top = self.keys(say_all, ancestry.map(|name| name)).next();
        let Some(key) = top else {
            let mut file = Box::new(self.file().clone());
            *S::slot_of_file(&mut file) = value;
            return Wrote::Base(file);
        };
        *S::slot(self.profiles.get_mut(key)) = Some(value);
        Wrote::Profile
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
    pub(crate) fn values(&self) -> (&Base, BTreeMap<ProfileName, Profile>) {
        let profiles = self.profiles.iter();
        let profiles = profiles.map(|(name, values)| (name.clone(), values.clone()));
        (&self.base, profiles.collect())
    }
}

impl crate::Core {
    /// `S` as the profile stack gives it now, NVDA's `config.conf[...]`.
    /// Read where it is used, never kept.
    #[must_use]
    pub fn setting<S: Setting>(&self) -> S::Value {
        self.settings
            .get::<S>(self.say_all_reads(), self.focus.app_names())
    }

    /// The names of the profile stack now, newest first, for a test.
    #[cfg(test)]
    pub(crate) fn stack(&self) -> Vec<ProfileName> {
        self.settings
            .stack(self.say_all_reads(), self.focus.app_names())
    }

    /// Whether say-all reads, for its trigger.
    fn say_all_reads(&self) -> bool {
        matches!(self.features.say_all.reads(), SayAllAtPress::Running(_))
    }

    /// Writes `value` of `S` into the top of the stack, unless the stack
    /// already gives it, as NVDA's `__setitem__` leaves a value it already
    /// reads, so no profile takes a copy of a lower layer's
    /// (`config/__init__.py` 1355 to 1366 and 1442 to 1446).
    fn set_setting<S: Filed>(&mut self, value: S::Value) -> Wrote {
        if self.setting::<S>() == value {
            return Wrote::Unchanged;
        }
        let say_all = self.say_all_reads();
        self.settings
            .write::<S>(say_all, self.focus.app_names(), value)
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

impl Shared {
    /// Has the settings file saved as it is now. `keep` is the dialog's change or
    /// the command that waits for it, if one does.
    fn save(&mut self, keep: Option<WaitingKeep>) {
        let settings = Box::new(self.core.settings.file().clone());
        self.effects
            .push(Effect::Act(ShellAct::Save(Save::new(settings, keep))));
    }
}

impl Cx {
    /// Writes `value` of `S` into the top of the profile stack, unless the
    /// stack already gives it, and has the settings file saved when it changed
    /// the base. Only a command writes, so it takes the command's press.
    pub fn set_setting<S: Filed>(&mut self, value: S::Value, _press: &Pressed) {
        self.with(true, |shared| match shared.core.set_setting::<S>(value) {
            Wrote::Base(file) => {
                shared.replace_file(*file);
                shared.save(None);
            }
            Wrote::Profile | Wrote::Unchanged => {}
        });
    }
}
