//! UI Automation's numbers that Verbatim's code names, each written once here beside
//! Windows' own name for it. `verbatim-uia` compiles only where each is the number that
//! Windows gives that name.

/// Hands to the macro `$then` UI Automation's numbers, a group for each kind of thing
/// that they number: in each group our name for it, then Windows' own and its number.
#[macro_export]
macro_rules! uia_numbers {
    ($then:ident) => {
        $then! {
            property {
                RUNTIME_ID = UIA_RuntimeIdPropertyId(30000),
                BOUNDING_RECTANGLE = UIA_BoundingRectanglePropertyId(30001),
                PROCESS_ID = UIA_ProcessIdPropertyId(30002),
                CONTROL_TYPE = UIA_ControlTypePropertyId(30003),
                NAME = UIA_NamePropertyId(30005),
                ACCELERATOR_KEY = UIA_AcceleratorKeyPropertyId(30006),
                ACCESS_KEY = UIA_AccessKeyPropertyId(30007),
                HAS_KEYBOARD_FOCUS = UIA_HasKeyboardFocusPropertyId(30008),
                IS_KEYBOARD_FOCUSABLE = UIA_IsKeyboardFocusablePropertyId(30009),
                IS_ENABLED = UIA_IsEnabledPropertyId(30010),
                AUTOMATION_ID = UIA_AutomationIdPropertyId(30011),
                CLASS_NAME = UIA_ClassNamePropertyId(30012),
                IS_CONTROL_ELEMENT = UIA_IsControlElementPropertyId(30016),
                IS_CONTENT_ELEMENT = UIA_IsContentElementPropertyId(30017),
                IS_PASSWORD = UIA_IsPasswordPropertyId(30019),
                NATIVE_WINDOW = UIA_NativeWindowHandlePropertyId(30020),
                IS_OFFSCREEN = UIA_IsOffscreenPropertyId(30022),
                FRAMEWORK_ID = UIA_FrameworkIdPropertyId(30024),
                ITEM_STATUS = UIA_ItemStatusPropertyId(30026),
                IS_REQUIRED = UIA_IsRequiredForFormPropertyId(30025),
                IS_SELECTION_ITEM_PATTERN_AVAILABLE = UIA_IsSelectionItemPatternAvailablePropertyId(30036),
                IS_SELECTION_PATTERN_AVAILABLE = UIA_IsSelectionPatternAvailablePropertyId(30037),
                HELP_TEXT = UIA_HelpTextPropertyId(30013),
                HAS_TEXT = UIA_IsTextPatternAvailablePropertyId(30040),
                VALUE = UIA_ValueValuePropertyId(30045),
                VALUE_IS_READ_ONLY = UIA_ValueIsReadOnlyPropertyId(30046),
                IS_VALUE_PATTERN_AVAILABLE = UIA_IsValuePatternAvailablePropertyId(30043),
                RANGE_VALUE = UIA_RangeValueValuePropertyId(30047),
                RANGE_MINIMUM = UIA_RangeValueMinimumPropertyId(30049),
                RANGE_MAXIMUM = UIA_RangeValueMaximumPropertyId(30050),
                DRAG_DROP_EFFECT = UIA_DragDropEffectPropertyId(30139),
                DROP_TARGET_EFFECT = UIA_DropTargetDropTargetEffectPropertyId(30142),
                SELECTED_ITEMS = UIA_SelectionSelectionPropertyId(30059),
                CAN_SELECT_MULTIPLE = UIA_SelectionCanSelectMultiplePropertyId(30060),
                GRID_ROW_COUNT = UIA_GridRowCountPropertyId(30062),
                GRID_COLUMN_COUNT = UIA_GridColumnCountPropertyId(30063),
                GRID_ITEM_ROW = UIA_GridItemRowPropertyId(30064),
                GRID_ITEM_COLUMN = UIA_GridItemColumnPropertyId(30065),
                GRID_ITEM_ROW_SPAN = UIA_GridItemRowSpanPropertyId(30066),
                GRID_ITEM_COLUMN_SPAN = UIA_GridItemColumnSpanPropertyId(30067),
                EXPAND_STATE = UIA_ExpandCollapseExpandCollapseStatePropertyId(30070),
                IS_SELECTED = UIA_SelectionItemIsSelectedPropertyId(30079),
                TOGGLE_STATE = UIA_ToggleToggleStatePropertyId(30086),
                IS_DATA_VALID = UIA_IsDataValidForFormPropertyId(30103),
                CONTROLLER_FOR = UIA_ControllerForPropertyId(30104),
                PROVIDER_DESCRIPTION = UIA_ProviderDescriptionPropertyId(30107),
                ANNOTATION_TYPES = UIA_AnnotationTypesPropertyId(30155),
                IS_GRABBED = UIA_DragIsGrabbedPropertyId(30138),
                POSITION_IN_SET = UIA_PositionInSetPropertyId(30152),
                SIZE_OF_SET = UIA_SizeOfSetPropertyId(30153),
                LEVEL = UIA_LevelPropertyId(30154),
                FULL_DESCRIPTION = UIA_FullDescriptionPropertyId(30159),
                IS_DIALOG = UIA_IsDialogPropertyId(30174),
                LOCALIZED_CONTROL_TYPE = UIA_LocalizedControlTypePropertyId(30004),
                IS_TABLE_PATTERN_AVAILABLE = UIA_IsTablePatternAvailablePropertyId(30038),
                IS_INVOKE_PATTERN_AVAILABLE = UIA_IsInvokePatternAvailablePropertyId(30031),
                SELECTION_CONTAINER = UIA_SelectionItemSelectionContainerPropertyId(30080),
                SELECTED_COUNT = UIA_Selection2ItemCountPropertyId(30172),
                CONTAINING_GRID = UIA_GridItemContainingGridPropertyId(30068),
                ROW_HEADER_ITEMS = UIA_TableItemRowHeaderItemsPropertyId(30084),
                COLUMN_HEADER_ITEMS = UIA_TableItemColumnHeaderItemsPropertyId(30085),
                ARIA_ROLE = UIA_AriaRolePropertyId(30101),
                ARIA_PROPERTIES = UIA_AriaPropertiesPropertyId(30102),
                LANDMARK_TYPE = UIA_LandmarkTypePropertyId(30157),
                LEGACY_DESCRIPTION = UIA_LegacyIAccessibleDescriptionPropertyId(30094),
                LEGACY_STATE = UIA_LegacyIAccessibleStatePropertyId(30096),
                LIVE_SETTING = UIA_LiveSettingPropertyId(30135),
            }
        }
    };
}

/// Declares `uia_numbers!`'s numbers, each group a module of its name.
macro_rules! declare {
    (
        property { $($name:ident = $windows:ident($id:literal),)+ }
    ) => {
        /// The properties that the reads name.
        pub mod property {
            use crate::api::uia::UiaPropertyId;

            $(
                #[doc = concat!("`", stringify!($windows), "`.")]
                pub const $name: UiaPropertyId = UiaPropertyId($id);
            )+

            /// Every property that a read can ask. The API matrix reads each
            /// from a program's answer where a control lacks it, beside a
            /// call's (`contract::facts::defaults`), so a new one joins that case.
            pub const PROPERTIES: &[UiaPropertyId] = &[$($name),+];
        }
    };
}

uia_numbers!(declare);
