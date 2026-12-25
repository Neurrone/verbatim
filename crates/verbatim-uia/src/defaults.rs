//! What the cache that a remote program filled holds of a property its element
//! does not have. A call's cache holds UI Automation's "not supported" sentinel
//! there; a program's holds the property's default alone, which reads like an
//! answer of the application: a button would be a half-pressed toggle button.
//! `crates/verbatim-api-matrix`, `contract::facts::defaults`, compares the two for
//! every property.

use windows::Win32::UI::Accessibility::{
    UIA_AcceleratorKeyPropertyId, UIA_AccessKeyPropertyId, UIA_AnnotationTypesPropertyId,
    UIA_AriaPropertiesPropertyId, UIA_AriaRolePropertyId, UIA_AutomationIdPropertyId,
    UIA_ClassNamePropertyId, UIA_DragIsGrabbedPropertyId,
    UIA_ExpandCollapseExpandCollapseStatePropertyId, UIA_FrameworkIdPropertyId,
    UIA_FullDescriptionPropertyId, UIA_GridColumnCountPropertyId, UIA_GridItemColumnPropertyId,
    UIA_GridItemColumnSpanPropertyId, UIA_GridItemContainingGridPropertyId,
    UIA_GridItemRowPropertyId, UIA_GridItemRowSpanPropertyId, UIA_GridRowCountPropertyId,
    UIA_HasKeyboardFocusPropertyId, UIA_HelpTextPropertyId, UIA_IsContentElementPropertyId,
    UIA_IsControlElementPropertyId, UIA_IsDialogPropertyId, UIA_IsDragPatternAvailablePropertyId,
    UIA_IsExpandCollapsePatternAvailablePropertyId, UIA_IsGridItemPatternAvailablePropertyId,
    UIA_IsGridPatternAvailablePropertyId, UIA_IsInvokePatternAvailablePropertyId,
    UIA_IsKeyboardFocusablePropertyId, UIA_IsLegacyIAccessiblePatternAvailablePropertyId,
    UIA_IsOffscreenPropertyId, UIA_IsPasswordPropertyId,
    UIA_IsRangeValuePatternAvailablePropertyId, UIA_IsRequiredForFormPropertyId,
    UIA_IsSelectionItemPatternAvailablePropertyId, UIA_IsSelectionPatternAvailablePropertyId,
    UIA_IsTableItemPatternAvailablePropertyId, UIA_IsTablePatternAvailablePropertyId,
    UIA_IsTextPatternAvailablePropertyId, UIA_IsTogglePatternAvailablePropertyId,
    UIA_IsValuePatternAvailablePropertyId, UIA_ItemStatusPropertyId, UIA_LandmarkTypePropertyId,
    UIA_LegacyIAccessibleDescriptionPropertyId, UIA_LegacyIAccessibleStatePropertyId,
    UIA_LevelPropertyId, UIA_LocalizedControlTypePropertyId, UIA_NamePropertyId,
    UIA_NativeWindowHandlePropertyId, UIA_PROPERTY_ID, UIA_PositionInSetPropertyId,
    UIA_ProcessIdPropertyId, UIA_ProviderDescriptionPropertyId, UIA_RangeValueMaximumPropertyId,
    UIA_RangeValueMinimumPropertyId, UIA_RangeValueValuePropertyId,
    UIA_SelectionCanSelectMultiplePropertyId, UIA_SelectionItemIsSelectedPropertyId,
    UIA_SelectionItemSelectionContainerPropertyId, UIA_SizeOfSetPropertyId,
    UIA_TableItemColumnHeaderItemsPropertyId, UIA_TableItemRowHeaderItemsPropertyId,
    UIA_ToggleToggleStatePropertyId, UIA_ValueIsReadOnlyPropertyId, UIA_ValueValuePropertyId,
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
    /// lists here names is one, so that a new one is told rightly.
    ByProgram,
}

/// The properties of each pattern that a read asks, by the one that says whether
/// it is there.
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

/// The properties of [`LackTold::AsNone`].
const AS_NONE: [UIA_PROPERTY_ID; 28] = [
    UIA_AcceleratorKeyPropertyId,
    UIA_AccessKeyPropertyId,
    UIA_AnnotationTypesPropertyId,
    UIA_AriaPropertiesPropertyId,
    UIA_AriaRolePropertyId,
    UIA_AutomationIdPropertyId,
    UIA_ClassNamePropertyId,
    UIA_FrameworkIdPropertyId,
    UIA_FullDescriptionPropertyId,
    UIA_HasKeyboardFocusPropertyId,
    UIA_HelpTextPropertyId,
    UIA_IsContentElementPropertyId,
    UIA_IsControlElementPropertyId,
    UIA_IsDialogPropertyId,
    UIA_IsKeyboardFocusablePropertyId,
    UIA_IsOffscreenPropertyId,
    UIA_IsPasswordPropertyId,
    UIA_IsRequiredForFormPropertyId,
    UIA_ItemStatusPropertyId,
    UIA_LandmarkTypePropertyId,
    UIA_LevelPropertyId,
    UIA_LocalizedControlTypePropertyId,
    UIA_NamePropertyId,
    UIA_NativeWindowHandlePropertyId,
    UIA_PositionInSetPropertyId,
    UIA_ProcessIdPropertyId,
    UIA_ProviderDescriptionPropertyId,
    UIA_SizeOfSetPropertyId,
];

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
    if AS_NONE.contains(&property) {
        return LackTold::AsNone;
    }
    LackTold::ByProgram
}
