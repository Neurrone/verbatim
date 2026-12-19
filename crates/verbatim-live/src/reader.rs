//! The readers' Windows half: the platform over `Recorded<Live>`, the
//! workers, the registrations on verbatim-uia's registering thread, the
//! hook thread and the reader shell's link over Windows, which the readers'
//! two binaries run (`books/dev/src/explanation/design/recording.md`, "What is recorded, and where"). The neutral halves are the reader rules'.

mod begin;
pub mod events;
pub mod platform;
pub mod shell;
pub mod worker;

pub use begin::{Started, listener, outpost};
