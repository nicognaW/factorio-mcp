//! Helmod production planner tools (10 tools, running inside `/sc __helmod__`).

use serde_json::{Map, Value, json};

use super::{FactorioService, ToolCategory, ToolOutput, ToolSpec, bool_or, f64_or, obj_schema, str_opt};
use crate::error::{Error, Result};

const HELMOD_MOD: Option<&str> = Some("helmod");

pub fn specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: "helmod_list_models",
            title: "Helmod: list models",
            category: ToolCategory::Helmod,
            description: "List Helmod production models: id, owner, time unit, top-level recipes/blocks, final products & raw inputs with rates, power, building count.",
            input_schema: obj_schema(
                json!({ "owner": { "type": "string", "description": "only models of this owner" } }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: "{}",
        },
        ToolSpec {
            name: "helmod_get_model",
            title: "Helmod: model details",
            category: ToolCategory::Helmod,
            description: "Full Helmod model tree: blocks, recipes, machines (count, modules, beacons), per-recipe rates, power, pollution, building totals.",
            input_schema: obj_schema(
                json!({
                    "model_id": { "type": "string", "description": "e.g. 'model_2' (from helmod_list_models)" },
                    "block_id": { "type": "string", "description": "start at this block instead of the root" },
                    "depth": { "type": "integer", "default": 8 },
                    "with_flows": { "type": "boolean", "default": true }
                }),
                &["model_id"],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"model_id": "model_1", "with_flows": true}"#,
        },
        ToolSpec {
            name: "helmod_create_model",
            title: "Helmod: create model",
            category: ToolCategory::Helmod,
            description: "Create a new Helmod production model (shows up in the owner's Helmod GUI) and compute it.",
            input_schema: obj_schema(
                json!({
                    "recipes": { "type": "array", "items": { "type": "string" } },
                    "objective_product": { "type": "string" },
                    "objective_amount": { "type": "number" },
                    "time": { "type": "string", "enum": ["second", "minute", "hour"] },
                    "player": { "description": "owner (default: first connected player, else 'admin')" }
                }),
                &[],
            ),
            write: true,
            read_only_hint: false,
            destructive_hint: true,
            example_args: r#"{"recipes": ["electronic-circuit"], "objective_product": "electronic-circuit", "objective_amount": 60, "time": "minute"}"#,
        },
        ToolSpec {
            name: "helmod_add_recipe",
            title: "Helmod: add recipe",
            category: ToolCategory::Helmod,
            description: "Add a recipe to a Helmod model block and recompute.",
            input_schema: obj_schema(
                json!({
                    "model_id": { "type": "string" },
                    "recipe": { "type": "string" },
                    "recipe_type": {
                        "type": "string",
                        "enum": ["recipe", "resource", "fluid", "energy", "technology", "rocket", "boiler", "agricultural", "spoiling", "orbit", "recipe-burnt"],
                        "default": "recipe"
                    },
                    "recipe_quality": { "type": "string" },
                    "block_id": { "type": "string" },
                    "new_block": { "type": "boolean", "default": false },
                    "factory": { "type": "string" },
                    "factory_quality": { "type": "string" },
                    "modules": { "type": "array", "items": { "type": "object" } },
                    "player": { "description": "player name or index" }
                }),
                &["model_id", "recipe"],
            ),
            write: true,
            read_only_hint: false,
            destructive_hint: true,
            example_args: r#"{"model_id": "model_1", "recipe": "copper-cable"}"#,
        },
        ToolSpec {
            name: "helmod_set_objective",
            title: "Helmod: set objective",
            category: ToolCategory::Helmod,
            description: "Set (or clear) a production target on a Helmod block and recompute.",
            input_schema: obj_schema(
                json!({
                    "model_id": { "type": "string" },
                    "product": { "type": "string" },
                    "amount": { "type": ["number", "null"] },
                    "block_id": { "type": "string" },
                    "player": { "description": "player name or index" }
                }),
                &["model_id", "product"],
            ),
            write: true,
            read_only_hint: false,
            destructive_hint: true,
            example_args: r#"{"model_id": "model_1", "product": "electronic-circuit", "amount": 120}"#,
        },
        ToolSpec {
            name: "helmod_configure_recipe",
            title: "Helmod: configure recipe",
            category: ToolCategory::Helmod,
            description: "Change a Helmod recipe's machine, quality, modules, fuel, machine count/limit and beacons; recompute. Use recipe_id='all' to switch every compatible recipe in one call.",
            input_schema: obj_schema(
                json!({
                    "model_id": { "type": "string" },
                    "recipe_id": { "type": "string", "description": "recipe child id, e.g. 'R3', or 'all'" },
                    "block_id": { "type": "string" },
                    "factory": { "type": "string" },
                    "factory_quality": { "type": "string" },
                    "fuel": { "type": "string" },
                    "fuel_quality": { "type": "string" },
                    "modules": { "type": "array", "items": { "type": "object" } },
                    "machine_count": { "type": "number" },
                    "machine_limit": { "type": "number" },
                    "beacon": { "type": "string" },
                    "beacon_quality": { "type": "string" },
                    "beacon_modules": { "type": "array", "items": { "type": "object" } },
                    "beacon_combo": { "type": "number", "default": 1 },
                    "beacon_per_factory": { "type": "number", "default": 0.125 },
                    "clear_beacons": { "type": "boolean", "default": false },
                    "player": { "description": "player name or index" }
                }),
                &["model_id", "recipe_id"],
            ),
            write: true,
            read_only_hint: false,
            destructive_hint: true,
            example_args: r#"{"model_id": "model_1", "recipe_id": "all", "factory": "assembling-machine-2"}"#,
        },
        ToolSpec {
            name: "helmod_build_chain",
            title: "Helmod: auto-complete chain",
            category: ToolCategory::Helmod,
            description: "Repeatedly add producer recipes for the block's ingredients until only raw resources / excluded items remain, then order the recipes so Helmod's solver links them.",
            input_schema: obj_schema(
                json!({
                    "model_id": { "type": "string" },
                    "block_id": { "type": "string" },
                    "exclude": { "type": "array", "items": { "type": "string" } },
                    "prefer": { "type": "object" },
                    "factories": { "type": "object" },
                    "include_mining": { "type": "boolean", "default": false },
                    "planet": { "type": "string" },
                    "craft": { "type": "array", "items": { "type": "string" } },
                    "max_steps": { "type": "integer", "default": 30 },
                    "solver": { "type": "boolean" },
                    "force": { "type": "string" },
                    "player": { "description": "player name or index" }
                }),
                &["model_id"],
            ),
            write: true,
            read_only_hint: false,
            destructive_hint: true,
            example_args: r#"{"model_id": "model_1", "exclude": ["iron-plate", "copper-plate"]}"#,
        },
        ToolSpec {
            name: "helmod_modify",
            title: "Helmod: modify model",
            category: ToolCategory::Helmod,
            description: "Other Helmod edits: change time unit, remove a recipe/block, delete a model, toggle block options (by_product, by_factory, by_limit, unlinked, solver), reorder recipes, recompute.",
            input_schema: obj_schema(
                json!({
                    "model_id": { "type": "string" },
                    "action": { "type": "string", "enum": ["set_time", "remove_child", "remove_model", "set_block_option", "reorder", "recompute"] },
                    "time": { "type": "string", "enum": ["second", "minute", "hour"] },
                    "block_id": { "type": "string" },
                    "child_id": { "type": "string" },
                    "option": { "type": "string", "enum": ["by_product", "by_factory", "by_limit", "unlinked", "solver"] },
                    "value": { "type": "boolean" },
                    "player": { "description": "player name or index" }
                }),
                &["model_id", "action"],
            ),
            write: true,
            read_only_hint: false,
            destructive_hint: true,
            example_args: r#"{"model_id": "model_1", "action": "recompute"}"#,
        },
        ToolSpec {
            name: "helmod_export_model",
            title: "Helmod: export model",
            category: ToolCategory::Helmod,
            description: "Export a Helmod model as Helmod's own sharing string (same as its Download/Upload dialog).",
            input_schema: obj_schema(
                json!({ "model_id": { "type": "string" } }),
                &["model_id"],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"model_id": "model_1"}"#,
        },
        ToolSpec {
            name: "helmod_import_model",
            title: "Helmod: import model",
            category: ToolCategory::Helmod,
            description: "Import a Helmod sharing string (model or block) as a new model. Note: Helmod strings are Lua code executed inside Helmod - only import trusted strings.",
            input_schema: obj_schema(
                json!({
                    "helmod_string": { "type": "string" },
                    "player": { "description": "player name or index" }
                }),
                &["helmod_string"],
            ),
            write: true,
            read_only_hint: false,
            destructive_hint: true,
            example_args: r#"{"helmod_string": ""}"#,
        },
    ]
}

pub async fn dispatch(
    svc: &FactorioService,
    name: &str,
    mut args: Map<String, Value>,
) -> Result<ToolOutput> {
    let val = match name {
        "helmod_list_models" => svc.snip("helmod_models", args, HELMOD_MOD).await?,
        "helmod_get_model" => {
            args.entry("depth").or_insert_with(|| json!(8));
            args.entry("with_flows").or_insert_with(|| json!(true));
            svc.snip("helmod_model", args, HELMOD_MOD).await?
        }
        "helmod_create_model" => {
            let mut m = Map::new();
            m.insert("action".into(), json!("create_model"));
            if let Some(r) = args.remove("recipes").filter(|v| !v.is_null()) {
                m.insert("recipes".into(), r);
            }
            if let (Some(prod), Some(amt)) = (
                str_opt(&args, "objective_product").filter(|s| !s.is_empty()),
                args.get("objective_amount").and_then(Value::as_f64),
            ) {
                m.insert("objective".into(), json!({ "product": prod, "amount": amt }));
            }
            if let Some(t) = args.remove("time").filter(|v| !v.is_null()) {
                m.insert("time".into(), t);
            }
            if let Some(p) = args.remove("player").filter(|v| !v.is_null()) {
                m.insert("player".into(), p);
            }
            svc.snip("helmod_edit", m, HELMOD_MOD).await?
        }
        "helmod_add_recipe" => {
            args.insert("action".into(), json!("add_recipe"));
            args.entry("recipe_type").or_insert_with(|| json!("recipe"));
            svc.snip("helmod_edit", args, HELMOD_MOD).await?
        }
        "helmod_set_objective" => {
            args.insert("action".into(), json!("set_objective"));
            // Preserve explicit null amount to clear objective -> send directly without stripping null amount?
            // Note: Lua checks `args.amount == nil`, so stripping null is actually identical to nil!
            svc.snip("helmod_edit", args, HELMOD_MOD).await?
        }
        "helmod_configure_recipe" => {
            let recipe_id = str_opt(&args, "recipe_id")
                .ok_or_else(|| Error::Tool("missing required argument 'recipe_id'".into()))?
                .to_owned();
            let has_beacon = str_opt(&args, "beacon").is_some_and(|s| !s.is_empty());
            let clear_beacons = bool_or(&args, "clear_beacons", false);
            if (has_beacon || clear_beacons) && recipe_id == "all" {
                return Err(Error::Tool(
                    "beacons can only be configured per recipe (not with recipe_id='all')".into(),
                ));
            }
            let has_factory = [
                "factory",
                "factory_quality",
                "fuel",
                "fuel_quality",
                "modules",
                "machine_count",
                "machine_limit",
            ]
            .iter()
            .any(|k| args.get(*k).is_some_and(|v| !v.is_null()));

            let mut last_res: Option<Value> = None;
            if has_factory {
                let mut m = Map::new();
                m.insert("action".into(), json!("set_factory"));
                for k in [
                    "model_id",
                    "recipe_id",
                    "block_id",
                    "factory",
                    "factory_quality",
                    "fuel",
                    "fuel_quality",
                    "modules",
                    "machine_count",
                    "machine_limit",
                    "player",
                ] {
                    if let Some(v) = args.get(k).filter(|v| !v.is_null()) {
                        m.insert(k.into(), v.clone());
                    }
                }
                last_res = Some(svc.snip("helmod_edit", m, HELMOD_MOD).await?);
            }
            if has_beacon || clear_beacons {
                let mut m = Map::new();
                m.insert("action".into(), json!("set_beacon"));
                for (src, dst) in [
                    ("model_id", "model_id"),
                    ("recipe_id", "recipe_id"),
                    ("block_id", "block_id"),
                    ("beacon", "beacon"),
                    ("beacon_quality", "quality"),
                    ("beacon_modules", "modules"),
                    ("player", "player"),
                ] {
                    if let Some(v) = args.get(src).filter(|v| !v.is_null()) {
                        m.insert(dst.into(), v.clone());
                    }
                }
                m.insert("combo".into(), json!(f64_or(&args, "beacon_combo", 1.0)));
                m.insert(
                    "per_factory".into(),
                    json!(f64_or(&args, "beacon_per_factory", 0.125)),
                );
                m.insert("clear".into(), json!(clear_beacons));
                last_res = Some(svc.snip("helmod_edit", m, HELMOD_MOD).await?);
            }
            last_res.ok_or_else(|| {
                Error::Tool(
                    "nothing to change: give factory/factory_quality/modules/fuel/machine_count/machine_limit/beacon/clear_beacons".into(),
                )
            })?
        }
        "helmod_build_chain" => {
            args.insert("action".into(), json!("build_chain"));
            args.entry("max_steps").or_insert_with(|| json!(30));
            svc.snip("helmod_edit", args, HELMOD_MOD).await?
        }
        "helmod_modify" => svc.snip("helmod_edit", args, HELMOD_MOD).await?,
        "helmod_export_model" => {
            args.insert("action".into(), json!("export"));
            svc.snip("helmod_edit", args, HELMOD_MOD).await?
        }
        "helmod_import_model" => {
            let hs = str_opt(&args, "helmod_string")
                .ok_or_else(|| Error::Tool("missing required argument 'helmod_string'".into()))?
                .to_owned();
            let player = args.remove("player");
            svc.need_game()?
                .with_text_arg(&hs, HELMOD_MOD, |mut frag| async move {
                    frag.insert("action".into(), json!("import"));
                    if let Some(p) = player.filter(|v| !v.is_null()) {
                        frag.insert("player".into(), p);
                    }
                    svc.snip("helmod_edit", frag, HELMOD_MOD).await
                })
                .await?
        }
        _ => return Err(Error::Tool(format!("unknown helmod tool '{name}'"))),
    };
    Ok(ToolOutput::Json(val))
}
