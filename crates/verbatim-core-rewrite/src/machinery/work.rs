//! The blocking work a job may wait for on Core's own side, a closed list
//! (`docs/design/rewrite/design.md`, "Core's queue and its async rules").
//! Core's shell runs it on a worker.

use verbatim_model::WindowHandle;
use verbatim_model::peer::ProcessKey;
use verbatim_model::peer::window::WindowFacts;

/// Work a job waits for with [`Cx::blocking`](crate::Cx::blocking).
pub trait Blocking: Send + 'static {
    /// What it answers.
    type Done: Send + 'static;

    /// The work as the shell takes it.
    fn work(self) -> ShellWork;

    /// Its answer; `None` when `done` is another work's.
    fn done(done: WorkDone) -> Option<Self::Done>;
}

/// The work as the shell takes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShellWork {
    /// Read the clipboard's text.
    ReadClipboard,
    /// Put text on the clipboard.
    WriteClipboard(String),
    /// Open a file, folder or address.
    Open(String),
    /// Find the foreground window.
    ForegroundWindow,
    /// Read whether a toggle key is on.
    KeyState(u16),
    /// Find which of these windows are hung.
    Hung(Vec<WindowHandle>),
    /// Move the mouse pointer.
    MovePointer(PointerMove),
    /// Read the acceptance facts of these windows
    /// (`docs/design/live-focus.md`, section 6.1).
    Acceptance(Vec<WindowHandle>),
    /// Find the window NVDA's `objectWithFocus` starts from, or its
    /// `objectInForeground`.
    FocusWindow(Relation),
}

/// Which window NVDA's `kwargsFromSuper` finds (`NVDAObjects/window/__init__.py`
/// 165 to 181).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Relation {
    /// The foreground thread's focus window, else the foreground window.
    Focus,
    /// The foreground window alone.
    Foreground,
}

/// The window NVDA's `objectWithFocus` or `objectInForeground` starts
/// from, as Core's shell read it by calls to Windows alone
/// (`NVDAObjects/window/__init__.py` 165 to 181): the foreground window,
/// or the desktop window when there is none; then, for the focus, its
/// thread's focus window when that names one. What it is decides
/// which API reads it (84 to 98): the desktop window, a ghost and a hung
/// window are plain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FocusWindowRead {
    /// The desktop window.
    Desktop(WindowHandle),
    /// A ghost window, which stands for the hung window `stands_for`.
    Ghost {
        /// The ghost.
        window: WindowHandle,
        /// The hung window it stands for.
        stands_for: WindowHandle,
    },
    /// A window Windows reports hung, or one a ghost stands for.
    Hung(WindowHandle),
    /// A window of a program, with its facts and the program that serves
    /// it.
    Program {
        /// Its facts.
        facts: Box<WindowFacts>,
        /// The program serving it.
        program: ProcessKey,
    },
    /// The window found went before its facts were read.
    Gone,
    /// A console window whose console host, the process serving its UI
    /// Automation, could not be read from its client, so no outpost takes
    /// it as its application's: the one window whose facts name no serving
    /// process, as a window with no owner thread has no facts at all.
    ConsoleHostUnread(WindowHandle),
}

/// A window's acceptance facts as Core's shell read them: its facts, with
/// how it stands to the foreground window and the foreground thread's
/// active window, or that it had gone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WindowRead {
    /// Its facts.
    Found(Box<WindowFacts>),
    /// It no longer exists.
    Gone,
}

/// A move of the mouse pointer, as NVDA's Explorer module moves it off the
/// notification area (`appModules/explorer.py` 80 to 95).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PointerMove {
    /// Where to, in screen coordinates.
    to: ScreenPoint,
    /// Moves it only if it is in this rectangle now, which the shell judges
    /// as it reads the pointer, a fact no record of Core's holds.
    only_within: Option<ScreenRect>,
}

impl PointerMove {
    /// A move to `to`, only if the pointer is now within `only_within`,
    /// when one is given.
    #[must_use]
    pub const fn new(to: ScreenPoint, only_within: Option<ScreenRect>) -> Self {
        Self { to, only_within }
    }

    /// Where to.
    #[must_use]
    pub const fn to(&self) -> ScreenPoint {
        self.to
    }

    /// The rectangle the pointer must be in now, if any.
    #[must_use]
    pub const fn only_within(&self) -> Option<ScreenRect> {
        self.only_within
    }
}

/// A point on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenPoint {
    /// From the left.
    x: i32,
    /// From the top.
    y: i32,
}

impl ScreenPoint {
    /// The point `x` from the left and `y` from the top.
    #[must_use]
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }

    /// From the left.
    #[must_use]
    pub const fn x(self) -> i32 {
        self.x
    }

    /// From the top.
    #[must_use]
    pub const fn y(self) -> i32 {
        self.y
    }
}

/// A rectangle on the screen, its right and bottom edges outside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenRect {
    /// The left edge.
    left: i32,
    /// The top edge.
    top: i32,
    /// The right edge.
    right: i32,
    /// The bottom edge.
    bottom: i32,
}

impl ScreenRect {
    /// The rectangle of these edges, the right and bottom ones outside it as
    /// Windows gives them; `None` when the right edge is not right of the
    /// left or the bottom not below the top, which holds no point.
    #[must_use]
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Option<Self> {
        if right <= left || bottom <= top {
            return None;
        }
        Some(Self {
            left,
            top,
            right,
            bottom,
        })
    }

    /// Whether `point` is inside it, its right and bottom edges outside.
    #[must_use]
    pub const fn holds(self, point: ScreenPoint) -> bool {
        point.x >= self.left && point.x < self.right && point.y >= self.top && point.y < self.bottom
    }
}

/// What became of a move of the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerMoved {
    /// It moved.
    Moved,
    /// It was outside the rectangle, so it stayed.
    Outside,
}

/// What the shell answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkDone {
    /// The work failed.
    Failed,
    /// The clipboard's text, `None` when it holds none.
    Read(Option<String>),
    /// The text was put on the clipboard.
    Written(()),
    /// The target was opened.
    Opened(()),
    /// The foreground window, `None` when there is none.
    Foreground(Option<WindowHandle>),
    /// Whether the toggle key is on.
    KeyState(bool),
    /// The windows that are hung.
    Hung(Vec<WindowHandle>),
    /// What became of a move of the pointer.
    Pointer(PointerMoved),
    /// Each window's acceptance facts, in the order asked.
    Acceptance(Vec<(WindowHandle, WindowRead)>),
    /// The window NVDA's `objectWithFocus` starts from.
    FocusWindow(FocusWindowRead),
}

/// The clipboard's work.
#[derive(Debug)]
pub enum Clipboard {}

/// The shell's work.
#[derive(Debug)]
pub enum Shell {}

macro_rules! works {
    ($(
        $(#[$doc:meta])*
        $owner:ident $make:ident $(($input:ty))? => $work:ident, $answer:ident, $done:ty;
    )+) => {
        $(
            $(#[$doc])*
            #[derive(Debug)]
            pub struct $work $((pub(crate) $input))?;

            impl $owner {
                works!(@make $(#[$doc])* $make, $work $(, $input)?);
            }

            impl Blocking for $work {
                type Done = $done;

                fn work(self) -> ShellWork {
                    works!(@work self, $work $(, $input)?)
                }

                fn done(done: WorkDone) -> Option<$done> {
                    match done {
                        WorkDone::$answer(answer) => Some(answer),
                        _ => None,
                    }
                }
            }
        )+
    };
    (@make $(#[$doc:meta])* $make:ident, $work:ident) => {
        $(#[$doc])*
        #[must_use]
        pub const fn $make() -> $work {
            $work
        }
    };
    (@make $(#[$doc:meta])* $make:ident, $work:ident, $input:ty) => {
        $(#[$doc])*
        #[must_use]
        pub const fn $make(input: $input) -> $work {
            $work(input)
        }
    };
    (@work $self:ident, $work:ident) => {
        ShellWork::$work
    };
    (@work $self:ident, $work:ident, $input:ty) => {
        ShellWork::$work($self.0)
    };
}

works! {
    /// Reads the clipboard's text.
    Clipboard read => ReadClipboard, Read, Option<String>;
    /// Puts text on the clipboard.
    Clipboard write(String) => WriteClipboard, Written, ();
    /// Opens a file, folder or address.
    Shell open(String) => Open, Opened, ();
    /// Finds the foreground window.
    Shell foreground_window => ForegroundWindow, Foreground, Option<WindowHandle>;
    /// Reads whether a toggle key is on.
    Shell key_state(u16) => KeyState, KeyState, bool;
    /// Finds which of these windows are hung.
    Shell hung(Vec<WindowHandle>) => Hung, Hung, Vec<WindowHandle>;
    /// Moves the mouse pointer (Dickson, 2026-12-05).
    Shell move_pointer(PointerMove) => MovePointer, Pointer, PointerMoved;
    /// Reads the acceptance facts of these windows, each found or gone.
    Shell acceptance(Vec<WindowHandle>) => Acceptance, Acceptance, Vec<(WindowHandle, WindowRead)>;
    /// Finds the window NVDA's `objectWithFocus` or `objectInForeground`
    /// starts from.
    Shell focus_window(Relation) => FocusWindow, FocusWindow, FocusWindowRead;
}

#[cfg(test)]
mod tests {
    use super::{ScreenPoint, ScreenRect};

    /// A rectangle whose edges are reversed or equal holds no point, so it
    /// is not made; one with edges in order is, and holds its top left
    /// corner.
    #[test]
    fn a_rectangle_is_made_only_with_its_edges_in_order() {
        assert_eq!(ScreenRect::new(10, 0, 0, 40), None);
        assert_eq!(ScreenRect::new(0, 40, 100, 0), None);
        assert_eq!(ScreenRect::new(5, 0, 5, 40), None);
        assert_eq!(ScreenRect::new(0, 7, 100, 7), None);
        let rect = ScreenRect::new(0, 0, 100, 40).expect("edges in order");
        assert!(rect.holds(ScreenPoint::new(0, 0)));
    }
}
