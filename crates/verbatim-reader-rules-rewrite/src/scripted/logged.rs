//! The log lines a test's code writes.

/// Each line a test's code logs: on the defect target or not, and its
/// level.
#[derive(Default)]
pub(crate) struct Lines(std::sync::Mutex<Vec<(bool, tracing::Level)>>);

impl Lines {
    pub(crate) fn taken(&self) -> Vec<(bool, tracing::Level)> {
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
        let metadata = event.metadata();
        let line = (
            metadata.target() == verbatim_model::DEFECT_TARGET,
            *metadata.level(),
        );
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(line);
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

/// Runs `work` with every line it logs taken by the returned [`Lines`].
pub(crate) fn logged<T>(work: impl FnOnce() -> T) -> (T, Vec<(bool, tracing::Level)>) {
    let lines = std::sync::Arc::new(Lines::default());
    let got = tracing::subscriber::with_default(std::sync::Arc::clone(&lines), work);
    (got, lines.taken())
}
