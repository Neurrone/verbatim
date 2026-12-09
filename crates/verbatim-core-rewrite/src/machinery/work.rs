//! The blocking work a job may wait for on Core's own side, a closed list
//! (`docs/design/rewrite/design.md`, "Core's queue and its async rules").
//! Core's shell runs it on a worker.

use verbatim_model::WindowHandle;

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
    /// Click an object's point, if its window is in the foreground.
    Click(ClickAt),
}

/// A click at an object's point, NVDA's review position's `activate`
/// (`textInfos/__init__.py` 724 to 738): the shell clicks only when the
/// object's window is the foreground window or inside it, which it judges
/// as it runs, a fact no record of Core's holds (`window/__init__.py` 295
/// to 297).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClickAt {
    /// The object's nearest window.
    window: WindowHandle,
    /// The point to click, `None` when the object has none, NVDA's
    /// `pointAtStart` raising `LookupError` (611 to 625).
    at: Option<ScreenPoint>,
}

impl ClickAt {
    /// A click of the object in `window` at `at`, when it has a point.
    #[must_use]
    pub const fn new(window: WindowHandle, at: Option<ScreenPoint>) -> Self {
        Self { window, at }
    }

    /// The object's nearest window.
    #[must_use]
    pub const fn window(&self) -> WindowHandle {
        self.window
    }

    /// The point, if the object has one.
    #[must_use]
    pub const fn at(&self) -> Option<ScreenPoint> {
        self.at
    }
}

/// What became of a click (Claude, 2026-12-09).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clicked {
    /// The object was in the foreground, and its point was clicked, the
    /// pointer moved there, clicked and moved back (731 to 737).
    Clicked,
    /// The object was in the foreground with no point: nothing was done.
    NoPoint,
    /// The object's window was not in the foreground: nothing was done.
    NotInForeground,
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
    /// What became of a click.
    Click(Clicked),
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
    /// Clicks an object's point if it is in the foreground (Claude,
    /// 2026-12-09).
    Shell click(ClickAt) => Click, Click, Clicked;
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
