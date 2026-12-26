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
use verbatim_protocol::peer::batch::{Point, PointOf};
use verbatim_protocol::peer::step::{Caret, ReadRange};

use super::record::{FocusNode, LastSelection};
use crate::core::Core;
use crate::machinery::cx::Cx;
use crate::machinery::failure::GaveUp;
use crate::machinery::settings::ReportFormats;

/// What a focus's text says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FocusText {
    /// The selected text: `makeTextInfo(POSITION_SELECTION)` not collapsed,
    /// its text as the range step cut it, and how many characters the
    /// whole selection holds, whose count is said from 512.
    Selected {
        /// The text, cut past [`verbatim_model::MAX_RANGE_BYTES`].
        text: String,
        /// The whole selection's characters (grapheme clusters).
        characters: u32,
    },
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
    /// that failed, as a property's failed read says nothing. From now on a
    /// caret event tells what its selection gained and lost.
    ///
    /// # Errors
    ///
    /// The request's, which has no answer.
    pub(crate) async fn focus_text(
        &mut self,
        focus: &FocusNode,
    ) -> Result<Option<FocusText>, GaveUp> {
        // `initAutoSelectDetection` (`editableText.py` 406 to 427).
        self.with(true, |shared| {
            if let Some(selection) = shared.core.focus.selection(focus) {
                *selection = Some(LastSelection::STARTED);
            }
        });
        let formats = self.read(Core::setting::<ReportFormats>);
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
        let line = plan.spoken_text(at, TextUnit::Line, formats)?;
        let mut got = self.ask_focus(plan).await?;
        let caret = match got.get(caret) {
            Ok(caret) => caret,
            // An empty selection array: NVDA's `POSITION_SELECTION` raises,
            // and its `POSITION_FIRST` is read (910 to 916).
            Err(StepFailed::NotThere) => return self.first_line(focus).await,
            Err(StepFailed::Failed(_) | StepFailed::Refused(_)) => return Ok(None),
        };
        // What the first change of the selection is told by (`editableText.py`
        // 411 to 418), at no call more.
        let empty = caret.selection.is_none();
        self.selection(focus, |last, _| last.read(caret.held, None));
        if empty {
            return Ok(line
                .of(&mut got)
                .ok()
                .map(|line| FocusText::Line(line.text)));
        }
        let Ok(selected) = got.get(selected) else {
            return Ok(None);
        };
        Ok(Some(FocusText::Selected {
            text: selected.text,
            characters: selected.characters,
        }))
    }

    /// The first line of the text of `focus`.
    async fn first_line(&mut self, focus: &FocusNode) -> Result<Option<FocusText>, GaveUp> {
        let formats = self.read(Core::setting::<ReportFormats>);
        let mut plan = focus.plan();
        let Ok(line) = plan.spoken_text(Point::Start, TextUnit::Line, formats) else {
            return Ok(None);
        };
        let mut got = self.ask_focus(plan).await?;
        Ok(line
            .of(&mut got)
            .ok()
            .map(|line| FocusText::Line(line.text)))
    }
}
