//! What is read of a window, and the trait of the reads themselves.

use std::fmt::Debug;

use verbatim_model::window::{RawWindow, ServingProcess};
use verbatim_model::{Pid, ThreadId, WindowHandle};
use verbatim_protocol::peer::window::Facet;
use verbatim_windows_calls::api::{Ancestor, Missed, ThreadWindows};

/// A window as read now: what Windows says of it, with no call into its
/// application. The one description of a window here, which a message's facts
/// of a window are made from.
#[derive(Clone, Debug)]
pub struct WindowNow {
    /// What a rule can name of it.
    pub raw: RawWindow,
    /// The process that serves it, a console window's being its console
    /// host.
    pub process: ServingProcess,
    /// The process Windows names as its owner, a console window's being
    /// its client (`verbatim_protocol::peer::NodeWindow::program`).
    pub program: Pid,
    /// The thread that owns it.
    pub thread: ThreadId,
    /// Whether it is visible.
    pub visible: bool,
    /// Whether it is topmost.
    pub topmost: bool,
    /// Its style word (`GWL_STYLE`).
    pub style: Style,
}

impl WindowNow {
    /// It as a tell names it, `handle` being its own.
    #[must_use]
    pub fn facet(self, handle: WindowHandle) -> Facet {
        Facet {
            handle,
            raw: self.raw,
            process: self.process,
            thread: self.thread,
        }
    }
}

/// A window's style word, as `GetWindowLongW(GWL_STYLE)` answers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style(pub u32);

impl Style {
    /// `WS_SYSMENU`.
    const SYSTEM_MENU: u32 = 0x0008_0000;
    /// `ES_MULTILINE`.
    const MULTILINE: u32 = 0x0004;
    /// `LVS_SINGLESEL`.
    const LIST_VIEW_SINGLE: u32 = 0x0004;
    /// `LBS_EXTENDEDSEL`.
    const LIST_BOX_EXTENDED: u32 = 0x0800;
    /// `BS_GROUPBOX`.
    const GROUP_BOX: u32 = 0x0007;

    /// The style of a window's 64-bit style word, its low 32 bits.
    #[must_use]
    pub(crate) const fn of(word: isize) -> Self {
        let bytes = word.to_le_bytes();
        Self(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    /// Whether it has a system menu.
    #[must_use]
    pub const fn system_menu(self) -> bool {
        self.0 & Self::SYSTEM_MENU != 0
    }

    /// Whether an edit control of this style takes several lines.
    #[must_use]
    pub const fn multiline(self) -> bool {
        self.0 & Self::MULTILINE != 0
    }

    /// Whether a list view of this style lets several items be selected.
    #[must_use]
    pub const fn list_view_takes_several(self) -> bool {
        self.0 & Self::LIST_VIEW_SINGLE == 0
    }

    /// Whether a list box of this style lets several items be selected.
    #[must_use]
    pub const fn list_box_takes_several(self) -> bool {
        self.0 & Self::LIST_BOX_EXTENDED != 0
    }

    /// Whether a button of this style may be a group box, as NVDA tests it:
    /// by a bit shared with `BS_GROUPBOX`, which check boxes, radio buttons
    /// and default buttons have too
    /// (`nvda/source/IAccessibleHandler/__init__.py` 1147).
    #[must_use]
    pub const fn may_be_group_box(self) -> bool {
        self.0 & Self::GROUP_BOX != 0
    }
}

/// A window as NVDA's plain `Window` reads it, with calls to Windows that
/// send it no message: its text by `InternalGetWindowText` and its style
/// (`winUser.py` 652 to 655; `NVDAObjects/window/__init__.py` 299 to 306).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlainFacts {
    /// Its text, empty when it has none.
    pub text: String,
    /// Whether its style is visible (`WS_VISIBLE`).
    pub visible: bool,
    /// Whether its style is disabled (`WS_DISABLED`).
    pub disabled: bool,
    /// Whether its style has `ES_MULTILINE`, which says something else of a
    /// window that is no edit field.
    pub multiline: bool,
}

impl PlainFacts {
    /// NVDA's read of a dead handle: no text, and a style of 0.
    pub const GONE: Self = Self {
        text: String::new(),
        visible: false,
        disabled: false,
        multiline: false,
    };
}

/// A plain read of a window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlainRead {
    /// The window, so.
    Found(PlainFacts),
    /// No window has the handle (`IsWindow`).
    Gone,
}

/// The reads of windows alone: calls to Windows on window handles, which
/// never wait on an application, so a process that may not block on one
/// can make them (Core's shell, for acceptance).
///
/// Each read's error is its miss ([`Self::Miss`]).
pub trait Windows {
    /// What a read the recording does not answer gives: nothing a live
    /// read can ([`std::convert::Infallible`]), and the replay's
    /// [`Missed`].
    type Miss: Into<Missed> + Debug;
    /// A window's facts, `None` for one that does not exist.
    ///
    /// # Errors
    ///
    /// Its miss.
    fn window(&mut self, window: WindowHandle) -> Result<Option<WindowNow>, Self::Miss>;
    /// A window's ancestor.
    ///
    /// # Errors
    ///
    /// Its miss.
    fn ancestor(
        &mut self,
        window: WindowHandle,
        which: Ancestor,
    ) -> Result<Option<WindowHandle>, Self::Miss>;
    /// The desktop window.
    ///
    /// # Errors
    ///
    /// Its miss.
    fn desktop(&mut self) -> Result<Option<WindowHandle>, Self::Miss>;
    /// The foreground window.
    ///
    /// # Errors
    ///
    /// Its miss.
    fn foreground(&mut self) -> Result<Option<WindowHandle>, Self::Miss>;
    /// The windows of the foreground's thread.
    ///
    /// # Errors
    ///
    /// Its miss.
    fn foreground_thread(&mut self) -> Result<Option<ThreadWindows>, Self::Miss>;
    /// A window's plain facts.
    ///
    /// # Errors
    ///
    /// Its miss.
    fn plain(&mut self, window: WindowHandle) -> Result<PlainRead, Self::Miss>;
}

/// A read of Windows with no failure of its own: its answer, or the
/// replay's [`Missed`], which no live read gives, passed on to a variant
/// its caller's caller handles.
pub type Read<T> = Result<T, Missed>;
