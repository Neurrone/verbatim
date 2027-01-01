//! Each process's part of a run recording:
//! how it learns whether it records ([`args`]), the thread that copies its
//! ring to a file ([`copier`]), the sections that hold the rings and the
//! dumps folder ([`trace`]), the
//! one dump function ([`dump`]), and
//! its recorder's start ([`start`]).

pub mod args;
pub mod copier;
pub mod dump;
pub mod start;
pub mod trace;
#[cfg(test)]
mod trace_measure;
