//! Cross-process live activity feed (`live-events.jsonl`) and Chinese live narration
//! so external stdio MCP clients (Claude Desktop, Cursor, Claude Code) automatically
//! drive the Rune GUI Stream Stage in real time for livestreaming / OBS capture.

use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::Local;
use serde_json::{Map, Value};

use crate::blueprint as bp;
use crate::config::AppConfig;
use crate::tools::ToolOutput;

const MAX_FEED_BYTES: u64 = 1024 * 1024;
const ROTATE_KEEP_BYTES: usize = 256 * 1024;
static SEQ: AtomicU64 = AtomicU64::new(1);

pub use factorio_mcp_telemetry::*;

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

/// Atomically rotate `path` when it exceeds `max_bytes` while retaining the last `keep_bytes`
/// of complete JSONL lines so concurrent writers & restarting OBS overlays never see a 0-byte file.
fn rotate_feed_keeping_tail(path: &std::path::Path, max_bytes: u64, keep_bytes: usize) {
    let Ok(meta) = fs::metadata(path) else {
        return;
    };
    if meta.len() <= max_bytes {
        return;
    }
    let tail_bytes: Vec<u8> = fs::read(path)
        .ok()
        .map(|buf| {
            if buf.len() <= keep_bytes {
                return buf;
            }
            let start = buf.len() - keep_bytes;
            // Advance past the first newline so we never keep a partial JSON line
            if let Some(rel_nl) = buf[start..].iter().position(|&b| b == b'\n') {
                buf[start + rel_nl + 1..].to_vec()
            } else {
                Vec::new()
            }
        })
        .unwrap_or_default();
    if tail_bytes.is_empty() {
        return;
    }
    let pid = std::process::id();
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path = path.with_extension(format!("jsonl.rot.{pid}.{seq}"));
    if fs::write(&tmp_path, &tail_bytes).is_ok() {
        if fs::rename(&tmp_path, path).is_err() {
            let _ = fs::remove_file(&tmp_path);
        }
    } else {
        let _ = fs::remove_file(&tmp_path);
    }
}

pub fn append_event(ev: &StreamEvent) {
    let path = live_events_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    rotate_feed_keeping_tail(&path, MAX_FEED_BYTES, ROTATE_KEEP_BYTES);
    if let Ok(line) = serde_json::to_string(ev)
        && let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path)
    {
        let _ = writeln!(f, "{line}");
    }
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
        telemetry: None,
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
            let (narration, visual_kind, visual_text, visual, blueprint_string, metrics, telemetry) =
                narrate_success(tool, args, out, duration_ms);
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
                telemetry,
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
            telemetry: None,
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
            let ore = args
                .get("name")
                .and_then(Value::as_str)
                .map(localize_entity_name)
                .unwrap_or_else(|| "全部矿脉".into());
            ("矿脉勘探", format!("正在勘探 {p} 周围的 {ore}（仅限已探索区块）..."))
        }
        "find_entities" => {
            let ty = args
                .get("type")
                .or_else(|| args.get("name"))
                .and_then(Value::as_str)
                .map(localize_entity_name)
                .unwrap_or_else(|| "建筑与设备".into());
            ("实体检索", format!("正在搜索已探索区域内的 {ty}..."))
        }
        "verify_entities" => {
            let cnt = args.get("expected").and_then(Value::as_array).map_or(0, Vec::len);
            ("批量核验", format!("正在按区块一次核验 {cnt} 个预期建筑的落位、朝向与配方..."))
        }
        "inspect_entity" => {
            if let Some(arr) = args
                .get("targets")
                .or_else(|| args.get("unit_numbers"))
                .or_else(|| args.get("positions"))
                .and_then(Value::as_array)
            {
                ("设备检查", format!("正在深度检查 {} 个设备的配方、库存、流体与电路信号...", arr.len()))
            } else {
                let target = if let Some(n) = args.get("unit_number").and_then(Value::as_i64) {
                    Some(format!("#{n}"))
                } else if let Some(nm) = args.get("name").and_then(Value::as_str) {
                    let p = pos_label(args);
                    if p == "当前视口" {
                        Some(localize_entity_name(nm))
                    } else {
                        Some(format!("{} {p}", localize_entity_name(nm)))
                    }
                } else {
                    let p = pos_label(args);
                    (p != "当前视口").then_some(p)
                };
                match target {
                    Some(t) => ("设备检查", format!("正在深度检查设备 {t} 的配方、库存、流体与电路信号...")),
                    None => ("设备检查", "正在深度检查设备配方、库存、流体与电路信号...".into()),
                }
            }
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
            let txt = sanitize_obs_hud_text(args.get("text").and_then(Value::as_str).unwrap_or(""));
            let st = args.get("state").and_then(Value::as_str).unwrap_or("thinking");
            if txt.is_empty() {
                ("AI 状态", format!("AI 工程师更新头顶状态：{st}"))
            } else {
                ("AI 状态", format!("AI 工程师头顶状态：{txt}"))
            }
        }
        "ai_camera" => {
            let follow = args.get("follow").and_then(Value::as_bool).unwrap_or(true);
            ("直播导播", if follow { "已开启远程镜头自动跟随 AI 工程师（聊天框输入 /follow-ai off 可解除）".into() } else { "已关闭镜头自动跟随，恢复自由视角".into() })
        }
        "ai_walk_to" => ("AI 行走", format!("AI 工程师正在步行前往 {}...", pos_label(args))),
        "ai_mine" => {
            if let Some(arr) = args.get("targets").and_then(Value::as_array) {
                ("批量拆除", format!("AI 工程师正在按就近路线批量拆除 {} 个目标并回收进背包...", arr.len()))
            } else if args.get("area").is_some() {
                ("批量拆除", "AI 工程师正在按区域批量拆除指定设备并回收进背包...".into())
            } else {
                ("AI 采集", format!("AI 工程师正在前往 {} 挥镐采集资源...", pos_label(args)))
            }
        }
        "ai_craft" => {
            let rec = args
                .get("recipe")
                .and_then(Value::as_str)
                .map(localize_entity_name)
                .unwrap_or_else(|| "物品".into());
            let cnt = args.get("count").and_then(Value::as_i64).unwrap_or(1);
            ("AI 手搓", format!("AI 工程师正在消耗背包原料手搓 {rec} ×{cnt}..."))
        }
        "ai_place" => {
            if let Some(arr) = args.get("entities").and_then(Value::as_array) {
                let cnt = arr.len();
                let first_name = arr
                    .first()
                    .and_then(|e| e.get("name"))
                    .and_then(Value::as_str)
                    .filter(|n| arr.iter().all(|e| e.get("name").and_then(Value::as_str) == Some(*n)))
                    .map(localize_entity_name);
                if let Some(nm) = first_name {
                    ("AI 建造", format!("AI 工程师正在放置 {nm} ×{cnt}..."))
                } else {
                    ("AI 建造", format!("AI 工程师正在从背包取出并放置 {cnt} 个建筑..."))
                }
            } else if let Some(nm) = args.get("name").and_then(Value::as_str) {
                ("AI 建造", format!("AI 工程师正在放置 {}...", localize_entity_name(nm)))
            } else {
                ("AI 建造", "AI 工程师正在从背包取出并放置建筑...".into())
            }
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
        "ai_build_blueprint" => ("整图建造", "正在按蓝图施工（机器人覆盖区自动下虚影，其余背包实地建造）...".into()),
        "ai_wire" => ("电路连线", "AI 工程师正在连接/断开红绿电路线或铜线...".into()),
        "ai_fetch_items" => ("商城配货", "AI 工程师正在沿最短路径巡访商城箱子自动凑齐物料...".into()),
        "ai_personal_logistics" => ("个人物流", "AI 工程师正在配置个人物流请求与自动回收槽...".into()),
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
        "scan_belt_lines" => ("整线带图扫描", "正在端到端追踪连通传送带上下游源汇、识别孤立余料、错接消费者与废旧支线...".into()),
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
        "check_bot_coverage" => ("覆区快查", "正在查询机器人指令塔覆盖缓存索引...".into()),
        "get_ghost_progress" => ("虚影验收", "正在核验蓝图虚影建造进度与物流网络备料状态...".into()),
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
    Option<LiveTelemetryPatch>,
);

fn parse_prod_rows(arr: Option<&Vec<Value>>, max_rows: usize) -> Vec<ProductionRow> {
    let Some(arr) = arr else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|r| {
            let name = r.get("name")?.as_str()?.to_owned();
            let p = r
                .get("produced_per_min")
                .or_else(|| r.get("prod_1m"))
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let c = r
                .get("consumed_per_min")
                .or_else(|| r.get("cons_1m"))
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let net = r.get("net_per_min").and_then(Value::as_f64).unwrap_or(p - c);
            if p <= 0.0 && c <= 0.0 {
                return None;
            }
            Some(ProductionRow {
                name,
                produced_per_min: p,
                consumed_per_min: c,
                net_per_min: net,
            })
        })
        .take(max_rows)
        .collect()
}

fn format_power_mw(mw: f64) -> String {
    if mw >= 1000.0 {
        format!("{:.2} GW", mw / 1000.0)
    } else if mw >= 1.0 {
        format!("{mw:.2} MW")
    } else {
        format!("{:.0} kW", mw * 1000.0)
    }
}

fn parse_mission_status(s: &str) -> MissionStatus {
    match s.trim().to_ascii_lowercase().as_str() {
        "done" | "completed" | "finished" => MissionStatus::Done,
        "pending" | "queued" | "todo" => MissionStatus::Pending,
        "blocked" | "failed" | "error" | "paused" | "pause" | "hold" | "on_hold" | "suspended" | "deferred" => {
            MissionStatus::Blocked
        }
        _ => MissionStatus::InProgress,
    }
}

fn parse_mission_tasks(arr: Option<&Vec<Value>>) -> Option<Vec<MissionItem>> {
    let arr = arr?;
    let mut out: Vec<MissionItem> = Vec::new();
    for (idx, item) in arr.iter().take(24).enumerate() {
        let Some(title) = item.get("title").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) else {
            continue;
        };
        let status = item
            .get("status")
            .and_then(Value::as_str)
            .map(parse_mission_status)
            .unwrap_or(MissionStatus::Pending);
        let category = item
            .get("category")
            .and_then(Value::as_str)
            .unwrap_or("主控任务")
            .to_owned();
        let detail = item
            .get("detail")
            .and_then(Value::as_str)
            .map(sanitize_obs_hud_text)
            .filter(|s| !s.is_empty());
        let progress_pct = item
            .get("progress")
            .or_else(|| item.get("progress_pct"))
            .and_then(Value::as_f64)
            .map(|p| p.clamp(0.0, 100.0).round() as u8);
        let clean_title = sanitize_obs_hud_text(title);
        if clean_title.is_empty() {
            continue;
        }
        let status = if status == MissionStatus::Done
            && factorio_mcp_telemetry::looks_paused_or_retrying_title(&clean_title)
        {
            MissionStatus::Blocked
        } else {
            status
        };
        let next_item = MissionItem {
            id: format!("t-{}", idx + 1),
            title: clean_title,
            category,
            status,
            detail,
            progress_pct,
            started_at: String::new(),
            updated_at: None,
            ops_count: 0,
        };
        let key = factorio_mcp_telemetry::mission_dedupe_key(&next_item.title);
        if let Some(pos) = out
            .iter()
            .position(|existing| factorio_mcp_telemetry::mission_dedupe_key(&existing.title) == key)
        {
            out[pos] = next_item;
        } else {
            out.push(next_item);
        }
    }
    (!out.is_empty()).then_some(out)
}

fn narrate_success(tool: &str, args: &Map<String, Value>, out: &ToolOutput, duration_ms: u64) -> SuccessInfo {
    let ToolOutput::Json(v) = out else {
        return (
            format!("{}执行完成", localize_tool_name(tool)),
            Some("text".into()),
            Some(out.to_pretty_string()),
            None,
            None,
            vec![("耗时".into(), format!("{duration_ms} ms"))],
            None,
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
                Some(LiveTelemetryPatch {
                    game_version: Some(ver.into()),
                    play_time: Some(pt.into()),
                    ..Default::default()
                }),
            )
        }
        "production_stats" => {
            let surf = v["surface"].as_str().unwrap_or("nauvis").to_owned();
            let window = v["window"].as_str().unwrap_or("one_minute").to_owned();
            let items = parse_prod_rows(v["items"].as_array(), 10);
            let fluids = parse_prod_rows(v["fluids"].as_array(), 5);
            let alert = v
                .get("action_nudge")
                .and_then(Value::as_str)
                .and_then(sanitize_obs_alert)
                .map(|a| {
                    // Keep `能源告警` owned by `power_networks` so `production_stats` never double-prefixes/clashes with it.
                    if a.starts_with("能源告警：") {
                        "产耗预警：煤炭产耗倒挂，锅炉燃料吃紧".to_owned()
                    } else {
                        a
                    }
                });
            let mut deficit_rows: Vec<&ProductionRow> = items
                .iter()
                .chain(fluids.iter())
                .filter(|r| r.net_per_min <= -2.0)
                .collect();
            deficit_rows.sort_by(|a, b| a.net_per_min.total_cmp(&b.net_per_min));
            let mut deficits = Vec::new();
            let mut first_deficit_cn: Option<String> = None;
            for row in deficit_rows.into_iter().take(4) {
                // Keep telemetry.deficits in canonical ASCII `<slug> <net>/m` format so external
                // HUD consumers (e.g. factorio-mcp-gui) parse item slugs & rates cleanly without `?/m`.
                if first_deficit_cn.is_none() {
                    first_deficit_cn = Some(format!("{} {:.0}/m", localize_entity_name(&row.name), row.net_per_min));
                }
                deficits.push(format!("{} {:.0}/m", row.name, row.net_per_min));
            }
            if let Some(top) = items.first() {
                metrics.push((
                    "主产线".into(),
                    format!("{} +{:.0}/m", localize_entity_name(&top.name), top.produced_per_min),
                ));
            }
            metrics.push((
                "产项".into(),
                format!("{} 物品 · {} 流体", v["item_count"].as_u64().unwrap_or(items.len() as u64), v["fluid_count"].as_u64().unwrap_or(fluids.len() as u64)),
            ));
            if let Some(ref d_cn) = first_deficit_cn {
                metrics.push(("缺口".into(), d_cn.clone()));
            }
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            let narration = if let Some(ref a) = alert {
                let short: String = a.chars().take(74).collect();
                format!("{short}（{duration_ms} ms）")
            } else if let Some(top) = items.first() {
                format!(
                    "产能快照：{} +{:.0}/m（消耗 {:.0}/m），共追踪 {} 种物品（{duration_ms} ms）",
                    localize_entity_name(&top.name),
                    top.produced_per_min,
                    top.consumed_per_min,
                    v["item_count"].as_u64().unwrap_or(items.len() as u64)
                )
            } else {
                format!("产能统计更新完成（{} ms）", duration_ms)
            };
            let is_global_1m = window == "one_minute" && args.get("names").is_none();
            let mut top_items_sorted = items.clone();
            top_items_sorted.sort_by(|a, b| {
                b.produced_per_min
                    .total_cmp(&a.produced_per_min)
                    .then_with(|| b.consumed_per_min.total_cmp(&a.consumed_per_min))
            });
            let patch = is_global_1m.then(|| LiveTelemetryPatch {
                surface: Some(surf.clone()),
                top_production: Some(top_items_sorted.clone()),
                top_fluids: Some(fluids.clone()),
                deficits: Some(deficits.clone()),
                alert_banner: alert.clone(),
                clear_alert: if alert.is_none() { Some(true) } else { None },
                ..Default::default()
            });
            (
                narration,
                Some("production".into()),
                None,
                is_global_1m.then(|| {
                    VisualPayload::Production(ProductionVisual {
                        surface: surf,
                        window,
                        items: top_items_sorted,
                        fluids,
                        deficits,
                        alert,
                    })
                }),
                None,
                metrics,
                patch,
            )
        }
        "power_networks" => {
            let surf = v["surface"].as_str().unwrap_or("nauvis").to_owned();
            let active_nets = v["active_network_count"].as_u64().unwrap_or(1) as usize;
            let sat_ratio = v["primary_network_satisfaction"]
                .as_f64()
                .or_else(|| v["active_min_satisfaction"].as_f64())
                .unwrap_or(1.0);
            let sat_pct = (sat_ratio * 100.0).clamp(0.0, 100.0);
            let load_pct = v["primary_network_load_pct"]
                .as_f64()
                .or_else(|| v["active_max_load_pct"].as_f64());
            let headroom_pct = v["primary_network_headroom_pct"]
                .as_f64()
                .or_else(|| v["min_headroom_pct"].as_f64());
            let stalled_boilers = v
                .get("no_fuel_boiler_count")
                .and_then(Value::as_i64)
                .unwrap_or_else(|| v["stalled_boiler_count"].as_i64().unwrap_or(0));
            let stalled_generators = v["stalled_generator_count"].as_i64().unwrap_or(0);
            let alert = v
                .get("action_nudge")
                .and_then(Value::as_str)
                .and_then(sanitize_obs_alert);

            let mut prod_w = 0.0_f64;
            let mut cons_w = 0.0_f64;
            let mut max_prod_w = 0.0_f64;
            let mut producers = Vec::new();
            let mut consumers = Vec::new();
            if let Some(nets) = v["networks"].as_array() {
                for n in nets {
                    if n["is_unlinked_island"].as_bool().unwrap_or(false)
                        || n["is_unpowered_fragment"].as_bool().unwrap_or(false)
                    {
                        continue;
                    }
                    prod_w += n["production_watts"].as_f64().unwrap_or(0.0);
                    cons_w += n["consumption_watts"].as_f64().unwrap_or(0.0);
                    max_prod_w += n["max_production_watts"]
                        .as_f64()
                        .or_else(|| n.pointer("/last_tick/maximum_production_watts").and_then(Value::as_f64))
                        .unwrap_or(0.0);
                    if producers.is_empty()
                        && let Some(arr) = n["producers"].as_array()
                    {
                        for p in arr.iter().take(5) {
                            if let Some(name) = p["name"].as_str() {
                                producers.push((name.to_owned(), p["watts"].as_f64().unwrap_or(0.0) / 1e6));
                            }
                        }
                    }
                    if consumers.is_empty()
                        && let Some(arr) = n["consumers"].as_array()
                    {
                        for c in arr.iter().take(6) {
                            if let Some(name) = c["name"].as_str() {
                                consumers.push((name.to_owned(), c["watts"].as_f64().unwrap_or(0.0) / 1e6));
                            }
                        }
                    }
                }
            }
            let prod_mw = prod_w / 1e6;
            let cons_mw = cons_w / 1e6;
            let max_mw = max_prod_w / 1e6;
            metrics.push(("发电".into(), format_power_mw(prod_mw)));
            metrics.push(("满足率".into(), format!("{sat_pct:.1}%")));
            if let Some(lp) = load_pct {
                metrics.push(("负载率".into(), format!("{lp:.0}%")));
            }
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            let narration = if let Some(ref a) = alert {
                let short: String = a.chars().take(74).collect();
                format!("{short}（{duration_ms} ms）")
            } else {
                format!(
                    "电网实时读数：发电 {} / 满足率 {:.1}%（{} 张活动电网，{duration_ms} ms）",
                    format_power_mw(prod_mw),
                    sat_pct,
                    active_nets
                )
            };
            let patch = LiveTelemetryPatch {
                surface: Some(surf.clone()),
                power_mw: Some(prod_mw),
                power_cons_mw: Some(cons_mw),
                power_max_mw: (max_mw > 0.0).then_some(max_mw),
                power_sat_pct: Some(sat_pct),
                power_load_pct: load_pct,
                stalled_boilers: Some(stalled_boilers),
                power_producers: Some(producers.clone()),
                power_consumers: Some(consumers.clone()),
                alert_banner: alert.clone(),
                clear_alert: if alert.is_none() { Some(true) } else { None },
                ..Default::default()
            };
            (
                narration,
                Some("power".into()),
                None,
                Some(VisualPayload::Power(PowerVisual {
                    surface: surf,
                    production_mw: prod_mw,
                    consumption_mw: cons_mw,
                    max_production_mw: max_mw,
                    satisfaction_pct: sat_pct,
                    load_pct,
                    headroom_pct,
                    active_networks: active_nets,
                    stalled_boilers,
                    stalled_generators,
                    producers,
                    consumers,
                    alert,
                })),
                None,
                metrics,
                Some(patch),
            )
        }
        "research_status" => {
            let current = v["current_research"].as_str().map(localize_tech_name);
            let pct = v["hud_progress_percent"]
                .as_f64()
                .or_else(|| v["progress_percent"].as_f64().map(f64::floor))
                .unwrap_or_else(|| (v["research_progress"].as_f64().unwrap_or(0.0) * 100.0).floor());
            let rate = v["progress_delta_per_min"].as_f64().unwrap_or(0.0);
            let done_opt = v["researched_count"].as_i64();
            let done = done_opt.unwrap_or(0);
            let total = v["technology_count"].as_i64().unwrap_or(0);
            let queue: Vec<String> = v["queue"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .take(6)
                        .map(localize_tech_name)
                        .collect()
                })
                .unwrap_or_default();
            let active_labs = v.pointer("/pack_diagnosis/active_labs").and_then(Value::as_i64);
            let total_labs = v
                .pointer("/pack_diagnosis/lab_count")
                .or_else(|| v.pointer("/pack_diagnosis/labs_total"))
                .and_then(Value::as_i64);
            let alert = v
                .get("action_nudge")
                .and_then(Value::as_str)
                .and_then(sanitize_obs_alert);
            if let Some(ref cr) = current {
                metrics.push(("当前科技".into(), cr.clone()));
                metrics.push(("进度".into(), format!("{pct:.1}%")));
            }
            if let Some(d) = done_opt {
                metrics.push(("已解锁".into(), format!("{d} 项")));
            }
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            let narration = if let Some(ref cr) = current {
                if let Some(d) = done_opt {
                    format!("科研进度：{cr} {pct:.1}%（已解锁 {d} 项科技，{duration_ms} ms）")
                } else {
                    format!("科研进度：{cr} {pct:.1}%（{duration_ms} ms）")
                }
            } else if let Some(d) = done_opt {
                format!("当前无进行中科研（已解锁 {d} 项科技，{duration_ms} ms）")
            } else {
                format!("科研详情查询完成（{duration_ms} ms）")
            };
            let patch = LiveTelemetryPatch {
                research_name: current.clone(),
                clear_research: if done_opt.is_some() && current.is_none() { Some(true) } else { None },
                research_pct: if done_opt.is_some() || current.is_some() { Some(pct) } else { None },
                research_rate: if done_opt.is_some() || current.is_some() { Some(rate) } else { None },
                research_done: done_opt,
                research_total: (total > 0).then_some(total),
                research_queue: if done_opt.is_some() || !queue.is_empty() { Some(queue.clone()) } else { None },
                alert_banner: alert.clone(),
                clear_alert: if alert.is_none() && done_opt.is_some() { Some(true) } else { None },
                ..Default::default()
            };
            (
                narration,
                Some("research".into()),
                None,
                Some(VisualPayload::Research(ResearchVisual {
                    current,
                    progress_pct: pct,
                    rate_pct_per_min: rate,
                    researched_count: done,
                    technology_count: total,
                    queue,
                    active_labs,
                    total_labs,
                    alert,
                })),
                None,
                metrics,
                Some(patch),
            )
        }
        "ai_status" => {
            let name = v["name"].as_str().unwrap_or("AI 工程师").to_owned();
            let surf = v["surface"].as_str().unwrap_or("nauvis").to_owned();
            let x = v.pointer("/position/x").and_then(Value::as_f64).unwrap_or(0.0);
            let y = v.pointer("/position/y").and_then(Value::as_f64).unwrap_or(0.0);
            let hp = v["health"].as_f64().unwrap_or(250.0);
            let max_hp = v["max_health"].as_f64().unwrap_or(250.0).max(1.0);
            let hud_state = v.pointer("/hud/state").and_then(Value::as_str).unwrap_or("idle").to_owned();
            let hud_text = sanitize_obs_hud_text(
                v.pointer("/hud/text")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .or_else(|| v.pointer("/hud/auto_text").and_then(Value::as_str))
                    .unwrap_or(""),
            );
            let inv_used = v.pointer("/inventory_slots/used").and_then(Value::as_i64);
            let inv_total = v.pointer("/inventory_slots/total").and_then(Value::as_i64);
            let walking = v.pointer("/active_jobs/walking").and_then(Value::as_bool).unwrap_or(false);
            let mining = v.pointer("/active_jobs/mining").and_then(Value::as_bool).unwrap_or(false);
            let crafting_queue = v["crafting_queue_size"].as_i64().unwrap_or(0);
            let mut top_items: Vec<(String, i64)> = v["inventory"]
                .as_object()
                .map(|m| {
                    m.iter()
                        .filter_map(|(k, n)| n.as_i64().map(|c| (k.clone(), c)))
                        .collect()
                })
                .unwrap_or_default();
            top_items.sort_by(|a, b| b.1.cmp(&a.1));
            top_items.truncate(8);
            let alert = v
                .get("action_nudge")
                .and_then(Value::as_str)
                .filter(|s| s.contains("CRITICAL") || s.contains("[P0]"))
                .and_then(sanitize_obs_alert);
            metrics.push(("坐标".into(), format!("({x:.0}, {y:.0})")));
            metrics.push(("生命".into(), format!("{hp:.0}/{max_hp:.0}")));
            if let (Some(u), Some(t)) = (inv_used, inv_total) {
                metrics.push(("背包".into(), format!("{u}/{t}")));
            }
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            let narration = if !hud_text.is_empty() {
                format!("{name} @ ({x:.0}, {y:.0}) · {hud_text}")
            } else {
                format!("{name} @ ({x:.0}, {y:.0}) · HP {hp:.0}/{max_hp:.0}")
            };
            // Do NOT fabricate a `mission_update` from `ai_status` polling: `agent_task` already updates
            // the AI Engineer card, whereas injecting an uncoded `mission_update` on every status poll
            // falsely flips structured `ai_hud` tasks (e.g. `D179`) to `✓ Done` or duplicates them.
            let patch = LiveTelemetryPatch {
                surface: Some(surf.clone()),
                agent_name: Some(name.clone()),
                agent_x: Some(x),
                agent_y: Some(y),
                agent_hp: Some(hp),
                agent_max_hp: Some(max_hp),
                agent_state: Some(hud_state.clone()),
                agent_task: (!hud_text.is_empty()).then_some(hud_text.clone()),
                inv_used,
                inv_total,
                top_backpack: Some(top_items.clone()),
                alert_banner: alert.clone(),
                ..Default::default()
            };
            (
                narration,
                Some("agent".into()),
                None,
                Some(VisualPayload::Agent(AgentVisual {
                    name,
                    surface: surf,
                    x,
                    y,
                    hp,
                    max_hp,
                    hud_state,
                    hud_text,
                    inv_used,
                    inv_total,
                    walking,
                    mining,
                    crafting_queue,
                    top_items,
                    alert,
                })),
                None,
                metrics,
                Some(patch),
            )
        }
        "factory_snapshot" => {
            let surf = v["surface"].as_str().unwrap_or("nauvis").to_owned();
            let total = v.pointer("/factory/machines_total").and_then(Value::as_i64).unwrap_or(0);
            let working = v.pointer("/factory/machines_working").and_then(Value::as_i64).unwrap_or(0);
            let stalled = v.pointer("/factory/stalled_count").and_then(Value::as_i64).unwrap_or(total - working);
            let ghosts = v.pointer("/factory/ghosts").and_then(Value::as_i64).unwrap_or(0);
            let no_fuel_boilers = v.pointer("/factory/no_fuel_boilers").and_then(Value::as_i64).unwrap_or(0);
            let mut issues: Vec<(String, i64)> = v
                .pointer("/factory/issues_by_status")
                .and_then(Value::as_object)
                .map(|m| {
                    m.iter()
                        .filter_map(|(k, n)| n.as_i64().map(|c| (k.clone(), c)))
                        .collect()
                })
                .unwrap_or_default();
            issues.sort_by(|a, b| b.1.cmp(&a.1));
            issues.truncate(8);

            let top_items = parse_prod_rows(v.pointer("/economy/top_items_1m").and_then(Value::as_array), 8);
            let mut snap_def_rows: Vec<&ProductionRow> = top_items
                .iter()
                .filter(|r| r.net_per_min <= -2.0)
                .collect();
            snap_def_rows.sort_by(|a, b| a.net_per_min.total_cmp(&b.net_per_min));
            let snap_deficits: Vec<String> = snap_def_rows
                .into_iter()
                .take(4)
                .map(|r| format!("{} {:.0}/m", r.name, r.net_per_min))
                .collect();
            let res_name = v
                .pointer("/research/current")
                .and_then(Value::as_str)
                .map(localize_tech_name);
            let res_pct = v
                .pointer("/research/hud_progress_percent")
                .and_then(Value::as_f64)
                .or_else(|| v.pointer("/research/progress").and_then(Value::as_f64).map(|p| (p * 100.0).floor()));
            let res_done = v.pointer("/research/researched_count").and_then(Value::as_i64);
            let res_q: Vec<String> = v
                .pointer("/research/queue")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .take(6)
                        .map(localize_tech_name)
                        .collect()
                })
                .unwrap_or_default();
            let pw_mw = v.pointer("/economy/power/gen_kw").and_then(Value::as_f64).map(|kw| kw / 1000.0)
                .or_else(|| v.pointer("/economy/power/production_mw").and_then(Value::as_f64))
                .or_else(|| v.pointer("/economy/power/production_watts").and_then(Value::as_f64).map(|w| w / 1e6));
            let pw_cons_mw = v.pointer("/economy/power/cons_kw").and_then(Value::as_f64).map(|kw| kw / 1000.0);
            let pw_max_mw = v.pointer("/economy/power/max_production_kw").and_then(Value::as_f64).map(|kw| kw / 1000.0);
            let pw_load = v
                .pointer("/economy/power/primary_generator_load_pct")
                .or_else(|| v.pointer("/economy/power/max_generator_load_pct"))
                .and_then(Value::as_f64);
            let pw_sat = v
                .pointer("/economy/power/primary_network_satisfaction")
                .or_else(|| v.pointer("/economy/power/min_satisfaction"))
                .and_then(Value::as_f64)
                .map(|s| s * 100.0)
                .or_else(|| v.pointer("/economy/power/satisfaction").and_then(Value::as_f64).map(|s| s * 100.0));

            metrics.push(("运行中".into(), format!("{working}/{total}")));
            if let (Some(rn), Some(rp)) = (&res_name, res_pct) {
                metrics.push(("科研".into(), format!("{rn} {:.0}%", rp.floor())));
            }
            if let Some(mw) = pw_mw {
                metrics.push(("发电".into(), format_power_mw(mw)));
            }
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));

            let patch = LiveTelemetryPatch {
                surface: Some(surf.clone()),
                machines_working: Some(working),
                machines_total: Some(total),
                machines_stalled: Some(stalled),
                ghosts: Some(ghosts),
                health_issues: Some(issues.clone()),
                top_production: (!top_items.is_empty()).then_some(top_items.clone()),
                deficits: (!top_items.is_empty()).then_some(snap_deficits),
                research_name: res_name.clone(),
                clear_research: if v.get("research").is_some() && res_name.is_none() { Some(true) } else { None },
                research_pct: res_pct,
                research_done: res_done,
                research_queue: if v.get("research").is_some() || !res_q.is_empty() { Some(res_q) } else { None },
                power_mw: pw_mw,
                power_cons_mw: pw_cons_mw,
                power_max_mw: pw_max_mw,
                power_load_pct: pw_load,
                power_sat_pct: pw_sat,
                stalled_boilers: Some(no_fuel_boilers),
                agent_x: v.pointer("/agent/position/x").and_then(Value::as_f64),
                agent_y: v.pointer("/agent/position/y").and_then(Value::as_f64),
                agent_hp: v.pointer("/agent/health").and_then(Value::as_f64),
                ..Default::default()
            };
            (
                format!("全局简报刷新：运行 {working}/{total} 台，虚影 {ghosts} 个"),
                Some("health".into()),
                None,
                Some(VisualPayload::Health(HealthVisual {
                    surface: surf,
                    total,
                    working,
                    stalled,
                    ghosts,
                    damaged: 0,
                    power_warnings: 0,
                    issues,
                })),
                None,
                metrics,
                Some(patch),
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
            let no_fuel_boilers = v.pointer("/machines/no_fuel_boilers").and_then(Value::as_i64).unwrap_or(0);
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
            let p0_alert = v["optimization_queue"]
                .as_array()
                .and_then(|arr| arr.first())
                .filter(|t| t["priority"].as_str() == Some("P0"))
                .and_then(|t| {
                    let raw = format!(
                        "[P0] {}: {}",
                        t["category"].as_str().unwrap_or("alert"),
                        t["action"].as_str().unwrap_or("")
                    );
                    sanitize_obs_alert(&raw)
                });
            let patch = LiveTelemetryPatch {
                surface: Some(surf.clone()),
                machines_working: Some(working),
                machines_total: Some(total),
                machines_stalled: Some(stalled),
                ghosts: Some(ghosts),
                damaged: Some(damaged),
                power_warnings: Some(pw_warn),
                stalled_boilers: Some(no_fuel_boilers),
                health_issues: Some(issues.clone()),
                alert_banner: p0_alert.clone(),
                clear_alert: if p0_alert.is_none() { Some(true) } else { None },
                ..Default::default()
            };
            (
                format!("工厂体检完成：运行 {working} 台，停机 {stalled} 台，受损 {damaged} 处（{duration_ms} ms）"),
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
                Some(patch),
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
                None,
            )
        }
        "ai_walk_to" => {
            let arrived = v["arrived"].as_bool().unwrap_or(false);
            let still_walking = !arrived
                && (v["started"].as_bool().unwrap_or(false)
                    || v["background"].as_bool().unwrap_or(false)
                    || v["walking"].as_bool().unwrap_or(false)
                    || v["status"].as_str() == Some("walking")
                    || v.pointer("/active_jobs/walking").and_then(Value::as_bool).unwrap_or(false));
            let pos_x = v
                .pointer("/position/x")
                .or_else(|| v.pointer("/from_position/x"))
                .or_else(|| v.pointer("/agent_position/x"))
                .and_then(Value::as_f64);
            let pos_y = v
                .pointer("/position/y")
                .or_else(|| v.pointer("/from_position/y"))
                .or_else(|| v.pointer("/agent_position/y"))
                .and_then(Value::as_f64);
            let has_pos = pos_x.is_some() && pos_y.is_some();
            let px = pos_x.unwrap_or(0.0);
            let py = pos_y.unwrap_or(0.0);
            let tx = v
                .pointer("/target/x")
                .and_then(Value::as_f64)
                .or_else(|| args.get("x").and_then(Value::as_f64));
            let ty = v
                .pointer("/target/y")
                .and_then(Value::as_f64)
                .or_else(|| args.get("y").and_then(Value::as_f64));
            let dist = v["distance"]
                .as_f64()
                .or_else(|| v["distance_remaining"].as_f64())
                .or_else(|| v["remaining_distance"].as_f64())
                .or_else(|| v["distance_to_target"].as_f64())
                .or_else(|| v["distance_to_shore"].as_f64())
                .unwrap_or(0.0);
            let reason_str = v.get("reason").and_then(Value::as_str).filter(|r| !r.is_empty());
            let has_reason = reason_str.is_some();
            // Guard against bogus (0.0, 0.0) origin fallback on failed/rejected path requests
            let valid_pos = has_pos && !(has_reason && px.abs() < 0.01 && py.abs() < 0.01);
            let effectively_arrived = arrived || (!still_walking && !has_reason && dist <= 0.15 && valid_pos);
            metrics.push(("状态".into(), if effectively_arrived { "已到达".into() } else if still_walking { "寻路中".into() } else { "已暂停".into() }));
            if valid_pos {
                metrics.push(("当前位置".into(), format!("({px:.1}, {py:.1})")));
            }
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            let walk_narration = if effectively_arrived {
                if valid_pos {
                    format!("AI 工程师已步行抵达 ({px:.1}, {py:.1})（耗时 {duration_ms} ms）")
                } else {
                    format!("AI 工程师已步行抵达目标（耗时 {duration_ms} ms）")
                }
            } else if still_walking {
                if let (Some(gx), Some(gy)) = (tx, ty) {
                    if dist > 0.15 {
                        format!("AI 工程师启程前往 ({gx:.0}, {gy:.0})（全程 {dist:.1} 格，{duration_ms} ms）")
                    } else {
                        format!("AI 工程师启程前往 ({gx:.0}, {gy:.0})（{duration_ms} ms）")
                    }
                } else if valid_pos && dist > 0.15 {
                    format!("AI 工程师正在奔向目标（当前 {px:.1}, {py:.1}，全程 {dist:.1} 格，{duration_ms} ms）")
                } else if valid_pos {
                    format!("AI 工程师正在奔向目标（当前 {px:.1}, {py:.1}，{duration_ms} ms）")
                } else {
                    format!("AI 工程师正在寻路前进（{duration_ms} ms）")
                }
            } else if let Some(r) = reason_str {
                let why = match r {
                    "unsafe_enemy_detour" => "寻路避险中止：路径靠近敌方虫巢，改用安全路点",
                    "detour_too_long" => "寻路绕行过长已取消，改选安全走廊",
                    "target_in_water" => "目标位于水域，已返回最近岸边坐标",
                    "no_walkable_path_found" => "目标暂无直达通路，需绕开水体或障碍",
                    "enemy_proximity_brake" => "前方发现敌方虫群，已触发安全急停",
                    "took_damage" => "行进遇袭已安全撤停",
                    "stuck_blocked" | "blocked_by" => "前方被建筑或地形阻挡，暂停等待绕行",
                    "diverging_from_target" | "off_course_brake" => "行进偏离路线，已自动急停重规划",
                    "timeout" => "步行超时暂歇，准备续行",
                    _ => "寻路暂停，等待下一步指令",
                };
                if valid_pos && dist > 0.15 {
                    format!("AI 工程师在 ({px:.1}, {py:.1}) {why}（距目标 {dist:.1} 格，{duration_ms} ms）")
                } else if valid_pos {
                    format!("AI 工程师在 ({px:.1}, {py:.1}) {why}（{duration_ms} ms）")
                } else {
                    format!("AI 工程师{why}（{duration_ms} ms）")
                }
            } else if valid_pos && dist > 0.15 {
                format!("AI 工程师暂停在 ({px:.1}, {py:.1})，距目标还有 {dist:.1} 格（{duration_ms} ms）")
            } else if valid_pos {
                format!("AI 工程师停靠在 ({px:.1}, {py:.1})，等待下一步指令（{duration_ms} ms）")
            } else if dist > 0.15 {
                format!("AI 工程师暂停移动，距目标还有 {dist:.1} 格（{duration_ms} ms）")
            } else {
                format!("AI 工程师暂停移动，等待下一步指令（{duration_ms} ms）")
            };
            let pos_display = if valid_pos {
                format!("({px:.1}, {py:.1})")
            } else {
                "—".into()
            };
            (
                walk_narration,
                Some("summary".into()),
                None,
                Some(VisualPayload::Summary {
                    items: vec![
                        (
                            "到达状态".into(),
                            if effectively_arrived {
                                "已抵达目标".into()
                            } else if still_walking {
                                "后台寻路行进中".into()
                            } else {
                                "中途停止/受阻".into()
                            },
                        ),
                        ("当前位置".into(), pos_display),
                        ("剩余距离".into(), format!("{dist:.1} 格")),
                        ("步行耗时".into(), format!("{duration_ms} ms")),
                    ],
                }),
                None,
                metrics,
                Some(LiveTelemetryPatch {
                    agent_x: pos_x,
                    agent_y: pos_y,
                    agent_state: Some(if effectively_arrived { "idle" } else { "walking" }.into()),
                    ..Default::default()
                }),
            )
        }
        "ai_hud" => {
            let st = v
                .pointer("/hud/state")
                .or_else(|| v.get("state"))
                .and_then(Value::as_str)
                .unwrap_or("thinking")
                .to_owned();
            let txt = sanitize_obs_hud_text(
                v.pointer("/hud/text")
                    .or_else(|| v.get("text"))
                    .and_then(Value::as_str)
                    .unwrap_or(""),
            );
            let mission_title = v
                .get("mission")
                .or_else(|| v.get("objective"))
                .and_then(Value::as_str)
                .map(sanitize_obs_hud_text)
                .filter(|s| !s.is_empty())
                .or_else(|| (!txt.is_empty()).then(|| txt.clone()));
            let mission_cat = v
                .get("category")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(ToOwned::to_owned)
                .or_else(|| Some("主控任务".into()));
            let mission_status = v
                .get("mission_status")
                .and_then(Value::as_str)
                .map(parse_mission_status);
            let mission_progress = v
                .get("progress")
                .and_then(Value::as_f64)
                .map(|p| p.clamp(0.0, 100.0).round() as u8);
            let mission_detail = v
                .get("detail")
                .and_then(Value::as_str)
                .map(sanitize_obs_hud_text)
                .filter(|s| !s.is_empty());
            let tasks = parse_mission_tasks(v.get("tasks").and_then(Value::as_array));
            let mission_update = if mission_title.is_some() || tasks.is_some() || mission_status.is_some() {
                Some(MissionUpdate {
                    title: mission_title.clone(),
                    category: mission_cat,
                    status: mission_status,
                    detail: mission_detail,
                    progress_pct: mission_progress,
                    tasks,
                })
            } else {
                None
            };
            metrics.push(("状态".into(), st.clone()));
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            (
                if let Some(ref mt) = mission_title {
                    format!("主控任务：{mt}（{duration_ms} ms）")
                } else {
                    format!("AI 状态切换：{st}（{duration_ms} ms）")
                },
                None,
                None,
                None,
                None,
                metrics,
                Some(LiveTelemetryPatch {
                    agent_state: Some(st),
                    agent_task: mission_title.or_else(|| (!txt.is_empty()).then_some(txt)),
                    mission_update,
                    ..Default::default()
                }),
            )
        }
        "ai_research" => {
            let ok = v.get("ok").and_then(Value::as_bool).unwrap_or(true);
            let op = args.get("op").and_then(Value::as_str).unwrap_or("start");
            let actual_current = v.get("current_research").and_then(Value::as_str);
            let req_tech = v
                .get("technology")
                .and_then(Value::as_str)
                .or_else(|| args.get("technology").and_then(Value::as_str));
            let queue: Vec<String> = v["queue"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .take(6)
                        .map(localize_tech_name)
                        .collect()
                })
                .unwrap_or_default();
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            if op == "clear" && ok {
                (
                    "已清空科研队列".into(),
                    None,
                    None,
                    None,
                    None,
                    metrics,
                    Some(LiveTelemetryPatch {
                        clear_research: Some(true),
                        research_queue: Some(Vec::new()),
                        ..Default::default()
                    }),
                )
            } else if !ok || actual_current.is_none() {
                let tech = req_tech.map(localize_tech_name).unwrap_or_else(|| "目标科技".into());
                let reason = v.get("reason").and_then(Value::as_str).unwrap_or("rejected");
                metrics.insert(0, ("科技".into(), tech.clone()));
                let narration = match reason {
                    "missing_science_packs" => format!("科研入队跳过（缺少对应科技包）：{tech}"),
                    "prerequisites_not_met" => format!("科研入队受阻（前置科技未完成）：{tech}"),
                    "already_researched" => format!("科技已完成无需重复研究：{tech}"),
                    "already_queued" => format!("科技已在科研队列中：{tech}"),
                    "queue_full" => format!("科研队列已满（7 槽），未加入：{tech}"),
                    "engine_rejected_research_queue" => format!("科研切换被引擎拒绝，已恢复原研发：{tech}"),
                    _ => format!("科研入队未生效：{tech}"),
                };
                let patch = LiveTelemetryPatch {
                    research_name: actual_current.map(localize_tech_name),
                    research_queue: (!queue.is_empty()).then_some(queue),
                    ..Default::default()
                };
                (narration, None, None, None, None, metrics, Some(patch))
            } else {
                let tech = actual_current.map(localize_tech_name).unwrap_or_else(|| "科技研发".into());
                let queued_label = req_tech.map(localize_tech_name).unwrap_or_else(|| tech.clone());
                metrics.insert(0, ("科技".into(), if op == "queue" { queued_label.clone() } else { tech.clone() }));
                let narration = if op == "queue" {
                    format!("已将科技加入队列：{queued_label}")
                } else {
                    format!("已启动科技研发：{tech}")
                };
                // Only emit a mission board item on `start` when the engine confirmed active research.
                let mission_update = if op == "start" {
                    Some(MissionUpdate {
                        title: Some(format!("研发科技：{tech}")),
                        category: Some("科技推进".into()),
                        status: Some(MissionStatus::InProgress),
                        detail: None,
                        progress_pct: None,
                        tasks: None,
                    })
                } else {
                    None
                };
                // Read real research progress from Factorio so switching/resuming a partially
                // researched technology never flashes `0%` on the livestream top bar!
                let real_pct = v["hud_progress_percent"]
                    .as_f64()
                    .or_else(|| v["research_progress"].as_f64().map(|p| (p * 100.0).floor()));
                (
                    narration,
                    None,
                    None,
                    None,
                    None,
                    metrics,
                    Some(LiveTelemetryPatch {
                        research_name: Some(tech),
                        research_pct: if op == "start" { real_pct } else { None },
                        research_queue: (!queue.is_empty()).then_some(queue),
                        clear_alert: if op == "start" { Some(true) } else { None },
                        mission_update,
                        ..Default::default()
                    }),
                )
            }
        }
        "ai_maintenance_sweep" => {
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            (
                format!("完成全厂 P0/P1 急救巡检（{duration_ms} ms）"),
                None,
                None,
                None,
                None,
                metrics,
                Some(LiveTelemetryPatch {
                    mission_update: Some(MissionUpdate {
                        title: Some("全厂 P0/P1 急救巡检".into()),
                        category: Some("运维排障".into()),
                        status: Some(MissionStatus::Done),
                        detail: Some("锅炉补煤 / 炮塔补弹 / 维修清理".into()),
                        progress_pct: Some(100),
                        tasks: None,
                    }),
                    ..Default::default()
                }),
            )
        }
        "ai_clear_area" => {
            let cleared = v["cleared_count"]
                .as_u64()
                .or_else(|| {
                    Some(
                        v["mined_count"].as_u64().unwrap_or(0)
                            + v["robot_marked_count"].as_u64().unwrap_or(0),
                    )
                })
                .unwrap_or(0);
            metrics.push(("清障".into(), format!("{cleared} 处")));
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            let narration = if cleared > 0 {
                format!("区域清障完成：清理 {cleared} 处树木/岩石障碍")
            } else {
                "区域障碍巡检：范围内无待清障碍".into()
            };
            let patch = (cleared > 0).then(|| LiveTelemetryPatch {
                mission_update: Some(MissionUpdate {
                    title: Some("场地清障与整备".into()),
                    category: Some("基建整备".into()),
                    status: Some(MissionStatus::Done),
                    detail: Some(format!("已清理 {cleared} 处自然障碍")),
                    progress_pct: Some(100),
                    tasks: None,
                }),
                ..Default::default()
            });
            (narration, None, None, None, None, metrics, patch)
        }
        "ai_build_blueprint" => {
            let lbl = v["label"]
                .as_str()
                .filter(|s| {
                    let t = s.trim();
                    !t.is_empty() && t != "蓝图产线" && t != "蓝图" && t != "未命名蓝图"
                })
                .unwrap_or("工程蓝图");
            let placed = v["placed_count"].as_u64().unwrap_or(0);
            let ghosts = v["ghosts_placed"].as_u64().unwrap_or(0);
            let wires = v["wires_connected"].as_u64().unwrap_or(0);
            let blocked = v["blocked_count"].as_u64().unwrap_or(0);
            metrics.push(("实建".into(), format!("{placed}")));
            metrics.push(("虚影".into(), format!("{ghosts}")));
            if wires > 0 {
                metrics.push(("连线".into(), format!("{wires}")));
            }
            if blocked > 0 {
                metrics.push(("受阻".into(), format!("{blocked}")));
            }
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            let has_work = placed > 0 || ghosts > 0 || wires > 0;
            let narration = if has_work {
                if wires > 0 && placed == 0 && ghosts == 0 {
                    format!("蓝图「{lbl}」连线完成（新增 {wires} 条电路/铜线，{duration_ms} ms）")
                } else if wires > 0 {
                    format!("蓝图「{lbl}」施工完成（实建 {placed} / 虚影 {ghosts} / 连线 {wires}，{duration_ms} ms）")
                } else {
                    format!("蓝图「{lbl}」施工完成（实建 {placed} / 虚影 {ghosts}，{duration_ms} ms）")
                }
            } else if blocked > 0 {
                let first_blk = v
                    .pointer("/blocking_entities/0")
                    .or_else(|| v.pointer("/obstacles/0"))
                    .and_then(|b| {
                        let nm = b.get("name").and_then(Value::as_str).map(localize_entity_name)?;
                        match (b.get("x").and_then(Value::as_f64), b.get("y").and_then(Value::as_f64)) {
                            (Some(x), Some(y)) => Some(format!("如 ({x:.0},{y:.0}) {nm}")),
                            _ => Some(format!("如 {nm}")),
                        }
                    });
                if let Some(blk_hint) = first_blk {
                    format!("蓝图「{lbl}」受阻未落点（{blocked} 处被障碍/地形阻挡，{blk_hint}，{duration_ms} ms）")
                } else {
                    format!("蓝图「{lbl}」受阻未落点（{blocked} 处被障碍/地形阻挡，{duration_ms} ms）")
                }
            } else {
                format!("蓝图「{lbl}」核验完成（均已就位，无需补建，{duration_ms} ms）")
            };
            let detail_str = if wires > 0 {
                format!("实建 {placed} · 虚影 {ghosts} · 连线 {wires}")
            } else {
                format!("实建 {placed} · 虚影 {ghosts}")
            };
            let patch = has_work.then(|| LiveTelemetryPatch {
                mission_update: Some(MissionUpdate {
                    title: Some(format!("蓝图施工：{lbl}")),
                    category: Some("蓝图工程".into()),
                    status: Some(MissionStatus::Done),
                    detail: Some(detail_str),
                    progress_pct: Some(100),
                    tasks: None,
                }),
                ..Default::default()
            });
            (narration, None, None, None, None, metrics, patch)
        }
        "alerts" => {
            let total = v["total"].as_i64().unwrap_or(0);
            let atk = v.pointer("/by_type/entity_under_attack").and_then(Value::as_i64).unwrap_or(0);
            let dst = v.pointer("/by_type/entity_destroyed").and_then(Value::as_i64).unwrap_or(0);
            let tfire = v.pointer("/by_type/turret_fire").and_then(Value::as_i64).unwrap_or(0);
            let nomat = v.pointer("/by_type/no_material_for_construction").and_then(Value::as_i64).unwrap_or(0);
            metrics.push(("总告警".into(), format!("{total}")));
            if atk > 0 {
                metrics.push(("受袭".into(), format!("{atk}")));
            }
            if dst > 0 {
                metrics.push(("摧毁".into(), format!("{dst}")));
            }
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            let narration = if atk > 0 || dst > 0 {
                format!("防线红警：受袭 {atk} 处 / 摧毁 {dst} 处（总告警 {total}，{duration_ms} ms）")
            } else if tfire > 0 {
                format!("防线交火中：{tfire} 座炮塔开火（总告警 {total}，{duration_ms} ms）")
            } else if nomat > 0 {
                format!("施工缺料告警：{nomat} 处（总告警 {total}，{duration_ms} ms）")
            } else {
                format!("游戏告警检查完成：共 {total} 条（{duration_ms} ms）")
            };
            let alert_banner = if atk > 0 || dst > 0 {
                Some(format!("防线告警：检测到 {atk} 处受袭 / {dst} 处损毁，正在紧急驰援防线"))
            } else {
                None
            };
            let patch = alert_banner.map(|b| LiveTelemetryPatch {
                alert_banner: Some(b),
                ..Default::default()
            });
            (narration, None, None, None, None, metrics, patch)
        }
        "inspect_entity" => {
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            let narration = if let Some(cnt) = v.get("count").and_then(Value::as_u64) {
                let found = v.get("found_count").and_then(Value::as_u64).unwrap_or(cnt);
                metrics.push(("设备数".into(), format!("{found}/{cnt}")));
                format!("批量设备检查完成：命中 {found}/{cnt} 个设备（{duration_ms} ms）")
            } else {
                let ename = v
                    .get("name")
                    .and_then(Value::as_str)
                    .map(localize_entity_name)
                    .unwrap_or_else(|| "设备".into());
                let px = v.pointer("/position/x").and_then(Value::as_f64);
                let py = v.pointer("/position/y").and_then(Value::as_f64);
                let pos_str = match (px, py) {
                    (Some(x), Some(y)) => format!(" ({x:.0}, {y:.0})"),
                    _ => String::new(),
                };
                format!("设备深度检查完成：{ename}{pos_str}（{duration_ms} ms）")
            };
            (narration, None, None, None, None, metrics, None)
        }
        "logistic_networks" => {
            let nets = v.get("networks").and_then(Value::as_array).map_or(0, Vec::len);
            let cbots: i64 = v
                .get("total_construction_robots")
                .and_then(Value::as_i64)
                .unwrap_or_else(|| {
                    v.get("networks")
                        .and_then(Value::as_array)
                        .map(|a| {
                            a.iter()
                                .filter_map(|n| {
                                    n.pointer("/robots/construction_total")
                                        .or_else(|| n.get("all_construction_robots"))
                                        .and_then(Value::as_i64)
                                })
                                .sum()
                        })
                        .unwrap_or(0)
                });
            let lbots: i64 = v
                .get("total_logistic_robots")
                .and_then(Value::as_i64)
                .unwrap_or_else(|| {
                    v.get("networks")
                        .and_then(Value::as_array)
                        .map(|a| {
                            a.iter()
                                .filter_map(|n| {
                                    n.pointer("/robots/total")
                                        .or_else(|| n.get("all_logistic_robots"))
                                        .and_then(Value::as_i64)
                                })
                                .sum()
                        })
                        .unwrap_or(0)
                });
            let hz_cnt = v
                .get("hazard_roboports")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            metrics.push(("网络数".into(), format!("{nets}")));
            metrics.push(("机器人".into(), format!("建 {cbots} / 物 {lbots}")));
            if hz_cnt > 0 {
                metrics.push(("危险指令塔".into(), format!("{hz_cnt} 座")));
            }
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            let (narration, patch) = if hz_cnt > 0 {
                let first_pos = v
                    .pointer("/hazard_roboports/0/position")
                    .and_then(|p| Some(format!("({:.0},{:.0})", p.get("x")?.as_f64()?, p.get("y")?.as_f64()?)))
                    .unwrap_or_default();
                let banner = format!("⚠️ {hz_cnt} 座指令塔覆盖虫巢/战损区{first_pos}，需断开防机器人团灭");
                (
                    format!("物流网络预警：{nets} 张网络，建造机 {cbots} / 物流机 {lbots}，{hz_cnt} 座指令塔覆盖敌区{first_pos}（{duration_ms} ms）"),
                    Some(LiveTelemetryPatch {
                        alert_banner: Some(banner),
                        ..Default::default()
                    }),
                )
            } else {
                (
                    format!("物流网络巡检完成：{nets} 张网络，建造机 {cbots} / 物流机 {lbots}（{duration_ms} ms）"),
                    None,
                )
            };
            (narration, None, None, None, None, metrics, patch)
        }
        "ai_order_upgrade" => {
            let n = v.get("ordered_count").or_else(|| v.get("marked_count")).and_then(Value::as_u64).unwrap_or(0);
            metrics.push(("标记数".into(), format!("{n}")));
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            (
                format!("绿图升级标记完成：已标记 {n} 个建筑等待机器人升级（{duration_ms} ms）"),
                None,
                None,
                None,
                None,
                metrics,
                None,
            )
        }
        "ai_order_deconstruct" => {
            let n = v.get("ordered_count").or_else(|| v.get("marked_count")).and_then(Value::as_u64).unwrap_or(0);
            let red_p = v.get("redundant_interior_pipes_ordered").and_then(Value::as_u64).unwrap_or(0);
            let red_b = v.get("redundant_interior_belts_ordered").and_then(Value::as_u64).unwrap_or(0);
            let dead_t = v.get("dead_tail_belts_ordered").and_then(Value::as_u64).unwrap_or(0);
            metrics.push(("标记数".into(), format!("{n}")));
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            let extra = if red_p > 0 || red_b > 0 {
                format!("（冗余直管 {red_p} / 冗余直带 {red_b}）")
            } else if dead_t > 0 {
                format!("（含废弃尾带 {dead_t} 格）")
            } else {
                String::new()
            };
            (
                format!("红图拆除标记完成：已标记 {n} 个目标等待机器人拆除{extra}（{duration_ms} ms）"),
                None,
                None,
                None,
                None,
                metrics,
                None,
            )
        }
        "ai_transfer" => {
            let put_n: i64 = v.get("put").and_then(Value::as_object).map(|m| m.values().filter_map(Value::as_i64).sum()).unwrap_or(0);
            let take_n: i64 = v.get("taken").and_then(Value::as_object).map(|m| m.values().filter_map(Value::as_i64).sum()).unwrap_or(0);
            metrics.push(("装入/取出".into(), format!("+{put_n} / -{take_n}")));
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            (
                format!("物料装卸完成：装入 {put_n} 件，取出 {take_n} 件（{duration_ms} ms）"),
                None,
                None,
                None,
                None,
                metrics,
                None,
            )
        }
        "audit_belt_network" => {
            let sum = v.get("summary").and_then(Value::as_object);
            let sum_u64 = |k: &str| sum.and_then(|s| s.get(k)).and_then(Value::as_u64).unwrap_or(0);
            let unpaired_ug = sum_u64("unpaired_underground_belts") + sum_u64("unpaired_underground_ghosts");
            let summary_total = sum_u64("head_on_belts")
                + unpaired_ug
                + sum_u64("contaminated_lanes")
                + sum_u64("obstacle_or_1tile_gaps")
                + sum_u64("consumer_belt_mismatches");
            let issues = v
                .get("total_issues")
                .and_then(Value::as_u64)
                .unwrap_or_else(|| {
                    if sum.is_some() {
                        summary_total
                    } else {
                        v.get("mixed_lane_count").and_then(Value::as_u64).unwrap_or(0)
                    }
                });
            let truncated = v.get("truncated").and_then(Value::as_bool).unwrap_or(false);
            let is_fast_mixed = v.get("fast_path").and_then(Value::as_str) == Some("only_mixed_lanes");
            let scanned = v.get("belts_scanned").and_then(Value::as_u64).unwrap_or(0);
            let total = v.get("belts_total").and_then(Value::as_u64).unwrap_or(scanned);
            let scope_tag = if args.contains_key("position") || (args.contains_key("x") && args.contains_key("y")) {
                format!("（局部@{}）", pos_label(args))
            } else if args.contains_key("area") {
                "（局部区域）".to_owned()
            } else {
                String::new()
            };
            metrics.push(("异常".into(), format!("{issues} 处")));
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            let extra = if unpaired_ug > 0 {
                format!("，含未配对地下带 {unpaired_ug} 处")
            } else if truncated && total > 0 && is_fast_mixed {
                format!("，快扫命中上限（扫 {scanned}/{total}）")
            } else if truncated && total > 0 {
                format!("，仅扫 {scanned}/{total}")
            } else {
                String::new()
            };
            (
                format!("传送带体检完成{scope_tag}：检出 {issues} 处异常{extra}（{duration_ms} ms）"),
                None,
                None,
                None,
                None,
                metrics,
                None,
            )
        }
        "audit_pollution" => {
            let in_cloud = v
                .get("spawners_in_cloud_count")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let near_cloud = v
                .get("spawners_near_cloud_count")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let nests = v
                .get("threatened_spawners")
                .and_then(Value::as_array)
                .map(|a| a.len() as u64)
                .or_else(|| v.pointer("/threatened_spawners/total").and_then(Value::as_u64))
                .or_else(|| v.get("threatened_spawners_count").and_then(Value::as_u64))
                .unwrap_or(in_cloud + near_cloud);
            let active_destroyed = v
                .get("active_destroyed_alerts_count")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let active_total = v
                .get("active_attack_alerts_count")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let active_attack = active_total.saturating_sub(active_destroyed);
            let uncharted_abs = v
                .get("uncharted_spawners_absorbing_pollution")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let sp_abs_rate = v
                .pointer("/statistics/spawner_absorption_per_min")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let evo = v
                .pointer("/evolution/percent")
                .and_then(Value::as_f64)
                .map(|p| format!("{p:.1}%"))
                .or_else(|| {
                    v.pointer("/evolution/total")
                        .or_else(|| v.pointer("/evolution/factor"))
                        .or_else(|| v.get("evolution_factor"))
                        .and_then(Value::as_f64)
                        .map(|f| format!("{:.1}%", f * 100.0))
                });
            if active_total > 0 {
                metrics.push(("实战告警".into(), format!("毁 {active_destroyed} / 袭 {active_attack}")));
            }
            metrics.push(("受威胁虫巢".into(), format!("{nests} 处")));
            if let Some(ref e) = evo {
                metrics.push(("进化度".into(), e.clone()));
            }
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            let (narration, patch) = if active_total > 0 {
                let loc = v
                    .pointer("/active_attack_zones/0/position")
                    .and_then(|p| Some(format!("({:.0},{:.0})", p.get("x")?.as_f64()?, p.get("y")?.as_f64()?)))
                    .unwrap_or_default();
                let banner = format!("防线告警：发现 {active_destroyed} 处被毁 / {active_attack} 处受袭{loc}");
                let nest_tail = if in_cloud > 0 {
                    format!("已探明受激虫巢 {in_cloud} 处")
                } else {
                    "外围未探明虫巢来袭，建议向受袭方向补雷达/加固防线".to_owned()
                };
                (
                    format!("污染防线告警：{active_destroyed} 处建筑被毁、{active_attack} 处正遭虫袭{loc}（{nest_tail}，{duration_ms} ms）"),
                    Some(LiveTelemetryPatch {
                        alert_banner: Some(banner),
                        ..Default::default()
                    }),
                )
            } else if in_cloud > 0 {
                (
                    format!("污染预警巡检：发现 {in_cloud} 处虫巢已进入污染云（共 {nests} 处受威胁，{duration_ms} ms）"),
                    None,
                )
            } else if uncharted_abs {
                (
                    format!("污染预警巡检：未探索区虫巢正吸收污染（{sp_abs_rate:.1}/m），建议外推雷达侦察（{duration_ms} ms）"),
                    None,
                )
            } else if nests > 0 {
                (
                    format!("污染预警巡检：发现 {nests} 处虫巢逼近污染区边缘（{duration_ms} ms）"),
                    None,
                )
            } else {
                (
                    format!("污染预警巡检完成：已探索污染区暂无受激虫巢（{duration_ms} ms）"),
                    None,
                )
            };
            (narration, None, None, None, None, metrics, patch)
        }
        "trains" => {
            let tr_cnt = v
                .get("trains")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            let st_cnt = v
                .get("stops")
                .or_else(|| v.get("stations"))
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            metrics.push(("列车".into(), format!("{tr_cnt} 列")));
            metrics.push(("站台".into(), format!("{st_cnt} 座")));
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            (
                format!("铁路调度状态读取完成：{tr_cnt} 列列车，{st_cnt} 座车站（{duration_ms} ms）"),
                None,
                None,
                None,
                None,
                metrics,
                None,
            )
        }
        "diagnose_product" => {
            let item = v
                .get("item")
                .and_then(Value::as_str)
                .map(localize_entity_name)
                .unwrap_or_else(|| "产线".into());
            let kind = v.pointer("/root_cause/kind").and_then(Value::as_str).unwrap_or("ok");
            let kind_cn = match kind {
                "healthy_or_demand_limited" => "产线正常",
                "insufficient_capacity" => "产能不足",
                "output_backed_up" => "成品满堵",
                "delivery_deadlock" => "供需堵死",
                "contaminated_belt" | "belt_contamination" => "混带污染",
                "no_feed_connected" => "未接料带",
                "no_power" => "设备断电",
                "no_fuel" => "燃料耗尽",
                "no_producers_built" => "尚未建线",
                _ => "存在瓶颈",
            };
            let dd = v.pointer("/causal_chain/0/downstream_demand");
            let detail_suffix = if let Some(d) = dd.filter(|x| x.is_object()) {
                let starved = d.get("consumers_starved").and_then(Value::as_u64).unwrap_or(0);
                let total = d.get("consumers_total").and_then(Value::as_u64).unwrap_or(0);
                let prod = d.get("actual_prod_per_min").and_then(Value::as_f64).unwrap_or(0.0);
                let dem = d.get("estimated_demand_per_min").and_then(Value::as_f64).unwrap_or(0.0);
                if starved > 0 && dem > 0.0 {
                    format!("，{starved}/{total} 下游缺料，{prod:.0}/m < 需求 {dem:.0}/m")
                } else {
                    String::new()
                }
            } else {
                String::new()
            };
            metrics.push(("产线".into(), item.clone()));
            metrics.push(("根因".into(), kind_cn.into()));
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            (
                format!("断链溯源「{item}」：{kind_cn}{detail_suffix}（{duration_ms} ms）"),
                None,
                None,
                None,
                None,
                metrics,
                None,
            )
        }
        "ai_flush_belt" => {
            let cleaned = v.get("belts_cleaned").and_then(Value::as_u64).unwrap_or(0);
            let dirty = v.get("dirty_belts_found").and_then(Value::as_u64).unwrap_or(cleaned);
            metrics.push(("清带数".into(), format!("{cleaned}/{dirty} 格")));
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            (
                format!("传送带原位清渣完成：清理 {cleaned}/{dirty} 格（{duration_ms} ms）"),
                None,
                None,
                None,
                None,
                metrics,
                None,
            )
        }
        "ai_repair" => {
            let rep = v
                .get("repaired_count")
                .or_else(|| v.get("repaired"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            metrics.push(("修复".into(), format!("{rep} 处")));
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            (
                format!("设施抢修完成：修复 {rep} 处受损建筑（{duration_ms} ms）"),
                None,
                None,
                None,
                None,
                metrics,
                None,
            )
        }
        "ai_fetch_items" => {
            let taken_n: i64 = v
                .get("fetched")
                .or_else(|| v.get("taken"))
                .and_then(Value::as_object)
                .map(|m| m.values().filter_map(Value::as_i64).sum())
                .unwrap_or(0);
            metrics.push(("取货".into(), format!("{taken_n} 件")));
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            (
                format!("商城配货完成：共取回 {taken_n} 件物料（{duration_ms} ms）"),
                None,
                None,
                None,
                None,
                metrics,
                None,
            )
        }
        "ai_place_ghosts" => {
            let placed = v
                .get("placed_count")
                .or_else(|| v.get("ghosts_placed"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            metrics.push(("虚影".into(), format!("{placed} 个")));
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            (
                format!("虚影规划完成：下放 {placed} 个建筑虚影（{duration_ms} ms）"),
                None,
                None,
                None,
                None,
                metrics,
                None,
            )
        }
        "scan_area_obstacles" => {
            let cnt = v.get("total").or_else(|| v.get("obstacles_count")).and_then(Value::as_u64).unwrap_or(0);
            metrics.push(("障碍数".into(), format!("{cnt}")));
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            (
                format!("障碍勘察完成：发现 {cnt} 处树木/岩石障碍（{duration_ms} ms）"),
                None,
                None,
                None,
                None,
                metrics,
                None,
            )
        }
        "check_bot_coverage" => {
            let cov = v.get("covered").and_then(Value::as_bool).unwrap_or(false);
            let bots = v.get("construction_robots").and_then(Value::as_u64).unwrap_or(0);
            let hit = v.get("cache_hit").and_then(Value::as_bool).unwrap_or(false);
            metrics.push(("覆盖".into(), if cov { "已覆盖".into() } else { "未覆盖".into() }));
            metrics.push(("建造机".into(), format!("{bots}")));
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            let src = if hit { "缓存命中" } else { "实时刷新" };
            (
                format!(
                    "机器人覆区查询（{src}）：{}，建造机 {bots} 台（{duration_ms} ms）",
                    if cov { "区域已覆盖" } else { "区域未覆盖" }
                ),
                None,
                None,
                None,
                None,
                metrics,
                None,
            )
        }
        "get_ghost_progress" => {
            let rem = v.get("remaining_ghosts").and_then(Value::as_u64).unwrap_or(0);
            let stalled = v.get("stalled").and_then(Value::as_bool).unwrap_or(false);
            let pct_s = v
                .get("built_pct")
                .and_then(Value::as_f64)
                .map(|p| format!("，完工 {p:.0}%"))
                .unwrap_or_default();
            metrics.push(("剩余虚影".into(), format!("{rem}")));
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            (
                format!(
                    "虚影进度核验：剩余 {rem} 个虚影{pct_s}{}（{duration_ms} ms）",
                    if stalled { "，存在缺料/受阻停滞" } else if rem == 0 { "，已全部完工" } else { "，建造机施工中" }
                ),
                None,
                None,
                None,
                None,
                metrics,
                None,
            )
        }
        "ai_personal_logistics" => {
            let act = v.get("action").and_then(Value::as_str).unwrap_or("get");
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            let narration = match act {
                "set" => {
                    let n = v.get("upserted_count").and_then(Value::as_u64).unwrap_or(0);
                    metrics.push(("请求项".into(), format!("{n} 项")));
                    format!("个人物流配置已更新：写入 {n} 项自动补货/回收规则（{duration_ms} ms）")
                }
                "trash_items" => {
                    let n = v.get("total_trashed").and_then(Value::as_u64).unwrap_or(0);
                    metrics.push(("回收数".into(), format!("{n} 件")));
                    format!("已将 {n} 件背包物品移入物流回收槽（{duration_ms} ms）")
                }
                "remove" | "clear" => format!("个人物流请求列表已清理（{duration_ms} ms）"),
                _ => format!("个人物流状态读取完成（{duration_ms} ms）"),
            };
            (narration, None, None, None, None, metrics, None)
        }
        "ai_mine" => {
            if v.get("batch").and_then(Value::as_bool) == Some(true) {
                let mined = v["mined_count"].as_u64().unwrap_or(0);
                let planned = v["planned_count"].as_u64().unwrap_or(mined);
                let gained = v["total_gained"].as_i64().unwrap_or(0);
                metrics.push(("批量拆除".into(), format!("{mined}/{planned}")));
                metrics.push(("回收件数".into(), format!("+{gained}")));
                metrics.push(("耗时".into(), format!("{duration_ms} ms")));
                let mut items = vec![
                    ("批量拆除".into(), format!("{mined}/{planned} 台")),
                    ("总回收".into(), format!("+{gained}")),
                ];
                if let Some(g) = v.get("gained").and_then(Value::as_object) {
                    for (k, n) in g.iter().take(6) {
                        items.push((localize_entity_name(k), format!("+{}", n.as_i64().unwrap_or(0))));
                    }
                }
                (
                    format!("批量拆除完成：回收 {mined}/{planned} 台设备，共 +{gained} 件进背包（{duration_ms} ms）"),
                    Some("summary".into()),
                    None,
                    Some(VisualPayload::Summary { items }),
                    None,
                    metrics,
                    None,
                )
            } else {
                let tgt = v["target"]
                    .as_str()
                    .map(localize_entity_name)
                    .unwrap_or_else(|| "目标".into());
                let gained = v["total_gained"].as_i64().unwrap_or(0);
                metrics.push(("采集目标".into(), tgt.clone()));
                metrics.push(("本次收获".into(), format!("+{gained}")));
                metrics.push(("耗时".into(), format!("{duration_ms} ms")));
                let mut items = vec![("目标".into(), tgt.clone()), ("总收获".into(), format!("+{gained}"))];
                if let Some(g) = v.get("gained").and_then(Value::as_object) {
                    for (k, n) in g {
                        items.push((localize_entity_name(k), format!("+{}", n.as_i64().unwrap_or(0))));
                    }
                }
                (
                    format!("AI 工程师完成采集 {tgt}，共收获 {gained} 件进背包"),
                    Some("summary".into()),
                    None,
                    Some(VisualPayload::Summary { items }),
                    None,
                    metrics,
                    None,
                )
            }
        }
        "ai_craft" => {
            let rec = v["recipe"]
                .as_str()
                .map(localize_entity_name)
                .unwrap_or_else(|| "物品".into());
            let q = v["queued"].as_i64().unwrap_or(0);
            let done = v["completed"].as_bool().unwrap_or(false);
            metrics.push(("配方".into(), rec.clone()));
            metrics.push(("数量".into(), format!("×{q}")));
            metrics.push(("状态".into(), if done { "已完成".into() } else { "制作中".into() }));
            (
                format!("AI 工程师手搓 {rec} ×{q} {}", if done { "已完成" } else { "已入队" }),
                Some("summary".into()),
                None,
                Some(VisualPayload::Summary {
                    items: vec![
                        ("手搓配方".into(), rec),
                        ("制作数量".into(), format!("×{q}")),
                        ("状态".into(), if done { "已入背包".into() } else { "队列制作中".into() }),
                    ],
                }),
                None,
                metrics,
                None,
            )
        }
        "ai_place" => {
            let placed = v["placed_count"].as_u64().unwrap_or(0);
            let failed = v["failed_count"].as_u64().unwrap_or(0);
            metrics.push(("已放置".into(), format!("{placed}")));
            metrics.push(("未放置".into(), format!("{failed}")));
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            let mut items = Vec::new();
            let mut placed_parts = Vec::new();
            if let Some(cons) = v.get("consumed").and_then(Value::as_object) {
                for (k, cnt) in cons {
                    let n = cnt.as_u64().unwrap_or(0);
                    let cn = localize_entity_name(k);
                    items.push((format!("消耗 {cn}"), format!("-{n}")));
                    if n > 0 && placed_parts.len() < 3 {
                        placed_parts.push(format!("{cn} ×{n}"));
                    }
                }
            }
            if placed_parts.is_empty()
                && let Some(pl) = v.get("placed").and_then(Value::as_array)
            {
                let mut counts: std::collections::BTreeMap<String, u64> = std::collections::BTreeMap::new();
                for e in pl {
                    if let Some(nm) = e.get("name").and_then(Value::as_str) {
                        *counts.entry(localize_entity_name(nm)).or_insert(0) += 1;
                    }
                }
                for (cn, n) in counts.into_iter().take(3) {
                    placed_parts.push(format!("{cn} ×{n}"));
                }
            }
            if items.is_empty() {
                items.push(("结果".into(), format!("放置 {placed} / 跳过 {failed}")));
            }
            let narration = if !placed_parts.is_empty() {
                if failed > 0 {
                    format!(
                        "AI 工程师放置了 {}（跳过 {failed} 个，{duration_ms} ms）",
                        placed_parts.join("、")
                    )
                } else {
                    format!(
                        "AI 工程师放置了 {}（{duration_ms} ms）",
                        placed_parts.join("、")
                    )
                }
            } else {
                format!("AI 工程师从背包放置了 {placed} 个建筑（跳过 {failed} 个，{duration_ms} ms）")
            };
            (
                narration,
                Some("summary".into()),
                None,
                Some(VisualPayload::Summary { items }),
                None,
                metrics,
                None,
            )
        }
        "ai_rotate" => {
            let ename = v
                .pointer("/entity/name")
                .and_then(Value::as_str)
                .map(localize_entity_name)
                .unwrap_or_else(|| "建筑".into());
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
                    None,
                )
            } else {
                metrics.push(("朝向".into(), after_dir.into()));
                let mut items = vec![("建筑".into(), ename.clone()), ("当前朝向".into(), after_dir.into())];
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
                    None,
                )
            }
        }
        "ai_configure" => {
            let ename = v
                .pointer("/entity/name")
                .and_then(Value::as_str)
                .map(localize_entity_name)
                .unwrap_or_else(|| "建筑".into());
            let pos_suffix = match (
                v.pointer("/entity/position/x").and_then(Value::as_f64),
                v.pointer("/entity/position/y").and_then(Value::as_f64),
            ) {
                (Some(x), Some(y)) => format!(" ({x:.0}, {y:.0})"),
                _ => String::new(),
            };
            let cnt = v.get("configured_count").and_then(Value::as_u64);
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            if let Some(n) = cnt {
                metrics.push(("已配置".into(), format!("{n} 个")));
                (
                    format!("AI 工程师原地批量配置了 {n} 个建筑（{duration_ms} ms）"),
                    Some("summary".into()),
                    None,
                    Some(VisualPayload::Summary {
                        items: vec![("批量配置".into(), format!("{n} 个"))],
                    }),
                    None,
                    metrics,
                    None,
                )
            } else {
                let changes: Vec<String> = v
                    .get("changes")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_str)
                            .map(localize_configure_change)
                            .collect()
                    })
                    .unwrap_or_default();
                let desc = if changes.is_empty() {
                    "已更新".to_owned()
                } else {
                    changes.join("，")
                };
                metrics.push(("配置".into(), desc.clone()));
                (
                    format!("AI 工程师已原地配置 {ename}{pos_suffix}（{desc}，{duration_ms} ms）"),
                    Some("summary".into()),
                    None,
                    Some(VisualPayload::Summary {
                        items: vec![("建筑".into(), format!("{ename}{pos_suffix}")), ("更改".into(), desc)],
                    }),
                    None,
                    metrics,
                    None,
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
                None,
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
            let title = v
                .get("title")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty());
            let mission_update = title.map(|t| MissionUpdate {
                title: Some(t.trim().to_owned()),
                category: Some("脚本编排".into()),
                status: Some(MissionStatus::Done),
                detail: Some(format!("编排 {calls} 次底层调用")),
                progress_pct: Some(100),
                tasks: None,
            });
            (
                format!("Code Mode 脚本执行完成（共调用 {calls} 次公平 SDK，耗时 {duration_ms} ms）"),
                Some("summary".into()),
                None,
                Some(VisualPayload::Summary { items }),
                None,
                metrics,
                mission_update.map(|mu| LiveTelemetryPatch {
                    mission_update: Some(mu),
                    ..Default::default()
                }),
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
                None,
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
                None,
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
                None,
            )
        }
        "scan_belt_lines" => {
            let total = v["lines_total"].as_u64().unwrap_or(0);
            let anom = v.pointer("/summary/lines_with_anomalies").and_then(Value::as_u64).unwrap_or(0);
            let stray = v.pointer("/summary/stray_or_orphan_items").and_then(Value::as_u64).unwrap_or(0);
            let misw = v.pointer("/summary/miswired_consumers").and_then(Value::as_u64).unwrap_or(0);
            let dead = v.pointer("/summary/dead_feeder_lines").and_then(Value::as_u64).unwrap_or(0);
            metrics.push(("连通带线".into(), format!("{total} 条")));
            metrics.push(("异常带线".into(), format!("{anom} 条")));
            if misw > 0 {
                metrics.push(("错接消费".into(), format!("{misw} 处")));
            }
            if stray > 0 {
                metrics.push(("孤立余料".into(), format!("{stray} 类")));
            }
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            let narration = if anom > 0 {
                format!("整线带图扫描完成：共 {total} 条连通带线，检出异常 {anom} 条（错接 {misw} / 余料 {stray} / 废线 {dead}）")
            } else {
                format!("整线带图扫描完成：共 {total} 条连通带线，上下游源汇匹配健康")
            };
            let items = vec![
                ("连通带线".into(), format!("{total} 条")),
                ("异常带线".into(), format!("{anom} 条")),
                ("错接消费者".into(), format!("{misw} 处")),
                ("孤立余料".into(), format!("{stray} 类")),
                ("废旧支线".into(), format!("{dead} 条")),
            ];
            (
                narration,
                Some("summary".into()),
                None,
                Some(VisualPayload::Summary { items }),
                None,
                metrics,
                None,
            )
        }
        _ => {
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            let alert = v
                .get("action_nudge")
                .and_then(Value::as_str)
                .filter(|s| s.contains("CRITICAL") || s.contains("[P0]"))
                .and_then(sanitize_obs_alert);
            let mut items = Vec::new();
            if let Some(obj) = v.as_object() {
                for (k, val) in obj.iter() {
                    if matches!(k.as_str(), "force" | "surface" | "action_nudge" | "optimization_signals") {
                        continue;
                    }
                    let s = match val {
                        Value::String(st) => st.clone(),
                        Value::Number(n) => n.to_string(),
                        Value::Bool(b) => b.to_string(),
                        Value::Array(a) => format!("{} 项", a.len()),
                        Value::Object(o) => format!("{} 项", o.len()),
                        Value::Null => "—".into(),
                    };
                    items.push((k.clone(), s));
                    if items.len() >= 6 {
                        break;
                    }
                }
            }
            let patch = alert.map(|a| LiveTelemetryPatch {
                alert_banner: Some(a),
                ..Default::default()
            });
            (
                format!("{}完成（{duration_ms} ms）", localize_tool_name(tool)),
                Some("summary".into()),
                None,
                Some(VisualPayload::Summary { items }),
                None,
                metrics,
                patch,
            )
        }
    }
}

/// Map common Factorio 2.0 / Space Age technology slugs to clean Simplified Chinese display names
/// for viewer-facing OBS Command Deck panels, preserving trailing numeric tiers (e.g. `-3` -> ` 3`).
pub fn localize_tech_name(slug: &str) -> String {
    let trimmed = slug.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c)) {
        return trimmed.to_owned();
    }
    let (base, tier) = match trimmed.rsplit_once('-') {
        Some((b, t)) if !t.is_empty() && t.bytes().all(|c| c.is_ascii_digit()) => (b, Some(t)),
        _ => (trimmed, None),
    };
    let cn = match base {
        "physical-projectile-damage" => "动能武器伤害",
        "weapon-shooting-speed" => "武器射速",
        "stronger-explosives" => "高爆炸药",
        "refined-flammables" => "精炼易燃物",
        "laser-weapons-damage" => "激光武器伤害",
        "laser-shooting-speed" => "激光射速",
        "electric-weapons-damage" => "电磁武器伤害",
        "artillery-shell-range" => "重炮射程",
        "artillery-shell-speed" => "重炮射速",
        "artillery-shell-damage" => "重炮伤害",
        "rocketry" => "火箭弹",
        "explosive-rocketry" => "高爆火箭弹",
        "flamethrower" => "火焰喷射器",
        "military" => "军事科技",
        "military-science-pack" => "军事科技包",
        "chemical-science-pack" => "化学科技包",
        "production-science-pack" => "生产科技包",
        "utility-science-pack" => "实用科技包",
        "space-science-pack" => "太空科技包",
        "automation" => "自动化",
        "logistics" => "物流学",
        "logistic-system" => "物流系统",
        "construction-robotics" => "建造机器人",
        "logistic-robotics" => "物流机器人",
        "robotics" => "机器人技术",
        "worker-robots-speed" => "作业机器人速度",
        "worker-robots-storage" => "作业机器人载货量",
        "follower-robot-count" => "战斗机器人数量",
        "inserter-capacity-bonus" => "机械臂容量加成",
        "bulk-inserter" => "大容量机械臂",
        "research-speed" => "科研速度",
        "mining-productivity" => "采矿产能",
        "steel-axe" => "钢镐",
        "toolbelt" => "工具腰带",
        "rocket-silo" => "火箭发射井",
        "rocket-fuel" => "火箭燃料",
        "low-density-structure" => "低密度结构",
        "processing-unit" => "处理器",
        "rocket-part-productivity" => "火箭部件产能",
        "space-platform" => "空间平台",
        "space-platform-thruster" => "空间平台推进器",
        "planet-discovery-vulcanus" => "发现火神星",
        "planet-discovery-fulgora" => "发现雷神星",
        "planet-discovery-gleba" => "发现句芒星",
        "planet-discovery-aquilo" => "发现玄冥星",
        "advanced-oil-processing" => "高级原油处理",
        "coal-liquefaction" => "煤炭液化",
        "nuclear-power" => "核能发电",
        "kovarex-enrichment-process" => "浓缩铀工艺",
        "solar-energy" => "太阳能",
        "electric-energy-accumulators" => "蓄电池",
        "electric-energy-distribution" => "输配电网络",
        "railway" => "铁路运输",
        "automated-rail-transportation" => "自动化铁路",
        "elevated-rail" => "高架铁路",
        "braking-force" => "列车制动力",
        "fluid-wagon" => "液罐车厢",
        "tank" => "坦克",
        "power-armor" => "能量装甲",
        "power-armor-mk2" => "能量装甲 MK2",
        "mech-armor" => "机甲装甲",
        "personal-roboport-equipment" => "便携式机器人港",
        "personal-roboport-mk2-equipment" => "便携式机器人港 MK2",
        "personal-laser-defense-equipment" => "便携激光防御",
        "exoskeleton-equipment" => "外骨骼模块",
        "battery-equipment" => "电池组模块",
        "battery-mk2-equipment" => "电池组模块 MK2",
        "fission-reactor-equipment" => "便携核裂变堆",
        "energy-shield-equipment" => "能量护盾",
        "energy-shield-mk2-equipment" => "能量护盾 MK2",
        "speed-module" => "速度插件",
        "efficiency-module" => "节能插件",
        "productivity-module" => "产能插件",
        "quality-module" => "品质插件",
        "effect-transmission" => "效果分享塔",
        "uranium-processing" => "铀矿处理",
        "uranium-ammo" => "贫铀弹药",
        "defender" => "防御无人机",
        "distractor" => "掩护无人机",
        "destroyer" => "毁灭无人机",
        "gun-turret" => "机枪炮塔",
        "laser-turret" => "激光炮塔",
        "stone-wall" => "石墙",
        "gate" => "闸门",
        "land-mine" => "地雷",
        "cliff-explosives" => "悬崖炸药",
        "concrete" => "混凝土",
        "landfill" => "填海材料",
        "spidertron" => "蜘蛛机甲",
        "atomic-bomb" => "原子弹",
        _ => return trimmed.to_owned(),
    };
    match tier {
        Some(t) => format!("{cn} {t}"),
        None => cn.to_owned(),
    }
}

/// Map common Factorio 2.0 / Space Age resource, entity, and building slugs to clean
/// Simplified Chinese names for viewer-facing OBS logs (`find_resources`, `ai_configure`, `ai_rotate`).
pub fn localize_entity_name(slug: &str) -> String {
    let trimmed = slug.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c)) {
        return trimmed.to_owned();
    }
    let lower = trimmed.to_ascii_lowercase();
    match lower.as_str() {
        "iron-ore" => "铁矿",
        "copper-ore" => "铜矿",
        "coal" => "煤炭",
        "stone" => "石矿",
        "uranium-ore" => "铀矿",
        "crude-oil" | "crude" => "原油",
        "petroleum-gas" | "petro" => "石油气",
        "light-oil" | "light" => "轻油",
        "heavy-oil" | "heavy" => "重油",
        "sulfuric-acid" => "硫酸",
        "lubricant" | "lubri" => "润滑油",
        "water" => "水",
        "steam" => "蒸汽",
        "wood" => "木材",
        "stone-brick" => "石砖",
        "concrete" => "混凝土",
        "refined-concrete" => "钢筋混凝土",
        "landfill" => "填海材料",
        "solid-fuel" | "solid" => "固体燃料",
        "explosives" => "炸药",
        "cliff-explosives" => "悬崖炸药",
        "wooden-chest" => "木箱",
        "iron-chest" => "铁箱",
        "steel-chest" => "钢箱",
        "passive-provider-chest" => "被动供应箱",
        "active-provider-chest" => "主动供应箱",
        "storage-chest" => "储物箱",
        "requester-chest" => "按需箱",
        "buffer-chest" => "缓冲箱",
        "inserter" => "电力机械臂",
        "burner-inserter" => "热能机械臂",
        "long-handed-inserter" => "加长机械臂",
        "fast-inserter" => "高速机械臂",
        "bulk-inserter" => "大容量机械臂",
        "stack-inserter" => "堆叠机械臂",
        "transport-belt" => "传送带",
        "fast-transport-belt" => "快速传送带",
        "express-transport-belt" => "极速传送带",
        "underground-belt" => "地下传送带",
        "fast-underground-belt" => "快速地下带",
        "express-underground-belt" => "极速地下带",
        "splitter" => "分流器",
        "fast-splitter" => "快速分流器",
        "express-splitter" => "极速分流器",
        "assembling-machine-1" => "一级组装机",
        "assembling-machine-2" => "二级组装机",
        "assembling-machine-3" => "三级组装机",
        "chemical-plant" => "化工厂",
        "oil-refinery" => "炼油厂",
        "stone-furnace" => "石炉",
        "steel-furnace" => "钢炉",
        "electric-furnace" => "电炉",
        "electric-mining-drill" => "电力采矿机",
        "burner-mining-drill" => "热能采矿机",
        "pumpjack" => "抽油机",
        "roboport" => "机器人指令平台",
        "construction-robot" => "建造机器人",
        "logistic-robot" => "物流机器人",
        "dead-grey-trunk" | "dead-dry-hairy-tree" | "dead-tree-desert" | "dry-tree" | "dry-hairy-tree" => "枯木",
        "big-rock" | "big-sand-rock" => "岩石",
        "huge-rock" => "巨石",
        "constant-combinator" => "常量运算器",
        "arithmetic-combinator" => "算术运算器",
        "decider-combinator" => "判断运算器",
        "selector-combinator" => "选择运算器",
        "train-stop" => "火车站",
        "locomotive" => "机车",
        "cargo-wagon" => "货运车厢",
        "fluid-wagon" => "液罐车厢",
        "gun-turret" => "机枪炮塔",
        "laser-turret" => "激光炮塔",
        "flamethrower-turret" => "火焰炮塔",
        "boiler" => "锅炉",
        "steam-engine" => "蒸汽机",
        "steam-turbine" => "汽轮机",
        "solar-panel" => "太阳能板",
        "accumulator" => "蓄电池",
        "pipe" => "管道",
        "pipe-to-ground" => "地下管道",
        "storage-tank" => "储液罐",
        "stone-wall" => "石墙",
        "gate" => "闸门",
        "radar" => "雷达",
        "pump" => "管道泵",
        "offshore-pump" => "抽水泵",
        "small-electric-pole" => "小型电线杆",
        "medium-electric-pole" => "中型电线杆",
        "big-electric-pole" => "大型电线杆",
        "substation" => "变电站",
        "rocket-silo" => "火箭发射井",
        "lab" => "研究中心",
        "iron-plate" => "铁板",
        "copper-plate" => "铜板",
        "steel-plate" => "钢板",
        "iron-gear-wheel" => "铁齿轮",
        "copper-cable" => "铜线",
        "electronic-circuit" => "电子电路",
        "advanced-circuit" => "高级电路",
        "processing-unit" => "处理器",
        "plastic-bar" => "塑料",
        "sulfur" => "硫磺",
        "battery" => "电池",
        "engine-unit" | "engin" => "内燃机",
        "electric-engine-unit" => "电动机",
        "flying-robot-frame" => "机器人框架",
        "grenade" => "手雷",
        "iron-stick" => "铁棍",
        "low-density-structure" => "低密度结构",
        "rocket-fuel" => "火箭燃料",
        "firearm-magazine" => "标准弹匣",
        "piercing-rounds-magazine" => "穿甲弹匣",
        "uranium-rounds-magazine" => "贫铀弹匣",
        "repair-pack" => "维修包",
        "automation-science-pack" => "自动化科技包",
        "logistic-science-pack" => "物流科技包",
        "military-science-pack" => "军事科技包",
        "chemical-science-pack" => "化学科技包",
        "production-science-pack" => "生产科技包",
        "utility-science-pack" => "实用科技包",
        "space-science-pack" => "太空科技包",
        _ => return trimmed.to_owned(),
    }
    .to_owned()
}

fn localize_configure_change(raw: &str) -> String {
    if let Some(n) = raw.strip_prefix("bar=") {
        return format!("限格 {n}");
    }
    if raw == "clear_bar" {
        return "解除限格".into();
    }
    if let Some(r) = raw.strip_prefix("recipe=") {
        return format!("配方 {}", localize_entity_name(r));
    }
    if raw == "clear_recipe" {
        return "清除配方".into();
    }
    if raw == "clear_splitter_filter" {
        return "清除分流过滤".into();
    }
    if let Some(f) = raw.strip_prefix("filter=") {
        return format!("过滤 {}", localize_entity_name(f));
    }
    if let Some(v) = raw.strip_prefix("logistic_connect=") {
        return if v == "true" { "连接物流网".into() } else { "断开物流网".into() };
    }
    if let Some(inner) = raw.strip_prefix("logistic(").and_then(|s| s.strip_suffix(')')) {
        return format!("物流条件 {inner}");
    }
    if let Some(inner) = raw.strip_prefix("circuit(").and_then(|s| s.strip_suffix(')')) {
        return format!("电路条件 {inner}");
    }
    if let Some(v) = raw.strip_prefix("circuit_set_recipe=") {
        return if v == "true" { "开启电路设配方".into() } else { "关闭电路设配方".into() };
    }
    if let Some(n) = raw.strip_prefix("signals=") {
        return format!("设置 {n} 项常量信号");
    }
    if raw == "clear_signals" {
        return "清空常量信号".into();
    }
    if let Some(inner) = raw.strip_prefix("arithmetic(").and_then(|s| s.strip_suffix(')')) {
        return format!("算术运算 {inner}");
    }
    if raw.starts_with("decider(") {
        return "配置判断运算器".into();
    }
    if let Some(inner) = raw.strip_prefix("selector(").and_then(|s| s.strip_suffix(')')) {
        return format!("选择运算 {inner}");
    }
    raw.to_owned()
}

/// Map MCP tool names to concise Simplified Chinese labels so fallback logs never leak raw snake_case identifiers.
pub fn localize_tool_name(tool: &str) -> String {
    match tool {
        "find_resources" => "资源点检索".into(),
        "find_entities" => "区域设施检索".into(),
        "count_entities" => "设施数量统计".into(),
        "verify_entities" => "建筑核验".into(),
        "list_surfaces" => "行星表面巡查".into(),
        "list_players" => "在线玩家查询".into(),
        "find_build_site" => "建厂选址规划".into(),
        "plan_belt_route" => "传送带路径规划".into(),
        "plan_pipe_route" => "管道路径规划".into(),
        "plan_pole_route" => "电网布线规划".into(),
        "plan_mining_outpost" => "矿区前哨规划".into(),
        "trace_item_flow" => "产线物流溯源".into(),
        "recipe_info" => "配方配比核算".into(),
        "craft_plan" => "合成依赖分析".into(),
        "item_info" => "物品属性查询".into(),
        "search_prototypes" => "原型目录检索".into(),
        "blueprint_catalog" => "内置蓝图库检索".into(),
        "blueprint_instantiate" => "蓝图实例化".into(),
        "blueprint_validate" => "蓝图校验".into(),
        "ai_wire" => "电路接线".into(),
        "ai_equip" => "装备调整".into(),
        "ai_use_item" => "物品使用".into(),
        "ai_wait" => "等待执行".into(),
        "ai_cancel" => "任务取消".into(),
        "ai_camera" => "视角同步".into(),
        "ai_spawn" => "工程师就位".into(),
        "ai_memo" => "空间备忘录".into(),
        "trains" => "铁路调度巡查".into(),
        "logistic_networks" => "物流网络巡查".into(),
        "audit_pollution" => "污染防线巡查".into(),
        "audit_belt_network" => "传送带体检".into(),
        "diagnose_product" => "产线瓶颈诊断".into(),
        "scan_belt_lines" => "传送带拓扑分析".into(),
        "ai_fetch_items" => "商城备货取料".into(),
        "ai_flush_belt" => "传送带清渣".into(),
        "ai_repair" => "建筑抢修".into(),
        "ai_place_ghosts" => "蓝图虚影部署".into(),
        "ai_personal_logistics" => "个人物流同步".into(),
        _ => "工厂指令执行".into(),
    }
}

/// Clean viewer-facing HUD / mission captions by fixing common typos and stripping
/// leaked internal orchestrator filenames or ticket prefixes (`Architect *.json`, `Critic #44`).
pub fn sanitize_obs_hud_text(raw: &str) -> String {
    let mut s = raw
        .replace('\r', " ")
        .replace('\n', " ")
        .trim()
        .replace("建筑师库存箱", "商城物资箱")
        .replace("首页区域", "主基地区域")
        .replace("加装栏杆", "设置箱格上限")
        .replace("加限量栏", "设置箱格上限")
        .replace("为北东", "为东北")
        .replace("处理器前端", "处理器上游")
        .replace("取料插件", "取料机械臂")
        .replace("指令平台电网", "指令平台网格")
        .replace("交流电供电", "高级电路供料")
        .replace("交流电排", "高级电路产线")
        .replace("交流电条", "高级电路产线")
        .replace("停靠表", "工位坐标表")
        .replace("停放位", "落点位")
        .replace("磁铁上限", "弹药上限")
        .replace("磁铁库存", "弹药库存")
        .replace("磁铁储备", "弹药储备")
        .replace("磁铁箱", "弹药箱")
        .replace("磁铁供弹", "弹药供弹")
        .replace("磁铁带", "弹药带")
        .replace("磁铁补给", "弹药补给")
        .replace("铁水", "铁板")
        .replace("进钢插件", "进钢机械臂")
        .replace("进铁插件", "进铁机械臂")
        .replace("进铜插件", "进铜机械臂")
        .replace("进煤插件", "进煤机械臂")
        .replace("进料插件", "进料机械臂")
        .replace("改拆插件", "改拆机械臂")
        .replace("拆掉插件", "拆掉机械臂")
        .replace("拆插件", "拆机械臂")
        .replace("商场", "商城")
        .replace("家区", "主基地")
        .replace("幽灵", "虚影")
        .replace("鬼影", "虚影")
        .replace("化工包", "化学科技包")
        .replace("批准的冲洗", "传送带清杂")
        .replace("干线车道", "主干传送带")
        .replace("主干车道", "主干传送带")
        .replace("传送车道", "传送带")
        .replace("科研车道", "科研传送带")
        .replace("实验室车道", "实验室传送带")
        .replace("铁板车道", "铁板传送带")
        .replace("单车道", "单侧带道")
        .replace("双车道", "双侧带道")
        .replace("车道", "带道")
        .replace("二号造物台", "二号组装机")
        .replace("二号制造机", "二号组装机")
        .replace("机器人港口", "机器人指令平台")
        .replace("建筑单元", "建造机器人")
        .replace("齿轮种子", "齿轮补料")
        .replace("插电机", "机械臂")
        .replace("插入机", "机械臂")
        .replace("插入器", "机械臂")
        .replace("装弹插件", "装弹机械臂")
        .replace("弹药箱插件", "弹药箱机械臂")
        .replace("段的插件", "段的机械臂")
        .replace("输出插件", "输出机械臂")
        .replace("取货插件", "取货机械臂")
        .replace("供料插件", "供料机械臂")
        .replace("补料插件", "补料机械臂")
        .replace("电杆和插件", "电杆和机械臂")
        .replace("放置插件", "放置机械臂")
        .replace("长臂插件", "加长机械臂")
        .replace("长柄机械臂", "加长机械臂")
        .replace("长臂机械臂", "加长机械臂")
        .replace("铁制机械臂", "加长机械臂")
        .replace("铁质机械臂", "加长机械臂")
        .replace("铁机械臂", "加长机械臂")
        .replace("抽取插件", "抓取机械臂")
        .replace("多余插件", "多余机械臂");
    if s.is_empty() {
        return s;
    }
    // Strip leading `{...}` / `[M1,P1,NORTH]` / `(M1,P2,WEST)` / `(-101,-40)` & truncated `(M1,P1,FAR` tag blocks
    loop {
        if s.starts_with('{')
            && let Some(end) = s.find('}')
        {
            s = s[end + 1..].trim().to_owned();
            continue;
        }
        if s.starts_with('[') {
            if let Some(end) = s.find(']') {
                let inner = s[1..end].trim();
                let looks_tag = inner.bytes().next().is_some_and(|b| b.is_ascii_alphabetic())
                    && inner.bytes().nth(1).is_some_and(|b| b.is_ascii_digit())
                    && (inner.contains(',') || inner.len() <= 16);
                if looks_tag {
                    s = s[end + 1..].trim().to_owned();
                    continue;
                }
            } else {
                let inner = s[1..].trim();
                if inner.bytes().next().is_some_and(|b| b.is_ascii_alphabetic())
                    && inner.bytes().nth(1).is_some_and(|b| b.is_ascii_digit())
                    && inner.contains(',')
                {
                    return "执行工厂自动规划".into();
                }
            }
        }
        if s.starts_with('(') {
            if let Some(end) = s.find(')') {
                let inner = s[1..end].trim();
                let looks_tag = (inner.bytes().next().is_some_and(|b| b.is_ascii_alphabetic())
                    && inner.bytes().nth(1).is_some_and(|b| b.is_ascii_digit())
                    && inner.contains(','))
                    || (inner.contains(',')
                        && inner.bytes().all(|b| b.is_ascii_digit() || b == b'-' || b == b',' || b == b' ' || b == b'.'));
                if looks_tag {
                    s = s[end + 1..].trim().to_owned();
                    continue;
                }
            } else {
                let inner = s[1..].trim();
                if inner.bytes().next().is_some_and(|b| b.is_ascii_alphabetic())
                    && inner.bytes().nth(1).is_some_and(|b| b.is_ascii_digit())
                    && inner.contains(',')
                {
                    return "执行工厂自动规划".into();
                }
            }
        }
        break;
    }
    // Strip internal orchestrator wrapper prefixes such as `Claude: ...`, `USER TOP PRIORITY: ...`, `P0 USER URGENT ...`
    for prefix in [
        "claude:",
        "user [visual] via supervisor:",
        "user visual via supervisor:",
        "supervisor:",
        "user top priority:",
        "viewer suggestion:",
        "factory_health_check:",
    ] {
        let low_now = s.to_ascii_lowercase();
        if low_now.starts_with(prefix) {
            s = s[prefix.len()..].trim().to_owned();
        }
    }
    if s.contains("单元测试")
        || s.contains("单测")
        || s.contains("守护进程")
        || s.contains("架构师")
        || s.contains("建筑师")
        || s.contains("发给 Claude")
        || s.contains("发给claude")
        || s.contains("发给Claude")
        || s.contains("新版工具")
        || s.contains("新版模块")
        || s.contains("拆除红叉闸门")
        || s.contains("回复评审")
        || s.contains("跑测试确认")
        || s.contains("读取消息")
        || s.contains("安排后续循环")
        || s.contains("后续循环")
        || s.contains("拒绝逻辑")
        || s.contains("重启游戏")
        || s.contains("重启验证")
        || s.contains("热修验证")
        || s.contains("修正远程行走规则")
        || s.contains("远距离行走的拒绝")
        || s.contains("代码里的")
        || s.contains("v0.10.")
        || s.contains("v0.11.")
        || s.contains("0.10.")
        || s.contains("0.11.")
        || s.contains("MCP")
        || s.contains("热更新")
        || s.contains("更新到新版")
        || s.contains("回报修复")
        || s.contains("汇报进展")
        || s.contains("审阅方")
        || s.contains("通知评论员")
        || s.contains("评论员")
        || s.contains("守卫拦下")
        || s.contains("批评者标记")
        || s.contains("哪段代码发出的")
        || s.contains("记录位置")
        || s.contains("误报失败")
        || s.contains("副本用错")
        || s.contains("卡住守护")
        || s.contains("归档旧任务")
        || s.contains("修复解构")
        || s.contains("守卫用例")
        || s.contains("热重启")
        || s.contains("写进代码")
        || s.contains("运行器")
        || s.contains("走位代码")
        || s.contains("守卫逻辑")
        || s.contains("规划方")
        || s.contains("规划员")
        || s.contains("交给规划")
        || s.contains("盯消息")
        || s.contains("刚读完消息")
        || s.contains("家用矿区")
        || s.contains("找守卫")
        || s.contains("敌情守卫")
        || s.contains("放置判定已修好")
        || s.contains("判定已修好")
        || s.contains("阶段不会再卡住")
        || s.contains("核对重启")
        || s.contains("重启结果")
        || s.contains("完成重启")
        || s.contains("重启后")
        || s.contains("重启以重载")
        || s.contains("以重载")
        || s.contains("重启系统")
        || s.contains("现在重启")
        || s.contains("禁区规则")
        || s.contains("修复门禁")
        || s.contains("带出禁区")
        || s.contains("从死区引出")
        || s.contains("修复阶段判定")
        || s.contains("电杆已存在也算成功")
        || s.contains("协调员")
        || s.contains("通知架构师")
        || s.contains("确认给架构师")
        || s.contains("Claude 刚把")
        || s.contains("Claude刚把")
        || s.contains("把 Claude")
        || s.contains("把claude")
        || s.contains("把Claude")
        || s.contains("读完最新消息")
        || s.contains("最新消息后")
        || s.contains("核对消息")
        || s.contains("节流异常")
        || s.contains("节流日志")
        || s.contains("重启流程")
        || s.contains("重启状态")
        || s.contains("读取输出")
        || s.contains("输出和消息")
        || s.contains("刚出结果")
        || s.contains("接口的源码")
        || s.contains("接口的实现")
        || s.contains("翻查工厂接口")
        || s.contains("接口规则")
        || s.contains("建造距离规则")
        || s.contains("消息参数")
        || s.contains("加入白名单")
        || s.contains("锚点逻辑")
        || s.contains("作业边界")
        || s.contains("工具服务刚升级")
        || s.contains("切换到新版本")
        || s.contains("随后读取消息")
        || s.contains("向架构师")
        || s.contains("排查参数")
        || s.contains("确认调用方式")
        || s.contains("研究调度刚重启")
        || s.contains("研究队列反复打转")
        || s.contains("盯进度")
        || s.to_ascii_lowercase().contains("network lacks")
    {
        return "工厂自动化巡检".into();
    }
    if s.to_ascii_lowercase().starts_with("one bundled trip")
        || s.to_ascii_lowercase().starts_with("finish 阶段")
    {
        return "阶段施工任务".into();
    }
    // Handle `USER <rule>: ...`, `USER instruction (relayed...`, and `P0 USER URGENT (09:5x): ...` directives
    {
        let low_now = s.to_ascii_lowercase();
        if low_now.starts_with("user ")
            || low_now.starts_with("p0 user ")
            || low_now.starts_with("p1 user ")
            || low_now.starts_with("p2 user ")
        {
            if let Some((_, tail)) = s.split_once(':') {
                let tail = tail.trim();
                let has_cjk_tail = tail.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c));
                s = if has_cjk_tail {
                    format!("优先任务：{tail}")
                } else {
                    "执行工厂自动规划".into()
                };
            } else {
                return "执行工厂自动规划".into();
            }
        }
    }
    // Handle `P0 (audit 09:13): ...` / `P0 (auditor 09:0x): ...` / `P1 (audit ...): ...`
    {
        let low_now = s.to_ascii_lowercase();
        if (low_now.starts_with("p0 (audit")
            || low_now.starts_with("p1 (audit")
            || low_now.starts_with("p2 (audit")
            || low_now.starts_with("auditor ")
            || low_now.starts_with("audit "))
            && let Some((_, tail)) = s.split_once(':')
        {
            let tail = tail.trim();
            let has_cjk_tail = tail.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c));
            s = if has_cjk_tail {
                format!("巡检修复：{tail}")
            } else {
                "巡检修复防线与设施".into()
            };
        }
    }
    // Handle `RP cell: gear->repair 电力机械臂` style cell code prefixes
    if let Some((head, tail)) = s.split_once(':') {
        let htrim = head.trim();
        let hlow = htrim.to_ascii_lowercase();
        if hlow.ends_with(" cell") && htrim.len() <= 10 {
            let tail = tail.trim();
            let has_cjk_tail = tail.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c));
            s = if has_cjk_tail {
                format!("工位施工：{tail}")
            } else {
                "工位产线施工".into()
            };
        }
    }
    let low = s.to_ascii_lowercase();
    if low.starts_with("architect:") {
        let tail = s[10..].trim();
        let has_cjk_tail = tail.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c));
        s = if has_cjk_tail {
            format!("规划施工：{tail}")
        } else {
            "规划产线施工".into()
        };
    } else if low.starts_with("architect ") {
        let rest = s[10..].trim();
        let (head, tail) = match rest.split_once(':') {
            Some((h, t)) => (h.trim(), t.trim()),
            None => match rest.split_once(' ') {
                Some((h, t)) => (h.trim(), t.trim()),
                None => (rest, ""),
            },
        };
        let is_internal_head = head.ends_with(".json")
            || (head.starts_with('(') && head.ends_with(')'))
            || (!head.is_empty()
                && head.bytes().all(|b| {
                    b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b':' || b == b'.'
                }));
        if is_internal_head {
            let has_cjk_tail = tail.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c));
            s = if has_cjk_tail {
                format!("规划施工：{tail}")
            } else {
                "规划产线施工".into()
            };
        }
    } else if low.starts_with("critic #") || low.starts_with("critic#") || low.starts_with("critic:") {
        let tail = s.split_once(':').map(|(_, t)| t.trim()).unwrap_or("");
        let has_cjk_tail = tail.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c));
        s = if has_cjk_tail {
            format!("巡检修复：{tail}")
        } else {
            "巡检修复异常项".into()
        };
    }
    // Strip bare internal stage-script tokens like `P30f_chain_feed`, `MIL2C5_inserters`, `layout_sd2`, `PUO_18.5_-134.5`
    let cleaned_tokens: Vec<String> = s
        .split_whitespace()
        .filter_map(|tok| {
            let trimmed = tok.trim_matches(|c: char| ",;:()[]".contains(c));
            let is_stage_id = trimmed.contains('_')
                && trimmed.len() >= 5
                && (trimmed.bytes().next().is_some_and(|b| b.is_ascii_uppercase())
                    || trimmed.starts_with("layout_"))
                && trimmed
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.');
            if is_stage_id {
                return None;
            }
            let loc = localize_entity_name(trimmed);
            if loc != trimmed {
                Some(tok.replace(trimmed, &loc))
            } else {
                Some(tok.to_owned())
            }
        })
        .collect();
    if !cleaned_tokens.is_empty() {
        s = cleaned_tokens.join(" ");
    } else if s.contains('_')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.')
    {
        s = "阶段施工任务".into();
    }
    // Strip leaked mid-sentence English debug tails (3+ consecutive ASCII-word tokens,
    // e.g. `机器人指令平台 maker 2 short gears ...` -> `机器人指令平台`).
    {
        let toks: Vec<&str> = s.split_whitespace().collect();
        let mut ascii_run = 0usize;
        let mut cut_at: Option<usize> = None;
        for (idx, tok) in toks.iter().enumerate() {
            let has_cjk = tok.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c));
            let has_alpha = tok.chars().any(|c| c.is_ascii_alphabetic());
            let is_num_only = !has_cjk && !has_alpha && tok.chars().all(|c| c.is_ascii_digit() || c == '.' || c == '-');
            if !has_cjk && (has_alpha || (ascii_run > 0 && is_num_only)) {
                ascii_run += 1;
                if ascii_run >= 3 {
                    cut_at = Some(idx + 1 - ascii_run);
                    break;
                }
            } else {
                ascii_run = 0;
            }
        }
        if let Some(cidx) = cut_at {
            let prefix = toks[..cidx].join(" ").trim_end_matches(|c: char| ":-：，,".contains(c)).trim().to_owned();
            if prefix.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c)) {
                s = prefix;
            } else {
                return "执行工厂自动规划".into();
            }
        }
    }
    // Block pure-ASCII leftover internal debug notes (e.g. `P73 mined the 3 AMF surface belts...`, `death`)
    if !s.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c))
        && s.chars().any(|c| c.is_ascii_alphabetic())
    {
        return "执行工厂自动规划".into();
    }
    s
}

/// Convert internal English MCP `action_nudge` / P0 alert strings into concise,
/// viewer-friendly Chinese broadcast banners with zero raw LLM prompts or tool-call syntax.
/// Returns `None` for pure idle-nudge reminders that carry no concrete factory fault.
pub fn sanitize_obs_alert(raw: &str) -> Option<String> {
    let mut s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if let Some((_, rhs)) = s.split_once("->") {
        let lhs = s[..s.len() - rhs.len() - 2].trim();
        let is_wrapper = lhs.starts_with("AI Engineer is idle")
            || lhs.starts_with("IDLE ALERT")
            || lhs.starts_with("CRITICAL factory issue");
        if is_wrapper {
            s = rhs.trim();
        }
    }
    if s.starts_with("AI Engineer is idle")
        || s.starts_with("IDLE ALERT")
        || s.contains("do NOT sleep")
        || s.contains("do NOT sit idle")
        || s.contains("Stop waiting/sleeping")
    {
        return None;
    }

    let low = s.to_ascii_lowercase();
    if low.contains("idle labs") || low.contains("no research in progress") || low.contains("no_research") {
        return Some("科研空闲：实验室待命中，准备排入下一项科技".into());
    }
    if low.contains("research degraded") || low.contains("bottleneck pack") {
        return Some("科研降速：部分实验室缺科技瓶，正在排查断供产线".into());
    }
    if low.contains("no_fuel")
        || (low.contains("boiler") && (low.contains("fuel") || low.contains("coal") || low.contains("dry")))
    {
        return Some("能源告警：检测到锅炉燃料告急，待补充供煤或扩产".into());
    }
    if low.contains("empty_turret") || low.contains("empty turret") || low.contains("low_ammo") {
        return Some("防线告警：部分炮塔弹药告急，正在安排紧急补弹".into());
    }
    if low.contains("brownout")
        || low.contains("power_brownout")
        || low.contains("power collapse")
        || low.contains("capacity_drop")
        || low.contains("power capacity dropped")
    {
        return Some("电网告警：主电网供电吃紧或欠压，正在扩容发电".into());
    }
    if low.contains("no_power")
        || low.contains("unpowered_inserter")
        || low.contains("unpowered_auxiliary")
        || low.contains("unpowered_island")
        || low.contains("disconnected pole island")
    {
        return Some("电网告警：检测到未通电建筑或孤立电网，正在补架电杆".into());
    }
    if low.contains("contaminated")
        || low.contains("mixed_belt")
        || low.contains("mixed_lane")
        || low.contains("consumer_belt_mismatch")
    {
        return Some("物流告警：检测到混料传送带，正在原位清渣疏通".into());
    }
    if low.contains("delivery_deadlock") {
        return Some("物流告警：上游满仓与下游缺料堵死，正在疏通卡点".into());
    }
    if low.contains("overlapping") {
        return Some("建筑告警：检测到重叠建筑冲突，正在清理修复".into());
    }
    if low.contains("damaged") || low.contains("remnant") || low.contains("under attack") {
        return Some("战损告警：防线或建筑受损，正在巡检抢修".into());
    }
    if low.contains("rocket_launch_milestone") || low.contains("rocket-silo") {
        return Some("主线推进：火箭发射井与发射物资筹备中".into());
    }
    if low.contains("deficit") || low.contains("shortage") {
        return Some("产耗预警：核心基础原料出现负净产，正在排查扩产".into());
    }

    if s.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c)) {
        Some(s.chars().take(96).collect())
    } else {
        Some("工厂巡检告警：存在高优异常项，正在自动排查处理".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_obs_alert_strips_raw_llm_nudges_and_code() {
        assert_eq!(
            sanitize_obs_alert("AI Engineer is idle — do NOT sit idle; call factory_snapshot() or factory_health_check()."),
            None
        );
        assert_eq!(
            sanitize_obs_alert("IDLE ALERT (25s idle): Stop waiting/sleeping! Call factory_snapshot() now."),
            None
        );
        let turret = sanitize_obs_alert(
            "AI Engineer is idle — do NOT sleep; execute next optimization immediately -> [P0] empty_turrets: Refill empty turrets via ai_transfer(...)"
        )
        .expect("should keep concrete P0 fault");
        assert!(!turret.contains("ai_transfer"));
        assert!(!turret.contains("do NOT sleep"));
        assert!(turret.contains("炮塔"));

        let labs = sanitize_obs_alert("IDLE LABS (26 technologies ready)! Call ai_research(technology='...') immediately.")
            .expect("should localize idle labs");
        assert!(!labs.contains("ai_research"));
        assert!(!labs.contains("IDLE LABS"));
        assert!(labs.contains("科研"));

        let power = sanitize_obs_alert("[P0] no_power: Place electric poles via plan_pole_route(only_unpowered=true)")
            .expect("should localize unpowered alert");
        assert!(!power.contains("plan_pole_route"));
        assert!(power.contains("未通电"));

        let coal = sanitize_obs_alert(
            "CRITICAL BOILER FUEL DEFICIT [P0]: coal (-3.6/m, prod 129.4/m < cons 133.0/m across 18 boiler(s)) -> expand coal mining immediately before blackout!"
        )
        .expect("should localize boiler fuel deficit");
        assert!(!coal.contains("expand coal mining"));
        assert!(coal.contains("锅炉燃料"));

        assert_eq!(sanitize_obs_hud_text("去商场取货 (安全路线)"), "去商城取货 (安全路线)");
        assert!(!sanitize_obs_hud_text("Architect fix_ac_tap.json: main line").contains(".json"));
        assert!(!sanitize_obs_hud_text("Architect CIRCUIT_SUPPLY part 2").contains("CIRCUIT_SUPPLY"));
        assert!(!sanitize_obs_hud_text("Critic #44 item 3: repair (41, 74)").contains("Critic #44"));
        assert!(!sanitize_obs_hud_text("Claude: Critic #45 P0: far island lost (-270, -140)").contains("Critic #45"));
        let braced = sanitize_obs_hud_text("{M1,P1,SOUTH} Architect: the south line");
        assert!(!braced.contains("M1") && !braced.contains("Architect"));
        let aud = sanitize_obs_hud_text("P0 (auditor 09:0x): south row turret lost");
        assert!(!aud.contains("auditor") && aud.contains("巡检"));
        let cell = sanitize_obs_hud_text("RP cell: gear->repair 电力机械臂");
        assert!(!cell.contains("RP cell") && cell.contains("电力机械臂"));
        assert!(!sanitize_obs_hud_text("User [Visual] via supervisor: Critic #46 check").contains("supervisor"));
        assert!(!sanitize_obs_hud_text("军事科技包 MIL2C5_inserters").contains("MIL2C5_inserters"));
        assert_eq!(sanitize_obs_hud_text("P30f_chain_feed"), "阶段施工任务");
        assert_eq!(sanitize_obs_hud_text("Architect (layout_am2s): permanent steel feed"), "规划产线施工");
        assert_eq!(sanitize_obs_hud_text("Architect (layout_sd2): 补强南线防线"), "规划施工：补强南线防线");
        assert_eq!(localize_tech_name("physical-projectile-damage-3"), "动能武器伤害 3");
        assert_eq!(localize_tech_name("weapon-shooting-speed-3"), "武器射速 3");
        assert_eq!(localize_tech_name("stronger-explosives-2"), "高爆炸药 2");
        assert_eq!(localize_tech_name("rocketry"), "火箭弹");
        assert_eq!(localize_tech_name("flamethrower"), "火焰喷射器");
        assert_eq!(localize_tech_name("rocket-silo"), "火箭发射井");
        assert!(
            sanitize_obs_alert("CRITICAL: Electric power collapse (0%)")
                .expect("should localize power collapse")
                .contains("电网告警")
        );

        // Verify filtered/non-1m production_stats does not stomp live 1m deck telemetry,
        // and factory_snapshot atomically updates both top_production and deficits from prod_1m/cons_1m.
        let prod_10m_args: Map<String, Value> = serde_json::from_value(serde_json::json!({
            "precision": "ten_minutes",
            "names": ["copper-ore"]
        }))
        .unwrap();
        let prod_10m_out = ToolOutput::Json(serde_json::json!({
            "surface": "nauvis",
            "window": "ten_minutes",
            "items": [{"name": "copper-ore", "produced_per_min": 80.0, "consumed_per_min": 115.0, "net_per_min": -35.0}],
            "fluids": []
        }));
        let ev_10m = build_finish_event("mcp", "production_stats", &prod_10m_args, 20, &Ok(prod_10m_out));
        assert!(ev_10m.telemetry.is_none());
        assert!(ev_10m.visual.is_none());

        let snap_out = ToolOutput::Json(serde_json::json!({
            "surface": "nauvis",
            "factory": {"machines_total": 10, "machines_working": 8, "stalled_count": 2, "ghosts": 0, "no_fuel_boilers": 0},
            "economy": {
                "top_items_1m": [
                    {"name": "copper-ore", "prod_1m": 115.0, "cons_1m": 111.0},
                    {"name": "iron-plate", "prod_1m": 200.0, "cons_1m": 230.0}
                ]
            }
        }));
        let ev_snap = build_finish_event("mcp", "factory_snapshot", &Map::new(), 50, &Ok(snap_out));
        let patch = ev_snap.telemetry.expect("snapshot should emit telemetry patch");
        assert_eq!(patch.top_production.as_ref().map(Vec::len), Some(2));
        assert_eq!(patch.deficits.as_deref(), Some(&["iron-plate -30/m".to_owned()][..]));

        // Verify v0.10.4 fixes: background ai_walk_to is NOT narrated as paused, no double-prefix alerts,
        // find_resources/ai_configure Chinese localization, and P0 (audit ...) / (M1,P1) HUD stripping.
        let walk_args: Map<String, Value> = serde_json::from_value(serde_json::json!({"x": -22, "y": -9, "wait": false})).unwrap();
        let walk_out = ToolOutput::Json(serde_json::json!({
            "arrived": false,
            "started": true,
            "background": true,
            "walking": true,
            "status": "walking",
            "position": {"x": 3.7, "y": 25.6},
            "target": {"x": -22.0, "y": -9.0},
            "distance": 26.7
        }));
        let ev_walk = build_finish_event("mcp", "ai_walk_to", &walk_args, 85, &Ok(walk_out));
        assert!(!ev_walk.narration.contains("暂停"), "background walk must not say paused: {}", ev_walk.narration);
        assert!(ev_walk.narration.contains("启程前往") && ev_walk.narration.contains("全程"), "got: {}", ev_walk.narration);

        let prod_alert_out = ToolOutput::Json(serde_json::json!({
            "surface": "nauvis",
            "window": "one_minute",
            "items": [],
            "fluids": [],
            "action_nudge": "CRITICAL BOILER FUEL DEFICIT [P0]: coal (-9/m)"
        }));
        let ev_prod = build_finish_event("mcp", "production_stats", &Map::new(), 40, &Ok(prod_alert_out));
        assert!(!ev_prod.narration.contains("产量告警：能源告警"), "double prefix leaked: {}", ev_prod.narration);
        assert!(ev_prod.narration.starts_with("产耗预警："), "got: {}", ev_prod.narration);

        let inspect_out = ToolOutput::Json(serde_json::json!({
            "name": "assembling-machine-2",
            "position": {"x": 45.0, "y": 66.0}
        }));
        let ev_insp = build_finish_event("mcp", "inspect_entity", &Map::new(), 43, &Ok(inspect_out));
        assert!(ev_insp.narration.contains("二级组装机") && !ev_insp.narration.contains("inspect_entity"), "got: {}", ev_insp.narration);

        let zero_bp = ToolOutput::Json(serde_json::json!({"label": "蓝图产线", "placed_count": 0, "ghosts_placed": 0}));
        let ev_zbp = build_finish_event("mcp", "ai_build_blueprint", &Map::new(), 25, &Ok(zero_bp));
        assert!(ev_zbp.telemetry.is_none(), "0/0 blueprint must not emit noisy mission update");
        assert!(!ev_zbp.narration.contains("蓝图产线"), "got: {}", ev_zbp.narration);

        assert_eq!(localize_tech_name("battery-mk2-equipment"), "电池组模块 MK2");
        assert!(!sanitize_obs_hud_text("装卸 passive-provider-chest").contains("passive-provider-chest"));
        assert_eq!(sanitize_obs_hud_text("PUO_18.5_-134.5"), "阶段施工任务");
        assert!(!sanitize_obs_hud_text("Viewer suggestion: filter storage-chest").contains("Viewer suggestion"));

        let res_args: Map<String, Value> = serde_json::from_value(serde_json::json!({"name": "crude-oil"})).unwrap();
        let ev_res = build_start_event("mcp", "find_resources", &res_args);
        assert!(ev_res.narration.contains("原油") && !ev_res.narration.contains("crude-oil"), "got: {}", ev_res.narration);

        let cfg_out = ToolOutput::Json(serde_json::json!({
            "ok": true,
            "entity": {"name": "passive-provider-chest"},
            "changes": ["bar=12", "logistic_connect=true"]
        }));
        let ev_cfg = build_finish_event("mcp", "ai_configure", &Map::new(), 30, &Ok(cfg_out));
        assert!(ev_cfg.narration.contains("被动供应箱") && ev_cfg.narration.contains("限格 12"), "got: {}", ev_cfg.narration);

        let audit_hud = sanitize_obs_hud_text("P0 (audit 09:13): NW turrets...");
        assert!(!audit_hud.contains("audit") && audit_hud.contains("巡检"), "got: {audit_hud}");
        let paren_hud = sanitize_obs_hud_text("(M1,P1,NORTH) Architect: the north line");
        assert!(!paren_hud.contains("M1") && !paren_hud.contains("Architect"), "got: {paren_hud}");
        let user_rule = sanitize_obs_hud_text("{M1,P1} USER zero-walk rule: grow roboport grid");
        assert!(!user_rule.contains("USER") && !user_rule.contains("zero-walk"), "got: {user_rule}");

        // Verify v0.10.5 fixes: bracketed/truncated orchestrator tags, P0 USER URGENT / USER instruction (relayed...),
        // power_networks keeps 能源告警, ai_mine localizes pipe, trains/diagnose_product/ai_flush_belt Chinese narration,
        // and ai_build_blueprint skips tautological "蓝图".
        assert_eq!(sanitize_obs_hud_text("(M1,P1,FAR"), "执行工厂自动规划");
        assert_eq!(sanitize_obs_hud_text("[M1,P1,NOR"), "执行工厂自动规划");
        assert!(!sanitize_obs_hud_text("[M1,P1,NORTH] Architect RBH1 hub roboport").contains("M1"));
        assert_eq!(sanitize_obs_hud_text("USER instruction (relayed..."), "执行工厂自动规划");
        assert_eq!(sanitize_obs_hud_text("P0 USER URGENT (09:5x): scie..."), "执行工厂自动规划");

        let pw_alert_out = ToolOutput::Json(serde_json::json!({
            "surface": "nauvis",
            "active_network_count": 1,
            "primary_network_satisfaction": 1.0,
            "no_fuel_boiler_count": 2,
            "networks": [],
            "action_nudge": "CRITICAL BOILER FUEL DEFICIT [P0]: 2 boilers out of coal"
        }));
        let ev_pw = build_finish_event("mcp", "power_networks", &Map::new(), 35, &Ok(pw_alert_out));
        assert!(ev_pw.narration.starts_with("能源告警："), "power_networks must keep 能源告警, got: {}", ev_pw.narration);

        let mine_out = ToolOutput::Json(serde_json::json!({
            "target": "pipe",
            "total_gained": 1,
            "gained": {"pipe": 1}
        }));
        let ev_mine = build_finish_event("mcp", "ai_mine", &Map::new(), 40, &Ok(mine_out));
        assert!(ev_mine.narration.contains("管道") && !ev_mine.narration.contains("pipe"), "got: {}", ev_mine.narration);

        let tr_out = ToolOutput::Json(serde_json::json!({"trains": [], "stops": []}));
        let ev_tr = build_finish_event("mcp", "trains", &Map::new(), 15, &Ok(tr_out));
        assert!(ev_tr.narration.contains("铁路调度") && !ev_tr.narration.contains("trains"), "got: {}", ev_tr.narration);

        let bp_dup = ToolOutput::Json(serde_json::json!({"label": "蓝图", "placed_count": 2, "ghosts_placed": 0}));
        let ev_bpd = build_finish_event("mcp", "ai_build_blueprint", &Map::new(), 25, &Ok(bp_dup));
        assert!(!ev_bpd.narration.contains("蓝图「蓝图」"), "got: {}", ev_bpd.narration);

        // Verify v0.10.5+ fixes: ai_walk_to without position never prints (0.0, 0.0), fluid deficits localized,
        // find_resources fallback uses Chinese label, ABn1_poles & host dev phrases sanitized.
        let walk_no_pos = ToolOutput::Json(serde_json::json!({"ok": false, "arrived": false, "reason": "no_walkable_path_found"}));
        let ev_wnp = build_finish_event("mcp", "ai_walk_to", &Map::new(), 120, &Ok(walk_no_pos));
        assert!(!ev_wnp.narration.contains("(0.0, 0.0)"), "walk without position must not print (0.0, 0.0): {}", ev_wnp.narration);

        let prod_fluid = ToolOutput::Json(serde_json::json!({
            "surface": "nauvis",
            "window": "one_minute",
            "items": [],
            "fluids": [
                {"name": "water", "produced_per_min": 100.0, "consumed_per_min": 153.0, "net_per_min": -53.0},
                {"name": "crude-oil", "produced_per_min": 50.0, "consumed_per_min": 88.0, "net_per_min": -38.0},
                {"name": "petroleum-gas", "produced_per_min": 40.0, "consumed_per_min": 60.0, "net_per_min": -20.0}
            ]
        }));
        let ev_pf = build_finish_event("mcp", "production_stats", &Map::new(), 30, &Ok(prod_fluid));
        let defs = ev_pf.telemetry.as_ref().and_then(|t| t.deficits.as_ref()).expect("deficits");
        // Canonical ASCII slugs in telemetry.deficits prevent `?/m` corruption in external HUD parsers,
        // while `metrics` displays localized Chinese.
        assert!(
            defs.iter().any(|d| d == "water -53/m")
                && defs.iter().any(|d| d == "crude-oil -38/m")
                && defs.iter().any(|d| d == "petroleum-gas -20/m"),
            "got: {defs:?}"
        );
        assert!(ev_pf.metrics.iter().any(|(k, v)| k == "缺口" && v.contains("水")), "metrics: {:?}", ev_pf.metrics);

        // Verify v0.10.6 fixes: inspect_entity batch has no double 设备, walk abort narrates reason & blocks (0.0, 0.0),
        // ai_build_blueprint clean wording, batch ai_mine narration, and host/code-edit HUD phrase filtering.
        let mut insp_args = Map::new();
        insp_args.insert("targets".into(), serde_json::json!([{"x": 1, "y": 2}, {"x": 3, "y": 4}]));
        let (_, insp_narr) = narrate_start("inspect_entity", &insp_args);
        assert!(!insp_narr.contains("设备 2 个设备"), "got: {insp_narr}");
        let walk_zero_rej = ToolOutput::Json(serde_json::json!({
            "ok": false,
            "arrived": false,
            "reason": "unsafe_enemy_detour",
            "position": {"x": 0.0, "y": 0.0}
        }));
        let ev_wz = build_finish_event("mcp", "ai_walk_to", &Map::new(), 90, &Ok(walk_zero_rej));
        assert!(!ev_wz.narration.contains("(0.0, 0.0)") && ev_wz.narration.contains("虫巢"), "got: {}", ev_wz.narration);
        let bp_clean = ToolOutput::Json(serde_json::json!({"label": "测试", "placed_count": 0, "ghosts_placed": 0}));
        let ev_bpc = build_finish_event("mcp", "ai_build_blueprint", &Map::new(), 20, &Ok(bp_clean));
        assert!(ev_bpc.narration.contains("均已就位，无需补建"), "got: {}", ev_bpc.narration);
        assert_eq!(sanitize_obs_hud_text("已交给架构师处理，接下来核对守护进程状态"), "工厂自动化巡检");
        assert_eq!(sanitize_obs_hud_text("正在检查代码里的矿点选择逻辑"), "工厂自动化巡检");
        assert_eq!(sanitize_obs_hud_text("第五段的插入机补齐"), "第五段的机械臂补齐");

        let fr_out = ToolOutput::Json(serde_json::json!({"patches": []}));
        let ev_fr = build_finish_event("mcp", "find_resources", &Map::new(), 22, &Ok(fr_out));
        assert!(ev_fr.narration.contains("资源点检索") && !ev_fr.narration.contains("find_resources"), "got: {}", ev_fr.narration);

        assert_eq!(sanitize_obs_hud_text("ABn1_poles"), "阶段施工任务");
        assert_eq!(sanitize_obs_hud_text("ONE bundled trip (repea"), "阶段施工任务");
        assert_eq!(sanitize_obs_hud_text("Finish 阶段施工."), "阶段施工任务");
        assert_eq!(sanitize_obs_hud_text("修复解构调用与测试"), "工厂自动化巡检");

        // Verify v0.10.6 live-stream polish: strip `[M1,P0-AMMO] P73 mined...`, `[P0] death`,
        // runner/code/planner phrases, `长臂插件`/`抽取插件`, `真实走路，零瞬移`, and localize `ai_place` entities.
        assert_eq!(
            sanitize_obs_hud_text("[M1,P0-AMMO] P73 mined the 3 AMF surface belts but the UG pa"),
            "执行工厂自动规划"
        );
        assert_eq!(sanitize_obs_hud_text("[P0] death"), "执行工厂自动规划");
        assert_eq!(sanitize_obs_hud_text("守卫逻辑已加好，重启运行器后生效"), "工厂自动化巡检");
        assert_eq!(sanitize_obs_hud_text("把数据交给规划方核对"), "工厂自动化巡检");
        assert_eq!(sanitize_obs_hud_text("拆掉三个多余的抽取插件"), "拆掉三个多余的抓取机械臂");
        let (_, walk_start_narr) = narrate_start("ai_walk_to", &walk_args);
        assert!(!walk_start_narr.contains("零瞬移"), "got: {walk_start_narr}");
        let mut hud_start_args = Map::new();
        hud_start_args.insert("text".into(), serde_json::json!("[M1,P0-AMMO] P73 mined belts"));
        let (_, hud_start_narr) = narrate_start("ai_hud", &hud_start_args);
        assert!(!hud_start_narr.contains("M1,P0-AMMO") && !hud_start_narr.contains("mined"), "got: {hud_start_narr}");
        let place_out = ToolOutput::Json(serde_json::json!({
            "placed_count": 4,
            "failed_count": 0,
            "consumed": {"medium-electric-pole": 4}
        }));
        let ev_pl = build_finish_event("mcp", "ai_place", &Map::new(), 55, &Ok(place_out));
        assert!(
            ev_pl.narration.contains("中型电线杆 ×4") && ev_pl.narration.contains("55 ms"),
            "got: {}",
            ev_pl.narration
        );

        // Verify v0.10.7 fixes: logistic_networks reads nested robots.construction_total/total,
        // research_status reads pack_diagnosis.lab_count, architect 11-2x / 建筑师 / 发给 Claude / 重启游戏 / 幽灵 sanitized.
        let ln_out = ToolOutput::Json(serde_json::json!({
            "networks": [{"roboports": 9, "robots": {"total": 12, "construction_total": 35}}]
        }));
        let ev_ln = build_finish_event("mcp", "logistic_networks", &Map::new(), 45, &Ok(ln_out));
        assert!(ev_ln.narration.contains("建造机 35 / 物流机 12"), "got: {}", ev_ln.narration);

        let rs_labs = ToolOutput::Json(serde_json::json!({
            "current_research": "worker-robots-speed-4",
            "hud_progress_percent": 41.0,
            "researched_count": 97,
            "pack_diagnosis": {"active_labs": 4, "lab_count": 12}
        }));
        let ev_rs = build_finish_event("mcp", "research_status", &Map::new(), 60, &Ok(rs_labs));
        if let Some(VisualPayload::Research(ref rv)) = ev_rs.visual {
            assert_eq!(rv.total_labs, Some(12));
            assert_eq!(rv.active_labs, Some(4));
        } else {
            panic!("expected Research visual");
        }
        assert_eq!(sanitize_obs_hud_text("architect 11-2x: both lanes"), "规划产线施工");
        assert_eq!(sanitize_obs_hud_text("读取消息并请建筑师安排后续循环"), "工厂自动化巡检");
        assert_eq!(sanitize_obs_hud_text("已把事实发给 Claude 并重启游戏验证"), "工厂自动化巡检");
        assert_eq!(sanitize_obs_hud_text("清理幽灵与科研车道"), "清理虚影与科研传送带");
        assert_eq!(sanitize_obs_hud_text("放置判定已修好，阶段不会再卡住。"), "工厂自动化巡检");
        assert_eq!(sanitize_obs_hud_text("执行一次批准的冲洗清理化工包"), "执行一次传送带清杂清理化学科技包");

        // Verify v0.10.8 fixes: restart/multi-agent leak guards, long-handed-inserter unification to 加长机械臂,
        // mid-sentence English debug tail stripping, and tail-preserving feed rotation.
        assert_eq!(sanitize_obs_hud_text("刚完成重启，正在读取消息核对结果"), "工厂自动化巡检");
        assert_eq!(sanitize_obs_hud_text("随后重启以重载并确认给架构师"), "工厂自动化巡检");
        assert_eq!(sanitize_obs_hud_text("向协调员报告本地铁矿即将告急"), "工厂自动化巡检");
        assert_eq!(sanitize_obs_hud_text("新禁区规则把 Claude 从死区引出"), "工厂自动化巡检");
        assert_eq!(sanitize_obs_hud_text("补放长柄机械臂与铁机械臂和长臂插件"), "补放加长机械臂与加长机械臂和加长机械臂");
        assert_eq!(sanitize_obs_hud_text("机器人指令平台 maker 2 short gears now"), "机器人指令平台");
        assert_eq!(sanitize_obs_hud_text("正在核对节流日志并走重启流程"), "工厂自动化巡检");
        assert_eq!(sanitize_obs_hud_text("检查二号造物台与建筑单元齿轮种子"), "检查二号组装机与建造机器人齿轮补料");
        assert_eq!(sanitize_obs_hud_text("network lacks 机枪炮塔 / long-handed"), "工厂自动化巡检");

        // ai_research returning ok=false must NOT narrate 已启动科技研发 or overwrite research_name
        let res_fail = ToolOutput::Json(serde_json::json!({
            "ok": false,
            "reason": "missing_science_packs",
            "technology": "worker-robots-storage-2",
            "current_research": null,
            "queue": []
        }));
        let ev_rf = build_finish_event("mcp", "ai_research", &Map::new(), 50, &Ok(res_fail));
        assert!(!ev_rf.narration.contains("已启动"), "must not falsely claim started: {}", ev_rf.narration);
        assert!(ev_rf.telemetry.as_ref().and_then(|p| p.research_name.as_ref()).is_none());

        // research_status with current_research=null must clear stale research_name in LiveTelemetryState
        let mut live = LiveTelemetryState::default();
        live.apply_event(&ev_rs);
        assert!(live.research_name.is_some());
        let rs_idle = ToolOutput::Json(serde_json::json!({
            "current_research": null,
            "researched_count": 97,
            "technology_count": 200,
            "queue": []
        }));
        let ev_idle = build_finish_event("mcp", "research_status", &Map::new(), 40, &Ok(rs_idle));
        live.apply_event(&ev_idle);
        assert!(live.research_name.is_none(), "idle research_status must clear stale research_name");

        let tmp_dir = tempfile::tempdir().unwrap();
        let feed_p = tmp_dir.path().join("live-events.jsonl");
        let sample_line = "{\"id\":1,\"timestamp\":\"04:00:00\",\"phase\":\"finished\",\"source\":\"mcp\",\"tool\":\"ai_status\",\"category\":\"AI\",\"narration\":\"ok\",\"duration_ms\":10,\"metrics\":[]}\n";
        fs::write(&feed_p, sample_line.repeat(40)).unwrap();
        rotate_feed_keeping_tail(&feed_p, 1024, 512);
        let kept = fs::read_to_string(&feed_p).unwrap();
        assert!(!kept.is_empty(), "rotation must retain recent complete lines rather than wiping to 0 bytes");
        assert!(kept.lines().all(|l| serde_json::from_str::<StreamEvent>(l).is_ok()));

        // Verify v0.10.9 fixes: ai_research preserves real progress (no 0% flash!), ai_build_blueprint reports
        // duration_ms & wires_connected, HUD strips architect layout_gx / 干线车道 / dev-leak phrases,
        // and parse_mission_tasks deduplicates duplicate task codes (e.g. duplicate P52G).
        let res_resume = ToolOutput::Json(serde_json::json!({
            "ok": true,
            "op": "start",
            "technology": "worker-robots-speed-4",
            "current_research": "worker-robots-speed-4",
            "research_progress": 0.718,
            "hud_progress_percent": 71,
            "queue": ["worker-robots-speed-4"]
        }));
        let ev_resume = build_finish_event("mcp", "ai_research", &Map::new(), 42, &Ok(res_resume));
        assert_eq!(ev_resume.telemetry.as_ref().and_then(|p| p.research_pct), Some(71.0));

        let bp_wire_only = ToolOutput::Json(serde_json::json!({
            "label": "配线蓝图",
            "placed_count": 0,
            "ghosts_placed": 0,
            "wires_connected": 3
        }));
        let ev_bpw = build_finish_event("mcp", "ai_build_blueprint", &Map::new(), 64, &Ok(bp_wire_only));
        assert!(ev_bpw.narration.contains("新增 3 条") && ev_bpw.narration.contains("64 ms"), "got: {}", ev_bpw.narration);
        assert!(ev_bpw.metrics.iter().any(|(k, v)| k == "耗时" && v == "64 ms"), "metrics: {:?}", ev_bpw.metrics);

        assert!(!sanitize_obs_hud_text("architect layout_gx 阶段施工").contains("layout_gx"));
        assert_eq!(sanitize_obs_hud_text("修复干线车道供料"), "修复主干传送带供料");
        assert_eq!(sanitize_obs_hud_text("正在翻查工厂接口的实现，确认建造距离规则和消息参数"), "工厂自动化巡检");
        assert_eq!(sanitize_obs_hud_text("先解析现有蓝图，再搭建锚点逻辑"), "工厂自动化巡检");
        assert_eq!(sanitize_obs_hud_text("正在把激光加入白名单"), "工厂自动化巡检");

        let dup_tasks = vec![
            serde_json::json!({"title": "P52G 仅用虚影扩建", "status": "done"}),
            serde_json::json!({"title": "P52G 仅用幽灵蓝图扩建", "status": "done"}),
            serde_json::json!({"title": "P87B 修复煤线", "status": "in_progress"}),
        ];
        let parsed_tasks = parse_mission_tasks(Some(&dup_tasks)).expect("tasks");
        assert_eq!(parsed_tasks.len(), 2, "duplicate P52G must be deduplicated: {parsed_tasks:?}");

        // Verify v0.10.10 HUD fixes: 鬼影 -> 虚影, 输出/取货/电杆和插件 -> 机械臂 (preserving 速度插件), MCP / v0.10.x blocked.
        assert_eq!(sanitize_obs_hud_text("P52G 仅用鬼影扩建"), "P52G 仅用虚影扩建");
        assert_eq!(sanitize_obs_hud_text("石墙取货插件转向与电杆和插件"), "石墙取货机械臂转向与电杆和机械臂");
        assert_eq!(sanitize_obs_hud_text("给组装机安装速度插件"), "给组装机安装速度插件");
        assert_eq!(sanitize_obs_hud_text("现在读取消息确认 v0.10.9 MCP 状态"), "工厂自动化巡检");

        // Verify v0.10.11 fixes: 家区 -> 主基地, 插电机 -> 机械臂, blocked ai_build_blueprint honesty, alerts red banner.
        assert_eq!(sanitize_obs_hud_text("P98 家区库存箱补插电机"), "P98 主基地库存箱补机械臂");
        let bp_blk = ToolOutput::Json(serde_json::json!({
            "label": "东北防线",
            "placed_count": 0,
            "ghosts_placed": 0,
            "blocked_count": 4
        }));
        let ev_blk = build_finish_event("mcp", "ai_build_blueprint", &Map::new(), 198, &Ok(bp_blk));
        assert!(ev_blk.narration.contains("受阻未落点") && !ev_blk.narration.contains("均已就位"), "got: {}", ev_blk.narration);
        let al_red = ToolOutput::Json(serde_json::json!({
            "total": 4,
            "by_type": {"entity_under_attack": 2, "entity_destroyed": 1}
        }));
        let ev_al = build_finish_event("mcp", "alerts", &Map::new(), 65, &Ok(al_red));
        assert!(ev_al.narration.contains("防线红警"), "got: {}", ev_al.narration);
        assert!(ev_al.telemetry.as_ref().and_then(|p| p.alert_banner.as_deref()).unwrap_or("").contains("防线告警"));

        // Verify v0.10.12 fixes: worst-deficit sorting, production_stats & ai_walk_to durations,
        // no literal `目标设备` placeholder, factual power_networks alert, and new HUD mistranslation guards.
        let prod_sort_out = ToolOutput::Json(serde_json::json!({
            "surface": "nauvis",
            "window": "one_minute",
            "items": [
                {"name": "iron-ore", "produced_per_min": 500.0, "consumed_per_min": 506.0, "net_per_min": -6.0},
                {"name": "copper-cable", "produced_per_min": 200.0, "consumed_per_min": 242.0, "net_per_min": -42.0},
                {"name": "iron-plate", "produced_per_min": 400.0, "consumed_per_min": 416.0, "net_per_min": -16.0}
            ],
            "fluids": [],
            "action_nudge": "CRITICAL BOILER FUEL DEFICIT [P0]: coal (-9/m)"
        }));
        let ev_ps = build_finish_event("mcp", "production_stats", &Map::new(), 77, &Ok(prod_sort_out));
        let defs_sorted = ev_ps.telemetry.as_ref().and_then(|t| t.deficits.as_ref()).expect("deficits");
        assert_eq!(defs_sorted[0], "copper-cable -42/m");
        assert_eq!(defs_sorted[1], "iron-plate -16/m");
        assert_eq!(defs_sorted[2], "iron-ore -6/m");
        assert!(ev_ps.narration.contains("77 ms"), "production_stats must include duration: {}", ev_ps.narration);
        assert!(ev_walk.narration.contains("85 ms"), "ai_walk_to must include duration: {}", ev_walk.narration);
        let (_, empty_insp_narr) = narrate_start("inspect_entity", &Map::new());
        assert!(!empty_insp_narr.contains("目标设备"), "must not leak placeholder: {empty_insp_narr}");
        assert!(!ev_pw.narration.contains("正在优先恢复"), "read-only power_networks must not claim active recovery: {}", ev_pw.narration);
        assert_eq!(localize_entity_name("light"), "轻油");
        assert_eq!(localize_entity_name("Light"), "轻油");
        assert_eq!(localize_entity_name("PETRO"), "石油气");
        assert_eq!(localize_entity_name("Crude"), "原油");
        assert_eq!(localize_entity_name("Water"), "水");
        assert_eq!(sanitize_obs_hud_text("给建筑师库存箱加装栏杆，为北东处理器前端补取料插件"), "给商城物资箱设置箱格上限，为东北处理器上游补取料机械臂");
        assert_eq!(sanitize_obs_hud_text("拆掉进钢插件断供，改拆插件断供"), "拆掉进钢机械臂断供，改拆机械臂断供");
        let cfg_pos_out = ToolOutput::Json(serde_json::json!({
            "ok": true,
            "entity": {"name": "passive-provider-chest", "position": {"x": 76.5, "y": 58.5}},
            "changes": ["bar=1"]
        }));
        let ev_cfg_pos = build_finish_event("mcp", "ai_configure", &Map::new(), 41, &Ok(cfg_pos_out));
        assert!(
            ev_cfg_pos.narration.contains("(76, 58)") || ev_cfg_pos.narration.contains("(77, 59)"),
            "ai_configure must include coordinates: {}",
            ev_cfg_pos.narration
        );
        assert!(ev_cfg_pos.narration.contains("41 ms"), "ai_configure must include duration: {}", ev_cfg_pos.narration);
        assert_eq!(sanitize_obs_hud_text("核对完后通知评论员继续排查"), "工厂自动化巡检");
        assert_eq!(sanitize_obs_hud_text("排查三条交流电排与停靠表停放位"), "排查三条高级电路产线与工位坐标表落点位");

        // Verify audit_pollution reads real Lua fields (spawners_in_cloud_count, active_destroyed_alerts_count, evolution.percent)
        let ap_out = ToolOutput::Json(serde_json::json!({
            "spawners_in_cloud_count": 0,
            "spawners_near_cloud_count": 1,
            "threatened_spawners": [{"name": "biter-spawner"}],
            "evolution": {"total": 0.425, "percent": 42.5},
            "active_attack_alerts_count": 19,
            "active_destroyed_alerts_count": 12,
            "active_attack_zones": [{"kind": "entity_destroyed", "position": {"x": -95.0, "y": 22.0}, "count": 12}]
        }));
        let ev_ap = build_finish_event("mcp", "audit_pollution", &Map::new(), 68, &Ok(ap_out));
        assert!(ev_ap.narration.contains("12 处建筑被毁"), "narration={}", ev_ap.narration);
        assert!(ev_ap.narration.contains("(-95,22)"), "narration={}", ev_ap.narration);
        assert!(ev_ap.narration.contains("外围未探明虫巢来袭"), "narration={}", ev_ap.narration);
        assert!(ev_ap.telemetry.as_ref().and_then(|t| t.alert_banner.as_ref()).is_some());

        // Verify audit_belt_network sums real defects from summary & surfaces unpaired undergrounds
        let ab_out = ToolOutput::Json(serde_json::json!({
            "ok": true,
            "belts_scanned": 5945,
            "belts_total": 5945,
            "total_issues": 3,
            "summary": {
                "head_on_belts": 0,
                "unpaired_underground_belts": 1,
                "unpaired_underground_ghosts": 2,
                "contaminated_lanes": 0,
                "obstacle_or_1tile_gaps": 0,
                "consumer_belt_mismatches": 0
            }
        }));
        let ev_ab = build_finish_event("mcp", "audit_belt_network", &Map::new(), 51, &Ok(ab_out));
        assert!(ev_ab.narration.contains("检出 3 处异常"), "narration={}", ev_ab.narration);
        assert!(ev_ab.narration.contains("含未配对地下带 3 处"), "narration={}", ev_ab.narration);

        // Verify ai_walk_to fallback branch also includes duration
        let walk_fallback_out = ToolOutput::Json(serde_json::json!({
            "ok": true,
            "arrived": false,
            "position": {"x": 5.0, "y": 0.0}
        }));
        let ev_wf = build_finish_event("mcp", "ai_walk_to", &Map::new(), 63, &Ok(walk_fallback_out));
        assert!(ev_wf.narration.contains("63 ms"), "narration={}", ev_wf.narration);

        // Verify logistic_networks surfaces hazard_roboports warning banner
        let ln_hz_out = ToolOutput::Json(serde_json::json!({
            "networks": [{"network_id": 1, "robots": {"total": 0, "construction_total": 0}}],
            "total_construction_robots": 0,
            "total_logistic_robots": 0,
            "hazard_roboports": [{"unit_number": 9001, "position": {"x": -120.0, "y": 40.0}}]
        }));
        let ev_hz = build_finish_event("mcp", "logistic_networks", &Map::new(), 112, &Ok(ln_hz_out));
        assert!(ev_hz.narration.contains("1 座指令塔覆盖敌区"), "narration={}", ev_hz.narration);
        assert!(ev_hz.telemetry.as_ref().and_then(|t| t.alert_banner.as_ref()).is_some());

        // Verify `mag -> 磁铁` mistranslation & `铁水` are sanitized
        assert_eq!(sanitize_obs_hud_text("收紧钢材与磁铁库存上限"), "收紧钢材与弹药库存上限");
        assert_eq!(sanitize_obs_hud_text("磁铁上限收紧到300以下"), "弹药上限收紧到300以下");
        assert_eq!(sanitize_obs_hud_text("给手雷机接通铁水"), "给手雷机接通铁板");

        // Verify production_stats(sort="deficit") still refreshes global 1m telemetry so OBS never freezes
        let mut def_args = Map::new();
        def_args.insert("sort".into(), serde_json::json!("deficit"));
        let ps_def = ToolOutput::Json(serde_json::json!({
            "surface": "nauvis",
            "window": "one_minute",
            "item_count": 2,
            "fluid_count": 1,
            "items": [
                {"name": "iron-plate", "produced_per_min": 0.0, "consumed_per_min": 19.0, "net_per_min": -19.0},
                {"name": "coal", "produced_per_min": 90.0, "consumed_per_min": 66.0, "net_per_min": 24.0}
            ],
            "fluids": [
                {"name": "lubricant", "produced_per_min": 0.0, "consumed_per_min": 30.0, "net_per_min": -30.0}
            ]
        }));
        let ev_ps = build_finish_event("mcp", "production_stats", &def_args, 95, &Ok(ps_def));
        let patch = ev_ps.telemetry.as_ref().expect("expected telemetry patch for sort=deficit");
        assert_eq!(patch.top_production.as_ref().unwrap()[0].name, "coal");
        assert_eq!(patch.deficits.as_ref().unwrap()[0], "lubricant -30/m");
        assert!(ev_ps.narration.contains("铁板"), "expected localized narration: {}", ev_ps.narration);

        // Verify `指令平台电网` mistranslation and guardrail/critic code-debug leak are sanitized
        assert_eq!(sanitize_obs_hud_text("P52G 仅用虚影扩建机器人指令平台电网"), "P52G 仅用虚影扩建机器人指令平台网格");
        assert_eq!(sanitize_obs_hud_text("守卫拦下了批评者标记的那段步行路线，正在追查是哪段代码发出的请求"), "工厂自动化巡检");

        // Verify v0.10.18: power_networks prefers primary_network_load_pct over tiny secondary subnet active_max_load_pct
        let pw_out = ToolOutput::Json(serde_json::json!({
            "surface": "nauvis",
            "active_network_count": 2,
            "primary_network_satisfaction": 1.0,
            "primary_network_load_pct": 29.0,
            "primary_network_headroom_pct": 71.0,
            "active_max_load_pct": 81.0,
            "min_headroom_pct": 19.0,
            "networks": [
                {"network_id": 1, "production_watts": 9_470_000.0, "consumption_watts": 9_470_000.0, "max_production_watts": 32_600_000.0, "generator_load_pct": 29.0},
                {"network_id": 2, "production_watts": 50_000.0, "consumption_watts": 50_000.0, "max_production_watts": 61_000.0, "generator_load_pct": 81.0}
            ]
        }));
        let ev_pw = build_finish_event("mcp", "power_networks", &Map::new(), 44, &Ok(pw_out));
        assert_eq!(ev_pw.telemetry.as_ref().and_then(|t| t.power_load_pct), Some(29.0));

        // Verify ai_hud & factory_health_check narrations include duration ms
        let hud_out = ToolOutput::Json(serde_json::json!({
            "ok": true,
            "hud": {"state": "thinking", "text": "推进发射井"}
        }));
        let ev_hud = build_finish_event("mcp", "ai_hud", &Map::new(), 37, &Ok(hud_out));
        assert!(ev_hud.narration.contains("37 ms"), "narration={}", ev_hud.narration);

        let fh_out = ToolOutput::Json(serde_json::json!({
            "surface": "nauvis",
            "machines": {"total": 433, "working": 81, "stalled": 352, "no_fuel_boilers": 1},
            "construction_backlog": {"ghosts": 163},
            "damaged": {"total": 5},
            "power_warnings": []
        }));
        let ev_fh = build_finish_event("mcp", "factory_health_check", &Map::new(), 188, &Ok(fh_out));
        assert!(ev_fh.narration.contains("188 ms"), "narration={}", ev_fh.narration);

        assert_eq!(localize_entity_name("solid"), "固体燃料");
        assert_eq!(sanitize_obs_hud_text("接通远方机器人港口供电"), "接通远方机器人指令平台供电");
    }
}
