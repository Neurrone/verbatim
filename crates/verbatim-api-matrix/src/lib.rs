//! The real-API matrix's tests (`books/dev/src/reference/crates/verbatim-api-matrix.md`).
//!
//! One module per `supported <module>` cell of
//! `crates/verbatim-protocol/matrix.txt`, holding one test per outcome its
//! row's kind requires (`docs/design/rewrite/scenarios.md`, "How each
//! supported cell is tested"). Each test makes one targeted call through
//! Verbatim's Windows `Platform` on a desktop, with no Verbatim running.
//! `cargo xtask ci` holds the modules and the cells to each other.
//!
//! Every cell is planned: the tests return with the stand-in applications
//! they call into.
