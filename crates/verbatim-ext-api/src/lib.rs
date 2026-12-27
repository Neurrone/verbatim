//! Extension API.
//!
//! The WIT-defined `verbatim:ext` worlds are the durable contract between
//! Verbatim and extensions, plus the guest SDK that app modules and global
//! extensions build against. The API grows only by porting real app modules
//! and add-ons: no host-API additions without a consumer.
//!
//! Skeleton only: the API comes with the extension host phase
//! (`docs/roadmap/extension-host.md`).

#![forbid(unsafe_code)]
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::exit,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::string_slice,
        clippy::todo,
        clippy::unimplemented,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]
