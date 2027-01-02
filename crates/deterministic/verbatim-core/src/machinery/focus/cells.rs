//! What a commit reads of what holds its focus: how many are selected there, and of
//! the table that the focus, or an ancestor it enters, is a cell of: the table, and the texts of the cell's headers. The listener,
//! which reads the focus, runs no remote program, and each header costs it one
//! to four calls, so a cell with four headers each way would be said 2 to 5 ms
//! later (the matrix's `a_cells_headers_cost_its_focus`). The outpost reads all
//! of them by one program (Claude, 2026-12-25).

use std::marker::PhantomData;

use verbatim_protocol::peer::batch::Subject;
use verbatim_protocol::peer::plan::Plan;
use verbatim_protocol::peer::step::{Ancestors, Read as ReadStep};
use verbatim_protocol::peer::walk::{Steps, UpBy, WalkStop};
use verbatim_protocol::peer::{NodeRef, NotRead};

use super::commit::Commit;
use super::gaining::DialogTexts;
use crate::features::{CellRead, SelectionRead};
use crate::machinery::control::ControlRef;
use crate::machinery::cx::Cx;
use crate::machinery::jobs::failure::OrEmpty as _;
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
    pub(super) fn of(commit: &Commit) -> Self {
        let place = commit.walked.iter().rposition(|(control, _)| control.cell);
        let place = place.and_then(|place| u8::try_from(place.saturating_add(1)).ok());
        Self {
            focus: commit.focus.control().cell,
            entered: place.and_then(Steps::new),
        }
    }

    /// Those entered above the focus alone, where nothing is said of the focus.
    pub(super) const fn above_focus(self) -> Self {
        Self {
            focus: false,
            entered: self.entered,
        }
    }

    /// Reads them, and when `counted` how many are selected beside the focus, by one
    /// request about the committed focus's node, before anything is said of the
    /// commit, where NVDA reads them as it says each (`speech/speech.py` 797 to 816);
    /// nothing is asked when none is a cell and it is not `counted`, or when the
    /// focus has no node. The listener keeps no ancestor, so an entered one is
    /// reached by the walk that found it.
    ///
    /// What came of the time the job has for a commit's dialogs, which this is
    /// taken from, and whether the focus is the only one selected: not when its container
    /// could not be read, as in NVDA, nor when the count could not be, for which NVDA says
    /// nothing of the focus.
    // TODO(port): the tables are said, an unchanged row or column within one table
    // left out, by the roadmap's "Table cells", which tells an ancestor's answer by
    // its identity.
    pub(super) async fn read(self, cx: &mut Cx, counted: bool) -> (DialogTexts, bool) {
        let Some(node) = cx.read(|core| core.focus().node()) else {
            return (DialogTexts::NoneRead, false);
        };
        let counted = counted && can_be_counted(node.control().node());
        let cells = self.focus || self.entered.is_some();
        if !cells && !counted {
            return (DialogTexts::NoneRead, false);
        }
        let (table, alone) = ask(cx, node.control().node(), self, counted).await;
        let mut texts = DialogTexts::Read;
        let whys = [
            table.err().map(|why| (why, Decision::NoCellTable(why))),
            alone.err().map(|why| (why, Decision::NoSelectedCount(why))),
        ];
        for (why, decision) in whys.into_iter().flatten() {
            if matches!(why, NotRead::Unanswered(_)) {
                texts = DialogTexts::Skipped;
            }
            cx.log(decision);
        }
        (texts, alone.unwrap_or(false))
    }
}

impl Cx {
    /// Whether `control`, which is selected, is the only one in its container that is: not
    /// where the count could not be read, which is logged.
    pub(crate) async fn is_alone_selected(&mut self, control: &ControlRef) -> bool {
        if !can_be_counted(control.node()) {
            return false;
        }
        let none = Cells {
            focus: false,
            entered: None,
        };
        let (_, alone) = ask(self, control.node(), none, true).await;
        alone.unwrap_or_else(|why| {
            self.log(Decision::NoSelectedCount(why));
            false
        })
    }
}

/// Whether how many are selected in the control's container can be asked.
// TODO(port): an MSAA object's, with IAccessible2's tables ("Table cells"): its selection
// container is its IAccessible2 table alone (`NVDAObjects/IAccessible/__init__.py` 1656
// to 1659).
const fn can_be_counted(node: &NodeRef) -> bool {
    match node {
        NodeRef::Uia(_) => true,
        NodeRef::Msaa(_) | NodeRef::Window(_) => false,
    }
}

/// The request for `cells`, and for the count when it is `counted`, about the
/// control of `node`: whether the cells' tables were read, and whether the focus is
/// the only one selected.
async fn ask(
    cx: &mut Cx,
    node: &NodeRef,
    cells: Cells,
    counted: bool,
) -> (Result<(), NotRead>, Result<bool, NotRead>) {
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
    let count = counted.then(|| plan.add(ReadStep::<SelectionRead>::of(Subject::from(node))));
    let mut got = match cx.ask(node, plan).await {
        Ok(got) => got,
        // One request, one reason: a cell's, where there is one.
        Err(why) if focus.is_some() || entered.is_some() => {
            return (Err(NotRead::Unanswered(why)), Ok(false));
        }
        Err(why) => return (Ok(()), Err(NotRead::Unanswered(why))),
    };
    let focus = focus.map_or(Ok(()), |step| got.get(step).map(drop));
    let entered = entered.map_or(Ok(()), |step| got.get(step).map(drop));
    let alone = count.map_or(Ok(false), |step| {
        got.get(step)
            .map(|read| read.selected().or_empty() == Some(&1))
    });
    (
        focus.and(entered).map_err(NotRead::Step),
        alone.map_err(NotRead::Step),
    )
}
