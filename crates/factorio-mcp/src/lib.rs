//! Factorio 2.x MCP core library: RCON client, Lua runtime, offline blueprint codec,
//! local blueprint library, Factorio config.ini helper, all 50 tools, and MCP transports.

pub mod blueprint;
pub mod config;
pub mod error;
pub mod library;
pub mod lua_embed;
pub mod mcp;
pub mod rcon;
pub mod runtime;
pub mod stream_feed;
pub mod tools;

pub use config::AppConfig;
pub use error::{Error, Result};
pub use stream_feed::{StreamEvent, StreamPhase};
pub use tools::{FactorioService, LogEvent, ToolCategory, ToolOutput, ToolSpec};
