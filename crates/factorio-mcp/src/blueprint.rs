//! Offline Factorio blueprint exchange string tooling (`"0" + base64(zlib(json))`).

use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use serde_json::{Map, Value, json};

use crate::error::{Error, Result};

pub const BLUEPRINT_KINDS: &[&str] = &[
    "blueprint",
    "blueprint_book",
    "deconstruction_planner",
    "upgrade_planner",
];

/// Cap decompressed blueprint JSON to guard against zip bombs (128 MiB).
pub const MAX_DECODED_BYTES: usize = 128 * 1024 * 1024;

pub const DEFAULT_VERSION: u64 = 2u64 << 48;
const V2_THRESHOLD: u64 = 2u64 << 48;

pub fn version_to_int(version: &str) -> Result<u64> {
    let mut parts = [0u64; 4];
    for (i, seg) in version.split('.').take(4).enumerate() {
        parts[i] = seg
            .parse::<u64>()
            .map_err(|_| Error::Blueprint(format!("invalid version string '{version}'")))?;
    }
    Ok((parts[0] << 48) | (parts[1] << 32) | (parts[2] << 16) | parts[3])
}

pub fn int_to_version(v: u64) -> String {
    format!(
        "{}.{}.{}",
        (v >> 48) & 0xFFFF,
        (v >> 32) & 0xFFFF,
        (v >> 16) & 0xFFFF
    )
}

fn is_v1(bp_body: &Map<String, Value>) -> bool {
    bp_body
        .get("version")
        .and_then(Value::as_u64)
        .is_some_and(|v| v > 0 && v < V2_THRESHOLD)
}

pub fn kind_of(obj: &Value) -> Result<&'static str> {
    let Some(map) = obj.as_object() else {
        return Err(Error::Blueprint("blueprint JSON must be an object".into()));
    };
    for &k in BLUEPRINT_KINDS {
        if map.contains_key(k) {
            return Ok(k);
        }
    }
    let keys: Vec<&str> = map.keys().take(5).map(String::as_str).collect();
    Err(Error::Blueprint(format!(
        "not a blueprint object (keys: {keys:?})"
    )))
}

/// Verified tile footprint `(width, height)` of vanilla + Space Age 2.1.28 entities.
pub fn builtin_entity_size(name: &str) -> (i32, i32) {
    match name {
        "transport-belt"
        | "fast-transport-belt"
        | "express-transport-belt"
        | "turbo-transport-belt"
        | "underground-belt"
        | "fast-underground-belt"
        | "express-underground-belt"
        | "turbo-underground-belt"
        | "inserter"
        | "burner-inserter"
        | "fast-inserter"
        | "long-handed-inserter"
        | "bulk-inserter"
        | "stack-inserter"
        | "small-electric-pole"
        | "medium-electric-pole"
        | "wooden-chest"
        | "iron-chest"
        | "steel-chest"
        | "passive-provider-chest"
        | "active-provider-chest"
        | "storage-chest"
        | "buffer-chest"
        | "requester-chest"
        | "pipe"
        | "pipe-to-ground"
        | "stone-wall"
        | "small-lamp"
        | "constant-combinator"
        | "programmable-speaker"
        | "land-mine"
        | "heat-pipe"
        | "linked-chest"
        | "display-panel"
        | "rail-signal"
        | "rail-chain-signal"
        | "lightning-rod"
        | "gate"
        | "offshore-pump" => (1, 1),
        "splitter" | "fast-splitter" | "express-splitter" | "turbo-splitter" => (2, 1),
        "pump"
        | "arithmetic-combinator"
        | "decider-combinator"
        | "selector-combinator"
        | "loader"
        | "fast-loader"
        | "express-loader"
        | "turbo-loader" => (1, 2),
        "stone-furnace"
        | "steel-furnace"
        | "big-electric-pole"
        | "substation"
        | "accumulator"
        | "burner-mining-drill"
        | "train-stop"
        | "gun-turret"
        | "laser-turret"
        | "power-switch"
        | "lightning-collector"
        | "straight-rail"
        | "elevated-straight-rail"
        | "half-diagonal-rail"
        | "elevated-half-diagonal-rail"
        | "curved-rail-b"
        | "elevated-curved-rail-b" => (2, 2),
        "recycler" | "curved-rail-a" | "elevated-curved-rail-a" => (2, 4),
        "assembling-machine-1"
        | "assembling-machine-2"
        | "assembling-machine-3"
        | "electric-furnace"
        | "electric-mining-drill"
        | "solar-panel"
        | "lab"
        | "beacon"
        | "chemical-plant"
        | "storage-tank"
        | "radar"
        | "centrifuge"
        | "pumpjack"
        | "artillery-turret"
        | "biochamber"
        | "agricultural-tower"
        | "heating-tower"
        | "asteroid-collector"
        | "rocket-turret"
        | "rail-support" => (3, 3),
        "roboport"
        | "electromagnetic-plant"
        | "cargo-bay"
        | "landing-pad-unloading-bay"
        | "tesla-turret" => (4, 4),
        "oil-refinery"
        | "foundry"
        | "nuclear-reactor"
        | "cryogenic-plant"
        | "big-mining-drill"
        | "captive-biter-spawner"
        | "biolab" => (5, 5),
        "steam-engine" | "steam-turbine" | "fusion-generator" | "railgun-turret" => (3, 5),
        "boiler" | "heat-exchanger" => (3, 2),
        "flamethrower-turret" | "crusher" => (2, 3),
        "thruster" => (4, 5),
        "fusion-reactor" => (6, 6),
        "space-platform-hub" | "cargo-landing-pad" => (8, 8),
        "rocket-silo" => (9, 9),
        "rail-ramp" => (2, 16),
        "locomotive" => (2, 6),
        "cargo-wagon" | "fluid-wagon" | "artillery-wagon" => (2, 5),
        _ => (1, 1),
    }
}

pub fn entity_size(name: &str, sizes: Option<&HashMap<String, (i32, i32)>>) -> (i32, i32) {
    if let Some(map) = sizes
        && let Some(&sz) = map.get(name)
    {
        return sz;
    }
    builtin_entity_size(name)
}

fn is_rail_entity(name: &str) -> bool {
    matches!(
        name,
        "straight-rail"
            | "curved-rail"
            | "curved-rail-a"
            | "curved-rail-b"
            | "half-diagonal-rail"
            | "elevated-straight-rail"
            | "elevated-curved-rail-a"
            | "elevated-curved-rail-b"
            | "elevated-half-diagonal-rail"
            | "legacy-straight-rail"
            | "legacy-curved-rail"
            | "rail-ramp"
    )
}

fn is_splitter_entity(name: &str) -> bool {
    matches!(
        name,
        "splitter" | "fast-splitter" | "express-splitter" | "turbo-splitter"
    )
}

fn is_mirrorable_entity(name: &str) -> bool {
    matches!(
        name,
        "oil-refinery"
            | "chemical-plant"
            | "assembling-machine-2"
            | "assembling-machine-3"
            | "foundry"
            | "electromagnetic-plant"
            | "cryogenic-plant"
            | "biochamber"
            | "centrifuge"
            | "pumpjack"
            | "boiler"
            | "heat-exchanger"
            | "fusion-generator"
            | "fusion-reactor"
            | "thruster"
            | "crusher"
            | "recycler"
            | "electric-mining-drill"
            | "big-mining-drill"
    )
}

pub fn decode(bp_string: &str) -> Result<Value> {
    let s: String = bp_string.split_whitespace().collect();
    if s.is_empty() {
        return Err(Error::Blueprint("empty blueprint string".into()));
    }
    if s.starts_with('{') {
        let obj: Value = serde_json::from_str(&s)
            .map_err(|e| Error::Blueprint(format!("invalid blueprint JSON: {e}")))?;
        if !obj.is_object() {
            return Err(Error::Blueprint("blueprint JSON must be an object".into()));
        }
        return Ok(obj);
    }
    let first = s.as_bytes()[0];
    if first != b'0' {
        return Err(Error::Blueprint(format!(
            "unsupported blueprint string version byte '{}' (expected '0')",
            first as char
        )));
    }
    let mut b64 = s[1..].to_owned();
    let rem = b64.len() % 4;
    if rem != 0 {
        for _ in 0..(4 - rem) {
            b64.push('=');
        }
    }
    let raw = BASE64
        .decode(&b64)
        .map_err(|e| Error::Blueprint(format!("invalid blueprint base64: {e}")))?;
    let decoder = ZlibDecoder::new(raw.as_slice());
    let mut limited = decoder.take((MAX_DECODED_BYTES + 1) as u64);
    let mut out = Vec::new();
    limited
        .read_to_end(&mut out)
        .map_err(|e| Error::Blueprint(format!("invalid blueprint zlib stream: {e}")))?;
    if out.len() > MAX_DECODED_BYTES {
        return Err(Error::Blueprint(format!(
            "blueprint exceeds maximum decoded size ({MAX_DECODED_BYTES} bytes)"
        )));
    }
    let obj: Value = serde_json::from_slice(&out)
        .map_err(|e| Error::Blueprint(format!("invalid blueprint JSON: {e}")))?;
    if !obj.is_object() {
        return Err(Error::Blueprint("blueprint JSON must be an object".into()));
    }
    Ok(obj)
}

pub fn encode(obj: &Value) -> Result<String> {
    let raw = serde_json::to_vec(obj)?;
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::best());
    enc.write_all(&raw)
        .map_err(|e| Error::Blueprint(format!("zlib encode error: {e}")))?;
    let compressed = enc
        .finish()
        .map_err(|e| Error::Blueprint(format!("zlib finish error: {e}")))?;
    let mut out = String::with_capacity(1 + (compressed.len() * 4) / 3 + 4);
    out.push('0');
    BASE64.encode_string(&compressed, &mut out);
    Ok(out)
}

fn signal_name(sig: Option<&Value>) -> Option<String> {
    let sig = sig?.as_object()?;
    let name = sig.get("name")?.as_str()?;
    let t = sig.get("type").and_then(Value::as_str);
    let base = match t {
        None | Some("item") => name.to_owned(),
        Some(ty) => format!("{ty}:{name}"),
    };
    match sig.get("quality").and_then(Value::as_str) {
        Some(q) if q != "normal" && !q.is_empty() => Some(format!("{base}@{q}")),
        _ => Some(base),
    }
}

fn module_items(entity: &Value) -> HashMap<String, u64> {
    let mut counts: HashMap<String, u64> = HashMap::new();
    let Some(items) = entity.get("items") else {
        return counts;
    };
    if let Some(obj) = items.as_object() {
        for (k, v) in obj {
            if let Some(n) = v.as_u64().or_else(|| v.as_f64().map(|f| f.max(0.0) as u64)) {
                *counts.entry(k.clone()).or_insert(0) += n;
            }
        }
    } else if let Some(arr) = items.as_array() {
        for req in arr {
            let Some(req_obj) = req.as_object() else { continue };
            let Some(ident) = req_obj.get("id").and_then(Value::as_object) else {
                continue;
            };
            let Some(name) = ident.get("name").and_then(Value::as_str) else {
                continue;
            };
            let key = match ident.get("quality").and_then(Value::as_str) {
                Some(q) if q != "normal" && !q.is_empty() => format!("{name}@{q}"),
                _ => name.to_owned(),
            };
            let mut n: u64 = 0;
            if let Some(inv) = req_obj.get("items").and_then(Value::as_object) {
                for v in inv.values() {
                    if let Some(list) = v.as_array() {
                        for slot in list {
                            let c = slot
                                .as_object()
                                .and_then(|o| o.get("count"))
                                .and_then(|c| c.as_u64().or_else(|| c.as_f64().map(|f| f.max(0.0) as u64)))
                                .unwrap_or(1);
                            n += c;
                        }
                    } else if let Some(num) = v.as_u64().or_else(|| v.as_f64().map(|f| f.max(0.0) as u64)) {
                        n += num;
                    }
                }
            }
            *counts.entry(key).or_insert(0) += if n > 0 { n } else { 1 };
        }
    }
    counts
}

#[derive(Debug, Clone, Copy)]
pub struct BoundingBox {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub width: i64,
    pub height: i64,
}

pub fn bounding_box(
    entities: &[Value],
    tiles: &[Value],
    sizes: Option<&HashMap<String, (i32, i32)>>,
    v1: bool,
) -> Option<BoundingBox> {
    let mut left = f64::INFINITY;
    let mut top = f64::INFINITY;
    let mut right = f64::NEG_INFINITY;
    let mut bottom = f64::NEG_INFINITY;
    let mut any = false;

    for e in entities {
        let Some(name) = e.get("name").and_then(Value::as_str) else {
            continue;
        };
        let Some(pos) = e.get("position").and_then(Value::as_object) else {
            continue;
        };
        let (Some(x), Some(y)) = (
            pos.get("x").and_then(Value::as_f64),
            pos.get("y").and_then(Value::as_f64),
        ) else {
            continue;
        };
        let (mut w, mut h) = entity_size(name, sizes);
        let d = e.get("direction").and_then(Value::as_i64).unwrap_or(0);
        if (v1 && (d == 2 || d == 6)) || (!v1 && (d == 4 || d == 12)) {
            std::mem::swap(&mut w, &mut h);
        }
        let hw = (w as f64) / 2.0;
        let hh = (h as f64) / 2.0;
        left = left.min(x - hw);
        right = right.max(x + hw);
        top = top.min(y - hh);
        bottom = bottom.max(y + hh);
        any = true;
    }

    for t in tiles {
        let Some(pos) = t.get("position").and_then(Value::as_object) else {
            continue;
        };
        let (Some(x), Some(y)) = (
            pos.get("x").and_then(Value::as_f64),
            pos.get("y").and_then(Value::as_f64),
        ) else {
            continue;
        };
        left = left.min(x);
        right = right.max(x + 1.0);
        top = top.min(y);
        bottom = bottom.max(y + 1.0);
        any = true;
    }

    if !any {
        return None;
    }
    Some(BoundingBox {
        left,
        top,
        right,
        bottom,
        width: (right - left - 1e-9).ceil() as i64,
        height: (bottom - top - 1e-9).ceil() as i64,
    })
}

fn sorted_count_map(counts: HashMap<String, u64>) -> Map<String, Value> {
    let mut pairs: Vec<(String, u64)> = counts.into_iter().collect();
    pairs.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut out = Map::new();
    for (k, v) in pairs {
        out.insert(k, Value::Number(v.into()));
    }
    out
}

pub fn summarize(
    obj: &Value,
    max_depth: usize,
    sizes: Option<&HashMap<String, (i32, i32)>>,
) -> Result<Value> {
    summarize_inner(obj, max_depth, 0, sizes)
}

fn summarize_inner(
    obj: &Value,
    max_depth: usize,
    depth: usize,
    sizes: Option<&HashMap<String, (i32, i32)>>,
) -> Result<Value> {
    let kind = kind_of(obj)?;
    let body = obj
        .get(kind)
        .and_then(Value::as_object)
        .ok_or_else(|| Error::Blueprint(format!("invalid '{kind}' body")))?;
    let mut out = Map::new();
    out.insert("type".into(), json!(kind));
    for k in ["label", "description"] {
        if let Some(s) = body.get(k).and_then(Value::as_str)
            && !s.is_empty()
        {
            out.insert(k.into(), json!(s));
        }
    }
    if let Some(v) = body.get("version").and_then(Value::as_u64) {
        out.insert("game_version".into(), json!(int_to_version(v)));
    }
    if let Some(icons) = body.get("icons").and_then(Value::as_array)
        && !icons.is_empty()
    {
        let names: Vec<Value> = icons
            .iter()
            .map(|i| match signal_name(i.get("signal")) {
                Some(s) => Value::String(s),
                None => Value::Null,
            })
            .collect();
        out.insert("icons".into(), Value::Array(names));
    }

    match kind {
        "blueprint" => {
            let ents = body
                .get("entities")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let tiles = body
                .get("tiles")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let mut counts: HashMap<String, u64> = HashMap::new();
            let mut bom: HashMap<String, u64> = HashMap::new();
            let mut recipes: HashMap<String, u64> = HashMap::new();
            for e in ents {
                if let Some(n) = e.get("name").and_then(Value::as_str) {
                    *counts.entry(n.to_owned()).or_insert(0) += 1;
                    let bom_key = match e.get("quality").and_then(Value::as_str) {
                        Some(q) if q != "normal" && !q.is_empty() => format!("{n}@{q}"),
                        _ => n.to_owned(),
                    };
                    *bom.entry(bom_key).or_insert(0) += 1;
                }
                for (mk, mv) in module_items(e) {
                    *bom.entry(mk).or_insert(0) += mv;
                }
                if let Some(r) = e.get("recipe").and_then(Value::as_str)
                    && !r.is_empty()
                {
                    *recipes.entry(r.to_owned()).or_insert(0) += 1;
                }
            }
            out.insert("entity_count".into(), json!(ents.len()));
            out.insert("entities".into(), Value::Object(sorted_count_map(counts)));
            if !tiles.is_empty() {
                let mut tcounts: HashMap<String, u64> = HashMap::new();
                for t in tiles {
                    if let Some(n) = t.get("name").and_then(Value::as_str) {
                        *tcounts.entry(n.to_owned()).or_insert(0) += 1;
                        *bom.entry(n.to_owned()).or_insert(0) += 1;
                    }
                }
                out.insert("tiles".into(), Value::Object(sorted_count_map(tcounts)));
            }
            out.insert(
                "bill_of_materials_approx".into(),
                Value::Object(sorted_count_map(bom)),
            );
            if !recipes.is_empty() {
                out.insert("recipes".into(), Value::Object(sorted_count_map(recipes)));
            }
            if let Some(bb) = bounding_box(ents, tiles, sizes, is_v1(body)) {
                out.insert("size".into(), json!({ "width": bb.width, "height": bb.height }));
            }
            if let Some(sched) = body.get("schedules").and_then(Value::as_array)
                && !sched.is_empty()
            {
                out.insert("train_schedules".into(), json!(sched.len()));
            }
            if let Some(wires) = body.get("wires").and_then(Value::as_array)
                && !wires.is_empty()
            {
                out.insert("wires".into(), json!(wires.len()));
            }
            for k in [
                "snap-to-grid",
                "absolute-snapping",
                "position-relative-to-grid",
            ] {
                if let Some(v) = body.get(k) {
                    out.insert(k.into(), v.clone());
                }
            }
            if let Some(params) = body.get("parameters").and_then(Value::as_array)
                && !params.is_empty()
            {
                out.insert("parameters".into(), json!(params.len()));
            }
        }
        "blueprint_book" => {
            out.insert(
                "active_index".into(),
                body.get("active_index").cloned().unwrap_or_else(|| json!(0)),
            );
            let mut children = Vec::new();
            if let Some(arr) = body.get("blueprints").and_then(Value::as_array) {
                for child in arr {
                    let mut entry = Map::new();
                    entry.insert(
                        "index".into(),
                        child.get("index").cloned().unwrap_or(Value::Null),
                    );
                    if depth < max_depth {
                        match summarize_inner(child, max_depth, depth + 1, sizes) {
                            Ok(Value::Object(sub)) => {
                                for (k, v) in sub {
                                    entry.insert(k, v);
                                }
                            }
                            _ => {
                                entry.insert("type".into(), json!("unknown"));
                            }
                        }
                    } else if let Ok(ck) = kind_of(child) {
                        entry.insert("type".into(), json!(ck));
                        if let Some(lbl) = child
                            .get(ck)
                            .and_then(|b| b.get("label"))
                            .and_then(Value::as_str)
                        {
                            entry.insert("label".into(), json!(lbl));
                        }
                    } else {
                        entry.insert("type".into(), json!("unknown"));
                    }
                    children.push(Value::Object(entry));
                }
            }
            out.insert("count".into(), json!(children.len()));
            out.insert("contents".into(), Value::Array(children));
        }
        "deconstruction_planner" => {
            out.insert(
                "settings".into(),
                body.get("settings").cloned().unwrap_or_else(|| json!({})),
            );
        }
        "upgrade_planner" => {
            let mut mappers = Vec::new();
            if let Some(arr) = body
                .get("settings")
                .and_then(|s| s.get("mappers"))
                .and_then(Value::as_array)
            {
                for m in arr {
                    if let Some(mo) = m.as_object() {
                        let from = mo
                            .get("from")
                            .and_then(Value::as_object)
                            .and_then(|o| o.get("name"))
                            .cloned()
                            .unwrap_or(Value::Null);
                        let to = mo
                            .get("to")
                            .and_then(Value::as_object)
                            .and_then(|o| o.get("name"))
                            .cloned()
                            .unwrap_or(Value::Null);
                        mappers.push(json!({ "from": from, "to": to }));
                    }
                }
            }
            out.insert("mappers".into(), Value::Array(mappers));
        }
        _ => {}
    }

    Ok(Value::Object(out))
}

pub fn iter_blueprints<'a>(obj: &'a Value, path: &str) -> Vec<(String, &'a Value)> {
    let mut out = Vec::new();
    iter_blueprints_inner(obj, path, &mut out);
    out
}

fn iter_blueprints_inner<'a>(obj: &'a Value, path: &str, out: &mut Vec<(String, &'a Value)>) {
    let Ok(kind) = kind_of(obj) else { return };
    let label = obj
        .get(kind)
        .and_then(|b| b.get("label"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let here = if path.is_empty() {
        if label.is_empty() {
            kind.to_owned()
        } else {
            label.to_owned()
        }
    } else {
        format!("{path}/{label}")
    };
    out.push((here.clone(), obj));
    if kind == "blueprint_book"
        && let Some(children) = obj
            .get(kind)
            .and_then(|b| b.get("blueprints"))
            .and_then(Value::as_array)
    {
        for child in children {
            iter_blueprints_inner(child, &here, out);
        }
    }
}

pub fn get_book_child(obj: &Value, indices: &[i64]) -> Result<Value> {
    let mut cur = obj.clone();
    for &idx in indices {
        if kind_of(&cur)? != "blueprint_book" {
            return Err(Error::Blueprint(
                "path goes through a non-book object".into(),
            ));
        }
        let children = cur
            .get("blueprint_book")
            .and_then(|b| b.get("blueprints"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let found = children
            .iter()
            .find(|c| c.get("index").and_then(Value::as_i64) == Some(idx));
        let Some(slot) = found else {
            let have: Vec<Option<i64>> = children
                .iter()
                .map(|c| c.get("index").and_then(Value::as_i64))
                .collect();
            return Err(Error::Blueprint(format!(
                "no slot with index {idx} in book (have {have:?})"
            )));
        };
        let mut next = slot.as_object().cloned().unwrap_or_default();
        next.remove("index");
        cur = Value::Object(next);
    }
    Ok(cur)
}

pub fn norm_direction(d: Option<&Value>) -> Result<i64> {
    let Some(v) = d else { return Ok(0) };
    if v.is_null() {
        return Ok(0);
    }
    if let Some(s) = v.as_str() {
        return match s.trim().to_ascii_lowercase().as_str() {
            "north" | "n" | "up" => Ok(0),
            "northeast" | "ne" => Ok(2),
            "east" | "e" | "right" => Ok(4),
            "southeast" | "se" => Ok(6),
            "south" | "s" | "down" => Ok(8),
            "southwest" | "sw" => Ok(10),
            "west" | "w" | "left" => Ok(12),
            "northwest" | "nw" => Ok(14),
            other => Err(Error::Blueprint(format!("unknown direction '{other}'"))),
        };
    }
    if let Some(n) = v.as_i64() {
        if (0..16).contains(&n) {
            return Ok(n);
        }
        return Err(Error::Blueprint(format!(
            "direction integer must be in 0..15, got {n}"
        )));
    }
    Err(Error::Blueprint(format!("invalid direction value: {v}")))
}

pub fn make_signal(name: &str) -> Value {
    if let Some((t, n)) = name.split_once(':') {
        json!({ "type": t, "name": n })
    } else {
        json!({ "name": name })
    }
}

pub struct CreateBlueprintOpts<'a> {
    pub label: Option<&'a str>,
    pub description: Option<&'a str>,
    pub icons: Option<&'a [String]>,
    pub tiles: Option<&'a [Value]>,
    pub wires: Option<&'a [Value]>,
    pub position_mode: &'a str,
    pub sizes: Option<&'a HashMap<String, (i32, i32)>>,
    pub version: u64,
    pub snap_to_grid: Option<(i64, i64)>,
    pub absolute_snapping: bool,
    pub check_overlap: bool,
}

impl Default for CreateBlueprintOpts<'_> {
    fn default() -> Self {
        Self {
            label: None,
            description: None,
            icons: None,
            tiles: None,
            wires: None,
            position_mode: "center",
            sizes: None,
            version: DEFAULT_VERSION,
            snap_to_grid: None,
            absolute_snapping: false,
            check_overlap: true,
        }
    }
}

pub fn create_blueprint(entities: &[Value], opts: CreateBlueprintOpts<'_>) -> Result<Value> {
    if opts.position_mode != "center" && opts.position_mode != "tile" {
        return Err(Error::Blueprint(
            "position_mode must be 'center' or 'tile'".into(),
        ));
    }
    let mut out_entities = Vec::with_capacity(entities.len());
    let mut occupied: HashMap<(i64, i64), String> = HashMap::new();
    let mut name_counts: HashMap<String, usize> = HashMap::new();

    for (idx, raw) in entities.iter().enumerate() {
        let num = idx + 1;
        let mut e = raw
            .as_object()
            .cloned()
            .ok_or_else(|| Error::Blueprint(format!("entity #{num} must be an object")))?;
        e.remove("entity_number");
        let name = e
            .remove("name")
            .and_then(|v| v.as_str().map(ToOwned::to_owned))
            .filter(|s| !s.is_empty())
            .ok_or_else(|| Error::Blueprint(format!("entity #{num} has no name")))?;
        let (mut x, mut y) = if let Some(pos) = e.remove("position").and_then(|v| v.as_object().cloned()) {
            let x = pos
                .get("x")
                .and_then(Value::as_f64)
                .ok_or_else(|| Error::Blueprint(format!("entity #{num} ({name}) missing position.x")))?;
            let y = pos
                .get("y")
                .and_then(Value::as_f64)
                .ok_or_else(|| Error::Blueprint(format!("entity #{num} ({name}) missing position.y")))?;
            (x, y)
        } else {
            let x = e
                .remove("x")
                .and_then(|v| v.as_f64())
                .ok_or_else(|| Error::Blueprint(format!("entity #{num} ({name}) has no position")))?;
            let y = e
                .remove("y")
                .and_then(|v| v.as_f64())
                .ok_or_else(|| Error::Blueprint(format!("entity #{num} ({name}) has no position")))?;
            (x, y)
        };
        let dir_val = e.remove("direction");
        let direction = norm_direction(dir_val.as_ref())?;
        if direction % 4 != 0
            && !is_rail_entity(&name)
            && !name.contains("rail-signal")
            && !name.contains("rail-chain-signal")
        {
            return Err(Error::Blueprint(format!(
                "entity #{num} ({name}): diagonal direction {direction} is only valid for rails/signals; use cardinal 0/4/8/12 (north/east/south/west)"
            )));
        }
        let (mut w, mut h) = entity_size(&name, opts.sizes);
        if direction == 4 || direction == 12 {
            std::mem::swap(&mut w, &mut h);
        }
        if opts.position_mode == "tile" {
            x += (w as f64) / 2.0;
            y += (h as f64) / 2.0;
        }
        if opts.check_overlap && !is_rail_entity(&name) && w > 0 && h > 0 {
            let left = (x - (w as f64) / 2.0 + 1e-6).floor() as i64;
            let top = (y - (h as f64) / 2.0 + 1e-6).floor() as i64;
            for tx in left..(left + w as i64) {
                for ty in top..(top + h as i64) {
                    if let Some(prev) = occupied.get(&(tx, ty)) {
                        return Err(Error::Blueprint(format!(
                            "entity #{num} {name} at ({x},{y}) overlaps {prev} on tile ({tx},{ty})"
                        )));
                    }
                    occupied.insert((tx, ty), format!("#{num} {name}"));
                }
            }
        }
        let mut ent = Map::new();
        ent.insert("entity_number".into(), json!(num));
        ent.insert("name".into(), json!(name));
        ent.insert("position".into(), json!({ "x": x, "y": y }));
        if direction != 0 {
            ent.insert("direction".into(), json!(direction));
        }
        // Normalize friendly Factorio 2.0 underground-belt/loader & train-stop/cargo-wagon aliases
        if let Some(btg) = e
            .remove("belt_to_ground_type")
            .or_else(|| e.remove("underground_type"))
            .or_else(|| e.remove("loader_type"))
        {
            if let Some(s) = btg.as_str() {
                let low = s.trim().to_ascii_lowercase();
                if low == "input" || low == "output" {
                    e.entry("type".to_owned()).or_insert_with(|| json!(low));
                }
            }
        }
        if let Some(sn) = e.remove("station_name").or_else(|| e.remove("backer_name")) {
            e.entry("station".to_owned()).or_insert(sn);
        }
        if let Some(tl) = e.remove("trains_limit") {
            e.entry("manual_trains_limit".to_owned()).or_insert(tl);
        }
        if let Some(wf) = e.remove("wagon_filters").or_else(|| e.remove("slot_filters")) {
            if let Some(arr) = wf.as_array() {
                let filters: Vec<Value> = arr
                    .iter()
                    .filter_map(|item| {
                        let o = item.as_object()?;
                        let idx = o.get("slot").or_else(|| o.get("index"))?.as_u64()?;
                        let nm = o.get("item").or_else(|| o.get("name"))?.as_str()?;
                        let mut f = Map::new();
                        f.insert("index".into(), json!(idx));
                        f.insert("name".into(), json!(nm));
                        if let Some(q) = o.get("quality").and_then(Value::as_str) {
                            f.insert("quality".into(), json!(q));
                        }
                        if let Some(c) = o.get("comparator").and_then(Value::as_str) {
                            f.insert("comparator".into(), json!(c));
                        }
                        Some(Value::Object(f))
                    })
                    .collect();
                if !filters.is_empty() {
                    let inv = e
                        .entry("inventory".to_owned())
                        .or_insert_with(|| json!({}));
                    if let Some(inv_obj) = inv.as_object_mut() {
                        inv_obj.insert("filters".into(), Value::Array(filters));
                    }
                }
            }
        }
        for (k, v) in e {
            ent.insert(k, v);
        }
        ent.insert("entity_number".into(), json!(num));
        *name_counts.entry(name).or_insert(0) += 1;
        out_entities.push(Value::Object(ent));
    }

    let mut bp = Map::new();
    bp.insert("item".into(), json!("blueprint"));
    bp.insert("version".into(), json!(opts.version));
    if let Some(l) = opts.label.filter(|s| !s.is_empty()) {
        bp.insert("label".into(), json!(l));
    }
    if let Some(d) = opts.description.filter(|s| !s.is_empty()) {
        bp.insert("description".into(), json!(d));
    }
    if !out_entities.is_empty() {
        bp.insert("entities".into(), Value::Array(out_entities.clone()));
    }
    let mut out_tiles = Vec::new();
    if let Some(tiles) = opts.tiles {
        for t in tiles {
            let to = t
                .as_object()
                .ok_or_else(|| Error::Blueprint("tile entry must be an object".into()))?;
            let tname = to
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| Error::Blueprint("tile missing name".into()))?;
            let pos = if let Some(p) = to.get("position") {
                p.clone()
            } else {
                let x = to.get("x").and_then(Value::as_f64).unwrap_or(0.0) as i64;
                let y = to.get("y").and_then(Value::as_f64).unwrap_or(0.0) as i64;
                json!({ "x": x, "y": y })
            };
            out_tiles.push(json!({ "name": tname, "position": pos }));
        }
        if !out_tiles.is_empty() {
            bp.insert("tiles".into(), Value::Array(out_tiles.clone()));
        }
    }
    if let Some(wires) = opts.wires
        && !wires.is_empty()
    {
        bp.insert("wires".into(), Value::Array(wires.to_vec()));
    }
    if out_entities.is_empty() && out_tiles.is_empty() {
        return Err(Error::Blueprint(
            "a blueprint needs at least one entity or tile".into(),
        ));
    }
    if let Some(icons) = opts.icons
        && !icons.is_empty()
    {
        let arr: Vec<Value> = icons
            .iter()
            .take(4)
            .enumerate()
            .map(|(i, n)| json!({ "signal": make_signal(n), "index": i + 1 }))
            .collect();
        bp.insert("icons".into(), Value::Array(arr));
    } else if let Some((top_name, _)) = name_counts
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
    {
        bp.insert(
            "icons".into(),
            json!([{ "signal": { "name": top_name }, "index": 1 }]),
        );
    }
    if let Some((gx, gy)) = opts.snap_to_grid {
        bp.insert("snap-to-grid".into(), json!({ "x": gx, "y": gy }));
        if opts.absolute_snapping {
            bp.insert("absolute-snapping".into(), json!(true));
        }
    }

    Ok(json!({ "blueprint": Value::Object(bp) }))
}

pub fn create_book(
    children: &[Value],
    label: Option<&str>,
    description: Option<&str>,
    version: u64,
) -> Result<Value> {
    let mut slots = Vec::with_capacity(children.len());
    for (i, child) in children.iter().enumerate() {
        kind_of(child)?;
        let mut slot = child.as_object().cloned().unwrap_or_default();
        slot.insert("index".into(), json!(i));
        slots.push(Value::Object(slot));
    }
    let mut book = Map::new();
    book.insert("item".into(), json!("blueprint-book"));
    book.insert("blueprints".into(), Value::Array(slots));
    book.insert("active_index".into(), json!(0));
    book.insert("version".into(), json!(version));
    if let Some(l) = label.filter(|s| !s.is_empty()) {
        book.insert("label".into(), json!(l));
    }
    if let Some(d) = description.filter(|s| !s.is_empty()) {
        book.insert("description".into(), json!(d));
    }
    Ok(json!({ "blueprint_book": Value::Object(book) }))
}

fn swap_lr(v: &str) -> &str {
    match v {
        "left" => "right",
        "right" => "left",
        other => other,
    }
}

pub fn transform(
    obj: &Value,
    rotate: i32,
    flip_x: bool,
    flip_y: bool,
    offset: (f64, f64),
    sizes: Option<&HashMap<String, (i32, i32)>>,
) -> Result<Value> {
    if kind_of(obj)? != "blueprint" {
        return Err(Error::Blueprint(
            "transform only supports single blueprints".into(),
        ));
    }
    let mut out = obj.clone();
    let bp = out
        .get_mut("blueprint")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| Error::Blueprint("missing blueprint body".into()))?;
    let v1 = is_v1(bp);
    let modulus: i64 = if v1 { 8 } else { 16 };
    let step: i64 = if v1 { 2 } else { 4 };
    let q = rotate.rem_euclid(4) as i64;
    let mirrored = flip_x != flip_y;

    let rot = |mut x: f64, mut y: f64| -> (f64, f64) {
        for _ in 0..q {
            let nx = -y;
            let ny = x;
            x = nx;
            y = ny;
        }
        if flip_x {
            x = -x;
        }
        if flip_y {
            y = -y;
        }
        (x + offset.0, y + offset.1)
    };

    let has_rails = bp
        .get("entities")
        .and_then(Value::as_array)
        .is_some_and(|ents| {
            ents.iter()
                .any(|e| e.get("name").and_then(Value::as_str).is_some_and(is_rail_entity))
        });

    if let Some(ents) = bp.get_mut("entities").and_then(Value::as_array_mut) {
        for e in ents.iter_mut() {
            let Some(eo) = e.as_object_mut() else { continue };
            let name = eo
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let px = eo
                .get("position")
                .and_then(|p| p.get("x"))
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let py = eo
                .get("position")
                .and_then(|p| p.get("y"))
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let (nx, ny) = rot(px, py);
            let mut d = (eo.get("direction").and_then(Value::as_i64).unwrap_or(0) + step * q)
                .rem_euclid(modulus);
            if flip_x {
                d = (modulus - d).rem_euclid(modulus);
            }
            if flip_y {
                d = (modulus / 2 - d).rem_euclid(modulus);
            }
            if mirrored {
                if is_splitter_entity(&name) {
                    for k in ["input_priority", "output_priority"] {
                        if let Some(val) = eo.get(k).and_then(Value::as_str).map(ToOwned::to_owned) {
                            eo.insert(k.into(), json!(swap_lr(&val)));
                        }
                    }
                } else if name == "storage-tank" {
                    d = (d + step).rem_euclid(2 * step);
                } else if is_mirrorable_entity(&name)
                    || eo.get("mirror").and_then(Value::as_bool).unwrap_or(false)
                {
                    if eo.get("mirror").and_then(Value::as_bool).unwrap_or(false) {
                        eo.remove("mirror");
                    } else {
                        eo.insert("mirror".into(), json!(true));
                    }
                }
            }
            eo.insert("position".into(), json!({ "x": nx, "y": ny }));
            if d != 0 {
                eo.insert("direction".into(), json!(d));
            } else {
                eo.remove("direction");
            }
        }
    }

    if let Some(tiles) = bp.get_mut("tiles").and_then(Value::as_array_mut) {
        for t in tiles.iter_mut() {
            let Some(to) = t.as_object_mut() else { continue };
            let px = to
                .get("position")
                .and_then(|p| p.get("x"))
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let py = to
                .get("position")
                .and_then(|p| p.get("y"))
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let (nx, ny) = rot(px + 0.5, py + 0.5);
            to.insert(
                "position".into(),
                json!({
                    "x": (nx - 0.5 + 1e-6).floor() as i64,
                    "y": (ny - 0.5 + 1e-6).floor() as i64,
                }),
            );
        }
    }

    if q % 2 == 1
        && let Some(stg) = bp.get_mut("snap-to-grid").and_then(Value::as_object_mut)
    {
        let x = stg.get("x").cloned();
        let y = stg.get("y").cloned();
        if let (Some(xv), Some(yv)) = (x, y) {
            stg.insert("x".into(), yv);
            stg.insert("y".into(), xv);
        }
    }

    if offset == (0.0, 0.0) {
        let ents_slice = bp
            .get("entities")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let tiles_slice = bp
            .get("tiles")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if let Some(bb) = bounding_box(&ents_slice, &tiles_slice, sizes, v1) {
            let mut dx = -(bb.left.floor() as i64);
            let mut dy = -(bb.top.floor() as i64);
            if has_rails {
                dx -= dx.rem_euclid(2);
                dy -= dy.rem_euclid(2);
            }
            if let Some(ents) = bp.get_mut("entities").and_then(Value::as_array_mut) {
                for e in ents.iter_mut() {
                    if let Some(pos) = e.get_mut("position").and_then(Value::as_object_mut) {
                        if let Some(x) = pos.get("x").and_then(Value::as_f64) {
                            pos.insert("x".into(), json!(x + dx as f64));
                        }
                        if let Some(y) = pos.get("y").and_then(Value::as_f64) {
                            pos.insert("y".into(), json!(y + dy as f64));
                        }
                    }
                }
            }
            if let Some(tiles) = bp.get_mut("tiles").and_then(Value::as_array_mut) {
                for t in tiles.iter_mut() {
                    if let Some(pos) = t.get_mut("position").and_then(Value::as_object_mut) {
                        if let Some(x) = pos.get("x").and_then(Value::as_i64) {
                            pos.insert("x".into(), json!(x + dx));
                        }
                        if let Some(y) = pos.get("y").and_then(Value::as_i64) {
                            pos.insert("y".into(), json!(y + dy));
                        }
                    }
                }
            }
            if let Some(prg) = bp
                .get_mut("position-relative-to-grid")
                .and_then(Value::as_object_mut)
            {
                let px = prg.get("x").and_then(Value::as_f64).unwrap_or(0.0);
                let py = prg.get("y").and_then(Value::as_f64).unwrap_or(0.0);
                let (nx, ny) = rot(px, py);
                prg.insert("x".into(), json!(nx.round() as i64 + dx));
                prg.insert("y".into(), json!(ny.round() as i64 + dy));
            }
        }
    }

    Ok(out)
}

pub fn ascii_preview(
    obj: &Value,
    max_size: usize,
    sizes: Option<&HashMap<String, (i32, i32)>>,
) -> Result<String> {
    if kind_of(obj)? != "blueprint" {
        return Err(Error::Blueprint(
            "ascii preview only supports single blueprints".into(),
        ));
    }
    let bp = obj
        .get("blueprint")
        .and_then(Value::as_object)
        .ok_or_else(|| Error::Blueprint("missing blueprint body".into()))?;
    let v1 = is_v1(bp);
    let ents = bp
        .get("entities")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let tiles = bp
        .get("tiles")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let Some(bb) = bounding_box(ents, tiles, sizes, v1) else {
        return Ok("(empty)".into());
    };
    let left = bb.left.floor() as i64;
    let top = bb.top.floor() as i64;
    let w = (bb.right.ceil() as i64 - left).max(0) as usize;
    let h = (bb.bottom.ceil() as i64 - top).max(0) as usize;
    if w > max_size || h > max_size {
        return Ok(format!(
            "(blueprint too large for ascii preview: {w}x{h}, max {max_size})"
        ));
    }
    let mut grid = vec![vec!['.'; w]; h];
    for t in tiles {
        if let Some(pos) = t.get("position").and_then(Value::as_object) {
            let x = pos.get("x").and_then(Value::as_f64).unwrap_or(0.0) as i64 - left;
            let y = pos.get("y").and_then(Value::as_f64).unwrap_or(0.0) as i64 - top;
            if x >= 0 && (x as usize) < w && y >= 0 && (y as usize) < h {
                grid[y as usize][x as usize] = ',';
            }
        }
    }

    let pool: Vec<char> =
        "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789#$%&*+=?@"
            .chars()
            .collect();
    let mut pool_idx = 0usize;
    let mut symbols: Vec<(String, String)> = Vec::new();
    let mut sym_map: BTreeMap<String, char> = BTreeMap::new();
    let mut has_arrows = false;

    let mut sorted_ents: Vec<&Value> = ents.iter().collect();
    sorted_ents.sort_by_key(|e| {
        let n = e.get("name").and_then(Value::as_str).unwrap_or("");
        let (ew, eh) = entity_size(n, sizes);
        -(ew * eh)
    });

    for e in sorted_ents {
        let Some(name) = e.get("name").and_then(Value::as_str) else {
            continue;
        };
        let d = e.get("direction").and_then(Value::as_i64).unwrap_or(0);
        let arrow = if name.ends_with("transport-belt") || name.ends_with("inserter") {
            if v1 {
                match d {
                    0 => Some('^'),
                    2 => Some('>'),
                    4 => Some('v'),
                    6 => Some('<'),
                    _ => None,
                }
            } else {
                match d {
                    0 => Some('^'),
                    4 => Some('>'),
                    8 => Some('v'),
                    12 => Some('<'),
                    _ => None,
                }
            }
        } else {
            None
        };
        let sym = if let Some(ch) = arrow {
            if !has_arrows {
                has_arrows = true;
                symbols.push(("belt/inserter facing".into(), "^>v<".into()));
            }
            ch
        } else if let Some(&ch) = sym_map.get(name) {
            ch
        } else {
            let ch = pool.get(pool_idx).copied().unwrap_or('?');
            pool_idx += 1;
            sym_map.insert(name.to_owned(), ch);
            symbols.push((name.to_owned(), ch.to_string()));
            ch
        };

        let (mut ew, mut eh) = entity_size(name, sizes);
        if (v1 && (d == 2 || d == 6)) || (!v1 && (d == 4 || d == 12)) {
            std::mem::swap(&mut ew, &mut eh);
        }
        let px = e
            .get("position")
            .and_then(|p| p.get("x"))
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let py = e
            .get("position")
            .and_then(|p| p.get("y"))
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let x0 = (px - (ew as f64) / 2.0 + 1e-6).floor() as i64 - left;
        let y0 = (py - (eh as f64) / 2.0 + 1e-6).floor() as i64 - top;
        for yy in y0..(y0 + eh as i64) {
            for xx in x0..(x0 + ew as i64) {
                if xx >= 0 && (xx as usize) < w && yy >= 0 && (yy as usize) < h {
                    grid[yy as usize][xx as usize] = sym;
                }
            }
        }
    }

    let mut lines = Vec::with_capacity(h + symbols.len() + 2);
    lines.push(format!(
        "origin(top-left) = ({left},{top}), size {w}x{h}; '.' empty, ',' tile"
    ));
    for row in grid {
        lines.push(row.into_iter().collect());
    }
    lines.push("legend:".into());
    for (n, s) in symbols {
        lines.push(format!("  {s} = {n}"));
    }
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_create_encode_decode_summarize() {
        let ents = vec![
            json!({"name": "assembling-machine-2", "x": 0, "y": 0, "recipe": "iron-gear-wheel"}),
            json!({"name": "fast-inserter", "x": 3, "y": 1, "direction": "east"}),
            json!({"name": "transport-belt", "x": 4, "y": 1, "direction": "north"}),
        ];
        let bp = create_blueprint(
            &ents,
            CreateBlueprintOpts {
                label: Some("Gear cell"),
                position_mode: "tile",
                ..Default::default()
            },
        )
        .unwrap();
        let encoded = encode(&bp).unwrap();
        assert!(encoded.starts_with('0'));
        let decoded = decode(&encoded).unwrap();
        let sum = summarize(&decoded, 6, None).unwrap();
        assert_eq!(sum["entity_count"], 3);
        assert_eq!(sum["size"]["width"], 5);
        assert_eq!(sum["size"]["height"], 3);
        let ascii = ascii_preview(&decoded, 120, None).unwrap();
        assert!(ascii.contains("AAA>^"));
    }

    #[test]
    fn overlap_detection_rejects_collision() {
        let ents = vec![
            json!({"name": "assembling-machine-1", "x": 0, "y": 0}),
            json!({"name": "inserter", "x": 1, "y": 1}),
        ];
        let err = create_blueprint(
            &ents,
            CreateBlueprintOpts {
                position_mode: "tile",
                ..Default::default()
            },
        )
        .unwrap_err();
        assert!(err.to_string().contains("overlaps"));
    }

    #[test]
    fn transform_rotates_and_mirrors_splitter_and_tank() {
        let ents = vec![
            json!({"name": "splitter", "x": 0, "y": 0, "direction": "north", "input_priority": "left", "output_priority": "right"}),
            json!({"name": "storage-tank", "x": 2, "y": 0, "direction": "north"}),
            json!({"name": "chemical-plant", "x": 5, "y": 0, "direction": "north"}),
        ];
        let bp = create_blueprint(
            &ents,
            CreateBlueprintOpts {
                position_mode: "tile",
                ..Default::default()
            },
        )
        .unwrap();
        let flipped = transform(&bp, 0, true, false, (0.0, 0.0), None).unwrap();
        let out_ents = flipped["blueprint"]["entities"].as_array().unwrap();
        assert_eq!(out_ents[0]["input_priority"], "right");
        assert_eq!(out_ents[0]["output_priority"], "left");
        assert_eq!(out_ents[1]["direction"], 4);
        assert_eq!(out_ents[2]["mirror"], true);
    }

    #[test]
    fn summarize_2x_multi_count_items() {
        let obj = json!({
            "blueprint": {
                "item": "blueprint",
                "version": DEFAULT_VERSION,
                "entities": [{
                    "entity_number": 1,
                    "name": "assembling-machine-3",
                    "position": {"x": 0.5, "y": 0.5},
                    "items": [{
                        "id": {"name": "speed-module-3", "quality": "legendary"},
                        "items": {"in_inventory": [{"inventory": 4, "stack": 0, "count": 4}]}
                    }]
                }]
            }
        });
        let sum = summarize(&obj, 6, None).unwrap();
        assert_eq!(sum["bill_of_materials_approx"]["speed-module-3@legendary"], 4);
    }

    #[test]
    fn version_packing_and_diagonal_guard() {
        assert_eq!(version_to_int("2.1.28").unwrap(), 562954250223616);
        let err = create_blueprint(
            &[json!({ "name": "assembling-machine-2", "x": 0, "y": 0, "direction": 2 })],
            CreateBlueprintOpts::default(),
        )
        .unwrap_err();
        assert!(err.to_string().contains("diagonal direction"));
    }

    #[test]
    fn create_blueprint_preserves_train_stop_and_wagon_fields() {
        let ents = vec![
            json!({
                "name": "train-stop",
                "x": 2.0,
                "y": 2.0,
                "direction": "east",
                "station_name": "Iron Ore Load",
                "trains_limit": 2,
                "priority": 75
            }),
            json!({
                "name": "cargo-wagon",
                "x": 8.0,
                "y": 0.0,
                "direction": "east",
                "wagon_filters": [{ "slot": 1, "item": "iron-ore" }]
            }),
        ];
        let bp = create_blueprint(&ents, CreateBlueprintOpts::default()).unwrap();
        let out_ents = bp["blueprint"]["entities"].as_array().unwrap();
        assert_eq!(out_ents[0]["station"], "Iron Ore Load");
        assert_eq!(out_ents[0]["manual_trains_limit"], 2);
        assert_eq!(out_ents[0]["priority"], 75);
        assert_eq!(out_ents[1]["inventory"]["filters"][0]["index"], 1);
        assert_eq!(out_ents[1]["inventory"]["filters"][0]["name"], "iron-ore");
    }
}
