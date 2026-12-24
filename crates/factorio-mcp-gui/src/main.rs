#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]

//! `factorio-mcp-gui`: Rune desktop application for Factorio MCP.
//!
//! Includes a 5-step beginner onboarding wizard, complete RCON & Factorio `config.ini`
//! configuration, interactive 50-tool debugger, Lua/Mod REPL, offline blueprint decoder
//! with ASCII preview, and an embedded Streamable HTTP MCP server with live logs.
//!
//! Headless screenshot verification scenes:
//!   `factorio-mcp-gui --scene onboarding-1 --snap out.png --size 1280x820`

mod icons;
mod state;
mod theme;
mod views;

use factorio_mcp::blueprint as bp;
use factorio_mcp::config::AppConfig;
use factorio_mcp::stream_feed::{
    MapVisual, StreamEvent, StreamPhase, VisualPayload, blueprint_visual_from_obj,
};
use factorio_mcp::tools::LogEvent;
use rune::AppSpec;
use state::{AppState, NavPage, ThemePref, sample_blueprint_string, spawn_worker};

fn demo_connected(s: &mut AppState) {
    s.config.rcon_host = "127.0.0.1".into();
    s.config.rcon_port = 27115;
    s.config.rcon_password = "factorio-mcp-dev".into();
    s.edit_host.replace_text("127.0.0.1");
    s.edit_port.replace_text("27115");
    s.edit_password.replace_text("factorio-mcp-dev");
    s.conn.connected = true;
    s.conn.latency_ms = Some(6);
    s.conn.game_version = Some("2.1.28".into());
    s.conn.play_time = Some("1h25m".into());
    s.conn.surfaces = vec!["nauvis".into()];
    s.conn.players = vec!["Engineer".into()];
    s.conn.active_mods = vec![
        ("base".into(), "2.1.28".into()),
        ("helmod".into(), "2.4.3".into()),
    ];
    s.conn.helmod_version = Some("2.4.3".into());
}

const SCENES: &[(&str, fn(&mut AppState))] = &[
    ("onboarding-1", |s| {
        s.page = NavPage::Onboarding;
        s.onboarding_step = 0;
    }),
    ("onboarding-2", |s| {
        s.page = NavPage::Onboarding;
        s.onboarding_step = 1;
    }),
    ("onboarding-3", |s| {
        demo_connected(s);
        s.page = NavPage::Onboarding;
        s.onboarding_step = 2;
    }),
    ("onboarding-4", |s| {
        demo_connected(s);
        s.page = NavPage::Onboarding;
        s.onboarding_step = 3;
    }),
    ("onboarding-5", |s| {
        demo_connected(s);
        s.page = NavPage::Onboarding;
        s.onboarding_step = 4;
        s.onboarding_try_title = "读取工厂状态 (factorio_status)".into();
        s.onboarding_try_output = "{\n  \"game_version\": \"2.1.28\",\n  \"mods\": { \"base\": \"2.1.28\", \"helmod\": \"2.4.3\" },\n  \"play_time\": \"1h25m\",\n  \"surfaces\": [{ \"name\": \"nauvis\", \"planet\": \"nauvis\" }]\n}".into();
    }),
    ("stream", |s| {
        demo_connected(s);
        s.page = NavPage::Stream;
        s.config.stream_pacing_ms = 600;
        let sample = sample_blueprint_string();
        let bp_vis = bp::decode(&sample)
            .ok()
            .and_then(|obj| blueprint_visual_from_obj(&obj));
        s.ingest_stream_event(StreamEvent {
            id: 1,
            timestamp: "22:18:02".into(),
            phase: StreamPhase::Finished,
            source: "stdio".into(),
            tool: "factory_health_check".into(),
            category: "工厂体检".into(),
            narration: "工厂体检完成：运行 24 台，停机 3 台，受损 0 处".into(),
            duration_ms: 11,
            visual_kind: Some("health".into()),
            visual_text: None,
            visual: None,
            blueprint_string: None,
            metrics: vec![],
        });
        s.ingest_stream_event(StreamEvent {
            id: 2,
            timestamp: "22:18:05".into(),
            phase: StreamPhase::Finished,
            source: "stdio".into(),
            tool: "render_map".into(),
            category: "地图侦察".into(),
            narration: "已完成 nauvis 战术小地图侦察（16×16 格）".into(),
            duration_ms: 9,
            visual_kind: Some("map".into()),
            visual_text: None,
            visual: None,
            blueprint_string: None,
            metrics: vec![],
        });
        s.ingest_stream_event(StreamEvent {
            id: 3,
            timestamp: "22:18:09".into(),
            phase: StreamPhase::Finished,
            source: "stdio".into(),
            tool: "blueprint_create".into(),
            category: "蓝图设计".into(),
            narration: "蓝图「齿轮示范单元」已就绪（8 个实体）· 请点击复制并在游戏中 Ctrl+V 导入".into(),
            duration_ms: 6,
            visual_kind: Some("blueprint".into()),
            visual_text: None,
            visual: bp_vis.map(VisualPayload::Blueprint),
            blueprint_string: Some(sample),
            metrics: vec![
                ("名称".into(), "齿轮示范单元".into()),
                ("实体数".into(), "8".into()),
                ("尺寸".into(), "5×5".into()),
                ("耗时".into(), "6 ms".into()),
            ],
        });
    }),
    ("stream-obs", |s| {
        demo_connected(s);
        s.page = NavPage::Stream;
        s.obs_compact_mode = true;
        s.sidebar.set_open(false);
        s.ingest_stream_event(StreamEvent {
            id: 8,
            timestamp: "22:19:01".into(),
            phase: StreamPhase::Finished,
            source: "stdio".into(),
            tool: "factorio_status".into(),
            category: "工厂概览".into(),
            narration: "已连接 Factorio 2.1.28（游玩时长 1h25m，2 个模组）".into(),
            duration_ms: 6,
            visual_kind: None,
            visual_text: None,
            visual: None,
            blueprint_string: None,
            metrics: vec![],
        });
        s.ingest_stream_event(StreamEvent {
            id: 9,
            timestamp: "22:19:07".into(),
            phase: StreamPhase::Finished,
            source: "stdio".into(),
            tool: "factory_health_check".into(),
            category: "工厂体检".into(),
            narration: "工厂体检完成：运行 24 台，停机 3 台，受损 0 处".into(),
            duration_ms: 11,
            visual_kind: None,
            visual_text: None,
            visual: None,
            blueprint_string: None,
            metrics: vec![],
        });
        s.ingest_stream_event(StreamEvent {
            id: 10,
            timestamp: "22:19:12".into(),
            phase: StreamPhase::Started,
            source: "stdio".into(),
            tool: "render_map".into(),
            category: "地图侦察".into(),
            narration: "正在侦察 (0, 0) 周围 16 格已探索区域并渲染 2D 战术小地图...".into(),
            duration_ms: 0,
            visual_kind: Some("map".into()),
            visual_text: None,
            visual: Some(VisualPayload::Map(MapVisual {
                surface: "nauvis".into(),
                origin_x: -8,
                origin_y: -8,
                width: 16,
                height: 16,
                rows: vec![
                    "~~~..tttt....???".into(),
                    "~~...tt......???".into(),
                    "~..iiii......???".into(),
                    "...iiiii..cc.???".into(),
                    "...iii>>>vcc..??".into(),
                    ".....AAA.vccc.??".into(),
                    ".....AAA.vcc....".into(),
                    "..@..AAA.v......".into(),
                    ".....^<<<v..BB..".into(),
                    "....t....v..BB..".into(),
                    "...tt.kk.>>>>...".into(),
                    ".....kkk...AAA..".into(),
                    ".....kk....AAA..".into(),
                    "..........sAAA..".into(),
                    "??.......sss..oo".into(),
                    "???.......ss..oo".into(),
                ],
                legend: vec![
                    ("~".into(), "水域".into()),
                    ("i".into(), "铁矿".into()),
                    ("c".into(), "铜矿".into()),
                    ("k".into(), "煤矿".into()),
                    ("s".into(), "石矿".into()),
                    ("o".into(), "原油".into()),
                    ("t".into(), "森林".into()),
                    (">".into(), "传送带".into()),
                    ("A".into(), "组装机".into()),
                    ("B".into(), "电炉".into()),
                    ("@".into(), "玩家".into()),
                    ("?".into(), "未探索迷雾".into()),
                ],
            })),
            blueprint_string: None,
            metrics: vec![
                ("表面".into(), "nauvis".into()),
                ("区域尺寸".into(), "16×16".into()),
                ("迷雾保护".into(), "已开启".into()),
            ],
        });
    }),
    ("config", |s| {
        demo_connected(s);
        s.page = NavPage::Config;
    }),
    ("debugger", |s| {
        demo_connected(s);
        s.page = NavPage::Debugger;
        s.select_tool("helmod_list_models");
        s.tool_latency_ms = Some(8);
        s.tool_output = "{\n  \"models\": [\n    {\n      \"id\": \"model_1\",\n      \"owner\": \"Engineer\",\n      \"time\": \"minute\",\n      \"products\": [{ \"name\": \"electronic-circuit\", \"count\": 60 }]\n    }\n  ]\n}".into();
    }),
    ("blueprint", |s| {
        demo_connected(s);
        s.config.library_root = "~/.factorio-mcp/blueprints".into();
        s.page = NavPage::Blueprint;
        s.decode_current_blueprint();
    }),
    ("logs", |s| {
        demo_connected(s);
        s.page = NavPage::Logs;
        s.http_running = true;
        s.http_addr = Some("http://127.0.0.1:8765/mcp".into());
        s.push_log(LogEvent {
            timestamp: "01:12:04".into(),
            source: "http".into(),
            tool: "factorio_status".into(),
            duration_ms: 6,
            ok: true,
            summary: "Factorio 2.1.28 (2 mods)".into(),
        });
        s.push_log(LogEvent {
            timestamp: "01:12:09".into(),
            source: "debugger".into(),
            tool: "helmod_list_models".into(),
            duration_ms: 8,
            ok: true,
            summary: "{\"models\":[{\"id\":\"model_1\"}]}".into(),
        });
    }),
    ("onboarding-1-light", |s| {
        s.theme = ThemePref::Light;
        s.page = NavPage::Onboarding;
        s.onboarding_step = 0;
    }),
];

fn parse_cli_arg(flag: &str) -> Option<String> {
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        if a == flag {
            return args.next();
        }
        if let Some(rest) = a.strip_prefix(&format!("{flag}=")) {
            return Some(rest.to_owned());
        }
    }
    None
}

fn parse_window_size(cfg: &AppConfig) -> (f32, f32) {
    if let Some(raw) = parse_cli_arg("--size")
        && let Some((w, h)) = raw.split_once('x').or_else(|| raw.split_once('X'))
        && let (Ok(wf), Ok(hf)) = (w.trim().parse::<f32>(), h.trim().parse::<f32>())
        && wf >= 480.0
        && hf >= 320.0
    {
        return (wf, hf);
    }
    if let Some([w, h]) = cfg.window_size
        && w >= 480
        && h >= 320
    {
        return (w as f32, h as f32);
    }
    (1240.0, 820.0)
}

fn parse_start_page(name: &str) -> Option<NavPage> {
    match name.trim().to_ascii_lowercase().as_str() {
        "onboarding" => Some(NavPage::Onboarding),
        "stream" | "obs" => Some(NavPage::Stream),
        "config" => Some(NavPage::Config),
        "debugger" => Some(NavPage::Debugger),
        "blueprint" => Some(NavPage::Blueprint),
        "logs" => Some(NavPage::Logs),
        _ => None,
    }
}

fn init_state() -> AppState {
    let is_scene = std::env::args().any(|a| a == "--scene" || a.starts_with("--scene="));
    let mut cfg = if is_scene {
        AppConfig::default()
    } else {
        AppConfig::load()
    };
    if !is_scene {
        if let Some(raw_port) = parse_cli_arg("--obs-port")
            && let Ok(p) = raw_port.trim().parse::<u16>()
        {
            cfg.obs_port = (p > 0).then_some(p);
        }
        if let Some(sp) = parse_cli_arg("--start-page") {
            cfg.start_page = Some(sp);
        }
        if let Some(raw) = parse_cli_arg("--size")
            && let Some((w, h)) = raw.split_once('x').or_else(|| raw.split_once('X'))
            && let (Ok(wu), Ok(hu)) = (w.trim().parse::<u32>(), h.trim().parse::<u32>())
            && wu >= 480
            && hu >= 320
        {
            cfg.window_size = Some([wu, hu]);
        }
    }
    let mut st = AppState::new(cfg.clone(), None);
    if !is_scene
        && let Some(ref sp) = cfg.start_page
        && let Some(page) = parse_start_page(sp)
    {
        st.page = page;
    }
    st
}

fn main() {
    let is_scene = std::env::args().any(|a| a == "--scene" || a.starts_with("--scene="));
    let initial_size = if is_scene {
        (1240.0, 820.0)
    } else {
        parse_window_size(&AppConfig::load())
    };
    let spec = AppSpec {
        scenes: SCENES,
        ..AppSpec::new("Factorio MCP", initial_size, init_state, views::view)
    };
    let app = rune::App::new(spec)
        .font_smoothing(rune::FontSmoothing::Off)
        .tab_visits_controls(true);
    let handle = app.handle();
    let is_scene = std::env::args().any(|a| a == "--scene" || a.starts_with("--scene="));
    app.on_ready(move |_| {
        if is_scene {
            return;
        }
        let tx = spawn_worker(handle.clone());
        handle.update(move |s, _| {
            s.worker = Some(tx);
            if !s.config.rcon_password.trim().is_empty() {
                s.trigger_probe();
            }
        });
    })
    .run();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_gui_scenes_build_and_layout() {
        for (name, setup) in SCENES {
            let mut st = AppState::new(AppConfig::default(), None);
            setup(&mut st);
            let mut rt = rune::Runtime::new(
                st,
                views::view,
                (1280.0, 820.0),
                rune::Env::new(true, 1.0),
            );
            rt.frame(0.0);
            assert!(
                rt.find("root").is_some(),
                "scene '{name}' failed to lay out root element"
            );
        }
    }

    #[test]
    fn onboarding_navigation_clicks_through_all_steps() {
        let st = AppState::new(AppConfig::default(), None);
        let mut rt = rune::Runtime::new(
            st,
            views::view,
            (1280.0, 820.0),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        assert_eq!(rt.state.onboarding_step, 0);
        for target in 1..5 {
            let key = format!("step-tab-{target}");
            let (x, y) = rt.find(&key).unwrap_or_else(|| panic!("missing {key}"));
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(1.0 / 60.0);
            assert_eq!(rt.state.onboarding_step, target);
        }
    }
}
