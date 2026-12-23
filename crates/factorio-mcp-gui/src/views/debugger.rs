//! Interactive 50-tool MCP debugger + live server overview strip.

use factorio_mcp::ToolCategory;
use rune::{El, ScrollSpec, col, el, row, text};
use rune_kit::{Badge, BadgeVariant, Button, ButtonVariant, ControlSize, Kit, TextArea, TextInput};

use super::{code_box, notice_box, panel};
use crate::icons;
use crate::state::AppState;

const ALL_CATS: [(Option<ToolCategory>, &str); 10] = [
    (None, "全部"),
    (Some(ToolCategory::Meta), "状态"),
    (Some(ToolCategory::Map), "地图"),
    (Some(ToolCategory::Agent), "AI工程师"),
    (Some(ToolCategory::Build), "建造/脚本"),
    (Some(ToolCategory::Blueprint), "蓝图"),
    (Some(ToolCategory::Library), "蓝图库"),
    (Some(ToolCategory::Helmod), "Helmod"),
    (Some(ToolCategory::Mods), "Mod只读"),
    (Some(ToolCategory::Control), "标注/截图"),
];

pub fn view(s: &AppState, k: &Kit) -> El {
    let c = &k.c;

    // Top live snapshot strip
    let overview = row()
        .key("dbg-overview")
        .w_full()
        .gap(10.0)
        .child(stat_card(
            k,
            "st-conn",
            "RCON 状态",
            if s.conn.connected {
                format!("已连接 ({}ms)", s.conn.latency_ms.unwrap_or(0))
            } else {
                "未连接".into()
            },
            if s.conn.connected { c.success.icon } else { c.warning.icon },
        ))
        .child(stat_card(
            k,
            "st-ver",
            "游戏版本",
            s.conn
                .game_version
                .clone()
                .unwrap_or_else(|| "—".into()),
            c.text_base,
        ))
        .child(stat_card(
            k,
            "st-mods",
            "Mod / Helmod",
            if s.conn.connected {
                format!(
                    "{} 个 · {}",
                    s.conn.active_mods.len(),
                    s.conn
                        .helmod_version
                        .as_deref()
                        .map(|v| format!("Helmod {v}"))
                        .unwrap_or_else(|| "无 Helmod".into())
                )
            } else {
                "—".into()
            },
            c.text_accent,
        ))
        .child(stat_card(
            k,
            "st-surf",
            "表面 / 玩家",
            if s.conn.connected {
                format!("{} 表面 · {} 在线", s.conn.surfaces.len(), s.conn.players.len())
            } else {
                "—".into()
            },
            c.text_base,
        ));

    // Category filter bar + search
    let mut cat_row = row().key("cat-chips").w_full().gap(6.0).flex_wrap();
    for (cat, label) in ALL_CATS {
        let active = s.tool_filter_cat == cat;
        cat_row = cat_row.child(
            Button::new(label)
                .variant(if active {
                    ButtonVariant::Contrast
                } else {
                    ButtonVariant::Outline
                })
                .control_size(ControlSize::Regular)
                .on_press(move |st: &mut AppState| st.tool_filter_cat = cat)
                .build(k)
                .key(format!("cat-{label}")),
        );
    }

    let q = s.tool_search.text.trim().to_lowercase();
    let mut tool_list = col().key("tool-list").w_full().gap(4.0);
    let mut shown = 0usize;
    for spec in &s.tool_specs {
        if let Some(cat) = s.tool_filter_cat
            && spec.category != cat
        {
            continue;
        }
        if !q.is_empty()
            && !spec.name.to_lowercase().contains(&q)
            && !spec.title.to_lowercase().contains(&q)
            && !spec.description.to_lowercase().contains(&q)
        {
            continue;
        }
        shown += 1;
        let selected = s.selected_tool == spec.name;
        let name_owned = spec.name.to_owned();
        let row_el = row()
            .key(format!("tool-item-{}", spec.name))
            .role("button")
            .w_full()
            .px(10.0)
            .py(7.0)
            .radius(k.radius.md)
            .fill(if selected { c.layer_03 } else { c.bg_deep })
            .border(0.5, if selected { c.border_focus } else { c.border_base })
            .hover(c.hover)
            .gap(8.0)
            .center_y()
            .on_press(move |st: &mut AppState| st.select_tool(&name_owned))
            .child(
                col()
                    .grow(1.0)
                    .shrink()
                    .gap(1.0)
                    .child(text(spec.name).font(k.ty.small_medium).color(c.text_base).truncate())
                    .child(
                        text(spec.title)
                            .font(k.ty.small)
                            .color(c.text_faint)
                            .truncate(),
                    ),
            )
            .child(
                Badge::new(if spec.write { "写" } else { "读" })
                    .variant(if spec.write {
                        BadgeVariant::Accent
                    } else {
                        BadgeVariant::Subtle
                    })
                    .build(k),
            );
        tool_list = tool_list.child(row_el);
    }

    let left_col = col()
        .key("dbg-left")
        .w(280.0)
        .gap(8.0)
        .child(
            TextInput::new(&s.tool_search)
                .placeholder("搜索工具名或用途...")
                .width(None)
                .clear_button()
                .on_edit(|st: &mut AppState| &mut st.tool_search)
                .build(k)
                .key("dbg-search"),
        )
        .child(
            text(format!("显示 {shown} / {} 个工具", s.tool_specs.len()))
                .font(k.ty.small)
                .color(c.text_faint),
        )
        .child(
            col()
                .key("dbg-list-scroll")
                .w_full()
                .h(460.0)
                .scroll(ScrollSpec { stick_bottom: false })
                .child(tool_list),
        );

    let current_spec = s.tool_specs.iter().find(|t| t.name == s.selected_tool);
    let (spec_title, spec_desc, spec_cat, spec_write, spec_example) = match current_spec {
        Some(t) => (
            format!("{}  ({})", t.name, t.title),
            t.description,
            t.category.label_zh(),
            t.write,
            t.example_args,
        ),
        None => (
            s.selected_tool.clone(),
            "",
            "",
            false,
            "{}",
        ),
    };

    let mut right_col = col()
        .key("dbg-right")
        .grow(1.0)
        .shrink()
        .gap(10.0)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(text(spec_title).font(k.ty.ui_medium).color(c.text_base))
                .child(Badge::new(spec_cat).variant(BadgeVariant::Neutral).standard().build(k))
                .child(
                    Badge::new(if spec_write { "写入操作" } else { "只读查询" })
                        .variant(if spec_write {
                            BadgeVariant::Accent
                        } else {
                            BadgeVariant::Subtle
                        })
                        .standard()
                        .build(k),
                ),
        )
        .child(text(spec_desc).font(k.ty.small).color(c.text_muted).wrap().w_full())
        .child(
            col()
                .w_full()
                .gap(4.0)
                .child(text("调用参数 (JSON)").font(k.ty.small_medium).color(c.text_muted))
                .child(
                    TextArea::new(&s.tool_args_edit)
                        .placeholder("{}")
                        .width(None)
                        .rows(5)
                        .max_height(150.0)
                        .on_edit(|st: &mut AppState| &mut st.tool_args_edit)
                        .build(k)
                        .key("dbg-args"),
                ),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    Button::new(if s.tool_busy { "执行中..." } else { "执行工具" })
                        .icon(&icons::PLAY)
                        .variant(ButtonVariant::Contrast)
                        .control_size(ControlSize::Large)
                        .disabled(s.tool_busy)
                        .on_press(|st: &mut AppState| st.run_selected_tool())
                        .build(k),
                )
                .child(
                    Button::new("重置示例参数")
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Large)
                        .on_press(move |st: &mut AppState| {
                            st.tool_args_edit.replace_text(spec_example);
                        })
                        .build(k),
                )
                .child(
                    Button::new("复制结果")
                        .icon(&icons::COPY)
                        .variant(ButtonVariant::GhostMuted)
                        .control_size(ControlSize::Regular)
                        .on_press(|st: &mut AppState| {
                            let out = st.tool_output.clone();
                            st.copy_to_clipboard(&out, "工具返回结果");
                        })
                        .build(k),
                )
                .child(el().grow(1.0))
                .child(if let Some(ms) = s.tool_latency_ms {
                    Badge::new(format!("耗时 {ms} ms")).standard().build(k)
                } else {
                    el()
                }),
        );

    if let Some(err) = &s.tool_error {
        right_col = right_col.child(notice_box(
            k,
            "dbg-err",
            c.danger.icon,
            c.danger.bg,
            "调用失败",
            err,
        ));
    }
    right_col = right_col.child(code_box(k, "dbg-out", &s.tool_output, 290.0));

    let quick_actions = row()
        .key("dbg-quick-actions")
        .w_full()
        .gap(8.0)
        .flex_wrap()
        .center_y()
        .child(text("快捷诊断：").font(k.ty.small_medium).color(c.text_muted))
        .child(
            Button::new("一键工厂健康体检")
                .icon(&icons::PLAY)
                .variant(ButtonVariant::Contrast)
                .control_size(ControlSize::Regular)
                .disabled(s.tool_busy)
                .on_press(|st: &mut AppState| {
                    st.run_quick_tool("factory_health_check", r#"{"sample_limit": 8}"#);
                })
                .build(k),
        )
        .child(
            Button::new("查看游戏告警")
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Regular)
                .disabled(s.tool_busy)
                .on_press(|st: &mut AppState| st.run_quick_tool("alerts", "{}"))
                .build(k),
        )
        .child(
            Button::new("查看地图标注")
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Regular)
                .disabled(s.tool_busy)
                .on_press(|st: &mut AppState| st.run_quick_tool("map_tags", r#"{"action": "list"}"#))
                .build(k),
        )
        .child(
            Button::new("扫描电路信号")
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Regular)
                .disabled(s.tool_busy)
                .on_press(|st: &mut AppState| {
                    st.run_quick_tool("circuit_signals", r#"{"position":{"x":0,"y":0},"radius":24}"#);
                })
                .build(k),
        );

    col()
        .key("debugger-view")
        .w_full()
        .gap(14.0)
        .child(overview)
        .child(panel(
            k,
            "dbg-main",
            "交互式 MCP 工具调试台",
            Some("选择任意工具、修改 JSON 参数并直接向 Factorio 发起调用，实时查看结构化结果与耗时。"),
            col()
                .w_full()
                .gap(12.0)
                .child(quick_actions)
                .child(cat_row)
                .child(row().w_full().gap(16.0).items_start().child(left_col).child(right_col)),
        ))
}

fn stat_card(k: &Kit, key: &str, label: &str, value: String, color: rune::Color) -> El {
    col()
        .key(key)
        .grow(1.0)
        .shrink()
        .padding(12.0)
        .gap(4.0)
        .radius(k.radius.md)
        .fill(k.c.layer_01)
        .border(0.5, k.c.border_base)
        .child(text(label).font(k.ty.small).color(k.c.text_faint))
        .child(text(value).font(k.ty.ui_medium).color(color).truncate())
}
