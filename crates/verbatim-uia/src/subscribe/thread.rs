//! The registering thread: what it is sent, what it serves, and what it keeps
//! when it ends.

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use verbatim_log::{self as log, Category};
use verbatim_win32::held_locks::CheckedLock;
use verbatim_win32::threads::{MayBlock, Mta};
use verbatim_windows_calls::failure::{Api, Call, CallError, failure};
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::UI::Accessibility::{
    IUIAutomation6, IUIAutomationCacheRequest, IUIAutomationElement,
    IUIAutomationEventHandlerGroup, TreeScope, UIA_PATTERN_ID, UIA_PROPERTY_ID,
};
use windows::core::AgileReference;
use windows_core::Interface;

use super::follower::{Follower, describe};
use super::handler::Handler;
use super::registration::{Keyed, NEXT_ID};
use super::subscription::{Group, Holders, Part, Scope, Subscription};
use crate::client::Uia;

/// Where a registration is asked to listen: a scope, and the group its
/// elements are given; and further elements, each alone, with a group of
/// its own.
#[derive(Clone)]
pub(super) struct Target {
    pub(super) scope: Scope,
    pub(super) group: Group,
    pub(super) also: Vec<(AgileReference<IUIAutomationElement>, Group)>,
}

/// The process's registering thread, from its first use until
/// [`end_registering_thread`].
pub(super) static REGISTRAR: CheckedLock<Slot> = CheckedLock::new(Slot::Idle);

/// Where the process's registering thread is in its life.
pub(super) enum Slot {
    /// None runs: the next registration starts one.
    Idle,
    /// It was started, and runs unless it has ended by itself.
    Started(Registrar),
    /// [`end_registering_thread`] waits for it to end, without the slot's
    /// lock, since its end makes calls into applications: nothing is
    /// sent to it, and none is started, until it has ended.
    Ending,
}

/// The process's registering thread, as the registrations reach it.
pub(super) struct Registrar {
    pub(super) commands: mpsc::Sender<Command>,
    pub(super) join: JoinHandle<()>,
}

/// Sends `command` to the process's registering thread, which is started
/// on first use: it joins COM's multithreaded apartment and creates its
/// client before the command is sent, local calls only. The command is sent
/// while the thread's slot is locked, so an end asked for meanwhile
/// ([`end_registering_thread`]) comes after it, never between the start
/// and the command. Returns the way to the thread, for later commands, or
/// why the command was not sent, with the command, so that a caller whose
/// command holds objects of the apartment can keep them from being released
/// on its own thread.
pub(super) fn send_to_registrar(
    command: Command,
) -> Result<mpsc::Sender<Command>, (CallError, Box<Command>)> {
    let mut registrar = REGISTRAR.lock();
    let commands = match running_registrar(&mut registrar) {
        Ok(commands) => commands,
        Err(error) => {
            // It is decoded here, so what it says is logged here.
            log::handled!(Category::Uia, %error, "the UIA registering thread does not run");
            return Err((failure(Api::Uia, error.code().0), Box::new(command)));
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
/// no registration waits for its start.
///
/// # Errors
///
/// The COM error when the thread or its client cannot be made.
pub fn start_registering_thread() -> windows::core::Result<()> {
    let mut registrar = REGISTRAR.lock();
    running_registrar(&mut registrar).map(drop)
}

/// The error of a start asked for while the thread ends, or of a thread
/// that ended as it started.
fn thread_ended() -> windows::core::Error {
    windows::core::Error::new(E_FAIL, "the UIA registering thread ended")
}

/// The way to the running registering thread, started now if it does not
/// run, while its slot is locked.
pub(super) fn running_registrar(
    registrar: &mut Slot,
) -> windows::core::Result<mpsc::Sender<Command>> {
    let commands = match registrar {
        Slot::Started(running) if !running.join.is_finished() => running.commands.clone(),
        Slot::Ending => return Err(thread_ended()),
        Slot::Idle | Slot::Started(_) => {
            let (commands, received) = mpsc::channel::<Command>();
            let (ready_tx, ready) = mpsc::channel::<windows::core::Result<()>>();
            let join = MayBlock::spawn(
                verbatim_recording::threads::REGISTRATIONS,
                move |may_block| {
                    serve(&ready_tx, &received, may_block);
                },
            )
            .map_err(|e| windows::core::Error::new(E_FAIL, e.to_string()))?;
            match ready.recv() {
                Ok(Ok(())) => {
                    *registrar = Slot::Started(Registrar {
                        commands: commands.clone(),
                        join,
                    });
                    commands
                }
                Ok(Err(error)) => {
                    let _ = join.join();
                    return Err(error);
                }
                Err(mpsc::RecvError) => {
                    let _ = join.join();
                    return Err(thread_ended());
                }
            }
        }
    };
    Ok(commands)
}

/// Whether the process's registering thread runs: started by a
/// registration and not ended since ([`end_registering_thread`]).
#[must_use]
pub fn registering_thread_runs() -> bool {
    let registrar = REGISTRAR.lock();
    matches!(&*registrar, Slot::Started(running) if !running.join.is_finished())
}

/// Ends the process's registering thread, if it runs, and returns once it
/// has ended: every move and close asked for before is made, then
/// everything its client registered is removed (`RemoveAllEventHandlers`,
/// the only place that call is made, which returns while a callback in
/// progress still runs:
/// `uia-facts/a-client-processs-events-run-on-one-worker`, `removal`), its objects are released, and it leaves COM's
/// multithreaded apartment. For a process that has finished with UIA for
/// good, which [`crate::release_mta_usage`] says: a registration still
/// open then hears nothing more, and moving, settling, or closing it does
/// nothing. A later registration starts the thread again, but only once
/// this one has ended: until it has, the slot says it is ending, and a
/// registration or release asked for meanwhile is not sent, as to a thread
/// that has ended, so two threads never add and remove handlers at once.
/// The slot's lock is not held while it waits, since the wait lasts as long
/// as the calls into applications asked for before.
pub(crate) fn end_registering_thread() {
    let ending = {
        let mut registrar = REGISTRAR.lock();
        match std::mem::replace(&mut *registrar, Slot::Ending) {
            Slot::Started(running) => Some(running),
            // Another end waits for it, or none runs.
            other @ (Slot::Ending | Slot::Idle) => {
                *registrar = other;
                None
            }
        }
    };
    if let Some(Registrar { commands, join }) = ending {
        let _ = commands.send(Command::End);
        drop(commands);
        let _ = join.join();
        *REGISTRAR.lock() = Slot::Idle;
    }
}

thread_local! {
    /// Whether this thread is the registering thread, where a
    /// registration's close cannot wait for the thread's answer.
    pub(super) static REGISTERING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The error a fault point's call fails with, as a call into an
/// application that failed returns it.
pub(super) fn failed_call() -> CallError {
    failure(Api::Uia, E_FAIL.0)
}

/// How many closed or failed registrations the registering thread keeps
/// because a removal of theirs failed, as it last counted them, for a
/// fault test ([`kept_for_tests`](kept_for_tests)).
#[cfg(feature = "faults")]
static KEPT: AtomicU32 = AtomicU32::new(0);

/// Notes how many registrations the registering thread keeps, `kept`, for
/// [`kept_for_tests`](kept_for_tests), before it answers the command that changed it.
fn note_kept(kept: usize) {
    #[cfg(feature = "faults")]
    KEPT.store(u32::try_from(kept).unwrap_or(u32::MAX), Ordering::SeqCst);
    #[cfg(not(feature = "faults"))]
    let _ = kept;
}

/// How many closed or failed registrations the registering thread keeps
/// because a removal of theirs failed, as of its last answer, 0 once it
/// has ended: a desktop-wide focus handler is invisible to an
/// application's own count of the registrations it was advised of.
#[cfg(feature = "faults")]
#[must_use]
pub fn kept_for_tests() -> usize {
    usize::try_from(KEPT.load(Ordering::SeqCst)).unwrap_or(usize::MAX)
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

/// The answer to a keyed open made without waiting
/// ([`Registration::open_answering`](super::registration::Registration::open_answering)): given once, with the registration's
/// result, or, dropped unanswered, as when the registering thread ends
/// before it, with the error that the thread ended, so a registration has
/// one answer path.
pub struct Reply {
    answer: Option<Box<dyn FnOnce(Call<()>) + Send>>,
}

impl Reply {
    /// A reply that gives its answer to `answer`, on whichever thread
    /// answers: it must not block.
    pub fn new(answer: impl FnOnce(Call<()>) + Send + 'static) -> Self {
        Self {
            answer: Some(Box::new(answer)),
        }
    }

    /// Answers it.
    pub(super) fn answer(mut self, result: Call<()>) {
        if let Some(answer) = self.answer.take() {
            answer(result);
        }
    }
}

impl Drop for Reply {
    fn drop(&mut self) {
        if let Some(answer) = self.answer.take() {
            answer(Err(ended()));
        }
    }
}

/// What the registering thread is asked to do, each for one registration
/// but [`Command::End`].
pub(super) enum Command {
    /// Set registration `id` up and make its first registration, replying
    /// once it is made.
    Start {
        id: u64,
        parts: Vec<Part>,
        target: Target,
        failed_reads: Arc<AtomicU32>,
        ready: mpsc::Sender<Call<()>>,
    },
    /// Move registration `id` to this target.
    Retarget { id: u64, target: Target },
    /// Reply once every move asked for before has been made.
    Settle { id: u64, done: mpsc::Sender<()> },
    /// Remove what registration `id` registered, and reply.
    Close { id: u64, done: mpsc::Sender<()> },
    /// Set up, under the caller's registration `key`, each registration
    /// `prepare` gives, on this thread, until one fails, and reply.
    Open {
        key: u64,
        prepare: Prepare,
        reply: Reply,
    },
    /// Remove what the caller's registration `key` registered, or every
    /// keyed one's for `None`, and reply, if asked to.
    CloseKeyed {
        key: Option<u64>,
        done: Option<mpsc::Sender<()>>,
    },
    /// Run this on this thread, which may block: a release of objects, or a
    /// reader's registrations ([`Registration::run_queued`](super::registration::Registration::run_queued)).
    Run(Work),
    /// End the thread ([`end_registering_thread`]).
    End,
}

impl Command {
    /// The registration the command is for.
    fn registration(&self) -> Option<u64> {
        match self {
            Self::Start { id, .. }
            | Self::Retarget { id, .. }
            | Self::Settle { id, .. }
            | Self::Close { id, .. } => Some(*id),
            Self::Open { .. } | Self::CloseKeyed { .. } | Self::Run(_) | Self::End => None,
        }
    }
}

/// The later move of registration `id` that lets a move of it be skipped,
/// if `queued`, the commands behind it, holds one before anything else of
/// that registration's that waits for its moves (a settle or a close):
/// only the newest target matters.
pub(super) fn superseded<'a>(
    queued: impl IntoIterator<Item = &'a Command>,
    id: u64,
) -> Option<&'a Target> {
    for command in queued {
        if command.registration() == Some(id) {
            return match command {
                Command::Retarget { target, .. } => Some(target),
                Command::Start { .. }
                | Command::Settle { .. }
                | Command::Close { .. }
                | Command::Open { .. }
                | Command::CloseKeyed { .. }
                | Command::Run(_)
                | Command::End => None,
            };
        }
    }
    None
}

/// Runs `callback`, adding the failed cached reads it makes to
/// `failed_reads`, by the difference between two looks at the thread's
/// count: UIA's callback threads run nothing else of this crate's that
/// takes it.
pub(super) fn counted(failed_reads: &AtomicU32, callback: impl FnOnce()) {
    let before = crate::calls::peek_failed_reads();
    callback();
    let failed = crate::calls::peek_failed_reads().wrapping_sub(before);
    if failed != 0 {
        failed_reads.fetch_add(failed, Ordering::Relaxed);
    }
}

/// A part's handler as the registering thread holds it: with its cache
/// request, and which groups hold it. Each group is
/// given handlers of its own, made from `subscription`, never this one:
/// UI Automation removes a group from an element by its handlers, so a
/// handler two groups shared would leave the element no handler once a
/// move replaced one of the groups there by the other.
pub(super) struct Built {
    pub(super) handler: Handler,
    pub(super) subscription: Subscription,
    pub(super) cache: IUIAutomationCacheRequest,
    pub(super) holders: Holders,
}

/// A group built on the registering thread for one registration, for one
/// [`Group`] and one tree scope, kept for the registration's life.
pub(super) struct BuiltGroup {
    pub(super) group: Group,
    pub(super) tree_scope: TreeScope,
    pub(super) handlers: IUIAutomationEventHandlerGroup,
}

/// An element the registering thread has added a registration's group to,
/// with the group added there, which a later move removes from it.
pub(super) struct Registered {
    pub(super) element: IUIAutomationElement,
    pub(super) group: Group,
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

/// The registering thread: creates the process's client, says whether it
/// could, then makes what it is asked, in order, until it is ended
/// ([`end_registering_thread`]). It waits on its commands and wakes for
/// nothing else.
fn serve(
    ready: &mpsc::Sender<windows::core::Result<()>>,
    received: &mpsc::Receiver<Command>,
    may_block: &MayBlock,
) {
    let (client, mta) = match joined() {
        Ok(joined) => joined,
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    let _ = ready.send(Ok(()));
    REGISTERING.with(|registering| registering.set(true));
    let mut followers: Vec<Follower> = Vec::new();
    // Closed registrations with a group or focus handler whose removal
    // failed, still live on the client until `RemoveAllEventHandlers`.
    let mut unremoved: Vec<Follower> = Vec::new();
    let mut queue: VecDeque<Command> = VecDeque::new();
    // The registrations opened by the caller's key, with their ids.
    let mut keys: BTreeMap<u64, Vec<u64>> = BTreeMap::new();
    'serving: while let Ok(command) = received.recv() {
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
                    target,
                    failed_reads,
                    ready,
                } => {
                    let held = (&mut followers, &mut unremoved);
                    let started = start(&client, (id, parts, &target), &failed_reads, held);
                    let _ = ready.send(started);
                }
                Command::Retarget { id, target } => {
                    // Only the newest target matters: one queued behind
                    // it, before a settle or a close that waits for it,
                    // is made instead.
                    if let Some(later) = superseded(&queue, id) {
                        log::debug!(
                            Category::Uia,
                            registration = id,
                            to = describe(&target.scope),
                            later = describe(&later.scope),
                            later_group = ?later.group,
                            "a UIA subscription's move is skipped: a later move replaces it"
                        );
                        continue;
                    }
                    if let Some(follower) = followers.iter_mut().find(|follower| follower.id == id)
                    {
                        // No one waits on a move: what it failed is logged
                        // where it failed, and the follow's own events end
                        // it as NVDA's do.
                        if let Err(error) = follower.move_to(&client, &target) {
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
                Command::Open {
                    key,
                    prepare,
                    reply,
                } => {
                    let held = (&mut followers, &mut unremoved);
                    reply.answer(open_prepared(
                        &client,
                        &mut keys,
                        (key, prepare, &mta, may_block),
                        held,
                    ));
                }
                Command::Run(work) => work(may_block),
                Command::CloseKeyed { key, done } => {
                    let ids: Vec<u64> = match key {
                        Some(key) => keys.remove(&key).unwrap_or_default(),
                        None => std::mem::take(&mut keys).into_values().flatten().collect(),
                    };
                    for id in ids {
                        close(&client, id, &mut followers, &mut unremoved);
                    }
                    note_kept(unremoved.len());
                    if let Some(done) = done {
                        let _ = done.send(());
                    }
                }
                Command::End => break 'serving,
            }
        }
    }
    // SAFETY: removing the registering client's own registrations, before
    // teardown.
    let removed = unsafe { client.uia.client().RemoveAllEventHandlers() };
    let (open, closed_with_live_handlers) = (followers.len(), unremoved.len());
    if let Err(error) = removed {
        log::handled!(
            Category::Uia,
            %error,
            open,
            closed_with_live_handlers,
            "RemoveAllEventHandlers failed as the UIA registering thread ends"
        );
    } else {
        log::debug!(
            Category::Uia,
            open,
            closed_with_live_handlers,
            "the UIA registering thread ends: RemoveAllEventHandlers"
        );
    }
    // The commands not made, the handlers, the cache requests, the groups,
    // the elements, and the client are released before the thread leaves
    // the apartment `Uia::new` joined it to.
    drop(queue);
    drop(followers);
    drop(unremoved);
    note_kept(0);
    drop(client);
    mta.leave();
    crate::com::leave_mta();
}

/// Whether registration `registration`'s call into an application, which
/// took `elapsed`, ended by UIA's connection timeout: such a call reports
/// success, so its time past the timeout is the only sign. Each one is
/// an observation point for a test that counts them.
pub(super) fn timed_out(registration: u64, elapsed: Duration) -> bool {
    let timed_out = elapsed > crate::UIA_CONNECTION_TIMEOUT;
    #[cfg(any(test, feature = "faults"))]
    if timed_out {
        verbatim_faults::reach(
            verbatim_faults::Fault::RegistrationCallPassedTimeout,
            &registration,
        );
    }
    #[cfg(not(any(test, feature = "faults")))]
    let _ = registration;
    timed_out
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
    if timed_out(registration, elapsed) {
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

/// A cache request the parts asking for its properties and patterns share.
pub(super) type SharedCache = (
    Arc<[UIA_PROPERTY_ID]>,
    &'static [UIA_PATTERN_ID],
    IUIAutomationCacheRequest,
);

/// Sets registration `id` up and makes its first registration
/// ([`Follower::set_up`]), keeping it in `followers`, or what of it is
/// still live after a failure in `unremoved`.
fn start(
    client: &Client,
    (id, parts, target): (u64, Vec<Part>, &Target),
    failed_reads: &Arc<AtomicU32>,
    (followers, unremoved): (&mut Vec<Follower>, &mut Vec<Follower>),
) -> Call<()> {
    match Follower::set_up(client, id, parts, target, failed_reads) {
        Ok(mut follower) => match follower.move_to(client, target) {
            Ok(()) => {
                followers.push(follower);
                Ok(())
            }
            // Nothing wanted holds the group, so the registration is not
            // made: its focus handlers are removed as a closed one's are.
            Err(error) => {
                unremoved.extend(follower.close(client));
                note_kept(unremoved.len());
                Err(error)
            }
        },
        Err((error, live)) => {
            unremoved.extend(live.map(|live| *live));
            note_kept(unremoved.len());
            Err(error)
        }
    }
}

/// The registering thread's client, and its proof of the apartment the
/// client joined it to, which a keyed open's objects are of.
fn joined() -> windows::core::Result<(Client, Mta)> {
    let uia = Uia::new()?;
    let client = uia.client().cast()?;
    let client = Client { uia, client };
    match Mta::join() {
        Ok(mta) => Ok((client, mta)),
        Err(error) => {
            drop(client);
            crate::com::leave_mta();
            Err(error)
        }
    }
}

/// What a keyed open registers, made on the registering thread.
type Prepare = Box<dyn FnOnce(&Mta, &MayBlock) -> Call<Vec<Keyed>> + Send>;

/// What runs on the registering thread, which may block: a release of
/// objects, or a reader's registrations.
pub type Work = Box<dyn FnOnce(&MayBlock) + Send>;

/// Opens each registration `prepare` gives, run here, under the caller's
/// `key`, until one fails.
fn open_prepared(
    client: &Client,
    keys: &mut BTreeMap<u64, Vec<u64>>,
    (key, prepare, mta, may_block): (u64, Prepare, &Mta, &MayBlock),
    (followers, unremoved): (&mut Vec<Follower>, &mut Vec<Follower>),
) -> Call<()> {
    let started = Instant::now();
    let opened = prepare(mta, may_block).and_then(|keyed| {
        keyed.into_iter().try_for_each(|keyed| {
            let held = (&mut *followers, &mut *unremoved);
            open(client, keys, key, keyed, held)
        })
    });
    let elapsed_ms = started.elapsed().as_millis();
    if let Err(error) = &opened {
        log::handled!(
            Category::Uia,
            key,
            ?error,
            elapsed_ms,
            "a keyed UIA registration failed"
        );
    } else {
        log::debug!(Category::Uia, key, elapsed_ms, "a keyed UIA registration");
    }
    opened
}

/// Opens a registration of `keyed` ([`start`]) under the caller's `key`,
/// keeping its id among the key's in `keys`.
pub(super) fn open(
    client: &Client,
    keys: &mut BTreeMap<u64, Vec<u64>>,
    key: u64,
    keyed: Keyed,
    held: (&mut Vec<Follower>, &mut Vec<Follower>),
) -> Call<()> {
    let Keyed {
        parts,
        scope,
        group,
    } = keyed;
    let target = Target {
        scope,
        group,
        also: Vec::new(),
    };
    log::debug!(
        Category::Uia,
        key,
        to = describe(&target.scope),
        "a keyed UIA registration opens"
    );
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let failed_reads = Arc::new(AtomicU32::new(0));
    start(client, (id, parts, &target), &failed_reads, held)?;
    keys.entry(key).or_default().push(id);
    Ok(())
}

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
    note_kept(unremoved.len());
}
