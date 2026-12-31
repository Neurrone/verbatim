//! Each process's part of a run recording:
//! how it learns whether it records ([`args`]), the guardian's link to
//! the recording process ([`link`]), the thread that copies its
//! ring to a file ([`copier`]), the sections that hold the rings and the
//! dumps folder ([`trace`]), the
//! one dump function ([`dump`]), and
//! its recorder's start ([`start`]).

pub mod args;
pub mod copier;
pub mod dump;
pub mod folder;
pub mod link;
pub mod start;
pub mod trace;
#[cfg(test)]
mod trace_measure;
