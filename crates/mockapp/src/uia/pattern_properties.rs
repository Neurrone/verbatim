//! The properties that a control pattern gives an element, whose provider Windows
//! asks for some of them at the pattern's object.

use windows::Win32::UI::Accessibility::{
    UIA_AnnotationAnnotationTypeIdPropertyId, UIA_AnnotationAnnotationTypeNamePropertyId,
    UIA_AnnotationAuthorPropertyId, UIA_AnnotationDateTimePropertyId,
    UIA_AnnotationTargetPropertyId, UIA_DockDockPositionPropertyId, UIA_DragDropEffectPropertyId,
    UIA_DragDropEffectsPropertyId, UIA_DragGrabbedItemsPropertyId, UIA_DragIsGrabbedPropertyId,
    UIA_DropTargetDropTargetEffectPropertyId, UIA_DropTargetDropTargetEffectsPropertyId,
    UIA_ExpandCollapseExpandCollapseStatePropertyId, UIA_GridColumnCountPropertyId,
    UIA_GridItemColumnPropertyId, UIA_GridItemColumnSpanPropertyId,
    UIA_GridItemContainingGridPropertyId, UIA_GridItemRowPropertyId, UIA_GridItemRowSpanPropertyId,
    UIA_GridRowCountPropertyId, UIA_LegacyIAccessibleChildIdPropertyId,
    UIA_LegacyIAccessibleDefaultActionPropertyId, UIA_LegacyIAccessibleDescriptionPropertyId,
    UIA_LegacyIAccessibleHelpPropertyId, UIA_LegacyIAccessibleKeyboardShortcutPropertyId,
    UIA_LegacyIAccessibleNamePropertyId, UIA_LegacyIAccessibleRolePropertyId,
    UIA_LegacyIAccessibleSelectionPropertyId, UIA_LegacyIAccessibleStatePropertyId,
    UIA_LegacyIAccessibleValuePropertyId, UIA_MultipleViewCurrentViewPropertyId,
    UIA_MultipleViewSupportedViewsPropertyId, UIA_PROPERTY_ID, UIA_RangeValueIsReadOnlyPropertyId,
    UIA_RangeValueLargeChangePropertyId, UIA_RangeValueMaximumPropertyId,
    UIA_RangeValueMinimumPropertyId, UIA_RangeValueSmallChangePropertyId,
    UIA_RangeValueValuePropertyId, UIA_ScrollHorizontalScrollPercentPropertyId,
    UIA_ScrollHorizontalViewSizePropertyId, UIA_ScrollHorizontallyScrollablePropertyId,
    UIA_ScrollVerticalScrollPercentPropertyId, UIA_ScrollVerticalViewSizePropertyId,
    UIA_ScrollVerticallyScrollablePropertyId, UIA_Selection2CurrentSelectedItemPropertyId,
    UIA_Selection2FirstSelectedItemPropertyId, UIA_Selection2ItemCountPropertyId,
    UIA_Selection2LastSelectedItemPropertyId, UIA_SelectionCanSelectMultiplePropertyId,
    UIA_SelectionIsSelectionRequiredPropertyId, UIA_SelectionItemIsSelectedPropertyId,
    UIA_SelectionItemSelectionContainerPropertyId, UIA_SelectionSelectionPropertyId,
    UIA_SpreadsheetItemAnnotationObjectsPropertyId, UIA_SpreadsheetItemAnnotationTypesPropertyId,
    UIA_SpreadsheetItemFormulaPropertyId, UIA_StylesExtendedPropertiesPropertyId,
    UIA_StylesFillColorPropertyId, UIA_StylesFillPatternColorPropertyId,
    UIA_StylesFillPatternStylePropertyId, UIA_StylesShapePropertyId, UIA_StylesStyleIdPropertyId,
    UIA_StylesStyleNamePropertyId, UIA_TableColumnHeadersPropertyId,
    UIA_TableItemColumnHeaderItemsPropertyId, UIA_TableItemRowHeaderItemsPropertyId,
    UIA_TableRowHeadersPropertyId, UIA_TableRowOrColumnMajorPropertyId,
    UIA_ToggleToggleStatePropertyId, UIA_Transform2CanZoomPropertyId,
    UIA_Transform2ZoomLevelPropertyId, UIA_Transform2ZoomMaximumPropertyId,
    UIA_Transform2ZoomMinimumPropertyId, UIA_TransformCanMovePropertyId,
    UIA_TransformCanResizePropertyId, UIA_TransformCanRotatePropertyId,
    UIA_ValueIsReadOnlyPropertyId, UIA_ValueValuePropertyId, UIA_WindowCanMaximizePropertyId,
    UIA_WindowCanMinimizePropertyId, UIA_WindowIsModalPropertyId, UIA_WindowIsTopmostPropertyId,
    UIA_WindowWindowInteractionStatePropertyId, UIA_WindowWindowVisualStatePropertyId,
};

/// Whether `property`, by its numeric id, is one of a pattern's. Whether a pattern is
/// available is a property of the element.
pub(super) fn is_a_patterns(property: i32) -> bool {
    OF_A_PATTERN.contains(&UIA_PROPERTY_ID(property))
}

/// Every property of a pattern, in the order of their ids.
const OF_A_PATTERN: [UIA_PROPERTY_ID; 84] = [
    UIA_ValueValuePropertyId,
    UIA_ValueIsReadOnlyPropertyId,
    UIA_RangeValueValuePropertyId,
    UIA_RangeValueIsReadOnlyPropertyId,
    UIA_RangeValueMinimumPropertyId,
    UIA_RangeValueMaximumPropertyId,
    UIA_RangeValueLargeChangePropertyId,
    UIA_RangeValueSmallChangePropertyId,
    UIA_ScrollHorizontalScrollPercentPropertyId,
    UIA_ScrollHorizontalViewSizePropertyId,
    UIA_ScrollVerticalScrollPercentPropertyId,
    UIA_ScrollVerticalViewSizePropertyId,
    UIA_ScrollHorizontallyScrollablePropertyId,
    UIA_ScrollVerticallyScrollablePropertyId,
    UIA_SelectionSelectionPropertyId,
    UIA_SelectionCanSelectMultiplePropertyId,
    UIA_SelectionIsSelectionRequiredPropertyId,
    UIA_GridRowCountPropertyId,
    UIA_GridColumnCountPropertyId,
    UIA_GridItemRowPropertyId,
    UIA_GridItemColumnPropertyId,
    UIA_GridItemRowSpanPropertyId,
    UIA_GridItemColumnSpanPropertyId,
    UIA_GridItemContainingGridPropertyId,
    UIA_DockDockPositionPropertyId,
    UIA_ExpandCollapseExpandCollapseStatePropertyId,
    UIA_MultipleViewCurrentViewPropertyId,
    UIA_MultipleViewSupportedViewsPropertyId,
    UIA_WindowCanMaximizePropertyId,
    UIA_WindowCanMinimizePropertyId,
    UIA_WindowWindowVisualStatePropertyId,
    UIA_WindowWindowInteractionStatePropertyId,
    UIA_WindowIsModalPropertyId,
    UIA_WindowIsTopmostPropertyId,
    UIA_SelectionItemIsSelectedPropertyId,
    UIA_SelectionItemSelectionContainerPropertyId,
    UIA_TableRowHeadersPropertyId,
    UIA_TableColumnHeadersPropertyId,
    UIA_TableRowOrColumnMajorPropertyId,
    UIA_TableItemRowHeaderItemsPropertyId,
    UIA_TableItemColumnHeaderItemsPropertyId,
    UIA_ToggleToggleStatePropertyId,
    UIA_TransformCanMovePropertyId,
    UIA_TransformCanResizePropertyId,
    UIA_TransformCanRotatePropertyId,
    UIA_LegacyIAccessibleChildIdPropertyId,
    UIA_LegacyIAccessibleNamePropertyId,
    UIA_LegacyIAccessibleValuePropertyId,
    UIA_LegacyIAccessibleDescriptionPropertyId,
    UIA_LegacyIAccessibleRolePropertyId,
    UIA_LegacyIAccessibleStatePropertyId,
    UIA_LegacyIAccessibleHelpPropertyId,
    UIA_LegacyIAccessibleKeyboardShortcutPropertyId,
    UIA_LegacyIAccessibleSelectionPropertyId,
    UIA_LegacyIAccessibleDefaultActionPropertyId,
    UIA_AnnotationAnnotationTypeIdPropertyId,
    UIA_AnnotationAnnotationTypeNamePropertyId,
    UIA_AnnotationAuthorPropertyId,
    UIA_AnnotationDateTimePropertyId,
    UIA_AnnotationTargetPropertyId,
    UIA_StylesStyleIdPropertyId,
    UIA_StylesStyleNamePropertyId,
    UIA_StylesFillColorPropertyId,
    UIA_StylesFillPatternStylePropertyId,
    UIA_StylesShapePropertyId,
    UIA_StylesFillPatternColorPropertyId,
    UIA_StylesExtendedPropertiesPropertyId,
    UIA_SpreadsheetItemFormulaPropertyId,
    UIA_SpreadsheetItemAnnotationObjectsPropertyId,
    UIA_SpreadsheetItemAnnotationTypesPropertyId,
    UIA_Transform2CanZoomPropertyId,
    UIA_DragIsGrabbedPropertyId,
    UIA_DragDropEffectPropertyId,
    UIA_DragDropEffectsPropertyId,
    UIA_DropTargetDropTargetEffectPropertyId,
    UIA_DropTargetDropTargetEffectsPropertyId,
    UIA_DragGrabbedItemsPropertyId,
    UIA_Transform2ZoomLevelPropertyId,
    UIA_Transform2ZoomMinimumPropertyId,
    UIA_Transform2ZoomMaximumPropertyId,
    UIA_Selection2FirstSelectedItemPropertyId,
    UIA_Selection2LastSelectedItemPropertyId,
    UIA_Selection2CurrentSelectedItemPropertyId,
    UIA_Selection2ItemCountPropertyId,
];

#[cfg(test)]
mod tests {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
    };
    use windows::Win32::UI::Accessibility::{
        CUIAutomation, IUIAutomation, UIA_IsDialogPropertyId, UIA_RuntimeIdPropertyId,
    };

    use super::*;

    /// Of every property that the crate names, those of a pattern are the ones that
    /// Windows names by their pattern, as `ValuePattern.Value` is.
    #[test]
    fn a_patterns_properties_are_those_that_windows_names_by_it() {
        // SAFETY: this test's own thread, which holds no COM object but the one made
        // below.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
            .ok()
            .expect("COM starts");
        // SAFETY: COM is started on this thread.
        let uia: IUIAutomation =
            unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }
                .expect("UI Automation starts");
        for property in UIA_RuntimeIdPropertyId.0..=UIA_IsDialogPropertyId.0 {
            // SAFETY: a live object of this thread's own.
            let name = unsafe { uia.GetPropertyProgrammaticName(UIA_PROPERTY_ID(property)) }
                .expect("Windows names it")
                .to_string();
            assert_eq!(
                is_a_patterns(property),
                name.contains('.'),
                "{property} {name}"
            );
        }
    }
}
