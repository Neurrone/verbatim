//! A run's settings and theme, written beside its executables.

use std::os::windows::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::{fs, io};

use verbatim_config::{ConfigStore, RealDisk, Settings};
use verbatim_scenario::scenario::{Saved, SettingsFile};

use crate::agent_client::AgentClient;

/// What a run's Verbatim finds beside its executables.
#[derive(Clone, Copy, Debug)]
pub struct Given<'a> {
    /// The folder of the scenario's theme, none for the default one.
    pub theme: Option<&'a Path>,
    /// The settings that are not a run's own.
    pub settings: &'a [Saved],
    /// The settings file itself.
    pub file: &'a SettingsFile,
}

/// The settings a run writes: [`Settings::for_e2e`] selecting eSpeak NG
/// ([`ESPEAK_ID`]), the theme in the folder `theme`, if the scenario has
/// one, by its folder's name, and the settings `set` by the scenario.
pub(super) fn run_settings(theme: Option<&Path>, set: &[Saved]) -> io::Result<Settings> {
    let mut settings = Settings::for_e2e(ESPEAK_ID);
    if let Some(id) = theme.and_then(Path::file_name) {
        settings.theme.id = id.to_string_lossy().into_owned();
    }
    for one in set {
        settings = one.set_in(&settings).map_err(io::Error::other)?;
    }
    Ok(settings)
}

/// The files of the theme in the folder `theme`, each by its path under
/// Verbatim's folder; none for the default theme.
fn theme_files(theme: Option<&Path>) -> io::Result<Vec<(PathBuf, Vec<u8>)>> {
    let Some(theme) = theme else {
        return Ok(Vec::new());
    };
    let under = Path::new(ConfigStore::THEMES_DIR).join(theme.file_name().unwrap_or_default());
    fs::read_dir(theme)
        .map_err(|error| io::Error::other(format!("the theme {}: {error}", theme.display())))?
        .map(|file| {
            let file = file?;
            Ok((under.join(file.file_name()), fs::read(file.path())?))
        })
        .collect()
}

/// Makes the themes folder of the Verbatim in `dir` hold the theme in the folder
/// `theme` alone, or nothing, whatever an earlier run left there.
pub(super) fn stage_theme(dir: &Path, theme: Option<&Path>) -> io::Result<()> {
    let themes = dir.join(ConfigStore::THEMES_DIR);
    if themes.exists() {
        fs::remove_dir_all(themes)?;
    }
    for (path, contents) in theme_files(theme)? {
        let path = dir.join(path);
        fs::create_dir_all(path.parent().unwrap_or(dir))?;
        fs::write(path, contents)?;
    }
    Ok(())
}

/// Writes the settings file `given` in `dir`, with no backup of an earlier run's
/// beside it.
pub(super) fn write_given(dir: &Path, given: Given<'_>) -> io::Result<()> {
    match given.file {
        SettingsFile::Own | SettingsFile::Unwritable => {
            write_settings(dir, &run_settings(given.theme, given.settings)?)?;
        }
        SettingsFile::Broken(text) => fs::write(dir.join(ConfigStore::SETTINGS_FILE), text)?,
    }
    match fs::remove_file(dir.join(ConfigStore::BACKUP_FILE)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        Ok(()) | Err(_) => Ok(()),
    }
}

/// `CreateFileW`'s sharing of reads and of writes, which leaves out that of deletion.
const FILE_SHARE_READ: u32 = 1;
const FILE_SHARE_WRITE: u32 = 2;

/// Keeps the settings file in `dir` from being replaced while what this gives lives, if
/// `file` says so: it is held open with no sharing of its deletion, which a rename over it
/// needs, and is read as ever. Windows lets go of it however the run ends, killed too, so
/// nothing is left to restore.
pub(super) fn hold(dir: &Path, file: &SettingsFile) -> io::Result<Option<fs::File>> {
    match file {
        SettingsFile::Own | SettingsFile::Broken(_) => Ok(None),
        SettingsFile::Unwritable => fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .open(dir.join(ConfigStore::SETTINGS_FILE))
            .map(Some),
    }
}

/// Writes the settings file `given` for a remote run's Verbatim, and its theme, in
/// `exe_dir` on the agent's machine: made here exactly as
/// [`write_given`] writes it, into a directory of this process's own,
/// and sent through the agent.
pub(super) fn write_remote_settings(
    agent: &mut AgentClient,
    exe_dir: &str,
    given: Given<'_>,
) -> io::Result<()> {
    if *given.file == SettingsFile::Unwritable {
        return Err(io::Error::other(
            "a scenario with settings-file unwritable runs on this machine alone, where the suite can hold the file",
        ));
    }
    let local = verbatim_test_temp::TempFolder::create("e2e-settings")?;
    write_given(&local, given)?;
    let contents = fs::read(local.join(ConfigStore::SETTINGS_FILE))?;
    local.remove()?;
    agent.write_file(
        &format!(r"{exe_dir}\{}", ConfigStore::SETTINGS_FILE),
        &contents,
    )?;
    agent.delete_file(&format!(r"{exe_dir}\{}", ConfigStore::BACKUP_FILE))?;
    agent.delete_folder(&format!(r"{exe_dir}\{}", ConfigStore::THEMES_DIR))?;
    for (path, contents) in theme_files(given.theme)? {
        agent.write_file(&format!(r"{exe_dir}\{}", path.display()), &contents)?;
    }
    Ok(())
}

/// Writes `settings.toml` in `dir` as `settings`, normally
/// [`run_settings`]'s fixed shape. Never a load-modify-save
/// of whatever settings already sit in `dir`: it writes
/// [`Settings::for_e2e`] fresh, so a run's configuration can never accumulate state
/// left over from a previous run.
///
/// Every run selects eSpeak NG ([`ESPEAK_ID`]), the default synthesizer:
/// it is built with Verbatim, so it needs nothing installed on the machine
/// (`OneCore` voices are), and a silent run hears exactly what an audible
/// one does, through the silent real-time device.
///
/// Called only in runner-direct mode, on `dir` being [`stage_binaries`](super::images::stage_binaries)'s
/// staging directory (this suite and the staged copy share a filesystem, so
/// writing directly there is correct); a remote run sends the same file
/// through the agent ([`write_remote_settings`]).
pub(super) fn write_settings(dir: &Path, settings: &Settings) -> io::Result<()> {
    verbatim_config::save(&mut RealDisk, dir, settings)
        .map_err(|error| io::Error::other(error.to_string()))
}

/// The synthesizer every run selects.
const ESPEAK_ID: &str = "espeak";

#[cfg(test)]
mod tests {
    use verbatim_config::themes::find_theme;
    use verbatim_config::{FileRead, Loaded};
    use verbatim_recording::files::Disk;
    use verbatim_scenario::scenario::Scenario;

    use super::*;
    use crate::scenario::tests::temp_dir;

    /// A broken file is written as it is, and an earlier run's backup is gone.
    #[test]
    fn a_broken_file_is_written_whole_with_no_earlier_backup() {
        let dir = temp_dir("settings-broken");
        let backup = dir.join(ConfigStore::BACKUP_FILE);
        fs::write(&backup, "older").expect("an older backup");
        let file = SettingsFile::Broken("locale = [not valid".to_owned());
        let given = Given {
            theme: None,
            settings: &[],
            file: &file,
        };
        write_given(&dir, given).expect("writes");
        let written = fs::read_to_string(dir.join(ConfigStore::SETTINGS_FILE)).expect("reads");
        assert_eq!(written, "locale = [not valid");
        assert!(!backup.exists());
        // With no backup there to remove either.
        write_given(&dir, given).expect("writes again");
        assert!(hold(&dir, &file).expect("holds nothing").is_none());
    }

    /// While an unwritable file is held it is read as ever and Verbatim's save fails,
    /// leaving it whole; once let go of it is written.
    #[test]
    fn an_unwritable_file_refuses_a_save_until_it_is_let_go() {
        let dir = temp_dir("settings-unwritable");
        let file = SettingsFile::Unwritable;
        let given = Given {
            theme: None,
            settings: &[],
            file: &file,
        };
        write_given(&dir, given).expect("writes");
        let path = dir.join(ConfigStore::SETTINGS_FILE);
        let before = fs::read(&path).expect("reads");
        let held = hold(&dir, &file).expect("holds");
        assert!(held.is_some());
        let saves = || verbatim_config::save(&mut RealDisk, &dir, &Settings::default());
        saves().expect_err("the file is held");
        assert_eq!(fs::read(&path).expect("reads while held"), before);
        drop(held);
        saves().expect("saves");
        assert_ne!(fs::read(&path).expect("reads"), before);
    }

    #[test]
    fn write_settings_writes_fixed_settings_never_a_merge_of_existing_state() {
        let dir = temp_dir("configure-synth");
        // Seed a pre-existing settings.toml carrying state a load-modify-save
        // would have carried forward (a different locale, a different
        // synthesizer) so this test would fail if write_settings ever
        // starts loading instead of building fresh.
        fs::write(
            dir.join(ConfigStore::SETTINGS_FILE),
            "locale = \"de\"\n[speech]\nsynthesizer = \"onecore\"\n",
        )
        .expect("seed a pre-existing settings.toml");

        write_settings(&dir, &Settings::for_e2e("capture")).expect("writes fixed settings");

        let read = Loaded::of(&dir, fs::read(dir.join(ConfigStore::SETTINGS_FILE)));
        let Loaded::File(FileRead { settings, .. }) = read else {
            panic!("reloads what write_settings wrote: {read:?}");
        };
        assert_eq!(settings, Settings::for_e2e("capture"));
        assert_eq!(
            settings.locale, None,
            "the pre-existing locale must not survive: write_settings never loads existing state"
        );
    }

    #[test]
    fn a_run_has_its_scenario_s_theme_alone_and_the_next_run_has_none_of_it() {
        let run = |theme, set: &[Saved]| run_settings(theme, set).expect("settings");
        let mut plain = Settings::for_e2e(ESPEAK_ID);
        assert_eq!(run(None, &[]), plain);
        let text =
            "setting reader.delayed_character_descriptions true\nbody\ntype a\n  until handled";
        let set = Scenario::parse("describes", text).expect("parses").settings;
        plain.reader.delayed_character_descriptions = true;
        assert_eq!(run(None, &set), plain);
        let beside = temp_dir("a-theme");
        let theme = beside.join("loud");
        fs::create_dir(&theme).expect("a theme's folder");
        fs::write(theme.join("theme.toml"), "id = \"loud\"").expect("a manifest");
        let settings = run(Some(&theme), &[]);

        let stage = temp_dir("a-stage");
        let themes = stage.join(ConfigStore::THEMES_DIR);
        fs::create_dir_all(themes.join("loud")).expect("an earlier run's theme");
        fs::write(themes.join("loud").join("old.wav"), "").expect("an earlier run's sound");
        stage_theme(&stage, Some(&theme)).expect("stages");
        let found = find_theme(&mut Disk, &themes, &settings.theme.id);
        assert_eq!(found.expect("Verbatim finds it").theme.id, "loud");
        assert!(!themes.join("loud").join("old.wav").exists());
        stage_theme(&stage, None).expect("stages none");
        assert!(!themes.exists());
    }
}
