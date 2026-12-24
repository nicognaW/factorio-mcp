//! Shared GPU WGSL shader compositor (`rune-fx`) delegated to `factorio-mcp-obs-web`.

use factorio_mcp_obs_web::fx_compositor::DeckCompositor;

use crate::state::{AppState, NavPage};

pub fn dashboard_compositor() -> DeckCompositor<AppState> {
    DeckCompositor::new(|s: &AppState| s.page == NavPage::Stream)
        .with_transparent(|s: &AppState| s.transparent_overlay)
}
