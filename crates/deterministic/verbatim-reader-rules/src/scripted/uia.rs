//! The answers a test scripts for UI Automation's calls.

use std::fmt::Debug;

use serde::Serialize;
use verbatim_model::WindowHandle;
use verbatim_model::objects::ElementKey;
use verbatim_windows_calls::api::Call;
use verbatim_windows_calls::api::uia::{
    CachedFailure, ElementsOr, Endpoint, TextUnit, TreeStep, UiaAttributeId, UiaCacheCall, UiaCall,
    UiaPropertyId,
};
use verbatim_windows_calls::object::ObjectId;
use verbatim_windows_calls::raw::Raw;
use verbatim_windows_calls::utf16::Utf16;

use super::{By, Script, el, raw};
use crate::platform::{Access, Call as Answer, Condition, TextLength, Value};

/// The read of `element`'s cache for `property`.
fn cached_call(element: &'static str, property: UiaPropertyId, ignore_default: bool) -> Call {
    Call::UiaCache(UiaCacheCall::Cached {
        element: el(element),
        property,
        ignore_default,
    })
}

/// The answer of a cache for a property at which its element went.
const fn went() -> Result<Raw, CachedFailure> {
    const UIA_E_ELEMENTNOTAVAILABLE: i32 = 0x8004_0201_u32.cast_signed();
    Err(CachedFailure::Failed(UIA_E_ELEMENTNOTAVAILABLE))
}

impl Script {
    /// `element` caches `value` of `property`: a fact of the world, which
    /// no call need read.
    #[track_caller]
    pub(crate) fn caches(
        &mut self,
        element: &'static str,
        property: UiaPropertyId,
        value: &Value,
    ) -> &mut Self {
        let fact = self.world_fact(format!("{element} caches {}: {value:?}", property.0));
        for ignore_default in [false, true] {
            let call = Call::UiaCache(UiaCacheCall::Cached {
                element: el(element),
                property,
                ignore_default,
            });
            self.put_soft(fact, &call, &Ok::<_, i32>(raw(value)));
        }
        self
    }

    /// `element`'s cache was filled by a request of `cache`, as live: a read of
    /// a property outside it is the reader's defect, whatever `element` caches
    /// of it, and one in it that no fact speaks of is absent.
    pub(crate) fn requested(&mut self, element: ObjectId, cache: &[UiaPropertyId]) -> &mut Self {
        self.requested.insert(element, cache.to_vec());
        self
    }

    /// `element`'s cache, read for `property`, which its request did not
    /// hold: a defect of the reader's, the one a cached read can make.
    #[track_caller]
    pub(crate) fn not_requested(
        &mut self,
        element: &'static str,
        property: UiaPropertyId,
    ) -> &mut Self {
        let fact = self.fact(format!("{element} did not request {property}"));
        for ignore_default in [false, true] {
            let call = Call::UiaCache(UiaCacheCall::Cached {
                element: el(element),
                property,
                ignore_default,
            });
            let answer = Err::<Raw, _>(CachedFailure::NotRequested);
            self.put(fact, &call, &answer);
        }
        self
    }

    /// `element`'s cache, read for `property`, at which `element` went as the
    /// cache was filled.
    #[track_caller]
    pub(crate) fn cached_gone(
        &mut self,
        element: &'static str,
        property: UiaPropertyId,
    ) -> &mut Self {
        let fact = self.fact(format!("{element} went at {property}"));
        for ignore_default in [false, true] {
            let call = cached_call(element, property, ignore_default);
            self.put(fact, &call, &went());
        }
        self
    }

    /// [`Self::cached_gone`], for a loop over properties, some of which a read
    /// asks nothing of.
    #[track_caller]
    pub(crate) fn cached_gone_if_read(
        &mut self,
        element: &'static str,
        property: UiaPropertyId,
    ) -> &mut Self {
        let fact = self.world_fact(format!("{element} went at {property}"));
        for ignore_default in [false, true] {
            let call = cached_call(element, property, ignore_default);
            self.put_soft(fact, &call, &went());
        }
        self
    }

    /// The focus, read with `cache` cached.
    #[track_caller]
    pub(crate) fn focused(
        &mut self,
        cache: &[UiaPropertyId],
        answer: Answer<ObjectId>,
    ) -> &mut Self {
        let fact = self.fact(format!("focused({cache:?}): {answer:?}"));
        let request = self.request(cache);
        let answer = Self::result(By::Uia, answer);
        self.put(fact, &Call::Uia(UiaCall::Focused { request }), &answer);
        self
    }

    /// `window`'s element, read with `cache` cached.
    #[track_caller]
    pub(crate) fn window_element(
        &mut self,
        window: WindowHandle,
        cache: &[UiaPropertyId],
        answer: Answer<ObjectId>,
    ) -> &mut Self {
        let fact = self.fact(format!(
            "window_element({}, {cache:?}): {answer:?}",
            window.get()
        ));
        let request = self.request(cache);
        let answer = Self::result(By::Uia, answer);
        let call = Call::Uia(UiaCall::ElementFromHandle { window, request });
        self.put(fact, &call, &answer);
        self
    }

    /// How many times `window`'s element was read with `cache` cached.
    #[track_caller]
    pub(crate) fn element_fetches(
        &mut self,
        window: WindowHandle,
        cache: &[UiaPropertyId],
    ) -> usize {
        let request = self.request(cache);
        self.count(&Call::Uia(UiaCall::ElementFromHandle { window, request }))
    }

    /// `element` read again with `cache` cached.
    #[track_caller]
    pub(crate) fn refresh(
        &mut self,
        element: ObjectId,
        cache: &[UiaPropertyId],
        answer: Answer<ObjectId>,
    ) -> &mut Self {
        let fact = self.fact(format!("refresh({element:?}, {cache:?}): {answer:?}"));
        let request = self.request(cache);
        let answer = Self::result(By::Uia, answer);
        let call = Call::Uia(UiaCall::Refill { element, request });
        self.put(fact, &call, &answer);
        self
    }

    /// `element`'s current `property`.
    #[track_caller]
    pub(crate) fn current(
        &mut self,
        element: ObjectId,
        property: UiaPropertyId,
        access: Access,
        answer: Answer<Value>,
    ) -> &mut Self {
        let fact = self.fact(format!(
            "current({element:?}, {property}, {access:?}): {answer:?}"
        ));
        let answer = Self::result(By::Uia, answer.map(|value| raw(&value)));
        let call = Call::Uia(UiaCall::Current {
            element,
            property,
            ignore_default: access == Access::AbsentIfLacking,
        });
        self.put(fact, &call, &answer);
        self
    }

    /// The elements `element`'s `property` names.
    #[track_caller]
    pub(crate) fn elements(
        &mut self,
        element: ObjectId,
        property: UiaPropertyId,
        answer: Answer<Vec<ObjectId>>,
    ) -> &mut Self {
        let fact = self.fact(format!("elements({element:?}, {property}): {answer:?}"));
        let call = Call::Uia(UiaCall::CurrentElements { element, property });
        match answer {
            Ok(named) if named.is_empty() => {
                let none: Result<ElementsOr<ObjectId>, i32> =
                    Ok(ElementsOr::Value(raw(&Value::Absent)));
                self.put(fact, &call, &none);
            }
            Ok(named) => {
                let answer: Result<_, i32> = Ok(ElementsOr::Elements(named));
                self.put(fact, &call, &answer);
            }
            Err(error) => {
                let answer: Result<ElementsOr<ObjectId>, i32> = Err(Self::code(By::Uia, error));
                self.put(fact, &call, &answer);
            }
        }
        self
    }

    /// The elements `element`'s cached `property` names, `None` when it has no
    /// such property.
    #[track_caller]
    pub(crate) fn cached_elements(
        &mut self,
        element: ObjectId,
        property: UiaPropertyId,
        answer: Answer<Option<Vec<ObjectId>>>,
    ) -> &mut Self {
        let fact = self.fact(format!(
            "cached_elements({element:?}, {property}): {answer:?}"
        ));
        let answer = answer.map(|named| {
            named.map_or_else(
                || ElementsOr::Value(raw(&Value::Absent)),
                ElementsOr::Elements,
            )
        });
        let answer: Result<ElementsOr<ObjectId>, CachedFailure> =
            answer.map_err(|error| CachedFailure::Failed(Self::code(By::Uia, error)));
        let call = Call::Uia(UiaCall::CachedElements { element, property });
        self.put(fact, &call, &answer);
        self
    }

    /// Whether `one` and `other` are the same element.
    #[track_caller]
    pub(crate) fn same(
        &mut self,
        one: ObjectId,
        other: ObjectId,
        answer: Answer<bool>,
    ) -> &mut Self {
        let fact = self.fact(format!("same({one:?}, {other:?}): {answer:?}"));
        let answer = Self::result(By::Uia, answer);
        let call = Call::Uia(UiaCall::CompareElements { one, other });
        self.put(fact, &call, &answer);
        self
    }

    /// `element`'s runtime id.
    #[track_caller]
    pub(crate) fn runtime_id(
        &mut self,
        element: ObjectId,
        answer: Answer<ElementKey>,
    ) -> &mut Self {
        let fact = self.fact(format!("runtime_id({element:?}): {answer:?}"));
        let answer = Self::result(By::Uia, answer.map(|key| key.runtime_id().0.clone()));
        let call = Call::Uia(UiaCall::RuntimeId { element });
        self.put(fact, &call, &answer);
        self
    }

    /// A step from `from` through `view`'s tree, with `cache` cached.
    #[track_caller]
    pub(crate) fn walk(
        &mut self,
        from: ObjectId,
        to: TreeStep,
        view: &Condition,
        cache: &[UiaPropertyId],
        answer: Answer<Option<ObjectId>>,
    ) -> &mut Self {
        let fact = self.fact(format!(
            "walk({from:?}, {to:?}, {view:?}, {cache:?}): {answer:?}"
        ));
        let walker = self.walker(view);
        let request = self.request(cache);
        let answer = Self::result(By::Uia, answer);
        let call = Call::Uia(UiaCall::Walk {
            walker,
            from,
            step: to,
            request,
        });
        self.put(fact, &call, &answer);
        self
    }

    /// `element`'s children in `view`'s tree, with no cache.
    #[track_caller]
    pub(crate) fn children(
        &mut self,
        element: ObjectId,
        view: &Condition,
        answer: Answer<Vec<ObjectId>>,
    ) -> &mut Self {
        let fact = self.fact(format!("children({element:?}, {view:?}): {answer:?}"));
        let view = self.condition(view);
        let request = self.request(&[]);
        let answer = Self::result(By::Uia, answer);
        let call = Call::Uia(UiaCall::ElementChildren {
            element,
            view,
            request,
        });
        self.put(fact, &call, &answer);
        self
    }

    /// `element`'s text pattern, none for `None`, answering `read` of it.
    #[track_caller]
    fn pattern_read<T: Serialize + Debug>(
        &mut self,
        element: ObjectId,
        what: &str,
        answer: Answer<Option<T>>,
        read: impl FnOnce(ObjectId) -> UiaCall,
    ) -> &mut Self {
        let fact = self.fact(format!("{what}({element:?}): {answer:?}"));
        let call = Call::Uia(UiaCall::TextPattern { element });
        match answer {
            Ok(None) => self.put(fact, &call, &Ok::<Option<ObjectId>, i32>(None)),
            Ok(Some(answer)) => {
                let pattern = self.pattern(element);
                self.put(fact, &call, &Ok::<_, i32>(Some(pattern)));
                self.put(fact, &Call::Uia(read(pattern)), &Ok::<_, i32>(answer));
            }
            Err(error) => {
                let code = Self::code(By::Uia, error);
                self.put(fact, &call, &Err::<Option<ObjectId>, i32>(code));
            }
        }
        self
    }

    /// `element`'s document range.
    #[track_caller]
    pub(crate) fn document(
        &mut self,
        element: ObjectId,
        answer: Answer<Option<ObjectId>>,
    ) -> &mut Self {
        self.pattern_read(element, "document", answer, |pattern| {
            UiaCall::DocumentRange { pattern }
        })
    }

    /// `element`'s supported text selection.
    #[track_caller]
    pub(crate) fn supported_selection(
        &mut self,
        element: ObjectId,
        answer: Answer<Option<i32>>,
    ) -> &mut Self {
        self.pattern_read(element, "supported_selection", answer, |pattern| {
            UiaCall::SupportedSelection { pattern }
        })
    }

    /// `element`'s selection.
    #[track_caller]
    pub(crate) fn selection(
        &mut self,
        element: ObjectId,
        answer: Answer<Option<Vec<ObjectId>>>,
    ) -> &mut Self {
        self.pattern_read(element, "selection", answer, |pattern| UiaCall::Selection {
            pattern,
        })
    }

    /// `element`'s visible ranges.
    #[track_caller]
    pub(crate) fn visible(
        &mut self,
        element: ObjectId,
        answer: Answer<Option<Vec<ObjectId>>>,
    ) -> &mut Self {
        self.pattern_read(element, "visible", answer, |pattern| {
            UiaCall::VisibleRanges { pattern }
        })
    }

    /// `range`'s text.
    #[track_caller]
    pub(crate) fn text(
        &mut self,
        range: ObjectId,
        length: TextLength,
        answer: Answer<Vec<u16>>,
    ) -> &mut Self {
        let fact = self.fact(format!("text({range:?}, {length:?}): {answer:?}"));
        let most = match length {
            TextLength::Most(most) => most.signed(),
            TextLength::Whole => -1,
        };
        let answer = Self::result(By::Uia, answer.map(Utf16::new));
        let call = Call::Uia(UiaCall::Text { range, most });
        self.put(fact, &call, &answer);
        self
    }

    /// Where `range`'s `end` lies against `other`'s `other_end`.
    #[track_caller]
    pub(crate) fn compare(
        &mut self,
        range: ObjectId,
        end: Endpoint,
        other: ObjectId,
        other_end: Endpoint,
        answer: Answer<i64>,
    ) -> &mut Self {
        let fact = self.fact(format!(
            "compare({range:?}, {end:?}, {other:?}, {other_end:?}): {answer:?}"
        ));
        let answer = answer
            .map(|order| i32::try_from(order).unwrap_or_else(|_| panic!("an order of {order}")));
        let answer = Self::result(By::Uia, answer);
        let call = Call::Uia(UiaCall::CompareEndpoints {
            range,
            end,
            other,
            other_end,
        });
        self.put(fact, &call, &answer);
        self
    }

    /// `range` expanded to `to`.
    #[track_caller]
    pub(crate) fn expand(
        &mut self,
        range: ObjectId,
        to: TextUnit,
        answer: Answer<ObjectId>,
    ) -> &mut Self {
        let fact = self.fact(format!("expand({range:?}, {to:?}): {answer:?}"));
        let call = Call::Uia(UiaCall::ExpandToEnclosingUnit { range, unit: to });
        let made = answer.as_ref().ok().copied();
        let answer = Self::result(By::Uia, answer.map(drop));
        self.change(fact, &call, &answer, made);
        self
    }

    /// `range` moved by `count` units of `by`.
    #[track_caller]
    pub(crate) fn move_by(
        &mut self,
        range: ObjectId,
        by: TextUnit,
        count: i32,
        answer: Answer<(ObjectId, i32)>,
    ) -> &mut Self {
        let fact = self.fact(format!("move_by({range:?}, {by:?}, {count}): {answer:?}"));
        let call = Call::Uia(UiaCall::Move {
            range,
            unit: by,
            count,
        });
        let made = answer.as_ref().ok().map(|(made, _)| *made);
        let answer = Self::result(By::Uia, answer.map(|(_, moved)| moved));
        self.change(fact, &call, &answer, made);
        self
    }

    /// `range` with its end moved by `characters`.
    #[track_caller]
    pub(crate) fn extend(
        &mut self,
        range: ObjectId,
        characters: i32,
        answer: Answer<ObjectId>,
    ) -> &mut Self {
        let fact = self.fact(format!("extend({range:?}, {characters}): {answer:?}"));
        let call = Call::Uia(UiaCall::MoveEndpointByUnit {
            range,
            end: Endpoint::End,
            unit: TextUnit::Character,
            count: characters,
        });
        let made = answer.as_ref().ok().copied();
        let answer = Self::result(By::Uia, answer.map(|_| characters));
        self.change(fact, &call, &answer, made);
        self
    }

    /// `range` with its `end` moved to `other`'s `other_end`.
    #[track_caller]
    pub(crate) fn set_end(
        &mut self,
        range: ObjectId,
        end: Endpoint,
        other: ObjectId,
        other_end: Endpoint,
        answer: Answer<ObjectId>,
    ) -> &mut Self {
        let fact = self.fact(format!(
            "set_end({range:?}, {end:?}, {other:?}, {other_end:?}): {answer:?}"
        ));
        let call = Call::Uia(UiaCall::MoveEndpointByRange {
            range,
            end,
            other,
            other_end,
        });
        let made = answer.as_ref().ok().copied();
        let answer = Self::result(By::Uia, answer.map(drop));
        self.change(fact, &call, &answer, made);
        self
    }

    /// A text attribute's value over `range`.
    #[track_caller]
    pub(crate) fn attribute(
        &mut self,
        range: ObjectId,
        attribute: UiaAttributeId,
        answer: Answer<Value>,
    ) -> &mut Self {
        let fact = self.fact(format!("attribute({range:?}, {attribute}): {answer:?}"));
        let answer = Self::result(By::Uia, answer.map(|value| raw(&value)));
        let call = Call::Uia(UiaCall::AttributeValue { range, attribute });
        self.put(fact, &call, &answer);
        self
    }

    /// The children in `range`, with no cache.
    #[track_caller]
    pub(crate) fn children_in_range(
        &mut self,
        range: ObjectId,
        answer: Answer<Vec<ObjectId>>,
    ) -> &mut Self {
        let fact = self.fact(format!("children_in_range({range:?}): {answer:?}"));
        let answer = Self::result(By::Uia, answer);
        let call = Call::Uia(UiaCall::ChildrenInRange { range });
        self.put(fact, &call, &answer);
        self
    }

    /// The element around `range`, with `cache` cached.
    #[track_caller]
    pub(crate) fn enclosing_element(
        &mut self,
        range: ObjectId,
        cache: &[UiaPropertyId],
        answer: Answer<Option<ObjectId>>,
    ) -> &mut Self {
        let fact = self.fact(format!("enclosing_element({range:?}): {answer:?}"));
        let request = self.request(cache);
        let answer = Self::result(By::Uia, answer);
        let call = Call::Uia(UiaCall::EnclosingElement { range, request });
        self.put(fact, &call, &answer);
        self
    }

    /// The range of `child` in `element`'s text.
    #[track_caller]
    pub(crate) fn range_of_child(
        &mut self,
        element: ObjectId,
        child: ObjectId,
        answer: Answer<Option<ObjectId>>,
    ) -> &mut Self {
        self.pattern_read(element, "range_of_child", answer.map(Some), |pattern| {
            UiaCall::RangeFromChild { pattern, child }
        })
    }

    /// Several text attributes' values over `range`.
    #[track_caller]
    pub(crate) fn attributes(
        &mut self,
        range: ObjectId,
        attributes: &[UiaAttributeId],
        answer: Answer<Vec<Value>>,
    ) -> &mut Self {
        let fact = self.fact(format!("attributes({range:?}): {answer:?}"));
        let values = answer.map(|values| values.iter().map(raw).collect::<Vec<_>>());
        let answer = Self::result(By::Uia, values);
        let call = Call::Uia(UiaCall::AttributeValues {
            range,
            attributes: attributes.to_vec(),
        });
        self.put(fact, &call, &answer);
        self
    }

    /// The name of `locale`, as `LCIDToLocaleName` gives it.
    #[track_caller]
    pub(crate) fn locale(&mut self, locale: u32, name: &str) -> &mut Self {
        let fact = self.fact(format!("locale({locale}): {name}"));
        let call = Call::Uia(UiaCall::LocaleName { locale });
        self.put(fact, &call, &Some(Utf16::from(name)));
        self
    }

    /// `range` selected.
    #[track_caller]
    pub(crate) fn select(&mut self, range: ObjectId, answer: Answer<()>) -> &mut Self {
        let fact = self.fact(format!("select({range:?}): {answer:?}"));
        let answer = Self::result(By::Uia, answer);
        let call = Call::Uia(UiaCall::Select { range });
        self.put(fact, &call, &answer);
        self
    }

    /// `element`'s `SetFocus` answers `answer`.
    #[track_caller]
    pub(crate) fn set_focus(&mut self, element: ObjectId, answer: Answer<()>) -> &mut Self {
        let fact = self.fact(format!("set_focus({element:?}): {answer:?}"));
        let answer = Self::result(By::Uia, answer);
        let call = Call::Uia(UiaCall::SetFocus { element });
        self.put(fact, &call, &answer);
        self
    }
}
