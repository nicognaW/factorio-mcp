//! Zero-interaction, GPU-shader-powered Factorio AI Broadcast Command Deck (`直播看板`).
//!
//! Designed strictly as a passive "open-and-leave-running" livestream display:
//! - ZERO buttons, ZERO switches, ZERO tab switchers, ZERO raw tool logs
//! - Real Rune WGSL GPU shaders (`rune-fx`): ambient Aurora backdrop, Radar Pulse beacon,
//!   Electric Charged Power Core border, Holographic Shimmer on Research/Mission progress,
//!   Tri-color Aura Glow on Active High-Level Mission, Crimson Neon Glow on P0 Alerts
//! - Rich GPU vector visualizations (`rune::Shape` + `canvas`): Radial Arc Gauges, Multi-slice
//!   Donut Pie Charts (Machine States & Power Load), Dual-Series Area Trend Line Chart,
//!   5-Axis Tactical Radar/Spider Chart, Real-time Latency Waveform, Dual-Bar Production Chart,
//!   and 2D CAD Blueprint / Tactical Radar Minimap
//! - Controller High-Level Abstract Mission Board (strategic objectives & milestones only).

use factorio_mcp_telemetry::{LiveTelemetryState, MissionItem, MissionStatus, VisualPayload};
use rune::color::hex;
use rune::{Color, El, TextStyle, col, el, icon, row, text};
use rune_kit::Kit;

use crate::{canvas, charts};
use crate::fx_compositor::{
    FX_ALERT_NEON, FX_AURORA_BG, FX_BEACON_RADAR, FX_MISSION_AURA, FX_POWER_CHARGED,
    FX_POWER_CRISIS, FX_RESEARCH_SHIMMER, FX_STAGE_GLOW, FX_SWIM_GLOW,
};
use crate::icons;

/// Broadcast layout preset rendered by Rune (native desktop & WASM WebGPU/WebGL2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DeckLayout {
    /// Full 10-card studio command deck (desktop / second monitor / BRB screen).
    #[default]
    Stage,
    /// Esports gameplay HUD overlay for 1920x1080 Factorio livestream:
    /// top-center tactical mission+power strip + bottom-center 5-lane swimlane pod,
    /// leaving >78% center gameplay and existing corner UIs completely unobstructed.
    Overlay,
    /// Single slim bottom dock (~170px tall), leaving top 84% of gameplay unobstructed.
    Dock,
}

/// Platform-neutral read-only projection of the livestream command deck state,
/// shared identically between desktop `factorio-mcp-gui` and WebAssembly `factorio-mcp-obs-web`.
pub struct DeckView<'a> {
    pub telemetry: &'a LiveTelemetryState,
    pub stage_2d: Option<&'a VisualPayload>,
    pub transparent_overlay: bool,
    pub fallback_game_version: Option<&'a str>,
    pub fallback_play_time: Option<&'a str>,
    pub fallback_latency_ms: Option<u64>,
}

fn rgb(h: &str) -> Color {
    hex(h).expect("valid hex color")
}

/// Translucent smoked-glass color helper for OBS transparent overlay mode.
fn surface_col(h: &str, glass: bool, glass_alpha: f32) -> Color {
    let c = rgb(h);
    if glass { c.alpha(glass_alpha) } else { c }
}

fn border_col(h: &str, glass: bool, glass_h: &str, glass_alpha: f32) -> Color {
    if glass {
        rgb(glass_h).alpha(glass_alpha)
    } else {
        rgb(h)
    }
}

fn fmt_mw(mw: f64) -> String {
    if mw >= 1000.0 {
        format!("{:.2} GW", mw / 1000.0)
    } else if mw >= 1.0 {
        format!("{mw:.2} MW")
    } else {
        format!("{:.0} kW", mw * 1000.0)
    }
}

fn fmt_agent_state_zh(st: &str) -> &'static str {
    match st {
        "walking" | "move" => "移动中",
        "mining" | "mine" => "采矿中",
        "building" | "build" | "placing" => "施工中",
        "crafting" | "craft" => "手搓中",
        "fighting" | "combat" | "shooting" => "交战中",
        "repairing" | "repair" => "维修中",
        "thinking" | "working" | "script" => "规划中",
        _ => "在线",
    }
}

fn fmt_issue_zh(code: &str) -> String {
    match code {
        "full_output" => "输出满仓".into(),
        "waiting_for_space_in_destination" => "目标带满".into(),
        "no_ingredients" | "item_ingredient_shortage" => "原料短缺".into(),
        "fluid_ingredient_shortage" | "no_input_fluid" => "流体断供".into(),
        "no_fuel" => "缺少燃料".into(),
        "no_minable_resources" => "矿脉枯竭".into(),
        "missing_science_packs" => "缺少科技瓶".into(),
        "no_power" | "low_power" => "供电不足".into(),
        "no_recipe" => "未设配方".into(),
        other => other.replace('_', " "),
    }
}

pub fn view(s: &DeckView<'_>, k: &Kit) -> El {
    view_with_layout(s, k, DeckLayout::Stage)
}

pub fn view_with_layout(s: &DeckView<'_>, k: &Kit, layout: DeckLayout) -> El {
    match layout {
        DeckLayout::Overlay => overlay_hud_view(s),
        DeckLayout::Dock => bottom_dock_view(s, k),
        DeckLayout::Stage => stage_full_view(s, k),
    }
}

fn stage_full_view(s: &DeckView<'_>, k: &Kit) -> El {
    let t = s.telemetry;
    let glass = s.transparent_overlay;

    let mut content = col()
        .key("stream-content")
        .w_full()
        .h_full()
        .min_h(0.0)
        .gap(if glass { 8.0 } else { 7.0 });

    // 1. Pure Read-Only Broadcast Header Strip (ZERO buttons, ZERO tabs!)
    content = content.child(broadcast_header(s, t, glass));

    // 2. 4-Card GPU Telemetry Command Deck (Radial Gauges, Donut Pie, Latency Waveform, GPU Shaders)
    content = content.child(telemetry_deck(t, glass));

    // 3. Conditional P0 Crisis Strip with GPU Neon Crimson Glow Shader
    if let Some(ref alert_txt) = t.alert_banner {
        content = content.child(
            row()
                .key("p0-alert-strip")
                .w_full()
                .px(12.0)
                .py(5.5)
                .radius(9.0)
                .fill(surface_col("#290d14", glass, 0.80))
                .gradient(
                    surface_col("#3b111b", glass, 0.82),
                    surface_col("#1f090f", glass, 0.78),
                )
                .border(1.1, rgb("#ef4444"))
                .gap(8.0)
                .center_y()
                .child(
                    el()
                        .key("fx-alert")
                        .absolute(0.0, 0.0)
                        .w_full()
                        .h_full()
                        .radius(9.0)
                        .effect(FX_ALERT_NEON)
                        .effect_bleed(12.0),
                )
                .child(icon(&icons::ALERT, 14.0).color(rgb("#fca5a5")))
                .child(
                    row()
                        .px(6.0)
                        .py(1.5)
                        .radius(4.0)
                        .fill(rgb("#ef4444"))
                        .child(
                            text("P0 ALERT")
                                .font(TextStyle::new(9.5, 800.0).lh(12.0).mono())
                                .color(rgb("#ffffff")),
                        ),
                )
                .child(
                    text(alert_txt)
                        .font(TextStyle::new(11.0, 700.0).lh(14.0))
                        .color(rgb("#fee2e2"))
                        .truncate()
                        .grow(1.0)
                        .shrink(),
                ),
        );
    }

    // 4. Active High-Level Mission Spotlight (GPU Tri-Color Aura Shader + Shimmering Progress)
    content = content.child(active_mission_spotlight(t, glass));

    // 5. Unified 3-Column Equal-Height Visual Grid (100% viewport fill, ZERO blank areas)
    content = content.child(unified_visual_grid(s, k, t, glass));

    // 6. Full-Width 5-Lane Multi-Subsystem Execution Swimlane Timeline
    content = content.child(swimlane_timeline_card(t, glass));

    if glass {
        // Pure transparent OBS overlay canvas: alpha=0 outside floating glass cards!
        col()
            .key("stream-view")
            .w_full()
            .h_full()
            .min_h(0.0)
            .padding(10.0)
            .fill(Color::TRANSPARENT)
            .child(content)
    } else {
        // Wrap entire desktop studio deck with subtle living GPU Aurora Backdrop Shader
        col()
            .key("stream-view")
            .w_full()
            .h_full()
            .min_h(0.0)
            .radius(12.0)
            .padding(7.0)
            .fill(rgb("#070b13"))
            .border(0.75, rgb("#18253a"))
            .child(
                el()
                    .key("fx-aurora-bg")
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .radius(12.0)
                    .effect(FX_AURORA_BG),
            )
            .child(content)
    }
}

/// Pure read-only broadcast header bar (zero interactive controls; draggable in transparent overlay mode).
fn broadcast_header(s: &DeckView<'_>, t: &LiveTelemetryState, glass: bool) -> El {
    let ver_str = t
        .game_version
        .as_deref()
        .or(s.fallback_game_version)
        .unwrap_or("2.1");
    let play_time = t
        .play_time
        .as_deref()
        .or(s.fallback_play_time);
    let ok_rate = t.success_rate_pct();
    let lat_txt = t
        .last_duration_ms
        .or(s.fallback_latency_ms)
        .map(|m| format!("{m} ms"))
        .unwrap_or_else(|| "—".into());

    let mut hdr = row()
        .key("broadcast-hdr")
        .w_full()
        .px(12.0)
        .py(7.0)
        .radius(9.0)
        .fill(surface_col("#0c1322", glass, 0.74))
        .gradient(
            surface_col("#132036", glass, 0.76),
            surface_col("#090f1b", glass, 0.72),
        )
        .border(1.0, border_col("#233654", glass, "#38bdf8", 0.36))
        .center_y()
        .gap(9.0);
    if glass {
        hdr = hdr.window_drag();
    }
    hdr = hdr
        .child(
            row()
                .size(12.0, 12.0)
                .center()
                .child(
                    el()
                        .key("fx-beacon")
                        .absolute(1.0, 1.0)
                        .size(10.0, 10.0)
                        .radius(5.0)
                        .effect(FX_BEACON_RADAR)
                        .effect_bleed(12.0),
                )
                .child(el().size(8.0, 8.0).radius(4.0).fill(rgb("#10b981"))),
        )
        .child(
            text("FACTORIO AI COMMAND DECK")
                .font(TextStyle::new(13.0, 800.0).lh(16.0))
                .color(rgb("#fbbf24")),
        )
        .child(pill("LIVE", rgb("#0a2920"), rgb("#10b981"), rgb("#6ee7b7")))
        .child(pill(
            &format!("Factorio {ver_str} · 零作弊公平模式"),
            rgb("#0c2238"),
            rgb("#38bdf8"),
            rgb("#bae6fd"),
        ));

    if let Some(pt) = play_time {
        hdr = hdr.child(pill(
            &format!("档龄 {pt}"),
            rgb("#1a1c30"),
            rgb("#818cf8"),
            rgb("#c7d2fe"),
        ));
    }

    hdr = hdr
        .child(el().grow(1.0))
        .child(
            text(format!("MCP 可用率 {:.1}% · 延迟 {}", ok_rate, lat_txt))
                .font(TextStyle::new(11.0, 700.0).lh(14.0).mono())
                .color(rgb("#94a3b8")),
        );
    hdr
}

fn pill(label: &str, bg: Color, border: Color, fg: Color) -> El {
    row()
        .px(7.0)
        .py(2.0)
        .radius(4.5)
        .fill(bg)
        .border(0.6, border)
        .child(
            text(label)
                .font(TextStyle::new(10.0, 700.0).lh(13.0).mono())
                .color(fg),
        )
}

/// 4-Card GPU Telemetry Command Deck with Radial Arc Gauges, Machine Donut Pie & Latency Waveform.
fn telemetry_deck(t: &LiveTelemetryState, glass: bool) -> El {
    // 1. Power Core (GPU Electric Charged Border + Radial Arc Gauge)
    let pw_sat = t.power_sat_pct.unwrap_or(100.0);
    let pw_crisis = pw_sat < 95.0 || t.stalled_boilers > 0 || t.power_warnings > 0;
    let pw_accent = if pw_crisis { rgb("#ef4444") } else { rgb("#fbbf24") };
    let pw_val = t.power_mw.map(fmt_mw).unwrap_or_else(|| "-- MW".into());
    let pw_sub = if t.stalled_boilers > 0 {
        format!("! 锅炉缺煤 ×{}", t.stalled_boilers)
    } else if let Some(lp) = t.power_load_pct {
        format!("发电负载 {lp:.0}%")
    } else {
        "主网稳定满供".into()
    };
    let pw_gauge_pct = if pw_crisis {
        pw_sat as f32
    } else {
        t.power_load_pct.unwrap_or(pw_sat) as f32
    };

    let power_card = row()
        .key("deck-power")
        .grow(1.0)
        .shrink()
        .px(11.0)
        .py(9.0)
        .radius(10.0)
        .fill(surface_col("#0c1424", glass, 0.72))
        .gradient(
            surface_col("#152036", glass, 0.74),
            surface_col("#0a101d", glass, 0.70),
        )
        .border(
            1.0,
            if pw_crisis {
                rgb("#ef4444")
            } else {
                border_col("#3b2f1c", glass, "#fbbf24", 0.42)
            },
        )
        .gap(8.0)
        .center_y()
        .child(
            el()
                .key("fx-power-elec")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .radius(10.0)
                .effect(if pw_crisis { FX_POWER_CRISIS } else { FX_POWER_CHARGED })
                .effect_bleed(6.0),
        )
        .child(
            col()
                .grow(1.0)
                .shrink()
                .gap(4.0)
                .child(
                    row()
                        .gap(5.0)
                        .center_y()
                        .child(icon(&icons::BOLT, 13.0).color(pw_accent))
                        .child(
                            text("电网核心")
                                .font(TextStyle::new(10.5, 700.0).lh(13.0))
                                .color(rgb("#94a3b8")),
                        ),
                )
                .child(
                    text(&pw_val)
                        .font(TextStyle::new(17.0, 800.0).lh(21.0).mono())
                        .color(rgb("#fef3c7"))
                        .truncate(),
                )
                .child(
                    text(&pw_sub)
                        .font(TextStyle::new(10.0, 600.0).lh(13.0))
                        .color(if pw_crisis { rgb("#fca5a5") } else { rgb("#94a3b8") })
                        .truncate(),
                ),
        )
        .child(charts::radial_gauge(
            pw_gauge_pct,
            if pw_crisis { rgb("#ef4444") } else { rgb("#fbbf24") },
            50.0,
        ));

    // 2. Research Engine (GPU Holographic Shimmer + Radial Progress Gauge)
    // Floor to match Factorio's native HUD percentage readout (e.g. 64.9% -> 64%).
    let res_pct = t.research_pct.unwrap_or(0.0).floor() as f32;
    let res_name = t.research_name.as_deref().unwrap_or("等待科研数据");
    let res_sub = match (t.research_done, t.research_queue.get(1)) {
        (Some(d), Some(next)) => format!("解锁 {d} · 下项 {next}"),
        (Some(d), None) => format!("已解锁 {d} 项科技"),
        _ => "科技树追踪中".into(),
    };

    let research_card = row()
        .key("deck-research")
        .grow(1.0)
        .shrink()
        .px(11.0)
        .py(9.0)
        .radius(10.0)
        .fill(surface_col("#0c1524", glass, 0.72))
        .gradient(
            surface_col("#112338", glass, 0.74),
            surface_col("#09111f", glass, 0.70),
        )
        .border(1.0, border_col("#1d4466", glass, "#22d3ee", 0.42))
        .gap(8.0)
        .center_y()
        .child(
            col()
                .grow(1.0)
                .shrink()
                .gap(4.0)
                .child(
                    row()
                        .gap(5.0)
                        .center_y()
                        .child(icon(&icons::FLASK, 13.0).color(rgb("#22d3ee")))
                        .child(
                            text("科研引擎")
                                .font(TextStyle::new(10.5, 700.0).lh(13.0))
                                .color(rgb("#94a3b8")),
                        ),
                )
                .child(
                    text(res_name)
                        .font(TextStyle::new(13.5, 800.0).lh(18.0).mono())
                        .color(rgb("#e0f2fe"))
                        .truncate(),
                )
                .child(
                    el()
                        .w_full()
                        .h(6.0)
                        .radius(3.0)
                        .clip_rounded(3.0)
                        .fill(rgb("#0f2235"))
                        .child(
                            el()
                                .w_frac((res_pct / 100.0).clamp(0.04, 1.0))
                                .h(6.0)
                                .radius(3.0)
                                .fill(rgb("#06b6d4"))
                                .gradient(rgb("#06b6d4"), rgb("#38bdf8"))
                                .child(
                                    el()
                                        .key("fx-res-shim")
                                        .absolute(0.0, 0.0)
                                        .w_full()
                                        .h_full()
                                        .radius(3.0)
                                        .effect(FX_RESEARCH_SHIMMER),
                                ),
                        ),
                )
                .child(
                    text(&res_sub)
                        .font(TextStyle::new(10.0, 500.0).lh(13.0))
                        .color(rgb("#94a3b8"))
                        .truncate(),
                ),
        )
        .child(charts::radial_gauge(res_pct, rgb("#22d3ee"), 50.0));

    // 3. Factory Pulse (GPU Multi-Slice Machine Status Donut Pie Chart)
    let working = t.machines_working.unwrap_or(0);
    let total = t.machines_total.unwrap_or(0);
    let stalled = t.machines_stalled.unwrap_or(0);
    let damaged = t.damaged.unwrap_or(0);
    let ghosts = t.ghosts.unwrap_or(0);
    let fac_val = if total > 0 {
        format!("{working} / {total}")
    } else {
        "-- / --".into()
    };
    let active_pct = if total > 0 {
        format!("{:.0}%", (working as f64 / total as f64) * 100.0)
    } else {
        "--".into()
    };
    let mut machine_slices: Vec<(String, f64, Color)> = Vec::new();
    if working > 0 {
        machine_slices.push(("运行".into(), working as f64, rgb("#10b981")));
    }
    let mut accounted_stall = 0_i64;
    for (st, cnt) in t.health_issues.iter().take(2) {
        let col = if st.contains("full") || st.contains("space") {
            rgb("#38bdf8")
        } else {
            rgb("#f59e0b")
        };
        machine_slices.push((st.clone(), *cnt as f64, col));
        accounted_stall += *cnt;
    }
    let rem_stall = (stalled - accounted_stall).max(0);
    if rem_stall > 0 {
        machine_slices.push(("其他".into(), rem_stall as f64, rgb("#475569")));
    }
    if damaged > 0 {
        machine_slices.push(("受损".into(), (damaged * 10) as f64, rgb("#ef4444")));
    }

    let factory_card = row()
        .key("deck-factory")
        .grow(1.0)
        .shrink()
        .px(11.0)
        .py(9.0)
        .radius(10.0)
        .fill(surface_col("#0c1522", glass, 0.72))
        .gradient(
            surface_col("#11242c", glass, 0.74),
            surface_col("#09111b", glass, 0.70),
        )
        .border(
            1.0,
            if damaged > 0 {
                rgb("#ef4444")
            } else {
                border_col("#1d4540", glass, "#10b981", 0.42)
            },
        )
        .gap(8.0)
        .center_y()
        .child(
            col()
                .grow(1.0)
                .shrink()
                .gap(4.0)
                .child(
                    row()
                        .gap(5.0)
                        .center_y()
                        .child(icon(&icons::FACTORY, 13.0).color(rgb("#10b981")))
                        .child(
                            text("工厂运转")
                                .font(TextStyle::new(10.5, 700.0).lh(13.0))
                                .color(rgb("#94a3b8")),
                        ),
                )
                .child(
                    text(&fac_val)
                        .font(TextStyle::new(16.0, 800.0).lh(20.0).mono())
                        .color(rgb("#ecfdf5"))
                        .truncate(),
                )
                .child(
                    text(format!("停机 {stalled} · 虚影 {ghosts} · 受损 {damaged}"))
                        .font(TextStyle::new(10.0, 600.0).lh(13.0))
                        .color(if damaged > 0 { rgb("#fca5a5") } else { rgb("#94a3b8") })
                        .truncate(),
                ),
        )
        .child(charts::donut_chart(&machine_slices, &active_pct, "运转", 52.0));

    // 4. AI Engineer & Real-Time GPU Latency Area Waveform
    let state_lbl = t
        .agent_state
        .as_deref()
        .map(fmt_agent_state_zh)
        .unwrap_or("在线");
    let pos_val = match (t.agent_x, t.agent_y) {
        (Some(x), Some(y)) => format!("({x:.0}, {y:.0})"),
        _ => "定位中".into(),
    };
    let hp_txt = match (t.agent_hp, t.agent_max_hp) {
        (Some(h), Some(m)) => format!("HP {h:.0}/{m:.0}"),
        _ => format!("{} calls", t.total_calls),
    };

    let agent_card = col()
        .key("deck-agent")
        .grow(1.0)
        .shrink()
        .px(11.0)
        .py(8.0)
        .radius(10.0)
        .fill(surface_col("#111326", glass, 0.72))
        .gradient(
            surface_col("#191b36", glass, 0.74),
            surface_col("#0b0d1b", glass, 0.70),
        )
        .border(1.0, border_col("#362e63", glass, "#a78bfa", 0.42))
        .gap(4.0)
        .child(
            row()
                .w_full()
                .gap(5.0)
                .center_y()
                .child(icon(&icons::BOT, 13.0).color(rgb("#a78bfa")))
                .child(
                    text("AI 工程师")
                        .font(TextStyle::new(10.5, 700.0).lh(13.0))
                        .color(rgb("#94a3b8")),
                )
                .child(el().grow(1.0))
                .child(
                    text(state_lbl)
                        .font(TextStyle::new(10.5, 800.0).lh(13.0))
                        .color(rgb("#c4b5fd")),
                ),
        )
        .child(
            row()
                .w_full()
                .center_y()
                .child(
                    text(&pos_val)
                        .font(TextStyle::new(14.0, 800.0).lh(17.0).mono())
                        .color(rgb("#f5f3ff")),
                )
                .child(el().grow(1.0))
                .child(
                    text(&hp_txt)
                        .font(TextStyle::new(10.0, 700.0).lh(13.0).mono())
                        .color(rgb("#34d399")),
                ),
        )
        .child(charts::latency_waveform(&t.recent_latencies_ms, 180.0, 22.0));

    row()
        .key("telemetry-deck")
        .w_full()
        .gap(8.0)
        .child(power_card)
        .child(research_card)
        .child(factory_card)
        .child(agent_card)
}

/// Active High-Level Controller Mission Spotlight (GPU Tri-Color Aura Shader + Shimmering Progress).
fn active_mission_spotlight(t: &LiveTelemetryState, glass: bool) -> El {
    let active = t.active_mission();
    let (badge, cat, title, detail, pct, ops, status_col) = if let Some(m) = active {
        let (b, sc) = match m.status {
            MissionStatus::InProgress => ("ACTIVE MISSION", rgb("#22d3ee")),
            MissionStatus::Done => ("COMPLETED", rgb("#34d399")),
            MissionStatus::Blocked => ("BLOCKED", rgb("#f87171")),
            MissionStatus::Pending => ("QUEUED", rgb("#94a3b8")),
        };
        (
            b,
            m.category.as_str(),
            m.title.as_str(),
            m.detail.as_deref().unwrap_or("主控自主规划并协同底层执行中"),
            m.progress_pct,
            m.ops_count,
            sc,
        )
    } else if let Some(ref task) = t.agent_task {
        (
            "ACTIVE MISSION",
            "主控目标",
            task.as_str(),
            "正在自主推进当前工程阶段",
            None,
            0,
            rgb("#22d3ee"),
        )
    } else {
        (
            "AUTONOMOUS STANDBY",
            "主控中枢",
            "等待主控发布下一阶段战略任务...",
            "系统将自动记录主控上层目标与里程碑进度",
            None,
            0,
            rgb("#94a3b8"),
        )
    };

    let mut body = col()
        .grow(1.0)
        .shrink()
        .gap(5.0)
        .child(
            row()
                .w_full()
                .gap(7.0)
                .center_y()
                .child(el().size(7.0, 7.0).radius(3.5).fill(status_col))
                .child(
                    text(badge)
                        .font(TextStyle::new(10.0, 800.0).lh(13.0).mono())
                        .color(status_col),
                )
                .child(pill(cat, rgb("#18253a"), rgb("#38bdf8"), rgb("#7dd3fc")))
                .child(el().grow(1.0))
                .child(if ops > 0 {
                    text(format!("已协同 {ops} 次底层执行"))
                        .font(TextStyle::new(10.5, 600.0).lh(13.0).mono())
                        .color(rgb("#94a3b8"))
                } else {
                    el()
                })
                .child(if let Some(p) = pct {
                    text(format!("{p}%"))
                        .font(TextStyle::new(13.0, 800.0).lh(16.0).mono())
                        .color(rgb("#fbbf24"))
                } else {
                    el()
                }),
        )
        .child(
            row()
                .w_full()
                .gap(12.0)
                .center_y()
                .child(
                    text(title)
                        .font(TextStyle::new(15.5, 800.0).lh(20.0))
                        .color(rgb("#f8fafc"))
                        .truncate()
                        .shrink(),
                )
                .child(
                    text(format!("·  {detail}"))
                        .font(TextStyle::new(11.5, 500.0).lh(15.0))
                        .color(rgb("#94a3b8"))
                        .truncate()
                        .grow(1.0)
                        .shrink(),
                ),
        );

    if let Some(p) = pct {
        body = body.child(
            el()
                .w_full()
                .h(5.0)
                .radius(2.5)
                .clip_rounded(2.5)
                .fill(rgb("#102033"))
                .child(
                    el()
                        .w_frac((p as f32 / 100.0).clamp(0.03, 1.0))
                        .h(5.0)
                        .radius(2.5)
                        .fill(rgb("#22d3ee"))
                        .gradient(rgb("#06b6d4"), rgb("#fbbf24"))
                        .child(
                            el()
                                .key("fx-mis-shim")
                                .absolute(0.0, 0.0)
                                .w_full()
                                .h_full()
                                .radius(2.5)
                                .effect(FX_RESEARCH_SHIMMER),
                        ),
                ),
        );
    }

    row()
        .key("mission-spotlight")
        .w_full()
        .px(13.0)
        .py(9.0)
        .radius(10.0)
        .fill(surface_col("#0e182a", glass, 0.74))
        .gradient(
            surface_col("#13223a", glass, 0.76),
            surface_col("#0a1220", glass, 0.72),
        )
        .border(1.0, border_col("#254a6e", glass, "#38bdf8", 0.46))
        .child(
            el()
                .key("fx-mission-aura")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .radius(10.0)
                .effect(FX_MISSION_AURA)
                .effect_bleed(13.0),
        )
        .child(body)
}

/// Unified 3-Column Equal-Height Visual Analytics + 2D Stage + High-Level Mission Board.
/// Stretches flush to the bottom edge with zero blank areas and zero overflow.
fn unified_visual_grid(s: &DeckView<'_>, k: &Kit, t: &LiveTelemetryState, glass: bool) -> El {
    let has_alert = t.alert_banner.is_some();

    // --- Column 1: Live Curves + 5-Axis Tactical Radar & Power Donut + Bottleneck Diagnostics ---
    let latest_mw = t.power_mw.map(fmt_mw).unwrap_or_else(|| "--".into());
    let latest_act = match (t.machines_working, t.machines_total) {
        (Some(w), Some(tot)) if tot > 0 => format!("{:.0}%", (w as f64 / tot as f64) * 100.0),
        _ => "--".into(),
    };
    let trend_h = if has_alert { 54.0 } else { 60.0 };
    let trend_card = viz_card(
        "viz-trends",
        "实时发电 & 运转趋势",
        "MW · ACTIVE %",
        rgb("#fbbf24"),
        col()
            .w_full()
            .gap(5.0)
            .child(charts::dual_trend_chart(
                &t.power_history_mw,
                rgb("#fbbf24"),
                &t.active_ratio_history_pct,
                rgb("#10b981"),
                350.0,
                trend_h,
            ))
            .child(
                row()
                    .w_full()
                    .gap(10.0)
                    .center_y()
                    .child(legend_dot(rgb("#fbbf24"), &format!("发电 {latest_mw}")))
                    .child(legend_dot(rgb("#10b981"), &format!("运转 {latest_act}")))
                    .child(el().grow(1.0))
                    .child(
                        text(format!("{} 采样", t.power_history_mw.len()))
                            .font(TextStyle::new(9.5, 600.0).lh(12.0).mono())
                            .color(rgb("#64748b")),
                    ),
            ),
        glass,
    );

    // Compute 5-axis factory strategic scores (0..1) from live telemetry
    let s_power = (t.power_sat_pct.unwrap_or(100.0) as f32 / 100.0)
        * if t.stalled_boilers > 0 { 0.55 } else { 1.0 };
    let s_research = (t.research_pct.unwrap_or(50.0) as f32 / 100.0).max(0.25);
    let s_health = match (t.machines_working, t.machines_total) {
        (Some(w), Some(tot)) if tot > 0 => ((w as f32 / tot as f32) * 1.4).clamp(0.2, 1.0),
        _ => 0.6,
    };
    let s_throughput = if t.top_production.is_empty() {
        0.55
    } else {
        let def_cnt = t.deficits.len() as f32;
        (1.0 - def_cnt * 0.16).clamp(0.25, 1.0)
    };
    let s_latency = match t.last_duration_ms {
        Some(ms) if ms < 90 => 0.96,
        Some(ms) if ms < 200 => 0.80,
        Some(_) => 0.55,
        None => 0.90,
    };
    let radar_axes = [
        ("供电", s_power),
        ("产能", s_throughput),
        ("科研", s_research),
        ("运转", s_health),
        ("响应", s_latency),
    ];

    // Power consumer donut pie slices
    let pie_colors = [
        rgb("#fbbf24"),
        rgb("#38bdf8"),
        rgb("#10b981"),
        rgb("#a78bfa"),
        rgb("#f472b6"),
    ];
    let pw_slices: Vec<(String, f64, Color)> = t
        .power_consumers
        .iter()
        .take(5)
        .enumerate()
        .map(|(i, (n, mw))| (n.clone(), *mw, pie_colors[i % pie_colors.len()]))
        .collect();
    let total_pw_lbl = t.power_mw.map(fmt_mw).unwrap_or_else(|| "—".into());

    let mut pw_leg = col().w_full().gap(3.5);
    for (idx, (name, mw, col)) in pw_slices.iter().take(4).enumerate() {
        let short = match name.as_str() {
            "electric-mining-drill" => "电力矿机".to_owned(),
            "assembling-machine-2" => "组装机 2".to_owned(),
            "assembling-machine-1" => "组装机 1".to_owned(),
            "assembling-machine-3" => "组装机 3".to_owned(),
            "inserter" | "fast-inserter" => "机械臂".to_owned(),
            "oil-refinery" => "炼油厂".to_owned(),
            "chemical-plant" => "化工厂".to_owned(),
            "radar" => "雷达".to_owned(),
            other => other.replace("electric-", ""),
        };
        pw_leg = pw_leg.child(
            row()
                .key(format!("pwl-{idx}"))
                .w_full()
                .gap(5.0)
                .center_y()
                .child(el().size(6.5, 6.5).radius(2.0).fill(*col))
                .child(
                    text(short)
                        .font(TextStyle::new(9.5, 600.0).lh(12.5))
                        .color(rgb("#cbd5e1"))
                        .grow(1.0)
                        .shrink()
                        .truncate(),
                )
                .child(
                    text(fmt_mw(*mw))
                        .font(TextStyle::new(9.5, 700.0).lh(12.5).mono())
                        .color(*col),
                ),
        );
    }

    let radar_and_pie = viz_card(
        "viz-radar-pie",
        "战力五维雷达 & 耗电饼图",
        "ANALYTICS",
        rgb("#22d3ee"),
        row()
            .w_full()
            .gap(8.0)
            .center_y()
            .child(charts::tactical_radar_chart(&radar_axes, 120.0))
            .child(
                col()
                    .grow(1.0)
                    .shrink()
                    .gap(5.0)
                    .child(row().w_full().center().child(charts::donut_chart(&pw_slices, &total_pw_lbl, "耗电占比", 74.0)))
                    .child(pw_leg),
            ),
        glass,
    );

    let bottleneck_card = bottleneck_diagnostics_card(t, glass).grow(1.0).min_h(0.0);

    let col_left = col()
        .key("col-analytics")
        .grow(1.08)
        .shrink()
        .h_full()
        .min_h(0.0)
        .gap(7.0)
        .child(trend_card)
        .child(radar_and_pie)
        .child(bottleneck_card);

    // --- Column 2: Full-Width 2D CAD / Tactical Minimap + Live Production Dual-Bar Balance ---
    let mut col_mid = col()
        .key("col-stage-prod")
        .grow(1.22)
        .shrink()
        .h_full()
        .min_h(0.0)
        .gap(7.0);
    if let Some(vis_2d) = s.stage_2d {
        let (title, sub) = match vis_2d {
            factorio_mcp_telemetry::VisualPayload::Blueprint(bv) => (
                format!("2D 蓝图工程图 · {}", bv.label),
                format!("{}×{} · {} 实体", bv.width, bv.height, bv.entities.len()),
            ),
            factorio_mcp_telemetry::VisualPayload::Map(mv) => (
                format!("2D 战术雷达小地图 · {}", mv.surface),
                format!("{}×{} · 战争迷雾", mv.width, mv.height),
            ),
            factorio_mcp_telemetry::VisualPayload::Bom(_) => ("蓝图物流缺料".into(), "BOM".into()),
            _ => ("2D 工程舞台".into(), "STAGE".into()),
        };
        let stage_h = if has_alert { 132.0 } else { 150.0 };
        let stage_box = el()
            .w_full()
            .radius(10.0)
            .child(
                el()
                    .key("fx-stage-glow")
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .radius(10.0)
                    .effect(FX_STAGE_GLOW)
                    .effect_bleed(10.0),
            )
            .child(viz_card(
                "viz-2d",
                &title,
                &sub,
                rgb("#38bdf8"),
                canvas::render_stage_2d_compact(k, vis_2d, 424.0, stage_h),
                glass,
            ));
        col_mid = col_mid.child(stage_box);
    }

    let prod_rows_limit = if s.stage_2d.is_some() {
        if has_alert { 4 } else { 5 }
    } else {
        8
    };
    let prod_body = if !t.top_production.is_empty() {
        canvas::production_bars(k, &t.top_production, prod_rows_limit, 102.0)
    } else {
        col()
            .w_full()
            .grow(1.0)
            .center()
            .child(
                text("等待实时产耗统计刷新...")
                    .font(k.ty.small)
                    .color(rgb("#64748b")),
            )
    };
    col_mid = col_mid.child(
        viz_card(
            "viz-prod",
            "核心物资实时产耗平衡 (1m)",
            "PROD / CONS",
            rgb("#10b981"),
            prod_body,
            glass,
        )
        .grow(1.0)
        .min_h(0.0),
    );

    // --- Column 3: Controller High-Level Mission Board + Research Queue & System Telemetry ---
    let col_right = col()
        .key("col-missions")
        .grow(1.0)
        .shrink()
        .h_full()
        .min_h(0.0)
        .gap(7.0)
        .child(mission_board_panel(t, glass).grow(1.0).min_h(0.0))
        .child(research_and_system_card(t, glass));

    row()
        .key("unified-grid")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(8.0)
        .items_stretch()
        .child(col_left)
        .child(col_mid)
        .child(col_right)
}

fn localize_deficit_cn(def: &str) -> String {
    let Some((slug, rest)) = def.split_once(' ') else {
        return def.to_owned();
    };
    let lower = slug.to_ascii_lowercase();
    let cn = match lower.as_str() {
        "iron-ore" => "铁矿",
        "copper-ore" => "铜矿",
        "coal" => "煤炭",
        "stone" => "石矿",
        "iron-plate" => "铁板",
        "copper-plate" => "铜板",
        "steel-plate" => "钢板",
        "stone-brick" => "石砖",
        "copper-cable" => "铜线",
        "iron-gear-wheel" => "铁齿轮",
        "electronic-circuit" => "绿板",
        "advanced-circuit" => "红板",
        "processing-unit" => "蓝板",
        "plastic-bar" => "塑料",
        "sulfur" => "硫磺",
        "battery" => "电池",
        "engine-unit" | "engin" => "内燃机",
        "electric-engine-unit" => "电动机",
        "flying-robot-frame" => "机器人框架",
        "construction-robot" => "建造机器人",
        "logistic-robot" => "物流机器人",
        "low-density-structure" => "轻质结构",
        "rocket-fuel" => "火箭燃料",
        "pipe" => "管道",
        "pipe-to-ground" => "地下管",
        "stone-wall" => "石墙",
        "iron-stick" => "铁棍",
        "transport-belt" => "传送带",
        "fast-transport-belt" => "红带",
        "express-transport-belt" => "蓝带",
        "underground-belt" => "地下带",
        "splitter" => "分流器",
        "inserter" => "机械臂",
        "fast-inserter" => "高速臂",
        "long-handed-inserter" => "加长臂",
        "bulk-inserter" => "集装臂",
        "firearm-magazine" => "黄弹匣",
        "piercing-rounds-magazine" => "红弹匣",
        "grenade" => "手雷",
        "repair-pack" => "维修包",
        "roboport" => "指令塔",
        "radar" => "雷达",
        "boiler" => "锅炉",
        "steam-engine" => "蒸汽机",
        "solar-panel" => "太阳能",
        "accumulator" => "蓄电池",
        "gun-turret" => "机枪塔",
        "laser-turret" => "激光塔",
        "iron-chest" => "铁箱",
        "steel-chest" => "钢箱",
        "passive-provider-chest" => "红箱",
        "storage-chest" => "储物箱",
        "small-electric-pole" => "小电杆",
        "medium-electric-pole" => "中电杆",
        "big-electric-pole" => "大电杆",
        "assembling-machine-1" => "一级机",
        "assembling-machine-2" => "二级机",
        "assembling-machine-3" => "三级机",
        "electric-mining-drill" => "电矿机",
        "steel-furnace" => "钢炉",
        "electric-furnace" => "电炉",
        "water" => "水",
        "steam" => "蒸汽",
        "solid-fuel" => "固体燃料",
        "concrete" => "混凝土",
        "refined-concrete" => "钢筋混凝土",
        "uranium-ore" => "铀矿",
        "crude-oil" | "crude" => "原油",
        "petroleum-gas" | "petro" => "石油气",
        "light-oil" | "light" => "轻油",
        "heavy-oil" | "heavy" => "重油",
        "sulfuric-acid" => "硫酸",
        "lubricant" | "lubri" => "润滑油",
        "automation-science-pack" => "红瓶",
        "logistic-science-pack" => "绿瓶",
        "military-science-pack" => "黑瓶",
        "chemical-science-pack" => "蓝瓶",
        "production-science-pack" => "紫瓶",
        "utility-science-pack" => "黄瓶",
        "space-science-pack" => "白瓶",
        _ => return def.to_owned(),
    };
    format!("{cn} {rest}")
}

/// Bottom-left card: real-time machine bottleneck breakdown & supply deficits (eliminates void).
fn bottleneck_diagnostics_card(t: &LiveTelemetryState, glass: bool) -> El {
    let mut body = col()
        .key("bn-body")
        .w_full()
        .grow(1.0)
        .justify_between()
        .gap(5.0);

    let mut issue_rows: Vec<(String, i64, Color)> = t
        .health_issues
        .iter()
        .take(3)
        .map(|(code, cnt)| {
            let bar_col = if code.contains("fuel") || code.contains("power") || code.contains("science") {
                rgb("#ef4444")
            } else if code.contains("full") || code.contains("space") {
                rgb("#38bdf8")
            } else {
                rgb("#f59e0b")
            };
            (fmt_issue_zh(code), *cnt, bar_col)
        })
        .collect();
    if issue_rows.len() < 3 && t.damaged.unwrap_or(0) > 0 {
        issue_rows.push(("受损建筑".into(), t.damaged.unwrap_or(0), rgb("#ef4444")));
    }
    if issue_rows.len() < 3 && t.ghosts.unwrap_or(0) > 0 {
        issue_rows.push(("待建虚影".into(), t.ghosts.unwrap_or(0), rgb("#a78bfa")));
    }

    let mut bars = col().w_full().gap(5.0);
    if issue_rows.is_empty() {
        bars = bars.child(
            row()
                .w_full()
                .px(8.0)
                .py(6.0)
                .radius(6.0)
                .fill(rgb("#0a1d19"))
                .border(0.6, rgb("#164e3e"))
                .gap(6.0)
                .center_y()
                .child(el().size(6.0, 6.0).radius(3.0).fill(rgb("#10b981")))
                .child(
                    text("全厂设备运转流畅 · 暂无显著停机瓶颈")
                        .font(TextStyle::new(10.5, 600.0).lh(14.0))
                        .color(rgb("#6ee7b7")),
                ),
        );
    } else {
        let max_cnt = issue_rows
            .iter()
            .map(|(_, n, _)| *n)
            .max()
            .unwrap_or(1)
            .max(1) as f32;
        for (idx, (label, cnt, bar_col)) in issue_rows.iter().enumerate() {
            let ratio = (*cnt as f32 / max_cnt).clamp(0.10, 1.0);
            bars = bars.child(
                row()
                    .key(format!("bni-{idx}"))
                    .w_full()
                    .gap(7.0)
                    .center_y()
                    .child(
                        text(label)
                            .font(TextStyle::new(10.0, 600.0).lh(13.0))
                            .color(rgb("#cbd5e1"))
                            .w(68.0)
                            .truncate(),
                    )
                    .child(
                        el()
                            .grow(1.0)
                            .h(6.0)
                            .radius(3.0)
                            .clip_rounded(3.0)
                            .fill(rgb("#132033"))
                            .child(
                                el()
                                    .w_frac(ratio)
                                    .h(6.0)
                                    .radius(3.0)
                                    .fill(*bar_col),
                            ),
                    )
                    .child(
                        text(format!("{cnt} 台"))
                            .font(TextStyle::new(10.0, 700.0).lh(13.0).mono())
                            .color(*bar_col),
                    ),
            );
        }
    }
    body = body.child(bars);

    // Deficit pills or balanced badge pinned cleanly at bottom of card
    let mut chips = row().w_full().gap(5.0).flex_wrap().center_y();
    if t.deficits.is_empty() {
        chips = chips.child(pill(
            "✓ 核心物资供需平衡",
            rgb("#0a241d"),
            rgb("#10b981"),
            rgb("#6ee7b7"),
        ));
    } else {
        for def in t.deficits.iter().take(3) {
            chips = chips.child(pill(
                &format!("↓ {}", localize_deficit_cn(def)),
                rgb("#2a1015"),
                rgb("#ef4444"),
                rgb("#fca5a5"),
            ));
        }
    }
    body = body.child(chips);

    let badge = if !t.deficits.is_empty() {
        format!("缺口 {}", t.deficits.len())
    } else if !t.health_issues.is_empty() {
        format!("瓶颈 {}", t.health_issues.len())
    } else {
        "HEALTHY".into()
    };
    let accent = if !t.deficits.is_empty() || t.stalled_boilers > 0 {
        rgb("#f59e0b")
    } else {
        rgb("#10b981")
    };

    viz_card("viz-bottlenecks", "停机瓶颈 & 物资缺口", &badge, accent, body, glass)
}

/// Bottom-right card: Research Queue + Live MCP System Telemetry (anchors Column 3 flush to bottom).
fn research_and_system_card(t: &LiveTelemetryState, glass: bool) -> El {
    let mut queue_row = row().w_full().gap(5.0).flex_wrap().center_y();
    if t.research_queue.is_empty() {
        queue_row = queue_row.child(pill(
            "等待科研队列",
            rgb("#0f1b2d"),
            rgb("#334155"),
            rgb("#94a3b8"),
        ));
    } else {
        for (idx, tech) in t.research_queue.iter().take(2).enumerate() {
            let lbl = if idx == 0 {
                if let Some(pct) = t.research_pct {
                    format!("#1 {tech} ({:.0}%)", pct.floor())
                } else {
                    format!("#1 {tech}")
                }
            } else {
                format!("#{} {tech}", idx + 1)
            };
            queue_row = queue_row.child(pill(
                &lbl,
                if idx == 0 { rgb("#0d2638") } else { rgb("#141e30") },
                if idx == 0 { rgb("#22d3ee") } else { rgb("#3b5270") },
                if idx == 0 { rgb("#67e8f9") } else { rgb("#cbd5e1") },
            ));
        }
    }

    let ok_rate = format!("{:.1}%", t.success_rate_pct());
    let lat_peak = t
        .recent_latencies_ms
        .iter()
        .copied()
        .max()
        .or(t.last_duration_ms)
        .map(|m| format!("{m}ms"))
        .unwrap_or_else(|| "--".into());
    let lat_now = t
        .last_duration_ms
        .map(|m| format!("{m}ms"))
        .unwrap_or_else(|| "--".into());
    let tech_txt = match (t.research_done, t.research_total) {
        (Some(d), Some(tot)) if tot > 0 => format!("{d}/{tot}"),
        (Some(d), _) => format!("{d} 项"),
        _ => "--".into(),
    };

    let stats_row = row()
        .w_full()
        .gap(6.0)
        .child(col_box(
            "rk-calls",
            "MCP 调用",
            format!("{} · {ok_rate}", t.total_calls),
            rgb("#34d399"),
            glass,
        ))
        .child(col_box(
            "rk-lat",
            "延迟 / 峰值",
            format!("{lat_now} / {lat_peak}"),
            rgb("#38bdf8"),
            glass,
        ))
        .child(col_box(
            "rk-labs",
            "科技 / 增速",
            if let Some(r) = t.research_rate
                && r > 0.0
            {
                format!("{tech_txt} +{r:.1}%")
            } else {
                tech_txt
            },
            rgb("#fbbf24"),
            glass,
        ));

    viz_card(
        "viz-queue-sys",
        "科研队列 & 系统遥测",
        "QUEUE · MCP",
        rgb("#38bdf8"),
        col().w_full().gap(6.0).child(queue_row).child(stats_row),
        glass,
    )
}

fn col_box(key: &str, lbl: &str, val: String, col_val: Color, glass: bool) -> El {
    col()
        .key(key)
        .grow(1.0)
        .shrink()
        .px(7.0)
        .py(5.0)
        .radius(6.0)
        .fill(surface_col("#0b1320", glass, 0.56))
        .border(0.6, border_col("#1c2c42", glass, "#38bdf8", 0.24))
        .gap(2.0)
        .child(
            text(lbl)
                .font(TextStyle::new(9.0, 600.0).lh(11.5))
                .color(rgb("#94a3b8"))
                .truncate(),
        )
        .child(
            text(val)
                .font(TextStyle::new(10.5, 700.0).lh(13.5).mono())
                .color(col_val)
                .truncate(),
        )
}

fn mission_board_panel(t: &LiveTelemetryState, glass: bool) -> El {
    let mut list = col()
        .key("mission-list")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(6.0);

    if t.missions.is_empty() {
        list = list.child(
            col()
                .w_full()
                .grow(1.0)
                .center()
                .gap(5.0)
                .child(
                    text("主控任务板待命中")
                        .font(TextStyle::new(12.0, 700.0).lh(16.0))
                        .color(rgb("#94a3b8")),
                )
                .child(
                    text("仅记录主控上层战略目标与阶段里程碑，底层操作自动折叠统计。")
                        .font(TextStyle::new(10.5, 500.0).lh(14.5))
                        .color(rgb("#64748b"))
                        .wrap()
                        .w_full(),
                ),
        );
    } else {
        for (idx, m) in t.missions.iter().take(5).enumerate() {
            list = list.child(mission_row_card(idx, m, glass));
        }
    }

    let done_cnt = t
        .missions
        .iter()
        .filter(|m| m.status == MissionStatus::Done)
        .count();
    let badge = if t.missions.is_empty() {
        "MISSIONS".to_owned()
    } else {
        format!("已完成 {done_cnt}/{}", t.missions.len())
    };

    let total_ops: u32 = t.missions.iter().map(|m| m.ops_count).sum();
    let in_prog = t
        .missions
        .iter()
        .filter(|m| m.status == MissionStatus::InProgress)
        .count();
    let pending = t
        .missions
        .iter()
        .filter(|m| m.status == MissionStatus::Pending)
        .count();
    let overflow_n = t.missions.len().saturating_sub(5);
    let footer_txt = if overflow_n > 0 {
        format!("进行中 {in_prog} · 待执行 {pending} (+{overflow_n} 项排队) · 协同 {total_ops} 步")
    } else {
        format!("进行中 {in_prog} · 待执行 {pending} · 协同 {total_ops} 步")
    };
    let footer = row()
        .key("mission-footer")
        .w_full()
        .px(8.0)
        .py(5.0)
        .radius(6.0)
        .fill(surface_col("#0a1220", glass, 0.56))
        .border(0.6, border_col("#1c2b40", glass, "#a78bfa", 0.28))
        .gap(6.0)
        .center_y()
        .child(el().size(6.0, 6.0).radius(3.0).fill(rgb("#a78bfa")))
        .child(
            text(footer_txt)
                .font(TextStyle::new(9.5, 600.0).lh(12.5).mono())
                .color(rgb("#94a3b8"))
                .grow(1.0)
                .truncate(),
        )
        .child(
            text(t.last_timestamp.as_deref().unwrap_or("LIVE"))
                .font(TextStyle::new(9.5, 700.0).lh(12.5).mono())
                .color(rgb("#64748b")),
        );

    let board_body = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .justify_between()
        .gap(6.0)
        .child(list)
        .child(footer);

    viz_card(
        "mission-board",
        "主控任务板 · 上层目标",
        &badge,
        rgb("#a78bfa"),
        board_body,
        glass,
    )
}

fn mission_row_card(idx: usize, m: &MissionItem, glass: bool) -> El {
    let (accent, status_lbl, bg_hex) = match m.status {
        MissionStatus::InProgress => (rgb("#22d3ee"), "进行中", "#0f1e33"),
        MissionStatus::Done => (rgb("#10b981"), "已完成", "#0a141f"),
        MissionStatus::Blocked => (rgb("#ef4444"), "受阻", "#220e15"),
        MissionStatus::Pending => (rgb("#64748b"), "待执行", "#0b111c"),
    };
    let status_badge: El = match m.status {
        MissionStatus::InProgress => el()
            .size(7.0, 7.0)
            .radius(3.5)
            .fill(accent)
            .border(1.2, rgb("#a5f3fc")),
        MissionStatus::Pending => el()
            .size(7.0, 7.0)
            .radius(3.5)
            .border(1.3, accent),
        MissionStatus::Done => text("✓")
            .font(TextStyle::new(11.0, 800.0).lh(13.0).mono())
            .color(accent),
        MissionStatus::Blocked => text("!")
            .font(TextStyle::new(11.0, 800.0).lh(13.0).mono())
            .color(accent),
    };
    let bg = surface_col(bg_hex, glass, 0.62);

    let mut inner = col()
        .grow(1.0)
        .shrink()
        .gap(3.0)
        .child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(status_badge)
                .child(
                    text(&m.category)
                        .font(TextStyle::new(10.0, 700.0).lh(13.0))
                        .color(accent),
                )
                .child(el().grow(1.0))
                .child(
                    text(if let Some(p) = m.progress_pct {
                        format!("{status_lbl} {p}%")
                    } else if m.ops_count > 0 {
                        format!("{status_lbl} · {}步", m.ops_count)
                    } else {
                        status_lbl.to_owned()
                    })
                    .font(TextStyle::new(10.0, 700.0).lh(13.0).mono())
                    .color(accent),
                ),
        )
        .child(
            text(&m.title)
                .font(TextStyle::new(12.0, 700.0).lh(16.0))
                .color(if m.status == MissionStatus::Pending {
                    rgb("#94a3b8")
                } else {
                    rgb("#f1f5f9")
                })
                .wrap()
                .w_full(),
        );

    if let Some(ref d) = m.detail {
        inner = inner.child(
            text(d)
                .font(TextStyle::new(10.5, 500.0).lh(14.0))
                .color(rgb("#94a3b8"))
                .truncate()
                .w_full(),
        );
    }

    if m.status == MissionStatus::InProgress
        && let Some(p) = m.progress_pct
    {
        inner = inner.child(
            el()
                .w_full()
                .h(4.0)
                .radius(2.0)
                .clip_rounded(2.0)
                .fill(rgb("#162840"))
                .child(
                    el()
                        .w_frac((p as f32 / 100.0).clamp(0.05, 1.0))
                        .h(4.0)
                        .radius(2.0)
                        .fill(rgb("#22d3ee")),
                ),
        );
    }

    row()
        .key(format!("mis-{idx}"))
        .w_full()
        .px(9.0)
        .py(7.0)
        .radius(7.0)
        .fill(bg)
        .border(
            if m.status == MissionStatus::InProgress {
                1.0
            } else {
                0.6
            },
            if m.status == MissionStatus::InProgress {
                rgb("#22d3ee")
            } else {
                rgb("#1c2b40")
            },
        )
        .gap(7.0)
        .items_start()
        .child(
            el()
                .w(3.0)
                .h(if m.detail.is_some() { 34.0 } else { 22.0 })
                .radius(1.5)
                .fill(accent),
        )
        .child(inner)
}

/// Full-width bottom card: 5-lane real-time AI execution swimlane timeline with GPU aura rim.
fn swimlane_timeline_card(t: &LiveTelemetryState, glass: bool) -> El {
    let running = t.swimlanes.iter().filter(|s| s.status == "running").count();
    let badge = if running > 0 {
        format!("ACTIVE {running} · {} SPANS", t.swimlanes.len())
    } else if !t.swimlanes.is_empty() {
        format!("5 LANES · {} SPANS", t.swimlanes.len())
    } else {
        "5-LANE TIMELINE".into()
    };
    el()
        .key("viz-swimlane-wrap")
        .w_full()
        .radius(10.0)
        .child(
            el()
                .key("fx-swim-glow")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .radius(10.0)
                .effect(FX_SWIM_GLOW)
                .effect_bleed(9.0),
        )
        .child(viz_card(
            "viz-swimlane",
            "AI 协同执行泳道图 · 5-LANE SWIMLANE",
            &badge,
            rgb("#22d3ee"),
            charts::swimlane_chart(&t.swimlanes, 980.0, 82.0),
            glass,
        ))
}

fn legend_dot(col: Color, label: &str) -> El {
    row()
        .gap(5.0)
        .center_y()
        .child(el().size(7.0, 4.0).radius(2.0).fill(col))
        .child(
            text(label)
                .font(TextStyle::new(10.0, 600.0).lh(13.0))
                .color(rgb("#94a3b8")),
        )
}

fn viz_card(key: &str, title: &str, badge: &str, accent: Color, body: El, glass: bool) -> El {
    col()
        .key(key)
        .w_full()
        .radius(10.0)
        .clip_rounded(10.0)
        .fill(surface_col("#0b1322", glass, 0.72))
        .gradient(
            surface_col("#101a2d", glass, 0.74),
            surface_col("#090f1b", glass, 0.70),
        )
        .border(0.9, border_col("#1f304a", glass, "#38bdf8", 0.32))
        .child(
            row()
                .w_full()
                .px(10.0)
                .py(6.0)
                .fill(surface_col("#09101d", glass, 0.56))
                .border(0.5, border_col("#1a2940", glass, "#38bdf8", 0.22))
                .center_y()
                .gap(6.0)
                .child(el().size(6.5, 6.5).radius(3.25).fill(accent))
                .child(
                    text(title)
                        .font(TextStyle::new(11.0, 700.0).lh(14.0))
                        .color(rgb("#f1f5f9"))
                        .truncate()
                        .shrink(),
                )
                .child(el().grow(1.0))
                .child(
                    text(badge)
                        .font(TextStyle::new(9.5, 700.0).lh(12.0).mono())
                        .color(accent),
                ),
        )
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .padding(8.0)
                .gap(5.0)
                .child(body),
        )
}

// -----------------------------------------------------------------------------
// Esports Gameplay HUD Overlay (`?layout=overlay`) — Designed for live 1920x1080
// Factorio streams: leaves >78% center gameplay + native Factorio top-left/top-right
// UI + existing bottom-left MCP & bottom-right Claude cards 100% unobstructed!
// -----------------------------------------------------------------------------

fn overlay_hud_view(s: &DeckView<'_>) -> El {
    let t = s.telemetry;
    let glass = s.transparent_overlay;

    // 1. Top-Center Tactical Strip (clears 0..23.5% left Factorio panel+mod badges & 83.5..100% right minimap)
    let top_band = row()
        .key("ov-top-band")
        .w_full()
        .pt(12.0)
        .px(12.0)
        .child(el().w_frac(0.235))
        .child(
            col()
                .key("ov-top-center")
                .grow(1.0)
                .shrink()
                .gap(6.0)
                .child(overlay_top_strip(t, glass))
                .child(overlay_p0_strip(t, glass)),
        )
        .child(el().w_frac(0.165));

    // 2. Middle Gameplay Band: Left+Center (>84% width) 100% OPEN alpha=0;
    //    Right Wing (252px wide) docks neatly right beneath Factorio's top-right minimap
    //    and above bottom-right CLAUDE panel, adding flashy 5-axis radar, dual trend curves,
    //    top-3 production bars & live MCP ECG latency waveform!
    let middle_band = row()
        .key("ov-mid-band")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(el().grow(1.0)) // 100% transparent center gameplay viewport!
        .child(
            col()
                .key("ov-right-wing-slot")
                .w(268.0)
                .h_full()
                .min_h(0.0)
                .pr(12.0)
                .pt(330.0)
                .pb(28.0)
                .justify_start()
                .child(overlay_right_telemetry_wing(t, glass)),
        );

    // 3. Bottom-Center Floating 5-Lane Swimlane Pod (fits cleanly between bottom-left MCP & bottom-right Claude)
    let bottom_band = row()
        .key("ov-bot-band")
        .w_full()
        .pb(12.0)
        .px(10.0)
        .child(el().w_frac(0.335))
        .child(overlay_swimlane_pod(t, glass).grow(1.0).shrink())
        .child(el().w_frac(0.335));

    let root = col()
        .key("stream-overlay-hud")
        .w_full()
        .h_full()
        .min_h(0.0)
        .justify_between()
        .child(top_band)
        .child(middle_band)
        .child(bottom_band);

    if glass {
        root.fill(Color::TRANSPARENT)
    } else {
        col()
            .key("stream-overlay-solid")
            .w_full()
            .h_full()
            .fill(rgb("#070b13"))
            .child(
                el()
                    .key("fx-aurora-ov")
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .effect(FX_AURORA_BG),
            )
            .child(root)
    }
}

/// Sleek right-edge floating telemetry wing (256px wide, sits cleanly between Factorio's minimap and bottom-right CLAUDE):
/// 5-axis tactical radar + top power consumers + dual trend curves + top-3 localized prod bars + ECG latency waveform.
fn overlay_right_telemetry_wing(t: &LiveTelemetryState, glass: bool) -> El {
    // 5-axis factory strategic scores
    let s_power = (t.power_sat_pct.unwrap_or(100.0) as f32 / 100.0)
        * if t.stalled_boilers > 0 { 0.55 } else { 1.0 };
    let s_research = (t.research_pct.unwrap_or(50.0) as f32 / 100.0).max(0.25);
    let s_health = match (t.machines_working, t.machines_total) {
        (Some(w), Some(tot)) if tot > 0 => ((w as f32 / tot as f32) * 1.4).clamp(0.2, 1.0),
        _ => 0.6,
    };
    let s_throughput = if t.top_production.is_empty() {
        0.55
    } else {
        (1.0 - t.deficits.len() as f32 * 0.16).clamp(0.25, 1.0)
    };
    let s_latency = match t.last_duration_ms {
        Some(ms) if ms < 90 => 0.96,
        Some(ms) if ms < 200 => 0.80,
        Some(_) => 0.55,
        None => 0.90,
    };
    let radar_axes = [
        ("供电", s_power),
        ("产能", s_throughput),
        ("科研", s_research),
        ("运转", s_health),
        ("响应", s_latency),
    ];

    let pie_colors = [rgb("#fbbf24"), rgb("#38bdf8"), rgb("#10b981"), rgb("#a78bfa")];
    let mut top_cons = col().grow(1.0).shrink().gap(4.0);
    if t.power_consumers.is_empty() {
        top_cons = top_cons.child(
            text("耗电分布待采样")
                .font(TextStyle::new(9.0, 500.0).lh(12.0))
                .color(rgb("#64748b")),
        );
    } else {
        for (i, (name, mw)) in t.power_consumers.iter().take(4).enumerate() {
            let short = match name.as_str() {
                "electric-mining-drill" => "矿机",
                "assembling-machine-2" => "组装2",
                "assembling-machine-1" => "组装1",
                "assembling-machine-3" => "组装3",
                "inserter" | "fast-inserter" => "机械臂",
                "oil-refinery" => "炼油厂",
                "chemical-plant" => "化工厂",
                other => other,
            };
            let col_c = pie_colors[i % pie_colors.len()];
            top_cons = top_cons.child(
                row()
                    .key(format!("ov-pwc-{i}"))
                    .w_full()
                    .gap(4.0)
                    .center_y()
                    .child(el().size(5.5, 5.5).radius(1.5).fill(col_c))
                    .child(
                        text(short)
                            .font(TextStyle::new(9.0, 600.0).lh(11.5))
                            .color(rgb("#cbd5e1"))
                            .grow(1.0)
                            .truncate(),
                    )
                    .child(
                        text(fmt_mw(*mw))
                            .font(TextStyle::new(9.0, 700.0).lh(11.5).mono())
                            .color(col_c),
                    ),
            );
        }
    }

    let latest_mw = t.power_mw.map(fmt_mw).unwrap_or_else(|| "--".into());
    let latest_act = match (t.machines_working, t.machines_total) {
        (Some(w), Some(tot)) if tot > 0 => format!("{:.0}%", (w as f64 / tot as f64) * 100.0),
        _ => "--".into(),
    };

    let radar_trend_pod = el()
        .key("ov-wing-radar-wrap")
        .w_full()
        .radius(10.0)
        .child(
            el()
                .key("fx-ov-wing-glow")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .radius(10.0)
                .effect(FX_STAGE_GLOW)
                .effect_bleed(10.0),
        )
        .child(
            col()
                .key("ov-wing-radar-card")
                .w_full()
                .radius(10.0)
                .clip_rounded(10.0)
                .fill(surface_col("#0a1220", glass, 0.80))
                .gradient(
                    surface_col("#101c32", glass, 0.82),
                    surface_col("#080e1a", glass, 0.78),
                )
                .border(0.95, border_col("#1f3b5c", glass, "#38bdf8", 0.42))
                .child(
                    row()
                        .w_full()
                        .px(9.0)
                        .py(5.0)
                        .fill(surface_col("#080f1c", glass, 0.62))
                        .border(0.5, border_col("#1a2940", glass, "#38bdf8", 0.22))
                        .center_y()
                        .gap(5.0)
                        .child(el().size(6.0, 6.0).radius(3.0).fill(rgb("#38bdf8")))
                        .child(
                            text("战力雷达 & 趋势")
                                .font(TextStyle::new(10.0, 700.0).lh(13.0))
                                .color(rgb("#f1f5f9")),
                        )
                        .child(el().grow(1.0))
                        .child(
                            text("RADAR")
                                .font(TextStyle::new(8.5, 700.0).lh(11.0).mono())
                                .color(rgb("#38bdf8")),
                        ),
                )
                .child(
                    col()
                        .w_full()
                        .px(8.0)
                        .py(5.0)
                        .gap(4.0)
                        .child(
                            row()
                                .w_full()
                                .gap(6.0)
                                .center_y()
                                .child(charts::tactical_radar_chart(&radar_axes, 92.0))
                                .child(top_cons),
                        )
                        .child(charts::dual_trend_chart(
                            &t.power_history_mw,
                            rgb("#fbbf24"),
                            &t.active_ratio_history_pct,
                            rgb("#10b981"),
                            234.0,
                            34.0,
                        ))
                        .child(
                            row()
                                .w_full()
                                .gap(8.0)
                                .center_y()
                                .child(legend_dot(rgb("#fbbf24"), &latest_mw))
                                .child(legend_dot(rgb("#10b981"), &format!("运转 {latest_act}")))
                                .child(el().grow(1.0)),
                        ),
                ),
        );

    let lat_txt = t
        .last_duration_ms
        .map(|m| format!("{m}ms"))
        .unwrap_or_else(|| "--".into());
    let prod_ecg_pod = col()
        .key("ov-wing-prod-card")
        .w_full()
        .radius(10.0)
        .clip_rounded(10.0)
        .fill(surface_col("#0a1220", glass, 0.80))
        .gradient(
            surface_col("#101b2f", glass, 0.82),
            surface_col("#080e1a", glass, 0.78),
        )
        .border(0.95, border_col("#1f354a", glass, "#10b981", 0.38))
        .child(
            row()
                .w_full()
                .px(9.0)
                .py(5.0)
                .fill(surface_col("#080f1c", glass, 0.62))
                .border(0.5, border_col("#1a2940", glass, "#10b981", 0.22))
                .center_y()
                .gap(5.0)
                .child(el().size(6.0, 6.0).radius(3.0).fill(rgb("#10b981")))
                .child(
                    text("产耗平衡 & 脉冲")
                        .font(TextStyle::new(10.0, 700.0).lh(13.0))
                        .color(rgb("#f1f5f9")),
                )
                .child(el().grow(1.0))
                .child(
                    text(format!("{:.0}% · {lat_txt}", t.success_rate_pct()))
                        .font(TextStyle::new(8.5, 700.0).lh(11.0).mono())
                        .color(rgb("#34d399")),
                ),
        )
        .child(
            col()
                .w_full()
                .px(8.0)
                .py(5.0)
                .gap(4.5)
                .child(overlay_compact_prod_bars(&t.top_production))
                .child(charts::latency_waveform(&t.recent_latencies_ms, 234.0, 20.0)),
        );

    col()
        .key("ov-right-wing")
        .w_full()
        .gap(6.0)
        .child(radar_trend_pod)
        .child(prod_ecg_pod)
}

fn fmt_item_short_zh(name: &str) -> String {
    let lower = name.trim().to_ascii_lowercase();
    match lower.as_str() {
        "iron-plate" => "铁板".into(),
        "copper-plate" => "铜板".into(),
        "copper-cable" => "铜线".into(),
        "electronic-circuit" => "绿板".into(),
        "advanced-circuit" => "红板".into(),
        "processing-unit" => "蓝板".into(),
        "steel-plate" => "钢板".into(),
        "iron-gear-wheel" => "齿轮".into(),
        "coal" => "煤炭".into(),
        "iron-ore" => "铁矿".into(),
        "copper-ore" => "铜矿".into(),
        "stone" => "石矿".into(),
        "stone-brick" => "石砖".into(),
        "concrete" => "混凝土".into(),
        "refined-concrete" => "钢混".into(),
        "uranium-ore" => "铀矿".into(),
        "solid-fuel" => "固燃".into(),
        "plastic-bar" => "塑料".into(),
        "sulfur" => "硫磺".into(),
        "battery" => "电池".into(),
        "engine-unit" | "engin" => "内燃机".into(),
        "electric-engine-unit" => "电动机".into(),
        "flying-robot-frame" => "机架".into(),
        "construction-robot" => "建造机".into(),
        "logistic-robot" => "物流机".into(),
        "low-density-structure" => "轻结构".into(),
        "rocket-fuel" => "火箭燃".into(),
        "pipe" => "管道".into(),
        "pipe-to-ground" => "地下管".into(),
        "stone-wall" => "石墙".into(),
        "iron-stick" => "铁棍".into(),
        "transport-belt" => "黄带".into(),
        "fast-transport-belt" => "红带".into(),
        "express-transport-belt" => "蓝带".into(),
        "underground-belt" => "地下带".into(),
        "splitter" => "分流器".into(),
        "inserter" => "机械臂".into(),
        "fast-inserter" => "高速臂".into(),
        "long-handed-inserter" => "加长臂".into(),
        "bulk-inserter" => "集装臂".into(),
        "firearm-magazine" => "黄弹匣".into(),
        "piercing-rounds-magazine" => "红弹匣".into(),
        "grenade" => "手雷".into(),
        "repair-pack" => "维修包".into(),
        "roboport" => "指令塔".into(),
        "radar" => "雷达".into(),
        "boiler" => "锅炉".into(),
        "steam-engine" => "蒸汽机".into(),
        "solar-panel" => "太阳能".into(),
        "accumulator" => "蓄电池".into(),
        "gun-turret" => "机枪塔".into(),
        "laser-turret" => "激光塔".into(),
        "iron-chest" => "铁箱".into(),
        "steel-chest" => "钢箱".into(),
        "passive-provider-chest" => "红箱".into(),
        "storage-chest" => "黄箱".into(),
        "small-electric-pole" => "小电杆".into(),
        "medium-electric-pole" => "中电杆".into(),
        "big-electric-pole" => "大电杆".into(),
        "assembling-machine-1" => "一级机".into(),
        "assembling-machine-2" => "二级机".into(),
        "assembling-machine-3" => "三级机".into(),
        "electric-mining-drill" => "电矿机".into(),
        "steel-furnace" => "钢炉".into(),
        "electric-furnace" => "电炉".into(),
        "water" => "水".into(),
        "steam" => "蒸汽".into(),
        "crude-oil" | "crude" => "原油".into(),
        "petroleum-gas" | "petro" => "石油气".into(),
        "light-oil" | "light" => "轻油".into(),
        "heavy-oil" | "heavy" => "重油".into(),
        "sulfuric-acid" => "硫酸".into(),
        "lubricant" | "lubri" => "润滑油".into(),
        "automation-science-pack" => "红瓶".into(),
        "logistic-science-pack" => "绿瓶".into(),
        "military-science-pack" => "黑瓶".into(),
        "chemical-science-pack" => "蓝瓶".into(),
        "production-science-pack" => "紫瓶".into(),
        "utility-science-pack" => "黄瓶".into(),
        "space-science-pack" => "白瓶".into(),
        other => other.chars().take(6).collect(),
    }
}

fn overlay_compact_prod_bars(rows: &[factorio_mcp_telemetry::ProductionRow]) -> El {
    if rows.is_empty() {
        return text("等待实时产耗统计...")
            .font(TextStyle::new(9.5, 500.0).lh(12.5))
            .color(rgb("#64748b"));
    }
    let max_v = rows
        .iter()
        .take(3)
        .fold(1.0_f64, |acc, r| acc.max(r.produced_per_min).max(r.consumed_per_min));
    let mut list = col().w_full().gap(4.0);
    for (idx, r) in rows.iter().take(3).enumerate() {
        let p_frac = (r.produced_per_min / max_v).clamp(0.06, 1.0) as f32;
        let c_frac = (r.consumed_per_min / max_v).clamp(0.06, 1.0) as f32;
        let net_sign = if r.net_per_min >= 0.0 { "+" } else { "" };
        let (net_bg, net_bd, net_fg) = if r.net_per_min < -20.0 {
            (rgb("#2a1015"), rgb("#ef4444"), rgb("#fca5a5"))
        } else if r.net_per_min > 10.0 {
            (rgb("#0a241d"), rgb("#10b981"), rgb("#6ee7b7"))
        } else {
            (rgb("#141e30"), rgb("#3b5270"), rgb("#cbd5e1"))
        };
        list = list.child(
            row()
                .key(format!("ov-pr-{idx}"))
                .w_full()
                .gap(5.0)
                .center_y()
                .child(
                    text(fmt_item_short_zh(&r.name))
                        .font(TextStyle::new(9.5, 700.0).lh(12.0))
                        .color(rgb("#e2e8f0"))
                        .w(38.0)
                        .truncate(),
                )
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .gap(2.0)
                        .child(
                            el()
                                .w_full()
                                .h(3.5)
                                .radius(1.75)
                                .fill(rgb("#132033"))
                                .child(el().w_frac(p_frac).h(3.5).radius(1.75).fill(rgb("#10b981"))),
                        )
                        .child(
                            el()
                                .w_full()
                                .h(3.5)
                                .radius(1.75)
                                .fill(rgb("#132033"))
                                .child(
                                    el()
                                        .w_frac(c_frac)
                                        .h(3.5)
                                        .radius(1.75)
                                        .fill(if r.net_per_min < -20.0 { rgb("#ef4444") } else { rgb("#fbbf24") }),
                                ),
                        ),
                )
                .child(
                    row()
                        .px(4.5)
                        .py(1.0)
                        .radius(3.5)
                        .fill(net_bg)
                        .border(0.6, net_bd)
                        .child(
                            text(format!("{net_sign}{:.0}/m", r.net_per_min))
                                .font(TextStyle::new(8.5, 700.0).lh(11.0).mono())
                                .color(net_fg),
                        ),
                ),
        );
    }
    list
}

fn overlay_top_strip(t: &LiveTelemetryState, glass: bool) -> El {
    // Active Mission Compact Card with GPU Mission Aura + Beacon Radar + Shimmer Progress
    let active = t
        .missions
        .iter()
        .find(|m| m.status == MissionStatus::InProgress)
        .or_else(|| t.missions.first());

    let (cat, title, detail, pct) = if let Some(m) = active {
        (
            m.category.as_str(),
            m.title.as_str(),
            m.detail.as_deref().unwrap_or("主控自主协同推进中"),
            m.progress_pct,
        )
    } else if let Some(ref task) = t.agent_task {
        ("自主运行", task.as_str(), "主控实时调度", None)
    } else {
        ("主控中枢", "AI 工程师巡检待命中", "零作弊公平模式运行中", None)
    };

    let mut mis_col = col()
        .grow(1.0)
        .shrink()
        .gap(4.0)
        .child(
            row()
                .w_full()
                .gap(7.0)
                .center_y()
                .child(
                    row()
                        .size(11.0, 11.0)
                        .center()
                        .child(
                            el()
                                .key("fx-ov-beacon")
                                .absolute(1.0, 1.0)
                                .size(9.0, 9.0)
                                .radius(4.5)
                                .effect(FX_BEACON_RADAR)
                                .effect_bleed(12.0),
                        )
                        .child(el().size(7.0, 7.0).radius(3.5).fill(rgb("#10b981"))),
                )
                .child(
                    text("AI COMMAND")
                        .font(TextStyle::new(10.0, 800.0).lh(12.0).mono())
                        .color(rgb("#fbbf24")),
                )
                .child(pill(cat, rgb("#13253d"), rgb("#38bdf8"), rgb("#7dd3fc")))
                .child(if let (Some(ax), Some(ay)) = (t.agent_x, t.agent_y) {
                    let st = fmt_agent_state_zh(t.agent_state.as_deref().unwrap_or("online"));
                    pill(
                        &format!("AI ({ax:.0},{ay:.0}) {st}"),
                        rgb("#1a1630"),
                        rgb("#a78bfa"),
                        rgb("#ddd6fe"),
                    )
                } else {
                    el()
                })
                .child(el().grow(1.0))
                .child(if let Some(p) = pct {
                    text(format!("{p}%"))
                        .font(TextStyle::new(12.5, 800.0).lh(14.0).mono())
                        .color(rgb("#fbbf24"))
                } else {
                    text(t.last_timestamp.as_deref().unwrap_or("LIVE"))
                        .font(TextStyle::new(10.0, 700.0).lh(12.0).mono())
                        .color(rgb("#6ee7b7"))
                }),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    text(title)
                        .font(TextStyle::new(13.5, 800.0).lh(17.0))
                        .color(rgb("#f8fafc"))
                        .truncate()
                        .shrink(),
                )
                .child(
                    text(format!("· {detail}"))
                        .font(TextStyle::new(10.5, 500.0).lh(14.0))
                        .color(rgb("#94a3b8"))
                        .truncate()
                        .grow(1.0)
                        .shrink(),
                ),
        );

    if let Some(p) = pct {
        mis_col = mis_col.child(
            el()
                .w_full()
                .h(4.5)
                .radius(2.25)
                .clip_rounded(2.25)
                .fill(rgb("#102033"))
                .child(
                    el()
                        .w_frac((p as f32 / 100.0).clamp(0.04, 1.0))
                        .h(4.5)
                        .radius(2.25)
                        .fill(rgb("#22d3ee"))
                        .gradient(rgb("#06b6d4"), rgb("#fbbf24"))
                        .child(
                            el()
                                .key("fx-ov-shim")
                                .absolute(0.0, 0.0)
                                .w_full()
                                .h_full()
                                .radius(2.25)
                                .effect(FX_RESEARCH_SHIMMER),
                        ),
                ),
        );
    }

    let mission_card = row()
        .key("ov-mission-card")
        .grow(1.75)
        .shrink()
        .px(12.0)
        .py(8.0)
        .radius(10.0)
        .fill(surface_col("#0b1424", glass, 0.80))
        .gradient(
            surface_col("#122138", glass, 0.82),
            surface_col("#09101d", glass, 0.78),
        )
        .border(1.0, border_col("#254a6e", glass, "#38bdf8", 0.48))
        .child(
            el()
                .key("fx-ov-aura")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .radius(10.0)
                .effect(FX_MISSION_AURA)
                .effect_bleed(13.0),
        )
        .child(mis_col);

    // Compact Electric Power Core Capsule (with real FX_POWER_CHARGED / FX_POWER_CRISIS!)
    let pw_sat = t.power_sat_pct.unwrap_or(100.0);
    let pw_crisis = pw_sat < 95.0 || t.stalled_boilers > 0 || t.power_warnings > 0;
    let pw_accent = if pw_crisis { rgb("#ef4444") } else { rgb("#fbbf24") };
    let pw_val = t.power_mw.map(fmt_mw).unwrap_or_else(|| "-- MW".into());
    let pw_pct = if pw_crisis {
        pw_sat as f32
    } else {
        t.power_load_pct.unwrap_or(pw_sat) as f32
    };
    let pw_sub = if t.stalled_boilers > 0 {
        format!("! 锅炉缺煤 ×{}", t.stalled_boilers)
    } else if let Some(lp) = t.power_load_pct {
        format!("负载 {lp:.0}% · 满足 {pw_sat:.0}%")
    } else {
        "主网满供".into()
    };

    let power_capsule = row()
        .key("ov-power-cap")
        .w(196.0)
        .px(10.0)
        .py(7.0)
        .radius(10.0)
        .fill(surface_col("#0b1322", glass, 0.80))
        .gradient(
            surface_col("#152036", glass, 0.82),
            surface_col("#090f1b", glass, 0.78),
        )
        .border(
            1.0,
            if pw_crisis {
                rgb("#ef4444")
            } else {
                border_col("#3b2f1c", glass, "#fbbf24", 0.45)
            },
        )
        .gap(7.0)
        .center_y()
        .child(
            el()
                .key("fx-ov-power")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .radius(10.0)
                .effect(if pw_crisis { FX_POWER_CRISIS } else { FX_POWER_CHARGED })
                .effect_bleed(7.0),
        )
        .child(
            col()
                .grow(1.0)
                .shrink()
                .gap(2.0)
                .child(
                    row()
                        .gap(4.0)
                        .center_y()
                        .child(icon(&icons::BOLT, 11.5).color(pw_accent))
                        .child(
                            text("电网核心")
                                .font(TextStyle::new(9.5, 700.0).lh(12.0))
                                .color(rgb("#94a3b8")),
                        ),
                )
                .child(
                    text(pw_val)
                        .font(TextStyle::new(15.5, 800.0).lh(18.0).mono())
                        .color(rgb("#f8fafc"))
                        .truncate(),
                )
                .child(
                    text(pw_sub)
                        .font(TextStyle::new(9.0, 600.0).lh(11.5))
                        .color(if pw_crisis { rgb("#fca5a5") } else { rgb("#94a3b8") })
                        .truncate(),
                ),
        )
        .child(charts::radial_gauge(pw_pct, pw_accent, 42.0));

    // Compact Factory Pulse + Deficit Capsule
    let work = t.machines_working.unwrap_or(0);
    let tot = t.machines_total.unwrap_or(0);
    let stalled = t.machines_stalled.unwrap_or(0);
    let ghosts = t.ghosts.unwrap_or(0);
    let active_pct = if tot > 0 {
        format!("{:.0}%", (work as f64 / tot as f64) * 100.0)
    } else {
        "—".into()
    };
    let machine_slices = vec![
        ("运转".into(), work.max(0) as f64, rgb("#10b981")),
        ("停机".into(), stalled.max(0) as f64, rgb("#f59e0b")),
        ("虚影".into(), ghosts.max(0) as f64, rgb("#38bdf8")),
    ];
    let sorted_deficits = collect_sorted_deficits(t);
    let has_deficit = !sorted_deficits.is_empty();
    let health_sub = if let Some((slug, val)) = sorted_deficits.first() {
        format!("↓ {} {:.0}/m", fmt_item_short_zh(slug), val)
    } else {
        format!("运转 {work}/{tot} · 平衡")
    };

    let factory_capsule = row()
        .key("ov-factory-cap")
        .w(200.0)
        .px(10.0)
        .py(7.0)
        .radius(10.0)
        .fill(surface_col("#0b1322", glass, 0.80))
        .gradient(
            surface_col("#121e33", glass, 0.82),
            surface_col("#090f1b", glass, 0.78),
        )
        .border(1.0, border_col("#1f354a", glass, "#10b981", 0.40))
        .gap(7.0)
        .center_y()
        .child(
            col()
                .grow(1.0)
                .shrink()
                .gap(2.0)
                .child(
                    row()
                        .gap(4.0)
                        .center_y()
                        .child(icon(&icons::FACTORY, 11.5).color(rgb("#10b981")))
                        .child(
                            text("工厂运转")
                                .font(TextStyle::new(9.5, 700.0).lh(12.0))
                                .color(rgb("#94a3b8")),
                        ),
                )
                .child(
                    text(if tot > 0 {
                        format!("{work} / {tot}")
                    } else {
                        "待检".into()
                    })
                    .font(TextStyle::new(15.0, 800.0).lh(18.0).mono())
                    .color(rgb("#f8fafc"))
                    .truncate(),
                )
                .child(
                    text(health_sub)
                        .font(TextStyle::new(9.0, 600.0).lh(11.5).mono())
                        .color(if has_deficit {
                            rgb("#fca5a5")
                        } else {
                            rgb("#6ee7b7")
                        })
                        .truncate(),
                ),
        )
        .child(charts::donut_chart(&machine_slices, &active_pct, "运转", 42.0));

    row()
        .key("ov-top-row")
        .w_full()
        .gap(9.0)
        .items_stretch()
        .child(mission_card)
        .child(power_capsule)
        .child(factory_capsule)
}

/// Unified sorted deficit list (`<= -2.0/m`) across items, fluids, and top-bar `deficits`
/// so the top-bar factory capsule and bottom swimlane pills always agree.
fn collect_sorted_deficits(t: &LiveTelemetryState) -> Vec<(String, f64)> {
    let mut out: Vec<(String, f64)> = t
        .top_production
        .iter()
        .chain(t.top_fluids.iter())
        .filter(|r| r.net_per_min <= -2.0)
        .map(|r| (r.name.clone(), r.net_per_min))
        .collect();
    for def in &t.deficits {
        if let Some((slug, rest)) = def.split_once(' ') {
            let num_str = rest.trim().trim_end_matches("/m").trim();
            if let Ok(val) = num_str.parse::<f64>()
                && val <= -2.0
                && !out.iter().any(|(n, _)| n.eq_ignore_ascii_case(slug))
            {
                out.push((slug.to_owned(), val));
            }
        }
    }
    out.sort_by(|a, b| a.1.total_cmp(&b.1));
    out
}

fn overlay_p0_strip(t: &LiveTelemetryState, glass: bool) -> El {
    let Some(ref alert_txt) = t.alert_banner else {
        return el();
    };
    row()
        .key("ov-p0-alert")
        .w_full()
        .px(11.0)
        .py(5.0)
        .radius(8.0)
        .fill(surface_col("#290d14", glass, 0.86))
        .border(1.1, rgb("#ef4444"))
        .gap(7.0)
        .center_y()
        .child(
            el()
                .key("fx-ov-alert")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .radius(8.0)
                .effect(FX_ALERT_NEON)
                .effect_bleed(12.0),
        )
        .child(icon(&icons::ALERT, 13.0).color(rgb("#fca5a5")))
        .child(
            text("P0")
                .font(TextStyle::new(9.5, 800.0).lh(12.0).mono())
                .color(rgb("#ffffff")),
        )
        .child(
            text(alert_txt)
                .font(TextStyle::new(10.5, 700.0).lh(13.5))
                .color(rgb("#fee2e2"))
                .truncate()
                .grow(1.0)
                .shrink(),
        )
}

fn overlay_swimlane_pod(t: &LiveTelemetryState, glass: bool) -> El {
    let running = t.swimlanes.iter().filter(|s| s.status == "running").count();
    let lat_txt = t
        .last_duration_ms
        .map(|m| format!("{m}ms"))
        .unwrap_or_else(|| "—".into());
    let badge = if running > 0 {
        format!("ACTIVE {running} · {lat_txt}")
    } else {
        format!("{} SPANS · {lat_txt}", t.swimlanes.len())
    };

    let next_pending = t
        .missions
        .iter()
        .find(|m| m.status == MissionStatus::Pending)
        .map(|m| format!("下步: {}", m.title))
        .unwrap_or_else(|| format!("MCP 可用率 {:.1}% · 协同 {} 次", t.success_rate_pct(), t.total_calls));

    // Prioritize the worst negative deficits (across items, fluids, and top-bar deficits) using the
    // exact same <= -2/m helper as the top bar so all 3 panels agree and never show `0/m` as green/red.
    let mut chip_entries = collect_sorted_deficits(t);
    chip_entries.truncate(2);
    if chip_entries.len() < 2 {
        let mut surplus: Vec<&factorio_mcp_telemetry::ProductionRow> = t
            .top_production
            .iter()
            .filter(|r| r.net_per_min >= 1.0 && !chip_entries.iter().any(|(n, _)| n.eq_ignore_ascii_case(&r.name)))
            .collect();
        surplus.sort_by(|a, b| b.net_per_min.total_cmp(&a.net_per_min));
        for r in surplus {
            chip_entries.push((r.name.clone(), r.net_per_min));
            if chip_entries.len() >= 2 {
                break;
            }
        }
    }
    if chip_entries.len() < 2 {
        for r in &t.top_production {
            if r.net_per_min.abs() >= 1.0
                && !chip_entries.iter().any(|(n, _)| n.eq_ignore_ascii_case(&r.name))
            {
                chip_entries.push((r.name.clone(), r.net_per_min));
                if chip_entries.len() >= 2 {
                    break;
                }
            }
        }
    }
    let mut prod_chips = row().gap(5.0).center_y();
    for (name, net_per_min) in chip_entries {
        let short_n = fmt_item_short_zh(&name);
        let sign = if net_per_min >= 0.0 { "+" } else { "" };
        let (bg, bd, fg) = if net_per_min < -20.0 {
            (rgb("#2a1015"), rgb("#ef4444"), rgb("#fca5a5"))
        } else if net_per_min < -0.5 {
            (rgb("#291a10"), rgb("#f59e0b"), rgb("#fcd34d"))
        } else if net_per_min > 10.0 {
            (rgb("#0a241d"), rgb("#10b981"), rgb("#6ee7b7"))
        } else {
            (rgb("#141e30"), rgb("#3b5270"), rgb("#cbd5e1"))
        };
        prod_chips = prod_chips.child(pill(
            &format!("{short_n} {sign}{:.0}/m", net_per_min),
            bg,
            bd,
            fg,
        ));
    }

    el()
        .key("ov-swim-wrap")
        .w_full()
        .radius(10.0)
        .child(
            el()
                .key("fx-ov-swim-glow")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .radius(10.0)
                .effect(FX_SWIM_GLOW)
                .effect_bleed(10.0),
        )
        .child(
            col()
                .key("ov-swim-card")
                .w_full()
                .radius(10.0)
                .clip_rounded(10.0)
                .fill(surface_col("#0a1220", glass, 0.82))
                .gradient(
                    surface_col("#101b30", glass, 0.84),
                    surface_col("#080e1a", glass, 0.80),
                )
                .border(1.0, border_col("#1f3b5c", glass, "#22d3ee", 0.45))
                .child(
                    row()
                        .w_full()
                        .px(10.0)
                        .py(6.0)
                        .fill(surface_col("#080f1c", glass, 0.65))
                        .border(0.5, border_col("#1a2940", glass, "#38bdf8", 0.25))
                        .center_y()
                        .gap(6.0)
                        .child(el().size(6.5, 6.5).radius(3.25).fill(rgb("#22d3ee")))
                        .child(
                            text("AI 协同泳道")
                                .font(TextStyle::new(11.0, 700.0).lh(14.0))
                                .color(rgb("#f1f5f9")),
                        )
                        .child(el().grow(1.0))
                        .child(
                            text(badge)
                                .font(TextStyle::new(9.5, 700.0).lh(12.0).mono())
                                .color(rgb("#22d3ee")),
                        ),
                )
                .child(
                    col()
                        .w_full()
                        .px(8.0)
                        .py(6.0)
                        .gap(5.0)
                        .child(charts::swimlane_chart(&t.swimlanes, 540.0, 84.0))
                        .child(
                            row()
                                .w_full()
                                .gap(6.0)
                                .center_y()
                                .child(
                                    text(next_pending)
                                        .font(TextStyle::new(9.5, 600.0).lh(12.0))
                                        .color(rgb("#94a3b8"))
                                        .truncate()
                                        .grow(1.0)
                                        .shrink(),
                                )
                                .child(prod_chips),
                        ),
                ),
        )
}

// -----------------------------------------------------------------------------
// Single Slim Bottom Dock (`?layout=dock`) — Occupies only bottom ~175px!
// -----------------------------------------------------------------------------

fn bottom_dock_view(s: &DeckView<'_>, k: &Kit) -> El {
    let t = s.telemetry;
    let glass = s.transparent_overlay;

    let dock_row = row()
        .key("dock-row")
        .w_full()
        .px(14.0)
        .pb(12.0)
        .gap(9.0)
        .items_stretch()
        .child(
            col()
                .w(290.0)
                .gap(7.0)
                .child(overlay_top_strip_power_only(t, glass))
                .child(
                    viz_card(
                        "dock-prod",
                        "核心产耗 (1m)",
                        "PROD",
                        rgb("#10b981"),
                        if !t.top_production.is_empty() {
                            canvas::production_bars(k, &t.top_production, 3, 72.0)
                        } else {
                            text("等待产耗数据...")
                                .font(TextStyle::new(10.0, 500.0).lh(13.0))
                                .color(rgb("#64748b"))
                        },
                        glass,
                    )
                    .grow(1.0),
                ),
        )
        .child(
            col()
                .grow(1.5)
                .shrink()
                .gap(7.0)
                .child(active_mission_spotlight(t, glass))
                .child(swimlane_timeline_card(t, glass)),
        );

    let root = col()
        .key("stream-dock-view")
        .w_full()
        .h_full()
        .justify_between()
        .child(el().grow(1.0))
        .child(dock_row);

    if glass {
        root.fill(Color::TRANSPARENT)
    } else {
        root.fill(rgb("#070b13"))
    }
}

fn overlay_top_strip_power_only(t: &LiveTelemetryState, glass: bool) -> El {
    let pw_sat = t.power_sat_pct.unwrap_or(100.0);
    let pw_crisis = pw_sat < 95.0 || t.stalled_boilers > 0 || t.power_warnings > 0;
    let pw_accent = if pw_crisis { rgb("#ef4444") } else { rgb("#fbbf24") };
    let pw_val = t.power_mw.map(fmt_mw).unwrap_or_else(|| "-- MW".into());
    let pw_pct = if pw_crisis {
        pw_sat as f32
    } else {
        t.power_load_pct.unwrap_or(pw_sat) as f32
    };
    let work = t.machines_working.unwrap_or(0);
    let tot = t.machines_total.unwrap_or(0);

    row()
        .key("dock-power")
        .w_full()
        .px(10.0)
        .py(7.0)
        .radius(10.0)
        .fill(surface_col("#0b1322", glass, 0.80))
        .border(1.0, if pw_crisis { rgb("#ef4444") } else { border_col("#3b2f1c", glass, "#fbbf24", 0.45) })
        .gap(8.0)
        .center_y()
        .child(
            el()
                .key("fx-dock-power")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .radius(10.0)
                .effect(if pw_crisis { FX_POWER_CRISIS } else { FX_POWER_CHARGED })
                .effect_bleed(7.0),
        )
        .child(
            col()
                .grow(1.0)
                .gap(2.0)
                .child(
                    row()
                        .gap(4.0)
                        .center_y()
                        .child(icon(&icons::BOLT, 11.5).color(pw_accent))
                        .child(
                            text("电网核心 · 工厂运转")
                                .font(TextStyle::new(9.5, 700.0).lh(12.0))
                                .color(rgb("#94a3b8")),
                        ),
                )
                .child(
                    text(format!("{pw_val} · {work}/{tot}"))
                        .font(TextStyle::new(14.5, 800.0).lh(18.0).mono())
                        .color(rgb("#f8fafc")),
                ),
        )
        .child(charts::radial_gauge(pw_pct, pw_accent, 42.0))
}
