//! Proofs of what a thread is, each a value that only the thread it
//! describes can hold: [`MayBlock`], that work that may block is allowed
//! on it, and [`Mta`], that the thread is in COM's multithreaded apartment.
//!
//! Each is not `Send`, since it proves something of the thread that made
//! it, and has no public constructor but the one that makes the thread
//! what it proves.

use std::marker::PhantomData;
use std::thread::JoinHandle;

use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};

/// Proof that work that may block is allowed on this thread: a thread
/// [`MayBlock::spawn`] started, which no one waits on to stay responsive.
///
/// A thread that must stay responsive, such as a reader's main or hook
/// thread, or a callback thread of UI Automation's, is never given one.
/// Three kinds of work that may block ask for one, so they do not compile
/// there: opening a reader's element on its way to a worker
/// (`verbatim_reader_rules_rewrite::platform::UnopenedElement::open`),
/// whose last release can call into its application,
/// `verbatim_process::Contained::kill`, which waits for a process to end,
/// and the waiting closes of a UI Automation registration
/// (`verbatim_uia::Registration::close`, `close_key`, `close_every_key`),
/// which wait for its calls into applications; a registration's drop closes it without
/// waiting. One does not ask for one: the drop of an application's COM
/// object held some other way, which only a debug build catches, by ending
/// the process on a thread marked as one that must stay responsive
/// (`crate::calls::forbid_com`).
///
/// Not `Send`, and made only inside the thread `spawn` starts, so no other
/// thread can hold one:
///
/// ```compile_fail
/// use verbatim_win32::threads::MayBlock;
///
/// fn wait(_: &MayBlock) {}
///
/// // The calling thread was not started by `MayBlock::spawn`.
/// wait(&MayBlock { _thread: std::marker::PhantomData });
/// ```
///
/// ```compile_fail
/// use verbatim_win32::threads::MayBlock;
///
/// let handle = MayBlock::spawn("worker", |may_block| {
///     let kept = may_block.clone();
///     // A token does not leave its thread.
///     std::thread::spawn(move || drop(kept));
/// });
/// ```
///
/// Nor `Sync`, so no other thread borrows one:
///
/// ```compile_fail
/// use verbatim_win32::threads::MayBlock;
///
/// let handle = MayBlock::spawn("worker", |may_block| {
///     std::thread::scope(|scope| {
///         scope.spawn(|| drop(may_block));
///     });
/// });
/// ```
///
/// A clone stays on the thread, so it may be kept in a value that lives on
/// it, such as a worker's.
#[derive(Clone, Debug)]
pub struct MayBlock {
    /// The thread's own.
    _thread: PhantomData<*const ()>,
}

impl MayBlock {
    /// Starts a thread named `name` where work that may block is allowed,
    /// and runs `body` on it with the thread's token.
    ///
    /// # Errors
    ///
    /// The error when the thread cannot be started.
    pub fn spawn<T: Send + 'static>(
        name: impl Into<String>,
        body: impl FnOnce(&Self) -> T + Send + 'static,
    ) -> std::io::Result<JoinHandle<T>> {
        std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                let may_block = Self {
                    _thread: PhantomData,
                };
                body(&may_block)
            })
    }
}

/// Proof that this thread is in the multithreaded apartment. Not `Send`: it
/// proves something of the thread that made it. The thread stays in the
/// apartment while it lives, since leaving takes it ([`Mta::leave`]).
///
/// It does not hold the apartment for the process: an object made in it
/// stays callable from the apartment's other threads because whatever
/// made it holds the apartment, as UI Automation's first-time setup does
/// before any client is made (`verbatim_uia::InMta`).
#[derive(Debug)]
pub struct Mta {
    /// The thread's own.
    _thread: PhantomData<*const ()>,
}

impl Mta {
    /// Joins this thread to the multithreaded apartment.
    ///
    /// # Errors
    ///
    /// The COM error when the joining fails, as on a thread already in a
    /// single-threaded apartment.
    pub fn join() -> windows::core::Result<Self> {
        // SAFETY: CoInitializeEx with no reserved pointer is always sound;
        // the returned HRESULT is inspected rather than assumed successful.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok()?;
        Ok(Self {
            _thread: PhantomData,
        })
    }

    /// Leaves the apartment, balancing [`Mta::join`], once the thread holds
    /// no COM object, so that its releases are not left to the thread's
    /// thread-local destructors.
    pub fn leave(self) {
        // SAFETY: balances the successful CoInitializeEx of `join` on this
        // thread, which `self`, made there and not `Send`, proves.
        unsafe { CoUninitialize() };
    }
}

#[cfg(test)]
mod tests {
    use super::{MayBlock, Mta};

    /// A thread `spawn` started runs its body with its token, under its
    /// name, and hands back what the body returns.
    #[test]
    fn a_spawned_thread_runs_its_body_with_its_token() {
        let name = MayBlock::spawn("may-block-test", |_: &MayBlock| {
            std::thread::current().name().map(str::to_owned)
        });
        let name = name.expect("a thread").join().expect("its body");
        assert_eq!(name.as_deref(), Some("may-block-test"));
    }

    /// A thread joins the apartment and leaves it, and joins again.
    #[test]
    fn a_thread_joins_and_leaves_the_apartment() {
        std::thread::spawn(|| {
            Mta::join().expect("the apartment").leave();
            Mta::join().expect("the apartment again").leave();
        })
        .join()
        .expect("the thread");
    }
}
