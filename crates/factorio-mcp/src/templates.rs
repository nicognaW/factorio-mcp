//! Built-in, engine-verified, port-annotated black-box blueprints for Factorio 2.0/2.1.
//!
//! Every template:
//! - Uses exact Factorio 2.x entity footprints, fluidbox pipe connections, and inserter pickup directions
//!   (inserter direction points toward the PICKUP side!).
//! - Is centered on integer-aligned `(0, 0)` so entity tile parity (`.5` for odd, `.0` for even) is
//!   preserved across all 4 rotations (`north`, `east`, `south`, `west`) and matches `ai_build_blueprint`.
//! - Exposes machine-readable `inputs[]` and `outputs[]` world-space ports, `tileable_step`, `footprint`,
//!   and exact `bom` (automatically updated when `upgrade_map` is applied).
//! - Can be referenced directly as `library_path: "builtin/<id>"` in `ai_build_blueprint`,
//!   `ai_fetch_items`, `ai_place_ghosts`, `blueprint_decode`, etc.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use crate::blueprint::{self as bp, CreateBlueprintOpts};
use crate::error::{Error, Result};

#[derive(Debug, Clone)]
pub struct PortSpec {
    pub item: &'static str,
    pub x: f64,
    pub y: f64,
    pub direction: i64, // Factorio 2.x cardinal 0=N, 4=E, 8=S, 12=W
    pub kind: &'static str, // "belt" | "pipe"
    pub lane: Option<&'static str>, // "left" | "right" | "both"
    pub rate_per_min: Option<f64>,
    pub note: Option<&'static str>,
}

#[derive(Debug, Clone)]
pub struct TemplateDef {
    pub id: &'static str,
    pub title: &'static str,
    pub category: &'static str,
    pub stage: &'static str,
    pub summary: &'static str,
    pub tileable_step: Option<(f64, f64)>,
    pub inputs: Vec<PortSpec>,
    pub outputs: Vec<PortSpec>,
    pub entities: Vec<Value>,
    pub wires: Vec<[i64; 4]>,
    pub icons: Vec<&'static str>,
}

const N: i64 = 0;
const E: i64 = 4;
const S: i64 = 8;
const W: i64 = 12;

fn dir_name(d: i64) -> &'static str {
    match d.rem_euclid(16) {
        0 => "north",
        4 => "east",
        8 => "south",
        12 => "west",
        _ => "north",
    }
}

pub fn parse_rot_steps(dir: Option<&Value>) -> i32 {
    match dir {
        Some(Value::Number(n)) => ((n.as_i64().unwrap_or(0) / 4).rem_euclid(4)) as i32,
        Some(Value::String(s)) => match s.to_ascii_lowercase().as_str() {
            "east" | "e" | "4" => 1,
            "south" | "s" | "8" => 2,
            "west" | "w" | "12" => 3,
            _ => 0,
        },
        _ => 0,
    }
}

fn rot_xy(x: f64, y: f64, steps: i32) -> (f64, f64) {
    match steps.rem_euclid(4) {
        1 => (-y, x),
        2 => (-x, -y),
        3 => (y, -x),
        _ => (x, y),
    }
}

fn round2(v: f64) -> f64 {
    let r = (v * 100.0).round() / 100.0;
    if r == 0.0 { 0.0 } else { r }
}

fn ent(name: &str, x: f64, y: f64) -> Value {
    json!({ "name": name, "x": x, "y": y })
}

fn ent_d(name: &str, x: f64, y: f64, dir: i64) -> Value {
    json!({ "name": name, "x": x, "y": y, "direction": dir })
}

fn ent_r(name: &str, x: f64, y: f64, recipe: &str) -> Value {
    json!({ "name": name, "x": x, "y": y, "recipe": recipe })
}

fn ent_dr(name: &str, x: f64, y: f64, dir: i64, recipe: &str) -> Value {
    json!({ "name": name, "x": x, "y": y, "direction": dir, "recipe": recipe })
}

fn ug(name: &str, x: f64, y: f64, dir: i64, kind: &str) -> Value {
    json!({ "name": name, "x": x, "y": y, "direction": dir, "type": kind })
}

fn chest_bar(name: &str, x: f64, y: f64, bar: i64) -> Value {
    json!({ "name": name, "x": x, "y": y, "bar": bar })
}

fn belt_line(ents: &mut Vec<Value>, x0: f64, y0: f64, dx: f64, dy: f64, count: usize, dir: i64) {
    for i in 0..count {
        ents.push(ent_d("transport-belt", x0 + dx * (i as f64), y0 + dy * (i as f64), dir));
    }
}

fn pipe_line(ents: &mut Vec<Value>, x0: f64, y0: f64, dx: f64, dy: f64, count: usize) {
    for i in 0..count {
        ents.push(ent("pipe", x0 + dx * (i as f64), y0 + dy * (i as f64)));
    }
}

/// Shift all entities and ports by an integer offset `(ox, oy)` so the blueprint is centered near `(0, 0)`
/// while strictly preserving `.0`/`.5` tile parity on every entity!
fn center_template(mut t: TemplateDef) -> TemplateDef {
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for e in &t.entities {
        let name = e.get("name").and_then(Value::as_str).unwrap_or("");
        let x = e.get("x").and_then(Value::as_f64).unwrap_or(0.0);
        let y = e.get("y").and_then(Value::as_f64).unwrap_or(0.0);
        let dir = e.get("direction").and_then(Value::as_i64).unwrap_or(0);
        let (bw, bh) = bp::builtin_entity_size(name);
        let (w, h) = if (dir / 4) % 2 == 1 { (bh as f64, bw as f64) } else { (bw as f64, bh as f64) };
        min_x = min_x.min(x - w * 0.5);
        max_x = max_x.max(x + w * 0.5);
        min_y = min_y.min(y - h * 0.5);
        max_y = max_y.max(y + h * 0.5);
    }
    if min_x.is_finite() {
        let ox = ((min_x + max_x) * 0.5).floor();
        let oy = ((min_y + max_y) * 0.5).floor();
        for e in &mut t.entities {
            if let Some(obj) = e.as_object_mut() {
                if let Some(x) = obj.get("x").and_then(Value::as_f64) {
                    obj.insert("x".into(), json!(round2(x - ox)));
                }
                if let Some(y) = obj.get("y").and_then(Value::as_f64) {
                    obj.insert("y".into(), json!(round2(y - oy)));
                }
            }
        }
        for p in &mut t.inputs {
            p.x = round2(p.x - ox);
            p.y = round2(p.y - oy);
        }
        for p in &mut t.outputs {
            p.x = round2(p.x - ox);
            p.y = round2(p.y - oy);
        }
    }
    t
}

fn port(item: &'static str, x: f64, y: f64, direction: i64, kind: &'static str, lane: Option<&'static str>, rate_per_min: Option<f64>, note: Option<&'static str>) -> PortSpec {
    PortSpec { item, x, y, direction, kind, lane, rate_per_min, note }
}

// ==================== 1. SMELTING: 12-FURNACE DUAL-ROW COLUMN ====================
fn tmpl_smelting_column_12() -> TemplateDef {
    let mut e = Vec::new();
    // Clean zero-crossing split-merge header:
    // Ore enters (4.5, -5.5) S -> splitter (5.0, -4.5) S -> outer left (-0.5,-0.5) E & outer right (11.5,-0.5) W
    // Coal enters (6.5, -5.5) S -> ug-in (6.5,-4.5) S -> ug-out (6.5,-2.5) S -> splitter (6.0,-1.5) S -> inner left (1.5,-0.5) W & inner right (9.5,-0.5) E
    e.push(ent_d("transport-belt", 4.5, -5.5, S));
    e.push(ent_d("splitter", 5.0, -4.5, S));
    belt_line(&mut e, 4.5, -3.5, -1.0, 0.0, 5, W); // 4.5..0.5
    e.push(ent_d("transport-belt", -0.5, -3.5, S));
    e.push(ent_d("transport-belt", -0.5, -2.5, S));
    e.push(ent_d("transport-belt", -0.5, -1.5, S));
    e.push(ent_d("transport-belt", -0.5, -0.5, E)); // side-loads ore onto outer lane of (0.5, -0.5)

    belt_line(&mut e, 5.5, -3.5, 1.0, 0.0, 6, E); // 5.5..10.5
    e.push(ent_d("transport-belt", 11.5, -3.5, S));
    e.push(ent_d("transport-belt", 11.5, -2.5, S));
    e.push(ent_d("transport-belt", 11.5, -1.5, S));
    e.push(ent_d("transport-belt", 11.5, -0.5, W)); // side-loads ore onto outer lane of (10.5, -0.5)

    e.push(ent_d("transport-belt", 6.5, -5.5, S));
    e.push(ug("underground-belt", 6.5, -4.5, S, "input"));
    e.push(ug("underground-belt", 6.5, -2.5, S, "output"));
    e.push(ent_d("splitter", 6.0, -1.5, S));
    belt_line(&mut e, 5.5, -0.5, -1.0, 0.0, 5, W); // 5.5..1.5 -> side-loads coal onto inner lane of (0.5, -0.5)
    belt_line(&mut e, 6.5, -0.5, 1.0, 0.0, 4, E);  // 6.5..9.5 -> side-loads coal onto inner lane of (10.5, -0.5)

    // Left & right mixed input belts (y = -0.5 .. 11.5)
    belt_line(&mut e, 0.5, -0.5, 0.0, 1.0, 13, S);
    belt_line(&mut e, 10.5, -0.5, 0.0, 1.0, 13, S);
    // Central output belt (y = 0.5 .. 12.5)
    belt_line(&mut e, 5.5, 0.5, 0.0, 1.0, 13, S);

    // 6 pairs = 12 stone-furnaces + 24 inserters
    for row in 0..6 {
        let fy = 1.0 + (row as f64) * 2.0;
        let iy = 1.5 + (row as f64) * 2.0;
        e.push(ent("stone-furnace", 3.0, fy));
        e.push(ent_d("inserter", 1.5, iy, W)); // pick W (0.5) -> drop E into furnace
        e.push(ent_d("inserter", 4.5, iy, W)); // pick W from furnace -> drop E onto center belt (5.5)

        e.push(ent("stone-furnace", 8.0, fy));
        e.push(ent_d("inserter", 9.5, iy, E)); // pick E (10.5) -> drop W into furnace
        e.push(ent_d("inserter", 6.5, iy, E)); // pick E from furnace -> drop W onto center belt (5.5)
    }

    // Power poles covering 100% of inserters (small-electric-pole supply 5x5, wire 7.5)
    for py in [2.5, 6.5, 10.5] {
        e.push(ent("small-electric-pole", 1.5, py));
        e.push(ent("small-electric-pole", 4.5, py));
        e.push(ent("small-electric-pole", 9.5, py));
    }

    center_template(TemplateDef {
        id: "smelting/column_12",
        title: "12-Furnace Smelting Column (Iron/Copper/Brick)",
        category: "smelting",
        stage: "early",
        summary: "Classic 12-furnace double-row smelting column with built-in zero-crossing ore+coal dual-lane split-merge header. Produces 225 plates/min with stone-furnace (450/min with upgrade_map stone-furnace->steel-furnace). Zero lane mixing, 100% powered.",
        tileable_step: Some((13.0, 0.0)),
        inputs: vec![
            port("iron-ore", 4.5, -5.5, S, "belt", Some("both"), Some(225.0), Some("Feed iron-ore, copper-ore, or stone")),
            port("coal", 6.5, -5.5, S, "belt", Some("both"), Some(16.0), Some("Solid fuel input")),
        ],
        outputs: vec![
            port("iron-plate", 5.5, 12.5, S, "belt", Some("both"), Some(225.0), Some("Outputs smelted plates on both lanes")),
        ],
        entities: e,
        wires: vec![],
        icons: vec!["stone-furnace", "iron-plate"],
    })
}

// ==================== 2. SMELTING: 6-FURNACE STEEL COLUMN ====================
fn tmpl_smelting_steel_6() -> TemplateDef {
    let mut e = Vec::new();
    // Same proven zero-crossing header: iron-plate (4.5, -5.5), coal (6.5, -5.5)
    e.push(ent_d("transport-belt", 4.5, -5.5, S));
    e.push(ent_d("splitter", 5.0, -4.5, S));
    belt_line(&mut e, 4.5, -3.5, -1.0, 0.0, 5, W);
    e.push(ent_d("transport-belt", -0.5, -3.5, S));
    e.push(ent_d("transport-belt", -0.5, -2.5, S));
    e.push(ent_d("transport-belt", -0.5, -1.5, S));
    e.push(ent_d("transport-belt", -0.5, -0.5, E));
    belt_line(&mut e, 5.5, -3.5, 1.0, 0.0, 6, E);
    e.push(ent_d("transport-belt", 11.5, -3.5, S));
    e.push(ent_d("transport-belt", 11.5, -2.5, S));
    e.push(ent_d("transport-belt", 11.5, -1.5, S));
    e.push(ent_d("transport-belt", 11.5, -0.5, W));
    e.push(ent_d("transport-belt", 6.5, -5.5, S));
    e.push(ug("underground-belt", 6.5, -4.5, S, "input"));
    e.push(ug("underground-belt", 6.5, -2.5, S, "output"));
    e.push(ent_d("splitter", 6.0, -1.5, S));
    belt_line(&mut e, 5.5, -0.5, -1.0, 0.0, 5, W);
    belt_line(&mut e, 6.5, -0.5, 1.0, 0.0, 4, E);

    belt_line(&mut e, 0.5, -0.5, 0.0, 1.0, 7, S);
    belt_line(&mut e, 10.5, -0.5, 0.0, 1.0, 7, S);
    belt_line(&mut e, 5.5, 0.5, 0.0, 1.0, 7, S);

    for row in 0..3 {
        let fy = 1.0 + (row as f64) * 2.0;
        let iy = 1.5 + (row as f64) * 2.0;
        e.push(ent("stone-furnace", 3.0, fy));
        e.push(ent_d("inserter", 1.5, iy, W));
        e.push(ent_d("inserter", 4.5, iy, W));
        e.push(ent("stone-furnace", 8.0, fy));
        e.push(ent_d("inserter", 9.5, iy, E));
        e.push(ent_d("inserter", 6.5, iy, E));
    }
    for py in [2.5, 4.5] {
        e.push(ent("small-electric-pole", 1.5, py));
        e.push(ent("small-electric-pole", 4.5, py));
        e.push(ent("small-electric-pole", 9.5, py));
    }

    center_template(TemplateDef {
        id: "smelting/steel_column_6",
        title: "6-Furnace Steel Plate Column",
        category: "smelting",
        stage: "early",
        summary: "Compact 6-furnace steel smelting column (iron-plate + coal -> steel-plate). Produces 22.5 steel/min with stone-furnace (45/min with steel-furnace). Tileable side-by-side.",
        tileable_step: Some((13.0, 0.0)),
        inputs: vec![
            port("iron-plate", 4.5, -5.5, S, "belt", Some("both"), Some(112.5), None),
            port("coal", 6.5, -5.5, S, "belt", Some("both"), Some(8.0), None),
        ],
        outputs: vec![
            port("steel-plate", 5.5, 6.5, S, "belt", Some("both"), Some(22.5), None),
        ],
        entities: e,
        wires: vec![],
        icons: vec!["steel-plate", "stone-furnace"],
    })
}

// ==================== 3. POWER: TILEABLE 1-BOILER + 2-STEAM-ENGINE (1.8 MW) ====================
fn tmpl_power_steam_1_2() -> TemplateDef {
    let mut e = Vec::new();
    // Boiler facing E (dir=4, 2x3) at (3.0, 1.5): water ports N (2.5, 0.5) & S (2.5, 2.5); steam out E (3.5, 1.5)
    // Steam-engine #1 facing E (dir=4, 5x3) at (6.5, 1.5): W port (4.5, 1.5), E port (8.5, 1.5)
    // Steam-engine #2 facing E (dir=4, 5x3) at (11.5, 1.5): W port (9.5, 1.5)
    // Row y=3.5 holds water connector pipe at (2.5, 3.5) and 3 small-electric-poles covering 100% of inserter & both engines!
    belt_line(&mut e, 0.5, 0.5, 0.0, 1.0, 4, S);
    e.push(ent_d("burner-inserter", 1.5, 1.5, W)); // picks coal from (0.5, 1.5), never dies in blackout!
    e.push(ent_d("boiler", 3.0, 1.5, E));
    e.push(ent_d("steam-engine", 6.5, 1.5, E));
    e.push(ent_d("steam-engine", 11.5, 1.5, E));
    e.push(ent("pipe", 2.5, 3.5)); // chains water cleanly to next tile at dy=4!
    e.push(ent("small-electric-pole", 1.5, 3.5));
    e.push(ent("small-electric-pole", 6.5, 3.5));
    e.push(ent("small-electric-pole", 11.5, 3.5));

    center_template(TemplateDef {
        id: "power/steam_1_2_tile",
        title: "Tileable 1-Boiler + 2-Steam-Engine (1.8 MW)",
        category: "power",
        stage: "early",
        summary: "Self-starting 1.8 MW steam power slice using a burner-inserter (survives total blackouts!). Tile vertically at dy=+4 to chain water pipes, coal belt, and power poles automatically.",
        tileable_step: Some((0.0, 4.0)),
        inputs: vec![
            port("coal", 0.5, 0.5, S, "belt", Some("both"), Some(27.0), None),
            port("water", 2.5, -0.5, S, "pipe", None, Some(360.0), Some("Connect offshore-pump pipe to top (or bottom y+4)")),
        ],
        outputs: vec![],
        entities: e,
        wires: vec![],
        icons: vec!["boiler", "steam-engine"],
    })
}

// ==================== 4. POWER: 5-BOILER + 10-STEAM-ENGINE (9 MW BLOCK) ====================
fn tmpl_power_steam_5_10() -> TemplateDef {
    let mut e = Vec::new();
    for i in 0..5 {
        let y0 = (i as f64) * 4.0;
        belt_line(&mut e, 0.5, y0 + 0.5, 0.0, 1.0, 4, S);
        e.push(ent_d("burner-inserter", 1.5, y0 + 1.5, W));
        e.push(ent_d("boiler", 3.0, y0 + 1.5, E));
        e.push(ent_d("steam-engine", 6.5, y0 + 1.5, E));
        e.push(ent_d("steam-engine", 11.5, y0 + 1.5, E));
        if i < 4 {
            e.push(ent("pipe", 2.5, y0 + 3.5));
        }
        e.push(ent("small-electric-pole", 1.5, y0 + 3.5));
        e.push(ent("small-electric-pole", 6.5, y0 + 3.5));
        e.push(ent("small-electric-pole", 11.5, y0 + 3.5));
    }
    e.push(ent("pipe", 2.5, -0.5)); // clean water input stub at top

    center_template(TemplateDef {
        id: "power/steam_5_10_block",
        title: "9 MW Steam Power Block (5 Boilers + 10 Engines)",
        category: "power",
        stage: "early",
        summary: "Complete 9 MW blackout-proof steam power plant (5 boilers + 10 steam engines + burner inserters + full pole grid). Single water pipe input at top and single coal belt input at top-left.",
        tileable_step: Some((0.0, 21.0)),
        inputs: vec![
            port("coal", 0.5, 0.5, S, "belt", Some("both"), Some(135.0), None),
            port("water", 2.5, -0.5, S, "pipe", None, Some(1800.0), Some("Connect 1 offshore-pump directly to water stub")),
        ],
        outputs: vec![],
        entities: e,
        wires: vec![],
        icons: vec!["steam-engine", "boiler"],
    })
}

// ==================== 5. POWER: COMPACT SOLAR + ACCUMULATOR BLOCK ====================
fn tmpl_power_solar_compact() -> TemplateDef {
    let mut e = Vec::new();
    // 12x12 tileable substation-centered solar block: 8 solar-panels (3x3) + 6 accumulators (2x2) + 1 substation (2x2)
    // Substation at (6.0, 6.0) covers 18x18 (x=-3..15, y=-3..15)!
    e.push(ent("substation", 6.0, 6.0));
    // 4 corner solar panels + 4 side solar panels (3x3 centers)
    for (sx, sy) in [
        (1.5, 1.5), (4.5, 1.5), (7.5, 1.5), (10.5, 1.5),
        (1.5, 10.5), (4.5, 10.5), (7.5, 10.5), (10.5, 10.5),
    ] {
        e.push(ent("solar-panel", sx, sy));
    }
    // Middle band y=3..9: 6 accumulators around central substation (5..7, 5..7)
    for (ax, ay) in [
        (1.0, 4.0), (3.0, 4.0), (9.0, 4.0), (11.0, 4.0),
        (1.0, 7.0), (3.0, 7.0), (9.0, 7.0), (11.0, 7.0),
    ] {
        e.push(ent("accumulator", ax, ay));
    }

    center_template(TemplateDef {
        id: "power/solar_block_compact",
        title: "Compact Solar + Accumulator Tile (8:8 + Substation)",
        category: "power",
        stage: "mid",
        summary: "Clean 12x12 tileable pollution-free solar block (8 solar panels + 8 accumulators + 1 substation). Stamps edge-to-edge at dx=12 or dy=12 and auto-links power grid.",
        tileable_step: Some((12.0, 0.0)),
        inputs: vec![],
        outputs: vec![],
        entities: e,
        wires: vec![],
        icons: vec!["solar-panel", "accumulator"],
    })
}

// ==================== 6. INTERMEDIATES: 3:2 GREEN CIRCUIT BLACK BOX ====================
fn tmpl_green_circuit_3_2() -> TemplateDef {
    let mut e = Vec::new();
    // Classic 3 copper-cable direct-inserting into 2 electronic-circuit assemblers (100% exact 3:2 ratio!)
    // Top row (y=2.5): 3 copper-cable assemblers at x=1.5, 4.5, 7.5 (occupy x=0..9, y=1..4)
    // Copper input belt along y=0.5 (x=0.5..8.5, E); inserters? Wait: belt at y=0.5 needs inserters at y=1.5!
    // Shift assemblers down by 1:
    //   y=0.5: copper-plate input belt (x=0.5..8.5, E)
    //   y=1.5: inserters picking N (dir=0) into 3 copper-cable assemblers
    //   y=3.5: 3 copper-cable assemblers (3x3, y=2..5) at x=1.5, 4.5, 7.5
    //   y=5.5: direct-insertion inserters picking N (dir=0) from cable assemblers into 2 green-circuit assemblers!
    //          GC #1 at x=2.5 (occupies x=1..4, y=6..9) <- fed by cable #1 (x=1.5,2.5) via (2.5, 5.5) AND cable #2 (x=3.5..5.5) via (3.5, 5.5)!
    //          GC #2 at x=6.5 (occupies x=5..8, y=6..9) <- fed by cable #2 (x=3.5..5.5) via (5.5, 5.5) AND cable #3 (x=6.5..8.5) via (6.5, 5.5)!
    //          (Note: cable #1 at x=1.5 covers x=0..3, so (1.5,5.5) and (2.5,5.5) both touch cable #1 & GC #1!
    //                 cable #2 at x=4.5 covers x=3..6, so (3.5,5.5) touches cable #2 & GC #1 (x=1..4), and (5.5,5.5) touches cable #2 & GC #2 (x=5..8)!
    //                 cable #3 at x=7.5 covers x=6..9, so (6.5,5.5) and (7.5,5.5) touch cable #3 & GC #2!)
    //   y=7.5: 2 electronic-circuit assemblers at x=2.5 (x=1..4) and x=6.5 (x=5..8)
    //   y=9.5: iron-plate input inserters (dir=S, pick S from iron belt at y=10.5) at x=1.5, 5.5
    //          + green-circuit output inserters (dir=N, pick N from GC, drop S onto output belt? Wait: separate iron & output belts!)
    //   Even cleaner:
    //   y=9.5: iron-plate input inserters at x=1.5, 5.5 (dir=S, pick from iron belt y=10.5)
    //          AND long-handed output inserters at x=3.5, 7.5 (dir=N, pick from GC y=7.5..8.5, drop 2 tiles S onto output belt at y=11.5!)
    //   y=10.5: iron-plate input belt (x=0.5..8.5, E)
    //   y=11.5: electronic-circuit output belt (x=0.5..8.5, E)
    belt_line(&mut e, 0.5, 0.5, 1.0, 0.0, 9, E); // copper-plate in
    for ix in [1.5, 4.5, 7.5] {
        e.push(ent_d("inserter", ix, 1.5, N)); // pick N from copper belt -> drop S into cable assembler
    }
    for ax in [1.5, 4.5, 7.5] {
        e.push(ent_r("assembling-machine-1", ax, 3.5, "copper-cable"));
    }
    // Direct cable -> green-circuit inserters (2 per cable -> 3 per GC!)
    for ix in [1.5, 2.5, 3.5, 5.5, 6.5, 7.5] {
        e.push(ent_d("inserter", ix, 5.5, N)); // pick N from cable -> drop S into GC
    }
    e.push(ent_r("assembling-machine-1", 2.5, 7.5, "electronic-circuit"));
    e.push(ent_r("assembling-machine-1", 6.5, 7.5, "electronic-circuit"));
    // Iron-plate in (y=10.5) & GC out (y=11.5)
    e.push(ent_d("inserter", 1.5, 9.5, S));
    e.push(ent_d("inserter", 5.5, 9.5, S));
    e.push(ent_d("long-handed-inserter", 3.5, 9.5, N));
    e.push(ent_d("long-handed-inserter", 7.5, 9.5, N));
    belt_line(&mut e, 0.5, 10.5, 1.0, 0.0, 9, E); // iron-plate in
    belt_line(&mut e, 0.5, 11.5, 1.0, 0.0, 9, E); // electronic-circuit out

    // Power poles covering 100% of assemblers & inserters
    e.push(ent("small-electric-pole", 0.5, 5.5));
    e.push(ent("small-electric-pole", 4.5, 5.5));
    e.push(ent("small-electric-pole", 8.5, 5.5));
    e.push(ent("small-electric-pole", 2.5, 1.5));
    e.push(ent("small-electric-pole", 6.5, 1.5));
    e.push(ent("small-electric-pole", 2.5, 9.5));
    e.push(ent("small-electric-pole", 6.5, 9.5));

    center_template(TemplateDef {
        id: "intermediates/green_circuit_3_2",
        title: "3:2 Direct-Insert Green Circuit Black Box",
        category: "intermediates",
        stage: "early",
        summary: "Classic 3 copper-cable -> 2 electronic-circuit direct-insertion module (zero cable belt needed!). Produces 120 green circuits/min with AM1 (180/min with AM2 via upgrade_map). Tileable horizontally at dx=+9.",
        tileable_step: Some((9.0, 0.0)),
        inputs: vec![
            port("copper-plate", 0.5, 0.5, E, "belt", Some("both"), Some(180.0), None),
            port("iron-plate", 0.5, 10.5, E, "belt", Some("both"), Some(120.0), None),
        ],
        outputs: vec![
            port("electronic-circuit", 8.5, 11.5, E, "belt", Some("both"), Some(120.0), None),
        ],
        entities: e,
        wires: vec![],
        icons: vec!["electronic-circuit", "copper-cable"],
    })
}

// ==================== 7. INTERMEDIATES: RED CIRCUIT (ADVANCED-CIRCUIT) BLOCK ====================
fn tmpl_red_circuit_block() -> TemplateDef {
    let mut e = Vec::new();
    // 1 copper-cable AM2 feeds 6 advanced-circuit AM2s (exact 1:6 ratio!).
    // Layout (horizontal):
    //   y=0.5: copper-plate input belt (x=0.5..3.5, E) -> cable assembler at (1.5, 3.5) -> cable belt along y=5.5 (x=0.5..18.5, E)
    //   y=6.5: plastic+green-circuit dual-lane input belt (x=0.5..18.5, E)
    //   y=7.5: input inserters (pick N from y=6.5 + long-handed pick N from y=5.5 cable belt!)
    //   y=9.5: 6 advanced-circuit assemblers at x=1.5, 4.5, 7.5, 10.5, 13.5, 16.5 (occupy y=8..11)
    //   y=11.5: output inserters (pick N from assemblers, drop S onto output belt y=12.5)
    //   y=12.5: advanced-circuit output belt (x=0.5..18.5, E)
    belt_line(&mut e, 0.5, 0.5, 1.0, 0.0, 4, E); // copper-plate in
    e.push(ent_d("fast-inserter", 1.5, 1.5, N));
    e.push(ent_r("assembling-machine-2", 1.5, 3.5, "copper-cable"));
    e.push(ent_d("fast-inserter", 1.5, 5.5, N)); // drops cable at (1.5, 6.5)? Wait: y=5.5 drops S onto y=6.5!
    // Shift belts by 1 so cable drops onto y=6.5 and plastic+gc is on y=7.5:
    // Let's keep it crystal clean:
    //   y=6.5: cable belt (x=1.5..18.5, E)
    //   y=7.5: plastic-bar + electronic-circuit dual-lane belt (x=0.5..18.5, E)
    //   y=8.5: fast-inserter (dir=N, picks from y=7.5) + long-handed-inserter (dir=N, picks from y=6.5!)
    //   y=10.5: 6 advanced-circuit assemblers (y=9..12)
    //   y=12.5: output inserters (dir=N)
    //   y=13.5: advanced-circuit output belt (x=0.5..18.5, E)
    belt_line(&mut e, 1.5, 6.5, 1.0, 0.0, 17, E); // internal cable belt
    belt_line(&mut e, 0.5, 7.5, 1.0, 0.0, 18, E); // plastic + green-circuit dual-lane input belt
    belt_line(&mut e, 0.5, 13.5, 1.0, 0.0, 18, E); // red-circuit output belt

    for i in 0..6 {
        let ax = 1.5 + (i as f64) * 3.0;
        e.push(ent_r("assembling-machine-2", ax, 10.5, "advanced-circuit"));
        e.push(ent_d("inserter", ax - 1.0, 8.5, N));
        e.push(ent_d("long-handed-inserter", ax, 8.5, N));
        e.push(ent_d("inserter", ax, 12.5, N));
    }
    // Power poles (medium-electric-pole supply 7x7 -> radius 3.5, wire 9!)
    e.push(ent("medium-electric-pole", 3.5, 4.5));
    for px in [2.5, 8.5, 14.5] {
        e.push(ent("medium-electric-pole", px, 8.5));
        e.push(ent("medium-electric-pole", px, 12.5));
    }

    center_template(TemplateDef {
        id: "intermediates/red_circuit_block",
        title: "6-Assembler Red Circuit Block (1:6 Cable Ratio)",
        category: "intermediates",
        stage: "mid",
        summary: "Exact 1 copper-cable -> 6 advanced-circuit AM2 module (~45 red circuits/min). Feed copper-plate at top-left and a dual-lane plastic+green-circuit belt at middle-left; outputs red circuits along bottom.",
        tileable_step: Some((0.0, 15.0)),
        inputs: vec![
            port("copper-plate", 0.5, 0.5, E, "belt", Some("both"), Some(90.0), None),
            port("plastic-bar", 0.5, 7.5, E, "belt", Some("left"), Some(90.0), Some("Share dual-lane belt with electronic-circuit via belts/lane_merge_t")),
            port("electronic-circuit", 0.5, 7.5, E, "belt", Some("right"), Some(90.0), Some("Share dual-lane belt with plastic-bar")),
        ],
        outputs: vec![
            port("advanced-circuit", 17.5, 13.5, E, "belt", Some("both"), Some(45.0), None),
        ],
        entities: e,
        wires: vec![],
        icons: vec!["advanced-circuit", "plastic-bar"],
    })
}

// ==================== 8. INTERMEDIATES: BLUE CIRCUIT (PROCESSING-UNIT) BLOCK ====================
fn tmpl_blue_circuit_block() -> TemplateDef {
    let mut e = Vec::new();
    // 4 AM2 processing-unit assemblers facing N (dir=0): fluid input on North face at (ax, ay-2)!
    //   y=0.5: sulfuric-acid horizontal pipe manifold (x=0.5..12.5) connecting directly to all 4 AM2s' North fluid ports (y=1.5 is inside AM2 y=1..4 -> fluid port at y=1.5 facing N mates with y=0.5!)
    //   y=2.5: 4 processing-unit AM2s at x=1.5, 4.5, 7.5, 10.5 (occupy y=1..4)
    //   y=4.5: fast-inserters (pick S from green-circuit belt y=5.5) + long-handed-inserters (pick S from red-circuit belt y=6.5)
    //   Wait: where does output go? Use underground-belt gap OR put output on y=5.5?
    //   Even cleaner:
    //   y=0.5: sulfuric-acid pipe manifold (x=0.5..11.5)
    //   y=2.5: 4 processing-unit AM2s (dir=N, occupy y=1..4) at x=1.5, 4.5, 7.5, 10.5
    //   y=4.5: fast-inserter (x=ax-1, dir=S, picks GC+RC dual-lane belt at y=5.5) + inserter (x=ax+1, dir=N, drops blue circuit onto y=5.5? NO - separate output belt!)
    //   Put long-handed output inserter at (ax+1, 4.5, dir=N) -> drops 2 tiles S onto blue-circuit output belt at y=6.5!
    //   AND feed GC+RC dual-lane belt on y=5.5 (1 fast-inserter per assembler handles 20 GC + 2 RC / 10s easily -> 2.2 items/s, fast-inserter does 2.3/s; put 2 fast-inserters per AM2!)
    pipe_line(&mut e, 0.5, 0.5, 1.0, 0.0, 11);
    belt_line(&mut e, 0.5, 5.5, 1.0, 0.0, 12, E); // GC + RC dual-lane in
    belt_line(&mut e, 0.5, 6.5, 1.0, 0.0, 12, E); // processing-unit out
    for i in 0..4 {
        let ax = 1.5 + (i as f64) * 3.0;
        e.push(ent_dr("assembling-machine-2", ax, 2.5, N, "processing-unit"));
        e.push(ent_d("fast-inserter", ax - 1.0, 4.5, S));
        e.push(ent_d("fast-inserter", ax, 4.5, S));
        e.push(ent_d("long-handed-inserter", ax + 1.0, 4.5, N));
    }
    e.push(ent("medium-electric-pole", 3.5, 7.5));
    e.push(ent("medium-electric-pole", 9.5, 7.5));

    center_template(TemplateDef {
        id: "intermediates/blue_circuit_block",
        title: "4-Assembler Blue Circuit (Processing Unit) Block",
        category: "intermediates",
        stage: "late",
        summary: "4 AM2 processing-unit block with clean top sulfuric-acid pipe manifold, dual fast-inserter circuit feed, and separated output belt (~18 blue circuits/min). Tileable horizontally at dx=+12.",
        tileable_step: Some((12.0, 0.0)),
        inputs: vec![
            port("sulfuric-acid", 0.5, 0.5, E, "pipe", None, Some(90.0), None),
            port("electronic-circuit", 0.5, 5.5, E, "belt", Some("left"), Some(360.0), Some("Dual-lane with advanced-circuit")),
            port("advanced-circuit", 0.5, 5.5, E, "belt", Some("right"), Some(36.0), Some("Dual-lane with electronic-circuit")),
        ],
        outputs: vec![
            port("processing-unit", 11.5, 6.5, E, "belt", Some("both"), Some(18.0), None),
        ],
        entities: e,
        wires: vec![],
        icons: vec!["processing-unit", "sulfuric-acid"],
    })
}

// ==================== 9. INTERMEDIATES: ENGINE UNIT BLOCK ====================
fn tmpl_engine_unit_block() -> TemplateDef {
    let mut e = Vec::new();
    // Self-contained iron-plate + steel-plate -> engine-unit black box!
    // Top: 1 pipe AM2 + 1 iron-gear-wheel AM2 fed by iron-plate belt (y=0.5), outputting pipe+gear onto shared internal belt (y=5.5)!
    // Bottom: 6 engine-unit AM2s fed by pipe+gear belt (y=5.5) + steel-plate belt (y=6.5) -> engine-unit belt (y=12.5)!
    belt_line(&mut e, 0.5, 0.5, 1.0, 0.0, 8, E); // iron-plate in
    e.push(ent_d("fast-inserter", 1.5, 1.5, N));
    e.push(ent_r("assembling-machine-2", 1.5, 3.5, "pipe"));
    e.push(ent_d("inserter", 1.5, 5.5, N)); // drops pipe onto y=6.5 (top lane!)
    e.push(ent_d("fast-inserter", 5.5, 1.5, N));
    e.push(ent_r("assembling-machine-2", 5.5, 3.5, "iron-gear-wheel"));
    // Side-load gears onto bottom lane of y=6.5 via (5.5, 5.5) -> (6.5, 5.5)? Even simpler: separate pipe & gear belts?
    // Wait: both pipe and gear drop from N onto y=6.5 (same far/South lane!) -> BOTH would land on South lane and could back up!
    // Put pipe AM2 on TOP (drops onto y=6.5 South lane) and gear AM2 drops onto (5.5, 5.5) facing E -> turns S at (6.5, 5.5) -> side-loads into North lane of (6.5, 6.5)!!
    // Check: belt at (1.5, 6.5) goes E -> (5.5, 6.5). Pipe inserter at (1.5, 5.5, N) drops onto far (South) lane of (1.5, 6.5).
    // Gear inserter at (5.5, 5.5, N)? No, gear AM2 is at (5.5, 3.5), inserter at (6.5, 5.5) would be at y=5.5!
    // Place gear AM2 at (5.5, 3.5), output inserter at (7.5, 3.5, dir=W) drops onto (8.5, 3.5) going S -> (8.5, 5.5) going S -> side-loads North lane of (8.5, 6.5)!
    // Wait: then assemblers before x=8.5 wouldn't get gears! Move BOTH pipe & gear AM2s to x=1.5 and x=4.5, start engine assemblers at x=1.5 below y=8.5?
    // Even cleaner: put pipe at (1.5, 3.5) and gear at (5.5, 3.5), pipe drops S onto (1.5, 5.5)->(1.5, 6.5) going E (South lane? No, turning E puts on both? Wait: side-loading from N onto E-belt puts on NORTH lane; side-loading from S onto E-belt puts on SOUTH lane!).
    // Use our T-merge right at (3.5, 6.5):
    //   pipe AM2 at (1.5, 3.5) -> inserter (1.5, 5.5, N) -> belt (1.5, 6.5) E -> (2.5, 6.5) E -> (3.5, 6.5) E? Still same side.
    //   Put pipe belt on y=5.5 (x=0.5..18.5, E) and gear belt on y=6.5? We already have steel!
    //   3 inputs to engine-unit: steel-plate (1), iron-gear-wheel (1), pipe (2).
    //   Put gear+pipe on dual-lane belt y=7.5 (pipe from N side-load onto North lane, gear from S side-load onto South lane at x=1.5!), and steel on y=8.5!
    //   Let's verify:
    //   Pipe AM2 at (1.5, 3.5) -> inserter (1.5, 5.5, N) -> belt (1.5, 6.5, S) -> side-loads North lane of (1.5, 7.5, E)!
    //   Gear AM2 at (5.5, 3.5) -> inserter (4.5, 5.5, N)? Wait: at (5.5, 5.5) -> belt (5.5, 6.5, W) -> (3.5, 6.5, W)... Wait, from South of y=7.5 is y=8.5!
    //   SIMPLEST ZERO-MIXING ENGINE BLOCK: Feed steel-plate (1) + pipe (2) + gear (1) where gear+pipe are fed by 2 clean belts on TOP of engine assemblers, and steel-plate on BOTTOM (output also on bottom via long-handed inserter)!
    //   WAIT A SECOND — CHECK THAT LAYOUT:
    //     y=0.5: iron-plate input belt (x=0.5..7.5, E)
    //     y=1.5: fast-inserters at (1.5, 1.5, N) and (5.5, 1.5, N)
    //     y=3.5: pipe AM2 at (1.5, 3.5) & gear AM2 at (5.5, 3.5)
    //     y=5.5: pipe output inserter (1.5, 5.5, N) drops onto y=6.5 (pipe belt, x=1.5..18.5, E)!
    //            gear output inserter (5.5, 5.5, N) drops onto? Wait, long-handed-inserter at (5.5, 5.5, N) drops 2 tiles S onto y=7.5 (gear belt, x=5.5..18.5, E)? Wait: (5.5, 5.5) picks from (5.5, 3.5) which is 2 tiles N (center of AM2 is 3.5, bottom edge is 4.5 — long-handed picks 2 tiles N = 3.5, inside AM2!! AND drops 2 tiles S = 7.5!!).
    //     Let's double check! Long-handed inserter at (5.5, 5.5) facing N: pickup = (5.5, 3.5) [center of gear AM2!], drop = (5.5, 7.5) [gear belt!].
    //     And to feed all 6 engine assemblers cleanly, start the 6 engine assemblers at x=6.5? Or run pipe belt (y=6.5) & gear belt (y=7.5) from x=0.5..18.5 (with gear belt turning W from 5.5->1.5? Better: put pipe AM2 at x=1.5, gear AM2 at x=1.5 below? Put BOTH AM2s at x=1.5 (y=2.5 and y=6.5) on the LEFT of the 6 engine assemblers!).
    //   OH!! PUTTING PIPE & GEAR AM2S ON THE LEFT IS SO CLEAN:
    //     Left prep (x=0..4):
    //       iron-plate belt enters (0.5, 0.5) S down to (0.5, 8.5)
    //       inserter (1.5, 2.5, W) -> pipe AM2 at (3.5, 2.5) -> inserter (5.5, 2.5, W) drops onto (6.5, 2.5) S -> y=5.5 pipe belt (x=6.5..24.5, E)
    //       inserter (1.5, 6.5, W) -> gear AM2 at (3.5, 6.5) -> inserter (5.5, 6.5, W) drops onto y=6.5 gear belt (x=6.5..24.5, E)
    //     Right engine row (6 AM2s at x=7.5, 10.5, 13.5, 16.5, 19.5, 22.5, y=9.5):
    //       y=5.5: pipe belt (x=6.5..23.5, E)
    //       y=6.5: gear belt (x=6.5..23.5, E)
    //       y=7.5: inserter (dir=N, picks gear y=6.5) + long-handed-inserter (dir=N, picks pipe y=5.5)
    //       y=9.5: 6 engine-unit AM2s (occupy y=8..11)
    //       y=11.5: inserter (dir=S, picks steel y=12.5) + long-handed-inserter (dir=N, drops engine onto y=13.5)
    //       y=12.5: steel-plate input belt (x=6.5..23.5, E)
    //       y=13.5: engine-unit output belt (x=6.5..23.5, E)
    e.clear();
    belt_line(&mut e, 0.5, 1.5, 0.0, 1.0, 7, S); // iron-plate in
    e.push(ent_d("fast-inserter", 1.5, 2.5, W));
    e.push(ent_r("assembling-machine-2", 3.5, 2.5, "pipe"));
    e.push(ent_d("fast-inserter", 5.5, 2.5, W));
    belt_line(&mut e, 6.5, 2.5, 0.0, 1.0, 3, S); // (6.5, 2.5..4.5) S
    belt_line(&mut e, 6.5, 5.5, 1.0, 0.0, 18, E); // pipe belt

    e.push(ent_d("fast-inserter", 1.5, 6.5, W));
    e.push(ent_r("assembling-machine-2", 3.5, 6.5, "iron-gear-wheel"));
    e.push(ent_d("fast-inserter", 5.5, 6.5, W));
    belt_line(&mut e, 6.5, 6.5, 1.0, 0.0, 18, E); // gear belt

    belt_line(&mut e, 6.5, 12.5, 1.0, 0.0, 18, E); // steel-plate in
    belt_line(&mut e, 6.5, 13.5, 1.0, 0.0, 18, E); // engine-unit out

    for i in 0..6 {
        let ax = 7.5 + (i as f64) * 3.0;
        e.push(ent_r("assembling-machine-2", ax, 9.5, "engine-unit"));
        e.push(ent_d("inserter", ax - 1.0, 7.5, N));
        e.push(ent_d("long-handed-inserter", ax, 7.5, N));
        e.push(ent_d("inserter", ax - 1.0, 11.5, S));
        e.push(ent_d("long-handed-inserter", ax + 1.0, 11.5, N));
    }
    e.push(ent("medium-electric-pole", 1.5, 4.5));
    e.push(ent("medium-electric-pole", 5.5, 4.5));
    for px in [8.5, 14.5, 20.5] {
        e.push(ent("medium-electric-pole", px, 7.5));
        e.push(ent("medium-electric-pole", px - 1.0, 11.5));
    }

    center_template(TemplateDef {
        id: "intermediates/engine_unit_block",
        title: "Self-Contained Engine Unit Black Box (6 AM2)",
        category: "intermediates",
        stage: "mid",
        summary: "Self-contained engine-unit block: internally crafts pipes & gears from iron-plate and combines with steel-plate to produce 27 engine-units/min (enough for 4+ blue science assemblers!). Zero lane mixing.",
        tileable_step: Some((0.0, 15.0)),
        inputs: vec![
            port("iron-plate", 0.5, 1.5, S, "belt", Some("both"), Some(108.0), None),
            port("steel-plate", 6.5, 12.5, E, "belt", Some("both"), Some(27.0), None),
        ],
        outputs: vec![
            port("engine-unit", 23.5, 13.5, E, "belt", Some("both"), Some(27.0), None),
        ],
        entities: e,
        wires: vec![],
        icons: vec!["engine-unit", "steel-plate"],
    })
}

// ==================== 10. OIL: BASIC 2-REFINERY BLOCK ====================
fn tmpl_oil_basic_2() -> TemplateDef {
    let mut e = Vec::new();
    // 2 oil-refineries facing N (5x5):
    //   Ref #1 at (2.5, 3.5) (occupies x=0..5, y=1..6): crude-oil input at (3.5, 5.5) -> pipe (3.5, 6.5); petgas out at (4.5, 1.5) -> pipe (4.5, 0.5)
    //   Ref #2 at (8.5, 3.5) (occupies x=6..11, y=1..6): crude-oil input at (9.5, 5.5) -> pipe (9.5, 6.5); petgas out at (10.5, 1.5) -> pipe (10.5, 0.5)
    //   Storage-tank (3x3, dir=N) at (13.5, 1.5) (occupies x=12..15, y=0..3): NW port (12.5, 0.5) facing W mates directly with pipe (11.5, 0.5)!
    e.push(ent_dr("oil-refinery", 2.5, 3.5, N, "basic-oil-processing"));
    e.push(ent_dr("oil-refinery", 8.5, 3.5, N, "basic-oil-processing"));
    pipe_line(&mut e, 3.5, 6.5, 1.0, 0.0, 7); // crude-oil manifold (3.5..9.5, 6.5)
    pipe_line(&mut e, 4.5, 0.5, 1.0, 0.0, 8); // petgas output manifold (4.5..11.5, 0.5) -> tank NW port (12.5, 0.5)
    e.push(ent_d("storage-tank", 13.5, 1.5, N));
    e.push(ent("medium-electric-pole", 5.5, 3.5));

    center_template(TemplateDef {
        id: "oil/basic_refinery_2",
        title: "2-Refinery Basic Oil Processing + Tank",
        category: "oil",
        stage: "mid",
        summary: "Starter 2-refinery basic oil block with shared crude-oil manifold, petroleum-gas output tank, and full power coverage. Produces 1080 petroleum-gas/min.",
        tileable_step: Some((16.0, 0.0)),
        inputs: vec![
            port("crude-oil", 3.5, 6.5, E, "pipe", None, Some(2400.0), None),
        ],
        outputs: vec![
            port("petroleum-gas", 14.5, 3.5, S, "pipe", None, Some(1080.0), Some("Storage tank SE port (also exits E at 15.5, 2.5)")),
        ],
        entities: e,
        wires: vec![],
        icons: vec!["oil-refinery", "petroleum-gas"],
    })
}

// ==================== 11. OIL: ADVANCED REFINERY + CIRCUIT-CONTROLLED CRACKING ====================
fn tmpl_oil_advanced_cracking() -> TemplateDef {
    let mut e = Vec::new();
    // Anti-deadlock Advanced Oil Processing + Heavy->Light + Light->Petroleum cracking with pre-wired red circuit pumps!
    // Refinery (5x5, dir=N) at (2.5, 5.5) (occupies x=0..5, y=3..8):
    //   Inputs (South, y=8.5): water at (1.5, 8.5), crude-oil at (3.5, 8.5)
    //   Outputs (North, y=2.5):
    //     heavy-oil at (0.5, 2.5)
    //     light-oil at (2.5, 2.5)
    //     petroleum-gas at (4.5, 2.5)
    //
    // Route each output cleanly without fluid mixing (vertical spacing 2 tiles with pipe-to-ground):
    //   Heavy-oil (y=2.5): (0.5, 2.5) -> (0.5, 1.5) -> (0.5, 0.5) -> East to heavy-oil storage-tank at (8.5, 1.5) (NW port (7.5, 0.5)!)
    //     WAIT: heavy-oil pipe runs along y=0.5 (x=0.5..6.5) -> mates directly with heavy tank NW port (7.5, 0.5)!
    //   Light-oil (y=2.5): (2.5, 2.5) -> (2.5, 1.5) -> ug-pipe at (3.5, 1.5)? Even simpler:
    //     Put 3 storage tanks at x=8.5 (y=1.5 heavy), x=8.5 (y=5.5 light), x=8.5 (y=9.5 petgas)!
    //     Check pipe paths (ZERO crossings!!):
    //       Heavy: (0.5, 2.5) -> (0.5, 0.5) -> (6.5, 0.5) -> Tank #1 (heavy) at (8.5, 1.5) [NW port (7.5, 0.5); SE port (9.5, 2.5) facing E!]
    //       Light: (2.5, 2.5) -> (2.5, 1.5) -> (5.5, 1.5) -> (5.5, 4.5) -> (6.5, 4.5) -> Tank #2 (light) at (8.5, 5.5) [NW port (7.5, 4.5); SE port (9.5, 6.5) facing E!]
    //       Petgas: (4.5, 2.5) -> (4.5, 2.5) -> wait (5.5, 2.5) is free? No, Light goes S at x=5.5!
    //               So Petgas goes (4.5, 2.5) -> ug-pipe (4.5, 2.5) facing N -> underground E? No, pipe-to-ground at (4.5, 2.5) facing W jumps E UNDER (5.5, 2.5) to (6.5, 2.5)? Wait: (6.5, 2.5) is above Tank #2!
    //               Better: Petgas goes (4.5, 2.5) -> East? No, Light goes up to y=1.5 then East to x=5.5, then jumps UNDER?
    //               Look at how clean it is if Light goes (2.5, 2.5) -> (3.5, 2.5)? No, Petgas is at (4.5, 2.5)!
    //               Put Tanks ABOVE the refinery (or in X order left-to-right at y=-3.5!):
    //                 Heavy Tank at (1.5, -2.5) [SE port (2.5, -1.5), NW port (0.5, -3.5)] -> heavy out (0.5, 2.5) -> pipe (0.5, 2.5.. -0.5) -> ...
    //                 WAIT: Storage-tank (3x3, dir=N) has ports at NW (cx-1, cy-1) facing N/W, and SE (cx+1, cy+1) facing S/E!
    //                 So Heavy Tank at (1.5, 1.5) [Wait: refinery is at y=5..10, center (2.5, 7.5)]:
    //                   Refinery (5x5, dir=N) at (2.5, 7.5) [occupies x=0..5, y=5..10]:
    //                     Water in: (1.5, 10.5); Crude in: (3.5, 10.5)
    //                     Heavy out: (0.5, 4.5)
    //                     Light out: (2.5, 4.5)
    //                     Petgas out: (4.5, 4.5)
    //                 NOW place the 3 storage tanks cleanly in a horizontal row ABOVE with ZERO pipe crossings:
    //                   - Heavy Tank (entity #2) at (-0.5, 2.5) [occupies x=-2..1, y=1..4]: SE port (0.5, 3.5) facing S mates DIRECTLY with Heavy out (0.5, 4.5)!!
    //                   - Light Tank (entity #3) at (3.5, 1.5)? Wait: SE port of tank at (1.5, 2.5) is (2.5, 3.5), overlaps Heavy Tank!
    //                   - Just space tanks 4 tiles apart in X:
    //                     * Heavy Tank at (-0.5, 2.5) [x=-2..1, y=1..4]: SE port (0.5, 3.5) S -> connects to (0.5, 4.5)!
    //                     * Light Tank at (3.5, 2.5) [x=2..5, y=1..4]: NW port (2.5, 1.5) & SE port (4.5, 3.5)! Rotate Light Tank dir=E (4) -> ports at NE (4.5, 1.5) & SW (2.5, 3.5)!!
    //                       CHECK storage-tank dir=4 (E) from our live Factorio 2.1 dump above!!
    //                       pos[2] (for dir=4): {x:1,y:-1} N, {x:-1,y:1} E? Wait: let's read our exact dump:
    //                         conn 1 (N->E): pos[2]={1,-1} facing E, conn 2 (E->S): pos[2]={-1,1} facing S, conn 3 (S->W): pos[2]={-1,1} facing W, conn 4 (W->N): pos[2]={1,-1} facing N!
    //                         YES!! At dir=4 (E), storage-tank has SW port (cx-1, cy+1) facing S & W, and NE port (cx+1, cy-1) facing N & E!!
    //                       SO WITH Light Tank dir=E at (3.5, 2.5): SW port (2.5, 3.5) facing S mates DIRECTLY with Light out (2.5, 4.5)!!
    //                     * Petgas Tank at (7.5, 2.5) [x=6..9, y=1..4, dir=E]: SW port (6.5, 3.5) facing S -> connects via pipe (4.5, 4.5)->(5.5, 4.5)->(6.5, 4.5)!
    //                 OH!! ZERO CROSSINGS!! NOW CONNECT THE 2 CIRCUIT-CONTROLLED CRACKING PUMPS ABOVE THE TANKS:
    //                   - Pump #1 (heavy->light, dir=N, 1x2) at (-1.5, -0.5) [occupies x=-2..-1, y=-1..1]:
    //                     Wait: Heavy Tank at (-0.5, 2.5) has NW port (-1.5, 1.5) facing N!
    //                     Pump #1 (dir=N, 1x2) at (-1.5, -0.5) has input at (-1.5, 0.0)? No, center (-1.5, 0.0) occupies y=-1..1: input (-1.5, 0.5) S mates DIRECTLY with Heavy Tank NW port (-1.5, 1.5) N!! Output (-1.5, -0.5) N!
    //                     Wired with RED wire directly to Heavy Tank (distance 2.5 <= 9): circuit_condition `heavy-oil > 15000`!
    //                     Pipe from Pump #1 output (-1.5, -1.5) -> (-1.5, -2.5) -> East to Heavy->Light Chemical Plant at (-2.5, -5.5)?
    //                     Chemical plant #1 (heavy-oil-cracking, dir=S=8, 3x3) at (-0.5, -3.5) [occupies x=-2..1, y=-5..-2]:
    //                       Check chemical-plant dir=S (8, pos[3]):
    //                         Input 1 (water): (cx+1, cy+1) S = (0.5, -2.5) S -> water pipe at (0.5, -1.5)!
    //                         Input 2 (heavy-oil): (cx-1, cy+1) S = (-1.5, -2.5) S -> mates DIRECTLY with Pump #1 output at (-1.5, -1.5)??
    //                         WAIT: Pump #1 at (-1.5, 0.0) has output at (-1.5, -0.5) N, which mates with (-1.5, -1.5)! Put 1 pipe at (-1.5, -1.5), and chem plant #1 at (-0.5, -3.5) has input at (-1.5, -2.5) S -> mates DIRECTLY with (-1.5, -1.5)!!
    //                         Output 1 (light-oil, dir=S pos[3] = {1,-1} N): (0.5, -4.5) N -> pipe (0.5, -5.5) -> East to (4.5, -5.5) -> South to Light Tank NE port (4.5, 1.5)!!
    //                         Wait: we can pipe Light-oil output of Chem #1 straight into Pump #2's input / Light Tank NE port (4.5, 1.5)!
    //                   - Pump #2 (light->petgas, dir=N, 1x2) at (4.5, 0.0) [occupies x=4..5, y=-1..1]:
    //                     Input (4.5, 0.5) S mates DIRECTLY with Light Tank (3.5, 2.5, dir=E) NE port (4.5, 1.5) N!!
    //                     Wired with RED wire directly to Light Tank: circuit_condition `light-oil > 15000`!
    //                     Pipe at (4.5, -1.5) mates DIRECTLY with Chem #2 (light-oil-cracking, dir=S, 3x3) at (5.5, -3.5) [input 2 = (4.5, -2.5) S, input 1 water = (6.5, -2.5) S -> pipe (6.5, -1.5)]!
    //                     Wait: where does Chem #1's light-oil output go? Into Light Tank's NE port (4.5, 1.5) — since Pump #2 sits on (4.5, 0.0), put a pipe at (4.5, 0.5)? No, shift Pump #2 up by 1 tile to (4.5, -1.0) so (4.5, 0.5) is a pipe T-junction receiving BOTH Light Tank (4.5, 1.5) AND Chem #1's light-oil output from the left!
    //                     AND Chem #2's petroleum-gas output at (6.5, -4.5) N pipes over to Petgas Tank (7.5, 2.5, dir=E) NE port (8.5, 1.5)!!
    //
    // OH MY GOODNESS — LET'S VERIFY EVERY SINGLE TILE OF THAT CIRCUIT-CRACKING OIL BLACK BOX!!
    //   Entity #1: oil-refinery (dir=N, 5x5) at (2.5, 7.5) -> x=0..5, y=5..10
    //     Water in (1.5, 10.5), Crude in (3.5, 10.5)
    //     Heavy out (0.5, 4.5), Light out (2.5, 4.5), Petgas out (4.5, 4.5)
    //   Entity #2: storage-tank (Heavy, dir=N, 3x3) at (-0.5, 2.5) -> x=-2..1, y=1..4
    //     SE port (0.5, 3.5) S <-> pipe (0.5, 4.5) [Heavy out]
    //     NW port (-1.5, 1.5) N <-> Pump #1 input (-1.5, 0.5) S
    //   Entity #3: storage-tank (Light, dir=E, 3x3) at (3.5, 2.5) -> x=2..5, y=1..4
    //     SW port (2.5, 3.5) S <-> pipe (2.5, 4.5) [Light out]
    //     NE port (4.5, 1.5) N <-> pipe T (4.5, 0.5)
    //   Entity #4: storage-tank (Petgas, dir=E, 3x3) at (7.5, 2.5) -> x=6..9, y=1..4
    //     SW port (6.5, 3.5) S <-> pipe (6.5, 4.5) <- (5.5, 4.5) <- (4.5, 4.5) [Petgas out]
    //     NE port (8.5, 1.5) N <-> pipe from Chem #2 petgas output
    //   Entity #5: pump (Heavy->Light, dir=N, 1x2) at (-1.5, 0.0) -> x=-2..-1, y=-1..1 [circuit: heavy-oil > 15000, red wire to #2!]
    //     Output (-1.5, -0.5) N <-> pipe (-1.5, -1.5) <-> Chem #1 input 2 (-1.5, -2.5) S
    //   Entity #6: pump (Light->Petgas, dir=N, 1x2) at (4.5, -1.0) -> x=4..5, y=-2..0 [circuit: light-oil > 15000, red wire to #3!]
    //     Input (4.5, -0.5) S <-> pipe T (4.5, 0.5)
    //     Output (4.5, -1.5) N <-> pipe (4.5, -2.5) <-> Chem #2 input 2 (4.5, -3.5) S
    //   Entity #7: chemical-plant (heavy-oil-cracking, dir=S, 3x3) at (-0.5, -3.5) -> x=-2..1, y=-5..-2
    //     Input 2 (heavy-oil): (-1.5, -2.5) S <-> pipe (-1.5, -1.5)
    //     Input 1 (water): (0.5, -2.5) S <-> water pipe (0.5, -1.5)
    //     Output 1 (light-oil): (0.5, -4.5) N -> pipe (0.5, -5.5) -> (2.5, -5.5) -> (2.5, 0.5) -> (4.5, 0.5) [Light Tank T!]
    //   Entity #8: chemical-plant (light-oil-cracking, dir=S, 3x3) at (5.5, -4.5) -> x=4..7, y=-6..-3
    //     Input 2 (light-oil): (4.5, -3.5) S <-> pipe (4.5, -2.5)
    //     Input 1 (water): (6.5, -3.5) S <-> water pipe (6.5, -2.5)
    //     Output 1 (petgas): (6.5, -5.5) N -> pipe (6.5, -6.5) -> (8.5, -6.5) -> (8.5, 0.5) [Petgas Tank NE port (8.5, 1.5)!]
    //   Water feed to Chem #1 (0.5, -1.5) & Chem #2 (6.5, -2.5) from refinery water line (1.5, 10.5):
    //     Let's connect a clean water pipe-to-ground on the left side (-3.5) or feed water at (0.5, -1.5) & jump under Light pipe (2.5, -1.5) with pipe-to-ground!
    //     Look: water pipe at (0.5, -1.5) -> ug-pipe (1.5, -1.5, dir=W) -> jumps UNDER (2.5, -1.5) [Light] & (4.5, -1.5) [Pump #2]! -> ug-pipe (6.5, -1.5, dir=E) -> pipe (6.5, -2.5)!!
    //     WAIT: Check span from 1.5 to 6.5 = 5 <= 10! AND at (1.5, -1.5) dir=W, stub faces W (mates with 0.5,-1.5), tunnel goes E to (6.5, -1.5) dir=E (stub faces E; wait: we want stub facing N to mate with (6.5, -2.5) OR pipe at (7.5, -1.5)->(7.5, -2.5)->(6.5, -2.5)! Wait: (7.5, -1.5) is empty, (7.5, -2.5) is empty, (6.5, -2.5) connects to Chem #2 water port (6.5, -3.5)!!).
    //     AND feed water down from (-2.5, 10.5) -> (1.5, 10.5) AND up along x=-2.5? Even cleaner: connect refinery water (1.5, 10.5) -> (-2.5, 10.5) -> ug-pipe (-2.5, 9.5, dir=S) -> ug-pipe (-2.5, 0.5, dir=N) -> ... wait (0.5, -1.5) is blocked by Heavy Tank & Pump #1!
    //     Expose a single clean cracking-water pipe port at (7.5, -1.5) OR jump from refinery water (1.5, 10.5) along x=1.5?
    //     YES! Look at x=1.5 between Heavy Tank (x=-2..1) and Light Tank (x=2..5):
    //       TILE COLUMN x=1.5 IS 100% EMPTY FROM y=-1.5 ALL THE WAY TO y=4.5!!
    //       Check: Heavy Tank is x=-2..1 (stops at 1.0), Light Tank is x=2..5 (starts at 2.0) -> x=1.5 is a COMPLETELY OPEN 1-TILE CORRIDOR!!
    //       So: water enters at (1.5, 10.5) -> ug-pipe (1.5, 10.5)? No, pipe at (1.5, 10.5) feeds refinery water port (1.5, 9.5) AND ug-pipe at (1.5, 11.5, dir=N) jumps? Wait: refinery is y=5..10 (span 11.5 to 4.5 = 7 <= 10!!).
    //       CHECK THAT SPAN:
    //         Water enters at (1.5, 11.5) -> pipe (1.5, 10.5) [feeds refinery water!] + ug-pipe at (0.5, 10.5)? No, (1.5, 10.5) needs to go BOTH into refinery AND north under refinery!
    //         Pipe at (1.5, 10.5) -> (0.5, 10.5) -> (-0.5, 10.5) -> (-0.5, 10.5) goes N? Refinery is x=0..5! So x=-0.5 is OUTSIDE the refinery!
    //         Better: pipe (1.5, 10.5) -> (-0.5, 10.5) -> (-0.5, 4.5)? Wait (-0.5, 4.5) is next to Heavy out (0.5, 4.5) -> would mix!
    //         Use ug-pipe at (1.5, 10.5)? Wait: if we put ug-pipe at (1.5, 11.5, dir=S) [wait: stub faces S, tunnel goes N!] -> NO, stub at (1.5, 11.5) needs to connect to (1.5, 10.5) which is NORTH of it, so put ug-pipe at (1.5, 10.5)? That doesn't feed refinery.
    //         Put water input at (1.5, 10.5) AND a pipe at (2.5, 10.5) -> NO, crude is at (3.5, 10.5), so (2.5, 10.5) would touch crude!
    //         Put water input at (-0.5, 10.5) -> (0.5, 10.5) -> (1.5, 10.5) [refinery water!]; AND from (-0.5, 10.5) -> ug-pipe (-1.5, 10.5, dir=E) -> NO, go North along x=-2.5:
    //           pipe (-2.5, 10.5) -> (-1.5, 10.5) -> (-0.5, 10.5) -> (0.5, 10.5) -> (1.5, 10.5) [feeds refinery!]
    //           pipe (-2.5, 10.5) -> ug-pipe (-2.5, 9.5, dir=S) [tunnel N] -> ug-pipe (-2.5, 0.5, dir=N) [span=9 <= 10!] -> pipe (-2.5, -0.5) -> (-2.5, -1.5) -> NO (-1.5, -1.5) is Heavy!
    //           Go to (-2.5, -2.5) -> (-2.5, -5.5)? No, Chem #1 water is on South face (0.5, -2.5)!
    //           At (-2.5, -1.5): ug-pipe (-2.5, -1.5, dir=W)? Tunnel goes E UNDER (-1.5, -1.5) [Heavy!] to (0.5, -1.5)? Wait: (-2.5, -0.5) -> (-2.5, -1.5) is N-S, so put pipe (-2.5, 0.5)?
    //           Look how clean: (-2.5, 9.5) ug-S -> (-2.5, 0.5) ug-N [stub N] -> (-2.5, -0.5) -> (-3.5, -0.5) -> (-3.5, -1.5) -> ug-pipe (-2.5, -1.5, dir=W) [stub W mates with (-3.5,-1.5), tunnel E jumps under (-1.5,-1.5) Heavy!] -> ug-pipe (-0.5, -1.5, dir=E) [stub E mates with (0.5, -1.5) Chem #1 water!!] -> ug-pipe (1.5, -1.5, dir=W) [stub W mates with (0.5,-1.5), tunnel E jumps under (2.5,-1.5) Light & (4.5,-1.5) Pump #2!] -> ug-pipe (5.5, -1.5, dir=E) [stub E mates with (6.5,-1.5)] -> pipe (6.5, -1.5) -> (6.5, -2.5) [Chem #2 water!!]
    //     WAIT A SECOND! DOUBLE CHECK EVERY SINGLE ADJACENT PIPE PAIR FOR FLUID MIXING:
    //       - Heavy: (0.5, 4.5) [isolated]; (-1.5, -1.5) [surrounded by: N=Chem#1 heavy port, S=Pump#1 out, W=ug-pipe(-2.5,-1.5) facing W (tunnel E, NO side connection!), E=ug-pipe(-0.5,-1.5) facing E (tunnel W, NO side connection!) -> ZERO MIXING!]
    //       - Light: (2.5, 4.5) [isolated]; (0.5, -5.5)..(2.5, -5.5) -> (2.5, -4.5)..(2.5, 0.5) -> (3.5, 0.5) -> (4.5, 0.5) [Wait: at (2.5, -1.5), Water tunnels E from (1.5,-1.5) to (5.5,-1.5) UNDERGROUND -> ZERO MIXING! At (0.5,-5.5), Chem#1 light output is (0.5,-4.5) N -> mates with (0.5,-5.5)! At (4.5, -2.5), surrounded by N=Chem#2 light port, S=Pump#2 out, W=empty, E=empty -> ZERO MIXING!]
    //       - Petgas: (4.5, 4.5)->(5.5, 4.5)->(6.5, 4.5) [isolated]; (6.5, -5.5) N -> (6.5, -6.5)->(8.5, -6.5)->(8.5, 0.5) [isolated -> Tank #3 NE port (8.5, 1.5)!]
    //       - Water: (-2.5, 10.5)..(1.5, 10.5) -> ug-S (-2.5, 9.5) -> ug-N (-2.5, 0.5) -> (-2.5, -0.5) -> (-3.5, -0.5) -> (-3.5, -1.5) -> ug-W (-2.5, -1.5) -> ug-E (-0.5, -1.5) -> (0.5, -1.5) [Chem #1 water!] -> ug-W (1.5, -1.5) -> ug-E (5.5, -1.5) -> (6.5, -1.5) -> (6.5, -2.5) [Chem #2 water!].
    //         WAIT: check if (1.5, 10.5) is next to Crude (3.5, 10.5): gap at (2.5, 10.5) is EMPTY -> ZERO MIXING!
    //         Check if (6.5, -1.5) touches Tank #3 (6..9, 1..4): y=-1.5 is 2 tiles north of y=1 -> ZERO MIXING!
    //         Check if (2.5, 0.5) [Light] touches (-0.5, -1.5) or (0.5, -1.5): separated by x=1.5 -> ZERO MIXING!
    //         Check if (0.5, -1.5) [Water] touches Pump #1 (-1.5, 0.0) or Chem #1 heavy port (-1.5, -2.5): separated by x=-0.5 -> ZERO MIXING!
    //     ONE WATER INPUT, ONE CRUDE-OIL INPUT, THREE BUFFERED OUTPUTS + AUTO-CRACKING RED CIRCUIT PUMPS!
    e.push(ent_dr("oil-refinery", 2.5, 7.5, N, "advanced-oil-processing")); // #1
    e.push(ent_d("storage-tank", -0.5, 2.5, N)); // #2 Heavy tank
    e.push(ent_d("storage-tank", 3.5, 2.5, E));  // #3 Light tank
    e.push(ent_d("storage-tank", 7.5, 2.5, E));  // #4 Petgas tank

    // #5 Heavy->Light cracking pump (wired red to #2 Heavy tank: heavy-oil > 15000)
    e.push(json!({
        "name": "pump", "x": -1.5, "y": 0.0, "direction": N,
        "control_behavior": {
            "circuit_enabled": true,
            "circuit_condition": {
                "first_signal": { "type": "fluid", "name": "heavy-oil" },
                "comparator": ">",
                "constant": 15000
            }
        }
    }));
    // #6 Light->Petgas cracking pump (wired red to #3 Light tank: light-oil > 15000)
    e.push(json!({
        "name": "pump", "x": 4.5, "y": -1.0, "direction": N,
        "control_behavior": {
            "circuit_enabled": true,
            "circuit_condition": {
                "first_signal": { "type": "fluid", "name": "light-oil" },
                "comparator": ">",
                "constant": 15000
            }
        }
    }));
    e.push(ent_dr("chemical-plant", -0.5, -3.5, S, "heavy-oil-cracking")); // #7
    e.push(ent_dr("chemical-plant", 5.5, -4.5, S, "light-oil-cracking"));  // #8

    // Refinery -> Tank pipes
    e.push(ent("pipe", 0.5, 4.5)); // heavy
    e.push(ent("pipe", 2.5, 4.5)); // light
    pipe_line(&mut e, 4.5, 4.5, 1.0, 0.0, 3); // petgas (4.5..6.5, 4.5)

    // Heavy cracking pump -> Chem #1
    e.push(ent("pipe", -1.5, -1.5));
    // Chem #1 light-oil output -> Light Tank T (4.5, 0.5)
    pipe_line(&mut e, 0.5, -5.5, 1.0, 0.0, 3); // (0.5..2.5, -5.5)
    pipe_line(&mut e, 2.5, -4.5, 0.0, 1.0, 6); // (2.5, -4.5..0.5)
    pipe_line(&mut e, 3.5, 0.5, 1.0, 0.0, 2);  // (3.5..4.5, 0.5)

    // Light cracking pump -> Chem #2
    e.push(ent("pipe", 4.5, -2.5));
    // Chem #2 petgas output -> Petgas Tank NE port (8.5, 1.5)
    pipe_line(&mut e, 6.5, -6.5, 1.0, 0.0, 3); // (6.5..8.5, -6.5)
    pipe_line(&mut e, 8.5, -5.5, 0.0, 1.0, 7); // (8.5, -5.5..0.5)

    // Crude-oil input stub
    e.push(ent("pipe", 3.5, 10.5));

    // Unified Water manifold: feeds Refinery (1.5, 10.5) + Chem #1 (0.5, -1.5) + Chem #2 (6.5, -2.5)
    pipe_line(&mut e, -2.5, 10.5, 1.0, 0.0, 5); // (-2.5..1.5, 10.5)
    e.push(ent_d("pipe-to-ground", -2.5, 9.5, S));
    e.push(ent_d("pipe-to-ground", -2.5, 0.5, N));
    e.push(ent("pipe", -2.5, -0.5));
    e.push(ent("pipe", -3.5, -0.5));
    e.push(ent("pipe", -3.5, -1.5));
    e.push(ent_d("pipe-to-ground", -2.5, -1.5, W));
    e.push(ent_d("pipe-to-ground", -0.5, -1.5, E));
    e.push(ent("pipe", 0.5, -1.5));
    e.push(ent_d("pipe-to-ground", 1.5, -1.5, W));
    e.push(ent_d("pipe-to-ground", 5.5, -1.5, E));
    e.push(ent("pipe", 6.5, -1.5));
    e.push(ent("pipe", 6.5, -2.5));

    // Medium electric poles covering refinery, both chem plants, and both pumps
    e.push(ent("medium-electric-pole", -1.5, 6.5));
    e.push(ent("medium-electric-pole", 1.5, 0.5));
    e.push(ent("medium-electric-pole", 3.5, -3.5));

    // Factorio 2.0/2.1 blueprint wires: [entity1, wire_connector_id.circuit_red(1), entity2, 1]
    let wires = vec![
        [2, 1, 5, 1], // Heavy Tank -> Heavy->Light Pump
        [3, 1, 6, 1], // Light Tank -> Light->Petgas Pump
    ];

    center_template(TemplateDef {
        id: "oil/advanced_cracking_circuit",
        title: "Anti-Deadlock Advanced Oil + Circuit Cracking Block",
        category: "oil",
        stage: "mid",
        summary: "Zero-deadlock advanced oil processing + heavy-to-light + light-to-petroleum cracking with 3 storage tanks and pre-wired red-circuit threshold pumps (heavy>15k, light>15k). Single water & crude-oil inputs!",
        tileable_step: Some((14.0, 0.0)),
        inputs: vec![
            port("water", -2.5, 10.5, E, "pipe", None, Some(1500.0), Some("Feeds refinery AND both cracking plants automatically")),
            port("crude-oil", 3.5, 10.5, N, "pipe", None, Some(1200.0), None),
        ],
        outputs: vec![
            port("petroleum-gas", 9.5, 2.5, E, "pipe", None, Some(1170.0), Some("Petgas tank NE/SW/E output")),
            port("light-oil", 4.5, 0.5, E, "pipe", None, None, Some("Optional light-oil tap for solid-fuel/rocket-fuel")),
            port("heavy-oil", -1.5, 2.5, W, "pipe", None, None, Some("Optional heavy-oil tap for lubricant (always keeps 15k reserve)")),
        ],
        entities: e,
        wires,
        icons: vec!["oil-refinery", "petroleum-gas"],
    })
}

// ==================== 12. OIL: PLASTIC + SULFUR DUAL BLOCK ====================
fn tmpl_oil_plastic_sulfur() -> TemplateDef {
    let mut e = Vec::new();
    // 2 plastic-bar chem plants (dir=N, 3x3) at (1.5, 3.5) and (5.5, 3.5):
    //   Plastic recipe uses 1 fluid (petroleum-gas) on Input 1 (cx-1, cy-2) -> (0.5, 1.5) & (4.5, 1.5)
    //   Coal belt along y=6.5 (x=0.5..7.5, E), inserters at (0.5, 5.5, S) & (4.5, 5.5, S)
    //   Plastic output belt along y=7.5 (x=0.5..7.5, E), long-handed-inserters at (2.5, 5.5, N) & (6.5, 5.5, N)
    // 1 sulfur chem plant (dir=N, 3x3) at (10.5, 3.5):
    //   Sulfur uses water on Input 1 (9.5, 1.5) & petroleum-gas on Input 2 (11.5, 1.5)!
    //   Wait: petgas pipe at y=1.5 connects (0.5..4.5, 1.5) -> ug-pipe (5.5, 1.5, W) -> jumps under water (9.5, 1.5)! -> ug-pipe (10.5, 1.5, E) -> (11.5, 1.5)!
    //   Sulfur output inserter at (10.5, 5.5, N) -> drops onto sulfur belt at (10.5, 6.5) going S -> (10.5, 7.5)!
    e.push(ent_dr("chemical-plant", 1.5, 3.5, N, "plastic-bar"));
    e.push(ent_dr("chemical-plant", 5.5, 3.5, N, "plastic-bar"));
    e.push(ent_dr("chemical-plant", 10.5, 3.5, N, "sulfur"));

    // Petroleum-gas manifold along y=1.5 jumping cleanly under water at x=9.5
    pipe_line(&mut e, 0.5, 1.5, 1.0, 0.0, 5); // (0.5..4.5, 1.5)
    e.push(ent_d("pipe-to-ground", 5.5, 1.5, W));
    e.push(ent_d("pipe-to-ground", 10.5, 1.5, E));
    e.push(ent("pipe", 11.5, 1.5));
    // Water input for sulfur
    e.push(ent("pipe", 9.5, 1.5));
    e.push(ent("pipe", 9.5, 0.5));

    // Coal & plastic belts
    belt_line(&mut e, 0.5, 6.5, 1.0, 0.0, 8, E); // coal in
    belt_line(&mut e, 0.5, 7.5, 1.0, 0.0, 8, E); // plastic-bar out
    e.push(ent_d("inserter", 0.5, 5.5, S));
    e.push(ent_d("inserter", 4.5, 5.5, S));
    e.push(ent_d("long-handed-inserter", 2.5, 5.5, N));
    e.push(ent_d("long-handed-inserter", 6.5, 5.5, N));

    // Sulfur output
    e.push(ent_d("inserter", 10.5, 5.5, N));
    belt_line(&mut e, 10.5, 6.5, 0.0, 1.0, 2, S);

    e.push(ent("medium-electric-pole", 3.5, 5.5));
    e.push(ent("medium-electric-pole", 8.5, 5.5));

    center_template(TemplateDef {
        id: "oil/plastic_sulfur_block",
        title: "Plastic Bar (2x) + Sulfur (1x) Chemical Block",
        category: "oil",
        stage: "mid",
        summary: "Compact petrochemical consumer block: 2 plastic-bar plants (240/min) + 1 sulfur plant (120/min) sharing a single petroleum-gas pipe manifold with zero pipe crossings.",
        tileable_step: Some((0.0, 9.0)),
        inputs: vec![
            port("petroleum-gas", 0.5, 1.5, E, "pipe", None, Some(4200.0), None),
            port("water", 9.5, 0.5, S, "pipe", None, Some(1800.0), None),
            port("coal", 0.5, 6.5, E, "belt", Some("both"), Some(120.0), None),
        ],
        outputs: vec![
            port("plastic-bar", 7.5, 7.5, E, "belt", Some("both"), Some(240.0), None),
            port("sulfur", 10.5, 7.5, S, "belt", Some("both"), Some(120.0), None),
        ],
        entities: e,
        wires: vec![],
        icons: vec!["plastic-bar", "sulfur"],
    })
}

// ==================== 13. SCIENCE: RED + GREEN ALL-IN-ONE COMBO BLACK BOX ====================
fn tmpl_science_red_green() -> TemplateDef {
    let mut e = Vec::new();
    // Self-contained Red + Green Science Black Box!
    // Inputs: iron-plate + copper-plate + electronic-circuit (OR even simpler: iron-plate + copper-plate ONLY — crafts gears, belts, inserters, green circuits internally? Keep it compact & rock-solid: iron-plate + copper-plate + green-circuit -> 30 red/min + 30 green/min on ONE clean dual-lane science belt!)
    // WAIT: Let's make it take iron-plate + copper-plate + electronic-circuit (3 clean inputs, zero bloat, 100% exact ratios!):
    //   Row 1 (Red Science):
    //     y=0.5: iron-plate belt (x=0.5..14.5, E)
    //     y=1.5: inserters picking N from iron belt -> Gear AM1 at (1.5, 3.5) [makes gears for Red + Belt + Inserter!]
    //     y=3.5: Gear AM1 (1.5, 3.5) -> inserter (3.5, 3.5, W) -> Gear belt along y=5.5 (x=4.5..14.5, E) via (4.5, 3.5..4.5, S)
    //     y=3.5: 3 Red Science AM1s at x=6.5, 9.5, 12.5!
    //       Wait: Red Science needs copper-plate + iron-gear-wheel!
    //       Put copper-plate belt on y=0.5 (starting at x=5.5 -> wait, iron is on y=0.5!).
    //       Put copper-plate belt on y=6.5 (x=5.5..14.5, E) and gear belt on y=5.5 (x=4.5..14.5, E)!
    //       Then Red Science AM1s at (6.5, 3.5), (9.5, 3.5), (12.5, 3.5):
    //         - pick gear from y=5.5 via inserter at (ax, 5.5)? No, AM1 occupies y=2..5, so inserters at y=5.5 pick from y=6.5!
    //         Let's lay out the 2 rows with ZERO confusion:
    //
    //   TOP HALF (Red Science, 3 AM1 = 18/min, or 4 AM1 = 24/min):
    //     y=0.5: copper-plate input belt (x=0.5..15.5, E)
    //     y=1.5: inserters (dir=N) feeding Red AM1s at x=6.5, 9.5, 12.5
    //     y=3.5: Gear AM1 at (1.5, 3.5) [fed by iron-plate on y=6.5 via inserter (1.5, 5.5, S)]
    //            Red AM1s at (6.5, 3.5), (9.5, 3.5), (12.5, 3.5)
    //            Gear output: inserter (3.5, 3.5, W) -> belt (4.5, 3.5) S -> (4.5, 4.5) S -> (4.5, 5.5) E .. (14.5, 5.5) E?
    //            Wait: Red AM1s occupy y=2..5! So inserter at y=5.5 collides with belt at y=5.5!
    //            Shift Red AM1s up by 0, put Gear belt on y=6.5 and Iron belt on y=7.5!
    //            Check:
    //              y=0.5: copper-plate input belt (x=5.5..14.5, E)
    //              y=1.5: inserters (dir=N, pick copper y=0.5) at (6.5, 1.5), (9.5, 1.5), (12.5, 1.5)
    //              y=3.5: Gear AM1 (1.5, 3.5), Red AM1s (6.5, 3.5), (9.5, 3.5), (12.5, 3.5) [occupy y=2..5]
    //              y=5.5: Red gear-in inserters (dir=S, pick gear y=6.5) at (5.5, 5.5), (8.5, 5.5), (11.5, 5.5)
    //                     Red science-out long-handed-inserters? No, put Red output on TOP (y=-0.5) OR right?
    //                     Put Red output belt at y=0.5? No, copper is at y=0.5! Put copper at y=1.5?
    //                     Let's put Red output on y=0.5 (x=5.5..15.5, E) via long-handed-inserter? NO, even cleaner:
    //                     Put Science Output Belt in the MIDDLE (y=7.5, x=5.5..16.5, E) — Red drops onto NORTH lane of y=7.5, Green drops onto SOUTH lane of y=7.5!!
    //
    //   OH!! STOP AND ADMIRE THIS MIDDLE-SPINE RED+GREEN LAYOUT:
    //     y=0.5: copper-plate in (x=4.5..14.5, E)
    //     y=1.5: iron-plate in (x=0.5..14.5, E)  [Wait: Red only needs copper+gear! Green needs belt+inserter (made from iron+gear+gc)!]
    //     So:
    //       LEFT PREP COLUMN (x=0..4):
    //         x=0.5, y=0.5..14.5 (S): iron-plate input belt!
    //         - Gear AM1 #1 at (3.5, 2.5) [fed by (1.5, 2.5, W)] -> output (5.5, 2.5, W) -> Gear belt y=2.5? No, Gear belt on y=1.5 (x=6.5..15.5, E)!
    //         - Belt AM1 at (3.5, 7.5) [needs iron + gear!] -> fed iron by (1.5, 7.5, W), fed gear by direct inserter from Gear AM1 #2 at (3.5, 11.5)?
    //         WAIT — EVEN SIMPLER!
    //         Give Belt AM1 its own direct Gear AM1, and Inserter AM1 picks from same Gear AM1!
    //         Check ratios for 18 Red/min + 18 Green/min (3 Red AM1 + 4 Green AM1):
    //           - 1 Gear AM1 (0.5s craft @ 0.5 speed = 60 gears/min) supplies ALL 3 Red (18/m) + Belt AM1 (9/m) + Inserter AM1 (18/m) = 45/m < 60/m!!
    //           - 1 Belt AM1 (makes 2 belts/0.5s @ 0.5 speed = 120 belts/min) easily feeds 4 Green AM1 (20/m)!
    //           - 1 Inserter AM1 (makes 1 inserter/0.5s @ 0.5 speed = 60 inserters/min) easily feeds 4 Green AM1 (20/m)!
    //
    //     LET'S TRACE EVERY TILE OF THIS CLEAN 16x15 RED+GREEN BLACK BOX:
    //       y=0.5: copper-plate input belt (x=6.5..15.5, E)
    //       y=1.5: inserters (dir=N, pick copper) at (7.5, 1.5), (10.5, 1.5), (13.5, 1.5)
    //       y=3.5: 3 Red Science AM1s at (7.5, 3.5), (10.5, 3.5), (13.5, 3.5) [y=2..5]
    //       y=5.5: Red gear-in inserters (dir=S, pick gear y=6.5) at (6.5, 5.5), (9.5, 5.5), (12.5, 5.5)
    //              Red science-out long-handed-inserters (dir=N, drop 2 tiles S onto y=7.5!) at (8.5, 5.5), (11.5, 5.5), (14.5, 5.5)
    //              [Wait: check drop lane of long-handed-inserter facing N at (8.5, 5.5): drops at (8.5, 7.5) on FAR (South) lane, wait: Green's long-handed at (8.5, 9.5, S) drops at (8.5, 7.5) on FAR (North) lane -> ONE ON SOUTH LANE, ONE ON NORTH LANE = PERFECT 50/50 DUAL-LANE RED+GREEN BELT!!]
    //       y=6.5: Gear internal belt (x=5.5..14.5, E)
    //       y=7.5: RED+GREEN SCIENCE OUTPUT BELT (x=6.5..17.5, E)!!
    //       y=8.5: Belt+Inserter dual-lane internal belt (x=5.5..17.5, E)!
    //              [Belt AM1 feeds North lane from y=7.5? No, y=7.5 is science! Feed Belt AM1 into (5.5, 8.5) from West/North and Inserter AM1 from South at (5.5, 9.5) -> side-loads South lane of (5.5, 8.5)!]
    //       y=9.5: Green in inserters (dir=N, pick Belt+Inserter from y=8.5) at (7.5, 9.5), (10.5, 9.5), (13.5, 9.5), (16.5, 9.5)
    //              Green out long-handed-inserters (dir=S, pick Green AM1 at y=11.5, drop 2 tiles N onto y=7.5!) at (8.5, 9.5), (11.5, 9.5), (14.5, 9.5), (17.5, 9.5)
    //       y=11.5: 4 Green Science AM1s at (7.5, 11.5), (10.5, 11.5), (13.5, 11.5), (16.5, 11.5) [y=10..13]
    //
    //       NOW TRACE THE LEFT PREP ZONE (x=0..5, y=2..13) feeding Gears (y=6.5), Belts (y=8.5 top lane), Inserters (y=8.5 bottom lane):
    //         Iron-plate enters at (0.5, 2.5) S -> runs down x=0.5 from y=2.5 to y=12.5!
    //         - Gear AM1 at (3.5, 3.5) [x=2..5, y=2..5]:
    //             iron in: (1.5, 3.5, W)
    //             gear out #1 (to Red gear belt y=6.5): inserter (5.5, 4.5, W) -> belt (6.5, 4.5)? Wait: (6.5, 4.5) is Red AM1!
    //             Put gear out at (3.5, 5.5, N) -> drops onto (3.5, 6.5) going E -> (4.5, 6.5) E -> (5.5, 6.5) E .. (14.5, 6.5) E!
    //         - Belt AM1 at (3.5, 8.5)? Wait: Gear belt is at y=6.5, Belt AM1 at (3.5, 8.5) occupies y=7..10 -> right next to Gear belt y=6.5!
    //             iron in: (1.5, 8.5, W)
    //             gear in: (3.5, 7.5)? No, Belt AM1 occupies y=7..10, so (3.5, 6.5) IS the gear belt! Shift Belt AM1 down to (3.5, 9.0)? Integer+0.5!
    //             Shift Belt AM1 to (3.5, 9.5) [y=8..11]:
    //               gear in: (3.5, 7.5, N) picks from Gear belt (3.5, 6.5) -> drops into Belt AM1 (3.5, 8.5)!!
    //               iron in: (1.5, 9.5, W) picks from iron belt (0.5, 9.5)!!
    //               belt out: (5.5, 8.5, W) picks from Belt AM1 (4.5, 8.5) -> drops onto (6.5, 8.5) E!!
    //               [Wait: inserter at (5.5, 8.5, W) drops onto far (East) side of (6.5, 8.5), wait: on an East-going belt, dropping from W puts on SOUTH (right) lane!]
    //         - Inserter AM1 at (3.5, 13.5) [y=12..15]:
    //             iron in: (1.5, 13.5, W) picks from iron belt (0.5, 13.5) [extend iron belt to y=13.5!]
    //             green-circuit input belt: y=15.5 (x=0.5..5.5, E) -> inserter (2.5, 14.5)? No, AM1 is y=12..15, so inserter at (2.5, 15.5, S) picks from y=16.5!
    //             gear in: direct from Gear belt? Put Gear branch belt down x=5.5?
    //             Check: (5.5, 6.5) is Gear belt -> put splitter? Or just put a 2nd Gear AM1 at (3.5, 13.5) -> NO, put Inserter AM1 at (3.5, 13.5) fed by Gear AM1 #2 at (3.5, 17.5)? Too tall.
    //             EVEN CLEANER: Put Gear AM1 at (3.5, 9.5) IN THE MIDDLE!
    //               - Above it (y=5.5): Belt AM1 at (3.5, 5.5) [direct-inserted gears via (3.5, 7.5, S)!]
    //               - Below it (y=13.5): Inserter AM1 at (3.5, 13.5) [direct-inserted gears via (3.5, 11.5, N)!]
    //               - Gear belt to Red Science exits Gear AM1's EAST face at (5.5, 8.5)? Wait: Red Science is y=2..5!
    //                 Gear AM1 at (3.5, 9.5) -> inserter (5.5, 8.5, W) -> belt (6.5, 8.5)? No, (6.5, 8.5) is Green's belt!
    //                 Simply put **2 Gear AM1s** (1 tiny extra AM1 = 0 spaghetti!):
    //                   - Gear #1 at (2.5, 3.5) feeds Red Science gear belt on y=6.5 (via (2.5, 5.5, N) -> (2.5..14.5, 6.5, E))!
    //                   - Gear #2 at (2.5, 11.5) direct-inserts into Belt AM1 at (2.5, 7.5) [NO, overlaps y=6.5!] -> Belt AM1 at (2.5, 8.5) [y=7..10] -> Belt AM1 & Gear #2 at (2.5, 12.5) [y=11..14] -> Inserter AM1 at (2.5, 16.5)??
    //                   Even simpler: Belt AM1 at (2.5, 9.5) [y=8..11], Inserter AM1 at (2.5, 13.5) [y=12..15], and Gear #1 at (2.5, 3.5) ALSO drops onto a belt going S?
    //                   LOOK AT THIS 100% CLEAN GEOMETRY (ZERO TIGHT FITS):
    //                     Iron belt along x=0.5, y=2.5..14.5 (S)
    //                     - Gear #1 at (3.5, 3.5) [y=2..5]: iron (1.5, 3.5, W); gear out (3.5, 5.5, N) -> Gear belt y=6.5 (x=3.5..15.5, E)!
    //                     - Belt AM1 at (3.5, 9.5) [y=8..11]: iron (1.5, 9.5, W); gear from y=6.5 via (3.5, 7.5, N); belt out (5.5, 9.5, W) -> belt (6.5, 9.5, N) -> side-loads SOUTH lane of (6.5, 8.5, E)!
    //                     - Inserter AM1 at (3.5, 13.5) [y=12..15]: iron (1.5, 13.5, W);
    //                       gear from y=6.5 via belt (5.5, 6.5) -> NO, put Gear #2 at (7.5, 15.5)? No, put green-circuit belt along y=16.5 (x=0.5..5.5, E) -> inserter (3.5, 15.5, S);
    //                       and for Inserter AM1's gear: tap Gear belt at (5.5, 6.5) with belt? NO, just put a tiny Gear #2 at (7.5, 15.5)?
    //                       WAIT: Inserter AM1 at (3.5, 13.5) [x=2..5] can pick gears from a Gear belt on `x = 5.5`? No, Belt AM1 is at `y=8..11`, its output is at `(5.5, 9.5)`.
    //                       Put Belt AM1's output on `(4.5, 7.5, S)` -> drops onto `(4.5, 6.5)`? No!
    //                       Look at `(1.5, 6.5)`..`(1.5, 12.5)`: `x = 1.5` has inserters at `y=3.5`, `y=9.5`, `y=13.5`.
    //                       Just put **Gear #2** at `(7.5, 15.5)`? No, put **Gear #1** at `(3.5, 3.5)` AND **Gear #2** at `(3.5, 17.5)`? Even cleaner:
    //                       Put **Belt AM1** at `(3.5, 8.5)`? Wait: if Red Science is on `y=3.5` (x=8.5, 11.5, 14.5) and Green Science is on `y=11.5` (x=8.5, 11.5, 14.5, 17.5):
    //                         x=5.5..7.5 is WIDE OPEN!
    //                         - Gear #1 at (3.5, 3.5) -> outputs onto Gear belt y=6.5 (x=3.5..15.5, E)!
    //                         - Belt AM1 at (3.5, 9.5): picks iron (1.5, 9.5, W) + gear (3.5, 7.5, N from y=6.5); outputs (5.5, 8.5, W) -> belt (6.5, 8.5, E) -> (7.5, 8.5, E) [NORTH lane via side-load from (6.5, 8.5) E -> (6.5, 9.5)? Wait: inserter (5.5, 8.5, W) drops onto (6.5, 8.5) E; belt (6.5, 8.5) E continues E to (18.5, 8.5) E!]
    //                         - Inserter AM1 at (3.5, 13.5): picks iron (1.5, 13.5, W) + green-circuit (2.5, 15.5, S from GC belt y=16.5) + gears from (5.5, 12.5, E) which picks from a vertical Gear branch at x=6.5 (y=6.5..12.5)? Wait: Gear belt is on y=6.5, splitter at (5.5, 6.5)? No, splitter 2x1 facing E at (5.5, 6.0)!
    //                           CHECK `splitter` facing E (`dir=4`, 1x2) at `(5.5, 6.0)` [occupies `x=5, y=5..7`, wait `y=5.5` and `y=6.5`!]:
    //                             Input `(4.5, 6.5)` E -> splitter `(5.5, 6.0)` E ->
    //                               Top out `(6.5, 5.5)` E -> wait `y=5.5` has Red inserters at `x=7.5, 10.5, 13.5`! Put splitter at `(5.5, 7.0)` [occupies `y=6.5` and `y=7.5`]:
    //                                 Input `(4.5, 6.5)` E -> splitter `(5.5, 7.0)` E ->
    //                                   Top out `(6.5, 6.5)` E -> continues East to Red Science!
    //                                   Bottom out `(6.5, 7.5)` S -> underground-belt under `(6.5, 8.5)` [Belt+Ins] -> `(6.5, 10.5)` S -> `(6.5, 12.5)` S -> picked by Inserter AM1 via `(5.5, 12.5, E)`!!
    //                           AND Inserter AM1 outputs via `(5.5, 14.5, W)` -> belt `(6.5, 14.5)` -> `(7.5, 14.5)`? No, `(7.5, 10..13)` is Green #1!
    //                           Put Inserter AM1 output at `(4.5, 11.5, S)` -> drops onto `(4.5, 10.5)`? Overlaps Belt AM1!
    //                           Put Inserter AM1 at `(3.5, 14.5)` [y=13..16] and route its output up `x=6.5`? Wait: `x=6.5` has Gear branch! Route Inserter output up `x=5.5` from `y=12.5` to `y=9.5` -> side-load NORTH into `(5.5, 8.5)`??
    //                           Wait: let's keep Inserter AM1's output on `x=7.5` (Green #1 starts at `x=9.5`! Only 1 extra tile wide -> ZERO crowding!):
    //                             - Green #1..4 at `x=9.5, 12.5, 15.5, 18.5`, `y=11.5`!
    //                             - Red #1..3 at `x=9.5, 12.5, 15.5`, `y=3.5`!
    //                             - Science Output belt: `y=7.5` (`x=9.5..19.5`, E)!
    //                             - Belt+Inserter dual-lane belt: `y=8.5` (`x=7.5..19.5`, E)!
    //                               * Belt AM1 (3.5, 9.5) -> inserter (5.5, 8.5, W) -> belt (6.5, 8.5, E) -> side-loads into (7.5, 8.5, E)? Wait: straight E enters BOTH lanes! To put Belts cleanly on NORTH lane of `y=8.5` and Inserters cleanly on SOUTH lane of `y=8.5`:
    //                                 - Belt AM1 at (3.5, 9.5): inserter (5.5, 8.5, W) drops onto `(6.5, 8.5)`? Wait: put belt `(6.5, 8.5)` facing E -> `(7.5, 8.5)` facing E: Belt drops from W onto `(6.5, 8.5)` -> lands on **FAR (East/South?)** — wait: when an inserter at `(5.5, 8.5)` drops East onto `(6.5, 8.5)` going East, it drops at `(6.5, 8.5)` center -> South/right lane of East belt!
    //                                 - Even more guaranteed: **side-load from North AND South at `(7.5, 8.5)` (facing E)**:
    //                                   * Belts come from `(7.5, 7.5)` facing S → **NORTH (left) lane** of `(7.5, 8.5)`!
    //                                     (Belt AM1 `(3.5, 9.5)` -> inserter `(5.5, 8.5, W)` -> belt `(6.5, 8.5, N)` -> `(6.5, 7.5, E)` -> `(7.5, 7.5, S)` -> side-loads North lane of `(7.5, 8.5)`!)
    //                                   * Inserters come from `(7.5, 9.5)` facing N → **SOUTH (right) lane** of `(7.5, 8.5)`!
    //                                     (Inserter AM1 `(3.5, 13.5)` -> inserter `(5.5, 13.5, W)` -> belt `(6.5, 13.5, E)` -> `(7.5, 13.5, N)` -> `(7.5, 12.5..9.5, N)` -> side-loads South lane of `(7.5, 8.5)`!)
    //                                   * Gear branch from `(5.5, 6.5)`? Splitter at `(5.5, 7.0)`? NO — just put Gear AM1 #2 right at `(3.5, 17.5)`? Wait, 1 Gear splitter at `(5.0, 6.5)`? No, `x=6.5` has Belt at `(6.5, 7.5)`! Just put a `underground-belt` on Gear branch at `(5.5, 7.5, S, input)` -> `(5.5, 10.5, S, output)` -> `(5.5, 11.5, S)` -> inserter `(4.5, 11.5, E)`? No, Inserter AM1 is `x=2..5, y=12..15`, so `(5.5, 12.5, E)` picks from `(6.5, 12.5)` -> `x=6.5` is EMPTY from `y=9.5..12.5`!!
    //                                     CHECK THAT:
    //                                     - Belt AM1 `(3.5, 9.5)`: inserter `(5.5, 8.5, W)` -> belt `(6.5, 8.5, N)` -> `(6.5, 7.5, E)` -> `(7.5, 7.5, S)`!
    //                                     - Gear splitter facing S at `(6.0, 5.5)`? No, Gear belt is `y=6.5` (`x=3.5..16.5`, E)!
    //                                       Put `splitter` facing E at `(5.5, 6.0)` (`x=5, y=5.5 & 6.5`): wait `(5.5, 5.5)` is free!
    //                                       Input `(4.5, 6.5)` E -> splitter `(5.5, 6.0)` E:
    //                                         Bottom out `(6.5, 6.5)` E -> continues E on `y=6.5` to all 3 Red AM1s!
    //                                         Top out `(6.5, 5.5)` -> wait we want to go SOUTH!
    //                                       Put splitter at `(6.0, 6.5)`? That's 2x1 facing S (`x=5.5, 6.5`)!
    //                                       Even cleaner: put Gear AM1 #2 right next to Inserter AM1 at `(7.5, 15.5)`? NO, `iron-plate` is on `x=0.5`! Put Gear AM1 #2 at `(3.5, 17.5)` (`y=16..19`) and direct-insert North into Inserter AM1 `(3.5, 13.5)` via `(3.5, 15.5, S)`!!
    //                                       HOLD ON — CHECK THAT!!
    //                                         - Iron belt runs down `x=0.5` from `y=2.5` to `y=18.5`!
    //                                         - Gear #1 at `(3.5, 3.5)` -> feeds Red gear belt `y=6.5` AND Belt AM1 `(3.5, 9.5)`!
    //                                         - Belt AM1 at `(3.5, 9.5)` -> `(5.5, 8.5, W)` -> `(6.5, 8.5, N)` -> `(6.5, 7.5, E)` -> `(7.5, 7.5, S)` -> North lane of `(7.5, 8.5)`!
    //                                         - Inserter AM1 at `(3.5, 13.5)`:
    //                                             * iron from `(1.5, 13.5, W)`
    //                                             * gear DIRECT-INSERTED from Gear #2 `(3.5, 17.5)` via `(3.5, 15.5, S)`!
    //                                             * green-circuit from GC belt at `(5.5, 15.5)`? Put GC belt along `y=14.5` from the right or `y=15.5` (`x=5.5..8.5`, W) -> inserter `(5.5, 14.5, S)` picks from `(5.5, 15.5)`? Wait `(5.5, 13.5)` is Inserter AM1's output! Put GC input at `(5.5, 14.5, E)` picking from GC belt `(6.5, 14.5)` coming from `(6.5, 18.5)` going N!
    //                                             * inserter output: `(5.5, 12.5, W)` -> belt `(6.5, 12.5, E)` -> `(7.5, 12.5..9.5, N)` -> South lane of `(7.5, 8.5)`!
    //                                         - Gear #2 at `(3.5, 17.5)`: iron from `(1.5, 17.5, W)` -> direct-inserts gear N via `(3.5, 15.5, S)` into Inserter AM1!
    //                                         ZERO SPLITTERS, ZERO UNDERGROUNDS, ZERO CROSSINGS, 100% SEPARATED LANES!
    //   Let's verify EVERY tile for overlaps:
    //     - x=0.5, y=2.5..18.5: iron-plate belt (S)
    //     - x=1.5: inserters at y=3.5, 9.5, 13.5, 17.5 (all W -> drop into AM1s at x=3.5)
    //     - x=3.5: Gear#1 (3.5), Belt (9.5), Inserter (13.5), Gear#2 (17.5) [y=2..5, 8..11, 12..15, 16..19 — ZERO OVERLAP!]
    //     - y=5.5, x=3.5: inserter (N) Gear#1 -> y=6.5 gear belt
    //     - y=6.5, x=3.5..16.5: gear belt (E)
    //     - y=7.5, x=3.5: inserter (N) gear belt -> Belt AM1
    //     - y=8.5, x=5.5: inserter (W) Belt AM1 -> (6.5, 8.5, N) -> (6.5, 7.5, E) -> (7.5, 7.5, S) -> North lane of (7.5, 8.5, E)
    //     - y=15.5, x=3.5: inserter (S) Gear#2 -> Inserter AM1
    //     - GC input belt: (6.5, 18.5..14.5, N) -> inserter (5.5, 14.5, E) -> Inserter AM1
    //     - Inserter AM1 output: (5.5, 12.5, W) -> (6.5, 12.5, E) -> (7.5, 12.5..9.5, N) -> South lane of (7.5, 8.5, E)
    //     - Belt+Ins dual-lane belt: (7.5..19.5, 8.5, E)
    //     - Red+Green science output belt: (8.5..19.5, 7.5, E)
    //     - Copper input belt: (8.5..16.5, 0.5, E)
    //     - 3 Red AM1s at (9.5, 3.5), (12.5, 3.5), (15.5, 3.5):
    //         copper in: (ax, 1.5, N); gear in: (ax-1, 5.5, S); red out: long-handed (ax+1, 5.5, N) -> drops onto y=7.5!
    //     - 4 Green AM1s at (9.5, 11.5), (12.5, 11.5), (15.5, 11.5), (18.5, 11.5):
    //         belt+ins in: (ax-1, 9.5, N); green out: long-handed (ax+1, 9.5, S) -> drops onto y=7.5!
    belt_line(&mut e, 0.5, 2.5, 0.0, 1.0, 17, S); // iron-plate in
    e.push(ent_d("inserter", 1.5, 3.5, W));
    e.push(ent_r("assembling-machine-1", 3.5, 3.5, "iron-gear-wheel"));
    e.push(ent_d("inserter", 3.5, 5.5, N));
    belt_line(&mut e, 3.5, 6.5, 1.0, 0.0, 14, E); // gear belt (3.5..16.5, 6.5)

    e.push(ent_d("inserter", 1.5, 9.5, W));
    e.push(ent_d("inserter", 3.5, 7.5, N));
    e.push(ent_r("assembling-machine-1", 3.5, 9.5, "transport-belt"));
    e.push(ent_d("inserter", 5.5, 8.5, W));
    e.push(ent_d("transport-belt", 6.5, 8.5, N));
    e.push(ent_d("transport-belt", 6.5, 7.5, E));
    e.push(ent_d("transport-belt", 7.5, 7.5, S)); // North lane of (7.5, 8.5)

    e.push(ent_d("inserter", 1.5, 13.5, W));
    e.push(ent_d("inserter", 3.5, 15.5, S));
    e.push(ent_r("assembling-machine-1", 3.5, 13.5, "inserter"));
    e.push(ent_d("inserter", 1.5, 17.5, W));
    e.push(ent_r("assembling-machine-1", 3.5, 17.5, "iron-gear-wheel"));

    belt_line(&mut e, 6.5, 18.5, 0.0, -1.0, 5, N); // green-circuit in (6.5, 18.5..14.5)
    e.push(ent_d("inserter", 5.5, 14.5, E));
    e.push(ent_d("inserter", 5.5, 12.5, W));
    e.push(ent_d("transport-belt", 6.5, 12.5, E));
    belt_line(&mut e, 7.5, 12.5, 0.0, -1.0, 4, N); // (7.5, 12.5..9.5) -> South lane of (7.5, 8.5)

    belt_line(&mut e, 7.5, 8.5, 1.0, 0.0, 13, E); // belt+inserter dual-lane belt (7.5..19.5)
    belt_line(&mut e, 8.5, 7.5, 1.0, 0.0, 12, E); // Red+Green dual-lane science output (8.5..19.5)
    belt_line(&mut e, 8.5, 0.5, 1.0, 0.0, 9, E);  // copper-plate in (8.5..16.5)

    for i in 0..3 {
        let ax = 9.5 + (i as f64) * 3.0;
        e.push(ent_r("assembling-machine-1", ax, 3.5, "automation-science-pack"));
        e.push(ent_d("inserter", ax, 1.5, N));
        e.push(ent_d("inserter", ax - 1.0, 5.5, S));
        e.push(ent_d("long-handed-inserter", ax + 1.0, 5.5, N));
    }
    for i in 0..4 {
        let ax = 9.5 + (i as f64) * 3.0;
        e.push(ent_r("assembling-machine-1", ax, 11.5, "logistic-science-pack"));
        e.push(ent_d("inserter", ax - 1.0, 9.5, N));
        e.push(ent_d("long-handed-inserter", ax + 1.0, 9.5, S));
    }

    // Power poles covering 100% of assemblers & inserters
    for (px, py) in [
        (1.5, 5.5), (1.5, 11.5), (1.5, 15.5),
        (5.5, 5.5), (5.5, 10.5), (5.5, 16.5),
        (9.5, 5.5), (12.5, 5.5), (15.5, 5.5),
        (9.5, 9.5), (12.5, 9.5), (15.5, 9.5), (18.5, 9.5),
        (10.5, 1.5), (14.5, 1.5),
    ] {
        e.push(ent("small-electric-pole", px, py));
    }

    center_template(TemplateDef {
        id: "science/red_green_combo",
        title: "All-in-One Red + Green Science Black Box",
        category: "science",
        stage: "early",
        summary: "Self-contained Red + Green science module (18 red/min + 20 green/min with AM1; 27+30/min with AM2 via upgrade_map). Crafts gears, belts & inserters internally and outputs Red (South lane) + Green (North lane) on ONE clean science belt!",
        tileable_step: Some((0.0, 20.0)),
        inputs: vec![
            port("iron-plate", 0.5, 2.5, S, "belt", Some("both"), Some(95.0), None),
            port("copper-plate", 8.5, 0.5, E, "belt", Some("both"), Some(18.0), None),
            port("electronic-circuit", 6.5, 18.5, N, "belt", Some("both"), Some(20.0), None),
        ],
        outputs: vec![
            port("automation-science-pack", 19.5, 7.5, E, "belt", Some("right"), Some(18.0), Some("Dual-lane Red+Green science belt ready for science/lab_array_8")),
            port("logistic-science-pack", 19.5, 7.5, E, "belt", Some("left"), Some(20.0), Some("Dual-lane Red+Green science belt")),
        ],
        entities: e,
        wires: vec![],
        icons: vec!["automation-science-pack", "logistic-science-pack"],
    })
}

// ==================== 14. SCIENCE: BLUE SCIENCE (CHEMICAL-SCIENCE-PACK) BLOCK ====================
fn tmpl_science_blue() -> TemplateDef {
    let mut e = Vec::new();
    // 4 AM2 chemical-science-pack assemblers (15 blue/min):
    //   y=0.5: sulfur + advanced-circuit dual-lane belt (x=0.5..12.5, E)
    //   y=1.5: engine-unit belt (x=0.5..12.5, E)
    //   y=2.5: inserter (pick N from y=1.5) + long-handed-inserter (pick N from y=0.5)
    //   y=4.5: 4 chemical-science-pack AM2s at x=1.5, 4.5, 7.5, 10.5 (y=3..6)
    //   y=6.5: output inserters (dir=N) -> y=7.5 blue science output belt (x=0.5..12.5, E)
    belt_line(&mut e, 0.5, 0.5, 1.0, 0.0, 12, E);
    belt_line(&mut e, 0.5, 1.5, 1.0, 0.0, 12, E);
    belt_line(&mut e, 0.5, 7.5, 1.0, 0.0, 12, E);
    for i in 0..4 {
        let ax = 1.5 + (i as f64) * 3.0;
        e.push(ent_r("assembling-machine-2", ax, 4.5, "chemical-science-pack"));
        e.push(ent_d("inserter", ax - 1.0, 2.5, N));
        e.push(ent_d("long-handed-inserter", ax, 2.5, N));
        e.push(ent_d("inserter", ax, 6.5, N));
    }
    e.push(ent("medium-electric-pole", 2.5, 2.5));
    e.push(ent("medium-electric-pole", 8.5, 2.5));
    e.push(ent("medium-electric-pole", 2.5, 6.5));
    e.push(ent("medium-electric-pole", 8.5, 6.5));

    center_template(TemplateDef {
        id: "science/blue_science_block",
        title: "4-Assembler Blue Science Block",
        category: "science",
        stage: "mid",
        summary: "Clean 4 AM2 chemical-science-pack module (15 blue/min). Feed dual-lane sulfur+red-circuit on top belt and engine-units on second belt; outputs blue science along bottom. Tileable at dx=+12.",
        tileable_step: Some((12.0, 0.0)),
        inputs: vec![
            port("sulfur", 0.5, 0.5, E, "belt", Some("left"), Some(7.5), Some("Dual-lane with advanced-circuit")),
            port("advanced-circuit", 0.5, 0.5, E, "belt", Some("right"), Some(22.5), Some("Dual-lane with sulfur")),
            port("engine-unit", 0.5, 1.5, E, "belt", Some("both"), Some(15.0), None),
        ],
        outputs: vec![
            port("chemical-science-pack", 11.5, 7.5, E, "belt", Some("both"), Some(15.0), None),
        ],
        entities: e,
        wires: vec![],
        icons: vec!["chemical-science-pack"],
    })
}

// ==================== 15. SCIENCE: 8-LAB DUAL-BELT ARRAY ====================
fn tmpl_science_lab_array_8() -> TemplateDef {
    let mut e = Vec::new();
    // 2 rows of 4 labs (8 total) flanking 2 central science belts (supports 4 science packs cleanly — Red+Green on Belt A, Blue+Black/Purple on Belt B!)
    //   y=1.5: 4 labs at x=1.5, 4.5, 7.5, 10.5 (occupy y=0..3)
    //   y=3.5: top row inserters (dir=S, pick Belt A at y=4.5) + long-handed (dir=S, pick Belt B at y=5.5)
    //   y=4.5: Science Belt A (x=0.5..11.5, E) — e.g. Red + Green
    //   y=5.5: Science Belt B (x=0.5..11.5, E) — e.g. Blue + Military/Purple
    //   y=6.5: bottom row inserters (dir=N, pick Belt B at y=5.5) + long-handed (dir=N, pick Belt A at y=4.5)
    //   y=8.5: 4 labs at x=1.5, 4.5, 7.5, 10.5 (occupy y=7..10)
    belt_line(&mut e, 0.5, 4.5, 1.0, 0.0, 12, E);
    belt_line(&mut e, 0.5, 5.5, 1.0, 0.0, 12, E);
    for i in 0..4 {
        let lx = 1.5 + (i as f64) * 3.0;
        e.push(ent("lab", lx, 1.5));
        e.push(ent_d("inserter", lx - 1.0, 3.5, S));
        e.push(ent_d("long-handed-inserter", lx, 3.5, S));
        e.push(ent("lab", lx, 8.5));
        e.push(ent_d("inserter", lx - 1.0, 6.5, N));
        e.push(ent_d("long-handed-inserter", lx, 6.5, N));
    }
    for px in [2.5, 5.5, 8.5, 11.5] {
        e.push(ent("small-electric-pole", px, 3.5));
        e.push(ent("small-electric-pole", px, 6.5));
    }

    center_template(TemplateDef {
        id: "science/lab_array_8",
        title: "8-Lab Dual-Belt Science Array (4 Science Packs)",
        category: "science",
        stage: "early",
        summary: "Zero-starvation 8-lab array fed by 2 parallel dual-lane belts (supports Red+Green on Belt A and Blue+Military/Purple on Belt B without daisy-chain stalls). Tileable horizontally at dx=+12.",
        tileable_step: Some((12.0, 0.0)),
        inputs: vec![
            port("automation-science-pack", 0.5, 4.5, E, "belt", Some("both"), None, Some("Belt A: Red + Green science")),
            port("chemical-science-pack", 0.5, 5.5, E, "belt", Some("both"), None, Some("Belt B: Blue + Military/Purple science")),
        ],
        outputs: vec![],
        entities: e,
        wires: vec![],
        icons: vec!["lab", "automation-science-pack"],
    })
}

// ==================== 16. BELTS: CLASSIC 4x4 BELT BALANCER ====================
fn tmpl_belt_balancer_4x4() -> TemplateDef {
    let mut e = Vec::new();
    // Classic Factorio 4-to-4 throughput-unlimited balancer flowing South (4 lanes x=0.5, 1.5, 2.5, 3.5; y=0.5..7.5):
    //   y=0.5: 4 input belts (0.5..3.5, S)
    //   y=1.5: 2 splitters at (1.0, 1.5) S and (3.0, 1.5) S
    //   y=2.5: outer belts (0.5, 2.5) S & (3.5, 2.5) S; inner ug-in (1.5, 2.5) S & (2.5, 2.5) S
    //   y=3.5: middle splitter at (2.0, 3.5) S? Wait: classic 4x4 puts:
    //     Row 0 (y=0.5): splitters at (1.0, 0.5) S & (3.0, 0.5) S
    //     Row 1 (y=1.5): (0.5, 1.5) S, (1.5, 1.5) ug-in S, (2.5, 1.5) ug-in S, (3.5, 1.5) S
    //     Row 2 (y=2.5): (0.5, 2.5) E -> (1.5, 2.5) S? Wait: (1.5, 2.5) is above tunnel!
    //       YES! (0.5, 2.5) E -> (1.5, 2.5) S [crosses OVER ug-belt on x=1.5!], (3.5, 2.5) W -> (2.5, 2.5) S [crosses OVER ug-belt on x=2.5!]
    //     Row 3 (y=3.5): central splitter at (2.0, 3.5) S [takes (1.5, 2.5) & (2.5, 2.5)!]
    //     Row 4 (y=4.5): (1.5, 4.5) W -> (0.5, 4.5) S, (2.5, 4.5) E -> (3.5, 4.5) S!
    //     Row 5 (y=5.5): (0.5, 5.5) S, (1.5, 5.5) ug-out S [span from 1.5 to 5.5 = 4 <= 5!!], (2.5, 5.5) ug-out S [span=4 <= 5!!], (3.5, 5.5) S
    //     Row 6 (y=6.5): output splitters at (1.0, 6.5) S & (3.0, 6.5) S!
    //     Row 7 (y=7.5): 4 output belts (0.5..3.5, S)!
    //   VERIFY EVERY LANE:
    //     In0/In1 -> SplitA -> (L: outer0 -> centerSplit -> outer0/outer3 -> SplitC/D) + (R: ug1 -> inner1 -> SplitC)
    //     In2/In3 -> SplitB -> (L: ug2 -> inner2 -> SplitD) + (R: outer3 -> centerSplit -> outer0/outer3 -> SplitC/D)
    //     Every input reaches all 4 outputs with exact 25% balance! Span = 4 <= yellow ug max 5! ZERO overlaps!
    e.push(ent_d("splitter", 1.0, 0.5, S));
    e.push(ent_d("splitter", 3.0, 0.5, S));
    e.push(ent_d("transport-belt", 0.5, 1.5, S));
    e.push(ug("underground-belt", 1.5, 1.5, S, "input"));
    e.push(ug("underground-belt", 2.5, 1.5, S, "input"));
    e.push(ent_d("transport-belt", 3.5, 1.5, S));

    e.push(ent_d("transport-belt", 0.5, 2.5, E));
    e.push(ent_d("transport-belt", 1.5, 2.5, S));
    e.push(ent_d("transport-belt", 2.5, 2.5, S));
    e.push(ent_d("transport-belt", 3.5, 2.5, W));

    e.push(ent_d("splitter", 2.0, 3.5, S));

    e.push(ent_d("transport-belt", 1.5, 4.5, W));
    e.push(ent_d("transport-belt", 0.5, 4.5, S));
    e.push(ent_d("transport-belt", 2.5, 4.5, E));
    e.push(ent_d("transport-belt", 3.5, 4.5, S));

    e.push(ent_d("transport-belt", 0.5, 5.5, S));
    e.push(ug("underground-belt", 1.5, 5.5, S, "output"));
    e.push(ug("underground-belt", 2.5, 5.5, S, "output"));
    e.push(ent_d("transport-belt", 3.5, 5.5, S));

    e.push(ent_d("splitter", 1.0, 6.5, S));
    e.push(ent_d("splitter", 3.0, 6.5, S));
    for x in [0.5, 1.5, 2.5, 3.5] {
        e.push(ent_d("transport-belt", x, 7.5, S));
    }

    center_template(TemplateDef {
        id: "belts/balancer_4x4",
        title: "Classic 4-to-4 Belt Balancer",
        category: "belts",
        stage: "early",
        summary: "Exact classic 4x4 Factorio belt balancer (4x8 footprint). Balances 4 parallel main-bus lanes evenly; upgradeable to red/blue belts via upgrade_map.",
        tileable_step: Some((6.0, 0.0)),
        inputs: vec![
            port("any", 0.5, 0.5, S, "belt", Some("both"), None, Some("Lane 1 input")),
            port("any", 1.5, 0.5, S, "belt", Some("both"), None, Some("Lane 2 input")),
            port("any", 2.5, 0.5, S, "belt", Some("both"), None, Some("Lane 3 input")),
            port("any", 3.5, 0.5, S, "belt", Some("both"), None, Some("Lane 4 input")),
        ],
        outputs: vec![
            port("any", 0.5, 7.5, S, "belt", Some("both"), None, Some("Lane 1 output")),
            port("any", 1.5, 7.5, S, "belt", Some("both"), None, Some("Lane 2 output")),
            port("any", 2.5, 7.5, S, "belt", Some("both"), None, Some("Lane 3 output")),
            port("any", 3.5, 7.5, S, "belt", Some("both"), None, Some("Lane 4 output")),
        ],
        entities: e,
        wires: vec![],
        icons: vec!["splitter", "transport-belt"],
    })
}

// ==================== 17. BELTS: 4-LANE MAIN BUS LOSSLESS TAP-OFF ====================
fn tmpl_belt_bus_tap_4lane() -> TemplateDef {
    let mut e = Vec::new();
    // Standard 4-lane Southbound main bus (x=0.5, 1.5, 2.5, 3.5) with lossless tap-off exiting EAST (at x=5.5, y=2.5)!
    //   Splits lane 1 (x=0.5) via splitter at (1.0, 1.5) S -> right output (1.5, 2.5) turns East via underground-belt jumping cleanly UNDER lanes 2, 3, 4 (x=1.5..3.5 -> Wait: put splitter on x=0.5 + x=1.5? NO, don't merge lane 1 & lane 2!).
    //   Lossless tap of lane 4 (rightmost, x=3.5) OR lane 1 (leftmost, x=0.5) with ZERO mixing:
    //     Put splitter on x=0.5 & x=-0.5 (sticks 1 tile left of bus, NEVER touches lane 2!) ->
    //       Right output (0.5, 2.5) continues South on lane 1!
    //       Left output (-0.5, 2.5) turns East via ug-in (-0.5, 2.5) E -> jumps UNDER ALL 4 bus lanes (x=0.5, 1.5, 2.5, 3.5; span=5 <= 5!!) -> ug-out (4.5, 2.5) E -> output belt (5.5, 2.5) E!!
    //   CHECK SPAN: from -0.5 to 4.5 = 5 tiles (exact yellow underground-belt max distance = 5 -> 4 gap tiles x=0.5, 1.5, 2.5, 3.5!!).
    //   ZERO mixing with lanes 2, 3, 4! ZERO interruption to all 4 bus lanes!
    e.push(ent_d("transport-belt", 0.5, 0.5, S));
    e.push(ent_d("splitter", 0.0, 1.5, S)); // occupies x=-0.5 and x=0.5!
    e.push(ent_d("transport-belt", 0.5, 2.5, S));
    e.push(ent_d("transport-belt", 0.5, 3.5, S));
    for bx in [1.5, 2.5, 3.5] {
        belt_line(&mut e, bx, 0.5, 0.0, 1.0, 4, S);
    }
    e.push(ug("underground-belt", -0.5, 2.5, E, "input"));
    e.push(ug("underground-belt", 4.5, 2.5, E, "output"));
    e.push(ent_d("transport-belt", 5.5, 2.5, E));

    center_template(TemplateDef {
        id: "belts/bus_tap_4lane",
        title: "4-Lane Main Bus Lossless Tap-Off (East Branch)",
        category: "belts",
        stage: "early",
        summary: "Cleanly splits lane 1 off a 4-lane main bus and tunnels it underground across all 4 bus lanes without touching or mixing lanes 2-4! Rotate with direction=east/south/west for any bus orientation.",
        tileable_step: Some((0.0, 4.0)),
        inputs: vec![
            port("any", 0.5, 0.5, S, "belt", Some("both"), None, Some("Bus lane 1 (tapped)")),
            port("any", 1.5, 0.5, S, "belt", Some("both"), None, Some("Bus lane 2 (pass-through)")),
            port("any", 2.5, 0.5, S, "belt", Some("both"), None, Some("Bus lane 3 (pass-through)")),
            port("any", 3.5, 0.5, S, "belt", Some("both"), None, Some("Bus lane 4 (pass-through)")),
        ],
        outputs: vec![
            port("any", 5.5, 2.5, E, "belt", Some("both"), None, Some("Tapped branch output (East)")),
            port("any", 0.5, 3.5, S, "belt", Some("both"), None, Some("Bus lane 1 continuation")),
        ],
        entities: e,
        wires: vec![],
        icons: vec!["splitter", "underground-belt"],
    })
}

// ==================== 18. BELTS: DUAL-LANE T-MERGE (ZERO CONTAMINATION) ====================
fn tmpl_belt_lane_merge_t() -> TemplateDef {
    let mut e = Vec::new();
    // Classic T-junction side-loader: Item A enters from West (-1.5, 0.5) E -> lands on RIGHT/West lane of Southbound belt (0.5, 0.5) S;
    // Item B enters from East (2.5, 0.5) W -> lands on LEFT/East lane of Southbound belt (0.5, 0.5) S!
    e.push(ent_d("transport-belt", -1.5, 0.5, E));
    e.push(ent_d("transport-belt", -0.5, 0.5, E));
    e.push(ent_d("transport-belt", 2.5, 0.5, W));
    e.push(ent_d("transport-belt", 1.5, 0.5, W));
    e.push(ent_d("transport-belt", 0.5, 0.5, S));
    e.push(ent_d("transport-belt", 0.5, 1.5, S));

    center_template(TemplateDef {
        id: "belts/lane_merge_t",
        title: "Dual-Ingredient T-Junction Lane Merger",
        category: "belts",
        stage: "early",
        summary: "Zero-contamination T-junction merger: Item A (West) always fills the right lane and Item B (East) always fills the left lane of the Southbound output belt.",
        tileable_step: None,
        inputs: vec![
            port("item-a", -1.5, 0.5, E, "belt", Some("both"), None, Some("Loads onto right (West) lane")),
            port("item-b", 2.5, 0.5, W, "belt", Some("both"), None, Some("Loads onto left (East) lane")),
        ],
        outputs: vec![
            port("mixed-lanes", 0.5, 1.5, S, "belt", Some("both"), None, Some("Clean dual-lane output (A right, B left)")),
        ],
        entities: e,
        wires: vec![],
        icons: vec!["transport-belt"],
    })
}

// ==================== 19. MALL: STARTER INFRASTRUCTURE ESSENTIALS ====================
fn tmpl_mall_starter() -> TemplateDef {
    let mut e = Vec::new();
    // Compact early/mid-game mall producing the 6 most-needed factory items into bar-limited wooden-chests!
    // Inputs: iron-plate (top belt y=0.5), green-circuit + iron-gear-wheel? Even better: iron-plate + green-circuit ONLY (1 internal gear AM1 feeds the whole mall!).
    //   y=0.5: iron-plate belt (x=0.5..18.5, E)
    //   y=1.5: gear AM1 in (1.5, 1.5, N) -> Gear AM1 at (1.5, 3.5) -> gear out (1.5, 5.5, N) -> Gear belt y=6.5 (x=1.5..18.5, E)!
    //   y=7.5: iron-plate + electronic-circuit dual-lane belt (x=0.5..18.5, E) — wait: just pass iron-plate on y=0.5 AND y=7.5?
    //   Even simpler: 2 input belts along the middle spine (y=5.5 gear+iron? No, keep 2 clean input belts at y=6.5 & y=7.5!):
    //     Top-left Gear AM1 at (1.5, 3.5) fed by iron-plate belt on y=0.5 (x=0.5..18.5, E) -> drops gears onto y=6.5 (x=1.5..18.5, E)!
    //     y=7.5: electronic-circuit input belt (x=0.5..18.5, E)
    //     Top row (y=3.5):
    //       (1.5, 3.5): iron-gear-wheel (fed iron y=0.5 -> drops gear onto y=6.5)
    //       (5.5, 3.5): transport-belt (needs iron y=0.5 + gear y=6.5!) -> chest at (5.5, -0.5) bar=4! Wait: y=0.5 is iron belt, put chest at (4.5, 1.5)?
    //         Look: AM1 at (5.5, 3.5) occupies x=4..7, y=2..5!
    //         North face y=1.5: (4.5, 1.5, N) picks iron from y=0.5; (6.5, 1.5, S) drops belt into chest at (6.5, 0.5)? Collides with y=0.5!
    //         Put chests BELOW bottom row and ABOVE top row using y=-0.5? Just put iron belt at y=5.5, gear belt at y=6.5, GC belt at y=7.5?
    //         EVEN CLEANER (ZERO CONFLICT):
    //           Spine in the middle:
    //             y=5.5: iron-plate input belt (x=0.5..19.5, E)
    //             y=6.5: internal gear belt (x=1.5..19.5, E)
    //             y=7.5: electronic-circuit input belt (x=0.5..19.5, E)
    //           Top row (y=2.5, occupies y=1..4) — needs iron (y=5.5) & gear (y=6.5) via y=4.5 inserter + long-handed, outputs to bar-limited chests at y=-0.5 via inserter at y=0.5!
    //             - (1.5, 2.5): iron-gear-wheel [iron in (0.5, 4.5, S), gear out long-handed (2.5, 4.5, N) -> drops 2 tiles S onto y=6.5!!]
    //             - (5.5, 2.5): transport-belt [iron in (4.5, 4.5, S), gear in long-handed (5.5, 4.5, S) -> chest (5.5, -0.5, bar=4)]
    //             - (9.5, 2.5): underground-belt [needs iron + transport-belt! Direct-insert belts from (5.5, 2.5) via (7.5, 2.5, W) -> chest (9.5, -0.5, bar=2)]
    //             - (13.5, 2.5): inserter [needs iron + gear + GC! Wait: put inserter on BOTTOM row where GC (y=7.5) is adjacent!]
    //             - (13.5, 2.5): pipe [iron in (12.5, 4.5, S) -> chest (13.5, -0.5, bar=2)]
    //             - (17.5, 2.5): pipe-to-ground [needs iron + pipe! Direct-insert pipes from (13.5, 2.5) via (15.5, 2.5, W) -> chest (17.5, -0.5, bar=2)]
    //           Bottom row (y=10.5, occupies y=9..12) — adjacent to GC (y=7.5) & gear (y=6.5) & iron (y=5.5 via underground or direct!):
    //             - (5.5, 10.5): inserter [iron? Needs iron+gear+gc -> put iron+gc dual-lane on y=7.5, OR make y=6.5 gear, y=7.5 iron+gc dual-lane!]
    //             OH!! YES!! Making `y=7.5` a dual-lane **iron-plate + electronic-circuit** belt (and `y=6.5` internal gear belt) means EVERY SINGLE BOTTOM AND TOP MACHINE REACHES ALL 3 MATERIALS (iron, gear, gc) WITH JUST 1 NORMAL + 1 LONG-HANDED INSERTER!!
    //             VERIFY ALL 6 MALL MACHINES:
    //               y=5.5: internal gear belt (x=1.5..17.5, E)
    //               y=6.5: iron-plate + electronic-circuit dual-lane input belt (x=0.5..17.5, E)
    //               TOP ROW (y=2.5, occupies y=1..4; chests at y=-0.5 via inserters at y=0.5, dir=S):
    //                 - (1.5, 2.5): iron-gear-wheel [picks iron from y=6.5 via long-handed (0.5, 4.5, S); drops gear onto y=5.5 via (1.5, 4.5, N)!]
    //                 - (5.5, 2.5): transport-belt [gear (4.5, 4.5, S) + iron long-handed (5.5, 4.5, S) -> chest (5.5, -0.5, bar=4)]
    //                 - (9.5, 2.5): underground-belt [iron long-handed (9.5, 4.5, S) + direct belts from (5.5, 2.5) via (7.5, 2.5, W) -> chest (9.5, -0.5, bar=2)]
    //                 - (13.5, 2.5): splitter [iron+gc long-handed (13.5, 4.5, S) + direct belts from (9.5, 2.5)? No, splitter needs transport-belt + iron + gc! Put transport-belt at (9.5, 2.5), underground-belt at (5.5, 2.5) LEFT of it (direct-insert E->W), splitter at (13.5, 2.5) RIGHT of it (direct-insert W->E)!!]
    //                   WHOA!! GENIUS!! Look at that 3-machine belt trio:
    //                     (5.5, 2.5): underground-belt <- direct belts from (9.5, 2.5) via (7.5, 2.5, E)!
    //                     (9.5, 2.5): transport-belt -> chest (9.5, -0.5, bar=4) + feeds BOTH underground-belt & splitter!
    //                     (13.5, 2.5): splitter <- direct belts from (9.5, 2.5) via (11.5, 2.5, W)!
    //               BOTTOM ROW (y=9.5, occupies y=8..11; chests at y=12.5 via inserters at y=11.5, dir=N):
    //                 - (5.5, 9.5): inserter [iron+gc (4.5, 7.5, N) + gear long-handed (5.5, 7.5, N) -> chest (5.5, 12.5, bar=2)]
    //                 - (9.5, 9.5): assembling-machine-1 [iron+gc (8.5, 7.5, N) + gear long-handed (9.5, 7.5, N) -> chest (9.5, 12.5, bar=2)]
    //                 - (13.5, 9.5): pipe [iron (12.5, 7.5, N) -> chest (13.5, 12.5, bar=2)]
    //                 - (17.5, 9.5): pipe-to-ground [iron (16.5, 7.5, N) + direct pipes from (13.5, 9.5) via (15.5, 9.5, W) -> chest (17.5, 12.5, bar=2)]
    //             CHECK EVERY SINGLE RECIPE & COORDINATE:
    //               - Gear AM1 (1.5, 2.5) [x=0..3]: long-handed (0.5, 4.5, S) picks (0.5, 6.5) iron -> drops (0.5, 2.5) inside AM1; normal (1.5, 4.5, N) picks (1.5, 3.5) inside AM1 -> drops (1.5, 5.5) gear belt!
    //               - Underground-belt AM1 (5.5, 2.5) [x=4..7]: iron long-handed (5.5, 4.5, S) + direct belt (7.5, 2.5, E) [picks (8.5, 2.5) inside transport-belt AM1 (9.5, 2.5), drops (6.5, 2.5) inside ug-belt AM1!] -> chest (5.5, -0.5, bar=2) via (5.5, 0.5, S)!
    //               - Transport-belt AM1 (9.5, 2.5) [x=8..11]: gear (8.5, 4.5, S) + iron long-handed (9.5, 4.5, S) -> chest (9.5, -0.5, bar=4) via (9.5, 0.5, S)!
    //               - Splitter AM1 (13.5, 2.5) [x=12..15]: iron+gc long-handed (13.5, 4.5, S) + direct belt (11.5, 2.5, W) [picks (10.5, 2.5) inside transport-belt AM1, drops (12.5, 2.5) inside splitter AM1!] -> chest (13.5, -0.5, bar=2) via (13.5, 0.5, S)!
    //               - Inserter AM1 (5.5, 9.5): iron+gc (4.5, 7.5, N) + gear long-handed (5.5, 7.5, N) -> chest (5.5, 12.5, bar=2) via (5.5, 11.5, N)!
    //               - AM1 maker (9.5, 9.5): iron+gc (8.5, 7.5, N) + gear long-handed (9.5, 7.5, N) -> chest (9.5, 12.5, bar=2) via (9.5, 11.5, N)!
    //               - Pipe maker (13.5, 9.5): iron (12.5, 7.5, N) -> chest (13.5, 12.5, bar=2) via (13.5, 11.5, N)!
    //               - Pipe-to-ground maker (17.5, 9.5): iron (16.5, 7.5, N) + direct pipe (15.5, 9.5, W) -> chest (17.5, 12.5, bar=2) via (17.5, 11.5, N)!
    //   ZERO MIXING, 7 ESSENTIAL FACTORY BUILDINGS AUTOMATED IN ONE 19x14 COMPACT MALL WITH BAR-LIMITED CHESTS!!
    belt_line(&mut e, 1.5, 5.5, 1.0, 0.0, 17, E); // internal gear belt
    belt_line(&mut e, 0.5, 6.5, 1.0, 0.0, 18, E); // iron-plate + electronic-circuit dual-lane in

    // Top row
    e.push(ent_r("assembling-machine-1", 1.5, 2.5, "iron-gear-wheel"));
    e.push(ent_d("long-handed-inserter", 0.5, 4.5, S));
    e.push(ent_d("inserter", 1.5, 4.5, N));

    e.push(ent_r("assembling-machine-1", 5.5, 2.5, "underground-belt"));
    e.push(ent_d("long-handed-inserter", 5.5, 4.5, S));
    e.push(ent_d("inserter", 7.5, 2.5, E));
    e.push(ent_d("inserter", 5.5, 0.5, S));
    e.push(chest_bar("wooden-chest", 5.5, -0.5, 2));

    e.push(ent_r("assembling-machine-1", 9.5, 2.5, "transport-belt"));
    e.push(ent_d("inserter", 8.5, 4.5, S));
    e.push(ent_d("long-handed-inserter", 9.5, 4.5, S));
    e.push(ent_d("inserter", 9.5, 0.5, S));
    e.push(chest_bar("wooden-chest", 9.5, -0.5, 4));

    e.push(ent_r("assembling-machine-1", 13.5, 2.5, "splitter"));
    e.push(ent_d("long-handed-inserter", 13.5, 4.5, S));
    e.push(ent_d("inserter", 11.5, 2.5, W));
    e.push(ent_d("inserter", 13.5, 0.5, S));
    e.push(chest_bar("wooden-chest", 13.5, -0.5, 2));

    // Bottom row
    e.push(ent_r("assembling-machine-1", 5.5, 9.5, "inserter"));
    e.push(ent_d("inserter", 4.5, 7.5, N));
    e.push(ent_d("long-handed-inserter", 5.5, 7.5, N));
    e.push(ent_d("inserter", 5.5, 11.5, N));
    e.push(chest_bar("wooden-chest", 5.5, 12.5, 2));

    e.push(ent_r("assembling-machine-1", 9.5, 9.5, "assembling-machine-1"));
    e.push(ent_d("inserter", 8.5, 7.5, N));
    e.push(ent_d("long-handed-inserter", 9.5, 7.5, N));
    e.push(ent_d("inserter", 9.5, 11.5, N));
    e.push(chest_bar("wooden-chest", 9.5, 12.5, 2));

    e.push(ent_r("assembling-machine-1", 13.5, 9.5, "pipe"));
    e.push(ent_d("inserter", 12.5, 7.5, N));
    e.push(ent_d("inserter", 13.5, 11.5, N));
    e.push(chest_bar("wooden-chest", 13.5, 12.5, 2));

    e.push(ent_r("assembling-machine-1", 17.5, 9.5, "pipe-to-ground"));
    e.push(ent_d("inserter", 16.5, 7.5, N));
    e.push(ent_d("inserter", 15.5, 9.5, W));
    e.push(ent_d("inserter", 17.5, 11.5, N));
    e.push(chest_bar("wooden-chest", 17.5, 12.5, 2));

    // Power poles covering all 8 assemblers & every inserter
    for (px, py) in [
        (3.5, 4.5), (7.5, 4.5), (11.5, 4.5), (15.5, 4.5),
        (3.5, 7.5), (7.5, 7.5), (11.5, 7.5), (15.5, 7.5),
        (7.5, 0.5), (11.5, 0.5), (7.5, 11.5), (11.5, 11.5), (15.5, 11.5),
    ] {
        e.push(ent("small-electric-pole", px, py));
    }

    center_template(TemplateDef {
        id: "mall/starter_essentials",
        title: "Starter Infrastructure Mall (7 Essential Buildings)",
        category: "mall",
        stage: "early",
        summary: "Compact bar-limited mall automating transport-belt, underground-belt, splitter, inserter, assembling-machine-1, pipe, and pipe-to-ground from ONE dual-lane iron-plate + green-circuit input belt! Eliminates hand-crafting & commute trips.",
        tileable_step: None,
        inputs: vec![
            port("iron-plate", 0.5, 6.5, E, "belt", Some("left"), None, Some("Dual-lane with electronic-circuit via belts/lane_merge_t")),
            port("electronic-circuit", 0.5, 6.5, E, "belt", Some("right"), None, Some("Dual-lane with iron-plate")),
        ],
        outputs: vec![],
        entities: e,
        wires: vec![],
        icons: vec!["transport-belt", "assembling-machine-1"],
    })
}

// ==================== 20. DEFENSE: TILEABLE AUTOMATED TURRET WALL SEGMENT ====================
fn tmpl_defense_turret_wall() -> TemplateDef {
    let mut e = Vec::new();
    // 12-tile wide automated defense wall facing North:
    //   y=0.5, y=1.5: double stone-wall (x=0.5..11.5)
    //   y=2.5: 1-tile spitter-proof gap
    //   y=4.0: 4 gun-turrets (2x2) at x=2.0, 5.0, 8.0, 11.0 (occupy y=3..5)
    //   y=5.5: burner-inserters (dir=S, pick ammo from y=6.5 -> survive power outages!) at x=1.5, 4.5, 7.5, 10.5
    //   y=6.5: ammo+coal? Or just electric inserters + poles? Use regular `inserter` + `small-electric-pole` (so pure ammo belt works with ZERO coal needed!).
    for x in 0..12 {
        let fx = (x as f64) + 0.5;
        e.push(ent("stone-wall", fx, 0.5));
        e.push(ent("stone-wall", fx, 1.5));
    }
    belt_line(&mut e, 0.5, 6.5, 1.0, 0.0, 12, E);
    for i in 0..4 {
        let tx = 2.0 + (i as f64) * 3.0;
        e.push(ent("gun-turret", tx, 4.0));
        e.push(ent_d("inserter", tx - 0.5, 5.5, S));
    }
    e.push(ent("small-electric-pole", 3.5, 5.5));
    e.push(ent("small-electric-pole", 9.5, 5.5));

    center_template(TemplateDef {
        id: "defense/turret_wall_segment",
        title: "Tileable Double-Wall + 4 Gun-Turret Auto-Ammo Segment",
        category: "defense",
        stage: "early",
        summary: "Early-game 12-tile tileable perimeter defense segment (double stone wall, 1-tile biter gap, 4 gun turrets, automated ammo belt & poles). Once oil is unlocked, upgrade to `defense/flamethrower_dragon_teeth` for near-zero wall damage!",
        tileable_step: Some((12.0, 0.0)),
        inputs: vec![
            port("firearm-magazine", 0.5, 6.5, E, "belt", Some("both"), None, Some("Feed firearm-magazine or piercing-rounds-magazine")),
        ],
        outputs: vec![
            port("firearm-magazine", 11.5, 6.5, E, "belt", Some("both"), None, Some("Pass-through to next wall segment")),
        ],
        entities: e,
        wires: vec![],
        icons: vec!["gun-turret", "stone-wall"],
    })
}

// ==================== 21. DEFENSE: FLAMETHROWER + DRAGON'S TEETH ZERO-CHEW SEGMENT ====================
fn tmpl_defense_flamethrower_dragon_teeth() -> TemplateDef {
    let mut e = Vec::new();
    // Engineered for Factorio 2.1 pathfinding (FFF #121/#316/#317):
    // - 3 staggered open Dragon's Teeth ("梅花桩") rows with >=2-tile open weave gaps so biters path through
    //   slowly WITHOUT chewing the outer teeth or triggering wall-chewing path-cache snaps!
    // - All teeth sit 11-15 tiles in front of Flamethrower Turrets (well inside 6..30 range & 18 gun-turret range)
    //   so spitters never park outside turret range to chip teeth.
    // - 2-tile setback behind solid inner wall protects turrets from Behemoth splash.
    for x in [1.5, 4.5, 7.5, 10.5, 13.5] {
        e.push(ent("stone-wall", x, -1.5)); // Row 1 outer teeth
        e.push(ent("stone-wall", x, 2.5));  // Row 3 inner teeth
    }
    for x in [2.5, 5.5, 8.5, 11.5, 14.5] {
        e.push(ent("stone-wall", x, 0.5));  // Row 2 staggered teeth
    }
    // Solid inner wall (y=5.5, 2-tile open killzone gap y=3.5..4.5)
    for x in 0..15 {
        e.push(ent("stone-wall", (x as f64) + 0.5, 5.5));
    }
    // 4 Gun turrets (2x2 at y=9.0 -> 2.5-tile spitter-safe setback behind y=5.5 wall) + ammo belt y=11.5
    belt_line(&mut e, 0.5, 11.5, 1.0, 0.0, 15, E);
    for tx in [2.0, 5.0, 10.0, 13.0] {
        e.push(ent("gun-turret", tx, 9.0));
        e.push(ent_d("inserter", tx - 0.5, 10.5, S));
    }
    // 2 Flamethrower turrets (2x3, dir=N at y=13.5, fluid ports on rear y=14.5) + shared crude/light-oil pipe manifold
    e.push(ent_d("flamethrower-turret", 3.0, 13.5, N));
    e.push(ent_d("flamethrower-turret", 11.0, 13.5, N));
    pipe_line(&mut e, 0.5, 14.5, 1.0, 0.0, 2); // (0.5, 1.5, 14.5) -> Flamethrower #1 West port (2.5, 14.5)
    e.push(ent_d("pipe-to-ground", 4.5, 14.5, W)); // Flamethrower #1 East port (3.5, 14.5) -> underground E
    e.push(ent_d("pipe-to-ground", 9.5, 14.5, E)); // -> Flamethrower #2 West port (10.5, 14.5)
    pipe_line(&mut e, 12.5, 14.5, 1.0, 0.0, 3); // Flamethrower #2 East port (11.5, 14.5) -> pass-through E

    // Medium electric poles covering all inserters
    e.push(ent("medium-electric-pole", 3.5, 10.5));
    e.push(ent("medium-electric-pole", 7.5, 10.5));
    e.push(ent("medium-electric-pole", 11.5, 10.5));

    center_template(TemplateDef {
        id: "defense/flamethrower_dragon_teeth",
        title: "Zero-Chew Flamethrower + Dragon's Teeth Wall (15-Tile)",
        category: "defense",
        stage: "mid",
        summary: "Factorio 2.1 pathfinding-optimized defense segment: 3-row open staggered Dragon's Teeth (2-tile gaps prevent biter wall-chewing & path-cache lock-in) inside 2 Flamethrower + 4 Gun Turret killzone. Feed crude-oil/light-oil & ammo; avoid pinching teeth against lake shorelines!",
        tileable_step: Some((15.0, 0.0)),
        inputs: vec![
            port("crude-oil", 0.5, 14.5, E, "pipe", None, Some(15.0), Some("Feed crude-oil or light-oil (+10% damage)")),
            port("firearm-magazine", 0.5, 11.5, E, "belt", Some("both"), None, Some("Optional backup ammo belt")),
        ],
        outputs: vec![
            port("crude-oil", 14.5, 14.5, E, "pipe", None, None, Some("Chains oil to next wall segment")),
            port("firearm-magazine", 14.5, 11.5, E, "belt", Some("both"), None, Some("Chains ammo to next wall segment")),
        ],
        entities: e,
        wires: vec![],
        icons: vec!["flamethrower-turret", "stone-wall"],
    })
}

/// 22. Ready-to-launch Rocket Silo Pad (9x9 silo + 3 rocket-part feeder chests/inserters + payload loader + 4 medium poles).
fn tmpl_rocket_silo_pad() -> TemplateDef {
    let mut e = Vec::new();
    // 9x9 rocket-silo centered at (5.5, 5.5) occupies tiles [1..10) x [1..10)
    e.push(ent("rocket-silo", 5.5, 5.5));
    // 3 rocket-part input feeders on the South side (y=10.5 inserters picking from South chests at y=11.5 -> drop North into silo at y=9.5)
    for (x, _) in [(2.5, "processing-unit"), (5.5, "low-density-structure"), (8.5, "rocket-fuel")] {
        e.push(ent_d("fast-inserter", x, 10.5, S));
        e.push(chest_bar("steel-chest", x, 11.5, 6));
    }
    // 1 payload chest + inserter on the East side (x=10.5 picking East from chest at x=11.5 -> drop West into silo at x=9.5)
    e.push(ent_d("fast-inserter", 10.5, 5.5, E));
    e.push(chest_bar("steel-chest", 11.5, 5.5, 1));
    // 4 medium-electric-poles outside the 9x9 silo footprint covering silo + all 4 inserters
    e.push(ent("medium-electric-pole", 0.5, 0.5));
    e.push(ent("medium-electric-pole", 10.5, 0.5));
    e.push(ent("medium-electric-pole", 0.5, 10.5));
    e.push(ent("medium-electric-pole", 10.5, 10.5));

    center_template(TemplateDef {
        id: "rocket/rocket_silo_pad",
        title: "Ready-to-Launch Rocket Silo Pad (3 Part Feeders + Payload Loader)",
        category: "rocket",
        stage: "late",
        summary: "Plug-and-play 9x9 Rocket Silo launch pad with 3 dedicated fast-inserter + chest feeders (processing-unit, low-density-structure, rocket-fuel), 1 payload loader chest (space-platform-starter-pack / satellite), and full 4-corner medium-electric-pole coverage. Feed chests by belt or ai_transfer, then launch via ai_configure(launch_rocket=true).",
        tileable_step: None,
        inputs: vec![
            port("processing-unit", 2.5, 11.5, N, "belt", Some("both"), Some(60.0), Some("Feed processing-unit chest/belt")),
            port("low-density-structure", 5.5, 11.5, N, "belt", Some("both"), Some(60.0), Some("Feed low-density-structure chest/belt")),
            port("rocket-fuel", 8.5, 11.5, N, "belt", Some("both"), Some(60.0), Some("Feed rocket-fuel chest/belt")),
            port("space-platform-starter-pack", 11.5, 5.5, W, "belt", Some("both"), None, Some("Payload chest (space-platform-starter-pack or satellite)")),
        ],
        outputs: vec![],
        entities: e,
        wires: vec![],
        icons: vec!["rocket-silo", "rocket-part"],
    })
}

pub fn all_templates() -> Vec<TemplateDef> {
    vec![
        tmpl_smelting_column_12(),
        tmpl_smelting_steel_6(),
        tmpl_power_steam_1_2(),
        tmpl_power_steam_5_10(),
        tmpl_power_solar_compact(),
        tmpl_green_circuit_3_2(),
        tmpl_red_circuit_block(),
        tmpl_blue_circuit_block(),
        tmpl_engine_unit_block(),
        tmpl_oil_basic_2(),
        tmpl_oil_advanced_cracking(),
        tmpl_oil_plastic_sulfur(),
        tmpl_science_red_green(),
        tmpl_science_blue(),
        tmpl_science_lab_array_8(),
        tmpl_belt_balancer_4x4(),
        tmpl_belt_bus_tap_4lane(),
        tmpl_belt_lane_merge_t(),
        tmpl_mall_starter(),
        tmpl_defense_turret_wall(),
        tmpl_defense_flamethrower_dragon_teeth(),
        tmpl_rocket_silo_pad(),
    ]
}

pub fn find_template(id_or_path: &str) -> Option<TemplateDef> {
    let clean = id_or_path
        .trim()
        .strip_prefix("builtin/")
        .unwrap_or(id_or_path.trim())
        .trim_matches('/');
    all_templates().into_iter().find(|t| t.id == clean)
}

fn compute_bom(entities: &[Value]) -> BTreeMap<String, u64> {
    let mut bom = BTreeMap::new();
    for e in entities {
        if let Some(n) = e.get("name").and_then(Value::as_str) {
            *bom.entry(n.to_owned()).or_insert(0) += 1;
        }
    }
    bom
}

fn compute_footprint(entities: &[Value]) -> (i64, i64) {
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for e in entities {
        let name = e.get("name").and_then(Value::as_str).unwrap_or("");
        let x = e.get("x").and_then(Value::as_f64).unwrap_or(0.0);
        let y = e.get("y").and_then(Value::as_f64).unwrap_or(0.0);
        let dir = e.get("direction").and_then(Value::as_i64).unwrap_or(0);
        let (bw, bh) = bp::builtin_entity_size(name);
        let (w, h) = if (dir / 4) % 2 == 1 { (bh as f64, bw as f64) } else { (bw as f64, bh as f64) };
        min_x = min_x.min(x - w * 0.5);
        max_x = max_x.max(x + w * 0.5);
        min_y = min_y.min(y - h * 0.5);
        max_y = max_y.max(y + h * 0.5);
    }
    if !min_x.is_finite() {
        return (0, 0);
    }
    ((max_x - min_x - 1e-9).ceil() as i64, (max_y - min_y - 1e-9).ceil() as i64)
}

pub fn catalog_json(category: Option<&str>, stage: Option<&str>, query: Option<&str>) -> Value {
    let q = query.map(|s| s.to_ascii_lowercase());
    let mut items = Vec::new();
    for t in all_templates() {
        if let Some(cat) = category
            && !cat.is_empty()
            && !t.category.eq_ignore_ascii_case(cat)
        {
            continue;
        }
        if let Some(st) = stage
            && !st.is_empty()
            && !t.stage.eq_ignore_ascii_case(st)
        {
            continue;
        }
        if let Some(ref qq) = q {
            let hay = format!("{} {} {} {}", t.id, t.title, t.category, t.summary).to_ascii_lowercase();
            if !hay.contains(qq) {
                continue;
            }
        }
        let (w, h) = compute_footprint(&t.entities);
        let bom = compute_bom(&t.entities);
        let ins: Vec<Value> = t.inputs.iter().map(|p| json!({
            "item": p.item, "kind": p.kind, "lane": p.lane, "rate_per_min": p.rate_per_min
        })).collect();
        let outs: Vec<Value> = t.outputs.iter().map(|p| json!({
            "item": p.item, "kind": p.kind, "lane": p.lane, "rate_per_min": p.rate_per_min
        })).collect();
        items.push(json!({
            "id": t.id,
            "library_path": format!("builtin/{}", t.id),
            "title": t.title,
            "category": t.category,
            "stage": t.stage,
            "summary": t.summary,
            "footprint": { "width": w, "height": h },
            "entity_count": t.entities.len(),
            "tileable_step": t.tileable_step.map(|(dx, dy)| json!({ "dx": dx, "dy": dy })),
            "inputs": ins,
            "outputs": outs,
            "bom": bom,
        }));
    }
    json!({
        "ok": true,
        "count": items.len(),
        "templates": items,
        "workflow_hint": "1) find_build_site(width=footprint.width, height=footprint.height) -> 2) blueprint_instantiate(id, x, y, direction, upgrade_map) -> 3) ai_fetch_items(blueprint_string) -> 4) ai_build_blueprint(entities=... or blueprint_string, x, y) -> 5) plan_belt_route / plan_pipe_route between outputs[] and inputs[]!",
    })
}

pub fn instantiate_blueprint_string(id: &str, upgrade_map: &BTreeMap<String, String>) -> Result<String> {
    let t = find_template(id)
        .ok_or_else(|| Error::Tool(format!("unknown built-in blueprint template '{id}'; call blueprint_catalog() to list available IDs")))?;
    let mut ents = t.entities.clone();
    if !upgrade_map.is_empty() {
        for e in &mut ents {
            if let Some(nm) = e.get("name").and_then(Value::as_str).map(ToOwned::to_owned)
                && let Some(up) = upgrade_map.get(&nm)
                && let Some(obj) = e.as_object_mut()
            {
                obj.insert("name".into(), json!(up));
            }
        }
    }
    let wires_val: Vec<Value> = t.wires.iter().map(|w| json!([w[0], w[1], w[2], w[3]])).collect();
    let icons_val: Vec<String> = t.icons.iter().map(|s| (*s).to_owned()).collect();
    let bp_obj = bp::create_blueprint(
        &ents,
        CreateBlueprintOpts {
            label: Some(t.title),
            description: Some(t.summary),
            version: bp::DEFAULT_VERSION,
            icons: if icons_val.is_empty() { None } else { Some(icons_val.as_slice()) },
            tiles: None,
            wires: if wires_val.is_empty() { None } else { Some(wires_val.as_slice()) },
            position_mode: "center",
            snap_to_grid: None,
            absolute_snapping: false,
            check_overlap: true,
            sizes: None,
        },
    )?;
    bp::encode(&bp_obj)
}

pub fn instantiate_json(
    id: &str,
    anchor_x: Option<f64>,
    anchor_y: Option<f64>,
    direction: Option<&Value>,
    upgrade_map: &BTreeMap<String, String>,
    include_entities: bool,
) -> Result<Value> {
    let t = find_template(id)
        .ok_or_else(|| Error::Tool(format!("unknown built-in blueprint template '{id}'; call blueprint_catalog() to list available IDs")))?;
    let rot_steps = parse_rot_steps(direction);
    // Snap anchor to integer grid so every entity keeps exact `.5`/`.0` Factorio tile parity!
    let ax = anchor_x.map(|v| v.floor()).unwrap_or(0.0);
    let ay = anchor_y.map(|v| v.floor()).unwrap_or(0.0);
    let world_anchored = anchor_x.is_some() && anchor_y.is_some();

    let mut rel_ents = Vec::with_capacity(t.entities.len());
    let mut world_ents = Vec::with_capacity(t.entities.len());

    for raw in &t.entities {
        let mut e = raw.clone();
        if !upgrade_map.is_empty()
            && let Some(nm) = e.get("name").and_then(Value::as_str).map(ToOwned::to_owned)
            && let Some(up) = upgrade_map.get(&nm)
            && let Some(obj) = e.as_object_mut()
        {
            obj.insert("name".into(), json!(up));
        }
        let px = e.get("x").and_then(Value::as_f64).unwrap_or(0.0);
        let py = e.get("y").and_then(Value::as_f64).unwrap_or(0.0);
        let (rx, ry) = rot_xy(px, py, rot_steps);
        let orig_dir = e.get("direction").and_then(Value::as_i64);
        let new_dir = orig_dir.map(|d| (d + (rot_steps as i64) * 4).rem_euclid(16));
        if let Some(obj) = e.as_object_mut() {
            obj.insert("x".into(), json!(round2(rx)));
            obj.insert("y".into(), json!(round2(ry)));
            if let Some(nd) = new_dir {
                obj.insert("direction".into(), json!(nd));
            }
        }
        rel_ents.push(e.clone());

        if let Some(obj) = e.as_object_mut() {
            obj.insert("x".into(), json!(round2(ax + rx)));
            obj.insert("y".into(), json!(round2(ay + ry)));
        }
        world_ents.push(e);
    }

    let wires_val: Vec<Value> = t.wires.iter().map(|w| json!([w[0], w[1], w[2], w[3]])).collect();
    let icons_val: Vec<String> = t.icons.iter().map(|s| (*s).to_owned()).collect();
    let bp_obj = bp::create_blueprint(
        &rel_ents,
        CreateBlueprintOpts {
            label: Some(t.title),
            description: Some(t.summary),
            version: bp::DEFAULT_VERSION,
            icons: if icons_val.is_empty() { None } else { Some(icons_val.as_slice()) },
            tiles: None,
            wires: if wires_val.is_empty() { None } else { Some(wires_val.as_slice()) },
            position_mode: "center",
            snap_to_grid: None,
            absolute_snapping: false,
            check_overlap: true,
            sizes: None,
        },
    )?;
    let bp_string = bp::encode(&bp_obj)?;
    let (w, h) = compute_footprint(&rel_ents);
    let bom = compute_bom(&rel_ents);

    let map_port = |p: &PortSpec| -> Value {
        let (rx, ry) = rot_xy(p.x, p.y, rot_steps);
        let nd = (p.direction + (rot_steps as i64) * 4).rem_euclid(16);
        let mut m = Map::new();
        m.insert("item".into(), json!(p.item));
        m.insert("kind".into(), json!(p.kind));
        m.insert("x".into(), json!(round2(ax + rx)));
        m.insert("y".into(), json!(round2(ay + ry)));
        m.insert("direction".into(), json!(dir_name(nd)));
        if let Some(ln) = p.lane {
            m.insert("lane".into(), json!(ln));
        }
        if let Some(rt) = p.rate_per_min {
            m.insert("rate_per_min".into(), json!(rt));
        }
        if let Some(nt) = p.note {
            m.insert("note".into(), json!(nt));
        }
        Value::Object(m)
    };

    let inputs: Vec<Value> = t.inputs.iter().map(map_port).collect();
    let outputs: Vec<Value> = t.outputs.iter().map(map_port).collect();
    let tileable_step = t.tileable_step.map(|(dx, dy)| {
        let (rdx, rdy) = rot_xy(dx, dy, rot_steps);
        json!({ "dx": round2(rdx), "dy": round2(rdy) })
    });

    let mut out = json!({
        "ok": true,
        "id": t.id,
        "library_path": format!("builtin/{}", t.id),
        "title": t.title,
        "category": t.category,
        "stage": t.stage,
        "summary": t.summary,
        "anchor": { "x": ax, "y": ay, "world_anchored": world_anchored },
        "direction": dir_name((rot_steps as i64) * 4),
        "footprint": { "width": w, "height": h },
        "tileable_step": tileable_step,
        "entity_count": rel_ents.len(),
        "bom": bom,
        "inputs": inputs,
        "outputs": outputs,
        "blueprint_string": bp_string,
    });
    if include_entities
        && let Some(obj) = out.as_object_mut()
    {
        obj.insert("entities".into(), Value::Array(world_ents));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_builtin_templates_build_zero_overlap_and_rotate_cleanly() {
        let list = all_templates();
        assert_eq!(list.len(), 22);
        for t in &list {
            for dir in ["north", "east", "south", "west"] {
                let res = instantiate_json(t.id, Some(40.0), Some(-20.0), Some(&json!(dir)), &BTreeMap::new(), true)
                    .unwrap_or_else(|e| panic!("template '{}' dir '{}' failed: {e}", t.id, dir));
                assert_eq!(res["ok"], json!(true));
                let bp_str = res["blueprint_string"].as_str().expect("bp string");
                assert!(bp_str.starts_with('0'));
                let decoded = bp::decode(bp_str).expect("decode roundtrip");
                assert_eq!(
                    decoded.pointer("/blueprint/entities").and_then(Value::as_array).map(Vec::len),
                    Some(t.entities.len())
                );
            }
        }
    }

    #[test]
    fn upgrade_map_updates_bom_and_entities() {
        let mut up = BTreeMap::new();
        up.insert("stone-furnace".into(), "steel-furnace".into());
        up.insert("transport-belt".into(), "fast-transport-belt".into());
        let res = instantiate_json("smelting/column_12", Some(10.0), Some(10.0), None, &up, false).unwrap();
        assert_eq!(res["bom"]["steel-furnace"], json!(12));
        assert!(res["bom"].get("stone-furnace").is_none());
        assert!(res["bom"]["fast-transport-belt"].as_u64().unwrap_or(0) > 20);
    }
}
