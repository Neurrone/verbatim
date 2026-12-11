//! The answers to the calls still recorded as untyped `call` lines, with a
//! kind and raw arguments: Core's shell's reads of windows, a reader's hook
//! filter, and the shells' own reads (`docs/design/recording.md`, section
//! 5.1). Each is parsed here as the live raw half writes it.
// TODO(replay): this goes as Core's windows, the hook's filter and the
// shells' starts move behind the API traits (the amendment's "Core's
// windows follow the same pattern", "Callbacks" and "The shells' neutral
// halves"), whose calls `World::typed` answers.

use std::cell::RefCell;
use std::convert::Infallible;
use std::rc::Rc;

use verbatim_model::{Pid, WindowHandle};
use verbatim_raw::raw::Raw;
use verbatim_raw::utf16::Utf16;
use verbatim_reader_rules_rewrite::answers::windows::{self as compose, ProcessRaw, RawWindows};
use verbatim_reader_rules_rewrite::platform::Ancestor;
use verbatim_reader_rules_rewrite::win_event::FilterReads;

use crate::world::World;

/// Windows' raw reads answered from the recording's untyped lines, as the
/// live raw half records them: Core's shell's and a reader's filter's.
///
/// A miss, which the world lists and which fails the scenario, answers as
/// the read's own "none" (no window, an empty text, a process that cannot
/// be opened), so that the replay runs on, as `Platform` answers a typed
/// miss; the composed reads it feeds take no miss of their own.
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

    /// The answer to `kind` with `args`, parsed by `parse`; `None` for a
    /// miss or an answer of another shape, which is listed.
    fn read<T>(
        &self,
        kind: &str,
        args: Vec<Raw>,
        parse: impl FnOnce(&Raw) -> Option<T>,
    ) -> Option<T> {
        let raw = self.world.borrow_mut().answer(kind, args)?;
        let parsed = parse(&raw);
        if parsed.is_none() {
            self.world.borrow_mut().unparsed(kind, &raw);
        }
        parsed
    }

    /// A window handle's read; a listed miss reads as no window.
    fn handle(&self, kind: &str, args: Vec<Raw>) -> isize {
        self.read(kind, args, int_of::<isize>).unwrap_or(0)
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
    type Miss = Infallible;

    fn exists(&mut self, handle: WindowHandle) -> Result<bool, Infallible> {
        Ok({
            self.read("is window", vec![window_raw(handle)], bool_of)
                .unwrap_or(false)
        })
    }

    fn class_name(&mut self, handle: WindowHandle) -> Result<String, Infallible> {
        Ok({
            self.read("window class", vec![window_raw(handle)], text_of)
                .unwrap_or_default()
        })
    }

    fn owner(&mut self, handle: WindowHandle) -> Result<(u32, u32), Infallible> {
        Ok({
            let parse = |raw: &Raw| match list_of(raw)? {
                [thread, process] => Some((uint_of(thread)?, uint_of(process)?)),
                _ => None,
            };
            self.read("window owner", vec![window_raw(handle)], parse)
                .unwrap_or((0, 0))
        })
    }

    fn console_host(&mut self, client: u32) -> Result<Option<u32>, Infallible> {
        Ok({
            let parse = |raw: &Raw| nullable(raw, uint_of);
            self.read("console host", vec![Raw::Uint(u64::from(client))], parse)
                .flatten()
        })
    }

    fn visible(&mut self, handle: WindowHandle) -> Result<bool, Infallible> {
        Ok({
            self.read("is window visible", vec![window_raw(handle)], bool_of)
                .unwrap_or(false)
        })
    }

    fn ex_style(&mut self, handle: WindowHandle) -> Result<u32, Infallible> {
        Ok({
            self.read("window ex style", vec![window_raw(handle)], uint_of)
                .unwrap_or(0)
        })
    }

    fn style(&mut self, handle: WindowHandle) -> Result<isize, Infallible> {
        Ok({ self.handle("window style", vec![window_raw(handle)]) })
    }

    fn text(&mut self, handle: WindowHandle) -> Result<String, Infallible> {
        Ok({
            self.read("window text", vec![window_raw(handle)], text_of)
                .unwrap_or_default()
        })
    }

    fn ancestor(&mut self, handle: WindowHandle, which: Ancestor) -> Result<isize, Infallible> {
        Ok({
            let args = vec![
                window_raw(handle),
                Raw::Str(Utf16::from(format!("{which:?}").as_str())),
            ];
            self.handle("window ancestor", args)
        })
    }

    fn desktop(&mut self) -> Result<isize, Infallible> {
        Ok({ self.handle("desktop window", Vec::new()) })
    }

    fn foreground(&mut self) -> Result<isize, Infallible> {
        Ok({ self.handle("foreground window", Vec::new()) })
    }

    fn gui_thread(&mut self, thread: u32) -> Result<Option<(isize, isize)>, Infallible> {
        Ok({
            let parse = |raw: &Raw| {
                nullable(raw, |read| match list_of(read)? {
                    [active, focus] => Some((int_of(active)?, int_of(focus)?)),
                    _ => None,
                })
            };
            self.read("gui thread info", vec![Raw::Uint(u64::from(thread))], parse)
                .flatten()
        })
    }

    fn ghost_of(&mut self, handle: WindowHandle) -> Result<isize, Infallible> {
        Ok({ self.handle("ghost of hung window", vec![window_raw(handle)]) })
    }

    fn hung_of_ghost(&mut self, handle: WindowHandle) -> Result<isize, Infallible> {
        Ok({ self.handle("hung window of ghost", vec![window_raw(handle)]) })
    }

    fn hung_app(&mut self, handle: WindowHandle) -> Result<bool, Infallible> {
        Ok({
            self.read("is hung app window", vec![window_raw(handle)], bool_of)
                .unwrap_or(false)
        })
    }

    fn process(&mut self, pid: Pid) -> Result<ProcessRaw, Infallible> {
        Ok({
            let parse =
                |raw: &Raw| match failable(raw, |opened| list_of(opened).map(<[Raw]>::to_vec))? {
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
            self.read("open process", vec![Raw::Uint(u64::from(pid.0))], parse)
                // A miss, listed, reads as a process that cannot be opened.
                .unwrap_or(ProcessRaw::Unopened(compose::E_ACCESSDENIED))
        })
    }
}

impl FilterReads for ReplayRaw {
    fn desktop(&mut self) -> isize {
        self.handle("desktop window", Vec::new())
    }

    fn foreground(&mut self) -> isize {
        self.handle("foreground window", Vec::new())
    }

    fn class(&mut self, window: isize) -> String {
        self.read("window class", vec![Raw::handle(window)], text_of)
            .unwrap_or_default()
    }
}
