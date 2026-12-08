//! A COM object of the multithreaded apartment carried between the threads
//! in it ([`InMta`]), and the proof that a thread is in it ([`Mta`]).
//!
//! A proxy made in the multithreaded apartment may be called from any
//! thread in that apartment, with no marshalling: that is what the
//! apartment is. An `IUIAutomationElement` UI Automation gives a thread in
//! it is such an object, so the reader's root, its workers and UI
//! Automation's own callback threads, which are all in it, may pass one
//! between them as it is, where an agile reference would cost a call into
//! the global interface table to make and another to resolve.
//!
//! What this rests on: the apartment lives while any thread is in it, and
//! UI Automation's first-time setup holds it for the process
//! (`CoIncrementMTAUsage`, the client's `Setup::Done`), so an object made in
//! it stays callable from every thread that holds an [`Mta`]. A process that
//! gives that hold back ([`crate::release_mta_usage`]) does so only once no
//! [`InMta`] value is left, as a reader does at its clean end, after every
//! worker has ended.

use std::marker::PhantomData;
use std::mem::ManuallyDrop;

/// Proof that this thread is in the multithreaded apartment, and that UI
/// Automation's setup holds the apartment for the process. Not `Send`: it
/// proves something of the thread that made it. The thread stays in the
/// apartment while it lives, since leaving takes it ([`Mta::leave`]).
#[derive(Debug)]
pub struct Mta {
    /// The thread's own.
    _thread: PhantomData<*const ()>,
}

impl Mta {
    /// Joins this thread to the multithreaded apartment, once UI
    /// Automation's first-time setup holds it for the process.
    ///
    /// # Errors
    ///
    /// The COM error when the setup or the joining fails, as on a thread
    /// already in a single-threaded apartment.
    pub fn join() -> windows::core::Result<Self> {
        crate::client::ensure_ready()?;
        crate::com::init_mta()?;
        Ok(Self {
            _thread: PhantomData,
        })
    }

    /// Leaves the apartment, balancing [`Mta::join`], once the thread holds
    /// no COM object, so that its releases are not left to the thread's
    /// thread-local destructors.
    pub fn leave(self) {
        crate::com::leave_mta();
    }
}

/// A COM object of the multithreaded apartment, which may cross to another
/// thread in it. It is made and opened only with an [`Mta`], so no thread
/// outside the apartment calls it. A clone is an `AddRef`, which COM's
/// proxy answers in this process, and a drop a `Release`, made on whichever
/// thread drops it: the reader's threads that hold one are all in the
/// apartment.
///
/// A drop of an application's object on a thread that must stay responsive
/// (`verbatim_win32::calls::forbid_com`), a reader's main or hook thread,
/// ends the process in debug builds, after writing why to standard error
/// and the log: a final release can call into a hung application and wait
/// for it. A client ([`crate::Uia`]) is UI Automation's own object in this
/// process, whose release calls no application, and is let go anywhere.
///
/// Only a COM interface, or a wrapper of this crate's that holds nothing
/// else that a thread could race on, is held ([`Apartment`]):
///
/// ```compile_fail
/// use std::rc::Rc;
/// use verbatim_uia::{InMta, Mta};
///
/// let mta = Mta::join().unwrap();
/// let _ = InMta::new(&mta, Rc::new(0));
/// ```
#[derive(Clone, Debug)]
pub struct InMta<T: Apartment> {
    /// Dropped only by [`InMta`]'s drop, after its check, or taken out by
    /// [`InMta::into_inner`].
    object: ManuallyDrop<T>,
}

/// What [`InMta`] may hold: a COM interface, whose `AddRef` and `Release`
/// are thread-safe, or one of this crate's wrappers of one with values
/// that are themselves thread-safe ([`crate::ById`], [`crate::Uia`]).
pub trait Apartment: sealed::Sealed {}

impl<T: sealed::Sealed> Apartment for T {}

mod sealed {
    pub trait Sealed {
        /// Whether its last release can call into an application, which a
        /// thread that must stay responsive never makes.
        const CALLS_OUT: bool;
    }

    // Any interface, an application's proxy among them.
    impl<T: windows::core::Interface> Sealed for T {
        const CALLS_OUT: bool = true;
    }
    // An element and the `Arc` of the ids its cache holds.
    impl Sealed for crate::ById {
        const CALLS_OUT: bool = true;
    }
    // A client: UI Automation's own object in this process.
    impl Sealed for crate::Uia {
        const CALLS_OUT: bool = false;
    }
}

// SAFETY: an object made in the multithreaded apartment may be called from
// any thread in it (the module comment), and a COM interface's reference
// count is thread-safe: `InMta` holds only such an object or a wrapper of
// one with thread-safe values (`Apartment`), is made only on a thread in
// the apartment (`InMta::new` takes its `Mta`), and opened only on one
// (`InMta::get` takes its `Mta`), and the apartment outlives every value by
// the setup's hold.
unsafe impl<T: Apartment> Send for InMta<T> {}

impl<T: Apartment> InMta<T> {
    /// `object`, made on this thread, in the apartment.
    pub const fn new(_: &Mta, object: T) -> Self {
        Self {
            object: ManuallyDrop::new(object),
        }
    }

    /// The object, to call on this thread, in the apartment.
    pub fn get(&self, _: &Mta) -> &T {
        &self.object
    }

    /// The object, to keep on this thread, in the apartment.
    pub fn into_inner(self, _: &Mta) -> T {
        let mut this = ManuallyDrop::new(self);
        // SAFETY: `this` is never dropped, so the object is taken once.
        unsafe { ManuallyDrop::take(&mut this.object) }
    }
}

impl<T: Apartment> Drop for InMta<T> {
    fn drop(&mut self) {
        #[cfg(debug_assertions)]
        if T::CALLS_OUT && verbatim_win32::calls::com_forbidden() {
            released_on_a_responsive_thread();
        }
        // SAFETY: the object is dropped once, here; `into_inner` takes it
        // without running this drop.
        unsafe { ManuallyDrop::drop(&mut self.object) };
    }
}

/// Ends the process, in debug builds, for a release on a thread that must
/// stay responsive, written to standard error and the log first: a test or
/// a run sees the process's end whatever catches a panic.
#[cfg(debug_assertions)]
fn released_on_a_responsive_thread() -> ! {
    let thread = std::thread::current();
    let name = thread.name().unwrap_or("");
    eprintln!("a COM object was released on the thread {name:?}, which must stay responsive");
    tracing::error!(target: verbatim_model::DEFECT_TARGET, thread = name,
        "a COM object was released on a thread that must stay responsive");
    std::process::abort();
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::Accessibility::IUIAutomationElement;

    use super::{InMta, Mta};

    /// An element made on one thread of the apartment is read on another,
    /// as a worker reads an element a callback thread heard.
    #[test]
    fn an_element_crosses_to_another_thread_of_the_apartment() {
        let made = std::thread::spawn(|| {
            let mta = Mta::join().expect("the apartment");
            let uia = crate::Uia::new().expect("a client");
            let root = uia.root_element().expect("the desktop's root");
            let read = crate::runtime_id(&root).expect("its runtime id");
            let sent = InMta::new(&mta, root);
            drop(uia);
            mta.leave();
            (sent, read)
        })
        .join()
        .expect("the making thread");
        let (made, read) = made;
        let runtime = std::thread::spawn(move || {
            let mta = Mta::join().expect("the apartment");
            let element: IUIAutomationElement = made.into_inner(&mta);
            let runtime = crate::runtime_id(&element).expect("its runtime id");
            drop(element);
            mta.leave();
            runtime
        })
        .join()
        .expect("the reading thread");
        assert_eq!(runtime, read);
    }
}
