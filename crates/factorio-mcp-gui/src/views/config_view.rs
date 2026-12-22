//! Full configuration editor: RCON, paths, Factorio config.ini helper, and AI client config export.

use factorio_mcp::config::AiClientKind;
use rune::{El, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, SegmentedControl, Switch, TextInput};

use super::{code_box, panel};
use crate::icons;
use crate::state::AppState;

pub fn view(s: &AppState, k: &Kit) -> El {
    let c = &k.c;

    // 1. RCON & Server parameters
    let rcon_body = col()
        .w_full()
        .gap(12.0)
        .child(
            row()
                .w_full()
                .gap(12.0)
                .child(field_col(
                    k,
                    "RCON 主机 (Host)",
                    TextInput::new(&s.edit_host)
                        .placeholder("127.0.0.1")
                        .width(None)
                        .on_edit(|st: &mut AppState| &mut st.edit_host)
                        .build(k)
                        .key("cfg-host"),
                ))
                .child(
                    col()
                        .w(120.0)
                        .gap(4.0)
                        .child(text("端口 (Port)").font(k.ty.small_medium).color(c.text_muted))
                        .child(
                            TextInput::new(&s.edit_port)
                                .placeholder("27015")
                                .width(None)
                                .on_edit(|st: &mut AppState| &mut st.edit_port)
                                .build(k)
                                .key("cfg-port"),
                        ),
                )
                .child(
                    col()
                        .w(120.0)
                        .gap(4.0)
                        .child(text("超时 (秒)").font(k.ty.small_medium).color(c.text_muted))
                        .child(
                            TextInput::new(&s.edit_timeout)
                                .placeholder("30")
                                .width(None)
                                .on_edit(|st: &mut AppState| &mut st.edit_timeout)
                                .build(k)
                                .key("cfg-timeout"),
                        ),
                ),
        )
        .child(
            row()
                .w_full()
                .gap(10.0)
                .items_end()
                .child(field_col(
                    k,
                    "RCON 密码 (FACTORIO_RCON_PASSWORD)",
                    TextInput::new(&s.edit_password)
                        .secure()
                        .revealed(s.show_password)
                        .placeholder("输入 RCON 密码")
                        .width(None)
                        .on_edit(|st: &mut AppState| &mut st.edit_password)
                        .build(k)
                        .key("cfg-pass"),
                ))
                .child(
                    Button::new(if s.show_password { "隐藏" } else { "显示" })
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Large)
                        .on_press(|st: &mut AppState| {
                            st.show_password = !st.show_password;
                            st.edit_password.set_revealed(st.show_password);
                        })
                        .build(k),
                )
                .child(
                    Button::new("随机密码")
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Large)
                        .on_press(|st: &mut AppState| st.generate_random_password())
                        .build(k),
                ),
        )
        .child(
            row()
                .w_full()
                .gap(12.0)
                .child(field_col(
                    k,
                    "本地蓝图库目录 (FACTORIO_MCP_LIBRARY)",
                    TextInput::new(&s.edit_library)
                        .placeholder("~/.factorio-mcp/blueprints")
                        .width(None)
                        .on_edit(|st: &mut AppState| &mut st.edit_library)
                        .build(k)
                        .key("cfg-lib"),
                ))
                .child(field_col(
                    k,
                    "Factorio 截图输出目录 (script-output)",
                    TextInput::new(&s.edit_script_output)
                        .placeholder("script-output")
                        .width(None)
                        .on_edit(|st: &mut AppState| &mut st.edit_script_output)
                        .build(k)
                        .key("cfg-so"),
                )),
        )
        .child(
            row()
                .w_full()
                .gap(12.0)
                .center_y()
                .child(
                    Switch::new(s.config.read_only)
                        .label("只读安全模式（屏蔽 blueprint_build / deconstruct_area / helmod 写入 / run_lua 等修改类工具）")
                        .on_toggle(|st: &mut AppState| {
                            st.config.read_only = !st.config.read_only;
                        })
                        .build(k),
                ),
        )
        .child(
            row()
                .gap(10.0)
                .child(
                    Button::new("保存全部配置")
                        .variant(ButtonVariant::Contrast)
                        .control_size(ControlSize::Large)
                        .on_press(|st: &mut AppState| st.save_config())
                        .build(k),
                )
                .child(
                    Button::new(if s.conn.testing { "测试中..." } else { "测试 RCON 连通性" })
                        .icon(&icons::REFRESH)
                        .variant(ButtonVariant::Neutral)
                        .control_size(ControlSize::Large)
                        .disabled(s.conn.testing)
                        .on_press(|st: &mut AppState| st.trigger_probe())
                        .build(k),
                )
                .child(
                    Button::new("打开蓝图库目录")
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Large)
                        .on_press(|st: &mut AppState| st.open_library_folder())
                        .build(k),
                ),
        );

    // 2. Factorio config.ini helper
    let ini_state_line = if !s.ini_status.exists {
        "状态：未找到该路径下的 config.ini 文件".to_owned()
    } else {
        format!(
            "状态：文件存在 · 当前 local-rcon-socket = {} · 密码 = {}",
            s.ini_status.socket.as_deref().unwrap_or("（未设置）"),
            if s.ini_status.password.as_deref().is_some_and(|p| !p.is_empty()) {
                "已设置"
            } else {
                "（未设置）"
            }
        )
    };
    let ini_body = col()
        .w_full()
        .gap(10.0)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(
                    TextInput::new(&s.edit_config_ini)
                        .placeholder(r"%APPDATA%\Factorio\config\config.ini")
                        .width(None)
                        .on_edit(|st: &mut AppState| &mut st.edit_config_ini)
                        .build(k)
                        .key("cfg-ini-path")
                        .grow(1.0),
                )
                .child(
                    Button::new("刷新状态")
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Large)
                        .on_press(|st: &mut AppState| st.refresh_ini_status())
                        .build(k),
                )
                .child(
                    Button::new("从 config.ini 导入")
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Large)
                        .on_press(|st: &mut AppState| st.import_rcon_from_ini())
                        .build(k),
                )
                .child(
                    Button::new("打开目录")
                        .variant(ButtonVariant::GhostMuted)
                        .control_size(ControlSize::Large)
                        .on_press(|st: &mut AppState| st.open_factorio_config_folder())
                        .build(k),
                )
                .child(
                    Button::new("写入 RCON 配置（自动备份）")
                        .variant(ButtonVariant::Contrast)
                        .control_size(ControlSize::Large)
                        .on_press(|st: &mut AppState| st.apply_rcon_to_factorio_ini())
                        .build(k),
                ),
        )
        .child(text(ini_state_line).font(k.ty.small).color(c.text_muted).wrap().w_full());

    // 3. AI client config generator
    let tabs = ["Claude Desktop", "Cursor", "Claude Code CLI", "HTTP Endpoint"];
    let snippet = match s.config_client_tab {
        0 => s.config.claude_desktop_json(),
        1 => s.config.cursor_mcp_json(),
        2 => s.config.claude_code_command(),
        _ => s.config.http_endpoint_url(),
    };
    let ai_body = col()
        .w_full()
        .gap(10.0)
        .child(
            row()
                .w_full()
                .gap(10.0)
                .center_y()
                .child(
                    SegmentedControl::new(&tabs, Some(s.config_client_tab))
                        .fit()
                        .on_pick(|st: &mut AppState, idx, _| st.config_client_tab = idx)
                        .build(k),
                )
                .child(el().grow(1.0))
                .child(
                    Button::new("复制配置")
                        .icon(&icons::COPY)
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Regular)
                        .on_press(|st: &mut AppState| {
                            st.sync_config_from_edits();
                            let txt = match st.config_client_tab {
                                0 => st.config.claude_desktop_json(),
                                1 => st.config.cursor_mcp_json(),
                                2 => st.config.claude_code_command(),
                                _ => st.config.http_endpoint_url(),
                            };
                            st.copy_to_clipboard(&txt, "AI 客户端配置");
                        })
                        .build(k),
                )
                .child(if s.config_client_tab == 0 || s.config_client_tab == 1 {
                    let target = if s.config_client_tab == 0 {
                        AiClientKind::ClaudeDesktop
                    } else {
                        AiClientKind::Cursor
                    };
                    Button::new(format!("自动写入 {}", target.display_name()))
                        .variant(ButtonVariant::Contrast)
                        .control_size(ControlSize::Regular)
                        .on_press(move |st: &mut AppState| st.install_ai_client(target))
                        .build(k)
                } else {
                    el()
                }),
        )
        .child(code_box(k, "cfg-ai-code", &snippet, 200.0));

    col()
        .key("config-view")
        .w_full()
        .gap(16.0)
        .child(panel(
            k,
            "cfg-rcon",
            "RCON 与本地路径配置",
            Some("配置保存在系统配置目录，CLI 版 factorio-mcp 也会自动读取这里的默认值（环境变量与命令行参数优先级更高）。"),
            rcon_body,
        ))
        .child(panel(
            k,
            "cfg-ini",
            "Factorio config.ini 一键同步",
            Some("安全更新 [other] 段落中的 local-rcon-socket 与 local-rcon-password，自动保留原注释并生成 .bak 备份。"),
            ini_body,
        ))
        .child(panel(
            k,
            "cfg-ai",
            "AI 客户端配置导出",
            Some("根据当前配置与可执行文件路径实时生成，可直接粘贴到 Claude Desktop / Cursor / Claude Code。"),
            ai_body,
        ))
}

fn field_col(k: &Kit, label: &str, input: El) -> El {
    col()
        .grow(1.0)
        .shrink()
        .gap(4.0)
        .child(text(label).font(k.ty.small_medium).color(k.c.text_muted))
        .child(input)
}
