# Compile times

Shorter builds after an edit, for a new worktree and on GitHub, so that every later phase waits less. Each change is measured alone, and kept only for seconds a builder or a push notices.

## What was measured

On 2026-12-25, on the development machine unless GitHub is named:

- **After an edit,** at 6 jobs, building everything the tests run: about 50 s for `verbatim-model`, 26 s for `verbatim-core-rewrite`, 27 s for `verbatim-process` and 2 s for `verbatim-guardian`. In the first three, linking test programs is 56 to 70 percent of the compiler's processor time.
- **A clean build** takes 234 s at 6 jobs, with wxWidgets already built.
- **Memory:** 6 jobs were as fast as 12 after an edit, on about half the memory. At 12, a Core edit's compilers held 10 GB, and the machine ran short.
- **On GitHub,** "programs the tests run" is the largest step: about 355 s on x64 and 158 s on ARM64, however small the change, because the cache keeps only third-party crates. An imitation here took 180 s. Of its compile time, about 30 percent is the crates of ours built at opt-level 3, and 16 percent is 15 of our libraries built twice, first for `xtask` and then apparently again with the test features on.

## The work

- [ ] The recording crates and `verbatim-audio` built at a lower opt-level where only tests use them, if the tests stay within their time: they were raised (db9420843) so that debug builds finish a recording four times sooner. Estimate: at most 100 s on GitHub's x64 job.
- [ ] GitHub's `xtask` built with the test features, so that its libraries are used again by the tests' build. Estimate: at most 55 s on x64, partly the same seconds as the item above.
- [ ] `rust-lld` as the linker. Estimate: 7 to 16 s of a `verbatim-model` edit's 50, and 3 to 6 s of a Core edit's 26.
- [ ] Fewer programs to link: one integration test program for each crate, and none for a crate with no unit tests. Then smaller debug information, and the dependencies between crates that make a small change rebuild many.
- [ ] A whole `cargo xtask ci` timed at 6 jobs, and the number of jobs set for the development machine if it holds.
- [ ] [Mr Boxington](https://github.com/jdx/mr-boxington) and sccache compared with plain Cargo and `tools/worktree-setup.sh`: a new worktree and the same edit first; then Clippy beside a test build, a change of branch, and the disk that two and three worktrees use. Dickson decides on adopting either.
