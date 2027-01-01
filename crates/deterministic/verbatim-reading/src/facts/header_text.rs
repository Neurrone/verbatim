//! What each of a cell's row and column headers has for a text.

use super::{OfElement, Reads};
use crate::platform::{Apis, Call, CallError, Platform, ReadsBy, Runs, TextLength};
use crate::text::range_text;
use crate::values::{Told, Uia, alone, cache_for, flag_of, uia};
use verbatim_model::objects::ElementKey;
use verbatim_model::property::{HeaderText, Property, PropertyId, props};
use verbatim_model::{MAX_RANGE_BYTES, WindowHandle};
use verbatim_protocol::peer::UiaProperty;
use verbatim_windows_calls::api::program::Text;
use verbatim_windows_calls::api::uia::UiaPropertyId;
use verbatim_windows_calls::utf16::Utf16;

impl OfElement for props::RowHeaderText {
    const READS: Reads = Reads {
        ids: &[uia::ROW_HEADER_ITEMS],
        also: &[],
    };

    fn read<P: Apis>(from: &mut Uia<'_, P>) -> Call<Option<Vec<HeaderText>>> {
        from.header_text(uia::ROW_HEADER_ITEMS)
    }
}

impl OfElement for props::ColumnHeaderText {
    const READS: Reads = Reads {
        ids: &[uia::COLUMN_HEADER_ITEMS],
        also: &[],
    };

    fn read<P: Apis>(from: &mut Uia<'_, P>) -> Call<Option<Vec<HeaderText>>> {
        from.header_text(uia::COLUMN_HEADER_ITEMS)
    }
}

/// What is cached of a header to tell its text: whether it has a text pattern, and
/// what is read of one with none.
pub(crate) fn header_cache() -> Vec<UiaPropertyId> {
    let read = [
        PropertyId::HasTextPattern,
        PropertyId::Name,
        PropertyId::Value,
        PropertyId::Description,
        PropertyId::ClassName,
    ];
    cache_for(
        &read
            .into_iter()
            .filter_map(UiaProperty::of)
            .collect::<Vec<_>>(),
    )
}

/// The headers that programs read, each once, by its runtime id: its element with
/// [`header_cache`] cached, and its text pattern's text.
#[derive(Debug)]
pub(crate) struct Headers<E>(Vec<(ElementKey, (E, Text))>);

impl<E> Headers<E> {
    pub(crate) const fn none() -> Self {
        Self(Vec::new())
    }

    /// Reads every header of `cells`, elements in `window`, that `asked` needs and
    /// that is not read yet, by one program, or more where one has no room for
    /// all. One that is not read so, and all where no program runs, are left to
    /// [`Uia::header_text`]'s calls, as is what failed of a cell.
    pub(crate) fn read<'c, P: Apis<Element = E>>(
        &mut self,
        platform: &mut Platform<P>,
        window: WindowHandle,
        cells: impl Iterator<Item = &'c E>,
        asked: &[UiaProperty],
    ) -> Call<()>
    where
        E: 'c,
    {
        let asks = |id| asked.iter().any(|asked| asked.id() == id);
        let items = [
            asks(PropertyId::RowHeaderText).then_some(uia::ROW_HEADER_ITEMS),
            asks(PropertyId::ColumnHeaderText).then_some(uia::COLUMN_HEADER_ITEMS),
        ];
        if items == [None, None] || platform.runs() != Runs::Outpost(ReadsBy::Programs) {
            return Ok(());
        }
        let (mut keys, mut headers) = (Vec::new(), Vec::new());
        for cell in cells {
            for items in items.into_iter().flatten() {
                let named = match others(platform, cell, items) {
                    Err(CallError::Failed(_)) => continue,
                    named => named?.unwrap_or_default(),
                };
                for (key, header) in named {
                    if let Some(key) = key
                        && !keys.contains(&key)
                        && self.of(&key).is_none()
                    {
                        keys.push(key);
                        headers.push(header);
                    }
                }
            }
        }
        let read = platform.headers(&headers, window, &header_cache())?;
        let read = keys.into_iter().zip(read);
        self.0
            .extend(read.filter_map(|(key, read)| Some((key, read?))));
        Ok(())
    }

    fn of(&self, key: &ElementKey) -> Option<&(E, Text)> {
        let read = self.0.iter().find(|(read, _)| read == key);
        read.map(|(_, header)| header)
    }
}

/// An element, with its runtime id where it gives one.
type Keyed<E> = (Option<ElementKey>, E);

/// The elements that `items` names of `cell` but the cell itself; none when it has
/// no such property.
fn others<P: Apis>(
    platform: &mut Platform<P>,
    cell: &P::Element,
    items: UiaPropertyId,
) -> Call<Option<Vec<Keyed<P::Element>>>> {
    let key = |platform: &mut Platform<P>, element: &P::Element| match alone(
        platform.runtime_id(element),
    ) {
        Err(CallError::Failed(_)) => Ok(None),
        key => key.map(Some),
    };
    let Some(named) = alone(platform.cached_elements(cell, items))? else {
        return Ok(None);
    };
    let own = key(platform, cell)?;
    let mut others = Vec::new();
    for header in named {
        let id = key(platform, &header)?;
        let same = if let (Some(id), Some(own)) = (&id, &own) {
            id == own
        } else {
            alone(platform.same(&header, cell))?
        };
        if !same {
            others.push((id, header));
        }
    }
    Ok(Some(others))
}

impl<P: Apis> Uia<'_, P> {
    /// What each of the headers `items` names, but the element itself, has for a
    /// text; none when it has no such property. One with no text is answered too,
    /// which NVDA leaves out of what it joins once its classes have judged it. NVDA
    /// catches no failure of a header (`NVDAObjects/UIA/__init__.py` 2257 to 2309),
    /// so one that failed, or has gone, fails them all and leaves the cell's other
    /// properties.
    fn header_text(&mut self, items: UiaPropertyId) -> Call<Option<Vec<HeaderText>>> {
        let Some(others) = others(self.platform, self.element, items)? else {
            return Ok(None);
        };
        let headers = self.headers;
        let mut texts = Vec::new();
        for (key, header) in &others {
            let read = key.as_ref().and_then(|key| headers.of(key));
            texts.push(alone(match read {
                Some((header, text)) => self.text_in(header, text.as_ref()),
                None => self.text_of(header),
            })?);
        }
        Ok(Some(texts))
    }

    /// What another element has for a text, as NVDA's text info of the whole
    /// object has it: its text pattern's, else its name, value and description
    /// (`NVDAObjects/__init__.py` 1450 to 1463). One call fills what it reads.
    fn text_of(&mut self, header: &P::Element) -> Call<HeaderText> {
        let header = self.platform.refresh(header, &header_cache())?;
        self.text_in(&header, None)
    }

    /// The same of a header with [`header_cache`] cached, `told` its text pattern's
    /// text where a program read it.
    fn text_in(&mut self, header: &P::Element, told: Option<&Utf16>) -> Call<HeaderText> {
        let mut read = Uia {
            platform: &mut *self.platform,
            element: header,
            window: self.window,
            told: Told::none(),
            headers: self.headers,
            selectable: None,
        };
        let has_text = read.cached().ask(uia::HAS_TEXT).or_fail()?;
        let has_text = flag_of(&has_text) == Some(true);
        if has_text && let Some(told) = told {
            return Ok(HeaderText::Whole(range_text(told.units()).0));
        }
        if has_text && let Some(document) = read.platform.document(header)? {
            let length = TextLength::most(MAX_RANGE_BYTES + 1)?;
            let units = read.platform.text(&document, length)?;
            return Ok(HeaderText::Whole(range_text(&units).0));
        }
        let class_name = read.text::<props::ClassName>()?;
        // File Explorer's items repeat their name as their value, which NVDA's
        // `UIItem` leaves out of their text.
        let value = if class_name.as_deref() == Some("UIItem") {
            None
        } else {
            read.text::<props::Value>()?
        };
        Ok(HeaderText::Parts {
            name: read.text::<props::Name>()?,
            value,
            description: read.text::<props::Description>()?,
            class_name,
        })
    }

    /// Its property `T`, a text.
    fn text<T: Property<Value = String>>(&mut self) -> Call<Option<String>> {
        let property = UiaProperty::of(T::ID).ok_or(CallError::Defect)?;
        Ok(self.read(property)?.and_then(T::take))
    }
}

#[cfg(test)]
mod tests;
