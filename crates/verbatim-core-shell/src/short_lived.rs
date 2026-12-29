//! A thread for one piece of work that may last for ever: started for it, and never
//! waited for, so that the work holds nothing else; the process's end ends it. What it
//! hands back is its reply token, whose drop answers where the work gave nothing.

use std::thread::Builder;

use verbatim_log::{self as log, Category};

/// Does `work` on a thread of its own, named `name`. Where none can start, `work` is
/// dropped here, with the reply it holds, and a warning is logged.
pub(crate) fn start(name: &str, work: impl FnOnce() + Send + 'static) {
    start_by(Builder::new(), name, work);
}

/// [`start`], by `threads`.
pub(crate) fn start_by(threads: Builder, name: &str, work: impl FnOnce() + Send + 'static) {
    if let Err(error) = threads.name(name.to_owned()).spawn(work) {
        log::warning!(
            Category::Processes,
            thread = name, %error, "a short-lived thread could not start"
        );
    }
}
