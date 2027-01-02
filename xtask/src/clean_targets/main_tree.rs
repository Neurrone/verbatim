//! The main checkout's own build output, which `clean-targets` clears too:
//! cargo never prunes a profile folder's stale units (`incremental`, and
//! `build`'s one folder per package and unit hash), so it grows until it is
//! deleted. Cargo has no command that keeps only the current units, so
//! each profile folder's contents go, except what [`select`] keeps:
//!
//! - eSpeak NG's output, slow to rebuild: its shared build,
//!   `target/espeak-ng`, the compiled data the build script copies beside
//!   the executables, `<profile>/espeak-ng-data`, and its package's unit
//!   folder, `<profile>/build/verbatim-synth-espeak`, whose output folder
//!   holds the build when its submodule has changes
//!   (`crates/verbatim-synth-espeak/build.rs`).
//! - wxWidgets' shared build, `target/wxwidgets`, the GUI's C++ library,
//!   slow to rebuild.
//! - Cargo's lock files, which this command holds while it deletes.
//! - The running command's own executable, which Windows does not let
//!   anyone delete while it runs (`cargo xtask` runs `target/debug/xtask.exe`
//!   and cargo holds no lock meanwhile).
//! - Everything outside a profile folder: logs, maps, run archives and
//!   other files that are not cargo's build output.
//!
//! A profile folder is a folder of `target`, or of a target triple's
//! folder (one with a `CACHEDIR.TAG`), that holds cargo's `.cargo-lock`.
//! Nothing is deleted while cargo builds in a profile folder (it holds the
//! profile's locks) or an end-to-end run holds `target/e2e-run.lock`
//! (`crates/verbatim-e2e/src/registry.rs`), or the command that runs several
//! holds `target/e2e-batch.lock` between them
//! (`crates/verbatim-e2e-commands/src/batch_lock.rs`); this command holds every one of
//! them, without waiting, while it deletes, so a build started meanwhile
//! waits for it.

use std::ffi::{OsStr, OsString};
use std::fs::{self, File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};

/// The lock files cargo keeps in each profile folder and holds while it
/// builds there.
const CARGO_LOCKS: [&str; 3] = [".cargo-lock", ".cargo-build-lock", ".cargo-artifact-lock"];

/// The end-to-end runner's locks, in `target`: a run's, and a batch's.
const RUN_LOCKS: [&str; 2] = ["e2e-run.lock", "e2e-batch.lock"];

/// The package whose units hold eSpeak NG's build, their folder's name in a
/// profile's `build`.
pub(super) const ESPEAK_PACKAGE: &str = "verbatim-synth-espeak";

/// One entry of a listed folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Entry {
    pub(super) name: OsString,
    /// Whether it is a folder; a link counts as a file, so it is deleted,
    /// never followed.
    pub(super) folder: bool,
}

/// Why a path under `target` is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kept {
    /// eSpeak NG's build or data.
    Espeak,
    /// wxWidgets' shared build.
    WxWidgets,
    /// A cargo lock file, held while cleaning.
    CargoLock,
    /// The running command's executable.
    Running,
    /// An entry of `target` outside every profile folder.
    NotBuildOutput,
}

impl Kept {
    fn reason(self) -> &'static str {
        match self {
            Self::Espeak => "eSpeak NG's output, slow to rebuild",
            Self::WxWidgets => "the GUI's wxWidgets build, slow to rebuild",
            Self::CargoLock => "cargo's lock",
            Self::Running => "this command runs from it",
            Self::NotBuildOutput => "not cargo's build output",
        }
    }
}

/// What [`select`] decided for a `target` folder.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Selection {
    /// The profile folders found.
    pub(super) profiles: Vec<Profile>,
    /// The paths kept, with why.
    pub(super) keep: Vec<(PathBuf, Kept)>,
}

/// A profile folder, which holds its cargo locks, and what to delete in it.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Profile {
    pub(super) path: PathBuf,
    pub(super) delete: Vec<PathBuf>,
}

/// Decides what to delete under `target`, whose folders `list` lists;
/// `running` is the running executable's path when it lies under
/// `target`.
pub(super) fn select(
    target: &Path,
    running: Option<&Path>,
    list: &mut impl FnMut(&Path) -> io::Result<Vec<Entry>>,
) -> io::Result<Selection> {
    let mut selection = Selection::default();
    for entry in list(target)? {
        let path = target.join(&entry.name);
        let kept = match entry.name.to_str() {
            Some("espeak-ng") => Some(Kept::Espeak),
            Some("wxwidgets") => Some(Kept::WxWidgets),
            _ => None,
        };
        if let Some(kept) = kept {
            selection.keep.push((path, kept));
            continue;
        }
        if !entry.folder {
            selection.keep.push((path, Kept::NotBuildOutput));
            continue;
        }
        let children = list(&path)?;
        if is_profile(&children) {
            profile(&path, &children, running, list, &mut selection)?;
        } else if has_file(&children, "CACHEDIR.TAG") {
            // A target triple's folder, holding that triple's profiles.
            for child in children {
                let child_path = path.join(&child.name);
                if child.folder {
                    let grandchildren = list(&child_path)?;
                    if is_profile(&grandchildren) {
                        profile(&child_path, &grandchildren, running, list, &mut selection)?;
                        continue;
                    }
                }
                selection.keep.push((child_path, Kept::NotBuildOutput));
            }
        } else {
            selection.keep.push((path, Kept::NotBuildOutput));
        }
    }
    Ok(selection)
}

/// Whether a folder with these entries is a cargo profile folder.
fn is_profile(children: &[Entry]) -> bool {
    has_file(children, CARGO_LOCKS[0])
}

fn has_file(children: &[Entry], name: &str) -> bool {
    children
        .iter()
        .any(|child| !child.folder && child.name == OsStr::new(name))
}

/// Selects within the profile folder `path`, whose entries are `children`.
fn profile(
    path: &Path,
    children: &[Entry],
    running: Option<&Path>,
    list: &mut impl FnMut(&Path) -> io::Result<Vec<Entry>>,
    selection: &mut Selection,
) -> io::Result<()> {
    let mut delete = Vec::new();
    for child in children {
        let child_path = path.join(&child.name);
        let name = child.name.to_str();
        let kept = if !child.folder && name.is_some_and(|name| CARGO_LOCKS.contains(&name)) {
            Some(Kept::CargoLock)
        } else if name == Some("espeak-ng-data") {
            Some(Kept::Espeak)
        } else if running == Some(child_path.as_path()) {
            Some(Kept::Running)
        } else {
            None
        };
        if let Some(kept) = kept {
            selection.keep.push((child_path, kept));
        } else if child.folder && name == Some("build") {
            // Cargo 1.100's layout, `build/<package>/<hash>`; the toolchain
            // is pinned (`rust-toolchain.toml`).
            for unit in list(&child_path)? {
                let unit_path = child_path.join(&unit.name);
                if unit.name == ESPEAK_PACKAGE {
                    selection.keep.push((unit_path, Kept::Espeak));
                } else {
                    delete.push(unit_path);
                }
            }
        } else {
            delete.push(child_path);
        }
    }
    selection.profiles.push(Profile {
        path: path.to_path_buf(),
        delete,
    });
    Ok(())
}

/// Lists `folder`'s entries, a link counting as a file.
fn list_folder(folder: &Path) -> io::Result<Vec<Entry>> {
    fs::read_dir(folder)?
        .map(|entry| {
            let entry = entry?;
            let kind = entry.file_type()?;
            Ok(Entry {
                name: entry.file_name(),
                folder: kind.is_dir() && !kind.is_symlink(),
            })
        })
        .collect()
}

/// Takes, without waiting, every cargo lock of `profiles` and the
/// end-to-end run's locks in `target`; the error names one held elsewhere.
fn take_locks(target: &Path, profiles: &[Profile]) -> Result<Vec<File>, String> {
    let paths = profiles
        .iter()
        .flat_map(|profile| CARGO_LOCKS.map(|lock| profile.path.join(lock)))
        .chain(RUN_LOCKS.map(|lock| target.join(lock)));
    let mut held = Vec::new();
    for path in paths {
        // A lock file that does not exist is held by no one.
        let file = match fs::OpenOptions::new().write(true).open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(format!("could not open {}: {error}", path.display())),
        };
        match file.try_lock() {
            Ok(()) => held.push(file),
            Err(TryLockError::WouldBlock) => {
                return Err(format!(
                    "{} is held, by a cargo build or an end-to-end run",
                    path.display()
                ));
            }
            Err(TryLockError::Error(error)) => {
                return Err(format!("could not lock {}: {error}", path.display()));
            }
        }
    }
    Ok(held)
}

/// Takes, without waiting, the same locks for the folder `target` as
/// [`clean`] does for the main checkout's; the error names one held
/// elsewhere.
pub(super) fn lock(target: &Path) -> Result<Vec<File>, String> {
    let selection = select(target, None, &mut list_folder)
        .map_err(|error| format!("could not list {}: {error}", target.display()))?;
    take_locks(target, &selection.profiles)
}

/// Clears, or with `dry_run` lists, the stale build output of the main
/// checkout at `main`; returns the bytes freed and whether every deletion
/// succeeded.
pub(super) fn clean(main: &Path, dry_run: bool) -> Result<(u64, bool), String> {
    let target = main.join("target");
    match fs::symlink_metadata(&target) {
        Ok(data) if data.is_dir() && !data.file_type().is_symlink() => {}
        Ok(_) => {
            println!("kept {}: a link or a file, left alone", target.display());
            return Ok((0, true));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            println!("{}: the main checkout has no target folder", main.display());
            return Ok((0, true));
        }
        Err(error) => return Err(format!("could not read {}: {error}", target.display())),
    }
    let running = std::env::current_exe()
        .and_then(fs::canonicalize)
        .ok()
        .zip(fs::canonicalize(&target).ok())
        .and_then(|(exe, canonical)| {
            exe.strip_prefix(&canonical)
                .ok()
                .map(|relative| target.join(relative))
        });
    let selection = select(&target, running.as_deref(), &mut list_folder)
        .map_err(|error| format!("could not list {}: {error}", target.display()))?;
    let _held = match take_locks(&target, &selection.profiles) {
        Ok(held) => held,
        Err(reason) => {
            println!(
                "kept {}: the main checkout's build output is in use, {reason}",
                target.display()
            );
            return Ok((0, true));
        }
    };
    let mut others = 0;
    for (path, kept) in &selection.keep {
        match kept {
            Kept::CargoLock => {}
            Kept::NotBuildOutput => others += 1,
            Kept::Espeak | Kept::WxWidgets | Kept::Running => {
                println!("kept {}: {}", path.display(), kept.reason());
            }
        }
    }
    if others > 0 {
        println!(
            "kept {others} other entries of {}: {}",
            target.display(),
            Kept::NotBuildOutput.reason()
        );
    }
    let mut freed: u64 = 0;
    let mut succeeded = true;
    for profile in &selection.profiles {
        let (bytes, deleted) = delete(&profile.delete, dry_run)?;
        succeeded &= deleted;
        let verb = if dry_run { "would delete" } else { "deleted" };
        println!(
            "{verb} the stale build output in {}: {}",
            profile.path.display(),
            super::gigabytes(bytes)
        );
        freed += bytes;
    }
    Ok((freed, succeeded))
}

/// Deletes, or with `dry_run` only measures, each of `paths`; returns the
/// bytes freed and whether every deletion succeeded.
pub(super) fn delete(paths: &[PathBuf], dry_run: bool) -> Result<(u64, bool), String> {
    let mut bytes: u64 = 0;
    let mut succeeded = true;
    for path in paths {
        let size = measure(path)
            .map_err(|error| format!("could not measure {}: {error}", path.display()))?;
        if dry_run {
            bytes += size;
            continue;
        }
        match remove(path) {
            Ok(()) => bytes += size,
            Err(error) => {
                match measure(path) {
                    Ok(left) => {
                        println!(
                            "could not delete all of {} ({error}): {} left",
                            path.display(),
                            super::gigabytes(left)
                        );
                        bytes += size.saturating_sub(left);
                    }
                    Err(measure) => println!(
                        "could not delete all of {} ({error}), nor measure what is left ({measure})",
                        path.display()
                    ),
                }
                succeeded = false;
            }
        }
    }
    Ok((bytes, succeeded))
}

/// Deletes the file, folder or link at `path`, a link without what it
/// points at.
fn remove(path: &Path) -> io::Result<()> {
    if fs::symlink_metadata(path)?.is_file() {
        fs::remove_file(path)
    } else {
        fs::remove_dir_all(path)
    }
}

/// The bytes of the file or folder at `path`, not following links.
fn measure(path: &Path) -> io::Result<u64> {
    let data = fs::symlink_metadata(path)?;
    if data.is_dir() && !data.file_type().is_symlink() {
        super::size(path)
    } else {
        Ok(data.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// A listed tree: each folder's path, relative to `target`, with its
    /// entries, a name ending in `/` being a folder.
    fn tree(folders: &[(&str, &[&str])]) -> BTreeMap<PathBuf, Vec<Entry>> {
        folders
            .iter()
            .map(|(folder, entries)| {
                let entries = entries
                    .iter()
                    .map(|name| Entry {
                        name: OsString::from(name.trim_end_matches('/')),
                        folder: name.ends_with('/'),
                    })
                    .collect();
                (Path::new("target").join(folder), entries)
            })
            .collect()
    }

    fn select_in(folders: &[(&str, &[&str])], running: Option<&str>) -> Selection {
        let listed = tree(folders);
        let running = running.map(|path| Path::new("target").join(path));
        select(Path::new("target"), running.as_deref(), &mut |folder| {
            listed
                .get(folder)
                .cloned()
                .ok_or_else(|| io::Error::other(format!("{} was not listed", folder.display())))
        })
        .expect("the listed tree is read")
    }

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names
            .iter()
            .map(|name| Path::new("target").join(name))
            .collect()
    }

    /// Every profile folder's contents are deleted except eSpeak NG's
    /// output, cargo's locks and the running executable's; eSpeak NG's and
    /// wxWidgets' shared builds and everything outside a profile folder
    /// are kept, a triple's profiles cleared like the host's.
    #[test]
    fn only_profile_folders_are_cleared_and_espeak_and_wxwidgets_kept() {
        let selection = select_in(
            &[
                (
                    "",
                    &[
                        "CACHEDIR.TAG",
                        ".rustc_info.json",
                        "e2e-run.lock",
                        "espeak-ng/",
                        "wxwidgets/",
                        "map/",
                        "debug/",
                        "x86_64-unknown-linux-gnu/",
                    ],
                ),
                ("map", &["xtask.txt"]),
                (
                    "debug",
                    &[
                        ".cargo-lock",
                        ".cargo-build-lock",
                        ".cargo-artifact-lock",
                        "build/",
                        "incremental/",
                        "espeak-ng-data/",
                        "xtask.exe",
                        "xtask.pdb",
                        "verbatim.exe",
                    ],
                ),
                (
                    "debug/build",
                    &["serde/", "verbatim-synth-espeak/", "xtask/"],
                ),
                ("x86_64-unknown-linux-gnu", &["CACHEDIR.TAG", "debug/"]),
                (
                    "x86_64-unknown-linux-gnu/debug",
                    &[".cargo-lock", "build/", "incremental/"],
                ),
                (
                    "x86_64-unknown-linux-gnu/debug/build",
                    &["serde/", "verbatim-synth-espeak/"],
                ),
            ],
            Some("debug/xtask.exe"),
        );
        assert_eq!(
            selection.profiles,
            [
                Profile {
                    path: Path::new("target").join("debug"),
                    delete: paths(&[
                        "debug/build/serde",
                        "debug/build/xtask",
                        "debug/incremental",
                        "debug/xtask.pdb",
                        "debug/verbatim.exe",
                    ]),
                },
                Profile {
                    path: Path::new("target").join("x86_64-unknown-linux-gnu/debug"),
                    delete: paths(&[
                        "x86_64-unknown-linux-gnu/debug/build/serde",
                        "x86_64-unknown-linux-gnu/debug/incremental",
                    ]),
                },
            ]
        );
        let kept: Vec<(PathBuf, Kept)> = [
            ("CACHEDIR.TAG", Kept::NotBuildOutput),
            (".rustc_info.json", Kept::NotBuildOutput),
            ("e2e-run.lock", Kept::NotBuildOutput),
            ("espeak-ng", Kept::Espeak),
            ("wxwidgets", Kept::WxWidgets),
            ("map", Kept::NotBuildOutput),
            ("debug/.cargo-lock", Kept::CargoLock),
            ("debug/.cargo-build-lock", Kept::CargoLock),
            ("debug/.cargo-artifact-lock", Kept::CargoLock),
            ("debug/build/verbatim-synth-espeak", Kept::Espeak),
            ("debug/espeak-ng-data", Kept::Espeak),
            ("debug/xtask.exe", Kept::Running),
            (
                "x86_64-unknown-linux-gnu/CACHEDIR.TAG",
                Kept::NotBuildOutput,
            ),
            (
                "x86_64-unknown-linux-gnu/debug/.cargo-lock",
                Kept::CargoLock,
            ),
            (
                "x86_64-unknown-linux-gnu/debug/build/verbatim-synth-espeak",
                Kept::Espeak,
            ),
        ]
        .into_iter()
        .map(|(name, kept)| (Path::new("target").join(name), kept))
        .collect();
        assert_eq!(selection.keep, kept);
    }

    /// A folder with no `.cargo-lock` is not a profile, even named like
    /// one, and a folder with no `CACHEDIR.TAG` is not a triple's, so
    /// neither is looked into.
    #[test]
    fn a_folder_without_cargo_lock_or_cache_tag_is_not_build_output() {
        let selection = select_in(
            &[
                ("", &["release/", "aarch64-pc-windows-msvc/"]),
                ("release", &["build/", "incremental/"]),
                ("aarch64-pc-windows-msvc", &["debug/"]),
            ],
            None,
        );
        assert_eq!(selection.profiles, []);
        assert_eq!(
            selection.keep,
            [
                (Path::new("target").join("release"), Kept::NotBuildOutput),
                (
                    Path::new("target").join("aarch64-pc-windows-msvc"),
                    Kept::NotBuildOutput
                ),
            ]
        );
    }

    /// Makes a main checkout's `target` with one profile, each kept and
    /// deleted kind of entry in it; returns the profile folder.
    fn make_target(target: &Path) -> PathBuf {
        let debug = target.join("debug");
        for folder in [
            "espeak-ng/lib",
            "wxwidgets/lib",
            "logs",
            "debug/incremental/unit",
            "debug/build/serde/abc/out",
            "debug/build/verbatim-synth-espeak/def/out",
            "debug/espeak-ng-data/voices",
        ] {
            fs::create_dir_all(target.join(folder)).expect("make a folder");
        }
        for file in [
            "espeak-ng/lib/espeak-ng.lib",
            "wxwidgets/lib/wx.lib",
            "logs/run.log",
            "e2e-run.lock",
            "debug/.cargo-lock",
            "debug/incremental/unit/a",
            "debug/build/serde/abc/out/b",
            "debug/build/verbatim-synth-espeak/def/out/c",
            "debug/espeak-ng-data/voices/en",
            "debug/verbatim.exe",
        ] {
            fs::write(target.join(file), "1234").expect("write a file");
        }
        debug
    }

    /// Whether only the stale build output is gone from `target`.
    fn cleared(target: &Path) -> bool {
        let gone = [
            "debug/incremental",
            "debug/build/serde",
            "debug/verbatim.exe",
        ];
        let kept = [
            "espeak-ng/lib/espeak-ng.lib",
            "wxwidgets/lib/wx.lib",
            "logs/run.log",
            "e2e-run.lock",
            "debug/.cargo-lock",
            "debug/build/verbatim-synth-espeak/def/out/c",
            "debug/espeak-ng-data/voices/en",
        ];
        for file in kept {
            assert!(target.join(file).exists(), "{file} is kept");
        }
        let gone: Vec<bool> = gone
            .iter()
            .map(|path| !target.join(path).exists())
            .collect();
        assert!(
            gone.iter().all(|&g| g) || gone.iter().all(|&g| !g),
            "{gone:?}"
        );
        gone[0]
    }

    /// The main checkout's stale output is cleared, but not by a dry run,
    /// nor while cargo builds there or an end-to-end run holds its lock.
    #[test]
    fn the_main_checkout_is_cleared_unless_its_locks_are_held() {
        let temp = verbatim_test_temp::TempFolder::new("xtask-clean-targets-main");
        let target = temp.path().join("target");
        let debug = make_target(&target);
        assert_eq!(clean(temp.path(), true), Ok((12, true)));
        assert!(!cleared(&target), "a dry run deletes nothing");
        let locks = [
            debug.join(".cargo-lock"),
            target.join("e2e-run.lock"),
            target.join("e2e-batch.lock"),
        ];
        for lock in locks {
            let held = File::options()
                .write(true)
                .create(true)
                .truncate(false)
                .open(&lock)
                .expect("open a lock");
            held.lock().expect("hold the lock");
            assert_eq!(clean(temp.path(), false), Ok((0, true)));
            assert!(!cleared(&target), "{} is held", lock.display());
        }
        assert_eq!(clean(temp.path(), false), Ok((12, true)));
        assert!(cleared(&target));
    }

    /// A main checkout whose `target` is a junction is left alone, and so
    /// is the folder it points at.
    #[test]
    fn a_linked_target_is_left_alone() {
        let temp = verbatim_test_temp::TempFolder::new("xtask-clean-targets-linked");
        let elsewhere = temp.path().join("elsewhere");
        make_target(&elsewhere);
        let main = temp.path().join("main");
        fs::create_dir_all(&main).expect("make the main checkout");
        verbatim_test_temp::junction(&main.join("target"), &elsewhere);
        assert_eq!(clean(&main, false), Ok((0, true)));
        assert!(fs::symlink_metadata(main.join("target")).is_ok());
        assert!(!cleared(&elsewhere));
    }
}
