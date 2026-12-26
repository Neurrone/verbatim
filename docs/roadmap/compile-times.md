# Compile times

Shorter builds after an edit, for a new worktree and on GitHub, so that every later phase waits less. Each change is measured alone, and kept only for seconds a builder or a push notices.

## What was measured

On 2026-12-25, on the development machine unless GitHub is named:

- **After an edit,** at 6 jobs, building everything the tests run: about 50 s for `verbatim-model`, 26 s for `verbatim-core-rewrite`, 27 s for `verbatim-process` and 2 s for `verbatim-guardian`. In the first three, linking test programs is 56 to 70 percent of the compiler's processor time.
- **A clean build** takes 234 s at 6 jobs, with wxWidgets already built.
- **Memory:** 6 jobs were as fast as 12 after an edit, on about half the memory. At 12, a Core edit's compilers held 10 GB, and the machine ran short.
- **On GitHub,** 2026-12-26: a push's checks end after 7 minutes (run 51946287633), where they took 15 (run 51932650160). The Windows checks run in three parts at once on each architecture (`books/dev/src/how-to/setup.md`, "What cargo xtask ci runs"). The longest is the `units` part, 400 s: about 80 s until cargo starts, 90 s for our libraries and `xtask`, up to 165 s for the test programs, and 75 s for the tests. Two runners of the same kind differ by up to half as much again, so one run's seconds say little.

## The work

- [x] The recording crates and `verbatim-audio` unoptimized where only tests use them: in GitHub's `units` part, which spares a whole test build on x64 286 s of processor time, about 70 s on its four processors. Not in the `programs` part, where two of `verbatim-guardian`'s tests of whole recordings passed their limits at opt-levels 0 and 1.
- [x] GitHub's `xtask` built with the test features, so that its libraries are used again by the tests' build: 60 s on both architectures.
- [ ] `rust-lld` as the linker. Estimate: 7 to 16 s of a `verbatim-model` edit's 50, and 3 to 6 s of a Core edit's 26.
- [ ] Fewer programs to link: one integration test program for each crate, and none for a crate with no unit tests. Then smaller debug information, and the dependencies between crates that make a small change rebuild many.
- [ ] A whole `cargo xtask ci` timed at 6 jobs, and the number of jobs set for the development machine if it holds.
- [ ] [Mr Boxington](https://github.com/jdx/mr-boxington) and sccache compared with plain Cargo and `tools/worktree-setup.sh`: a new worktree and the same edit first; then Clippy beside a test build, a change of branch, and the disk that two and three worktrees use. Dickson decides on adopting either.
