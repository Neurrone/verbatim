// A part of NonVisual Desktop Access (NVDA)
// Copyright (C) 2006-2026 NV Access Limited, Peter Vágner, Aleksey Sadovoy, Babbage B.V., Bill Dengler,
// Julien Cochuyt, Derek Riemer, Cyrille Bougot, Leonard de Ruijter, Łukasz Golonka, Cary-rowen
// This file may be used under the terms of the GNU General Public License, version 2 or later, as modified by the NVDA license.
// For full terms and any additional permissions, see the NVDA license file: https://github.com/nvaccess/nvda/blob/master/copying.txt

//! What became selected and unselected in the focused text, told at its caret
//! event: `EditableTextWithAutoSelectDetection.event_caret`
//! (`NVDAObjects/behaviors.py` 346 to 349), a classic edit control's own
//! (`NVDAObjects/window/edit.py` 1068 to 1081), and `speakSelectionChange`
//! (`speech/speech.py` 1333 to 1417).

use verbatim_model::{
    Message, NewSelection, Phrase, SelectedText, SelectionChange, SelectionDifference,
    SelectionText,
};
use verbatim_protocol::peer::batch::Before;
use verbatim_protocol::peer::step::CompareSelection;
use verbatim_protocol::peer::{Baseline, CoreRef};

use crate::features::announcement::focus_text::selection_message;
use crate::machinery::commands_and_events::event_data::{Caret, On, ValueChange};
use crate::machinery::commands_and_events::events::{Ended, Verdict};
use crate::machinery::commands_and_events::msaa_events::Drain;
use crate::machinery::commands_and_events::speech::Span;
use crate::machinery::cx::Cx;
use crate::machinery::focus::FocusNode;
use crate::machinery::jobs::failure::GaveUp;
use crate::machinery::jobs::queue::Jobs;

/// `event_caret`: reads the selection of the focused text, with what it gained
/// and lost since the last one read, and tells it.
///
/// # Errors
///
/// The read's, which has no answer: nothing is said, and the selection held
/// stays (`editableText.py` 433 to 438).
pub async fn caret(cx: &mut Cx, on: &On, _caret: &Caret) -> Result<Verdict, Ended> {
    let On::Focus(focus) = on else {
        return Ok(Verdict::Pass);
    };
    let Some(node) = focus.node() else {
        return Ok(Verdict::Pass);
    };
    if cx.queued(Jobs::focus_waits) {
        return Ok(Verdict::Pass);
    }
    let held = cx.selection(&node, |last, beside| {
        (last.before(), last.text_known_changed(beside))
    });
    let Some((before, text_changed)) = held else {
        return Ok(Verdict::Pass);
    };
    let Some((mut now, mut difference)) = read(cx, &node, before.clone(), false).await? else {
        return Ok(Verdict::Pass);
    };
    let mut text_waits = false;
    if let Some(SelectionDifference::Changed { now: whole, .. }) = &difference
        && let Some(text_changed) = text_changed
    {
        // `processPendingEvents` (1075), then its tests of what waits (1076 to
        // 1080). A desktop switch, which the drain puts ahead, waits as a focus.
        cx.drain(Drain::Only).await;
        if cx.queued(Jobs::focus_waits) {
            return Ok(Verdict::Pass);
        }
        text_waits = cx.event_waits::<ValueChange>(Some(on));
        // The whole selection, whose characters take long to count in a long
        // one, is asked for only once general words will name it.
        if *whole == NewSelection::NotAsked && (text_changed || text_waits) {
            let Some(again) = read(cx, &node, before, true).await? else {
                return Ok(Verdict::Pass);
            };
            (now, difference) = again;
        }
    }
    let changed = matches!(difference, Some(SelectionDifference::Changed { .. }));
    let text_changed = cx.selection(&node, |last, beside| {
        last.read(now, changed.then_some(beside))
    });
    if let (Some(text_changed), Some(SelectionDifference::Changed { parts, now, .. })) =
        (text_changed, difference)
    {
        for span in spoken(&parts, now, text_changed || text_waits) {
            cx.say([span]);
        }
    }
    Ok(Verdict::Pass)
}

/// Reads the selection of the focus `node`, and how it differs from `before`,
/// with the text of the whole of it if `whole`. None for a selection that
/// cannot be read.
///
/// # Errors
///
/// The read's, which has no answer.
async fn read(
    cx: &mut Cx,
    node: &FocusNode,
    before: Option<Before>,
    whole: bool,
) -> Result<Option<(CoreRef<Baseline>, Option<SelectionDifference>)>, Ended> {
    let mut plan = node.plan();
    let Ok(now) = plan.caret() else {
        return Ok(None);
    };
    let after = plan.place(&now)?;
    let difference = match before {
        Some(before) => Some(plan.about_text(|subject| CompareSelection {
            subject,
            before,
            after,
            whole,
        })?),
        None => None,
    };
    let mut got = cx.ask_node(plan).await?;
    cx.saw_later_keys();
    let Ok(now) = got.get(now) else {
        return Ok(None);
    };
    let difference = difference.and_then(|difference| got.get(difference).ok());
    Ok(Some((now.held, difference)))
}

/// Reads the selection of the focus `on` and holds it, so that its next change
/// is told: `initAutoSelectDetection` (`editableText.py` 417 to 427).
///
/// # Errors
///
/// The read's, which has no answer: nothing is held.
pub(crate) async fn hold(cx: &mut Cx, on: &FocusNode) -> Result<(), GaveUp> {
    let mut plan = on.plan();
    let now = plan.caret()?;
    let now = cx.ask_node(plan).await?.get(now)?;
    // With none held before, there is no change to word.
    cx.selection(on, |last, _| last.read(now.held, None));
    Ok(())
}

/// One changed part, or the whole selection, as it is said: a lone character is
/// spelled, by its name or raised when it is a capital, as NVDA's
/// `speakSelectionChange` does (1391 to 1415), one by grapheme cluster
/// (`docs/parity/text.md`, "Selecting with Shift"). The text of a focus is not
/// (`speakPreselectedText`, 1268).
fn named(text: &SelectedText) -> SelectionText {
    if text.characters == 1 {
        SelectionText::Character(text.text.clone())
    } else {
        selection_message(&text.text, text.characters)
    }
}

/// The words of a change, each its own utterance (1391 to 1417): what became
/// selected and unselected, or in `general` words, when the text changed too,
/// the whole new selection, NVDA's `generalize`.
fn spoken(parts: &[SelectionChange], now: NewSelection, general: bool) -> Vec<Span> {
    let phrase =
        |of: fn(SelectionText) -> Phrase, text: &SelectedText| Span::phrase(of(named(text)));
    let whole = match (general, now) {
        (true, NewSelection::Nothing) => None,
        (true, NewSelection::Text(text)) => Some(text),
        // General words are a classic edit's, whose whole selection is asked
        // for them.
        (false, _) | (true, NewSelection::NotAsked) => {
            let part = |part: &SelectionChange| {
                let of = if part.selected {
                    Phrase::Selected
                } else {
                    Phrase::Unselected
                };
                phrase(of, &part.text)
            };
            return parts.iter().map(part).collect();
        }
    };
    let any = |selected| parts.iter().any(|part| part.selected == selected);
    let gained = whole
        .as_ref()
        .filter(|_| any(true))
        .map(|text| phrase(Phrase::Selected, text));
    let lost = any(false).then(|| match &whole {
        Some(text) => phrase(Phrase::SelectedInstead, text),
        None => Span::message(Message::SelectionRemoved),
    });
    gained.into_iter().chain(lost).collect()
}
