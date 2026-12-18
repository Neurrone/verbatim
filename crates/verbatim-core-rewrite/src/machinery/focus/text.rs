// A part of NonVisual Desktop Access (NVDA)
// Copyright (C) 2006-2026 NV Access Limited, Peter Vágner, Aleksey Sadovoy, Babbage B.V., Bill Dengler,
// Julien Cochuyt, Derek Riemer, Cyrille Bougot, Leonard de Ruijter, Łukasz Golonka, Cary-rowen
// This file may be used under the terms of the GNU General Public License, version 2 or later, as modified by the NVDA license.
// For full terms and any additional permissions, see the NVDA license file: https://github.com/nvaccess/nvda/blob/master/copying.txt

//! What the committed focus's text says after its properties, read by the
//! text steps on its node, as NVDA's `getObjectSpeech` reads it
//! (`speech/speech.py` 905 to 923): its selection when one is made, else
//! its caret's line, else, with no caret, its first line.

use verbatim_model::TextUnit;
use verbatim_protocol::peer::StepFailed;
use verbatim_protocol::peer::TextNodeRef;
use verbatim_protocol::peer::batch::{Point, PointOf, Subject};
use verbatim_protocol::peer::step::{Caret, ReadRange, ReadText};

use super::record::FocusNode;
use crate::machinery::cx::Cx;
use crate::machinery::failure::GaveUp;
use crate::machinery::reducer::Decision;

/// What a focus's text says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FocusText {
    /// The selected text: `makeTextInfo(POSITION_SELECTION)` not collapsed.
    Selected(String),
    /// The line at the caret, or the first line when the text has no
    /// caret: `POSITION_SELECTION`, else `POSITION_FIRST`, expanded to its
    /// line.
    Line(String),
}

impl Cx {
    /// What the text of `focus` says, in one request of three unconditioned
    /// steps, so that a UI Automation text reads it in one remote program:
    /// the caret, the selection's text and the caret's line, of which the
    /// caret's answer chooses one. A text with no caret is asked its first
    /// line after. None for a node with no text a step reads, or a step
    /// that failed, as a property's failed read says nothing.
    ///
    /// # Errors
    ///
    /// The request's, which has no answer.
    pub(crate) async fn focus_text(
        &mut self,
        focus: &FocusNode,
    ) -> Result<Option<FocusText>, GaveUp> {
        let mut plan = focus.plan();
        let Ok(caret) = plan.about_text(|subject| Caret {
            subject,
            char_offset: false,
        }) else {
            return Ok(None);
        };
        let (start, end) = (
            plan.point(&caret, PointOf::SelectionStart)?,
            plan.point(&caret, PointOf::SelectionEnd)?,
        );
        let at = plan.point(&caret, PointOf::Caret)?;
        let selected = plan.about_text(|subject| ReadRange {
            subject,
            start,
            end,
            through: None,
            trim: false,
        })?;
        let line = plan.about_text(|subject| line_at(subject, at))?;
        let mut got = self.ask_focus(plan).await?;
        let caret = match got.get(caret) {
            Ok(caret) => caret,
            // An empty selection array: NVDA's `POSITION_SELECTION` raises,
            // and its `POSITION_FIRST` is read (910 to 916).
            Err(StepFailed::NotThere) => return self.first_line(focus).await,
            Err(StepFailed::Failed(_) | StepFailed::Refused(_)) => return Ok(None),
        };
        if caret.selection.is_none() {
            let line = got.get(line).ok();
            return Ok(line.map(|line| FocusText::Line(line.chunks.into_last().text)));
        }
        let Ok(selected) = got.get(selected) else {
            return Ok(None);
        };
        if selected.truncated {
            // NVDA reads the selection whole; its count, said from 512
            // characters, is of the part read (`docs/parity/focus-announcement.md`,
            // "A selection past a megabyte").
            let characters = selected.text.chars().count();
            self.log(Decision::FocusSelectionCut { characters });
        }
        Ok(Some(FocusText::Selected(selected.text)))
    }

    /// The first line of the text of `focus`.
    async fn first_line(&mut self, focus: &FocusNode) -> Result<Option<FocusText>, GaveUp> {
        let mut plan = focus.plan();
        let Ok(line) = plan.about_text(|subject| line_at(subject, Point::Start)) else {
            return Ok(None);
        };
        let mut got = self.ask_focus(plan).await?;
        let line = got.get(line).ok();
        Ok(line.map(|line| FocusText::Line(line.chunks.into_last().text)))
    }
}

/// The line of `subject`'s text at `at`.
const fn line_at(subject: Subject<TextNodeRef>, at: Point) -> ReadText {
    ReadText {
        subject,
        at,
        unit: TextUnit::Line,
        movement: None,
        count: 1,
        details: verbatim_model::TextDetails::NONE,
        whole: false,
        trim: false,
        char_offset: false,
    }
}
