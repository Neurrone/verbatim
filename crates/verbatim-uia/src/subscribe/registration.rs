//! A registration: opened, moved, settled and closed by its owner.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Instant;

use verbatim_log::{self as log, Category};
use verbatim_win32::held_locks::CheckedLock;
use verbatim_win32::threads::{MayBlock, Mta};
use verbatim_windows_calls::failure::Call;
use windows::Win32::UI::Accessibility::IUIAutomationElement;
use windows::core::AgileReference;

use super::follower::describe;
use super::subscription::{Group, Part, Scope};
use super::thread::{
    Command, REGISTERING, REGISTRAR, Reply, Slot, Target, Work, ended, send_to_registrar,
};

/// A live subscription: one or more [`Part`]s registered together as one
/// event handler group, by the process's registering thread. Dropping it
/// unregisters it without waiting; [`Registration::close`] waits.
pub struct Registration {
    /// Which of the registering thread's registrations this is.
    id: u64,
    /// The way to the registering thread, until [`Registration::close`]
    /// takes it.
    commands: CheckedLock<Option<mpsc::Sender<Command>>>,
    /// The failed cached reads its callbacks have made, on UIA's threads
    /// ([`crate::calls`]).
    failed_reads: Arc<AtomicU32>,
}

/// The id the next registration is given.
pub(super) static NEXT_ID: AtomicU64 = AtomicU64::new(1);

impl Registration {
    /// Subscribes to every one of `parts` over `scope`, each with its own
    /// cache request, its elements given the base group ([`Group::Base`]),
    /// returning once registered. A later move can give a scope's elements
    /// the extended group instead ([`retarget_to`](Self::retarget_to)). The
    /// desktop's root is fetched with the first part's cache request.
    ///
    /// The registration is made on the process's registering thread, after
    /// every move and close asked for before it, and this waits for it
    /// however long it takes, with no deadline of its own: UIA ends a
    /// registration on an application that does not answer at its
    /// connection timeout ([`crate::UIA_CONNECTION_TIMEOUT`]), so a desktop-wide
    /// registration that advises several such applications waits that
    /// long for each. The time it took is logged, as handled
    /// when it passed the connection timeout.
    ///
    /// # Errors
    ///
    /// Returns the call's error if the registering thread's client, a cache
    /// request, or a handler cannot be created. An element of the scope
    /// that cannot be resolved, or on which the group cannot be
    /// registered, is skipped rather than failing the registration.
    pub fn with_parts(parts: Vec<Part>, scope: Scope) -> Call<Self> {
        let target = Target {
            scope,
            group: Group::Base,
            also: Vec::new(),
        };
        let to = describe(&target.scope);
        let failed_reads = Arc::new(AtomicU32::new(0));
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let (ready_tx, ready) = mpsc::channel();
        let started = Instant::now();
        let commands = send_to_registrar(Command::Start {
            id,
            parts,
            target,
            failed_reads: Arc::clone(&failed_reads),
            ready: ready_tx,
        })
        .map_err(|(error, _)| error)?;
        let result = ready.recv().unwrap_or_else(|_| Err(ended()));
        let elapsed = started.elapsed();
        let elapsed_ms = elapsed.as_millis();
        if elapsed > crate::UIA_CONNECTION_TIMEOUT {
            log::handled!(
                Category::Uia,
                registration = id,
                to,
                result = ?result,
                elapsed_ms,
                "a UIA subscription's first registration took longer than UIA's connection timeout"
            );
        } else if result.is_err() {
            log::handled!(
                Category::Uia,
                registration = id,
                to,
                result = ?result,
                elapsed_ms,
                "a UIA subscription's first registration failed"
            );
        } else {
            log::debug!(
                Category::Uia,
                registration = id,
                to,
                elapsed_ms,
                "a UIA subscription's first registration"
            );
        }
        result.map(|()| Self {
            id,
            commands: CheckedLock::new(Some(commands)),
            failed_reads,
        })
    }

    /// Moves the subscription to `scope`, its elements given the base group,
    /// without waiting ([`retarget_to`](Self::retarget_to)).
    pub fn retarget(&self, scope: Scope) {
        self.retarget_to(scope, Group::Base);
    }

    /// Moves the subscription to `scope`, its elements given `group`,
    /// without waiting: the registering thread adds the group to each
    /// element of the scope that does not already have it, then removes
    /// from every other element the group added there (module doc), once
    /// it has made everything asked of it before.
    pub fn retarget_to(&self, scope: Scope, group: Group) {
        self.retarget_with(scope, group, Vec::new());
    }

    /// Moves the subscription as [`retarget_to`](Self::retarget_to) does,
    /// and gives each of `also`, an element alone, the group paired with
    /// it, such as
    /// [`Group::Value`] for a focus's parent whose value changes are
    /// followed: one more `AddEventHandlerGroup` call for each
    /// that does not already have its group, and its removal when a later
    /// move leaves it out.
    pub fn retarget_with(
        &self,
        scope: Scope,
        group: Group,
        also: Vec<(AgileReference<IUIAutomationElement>, Group)>,
    ) {
        if let Some(commands) = self.lock().as_ref() {
            let _ = commands.send(Command::Retarget {
                id: self.id,
                target: Target { scope, group, also },
            });
        }
    }

    /// Waits until every move [`retarget`](Self::retarget) was asked for
    /// before this call has been made: the new handlers registered and the
    /// old ones removed, so every call those make into an application has
    /// returned. It waits as long as those calls take, and as long as the
    /// registering thread takes over what other registrations asked of it
    /// before. Returns at once if the registration is closed.
    pub fn settle(&self) {
        let (done_tx, done_rx) = mpsc::channel();
        {
            let commands = self.lock();
            let Some(commands) = commands.as_ref() else {
                return;
            };
            let sent = commands.send(Command::Settle {
                id: self.id,
                done: done_tx,
            });
            if sent.is_err() {
                return;
            }
        }
        // A disconnection means the thread ended, with nothing left to
        // move.
        let _ = done_rx.recv();
    }

    /// The failed cached reads its callbacks have made so far, on every
    /// thread UIA called them on ([`crate::calls`]).
    #[must_use]
    pub fn failed_reads(&self) -> u32 {
        self.failed_reads.load(Ordering::Relaxed)
    }

    /// Ends the subscription: every move already asked for is made, then
    /// the registering thread removes every group it registered for this
    /// registration (`RemoveEventHandlerGroup`) and its focus handler
    /// (`RemoveFocusChangedEventHandler`), each of which waits for any of
    /// its callbacks in progress to return, and releases its objects.
    /// Returns once all of that is done, except on the registering thread
    /// itself, as when the last reference to a registration's owner is
    /// dropped there with another registration's callbacks: the close is
    /// then queued and made after what the thread is doing, without
    /// waiting, since the thread cannot answer itself. Each removal is
    /// tried once; one that fails leaves its group or handler live on the
    /// registering thread's client until the thread ends (module doc).
    /// Moving or settling a closed registration does nothing; closing it
    /// again returns at once. Since the close waits for callbacks, which
    /// wait on their applications, it asks for the thread's [`MayBlock`].
    /// Dropping a registration closes it without waiting, as on the
    /// registering thread, so that a drop never blocks (Claude,
    /// 2026-12-20).
    ///
    /// ```compile_fail
    /// fn close_on_any_thread(registration: &verbatim_uia::Registration) {
    ///     // A close waits for callbacks, so it needs the thread's token.
    ///     registration.close();
    /// }
    /// ```
    pub fn close(&self, _may_block: &MayBlock) {
        self.close_with(true);
    }

    /// Ends the subscription as [`close`](Self::close) does, waiting only
    /// if `waits` and this is not the registering thread.
    fn close_with(&self, waits: bool) {
        let Some(commands) = self.lock().take() else {
            return;
        };
        let (done_tx, done_rx) = mpsc::channel();
        let sent = commands.send(Command::Close {
            id: self.id,
            done: done_tx,
        });
        drop(commands);
        if waits && sent.is_ok() && !REGISTERING.with(std::cell::Cell::get) {
            // A disconnection means the thread ended, removing everything.
            let _ = done_rx.recv();
        }
    }

    fn lock(
        &self,
    ) -> verbatim_win32::held_locks::CheckedLockGuard<'_, Option<mpsc::Sender<Command>>> {
        self.commands.lock()
    }

    /// Subscribes to every one of `parts` over `scope`, its elements given
    /// `group`, as [`with_parts`](Self::with_parts) and
    /// [`retarget_to`](Self::retarget_to) do, as the caller's registration
    /// `key`, and returns once registered, as `with_parts` does: the waiting
    /// form of [`open_answering`](Self::open_answering), which says what a
    /// key is.
    ///
    /// # Errors
    ///
    /// As [`with_parts`](Self::with_parts).
    pub fn open(key: u64, parts: Vec<Part>, scope: Scope, group: Group) -> Call<()> {
        let (ready_tx, ready) = mpsc::channel();
        let reply = Reply::new(move |result| {
            let _ = ready_tx.send(result);
        });
        let keyed = Keyed {
            parts,
            scope,
            group,
        };
        Self::open_answering(key, move |_, _| Ok(vec![keyed]), reply);
        // The reply answers once, even unmade.
        ready.recv().unwrap_or_else(|mpsc::RecvError| Err(ended()))
    }

    /// Subscribes as the caller's registration `key`, held by the
    /// registering thread rather than by a value the caller keeps, without
    /// waiting: so the caller's thread never waits on a call into an
    /// application, and another thread closes it by its key
    /// ([`close_key`](Self::close_key)). The registering thread runs
    /// `prepare` on itself, after everything asked of it before, which says
    /// what to register: each of its [`Keyed`] is registered as
    /// [`with_parts`](Self::with_parts) and
    /// [`retarget_to`](Self::retarget_to) register, in order, until one
    /// fails. `prepare` holds the objects it registers on until it runs, so
    /// that they are released on the registering thread, never on the
    /// caller's. The thread then answers `reply`, once: with the first
    /// failure, or success. Opening a key open already adds these
    /// registrations under it, ended with the others by its key, as a
    /// follow of several elements registers each.
    ///
    /// When the registering thread does not run and cannot be started, or
    /// has ended, `reply` is answered with why, and `prepare` is never run
    /// or released, since its objects may not be released on this thread.
    pub fn open_answering(
        key: u64,
        prepare: impl FnOnce(&Mta, &MayBlock) -> Call<Vec<Keyed>> + Send + 'static,
        reply: Reply,
    ) {
        let command = Command::Open {
            key,
            prepare: Box::new(prepare),
            reply,
        };
        if let Err((error, command)) = send_to_registrar(command) {
            // A reader's shell starts the thread before its root asks
            // anything, so a reader comes here only once the thread has
            // ended; the objects are leaked rather than released here.
            log::warning!(Category::Uia, key, %error,
                "a keyed UIA registration was not sent; its objects are kept unreleased");
            if let Command::Open { prepare, reply, .. } = *command {
                std::mem::forget(prepare);
                reply.answer(Err(error));
            }
        }
    }

    /// Ends the caller's registration `key`, as [`close`](Self::close)
    /// ends a registration, and returns once that is done (on the
    /// registering thread itself, without waiting, as `close` does). A key
    /// not open, or the registering thread not running, is nothing to do.
    /// It waits for callbacks, so it asks for the thread's [`MayBlock`].
    ///
    /// ```compile_fail
    /// // A keyed close waits for callbacks, so it needs the thread's token.
    /// verbatim_uia::Registration::close_key(1);
    /// ```
    pub fn close_key(key: u64, _may_block: &MayBlock) {
        Self::close_keyed(Some(key), true);
    }

    /// Ends the caller's registration `key` as
    /// [`close_key`](Self::close_key) does, without waiting: the
    /// registering thread ends it after everything asked of it before.
    pub fn close_key_queued(key: u64) {
        Self::close_keyed(Some(key), false);
    }

    /// Ends every registration opened by key ([`open`](Self::open)), as a
    /// reader's clean end does once its workers have ended, and returns once
    /// each removal is made: every callback in progress has returned, so
    /// it asks for the thread's [`MayBlock`].
    ///
    /// ```compile_fail
    /// // Closing every key waits for callbacks, so it needs the token.
    /// verbatim_uia::Registration::close_every_key();
    /// ```
    pub fn close_every_key(_may_block: &MayBlock) {
        Self::close_keyed(None, true);
    }

    fn close_keyed(key: Option<u64>, waits: bool) {
        let commands = match &*REGISTRAR.lock() {
            Slot::Started(running) if !running.join.is_finished() => running.commands.clone(),
            Slot::Idle | Slot::Started(_) | Slot::Ending => return,
        };
        let (done_tx, done_rx) = mpsc::channel();
        let done = waits.then_some(done_tx);
        let sent = commands.send(Command::CloseKeyed { key, done });
        drop(commands);
        if waits && sent.is_ok() && !REGISTERING.with(std::cell::Cell::get) {
            // A disconnection means the thread ended, removing everything.
            let _ = done_rx.recv();
        }
    }

    /// Has the registering thread run `release`, which releases objects,
    /// after everything asked of it before, without waiting: for objects of
    /// the apartment that a thread which must stay responsive holds, since
    /// a release can call into a slow application, and the registering
    /// thread may block. When the thread does not run and cannot be
    /// started, they are kept unreleased.
    pub fn release_queued(release: Work) {
        if let Err(error) = Self::run_queued(release) {
            log::warning!(Category::Uia, %error,
                "objects to release were not sent to the UIA registering thread; they are kept");
        }
    }

    /// Has the registering thread run `work` after everything asked of it
    /// before, without waiting: a rewrite reader's registrations, which
    /// share this one thread with the releases above and this crate's own
    /// registrations, so that every handler is added and removed on one
    /// thread, as UI Automation asks.
    ///
    /// # Errors
    ///
    /// The thread does not run and cannot be started: `work` is then kept
    /// unrun, never dropped, since it may hold objects of the apartment
    /// that must not be released on the calling thread.
    pub fn run_queued(work: Work) -> Call<()> {
        send_to_registrar(Command::Run(work))
            .map(drop)
            .map_err(|(error, command)| {
                std::mem::forget(command);
                error
            })
    }
}

/// One registration of a keyed open ([`Registration::open_answering`]):
/// its parts, over its scope, its elements given its group.
pub struct Keyed {
    /// What it listens for.
    pub parts: Vec<Part>,
    /// Where.
    pub scope: Scope,
    /// The group its elements are given.
    pub group: Group,
}

impl Drop for Registration {
    /// Closes it without waiting ([`Registration::close`]).
    fn drop(&mut self) {
        self.close_with(false);
    }
}
