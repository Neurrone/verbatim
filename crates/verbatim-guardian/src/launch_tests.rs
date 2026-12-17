//! The texts of a launch's failures.

use std::io;
use std::path::PathBuf;

use super::{Cause, EndMiss, Failure, HolderMiss};

/// Each failure says itself in plain words Verbatim's embedded English has,
/// and its detail has the system's code where a call gave one.
#[test]
fn every_failure_has_its_words_and_its_code() {
    let denied = || io::Error::from_raw_os_error(5);
    let name = r"\\.\pipe\verbatim".to_owned();
    let unended = |cause, miss| Failure::Unended { cause, miss };
    let squatter = || Cause::Squatter(Some(PathBuf::from(r"C:\other.exe")));
    let replace_failed = "Couldn't end the running Verbatim, abandoning start.";
    let unreached = "Couldn't reach the running Verbatim, abandoning start.";
    let start_failed = "Couldn't start Verbatim.";
    let with_code = [
        (Failure::Unnamed(denied()), start_failed),
        (
            Failure::Uncreated {
                name,
                error: denied(),
            },
            start_failed,
        ),
        (
            Failure::HeldHigher(denied()),
            "Couldn't replace the running Verbatim, which has more rights than this one or belongs to another account. Abandoning start.",
        ),
        (Failure::PipeUnwaited(denied()), unreached),
        (Failure::Unopened(denied()), unreached),
        (Failure::Unasked(denied()), unreached),
        (Failure::ExitUnwaited(denied()), replace_failed),
        (
            Failure::Unchecked(HolderMiss::Unopenable(denied())),
            replace_failed,
        ),
        (
            unended(Cause::Staying, EndMiss::Unended(denied())),
            replace_failed,
        ),
        (
            unended(squatter(), EndMiss::Unwaited(denied())),
            replace_failed,
        ),
    ];
    for (failure, plain) in with_code {
        assert_eq!(super::text(failure.plain()), plain, "{failure:?}");
        assert!(failure.to_string().contains("(os error 5)"), "{failure}");
    }
    for (failure, plain, detail) in [
        (
            Failure::Busy,
            unreached,
            "It was busy with another launch for 45 seconds.",
        ),
        (
            Failure::Declined,
            "Couldn't replace the running Verbatim, which is still running. Abandoning start.",
            "It could not check the process that asked it to exit.",
        ),
        (
            unended(Cause::Unanswering, EndMiss::Running),
            replace_failed,
            "It did not answer within 45 seconds. Once ended, the process did not exit within 2 seconds.",
        ),
        (
            unended(squatter(), EndMiss::Running),
            replace_failed,
            r"A program that is not Verbatim holds the instance pipe: C:\other.exe. Once ended, the process did not exit within 2 seconds.",
        ),
    ] {
        assert_eq!(super::text(failure.plain()), plain, "{failure:?}");
        assert_eq!(failure.to_string(), detail);
    }
}
