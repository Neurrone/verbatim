# Compile times

Shorter builds after an edit, for a new worktree and on GitHub, so that every later phase waits less. Each change is measured alone, and kept only for seconds a builder or a push notices.

## What was measured

On 2026-12-26, on the development machine unless GitHub is named, with wxWidgets and eSpeak NG already built, building everything the tests run:

- **After an edit,** at Cargo's own 12 jobs: 38 to 40 s for `verbatim-model` and 19 s for `verbatim-core-rewrite`; at 6 jobs, 41 s and 21 to 22 s. Before this phase's changes, at 6 jobs: 65 to 69 s and 30 to 36 s.
- **A clean build** takes 170 s at 12 jobs and 205 s at 6, where it took 268 s at 6, and leaves 10 GB in `target`, half of which is what makes a build after an edit quick: without incremental compilation it is 5 GB and a clean build 55 s shorter, but the same edits take 2.4 to 2.7 times as long.
- **Memory:** a build at 12 jobs takes at most 10 GB, and at 6 jobs 5.8.
- **On GitHub,** 2026-12-26: a push's checks end after 7 minutes (run 51946287633), where they took 15 (run 51932650160). The Windows checks run in three parts at once on each architecture (`books/dev/src/how-to/setup.md`, "What cargo xtask ci runs"). The longest is the `units` part, 400 s: about 80 s until cargo starts, 90 s for our libraries and `xtask`, up to 165 s for the test programs, and 75 s for the tests. Two runners of the same kind differ by up to half as much again, so one run's seconds say little.

## The work

- [x] The recording crates and `verbatim-audio` unoptimized where only tests use them: in GitHub's `units` part, 30 to 40 s of that job on x64 and 19 to 32 on ARM64, each against the same job with them optimized. Not in the `programs` part, where two of `verbatim-guardian`'s tests of whole recordings passed their limits at opt-levels 0 and 1.
- [x] GitHub's `xtask` built with the test features, so that its libraries are used again by the tests' build: 60 s on both architectures.
- [x] `rust-lld` as the linker, on x64 and ARM64: 7 to 14 s of a `verbatim-model` edit and 6 to 11 s of a Core edit here, and 11 to 14 s of building the tests on GitHub.
- [x] No debug information for third-party crates (0.7 GB less in `target`, and 4 to 9 s of a `verbatim-model` edit), and `lto = "off"` for development builds (18 s of a clean build). With it, cargo builds a crate a second time when only a procedural macro reaches it in some commands and a library too in others: `strsim`, which `crates/workspace-hack/Cargo.toml` keeps to one build.
- [x] Rust 1.101.0: 24 s of a clean build and 4 to 6 s of a `verbatim-model` edit.
- [ ] Fewer programs to link: one integration test program for each crate, and none for a crate with no unit tests. Then smaller debug information, and the dependencies between crates that make a small change rebuild many.
- [x] The number of jobs: Cargo's own, 12 on the development machine, since at least 4.7 GB stayed free. `-j 6` is for a build beside something large, 35 s longer from clean and 1 to 3 s after an edit.
- [ ] [Mr Boxington](https://github.com/jdx/mr-boxington) and sccache compared with plain Cargo and `tools/worktree-setup.sh`: a new worktree and the same edit first; then Clippy beside a test build, a change of branch, and the disk that two and three worktrees use. Dickson decides on adopting either.
