//! The windows, the foreground, the taskbar and the controls an answer tells.

use serde::{Deserialize, Serialize};
use verbatim_model::Tenths;

/// Answer to [`Request::WaitForUiaAnswer`]: what the window answered UI
/// Automation's question, or why it did not.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UiaRootAnswer {
    /// The window's thread answered `answer`: `0x10000` for a window with a
    /// UI Automation provider, as WPF's are, and 0 for one with none.
    Answered {
        /// The window's result.
        answer: i64,
    },
    /// The window's thread did not answer within `limit_us`.
    TimedOut {
        /// How long the answer was waited for, in microseconds.
        limit_us: u64,
    },
    /// The message failed otherwise, as for a window or thread that is
    /// gone, with Windows' description of the error.
    Failed {
        /// Windows' message for the error.
        error: String,
    },
}

/// Answer to [`Request::SetForeground`]: the window in front, or the
/// step of bringing it forward that failed, so that a failure names its
/// cause rather than only that the window is not in front.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ForegroundOutcome {
    /// The window is the foreground window.
    InFront,
    /// The minimize of a restored window not in front could not be posted
    /// to the window, as for a handle no longer valid.
    MinimizeNotPosted,
    /// The window did not handle the posted minimize within `limit_us`:
    /// its thread was not answering messages.
    NotMinimized {
        /// How long the minimize was waited for, in microseconds.
        limit_us: u64,
    },
    /// The restore of the minimized window could not be posted to it.
    RestoreNotPosted,
    /// The window did not handle the posted restore within `limit_us`:
    /// its thread was not answering messages.
    NotRestored {
        /// How long the restore was waited for, in microseconds.
        limit_us: u64,
    },
    /// `SetForegroundWindow` refused the window, and it is not in front.
    Refused,
    /// `SetForegroundWindow` accepted the window, but it was not in front
    /// within `limit_us`.
    NotInFront {
        /// How long the window was waited for in front, in microseconds.
        limit_us: u64,
    },
}

impl ForegroundOutcome {
    /// Whether the window is the foreground window.
    #[must_use]
    pub fn in_front(self) -> bool {
        self == Self::InFront
    }

    /// What happened, as a failure message says it.
    #[must_use]
    pub fn describe(self) -> String {
        match self {
            Self::InFront => "it is in front".to_owned(),
            Self::MinimizeNotPosted => {
                "the minimize before its restore could not be posted to it".to_owned()
            }
            Self::NotMinimized { limit_us } => format!(
                "it did not handle the minimize before its restore within {limit} ms, so it was not answering messages",
                limit = Tenths(limit_us)
            ),
            Self::RestoreNotPosted => "its restore could not be posted to it".to_owned(),
            Self::NotRestored { limit_us } => format!(
                "it did not handle its restore within {limit} ms, so it was not answering messages",
                limit = Tenths(limit_us)
            ),
            Self::Refused => "SetForegroundWindow refused it".to_owned(),
            Self::NotInFront { limit_us } => format!(
                "SetForegroundWindow accepted it, but it was not in front within {limit} ms",
                limit = Tenths(limit_us)
            ),
        }
    }
}

/// A top-level window, as [`ForegroundInfo`] reports it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is an independent fact about the window"
)]
pub struct WindowInfo {
    /// The window's handle, for [`Request::SetForeground`](super::request::Request::SetForeground).
    pub window: u64,
    /// The OS process id of the process that owns it.
    pub pid: u32,
    /// The window's title.
    pub title: String,
    /// The window's class name.
    pub class: String,
    /// The executable file name of the process that owns it.
    pub image: String,
    /// Whether the window is cloaked (DWM hides it although it may hold the
    /// foreground, as the Start menu's search window can after it closes).
    pub cloaked: bool,
    /// Whether the window is minimized.
    pub minimized: bool,
    /// Whether Windows judges the window not responding: its thread has
    /// not taken a message for five seconds (`IsHungAppWindow`). Keys sent
    /// to it wait unread, and go to whichever window is in front when they
    /// are finally read, or when it closes.
    #[serde(default)]
    pub hung: bool,
    /// Whether the window has the `WS_EX_NOACTIVATE` style, so Windows
    /// never brings it to the foreground, neither when it is clicked nor
    /// when the window in front is minimized or closed, as Windows 11's
    /// Widgets board's window has.
    #[serde(default)]
    pub no_activate: bool,
    /// Whether the window is hidden (`IsWindowVisible` is false). Every
    /// listed window is shown; the foreground window can be hidden, as a
    /// console window is between its creation and the console host's first
    /// `ShowWindow`, which can wait tens of seconds on the Desktop Window
    /// Manager (`books/dev/src/how-to/troubleshooting.md`).
    #[serde(default)]
    pub hidden: bool,
    /// The window that owns it at the root of its chain of owners, or its own
    /// handle when none does: a dialog's is the window it was opened from.
    pub root_owner: u64,
}

/// What [`Request::WaitForWindow`](super::request::Request::WaitForWindow) waits for. Titles are matched as
/// containing the given text, the way a test names its own windows with a
/// marker of its run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WindowCondition {
    /// The foreground window is titled with `title_contains`, is not
    /// cloaked, and, when `unsaved` is set, marks unsaved changes (a title
    /// starting with `*`) or not, as it says.
    Foreground {
        /// Text the title contains.
        title_contains: String,
        /// Whether the title must mark unsaved changes, or must not.
        unsaved: Option<bool>,
    },
    /// A visible top-level window, minimized or not but not cloaked (kept
    /// by the window manager but not shown, as the Settings app keeps its
    /// closed window), is titled with `title_contains`.
    Present {
        /// Text the title contains.
        title_contains: String,
    },
    /// A visible top-level window, as for [`WindowCondition::Present`], is
    /// titled exactly `title`.
    TitledExactly {
        /// The whole title.
        title: String,
    },
    /// No visible top-level window, as for [`WindowCondition::Present`], is
    /// titled exactly `title`: the window so titled has closed or changed
    /// its title, if only by the `*` of unsaved changes.
    NoneTitledExactly {
        /// The whole title.
        title: String,
    },
    /// Every visible top-level window that can be minimized is, or is
    /// cloaked, kept by the window manager but not shown.
    AllMinimized,
    /// The foreground window, not cloaked, belongs to a process of the
    /// executable `image`, compared without case, such as the reader's own
    /// process for its menu.
    ForegroundImage {
        /// The executable's file name.
        image: String,
    },
}

/// One item of the Alt+Tab switcher's list, for
/// [`Request::SwitcherItems`](super::request::Request::SwitcherItems).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwitcherItem {
    /// Its name, its window's title.
    pub name: String,
    /// Its row, counted from one.
    pub row: u32,
    /// Its column, counted from one.
    pub column: u32,
    /// Its position in the list, counted from one.
    pub position: u32,
    /// How many items the list has.
    pub set_size: u32,
}

/// The focused object as MSAA reports it, for
/// [`Request::FocusedElement`](super::request::Request::FocusedElement).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusedElement {
    /// Its name.
    pub name: String,
    /// Its position in its list and how many items there are, when it is
    /// the focused item of a Win32 list view, or why there is none.
    pub position: ListPosition,
    /// Whether it is selected, when it can be.
    pub selected: Option<bool>,
}

/// The focused object's position in its Win32 list view, as
/// [`FocusedElement`] reports it, or why it has none, so a failure names
/// its cause.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ListPosition {
    /// The focused item's position, counting from one, and how many items
    /// the list has.
    At {
        /// The position, from one.
        position: i32,
        /// How many items the list has.
        count: i32,
    },
    /// The window the focused object is in is not a list view.
    NotListView {
        /// Its class name.
        class: String,
        /// Whether the focus was followed through as many windows as the
        /// agent follows, so the window read is the last it reached.
        hop_limit: bool,
    },
    /// The list view has no focused item (`LVM_GETNEXTITEM` answered -1).
    NoFocusedItem,
    /// The list view did not answer a message within `limit_us`, or its
    /// thread was not responding.
    NotAnswering {
        /// The message, such as `LVM_GETNEXTITEM`.
        message: String,
        /// How long the answer was waited for, in microseconds.
        limit_us: u64,
        /// The error `SendMessageTimeoutW` gave.
        error: String,
    },
}

impl ListPosition {
    /// What happened, as a failure message says it.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::At { position, count } => format!("item {position} of {count}"),
            Self::NotListView { class, hop_limit } => {
                let limit = if *hop_limit {
                    ", the last window the agent follows the focus into,"
                } else {
                    ""
                };
                format!(
                    "the focused object is in a window of class {class:?}{limit} not a list view"
                )
            }
            Self::NoFocusedItem => "the list view has no focused item".to_owned(),
            Self::NotAnswering {
                message,
                limit_us,
                error,
            } => format!(
                "the list view did not answer {message} within {limit} ms: {error}",
                limit = Tenths(*limit_us)
            ),
        }
    }
}

/// What became of the taskbar's Minimize All command, as
/// [`ReplyPayload::Minimized`](super::reply::ReplyPayload::Minimized) reports it: the windows it leaves restored
/// are minimized directly in any case, so this explains a failure rather
/// than deciding one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TaskbarCommand {
    /// The taskbar handled the command.
    Handled,
    /// There is no taskbar window (`Shell_TrayWnd`) to send it to.
    NoTaskbar,
    /// The taskbar did not handle it within `limit_us`, or its thread was
    /// not responding.
    NotHandled {
        /// How long it was waited for, in microseconds.
        limit_us: u64,
        /// The error `SendMessageTimeoutW` gave.
        error: String,
    },
}

impl TaskbarCommand {
    /// What happened, as a failure message says it.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::Handled => "the taskbar handled its Minimize All command".to_owned(),
            Self::NoTaskbar => "there is no taskbar to send Minimize All to".to_owned(),
            Self::NotHandled { limit_us, error } => format!(
                "the taskbar did not handle its Minimize All command within {limit} ms: {error}",
                limit = Tenths(*limit_us)
            ),
        }
    }
}

/// Answer to [`Request::MinimizeAll`]: the desktop in front, or the step
/// of getting it there that failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MinimizeOutcome {
    /// Every window that can be minimized is, and the desktop holds the
    /// foreground.
    DesktopInFront,
    /// Not every window that can be minimized was within `limit_us`, so
    /// the desktop was not given the foreground.
    NotMinimized {
        /// How long the windows were waited for, in microseconds.
        limit_us: u64,
    },
    /// There is no desktop window (`Progman`) to give the foreground.
    NoDesktopWindow,
    /// `SetForegroundWindow` refused the desktop's window, and the desktop
    /// did not hold the foreground within `limit_us`.
    Refused {
        /// How long the desktop was waited for in front, in microseconds.
        limit_us: u64,
    },
    /// `SetForegroundWindow` accepted the desktop's window, but the
    /// desktop did not hold the foreground within `limit_us`.
    NotInFront {
        /// How long the desktop was waited for in front, in microseconds.
        limit_us: u64,
    },
}

impl MinimizeOutcome {
    /// What happened, as a failure message says it.
    #[must_use]
    pub fn describe(self) -> String {
        match self {
            Self::DesktopInFront => "the desktop is in front".to_owned(),
            Self::NotMinimized { limit_us } => {
                format!(
                    "not every window was minimized within {limit} ms",
                    limit = Tenths(limit_us)
                )
            }
            Self::NoDesktopWindow => "every window was minimized, but there is no desktop \
                                      window (Progman) to bring forward"
                .to_owned(),
            Self::Refused { limit_us } => format!(
                "every window was minimized, but SetForegroundWindow refused the desktop's \
                 window, and the desktop did not take the foreground within {limit} ms",
                limit = Tenths(limit_us)
            ),
            Self::NotInFront { limit_us } => format!(
                "every window was minimized, and SetForegroundWindow accepted the desktop's \
                 window, but the desktop did not take the foreground within {limit} ms",
                limit = Tenths(limit_us)
            ),
        }
    }
}

/// The answer to [`Request::ForegroundInfo`](super::request::Request::ForegroundInfo).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForegroundInfo {
    /// The foreground window, `None` when there is none.
    pub foreground: Option<WindowInfo>,
    /// The visible, titled top-level windows, owned ones included, in Z
    /// order.
    pub windows: Vec<WindowInfo>,
}
