//! JSON-RPC 2.0 MCP server (stdio + Streamable HTTP transports).

use std::sync::Arc;

use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::IntoResponse;
use axum::routing::post;
use serde_json::{Map, Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{Mutex, oneshot};
use tokio::task::JoinSet;
use uuid::Uuid;

use crate::error::{Error, Result};
use crate::tools::{FactorioService, INSTRUCTIONS};

const SKILL_GUIDE_MD: &str = include_str!("../../../skills/factorio-autonomous-engineer/SKILL.md");
const CODE_MODE_SDK_MD: &str =
    include_str!("../../../skills/factorio-autonomous-engineer/references/code-mode-sdk.md");

const SUPPORTED_PROTOCOLS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

fn jsonrpc_ok(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result,
    })
}

fn jsonrpc_err(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message.into(),
        }
    })
}

/// Handle a single MCP JSON-RPC 2.0 message. Returns `None` for notifications.
pub async fn handle_rpc_message(
    svc: &FactorioService,
    source: &str,
    msg: Value,
) -> Option<Value> {
    let Some(obj) = msg.as_object() else {
        return Some(jsonrpc_err(Value::Null, -32600, "Invalid Request"));
    };
    let id = obj.get("id").cloned();
    let Some(method) = obj.get("method").and_then(Value::as_str) else {
        return id.map(|id| jsonrpc_err(id, -32600, "Missing method"));
    };
    let params = obj.get("params").cloned().unwrap_or_else(|| json!({}));

    // Notifications (no `id`) receive no response.
    let id = id?;

    let resp = match method {
        "initialize" => {
            let requested = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or("2025-03-26");
            let version = if SUPPORTED_PROTOCOLS.contains(&requested) {
                requested
            } else {
                "2025-03-26"
            };
            jsonrpc_ok(
                id,
                json!({
                    "protocolVersion": version,
                    "capabilities": {
                        "tools": { "listChanged": false },
                        "prompts": { "listChanged": false },
                        "resources": { "listChanged": false }
                    },
                    "serverInfo": {
                        "name": "factorio",
                        "version": env!("CARGO_PKG_VERSION"),
                    },
                    "instructions": INSTRUCTIONS,
                }),
            )
        }
        "ping" => jsonrpc_ok(id, json!({})),
        "tools/list" => {
            let tools: Vec<Value> = svc
                .visible_tools()
                .into_iter()
                .map(|t| {
                    json!({
                        "name": t.name,
                        "title": t.title,
                        "description": t.description,
                        "inputSchema": t.input_schema,
                        "annotations": {
                            "title": t.title,
                            "readOnlyHint": t.read_only_hint,
                            "destructiveHint": t.destructive_hint,
                            "openWorldHint": false
                        }
                    })
                })
                .collect();
            jsonrpc_ok(id, json!({ "tools": tools }))
        }
        "tools/call" => {
            let Some(tool_name) = params.get("name").and_then(Value::as_str) else {
                return Some(jsonrpc_err(id, -32602, "Missing tool name"));
            };
            let tool_args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            match svc.call_tool(source, tool_name, tool_args).await {
                Ok(out) => jsonrpc_ok(
                    id,
                    json!({
                        "content": out.to_mcp_content(),
                        "isError": false,
                    }),
                ),
                Err(e) => jsonrpc_ok(
                    id,
                    json!({
                        "content": [{ "type": "text", "text": e.to_string() }],
                        "isError": true,
                    }),
                ),
            }
        }
        "prompts/list" => jsonrpc_ok(id, json!({ "prompts": FactorioService::prompts_list() })),
        "prompts/get" => {
            let Some(pname) = params.get("name").and_then(Value::as_str) else {
                return Some(jsonrpc_err(id, -32602, "Missing prompt name"));
            };
            let pargs = params
                .get("arguments")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_else(Map::new);
            match FactorioService::get_prompt(pname, &pargs) {
                Ok(res) => jsonrpc_ok(id, res),
                Err(e) => jsonrpc_err(id, -32602, e.to_string()),
            }
        }
        "resources/list" => jsonrpc_ok(
            id,
            json!({
                "resources": [
                    {
                        "uri": "factorio://guide/autonomous-engineer",
                        "name": "factorio-autonomous-engineer",
                        "title": "Factorio Autonomous Engineer Playbook (SKILL.md)",
                        "description": "Complete fair-play operational playbook for AI agents: AI Engineer Companion (ai_*), code_mode Rhai recipes, inserter orientation rules, and phase-by-phase progression without pixel/keyboard hacks.",
                        "mimeType": "text/markdown"
                    },
                    {
                        "uri": "factorio://guide/code-mode-sdk",
                        "name": "code-mode-sdk",
                        "title": "code_mode Sandboxed Rhai SDK Reference",
                        "description": "Quick reference of every Rhai SDK function and syntax rule inside code_mode.",
                        "mimeType": "text/markdown"
                    }
                ]
            }),
        ),
        "resources/read" => {
            let Some(uri) = params.get("uri").and_then(Value::as_str) else {
                return Some(jsonrpc_err(id, -32602, "Missing resource uri"));
            };
            match uri {
                "factorio://guide/autonomous-engineer" => jsonrpc_ok(
                    id,
                    json!({
                        "contents": [{
                            "uri": uri,
                            "mimeType": "text/markdown",
                            "text": SKILL_GUIDE_MD
                        }]
                    }),
                ),
                "factorio://guide/code-mode-sdk" => jsonrpc_ok(
                    id,
                    json!({
                        "contents": [{
                            "uri": uri,
                            "mimeType": "text/markdown",
                            "text": CODE_MODE_SDK_MD
                        }]
                    }),
                ),
                other => jsonrpc_err(id, -32602, format!("Unknown resource URI: {other}")),
            }
        }
        "resources/templates/list" => jsonrpc_ok(id, json!({ "resourceTemplates": [] })),
        other => jsonrpc_err(id, -32601, format!("Method not found: {other}")),
    };
    Some(resp)
}

async fn handle_batch_concurrent(
    svc: &Arc<FactorioService>,
    source: &'static str,
    batch: Vec<Value>,
) -> Option<Value> {
    let mut set = JoinSet::new();
    for (idx, item) in batch.into_iter().enumerate() {
        let svc_c = svc.clone();
        set.spawn(async move { (idx, handle_rpc_message(&svc_c, source, item).await) });
    }
    let mut indexed = Vec::new();
    while let Some(res) = set.join_next().await {
        if let Ok((idx, Some(reply))) = res {
            indexed.push((idx, reply));
        }
    }
    if indexed.is_empty() {
        return None;
    }
    indexed.sort_by_key(|(idx, _)| *idx);
    Some(Value::Array(indexed.into_iter().map(|(_, v)| v).collect()))
}

/// Serve MCP over stdin/stdout (newline-delimited JSON-RPC 2.0) with true concurrent request dispatch.
///
/// Spawns each incoming JSON-RPC request/batch onto its own Tokio task so parallel tool calls
/// (e.g., offline blueprints + cached reads + live Factorio queries) never block head-of-line.
pub async fn serve_stdio(svc: Arc<FactorioService>) -> Result<()> {
    let stdin = tokio::io::stdin();
    let stdout = Arc::new(Mutex::new(tokio::io::stdout()));
    let mut reader = BufReader::new(stdin);
    let mut line = String::new();
    let mut in_flight: JoinSet<()> = JoinSet::new();

    loop {
        line.clear();
        let n = reader.read_line(&mut line).await?;
        if n == 0 {
            break;
        }
        // Reap any already-completed tasks so JoinSet never grows unbounded.
        while in_flight.try_join_next().is_some() {}

        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let parsed: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(e) => {
                let err = jsonrpc_err(Value::Null, -32700, format!("Parse error: {e}"));
                let out = format!("{}\n", serde_json::to_string(&err)?);
                let mut guard = stdout.lock().await;
                guard.write_all(out.as_bytes()).await?;
                guard.flush().await?;
                continue;
            }
        };

        let svc_c = svc.clone();
        let stdout_c = stdout.clone();
        in_flight.spawn(async move {
            let response = if let Some(batch) = parsed.as_array() {
                handle_batch_concurrent(&svc_c, "stdio", batch.clone()).await
            } else {
                handle_rpc_message(&svc_c, "stdio", parsed).await
            };
            if let Some(reply) = response
                && let Ok(text) = serde_json::to_string(&reply)
            {
                let out = format!("{text}\n");
                let mut guard = stdout_c.lock().await;
                let _ = guard.write_all(out.as_bytes()).await;
                let _ = guard.flush().await;
            }
        });
    }

    // Drain any in-flight requests cleanly before closing stdin/stdout session.
    while in_flight.join_next().await.is_some() {}
    svc.close().await;
    Ok(())
}

async fn http_mcp_post(
    State(svc): State<Arc<FactorioService>>,
    headers: HeaderMap,
    body: String,
) -> impl IntoResponse {
    let session_id = headers
        .get("mcp-session-id")
        .and_then(|v| v.to_str().ok())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| Uuid::new_v4().to_string());

    let mut resp_headers = HeaderMap::new();
    if let Ok(hv) = HeaderValue::from_str(&session_id) {
        resp_headers.insert("mcp-session-id", hv);
    }
    resp_headers.insert(
        axum::http::header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );

    let parsed: Value = match serde_json::from_str(body.trim()) {
        Ok(v) => v,
        Err(e) => {
            let err = jsonrpc_err(Value::Null, -32700, format!("Parse error: {e}"));
            return (
                StatusCode::BAD_REQUEST,
                resp_headers,
                serde_json::to_string(&err).unwrap_or_default(),
            );
        }
    };

    let reply = if let Some(batch) = parsed.as_array() {
        handle_batch_concurrent(&svc, "http", batch.clone()).await
    } else {
        handle_rpc_message(&svc, "http", parsed).await
    };

    match reply {
        Some(v) => (
            StatusCode::OK,
            resp_headers,
            serde_json::to_string(&v).unwrap_or_default(),
        ),
        None => (StatusCode::ACCEPTED, resp_headers, String::new()),
    }
}

async fn http_health() -> impl IntoResponse {
    (
        StatusCode::OK,
        axum::Json(json!({
            "name": "factorio-mcp",
            "version": env!("CARGO_PKG_VERSION"),
            "status": "ok"
        })),
    )
}

pub struct HttpServerHandle {
    pub addr: String,
    shutdown_tx: Option<oneshot::Sender<()>>,
}

impl HttpServerHandle {
    pub fn stop(mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
    }
}

/// Start Streamable HTTP MCP server on `host:port` (`/mcp` + `/health`) in a background tokio task.
pub async fn spawn_http_server(
    svc: Arc<FactorioService>,
    host: &str,
    port: u16,
) -> Result<HttpServerHandle> {
    let bind_addr = format!("{host}:{port}");
    let listener = tokio::net::TcpListener::bind(&bind_addr)
        .await
        .map_err(|e| Error::Config(format!("failed to bind HTTP MCP server at {bind_addr}: {e}")))?;
    let local = listener
        .local_addr()
        .map(|a| a.to_string())
        .unwrap_or(bind_addr);

    let app = Router::new()
        .route("/mcp", post(http_mcp_post))
        .route("/health", axum::routing::get(http_health))
        .with_state(svc);

    let (tx, rx) = oneshot::channel::<()>();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = rx.await;
            })
            .await;
    });

    Ok(HttpServerHandle {
        addr: local,
        shutdown_tx: Some(tx),
    })
}

/// Run Streamable HTTP MCP server until Ctrl-C.
pub async fn serve_http_until_ctrl_c(
    svc: Arc<FactorioService>,
    host: &str,
    port: u16,
) -> Result<()> {
    let handle = spawn_http_server(svc.clone(), host, port).await?;
    eprintln!("factorio-mcp Streamable HTTP listening on http://{}/mcp", handle.addr);
    let _ = tokio::signal::ctrl_c().await;
    handle.stop();
    svc.close().await;
    Ok(())
}
