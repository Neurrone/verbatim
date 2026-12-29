//! Why a program gave no answer.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Why a program, or a read of one of its registers, gave no answer: the
/// kind, each with its code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProgramFailure {
    /// Windows could not create a remote operation: the API is missing.
    Unavailable(i32),
    /// An element or range could not be imported: a client-side proxy,
    /// which has no provider process to run in.
    Import(i32),
    /// The call to run the program failed before any status came back.
    Execute(i32),
    /// A UI Automation call about its result failed.
    Uia(i32),
    /// A register's value is not of its register's type.
    ResultType {
        /// The register.
        operand: u32,
        /// The conversion's code.
        code: i32,
    },
    /// The provider does not support this instruction, by its opcode.
    Unsupported(i32),
    /// The run produced no value for this register.
    MissingResult(u32),
    /// The program ran and stopped with a failure status.
    Failed {
        /// The status.
        status: i32,
        /// The failing instruction's `HRESULT`.
        extended_error: i32,
        /// That instruction's place in the program, when reported.
        instruction: Option<u32>,
        /// Its opcode.
        opcode: Option<i32>,
    },
}

impl ProgramFailure {
    /// The code behind it, where there is one.
    #[must_use]
    pub const fn code(self) -> Option<i32> {
        match self {
            Self::Unavailable(code)
            | Self::Import(code)
            | Self::Execute(code)
            | Self::Uia(code)
            | Self::ResultType { code, .. }
            | Self::Failed {
                extended_error: code,
                ..
            } => Some(code),
            Self::Unsupported(_) | Self::MissingResult(_) => None,
        }
    }
}

impl fmt::Display for ProgramFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let hex = |code: &i32| format!("{:#010x}", code.cast_unsigned());
        match self {
            Self::Unavailable(code) => {
                write!(f, "remote operations are unavailable: {}", hex(code))
            }
            Self::Import(code) => {
                write!(f, "importing into a remote operation failed: {}", hex(code))
            }
            Self::Execute(code) => write!(f, "running a remote operation failed: {}", hex(code)),
            Self::Uia(code) => write!(f, "a UIA call about the result failed: {}", hex(code)),
            Self::ResultType { operand, code } => write!(
                f,
                "remote operation result {operand} has another type: {}",
                hex(code)
            ),
            Self::Unsupported(opcode) => {
                write!(f, "the provider does not support instruction {opcode:#x}")
            }
            Self::MissingResult(operand) => {
                write!(f, "remote operation result {operand} is missing")
            }
            Self::Failed {
                status,
                extended_error,
                instruction,
                opcode,
            } => {
                write!(f, "remote operation ended with status {status}")?;
                if let Some(index) = instruction {
                    write!(f, " at instruction {index}")?;
                }
                if let Some(opcode) = opcode {
                    write!(f, " (opcode {opcode:#x})")?;
                }
                write!(f, ", extended error {}", hex(extended_error))
            }
        }
    }
}
