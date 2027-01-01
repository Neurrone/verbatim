//! What every feature stands on: the jobs and their queue, the reducer that
//! runs them, the questions out to readers, the processes it asks, the focus, commands and events, and the
//! settings, applications and rules. Beside those folders stand what a job
//! holds (`cx`), the controls and texts it asks about, the table of the controls that
//! Core keeps, the navigator, and Core's saved form.

pub(crate) mod commands_and_events;
pub(crate) mod control;
pub(crate) mod cx;
pub(crate) mod dump;
pub(crate) mod focus;
pub(crate) mod jobs;
pub(crate) mod navigator;
pub(crate) mod object;
pub(crate) mod processes;
#[cfg(feature = "sim")]
mod reads;
pub(crate) mod reducer;
mod requests;
pub(crate) mod saved;
pub(crate) mod settings_apps_and_rules;
pub(crate) mod text;
pub(crate) mod tracked_controls;
