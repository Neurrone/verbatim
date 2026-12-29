//! The text and SSML Verbatim's synthesizers are given: one escape and one
//! writer, each driver passing how it gives a pitch change.
//!
//! U+0001 is deleted from all text, as NVDA's eSpeak NG driver deletes it
//! (`nvda/source/synthDrivers/espeak.py` 104 to 113, `_processText`):
//! eSpeak NG reads U+0001 as the start of an embedded command, so text
//! such as a window title holding it followed by a V would switch the
//! voice mid-utterance.

use std::borrow::Cow;
use std::fmt::Write as _;

use crate::driver::SpeechItem;

/// The character eSpeak NG starts an embedded command with.
const EMBEDDED: char = '\u{1}';

/// `text` with U+0001 deleted, for text given to a synthesizer as it is.
#[must_use]
pub fn strip_embedded(text: &str) -> Cow<'_, str> {
    if text.contains(EMBEDDED) {
        Cow::Owned(text.replace(EMBEDDED, ""))
    } else {
        Cow::Borrowed(text)
    }
}

/// What [`escape`] does with the other control characters XML 1.0 does not
/// allow (all below U+0020 but tab, line feed and carriage return, and
/// U+FFFE and U+FFFF).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Controls {
    /// Passed as they are, for a synthesizer that reads them leniently.
    Keep,
    /// Each made a space, so one cannot make a strict parser refuse the
    /// whole utterance.
    Space,
}

/// `text` escaped for SSML, with U+0001 deleted ([`strip_embedded`]) and the
/// other control characters as `controls` says.
#[must_use]
pub fn escape(text: &str, controls: Controls) -> String {
    let text = strip_embedded(text);
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            '\t' | '\n' | '\r' => escaped.push(character),
            '\u{0}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' if controls == Controls::Space => {
                escaped.push(' ');
            }
            other => escaped.push(other),
        }
    }
    escaped
}

/// What [`ssml`] does with a character to speak as one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Characters {
    /// Marked as a character, for the synthesizer's spelling mode.
    Spelled,
    /// Written as text.
    AsText,
}

/// `items` as SSML, without a `speak` element around them: text escaped
/// ([`escape`]), each mark a `mark` element named by its number, and each
/// pitch change other than a return to the configured pitch a `prosody`
/// element whose pitch, in percent, `pitch_percent` gives for the change's
/// offset; a break a `break` element of its time; a character as `characters`
/// says; a sound is the mixer's and is left out.
#[must_use]
pub fn ssml(
    items: &[SpeechItem],
    controls: Controls,
    characters: Characters,
    pitch_percent: impl Fn(i32) -> i32,
) -> String {
    let mut ssml = String::new();
    let mut open = false;
    for item in items {
        let written = written(item, controls, characters, &pitch_percent, &mut open);
        let (Written::Text(part) | Written::Tag(part)) = written;
        ssml.push_str(&part);
    }
    if open {
        ssml.push_str("</prosody>");
    }
    ssml
}

/// Whether [`ssml`] gives `item` as a tag, where characters are
/// [`Spelled`](Characters::Spelled): a return to the configured pitch is one, though
/// it writes nothing where no other pitch was in force.
#[must_use]
pub fn is_tag(item: &SpeechItem) -> bool {
    let characters = Characters::Spelled;
    let written = written(
        item,
        Controls::Keep,
        characters,
        &|offset| offset,
        &mut false,
    );
    matches!(written, Written::Tag(_))
}

/// What [`ssml`] writes of one item.
enum Written {
    /// Text, none for what is left out.
    Text(String),
    /// A tag, with what it holds.
    Tag(String),
}

/// `item` as [`ssml`] writes it, where `open` says whether a `prosody` element is.
fn written(
    item: &SpeechItem,
    controls: Controls,
    characters: Characters,
    pitch_percent: &impl Fn(i32) -> i32,
    open: &mut bool,
) -> Written {
    match item {
        SpeechItem::Text(text) => Written::Text(escape(text, controls)),
        SpeechItem::Character(character) => {
            let character = escape(&character.to_string(), controls);
            match characters {
                Characters::Spelled => Written::Tag(format!(
                    "<say-as interpret-as=\"characters\">{character}</say-as>"
                )),
                Characters::AsText => Written::Text(character),
            }
        }
        SpeechItem::Break { milliseconds } => {
            Written::Tag(format!("<break time=\"{milliseconds}ms\"/>"))
        }
        SpeechItem::Mark(mark) => Written::Tag(format!("<mark name=\"{}\"/>", mark.number())),
        SpeechItem::Pitch(offset) => {
            let mut tag = String::new();
            if *open {
                tag.push_str("</prosody>");
            }
            *open = *offset != 0;
            if *open {
                let _ = write!(tag, "<prosody pitch=\"{}%\">", pitch_percent(*offset));
            }
            Written::Tag(tag)
        }
        SpeechItem::Sound(_) => Written::Text(String::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use verbatim_model::SpeechMark;

    use crate::driver::IndexMark;

    #[test]
    fn ssml_escapes_text_deletes_control_a_names_marks_and_gives_the_driver_s_pitch() {
        let items = [
            SpeechItem::Mark(IndexMark::Speech(SpeechMark(3))),
            SpeechItem::Text("Tom & 'Jerry' <3\u{1}V\u{7}".to_owned()),
            SpeechItem::Pitch(30),
            SpeechItem::Text("B".to_owned()),
            SpeechItem::Pitch(0),
            SpeechItem::Mark(IndexMark::Speech(SpeechMark(4))),
        ];
        assert_eq!(
            ssml(&items, Controls::Space, Characters::Spelled, |offset| {
                offset * 2
            }),
            "<mark name=\"3\"/>Tom &amp; &apos;Jerry&apos; &lt;3V <prosody pitch=\"60%\">B</prosody><mark name=\"4\"/>"
        );
        assert_eq!(
            escape("\"a\"\u{1}\u{7}", Controls::Keep),
            "&quot;a&quot;\u{7}"
        );
        assert_eq!(strip_embedded("a \u{1}Vb <"), "a Vb <");
    }

    /// A character is marked for the spelling mode, or is text, and is escaped
    /// either way.
    #[test]
    fn a_character_is_marked_as_one_or_is_text() {
        let items = [
            SpeechItem::Pitch(30),
            SpeechItem::Character('B'),
            SpeechItem::Pitch(0),
            SpeechItem::Character('<'),
        ];
        let given = |characters| ssml(&items, Controls::Keep, characters, |offset| offset);
        assert_eq!(
            given(Characters::Spelled),
            "<prosody pitch=\"30%\"><say-as interpret-as=\"characters\">B</say-as></prosody>\
             <say-as interpret-as=\"characters\">&lt;</say-as>"
        );
        assert_eq!(
            given(Characters::AsText),
            "<prosody pitch=\"30%\">B</prosody>&lt;"
        );
    }

    /// A break is an element of its time, alone or before what is said.
    #[test]
    fn a_break_is_written_with_its_time() {
        let items = [
            SpeechItem::Break {
                milliseconds: 1_000,
            },
            SpeechItem::Pitch(30),
            SpeechItem::Text("Bravo".to_owned()),
            SpeechItem::Pitch(0),
        ];
        let written = ssml(&items, Controls::Space, Characters::AsText, |offset| offset);
        assert_eq!(
            written,
            "<break time=\"1000ms\"/><prosody pitch=\"30%\">Bravo</prosody>"
        );
    }

    /// A greater-than sign is escaped; a tab, a line feed and a carriage
    /// return are kept as they are, and the two noncharacters an XML parser
    /// refuses become spaces as the other controls do; a sound says
    /// nothing, and a pitch still open at the end is closed.
    #[test]
    fn ssml_keeps_line_breaks_spaces_noncharacters_and_closes_its_pitch() {
        assert_eq!(
            escape("a>b\tc\nd\re\u{fffe}f\u{ffff}", Controls::Space),
            "a&gt;b\tc\nd\re f "
        );
        let sound = SpeechItem::Sound(crate::driver::SoundCue {
            indication: "spelling-error".to_owned(),
            sound: std::sync::Arc::new(verbatim_audio::Sound::tone(440, 10).expect("a tone")),
            gain: 1.0,
        });
        let items = [
            SpeechItem::Pitch(10),
            SpeechItem::Text("up".to_owned()),
            sound,
        ];
        assert_eq!(
            ssml(&items, Controls::Space, Characters::Spelled, |offset| {
                offset
            }),
            "<prosody pitch=\"10%\">up</prosody>"
        );
    }
}
