//! The elements that a program answers: each with its cache filled, read a last
//! time, and what it does not have told, so that no default is taken for an
//! answer of the application ([`verbatim_uia::lack_told`]).
//!
//! A property of a pattern costs an element nothing: the program caches beside
//! it whether the pattern is there. One that only the element can tell is asked
//! in the last read, by which one that has gone is found too: filling its cache
//! fails no instruction.

use std::sync::Arc;

use verbatim_uia::{ById, LackTold, lack_told};
use verbatim_uia_rops::{Builder, Comparison, Reg, TypeTest, Value, kind};
use verbatim_windows_calls::api::uia::UiaPropertyId;
use windows::Win32::UI::Accessibility::UIA_ControlTypePropertyId;

type List = Reg<kind::Array>;

/// How the elements of one program are filled and told, by the properties asked
/// of them.
#[derive(Debug)]
pub struct Elements {
    request: Reg<kind::CacheRequest>,
    asked: Vec<i32>,
}

/// Of `properties`, those the program asks each element whether it has.
fn asked(properties: &[UiaPropertyId]) -> Vec<i32> {
    let ids = properties.iter().map(|property| property.0);
    ids.filter(|id| lack_told(*id) == LackTold::ByProgram)
        .collect()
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

/// What telling what it lacks adds to an element's last read.
#[must_use]
pub fn each(properties: &[UiaPropertyId]) -> i32 {
    // The first is the last read itself.
    times(3, asked(properties).len()).saturating_sub(1).max(0)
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
        }
    }

    /// Emits the fill of an element's cache.
    pub fn fill(&self, b: &mut Builder, element: Reg<kind::Element>) {
        b.populate_cache(element, self.request);
    }

    /// Emits the last read of each of `elements`, null put in the place of one
    /// that has gone, and what each lacks added to `lacks`, for [`answered`].
    pub fn read_again(&self, b: &mut Builder, elements: List, lacks: List) {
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
                                b.add_assign(at, one);
                            },
                        );
                    },
                    |b, _| {
                        let (none, no) = (b.new_null(), b.bool(false));
                        b.array_set_at(elements, at, none);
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
            let _ = b.property(element, UIA_ControlTypePropertyId.0);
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
        let mut lacking = Vec::new();
        for (id, told) in asked.iter().zip(lacks.by_ref().take(asked.len())) {
            let Value::Bool(told) = told else {
                return None;
            };
            if *told {
                lacking.push(*id);
            }
        }
        all.push(if let Value::Element(element) = element {
            Some(ById::answered(element, &ids, lacking))
        } else if matches!(element, Value::Null) {
            None
        } else {
            return None;
        });
    }
    Some(all)
}
