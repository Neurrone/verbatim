//! What an element says by the other elements its cache names: a cell of its
//! table, an item of its selection container, and any of what it controls.

use verbatim_log::{self as log, Category};
use verbatim_model::objects::{ElementKey, RuntimeId};
use verbatim_model::property::{PropertyId, PropertyValue, props};
use verbatim_model::{MAX_RANGE_BYTES, WindowHandle};
use verbatim_protocol::peer::{CachedId, UiaProperty};
use verbatim_windows_calls::api::program::Text;
use verbatim_windows_calls::api::uia::UiaPropertyId;
use verbatim_windows_calls::utf16::Utf16;

use super::asked::alone;
use super::uia_values::{Told, Uia, flag_of, text_of};
use super::{cache_for, uia};
use crate::platform::{Apis, Call, CallError, Platform, ReadsBy, Runs, TextLength, Value};
use crate::text::range_text;

/// The most elements that one element is told to control.
const MOST_CONTROLLED: usize = 16;

/// The properties that a header with no text pattern has its text of.
fn basic_text() -> impl Iterator<Item = UiaProperty> {
    [PropertyId::Name, PropertyId::Value, PropertyId::Description]
        .into_iter()
        .filter_map(UiaProperty::of)
}

/// What is cached of a header to tell its text.
pub(super) fn header_cache() -> Vec<UiaPropertyId> {
    let has_text = CachedId::of_type::<props::HasTextPattern>().into();
    cache_for(&basic_text().chain([has_text]).collect::<Vec<_>>())
}

/// The headers that programs read, each once, by its runtime id: its element with
/// [`header_cache`] cached, and its text pattern's text.
#[derive(Debug)]
pub(super) struct Headers<E>(Vec<(ElementKey, (E, Text))>);

impl<E> Headers<E> {
    pub(super) const fn none() -> Self {
        Self(Vec::new())
    }

    /// Reads every header of `cells`, elements in `window`, that `asked` needs and
    /// that is not read yet, by one program, or more where one has no room for
    /// all. One that is not read so, and all where no program runs, are left to
    /// [`Uia::header_text`]'s calls, as is what failed of a cell.
    pub(super) fn read<'c, P: Apis<Element = E>>(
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

/// `texts` with spaces between, those with none left out.
fn joined(mut texts: Vec<String>) -> String {
    texts.retain(|text| !text.is_empty());
    texts.join(" ")
}

impl<P: Apis> Uia<'_, P> {
    /// The runtime id of the grid the element is a cell of, none for one that
    /// is no cell. NVDA catches no failure of it
    /// (`NVDAObjects/UIA/__init__.py` 2322 to 2334), and fills the grid's cache
    /// first, for an object it makes of it; the id needs none.
    pub(super) fn containing_grid(&mut self) -> Call<Option<RuntimeId>> {
        let named = self
            .platform
            .cached_elements(self.element, uia::CONTAINING_GRID);
        let Some(grid) = alone(named)?.and_then(|named| named.into_iter().next()) else {
            return Ok(None);
        };
        alone(self.platform.runtime_id(&grid)).map(|id| Some(id.into()))
    }

    /// How many items are selected in the element's selection container, by one call
    /// on it; none for an element that names none, or whose container has no such
    /// count (`NVDAObjects/UIA/__init__.py` 1718 to 1745). A program would take as
    /// many: one to fill the element's cache, and itself (Claude, 2026-12-25).
    pub(super) fn selected_in_container(&mut self) -> Call<Option<u32>> {
        let named = self
            .platform
            .cached_elements(self.element, uia::SELECTION_CONTAINER);
        let Some(container) = alone(named)?.and_then(|named| named.into_iter().next()) else {
            return Ok(None);
        };
        let container = alone(self.platform.refresh(&container, &[uia::SELECTED_COUNT]))?;
        let mut read = Uia {
            platform: &mut *self.platform,
            element: &container,
            window: self.window,
            told: Told::none(),
            headers: self.headers,
            selectable: None,
        };
        let count = read.cached().ask(uia::SELECTED_COUNT).or_fail()?;
        Ok(if let Value::I4(count) = count {
            u32::try_from(count).ok()
        } else {
            None
        })
    }

    /// The runtime id of each element the element controls, none when it names
    /// none. One that failed, or has gone, fails the property.
    ///
    /// NVDA uses it to tell whether an item just selected is inside something the
    /// focus controls, and tries each element named until one holds it
    /// (`NVDAObjects/__init__.py` 1314 to 1326), so any of them may matter. A
    /// field names the one or two parts of its suggestions, and each id is a
    /// call at every focus: past [`MOST_CONTROLLED`] the rest are left out, with
    /// a log line, so that no program's list holds up its focus (Claude,
    /// 2026-12-25).
    pub(super) fn controller_for(&mut self) -> Call<Option<Vec<RuntimeId>>> {
        let named = self
            .platform
            .cached_elements(self.element, uia::CONTROLLER_FOR);
        let named = alone(named)?.unwrap_or_default();
        if named.len() > MOST_CONTROLLED {
            log::handled!(
                Category::Events,
                named = named.len(),
                read = MOST_CONTROLLED,
                "an element controls more elements than are read; the rest are left out"
            );
        }
        let ids = named
            .iter()
            .take(MOST_CONTROLLED)
            .map(|element| alone(self.platform.runtime_id(element)).map(RuntimeId::from));
        let ids = ids.collect::<Call<Vec<_>>>()?;
        Ok((!ids.is_empty()).then_some(ids))
    }

    /// The texts of the headers `items` names, but the element itself, with
    /// spaces between, those with none left out; none when it has no such
    /// property. NVDA catches no failure of a header
    /// (`NVDAObjects/UIA/__init__.py` 2257 to 2309), so one that failed, or has
    /// gone, fails the text and leaves the cell's other properties.
    pub(super) fn header_text(&mut self, items: UiaPropertyId) -> Call<Option<String>> {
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
        Ok(Some(joined(texts)))
    }

    /// All the text of another element, as NVDA's text info of the whole
    /// object is: its text pattern's, else its name, value and description
    /// (`NVDAObjects/__init__.py` 1450 to 1463). One call fills what it reads.
    fn text_of(&mut self, header: &P::Element) -> Call<String> {
        let header = self.platform.refresh(header, &header_cache())?;
        self.text_in(&header, None)
    }

    /// The same of a header with [`header_cache`] cached, `told` its text pattern's
    /// text where a program read it.
    fn text_in(&mut self, header: &P::Element, told: Option<&Utf16>) -> Call<String> {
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
            return Ok(range_text(told.units()).0);
        }
        if has_text && let Some(document) = read.platform.document(header)? {
            let length = TextLength::most(MAX_RANGE_BYTES + 1)?;
            let units = read.platform.text(&document, length)?;
            return Ok(range_text(&units).0);
        }
        // File Explorer's items repeat their name as their value, which NVDA's
        // `UIItem` leaves out of their text.
        let item = text_of(read.cached().ask(uia::CLASS_NAME).or_fail()?) == "UIItem";
        let mut all = Vec::new();
        for property in basic_text() {
            if item && property.id() == PropertyId::Value {
                continue;
            }
            if let Some(PropertyValue::Text(text)) = read.read(property)?
                && !text.trim().is_empty()
            {
                all.push(text);
            }
        }
        Ok(all.join(" "))
    }
}
