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
            let (narration, visual_kind, visual_text, blueprint_string, metrics) =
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
        "blueprint_create" => {
            let lbl = args.get("label").and_then(Value::as_str).unwrap_or("新蓝图");
            let cnt = args.get("entities").and_then(Value::as_array).map_or(0, Vec::len);
            ("蓝图设计", format!("正在离线设计蓝图「{lbl}」（{cnt} 个实体），即将输出蓝图字符串..."))
        }
        "blueprint_decode" => ("蓝图解析", "正在解码蓝图字符串并生成物料清单与 ASCII 空间预览...".into()),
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
            (
                format!("已连接 Factorio {ver}（时长 {pt}，{mods} 个模组）"),
                Some("json".into()),
                Some(serde_json::to_string_pretty(v).unwrap_or_default()),
                None,
                metrics,
            )
        }
        "factory_health_check" => {
            let total = v["machines"]["total"].as_i64().unwrap_or(0);
            let working = v["machines"]["working"].as_i64().unwrap_or(0);
            let stalled = v["machines"]["stalled"].as_i64().unwrap_or(0);
            let ghosts = v["construction_backlog"]["ghosts"].as_i64().unwrap_or(0);
            let damaged = v["damaged"]["total"].as_i64().unwrap_or(0);
            metrics.push(("运行中".into(), format!("{working}/{total}")));
            metrics.push(("停机设备".into(), format!("{stalled}")));
            metrics.push(("待建虚影".into(), format!("{ghosts}")));
            metrics.push(("受损建筑".into(), format!("{damaged}")));
            let mut lines = vec![format!(
                "表面：{}  |  总生产设备：{total}  运行中：{working}  停机：{stalled}",
                v["surface"].as_str().unwrap_or("nauvis")
            )];
            if let Some(issues) = v["machines"]["by_issue"].as_array()
                && !issues.is_empty()
            {
                lines.push("\n停机原因分布：".into());
                for it in issues.iter().take(6) {
                    lines.push(format!(
                        "  • {} : {} 台",
                        it["status"].as_str().unwrap_or("?"),
                        it["count"].as_i64().unwrap_or(0)
                    ));
                }
            }
            if let Some(pw) = v["power_warnings"].as_array()
                && !pw.is_empty()
            {
                lines.push(format!("\n⚠ 发现 {} 个供电不足电网！", pw.len()));
            }
            if ghosts > 0 {
                lines.push(format!("\n待建造虚影：{ghosts} 个"));
            }
            (
                format!("工厂体检完成：运行 {working} 台，停机 {stalled} 台，受损 {damaged} 处"),
                Some("health".into()),
                Some(lines.join("\n")),
                None,
                metrics,
            )
        }
        "render_map" => {
            let w = v["width"].as_i64().unwrap_or(0);
            let h = v["height"].as_i64().unwrap_or(0);
            let surf = v["surface"].as_str().unwrap_or("nauvis");
            let map_str = v["map"].as_str().unwrap_or("");
            let leg: String = v["legend"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join("  |  ")
                })
                .unwrap_or_default();
            metrics.push(("表面".into(), surf.into()));
            metrics.push(("区域尺寸".into(), format!("{w}×{h}")));
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            (
                format!("已完成 {surf} 战术地图绘制（{w}×{h} 格）"),
                Some("ascii_map".into()),
                Some(format!("{map_str}\n\n图例：{leg}")),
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
            let label = v
                .pointer("/summary/label")
                .and_then(Value::as_str)
                .unwrap_or("蓝图");
            let ent_cnt = v
                .pointer("/summary/entity_count")
                .or_else(|| v.get("entity_count"))
                .and_then(Value::as_i64)
                .unwrap_or(0);
            let w = v.pointer("/summary/size/width").and_then(Value::as_i64);
            let h = v.pointer("/summary/size/height").and_then(Value::as_i64);
            metrics.push(("名称".into(), label.into()));
            metrics.push(("实体数".into(), format!("{ent_cnt}")));
            if let (Some(w), Some(h)) = (w, h) {
                metrics.push(("尺寸".into(), format!("{w}×{h}")));
            }
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            let ascii = v
                .get("ascii")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| serde_json::to_string_pretty(v).unwrap_or_default());
            (
                format!("蓝图「{label}」已就绪（{ent_cnt} 个实体）· 请点击复制并在游戏中 Ctrl+V 导入"),
                Some("blueprint".into()),
                Some(ascii),
                bp_str,
                metrics,
            )
        }
        "blueprint_bom_compare" => {
            let ready = v["ready"].as_bool().unwrap_or(false);
            let missing_cnt = v["missing_count"].as_i64().unwrap_or(0);
            metrics.push(("库存状态".into(), if ready { "物料充足".into() } else { format!("缺 {missing_cnt} 种") }));
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            let mut lines = Vec::new();
            if ready {
                lines.push("✓ 物流网络库存完全满足该蓝图所需物料！".into());
            } else if let Some(arr) = v["missing"].as_array() {
                lines.push("缺少物料清单：".into());
                for m in arr.iter().take(12) {
                    lines.push(format!(
                        "  • {}  需要 {} / 现有 {} / 缺 {}",
                        m["item"].as_str().unwrap_or("?"),
                        m["required"].as_i64().unwrap_or(0),
                        m["available"].as_i64().unwrap_or(0),
                        m["shortage"].as_i64().unwrap_or(0),
                    ));
                }
            }
            (
                if ready {
                    "蓝图缺料对比完成：物流库存完全充足！".into()
                } else {
                    format!("蓝图缺料对比完成：还缺少 {missing_cnt} 种物料")
                },
                Some("bom".into()),
                Some(lines.join("\n")),
                None,
                metrics,
            )
        }
        _ if tool.starts_with("helmod_") => {
            let mid = v.get("model_id").and_then(Value::as_str).unwrap_or("-");
            metrics.push(("模型".into(), mid.into()));
            if let Some(pw) = v.pointer("/root/power_w").and_then(Value::as_f64) {
                metrics.push(("总功耗".into(), format!("{:.1} kW", pw / 1000.0)));
            }
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            let pretty = serde_json::to_string_pretty(v).unwrap_or_default();
            let clipped: String = pretty.chars().take(1800).collect();
            (
                format!("Helmod 产线规划已更新（模型 {mid}，{duration_ms} ms）"),
                Some("helmod".into()),
                Some(clipped),
                None,
                metrics,
            )
        }
        _ => {
            metrics.push(("耗时".into(), format!("{duration_ms} ms")));
            let pretty = serde_json::to_string_pretty(v).unwrap_or_default();
            let clipped: String = pretty.chars().take(1800).collect();
            (
                format!("{tool} 执行完成（{duration_ms} ms）"),
                Some("json".into()),
                Some(clipped),
                None,
                metrics,
            )
        }
    }
}
