//! Holds no code: its manifest turns on every feature that a workspace
//! member declares for tests or for the replay, all but `faults`.
//!
//! Tier: tool. No package depends on it.
//!
//! Cargo turns a member's feature on in a command when a package the
//! command selects asks for it. A command over the whole workspace has them
//! all on, and one over a few packages (`-p`) only some, so without this
//! crate the second would build the packages below them again. `cargo xtask
//! check` passes it beside every `-p` (`xtask/src/check.rs`), as
//! workspace-hack does for third-party features. The repository checks fail
//! when a member's feature is missing here
//! (`xtask/src/test_features.rs`).
