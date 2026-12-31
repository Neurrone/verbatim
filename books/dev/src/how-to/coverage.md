# Code coverage

How to measure which lines of Verbatim each level of tests runs: on this
machine with `cargo xtask coverage`, and on GitHub with a coverage run of
the CI workflow, which adds the end-to-end suite.

Coverage is line coverage from LLVM's source-based instrumentation, read
with cargo-llvm-cov, per test level:

- unit: every test of the workspace, run as `cargo xtask ci`'s two parts
  with tests run them between them, after the build of the programs the tests run
  (`books/dev/src/how-to/setup.md`, "What cargo xtask ci runs").
- e2e: the end-to-end suite as CI runs it, in groups, against an
  instrumented build; GitHub only.
- merged: all of them together.

The doctests are not measured, since instrumenting them needs a nightly
compiler.

## Running it on this machine

Install the pinned cargo-llvm-cov once; `cargo xtask coverage` refuses
any other release, and GitHub Actions installs the same one, so a new
release changes nothing until the pin, `LLVM_COV_VERSION` in
`xtask/src/coverage.rs`, is moved in both places:

```
cargo install cargo-llvm-cov --version 0.9.1 --locked
```

Then:

```
cargo xtask coverage
```

It adds the toolchain's `llvm-tools-preview` component when it is
missing, removes the workspace's instrumented artifacts and every old
profile and report, then runs the unit level's tests, instrumented, and
reports them: an HTML report at
`target/coverage/unit/html/index.html` and an lcov file at
`target/coverage/unit.lcov`, whose paths are relative to the
workspace. It ends by printing the level's line coverage, such as
`unit: 61.2% of lines (612 of 1000)`. A failing test stops nothing:
every step runs and is reported, from the profiles the tests wrote,
and the command then fails, naming each step that failed.

Every step runs in the environment `cargo llvm-cov show-env` prints for
`target/llvm-cov-target`, so whatever cargo builds there is instrumented,
a program a test starts included. That folder is apart from
`target/debug`; the build took 5.2 GB; `cargo llvm-cov clean` empties it. On
the 12-processor development machine the whole command took 5.5 minutes
with no build cached, of which the tests took 84 seconds, 1.08 times
their uninstrumented time. Like `cargo xtask ci`, the run makes
windows on the desktop it was started from, so it is not run while a
scenario is.

On Linux the unit level is the crates of `linux_crates`
(`xtask/src/ci.rs`), those of the vocabulary and logic tiers and three tools, run as the gate below runs them.

## The unit level's gate

`cargo xtask ci` on Linux, which GitHub runs as the `ci-linux` job, runs
the unit tests of `linux_crates` instrumented, as `cargo xtask coverage
gate`, rather than through a plain test run. They run under cargo-nextest's
`coverage` profile (`.config/nextest.toml`), as the unit level's do, so a test that
hangs is ended and named. The gate fails when a test does, and when the line
coverage of the vocabulary and logic crates
(`xtask/src/tiers.rs`) over their total is below 90%. It prints each crate's figure and the total, and also fails
when any of those crates that defines a function has no lines measured,
since that means the profile's paths did not match, not that the crate
is covered; a skeleton with no function, such as `verbatim-ext-api`
before the extensions phase, has none to measure. Test code is
left out: only each crate's `src` folder counts, without the files of
test modules declared as `#[cfg(test)] mod name;` and without the lines
of items marked `#[cfg(test)]`. The gate measures these crates alone
because their logic is what unit tests should reach; the Windows-calling
crates are reached by the end-to-end level. Those crates'
doctests run in the Windows jobs, not under the gate. The gate runs on
Windows too, as `cargo xtask coverage gate`, with the same pinned
cargo-llvm-cov.

Under cargo-nextest each test is a process, and each profile is of the whole
program. The processes of the gate, and of the unit level on Linux, therefore merge
their profiles into a few files for each program (`sharing_profiles` in
`xtask/src/coverage/instrumented.rs`).

## Processes that end without exiting

The profile runtime writes a process's counts when it exits, but the
guardian, Core's shell, the readers and the event recorder end
themselves with `TerminateProcess`
(`books/dev/src/reference/uia-bugs.md`, "A process that used UIA can hang or crash as it
exits"), through `verbatim_process::child::end_without_detach`. That
writes the profile first, through
`verbatim_process::child::write_coverage_profile`, which does that in a
build instrumented for coverage (`cfg(coverage)`, which cargo-llvm-cov
sets) and nothing in any other.

The synthesizer host exits on its own when its command pipe from Core
closes, so the profile runtime writes its profile, but in other builds
Core's exit also closes the host's kill-on-close job, and the kill can
come first. In a build instrumented for coverage the jobs of
`verbatim-process` do not kill on close, and dropping a `Contained`
terminates its job instead, so every ending Core makes while it runs is
unchanged. Only Core's own exit, which drops nothing, differs: it closes
the host's pipe and kills nothing, so the host always exits after Core
and writes its profile. A host replaced by a switch of synthesizer ends
the same way: the
driver dropped by the switch closes the host's pipes and kills nothing
(`Contained::end_when_pipes_close`), so the host exits once it reads the
closed pipe, whenever that is. A host lost to a failure, one that hung,
exited or answered out of turn, is still killed and writes no profile.

Two of the guardian's tests expect a job's close to end a Core whose
guardian is gone, so a coverage build leaves them out, each marked
`#[cfg_attr(coverage, ignore)]` with its reason:
`a_squatter_on_the_instance_pipe_is_ended`, whose launch waits for the
ended squatter's Core to exit, and
`the_end_of_the_session_writes_the_guardian_s_last_lines`, whose guardian
exits first as the session ends. Nothing would end either Core there.

The test binaries with a `main` of their own (`harness = false`, run by
libtest-mimic) return their exit code from `main` rather than calling
libtest-mimic's `exit()`: that calls `std::process::exit`, which on
Windows is `ExitProcess`, and so skips the program's exit handlers, the
profile runtime's write among them, and a binary ended that way reported
none of the lines its tests ran in its own process.

LLVM's continuous mode, which keeps the counts in the file as the process
runs and so would survive any ending, was measured and rejected: on
Windows a hot loop ran 90 times slower with it, and a text conversion
test 10 times slower (76 seconds against 7.8).

## A coverage run on GitHub

Start it by hand, on `main` or with `--ref <branch>`:

```
gh workflow run ci.yml -f coverage=true
```

The run's jobs are the ordinary ones, run differently (the comments in
`.github/workflows/ci.yml` give the details):

- One `ci` job runs `cargo xtask coverage` in place of the three that run
  the parts of `cargo xtask ci`,
  and uploads `target/coverage` as the `coverage-unit` artifact, when a
  test failed too. The ARM64 and Linux jobs do not run. Its build cache
  and the `e2e` groups' have a key of their own in a coverage run, so the
  instrumented build is never restored by a push run.
- The `plan` job runs `cargo xtask e2e-plan --coverage`, which allows for
  the instrumented build's slowdown, so the run has more groups than a
  push's (`books/dev/src/explanation/design/e2e.md`, "How CI runs the suite").
- Each `e2e` group builds with the environment `cargo llvm-cov show-env`
  prints, so the guardian, Core's shell, the readers, the synthesizer
  host and the recorder are all instrumented, and every process writes a profile of
  its own (`%p` and `%m` in the name) to `target/coverage-profiles`, but
  for those ended from outside (above). After the suite, passing or
  failing, `cargo xtask coverage report e2e-<group>
  target/coverage-profiles` reports them, leaving out the harness's own
  crates (`verbatim-e2e`, `verbatim-e2e-commands`, `verbatim-agent` and xtask), and the group
  uploads the report as `coverage-e2e-<group>` and the profiles as
  `profiles-e2e-<group>`.
- The `coverage` job, on Linux, runs once every group has finished, failed
  ones included: `cargo xtask coverage merge` merges the groups into the
  e2e level and all levels into the merged one, genhtml writes their HTML
  reports, and the job uploads everything as `coverage-report` and puts
  the summary on the run's page. A level whose job failed before
  uploading it is named as missing in the summary, and the rest is made
  from the levels that are there.

A run that sets both `coverage` and `scenario` fails in the `plan` job,
since a coverage run measures the whole suite.

Download the report with `gh run download <run id> -n coverage-report`.
It holds:

- `summary.txt`: each level's line coverage, and the merged one's.
- `unit`, `e2e` and `merged`: each level's HTML report, in its
  `html` folder, and its lcov file beside it, as `<level>.lcov`.
- `e2e-only.txt`: each file with lines only the end-to-end suite runs, as
  the number of those lines then the path, the most first. These are the
  logic that should get unit tests.
- `unreached.txt`: each file of which no level runs a line.

## What the end-to-end level shows

It shows which lines Verbatim's own processes ran while the suite's
scenarios ran on GitHub's runner. It cannot show:

- Whether a line's behaviour was checked: a scenario asserts what is
  spoken, so a line it ran may be wrong without failing it.
- What the scenarios the CI suite leaves out run: the local-only
  scenarios (`books/dev/src/how-to/e2e.md`).
- What a synthesizer host Core loses to a failure ran, since it is
  killed and writes no profile (above).
- Code in processes that are not Verbatim's: the applications the
  scenarios drive, such as Notepad, Explorer and Windows Terminal.
- Code no instrumented binary contains, such as code for another
  platform, which appears in no level's report and so in neither list.
- Timing as a push run has it: the instrumented build is slower, so a
  scenario that depends on timing may fail in a coverage run alone. Its
  group still reports the profiles it wrote.
