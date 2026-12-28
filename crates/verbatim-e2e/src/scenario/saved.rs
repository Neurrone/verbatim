//! `until saved`: that the settings file holds a setting at a value. The file
//! itself is the evidence, read by the agent as it does the caret, each time
//! Windows reports it changed: the reader's saver replaces it whole
//! (`crates/verbatim-config/src/store.rs`, `write_atomic`).

use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

use verbatim_config::{ConfigStore, Loaded};
use verbatim_scenario::scenario::Saved;

use super::ScenarioRun;
use crate::agent_client::AgentClient;

impl ScenarioRun {
    /// Refuses a step that waits for `saved` where the settings file has it
    /// already, since the step would end whatever it did.
    pub(crate) fn require_unsaved(&mut self, saved: &Saved) -> io::Result<()> {
        let file = settings_file(&self.run_dir);
        require_unsaved(&mut self.agent, &file, saved)
    }

    /// Waits up to `limit` for the settings file to have `saved`.
    pub(crate) fn wait_for_saved(&mut self, saved: &Saved, limit: Duration) -> io::Result<()> {
        let file = settings_file(&self.run_dir);
        wait_for_saved(&mut self.agent, &file, saved, limit)
    }

    /// Refuses a run after which the settings file's backup does not hold `text`.
    pub(crate) fn require_backup(&mut self, text: &str) -> io::Result<()> {
        let file = format!(r"{}\{}", self.run_dir, ConfigStore::BACKUP_FILE);
        require_backup(&mut self.agent, &file, text)
    }
}

/// The settings file of the reader launched from `run_dir`.
fn settings_file(run_dir: &str) -> String {
    format!(r"{run_dir}\{}", ConfigStore::SETTINGS_FILE)
}

/// What a read of the settings file gave, as Verbatim reads it.
fn loaded(contents: Option<Vec<u8>>) -> Loaded {
    let read = contents.ok_or_else(|| io::Error::from(io::ErrorKind::NotFound));
    Loaded::of(Path::new(""), read)
}

/// Whether the settings file has `saved`, or else what it has.
fn has(saved: &Saved, file: &Loaded) -> Result<(), String> {
    match file {
        Loaded::File(read) => match saved.found(&read.settings) {
            Some(value) if value == *saved.value() => Ok(()),
            Some(value) => Err(format!("it has {value}")),
            None => Err("it has none".to_owned()),
        },
        Loaded::Missing => Err("there is no settings file".to_owned()),
        Loaded::Unreadable(error) => Err(error.to_string()),
    }
}

fn require_unsaved(agent: &mut AgentClient, file: &str, saved: &Saved) -> io::Result<()> {
    let now = agent.wait_for_other_contents(file, None, Duration::ZERO)?;
    if has(saved, &loaded(now)).is_ok() {
        return Err(io::Error::other(format!(
            "until saved {saved}: the settings file has that as the step begins, so the step would show nothing"
        )));
    }
    Ok(())
}

fn require_backup(agent: &mut AgentClient, file: &str, text: &str) -> io::Result<()> {
    match agent.wait_for_other_contents(file, None, Duration::ZERO)? {
        Some(kept) if kept == text.as_bytes() => Ok(()),
        Some(kept) => Err(io::Error::other(format!(
            "the settings file's backup holds {:?}, not {text:?}",
            String::from_utf8_lossy(&kept)
        ))),
        None => Err(io::Error::other("the settings file has no backup")),
    }
}

fn wait_for_saved(
    agent: &mut AgentClient,
    file: &str,
    saved: &Saved,
    limit: Duration,
) -> io::Result<()> {
    let deadline = Instant::now() + limit;
    let mut seen = None;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        // Whatever changed since `seen` was read ends this at once.
        let now = agent.wait_for_other_contents(file, seen.as_deref(), left)?;
        let Err(why) = has(saved, &loaded(now.clone())) else {
            return Ok(());
        };
        if now == seen {
            return Err(io::Error::other(format!(
                "until saved {saved}: waited {limit:?}, a bound reached, and {why}"
            )));
        }
        seen = now;
    }
}

#[cfg(test)]
mod tests {
    use verbatim_config::{RealDisk, Settings};
    use verbatim_scenario::scenario::{Evidence, Scenario};
    use verbatim_test_temp::TempFolder;

    use super::*;
    use crate::run_recording::tests::agent;

    const LONG: Duration = Duration::from_secs(10);
    const SHORT: Duration = Duration::from_millis(50);

    /// What a step `until saved` eSpeak NG's `rate` waits for.
    fn rate(rate: i32) -> Saved {
        let text = format!(
            "reference none a test\nfixture text-box text=a\nbody\npress verbatim+v\n  until saved speech.synth_settings.espeak.rate {rate}\n"
        );
        let mut steps = Scenario::parse("saves", &text).expect("parses").steps;
        match steps.remove(0).until {
            Evidence::Saved(saved) => saved,
            other => panic!("{other:?}"),
        }
    }

    /// Saves eSpeak NG's `rate` in `folder` as Verbatim does.
    fn save(folder: &Path, rate: i32) {
        let text = format!("[speech.synth_settings.espeak]\nrate = {rate}\n");
        let Loaded::File(read) = loaded(Some(text.into_bytes())) else {
            panic!("{rate} is a rate");
        };
        verbatim_config::save(&mut RealDisk, folder, &read.settings).expect("saves");
    }

    /// The step before saves 90, late: only after this step's look, and the save
    /// that this one waits for, 95, comes after it.
    #[test]
    fn a_step_ends_on_the_value_it_names_and_not_on_an_earlier_save() {
        let folder = TempFolder::new("e2e-saved");
        let file = settings_file(folder.path().to_str().unwrap());
        let mut agent = agent();
        save(folder.path(), 100);
        require_unsaved(&mut agent, &file, &rate(95)).unwrap();
        save(folder.path(), 90);
        let late = wait_for_saved(&mut agent, &file, &rate(95), SHORT).unwrap_err();
        assert!(
            late.to_string().ends_with("a bound reached, and it has 90"),
            "{late}"
        );
        std::thread::scope(|scope| {
            scope.spawn(|| save(folder.path(), 95));
            wait_for_saved(&mut agent, &file, &rate(95), LONG).unwrap();
        });
    }

    /// A step whose value is there as it begins is the scenario's mistake.
    #[test]
    fn a_value_already_there_is_refused() {
        let folder = TempFolder::new("e2e-saved-already");
        let file = settings_file(folder.path().to_str().unwrap());
        save(folder.path(), 95);
        let error = require_unsaved(&mut agent(), &file, &rate(95)).unwrap_err();
        assert!(error.to_string().contains("as the step begins"), "{error}");
    }

    /// A backup is the broken file's own text, and none or another's is told of.
    #[test]
    fn a_backup_holds_the_broken_files_text() {
        let folder = TempFolder::new("e2e-backup");
        let file = folder.path().join(ConfigStore::BACKUP_FILE);
        let name = file.to_str().unwrap();
        let mut agent = agent();
        let none = require_backup(&mut agent, name, "bad").unwrap_err();
        assert!(none.to_string().ends_with("has no backup"), "{none}");
        std::fs::write(&file, "older").unwrap();
        let other = require_backup(&mut agent, name, "bad").unwrap_err();
        assert!(other.to_string().contains("holds \"older\""), "{other}");
        std::fs::write(&file, "bad").unwrap();
        require_backup(&mut agent, name, "bad").unwrap();
    }

    /// No file, one written in place and read half written, and one without the
    /// setting are each looked past, and said at the limit.
    #[test]
    fn a_file_without_the_value_is_waited_past_and_told_of() {
        let folder = TempFolder::new("e2e-saved-middle");
        let file = settings_file(folder.path().to_str().unwrap());
        let mut agent = agent();
        let mut told = || {
            let error = wait_for_saved(&mut agent, &file, &rate(95), SHORT).unwrap_err();
            error.to_string()
        };
        assert!(told().ends_with("there is no settings file"));
        std::fs::write(&file, "[speech.synth_set").unwrap();
        let half = told();
        assert!(half.contains("settings.toml"), "{half}");
        verbatim_config::save(&mut RealDisk, folder.path(), &Settings::default()).unwrap();
        assert!(told().ends_with("it has none"));
        std::fs::write(&file, "[speech.synth_set").unwrap();
        std::thread::scope(|scope| {
            scope.spawn(|| save(folder.path(), 95));
            wait_for_saved(&mut agent, &file, &rate(95), LONG).unwrap();
        });
    }
}
