#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]

//! `factorio-mcp-gui`: Rune desktop application for Factorio MCP.
//!
//! Includes a 5-step beginner onboarding wizard, complete RCON & Factorio `config.ini`
//! configuration, interactive 50-tool debugger, Lua/Mod REPL, offline blueprint decoder
//! with ASCII preview, and an embedded Streamable HTTP MCP server with live logs.
//!
//! Headless screenshot verification scenes:
//!   `factorio-mcp-gui --scene onboarding-1 --snap out.png --size 1280x820`

mod fx_compositor;
mod icons;
mod state;
mod theme;
mod views;

use factorio_mcp::blueprint as bp;
use factorio_mcp::config::AppConfig;
use factorio_mcp::stream_feed::{
    HealthVisual, LiveTelemetryPatch, MapVisual, MissionItem, MissionStatus, MissionUpdate,
    PowerVisual, ProductionRow, ProductionVisual, ResearchVisual, StreamEvent, StreamPhase,
    VisualPayload, blueprint_visual_from_obj,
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
        s.sidebar.set_open(false);
        let sample = sample_blueprint_string();
        let bp_vis = bp::decode(&sample)
            .ok()
            .and_then(|obj| blueprint_visual_from_obj(&obj));
        // Seed smooth live trend histories for GPU line charts & latency waveform
        s.stream_telemetry.power_history_mw = [4.1, 4.4, 4.8, 5.2, 5.6, 5.9, 6.4, 6.8, 7.1, 7.56].into();
        s.stream_telemetry.active_ratio_history_pct = [18.0, 21.0, 24.0, 23.0, 26.5, 29.0, 30.2, 31.4].into();
        s.stream_telemetry.recent_latencies_ms = [58, 64, 52, 74, 49, 138, 62, 54, 48, 86, 51, 44].into();
        s.ingest_stream_event(StreamEvent {
            id: 1,
            timestamp: "20:18:02".into(),
            phase: StreamPhase::Finished,
            source: "stdio".into(),
            tool: "power_networks".into(),
            category: "电网分析".into(),
            narration: "电网实时读数：发电 7.56 MW / 满足率 100.0%".into(),
            duration_ms: 48,
            visual_kind: Some("power".into()),
            visual_text: None,
            visual: Some(VisualPayload::Power(PowerVisual {
                surface: "nauvis".into(),
                production_mw: 7.56,
                consumption_mw: 7.56,
                max_production_mw: 11.4,
                satisfaction_pct: 100.0,
                load_pct: Some(66.3),
                headroom_pct: Some(33.7),
                active_networks: 1,
                stalled_boilers: 0,
                stalled_generators: 0,
                producers: vec![("steam-engine".into(), 7.56)],
                consumers: vec![
                    ("electric-mining-drill".into(), 2.44),
                    ("assembling-machine-2".into(), 2.16),
                    ("assembling-machine-1".into(), 1.06),
                    ("inserter".into(), 0.55),
                    ("oil-refinery".into(), 0.45),
                ],
                alert: None,
            })),
            blueprint_string: None,
            metrics: vec![],
            telemetry: None,
        });
        s.ingest_stream_event(StreamEvent {
            id: 2,
            timestamp: "20:18:04".into(),
            phase: StreamPhase::Finished,
            source: "stdio".into(),
            tool: "research_status".into(),
            category: "科研进度".into(),
            narration: "科研进度：research-speed-4 80.0%".into(),
            duration_ms: 41,
            visual_kind: Some("research".into()),
            visual_text: None,
            visual: Some(VisualPayload::Research(ResearchVisual {
                current: Some("research-speed-4".into()),
                progress_pct: 80.0,
                rate_pct_per_min: 1.8,
                researched_count: 82,
                technology_count: 148,
                queue: vec!["research-speed-4".into(), "inserter-capacity-bonus-3".into()],
                active_labs: Some(12),
                total_labs: Some(12),
                alert: None,
            })),
            blueprint_string: None,
            metrics: vec![],
            telemetry: None,
        });
        s.ingest_stream_event(StreamEvent {
            id: 3,
            timestamp: "20:18:06".into(),
            phase: StreamPhase::Finished,
            source: "stdio".into(),
            tool: "factory_health_check".into(),
            category: "工厂体检".into(),
            narration: "工厂体检完成".into(),
            duration_ms: 142,
            visual_kind: Some("health".into()),
            visual_text: None,
            visual: Some(VisualPayload::Health(HealthVisual {
                surface: "nauvis".into(),
                total: 423,
                working: 133,
                stalled: 290,
                ghosts: 5,
                damaged: 0,
                power_warnings: 0,
                issues: vec![
                    ("full_output".into(), 120),
                    ("no_ingredients".into(), 70),
                ],
            })),
            blueprint_string: None,
            metrics: vec![],
            telemetry: None,
        });
        s.ingest_stream_event(StreamEvent {
            id: 4,
            timestamp: "20:18:07".into(),
            phase: StreamPhase::Finished,
            source: "stdio".into(),
            tool: "production_stats".into(),
            category: "产量统计".into(),
            narration: "产能快照更新".into(),
            duration_ms: 68,
            visual_kind: Some("production".into()),
            visual_text: None,
            visual: Some(VisualPayload::Production(ProductionVisual {
                surface: "nauvis".into(),
                window: "one_minute".into(),
                items: vec![
                    ProductionRow { name: "iron-plate".into(), produced_per_min: 663.0, consumed_per_min: 361.0, net_per_min: 302.0 },
                    ProductionRow { name: "copper-cable".into(), produced_per_min: 592.0, consumed_per_min: 599.0, net_per_min: -7.0 },
                    ProductionRow { name: "copper-plate".into(), produced_per_min: 149.0, consumed_per_min: 303.0, net_per_min: -154.0 },
                    ProductionRow { name: "electronic-circuit".into(), produced_per_min: 153.0, consumed_per_min: 161.0, net_per_min: -8.0 },
                    ProductionRow { name: "coal".into(), produced_per_min: 161.0, consumed_per_min: 192.0, net_per_min: -31.0 },
                ],
                fluids: vec![],
                deficits: vec!["copper-plate -154/m".into(), "coal -31/m".into()],
                alert: None,
            })),
            blueprint_string: None,
            metrics: vec![],
            telemetry: Some(LiveTelemetryPatch {
                agent_x: Some(24.7),
                agent_y: Some(-30.0),
                agent_hp: Some(250.0),
                agent_max_hp: Some(250.0),
                agent_state: Some("building".into()),
                agent_task: Some("扩建铜板熔炼线（+24 钢炉）".into()),
                mission_update: Some(MissionUpdate {
                    tasks: Some(vec![
                        MissionItem {
                            id: "m1".into(),
                            title: "扩建铜板熔炼线（+24 钢炉）".into(),
                            category: "产线扩建".into(),
                            status: MissionStatus::InProgress,
                            detail: Some("阶段 2/3 · 18/24 钢炉落地，接入煤带".into()),
                            progress_pct: Some(68),
                            started_at: "20:14:20".into(),
                            updated_at: Some("20:18:09".into()),
                            ops_count: 14,
                        },
                        MissionItem {
                            id: "m2".into(),
                            title: "扩容南区蒸汽发电至 12 MW".into(),
                            category: "电力规划".into(),
                            status: MissionStatus::Pending,
                            detail: Some("预留扩铜与后续科研供电余量".into()),
                            progress_pct: None,
                            started_at: "20:15:00".into(),
                            updated_at: None,
                            ops_count: 0,
                        },
                        MissionItem {
                            id: "m3".into(),
                            title: "修正 TH9 燃料带反向地下带".into(),
                            category: "运维排障".into(),
                            status: MissionStatus::Done,
                            detail: Some("全段复检零孤立地下带".into()),
                            progress_pct: Some(100),
                            started_at: "20:09:10".into(),
                            updated_at: Some("20:13:40".into()),
                            ops_count: 9,
                        },
                        MissionItem {
                            id: "m4".into(),
                            title: "补齐商城铜线与绿板缺料蓝图".into(),
                            category: "蓝图工程".into(),
                            status: MissionStatus::Done,
                            detail: Some("16 条施工告警清零，吞吐翻倍".into()),
                            progress_pct: Some(100),
                            started_at: "20:02:00".into(),
                            updated_at: Some("20:08:50".into()),
                            ops_count: 18,
                        },
                    ]),
                    ..Default::default()
                }),
                ..Default::default()
            }),
        });
        s.ingest_stream_event(StreamEvent {
            id: 5,
            timestamp: "20:18:09".into(),
            phase: StreamPhase::Finished,
            source: "stdio".into(),
            tool: "blueprint_create".into(),
            category: "蓝图设计".into(),
            narration: "蓝图已就绪".into(),
            duration_ms: 24,
            visual_kind: Some("blueprint".into()),
            visual_text: None,
            visual: bp_vis.map(VisualPayload::Blueprint),
            blueprint_string: Some(sample),
            metrics: vec![],
            telemetry: None,
        });
    }),
    ("stream-obs", |s| {
        demo_connected(s);
        s.page = NavPage::Stream;
        s.sidebar.set_open(false);
        s.stream_telemetry.power_history_mw = [3.9, 4.3, 4.8, 5.1, 5.8, 6.5, 7.2, 7.56].into();
        s.stream_telemetry.active_ratio_history_pct = [20.0, 22.0, 25.0, 28.0, 27.0, 30.0, 31.4].into();
        s.stream_telemetry.recent_latencies_ms = [62, 55, 78, 196, 68, 52, 48, 74, 59, 64].into();
        s.ingest_stream_event(StreamEvent {
            id: 8,
            timestamp: "20:19:01".into(),
            phase: StreamPhase::Finished,
            source: "stdio".into(),
            tool: "power_networks".into(),
            category: "电网分析".into(),
            narration: "电网实时读数".into(),
            duration_ms: 52,
            visual_kind: Some("power".into()),
            visual_text: None,
            visual: Some(VisualPayload::Power(PowerVisual {
                surface: "nauvis".into(),
                production_mw: 7.56,
                consumption_mw: 7.56,
                max_production_mw: 11.4,
                satisfaction_pct: 91.2,
                load_pct: Some(92.0),
                headroom_pct: Some(8.0),
                active_networks: 1,
                stalled_boilers: 1,
                stalled_generators: 0,
                producers: vec![("steam-engine".into(), 7.56)],
                consumers: vec![
                    ("electric-mining-drill".into(), 2.44),
                    ("assembling-machine-2".into(), 2.16),
                    ("assembling-machine-1".into(), 1.06),
                    ("inserter".into(), 0.55),
                ],
                alert: Some("CRITICAL BOILER FUEL DEFICIT [P0]: coal -31/m across 18 boilers".into()),
            })),
            blueprint_string: None,
            metrics: vec![],
            telemetry: None,
        });
        s.ingest_stream_event(StreamEvent {
            id: 9,
            timestamp: "20:19:04".into(),
            phase: StreamPhase::Finished,
            source: "stdio".into(),
            tool: "research_status".into(),
            category: "科研进度".into(),
            narration: "科研进度更新".into(),
            duration_ms: 45,
            visual_kind: Some("research".into()),
            visual_text: None,
            visual: Some(VisualPayload::Research(ResearchVisual {
                current: Some("research-speed-4".into()),
                progress_pct: 80.0,
                rate_pct_per_min: 1.8,
                researched_count: 82,
                technology_count: 148,
                queue: vec!["research-speed-4".into(), "inserter-capacity-bonus-3".into()],
                active_labs: Some(12),
                total_labs: Some(12),
                alert: None,
            })),
            blueprint_string: None,
            metrics: vec![],
            telemetry: None,
        });
        s.ingest_stream_event(StreamEvent {
            id: 10,
            timestamp: "20:19:07".into(),
            phase: StreamPhase::Finished,
            source: "stdio".into(),
            tool: "factory_health_check".into(),
            category: "工厂体检".into(),
            narration: "工厂体检完成".into(),
            duration_ms: 196,
            visual_kind: Some("health".into()),
            visual_text: None,
            visual: Some(VisualPayload::Health(HealthVisual {
                surface: "nauvis".into(),
                total: 423,
                working: 133,
                stalled: 290,
                ghosts: 5,
                damaged: 1,
                power_warnings: 2,
                issues: vec![("full_output".into(), 120), ("no_ingredients".into(), 70)],
            })),
            blueprint_string: None,
            metrics: vec![],
            telemetry: Some(LiveTelemetryPatch {
                agent_x: Some(24.7),
                agent_y: Some(-30.0),
                agent_hp: Some(250.0),
                agent_max_hp: Some(250.0),
                agent_state: Some("building".into()),
                agent_task: Some("抢修锅炉煤带并启动扩铜计划".into()),
                mission_update: Some(MissionUpdate {
                    tasks: Some(vec![
                        MissionItem {
                            id: "o1".into(),
                            title: "抢修南区发电厂缺煤锅炉".into(),
                            category: "电力急救".into(),
                            status: MissionStatus::InProgress,
                            detail: Some("分流煤矿主带 · 消除 P0 断电风险".into()),
                            progress_pct: Some(55),
                            started_at: "20:17:30".into(),
                            updated_at: Some("20:19:12".into()),
                            ops_count: 7,
                        },
                        MissionItem {
                            id: "o2".into(),
                            title: "部署东区 24 钢炉铜板熔炼线".into(),
                            category: "产线扩建".into(),
                            status: MissionStatus::Pending,
                            detail: Some("填平铜板 -154/m 缺口".into()),
                            progress_pct: None,
                            started_at: "20:18:00".into(),
                            updated_at: None,
                            ops_count: 0,
                        },
                        MissionItem {
                            id: "o3".into(),
                            title: "打通 IRFS 钢铁主线并点火".into(),
                            category: "产线投产".into(),
                            status: MissionStatus::Done,
                            detail: Some("铁板产出跃升至 663/m".into()),
                            progress_pct: Some(100),
                            started_at: "19:55:00".into(),
                            updated_at: Some("20:12:00".into()),
                            ops_count: 23,
                        },
                    ]),
                    ..Default::default()
                }),
                ..Default::default()
            }),
        });
        s.ingest_stream_event(StreamEvent {
            id: 11,
            timestamp: "20:19:10".into(),
            phase: StreamPhase::Finished,
            source: "stdio".into(),
            tool: "production_stats".into(),
            category: "产量统计".into(),
            narration: "产能快照更新".into(),
            duration_ms: 74,
            visual_kind: Some("production".into()),
            visual_text: None,
            visual: Some(VisualPayload::Production(ProductionVisual {
                surface: "nauvis".into(),
                window: "one_minute".into(),
                items: vec![
                    ProductionRow { name: "iron-plate".into(), produced_per_min: 663.0, consumed_per_min: 361.0, net_per_min: 302.0 },
                    ProductionRow { name: "copper-cable".into(), produced_per_min: 592.0, consumed_per_min: 599.0, net_per_min: -7.0 },
                    ProductionRow { name: "copper-plate".into(), produced_per_min: 149.0, consumed_per_min: 303.0, net_per_min: -154.0 },
                    ProductionRow { name: "electronic-circuit".into(), produced_per_min: 153.0, consumed_per_min: 161.0, net_per_min: -8.0 },
                    ProductionRow { name: "coal".into(), produced_per_min: 161.0, consumed_per_min: 192.0, net_per_min: -31.0 },
                ],
                fluids: vec![],
                deficits: vec!["copper-plate -154/m".into(), "coal -31/m".into()],
                alert: None,
            })),
            blueprint_string: None,
            metrics: vec![],
            telemetry: None,
        });
        s.ingest_stream_event(StreamEvent {
            id: 12,
            timestamp: "20:19:12".into(),
            phase: StreamPhase::Finished,
            source: "stdio".into(),
            tool: "render_map".into(),
            category: "地图侦察".into(),
            narration: "战术雷达图更新".into(),
            duration_ms: 42,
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
                    ("?".into(), "迷雾".into()),
                ],
            })),
            blueprint_string: None,
            metrics: vec![],
            telemetry: None,
        });
    }),
    ("stream-transparent", |s| {
        demo_connected(s);
        s.page = NavPage::Stream;
        s.transparent_overlay = true;
        s.sidebar.set_open(false);
        s.stream_telemetry.power_history_mw =
            vec![5.8, 6.2, 6.7, 7.1, 6.9, 7.3, 7.56, 7.48, 7.56].into();
        s.stream_telemetry.active_ratio_history_pct =
            vec![24.0, 26.5, 29.0, 28.0, 31.2, 30.8, 31.4, 32.0, 31.4].into();
        s.stream_telemetry.recent_latencies_ms =
            vec![48, 52, 61, 44, 138, 62, 54, 49, 78, 56, 42, 38, 64, 51, 45, 58].into();
        s.ingest_stream_event(StreamEvent {
            id: 21,
            timestamp: "21:05:10".into(),
            phase: StreamPhase::Finished,
            source: "stdio".into(),
            tool: "factory_health_check".into(),
            category: "工厂体检".into(),
            narration: "工厂体检完成：运行 133 台，停机 290 台，受损 0 处".into(),
            duration_ms: 82,
            visual_kind: Some("health".into()),
            visual_text: None,
            visual: Some(VisualPayload::Health(HealthVisual {
                surface: "nauvis".into(),
                total: 423,
                working: 133,
                stalled: 290,
                ghosts: 5,
                damaged: 0,
                power_warnings: 0,
                issues: vec![
                    ("full_output".into(), 120),
                    ("no_ingredients".into(), 70),
                    ("no_minable_resources".into(), 19),
                ],
            })),
            blueprint_string: None,
            metrics: vec![],
            telemetry: Some(LiveTelemetryPatch {
                game_version: Some("2.1.28".into()),
                play_time: Some("20h15m".into()),
                power_mw: Some(7.56),
                power_cons_mw: Some(7.56),
                power_max_mw: Some(11.4),
                power_sat_pct: Some(100.0),
                power_load_pct: Some(66.3),
                power_consumers: Some(vec![
                    ("electric-mining-drill".into(), 2.44),
                    ("assembling-machine-2".into(), 2.16),
                    ("assembling-machine-1".into(), 1.06),
                    ("inserter".into(), 0.55),
                ]),
                research_name: Some("power-armor".into()),
                research_pct: Some(84.1),
                research_done: Some(84),
                research_total: Some(148),
                research_rate: Some(2.4),
                research_queue: Some(vec!["power-armor".into(), "braking-force-1".into()]),
                agent_x: Some(25.0),
                agent_y: Some(-30.0),
                agent_hp: Some(250.0),
                agent_max_hp: Some(250.0),
                agent_state: Some("building".into()),
                agent_task: Some("扩建铜板熔炼线（+24 钢炉）".into()),
                mission_update: Some(MissionUpdate {
                    tasks: Some(vec![
                        MissionItem {
                            id: "m1".into(),
                            title: "扩建铜板熔炼线（+24 钢炉）".into(),
                            category: "产线扩建".into(),
                            status: MissionStatus::InProgress,
                            detail: Some("阶段 2/3 · 18/24 钢炉落地，接入煤带".into()),
                            progress_pct: Some(68),
                            started_at: "20:55:00".into(),
                            updated_at: Some("21:05:10".into()),
                            ops_count: 15,
                        },
                        MissionItem {
                            id: "m2".into(),
                            title: "扩容南区蒸汽发电至 12 MW".into(),
                            category: "电力规划".into(),
                            status: MissionStatus::Pending,
                            detail: Some("预留扩铜与后续科研供电余量".into()),
                            progress_pct: None,
                            started_at: "20:58:00".into(),
                            updated_at: None,
                            ops_count: 0,
                        },
                        MissionItem {
                            id: "m3".into(),
                            title: "打通 IY 铁矿主线并补齐传送带".into(),
                            category: "产线投产".into(),
                            status: MissionStatus::Done,
                            detail: Some("铁板产能稳步回升".into()),
                            progress_pct: Some(100),
                            started_at: "20:42:00".into(),
                            updated_at: Some("21:00:00".into()),
                            ops_count: 23,
                        },
                    ]),
                    ..Default::default()
                }),
                ..Default::default()
            }),
        });
        s.ingest_stream_event(StreamEvent {
            id: 22,
            timestamp: "21:05:12".into(),
            phase: StreamPhase::Finished,
            source: "stdio".into(),
            tool: "production_stats".into(),
            category: "产量统计".into(),
            narration: "产能快照更新".into(),
            duration_ms: 58,
            visual_kind: Some("production".into()),
            visual_text: None,
            visual: Some(VisualPayload::Production(ProductionVisual {
                surface: "nauvis".into(),
                window: "one_minute".into(),
                items: vec![
                    ProductionRow { name: "iron-plate".into(), produced_per_min: 663.0, consumed_per_min: 361.0, net_per_min: 302.0 },
                    ProductionRow { name: "copper-cable".into(), produced_per_min: 592.0, consumed_per_min: 599.0, net_per_min: -7.0 },
                    ProductionRow { name: "copper-plate".into(), produced_per_min: 149.0, consumed_per_min: 303.0, net_per_min: -154.0 },
                    ProductionRow { name: "electronic-circuit".into(), produced_per_min: 153.0, consumed_per_min: 161.0, net_per_min: -8.0 },
                    ProductionRow { name: "coal".into(), produced_per_min: 161.0, consumed_per_min: 192.0, net_per_min: -31.0 },
                ],
                fluids: vec![],
                deficits: vec!["copper-plate -154/m".into(), "coal -31/m".into()],
                alert: None,
            })),
            blueprint_string: None,
            metrics: vec![],
            telemetry: None,
        });
        if let Some(bp_vis) = blueprint_visual_from_obj(
            &bp::decode(&sample_blueprint_string()).expect("decode sample bp"),
        ) {
            s.stream_stage_2d = Some(VisualPayload::Blueprint(bp_vis));
            s.stream_stage_2d_kind = Some("blueprint".into());
        }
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

fn parse_layout_arg() -> Option<factorio_mcp_obs_web::DeckLayout> {
    let raw = parse_cli_arg("--layout")?;
    match raw.trim().to_ascii_lowercase().as_str() {
        "stage" | "full" | "studio" => Some(factorio_mcp_obs_web::DeckLayout::Stage),
        "dock" | "bar" | "bottom" => Some(factorio_mcp_obs_web::DeckLayout::Dock),
        "overlay" | "hud" | "live" => Some(factorio_mcp_obs_web::DeckLayout::Overlay),
        _ => None,
    }
}

fn has_cli_flag(flags: &[&str]) -> bool {
    std::env::args().skip(1).any(|a| flags.contains(&a.as_str()))
}

fn init_state() -> AppState {
    let is_scene = std::env::args().any(|a| a == "--scene" || a.starts_with("--scene="));
    let transparent_overlay = has_cli_flag(&["--transparent", "--obs-overlay", "--overlay"]);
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
    if !is_scene {
        st.stream_layout = parse_layout_arg();
        if transparent_overlay {
            st.transparent_overlay = true;
            st.page = NavPage::Stream;
            st.sidebar.set_open(false);
        } else if let Some(ref sp) = cfg.start_page
            && let Some(page) = parse_start_page(sp)
        {
            st.page = page;
            if page == NavPage::Stream {
                st.sidebar.set_open(false);
            }
        }
    }
    st
}

fn main() {
    let is_scene = std::env::args().any(|a| a == "--scene" || a.starts_with("--scene="));
    let transparent_overlay = has_cli_flag(&["--transparent", "--obs-overlay", "--overlay"]);
    let always_on_top = has_cli_flag(&["--always-on-top", "--topmost"]);
    let initial_size = if is_scene {
        (1240.0, 820.0)
    } else {
        parse_window_size(&AppConfig::load())
    };
    let spec = AppSpec {
        scenes: SCENES,
        ..AppSpec::new("Factorio MCP", initial_size, init_state, views::view)
    };
    let mut app = rune::App::new(spec)
        .compositor(fx_compositor::dashboard_compositor())
        .font_smoothing(rune::FontSmoothing::Off)
        .tab_visits_controls(true);
    if transparent_overlay {
        app = app.window_options(rune::WindowOptions {
            transparent: true,
            borderless: true,
            always_on_top,
            ..Default::default()
        });
    }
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
