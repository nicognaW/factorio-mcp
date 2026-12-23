//! Broadcast-ready Livestream Stage (`直播看板`) showing step-by-step AI process,
//! GPU-rendered 2D Factorio visuals (CAD blueprint / tactical minimap / health / BOM / Helmod),
//! and cross-process timeline.

use factorio_mcp::StreamPhase;
use rune::{El, ScrollSpec, TextStyle, col, el, row, text};
use rune_kit::{
    Badge, BadgeVariant, Button, ButtonVariant, ControlSize, Kit, SegmentedControl, Switch,
};

use super::{canvas, panel};
use crate::icons;
use crate::state::AppState;

const PACING_LABELS: [&str; 3] = ["即时 (0ms)", "流畅直播 (600ms)", "慢速解说 (1200ms)"];
const PACING_VALUES: [u64; 3] = [0, 600, 1200];

pub fn view(s: &AppState, k: &Kit) -> El {
    let c = &k.c;

    let pacing_idx = PACING_VALUES
        .iter()
        .position(|&v| v == s.config.stream_pacing_ms)
        .unwrap_or(if s.config.stream_pacing_ms == 0 {
            0
        } else if s.config.stream_pacing_ms <= 800 {
            1
        } else {
            2
        });

    let mut root = col().key("stream-view").w_full().gap(14.0);

    // Controls bar (collapsible for clean OBS capture)
    if !s.obs_compact_mode {
        let ctrl_bar = row()
            .key("stream-ctrl-bar")
            .w_full()
            .padding(12.0)
            .radius(k.radius.lg)
            .fill(c.layer_01)
            .border(0.75, c.border_base)
            .gap(12.0)
            .flex_wrap()
            .center_y()
            .child(
                Switch::new(s.config.stream_in_game_fx)
                    .label("游戏内扫描高亮（纯视觉，零作弊）")
                    .on_toggle(|st: &mut AppState| {
                        st.config.stream_in_game_fx = !st.config.stream_in_game_fx;
                        let _ = st.config.save();
                    })
                    .build(k),
            )
            .child(
                SegmentedControl::new(&PACING_LABELS, Some(pacing_idx))
                    .fit()
                    .on_pick(|st: &mut AppState, idx, _| {
                        st.config.stream_pacing_ms = PACING_VALUES.get(idx).copied().unwrap_or(600);
                        let _ = st.config.save();
                    })
                    .build(k),
            )
            .child(el().grow(1.0))
            .child(
                Button::new(if s.stream_demo_busy { "演练播报中..." } else { "播报演练" })
                    .icon(&icons::PLAY)
                    .variant(ButtonVariant::Contrast)
                    .control_size(ControlSize::Regular)
                    .disabled(s.stream_demo_busy)
                    .on_press(|st: &mut AppState| st.run_stream_demo())
                    .build(k),
            )
            .child(
                Button::new("OBS 精简挂件")
                    .variant(ButtonVariant::Outline)
                    .control_size(ControlSize::Regular)
                    .on_press(|st: &mut AppState| {
                        st.obs_compact_mode = true;
                        st.sidebar.set_open(false);
                    })
                    .build(k),
            );
        root = root.child(ctrl_bar);
    } else {
        root = root.child(
            row()
                .key("obs-mini-bar")
                .w_full()
                .center_y()
                .gap(8.0)
                .child(
                    row()
                        .gap(6.0)
                        .center_y()
                        .child(el().size(8.0, 8.0).radius(4.0).fill(c.bg_accent))
                        .child(
                            text("FACTORIO AI COPILOT · LIVE")
                                .font(TextStyle::new(12.0, 700.0).lh(16.0))
                                .color(c.text_accent),
                        ),
                )
                .child(Badge::new("零作弊公平模式").variant(BadgeVariant::Subtle).build(k))
                .child(el().grow(1.0))
                .child(
                    Button::new("退出精简模式")
                        .variant(ButtonVariant::GhostMuted)
                        .control_size(ControlSize::Regular)
                        .on_press(|st: &mut AppState| {
                            st.obs_compact_mode = false;
                            st.sidebar.set_open(true);
                        })
                        .build(k),
                ),
        );
    }

    // 1. Live Action Hero Stage
    let (phase_label, phase_color, step_stage, category, narration, source_lbl, metrics) =
        if let Some(ev) = &s.stream_current {
            let (pl, pc, stg) = match ev.phase {
                StreamPhase::Started => ("进行中", c.bg_accent, 1usize),
                StreamPhase::Finished => ("已完成", c.success.icon, 2usize),
                StreamPhase::Failed => ("已拦截 / 失败", c.danger.icon, 2usize),
            };
            (
                pl,
                pc,
                stg,
                ev.category.as_str(),
                ev.narration.as_str(),
                ev.source.as_str(),
                ev.metrics.as_slice(),
            )
        } else {
            (
                "待机监听",
                c.text_faint,
                0usize,
                "实时监听中",
                "等待 Claude / Cursor 发起下一步指令（或点击右上角「播报演练」预览直播演出效果）",
                "live-events",
                &[][..],
            )
        };

    let process_steps = row()
        .key("proc-steps")
        .w_full()
        .gap(8.0)
        .child(stage_pill(k, "stg-0", "① 接收 AI 指令", step_stage >= 1, step_stage == 0))
        .child(stage_pill(k, "stg-1", "② 扫描与分析（遵守迷雾）", step_stage >= 2, step_stage == 1))
        .child(stage_pill(k, "stg-2", "③ 输出结果 / 蓝图串", step_stage >= 2, false));

    let mut hero_col = col()
        .key("stream-hero")
        .w_full()
        .padding(16.0)
        .gap(12.0)
        .radius(k.radius.lg)
        .fill(c.layer_01)
        .border(1.0, if step_stage == 1 { c.bg_accent } else { c.border_base })
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(el().size(9.0, 9.0).radius(4.5).fill(phase_color))
                .child(text(phase_label).font(k.ty.small_medium).color(phase_color))
                .child(Badge::new(category).variant(BadgeVariant::Accent).standard().build(k))
                .child(Badge::new(source_lbl).variant(BadgeVariant::Subtle).build(k))
                .child(el().grow(1.0))
                .child(
                    text(
                        s.stream_current
                            .as_ref()
                            .map(|e| e.timestamp.as_str())
                            .unwrap_or("--:--:--"),
                    )
                    .font(k.ty.small)
                    .color(c.text_faint),
                ),
        )
        .child(
            text(narration)
                .font(TextStyle::new(16.0, 600.0).lh(23.0))
                .color(c.text_base)
                .wrap()
                .w_full(),
        )
        .child(process_steps);

    if !metrics.is_empty() {
        let mut mrow = row().key("stream-metrics").w_full().gap(10.0);
        for (idx, (mk, mv)) in metrics.iter().take(4).enumerate() {
            mrow = mrow.child(
                col()
                    .key(format!("sm-{idx}"))
                    .grow(1.0)
                    .shrink()
                    .px(12.0)
                    .py(8.0)
                    .radius(k.radius.md)
                    .fill(c.bg_deep)
                    .border(0.5, c.border_base)
                    .gap(2.0)
                    .child(text(mk).font(k.ty.small).color(c.text_faint))
                    .child(text(mv).font(k.ty.ui_medium).color(c.text_accent).truncate()),
            );
        }
        hero_col = hero_col.child(mrow);
    }

    root = root.child(hero_col);

    // 2. Two-column bottom stage: Visual Preview (left) + Live Timeline (right)
    let mut visual_col = col().w_full().gap(10.0);
    if let Some(bp_str) = &s.stream_latest_blueprint {
        let bp_clone = bp_str.clone();
        visual_col = visual_col.child(
            row()
                .key("stream-bp-banner")
                .w_full()
                .px(12.0)
                .py(8.0)
                .radius(k.radius.md)
                .fill(c.bg_deep)
                .border(0.75, c.bg_accent)
                .gap(10.0)
                .center_y()
                .child(
                    text("AI 已输出蓝图交换字符串（不直接改图，由你粘贴导入）")
                        .font(k.ty.small_medium)
                        .color(c.text_accent)
                        .grow(1.0)
                        .shrink(),
                )
                .child(
                    Button::new("一键复制蓝图串 (Ctrl+V)")
                        .icon(&icons::COPY)
                        .variant(ButtonVariant::Contrast)
                        .control_size(ControlSize::Regular)
                        .on_press(move |st: &mut AppState| {
                            st.copy_to_clipboard(&bp_clone, "AI 生成的蓝图字符串");
                        })
                        .build(k),
                ),
        );
    }
    let (bw, bh) = if s.obs_compact_mode { (620.0, 290.0) } else { (520.0, 270.0) };
    visual_col = visual_col.child(canvas::render_visual_payload(
        k,
        s.stream_visual.as_ref(),
        &s.stream_visual_text,
        bw,
        bh,
    ));

    let visual_title = match s.stream_visual_kind.as_deref() {
        Some("map") | Some("ascii_map") => "实时可视化舞台 · 2D 战术小地图",
        Some("blueprint") => "实时可视化舞台 · 2D 蓝图工程图",
        Some("health") => "实时可视化舞台 · 工厂健康体检",
        Some("bom") => "实时可视化舞台 · 蓝图物流缺料对比",
        Some("helmod") => "实时可视化舞台 · Helmod 产线规划",
        _ => "实时 2D 视觉演出舞台",
    };

    let mut timeline_rows = col().key("stream-timeline-rows").w_full().gap(6.0);
    if s.stream_history.is_empty() {
        timeline_rows = timeline_rows.child(
            text("暂无播报记录。当你让 Claude / Cursor 读取工厂或设计蓝图时，每一步都会按真实过程在此滚动播报。")
                .font(k.ty.small)
                .color(c.text_faint)
                .wrap()
                .w_full(),
        );
    } else {
        for (idx, ev) in s.stream_history.iter().take(40).enumerate() {
            let dot_col = match ev.phase {
                StreamPhase::Started => c.bg_accent,
                StreamPhase::Finished => c.success.icon,
                StreamPhase::Failed => c.danger.icon,
            };
            timeline_rows = timeline_rows.child(
                row()
                    .key(format!("tl-{idx}"))
                    .w_full()
                    .px(10.0)
                    .py(7.0)
                    .radius(k.radius.md)
                    .fill(c.bg_deep)
                    .border(0.5, c.border_base)
                    .gap(8.0)
                    .items_start()
                    .child(el().mt(5.0).size(7.0, 7.0).radius(3.5).fill(dot_col))
                    .child(
                        col()
                            .grow(1.0)
                            .shrink()
                            .gap(2.0)
                            .child(
                                row()
                                    .w_full()
                                    .gap(6.0)
                                    .center_y()
                                    .child(Badge::new(&ev.category).build(k))
                                    .child(text(&ev.timestamp).font(k.ty.small).color(c.text_faint))
                                    .child(el().grow(1.0))
                                    .child(if ev.duration_ms > 0 {
                                        text(format!("{} ms", ev.duration_ms))
                                            .font(k.ty.small)
                                            .color(c.text_faint)
                                    } else {
                                        el()
                                    }),
                            )
                            .child(
                                text(&ev.narration)
                                    .font(k.ty.small)
                                    .color(c.text_base)
                                    .wrap()
                                    .w_full(),
                            ),
                    ),
            );
        }
    }

    let timeline_box = col()
        .w_full()
        .gap(8.0)
        .child(
            col()
                .w_full()
                .h(360.0)
                .scroll(ScrollSpec { stick_bottom: false })
                .child(timeline_rows),
        );

    let split = row()
        .key("stream-split")
        .w_full()
        .gap(14.0)
        .items_start()
        .child(
            panel(
                k,
                "stream-visual-panel",
                visual_title,
                None,
                visual_col,
            )
            .grow(1.4)
            .shrink(),
        )
        .child(
            panel(
                k,
                "stream-tl-panel",
                "操作过程解说流",
                None,
                timeline_box,
            )
            .grow(1.0)
            .shrink(),
        );

    root.child(split)
}

fn stage_pill(k: &Kit, key: &str, label: &str, done: bool, active: bool) -> El {
    let c = &k.c;
    let (fill, border, fg) = if active {
        (c.bg_accent, c.bg_accent, c.text_contrast)
    } else if done {
        (c.layer_03, c.success.icon, c.text_base)
    } else {
        (c.bg_deep, c.border_base, c.text_faint)
    };
    row()
        .key(key)
        .grow(1.0)
        .shrink()
        .h(28.0)
        .px(10.0)
        .center()
        .radius(k.radius.md)
        .fill(fill)
        .border(0.5, border)
        .child(text(label).font(k.ty.small_medium).color(fg).truncate())
}
