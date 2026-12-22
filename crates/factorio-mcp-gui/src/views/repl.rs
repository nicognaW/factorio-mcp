//! Interactive Lua / Mod REPL (`/sc` and `/sc __mod__`).

use rune::{El, col, el, row, text};
use rune_kit::{Badge, Button, ButtonVariant, ControlSize, Kit, TextArea, TextInput};

use super::{code_box, notice_box, panel};
use crate::icons;
use crate::state::AppState;

const PRESETS: [(&str, &str, &str); 4] = [
    (
        "游戏概览",
        "level",
        "return {\n  version = script.active_mods.base,\n  tick = game.tick,\n  surfaces = #game.surfaces,\n  players = #game.players\n}",
    ),
    (
        "Helmod Storage 键",
        "helmod",
        "local keys = {}\nfor k, v in pairs(storage) do\n  keys[tostring(k)] = type(v)\nend\nreturn keys",
    ),
    (
        "远程接口列表",
        "level",
        "local out = {}\nfor name, fns in pairs(remote.interfaces) do\n  local list = {}\n  for fn in pairs(fns) do list[#list + 1] = fn end\n  table.sort(list)\n  out[name] = MCP.arr(list)\nend\nreturn out",
    ),
    (
        "当前科研进度",
        "level",
        "local f = game.forces.player\nreturn {\n  current = f.current_research and f.current_research.name,\n  progress = f.research_progress\n}",
    ),
];

pub fn view(s: &AppState, k: &Kit) -> El {
    let c = &k.c;

    let mut presets_row = row().key("repl-presets").w_full().gap(6.0).flex_wrap();
    for (title, mod_name, code) in PRESETS {
        presets_row = presets_row.child(
            Button::new(title)
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Regular)
                .on_press(move |st: &mut AppState| {
                    st.repl_mod_edit.replace_text(mod_name);
                    st.repl_code_edit.replace_text(code);
                    st.repl_error = None;
                })
                .build(k)
                .key(format!("preset-{title}")),
        );
    }

    let mut mod_chips = row().key("repl-mods").w_full().gap(6.0).flex_wrap().center_y();
    mod_chips = mod_chips.child(text("目标 Lua 状态：").font(k.ty.small).color(c.text_muted));
    for m in ["level", "helmod"] {
        let active = s.repl_mod_edit.text.trim() == m;
        mod_chips = mod_chips.child(
            Button::new(m)
                .variant(if active {
                    ButtonVariant::Contrast
                } else {
                    ButtonVariant::GhostMuted
                })
                .control_size(ControlSize::Regular)
                .on_press(move |st: &mut AppState| st.repl_mod_edit.replace_text(m))
                .build(k),
        );
    }
    for (m, _) in s.conn.active_mods.iter().take(6) {
        if m == "base" || m == "helmod" {
            continue;
        }
        let m_owned = m.clone();
        let active = s.repl_mod_edit.text.trim() == m;
        mod_chips = mod_chips.child(
            Button::new(m.clone())
                .variant(if active {
                    ButtonVariant::Contrast
                } else {
                    ButtonVariant::GhostMuted
                })
                .control_size(ControlSize::Regular)
                .on_press(move |st: &mut AppState| st.repl_mod_edit.replace_text(m_owned.clone()))
                .build(k),
        );
    }

    let mut body = col()
        .w_full()
        .gap(12.0)
        .child(mod_chips)
        .child(
            row()
                .w_full()
                .gap(10.0)
                .center_y()
                .child(
                    TextInput::new(&s.repl_mod_edit)
                        .placeholder("level 或任意 Mod 名（如 helmod）")
                        .width(Some(240.0))
                        .on_edit(|st: &mut AppState| &mut st.repl_mod_edit)
                        .build(k)
                        .key("repl-mod-input"),
                )
                .child(presets_row),
        )
        .child(
            TextArea::new(&s.repl_code_edit)
                .placeholder("输入 Lua 代码，使用 return <table> 返回 JSON 结果...")
                .width(None)
                .rows(8)
                .max_height(240.0)
                .on_edit(|st: &mut AppState| &mut st.repl_code_edit)
                .build(k)
                .key("repl-code"),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    Button::new(if s.repl_busy { "执行中..." } else { "执行 Lua 代码" })
                        .icon(&icons::PLAY)
                        .variant(ButtonVariant::Contrast)
                        .control_size(ControlSize::Large)
                        .disabled(s.repl_busy)
                        .on_press(|st: &mut AppState| st.run_repl())
                        .build(k),
                )
                .child(
                    Button::new("复制结果")
                        .icon(&icons::COPY)
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Large)
                        .on_press(|st: &mut AppState| {
                            let out = st.repl_output.clone();
                            st.copy_to_clipboard(&out, "Lua REPL 输出");
                        })
                        .build(k),
                )
                .child(el().grow(1.0))
                .child(if let Some(ms) = s.repl_latency_ms {
                    Badge::new(format!("耗时 {ms} ms")).standard().build(k)
                } else {
                    el()
                }),
        );

    if let Some(err) = &s.repl_error {
        body = body.child(notice_box(
            k,
            "repl-err",
            c.danger.icon,
            c.danger.bg,
            "Lua 执行错误",
            err,
        ));
    }
    body = body.child(code_box(k, "repl-out", &s.repl_output, 280.0));

    panel(
        k,
        "repl-panel",
        "Factorio Lua / Mod 实时控制台",
        Some("使用沙盒化的 /sc [__mod__] 执行代码（不污染全局变量，内置 MCP.S / MCP.surface / MCP.arr 辅助函数，自动映射错误行号）。"),
        body,
    )
}
