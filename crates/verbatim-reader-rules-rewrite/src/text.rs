//! Reading a UI Automation element's text: the caret, units from a point,
//! and the text between points (`docs/design/rewrite/text-interface.md`).
//! A point is a collapsed range.

use std::cmp::Ordering;
use verbatim_log::{self as log, Category};
use verbatim_windows_calls::api::uia::{Endpoint, TextUnit as UiaTextUnit};

use verbatim_model::property::TextSummary;
use verbatim_model::{
    LanguageRun, MAX_CHUNK_BYTES, MAX_RANGE_BYTES, MAX_READ_AHEAD_TEXT, MAX_SUMMARY_JSON_BYTES,
    TextMovement, TextUnit,
};
use verbatim_protocol::peer::AppFailure;

use crate::platform::Apis;
use crate::platform::{Call, CallError, CallErrorExt as _, Platform, TextLength, Value};
use crate::values::uia;

/// Why a text read gave nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Miss {
    /// The text has no such unit.
    NoSuchUnit,
    /// The element has no text pattern: a miss, not a failure.
    NoText,
    /// An edit control named no start for an offset's line
    /// (`EM_LINEINDEX`'s -1): the read found no unit.
    NoLine,
    /// A call failed.
    Call(CallError),
}

impl From<CallError> for Miss {
    fn from(error: CallError) -> Self {
        Self::Call(error)
    }
}

/// A text subject.
#[derive(Debug)]
pub struct Text<'a, P: Apis> {
    /// The platform.
    pub platform: &'a mut Platform<P>,
    /// The element.
    pub element: &'a P::Element,
}

/// Where the caret and the selection are.
#[derive(Debug)]
pub struct Selected<R> {
    /// The selection, empty at the caret when nothing is selected.
    pub range: R,
    /// The caret, the selection's start.
    pub caret: R,
    /// Whether the selection is empty.
    pub empty: bool,
}

/// A unit of text.
#[derive(Debug)]
pub struct Unit<R> {
    /// Its start.
    pub start: R,
    /// The whole of it.
    pub range: R,
    /// Its text.
    pub text: String,
    /// The byte offset in it of the point the read was about.
    pub offset: u32,
    /// Its languages.
    pub languages: Vec<LanguageRun>,
    /// Whether it is known to be the text's last.
    pub last: bool,
    /// Whether it was cut.
    pub truncated: bool,
}

/// The range unit a text unit is read by, if UI Automation has one.
#[must_use]
pub const fn text_range_unit(unit: TextUnit) -> Option<UiaTextUnit> {
    Some(match unit {
        // TODO(port): a grapheme cluster, where the provider's character is
        // less (the editable text phase).
        TextUnit::Character => UiaTextUnit::Character,
        TextUnit::Word => UiaTextUnit::Word,
        TextUnit::Line => UiaTextUnit::Line,
        TextUnit::Paragraph => UiaTextUnit::Paragraph,
        TextUnit::Page => UiaTextUnit::Page,
        // A unit UI Automation has none of.
        TextUnit::Sentence | TextUnit::Document => return None,
    })
}

const fn range_unit(unit: TextUnit) -> Result<UiaTextUnit, Miss> {
    match text_range_unit(unit) {
        Some(unit) => Ok(unit),
        None => Err(Miss::NoSuchUnit),
    }
}

/// A byte offset or length as a message carries it. What is measured is
/// bounded far below the type's end.
pub(crate) fn small(number: usize) -> u32 {
    u32::try_from(number).unwrap_or(u32::MAX)
}

/// UTF-16 text as UTF-8, cut within `most` bytes at the start of the
/// grapheme cluster the limit falls in, and whether it was cut. NVDA reads a
/// text whole (`UIATextInfo.text`), so the cut is Verbatim's own bound, and
/// the cluster it falls in is dropped whole so that no cut leaves what a
/// user would hear as half a character: a base without its marks, or part
/// of an emoji sequence (the old reader's `keep_whole_characters`).
fn utf8(units: &[u16], most: usize) -> (String, bool) {
    let mut text = String::from_utf16_lossy(units);
    let cut = text.len() > most;
    if cut {
        let end = verbatim_text::floor_boundary(&text, most);
        let cluster = verbatim_text::grapheme_at(&text, end);
        text.truncate(cluster.map_or(end, |cluster| cluster.start));
    }
    (text, cut)
}

/// A range's text from what was read of it, one unit past the limit, and
/// whether it was cut ([`Text::range`]).
#[must_use]
pub fn range_text(units: &[u16]) -> (String, bool) {
    utf8(units, MAX_RANGE_BYTES)
}

/// How many characters a text read before a point holds
/// ([`Text::char_offset`]).
#[must_use]
pub fn char_count(units: &[u16]) -> u32 {
    small(String::from_utf16_lossy(units).chars().count())
}

/// Whether units are still read ahead once `read` bytes of them are
/// ([`Text::units`]).
#[must_use]
pub const fn reads_ahead(read: usize) -> bool {
    read < MAX_READ_AHEAD_TEXT
}

impl<R> Unit<R> {
    /// A unit from what was read of it: the text of `range`, read one unit
    /// past the limit, and the language its culture names.
    #[must_use]
    pub fn read(start: R, range: R, units: &[u16], language: Option<String>) -> Self {
        let (text, truncated) = utf8(units, MAX_CHUNK_BYTES);
        // TODO(port): the languages of a unit in several, and formatting.
        let whole = (0, small(text.len()));
        let languages = language
            .filter(|_| !text.is_empty())
            .map(|language| LanguageRun {
                start: whole.0,
                end: whole.1,
                language,
            });
        Self {
            start,
            range,
            text,
            offset: 0,
            languages: languages.into_iter().collect(),
            last: false,
            truncated,
        }
    }

    /// The unit read at a point, `before` the text from its start to the
    /// point, read to the limit.
    #[must_use]
    pub fn at_offset(mut self, before: &[u16]) -> Self {
        let offset = utf8(before, MAX_CHUNK_BYTES).0.len().min(self.text.len());
        self.offset = small(verbatim_text::floor_boundary(&self.text, offset));
        self
    }
}

impl<P: Apis> Text<'_, P> {
    /// `range` collapsed at `end`.
    ///
    /// # Errors
    ///
    /// When a call fails, as for every read here.
    pub fn at(&mut self, range: &P::Range, end: Endpoint) -> Call<P::Range> {
        let other = match end {
            Endpoint::Start => Endpoint::End,
            Endpoint::End => Endpoint::Start,
        };
        self.platform.set_end(range, other, range, end)
    }

    /// The text's start or end.
    pub fn edge(&mut self, end: Endpoint) -> Result<P::Range, Miss> {
        let document = self.platform.document(self.element)?.ok_or(Miss::NoText)?;
        Ok(self.at(&document, end)?)
    }

    /// Where `one` lies by `other`.
    pub fn order(&mut self, one: &P::Range, other: &P::Range) -> Call<Ordering> {
        let past = self
            .platform
            .compare(one, Endpoint::Start, other, Endpoint::Start)?;
        Ok(past.cmp(&0))
    }

    /// The range between two points, in either order.
    pub fn between(&mut self, one: &P::Range, other: &P::Range) -> Call<P::Range> {
        let (from, to) = match self.order(one, other)? {
            Ordering::Greater => (other, one),
            Ordering::Less | Ordering::Equal => (one, other),
        };
        self.platform
            .set_end(from, Endpoint::End, to, Endpoint::Start)
    }

    /// The caret and the selection, as `UIATextInfo` takes them
    /// (`NVDAObjects/UIA/__init__.py` 488 to 498): `None` when the provider
    /// gives no selection, so the text has no caret.
    pub fn selected(&mut self) -> Result<Option<Selected<P::Range>>, Miss> {
        let selection = self.platform.selection(self.element)?.ok_or(Miss::NoText)?;
        let Some(range) = selection.into_iter().next() else {
            return Ok(None);
        };
        let past = self
            .platform
            .compare(&range, Endpoint::End, &range, Endpoint::Start)?;
        let caret = self.at(&range, Endpoint::Start)?;
        Ok(Some(Selected {
            range,
            caret,
            empty: past == 0,
        }))
    }

    /// A point moved by units, with how many it went.
    pub fn moved(
        &mut self,
        from: &P::Range,
        movement: TextMovement,
    ) -> Result<(P::Range, i32), Miss> {
        let TextMovement { unit, count } = movement;
        if unit == TextUnit::Document {
            let end = if count < 0 {
                Endpoint::Start
            } else {
                Endpoint::End
            };
            let to = self.edge(end)?;
            let still = count == 0 || self.order(from, &to)? == Ordering::Equal;
            return Ok((to, if still { 0 } else { count.signum() }));
        }
        let unit = range_unit(unit)?;
        // From the unit's start, collapsed, as NVDA moves its review
        // position: a whole unit stops short of an empty last line.
        let expanded = self.platform.expand(from, unit)?;
        let start = self.at(&expanded, Endpoint::Start)?;
        Ok(self.platform.move_by(&start, unit, count)?)
    }

    /// The unit at a point.
    pub fn unit_at(&mut self, at: &P::Range, unit: TextUnit) -> Result<Unit<P::Range>, Miss> {
        let range = self.platform.expand(at, range_unit(unit)?)?;
        let start = self.at(&range, Endpoint::Start)?;
        let before = self
            .platform
            .set_end(&start, Endpoint::End, at, Endpoint::Start)?;
        let before = self
            .platform
            .text(&before, TextLength::most(MAX_CHUNK_BYTES)?)?;
        Ok(self.unit_of(start, range)?.at_offset(&before))
    }

    fn unit_of(&mut self, start: P::Range, range: P::Range) -> Call<Unit<P::Range>> {
        let units = self
            .platform
            .text(&range, TextLength::most(MAX_CHUNK_BYTES + 1)?)?;
        // A failed read names no language, as NVDA takes a failed attribute
        // read as unsupported; a range gone, a refusal or a defect fails the
        // unit.
        let culture = match self.platform.attribute(&range, uia::CULTURE) {
            Ok(Value::I4(id)) => self.platform.locale(id),
            Ok(
                Value::Absent
                | Value::Bool(_)
                | Value::R8(_)
                | Value::Text(_)
                | Value::I4s(_)
                | Value::R8s(_)
                | Value::Mixed,
            ) => None,
            Err(error @ CallError::Failed(_)) => {
                error.log_taken("a text unit's failed language read is no language");
                None
            }
            Err(error @ (CallError::Gone(_) | CallError::Refused | CallError::Defect)) => {
                return Err(error);
            }
        };
        Ok(Unit::read(start, range, &units, culture))
    }

    /// `count` units from a point, fewer at the text's end or once enough
    /// text is read.
    pub fn units(
        &mut self,
        at: &P::Range,
        unit: TextUnit,
        count: u16,
    ) -> Result<Vec<Unit<P::Range>>, Miss> {
        let mut units = vec![self.unit_at(at, unit)?];
        let mut read = units.iter().map(|unit| unit.text.len()).sum::<usize>();
        for _ in 1..count {
            let Some(last) = units.last_mut().filter(|_| reads_ahead(read)) else {
                break;
            };
            let next = TextMovement { unit, count: 1 };
            let (next, moved) = self.moved(&last.start, next)?;
            if moved == 0 {
                last.last = true;
                break;
            }
            let found = self.unit_at(&next, unit)?;
            read = read.saturating_add(found.text.len());
            units.push(found);
        }
        Ok(units)
    }

    /// `count` units as one span, from the point itself.
    pub fn span(
        &mut self,
        at: &P::Range,
        unit: TextUnit,
        count: u16,
    ) -> Result<Unit<P::Range>, Miss> {
        let count = i32::from(count);
        let (end, moved) = self.moved(at, TextMovement { unit, count })?;
        let end = if moved < count {
            self.edge(Endpoint::End)?
        } else {
            end
        };
        let range = self.between(at, &end)?;
        let mut span = self.unit_of(at.clone(), range)?;
        span.last = moved < count;
        Ok(span)
    }

    /// The text of a range, and whether it was cut.
    pub fn range(&mut self, range: &P::Range) -> Call<(String, bool)> {
        let units = self
            .platform
            .text(range, TextLength::most(MAX_RANGE_BYTES + 1)?)?;
        Ok(range_text(&units))
    }

    /// How many characters lie before a point.
    pub fn char_offset(&mut self, at: &P::Range) -> Result<u32, Miss> {
        let start = self.edge(Endpoint::Start)?;
        let before = self.between(&start, at)?;
        // PERF(port): the text before the point crosses to be counted, by
        // calls and by a remote program alike; a program could count it
        // where the text is.
        let units = self.platform.text(&before, TextLength::Whole)?;
        Ok(char_count(&units))
    }

    /// The point just past `passed`, the text from `from`. A provider's
    /// character may be a UTF-16 unit, a code point or a grapheme cluster,
    /// so each count is tried until the text passed is the one asked; a
    /// provider that gives none of them answers what the reader cannot
    /// use. `passed` is a prefix of a chunk the reader holds, so its count
    /// fits an `i32`, and one that does not is a defect.
    pub fn past(&mut self, from: &P::Range, passed: &str) -> Call<P::Range> {
        if passed.is_empty() {
            return Ok(from.clone());
        }
        let units: Vec<u16> = passed.encode_utf16().collect();
        let clusters = verbatim_text::graphemes(passed).len();
        let mut counts = vec![units.len(), passed.chars().count(), clusters];
        counts.dedup();
        for count in counts {
            let Ok(count) = i32::try_from(count) else {
                log::defect!(Category::Uia, count, "a passed text's count past `i32`");
                return Err(CallError::Defect);
            };
            let range = self.platform.extend(from, count)?;
            let most = TextLength::most(units.len().saturating_add(1))?;
            if self.platform.text(&range, most)? == units {
                return self.at(&range, Endpoint::End);
            }
        }
        Err(CallError::Failed(AppFailure::Unreadable))
    }
}

/// What an element's text says of it, as NVDA's object speech reads it: its
/// selected text, or else the line at its caret, or its first with no caret
/// (`getObjectSpeech`, `speech/speech.py` 914).
pub(crate) fn summary<P: Apis>(
    platform: &mut Platform<P>,
    element: &P::Element,
) -> Call<Option<TextSummary>> {
    match read_summary(&mut Text { platform, element }) {
        Ok(summary) => Ok(Some(summary)),
        // A text with no pattern, or no line, says nothing.
        Err(Miss::NoSuchUnit | Miss::NoText | Miss::NoLine) => Ok(None),
        Err(Miss::Call(error)) => Err(error),
    }
}

/// NVDA's `getObjectSpeech` (`speech/speech.py` 905 to 923): the selection
/// whole when it is not collapsed, else the selection, or the text's start
/// with none, expanded to its line. Only what is said is read: no caret,
/// offset or language, which a caret step's unit reads.
fn read_summary<P: Apis>(text: &mut Text<'_, P>) -> Result<TextSummary, Miss> {
    let selection = text.platform.selection(text.element)?.ok_or(Miss::NoText)?;
    let at = match selection.into_iter().next() {
        Some(range) => {
            let past = text
                .platform
                .compare(&range, Endpoint::End, &range, Endpoint::Start)?;
            if past != 0 {
                let units = text.platform.text(&range, TextLength::Whole)?;
                let selection = sendable(String::from_utf16_lossy(&units))?;
                return Ok(TextSummary::Selected(selection));
            }
            range
        }
        None => text.edge(Endpoint::Start)?,
    };
    let line = text.platform.expand(&at, UiaTextUnit::Line)?;
    let units = text
        .platform
        .text(&line, TextLength::most(MAX_CHUNK_BYTES + 1)?)?;
    Ok(TextSummary::Line(utf8(&units, MAX_CHUNK_BYTES).0))
}

/// A selection's text, unless its JSON form could take more than
/// [`MAX_SUMMARY_JSON_BYTES`], which fails its read, logged: the answer
/// holding it could be larger than a frame, whose write would end the
/// reader (`docs/parity/text.md`, "A selection of more than a frame at the
/// focus").
pub(crate) fn sendable(selection: String) -> Call<String> {
    let bytes = json_bytes_at_most(&selection);
    if bytes > MAX_SUMMARY_JSON_BYTES {
        log::handled!(
            Category::Uia,
            bytes,
            most = MAX_SUMMARY_JSON_BYTES,
            "a focus's selection is too large for one message, so its read fails"
        );
        return Err(CallError::Failed(AppFailure::Unreadable));
    }
    Ok(selection)
}

/// The most bytes `text` takes as a JSON string: its quotes, each
/// character as written, a quote or backslash escaped in two bytes, and a
/// control character in at most six, the longest escape JSON writes.
fn json_bytes_at_most(text: &str) -> usize {
    text.chars()
        .map(|character| match character {
            '"' | '\\' => 2,
            '\u{0}'..='\u{1f}' => 6,
            other => other.len_utf8(),
        })
        .fold(2, usize::saturating_add)
}

#[cfg(test)]
mod tests {
    use verbatim_model::TextUnit;
    use verbatim_model::{MAX_CHUNK_BYTES, MAX_RANGE_BYTES};

    use super::{Miss, Unit, json_bytes_at_most, range_text, range_unit, utf8};

    /// A text's JSON form is bounded by its quotes, each character as
    /// written, two bytes for a quote or backslash and six for a control
    /// character.
    #[test]
    fn a_texts_json_form_is_bounded_by_its_escapes() {
        assert_eq!(json_bytes_at_most(""), 2);
        assert_eq!(
            json_bytes_at_most("a\"\\\n\u{1f}\u{e9}"),
            2 + 1 + 2 + 2 + 6 + 6 + 2
        );
        let written = serde_json::to_string("a\"\\\u{1}\u{e9}").expect("a string");
        assert_eq!(json_bytes_at_most("a\"\\\u{1}\u{e9}"), written.len());
    }

    /// A lone surrogate, which UTF-16 text can hold and UTF-8 cannot, reads
    /// as the replacement character, as Python's decoding in NVDA's
    /// `comtypes` strings never fails.
    #[test]
    fn a_lone_surrogate_reads_as_the_replacement_character() {
        assert_eq!(
            utf8(&[0x41, 0xDC00, 0x42], 99),
            ("A\u{FFFD}B".to_owned(), false)
        );
    }

    /// A range's text is cut past `MAX_RANGE_BYTES`, and a unit's past
    /// `MAX_CHUNK_BYTES`, each saying so.
    #[test]
    fn a_range_and_a_unit_are_cut_at_their_limits() {
        let units = vec![u16::from(b'a'); MAX_RANGE_BYTES + 1];
        let (text, cut) = range_text(&units);
        assert_eq!((text.len(), cut), (MAX_RANGE_BYTES, true));
        let (text, cut) = range_text(&units[..MAX_RANGE_BYTES]);
        assert_eq!((text.len(), cut), (MAX_RANGE_BYTES, false));
        let units = vec![u16::from(b'a'); MAX_CHUNK_BYTES + 1];
        let unit = Unit::read((), (), &units, None);
        assert_eq!((unit.text.len(), unit.truncated), (MAX_CHUNK_BYTES, true));
    }

    /// UI Automation has no sentence or document unit, so a read by either
    /// is refused as no such unit; the others map to its own.
    #[test]
    fn a_unit_ui_automation_lacks_is_refused() {
        for unit in [TextUnit::Sentence, TextUnit::Document] {
            assert!(
                matches!(range_unit(unit), Err(Miss::NoSuchUnit)),
                "{unit:?}"
            );
        }
        for unit in [
            TextUnit::Character,
            TextUnit::Word,
            TextUnit::Line,
            TextUnit::Paragraph,
            TextUnit::Page,
        ] {
            assert!(range_unit(unit).is_ok(), "{unit:?}");
        }
    }

    /// A cut inside a cluster drops the cluster whole: "e" with a combining
    /// acute accent is cut before the "e", not between the two.
    #[test]
    fn a_cut_drops_the_grapheme_cluster_it_falls_in() {
        let units: Vec<u16> = "abe\u{301}cd".encode_utf16().collect();
        // "a", "b" and "e" take 3 bytes; the accent ends at 5.
        assert_eq!(utf8(&units, 4), ("ab".to_owned(), true));
        assert_eq!(utf8(&units, 5), ("abe\u{301}".to_owned(), true));
        assert_eq!(utf8(&units, 99), ("abe\u{301}cd".to_owned(), false));
    }

    use verbatim_model::TextMovement;
    use verbatim_protocol::peer::AppFailure;
    use verbatim_windows_calls::api::uia::{Endpoint, TextUnit as UiaTextUnit};

    use super::Text;
    use crate::platform::{CallError, TextLength, Value};
    use crate::scripted::{Scripted, el, scripted};
    use crate::values::uia;
    use verbatim_test_log::logged;
    use verbatim_windows_calls::object::ObjectId;

    /// The element whose text the tests read.
    const DOC: &str = "doc";

    /// The text of `element` over `platform`.
    fn doc<'a>(
        platform: &'a mut Scripted,
        element: &'a ObjectId,
    ) -> Text<'a, crate::scripted::Apis> {
        Text { platform, element }
    }

    /// Asserts `range` stands for the scripted range `name`, by its text,
    /// which reads its own name.
    #[track_caller]
    fn stands_for(platform: &mut Scripted, range: ObjectId, name: &'static str) {
        let text: Vec<u16> = name.encode_utf16().collect();
        platform
            .world()
            .text(el(name), TextLength::Whole, Ok(text.clone()));
        assert_eq!(platform.text(&range, TextLength::Whole), Ok(text), "{name}");
    }

    /// Two points in either order give the range from the earlier to the
    /// later.
    #[test]
    fn the_range_between_two_points_runs_from_the_earlier() {
        let mut platform = scripted();
        let world = platform.world();
        world.compare(
            el("late"),
            Endpoint::Start,
            el("early"),
            Endpoint::Start,
            Ok(4),
        );
        world.set_end(
            el("early"),
            Endpoint::End,
            el("late"),
            Endpoint::Start,
            Ok(el("between")),
        );
        let between = doc(&mut platform, &el(DOC)).between(&el("late"), &el("early"));
        stands_for(&mut platform, between.expect("a range"), "between");
        assert!(platform.world().done(), "{platform:?}");
    }

    /// A move by the document goes to the text's start for a count below
    /// zero, else its end: by none where the point is there already or the
    /// count is zero, else by one.
    #[test]
    fn a_move_by_the_document_goes_to_an_edge_by_one_at_most() {
        let mut platform = scripted();
        let world = platform.world();
        world.document(el(DOC), Ok(Some(el("whole"))));
        world.set_end(
            el("whole"),
            Endpoint::End,
            el("whole"),
            Endpoint::Start,
            Ok(el("top")),
        );
        world.compare(
            el("caret"),
            Endpoint::Start,
            el("top"),
            Endpoint::Start,
            Ok(0),
        );
        world.document(el(DOC), Ok(Some(el("whole"))));
        world.set_end(
            el("whole"),
            Endpoint::Start,
            el("whole"),
            Endpoint::End,
            Ok(el("bottom")),
        );
        world.compare(
            el("caret"),
            Endpoint::Start,
            el("bottom"),
            Endpoint::Start,
            Ok(-5),
        );
        world.document(el(DOC), Ok(Some(el("whole"))));
        world.set_end(
            el("whole"),
            Endpoint::Start,
            el("whole"),
            Endpoint::End,
            Ok(el("bottom again")),
        );
        let by = |count| TextMovement {
            unit: verbatim_model::TextUnit::Document,
            count,
        };
        for (count, edge, moved) in [(-3, "top", 0), (2, "bottom", 1), (0, "bottom again", 0)] {
            let (to, went) = doc(&mut platform, &el(DOC))
                .moved(&el("caret"), by(count))
                .expect("a move");
            assert_eq!(went, moved, "{count}");
            stands_for(&mut platform, to, edge);
        }
        assert!(platform.world().done(), "{platform:?}");
    }

    /// A provider whose character is a code point, not a UTF-16 unit, is
    /// passed by its count of code points, tried once the count of units
    /// read other text; one that reads neither answers what the reader
    /// cannot use.
    #[test]
    fn a_point_past_a_text_is_found_by_the_providers_own_count() {
        let passed = "a\u{1F600}";
        let units: Vec<u16> = passed.encode_utf16().collect();
        let wider: Vec<u16> = "a\u{1F600}b".encode_utf16().collect();
        let most = TextLength::most(units.len() + 1).expect("a count");
        let script = |platform: &mut Scripted, by_points: Vec<u16>| {
            let world = platform.world();
            world.extend(el("from"), 3, Ok(el("by units")));
            world.text(el("by units"), most, Ok(wider.clone()));
            world.extend(el("from"), 2, Ok(el("by points")));
            world.text(el("by points"), most, Ok(by_points));
        };
        let mut platform = scripted();
        script(&mut platform, units.clone());
        platform.world().set_end(
            el("by points"),
            Endpoint::Start,
            el("by points"),
            Endpoint::End,
            Ok(el("past")),
        );
        let past = doc(&mut platform, &el(DOC)).past(&el("from"), passed);
        stands_for(&mut platform, past.expect("a point"), "past");
        assert!(platform.world().done(), "{platform:?}");
        let mut platform = scripted();
        script(&mut platform, wider.clone());
        assert_eq!(
            doc(&mut platform, &el(DOC)).past(&el("from"), passed),
            Err(CallError::Failed(AppFailure::Unreadable))
        );
        assert!(platform.world().done(), "{platform:?}");
        assert_eq!(
            doc(&mut scripted(), &el(DOC)).past(&el("from"), ""),
            Ok(el("from"))
        );
    }

    /// A focus's caret line is read as NVDA's `getObjectSpeech` reads it
    /// (`speech/speech.py` 905 to 923): its text pattern, its selection,
    /// whether that is empty, a copy of it expanded to its line, and the
    /// line's text, six calls and no more.
    #[test]
    fn a_caret_lines_summary_reads_only_what_it_says() {
        use verbatim_model::property::TextSummary;
        let mut platform = scripted();
        let world = platform.world();
        world.selection(el(DOC), Ok(Some(vec![el("caret")])));
        world.compare(
            el("caret"),
            Endpoint::End,
            el("caret"),
            Endpoint::Start,
            Ok(0),
        );
        world.expand(el("caret"), UiaTextUnit::Line, Ok(el("line")));
        let most = TextLength::most(MAX_CHUNK_BYTES + 1).expect("a count");
        world.text(el("line"), most, Ok("one two\r".encode_utf16().collect()));
        let read = super::summary(&mut platform, &el(DOC));
        assert_eq!(read, Ok(Some(TextSummary::Line("one two\r".to_owned()))));
        assert_eq!(platform.take_counts().uia, 6);
        assert!(platform.world().done(), "{platform:?}");
    }

    /// A unit's language read that failed is no language, logged once; one
    /// of a range gone fails the unit; a value that is no locale id names
    /// none.
    #[test]
    fn a_units_failed_language_read_is_no_language_but_a_gone_range_fails() {
        let read = |culture: Result<Value, CallError>| {
            let mut platform = scripted();
            let world = platform.world();
            let most = TextLength::most(verbatim_model::MAX_CHUNK_BYTES + 1).expect("a count");
            world.text(el("line"), most, Ok("Hi".encode_utf16().collect()));
            world.attribute(el("line"), uia::CULTURE, culture);
            let (unit, lines) =
                logged(|| doc(&mut platform, &el(DOC)).unit_of(el("start"), el("line")));
            assert!(platform.world().done(), "{platform:?}");
            (unit.map(|unit| (unit.text, unit.languages.len())), lines)
        };
        let (unit, lines) = read(Err(CallError::Failed(AppFailure::TimedOut)));
        assert_eq!((unit, lines.len()), (Ok(("Hi".to_owned(), 0)), 1));
        let (unit, lines) = read(Ok(Value::Absent));
        assert_eq!((unit, lines.len()), (Ok(("Hi".to_owned(), 0)), 0));
        let (unit, _) = read(Err(crate::scripted::uia_gone()));
        assert_eq!(unit, Err(crate::scripted::uia_gone()));
    }
}
