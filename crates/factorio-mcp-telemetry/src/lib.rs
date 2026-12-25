//! Pure, `wasm32`-compatible telemetry, visual payload, high-level mission board, and 5-lane
//! execution swimlane models shared across:
//! - `factorio-mcp` (MCP server + `--obs-port` SSE hub)
//! - `factorio-mcp-obs-web` (shared Rune Command Deck UI + WASM WebGPU/WebGL2 browser app)
//! - `factorio-mcp-gui` (native desktop Rune workbench & transparent overlay)

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamPhase {
    Started,
    Finished,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CanvasEntity {
    pub name: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub dir: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipe: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlueprintVisual {
    pub label: String,
    pub width: i64,
    pub height: i64,
    pub left: f32,
    pub top: f32,
    pub entities: Vec<CanvasEntity>,
    pub bom: Vec<(String, u64)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MapVisual {
    pub surface: String,
    pub origin_x: i64,
    pub origin_y: i64,
    pub width: usize,
    pub height: usize,
    /// Row-major single-char cells (parsed into Factorio minimap colors in Rune GUI).
    pub rows: Vec<String>,
    /// `(char, label)` legend entries.
    pub legend: Vec<(String, String)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HealthVisual {
    pub surface: String,
    pub total: i64,
    pub working: i64,
    pub stalled: i64,
    pub ghosts: i64,
    pub damaged: i64,
    pub power_warnings: usize,
    pub issues: Vec<(String, i64)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BomItemRow {
    pub item: String,
    pub required: i64,
    pub available: i64,
    pub shortage: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BomVisual {
    pub ready: bool,
    pub missing: Vec<BomItemRow>,
    pub sufficient: Vec<BomItemRow>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HelmodRecipeRow {
    pub name: String,
    pub machine: String,
    pub count: f64,
    pub power_kw: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HelmodVisual {
    pub model_id: String,
    pub time_unit: String,
    pub total_power_kw: f64,
    pub recipes: Vec<HelmodRecipeRow>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProductionRow {
    pub name: String,
    pub produced_per_min: f64,
    pub consumed_per_min: f64,
    pub net_per_min: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProductionVisual {
    pub surface: String,
    pub window: String,
    pub items: Vec<ProductionRow>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fluids: Vec<ProductionRow>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deficits: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alert: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PowerVisual {
    pub surface: String,
    pub production_mw: f64,
    pub consumption_mw: f64,
    pub max_production_mw: f64,
    pub satisfaction_pct: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load_pct: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub headroom_pct: Option<f64>,
    pub active_networks: usize,
    pub stalled_boilers: i64,
    pub stalled_generators: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub producers: Vec<(String, f64)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub consumers: Vec<(String, f64)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alert: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResearchVisual {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<String>,
    pub progress_pct: f64,
    pub rate_pct_per_min: f64,
    pub researched_count: i64,
    pub technology_count: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queue: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_labs: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_labs: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alert: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentVisual {
    pub name: String,
    pub surface: String,
    pub x: f64,
    pub y: f64,
    pub hp: f64,
    pub max_hp: f64,
    pub hud_state: String,
    pub hud_text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inv_used: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inv_total: Option<i64>,
    pub walking: bool,
    pub mining: bool,
    pub crafting_queue: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub top_items: Vec<(String, i64)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alert: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum VisualPayload {
    Blueprint(BlueprintVisual),
    Map(MapVisual),
    Health(HealthVisual),
    Bom(BomVisual),
    Helmod(HelmodVisual),
    Production(ProductionVisual),
    Power(PowerVisual),
    Research(ResearchVisual),
    Agent(AgentVisual),
    Summary { items: Vec<(String, String)> },
}

impl VisualPayload {
    /// True for dedicated 2D visual stages / charts that should stay pinned instead of
    /// being wiped by generic key-value summaries or routine agent status polls.
    pub fn is_stage_worthy(&self) -> bool {
        !matches!(self, Self::Summary { .. } | Self::Agent(_))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MissionStatus {
    InProgress,
    Done,
    Pending,
    Blocked,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MissionItem {
    pub id: String,
    pub title: String,
    pub category: String,
    pub status: MissionStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress_pct: Option<u8>,
    pub started_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    #[serde(default)]
    pub ops_count: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MissionUpdate {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<MissionStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress_pct: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tasks: Option<Vec<MissionItem>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SwimlaneSpan {
    pub id: u64,
    /// Lane index 0..=4: 0=主控规划, 1=建造产线, 2=科研蓝图, 3=物流电网, 4=防御清障
    pub lane: u8,
    pub label: String,
    pub tool: String,
    pub started_at: String,
    pub duration_ms: u64,
    /// "running" | "done" | "failed"
    pub status: String,
}

/// Optional incremental telemetry update carried on `StreamEvent`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LiveTelemetryPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub play_time: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power_mw: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power_cons_mw: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power_max_mw: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power_sat_pct: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power_load_pct: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power_warnings: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stalled_boilers: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub research_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub research_pct: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub research_rate: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub research_done: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub research_total: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub research_queue: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clear_research: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machines_working: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machines_total: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machines_stalled: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ghosts: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub damaged: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_x: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_y: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_hp: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_max_hp: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_task: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inv_used: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inv_total: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_backpack: Option<Vec<(String, i64)>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_production: Option<Vec<ProductionRow>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_fluids: Option<Vec<ProductionRow>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deficits: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power_producers: Option<Vec<(String, f64)>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power_consumers: Option<Vec<(String, f64)>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health_issues: Option<Vec<(String, i64)>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alert_banner: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clear_alert: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mission_update: Option<MissionUpdate>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StreamEvent {
    pub id: u64,
    pub timestamp: String,
    pub phase: StreamPhase,
    pub source: String,
    pub tool: String,
    pub category: String,
    pub narration: String,
    pub duration_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visual_kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visual_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visual: Option<VisualPayload>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blueprint_string: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub metrics: Vec<(String, String)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub telemetry: Option<LiveTelemetryPatch>,
}

/// Returns true for high-frequency internal polling tools that can be collapsed/hidden
/// when the OBS overlay's viewer-friendly noise filter is enabled.
pub fn is_polling_noise(tool: &str) -> bool {
    matches!(
        tool,
        "ai_status"
            | "find_entities"
            | "factorio_status"
            | "count_entities"
            | "list_surfaces"
            | "list_players"
            | "alerts"
    )
}

/// Classify a tool call into one of 5 semantic broadcast swimlanes.
pub fn classify_swimlane(tool: &str) -> u8 {
    if tool.contains("clear_area")
        || tool.contains("repair")
        || tool.contains("maintenance")
        || tool.contains("combat")
        || tool.contains("shoot")
        || tool.contains("obstacle")
        || tool == "audit_pollution"
        || tool == "ai_equip"
        || tool == "ai_use_item"
        || tool == "alerts"
    {
        4 // 防御清障
    } else if tool.contains("research")
        || tool.starts_with("blueprint_")
        || tool.starts_with("plan_")
        || tool == "find_build_site"
    {
        2 // 科研蓝图
    } else if tool.contains("transfer")
        || tool.contains("fetch")
        || tool.contains("flush")
        || tool.starts_with("audit_")
        || tool == "power_networks"
        || tool == "production_stats"
        || tool == "factory_health_check"
        || tool == "factory_snapshot"
        || tool.starts_with("diagnose_")
        || tool == "trains"
        || tool == "logistic_networks"
        || tool == "ai_personal_logistics"
    {
        3 // 物流电网
    } else if tool.starts_with("ai_place")
        || tool == "ai_build_blueprint"
        || tool == "ai_configure"
        || tool == "ai_rotate"
        || tool == "ai_wire"
        || tool == "ai_craft"
        || tool == "ai_mine"
        || tool.starts_with("helmod_")
        || tool == "ai_order_deconstruct"
        || tool == "ai_order_upgrade"
    {
        1 // 建造产线
    } else {
        0 // 主控规划
    }
}

/// Classify a full `StreamEvent` into one of 5 semantic broadcast swimlanes,
/// promoting combat defense placements (`ai_place` / `ai_build_blueprint` of turrets, walls, gates, mines)
/// into lane 4 (`防御清障`) so emergency defense responses register accurately on the HUD,
/// and routing pure 0-op blueprint verifications (`均已就位，无需补建`) to lane 2 (`科研蓝图`)
/// so they never inflate the `建造产线` construction lane.
pub fn classify_swimlane_event(ev: &StreamEvent) -> u8 {
    if matches!(ev.tool.as_str(), "ai_build_blueprint" | "ai_place_ghosts")
        && ev.narration.contains("均已就位，无需补建")
    {
        return 2;
    }
    if matches!(
        ev.tool.as_str(),
        "ai_place"
            | "ai_build_blueprint"
            | "ai_place_ghosts"
            | "ai_hud"
            | "inspect_entity"
            | "verify_entities"
            | "ai_transfer"
            | "ai_fetch_items"
            | "ai_order_deconstruct"
            | "ai_order_upgrade"
    ) {
        let is_defense_text = |s: &str| {
            s.contains("炮塔")
                || s.contains("枪塔")
                || s.contains("激光塔")
                || s.contains("火焰塔")
                || s.contains("防线")
                || s.contains("守卫")
                || s.contains("补防")
                || s.contains("石墙")
                || s.contains("城门")
                || s.contains("地雷")
                || s.contains("弹匣")
                || s.contains("维修包")
                || s.contains("gun-turret")
                || s.contains("laser-turret")
                || s.contains("flamethrower-turret")
                || s.contains("ammo-turret")
                || s.contains("stone-wall")
                || s.contains("firearm-magazine")
                || s.contains("piercing-rounds-magazine")
                || s.contains("repair-pack")
        };
        if is_defense_text(&ev.narration)
            || ev.metrics.iter().any(|(k, v)| is_defense_text(k) || is_defense_text(v))
        {
            return 4;
        }
    }
    classify_swimlane(&ev.tool)
}

fn short_swimlane_label(ev: &StreamEvent) -> String {
    if let Some(m) = ev
        .telemetry
        .as_ref()
        .and_then(|p| p.mission_update.as_ref())
        .and_then(|u| u.title.as_deref())
        && !m.trim().is_empty()
    {
        return m.chars().take(12).collect();
    }
    let mapped = match ev.tool.as_str() {
        "ai_place" | "ai_place_ghosts" => "放置建筑",
        "ai_build_blueprint" => {
            if ev.narration.contains("均已就位，无需补建") {
                "蓝图核验"
            } else {
                "铺设蓝图"
            }
        }
        "ai_configure" => "配置机器",
        "ai_rotate" => "旋转实体",
        "ai_wire" => "连接信号线",
        "ai_craft" => "手搓物品",
        "ai_mine" => "开采/拆除",
        "ai_walk_to" => "寻路移动",
        "ai_transfer" => "物资搬运",
        "ai_fetch_items" => "商城采购",
        "ai_personal_logistics" => "个人物流",
        "ai_flush_belt" => "传送带清渣",
        "ai_research" => "排队科研",
        "research_status" => "科研追踪",
        "power_networks" => "电网巡检",
        "production_stats" => "产耗统计",
        "factory_health_check" => "全厂体检",
        "factory_snapshot" => "工厂快照",
        "ai_clear_area" => "清理林木",
        "ai_repair" => "抢修设施",
        "ai_maintenance_sweep" => "防线巡修",
        "code_mode" => "脚本协同",
        "ai_hud" => "目标更新",
        "ai_wait" => "监控等待",
        _ if !ev.category.is_empty() => ev.category.as_str(),
        other => other,
    };
    mapped.chars().take(12).collect()
}

/// Persistent aggregated telemetry snapshot shared by `factorio-mcp-gui`, `--obs-port`, and WASM Rune deck.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LiveTelemetryState {
    #[serde(default)]
    pub total_events: u64,
    #[serde(default)]
    pub total_calls: u64,
    #[serde(default)]
    pub failed_calls: u64,
    #[serde(default)]
    pub last_tool: Option<String>,
    #[serde(default)]
    pub last_timestamp: Option<String>,
    #[serde(default)]
    pub last_duration_ms: Option<u64>,
    #[serde(default)]
    pub recent_latencies_ms: VecDeque<u64>,
    #[serde(default)]
    pub power_history_mw: VecDeque<f64>,
    #[serde(default)]
    pub active_ratio_history_pct: VecDeque<f64>,
    #[serde(default)]
    pub throughput_history_ipm: VecDeque<f64>,
    #[serde(default)]
    pub game_version: Option<String>,
    #[serde(default)]
    pub play_time: Option<String>,
    #[serde(default)]
    pub surface: Option<String>,
    #[serde(default)]
    pub power_mw: Option<f64>,
    #[serde(default)]
    pub power_cons_mw: Option<f64>,
    #[serde(default)]
    pub power_max_mw: Option<f64>,
    #[serde(default)]
    pub power_sat_pct: Option<f64>,
    #[serde(default)]
    pub power_load_pct: Option<f64>,
    #[serde(default)]
    pub power_warnings: usize,
    #[serde(default)]
    pub stalled_boilers: i64,
    #[serde(default)]
    pub research_name: Option<String>,
    #[serde(default)]
    pub research_pct: Option<f64>,
    #[serde(default)]
    pub research_rate: Option<f64>,
    #[serde(default)]
    pub research_done: Option<i64>,
    #[serde(default)]
    pub research_total: Option<i64>,
    #[serde(default)]
    pub research_queue: Vec<String>,
    #[serde(default)]
    pub machines_working: Option<i64>,
    #[serde(default)]
    pub machines_total: Option<i64>,
    #[serde(default)]
    pub machines_stalled: Option<i64>,
    #[serde(default)]
    pub ghosts: Option<i64>,
    #[serde(default)]
    pub damaged: Option<i64>,
    #[serde(default)]
    pub agent_name: Option<String>,
    #[serde(default)]
    pub agent_x: Option<f64>,
    #[serde(default)]
    pub agent_y: Option<f64>,
    #[serde(default)]
    pub agent_hp: Option<f64>,
    #[serde(default)]
    pub agent_max_hp: Option<f64>,
    #[serde(default)]
    pub agent_state: Option<String>,
    #[serde(default)]
    pub agent_task: Option<String>,
    #[serde(default)]
    pub inv_used: Option<i64>,
    #[serde(default)]
    pub inv_total: Option<i64>,
    #[serde(default)]
    pub top_backpack: Vec<(String, i64)>,
    #[serde(default)]
    pub top_production: Vec<ProductionRow>,
    #[serde(default)]
    pub top_fluids: Vec<ProductionRow>,
    #[serde(default)]
    pub deficits: Vec<String>,
    #[serde(default)]
    pub power_producers: Vec<(String, f64)>,
    #[serde(default)]
    pub power_consumers: Vec<(String, f64)>,
    #[serde(default)]
    pub health_issues: Vec<(String, i64)>,
    #[serde(default)]
    pub alert_banner: Option<String>,
    #[serde(default)]
    pub alert_source: Option<String>,
    /// Controller's high-level abstract mission board (active + pending + completed milestones).
    #[serde(default)]
    pub missions: Vec<MissionItem>,
    /// Multi-lane execution timeline spans for the live Swimlane Chart (5 domain lanes, max 36 spans).
    #[serde(default)]
    pub swimlanes: VecDeque<SwimlaneSpan>,
}

fn push_ring<T>(q: &mut VecDeque<T>, val: T, max_len: usize) {
    if q.len() >= max_len {
        q.pop_front();
    }
    q.push_back(val);
}

/// Strip leading status glyphs/bullets and whitespace from a mission title (e.g. `✓ P52G ...` -> `P52G ...`).
pub fn strip_leading_mission_glyphs(title: &str) -> &str {
    title.trim_start_matches(|c: char| c.is_whitespace() || "✓✗✔✕▶▸►•·●○◉◈-—–:：()[]【】".contains(c))
}

/// Extract a leading task code token (e.g. `P52G` from `✓ P52G 扩建`, `P52G：扩建`, `[P52G] 扩建`).
fn extract_mission_task_code(title: &str) -> Option<(String, &str)> {
    let rest = strip_leading_mission_glyphs(title);
    if rest.is_empty() {
        return None;
    }
    let end = rest
        .char_indices()
        .find(|&(_, c)| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
        .map(|(idx, _)| idx)
        .unwrap_or(rest.len());
    let code = rest[..end].trim_matches(|c: char| c == '-' || c == '_');
    let looks_task_code = code.len() >= 2
        && code.len() <= 12
        && code.bytes().next().is_some_and(|b| b.is_ascii_uppercase())
        && code.bytes().any(|b| b.is_ascii_digit())
        && code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if looks_task_code {
        let body = rest[end..].trim_start_matches(|c: char| c.is_whitespace() || ":：-—–()[]【】·•".contains(c));
        Some((code.to_ascii_uppercase(), body))
    } else {
        None
    }
}

/// Derive a canonical deduplication key for a mission item title so repeated or slightly reworded
/// updates for the same task code (e.g. `✓ P52G ...` / `▶ P52G ...` / `P52G：...`) overwrite in place instead of duplicating.
pub fn mission_dedupe_key(title: &str) -> String {
    if let Some((code, _)) = extract_mission_task_code(title) {
        return format!("code:{code}");
    }
    strip_leading_mission_glyphs(title).trim().to_owned()
}

/// Detect titles that explicitly describe a paused, suspended, blocked, or still-retrying task
/// so they are NEVER falsely marked as `Done` (`✓`).
pub fn looks_paused_or_retrying_title(title: &str) -> bool {
    let t = title.trim();
    if t.is_empty() {
        return false;
    }
    let low = t.to_ascii_lowercase();
    t.contains("暂停")
        || t.contains("已暂停")
        || t.contains("挂起")
        || t.contains("暂缓")
        || t.contains("重试中")
        || t.contains("待重试")
        || t.contains("受阻")
        || t.contains("阻塞")
        || low.contains("paused")
        || low.contains("on hold")
        || low.contains("retrying")
        || low.contains("blocked")
}

/// Strip a leading task code (`P0D`, `P95C`, `✓ P52G：`, etc.) to inspect the human body text of a mission title.
fn mission_body_text(title: &str) -> &str {
    if let Some((_, body)) = extract_mission_task_code(title) {
        return body.trim();
    }
    strip_leading_mission_glyphs(title).trim()
}

impl LiveTelemetryState {
    /// Merge an incoming full snapshot (e.g. SSE `init` after an MCP server hot-upgrade/restart)
    /// without wiping already-populated live factory metrics to `-.- MW / 0/0 / AI (-,-)` when the
    /// restarted server starts with an empty or freshly rotated `live-events.jsonl`.
    pub fn merge_preserving_valid(&mut self, incoming: LiveTelemetryState) {
        let self_has_data = self.machines_total.is_some()
            || self.power_mw.is_some()
            || !self.top_production.is_empty()
            || self.agent_x.is_some()
            || self.research_name.is_some();
        let incoming_is_empty = incoming.total_events == 0
            && incoming.total_calls == 0
            && incoming.machines_total.is_none()
            && incoming.power_mw.is_none()
            && incoming.top_production.is_empty()
            && incoming.agent_x.is_none()
            && incoming.research_name.is_none();
        if self_has_data && incoming_is_empty {
            return;
        }
        if !self_has_data {
            *self = incoming;
            return;
        }
        if incoming.total_events > 0 {
            self.total_events = incoming.total_events;
        }
        if incoming.total_calls > 0 {
            self.total_calls = incoming.total_calls;
            self.failed_calls = incoming.failed_calls;
        }
        if incoming.last_tool.is_some() {
            self.last_tool = incoming.last_tool;
        }
        if incoming.last_timestamp.is_some() {
            self.last_timestamp = incoming.last_timestamp;
        }
        if incoming.last_duration_ms.is_some() {
            self.last_duration_ms = incoming.last_duration_ms;
        }
        if !incoming.recent_latencies_ms.is_empty() {
            self.recent_latencies_ms = incoming.recent_latencies_ms;
        }
        if !incoming.power_history_mw.is_empty() {
            self.power_history_mw = incoming.power_history_mw;
        }
        if !incoming.active_ratio_history_pct.is_empty() {
            self.active_ratio_history_pct = incoming.active_ratio_history_pct;
        }
        if !incoming.throughput_history_ipm.is_empty() {
            self.throughput_history_ipm = incoming.throughput_history_ipm;
        }
        if incoming.game_version.is_some() {
            self.game_version = incoming.game_version;
        }
        if incoming.play_time.is_some() {
            self.play_time = incoming.play_time;
        }
        if incoming.surface.is_some() {
            self.surface = incoming.surface;
        }
        if incoming.power_mw.is_some() {
            self.power_mw = incoming.power_mw;
            self.power_cons_mw = incoming.power_cons_mw.or(self.power_cons_mw);
            self.power_max_mw = incoming.power_max_mw.or(self.power_max_mw);
            self.power_sat_pct = incoming.power_sat_pct.or(self.power_sat_pct);
            self.power_load_pct = incoming.power_load_pct.or(self.power_load_pct);
            self.power_warnings = incoming.power_warnings;
            self.stalled_boilers = incoming.stalled_boilers;
        }
        if incoming.research_name.is_some() {
            self.research_name = incoming.research_name;
            self.research_pct = incoming.research_pct.or(self.research_pct);
            self.research_rate = incoming.research_rate.or(self.research_rate);
        }
        if incoming.research_done.is_some() {
            self.research_done = incoming.research_done;
        }
        if incoming.research_total.is_some() {
            self.research_total = incoming.research_total;
        }
        if !incoming.research_queue.is_empty() {
            self.research_queue = incoming.research_queue;
        }
        if incoming.machines_total.is_some() {
            self.machines_working = incoming.machines_working;
            self.machines_total = incoming.machines_total;
            self.machines_stalled = incoming.machines_stalled;
            self.ghosts = incoming.ghosts.or(self.ghosts);
            self.damaged = incoming.damaged.or(self.damaged);
        }
        if incoming.agent_x.is_some() {
            self.agent_name = incoming.agent_name.or(self.agent_name.take());
            self.agent_x = incoming.agent_x;
            self.agent_y = incoming.agent_y;
            self.agent_hp = incoming.agent_hp.or(self.agent_hp);
            self.agent_max_hp = incoming.agent_max_hp.or(self.agent_max_hp);
            self.agent_state = incoming.agent_state.or(self.agent_state.take());
            self.agent_task = incoming.agent_task.or(self.agent_task.take());
            self.inv_used = incoming.inv_used.or(self.inv_used);
            self.inv_total = incoming.inv_total.or(self.inv_total);
        }
        if !incoming.top_backpack.is_empty() {
            self.top_backpack = incoming.top_backpack;
        }
        if !incoming.top_production.is_empty() {
            self.top_production = incoming.top_production;
            self.deficits = incoming.deficits;
        } else if !incoming.deficits.is_empty() {
            self.deficits = incoming.deficits;
        }
        if !incoming.top_fluids.is_empty() {
            self.top_fluids = incoming.top_fluids;
        }
        if !incoming.power_producers.is_empty() {
            self.power_producers = incoming.power_producers;
        }
        if !incoming.power_consumers.is_empty() {
            self.power_consumers = incoming.power_consumers;
        }
        if !incoming.health_issues.is_empty() {
            self.health_issues = incoming.health_issues;
        }
        if incoming.alert_banner.is_some() {
            self.alert_banner = incoming.alert_banner;
            self.alert_source = incoming.alert_source;
        }
        if !incoming.missions.is_empty() {
            self.missions = incoming.missions;
        }
        if !incoming.swimlanes.is_empty() {
            self.swimlanes = incoming.swimlanes;
        }
    }

    pub fn apply_event(&mut self, ev: &StreamEvent) {
        self.total_events += 1;
        self.last_tool = Some(ev.tool.clone());
        self.last_timestamp = Some(ev.timestamp.clone());
        if ev.phase != StreamPhase::Started {
            self.total_calls += 1;
            self.last_duration_ms = Some(ev.duration_ms);
            if self.recent_latencies_ms.len() >= 24 {
                self.recent_latencies_ms.pop_front();
            }
            self.recent_latencies_ms.push_back(ev.duration_ms);
            if ev.phase == StreamPhase::Failed {
                self.failed_calls += 1;
            }
        }
        if let Some(ref p) = ev.telemetry {
            self.apply_patch(p, &ev.tool);
        }
        if let Some(ref vis) = ev.visual {
            match vis {
                VisualPayload::Health(h) => {
                    self.surface = Some(h.surface.clone());
                    self.machines_working = Some(h.working);
                    self.machines_total = Some(h.total);
                    self.machines_stalled = Some(h.stalled);
                    self.ghosts = Some(h.ghosts);
                    if ev.tool != "factory_snapshot" {
                        self.damaged = Some(h.damaged);
                        self.power_warnings = h.power_warnings;
                    }
                    if h.total > 0 {
                        let pct = (h.working as f64 / h.total as f64) * 100.0;
                        push_ring(&mut self.active_ratio_history_pct, pct, 24);
                    }
                    if !h.issues.is_empty() {
                        self.health_issues = h.issues.clone();
                    }
                }
                VisualPayload::Production(pr) => {
                    self.surface = Some(pr.surface.clone());
                    if !pr.items.is_empty() {
                        let sum_ipm: f64 = pr.items.iter().take(6).map(|r| r.produced_per_min).sum();
                        push_ring(&mut self.throughput_history_ipm, sum_ipm, 24);
                        self.top_production = pr.items.clone();
                    }
                    if !pr.fluids.is_empty() {
                        self.top_fluids = pr.fluids.clone();
                    }
                    self.deficits = pr.deficits.clone();
                    if let Some(ref a) = pr.alert {
                        self.alert_banner = Some(a.clone());
                        self.alert_source = Some("production_stats".into());
                    }
                }
                VisualPayload::Power(pw) => {
                    self.surface = Some(pw.surface.clone());
                    self.power_mw = Some(pw.production_mw);
                    push_ring(&mut self.power_history_mw, pw.production_mw, 24);
                    self.power_cons_mw = Some(pw.consumption_mw);
                    if pw.max_production_mw > 0.0 {
                        self.power_max_mw = Some(pw.max_production_mw);
                    }
                    self.power_sat_pct = Some(pw.satisfaction_pct);
                    if let Some(lp) = pw.load_pct {
                        self.power_load_pct = Some(lp);
                    }
                    self.stalled_boilers = pw.stalled_boilers;
                    if !pw.producers.is_empty() {
                        self.power_producers = pw.producers.clone();
                    }
                    if !pw.consumers.is_empty() {
                        self.power_consumers = pw.consumers.clone();
                    }
                    if let Some(ref a) = pw.alert {
                        self.alert_banner = Some(a.clone());
                        self.alert_source = Some("power_networks".into());
                    }
                }
                VisualPayload::Research(rs) => {
                    if rs.current.is_some() || rs.researched_count > 0 || rs.technology_count > 0 {
                        self.research_name = rs.current.clone();
                        self.research_pct = Some(rs.progress_pct);
                        self.research_rate = Some(rs.rate_pct_per_min);
                    }
                    if rs.researched_count > 0 || self.research_done.is_none() {
                        self.research_done = Some(rs.researched_count);
                    }
                    if rs.technology_count > 0 {
                        self.research_total = Some(rs.technology_count);
                    }
                    if !rs.queue.is_empty() || rs.researched_count > 0 {
                        self.research_queue = rs.queue.clone();
                    }
                    if let Some(ref a) = rs.alert {
                        self.alert_banner = Some(a.clone());
                        self.alert_source = Some("research_status".into());
                    }
                }
                VisualPayload::Agent(ag) => {
                    self.agent_name = Some(ag.name.clone());
                    self.surface = Some(ag.surface.clone());
                    self.agent_x = Some(ag.x);
                    self.agent_y = Some(ag.y);
                    self.agent_hp = Some(ag.hp);
                    self.agent_max_hp = Some(ag.max_hp);
                    self.agent_state = Some(ag.hud_state.clone());
                    if !ag.hud_text.is_empty() {
                        self.agent_task = Some(ag.hud_text.clone());
                    }
                    if ag.inv_used.is_some() {
                        self.inv_used = ag.inv_used;
                        self.inv_total = ag.inv_total;
                    }
                    if !ag.top_items.is_empty() {
                        self.top_backpack = ag.top_items.clone();
                    }
                    if let Some(ref a) = ag.alert {
                        self.alert_banner = Some(a.clone());
                        self.alert_source = Some("ai_status".into());
                    }
                }
                VisualPayload::Summary { items } => {
                    for (k, v) in items {
                        if k == "action_nudge" && (v.contains("CRITICAL") || v.contains("[P0]")) {
                            self.alert_banner = Some(v.clone());
                            self.alert_source = Some(ev.tool.clone());
                        }
                    }
                }
                _ => {}
            }
        }
        if ev.tool == "factorio_status" && ev.phase == StreamPhase::Finished {
            for (k, v) in &ev.metrics {
                if k == "版本" {
                    self.game_version = Some(v.clone());
                } else if k == "游玩时长" {
                    self.play_time = Some(v.clone());
                }
            }
        }
        if !is_polling_noise(&ev.tool) {
            let lane = classify_swimlane_event(ev);
            let label = short_swimlane_label(ev);
            match ev.phase {
                StreamPhase::Started => {
                    push_ring(
                        &mut self.swimlanes,
                        SwimlaneSpan {
                            id: ev.id,
                            lane,
                            label,
                            tool: ev.tool.clone(),
                            started_at: ev.timestamp.clone(),
                            duration_ms: 0,
                            status: "running".into(),
                        },
                        36,
                    );
                }
                StreamPhase::Finished | StreamPhase::Failed => {
                    let st = if ev.phase == StreamPhase::Failed {
                        "failed"
                    } else {
                        "done"
                    };
                    if let Some(existing) = self
                        .swimlanes
                        .iter_mut()
                        .rev()
                        .find(|s| s.status == "running" && s.tool == ev.tool)
                    {
                        existing.lane = lane;
                        existing.duration_ms = ev.duration_ms.max(1);
                        existing.status = st.into();
                        if !label.is_empty() {
                            existing.label = label;
                        }
                    } else {
                        push_ring(
                            &mut self.swimlanes,
                            SwimlaneSpan {
                                id: ev.id,
                                lane,
                                label,
                                tool: ev.tool.clone(),
                                started_at: ev.timestamp.clone(),
                                duration_ms: ev.duration_ms.max(1),
                                status: st.into(),
                            },
                            36,
                        );
                    }
                }
            }
        }

        if ev.phase != StreamPhase::Started {
            let has_explicit_mission = ev
                .telemetry
                .as_ref()
                .and_then(|p| p.mission_update.as_ref())
                .is_some();
            if !has_explicit_mission
                && let Some(active) = self
                    .missions
                    .iter_mut()
                    .find(|m| m.status == MissionStatus::InProgress)
            {
                active.ops_count = active.ops_count.saturating_add(1);
                active.updated_at = Some(ev.timestamp.clone());
            }
        }
    }

    pub fn active_mission(&self) -> Option<&MissionItem> {
        self.missions
            .iter()
            .find(|m| m.status == MissionStatus::InProgress)
            .or_else(|| self.missions.first())
    }

    pub fn apply_mission_update(&mut self, upd: &MissionUpdate, timestamp: &str) {
        if let Some(ref full_tasks) = upd.tasks {
            let mut next: Vec<MissionItem> = Vec::with_capacity(full_tasks.len().min(24));
            for item in full_tasks.iter().take(24) {
                let mut cloned = item.clone();
                let stripped = strip_leading_mission_glyphs(&cloned.title).trim();
                if !stripped.is_empty() {
                    cloned.title = stripped.to_owned();
                }
                if cloned.started_at.is_empty() {
                    cloned.started_at = timestamp.to_owned();
                }
                // Never allow a task whose title explicitly says paused/retrying/blocked to display `✓` Done
                if cloned.status == MissionStatus::Done && looks_paused_or_retrying_title(&cloned.title) {
                    cloned.status = MissionStatus::Blocked;
                }
                let key = mission_dedupe_key(&cloned.title);
                let prev_match = self
                    .missions
                    .iter()
                    .find(|m| mission_dedupe_key(&m.title) == key);
                if let Some(prev) = prev_match {
                    if cloned.ops_count == 0 {
                        cloned.ops_count = prev.ops_count;
                        cloned.started_at = prev.started_at.clone();
                    }
                    // Freeze immutable `task_id -> title` for already-Done tasks so concurrent agents
                    // never flip-flop completed checklist titles (e.g. P0D rewritten 6x in 2 minutes)
                    // or overwrite a completed task with a sibling task's description (e.g. P95C <- P94).
                    if key.starts_with("code:") {
                        let prev_body = mission_body_text(&prev.title);
                        let new_body = mission_body_text(&cloned.title);
                        let done_freeze = prev.status == MissionStatus::Done
                            && cloned.status == MissionStatus::Done
                            && prev_body.chars().count() >= 4;
                        let cross_code_collision = !new_body.is_empty()
                            && new_body.chars().count() >= 6
                            && prev_body != new_body
                            && prev_body.chars().count() >= 4
                            && self.missions.iter().any(|other| {
                                let okey = mission_dedupe_key(&other.title);
                                okey.starts_with("code:")
                                    && okey != key
                                    && mission_body_text(&other.title) == new_body
                            });
                        if done_freeze || cross_code_collision {
                            cloned.title = prev.title.clone();
                        }
                    }
                }
                if let Some(pos) = next
                    .iter()
                    .position(|existing| mission_dedupe_key(&existing.title) == key)
                {
                    if !(key.starts_with("code:")
                        && next[pos].status == MissionStatus::Done
                        && cloned.status == MissionStatus::Done
                        && mission_body_text(&next[pos].title).chars().count() >= 4)
                    {
                        next[pos] = cloned;
                    }
                } else {
                    next.push(cloned);
                }
            }
            // Preserve deterministic order for already-Done tasks so concurrent syncs never flip-flop
            // completed milestones (e.g. P52G / P99 swapping positions every minute).
            let prev_done_rank: std::collections::HashMap<String, usize> = self
                .missions
                .iter()
                .filter(|m| m.status == MissionStatus::Done)
                .enumerate()
                .map(|(i, m)| (mission_dedupe_key(&m.title), i))
                .collect();
            let status_rank = |st: MissionStatus| -> u8 {
                match st {
                    MissionStatus::InProgress => 0,
                    MissionStatus::Pending => 1,
                    MissionStatus::Blocked => 2,
                    MissionStatus::Done => 3,
                }
            };
            let mut indexed: Vec<(usize, MissionItem)> = next.into_iter().enumerate().collect();
            indexed.sort_by(|(ia, a), (ib, b)| {
                let sa = status_rank(a.status);
                let sb = status_rank(b.status);
                if sa != sb {
                    return sa.cmp(&sb);
                }
                if a.status == MissionStatus::Done {
                    let ra = prev_done_rank.get(&mission_dedupe_key(&a.title));
                    let rb = prev_done_rank.get(&mission_dedupe_key(&b.title));
                    match (ra, rb) {
                        (Some(xa), Some(xb)) => return xa.cmp(xb),
                        (Some(_), None) => return std::cmp::Ordering::Less,
                        (None, Some(_)) => return std::cmp::Ordering::Greater,
                        (None, None) => {}
                    }
                }
                ia.cmp(ib)
            });
            self.missions = indexed.into_iter().map(|(_, m)| m).collect();
        }

        if let Some(ref title) = upd.title {
            let clean = strip_leading_mission_glyphs(title).trim();
            if !clean.is_empty() {
                let had_full_tasks = upd.tasks.is_some();
                let mut new_status = upd.status.unwrap_or(MissionStatus::InProgress);
                if new_status == MissionStatus::Done && looks_paused_or_retrying_title(clean) {
                    new_status = MissionStatus::Blocked;
                }
                let cat = upd
                    .category
                    .clone()
                    .unwrap_or_else(|| "主控任务".to_owned());
                let key = mission_dedupe_key(clean);
                let incoming_is_coded = key.starts_with("code:");
                // When a full `tasks` snapshot was ALREADY provided in this same update and already has
                // an explicit active/blocked entry (and the accompanying `title` is just an uncoded HUD
                // status line), do not clobber or duplicate the structured task list.
                let skip_uncoded_companion = had_full_tasks
                    && !incoming_is_coded
                    && self
                        .missions
                        .iter()
                        .any(|m| m.status == MissionStatus::InProgress || m.status == MissionStatus::Blocked);
                if !skip_uncoded_companion {
                    if let Some(idx) = self
                        .missions
                        .iter()
                        .position(|m| mission_dedupe_key(&m.title) == key)
                    {
                        if new_status == MissionStatus::InProgress && !had_full_tasks {
                            for (i, m) in self.missions.iter_mut().enumerate() {
                                if i != idx && m.status == MissionStatus::InProgress {
                                    m.status = if looks_paused_or_retrying_title(&m.title) {
                                        MissionStatus::Blocked
                                    } else {
                                        MissionStatus::Done
                                    };
                                    m.updated_at = Some(timestamp.to_owned());
                                }
                            }
                        }
                        let m = &mut self.missions[idx];
                        m.title = clean.to_owned();
                        m.status = new_status;
                        if upd.detail.is_some() {
                            m.detail = upd.detail.clone();
                        }
                        if upd.progress_pct.is_some() {
                            m.progress_pct = upd.progress_pct;
                        }
                        m.updated_at = Some(timestamp.to_owned());
                    } else {
                        if new_status == MissionStatus::InProgress && !had_full_tasks {
                            for m in &mut self.missions {
                                if m.status == MissionStatus::InProgress {
                                    // Never falsely mark a paused/retrying task OR a structured coded task
                                    // (`D179`, `P103`) as `✓ Done` just because an uncoded HUD line arrived!
                                    let prev_coded = mission_dedupe_key(&m.title).starts_with("code:");
                                    m.status = if looks_paused_or_retrying_title(&m.title) {
                                        MissionStatus::Blocked
                                    } else if prev_coded && !incoming_is_coded {
                                        MissionStatus::Pending
                                    } else {
                                        MissionStatus::Done
                                    };
                                    m.updated_at = Some(timestamp.to_owned());
                                }
                            }
                        }
                        let id = format!("m-{}", self.missions.len() + 1);
                        self.missions.insert(
                            0,
                            MissionItem {
                                id,
                                title: clean.to_owned(),
                                category: cat,
                                status: new_status,
                                detail: upd.detail.clone(),
                                progress_pct: upd.progress_pct,
                                started_at: timestamp.to_owned(),
                                updated_at: Some(timestamp.to_owned()),
                                ops_count: 0,
                            },
                        );
                        if self.missions.len() > 24 {
                            self.missions.truncate(24);
                        }
                    }
                }
            }
        } else if let Some(st) = upd.status {
            if let Some(active) = self
                .missions
                .iter_mut()
                .find(|m| m.status == MissionStatus::InProgress)
            {
                active.status = st;
                if upd.detail.is_some() {
                    active.detail = upd.detail.clone();
                }
                if upd.progress_pct.is_some() {
                    active.progress_pct = upd.progress_pct;
                }
                active.updated_at = Some(timestamp.to_owned());
            }
        }
    }

    pub fn apply_patch(&mut self, p: &LiveTelemetryPatch, source_tool: &str) {
        if let Some(ref v) = p.game_version { self.game_version = Some(v.clone()); }
        if let Some(ref v) = p.play_time { self.play_time = Some(v.clone()); }
        if let Some(ref v) = p.surface { self.surface = Some(v.clone()); }
        if let Some(v) = p.power_mw {
            self.power_mw = Some(v);
            push_ring(&mut self.power_history_mw, v, 24);
        }
        if let Some(v) = p.power_cons_mw { self.power_cons_mw = Some(v); }
        if let Some(v) = p.power_max_mw { self.power_max_mw = Some(v); }
        if let Some(v) = p.power_sat_pct { self.power_sat_pct = Some(v); }
        if let Some(v) = p.power_load_pct { self.power_load_pct = Some(v); }
        if let Some(v) = p.power_warnings { self.power_warnings = v; }
        if let Some(v) = p.stalled_boilers { self.stalled_boilers = v; }
        if p.clear_research == Some(true) {
            self.research_name = None;
            self.research_pct = Some(0.0);
            self.research_rate = Some(0.0);
        }
        if let Some(ref v) = p.research_name { self.research_name = Some(v.clone()); }
        if let Some(v) = p.research_pct { self.research_pct = Some(v); }
        if let Some(v) = p.research_rate { self.research_rate = Some(v); }
        if let Some(v) = p.research_done {
            if v > 0 || self.research_done.is_none() {
                self.research_done = Some(v);
            }
        }
        if let Some(v) = p.research_total { self.research_total = Some(v); }
        if let Some(ref v) = p.research_queue { self.research_queue = v.clone(); }
        if let Some(v) = p.machines_working { self.machines_working = Some(v); }
        if let Some(v) = p.machines_total {
            self.machines_total = Some(v);
            if v > 0
                && let Some(w) = self.machines_working
            {
                push_ring(&mut self.active_ratio_history_pct, (w as f64 / v as f64) * 100.0, 24);
            }
        }
        if let Some(v) = p.machines_stalled { self.machines_stalled = Some(v); }
        if let Some(v) = p.ghosts { self.ghosts = Some(v); }
        if let Some(v) = p.damaged { self.damaged = Some(v); }
        if let Some(ref v) = p.agent_name { self.agent_name = Some(v.clone()); }
        if let Some(v) = p.agent_x { self.agent_x = Some(v); }
        if let Some(v) = p.agent_y { self.agent_y = Some(v); }
        if let Some(v) = p.agent_hp { self.agent_hp = Some(v); }
        if let Some(v) = p.agent_max_hp { self.agent_max_hp = Some(v); }
        if let Some(ref v) = p.agent_state { self.agent_state = Some(v.clone()); }
        if let Some(ref v) = p.agent_task { self.agent_task = Some(v.clone()); }
        if let Some(v) = p.inv_used { self.inv_used = Some(v); }
        if let Some(v) = p.inv_total { self.inv_total = Some(v); }
        if let Some(ref v) = p.top_backpack { self.top_backpack = v.clone(); }
        if let Some(ref v) = p.top_production { self.top_production = v.clone(); }
        if let Some(ref v) = p.top_fluids { self.top_fluids = v.clone(); }
        if let Some(ref v) = p.deficits { self.deficits = v.clone(); }
        if let Some(ref v) = p.power_producers { self.power_producers = v.clone(); }
        if let Some(ref v) = p.power_consumers { self.power_consumers = v.clone(); }
        if let Some(ref v) = p.health_issues { self.health_issues = v.clone(); }
        if p.clear_alert == Some(true) {
            if self.alert_source.as_deref() == Some(source_tool) || source_tool == "factory_health_check" {
                self.alert_banner = None;
                self.alert_source = None;
            }
        }
        if let Some(ref a) = p.alert_banner {
            self.alert_banner = Some(a.clone());
            self.alert_source = Some(source_tool.to_owned());
        }
        if let Some(ref mu) = p.mission_update {
            let ts = self
                .last_timestamp
                .clone()
                .unwrap_or_else(|| "--:--:--".into());
            self.apply_mission_update(mu, &ts);
        }
    }

    pub fn success_rate_pct(&self) -> f64 {
        if self.total_calls == 0 {
            100.0
        } else {
            ((self.total_calls.saturating_sub(self.failed_calls) as f64) / self.total_calls as f64) * 100.0
        }
    }
}

/// Wire snapshot received by the Rune WASM web deck on SSE `event: init` / `GET /obs/state`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ObsInitWire {
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub stage_2d: Option<VisualPayload>,
    #[serde(default)]
    pub visual: Option<VisualPayload>,
    #[serde(default)]
    pub telemetry: LiveTelemetryState,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn research_done_ignores_transient_zero_overwrite() {
        let mut st = LiveTelemetryState::default();
        st.apply_patch(
            &LiveTelemetryPatch {
                research_done: Some(95),
                ..Default::default()
            },
            "research_status",
        );
        assert_eq!(st.research_done, Some(95));
        st.apply_patch(
            &LiveTelemetryPatch {
                research_done: Some(0),
                ..Default::default()
            },
            "research_status",
        );
        assert_eq!(st.research_done, Some(95));
    }

    #[test]
    fn mission_updates_dedupe_by_task_code_prefix() {
        let mut st = LiveTelemetryState::default();
        st.apply_mission_update(
            &MissionUpdate {
                tasks: Some(vec![
                    MissionItem {
                        id: "1".into(),
                        title: "P52G 用虚影扩建".into(),
                        category: "主控任务".into(),
                        status: MissionStatus::Done,
                        detail: None,
                        progress_pct: None,
                        started_at: String::new(),
                        updated_at: None,
                        ops_count: 0,
                    },
                    MissionItem {
                        id: "2".into(),
                        title: "P52G 仅用虚影扩建".into(),
                        category: "主控任务".into(),
                        status: MissionStatus::Done,
                        detail: None,
                        progress_pct: None,
                        started_at: String::new(),
                        updated_at: None,
                        ops_count: 0,
                    },
                ]),
                ..Default::default()
            },
            "04:40:00",
        );
        assert_eq!(st.missions.len(), 1);
        st.apply_mission_update(
            &MissionUpdate {
                title: Some("P52G 更新描述".into()),
                status: Some(MissionStatus::Done),
                ..Default::default()
            },
            "04:41:00",
        );
        assert_eq!(st.missions.len(), 1);
        assert_eq!(st.missions[0].title, "P52G 更新描述");
    }

    #[test]
    fn turret_placement_classifies_into_defense_swimlane() {
        let turret_ev = StreamEvent {
            id: 1,
            timestamp: "05:37:00".into(),
            phase: StreamPhase::Finished,
            source: "mcp".into(),
            tool: "ai_place".into(),
            category: "AI 建造".into(),
            narration: "AI 工程师放置了 机枪炮塔 ×4（120 ms）".into(),
            duration_ms: 120,
            visual_kind: None,
            visual_text: None,
            visual: None,
            blueprint_string: None,
            metrics: vec![],
            telemetry: None,
        };
        assert_eq!(classify_swimlane_event(&turret_ev), 4);
        let belt_ev = StreamEvent {
            narration: "AI 工程师放置了 传送带 ×8（45 ms）".into(),
            ..turret_ev.clone()
        };
        assert_eq!(classify_swimlane_event(&belt_ev), 1);

        // Started -> Finished must update existing running span's lane (e.g. 0-op blueprint -> lane 2, turret -> lane 4)
        let mut st = LiveTelemetryState::default();
        let bp_start = StreamEvent {
            id: 10,
            phase: StreamPhase::Started,
            tool: "ai_build_blueprint".into(),
            narration: "正在按蓝图施工...".into(),
            ..turret_ev.clone()
        };
        st.apply_event(&bp_start);
        assert_eq!(st.swimlanes.back().unwrap().lane, 1);
        let bp_noop_fin = StreamEvent {
            id: 11,
            phase: StreamPhase::Finished,
            tool: "ai_build_blueprint".into(),
            narration: "蓝图「工程蓝图」核验完成（均已就位，无需补建，145 ms）".into(),
            duration_ms: 145,
            ..turret_ev.clone()
        };
        st.apply_event(&bp_noop_fin);
        assert_eq!(st.swimlanes.back().unwrap().lane, 2);
        assert_eq!(st.swimlanes.back().unwrap().label, "蓝图核验");
    }

    #[test]
    fn completed_mission_titles_stay_frozen_against_concurrent_rewrites() {
        let mut st = LiveTelemetryState::default();
        let mk = |id: &str, title: &str, status: MissionStatus| MissionItem {
            id: id.into(),
            title: title.into(),
            category: "主控任务".into(),
            status,
            detail: None,
            progress_pct: None,
            started_at: String::new(),
            updated_at: None,
            ops_count: 0,
        };
        st.apply_mission_update(
            &MissionUpdate {
                tasks: Some(vec![
                    mk("1", "P94 商城39台组装机升二级", MissionStatus::Done),
                    mk("2", "P95C 炼油厂一次性装料", MissionStatus::Done),
                    mk("3", "P0D 清理东北弹药线挡路树木", MissionStatus::Done),
                    mk("4", "P95B 为炼油厂准备齿轮", MissionStatus::InProgress),
                ]),
                ..Default::default()
            },
            "05:45:00",
        );
        // Concurrent noisy sync tries to reword P0D, copy P94's title onto P95C and P95B
        st.apply_mission_update(
            &MissionUpdate {
                tasks: Some(vec![
                    mk("1", "P94 商城39台组装机升二级", MissionStatus::Done),
                    mk("2", "P95C 商城39台组装机升二级", MissionStatus::Done),
                    mk("3", "P0D 东北炮塔弹药线补树开路", MissionStatus::Done),
                    mk("4", "P95B 商城39台组装机升二级", MissionStatus::InProgress),
                ]),
                ..Default::default()
            },
            "05:46:00",
        );
        assert_eq!(st.missions[0].title, "P95B 为炼油厂准备齿轮");
        assert_eq!(st.missions[1].title, "P94 商城39台组装机升二级");
        assert_eq!(st.missions[2].title, "P95C 炼油厂一次性装料");
        assert_eq!(st.missions[3].title, "P0D 清理东北弹药线挡路树木");

        // Reversing Done task order in a later sync must NOT flip-flop previously established order
        st.apply_mission_update(
            &MissionUpdate {
                tasks: Some(vec![
                    mk("1", "P0D 清理东北弹药线挡路树木", MissionStatus::Done),
                    mk("2", "P95C 炼油厂一次性装料", MissionStatus::Done),
                    mk("3", "P94 商城39台组装机升二级", MissionStatus::Done),
                ]),
                ..Default::default()
            },
            "05:47:00",
        );
        assert_eq!(st.missions[0].title, "P94 商城39台组装机升二级");
        assert_eq!(st.missions[1].title, "P95C 炼油厂一次性装料");
        assert_eq!(st.missions[2].title, "P0D 清理东北弹药线挡路树木");
    }

    #[test]
    fn paused_or_retrying_coded_mission_never_duplicates_or_marks_done() {
        let mut st = LiveTelemetryState::default();
        let mk = |id: &str, title: &str, status: MissionStatus| MissionItem {
            id: id.into(),
            title: title.into(),
            category: "主控任务".into(),
            status,
            detail: None,
            progress_pct: None,
            started_at: String::new(),
            updated_at: None,
            ops_count: 0,
        };
        // Full tasks list with D179 retrying + companion HUD text must NOT duplicate D179 or mark it Done!
        st.apply_mission_update(
            &MissionUpdate {
                title: Some("D179 远端采集区冷启动（重试中）".into()),
                status: Some(MissionStatus::InProgress),
                tasks: Some(vec![
                    mk("1", "D179 远端采集区冷启动（重试中）", MissionStatus::InProgress),
                    mk("2", "P52G 仅用虚影扩建", MissionStatus::Done),
                ]),
                ..Default::default()
            },
            "07:13:00",
        );
        assert_eq!(st.missions.len(), 2);
        assert_eq!(st.missions[0].status, MissionStatus::InProgress);

        // Switching to an uncoded HUD note while D179 is retrying must move D179 to Blocked, NOT Done!
        st.apply_mission_update(
            &MissionUpdate {
                title: Some("排查机器人守卫区域".into()),
                status: Some(MissionStatus::InProgress),
                ..Default::default()
            },
            "07:14:00",
        );
        let d179 = st
            .missions
            .iter()
            .find(|m| m.title.contains("D179"))
            .expect("D179 present");
        assert_eq!(d179.status, MissionStatus::Blocked);

        // Even if a noisy tasks sync tries to mark a paused D179 as Done, downgrade to Blocked!
        st.apply_mission_update(
            &MissionUpdate {
                tasks: Some(vec![
                    mk("1", "D179 远端采集区冷启动（已暂停）", MissionStatus::Done),
                    mk("2", "P52G 仅用虚影扩建", MissionStatus::Done),
                ]),
                ..Default::default()
            },
            "07:15:00",
        );
        let d179_after = st
            .missions
            .iter()
            .find(|m| m.title.contains("D179"))
            .expect("D179 still present");
        assert_eq!(d179_after.status, MissionStatus::Blocked);
    }

    #[test]
    fn merge_preserving_valid_keeps_metrics_across_hot_upgrade_empty_init() {
        let mut st = LiveTelemetryState::default();
        st.total_calls = 420;
        st.power_mw = Some(9.42);
        st.machines_working = Some(120);
        st.machines_total = Some(448);
        st.agent_x = Some(9.5);
        st.agent_y = Some(18.5);
        st.research_name = Some("physical-projectile-damage-4".into());
        st.research_pct = Some(67.9);
        st.deficits = vec!["copper-plate -12/m".into()];

        // Empty init snapshot from a freshly restarted OBS server must NOT wipe live metrics!
        st.merge_preserving_valid(LiveTelemetryState::default());
        assert_eq!(st.total_calls, 420);
        assert_eq!(st.power_mw, Some(9.42));
        assert_eq!(st.machines_working, Some(120));
        assert_eq!(st.machines_total, Some(448));
        assert_eq!(st.agent_x, Some(9.5));
        assert_eq!(st.research_pct, Some(67.9));
        assert_eq!(st.deficits, vec!["copper-plate -12/m"]);

        // Partial incoming update (e.g. only new research_pct after restart) updates research without zeroing power/machines!
        let mut partial = LiveTelemetryState::default();
        partial.total_calls = 5;
        partial.research_name = Some("physical-projectile-damage-4".into());
        partial.research_pct = Some(71.2);
        st.merge_preserving_valid(partial);
        assert_eq!(st.research_pct, Some(71.2));
        assert_eq!(st.power_mw, Some(9.42));
        assert_eq!(st.machines_total, Some(448));
    }

    #[test]
    fn mission_dedupe_normalizes_leading_glyphs_and_cjk_colon() {
        assert_eq!(mission_dedupe_key("✓ P52G 机器人指令平台扩建"), "code:P52G");
        assert_eq!(mission_dedupe_key("▶ P52G：机器人指令平台扩建"), "code:P52G");
        assert_eq!(mission_dedupe_key("[P52G] 机器人指令平台扩建"), "code:P52G");
        assert_eq!(mission_dedupe_key("P52G 机器人指令平台扩建"), "code:P52G");

        let mut st = LiveTelemetryState::default();
        let mk = |id: &str, title: &str, status: MissionStatus| MissionItem {
            id: id.into(),
            title: title.into(),
            category: "主控任务".into(),
            status,
            detail: None,
            progress_pct: None,
            started_at: String::new(),
            updated_at: None,
            ops_count: 0,
        };
        st.apply_mission_update(
            &MissionUpdate {
                tasks: Some(vec![
                    mk("1", "✓ P52G 机器人指令平台扩建", MissionStatus::Done),
                    mk("2", "P52G：仅用幽灵蓝图扩建", MissionStatus::Done),
                    mk("3", "▶ P109C 清理煤堵采矿机", MissionStatus::InProgress),
                ]),
                ..Default::default()
            },
            "08:36:00",
        );
        assert_eq!(st.missions.len(), 2, "duplicate ✓ P52G + P52G： must collapse to 1 row");
        assert_eq!(st.missions[0].title, "P109C 清理煤堵采矿机");
        assert_eq!(st.missions[1].title, "P52G 机器人指令平台扩建");
    }

    #[test]
    fn defense_swimlane_captures_turret_inspections_and_defense_missions() {
        let mk_ev = |tool: &str, narration: &str| StreamEvent {
            id: 1,
            timestamp: "10:39:00".into(),
            phase: StreamPhase::Finished,
            source: "mcp".into(),
            tool: tool.into(),
            category: "主控任务".into(),
            narration: narration.into(),
            duration_ms: 60,
            visual_kind: None,
            visual_text: None,
            visual: None,
            blueprint_string: None,
            metrics: Vec::new(),
            telemetry: None,
        };
        assert_eq!(
            classify_swimlane_event(&mk_ev("ai_hud", "主控任务：P112 原油田炮塔防线补强（60 ms）")),
            4
        );
        assert_eq!(
            classify_swimlane_event(&mk_ev("inspect_entity", "深度检查 机枪炮塔 (66, -37)（84 ms）")),
            4
        );
        assert_eq!(
            classify_swimlane_event(&mk_ev("ai_fetch_items", "取货 黄弹匣 ×50 + 维修包 ×20")),
            4
        );
        assert_eq!(
            classify_swimlane_event(&mk_ev("inspect_entity", "深度检查 组装机 (10, 10)")),
            0
        );
    }
}
