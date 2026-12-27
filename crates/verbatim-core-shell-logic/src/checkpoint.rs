//! Core's root part, the state its `checkpoint` line holds
//! (`books/dev/src/explanation/design/dumps.md`, "Checkpoints"): Core's saved
//! form and the shell's facts the replay's Core otherwise rebuilds only from the
//! calls and items before the checkpoint, each by recording id. The live shell
//! writes it at a quiet turn; the replay reads it back.
//!
//! What the shell does not hold here, since another record owns it:
//!
//! - the launches pending, which are Core's own records (a child
//!   `Starting` with its launch `Pending`), each with its ticket out until
//!   its `Launched` or `LaunchFailed` is stepped;
//! - the count of the steps of Core's own timer, which the replay compares
//!   only before and after one turn.

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use std::num::NonZeroU32;
use verbatim_core_rewrite::Saved;
use verbatim_input::TableGeneration;
use verbatim_protocol::peer::PeerGeneration;

use verbatim_recording_line::ids::LogId;
use verbatim_speech::Renderer;

use crate::recording::Recording;
use crate::start::Ignored;

/// Core's root part's state, as its line holds it: `P` is a held process,
/// written as its recording id.
#[derive(Debug, Serialize)]
pub struct RootState<'a, P, R> {
    /// Core's saved form.
    pub core: &'a RawValue,
    /// The shell's facts.
    pub shell: ShellFacts<'a, P, R>,
}

/// The facts of Core's shell a root part holds: `R` is its [`Recording`], with
/// what its line does not hold.
#[derive(Debug, Serialize)]
pub struct ShellFacts<'a, P, R> {
    /// Each launched child the shell holds the resources of, by generation.
    pub children: Vec<ChildFacts>,
    /// Whether it records.
    pub recording: &'a R,
    /// The processes Core ignores, held from Core's start.
    pub ignored: &'a Ignored<P>,
    /// What Core's words are rendered with.
    pub renderer: &'a Renderer,
    /// The generation of the table the keyboard hook decides keys with.
    pub table: TableGeneration,
}

/// Core's root part's state read back, as the replay restores from it:
/// `P` is a held process, read as its recording id.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RootRead<'a, P> {
    /// Core's saved form.
    #[serde(borrow)]
    pub core: &'a RawValue,
    /// The shell's facts.
    pub shell: ShellRead<P>,
}

/// The facts of Core's shell a root part holds, read back.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShellRead<P> {
    /// Each launched child the shell holds the resources of.
    pub children: Vec<ChildFacts>,
    /// Whether it records.
    pub recording: Recording<(), ()>,
    /// The processes Core ignores.
    pub ignored: Ignored<P>,
    /// What Core's words are rendered with.
    pub renderer: Renderer,
    /// The generation of the table the keyboard hook decides keys with.
    pub table: TableGeneration,
}

impl<P> RootRead<'_, P> {
    /// Core's saved form.
    #[must_use]
    pub fn saved(&self) -> Saved {
        Saved::from_text(self.core.get().to_owned())
    }
}

/// A launched child as the shell holds it.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChildFacts {
    /// Its generation.
    pub generation: PeerGeneration,
    /// Its log, which names its pipe, whatever its writing end's state.
    pub log: LogId,
    /// The place of the next message Core sends it, on the pipe its log
    /// names, whether or not the pipe still takes one.
    pub next: NonZeroU32,
    /// Whether Core closed its pipe, after which Core reads none of its
    /// messages.
    pub closed: bool,
}

/// Why a root part's state was not written.
#[derive(Debug)]
pub enum Unwritten {
    /// Core's saved form is not JSON, a defect of its save.
    NotJson(serde_json::Error),
    /// The state could not be written, a defect of a fact's `Serialize`.
    Unwritable(serde_json::Error),
}

impl std::fmt::Display for Unwritten {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotJson(error) => write!(formatter, "Core's saved form is not JSON: {error}"),
            Self::Unwritable(error) => {
                write!(formatter, "Core's root part could not be written: {error}")
            }
        }
    }
}

/// The JSON text of Core's root part: `saved` and the shell's facts.
///
/// # Errors
///
/// [`Unwritten`], a defect.
pub fn root_state<P: Serialize, R: Serialize>(
    saved: &Saved,
    shell: ShellFacts<'_, P, R>,
) -> Result<verbatim_windows_calls::json::Json, Unwritten> {
    let core: &RawValue = serde_json::from_str(saved.as_str()).map_err(Unwritten::NotJson)?;
    verbatim_windows_calls::json::Json::of(&RootState { core, shell })
        .map_err(Unwritten::Unwritable)
}

#[cfg(test)]
mod tests {
    use verbatim_core_rewrite::Saved;
    use verbatim_input::TableGeneration;
    use verbatim_speech::Renderer;

    use super::{ShellFacts, Unwritten, root_state};
    use crate::start::Ignored;

    /// A saved form that is no JSON is told as Core's own defect, and one that is
    /// makes the part.
    #[test]
    fn a_saved_form_that_is_no_json_writes_no_root_part() {
        let ignored = Ignored::<()>::none();
        let renderer = Renderer::builtin();
        let written = |saved: &str| {
            let facts = ShellFacts {
                children: Vec::new(),
                recording: &(),
                ignored: &ignored,
                renderer: &renderer,
                table: TableGeneration::FIRST,
            };
            root_state(&Saved::from_text(saved.to_owned()), facts)
        };
        let unwritten = written("not JSON");
        assert!(
            matches!(unwritten, Err(Unwritten::NotJson(_))),
            "{unwritten:?}"
        );
        let made = written("{}");
        assert!(made.is_ok(), "{made:?}");
    }
}
