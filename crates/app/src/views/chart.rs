//! Area charts and sparklines drawn with a canvas. Newest sample is on the right.
//! `NaN` samples are gaps.

use gpui::{
    Bounds, Hsla, IntoElement, ParentElement, PathBuilder, Pixels, Point, Styled, canvas, div,
    point, px, size,
};

use crate::state::HISTORY_LEN;
use crate::theme;

/// One line (and optional fill) in a chart.
pub struct Series {
    pub values: Vec<f32>,
    pub color: Hsla,
}

/// Rounds `max` up to a 1, 2, 2.5 or 5 times power of ten so axis labels are readable.
/// Returns 1.0 for non-positive or non-finite input.
pub fn nice_ceiling(max: f32) -> f32 {
    if !max.is_finite() || max <= 0.0 {
        return 1.0;
    }
    let exponent = max.log10().floor();
    let base = 10f32.powf(exponent);
    let scaled = max / base;
    let step = [1.0, 2.0, 2.5, 5.0, 10.0]
        .into_iter()
        .find(|&s| scaled <= s)
        .unwrap_or(10.0);
    step * base
}

/// A chart with `grid_lines` horizontal rules and series scaled to `y_max`.
pub fn area_chart(
    series: Vec<Series>,
    y_max: f32,
    grid_lines: usize,
    height: f32,
) -> impl IntoElement {
    div().w_full().h(px(height)).child(
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                window.paint_quad(gpui::fill(bounds, theme::color(theme::CHART_BG)));
                for i in 1..=grid_lines {
                    let y =
                        bounds.origin.y + bounds.size.height * (i as f32 / (grid_lines + 1) as f32);
                    let rule =
                        Bounds::new(point(bounds.origin.x, y), size(bounds.size.width, px(1.)));
                    window.paint_quad(gpui::fill(rule, theme::color(theme::GRID)));
                }
                for s in &series {
                    paint_series(s, y_max, bounds, window);
                }
            },
        )
        .size_full(),
    )
}

/// Tiny chart without grid, for cards and per-core tiles.
pub fn sparkline(values: Vec<f32>, color: Hsla, y_max: f32, height: f32) -> impl IntoElement {
    div().w_full().h(px(height)).child(
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                paint_series(&Series { values, color }, y_max, bounds, window);
            },
        )
        .size_full(),
    )
}

fn paint_series(series: &Series, y_max: f32, bounds: Bounds<Pixels>, window: &mut gpui::Window) {
    let len = series.values.len();
    if len < 2 {
        return;
    }
    let left = bounds.origin.x;
    let bottom = bounds.origin.y + bounds.size.height;
    let width = bounds.size.width;
    let height = bounds.size.height;
    let step = width / (HISTORY_LEN - 1) as f32;
    // Right-align: the newest sample sits at the right edge.
    let x_of = |i: usize| left + width - step * (len - 1 - i) as f32;
    let y_of = |v: f32| bottom - height * (v / y_max).clamp(0.0, 1.0);

    for run in runs(&series.values) {
        let points: Vec<Point<Pixels>> =
            run.iter().map(|&(i, v)| point(x_of(i), y_of(v))).collect();
        if points.len() < 2 {
            continue;
        }
        let first = points[0];
        let last = points[points.len() - 1];

        let mut fill = PathBuilder::fill();
        fill.move_to(point(first.x, bottom));
        for p in &points {
            fill.line_to(*p);
        }
        fill.line_to(point(last.x, bottom));
        fill.close();
        if let Ok(path) = fill.build() {
            window.paint_path(
                path,
                Hsla {
                    a: 0.22,
                    ..series.color
                },
            );
        }

        let mut line = PathBuilder::stroke(px(1.5));
        line.move_to(points[0]);
        for p in &points[1..] {
            line.line_to(*p);
        }
        if let Ok(path) = line.build() {
            window.paint_path(path, series.color);
        }
    }
}

/// Contiguous runs of finite samples, as `(index, value)` pairs.
fn runs(values: &[f32]) -> Vec<Vec<(usize, f32)>> {
    let mut out: Vec<Vec<(usize, f32)>> = Vec::new();
    let mut current: Vec<(usize, f32)> = Vec::new();
    for (i, &v) in values.iter().enumerate() {
        if v.is_finite() {
            current.push((i, v));
        } else if !current.is_empty() {
            out.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nice_ceiling_rounds_up_to_readable_steps() {
        assert_eq!(nice_ceiling(0.0), 1.0);
        assert_eq!(nice_ceiling(f32::NAN), 1.0);
        assert_eq!(nice_ceiling(0.7), 1.0);
        assert_eq!(nice_ceiling(1.2), 2.0);
        assert_eq!(nice_ceiling(2.2), 2.5);
        assert_eq!(nice_ceiling(3.0), 5.0);
        assert_eq!(nice_ceiling(87.0), 100.0);
        assert_eq!(nice_ceiling(1_200_000.0), 2_000_000.0);
    }

    #[test]
    fn runs_split_on_gaps_and_skip_nan() {
        let split = runs(&[1.0, f32::NAN, 2.0, 3.0, f32::NAN]);
        assert_eq!(split.len(), 2);
        assert_eq!(split[0], vec![(0, 1.0)]);
        assert_eq!(split[1], vec![(2, 2.0), (3, 3.0)]);
    }
}
