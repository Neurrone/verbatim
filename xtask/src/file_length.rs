//! The `cargo xtask ci` limit on a Rust file's length: at most [`LIMIT`]
//! lines, tests included, for every `.rs` file under `crates/` and `xtask/`,
//! so that a file can be read whole and its counterpart in NVDA found.
//!
//! [`EXCEPTIONS`] names the files allowed over it, each with what removes
//! it. An exception whose file is at or under the limit, or is gone, fails
//! too, so the list only shrinks. Each finding is one line starting
//! `file length: `.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use crate::waits::{collect_crate_files, collect_rust_files};

/// The most lines a file may have.
const LIMIT: usize = 1000;

/// The walk kinds' first build, typed protocol part 3, which rewrites the
/// readers' steps.
const WALK_KINDS: &str = "the walk kinds' first build splits it as it rewrites it";

/// The build that makes reads table-driven.
const TABLE_READS: &str = "deleted once reads are table-driven";

/// The build that splits the crates still over the limit.
const SECOND_SPLIT: &str = "the second split build";

/// The files over the limit, from the workspace root, each with what
/// removes it from this list.
const EXCEPTIONS: &[(&str, &str)] = &[
    ("crates/verbatim-protocol/src/peer/batch.rs", WALK_KINDS),
    (
        "crates/verbatim-reader-rules-rewrite/src/node.rs",
        WALK_KINDS,
    ),
    (
        "crates/verbatim-reader-rules-rewrite/src/execute.rs",
        WALK_KINDS,
    ),
    (
        "crates/verbatim-reader-rules-rewrite/src/execute/steps_tests.rs",
        WALK_KINDS,
    ),
    ("crates/verbatim-uia/src/shape/mod.rs", TABLE_READS),
    ("crates/verbatim-uia/src/shape/shapes.rs", TABLE_READS),
    ("crates/mockapp/src/msaa.rs", SECOND_SPLIT),
    ("crates/mockapp/src/uia.rs", SECOND_SPLIT),
    ("crates/mockapp/src/uia/text.rs", SECOND_SPLIT),
    ("crates/verbatim-agent/src/focus.rs", SECOND_SPLIT),
    ("crates/verbatim-agent/src/process.rs", SECOND_SPLIT),
    ("crates/verbatim-agent/src/protocol.rs", SECOND_SPLIT),
    ("crates/verbatim-agent/src/server.rs", SECOND_SPLIT),
    ("crates/verbatim-api-matrix/src/common.rs", SECOND_SPLIT),
    ("crates/verbatim-audio/src/mixer/mod.rs", SECOND_SPLIT),
    ("crates/verbatim-audio/src/mixer/store.rs", SECOND_SPLIT),
    ("crates/verbatim-audio/tests/mixer.rs", SECOND_SPLIT),
    ("crates/verbatim-config/src/themes.rs", SECOND_SPLIT),
    ("crates/verbatim-control/src/plane.rs", SECOND_SPLIT),
    ("crates/verbatim-control/src/protocol.rs", SECOND_SPLIT),
    ("crates/verbatim-control/src/server.rs", SECOND_SPLIT),
    (
        "crates/verbatim-core-rewrite/src/machinery/commands.rs",
        SECOND_SPLIT,
    ),
    (
        "crates/verbatim-core-rewrite/src/machinery/focus.rs",
        SECOND_SPLIT,
    ),
    (
        "crates/verbatim-core-rewrite/src/machinery/focus/record.rs",
        SECOND_SPLIT,
    ),
    (
        "crates/verbatim-core-rewrite/src/machinery/links.rs",
        SECOND_SPLIT,
    ),
    (
        "crates/verbatim-core-rewrite/src/machinery/queue.rs",
        SECOND_SPLIT,
    ),
    (
        "crates/verbatim-core-rewrite/src/machinery/reducer.rs",
        SECOND_SPLIT,
    ),
    (
        "crates/verbatim-core-rewrite/src/machinery/what.rs",
        SECOND_SPLIT,
    ),
    ("crates/verbatim-core-rewrite/src/tests.rs", SECOND_SPLIT),
    (
        "crates/verbatim-core-rewrite/src/tests/drain.rs",
        SECOND_SPLIT,
    ),
    (
        "crates/verbatim-core-rewrite/src/tests/events.rs",
        SECOND_SPLIT,
    ),
    (
        "crates/verbatim-core-rewrite/src/tests/focus.rs",
        SECOND_SPLIT,
    ),
    (
        "crates/verbatim-core-rewrite/src/tests/msaa.rs",
        SECOND_SPLIT,
    ),
    (
        "crates/verbatim-core-rewrite/src/tests/peers.rs",
        SECOND_SPLIT,
    ),
    (
        "crates/verbatim-core-rewrite/src/tests/requests.rs",
        SECOND_SPLIT,
    ),
    ("crates/verbatim-core-shell/src/shell.rs", SECOND_SPLIT),
    ("crates/verbatim-e2e/src/agent_client.rs", SECOND_SPLIT),
    ("crates/verbatim-e2e/src/scenario.rs", SECOND_SPLIT),
    ("crates/verbatim-e2e/src/speech.rs", SECOND_SPLIT),
    ("crates/verbatim-guardian/src/run.rs", SECOND_SPLIT),
    ("crates/verbatim-gui/src/lib.rs", SECOND_SPLIT),
    ("crates/verbatim-gui/src/theme_panel.rs", SECOND_SPLIT),
    ("crates/verbatim-i18n/src/lib.rs", SECOND_SPLIT),
    ("crates/verbatim-input-windows/src/hook.rs", SECOND_SPLIT),
    ("crates/verbatim-input/src/state.rs", SECOND_SPLIT),
    (
        "crates/verbatim-listener-logic-rewrite/tests/protocol.rs",
        SECOND_SPLIT,
    ),
    ("crates/verbatim-live/src/lib.rs", SECOND_SPLIT),
    ("crates/verbatim-model/src/property.rs", SECOND_SPLIT),
    ("crates/verbatim-model/src/theme.rs", SECOND_SPLIT),
    ("crates/verbatim-process/examples/crossing.rs", SECOND_SPLIT),
    ("crates/verbatim-process/src/lib.rs", SECOND_SPLIT),
    ("crates/verbatim-process/src/link.rs", SECOND_SPLIT),
    ("crates/verbatim-process/src/overlapped.rs", SECOND_SPLIT),
    ("crates/verbatim-process/src/transport.rs", SECOND_SPLIT),
    ("crates/verbatim-protocol/src/peer/tell.rs", SECOND_SPLIT),
    ("crates/verbatim-protocol/src/peer/tests.rs", SECOND_SPLIT),
    (
        "crates/verbatim-reader-rules-rewrite/src/event.rs",
        SECOND_SPLIT,
    ),
    (
        "crates/verbatim-reader-rules-rewrite/src/execute/calls_tests.rs",
        SECOND_SPLIT,
    ),
    (
        "crates/verbatim-reader-rules-rewrite/src/platform/composed.rs",
        SECOND_SPLIT,
    ),
    (
        "crates/verbatim-reader-rules-rewrite/src/scripted.rs",
        SECOND_SPLIT,
    ),
    (
        "crates/verbatim-reader-rules-rewrite/src/values.rs",
        SECOND_SPLIT,
    ),
    (
        "crates/verbatim-reader-rules-rewrite/src/values_tests.rs",
        SECOND_SPLIT,
    ),
    ("crates/verbatim-recording-line/src/line.rs", SECOND_SPLIT),
    ("crates/verbatim-recording/src/load.rs", SECOND_SPLIT),
    ("crates/verbatim-recording/src/recorder.rs", SECOND_SPLIT),
    ("crates/verbatim-recording/src/tests.rs", SECOND_SPLIT),
    ("crates/verbatim-speech/src/manager.rs", SECOND_SPLIT),
    ("crates/verbatim-speech/src/theme.rs", SECOND_SPLIT),
    ("crates/verbatim-speech/tests/pipeline.rs", SECOND_SPLIT),
    ("crates/verbatim-term-sim/src/oracle.rs", SECOND_SPLIT),
    ("crates/verbatim-term-sim/tests/oracle.rs", SECOND_SPLIT),
    (
        "crates/verbatim-test-console/src/bin/verbatim-stream-test/phase.rs",
        SECOND_SPLIT,
    ),
    ("crates/verbatim-text/src/terminal_reading.rs", SECOND_SPLIT),
    (
        "crates/verbatim-text/src/terminal_reading/tests.rs",
        SECOND_SPLIT,
    ),
    ("crates/verbatim-text/src/terminal_rows.rs", SECOND_SPLIT),
    (
        "crates/verbatim-text/src/terminal_rows/tests.rs",
        SECOND_SPLIT,
    ),
    ("crates/verbatim-trace-waits/src/main.rs", SECOND_SPLIT),
    ("crates/verbatim-uia-rops/src/builder.rs", SECOND_SPLIT),
    ("crates/verbatim-uia-rops/src/instruction.rs", SECOND_SPLIT),
    ("crates/verbatim-uia-rops/src/operation.rs", SECOND_SPLIT),
    ("crates/verbatim-uia/src/client.rs", SECOND_SPLIT),
    ("crates/verbatim-uia/src/subscribe.rs", SECOND_SPLIT),
    ("crates/verbatim-windows-calls/src/api.rs", SECOND_SPLIT),
    (
        "crates/verbatim-windows-calls/src/api/tests.rs",
        SECOND_SPLIT,
    ),
    ("xtask/src/main.rs", SECOND_SPLIT),
    ("xtask/src/nvda.rs", SECOND_SPLIT),
    ("xtask/src/ownership.rs", SECOND_SPLIT),
    ("xtask/src/reach.rs", SECOND_SPLIT),
    ("xtask/src/sealing.rs", SECOND_SPLIT),
    ("xtask/src/selfcheck.rs", SECOND_SPLIT),
];

/// Runs the check from the workspace root `root`, returning its findings as
/// the error.
pub fn check(root: &Path) -> Result<(), String> {
    let mut report = String::new();
    for finding in findings(&lengths(root)?, EXCEPTIONS) {
        let _ = writeln!(report, "file length: {finding}");
    }
    if report.is_empty() {
        Ok(())
    } else {
        Err(report)
    }
}

/// The line count of every `.rs` file under `crates/` and `xtask/` in
/// `root`, build output left out, by its path from `root` with `/` between
/// names.
fn lengths(root: &Path) -> Result<BTreeMap<String, usize>, String> {
    let mut files = Vec::new();
    collect_crate_files(root, &mut files)?;
    collect_rust_files(&root.join("xtask"), &mut files)?;
    files
        .into_iter()
        .map(|file| {
            let source = fs::read_to_string(&file)
                .map_err(|error| format!("{}: {error}", file.display()))?;
            let path = file.strip_prefix(root).unwrap_or(&file);
            let path = path.display().to_string().replace('\\', "/");
            Ok((path, source.lines().count()))
        })
        .collect()
}

/// Each file of `lengths` over the limit that `exceptions` does not name,
/// then each exception that no longer holds.
fn findings(lengths: &BTreeMap<String, usize>, exceptions: &[(&str, &str)]) -> Vec<String> {
    let excepted = |path: &str| exceptions.iter().any(|(name, _)| *name == path);
    let over = lengths
        .iter()
        .filter(|(path, lines)| **lines > LIMIT && !excepted(path))
        .map(|(path, lines)| {
            format!("{path}: {lines} lines, over {LIMIT}: split it by what its code is about")
        });
    let stale = exceptions.iter().filter_map(|(path, reason)| {
        let found = match lengths.get(*path) {
            Some(lines) if *lines > LIMIT => return None,
            Some(lines) => format!("{lines} lines, within {LIMIT}"),
            None => "no such file".to_owned(),
        };
        Some(format!(
            "{path}: {found}: remove its exception ({reason}) from xtask/src/file_length.rs"
        ))
    });
    over.chain(stale).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The findings over a small tree of `files`, each a path and its line
    /// count, with `exceptions`.
    fn found(files: &[(&str, usize)], exceptions: &[(&str, &str)]) -> Vec<String> {
        let root = verbatim_test_temp::TempFolder::new("xtask-file-length");
        for folder in ["crates", "xtask"] {
            fs::create_dir(root.path().join(folder)).unwrap();
        }
        for (path, lines) in files {
            let path = root.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "//\n".repeat(*lines)).unwrap();
        }
        findings(&lengths(root.path()).unwrap(), exceptions)
    }

    #[test]
    fn a_file_over_the_limit_fails_wherever_it_is() {
        assert_eq!(
            found(
                &[
                    ("crates/a/src/at.rs", LIMIT),
                    ("crates/a/src/over.rs", LIMIT + 1),
                    ("crates/a/tests/over.rs", LIMIT + 1),
                    ("crates/a/notes.txt", LIMIT + 1),
                    ("crates/a/target/generated.rs", LIMIT + 1),
                    ("xtask/src/over.rs", LIMIT + 1),
                ],
                &[]
            ),
            [
                "crates/a/src/over.rs: 1001 lines, over 1000: split it by what its code is about",
                "crates/a/tests/over.rs: 1001 lines, over 1000: split it by what its code is about",
                "xtask/src/over.rs: 1001 lines, over 1000: split it by what its code is about",
            ]
        );
    }

    #[test]
    fn an_exception_holds_only_while_its_file_is_over_the_limit() {
        let files = [
            ("crates/a/src/over.rs", LIMIT + 1),
            ("crates/a/src/split.rs", LIMIT),
        ];
        assert_eq!(
            found(&files, &[("crates/a/src/over.rs", "a later build")]),
            Vec::<String>::new()
        );
        assert_eq!(
            found(
                &files,
                &[
                    ("crates/a/src/over.rs", "a later build"),
                    ("crates/a/src/split.rs", "a later build"),
                    ("crates/a/src/gone.rs", "a later build"),
                ]
            ),
            [
                "crates/a/src/split.rs: 1000 lines, within 1000: remove its exception (a later build) from xtask/src/file_length.rs",
                "crates/a/src/gone.rs: no such file: remove its exception (a later build) from xtask/src/file_length.rs",
            ]
        );
    }
}
