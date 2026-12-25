//! What a commit reads of the table that its focus, or an ancestor it enters, is
//! a cell of: the table, and the texts of the cell's headers. The listener,
//! which reads the focus, runs no remote program, and each header costs it one
//! to four calls, so a cell with four headers each way would be said 2 to 5 ms
//! later (the matrix's `a_cells_headers_cost_its_focus`). The outpost reads all
//! of them by one program (Claude, 2026-12-25).

use std::marker::PhantomData;

use verbatim_protocol::peer::batch::Subject;
use verbatim_protocol::peer::plan::Plan;
use verbatim_protocol::peer::step::{Ancestors, Read as ReadStep};
use verbatim_protocol::peer::walk::{Steps, UpBy, WalkStop};
use verbatim_protocol::peer::{Failure, NodeRef, NotRead, StepFailed};

use super::{Commit, DialogTexts};
use crate::features::CellRead;
use crate::machinery::cx::Cx;
use crate::machinery::object::Object;
use crate::machinery::reducer::Decision;

/// The controls of a commit that are cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Cells {
    /// Whether the focus is one.
    focus: bool,
    /// How far above the focus the outermost entered ancestor that is one is.
    entered: Option<Steps>,
}

impl Cells {
    /// Those of `commit`.
    pub(super) fn of(commit: &Commit<Object>) -> Self {
        let place = commit.walked.iter().rposition(|(object, _)| object.cell);
        let place = place.and_then(|place| u8::try_from(place.saturating_add(1)).ok());
        Self {
            focus: commit.focus.cell,
            entered: place.and_then(Steps::new),
        }
    }

    /// Reads them, by one request about the committed focus's node, before anything
    /// is said of the commit, where NVDA reads them as it says each
    /// (`speech/speech.py` 797); nothing is asked when none is a cell, or when the
    /// focus has no node. The listener keeps no ancestor, so an entered one is
    /// reached by the walk that found it.
    ///
    /// What came of the time the job has for a commit's dialogs, which this is
    /// taken from.
    // TODO(port): they are said, an unchanged row or column within one table left
    // out, by the roadmap's "Table cells", which tells an ancestor's answer by its
    // identity.
    pub(super) async fn read(self, cx: &mut Cx) -> DialogTexts {
        let Self { focus, entered } = self;
        if !focus && entered.is_none() {
            return DialogTexts::NoneRead;
        }
        let Some(node) = cx.read(|core| core.focus.node()) else {
            return DialogTexts::NoneRead;
        };
        let why = match ask(cx, node.node_ref(), self).await {
            Ok(()) => return DialogTexts::Read,
            Err(why) => why,
        };
        let late = matches!(
            why,
            NotRead::Unanswered(_) | NotRead::Step(StepFailed::Failed(Failure::PastDue))
        );
        cx.log(Decision::NoCellTable(why));
        if late {
            DialogTexts::Skipped
        } else {
            DialogTexts::Read
        }
    }
}

/// The request for `cells`, about the focus's `node`.
async fn ask(cx: &mut Cx, node: &NodeRef, cells: Cells) -> Result<(), NotRead> {
    let mut plan = Plan::new();
    let focus = cells
        .focus
        .then(|| plan.add(ReadStep::<CellRead>::of(Subject::from(node))));
    let entered = cells.entered.map(|most| {
        plan.add(Ancestors::<CellRead> {
            start: Subject::from(node),
            up: UpBy::Container,
            include_start: false,
            stop: WalkStop {
                before: Vec::new(),
                at: None,
                most: Some(most),
            },
            set: PhantomData,
        })
    });
    let mut got = cx.ask(node, plan).await.map_err(NotRead::Unanswered)?;
    if let Some(focus) = focus {
        got.get(focus).map_err(NotRead::Step)?;
    }
    if let Some(entered) = entered {
        got.get(entered).map_err(NotRead::Step)?;
    }
    Ok(())
}
