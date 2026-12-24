//! Built-in auto-reconnecting OBS Browser Source HTTP + SSE overlay server.
//!
//! Reads `live-events.jsonl` in-process via `StreamFeedTailer` (ZERO extra RCON load)
//! and serves:
//! - `GET /obs`        — Full Livestream Stage (2D SVG Blueprint/Map/Health/BOM/Helmod + live feed)
//! - `GET /obs/widget` — Transparent OBS Compact Widget (`?mode=hud|card|ticker&pos=bl|br|tl|tr&lang=zh|en&filter=1`)
//! - `GET /obs/events` — Auto-reconnecting Server-Sent Events stream (`retry: 800`, 10s heartbeat, `?filter=1`)
//! - `GET /obs/state`  — JSON state snapshot (version, current event, visual, recent history, KPIs)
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
use axum::extract::State;
use axum::http::{HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use futures_core::Stream;
use serde::Serialize;
use serde_json::json;
use tokio::sync::{broadcast, mpsc, oneshot};

use crate::error::{Error, Result};
use crate::stream_feed::{
    StreamEvent, StreamFeedTailer, StreamPhase, VisualPayload, is_polling_noise,
    live_events_path, read_recent_events,
};

const MAX_HISTORY: usize = 80;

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
    pub recent: Vec<StreamEvent>,
    pub kpis: ObsKpis,
}

struct ObsHub {
    filter_noise_default: bool,
    state: RwLock<ObsInner>,
    tx: broadcast::Sender<StreamEvent>,
}

#[derive(Default)]
struct ObsInner {
    current: Option<StreamEvent>,
    visual: Option<VisualPayload>,
    visual_kind: Option<String>,
    recent: VecDeque<StreamEvent>,
    kpis: ObsKpis,
}

impl ObsHub {
    fn new(feed_path: PathBuf, filter_noise_default: bool) -> Arc<Self> {
        let (tx, _) = broadcast::channel(256);
        let mut inner = ObsInner::default();
        for ev in read_recent_events(&feed_path, MAX_HISTORY) {
            inner.ingest(ev);
        }
        Arc::new(Self {
            filter_noise_default,
            state: RwLock::new(inner),
            tx,
        })
    }

    fn ingest(&self, ev: StreamEvent) {
        if let Ok(mut g) = self.state.write() {
            g.ingest(ev.clone());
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
        ObsStateSnapshot {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            filter_noise_default: self.filter_noise_default,
            current,
            visual: g.visual.clone(),
            visual_kind: g.visual_kind.clone(),
            recent,
            kpis: g.kpis.clone(),
        }
    }
}

impl ObsInner {
    fn ingest(&mut self, ev: StreamEvent) {
        self.kpis.total_events += 1;
        self.kpis.last_tool = Some(ev.tool.clone());
        self.kpis.last_timestamp = Some(ev.timestamp.clone());
        if ev.phase != StreamPhase::Started {
            self.kpis.total_calls += 1;
            self.kpis.last_duration_ms = Some(ev.duration_ms);
            if ev.phase == StreamPhase::Failed {
                self.kpis.failed_calls += 1;
            }
        }
        if let Some(ref vis) = ev.visual {
            if let VisualPayload::Health(h) = vis {
                self.kpis.machines_working = Some(h.working);
                self.kpis.machines_total = Some(h.total);
                self.kpis.machines_stalled = Some(h.stalled);
                self.kpis.damaged_count = Some(h.damaged);
                self.kpis.power_warnings = Some(h.power_warnings);
            }
            // Keep rich visual stage sticky when polling events emit trivial summaries
            let replace_visual = !matches!(vis, VisualPayload::Summary { .. })
                || !is_polling_noise(&ev.tool)
                || self.visual.is_none();
            if replace_visual {
                self.visual = Some(vis.clone());
                self.visual_kind = ev.visual_kind.clone();
            }
        }
        if ev.tool == "factorio_status" && ev.phase == StreamPhase::Finished {
            for (k, v) in &ev.metrics {
                if k == "版本" {
                    self.kpis.game_version = Some(v.clone());
                } else if k == "游玩时长" {
                    self.kpis.play_time = Some(v.clone());
                }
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
    let default_mode = q.get("mode").map(String::as_str).unwrap_or("stage");
    let pos = q.get("pos").map(String::as_str).unwrap_or("bl");
    let lang = q.get("lang").map(String::as_str).unwrap_or("zh");
    let filter = parse_bool_param(&q, "filter", hub.filter_noise_default);
    render_html(default_mode, pos, lang, filter)
}

async fn handle_widget_html(State(hub): State<Arc<ObsHub>>, uri: Uri) -> Response {
    let q = parse_query(&uri);
    let mode = q.get("mode").map(String::as_str).unwrap_or("hud");
    let pos = q.get("pos").map(String::as_str).unwrap_or("bl");
    let lang = q.get("lang").map(String::as_str).unwrap_or("zh");
    let filter = parse_bool_param(&q, "filter", hub.filter_noise_default);
    render_html(mode, pos, lang, filter)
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
        // Tell browser EventSource to reconnect rapidly (<1s) after any hot-upgrade or restart!
        if tx.send("retry: 800\n\n".into()).is_err() {
            return;
        }
        if let Ok(init_json) = serde_json::to_string(&snap) {
            let msg = format!("event: init\ndata: {init_json}\n\n");
            if tx.send(msg).is_err() {
                return;
            }
        }
        // Replay any missed recent events after `since_id` (chronological order)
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
                            if filter_noise && is_polling_noise(&ev.tool) {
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

    // Background tailer task reading `live-events.jsonl` safely across rotations/truncations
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

fn render_html(mode: &str, pos: &str, lang: &str, filter_noise: bool) -> Response {
    let mode = sanitize_token(mode, &["stage", "hud", "card", "ticker"], "stage");
    let pos = sanitize_token(pos, &["bl", "br", "tl", "tr"], "bl");
    let lang = sanitize_token(lang, &["zh", "en"], "zh");
    let html = OBS_HTML_TEMPLATE
        .replace("__MODE__", &mode)
        .replace("__POS__", &pos)
        .replace("__LANG__", &lang)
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
<title>Factorio MCP · OBS Live Stage</title>
<style>
:root {
  --bg: rgba(16, 18, 23, 0.90);
  --panel: rgba(24, 27, 34, 0.92);
  --border: rgba(235, 160, 52, 0.34);
  --accent: #f2a43a;
  --accent-soft: rgba(242, 164, 58, 0.16);
  --ok: #46d17c;
  --warn: #f5b942;
  --err: #ff5c5c;
  --text: #eef1f6;
  --muted: #98a2b3;
  --mono: "JetBrains Mono", "SFMono-Regular", Menlo, Consolas, monospace;
  --sans: "Inter", "PingFang SC", "Noto Sans CJK SC", system-ui, -apple-system, sans-serif;
}
* { box-sizing: border-box; }
html, body {
  margin: 0; padding: 0; width: 100%; height: 100%;
  background: transparent; color: var(--text);
  font-family: var(--sans); overflow: hidden;
  -webkit-font-smoothing: antialiased;
}
body.mode-stage { background: #101217; }
.wrap { width: 100%; height: 100%; display: flex; flex-direction: column; padding: 12px; gap: 10px; }
body.mode-hud .wrap, body.mode-card .wrap, body.mode-ticker .wrap {
  position: fixed; inset: 0; pointer-events: none; padding: 16px;
  justify-content: flex-end; align-items: flex-start;
}
body.pos-br .wrap { justify-content: flex-end; align-items: flex-end; }
body.pos-tl .wrap { justify-content: flex-start; align-items: flex-start; }
body.pos-tr .wrap { justify-content: flex-start; align-items: flex-end; }

.card {
  background: var(--bg); border: 1px solid var(--border);
  border-radius: 12px; backdrop-filter: blur(8px);
  box-shadow: 0 10px 28px rgba(0,0,0,0.45);
  overflow: hidden; pointer-events: auto;
}
body.mode-hud .card { width: 420px; max-width: calc(100vw - 32px); }
body.mode-card .card { width: 520px; max-width: calc(100vw - 32px); }
body.mode-ticker .card { width: 760px; max-width: calc(100vw - 32px); }
body.mode-stage .card { flex: 1; display: flex; flex-direction: column; min-height: 0; }

.hdr {
  display: flex; align-items: center; justify-content: space-between; gap: 10px;
  padding: 9px 13px; background: rgba(255, 174, 52, 0.08);
  border-bottom: 1px solid rgba(255,255,255,0.08);
}
.brand { display: flex; align-items: center; gap: 8px; font-weight: 700; font-size: 13px; letter-spacing: 0.2px; }
.dot { width: 9px; height: 9px; border-radius: 50%; background: var(--ok); box-shadow: 0 0 8px var(--ok); flex-shrink: 0; }
.dot.reconnecting { background: var(--warn); box-shadow: 0 0 8px var(--warn); animation: pulse 1s infinite; }
.dot.stale { background: var(--err); box-shadow: 0 0 8px var(--err); }
@keyframes pulse { 0%,100% { opacity: 1; } 50% { opacity: 0.35; } }
.ver { font-family: var(--mono); font-size: 11px; color: var(--accent); background: var(--accent-soft); padding: 2px 6px; border-radius: 5px; }
.hdr-right { display: flex; align-items: center; gap: 8px; font-size: 11px; color: var(--muted); font-family: var(--mono); }
.btn {
  border: 1px solid rgba(255,255,255,0.16); background: rgba(255,255,255,0.06);
  color: var(--text); font-size: 11px; padding: 2px 7px; border-radius: 5px; cursor: pointer;
}
.btn.active { border-color: var(--accent); color: var(--accent); background: var(--accent-soft); }

.kpis {
  display: flex; flex-wrap: wrap; gap: 6px; padding: 7px 13px;
  border-bottom: 1px solid rgba(255,255,255,0.06); font-size: 11px; font-family: var(--mono);
}
.kpi { background: rgba(255,255,255,0.05); padding: 3px 8px; border-radius: 6px; color: var(--text); }
.kpi span { color: var(--muted); margin-right: 4px; }

.now-box { padding: 10px 13px; border-bottom: 1px solid rgba(255,255,255,0.06); }
.now-meta { display: flex; align-items: center; gap: 8px; font-size: 11px; margin-bottom: 4px; }
.cat { background: var(--accent-soft); color: var(--accent); padding: 2px 7px; border-radius: 5px; font-weight: 600; }
.tool { font-family: var(--mono); color: var(--muted); }
.phase-ok { color: var(--ok); }
.phase-run { color: var(--warn); }
.phase-err { color: var(--err); }
.narration { font-size: 14px; line-height: 1.42; font-weight: 600; color: #fff; }
.metrics { display: flex; flex-wrap: wrap; gap: 6px; margin-top: 7px; font-size: 11px; font-family: var(--mono); }
.mchip { background: rgba(255,255,255,0.06); padding: 2px 7px; border-radius: 5px; color: #d5dce6; }

.stage-grid { display: grid; grid-template-columns: 1.35fr 1fr; gap: 10px; padding: 10px 13px; flex: 1; min-height: 0; }
body.mode-hud .stage-grid { display: block; padding: 8px 13px 10px; }
body.mode-card .stage-grid { display: flex; flex-direction: column; gap: 8px; padding: 9px 13px 11px; }
body.mode-ticker .stage-grid, body.mode-ticker .kpis { display: none; }

.visual-pane {
  background: var(--panel); border: 1px solid rgba(255,255,255,0.07);
  border-radius: 9px; padding: 9px; display: flex; flex-direction: column; min-height: 150px; overflow: hidden;
}
body.mode-hud .visual-pane { display: none; }
body.mode-card .visual-pane { height: 185px; }
.pane-title { font-size: 11px; color: var(--muted); text-transform: uppercase; letter-spacing: 0.5px; margin-bottom: 6px; display: flex; justify-content: space-between; }
.visual-canvas { flex: 1; display: flex; align-items: center; justify-content: center; overflow: hidden; min-height: 0; }
.visual-canvas svg { width: 100%; height: 100%; max-height: 100%; }

.feed-pane {
  display: flex; flex-direction: column; min-height: 0; overflow: hidden;
  background: var(--panel); border: 1px solid rgba(255,255,255,0.07); border-radius: 9px; padding: 8px 10px;
}
body.mode-hud .feed-pane { background: transparent; border: none; padding: 0; }
.feed-list { overflow-y: auto; flex: 1; display: flex; flex-direction: column; gap: 5px; }
body.mode-hud .feed-list { max-height: 175px; }
body.mode-card .feed-list { max-height: 150px; }
.row { display: flex; align-items: baseline; gap: 7px; font-size: 12px; line-height: 1.35; padding: 3px 5px; border-radius: 5px; background: rgba(255,255,255,0.03); }
.row-ts { font-family: var(--mono); font-size: 10px; color: var(--muted); flex-shrink: 0; }
.row-tool { font-family: var(--mono); font-size: 11px; color: var(--accent); flex-shrink: 0; }
.row-txt { color: #dde3ec; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; flex: 1; }
.row-ms { font-family: var(--mono); font-size: 10px; color: var(--muted); flex-shrink: 0; }
.kv-grid { width: 100%; display: grid; grid-template-columns: auto 1fr; gap: 5px 10px; font-size: 12px; align-self: flex-start; }
.kv-k { color: var(--muted); font-family: var(--mono); }
.kv-v { color: var(--text); word-break: break-word; }
</style>
</head>
<body class="mode-__MODE__ pos-__POS__">
<div class="wrap">
  <div class="card">
    <div class="hdr">
      <div class="brand">
        <span id="dot" class="dot reconnecting"></span>
        <span id="brand-title">Factorio MCP · 直播演出看板</span>
        <span id="ver" class="ver">v__VERSION__</span>
      </div>
      <div class="hdr-right">
        <span id="conn-txt">连接中...</span>
        <button id="filter-btn" class="btn" title="隐藏高频轮询噪声">过滤轮询</button>
      </div>
    </div>
    <div id="kpis" class="kpis"></div>
    <div class="now-box">
      <div class="now-meta">
        <span id="now-cat" class="cat">待命</span>
        <span id="now-tool" class="tool">idle</span>
        <span id="now-phase" class="phase-ok"></span>
        <span id="now-ts" class="row-ts" style="margin-left:auto"></span>
      </div>
      <div id="now-narration" class="narration">等待 Factorio MCP 实时活动事件...</div>
      <div id="now-metrics" class="metrics"></div>
    </div>
    <div class="stage-grid">
      <div class="visual-pane">
        <div class="pane-title"><span id="vis-title">2D 视觉演出舞台</span><span id="vis-sub"></span></div>
        <div id="vis-canvas" class="visual-canvas">
          <span style="color:var(--muted);font-size:12px">等待蓝图 / 战术地图 / 工厂体检事件...</span>
        </div>
      </div>
      <div class="feed-pane">
        <div class="pane-title"><span id="feed-title">实时操作流</span><span id="feed-count"></span></div>
        <div id="feed-list" class="feed-list"></div>
      </div>
    </div>
  </div>
</div>
<script>
(() => {
  const MODE = "__MODE__";
  const LANG = "__LANG__";
  let filterNoise = __FILTER__;
  let es = null;
  let lastEventId = 0;
  let lastActivityMs = Date.now();
  let recent = [];
  let kpis = {};

  const $ = (id) => document.getElementById(id);
  const esc = (s) => String(s ?? "").replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", "\"": "&quot;" }[c]));

  if (LANG === "en") {
    $("brand-title").textContent = MODE === "stage" ? "Factorio MCP · Live Stage" : "Factorio MCP · Live HUD";
    $("vis-title").textContent = "2D Visual Stage";
    $("feed-title").textContent = "Activity Feed";
    $("filter-btn").textContent = "Filter Polling";
  } else if (MODE !== "stage") {
    $("brand-title").textContent = "Factorio MCP · OBS 挂件";
  }

  function updateFilterBtn() {
    $("filter-btn").classList.toggle("active", filterNoise);
  }
  updateFilterBtn();
  $("filter-btn").addEventListener("click", () => {
    filterNoise = !filterNoise;
    updateFilterBtn();
    connect();
  });

  function setConn(state, text) {
    const d = $("dot");
    d.className = "dot" + (state === "live" ? "" : state === "stale" ? " stale" : " reconnecting");
    $("conn-txt").textContent = text;
  }

  function renderKpis() {
    const chips = [];
    if (kpis.game_version) chips.push(["Factorio", kpis.game_version]);
    if (kpis.machines_total != null) chips.push([LANG === "en" ? "Machines" : "运行/总计", `${kpis.machines_working ?? 0}/${kpis.machines_total}`]);
    if (kpis.damaged_count) chips.push([LANG === "en" ? "Damaged" : "受损", String(kpis.damaged_count)]);
    if (kpis.total_calls != null) {
      const okRate = kpis.total_calls > 0 ? (((kpis.total_calls - (kpis.failed_calls || 0)) / kpis.total_calls) * 100).toFixed(1) + "%" : "100%";
      chips.push([LANG === "en" ? "Calls" : "调用", `${kpis.total_calls} (${okRate})`]);
    }
    if (kpis.last_duration_ms != null) chips.push(["Latency", `${kpis.last_duration_ms} ms`]);
    $("kpis").innerHTML = chips.map(([k, v]) => `<div class="kpi"><span>${esc(k)}</span>${esc(v)}</div>`).join("");
  }

  function renderCurrent(ev) {
    if (!ev) return;
    $("now-cat").textContent = ev.category || "MCP";
    $("now-tool").textContent = ev.tool || "";
    $("now-ts").textContent = ev.timestamp || "";
    const pEl = $("now-phase");
    if (ev.phase === "started") { pEl.textContent = "● RUN"; pEl.className = "phase-run"; }
    else if (ev.phase === "failed") { pEl.textContent = "✕ ERR"; pEl.className = "phase-err"; }
    else { pEl.textContent = `✓ ${ev.duration_ms || 0}ms`; pEl.className = "phase-ok"; }
    $("now-narration").textContent = ev.narration || "";
    const ms = Array.isArray(ev.metrics) ? ev.metrics : [];
    $("now-metrics").innerHTML = ms.slice(0, 5).map(([k, v]) => `<span class="mchip">${esc(k)}: ${esc(v)}</span>`).join("");
  }

  function renderFeed() {
    const limit = MODE === "stage" ? 30 : 6;
    $("feed-count").textContent = `${recent.length}`;
    $("feed-list").innerHTML = recent.slice(0, limit).map((ev) => {
      const cls = ev.phase === "failed" ? "phase-err" : "phase-ok";
      return `<div class="row"><span class="row-ts">${esc(ev.timestamp)}</span><span class="row-tool">${esc(ev.tool)}</span><span class="row-txt">${esc(ev.narration)}</span><span class="row-ms ${cls}">${ev.duration_ms || 0}ms</span></div>`;
    }).join("");
  }

  function entityColor(name) {
    if (!name) return "#7c8899";
    if (name.includes("belt") || name.includes("splitter")) return "#f2b84b";
    if (name.includes("inserter")) return "#56b4ff";
    if (name.includes("assembling") || name.includes("chemical")) return "#4fa3e3";
    if (name.includes("furnace") || name.includes("boiler")) return "#e67e45";
    if (name.includes("pole") || name.includes("substation")) return "#9dd9f3";
    if (name.includes("turret")) return "#eb5757";
    if (name.includes("pipe") || name.includes("pump")) return "#4fd1c5";
    return "#9aa4b2";
  }

  const MAP_COLORS = {
    "~": "#1f5f99", "i": "#6fa3c7", "c": "#d97a41", "k": "#2a2d34",
    "s": "#a89d8a", "o": "#b14fd9", "t": "#2f6e3f", ">": "#f2b84b",
    "<": "#f2b84b", "^": "#f2b84b", "v": "#f2b84b", "A": "#4fa3e3",
    "B": "#e67e45", "@": "#3ef3c6", "?": "#0b0d11", ".": "#2c3128"
  };

  function renderVisual(vis) {
    const el = $("vis-canvas");
    if (!vis || !vis.kind) return;
    if (vis.kind === "blueprint") {
      const w = Math.max(1, vis.width || 1), h = Math.max(1, vis.height || 1);
      $("vis-sub").textContent = `${vis.label || "Blueprint"} · ${w}×${h}`;
      const rects = (vis.entities || []).map((e) =>
        `<rect x="${e.x}" y="${e.y}" width="${Math.max(0.6, e.w - 0.12)}" height="${Math.max(0.6, e.h - 0.12)}" rx="0.15" fill="${entityColor(e.name)}" stroke="#101217" stroke-width="0.08"/>`
      ).join("");
      el.innerHTML = `<svg viewBox="-0.5 -0.5 ${w + 1} ${h + 1}" preserveAspectRatio="xMidYMid meet">${rects}</svg>`;
    } else if (vis.kind === "map") {
      const rows = vis.rows || [];
      const h = rows.length || 1, w = (rows[0] || "").length || 1;
      $("vis-sub").textContent = `${vis.surface || "nauvis"} · ${w}×${h}`;
      let cells = "";
      for (let y = 0; y < h; y++) {
        const row = rows[y];
        for (let x = 0; x < row.length; x++) {
          const ch = row[x];
          const col = MAP_COLORS[ch] || "#5a6370";
          cells += `<rect x="${x}" y="${y}" width="1" height="1" fill="${col}"/>`;
        }
      }
      el.innerHTML = `<svg viewBox="0 0 ${w} ${h}" preserveAspectRatio="xMidYMid meet" shape-rendering="crispEdges">${cells}</svg>`;
    } else if (vis.kind === "health") {
      $("vis-sub").textContent = `${vis.surface || "nauvis"} · ${vis.working}/${vis.total}`;
      const rows = (vis.issues || []).map(([k, n]) => `<div class="kv-k">${esc(k)}</div><div class="kv-v">${n}</div>`).join("");
      el.innerHTML = `<div class="kv-grid"><div class="kv-k">working</div><div class="kv-v" style="color:var(--ok)">${vis.working}/${vis.total}</div><div class="kv-k">stalled</div><div class="kv-v" style="color:var(--warn)">${vis.stalled}</div><div class="kv-k">damaged</div><div class="kv-v" style="color:${vis.damaged ? "var(--err)" : "var(--ok)"}">${vis.damaged}</div>${rows}</div>`;
    } else if (vis.kind === "summary") {
      $("vis-sub").textContent = "";
      const rows = (vis.items || []).slice(0, 8).map(([k, v]) => `<div class="kv-k">${esc(k)}</div><div class="kv-v">${esc(v)}</div>`).join("");
      el.innerHTML = `<div class="kv-grid">${rows}</div>`;
    } else if (vis.kind === "bom") {
      $("vis-sub").textContent = vis.ready ? "READY" : "SHORTAGE";
      const rows = (vis.missing || []).slice(0, 8).map((r) => `<div class="kv-k">${esc(r.item)}</div><div class="kv-v" style="color:var(--warn)">-${r.shortage} (${r.available}/${r.required})</div>`).join("");
      el.innerHTML = `<div class="kv-grid">${rows || `<div class="kv-k">BOM</div><div class="kv-v" style="color:var(--ok)">All items ready</div>`}</div>`;
    } else if (vis.kind === "helmod") {
      $("vis-sub").textContent = `${vis.model_id} · ${(vis.total_power_kw || 0).toFixed(1)} kW`;
      const rows = (vis.recipes || []).slice(0, 8).map((r) => `<div class="kv-k">${esc(r.name)}</div><div class="kv-v">${r.count.toFixed(1)}× ${esc(r.machine)}</div>`).join("");
      el.innerHTML = `<div class="kv-grid">${rows}</div>`;
    }
  }

  function applyEvent(ev) {
    lastActivityMs = Date.now();
    if (ev.id && ev.id > lastEventId) lastEventId = ev.id;
    renderCurrent(ev);
    if (ev.visual) renderVisual(ev.visual);
    if (ev.phase !== "started") {
      kpis.total_calls = (kpis.total_calls || 0) + 1;
      if (ev.phase === "failed") kpis.failed_calls = (kpis.failed_calls || 0) + 1;
      kpis.last_duration_ms = ev.duration_ms;
      recent.unshift(ev);
      if (recent.length > 60) recent.length = 60;
      renderFeed();
      renderKpis();
    }
  }

  function connect() {
    if (es) { try { es.close(); } catch (_) {} }
    setConn("reconnecting", LANG === "en" ? "Connecting..." : "连接中...");
    const url = `/obs/events?filter=${filterNoise ? 1 : 0}&since=${lastEventId}`;
    es = new EventSource(url);
    es.onopen = () => setConn("live", LANG === "en" ? "LIVE" : "实时已连");
    es.addEventListener("init", (e) => {
      try {
        const snap = JSON.parse(e.data);
        if (snap.version) $("ver").textContent = "v" + snap.version;
        kpis = snap.kpis || {};
        recent = snap.recent || [];
        if (recent[0] && recent[0].id > lastEventId) lastEventId = recent[0].id;
        renderKpis();
        renderCurrent(snap.current || recent[0]);
        if (snap.visual) renderVisual(snap.visual);
        renderFeed();
        setConn("live", LANG === "en" ? "LIVE" : "实时已连");
      } catch (_) {}
    });
    es.addEventListener("activity", (e) => {
      try { applyEvent(JSON.parse(e.data)); } catch (_) {}
    });
    es.addEventListener("heartbeat", (e) => {
      try {
        const d = JSON.parse(e.data);
        if (d.version) $("ver").textContent = "v" + d.version;
      } catch (_) {}
      setConn("live", LANG === "en" ? "LIVE" : "实时已连");
    });
    es.onerror = () => {
      setConn("reconnecting", LANG === "en" ? "Reconnecting..." : "断线重连中...");
    };
  }

  setInterval(() => {
    const idleSec = Math.floor((Date.now() - lastActivityMs) / 1000);
    if (es && es.readyState === EventSource.OPEN && idleSec >= 120) {
      setConn("stale", LANG === "en" ? `Idle ${idleSec}s` : `静默 ${idleSec}s`);
    }
  }, 5000);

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
        }
    }

    #[test]
    fn stream_feed_tailer_handles_partial_writes_and_truncation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("live-events.jsonl");
        let mut tailer = StreamFeedTailer::new(path.clone(), false);

        // Write partial line without trailing newline: should NOT be emitted or skipped
        let ev1 = make_ev(101, "ai_place", "placed furnace");
        let raw1 = serde_json::to_string(&ev1).unwrap();
        let split = raw1.len() / 2;
        std::fs::write(&path, &raw1[..split]).unwrap();
        assert!(tailer.poll().is_empty());

        // Finish the line with newline -> now emitted cleanly
        {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
            writeln!(f, "{}", &raw1[split..]).unwrap();
        }
        let got = tailer.poll();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].id, 101);

        // Truncate and immediately refill to LARGER than previous size -> head fingerprint detects rotation!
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

        // 2. Check /obs/widget returns transparent OBS HTML
        let mut s2 = tokio::net::TcpStream::connect(addr).await.unwrap();
        s2.write_all(b"GET /obs/widget?mode=hud&pos=br&lang=en HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
        let mut resp2 = String::new();
        s2.read_to_string(&mut resp2).await.unwrap();
        assert!(resp2.contains("200 OK"));
        assert!(resp2.contains("mode-hud pos-br"));
        assert!(resp2.contains("background: transparent"));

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
}
