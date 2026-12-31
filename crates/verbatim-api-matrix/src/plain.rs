//! The plain reads of a property, whose tests are all of one shape.

/// A column's plain reads, in its `mod.rs`: for each, the module that its tests are
/// in, `read_` and the property's name; the property; the fixture of mockapp's that
/// is read, one of `MockApp`'s starts; then each outcome's test, with the children
/// read and what each answers.
///
/// The outcomes are those of any read's module (`crates/verbatim-matrix-scan/src/main.rs`): there is no
/// `missing` where a read cannot miss, no `value` where `step_read` reads and
/// asserts the property, and `gone` is `step_read`'s, since every read of an element
/// first fills its cache in one call, and one through MSAA that calls the object fails
/// as any such call does. A read with more to say has a file of its own.
///
/// The scan of the matrix reads the rows by their lines: a row's first ends with
/// `{`, and each outcome starts one.
macro_rules! reads {
    ($api:ident: $(
        $module:ident $id:ident $start:ident {
            $($(#[$about:meta])* $outcome:ident: $($child:ident => $answer:expr),+;)+
        }
    )+) => {
        $(mod $module {
            #[allow(unused_imports, reason = "a row whose answers are all none names nothing")]
            use super::*;

            $(
                $(#[$about])*
                #[test]
                #[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
                fn $outcome() {
                    use crate::common::{Api, Child, MockApp, property};
                    use verbatim_model::property::PropertyId;

                    let app = MockApp::$start(Api::$api);
                    $(
                        assert_eq!(
                            property(&app, Child::$child, PropertyId::$id),
                            $answer,
                            "{}", stringify!($child)
                        );
                    )+
                }
            )+
        })+
    };
}

pub(crate) use reads;
