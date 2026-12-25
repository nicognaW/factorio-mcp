//! Shared Rune Command Deck UI (`stream_view`, `charts`, `canvas`, `fx_compositor`, `theme`, `icons`)
//! compiled natively for `factorio-mcp-gui` AND to WebAssembly (`wasm32-unknown-unknown`,
//! WebGPU with automatic WebGL2 fallback) for OBS Browser Source (`/obs`).
//!
//! Single source of truth: both desktop and web/OBS run the exact same Rust layout, GPU vector
//! charts, and `rune-fx` WGSL shaders.

pub mod canvas;
pub mod charts;
pub mod fx_compositor;
pub mod icons;
pub mod stream_view;
pub mod theme;

pub use stream_view::{DeckLayout, DeckView};

use factorio_mcp_telemetry::{
    HealthVisual, LiveTelemetryPatch, LiveTelemetryState, MapVisual, MissionItem, MissionStatus,
    MissionUpdate, ObsInitWire, PowerVisual, ProductionRow, ProductionVisual, ResearchVisual,
    StreamEvent, StreamPhase, VisualPayload,
};

/// State container for the WebAssembly Rune OBS Command Deck.
pub struct WebDeckState {
    pub telemetry: LiveTelemetryState,
    pub stage_2d: Option<VisualPayload>,
    pub transparent_overlay: bool,
    pub layout: DeckLayout,
}

impl WebDeckState {
    pub fn new(transparent_overlay: bool, layout: DeckLayout) -> Self {
        Self {
            telemetry: LiveTelemetryState::default(),
            stage_2d: None,
            transparent_overlay,
            layout,
        }
    }

    pub fn ingest_init(&mut self, wire: ObsInitWire) {
        self.telemetry.merge_preserving_valid(wire.telemetry);
        if let Some(v) = wire.stage_2d {
            self.stage_2d = Some(v);
        } else if let Some(v) = wire.visual
            && matches!(
                v,
                VisualPayload::Blueprint(_) | VisualPayload::Map(_) | VisualPayload::Bom(_)
            )
        {
            self.stage_2d = Some(v);
        }
    }

    pub fn ingest_event(&mut self, ev: StreamEvent) {
        if let Some(ref v) = ev.visual
            && matches!(
                v,
                VisualPayload::Blueprint(_) | VisualPayload::Map(_) | VisualPayload::Bom(_)
            )
        {
            self.stage_2d = Some(v.clone());
        }
        self.telemetry.apply_event(&ev);
    }

    pub fn ingest_telemetry(&mut self, telemetry: LiveTelemetryState) {
        self.telemetry.merge_preserving_valid(telemetry);
    }

    /// Populate rich realistic Factorio AI livestream telemetry for `?demo=1` preview.
    pub fn seed_demo(&mut self) {
        self.telemetry.game_version = Some("2.1.28".into());
        self.telemetry.play_time = Some("1h25m".into());
        self.telemetry.power_history_mw =
            [4.1, 4.4, 4.8, 5.2, 5.6, 5.9, 6.4, 6.8, 7.1, 7.56].into();
        self.telemetry.active_ratio_history_pct =
            [18.0, 21.0, 24.0, 23.0, 26.5, 29.0, 30.2, 31.4].into();
        self.telemetry.recent_latencies_ms =
            [58, 64, 52, 74, 49, 138, 62, 54, 48, 86, 51, 44].into();

        let demo_events = vec![
            StreamEvent {
                id: 1,
                timestamp: "20:17:42".into(),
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
            },
            StreamEvent {
                id: 2,
                timestamp: "20:17:48".into(),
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
                    queue: vec![
                        "research-speed-4".into(),
                        "inserter-capacity-bonus-3".into(),
                    ],
                    active_labs: Some(12),
                    total_labs: Some(12),
                    alert: None,
                })),
                blueprint_string: None,
                metrics: vec![],
                telemetry: None,
            },
            StreamEvent {
                id: 3,
                timestamp: "20:17:52".into(),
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
            },
            StreamEvent {
                id: 4,
                timestamp: "20:17:58".into(),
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
                        ProductionRow {
                            name: "iron-plate".into(),
                            produced_per_min: 663.0,
                            consumed_per_min: 361.0,
                            net_per_min: 302.0,
                        },
                        ProductionRow {
                            name: "copper-cable".into(),
                            produced_per_min: 592.0,
                            consumed_per_min: 599.0,
                            net_per_min: -7.0,
                        },
                        ProductionRow {
                            name: "copper-plate".into(),
                            produced_per_min: 149.0,
                            consumed_per_min: 303.0,
                            net_per_min: -154.0,
                        },
                        ProductionRow {
                            name: "electronic-circuit".into(),
                            produced_per_min: 153.0,
                            consumed_per_min: 161.0,
                            net_per_min: -8.0,
                        },
                        ProductionRow {
                            name: "coal".into(),
                            produced_per_min: 161.0,
                            consumed_per_min: 192.0,
                            net_per_min: -31.0,
                        },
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
            },
            StreamEvent {
                id: 5,
                timestamp: "20:18:02".into(),
                phase: StreamPhase::Finished,
                source: "stdio".into(),
                tool: "code_mode".into(),
                category: "主控规划".into(),
                narration: "计算 24 钢炉铜板熔炼线配比".into(),
                duration_ms: 62,
                visual_kind: None,
                visual_text: None,
                visual: None,
                blueprint_string: None,
                metrics: vec![],
                telemetry: None,
            },
            StreamEvent {
                id: 6,
                timestamp: "20:18:04".into(),
                phase: StreamPhase::Finished,
                source: "stdio".into(),
                tool: "ai_build_blueprint".into(),
                category: "建造产线".into(),
                narration: "批量铺设 18 座钢炉与机械臂".into(),
                duration_ms: 215,
                visual_kind: None,
                visual_text: None,
                visual: None,
                blueprint_string: None,
                metrics: vec![],
                telemetry: None,
            },
            StreamEvent {
                id: 7,
                timestamp: "20:18:06".into(),
                phase: StreamPhase::Finished,
                source: "stdio".into(),
                tool: "ai_clear_area".into(),
                category: "防御清障".into(),
                narration: "清除北侧林带与零散巨石".into(),
                duration_ms: 118,
                visual_kind: None,
                visual_text: None,
                visual: None,
                blueprint_string: None,
                metrics: vec![],
                telemetry: None,
            },
            StreamEvent {
                id: 8,
                timestamp: "20:18:08".into(),
                phase: StreamPhase::Finished,
                source: "stdio".into(),
                tool: "ai_research".into(),
                category: "科研蓝图".into(),
                narration: "战术雷达扫描完成（战争迷雾）".into(),
                duration_ms: 74,
                visual_kind: Some("map".into()),
                visual_text: None,
                visual: Some(VisualPayload::Map(MapVisual {
                    surface: "nauvis".into(),
                    origin_x: -12,
                    origin_y: -38,
                    width: 24,
                    height: 14,
                    rows: vec![
                        "~~~~....IIII....TTTTTT..".into(),
                        "~~~.....IIII.....TTTT...".into(),
                        "~~......====......TT....".into(),
                        "~..CCCC.====..PPPP......".into(),
                        "...CCCC.====..PPPP..B...".into(),
                        "........====............".into(),
                        "....FFFFFFFFFFFF........".into(),
                        "....FF==@===FFFF..MMMM..".into(),
                        "....FFFFFFFFFFFF..MMMM..".into(),
                        "........====............".into(),
                        "..KKK...====....AAA.....".into(),
                        "..KKK...====....AAA.....".into(),
                        "........====.......EEE..".into(),
                        ".......TTTTT.......EEE..".into(),
                    ],
                    legend: vec![
                        ("@".into(), "AI 工程师".into()),
                        ("F".into(), "熔炼/厂房".into()),
                        ("=".into(), "主干传送带".into()),
                        ("I".into(), "铁矿".into()),
                        ("C".into(), "铜矿".into()),
                        ("K".into(), "煤矿".into()),
                        ("B".into(), "虫巢警戒".into()),
                    ],
                })),
                blueprint_string: None,
                metrics: vec![],
                telemetry: None,
            },
            StreamEvent {
                id: 9,
                timestamp: "20:18:10".into(),
                phase: StreamPhase::Started,
                source: "stdio".into(),
                tool: "ai_flush_belt".into(),
                category: "物流电网".into(),
                narration: "正在铺设铜板熔炼线煤带...".into(),
                duration_ms: 0,
                visual_kind: None,
                visual_text: None,
                visual: None,
                blueprint_string: None,
                metrics: vec![],
                telemetry: None,
            },
        ];

        for ev in demo_events {
            self.ingest_event(ev);
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod web_entry {
    use super::*;
    use crate::fx_compositor::DeckCompositor;
    use rune::{App, AppHandle, AppSpec, Cx, El, WindowOptions};
    use wasm_bindgen::JsCast;
    use wasm_bindgen::prelude::*;

    /// Compact SIL OFL Noto Sans SC Medium subset (~540 KB, 4000+ glyphs covering GB2312 L1 +
    /// Factorio terminology + UI symbols) so Chinese text renders sharply with zero tofu boxes.
    const CJK_FONT_SUBSET: &[u8] = include_bytes!("../assets/noto-sans-sc-subset.ttf");
    const WEB_FONTS: &[&[u8]] = &[CJK_FONT_SUBSET];

    fn web_view(s: &WebDeckState, _cx: &mut Cx<WebDeckState>) -> El {
        let k = theme::kit(true);
        let deck = DeckView {
            telemetry: &s.telemetry,
            stage_2d: s.stage_2d.as_ref(),
            transparent_overlay: s.transparent_overlay,
            fallback_game_version: Some("2.1"),
            fallback_play_time: None,
            fallback_latency_ms: None,
        };
        stream_view::view_with_layout(&deck, k, s.layout)
    }

    fn hide_boot_splash() {
        if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
            if let Some(el) = doc.get_element_by_id("boot-splash") {
                if let Ok(html_el) = el.dyn_into::<web_sys::HtmlElement>() {
                    let _ = html_el.style().set_property("display", "none");
                }
            }
        }
    }

    fn parse_query() -> (bool, bool, bool, Option<String>, DeckLayout) {
        let search = web_sys::window()
            .and_then(|w| w.location().search().ok())
            .unwrap_or_default();
        let params = web_sys::UrlSearchParams::new_with_str(&search).ok();
        let get = |k: &str| params.as_ref().and_then(|p| p.get(k));

        let bg = get("bg").unwrap_or_default();
        let transparent = bg != "solid" && bg != "opaque" && bg != "studio";
        let demo = matches!(get("demo").as_deref(), Some("1" | "true" | "yes"));
        let filter = !matches!(get("filter").as_deref(), Some("0" | "false" | "no"));
        let canvas = get("canvas").filter(|s| !s.is_empty());
        let layout = match get("layout").as_deref() {
            Some("stage" | "full" | "studio") => DeckLayout::Stage,
            Some("dock" | "bar" | "bottom") => DeckLayout::Dock,
            Some("overlay" | "hud" | "live") => DeckLayout::Overlay,
            _ => {
                if transparent {
                    DeckLayout::Overlay
                } else {
                    DeckLayout::Stage
                }
            }
        };
        (transparent, demo, filter, canvas, layout)
    }

    fn connect_sse(url: &str, handle: AppHandle<WebDeckState>) {
        let Ok(es) = web_sys::EventSource::new(url) else {
            web_sys::console::warn_1(&JsValue::from_str(&format!(
                "[factorio-mcp-obs-web] failed to open EventSource at {url}"
            )));
            return;
        };

        // 1. "init" snapshot event
        {
            let h = handle.clone();
            let cb = Closure::<dyn FnMut(web_sys::MessageEvent)>::wrap(Box::new(
                move |e: web_sys::MessageEvent| {
                    if let Some(txt) = e.data().as_string() {
                        if let Ok(wire) = serde_json::from_str::<ObsInitWire>(&txt) {
                            h.update(move |s, _| {
                                s.ingest_init(wire);
                            });
                        }
                    }
                },
            ));
            let _ = es.add_event_listener_with_callback("init", cb.as_ref().unchecked_ref());
            cb.forget();
        }

        // 2. "activity" live MCP tool execution event
        {
            let h = handle.clone();
            let cb = Closure::<dyn FnMut(web_sys::MessageEvent)>::wrap(Box::new(
                move |e: web_sys::MessageEvent| {
                    if let Some(txt) = e.data().as_string() {
                        if let Ok(ev) = serde_json::from_str::<StreamEvent>(&txt) {
                            h.update(move |s, _| {
                                s.ingest_event(ev);
                            });
                        }
                    }
                },
            ));
            let _ = es.add_event_listener_with_callback("activity", cb.as_ref().unchecked_ref());
            cb.forget();
        }

        // 3. "telemetry" periodic full telemetry snapshot
        {
            let h = handle.clone();
            let cb = Closure::<dyn FnMut(web_sys::MessageEvent)>::wrap(Box::new(
                move |e: web_sys::MessageEvent| {
                    if let Some(txt) = e.data().as_string() {
                        if let Ok(t) = serde_json::from_str::<LiveTelemetryState>(&txt) {
                            h.update(move |s, _| {
                                s.ingest_telemetry(t);
                            });
                        }
                    }
                },
            ));
            let _ = es.add_event_listener_with_callback("telemetry", cb.as_ref().unchecked_ref());
            cb.forget();
        }

        // Keep EventSource alive for the lifetime of the browser page.
        std::mem::forget(es);
    }

    #[wasm_bindgen(start)]
    pub fn start() {
        let (transparent, demo, filter, canvas_id, layout) = parse_query();

        let mut spec = AppSpec::new(
            "Factorio AI Command Deck · Rune Web",
            (1920.0, 1080.0),
            || WebDeckState::new(true, DeckLayout::Overlay),
            web_view,
        );
        spec.fonts = WEB_FONTS;
        spec.families = ("Inter", "IBM Plex Mono");
        spec.setup = Some(|_, _| {
            hide_boot_splash();
        });

        let mut app = App::new(spec)
            .init(move || {
                let mut st = WebDeckState::new(transparent, layout);
                if demo {
                    st.seed_demo();
                }
                st
            })
            .window_options(WindowOptions {
                transparent,
                ..WindowOptions::default()
            })
            .compositor(
                DeckCompositor::new(|_| true).with_transparent(|s: &WebDeckState| s.transparent_overlay),
            );

        if let Some(id) = canvas_id {
            app = app.canvas_id(id).full_viewport();
        }

        let handle = app.handle();
        if !demo {
            let sse_url = format!("/obs/events?filter={}", if filter { 1 } else { 0 });
            connect_sse(&sse_url, handle);
        }

        app.run();
    }
}
