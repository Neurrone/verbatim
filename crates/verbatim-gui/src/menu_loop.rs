//! The menu's own loop in Core's process: its handle, its end, and what a post
//! to it answers.

use std::cell::RefCell;
use std::convert::Infallible;
use std::time::Instant;

use crossbeam_channel::{Receiver, RecvTimeoutError, SendError, Sender, bounded, unbounded};

use verbatim_config::dialog::ToDialog;

use crate::bridge::ffi;
use crate::gui_core::{GuiCore, Menu};
use crate::lifecycle::Lifecycle;
use crate::{GuiError, Placement, exit_only_items, gui_thread, run_loop, shell_text};

/// A message on the GUI's own channel, which both menus have.
#[derive(Debug)]
pub(super) enum GuiMessage {
    /// Pop the menu, as this says.
    ShowMenu(Placement),
    /// What Core tells the settings dialog.
    Dialog(Box<ToDialog>),
    /// Shut the GUI down; the token is dropped once the shutdown has
    /// removed the tray icon and ended the nested loops.
    Shutdown(EndToken),
}

/// Held by a shutdown message until the GUI has carried it out, then
/// dropped, which ends its [`Ending`]'s wait.
#[derive(Debug)]
pub(super) struct EndToken(
    #[expect(dead_code, reason = "held for its drop")] pub(super) Sender<Infallible>,
);

/// Sends `message` down `sender` and wakes the GUI thread to drain it: the
/// one way anything is posted to the GUI. Once the GUI's loop has returned
/// and dropped its receiver, the message is dropped and nothing is woken.
pub(super) fn post<M>(sender: &Sender<M>, message: M) -> Posted {
    match sender.send(message) {
        Ok(()) => {
            ffi::wake_event_loop();
            Posted::Taken
        }
        Err(SendError(_)) => Posted::Ended,
    }
}

/// What became of a post to the GUI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum Posted {
    /// The GUI's channel took it.
    Taken,
    /// The GUI's loop has returned and dropped its channel.
    Ended,
}

/// How the wait for the GUI's end ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum Ended {
    /// The GUI has removed its tray icon and ended its nested loops, or its
    /// loop had already returned.
    Gone,
    /// The deadline came first.
    TimedOut,
}

/// The answer to [`MenuHandle::end`]: once the GUI is gone, every wait
/// on it answers at once.
#[derive(Debug)]
#[must_use]
pub struct Ending(Receiver<Infallible>);

impl Ending {
    /// Waits until the GUI has carried out the shutdown, or `deadline`.
    pub fn wait(&self, deadline: Instant) -> Ended {
        match self.0.recv_deadline(deadline) {
            Ok(never) => match never {},
            Err(RecvTimeoutError::Disconnected) => Ended::Gone,
            Err(RecvTimeoutError::Timeout) => Ended::TimedOut,
        }
    }
}

/// How the exit-only GUI's loop ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum LoopEnd {
    /// By [`MenuHandle::end`]'s shutdown.
    Asked,
    /// Any other way, such as a `WM_QUIT` another program posted.
    Unasked,
}

/// The rewrite's handle on the exit-only GUI, made before the GUI runs: it
/// can only pop the menu, tell the settings dialog something or end the GUI. Cloneable and `Send`.
#[derive(Clone, Debug)]
pub struct MenuHandle {
    sender: Sender<GuiMessage>,
}

impl MenuHandle {
    /// Asks the GUI to pop the menu, as `at` says.
    pub fn show(&self, at: Placement) -> Posted {
        post(&self.sender, GuiMessage::ShowMenu(at))
    }

    /// Tells the settings dialog `told`.
    pub fn tell(&self, told: ToDialog) -> Posted {
        post(&self.sender, GuiMessage::Dialog(Box::new(told)))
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

/// The exit-only GUI, to run on the process's main thread.
#[derive(Debug)]
pub struct MenuLoop {
    receiver: Receiver<GuiMessage>,
}

/// What the exit-only menu's Exit calls, on the GUI thread.
pub type Quit = Box<dyn Fn() + Send>;

/// The rewrite's GUI: its handle and its loop, both ends of its channel made
/// before it runs, so a command posted before the loop runs is taken as it
/// starts.
#[must_use]
pub fn menu() -> (MenuHandle, MenuLoop) {
    let (sender, receiver) = unbounded();
    (MenuHandle { sender }, MenuLoop { receiver })
}

impl MenuLoop {
    /// Runs the exit-only GUI on the calling thread until its loop ends,
    /// calling `quit` on this thread when Exit is chosen and allowed.
    ///
    /// # Errors
    ///
    /// Returns [`GuiError`] if wxWidgets fails to initialize, or if the GUI
    /// has already run in this process.
    pub fn run(self, quit: Quit) -> Result<LoopEnd, GuiError> {
        let gui = gui_thread()?;
        let core = GuiCore {
            gui,
            receiver: self.receiver,
            menu: Menu::ExitOnly(quit),
            lifecycle: RefCell::new(Lifecycle::new()),
        };
        let text = shell_text(exit_only_items());
        run_loop(&core, &text)?;
        Ok(if core.lifecycle.borrow().shutting_down() {
            LoopEnd::Asked
        } else {
            LoopEnd::Unasked
        })
    }
}
