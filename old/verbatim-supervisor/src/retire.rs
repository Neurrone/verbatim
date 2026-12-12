//! Ending a child cleanly: the shutdown message, a wait for the process to
//! exit, and a kill through its job only when it has not exited within
//! [`SHUTDOWN_LIMIT`]. Every way an outpost or the listener ends goes
//! through [`retire`]: Verbatim exiting, a child replaced or restarted, an
//! outpost retired or ended because its application exited.

#![forbid(unsafe_code)]

use std::time::{Duration, Instant};

use verbatim_process::{ExitRead, Waited};

use super::owner::Child;
use super::writer::{Outgoing, ToChild};
use verbatim_win32::threads::MayBlock;

/// How long a child has to exit after the shutdown message before it is
/// killed through its job.
///
/// A clean shutdown is quick (measured over the end-to-end suite: see
/// `books/dev/src/reference/crates/verbatim-outpost.md`, "Shutting down"), except while a call
/// or a remote operation into an application is in progress, which the
/// outpost lets finish rather than cut off: killing a UI Automation client
/// in the middle of a call is the leading suspect in a Windows Terminal
/// crash inside `UIAutomationCore.dll` on 2026-10-08
/// (`books/dev/src/reference/crates/verbatim-outpost.md`, "Shutting down"). Such a call ends by UIA's own timeouts
/// even when the application never answers: a call waiting on a provider
/// that does not answer is ended by UIA's transaction timeout, which
/// Verbatim sets to 10 seconds (`verbatim_uia::UIA_TRANSACTION_TIMEOUT`; a
/// classic call and a remote operation's `Execute` alike, as mockapp's
/// `remote_ops` tests pin), and the connection timeout, which Verbatim sets
/// to 2 seconds (`verbatim_uia::UIA_CONNECTION_TIMEOUT`), ends a call to a
/// provider that cannot be reached. A timeout bounds each request and
/// window message, not an operation (`books/dev/src/reference/uia-bugs.md`), so an operation
/// of several requests waits a full timeout for each one the application
/// does not answer, as a search does when it first reads its start element
/// and then walks from it in one request inside the provider; the
/// 20 seconds were chosen when Verbatim left UIA's 20-second transaction
/// timeout as it was, to cover one call UIA ends by itself, and the second
/// on top covers the shutdown's own work, so it holds the 10-second
/// timeout's one call. Waiting longer could only wait on an MSAA call or a
/// window message into a hung application, which nothing times out; that
/// one is killed.
pub(super) const SHUTDOWN_LIMIT: Duration = Duration::from_secs(21);

// The shutdown's wait holds one UIA request, which ends by its own timeout.
const _: () =
    assert!(SHUTDOWN_LIMIT.as_micros() > verbatim_model::UIA_TRANSACTION_TIMEOUT.as_micros());

/// How a child ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ending {
    /// It exited with code 0 after the shutdown message.
    Clean,
    /// It had already exited, or exited with another code: it crashed or
    /// failed rather than shutting down; its exit is logged where it was
    /// read.
    Exited,
    /// It had not exited within the limit and was killed through its job.
    Killed,
    /// It was killed through its job without its limit having passed: the
    /// wait for its exit failed, or there was no thread to end it cleanly,
    /// or that thread panicked.
    KilledOnFailure,
}

/// Ends `child`: unless it has already exited, sends it the shutdown
/// message, closes its command pipe once that is written, and waits up to
/// `limit` for it to exit; kills it through its job if it has not. Logs
/// how it ended, and every kill with `why` and what it was waiting for, as
/// a warning. `label` names the child in the log. Blocks until the child
/// has ended, so the owner runs it on a thread of its own, where blocking
/// is allowed.
pub(super) fn retire<M: ToChild>(
    child: Child<M>,
    label: &str,
    why: &str,
    limit: Duration,
    may_block: &MayBlock,
) -> Ending {
    let started = Instant::now();
    let Child { process, writer } = child;
    let contained = &process.contained;
    let process_id = process.process_id;
    if contained.has_exited() {
        writer.close();
        let exit = contained.exit();
        tracing::info!(label, %process_id, why, ?exit, "ended: it had already exited");
        return Ending::Exited;
    }
    let _ = writer.push(Outgoing::Shutdown);
    writer.close();
    let waited = contained.wait(limit);
    if let Ok(Waited::Exited) = waited {
        let exit = contained.exit();
        let elapsed_ms = started.elapsed().as_millis();
        match exit {
            ExitRead::Exited(0) => {
                tracing::info!(label, %process_id, why, elapsed_ms, "shut down cleanly");
                return Ending::Clean;
            }
            ExitRead::Exited(_) => {
                tracing::warn!(label, %process_id, why, elapsed_ms, ?exit, "exited with an error while shutting down");
            }
            // The wait above saw it exit, so a failed read of its exit
            // leaves only its code unread.
            ExitRead::Unread(_) | ExitRead::WaitFailed(_) => {
                tracing::warn!(label, %process_id, why, elapsed_ms, ?exit, "ended while shutting down, its exit code unread");
            }
            // The wait on this handle said it exited, and the read of its
            // exit waits on the same handle, so it never reads as running.
            ExitRead::Running => {
                tracing::error!(target: verbatim_model::DEFECT_TARGET, label, %process_id, why, elapsed_ms, "a process the wait saw exit reads as running");
            }
        }
        return Ending::Exited;
    }
    let ending = if let Err(error) = waited {
        tracing::error!(label, %process_id, why, %error, "killing it: the wait for its exit failed");
        Ending::KilledOnFailure
    } else {
        tracing::warn!(
            label,
            %process_id,
            why,
            limit_ms = limit.as_millis(),
            "fell back to killing: it had not exited within the shutdown limit after the shutdown message, most likely still in a call into an application that does not answer"
        );
        Ending::Killed
    };
    if let Err(error) = contained.kill(may_block) {
        tracing::error!(label, %process_id, %error, "could not be killed; its job handle is closed instead");
    }
    ending
}

/// How the children that ended during this Verbatim's life ended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShutdownSummary {
    /// Children that shut down cleanly.
    pub clean: usize,
    /// Children that had already exited, or exited with an error, when
    /// they were ended.
    pub exited: usize,
    /// Children killed because they had not exited within their time
    /// limit: the fallback.
    pub killed: usize,
    /// Children killed without their time limit having passed, because
    /// ending them cleanly failed: the wait for their exit failed, or
    /// there was no thread to end them, or it panicked.
    pub killed_on_failure: usize,
}

impl ShutdownSummary {
    /// Counts one ending.
    pub(super) fn count(&mut self, ending: Ending) {
        match ending {
            Ending::Clean => self.clean += 1,
            Ending::Exited => self.exited += 1,
            Ending::Killed => self.killed += 1,
            Ending::KilledOnFailure => self.killed_on_failure += 1,
        }
    }
}
