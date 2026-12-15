//! Core's part of NVDA's API handlers, `IAccessibleHandler/` and
//! `UIAHandler/`: what they keep and decide of the events they hear, as
//! values the queue holds. The readers hold the rest of those packages.
//!
//! A handler's part that acts on the reducer's records stays in the
//! machinery, whose private calls no module outside it can make: NVDA's
//! `pumpAll` is the machinery's `drain`, its desktop switch the machinery's
//! `desktop`, and `UIAHandler`'s window cache the reducer's `verdicts`.

pub(crate) mod iaccessible_handler;
