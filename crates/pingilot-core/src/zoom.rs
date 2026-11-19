//! Per-service zoom steps (`Ctrl+=`, `Ctrl+-`, `Ctrl+0`).

pub const MIN_ZOOM: f64 = 0.25;
pub const MAX_ZOOM: f64 = 5.0;
pub const DEFAULT_ZOOM: f64 = 1.0;

/// The same steps Chromium uses, from 25% to 500%.
pub const STEPS: [f64; 17] = [
    0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0,
];

const EPS: f64 = 1e-6;

/// Force a stored value into the valid range. NaN and infinities become 100%.
pub fn clamp(zoom: f64) -> f64 {
    if zoom.is_finite() {
        zoom.clamp(MIN_ZOOM, MAX_ZOOM)
    } else {
        DEFAULT_ZOOM
    }
}

/// The next step above `current` (the maximum stays the maximum).
pub fn zoom_in(current: f64) -> f64 {
    let current = clamp(current);
    STEPS
        .iter()
        .copied()
        .find(|s| *s > current + EPS)
        .unwrap_or(MAX_ZOOM)
}

/// The next step below `current` (the minimum stays the minimum).
pub fn zoom_out(current: f64) -> f64 {
    let current = clamp(current);
    STEPS
        .iter()
        .rev()
        .copied()
        .find(|s| *s < current - EPS)
        .unwrap_or(MIN_ZOOM)
}

pub fn reset() -> f64 {
    DEFAULT_ZOOM
}

/// Shown next to the zoom shortcut, e.g. "125%".
pub fn percent_label(zoom: f64) -> String {
    format!("{}%", (clamp(zoom) * 100.0).round())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_are_sorted_and_span_the_range() {
        assert!(STEPS.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(STEPS[0], MIN_ZOOM);
        assert_eq!(STEPS[STEPS.len() - 1], MAX_ZOOM);
        assert!(STEPS.contains(&DEFAULT_ZOOM));
    }

    #[test]
    fn in_and_out_walk_the_table() {
        assert_eq!(zoom_in(1.0), 1.1);
        assert_eq!(zoom_in(1.1), 1.25);
        assert_eq!(zoom_out(1.0), 0.9);
        assert_eq!(zoom_out(0.9), 0.8);
        // A full walk up and back down visits every step.
        let mut z = MIN_ZOOM;
        let mut seen = vec![z];
        while zoom_in(z) > z {
            z = zoom_in(z);
            seen.push(z);
        }
        assert_eq!(seen, STEPS);
        while zoom_out(z) < z {
            z = zoom_out(z);
        }
        assert_eq!(z, MIN_ZOOM);
    }

    #[test]
    fn the_ends_do_not_move() {
        assert_eq!(zoom_in(MAX_ZOOM), MAX_ZOOM);
        assert_eq!(zoom_out(MIN_ZOOM), MIN_ZOOM);
    }

    #[test]
    fn off_table_values_snap_to_the_next_step_in_that_direction() {
        // A hand-edited 1.05 goes up to 1.1 or down to 1.0.
        assert_eq!(zoom_in(1.05), 1.1);
        assert_eq!(zoom_out(1.05), 1.0);
        // Float noise on a table value does not skip a step.
        assert_eq!(zoom_in(1.0 + 1e-9), 1.1);
        assert_eq!(zoom_out(1.0 - 1e-9), 0.9);
    }

    #[test]
    fn clamps_bad_stored_values() {
        assert_eq!(clamp(0.0), MIN_ZOOM);
        assert_eq!(clamp(-3.0), MIN_ZOOM);
        assert_eq!(clamp(99.0), MAX_ZOOM);
        assert_eq!(clamp(f64::NAN), DEFAULT_ZOOM);
        assert_eq!(clamp(f64::INFINITY), DEFAULT_ZOOM);
        assert_eq!(zoom_in(f64::NAN), 1.1);
        assert_eq!(zoom_out(100.0), 4.0);
        assert_eq!(zoom_in(-1.0), 0.33);
    }

    #[test]
    fn reset_and_label() {
        assert_eq!(reset(), 1.0);
        assert_eq!(percent_label(1.0), "100%");
        assert_eq!(percent_label(1.25), "125%");
        assert_eq!(percent_label(0.33), "33%");
        assert_eq!(percent_label(9.0), "500%");
    }
}
