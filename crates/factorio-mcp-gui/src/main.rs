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

use factorio_mcp::config::AppConfig;
use factorio_mcp::tools::LogEvent;
use rune::AppSpec;
use state::{AppState, NavPage, ThemePref, spawn_worker};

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
    ("repl", |s| {
        demo_connected(s);
        s.page = NavPage::Repl;
        s.repl_mod_edit.replace_text("helmod");
        s.repl_code_edit.replace_text("local keys = {}\nfor k, v in pairs(storage) do\n  keys[tostring(k)] = type(v)\nend\nreturn keys");
        s.repl_latency_ms = Some(5);
        s.repl_output = "{\n  \"models\": \"table\",\n  \"users\": \"table\"\n}".into();
    }),
    ("blueprint", |s| {
        demo_connected(s);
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

fn init_state() -> AppState {
    let is_scene = std::env::args().any(|a| a == "--scene" || a.starts_with("--scene="));
    let cfg = if is_scene {
        AppConfig::default()
    } else {
        AppConfig::load()
    };
    AppState::new(cfg, None)
}

fn main() {
    let spec = AppSpec {
        scenes: SCENES,
        ..AppSpec::new("Factorio MCP", (1240.0, 820.0), init_state, views::view)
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
