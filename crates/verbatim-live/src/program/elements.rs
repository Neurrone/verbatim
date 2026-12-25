//! The elements that a program answers: each with its cache filled, read a last
//! time, and what it does not have told, so that no default is taken for an
//! answer of the application ([`verbatim_uia::lack_told`]).
//!
//! A property of a pattern costs an element nothing: the program caches beside
//! it whether the pattern is there. One that only the element can tell is asked
//! in the last read, by which one that has gone is found too: filling its cache
//! fails no instruction.

use std::sync::Arc;

use verbatim_uia::{ById, LackTold, lack_told, told_by_program};
use verbatim_uia_rops::{Builder, Comparison, Reg, TypeTest, Value, kind};
use verbatim_windows_calls::api::uia::UiaPropertyId;
use windows::Win32::UI::Accessibility::{
    UIA_ControlTypePropertyId, UIA_IsReadOnlyAttributeId, UIA_IsTextPatternAvailablePropertyId,
    UIA_IsValuePatternAvailablePropertyId, UIA_PROPERTY_ID, UIA_ValueIsReadOnlyPropertyId,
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

/// What the request executes for `properties`, once in a program.
#[must_use]
pub fn once(properties: &[UiaPropertyId]) -> i32 {
    let cached = properties.len().saturating_add(patterns(properties).len());
    times(2, cached).saturating_add(times(1, asked(properties).len()))
}

/// What telling what it lacks, and whether it is read-only, adds to an element's last read.
#[must_use]
pub fn each(properties: &[UiaPropertyId]) -> i32 {
    // The first is the last read itself.
    let lacks = times(3, asked(properties).len()).saturating_sub(1).max(0);
    lacks.saturating_add(times(READ_ONLY, usize::from(reads_document(properties))))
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
        let told = b.new_null();
        if self.read_only {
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
        }
        b.array_append(read_only, told);
    }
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
