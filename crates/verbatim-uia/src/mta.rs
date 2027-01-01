//! A COM object carried between the threads of the multithreaded apartment
//! ([`InMta`]), made and opened with the proof that a thread is in it
//! (`verbatim_win32::threads::Mta`), or, for UI Automation's elements alone,
//! in a single-threaded apartment of its own (`verbatim_win32::threads::Sta`),
//! as a reader's worker is.
//!
//! A proxy made in the multithreaded apartment may be called from any
//! thread in that apartment, with no marshalling: that is what the
//! apartment is. An `IUIAutomationElement` is besides agile, called as it is
//! from any apartment, so a worker reads one a callback thread heard and
//! gives it back, where an agile reference would cost a call into
//! the global interface table to make and another to resolve. Another object
//! is called only from the apartment it was made in, and an `Sta` opens none.
//!
//! One kind of element answers its maker alone: one that UI Automation's MSAA
//! proxy serves in this process, such as a title bar's button, made on a
//! single-threaded apartment's thread. UI Automation itself carries each call
//! on it to that thread, so a call from another waits until the maker looks
//! at its messages, and fails once the maker has ended. That is sound, yet no
//! answer to wait for: nothing registers for events on an element a worker
//! made (`verbatim_reader_process::registration`).
//!
//! What this rests on: the apartment lives while any thread is in it, and
//! UI Automation's first-time setup holds it for the process
//! (`CoIncrementMTAUsage`, the client's `Setup::Done`), so an object made in
//! it stays callable from every thread that holds an `Mta`: every UI
//! Automation object comes from a client, and making one does the setup
//! first. The hold is never given back, so the apartment lasts as long as
//! the process.

use std::mem::ManuallyDrop;

#[cfg(debug_assertions)]
use verbatim_log::{self as log, Category};

/// A COM object of the multithreaded apartment, which may cross to another
/// thread in it. It is made and opened only with the proof of an apartment
/// that may call it ([`Opens`]). A clone is an `AddRef`, which COM's
/// proxy answers in this process, and a drop a `Release`, made on whichever
/// thread drops it.
///
/// A drop of an application's object on a thread that must stay responsive
/// (`verbatim_win32::calls::forbid_com`), a reader's main or hook thread,
/// ends the process in debug builds, after writing why to standard error
/// and the log: a final release can call into a hung application and wait
/// for it.
///
/// Only a COM interface, or a wrapper of this crate's that holds nothing
/// else that a thread could race on, is held ([`Apartment`]).
#[derive(Clone, Debug)]
pub struct InMta<T: Apartment> {
    /// Dropped only by [`InMta`]'s drop, after its check, or taken out by
    /// [`InMta::into_inner`].
    object: ManuallyDrop<T>,
}

/// What [`InMta`] may hold: a COM interface, whose `AddRef` and `Release`
/// are thread-safe, or one of this crate's wrappers of one with values
/// that are themselves thread-safe ([`crate::ById`]).
pub trait Apartment: sealed::Sealed {}

impl<T: sealed::Sealed> Apartment for T {}

/// A thread's proof of its apartment by which it makes and opens an
/// [`InMta`] of `T`: an `Mta` any, an `Sta` only UI Automation's
/// elements, which alone are called from both kinds of apartment (the
/// module comment):
///
/// ```
/// use verbatim_uia::InMta;
/// use verbatim_win32::threads::Sta;
///
/// fn on_a_worker(sta: &Sta, heard: &InMta<verbatim_uia::ById>) {
///     let _ = heard.get(sta);
/// }
/// ```
///
/// Another object is not a worker's to open:
///
/// ```compile_fail,E0277
/// use verbatim_uia::InMta;
/// use verbatim_win32::threads::Sta;
///
/// fn on_a_worker(sta: &Sta, heard: &InMta<windows::core::IUnknown>) {
///     let _ = heard.get(sta);
/// }
/// ```
pub trait Opens<T: Apartment>: sealed::Opens<T> {}

impl<T: Apartment, By: sealed::Opens<T>> Opens<T> for By {}

mod sealed {
    use verbatim_recording::recorder::Recorder;
    use verbatim_win32::threads::{Mta, Sta};

    pub trait Opens<T> {
        /// What records the thread's COM set-up.
        fn recorder(&self) -> &'static Recorder;
    }

    impl<T: super::Apartment> Opens<T> for Mta {
        fn recorder(&self) -> &'static Recorder {
            self.recorder()
        }
    }
    impl Opens<crate::ById> for Sta {
        fn recorder(&self) -> &'static Recorder {
            self.recorder()
        }
    }

    pub trait Sealed {}

    // Any interface, an application's proxy among them.
    impl<T: windows::core::Interface> Sealed for T {}
    // An element and the `Arc` of the ids its cache holds.
    impl Sealed for crate::ById {}
}

// SAFETY: an object made in the multithreaded apartment may be called from
// any thread in it (the module comment), and a COM interface's reference
// count is thread-safe: `InMta` holds only such an object or a wrapper of
// one with thread-safe values (`Apartment`), is made and opened only on a
// thread in the apartment (`Opens` for `Mta`), and the apartment outlives
// every value by the setup's hold. The exception is UI Automation's element,
// which a thread of a single-threaded apartment may make and open too
// (`Opens` for `Sta`): it is agile, so any apartment may call it, and one
// bound to its maker's thread is carried there by UI Automation or fails.
unsafe impl<T: Apartment> Send for InMta<T> {}

impl<T: Apartment> InMta<T> {
    /// `object`, made on this thread.
    pub fn new(_: &impl Opens<T>, object: T) -> Self {
        Self {
            object: ManuallyDrop::new(object),
        }
    }

    /// The object, to call on this thread.
    pub fn get(&self, _: &impl Opens<T>) -> &T {
        &self.object
    }

    /// The object, to keep on this thread.
    pub fn into_inner(self, _: &impl Opens<T>) -> T {
        let mut this = ManuallyDrop::new(self);
        // SAFETY: `this` is never dropped, so the object is taken once.
        unsafe { ManuallyDrop::take(&mut this.object) }
    }
}

impl<T: Apartment> Drop for InMta<T> {
    fn drop(&mut self) {
        #[cfg(debug_assertions)]
        if verbatim_win32::calls::com_forbidden() {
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
    log::defect!(
        Category::Uia,
        thread = name,
        "a COM object was released on a thread that must stay responsive"
    );
    std::process::abort();
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::Accessibility::IUIAutomationElement;

    use super::InMta;
    use verbatim_win32::threads::Mta;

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
