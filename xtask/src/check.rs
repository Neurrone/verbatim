//! `cargo xtask check`: the fast local check, `ci`'s steps over only what
//! a branch's change reaches (`xtask/src/reach.rs`). `cargo xtask ci` stays
//! the full run, which GitHub Actions makes.
//!
//! The change is every file that differs from the merge base with
//! `origin/main` (or with the commit `--base` names), committed, staged or
//! not, and every untracked file that git does not ignore. A change to one
//! of the workspace's build settings, any manifest among them, or to a
//! file the plan cannot place, runs the whole of `ci` ([`reach::plan`]).
//! Otherwise it prints the reached packages and runs the repository
//! checks as `ci` does; then, when the change reaches a package, `ci`'s
//! cargo steps with the tests narrowed to the reached packages: rustfmt
//! and Clippy as `ci` runs them, the programs the reached packages run
//! built, the unit tests of the reached packages,
//! the doctests as `ci` runs them when a reached package has a library,
//! and the fault steps of the reached fault crates. Every cargo call keeps
//! `ci`'s package selection, so no package's features change and nothing
//! `ci` built is built again. A change of documents alone reaches no
//! package, so only the repository checks run, unless a package's code
//! names one of the documents, whose tests then run too.
//!
//! A passed check of documents alone, measured from `origin/main`, records
//! its tree as `ci` does (`xtask/src/passed_trees.rs`), so it can be pushed
//! without the whole of `ci` ([`documents_alone`]).
//!
//! Before the plan, `check` writes `target/map/<crate>.txt` for every crate
//! (`xtask/src/map.rs`), which the builder agent reads before searching.
//!
//! `cargo xtask check --commit <commit>` prints the plan for the files
//! that one commit changed, read against the working tree, and runs
//! nothing.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::{Command, ExitCode};
use std::time::Instant;

use crate::ci::{
    SERIAL_TESTS, Step, args, cargo, ci_after_metadata, logs_folder, nextest_step, programs_step,
    record_passed, repository_checks, run_steps, without_the_sim_feature,
};
use crate::passed_trees;
use crate::reach::{self, Plan, Reach, Whole, Workspace};
use crate::tiers;

/// The commit a change is measured from, unless `--base` names another.
const BASE: &str = "origin/main";

/// The commit `rest`, a command's arguments, measures a change from:
/// [`BASE`], or the one `--base <commit>` names; `None` when `rest` is
/// neither.
pub(crate) fn base_argument(rest: &[String]) -> Option<&str> {
    match rest {
        [] => Some(BASE),
        [flag, base] if flag == "--base" => Some(base.as_str()),
        _ => None,
    }
}

/// The change `check` plans for.
enum Change<'a> {
    /// The branch's since its merge base with this commit, which `check`
    /// runs.
    Branch(&'a str),
    /// This one commit's, whose plan `check` only prints.
    Commit(&'a str),
}

/// Whether a passed check of the files `changed` since the merge base with
/// `base` is enough to push their tree: there are some, each is a document,
/// and `base` is [`BASE`], whose own tree a push already needed a pass for.
/// It asks the files, not the [`Reach`], which also counts a file a package
/// only reads, such as a hook, as placed.
fn documents_alone(base: &str, changed: &[String]) -> bool {
    base == BASE && !changed.is_empty() && changed.iter().all(|file| reach::is_document(file))
}

/// Runs the check: `cargo xtask check [--base <commit>]`, or prints the
/// plan for one commit's files: `cargo xtask check --commit <commit>`.
pub fn run(rest: &[String]) -> ExitCode {
    let change = if let [flag, commit] = rest
        && flag == "--commit"
    {
        Change::Commit(commit)
    } else if let Some(base) = base_argument(rest) {
        Change::Branch(base)
    } else {
        eprintln!("usage: cargo xtask check [--base <commit> | --commit <commit>]");
        return ExitCode::from(2);
    };
    let only_plan = matches!(change, Change::Commit(_));
    let started = Instant::now();
    let root = crate::workspace_root();
    if !only_plan {
        match crate::map::write_maps(root) {
            Ok(written) => println!(
                "xtask check: wrote target/map/<crate>.txt for {} crates",
                written.len()
            ),
            Err(error) => {
                eprintln!("xtask check: {error}");
                return ExitCode::FAILURE;
            }
        }
    }
    let metadata = match tiers::metadata(root) {
        Ok(metadata) => metadata,
        Err(error) => {
            eprintln!("xtask check: {error}");
            return ExitCode::FAILURE;
        }
    };
    let planned = Workspace::from_metadata(&metadata).and_then(|workspace| {
        // The tree to record if the check passes, of documents alone.
        let (changed, to_record) = match change {
            Change::Commit(commit) => (commit_files(root, commit)?, None),
            Change::Branch(base) => {
                // Taken before the files are listed, so that a file changed
                // after the listing makes the tree differ at the end.
                let before = passed_trees::working_tree(root);
                let changed = changed_files(root, base)?;
                let alone = documents_alone(base, &changed);
                (changed, alone.then_some(before))
            }
        };
        let tracked = git(root, &["ls-files", "-z"])?;
        let untracked = git(root, &["ls-files", "--others", "--exclude-standard", "-z"])?;
        let known = reach::with_folders(
            tracked
                .split('\0')
                .chain(untracked.split('\0'))
                .chain(changed.iter().map(String::as_str))
                .filter(|file| !file.is_empty()),
        );
        let reads = reach::reads(&workspace, &reach::sources(root, &workspace)?, &known);
        let plan = reach::plan(&workspace, &reads, &changed);
        Ok((plan, workspace, to_record))
    });
    let (reach, workspace, to_record) = match planned {
        Ok((Plan::Reached(reach), workspace, to_record)) => (reach, workspace, to_record),
        Ok((Plan::Whole { because }, ..)) => {
            for why in because {
                match why {
                    Whole::Setting(file) => {
                        println!("xtask check: a build setting changed: {file}");
                    }
                    Whole::Unplaced(file) => println!(
                        "xtask check: no package holds or reads it, and it is no document: {file}"
                    ),
                }
            }
            println!("xtask check: so the whole of ci runs");
            if only_plan {
                return ExitCode::SUCCESS;
            }
            return ci_after_metadata(root, Ok(&metadata));
        }
        Err(error) => {
            eprintln!("xtask check: {error}");
            return ExitCode::FAILURE;
        }
    };
    print_reach(&reach);
    let steps = steps(&reach, &workspace);
    if only_plan {
        println!("xtask check: the repository checks, then:");
        for (name, cargo_args) in &steps {
            println!("xtask check: {name}: cargo {}", cargo_args.join(" "));
        }
        return ExitCode::SUCCESS;
    }

    let mut failed = repository_checks("check", root, Ok(&metadata));
    failed.extend(run_steps("check", &logs_folder(root), &steps, cargo));
    let took = started.elapsed().as_secs_f64();
    if failed.is_empty() {
        println!("xtask check: all steps passed ({took:.1} s)");
        if let Some(before) = to_record {
            record_passed("check", root, before);
        }
        ExitCode::SUCCESS
    } else {
        eprintln!(
            "xtask check: failed steps ({took:.1} s): {}",
            failed.join(", ")
        );
        ExitCode::FAILURE
    }
}

/// Prints the packages holding a changed file, those reading one, the
/// changed documents, and the reached packages.
fn print_reach(reach: &Reach) {
    for (package, files) in &reach.changed {
        println!("xtask check: changed in {package}: {}", files.join(", "));
    }
    for (package, files) in &reach.readers {
        println!("xtask check: read by {package}: {}", files.join(", "));
    }
    if !reach.documents.is_empty() {
        println!(
            "xtask check: documents, checked by the repository checks: {}",
            reach.documents.join(", ")
        );
    }
    println!(
        "xtask check: {} packages reached: {}",
        reach.reached.len(),
        reach
            .reached
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(", ")
    );
}

/// The changed files under `root`, from the workspace root with `/`
/// between their parts: every file whose working tree or index differs
/// from HEAD's merge base with `base`, a renamed file under both its
/// names, and every untracked file git does not ignore.
fn changed_files(root: &Path, base: &str) -> Result<Vec<String>, String> {
    changed_since(root, &merge_base(root, base)?)
}

/// The files `commit` changed from its first parent, under both names
/// when renamed.
fn commit_files(root: &Path, commit: &str) -> Result<Vec<String>, String> {
    let listing = git(
        root,
        &[
            "show",
            "--name-only",
            "--no-renames",
            "--format=",
            "-z",
            commit,
        ],
    )?;
    let files: BTreeSet<String> = listing
        .split('\0')
        .map(|file| file.trim_matches('\n'))
        .filter(|file| !file.is_empty())
        .map(str::to_owned)
        .collect();
    Ok(files.into_iter().collect())
}

/// HEAD's merge base with `base`, as the commit's full name.
pub(crate) fn merge_base(root: &Path, base: &str) -> Result<String, String> {
    Ok(git(root, &["merge-base", "HEAD", base])?.trim().to_owned())
}

/// The changed files under `root` since the commit `base`, as
/// [`changed_files`] lists them.
pub(crate) fn changed_since(root: &Path, base: &str) -> Result<Vec<String>, String> {
    let mut files = BTreeSet::new();
    for listing in [
        git(root, &["diff", "--name-only", "--no-renames", "-z", base])?,
        git(
            root,
            &[
                "diff",
                "--name-only",
                "--no-renames",
                "-z",
                "--cached",
                base,
            ],
        )?,
        git(root, &["ls-files", "--others", "--exclude-standard", "-z"])?,
    ] {
        files.extend(
            listing
                .split('\0')
                .filter(|file| !file.is_empty())
                .map(str::to_owned),
        );
    }
    Ok(files.into_iter().collect())
}

/// Runs git with `git_args` in `root`, returning what it printed.
pub(crate) fn git(root: &Path, git_args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .args(git_args)
        .current_dir(root)
        // A hook's own repository, which these name, is not `root`'s.
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .output()
        .map_err(|error| format!("could not run git: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "git {} failed ({}): {}",
            git_args.join(" "),
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    String::from_utf8(output.stdout)
        .map_err(|error| format!("git {} printed no UTF-8: {error}", git_args.join(" ")))
}

/// The cargo steps for `reach` in `workspace`: none when it reaches no
/// package, the build of the programs the reached packages declare that
/// they run before their tests, and the doctests only when a reached
/// package has a library, since only a library has doctests.
fn steps(reach: &Reach, workspace: &Workspace) -> Vec<Step> {
    let reached = &reach.reached;
    if reached.is_empty() {
        return Vec::new();
    }
    let mut steps = Vec::new();
    steps.push(("rustfmt", args(&["fmt", "--all", "--check"])));
    steps.push((
        "clippy",
        args(&[
            "clippy",
            "--workspace",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ]),
    ));
    if reached.contains("verbatim-core-rewrite") {
        steps.push(without_the_sim_feature());
    }
    let packages = reached
        .iter()
        .map(|package| format!("package(={package})"))
        .collect::<Vec<_>>()
        .join(" | ");
    steps.extend(programs_step(&workspace.programs_run_by(Some(reached))));
    steps.push(nextest_step(
        "unit tests",
        &["nextest", "run", "--no-tests=pass"],
        &format!("({packages}) & not ({SERIAL_TESTS})"),
        false,
    ));
    steps.push(nextest_step(
        "unit tests that run one at a time",
        &["nextest", "run", "--no-tests=pass"],
        &format!("({packages}) & ({SERIAL_TESTS})"),
        true,
    ));
    if !reached.is_disjoint(&workspace.libraries) {
        steps.push(("doctests", args(&["test", "--workspace", "--doc"])));
    }
    steps.extend(
        crate::ci::fault_steps()
            .into_iter()
            .filter(|(_, cargo_args)| {
                fault_package(cargo_args).is_some_and(|p| reached.contains(p))
            }),
    );
    steps
}

/// The package a fault step names with `-p`.
fn fault_package(cargo_args: &[String]) -> Option<&str> {
    let at = cargo_args.iter().position(|arg| arg == "-p")?;
    cargo_args.get(at + 1).map(String::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ci::windows_steps;
    use std::collections::BTreeMap;

    fn reach(changed: &[(&str, &str)], reached: &[&str]) -> Reach {
        let mut reach = Reach::default();
        for (package, file) in changed {
            reach
                .changed
                .entry((*package).to_owned())
                .or_insert_with(Vec::new)
                .push((*file).to_owned());
        }
        reach.reached = reached.iter().map(|name| (*name).to_owned()).collect();
        reach
    }

    fn named<'a>(steps: &'a [Step], name: &str) -> Vec<&'a [String]> {
        steps
            .iter()
            .filter(|(step, _)| *step == name)
            .map(|(_, cargo_args)| cargo_args.as_slice())
            .collect()
    }

    /// rustfmt, Clippy and the doctests run exactly as `ci` runs them, the
    /// unit tests narrowed to the reached packages by a filter over the
    /// whole workspace; the workspace-hack checks are left to `ci`, which a
    /// manifest's change runs.
    #[test]
    fn the_steps_are_cis_with_the_tests_narrowed_to_the_reached_packages() {
        let recorder = BTreeSet::from(["verbatim-recorder".to_owned()]);
        let other = BTreeSet::from(["mockapp".to_owned()]);
        let ci = windows_steps(&recorder);
        // What a reached package declares that it runs is built as `ci`
        // builds it, and nothing another package alone runs.
        let workspace = Workspace {
            libraries: BTreeSet::from(["verbatim-core-rewrite".to_owned()]),
            runs: BTreeMap::from([
                ("verbatim-scenario-replay".to_owned(), recorder),
                ("verbatim-e2e".to_owned(), other),
            ]),
            ..Workspace::default()
        };
        let leaf = steps(
            &reach(
                &[(
                    "verbatim-core-rewrite",
                    "crates/verbatim-core-rewrite/src/lib.rs",
                )],
                &["verbatim-core-rewrite", "verbatim-scenario-replay"],
            ),
            &workspace,
        );
        for same in ["rustfmt", "clippy", "programs the tests run", "doctests"] {
            assert_eq!(named(&leaf, same).len(), 1, "{same}");
            assert_eq!(named(&leaf, same), named(&ci, same), "{same}");
        }
        assert_eq!(
            named(&leaf, "unit tests"),
            [args(&[
                "nextest",
                "run",
                "--no-tests=pass",
                "--workspace",
                "-E",
                &format!(
                    "(package(=verbatim-core-rewrite) | package(=verbatim-scenario-replay)) & not ({SERIAL_TESTS})"
                ),
            ])
            .as_slice()]
        );
        assert_eq!(
            named(&leaf, "unit tests that run one at a time"),
            [args(&[
                "nextest",
                "run",
                "--no-tests=pass",
                "--workspace",
                "--test-threads",
                "1",
                "-E",
                &format!(
                    "(package(=verbatim-core-rewrite) | package(=verbatim-scenario-replay)) & ({SERIAL_TESTS})"
                ),
            ])
            .as_slice()]
        );
        assert_eq!(named(&leaf, "clippy without the sim feature").len(), 1);
        assert_eq!(named(&leaf, "workspace-hack").len(), 0);
        assert_eq!(named(&leaf, "fault clippy").len(), 0);
        assert_eq!(named(&leaf, "fault tests").len(), 0);

        let manifest = steps(
            &reach(
                &[("verbatim-gui", "crates/verbatim-gui/src/lib.rs")],
                &["verbatim-gui", "verbatim-uia"],
            ),
            &workspace,
        );
        assert_eq!(named(&manifest, "workspace-hack").len(), 0);
        assert_eq!(named(&manifest, "clippy without the sim feature").len(), 0);
        let fault_packages: BTreeSet<&str> = named(&manifest, "fault clippy")
            .into_iter()
            .chain(named(&manifest, "fault tests"))
            .filter_map(fault_package)
            .collect();
        assert_eq!(
            fault_packages,
            BTreeSet::from(["verbatim-gui", "verbatim-uia"])
        );
        assert_eq!(named(&manifest, "fault clippy").len(), 2);

        assert_eq!(steps(&Reach::default(), &workspace).len(), 0);
    }

    /// A change that reaches only programs, xtask's among them, runs no
    /// doctests, which only a library has.
    #[test]
    fn the_doctests_run_only_when_a_reached_package_has_a_library() {
        let workspace = Workspace {
            libraries: BTreeSet::from(["verbatim-model".to_owned()]),
            ..Workspace::default()
        };
        let xtask = steps(
            &reach(&[("xtask", "xtask/src/reach.rs")], &["xtask"]),
            &workspace,
        );
        assert_eq!(named(&xtask, "doctests").len(), 0);
        assert_eq!(named(&xtask, "clippy").len(), 1);
        assert_eq!(named(&xtask, "unit tests").len(), 1);
        let model = steps(
            &reach(
                &[("verbatim-model", "crates/verbatim-model/src/lib.rs")],
                &["verbatim-model", "xtask"],
            ),
            &workspace,
        );
        assert_eq!(named(&model, "doctests").len(), 1);
    }

    /// Only a change of documents, all of them and measured from
    /// `origin/main`, is pushed on `check`'s pass; a hook, a workflow and a
    /// recording are no documents, though no package holds the first two.
    #[test]
    fn only_documents_measured_from_origin_main_are_pushed_on_a_check() {
        let documents = ["CLAUDE.md", "docs/roadmap.md", "books/dev/book.toml"];
        let alone = |base: &str, files: &[&str]| {
            let files: Vec<String> = files.iter().map(|file| (*file).to_owned()).collect();
            documents_alone(base, &files)
        };
        assert!(alone(BASE, &documents));
        assert!(!alone(BASE, &[]), "nothing changed");
        assert!(!alone("HEAD~1", &documents), "another base");
        for other in [
            "xtask/src/check.rs",
            ".claude/hooks/guard_git.py",
            ".github/workflows/ci.yml",
            "crates/verbatim-core-rewrite/src/features/editable_text/scenarios/notepad_caret/recording.sqlite",
        ] {
            let mut files = documents.to_vec();
            files.insert(1, other);
            assert!(!alone(BASE, &files), "{other}");
        }
    }

    /// Runs git with `git_args` in `root`, failing the test if git fails.
    fn run_git(root: &Path, git_args: &[&str]) {
        git(root, git_args).unwrap_or_else(|error| panic!("{error}"));
    }

    /// The change is the committed, staged, unstaged and untracked files
    /// since the merge base, a rename under both names, and no ignored
    /// file, nor a file changed only on the base's side.
    #[test]
    fn the_changed_files_are_everything_since_the_merge_base_but_the_ignored() {
        let temp = verbatim_test_temp::TempFolder::new("xtask-check-changed");
        let root = temp.path();
        let write = |file: &str, text: &str| {
            let path = root.join(file);
            std::fs::create_dir_all(path.parent().expect("a file has a folder"))
                .expect("create the folder");
            std::fs::write(path, text).expect("write the file");
        };
        run_git(root, &["init", "--quiet", "--initial-branch=base"]);
        run_git(root, &["config", "user.email", "check@example.invalid"]);
        run_git(root, &["config", "user.name", "check"]);
        run_git(root, &["config", "commit.gpgsign", "false"]);
        for file in ["a.rs", "old.rs", "kept.rs", "staged.rs", "sub/dir.rs"] {
            write(file, "fn main() {}\n");
        }
        write(".gitignore", "ignored.rs\n");
        run_git(root, &["add", "."]);
        run_git(root, &["commit", "--quiet", "-m", "base"]);
        run_git(root, &["switch", "--quiet", "-c", "branch"]);
        write("committed.rs", "1\n");
        run_git(root, &["mv", "old.rs", "new.rs"]);
        run_git(root, &["add", "committed.rs"]);
        run_git(root, &["commit", "--quiet", "-m", "branch"]);
        // A commit on the base after the branch left it is not the branch's.
        run_git(root, &["switch", "--quiet", "base"]);
        write("kept.rs", "0\n");
        run_git(root, &["commit", "--quiet", "-am", "base moves on"]);
        run_git(root, &["switch", "--quiet", "branch"]);
        write("staged.rs", "2\n");
        run_git(root, &["add", "staged.rs"]);
        write("a.rs", "3\n");
        write("sub/dir.rs", "4\n");
        write("untracked.rs", "5\n");
        write("ignored.rs", "6\n");
        let changed = changed_files(root, "base").expect("git answers");
        assert_eq!(
            changed,
            [
                "a.rs",
                "committed.rs",
                "new.rs",
                "old.rs",
                "staged.rs",
                "sub/dir.rs",
                "untracked.rs",
            ]
        );
    }
}
