//! Desktop wrapper around the shared Rune Command Deck (`factorio_mcp_obs_web::stream_view`).
//!
//! Desktop `factorio-mcp-gui` and WebAssembly OBS Browser Source render the exact same
//! Rune layout, GPU vector charts, and `rune-fx` WGSL shaders from a single source of truth.

use factorio_mcp_obs_web::{DeckLayout, DeckView};
use rune::El;
use rune_kit::Kit;

use crate::state::AppState;

pub fn view(s: &AppState, k: &Kit) -> El {
    let deck = DeckView {
        telemetry: &s.stream_telemetry,
        stage_2d: s.stream_stage_2d.as_ref(),
        transparent_overlay: s.transparent_overlay,
        fallback_game_version: s.conn.game_version.as_deref(),
        fallback_play_time: s.conn.play_time.as_deref(),
        fallback_latency_ms: s.conn.latency_ms,
    };
    let layout = s.stream_layout.unwrap_or(if s.transparent_overlay {
        DeckLayout::Overlay
    } else {
        DeckLayout::Stage
    });
    factorio_mcp_obs_web::stream_view::view_with_layout(&deck, k, layout)
}
