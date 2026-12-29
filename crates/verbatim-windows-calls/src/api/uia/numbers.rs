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
            event {
                MENU_OPENED = UIA_MenuOpenedEventId(20003),
                PROPERTY_CHANGED = UIA_AutomationPropertyChangedEventId(20004),
                FOCUS_CHANGED = UIA_AutomationFocusChangedEventId(20005),
                ELEMENT_SELECTED = UIA_SelectionItem_ElementSelectedEventId(20012),
                TEXT_SELECTION_CHANGED = UIA_Text_TextSelectionChangedEventId(20014),
                TEXT_CHANGED = UIA_Text_TextChangedEventId(20015),
                WINDOW_OPENED = UIA_Window_WindowOpenedEventId(20016),
                TOOL_TIP_OPENED = UIA_ToolTipOpenedEventId(20000),
                LAYOUT_INVALIDATED = UIA_LayoutInvalidatedEventId(20008),
                ADDED_TO_SELECTION = UIA_SelectionItem_ElementAddedToSelectionEventId(20010),
                REMOVED_FROM_SELECTION = UIA_SelectionItem_ElementRemovedFromSelectionEventId(20011),
                SYSTEM_ALERT = UIA_SystemAlertEventId(20023),
                LIVE_REGION_CHANGED = UIA_LiveRegionChangedEventId(20024),
                DRAG_START = UIA_Drag_DragStartEventId(20026),
                DRAG_CANCEL = UIA_Drag_DragCancelEventId(20027),
                DRAG_COMPLETE = UIA_Drag_DragCompleteEventId(20028),
            }
            attribute {
                BACKGROUND_COLOR = UIA_BackgroundColorAttributeId(40001),
                BULLET_STYLE = UIA_BulletStyleAttributeId(40002),
                CULTURE = UIA_CultureAttributeId(40004),
                FONT_NAME = UIA_FontNameAttributeId(40005),
                FONT_SIZE = UIA_FontSizeAttributeId(40006),
                FONT_WEIGHT = UIA_FontWeightAttributeId(40007),
                FOREGROUND_COLOR = UIA_ForegroundColorAttributeId(40008),
                ALIGNMENT = UIA_HorizontalTextAlignmentAttributeId(40009),
                INDENT_FIRST_LINE = UIA_IndentationFirstLineAttributeId(40010),
                INDENT_LEADING = UIA_IndentationLeadingAttributeId(40011),
                INDENT_TRAILING = UIA_IndentationTrailingAttributeId(40012),
                IS_ITALIC = UIA_IsItalicAttributeId(40014),
                IS_READ_ONLY = UIA_IsReadOnlyAttributeId(40015),
                IS_SUBSCRIPT = UIA_IsSubscriptAttributeId(40016),
                IS_SUPERSCRIPT = UIA_IsSuperscriptAttributeId(40017),
                STRIKETHROUGH_STYLE = UIA_StrikethroughStyleAttributeId(40026),
                UNDERLINE_STYLE = UIA_UnderlineStyleAttributeId(40030),
                ANNOTATION_TYPES = UIA_AnnotationTypesAttributeId(40031),
                STYLE_NAME = UIA_StyleNameAttributeId(40033),
                STYLE_ID = UIA_StyleIdAttributeId(40034),
                LINK = UIA_LinkAttributeId(40035),
                LINE_SPACING = UIA_LineSpacingAttributeId(40040),
            }
            annotation {
                SPELLING_ERROR = AnnotationType_SpellingError(60001),
                GRAMMAR_ERROR = AnnotationType_GrammarError(60002),
                COMMENT = AnnotationType_Comment(60003),
                INSERTION = AnnotationType_InsertionChange(60011),
                DELETION = AnnotationType_DeletionChange(60012),
            }
            style {
                HEADING_1 = StyleId_Heading1(70001),
            }
            control_type {
                BUTTON = UIA_ButtonControlTypeId(50000),
                CALENDAR = UIA_CalendarControlTypeId(50001),
                CHECK_BOX = UIA_CheckBoxControlTypeId(50002),
                COMBO_BOX = UIA_ComboBoxControlTypeId(50003),
                EDIT = UIA_EditControlTypeId(50004),
                HYPERLINK = UIA_HyperlinkControlTypeId(50005),
                IMAGE = UIA_ImageControlTypeId(50006),
                LIST_ITEM = UIA_ListItemControlTypeId(50007),
                LIST = UIA_ListControlTypeId(50008),
                MENU = UIA_MenuControlTypeId(50009),
                MENU_BAR = UIA_MenuBarControlTypeId(50010),
                MENU_ITEM = UIA_MenuItemControlTypeId(50011),
                PROGRESS_BAR = UIA_ProgressBarControlTypeId(50012),
                RADIO_BUTTON = UIA_RadioButtonControlTypeId(50013),
                SCROLL_BAR = UIA_ScrollBarControlTypeId(50014),
                SLIDER = UIA_SliderControlTypeId(50015),
                SPINNER = UIA_SpinnerControlTypeId(50016),
                STATUS_BAR = UIA_StatusBarControlTypeId(50017),
                TAB = UIA_TabControlTypeId(50018),
                TAB_ITEM = UIA_TabItemControlTypeId(50019),
                TEXT = UIA_TextControlTypeId(50020),
                TOOL_BAR = UIA_ToolBarControlTypeId(50021),
                TOOL_TIP = UIA_ToolTipControlTypeId(50022),
                TREE = UIA_TreeControlTypeId(50023),
                TREE_ITEM = UIA_TreeItemControlTypeId(50024),
                CUSTOM = UIA_CustomControlTypeId(50025),
                GROUP = UIA_GroupControlTypeId(50026),
                THUMB = UIA_ThumbControlTypeId(50027),
                DATA_GRID = UIA_DataGridControlTypeId(50028),
                DATA_ITEM = UIA_DataItemControlTypeId(50029),
                DOCUMENT = UIA_DocumentControlTypeId(50030),
                SPLIT_BUTTON = UIA_SplitButtonControlTypeId(50031),
                WINDOW = UIA_WindowControlTypeId(50032),
                PANE = UIA_PaneControlTypeId(50033),
                HEADER = UIA_HeaderControlTypeId(50034),
                HEADER_ITEM = UIA_HeaderItemControlTypeId(50035),
                TABLE = UIA_TableControlTypeId(50036),
                TITLE_BAR = UIA_TitleBarControlTypeId(50037),
                SEPARATOR = UIA_SeparatorControlTypeId(50038),
                SEMANTIC_ZOOM = UIA_SemanticZoomControlTypeId(50039),
                APP_BAR = UIA_AppBarControlTypeId(50040),
            }
        }
    };
}

/// Declares `uia_numbers!`'s numbers, each group a module of its name.
macro_rules! declare {
    (
        property { $($name:ident = $windows:ident($id:literal),)+ }
        event { $($events:tt)+ }
        attribute { $($attribute:ident = $of_attribute:ident($attribute_id:literal),)+ }
        annotation { $($annotations:tt)+ }
        style { $($styles:tt)+ }
        control_type { $($type:ident = $of_type:ident($type_id:literal),)+ }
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

        /// The events that the readers hear.
        pub mod event {
            plain!($($events)+);
        }

        /// The text attributes that the reads name.
        pub mod attribute {
            use crate::api::uia::UiaAttributeId;

            $(
                #[doc = concat!("`", stringify!($of_attribute), "`.")]
                pub const $attribute: UiaAttributeId = UiaAttributeId($attribute_id);
            )+
        }

        /// The kinds of annotation that the reads name.
        pub mod annotation {
            plain!($($annotations)+);
        }

        /// The styles that the reads name.
        pub mod style {
            plain!($($styles)+);
        }

        /// Every type of control.
        pub mod control_type {
            plain!($($type = $of_type($type_id),)+);

            /// The name of the control type `id`: Windows' own for its number,
            /// `UIA_ButtonControlTypeId`'s being `Button`.
            #[must_use]
            pub fn name(id: i32) -> Option<&'static str> {
                let windows = match id {
                    $($type_id => stringify!($of_type),)+
                    _ => return None,
                };
                windows.strip_prefix("UIA_")?.strip_suffix("ControlTypeId")
            }
        }
    };
}

/// Declares numbers that have no type of their own.
macro_rules! plain {
    ($($name:ident = $windows:ident($id:literal),)+) => {
        $(
            #[doc = concat!("`", stringify!($windows), "`.")]
            pub const $name: i32 = $id;
        )+
    };
}

uia_numbers!(declare);
