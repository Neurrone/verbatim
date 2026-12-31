//! What a live thread does that no replayed code does, each written as a call
//! is, so that a recording tells how long it took and whether it failed
//! (`books/dev/src/explanation/design/replay.md`, "What only the live run has").
//!
//! None is an input: its answer says only that it was done, or why not, for
//! whoever reads the recording. The replay passes over its lines. Like any
//! call, one holds no other but what a callback inside it makes.

use std::fmt::Display;

use super::carrier::{Carrier, Outside};
use super::{Call, Only, Writes};
use crate::json::Json;

/// Declares [`OutsideCall`] from one list, each call with its name in a line.
macro_rules! outside {
    ($($(#[$doc:meta])* $variant:ident = $method:literal;)+) => {
        /// A call that no replayed code makes.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum OutsideCall {
            $($(#[$doc])* $variant,)+
        }

        impl OutsideCall {
            /// Every one.
            #[cfg(test)]
            pub(crate) const ALL: &[Self] = &[$(Self::$variant),+];

            /// Its name, which a line's call writes after its API's.
            #[must_use]
            pub const fn method(self) -> &'static str {
                match self {
                    $(Self::$variant => $method,)+
                }
            }

            /// The call named `method`; none when the list has no such call.
            pub(crate) fn named(method: &str) -> Option<Self> {
                match method {
                    $($method => Some(Self::$variant),)+
                    _ => None,
                }
            }
        }
    };
}

outside! {
    /// The thread joins a single-threaded apartment.
    JoinSta = "join_sta";
    /// The thread joins the multithreaded apartment.
    JoinMta = "join_mta";
    /// The thread's UI Automation client is made.
    MakeClient = "make_client";
    /// The thread lets go of its client and what it kept from its calls.
    EndClient = "end_client";
    /// The thread leaves its apartment.
    LeaveApartment = "leave_apartment";
    /// A property event's value is copied from UI Automation's, before the
    /// event's `delivered` line, which holds it.
    EventValue = "event_value";
    /// A reader's main thread starts the thread its registrations are made on,
    /// and waits until that has joined its apartment and made its client.
    StartRegistering = "start_registering";
    /// Core's main thread reads its own process and integrity level.
    ReadOwn = "read_own";
    /// The configured language's words are loaded for the GUI.
    LoadWords = "load_words";
    /// The built-in modules are read, parsed and logged, at Core's start or
    /// again.
    ReadModules = "read_modules";
    /// The thread that writes the settings file is started.
    StartSaver = "start_saver";
    /// Core's port, the thread that reads its children's pipes and the control
    /// plane are started.
    StartPorts = "start_ports";
    /// The mixer, its threads and speech's thread are started.
    StartSpeech = "start_speech";
    /// The keyboard hook's thread is started, and has installed its hook.
    StartHook = "start_hook";
    /// The keyboard hook's thread is told to end by a posted message, and has
    /// ended.
    StopHook = "stop_hook";
    /// What a child is handed is made: its pipes, and a reader's ring and crash
    /// link. The thread's name says which child it is.
    MakeEnds = "make_ends";
    /// A child's process is started, on the same thread.
    LaunchChild = "launch_child";
    /// A child's process is ended, or a hung one's snapshot begun.
    EndChild = "end_child";
    /// A program is opened, to be told of its exit.
    OpenRun = "open_run";
    /// An event's sound is handed to the audio thread.
    StartSound = "start_sound";
    /// Something is posted to the GUI.
    TellGui = "tell_gui";
}

impl OutsideCall {
    /// Holds that `answer`, its recorded answer, is of the type every one of
    /// these calls has.
    pub(crate) fn answered(answer: &Json) -> Result<(), serde_json::Error> {
        serde_json::from_str::<Result<(), String>>(answer.text()).map(drop)
    }
}

/// Makes `call` by `make`, between its two lines. Its answer is `failed`'s of
/// what `make` gave.
fn made<T>(
    recorder: &dyn Writes,
    call: OutsideCall,
    make: impl FnOnce() -> T,
    failed: impl FnOnce(&T) -> Result<(), String>,
) -> T {
    let line = recorder.typed(&mut || Some(Call::Outside(call)), Only(()));
    let made = make();
    if let Some(line) = line {
        recorder.returned(line, Json::of(&failed(&made)), Only(()));
    }
    made
}

/// Makes `call`, which cannot fail, by `make`.
pub(super) fn act<T>(recorder: &dyn Writes, call: OutsideCall, make: impl FnOnce() -> T) -> T {
    made(recorder, call, make, |_| Ok(()))
}

impl<R: Writes> Carrier<Outside, R> {
    /// Makes `call`, which cannot fail, by `make`.
    pub fn act<T>(&self, call: OutsideCall, make: impl FnOnce() -> T) -> T {
        act(self.through(), call, make)
    }

    /// Makes `call` by `make`, whose answer `failed` reads: why it failed, if
    /// it did.
    pub fn judged<T>(
        &self,
        call: OutsideCall,
        make: impl FnOnce() -> T,
        failed: impl FnOnce(&T) -> Result<(), String>,
    ) -> T {
        made(self.through(), call, make, failed)
    }

    /// Makes `call` by `make`, whose error its answer tells.
    ///
    /// # Errors
    ///
    /// `make`'s.
    pub fn attempt<T, E: Display>(
        &self,
        call: OutsideCall,
        make: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        self.judged(call, make, |made| {
            made.as_ref().map(drop).map_err(ToString::to_string)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::OutsideCall;
    use crate::api::Call;
    use crate::json::Json;

    /// Each reads back as its line wrote it, and its answer is held to what
    /// every one of them answers.
    #[test]
    fn a_call_reads_back_as_written() {
        for call in OutsideCall::ALL {
            let written = serde_json::to_string(&Call::Outside(*call)).unwrap();
            let read: Call = serde_json::from_str(&written).unwrap();
            assert_eq!(read, Call::Outside(*call), "{written}");
        }
        let answers = |text: &str| {
            Call::Outside(OutsideCall::JoinSta).answered(&Json::parse(text.as_bytes()).unwrap())
        };
        assert_eq!(answers(r#"{"Err":"refused"}"#).unwrap(), []);
        assert!(answers("7").is_err());
    }
}
