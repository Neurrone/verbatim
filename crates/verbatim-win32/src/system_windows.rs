//! The reads of windows alone, for the rewrite's readers and for Core's
//! shell, which reads the facts acceptance judges a window by: calls to
//! Windows on window handles that send no application a message, so a
//! process that may not block on an application can make them
//! (`docs/design/live-focus.md`, section 6.1). This is their raw half
//! (`docs/design/recording.md`, section 3.1): each call is made and
//! recorded raw, and `verbatim_reader_rules_rewrite::answers::windows`
//! composes what they mean.

use std::convert::Infallible;

use verbatim_model::{Pid, WindowHandle};
use verbatim_reader_rules_rewrite::answers::windows::{Composed, ProcessRaw, RawWindows};
use verbatim_reader_rules_rewrite::platform::Ancestor;
use verbatim_recording::raw::Raw;
use verbatim_recording::utf16::Utf16;

/// Windows' raw reads, each recorded as a `call` line where it is made.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemRaw;

/// The reads of windows alone, made on any thread: Core's shell's and
/// every platform's.
pub type SystemWindows = Composed<SystemRaw>;

/// The composed reads over Windows' own.
#[must_use]
pub const fn system_windows() -> SystemWindows {
    Composed(SystemRaw)
}

/// Makes `make`, recorded as a `call` of `kind` with `args` and its answer
/// as `raw` writes it.
fn record<T>(
    kind: &str,
    args: impl FnOnce() -> Vec<Raw>,
    make: impl FnOnce() -> T,
    raw: impl FnOnce(&T) -> Raw,
) -> T {
    verbatim_recording::recorder::get().call(kind, args, make, raw)
}

/// A window handle, raw.
fn window(window: WindowHandle) -> Raw {
    Raw::handle(isize::from(window))
}

/// A string, raw.
fn text(text: &str) -> Raw {
    Raw::Str(Utf16::from(text))
}

/// A result's error code, raw, or what `ok` writes of its value.
fn result<T>(read: &Result<T, i32>, ok: impl FnOnce(&T) -> Raw) -> Raw {
    match read {
        Ok(value) => ok(value),
        Err(code) => Raw::Hresult(*code),
    }
}

impl RawWindows for SystemRaw {
    type Miss = Infallible;

    fn exists(&mut self, handle: WindowHandle) -> Result<bool, Infallible> {
        Ok(record(
            "is window",
            || vec![window(handle)],
            || crate::window::window_exists(isize::from(handle)),
            |found| Raw::Bool(*found),
        ))
    }

    fn class_name(&mut self, handle: WindowHandle) -> Result<String, Infallible> {
        Ok(record(
            "window class",
            || vec![window(handle)],
            || crate::window::class_name(isize::from(handle)).unwrap_or_default(),
            |class| text(class),
        ))
    }

    fn owner(&mut self, handle: WindowHandle) -> Result<(u32, u32), Infallible> {
        Ok(record(
            "window owner",
            || vec![window(handle)],
            || crate::window::owner_raw(isize::from(handle)),
            |(thread, process)| {
                Raw::List(vec![
                    Raw::Uint(u64::from(*thread)),
                    Raw::Uint(u64::from(*process)),
                ])
            },
        ))
    }

    fn console_host(&mut self, client: u32) -> Result<Option<u32>, Infallible> {
        Ok(record(
            "console host",
            || vec![Raw::Uint(u64::from(client))],
            || crate::provider::console_host_of(client),
            |host| host.map_or(Raw::Null, |host| Raw::Uint(u64::from(host))),
        ))
    }

    fn visible(&mut self, handle: WindowHandle) -> Result<bool, Infallible> {
        Ok(record(
            "is window visible",
            || vec![window(handle)],
            || crate::window::window_is_visible(isize::from(handle)),
            |visible| Raw::Bool(*visible),
        ))
    }

    fn ex_style(&mut self, handle: WindowHandle) -> Result<u32, Infallible> {
        Ok(record(
            "window ex style",
            || vec![window(handle)],
            || crate::window::ex_style(isize::from(handle)),
            |style| Raw::Uint(u64::from(*style)),
        ))
    }

    fn style(&mut self, handle: WindowHandle) -> Result<isize, Infallible> {
        Ok(record(
            "window style",
            || vec![window(handle)],
            || crate::window::style(isize::from(handle)),
            |style| Raw::handle(*style),
        ))
    }

    fn text(&mut self, handle: WindowHandle) -> Result<String, Infallible> {
        Ok(record(
            "window text",
            || vec![window(handle)],
            || crate::window::text_raw(isize::from(handle)),
            |read| text(read),
        ))
    }

    fn ancestor(&mut self, handle: WindowHandle, which: Ancestor) -> Result<isize, Infallible> {
        Ok(record(
            "window ancestor",
            || vec![window(handle), text(&format!("{which:?}"))],
            || crate::window::ancestor_raw(isize::from(handle), which),
            |found| Raw::handle(*found),
        ))
    }

    fn desktop(&mut self) -> Result<isize, Infallible> {
        Ok(record(
            "desktop window",
            Vec::new,
            crate::window::desktop_window,
            |found| Raw::handle(*found),
        ))
    }

    fn foreground(&mut self) -> Result<isize, Infallible> {
        Ok(record(
            "foreground window",
            Vec::new,
            || crate::window::foreground_window_handle().unwrap_or(0),
            |found| Raw::handle(*found),
        ))
    }

    fn gui_thread(&mut self, thread: u32) -> Result<Option<(isize, isize)>, Infallible> {
        Ok(record(
            "gui thread info",
            || vec![Raw::Uint(u64::from(thread))],
            || crate::window::gui_thread_raw(thread),
            |read| {
                read.map_or(Raw::Null, |(active, focus)| {
                    Raw::List(vec![Raw::handle(active), Raw::handle(focus)])
                })
            },
        ))
    }

    fn ghost_of(&mut self, handle: WindowHandle) -> Result<isize, Infallible> {
        Ok(record(
            "ghost of hung window",
            || vec![window(handle)],
            || crate::window::ghost_of(isize::from(handle)).unwrap_or(0),
            |ghost| Raw::handle(*ghost),
        ))
    }

    fn hung_of_ghost(&mut self, handle: WindowHandle) -> Result<isize, Infallible> {
        Ok(record(
            "hung window of ghost",
            || vec![window(handle)],
            || crate::window::hung_window_from_ghost(isize::from(handle)).unwrap_or(0),
            |hung| Raw::handle(*hung),
        ))
    }

    fn hung_app(&mut self, handle: WindowHandle) -> Result<bool, Infallible> {
        Ok(record(
            "is hung app window",
            || vec![window(handle)],
            || crate::window::hung_app(isize::from(handle)),
            |hung| Raw::Bool(*hung),
        ))
    }

    fn process(&mut self, pid: Pid) -> Result<ProcessRaw, Infallible> {
        Ok(record(
            "open process",
            || vec![Raw::Uint(u64::from(pid.0))],
            || crate::process::process_raw(pid.0),
            |read| match read {
                ProcessRaw::Unopened(code) => Raw::Hresult(*code),
                ProcessRaw::Opened {
                    exit,
                    created,
                    image,
                } => Raw::List(vec![
                    result(exit, |code| Raw::Uint(u64::from(*code))),
                    result(created, |created| Raw::Uint(*created)),
                    result(image, |image| text(image)),
                ]),
            },
        ))
    }
}
