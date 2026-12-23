//! A run's settings and theme, written beside its executables.

use std::path::{Path, PathBuf};
use std::{fs, io};

use verbatim_config::{ConfigStore, Settings};

use crate::agent_client::AgentClient;

/// The settings a run writes: [`Settings::for_e2e`] selecting eSpeak NG
/// ([`ESPEAK_ID`]), and the theme in the folder `theme`, if the scenario has
/// one, by its folder's name.
pub(super) fn run_settings(theme: Option<&Path>) -> Settings {
    let mut settings = Settings::for_e2e(ESPEAK_ID);
    if let Some(id) = theme.and_then(Path::file_name) {
        settings.theme.id = id.to_string_lossy().into_owned();
    }
    settings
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

/// Writes the `settings.toml` of a remote run's Verbatim and its `theme`, in
/// `exe_dir` on the agent's machine: serialized here exactly as
/// [`write_settings`] writes it, into a directory of this process's own,
/// and sent through the agent.
pub(super) fn write_remote_settings(
    agent: &mut AgentClient,
    exe_dir: &str,
    theme: Option<&Path>,
) -> io::Result<()> {
    let local = verbatim_test_temp::TempFolder::create("e2e-settings")?;
    write_settings(&local, run_settings(theme))?;
    let contents = fs::read(local.join(ConfigStore::SETTINGS_FILE))?;
    local.remove()?;
    agent.write_file(
        &format!(r"{exe_dir}\{}", ConfigStore::SETTINGS_FILE),
        &contents,
    )?;
    agent.delete_folder(&format!(r"{exe_dir}\{}", ConfigStore::THEMES_DIR))?;
    for (path, contents) in theme_files(theme)? {
        agent.write_file(&format!(r"{exe_dir}\{}", path.display()), &contents)?;
    }
    Ok(())
}

/// Writes `settings.toml` in `dir` as `settings`, normally
/// [`run_settings`]'s fixed shape. Never a load-modify-save
/// of whatever settings already sit in `dir`: builds the store from
/// [`Settings::for_e2e`] directly ([`ConfigStore::from_settings`]) and
/// writes it fresh, so a run's configuration can never accumulate state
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
pub(super) fn write_settings(dir: &Path, settings: Settings) -> io::Result<()> {
    let store = ConfigStore::from_settings(dir, settings);
    store.save_settings().map_err(|error| config_error(&error))
}

fn config_error(error: &verbatim_config::ConfigError) -> io::Error {
    io::Error::other(error.to_string())
}

/// The synthesizer every run selects.
const ESPEAK_ID: &str = "espeak";

#[cfg(test)]
mod tests {
    use verbatim_config::themes::find_theme;
    use verbatim_recording::files::Disk;

    use super::*;
    use crate::scenario::tests::temp_dir;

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

        write_settings(&dir, Settings::for_e2e("capture")).expect("writes fixed settings");

        let store = ConfigStore::load(&mut Disk, &dir).expect("reloads what write_settings wrote");
        assert_eq!(store.settings(), &Settings::for_e2e("capture"));
        assert_eq!(
            store.settings().locale,
            None,
            "the pre-existing locale must not survive: write_settings never loads existing state"
        );
    }

    #[test]
    fn a_run_has_its_scenario_s_theme_alone_and_the_next_run_has_none_of_it() {
        assert_eq!(run_settings(None), Settings::for_e2e(ESPEAK_ID));
        let beside = temp_dir("a-theme");
        let theme = beside.join("loud");
        fs::create_dir(&theme).expect("a theme's folder");
        fs::write(theme.join("theme.toml"), "id = \"loud\"").expect("a manifest");
        let settings = run_settings(Some(&theme));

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
