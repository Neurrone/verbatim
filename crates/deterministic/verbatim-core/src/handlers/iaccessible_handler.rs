//! NVDA's `IAccessibleHandler/`, a module for each of its files: its limiter
//! of win events, and the deferral its win event callback sets.

pub(crate) mod internal_win_event_handler;
pub(crate) mod ordered_win_event_limiter;
