//! Session diagnostics for [`crate::protocol::Request::SessionInfo`]: the
//! agent's own session, read by [`verbatim_win32::session`], so a test
//! driven from a non-interactive session (the "session 0" problem) fails
//! with a diagnosis at the source; and whether NVDA and which Verbatim run in
//! it, for [`crate::protocol::Request::NvdaRunning`] and
//! [`crate::protocol::Request::RunningVerbatim`].

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use verbatim_guardian_live::before::{InstanceWait, Opened, instance_name, open, wait_free};
use verbatim_guardian_live::process::{Access, ProcessHandle};
use verbatim_win32::session::Station;

use crate::protocol::SessionInfo;

/// Gathers [`SessionInfo`] for the calling process.
///
/// # Errors
///
/// As [`verbatim_win32::session::current`].
pub fn current() -> windows::core::Result<SessionInfo> {
    let session = verbatim_win32::session::current()?;
    Ok(SessionInfo {
        session_id: session.id,
        // Not known to be a service's: the agent starts, and says why.
        interactive_window_station: match session.station {
            Station::Interactive => true,
            Station::NotInteractive => false,
            Station::Unread(error) => {
                eprintln!("verbatim-agent: the window station could not be read: {error}");
                true
            }
        },
        input_desktop_name: session.input_desktop_name,
    })
}

/// Whether NVDA runs in this session, found as NVDA finds a running copy
/// of itself: its window of class `wxWindowClassNR` titled `NVDA`
/// (`nvda/source/nvda.pyw`, where a failed lookup is a copy not found, as
/// it is here).
#[must_use]
pub fn nvda_running() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
    use windows::core::w;
    // SAFETY: both names are static wide strings.
    unsafe { FindWindowW(w!("wxWindowClassNR"), w!("NVDA")) }
        .is_ok_and(|window| !window.is_invalid())
}

/// How long the instance pipe is waited for while its holder answers a launch:
/// past the seconds a launch has to be answered in.
const LAUNCH_ANSWERED: Duration = Duration::from_secs(10);

/// The program of the Verbatim that runs in this session as this user, if one
/// does: the holder of the instance pipe, found as a launch finds it
/// (`take_instance` in the guardian's `launch.rs`), which ends one that is not
/// its own program. The pipe is let go unasked, so the holder goes on.
///
/// # Errors
///
/// One runs, and its program could not be read, as when it runs with more
/// rights; or whether one does could not be asked.
pub fn running_verbatim() -> io::Result<Option<PathBuf>> {
    holder(&instance_name()?)
}

/// Refuses a run that launches the Verbatim in the folder `launched_in` while
/// one from any other folder runs, whose program `running` gives: one Verbatim
/// runs in a session, and the launch would end the other (ADR 0010, "The
/// guardian"), leaving its user with no speech. One from that same folder is an
/// earlier run's, which the run ends or takes over from, since nobody else
/// starts a Verbatim there.
///
/// # Errors
///
/// Such a Verbatim runs, or `running` could not tell.
pub fn refuse_beside_verbatim(
    launched_in: &Path,
    running: impl FnOnce() -> io::Result<Option<PathBuf>>,
) -> io::Result<()> {
    let Some(program) = running()? else {
        return Ok(());
    };
    if program
        .parent()
        .is_some_and(|folder| folder.as_os_str().eq_ignore_ascii_case(launched_in))
    {
        return Ok(());
    }
    Err(io::Error::other(format!(
        "Verbatim is running, from {}, and a run of another Verbatim would end it. Exit it, then run the command again.",
        program.display()
    )))
}

/// The program that holds the instance pipe `name`, if one does.
fn holder(name: &str) -> io::Result<Option<PathBuf>> {
    let unread = |error: io::Error| {
        io::Error::other(format!(
            "Verbatim is running, and its program could not be read ({error}). Exit it, then run the command again."
        ))
    };
    loop {
        match open(name) {
            Opened::Connected(client) => {
                let image = (client.server_pid())
                    .and_then(|pid| ProcessHandle::open(pid, Access::Watch))
                    .and_then(|process| process.image());
                return image.map(Some).map_err(unread);
            }
            Opened::Gone => return Ok(None),
            Opened::HeldHigher(error) => return Err(unread(error)),
            Opened::Busy => match wait_free(name, LAUNCH_ANSWERED) {
                InstanceWait::Free | InstanceWait::Gone => {}
                InstanceWait::TimedOut => {
                    return Err(unread(io::ErrorKind::TimedOut.into()));
                }
                InstanceWait::Failed(error) => return Err(error),
            },
            Opened::Failed(error) => return Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use verbatim_guardian_live::before::{Created, create};

    use super::*;

    /// A run is refused beside a Verbatim from another folder, naming it, and
    /// not beside an earlier run's, from the folder it launches its own in.
    #[test]
    fn a_run_is_refused_beside_a_verbatim_that_is_not_an_earlier_runs() {
        let beside = |program: Option<&str>| {
            let launched_in = Path::new(r"F:\verbatim\target\e2e-stage");
            refuse_beside_verbatim(launched_in, || Ok(program.map(PathBuf::from)))
        };
        beside(None).unwrap();
        beside(Some(r"f:\Verbatim\target\e2e-stage\verbatim-guardian.exe")).unwrap();
        for users in [
            r"F:\verbatim\target\debug\verbatim-guardian.exe",
            r"F:\other\target\e2e-stage\verbatim-guardian.exe",
        ] {
            let refused = beside(Some(users)).unwrap_err().to_string();
            assert!(refused.starts_with("Verbatim is running"), "{refused}");
            assert!(refused.contains(users), "{refused}");
        }
    }

    /// The program that holds the pipe is named, and a name no one holds is no
    /// Verbatim.
    #[test]
    fn the_running_verbatim_is_the_program_that_holds_the_instance() {
        let name = format!(
            "{}-agent-test-{}",
            instance_name().expect("the instance name"),
            std::process::id()
        );
        assert_eq!(holder(&name).expect("asked"), None);
        let Created::Instance(_held) = create(&name) else {
            panic!("the create holds the instance");
        };
        let own = std::env::current_exe().expect("this program");
        assert_eq!(holder(&name).expect("asked"), Some(own));
    }
}
