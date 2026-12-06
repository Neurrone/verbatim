//! Scenarios as files (`docs/design/rewrite/scenarios.md`): the scenario
//! file parsed into types that hold only a valid scenario ([`scenario`]),
//! the speech files written beside it ([`speech`]), the snapshot written
//! from what Verbatim said ([`accept`]), the walk that finds every
//! scenario with the checks on its files ([`files`]), and mockapp's
//! fixtures as a scenario opens them ([`mockapp`]). It builds on every
//! host and runs nothing; `verbatim-e2e` runs scenarios.

#![forbid(unsafe_code)]

pub mod accept;
pub mod files;
pub mod mockapp;
pub mod scenario;
pub mod speech;
pub mod text;
