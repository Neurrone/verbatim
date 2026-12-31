//! Which units the usual commands use, asked of cargo: each command that
//! builds is run with its messages as JSON, which name the files of every
//! unit it needs, built now or before.
//!
//! The commands are read from what defines them ([`commands`]): `ci`'s parts
//! ([`Part::steps`]), programs that `cargo xtask` starts, all but `verbatim-recording-db`
//! ([`replay::command`], [`MATRIX_SCAN`]), and the aliases in `.cargo/config.toml`, which are
//! `cargo xtask` and `cargo verbatim-build`. What another command built, such
//! as a test or Clippy of one package, an end-to-end scenario's own choice of
//! packages or a coverage run, is not asked about, and goes unless a usual
//! command uses it too.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

use super::{Used, entries, holds};
use crate::ci::MATRIX_SCAN;
use crate::parts::Part;
use crate::reach::{REPLAY, Workspace};
use crate::{replay, tiers};

/// The units that the usual commands use in the workspace at `root`, whose
/// unit folders are in `build`. Each command builds what is stale.
///
/// # Errors
///
/// When a command fails, or a message cannot be read or names a file no unit
/// made.
pub(super) fn used(root: &Path, build: &Path) -> Result<Used, String> {
    let workspace = Workspace::from_metadata(&tiers::metadata(root)?)?;
    let config = root.join(".cargo").join("config.toml");
    let config = std::fs::read_to_string(&config)
        .map_err(|error| format!("could not read {}: {error}", config.display()))?;
    let mut used = Used::new();
    for command in commands(&workspace, &config)? {
        println!("asking cargo {}", command.join(" "));
        let output = Command::new(env!("CARGO"))
            .args(&command)
            .current_dir(root)
            .stderr(Stdio::inherit())
            .output()
            .map_err(|error| format!("could not run cargo: {error}"))?;
        if !output.status.success() {
            return Err(format!(
                "cargo {} failed ({})",
                command.join(" "),
                output.status
            ));
        }
        // Read before the next command, which can put another unit's program
        // in the place of this one's.
        let messages = String::from_utf8(output.stdout);
        let messages = messages.map_err(|error| format!("cargo's messages: {error}"))?;
        read(&messages, build, &mut used)?;
    }
    Ok(used)
}

/// The commands to ask, each once, in the order `ci` runs them.
fn commands(workspace: &Workspace, config: &str) -> Result<Vec<Vec<String>>, String> {
    let steps = Part::ALL
        .into_iter()
        .flat_map(|part| part.steps(workspace))
        .map(|(_, command)| command);
    let mut commands: Vec<Vec<String>> = Vec::new();
    for command in steps
        .chain([
            replay::command(REPLAY, &[]),
            replay::command(replay::E2E_COMMANDS, &[]),
            MATRIX_SCAN.map(str::to_owned).to_vec(),
        ])
        .chain(aliases(config)?)
    {
        if let Some(asked) = asked(&command)?
            && !commands.contains(&asked)
        {
            commands.push(asked);
        }
    }
    Ok(commands)
}

/// The commands that the aliases in `config`, cargo's configuration, stand
/// for.
fn aliases(config: &str) -> Result<Vec<Vec<String>>, String> {
    let config: toml::Table = config
        .parse()
        .map_err(|error| format!("cargo's configuration: {error}"))?;
    let aliases = config.get("alias").and_then(toml::Value::as_table);
    aliases
        .ok_or("cargo's configuration has no aliases")?
        .iter()
        .map(|(name, command)| {
            let command = command
                .as_str()
                .ok_or_else(|| format!("the alias {name} is not one text"))?;
            Ok(command.split_whitespace().map(str::to_owned).collect())
        })
        .collect()
}

/// The command that builds what `command` builds, running nothing, with its
/// messages as JSON; `None` for one that builds nothing of its own.
///
/// # Errors
///
/// When it is of a kind not known here, so that a new step of `ci` is given
/// its place and not left out.
fn asked(command: &[String]) -> Result<Option<Vec<String>>, String> {
    let words: Vec<&str> = command.iter().map(String::as_str).collect();
    let end = words.iter().position(|word| *word == "--");
    let (options, after) = words.split_at(end.unwrap_or(words.len()));
    let mut asked: Vec<&str> = match options {
        ["hakari" | "fmt", ..] => return Ok(None),
        // Cargo cannot build doctests without running them; what it builds
        // before it runs them is the libraries.
        ["test", rest @ .., "--doc"] => [&["build"], rest, &["--lib"]].concat(),
        ["clippy" | "build", ..] => options.to_vec(),
        ["run", rest @ ..] => [&["build"], rest].concat(),
        // What cargo-nextest itself runs to build the tests.
        ["nextest", "run", rest @ ..] => {
            let mut asked = vec!["test", "--no-run"];
            let mut rest = rest.iter();
            while let Some(option) = rest.next() {
                if matches!(*option, "--test-threads" | "-E") {
                    rest.next();
                } else {
                    asked.push(option);
                }
            }
            asked
        }
        _ => {
            return Err(format!(
                "cargo {} is not a command this knows how to ask about (xtask/src/clean_targets/unused/asking.rs)",
                command.join(" ")
            ));
        }
    };
    asked.push("--message-format=json-render-diagnostics");
    // Clippy's own arguments; those of a program are not for a build.
    if options.first() == Some(&"clippy") {
        asked.extend(after);
    }
    Ok(Some(asked.into_iter().map(str::to_owned).collect()))
}

/// Adds the units that one command's `messages` name to `used`.
fn read(messages: &str, build: &Path, used: &mut Used) -> Result<(), String> {
    let mut finished = false;
    for line in messages.lines() {
        let message: Value = serde_json::from_str(line)
            .map_err(|error| format!("cargo's message is not JSON ({error}): {line}"))?;
        let unread = || format!("cargo's message is not in the form this command knows: {line}");
        let text = |value: &Value| value.as_str().map(str::to_owned).ok_or_else(unread);
        match message["reason"].as_str() {
            Some("compiler-artifact") => {
                let package = text(&message["package_id"])?;
                // rustc compiles incrementally only what is not third-party.
                let name = package
                    .starts_with("path+")
                    .then(|| text(&message["target"]["name"]))
                    .transpose()?
                    .map(|name| name.replace('-', "_"));
                let files = message["filenames"].as_array().ok_or_else(unread)?;
                let files: Vec<PathBuf> = files
                    .iter()
                    .map(|file| text(file).map(PathBuf::from))
                    .collect::<Result<_, _>>()?;
                let units: BTreeSet<PathBuf> =
                    files.iter().filter_map(|file| unit(build, file)).collect();
                let units = if units.is_empty() {
                    let package = package_name(&package).ok_or_else(unread)?;
                    makers(&build.join(package), files.first().ok_or_else(unread)?)?
                } else {
                    units
                };
                used.extend(units.into_iter().map(|unit| (unit, name.clone())));
            }
            Some("build-script-executed") => {
                let out = text(&message["out_dir"])?;
                let unit = unit(build, Path::new(&out)).ok_or_else(unread)?;
                used.insert(unit, None);
            }
            Some("compiler-message") => {}
            Some("build-finished") => finished = message["success"] == true,
            _ => return Err(unread()),
        }
    }
    if finished {
        Ok(())
    } else {
        Err("cargo's messages do not end with a finished build".to_owned())
    }
}

/// The unit folder under `build`, `<package>/<hash>`, that `file` is in.
fn unit(build: &Path, file: &Path) -> Option<PathBuf> {
    let mut parts = file.strip_prefix(build).ok()?.components();
    Some(build.join(parts.next()?).join(parts.next()?))
}

/// A package's name, from cargo's id for it: an address, `#`, and the
/// version, with the name and `@` before it when the address does not end
/// with the name.
fn package_name(id: &str) -> Option<&str> {
    let (address, version) = id.rsplit_once('#')?;
    match version.split_once('@') {
        Some((name, _)) => Some(name),
        None => address.split('?').next()?.rsplit('/').next(),
    }
}

/// The unit folders in `package`, the folder of a package's units, that made
/// `program`, which cargo names where it put it for use and not in its
/// unit's folder. Two units can make the same bytes; both are used then.
fn makers(package: &Path, program: &Path) -> Result<BTreeSet<PathBuf>, String> {
    let read = |error| format!("could not read what made {}: {error}", program.display());
    let mut makers = BTreeSet::new();
    for (unit, _) in entries(package).map_err(read)? {
        if holds(&unit, program).map_err(read)? {
            makers.insert(unit);
        }
    }
    if makers.is_empty() {
        return Err(format!("no unit's folder has {}", program.display()));
    }
    Ok(makers)
}

#[cfg(test)]
mod tests;
