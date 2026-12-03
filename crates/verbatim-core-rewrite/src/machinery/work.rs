//! The blocking work a job may wait for on Core's own side, a closed list
//! (`docs/design/rewrite/design.md`, "Core's queue and its async rules").
//! Core's shell runs it on a worker.

use verbatim_model::WindowHandle;

/// Work a job waits for with [`Cx::blocking`](crate::Cx::blocking).
pub trait Blocking: Send + 'static {
    /// What it answers, its own failure among it.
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
}

/// The work failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkFailed;

/// What the shell answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkDone {
    /// The clipboard's text, `None` when it holds none.
    Read(Result<Option<String>, WorkFailed>),
    /// The text was put on the clipboard.
    Written(Result<(), WorkFailed>),
    /// The target was opened.
    Opened(Result<(), WorkFailed>),
    /// The foreground window, `None` when there is none.
    Foreground(Option<WindowHandle>),
    /// Whether the toggle key is on.
    KeyState(bool),
    /// The windows that are hung.
    Hung(Vec<WindowHandle>),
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
    Clipboard read => ReadClipboard, Read, Result<Option<String>, WorkFailed>;
    /// Puts text on the clipboard.
    Clipboard write(String) => WriteClipboard, Written, Result<(), WorkFailed>;
    /// Opens a file, folder or address.
    Shell open(String) => Open, Opened, Result<(), WorkFailed>;
    /// Finds the foreground window.
    Shell foreground_window => ForegroundWindow, Foreground, Option<WindowHandle>;
    /// Reads whether a toggle key is on.
    Shell key_state(u16) => KeyState, KeyState, bool;
    /// Finds which of these windows are hung.
    Shell hung(Vec<WindowHandle>) => Hung, Hung, Vec<WindowHandle>;
}
