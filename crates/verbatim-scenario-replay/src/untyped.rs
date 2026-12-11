//! The answers to the calls still recorded as untyped `call` lines, with a
//! kind and raw arguments: Core's shell's reads of windows, a reader's hook
//! filter, and the shells' own reads (`docs/design/recording.md`, section
//! 5.1). Each is parsed here as the live raw half writes it.
// TODO(replay): this goes as Core's windows, the hook's filter and the
// shells' starts move behind the API traits (the amendment's "Core's
// windows follow the same pattern", "Callbacks" and "The shells' neutral
// halves"), whose calls `World::typed` answers.

use std::cell::RefCell;
use std::rc::Rc;

use verbatim_model::{Pid, WindowHandle};
use verbatim_raw::api::Missed;
use verbatim_raw::raw::Raw;
use verbatim_raw::utf16::Utf16;
use verbatim_reader_rules_rewrite::answers::windows::{ProcessRaw, RawWindows};
use verbatim_reader_rules_rewrite::platform::Ancestor;
use verbatim_reader_rules_rewrite::win_event::FilterReads;

use crate::world::World;

/// Windows' raw reads answered from the recording's untyped lines, as the
/// live raw half records them: Core's shell's and a reader's filter's.
///
/// A miss, which the world lists and which fails the scenario, is passed
/// up as [`Missed`], and the composing layer answers it, as `Platform`
/// answers a typed miss (`docs/design/recording.md`, "The replay build's
/// amendment").
#[derive(Clone, Debug)]
pub struct ReplayRaw {
    world: Rc<RefCell<World>>,
}

impl ReplayRaw {
    /// The raw reads over `world`.
    #[must_use]
    pub const fn new(world: Rc<RefCell<World>>) -> Self {
        Self { world }
    }

    /// Whether the hook numbered `hook` is the install's hook scoped to
    /// csrss's process, as the hook's callback read it.
    ///
    /// # Errors
    ///
    /// [`Missed`], listed.
    pub fn desktop_name_hook(&self, hook: i64) -> Result<bool, Missed> {
        self.read("is desktop name hook", &[Raw::Int(hook)], bool_of)
    }

    /// The answer to `kind` with `args`, parsed by `parse`.
    ///
    /// # Errors
    ///
    /// [`Missed`] for a miss or an answer of another shape, which is
    /// listed.
    fn read<T>(
        &self,
        kind: &str,
        args: &[Raw],
        parse: impl FnOnce(&Raw) -> Option<T>,
    ) -> Result<T, Missed> {
        let raw = self.world.borrow_mut().answer(kind, args).ok_or(Missed)?;
        parse(&raw).ok_or_else(|| {
            self.world.borrow_mut().unparsed(kind, &raw);
            Missed
        })
    }
}

/// A window handle, raw, as the live raw half writes it.
fn window_raw(window: WindowHandle) -> Raw {
    Raw::handle(isize::from(window))
}

/// A recorded answer that may be null for none: `Some(None)` for null,
/// else what `parse` reads of it.
#[expect(
    clippy::option_option,
    reason = "the outer `None` is an answer of another shape, a miss; the inner a null answer"
)]
fn nullable<T>(raw: &Raw, parse: impl FnOnce(&Raw) -> Option<T>) -> Option<Option<T>> {
    if let Raw::Null = raw {
        return Some(None);
    }
    parse(raw).map(Some)
}

/// A recorded answer that may be a failure's code: `Err` with the code,
/// else what `parse` reads of it.
fn failable<T>(raw: &Raw, parse: impl FnOnce(&Raw) -> Option<T>) -> Option<Result<T, i32>> {
    if let Raw::Hresult(code) = raw {
        return Some(Err(*code));
    }
    parse(raw).map(Ok)
}
/// A recorded integer that fits `T`.
fn int_of<T: TryFrom<i64>>(raw: &Raw) -> Option<T> {
    match raw {
        Raw::Int(value) => T::try_from(*value).ok(),
        Raw::Uint(_)
        | Raw::Float(_)
        | Raw::Bool(_)
        | Raw::Str(_)
        | Raw::Bytes(_)
        | Raw::Object(_)
        | Raw::Hresult(_)
        | Raw::Variant(_)
        | Raw::Operand(_)
        | Raw::Null
        | Raw::NotSupported
        | Raw::Mixed
        | Raw::Unrecognized
        | Raw::List(_) => None,
    }
}

/// A recorded unsigned integer that fits `T`.
fn uint_of<T: TryFrom<u64>>(raw: &Raw) -> Option<T> {
    match raw {
        Raw::Uint(value) => T::try_from(*value).ok(),
        Raw::Int(_)
        | Raw::Float(_)
        | Raw::Bool(_)
        | Raw::Str(_)
        | Raw::Bytes(_)
        | Raw::Object(_)
        | Raw::Hresult(_)
        | Raw::Variant(_)
        | Raw::Operand(_)
        | Raw::Null
        | Raw::NotSupported
        | Raw::Mixed
        | Raw::Unrecognized
        | Raw::List(_) => None,
    }
}

/// A recorded boolean.
const fn bool_of(raw: &Raw) -> Option<bool> {
    match raw {
        Raw::Bool(value) => Some(*value),
        Raw::Int(_)
        | Raw::Uint(_)
        | Raw::Float(_)
        | Raw::Str(_)
        | Raw::Bytes(_)
        | Raw::Object(_)
        | Raw::Hresult(_)
        | Raw::Variant(_)
        | Raw::Operand(_)
        | Raw::Null
        | Raw::NotSupported
        | Raw::Mixed
        | Raw::Unrecognized
        | Raw::List(_) => None,
    }
}

/// A recorded string, lossily, as the live platform's string is Rust's.
fn text_of(raw: &Raw) -> Option<String> {
    match raw {
        Raw::Str(text) => Some(text.lossy()),
        Raw::Int(_)
        | Raw::Uint(_)
        | Raw::Float(_)
        | Raw::Bool(_)
        | Raw::Bytes(_)
        | Raw::Object(_)
        | Raw::Hresult(_)
        | Raw::Variant(_)
        | Raw::Operand(_)
        | Raw::Null
        | Raw::NotSupported
        | Raw::Mixed
        | Raw::Unrecognized
        | Raw::List(_) => None,
    }
}

/// A recorded list.
fn list_of(raw: &Raw) -> Option<&[Raw]> {
    match raw {
        Raw::List(items) => Some(items),
        Raw::Int(_)
        | Raw::Uint(_)
        | Raw::Float(_)
        | Raw::Bool(_)
        | Raw::Str(_)
        | Raw::Bytes(_)
        | Raw::Object(_)
        | Raw::Hresult(_)
        | Raw::Variant(_)
        | Raw::Operand(_)
        | Raw::Null
        | Raw::NotSupported
        | Raw::Mixed
        | Raw::Unrecognized => None,
    }
}

impl RawWindows for ReplayRaw {
    type Miss = Missed;

    fn exists(&mut self, handle: WindowHandle) -> Result<bool, Missed> {
        self.read("is window", &[window_raw(handle)], bool_of)
    }

    fn class_name(&mut self, handle: WindowHandle) -> Result<String, Missed> {
        self.read("window class", &[window_raw(handle)], text_of)
    }

    fn owner(&mut self, handle: WindowHandle) -> Result<(u32, u32), Missed> {
        let parse = |raw: &Raw| match list_of(raw)? {
            [thread, process] => Some((uint_of(thread)?, uint_of(process)?)),
            _ => None,
        };
        self.read("window owner", &[window_raw(handle)], parse)
    }

    fn console_host(&mut self, client: u32) -> Result<Option<u32>, Missed> {
        let parse = |raw: &Raw| nullable(raw, uint_of);
        self.read("console host", &[Raw::Uint(u64::from(client))], parse)
    }

    fn visible(&mut self, handle: WindowHandle) -> Result<bool, Missed> {
        self.read("is window visible", &[window_raw(handle)], bool_of)
    }

    fn ex_style(&mut self, handle: WindowHandle) -> Result<u32, Missed> {
        self.read("window ex style", &[window_raw(handle)], uint_of)
    }

    fn style(&mut self, handle: WindowHandle) -> Result<isize, Missed> {
        self.read("window style", &[window_raw(handle)], int_of)
    }

    fn text(&mut self, handle: WindowHandle) -> Result<String, Missed> {
        self.read("window text", &[window_raw(handle)], text_of)
    }

    fn ancestor(&mut self, handle: WindowHandle, which: Ancestor) -> Result<isize, Missed> {
        let args = [
            window_raw(handle),
            Raw::Str(Utf16::from(format!("{which:?}").as_str())),
        ];
        self.read("window ancestor", &args, int_of)
    }

    fn desktop(&mut self) -> Result<isize, Missed> {
        self.read("desktop window", &[], int_of)
    }

    fn foreground(&mut self) -> Result<isize, Missed> {
        self.read("foreground window", &[], int_of)
    }

    fn gui_thread(&mut self, thread: u32) -> Result<Option<(isize, isize)>, Missed> {
        let parse = |raw: &Raw| {
            nullable(raw, |read| match list_of(read)? {
                [active, focus] => Some((int_of(active)?, int_of(focus)?)),
                _ => None,
            })
        };
        self.read("gui thread info", &[Raw::Uint(u64::from(thread))], parse)
    }

    fn ghost_of(&mut self, handle: WindowHandle) -> Result<isize, Missed> {
        self.read("ghost of hung window", &[window_raw(handle)], int_of)
    }

    fn hung_of_ghost(&mut self, handle: WindowHandle) -> Result<isize, Missed> {
        self.read("hung window of ghost", &[window_raw(handle)], int_of)
    }

    fn hung_app(&mut self, handle: WindowHandle) -> Result<bool, Missed> {
        self.read("is hung app window", &[window_raw(handle)], bool_of)
    }

    fn process(&mut self, pid: Pid) -> Result<ProcessRaw, Missed> {
        let parse = |raw: &Raw| match failable(raw, |opened| list_of(opened).map(<[Raw]>::to_vec))?
        {
            Err(code) => Some(ProcessRaw::Unopened(code)),
            Ok(opened) => match opened.as_slice() {
                [exit, created, image] => Some(ProcessRaw::Opened {
                    exit: failable(exit, uint_of)?,
                    created: failable(created, uint_of)?,
                    image: failable(image, text_of)?,
                }),
                _ => None,
            },
        };
        self.read("open process", &[Raw::Uint(u64::from(pid.0))], parse)
    }
}

/// The hook's filter's reads over the replay's untyped lines, keeping the
/// first miss. The filter takes no miss of its own, so a read after a miss
/// answers nothing found, and [`FilterLines::kept`] drops the filter's
/// answer: an event filtered over a miss is never delivered.
#[derive(Debug)]
pub struct FilterLines {
    raw: ReplayRaw,
    missed: Result<(), Missed>,
}

impl FilterLines {
    /// The filter's reads over `raw`.
    #[must_use]
    pub const fn new(raw: ReplayRaw) -> Self {
        Self {
            raw,
            missed: Ok(()),
        }
    }

    /// The filter's answer, `kept`, made over these reads.
    ///
    /// # Errors
    ///
    /// [`Missed`] when a read missed, which the world listed.
    pub fn kept<T>(self, kept: T) -> Result<T, Missed> {
        self.missed.map(|()| kept)
    }

    /// What `read` found, or `nothing` after keeping its miss.
    fn or_nothing<T>(&mut self, read: Result<T, Missed>, nothing: T) -> T {
        read.unwrap_or_else(|miss| {
            self.missed = Err(miss);
            nothing
        })
    }
}

impl FilterReads for FilterLines {
    fn desktop(&mut self) -> isize {
        let read = self.raw.read("desktop window", &[], int_of);
        self.or_nothing(read, 0)
    }

    fn foreground(&mut self) -> isize {
        let read = self.raw.read("foreground window", &[], int_of);
        self.or_nothing(read, 0)
    }

    fn class(&mut self, window: isize) -> String {
        let read = self
            .raw
            .read("window class", &[Raw::handle(window)], text_of);
        self.or_nothing(read, String::new())
    }
}
