//! A platform whose every call a test scripts, in order, with its answer:
//! the stand-in a plumbing test runs the executor over, to show the calls it
//! makes (`books/dev/src/reference/testing.md`). A call the test did not
//! script fails the test, as does a scripted call never made. Reads of an
//! element's cache are no call into its application, and are answered from
//! the test's table of the element's cached values.

use std::any::Any;
use std::collections::{BTreeMap, VecDeque};
use std::fmt::{self, Debug};

use verbatim_model::peer::ElementKey;
use verbatim_model::peer::{HeldIds, MsaaIds, ProviderAnswer};
use verbatim_model::peer::{Program, Time};
use verbatim_model::{Pid, WindowHandle};

use crate::platform::{
    Access, Ancestor, Call, Condition, End, Field, Opens, Platform, RangeUnit, TextLength,
    ThreadWindows, Value, Walk, WindowFacts,
};

/// An element, range or object a test names.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Named(pub(crate) &'static str);

impl Debug for Named {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.0)
    }
}

/// The test's worker thread, which may block.
#[derive(Clone, Copy, Debug)]
pub(crate) struct MayBlock;

impl Opens<Named> for MayBlock {}

/// The platform: the calls still to be made, each with its answer.
pub(crate) struct Scripted {
    calls: VecDeque<(String, Box<dyn Any>)>,
    /// Each element's cached values, by property.
    cache: BTreeMap<(&'static str, i32), Value>,
}

#[expect(
    clippy::missing_fields_in_debug,
    reason = "a scripted answer is shown by its call alone: an answer of any type has no text"
)]
impl Debug for Scripted {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let calls: Vec<_> = self.calls.iter().map(|(call, _)| call).collect();
        formatter
            .debug_struct("Scripted")
            .field("calls", &calls)
            .finish()
    }
}

impl Drop for Scripted {
    /// The test's end: every scripted call was made.
    #[expect(
        clippy::disallowed_methods,
        reason = "a test that already failed is not failed again: a second panic would abort every test"
    )]
    fn drop(&mut self) {
        let left: Vec<_> = self.calls.iter().map(|(call, _)| call).collect();
        assert!(
            std::thread::panicking() || left.is_empty(),
            "scripted calls never made: {left:?}"
        );
    }
}

impl Scripted {
    pub(crate) fn new() -> Self {
        Self {
            calls: VecDeque::new(),
            cache: BTreeMap::new(),
        }
    }

    /// Scripts `call`, written as the call's name and its arguments'
    /// `Debug` text, to answer `answer`.
    pub(crate) fn then<T: 'static>(&mut self, call: impl Into<String>, answer: T) -> &mut Self {
        self.calls.push_back((call.into(), Box::new(answer)));
        self
    }

    /// Caches `value` of `property` with `element`.
    pub(crate) fn caches(&mut self, element: &'static str, property: i32, value: Value) {
        self.cache.insert((element, property), value);
    }

    /// Whether every scripted call was made.
    pub(crate) fn done(&self) -> bool {
        self.calls.is_empty()
    }

    #[track_caller]
    fn answer<T: 'static>(&mut self, call: &str) -> T {
        let Some((scripted, answer)) = self.calls.pop_front() else {
            panic!("a call the test did not script: {call}");
        };
        assert_eq!(call, scripted, "a call other than the one scripted");
        let Ok(answer) = answer.downcast::<T>() else {
            panic!("{call} scripted with an answer of another type");
        };
        *answer
    }
}

impl Platform for Scripted {
    type Element = Named;
    type Range = Named;
    type Object = Named;
    type MayBlock = MayBlock;

    fn stray(_: Named) {}

    fn now(&mut self) -> Time {
        self.answer("now()")
    }
    fn focused(&mut self, cache: &[i32]) -> Call<Named> {
        self.answer(&format!("focused({cache:?})"))
    }
    fn window_element(&mut self, window: WindowHandle, cache: &[i32]) -> Call<Named> {
        self.answer(&format!("window_element({}, {cache:?})", window.0))
    }
    fn refresh(&mut self, element: &Named, cache: &[i32]) -> Call<Named> {
        self.answer(&format!("refresh({element:?}, {cache:?})"))
    }
    #[track_caller]
    fn cached(&mut self, element: &Named, property: i32, _: Access) -> Call<Value> {
        let Some(value) = self.cache.get(&(element.0, property)) else {
            panic!("{element:?}'s cache has no {property}");
        };
        Ok(value.clone())
    }
    fn current(&mut self, element: &Named, property: i32, access: Access) -> Call<Value> {
        self.answer(&format!("current({element:?}, {property}, {access:?})"))
    }
    fn elements(&mut self, element: &Named, property: i32) -> Call<Vec<Named>> {
        self.answer(&format!("elements({element:?}, {property})"))
    }
    fn runtime_id(&mut self, element: &Named) -> Call<ElementKey> {
        self.answer(&format!("runtime_id({element:?})"))
    }
    fn same(&mut self, one: &Named, other: &Named) -> Call<bool> {
        self.answer(&format!("same({one:?}, {other:?})"))
    }
    fn walk(
        &mut self,
        from: &Named,
        to: Walk,
        view: &Condition,
        cache: &[i32],
    ) -> Call<Option<Named>> {
        self.answer(&format!("walk({from:?}, {to:?}, {view:?}, {cache:?})"))
    }
    fn document(&mut self, element: &Named) -> Call<Option<Named>> {
        self.answer(&format!("document({element:?})"))
    }
    fn selection(&mut self, element: &Named) -> Call<Option<Vec<Named>>> {
        self.answer(&format!("selection({element:?})"))
    }
    fn visible(&mut self, element: &Named) -> Call<Option<Vec<Named>>> {
        self.answer(&format!("visible({element:?})"))
    }
    fn text(&mut self, range: &Named, length: TextLength) -> Call<Vec<u16>> {
        self.answer(&format!("text({range:?}, {length:?})"))
    }
    fn compare(&mut self, range: &Named, end: End, other: &Named, other_end: End) -> Call<i64> {
        self.answer(&format!(
            "compare({range:?}, {end:?}, {other:?}, {other_end:?})"
        ))
    }
    fn expand(&mut self, range: &Named, unit: RangeUnit) -> Call<Named> {
        self.answer(&format!("expand({range:?}, {unit:?})"))
    }
    fn move_by(&mut self, range: &Named, unit: RangeUnit, count: i32) -> Call<(Named, i32)> {
        self.answer(&format!("move_by({range:?}, {unit:?}, {count})"))
    }
    fn extend(&mut self, range: &Named, characters: i32) -> Call<Named> {
        self.answer(&format!("extend({range:?}, {characters})"))
    }
    fn set_end(&mut self, range: &Named, end: End, other: &Named, other_end: End) -> Call<Named> {
        self.answer(&format!(
            "set_end({range:?}, {end:?}, {other:?}, {other_end:?})"
        ))
    }
    fn attribute(&mut self, range: &Named, attribute: i32) -> Call<Value> {
        self.answer(&format!("attribute({range:?}, {attribute})"))
    }
    fn locale(&mut self, id: i32) -> Option<String> {
        self.answer(&format!("locale({id})"))
    }
    fn select(&mut self, range: &Named) -> Call<()> {
        self.answer(&format!("select({range:?})"))
    }
    fn set_focus(&mut self, element: &Named) -> Call<()> {
        self.answer(&format!("set_focus({element:?})"))
    }
    fn take_focus(&mut self, object: &Named) -> Call<()> {
        self.answer(&format!("take_focus({object:?})"))
    }
    fn program(&mut self, process: Pid) -> Option<Program> {
        self.answer(&format!("program({})", process.0))
    }
    fn provider(&mut self, window: WindowHandle) -> Call<ProviderAnswer> {
        self.answer(&format!("provider({})", window.0))
    }
    fn hung(&mut self, window: WindowHandle) -> bool {
        self.answer(&format!("hung({})", window.0))
    }
    fn input_desktop_opens(&mut self) -> bool {
        self.answer("input_desktop_opens()")
    }
    fn message(&mut self, window: WindowHandle, message: u32, w: u64, l: i64) -> Call<i64> {
        self.answer(&format!("message({}, {message}, {w}, {l})", window.0))
    }
    fn object(&mut self, ids: MsaaIds) -> Call<Named> {
        let MsaaIds {
            window,
            object,
            child,
        } = ids;
        self.answer(&format!("object({}, {object}, {child})", window.0))
    }
    fn object_window(&mut self, object: &Named) -> Call<WindowHandle> {
        self.answer(&format!("object_window({object:?})"))
    }
    fn object_ids(&mut self, object: &Named) -> HeldIds {
        self.answer(&format!("object_ids({object:?})"))
    }
    fn object_identity(&mut self, object: &Named) -> Option<Vec<u8>> {
        self.answer(&format!("object_identity({object:?})"))
    }
    fn object_address(&mut self, object: &Named) -> Option<MsaaIds> {
        self.answer(&format!("object_address({object:?})"))
    }
    fn same_object(&mut self, one: &Named, other: &Named) -> bool {
        self.answer(&format!("same_object({one:?}, {other:?})"))
    }
    fn field(&mut self, object: &Named, field: Field) -> Call<Value> {
        self.answer(&format!("field({object:?}, {field:?})"))
    }
    fn object_parent(&mut self, object: &Named) -> Call<Option<Named>> {
        self.answer(&format!("object_parent({object:?})"))
    }
    fn object_children(&mut self, object: &Named) -> Call<Vec<Named>> {
        self.answer(&format!("object_children({object:?})"))
    }
    fn object_child_count(&mut self, object: &Named) -> Call<i32> {
        self.answer(&format!("object_child_count({object:?})"))
    }
    fn object_focus(&mut self, object: &Named) -> Call<Option<Named>> {
        self.answer(&format!("object_focus({object:?})"))
    }
    fn object_child(&mut self, object: &Named, child: i32) -> Named {
        self.answer(&format!("object_child({object:?}, {child})"))
    }
    fn object_step(
        &mut self,
        object: &Named,
        step: crate::platform::Step,
    ) -> Call<crate::platform::Stepped<Named>> {
        self.answer(&format!("object_step({object:?}, {step:?})"))
    }
}

impl crate::platform::Windows for Scripted {
    fn window(&mut self, window: WindowHandle) -> Option<WindowFacts> {
        self.answer(&format!("window({})", window.0))
    }

    fn ancestor(&mut self, window: WindowHandle, which: Ancestor) -> Option<WindowHandle> {
        self.answer(&format!("ancestor({}, {which:?})", window.0))
    }

    fn desktop(&mut self) -> Option<WindowHandle> {
        self.answer("desktop()")
    }

    fn foreground(&mut self) -> Option<WindowHandle> {
        self.answer("foreground()")
    }

    fn foreground_thread(&mut self) -> Option<ThreadWindows> {
        self.answer("foreground_thread()")
    }

    fn plain(&mut self, window: WindowHandle) -> crate::platform::PlainRead {
        self.answer(&format!("plain({})", window.0))
    }
}

#[cfg(test)]
mod tests {
    use verbatim_model::WindowHandle;

    use super::{Named, Scripted};
    use crate::platform::{Access, Platform};

    /// A call the test did not script fails it.
    #[test]
    #[should_panic(expected = "a call the test did not script: hung(31)")]
    fn an_unscripted_call_fails_the_test() {
        let mut script = Scripted::new();
        script.hung(WindowHandle(31));
    }

    /// A call other than the one scripted next fails the test.
    #[test]
    #[should_panic(expected = "a call other than the one scripted")]
    fn a_call_other_than_the_one_scripted_fails_the_test() {
        let mut script = Scripted::new();
        script.then("hung(30)", false);
        script.hung(WindowHandle(31));
    }

    /// A scripted call never made fails the test at its end.
    #[test]
    #[should_panic(expected = "scripted calls never made: [\"hung(31)\"]")]
    fn a_scripted_call_never_made_fails_the_test() {
        let mut script = Scripted::new();
        script.then("hung(31)", false);
    }

    /// A cache read of a value the test did not cache fails it.
    #[test]
    #[should_panic(expected = "document's cache has no 30005")]
    fn a_cache_read_of_a_value_not_cached_fails_the_test() {
        let mut script = Scripted::new();
        let _ = script.cached(&Named("document"), 30005, Access::IgnoreDefault);
    }
}

/// Each line a test's code logs: on the defect target or not, and its
/// level.
#[derive(Default)]
pub(crate) struct Lines(std::sync::Mutex<Vec<(bool, tracing::Level)>>);

impl Lines {
    pub(crate) fn taken(&self) -> Vec<(bool, tracing::Level)> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

impl tracing::Subscriber for Lines {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        let metadata = event.metadata();
        let line = (
            metadata.target() == verbatim_model::DEFECT_TARGET,
            *metadata.level(),
        );
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(line);
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

/// Runs `work` with every line it logs taken by the returned [`Lines`].
pub(crate) fn logged<T>(work: impl FnOnce() -> T) -> (T, Vec<(bool, tracing::Level)>) {
    let lines = std::sync::Arc::new(Lines::default());
    let got = tracing::subscriber::with_default(std::sync::Arc::clone(&lines), work);
    (got, lines.taken())
}
