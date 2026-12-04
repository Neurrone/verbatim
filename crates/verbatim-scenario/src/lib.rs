//! Scenarios as files (`docs/design/rewrite/scenarios.md`): the scenario
//! file parsed into types that hold only a valid scenario ([`scenario`]),
//! the speech files written beside it ([`speech`]), what a live run may say
//! against its snapshot ([`live`]), the snapshot written from what Verbatim
//! said ([`accept`]), and the walk that finds every scenario with the checks
//! on its files ([`files`]). It builds on every host and
//! runs nothing; `verbatim-e2e` runs scenarios.

#![forbid(unsafe_code)]

pub mod accept;
pub mod files;
pub mod live;
pub mod scenario;
pub mod speech;
pub mod text;
