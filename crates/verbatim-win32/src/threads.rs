//! Proofs of what a thread is, each a value that only the thread it
//! describes can hold: [`Mta`], that the thread is in COM's multithreaded
//! apartment.
//!
//! Each is not `Send`, since it proves something of the thread that made
//! it, and has no public constructor but the one that makes the thread
//! what it proves.

use std::marker::PhantomData;

use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};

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
    use super::Mta;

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
