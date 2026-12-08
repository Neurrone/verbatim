//! The hook's commands as the reducer's: the one piece of the shell that
//! runs on the keyboard hook's thread, for each command the hook posts, so
//! `cargo xtask ci` holds it to the hook rule (`xtask/src/ownership.rs`).

use verbatim_input_windows::KeyCommand;

use crate::ShellCommand;

/// Each of the hook's commands is one of the reducer's.
impl From<KeyCommand> for ShellCommand {
    fn from(command: KeyCommand) -> Self {
        match command {
            KeyCommand::Input(arrival) => Self::Input(arrival),
            KeyCommand::Handled(number) => Self::InputHandled(number),
        }
    }
}
