//! Theme files.
//!
//! A theme is a directory in the user's themes folder, named by the
//! theme's id: a TOML manifest, `theme.toml`, holding the theme's name,
//! author, description, version, gain, voice styles, and the indications
//! where it differs from the default theme, beside its sound files. The
//! built-in default theme has no directory: it is defined in code
//! (`crate::Theme::builtin_default`), and its sounds are the
//! shared `sounds` folder beside the program. A theme names a sound by
//! file name; a file the theme's directory does not have is looked for in
//! the shared sounds.
//!
//! The theme panel's buttons are file operations here: [`new_theme`]
//! ("New theme based on this"), [`rename_theme`], [`remove_theme`],
//! [`add_sound`] (the Sound list's "Browse..."), [`import_theme`], and
//! [`export_theme`], which read and write a theme package, the directory
//! zipped. [`save_theme`] writes an edited theme; the built-in default
//! theme is never written, since editing it makes a new theme.
//!
//! The manifest:
//!
//! ```toml
//! id = "proofreading"
//! name = "Proofreading"
//! author = "A. Writer"
//! description = "Spelling errors by sound alone."
//! version = "1"
//! gain = 100
//!
//! [voice_styles.emphasis]
//! pitch = 20
//!
//! [indications.spelling-error]
//! report = "sound"
//! sound = "textError.wav"
//! gain = 80
//!
//! [indications.role-link]
//! report = "speech-and-sound"
//! sound = { frequency = 880, duration = 40 }
//! voice = "emphasis"
//! ```
//!
//! Indications are named by their catalogue ids
//! (`crate::Indication::id`); `report` is `off`, `speech`,
//! `sound`, or `speech-and-sound`; `sound` is a file name or a tone;
//! `gain` is in percent; `words` replaces the indication's words; `voice`
//! names one of the theme's voice styles. An indication this version does
//! not know is reported as a problem and otherwise ignored, so a theme from
//! a later version still loads.

mod edit;
mod package;

use std::collections::BTreeMap;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use crate::files;
use crate::{
    DEFAULT_GAIN, Indication, IndicationSetting, SoundSource, Theme, ThemeProblem, VoiceStyle,
    is_plain_file_name,
};
use serde::{Deserialize, Serialize};
use verbatim_windows_calls::api::FilesApi;
use verbatim_windows_calls::utf16::under;

pub use edit::{add_sound, new_theme, remove_theme, rename_theme, save_theme, theme_id_for_name};
pub use package::{export_theme, import_theme};

/// The manifest's file name inside a theme's directory.
pub const MANIFEST: &str = "theme.toml";

/// The longest theme id.
const MAX_ID_LEN: usize = 64;

/// A theme as loaded: the theme, its directory (`None` for the built-in
/// default theme), and the problems found loading it, for the theme
/// panel's description and the log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadedTheme {
    /// The theme. Its id is its directory's name.
    pub theme: Theme,
    /// Its directory, holding its manifest and sounds.
    pub dir: Option<PathBuf>,
    /// What is wrong with it: unknown indications and the problems
    /// `Theme::problems` finds, and in [`list_themes`]' list its missing
    /// sounds. Those of the theme speech uses, and sounds that cannot be
    /// decoded, are found by whatever decodes them.
    pub problems: Vec<ThemeProblem>,
}

impl LoadedTheme {
    /// The built-in default theme.
    #[must_use]
    pub fn builtin() -> Self {
        Self {
            theme: Theme::builtin_default(),
            dir: None,
            problems: Vec::new(),
        }
    }

    /// What `read` gives of this theme's sound file `file`: its own, or else
    /// the one in the shared `sounds_dir`; none when neither has it.
    pub fn read_sound<F: FilesApi, T, E>(
        &self,
        files: &mut F,
        sounds_dir: &Path,
        file: &str,
        read: impl FnMut(&mut F, &Path) -> Result<Option<T>, E>,
    ) -> Option<Result<T, E>> {
        read_sound(files, (self.dir.as_deref(), sounds_dir), file, read)
    }
}

/// Error from a theme file operation.
#[derive(Debug)]
pub enum ThemeError {
    /// Reading or writing a file failed.
    Io(PathBuf, io::Error),
    /// A manifest is not valid TOML for a theme.
    Parse(PathBuf, toml::de::Error),
    /// Writing a manifest as TOML failed.
    Serialize(toml::ser::Error),
    /// A theme id that is not 1 to 64 lowercase letters, digits, hyphens,
    /// and underscores.
    InvalidId(String),
    /// The built-in default theme cannot be written, renamed, removed,
    /// given sounds, or exported.
    Builtin,
    /// A theme with this id is already installed.
    AlreadyExists(String),
    /// No theme with this id is installed.
    NotFound(String),
    /// A sound to add is not a WAV file.
    NotAWav(PathBuf),
    /// A theme package could not be read or written.
    Package(PathBuf, String),
}

impl fmt::Display for ThemeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(path, error) => write!(f, "theme I/O error at {}: {error}", path.display()),
            Self::Parse(path, error) => {
                write!(
                    f,
                    "theme parse error in {}: {}",
                    path.display(),
                    crate::store::place(error)
                )
            }
            Self::Serialize(error) => write!(f, "theme serialize error: {error}"),
            Self::InvalidId(id) => write!(f, "`{id}` is not a valid theme id"),
            Self::Builtin => write!(f, "the built-in default theme cannot be changed"),
            Self::AlreadyExists(id) => write!(f, "a theme with the id `{id}` is installed"),
            Self::NotFound(id) => write!(f, "no theme with the id `{id}` is installed"),
            Self::NotAWav(path) => write!(f, "{} is not a WAV file", path.display()),
            Self::Package(path, error) => {
                write!(f, "theme package {}: {error}", path.display())
            }
        }
    }
}

impl std::error::Error for ThemeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(_, error) => Some(error),
            Self::Parse(_, error) => Some(error),
            Self::Serialize(error) => Some(error),
            Self::InvalidId(_)
            | Self::Builtin
            | Self::AlreadyExists(_)
            | Self::NotFound(_)
            | Self::NotAWav(_)
            | Self::Package(..) => None,
        }
    }
}

/// The manifest as written: indications by id, so an id this version does
/// not know still parses.
#[derive(Debug, Serialize, Deserialize)]
struct Manifest {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    author: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    version: String,
    #[serde(default = "default_gain")]
    gain: u64,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    voice_styles: BTreeMap<String, VoiceStyle>,
    #[serde(default)]
    indications: BTreeMap<String, IndicationSetting>,
}

const fn default_gain() -> u64 {
    DEFAULT_GAIN
}

/// Whether `id` can name a theme: 1 to 64 lowercase ASCII letters, digits,
/// hyphens, and underscores, so it is also a safe directory name. The
/// built-in default theme's id is valid but taken.
#[must_use]
pub fn is_valid_theme_id(id: &str) -> bool {
    (1..=MAX_ID_LEN).contains(&id.len())
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

/// Parses a manifest into a theme and the problems found in it: unknown
/// indications (left out) and those `Theme::problems` finds.
///
/// # Errors
///
/// Returns the TOML error when the text is not a theme manifest.
pub fn parse_theme(text: &str) -> Result<(Theme, Vec<ThemeProblem>), toml::de::Error> {
    let manifest: Manifest = toml::from_str(text)?;
    let mut problems = Vec::new();
    let mut indications = BTreeMap::new();
    for (id, setting) in manifest.indications {
        match Indication::from_id(&id) {
            Some(indication) => {
                indications.insert(indication, setting);
            }
            None => problems.push(ThemeProblem::UnknownIndication { id }),
        }
    }
    let theme = Theme {
        id: manifest.id,
        name: manifest.name,
        author: manifest.author,
        description: manifest.description,
        version: manifest.version,
        gain: manifest.gain,
        voice_styles: manifest.voice_styles,
        indications,
    };
    problems.extend(theme.problems());
    Ok((theme, problems))
}

/// A theme as manifest text.
///
/// # Errors
///
/// Returns the TOML error when the theme cannot be written as TOML.
pub fn theme_to_toml(theme: &Theme) -> Result<String, toml::ser::Error> {
    let manifest = Manifest {
        id: theme.id.clone(),
        name: theme.name.clone(),
        author: theme.author.clone(),
        description: theme.description.clone(),
        version: theme.version.clone(),
        gain: theme.gain,
        voice_styles: theme.voice_styles.clone(),
        indications: theme
            .indications
            .iter()
            .map(|(indication, setting)| (indication.id(), setting.clone()))
            .collect(),
    };
    toml::to_string_pretty(&manifest)
}

/// The folders the sound file `file` may be in: `theme_dir`, or else the shared
/// `sounds_dir`; none when the name is not a plain file name.
fn sound_folders<'a>(
    theme_dir: Option<&'a Path>,
    sounds_dir: &'a Path,
    file: &str,
) -> impl Iterator<Item = &'a Path> {
    let folders = theme_dir.into_iter().chain(std::iter::once(sounds_dir));
    let named = is_plain_file_name(file);
    folders.filter(move |_| named)
}

/// What `read` gives of the first file named `file` in the theme's folder and
/// the shared one. A folder of that name, which `read` fails on, is no file and
/// is passed over; a file that cannot be read is the one.
fn read_sound<F: FilesApi, T, E>(
    files: &mut F,
    (theme_dir, sounds_dir): (Option<&Path>, &Path),
    file: &str,
    mut read: impl FnMut(&mut F, &Path) -> Result<Option<T>, E>,
) -> Option<Result<T, E>> {
    sound_folders(theme_dir, sounds_dir, file).find_map(|folder| {
        match read(files, &under(folder, file)) {
            Err(_) if files::has_folder(files, folder, file) => None,
            read => read.transpose(),
        }
    })
}

/// The problems with `theme` that can be found without decoding its
/// sounds: those `Theme::problems` finds, and every sound file that is
/// neither in `theme_dir` nor in `sounds_dir`.
#[must_use]
pub fn validate_theme<F: FilesApi<Blob: AsRef<[u8]>>>(
    files: &mut F,
    theme: &Theme,
    theme_dir: Option<&Path>,
    sounds_dir: &Path,
) -> Vec<ThemeProblem> {
    let mut problems = theme.problems();
    for (indication, setting) in &theme.indications {
        if let Some(SoundSource::File(file)) = &setting.sound
            && is_plain_file_name(file)
            && read_sound(files, (theme_dir, sounds_dir), file, files::read).is_none()
        {
            problems.push(ThemeProblem::MissingSound {
                indication: *indication,
                file: file.clone(),
            });
        }
    }
    problems
}

/// Loads the theme `id`, a valid theme id its caller has checked, from its
/// directory in the themes folder. Its id is that directory's name,
/// whatever the manifest says: an installed theme's id has that one
/// source, and [`export_theme`] writes it into the package's manifest.
///
/// # Errors
///
/// Returns [`ThemeError::NotFound`] when it has no manifest,
/// [`ThemeError::Io`] when that cannot be read and [`ThemeError::Parse`] when
/// it is not a theme manifest.
fn load_theme<F: FilesApi<Blob: AsRef<[u8]>>>(
    files: &mut F,
    themes_dir: &Path,
    id: &str,
) -> Result<LoadedTheme, ThemeError> {
    let dir = under(themes_dir, id);
    let path = under(&dir, MANIFEST);
    let text = files::text(files, &path)
        .map_err(|error| ThemeError::Io(path.clone(), error))?
        .ok_or_else(|| ThemeError::NotFound(id.to_owned()))?;
    let (mut theme, problems) =
        parse_theme(&text).map_err(|error| ThemeError::Parse(path, error))?;
    id.clone_into(&mut theme.id);
    Ok(LoadedTheme {
        theme,
        dir: Some(dir),
        problems,
    })
}

/// The theme with id `id`: the built-in default theme for `default`, and
/// otherwise the one in the themes folder. Its problems are those its
/// manifest has: a sound that is missing is found by whoever reads the sounds,
/// which is [`validate_theme`] or the maker of the theme speech uses.
///
/// # Errors
///
/// Returns [`ThemeError::InvalidId`] for an id no theme can have,
/// [`ThemeError::NotFound`] when no such theme is installed,
/// [`ThemeError::Io`] when its manifest cannot be read and
/// [`ThemeError::Parse`] when it is not a theme manifest.
pub fn find_theme<F: FilesApi<Blob: AsRef<[u8]>>>(
    files: &mut F,
    themes_dir: &Path,
    id: &str,
) -> Result<LoadedTheme, ThemeError> {
    if id == Theme::DEFAULT_ID {
        return Ok(LoadedTheme::builtin());
    }
    if !is_valid_theme_id(id) {
        return Err(ThemeError::InvalidId(id.to_owned()));
    }
    load_theme(files, themes_dir, id)
}

/// Every installed theme, for the theme panel's list: the built-in default
/// theme first, then the themes folder's by name. A directory that cannot
/// be loaded is returned as an error beside the list, not left out
/// silently; a missing themes folder is no themes. Each theme's problems
/// include its missing sounds.
#[must_use]
pub fn list_themes<F: FilesApi<Blob: AsRef<[u8]>>>(
    files: &mut F,
    themes_dir: &Path,
    sounds_dir: &Path,
) -> (Vec<LoadedTheme>, Vec<ThemeError>) {
    let mut themes = Vec::new();
    let mut errors = Vec::new();
    for id in files::folders(files, themes_dir) {
        if !is_valid_theme_id(&id) || id == Theme::DEFAULT_ID {
            continue;
        }
        match load_theme(files, themes_dir, &id) {
            Ok(mut loaded) => {
                // The manifest's own problems are among those loaded.
                loaded.problems.extend(
                    validate_theme(files, &loaded.theme, loaded.dir.as_deref(), sounds_dir)
                        .into_iter()
                        .filter(|problem| matches!(problem, ThemeProblem::MissingSound { .. })),
                );
                themes.push(loaded);
            }
            Err(error) => errors.push(error),
        }
    }
    themes.sort_by(|a, b| {
        (a.theme.name.to_lowercase(), &a.theme.id).cmp(&(b.theme.name.to_lowercase(), &b.theme.id))
    });
    themes.insert(0, LoadedTheme::builtin());
    (themes, errors)
}

#[cfg(test)]
mod tests {
    use crate::{Presentation, Tone};
    use verbatim_model::Role;
    use verbatim_test_temp::TempFolder;

    use super::*;
    use std::fs;

    use verbatim_recording::files::Disk;

    /// The test's own temp folder, holding empty themes and sounds folders.
    pub(super) fn temp_root(name: &str) -> TempFolder {
        let root = TempFolder::new(&format!("config-themes-{name}"));
        fs::create_dir(root.join("themes")).expect("create themes");
        fs::create_dir(root.join("sounds")).expect("create sounds");
        root
    }

    pub(super) fn proofreading() -> Theme {
        let mut theme = Theme::new("proofreading", "Proofreading");
        theme.author = "A. Writer".to_owned();
        theme.voice_styles.insert(
            "emphasis".to_owned(),
            VoiceStyle {
                pitch: 20,
                ..VoiceStyle::default()
            },
        );
        theme.indications.insert(
            Indication::SpellingError,
            IndicationSetting {
                report: Presentation::Sound,
                sound: Some(SoundSource::File("ding.wav".to_owned())),
                gain: 80,
                ..IndicationSetting::default()
            },
        );
        theme.indications.insert(
            Indication::Role(Role::Link),
            IndicationSetting {
                report: Presentation::SpeechAndSound,
                sound: Some(SoundSource::Tone(Tone {
                    frequency_hz: 880,
                    duration_ms: 40,
                })),
                words: Some("lnk".to_owned()),
                voice: Some("emphasis".to_owned()),
                ..IndicationSetting::default()
            },
        );
        theme
    }

    #[test]
    fn a_theme_round_trips_through_its_manifest() {
        let theme = proofreading();
        let text = theme_to_toml(&theme).expect("writes");
        let written = "id = \"proofreading\"\nname = \"Proofreading\"\nauthor = \"A. Writer\"\n\
                       description = \"\"\nversion = \"\"\ngain = 100\n\n\
                       [voice_styles.emphasis]\npitch = 20\nrate = 0\nvolume = 0\n\n\
                       [indications.role-link]\nreport = \"speech-and-sound\"\nwords = \"lnk\"\n\
                       voice = \"emphasis\"\n\n[indications.role-link.sound]\nfrequency = 880\n\
                       duration = 40\n\n[indications.spelling-error]\nreport = \"sound\"\n\
                       sound = \"ding.wav\"\ngain = 80\n";
        assert_eq!(text, written);
        let (back, problems) = parse_theme(&text).expect("parses");
        assert_eq!(back, theme);
        assert_eq!(problems, Vec::new());
    }

    #[test]
    fn the_documented_manifest_parses() {
        let text = "id = \"proofreading\"\nname = \"Proofreading\"\n\n\
            [voice_styles.emphasis]\npitch = 20\n\n\
            [indications.spelling-error]\nreport = \"sound\"\nsound = \"textError.wav\"\ngain = 80\n\n\
            [indications.role-link]\nreport = \"speech-and-sound\"\n\
            sound = { frequency = 880, duration = 40 }\nvoice = \"emphasis\"\n";
        let (theme, problems) = parse_theme(text).expect("parses");
        assert_eq!(problems, Vec::new());
        assert_eq!(theme.gain, DEFAULT_GAIN);
        assert_eq!(
            theme.setting(Indication::Role(Role::Link)).sound,
            Some(SoundSource::Tone(Tone {
                frequency_hz: 880,
                duration_ms: 40
            }))
        );
    }

    /// However large a gain is, it is a problem, used as the most allowed and
    /// kept as written.
    #[test]
    fn a_gain_of_any_size_is_a_problem_not_an_error() {
        let text = "id = \"loud\"\ngain = 70000\n[indications.role-link]\n\
                    report = \"speech\"\ngain = 9223372036854775807\n";
        let (theme, problems) = parse_theme(text).expect("a theme");
        let link = Indication::Role(Role::Link);
        let too_high = |indication| ThemeProblem::GainTooHigh { indication };
        assert_eq!(problems, [too_high(None), too_high(Some(link))]);
        let gain = crate::sound_gain(
            &theme,
            &theme.setting(link),
            crate::SoundSettings::default(),
            None,
        );
        assert!((gain - 16.0).abs() < 1e-6, "{gain}");
        let written = theme_to_toml(&theme).expect("TOML");
        assert_eq!(parse_theme(&written).expect("a theme").0, theme);
    }

    #[test]
    fn unknown_indications_and_bad_settings_are_problems_not_errors() {
        let text = "id = \"later\"\nname = \"Later\"\n\
            [indications.role-hologram]\nreport = \"sound\"\n\
            [indications.description]\nreport = \"sound\"\n";
        let (theme, problems) = parse_theme(text).expect("parses");
        assert_eq!(
            problems,
            vec![
                ThemeProblem::UnknownIndication {
                    id: "role-hologram".to_owned()
                },
                ThemeProblem::SoundOnlyWithoutSound {
                    indication: Indication::Description
                },
            ]
        );
        assert_eq!(theme.indications.len(), 1);
        assert!(parse_theme("name = 3").is_err(), "not a manifest at all");
    }

    #[test]
    fn a_missing_sound_is_a_listed_themes_problem_and_a_shared_one_is_found() {
        let root = temp_root("missing-sound");
        let themes = root.join("themes");
        let sounds = root.join("sounds");
        save_theme(&themes, &proofreading()).expect("saves");
        let listed = || {
            let (list, errors) = list_themes(&mut Disk, &themes, &sounds);
            assert!(errors.is_empty(), "{errors:?}");
            list.last().expect("it is listed").problems.clone()
        };
        assert_eq!(
            listed(),
            vec![ThemeProblem::MissingSound {
                indication: Indication::SpellingError,
                file: "ding.wav".to_owned()
            }]
        );
        fs::write(sounds.join("ding.wav"), b"shared").expect("write a shared sound");
        assert_eq!(listed(), Vec::new());
        let loaded = find_theme(&mut Disk, &themes, "proofreading").expect("loads");
        let places =
            |file| -> Vec<&Path> { sound_folders(loaded.dir.as_deref(), &sounds, file).collect() };
        let own = themes.join("proofreading");
        assert_eq!(places("ding.wav"), [own.as_path(), &sounds]);
        assert_eq!(places("../ding.wav"), Vec::<&Path>::new());
    }

    #[test]
    fn themes_are_listed_default_first_and_found_by_id() {
        let root = temp_root("list");
        let themes = root.join("themes");
        let sounds = root.join("sounds");
        let mut zebra = Theme::new("zebra", "Zebra");
        zebra.description = "Stripes".to_owned();
        save_theme(&themes, &zebra).expect("saves");
        save_theme(&themes, &proofreading()).expect("saves");
        fs::create_dir_all(themes.join("broken")).expect("dir");
        fs::write(themes.join("broken").join(MANIFEST), "not = [toml").expect("write");

        let (list, errors) = list_themes(&mut Disk, &themes, &sounds);
        let ids: Vec<&str> = list.iter().map(|loaded| loaded.theme.id.as_str()).collect();
        assert_eq!(ids, ["default", "proofreading", "zebra"]);
        let [ThemeError::Parse(path, _)] = errors.as_slice() else {
            panic!("only the broken theme's manifest is reported: {errors:?}");
        };
        assert_eq!(path, &themes.join("broken").join(MANIFEST));
        assert!(
            find_theme(&mut Disk, &themes, "default")
                .expect("builtin")
                .dir
                .is_none()
        );
        assert_eq!(
            (find_theme(&mut Disk, &themes, "absent"))
                .err()
                .map(|error| error.to_string()),
            Some("no theme with the id `absent` is installed".to_owned())
        );
        assert_eq!(
            (find_theme(&mut Disk, &themes, "../escape"))
                .err()
                .map(|error| error.to_string()),
            Some("`../escape` is not a valid theme id".to_owned())
        );
    }
}
