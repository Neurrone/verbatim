//! An edit field's commands: NVDA's `EditableText` caret scripts, which send
//! the key, wait for the caret to move and speak the unit it moved by
//! (`editableText.py` 165 to 192 and 267 to 276, its gestures 388 to 403).

pub mod selection;

use verbatim_input::KeyUse;
use verbatim_model::{Message, TextUnit};
use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::batch::{EffectTest, PointOf};
#[cfg(test)]
use verbatim_settings::nvda::{Against, Nvda};
use verbatim_text::one_character;

use super::CommandName;
use super::announcement::focus_text::is_blank;
use crate::core::Core;
use crate::machinery::caret::{CaretAt, CaretStart, Silent, has_caret_moved, read_caret};
use crate::machinery::commands::{Command, Flags, OnFocus, Pressed, SayAllMode, Scope};
use crate::machinery::cx::Cx;
use crate::machinery::events::{Because, Ended, Verdict};
use crate::machinery::failure::GaveUp;
use crate::machinery::focus::{CaretFocus, FocusNode, LastSelection, Review};
use crate::machinery::queue::{Entry, Jobs, Running};
use crate::machinery::settings::{
    AllowSkimReadingInSayAll, DelayedCharacterDescriptions, FollowCaret,
};
use crate::machinery::speech::Span;
use crate::machinery::started::StartedPlace;
use crate::machinery::what::{On, ValueChange};
use crate::objects::behaviours::Is;

/// An edit field's scripts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Script {
    /// `caret_moveByLine`.
    MoveByLine,
    /// `caret_moveByCharacter`.
    MoveByCharacter,
    /// `caret_moveByWord`.
    MoveByWord,
    /// A key that selects, in a focus whose node is looked for: Verbatim's
    /// own.
    Select,
}

#[cfg(test)]
impl Script {
    /// NVDA's keys it is checked against.
    pub(crate) const fn nvda(self) -> Against {
        Against::Nvda(Nvda::same(match self {
            Self::MoveByLine => "EditableText.script_caret_moveByLine",
            Self::MoveByCharacter => "EditableText.script_caret_moveByCharacter",
            Self::MoveByWord => "EditableText.script_caret_moveByWord",
            // NVDA binds these from a list of the class's own.
            Self::Select => "EditableTextWithoutAutoSelectDetection",
        }))
    }
}

/// An edit field's commands, which move the caret.
// TODO(port): paragraphs and sentences (`_caretMoveBySentenceHelper`,
// 278 to 291 and 377 to 385), deleting (323 to 349) and a new line (208).
pub const COMMANDS: &[Command] = &[
    Command::new(
        CommandName::EditableText(Script::MoveByLine),
        Scope::Focus(Is::EditableText, |focus, press| {
            caret_job(focus, press, TextUnit::Line)
        }),
        (
            &[
                "kb:uparrow",
                "kb:downarrow",
                "kb:pageup",
                "kb:pagedown",
                "kb:control+home",
                "kb:control+end",
            ],
            KeyUse::Held,
        ),
        Flags::DEFAULT.resumes_say_all(SayAllMode::Caret),
    ),
    Command::new(
        CommandName::EditableText(Script::MoveByCharacter),
        Scope::Focus(Is::EditableText, |focus, press| {
            caret_job(focus, press, TextUnit::Character)
        }),
        (
            &["kb:leftarrow", "kb:rightarrow", "kb:home", "kb:end"],
            KeyUse::Held,
        ),
        Flags::DEFAULT,
    ),
    Command::new(
        CommandName::EditableText(Script::MoveByWord),
        Scope::Focus(Is::EditableText, |focus, press| {
            caret_job(focus, press, TextUnit::Word)
        }),
        (
            &["kb:control+leftarrow", "kb:control+rightarrow"],
            KeyUse::Held,
        ),
        Flags::DEFAULT,
    ),
    // The hook passes these at once, and in any other focus they are no
    // command.
    Command::new(
        CommandName::EditableText(Script::Select),
        Scope::Focus(Is::EditableText, select_job),
        (
            &[
                "kb:leftarrow+shift",
                "kb:rightarrow+shift",
                "kb:control+leftarrow+shift",
                "kb:control+rightarrow+shift",
                "kb:shift+uparrow",
                "kb:downarrow+shift",
                "kb:control+shift+uparrow",
                "kb:control+downarrow+shift",
                "kb:home+shift",
                "kb:end+shift",
                "kb:pageup+shift",
                "kb:pagedown+shift",
                "kb:control+home+shift",
                "kb:control+end+shift",
                "kb:a+control",
            ],
            KeyUse::Observed,
        ),
        Flags::DEFAULT,
    ),
];

/// An edit field's job: a caret key's or a selecting key's, bound at the press
/// to the focus then.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct Job {
    on: CaretFocus,
    does: Does,
    #[serde(with = "crate::machinery::saved::held")]
    press: Pressed,
}

/// What an edit field's key does.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
enum Does {
    /// It moves the caret by this unit.
    MovesBy(TextUnit),
    /// It selects.
    Selects,
}

impl Job {
    /// The caret job of `press` moving by `unit` in the focus `on`, for a
    /// test that stamps the press itself.
    #[cfg(test)]
    pub(crate) fn of(on: &FocusNode, unit: TextUnit, press: Pressed) -> Self {
        Self {
            on: CaretFocus::found(on),
            does: Does::MovesBy(unit),
            press,
        }
    }

    /// The press it was bound to.
    pub(crate) const fn pressed(&self) -> &Pressed {
        &self.press
    }
}

impl From<Job> for super::Job {
    fn from(job: Job) -> Self {
        Self::EditableText(job)
    }
}

impl Entry for Job {
    fn name(&self) -> &'static str {
        "caret"
    }

    fn about(&self) -> (Option<EventKind>, StartedPlace) {
        (None, self.on.started_place())
    }

    fn run(self, cx: Cx) -> Running {
        let Self { on, does, press } = self;
        match does {
            Does::MovesBy(unit) => Box::pin(caret(cx, (on, unit, press))),
            Does::Selects => Box::pin(select(cx, on)),
        }
    }
}

/// The job of a caret key moving by `unit` in the focus, which can be asked
/// only while its node is found or looked for; otherwise the key is not the
/// edit field's.
fn caret_job(focus: &OnFocus<'_>, press: Pressed, unit: TextUnit) -> Option<super::Job> {
    let on = focus.focus().caret_focus()?;
    let does = Does::MovesBy(unit);
    Some(Job { on, does, press }.into())
}

/// The job of a key that selects, only while the focus's node is looked for:
/// once it is held, the selection is told by its caret events.
fn select_job(focus: &OnFocus<'_>, press: Pressed) -> Option<super::Job> {
    let on = focus.focus().caret_focus()?;
    let does = Does::Selects;
    on.is_sought().then(|| Job { on, does, press }.into())
}

/// Finds the node of the focus `on`, whose program stopped answering, once it
/// answers, and holds its selection, so that the next change of it is told.
/// The key has gone already, so its own change is not known.
async fn select(mut cx: Cx, on: CaretFocus) -> Result<(), GaveUp> {
    // A key before this one found it, and its caret events tell this change.
    if cx.read(|core| core.focus.node()).is_some() {
        return Ok(());
    }
    match cx.caret_node(on).await? {
        Some(on) => selection::hold(&mut cx, &on).await,
        None => Ok(()),
    }
}

/// `_caretMovementScriptHelper` (181 to 192): reads the caret, sends the key
/// and waits for the caret to move, then `_caretScriptPostMovedHelper` (165
/// to 179) speaks the unit at the caret.
async fn caret(
    mut cx: Cx,
    (on, unit, press): (CaretFocus, TextUnit, Pressed),
) -> Result<(), GaveUp> {
    // With no node there is nothing to read, and the key goes as the job ends.
    let Some(on) = cx.caret_node(on).await? else {
        return Ok(());
    };
    let mut start = on.plan();
    let from = start.caret()?;
    let at = start.point(&from, PointOf::Caret)?;
    let line = start.unit(at, TextUnit::Line)?;
    // A caret that cannot be read: the key goes as the job ends (182 to 185).
    let mut got = cx.ask_node(start).await?;
    let (from, lines) = (got.get(from)?, got.get(line)?);
    let line = lines.chunks.into_last();
    let start = CaretStart::new(
        from.held,
        line.text,
        line.offset,
        EffectTest {
            unit: false,
            line: false,
        },
    );
    cx.send_caret_key()?;
    // TODO(port): the multiplier and events of the controls that change
    // them (`winConsoleUIA.py` 374 to 376; `NVDAObjects/behaviors.py` 527 to
    // 530), and the word of the deleting keys, which no edit field here has.
    let waited = match has_caret_moved(&mut cx, &on, &start, (1, true)).await {
        Ok(waited) => waited,
        Err(Silent::GaveUp(why)) => return Err(why),
        Err(Silent::DesktopSwitch) => return Ok(()),
    };
    // TODO(port): `caretMovementFailed` (`editableText.py` 190 to 191), which
    // every edit field fires (`NVDAObjects/behaviors.py` 245) and only
    // browse mode handles (`browseMode.py` 2017), not built.
    let _ = waited.moved();
    post_moved(&mut cx, &on, (unit, &press), waited.at()).await
}

/// `_caretScriptPostMovedHelper` (165 to 179): says `unit` at `at`, or at
/// the caret read now when the wait found none, unless a command waits.
async fn post_moved(
    cx: &mut Cx,
    on: &FocusNode,
    (unit, press): (TextUnit, &Pressed),
    at: Option<CaretAt>,
) -> Result<(), GaveUp> {
    if cx.queued(Jobs::command_waits) {
        return Ok(());
    }
    let at = match at {
        Some(at) => at,
        None => match read_caret(cx, on).await? {
            Some(at) => at,
            None => return Ok(()),
        },
    };
    // TODO(port): forgetting the typed word (174).
    // `review.handleCaretMove` (175; `review.py` 159 to 176): while the
    // review cursor follows the caret, the focus's review position goes, and
    // the next review press makes it from the caret. A focus committed since
    // is not the navigator this followed, and is left.
    if cx.read(Core::setting::<FollowCaret>) {
        cx.review_to(on, Review::Unset);
    }
    let skim = cx.read(Core::setting::<AllowSkimReadingInSayAll>);
    if press.will_say_all_resume(skim) {
        return Ok(());
    }
    let chunk = cx.one_text(on, at.point(), unit).await?;
    cx.say([spoken(&chunk.text, unit)]);
    // `_getTextInfoSpeech_considerSpelling` (`speech/speech.py` 1965 to 1994).
    // It waits behind the character, on the same trace and key, so the pause
    // begins as the character ends and what cuts one cuts both.
    if unit == TextUnit::Character
        && cx.read(Core::setting::<DelayedCharacterDescriptions>)
        && let Some(one) = spelt(&chunk.text, unit)
    {
        cx.say([Span::delayed_description(one)]);
    }
    Ok(())
}

/// `event_valueChange`: an edit field's value change says nothing, the
/// default after it skipped, as NVDA's UIA control with a text pattern
/// ignores it (`NVDAObjects/UIA/__init__.py` 2511 to 2514) and its MSAA
/// `EditableTextWithAutoSelectDetection` does (`NVDAObjects/IAccessible/__init__.py`
/// 2019 to 2023), which takes it as a change of the text.
// TODO(port): a UI Automation control with a text pattern whose text is not
// navigable, which is not an edit field.
#[expect(clippy::missing_errors_doc, reason = "it never fails")]
pub async fn value_change(cx: &mut Cx, on: &On, _change: &ValueChange) -> Result<Verdict, Ended> {
    if let On::Focus(focus) = on {
        // UI Automation's never counts, as NVDA hears a change of the text only
        // from the controls that are not [`Is::SelectionDetected`]
        // (`UIAHandler/__init__.py` 778 to 799).
        cx.selection(&focus.at(), LastSelection::text_changed);
    }
    Ok(Verdict::stop(Because::Overridden(Is::EditableText)))
}

/// How a unit of text is spoken (`speech/speech.py` 1755 to 1762, and
/// `isBlank`): a character or a word of one character is spelt, however many
/// code points it is written as, and blank text is "blank".
// TODO(port): `speakTextInfo`'s formatting and its other units.
fn spoken(text: &str, unit: TextUnit) -> Span {
    if let Some(one) = spelt(text, unit) {
        Span::character(one)
    } else if is_blank(text) {
        Span::message(Message::Blank)
    } else {
        Span::text(text)
    }
}

/// The one character that `text` is, where `unit` has it spelt.
fn spelt(text: &str, unit: TextUnit) -> Option<char> {
    let one = if text.trim().is_empty() {
        text
    } else {
        text.trim()
    };
    let spells = matches!(unit, TextUnit::Character | TextUnit::Word);
    one_character(one).filter(|_| spells)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A letter written as two code points is spelt as the one it is, and a
    /// letter with an accent Unicode has no single one for is text, as NVDA's
    /// test on the normalized text has it.
    #[test]
    fn a_letter_of_two_code_points_is_spelt_as_one_character() {
        for unit in [TextUnit::Character, TextUnit::Word] {
            assert_eq!(spoken("E\u{301}", unit), Span::character('\u{C9}'));
            assert_eq!(spoken("e\u{301} ", unit), Span::character('\u{E9}'));
            assert_eq!(spoken("x\u{302}", unit), Span::text("x\u{302}"));
        }
        let line = spoken("E\u{301}", TextUnit::Line);
        assert_eq!(line, Span::text("E\u{301}"));
    }
}
