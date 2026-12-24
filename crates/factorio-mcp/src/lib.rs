#![recursion_limit = "256"]
//! Factorio 2.x MCP core library: RCON client, Lua runtime, offline blueprint codec,
//! local blueprint library, Factorio config.ini helper, all tools, and MCP transports.

pub mod blueprint;
pub mod config;
pub mod error;
pub mod library;
pub mod lua_embed;
pub mod mcp;
pub mod obs_overlay;
pub mod offline_data;
pub mod progress_watchdog;
pub mod rcon;
pub mod runtime;
pub mod stream_feed;
pub mod templates;
pub mod tools;

pub use config::AppConfig;
pub use error::{Error, Result};
pub use stream_feed::{
    AgentVisual, BlueprintVisual, BomItemRow, BomVisual, CanvasEntity, HealthVisual,
    HelmodRecipeRow, HelmodVisual, LiveTelemetryPatch, LiveTelemetryState, MapVisual, MissionItem,
    MissionStatus, MissionUpdate, PowerVisual, ProductionRow, ProductionVisual, ResearchVisual,
    StreamEvent, StreamPhase, SwimlaneSpan, VisualPayload, blueprint_visual_from_obj,
};
pub use tools::{FactorioService, LogEvent, ToolCategory, ToolOutput, ToolSpec};
