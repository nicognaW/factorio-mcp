//! Built-in auto-reconnecting OBS Browser Source HTTP + SSE overlay server.
//!
//! Reads `live-events.jsonl` in-process via `StreamFeedTailer` (ZERO extra RCON load)
//! and serves a Cyber-Industrial Factorio Command Deck:
//! - `GET /obs`        — Full Livestream Command Deck (Telemetry Gauges + 2D CAD/Radar/Charts + Action Stream)
//! - `GET /obs/widget` — Transparent OBS Compact Overlay (`?mode=hud|card|ticker&pos=bl|br|tl|tr&lang=zh|en&filter=1`)
//! - `GET /obs/events` — Auto-reconnecting Server-Sent Events stream (`retry: 800`, 10s heartbeat, `?filter=1`)
//! - `GET /obs/state`  — JSON state snapshot (version, current event, visual, recent history, kpis, telemetry)
//! - `GET /healthz`    — Liveness probe

use std::collections::{HashMap, VecDeque};
use std::convert::Infallible;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, RwLock};
use std::task::{Context, Poll};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;

mod obs_rune_assets {
    include!(concat!(env!("OUT_DIR"), "/obs_rune_assets.rs"));
}
use futures_core::Stream;
use serde::Serialize;
use serde_json::json;
use tokio::sync::{broadcast, mpsc, oneshot};

use crate::error::{Error, Result};
use crate::stream_feed::{
    LiveTelemetryState, StreamEvent, StreamFeedTailer, StreamPhase, VisualPayload,
    is_polling_noise, live_events_path, read_recent_events,
};

const MAX_HISTORY: usize = 80;
const MAX_HYDRATE_EVENTS: usize = 400;

#[derive(Debug, Clone, Default, Serialize)]
pub struct ObsKpis {
    pub total_events: u64,
    pub total_calls: u64,
    pub failed_calls: u64,
    pub last_tool: Option<String>,
    pub last_timestamp: Option<String>,
    pub last_duration_ms: Option<u64>,
    pub machines_working: Option<i64>,
    pub machines_total: Option<i64>,
    pub machines_stalled: Option<i64>,
    pub damaged_count: Option<i64>,
    pub power_warnings: Option<usize>,
    pub game_version: Option<String>,
    pub play_time: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ObsStateSnapshot {
    pub version: String,
    pub filter_noise_default: bool,
    pub current: Option<StreamEvent>,
    pub visual: Option<VisualPayload>,
    pub visual_kind: Option<String>,
    pub stage_2d: Option<VisualPayload>,
    pub recent: Vec<StreamEvent>,
    pub kpis: ObsKpis,
    pub telemetry: LiveTelemetryState,
}

struct ObsHub {
    filter_noise_default: bool,
    cache_path: PathBuf,
    last_saved_at: RwLock<std::time::Instant>,
    state: RwLock<ObsInner>,
    tx: broadcast::Sender<StreamEvent>,
}

#[derive(Default)]
struct ObsInner {
    current: Option<StreamEvent>,
    visual: Option<VisualPayload>,
    visual_kind: Option<String>,
    stage_2d: Option<VisualPayload>,
    recent: VecDeque<StreamEvent>,
    telemetry: LiveTelemetryState,
    last_event_id: u64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct PersistedObsTelemetry {
    #[serde(default)]
    last_event_id: u64,
    telemetry: LiveTelemetryState,
}

impl ObsHub {
    fn telemetry_cache_path(feed_path: &std::path::Path) -> PathBuf {
        feed_path
            .parent()
            .map(|p| p.join("obs-last-telemetry.json"))
            .unwrap_or_else(|| PathBuf::from("obs-last-telemetry.json"))
    }

    fn new(feed_path: PathBuf, filter_noise_default: bool) -> Arc<Self> {
        let (tx, _) = broadcast::channel(256);
        let cache_path = Self::telemetry_cache_path(&feed_path);
        let mut inner = ObsInner::default();
        // Hydrate last persisted telemetry baseline before replaying live-events.jsonl so an MCP
        // hot-upgrade/restart with a freshly rotated/truncated feed NEVER zeroes out the OBS HUD,
        // while tracking `last_event_id` so already-counted events are NEVER double-counted on restart!
        let mut hydrated_last_id: u64 = 0;
        if let Ok(raw) = std::fs::read_to_string(&cache_path) {
            if let Ok(saved) = serde_json::from_str::<PersistedObsTelemetry>(&raw) {
                inner.telemetry = saved.telemetry;
                hydrated_last_id = saved.last_event_id;
                inner.last_event_id = saved.last_event_id;
            } else if let Ok(saved_legacy) = serde_json::from_str::<LiveTelemetryState>(&raw) {
                inner.telemetry = saved_legacy;
            }
        }
        for ev in read_recent_events(&feed_path, MAX_HYDRATE_EVENTS) {
            if hydrated_last_id > 0 && ev.id <= hydrated_last_id {
                inner.ingest_visual_only(ev);
            } else {
                inner.ingest(ev);
            }
        }
        Arc::new(Self {
            filter_noise_default,
            cache_path,
            last_saved_at: RwLock::new(std::time::Instant::now() - Duration::from_secs(10)),
            state: RwLock::new(inner),
            tx,
        })
    }

    fn ingest(&self, ev: StreamEvent) {
        let mut maybe_persist: Option<PersistedObsTelemetry> = None;
        if let Ok(mut g) = self.state.write() {
            g.ingest(ev.clone());
            let should_save = self
                .last_saved_at
                .read()
                .map(|t| t.elapsed() >= Duration::from_secs(5))
                .unwrap_or(false);
            if should_save
                && (g.telemetry.machines_total.is_some()
                    || g.telemetry.power_mw.is_some()
                    || !g.telemetry.top_production.is_empty())
            {
                maybe_persist = Some(PersistedObsTelemetry {
                    last_event_id: g.last_event_id,
                    telemetry: g.telemetry.clone(),
                });
            }
        }
        if let Some(snap) = maybe_persist {
            if let Ok(mut t) = self.last_saved_at.write() {
                *t = std::time::Instant::now();
            }
            if let Ok(bytes) = serde_json::to_vec(&snap) {
                let tmp = self.cache_path.with_extension("json.tmp");
                if std::fs::write(&tmp, &bytes).is_ok() {
                    let _ = std::fs::rename(&tmp, &self.cache_path);
                }
            }
        }
        let _ = self.tx.send(ev);
    }

    fn snapshot(&self, filter_noise: bool) -> ObsStateSnapshot {
        let g = self.state.read().expect("obs state lock");
        let recent: Vec<StreamEvent> = g
            .recent
            .iter()
            .filter(|ev| !filter_noise || !is_polling_noise(&ev.tool))
            .cloned()
            .collect();
        let current = match &g.current {
            Some(ev) if !filter_noise || !is_polling_noise(&ev.tool) => Some(ev.clone()),
            _ => recent.first().cloned(),
        };
        let t = &g.telemetry;
        let kpis = ObsKpis {
            total_events: t.total_events,
            total_calls: t.total_calls,
            failed_calls: t.failed_calls,
            last_tool: t.last_tool.clone(),
            last_timestamp: t.last_timestamp.clone(),
            last_duration_ms: t.last_duration_ms,
            machines_working: t.machines_working,
            machines_total: t.machines_total,
            machines_stalled: t.machines_stalled,
            damaged_count: t.damaged,
            power_warnings: Some(t.power_warnings),
            game_version: t.game_version.clone(),
            play_time: t.play_time.clone(),
        };
        ObsStateSnapshot {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            filter_noise_default: self.filter_noise_default,
            current,
            visual: g.visual.clone(),
            visual_kind: g.visual_kind.clone(),
            stage_2d: g.stage_2d.clone(),
            recent,
            kpis,
            telemetry: t.clone(),
        }
    }
}

impl ObsInner {
    fn ingest_visual_only(&mut self, ev: StreamEvent) {
        if ev.id > self.last_event_id {
            self.last_event_id = ev.id;
        }
        if let Some(ref vis) = ev.visual {
            if matches!(
                vis,
                VisualPayload::Blueprint(_)
                    | VisualPayload::Map(_)
                    | VisualPayload::Bom(_)
                    | VisualPayload::Helmod(_)
            ) {
                self.stage_2d = Some(vis.clone());
            }
            let replace_visual = vis.is_stage_worthy()
                || (!is_polling_noise(&ev.tool) && self.visual.is_none())
                || self.visual.is_none();
            if replace_visual {
                self.visual = Some(vis.clone());
                self.visual_kind = ev.visual_kind.clone();
            }
        }
        if ev.phase != StreamPhase::Started {
            if self.recent.len() >= MAX_HISTORY {
                self.recent.pop_back();
            }
            self.recent.push_front(ev.clone());
        }
        self.current = Some(ev);
    }

    fn ingest(&mut self, ev: StreamEvent) {
        self.telemetry.apply_event(&ev);
        self.ingest_visual_only(ev);
    }
}

pub struct ObsServerHandle {
    pub addr: SocketAddr,
    shutdown: Option<oneshot::Sender<()>>,
}

impl ObsServerHandle {
    pub fn stage_url(&self) -> String {
        format!("http://{}/obs", self.addr)
    }

    pub fn widget_url(&self) -> String {
        format!("http://{}/obs/widget", self.addr)
    }

    pub fn stop(mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
    }
}

impl Drop for ObsServerHandle {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
    }
}

fn parse_query(uri: &Uri) -> HashMap<String, String> {
    let mut map = HashMap::new();
    if let Some(q) = uri.query() {
        for pair in q.split('&') {
            if pair.is_empty() {
                continue;
            }
            if let Some((k, v)) = pair.split_once('=') {
                map.insert(k.to_ascii_lowercase(), v.to_owned());
            } else {
                map.insert(pair.to_ascii_lowercase(), "1".into());
            }
        }
    }
    map
}

fn parse_bool_param(q: &HashMap<String, String>, key: &str, default: bool) -> bool {
    match q.get(key).map(|s| s.to_ascii_lowercase()) {
        Some(v) if matches!(v.as_str(), "1" | "true" | "yes" | "on") => true,
        Some(v) if matches!(v.as_str(), "0" | "false" | "no" | "off") => false,
        _ => default,
    }
}

struct MpscStringStream(mpsc::UnboundedReceiver<String>);

impl Stream for MpscStringStream {
    type Item = std::result::Result<String, Infallible>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        match self.0.poll_recv(cx) {
            Poll::Ready(Some(s)) => Poll::Ready(Some(Ok(s))),
            Poll::Ready(None) => Poll::Ready(None),
            Poll::Pending => Poll::Pending,
        }
    }
}

async fn handle_stage_html(State(hub): State<Arc<ObsHub>>, uri: Uri) -> Response {
    let q = parse_query(&uri);
    let engine = q.get("engine").map(String::as_str).unwrap_or("rune");
    let layout = q.get("layout").map(String::as_str);
    let default_mode = q.get("mode").map(String::as_str).unwrap_or_else(|| {
        if engine == "html" && matches!(layout, Some("overlay" | "hud" | "live" | "dock" | "bar" | "bottom")) {
            "ticker"
        } else {
            "stage"
        }
    });
    let pos = q.get("pos").map(String::as_str).unwrap_or("bl");
    let lang = q.get("lang").map(String::as_str).unwrap_or("zh");
    let bg = q
        .get("bg")
        .map(String::as_str)
        .unwrap_or(if parse_bool_param(&q, "solid", false) { "solid" } else { "transparent" });
    let opacity = q
        .get("opacity")
        .and_then(|s| s.parse::<f32>().ok())
        .map(|v| v.clamp(0.25, 0.98))
        .unwrap_or(0.68);
    let shader_mode = parse_shader_mode(&q, "auto");
    let filter = parse_bool_param(&q, "filter", hub.filter_noise_default);

    if obs_rune_assets::OBS_RUNE_AVAILABLE
        && default_mode == "stage"
        && engine != "html"
        && shader_mode != "off"
        && shader_mode != "2d"
    {
        return render_rune_stage_html(bg, filter);
    }

    render_html(default_mode, pos, lang, bg, opacity, shader_mode, filter)
}

async fn handle_rune_pkg(AxumPath(path): AxumPath<String>) -> Response {
    let clean = path.trim_start_matches('/');
    if let Some((mime, bytes)) = obs_rune_assets::get_obs_rune_asset(clean) {
        Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, mime)
            .header(header::CACHE_CONTROL, "no-cache")
            .body(Body::from(bytes))
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
    } else {
        StatusCode::NOT_FOUND.into_response()
    }
}

fn render_rune_stage_html(bg: &str, filter: bool) -> Response {
    let is_solid = matches!(bg, "solid" | "opaque" | "studio");
    let bg_css = if is_solid { "#070b13" } else { "transparent" };
    let color_scheme_meta = if is_solid {
        r#"<meta name="color-scheme" content="dark" />"#
    } else {
        ""
    };
    let splash_vis = if is_solid { "flex" } else { "none" };
    let html = format!(
        r##"<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width,initial-scale=1,maximum-scale=1,user-scalable=no,viewport-fit=cover" />
{color_scheme_meta}
<title>Factorio AI Command Deck · Rune WebGPU</title>
<style>
  html, body {{
    margin: 0;
    padding: 0;
    width: 100%;
    height: 100%;
    overflow: hidden;
    background: {bg_css};
    overscroll-behavior: none;
    touch-action: none;
    font-family: ui-sans-serif, system-ui, -apple-system, sans-serif;
  }}
  canvas {{
    background: transparent !important;
  }}
  #boot-splash {{
    position: fixed;
    inset: 0;
    z-index: 99;
    display: {splash_vis};
    align-items: center;
    justify-content: center;
    flex-direction: column;
    gap: 10px;
    color: #94a3b8;
    font-size: 13px;
    pointer-events: none;
    background: {bg_css};
  }}
  #boot-splash .title {{
    color: #fbbf24;
    font-weight: 800;
    letter-spacing: 0.08em;
    font-size: 14px;
  }}
</style>
</head>
<body>
<div id="boot-splash">
  <div class="title">FACTORIO AI COMMAND DECK · RUNE WEBGPU</div>
  <div id="boot-msg">正在启动 Rune GPU 渲染引擎（WebGPU / WebGL2）…</div>
</div>
<script type="module">
const FILTER_DEFAULT = {filter_js};
const IS_TRANSPARENT = {transparent_js};

// Enable true alpha=0 OBS Browser Source compositing on WebGPU canvases when bg=transparent.
if (IS_TRANSPARENT && typeof GPUCanvasContext !== 'undefined' && GPUCanvasContext.prototype && GPUCanvasContext.prototype.configure) {{
  const origConfigure = GPUCanvasContext.prototype.configure;
  GPUCanvasContext.prototype.configure = function(cfg) {{
    return origConfigure.call(this, Object.assign({{}}, cfg, {{ alphaMode: 'premultiplied' }}));
  }};
}}

let fellBack = false;
function fallbackToHtml(reason) {{
  if (fellBack) return;
  fellBack = true;
  const u = new URL(window.location.href);
  if (u.searchParams.get('fallback') === '0') {{
    const msg = document.getElementById('boot-msg');
    const sp = document.getElementById('boot-splash');
    if (sp) sp.style.display = 'flex';
    if (msg) msg.textContent = 'Rune WebGPU/WebGL2 启动失败: ' + String(reason);
    return;
  }}
  u.searchParams.set('engine', 'html');
  if (!u.searchParams.has('filter')) u.searchParams.set('filter', FILTER_DEFAULT ? '1' : '0');
  if (!u.searchParams.has('shader')) u.searchParams.set('shader', '2d');
  window.location.replace(u.toString());
}}

let booted = false;
const PANIC_OR_GPU_RE = /webgpu|webgl|adapter|surface|wgpu|canvas\.getContext|FxRenderer|add_format|panicked at|RuntimeError|unreachable/i;
const onBootFailure = (ev) => {{
  if (booted) return;
  const msg = String((ev && (ev.message || (ev.reason && ev.reason.message) || ev.reason)) || '');
  if (PANIC_OR_GPU_RE.test(msg)) {{
    fallbackToHtml(msg);
  }}
}};
window.addEventListener('error', onBootFailure);
window.addEventListener('unhandledrejection', onBootFailure);
// Catch console_error_panic_hook WASM panics during startup so OBS never sits on a blank screen.
const _origConsoleError = console.error.bind(console);
console.error = (...args) => {{
  _origConsoleError(...args);
  if (!booted) {{
    const msg = args.map((a) => String(a || '')).join(' ');
    if (PANIC_OR_GPU_RE.test(msg)) {{
      fallbackToHtml(msg);
    }}
  }}
}};

async function probeGraphics() {{
  let hasWebGpu = false;
  if (typeof navigator !== 'undefined' && navigator.gpu && typeof navigator.gpu.requestAdapter === 'function') {{
    try {{
      const adapter = await Promise.race([
        navigator.gpu.requestAdapter(),
        new Promise((res) => setTimeout(() => res(null), 1400)),
      ]);
      if (adapter) hasWebGpu = true;
    }} catch (_) {{}}
  }}
  let hasWebGl2 = false;
  try {{
    const c = document.createElement('canvas');
    const gl2 = c.getContext('webgl2');
    if (gl2) {{
      hasWebGl2 = true;
      try {{ gl2.getExtension('WEBGL_lose_context')?.loseContext(); }} catch (_) {{}}
    }}
  }} catch (_) {{}}
  return {{ hasWebGpu, hasWebGl2 }};
}}

// Prevent HTMLCanvasElement context-type lock when wgpu tries WebGPU first and falls back to WebGL2:
// 1. If our pre-probe found no usable WebGPU adapter, short-circuit getContext('webgpu') -> null
//    WITHOUT calling the native API so the <canvas> stays unlocked for getContext('webgl2').
// 2. If a canvas already attempted WebGPU and a subsequent getContext('webgl2') returns null,
//    transparently swap in a fresh <canvas> DOM node with identical attributes so WebGL2 can attach.
function installCanvasFallbackGuard(hasWebGpu) {{
  if (typeof HTMLCanvasElement === 'undefined' || !HTMLCanvasElement.prototype) return;
  const origGetContext = HTMLCanvasElement.prototype.getContext;
  const webgpuTouched = new WeakSet();
  HTMLCanvasElement.prototype.getContext = function(type, opts) {{
    if (type === 'webgpu') {{
      if (!hasWebGpu) return null;
      webgpuTouched.add(this);
      return origGetContext.call(this, type, opts);
    }}
    const ctx = origGetContext.call(this, type, opts);
    if (!ctx && (type === 'webgl2' || type === 'webgl') && webgpuTouched.has(this)) {{
      try {{
        const fresh = this.cloneNode(false);
        fresh.width = this.width;
        fresh.height = this.height;
        if (this.parentNode) {{
          this.parentNode.replaceChild(fresh, this);
        }}
        return origGetContext.call(fresh, type, opts);
      }} catch (_) {{}}
    }}
    return ctx;
  }};
}}

(async () => {{
  const {{ hasWebGpu, hasWebGl2 }} = await probeGraphics();
  if (!hasWebGpu && !hasWebGl2) {{
    fallbackToHtml('No usable WebGPU adapter or WebGL2 context (Linux/OBS CEF offscreen sandbox)');
    return;
  }}
  installCanvasFallbackGuard(hasWebGpu);
  try {{
    const mod = await import('/obs/pkg/app.js');
    await mod.default({{ module_or_path: '/obs/pkg/app_bg.wasm' }});
    // Keep failure listeners alive long enough to catch async wgpu adapter/frame-1 panics.
    setTimeout(() => {{
      const hasCanvas = !!document.querySelector('canvas');
      if (hasCanvas && !fellBack) {{
        booted = true;
      }} else if (!fellBack) {{
        fallbackToHtml('Rune canvas did not initialize within timeout');
      }}
    }}, 5000);
  }} catch (err) {{
    _origConsoleError('[factorio-mcp-obs-rune] init error:', err);
    fallbackToHtml(err);
  }}
}})();
</script>
</body>
</html>"##,
        bg_css = bg_css,
        color_scheme_meta = color_scheme_meta,
        splash_vis = splash_vis,
        filter_js = if filter { "true" } else { "false" },
        transparent_js = if is_solid { "false" } else { "true" },
    );

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from(html))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

fn parse_shader_mode(q: &HashMap<String, String>, default: &'static str) -> &'static str {
    match q.get("shader").map(|s| s.to_ascii_lowercase()) {
        Some(v) if matches!(v.as_str(), "0" | "false" | "no" | "off" | "none") => "off",
        Some(v) if matches!(v.as_str(), "2d" | "canvas" | "cpu" | "software" | "sw") => "2d",
        Some(v) if matches!(v.as_str(), "1" | "true" | "yes" | "on" | "auto" | "webgl" | "gpu") => "auto",
        _ => default,
    }
}

async fn handle_widget_html(State(hub): State<Arc<ObsHub>>, uri: Uri) -> Response {
    let q = parse_query(&uri);
    let mode = q.get("mode").map(String::as_str).unwrap_or("hud");
    let pos = q.get("pos").map(String::as_str).unwrap_or("bl");
    let lang = q.get("lang").map(String::as_str).unwrap_or("zh");
    let bg = q
        .get("bg")
        .map(String::as_str)
        .unwrap_or(if parse_bool_param(&q, "solid", false) { "solid" } else { "transparent" });
    let opacity = q
        .get("opacity")
        .and_then(|s| s.parse::<f32>().ok())
        .map(|v| v.clamp(0.25, 0.98))
        .unwrap_or(0.66);
    let shader_mode = parse_shader_mode(&q, "auto");
    let filter = parse_bool_param(&q, "filter", hub.filter_noise_default);
    render_html(mode, pos, lang, bg, opacity, shader_mode, filter)
}

async fn handle_state_json(State(hub): State<Arc<ObsHub>>, uri: Uri) -> Response {
    let q = parse_query(&uri);
    let filter = parse_bool_param(&q, "filter", hub.filter_noise_default);
    let snap = hub.snapshot(filter);
    let body = serde_json::to_string(&snap).unwrap_or_else(|_| "{}".into());
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from(body))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

async fn handle_healthz() -> Response {
    let body = json!({
        "ok": true,
        "service": "factorio-mcp-obs-overlay",
        "version": env!("CARGO_PKG_VERSION"),
        "rune_wasm": obs_rune_assets::OBS_RUNE_AVAILABLE,
    })
    .to_string();
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
        .body(Body::from(body))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

async fn handle_sse(State(hub): State<Arc<ObsHub>>, uri: Uri) -> Response {
    let q = parse_query(&uri);
    let filter_noise = parse_bool_param(&q, "filter", hub.filter_noise_default);
    let since_id: u64 = q
        .get("since")
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);

    let (tx, rx) = mpsc::unbounded_channel::<String>();
    let mut bcast = hub.tx.subscribe();
    let snap = hub.snapshot(filter_noise);

    tokio::spawn(async move {
        if tx.send("retry: 800\n\n".into()).is_err() {
            return;
        }
        if let Ok(init_json) = serde_json::to_string(&snap) {
            let msg = format!("event: init\ndata: {init_json}\n\n");
            if tx.send(msg).is_err() {
                return;
            }
        }
        if since_id > 0 {
            for ev in snap.recent.iter().rev() {
                if ev.id > since_id
                    && let Ok(j) = serde_json::to_string(ev)
                    && tx.send(format!("id: {}\nevent: activity\ndata: {j}\n\n", ev.id)).is_err()
                {
                    return;
                }
            }
        }

        let mut heartbeat = tokio::time::interval(Duration::from_secs(10));
        heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                _ = heartbeat.tick() => {
                    let hb = format!(
                        "event: heartbeat\ndata: {{\"version\":\"{}\"}}\n\n",
                        env!("CARGO_PKG_VERSION")
                    );
                    if tx.send(hb).is_err() {
                        break;
                    }
                }
                recv = bcast.recv() => {
                    match recv {
                        Ok(ev) => {
                            let is_noise = is_polling_noise(&ev.tool);
                            if filter_noise && is_noise {
                                // Still push lightweight telemetry update if the polling call updated gauges!
                                if ev.telemetry.is_some() {
                                    let t_snap = hub.snapshot(filter_noise).telemetry;
                                    if let Ok(tj) = serde_json::to_string(&t_snap)
                                        && tx.send(format!("event: telemetry\ndata: {tj}\n\n")).is_err()
                                    {
                                        break;
                                    }
                                }
                                continue;
                            }
                            if let Ok(j) = serde_json::to_string(&ev) {
                                let frame = format!("id: {}\nevent: activity\ndata: {j}\n\n", ev.id);
                                if tx.send(frame).is_err() {
                                    break;
                                }
                            }
                        }
                        Err(broadcast::error::RecvError::Lagged(_)) => {
                            let fresh = hub.snapshot(filter_noise);
                            if let Ok(j) = serde_json::to_string(&fresh)
                                && tx.send(format!("event: init\ndata: {j}\n\n")).is_err()
                            {
                                break;
                            }
                        }
                        Err(broadcast::error::RecvError::Closed) => break,
                    }
                }
            }
        }
    });

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, HeaderValue::from_static("text/event-stream; charset=utf-8"))
        .header(header::CACHE_CONTROL, HeaderValue::from_static("no-cache, no-transform"))
        .header(header::CONNECTION, HeaderValue::from_static("keep-alive"))
        .body(Body::from_stream(MpscStringStream(rx)))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

fn build_router(hub: Arc<ObsHub>) -> Router {
    Router::new()
        .route("/", get(handle_stage_html))
        .route("/obs", get(handle_stage_html))
        .route("/obs/pkg/{*path}", get(handle_rune_pkg))
        .route("/obs/widget", get(handle_widget_html))
        .route("/obs/events", get(handle_sse))
        .route("/obs/state", get(handle_state_json))
        .route("/healthz", get(handle_healthz))
        .with_state(hub)
}

/// Spawn the local OBS Browser Source HTTP/SSE server bound to `host:port` (typically `127.0.0.1:<port>`).
/// Tails `live-events.jsonl` in-process with zero extra RCON load.
pub async fn spawn_obs_server(
    host: &str,
    port: u16,
    feed_path: Option<PathBuf>,
    filter_noise_default: bool,
) -> Result<ObsServerHandle> {
    let path = feed_path.unwrap_or_else(live_events_path);
    let hub = ObsHub::new(path.clone(), filter_noise_default);
    let listener = tokio::net::TcpListener::bind((host, port))
        .await
        .map_err(|e| Error::Tool(format!("failed to bind OBS overlay on {host}:{port}: {e}")))?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, mut shutdown_rx) = oneshot::channel::<()>();

    let hub_tail = hub.clone();
    let tail_handle = tokio::spawn(async move {
        let mut tailer = StreamFeedTailer::new(path, true);
        let mut tick = tokio::time::interval(Duration::from_millis(160));
        loop {
            tick.tick().await;
            let events = tailer.poll();
            for ev in events {
                hub_tail.ingest(ev);
            }
        }
    });

    let router = build_router(hub);
    tokio::spawn(async move {
        let _ = axum::serve(listener, router)
            .with_graceful_shutdown(async move {
                let _ = (&mut shutdown_rx).await;
            })
            .await;
        tail_handle.abort();
    });

    Ok(ObsServerHandle {
        addr,
        shutdown: Some(shutdown_tx),
    })
}

fn sanitize_token(s: &str, allowed: &[&str], fallback: &str) -> String {
    let low = s.to_ascii_lowercase();
    if allowed.contains(&low.as_str()) {
        low
    } else {
        fallback.to_owned()
    }
}

fn render_html(
    mode: &str,
    pos: &str,
    lang: &str,
    bg: &str,
    opacity: f32,
    shader_mode: &str,
    filter_noise: bool,
) -> Response {
    let mode = sanitize_token(mode, &["stage", "hud", "card", "ticker"], "stage");
    let pos = sanitize_token(pos, &["bl", "br", "tl", "tr"], "bl");
    let lang = sanitize_token(lang, &["zh", "en"], "zh");
    let bg = sanitize_token(bg, &["transparent", "solid", "dark"], "transparent");
    let bg_cls = if bg == "transparent" { "bg-transparent" } else { "bg-solid" };
    let op_hi = opacity.clamp(0.25, 0.98);
    let op_lo = (op_hi + 0.06).min(0.98);
    let op_sub = (op_hi * 0.80).clamp(0.20, 0.92);
    let shader_enabled = shader_mode != "off";
    let html = OBS_HTML_TEMPLATE
        .replace("__MODE__", &mode)
        .replace("__POS__", &pos)
        .replace("__BG__", bg_cls)
        .replace("__LANG__", &lang)
        .replace("__OP_HI__", &format!("{op_hi:.2}"))
        .replace("__OP_LO__", &format!("{op_lo:.2}"))
        .replace("__OP_SUB__", &format!("{op_sub:.2}"))
        .replace("__SHADER__", if shader_enabled { "true" } else { "false" })
        .replace("__SHADER_MODE__", shader_mode)
        .replace("__FILTER__", if filter_noise { "true" } else { "false" })
        .replace("__VERSION__", env!("CARGO_PKG_VERSION"));
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from(html))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

const OBS_HTML_TEMPLATE: &str = r##"<!DOCTYPE html>
<html lang="zh-CN">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Factorio MCP · AI Command Deck (OBS Transparent Overlay)</title>
<style>
:root {
  --op-hi: __OP_HI__;
  --op-lo: __OP_LO__;
  --op-sub: __OP_SUB__;
  --amber: #fbbf24;
  --cyan: #22d3ee;
  --emerald: #10b981;
  --emerald-hi: #34d399;
  --violet: #a78bfa;
  --err: #ef4444;
  --err-hi: #f87171;
  --text: #f8fafc;
  --muted: #cbd5e1;
  --dim: #94a3b8;
  --mono: "JetBrains Mono", "SFMono-Regular", Menlo, Consolas, monospace;
  --sans: "Inter", "PingFang SC", "Noto Sans CJK SC", system-ui, -apple-system, sans-serif;
}
* { box-sizing: border-box; }
html, body {
  margin: 0; padding: 0; width: 100%; height: 100%;
  background: transparent; color: var(--text);
  font-family: var(--sans); overflow: hidden;
  -webkit-font-smoothing: antialiased;
  text-shadow: 0 1px 3px rgba(0, 0, 0, 0.85);
}
body.bg-solid {
  background: radial-gradient(circle at 14% 0%, #132238 0%, #090d16 55%, #060910 100%);
}
.wrap { width: 100%; height: 100%; display: flex; flex-direction: column; padding: 10px; gap: 8px; }
body.mode-hud .wrap, body.mode-card .wrap, body.mode-ticker .wrap {
  position: fixed; inset: 0; pointer-events: none; padding: 12px;
  justify-content: flex-end; align-items: flex-start;
}
body.pos-br .wrap { justify-content: flex-end; align-items: flex-end; }
body.pos-tl .wrap { justify-content: flex-start; align-items: flex-start; }
body.pos-tr .wrap { justify-content: flex-start; align-items: flex-end; }

.deck-shell {
  position: relative;
  background: transparent;
  pointer-events: auto;
  display: flex; flex-direction: column; gap: 8px;
}
body.bg-solid .deck-shell {
  background: linear-gradient(165deg, rgba(14, 21, 36, 0.94) 0%, rgba(8, 12, 21, 0.96) 100%);
  border: 1px solid rgba(56, 189, 248, 0.28);
  border-radius: 13px;
  padding: 8px;
  box-shadow: 0 14px 40px rgba(0, 0, 0, 0.58);
}
body.mode-hud .deck-shell { width: 476px; max-width: calc(100vw - 24px); gap: 6px; }
body.mode-card .deck-shell { width: 660px; max-width: calc(100vw - 24px); gap: 7px; }
body.mode-ticker .deck-shell { width: 920px; max-width: calc(100vw - 24px); gap: 6px; }
body.mode-stage .deck-shell { flex: 1; min-height: 0; }

/* Frosted glass surface shared by all floating OBS cards */
.glass {
  background: linear-gradient(160deg, rgba(13, 21, 37, var(--op-hi)), rgba(7, 11, 20, var(--op-lo)));
  backdrop-filter: blur(12px) saturate(1.25);
  -webkit-backdrop-filter: blur(12px) saturate(1.25);
  border: 1px solid rgba(56, 189, 248, 0.30);
  border-radius: 10px;
  box-shadow: 0 8px 26px rgba(0, 0, 0, 0.44), inset 0 1px 0 rgba(255, 255, 255, 0.09);
}

/* Header */
.hdr {
  display: flex; align-items: center; justify-content: space-between; gap: 10px;
  padding: 7px 12px;
  position: relative; overflow: hidden;
}
.hdr::before {
  content: ""; position: absolute; top: 0; left: 0; right: 0; height: 2px;
  background: linear-gradient(90deg, #f59e0b 0%, #22d3ee 45%, #10b981 78%, #a78bfa 100%);
}
.brand { display: flex; align-items: center; gap: 8px; font-weight: 800; font-size: 12.5px; letter-spacing: 0.5px; }
.beacon { position: relative; width: 10px; height: 10px; flex-shrink: 0; }
.beacon span { position: absolute; inset: 0; border-radius: 50%; background: var(--emerald-hi); box-shadow: 0 0 10px var(--emerald-hi); }
.beacon::after {
  content: ""; position: absolute; inset: -3px; border-radius: 50%;
  border: 1.5px solid var(--emerald-hi); opacity: 0;
  animation: radarRing 2.1s cubic-bezier(0.2, 0.8, 0.2, 1) infinite;
}
.beacon.reconnecting span { background: var(--amber); box-shadow: 0 0 10px var(--amber); }
.beacon.reconnecting::after { border-color: var(--amber); animation-duration: 1s; }
.beacon.stale span { background: var(--err); box-shadow: 0 0 10px var(--err); }
.beacon.stale::after { animation: none; }
@keyframes radarRing { 0% { transform: scale(0.7); opacity: 0.9; } 100% { transform: scale(2.1); opacity: 0; } }

.brand-txt { color: #fef3c7; text-shadow: 0 0 12px rgba(251, 191, 36, 0.45), 0 1px 3px rgba(0,0,0,0.9); }
.pill {
  font-family: var(--mono); font-size: 10px; font-weight: 700;
  padding: 2px 7px; border-radius: 5px; letter-spacing: 0.2px;
}
.pill-amber { background: rgba(245, 158, 11, 0.20); color: var(--amber); border: 1px solid rgba(245, 158, 11, 0.45); }
.pill-cyan { background: rgba(34, 211, 238, 0.18); color: #67e8f9; border: 1px solid rgba(34, 211, 238, 0.40); }
.pill-ok { background: rgba(16, 185, 129, 0.20); color: #6ee7b7; border: 1px solid rgba(16, 185, 129, 0.40); }
.hdr-right { display: flex; align-items: center; gap: 8px; font-size: 11px; color: var(--muted); font-family: var(--mono); font-weight: 700; }

/* 4-Card Live Command Deck */
.deck { display: grid; grid-template-columns: repeat(4, minmax(0, 1fr)); gap: 8px; }
body.mode-hud .deck { grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 6px; }
body.mode-ticker .deck { grid-template-columns: repeat(4, minmax(0, 1fr)); gap: 6px; }

.tcard {
  position: relative; overflow: hidden;
  padding: 8px 10px 7px; display: flex; flex-direction: column; gap: 4px;
  border-color: var(--card-border, rgba(56, 189, 248, 0.34));
}
.tcard::before { content: ""; position: absolute; top: 0; left: 0; right: 0; height: 2.5px; background: var(--card-accent, var(--cyan)); }
.tcard.alert-hot { border-color: rgba(239, 68, 68, 0.85); box-shadow: 0 0 18px rgba(239, 68, 68, 0.30); }
.tc-top { display: flex; align-items: center; justify-content: space-between; font-size: 10.5px; color: var(--muted); font-weight: 700; }
.tc-val-row { display: flex; align-items: center; justify-content: space-between; gap: 6px; }
.tc-val { font-family: var(--mono); font-size: 16.5px; font-weight: 800; color: #fff; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
body.mode-hud .tc-val, body.mode-ticker .tc-val { font-size: 13.5px; }
.tc-sub { font-size: 10px; color: var(--muted); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }

.bar-track { height: 6px; border-radius: 99px; background: rgba(15, 23, 42, 0.72); overflow: hidden; position: relative; border: 1px solid rgba(148, 163, 184, 0.22); }
.bar-fill { height: 100%; border-radius: 99px; transition: width 0.45s cubic-bezier(0.22, 1, 0.36, 1); }
.bar-shimmer {
  background: linear-gradient(90deg, #06b6d4 0%, #38bdf8 45%, #bae6fd 60%, #06b6d4 100%);
  background-size: 220% 100%; animation: shimmer 2.6s linear infinite;
}
@keyframes shimmer { 0% { background-position: 200% 0; } 100% { background-position: -20% 0; } }

.ring-wrap { width: 38px; height: 38px; flex-shrink: 0; }
.spark-svg { width: 100%; height: 24px; display: block; }

/* P0 Hazard Strip */
.alert-strip {
  padding: 6px 11px; border-radius: 9px;
  background: linear-gradient(90deg, rgba(127, 29, 29, 0.82), rgba(69, 10, 10, 0.78));
  backdrop-filter: blur(10px);
  border: 1px solid rgba(239, 68, 68, 0.88);
  display: none; align-items: center; gap: 8px; font-size: 11.5px; font-weight: 700; color: #fee2e2;
  animation: alertGlow 2s ease-in-out infinite;
}
.alert-strip.show { display: flex; }
@keyframes alertGlow { 0%,100% { box-shadow: 0 0 10px rgba(239,68,68,0.28); } 50% { box-shadow: 0 0 22px rgba(239,68,68,0.58); } }
.alert-tag { background: #ef4444; color: #fff; font-family: var(--mono); font-size: 9.5px; font-weight: 800; padding: 1.5px 6px; border-radius: 4px; flex-shrink: 0; }

/* Active High-Level Mission Spotlight */
.now-box {
  padding: 8px 12px; position: relative; overflow: hidden;
  border-color: rgba(56, 189, 248, 0.45); border-left: 3.5px solid var(--cyan);
  box-shadow: 0 0 20px rgba(34, 211, 238, 0.16), 0 8px 24px rgba(0, 0, 0, 0.42);
}
.now-box.running::after {
  content: ""; position: absolute; bottom: 0; left: 0; height: 2px; width: 45%;
  background: linear-gradient(90deg, transparent, var(--amber), var(--cyan), var(--violet), transparent);
  animation: runSweep 1.8s linear infinite;
}
@keyframes runSweep { 0% { transform: translateX(-100%); } 100% { transform: translateX(320%); } }
.now-meta { display: flex; align-items: center; gap: 7px; font-size: 10.5px; margin-bottom: 3px; }
.cat { background: rgba(34, 211, 238, 0.18); color: #7dd3fc; border: 1px solid rgba(56, 189, 248, 0.45); padding: 1px 7px; border-radius: 4px; font-weight: 700; }
.tool { font-family: var(--mono); color: var(--muted); }
.phase-ok { color: var(--emerald-hi); font-family: var(--mono); font-weight: 800; }
.phase-run { color: var(--amber); font-family: var(--mono); font-weight: 800; }
.phase-err { color: var(--err-hi); font-family: var(--mono); font-weight: 800; }
.narration { font-size: 14px; line-height: 1.35; font-weight: 800; color: #ffffff; }
.metrics { display: flex; flex-wrap: wrap; gap: 5px; margin-top: 4px; font-size: 10.5px; font-family: var(--mono); }
.mchip { background: rgba(7, 11, 20, var(--op-sub)); border: 1px solid rgba(148, 163, 184, 0.24); padding: 2px 7px; border-radius: 5px; color: #e2e8f0; }

/* 3-Column Floating Analytics Grid in Stage Mode */
.stage-grid { display: grid; grid-template-columns: 1.06fr 1.24fr 1fr; gap: 8px; flex: 1; min-height: 0; }
body.mode-hud .stage-grid { display: block; }
body.mode-card .stage-grid { display: flex; flex-direction: column; gap: 7px; }
body.mode-ticker .stage-grid { display: none; }

.col-stack { display: flex; flex-direction: column; gap: 8px; min-height: 0; }
body.mode-hud .analytics-col, body.mode-card .analytics-col { display: none; }
body.mode-hud .visual-col { display: none; }
body.mode-card .visual-col .prod-pane { display: none; }
body.mode-card .visual-col .stage-pane { height: 195px; flex: none; }

.pane { display: flex; flex-direction: column; min-height: 0; overflow: hidden; }
.pane-hdr {
  display: flex; align-items: center; justify-content: space-between;
  padding: 6px 10px; background: rgba(6, 10, 18, var(--op-sub));
  border-bottom: 1px solid rgba(56, 189, 248, 0.18);
  font-size: 11px; font-weight: 700; color: #f1f5f9;
}
.pane-hdr .dot { display: inline-block; width: 6.5px; height: 6.5px; border-radius: 50%; margin-right: 6px; }
.pane-hdr .sub { font-family: var(--mono); font-size: 9.5px; font-weight: 700; color: var(--cyan); }
.pane-body { flex: 1; padding: 8px 9px; display: flex; flex-direction: column; justify-content: center; overflow: hidden; min-height: 0; position: relative; }
.pane-body svg.stage-svg { width: 100%; height: 100%; max-height: 100%; display: block; }

.radar-pie-row { display: grid; grid-template-columns: 118px 1fr; gap: 8px; align-items: center; width: 100%; }
.pw-leg { display: flex; flex-direction: column; gap: 3px; font-size: 9.5px; }
.pw-leg-row { display: flex; align-items: center; gap: 5px; }
.pw-leg-sw { width: 6.5px; height: 6.5px; border-radius: 2px; flex-shrink: 0; }
.pw-leg-nm { color: #e2e8f0; flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.pw-leg-v { font-family: var(--mono); font-weight: 700; }

/* Dual-bar Production & Bottleneck Bars */
.prod-list { display: flex; flex-direction: column; gap: 4.5px; width: 100%; }
.prow {
  display: grid; grid-template-columns: 106px 1fr 74px 58px; align-items: center; gap: 7px;
  background: rgba(6, 10, 18, var(--op-sub)); border: 1px solid rgba(148, 163, 184, 0.16);
  border-left: 3px solid var(--emerald); border-radius: 6px; padding: 4px 7px;
}
.prow.deficit { border-left-color: var(--err); border-color: rgba(239, 68, 68, 0.38); }
.pname { font-size: 10.5px; font-weight: 700; color: #f1f5f9; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.pbars { display: flex; flex-direction: column; gap: 2.5px; }
.pbar-bg { height: 4.5px; background: rgba(30, 41, 59, 0.72); border-radius: 99px; overflow: hidden; }
.pbar-p { height: 100%; background: linear-gradient(90deg, #059669, #34d399); border-radius: 99px; }
.pbar-c { height: 100%; background: linear-gradient(90deg, #d97706, #fbbf24); border-radius: 99px; }
.prow.deficit .pbar-c { background: linear-gradient(90deg, #dc2626, #f87171); }
.prate { font-family: var(--mono); font-size: 9.5px; color: var(--muted); text-align: right; }
.pnet { font-family: var(--mono); font-size: 9.5px; font-weight: 800; text-align: center; padding: 1.5px 4px; border-radius: 4px; }
.pnet.pos { background: rgba(16, 185, 129, 0.22); color: #6ee7b7; }
.pnet.neg { background: rgba(239, 68, 68, 0.24); color: #fca5a5; }
.pnet.eq { background: rgba(148, 163, 184, 0.18); color: #cbd5e1; }

/* Controller Mission Board */
.feed-list { overflow-y: auto; flex: 1; padding: 7px 8px; display: flex; flex-direction: column; gap: 5px; }
body.mode-hud .feed-list { max-height: 155px; }
body.mode-card .feed-list { max-height: 145px; }
.feed-footer {
  padding: 6px 8px; border-top: 1px solid rgba(56, 189, 248, 0.16);
  background: rgba(6, 10, 18, var(--op-sub)); display: flex; flex-direction: column; gap: 5px;
}
body.mode-hud .feed-footer, body.mode-card .feed-footer { display: none; }
.ff-pills { display: flex; flex-wrap: wrap; gap: 4px; }
.ff-chip {
  font-family: var(--mono); font-size: 9.5px; font-weight: 700;
  padding: 2px 6px; border-radius: 4px;
  background: rgba(34, 211, 238, 0.16); color: #67e8f9; border: 1px solid rgba(34, 211, 238, 0.36);
}
.ff-chip.warn { background: rgba(239, 68, 68, 0.20); color: #fca5a5; border-color: rgba(239, 68, 68, 0.42); }
.arow {
  display: flex; flex-direction: column; gap: 2.5px;
  padding: 6px 8px; border-radius: 7px;
  background: rgba(7, 12, 22, var(--op-sub)); border: 1px solid rgba(148, 163, 184, 0.18);
  border-left: 3px solid var(--cat-col, var(--cyan));
  animation: slideIn 0.22s ease-out;
}
.arow.active-m { border-color: rgba(34, 211, 238, 0.55); }
@keyframes slideIn { from { opacity: 0; transform: translateY(-4px); } to { opacity: 1; transform: translateY(0); } }
.arow-top { display: flex; align-items: center; gap: 6px; font-size: 10px; }
.arow-cat { font-weight: 800; color: var(--cat-col, var(--cyan)); }
.arow-ts { font-family: var(--mono); color: var(--dim); }
.arow-ms { margin-left: auto; font-family: var(--mono); font-weight: 800; }
.arow-txt { font-size: 11.5px; font-weight: 700; color: #f8fafc; line-height: 1.32; }

.radar-sweep {
  position: absolute; inset: 0; pointer-events: none;
  background: linear-gradient(180deg, transparent 0%, rgba(34, 211, 238, 0.10) 50%, transparent 100%);
  height: 36%; animation: scanY 4s linear infinite;
}
@keyframes scanY { 0% { transform: translateY(-100%); } 100% { transform: translateY(320%); } }

/* Full-Viewport Transparent WebGL GLSL Shader Overlay (zero alpha outside card SDFs) */
#fx-webgl {
  position: fixed; inset: 0; width: 100vw; height: 100vh;
  pointer-events: none; z-index: 20; background: transparent;
}
.pill-fx {
  background: rgba(167, 139, 250, 0.18); color: #ddd6fe;
  border: 1px solid rgba(167, 139, 250, 0.44);
}

/* Full-Width 5-Lane Multi-Subsystem Execution Swimlane Timeline */
.swim-pane { flex: 0 0 116px; }
body.mode-hud .swim-pane, body.mode-card .swim-pane, body.mode-ticker .swim-pane { display: none; }
.swim-wrap { display: grid; grid-template-columns: 76px 1fr 28px; gap: 6px; width: 100%; height: 100%; align-items: stretch; }
.swim-labels, .swim-counts { display: flex; flex-direction: column; justify-content: space-between; padding: 2px 0; }
.swim-lbl { display: flex; align-items: center; gap: 5px; font-size: 9.5px; font-weight: 700; color: #e2e8f0; white-space: nowrap; }
.swim-lbl i { width: 6px; height: 6px; border-radius: 50%; flex-shrink: 0; }
.swim-cnt { font-family: var(--mono); font-size: 9.5px; font-weight: 800; text-align: right; }
.swim-svg { width: 100%; height: 100%; display: block; }
@keyframes capPulse { 0%, 100% { opacity: 0.95; } 50% { opacity: 0.45; } }
.cap-run { animation: capPulse 1.1s ease-in-out infinite; }
</style>
</head>
<body class="mode-__MODE__ pos-__POS__ __BG__">
<canvas id="fx-webgl" aria-hidden="true"></canvas>
<div class="wrap">
  <div class="deck-shell">
    <div class="hdr glass">
      <div class="brand">
        <span id="beacon" class="beacon reconnecting"><span></span></span>
        <span id="brand-title" class="brand-txt">FACTORIO AI COMMAND DECK</span>
        <span id="ver" class="pill pill-amber">v__VERSION__</span>
        <span id="fver" class="pill pill-cyan" style="display:none"></span>
        <span id="fx-badge" class="pill pill-fx" style="display:none">WEBGL SHADER</span>
      </div>
      <div class="hdr-right">
        <span id="hdr-stats">MCP 100.0%</span>
        <span id="conn-txt" class="pill pill-ok">LIVE</span>
      </div>
    </div>

    <div class="deck">
      <div id="card-power" class="tcard glass" style="--card-accent:#fbbf24;--card-border:rgba(251,191,36,0.48)">
        <div class="tc-top"><span id="lbl-power">⚡ 电网核心</span><span id="pw-sat" style="color:#34d399">--%</span></div>
        <div class="tc-val-row">
          <div style="min-width:0">
            <div id="pw-val" class="tc-val">-- MW</div>
            <div id="pw-sub" class="tc-sub">等待电网遥测...</div>
          </div>
          <svg id="pw-gauge" class="ring-wrap" style="width:46px;height:46px" viewBox="0 0 44 44">
            <circle cx="22" cy="22" r="16" fill="none" stroke="rgba(148,163,184,0.22)" stroke-width="4" stroke-dasharray="75.4 100.5" stroke-linecap="round" transform="rotate(135 22 22)"/>
            <circle id="pw-ring" cx="22" cy="22" r="16" fill="none" stroke="#fbbf24" stroke-width="4" stroke-linecap="round" stroke-dasharray="75.4 100.5" stroke-dashoffset="0" transform="rotate(135 22 22)"/>
            <text id="pw-gauge-txt" x="22" y="25" text-anchor="middle" fill="#fbbf24" font-family="monospace" font-size="9.5" font-weight="800">--%</text>
          </svg>
        </div>
      </div>

      <div id="card-research" class="tcard glass" style="--card-accent:#22d3ee;--card-border:rgba(34,211,238,0.48)">
        <div class="tc-top"><span id="lbl-research">🔬 科研引擎</span><span id="res-pct" style="color:#22d3ee">--%</span></div>
        <div class="tc-val-row">
          <div style="min-width:0;flex:1;display:flex;flex-direction:column;gap:3px">
            <div id="res-name" class="tc-val" style="font-size:13px;color:#e0f2fe">等待科研数据</div>
            <div class="bar-track"><div id="res-bar" class="bar-fill bar-shimmer" style="width:0%"></div></div>
            <div id="res-sub" class="tc-sub">科技树追踪中</div>
          </div>
          <svg id="res-gauge" class="ring-wrap" style="width:46px;height:46px" viewBox="0 0 44 44">
            <circle cx="22" cy="22" r="16" fill="none" stroke="rgba(148,163,184,0.22)" stroke-width="4" stroke-dasharray="75.4 100.5" stroke-linecap="round" transform="rotate(135 22 22)"/>
            <circle id="res-ring" cx="22" cy="22" r="16" fill="none" stroke="#22d3ee" stroke-width="4" stroke-linecap="round" stroke-dasharray="75.4 100.5" stroke-dashoffset="75.4" transform="rotate(135 22 22)"/>
            <text id="res-gauge-txt" x="22" y="25" text-anchor="middle" fill="#22d3ee" font-family="monospace" font-size="9.5" font-weight="800">--%</text>
          </svg>
        </div>
      </div>

      <div id="card-factory" class="tcard glass" style="--card-accent:#10b981;--card-border:rgba(16,185,129,0.42)">
        <div class="tc-top"><span id="lbl-factory">🏭 工厂运转</span><span id="fac-pct" style="color:#34d399">--%</span></div>
        <div class="tc-val-row">
          <div id="fac-val" class="tc-val">-- / --</div>
          <svg id="fac-donut" class="ring-wrap" viewBox="0 0 36 36">
            <circle cx="18" cy="18" r="13.5" fill="none" stroke="rgba(148,163,184,0.22)" stroke-width="4.2"/>
          </svg>
        </div>
        <div id="fac-sub" class="tc-sub">等待健康扫描...</div>
      </div>

      <div id="card-agent" class="tcard glass" style="--card-accent:#a78bfa;--card-border:rgba(167,139,250,0.42)">
        <div class="tc-top"><span id="lbl-agent">🤖 AI 工程师</span><span id="ag-state" style="color:#c4b5fd">在线</span></div>
        <div id="ag-pos" class="tc-val" style="font-size:14px;color:#f5f3ff">定位中</div>
        <svg id="spark-svg" class="spark-svg" viewBox="0 0 120 24" preserveAspectRatio="none"></svg>
        <div id="ag-sub" class="tc-sub">MCP 100.0% · 0 calls</div>
      </div>
    </div>

    <div id="alert-strip" class="alert-strip">
      <span class="alert-tag">P0 ALERT</span>
      <span id="alert-txt" style="overflow:hidden;text-overflow:ellipsis;white-space:nowrap;flex:1"></span>
    </div>

    <div id="now-box" class="now-box glass">
      <div class="now-meta">
        <span id="now-cat" class="cat">主控中枢</span>
        <span id="now-tool" class="tool"></span>
        <span id="now-phase" class="phase-ok"></span>
        <span id="now-ts" class="arow-ts" style="margin-left:auto"></span>
      </div>
      <div id="now-narration" class="narration">等待主控发布下一阶段战略任务...</div>
      <div id="now-metrics" class="metrics"></div>
      <div id="now-bar-wrap" class="bar-track" style="margin-top:5px;height:4.5px;display:none"><div id="now-bar" class="bar-fill" style="width:0%;background:linear-gradient(90deg,#06b6d4,#22d3ee,#fbbf24)"></div></div>
    </div>

    <div id="stage-grid" class="stage-grid">
      <div class="col-stack analytics-col">
        <div class="pane glass" style="flex:0 0 126px">
          <div class="pane-hdr"><span><i class="dot" style="background:#fbbf24"></i>实时发电 &amp; 运转趋势</span><span class="sub" style="color:#fbbf24">MW · ACTIVE %</span></div>
          <div class="pane-body" style="padding:6px 8px">
            <svg id="trend-svg" class="stage-svg" viewBox="0 0 320 74" preserveAspectRatio="none"></svg>
          </div>
        </div>
        <div class="pane glass" style="flex:0 0 162px">
          <div class="pane-hdr"><span><i class="dot" style="background:#22d3ee"></i>战力五维雷达 &amp; 耗电饼图</span><span class="sub">ANALYTICS</span></div>
          <div class="pane-body">
            <div class="radar-pie-row">
              <svg id="radar-svg" viewBox="0 0 120 120" style="width:116px;height:116px"></svg>
              <div style="display:flex;flex-direction:column;gap:5px;min-width:0">
                <div style="display:flex;align-items:center;gap:8px">
                  <svg id="pw-pie-svg" viewBox="0 0 64 64" style="width:54px;height:54px;flex-shrink:0"></svg>
                  <div id="pw-leg" class="pw-leg" style="flex:1;min-width:0"></div>
                </div>
              </div>
            </div>
          </div>
        </div>
        <div class="pane glass" style="flex:1">
          <div class="pane-hdr"><span><i class="dot" style="background:#f59e0b"></i>停机瓶颈 &amp; 物资缺口</span><span id="bn-sub" class="sub" style="color:#fbbf24">HEALTH</span></div>
          <div id="bn-body" class="pane-body"></div>
        </div>
      </div>

      <div class="col-stack visual-col">
        <div id="stage-pane" class="pane glass stage-pane" style="flex:0 0 186px">
          <div class="pane-hdr"><span><i class="dot" style="background:#38bdf8"></i><span id="vis-title">2D 蓝图工程图 / 战术小地图</span></span><span id="vis-sub" class="sub">2D STAGE</span></div>
          <div id="vis-canvas" class="pane-body">
            <span style="color:var(--muted);font-size:11.5px;text-align:center">等待蓝图 / 战术地图数据...</span>
          </div>
        </div>
        <div class="pane glass prod-pane" style="flex:1">
          <div class="pane-hdr"><span><i class="dot" style="background:#10b981"></i>核心物资实时产耗平衡 (1m)</span><span class="sub" style="color:#34d399">PROD / CONS</span></div>
          <div id="prod-canvas" class="pane-body">
            <span style="color:var(--muted);font-size:11.5px;text-align:center">等待产耗统计刷新...</span>
          </div>
        </div>
      </div>

      <div class="pane glass feed-pane">
        <div class="pane-hdr"><span><i class="dot" style="background:#a78bfa"></i><span id="feed-title">主控任务板 · 上层目标</span></span><span id="feed-count" class="sub" style="color:#c4b5fd">MISSIONS</span></div>
        <div id="feed-list" class="feed-list"></div>
        <div id="feed-footer" class="feed-footer"></div>
      </div>
    </div>

    <div id="swim-pane" class="pane glass swim-pane">
      <div class="pane-hdr">
        <span><i class="dot" style="background:#22d3ee"></i><span id="swim-title">AI 协同执行泳道图 · 5-LANE SWIMLANE</span></span>
        <span id="swim-sub" class="sub">TIMELINE</span>
      </div>
      <div class="pane-body" style="padding:5px 9px">
        <div class="swim-wrap">
          <div id="swim-labels" class="swim-labels"></div>
          <svg id="swim-svg" class="swim-svg" viewBox="0 0 760 80" preserveAspectRatio="none"></svg>
          <div id="swim-counts" class="swim-counts"></div>
        </div>
      </div>
    </div>
  </div>
</div>
<script>
(() => {
  const MODE = "__MODE__";
  const LANG = "__LANG__";
  const SHADER_ENABLED = __SHADER__;
  const SHADER_MODE = "__SHADER_MODE__";
  let filterNoise = __FILTER__;
  let activeTab = "overview";
  let es = null;
  let lastEventId = 0;
  let lastActivityMs = Date.now();
  let recent = [];
  let telemetry = {};
  let currentVisual = null;
  let stage2DVisual = null;

  const $ = (id) => document.getElementById(id);
  const esc = (s) => String(s ?? "").replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", "\"": "&quot;" }[c]));

  if (LANG === "en") {
    $("brand-title").textContent = "FACTORIO AI COMMAND";
    $("lbl-power").textContent = "⚡ POWER CORE";
    $("lbl-research").textContent = "🔬 RESEARCH LAB";
    $("lbl-factory").textContent = "🏭 FACTORY PULSE";
    $("lbl-agent").textContent = "🤖 AI ENGINEER";
    $("vis-title").textContent = "Live Analytics & 2D Stage";
    $("feed-title").textContent = "Controller Mission Board";
    if ($("swim-title")) $("swim-title").textContent = "AI Multi-Lane Execution Swimlane";
  }

  const SWIM_LANES = LANG === "en"
    ? [["Planner", "#a78bfa"], ["Build", "#38bdf8"], ["Research", "#22d3ee"], ["Power/Log", "#fbbf24"], ["Defense", "#10b981"]]
    : [["主控规划", "#a78bfa"], ["建造产线", "#38bdf8"], ["科研蓝图", "#22d3ee"], ["物流电网", "#fbbf24"], ["防御清障", "#10b981"]];

  function classifyLane(tool) {
    const t = String(tool || "");
    if (/clear_area|repair|maintenance|combat|shoot|obstacle|^audit_pollution$|^ai_equip$|^ai_use_item$|^alerts$/.test(t)) return 4;
    if (/research|^blueprint_|^plan_|^find_build_site$/.test(t)) return 2;
    if (/transfer|fetch|flush|^audit_|^power_networks$|^production_stats$|^factory_health|^factory_snapshot|^diagnose_|^trains$|^logistic_networks$/.test(t)) return 3;
    if (/^ai_place|^ai_build_blueprint$|^ai_configure$|^ai_rotate$|^ai_wire$|^ai_craft$|^ai_mine$|^helmod_|^ai_order_/.test(t)) return 1;
    return 0;
  }

  function renderSwimlane() {
    const lblEl = $("swim-labels"), svgEl = $("swim-svg"), cntEl = $("swim-counts");
    if (!lblEl || !svgEl || !cntEl) return;
    let spans = (telemetry && Array.isArray(telemetry.swimlanes) && telemetry.swimlanes.length)
      ? telemetry.swimlanes
      : (recent || []).slice(0, 24).reverse().map((ev) => ({
          id: ev.id,
          lane: classifyLane(ev.tool),
          label: ev.category || ev.tool,
          tool: ev.tool,
          started_at: ev.timestamp || "",
          duration_ms: ev.duration_ms || 40,
          status: ev.phase === "failed" ? "failed" : ev.phase === "started" ? "running" : "done",
        }));

    const counts = [0, 0, 0, 0, 0];
    let running = 0;
    for (const s of spans) {
      const li = Math.max(0, Math.min(4, s.lane || 0));
      counts[li]++;
      if (s.status === "running") running++;
    }
    lblEl.innerHTML = SWIM_LANES.map(([nm, col]) =>
      `<div class="swim-lbl"><i style="background:${col};box-shadow:0 0 6px ${col}"></i><span>${esc(nm)}</span></div>`
    ).join("");
    cntEl.innerHTML = SWIM_LANES.map(([, col], i) =>
      `<div class="swim-cnt" style="color:${counts[i] ? col : "#475569"}">${counts[i]}</div>`
    ).join("");
    if ($("swim-sub")) {
      $("swim-sub").textContent = running > 0
        ? `ACTIVE ${running} · ${spans.length} SPANS`
        : `${spans.length} SPANS · 5 LANES`;
    }

    const W = 760, H = 80, LH = H / 5;
    let out = "";
    for (let i = 0; i < 5; i++) {
      const y0 = i * LH;
      if (i % 2 === 1) out += `<rect x="0" y="${y0}" width="${W}" height="${LH}" fill="rgba(56,189,248,0.05)"/>`;
      if (i > 0) out += `<line x1="0" y1="${y0}" x2="${W}" y2="${y0}" stroke="rgba(148,163,184,0.16)" stroke-width="0.7"/>`;
    }
    for (let g = 1; g < 8; g++) {
      const gx = (W * g) / 8;
      out += `<line x1="${gx.toFixed(1)}" y1="1" x2="${gx.toFixed(1)}" y2="${H - 1}" stroke="rgba(148,163,184,0.13)" stroke-dasharray="2 3" stroke-width="0.7"/>`;
    }

    const list = spans.slice(-24);
    const n = list.length;
    if (n > 0) {
      const padL = 6, padR = 14, usable = W - padL - padR;
      const step = usable / Math.max(10, n);
      const laneEnd = [-1, -1, -1, -1, -1];
      for (let idx = 0; idx < n; idx++) {
        const sp = list[idx];
        const li = Math.max(0, Math.min(4, sp.lane || 0));
        const col = sp.status === "failed" ? "#ef4444" : SWIM_LANES[li][1];
        const rawX = padL + idx * step;
        const x = Math.max(rawX, laneEnd[li] + 3.0);
        const durScale = Math.max(0.72, Math.min(1.55, Math.log(Math.max(25, sp.duration_ms || 50)) / 5.4));
        const maxRoom = (W - padR) - x;
        if (maxRoom < 10) continue;
        // Look ahead to next span on the SAME lane so adjacent spans never collide!
        let nextSameX = W - padR;
        for (let j = idx + 1; j < n; j++) {
          if (Math.max(0, Math.min(4, list[j].lane || 0)) === li) {
            nextSameX = padL + j * step - 3.0;
            break;
          }
        }
        const bw = Math.min(Math.max(14, step * durScale), Math.max(14, nextSameX - x), Math.max(36, usable * 0.13), maxRoom);
        laneEnd[li] = x + bw;
        const y = li * LH + 2.6;
        const bh = LH - 5.2;
        const isRun = sp.status === "running";
        out += `<rect class="${isRun ? "cap-run" : ""}" x="${x.toFixed(1)}" y="${y.toFixed(1)}" width="${bw.toFixed(1)}" height="${bh.toFixed(1)}" rx="${(bh / 2).toFixed(1)}" fill="${col}" fill-opacity="${isRun ? "0.94" : "0.80"}" stroke="${isRun ? "#ffffff" : col}" stroke-width="${isRun ? "1.2" : "0.7"}"/>`;
        const maxChars = Math.floor((bw - 10) / 8.2);
        if (maxChars >= 2 && sp.label) {
          const shortLbl = String(sp.label).slice(0, Math.min(5, maxChars));
          out += `<text x="${(x + bw / 2).toFixed(1)}" y="${(y + bh * 0.73).toFixed(1)}" text-anchor="middle" fill="#040812" font-size="7.6" font-weight="800">${esc(shortLbl)}</text>`;
        }
      }
    }
    // Live glowing NOW playhead
    out += `<line x1="${W - 4}" y1="1" x2="${W - 4}" y2="${H - 1}" stroke="#22d3ee" stroke-opacity="0.32" stroke-width="5"/>`;
    out += `<line x1="${W - 4}" y1="1" x2="${W - 4}" y2="${H - 1}" stroke="#67e8f9" stroke-width="1.5"/>`;
    svgEl.innerHTML = out;
  }

  // Cinema-Grade Procedural FX Compositor:
  // Tier 1: WebGL1 GLSL transparent SDF shaders (when available & SHADER_MODE !== "2d")
  // Tier 2: Zero-GPU Canvas 2D Procedural Shader Engine (works 100% inside NixOS/Linux OBS CEF
  //         with ZERO WebGPU/WebGL, exact CSS-zoom alignment, and fast multi-pass additive bloom!)
  function startCanvas2DShaders(cvs) {
    const ctx = cvs.getContext("2d", { alpha: true });
    if (!ctx) { cvs.style.display = "none"; return; }
    if ($("fx-badge")) { $("fx-badge").textContent = "FX 2D"; $("fx-badge").style.display = "inline-block"; }

    const rr = (x, y, w, h, r) => {
      const rad = Math.max(0, Math.min(r, w * 0.5, h * 0.5));
      ctx.beginPath();
      if (ctx.roundRect) {
        ctx.roundRect(x, y, w, h, rad);
      } else {
        ctx.moveTo(x + rad, y);
        ctx.arcTo(x + w, y, x + w, y + h, rad);
        ctx.arcTo(x + w, y + h, x, y + h, rad);
        ctx.arcTo(x, y + h, x, y, rad);
        ctx.arcTo(x, y, x + w, y, rad);
        ctx.closePath();
      }
    };

    // Fast deterministic hash for organic crackling lightning without GC churn
    const h1 = (n) => {
      const x = Math.sin(n * 127.1 + 311.7) * 43758.5453;
      return x - Math.floor(x);
    };

    // Sample a point & outward normal along a rounded rectangle perimeter (u in [0, 1))
    const perimPoint = (b, u) => {
      const p = ((u % 1) + 1) % 1;
      const P = 2 * (b.width + b.height);
      let d = p * P;
      if (d < b.width) return [b.left + d, b.top, 0, -1];
      d -= b.width;
      if (d < b.height) return [b.right, b.top + d, 1, 0];
      d -= b.height;
      if (d < b.width) return [b.right - d, b.bottom, 0, 1];
      d -= b.width;
      return [b.left, b.bottom - d, -1, 0];
    };

    // Multi-pass additive glow stroke (10x faster than CPU shadowBlur, cleaner volumetric neon!)
    const glowStroke = (pathFn, mainStyle, coreStyle, passes, alphaScale) => {
      ctx.save();
      ctx.globalCompositeOperation = "lighter";
      ctx.lineJoin = "round";
      ctx.lineCap = "round";
      for (let i = 0; i < passes.length; i++) {
        const [lw, a] = passes[i];
        ctx.strokeStyle = mainStyle;
        ctx.globalAlpha = Math.min(1, a * alphaScale);
        ctx.lineWidth = lw;
        pathFn();
        ctx.stroke();
      }
      if (coreStyle) {
        ctx.strokeStyle = coreStyle;
        ctx.globalAlpha = Math.min(1, 0.88 * alphaScale);
        ctx.lineWidth = 1.05;
        pathFn();
        ctx.stroke();
      }
      ctx.restore();
    };

    // 1. Power Core: Multi-Strand Fractal Forked Lightning + Orbiting Surge Hotspot
    const drawElectricCard = (b, hot, t) => {
      const stepFrame = Math.floor(t * (hot ? 16 : 11));
      const spd = hot ? 0.55 : 0.30;
      const surgeU = (t * spd) % 1;
      const segs = 44;

      const buildStrand = (seedOff, amp, freq, phaseMul) => {
        const pts = [];
        for (let i = 0; i <= segs; i++) {
          const u = i / segs;
          const [bx, by, nx, ny] = perimPoint(b, u);
          const du = Math.min(Math.abs(u - surgeU), 1 - Math.abs(u - surgeU));
          const boost = 1 + Math.exp(-du * 12) * 1.45;
          const n1 = Math.sin(u * Math.PI * 2 * freq + t * (hot ? 11.5 : 6.4) * phaseMul + seedOff) * 0.55;
          const n2 = (h1(i * 1.7 + stepFrame * 3.1 + seedOff * 19.3) - 0.5) * 1.15;
          const disp = (n1 + n2) * amp * boost;
          pts.push([bx + nx * disp, by + ny * disp]);
        }
        return pts;
      };

      const pts1 = buildStrand(1.3, hot ? 4.4 : 3.0, 7, 1.0);
      const pts2 = buildStrand(4.7, hot ? 3.2 : 2.2, 11, -1.35);
      const tracePts = (pts) => () => {
        ctx.beginPath();
        for (let i = 0; i < pts.length; i++) {
          if (i === 0) ctx.moveTo(pts[i][0], pts[i][1]);
          else ctx.lineTo(pts[i][0], pts[i][1]);
        }
        ctx.closePath();
      };

      const mainCol = hot ? "#ef4444" : "#f59e0b";
      const coolCol = hot ? "#fb923c" : "#38bdf8";
      const coreCol = hot ? "#fef2f2" : "#fef9c3";

      // Soft rounded ambient base bloom around card
      glowStroke(() => rr(b.left, b.top, b.width, b.height, 10), mainCol, null, [[14, 0.06], [8, 0.13]], 1.0);
      // Secondary cool plasma strand
      glowStroke(tracePts(pts2), coolCol, null, [[6, 0.14], [2.4, 0.45]], 0.9);
      // Primary high-voltage jagged bolt + incandescent white core
      glowStroke(tracePts(pts1), mainCol, coreCol, [[9, 0.14], [4.5, 0.34], [2.2, 0.72]], 1.0);

      // Branching micro-forks crackling off perimeter
      ctx.save();
      ctx.globalCompositeOperation = "lighter";
      ctx.lineCap = "round";
      for (let f = 0; f < 3; f++) {
        const fu = (surgeU + f * 0.33 + h1(stepFrame + f * 7.3) * 0.08) % 1;
        const [sx, sy, nx, ny] = perimPoint(b, fu);
        const len = (hot ? 12 : 8.5) * (0.65 + 0.55 * h1(stepFrame * 2.1 + f * 13.7));
        const ang = Math.atan2(ny, nx) + (h1(stepFrame * 1.9 + f * 5.1) - 0.5) * 1.1;
        const mx = sx + Math.cos(ang) * len * 0.52 + (h1(stepFrame + f * 3.3) - 0.5) * 4;
        const my = sy + Math.sin(ang) * len * 0.52 + (h1(stepFrame + f * 8.9) - 0.5) * 4;
        const ex = sx + Math.cos(ang) * len;
        const ey = sy + Math.sin(ang) * len;
        ctx.strokeStyle = f === 1 ? coolCol : mainCol;
        ctx.globalAlpha = 0.55;
        ctx.lineWidth = 2.2;
        ctx.beginPath(); ctx.moveTo(sx, sy); ctx.lineTo(mx, my); ctx.lineTo(ex, ey); ctx.stroke();
        ctx.strokeStyle = "#ffffff";
        ctx.globalAlpha = 0.85;
        ctx.lineWidth = 0.9;
        ctx.stroke();
      }
      ctx.restore();
    };

    // 2. Active Mission Spotlight: Rotating Conic Tri-Color Volumetric Neon Aura + Orbiting Comets
    const drawMissionAura = (b, t) => {
      const cx = b.left + b.width * 0.5;
      const cy = b.top + b.height * 0.5;
      let style;
      if (ctx.createConicGradient) {
        const g = ctx.createConicGradient(t * 0.95, cx, cy);
        g.addColorStop(0.00, "#22d3ee");
        g.addColorStop(0.33, "#fbbf24");
        g.addColorStop(0.66, "#a78bfa");
        g.addColorStop(1.00, "#22d3ee");
        style = g;
      } else {
        const g = ctx.createLinearGradient(b.left, b.top, b.right, b.bottom);
        g.addColorStop(0, "#22d3ee"); g.addColorStop(0.5, "#fbbf24"); g.addColorStop(1, "#a78bfa");
        style = g;
      }
      const breathe = 0.84 + 0.16 * Math.sin(t * 2.2);
      glowStroke(
        () => rr(b.left, b.top, b.width, b.height, 10),
        style,
        "rgba(240,249,255,0.65)",
        [[18, 0.05], [12, 0.10], [7, 0.20], [3.4, 0.48], [1.7, 0.85]],
        breathe
      );

      // Two bright energy comets orbiting the mission border
      ctx.save();
      ctx.globalCompositeOperation = "lighter";
      for (let c = 0; c < 2; c++) {
        const cu = (t * 0.22 + c * 0.5) % 1;
        const [px, py] = perimPoint(b, cu);
        const rg = ctx.createRadialGradient(px, py, 0.5, px, py, 16);
        rg.addColorStop(0, "rgba(255,255,255,0.92)");
        rg.addColorStop(0.35, c === 0 ? "rgba(34,211,238,0.65)" : "rgba(251,191,36,0.65)");
        rg.addColorStop(1, "rgba(0,0,0,0)");
        ctx.fillStyle = rg;
        ctx.beginPath();
        ctx.arc(px, py, 16, 0, Math.PI * 2);
        ctx.fill();
      }
      ctx.restore();
    };

    // 3. Research Card: Clipped Diagonal Holographic Prism Shimmer + Cyan Rim Glow + Progress Tip Flare
    const drawResearchShimmer = (b, t, barBox) => {
      glowStroke(() => rr(b.left, b.top, b.width, b.height, 10), "#22d3ee", null, [[10, 0.05], [4.5, 0.14], [1.5, 0.42]], 0.85 + 0.15 * Math.sin(t * 1.9));
      const cycle = (t * 0.38) % 1.45;
      if (cycle <= 1.0) {
        ctx.save();
        rr(b.left + 1, b.top + 1, b.width - 2, b.height - 2, 9);
        ctx.clip();
        ctx.globalCompositeOperation = "lighter";
        const span = b.width + b.height * 0.8;
        const sx = b.left - b.height * 0.4 + cycle * span;
        const band = 46;
        const g = ctx.createLinearGradient(sx - band, b.top, sx + band, b.bottom);
        g.addColorStop(0.0, "rgba(34,211,238,0)");
        g.addColorStop(0.38, "rgba(34,211,238,0.12)");
        g.addColorStop(0.50, "rgba(224,242,254,0.26)");
        g.addColorStop(0.62, "rgba(167,139,250,0.12)");
        g.addColorStop(1.0, "rgba(34,211,238,0)");
        ctx.fillStyle = g;
        ctx.fillRect(b.left, b.top, b.width, b.height);
        ctx.restore();
      }
      if (barBox && barBox.width > 3) {
        const tx = barBox.right, ty = barBox.top + barBox.height * 0.5;
        ctx.save();
        ctx.globalCompositeOperation = "lighter";
        const rg = ctx.createRadialGradient(tx, ty, 0.5, tx, ty, 10);
        rg.addColorStop(0, "rgba(224,242,254,0.95)");
        rg.addColorStop(0.45, "rgba(34,211,238,0.55)");
        rg.addColorStop(1, "rgba(34,211,238,0)");
        ctx.fillStyle = rg;
        ctx.beginPath(); ctx.arc(tx, ty, 10, 0, Math.PI * 2); ctx.fill();
        ctx.restore();
      }
    };

    // 4. Subtle Cyber-Rim Accent + Illuminated Corner Brackets for Factory & Agent Cards
    const drawAccentCard = (b, colA, colB, t, hot) => {
      const col = hot ? "#ef4444" : colA;
      const pulse = 0.72 + 0.28 * Math.sin(t * (hot ? 4.2 : 1.7));
      const g = ctx.createLinearGradient(b.left, b.top, b.right, b.bottom);
      g.addColorStop(0, col); g.addColorStop(1, hot ? "#f97316" : colB);
      glowStroke(() => rr(b.left, b.top, b.width, b.height, 10), g, null, [[10, 0.045], [4.5, 0.13], [1.4, 0.40]], pulse);
      // Crisp corner energy ticks
      const L = 11;
      ctx.save();
      ctx.globalCompositeOperation = "lighter";
      ctx.strokeStyle = col;
      ctx.globalAlpha = 0.72 * pulse;
      ctx.lineWidth = 1.6;
      ctx.beginPath();
      ctx.moveTo(b.left + 1, b.top + L); ctx.lineTo(b.left + 1, b.top + 3); ctx.lineTo(b.left + L, b.top + 1);
      ctx.moveTo(b.right - L, b.bottom - 1); ctx.lineTo(b.right - 3, b.bottom - 1); ctx.lineTo(b.right - 1, b.bottom - L);
      ctx.stroke();
      ctx.restore();
    };

    // 5. P0 Alert Strip: Thick Breathing Crimson Neon Tube + Hazard Scan
    const drawAlertNeon = (b, t) => {
      const pulse = 0.70 + 0.30 * Math.sin(t * 4.8);
      glowStroke(
        () => rr(b.left, b.top, b.width, b.height, 9),
        "#ef4444",
        "#fecaca",
        [[18, 0.06], [11, 0.14], [6, 0.28], [2.8, 0.65]],
        pulse
      );
      const sx = b.left + ((t * 0.75) % 1) * b.width;
      ctx.save();
      rr(b.left, b.top, b.width, b.height, 9);
      ctx.clip();
      ctx.globalCompositeOperation = "lighter";
      const g = ctx.createLinearGradient(sx - 50, b.top, sx + 50, b.top);
      g.addColorStop(0, "rgba(239,68,68,0)");
      g.addColorStop(0.5, "rgba(254,202,202,0.22)");
      g.addColorStop(1, "rgba(239,68,68,0)");
      ctx.fillStyle = g;
      ctx.fillRect(b.left, b.top, b.width, b.height);
      ctx.restore();
    };

    const t0 = performance.now();
    let lastDraw = 0;
    function draw2d(now) {
      requestAnimationFrame(draw2d);
      if (now - lastDraw < 30) return; // Calm ~33fps software budget -> zero OBS dropped frames!
      lastDraw = now;

      const cr = cvs.getBoundingClientRect();
      if (cr.width < 4 || cr.height < 4) return;
      const dpr = Math.min(window.devicePixelRatio || 1, 1.5);
      const cw = Math.max(1, Math.floor(cr.width * dpr));
      const ch = Math.max(1, Math.floor(cr.height * dpr));
      if (cvs.width !== cw || cvs.height !== ch) { cvs.width = cw; cvs.height = ch; }
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.clearRect(0, 0, cr.width, cr.height);

      const t = (now - t0) * 0.001;
      const getR = (id) => {
        const el = $(id);
        if (!el) return null;
        const r = el.getBoundingClientRect();
        if (r.width < 4 || r.height < 4) return null;
        return {
          left: r.left - cr.left,
          top: r.top - cr.top,
          right: r.right - cr.left,
          bottom: r.bottom - cr.top,
          width: r.width,
          height: r.height,
        };
      };

      const pw = getR("card-power");
      if (pw) drawElectricCard(pw, $("card-power").classList.contains("alert-hot"), t);

      const res = getR("card-research");
      if (res) drawResearchShimmer(res, t, getR("res-bar"));

      const fac = getR("card-factory");
      if (fac) drawAccentCard(fac, "#10b981", "#22d3ee", t, $("card-factory").classList.contains("alert-hot"));

      const ag = getR("card-agent");
      if (ag) drawAccentCard(ag, "#a78bfa", "#38bdf8", t + 1.2, false);

      const al = ($("alert-strip") && $("alert-strip").classList.contains("show")) ? getR("alert-strip") : null;
      if (al) drawAlertNeon(al, t);

      const ms = getR("now-box");
      if (ms) drawMissionAura(ms, t);

      const st = getR("stage-pane");
      if (st) {
        glowStroke(() => rr(st.left, st.top, st.width, st.height, 10), "#38bdf8", null, [[12, 0.05], [5.5, 0.15], [1.6, 0.50]], 0.9);
        const sy = st.top + ((t * 0.24) % 1) * st.height;
        ctx.save();
        rr(st.left + 1, st.top + 1, st.width - 2, st.height - 2, 9);
        ctx.clip();
        ctx.globalCompositeOperation = "lighter";
        const sg = ctx.createLinearGradient(0, sy - 18, 0, sy + 18);
        sg.addColorStop(0, "rgba(34,211,238,0)");
        sg.addColorStop(0.5, "rgba(56,189,248,0.22)");
        sg.addColorStop(1, "rgba(34,211,238,0)");
        ctx.fillStyle = sg;
        ctx.fillRect(st.left, sy - 18, st.width, 36);
        ctx.restore();
      }

      const sw = getR("swim-pane");
      if (sw) {
        const g = ctx.createLinearGradient(sw.left, sw.top, sw.right, sw.top);
        const p = (t * 0.18) % 1;
        g.addColorStop(0, "#22d3ee"); g.addColorStop(Math.max(0.05, Math.min(0.95, p)), "#a78bfa"); g.addColorStop(1, "#38bdf8");
        glowStroke(() => rr(sw.left, sw.top, sw.width, sw.height, 10), g, null, [[12, 0.05], [5.5, 0.16], [1.8, 0.55]], 0.92);
      }

      const bc = getR("beacon");
      if (bc) {
        const cx = bc.left + bc.width * 0.5, cy = bc.top + bc.height * 0.5;
        ctx.save();
        ctx.globalCompositeOperation = "lighter";
        const rg = ctx.createRadialGradient(cx, cy, 1, cx, cy, 15);
        rg.addColorStop(0, "rgba(52,211,153,0.72)");
        rg.addColorStop(1, "rgba(16,185,129,0)");
        ctx.fillStyle = rg;
        ctx.beginPath(); ctx.arc(cx, cy, 15, 0, Math.PI * 2); ctx.fill();
        for (let k = 0; k < 2; k++) {
          const ph = (t * 0.46 + k * 0.5) % 1;
          const rad = 4.5 + ph * 17.5;
          ctx.strokeStyle = `rgba(110,231,183,${((1 - ph) * 0.85).toFixed(2)})`;
          ctx.lineWidth = 1.6;
          ctx.beginPath(); ctx.arc(cx, cy, rad, 0, Math.PI * 2); ctx.stroke();
        }
        ctx.restore();
      }
    }
    requestAnimationFrame(draw2d);
  }

  function initWebGLShaders() {
    const cvs = $("fx-webgl");
    if (!SHADER_ENABLED || !cvs) {
      if (cvs) cvs.style.display = "none";
      return;
    }
    if (SHADER_MODE === "2d") {
      startCanvas2DShaders(cvs);
      return;
    }
    let gl = null;
    try {
      gl = cvs.getContext("webgl", { alpha: true, premultipliedAlpha: true, antialias: false, depth: false, stencil: false });
    } catch (_) {
      gl = null;
    }
    if (!gl) {
      startCanvas2DShaders(cvs);
      return;
    }
    const VS = `attribute vec2 a_pos; void main(){ gl_Position = vec4(a_pos, 0.0, 1.0); }`;
    const FS = `
      precision mediump float;
      uniform vec2 u_res;
      uniform float u_time;
      uniform vec4 u_power;   // xy center, zw half-size (px)
      uniform float u_power_hot;
      uniform vec4 u_mission;
      uniform vec4 u_stage;
      uniform vec4 u_alert;
      uniform vec4 u_swim;
      uniform vec2 u_beacon;

      float hash(vec2 p){ return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453123); }
      float noise(vec2 p){
        vec2 i = floor(p), f = fract(p);
        vec2 u = f * f * (3.0 - 2.0 * f);
        return mix(mix(hash(i), hash(i + vec2(1.0, 0.0)), u.x),
                   mix(hash(i + vec2(0.0, 1.0)), hash(i + vec2(1.0, 1.0)), u.x), u.y);
      }
      float fbm(vec2 p){
        float v = 0.0, a = 0.52;
        for (int i = 0; i < 4; i++) { v += a * noise(p); p *= 2.12; a *= 0.5; }
        return v;
      }
      float sdRoundRect(vec2 p, vec2 c, vec2 b, float r){
        vec2 q = abs(p - c) - b + vec2(r);
        return min(max(q.x, q.y), 0.0) + length(max(q, 0.0)) - r;
      }

      void main(){
        vec2 p = vec2(gl_FragCoord.x, u_res.y - gl_FragCoord.y);
        vec3 col = vec3(0.0);
        float alpha = 0.0;

        // 1. Power Core: Multi-strand Fractal Forked Lightning + Volumetric Golden/Crimson Bloom
        if (u_power.z > 2.0) {
          float d = sdRoundRect(p, u_power.xy, u_power.zw, 10.0);
          float perim = (p.x - u_power.x) * 0.032 + (p.y - u_power.y) * 0.032;
          float ang = atan(p.y - u_power.y, p.x - u_power.x);
          float spd = u_power_hot > 0.5 ? 3.8 : 2.0;
          float b1 = (fbm(vec2(ang * 7.0 + u_time * spd, u_time * 1.6)) - 0.5) * (u_power_hot > 0.5 ? 7.6 : 5.4);
          float b2 = (fbm(vec2(ang * 13.0 - u_time * (spd * 1.3), perim + 3.1)) - 0.5) * (u_power_hot > 0.5 ? 5.2 : 3.4);
          float bolt1 = exp(-abs(d + b1) * 0.92);
          float bolt2 = exp(-abs(d + b2) * 1.15) * 0.72;
          float core = pow(max(bolt1, bolt2), 2.6);
          float bloom = exp(-abs(d + b1 * 0.35) * 0.14) * 0.62 + exp(-max(d, 0.0) * 0.075) * 0.28;
          vec3 cMain = mix(vec3(0.98, 0.72, 0.12), vec3(0.98, 0.20, 0.20), u_power_hot);
          vec3 cCool = mix(vec3(0.28, 0.80, 1.00), vec3(1.00, 0.48, 0.14), u_power_hot);
          vec3 cCore = mix(vec3(1.00, 0.96, 0.82), vec3(1.00, 0.93, 0.93), u_power_hot);
          vec3 ec = mix(cMain, cCool, clamp(bolt2 * 0.85, 0.0, 0.65));
          float a = clamp(max(bolt1, bolt2) * 0.92 + bloom * 0.68, 0.0, 0.96);
          col += ec * a + cCore * core * 0.82;
          alpha = max(alpha, a);
        }

        // 2. Active Mission Spotlight: Thick 16px Volumetric Tri-Color Neon Aura (Cyan -> Amber -> Violet)
        if (u_mission.z > 2.0) {
          float d = sdRoundRect(p, u_mission.xy, u_mission.zw, 10.0);
          float ang = atan(p.y - u_mission.y, p.x - u_mission.x);
          float ph = fract((ang / 6.2831853) + u_time * 0.14);
          vec3 cA = vec3(0.13, 0.85, 0.96);
          vec3 cB = vec3(0.99, 0.74, 0.14);
          vec3 cC = vec3(0.68, 0.52, 0.99);
          vec3 aura = ph < 0.333 ? mix(cA, cB, ph * 3.0) : ph < 0.666 ? mix(cB, cC, (ph - 0.333) * 3.0) : mix(cC, cA, (ph - 0.666) * 3.0);
          float breathe = 0.86 + 0.14 * sin(u_time * 2.1);
          float rim = exp(-abs(d) * 0.58) * 0.95;
          float outer = exp(-max(d, 0.0) * 0.105) * 0.56 * smoothstep(22.0, 0.0, d);
          float inner = exp(-max(-d, 0.0) * 0.12) * 0.24 * step(d, 0.0);
          float a = clamp((rim + outer + inner) * breathe, 0.0, 0.96);
          col += aura * a + vec3(0.95, 0.98, 1.0) * pow(rim, 3.0) * 0.40;
          alpha = max(alpha, a);
        }

        // 3. 2D Blueprint / Tactical Radar Stage: Volumetric Cyan Edge Bloom + Holo Scanbeam
        if (u_stage.z > 2.0) {
          float d = sdRoundRect(p, u_stage.xy, u_stage.zw, 10.0);
          float rim = exp(-abs(d) * 0.45) * 0.65;
          float outer = exp(-max(d, 0.0) * 0.11) * 0.42 * smoothstep(20.0, 0.0, d);
          float inside = smoothstep(1.0, -1.0, d);
          float scanY = mix(u_stage.y - u_stage.w, u_stage.y + u_stage.w, fract(u_time * 0.24));
          float beam = exp(-abs(p.y - scanY) * 0.12) * inside * 0.24;
          float a = clamp(rim + outer + beam, 0.0, 0.82);
          col += vec3(0.22, 0.82, 1.00) * a;
          alpha = max(alpha, a * 0.85);
        }

        // 4. P0 Alert Strip: Thick Breathing Crimson Neon Tube + Wide Halo
        if (u_alert.z > 2.0) {
          float d = sdRoundRect(p, u_alert.xy, u_alert.zw, 9.0);
          float pulse = 0.72 + 0.28 * sin(u_time * 4.4);
          float rim = exp(-abs(d) * 0.55) * 0.96;
          float outer = exp(-max(d, 0.0) * 0.10) * 0.58 * smoothstep(22.0, 0.0, d);
          float a = clamp((rim + outer) * pulse, 0.0, 0.96);
          col += vec3(0.98, 0.18, 0.22) * a + vec3(1.0, 0.85, 0.85) * pow(rim, 3.0) * 0.55 * pulse;
          alpha = max(alpha, a);
        }

        // 5. 5-Lane Swimlane Timeline Rim: Luminous Cyan -> Violet Sweeping Aura
        if (u_swim.z > 2.0) {
          float d = sdRoundRect(p, u_swim.xy, u_swim.zw, 10.0);
          float sweepX = mix(u_swim.x - u_swim.z, u_swim.x + u_swim.z, fract(u_time * 0.18));
          float sweep = exp(-abs(p.x - sweepX) * 0.015);
          float rim = exp(-abs(d) * 0.48) * (0.48 + 0.52 * sweep);
          float outer = exp(-max(d, 0.0) * 0.12) * (0.30 + 0.34 * sweep) * smoothstep(18.0, 0.0, d);
          vec3 sc = mix(vec3(0.13, 0.83, 0.96), vec3(0.68, 0.52, 0.99), sweep);
          float a = clamp(rim + outer, 0.0, 0.90);
          col += sc * a + vec3(0.92, 0.96, 1.0) * pow(rim, 3.0) * 0.30;
          alpha = max(alpha, a * 0.88);
        }

        // 6. Live Beacon: Luminous Soft Emerald Radial Bloom + Dual Expanding Radar Rings
        if (u_beacon.x > 0.0) {
          float dist = length(p - u_beacon);
          float coreGlow = exp(-dist * 0.14) * 0.68;
          col += vec3(0.10, 0.88, 0.58) * coreGlow;
          alpha = max(alpha, coreGlow);
          for (int k = 0; k < 2; k++) {
            float ph = fract(u_time * 0.46 + float(k) * 0.5);
            float rad = 4.5 + ph * 18.0;
            float ring = exp(-abs(dist - rad) * 0.85) * (1.0 - ph) * 0.90;
            col += vec3(0.32, 0.96, 0.72) * ring;
            alpha = max(alpha, ring);
          }
        }

        alpha = clamp(alpha, 0.0, 0.98);
        gl_FragColor = vec4(col, alpha);
      }
    `;
    const compile = (type, src) => {
      const s = gl.createShader(type);
      gl.shaderSource(s, src);
      gl.compileShader(s);
      return gl.getShaderParameter(s, gl.COMPILE_STATUS) ? s : null;
    };
    const vs = compile(gl.VERTEX_SHADER, VS), fs = compile(gl.FRAGMENT_SHADER, FS);
    if (!vs || !fs) { startCanvas2DShaders(cvs); return; }
    const prog = gl.createProgram();
    gl.attachShader(prog, vs); gl.attachShader(prog, fs); gl.linkProgram(prog);
    if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) { startCanvas2DShaders(cvs); return; }

    gl.useProgram(prog);
    const buf = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, buf);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]), gl.STATIC_DRAW);
    const loc = gl.getAttribLocation(prog, "a_pos");
    gl.enableVertexAttribArray(loc);
    gl.vertexAttribPointer(loc, 2, gl.FLOAT, false, 0, 0);

    const uRes = gl.getUniformLocation(prog, "u_res");
    const uTime = gl.getUniformLocation(prog, "u_time");
    const uPower = gl.getUniformLocation(prog, "u_power");
    const uPowerHot = gl.getUniformLocation(prog, "u_power_hot");
    const uMission = gl.getUniformLocation(prog, "u_mission");
    const uStage = gl.getUniformLocation(prog, "u_stage");
    const uAlert = gl.getUniformLocation(prog, "u_alert");
    const uSwim = gl.getUniformLocation(prog, "u_swim");
    const uBeacon = gl.getUniformLocation(prog, "u_beacon");

    if ($("fx-badge")) $("fx-badge").style.display = "inline-block";
    let dpr = 1;
    function resize() {
      dpr = Math.min(window.devicePixelRatio || 1, 1.5);
      const w = Math.max(1, Math.floor(window.innerWidth * dpr));
      const h = Math.max(1, Math.floor(window.innerHeight * dpr));
      if (cvs.width !== w || cvs.height !== h) {
        cvs.width = w; cvs.height = h;
        gl.viewport(0, 0, w, h);
      }
    }
    resize();
    window.addEventListener("resize", resize);

    const rectVec = (id) => {
      const el = $(id);
      if (!el) return [0, 0, 0, 0];
      const cr = cvs.getBoundingClientRect();
      const r = el.getBoundingClientRect();
      if (r.width < 4 || r.height < 4) return [0, 0, 0, 0];
      return [(r.left - cr.left + r.width * 0.5) * dpr, (r.top - cr.top + r.height * 0.5) * dpr, r.width * 0.5 * dpr, r.height * 0.5 * dpr];
    };

    let glLost = false;
    cvs.addEventListener("webglcontextlost", (e) => {
      e.preventDefault();
      glLost = true;
      const fresh = cvs.cloneNode(false);
      cvs.parentNode.replaceChild(fresh, cvs);
      startCanvas2DShaders(fresh);
    });

    const t0 = performance.now();
    function frame(now) {
      if (glLost) return;
      resize();
      gl.clearColor(0, 0, 0, 0);
      gl.clear(gl.COLOR_BUFFER_BIT);
      gl.uniform2f(uRes, cvs.width, cvs.height);
      gl.uniform1f(uTime, (now - t0) * 0.001);

      const pw = rectVec("card-power");
      gl.uniform4f(uPower, pw[0], pw[1], pw[2], pw[3]);
      gl.uniform1f(uPowerHot, $("card-power") && $("card-power").classList.contains("alert-hot") ? 1.0 : 0.0);

      const ms = rectVec("now-box");
      gl.uniform4f(uMission, ms[0], ms[1], ms[2], ms[3]);

      const st = rectVec("stage-pane");
      gl.uniform4f(uStage, st[0], st[1], st[2], st[3]);

      const al = ($("alert-strip") && $("alert-strip").classList.contains("show")) ? rectVec("alert-strip") : [0, 0, 0, 0];
      gl.uniform4f(uAlert, al[0], al[1], al[2], al[3]);

      const sw = rectVec("swim-pane");
      gl.uniform4f(uSwim, sw[0], sw[1], sw[2], sw[3]);

      const bc = rectVec("beacon");
      gl.uniform2f(uBeacon, bc[2] > 0 ? bc[0] : -1, bc[2] > 0 ? bc[1] : -1);

      gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
      requestAnimationFrame(frame);
    }
    requestAnimationFrame(frame);
  }

  function setConn(state, text) {
    $("beacon").className = "beacon" + (state === "live" ? "" : state === "stale" ? " stale" : " reconnecting");
    $("conn-txt").textContent = text;
  }

  function fmtMw(mw) {
    if (mw == null) return "-- MW";
    if (mw >= 1000) return (mw / 1000).toFixed(2) + " GW";
    if (mw >= 1) return mw.toFixed(2) + " MW";
    return Math.round(mw * 1000) + " kW";
  }

  function catColor(ev) {
    if (!ev) return "#22d3ee";
    if (ev.phase === "failed") return "#ef4444";
    const t = ev.tool || "";
    if (t === "power_networks") return "#fbbf24";
    if (t.includes("research")) return "#22d3ee";
    if (t.includes("production") || t.includes("health") || t.includes("snapshot")) return "#34d399";
    if (t.startsWith("blueprint_") || t.startsWith("plan_")) return "#60a5fa";
    if (t.startsWith("ai_")) return "#a78bfa";
    return "#fbbf24";
  }

  function renderTelemetry() {
    const t = telemetry || {};
    if (t.game_version) {
      $("fver").textContent = "F" + t.game_version;
      $("fver").style.display = "inline-block";
    }
    // Power (avoid confusing red "100%" ring when satisfaction is 100% but boilers are short on coal!)
    const sat = t.power_sat_pct != null ? Math.max(0, Math.min(100, t.power_sat_pct)) : null;
    const satLow = sat != null && sat < 95;
    const boilerWarn = (t.stalled_boilers || 0) > 0 || (t.power_warnings || 0) > 0;
    const pwHot = satLow || boilerWarn;
    $("pw-val").textContent = fmtMw(t.power_mw);
    $("pw-sat").textContent = sat != null ? (satLow ? `供电 ${sat.toFixed(0)}%` : `${sat.toFixed(0)}%`) : "--%";
    $("card-power").classList.toggle("alert-hot", pwHot);
    const ringCol = satLow ? "#ef4444" : boilerWarn ? "#f97316" : "#fbbf24";
    $("pw-sat").style.color = satLow ? "#ef4444" : boilerWarn ? "#fbbf24" : "#34d399";
    const loadPct = t.power_load_pct != null ? Math.max(0, Math.min(100, t.power_load_pct)) : null;
    const pwPct = satLow ? (sat ?? 0) : (loadPct != null ? loadPct : (sat ?? 100));
    const ring = $("pw-ring");
    if (ring) {
      ring.setAttribute("stroke", ringCol);
      ring.setAttribute("stroke-dashoffset", String(75.4 * (1 - pwPct / 100)));
    }
    if ($("pw-gauge-txt")) {
      $("pw-gauge-txt").textContent = (!satLow && boilerWarn && loadPct == null)
        ? `缺煤`
        : Math.round(pwPct) + "%";
      $("pw-gauge-txt").setAttribute("fill", ringCol);
    }
    $("pw-sub").textContent = (t.stalled_boilers || 0) > 0
      ? `⚠ 锅炉缺煤 ×${t.stalled_boilers}${loadPct != null ? ` · 负载 ${loadPct.toFixed(0)}%` : ""}`
      : loadPct != null ? `负载 ${loadPct.toFixed(0)}%` : "主网满供";

    // Research (preserve last non-zero unlocked count against transient 0 snapshots)
    const rpct = t.research_pct != null ? Math.max(0, Math.min(100, t.research_pct)) : 0;
    $("res-name").textContent = t.research_name || (LANG === "en" ? "Idle" : "等待科研数据");
    $("res-pct").textContent = t.research_pct != null ? rpct.toFixed(1) + "%" : "--%";
    $("res-bar").style.width = rpct + "%";
    if ($("res-ring")) $("res-ring").setAttribute("stroke-dashoffset", String(75.4 * (1 - rpct / 100)));
    if ($("res-gauge-txt")) $("res-gauge-txt").textContent = t.research_pct != null ? Math.floor(rpct) + "%" : "--%";
    const validDone = (t.research_done != null && t.research_done > 0) ? t.research_done : (window.__lastResearchDone ?? t.research_done);
    if (validDone != null && validDone > 0) window.__lastResearchDone = validDone;
    $("res-sub").textContent = validDone != null
      ? `${LANG === "en" ? "Unlocked" : "已解锁"} ${validDone}${t.research_queue && t.research_queue[1] ? " · → " + t.research_queue[1] : ""}`
      : "科技树追踪中";

    // Factory + Multi-Slice Donut Pie
    const w = t.machines_working ?? 0, tot = t.machines_total ?? 0, st = t.machines_stalled ?? 0, dm = t.damaged ?? 0;
    const fRatio = tot > 0 ? (w / tot) * 100 : 0;
    $("fac-val").textContent = tot > 0 ? `${w} / ${tot}` : "-- / --";
    $("fac-pct").textContent = tot > 0 ? fRatio.toFixed(0) + "%" : "--%";
    renderDonutSvg($("fac-donut"), [
      [w, "#10b981"],
      [Math.max(0, st - dm), "#f59e0b"],
      [dm * 8, "#ef4444"],
    ], 18, 13.5, 4.0);
    $("card-factory").classList.toggle("alert-hot", dm > 0);
    $("fac-sub").textContent = `${LANG === "en" ? "Stall" : "停机"} ${st} · ${LANG === "en" ? "Ghost" : "虚影"} ${t.ghosts ?? 0} · ${LANG === "en" ? "Dmg" : "受损"} ${dm}`;

    // Agent + Latency Area Waveform
    $("ag-state").textContent = t.agent_state || "LIVE";
    $("ag-pos").textContent = (t.agent_x != null && t.agent_y != null)
      ? `(${t.agent_x.toFixed(0)}, ${t.agent_y.toFixed(0)})`
      : (t.last_duration_ms != null ? `${t.last_duration_ms} ms` : "ACTIVE");
    const calls = t.total_calls || 0, fails = t.failed_calls || 0;
    const rate = calls > 0 ? (((calls - fails) / calls) * 100).toFixed(1) : "100.0";
    if ($("hdr-stats")) {
      $("hdr-stats").textContent = `MCP ${rate}% · ${t.last_duration_ms != null ? t.last_duration_ms + " ms" : "--"}`;
    }
    $("ag-sub").textContent = t.agent_task
      ? t.agent_task
      : `MCP ${rate}% · ${calls} calls${t.agent_hp != null ? " · HP " + Math.round(t.agent_hp) : ""}`;
    renderSparkline(t.recent_latencies_ms || []);
    renderAnalytics(t);
    renderSwimlane();

    // P0 Alert Banner
    if (t.alert_banner) {
      $("alert-txt").textContent = t.alert_banner;
      $("alert-strip").classList.add("show");
    } else {
      $("alert-strip").classList.remove("show");
    }
  }

  function renderDonutSvg(svg, slices, cx, r, sw) {
    if (!svg) return;
    const C = 2 * Math.PI * r;
    const total = slices.reduce((a, s) => a + Math.max(0, s[0] || 0), 0);
    let out = `<circle cx="${cx}" cy="${cx}" r="${r}" fill="none" stroke="rgba(148,163,184,0.20)" stroke-width="${sw}"/>`;
    if (total > 0) {
      let off = 0;
      for (const [val, col] of slices) {
        if (!val || val <= 0) continue;
        const len = (val / total) * C;
        out += `<circle cx="${cx}" cy="${cx}" r="${r}" fill="none" stroke="${col}" stroke-width="${sw}" stroke-dasharray="${len.toFixed(2)} ${(C - len).toFixed(2)}" stroke-dashoffset="${(-off).toFixed(2)}" transform="rotate(-90 ${cx} ${cx})"/>`;
        off += len;
      }
    }
    svg.innerHTML = out;
  }

  function renderSparkline(arr) {
    const svg = $("spark-svg");
    if (!svg) return;
    const vals = arr.length >= 2 ? arr.slice(-20) : [40, 48, 42, 55, 46];
    const maxV = Math.max(80, ...vals);
    const W = 120, H = 24;
    const pts = vals.map((v, i) => {
      const x = (i / Math.max(1, vals.length - 1)) * W;
      const y = H - 2 - (Math.min(v, maxV) / maxV) * (H - 5);
      return [x, y];
    });
    const line = pts.map(([x, y], i) => `${i === 0 ? "M" : "L"}${x.toFixed(1)},${y.toFixed(1)}`).join(" ");
    const area = `${line} L${W},${H} L0,${H} Z`;
    svg.innerHTML = `<defs><linearGradient id="spg" x1="0" y1="0" x2="0" y2="1"><stop offset="0%" stop-color="#22d3ee" stop-opacity="0.38"/><stop offset="100%" stop-color="#22d3ee" stop-opacity="0.02"/></linearGradient></defs><path d="${area}" fill="url(#spg)"/><path d="${line}" fill="none" stroke="#22d3ee" stroke-width="1.6" stroke-linejoin="round"/>`;
  }

  const DEF_CN = {
    "iron-ore":"铁矿","copper-ore":"铜矿","coal":"煤炭","stone":"石矿","iron-plate":"铁板","copper-plate":"铜板",
    "steel-plate":"钢板","stone-brick":"石砖","copper-cable":"铜线","iron-gear-wheel":"铁齿轮","electronic-circuit":"绿板",
    "advanced-circuit":"红板","processing-unit":"蓝板","plastic-bar":"塑料","sulfur":"硫磺","battery":"电池",
    "engine-unit":"内燃机","engin":"内燃机","electric-engine-unit":"电动机","flying-robot-frame":"机器人框架","construction-robot":"建造机器人","logistic-robot":"物流机器人",
    "low-density-structure":"轻质结构","rocket-fuel":"火箭燃料","pipe":"管道","pipe-to-ground":"地下管","stone-wall":"石墙","iron-stick":"铁棍",
    "transport-belt":"传送带","fast-transport-belt":"红带","express-transport-belt":"蓝带","underground-belt":"地下带","splitter":"分流器",
    "inserter":"机械臂","fast-inserter":"高速臂","long-handed-inserter":"加长臂","bulk-inserter":"集装臂",
    "firearm-magazine":"黄弹匣","piercing-rounds-magazine":"红弹匣","grenade":"手雷","repair-pack":"维修包",
    "roboport":"指令塔","radar":"雷达","boiler":"锅炉","steam-engine":"蒸汽机","solar-panel":"太阳能","accumulator":"蓄电池","gun-turret":"机枪塔","laser-turret":"激光塔",
    "water":"水","steam":"蒸汽","solid-fuel":"固体燃料","concrete":"混凝土","refined-concrete":"钢筋混凝土","uranium-ore":"铀矿",
    "crude-oil":"原油","crude":"原油","petroleum-gas":"石油气","petro":"石油气","light-oil":"轻油","light":"轻油","heavy-oil":"重油","heavy":"重油","sulfuric-acid":"硫酸","lubricant":"润滑油","lubri":"润滑油",
    "automation-science-pack":"红瓶","logistic-science-pack":"绿瓶","military-science-pack":"黑瓶","chemical-science-pack":"蓝瓶",
    "production-science-pack":"紫瓶","utility-science-pack":"黄瓶","space-science-pack":"白瓶"
  };
  function locDef(d) {
    if (LANG === "en" || !d) return d;
    const m = String(d).match(/^([A-Za-z0-9_-]+)(\s+.+)$/);
    if (!m) return d;
    const key = m[1].toLowerCase();
    return DEF_CN[key] ? (DEF_CN[key] + m[2]) : d;
  }

  function renderAnalytics(t) {
    // 1. Dual Trend Chart (Power MW + Active %)
    const tsvg = $("trend-svg");
    if (tsvg) {
      const pw = (t.power_history_mw || []).slice(-24);
      const act = (t.active_ratio_history_pct || []).slice(-24);
      const W = 320, H = 74;
      const mkPath = (arr, maxV, col, gid) => {
        if (arr.length < 2) return "";
        const m = Math.max(1e-3, maxV);
        const pts = arr.map((v, i) => [(i / (arr.length - 1)) * W, H - 5 - (Math.max(0, v) / m) * (H - 12)]);
        const d = pts.map(([x, y], i) => `${i === 0 ? "M" : "L"}${x.toFixed(1)},${y.toFixed(1)}`).join(" ");
        return `<defs><linearGradient id="${gid}" x1="0" y1="0" x2="0" y2="1"><stop offset="0%" stop-color="${col}" stop-opacity="0.30"/><stop offset="100%" stop-color="${col}" stop-opacity="0.01"/></linearGradient></defs><path d="${d} L${W},${H} L0,${H} Z" fill="url(#${gid})"/><path d="${d}" fill="none" stroke="${col}" stroke-width="2" stroke-linejoin="round"/>`;
      };
      const grid = [18, 37, 56].map((y) => `<line x1="0" y1="${y}" x2="${W}" y2="${y}" stroke="rgba(148,163,184,0.14)" stroke-dasharray="3 3"/>`).join("");
      const pwMax = Math.max(1, ...pw, t.power_max_mw || 0);
      tsvg.innerHTML = grid + mkPath(act, 100, "#10b981", "ga") + mkPath(pw, pwMax, "#fbbf24", "gp");
    }

    // 2. 5-Axis Tactical Radar
    const rsvg = $("radar-svg");
    if (rsvg) {
      const sat = (t.power_sat_pct ?? 100) / 100 * ((t.stalled_boilers || 0) > 0 ? 0.55 : 1);
      const res = Math.max(0.25, (t.research_pct ?? 50) / 100);
      const hlth = (t.machines_total > 0) ? Math.min(1, Math.max(0.2, (t.machines_working / t.machines_total) * 1.4)) : 0.6;
      const thru = (t.top_production && t.top_production.length) ? Math.max(0.25, 1 - (t.deficits || []).length * 0.16) : 0.55;
      const lat = t.last_duration_ms == null ? 0.9 : t.last_duration_ms < 90 ? 0.96 : t.last_duration_ms < 200 ? 0.8 : 0.55;
      const axes = [["供电", sat], ["产能", thru], ["科研", res], ["运转", hlth], ["响应", lat]];
      const cx = 60, cy = 60, R = 40;
      const pt = (i, r) => {
        const a = -Math.PI / 2 + (i * 2 * Math.PI) / 5;
        return [cx + r * Math.cos(a), cy + r * Math.sin(a)];
      };
      let out = "";
      for (const frac of [0.33, 0.66, 1.0]) {
        const ring = axes.map((_, i) => pt(i, R * frac).map((n) => n.toFixed(1)).join(",")).join(" ");
        out += `<polygon points="${ring}" fill="none" stroke="rgba(148,163,184,0.22)" stroke-width="0.8"/>`;
      }
      axes.forEach(([lbl], i) => {
        const [x, y] = pt(i, R);
        const [lx, ly] = pt(i, R + 13);
        out += `<line x1="${cx}" y1="${cy}" x2="${x.toFixed(1)}" y2="${y.toFixed(1)}" stroke="rgba(148,163,184,0.18)" stroke-width="0.8"/>`;
        out += `<text x="${lx.toFixed(1)}" y="${(ly + 3).toFixed(1)}" text-anchor="middle" fill="#cbd5e1" font-size="8.5" font-weight="700">${lbl}</text>`;
      });
      const poly = axes.map(([, v], i) => pt(i, R * Math.max(0.15, Math.min(1, v))).map((n) => n.toFixed(1)).join(",")).join(" ");
      out += `<polygon points="${poly}" fill="rgba(34,211,238,0.24)" stroke="#22d3ee" stroke-width="1.8"/>`;
      rsvg.innerHTML = out;
    }

    // 3. Power Consumer Donut Pie
    const ppie = $("pw-pie-svg"), pleg = $("pw-leg");
    if (ppie && pleg) {
      const cols = ["#fbbf24", "#38bdf8", "#10b981", "#a78bfa", "#f472b6"];
      const list = (t.power_consumers || []).slice(0, 4);
      renderDonutSvg(ppie, list.map(([, mw], i) => [mw, cols[i % cols.length]]), 32, 22, 8);
      pleg.innerHTML = list.length
        ? list.map(([nm, mw], i) => `<div class="pw-leg-row"><span class="pw-leg-sw" style="background:${cols[i % cols.length]}"></span><span class="pw-leg-nm">${esc(nm.replace("electric-", ""))}</span><span class="pw-leg-v" style="color:${cols[i % cols.length]}">${fmtMw(mw)}</span></div>`).join("")
        : `<span style="color:var(--dim);font-size:10px">等待耗电构成...</span>`;
    }

    // 4. Bottleneck & Deficit Diagnostics
    const bn = $("bn-body");
    if (bn) {
      const issues = (t.health_issues || []).slice(0, 4);
      const defs = (t.deficits || []).slice(0, 3);
      if ($("bn-sub")) $("bn-sub").textContent = defs.length ? `缺口 ${defs.length}` : "HEALTH";
      const maxC = Math.max(1, ...issues.map((x) => x[1] || 0));
      let html = `<div class="prod-list">`;
      for (const [st, cnt] of issues) {
        const pct = Math.max(5, (cnt / maxC) * 100);
        const col = st.includes("fuel") || st.includes("power") ? "#ef4444" : st.includes("ingredient") ? "#f59e0b" : "#38bdf8";
        html += `<div class="prow" style="border-left-color:${col};grid-template-columns:108px 1fr 44px"><span class="pname">${esc(st)}</span><div class="pbar-bg"><div class="pbar-p" style="width:${pct.toFixed(1)}%;background:${col}"></div></div><span class="prate" style="color:${col}">${cnt}台</span></div>`;
      }
      html += `</div>`;
      if (defs.length) {
        html += `<div class="ff-pills" style="margin-top:5px">` + defs.map((d) => `<span class="ff-chip warn">▼ ${esc(locDef(d))}</span>`).join("") + `</div>`;
      }
      bn.innerHTML = issues.length || defs.length ? html : `<span style="color:#34d399;font-size:11px;font-weight:700;text-align:center">✓ 产线运行健康</span>`;
    }

    // 5. Dual-bar Production Card
    const pc = $("prod-canvas");
    if (pc && (t.top_production || []).length) {
      pc.innerHTML = renderProductionHtml(t.top_production);
    }
  }

  function renderCurrent(ev) {
    const missions = telemetry.missions || [];
    const active = missions.find((m) => m.status === "in_progress") || missions[0];
    const box = $("now-box");
    if (active) {
      const col = active.status === "done" ? "#10b981" : active.status === "blocked" ? "#ef4444" : "#22d3ee";
      box.style.borderLeftColor = col;
      box.classList.toggle("running", active.status === "in_progress");
      $("now-cat").textContent = active.category || "主控任务";
      $("now-tool").textContent = active.ops_count ? `协同 ${active.ops_count} 步` : "";
      $("now-ts").textContent = active.updated_at || active.started_at || "";
      const pEl = $("now-phase");
      pEl.textContent = active.progress_pct != null ? `${active.progress_pct}%` : (active.status === "done" ? "✓ DONE" : "◈ ACTIVE");
      pEl.className = active.status === "done" ? "phase-ok" : active.status === "blocked" ? "phase-err" : "phase-run";
      $("now-narration").textContent = active.title;
      $("now-metrics").innerHTML = active.detail ? `<span class="mchip">${esc(active.detail)}</span>` : "";
      if ($("now-bar-wrap") && $("now-bar")) {
        if (active.progress_pct != null) {
          $("now-bar-wrap").style.display = "block";
          $("now-bar").style.width = Math.max(4, Math.min(100, active.progress_pct)) + "%";
        } else {
          $("now-bar-wrap").style.display = "none";
        }
      }
      return;
    }
    if (!ev) return;
    const col = catColor(ev);
    box.style.borderLeftColor = col;
    box.classList.toggle("running", ev.phase === "started");
    $("now-cat").textContent = ev.category || "主控中枢";
    $("now-tool").textContent = "";
    $("now-ts").textContent = ev.timestamp || "";
    $("now-phase").textContent = ev.phase === "started" ? "◈ ACTIVE" : "✓ READY";
    $("now-phase").className = ev.phase === "started" ? "phase-run" : "phase-ok";
    $("now-narration").textContent = telemetry.agent_task || ev.narration || "";
    $("now-metrics").innerHTML = "";
  }

  function renderFeed() {
    const missions = telemetry.missions || [];
    const done = missions.filter((m) => m.status === "done").length;
    $("feed-count").textContent = missions.length ? `${done}/${missions.length}` : "MISSIONS";
    if (!missions.length) {
      $("feed-list").innerHTML = `<div style="color:var(--muted);font-size:11.5px;padding:18px 8px;text-align:center">仅记录主控上层战略任务与阶段里程碑</div>`;
      return;
    }
    const limit = MODE === "stage" ? 10 : 4;
    $("feed-list").innerHTML = missions.slice(0, limit).map((m) => {
      const col = m.status === "in_progress" ? "#22d3ee" : m.status === "done" ? "#10b981" : m.status === "blocked" ? "#ef4444" : "#64748b";
      const glyph = m.status === "in_progress" ? "◈" : m.status === "done" ? "✓" : m.status === "blocked" ? "!" : "○";
      const stTxt = m.progress_pct != null ? `${m.progress_pct}%` : (m.ops_count ? `${m.ops_count}步` : "");
      return `<div class="arow" style="--cat-col:${col}"><div class="arow-top"><span class="arow-cat">${glyph} ${esc(m.category)}</span><span class="arow-ts">${esc(m.updated_at || m.started_at || "")}</span><span class="arow-ms" style="color:${col}">${esc(stTxt)}</span></div><div class="arow-txt">${esc(m.title)}</div>${m.detail ? `<div style="font-size:10px;color:var(--muted);overflow:hidden;text-overflow:ellipsis;white-space:nowrap">${esc(m.detail)}</div>` : ""}</div>`;
    }).join("");
    const ft = $("feed-footer");
    if (ft) {
      const q = (telemetry.research_queue || []).slice(0, 2).map((n, i) => `<span class="ff-chip">#${i + 1} ${esc(n)}</span>`).join("");
      const defs = (telemetry.deficits || []).slice(0, 2).map((d) => `<span class="ff-chip warn">▼ ${esc(locDef(d))}</span>`).join("");
      const calls = telemetry.total_calls || 0;
      const lat = telemetry.last_duration_ms != null ? `${telemetry.last_duration_ms}ms` : "--";
      ft.innerHTML = `<div class="ff-pills">${q || `<span class="ff-chip">MCP ${calls} calls · ${lat}</span>`}${defs}</div>`;
    }
  }

  function entityColor(name) {
    if (!name) return "#7c8899";
    if (name.includes("belt") || name.includes("splitter")) return "#fbbf24";
    if (name.includes("inserter")) return "#38bdf8";
    if (name.includes("assembling") || name.includes("chemical")) return "#3b82f6";
    if (name.includes("furnace") || name.includes("boiler")) return "#f97316";
    if (name.includes("pole") || name.includes("substation")) return "#22d3ee";
    if (name.includes("turret")) return "#ef4444";
    if (name.includes("pipe") || name.includes("pump")) return "#14b8a6";
    return "#94a3b8";
  }

  const MAP_COLORS = {
    "~": "#1d6fa5", "i": "#63a4d8", "c": "#e07b39", "k": "#2a2f38",
    "s": "#b5a674", "o": "#a855f7", "t": "#22804a", ">": "#fbbf24",
    "<": "#fbbf24", "^": "#fbbf24", "v": "#fbbf24", "A": "#38bdf8",
    "B": "#f97316", "@": "#2dd4bf", "?": "#070a10", ".": "#1c242e"
  };

  function renderProductionHtml(items) {
    const rows = (items || []).slice(0, MODE === "stage" ? 8 : 5);
    if (!rows.length) return `<span style="color:var(--muted);font-size:12px;text-align:center">等待产耗数据...</span>`;
    const maxR = Math.max(1, ...rows.map((r) => Math.max(r.produced_per_min || 0, r.consumed_per_min || 0)));
    return `<div class="prod-list">` + rows.map((r) => {
      const p = r.produced_per_min || 0, c = r.consumed_per_min || 0, net = r.net_per_min != null ? r.net_per_min : (p - c);
      const pw = Math.max(2, (p / maxR) * 100), cw = Math.max(2, (c / maxR) * 100);
      const def = net < -2;
      const ncls = def ? "neg" : net > 2 ? "pos" : "eq";
      const label = (LANG !== "en" && r.name) ? (DEF_CN[String(r.name).toLowerCase()] || r.name) : r.name;
      return `<div class="prow ${def ? "deficit" : ""}"><span class="pname">${esc(label)}</span><div class="pbars"><div class="pbar-bg"><div class="pbar-p" style="width:${pw.toFixed(1)}%"></div></div><div class="pbar-bg"><div class="pbar-c" style="width:${cw.toFixed(1)}%"></div></div></div><span class="prate">${Math.round(p)}/${Math.round(c)}</span><span class="pnet ${ncls}">${net >= 0 ? "+" : ""}${Math.round(net)}/m</span></div>`;
    }).join("") + `</div>`;
  }

  function renderStage() {
    const el = $("vis-canvas");
    const vis = stage2DVisual || currentVisual;
    if (!vis || !vis.kind) {
      return;
    }
    if (vis.kind === "blueprint") {
      const w = Math.max(1, vis.width || 1), h = Math.max(1, vis.height || 1);
      $("vis-title").textContent = "2D 蓝图工程图 · CAD";
      $("vis-sub").textContent = `${vis.label || "Blueprint"} · ${w}×${h}`;
      const rects = (vis.entities || []).map((e) =>
        `<rect x="${e.x}" y="${e.y}" width="${Math.max(0.6, e.w - 0.12)}" height="${Math.max(0.6, e.h - 0.12)}" rx="0.16" fill="${entityColor(e.name)}" stroke="#071320" stroke-width="0.09"/>`
      ).join("");
      el.innerHTML = `<svg class="stage-svg" viewBox="-0.5 -0.5 ${w + 1} ${h + 1}" preserveAspectRatio="xMidYMid meet"><defs><pattern id="cadg" width="1" height="1" patternUnits="userSpaceOnUse"><path d="M 1 0 L 0 0 0 1" fill="none" stroke="rgba(56,189,248,0.22)" stroke-width="0.04"/></pattern></defs><rect x="-0.5" y="-0.5" width="${w + 1}" height="${h + 1}" fill="rgba(8,21,38,0.45)"/><rect x="0" y="0" width="${w}" height="${h}" fill="url(#cadg)"/>${rects}</svg>`;
    } else if (vis.kind === "map") {
      const rows = vis.rows || [];
      const h = rows.length || 1, w = (rows[0] || "").length || 1;
      $("vis-title").textContent = "2D 战术雷达图";
      $("vis-sub").textContent = `${vis.surface || "nauvis"} · ${w}×${h}`;
      let cells = "";
      for (let y = 0; y < h; y++) {
        const row = rows[y];
        for (let x = 0; x < row.length; x++) {
          cells += `<rect x="${x}" y="${y}" width="1" height="1" fill="${MAP_COLORS[row[x]] || "#475569"}"/>`;
        }
      }
      el.innerHTML = `<svg class="stage-svg" viewBox="0 0 ${w} ${h}" preserveAspectRatio="xMidYMid meet" shape-rendering="crispEdges">${cells}</svg><div class="radar-sweep"></div>`;
    } else if (vis.kind === "production") {
      if ($("prod-canvas")) $("prod-canvas").innerHTML = renderProductionHtml(vis.items || []);
    } else if (vis.kind === "bom") {
      $("vis-title").textContent = "蓝图物料缺口";
      $("vis-sub").textContent = vis.ready ? "READY" : "SHORTAGE";
      const rows = (vis.missing || []).slice(0, 6);
      el.innerHTML = rows.length
        ? `<div class="prod-list">` + rows.map((r) => `<div class="prow deficit" style="grid-template-columns:140px 1fr 68px"><span class="pname">${esc(r.item)}</span><span class="prate">${r.available}/${r.required}</span><span class="pnet neg">-${r.shortage}</span></div>`).join("") + `</div>`
        : `<span style="color:#34d399;font-weight:700;text-align:center">✓ 物流网络物料充足</span>`;
    } else if (vis.kind === "helmod") {
      $("vis-title").textContent = `Helmod 产线 · ${vis.model_id}`;
      $("vis-sub").textContent = `${(vis.total_power_kw || 0).toFixed(0)} kW`;
      el.innerHTML = `<div class="prod-list">` + (vis.recipes || []).slice(0, 6).map((r) => `<div class="prow" style="border-left-color:#f472b6;grid-template-columns:130px 1fr 68px"><span class="pname">${esc(r.name)}</span><span class="prate">${esc(r.machine)}</span><span class="pnet pos">×${r.count.toFixed(1)}</span></div>`).join("") + `</div>`;
    }
  }

  function stripMissionGlyphs(title) {
    return String(title || "").replace(/^[\s✓✗✔✕▶▸►•·●○◉◈\-—–:：()\[\]【】]+/, "").trim();
  }

  function missionDedupeKey(title) {
    const rest = stripMissionGlyphs(title);
    const m = rest.match(/^([A-Za-z0-9\-_]+)/);
    if (m) {
      const code = m[1].replace(/^[\-_]+|[\-_]+$/g, "");
      if (/^[A-Z][A-Za-z0-9\-_]{1,11}$/.test(code) && /\d/.test(code)) {
        return "code:" + code.toUpperCase();
      }
    }
    return rest;
  }

  function looksPausedOrRetrying(title) {
    const t = String(title || "").trim();
    if (!t) return false;
    const low = t.toLowerCase();
    return /暂停|已暂停|挂起|暂缓|重试中|待重试|受阻|阻塞/.test(t) ||
      low.includes("paused") || low.includes("on hold") || low.includes("retrying") || low.includes("blocked");
  }

  function applyMissionUpdate(upd, ts) {
    if (!upd) return;
    const prevList = telemetry.missions || [];
    telemetry.missions = prevList;
    const hadFullTasks = Array.isArray(upd.tasks);
    if (hadFullTasks) {
      const next = [];
      for (const item of upd.tasks.slice(0, 24)) {
        const cloned = Object.assign({}, item);
        const strippedTitle = stripMissionGlyphs(cloned.title);
        if (strippedTitle) cloned.title = strippedTitle;
        if (!cloned.started_at) cloned.started_at = ts || "";
        if (cloned.status === "done" && looksPausedOrRetrying(cloned.title)) {
          cloned.status = "blocked";
        }
        const key = missionDedupeKey(cloned.title);
        const prev = prevList.find((m) => missionDedupeKey(m.title) === key);
        if (prev) {
          if (!cloned.ops_count) {
            cloned.ops_count = prev.ops_count || 0;
            cloned.started_at = prev.started_at || cloned.started_at;
          }
          if (key.startsWith("code:") && prev.status === "done" && cloned.status === "done") {
            cloned.title = prev.title;
          }
        }
        const dupIdx = next.findIndex((m) => missionDedupeKey(m.title) === key);
        if (dupIdx >= 0) {
          next[dupIdx] = cloned;
        } else {
          next.push(cloned);
        }
      }
      const rank = { in_progress: 0, pending: 1, blocked: 2, done: 3 };
      next.sort((a, b) => (rank[a.status] ?? 9) - (rank[b.status] ?? 9));
      telemetry.missions = next;
    }
    const clean = typeof upd.title === "string" ? stripMissionGlyphs(upd.title) : "";
    if (clean) {
      let newStatus = upd.status || "in_progress";
      if (newStatus === "done" && looksPausedOrRetrying(clean)) newStatus = "blocked";
      const cat = upd.category || "主控任务";
      const key = missionDedupeKey(clean);
      const incomingCoded = key.startsWith("code:");
      const skipUncodedCompanion = hadFullTasks && !incomingCoded &&
        telemetry.missions.some((m) => m.status === "in_progress" || m.status === "blocked");
      if (!skipUncodedCompanion) {
        const idx = telemetry.missions.findIndex((m) => missionDedupeKey(m.title) === key);
        if (idx >= 0) {
          if (newStatus === "in_progress" && !hadFullTasks) {
            telemetry.missions.forEach((m, i) => {
              if (i !== idx && m.status === "in_progress") {
                m.status = looksPausedOrRetrying(m.title) ? "blocked" : "done";
                m.updated_at = ts || m.updated_at;
              }
            });
          }
          const m = telemetry.missions[idx];
          m.title = clean;
          m.status = newStatus;
          if (upd.detail != null) m.detail = upd.detail;
          if (upd.progress_pct != null) m.progress_pct = upd.progress_pct;
          m.updated_at = ts || m.updated_at;
        } else {
          if (newStatus === "in_progress" && !hadFullTasks) {
            telemetry.missions.forEach((m) => {
              if (m.status === "in_progress") {
                const prevCoded = missionDedupeKey(m.title).startsWith("code:");
                m.status = looksPausedOrRetrying(m.title) ? "blocked" : (prevCoded && !incomingCoded ? "pending" : "done");
                m.updated_at = ts || m.updated_at;
              }
            });
          }
          telemetry.missions.unshift({
            id: "m-" + (telemetry.missions.length + 1),
            title: clean,
            category: cat,
            status: newStatus,
            detail: upd.detail != null ? upd.detail : null,
            progress_pct: upd.progress_pct != null ? upd.progress_pct : null,
            started_at: ts || "",
            updated_at: ts || "",
            ops_count: 0,
          });
          if (telemetry.missions.length > 24) telemetry.missions.length = 24;
        }
      }
    } else if (upd.status) {
      const active = telemetry.missions.find((m) => m.status === "in_progress");
      if (active) {
        active.status = upd.status;
        if (upd.detail != null) active.detail = upd.detail;
        if (upd.progress_pct != null) active.progress_pct = upd.progress_pct;
        active.updated_at = ts || active.updated_at;
      }
    }
  }

  function applyPatchToTelemetry(ev) {
    telemetry.total_events = (telemetry.total_events || 0) + 1;
    if (ev.phase !== "started") {
      telemetry.total_calls = (telemetry.total_calls || 0) + 1;
      if (ev.phase === "failed") telemetry.failed_calls = (telemetry.failed_calls || 0) + 1;
      telemetry.last_duration_ms = ev.duration_ms;
      telemetry.recent_latencies_ms = telemetry.recent_latencies_ms || [];
      telemetry.recent_latencies_ms.push(ev.duration_ms || 0);
      if (telemetry.recent_latencies_ms.length > 24) telemetry.recent_latencies_ms.shift();
    }
    const p = ev.telemetry;
    if (p) {
      for (const k of Object.keys(p)) {
        if (k === "clear_alert") {
          if (p.clear_alert) telemetry.alert_banner = null;
        } else if (k === "mission_update") {
          if (p.mission_update) applyMissionUpdate(p.mission_update, ev.timestamp || "");
        } else if (k === "research_done") {
          if (p.research_done != null && (p.research_done > 0 || telemetry.research_done == null)) {
            telemetry.research_done = p.research_done;
          }
        } else if (p[k] != null) {
          telemetry[k] = p[k];
        }
      }
    } else if (ev.visual) {
      const v = ev.visual;
      if (v.kind === "health") {
        if (v.working != null) telemetry.machines_working = v.working;
        if (v.total != null) telemetry.machines_total = v.total;
        if (v.stalled != null) telemetry.machines_stalled = v.stalled;
        if (v.ghosts != null) telemetry.ghosts = v.ghosts;
        if (ev.tool !== "factory_snapshot") {
          if (v.damaged != null) telemetry.damaged = v.damaged;
          if (v.power_warnings != null) telemetry.power_warnings = v.power_warnings;
        }
      } else if (v.kind === "power") {
        if (v.production_mw != null) telemetry.power_mw = v.production_mw;
        if (v.satisfaction_pct != null) telemetry.power_sat_pct = v.satisfaction_pct;
        if (v.load_pct != null) telemetry.power_load_pct = v.load_pct;
        if (v.stalled_boilers != null) telemetry.stalled_boilers = v.stalled_boilers;
      } else if (v.kind === "research") {
        if (v.current) telemetry.research_name = v.current;
        if (v.progress_pct != null) telemetry.research_pct = v.progress_pct;
        if (v.researched_count != null && (v.researched_count > 0 || telemetry.research_done == null)) {
          telemetry.research_done = v.researched_count;
        }
      }
    }
  }

  function applyEvent(ev) {
    lastActivityMs = Date.now();
    if (ev.id && ev.id > lastEventId) lastEventId = ev.id;
    applyPatchToTelemetry(ev);
    renderCurrent(ev);
    if (ev.visual) {
      if (["blueprint", "map", "bom", "helmod"].includes(ev.visual.kind)) stage2DVisual = ev.visual;
      if (!["summary", "agent"].includes(ev.visual.kind) || !currentVisual) currentVisual = ev.visual;
    }
    if (ev.phase !== "started") {
      recent.unshift(ev);
      if (recent.length > 60) recent.length = 60;
      renderFeed();
    }
    // Live incremental swimlane update on incoming activity events
    if (ev.tool && ev.tool !== "ai_status" && ev.tool !== "find_entities") {
      telemetry.swimlanes = telemetry.swimlanes || [];
      const lane = classifyLane(ev.tool);
      const label = ev.category || ev.tool;
      if (ev.phase === "started") {
        telemetry.swimlanes.push({ id: ev.id, lane, label, tool: ev.tool, started_at: ev.timestamp || "", duration_ms: 0, status: "running" });
      } else {
        const st = ev.phase === "failed" ? "failed" : "done";
        const idx = telemetry.swimlanes.findLastIndex ? telemetry.swimlanes.findLastIndex((s) => s.status === "running" && s.tool === ev.tool) : -1;
        if (idx >= 0) {
          telemetry.swimlanes[idx].duration_ms = ev.duration_ms || 1;
          telemetry.swimlanes[idx].status = st;
        } else {
          telemetry.swimlanes.push({ id: ev.id, lane, label, tool: ev.tool, started_at: ev.timestamp || "", duration_ms: ev.duration_ms || 1, status: st });
        }
      }
      if (telemetry.swimlanes.length > 36) telemetry.swimlanes.shift();
    }
    renderTelemetry();
    renderStage();
  }

  function mergeTelemetryPreservingValid(prev, next) {
    if (!next || typeof next !== "object") return prev || {};
    const prevHas = prev && (prev.machines_total != null || prev.power_mw != null || (prev.top_production && prev.top_production.length > 0) || prev.agent_x != null);
    const nextEmpty = !next.total_events && !next.total_calls && next.machines_total == null && next.power_mw == null && !(next.top_production && next.top_production.length > 0) && next.agent_x == null;
    if (prevHas && nextEmpty) return prev;
    if (!prevHas) return next;
    const out = Object.assign({}, prev);
    for (const [k, v] of Object.entries(next)) {
      if (v === null || v === undefined) continue;
      if (Array.isArray(v) && v.length === 0 && Array.isArray(prev[k]) && prev[k].length > 0) continue;
      if ((k === "total_events" || k === "total_calls" || k === "failed_calls") && v === 0 && (prev[k] || 0) > 0) continue;
      out[k] = v;
    }
    return out;
  }

  function connect() {
    if (es) { try { es.close(); } catch (_) {} }
    setConn("reconnecting", LANG === "en" ? "Connecting..." : "连接中...");
    const url = `/obs/events?filter=${filterNoise ? 1 : 0}&since=${lastEventId}`;
    es = new EventSource(url);
    es.onopen = () => setConn("live", LANG === "en" ? "LIVE" : "LIVE");
    es.addEventListener("init", (e) => {
      try {
        const snap = JSON.parse(e.data);
        if (snap.version) $("ver").textContent = "v" + snap.version;
        telemetry = mergeTelemetryPreservingValid(telemetry, snap.telemetry || {});
        if (snap.recent && snap.recent.length > 0) recent = snap.recent;
        if (snap.visual) currentVisual = snap.visual;
        if (snap.stage_2d) stage2DVisual = snap.stage_2d;
        if (recent[0] && recent[0].id > lastEventId) lastEventId = recent[0].id;
        renderTelemetry();
        renderCurrent(snap.current || recent[0]);
        renderStage();
        renderFeed();
        setConn("live", "LIVE");
      } catch (_) {}
    });
    es.addEventListener("activity", (e) => { try { applyEvent(JSON.parse(e.data)); } catch (_) {} });
    es.addEventListener("telemetry", (e) => {
      try {
        telemetry = mergeTelemetryPreservingValid(telemetry, JSON.parse(e.data));
        lastActivityMs = Date.now();
        renderTelemetry();
        renderCurrent(recent[0]);
        renderFeed();
        if (activeTab === "telemetry") renderStage();
      } catch (_) {}
    });
    es.addEventListener("heartbeat", (e) => {
      try { const d = JSON.parse(e.data); if (d.version) $("ver").textContent = "v" + d.version; } catch (_) {}
      setConn("live", "LIVE");
    });
    es.onerror = () => { setConn("reconnecting", LANG === "en" ? "Reconnecting..." : "重连中..."); };
  }

  setInterval(() => {
    const idleSec = Math.floor((Date.now() - lastActivityMs) / 1000);
    if (es && es.readyState === EventSource.OPEN && idleSec >= 120) {
      setConn("stale", LANG === "en" ? `Idle ${idleSec}s` : `静默 ${idleSec}s`);
    }
  }, 5000);

  initWebGLShaders();
  renderSwimlane();
  connect();
})();
</script>
</body>
</html>
"##;

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn make_ev(id: u64, tool: &str, narration: &str) -> StreamEvent {
        StreamEvent {
            id,
            timestamp: "20:00:00".into(),
            phase: StreamPhase::Finished,
            source: "test".into(),
            tool: tool.into(),
            category: "测试".into(),
            narration: narration.into(),
            duration_ms: 12,
            visual_kind: None,
            visual_text: None,
            visual: None,
            blueprint_string: None,
            metrics: vec![],
            telemetry: None,
        }
    }

    #[test]
    fn stream_feed_tailer_handles_partial_writes_and_truncation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("live-events.jsonl");
        let mut tailer = StreamFeedTailer::new(path.clone(), false);

        let ev1 = make_ev(101, "ai_place", "placed furnace");
        let raw1 = serde_json::to_string(&ev1).unwrap();
        let split = raw1.len() / 2;
        std::fs::write(&path, &raw1[..split]).unwrap();
        assert!(tailer.poll().is_empty());

        {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
            writeln!(f, "{}", &raw1[split..]).unwrap();
        }
        let got = tailer.poll();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].id, 101);

        let ev2 = make_ev(202, "ai_clear_area", "cleared 12 trees with extra long narration payload");
        let ev3 = make_ev(203, "scan_area_obstacles", "scanned area cleanly after rotation");
        let body = format!(
            "{}\n{}\n",
            serde_json::to_string(&ev2).unwrap(),
            serde_json::to_string(&ev3).unwrap()
        );
        std::fs::write(&path, body).unwrap();
        let got2 = tailer.poll();
        assert_eq!(got2.len(), 2);
        assert_eq!(got2[0].id, 202);
        assert_eq!(got2[1].id, 203);
    }

    #[tokio::test]
    async fn obs_overlay_serves_stage_widget_state_and_filtered_sse() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("live-events.jsonl");
        let ev_poll = make_ev(10, "ai_status", "polling status");
        let ev_build = make_ev(11, "ai_place", "placed assembler");
        std::fs::write(
            &path,
            format!(
                "{}\n{}\n",
                serde_json::to_string(&ev_poll).unwrap(),
                serde_json::to_string(&ev_build).unwrap()
            ),
        )
        .unwrap();

        let srv = spawn_obs_server("127.0.0.1", 0, Some(path), true)
            .await
            .unwrap();
        let addr = srv.addr;

        // 1. Check /obs/state?filter=1 hides ai_status noise
        let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
        s.write_all(b"GET /obs/state?filter=1 HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
        let mut resp = String::new();
        s.read_to_string(&mut resp).await.unwrap();
        assert!(resp.contains("200 OK"));
        assert!(resp.contains("ai_place"));
        assert!(!resp.contains("\"tool\":\"ai_status\""));

        // 2. Check /obs and /obs/widget default to transparent OBS overlay HTML, with ?bg=solid & ?opacity= support
        let mut s2 = tokio::net::TcpStream::connect(addr).await.unwrap();
        s2.write_all(b"GET /obs/widget?mode=hud&pos=br&lang=en&opacity=0.60 HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
        let mut resp2 = String::new();
        s2.read_to_string(&mut resp2).await.unwrap();
        assert!(resp2.contains("200 OK"));
        assert!(resp2.contains("mode-hud pos-br bg-transparent"));
        assert!(resp2.contains("--op-hi: 0.60;"));
        assert!(resp2.contains("background: transparent"));

        let mut s2b = tokio::net::TcpStream::connect(addr).await.unwrap();
        s2b.write_all(b"GET /obs?engine=html&bg=solid&shader=0 HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
        let mut resp2b = String::new();
        s2b.read_to_string(&mut resp2b).await.unwrap();
        assert!(resp2b.contains("200 OK"));
        assert!(resp2b.contains("mode-stage pos-bl bg-solid"));
        assert!(resp2b.contains("SHADER_ENABLED = false"));
        assert!(resp2b.contains("id=\"fx-webgl\""));
        assert!(resp2b.contains("id=\"swim-pane\""));

        // 2b2. Check zero-GPU Canvas 2D shader mode (`?shader=2d`) + overlay layout fallback mapping
        let mut s2e = tokio::net::TcpStream::connect(addr).await.unwrap();
        s2e.write_all(b"GET /obs?engine=html&layout=overlay&shader=2d HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
        let mut resp2e = String::new();
        s2e.read_to_string(&mut resp2e).await.unwrap();
        assert!(resp2e.contains("200 OK"));
        assert!(resp2e.contains("mode-ticker pos-bl bg-transparent"));
        assert!(resp2e.contains("SHADER_ENABLED = true"));
        assert!(resp2e.contains("SHADER_MODE = \"2d\""));
        assert!(resp2e.contains("startCanvas2DShaders"));
        assert!(resp2e.contains("createConicGradient"));

        // 2c. When Rune WASM bundle is embedded, /obs boots the Rune WASM app with real async WebGPU adapter probe
        if obs_rune_assets::OBS_RUNE_AVAILABLE {
            let mut s2c = tokio::net::TcpStream::connect(addr).await.unwrap();
            s2c.write_all(b"GET /obs?bg=solid HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .await
                .unwrap();
            let mut resp2c = String::new();
            s2c.read_to_string(&mut resp2c).await.unwrap();
            assert!(resp2c.contains("200 OK"));
            assert!(resp2c.contains("/obs/pkg/app.js"));
            assert!(resp2c.contains("/obs/pkg/app_bg.wasm"));
            assert!(resp2c.contains("requestAdapter"));
            assert!(resp2c.contains("unhandledrejection"));

            let mut s2d = tokio::net::TcpStream::connect(addr).await.unwrap();
            s2d.write_all(b"GET /obs/pkg/app_bg.wasm HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .await
                .unwrap();
            let mut raw = Vec::new();
            s2d.read_to_end(&mut raw).await.unwrap();
            let hdr_end = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
            let hdr = String::from_utf8_lossy(&raw[..hdr_end]);
            assert!(hdr.contains("200 OK"));
            assert!(hdr.contains("application/wasm"));
            assert_eq!(&raw[hdr_end + 4..hdr_end + 8], b"\0asm");
        }

        // 3. Check /obs/events streams SSE `retry: 800` + `event: init`
        let mut s3 = tokio::net::TcpStream::connect(addr).await.unwrap();
        s3.write_all(b"GET /obs/events?filter=1 HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .await
            .unwrap();
        let mut chunk = String::new();
        let mut buf = [0u8; 2048];
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        while !chunk.contains("event: init") {
            let rem = deadline.saturating_duration_since(tokio::time::Instant::now());
            assert!(!rem.is_zero(), "timed out waiting for SSE init frame; got: {chunk}");
            let n = tokio::time::timeout(rem, s3.read(&mut buf))
                .await
                .unwrap()
                .unwrap();
            assert!(n > 0, "SSE stream closed early; got: {chunk}");
            chunk.push_str(&String::from_utf8_lossy(&buf[..n]));
        }
        assert!(chunk.contains("text/event-stream"));
        assert!(chunk.contains("retry: 800"));
        assert!(chunk.contains("event: init"));

        srv.stop();
    }

    #[test]
    fn obs_hub_restart_hydration_does_not_double_count_persisted_events() {
        let dir = tempfile::tempdir().unwrap();
        let feed_path = dir.path().join("live-events.jsonl");
        let cache_path = ObsHub::telemetry_cache_path(&feed_path);

        let ev1 = make_ev(100, "ai_place", "placed belt 1");
        let ev2 = make_ev(101, "ai_place", "placed belt 2");
        let ev3 = make_ev(102, "ai_place", "placed belt 3");
        std::fs::write(
            &feed_path,
            format!(
                "{}\n{}\n{}\n",
                serde_json::to_string(&ev1).unwrap(),
                serde_json::to_string(&ev2).unwrap(),
                serde_json::to_string(&ev3).unwrap(),
            ),
        )
        .unwrap();

        let mut persisted_state = LiveTelemetryState::default();
        persisted_state.total_events = 2;
        persisted_state.total_calls = 2;
        persisted_state.machines_total = Some(428);
        persisted_state.machines_working = Some(79);
        let persisted = PersistedObsTelemetry {
            last_event_id: 101,
            telemetry: persisted_state,
        };
        std::fs::write(&cache_path, serde_json::to_vec(&persisted).unwrap()).unwrap();

        let hub = ObsHub::new(feed_path, true);
        let snap = hub.snapshot(true);
        // Only ev3 (id=102 > 101) should increment telemetry counters; ev1 & ev2 populate recent list without double-counting
        assert_eq!(snap.telemetry.total_calls, 3);
        assert_eq!(snap.telemetry.total_events, 3);
        assert_eq!(snap.telemetry.machines_working, Some(79));
        assert_eq!(snap.recent.len(), 3);
    }
}
