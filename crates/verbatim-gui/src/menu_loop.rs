//! The menu's own loop in Core's process: its handle, its end, and what a post
//! to it answers.

use std::cell::RefCell;
use std::convert::Infallible;
use std::time::Instant;

use crossbeam_channel::{Receiver, RecvTimeoutError, SendError, Sender, bounded, unbounded};

use verbatim_recording::recorder::Recorder;
use verbatim_settings::gui::{MenuEnded, MenuPosted, ToGui};

use crate::bridge::ffi;
use crate::gui_core::GuiCore;
use crate::lifecycle::Lifecycle;
use crate::of_core::{GuiOutside, OfCore};
use crate::{GuiError, gui_thread, run_loop, shell_text};

/// A message on the GUI's channel.
#[derive(Debug)]
pub(super) enum GuiMessage {
    /// What Core tells the GUI.
    Told(ToGui),
    /// Shut the GUI down; the token is dropped once the shutdown has
    /// removed the tray icon and ended the nested loops.
    Shutdown(EndToken),
}

/// Held by a shutdown message until the GUI has carried it out, then
/// dropped, which ends its [`Ending`]'s wait.
#[derive(Debug)]
pub(super) struct EndToken(#[expect(dead_code, reason = "held for its drop")] Sender<Infallible>);

/// Sends `message` down `sender` and wakes the GUI thread to drain it: the
/// one way anything is posted to the GUI. Once the GUI's loop has returned
/// and dropped its receiver, the message is dropped and nothing is woken.
fn post(sender: &Sender<GuiMessage>, message: GuiMessage) -> MenuPosted {
    match sender.send(message) {
        Ok(()) => {
            ffi::wake_event_loop();
            MenuPosted::Taken
        }
        Err(SendError(_)) => MenuPosted::Ended,
    }
}

/// The answer to [`MenuHandle::end`]: once the GUI is gone, every wait
/// on it answers at once.
#[derive(Debug)]
#[must_use]
pub struct Ending(Receiver<Infallible>);

impl Ending {
    /// Waits until the GUI has carried out the shutdown, or `deadline`.
    pub fn wait(&self, deadline: Instant) -> MenuEnded {
        match self.0.recv_deadline(deadline) {
            Ok(never) => match never {},
            Err(RecvTimeoutError::Disconnected) => MenuEnded::Gone,
            Err(RecvTimeoutError::Timeout) => MenuEnded::TimedOut,
        }
    }
}

/// How the loop of the GUI that runs for Core ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum LoopEnd {
    /// By [`MenuHandle::end`]'s shutdown.
    Asked,
    /// Any other way, such as a `WM_QUIT` another program posted.
    Unasked,
}

/// Core's handle on its GUI, made before the GUI runs: it can only tell
/// the GUI something or end it. Cloneable and `Send`.
#[derive(Clone, Debug)]
pub struct MenuHandle {
    sender: Sender<GuiMessage>,
}

impl MenuHandle {
    /// Tells the GUI `told`.
    pub fn tell(&self, told: ToGui) -> MenuPosted {
        post(&self.sender, GuiMessage::Told(told))
    }

    /// Asks the GUI to shut down: its tray icon removed, its nested loops
    /// ended and its loop ended. A GUI whose loop has returned is gone at
    /// once.
    pub fn end(&self) -> Ending {
        let (token, ending) = bounded(0);
        // A refused post drops the token with the message.
        let _ = post(&self.sender, GuiMessage::Shutdown(EndToken(token)));
        Ending(ending)
    }
}

/// The GUI that runs for Core, to run on the process's main thread.
#[derive(Debug)]
pub struct MenuLoop {
    pub(super) receiver: Receiver<GuiMessage>,
}

/// The rewrite's GUI: its handle and its loop, both ends of its channel made
/// before it runs, so a command posted before the loop runs is taken as it
/// starts.
#[must_use]
pub fn menu() -> (MenuHandle, MenuLoop) {
    let (sender, receiver) = unbounded();
    (MenuHandle { sender }, MenuLoop { receiver })
}

impl MenuLoop {
    /// Runs the GUI on the calling thread until its loop ends, calling `outside` on
    /// this thread, each call on its windows written by `recorder`.
    ///
    /// # Errors
    ///
    /// Returns [`GuiError`] if wxWidgets fails to initialize, or if the GUI
    /// has already run in this process.
    pub fn run(
        self,
        outside: GuiOutside,
        recorder: &'static Recorder,
    ) -> Result<LoopEnd, GuiError> {
        let gui = gui_thread(recorder)?;
        let core = GuiCore {
            gui,
            receiver: self.receiver,
            of_core: OfCore::new(outside),
            lifecycle: RefCell::new(Lifecycle::new()),
        };
        let text = shell_text();
        run_loop(&core, &text)?;
        Ok(if core.lifecycle.borrow().shutting_down() {
            LoopEnd::Asked
        } else {
            LoopEnd::Unasked
        })
    }
}
