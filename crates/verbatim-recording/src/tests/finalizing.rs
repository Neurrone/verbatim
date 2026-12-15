//! Finalizing a log: its torn line, its unwritten segments and its end.

use std::num::NonZeroU64;

use super::{clock_line, core_id, kinds, log_text, opening};
use crate::finalize::{Finalized, finalize};
use crate::line::{Exit, Origin, VERSION};
use crate::load::{Ending, load_folder};

#[test]
fn finalizing_cuts_a_torn_line_deletes_unwritten_segments_and_runs_twice() {
    let folder = verbatim_test_temp::TempFolder::new("recording-finalize");
    let core = core_id(17);
    let mut first = log_text(&opening(core)).into_bytes();
    first.extend_from_slice(&[0; 16]);
    let mut second = clock_line(core, 1).text().unwrap().into_bytes();
    second.extend_from_slice(b"{\"p\":\"core-1");
    second.extend_from_slice(&[0; 32]);
    std::fs::write(folder.path().join("core-17-1-1.jsonl"), &first).unwrap();
    std::fs::write(folder.path().join("core-17-1-2.jsonl"), &second).unwrap();
    std::fs::write(folder.path().join("core-17-1-3.jsonl"), [0; 64]).unwrap();

    let unfinalized = load_folder(folder.path()).unwrap();
    assert_eq!(
        unfinalized.logs[0].ending,
        Ending::Unfinalized {
            torn: NonZeroU64::new(12)
        }
    );

    assert_eq!(
        finalize(folder.path(), core, Exit::Code(0xC000_0005), 9).unwrap(),
        Finalized::Cut(NonZeroU64::new(12).unwrap())
    );
    assert!(!folder.path().join("core-17-1-3.jsonl").exists());
    let finalized = load_folder(folder.path()).unwrap();
    let log = &finalized.logs[0];
    assert_eq!(
        log.ending,
        Ending::Finalized {
            exit: Exit::Code(0xC000_0005)
        }
    );
    assert_eq!(
        kinds(log),
        [
            (1, "process"),
            (2, "thread"),
            (3, "clock"),
            (4, "cut"),
            (5, "end")
        ]
    );
    assert_eq!(log.lines[4].line.th, Origin::Finalizer);

    // Run again, as after a recording process that ended mid-way: the log
    // is left as it is, and an unwritten segment left behind is deleted.
    std::fs::write(folder.path().join("core-17-1-3.jsonl"), [0; 64]).unwrap();
    assert_eq!(
        finalize(folder.path(), core, Exit::Unknown, 10).unwrap(),
        Finalized::Before
    );
    assert!(!folder.path().join("core-17-1-3.jsonl").exists());
    assert_eq!(load_folder(folder.path()).unwrap(), finalized);
}

#[test]
fn finalizing_writes_an_unknown_exit() {
    let folder = verbatim_test_temp::TempFolder::new("recording-unknown");
    let core = core_id(18);
    std::fs::write(
        folder.path().join("core-18-1-1.jsonl"),
        log_text(&opening(core)),
    )
    .unwrap();
    assert_eq!(
        finalize(folder.path(), core, Exit::Unknown, 9).unwrap(),
        Finalized::Whole
    );
    let log = &load_folder(folder.path()).unwrap().logs[0];
    assert_eq!(
        log.ending,
        Ending::Finalized {
            exit: Exit::Unknown
        }
    );
    assert!(
        std::fs::read_to_string(folder.path().join("core-18-1-1.jsonl"))
            .unwrap()
            .ends_with("\"en\":{\"exit\":\"unknown\"}}\n")
    );
}

/// A log the folder holds no segment of, or one whose last line is not a
/// line, is not finalized, and the refusal names it.
#[test]
fn finalizing_a_missing_or_broken_log_is_refused_naming_it() {
    let folder = verbatim_test_temp::TempFolder::new("recording-unfinalizable");
    let core = core_id(19);
    let missing = finalize(folder.path(), core, Exit::Code(0), 9).unwrap_err();
    assert_eq!(
        missing.to_string(),
        "the folder holds no segment of core-19-1"
    );
    let mut broken = log_text(&opening(core));
    broken.push_str("{\"not\":\"a line\"}\n");
    std::fs::write(folder.path().join("core-19-1-1.jsonl"), broken).unwrap();
    let error = finalize(folder.path(), core, Exit::Code(0), 9).unwrap_err();
    assert_eq!(
        error.to_string(),
        format!(
            "core-19-1, line 4: not a recording's line: \"not\" is no line kind of format version {VERSION} at line 1 column 6"
        )
    );
}

/// A log whose segments hold nothing, its process having ended before its
/// recorder wrote the header, is named empty by the loader's check and
/// deleted by finalizing, leaving the folder loadable.
#[test]
fn finalizing_deletes_a_log_that_holds_nothing() {
    let folder = verbatim_test_temp::TempFolder::new("recording-empty");
    let core = core_id(19);
    let path = folder.path().join("core-19-1-1.jsonl");
    std::fs::write(&path, [0; 64]).unwrap();
    let files = crate::load::segment_files(folder.path()).unwrap();
    assert!(crate::load::holds_nothing(&files[&core]).unwrap());
    assert!(load_folder(folder.path()).is_err());
    assert_eq!(
        finalize(folder.path(), core, Exit::Unknown, 9).unwrap(),
        Finalized::Empty
    );
    assert!(!path.exists());
    assert_eq!(load_folder(folder.path()).unwrap().logs, []);
}
