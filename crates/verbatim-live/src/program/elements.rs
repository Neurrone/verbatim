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
use verbatim_windows_calls::api::program::Header;
use verbatim_windows_calls::api::uia::UiaPropertyId;
use windows::Win32::UI::Accessibility::{
    UIA_ComboBoxControlTypeId, UIA_ControlTypePropertyId, UIA_IsReadOnlyAttributeId,
    UIA_IsTextPatternAvailablePropertyId, UIA_IsValuePatternAvailablePropertyId,
    UIA_NamePropertyId, UIA_PROPERTY_ID, UIA_SelectionSelectionPropertyId,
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
}

/// What telling whether an element is a combo box with no value executes at most.
const COMBO: i32 = 24;
/// The name of the item selected in one.
const SELECTED: i32 = 24;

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

/// What the request of `properties` executes, once in a program.
#[must_use]
pub fn once(properties: &[UiaPropertyId]) -> i32 {
    let cached = properties.len().saturating_add(patterns(properties).len());
    times(2, cached)
        .saturating_add(times(1, asked(properties).len()))
        .saturating_add(times(COMBO, usize::from(reads_selected(properties))))
}

/// What telling what it lacks, whether it is read-only and whether it has a
/// selected item to name adds to an element's last read.
#[must_use]
pub fn each(properties: &[UiaPropertyId]) -> i32 {
    // The first is the last read itself.
    let lacks = times(3, asked(properties).len()).saturating_sub(1).max(0);
    lacks
        .saturating_add(times(READ_ONLY, usize::from(reads_document(properties))))
        .saturating_add(times(COMBO, usize::from(reads_selected(properties))))
}

impl Elements {
    /// Emits the request of `properties`.
    pub fn new(b: &mut Builder, properties: &[UiaPropertyId]) -> Self {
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

    /// Adds to `out` the name of the item selected in each of `elements` that is a
    /// combo box with no value: null for any other, for one read of which failed,
    /// and where `left` has no room for it.
    pub fn name_selected(&self, b: &mut Builder, elements: List, out: List, left: Reg<kind::Int>) {
        if !self.selected {
            return;
        }
        let most = b.int(SELECTED);
        let (one, at) = (b.uint(1), b.new_uint(0));
        let count = b.array_size(elements);
        b.while_(
            |b| b.compare(at, count, Comparison::LessThan),
            |b| {
                let told = b.new_null();
                b.try_catch(
                    |b| {
                        let element = b.array_get_at(elements, at).assume();
                        let combo = selects(b, element);
                        let room = b.compare(left, most, Comparison::GreaterThan);
                        let says = b.and(combo, room);
                        b.if_(says, |b| {
                            b.subtract_assign(left, most);
                            let name = selected_name(b, element);
                            b.set(told, name);
                        });
                    },
                    |_, _| {},
                );
                b.array_append(out, told);
                b.add_assign(at, one);
            },
        );
    }
}

/// Whether `element` is a combo box with no `Value` pattern.
fn selects(b: &mut Builder, element: Reg<kind::Element>) -> Reg<kind::Bool> {
    let control_type = b.property_or_default(element, UIA_ControlTypePropertyId.0);
    let combo = b.int(UIA_ComboBoxControlTypeId.0);
    let combo = b.equal(control_type.assume(), combo);
    let valued = b.property_or_default(element, UIA_IsValuePatternAvailablePropertyId.0);
    let unvalued = b.not(valued.assume());
    b.and(combo, unvalued)
}

/// Emits the read of each of `headers`: a list for each of its element with
/// `properties` cached, its text pattern's text or null, and what it lacks, for
/// [`header`]; null for one that has gone, or a read of which failed.
pub fn headers(
    b: &mut Builder,
    headers: &[Reg<kind::Element>],
    properties: &[UiaPropertyId],
) -> List {
    let request = Elements::new(b, properties);
    let (all, out) = (b.new_array(), b.new_array());
    for header in headers {
        b.array_append(all, *header);
    }
    let (one, at) = (b.uint(1), b.new_uint(0));
    let count = b.array_size(all);
    b.while_(
        |b| b.compare(at, count, Comparison::LessThan),
        |b| {
            let told = b.new_null();
            b.try_catch(
                |b| {
                    let header = b.array_get_at(all, at).assume();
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
                    b.set(told.assume(), entry);
                },
                |_, _| {},
            );
            b.array_append(out, told);
            b.add_assign(at, one);
        },
    );
    b.add_to_results(out)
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

/// A header that [`headers`] answered, with its text, none for one that was not
/// read. None when it is not what that makes.
pub fn header<E>(
    told: Value,
    properties: &[UiaPropertyId],
    held: &dyn Fn(ById) -> E,
) -> Option<Header<E>> {
    if matches!(told, Value::Null) {
        return Some(None);
    }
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
    Some(Some((held(element), text)))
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
