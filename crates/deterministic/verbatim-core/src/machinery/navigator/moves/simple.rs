// A part of NonVisual Desktop Access (NVDA)
// Copyright (C) 2006-2026 NV Access Limited, Peter Vágner, Aleksey Sadovoy, Patrick Zajda, Babbage B.V.,
// Davy Kager, Leonard de Ruijter, Cyrille Bougot
// This file may be used under the terms of the GNU General Public License, version 2 or later, as modified by the NVDA license.
// For full terms and any additional permissions, see the NVDA license file: https://github.com/nvaccess/nvda/blob/master/copying.txt

//! NVDA's simple tree, in which a control that is there for layout is passed over for
//! those inside it, and one that cannot be seen with all that is inside it: `simpleParent`,
//! `simpleNext`, `simplePrevious`, `simpleFirstChild` and `simpleLastChild`
//! (`NVDAObjects/__init__.py` 982 to 1046).
//!
//! Each control on the way is one call of [`stepped`], and is judged before the next is
//! asked for. Where NVDA's walk calls itself, this one keeps the controls that it went
//! into in a list. It ends at [`MOST`] controls, as in a program that answers with a loop.

use verbatim_protocol::peer::walk::StepMove;
use verbatim_protocol::peer::{AppFailure, Failure, StepFailed};

use super::{Answered, Met, stepped};
use crate::features::announcement::presentation::Presentation;
use crate::machinery::control::ControlRef;
use crate::machinery::cx::Cx;
use crate::machinery::jobs::failure::GaveUp;
use crate::machinery::tracked_controls::ControlNumber;

/// The most controls that a move passes over, past which it says nothing, as NVDA's says
/// nothing past the calls that Python lets one make inside another, a thousand.
pub(crate) const MOST: usize = 1_000;

/// A control on the way, with its entry as [`Met`] has it.
#[derive(Clone)]
struct At {
    entry: Option<ControlNumber>,
    control: ControlRef,
}

/// Where a walk goes on from a control.
#[derive(Clone, Copy)]
enum From {
    /// What is inside it, then those after it.
    Inside,
    /// Those after it.
    After,
}

/// Which way a walk goes.
#[derive(Clone, Copy)]
enum Way {
    On,
    Back,
}

impl Way {
    /// The step into a control, from the end that a walk this way starts at.
    const fn inside(self) -> StepMove {
        match self {
            Self::On => StepMove::FirstChild,
            Self::Back => StepMove::LastChild,
        }
    }

    /// The step to the control beside it.
    const fn beside(self) -> StepMove {
        match self {
            Self::On => StepMove::Next,
            Self::Back => StepMove::Previous,
        }
    }
}

/// What a control met is to a walk.
enum Judged {
    /// It is there for its content: the walk's end.
    Content(Box<Met>),
    /// It is passed over, and a walk goes on so from it.
    Passed(At, From),
}

/// The control of the simple tree that a move by `step` from `from` comes to.
pub(super) async fn sought(
    cx: &mut Cx,
    (entry, control): (Option<ControlNumber>, &ControlRef),
    step: StepMove,
) -> Result<Option<Met>, GaveUp> {
    let control = control.clone();
    let from = At { entry, control };
    let mut walk = Walk { cx, left: MOST };
    match step {
        StepMove::Parent => walk.parent(from).await,
        StepMove::Next => walk.beside(from, Way::On).await,
        StepMove::Previous => walk.beside(from, Way::Back).await,
        StepMove::FirstChild => walk.inside(&from, Way::On).await,
        StepMove::LastChild => walk.inside(&from, Way::Back).await,
    }
}

struct Walk<'a> {
    cx: &'a mut Cx,
    /// How many more controls it may pass over.
    left: usize,
}

impl Walk<'_> {
    /// The control one `step` from `from`, judged. One to be passed over ends the walk where
    /// the program did not answer all that was asked about it.
    async fn step(&mut self, from: &At, step: StepMove) -> Result<Option<Judged>, GaveUp> {
        let met = stepped(self.cx, (from.entry, &from.control), step).await?;
        let Some(met) = met else {
            return Ok(None);
        };
        let from = match met.control.presentation() {
            Presentation::Content => return Ok(Some(Judged::Content(Box::new(met)))),
            Presentation::Layout => From::Inside,
            Presentation::Unavailable => From::After,
        };
        match met.answered {
            Answered::Whole => {}
            Answered::NotItsParent => {
                return Err(StepFailed::Failed(Failure::Call(AppFailure::TimedOut)).into());
            }
        }
        self.left = self.left.checked_sub(1).ok_or(GaveUp::TOO_FAR)?;
        let control = met.control.held(()).found(met.node);
        let entry = met.entry;
        Ok(Some(Judged::Passed(At { entry, control }, from)))
    }

    /// `simpleParent` (982 to 986).
    async fn parent(&mut self, mut at: At) -> Result<Option<Met>, GaveUp> {
        loop {
            match self.step(&at, StepMove::Parent).await? {
                None => return Ok(None),
                Some(Judged::Content(met)) => return Ok(Some(*met)),
                Some(Judged::Passed(parent, _)) => at = parent,
            }
        }
    }

    /// `simpleNext` and `simplePrevious` (1020 to 1024): those after it, then those after
    /// each parent that is passed over, up to one that is not (1013 to 1018).
    async fn beside(&mut self, from: At, way: Way) -> Result<Option<Met>, GaveUp> {
        let mut at = from;
        loop {
            if let Some(met) = self.on(at.clone(), From::After, way).await? {
                return Ok(Some(met));
            }
            match self.step(&at, StepMove::Parent).await? {
                None | Some(Judged::Content(_)) => return Ok(None),
                Some(Judged::Passed(parent, _)) => at = parent,
            }
        }
    }

    /// `simpleFirstChild` and `simpleLastChild` (1026 to 1046).
    async fn inside(&mut self, from: &At, way: Way) -> Result<Option<Met>, GaveUp> {
        match self.step(from, way.inside()).await? {
            None => Ok(None),
            Some(Judged::Content(met)) => Ok(Some(*met)),
            Some(Judged::Passed(child, from)) => self.on(child, from, way).await,
        }
    }

    /// `_findSimpleNext` with no parent asked (988 to 1012), from `at`, which the walk
    /// does not leave upwards.
    async fn on(&mut self, mut at: At, mut from: From, way: Way) -> Result<Option<Met>, GaveUp> {
        // Those gone into, each to be gone on from once nothing is found inside it.
        let mut into = Vec::new();
        loop {
            let met = match from {
                From::Inside => self.step(&at, way.inside()).await?,
                From::After => self.step(&at, way.beside()).await?,
            };
            (at, from) = match (met, from) {
                (Some(Judged::Content(met)), _) => return Ok(Some(*met)),
                (Some(Judged::Passed(child, next)), From::Inside) => {
                    into.push(at);
                    (child, next)
                }
                (Some(Judged::Passed(beside, next)), From::After) => (beside, next),
                (None, From::Inside) => (at, From::After),
                (None, From::After) => match into.pop() {
                    Some(above) => (above, From::After),
                    None => return Ok(None),
                },
            };
        }
    }
}
