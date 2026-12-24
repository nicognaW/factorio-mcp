//! GPU vector data visualizations built on Rune's `Shape` + `canvas` renderer:
//! - Radial arc gauges (Power / Research)
//! - Multi-slice donut pie charts (Power Load / Machine Status Distribution)
//! - Dual-series smooth area & line trend charts (Power MW + Factory Active % / Throughput)
//! - 5-axis tactical Spider / Radar chart (Power / Throughput / Research / Health / Latency)
//! - Real-time MCP latency area waveform.

use std::collections::VecDeque;
use std::f32::consts::{FRAC_PI_2, TAU};

use factorio_mcp_telemetry::SwimlaneSpan;
use rune::color::hex;
use rune::{Color, El, LineCap, Shape, TextStyle, canvas, col, el, row, text};

fn rgb(h: &str) -> Color {
    hex(h).expect("valid hex color")
}

fn with_alpha(c: Color, a: f32) -> Color {
    Color { a, ..c }
}

fn arc_points(cx: f32, cy: f32, r: f32, start: f32, end: f32, steps: usize) -> Vec<[f32; 2]> {
    let n = steps.max(2);
    (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let ang = start + (end - start) * t;
            [cx + r * ang.cos(), cy + r * ang.sin()]
        })
        .collect()
}

/// GPU vector radial arc gauge (270-degree industrial instrument dial).
pub fn radial_gauge(pct: f32, accent: Color, size: f32) -> El {
    let pct = pct.clamp(0.0, 100.0);
    let cx = size * 0.5;
    let cy = size * 0.52;
    let r = size * 0.39;
    let start = 0.75 * std::f32::consts::PI; // 135 deg (bottom-left)
    let span = 1.5 * std::f32::consts::PI; // 270 deg sweep clockwise
    let track = arc_points(cx, cy, r, start, start + span, 28);
    let active_span = span * (pct / 100.0).max(0.02);
    let fill_arc = arc_points(cx, cy, r, start, start + active_span, 24);

    let mut sh = Shape::new()
        .stroke_with(track, false, 4.2, LineCap::Round, rgb("#1a273b"))
        .stroke_with(fill_arc.clone(), false, 7.2, LineCap::Round, with_alpha(accent, 0.22))
        .stroke_with(fill_arc, false, 4.2, LineCap::Round, accent)
        .view_box(size, size);

    // Subtle tick dots at 0%, 50%, 100%
    for frac in [0.0_f32, 0.5, 1.0] {
        let ang = start + span * frac;
        let p0 = [cx + (r - 5.5) * ang.cos(), cy + (r - 5.5) * ang.sin()];
        let p1 = [cx + (r - 3.5) * ang.cos(), cy + (r - 3.5) * ang.sin()];
        sh = sh.line(p0, p1, 1.2, LineCap::Round, rgb("#475569"));
    }

    el()
        .size(size, size)
        .child(canvas(sh).size(size, size))
        .child(
            row()
                .absolute(0.0, 0.0)
                .size(size, size)
                .center()
                .child(
                    text(format!("{pct:.0}%"))
                        .font(TextStyle::new((size * 0.23).clamp(9.5, 13.0), 800.0).lh(14.0).mono())
                        .color(accent),
                ),
        )
}

/// GPU vector multi-slice Donut Pie Chart with center readout.
pub fn donut_chart(
    slices: &[(String, f64, Color)],
    center_top: &str,
    center_sub: &str,
    size: f32,
) -> El {
    let total: f64 = slices.iter().map(|(_, v, _)| (*v).max(0.0)).sum();
    let cx = size * 0.5;
    let cy = size * 0.5;
    let r = size * 0.37;
    let stroke_w = (size * 0.14).clamp(6.0, 12.0);

    let mut sh = Shape::new()
        .stroke_with(
            arc_points(cx, cy, r, 0.0, TAU, 48),
            true,
            stroke_w,
            LineCap::Round,
            rgb("#162234"),
        )
        .view_box(size, size);

    if total > 0.0 {
        let mut cursor = -FRAC_PI_2;
        let gap = if slices.len() > 1 { 0.16_f32 } else { 0.0 };
        for (_, val, col) in slices {
            let frac = (*val / total) as f32;
            if frac <= 0.01 {
                continue;
            }
            let sweep = (TAU * frac - gap).max(0.06);
            let pts = arc_points(cx, cy, r, cursor + gap * 0.5, cursor + gap * 0.5 + sweep, 22);
            sh = sh
                .stroke_with(pts.clone(), false, stroke_w + 3.0, LineCap::Round, with_alpha(*col, 0.20))
                .stroke_with(pts, false, stroke_w, LineCap::Round, *col);
            cursor += TAU * frac;
        }
    }

    el()
        .size(size, size)
        .child(canvas(sh).size(size, size))
        .child(
            col()
                .absolute(0.0, 0.0)
                .size(size, size)
                .center()
                .gap(1.0)
                .child(
                    text(center_top)
                        .font(TextStyle::new((size * 0.135).clamp(9.0, 12.0), 800.0).lh(13.0).mono())
                        .color(rgb("#f8fafc")),
                )
                .child(
                    text(center_sub)
                        .font(TextStyle::new((size * 0.10).clamp(8.0, 9.5), 600.0).lh(11.0))
                        .color(rgb("#94a3b8")),
                ),
        )
}

/// GPU vector Dual-Series Area & Line Trend Chart (e.g. Power MW + Machine Active %).
pub fn dual_trend_chart(
    series_a: &VecDeque<f64>,
    color_a: Color,
    series_b: &VecDeque<f64>,
    color_b: Color,
    w: f32,
    h: f32,
) -> El {
    let pad_l = 4.0;
    let pad_r = 6.0;
    let pad_t = 6.0;
    let pad_b = 6.0;
    let iw = (w - pad_l - pad_r).max(20.0);
    let ih = (h - pad_t - pad_b).max(16.0);

    let mut sh = Shape::new().view_box(w, h);

    // Subtle horizontal reference gridlines
    for i in 0..=3 {
        let y = pad_t + ih * (i as f32 / 3.0);
        sh = sh.line([pad_l, y], [w - pad_r, y], 0.75, LineCap::Butt, rgb("#1b2a40"));
    }

    let plot_series = |mut shape: Shape, vals: &VecDeque<f64>, col: Color, fill_a: f32| -> Shape {
        if vals.is_empty() {
            return shape;
        }
        let samples: Vec<f64> = if vals.len() == 1 {
            vec![vals[0], vals[0]]
        } else {
            vals.iter().copied().collect()
        };
        let min_v = samples.iter().copied().fold(f64::INFINITY, f64::min) * 0.82;
        let max_v = samples.iter().copied().fold(0.0_f64, f64::max).max(min_v + 1.0) * 1.08;
        let span = (max_v - min_v).max(1e-3);
        let n = samples.len();

        let pts: Vec<[f32; 2]> = samples
            .iter()
            .enumerate()
            .map(|(i, &v)| {
                let x = pad_l + (i as f32 / (n - 1) as f32) * iw;
                let norm = ((v - min_v) / span).clamp(0.0, 1.0) as f32;
                let y = pad_t + (1.0 - norm) * ih;
                [x, y]
            })
            .collect();

        // Filled translucent area under curve
        let mut poly = Vec::with_capacity(pts.len() + 2);
        poly.push([pts[0][0], pad_t + ih]);
        poly.extend_from_slice(&pts);
        poly.push([pts[pts.len() - 1][0], pad_t + ih]);
        shape = shape
            .fill(poly, with_alpha(col, fill_a))
            .stroke(pts.clone(), 4.2, with_alpha(col, 0.22))
            .stroke(pts.clone(), 1.9, col);

        // Glowing live terminal node
        if let Some(&last) = pts.last() {
            shape = shape
                .line(last, [last[0] + 0.1, last[1]], 7.0, LineCap::Round, with_alpha(col, 0.35))
                .line(last, [last[0] + 0.1, last[1]], 3.6, LineCap::Round, rgb("#ffffff"));
        }
        shape
    };

    sh = plot_series(sh, series_b, color_b, 0.14);
    sh = plot_series(sh, series_a, color_a, 0.22);

    canvas(sh).w_full().h(h)
}

/// GPU vector 5-Axis Factory Tactical Spider / Radar Chart.
/// `axes` contains `(label, score_0_to_1)`.
pub fn tactical_radar_chart(axes: &[(&str, f32); 5], size: f32) -> El {
    let cx = size * 0.5;
    let cy = size * 0.52;
    let r = size * 0.33;

    let mut sh = Shape::new().view_box(size, size);

    // 3 concentric pentagon grid rings
    for ring in [0.35_f32, 0.68, 1.0] {
        let pts: Vec<[f32; 2]> = (0..5)
            .map(|i| {
                let ang = -FRAC_PI_2 + TAU * (i as f32 / 5.0);
                [cx + r * ring * ang.cos(), cy + r * ring * ang.sin()]
            })
            .collect();
        sh = sh.stroke_with(
            pts,
            true,
            if ring > 0.9 { 1.0 } else { 0.75 },
            LineCap::Round,
            if ring > 0.9 { rgb("#2a405e") } else { rgb("#18273c") },
        );
    }

    // 5 axis spokes
    for i in 0..5 {
        let ang = -FRAC_PI_2 + TAU * (i as f32 / 5.0);
        sh = sh.line(
            [cx, cy],
            [cx + r * ang.cos(), cy + r * ang.sin()],
            0.75,
            LineCap::Butt,
            rgb("#1e314a"),
        );
    }

    // Data polygon
    let data_pts: Vec<[f32; 2]> = axes
        .iter()
        .enumerate()
        .map(|(i, (_, score))| {
            let s = score.clamp(0.12, 1.0);
            let ang = -FRAC_PI_2 + TAU * (i as f32 / 5.0);
            [cx + r * s * ang.cos(), cy + r * s * ang.sin()]
        })
        .collect();

    sh = sh
        .fill(data_pts.clone(), with_alpha(rgb("#22d3ee"), 0.24))
        .stroke_with(data_pts.clone(), true, 4.5, LineCap::Round, with_alpha(rgb("#38bdf8"), 0.25))
        .stroke_with(data_pts.clone(), true, 1.8, LineCap::Round, rgb("#38bdf8"));

    for pt in &data_pts {
        sh = sh.line(*pt, [pt[0] + 0.1, pt[1]], 4.0, LineCap::Round, rgb("#fef3c7"));
    }

    // Axis labels positioned cleanly around the pentagon
    let mut wrap = el().size(size, size).child(canvas(sh).size(size, size));
    let label_r = r + 15.0;
    for (i, (lbl, score)) in axes.iter().enumerate() {
        let ang = -FRAC_PI_2 + TAU * (i as f32 / 5.0);
        let lx = (cx + label_r * ang.cos() - 18.0).clamp(0.0, size - 36.0);
        let ly = (cy + label_r * ang.sin() - 7.0).clamp(0.0, size - 14.0);
        let col = if *score < 0.45 {
            rgb("#fca5a5")
        } else if *score >= 0.80 {
            rgb("#6ee7b7")
        } else {
            rgb("#bae6fd")
        };
        wrap = wrap.child(
            row()
                .key(format!("rad-l-{i}"))
                .absolute(lx, ly)
                .w(36.0)
                .center()
                .child(
                    text(*lbl)
                        .font(TextStyle::new(9.5, 700.0).lh(12.0))
                        .color(col),
                ),
        );
    }
    wrap
}

/// GPU vector filled area waveform for real-time MCP latency.
pub fn latency_waveform(latencies: &VecDeque<u64>, w: f32, h: f32) -> El {
    let mut sh = Shape::new().view_box(w, h);
    let mid = h * 0.5;
    sh = sh.line([0.0, h - 1.0], [w, h - 1.0], 0.75, LineCap::Butt, rgb("#1c2b40"));

    if latencies.is_empty() {
        sh = sh.line([0.0, mid], [w, mid], 1.2, LineCap::Round, rgb("#253650"));
        return canvas(sh).w_full().h(h);
    }

    let vals: Vec<f32> = if latencies.len() == 1 {
        vec![latencies[0] as f32, latencies[0] as f32]
    } else {
        latencies.iter().map(|&m| m as f32).collect()
    };
    let max_ms = vals.iter().copied().fold(120.0_f32, f32::max);
    let n = vals.len();
    let pts: Vec<[f32; 2]> = vals
        .iter()
        .enumerate()
        .map(|(i, &v)| {
            let x = (i as f32 / (n - 1) as f32) * w;
            let y = (h - 2.5) - ((v / max_ms).clamp(0.0, 1.0) * (h - 5.0));
            [x, y]
        })
        .collect();

    let last_ms = *vals.last().unwrap_or(&0.0);
    let line_col = if last_ms >= 350.0 {
        rgb("#ef4444")
    } else if last_ms >= 180.0 {
        rgb("#fbbf24")
    } else {
        rgb("#22d3ee")
    };

    let mut area = Vec::with_capacity(pts.len() + 2);
    area.push([0.0, h - 1.0]);
    area.extend_from_slice(&pts);
    area.push([w, h - 1.0]);

    sh = sh
        .fill(area, with_alpha(line_col, 0.24))
        .stroke(pts.clone(), 3.6, with_alpha(line_col, 0.25))
        .stroke(pts.clone(), 1.6, line_col);

    if let Some(&last) = pts.last() {
        sh = sh.line(last, [last[0] - 0.1, last[1]], 3.6, LineCap::Round, rgb("#ffffff"));
    }

    canvas(sh).w_full().h(h)
}

/// GPU vector 5-Lane Multi-Subsystem Execution Swimlane Timeline (`AI 协同执行泳道图`).
/// Displays time-ordered execution spans across 5 semantic Factorio lanes:
/// 0=主控规划, 1=建造产线, 2=科研蓝图, 3=物流电网, 4=防御清障.
pub fn swimlane_chart(spans: &VecDeque<SwimlaneSpan>, w: f32, h: f32) -> El {
    const LANES: [(&str, &str); 5] = [
        ("主控规划", "#a78bfa"),
        ("建造产线", "#38bdf8"),
        ("科研蓝图", "#22d3ee"),
        ("物流电网", "#fbbf24"),
        ("防御清障", "#10b981"),
    ];

    let label_w = 58.0_f32;
    let count_w = 28.0_f32;
    let track_w = (w - label_w - count_w).max(120.0);
    let lane_h = (h / 5.0).max(14.0);
    let mut sh = Shape::new().view_box(track_w, h);

    // Subtle alternating lane stripes & lane separator hairlines
    for i in 0..5 {
        let y0 = i as f32 * lane_h;
        if i % 2 == 1 {
            sh = sh.fill(
                vec![
                    [0.0, y0],
                    [track_w, y0],
                    [track_w, y0 + lane_h],
                    [0.0, y0 + lane_h],
                ],
                with_alpha(rgb("#38bdf8"), 0.045),
            );
        }
        if i > 0 {
            sh = sh.line(
                [0.0, y0],
                [track_w, y0],
                0.6,
                LineCap::Butt,
                with_alpha(rgb("#334155"), 0.45),
            );
        }
    }

    // Vertical time ticks (6 segments across the sliding window)
    for g in 1..6 {
        let gx = track_w * (g as f32 / 6.0);
        sh = sh.line(
            [gx, 1.0],
            [gx, h - 1.0],
            0.65,
            LineCap::Butt,
            with_alpha(rgb("#475569"), 0.30),
        );
    }

    // Plot execution capsules chronologically left -> right (newest near right playhead)
    let mut lane_counts = [0usize; 5];
    let n = spans.len();
    if n > 0 {
        let pad_x = 6.0_f32;
        let usable_w = (track_w - pad_x * 2.0 - 4.0).max(40.0);
        let slot_step = usable_w / (n.max(10) as f32);
        let cap_h = (lane_h * 0.44).clamp(4.5, 8.0);
        let mut lane_end = [-1.0_f32; 5];
        for (idx, sp) in spans.iter().enumerate() {
            let li = (sp.lane as usize).min(4);
            lane_counts[li] += 1;
            let cy = li as f32 * lane_h + lane_h * 0.5;
            let x0 = (pad_x + idx as f32 * slot_step).max(lane_end[li] + 4.0);
            let mut next_same_x = track_w - 6.0;
            for j in (idx + 1)..n {
                if (spans[j].lane as usize).min(4) == li {
                    next_same_x = (pad_x + j as f32 * slot_step - 4.0).max(x0 + 5.0);
                    break;
                }
            }
            let dur_factor = ((sp.duration_ms.max(25) as f32).ln() / 7.2).clamp(0.55, 1.55);
            let seg_w = (slot_step * dur_factor)
                .clamp(6.0, (usable_w * 0.13).max(14.0))
                .min((next_same_x - x0).max(4.0));
            let x1 = (x0 + seg_w).min(track_w - 6.0);
            if x1 <= x0 + 1.0 {
                continue;
            }
            lane_end[li] = x1;
            let col = if sp.status == "failed" {
                rgb("#ef4444")
            } else {
                rgb(LANES[li].1)
            };
            // Soft outer glow + crisp rounded capsule bar
            sh = sh
                .line([x0, cy], [x1, cy], cap_h + 3.2, LineCap::Round, with_alpha(col, 0.24))
                .line([x0, cy], [x1, cy], cap_h, LineCap::Round, col);
            if sp.status == "running" {
                sh = sh.line(
                    [x1 - 1.0, cy],
                    [x1, cy],
                    cap_h * 0.72,
                    LineCap::Round,
                    rgb("#ffffff"),
                );
            }
        }
    }

    // Glowing live NOW playhead on right edge
    let px = track_w - 3.0;
    sh = sh
        .line([px, 1.0], [px, h - 1.0], 3.5, LineCap::Round, with_alpha(rgb("#22d3ee"), 0.28))
        .line([px, 1.0], [px, h - 1.0], 1.3, LineCap::Round, rgb("#67e8f9"));

    let mut left_labels = col().w(label_w).h(h);
    let mut right_counts = col().w(count_w).h(h);
    for (i, (name, hex_col)) in LANES.iter().enumerate() {
        let col_c = rgb(hex_col);
        left_labels = left_labels.child(
            row()
                .key(format!("swl-{i}"))
                .w_full()
                .h(lane_h)
                .gap(4.0)
                .center_y()
                .child(el().size(5.5, 5.5).radius(2.75).fill(col_c))
                .child(
                    text(*name)
                        .font(TextStyle::new(9.5, 700.0).lh(12.0))
                        .color(rgb("#cbd5e1"))
                        .truncate(),
                ),
        );
        right_counts = right_counts.child(
            row()
                .key(format!("swc-{i}"))
                .w_full()
                .h(lane_h)
                .center()
                .child(
                    text(format!("{}", lane_counts[i]))
                        .font(TextStyle::new(9.5, 700.0).lh(12.0).mono())
                        .color(if lane_counts[i] > 0 { col_c } else { rgb("#475569") }),
                ),
        );
    }

    row()
        .key("swimlane-chart")
        .w_full()
        .h(h)
        .gap(5.0)
        .center_y()
        .child(left_labels)
        .child(canvas(sh).grow(1.0).h(h))
        .child(right_counts)
}
