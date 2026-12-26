//! Test helpers shared by modules. Compiled for tests only.

use std::io::Write;
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Clone, Default)]
struct Buffer(Arc<Mutex<Vec<u8>>>);

impl Write for Buffer {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Run `f` with every `tracing` event, at any level, collected as text. Returns what `f` returned
/// and the log text, so a test can check what the app would have written to its log file.
pub fn capture_logs<R>(f: impl FnOnce() -> R) -> (R, String) {
    // `tracing` caches per event whether anyone wants it. While only one subscriber exists, it asks
    // just the thread that reaches the event first, so a parallel test without a subscriber could
    // switch that event off for this one. A second subscriber that stays alive makes it ask all.
    static KEEP_ALIVE: OnceLock<tracing::Dispatch> = OnceLock::new();
    KEEP_ALIVE.get_or_init(|| {
        tracing::Dispatch::new(
            tracing_subscriber::fmt()
                .with_writer(std::io::sink)
                .with_max_level(tracing::Level::TRACE)
                .finish(),
        )
    });

    let buffer = Buffer::default();
    let writer = buffer.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(move || writer.clone())
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .finish();
    let result = tracing::subscriber::with_default(subscriber, f);
    let bytes = buffer
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    (result, String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captures_events_of_every_level() {
        let (value, logs) = capture_logs(|| {
            tracing::trace!(marker = "t", "a trace event");
            tracing::error!("an error event");
            7
        });
        assert_eq!(value, 7);
        assert!(
            logs.contains("a trace event") && logs.contains("an error event"),
            "{logs}"
        );
    }
}
