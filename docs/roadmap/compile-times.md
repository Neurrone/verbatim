# Compile times

Shorter builds after an edit, for a new worktree and on GitHub, so that every later phase waits less. Each change is measured alone, and kept only for seconds a builder or a push notices.

## What was measured

On 2026-12-26, on the development machine unless GitHub is named, with wxWidgets and eSpeak NG already built, building everything the tests run:

- **After an edit,** at Cargo's own 12 jobs: 38 to 40 s for `verbatim-model` and 19 s for `verbatim-core-rewrite`; at 6 jobs, 41 s and 21 to 22 s. Both were taken before the fewer programs below, which save about 4 s more of the first. Before this phase's changes, at 6 jobs: 65 to 69 s and 30 to 36 s.
- **A clean build** takes 170 s at 12 jobs and 205 s at 6, where it took 268 s at 6. Dropping unused dependencies and features, measured since, saves about 10 s more. After a few edits `target` holds 9.3 GB, nearly half of it what makes a build after an edit quick: without incremental compilation `target` is half the size and a clean build 55 s shorter, but the same edits take 2.4 to 2.7 times as long.
- **Memory:** a build at 12 jobs takes at most 10 GB, and at 6 jobs 5.8.
- **On GitHub,** a push's checks end after 7 minutes (run 51954630596), where they took 15 (run 51932650160). The Windows checks run in three parts at once on each architecture (`books/dev/src/how-to/setup.md`, "What cargo xtask ci runs"). Seconds of each job, x64 then ARM64: `lints` 168 and 166, `units` 380 and 403, `programs` 308 and 380, `api-matrix` 340 and 347; the end-to-end suite takes 264 and Linux 291. Of `units`, 63 and 110 s pass until cargo starts, 80 to 95 s are our libraries and `xtask`, and the other 200 to 215 are the test programs' build and the tests. A fourth part would shorten a push by at most 25 s, since `programs` and `api-matrix` are nearly as long. Two runners of the same kind differ by up to half as much again, so one run's seconds say little.

## The work

- [x] The recording crates unoptimized where only tests use them: in GitHub's `units` part, 39 to 41 s of that job on x64 and 19 to 34 on ARM64, each against the same job with them optimized. `verbatim-audio` stays optimized, because its tests across threads would show, on ARM64, a wrong memory ordering that only optimized code brings out. Not in the `programs` part, where two of `verbatim-guardian`'s tests of whole recordings passed their limits at opt-levels 0 and 1.
- [x] GitHub's `xtask` built with the test features, so that its libraries are used again by the tests' build: 60 s on both architectures.
- [x] `rust-lld` as the linker, on x64 and ARM64: 7 to 14 s of a `verbatim-model` edit and 6 to 11 s of a Core edit here, and 11 to 14 s of building the tests on GitHub.
- [x] No debug information for third-party crates (0.7 GB less in `target`, and 4 to 9 s of a `verbatim-model` edit), and `lto = "off"` for development builds (18 s of a clean build). With it, cargo builds a crate a second time when only a procedural macro reaches it in some commands and a library too in others: `strsim`, which `crates/workspace-hack/Cargo.toml` keeps to one build.
- [x] Rust 1.101.0: 24 s of a clean build and 4 to 6 s of a `verbatim-model` edit.
- [x] Fewer programs to link: one integration test program for each crate, and none for a crate with no unit tests. 74 test programs instead of 99: about 4 s of a `verbatim-model` edit and 0.5 GB of `target`.
- [ ] The dependencies between crates that make a small change rebuild many: 45 crates depend on `verbatim-model`.
- [x] The number of jobs: Cargo's own, 12 on the development machine, since at least 4.7 GB stayed free. `-j 6` is for a build beside something large, 35 s longer from clean and 1 to 3 s after an edit.
- [ ] [Mr Boxington](https://github.com/jdx/mr-boxington) and sccache compared with plain Cargo and `tools/worktree-setup.sh`: a new worktree and the same edit first; then Clippy beside a test build, a change of branch, and the disk that two and three worktrees use. Dickson decides on adopting either.
