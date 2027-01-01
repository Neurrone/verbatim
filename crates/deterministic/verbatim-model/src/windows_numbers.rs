//! Windows' own numbers that Core reads, each written once here beside Windows' own name
//! for it, and the macro that declares such a list, which `verbatim-windows-calls`'s
//! lists use too. `verbatim-ia2` compiles only where each number here is the one that
//! Windows gives that name.

/// Declares a constant of the type `$of` for each number of a list: our name for it,
/// then Windows' own, with the field that holds its number where it has a type, and the
/// number.
#[macro_export]
macro_rules! windows_numbers {
    ($of:ty: $($name:ident = $windows:ident $(.$field:tt)?($number:literal),)+) => {
        $(
            #[doc = concat!("`", stringify!($windows), "`.")]
            pub const $name: $of = $number;
        )+
    };
}

/// Hands to the macro `$then` the numbers of Windows' own that Core reads, a group for
/// each kind of thing that they number ([`windows_numbers!`]).
#[macro_export]
macro_rules! core_windows_numbers {
    ($then:ident) => {
        $then! {
            objid {
                WINDOW = OBJID_WINDOW.0(0),
                SYSMENU = OBJID_SYSMENU.0(-1),
                TITLEBAR = OBJID_TITLEBAR.0(-2),
                MENU = OBJID_MENU.0(-3),
                CLIENT = OBJID_CLIENT.0(-4),
                CARET = OBJID_CARET.0(-8),
                CURSOR = OBJID_CURSOR.0(-9),
                ALERT = OBJID_ALERT.0(-10),
            }
            childid {
                CHILDID_SELF = CHILDID_SELF(0),
            }
            key {
                VK_PACKET = VK_PACKET.0(0xE7),
            }
        }
    };
}

/// Declares `core_windows_numbers!`'s numbers, each group a module of its name.
macro_rules! declare {
    (objid { $($objects:tt)+ } childid { $($children:tt)+ } key { $($keys:tt)+ }) => {
        /// MSAA's object ids, which an [`MsaaIds`](crate::objects::MsaaIds)'s `object`
        /// holds.
        pub mod objid {
            windows_numbers!(i32: $($objects)+);
        }

        /// MSAA's child ids, which an [`MsaaIds`](crate::objects::MsaaIds)'s `child`
        /// holds: this one is the object itself, and the rest are places from 1.
        pub mod childid {
            windows_numbers!(i32: $($children)+);
        }

        /// The virtual keys that Core tells from the rest.
        pub mod key {
            windows_numbers!(u16: $($keys)+);
        }
    };
}

core_windows_numbers!(declare);
