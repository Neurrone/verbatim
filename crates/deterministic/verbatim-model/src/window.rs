//! Windows' answers about which process serves a window, and whether two
//! such reads name the same: each miss a variant, compared by one rule.

use serde::{Deserialize, Serialize};

use crate::Pid;
use crate::class::Class;

/// What Windows tells of a window that a rule can name, before any rule: one
/// type, so that whatever carries a window to who judges it, a control's
/// [property](crate::property::props::RawWindow) among it, carries a new fact
/// too.
///
/// It is read whole for every window that a reader looks at. So a fact joins it
/// only if Windows has it for every window and answers it at once, with no message
/// to the window and no call into its application, and if it is worth one more
/// call for every window. The window's title is not worth that.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawWindow {
    /// Its real class.
    pub class: Class,
    /// Its control id, by `GetDlgCtrlID`: 0 for a window with none.
    pub control_id: i32,
}

/// The process that serves a window that is there, as Windows' reads
/// name it. It cannot be compared, since an unread console host is no
/// process the same as another: [`Self::same_process`] is the one rule.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum ServingProcess {
    /// This process serves it.
    Process(Pid),
    /// A console window whose console host could not be read from its
    /// client: never the client, which would then connect into the host.
    UnreadConsole,
}

impl ServingProcess {
    /// Whether `self` and `other` name the same process: unknown when
    /// either is an unread console host.
    #[must_use]
    pub const fn same_process(self, other: Self) -> Same {
        match (self, other) {
            (Self::Process(one), Self::Process(another)) => {
                if one.get() == another.get() {
                    Same::Yes
                } else {
                    Same::No
                }
            }
            (Self::UnreadConsole, Self::Process(_) | Self::UnreadConsole)
            | (Self::Process(_), Self::UnreadConsole) => Same::Unknown,
        }
    }
}

/// Whether two reads name the same thing, when either may be a miss.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Same {
    /// Both were read, and they name the same.
    Yes,
    /// Both were read, and they differ.
    No,
    /// One or both could not be read, so it is not known.
    Unknown,
}

#[cfg(test)]
mod tests {
    use super::{Same, ServingProcess};
    use crate::Pid;

    /// An unread console host is never the same process as another, not even
    /// as another unread one: the one rule both the model and win32 use.
    #[test]
    fn an_unread_console_host_is_no_process_the_same_as_another() {
        let four = ServingProcess::Process(Pid::of::<4>());
        let eight = ServingProcess::Process(Pid::of::<8>());
        assert_eq!(four.same_process(four), Same::Yes);
        assert_eq!(four.same_process(eight), Same::No);
        let unread = ServingProcess::UnreadConsole;
        for (one, other) in [(unread, unread), (unread, four), (four, unread)] {
            assert_eq!(one.same_process(other), Same::Unknown);
        }
    }
}
