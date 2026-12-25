//! Sandboxed Fair-Play Code Mode (`code_mode`): execute a short multi-step Rhai script
//! that orchestrates Factorio MCP SDK calls in a single LLM turn.
//!
//! Strictly sandboxed & fair-play:
//! - Runs inside a pure-Rust Rhai VM with zero filesystem, OS, network, or raw Factorio `game` access.
//! - Every SDK function routes through `FactorioService::call_tool`, inheriting fog-of-war,
//!   real inventory consumption, reach limits, `--read-only`, in-game FX, and Rune GUI livestream updates.
//! - Hard limits: 50,000 script operations, 32 SDK calls per script, 60s timeout, no nested `code_mode`.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::Local;
use rhai::{Dynamic, Engine, EvalAltResult, Map as RhaiMap, Scope};
use serde_json::{Map, Value, json};

use crate::error::{Error, Result};
use crate::stream_feed::{self, StreamEvent, StreamPhase};
use crate::tools::{FactorioService, ToolCategory, ToolOutput, ToolSpec};

const MAX_SDK_CALLS: usize = 64;
const MAX_SCRIPT_OPS: u64 = 200_000;
const SCRIPT_TIMEOUT_SECS: u64 = 120;

pub fn specs() -> Vec<ToolSpec> {
    vec![ToolSpec {
        name: "code_mode",
        title: "PREFERRED: Batch Multi-Step Fair-Play Script (Rhai SDK)",
        category: ToolCategory::Build,
        description: "PREFERRED PRIMARY EXECUTION TOOL — ALWAYS use `code_mode` whenever a task needs 2 or more steps \
                      (survey -> craft -> walk -> build -> sweep/refuel) instead of calling single-step tools one per LLM turn! \
                      Runs a sandboxed Rhai script (up to 64 SDK calls, 120s timeout) obeying fog-of-war, real inventory, reach, and --read-only.\n\
                      Available SDK functions:\n\
                      - `snapshot()` (1-tick executive decision briefing), `find_build_site(opts)`, `craft_plan(item, count)`\n\
                      - High-level Planners & Root-Cause Diagnostics: `plan_belt_route(opts)`, `plan_pipe_route(opts)`, `plan_pole_route(opts)`, `plan_mining_outpost(opts)`, `scan_area_obstacles(opts)`, `check_bot_coverage(opts)`, `get_ghost_progress(order_id | opts)`, `diagnose_product(item)`, `diagnose_stalled_machines(opts)`, `trace_item_flow(item)` / `trace_item_flow(item, opts)`, `audit_belt_network(opts)`, `scan_belt_lines(opts)`, `audit_pipe_network(opts)`, `audit_pollution(opts)`, `inspect_rail_network(opts)`\n\
                      - `status()`, `players()`, `surfaces()`, `health()`, `health_area(x, y, r)`\n\
                      - `render_map(x, y, r)`, `find_entities(opts)`, `verify_entities(expected)` / `verify_entities_opts(expected, opts)`, `find_resources(opts)`, `inspect(unit_number)`\n\
                      - `production(opts)`, `power()`, `logistics()`, `recipe(name)`, `recipes(name_list)`\n\
                      - `place(name, x, y)`, `place_opts(name, x, y, opts)`, `place_batch(entities)` (inserter direction = PICKUP side!)\n\
                      - AI Engineer Companion: `ai_spawn(opts)`, `ai_status()`, `ai_hud(text)` / `ai_hud(state, text)`, `ai_walk_to(x, y)`, `ai_walk_async(x, y)`, `ai_mine(x, y, count)`, `ai_mine_async(x, y, count)`, `ai_craft(recipe, count)`, `ai_craft_async(recipe, count)`, `ai_wait(timeout_secs)` / `ai_wait_for(until, timeout_secs)` / `ai_verify(items, timeout_secs)` / `ai_verify_entities(unit_numbers, timeout_secs)` / `ai_wait_events(events, timeout_secs)`, `ai_cancel()`, `ai_place(name, x, y)`, `ai_place_opts(name, x, y, opts)`, `ai_place_batch(entities)`, `ai_rotate(unit_number)` / `ai_rotate(unit_number, opts)` / `ai_rotate_at(x, y, opts)`, `ai_configure(unit_number, opts)` / `ai_configure_at(x, y, opts)` (bar/recipe/filters/splitter/circuit_condition!), `ai_wire(from_unit, to_unit, wire)` / `ai_wire_opts(opts)`, `ai_repair(unit_number)` / `ai_repair(unit_number, opts)` / `ai_repair_area(radius)` / `ai_repair_area(radius, opts)`, `ai_transfer(unit_number, opts)`, `ai_sweep(radius, opts)`, `ai_fetch_items(items_map)` / `ai_fetch_blueprint(bp_str)`, `ai_personal_logistics()` / `ai_personal_logistics(opts)`, `ai_maintenance_sweep(radius)`, `ai_equip(opts)`, `ai_use_item(item)` / `ai_use_item(item, x, y)` / `ai_use_item(opts)`, `ai_shoot()` / `ai_shoot(opts)`, `ai_clear_area(opts)`, `ai_order_deconstruct(opts)`, `ai_order_upgrade(opts)`, `ai_build_blueprint(opts)`, `ai_pickup(x, y)`, `ai_research(tech)`, `ai_place_ghosts(bp_str, x, y)`\n\
                      - `blueprint_create(entities, label)`, `blueprint_bom(bp_string)`\n\
                      - `helmod_list()`, `helmod_get(model_id)`\n\
                      - `prepare_mp_rejoin()` (temporarily detach runtime `/sc` hooks on headless MP servers so spectator/rendering clients can rejoin without `script-event-mismatch`)\n\
                      - `tool(tool_name, args_map)` / `tool(tool_name)` (invoke any registered fair-play MCP tool)\n\
                      - `say(text)` (updates GUI Livestream Stage + AI overhead HUD), `log(val)`, `sleep_ms(ms)`\n\
                      Copy-paste Rhai pattern (note map literals start with `#`): \
                      `say(\"收板并扩建石炉\"); ai_sweep(24, #{ take_all: true, refuel: #{ item: \"coal\", min_fuel: 5, put_each: 10 } }); ai_craft_async(\"stone-furnace\", 2); let st = find_build_site(#{ mode: \"mining_drill\", resource: \"iron-ore\", count: 2 }); ai_walk_async(st.sites[0].x, st.sites[0].y); ai_wait(20); st`.",
        input_schema: json!({
            "type": "object",
            "required": ["script"],
            "properties": {
                "script": {
                    "type": "string",
                    "description": "Rhai script source. The final expression is returned as `result`."
                },
                "title": {
                    "type": "string",
                    "description": "Optional short Chinese/English label shown on the livestream stage and AI Engineer overhead HUD."
                },
                "hud": {
                    "type": "string",
                    "description": "Optional short caption for the AI Engineer's overhead HUD (defaults to `title`)."
                }
            }
        }),
        write: false,
        read_only_hint: false,
        destructive_hint: false,
        example_args: r#"{"title":"检查玩家位置与背包","script":"let ps = players();\nif ps.len() > 0 {\n  let me = ps[0];\n  say(\"正在查看玩家位置与周边状态...\");\n  #{ player: me.name, pos: me.position, items: me.inventory }\n} else {\n  #{ players: 0 }\n}"}"#,
    }]
}

fn json_to_dyn(v: &Value) -> Dynamic {
    rhai::serde::to_dynamic(v).unwrap_or(Dynamic::UNIT)
}

fn dyn_to_json(d: &Dynamic) -> Value {
    rhai::serde::from_dynamic(d).unwrap_or_else(|_| Value::String(d.to_string()))
}

fn rhai_err(msg: impl Into<String>) -> Box<EvalAltResult> {
    Box::new(EvalAltResult::ErrorRuntime(msg.into().into(), rhai::Position::NONE))
}

pub async fn dispatch(svc: &FactorioService, name: &str, args: Map<String, Value>) -> Result<ToolOutput> {
    if name != "code_mode" {
        return Err(Error::Tool(format!("unknown code_mode tool '{name}'")));
    }
    let script = args
        .get("script")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| Error::Tool("script must be a non-empty string".into()))?
        .to_owned();

    let hud_label = args
        .get("hud")
        .and_then(Value::as_str)
        .or_else(|| args.get("title").and_then(Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    // Show "running script" icon + caption on the AI Engineer's overhead HUD while code_mode executes
    svc.sync_agent_hud(Some("script"), hud_label.as_deref(), Some(SCRIPT_TIMEOUT_SECS as f64))
        .await;

    let svc_clone = Arc::new(svc.clone_for_script());
    let handle = tokio::runtime::Handle::current();
    let logs: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let trace: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let call_count = Arc::new(AtomicUsize::new(0));

    let logs_r = logs.clone();
    let trace_r = trace.clone();
    let calls_r = call_count.clone();

    let run = tokio::task::spawn_blocking(move || -> std::result::Result<Value, String> {
        let mut engine = Engine::new();
        engine.set_max_operations(MAX_SCRIPT_OPS);
        engine.set_max_call_levels(24);
        engine.set_max_expr_depths(32, 32);
        engine.set_max_string_size(512 * 1024);
        engine.set_max_array_size(8192);
        engine.set_max_map_size(4096);

        let invoke = {
            let svc = svc_clone.clone();
            let h = handle.clone();
            let tr = trace_r.clone();
            let cc = calls_r.clone();
            move |tool: &str, args_val: Value| -> std::result::Result<Dynamic, Box<EvalAltResult>> {
                if tool == "code_mode" {
                    return Err(rhai_err("nested code_mode calls are not allowed"));
                }
                let n = cc.fetch_add(1, Ordering::Relaxed) + 1;
                if n > MAX_SDK_CALLS {
                    return Err(rhai_err(format!(
                        "exceeded max SDK calls per script ({MAX_SDK_CALLS})"
                    )));
                }
                let res = h.block_on(svc.call_tool("code-mode", tool, args_val));
                match res {
                    Ok(ToolOutput::Json(v)) => {
                        if let Ok(mut t) = tr.lock() {
                            t.push(json!({ "step": n, "tool": tool, "ok": true }));
                        }
                        Ok(json_to_dyn(&v))
                    }
                    Ok(ToolOutput::Text(s)) => {
                        if let Ok(mut t) = tr.lock() {
                            t.push(json!({ "step": n, "tool": tool, "ok": true }));
                        }
                        Ok(Dynamic::from(s))
                    }
                    Ok(ToolOutput::PngImage(bytes, meta)) => {
                        if let Ok(mut t) = tr.lock() {
                            t.push(json!({ "step": n, "tool": tool, "ok": true }));
                        }
                        let mut out = meta.unwrap_or_else(|| json!({}));
                        if let Some(obj) = out.as_object_mut() {
                            obj.insert("png_bytes".into(), json!(bytes.len()));
                        }
                        Ok(json_to_dyn(&out))
                    }
                    Err(e) => {
                        if let Ok(mut t) = tr.lock() {
                            t.push(json!({ "step": n, "tool": tool, "ok": false, "error": e.to_string() }));
                        }
                        Err(rhai_err(format!("SDK call `{tool}` failed: {e}")))
                    }
                }
            }
        };

        // Generic `tool(name, args_map)` / `tool(name)` (note: `call` is a Rhai built-in keyword)
        {
            let inv = invoke.clone();
            engine.register_fn("tool", move |tool_name: &str, map: RhaiMap| -> std::result::Result<Dynamic, Box<EvalAltResult>> {
                inv(tool_name, dyn_to_json(&Dynamic::from_map(map)))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("tool", move |tool_name: &str| -> std::result::Result<Dynamic, Box<EvalAltResult>> {
                inv(tool_name, json!({}))
            });
        }

        // Ergonomic read shortcuts
        for (fn_name, tool_name) in [
            ("snapshot", "factory_snapshot"),
            ("status", "factorio_status"),
            ("players", "list_players"),
            ("surfaces", "list_surfaces"),
            ("health", "factory_health_check"),
            ("power", "power_networks"),
            ("logistics", "logistic_networks"),
            ("helmod_list", "helmod_list_models"),
        ] {
            let inv = invoke.clone();
            let t = tool_name;
            engine.register_fn(fn_name, move || -> std::result::Result<Dynamic, Box<EvalAltResult>> {
                inv(t, json!({}))
            });
        }

        {
            let inv = invoke.clone();
            engine.register_fn("health_area", move |x: f64, y: f64, r: f64| {
                inv("factory_health_check", json!({ "position": { "x": x, "y": y }, "radius": r }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("health_area", move |x: i64, y: i64, r: i64| {
                inv("factory_health_check", json!({ "position": { "x": x, "y": y }, "radius": r }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("render_map", move |x: f64, y: f64, r: f64| {
                inv("render_map", json!({ "position": { "x": x, "y": y }, "radius": r }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("render_map", move |x: i64, y: i64, r: i64| {
                inv("render_map", json!({ "position": { "x": x, "y": y }, "radius": r }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("find_entities", move |opts: RhaiMap| {
                inv("find_entities", dyn_to_json(&Dynamic::from_map(opts)))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("verify_entities", move |expected: rhai::Array| {
                let arr: Vec<Value> = expected.iter().map(dyn_to_json).collect();
                inv("verify_entities", json!({ "expected": arr }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("verify_entities_opts", move |expected: rhai::Array, opts: RhaiMap| {
                let arr: Vec<Value> = expected.iter().map(dyn_to_json).collect();
                let mut m = match dyn_to_json(&Dynamic::from_map(opts)) {
                    Value::Object(o) => o,
                    _ => Map::new(),
                };
                m.insert("expected".into(), Value::Array(arr));
                inv("verify_entities", Value::Object(m))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("find_resources", move |opts: RhaiMap| {
                inv("find_resources", dyn_to_json(&Dynamic::from_map(opts)))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("find_resources", move || inv("find_resources", json!({})));
        }
        {
            let inv = invoke.clone();
            engine.register_fn("inspect", move |unit_number: i64| {
                inv("inspect_entity", json!({ "unit_number": unit_number }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("production", move |opts: RhaiMap| {
                inv("production_stats", dyn_to_json(&Dynamic::from_map(opts)))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("production", move || inv("production_stats", json!({})));
        }
        {
            let inv = invoke.clone();
            engine.register_fn("recipe", move |rname: &str| {
                inv("recipe_info", json!({ "recipe": rname }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("recipes", move |names: rhai::Array| {
                let arr: Vec<Value> = names.iter().map(dyn_to_json).collect();
                inv("recipe_info", json!({ "recipes": arr }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("find_build_site", move |opts: RhaiMap| {
                inv("find_build_site", dyn_to_json(&Dynamic::from_map(opts)))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("craft_plan", move |item: &str, count: i64| {
                inv("craft_plan", json!({ "item": item, "count": count }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("craft_plan", move |item: &str| {
                inv("craft_plan", json!({ "item": item, "count": 1 }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("helmod_get", move |model_id: &str| {
                inv("helmod_get_model", json!({ "model_id": model_id }))
            });
        }

        // Fair-play backpack placement shortcuts
        {
            let inv = invoke.clone();
            engine.register_fn("place", move |ename: &str, x: f64, y: f64| {
                inv("place_from_inventory", json!({ "name": ename, "x": x, "y": y }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("place", move |ename: &str, x: i64, y: i64| {
                inv("place_from_inventory", json!({ "name": ename, "x": x, "y": y }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("place_opts", move |ename: &str, x: f64, y: f64, opts: RhaiMap| {
                let mut m = match dyn_to_json(&Dynamic::from_map(opts)) {
                    Value::Object(o) => o,
                    _ => Map::new(),
                };
                m.insert("name".into(), json!(ename));
                m.insert("x".into(), json!(x));
                m.insert("y".into(), json!(y));
                inv("place_from_inventory", Value::Object(m))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("place_opts", move |ename: &str, x: i64, y: i64, opts: RhaiMap| {
                let mut m = match dyn_to_json(&Dynamic::from_map(opts)) {
                    Value::Object(o) => o,
                    _ => Map::new(),
                };
                m.insert("name".into(), json!(ename));
                m.insert("x".into(), json!(x));
                m.insert("y".into(), json!(y));
                inv("place_from_inventory", Value::Object(m))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("place_batch", move |entities: rhai::Array| {
                let arr: Vec<Value> = entities.iter().map(dyn_to_json).collect();
                inv("place_from_inventory", json!({ "entities": arr }))
            });
        }

        // AI Engineer Companion shortcuts
        {
            let inv = invoke.clone();
            engine.register_fn("ai_spawn", move || inv("ai_spawn", json!({})));
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_spawn", move |opts: RhaiMap| {
                inv("ai_spawn", dyn_to_json(&Dynamic::from_map(opts)))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_status", move || inv("ai_status", json!({})));
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_hud", move |text: &str| {
                inv("ai_hud", json!({ "state": "script", "text": text }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_hud", move |state: &str, text: &str| {
                inv("ai_hud", json!({ "state": state, "text": text }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_walk_to", move |x: f64, y: f64| {
                inv("ai_walk_to", json!({ "x": x, "y": y }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_walk_to", move |x: i64, y: i64| {
                inv("ai_walk_to", json!({ "x": x, "y": y }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_mine", move |x: f64, y: f64, count: i64| {
                inv("ai_mine", json!({ "x": x, "y": y, "count": count }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_mine", move |x: i64, y: i64, count: i64| {
                inv("ai_mine", json!({ "x": x, "y": y, "count": count }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_craft", move |recipe: &str, count: i64| {
                inv("ai_craft", json!({ "recipe": recipe, "count": count }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_walk_async", move |x: f64, y: f64| {
                inv("ai_walk_to", json!({ "x": x, "y": y, "wait": false }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_walk_async", move |x: i64, y: i64| {
                inv("ai_walk_to", json!({ "x": x, "y": y, "wait": false }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_mine_async", move |x: f64, y: f64, count: i64| {
                inv("ai_mine", json!({ "x": x, "y": y, "count": count, "wait": false }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_mine_async", move |x: i64, y: i64, count: i64| {
                inv("ai_mine", json!({ "x": x, "y": y, "count": count, "wait": false }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_craft_async", move |recipe: &str, count: i64| {
                inv("ai_craft", json!({ "recipe": recipe, "count": count, "wait": false }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_wait", move |timeout_secs: f64| {
                inv("ai_wait", json!({ "timeout_secs": timeout_secs }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_wait", move |timeout_secs: i64| {
                inv("ai_wait", json!({ "timeout_secs": timeout_secs }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_wait_for", move |until: rhai::Array, timeout_secs: i64| {
                let arr: Vec<Value> = until.iter().map(dyn_to_json).collect();
                inv("ai_wait", json!({ "until": arr, "timeout_secs": timeout_secs }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_verify", move |items: rhai::Array, timeout_secs: i64| {
                let arr: Vec<Value> = items.iter().map(dyn_to_json).collect();
                inv("ai_wait", json!({ "watch_items": arr, "timeout_secs": timeout_secs }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_verify_entities", move |units: rhai::Array, timeout_secs: i64| {
                let arr: Vec<Value> = units.iter().map(dyn_to_json).collect();
                inv("ai_wait", json!({ "watch_entities": arr, "timeout_secs": timeout_secs }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_wait_events", move |events: rhai::Array, timeout_secs: i64| {
                let arr: Vec<Value> = events.iter().map(dyn_to_json).collect();
                inv("ai_wait", json!({ "until_events": arr, "timeout_secs": timeout_secs }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("plan_belt_route", move |opts: RhaiMap| {
                inv("plan_belt_route", dyn_to_json(&Dynamic::from_map(opts)))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("plan_pipe_route", move |opts: RhaiMap| {
                inv("plan_pipe_route", dyn_to_json(&Dynamic::from_map(opts)))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("plan_pole_route", move |opts: RhaiMap| {
                inv("plan_pole_route", dyn_to_json(&Dynamic::from_map(opts)))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("plan_mining_outpost", move |opts: RhaiMap| {
                inv("plan_mining_outpost", dyn_to_json(&Dynamic::from_map(opts)))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("diagnose_product", move |item: &str| {
                inv("diagnose_product", json!({ "item": item }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_order_deconstruct", move |opts: RhaiMap| {
                inv("ai_order_deconstruct", dyn_to_json(&Dynamic::from_map(opts)))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_order_upgrade", move |opts: RhaiMap| {
                inv("ai_order_upgrade", dyn_to_json(&Dynamic::from_map(opts)))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_build_blueprint", move |opts: RhaiMap| {
                inv("ai_build_blueprint", dyn_to_json(&Dynamic::from_map(opts)))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_wire", move |from_unit: i64, to_unit: i64, wire: &str| {
                inv("ai_wire", json!({ "from_unit": from_unit, "to_unit": to_unit, "wire": wire }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_wire_opts", move |opts: RhaiMap| {
                inv("ai_wire", dyn_to_json(&Dynamic::from_map(opts)))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_fetch_items", move |items: RhaiMap| {
                inv("ai_fetch_items", json!({ "items": dyn_to_json(&Dynamic::from_map(items)) }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_fetch_blueprint", move |bp_str: &str| {
                inv("ai_fetch_items", json!({ "blueprint_string": bp_str }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_personal_logistics", move || {
                inv("ai_personal_logistics", json!({ "action": "get" }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_personal_logistics", move |opts: RhaiMap| {
                inv("ai_personal_logistics", dyn_to_json(&Dynamic::from_map(opts)))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_maintenance_sweep", move |radius: i64| {
                inv("ai_maintenance_sweep", json!({ "radius": radius }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_maintenance_sweep", move || {
                inv("ai_maintenance_sweep", json!({}))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_cancel", move || inv("ai_cancel", json!({})));
        }
        {
            let inv = invoke.clone();
            engine.register_fn("prepare_mp_rejoin", move || {
                inv("prepare_mp_rejoin", json!({}))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_place", move |ename: &str, x: f64, y: f64| {
                inv("ai_place", json!({ "name": ename, "x": x, "y": y }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_place", move |ename: &str, x: i64, y: i64| {
                inv("ai_place", json!({ "name": ename, "x": x, "y": y }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_place_opts", move |ename: &str, x: f64, y: f64, opts: RhaiMap| {
                let mut m = match dyn_to_json(&Dynamic::from_map(opts)) {
                    Value::Object(o) => o,
                    _ => Map::new(),
                };
                m.insert("name".into(), json!(ename));
                m.insert("x".into(), json!(x));
                m.insert("y".into(), json!(y));
                inv("ai_place", Value::Object(m))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_place_opts", move |ename: &str, x: i64, y: i64, opts: RhaiMap| {
                let mut m = match dyn_to_json(&Dynamic::from_map(opts)) {
                    Value::Object(o) => o,
                    _ => Map::new(),
                };
                m.insert("name".into(), json!(ename));
                m.insert("x".into(), json!(x));
                m.insert("y".into(), json!(y));
                inv("ai_place", Value::Object(m))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_place_batch", move |entities: rhai::Array| {
                let arr: Vec<Value> = entities.iter().map(dyn_to_json).collect();
                inv("ai_place", json!({ "entities": arr }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_rotate", move |unit_number: i64| {
                inv("ai_rotate", json!({ "unit_number": unit_number }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_rotate", move |unit_number: i64, opts: RhaiMap| {
                let mut m = match dyn_to_json(&Dynamic::from_map(opts)) {
                    Value::Object(o) => o,
                    _ => Map::new(),
                };
                m.insert("unit_number".into(), json!(unit_number));
                inv("ai_rotate", Value::Object(m))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_rotate_at", move |x: f64, y: f64, opts: RhaiMap| {
                let mut m = match dyn_to_json(&Dynamic::from_map(opts)) {
                    Value::Object(o) => o,
                    _ => Map::new(),
                };
                m.insert("x".into(), json!(x));
                m.insert("y".into(), json!(y));
                inv("ai_rotate", Value::Object(m))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_rotate_at", move |x: i64, y: i64, opts: RhaiMap| {
                let mut m = match dyn_to_json(&Dynamic::from_map(opts)) {
                    Value::Object(o) => o,
                    _ => Map::new(),
                };
                m.insert("x".into(), json!(x));
                m.insert("y".into(), json!(y));
                inv("ai_rotate", Value::Object(m))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_configure", move |unit_number: i64, opts: RhaiMap| {
                let mut m = match dyn_to_json(&Dynamic::from_map(opts)) {
                    Value::Object(o) => o,
                    _ => Map::new(),
                };
                m.insert("unit_number".into(), json!(unit_number));
                inv("ai_configure", Value::Object(m))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_configure_at", move |x: f64, y: f64, opts: RhaiMap| {
                let mut m = match dyn_to_json(&Dynamic::from_map(opts)) {
                    Value::Object(o) => o,
                    _ => Map::new(),
                };
                m.insert("x".into(), json!(x));
                m.insert("y".into(), json!(y));
                inv("ai_configure", Value::Object(m))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_configure_at", move |x: i64, y: i64, opts: RhaiMap| {
                let mut m = match dyn_to_json(&Dynamic::from_map(opts)) {
                    Value::Object(o) => o,
                    _ => Map::new(),
                };
                m.insert("x".into(), json!(x));
                m.insert("y".into(), json!(y));
                inv("ai_configure", Value::Object(m))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_repair", move |unit_number: i64| {
                inv("ai_repair", json!({ "unit_number": unit_number }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_repair", move |unit_number: i64, opts: RhaiMap| {
                let mut m = match dyn_to_json(&Dynamic::from_map(opts)) {
                    Value::Object(o) => o,
                    _ => Map::new(),
                };
                m.insert("unit_number".into(), json!(unit_number));
                inv("ai_repair", Value::Object(m))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_repair_area", move |radius: f64| {
                inv("ai_repair", json!({ "radius": radius }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_repair_area", move |radius: i64| {
                inv("ai_repair", json!({ "radius": radius }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_repair_area", move |radius: f64, opts: RhaiMap| {
                let mut m = match dyn_to_json(&Dynamic::from_map(opts)) {
                    Value::Object(o) => o,
                    _ => Map::new(),
                };
                m.insert("radius".into(), json!(radius));
                inv("ai_repair", Value::Object(m))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_repair_area", move |radius: i64, opts: RhaiMap| {
                let mut m = match dyn_to_json(&Dynamic::from_map(opts)) {
                    Value::Object(o) => o,
                    _ => Map::new(),
                };
                m.insert("radius".into(), json!(radius));
                inv("ai_repair", Value::Object(m))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_transfer", move |unit_number: i64, opts: RhaiMap| {
                let mut m = match dyn_to_json(&Dynamic::from_map(opts)) {
                    Value::Object(o) => o,
                    _ => Map::new(),
                };
                m.insert("unit_number".into(), json!(unit_number));
                inv("ai_transfer", Value::Object(m))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_sweep", move |radius: f64, opts: RhaiMap| {
                let mut m = match dyn_to_json(&Dynamic::from_map(opts)) {
                    Value::Object(o) => o,
                    _ => Map::new(),
                };
                m.insert("radius".into(), json!(radius));
                inv("ai_transfer", Value::Object(m))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_sweep", move |radius: i64, opts: RhaiMap| {
                let mut m = match dyn_to_json(&Dynamic::from_map(opts)) {
                    Value::Object(o) => o,
                    _ => Map::new(),
                };
                m.insert("radius".into(), json!(radius));
                inv("ai_transfer", Value::Object(m))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_pickup", move |x: f64, y: f64| {
                inv("ai_pickup", json!({ "x": x, "y": y }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_pickup", move |x: i64, y: i64| {
                inv("ai_pickup", json!({ "x": x, "y": y }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_research", move |tech: &str| {
                inv("ai_research", json!({ "technology": tech, "op": "start" }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_research_opts", move |opts: RhaiMap| {
                inv("ai_research", dyn_to_json(&Dynamic::from_map(opts)))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_place_ghosts", move |bp_str: &str, x: f64, y: f64| {
                inv("ai_place_ghosts", json!({ "blueprint_string": bp_str, "x": x, "y": y }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_place_ghosts", move |bp_str: &str, x: i64, y: i64| {
                inv("ai_place_ghosts", json!({ "blueprint_string": bp_str, "x": x, "y": y }))
            });
        }

        // Blueprint shortcuts (still strictly exchange-string output!)
        {
            let inv = invoke.clone();
            engine.register_fn("blueprint_create", move |entities: rhai::Array, label: &str| {
                let arr: Vec<Value> = entities.iter().map(dyn_to_json).collect();
                inv("blueprint_create", json!({ "entities": arr, "label": label }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("blueprint_bom", move |bp_string: &str| {
                inv("blueprint_bom_compare", json!({ "blueprint_string": bp_string }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("blueprint_catalog", move || inv("blueprint_catalog", json!({})));
        }
        {
            let inv = invoke.clone();
            engine.register_fn("blueprint_catalog", move |category: &str| {
                inv("blueprint_catalog", json!({ "category": category }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("blueprint_instantiate", move |id: &str, x: f64, y: f64| {
                inv("blueprint_instantiate", json!({ "id": id, "x": x, "y": y }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("blueprint_instantiate", move |id: &str, x: i64, y: i64| {
                inv("blueprint_instantiate", json!({ "id": id, "x": x, "y": y }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("blueprint_instantiate_opts", move |id: &str, opts: RhaiMap| {
                let mut m = match dyn_to_json(&Dynamic::from_map(opts)) {
                    Value::Object(o) => o,
                    _ => Map::new(),
                };
                m.insert("id".into(), json!(id));
                inv("blueprint_instantiate", Value::Object(m))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("audit_belt_network", move || inv("audit_belt_network", json!({})));
        }
        {
            let inv = invoke.clone();
            engine.register_fn("audit_belt_network", move |opts: RhaiMap| {
                inv("audit_belt_network", dyn_to_json(&Dynamic::from_map(opts)))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("scan_belt_lines", move || inv("scan_belt_lines", json!({})));
        }
        {
            let inv = invoke.clone();
            engine.register_fn("scan_belt_lines", move |opts: RhaiMap| {
                inv("scan_belt_lines", dyn_to_json(&Dynamic::from_map(opts)))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("audit_pipe_network", move || inv("audit_pipe_network", json!({})));
        }
        {
            let inv = invoke.clone();
            engine.register_fn("audit_pipe_network", move |opts: RhaiMap| {
                inv("audit_pipe_network", dyn_to_json(&Dynamic::from_map(opts)))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("diagnose_stalled_machines", move || {
                inv("diagnose_stalled_machines", json!({}))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("diagnose_stalled_machines", move |opts: RhaiMap| {
                inv("diagnose_stalled_machines", dyn_to_json(&Dynamic::from_map(opts)))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("audit_pollution", move || inv("audit_pollution", json!({})));
        }
        {
            let inv = invoke.clone();
            engine.register_fn("audit_pollution", move |opts: RhaiMap| {
                inv("audit_pollution", dyn_to_json(&Dynamic::from_map(opts)))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("render_map", move |opts: RhaiMap| {
                inv("render_map", dyn_to_json(&Dynamic::from_map(opts)))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("inspect_rail_network", move || inv("inspect_rail_network", json!({})));
        }
        {
            let inv = invoke.clone();
            engine.register_fn("inspect_rail_network", move |opts: RhaiMap| {
                inv("inspect_rail_network", dyn_to_json(&Dynamic::from_map(opts)))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("trace_item_flow", move |item: &str| {
                inv("trace_item_flow", json!({ "item": item }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("trace_item_flow", move |item: &str, opts: RhaiMap| {
                let mut m = match dyn_to_json(&Dynamic::from_map(opts)) {
                    Value::Object(o) => o,
                    _ => Map::new(),
                };
                m.insert("item".into(), json!(item));
                inv("trace_item_flow", Value::Object(m))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("trace_item_flow", move |opts: RhaiMap| {
                inv("trace_item_flow", dyn_to_json(&Dynamic::from_map(opts)))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_flush_belt", move |opts: RhaiMap| {
                inv("ai_flush_belt", dyn_to_json(&Dynamic::from_map(opts)))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_equip", move |opts: RhaiMap| {
                inv("ai_equip", dyn_to_json(&Dynamic::from_map(opts)))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_use_item", move |item: &str| {
                inv("ai_use_item", json!({ "item": item }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_use_item", move |item: &str, x: f64, y: f64| {
                inv("ai_use_item", json!({ "item": item, "x": x, "y": y }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_use_item", move |opts: RhaiMap| {
                inv("ai_use_item", dyn_to_json(&Dynamic::from_map(opts)))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_shoot", move || inv("ai_shoot", json!({})));
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_shoot", move |opts: RhaiMap| {
                inv("ai_shoot", dyn_to_json(&Dynamic::from_map(opts)))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("scan_area_obstacles", move |opts: RhaiMap| {
                inv("scan_area_obstacles", dyn_to_json(&Dynamic::from_map(opts)))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("check_bot_coverage", move |opts: RhaiMap| {
                inv("check_bot_coverage", dyn_to_json(&Dynamic::from_map(opts)))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("get_ghost_progress", move |order_id: &str| {
                inv("get_ghost_progress", json!({ "order_id": order_id }))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("get_ghost_progress", move |opts: RhaiMap| {
                inv("get_ghost_progress", dyn_to_json(&Dynamic::from_map(opts)))
            });
        }
        {
            let inv = invoke.clone();
            engine.register_fn("ai_clear_area", move |opts: RhaiMap| {
                inv("ai_clear_area", dyn_to_json(&Dynamic::from_map(opts)))
            });
        }

        // Livestream narration + logging + bounded pacing sleep
        {
            let svc = svc_clone.clone();
            let h = handle.clone();
            let lg = logs_r.clone();
            engine.register_fn("say", move |msg: &str| {
                let ev = StreamEvent {
                    id: stream_feed::next_event_id(),
                    timestamp: Local::now().format("%H:%M:%S").to_string(),
                    phase: StreamPhase::Finished,
                    source: "code-mode".into(),
                    tool: "code_mode".into(),
                    category: "脚本播报".into(),
                    narration: msg.to_owned(),
                    duration_ms: 0,
                    visual_kind: None,
                    visual_text: None,
                    visual: None,
                    blueprint_string: None,
                    metrics: Vec::new(),
                    telemetry: None,
                };
                let _ = svc.stream_events.send(ev.clone());
                stream_feed::append_event(&ev);
                // Mirror narration onto the AI Engineer's overhead HUD when active
                h.block_on(svc.sync_agent_hud(Some("script"), Some(msg), Some(60.0)));
                if let Ok(mut l) = lg.lock() {
                    l.push(json!({ "say": msg }));
                }
            });
        }
        {
            let lg = logs_r.clone();
            engine.register_fn("log", move |v: Dynamic| {
                if let Ok(mut l) = lg.lock() {
                    l.push(dyn_to_json(&v));
                }
            });
        }
        engine.register_fn("sleep_ms", |ms: i64| {
            let clamped = ms.clamp(0, 2000) as u64;
            if clamped > 0 {
                std::thread::sleep(Duration::from_millis(clamped));
            }
        });

        let mut scope = Scope::new();
        engine
            .eval_with_scope::<Dynamic>(&mut scope, &script)
            .map(|d| dyn_to_json(&d))
            .map_err(|e| e.to_string())
    });

    let run_res = tokio::time::timeout(Duration::from_secs(SCRIPT_TIMEOUT_SECS), run).await;
    // Flip overhead HUD icon cleanly from "script" -> "thinking" as the agent prepares its next turn
    svc.sync_agent_hud(Some("thinking"), None, None).await;

    let result = run_res
        .map_err(|_| Error::Tool(format!("code_mode script timed out after {SCRIPT_TIMEOUT_SECS}s")))?
        .map_err(|e| Error::Tool(format!("code_mode worker panicked: {e}")))?
        .map_err(|e| Error::Tool(format!("code_mode script error: {e}")))?;

    let captured_logs = logs.lock().map(|g| g.clone()).unwrap_or_default();
    let captured_trace = trace.lock().map(|g| g.clone()).unwrap_or_default();

    Ok(ToolOutput::Json(json!({
        "ok": true,
        "sdk_calls": call_count.load(Ordering::Relaxed),
        "result": result,
        "logs": captured_logs,
        "trace": captured_trace,
    })))
}
