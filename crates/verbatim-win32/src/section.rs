//! A section shared by a parent and its child: unnamed, backed by the
//! paging file, so that only a process handed its handle reaches it; the
//! parent creates it and the child inherits its handle. Its memory starts
//! zeroed. Two layouts lie in one: the Core page, a `#[repr(C)]` record of
//! atomics read through [`Typed`], and a process's ring, a slice of
//! `AtomicU64` read through [`View`].
//!
//! A section's size has one owner, the section: each side reads it from
//! its own view (`VirtualQuery`), so it is a whole number of pages however
//! many bytes its creator asked for.

use std::io;
use std::marker::PhantomData;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::NonNull;
use std::sync::atomic::AtomicU64;

use windows::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_ALL_ACCESS, MEMORY_BASIC_INFORMATION, MEMORY_MAPPED_VIEW_ADDRESS,
    MapViewOfFile, PAGE_READWRITE, UnmapViewOfFile, VirtualQuery,
};

/// A section's handle.
#[derive(Debug)]
pub struct Section(OwnedHandle);

impl Section {
    /// A new section of at least `bytes`, unnamed, backed by the paging
    /// file, its memory zeroed, its handle not inheritable.
    ///
    /// # Errors
    ///
    /// No bytes asked for, or the error of a section Windows does not make.
    pub fn new(bytes: usize) -> io::Result<Self> {
        if bytes == 0 {
            return Err(io::Error::other("a section of no bytes"));
        }
        let bytes = u64::try_from(bytes).map_err(io::Error::other)?;
        let high = u32::try_from(bytes >> 32).map_err(io::Error::other)?;
        let low = u32::try_from(bytes & u64::from(u32::MAX)).map_err(io::Error::other)?;
        // SAFETY: a section backed by the paging file, unnamed, with default
        // security; owned below.
        let section = unsafe {
            CreateFileMappingW(INVALID_HANDLE_VALUE, None, PAGE_READWRITE, high, low, None)
        }
        .map_err(io::Error::from)?;
        // SAFETY: a valid handle just made, owned by nothing else.
        Ok(Self(unsafe { OwnedHandle::from_raw_handle(section.0) }))
    }

    /// The section `handle` names, a handle this process inherited; a
    /// handle to anything else fails at its map.
    #[must_use]
    pub const fn of(handle: OwnedHandle) -> Self {
        Self(handle)
    }

    /// Its handle, for a child to inherit.
    #[must_use]
    pub const fn handle(&self) -> &OwnedHandle {
        &self.0
    }

    /// Maps it whole, for reading and writing.
    ///
    /// # Errors
    ///
    /// The error of a view Windows does not map, or of its size's read.
    pub fn map(&self) -> io::Result<View> {
        // SAFETY: a handle this value owns, mapped whole (a size of 0) for
        // reading and writing; the address is checked below.
        let address =
            unsafe { MapViewOfFile(HANDLE(self.0.as_raw_handle()), FILE_MAP_ALL_ACCESS, 0, 0, 0) };
        let Some(start) = NonNull::new(address.Value) else {
            return Err(io::Error::last_os_error());
        };
        // Owned from here, so that a failed size read unmaps it.
        let mut view = View { start, bytes: 0 };
        let mut info = MEMORY_BASIC_INFORMATION::default();
        // SAFETY: reads the region the view starts, into `info`, of its
        // size.
        let read = unsafe {
            VirtualQuery(
                Some(start.as_ptr().cast_const()),
                &raw mut info,
                size_of::<MEMORY_BASIC_INFORMATION>(),
            )
        };
        if read == 0 {
            return Err(io::Error::last_os_error());
        }
        view.bytes = info.RegionSize;
        Ok(view)
    }
}

/// A section's whole view, unmapped at its drop.
#[derive(Debug)]
pub struct View {
    /// Where it starts, page-aligned.
    start: NonNull<std::ffi::c_void>,
    /// Its size, as `VirtualQuery` gave it: a whole number of pages.
    bytes: usize,
}

// SAFETY: the view is memory every thread may reach, read and written only
// as atomics ([`View::words`], [`Typed`]); its address is no thread's own.
unsafe impl Send for View {}
// SAFETY: as for `Send`: shared access is through atomics only.
unsafe impl Sync for View {}

impl View {
    /// Its size in bytes.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.bytes
    }

    /// Whether it holds no bytes, which no mapped view does.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.bytes == 0
    }

    /// Its words.
    #[must_use]
    pub const fn words(&self) -> &[AtomicU64] {
        // SAFETY: the view is mapped while `self` lives, page-aligned, over
        // `bytes`, a whole number of pages and so of words; a section's
        // memory is zeroed, a valid `AtomicU64` each, and atomics may be
        // shared between processes.
        unsafe {
            std::slice::from_raw_parts(
                self.start.as_ptr().cast::<AtomicU64>().cast_const(),
                self.bytes.div_euclid(size_of::<AtomicU64>()),
            )
        }
    }
}

impl std::ops::Deref for View {
    type Target = [AtomicU64];

    fn deref(&self) -> &[AtomicU64] {
        self.words()
    }
}

impl AsRef<[AtomicU64]> for View {
    fn as_ref(&self) -> &[AtomicU64] {
        self.words()
    }
}

impl Drop for View {
    fn drop(&mut self) {
        // SAFETY: the view this value mapped, unmapped once, here; no
        // borrow of its memory outlives `self`.
        let _ = unsafe {
            UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
                Value: self.start.as_ptr(),
            })
        };
    }
}

/// A record two processes share through a section.
///
/// # Safety
///
/// Every field is an atomic, or a `#[repr(C)]` record of them, so that
/// shared access from two processes is sound; zeroed memory is a valid
/// value; its alignment is at most a page's.
pub unsafe trait Shared: Sync + Sized {}

/// A view whose start holds a `T`.
pub struct Typed<T: Shared> {
    view: View,
    record: PhantomData<T>,
}

impl<T: Shared> Typed<T> {
    /// Maps `section`, whose view must hold a `T`.
    ///
    /// # Errors
    ///
    /// The view's error, or a view smaller than a `T`.
    pub fn map(section: &Section) -> io::Result<Self> {
        let view = section.map()?;
        if view.len() < size_of::<T>() {
            return Err(io::Error::other(format!(
                "a view of {} bytes holds no record of {}",
                view.len(),
                size_of::<T>()
            )));
        }
        Ok(Self {
            view,
            record: PhantomData,
        })
    }
}

impl<T: Shared> std::fmt::Debug for Typed<T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Typed")
            .field("view", &self.view)
            .finish()
    }
}

impl<T: Shared> std::ops::Deref for Typed<T> {
    type Target = T;

    fn deref(&self) -> &T {
        // SAFETY: the view is mapped while `self` lives, at a page-aligned
        // address, which `Shared` promises is aligned for `T`, over at
        // least a `T` (checked at the map); zeroed memory is a valid `T`
        // and its fields are atomics, which `Shared` promises.
        unsafe { &*self.view.start.as_ptr().cast::<T>() }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;

    use super::*;

    /// A record of two words.
    #[repr(C)]
    struct Pair {
        first: AtomicU64,
        second: AtomicU64,
    }

    // SAFETY: two atomics, valid zeroed, aligned to 8.
    unsafe impl Shared for Pair {}

    /// A record larger than a page.
    #[repr(C)]
    struct Big([AtomicU64; 1024]);

    // SAFETY: atomics, valid zeroed, aligned to 8.
    unsafe impl Shared for Big {}

    /// A section's size is its view's, a whole number of pages, read on
    /// each side; two views of one section see each other's stores; it
    /// starts zeroed.
    #[test]
    fn two_views_share_a_section_of_whole_pages() {
        let section = Section::new(5000).unwrap();
        let (one, two) = (section.map().unwrap(), section.map().unwrap());
        assert_eq!(one.len(), 8192);
        assert_eq!(two.words().len(), 1024);
        assert!(
            two.words()
                .iter()
                .all(|word| word.load(Ordering::Relaxed) == 0)
        );
        one.words()[1023].store(7, Ordering::Relaxed);
        assert_eq!(two.words()[1023].load(Ordering::Relaxed), 7);
        let pair = Typed::<Pair>::map(&section).unwrap();
        assert_eq!(pair.first.load(Ordering::Relaxed), 0);
        pair.second.store(9, Ordering::Relaxed);
        assert_eq!(one.words()[1].load(Ordering::Relaxed), 9);
    }

    /// A view smaller than its record, a section of no bytes and a handle
    /// that is no section are refused.
    #[test]
    fn a_view_too_small_or_no_section_is_refused() {
        let page = Section::new(4096).unwrap();
        let error = Typed::<Big>::map(&page).unwrap_err();
        assert!(error.to_string().contains("holds no record"), "{error}");
        assert!(Section::new(0).is_err());
        let file = std::fs::File::open(std::env::current_exe().unwrap()).unwrap();
        assert!(Section::of(OwnedHandle::from(file)).map().is_err());
    }
}
