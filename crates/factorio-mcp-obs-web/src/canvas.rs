//! GPU-rendered 2D Factorio visuals for the Rune GUI (replacing raw ASCII text previews):
//! - Factorio CAD Blueprint Canvas (blueprint-blue grid + color-coded footprints + directional arrows + BOM swatches)
//! - Factorio Tactical Minimap Canvas (authentic minimap terrain/ore/building/fog colors + legend swatches)
//! - Structured Factory Health, BOM Shortage, Helmod Production, and Summary cards.

use std::collections::BTreeMap;

use factorio_mcp_telemetry::{
    AgentVisual, BlueprintVisual, BomVisual, CanvasEntity, HealthVisual, HelmodVisual, MapVisual,
    PowerVisual, ProductionRow, ProductionVisual, ResearchVisual, VisualPayload,
};
use rune::color::hex;
use rune::{Color, El, TextStyle, col, el, row, text};
use rune_kit::{Badge, BadgeVariant, Kit};

fn rgb(h: &str) -> Color {
    hex(h).expect("valid hex color")
}

/// Visual styling for a Factorio entity on the 2D Blueprint CAD canvas.
struct EntityPalette {
    fill: Color,
    border: Color,
    tag: &'static str,
    directional: bool,
    z_order: u8,
}

fn entity_palette(name: &str) -> EntityPalette {
    let n = name.to_ascii_lowercase();
    if n.contains("assembling-machine-3") {
        EntityPalette {
            fill: rgb("#1f7a68"),
            border: rgb("#5ce0c3"),
            tag: "AM3",
            directional: false,
            z_order: 3,
        }
    } else if n.contains("assembling-machine") || n.contains("electromagnetic-plant") || n.contains("foundry") {
        EntityPalette {
            fill: rgb("#1e6299"),
            border: rgb("#5cb8ff"),
            tag: if n.contains("-1") { "AM1" } else { "AM2" },
            directional: false,
            z_order: 3,
        }
    } else if n.contains("furnace") {
        EntityPalette {
            fill: rgb("#b35015"),
            border: rgb("#f59e42"),
            tag: "FUR",
            directional: false,
            z_order: 3,
        }
    } else if n.contains("chemical-plant") || n.contains("cryogenic") {
        EntityPalette {
            fill: rgb("#277549"),
            border: rgb("#5fe094"),
            tag: "CHM",
            directional: false,
            z_order: 3,
        }
    } else if n.contains("oil-refinery") || n.contains("centrifuge") {
        EntityPalette {
            fill: rgb("#6a3d9a"),
            border: rgb("#c084fc"),
            tag: if n.contains("centrifuge") { "CEN" } else { "REF" },
            directional: false,
            z_order: 3,
        }
    } else if n.contains("mining-drill") || n.contains("pumpjack") {
        EntityPalette {
            fill: rgb("#495f6e"),
            border: rgb("#9ab4c7"),
            tag: "DRL",
            directional: false,
            z_order: 3,
        }
    } else if n.contains("lab") {
        EntityPalette {
            fill: rgb("#2a7b88"),
            border: rgb("#67e8f9"),
            tag: "LAB",
            directional: false,
            z_order: 3,
        }
    } else if n.contains("beacon") {
        EntityPalette {
            fill: rgb("#7c3aed"),
            border: rgb("#c4b5fd"),
            tag: "BCN",
            directional: false,
            z_order: 3,
        }
    } else if n.contains("roboport") {
        EntityPalette {
            fill: rgb("#8a4b8f"),
            border: rgb("#e89df0"),
            tag: "ROB",
            directional: false,
            z_order: 3,
        }
    } else if n.contains("solar-panel") {
        EntityPalette {
            fill: rgb("#1d3d66"),
            border: rgb("#4f8bd6"),
            tag: "SOL",
            directional: false,
            z_order: 2,
        }
    } else if n.contains("accumulator") {
        EntityPalette {
            fill: rgb("#2e5770"),
            border: rgb("#67c8ff"),
            tag: "ACC",
            directional: false,
            z_order: 2,
        }
    } else if n.contains("turret") || n.contains("radar") {
        EntityPalette {
            fill: rgb("#9e3333"),
            border: rgb("#f87171"),
            tag: if n.contains("radar") { "RDR" } else { "TUR" },
            directional: false,
            z_order: 3,
        }
    } else if n.contains("electric-pole") || n.contains("substation") {
        EntityPalette {
            fill: rgb("#0f5e6e"),
            border: rgb("#38e4f5"),
            tag: "⚡",
            directional: false,
            z_order: 4,
        }
    } else if n.contains("inserter") {
        let (fill, border) = if n.contains("bulk") || n.contains("stack") {
            (rgb("#227a43"), rgb("#5ee08a"))
        } else if n.contains("fast") {
            (rgb("#29489e"), rgb("#7aa2ff"))
        } else if n.contains("long") {
            (rgb("#a6322b"), rgb("#f27970"))
        } else if n.contains("burner") {
            (rgb("#525d66"), rgb("#9aa7b3"))
        } else {
            (rgb("#b88614"), rgb("#ffd24d"))
        };
        EntityPalette {
            fill,
            border,
            tag: "",
            directional: true,
            z_order: 2,
        }
    } else if n.contains("belt") || n.contains("splitter") || n.contains("loader") {
        let (fill, border) = if n.contains("turbo") {
            (rgb("#288042"), rgb("#63e685"))
        } else if n.contains("express") {
            (rgb("#1b6ca8"), rgb("#5bc0ff"))
        } else if n.contains("fast") {
            (rgb("#a83228"), rgb("#f26d61"))
        } else {
            (rgb("#b58910"), rgb("#f7d046"))
        };
        EntityPalette {
            fill,
            border,
            tag: "",
            directional: true,
            z_order: 1,
        }
    } else if n.contains("chest") || n.contains("container") {
        let (fill, border) = if n.contains("requester") {
            (rgb("#2264a3"), rgb("#63b8ff"))
        } else if n.contains("provider") {
            (rgb("#a8342d"), rgb("#f57c73"))
        } else if n.contains("storage") {
            (rgb("#a88418"), rgb("#f5cf51"))
        } else if n.contains("buffer") {
            (rgb("#24804a"), rgb("#5fe094"))
        } else {
            (rgb("#636e78"), rgb("#aebbc7"))
        };
        EntityPalette {
            fill,
            border,
            tag: "BOX",
            directional: false,
            z_order: 2,
        }
    } else if n.contains("pipe") || n.contains("storage-tank") || n.contains("pump") {
        EntityPalette {
            fill: rgb("#526473"),
            border: rgb("#9fb5c7"),
            tag: if n.contains("tank") { "TNK" } else { "" },
            directional: false,
            z_order: 1,
        }
    } else if n.contains("combinator") {
        EntityPalette {
            fill: rgb("#5d4b8a"),
            border: rgb("#b79ced"),
            tag: "C",
            directional: true,
            z_order: 2,
        }
    } else {
        EntityPalette {
            fill: rgb("#4b5866"),
            border: rgb("#8c9dad"),
            tag: "",
            directional: false,
            z_order: 2,
        }
    }
}

fn dir_arrow(dir: i64) -> &'static str {
    match dir.rem_euclid(16) {
        0..=1 | 15 => "▲",
        2..=5 => "▶",
        6..=9 => "▼",
        _ => "◀",
    }
}

/// Dispatch any `VisualPayload` to its dedicated GPU-rendered 2D canvas or structured card.
pub fn render_visual_payload(
    k: &Kit,
    payload: Option<&VisualPayload>,
    fallback_text: &str,
    board_w: f32,
    board_h: f32,
) -> El {
    let c = &k.c;
    match payload {
        Some(VisualPayload::Blueprint(bv)) => blueprint_canvas(k, bv, board_w, board_h),
        Some(VisualPayload::Map(mv)) => map_canvas(k, mv, board_w, board_h),
        Some(VisualPayload::Health(hv)) => health_card(k, hv),
        Some(VisualPayload::Bom(bv)) => bom_card(k, bv),
        Some(VisualPayload::Helmod(hv)) => helmod_card(k, hv),
        Some(VisualPayload::Production(pv)) => production_card(k, pv),
        Some(VisualPayload::Power(pw)) => power_card(k, pw),
        Some(VisualPayload::Research(rs)) => research_card(k, rs),
        Some(VisualPayload::Agent(ag)) => agent_card(k, ag),
        Some(VisualPayload::Summary { items }) => summary_card(k, items),
        None => {
            if fallback_text.is_empty() {
                col()
                    .key("stage-empty")
                    .w_full()
                    .h(board_h)
                    .center()
                    .gap(8.0)
                    .radius(k.radius.md)
                    .fill(rgb("#0b1520"))
                    .border(0.75, rgb("#1d354d"))
                    .child(
                        text("2D 工程与战术可视化舞台已就绪")
                            .font(k.ty.ui_medium)
                            .color(rgb("#7ab3e0")),
                    )
                    .child(
                        text("当 AI 读取地图、执行体检、规划 Helmod 或生成蓝图时，将实时渲染 2D 矢量工程图。")
                            .font(k.ty.small)
                            .color(c.text_faint),
                    )
            } else {
                col()
                    .key("stage-fallback")
                    .w_full()
                    .padding(12.0)
                    .radius(k.radius.md)
                    .fill(c.bg_deep)
                    .border(0.5, c.border_base)
                    .child(
                        text(fallback_text)
                            .font(k.ty.small)
                            .color(c.text_muted)
                            .wrap()
                            .w_full(),
                    )
            }
        }
    }
}

/// Compact embedded 2D stage renderer for the Livestream Command Deck (omits duplicate card header
/// and stretches cleanly across the full column width with tight legend chips).
pub fn render_stage_2d_compact(
    k: &Kit,
    payload: &VisualPayload,
    board_w: f32,
    board_h: f32,
) -> El {
    match payload {
        VisualPayload::Blueprint(bv) => blueprint_canvas_inner(k, bv, board_w, board_h, true),
        VisualPayload::Map(mv) => map_canvas_inner(k, mv, board_w, board_h, true),
        other => render_visual_payload(k, Some(other), "", board_w, board_h),
    }
}

/// GPU-rendered Factorio CAD Blueprint Canvas (blueprint-blue drafting board + footprints + legend).
pub fn blueprint_canvas(k: &Kit, bv: &BlueprintVisual, board_w: f32, board_h: f32) -> El {
    blueprint_canvas_inner(k, bv, board_w, board_h, false)
}

fn blueprint_canvas_inner(
    k: &Kit,
    bv: &BlueprintVisual,
    board_w: f32,
    board_h: f32,
    compact: bool,
) -> El {
    let c = &k.c;
    let bw = bv.width.max(1) as f32;
    let bh = bv.height.max(1) as f32;

    let pad_x = if compact { 12.0 } else { 20.0 };
    let pad_top = if compact { 26.0 } else { 32.0 };
    let pad_bot = if compact { 10.0 } else { 14.0 };
    let avail_w = (board_w - pad_x * 2.0).max(80.0);
    let avail_h = (board_h - pad_top - pad_bot).max(80.0);
    let cell = (avail_w / bw).min(avail_h / bh).clamp(8.0, 44.0);
    let grid_w = bw * cell;
    let grid_h = bh * cell;
    let ox = ((board_w - grid_w) * 0.5).floor();
    let oy = (pad_top + (avail_h - grid_h) * 0.5).floor();

    let mut board = el()
        .key("bp-cad-board")
        .w(board_w)
        .h(board_h)
        .radius(8.0)
        .clip_rounded(8.0)
        .fill(rgb("#0b1c2e"))
        .gradient(rgb("#0e253d"), rgb("#081524"))
        .border(1.0, rgb("#204d78"));

    // Subtle CAD gridlines (capped so huge blueprints stay crisp and fast)
    let grid_step = if bw.max(bh) > 36.0 {
        4
    } else if bw.max(bh) > 20.0 {
        2
    } else {
        1
    };
    for gx in (0..=bv.width).step_by(grid_step) {
        let px = ox + gx as f32 * cell;
        let is_edge = gx == 0 || gx == bv.width;
        board = board.child(
            el()
                .key(format!("gx-{gx}"))
                .absolute(px, oy)
                .size(1.0, grid_h)
                .fill(if is_edge { rgb("#2a6399") } else { rgb("#153554") }),
        );
    }
    for gy in (0..=bv.height).step_by(grid_step) {
        let py = oy + gy as f32 * cell;
        let is_edge = gy == 0 || gy == bv.height;
        board = board.child(
            el()
                .key(format!("gy-{gy}"))
                .absolute(ox, py)
                .size(grid_w, 1.0)
                .fill(if is_edge { rgb("#2a6399") } else { rgb("#153554") }),
        );
    }

    // Sort entities by z_order so machines/poles render cleanly above belts/pipes
    let mut ordered: Vec<(usize, &CanvasEntity, EntityPalette)> = bv
        .entities
        .iter()
        .enumerate()
        .map(|(i, e)| (i, e, entity_palette(&e.name)))
        .collect();
    ordered.sort_by_key(|(_, _, p)| p.z_order);

    for (idx, ent, pal) in ordered {
        let inset = if cell >= 16.0 { 1.5 } else { 0.5 };
        let px = ox + ent.x * cell + inset;
        let py = oy + ent.y * cell + inset;
        let pw = (ent.w * cell - inset * 2.0).max(4.0);
        let ph = (ent.h * cell - inset * 2.0).max(4.0);
        let radius = if ent.name.contains("electric-pole") {
            (pw.min(ph) * 0.45).min(12.0)
        } else if cell >= 18.0 {
            4.0
        } else {
            2.0
        };

        let mut tile = row()
            .key(format!("ent-{idx}"))
            .absolute(px, py)
            .size(pw, ph)
            .center()
            .radius(radius)
            .fill(pal.fill)
            .border(if cell >= 14.0 { 1.25 } else { 0.75 }, pal.border);

        if pal.directional && pw >= 11.0 && ph >= 11.0 {
            let arrow_sz = (pw.min(ph) * 0.52).clamp(8.0, 15.0);
            tile = tile.child(
                text(dir_arrow(ent.dir))
                    .font(TextStyle::new(arrow_sz, 700.0).lh(arrow_sz + 1.0))
                    .color(rgb("#ffffff")),
            );
        } else if !pal.tag.is_empty() && pw >= 18.0 && ph >= 16.0 {
            let tag_sz = if pw >= 44.0 { 11.0 } else { 9.0 };
            if let Some(ref rec) = ent.recipe
                && pw >= 56.0
                && ph >= 48.0
            {
                let max_chars = ((pw - 10.0) / 5.5).clamp(8.0, 20.0) as usize;
                let short_rec: String = if rec.chars().count() > max_chars {
                    format!("{}…", rec.chars().take(max_chars.saturating_sub(1)).collect::<String>())
                } else {
                    rec.clone()
                };
                tile = tile.child(
                    col()
                        .center()
                        .gap(2.0)
                        .child(
                            text(pal.tag)
                                .font(TextStyle::new(12.0, 700.0).lh(14.0))
                                .color(rgb("#ffffff")),
                        )
                        .child(
                            text(short_rec)
                                .font(TextStyle::new(9.5, 500.0).lh(11.0))
                                .color(rgb("#d8ecff")),
                        ),
                );
            } else {
                tile = tile.child(
                    text(pal.tag)
                        .font(TextStyle::new(tag_sz, 700.0).lh(tag_sz + 2.0))
                        .color(rgb("#ffffff")),
                );
            }
        }
        board = board.child(tile);
    }

    // Subtle CAD corner HUD stamp
    board = board.child(
        row()
            .key("bp-cad-stamp")
            .absolute(8.0, 6.0)
            .px(6.0)
            .py(2.0)
            .radius(4.0)
            .fill(rgb("#07131f"))
            .border(0.5, rgb("#1e4970"))
            .child(
                text(format!("CAD · {}×{} 格 · {} 实体", bv.width, bv.height, bv.entities.len()))
                    .font(TextStyle::new(10.0, 600.0).lh(13.0).mono())
                    .color(rgb("#7cc4fa")),
            ),
    );

    // Color-coded legend + BOM count chips
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    if !bv.bom.is_empty() {
        for (name, cnt) in &bv.bom {
            *counts.entry(name.clone()).or_insert(0) += *cnt;
        }
    } else {
        for e in &bv.entities {
            *counts.entry(e.name.clone()).or_insert(0) += 1;
        }
    }

    let max_leg = if compact { 4 } else { 12 };
    let mut legend = row().key("bp-legend").w_full().gap(if compact { 5.0 } else { 6.0 }).flex_wrap();
    for (idx, (name, cnt)) in counts.iter().take(max_leg).enumerate() {
        let pal = entity_palette(name);
        legend = legend.child(
            row()
                .key(format!("leg-{idx}"))
                .px(if compact { 6.5 } else { 8.0 })
                .py(if compact { 2.5 } else { 4.0 })
                .radius(k.radius.sm)
                .fill(c.bg_deep)
                .border(0.5, c.border_base)
                .gap(5.0)
                .center_y()
                .child(
                    el()
                        .size(if compact { 8.5 } else { 10.0 }, if compact { 8.5 } else { 10.0 })
                        .radius(2.0)
                        .fill(pal.fill)
                        .border(1.0, pal.border),
                )
                .child(
                    text(name)
                        .font(TextStyle::new(if compact { 10.0 } else { 11.5 }, 500.0).lh(13.0))
                        .color(c.text_base),
                )
                .child(
                    text(format!("×{cnt}"))
                        .font(TextStyle::new(if compact { 10.0 } else { 11.0 }, 700.0).lh(13.0).mono())
                        .color(c.text_accent),
                ),
        );
    }

    if compact {
        return col()
            .key("bp-canvas-wrap")
            .w_full()
            .gap(6.0)
            .child(row().w_full().center().child(board))
            .child(legend);
    }

    col()
        .key("bp-canvas-wrap")
        .w_full()
        .gap(10.0)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(text(&bv.label).font(k.ty.ui_medium).color(c.text_base).truncate())
                .child(Badge::new(format!("{}×{}", bv.width, bv.height)).build(k))
                .child(Badge::new(format!("{} 实体", bv.entities.len())).variant(BadgeVariant::Accent).build(k))
                .child(el().grow(1.0))
                .child(
                    text(format!("原点 ({:.0}, {:.0})", bv.left, bv.top))
                        .font(k.ty.small)
                        .color(c.text_faint),
                ),
        )
        .child(row().w_full().center().child(board))
        .child(legend)
}

/// Factorio-authentic minimap tile color for each cell character emitted by `render_map.lua`.
fn map_tile_style(ch: char) -> (Color, Option<Color>, Option<&'static str>) {
    match ch {
        '.' => (rgb("#1c2229"), None, None),
        ',' => (rgb("#2f3740"), None, None),
        '~' => (rgb("#1a5b85"), Some(rgb("#2474a6")), None),
        '!' => (rgb("#d64224"), Some(rgb("#ff7b54")), None),
        'i' => (rgb("#5a9bd4"), Some(rgb("#8ac0f0")), None),
        'c' => (rgb("#d9732b"), Some(rgb("#f5a264")), None),
        'k' => (rgb("#31353d"), Some(rgb("#525966")), None),
        's' => (rgb("#b09e66"), Some(rgb("#cfc08f")), None),
        'u' => (rgb("#2ecc53"), Some(rgb("#6ef08b")), None),
        'o' => (rgb("#9b42c2"), Some(rgb("#cc78f2")), None),
        't' => (rgb("#276e41"), Some(rgb("#3b9c5e")), None),
        '|' | 'r' => (rgb("#656f78"), Some(rgb("#8d99a3")), None),
        '^' => (rgb("#d4a411"), Some(rgb("#ffe066")), Some("▲")),
        '>' => (rgb("#d4a411"), Some(rgb("#ffe066")), Some("▶")),
        'v' => (rgb("#d4a411"), Some(rgb("#ffe066")), Some("▼")),
        '<' => (rgb("#d4a411"), Some(rgb("#ffe066")), Some("◀")),
        '?' => (rgb("#080a0d"), Some(rgb("#141921")), None),
        '@' => (rgb("#00d8f5"), Some(rgb("#99f6ff")), Some("●")),
        'x' => (rgb("#d63031"), Some(rgb("#ff7675")), None),
        ch if ch.is_ascii_uppercase() => {
            // Distinct warm Factorio building shades per uppercase letter
            let palette = [
                (rgb("#e58e26"), rgb("#ffc575")),
                (rgb("#2b7cb8"), rgb("#70c2ff")),
                (rgb("#369963"), rgb("#7ee8ae")),
                (rgb("#8e52b5"), rgb("#d09cf2")),
                (rgb("#c75338"), rgb("#ff9982")),
            ];
            let idx = (ch as usize - 'A' as usize) % palette.len();
            let (f, b) = palette[idx];
            (f, Some(b), None)
        }
        _ => (rgb("#27303a"), None, None),
    }
}

/// GPU-rendered Factorio Tactical Minimap Canvas (colored terrain, ores, machines, fog-of-war).
pub fn map_canvas(k: &Kit, mv: &MapVisual, board_w: f32, board_h: f32) -> El {
    map_canvas_inner(k, mv, board_w, board_h, false)
}

fn map_canvas_inner(
    k: &Kit,
    mv: &MapVisual,
    board_w: f32,
    board_h: f32,
    compact: bool,
) -> El {
    let c = &k.c;
    let raw_h = mv.rows.len().max(1);
    let raw_w = mv
        .rows
        .iter()
        .map(|r| r.chars().count())
        .max()
        .unwrap_or(mv.width)
        .max(1);

    // Downsample stride if map is very large so GPU quad count stays snappy (< 2500)
    let stride = ((raw_w.max(raw_h) + 41) / 42).max(1);
    let disp_w = (raw_w + stride - 1) / stride;
    let disp_h = (raw_h + stride - 1) / stride;

    let pad_x = if compact { 12.0 } else { 18.0 };
    let pad_top = if compact { 26.0 } else { 32.0 };
    let pad_bot = if compact { 10.0 } else { 14.0 };
    let avail_w = (board_w - pad_x * 2.0).max(80.0);
    let avail_h = (board_h - pad_top - pad_bot).max(80.0);
    let cell = (avail_w / disp_w as f32)
        .min(avail_h / disp_h as f32)
        .clamp(4.0, 26.0);
    let map_w = disp_w as f32 * cell;
    let map_h = disp_h as f32 * cell;
    let ox = ((board_w - map_w) * 0.5).floor();
    let oy = (pad_top + (avail_h - map_h) * 0.5).floor();

    let mut board = el()
        .key("map-radar-board")
        .w(board_w)
        .h(board_h)
        .radius(8.0)
        .clip_rounded(8.0)
        .fill(rgb("#0b0f14"))
        .border(1.0, rgb("#2b3845"));

    // Charted terrain backdrop behind non-empty cells
    board = board.child(
        el()
            .key("map-backdrop")
            .absolute(ox, oy)
            .size(map_w, map_h)
            .fill(rgb("#191f26"))
            .border(0.75, rgb("#2f3e4d")),
    );

    let grid_rows: Vec<Vec<char>> = mv.rows.iter().map(|r| r.chars().collect()).collect();
    for (dr, r_idx) in (0..raw_h).step_by(stride).enumerate() {
        let row_chars = &grid_rows[r_idx];
        for (dc, c_idx) in (0..raw_w).step_by(stride).enumerate() {
            let ch = row_chars.get(c_idx).copied().unwrap_or('.');
            if ch == '.' {
                continue; // backdrop already shows charted ground cleanly!
            }
            let (fill, border, glyph) = map_tile_style(ch);
            let gap = if cell >= 10.0 { 1.0 } else { 0.0 };
            let px = ox + dc as f32 * cell + gap * 0.5;
            let py = oy + dr as f32 * cell + gap * 0.5;
            let sz = (cell - gap).max(2.0);

            let mut tile = row()
                .key(format!("mt-{dr}-{dc}"))
                .absolute(px, py)
                .size(sz, sz)
                .center()
                .radius(if cell >= 12.0 { 2.0 } else { 0.5 })
                .fill(fill);
            if let Some(bc) = border {
                tile = tile.border(if cell >= 12.0 { 0.75 } else { 0.5 }, bc);
            }
            if let Some(g) = glyph
                && cell >= 12.0
            {
                let gsz = (cell * 0.55).clamp(7.0, 11.0);
                tile = tile.child(
                    text(g)
                        .font(TextStyle::new(gsz, 700.0).lh(gsz + 1.0))
                        .color(rgb("#ffffff")),
                );
            }
            board = board.child(tile);
        }
    }

    // Radar corner HUD stamp
    board = board.child(
        row()
            .key("map-hud")
            .absolute(8.0, 6.0)
            .px(6.0)
            .py(2.0)
            .radius(4.0)
            .fill(rgb("#0b0f14"))
            .border(0.5, rgb("#2e4052"))
            .child(
                text(format!(
                    "RADAR · {} · ({}, {}) · {}×{}",
                    mv.surface, mv.origin_x, mv.origin_y, mv.width, mv.height
                ))
                .font(TextStyle::new(10.0, 600.0).lh(13.0).mono())
                .color(rgb("#e5a84b")),
            ),
    );

    // Color-coded legend chips
    let mut legend_items: Vec<(char, String)> = Vec::new();
    for (sym, lbl) in &mv.legend {
        if let Some(ch) = sym.chars().next() {
            legend_items.push((ch, lbl.clone()));
        }
    }
    if legend_items.is_empty() {
        legend_items = vec![
            ('i', "铁矿".into()),
            ('c', "铜矿".into()),
            ('~', "水域".into()),
            ('t', "树木".into()),
            ('>', "传送带 / 机械臂".into()),
            ('A', "建筑设备".into()),
            ('?', "未探索迷雾".into()),
        ];
    }

    let max_leg = if compact { 7 } else if board_h <= 160.0 { 6 } else { 12 };
    let mut legend = row().key("map-legend").w_full().gap(if compact { 4.5 } else { 5.0 }).flex_wrap();
    for (idx, (ch, lbl)) in legend_items.iter().take(max_leg).enumerate() {
        let (fill, border, _) = map_tile_style(*ch);
        legend = legend.child(
            row()
                .key(format!("ml-{idx}"))
                .px(if compact { 6.0 } else { 8.0 })
                .py(if compact { 2.5 } else { 4.0 })
                .radius(k.radius.sm)
                .fill(c.bg_deep)
                .border(0.5, c.border_base)
                .gap(4.5)
                .center_y()
                .child(
                    el()
                        .size(if compact { 8.5 } else { 10.0 }, if compact { 8.5 } else { 10.0 })
                        .radius(2.0)
                        .fill(fill)
                        .border(1.0, border.unwrap_or(fill)),
                )
                .child(
                    text(lbl)
                        .font(TextStyle::new(if compact { 10.0 } else { 11.5 }, 500.0).lh(13.0))
                        .color(c.text_base),
                ),
        );
    }

    if compact {
        return col()
            .key("map-canvas-wrap")
            .w_full()
            .gap(6.0)
            .child(row().w_full().center().child(board))
            .child(legend);
    }

    col()
        .key("map-canvas-wrap")
        .w_full()
        .gap(10.0)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(text(format!("战术小地图 · {}", mv.surface)).font(k.ty.ui_medium).color(c.text_base))
                .child(Badge::new(format!("{}×{} 格", mv.width, mv.height)).build(k))
                .child(Badge::new("严格遵守战争迷雾").variant(BadgeVariant::Subtle).build(k)),
        )
        .child(row().w_full().center().child(board))
        .child(legend)
}

/// Structured Factory Health Card (working ratio bar + bottleneck breakdown).
pub fn health_card(k: &Kit, hv: &HealthVisual) -> El {
    let c = &k.c;
    let total = hv.total.max(1) as f32;
    let pct = ((hv.working as f32 / total) * 100.0).clamp(0.0, 100.0);
    let bar_w = 420.0_f32;
    let work_w = (bar_w * (pct / 100.0)).max(2.0);

    let kpi = |key: &str, lbl: &str, val: String, col_val: Color| -> El {
        col()
            .key(key)
            .grow(1.0)
            .shrink()
            .px(10.0)
            .py(8.0)
            .radius(k.radius.md)
            .fill(c.bg_deep)
            .border(0.5, c.border_base)
            .gap(2.0)
            .child(text(lbl).font(k.ty.small).color(c.text_faint))
            .child(text(val).font(TextStyle::new(15.0, 700.0).lh(20.0)).color(col_val))
    };

    let mut card = col()
        .key("health-card")
        .w_full()
        .gap(12.0)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(text(format!("表面 {} · 工厂健康度", hv.surface)).font(k.ty.ui_medium).color(c.text_base))
                .child(el().grow(1.0))
                .child(
                    text(format!("运转率 {pct:.1}%"))
                        .font(TextStyle::new(14.0, 700.0).lh(18.0))
                        .color(if pct >= 80.0 { c.success.icon } else { c.warning.icon }),
                ),
        )
        .child(
            el()
                .w(bar_w)
                .h(12.0)
                .radius(6.0)
                .clip_rounded(6.0)
                .fill(rgb("#2b1f18"))
                .border(0.5, c.border_base)
                .child(
                    el()
                        .absolute(0.0, 0.0)
                        .size(work_w, 12.0)
                        .fill(if pct >= 80.0 { c.success.icon } else { c.bg_accent }),
                ),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(kpi("hk-w", "运行中", format!("{}", hv.working), c.success.icon))
                .child(kpi("hk-s", "停机设备", format!("{}", hv.stalled), c.warning.icon))
                .child(kpi("hk-g", "待建虚影", format!("{}", hv.ghosts), c.text_accent))
                .child(kpi(
                    "hk-d",
                    "受损 / 供电告警",
                    format!("{} / {}", hv.damaged, hv.power_warnings),
                    if hv.damaged > 0 || hv.power_warnings > 0 { c.danger.icon } else { c.text_muted },
                )),
        );

    if !hv.issues.is_empty() {
        let max_cnt = hv.issues.iter().map(|(_, n)| *n).max().unwrap_or(1).max(1) as f32;
        let mut list = col().key("health-issues").w_full().gap(6.0);
        for (idx, (reason, cnt)) in hv.issues.iter().enumerate() {
            let bw = (180.0 * (*cnt as f32 / max_cnt)).max(8.0);
            list = list.child(
                row()
                    .key(format!("hi-{idx}"))
                    .w_full()
                    .px(10.0)
                    .py(6.0)
                    .radius(k.radius.sm)
                    .fill(c.bg_deep)
                    .gap(10.0)
                    .center_y()
                    .child(text(reason).font(k.ty.small_medium).color(c.text_base).w(150.0).truncate())
                    .child(
                        el()
                            .w(180.0)
                            .h(8.0)
                            .radius(4.0)
                            .fill(c.layer_03)
                            .child(el().absolute(0.0, 0.0).size(bw, 8.0).radius(4.0).fill(c.bg_accent)),
                    )
                    .child(el().grow(1.0))
                    .child(text(format!("{cnt} 台")).font(k.ty.small_medium).color(c.text_accent)),
            );
        }
        card = card.child(list);
    }
    card
}

/// Structured BOM Shortage Card (for both Livestream Stage & Blueprint view).
pub fn bom_card(k: &Kit, bv: &BomVisual) -> El {
    let c = &k.c;
    let mut card = col().key("bom-card").w_full().gap(10.0);

    card = card.child(
        row()
            .w_full()
            .px(12.0)
            .py(8.0)
            .radius(k.radius.md)
            .fill(if bv.ready { c.success.bg } else { c.warning.bg })
            .border(0.75, if bv.ready { c.success.icon } else { c.warning.icon })
            .gap(8.0)
            .center_y()
            .child(
                text(if bv.ready {
                    "✓ 物流网络库存充足，可直接粘贴蓝图施工"
                } else {
                    "⚠ 物流网络缺少部分施工物料"
                })
                .font(k.ty.ui_medium)
                .color(if bv.ready { c.success.icon } else { c.warning.icon }),
            ),
    );

    if !bv.missing.is_empty() {
        let mut rows = col().key("bom-missing").w_full().gap(6.0);
        for (idx, m) in bv.missing.iter().enumerate() {
            let ratio = if m.required > 0 {
                (m.available as f32 / m.required as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            rows = rows.child(
                row()
                    .key(format!("bm-{idx}"))
                    .w_full()
                    .px(10.0)
                    .py(6.0)
                    .radius(k.radius.sm)
                    .fill(c.bg_deep)
                    .border(0.5, c.border_base)
                    .gap(10.0)
                    .center_y()
                    .child(text(&m.item).font(k.ty.small_medium).color(c.text_base).grow(1.0).truncate())
                    .child(
                        el()
                            .w(90.0)
                            .h(7.0)
                            .radius(3.5)
                            .fill(c.layer_03)
                            .child(el().absolute(0.0, 0.0).size((90.0 * ratio).max(2.0), 7.0).radius(3.5).fill(c.warning.icon)),
                    )
                    .child(
                        text(format!("{}/{}", m.available, m.required))
                            .font(TextStyle::new(11.0, 500.0).lh(14.0).mono())
                            .color(c.text_muted),
                    )
                    .child(
                        Badge::new(format!("缺 {}", m.shortage))
                            .variant(BadgeVariant::Accent)
                            .build(k),
                    ),
            );
        }
        card = card.child(rows);
    }

    if !bv.sufficient.is_empty() {
        let mut chips = row().key("bom-ok").w_full().gap(6.0).flex_wrap();
        for (idx, ok) in bv.sufficient.iter().take(12).enumerate() {
            chips = chips.child(
                row()
                    .key(format!("bo-{idx}"))
                    .px(8.0)
                    .py(4.0)
                    .radius(k.radius.sm)
                    .fill(c.bg_deep)
                    .border(0.5, c.success.icon)
                    .gap(6.0)
                    .child(text(&ok.item).font(k.ty.small).color(c.text_base))
                    .child(
                        text(format!("{}/{}", ok.required, ok.available))
                            .font(TextStyle::new(10.5, 600.0).lh(13.0).mono())
                            .color(c.success.icon),
                    ),
            );
        }
        card = card.child(chips);
    }

    card
}

/// Structured Helmod Production Line Table Card.
pub fn helmod_card(k: &Kit, hv: &HelmodVisual) -> El {
    let c = &k.c;
    let mut rows = col().key("helmod-rows").w_full().gap(6.0);
    for (idx, r) in hv.recipes.iter().enumerate() {
        rows = rows.child(
            row()
                .key(format!("hm-{idx}"))
                .w_full()
                .px(10.0)
                .py(7.0)
                .radius(k.radius.sm)
                .fill(c.bg_deep)
                .border(0.5, c.border_base)
                .gap(10.0)
                .center_y()
                .child(text(&r.name).font(k.ty.small_medium).color(c.text_base).grow(1.0).truncate())
                .child(Badge::new(&r.machine).build(k))
                .child(
                    text(format!("× {:.1}", r.count))
                        .font(TextStyle::new(12.0, 700.0).lh(16.0).mono())
                        .color(c.text_accent),
                )
                .child(
                    text(format!("{:.0} kW", r.power_kw))
                        .font(TextStyle::new(11.0, 500.0).lh(14.0).mono())
                        .color(c.text_muted),
                ),
        );
    }

    col()
        .key("helmod-card")
        .w_full()
        .gap(10.0)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(text(format!("Helmod 产线 · {}", hv.model_id)).font(k.ty.ui_medium).color(c.text_base))
                .child(Badge::new(&hv.time_unit).build(k))
                .child(el().grow(1.0))
                .child(
                    Badge::new(format!("总功耗 {:.1} kW", hv.total_power_kw))
                        .variant(BadgeVariant::Accent)
                        .build(k),
                ),
        )
        .child(rows)
}

/// Clean key-value summary grid for status/general queries.
pub fn summary_card(k: &Kit, items: &[(String, String)]) -> El {
    let c = &k.c;
    let mut grid = col().key("sum-card").w_full().gap(6.0);
    for (idx, (key, val)) in items.iter().enumerate() {
        grid = grid.child(
            row()
                .key(format!("sc-{idx}"))
                .w_full()
                .px(10.0)
                .py(7.0)
                .radius(k.radius.md)
                .fill(rgb("#0d1522"))
                .border(0.75, rgb("#1e2d42"))
                .gap(10.0)
                .center_y()
                .child(el().w(3.0).h(14.0).radius(1.5).fill(rgb("#38bdf8")))
                .child(text(key).font(k.ty.small_medium).color(rgb("#94a3b8")).w(110.0).truncate())
                .child(text(val).font(k.ty.small).color(c.text_base).wrap().grow(1.0).shrink()),
        );
    }
    grid
}

/// Shared dual-bar Production / Consumption throughput chart (for both `VisualPayload::Production`
/// and the live Telemetry Command Deck).
pub fn production_bars(_k: &Kit, items: &[ProductionRow], max_rows: usize, bar_w: f32) -> El {
    let max_rate = items
        .iter()
        .take(max_rows)
        .map(|r| r.produced_per_min.max(r.consumed_per_min))
        .fold(1.0_f64, f64::max);

    let mut rows = col().key("prod-bars").w_full().grow(1.0).justify_between().gap(5.0);
    for (idx, r) in items.iter().take(max_rows).enumerate() {
        let pw = ((r.produced_per_min / max_rate) as f32 * bar_w).clamp(2.0, bar_w);
        let cw = ((r.consumed_per_min / max_rate) as f32 * bar_w).clamp(2.0, bar_w);
        let is_deficit = r.net_per_min < -2.0;
        let net_color = if is_deficit {
            rgb("#f87171")
        } else if r.net_per_min > 2.0 {
            rgb("#34d399")
        } else {
            rgb("#94a3b8")
        };
        let net_bg = if is_deficit {
            rgb("#2e1217")
        } else if r.net_per_min > 2.0 {
            rgb("#0c2920")
        } else {
            rgb("#162030")
        };
        let net_sign = if r.net_per_min >= 0.0 { "+" } else { "" };

        rows = rows.child(
            row()
                .key(format!("pb-{idx}"))
                .w_full()
                .px(9.0)
                .py(5.5)
                .radius(6.0)
                .fill(rgb("#0c1320"))
                .border(0.75, if is_deficit { rgb("#5c2028") } else { rgb("#1c2b40") })
                .gap(8.0)
                .center_y()
                .child(
                    el()
                        .w(3.0)
                        .h(18.0)
                        .radius(1.5)
                        .fill(if is_deficit { rgb("#ef4444") } else { rgb("#10b981") }),
                )
                .child(
                    text(&r.name)
                        .font(TextStyle::new(11.5, 600.0).lh(15.0))
                        .color(rgb("#e2e8f0"))
                        .w(118.0)
                        .truncate(),
                )
                .child(
                    col()
                        .w(bar_w)
                        .gap(3.0)
                        .child(
                            el()
                                .w(bar_w)
                                .h(5.0)
                                .radius(2.5)
                                .fill(rgb("#142230"))
                                .child(
                                    el()
                                        .absolute(0.0, 0.0)
                                        .size(pw, 5.0)
                                        .radius(2.5)
                                        .fill(rgb("#10b981")),
                                ),
                        )
                        .child(
                            el()
                                .w(bar_w)
                                .h(4.0)
                                .radius(2.0)
                                .fill(rgb("#142230"))
                                .child(
                                    el()
                                        .absolute(0.0, 0.0)
                                        .size(cw, 4.0)
                                        .radius(2.0)
                                        .fill(if is_deficit { rgb("#f87171") } else { rgb("#f59e0b") }),
                                ),
                        ),
                )
                .child(el().grow(1.0))
                .child(
                    text(format!("{:.0}/{:.0}", r.produced_per_min, r.consumed_per_min))
                        .font(TextStyle::new(10.5, 500.0).lh(13.0).mono())
                        .color(rgb("#94a3b8")),
                )
                .child(
                    row()
                        .px(6.0)
                        .py(2.0)
                        .radius(4.0)
                        .fill(net_bg)
                        .border(0.5, net_color)
                        .child(
                            text(format!("{net_sign}{:.0}/m", r.net_per_min))
                                .font(TextStyle::new(10.5, 700.0).lh(13.0).mono())
                                .color(net_color),
                        ),
                ),
        );
    }
    rows
}

/// Structured Production & Consumption Dual-Bar Card.
pub fn production_card(k: &Kit, pv: &ProductionVisual) -> El {
    let mut card = col().key("prod-card").w_full().gap(10.0);
    card = card.child(
        row()
            .w_full()
            .gap(8.0)
            .center_y()
            .child(
                text(format!("实时产耗平衡 · {}", pv.surface))
                    .font(TextStyle::new(13.0, 700.0).lh(18.0))
                    .color(rgb("#f1f5f9")),
            )
            .child(Badge::new(&pv.window).variant(BadgeVariant::Subtle).build(k))
            .child(el().grow(1.0))
            .child(
                row()
                    .gap(8.0)
                    .center_y()
                    .child(
                        row()
                            .gap(4.0)
                            .center_y()
                            .child(el().size(8.0, 4.0).radius(2.0).fill(rgb("#10b981")))
                            .child(text("产出").font(k.ty.small).color(rgb("#94a3b8"))),
                    )
                    .child(
                        row()
                            .gap(4.0)
                            .center_y()
                            .child(el().size(8.0, 4.0).radius(2.0).fill(rgb("#f59e0b")))
                            .child(text("消耗").font(k.ty.small).color(rgb("#94a3b8"))),
                    ),
            ),
    );
    if let Some(ref alert) = pv.alert {
        card = card.child(
            row()
                .w_full()
                .px(10.0)
                .py(6.0)
                .radius(6.0)
                .fill(rgb("#2b1116"))
                .border(0.75, rgb("#ef4444"))
                .gap(8.0)
                .center_y()
                .child(el().size(7.0, 7.0).radius(3.5).fill(rgb("#ef4444")))
                .child(
                    text(alert)
                        .font(TextStyle::new(11.0, 600.0).lh(15.0))
                        .color(rgb("#fecaca"))
                        .wrap()
                        .grow(1.0)
                        .shrink(),
                ),
        );
    }
    if !pv.items.is_empty() {
        card = card.child(production_bars(k, &pv.items, 7, 150.0));
    }
    if !pv.fluids.is_empty() {
        let mut frow = row().key("prod-fluids").w_full().gap(6.0).flex_wrap();
        for (idx, fl) in pv.fluids.iter().take(4).enumerate() {
            frow = frow.child(
                row()
                    .key(format!("pf-{idx}"))
                    .px(8.0)
                    .py(4.0)
                    .radius(5.0)
                    .fill(rgb("#0b1b29"))
                    .border(0.75, rgb("#1e4e6e"))
                    .gap(6.0)
                    .center_y()
                    .child(text(&fl.name).font(k.ty.small).color(rgb("#7dd3fc")))
                    .child(
                        text(format!("+{:.0}/m", fl.produced_per_min))
                            .font(TextStyle::new(10.5, 700.0).lh(13.0).mono())
                            .color(rgb("#38bdf8")),
                    ),
            );
        }
        card = card.child(frow);
    }
    card
}

/// Structured Power Grid Telemetry Card.
pub fn power_card(k: &Kit, pw: &PowerVisual) -> El {
    let sat_color = if pw.satisfaction_pct >= 98.0 {
        rgb("#34d399")
    } else if pw.satisfaction_pct >= 75.0 {
        rgb("#f59e0b")
    } else {
        rgb("#ef4444")
    };
    let bar_w = 340.0_f32;
    let sat_w = (bar_w * (pw.satisfaction_pct as f32 / 100.0).clamp(0.0, 1.0)).max(3.0);

    let mut card = col().key("power-card").w_full().gap(10.0);
    card = card.child(
        row()
            .w_full()
            .gap(10.0)
            .center_y()
            .child(
                text(format!("电网实时监控 · {}", pw.surface))
                    .font(TextStyle::new(13.0, 700.0).lh(18.0))
                    .color(rgb("#f1f5f9")),
            )
            .child(Badge::new(format!("{} 活动电网", pw.active_networks)).build(k))
            .child(el().grow(1.0))
            .child(
                text(format!("{:.2} MW", pw.production_mw))
                    .font(TextStyle::new(16.0, 800.0).lh(20.0).mono())
                    .color(rgb("#fbbf24")),
            ),
    );
    card = card.child(
        col()
            .w_full()
            .gap(4.0)
            .child(
                row()
                    .w_full()
                    .child(text("供电满足率").font(k.ty.small).color(rgb("#94a3b8")))
                    .child(el().grow(1.0))
                    .child(
                        text(format!("{:.1}%", pw.satisfaction_pct))
                            .font(TextStyle::new(12.0, 700.0).lh(15.0).mono())
                            .color(sat_color),
                    ),
            )
            .child(
                el()
                    .w(bar_w)
                    .h(10.0)
                    .radius(5.0)
                    .clip_rounded(5.0)
                    .fill(rgb("#182232"))
                    .child(
                        el()
                            .absolute(0.0, 0.0)
                            .size(sat_w, 10.0)
                            .radius(5.0)
                            .fill(sat_color),
                    ),
            ),
    );
    if !pw.consumers.is_empty() {
        let max_mw = pw.consumers.iter().map(|(_, m)| *m).fold(0.01_f64, f64::max);
        let mut list = col().key("pw-consumers").w_full().gap(5.0);
        for (idx, (name, mw)) in pw.consumers.iter().take(6).enumerate() {
            let bw = ((mw / max_mw) as f32 * 160.0).clamp(4.0, 160.0);
            let label = if *mw >= 1.0 {
                format!("{mw:.2} MW")
            } else {
                format!("{:.0} kW", mw * 1000.0)
            };
            list = list.child(
                row()
                    .key(format!("pwc-{idx}"))
                    .w_full()
                    .px(9.0)
                    .py(5.0)
                    .radius(5.0)
                    .fill(rgb("#0c1320"))
                    .border(0.5, rgb("#1c2b40"))
                    .gap(8.0)
                    .center_y()
                    .child(text(name).font(k.ty.small_medium).color(rgb("#e2e8f0")).w(135.0).truncate())
                    .child(
                        el()
                            .w(160.0)
                            .h(6.0)
                            .radius(3.0)
                            .fill(rgb("#162336"))
                            .child(el().absolute(0.0, 0.0).size(bw, 6.0).radius(3.0).fill(rgb("#38bdf8"))),
                    )
                    .child(el().grow(1.0))
                    .child(
                        text(label)
                            .font(TextStyle::new(11.0, 700.0).lh(14.0).mono())
                            .color(rgb("#fbbf24")),
                    ),
            );
        }
        card = card.child(list);
    }
    card
}

/// Structured Research Progress Card.
pub fn research_card(k: &Kit, rs: &ResearchVisual) -> El {
    let bar_w = 340.0_f32;
    let fill_w = (bar_w * (rs.progress_pct as f32 / 100.0).clamp(0.0, 1.0)).max(3.0);
    let mut card = col().key("research-card").w_full().gap(10.0);
    card = card.child(
        row()
            .w_full()
            .gap(8.0)
            .center_y()
            .child(
                text(rs.current.as_deref().unwrap_or("无进行中科研"))
                    .font(TextStyle::new(14.0, 700.0).lh(19.0))
                    .color(rgb("#f8fafc"))
                    .truncate(),
            )
            .child(el().grow(1.0))
            .child(
                text(format!("{:.1}%", rs.progress_pct))
                    .font(TextStyle::new(16.0, 800.0).lh(20.0).mono())
                    .color(rgb("#22d3ee")),
            ),
    );
    card = card.child(
        el()
            .w(bar_w)
            .h(12.0)
            .radius(6.0)
            .clip_rounded(6.0)
            .fill(rgb("#112132"))
            .border(0.75, rgb("#1d4563"))
            .child(
                el()
                    .absolute(0.0, 0.0)
                    .size(fill_w, 12.0)
                    .radius(6.0)
                    .gradient(rgb("#06b6d4"), rgb("#38bdf8")),
            ),
    );
    let mut meta = row().w_full().gap(8.0).flex_wrap();
    meta = meta.child(
        Badge::new(format!("已解锁 {} 项", rs.researched_count))
            .variant(BadgeVariant::Accent)
            .build(k),
    );
    if rs.rate_pct_per_min > 0.0 {
        meta = meta.child(Badge::new(format!("+{:.1}%/min", rs.rate_pct_per_min)).build(k));
    }
    if let (Some(a), Some(t)) = (rs.active_labs, rs.total_labs) {
        meta = meta.child(Badge::new(format!("研究站 {a}/{t}")).build(k));
    }
    card = card.child(meta);
    if !rs.queue.is_empty() {
        let mut qrow = row().key("res-queue").w_full().gap(6.0).flex_wrap();
        for (idx, q) in rs.queue.iter().take(5).enumerate() {
            qrow = qrow.child(
                row()
                    .key(format!("rq-{idx}"))
                    .px(8.0)
                    .py(4.0)
                    .radius(5.0)
                    .fill(rgb("#0d1a29"))
                    .border(0.5, rgb("#23496d"))
                    .child(
                        text(format!("#{} {q}", idx + 1))
                            .font(TextStyle::new(11.0, 600.0).lh(14.0).mono())
                            .color(rgb("#bae6fd")),
                    ),
            );
        }
        card = card.child(qrow);
    }
    card
}

/// Structured AI Engineer Status & Backpack Card.
pub fn agent_card(k: &Kit, ag: &AgentVisual) -> El {
    let hp_pct = (ag.hp / ag.max_hp.max(1.0)).clamp(0.0, 1.0) as f32;
    let mut card = col().key("agent-card").w_full().gap(10.0);
    card = card.child(
        row()
            .w_full()
            .gap(8.0)
            .center_y()
            .child(
                text(&ag.name)
                    .font(TextStyle::new(14.0, 700.0).lh(19.0))
                    .color(rgb("#f8fafc")),
            )
            .child(Badge::new(&ag.hud_state).variant(BadgeVariant::Accent).build(k))
            .child(el().grow(1.0))
            .child(
                text(format!("({:.1}, {:.1})", ag.x, ag.y))
                    .font(TextStyle::new(12.0, 700.0).lh(15.0).mono())
                    .color(rgb("#a78bfa")),
            ),
    );
    card = card.child(
        row()
            .w_full()
            .gap(10.0)
            .center_y()
            .child(text(format!("HP {:.0}/{:.0}", ag.hp, ag.max_hp)).font(TextStyle::new(11.0, 700.0).lh(14.0).mono()).color(rgb("#34d399")))
            .child(
                el()
                    .w(180.0)
                    .h(8.0)
                    .radius(4.0)
                    .fill(rgb("#13231d"))
                    .child(el().absolute(0.0, 0.0).size((180.0 * hp_pct).max(2.0), 8.0).radius(4.0).fill(rgb("#10b981"))),
            ),
    );
    if !ag.top_items.is_empty() {
        let mut bag = row().key("ag-bag").w_full().gap(6.0).flex_wrap();
        for (idx, (item, cnt)) in ag.top_items.iter().take(8).enumerate() {
            bag = bag.child(
                row()
                    .key(format!("ab-{idx}"))
                    .px(8.0)
                    .py(4.0)
                    .radius(5.0)
                    .fill(rgb("#0c1320"))
                    .border(0.5, rgb("#25364f"))
                    .gap(5.0)
                    .child(text(item).font(k.ty.small).color(rgb("#cbd5e1")))
                    .child(
                        text(format!("×{cnt}"))
                            .font(TextStyle::new(10.5, 700.0).lh(13.0).mono())
                            .color(rgb("#fbbf24")),
                    ),
            );
        }
        card = card.child(bag);
    }
    card
}
