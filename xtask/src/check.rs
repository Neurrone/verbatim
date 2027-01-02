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
//! - Clippy of Core without its `sim` feature when Core changed;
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
//! The tests of what only depends on them and the workspace-hack checks
//! are left to GitHub's run,
//! because they took most of a check's four minutes.
//!
//! A step over some packages passes `verbatim-test-features` beside them,
//! so that it builds nothing the workspace's build does not
//! (`crates/verbatim-test-features/src/lib.rs`).
//!
//! Before the plan, `check` writes `target/map/<crate>.txt` for every crate
//! (`xtask/src/map.rs`), which the builder agent reads before searching.
//!
//! At its end it names what it did not check: the tests that did not run, as
//! those that read a recording still awaited (`xtask/src/not_run.rs`); each
//! package whose every test is skipped, as the API matrix's are, with what runs
//! them ([`skipped`]); how many packages' tests are left to GitHub; the
//! changed files that no step builds or tests ([`reach::not_built`]); and, as its
//! last line, the files that are not committed ([`uncommitted`]).
//!
//! `cargo xtask check --commit <commit>` prints the plan for the files
//! that one commit changed, read against the working tree, and runs
//! nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::{Command, ExitCode};
use std::time::Instant;

use serde_json::Value;

use crate::ci::{
    SERIAL_TESTS, Step, args, cargo, ci_after_metadata, has_serial_tests, logs_folder,
    nextest_step, programs_step, repository_checks, run_steps, rustfmt_and_clippy, selection,
    unit_test_filter, without_the_test_features,
};
use crate::parts::{Part, replay_step};
use crate::reach::{self, Plan, Reach, Whole, Workspace};
use crate::{test_features, tiers};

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
    let root = crate::workspace_root();
    let changed = match change {
        Change::Commit(commit) => commit_files(root, commit),
        Change::Branch(base) => changed_files(root, base),
    };
    let changed = match changed {
        Ok(changed) => changed,
        Err(error) => {
            eprintln!("xtask check: {error}");
            return ExitCode::FAILURE;
        }
    };
    let only_plan = matches!(change, Change::Commit(_));
    let started = Instant::now();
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
    let planned = match planned(root, &change, &changed) {
        Ok(planned) => planned,
        Err(error) => {
            eprintln!("xtask check: {error}");
            return ExitCode::FAILURE;
        }
    };
    let ended = run_plan(root, &planned, only_plan, started);
    if !only_plan {
        match skipped(root, &planned.tested(&changed)) {
            Ok(packages) => {
                for package in packages {
                    println!("xtask check: {}", skipped_whole(&package, CI));
                }
            }
            Err(error) => {
                println!("xtask check: which packages had every test skipped is unknown: {error}");
            }
        }
    }
    for line in planned.left_out() {
        println!("xtask check: {line}");
    }
    if matches!(change, Change::Branch(_)) {
        match uncommitted(root) {
            Ok(files) if files.is_empty() => {}
            Ok(files) => println!(
                "xtask check: not committed, so a push leaves them out ({}): {}",
                files.len(),
                shortened(&files)
            ),
            Err(error) => {
                println!("xtask check: which files are not committed is unknown: {error}");
            }
        }
    }
    ended
}

/// What `check` knows of a change before it runs anything.
struct Planned {
    metadata: Value,
    workspace: Workspace,
    plan: Plan,
    /// The changed files that no step builds or tests ([`reach::not_built`]).
    not_built: Vec<String>,
}

impl Planned {
    /// The packages whose tests the change asks for: those the plan reaches, or that
    /// hold a file of `changed` where everything runs.
    fn tested(&self, changed: &[String]) -> BTreeSet<String> {
        match &self.plan {
            Plan::Reached(reach) => reach.tested.clone(),
            Plan::Whole { .. } => changed
                .iter()
                .filter_map(|file| self.workspace.package_of(file))
                .map(str::to_owned)
                .collect(),
        }
    }

    /// A line for each kind of thing that the plan leaves out: the tests of packages
    /// that only use a changed one, and the files that no step builds or tests.
    fn left_out(&self) -> Vec<String> {
        let mut lines = Vec::new();
        if let Plan::Reached(reach) = &self.plan {
            let changed = reach.changed.keys().cloned().collect();
            let users = self.workspace.users_of(&changed);
            let count = users
                .difference(&reach.tested)
                .filter(|user| *user != test_features::PACKAGE)
                .count();
            if count > 0 {
                let packages = if count == 1 { "package" } else { "packages" };
                lines.push(format!(
                    "left to GitHub: the tests of {count} {packages} that only use a changed one"
                ));
            }
        }
        if let Some(files) = not_built(&self.not_built) {
            lines.push(format!("changed, but not built or tested here: {files}"));
        }
        lines
    }
}

/// `files`, which no step builds or tests, on one line, none for none: the code of the
/// `uia-facts` workspace last, with what builds it.
fn not_built(files: &[String]) -> Option<String> {
    let (facts, others): (Vec<String>, Vec<String>) = files
        .iter()
        .cloned()
        .partition(|file| file.starts_with("uia-facts/"));
    let mut parts = Vec::new();
    if !others.is_empty() {
        parts.push(shortened(&others));
    }
    if !facts.is_empty() {
        parts.push(format!(
            "{}, which uia-facts/build.ps1 builds",
            shortened(&facts)
        ));
    }
    (!parts.is_empty()).then(|| parts.join("; "))
}

/// GitHub's jobs, whose commands say what runs the tests that `check` and `ci` skip.
const CI: &str = include_str!("../../.github/workflows/ci.yml");

/// The packages among `packages` with tests that a plain run skips every one of, as
/// it does those marked `#[ignore]`, by nextest's own list in the workspace at `root`.
fn skipped(root: &Path, packages: &BTreeSet<String>) -> Result<Vec<String>, String> {
    if packages.is_empty() {
        return Ok(Vec::new());
    }
    let listed = Command::new(env!("CARGO"))
        .args(["nextest", "list", "--message-format", "json"])
        .args(selection(packages))
        .current_dir(root)
        .output()
        .map_err(|error| format!("could not run cargo nextest list: {error}"))?;
    if !listed.status.success() {
        return Err(format!("cargo nextest list: {}", listed.status));
    }
    let list = serde_json::from_slice(&listed.stdout)
        .map_err(|error| format!("cargo nextest list printed no JSON: {error}"))?;
    all_skipped(&list)
}

/// The same from nextest's `list`, in order.
fn all_skipped(list: &Value) -> Result<Vec<String>, String> {
    let suites = list["rust-suites"]
        .as_object()
        .ok_or("nextest's list has no suites")?;
    // Whether any test of each package with one runs.
    let mut runs: BTreeMap<&str, bool> = BTreeMap::new();
    for suite in suites.values() {
        let package = suite["package-name"]
            .as_str()
            .ok_or("a suite of nextest's list names no package")?;
        let tests = suite["testcases"]
            .as_object()
            .ok_or("a suite of nextest's list has no tests")?;
        for test in tests.values() {
            *runs.entry(package).or_default() |= test["filter-match"]["status"] == "matches";
        }
    }
    let skipped = runs.into_iter().filter(|(_, any)| !any);
    Ok(skipped.map(|(package, _)| package.to_owned()).collect())
}

/// The line for `package`, whose every test was skipped, with the command of the
/// workflow `ci` that runs them, or else the plain one.
fn skipped_whole(package: &str, ci: &str) -> String {
    let arguments = |line: &str| line.split_whitespace().map(str::to_owned).collect();
    let on_github = ci.lines().find_map(|line| {
        let words: Vec<String> = arguments(line.trim().strip_prefix("run: cargo nextest run ")?);
        let named = words.windows(2).any(|pair| pair == ["-p", package]);
        (named && words.iter().any(|word| word == "--run-ignored")).then(|| words.join(" "))
    });
    let (arguments, where_else) = on_github.map_or_else(
        || (format!("-p {package} --run-ignored only"), ""),
        |words| (words, ", as GitHub does"),
    );
    format!(
        "no test of {package} ran, as all are skipped: `cargo nextest run {arguments}` runs them{where_else}"
    )
}

/// The files with changes that no commit holds, which the check tests and a
/// push leaves out: staged or not, and untracked ones git does not ignore.
fn uncommitted(root: &Path) -> Result<Vec<String>, String> {
    changed_since(root, "HEAD")
}

/// `files` on one line: the first ten, and how many more there are.
pub(crate) fn shortened(files: &[String]) -> String {
    const SHOWN: usize = 10;
    match files.split_at_checked(SHOWN) {
        Some((shown, more)) if !more.is_empty() => {
            format!("{} and {} more", shown.join(", "), more.len())
        }
        _ => files.join(", "),
    }
}

/// Plans for `change`, whose files are `changed`, in the workspace at `root`.
fn planned(root: &Path, change: &Change<'_>, changed: &[String]) -> Result<Planned, String> {
    let metadata = tiers::metadata(root)?;
    let workspace = Workspace::from_metadata(&metadata)?;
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
    let settled = settled(root, change, &workspace, changed)?;
    Ok(Planned {
        plan: reach::plan(&workspace, &reads, changed, &settled),
        not_built: reach::not_built(&workspace, &reads, changed),
        metadata,
        workspace,
    })
}

/// Runs the plan of `planned` in the workspace at `root`, or only prints it, for a
/// check that `started` then.
fn run_plan(root: &Path, planned: &Planned, only_plan: bool, started: Instant) -> ExitCode {
    let Planned {
        metadata,
        workspace,
        plan,
        not_built,
    } = planned;
    let reach = match plan {
        Plan::Reached(reach) => reach,
        Plan::Whole { because } => {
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
            return ci_after_metadata(root, Ok(metadata), &Part::ALL);
        }
    };
    print_reach(reach, not_built);
    let steps = steps(reach, workspace);
    if only_plan {
        println!("xtask check: the repository checks, then:");
        for (name, cargo_args) in &steps {
            println!("xtask check: {name}: cargo {}", cargo_args.join(" "));
        }
        return ExitCode::SUCCESS;
    }

    if let Err(error) = crate::not_run::start() {
        eprintln!("xtask check: the list of the tests that did not run: {error}");
        return ExitCode::FAILURE;
    }
    let mut failed = repository_checks("check", root, Ok(metadata));
    failed.extend(run_steps("check", &logs_folder(root), &steps, cargo));
    let not_run = crate::not_run::finish("check");
    let took = started.elapsed().as_secs_f64();
    if failed.is_empty() {
        println!("xtask check: all steps passed ({took:.1} s){not_run}");
        ExitCode::SUCCESS
    } else {
        eprintln!(
            "xtask check: failed steps ({took:.1} s): {}{not_run}",
            failed.join(", ")
        );
        ExitCode::FAILURE
    }
}

/// Prints the packages holding a changed file, those reading one, the
/// changed documents but those `not_built`, the settled build settings, and the
/// tested packages.
fn print_reach(reach: &Reach, not_built: &[String]) {
    for (package, files) in &reach.changed {
        println!("xtask check: changed in {package}: {}", files.join(", "));
    }
    for (package, files) in &reach.readers {
        println!("xtask check: read by {package}: {}", files.join(", "));
    }
    let documents = reach.documents.iter();
    let documents: Vec<&str> = documents
        .filter(|file| !not_built.contains(file))
        .map(String::as_str)
        .collect();
    if !documents.is_empty() {
        println!(
            "xtask check: documents, checked by the repository checks: {}",
            documents.join(", ")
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
        steps.extend(rustfmt_and_clippy());
        let products = workspace.products();
        if !products.is_disjoint(tested) {
            steps.push(without_the_test_features(&products));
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
        steps.push(replay_step());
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
    use crate::git_tests::GitRepository;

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
            libraries: set(&["verbatim-core", "verbatim-guardian", "verbatim-uia"]),
            programs: BTreeMap::from([
                owns("verbatim-core-shell", "verbatim-core"),
                owns("verbatim-guardian", "verbatim-guardian"),
                owns("verbatim-recorder", "verbatim-recorder"),
                owns("xtask", "xtask"),
            ]),
            runs: BTreeMap::from([(
                "verbatim-guardian".to_owned(),
                set(&["verbatim-core", "verbatim-recorder"]),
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

    /// Core's change runs Core's tests and doctests alone, with the features
    /// crate beside it, and the replay; no other crate's tests that run one
    /// at a time, the guardian's among them.
    #[test]
    fn a_change_runs_the_tests_of_its_own_package() {
        assert_eq!(
            lines(&steps_for(&["verbatim-core"], true))[3..],
            [
                format!(
                    "unit tests: nextest run --no-tests=pass -p verbatim-core -p verbatim-test-features -E not ({SERIAL_TESTS})"
                ),
                "scenario replay: run --quiet --bin verbatim-scenario-replay --".to_owned(),
                "doctests: test --doc -p verbatim-core -p verbatim-test-features".to_owned(),
            ]
        );
    }

    /// The guardian's change builds the programs it runs, from their own
    /// packages, then runs its tests, those that run one at a time too, and
    /// no replay.
    #[test]
    fn the_guardians_change_runs_its_tests_and_builds_what_they_run() {
        assert_eq!(
            lines(&steps_for(&["verbatim-guardian"], false))[3..],
            [
                "programs the tests run: build -p verbatim-core-shell -p verbatim-guardian -p verbatim-recorder -p verbatim-test-features --bin verbatim-core --bin verbatim-guardian --bin verbatim-recorder".to_owned(),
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
            [
                &["rustfmt", "clippy", "clippy without the test features"][..],
                &tests,
                &["doctests"]
            ]
            .concat()
        );
    }

    /// The files that no step builds are on one line, those of `uia-facts` last with
    /// what builds them; the packages left to GitHub are counted on a line before it,
    /// without those tested as readers, and neither line is there for none.
    #[test]
    fn a_changed_file_that_no_step_builds_is_named() {
        let text = |names: &[&str]| -> Vec<String> {
            names.iter().map(|name| (*name).to_owned()).collect()
        };
        let lines = |changed: &str, not_built: &[&str]| {
            let uses = |user: &str| (user.to_owned(), text(&["model"]).into_iter().collect());
            let reach = Reach {
                changed: BTreeMap::from([(changed.to_owned(), Vec::new())]),
                tested: text(&[changed, "a-reader"]).into_iter().collect(),
                ..Reach::default()
            };
            let planned = Planned {
                metadata: Value::Null,
                workspace: Workspace {
                    uses: ["core", "app", "a-reader", test_features::PACKAGE]
                        .map(uses)
                        .into(),
                    ..Workspace::default()
                },
                plan: Plan::Reached(reach),
                not_built: text(not_built),
            };
            planned.left_out()
        };
        assert_eq!(lines("leaf", &[]), [""; 0]);
        let users = "left to GitHub: the tests of 2 packages that only use a changed one";
        assert_eq!(lines("model", &[]), [users]);
        let facts = ["uia-facts/a-fact/src/main.rs", "uia-facts/build.ps1"];
        let named = "changed, but not built or tested here:";
        let built =
            "uia-facts/a-fact/src/main.rs, uia-facts/build.ps1, which uia-facts/build.ps1 builds";
        assert_eq!(lines("leaf", &facts), [format!("{named} {built}")]);
        assert_eq!(
            lines(
                "model",
                &[&["docs/list.py"][..], &facts, &["tools/a"]].concat()
            ),
            [
                users.to_owned(),
                format!("{named} docs/list.py, tools/a; {built}")
            ]
        );
    }

    /// A package is named when it has tests and none of them runs, in any of its
    /// programs, and its line has the command that GitHub runs them with, if one does.
    #[test]
    fn a_package_whose_every_test_is_skipped_is_named_with_what_runs_them() {
        let suite = |package: &str, tests: &[&str]| {
            let tests = tests.iter().enumerate().map(|(number, status)| {
                let found = serde_json::json!({"filter-match": {"status": status}});
                (number.to_string(), found)
            });
            let tests: serde_json::Map<String, Value> = tests.collect();
            serde_json::json!({"package-name": package, "testcases": tests})
        };
        let list = serde_json::json!({"rust-suites": {
            "live": suite("live", &["mismatch", "mismatch"]),
            "live::more": suite("live", &["mismatch"]),
            "part": suite("part", &["mismatch"]),
            "part::other": suite("part", &["mismatch", "matches"]),
            "none": suite("none", &[]),
        }});
        assert_eq!(all_skipped(&list), Ok(vec!["live".to_owned()]));
        assert!(all_skipped(&Value::Null).is_err());

        let ci = "  cargo nextest run -p live --no-run\n  run: cargo nextest run -p livelier --run-ignored only\n  run: cargo nextest run --profile p -p live --run-ignored only\n";
        let line = |runs: &str| format!("no test of live ran, as all are skipped: {runs}");
        assert_eq!(
            skipped_whole("live", ci),
            line(
                "`cargo nextest run --profile p -p live --run-ignored only` runs them, as GitHub does"
            )
        );
        assert_eq!(
            skipped_whole("live", ""),
            line("`cargo nextest run -p live --run-ignored only` runs them")
        );
    }

    /// Ten files are all named, and of more the rest are counted.
    #[test]
    fn a_long_list_of_files_is_cut_and_counted() {
        let files = |count: usize| -> Vec<String> {
            (1..=count).map(|number| number.to_string()).collect()
        };
        assert_eq!(shortened(&files(10)), "1, 2, 3, 4, 5, 6, 7, 8, 9, 10");
        assert_eq!(
            shortened(&files(12)),
            "1, 2, 3, 4, 5, 6, 7, 8, 9, 10 and 2 more"
        );
    }

    /// A program has no doctests, and a change that reaches no package runs
    /// no step.
    #[test]
    fn a_program_has_no_doctests_and_no_package_no_step() {
        assert_eq!(
            lines(&steps_for(&["xtask"], false))
                .iter()
                .map(|line| line.split(':').next().unwrap_or_default().to_owned())
                .collect::<Vec<_>>(),
            ["rustfmt", "clippy", "unit tests"]
        );
        assert_eq!(steps_for(&[], false).len(), 0);
    }

    /// The change is the committed, staged, unstaged and untracked files
    /// since the merge base, a rename under both names, and no ignored
    /// file, nor a file changed only on the base's side; those not committed
    /// are the same without the branch's commits, and a commit's are its own
    /// alone.
    #[test]
    fn the_changed_files_are_everything_since_the_merge_base_but_the_ignored() {
        let temp = verbatim_test_temp::TempFolder::new("xtask-check-changed");
        let repository = GitRepository::new(&temp, "base");
        for file in ["a.rs", "old.rs", "kept.rs", "staged.rs", "sub/dir.rs"] {
            temp.write(file, "fn main() {}\n");
        }
        temp.write(".gitignore", "ignored.rs\n");
        repository.commit("base");
        repository.git(&["switch", "--quiet", "-c", "branch"]);
        temp.write("committed.rs", "1\n");
        repository.git(&["mv", "old.rs", "new.rs"]);
        repository.commit("branch");
        // A commit on the base after the branch left it is not the branch's.
        repository.git(&["switch", "--quiet", "base"]);
        temp.write("kept.rs", "0\n");
        repository.commit("base moves on");
        repository.git(&["switch", "--quiet", "branch"]);
        temp.write("staged.rs", "2\n");
        repository.git(&["add", "staged.rs"]);
        temp.write("a.rs", "3\n");
        temp.write("sub/dir.rs", "4\n");
        temp.write("untracked.rs", "5\n");
        temp.write("ignored.rs", "6\n");
        assert_eq!(
            changed_files(&temp, "base").expect("git answers"),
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
        assert_eq!(
            uncommitted(&temp).expect("git answers"),
            ["a.rs", "staged.rs", "sub/dir.rs", "untracked.rs"]
        );
        assert_eq!(
            commit_files(&temp, "HEAD").expect("git answers"),
            ["committed.rs", "new.rs", "old.rs"]
        );
    }
}
