//! A start that failed, with what its cleanup could not undo.

use std::io;

use crate::scenario::foreground::WindowWaitFailure;

/// `error`, a failed start's, with `cleanup`'s failure appended when the
/// cleanup step `step` failed too, so the cause survives and the failed
/// cleanup is still reported; what the error carries for the scenario's
/// artifacts ([`WindowWaitFailure`], [`StartFailure`]) is kept.
pub(in crate::scenario) fn with_cleanup(
    mut error: io::Error,
    step: &str,
    cleanup: io::Result<()>,
) -> io::Error {
    let Err(failure) = cleanup else {
        return error;
    };
    let note = format!("\nthen {step} failed too: {failure}");
    if let Some(inner) = error.get_mut() {
        if let Some(wait) = inner.downcast_mut::<WindowWaitFailure>() {
            wait.message.push_str(&note);
            return error;
        }
        if let Some(start) = inner.downcast_mut::<StartFailure>() {
            start.message.push_str(&note);
            return error;
        }
    }
    io::Error::new(error.kind(), format!("{error}{note}"))
}

/// A start that failed once Verbatim was launched, with the logs read after
/// it was ended, each by the name it is kept under: the error such a start
/// returns, so the runner can write them to the scenario's artifacts
/// ([`write_start_failure`](crate::scenario::launch_evidence::write_start_failure)) though no [`ScenarioRun`](crate::scenario::ScenarioRun) was made to collect
/// it.
#[derive(Debug)]
pub(in crate::scenario) struct StartFailure {
    message: String,
    pub(in crate::scenario) logs: Vec<(&'static str, Vec<u8>)>,
}

impl StartFailure {
    /// `error`'s message with `logs`, as an I/O error of its kind.
    pub(super) fn error(error: &io::Error, logs: Vec<(&'static str, Vec<u8>)>) -> io::Error {
        io::Error::new(
            error.kind(),
            Self {
                message: error.to_string(),
                logs,
            },
        )
    }
}

impl std::fmt::Display for StartFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for StartFailure {}

#[cfg(test)]
mod tests {
    use std::fs;

    use verbatim_test_temp::TempFolder;

    use verbatim_log::VERBATIM_LOG;

    use super::*;
    use crate::scenario::STDERR_FILE_NAME;
    use crate::scenario::launch_evidence::{launched_verbatim, write_start_failure};

    /// A cleanup that fails after a start failed is appended to the
    /// start's error, which keeps its cause and the logs it carries
    /// for the scenario's artifacts.
    #[test]
    fn a_failed_cleanup_is_appended_to_the_start_failure_it_followed() {
        let start = StartFailure::error(
            &io::Error::other("Verbatim did not say it was ready"),
            vec![
                (STDERR_FILE_NAME, b"early".to_vec()),
                (VERBATIM_LOG, b"log".to_vec()),
            ],
        );
        let error = with_cleanup(
            start,
            "closing the harness documents",
            Err(io::Error::other("a tab did not close")),
        );
        assert_eq!(
            error.to_string(),
            "Verbatim did not say it was ready\nthen closing the harness documents failed too: a tab did not close"
        );
        assert!(launched_verbatim(&error));
        let dir = TempFolder::new("e2e-start-failure");
        write_start_failure(&dir, &error).expect("writes");
        let kept = |name| fs::read(dir.join(name)).expect("reads");
        assert_eq!(kept(STDERR_FILE_NAME), b"early");
        assert_eq!(kept(VERBATIM_LOG), b"log");
    }

    /// A start that failed before its launch says so, with its cleanup's
    /// failure too: what is on the stage is not its recording.
    #[test]
    fn a_start_that_failed_before_the_launch_launched_nothing() {
        let error = with_cleanup(
            io::Error::other("the taskbar did not answer"),
            "closing what the start opened",
            Err(io::Error::other("a tab did not close")),
        );
        assert!(!launched_verbatim(&error));
    }
}
