//! `cargo xtask check`: the fast local check, `ci`'s steps over only what
//! a branch's change reaches (`xtask/src/reach.rs`). `cargo xtask ci` stays
//! the full run, which GitHub Actions makes.
//!
//! The change is every file that differs from the merge base with
//! `origin/main` (or with the commit `--base` names), committed, staged or
//! not, and every untracked file that git does not ignore. A change to one of the workspace's build settings
//! ([`reach::WHOLE_RUN`]) runs the whole of `ci`. Otherwise it prints the
//! reached packages, runs the repository checks as `ci` does, and then, for
//! the reached packages: the workspace-hack checks when a manifest
//! changed, rustfmt on the packages holding a changed file, Clippy as `ci`
//! runs it, the unit tests of the reached packages, their doctests, and
//! the fault steps of the reached fault crates. Every cargo call that
//! builds keeps `ci`'s package selection, so no package's features change
//! and nothing `ci` built is built again.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::{Command, ExitCode};
use std::time::Instant;

use crate::reach::{self, Plan, Reach, Workspace};
use crate::{
    SERIAL_TESTS, Step, args, cargo, ci_after_metadata, nextest_step, repository_checks, run_steps,
    tiers, without_the_simulator,
};

/// The commit a change is measured from, unless `--base` names another.
const BASE: &str = "origin/main";

/// Runs the check: `cargo xtask check [--base <commit>]`.
pub fn run(rest: &[String]) -> ExitCode {
    let base = match rest {
        [] => BASE,
        [flag, base] if flag == "--base" => base.as_str(),
        _ => {
            eprintln!("usage: cargo xtask check [--base <commit>]");
            return ExitCode::from(2);
        }
    };
    let started = Instant::now();
    let root = crate::workspace_root();
    let metadata = match tiers::metadata(root) {
        Ok(metadata) => metadata,
        Err(error) => {
            eprintln!("xtask check: {error}");
            return ExitCode::FAILURE;
        }
    };
    let planned = Workspace::from_metadata(&metadata).and_then(|workspace| {
        let changed = changed_files(root, base)?;
        let reads = reach::reads(root, &workspace)?;
        Ok((reach::plan(&workspace, &reads, &changed), workspace))
    });
    let (plan, workspace) = match planned {
        Ok(planned) => planned,
        Err(error) => {
            eprintln!("xtask check: {error}");
            return ExitCode::FAILURE;
        }
    };
    let reach = match plan {
        Plan::Whole { because } => {
            println!(
                "xtask check: a build setting changed, so the whole of ci runs: {}",
                because.join(", ")
            );
            return ci_after_metadata(root, Ok(&metadata));
        }
        Plan::Reached(reach) => reach,
    };
    print_reach(&reach);

    let mut failed = repository_checks("check", root, Ok(&metadata));
    failed.extend(run_steps("check", &steps(&reach, &workspace), cargo));
    println!("xtask check: took {:.1} s", started.elapsed().as_secs_f64());
    if failed.is_empty() {
        println!("xtask check: all steps passed");
        ExitCode::SUCCESS
    } else {
        eprintln!("xtask check: failed steps: {}", failed.join(", "));
        ExitCode::FAILURE
    }
}

/// Prints the packages holding or reading a changed file, the changed
/// files no package holds or reads, and the reached packages.
fn print_reach(reach: &Reach) {
    for (package, files) in &reach.changed {
        println!("xtask check: changed in {package}: {}", files.join(", "));
    }
    for (package, files) in &reach.readers {
        println!("xtask check: read by {package}: {}", files.join(", "));
    }
    if !reach.unread.is_empty() {
        println!(
            "xtask check: in no package and read by none, so checked only by the repository checks: {}",
            reach.unread.join(", ")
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
    let base = git(root, &["merge-base", "HEAD", base])?;
    let base = base.trim();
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
fn git(root: &Path, git_args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .args(git_args)
        .current_dir(root)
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

/// The cargo steps for `reach`: none when it reaches no package.
fn steps(reach: &Reach, workspace: &Workspace) -> Vec<Step> {
    let reached = &reach.reached;
    if reached.is_empty() {
        return Vec::new();
    }
    let mut steps = Vec::new();
    let manifest_changed = reach
        .changed
        .values()
        .flatten()
        .any(|file| file.ends_with("/Cargo.toml"));
    if manifest_changed {
        steps.push(("workspace-hack", args(&["hakari", "generate", "--diff"])));
        steps.push((
            "workspace-hack dependencies",
            args(&["hakari", "manage-deps", "--dry-run"]),
        ));
    }
    if !reach.changed.is_empty() {
        let mut rustfmt = args(&["fmt", "--check"]);
        for package in reach.changed.keys() {
            rustfmt.extend(["-p".to_owned(), package.clone()]);
        }
        steps.push(("rustfmt", rustfmt));
    }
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
        steps.push(without_the_simulator());
    }
    let packages = reached
        .iter()
        .map(|package| format!("package(={package})"))
        .collect::<Vec<_>>()
        .join(" | ");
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
    let libraries: Vec<&String> = reached
        .iter()
        .filter(|package| workspace.libraries.contains(*package))
        .collect();
    if !libraries.is_empty() {
        let mut doctests = args(&["test", "--doc"]);
        for package in libraries {
            doctests.extend(["-p".to_owned(), package.clone()]);
        }
        steps.push(("doctests", doctests));
    }
    steps.extend(
        crate::fault_steps().into_iter().filter(|(_, cargo_args)| {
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
