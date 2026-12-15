//! What a control is, as NVDA's `NVDAObjects/` holds it: the general
//! behaviours and the overlay choice's frame in [`behaviours`], and a module
//! for each API with that API's overlays, its part of the choice and its
//! overrides. A class of its own NVDA file is a file of the same name beneath
//! its API's module. Feature code judges the model's facts, not the API.

pub mod behaviours;
pub mod iaccessible;
pub mod uia;
pub mod window;
