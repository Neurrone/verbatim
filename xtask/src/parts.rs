//! The parts `cargo xtask ci` has on Windows, which GitHub runs in a job each
//! (`.github/workflows/ci.yml`), so that a push waits for the longest part
//! rather than for all of them. A plain `cargo xtask ci` runs every part, one
//! after another, building what two parts share once.
//!
//! The lints are apart because Clippy shares no output with a build. The
//! tests are in two parts, by the package they belong to: those of the
//! packages that declare programs under `runs` in their manifest, which start
//! Verbatim's processes, and those of every other package, whose part builds
//! none of the programs. Each package is in exactly one of the two, whatever
//! is added to the workspace, since one part names the packages the other
//! leaves out ([`Part::steps`]).

use std::collections::BTreeSet;

use crate::ci::{Step, args, lint_steps, programs_step, selection, unit_test_steps};
use crate::reach::{REPLAY, Workspace};

/// One of the parts of `cargo xtask ci` on Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    /// The repository checks and what reads or checks the sources: the
    /// workspace-hack checks, rustfmt and clippy.
    Lints,
    /// The unit tests of the packages that declare no programs.
    Units,
    /// The unit tests of the packages that declare the programs their code
    /// runs, with those programs, the scenarios' replay, and every package's
    /// doctests, which are here because this part is the shorter: they need
    /// the libraries that both parts with tests build, and beside them only
    /// that of `verbatim-test-features`, which holds no code.
    Programs,
}

impl Part {
    /// Every part, in the order a whole run takes them: the programs last,
    /// since after them Windows' compositor is behind for some seconds, which
    /// the other parts' tests on the desktop would meet
    /// ([`unit_test_steps`]).
    pub const ALL: [Self; 3] = [Self::Lints, Self::Units, Self::Programs];

    /// The part's name on the command line.
    fn name(self) -> &'static str {
        match self {
            Self::Lints => "lints",
            Self::Units => "units",
            Self::Programs => "programs",
        }
    }

    /// The part's cargo steps, in `workspace`.
    pub fn steps(self, workspace: &Workspace) -> Vec<Step> {
        let runners = runners(workspace);
        let nextest = ["nextest", "run"];
        match self {
            Self::Lints => lint_steps(workspace),
            Self::Units => {
                let mut others = args(&["--workspace"]);
                for package in runners {
                    others.extend(["--exclude".to_owned(), package]);
                }
                unit_test_steps(&others, None, &nextest)
            }
            Self::Programs => {
                let programs = workspace.programs_run_by(None);
                let build = programs_step(&selection(&workspace.packages_of(&programs)), &programs);
                let mut steps = unit_test_steps(&selection(&runners), build, &nextest);
                steps.push(replay_step());
                // nextest does not run them.
                steps.push(("doctests", args(&["test", "--workspace", "--doc"])));
                steps
            }
        }
    }
}

/// The replay of every scenario's recording, for this and `cargo xtask check`.
/// Its program is named and no package, which has cargo turn on the whole
/// workspace's features: `--package` would build Core and all above it again
/// without some of them.
pub fn replay_step() -> Step {
    (
        "scenario replay",
        args(&["run", "--quiet", "--bin", REPLAY, "--"]),
    )
}

/// The members that declare programs their code runs.
fn runners(workspace: &Workspace) -> BTreeSet<String> {
    workspace.runs.keys().cloned().collect()
}

/// The parts `cargo xtask ci`'s `arguments` name: all of them for none, and
/// one for its name.
pub fn named(arguments: &[String]) -> Result<Vec<Part>, String> {
    match arguments {
        [] => Ok(Part::ALL.to_vec()),
        [name] if cfg!(windows) => Part::ALL
            .into_iter()
            .find(|part| part.name() == name)
            .map(|part| vec![part])
            .ok_or_else(|| format!("no part of ci is named `{name}`")),
        _ => Err("ci takes one part's name, on Windows alone, or nothing".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A workspace of `packages`, those of `running` each declaring that they
    /// run `program`, which `app` has.
    fn workspace(packages: &[&str], running: &[&str]) -> Workspace {
        let own = |name: &&str| -> BTreeSet<String> {
            (*name == "app")
                .then(|| "program".to_owned())
                .into_iter()
                .collect()
        };
        Workspace {
            dirs: packages
                .iter()
                .map(|name| ((*name).to_owned(), format!("crates/{name}")))
                .collect(),
            programs: packages
                .iter()
                .map(|name| ((*name).to_owned(), own(name)))
                .collect(),
            runs: running
                .iter()
                .map(|name| ((*name).to_owned(), BTreeSet::from(["program".to_owned()])))
                .collect(),
            ..Workspace::default()
        }
    }

    /// No argument runs every part, a part's name that part alone, and any
    /// other argument nothing.
    #[test]
    fn a_plain_ci_runs_every_part() {
        assert_eq!(named(&[]), Ok(Part::ALL.to_vec()));
        if cfg!(windows) {
            for part in Part::ALL {
                assert_eq!(named(&args(&[part.name()])), Ok(vec![part]));
            }
        }
        assert!(named(&args(&["lint"])).is_err());
        assert!(named(&args(&["lints", "units"])).is_err());
    }

    /// Each check is a step of its part, over all it is for, and with what has it fail
    /// on what it finds. The replay names no recording and the doctests no package,
    /// since either would leave the others out.
    #[test]
    fn each_check_is_a_step_that_can_fail() {
        let workspace = workspace(&["app", "library"], &["app"]);
        let serial = "unit tests that run one at a time";
        for (part, name, holds) in [
            (
                Part::Lints,
                "workspace-hack",
                &["hakari generate", "--diff"][..],
            ),
            (
                Part::Lints,
                "workspace-hack dependencies",
                &["hakari manage-deps", "--dry-run"],
            ),
            (Part::Lints, "rustfmt", &["fmt --all", "--check"]),
            (
                Part::Lints,
                "clippy",
                &["clippy --workspace --all-targets", "-- -D warnings"],
            ),
            (
                Part::Lints,
                "clippy without the test features",
                &["clippy -p verbatim-core -p ", "--lib --bins -- -D warnings"],
            ),
            (Part::Units, serial, &["nextest run", "--test-threads 1"]),
            (Part::Units, "unit tests", &["nextest run", "-E not ("]),
            (
                Part::Programs,
                "programs the tests run",
                &["build -p app", "--bin program"],
            ),
            (Part::Programs, serial, &["nextest run", "--test-threads 1"]),
            (Part::Programs, "unit tests", &["nextest run", "-E not ("]),
        ] {
            let command = command(part, name, &workspace);
            for each in holds {
                assert!(command.contains(each), "{name}: {command}");
            }
        }
        assert_eq!(
            command(Part::Programs, "scenario replay", &workspace),
            "run --quiet --bin verbatim-scenario-replay --"
        );
        assert_eq!(
            command(Part::Programs, "doctests", &workspace),
            "test --workspace --doc"
        );
    }

    /// The command of the step `name` of `part`.
    #[track_caller]
    fn command(part: Part, name: &str, workspace: &Workspace) -> String {
        let steps = part.steps(workspace);
        let step = steps.iter().find(|(step, _)| *step == name);
        step.unwrap_or_else(|| panic!("no {name}")).1.join(" ")
    }

    /// Each package's unit tests run in one part and no other: the packages
    /// the units leave out are those the programs' part names, beside the
    /// one that is there for its features.
    #[test]
    fn each_packages_tests_run_in_one_part() {
        let workspace = workspace(&["app", "runner", "library"], &["app", "runner"]);
        let after = |part: Part, flag: &str| -> Vec<BTreeSet<String>> {
            part.steps(&workspace)
                .iter()
                .filter(|(name, _)| name.starts_with("unit tests"))
                .map(|(_, command)| {
                    command
                        .windows(2)
                        .filter(|pair| pair[0] == flag)
                        .map(|pair| pair[1].clone())
                        .collect()
                })
                .collect()
        };
        let runners = BTreeSet::from(["app".to_owned(), "runner".to_owned()]);
        assert_eq!(
            after(Part::Units, "--exclude"),
            [runners.clone(), runners.clone()]
        );
        for command in after(Part::Programs, "-p") {
            let features = BTreeSet::from([crate::test_features::PACKAGE.to_owned()]);
            assert_eq!(
                command
                    .difference(&features)
                    .cloned()
                    .collect::<BTreeSet<_>>(),
                runners
            );
        }
        for (_, command) in &Part::Units.steps(&workspace) {
            assert!(command.contains(&"--workspace".to_owned()), "{command:?}");
        }
    }

    /// GitHub's workflow runs each part on both of its Windows runners at
    /// every push that changes code: a part that no job there named, or whose
    /// job a push skipped, would be a check that no push ran.
    #[test]
    fn githubs_workflow_runs_every_part_on_both_windows_runners() {
        let path = crate::workspace_root().join(".github/workflows/ci.yml");
        let workflow = std::fs::read_to_string(path).expect("the workflow");
        let every: BTreeSet<(&str, Part)> = ["windows-latest", "windows-11-arm"]
            .into_iter()
            .flat_map(|runner| Part::ALL.map(|part| (runner, part)))
            .collect();
        assert_eq!(run_by(&workflow), every);
    }

    /// The conditions a job or a step that runs a part may have, each true at
    /// every push that changes code: such a push is no run started by hand, and
    /// has no inputs.
    const TRUE_AT_A_PUSH: [&str; 3] = [
        "needs.changes.outputs.code == 'true' && (github.event_name != 'workflow_dispatch' || inputs.coverage)",
        "github.event_name != 'workflow_dispatch' && needs.changes.outputs.code == 'true'",
        "${{ !inputs.coverage }}",
    ];

    /// Whether a push runs the step at `command` of `job`: neither the job nor
    /// that step has a condition other than [`TRUE_AT_A_PUSH`]'s.
    fn runs_at_a_push(job: &[&str], command: usize) -> bool {
        let starts = |line: &&str| line.starts_with("- ");
        let steps = job.iter().position(|line| *line == "steps:");
        let first = job[..command].iter().rposition(starts).unwrap_or(command);
        let after = job[command + 1..].iter().position(starts);
        let end = after.map_or(job.len(), |after| command + 1 + after);
        job[..steps.expect("a job's steps")]
            .iter()
            .chain(&job[first..end])
            .filter_map(|line| line.trim_start_matches("- ").strip_prefix("if:"))
            .all(|condition| TRUE_AT_A_PUSH.contains(&condition.trim()))
    }

    /// The Windows runners and the parts that `workflow`'s jobs run there at a
    /// push: for each job that runs `xtask ci` with its matrix's part under no
    /// condition that a push may not meet, every Windows runner it names with
    /// every part its matrix lists. Comments count for nothing. What a matrix
    /// excludes and a step's `continue-on-error` are not read.
    fn run_by(workflow: &str) -> BTreeSet<(&'static str, Part)> {
        let mut jobs: Vec<Vec<&str>> = vec![Vec::new()];
        for line in workflow.lines() {
            if line.trim_start().starts_with('#') {
                continue;
            }
            if line.starts_with("  ") && !line.starts_with("   ") {
                jobs.push(Vec::new());
            }
            jobs.last_mut().expect("a job").push(line.trim());
        }
        let command = "run: cargo run --bin xtask -- ci ${{ matrix.part }}";
        jobs.retain(|job| {
            let command = job.iter().position(|line| *line == command);
            command.is_some_and(|command| runs_at_a_push(job, command))
        });
        let mut runs = BTreeSet::new();
        for job in jobs {
            let listed = job.iter().find_map(|line| line.strip_prefix("part: "));
            // The last list: a coverage run's comes before it.
            let listed = listed.and_then(|line| line.rsplit('[').next());
            let listed = listed.expect("a job's matrix lists its parts");
            for runner in ["windows-latest", "windows-11-arm"] {
                if job.iter().any(|line| line.contains(runner)) {
                    let parts = Part::ALL.into_iter();
                    let parts =
                        parts.filter(|part| listed.contains(&format!("\"{}\"", part.name())));
                    runs.extend(parts.map(|part| (runner, part)));
                }
            }
        }
        runs
    }

    /// The reading of the workflow sees a part that a job's matrix lacks, and
    /// counts neither a comment, nor a job that runs no part, nor a job or a
    /// step that a push skips.
    #[test]
    fn a_part_missing_from_the_workflow_is_seen() {
        let workflow = "\
jobs:
  one:
    runs-on: windows-latest
    strategy:
      matrix:
        # part: [\"programs\"]
        part: [\"lints\", \"units\"]
    steps:
      - name: Run
        run: cargo run --bin xtask -- ci ${{ matrix.part }}
  two:
    runs-on: windows-11-arm
    strategy:
      matrix:
        part: [\"lints\"]
    steps:
      # run: cargo run --bin xtask -- ci ${{ matrix.part }}
      - run: cargo test
  three:
    if: github.event_name == 'workflow_dispatch'
    runs-on: windows-latest
    strategy:
      matrix:
        part: [\"programs\"]
    steps:
      - name: Run
        run: cargo run --bin xtask -- ci ${{ matrix.part }}
  four:
    runs-on: windows-11-arm
    strategy:
      matrix:
        part: [\"programs\"]
    steps:
      - name: Run
        run: cargo run --bin xtask -- ci ${{ matrix.part }}
        if: matrix.part == 'lints'
      - run: cargo test
";
        assert_eq!(
            run_by(workflow),
            BTreeSet::from([
                ("windows-latest", Part::Lints),
                ("windows-latest", Part::Units),
            ])
        );
    }
}
