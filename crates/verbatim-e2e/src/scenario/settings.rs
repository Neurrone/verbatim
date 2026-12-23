//! A run's settings, written beside its executables.

use std::path::Path;
use std::{fs, io};

use verbatim_config::{ConfigStore, Settings};

use crate::agent_client::AgentClient;

/// The settings a run writes: [`Settings::for_e2e`] selecting eSpeak NG
/// ([`ESPEAK_ID`]), with the scenario's own `configure` applied.
pub(super) fn run_settings(configure: Option<fn(&mut Settings)>) -> Settings {
    let mut settings = Settings::for_e2e(ESPEAK_ID);
    if let Some(configure) = configure {
        configure(&mut settings);
    }
    settings
}

/// Writes `settings` as the `settings.toml` of a remote run's Verbatim, in
/// `exe_dir` on the agent's machine: serialized here exactly as
/// [`write_settings`] writes it, into a directory of this process's own,
/// and sent through the agent.
pub(super) fn write_remote_settings(
    agent: &mut AgentClient,
    exe_dir: &str,
    settings: Settings,
) -> io::Result<()> {
    let local = verbatim_test_temp::TempFolder::create("e2e-settings")?;
    write_settings(&local, settings)?;
    let contents = fs::read(local.join(ConfigStore::SETTINGS_FILE))?;
    local.remove()?;
    agent.write_file(
        &format!(r"{exe_dir}\{}", ConfigStore::SETTINGS_FILE),
        &contents,
    )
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

        let store = ConfigStore::load(&mut verbatim_recording::files::Disk, &dir)
            .expect("reloads what write_settings wrote");
        assert_eq!(store.settings(), &Settings::for_e2e("capture"));
        assert_eq!(
            store.settings().locale,
            None,
            "the pre-existing locale must not survive: write_settings never loads existing state"
        );
    }

    #[test]
    fn a_scenario_s_settings_change_only_what_it_configures() {
        assert_eq!(run_settings(None), Settings::for_e2e(ESPEAK_ID));
        let configured = run_settings(Some(|settings| {
            settings.reader.speak_terminal_passwords = true;
        }));
        let mut expected = Settings::for_e2e(ESPEAK_ID);
        expected.reader.speak_terminal_passwords = true;
        assert_eq!(configured, expected);
    }
}
