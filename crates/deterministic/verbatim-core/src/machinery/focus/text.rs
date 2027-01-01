// A part of NonVisual Desktop Access (NVDA)
// Copyright (C) 2006-2026 NV Access Limited, Peter Vágner, Aleksey Sadovoy, Babbage B.V., Bill Dengler,
// Julien Cochuyt, Derek Riemer, Cyrille Bougot, Leonard de Ruijter, Łukasz Golonka, Cary-rowen
// This file may be used under the terms of the GNU General Public License, version 2 or later, as modified by the NVDA license.
// For full terms and any additional permissions, see the NVDA license file: https://github.com/nvaccess/nvda/blob/master/copying.txt

//! What a control's text says after its properties, the focus's or the navigator's, read by
//! the text steps on its node, as NVDA's `getObjectSpeech` reads it
//! (`speech/speech.py` 905 to 923): its selection when one is made, else
//! its caret's line, else, with no caret, its first line.

use verbatim_model::TextUnit;
use verbatim_protocol::peer::batch::{Point, PointOf};
use verbatim_protocol::peer::step::ReadRange;
use verbatim_protocol::peer::{Baseline, CoreRef, NotRead, StepFailed};

use super::record::{FocusNode, LastSelection};
use crate::core::Core;
use crate::machinery::control::ControlRef;
use crate::machinery::cx::Cx;
use crate::machinery::jobs::failure::GaveUp;
use crate::machinery::settings_apps_and_rules::settings::ReportFormats;

/// What a control's text says.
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
    /// What the text of `focus` says ([`Self::text_said`]). From now on a caret event
    /// tells what its selection gained and lost.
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
            shared.core.holders.change(|all| {
                if let Some(watched) = all.focus.watched(focus) {
                    watched.selection = Some(LastSelection::STARTED);
                }
            });
        });
        let (says, selection) = self.text_said(focus.control()).await?;
        // What the first change of the selection is told by (`editableText.py`
        // 411 to 418), at no call more.
        if let Some(selection) = selection {
            self.selection(focus, |last, _| last.read(selection, None));
        }
        Ok(says)
    }

    /// What the text of `control` says ([`Self::text_said`]), which begins nothing: NVDA
    /// detects a selection's change from `event_gainFocus` alone.
    ///
    /// # Errors
    ///
    /// The request's, which has no answer.
    pub(crate) async fn object_text(
        &mut self,
        control: &ControlRef,
    ) -> Result<Option<FocusText>, GaveUp> {
        Ok(self.text_said(control).await?.0)
    }

    /// What the text of `control` says, in one request of three unconditioned
    /// steps, so that a UI Automation text reads it in one remote program:
    /// the caret, the selection's text and the caret's line, of which the
    /// caret's answer chooses one. A text with no caret is asked its first
    /// line after. None for a node with no text a step reads, or a step
    /// that failed, as a property's failed read says nothing. Beside it the selection
    /// read, `None` where the caret was not.
    async fn text_said(
        &mut self,
        control: &ControlRef,
    ) -> Result<(Option<FocusText>, Option<CoreRef<Baseline>>), GaveUp> {
        let formats = self.read(Core::setting::<ReportFormats>);
        let mut plan = control.plan();
        let Ok(caret) = plan.caret() else {
            return Ok((None, None));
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
        let mut got = self.ask_node(plan).await?;
        let caret = match got.get(caret) {
            Ok(caret) => caret,
            // An empty selection array: NVDA's `POSITION_SELECTION` raises,
            // and its `POSITION_FIRST` is read (910 to 916).
            Err(StepFailed::NotThere) => return Ok((self.first_line(control).await?, None)),
            Err(StepFailed::Failed(_) | StepFailed::Refused(_)) => return Ok((None, None)),
        };
        let says = if caret.selection.is_none() {
            let line = line.of(&mut got).ok();
            line.map(|line| FocusText::Line(line.text))
        } else {
            let selected = got.get(selected).ok();
            selected.map(|selected| FocusText::Selected {
                text: selected.text,
                characters: selected.characters,
            })
        };
        Ok((says, Some(caret.held)))
    }

    /// The first line of the text of `control`.
    async fn first_line(&mut self, control: &ControlRef) -> Result<Option<FocusText>, GaveUp> {
        let line = self.one_text(control.plan(), Point::Start, TextUnit::Line);
        match line.await {
            Ok(line) => Ok(Some(FocusText::Line(line.text))),
            Err(NotRead::Step(_)) => Ok(None),
            Err(NotRead::Unanswered(why)) => Err(why.into()),
        }
    }
}
