//! Chart geometry: a series becomes the path text of a Slint `Path`.
//!
//! The path is in a [`VIEW_W`] x [`VIEW_H`] box with the origin at the top
//! left, which the Slint `Path` scales to its size (`viewbox-width` and
//! `viewbox-height`). The newest value is at the right edge; a series shorter
//! than the chart's capacity starts part-way across, so a new chart fills in
//! from the right.

/// Width of the path's coordinate box.
pub const VIEW_W: f32 = 1000.0;
/// Height of the path's coordinate box.
pub const VIEW_H: f32 = 100.0;

fn x_of(index: usize, len: usize, capacity: usize) -> f32 {
    let capacity = capacity.max(2);
    let slot = capacity - len.min(capacity) + index;
    slot as f32 / (capacity - 1) as f32 * VIEW_W
}

fn y_of(value: f32, max: f32) -> f32 {
    let max = if max.is_finite() && max > 0.0 {
        max
    } else {
        1.0
    };
    let v = if value.is_finite() { value } else { 0.0 };
    VIEW_H - (v / max).clamp(0.0, 1.0) * VIEW_H
}

fn points(values: &[f32], capacity: usize, max: f32) -> Vec<(f32, f32)> {
    let skip = values.len().saturating_sub(capacity.max(2));
    let values = &values[skip..];
    values
        .iter()
        .enumerate()
        .map(|(i, &v)| (x_of(i, values.len(), capacity), y_of(v, max)))
        .collect()
}

/// The line through the values: `M x y L x y …`. Values are scaled so `max`
/// is the top of the chart; anything above it is clipped to the top.
pub fn line_path(values: &[f32], capacity: usize, max: f32) -> String {
    let pts = points(values, capacity, max);
    let mut out = String::new();
    for (i, (x, y)) in pts.iter().enumerate() {
        out.push_str(if i == 0 { "M " } else { " L " });
        out.push_str(&format!("{x:.1} {y:.1}"));
    }
    if out.is_empty() {
        // Slint wants some path; this one draws nothing visible.
        out.push_str(&format!("M 0 {VIEW_H:.0}"));
    }
    out
}

/// The same line closed down to the bottom edge, to fill under it.
pub fn area_path(values: &[f32], capacity: usize, max: f32) -> String {
    let pts = points(values, capacity, max);
    let (Some(first), Some(last)) = (pts.first(), pts.last()) else {
        return format!("M 0 {VIEW_H:.0}");
    };
    format!(
        "{} L {:.1} {VIEW_H:.0} L {:.1} {VIEW_H:.0} Z",
        line_path(values, capacity, max),
        last.0,
        first.0
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_series_spans_the_whole_width_with_the_newest_at_the_right() {
        let p = line_path(&[0.0, 50.0, 100.0], 3, 100.0);
        assert_eq!(p, "M 0.0 100.0 L 500.0 50.0 L 1000.0 0.0");
    }

    #[test]
    fn a_short_series_starts_part_way_across() {
        let p = line_path(&[100.0, 100.0], 5, 100.0);
        assert_eq!(p, "M 750.0 0.0 L 1000.0 0.0");
    }

    #[test]
    fn values_outside_the_range_are_clipped_and_bad_ones_are_zero() {
        let p = line_path(&[-5.0, 250.0, f32::NAN], 3, 100.0);
        assert_eq!(p, "M 0.0 100.0 L 500.0 0.0 L 1000.0 100.0");
    }

    #[test]
    fn a_zero_or_bad_maximum_does_not_divide_by_zero() {
        assert_eq!(line_path(&[1.0, 1.0], 2, 0.0), "M 0.0 0.0 L 1000.0 0.0");
        assert_eq!(
            line_path(&[1.0, 1.0], 2, f32::NAN),
            "M 0.0 0.0 L 1000.0 0.0"
        );
    }

    #[test]
    fn only_the_newest_values_that_fit_are_drawn() {
        let p = line_path(&[100.0, 0.0, 100.0], 2, 100.0);
        assert_eq!(p, "M 0.0 100.0 L 1000.0 0.0");
    }

    #[test]
    fn an_empty_series_is_still_a_valid_path() {
        assert_eq!(line_path(&[], 10, 100.0), "M 0 100");
        assert_eq!(area_path(&[], 10, 100.0), "M 0 100");
    }

    #[test]
    fn the_area_is_closed_along_the_bottom() {
        let p = area_path(&[50.0, 50.0], 2, 100.0);
        assert_eq!(p, "M 0.0 50.0 L 1000.0 50.0 L 1000.0 100 L 0.0 100 Z");
    }
}
