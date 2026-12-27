//! The page's edits: a setting changed, and a theme made, renamed, imported,
//! exported, removed or saved.

use std::path::Path;

use verbatim_audio::Sound;
use verbatim_config::themes::{self, ThemeError};
use verbatim_config::{IndicationSetting, Presentation, SoundSource, Theme};
use verbatim_log::{self as log, Category};
use verbatim_recording::files::Disk;

use super::preview::SAMPLE_TONE;
use super::{Pending, SoundChoice, ThemePanel, edit_done, edit_failed, theme_error_text};
use crate::bridge::ffi;

impl ThemePanel {
    /// Changes the selected indication's setting with `change`.
    fn edit(&mut self, change: impl FnOnce(&mut IndicationSetting)) -> ffi::ThemeEdit {
        let Some(indication) = self.indication else {
            return edit_done();
        };
        let mut setting = self.current().theme.setting(indication);
        change(&mut setting);
        self.set(Pending::Set(indication, setting))
    }

    /// Makes `change` in the selected theme, or, when it is built in, keeps
    /// it waiting for the name of a new theme to make it in.
    fn set(&mut self, change: Pending) -> ffi::ThemeEdit {
        let current = self.current();
        if current.theme.is_builtin() {
            let name = Self::display_name(&current.theme);
            self.pending = Some(change);
            return ffi::ThemeEdit {
                needs_name: true,
                prompt_title: self.labels.new_title.clone(),
                prompt: verbatim_i18n::t!("theme-copy-prompt", name = name.as_str()),
                suggested_name: verbatim_i18n::t!("theme-copy-name", name = name.as_str()),
                error: String::new(),
            };
        }
        let mut theme = current.theme;
        let (indication, setting) = match change {
            Pending::Set(indication, setting) => (indication, setting),
            Pending::AddSound(indication, path) => {
                match themes::add_sound(&mut Disk, &self.host.themes_dir(), &theme.id, &path) {
                    Ok(file) => {
                        // The theme's own sound files changed on disk.
                        let id = theme.id.clone();
                        self.reload(&id);
                        let mut setting = theme.setting(indication);
                        setting.sound = Some(SoundSource::File(file));
                        (indication, setting)
                    }
                    Err(error) => return edit_failed(&theme_error_text(&error)),
                }
            }
        };
        // A sound alone with no sound chosen yet keeps being spoken until
        // one is, and the description lists the problem meanwhile.
        if setting == indication.default_setting() {
            theme.indications.remove(&indication);
        } else {
            theme.indications.insert(indication, setting);
        }
        self.edited.insert(theme.id.clone(), theme);
        self.activate();
        edit_done()
    }

    /// "Report as" changed to the option at `option`.
    pub(crate) fn set_report(&mut self, option: usize) -> ffi::ThemeEdit {
        let Some(&report) = Presentation::ALL.get(option) else {
            return edit_done();
        };
        self.edit(|setting| setting.report = report)
    }

    /// The sound choice changed to the option at `option` of those the
    /// controls last showed.
    pub(crate) fn set_sound(&mut self, option: usize) -> ffi::ThemeEdit {
        let Some(indication) = self.indication else {
            return edit_done();
        };
        let setting = self.current().theme.setting(indication);
        let sound = match self.shown_sounds.get(option) {
            Some(SoundChoice::None) => None,
            Some(SoundChoice::Tone(tone)) => Some(SoundSource::Tone(*tone)),
            Some(SoundChoice::File(file)) => Some(SoundSource::File(file.clone())),
            Some(SoundChoice::Browse) | None => return edit_done(),
        };
        if sound == setting.sound {
            return edit_done();
        }
        let edit = self.edit(|setting| setting.sound = sound);
        self.play_sound();
        edit
    }

    /// A sound file was chosen through Browse: it is copied into the theme
    /// and used for the indication.
    pub(crate) fn add_sound(&mut self, path: &Path) -> ffi::ThemeEdit {
        let Some(indication) = self.indication else {
            return edit_done();
        };
        self.set(Pending::AddSound(indication, path.to_path_buf()))
    }

    /// The words field changed.
    pub(crate) fn set_words(&mut self, text: &str) -> ffi::ThemeEdit {
        let words = (!text.is_empty()).then(|| text.to_owned());
        if self
            .indication
            .is_some_and(|indication| self.current().theme.setting(indication).words == words)
        {
            return edit_done();
        }
        self.edit(|setting| setting.words = words)
    }

    /// The voice choice changed to the option at `option`: 0 is the
    /// default voice, then each voice style.
    pub(crate) fn set_voice(&mut self, option: usize) -> ffi::ThemeEdit {
        let voice = option
            .checked_sub(1)
            .and_then(|index| self.current().theme.voice_styles.keys().nth(index).cloned());
        self.edit(|setting| setting.voice = voice)
    }

    /// Reset: the selected indication goes back to the default theme's
    /// setting.
    pub(crate) fn reset(&mut self) -> ffi::ThemeEdit {
        let Some(indication) = self.indication else {
            return edit_done();
        };
        if self.current().theme.is_builtin() {
            return edit_done();
        }
        self.set(Pending::Set(indication, indication.default_setting()))
    }

    /// The answer to a name prompt: the waiting change is made in a new
    /// theme named `name` based on the selected one, which becomes the
    /// selected theme; or it is dropped.
    pub(crate) fn named(&mut self, name: &str, accepted: bool) -> ffi::ThemeEdit {
        let Some(change) = self.pending.take() else {
            return edit_done();
        };
        if !accepted || name.trim().is_empty() {
            return edit_done();
        }
        let error = self.new_theme(name);
        if !error.is_empty() {
            return edit_failed(&error);
        }
        self.set(change)
    }

    /// The sound volume slider moved: the new volume applies at once, and
    /// a short sample plays as sounds then do: at it, unless they follow the
    /// voice.
    pub(crate) fn set_volume(&mut self, volume: i32) {
        self.settings.sounds.volume =
            verbatim_config::SoundVolume::new(volume.clamp(0, 100).into());
        self.host.set_settings(self.settings);
        let theme = self.current().theme;
        match Sound::tone(SAMPLE_TONE.frequency_hz, SAMPLE_TONE.duration_ms) {
            Ok(sound) => self.host.play(
                &sound,
                verbatim_config::sound_gain(
                    &theme,
                    &IndicationSetting::default(),
                    self.settings.sounds,
                    self.host.voice_volume(),
                ),
            ),
            Err(error) => log::warning!(
                Category::Gui,
                %error, "the volume sample cannot be played"
            ),
        }
    }

    /// The "play sounds during say all" check box was toggled.
    pub(crate) fn set_say_all(&mut self, checked: bool) {
        self.settings.options.sounds_during_say_all = checked;
        self.host.set_settings(self.settings);
    }

    /// The "also speak indications that play a sound" check box was
    /// toggled.
    pub(crate) fn set_speak_sounded(&mut self, checked: bool) {
        self.settings.options.speak_sounded_indications = checked;
        self.host.set_settings(self.settings);
    }

    /// A new theme named `name` based on the selected one, as it is now;
    /// it becomes the selected theme. Returns why it failed, or empty.
    pub(crate) fn new_theme(&mut self, name: &str) -> String {
        let name = name.trim();
        if name.is_empty() {
            return String::new();
        }
        match themes::new_theme(&mut Disk, &self.host.themes_dir(), &self.current(), name) {
            Ok(created) => {
                self.reload(&created.theme.id);
                self.activate();
                String::new()
            }
            Err(error) => theme_error_text(&error),
        }
    }

    /// Renames the selected theme. Returns why it failed, or empty.
    pub(crate) fn rename(&mut self, name: &str) -> String {
        let name = name.trim();
        if name.is_empty() {
            return String::new();
        }
        let id = self.current().theme.id;
        match themes::rename_theme(&mut Disk, &self.host.themes_dir(), &id, name) {
            Ok(_) => {
                if let Some(edited) = self.edited.get_mut(&id) {
                    name.clone_into(&mut edited.name);
                }
                self.reload(&id);
                String::new()
            }
            Err(error) => theme_error_text(&error),
        }
    }

    /// Installs the package at `path`; the theme becomes the selected one.
    /// Returns why it failed, or empty.
    pub(crate) fn import(&mut self, path: &Path) -> String {
        match themes::import_theme(&mut Disk, path, &self.host.themes_dir()) {
            Ok(imported) => {
                self.reload(&imported.theme.id);
                self.activate();
                String::new()
            }
            Err(error) => theme_error_text(&error),
        }
    }

    /// Writes the selected theme, as saved, as a package at `path`.
    /// Returns why it failed, or empty.
    pub(crate) fn export(&self, path: &Path) -> String {
        let exported = match self.list.selected() {
            Some(theme) => themes::export_theme(&mut Disk, theme, path),
            None => Err(ThemeError::NotFound(self.committed.0.clone())),
        };
        match exported {
            Ok(()) => String::new(),
            Err(error) => theme_error_text(&error),
        }
    }

    /// Removes the selected theme, unless the configuration uses it; the
    /// built-in default theme becomes the selected one. Returns why it
    /// failed, or empty.
    pub(crate) fn remove(&mut self) -> String {
        let current = self.current().theme;
        if current.id == self.committed.0 {
            return verbatim_i18n::t!("theme-in-use", name = Self::display_name(&current));
        }
        match themes::remove_theme(&mut Disk, &self.host.themes_dir(), &current.id) {
            Ok(()) => {
                self.edited.remove(&current.id);
                self.reload(Theme::DEFAULT_ID);
                self.activate();
                String::new()
            }
            Err(error) => theme_error_text(&error),
        }
    }

    /// OK or Apply: saves the changed themes and the choice, which Cancel
    /// then restores. A theme that could not be saved keeps its changes on
    /// the page, unsaved, for a later Apply; the error is "Failed to save
    /// theme" and why, for each such theme. The choice is the theme the user
    /// chose, or, while the configured theme is not installed and still
    /// selected, the configured theme, kept.
    pub(crate) fn apply(&mut self) -> Result<(), String> {
        let themes_dir = self.host.themes_dir();
        let mut failures = Vec::new();
        self.edited
            .retain(|_, theme| match themes::save_theme(&themes_dir, theme) {
                Ok(_) => false,
                Err(error) => {
                    failures.push(theme_error_text(&error));
                    true
                }
            });
        let id = match self.list.selected() {
            Some(theme) => theme.theme.id.clone(),
            None => self.committed.0.clone(),
        };
        self.host.persist(&id, self.settings);
        self.committed = (id.clone(), self.settings);
        self.reload(&id);
        if failures.is_empty() {
            Ok(())
        } else {
            Err(std::iter::once(self.labels.save_failed.clone())
                .chain(failures)
                .collect::<Vec<_>>()
                .join("\n"))
        }
    }

    /// The title of a message reporting a failed theme operation.
    pub(crate) fn error_title(&self) -> String {
        self.labels.error_title.clone()
    }

    /// Cancel: drops every unsaved change and restores the theme and
    /// settings last applied.
    pub(crate) fn cancel(&mut self) {
        self.edited.clear();
        self.pending = None;
        let (id, settings) = self.committed.clone();
        self.settings = settings;
        self.reload(&id);
        self.activate();
    }
}
