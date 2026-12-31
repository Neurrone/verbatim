//! The registering thread: what it is sent, what it serves, and what it
//! keeps.

use std::collections::VecDeque;
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

use verbatim_log::{self as log, Category};
use verbatim_recording::line::Apartment;
use verbatim_recording::{before, recorder::Recorder};
use verbatim_win32::held_locks::CheckedLock;
use verbatim_win32::threads::{MayBlock, Mta};
use verbatim_windows_calls::failure::{Api, Call, CallError, failure};
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::UI::Accessibility::{
    IUIAutomation6, IUIAutomationCacheRequest, IUIAutomationElement,
    IUIAutomationEventHandlerGroup, TreeScope, UIA_PROPERTY_ID,
};
use windows_core::Interface;

use super::follower::{Follower, describe};
use super::handler::Handler;
use super::subscription::{Part, Scope, Subscription};
use crate::client::Uia;

/// The process's registering thread, from its first use: `None` until a
/// registration starts one. It runs until the process ends, unless it has
/// ended by itself, when the next use starts another.
static REGISTRAR: CheckedLock<Option<Registrar>> = CheckedLock::new(None);

/// The process's registering thread, as the registrations reach it.
struct Registrar {
    commands: mpsc::Sender<Command>,
    join: JoinHandle<()>,
    /// What it writes by, which another started in its place writes by too.
    recorder: &'static Recorder,
}

/// Sends `command` to the process's registering thread, which is started
/// on first use: it joins COM's multithreaded apartment and creates its
/// client before the command is sent, local calls only. Returns the way to
/// the thread, for later commands, or why the command was not sent, with the
/// command, so that a caller whose command holds objects of the apartment
/// can keep them from being released on its own thread.
pub(super) fn send_to_registrar(
    command: Command,
) -> Result<mpsc::Sender<Command>, (CallError, Box<Command>)> {
    let mut registrar = REGISTRAR.lock();
    // Only a tool or a test starts the first here: a reader's shell has started it before.
    let recorder = (registrar.as_ref()).map_or_else(before::recorder, |ran| ran.recorder);
    let commands = match running_registrar(&mut registrar, recorder) {
        Ok(commands) => commands,
        Err(error) => {
            // It is decoded here, so what it says is logged here.
            log::handled!(Category::Uia, %error, "the UIA registering thread does not run");
            return Err((
                failure(Api::Uia, error.raw_os_error().unwrap_or(E_FAIL.0)),
                Box::new(command),
            ));
        }
    };
    match commands.send(command) {
        Ok(()) => Ok(commands),
        Err(mpsc::SendError(command)) => Err((ended(), Box::new(command))),
    }
}

/// Starts the process's registering thread, if it does not run, and
/// returns once it has joined the apartment and made its client: for a
/// reader that has it running before its root asks anything of it, so that
/// no registration waits for its start. A thread started here writes its `thread`
/// line by `recorder` before anything else, then its joining and its client's making,
/// so that a recording tells what this waits for.
///
/// # Errors
///
/// The error when the thread or its client cannot be made.
pub fn start_registering_thread(recorder: &'static Recorder) -> std::io::Result<()> {
    let mut registrar = REGISTRAR.lock();
    running_registrar(&mut registrar, recorder).map(drop)
}

/// The way to the running registering thread, started now if it does not
/// run, while its slot is locked.
fn running_registrar(
    registrar: &mut Option<Registrar>,
    recorder: &'static Recorder,
) -> std::io::Result<mpsc::Sender<Command>> {
    let commands = match registrar {
        Some(running) if !running.join.is_finished() => running.commands.clone(),
        None | Some(_) => {
            let (commands, received) = mpsc::channel::<Command>();
            let (ready_tx, ready) = mpsc::channel::<std::io::Result<()>>();
            let join = MayBlock::spawn(
                verbatim_recording::threads::REGISTRATIONS,
                move |may_block| {
                    serve(recorder, &ready_tx, &received, may_block);
                },
            )?;
            match ready.recv() {
                Ok(Ok(())) => {
                    *registrar = Some(Registrar {
                        commands: commands.clone(),
                        join,
                        recorder,
                    });
                    commands
                }
                Ok(Err(error)) => {
                    let _ = join.join();
                    return Err(error);
                }
                Err(mpsc::RecvError) => {
                    let _ = join.join();
                    return Err(std::io::Error::other(
                        "the UIA registering thread ended as it started",
                    ));
                }
            }
        }
    };
    Ok(commands)
}

thread_local! {
    /// Whether this thread is the registering thread, where a
    /// registration's close cannot wait for the thread's answer.
    pub(super) static REGISTERING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The error for a registering thread that ended before it answered, which
/// made no registration: a failure, with `E_FAIL`.
pub(super) fn ended() -> CallError {
    log::handled!(
        Category::Uia,
        "the UIA registering thread ended before it answered"
    );
    failure(Api::Uia, E_FAIL.0)
}

/// What the registering thread is asked to do, each for one registration
/// but [`Command::Run`].
pub(super) enum Command {
    /// Set registration `id` up and make its first registration, replying
    /// once it is made.
    Start {
        id: u64,
        parts: Vec<Part>,
        scope: Scope,
        ready: mpsc::Sender<Call<()>>,
    },
    /// Move registration `id` to this scope.
    Retarget { id: u64, scope: Scope },
    /// Reply once every move asked for before has been made.
    Settle { id: u64, done: mpsc::Sender<()> },
    /// Remove what registration `id` registered, and reply.
    Close { id: u64, done: mpsc::Sender<()> },
    /// Run this on this thread, which may block: a release of objects, or a
    /// reader's registrations ([`Registration::run_queued`](super::registration::Registration::run_queued)).
    Run(Work),
}

impl Command {
    /// The registration the command is for.
    fn registration(&self) -> Option<u64> {
        match self {
            Self::Start { id, .. }
            | Self::Retarget { id, .. }
            | Self::Settle { id, .. }
            | Self::Close { id, .. } => Some(*id),
            Self::Run(_) => None,
        }
    }
}

/// The later move of registration `id` that lets a move of it be skipped,
/// if `queued`, the commands behind it, holds one before anything else of
/// that registration's that waits for its moves (a settle or a close):
/// only the newest scope matters.
pub(super) fn superseded<'a>(
    queued: impl IntoIterator<Item = &'a Command>,
    id: u64,
) -> Option<&'a Scope> {
    for command in queued {
        if command.registration() == Some(id) {
            return match command {
                Command::Retarget { scope, .. } => Some(scope),
                Command::Start { .. }
                | Command::Settle { .. }
                | Command::Close { .. }
                | Command::Run(_) => None,
            };
        }
    }
    None
}

/// A part's handler as the registering thread holds it: with its cache
/// request. Each group is given handlers of its own, made from
/// `subscription`, never this one: UI Automation removes a group from an
/// element by its handlers, so a handler two groups shared would leave the
/// element no handler once a move replaced one of the groups there by the
/// other.
pub(super) struct Built {
    pub(super) handler: Handler,
    pub(super) subscription: Subscription,
    pub(super) cache: IUIAutomationCacheRequest,
}

/// A group built on the registering thread for one registration and one
/// tree scope, kept for the registration's life.
pub(super) struct BuiltGroup {
    pub(super) tree_scope: TreeScope,
    pub(super) handlers: IUIAutomationEventHandlerGroup,
}

/// An element the registering thread has added a registration's group to,
/// with the group added there, which a later move removes from it.
pub(super) struct Registered {
    pub(super) element: IUIAutomationElement,
    pub(super) tree_scope: TreeScope,
    pub(super) handlers: IUIAutomationEventHandlerGroup,
}

/// The registering thread's client, also as `IUIAutomation6` for the event
/// handler groups: one for the process, which every registration's
/// handlers are added to and removed from.
pub(super) struct Client {
    pub(super) uia: Uia,
    pub(super) client: IUIAutomation6,
}

/// The registering thread: joins the apartment and creates the process's client, says whether it
/// could, then makes what it is asked, in order, until the process ends:
/// [`REGISTRAR`] holds a sender, so the wait never ends by itself. It waits
/// on its commands and wakes for nothing else.
fn serve(
    recorder: &'static Recorder,
    ready: &mpsc::Sender<std::io::Result<()>>,
    received: &mpsc::Receiver<Command>,
    may_block: &MayBlock,
) {
    let name = verbatim_recording::threads::REGISTRATIONS;
    let _ = recorder.thread(name, "registration", Apartment::Mta);
    let client = match client(recorder) {
        Ok(client) => client,
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    let _ = ready.send(Ok(()));
    REGISTERING.with(|registering| registering.set(true));
    let mut followers: Vec<Follower> = Vec::new();
    // Closed registrations with a group or focus handler whose removal
    // failed, still live on the client.
    let mut unremoved: Vec<Follower> = Vec::new();
    let mut queue: VecDeque<Command> = VecDeque::new();
    while let Ok(command) = received.recv() {
        queue.push_back(command);
        loop {
            queue.extend(received.try_iter());
            let Some(command) = queue.pop_front() else {
                break;
            };
            match command {
                Command::Start {
                    id,
                    parts,
                    scope,
                    ready,
                } => {
                    let held = (&mut followers, &mut unremoved);
                    let started = start(&client, (id, parts, &scope), held);
                    let _ = ready.send(started);
                }
                Command::Retarget { id, scope } => {
                    // Only the newest scope matters: one queued behind
                    // it, before a settle or a close that waits for it,
                    // is made instead.
                    if let Some(later) = superseded(&queue, id) {
                        log::debug!(
                            Category::Uia,
                            registration = id,
                            to = describe(&scope),
                            later = describe(later),
                            "a UIA subscription's move is skipped: a later move replaces it"
                        );
                        continue;
                    }
                    if let Some(follower) = followers.iter_mut().find(|follower| follower.id == id)
                    {
                        // No one waits on a move: what it failed is logged
                        // where it failed, and the follow's own events end
                        // it as NVDA's do.
                        if let Err(error) = follower.move_to(&client, &scope) {
                            log::handled!(Category::Uia, registration = id, %error,
                                "a UIA subscription's move registered on no element");
                        }
                    }
                }
                Command::Settle { done, .. } => {
                    let _ = done.send(());
                }
                Command::Close { id, done } => {
                    close(&client, id, &mut followers, &mut unremoved);
                    let _ = done.send(());
                }
                Command::Run(work) => work(may_block),
            }
        }
    }
}

/// Whether a registration's call into an application, which took `elapsed`,
/// ended by UIA's connection timeout: such a call reports success, so its
/// time past the timeout is the only sign.
pub(super) fn timed_out(elapsed: Duration) -> bool {
    elapsed > crate::UIA_CONNECTION_TIMEOUT
}

/// Logs one registration call into an application, `call` on `element`,
/// with its result and how long it took: as routine detail, or as handled
/// when it took longer than UIA's connection timeout or failed, a failed
/// removal's (`removal`) saying that the group it leaves live goes on
/// delivering. The element is named by its runtime id,
/// which is local; its window would take a cached read the caller's
/// element is not known to hold, or a call into the application that has
/// just failed to answer.
pub(super) fn log_call(
    (call, removal): (&str, bool),
    registration: u64,
    element: &IUIAutomationElement,
    result: Call<()>,
    elapsed: Duration,
) {
    // The runtime id is read only for a line that is written.
    let elapsed_ms = elapsed.as_millis();
    if timed_out(elapsed) {
        log::handled!(
            Category::Uia,
            registration,
            runtime_id = ?crate::com::runtime_id(element),
            ?result,
            elapsed_ms,
            "{call} took longer than UIA's connection timeout"
        );
    } else if removal && result.is_err() {
        log::handled!(
            Category::Uia,
            registration,
            runtime_id = ?crate::com::runtime_id(element),
            ?result,
            elapsed_ms,
            "{call} failed; the group stays live"
        );
    } else if result.is_err() {
        log::handled!(
            Category::Uia,
            registration,
            runtime_id = ?crate::com::runtime_id(element),
            ?result,
            elapsed_ms,
            "{call} failed"
        );
    } else {
        log::debug!(
            Category::Uia,
            registration,
            runtime_id = ?crate::com::runtime_id(element),
            elapsed_ms,
            "{call}"
        );
    }
}

/// A cache request the parts asking for its properties share.
pub(super) type SharedCache = (Arc<[UIA_PROPERTY_ID]>, IUIAutomationCacheRequest);

/// Sets registration `id` up and makes its first registration
/// ([`Follower::set_up`]), keeping it in `followers`, or what of it is
/// still live after a failure in `unremoved`.
fn start(
    client: &Client,
    (id, parts, scope): (u64, Vec<Part>, &Scope),
    (followers, unremoved): (&mut Vec<Follower>, &mut Vec<Follower>),
) -> Call<()> {
    match Follower::set_up(client, id, parts, scope) {
        Ok(mut follower) => match follower.move_to(client, scope) {
            Ok(()) => {
                followers.push(follower);
                Ok(())
            }
            // Nothing wanted holds the group, so the registration is not
            // made: its focus handlers are removed as a closed one's are.
            Err(error) => {
                unremoved.extend(follower.close(client));
                Err(error)
            }
        },
        Err((error, live)) => {
            unremoved.extend(live.map(|live| *live));
            Err(error)
        }
    }
}

/// The registering thread's client, once the thread has joined the apartment, for as
/// long as it lives.
fn client(recorder: &'static Recorder) -> std::io::Result<Client> {
    let uia = Uia::joined(&Mta::joined(recorder)?)?;
    let client = uia.client().cast()?;
    Ok(Client { uia, client })
}

/// What runs on the registering thread, which may block: a release of
/// objects, or a reader's registrations.
pub type Work = Box<dyn FnOnce(&MayBlock) + Send>;

/// Closes registration `id`, if `followers` holds it, keeping what of it
/// is still live after a failed removal in `unremoved`.
pub(super) fn close(
    client: &Client,
    id: u64,
    followers: &mut Vec<Follower>,
    unremoved: &mut Vec<Follower>,
) {
    if let Some(at) = followers.iter().position(|follower| follower.id == id)
        && let Some(live) = followers.swap_remove(at).close(client)
    {
        unremoved.push(live);
    }
}
