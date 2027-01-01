//! Core's shell's acts: [`Shell`] is its [`ShellApi`], its acts on its own process,
//! its harness and the keyboard that no hand-off line holds, each recorded
//! through `Recorded`; the keys it sends are the stroke sender's
//! (`strokes`). What the link reads and launches reaches Core's thread as
//! stamped hand-off lines, and what Core writes is the reducer's effects,
//! which the replay steps again, so neither is a call line (Claude,
//! 2026-12-11).

use std::convert::Infallible;

use verbatim_log::{self as log, Category};
use verbatim_model::stroke::{SentTransition, Stroke};
use verbatim_recording::recorder::Recorder;
use verbatim_recording::utf16::Utf16;
use verbatim_win32::keyboard;
use verbatim_windows_calls::api::{Injected, Misses, Recorded, ShellApi, Signalled, TestFault};

use crate::strokes;

/// Core's shell's acts on its process and its harness, as Windows makes
/// them. Another crate is given it recorded alone ([`acts`]).
#[derive(Debug)]
pub struct Shell(());

/// The shell's acts, recorded.
pub type Acts = Recorded<Shell>;

/// The shell's acts, each written by `recorder`.
#[must_use]
pub fn acts(recorder: &'static Recorder) -> Acts {
    Recorded::new(Shell(()), recorder)
}

impl Misses for Shell {
    type Miss = Infallible;
}

impl verbatim_windows_calls::api::Live for Shell {}

impl ShellApi for Shell {
    fn ready(&mut self, name: &Utf16) -> Result<Signalled, Infallible> {
        let Ok(name) = String::from_utf16(name.units()) else {
            return Ok(Signalled::Text(Utf16::from(
                "the event's name is not Unicode",
            )));
        };
        Ok(match verbatim_win32::event::set_named(&name) {
            Ok(()) => Signalled::Set,
            Err(error) => match error.raw_os_error() {
                Some(code) => Signalled::Code(code),
                None => Signalled::Text(Utf16::from(error.to_string().as_str())),
            },
        })
    }

    #[expect(
        clippy::panic,
        clippy::panic_in_result_fn,
        reason = "the injected panic is the fault itself"
    )]
    fn fault(&mut self, fault: &TestFault) -> Result<(), Infallible> {
        match fault {
            TestFault::PanicCore => panic!("the injected fault PanicCore"),
            TestFault::PanicThread => {
                let spawned = std::thread::Builder::new()
                    .name("verbatim-fault".to_owned())
                    .spawn(|| panic!("the injected fault PanicThread"));
                if let Err(error) = spawned {
                    log::error!(Category::Processes, %error, "the faulting thread could not start");
                }
                Ok(())
            }
            TestFault::Crash => verbatim_process_record::crash::raise_access_violation(),
            TestFault::FastFail => std::process::abort(),
            TestFault::Hang => verbatim_process_record::crash::park_forever(),
        }
    }

    fn send_keys(&mut self, keys: &Vec<SentTransition>) -> Result<Injected, Infallible> {
        Ok(keyboard::send(&strokes::inputs_of(
            keys,
            &keyboard::is_down,
        )))
    }

    fn release_at_exit(&mut self, strokes: &Vec<Stroke>) -> Result<Injected, Infallible> {
        Ok(keyboard::send(&strokes::releases_at_exit(
            strokes,
            &keyboard::is_down,
        )))
    }
}

#[cfg(test)]
mod tests {
    use verbatim_recording::utf16::Utf16;
    use verbatim_windows_calls::api::{ShellApi, Signalled};

    use super::Shell;

    /// An event no process made is answered by Windows' code, not taken
    /// for set.
    #[test]
    fn an_unmade_ready_event_answers_its_code() {
        let name = format!("verbatim-core-live-no-such-event-{}", std::process::id());
        let answer = Shell(()).ready(&Utf16::from(name.as_str())).unwrap();
        assert_eq!(answer, Signalled::Code(2));
    }

    /// A named event another handle made is set by the call.
    #[test]
    fn a_made_ready_event_is_set() {
        let name = format!("verbatim-core-live-ready-{}", std::process::id());
        let event = verbatim_win32::event::Event::named(&name).unwrap();
        assert_eq!(
            Shell(()).ready(&Utf16::from(name.as_str())).unwrap(),
            Signalled::Set
        );
        assert!(event.is_set());
    }
}
