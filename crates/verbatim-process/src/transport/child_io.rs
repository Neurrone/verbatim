//! A child's own I/O thread: its commands read and its messages' writes
//! finished on one port.

use std::io;
use std::os::windows::io::OwnedHandle;
use std::sync::Arc;

use verbatim_log::{self as log, Category};

use super::frame::Parts;
use super::port_reader::{PortReader, Reading};
use super::sender::{Backlog, Sender};
use crate::overlapped::{Completions, Port};

/// The key a child's command pipe carries on its I/O thread's port.
const COMMANDS_KEY: usize = 1;

/// The key its message pipe's writes carry there.
const MESSAGES_KEY: usize = 2;

/// What a child's I/O thread does after a command ([`ChildIo::serve`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Serving {
    /// Goes on reading commands.
    Continue,
    /// Stops: the command was the last, the shutdown.
    Stop,
}

/// Why [`ChildIo::serve`] returned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Served {
    /// The command handler said to stop.
    Stopped,
    /// verbatim.exe closed the command pipe between frames.
    CommandsEnded,
}

/// A child's side of its two pipes (`books/dev/src/reference/crates/verbatim-process.md`, "Why the transport is built this way"): one I/O thread, waiting only on a
/// completion port, reads verbatim.exe's commands and finishes the writes
/// to verbatim.exe that pended, while every thread that produces a message
/// writes it itself through the [`Sender`] [`new`](Self::new) returns. A
/// child calls it once at startup with its two inherited overlapped ends.
pub struct ChildIo {
    port: Arc<Port>,
    commands: PortReader,
    completions: Completions,
}

impl ChildIo {
    /// The I/O side over `commands`, the end the child reads, and the
    /// sender for `messages`, the end it writes, holding frames in
    /// `backlog` while a write is in flight. Both ends must be overlapped.
    ///
    /// # Errors
    ///
    /// Returns the error of making the port or associating either end.
    pub fn new<B: Backlog>(
        commands: OwnedHandle,
        messages: OwnedHandle,
        backlog: B,
    ) -> io::Result<(Self, Sender<B>)> {
        let port = Arc::new(Port::new()?);
        let commands = PortReader::new(port.associate(commands, COMMANDS_KEY)?);
        let sender = Sender::on_port(messages, backlog, Arc::clone(&port), MESSAGES_KEY)?;
        Ok((
            Self {
                port,
                commands,
                completions: Completions::with_capacity(8),
            },
            sender,
        ))
    }

    /// Serves the port on the calling thread, the child's I/O thread: hands
    /// `command` the parts of each command frame, in order, as it is read,
    /// and finishes `sender`'s writes that pend. Returns once `command`
    /// says to stop, when nothing after that command is handed out, or
    /// once verbatim.exe closes the command pipe.
    ///
    /// # Errors
    ///
    /// Returns the error of a wait on the port, of a command pipe that
    /// failed or ended inside a frame, or of `command`.
    pub fn serve<B: Backlog>(
        &mut self,
        sender: &Sender<B>,
        mut command: impl FnMut(Parts<'_>) -> io::Result<Serving>,
    ) -> io::Result<Served> {
        let Self {
            port,
            commands,
            completions,
        } = self;
        // The first read starts as a wake-up with the reader's key.
        port.post(COMMANDS_KEY)?;
        let mut stopped = false;
        loop {
            port.wait(completions, None)?;
            for completion in completions.iter() {
                if completion.key == sender.key() {
                    sender.complete(&completion);
                    continue;
                }
                if completion.key != COMMANDS_KEY || stopped {
                    continue;
                }
                let reading = commands.take(&completion, port, |body| {
                    if !stopped && command(body)? == Serving::Stop {
                        stopped = true;
                    }
                    Ok(())
                });
                if let Reading::Ended(ended) = reading
                    && !stopped
                {
                    ended?;
                    return Ok(Served::CommandsEnded);
                }
            }
            if stopped {
                return Ok(Served::Stopped);
            }
        }
    }

    /// Waits, serving the port, until `sender`, which the caller has
    /// closed, has written everything and closed its pipe: a child never
    /// exits with a write in flight, since its exit would cancel the write
    /// and cut the frame (`books/dev/src/reference/crates/verbatim-process.md`, "Why the transport is built this way").
    /// Commands read meanwhile are not handed out. The wait is for the
    /// completions alone; verbatim.exe's time limit for the shutdown bounds
    /// it.
    pub fn finish<B: Backlog>(&mut self, sender: &Sender<B>) {
        while !sender.is_finished() {
            if let Err(error) = self.port.wait(&mut self.completions, None) {
                log::warning!(
                    Category::Processes,
                    %error, "the I/O thread's port failed with writes in flight"
                );
                return;
            }
            for completion in self.completions.iter() {
                if completion.key == sender.key() {
                    sender.complete(&completion);
                }
            }
        }
    }
}
