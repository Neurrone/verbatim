//! Proofs of what a thread is, each a value that only the thread it
//! describes can hold: [`MayBlock`], that work that may block is allowed
//! on it, [`Mta`], that the thread is in COM's multithreaded apartment, and
//! [`Sta`], that it is in a single-threaded one of its own.
//!
//! Each is not `Send`, since it proves something of the thread that made
//! it, and has no public constructor but the one that makes the thread
//! what it proves.

use std::marker::PhantomData;
use std::thread::JoinHandle;

use verbatim_recording::recorder::Recorder;
use verbatim_windows_calls::api::passed::ApartmentApi;
use verbatim_windows_calls::api::{Live, Misses, Recorded};

use windows::Win32::System::Com::{
    APTTYPE, APTTYPE_MAINSTA, APTTYPE_MTA, APTTYPE_NA, APTTYPE_STA, APTTYPEQUALIFIER,
    APTTYPEQUALIFIER_NA_ON_MAINSTA, APTTYPEQUALIFIER_NA_ON_STA, COINIT_APARTMENTTHREADED,
    COINIT_MULTITHREADED, CoGetApartmentType, CoInitializeEx, CoUninitialize,
};

/// A kind of COM apartment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Apartment {
    /// A single-threaded one.
    Single,
    /// The multithreaded one.
    Multi,
}

/// The apartment this thread is in, which it need not have joined itself: a
/// thread of a process with a multithreaded apartment is in that one until it
/// joins another. None when it is in none. A thread that a neutral object's
/// call runs on is in the one it came from.
#[must_use]
pub fn apartment() -> Option<Apartment> {
    let mut kind = APTTYPE::default();
    let mut qualifier = APTTYPEQUALIFIER::default();
    // SAFETY: both outlive the call, which writes them. Its failure is a
    // thread's in no apartment.
    unsafe { CoGetApartmentType(&raw mut kind, &raw mut qualifier) }.ok()?;
    match kind {
        APTTYPE_STA | APTTYPE_MAINSTA => Some(Apartment::Single),
        APTTYPE_MTA => Some(Apartment::Multi),
        APTTYPE_NA => Some(
            if matches!(
                qualifier,
                APTTYPEQUALIFIER_NA_ON_STA | APTTYPEQUALIFIER_NA_ON_MAINSTA
            ) {
                Apartment::Single
            } else {
                Apartment::Multi
            },
        ),
        _ => None,
    }
}

/// Proof that work that may block is allowed on this thread: a thread
/// [`MayBlock::spawn`] started, which no one waits on to stay responsive.
///
/// A thread that must stay responsive, such as a reader's main or hook
/// thread, or a callback thread of UI Automation's, is never given one.
/// Three kinds of work that may block ask for one, so they do not compile
/// there: opening a reader's element on its way to a worker
/// (`verbatim_reader_rules::platform::UnopenedElement::open`),
/// whose last release can call into its application,
/// `verbatim_process::Contained::kill`, which waits for a process to end,
/// and the waiting close of a UI Automation registration
/// (`verbatim_uia::Registration::close`),
/// which waits for its calls into applications; a registration's drop closes it without
/// waiting. One does not ask for one: the drop of an application's COM
/// object held some other way, which only a debug build catches, by ending
/// the process on a thread marked as one that must stay responsive
/// (`crate::calls::forbid_com`).
///
/// Not `Send`, and made only inside the thread `spawn` starts, so no other
/// thread can hold one. Nor is it `Sync`, so no other thread borrows one.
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

/// The calls that join a thread to an apartment and have it leave, each written by
/// `recorder`.
fn calls(recorder: &'static Recorder) -> impl ApartmentApi {
    Recorded::new(Raw, recorder)
}

/// The live calls.
struct Raw;

impl Misses for Raw {
    type Miss = std::convert::Infallible;
}

impl Live for Raw {}

impl ApartmentApi for Raw {
    fn join_sta(&mut self) -> std::io::Result<()> {
        // SAFETY: CoInitializeEx with no reserved pointer is always sound;
        // the returned HRESULT is inspected rather than assumed successful.
        Ok(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok()?)
    }

    fn join_mta(&mut self) -> std::io::Result<()> {
        // SAFETY: as in `join_sta`.
        Ok(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok()?)
    }

    fn leave(&mut self) {
        // SAFETY: balances the successful CoInitializeEx of this thread, which the
        // proof that asks, made there and not `Send`, holds.
        unsafe { CoUninitialize() };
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
    /// Whose the thread is.
    joined: Joined,
    /// What records what else it does.
    recorder: &'static Recorder,
    /// The thread's own.
    _thread: PhantomData<*const ()>,
}

/// Whose thread joined the multithreaded apartment, which says what writes its COM set-up.
#[derive(Debug)]
enum Joined {
    /// A thread of ours, by its recorder.
    Ours,
    /// UI Automation's, for a callback: no line.
    Callback,
}

impl Mta {
    /// Joins a test's or a tool's thread to the multithreaded apartment, with no line
    /// written of it.
    ///
    /// # Errors
    ///
    /// As [`Mta::joined`].
    #[cfg(any(test, feature = "test-support"))]
    pub fn join() -> std::io::Result<Self> {
        Self::joined(verbatim_recording::recorder::unrecorded())
    }

    /// Joins the thread that UI Automation runs a callback on to the multithreaded
    /// apartment, with no line written of it or of its leaving, since it joins for each
    /// event, inside its `callback` line. What else its proof is used for is `recorder`'s.
    ///
    /// # Errors
    ///
    /// The COM error when the joining fails, as on a thread already in a
    /// single-threaded apartment.
    pub fn join_in_callback(recorder: &'static Recorder) -> std::io::Result<Self> {
        Raw.join_mta()?;
        Ok(Self {
            joined: Joined::Callback,
            recorder,
            _thread: PhantomData,
        })
    }

    /// Joins this thread to the multithreaded apartment, each call of its COM set-up
    /// written by `recorder`.
    ///
    /// # Errors
    ///
    /// As [`Mta::join_in_callback`].
    pub fn joined(recorder: &'static Recorder) -> std::io::Result<Self> {
        calls(recorder).join_mta()?;
        Ok(Self {
            joined: Joined::Ours,
            recorder,
            _thread: PhantomData,
        })
    }

    /// What records the thread's other COM set-up, such as its client's making.
    #[must_use]
    pub const fn recorder(&self) -> &'static Recorder {
        self.recorder
    }

    /// Leaves the apartment, balancing the join, once the thread holds
    /// no COM object, so that its releases are not left to the thread's
    /// thread-local destructors.
    pub fn leave(self) {
        match self.joined {
            Joined::Ours => calls(self.recorder).leave(),
            Joined::Callback => Raw.leave(),
        }
    }
}

/// Proof that this thread is in a single-threaded apartment of its own,
/// which lives until the thread leaves it ([`Sta::leave`]). Not `Send`, as
/// [`Mta`] is not.
///
/// COM makes the thread one hidden window, message-only, for as long. A
/// thread that joins looks at its messages while it is idle, as
/// [Microsoft requires](https://learn.microsoft.com/en-us/windows/win32/com/single-threaded-apartments).
#[derive(Debug)]
pub struct Sta {
    /// What records the thread's COM set-up.
    recorder: &'static Recorder,
    /// The thread's own.
    _thread: PhantomData<*const ()>,
}

impl Sta {
    /// Joins a test's thread to a single-threaded apartment of its own, with no line
    /// written of it.
    ///
    /// # Errors
    ///
    /// As [`Sta::joined`].
    #[cfg(any(test, feature = "test-support"))]
    pub fn join() -> std::io::Result<Self> {
        Self::joined(verbatim_recording::recorder::unrecorded())
    }

    /// Joins this thread to a single-threaded apartment of its own, each call of its
    /// COM set-up written by `recorder`.
    ///
    /// # Errors
    ///
    /// The COM error when the joining fails, as on a thread already in the
    /// multithreaded apartment.
    pub fn joined(recorder: &'static Recorder) -> std::io::Result<Self> {
        calls(recorder).join_sta()?;
        Ok(Self {
            recorder,
            _thread: PhantomData,
        })
    }

    /// What records the thread's COM set-up.
    #[must_use]
    pub const fn recorder(&self) -> &'static Recorder {
        self.recorder
    }

    /// Leaves the apartment, balancing [`Sta::join`], once the thread holds
    /// no COM object, so that its releases are not left to the thread's
    /// thread-local destructors.
    pub fn leave(self) {
        calls(self.recorder).leave();
    }
}

#[cfg(test)]
mod tests {
    use super::{Apartment, MayBlock, Mta, Sta, apartment};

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

    /// A thread that joins nothing is in the multithreaded apartment while the
    /// process has one, as UI Automation's own threads may be.
    #[test]
    fn a_thread_is_in_the_apartment_it_joined_or_the_processs() {
        let mta = Mta::join().expect("the apartment");
        let here = apartment();
        let (joined_none, joined_own) = std::thread::spawn(|| {
            let before = apartment();
            let sta = Sta::join().expect("an apartment of its own");
            let after = apartment();
            sta.leave();
            (before, after)
        })
        .join()
        .expect("the thread");
        mta.leave();
        assert_eq!(here, Some(Apartment::Multi));
        assert_eq!(joined_none, Some(Apartment::Multi));
        assert_eq!(joined_own, Some(Apartment::Single));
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
