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
    let replace_failed = "replace-failed";
    let unreached = "replace-unreached";
    let start_failed = "start-failed";
    let with_code = [
        (Failure::Unnamed(denied()), start_failed),
        (
            Failure::Uncreated {
                name,
                error: denied(),
            },
            start_failed,
        ),
        (Failure::HeldHigher(denied()), "replace-refused"),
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
    // `text` answers a message that is not there with its id.
    let said_by = |failure: &Failure, plain| {
        assert_eq!(failure.plain(), plain, "{failure:?}");
        assert!(verbatim_i18n::message(plain).is_some(), "{plain}");
    };
    for (failure, plain) in with_code {
        said_by(&failure, plain);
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
            "replace-declined",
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
        said_by(&failure, plain);
        assert_eq!(failure.to_string(), detail);
    }
}
