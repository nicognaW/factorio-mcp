//! Cross-process live activity feed (`live-events.jsonl`) and Chinese live narration
//! so external stdio MCP clients (Claude Desktop, Cursor, Claude Code) automatically
//! drive the Rune GUI Stream Stage in real time for livestreaming / OBS capture.

use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::Local;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::blueprint as bp;
use crate::config::AppConfig;
use crate::tools::ToolOutput;

const MAX_FEED_BYTES: u64 = 512 * 1024;
static SEQ: AtomicU64 = AtomicU64::new(1);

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
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum VisualPayload {
    Blueprint(BlueprintVisual),
    Map(MapVisual),
    Health(HealthVisual),
    Bom(BomVisual),
    Helmod(HelmodVisual),
    Summary { items: Vec<(String, String)> },
}

/// Extract a 2D BlueprintVisual from a decoded Factorio blueprint JSON object.
pub fn blueprint_visual_from_obj(obj: &Value) -> Option<BlueprintVisual> {
    if bp::kind_of(obj).ok()? != "blueprint" {
        return None;
    }
    let body = obj.get("blueprint")?.as_object()?;
    let ents = body.get("entities").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
    let tiles = body.get("tiles").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
    let v1 = body
        .get("version")
        .and_then(Value::as_u64)
        .is_some_and(|v| v > 0 && v < bp::DEFAULT_VERSION);
    let bb = bp::bounding_box(ents, tiles, None, v1)?;
    let left = bb.left.floor() as f32;
    let top = bb.top.floor() as f32;
    let mut canvas_ents = Vec::with_capacity(ents.len().min(600));
    for e in ents.iter().take(600) {
        let Some(name) = e.get("name").and_then(Value::as_str) else {
            continue;
        };
        let px = e.pointer("/position/x").and_then(Value::as_f64).unwrap_or(0.0) as f32;
        let py = e.pointer("/position/y").and_then(Value::as_f64).unwrap_or(0.0) as f32;
        let mut dir = e.get("direction").and_then(Value::as_i64).unwrap_or(0);
        if v1 {
            dir *= 2;
        }
        let (mut ew, mut eh) = bp::entity_size(name, None);
        if dir == 4 || dir == 12 {
            std::mem::swap(&mut ew, &mut eh);
        }
        canvas_ents.push(CanvasEntity {
            name: name.to_owned(),
            x: (px - ew as f32 / 2.0) - left,
            y: (py - eh as f32 / 2.0) - top,
            w: ew as f32,
            h: eh as f32,
            dir,
            recipe: e.get("recipe").and_then(Value::as_str).map(ToOwned::to_owned),
        });
    }
    let sum = bp::summarize(obj, 2, None).ok();
    let mut bom = Vec::new();
    if let Some(bm) = sum
        .as_ref()
        .and_then(|s| s.get("bill_of_materials_approx"))
        .and_then(Value::as_object)
    {
        for (k, v) in bm {
            if let Some(n) = v.as_u64() {
                bom.push((k.clone(), n));
            }
        }
    }
    Some(BlueprintVisual {
        label: body
            .get("label")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or("未命名蓝图")
            .to_owned(),
        width: bb.width.max(1),
        height: bb.height.max(1),
        left,
        top,
        entities: canvas_ents,
        bom,
    })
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
}

pub fn live_events_path() -> PathBuf {
    AppConfig::config_file_path()
        .parent()
        .map(|p| p.join("live-events.jsonl"))
        .unwrap_or_else(|| PathBuf::from("live-events.jsonl"))
}

pub fn next_event_id() -> u64 {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed) & 0xFFFF;
    (ms << 16) | seq
}

pub fn append_event(ev: &StreamEvent) {
    let path = live_events_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(meta) = fs::metadata(&path)
        && meta.len() > MAX_FEED_BYTES
    {
        let _ = fs::write(&path, b"");
    }
    if let Ok(line) = serde_json::to_string(ev)
        && let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path)
    {
        let _ = writeln!(f, "{line}");
    }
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

fn file_dev_ino(meta: &fs::Metadata) -> Option<(u64, u64)> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some((meta.dev(), meta.ino()))
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        None
    }
}

fn first_chunk_fingerprint(path: &std::path::Path) -> Option<u64> {
    use std::io::Read;
    let mut f = fs::File::open(path).ok()?;
    let mut buf = [0u8; 256];
    let n = f.read(&mut buf).ok()?;
    if n == 0 {
        return None;
    }
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in &buf[..n] {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    Some(h)
}

/// Rotation- and partial-write-safe tailer for `live-events.jsonl`.
///
/// Handles file truncation, fast truncation+refill (via first-chunk fingerprint),
/// inode replacement (atomic rename), and partial lines that do not end with `\n` yet.
#[derive(Debug, Clone)]
pub struct StreamFeedTailer {
    path: PathBuf,
    offset: u64,
    dev_ino: Option<(u64, u64)>,
    head_fp: Option<u64>,
}

impl StreamFeedTailer {
    pub fn new(path: PathBuf, start_at_end: bool) -> Self {
        let (offset, dev_ino, head_fp) = if let Ok(meta) = fs::metadata(&path) {
            let off = if start_at_end { meta.len() } else { 0 };
            (off, file_dev_ino(&meta), first_chunk_fingerprint(&path))
        } else {
            (0, None, None)
        };
        Self {
            path,
            offset,
            dev_ino,
            head_fp,
        }
    }

    pub fn from_live_path(start_at_end: bool) -> Self {
        Self::new(live_events_path(), start_at_end)
    }

    pub fn poll(&mut self) -> Vec<StreamEvent> {
        let Ok(meta) = fs::metadata(&self.path) else {
            self.offset = 0;
            self.dev_ino = None;
            self.head_fp = None;
            return Vec::new();
        };
        let len = meta.len();
        let cur_id = file_dev_ino(&meta);
        let cur_fp = if len > 0 {
            first_chunk_fingerprint(&self.path)
        } else {
            None
        };

        let rotated = (self.dev_ino.is_some() && cur_id != self.dev_ino)
            || len < self.offset
            || (self.head_fp.is_some() && cur_fp.is_some() && cur_fp != self.head_fp);
        if rotated {
            self.offset = 0;
        }
        self.dev_ino = cur_id;
        self.head_fp = cur_fp;

        if len <= self.offset {
            return Vec::new();
        }
        let Ok(mut f) = fs::File::open(&self.path) else {
            return Vec::new();
        };
        if f.seek(SeekFrom::Start(self.offset)).is_err() {
            return Vec::new();
        }
        let mut reader = BufReader::new(f);
        let mut out = Vec::new();
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) => break,
                Ok(n) => {
                    // Only advance past complete newline-terminated lines so concurrent partial writes
                    // are never skipped or corrupted.
                    if !line.ends_with('\n') {
                        break;
                    }
                    self.offset += n as u64;
                    if let Ok(ev) = serde_json::from_str::<StreamEvent>(line.trim()) {
                        out.push(ev);
                    }
                }
                Err(_) => break,
            }
        }
        out
    }
}

/// Read up to `max_events` most recent events from a `live-events.jsonl` file.
pub fn read_recent_events(path: &std::path::Path, max_events: usize) -> Vec<StreamEvent> {
    let Ok(f) = fs::File::open(path) else {
        return Vec::new();
    };
    let reader = BufReader::new(f);
    let mut ring = std::collections::VecDeque::with_capacity(max_events.min(512));
    for line in reader.lines().map_while(std::result::Result::ok) {
        if let Ok(ev) = serde_json::from_str::<StreamEvent>(line.trim()) {
            if ring.len() >= max_events {
                ring.pop_front();
            }
            ring.push_back(ev);
        }
    }
    ring.into_iter().collect()
}

/// Read any newly appended events from `live-events.jsonl` starting at `*offset`.
pub fn read_events_since(offset: &mut u64) -> Vec<StreamEvent> {
    let path = live_events_path();
    let Ok(meta) = fs::metadata(&path) else {
        return Vec::new();
    };
    let len = meta.len();
    if len < *offset {
        // File was rotated/truncated
        *offset = 0;
    }
    if len == *offset {
        return Vec::new();
    }
    let Ok(mut f) = fs::File::open(&path) else {
        return Vec::new();
    };
    if f.seek(SeekFrom::Start(*offset)).is_err() {
        return Vec::new();
    }
    let mut reader = BufReader::new(f);
    let mut out = Vec::new();
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(n) => {
                if !line.ends_with('\n') {
                    break;
                }
                *offset += n as u64;
                if let Ok(ev) = serde_json::from_str::<StreamEvent>(line.trim()) {
                    out.push(ev);
                }
            }
            Err(_) => break,
        }
    }
    out
}

pub fn current_feed_end_offset() -> u64 {
    fs::metadata(live_events_path()).map_or(0, |m| m.len())
}

pub fn build_start_event(source: &str, tool: &str, args: &Map<String, Value>) -> StreamEvent {
    let (category, narration) = narrate_start(tool, args);
    StreamEvent {
        id: next_event_id(),
        timestamp: Local::now().format("%H:%M:%S").to_string(),
        phase: StreamPhase::Started,
        source: source.to_owned(),
        tool: tool.to_owned(),
        category: category.to_owned(),
        narration,
        duration_ms: 0,
        visual_kind: None,
        visual_text: None,
        visual: None,
        blueprint_string: None,
        metrics: Vec::new(),
    }
}

pub fn build_finish_event(
    source: &str,
    tool: &str,
    args: &Map<String, Value>,
    duration_ms: u64,
    result: &crate::error::Result<ToolOutput>,
) -> StreamEvent {
    let (category, _) = narrate_start(tool, args);
    match result {
        Ok(out) => {
            let (narration, visual_kind, visual_text, visual, blueprint_string, metrics) =
                narrate_success(tool, out, duration_ms);
            StreamEvent {
                id: next_event_id(),
                timestamp: Local::now().format("%H:%M:%S").to_string(),
                phase: StreamPhase::Finished,
                source: source.to_owned(),
                tool: tool.to_owned(),
                category: category.to_owned(),
                narration,
                duration_ms,
                visual_kind,
                visual_text,
                visual,
                blueprint_string,
                metrics,
            }
        }
        Err(e) => StreamEvent {
            id: next_event_id(),
            timestamp: Local::now().format("%H:%M:%S").to_string(),
            phase: StreamPhase::Failed,
            source: source.to_owned(),
            tool: tool.to_owned(),
            category: category.to_owned(),
            narration: format!("操作受阻：{e}"),
            duration_ms,
            visual_kind: Some("error".into()),
            visual_text: Some(e.to_string()),
            visual: None,
            blueprint_string: None,
            metrics: vec![("耗时".into(), format!("{duration_ms} ms"))],
        },
    }
}

fn pos_label(args: &Map<String, Value>) -> String {
    if let Some(p) = args.get("position").and_then(Value::as_object)
        && let (Some(x), Some(y)) = (p.get("x").and_then(Value::as_f64), p.get("y").and_then(Value::as_f64))
    {
        return format!("({x:.0}, {y:.0})");
    }
    if let (Some(x), Some(y)) = (args.get("x").and_then(Value::as_f64), args.get("y").and_then(Value::as_f64)) {
        return format!("({x:.0}, {y:.0})");
    }
    "当前视口".into()
}

fn narrate_start(tool: &str, args: &Map<String, Value>) -> (&'static str, String) {
    match tool {
        "factorio_status" => ("工厂概览", "正在读取异星工厂全局状态与已加载模组...".into()),
        "factory_health_check" => ("工厂体检", "正在全图扫描停机设备、供电欠压、受损建筑与虚影积压...".into()),
        "render_map" => {
            let p = pos_label(args);
            let r = args.get("radius").and_then(Value::as_f64).unwrap_or(16.0);
            ("地图侦察", format!("正在侦察 {p} 周围 {r:.0} 格已探索区域并绘制战术图..."))
        }
        "find_resources" => {
            let p = pos_label(args);
            let ore = args.get("name").and_then(Value::as_str).unwrap_or("全部矿脉");
            ("矿脉勘探", format!("正在勘探 {p} 周围的 {ore}（仅限已探索区块）..."))
        }
        "find_entities" => {
            let ty = args.get("type").or_else(|| args.get("name")).and_then(Value::as_str).unwrap_or("建筑与设备");
            ("实体检索", format!("正在搜索已探索区域内的 {ty}..."))
        }
        "verify_entities" => {
            let cnt = args.get("expected").and_then(Value::as_array).map_or(0, Vec::len);
            ("批量核验", format!("正在按区块一次核验 {cnt} 个预期建筑的落位、朝向与配方..."))
        }
        "inspect_entity" => {
            let target = args
                .get("unit_number")
                .and_then(Value::as_i64)
                .map(|n| format!("#{n}"))
                .unwrap_or_else(|| pos_label(args));
            ("设备检查", format!("正在深度检查设备 {target} 的配方、库存、流体与电路信号..."))
        }
        "production_stats" => ("产量统计", "正在分析物品与流体的实时产能与消耗曲线...".into()),
        "power_networks" => ("电网分析", "正在读取电网发电功率、负载率与蓄电池储能...".into()),
        "research_status" => ("科研进度", "正在查看当前科技研究进度与可解锁科技树...".into()),
        "trains" => ("铁路调度", "正在检查火车站台容量与列车运行状态...".into()),
        "logistic_networks" => ("物流网络", "正在统计机器人数量与物流箱库存...".into()),
        "alerts" => ("游戏告警", "正在读取当前受袭、缺料与炮塔缺弹告警...".into()),
        "circuit_signals" => ("电路网络", format!("正在读取 {} 附近的红绿电路实时信号...", pos_label(args))),
        "ai_spawn" => {
            let dismiss = args.get("dismiss").and_then(Value::as_bool).unwrap_or(false);
            (
                "AI 工程师",
                if dismiss {
                    "正在收回 AI 工程师分身并归还背包物品...".into()
                } else {
                    "正在游戏世界中召唤独立 AI 工程师角色...".into()
                },
            )
        }
        "ai_status" => ("AI 工程师", "正在查看 AI 工程师的实时位置、队列与背包...".into()),
        "ai_hud" => {
            let txt = args.get("text").and_then(Value::as_str).unwrap_or("");
            let st = args.get("state").and_then(Value::as_str).unwrap_or("thinking");
            if txt.is_empty() {
                ("AI 状态", format!("AI 工程师更新头顶 HUD 状态：{st}"))
            } else {
                ("AI 状态", format!("AI 工程师头顶状态：{txt}"))
            }
        }
        "ai_camera" => {
            let follow = args.get("follow").and_then(Value::as_bool).unwrap_or(true);
            ("直播导播", if follow { "已开启远程镜头自动跟随 AI 工程师（聊天框输入 /follow-ai off 可解除）".into() } else { "已关闭镜头自动跟随，恢复自由视角".into() })
        }
        "ai_walk_to" => ("AI 行走", format!("AI 工程师正在双腿步行前往 {}（真实走路，零瞬移）...", pos_label(args))),
        "ai_mine" => ("AI 采集", format!("AI 工程师正在前往 {} 挥镐采集资源...", pos_label(args))),
        "ai_craft" => {
            let rec = args.get("recipe").and_then(Value::as_str).unwrap_or("物品");
            let cnt = args.get("count").and_then(Value::as_i64).unwrap_or(1);
            ("AI 手搓", format!("AI 工程师正在消耗背包原料手搓 {rec} ×{cnt}..."))
        }
        "ai_place" => {
            let cnt = args.get("entities").and_then(Value::as_array).map_or(1, Vec::len);
            ("AI 建造", format!("AI 工程师正在从自己背包取出并放置 {cnt} 个建筑..."))
        }
        "ai_rotate" => {
            let cnt = args.get("targets").and_then(Value::as_array).map_or(1, Vec::len);
            ("AI 旋转", format!("AI 工程师正在按 R 调整 {cnt} 个己方建筑朝向..."))
        }
        "ai_configure" => {
            let cnt = args.get("targets").and_then(Value::as_array).map_or(1, Vec::len);
            ("AI 配置", format!("AI 工程师正在原地配置 {cnt} 个己方建筑（限格/配方/过滤/分流优先级）..."))
        }
        "ai_repair" => {
            if let Some(r) = args.get("radius").and_then(Value::as_f64) {
                ("AI 维修", format!("AI 工程师正在消耗维修包巡检修复周围 {r:.0} 格内受损设施..."))
            } else {
                let cnt = args.get("targets").and_then(Value::as_array).map_or(1, Vec::len);
                ("AI 维修", format!("AI 工程师正在消耗背包维修包修复 {cnt} 处受损己方建筑..."))
            }
        }
        "ai_transfer" => {
            if args.get("radius").is_some() || args.get("targets").is_some() {
                ("AI 扫排装卸", "AI 工程师正在顺路批量收取成品并补给沿途缺煤设备...".into())
            } else {
                ("AI 装卸", "AI 工程师正在向设备装填燃料/原料或取出产物...".into())
            }
        }
        "ai_pickup" => ("AI 拾取", format!("AI 工程师正在 {} 按 F 拾取传送带/地面物资...", pos_label(args))),
        "ai_research" => {
            let tech = args.get("technology").and_then(Value::as_str).unwrap_or("科技");
            ("AI 科研", format!("AI 工程师正在排队研发科技：{tech}（消耗实验室真实科技包）..."))
        }
        "ai_wait" => ("AI 同步", "AI 工程师等待后台并行任务完成（走路/采矿/手搓）...".into()),
        "ai_cancel" => ("AI 取消", "AI 工程师取消当前后台任务...".into()),
        "factory_snapshot" => ("全局简报", "一帧汇总 AI 状态、瓶颈机器、产耗、电网、科研与最近矿脉...".into()),
        "find_build_site" => {
            let m = args.get("mode").and_then(Value::as_str).unwrap_or("area");
            ("几何选址", format!("正在已探索区域计算合法建厂点位（模式：{m}）..."))
        }
        "craft_plan" => {
            let tgt = args.get("item").or_else(|| args.get("recipe")).or_else(|| args.get("technology")).and_then(Value::as_str).unwrap_or("目标");
            ("配方规划", format!("递归展开 {tgt} 原料树、背包缺口与前置科技链..."))
        }
        "ai_place_ghosts" => ("AI 虚影规划", format!("AI 工程师正在 {} 放置蓝图虚影（仅虚影，由机器人或真实物品建造）...", pos_label(args))),
        "ai_order_deconstruct" => ("红图标记", "正在标记待工程机器人拆除的实体（公平 Alt+D，零瞬拆）...".into()),
        "ai_order_upgrade" => ("绿图升级", "正在标记待工程机器人升级的实体（公平 Alt+U，零免费升阶）...".into()),
        "ai_build_blueprint" => ("整图建造", "正在执行蓝图混合公平建造（机器人覆区下虚影 / 其余 TSP 背包实建）...".into()),
        "ai_wire" => ("电路连线", "AI 工程师正在连接/断开红绿电路线或铜线...".into()),
        "ai_fetch_items" => ("商城配货", "AI 工程师正在沿最短路径巡访商场箱子自动凑齐物料...".into()),
        "ai_maintenance_sweep" => ("急救巡检", "AI 工程师正在执行全厂 P0/P1 一键急救巡检（锅炉/炮塔/维修/清卡/清混带）...".into()),
        "plan_belt_route" => ("带路规划", "正在已探索区域计算 A* 传送带与地下带跳跃路线...".into()),
        "plan_pipe_route" => ("管路规划", "正在已探索区域计算 A* 流体管道与地下管路线...".into()),
        "plan_pole_route" => ("电网规划", "正在计算缺电设备最少电杆覆电与主网桥接方案...".into()),
        "plan_mining_outpost" => ("矿区编译", "正在为已探索矿脉编译高密度双排采矿阵与汇聚传送带...".into()),
        "diagnose_product" => {
            let item = args.get("item").or_else(|| args.get("product")).and_then(Value::as_str).unwrap_or("产品");
            ("断链溯源", format!("正在端到端逆向追溯 {item} 的供应链第一根因断点..."))
        }
        "diagnose_stalled_machines" => ("卡机体检", "正在一键诊断停工/缺料产线与商城组装机断供根因（未接料/反爪/混带/空道）...".into()),
        "audit_belt_network" => ("带网体检", "正在全图扫描对头带、孤立地下带、单车道混带与撞石断口...".into()),
        "audit_pipe_network" => ("管网体检", "正在扫描流体管段拓扑、可安全压缩地下管直段与断口/错向地下管...".into()),
        "audit_pollution" => ("污染预警", "正在扫描已探索污染云范围、产消速率、虫子进化度与受污染威胁的虫巢...".into()),
        "inspect_rail_network" => ("铁网巡检", "正在检查铁轨、信号灯颜色/闪烁故障、车站连通与列车无路/死锁...".into()),
        "trace_item_flow" => {
            let item = args.get("item").or_else(|| args.get("product")).and_then(Value::as_str).unwrap_or("物品");
            ("物流图追踪", format!("正在构建 {item} 从产线到终端的完整物理物流图与劫持/断点定位..."))
        }
        "ai_flush_belt" => ("原位清带", "AI 工程师正在沿传送带段定向拾除混杂异物（不拆带）...".into()),
        "ai_equip" => ("穿戴装备", "AI 工程师正在从背包穿戴护甲、武器、弹药或模块插件...".into()),
        "ai_use_item" => {
            let item = args.get("item").and_then(Value::as_str).unwrap_or("消耗品");
            ("使用道具", format!("AI 工程师正在公平使用/投掷背包中的「{item}」..."))
        }
        "ai_shoot" => ("开火交战", "AI 工程师正在使用已装备武器与射程内敌对目标交战（含低血安全撤停）...".into()),
        "scan_area_obstacles" => ("障碍勘察", "正在单次扫描扩大边界内的树木、岩石、悬崖与水域并按最短路径排序...".into()),
        "ai_clear_area" => ("批量清障", "AI 工程师正在执行单程无中断清障（机器人红图拆除 / 区域外 TSP 连续砍挖）...".into()),
        "prepare_mp_rejoin" => ("多人重连准备", "正在安全卸载动态事件钩子以便无头多人服观战/渲染客户端无阻重连...".into()),
        "blueprint_catalog" => ("黑盒目录", "正在查阅内置已验证标准化黑盒蓝图库...".into()),
        "blueprint_instantiate" => {
            let id = args.get("id").and_then(Value::as_str).unwrap_or("黑盒蓝图");
            ("实例化黑盒", format!("正在实例化内置黑盒蓝图「{id}」并换算世界坐标接口..."))
        }
        "place_from_inventory" => {
            let cnt = args
                .get("entities")
                .and_then(Value::as_array)
                .map_or(1, Vec::len);
            let dry = args.get("dry_run").and_then(Value::as_bool).unwrap_or(false);
            (
                "背包建造",
                if dry {
                    format!("正在预校验背包物品与可达范围（{cnt} 个建筑）...")
                } else {
                    format!("正在从玩家背包取出并逐个放置 {cnt} 个建筑（消耗真实物品，遵守手部距离）...")
                },
            )
        }
        "code_mode" => {
            let title = args
                .get("title")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or("公平模式 SDK 组合脚本");
            ("脚本编排", format!("正在沙盒中执行 Code Mode 脚本：{title}..."))
        }
        "blueprint_create" => {
            let lbl = args.get("label").and_then(Value::as_str).unwrap_or("新蓝图");
            let cnt = args.get("entities").and_then(Value::as_array).map_or(0, Vec::len);
            ("蓝图设计", format!("正在离线设计蓝图「{lbl}」（{cnt} 个实体），即将输出蓝图字符串..."))
        }
        "blueprint_decode" => ("蓝图解析", "正在解码蓝图字符串并生成 2D 工程图与物料清单...".into()),
        "blueprint_transform" => ("蓝图变换", "正在对蓝图执行旋转/镜像变换并重算对齐...".into()),
        "blueprint_capture" => ("蓝图捕获", format!("正在从 {} 附近的已探索区域捕获现有布局...", pos_label(args))),
        "blueprint_bom_compare" => ("缺料对比", "正在对比蓝图物料清单与游戏内物流网络库存...".into()),
        "blueprint_validate" => ("蓝图校验", "正在游戏内存中校验蓝图原型合法性与建造成本...".into()),
        "helmod_list_models" => ("Helmod 产线", "正在读取 Helmod 中的现有产线模型...".into()),
        "helmod_get_model" => ("Helmod 产线", "正在展开 Helmod 产线配方树与机器配比...".into()),
        "helmod_create_model" => ("Helmod 产线", "正在 Helmod 计算器中新建产线规划模型...".into()),
        "helmod_build_chain" => ("Helmod 产线", "正在 Helmod 中自动补全上游配方链与配平...".into()),
        "helmod_configure_recipe" => ("Helmod 产线", "正在调整 Helmod 配方机器等级、插件与信标...".into()),
        _ if tool.starts_with("helmod_") => ("Helmod 产线", format!("正在 Helmod 产线计算器中执行 {tool}...")),
        "map_tags" => ("地图标注", "正在读取地图上的玩家区域标注...".into()),
        "list_mods" | "read_mod_storage" => ("模组只读", "正在只读查询已安装模组数据...".into()),
        _ if tool.starts_with("library_") => ("本地蓝图库", format!("正在访问本地蓝图库（{tool}）...")),
        _ => ("数据查询", format!("正在执行 {tool}...")),
    }
}

type SuccessInfo = (
    String,
    Option<String>,
    Option<String>,
    Option<VisualPayload>,
    Option<String>,
    Vec<(String, String)>,
);

fn narrate_success(tool: &str, out: &ToolOutput, duration_ms: u64) -> SuccessInfo {
    let ToolOutput::Json(v) = out else {
        return (
            format!("{tool} 执行完成"),
            Some("text".into()),
            Some(out.to_pretty_string()),
            None,
            None,
            vec![("耗时".into(), format!("{duration_ms} ms"))],
        );
    };

    let mut metrics = Vec::new();
    match tool {
        "factorio_status" => {
            let ver = v.get("game_version").and_then(Value::as_str).unwrap_or("2.x");
            let pt = v.get("play_time").and_then(Value::as_str).unwrap_or("-");
            let mods = v.get("mods").and_then(Value::as_object).map_or(0, Map::len);
            let surfs = v.get("surfaces").and_then(Value::as_array).map_or(0, Vec::len);
            metrics.push(("版本".into(), ver.into()));
            metrics.push(("游玩时长".into(), pt.into()));
            metrics.push(("模组数".into(), format!("{mods}")));
            metrics.push(("表面数".into(), format!("{surfs}")));
            let mod_list = v
                .get("mods")
                .and_then(Value::as_object)
                .map(|m| {
                    m.iter()
                        .map(|(k, v)| format!("{k} {}", v.as_str().unwrap_or("")))
                        .collect::<Vec<_>>()
                        .join(" · ")
                })
                .unwrap_or_default();
            let surf_list = v
                .get("surfaces")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.get("name").and_then(Value::as_str))
                        .collect::<Vec<_>>()
                        .join(" · ")
                })
                .unwrap_or_default();
            (
                format!("已连接 Factorio {ver}（时长 {pt}，{mods} 个模组）"),
                Some("summary".into()),
                None,
                Some(VisualPayload::Summary {
                    items: vec![
                        ("游戏版本".into(), format!("Factorio {ver}")),
                        ("游玩时长".into(), pt.into()),
                        ("已加载模组".into(), mod_list),
                        ("活动表面".into(), surf_list),
                    ],
                }),
                None,
                metrics,
            )
        }
        "factory_health_check" => {
            let surf = v["surface"].as_str().unwrap_or("nauvis").to_owned();
            let total = v["machines"]["total"].as_i64().unwrap_or(0);
            let working = v["machines"]["working"].as_i64().unwrap_or(0);
            let stalled = v["machines"]["stalled"].as_i64().unwrap_or(0);
            let ghosts = v["construction_backlog"]["ghosts"].as_i64().unwrap_or(0);
            let damaged = v["damaged"]["total"].as_i64().unwrap_or(0);
            let pw_warn = v["power_warnings"].as_array().map_or(0, Vec::len);
            metrics.push(("运行中".into(), format!("{working}/{total}")));
            metrics.push(("停机设备".into(), format!("{stalled}")));
            metrics.push(("待建虚影".into(), format!("{ghosts}")));
            metrics.push(("受损建筑".into(), format!("{damaged}")));
            let mut issues = Vec::new();
            if let Some(arr) = v["machines"]["by_issue"].as_array() {
                for it in arr.iter().take(8) {
                    issues.push((
                        it["status"].as_str().unwrap_or("?").to_owned(),
                        it["count"].as_i64().unwrap_or(0),
                    ));
                }
            }
            (
                format!("工厂体检完成：运行 {working} 台，停机 {stalled} 台，受损 {damaged} 处"),
                Some("health".into()),
                None,
                Some(VisualPayload::Health(HealthVisual {
                    surface: surf,
                    total,
                    working,
                    stalled,
                    ghosts,
                    damaged,
                    power_warnings: pw_warn,
                    issues,
                })),
                None,
                metrics,
            )
        }
        "render_map" => {
            let w = v["width"].as_u64().unwrap_or(0) as usize;
            let h = v["height"].as_u64().unwrap_or(0) as usize;
            let ox = v["origin"]["x"].as_i64().unwrap_or(0);
            let oy = v["origin"]["y"].as_i64().unwrap_or(0);
            let surf = v["surface"].as_str().unwrap_or("nauvis").to_owned();
            let rows: Vec<String> = v["map"]
                .as_str()
                .unwrap_or("")
                .lines()
                .map(ToOwned::to_owned)
                .collect();
            let legend: Vec<(String, String)> = v["legend"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .filter_map(|s| s.split_once(" = "))
                        .map(|(k, name)| (k.trim().to_owned(), name.trim().to_owned()))
                        .collect()
                })
                .unwrap_or_default();
            metrics.push(("表面".into(), surf.clone()));
            metrics.push(("区域尺寸".into(), format!("{w}×{h}")));
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            (
                format!("已完成 {surf} 战术小地图侦察（{w}×{h} 格）"),
                Some("map".into()),
                None,
                Some(VisualPayload::Map(MapVisual {
                    surface: surf,
                    origin_x: ox,
                    origin_y: oy,
                    width: w,
                    height: h,
                    rows,
                    legend,
                })),
                None,
                metrics,
            )
        }
        "ai_walk_to" => {
            let arrived = v["arrived"].as_bool().unwrap_or(false);
            let px = v.pointer("/position/x").and_then(Value::as_f64).unwrap_or(0.0);
            let py = v.pointer("/position/y").and_then(Value::as_f64).unwrap_or(0.0);
            let dist = v["distance"].as_f64().unwrap_or(0.0);
            metrics.push(("状态".into(), if arrived { "已到达".into() } else { "停止".into() }));
            metrics.push(("当前位置".into(), format!("({px:.1}, {py:.1})")));
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            (
                if arrived {
                    format!("AI 工程师已步行抵达 ({px:.1}, {py:.1})（耗时 {duration_ms} ms）")
                } else {
                    format!("AI 工程师暂停在 ({px:.1}, {py:.1})，距目标还有 {dist:.1} 格")
                },
                Some("summary".into()),
                None,
                Some(VisualPayload::Summary {
                    items: vec![
                        ("到达状态".into(), if arrived { "已抵达目标".into() } else { "中途停止/受阻".into() }),
                        ("当前位置".into(), format!("({px:.1}, {py:.1})")),
                        ("剩余距离".into(), format!("{dist:.1} 格")),
                        ("步行耗时".into(), format!("{duration_ms} ms")),
                    ],
                }),
                None,
                metrics,
            )
        }
        "ai_mine" => {
            let tgt = v["target"].as_str().unwrap_or("目标");
            let gained = v["total_gained"].as_i64().unwrap_or(0);
            metrics.push(("采集目标".into(), tgt.into()));
            metrics.push(("本次收获".into(), format!("+{gained}")));
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            let mut items = vec![("目标".into(), tgt.into()), ("总收获".into(), format!("+{gained}"))];
            if let Some(g) = v.get("gained").and_then(Value::as_object) {
                for (k, n) in g {
                    items.push((k.clone(), format!("+{}", n.as_i64().unwrap_or(0))));
                }
            }
            (
                format!("AI 工程师完成采集 {tgt}，共收获 {gained} 件进背包"),
                Some("summary".into()),
                None,
                Some(VisualPayload::Summary { items }),
                None,
                metrics,
            )
        }
        "ai_craft" => {
            let rec = v["recipe"].as_str().unwrap_or("物品");
            let q = v["queued"].as_i64().unwrap_or(0);
            let done = v["completed"].as_bool().unwrap_or(false);
            metrics.push(("配方".into(), rec.into()));
            metrics.push(("数量".into(), format!("×{q}")));
            metrics.push(("状态".into(), if done { "已完成".into() } else { "制作中".into() }));
            (
                format!("AI 工程师手搓 {rec} ×{q} {}", if done { "已完成" } else { "已入队" }),
                Some("summary".into()),
                None,
                Some(VisualPayload::Summary {
                    items: vec![
                        ("手搓配方".into(), rec.into()),
                        ("制作数量".into(), format!("×{q}")),
                        ("状态".into(), if done { "已入背包".into() } else { "队列制作中".into() }),
                    ],
                }),
                None,
                metrics,
            )
        }
        "ai_place" => {
            let placed = v["placed_count"].as_u64().unwrap_or(0);
            let failed = v["failed_count"].as_u64().unwrap_or(0);
            metrics.push(("已放置".into(), format!("{placed}")));
            metrics.push(("未放置".into(), format!("{failed}")));
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            let mut items = Vec::new();
            if let Some(cons) = v.get("consumed").and_then(Value::as_object) {
                for (k, cnt) in cons {
                    items.push((format!("AI 背包消耗 {k}"), format!("-{}", cnt.as_u64().unwrap_or(0))));
                }
            }
            if items.is_empty() {
                items.push(("结果".into(), format!("放置 {placed} / 跳过 {failed}")));
            }
            (
                format!("AI 工程师从自己背包放置了 {placed} 个建筑（跳过 {failed} 个）"),
                Some("summary".into()),
                None,
                Some(VisualPayload::Summary { items }),
                None,
                metrics,
            )
        }
        "ai_rotate" => {
            let ename = v.pointer("/entity/name").and_then(Value::as_str).unwrap_or("建筑");
            let after_dir = v.pointer("/entity/direction").and_then(Value::as_str).unwrap_or("-");
            let btype = v.pointer("/entity/belt_to_ground_type").and_then(Value::as_str);
            let cnt = v.get("rotated_count").and_then(Value::as_u64);
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            if let Some(n) = cnt {
                metrics.push(("已旋转".into(), format!("{n} 个")));
                (
                    format!("AI 工程师批量旋转了 {n} 个建筑"),
                    Some("summary".into()),
                    None,
                    Some(VisualPayload::Summary {
                        items: vec![("批量旋转".into(), format!("{n} 个"))],
                    }),
                    None,
                    metrics,
                )
            } else {
                metrics.push(("朝向".into(), after_dir.into()));
                let mut items = vec![("建筑".into(), ename.into()), ("当前朝向".into(), after_dir.into())];
                if let Some(bt) = btype {
                    items.push(("地下带类型".into(), bt.into()));
                }
                (
                    format!("AI 工程师已调整 {ename} 朝向为 {after_dir}"),
                    Some("summary".into()),
                    None,
                    Some(VisualPayload::Summary { items }),
                    None,
                    metrics,
                )
            }
        }
        "ai_configure" => {
            let ename = v.pointer("/entity/name").and_then(Value::as_str).unwrap_or("建筑");
            let cnt = v.get("configured_count").and_then(Value::as_u64);
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            if let Some(n) = cnt {
                metrics.push(("已配置".into(), format!("{n} 个")));
                (
                    format!("AI 工程师原地批量配置了 {n} 个建筑"),
                    Some("summary".into()),
                    None,
                    Some(VisualPayload::Summary {
                        items: vec![("批量配置".into(), format!("{n} 个"))],
                    }),
                    None,
                    metrics,
                )
            } else {
                let changes: Vec<&str> = v
                    .get("changes")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(Value::as_str).collect())
                    .unwrap_or_default();
                let desc = if changes.is_empty() {
                    "已更新".to_owned()
                } else {
                    changes.join(", ")
                };
                metrics.push(("配置".into(), desc.clone()));
                (
                    format!("AI 工程师已原地配置 {ename}（{desc}）"),
                    Some("summary".into()),
                    None,
                    Some(VisualPayload::Summary {
                        items: vec![("建筑".into(), ename.into()), ("更改".into(), desc)],
                    }),
                    None,
                    metrics,
                )
            }
        }
        "place_from_inventory" => {
            let placed = v["placed_count"].as_u64().unwrap_or(0);
            let failed = v["failed_count"].as_u64().unwrap_or(0);
            let dry = v["dry_run"].as_bool().unwrap_or(false);
            metrics.push((if dry { "校验通过" } else { "已放置" }.into(), format!("{placed}")));
            metrics.push(("未放置".into(), format!("{failed}")));
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            let mut items = Vec::new();
            if let Some(cons) = v.get("consumed").and_then(Value::as_object) {
                for (k, cnt) in cons {
                    items.push((format!("消耗 {k}"), format!("-{}", cnt.as_u64().unwrap_or(0))));
                }
            }
            if let Some(farr) = v.get("failed").and_then(Value::as_array) {
                for f in farr.iter().take(4) {
                    let ename = f["name"].as_str().unwrap_or("?");
                    let reason = f["reason"].as_str().unwrap_or("error");
                    items.push((format!("跳过 {ename}"), reason.to_owned()));
                }
            }
            if items.is_empty() {
                items.push(("结果".into(), format!("已放置 {placed} 个建筑")));
            }
            (
                if dry {
                    format!("背包建造预校验完成：通过 {placed} 个，不可放置 {failed} 个")
                } else {
                    format!("已从玩家背包取出并放置 {placed} 个建筑（跳过 {failed} 个，{duration_ms} ms）")
                },
                Some("summary".into()),
                None,
                Some(VisualPayload::Summary { items }),
                None,
                metrics,
            )
        }
        "code_mode" => {
            let calls = v["sdk_calls"].as_u64().unwrap_or(0);
            metrics.push(("SDK 调用".into(), format!("{calls} 次")));
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            let mut items = vec![
                ("执行模式".into(), "Fair-Play Sandboxed Rhai SDK".into()),
                ("SDK 调用次数".into(), format!("{calls}")),
                ("总耗时".into(), format!("{duration_ms} ms")),
            ];
            if let Some(tr) = v.get("trace").and_then(Value::as_array) {
                let seq: Vec<&str> = tr
                    .iter()
                    .filter_map(|e| e.get("tool").and_then(Value::as_str))
                    .take(8)
                    .collect();
                if !seq.is_empty() {
                    items.push(("调用链".into(), seq.join(" → ")));
                }
            }
            (
                format!("Code Mode 脚本执行完成（共调用 {calls} 次公平 SDK，耗时 {duration_ms} ms）"),
                Some("summary".into()),
                None,
                Some(VisualPayload::Summary { items }),
                None,
                metrics,
            )
        }
        "blueprint_create" | "blueprint_decode" | "blueprint_transform" | "blueprint_capture" => {
            let bp_str = v
                .get("blueprint_string")
                .or_else(|| v.get("child_blueprint_string"))
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            let bp_vis = bp_str
                .as_deref()
                .and_then(|s| bp::decode(s).ok())
                .and_then(|obj| blueprint_visual_from_obj(&obj));
            let label = bp_vis
                .as_ref()
                .map(|b| b.label.clone())
                .or_else(|| v.pointer("/summary/label").and_then(Value::as_str).map(ToOwned::to_owned))
                .unwrap_or_else(|| "蓝图".into());
            let ent_cnt = bp_vis
                .as_ref()
                .map(|b| b.entities.len() as i64)
                .unwrap_or_else(|| {
                    v.pointer("/summary/entity_count")
                        .or_else(|| v.get("entity_count"))
                        .and_then(Value::as_i64)
                        .unwrap_or(0)
                });
            metrics.push(("名称".into(), label.clone()));
            metrics.push(("实体数".into(), format!("{ent_cnt}")));
            if let Some(ref bv) = bp_vis {
                metrics.push(("尺寸".into(), format!("{}×{}", bv.width, bv.height)));
            }
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            (
                format!("蓝图「{label}」已就绪（{ent_cnt} 个实体）· 请点击复制并在游戏中 Ctrl+V 导入"),
                Some("blueprint".into()),
                None,
                bp_vis.map(VisualPayload::Blueprint),
                bp_str,
                metrics,
            )
        }
        "blueprint_bom_compare" => {
            let ready = v["ready"].as_bool().unwrap_or(false);
            let missing_cnt = v["missing_count"].as_i64().unwrap_or(0);
            metrics.push((
                "库存状态".into(),
                if ready {
                    "物料充足".into()
                } else {
                    format!("缺 {missing_cnt} 种")
                },
            ));
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            let parse_rows = |key: &str| -> Vec<BomItemRow> {
                v.get(key)
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .take(14)
                            .map(|m| BomItemRow {
                                item: m["item"].as_str().unwrap_or("?").to_owned(),
                                required: m["required"].as_i64().unwrap_or(0),
                                available: m["available"].as_i64().unwrap_or(0),
                                shortage: m["shortage"].as_i64().unwrap_or(0),
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            };
            (
                if ready {
                    "蓝图缺料对比完成：物流库存完全充足！".into()
                } else {
                    format!("蓝图缺料对比完成：还缺少 {missing_cnt} 种物料")
                },
                Some("bom".into()),
                None,
                Some(VisualPayload::Bom(BomVisual {
                    ready,
                    missing: parse_rows("missing"),
                    sufficient: parse_rows("sufficient"),
                })),
                None,
                metrics,
            )
        }
        _ if tool.starts_with("helmod_") => {
            let mid = v.get("model_id").and_then(Value::as_str).unwrap_or("-").to_owned();
            let time_unit = v.get("time_unit").and_then(Value::as_str).unwrap_or("per minute").to_owned();
            let total_kw = v.pointer("/root/power_w").and_then(Value::as_f64).unwrap_or(0.0) / 1000.0;
            let mut recipes = Vec::new();
            if let Some(children) = v.pointer("/root/children").and_then(Value::as_array) {
                for ch in children.iter().take(12) {
                    recipes.push(HelmodRecipeRow {
                        name: ch["name"].as_str().unwrap_or("?").to_owned(),
                        machine: ch.pointer("/factory/name").and_then(Value::as_str).unwrap_or("-").to_owned(),
                        count: ch.pointer("/factory/count").and_then(Value::as_f64).unwrap_or(0.0),
                        power_kw: ch["power_w"].as_f64().unwrap_or(0.0) / 1000.0,
                    });
                }
            }
            metrics.push(("模型".into(), mid.clone()));
            if total_kw > 0.0 {
                metrics.push(("总功耗".into(), format!("{total_kw:.1} kW")));
            }
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            let vis = if !recipes.is_empty() {
                Some(VisualPayload::Helmod(HelmodVisual {
                    model_id: mid.clone(),
                    time_unit,
                    total_power_kw: total_kw,
                    recipes,
                }))
            } else {
                Some(VisualPayload::Summary {
                    items: vec![
                        ("Helmod 操作".into(), tool.into()),
                        ("模型 ID".into(), mid.clone()),
                        ("耗时".into(), format!("{duration_ms} ms")),
                    ],
                })
            };
            (
                format!("Helmod 产线规划已更新（模型 {mid}，{duration_ms} ms）"),
                Some("helmod".into()),
                None,
                vis,
                None,
                metrics,
            )
        }
        _ => {
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            let mut items = Vec::new();
            if let Some(obj) = v.as_object() {
                for (k, val) in obj.iter().take(8) {
                    let s = match val {
                        Value::String(st) => st.clone(),
                        Value::Number(n) => n.to_string(),
                        Value::Bool(b) => b.to_string(),
                        Value::Array(a) => format!("{} 项", a.len()),
                        Value::Object(o) => format!("{} 项", o.len()),
                        Value::Null => "—".into(),
                    };
                    items.push((k.clone(), s));
                }
            }
            (
                format!("{tool} 执行完成（{duration_ms} ms）"),
                Some("summary".into()),
                None,
                Some(VisualPayload::Summary { items }),
                None,
                metrics,
            )
        }
    }
}
