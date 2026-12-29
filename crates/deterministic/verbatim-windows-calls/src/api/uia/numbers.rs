//! UI Automation's numbers that Verbatim's code names, each written once here beside
//! Windows' own name for it: every property, control type and member of the enumerations
//! that the readers read, and of the events, text attributes, annotations and styles
//! those that they name. `verbatim-uia` compiles only where each is the number that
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
                LOCALIZED_CONTROL_TYPE = UIA_LocalizedControlTypePropertyId(30004),
                NAME = UIA_NamePropertyId(30005),
                ACCELERATOR_KEY = UIA_AcceleratorKeyPropertyId(30006),
                ACCESS_KEY = UIA_AccessKeyPropertyId(30007),
                HAS_KEYBOARD_FOCUS = UIA_HasKeyboardFocusPropertyId(30008),
                IS_KEYBOARD_FOCUSABLE = UIA_IsKeyboardFocusablePropertyId(30009),
                IS_ENABLED = UIA_IsEnabledPropertyId(30010),
                AUTOMATION_ID = UIA_AutomationIdPropertyId(30011),
                CLASS_NAME = UIA_ClassNamePropertyId(30012),
                HELP_TEXT = UIA_HelpTextPropertyId(30013),
                CLICKABLE_POINT = UIA_ClickablePointPropertyId(30014),
                CULTURE = UIA_CulturePropertyId(30015),
                IS_CONTROL_ELEMENT = UIA_IsControlElementPropertyId(30016),
                IS_CONTENT_ELEMENT = UIA_IsContentElementPropertyId(30017),
                LABELED_BY = UIA_LabeledByPropertyId(30018),
                IS_PASSWORD = UIA_IsPasswordPropertyId(30019),
                NATIVE_WINDOW = UIA_NativeWindowHandlePropertyId(30020),
                ITEM_TYPE = UIA_ItemTypePropertyId(30021),
                IS_OFFSCREEN = UIA_IsOffscreenPropertyId(30022),
                ORIENTATION = UIA_OrientationPropertyId(30023),
                FRAMEWORK_ID = UIA_FrameworkIdPropertyId(30024),
                IS_REQUIRED = UIA_IsRequiredForFormPropertyId(30025),
                ITEM_STATUS = UIA_ItemStatusPropertyId(30026),
                IS_DOCK_PATTERN_AVAILABLE = UIA_IsDockPatternAvailablePropertyId(30027),
                IS_EXPAND_COLLAPSE_PATTERN_AVAILABLE = UIA_IsExpandCollapsePatternAvailablePropertyId(30028),
                IS_GRID_ITEM_PATTERN_AVAILABLE = UIA_IsGridItemPatternAvailablePropertyId(30029),
                IS_GRID_PATTERN_AVAILABLE = UIA_IsGridPatternAvailablePropertyId(30030),
                IS_INVOKE_PATTERN_AVAILABLE = UIA_IsInvokePatternAvailablePropertyId(30031),
                IS_MULTIPLE_VIEW_PATTERN_AVAILABLE = UIA_IsMultipleViewPatternAvailablePropertyId(30032),
                IS_RANGE_VALUE_PATTERN_AVAILABLE = UIA_IsRangeValuePatternAvailablePropertyId(30033),
                IS_SCROLL_PATTERN_AVAILABLE = UIA_IsScrollPatternAvailablePropertyId(30034),
                IS_SCROLL_ITEM_PATTERN_AVAILABLE = UIA_IsScrollItemPatternAvailablePropertyId(30035),
                IS_SELECTION_ITEM_PATTERN_AVAILABLE = UIA_IsSelectionItemPatternAvailablePropertyId(30036),
                IS_SELECTION_PATTERN_AVAILABLE = UIA_IsSelectionPatternAvailablePropertyId(30037),
                IS_TABLE_PATTERN_AVAILABLE = UIA_IsTablePatternAvailablePropertyId(30038),
                IS_TABLE_ITEM_PATTERN_AVAILABLE = UIA_IsTableItemPatternAvailablePropertyId(30039),
                HAS_TEXT = UIA_IsTextPatternAvailablePropertyId(30040),
                IS_TOGGLE_PATTERN_AVAILABLE = UIA_IsTogglePatternAvailablePropertyId(30041),
                IS_TRANSFORM_PATTERN_AVAILABLE = UIA_IsTransformPatternAvailablePropertyId(30042),
                IS_VALUE_PATTERN_AVAILABLE = UIA_IsValuePatternAvailablePropertyId(30043),
                IS_WINDOW_PATTERN_AVAILABLE = UIA_IsWindowPatternAvailablePropertyId(30044),
                VALUE = UIA_ValueValuePropertyId(30045),
                VALUE_IS_READ_ONLY = UIA_ValueIsReadOnlyPropertyId(30046),
                RANGE_VALUE = UIA_RangeValueValuePropertyId(30047),
                RANGE_VALUE_IS_READ_ONLY = UIA_RangeValueIsReadOnlyPropertyId(30048),
                RANGE_MINIMUM = UIA_RangeValueMinimumPropertyId(30049),
                RANGE_MAXIMUM = UIA_RangeValueMaximumPropertyId(30050),
                RANGE_VALUE_LARGE_CHANGE = UIA_RangeValueLargeChangePropertyId(30051),
                RANGE_VALUE_SMALL_CHANGE = UIA_RangeValueSmallChangePropertyId(30052),
                SCROLL_HORIZONTAL_SCROLL_PERCENT = UIA_ScrollHorizontalScrollPercentPropertyId(30053),
                SCROLL_HORIZONTAL_VIEW_SIZE = UIA_ScrollHorizontalViewSizePropertyId(30054),
                SCROLL_VERTICAL_SCROLL_PERCENT = UIA_ScrollVerticalScrollPercentPropertyId(30055),
                SCROLL_VERTICAL_VIEW_SIZE = UIA_ScrollVerticalViewSizePropertyId(30056),
                SCROLL_HORIZONTALLY_SCROLLABLE = UIA_ScrollHorizontallyScrollablePropertyId(30057),
                SCROLL_VERTICALLY_SCROLLABLE = UIA_ScrollVerticallyScrollablePropertyId(30058),
                SELECTED_ITEMS = UIA_SelectionSelectionPropertyId(30059),
                CAN_SELECT_MULTIPLE = UIA_SelectionCanSelectMultiplePropertyId(30060),
                SELECTION_IS_SELECTION_REQUIRED = UIA_SelectionIsSelectionRequiredPropertyId(30061),
                GRID_ROW_COUNT = UIA_GridRowCountPropertyId(30062),
                GRID_COLUMN_COUNT = UIA_GridColumnCountPropertyId(30063),
                GRID_ITEM_ROW = UIA_GridItemRowPropertyId(30064),
                GRID_ITEM_COLUMN = UIA_GridItemColumnPropertyId(30065),
                GRID_ITEM_ROW_SPAN = UIA_GridItemRowSpanPropertyId(30066),
                GRID_ITEM_COLUMN_SPAN = UIA_GridItemColumnSpanPropertyId(30067),
                CONTAINING_GRID = UIA_GridItemContainingGridPropertyId(30068),
                DOCK_POSITION = UIA_DockDockPositionPropertyId(30069),
                EXPAND_STATE = UIA_ExpandCollapseExpandCollapseStatePropertyId(30070),
                MULTIPLE_VIEW_CURRENT_VIEW = UIA_MultipleViewCurrentViewPropertyId(30071),
                MULTIPLE_VIEW_SUPPORTED_VIEWS = UIA_MultipleViewSupportedViewsPropertyId(30072),
                WINDOW_CAN_MAXIMIZE = UIA_WindowCanMaximizePropertyId(30073),
                WINDOW_CAN_MINIMIZE = UIA_WindowCanMinimizePropertyId(30074),
                WINDOW_VISUAL_STATE = UIA_WindowWindowVisualStatePropertyId(30075),
                WINDOW_INTERACTION_STATE = UIA_WindowWindowInteractionStatePropertyId(30076),
                WINDOW_IS_MODAL = UIA_WindowIsModalPropertyId(30077),
                WINDOW_IS_TOPMOST = UIA_WindowIsTopmostPropertyId(30078),
                IS_SELECTED = UIA_SelectionItemIsSelectedPropertyId(30079),
                SELECTION_CONTAINER = UIA_SelectionItemSelectionContainerPropertyId(30080),
                TABLE_ROW_HEADERS = UIA_TableRowHeadersPropertyId(30081),
                TABLE_COLUMN_HEADERS = UIA_TableColumnHeadersPropertyId(30082),
                TABLE_ROW_OR_COLUMN_MAJOR = UIA_TableRowOrColumnMajorPropertyId(30083),
                ROW_HEADER_ITEMS = UIA_TableItemRowHeaderItemsPropertyId(30084),
                COLUMN_HEADER_ITEMS = UIA_TableItemColumnHeaderItemsPropertyId(30085),
                TOGGLE_STATE = UIA_ToggleToggleStatePropertyId(30086),
                TRANSFORM_CAN_MOVE = UIA_TransformCanMovePropertyId(30087),
                TRANSFORM_CAN_RESIZE = UIA_TransformCanResizePropertyId(30088),
                TRANSFORM_CAN_ROTATE = UIA_TransformCanRotatePropertyId(30089),
                IS_LEGACY_IACCESSIBLE_PATTERN_AVAILABLE = UIA_IsLegacyIAccessiblePatternAvailablePropertyId(30090),
                LEGACY_CHILD_ID = UIA_LegacyIAccessibleChildIdPropertyId(30091),
                LEGACY_NAME = UIA_LegacyIAccessibleNamePropertyId(30092),
                LEGACY_VALUE = UIA_LegacyIAccessibleValuePropertyId(30093),
                LEGACY_DESCRIPTION = UIA_LegacyIAccessibleDescriptionPropertyId(30094),
                LEGACY_ROLE = UIA_LegacyIAccessibleRolePropertyId(30095),
                LEGACY_STATE = UIA_LegacyIAccessibleStatePropertyId(30096),
                LEGACY_HELP = UIA_LegacyIAccessibleHelpPropertyId(30097),
                LEGACY_KEYBOARD_SHORTCUT = UIA_LegacyIAccessibleKeyboardShortcutPropertyId(30098),
                LEGACY_SELECTION = UIA_LegacyIAccessibleSelectionPropertyId(30099),
                LEGACY_DEFAULT_ACTION = UIA_LegacyIAccessibleDefaultActionPropertyId(30100),
                ARIA_ROLE = UIA_AriaRolePropertyId(30101),
                ARIA_PROPERTIES = UIA_AriaPropertiesPropertyId(30102),
                IS_DATA_VALID = UIA_IsDataValidForFormPropertyId(30103),
                CONTROLLER_FOR = UIA_ControllerForPropertyId(30104),
                DESCRIBED_BY = UIA_DescribedByPropertyId(30105),
                FLOWS_TO = UIA_FlowsToPropertyId(30106),
                PROVIDER_DESCRIPTION = UIA_ProviderDescriptionPropertyId(30107),
                IS_ITEM_CONTAINER_PATTERN_AVAILABLE = UIA_IsItemContainerPatternAvailablePropertyId(30108),
                IS_VIRTUALIZED_ITEM_PATTERN_AVAILABLE = UIA_IsVirtualizedItemPatternAvailablePropertyId(30109),
                IS_SYNCHRONIZED_INPUT_PATTERN_AVAILABLE = UIA_IsSynchronizedInputPatternAvailablePropertyId(30110),
                OPTIMIZE_FOR_VISUAL_CONTENT = UIA_OptimizeForVisualContentPropertyId(30111),
                IS_OBJECT_MODEL_PATTERN_AVAILABLE = UIA_IsObjectModelPatternAvailablePropertyId(30112),
                ANNOTATION_TYPE_ID = UIA_AnnotationAnnotationTypeIdPropertyId(30113),
                ANNOTATION_TYPE_NAME = UIA_AnnotationAnnotationTypeNamePropertyId(30114),
                ANNOTATION_AUTHOR = UIA_AnnotationAuthorPropertyId(30115),
                ANNOTATION_DATE_TIME = UIA_AnnotationDateTimePropertyId(30116),
                ANNOTATION_TARGET = UIA_AnnotationTargetPropertyId(30117),
                IS_ANNOTATION_PATTERN_AVAILABLE = UIA_IsAnnotationPatternAvailablePropertyId(30118),
                IS_TEXT_PATTERN2_AVAILABLE = UIA_IsTextPattern2AvailablePropertyId(30119),
                STYLES_STYLE_ID = UIA_StylesStyleIdPropertyId(30120),
                STYLES_STYLE_NAME = UIA_StylesStyleNamePropertyId(30121),
                STYLES_FILL_COLOR = UIA_StylesFillColorPropertyId(30122),
                STYLES_FILL_PATTERN_STYLE = UIA_StylesFillPatternStylePropertyId(30123),
                STYLES_SHAPE = UIA_StylesShapePropertyId(30124),
                STYLES_FILL_PATTERN_COLOR = UIA_StylesFillPatternColorPropertyId(30125),
                STYLES_EXTENDED_PROPERTIES = UIA_StylesExtendedPropertiesPropertyId(30126),
                IS_STYLES_PATTERN_AVAILABLE = UIA_IsStylesPatternAvailablePropertyId(30127),
                IS_SPREADSHEET_PATTERN_AVAILABLE = UIA_IsSpreadsheetPatternAvailablePropertyId(30128),
                SPREADSHEET_ITEM_FORMULA = UIA_SpreadsheetItemFormulaPropertyId(30129),
                SPREADSHEET_ITEM_ANNOTATION_OBJECTS = UIA_SpreadsheetItemAnnotationObjectsPropertyId(30130),
                SPREADSHEET_ITEM_ANNOTATION_TYPES = UIA_SpreadsheetItemAnnotationTypesPropertyId(30131),
                IS_SPREADSHEET_ITEM_PATTERN_AVAILABLE = UIA_IsSpreadsheetItemPatternAvailablePropertyId(30132),
                TRANSFORM2_CAN_ZOOM = UIA_Transform2CanZoomPropertyId(30133),
                IS_TRANSFORM_PATTERN2_AVAILABLE = UIA_IsTransformPattern2AvailablePropertyId(30134),
                LIVE_SETTING = UIA_LiveSettingPropertyId(30135),
                IS_TEXT_CHILD_PATTERN_AVAILABLE = UIA_IsTextChildPatternAvailablePropertyId(30136),
                IS_DRAG_PATTERN_AVAILABLE = UIA_IsDragPatternAvailablePropertyId(30137),
                IS_GRABBED = UIA_DragIsGrabbedPropertyId(30138),
                DRAG_DROP_EFFECT = UIA_DragDropEffectPropertyId(30139),
                DRAG_DROP_EFFECTS = UIA_DragDropEffectsPropertyId(30140),
                IS_DROP_TARGET_PATTERN_AVAILABLE = UIA_IsDropTargetPatternAvailablePropertyId(30141),
                DROP_TARGET_EFFECT = UIA_DropTargetDropTargetEffectPropertyId(30142),
                DROP_TARGET_EFFECTS = UIA_DropTargetDropTargetEffectsPropertyId(30143),
                DRAG_GRABBED_ITEMS = UIA_DragGrabbedItemsPropertyId(30144),
                TRANSFORM2_ZOOM_LEVEL = UIA_Transform2ZoomLevelPropertyId(30145),
                TRANSFORM2_ZOOM_MINIMUM = UIA_Transform2ZoomMinimumPropertyId(30146),
                TRANSFORM2_ZOOM_MAXIMUM = UIA_Transform2ZoomMaximumPropertyId(30147),
                FLOWS_FROM = UIA_FlowsFromPropertyId(30148),
                IS_TEXT_EDIT_PATTERN_AVAILABLE = UIA_IsTextEditPatternAvailablePropertyId(30149),
                IS_PERIPHERAL = UIA_IsPeripheralPropertyId(30150),
                IS_CUSTOM_NAVIGATION_PATTERN_AVAILABLE = UIA_IsCustomNavigationPatternAvailablePropertyId(30151),
                POSITION_IN_SET = UIA_PositionInSetPropertyId(30152),
                SIZE_OF_SET = UIA_SizeOfSetPropertyId(30153),
                LEVEL = UIA_LevelPropertyId(30154),
                ANNOTATION_TYPES = UIA_AnnotationTypesPropertyId(30155),
                ANNOTATION_OBJECTS = UIA_AnnotationObjectsPropertyId(30156),
                LANDMARK_TYPE = UIA_LandmarkTypePropertyId(30157),
                LOCALIZED_LANDMARK_TYPE = UIA_LocalizedLandmarkTypePropertyId(30158),
                FULL_DESCRIPTION = UIA_FullDescriptionPropertyId(30159),
                FILL_COLOR = UIA_FillColorPropertyId(30160),
                OUTLINE_COLOR = UIA_OutlineColorPropertyId(30161),
                FILL_TYPE = UIA_FillTypePropertyId(30162),
                VISUAL_EFFECTS = UIA_VisualEffectsPropertyId(30163),
                OUTLINE_THICKNESS = UIA_OutlineThicknessPropertyId(30164),
                CENTER_POINT = UIA_CenterPointPropertyId(30165),
                ROTATION = UIA_RotationPropertyId(30166),
                SIZE = UIA_SizePropertyId(30167),
                IS_SELECTION_PATTERN2_AVAILABLE = UIA_IsSelectionPattern2AvailablePropertyId(30168),
                SELECTION2_FIRST_SELECTED_ITEM = UIA_Selection2FirstSelectedItemPropertyId(30169),
                SELECTION2_LAST_SELECTED_ITEM = UIA_Selection2LastSelectedItemPropertyId(30170),
                SELECTION2_CURRENT_SELECTED_ITEM = UIA_Selection2CurrentSelectedItemPropertyId(30171),
                SELECTED_COUNT = UIA_Selection2ItemCountPropertyId(30172),
                HEADING_LEVEL = UIA_HeadingLevelPropertyId(30173),
                IS_DIALOG = UIA_IsDialogPropertyId(30174),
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
            alignment {
                LEFT = HorizontalTextAlignment_Left(0),
                CENTERED = HorizontalTextAlignment_Centered(1),
                RIGHT = HorizontalTextAlignment_Right(2),
                JUSTIFIED = HorizontalTextAlignment_Justified(3),
            }
            bullet_style {
                OTHER = BulletStyle_Other(-1),
                NONE = BulletStyle_None(0),
                HOLLOW_ROUND_BULLET = BulletStyle_HollowRoundBullet(1),
                FILLED_ROUND_BULLET = BulletStyle_FilledRoundBullet(2),
                HOLLOW_SQUARE_BULLET = BulletStyle_HollowSquareBullet(3),
                FILLED_SQUARE_BULLET = BulletStyle_FilledSquareBullet(4),
                DASH_BULLET = BulletStyle_DashBullet(5),
            }
            line_style {
                OTHER = TextDecorationLineStyle_Other(-1),
                NONE = TextDecorationLineStyle_None(0),
                SINGLE = TextDecorationLineStyle_Single(1),
                WORDS_ONLY = TextDecorationLineStyle_WordsOnly(2),
                DOUBLE = TextDecorationLineStyle_Double(3),
                DOT = TextDecorationLineStyle_Dot(4),
                DASH = TextDecorationLineStyle_Dash(5),
                DASH_DOT = TextDecorationLineStyle_DashDot(6),
                DASH_DOT_DOT = TextDecorationLineStyle_DashDotDot(7),
                WAVY = TextDecorationLineStyle_Wavy(8),
                THICK_SINGLE = TextDecorationLineStyle_ThickSingle(9),
                DOUBLE_WAVY = TextDecorationLineStyle_DoubleWavy(11),
                THICK_WAVY = TextDecorationLineStyle_ThickWavy(12),
                LONG_DASH = TextDecorationLineStyle_LongDash(13),
                THICK_DASH = TextDecorationLineStyle_ThickDash(14),
                THICK_DASH_DOT = TextDecorationLineStyle_ThickDashDot(15),
                THICK_DASH_DOT_DOT = TextDecorationLineStyle_ThickDashDotDot(16),
                THICK_DOT = TextDecorationLineStyle_ThickDot(17),
                THICK_LONG_DASH = TextDecorationLineStyle_ThickLongDash(18),
            }
            toggle_state {
                OFF = ToggleState_Off(0),
                ON = ToggleState_On(1),
                INDETERMINATE = ToggleState_Indeterminate(2),
            }
            expand_state {
                COLLAPSED = ExpandCollapseState_Collapsed(0),
                EXPANDED = ExpandCollapseState_Expanded(1),
                PARTIALLY_EXPANDED = ExpandCollapseState_PartiallyExpanded(2),
                LEAF_NODE = ExpandCollapseState_LeafNode(3),
            }
            live_setting {
                OFF = Off(0),
                POLITE = Polite(1),
                ASSERTIVE = Assertive(2),
            }
            notification_kind {
                ITEM_ADDED = NotificationKind_ItemAdded(0),
                ITEM_REMOVED = NotificationKind_ItemRemoved(1),
                ACTION_COMPLETED = NotificationKind_ActionCompleted(2),
                ACTION_ABORTED = NotificationKind_ActionAborted(3),
                OTHER = NotificationKind_Other(4),
            }
            notification_processing {
                IMPORTANT_ALL = NotificationProcessing_ImportantAll(0),
                IMPORTANT_MOST_RECENT = NotificationProcessing_ImportantMostRecent(1),
                ALL = NotificationProcessing_All(2),
                MOST_RECENT = NotificationProcessing_MostRecent(3),
                CURRENT_THEN_MOST_RECENT = NotificationProcessing_CurrentThenMostRecent(4),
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
        $($enumeration:ident { $($members:tt)+ })+
    ) => {
        /// Every property.
        pub mod property {
            use crate::api::uia::UiaPropertyId;

            $(
                #[doc = concat!("`", stringify!($windows), "`.")]
                pub const $name: UiaPropertyId = UiaPropertyId($id);
            )+

            /// Every property. The API matrix reads each from a program's answer
            /// where a control lacks it, beside a call's
            /// (`contract::facts::defaults`).
            pub const PROPERTIES: &[UiaPropertyId] = &[$($name),+];
        }

        /// The events that the readers hear.
        pub mod event {
            verbatim_model::windows_numbers!(i32: $($events)+);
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
            verbatim_model::windows_numbers!(i32: $($annotations)+);
        }

        /// The styles that the reads name.
        pub mod style {
            verbatim_model::windows_numbers!(i32: $($styles)+);
        }

        /// Every type of control.
        pub mod control_type {
            verbatim_model::windows_numbers!(i32: $($type = $of_type($type_id),)+);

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

        $(
            /// An enumeration of UI Automation's, whole.
            pub mod $enumeration {
                verbatim_model::windows_numbers!(i32: $($members)+);
            }
        )+
    };
}

uia_numbers!(declare);
