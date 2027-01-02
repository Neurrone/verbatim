//! UI Automation's compositions: elements, walks and text.

use verbatim_log::{self as log, Category};
use verbatim_model::WindowHandle;
use verbatim_model::objects::ElementKey;
use verbatim_protocol::peer::AppFailure;
use verbatim_windows_calls::api::uia::{
    CachedFailure, ElementsOr, Endpoint, TextUnit, TreeStep, UiaAttributeId, UiaPropertyId,
};
use verbatim_windows_calls::api::{UiaCacheApi, Witnessed};
use verbatim_windows_calls::utf16::Utf16;

use super::{Apis, Platform, Runs, missed};
use crate::answers::{self, Api};
use crate::platform::{Access, Call, CallError, Condition, GoneBy, TextLength, Value, element_key};
use crate::values::Asked;
use verbatim_window_facts::{Read, Windows as _};

/// A property from an element's cache, its failure decoded once and opened by
/// saying what it costs ([`Asked`]). One the element's request did not hold is
/// a defect, logged here.
pub fn cached<A: UiaCacheApi + Witnessed>(
    api: &mut A,
    element: &A::Element,
    property: UiaPropertyId,
    access: Access,
) -> Asked {
    let ignore = access == Access::AbsentIfLacking;
    let read = match api.cached(element, &property, &ignore) {
        Ok(Ok(read)) => answers::value(&read),
        Ok(Err(why)) => Err(uncached(property, why)),
        Err(miss) => Err(missed(miss)),
    };
    Asked::new(property, read)
}

/// Why a cached read of `property` gave no value.
fn uncached(property: UiaPropertyId, why: CachedFailure) -> CallError {
    match why {
        CachedFailure::Failed(code) => answers::failure(Api::Uia, code),
        CachedFailure::NotRequested => {
            log::defect!(
                Category::Uia,
                property = property.0,
                "a cached read of a property its request did not hold"
            );
            CallError::Defect
        }
    }
}

/// The calls of an outpost's platform that reach a window by its handle, each a new
/// connection to its application. Only [`Platform::connecting`] makes one, so that a
/// step the listener runs too says what it does without.
#[derive(Debug)]
pub struct Connecting<'p, A: Apis>(&'p mut Platform<A>);

#[expect(
    clippy::missing_errors_doc,
    reason = "every call fails alike, as `CallError` says"
)]
impl<A: Apis> Connecting<'_, A> {
    /// The focused element, with `cache` cached: a new connection to the
    /// application that has the focus.
    pub fn focused(&mut self, cache: &[UiaPropertyId]) -> Call<A::Element> {
        let request = self.0.request(cache)?;
        let read = self.0.api.focused(&request);
        Platform::<A>::uia(read)
    }

    /// [`Self::window_element`] of a window that stands, [`CallError::Gone`] for one that
    /// does not, with no connection.
    pub(crate) fn standing_window_element(
        &mut self,
        window: WindowHandle,
        cache: &[UiaPropertyId],
    ) -> Call<A::Element> {
        self.0
            .window(window)?
            .ok_or(CallError::Gone(GoneBy::Check))?;
        self.window_element(window, cache)
    }

    /// A window's element, with `cache` cached: a new connection to its
    /// application.
    pub fn window_element(
        &mut self,
        window: WindowHandle,
        cache: &[UiaPropertyId],
    ) -> Call<A::Element> {
        let request = self.0.request(cache)?;
        let read = self.0.api.element_from_handle(&window, &request);
        Platform::<A>::uia(read)
    }
}

#[expect(
    clippy::missing_errors_doc,
    reason = "every call fails alike, as `CallError` says"
)]
impl<A: Apis> Platform<A> {
    /// Its calls that connect to an application anew, which an outpost's alone
    /// has: `None` for the listener's.
    pub const fn connecting(&mut self) -> Option<Connecting<'_, A>> {
        match self.runs {
            Runs::Outpost(_) => Some(Connecting(self)),
            Runs::Listener => None,
        }
    }

    /// The element again, with `cache` cached anew.
    pub fn refresh(&mut self, element: &A::Element, cache: &[UiaPropertyId]) -> Call<A::Element> {
        let request = self.request(cache)?;
        let read = self.api.refill(element, &request);
        Self::uia(read)
    }

    /// A property's current value.
    pub fn current(
        &mut self,
        element: &A::Element,
        property: UiaPropertyId,
        access: Access,
    ) -> Call<Value> {
        let ignore = access == Access::AbsentIfLacking;
        let read = self.api.current(element, &property, &ignore);
        answers::value(&Self::uia(read)?)
    }

    /// The elements a cached property's value names, none for an element that
    /// has no such property: a read of the cache, whose elements hold no cache
    /// of their own.
    pub fn cached_elements(
        &mut self,
        element: &A::Element,
        property: UiaPropertyId,
    ) -> Call<Option<Vec<A::Element>>> {
        match self.api.cached_elements(element, &property) {
            Ok(Ok(ElementsOr::Elements(named))) => Ok(Some(named)),
            Ok(Ok(ElementsOr::Value(value))) => match answers::value(&value)? {
                Value::Absent => Ok(None),
                Value::Bool(_)
                | Value::I4(_)
                | Value::R8(_)
                | Value::Text(_)
                | Value::I4s(_)
                | Value::R8s(_)
                | Value::Mixed => Err(CallError::Failed(AppFailure::Unreadable)),
            },
            Ok(Err(why)) => Err(uncached(property, why)),
            Err(miss) => Err(missed(miss)),
        }
    }

    /// The elements a property's current value names, with no cache of their own.
    pub fn elements(
        &mut self,
        element: &A::Element,
        property: UiaPropertyId,
    ) -> Call<Vec<A::Element>> {
        let read = self.api.current_elements(element, &property);
        match Self::uia(read)? {
            ElementsOr::Elements(named) => Ok(named),
            ElementsOr::Value(value) => match answers::value(&value)? {
                Value::Absent => Ok(Vec::new()),
                Value::Bool(_)
                | Value::I4(_)
                | Value::R8(_)
                | Value::Text(_)
                | Value::I4s(_)
                | Value::R8s(_)
                | Value::Mixed => Err(CallError::Failed(AppFailure::Unreadable)),
            },
        }
    }

    /// An element's runtime id, as its key, by `GetRuntimeId`: a worker's
    /// read. An event's handler reads its sender's from the event's cache
    /// ([`crate::values::cached_runtime_id`]).
    pub fn runtime_id(&mut self, element: &A::Element) -> Call<ElementKey> {
        let read = self.api.runtime_id(element);
        element_key(Self::local(read)?)
    }

    /// Whether two elements are the same.
    pub fn same(&mut self, one: &A::Element, other: &A::Element) -> Call<bool> {
        let read = self.api.compare_elements(one, other);
        Self::uia(read)
    }

    /// A step through `view`'s tree, with `cache` cached.
    pub fn walk(
        &mut self,
        from: &A::Element,
        to: TreeStep,
        view: &Condition,
        cache: &[UiaPropertyId],
    ) -> Call<Option<A::Element>> {
        let walker = self.walker(view)?;
        let request = self.request(cache)?;
        let read = self.api.walk(&walker, from, &to, &request);
        Self::uia(read)
    }

    /// The element's children in `view`'s tree, with no cache, by one call:
    /// [`Self::refresh`] fills one. NVDA's `UIAChildren` caches them in the same call
    /// (`nvda/source/NVDAObjects/UIA/__init__.py` 2211 to 2218); apart, the call that
    /// nothing can cut is shorter, where a cached one of some thousands of children passes
    /// UI Automation's time limit. It still grows with their number: that of a thousand
    /// children may take some hundreds of milliseconds, as in a WPF window.
    /// One that goes later takes none of the others with it, as it does in a walk by
    /// [`TreeStep::Next`].
    pub fn children(&mut self, element: &A::Element, view: &Condition) -> Call<Vec<A::Element>> {
        let view = self.condition(view)?;
        let request = self.request(&[])?;
        let read = self.api.element_children(element, &view, &request);
        Self::uia(read)
    }

    /// The walker of `view`, the raw and control views' made once.
    fn walker(&mut self, view: &Condition) -> Call<A::Walker> {
        match view {
            Condition::Raw => {
                if let Some(walker) = &self.caches.raw {
                    return Ok(walker.clone());
                }
                let made = self.api.raw_view_walker();
                let walker = Self::local(made)?;
                Ok(self.caches.raw.insert(walker).clone())
            }
            Condition::Control => {
                if let Some(walker) = &self.caches.control {
                    return Ok(walker.clone());
                }
                let made = self.api.control_view_walker();
                let walker = Self::local(made)?;
                Ok(self.caches.control.insert(walker).clone())
            }
            condition @ (Condition::Property(..) | Condition::Not(_)) => {
                let condition = self.condition(condition)?;
                let made = self.api.tree_walker(&condition);
                Self::local(made)
            }
        }
    }

    fn condition(&mut self, condition: &Condition) -> Call<A::Condition> {
        let made = match condition {
            Condition::Raw => self.api.raw_condition(),
            Condition::Control => self.api.control_condition(),
            Condition::Property(id, value) => self.api.property_condition(id, value),
            Condition::Not(inner) => {
                let inner = self.condition(inner)?;
                self.api.not_condition(&inner)
            }
        };
        Self::local(made)
    }

    /// The element's text pattern, `None` for an element with no text: a
    /// miss, which the text step's taker answers, not a failure.
    pub fn text_pattern(&mut self, element: &A::Element) -> Call<Option<A::Pattern>> {
        let read = self.api.text_pattern(element);
        Self::uia(read)
    }

    /// The element's document range, `None` for an element with no text.
    pub fn document(&mut self, element: &A::Element) -> Call<Option<A::Range>> {
        let Some(pattern) = self.text_pattern(element)? else {
            return Ok(None);
        };
        let read = self.api.document_range(&pattern);
        Self::uia(read).map(Some)
    }

    /// Whether the element's text can be selected, `None` for an element with
    /// no text.
    pub fn text_can_be_selected(&mut self, element: &A::Element) -> Call<Option<bool>> {
        let Some(pattern) = self.text_pattern(element)? else {
            return Ok(None);
        };
        let read = self.api.supported_selection(&pattern);
        // `SupportedTextSelection_None` is 0.
        Self::uia(read).map(|supported| Some(supported != 0))
    }

    /// The element's selection, `None` for an element with no text.
    pub fn selection(&mut self, element: &A::Element) -> Call<Option<Vec<A::Range>>> {
        let Some(pattern) = self.text_pattern(element)? else {
            return Ok(None);
        };
        let read = self.api.selection(&pattern);
        Self::uia(read).map(Some)
    }

    /// The element's visible ranges, `None` for an element with no text.
    pub fn visible(&mut self, element: &A::Element) -> Call<Option<Vec<A::Range>>> {
        let Some(pattern) = self.text_pattern(element)? else {
            return Ok(None);
        };
        let read = self.api.visible_ranges(&pattern);
        Self::uia(read).map(Some)
    }

    /// A range's text.
    pub fn text(&mut self, range: &A::Range, length: TextLength) -> Call<Vec<u16>> {
        // UI Automation takes -1 as no limit.
        let most = match length {
            TextLength::Most(most) => most.signed(),
            TextLength::Whole => -1,
        };
        let read = self.api.text(range, &most);
        Ok(Self::uia(read)?.units().to_vec())
    }

    /// Where an endpoint of `range` lies against one of `other`.
    pub fn compare(
        &mut self,
        range: &A::Range,
        end: Endpoint,
        other: &A::Range,
        other_end: Endpoint,
    ) -> Call<i64> {
        let read = self.api.compare_endpoints(range, &end, other, &other_end);
        Self::uia(read).map(i64::from)
    }

    /// `range` changed by `change` on a copy, since no call changes a
    /// range the steps hold.
    fn changed(
        &mut self,
        range: &A::Range,
        change: impl FnOnce(&mut Self, &A::Range) -> Call<()>,
    ) -> Call<A::Range> {
        let read = self.api.clone_range(range);
        let copy = Self::uia(read)?;
        change(self, &copy)?;
        Ok(copy)
    }

    /// `range` expanded to its enclosing unit.
    pub fn expand(&mut self, range: &A::Range, to: TextUnit) -> Call<A::Range> {
        self.changed(range, |platform, copy| {
            let read = platform.api.expand_to_enclosing_unit(copy, &to);
            Self::uia(read)
        })
    }

    /// `range` moved by `count` units, with how many it moved.
    pub fn move_by(&mut self, range: &A::Range, by: TextUnit, count: i32) -> Call<(A::Range, i32)> {
        let mut moved = 0;
        let copy = self.changed(range, |platform, copy| {
            let read = platform.api.move_by(copy, &by, &count);
            moved = Self::uia(read)?;
            Ok(())
        })?;
        Ok((copy, moved))
    }

    /// `range` with its end moved by `characters` characters.
    pub fn extend(&mut self, range: &A::Range, characters: i32) -> Call<A::Range> {
        self.changed(range, |platform, copy| {
            let read = platform.api.move_endpoint_by_unit(
                copy,
                &Endpoint::End,
                &TextUnit::Character,
                &characters,
            );
            Self::uia(read).map(drop)
        })
    }

    /// `range` with its endpoint `end` moved to `other`'s `other_end`.
    pub fn set_end(
        &mut self,
        range: &A::Range,
        end: Endpoint,
        other: &A::Range,
        other_end: Endpoint,
    ) -> Call<A::Range> {
        self.changed(range, |platform, copy| {
            let read = platform
                .api
                .move_endpoint_by_range(copy, &end, other, &other_end);
            Self::uia(read)
        })
    }

    /// A text attribute's value over `range`.
    pub fn attribute(&mut self, range: &A::Range, attribute: UiaAttributeId) -> Call<Value> {
        let read = self.api.attribute_value(range, &attribute);
        answers::value(&Self::uia(read)?)
    }

    /// Several text attributes' values over `range`, one for each in order, by
    /// one call, which fails as a whole.
    pub fn attributes(
        &mut self,
        range: &A::Range,
        attributes: &[UiaAttributeId],
    ) -> Call<Vec<answers::Attribute>> {
        let read = self.api.attribute_values(range, &attributes.to_vec());
        Ok(Self::uia(read)?.iter().map(answers::attribute).collect())
    }

    /// The elements in `range` that are no other's child there, with no cache:
    /// [`Self::refresh`] fills one.
    pub fn children_in_range(&mut self, range: &A::Range) -> Call<Vec<A::Element>> {
        let read = self.api.children_in_range(range);
        Self::uia(read)
    }

    /// The innermost element all of `range` is in, with `cache` cached.
    pub fn enclosing_element(
        &mut self,
        range: &A::Range,
        cache: &[UiaPropertyId],
    ) -> Call<Option<A::Element>> {
        let request = self.request(cache)?;
        let read = self.api.enclosing_element(range, &request);
        Self::uia(read)
    }

    /// The range of `child` in the text whose pattern is `pattern`, `None` for
    /// one with none.
    pub fn range_of_child(
        &mut self,
        pattern: &A::Pattern,
        child: &A::Element,
    ) -> Call<Option<A::Range>> {
        let read = self.api.range_from_child(pattern, child);
        Self::uia(read)
    }

    /// The name of locale `id`, `None` for one with none.
    pub fn locale(&mut self, id: i32) -> Read<Option<String>> {
        let Ok(id) = u32::try_from(id) else {
            return Ok(None);
        };
        let name = self.api.locale_name(&id).map_err(Into::into)?;
        Ok(name.as_ref().map(Utf16::lossy))
    }

    /// Selects `range`.
    pub fn select(&mut self, range: &A::Range) -> Call<()> {
        let read = self.api.select(range);
        Self::uia(read)
    }

    /// Moves the focus to `element`.
    pub fn set_focus(&mut self, element: &A::Element) -> Call<()> {
        let read = self.api.set_focus(element);
        Self::uia(read)
    }
}
