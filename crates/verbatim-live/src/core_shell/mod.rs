//! Core's shell's Windows half (`docs/design/recording.md`, "What the shells
//! take from `verbatim-process`, mapped"): its start, its launches, its
//! link's ports and pipes, its guardian's page and its own end, so that
//! Core's shell reaches Windows only through this crate and the crates the
//! tier check names.
//!
//! [`Shell`] is the shell's [`ShellApi`]: its acts on its own process,
//! its harness and the keyboard that no hand-off line holds, each recorded
//! through `Recorded`; the keys it sends are the stroke sender's
//! (`strokes`). What the link reads and launches reaches Core's thread as
//! stamped hand-off lines, and what Core writes is the reducer's effects,
//! which the replay steps again, so neither is a call line (Claude,
//! 2026-12-11).

pub mod door;
mod strokes;

use std::convert::Infallible;

use verbatim_log::{self as log, Category};
use verbatim_model::stroke::{SentTransition, Stroke};
use verbatim_recording::utf16::Utf16;
use verbatim_win32::keyboard;
use verbatim_windows_calls::api::{Injected, Objects, ShellApi, Signalled, TestFault};

/// Core's shell's acts on its process and its harness, as Windows makes
/// them.
#[derive(Debug, Default)]
pub struct Shell;

impl Objects for Shell {
    type Element = Infallible;
    type Range = Infallible;
    type Object = Infallible;
    type Ia2 = Infallible;
    type Process = Infallible;
    type Request = Infallible;
    type Walker = Infallible;
    type Condition = Infallible;
    type Pattern = Infallible;
    type Ending = Infallible;
    type Blob = Vec<u8>;
    type Miss = Infallible;
}

impl ShellApi for Shell {
    fn ready(&mut self, name: &Utf16) -> Result<Signalled, Infallible> {
        let Ok(name) = String::from_utf16(name.units()) else {
            return Ok(Signalled::Text(Utf16::from(
                "the event's name is not Unicode",
            )));
        };
        Ok(match verbatim_process::event::set_named(&name) {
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
            TestFault::PanicCore => panic!("the injected fault panic-core"),
            TestFault::PanicThread => {
                let spawned = std::thread::Builder::new()
                    .name("verbatim-fault".to_owned())
                    .spawn(|| panic!("the injected fault panic-thread"));
                if let Err(error) = spawned {
                    log::error!(Category::Processes, %error, "the faulting thread could not start");
                }
                Ok(())
            }
            TestFault::Crash => verbatim_process::guardian::page::crash::raise_access_violation(),
            TestFault::FastFail => std::process::abort(),
            TestFault::Hang => verbatim_process::guardian::page::crash::park_forever(),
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

/// Reports `text` where a user sees it before a log exists: the console,
/// or a message box when there is none.
pub fn report(text: &str) {
    verbatim_process::report_error!("{text}");
}

/// Ends this process with `code`, as its last act, without waiting for
/// its threads.
pub fn end(code: u32) -> ! {
    verbatim_process::child::end_without_detach(code)
}

/// Parks the calling thread for good, as the main thread does once Core's
/// thread is ending the process.
pub fn park_forever() -> ! {
    verbatim_process::guardian::page::crash::park_forever()
}

/// Reports `text`, then ends the process with `code`.
pub fn fail(text: &str, code: u32) -> ! {
    report(text);
    end(code)
}

#[cfg(test)]
mod tests {
    use verbatim_recording::utf16::Utf16;
    use verbatim_windows_calls::api::{ShellApi, Signalled, TestFault};

    use super::Shell;

    /// An event no process made is answered by Windows' code, not taken
    /// for set.
    #[test]
    fn an_unmade_ready_event_answers_its_code() {
        let name = format!("verbatim-live-no-such-event-{}", std::process::id());
        let answer = Shell.ready(&Utf16::from(name.as_str())).unwrap();
        assert_eq!(answer, Signalled::Code(2));
    }

    /// A named event another handle made is set by the call.
    #[test]
    fn a_made_ready_event_is_set() {
        let name = format!("verbatim-live-ready-{}", std::process::id());
        let event = verbatim_process::event::Event::named(&name).unwrap();
        assert_eq!(
            Shell.ready(&Utf16::from(name.as_str())).unwrap(),
            Signalled::Set
        );
        assert!(event.is_set());
    }

    /// A panic on another thread returns to the caller.
    #[test]
    fn a_thread_panic_returns() {
        assert_eq!(Shell.fault(&TestFault::PanicThread), Ok(()));
    }
}
