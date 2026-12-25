//! The formatting of a stretch of text with no control in it: NVDA's
//! `_getTextWithFields_text` (`NVDAObjects/UIA/__init__.py` 660 to 721), which
//! splits it by ever smaller units while an attribute has several values.

use verbatim_model::{Format, MAX_CHUNK_BYTES};
use verbatim_protocol::peer::AppFailure;
use verbatim_windows_calls::api::uia::{Endpoint, TextUnit};

use super::attributes::Attributes;
use super::walk::{Stop, Walk};
use crate::platform::{Apis, CallError, CallErrorExt as _, TextLength};
use crate::values::alone;

/// The units text is split by, in turn (`UIAFormatUnits`, 156).
const UNITS: &[TextUnit] = &[TextUnit::Format, TextUnit::Word, TextUnit::Character];

impl<P: Apis> Walk<'_, P> {
    /// Reads `range` into the list, `plain` its text when it is read already.
    /// Word's is split from the first, since a whole stretch can give
    /// annotations that a part of it has (`NVDAObjects/UIA/wordDocument.py`
    /// 526).
    pub(super) fn stretch(&mut self, range: &P::Range, plain: Option<&[u16]>) -> Result<(), Stop> {
        if self.word {
            return self.split(range, UNITS);
        }
        self.whole(range, plain, UNITS)
    }

    /// Reads `range` as plain text, whose controls could not be read.
    pub(super) fn plain(
        &mut self,
        range: &P::Range,
        plain: Option<&[u16]>,
        why: AppFailure,
    ) -> Result<(), Stop> {
        self.run(range, plain, Err(why))
    }

    /// Reads `range` as one run, or split by the first of `further` when its
    /// formatting is mixed. With none left, what is mixed is not said.
    fn whole(
        &mut self,
        range: &P::Range,
        plain: Option<&[u16]>,
        further: &[TextUnit],
    ) -> Result<(), Stop> {
        match self.format(range, further.is_empty())? {
            Some(format) => self.run(range, plain, format),
            None => self.split(range, further),
        }
    }

    fn run(
        &mut self,
        range: &P::Range,
        plain: Option<&[u16]>,
        format: Result<Format, AppFailure>,
    ) -> Result<(), Stop> {
        let read;
        let units = if let Some(units) = plain {
            units
        } else {
            let most = TextLength::most(MAX_CHUNK_BYTES + 1)?;
            read = self.on()?.text(range, most)?;
            &read
        };
        self.list.note_clean();
        self.list.text(units, format)?;
        Ok(())
    }

    /// The formatting of `range`, `None` when it is mixed and may be split.
    /// One that cannot be read leaves the text.
    fn format(
        &mut self,
        range: &P::Range,
        last: bool,
    ) -> Result<Option<Result<Format, AppFailure>>, Stop> {
        let ids = self.attributes.clone();
        let values = match alone(self.on()?.attributes(range, &ids)) {
            Ok(values) => values,
            Err(CallError::Failed(why)) => {
                CallError::Failed(why).log_taken("a text is read with no formatting");
                return Ok(Some(Err(why)));
            }
            Err(error) => return Err(Stop::Step(error)),
        };
        let attributes = Attributes {
            asked: self.asked,
            ids: &ids,
            values: &values,
        };
        if !last && attributes.mixed() {
            return Ok(None);
        }
        let language = match attributes.culture() {
            Some(culture) => self.language(culture)?,
            None => None,
        };
        Ok(Some(Ok(attributes.format(language))))
    }

    /// The name of a locale, which Windows gives.
    fn language(&mut self, culture: i32) -> Result<Option<String>, Stop> {
        if let Some((last, name)) = &self.language
            && *last == culture
        {
            return Ok(name.clone());
        }
        let name = self.platform.locale(culture).map_err(CallError::Missed)?;
        self.language = Some((culture, name.clone()));
        Ok(name)
    }

    /// Reads `range` by the first of `units`, each piece with the rest of them:
    /// NVDA's `iterUIARangeByUnit` (`UIAHandler/utils.py` 114 to 170). The
    /// whole of it is read though the units stop inside it or do not go on,
    /// where NVDA leaves out what is past a piece answered twice (147).
    fn split(&mut self, range: &P::Range, units: &[TextUnit]) -> Result<(), Stop> {
        let Some((unit, further)) = units.split_first() else {
            return Ok(());
        };
        let (start, end) = (Endpoint::Start, Endpoint::End);
        let mut at = self.on()?.set_end(range, end, range, start)?;
        let mut rest = range.clone();
        let mut stuck = false;
        loop {
            let (next, moved) = self.on()?.move_by(&at, *unit, 1)?;
            if moved <= 0 {
                break;
            }
            at = next;
            if self.on()?.compare(&at, start, range, end)? >= 0 {
                break;
            }
            if self.on()?.compare(&at, start, &rest, start)? <= 0 {
                if stuck {
                    break;
                }
                stuck = true;
                continue;
            }
            stuck = false;
            let piece = self.on()?.set_end(&rest, end, &at, start)?;
            self.whole(&piece, None, further)?;
            rest = self.on()?.set_end(&rest, start, &at, start)?;
        }
        // What is left is a last unit, cut to the range, or what no unit
        // reached; the whole range when nothing could be split.
        self.whole(&rest, None, further)
    }
}
