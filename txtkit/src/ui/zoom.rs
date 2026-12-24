//! Text zoom steps (percent). Same range as Word: 10 % to 500 %.

pub const MIN: u32 = 10;
pub const MAX: u32 = 500;
pub const DEFAULT: u32 = 100;

const STEPS: &[u32] = &[10, 25, 50, 75, 90, 100, 110, 125, 150, 175, 200, 250, 300, 400, 500];

pub fn clamp(pct: u32) -> u32 {
    pct.clamp(MIN, MAX)
}

/// Next preset above `pct`.
pub fn zoom_in(pct: u32) -> u32 {
    STEPS.iter().copied().find(|&s| s > pct).unwrap_or(MAX)
}

/// Next preset below `pct`.
pub fn zoom_out(pct: u32) -> u32 {
    STEPS.iter().rev().copied().find(|&s| s < pct).unwrap_or(MIN)
}

/// Slider position 0.0..=1.0 for a zoom value: 100 % sits in the middle (as in Word),
/// 10..100 on the left half and 100..500 on the right half.
pub fn to_slider(pct: u32) -> f32 {
    let pct = clamp(pct) as f32;
    let d = DEFAULT as f32;
    if pct <= d {
        0.5 * (pct - MIN as f32) / (d - MIN as f32)
    } else {
        0.5 + 0.5 * (pct - d) / (MAX as f32 - d)
    }
}

pub fn from_slider(t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let d = DEFAULT as f32;
    let pct = if t <= 0.5 { MIN as f32 + (t / 0.5) * (d - MIN as f32) } else { d + ((t - 0.5) / 0.5) * (MAX as f32 - d) };
    // Snap to 5 % so dragging does not produce odd values like 103 %.
    clamp(((pct / 5.0).round() * 5.0) as u32)
}

/// Apply a multiplicative factor (Ctrl+mouse wheel, pinch), keeping at least one percent of change.
pub fn scaled(pct: u32, factor: f32) -> u32 {
    let next = (pct as f32 * factor).round() as i64;
    let next = if next == pct as i64 && factor != 1.0 { pct as i64 + if factor > 1.0 { 1 } else { -1 } } else { next };
    clamp(next.max(0) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_walk_through_presets_and_stop_at_the_ends() {
        assert_eq!(zoom_in(100), 110);
        assert_eq!(zoom_out(100), 90);
        assert_eq!(zoom_in(105), 110);
        assert_eq!(zoom_out(105), 100);
        assert_eq!(zoom_in(MAX), MAX);
        assert_eq!(zoom_out(MIN), MIN);
        assert_eq!(zoom_in(450), 500);
    }

    #[test]
    fn slider_has_100_percent_in_the_middle_and_round_trips() {
        assert_eq!(to_slider(100), 0.5);
        assert_eq!(to_slider(MIN), 0.0);
        assert_eq!(to_slider(MAX), 1.0);
        assert_eq!(from_slider(0.5), 100);
        assert_eq!(from_slider(0.0), MIN);
        assert_eq!(from_slider(1.0), MAX);
        for p in [25, 50, 75, 100, 150, 200, 300, 400, 500] {
            assert_eq!(from_slider(to_slider(p)), p);
        }
    }

    #[test]
    fn scaled_always_moves_and_is_clamped() {
        assert_eq!(scaled(100, 1.0), 100);
        assert_eq!(scaled(100, 1.001), 101);
        assert_eq!(scaled(100, 0.999), 99);
        assert_eq!(scaled(400, 2.0), MAX);
        assert_eq!(scaled(20, 0.1), MIN);
    }
}
