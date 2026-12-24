//! `cargo xtask check`: the quick local check of what a branch changed,
//! which a landing runs before it pushes. `cargo xtask ci` is the full run,
//! which GitHub Actions makes on every push.
//!
//! The change is every file that differs from the merge base with
//! `origin/main` (or with the commit `--base` names), committed, staged or
//! not, and every untracked file that git does not ignore. A change to one
//! of the workspace's build settings or to a file the plan cannot place
//! runs the whole of `ci` ([`reach::plan`]). Otherwise it runs the
//! repository checks as `ci` does; then, when a package's code changed
//! ([`steps`]):
//!
//! - rustfmt and Clippy of the workspace, as `ci` runs them, so every
//!   dependent is still compiled;
//! - Clippy of the changed crates with a `faults` feature with it on, and
//!   of Core without its `sim` feature when Core changed;
//! - the tests and doctests of those packages and of any that read a changed
//!   file, after the programs they run are built, first the tests that run
//!   one at a time;
//! - the replay of every recording, when the change reaches the replay
//!   program ([`Reach::replays`]).
//!
//! Rust that no package holds but some read, as those that compile it by
//! `#[path]` do, counts as those packages' own. Of any other change that
//! packages only read, as a document is, there is nothing to lint, so only
//! those packages' tests run, and the replay when it reads the file (Claude,
//! 2026-12-24).
//!
//! The tests of what only depends on them, the fault tests and the
//! workspace-hack checks are left to GitHub's run (Dickson, 2026-12-24),
//! because they took most of a check's four minutes.
//!
//! A step over some packages passes `verbatim-test-features` beside them,
//! so that it builds nothing the workspace's build does not
//! (`crates/verbatim-test-features/src/lib.rs`).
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
    SERIAL_TESTS, Step, args, cargo, ci_after_metadata, fault_clippy_of, has_serial_tests,
    logs_folder, nextest_step, programs_step, repository_checks, run_steps, unit_test_filter,
    without_the_sim_feature,
};
use crate::reach::{self, Plan, Reach, Whole, Workspace};
use crate::test_features;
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
        let changed = match change {
            Change::Commit(commit) => commit_files(root, commit)?,
            Change::Branch(base) => changed_files(root, base)?,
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
        let settled = settled(root, &change, &workspace, &changed)?;
        let plan = reach::plan(&workspace, &reads, &changed, &settled);
        Ok((plan, workspace))
    });
    let (reach, workspace) = match planned {
        Ok((Plan::Reached(reach), workspace)) => (reach, workspace),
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
/// changed documents, the settled build settings, and the tested packages.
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
    if !reach.settled.is_empty() {
        println!(
            "xtask check: only comments or the workspace's own dependencies changed: {}",
            reach.settled.join(", ")
        );
    }
    println!(
        "xtask check: {} packages tested: {}",
        reach.tested.len(),
        reach
            .tested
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

/// The manifests and lock file among `changed` whose change reaches no
/// further than their own packages ([`reach::settled`]), read before and
/// after `change`. One that is missing on either side is not among them.
fn settled(
    root: &Path,
    change: &Change<'_>,
    workspace: &Workspace,
    changed: &[String],
) -> Result<BTreeSet<String>, String> {
    let members: BTreeSet<&str> = workspace.dirs.keys().map(String::as_str).collect();
    let before = match change {
        Change::Branch(base) => merge_base(root, base)?,
        Change::Commit(commit) => format!("{commit}^"),
    };
    let at = |commit: &str, file: &str| git(root, &["show", &format!("{commit}:{file}")]).ok();
    Ok(changed
        .iter()
        .filter(|file| {
            matches!(file.as_str(), "Cargo.toml" | "Cargo.lock")
                || workspace.dirs.iter().any(|(package, dir)| {
                    package != "workspace-hack" && **file == format!("{dir}/Cargo.toml")
                })
        })
        .filter(|file| {
            let after = match change {
                Change::Branch(_) => std::fs::read_to_string(root.join(file)).ok(),
                Change::Commit(commit) => at(commit, file),
            };
            at(&before, file)
                .zip(after)
                .is_some_and(|(before, after)| reach::settled(file, &before, &after, &members))
        })
        .cloned()
        .collect())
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

/// Cargo's arguments selecting `packages` and, beside them, the crate that
/// has them built as the whole workspace's build does.
fn selection(packages: &BTreeSet<String>) -> Vec<String> {
    packages
        .iter()
        .map(String::as_str)
        .chain([test_features::PACKAGE])
        .flat_map(|package| ["-p".to_owned(), package.to_owned()])
        .collect()
}

/// The cargo steps for `reach` in `workspace`, as the module's docs list
/// them: none when no package is tested, no lint or doctest when neither a
/// package nor Rust that one reads changed, and the programs the tested
/// packages declare that they run built before their tests.
fn steps(reach: &Reach, workspace: &Workspace) -> Vec<Step> {
    let tested = &reach.tested;
    if tested.is_empty() {
        return Vec::new();
    }
    let mut steps = Vec::new();
    let mut read = reach.readers.values().flatten();
    let code_changed = !reach.changed.is_empty()
        || read.any(|file| Path::new(file).extension() == Some("rs".as_ref()));
    if code_changed {
        steps.extend([
            ("rustfmt", args(&["fmt", "--all", "--check"])),
            (
                "clippy",
                args(&[
                    "clippy",
                    "--workspace",
                    "--all-targets",
                    "--",
                    "-D",
                    "warnings",
                ]),
            ),
        ]);
        steps.extend(fault_clippy_of(tested, test_features::PACKAGE));
        if tested.contains("verbatim-core-rewrite") {
            steps.push(without_the_sim_feature());
        }
    }
    let programs = workspace.programs_run_by(Some(tested));
    steps.extend(programs_step(
        &selection(&workspace.packages_of(&programs)),
        &programs,
    ));
    let nextest = ["nextest", "run", "--no-tests=pass"];
    let packages = selection(tested);
    // First, as in `ci`: [`unit_test_steps`](crate::ci::unit_test_steps).
    if has_serial_tests(tested) {
        steps.push(nextest_step(
            "unit tests that run one at a time",
            &nextest,
            &packages,
            SERIAL_TESTS,
            true,
        ));
    }
    steps.push(nextest_step(
        "unit tests",
        &nextest,
        &packages,
        &unit_test_filter(),
        false,
    ));
    if reach.replays {
        // By its program alone and no package, which has cargo turn on the
        // whole workspace's features: `--package`, as `ci` runs it, would
        // build Core and all above it again without some of them.
        steps.push((
            "scenario replay",
            args(&["run", "--quiet", "--bin", reach::REPLAY, "--"]),
        ));
    }
    let libraries: BTreeSet<String> = tested.intersection(&workspace.libraries).cloned().collect();
    if code_changed && !libraries.is_empty() {
        let mut doctests = args(&["test", "--doc"]);
        doctests.extend(selection(&libraries));
        steps.push(("doctests", doctests));
    }
    steps
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ci::windows_steps;
    use std::collections::BTreeMap;

    /// The steps for a change to `tested`, in a workspace of a library
    /// each, whose guardian runs Core's program and the recorder's.
    fn steps_for(tested: &[&str], replays: bool) -> Vec<Step> {
        steps_reached(tested, (&[], ""), replays)
    }

    /// The steps for a change to `changed`, and to the file `read` that no
    /// package holds and `readers` read, in that workspace.
    fn steps_reached(
        changed: &[&str],
        (readers, read): (&[&str], &str),
        replays: bool,
    ) -> Vec<Step> {
        let files_of = |packages: &[&str], file: &str| -> BTreeMap<String, Vec<String>> {
            let file = |package: &&str| ((*package).to_owned(), vec![file.to_owned()]);
            packages.iter().map(file).collect()
        };
        let set = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
        let owns = |package: &str, program: &str| (package.to_owned(), set(&[program]));
        let workspace = Workspace {
            libraries: set(&["verbatim-core-rewrite", "verbatim-guardian", "verbatim-uia"]),
            programs: BTreeMap::from([
                owns("verbatim-core-shell", "verbatim-core-rewrite"),
                owns("verbatim-recorder", "verbatim-recorder"),
                owns("xtask", "xtask"),
            ]),
            runs: BTreeMap::from([(
                "verbatim-guardian".to_owned(),
                set(&["verbatim-core-rewrite", "verbatim-recorder"]),
            )]),
            ..Workspace::default()
        };
        let reach = Reach {
            changed: files_of(changed, "a file"),
            readers: files_of(readers, read),
            tested: set(&[changed, readers].concat()),
            replays,
            ..Reach::default()
        };
        steps(&reach, &workspace)
    }

    /// Each step's name and arguments, on one line.
    fn lines(steps: &[Step]) -> Vec<String> {
        steps
            .iter()
            .map(|(name, cargo_args)| format!("{name}: {}", cargo_args.join(" ")))
            .collect()
    }

    fn named<'a>(steps: &'a [Step], name: &str) -> Vec<&'a [String]> {
        steps
            .iter()
            .filter(|(step, _)| *step == name)
            .map(|(_, cargo_args)| cargo_args.as_slice())
            .collect()
    }

    /// rustfmt, Clippy and Clippy without `sim` run exactly as `ci` runs
    /// them, over the workspace.
    #[test]
    fn the_lints_are_cis() {
        let ci = windows_steps(&BTreeSet::new());
        let core = steps_for(&["verbatim-core-rewrite"], true);
        for same in ["rustfmt", "clippy", "clippy without the sim feature"] {
            assert_eq!(named(&core, same).len(), 1, "{same}");
            assert_eq!(named(&core, same), named(&ci, same), "{same}");
        }
    }

    /// Core's change runs Core's tests and doctests alone, with the features
    /// crate beside it, and the replay; no other crate's tests that run one
    /// at a time, the guardian's among them, and no fault step.
    #[test]
    fn a_change_runs_the_tests_of_its_own_package() {
        assert_eq!(
            lines(&steps_for(&["verbatim-core-rewrite"], true))[3..],
            [
                format!(
                    "unit tests: nextest run --no-tests=pass -p verbatim-core-rewrite -p verbatim-test-features -E not ({SERIAL_TESTS})"
                ),
                "scenario replay: run --quiet --bin verbatim-scenario-replay --".to_owned(),
                "doctests: test --doc -p verbatim-core-rewrite -p verbatim-test-features"
                    .to_owned(),
            ]
        );
    }

    /// The guardian's change builds the programs it runs, from their own
    /// packages, then runs its tests, those that run one at a time too, and
    /// no replay.
    #[test]
    fn the_guardians_change_runs_its_tests_and_builds_what_they_run() {
        assert_eq!(
            lines(&steps_for(&["verbatim-guardian"], false))[2..],
            [
                "programs the tests run: build -p verbatim-core-shell -p verbatim-recorder -p verbatim-test-features --bin verbatim-core-rewrite --bin verbatim-recorder".to_owned(),
                format!(
                    "unit tests that run one at a time: nextest run --no-tests=pass -p verbatim-guardian -p verbatim-test-features --test-threads 1 -E {SERIAL_TESTS}"
                ),
                format!(
                    "unit tests: nextest run --no-tests=pass -p verbatim-guardian -p verbatim-test-features -E not ({SERIAL_TESTS})"
                ),
                "doctests: test --doc -p verbatim-guardian -p verbatim-test-features".to_owned(),
            ]
        );
    }

    /// A change of files no package holds, as a document read by some
    /// package's test, lints nothing and runs no doctest: the readers' tests
    /// alone run, with the programs they run, though a library is among them.
    /// Rust that its readers compile by `#[path]` is linted as their own is.
    #[test]
    fn a_change_only_read_runs_its_readers_tests_alone() {
        let names = |changed: &[&str], readers: &[&str], read: &str| -> Vec<&str> {
            let steps = steps_reached(changed, (readers, read), false);
            steps.into_iter().map(|(name, _)| name).collect()
        };
        let readers = ["verbatim-guardian", "xtask"];
        let tests = [
            "programs the tests run",
            "unit tests that run one at a time",
            "unit tests",
        ];
        let document = "docs/flaky-tests.md";
        assert_eq!(names(&[], &readers, document), tests);
        assert!(names(&["xtask"], &["verbatim-guardian"], document).contains(&"clippy"));
        assert_eq!(
            names(&[], &readers, "build-support/source_commit.rs"),
            [&["rustfmt", "clippy"][..], &tests, &["doctests"]].concat()
        );
    }

    /// The changed crates with a `faults` feature are linted with it in one
    /// command, and their fault tests are left to `ci`; a program has no
    /// doctests; a change that reaches no package runs no step.
    #[test]
    fn the_fault_crates_are_linted_in_one_command_and_their_tests_left_to_ci() {
        let steps = steps_for(&["mockapp", "verbatim-gui", "verbatim-uia", "xtask"], false);
        assert_eq!(
            lines(&steps)[2],
            "fault clippy: clippy -p verbatim-uia -p mockapp -p verbatim-test-features --features faults --all-targets -- -D warnings"
        );
        assert_eq!(named(&steps, "fault clippy").len(), 1);
        assert_eq!(named(&steps, "fault tests").len(), 0);
        assert_eq!(
            lines(&steps_for(&["xtask"], false))
                .iter()
                .map(|line| line.split(':').next().unwrap_or_default().to_owned())
                .collect::<Vec<_>>(),
            ["rustfmt", "clippy", "unit tests"]
        );
        assert_eq!(steps_for(&[], false).len(), 0);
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
