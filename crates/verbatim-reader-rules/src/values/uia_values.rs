//! Each property's value read from a UI Automation element.

use super::{Asked, Nearest, cached, class_above, facts, own_window_read, rect, uia};
use crate::api_reads::{CachedRead, UiaConversion, UiaRead, uia_read};
use crate::facts::header_text::Headers;
use crate::platform::{
    Ancestor, Apis, Call, CallError, CallErrorExt as _, CallbackApis, Platform, Tally, Value,
    WindowNow, WindowReads,
};
use ::verbatim_log::{self as log};
use verbatim_log::Category;
use verbatim_model::property::{Number, PropertyValue};
use verbatim_model::{CellPosition, LiveSetting, Pid, Role, State, TableCounts, WindowHandle};
use verbatim_protocol::peer::{AppFailure, UiaProperty};
use verbatim_windows_calls::api::program::ReadOnly;
use verbatim_windows_calls::api::uia::UiaPropertyId;
use verbatim_windows_calls::api::{Gated, Witnessed};
use verbatim_windows_calls::raw::Raw;

/// `value` as a text that no element is without, empty for one that gives
/// none: NVDA's getters answer a name, a description, an automation id, a
/// class name, a framework and a provider description so
/// (`NVDAObjects/UIA/__init__.py` 1851 to 1891).
pub(crate) fn text_of(value: Value) -> String {
    match value {
        Value::Text(text) => text,
        Value::Absent
        | Value::Bool(_)
        | Value::I4(_)
        | Value::R8(_)
        | Value::I4s(_)
        | Value::R8s(_)
        | Value::Mixed => String::new(),
    }
}

/// `number`, whose property's read fails when it is not finite, as a value
/// of a type no reader reads does.
pub(crate) fn finite(number: f64) -> Call<Number> {
    Number::finite(number).ok_or(CallError::Failed(AppFailure::Unreadable))
}

/// UI Automation's `LiveSetting` of `number`: one it does not define fails the
/// property's read, as a value of a type no reader reads does.
const fn live_setting(number: i32) -> Call<LiveSetting> {
    match number {
        uia::live_setting::OFF => Ok(LiveSetting::Off),
        uia::live_setting::POLITE => Ok(LiveSetting::Polite),
        uia::live_setting::ASSERTIVE => Ok(LiveSetting::Assertive),
        _ => Err(CallError::Failed(AppFailure::Unreadable)),
    }
}

/// The values of an element's properties read from its cache and Windows'
/// own facts alone: what an event's handler reads of its sender, and what a
/// worker reads of the rest ([`Uia`]).
pub(crate) struct Cached<'a, A: CallbackApis> {
    pub(crate) api: &'a mut A,
    pub(crate) element: &'a A::Element,
    /// Its nearest window, as the reader knows it.
    pub(crate) nearest: Nearest,
    /// Its role, once judged in this read, of what the element itself says. A
    /// role rule that needs another element is Core's, by the parent it has read
    /// (`objects::uia` in Core).
    pub(crate) role: Option<Role>,
}

impl<A: CallbackApis + Witnessed> Cached<'_, A> {
    /// What Windows says of the element's nearest window.
    ///
    /// # Errors
    ///
    /// [`CallError::Gone`] when it does not exist, and
    /// [`Self::nearest_window`]'s.
    fn nearest_facts(&mut self) -> Call<WindowNow> {
        let window = self.nearest_window()?;
        facts(&mut WindowReads::new(&mut *self.api), window)
    }

    /// The element's nearest window.
    ///
    /// # Errors
    ///
    /// [`CallError::Defect`] when the reader asked for a nearest window's
    /// property on a path that did not read the window.
    pub(crate) fn nearest_window(&self) -> Call<WindowHandle> {
        match self.nearest {
            Nearest::Known(window) => Ok(window),
            Nearest::Unread => {
                log::defect!(
                    Category::Uia,
                    "a nearest window's property was asked where the window was not read"
                );
                Err(CallError::Defect)
            }
        }
    }

    /// Asks the element's cache for a property ([`cached`]).
    pub(crate) fn ask(&mut self, property: UiaPropertyId) -> Asked {
        cached(self.api, self.element, property)
    }

    /// A flag, none for one whose read failed ([`Asked::or_unset`]), as NVDA
    /// reads all the states (`_get_states` and `_getReadOnlyState`, 1984 to
    /// 2119).
    pub(crate) fn flag_or_unset(&mut self, property: UiaPropertyId) -> Call<Option<bool>> {
        self.ask(property).or_unset().map(|value| flag_of(&value))
    }

    /// Whether a flag is set, by [`Self::flag_or_unset`].
    pub(crate) fn set_or_unset(&mut self, property: UiaPropertyId) -> Call<bool> {
        Ok(self.flag_or_unset(property)? == Some(true))
    }

    /// Whether a flag that UI Automation takes as set where the provider gives
    /// none is set: false only when it is clear. NVDA's property getters answer
    /// that default (`NVDAObjects/UIA/__init__.py` 2121 to 2128), and catch no
    /// failure of it; here a value not given reads as absent.
    fn unless_clear_or_fail(&mut self, property: UiaPropertyId) -> Call<bool> {
        Ok(self.ask(property).or_fail().map(|value| flag_of(&value))? != Some(false))
    }

    /// `first`'s count, and `second`'s when there is one, NVDA catching the
    /// failure of neither (2245 to 2320).
    fn counts_or_fail(
        &mut self,
        first: UiaPropertyId,
        second: Option<UiaPropertyId>,
    ) -> Call<(Option<u32>, Option<u32>)> {
        let first = self.ask(first).or_fail().map(|value| count_of(&value))?;
        let second = match second {
            Some(second) => self.ask(second).or_fail().map(|value| count_of(&value))?,
            None => None,
        };
        Ok((first, second))
    }

    pub(crate) fn read(&mut self, read: CachedRead) -> Call<Option<PropertyValue>> {
        let (ids, conversion) = match read {
            CachedRead::Rule(rule) => return rule.read(self),
            CachedRead::Row { ids, conversion } => (ids, conversion),
        };
        let [first, rest @ ..] = ids else {
            return Ok(None);
        };
        let first = *first;
        let second = rest.first().copied();
        Ok(match conversion {
            UiaConversion::Text => Some(PropertyValue::Text(text_of(self.ask(first).or_fail()?))),
            // One that failed is empty (`_get_UIAFullDescription`, 1919 to
            // 1932), so the next is read.
            UiaConversion::FirstText => {
                Some(PropertyValue::Text(match (self.ask(first), second) {
                    (first, None) => text_of(first.or_fail()?),
                    (first, Some(second)) => match text_of(first.or_unset()?) {
                        text if text.is_empty() => text_of(self.ask(second).or_fail()?),
                        text => text,
                    },
                }))
            }
            UiaConversion::Shortcut => Some(PropertyValue::Text(self.shortcut(first, second)?)),
            UiaConversion::Count | UiaConversion::Span => {
                let count = self.ask(first).or_fail().map(|value| count_of(&value))?;
                let count = count.filter(|count| *count != 0);
                count.map(PropertyValue::Count)
            }
            UiaConversion::Flag => flag_of(&self.ask(first).or_fail()?).map(PropertyValue::Flag),
            UiaConversion::Rect => match self.ask(first).or_fail()? {
                Value::R8s(sides) => rect(&sides).map(PropertyValue::Rect),
                Value::Absent
                | Value::Bool(_)
                | Value::I4(_)
                | Value::R8(_)
                | Value::Text(_)
                | Value::I4s(_)
                | Value::Mixed => None,
            },
            UiaConversion::Window => self.own_window()?.map(PropertyValue::Window),
            UiaConversion::Process => count_of(&self.ask(first).or_fail()?)
                .and_then(Pid::known)
                .map(PropertyValue::Process),
            UiaConversion::Number => real_of(&self.ask(first).or_fail()?)
                .map(finite)
                .transpose()?
                .map(PropertyValue::Number),
            UiaConversion::Cell => match self.counts_or_fail(first, second)? {
                (Some(row), Some(column)) => Some(PropertyValue::Cell(CellPosition {
                    row: row.saturating_add(1),
                    column: column.saturating_add(1),
                })),
                (None, _) | (_, None) => None,
            },
            UiaConversion::TableCounts => {
                let (rows, columns) = self.counts_or_fail(first, second)?;
                (rows.is_some() || columns.is_some()).then(|| {
                    // A count not reported is 0 by the property's contract.
                    PropertyValue::TableCounts(TableCounts {
                        rows: rows.unwrap_or(0),
                        columns: columns.unwrap_or(0),
                    })
                })
            }
            UiaConversion::NearestWindowClass => Some(PropertyValue::Text(
                self.nearest_facts()?.raw.class.into_text(),
            )),
            UiaConversion::NearestWindowShown => {
                Some(PropertyValue::Flag(self.nearest_facts()?.visible))
            }
            UiaConversion::ControlAndContent => Some(PropertyValue::Flag(
                self.unless_clear_or_fail(first)?
                    && match second {
                        Some(second) => self.unless_clear_or_fail(second)?,
                        None => false,
                    },
            )),
            UiaConversion::ControlType => Some(PropertyValue::Integer(
                number_of(&self.ask(first).or_fail()?).unwrap_or(uia::control_type::CUSTOM),
            )),
            // NVDA catches no failure of it, and a landmark that is none is 0
            // (`NVDAObjects/UIA/web.py` 421 to 423).
            UiaConversion::LandmarkType => number_of(&self.ask(first).or_fail()?)
                .filter(|landmark| *landmark != 0)
                .map(PropertyValue::Integer),
            UiaConversion::NearestWindowControlId => {
                Some(PropertyValue::Integer(self.nearest_facts()?.raw.control_id))
            }
            UiaConversion::NearestWindowParentClass => {
                let window = self.nearest_window()?;
                class_above(
                    &mut WindowReads::new(&mut *self.api),
                    window,
                    Ancestor::Parent,
                )?
                .map(PropertyValue::Text)
            }
            UiaConversion::NearestWindowTopLevelClass => {
                let window = self.nearest_window()?;
                class_above(
                    &mut WindowReads::new(&mut *self.api),
                    window,
                    Ancestor::Root,
                )?
                .map(PropertyValue::Text)
            }
            UiaConversion::Integer => {
                number_of(&self.ask(first).or_fail()?).map(PropertyValue::Integer)
            }
            UiaConversion::LiveSetting => number_of(&self.ask(first).or_fail()?)
                .map(live_setting)
                .transpose()?
                .map(PropertyValue::LiveSetting),
        })
    }

    /// The window the element is, from its cache.
    pub(crate) fn own_window(&mut self) -> Call<Option<WindowHandle>> {
        own_window_read(self.api, self.element)
    }

    /// Whether a combo box or a looping selector says that it has no `Value`
    /// pattern. One whose read of it failed is an ordinary control, whose
    /// ordinary value is read (`findOverlayClasses`, 1377 to 1402).
    pub(crate) fn lacks_value_pattern(&mut self) -> Call<bool> {
        let pattern = self.ask(uia::IS_VALUE_PATTERN_AVAILABLE);
        Ok(flag_of(&pattern.or_taken_as(Value::Bool(true))?) != Some(true))
    }

    /// The access key and the accelerator key as one text, without one that
    /// is empty. NVDA catches the failure of neither (1934 to 1949).
    pub(crate) fn shortcut(
        &mut self,
        first: UiaPropertyId,
        second: Option<UiaPropertyId>,
    ) -> Call<String> {
        let mut keys = Vec::new();
        for key in [Some(first), second].into_iter().flatten() {
            keys.push(text_of(self.ask(key).or_fail()?));
        }
        keys.retain(|key| !key.is_empty());
        Ok(keys.join("  "))
    }
}

/// A UI Automation element's properties as a worker reads them: from its
/// cache by [`Cached`], and the ones whose read calls into the
/// application.
pub(crate) struct Uia<'a, P: Apis> {
    pub(crate) platform: &'a mut Platform<P>,
    pub(crate) element: &'a P::Element,
    /// Its nearest window.
    pub(crate) window: WindowHandle,
    /// What the program that found it told. Where it told nothing, another asks,
    /// or calls.
    pub(crate) told: Told,
    /// The headers that programs read, of it where it is a cell.
    pub(crate) headers: &'a Headers<P::Element>,
    /// Whether its text can be selected, once asked.
    pub(crate) selectable: Option<Call<Option<bool>>>,
}

/// What a program that found an element told of it beside its cache.
#[derive(Debug)]
pub(crate) struct Told {
    /// Of its text's document.
    pub(crate) read_only: ReadOnly,
    /// Of the item selected in it, as `FieldsAnswer::selected` has it.
    pub(crate) selected: Option<Raw>,
}

impl Told {
    /// Nothing.
    pub(crate) const fn none() -> Self {
        Self {
            read_only: None,
            selected: None,
        }
    }
}

impl<P: Apis> Uia<'_, P> {
    pub(crate) fn read(&mut self, property: UiaProperty) -> Call<Option<PropertyValue>> {
        Ok(match uia_read(property).ok_or(CallError::Defect)? {
            UiaRead::Cached(_, read) => match self.cached().read(read)? {
                Some(PropertyValue::States(mut states)) => {
                    if self.document_is_read_only()? {
                        states.insert(State::ReadOnly);
                    }
                    Some(PropertyValue::States(states))
                }
                read => read,
            },
            UiaRead::Rule(rule) => rule.read(self)?,
        })
    }

    /// The reader of its cache.
    pub(crate) const fn cached(&mut self) -> Cached<'_, Gated<P, Tally>> {
        Cached {
            api: self.platform.api(),
            element: self.element,
            nearest: Nearest::Known(self.window),
            role: None,
        }
    }
}

/// A call's answer, or none where NVDA catches its failure and takes it as
/// none, an element gone included, logged here as `taken`; a refusal or a
/// replay's miss ends the read.
pub(crate) fn answered<T>(call: Call<T>, taken: &'static str) -> Call<Option<T>> {
    match call {
        Ok(answer) => Ok(Some(answer)),
        Err(error @ (CallError::Refused | CallError::Missed(_))) => Err(error),
        Err(error @ (CallError::Gone(_) | CallError::Failed(_) | CallError::Defect)) => {
            error.log_taken(taken);
            Ok(None)
        }
    }
}

/// `value`, when it is a flag.
pub(crate) const fn flag_of(value: &Value) -> Option<bool> {
    match value {
        Value::Bool(flag) => Some(*flag),
        Value::Absent
        | Value::I4(_)
        | Value::R8(_)
        | Value::Text(_)
        | Value::I4s(_)
        | Value::R8s(_)
        | Value::Mixed => None,
    }
}

/// `value`, when it is a real number.
pub(crate) const fn real_of(value: &Value) -> Option<f64> {
    match value {
        Value::R8(number) => Some(*number),
        Value::Absent
        | Value::Bool(_)
        | Value::I4(_)
        | Value::Text(_)
        | Value::I4s(_)
        | Value::R8s(_)
        | Value::Mixed => None,
    }
}

/// `value`, when it is a text, an empty one included.
pub(crate) fn given_text(value: Value) -> Option<String> {
    match value {
        Value::Text(text) => Some(text),
        Value::Absent
        | Value::Bool(_)
        | Value::I4(_)
        | Value::R8(_)
        | Value::I4s(_)
        | Value::R8s(_)
        | Value::Mixed => None,
    }
}

/// `value`, when it is a count.
fn count_of(value: &Value) -> Option<u32> {
    number_of(value).and_then(|count| u32::try_from(count).ok())
}

/// `value`, when it is a whole number.
pub(crate) const fn number_of(value: &Value) -> Option<i32> {
    match value {
        Value::I4(number) => Some(*number),
        Value::Absent
        | Value::Bool(_)
        | Value::R8(_)
        | Value::Text(_)
        | Value::I4s(_)
        | Value::R8s(_)
        | Value::Mixed => None,
    }
}
