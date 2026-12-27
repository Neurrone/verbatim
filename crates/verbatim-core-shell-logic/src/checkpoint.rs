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

/// Core's root part's state, as its line holds it: the live shell writes it with
/// its own facts borrowed, and the replay reads it with facts it then holds.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RootState<'a, F> {
    /// Core's saved form.
    #[serde(borrow)]
    pub core: &'a RawValue,
    /// Each launched child the shell holds the resources of, by generation.
    pub children: Vec<ChildFacts>,
    /// The shell's [`ShellFacts`].
    pub shell: F,
    /// The generation of the table the keyboard hook decides keys with. The
    /// table in force owns it, so the shell's facts do not hold it.
    pub table: TableGeneration,
}

/// The facts Core's shell holds that a root part keeps whole: `P` is a held
/// process, written as its recording id, and `C` and `R` are what a
/// [`Recording`] holds that no line does.
#[derive(Debug, Serialize, Deserialize)]
#[serde(
    deny_unknown_fields,
    bound(
        serialize = "P: Serialize",
        deserialize = "P: Deserialize<'de>, C: Default, R: Default"
    )
)]
pub struct ShellFacts<P, C, R> {
    /// Whether it records.
    pub recording: Recording<C, R>,
    /// The processes Core ignores, held from Core's start.
    pub ignored: Ignored<P>,
    /// What Core's words and sounds are rendered with.
    pub renderer: Renderer,
}

impl<F> RootState<'_, F> {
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

/// The JSON text of Core's root part: `saved`, the children's facts, the shell's
/// and the generation of the hook's table.
///
/// # Errors
///
/// [`Unwritten`], a defect.
pub fn root_state<P: Serialize, C, R>(
    saved: &Saved,
    children: Vec<ChildFacts>,
    shell: &ShellFacts<P, C, R>,
    table: TableGeneration,
) -> Result<verbatim_windows_calls::json::Json, Unwritten> {
    let core: &RawValue = serde_json::from_str(saved.as_str()).map_err(Unwritten::NotJson)?;
    let state = RootState {
        core,
        children,
        shell,
        table,
    };
    verbatim_windows_calls::json::Json::of(&state).map_err(Unwritten::Unwritable)
}

#[cfg(test)]
mod tests {
    use verbatim_core_rewrite::Saved;
    use verbatim_input::TableGeneration;
    use verbatim_speech::Renderer;

    use super::{ShellFacts, Unwritten, root_state};
    use crate::recording::Recording;
    use crate::start::Ignored;

    /// A saved form that is no JSON is told as Core's own defect, and one that is
    /// makes the part.
    #[test]
    fn a_saved_form_that_is_no_json_writes_no_root_part() {
        let facts = ShellFacts::<(), (), ()> {
            recording: Recording::Off,
            ignored: Ignored::none(),
            renderer: Renderer::builtin(),
        };
        let written = |saved: &str| {
            let saved = Saved::from_text(saved.to_owned());
            root_state(&saved, Vec::new(), &facts, TableGeneration::FIRST)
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
