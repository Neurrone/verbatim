//! The log lines a test's code writes.

use verbatim_log::LineKind;

/// The kind of each line a test's code logs.
#[derive(Default)]
pub(crate) struct Lines(std::sync::Mutex<Vec<LineKind>>);

impl Lines {
    pub(crate) fn taken(&self) -> Vec<LineKind> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

impl tracing::Subscriber for Lines {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        let (kind, _) = LineKind::of(event.metadata());
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(kind);
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

/// Runs `work` with every line it logs taken by the returned [`Lines`].
pub(crate) fn logged<T>(work: impl FnOnce() -> T) -> (T, Vec<LineKind>) {
    std::sync::LazyLock::force(&ANOTHER);
    let lines = std::sync::Arc::new(Lines::default());
    let got = tracing::subscriber::with_default(std::sync::Arc::clone(&lines), work);
    (got, lines.taken())
}

/// While one subscriber alone lives, `tracing` asks a call's first caller's
/// own subscriber whether the call is wanted, and keeps the answer for every
/// thread: none, when that caller is another test's thread, which silences
/// the call here. A second subscriber that always lives has it ask them all.
static ANOTHER: std::sync::LazyLock<tracing::Dispatch> =
    std::sync::LazyLock::new(|| tracing::Dispatch::new(Lines::default()));
