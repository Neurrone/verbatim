//! A registration: opened, moved, settled and closed by its owner.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Instant;

use verbatim_log::{self as log, Category};
use verbatim_win32::held_locks::CheckedLock;
use verbatim_win32::threads::MayBlock;
use verbatim_windows_calls::failure::Call;
use windows::Win32::UI::Accessibility::IUIAutomationElement;
use windows::core::AgileReference;

use super::follower::describe;
use super::subscription::{Group, Part, Scope};
use super::thread::{Command, REGISTERING, Target, Work, ended, send_to_registrar};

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
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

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
    /// (`RemoveFocusChangedEventHandler`), and releases its objects. None of
    /// them waits for a callback in progress, which may still run after it
    /// (`uia-facts/a-client-processs-events-run-on-one-worker`, `removal`).
    /// Returns once all of that is done, except on the registering thread
    /// itself, as when the last reference to a registration's owner is
    /// dropped there with another registration's callbacks: the close is
    /// then queued and made after what the thread is doing, without
    /// waiting, since the thread cannot answer itself. Each removal is
    /// tried once; one that fails leaves its group or handler live on the
    /// registering thread's client until the thread ends (module doc).
    /// Moving or settling a closed registration does nothing; closing it
    /// again returns at once. Since the close waits for calls into
    /// applications, it asks for the thread's [`MayBlock`].
    /// Dropping a registration closes it without waiting, as on the
    /// registering thread, so that a drop never blocks (Claude,
    /// 2026-12-20).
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

impl Drop for Registration {
    /// Closes it without waiting ([`Registration::close`]).
    fn drop(&mut self) {
        self.close_with(false);
    }
}
