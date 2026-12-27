//! The settings dialog's Theme page: its
//! model, pure apart from the theme files and the
//! [`ThemeHost`] it makes changes live through.
//!
//! The page lists the installed themes, the built-in default first, and
//! shows the selected one's description and problems, the settings that go
//! with it (sound volume, sounds during say-all, and speaking indications
//! that play a sound), and its indications as a tree by category, each
//! named with its setting. Below the tree, the selected indication's "report
//! as", sound, words, and voice can be changed, previewed, and reset.
//!
//! Changes apply at once: choosing a theme, changing an indication, or a
//! setting makes it the one speech uses. Apply and OK keep them, saving the
//! changed themes and the choice; Cancel restores the theme and settings
//! the dialog opened with, or last applied. File operations (a new theme,
//! renaming, importing, exporting, removing, and adding a sound) act on the
//! themes folder at once. The built-in default theme cannot be changed: a
//! change to one of its indications first asks for a name, makes a new
//! theme based on it, and is made there.
//!
//! The C++ layer builds the widgets from the [`ffi::ThemePage`],
//! [`ffi::ThemeTreeCategory`], and [`ffi::IndicationControls`] this module
//! builds, with every string resolved, and reports each change back.

mod editing;
mod list;
mod preview;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use verbatim_audio::Sound;
use verbatim_config::themes::{self, LoadedTheme, ThemeError};
use verbatim_config::{
    Indication, IndicationCategory, IndicationSetting, Presentation, SoundSettings, SoundSource,
    SoundVolume, Theme, ThemeOptions, Tone,
};
use verbatim_i18n::messages::{self, ThemeLabels};
use verbatim_log::{self as log, Category};
use verbatim_model::{Earcon, TraceId, Utterance};
use verbatim_recording::files::Disk;

use crate::bridge::ffi;
use crate::plan::accessible_name;

use list::{Configured, ThemeList};

/// The settings the page shows beside the theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageSettings {
    /// Those that go with the theme.
    pub options: ThemeOptions,
    /// How loud sounds are, of the `[audio]` section.
    pub sounds: SoundSettings,
}

/// What the Theme page needs from the rest of Verbatim: where themes live,
/// the theme the configuration names, and the live effects of choosing
/// one. The app implements it over its configuration and speech.
pub trait ThemeHost: Send + Sync {
    /// The user's themes folder.
    fn themes_dir(&self) -> PathBuf;
    /// The shared sounds folder beside the program.
    fn sounds_dir(&self) -> PathBuf;
    /// The id of the theme the configuration names, and the page's settings.
    fn configured(&self) -> (String, PageSettings);
    /// Makes `theme` the one speech presents with, with `settings`, at once,
    /// and tells the reducer what it wants fetched.
    fn activate(&self, theme: &LoadedTheme, settings: PageSettings);
    /// Changes only the page's settings, keeping the active theme.
    fn set_settings(&self, settings: PageSettings);
    /// Saves `id` as the configuration's theme, and `settings`; a failed
    /// write is the saver's to report.
    fn persist(&self, id: &str, settings: PageSettings);
    /// The running synthesizer's volume as Core knows it now, by which sounds
    /// may play: none where none runs, or it has no volume.
    fn voice_volume(&self) -> Option<SoundVolume>;
    /// Plays `sound` at once at `gain`, 1.0 for as recorded.
    fn play(&self, sound: &Sound, gain: f32);
    /// The trace of something the user asks of the panel.
    fn begin_trace(&self) -> TraceId;
    /// Speaks `utterance` through the active theme.
    fn speak(&self, utterance: Utterance);
    /// Reports `earcon` as the active theme says, on `trace`.
    fn play_earcon(&self, earcon: Earcon, trace: TraceId);
}

/// A sound the sound choice offers.
#[derive(Clone, Debug, PartialEq, Eq)]
enum SoundChoice {
    /// No sound.
    None,
    /// A generated tone.
    Tone(Tone),
    /// A sound file, by its name.
    File(String),
    /// "Browse...": ask for a file.
    Browse,
}

/// A change waiting for the name of a new theme to make it in, because the
/// theme it was made to is built in.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Pending {
    /// Set the indication's setting to this.
    Set(Indication, IndicationSetting),
    /// Add the sound file at this path and use it for the indication.
    AddSound(Indication, PathBuf),
}

/// The Theme page's state.
pub(crate) struct ThemePanel {
    host: Arc<dyn ThemeHost>,
    labels: ThemeLabels,
    /// The installed themes, the built-in default first, as on disk, and
    /// the selected one.
    list: ThemeList,
    /// The sound choice's options as the controls last showed them, which
    /// a choice's index is mapped through.
    shown_sounds: Vec<SoundChoice>,
    /// Themes changed since the last apply, by id, not yet saved.
    edited: BTreeMap<String, Theme>,
    /// The page's settings, as they are now.
    settings: PageSettings,
    /// The theme and settings to restore on Cancel: those the dialog opened
    /// with, or last applied.
    committed: (String, PageSettings),
    /// The catalogue, whose indexes identify indications to C++.
    catalogue: Vec<Indication>,
    /// The selected indication.
    indication: Option<Indication>,
    /// The find field's text.
    filter: String,
    /// A change waiting for a new theme's name.
    pending: Option<Pending>,
}

impl ThemePanel {
    /// The page as the configuration has it, with nothing changed.
    pub(crate) fn open(host: Arc<dyn ThemeHost>) -> Self {
        let (id, settings) = host.configured();
        let mut panel = Self {
            host,
            labels: messages::theme_labels(),
            list: ThemeList::Missing(Vec::new()),
            shown_sounds: Vec::new(),
            edited: BTreeMap::new(),
            settings,
            committed: (id.clone(), settings),
            catalogue: Indication::catalogue(),
            indication: None,
            filter: String::new(),
            pending: None,
        };
        panel.reload(&id);
        panel
    }

    /// Lists the installed themes again and selects `id`. Any theme other
    /// than the configured one gone from the folder, removed by another
    /// program while the page is open, selects the configured theme.
    fn reload(&mut self, id: &str) {
        let (themes, errors) =
            themes::list_themes(&mut Disk, &self.host.themes_dir(), &self.host.sounds_dir());
        for error in errors {
            log::warning!(Category::Gui, %error, "a theme in the themes folder cannot be loaded");
        }
        self.list = ThemeList::listed(themes, &self.committed.0, id);
    }

    /// The selected theme as it is now, with its unsaved changes: the
    /// built-in default theme while the configured theme, not installed,
    /// is selected.
    fn current(&self) -> LoadedTheme {
        let mut loaded = self
            .list
            .selected()
            .cloned()
            .unwrap_or_else(LoadedTheme::builtin);
        if let Some(edited) = self.edited.get(&loaded.theme.id) {
            loaded.theme = edited.clone();
            loaded.problems = themes::validate_theme(
                &mut Disk,
                &loaded.theme,
                loaded.dir.as_deref(),
                &self.sounds_dir(),
            );
        }
        loaded
    }

    fn sounds_dir(&self) -> PathBuf {
        self.host.sounds_dir()
    }

    /// Makes the selected theme, as it is now, the one speech uses.
    fn activate(&self) {
        self.host.activate(&self.current(), self.settings);
    }

    /// A theme's name as the list shows it.
    fn display_name(theme: &Theme) -> String {
        if theme.is_builtin() {
            verbatim_i18n::theme_default_name()
        } else {
            theme.name.clone()
        }
    }

    /// The page as it is now.
    pub(crate) fn page(&self) -> ffi::ThemePage {
        let current = self.current();
        let labels = &self.labels;
        let name = Self::display_name(&current.theme);
        let builtin = current.theme.is_builtin();
        ffi::ThemePage {
            theme_label: labels.theme.clone(),
            themes: self
                .list
                .installed()
                .map(|loaded| Self::display_name(&loaded.theme))
                .chain(
                    (self.list.configured() == Configured::NotInstalled).then(|| {
                        verbatim_i18n::t!("theme-not-installed", id = self.committed.0.as_str())
                    }),
                )
                .collect(),
            selected: index_of(Some(self.list.selected_index())),
            description_label: labels.description.clone(),
            description: self.description(&current),
            volume_label: labels.sound_volume.clone(),
            volume: i32::from(self.settings.sounds.volume.get()),
            say_all_name: accessible_name(&labels.sounds_during_say_all),
            say_all_label: labels.sounds_during_say_all.clone(),
            say_all: self.settings.options.sounds_during_say_all,
            speak_sounded_name: accessible_name(&labels.speak_sounded),
            speak_sounded_label: labels.speak_sounded.clone(),
            speak_sounded: self.settings.options.speak_sounded_indications,
            find_label: labels.find.clone(),
            indications_label: labels.indications.clone(),
            report_label: labels.report_as.clone(),
            sound_label: labels.sound.clone(),
            words_label: labels.words.clone(),
            voice_label: labels.voice.clone(),
            preview: labels.preview.clone(),
            reset: labels.reset.clone(),
            new_theme: labels.new_theme.clone(),
            rename: labels.rename.clone(),
            import_label: labels.import.clone(),
            export_label: labels.export.clone(),
            remove: labels.remove.clone(),
            can_rename: !builtin,
            can_remove: !builtin && current.theme.id != self.committed.0,
            prompts: ffi::ThemePrompts {
                new_title: labels.new_title.clone(),
                new_prompt: verbatim_i18n::t!("theme-new-prompt", name = name.as_str()),
                new_name: verbatim_i18n::t!("theme-copy-name", name = name.as_str()),
                rename_title: labels.rename_title.clone(),
                rename_prompt: verbatim_i18n::t!("theme-rename-prompt", name = name.as_str()),
                import_title: labels.import_title.clone(),
                export_title: verbatim_i18n::t!("theme-export-title", name = name.as_str()),
                export_file: format!("{}.zip", current.theme.id),
                package_filter: labels.package_filter.clone(),
                sound_title: labels.sound_file_title.clone(),
                sound_filter: labels.sound_file_filter.clone(),
                remove_title: labels.remove_title.clone(),
                remove_question: verbatim_i18n::t!("theme-remove-question", name = name.as_str()),
                error_title: labels.error_title.clone(),
                name,
            },
        }
    }

    /// The description field: the theme's description, its author, and
    /// the problems found with it.
    fn description(&self, current: &LoadedTheme) -> String {
        let mut lines = Vec::new();
        if matches!(self.list, ThemeList::Missing(_)) {
            lines.push(verbatim_i18n::t!(
                "theme-not-installed-description",
                id = self.committed.0.as_str()
            ));
        }
        if current.theme.is_builtin() {
            lines.push(verbatim_i18n::theme_default_description());
        } else if !current.theme.description.is_empty() {
            lines.push(current.theme.description.clone());
        }
        if !current.theme.author.is_empty() {
            lines.push(verbatim_i18n::t!(
                "theme-author",
                author = current.theme.author.as_str()
            ));
        }
        if current.problems.is_empty() {
            lines.push(self.labels.no_problems.clone());
        } else {
            lines.push(self.labels.problems.clone());
            lines.extend(
                current
                    .problems
                    .iter()
                    .map(verbatim_i18n::theme_problem_text),
            );
        }
        lines.join("\n")
    }

    /// The indications tree, filtered by the find field.
    pub(crate) fn tree(&self) -> Vec<ffi::ThemeTreeCategory> {
        let theme = self.current().theme;
        let filter = self.filter.to_lowercase();
        IndicationCategory::ALL
            .iter()
            .filter_map(|&category| {
                let items: Vec<ffi::ThemeTreeItem> = self
                    .catalogue
                    .iter()
                    .enumerate()
                    .filter(|(_, indication)| indication.category() == category)
                    .map(|(index, &indication)| ffi::ThemeTreeItem {
                        label: Self::summary(&theme, indication),
                        indication: index,
                    })
                    .filter(|item| item.label.to_lowercase().contains(&filter))
                    .collect();
                (!items.is_empty()).then(|| ffi::ThemeTreeCategory {
                    label: verbatim_i18n::indication_category_name(category),
                    items,
                })
            })
            .collect()
    }

    /// An indication as the tree names it: "link: speech and sound", with
    /// its sound when it plays one, and ", changed" when it differs from
    /// the default theme.
    fn summary(theme: &Theme, indication: Indication) -> String {
        let setting = theme.setting(indication);
        let presentation = verbatim_i18n::presentation_name(setting.report);
        let described = match (&setting.sound, setting.report.sounds()) {
            (Some(sound), true) => {
                verbatim_i18n::t!(
                    "theme-setting-with-sound",
                    presentation = presentation.as_str(),
                    sound = Self::sound_name(sound)
                )
            }
            _ => presentation,
        };
        messages::theme_indication_summary(
            &verbatim_i18n::indication_name(indication),
            &described,
            theme.differs(indication),
        )
    }

    /// A sound as the page names it: its file name, or the tone.
    fn sound_name(sound: &SoundSource) -> String {
        match sound {
            SoundSource::File(file) => file.clone(),
            SoundSource::Tone(tone) => {
                verbatim_i18n::t!(
                    "theme-sound-tone",
                    frequency = tone.frequency_hz,
                    duration = tone.duration_ms
                )
            }
        }
    }

    /// The sounds the sound choice offers for a setting: none, its tone if
    /// it has one, every sound file the theme can use (its own and the
    /// shared ones, and the setting's own even when missing), and Browse.
    fn sound_choices(
        &self,
        current: &LoadedTheme,
        setting: &IndicationSetting,
    ) -> Vec<SoundChoice> {
        let mut files: Vec<String> = current
            .dir
            .iter()
            .map(PathBuf::as_path)
            .chain(std::iter::once(self.sounds_dir().as_path()))
            .flat_map(wav_files)
            .collect();
        if let Some(SoundSource::File(file)) = &setting.sound {
            files.push(file.clone());
        }
        files.sort_by_key(|file| file.to_lowercase());
        files.dedup();
        let mut choices = vec![SoundChoice::None];
        if let Some(SoundSource::Tone(tone)) = &setting.sound {
            choices.push(SoundChoice::Tone(*tone));
        }
        choices.extend(files.into_iter().map(SoundChoice::File));
        choices.push(SoundChoice::Browse);
        choices
    }

    /// The selected indication's controls. The sound choice's options are
    /// kept, so a choice is mapped through the list it was made from.
    pub(crate) fn controls(&mut self) -> ffi::IndicationControls {
        let report_options: Vec<String> = Presentation::ALL
            .iter()
            .map(|presentation| verbatim_i18n::presentation_name(*presentation))
            .collect();
        let Some(indication) = self.indication else {
            self.shown_sounds.clear();
            return ffi::IndicationControls {
                report_options,
                report: -1,
                report_enabled: false,
                sound_options: Vec::new(),
                sound: -1,
                sound_browse: -1,
                sound_enabled: false,
                words: String::new(),
                words_enabled: false,
                voice_options: Vec::new(),
                voice: -1,
                voice_enabled: false,
                preview_enabled: false,
                reset_enabled: false,
            };
        };
        let current = self.current();
        let setting = current.theme.setting(indication);
        let choices = self.sound_choices(&current, &setting);
        let chosen = match &setting.sound {
            None => SoundChoice::None,
            Some(SoundSource::Tone(tone)) => SoundChoice::Tone(*tone),
            Some(SoundSource::File(file)) => SoundChoice::File(file.clone()),
        };
        let voices: Vec<&String> = current.theme.voice_styles.keys().collect();
        let voice = setting
            .voice
            .as_ref()
            .and_then(|name| voices.iter().position(|style| *style == name))
            .map_or(0, |index| index.saturating_add(1));
        let speaks = setting.report.speaks();
        let controls = ffi::IndicationControls {
            report_options,
            report: index_of(Presentation::ALL.iter().position(|p| *p == setting.report)),
            report_enabled: true,
            sound_options: choices
                .iter()
                .map(|choice| self.choice_name(choice))
                .collect(),
            sound: index_of(choices.iter().position(|choice| *choice == chosen)),
            sound_browse: index_of(choices.len().checked_sub(1)),
            sound_enabled: setting.report.sounds(),
            words: setting.words.clone().unwrap_or_default(),
            words_enabled: speaks,
            voice_options: std::iter::once(self.labels.voice_default.clone())
                .chain(voices.iter().map(|style| (*style).clone()))
                .collect(),
            voice: index_of(Some(voice)),
            voice_enabled: speaks,
            preview_enabled: true,
            reset_enabled: current.theme.differs(indication),
        };
        self.shown_sounds = choices;
        controls
    }

    fn choice_name(&self, choice: &SoundChoice) -> String {
        match choice {
            SoundChoice::None => self.labels.sound_none.clone(),
            SoundChoice::Tone(tone) => Self::sound_name(&SoundSource::Tone(*tone)),
            SoundChoice::File(file) => file.clone(),
            SoundChoice::Browse => self.labels.sound_browse.clone(),
        }
    }

    /// Chooses the theme at `index` of the list the page shows, which
    /// applies at once.
    pub(crate) fn choose(&mut self, index: usize) {
        if self.list.choose(index) {
            self.activate();
        }
    }

    /// The find field changed.
    pub(crate) fn set_filter(&mut self, text: &str) {
        text.clone_into(&mut self.filter);
    }

    /// An indication was selected by its catalogue index, or none.
    pub(crate) fn select(&mut self, index: Option<usize>) {
        self.indication = index.and_then(|index| self.catalogue.get(index).copied());
    }
}

/// A change made.
fn edit_done() -> ffi::ThemeEdit {
    edit_failed("")
}

/// A change that failed, for the reason given.
fn edit_failed(error: &str) -> ffi::ThemeEdit {
    ffi::ThemeEdit {
        needs_name: false,
        prompt_title: String::new(),
        prompt: String::new(),
        suggested_name: String::new(),
        error: error.to_owned(),
    }
}

/// `index` as C++ takes a selection, -1 for none.
fn index_of(index: Option<usize>) -> i32 {
    index
        .and_then(|index| i32::try_from(index).ok())
        .unwrap_or(-1)
}

/// The names of the WAV files in `dir`, read directly, since the GUI is not
/// replayed: none when the folder cannot be read, as for a
/// theme with no folder of its own yet.
fn wav_files(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| {
            name.rsplit_once('.')
                .is_some_and(|(_, extension)| extension.eq_ignore_ascii_case("wav"))
        })
        .collect()
}

/// A theme file operation's failure in the user's language.
fn theme_error_text(error: &ThemeError) -> String {
    let shown = |path: &Path| path.display().to_string();
    match error {
        ThemeError::Io(path, error) => verbatim_i18n::t!(
            "theme-error-io",
            path = shown(path),
            error = error.to_string()
        ),
        ThemeError::Parse(path, error) => verbatim_i18n::t!(
            "theme-error-parse",
            path = shown(path),
            error = error.to_string()
        ),
        ThemeError::Serialize(error) => {
            verbatim_i18n::t!("theme-error-serialize", error = error.to_string())
        }
        ThemeError::InvalidId(id) => verbatim_i18n::t!("theme-error-invalid-id", id = id.as_str()),
        ThemeError::Builtin => verbatim_i18n::t!("theme-error-builtin"),
        ThemeError::AlreadyExists(id) => {
            verbatim_i18n::t!("theme-error-already-exists", id = id.as_str())
        }
        ThemeError::NotFound(id) => verbatim_i18n::t!("theme-error-not-found", id = id.as_str()),
        ThemeError::NotAWav(path) => verbatim_i18n::t!("theme-error-not-a-wav", path = shown(path)),
        ThemeError::Package(path, error) => verbatim_i18n::t!(
            "theme-error-package",
            path = shown(path),
            error = error.as_str()
        ),
    }
}

#[cfg(test)]
mod tests;
