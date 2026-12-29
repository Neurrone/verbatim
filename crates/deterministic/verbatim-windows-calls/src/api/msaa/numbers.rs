//! MSAA's numbers and those of the `WinEvent`s that Verbatim's code names, each written
//! once here beside Windows' own name for it, in the shape of UI Automation's
//! ([`super::super::uia::numbers`]). `verbatim-ia2` compiles only where each is the number
//! that Windows gives that name. The ids of objects are the model's
//! ([`verbatim_model::objects::objid`]), since Core reads them.

/// Hands to the macro `$then` the numbers of MSAA and of the `WinEvent`s, a group for
/// each kind of thing that they number: in each group our name for it, then Windows'
/// own, with the field that holds its number where it has a type, and the number.
#[macro_export]
macro_rules! msaa_numbers {
    ($then:ident) => {
        $then! {
            event {
                SYSTEM_ALERT = EVENT_SYSTEM_ALERT(0x0002),
                SYSTEM_FOREGROUND = EVENT_SYSTEM_FOREGROUND(0x0003),
                SYSTEM_MENUSTART = EVENT_SYSTEM_MENUSTART(0x0004),
                SYSTEM_MENUEND = EVENT_SYSTEM_MENUEND(0x0005),
                SYSTEM_MENUPOPUPSTART = EVENT_SYSTEM_MENUPOPUPSTART(0x0006),
                SYSTEM_MENUPOPUPEND = EVENT_SYSTEM_MENUPOPUPEND(0x0007),
                SYSTEM_SCROLLINGSTART = EVENT_SYSTEM_SCROLLINGSTART(0x0012),
                SYSTEM_SWITCHEND = EVENT_SYSTEM_SWITCHEND(0x0015),
                SYSTEM_DESKTOPSWITCH = EVENT_SYSTEM_DESKTOPSWITCH(0x0020),
                OBJECT_DESTROY = EVENT_OBJECT_DESTROY(0x8001),
                OBJECT_SHOW = EVENT_OBJECT_SHOW(0x8002),
                OBJECT_HIDE = EVENT_OBJECT_HIDE(0x8003),
                OBJECT_FOCUS = EVENT_OBJECT_FOCUS(0x8005),
                OBJECT_SELECTION = EVENT_OBJECT_SELECTION(0x8006),
                OBJECT_SELECTIONADD = EVENT_OBJECT_SELECTIONADD(0x8007),
                OBJECT_SELECTIONREMOVE = EVENT_OBJECT_SELECTIONREMOVE(0x8008),
                OBJECT_SELECTIONWITHIN = EVENT_OBJECT_SELECTIONWITHIN(0x8009),
                OBJECT_STATECHANGE = EVENT_OBJECT_STATECHANGE(0x800A),
                OBJECT_LOCATIONCHANGE = EVENT_OBJECT_LOCATIONCHANGE(0x800B),
                OBJECT_NAMECHANGE = EVENT_OBJECT_NAMECHANGE(0x800C),
                OBJECT_DESCRIPTIONCHANGE = EVENT_OBJECT_DESCRIPTIONCHANGE(0x800D),
                OBJECT_VALUECHANGE = EVENT_OBJECT_VALUECHANGE(0x800E),
                OBJECT_LIVEREGIONCHANGED = EVENT_OBJECT_LIVEREGIONCHANGED(0x8019),
            }
            role {
                TITLEBAR = ROLE_SYSTEM_TITLEBAR(1),
                MENUBAR = ROLE_SYSTEM_MENUBAR(2),
                SCROLLBAR = ROLE_SYSTEM_SCROLLBAR(3),
                GRIP = ROLE_SYSTEM_GRIP(4),
                SOUND = ROLE_SYSTEM_SOUND(5),
                CURSOR = ROLE_SYSTEM_CURSOR(6),
                CARET = ROLE_SYSTEM_CARET(7),
                ALERT = ROLE_SYSTEM_ALERT(8),
                WINDOW = ROLE_SYSTEM_WINDOW(9),
                CLIENT = ROLE_SYSTEM_CLIENT(10),
                MENUPOPUP = ROLE_SYSTEM_MENUPOPUP(11),
                MENUITEM = ROLE_SYSTEM_MENUITEM(12),
                TOOLTIP = ROLE_SYSTEM_TOOLTIP(13),
                APPLICATION = ROLE_SYSTEM_APPLICATION(14),
                DOCUMENT = ROLE_SYSTEM_DOCUMENT(15),
                PANE = ROLE_SYSTEM_PANE(16),
                CHART = ROLE_SYSTEM_CHART(17),
                DIALOG = ROLE_SYSTEM_DIALOG(18),
                BORDER = ROLE_SYSTEM_BORDER(19),
                GROUPING = ROLE_SYSTEM_GROUPING(20),
                SEPARATOR = ROLE_SYSTEM_SEPARATOR(21),
                TOOLBAR = ROLE_SYSTEM_TOOLBAR(22),
                STATUSBAR = ROLE_SYSTEM_STATUSBAR(23),
                TABLE = ROLE_SYSTEM_TABLE(24),
                COLUMNHEADER = ROLE_SYSTEM_COLUMNHEADER(25),
                ROWHEADER = ROLE_SYSTEM_ROWHEADER(26),
                COLUMN = ROLE_SYSTEM_COLUMN(27),
                ROW = ROLE_SYSTEM_ROW(28),
                CELL = ROLE_SYSTEM_CELL(29),
                LINK = ROLE_SYSTEM_LINK(30),
                HELPBALLOON = ROLE_SYSTEM_HELPBALLOON(31),
                CHARACTER = ROLE_SYSTEM_CHARACTER(32),
                LIST = ROLE_SYSTEM_LIST(33),
                LISTITEM = ROLE_SYSTEM_LISTITEM(34),
                OUTLINE = ROLE_SYSTEM_OUTLINE(35),
                OUTLINEITEM = ROLE_SYSTEM_OUTLINEITEM(36),
                PAGETAB = ROLE_SYSTEM_PAGETAB(37),
                PROPERTYPAGE = ROLE_SYSTEM_PROPERTYPAGE(38),
                INDICATOR = ROLE_SYSTEM_INDICATOR(39),
                GRAPHIC = ROLE_SYSTEM_GRAPHIC(40),
                STATICTEXT = ROLE_SYSTEM_STATICTEXT(41),
                TEXT = ROLE_SYSTEM_TEXT(42),
                PUSHBUTTON = ROLE_SYSTEM_PUSHBUTTON(43),
                CHECKBUTTON = ROLE_SYSTEM_CHECKBUTTON(44),
                RADIOBUTTON = ROLE_SYSTEM_RADIOBUTTON(45),
                COMBOBOX = ROLE_SYSTEM_COMBOBOX(46),
                DROPLIST = ROLE_SYSTEM_DROPLIST(47),
                PROGRESSBAR = ROLE_SYSTEM_PROGRESSBAR(48),
                DIAL = ROLE_SYSTEM_DIAL(49),
                HOTKEYFIELD = ROLE_SYSTEM_HOTKEYFIELD(50),
                SLIDER = ROLE_SYSTEM_SLIDER(51),
                SPINBUTTON = ROLE_SYSTEM_SPINBUTTON(52),
                DIAGRAM = ROLE_SYSTEM_DIAGRAM(53),
                ANIMATION = ROLE_SYSTEM_ANIMATION(54),
                EQUATION = ROLE_SYSTEM_EQUATION(55),
                BUTTONDROPDOWN = ROLE_SYSTEM_BUTTONDROPDOWN(56),
                BUTTONMENU = ROLE_SYSTEM_BUTTONMENU(57),
                BUTTONDROPDOWNGRID = ROLE_SYSTEM_BUTTONDROPDOWNGRID(58),
                WHITESPACE = ROLE_SYSTEM_WHITESPACE(59),
                PAGETABLIST = ROLE_SYSTEM_PAGETABLIST(60),
                CLOCK = ROLE_SYSTEM_CLOCK(61),
                SPLITBUTTON = ROLE_SYSTEM_SPLITBUTTON(62),
                IPADDRESS = ROLE_SYSTEM_IPADDRESS(63),
                OUTLINEBUTTON = ROLE_SYSTEM_OUTLINEBUTTON(64),
            }
            state {
                UNAVAILABLE = STATE_SYSTEM_UNAVAILABLE.0(0x1),
                SELECTED = STATE_SYSTEM_SELECTED(0x2),
                FOCUSED = STATE_SYSTEM_FOCUSED(0x4),
                PRESSED = STATE_SYSTEM_PRESSED.0(0x8),
                CHECKED = STATE_SYSTEM_CHECKED(0x10),
                MIXED = STATE_SYSTEM_MIXED(0x20),
                READONLY = STATE_SYSTEM_READONLY(0x40),
                EXPANDED = STATE_SYSTEM_EXPANDED(0x200),
                COLLAPSED = STATE_SYSTEM_COLLAPSED(0x400),
                BUSY = STATE_SYSTEM_BUSY(0x800),
                INVISIBLE = STATE_SYSTEM_INVISIBLE.0(0x8000),
                OFFSCREEN = STATE_SYSTEM_OFFSCREEN.0(0x1_0000),
                FOCUSABLE = STATE_SYSTEM_FOCUSABLE.0(0x10_0000),
                SELECTABLE = STATE_SYSTEM_SELECTABLE(0x20_0000),
                LINKED = STATE_SYSTEM_LINKED(0x40_0000),
                TRAVERSED = STATE_SYSTEM_TRAVERSED(0x80_0000),
                MULTISELECTABLE = STATE_SYSTEM_MULTISELECTABLE(0x100_0000),
                PROTECTED = STATE_SYSTEM_PROTECTED(0x2000_0000),
                HASPOPUP = STATE_SYSTEM_HASPOPUP(0x4000_0000),
            }
        }
    };
}

/// Declares `msaa_numbers!`'s numbers, each group a module of its name.
macro_rules! declare {
    (event { $($events:tt)+ } role { $($roles:tt)+ } state { $($states:tt)+ }) => {
        /// The `WinEvent`s that the readers hear, but `IAccessible2`'s.
        pub mod event {
            verbatim_model::windows_numbers!(u32: $($events)+);
        }

        /// Every role.
        pub mod role {
            verbatim_model::windows_numbers!(i32: $($roles)+);
        }

        /// The bits of the states that the readers read.
        pub mod state {
            verbatim_model::windows_numbers!(i32: $($states)+);
        }
    };
}

msaa_numbers!(declare);
