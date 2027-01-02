//! `cargo xtask clean-targets [--dry-run]`: deletes the build folder,
//! `target`, of every git worktree whose work is on main, clears the main
//! checkout's stale build output ([`main_tree`]), and says how much space
//! each freed; and deletes the old folders that tests left in the system's
//! temp folder and in this checkout's `target/tmp` ([`verbatim_test_temp::clean`]), and says how many.
//!
//! A worktree's work is on main when its branch's tip, or its HEAD when
//! it has no branch, is an ancestor of `main` or of `origin/main`; a
//! worktree whose branch no longer exists is cleaned too. Every other
//! worktree's `target` is kept: the main one's, which [`main_tree`] clears
//! instead, and the one this command runs from, also
//! through a link to either's folder, a locked one (an agent's, or the build
//! worktree's, whose warm `target` is kept), one whose folder is gone, and
//! one with a commit on main from neither. Nothing else outside a `target`
//! folder is deleted, no worktree or branch is, and a `target` that is a
//! link is left alone.
//!
//! A `target` in use, a worktree's or the main checkout's, is kept, and what
//! uses it is printed ([`in_use`]); of the tests' folders, each in use is kept.
//!
//! With `--unused` it does none of this, and deletes from the `target` of the
//! worktree it runs from the build output no usual command uses ([`unused`]).

mod in_use;
mod main_tree;
mod unused;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use in_use::Use;

/// One worktree, as `git worktree list --porcelain` gives it.
#[derive(Debug, PartialEq, Eq)]
struct Worktree {
    path: PathBuf,
    /// The commit it has checked out; a bare repository has none.
    head: Option<String>,
    /// Its branch's full name, `refs/heads/...`; a detached HEAD has none.
    branch: Option<String>,
    /// Why it is locked, empty when no reason was given; `None` when it is
    /// not locked.
    locked: Option<String>,
    /// Whether git says its folder is gone.
    prunable: bool,
}

/// The worktrees `porcelain`, `git worktree list --porcelain`'s output,
/// lists, the main one first, as git lists it.
fn parse(porcelain: &str) -> Vec<Worktree> {
    let mut worktrees = Vec::new();
    for block in porcelain.split("\n\n") {
        let mut worktree: Option<Worktree> = None;
        for line in block.lines() {
            let (key, value) = line.split_once(' ').unwrap_or((line, ""));
            if key == "worktree" {
                worktree = Some(Worktree {
                    path: PathBuf::from(value),
                    head: None,
                    branch: None,
                    locked: None,
                    prunable: false,
                });
                continue;
            }
            let Some(worktree) = worktree.as_mut() else {
                continue;
            };
            match key {
                "HEAD" => worktree.head = Some(value.to_owned()),
                "branch" => worktree.branch = Some(value.to_owned()),
                "locked" => worktree.locked = Some(value.to_owned()),
                "prunable" => worktree.prunable = true,
                // `bare` and `detached` leave the fields above unset, which
                // is what they mean.
                "bare" | "detached" => {}
                unknown => eprintln!(
                    "xtask clean-targets: git's worktree list has a line this command does not know, ignored: {unknown}"
                ),
            }
        }
        worktrees.extend(worktree);
    }
    worktrees
}

/// What to do with a worktree's `target`.
#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    /// Its work is on main: delete its `target`.
    Clean,
    /// Keep it, for this reason.
    Keep(String),
}

/// The verdict on the worktree `worktree`, whose folder is neither the
/// main worktree's nor the current one's ([`shared_folder`]): `on_main`
/// says whether a commit is an ancestor of main.
fn verdict(
    root: &Path,
    worktree: &Worktree,
    on_main: &impl Fn(&str) -> Result<bool, String>,
) -> Result<Verdict, String> {
    if let Some(reason) = &worktree.locked {
        return Ok(Verdict::Keep(
            format!("locked {reason}").trim_end().to_owned(),
        ));
    }
    if worktree.prunable {
        return Ok(Verdict::Keep("its folder is gone".to_owned()));
    }
    let commit = match (&worktree.branch, &worktree.head) {
        (Some(branch), _) => match resolve(root, branch)? {
            Some(tip) => tip,
            // Its build output is all that is judged, and nothing is left
            // to keep it for.
            None => return Ok(Verdict::Clean),
        },
        (None, Some(head)) => head.clone(),
        (None, None) => return Ok(Verdict::Keep("it has no commit checked out".to_owned())),
    };
    if on_main(&commit)? {
        Ok(Verdict::Clean)
    } else {
        Ok(Verdict::Keep(format!(
            "{} has commits not on main",
            worktree.branch.as_deref().unwrap_or("its HEAD")
        )))
    }
}

/// Why the worktree at `path` must be kept because its folder, through any
/// link, is the main worktree's, `main`, or the one this command runs
/// from, `here`, both canonical: `None` when it is neither, or when its
/// folder cannot be read, which the verdict's gone-folder rule then meets.
fn shared_folder(path: &Path, main: &Path, here: &Path) -> Option<&'static str> {
    let path = fs::canonicalize(path).ok()?;
    if path == main {
        Some("its folder is the main worktree's")
    } else if path == here {
        Some("this command runs from it")
    } else {
        None
    }
}

/// The commit `name` names, or `None` when it names none.
fn resolve(root: &Path, name: &str) -> Result<Option<String>, String> {
    let (code, out) = git(root, &["rev-parse", "--verify", "--quiet", name])?;
    match code {
        0 => Ok(Some(out.trim().to_owned())),
        1 => Ok(None),
        other => Err(format!("git rev-parse {name} exited with {other}")),
    }
}

/// Runs git in `root`; returns its exit code and what it printed.
fn git(root: &Path, git_args: &[&str]) -> Result<(i32, String), String> {
    let output = Command::new("git")
        .args(git_args)
        .current_dir(root)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .output()
        .map_err(|error| format!("could not run git: {error}"))?;
    let code = output
        .status
        .code()
        .ok_or_else(|| format!("git {} was ended by a signal", git_args.join(" ")))?;
    Ok((code, String::from_utf8_lossy(&output.stdout).into_owned()))
}

/// The bytes of every file under `folder`, not following links.
fn size(folder: &Path) -> std::io::Result<u64> {
    let mut total = 0;
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            // A link is deleted, not what it points at, so frees nothing.
        } else if kind.is_dir() {
            total += size(&entry.path())?;
        } else {
            total += entry.metadata()?.len();
        }
    }
    Ok(total)
}

/// `bytes` in gigabytes, to a tenth.
fn gigabytes(bytes: u64) -> String {
    // Tenths of a gigabyte, so the division is exact enough in integers.
    let tenths = bytes / 100_000_000;
    format!("{}.{} GB", tenths / 10, tenths % 10)
}

/// Runs the command.
pub fn run(rest: &[String]) -> ExitCode {
    let Some(Options { unused, dry_run }) = options(rest) else {
        eprintln!("usage: cargo xtask clean-targets [--unused] [--dry-run]");
        return ExitCode::from(2);
    };
    let root = crate::workspace_root();
    let cleaned = if unused {
        unused::run(root, dry_run)
    } else {
        everywhere(root, dry_run)
    };
    match cleaned {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("xtask clean-targets: {error}");
            ExitCode::FAILURE
        }
    }
}

/// What the command line asks for.
#[derive(Debug, Default, PartialEq, Eq)]
struct Options {
    unused: bool,
    dry_run: bool,
}

/// The options in `rest`, or `None` for one not known or given twice.
fn options(rest: &[String]) -> Option<Options> {
    let mut options = Options::default();
    for option in rest {
        let given = match option.as_str() {
            "--unused" => &mut options.unused,
            "--dry-run" => &mut options.dry_run,
            _ => return None,
        };
        if std::mem::replace(given, true) {
            return None;
        }
    }
    Some(options)
}

/// The command without `--unused`, from the checkout at `root`: returns
/// whether every deletion succeeded.
fn everywhere(root: &Path, dry_run: bool) -> Result<bool, String> {
    // Cargo's folder for tests' own files (`CARGO_TARGET_TMPDIR`), once a build made it.
    let tests = root.join("target").join("tmp");
    let temps = [std::env::temp_dir(), tests];
    let mut temps = temps.iter().filter(|temp| temp.is_dir());
    temps
        .try_for_each(|temp| test_folders(temp, dry_run))
        .and_then(|()| clean(root, dry_run))
}

/// Deletes, or with `dry_run` counts, the old folders tests left in `temp`.
fn test_folders(temp: &Path, dry_run: bool) -> Result<(), String> {
    let folders = verbatim_test_temp::clean(temp, std::time::SystemTime::now(), dry_run)
        .map_err(|error| format!("old test folders in {}: {error}", temp.display()))?;
    let verb = if dry_run { "would delete" } else { "deleted" };
    println!("{verb} {folders} old test folders in {}", temp.display());
    Ok(())
}

/// Deletes, or with `dry_run` lists, the `target` of each worktree whose
/// work is on main; returns whether every deletion succeeded.
fn clean(root: &Path, dry_run: bool) -> Result<bool, String> {
    let (code, listing) = git(root, &["worktree", "list", "--porcelain"])?;
    if code != 0 {
        return Err(format!("git worktree list exited with {code}"));
    }
    let mains: Vec<String> = ["refs/heads/main", "refs/remotes/origin/main"]
        .into_iter()
        .map(|name| resolve(root, name))
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .flatten()
        .collect();
    if mains.is_empty() {
        return Err("neither main nor origin/main exists".to_owned());
    }
    let on_main = |commit: &str| -> Result<bool, String> {
        for main in &mains {
            let (code, _) = git(root, &["merge-base", "--is-ancestor", commit, main])?;
            match code {
                0 => return Ok(true),
                1 => {}
                other => return Err(format!("git merge-base exited with {other}")),
            }
        }
        Ok(false)
    };
    let worktrees = parse(&listing);
    let canonical = |path: &Path| {
        fs::canonicalize(path).map_err(|error| format!("{}: {error}", path.display()))
    };
    let here = canonical(root)?;
    let main_path = &worktrees
        .first()
        .ok_or("git listed no worktree, not even the main one")?
        .path;
    let main = canonical(main_path)?;
    let mut freed = 0;
    let mut succeeded = true;
    // The first is the main worktree, whose `target` is cleared below.
    for worktree in worktrees.iter().skip(1) {
        let shown = worktree.path.display();
        if let Some(reason) = shared_folder(&worktree.path, &main, &here) {
            println!("kept {shown}: {reason}");
            continue;
        }
        let reason = match verdict(root, worktree, &on_main)? {
            Verdict::Keep(reason) => reason,
            Verdict::Clean => {
                let target = worktree.path.join("target");
                let is_folder = fs::symlink_metadata(&target)
                    .is_ok_and(|data| data.is_dir() && !data.file_type().is_symlink());
                if !is_folder {
                    println!("{shown}: on main, no target folder");
                    continue;
                }
                let _locks = match in_use::ask(&target)? {
                    Use::Free(locks) => locks,
                    Use::InUse(reason) => {
                        println!("kept {}: {reason}", target.display());
                        continue;
                    }
                };
                let (bytes, deleted) = main_tree::delete(std::slice::from_ref(&target), dry_run)?;
                if deleted {
                    let verb = if dry_run { "would delete" } else { "deleted" };
                    println!("{verb} {}: {}", target.display(), gigabytes(bytes));
                }
                freed += bytes;
                succeeded &= deleted;
                continue;
            }
        };
        println!("kept {shown}: {reason}");
    }
    let (main_freed, main_succeeded) = main_tree::clean(main_path, dry_run)?;
    freed += main_freed;
    succeeded &= main_succeeded;
    let verb = if dry_run { "would free" } else { "freed" };
    println!("xtask clean-targets: {verb} {}", gigabytes(freed));
    Ok(succeeded)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git_tests::GitRepository;
    use std::fs::File;

    /// Each option is known, in any order and once; anything else is
    /// refused.
    #[test]
    fn only_the_known_options_are_taken() {
        let read = |given: &[&str]| {
            let given: Vec<String> = given.iter().map(|one| (*one).to_owned()).collect();
            options(&given).map(|options| (options.unused, options.dry_run))
        };
        assert_eq!(read(&[]), Some((false, false)));
        assert_eq!(read(&["--dry-run"]), Some((false, true)));
        assert_eq!(read(&["--unused"]), Some((true, false)));
        assert_eq!(read(&["--unused", "--dry-run"]), Some((true, true)));
        assert_eq!(read(&["--dry-run", "--unused"]), Some((true, true)));
        assert_eq!(read(&["--unused", "--unused"]), None);
        assert_eq!(read(&["--all"]), None);
        assert_eq!(read(&["--unused", "extra"]), None);
    }

    /// Each block is one worktree, with its branch, a detached HEAD, a
    /// lock with or without its reason, and a gone folder read as git
    /// writes them.
    #[test]
    fn the_porcelain_listing_is_read_block_by_block() {
        let listing = "\
worktree F:/v
HEAD aaa
branch refs/heads/main

worktree F:/v/.claude/worktrees/agent-1
HEAD bbb
branch refs/heads/worktree-agent-1
locked claude agent agent-1 (pid 11604)

worktree F:/v/build
HEAD ccc
detached
locked

worktree F:/gone
HEAD ddd
branch refs/heads/gone
prunable gitdir file points to non-existent location

";
        let worktrees = parse(listing);
        assert_eq!(
            worktrees,
            [
                Worktree {
                    path: PathBuf::from("F:/v"),
                    head: Some("aaa".to_owned()),
                    branch: Some("refs/heads/main".to_owned()),
                    locked: None,
                    prunable: false,
                },
                Worktree {
                    path: PathBuf::from("F:/v/.claude/worktrees/agent-1"),
                    head: Some("bbb".to_owned()),
                    branch: Some("refs/heads/worktree-agent-1".to_owned()),
                    locked: Some("claude agent agent-1 (pid 11604)".to_owned()),
                    prunable: false,
                },
                Worktree {
                    path: PathBuf::from("F:/v/build"),
                    head: Some("ccc".to_owned()),
                    branch: None,
                    locked: Some(String::new()),
                    prunable: false,
                },
                Worktree {
                    path: PathBuf::from("F:/gone"),
                    head: Some("ddd".to_owned()),
                    branch: Some("refs/heads/gone".to_owned()),
                    locked: None,
                    prunable: true,
                },
            ]
        );
    }

    /// In a real repository: a merged branch's worktree and a deleted
    /// branch's are cleaned; a branch ahead of main, a detached HEAD ahead
    /// of it and a locked worktree are kept, and a `target` that is a
    /// junction is left with what it points at; the main checkout's stale
    /// build output is cleared.
    #[test]
    fn only_work_on_main_unlocked_and_elsewhere_is_cleaned() {
        let temp = verbatim_test_temp::TempFolder::new("xtask-clean-targets");
        let root = temp.path().join("main");
        fs::create_dir_all(&root).expect("make the repository's folder");
        let repository = GitRepository::new(&root, "main");
        repository.commit("base");
        for branch in ["merged", "ahead", "deleted"] {
            repository.git(&["branch", branch]);
        }
        repository.commit("main moves on");
        let tree = |name: &str| temp.path().join(name);
        for (name, args) in [
            ("merged", vec!["merged"]),
            ("ahead", vec!["ahead"]),
            ("locked", vec!["-b", "locked"]),
            ("detached", vec!["--detach", "main"]),
            ("deleted", vec!["deleted"]),
        ] {
            let path = tree(name).to_string_lossy().into_owned();
            let mut command = vec!["worktree", "add", "--quiet", path.as_str()];
            command.extend(args);
            repository.git(&command);
        }
        GitRepository(&tree("ahead")).commit("ahead");
        GitRepository(&tree("detached")).commit("own");
        let locked = tree("locked").to_string_lossy().into_owned();
        repository.git(&["worktree", "lock", "--reason", "build", &locked]);
        // A branch deleted under its worktree, which is cleaned.
        repository.git(&["update-ref", "-d", "refs/heads/deleted"]);

        let (_, listing) = git(&root, &["worktree", "list", "--porcelain"]).expect("git runs");
        let main = resolve(&root, "refs/heads/main")
            .expect("git runs")
            .expect("main");
        let on_main = |commit: &str| -> Result<bool, String> {
            let (code, _) = git(&root, &["merge-base", "--is-ancestor", commit, &main])?;
            Ok(code == 0)
        };
        let mut verdicts: Vec<(String, Verdict)> = parse(&listing)
            .iter()
            .skip(1)
            .map(|worktree| {
                let name = worktree
                    .path
                    .file_name()
                    .expect("a worktree has a name")
                    .to_string_lossy()
                    .into_owned();
                let verdict = verdict(&root, worktree, &on_main).expect("git runs");
                (name, verdict)
            })
            .collect();
        // git lists worktrees in no order this test relies on.
        verdicts.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(
            verdicts,
            [
                (
                    "ahead".to_owned(),
                    Verdict::Keep("refs/heads/ahead has commits not on main".to_owned())
                ),
                ("deleted".to_owned(), Verdict::Clean),
                (
                    "detached".to_owned(),
                    Verdict::Keep("its HEAD has commits not on main".to_owned())
                ),
                (
                    "locked".to_owned(),
                    Verdict::Keep("locked build".to_owned())
                ),
                ("merged".to_owned(), Verdict::Clean),
            ]
        );
        // The whole command deletes only the cleaned worktrees' `target`
        // folders, and with `--dry-run` nothing.
        let names = ["main", "merged", "ahead", "locked", "detached", "deleted"];
        for name in names {
            temp.write(&format!("{name}/target/debug/built"), "1234");
        }
        // The main checkout's profile, which is cleared but for its lock.
        let main_lock = temp.write("main/target/debug/.cargo-lock", "");
        // A worktree on main whose `target` is a junction to a folder
        // elsewhere: the junction is kept, and so is what it points at.
        let linked = tree("linked").to_string_lossy().into_owned();
        repository.git(&["worktree", "add", "--quiet", "--detach", &linked, "main"]);
        let elsewhere = temp.path().join("elsewhere");
        temp.write("elsewhere/built", "1234");
        verbatim_test_temp::junction(&tree("linked").join("target"), &elsewhere);
        assert!(clean(&root, true).expect("the dry run runs"));
        for name in names {
            assert!(tree(name).join("target").exists(), "{name}");
        }
        assert!(
            tree("main").join("target/debug/built").exists(),
            "a dry run keeps the main checkout's build"
        );
        assert!(clean(&root, false).expect("the cleaning runs"));
        assert!(!tree("main").join("target/debug/built").exists());
        assert!(main_lock.exists());
        for name in names {
            let cleaned = name == "merged" || name == "deleted";
            assert_eq!(!tree(name).join("target").exists(), cleaned, "{name}");
            assert!(tree(name).join(".git").exists(), "{name}");
        }
        assert!(
            fs::symlink_metadata(tree("linked").join("target")).is_ok(),
            "the junction is kept"
        );
        assert_eq!(
            fs::read_to_string(elsewhere.join("built")).expect("the junction's folder survives"),
            "1234"
        );
    }

    /// The `target` of a worktree whose work is on main is kept while a build
    /// holds its lock, and while a program inside it runs, and so is the main
    /// checkout's; once neither is so, each is cleaned.
    #[test]
    fn a_target_in_use_is_kept() {
        let temp = verbatim_test_temp::TempFolder::new("xtask-clean-targets-in-use");
        let root = temp.path().join("main");
        fs::create_dir_all(&root).expect("make the repository's folder");
        let repository = GitRepository::new(&root, "main");
        repository.commit("base");
        let tree = |name: &str| temp.path().join(name);
        for name in ["building", "running"] {
            let path = tree(name).to_string_lossy().into_owned();
            repository.git(&["worktree", "add", "--quiet", "--detach", &path]);
        }
        let built = |name: &str| tree(name).join("target/debug/sounds/a.wav");
        for name in ["main", "building", "running"] {
            temp.write(&format!("{name}/target/debug/sounds/a.wav"), "1234");
            temp.write(&format!("{name}/target/debug/.cargo-lock"), "");
        }
        // A program that runs until its input ends.
        let start = |name: &str| {
            let sort = Path::new(&std::env::var_os("SystemRoot").expect("Windows' folder"))
                .join("System32/sort.exe");
            let program = tree(name).join("target/debug/reader.exe");
            fs::copy(sort, &program).expect("copy a program");
            Command::new(program)
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::null())
                .spawn()
                .expect("start the program")
        };
        let programs = [start("main"), start("running")];
        let lock = File::options()
            .write(true)
            .open(tree("building").join("target/debug/.cargo-lock"))
            .expect("open the lock");
        lock.lock().expect("hold the lock");

        for dry_run in [true, false] {
            assert!(clean(&root, dry_run).expect("the cleaning runs"));
            for name in ["main", "building", "running"] {
                assert!(built(name).exists(), "{name} is in use");
            }
        }
        match in_use::ask(&tree("running").join("target")).expect("the processes are read") {
            Use::InUse(reason) => assert!(reason.contains("reader.exe"), "{reason}"),
            free @ Use::Free(_) => panic!("{free:?}"),
        }

        drop(lock);
        for mut program in programs {
            // Waiting closes its input first.
            program.wait().expect("the program ends");
        }
        assert!(clean(&root, false).expect("the cleaning runs"));
        assert!(!built("main").exists());
        for name in ["building", "running"] {
            assert!(!tree(name).join("target").exists(), "{name}");
        }
    }

    /// A worktree whose folder is a link to the main worktree's, or to the
    /// current one's, is kept; any other is judged.
    #[test]
    fn a_folder_linked_to_the_main_or_current_worktree_is_kept() {
        let temp = verbatim_test_temp::TempFolder::new("xtask-clean-targets-shared");
        let main = temp.path().join("main");
        let here = temp.path().join("here");
        let other = temp.path().join("other");
        for folder in [&main, &here, &other] {
            fs::create_dir_all(folder).expect("make a folder");
        }
        verbatim_test_temp::junction(&temp.path().join("to-main"), &main);
        verbatim_test_temp::junction(&temp.path().join("to-here"), &here);
        let main = fs::canonicalize(&main).expect("canonical main");
        let here = fs::canonicalize(&here).expect("canonical here");
        assert_eq!(
            shared_folder(&temp.path().join("to-main"), &main, &here),
            Some("its folder is the main worktree's")
        );
        assert_eq!(
            shared_folder(&temp.path().join("to-here"), &main, &here),
            Some("this command runs from it")
        );
        assert_eq!(shared_folder(&other, &main, &here), None);
    }
}
