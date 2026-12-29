//! What the cache that a remote program filled holds of a property its element
//! does not have. A call's cache holds UI Automation's "not supported" sentinel
//! there; a program's holds the property's default alone, which reads like an
//! answer of the application: a button would be a half-pressed toggle button.
//! `crates/verbatim-api-matrix`, `contract::facts::defaults`, compares the two for
//! every property.

use verbatim_model::property::PROPERTIES;
use verbatim_reader_rules::api_reads::rows;
use verbatim_windows_calls::api::uia::UiaPropertyId;
use windows::Win32::UI::Accessibility::{
    UIA_AnnotationTypesPropertyId, UIA_DragIsGrabbedPropertyId,
    UIA_ExpandCollapseExpandCollapseStatePropertyId, UIA_GridColumnCountPropertyId,
    UIA_GridItemColumnPropertyId, UIA_GridItemColumnSpanPropertyId,
    UIA_GridItemContainingGridPropertyId, UIA_GridItemRowPropertyId, UIA_GridItemRowSpanPropertyId,
    UIA_GridRowCountPropertyId, UIA_HasKeyboardFocusPropertyId, UIA_IsDialogPropertyId,
    UIA_IsDragPatternAvailablePropertyId, UIA_IsExpandCollapsePatternAvailablePropertyId,
    UIA_IsGridItemPatternAvailablePropertyId, UIA_IsGridPatternAvailablePropertyId,
    UIA_IsInvokePatternAvailablePropertyId, UIA_IsKeyboardFocusablePropertyId,
    UIA_IsLegacyIAccessiblePatternAvailablePropertyId, UIA_IsOffscreenPropertyId,
    UIA_IsPasswordPropertyId, UIA_IsRangeValuePatternAvailablePropertyId,
    UIA_IsRequiredForFormPropertyId, UIA_IsSelectionItemPatternAvailablePropertyId,
    UIA_IsSelectionPatternAvailablePropertyId, UIA_IsTableItemPatternAvailablePropertyId,
    UIA_IsTablePatternAvailablePropertyId, UIA_IsTextPatternAvailablePropertyId,
    UIA_IsTogglePatternAvailablePropertyId, UIA_IsValuePatternAvailablePropertyId,
    UIA_LegacyIAccessibleDescriptionPropertyId, UIA_LegacyIAccessibleStatePropertyId,
    UIA_PROPERTY_ID, UIA_ProcessIdPropertyId, UIA_RangeValueMaximumPropertyId,
    UIA_RangeValueMinimumPropertyId, UIA_RangeValueValuePropertyId,
    UIA_SelectionCanSelectMultiplePropertyId, UIA_SelectionItemIsSelectedPropertyId,
    UIA_SelectionItemSelectionContainerPropertyId, UIA_TableItemColumnHeaderItemsPropertyId,
    UIA_TableItemRowHeaderItemsPropertyId, UIA_ToggleToggleStatePropertyId,
    UIA_ValueIsReadOnlyPropertyId, UIA_ValueValuePropertyId,
};

/// What tells that an element whose cache a program filled lacks a property.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LackTold {
    /// The property that says whether its pattern is there, which the program
    /// caches beside it, so that it costs no instruction for an element.
    ByPattern(i32),
    /// It is such a property: false is that it is lacking.
    ByItself,
    /// Nothing, and nothing need be: its default is an empty text or list,
    /// zero or false, or true for whether an element is content, which every
    /// read takes as none.
    AsNone,
    /// The program alone, which asks the element: a property that none of the
    /// lists here names is one. UI Automation tells of most so, but not of the spans of
    /// a grid's item ([`PATTERNS`]).
    ByProgram,
}

/// The properties of each pattern that a read asks, by the one that says whether
/// it is there. A program could ask an element for most of them, at three instructions
/// each, which costs a long line another run (`crates/verbatim-api-matrix`,
/// `contract::facts::fields`). It could not for how many rows and columns a grid's item
/// spans: UI Automation answers 1 for an element that is none, even with its default
/// left out, which `contract::facts::defaults` sees.
const PATTERNS: [(UIA_PROPERTY_ID, &[UIA_PROPERTY_ID]); 14] = [
    (
        UIA_IsTogglePatternAvailablePropertyId,
        &[UIA_ToggleToggleStatePropertyId],
    ),
    (
        UIA_IsExpandCollapsePatternAvailablePropertyId,
        &[UIA_ExpandCollapseExpandCollapseStatePropertyId],
    ),
    (
        UIA_IsSelectionItemPatternAvailablePropertyId,
        &[
            UIA_SelectionItemIsSelectedPropertyId,
            UIA_SelectionItemSelectionContainerPropertyId,
        ],
    ),
    (
        UIA_IsSelectionPatternAvailablePropertyId,
        &[UIA_SelectionCanSelectMultiplePropertyId],
    ),
    (
        UIA_IsValuePatternAvailablePropertyId,
        &[UIA_ValueValuePropertyId, UIA_ValueIsReadOnlyPropertyId],
    ),
    (
        UIA_IsRangeValuePatternAvailablePropertyId,
        &[
            UIA_RangeValueValuePropertyId,
            UIA_RangeValueMinimumPropertyId,
            UIA_RangeValueMaximumPropertyId,
        ],
    ),
    (
        UIA_IsGridPatternAvailablePropertyId,
        &[UIA_GridRowCountPropertyId, UIA_GridColumnCountPropertyId],
    ),
    (
        UIA_IsGridItemPatternAvailablePropertyId,
        &[
            UIA_GridItemRowPropertyId,
            UIA_GridItemColumnPropertyId,
            UIA_GridItemRowSpanPropertyId,
            UIA_GridItemColumnSpanPropertyId,
            UIA_GridItemContainingGridPropertyId,
        ],
    ),
    (
        UIA_IsTableItemPatternAvailablePropertyId,
        &[
            UIA_TableItemRowHeaderItemsPropertyId,
            UIA_TableItemColumnHeaderItemsPropertyId,
        ],
    ),
    (
        UIA_IsLegacyIAccessiblePatternAvailablePropertyId,
        &[
            UIA_LegacyIAccessibleStatePropertyId,
            UIA_LegacyIAccessibleDescriptionPropertyId,
        ],
    ),
    (
        UIA_IsDragPatternAvailablePropertyId,
        &[UIA_DragIsGrabbedPropertyId],
    ),
    // Read for themselves, with no property of theirs.
    (UIA_IsTextPatternAvailablePropertyId, &[]),
    (UIA_IsTablePatternAvailablePropertyId, &[]),
    (UIA_IsInvokePatternAvailablePropertyId, &[]),
];

/// The properties of [`LackTold::AsNone`] but those a property's row tells
/// ([`row_takes_as_none`]). Asked of the element they cost another run too, where a
/// program is lent less.
const AS_NONE: [UIA_PROPERTY_ID; 8] = [
    UIA_AnnotationTypesPropertyId,
    UIA_HasKeyboardFocusPropertyId,
    UIA_IsDialogPropertyId,
    UIA_IsKeyboardFocusablePropertyId,
    UIA_IsOffscreenPropertyId,
    UIA_IsPasswordPropertyId,
    UIA_IsRequiredForFormPropertyId,
    UIA_ProcessIdPropertyId,
];

/// Whether a property's row asks `property` and takes its default as none.
fn row_takes_as_none(property: UiaPropertyId) -> bool {
    let mut rows = PROPERTIES.iter().filter_map(|entry| rows(entry.id).uia);
    rows.any(|row| row.ids.contains(&property) && row.conversion.takes_a_default_as_none())
}

/// Those of `properties` of which a program itself must tell whether each
/// element lacks them, in order ([`LackTold::ByProgram`]).
#[must_use]
pub fn told_by_program(properties: &[i32]) -> Vec<i32> {
    let ids = properties.iter().copied();
    ids.filter(|id| lack_told(*id) == LackTold::ByProgram)
        .collect()
}

/// What tells that an element lacks `property`.
#[must_use]
pub fn lack_told(property: i32) -> LackTold {
    let property = UIA_PROPERTY_ID(property);
    for (available, properties) in PATTERNS {
        if available == property {
            return LackTold::ByItself;
        }
        if properties.contains(&property) {
            return LackTold::ByPattern(available.0);
        }
    }
    if AS_NONE.contains(&property) || row_takes_as_none(UiaPropertyId(property.0)) {
        return LackTold::AsNone;
    }
    LackTold::ByProgram
}
