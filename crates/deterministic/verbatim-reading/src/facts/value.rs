//! What an object's value is: a field's text, a slider's position, a combo box's
//! selection.

use super::{ObjectSays, OfElement, OfObject, Reads};
use crate::answers::{self, Attribute};
use crate::platform::{Access, Apis, Call, CallbackApis, Platform, TextField, Value};
use crate::values::uia_values::finite;
use crate::values::{
    Cached, Msaa, OpenedValue, Uia, answered, beside, given_text, number_of, real_of, text_of, uia,
};
use verbatim_model::property::props;
use verbatim_windows_calls::api::Witnessed;
use verbatim_windows_calls::api::msaa::numbers::role;
use verbatim_windows_calls::api::program::{Shape, StepRead};
use verbatim_windows_calls::raw::Raw;

/// The `Value` pattern's value, else the `RangeValue` pattern's as a
/// whole number, asked only without the first
/// (`NVDAObjects/UIA/__init__.py` 2358 to 2375), an empty value being one;
/// a value of File Explorer's items, their name again, included, which Core
/// leaves out (`control_behaviours::uia` there). A combo box, or a looping selector's list, with no `Value`
/// pattern has its first selected element's name
/// (`ComboBoxWithoutValuePattern`, 1377 to 1386 and 2746 to 2766); a
/// progress bar its own ([`Cached::value`]). NVDA catches the failure of no property
/// the value is made of, the class name and the control type included, by
/// which it makes the object.
impl OfElement for props::Value {
    const READS: Reads = Reads {
        ids: &[uia::VALUE],
        also: &[
            uia::RANGE_VALUE,
            uia::RANGE_MINIMUM,
            uia::RANGE_MAXIMUM,
            uia::CLASS_NAME,
            uia::CONTROL_TYPE,
            uia::IS_VALUE_PATTERN_AVAILABLE,
        ],
    };

    fn read<P: Apis>(from: &mut Uia<'_, P>) -> Call<Option<String>> {
        let mut cached = from.cached();
        let class = text_of(cached.ask(uia::CLASS_NAME).or_fail()?);
        let control_type = number_of(&cached.ask(uia::CONTROL_TYPE).or_fail()?);
        let looping = class.contains("LoopingSelector");
        let selector = control_type == Some(uia::control_type::COMBO_BOX)
            || (control_type == Some(uia::control_type::LIST) && looping);
        if selector && cached.lacks_value_pattern()? {
            return from.selected_name();
        }
        cached.value(control_type)
    }
}

/// The value: none for a tree view's item, NVDA's `TreeViewItem`
/// (`NVDAObjects/IAccessible/sysTreeView32.py` 84 and 85), and none
/// that is a whole number for an outline item, its `OutlineItem`
/// (`NVDAObjects/IAccessible/__init__.py` 2437 to 2443).
impl OfObject for props::Value {
    const SAYS: ObjectSays = ObjectSays::CALLS_AND_CAN_MISS;

    fn read<P: Apis>(from: &mut Msaa<'_, P>) -> Call<Option<String>> {
        if from.tree_view_item()? {
            return Ok(None);
        }
        let value = from.text(TextField::Value)?;
        if beside(from.role_field())? == Some(role::OUTLINEITEM)
            && let Some(text) = &value
            && text.trim().parse::<i128>().is_ok()
        {
            return Ok(None);
        }
        Ok(value)
    }
}

impl<A: CallbackApis + Witnessed> Cached<'_, A> {
    /// The value of an element of the control type `control_type` as its cache
    /// has it: a progress bar's range value as a percentage of its range
    /// (`ProgressBar`, 2933 to 2952), or any other's `Value` pattern's, else its
    /// `RangeValue` pattern's as a whole number (2358 to 2375).
    fn value(&mut self, control_type: Option<i32>) -> Call<Option<String>> {
        if control_type == Some(uia::control_type::PROGRESS_BAR) {
            let Some(range) = real_of(&self.ask(uia::RANGE_VALUE).or_fail()?) else {
                return Ok(given_text(self.ask(uia::VALUE).or_fail()?));
            };
            // A bound not given is UI Automation's default, 0.
            let low = real_of(&self.ask(uia::RANGE_MINIMUM).or_fail()?).unwrap_or(0.0);
            let high = real_of(&self.ask(uia::RANGE_MAXIMUM).or_fail()?).unwrap_or(0.0);
            let percent = if low.partial_cmp(&high) == Some(std::cmp::Ordering::Equal) {
                // No range: the raw value, as NVDA says it.
                range
            } else {
                (range - low) / (high - low) * 100.0
            };
            return Ok(Some(format!("{}%", finite(percent)?.rounded())));
        }
        if let Some(text) = given_text(self.ask(uia::VALUE).or_fail()?) {
            return Ok(Some(text));
        }
        let range = real_of(&self.ask(uia::RANGE_VALUE).or_fail()?);
        range.map(|range| Ok(finite(range)?.rounded())).transpose()
    }
}

impl<P: Apis> Uia<'_, P> {
    /// The first selected element's name. NVDA answers none when any of its
    /// calls fails, a selected element that has gone among them (2762 to 2766).
    fn selected_name(&mut self) -> Call<Option<String>> {
        const TAKEN: &str = "a selected element's name, taken as none";
        if let Some(name) = self.told.selected.take() {
            return Ok(name_of(&name));
        }
        let read = self
            .platform
            .ask_alone(self.element, self.window, Shape::Selected)?;
        if let Some(StepRead::Selected(Ok(told))) = read {
            let told = told.map_err(Platform::<P>::failed);
            return Ok(answered(told, TAKEN)?.and_then(|name| name_of(&name)));
        }
        let selected = self.platform.elements(self.element, uia::SELECTED_ITEMS);
        let Some(first) = answered(selected, TAKEN)?.and_then(|all| all.into_iter().next()) else {
            return Ok(None);
        };
        let name = self
            .platform
            .current(&first, uia::NAME, Access::DefaultIfLacking);
        Ok(answered(name, TAKEN)?.and_then(name_given))
    }
}

/// The name a program read of a selected element, none where there is none.
fn name_of(read: &Raw) -> Option<String> {
    match answers::attribute(read) {
        Attribute::Value(name) => name_given(name),
        Attribute::Object | Attribute::Unreadable => None,
    }
}

/// The name that `value` gives, where it is one.
fn name_given(value: Value) -> Option<String> {
    given_text(OpenedValue::of(uia::NAME, value))
}

#[cfg(test)]
mod tests;
