//! Performance spans for the SPEC "Performance budgets" table.
//!
//! Each metric is logged on the `perf` target as `metric` and `ms`, and as a
//! warning when it is over budget, so `RUST_LOG=perf=info` is enough to read
//! the numbers. Nothing here records content, only names and durations.

use std::sync::OnceLock;
use std::time::{Duration, Instant};

use tracing::{info, warn};

/// Cold start to sidebar visible.
pub const COLD_START_BUDGET: Duration = Duration::from_millis(800);
/// Switch to a service that was in Background.
pub const BACKGROUND_SWITCH_BUDGET: Duration = Duration::from_millis(100);
/// Switch to a service that was Suspended.
pub const SUSPENDED_SWITCH_BUDGET: Duration = Duration::from_millis(500);
/// No single UI-thread task may take longer than this.
pub const UI_TASK_BUDGET: Duration = Duration::from_millis(50);

static PROCESS_START: OnceLock<Instant> = OnceLock::new();
static COLD_START_DONE: OnceLock<()> = OnceLock::new();

/// Call first thing in `run()`.
pub fn mark_process_start() {
    let _ = PROCESS_START.set(Instant::now());
}

/// The sidebar UI has rendered. Only the first call counts.
pub fn ui_ready() {
    if COLD_START_DONE.set(()).is_err() {
        return;
    }
    if let Some(start) = PROCESS_START.get() {
        report("cold_start", start.elapsed(), COLD_START_BUDGET);
    }
}

/// True when `elapsed` is strictly over `budget`.
pub fn over_budget(elapsed: Duration, budget: Duration) -> bool {
    elapsed > budget
}

/// Logs `metric`, as a warning when it missed its budget.
pub fn report(metric: &'static str, elapsed: Duration, budget: Duration) {
    let ms = elapsed.as_secs_f64() * 1000.0;
    let budget_ms = budget.as_millis();
    if over_budget(elapsed, budget) {
        warn!(target: "perf", metric, ms, budget_ms, "over budget");
    } else {
        info!(target: "perf", metric, ms, budget_ms, "within budget");
    }
}

/// Runs a UI-thread task and warns when it takes longer than [`UI_TASK_BUDGET`].
pub fn ui_task<R>(f: impl FnOnce() -> R) -> R {
    let start = Instant::now();
    let result = f();
    let elapsed = start.elapsed();
    if over_budget(elapsed, UI_TASK_BUDGET) {
        warn!(
            target: "perf",
            metric = "ui_task",
            ms = elapsed.as_secs_f64() * 1000.0,
            budget_ms = UI_TASK_BUDGET.as_millis(),
            "UI-thread task over budget"
        );
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budget_is_inclusive() {
        let budget = Duration::from_millis(100);
        assert!(!over_budget(Duration::from_millis(100), budget));
        assert!(over_budget(Duration::from_millis(101), budget));
    }

    #[test]
    fn ui_task_returns_the_closure_result() {
        assert_eq!(ui_task(|| 7), 7);
    }
}
