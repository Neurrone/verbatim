//! Core's control plane: one thread of its own, which
//! owns the pipe's instances and every connection, with its session,
//! subscriptions and outgoing queue, and the startup speech history, and
//! waits on one completion port where every pipe operation completes and
//! other threads post.
//!
//! It answers what needs nothing of Core's itself, and hands the rest to
//! Core through a [`CoreSink`] with a [`Responder`] whose answer, or drop,
//! posts the one reply back. Core's thread only posts to it
//! ([`PlaneInbox`]), which takes no lock. A connection's requests are
//! answered one at a time, in order: while one is out to Core, the next line
//! waits in the connection's bytes.
//!
//! It keeps two facts of speech's, each told it by a post as it changes and
//! read by nothing else: the synthesizer that runs, for `Status`, and the
//! last [`LATENCY_KEPT`] finished latency records, for `Latency`. A post
//! never waits, however far behind the plane is, and is taken in the order
//! posted, so a client that has read a frame is answered with what was
//! posted before it. The plane is started once, before speech, and lives as
//! long as Core serves; a new Core's plane has been told nothing yet, and
//! answers that no synthesizer runs and no record is there.

mod faults;
mod pipe;
mod posting;
mod serving;

use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use verbatim_log::{self as log, Category};
use verbatim_process::link::RootPort;

use crate::protocol::{OutpostStatus, ReloadOf};
use verbatim_model::Pid;
use verbatim_rule_types::ModuleName;

pub use faults::{CoreFault, FAULTS_REFUSED, Keyboard, NO_HOOK};
use pipe::{build_owner_only_security_descriptor, pipe_handle};
use posting::ToPlane;
pub use posting::{Answer, Broadcast, PlaneGone, PlaneInbox, Responder};
use serving::{Accepting, History, Life, Plane, Synthesizer};

/// How many bytes one read of a connection asks for.
const READ_SIZE: usize = 4096;

/// How many frames a connection's queue may hold: a subscriber with this
/// many still to be written when the next is broadcast is dropped, so that it
/// sees its stream end rather than miss a frame.
const OUTBOUND_QUEUE_DEPTH: usize = 256;

/// The most speech frames kept for the first subscriber: far more than
/// Verbatim says at startup, so a long wait before anyone subscribes cannot
/// grow the history without bound.
const STARTUP_HISTORY_LIMIT: usize = 1024;

/// The most finished latency records kept.
const LATENCY_KEPT: usize = 100;

/// What a client reads when Core drops its request unanswered.
pub const ABANDONED: &str = "Core dropped the request unanswered";

/// A request the plane hands to Core, each with the one way to answer it,
/// or Core's end; the plane's failure.
#[derive(Debug)]
pub enum Forwarded {
    /// [`Request::Status`]: answered with [`ReplyPayload::Status`](crate::protocol::ReplyPayload::Status), whose
    /// active synthesizer the plane fills in as it writes the reply.
    Status(Responder),
    /// [`Request::DumpFocus`]: answered with [`ReplyPayload::Focus`](crate::protocol::ReplyPayload::Focus).
    DumpFocus(Responder),
    /// [`Request::DumpQueue`]: answered with [`ReplyPayload::Queue`](crate::protocol::ReplyPayload::Queue).
    DumpQueue(Responder),
    /// [`Request::AwaitIdle`](crate::protocol::Request::AwaitIdle).
    AwaitIdle {
        /// The numbered input to wait for, if any.
        after: Option<u64>,
        /// How long Core waits, on its own clock.
        within: Duration,
        /// Its answer.
        reply: Responder,
    },
    /// [`Request::DumpTree`](crate::protocol::Request::DumpTree).
    DumpTree {
        /// Whether locations are read.
        locations: bool,
        /// Its answer.
        reply: Responder,
    },
    /// [`Request::ReloadRules`](crate::protocol::Request::ReloadRules), of a
    /// name that can be a module's.
    ReloadRules {
        /// Which modules'.
        of: ReloadOf<ModuleName>,
        /// Its answer.
        reply: Responder,
    },
    /// [`Request::Quit`](crate::protocol::Request::Quit), which the connection's end answers.
    Quit,
    /// [`Request::InjectFault`](crate::protocol::Request::InjectFault) in a
    /// debug build, of a fault Core raises: like `Quit`, it carries no
    /// responder, for the reason its request's docs give.
    InjectFault(CoreFault),
    /// [`Request::DumpRecorder`]: answered with
    /// [`ReplyPayload::DumpRecorder`](crate::protocol::ReplyPayload::DumpRecorder)
    /// once Core's shell has written the dump.
    DumpRecorder(Responder),
    /// [`Request::StartRecording`].
    StartRecording {
        /// The recording's folder.
        folder: String,
        /// Whether it has a video.
        video: bool,
        /// Its answer.
        reply: Responder,
    },
    /// [`Request::StopRecording`].
    StopRecording(Responder),
    /// [`Request::OpenMenu`]: answered with [`ReplyPayload::Ok`](crate::protocol::ReplyPayload::Ok) once the
    /// menu is asked to open, as a click on the tray icon opens it.
    OpenMenu(Responder),
    /// The plane's port wait failed: its thread has returned, and no
    /// request will come.
    PlaneFailed(io::Error),
}

/// The error a reload of `name` is answered, which can be no module's.
fn no_module_name(name: &str) -> String {
    format!("{name:?} can be no module's name")
}

/// Where the plane hands Core what it forwards: the shell's post to Core's
/// inbox. A request Core's inbox refuses is dropped, and its responder's
/// drop answers it.
pub type CoreSink = Box<dyn FnMut(Forwarded) + Send>;

/// What Core answers to `Status`; the plane adds the active synthesizer as
/// it writes the reply.
#[derive(Debug)]
pub struct CoreStatus {
    /// Core's process id.
    pub pid: Pid,
    /// Verbatim's version.
    pub version: String,
    /// One entry per outpost.
    pub outposts: Vec<OutpostStatus>,
    /// Whether Verbatim is ready for input.
    pub ready: bool,
}

/// How [`ControlPlane::finish`] ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Finished {
    /// Every connection was closed with its frames written.
    Done,
    /// The bound passed with a connection still writing.
    TimedOut,
    /// The plane's thread had already ended.
    Gone,
}

/// The control plane's thread, as Core's shell holds it. Dropped, it
/// finishes as [`ControlPlane::finish`] does, within [`DROP_BOUND`], so its
/// thread has ended and its pipe is released.
#[derive(Debug)]
pub struct ControlPlane {
    inbox: PlaneInbox,
    /// Disconnected once the plane's thread has dropped its records, its
    /// pipe's handles among them, whether it returned or panicked.
    ended: mpsc::Receiver<Never>,
}

/// Nothing is ever sent on [`ControlPlane::ended`]: only its sender's drop.
#[derive(Debug)]
enum Never {}

/// How long a dropped plane waits for its thread to finish.
pub const DROP_BOUND: Duration = Duration::from_secs(1);

impl ControlPlane {
    /// Starts the plane on the pipe `name`: makes its first instance on the
    /// calling thread, so a pipe another process holds fails the call, then
    /// starts the plane's thread, which hands Core each request through
    /// `core`. `keyboard` is whether Core installs its keyboard hook, which
    /// the hook's injected panic needs.
    ///
    /// # Errors
    ///
    /// Returns the error if the pipe is held or cannot be made, or the
    /// thread or its port cannot start.
    pub fn start_on(name: &str, keyboard: Keyboard, core: CoreSink) -> io::Result<Self> {
        let security = build_owner_only_security_descriptor()?;
        let first = pipe_handle(name, &security, true)?;
        let (started, start) = mpsc::channel();
        let (ending, ended) = mpsc::channel::<Never>();
        log::info!(Category::Control, pipe = name, "control plane listening");
        let name = name.to_owned();
        thread::Builder::new()
            .name("verbatim-control-plane".to_owned())
            .spawn(move || {
                // Dropped last, after the plane's records.
                let _ending = ending;
                let mut port = match RootPort::new() {
                    Ok(port) => port,
                    Err(error) => {
                        let _ = started.send(Err(error));
                        return;
                    }
                };
                let file = match port.associate(first) {
                    Ok(file) => file,
                    Err(error) => {
                        let _ = started.send(Err(error));
                        return;
                    }
                };
                let inbox = port.inbox();
                if started.send(Ok(inbox.clone())).is_err() {
                    return;
                }
                let mut plane = Plane {
                    port,
                    name,
                    security,
                    inbox,
                    accepting: Accepting::Stopped,
                    connections: BTreeMap::new(),
                    history: History::Keeping(Vec::new()),
                    life: Life::Serving,
                    core,
                    keyboard,
                    synthesizer: Synthesizer::NotStarted,
                    latency: VecDeque::with_capacity(LATENCY_KEPT),
                };
                plane.accept(file);
                plane.run();
            })?;
        let inbox = start.recv().map_err(|_ended| {
            io::Error::other("the control plane's thread ended as it started")
        })??;
        Ok(Self {
            inbox: PlaneInbox(inbox),
            ended,
        })
    }

    /// Where other threads post frames.
    #[must_use]
    pub fn inbox(&self) -> PlaneInbox {
        self.inbox.clone()
    }

    /// Ends the plane: stops accepting and reading, writes every frame
    /// posted before this call to each connection, and closes it; waits up
    /// to `bound` for that.
    #[must_use]
    pub fn finish(&self, bound: Duration) -> Finished {
        if self.inbox.0.post(ToPlane::Finish).is_err() {
            return Finished::Gone;
        }
        match self.ended.recv_timeout(bound) {
            Ok(never) => match never {},
            Err(mpsc::RecvTimeoutError::Timeout) => Finished::TimedOut,
            Err(mpsc::RecvTimeoutError::Disconnected) => Finished::Done,
        }
    }
}

impl Drop for ControlPlane {
    fn drop(&mut self) {
        match self.finish(DROP_BOUND) {
            Finished::Done | Finished::Gone => {}
            Finished::TimedOut => {
                log::warning!(
                    Category::Control,
                    bound = ?DROP_BOUND, "the dropped control plane did not finish by its bound"
                );
            }
        }
    }
}

#[cfg(test)]
mod tests;
