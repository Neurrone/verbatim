//! `cargo xtask clean-targets --unused [--dry-run]`: deletes, from the
//! `target` of the worktree it is run from, locked or not, the build output
//! that the usual commands no longer use. Cargo never prunes it: another set
//! of features, another version of a dependency and a dropped test program
//! each leave their folders behind for good.
//!
//! It asks cargo which units the usual commands use ([`asking`]), which
//! builds whatever is stale, and then deletes from `target/debug` alone:
//!
//! - the folders of `build`, one for each unit, that no command named;
//! - the folders of `incremental` that belong to no unit a command named
//!   ([`incremental`]).
//!
//! It deletes nothing when a command fails or its output cannot be read,
//! and nothing while a cargo build or an end-to-end run holds one of the
//! locks the main checkout's cleaning takes ([`main_tree::lock`]), which it
//! holds while it deletes. A running test holds none of them, so nothing may
//! run there either. A `target` with a link in the place of one of those
//! folders is refused.
//!
//! It cannot hold them while cargo runs, so another build could write there
//! between the asking and the deleting. The rule for that: every folder's
//! time of last writing is read before the asking starts and again under the
//! locks, and a folder that is new, or was written to in between, is kept.
//!
//! Also kept: eSpeak NG's unit folders, the unit the running command is
//! from, and every folder it cannot tell is unused, which it counts.
//! wxWidgets' build is outside `target/debug`. A folder deleted wrongly would
//! cost a rebuild and never give a wrong build: cargo builds a unit whose
//! folder is missing, and rustc compiles from nothing without its
//! incremental folder.

mod asking;
mod incremental;

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::main_tree;

/// The units the usual commands use, by their folders in `build`: the crate
/// whose incremental folder each has, or none for one that has none, a
/// third-party package's and a build script's run.
type Used = BTreeMap<PathBuf, Option<String>>;

/// When each folder that could be deleted was last written to.
type Written = BTreeMap<PathBuf, SystemTime>;

/// What to do with the folders of `build` and `incremental`.
#[derive(Debug, Default, PartialEq, Eq)]
struct Choice {
    /// The unused unit folders.
    units: Vec<PathBuf>,
    /// The unused incremental folders.
    incremental: Vec<PathBuf>,
    /// The folders kept because it cannot be told that they are unused.
    unsure: Vec<PathBuf>,
    /// How many are kept as new or written to since the asking started.
    changed: usize,
}

/// Deletes, or with `dry_run` lists, the unused build output of the worktree
/// at `root`; returns whether every deletion succeeded.
pub(super) fn run(root: &Path, dry_run: bool) -> Result<bool, String> {
    let running = std::env::current_exe()
        .map_err(|error| format!("could not find this command's own program: {error}"))?;
    clean(&root.join("target"), &running, dry_run, |build| {
        asking::used(root, build)
    })
}

/// [`run`] for the folder `target`, with `ask` telling the units that are
/// used in its `build` folder, and `running` the program this command is.
fn clean(
    target: &Path,
    running: &Path,
    dry_run: bool,
    ask: impl FnOnce(&Path) -> Result<Used, String>,
) -> Result<bool, String> {
    let read = |error: io::Error| format!("could not read {}: {error}", target.display());
    let debug = target.join("debug");
    // Behind a link is another folder, whose locks would not be taken.
    let [build, incremental] = ["build", "incremental"].map(|name| debug.join(name));
    for folder in [target, &debug, &build, &incremental] {
        match fs::symlink_metadata(folder) {
            Ok(data) if data.is_dir() => {}
            Ok(_) => return Err(format!("{} is a link or a file", folder.display())),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(read(error)),
        }
    }
    let before = written(&debug).map_err(read)?;
    let used = ask(&build).map_err(|error| format!("nothing deleted: {error}"))?;
    let _held = main_tree::lock(target).map_err(|error| format!("nothing deleted: {error}"))?;
    let choice = choose(&debug, running, &before, &used).map_err(read)?;

    let verb = if dry_run { "would delete" } else { "deleted" };
    let mut freed = 0;
    let mut succeeded = true;
    for (paths, folder) in [(&choice.units, &build), (&choice.incremental, &incremental)] {
        if dry_run {
            for path in paths {
                println!("would delete {}", path.display());
            }
        }
        let (bytes, deleted) = main_tree::delete(paths, dry_run)?;
        println!(
            "{verb} {} unused folders of {}: {}",
            paths.len(),
            folder.display(),
            super::gigabytes(bytes)
        );
        freed += bytes;
        succeeded &= deleted;
    }
    if dry_run {
        for path in &choice.unsure {
            println!("would keep {}: it may be used", path.display());
        }
    }
    println!(
        "kept {} folders that may be used, and {} new or written to since this command started",
        choice.unsure.len(),
        choice.changed
    );
    let verb = if dry_run { "would free" } else { "freed" };
    println!(
        "xtask clean-targets --unused: {verb} {}",
        super::gigabytes(freed)
    );
    Ok(succeeded)
}

/// Decides what to delete in the profile folder `debug`, from what was
/// `written` there `before` the asking and the units that are `used`.
fn choose(debug: &Path, running: &Path, before: &Written, used: &Used) -> io::Result<Choice> {
    let mut choice = Choice::default();
    let build = debug.join("build");
    let incremental = incremental::sort(&debug.join("incremental"), used)?;
    for (path, now) in written(debug)? {
        if used.contains_key(&path) || incremental.used.contains(&path) {
            continue;
        }
        if before.get(&path) != Some(&now) {
            choice.changed += 1;
        } else if path.starts_with(&build) && is_unit(&path) {
            if !holds(&path, running)? {
                choice.units.push(path);
            }
        } else if incremental.unused.contains(&path) {
            choice.incremental.push(path);
        } else {
            choice.unsure.push(path);
        }
    }
    Ok(choice)
}

/// Whether `path` is a unit's folder as cargo names and fills it.
fn is_unit(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.len() == 16 && name.bytes().all(|byte| byte.is_ascii_hexdigit()))
        && path.join("fingerprint").is_dir()
}

/// Whether the unit at `unit` made the program at `program`, which cargo
/// links, or copies, out of the unit's folder: whether one of its programs
/// has the same bytes.
fn holds(unit: &Path, program: &Path) -> io::Result<bool> {
    let bytes = fs::metadata(program)?.len();
    for (path, data) in entries(&unit.join("out"))? {
        if path.extension() == program.extension()
            && data.is_file()
            && data.len() == bytes
            && fs::read(&path)? == fs::read(program)?
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// When each unit folder and incremental folder of `debug` was last written
/// to, leaving out eSpeak NG's units, slow to rebuild.
fn written(debug: &Path) -> io::Result<Written> {
    let mut written = Written::new();
    for (package, data) in entries(&debug.join("build"))? {
        if package.ends_with(main_tree::ESPEAK_PACKAGE) {
            continue;
        }
        if data.is_dir() {
            for (unit, data) in entries(&package)? {
                // A unit's folders hold its files.
                written.insert(unit.clone(), last_written(&unit, &data, 2)?);
            }
        } else {
            written.insert(package, data.modified()?);
        }
    }
    for (folder, data) in entries(&debug.join("incremental"))? {
        // Each compilation makes a session, a folder in it.
        written.insert(folder.clone(), last_written(&folder, &data, 1)?);
    }
    Ok(written)
}

/// The latest time of last writing of `path`, whose metadata is `data`, and
/// of what it holds down to `depth` levels.
fn last_written(path: &Path, data: &fs::Metadata, depth: u32) -> io::Result<SystemTime> {
    let mut latest = data.modified()?;
    if depth > 0 && data.is_dir() {
        for (path, data) in entries(path)? {
            latest = latest.max(last_written(&path, &data, depth - 1)?);
        }
    }
    Ok(latest)
}

/// What `folder` holds, a link as itself; nothing when there is no `folder`.
fn entries(folder: &Path) -> io::Result<Vec<(PathBuf, fs::Metadata)>> {
    match fs::read_dir(folder) {
        Ok(entries) => entries
            .map(|entry| {
                let path = entry?.path();
                let data = fs::symlink_metadata(&path)?;
                Ok((path, data))
            })
            .collect(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests;
