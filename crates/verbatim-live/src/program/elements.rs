//! The elements that a program answers: each with its cache filled, read a last
//! time, and what it does not have told, so that no default is taken for an
//! answer of the application ([`verbatim_uia::lack_told`]).
//!
//! A property of a pattern costs an element nothing: the program caches beside
//! it whether the pattern is there. One that only the element can tell is asked
//! in the last read, by which one that has gone is found too: filling its cache
//! fails no instruction.

use std::sync::Arc;

use verbatim_model::MAX_RANGE_BYTES;
use verbatim_recording::utf16::Utf16;
use verbatim_uia::{ById, LackTold, lack_told, told_by_program};
use verbatim_uia_rops::{Builder, Comparison, Reg, TypeTest, Value, kind};
use verbatim_windows_calls::api::program::{Beside, Header};
use verbatim_windows_calls::api::uia::UiaPropertyId;
use windows::Win32::UI::Accessibility::{
    UIA_ComboBoxControlTypeId, UIA_ControlTypePropertyId, UIA_IsReadOnlyAttributeId,
    UIA_IsTableItemPatternAvailablePropertyId, UIA_IsTextPatternAvailablePropertyId,
    UIA_IsValuePatternAvailablePropertyId, UIA_NamePropertyId, UIA_PROPERTY_ID,
    UIA_RuntimeIdPropertyId, UIA_SelectionSelectionPropertyId,
    UIA_TableItemColumnHeaderItemsPropertyId, UIA_TableItemRowHeaderItemsPropertyId,
    UIA_ValueIsReadOnlyPropertyId, UIA_ValueValuePropertyId,
};

type List = Reg<kind::Array>;

/// How the elements of one program are filled and told, by the properties asked
/// of them.
#[derive(Debug)]
pub struct Elements {
    request: Reg<kind::CacheRequest>,
    asked: Vec<i32>,
    /// Whether each is asked if its text's document is read-only.
    read_only: bool,
    /// Whether the name of the item selected in a combo box is read.
    selected: bool,
    /// How each header of a cell is filled, where its headers are read.
    headers: Option<Box<Self>>,
}

/// The most headers read of a cell in each direction; the text of one that has
/// more is read by calls (Claude, 2026-12-25).
const MOST_HEADERS: i32 = 4;

/// What telling whether an element says anything by others executes at most.
const BESIDE: i32 = 24;
/// The name of the item selected in it.
const SELECTED: i32 = 24;
/// A list of headers.
const HEADERS: i32 = 28;
/// A header, but for what it lacks.
const HEADER: i32 = 36;

/// What is read of a cell or a combo box by other elements, `headers` what is
/// asked of a header.
fn beside(headers: &[UiaPropertyId]) -> i32 {
    let header = HEADER.saturating_add(each(headers));
    let list = HEADERS.saturating_add(header.saturating_mul(MOST_HEADERS));
    SELECTED.saturating_add(list.saturating_mul(2))
}

/// Whether `properties` are read with the name of a combo box's selected item:
/// one with no `Value` pattern has it as its value (`ComboBoxWithoutValuePattern`,
/// `NVDAObjects/UIA/__init__.py` 2746 to 2766).
fn reads_selected(properties: &[UiaPropertyId]) -> bool {
    let has = |property: UIA_PROPERTY_ID| properties.contains(&UiaPropertyId(property.0));
    has(UIA_ValueValuePropertyId) && has(UIA_IsValuePatternAvailablePropertyId)
}

/// What asking whether an element's document is read-only executes at most.
const READ_ONLY: i32 = 24;

/// Whether `properties` are read with whether a text is read-only: of one whose
/// value does not say, its document's attribute does
/// (`_getReadOnlyState`, `NVDAObjects/UIA/__init__.py` 2105 to 2119).
fn reads_document(properties: &[UiaPropertyId]) -> bool {
    let has = |property: UIA_PROPERTY_ID| properties.contains(&UiaPropertyId(property.0));
    has(UIA_ValueIsReadOnlyPropertyId) && has(UIA_IsTextPatternAvailablePropertyId)
}

/// Of `properties`, those the program asks each element whether it has.
fn asked(properties: &[UiaPropertyId]) -> Vec<i32> {
    let ids: Vec<i32> = properties.iter().map(|property| property.0).collect();
    told_by_program(&ids)
}

/// What tells of the patterns of `properties`, each once, but for one asked.
fn patterns(properties: &[UiaPropertyId]) -> Vec<i32> {
    let mut all = Vec::new();
    for property in properties {
        if let LackTold::ByPattern(available) = lack_told(property.0)
            && !all.contains(&available)
            && !properties.contains(&UiaPropertyId(available))
        {
            all.push(available);
        }
    }
    all
}

fn times(most: i32, many: usize) -> i32 {
    most.saturating_mul(i32::try_from(many).unwrap_or(i32::MAX))
}

/// Whether `properties` are read with what an element says by others.
fn says_by_others(properties: &[UiaPropertyId]) -> bool {
    let headers = [
        UIA_TableItemRowHeaderItemsPropertyId,
        UIA_TableItemColumnHeaderItemsPropertyId,
    ];
    let headers = headers.map(|property| UiaPropertyId(property.0));
    reads_selected(properties) || properties.iter().any(|asked| headers.contains(asked))
}

/// What the requests of `properties` and of `headers` execute, once in a program.
#[must_use]
pub fn once(properties: &[UiaPropertyId], headers: &[UiaPropertyId]) -> i32 {
    let request = |properties: &[UiaPropertyId]| {
        let cached = properties.len().saturating_add(patterns(properties).len());
        times(2, cached).saturating_add(times(1, asked(properties).len()))
    };
    request(properties)
        .saturating_add(request(headers))
        .saturating_add(times(BESIDE, usize::from(says_by_others(properties))))
}

/// What telling what it lacks, whether it is read-only and whether it says anything
/// by others adds to an element's last read.
#[must_use]
pub fn each(properties: &[UiaPropertyId]) -> i32 {
    // The first is the last read itself.
    let lacks = times(3, asked(properties).len()).saturating_sub(1).max(0);
    lacks
        .saturating_add(times(READ_ONLY, usize::from(reads_document(properties))))
        .saturating_add(times(BESIDE, usize::from(says_by_others(properties))))
}

impl Elements {
    /// Emits the request of `properties`, and of `headers` where any are named.
    pub fn new(b: &mut Builder, properties: &[UiaPropertyId], headers: &[UiaPropertyId]) -> Self {
        let headers = (!headers.is_empty()).then(|| Box::new(Self::new(b, headers, &[])));
        let request = b.new_cache_request();
        let ids = properties.iter().map(|property| property.0);
        for id in ids.chain(patterns(properties)) {
            b.cache_request_add_property(request, id);
        }
        Self {
            request,
            asked: asked(properties),
            read_only: reads_document(properties),
            selected: reads_selected(properties),
            headers,
        }
    }

    /// Emits the fill of an element's cache.
    pub fn fill(&self, b: &mut Builder, element: Reg<kind::Element>) {
        b.populate_cache(element, self.request);
    }

    /// Emits the last read of each of `elements`, null put in the place of one
    /// that has gone, and what each lacks added to `lacks`, for [`answered`].
    /// Whether the document of its text is read-only is added to `read_only`: null
    /// where that is not asked, or the code its read failed with.
    pub fn read_again(&self, b: &mut Builder, elements: List, lacks: List, read_only: List) {
        let (one, at) = (b.uint(1), b.new_uint(0));
        let count = b.array_size(elements);
        b.while_(
            |b| b.compare(at, count, Comparison::LessThan),
            |b| {
                // One caught read for all, taken up again after one that fails.
                b.try_catch(
                    |b| {
                        b.while_(
                            |b| b.compare(at, count, Comparison::LessThan),
                            |b| {
                                let element = b.array_get_at(elements, at).assume();
                                self.ask(b, element, lacks);
                                self.document(b, element, read_only);
                                b.add_assign(at, one);
                            },
                        );
                    },
                    |b, _| {
                        let (none, no) = (b.new_null(), b.bool(false));
                        b.array_set_at(elements, at, none);
                        b.array_append(read_only, none);
                        for _ in &self.asked {
                            b.array_append(lacks, no);
                        }
                        b.add_assign(at, one);
                    },
                );
            },
        );
    }

    fn ask(&self, b: &mut Builder, element: Reg<kind::Element>, lacks: List) {
        if self.asked.is_empty() {
            let _ = b.property_or_default(element, UIA_ControlTypePropertyId.0);
        }
        let ignore_default = b.bool(true);
        // All are read before the first is told, so that a read that fails
        // leaves nothing told of its element.
        let values: Vec<_> = (self.asked.iter())
            .map(|id| {
                let id = b.int(*id);
                b.get_property_value(element, id, ignore_default)
            })
            .collect();
        for value in values {
            let lacking = b.is(TypeTest::NotSupported, value);
            b.array_append(lacks, lacking);
        }
    }

    /// Adds whether the document of the element's own text is read-only, which it
    /// is when only a part of it is. It fails nothing but its own answer.
    fn document(&self, b: &mut Builder, element: Reg<kind::Element>, read_only: List) {
        let told = if self.read_only {
            document(b, element)
        } else {
            b.new_null()
        };
        b.array_append(read_only, told);
    }

    /// Adds to `out` what each of `elements` says by others: null for one that says
    /// nothing so, for one read of which failed, and where `left` has no room for it,
    /// or a list of its selected item's name, its row and its column headers.
    /// `headers` is what is asked of a header.
    pub fn beside(
        &self,
        b: &mut Builder,
        elements: List,
        out: List,
        (left, headers): (Reg<kind::Int>, &[UiaPropertyId]),
    ) {
        if self.headers.is_none() && !self.selected {
            return;
        }
        let most = b.int(beside(headers));
        let (one, at) = (b.uint(1), b.new_uint(0));
        let count = b.array_size(elements);
        b.while_(
            |b| b.compare(at, count, Comparison::LessThan),
            |b| {
                let told = b.new_null();
                b.try_catch(
                    |b| {
                        let element = b.array_get_at(elements, at).assume();
                        let combo = self.selects(b, element);
                        let cell = b.property_or_default(
                            element,
                            UIA_IsTableItemPatternAvailablePropertyId.0,
                        );
                        let cell = cell.assume();
                        let says = b.or(combo, cell);
                        let room = b.compare(left, most, Comparison::GreaterThan);
                        let says = b.and(says, room);
                        b.if_(says, |b| {
                            b.subtract_assign(left, most);
                            let all = b.new_array();
                            let selected = b.new_null();
                            b.if_(combo, |b| {
                                let name = selected_name(b, element);
                                b.set(selected, name);
                            });
                            b.array_append(all, selected);
                            for items in [
                                UIA_TableItemRowHeaderItemsPropertyId,
                                UIA_TableItemColumnHeaderItemsPropertyId,
                            ] {
                                let headers = b.new_null();
                                b.if_(cell, |b| {
                                    let told = self.headers_of(b, element, items.0);
                                    b.set(headers, told);
                                });
                                b.array_append(all, headers);
                            }
                            b.set(told.assume(), all);
                        });
                    },
                    |_, _| {},
                );
                b.array_append(out, told);
                b.add_assign(at, one);
            },
        );
    }

    /// Whether `element` is a combo box with no `Value` pattern, false where that
    /// is not asked.
    fn selects(&self, b: &mut Builder, element: Reg<kind::Element>) -> Reg<kind::Bool> {
        if !self.selected {
            return b.new_bool(false);
        }
        let control_type = b.property_or_default(element, UIA_ControlTypePropertyId.0);
        let combo = b.int(UIA_ComboBoxControlTypeId.0);
        let combo = b.equal(control_type.assume(), combo);
        let valued = b.property_or_default(element, UIA_IsValuePatternAvailablePropertyId.0);
        let unvalued = b.not(valued.assume());
        b.and(combo, unvalued)
    }

    /// The headers that `items` names of `element` but itself, known by its runtime
    /// id: a list of its element, its text
    /// pattern's text or null, and what it lacks for each; null where they are not
    /// asked, or are none or too many.
    fn headers_of(
        &self,
        b: &mut Builder,
        element: Reg<kind::Element>,
        items: i32,
    ) -> Reg<kind::Any> {
        let told = b.new_null();
        let Some(request) = &self.headers else {
            return told;
        };
        let items = b.property_or_default(element, items);
        let own = b.property_or_default(element, UIA_RuntimeIdPropertyId.0);
        let (named, known) = (b.is(TypeTest::Array, items), b.is(TypeTest::Array, own));
        let named = b.and(named, known);
        let own = b.stringify(own);
        b.if_(named, |b| {
            let items: List = items.assume();
            let (count, most) = (b.array_size(items), b.uint(MOST_HEADERS.unsigned_abs()));
            let few = b.compare(count, most, Comparison::LessThanOrEqual);
            b.if_(few, |b| {
                let all = b.new_array();
                let (one, at) = (b.uint(1), b.new_uint(0));
                b.while_(
                    |b| b.compare(at, count, Comparison::LessThan),
                    |b| {
                        let header = b.array_get_at(items, at).assume();
                        let id = b.property_or_default(header, UIA_RuntimeIdPropertyId.0);
                        let id = b.stringify(id);
                        let other = b.not_equal(id, own);
                        b.if_(other, |b| {
                            request.fill(b, header);
                            let (entry, text) = (b.new_array(), b.new_null());
                            let has_text = UIA_IsTextPatternAvailablePropertyId.0;
                            let has_text = b.property_or_default(header, has_text).assume();
                            b.if_(has_text, |b| {
                                let pattern = b.get_text_pattern(header, false);
                                let document = b.text_pattern_get_document_range(pattern);
                                let limit = b.int(HEADER_TEXT);
                                let read = b.text_range_get_text(document, limit);
                                b.set(text.assume(), read);
                            });
                            b.array_append(entry, header);
                            b.array_append(entry, text);
                            request.ask(b, header, entry);
                            b.array_append(all, entry);
                        });
                        b.add_assign(at, one);
                    },
                );
                b.set(told.assume(), all);
            });
        });
        told
    }
}

/// The most of a header's text that is read: a unit past what a reader keeps.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::as_conversions,
    reason = "a small constant"
)]
const HEADER_TEXT: i32 = (MAX_RANGE_BYTES + 1) as i32;

/// The name of the first item selected in `element`, false where none is.
pub fn selected_name(b: &mut Builder, element: Reg<kind::Element>) -> Reg<kind::Any> {
    let name = b.new_null();
    let none = b.bool(false);
    b.set(name.assume(), none);
    let items = b.property_or_default(element, UIA_SelectionSelectionPropertyId.0);
    let named = b.is(TypeTest::Array, items);
    b.if_(named, |b| {
        let items: List = items.assume();
        let (first, count) = (b.uint(0), b.array_size(items));
        let any = b.compare(count, first, Comparison::GreaterThan);
        b.if_(any, |b| {
            let item = b.array_get_at(items, first).assume();
            let read = b.property_or_default(item, UIA_NamePropertyId.0);
            b.set(name, read);
        });
    });
    name
}

/// Whether the document of `element`'s own text is read-only: null where its value
/// says whether it is, or it has no text, and the code its read failed with.
pub fn document(b: &mut Builder, element: Reg<kind::Element>) -> Reg<kind::Any> {
    let told = b.new_null();
    b.try_catch(
        |b| {
            let by_value = UIA_IsValuePatternAvailablePropertyId.0;
            let by_value = b.property_or_default(element, by_value).assume();
            let has_text = UIA_IsTextPatternAvailablePropertyId.0;
            let has_text = b.property_or_default(element, has_text).assume();
            let silent = b.not(by_value);
            let asks = b.and(silent, has_text);
            b.if_(asks, |b| {
                let text = b.get_text_pattern(element, false);
                let document = b.text_pattern_get_document_range(text);
                let attribute = b.int(UIA_IsReadOnlyAttributeId.0);
                let value = b.text_range_get_attribute_value(document, attribute);
                let says = b.is(TypeTest::Bool, value);
                b.set(told, value);
                let unsaid = b.not(says);
                b.if_(unsaid, |b| {
                    let in_part = b.is(TypeTest::MixedAttribute, value);
                    b.set(told.assume(), in_part);
                });
            });
        },
        |b, status| b.set(told.assume(), status),
    );
    told
}

/// What a program answered that an element says by others, `headers` what was asked
/// of a header, each held as `held` does. None when it is not what
/// [`Elements::beside`] makes.
pub fn beside_answered<E>(
    told: Value,
    headers: &[UiaPropertyId],
    held: &dyn Fn(ById) -> E,
) -> Option<Beside<E>> {
    if matches!(told, Value::Null) {
        return Some(Beside::NONE);
    }
    let Value::Array(told) = told else {
        return None;
    };
    let [selected, rows, columns] = <[Value; 3]>::try_from(told).ok()?;
    let headers = |told: Value| {
        if let Value::Array(all) = told {
            let each = all.into_iter().map(|told| header(told, headers, held));
            return each.collect::<Option<Vec<_>>>().map(Some);
        }
        matches!(told, Value::Null).then_some(None)
    };
    Some(Beside {
        selected: (!matches!(selected, Value::Null)).then(|| super::attribute(selected)),
        rows: headers(rows)?,
        columns: headers(columns)?,
    })
}

fn header<E>(
    told: Value,
    properties: &[UiaPropertyId],
    held: &dyn Fn(ById) -> E,
) -> Option<Header<E>> {
    let Value::Array(told) = told else {
        return None;
    };
    let mut told = told.into_iter();
    let (element, text) = (told.next()?, told.next()?);
    let lacks: Vec<_> = told.collect();
    let element = answered(vec![element], &lacks, properties)?.pop()??;
    let text = if let Value::String(units) = text {
        Some(Utf16::new(units))
    } else if matches!(text, Value::Null) {
        None
    } else {
        return None;
    };
    Some(Header {
        element: held(element),
        text,
    })
}

/// The elements that a program answered, none for one that has gone, each told
/// what it lacks of `properties`. None when the lists are not what
/// [`Elements::read_again`] makes.
#[must_use]
pub fn answered(
    elements: Vec<Value>,
    lacks: &[Value],
    properties: &[UiaPropertyId],
) -> Option<Vec<Option<ById>>> {
    let ids: Arc<[i32]> = properties.iter().map(|property| property.0).collect();
    let asked = asked(properties);
    if lacks.len() != elements.len().checked_mul(asked.len())? {
        return None;
    }
    let mut lacks = lacks.iter();
    let mut all = Vec::with_capacity(elements.len());
    for element in elements {
        let told = lacks.by_ref().take(asked.len()).map(|told| {
            if let Value::Bool(told) = told {
                Some(*told)
            } else {
                None
            }
        });
        let told: Vec<bool> = told.collect::<Option<_>>()?;
        all.push(if let Value::Element(element) = element {
            Some(ById::answered(element, &ids, &told)?)
        } else if matches!(element, Value::Null) {
            None
        } else {
            return None;
        });
    }
    Some(all)
}
