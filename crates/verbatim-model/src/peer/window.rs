//! The window a tell is judged by, with the facts the acceptance test reads
//! (`docs/nvda/events.md`, "Acceptance filtering"), each miss a variant of
//! its own: Windows' null handle and an empty class are parsed once, at the
//! reader, into `None`.

use serde::{Deserialize, Serialize};

use crate::WindowHandle;
use crate::tell::{Relation, WindowFacet};

/// The facts about the window a tell is judged by, gathered by the reader
/// with calls that cannot hang as it places the tell.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts of one read, each a yes or no on the wire"
)]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowFacts {
    /// The window itself.
    pub window: WindowFacet,
    /// Its parent's class name, `None` when it has no parent, or its parent
    /// has gone.
    pub parent_class: Option<String>,
    /// Its top-level window.
    pub root: WindowFacet,
    /// The top of its owner chain.
    pub root_owner: WindowFacet,
    /// Whether the window is topmost.
    pub window_topmost: bool,
    /// Whether its top-level window is topmost.
    pub root_topmost: bool,
    /// The system's foreground window, live; `None` when no window is.
    pub foreground: Option<WindowHandle>,
    /// The top of the foreground window's owner chain; `None` with no
    /// foreground window, or when Windows names none.
    pub foreground_root_owner: Option<WindowHandle>,
    /// How the window stands to the foreground window: `Outside` with none.
    pub window_to_foreground: Relation,
    /// How its root owner stands to the foreground window: `Outside` with
    /// none.
    pub root_owner_to_foreground: Relation,
    /// Whether its root owner is the foreground's root owner: false with
    /// none.
    pub root_owner_is_foregrounds: bool,
    /// The foreground thread's active window; `None` when it has none.
    pub active_window: Option<WindowHandle>,
    /// How the window stands to the foreground thread's active window:
    /// `Outside` with none.
    pub window_to_active: Relation,
    /// Whether the window is the desktop window.
    pub desktop: bool,
    /// Whether the window is Verbatim's hidden frame.
    pub hidden_frame: bool,
    /// Whether the window is owned by Verbatim's hidden frame through its
    /// owner chain, as Verbatim's own menu is, so that a focus in it takes
    /// the frame as its foreground: read by the reader from Windows with no
    /// call into the application. False for the frame itself.
    pub hidden_frame_owned: bool,
}

/// The window a tell is judged by, parsed at the boundary: found with its
/// facts, or why there is none. For a UI Automation event it is the
/// nearest window the check's walk found; for a `WinEvent`, the event's
/// window, which the listener makes the desktop window when the event names
/// none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TellWindow {
    /// Found, with its facts.
    Found(Box<WindowFacts>),
    /// The walk found no window.
    NoWindow,
    /// The walk failed.
    Failed,
}
