//! 5-step interactive beginner onboarding wizard (新手引导).

use factorio_mcp::config::AiClientKind;
use rune::{El, TextStyle, col, el, icon, row, text};
use rune_kit::{
    Badge, Button, ButtonVariant, ControlSize, Kit, SegmentedControl, Switch, TextInput,
};

use super::{code_box, notice_box, panel};
use crate::icons;
use crate::state::{AppState, NavPage, sample_blueprint_string};

const STEP_TITLES: [&str; 5] = [
    "1. 原理与须知",
    "2. 配置 RCON",
    "3. 连接体检",
    "4. 接入 AI",
    "5. 首次体验",
];

pub fn view(s: &AppState, k: &Kit) -> El {
    let c = &k.c;

    // Step progress bar
    let mut stepper = row().key("stepper").w_full().gap(8.0);
    for (idx, label) in STEP_TITLES.iter().enumerate() {
        let active = s.onboarding_step == idx;
        let done = idx < s.onboarding_step;
        let fill = if active {
            c.bg_accent
        } else if done {
            c.layer_03
        } else {
            c.layer_01
        };
        let fg = if active {
            c.text_contrast
        } else if done {
            c.text_base
        } else {
            c.text_muted
        };
        let step_btn = row()
            .key(format!("step-tab-{idx}"))
            .role("button")
            .grow(1.0)
            .shrink()
            .h(32.0)
            .px(10.0)
            .center()
            .radius(k.radius.md)
            .fill(fill)
            .border(0.5, if active { c.bg_accent } else { c.border_base })
            .hover(c.hover)
            .on_press(move |st: &mut AppState| {
                st.onboarding_step = idx;
                if idx == 1 {
                    st.refresh_ini_status();
                }
            })
            .child(
                text(if done {
                    format!("✓ {label}")
                } else {
                    (*label).to_owned()
                })
                .font(k.ty.small_medium)
                .color(fg)
                .truncate(),
            );
        stepper = stepper.child(step_btn);
    }

    let body = match s.onboarding_step {
        0 => step_welcome(s, k),
        1 => step_rcon_config(s, k),
        2 => step_verify_connection(s, k),
        3 => step_connect_ai(s, k),
        _ => step_first_try(s, k),
    };

    // Bottom wizard navigation
    let mut nav = row().key("wizard-nav").w_full().gap(10.0).center_y();
    if s.onboarding_step > 0 {
        nav = nav.child(
            Button::new("← 上一步")
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Large)
                .on_press(|st: &mut AppState| {
                    st.onboarding_step = st.onboarding_step.saturating_sub(1);
                })
                .build(k),
        );
    }
    nav = nav.child(el().grow(1.0));
    if s.onboarding_step < 4 {
        nav = nav.child(
            Button::new("下一步 →")
                .variant(ButtonVariant::Contrast)
                .control_size(ControlSize::Large)
                .on_press(|st: &mut AppState| {
                    st.sync_config_from_edits();
                    let _ = st.config.save();
                    st.onboarding_step = (st.onboarding_step + 1).min(4);
                    if st.onboarding_step == 1 {
                        st.refresh_ini_status();
                    }
                })
                .build(k),
        );
    } else {
        nav = nav.child(
            Button::new("完成引导，进入调试工作台")
                .icon(&icons::CHECK_CIRCLE)
                .variant(ButtonVariant::Contrast)
                .control_size(ControlSize::Large)
                .on_press(|st: &mut AppState| {
                    st.config.onboarding_completed = true;
                    let _ = st.config.save();
                    st.page = NavPage::Debugger;
                    st.notify("新手引导已完成！", Some("随时可以从左侧再次打开新手引导".into()), false);
                })
                .build(k),
        );
    }

    col()
        .key("onboarding-view")
        .w_full()
        .gap(16.0)
        .child(stepper)
        .child(body)
        .child(nav)
}

fn step_welcome(_s: &AppState, k: &Kit) -> El {
    let c = &k.c;
    let capabilities = row()
        .w_full()
        .gap(12.0)
        .child(feature_tile(
            k,
            "cap-map",
            "已探索地图与工厂诊断",
            "严格遵守战争迷雾：仅读取玩家已探索区块的实体、矿脉、ASCII 地形图、生产/电力/物流/电路/告警数据，绝不破雾偷图。",
        ))
        .child(feature_tile(
            k,
            "cap-bp",
            "纯蓝图字符串设计与缺料对比",
            "AI 离线生成、旋转镜像并输出蓝图交换字符串（0eNp...）与 ASCII 预览，支持对比物流库存缺料——由你亲自粘贴进游戏，绝不直接改图。",
        ))
        .child(feature_tile(
            k,
            "cap-mod",
            "Helmod 产线规划与 Mod 只读",
            "无需安装任何额外桥接 Mod！直接联动 Helmod 产线计算器，并支持只读查看已安装 Mod 状态，彻底屏蔽任意 Lua 执行等作弊口子。",
        ));

    col()
        .key("step-0")
        .w_full()
        .gap(14.0)
        .child(panel(
            k,
            "welcome-hero",
            "欢迎使用 Factorio MCP（Rust + Rune 版）",
            Some("只需 3 分钟完成配置，让 Claude / Cursor / Codex 直接读取你的异星工厂、设计蓝图、规划 Helmod 产线。"),
            col()
                .w_full()
                .gap(12.0)
                .child(capabilities)
                .child(
                    text("整个流程共 5 步：配置 Factorio RCON → 启动游戏并体检 → 复制配置到 AI 客户端 → 立即试跑体验。")
                        .font(k.ty.ui)
                        .color(c.text_muted)
                        .wrap()
                        .w_full(),
                ),
        ))
        .child(notice_box(
            k,
            "warn-mp",
            c.warning.icon,
            c.warning.bg,
            "重要须知 ①：必须以「主持多人游戏」或「无头服务器」方式开档",
            "Factorio 客户端在普通「单人游戏」下不会开放 RCON 端口。本地游玩时，请点主菜单「多人游戏 → 主持保存的游戏（Host saved game）」，取消勾选公开即可私密游玩并正常使用 MCP。",
        ))
        .child(notice_box(
            k,
            "warn-ach",
            c.info.icon,
            c.info.bg,
            "重要须知 ②：严格零作弊机制（永久禁用改图 / 瞬建 / 破雾 / Lua 控制台）",
            "本工具已彻底移除所有作弊及疑似作弊能力：AI 不能直接放置蓝图、不能给物品、不能拆建、不能破除战争迷雾、不能执行任意 Lua。所有蓝图均输出蓝图字符串由你自行导入粘贴。如希望连 Helmod 计算表也不允许写入，可在第 4 步开启「纯只读模式」。",
        ))
}

fn feature_tile(k: &Kit, key: &str, title: &str, desc: &str) -> El {
    col()
        .key(key)
        .grow(1.0)
        .shrink()
        .padding(12.0)
        .gap(6.0)
        .radius(k.radius.md)
        .fill(k.c.bg_deep)
        .border(0.5, k.c.border_base)
        .child(text(title).font(k.ty.ui_medium).color(k.c.text_accent))
        .child(text(desc).font(k.ty.small).color(k.c.text_muted).wrap().w_full())
}

fn step_rcon_config(s: &AppState, k: &Kit) -> El {
    let c = &k.c;
    let ini_summary = if !s.ini_status.exists {
        format!(
            "尚未检测到文件：{}（如果是便携版或自定义路径，请在下方手动修改，或使用无头服务器命令）",
            if s.config.factorio_config_ini.is_empty() {
                "未知路径"
            } else {
                &s.config.factorio_config_ini
            }
        )
    } else if let (Some(sock), Some(_pw)) = (&s.ini_status.socket, &s.ini_status.password) {
        format!("已检测到有效 RCON 配置：local-rcon-socket={sock}，密码已设置")
    } else {
        "已找到 config.ini，但尚未启用 local-rcon-socket / local-rcon-password（点击下方一键写入即可开启）".to_owned()
    };

    let preview = format!(
        "[other]\nlocal-rcon-socket={}:{}\nlocal-rcon-password={}",
        s.edit_host.text.trim(),
        s.edit_port.text.trim(),
        if s.edit_password.text.is_empty() {
            "<请填写或点击生成密码>"
        } else {
            &s.edit_password.text
        }
    );

    let form = col()
        .w_full()
        .gap(12.0)
        .child(
            row()
                .w_full()
                .gap(12.0)
                .child(
                    col()
                        .grow(1.0)
                        .gap(4.0)
                        .child(text("RCON 地址 (Host)").font(k.ty.small_medium).color(c.text_muted))
                        .child(
                            TextInput::new(&s.edit_host)
                                .placeholder("127.0.0.1")
                                .width(None)
                                .on_edit(|st: &mut AppState| &mut st.edit_host)
                                .build(k)
                                .key("ob-host"),
                        ),
                )
                .child(
                    col()
                        .w(130.0)
                        .gap(4.0)
                        .child(text("RCON 端口").font(k.ty.small_medium).color(c.text_muted))
                        .child(
                            TextInput::new(&s.edit_port)
                                .placeholder("27015")
                                .width(None)
                                .on_edit(|st: &mut AppState| &mut st.edit_port)
                                .build(k)
                                .key("ob-port"),
                        ),
                )
                .child(
                    col()
                        .grow(1.0)
                        .gap(4.0)
                        .child(text("RCON 密码").font(k.ty.small_medium).color(c.text_muted))
                        .child(
                            TextInput::new(&s.edit_password)
                                .secure()
                                .revealed(s.show_password)
                                .placeholder("设置一个本地密码")
                                .width(None)
                                .on_edit(|st: &mut AppState| &mut st.edit_password)
                                .build(k)
                                .key("ob-pass"),
                        ),
                ),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    Button::new("随机生成密码")
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Regular)
                        .on_press(|st: &mut AppState| st.generate_random_password())
                        .build(k),
                )
                .child(
                    Button::new(if s.show_password { "隐藏密码" } else { "显示密码" })
                        .variant(ButtonVariant::GhostMuted)
                        .control_size(ControlSize::Regular)
                        .on_press(|st: &mut AppState| {
                            st.show_password = !st.show_password;
                            st.edit_password.set_revealed(st.show_password);
                        })
                        .build(k),
                ),
        )
        .child(
            col()
                .w_full()
                .gap(4.0)
                .child(
                    text("Factorio config.ini 路径（自动探测）")
                        .font(k.ty.small_medium)
                        .color(c.text_muted),
                )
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
                                .key("ob-ini")
                                .grow(1.0),
                        )
                        .child(
                            Button::new("重新检测")
                                .variant(ButtonVariant::Outline)
                                .control_size(ControlSize::Large)
                                .on_press(|st: &mut AppState| st.refresh_ini_status())
                                .build(k),
                        ),
                )
                .child(text(ini_summary).font(k.ty.small).color(c.text_faint).wrap().w_full()),
        )
        .child(code_box(k, "ob-ini-preview", &preview, 96.0))
        .child(
            row()
                .gap(10.0)
                .center_y()
                .child(
                    Button::new("一键写入 Factorio config.ini（自动备份）")
                        .variant(ButtonVariant::Contrast)
                        .control_size(ControlSize::Large)
                        .on_press(|st: &mut AppState| st.apply_rcon_to_factorio_ini())
                        .build(k),
                )
                .child(
                    Button::new("仅保存本工具配置")
                        .variant(ButtonVariant::Neutral)
                        .control_size(ControlSize::Large)
                        .on_press(|st: &mut AppState| st.save_config())
                        .build(k),
                ),
        );

    let headless_cmd = s.config.headless_server_command();
    col()
        .key("step-1")
        .w_full()
        .gap(14.0)
        .child(panel(
            k,
            "ob-rcon-panel",
            "配置 Factorio 本地 RCON",
            Some("开启后仅监听本机 127.0.0.1，安全且无需修改任何存档或安装 Mod。写入后请重启 Factorio。"),
            form,
        ))
        .child(panel(
            k,
            "ob-headless-panel",
            "如果你运行的是无头服务器 / Docker 专用服",
            Some("无需修改 config.ini，直接在启动参数中附带 --rcon-port 与 --rcon-password 即可："),
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(code_box(k, "ob-headless-code", &headless_cmd, 56.0).grow(1.0))
                .child(
                    Button::new("复制命令")
                        .icon(&icons::COPY)
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Large)
                        .on_press(move |st: &mut AppState| {
                            st.sync_config_from_edits();
                            let cmd = st.config.headless_server_command();
                            st.copy_to_clipboard(&cmd, "无头服务器启动命令");
                        })
                        .build(k),
                ),
        ))
}

fn step_verify_connection(s: &AppState, k: &Kit) -> El {
    let c = &k.c;
    let check_row = |key: &str, ok: bool, title: &str, detail: String| -> El {
        let col_accent = if ok { c.success.icon } else { c.text_faint };
        row()
            .key(key)
            .w_full()
            .px(12.0)
            .py(9.0)
            .radius(k.radius.md)
            .fill(c.bg_deep)
            .border(0.5, c.border_base)
            .gap(10.0)
            .center_y()
            .child(
                icon(if ok { &icons::CHECK_CIRCLE } else { &icons::ALERT }, 16.0).color(col_accent),
            )
            .child(
                col()
                    .grow(1.0)
                    .gap(2.0)
                    .child(text(title).font(k.ty.ui_medium).color(c.text_base))
                    .child(text(detail).font(k.ty.small).color(c.text_muted).wrap().w_full()),
            )
    };

    let rcon_detail = if s.conn.connected {
        format!(
            "已连上 {}:{}，往返延迟 {} ms",
            s.config.rcon_host,
            s.config.rcon_port,
            s.conn.latency_ms.unwrap_or(0)
        )
    } else if s.conn.testing {
        "正在尝试连接并认证...".into()
    } else {
        format!(
            "待检测（目标 {}:{}）",
            s.config.rcon_host, s.config.rcon_port
        )
    };

    let ver_detail = match &s.conn.game_version {
        Some(v) => format!(
            "Factorio {v} · 游戏时长 {} · 表面：{}",
            s.conn.play_time.as_deref().unwrap_or("-"),
            if s.conn.surfaces.is_empty() {
                "无".to_owned()
            } else {
                s.conn.surfaces.join(", ")
            }
        ),
        None => "等待连接后读取游戏版本与地图表面".into(),
    };

    let helmod_ok = s.conn.helmod_version.is_some();
    let helmod_detail = match &s.conn.helmod_version {
        Some(v) => format!("已加载 Helmod {v}！可直接进行产线查询、自动建链与配方调优。"),
        None if s.conn.connected => {
            "当前存档未启用 Helmod（可选）。地图查询、蓝图工具与其他 Mod 访问均已就绪。".into()
        }
        None => "等待连接后自动检测 Helmod 与已加载 Mod 列表".into(),
    };

    let mut body = col()
        .w_full()
        .gap(10.0)
        .child(
            text("操作指引：重启 Factorio → 点击「多人游戏」→「主持保存的游戏」→ 进入地图后点击下方「开始连接体检」。")
                .font(k.ty.ui)
                .color(c.text_muted)
                .wrap()
                .w_full(),
        )
        .child(
            row()
                .gap(10.0)
                .center_y()
                .child(
                    Button::new(if s.conn.testing { "正在体检..." } else { "开始连接体检" })
                        .icon(&icons::PLAY)
                        .variant(ButtonVariant::Contrast)
                        .control_size(ControlSize::Large)
                        .disabled(s.conn.testing)
                        .on_press(|st: &mut AppState| st.trigger_probe())
                        .build(k),
                )
                .child(
                    Badge::new(format!("{}:{}", s.config.rcon_host, s.config.rcon_port))
                        .standard()
                        .build(k),
                ),
        )
        .child(check_row("chk-rcon", s.conn.connected, "① RCON TCP 与密码认证", rcon_detail))
        .child(check_row("chk-ver", s.conn.game_version.is_some(), "② Factorio 2.x 运行时与地图状态", ver_detail))
        .child(check_row("chk-helmod", helmod_ok, "③ Helmod 产线规划模组检测", helmod_detail));

    if let Some(err) = &s.conn.error {
        let hint = if err.contains("wrong password") || err.contains("authentication") {
            "排错建议：密码不匹配。请核对第 2 步的 RCON 密码与 Factorio config.ini / 启动参数是否完全一致。"
        } else if err.contains("refused") || err.contains("cannot connect") {
            "排错建议：端口未监听。请确认 ① Factorio 处于「主持多人游戏」而非普通单人模式；② 修改 config.ini 后已重启游戏；③ 端口号一致。"
        } else {
            "排错建议：请检查游戏是否卡在暂停/加载界面，或确认防火墙没有拦截本机端口。"
        };
        body = body.child(notice_box(
            k,
            "chk-err",
            c.danger.icon,
            c.danger.bg,
            &format!("连接失败：{err}"),
            hint,
        ));
    }

    panel(
        k,
        "step-2",
        "启动 Factorio 并进行实时连通性体检",
        Some("我们会自动发送一次只读的 factorio_status 指令来验证 RCON、版本、表面和 Helmod 状态。"),
        body,
    )
}

fn step_connect_ai(s: &AppState, k: &Kit) -> El {
    let c = &k.c;
    let tabs = ["Claude Desktop", "Cursor", "Claude Code (CLI)", "Streamable HTTP"];
    let (snippet, file_hint) = match s.onboarding_client_tab {
        0 => (
            s.config.claude_desktop_json(),
            "配置文件位置：Windows 为 %APPDATA%\\Claude\\claude_desktop_config.json；macOS 为 ~/Library/Application Support/Claude/claude_desktop_config.json。保存后重启 Claude Desktop。",
        ),
        1 => (
            s.config.cursor_mcp_json(),
            "配置文件位置：Cursor 设置 → MCP → Add new global MCP server（~/.cursor/mcp.json），粘贴后刷新即可。",
        ),
        2 => (
            s.config.claude_code_command(),
            "在终端（PowerShell / macOS Terminal）直接执行上方命令，即可将 Factorio MCP 注册到 Claude Code。",
        ),
        _ => (
            format!(
                "{{\n  \"mcpServers\": {{\n    \"factorio\": {{\n      \"url\": \"{}\"\n    }}\n  }}\n}}",
                s.config.http_endpoint_url()
            ),
            "使用 HTTP 模式时，请前往左侧「HTTP 服务与日志」启动内置服务器，再将上方 URL 填入支持 Streamable HTTP 的客户端。",
        ),
    };

    let body = col()
        .w_full()
        .gap(12.0)
        .child(
            row()
                .w_full()
                .gap(12.0)
                .center_y()
                .child(
                    SegmentedControl::new(&tabs, Some(s.onboarding_client_tab))
                        .fit()
                        .on_pick(|st: &mut AppState, idx, _| st.onboarding_client_tab = idx)
                        .build(k),
                )
                .child(el().grow(1.0))
                .child(
                    Switch::new(s.config.read_only)
                        .label("纯只读模式（连 Helmod 产线也禁止写入）")
                        .on_toggle(|st: &mut AppState| {
                            st.config.read_only = !st.config.read_only;
                            let _ = st.config.save();
                        })
                        .build(k),
                ),
        )
        .child(text(file_hint).font(k.ty.small).color(c.text_muted).wrap().w_full())
        .child(code_box(k, "ob-ai-snippet", &snippet, 220.0))
        .child(
            row()
                .gap(10.0)
                .flex_wrap()
                .child(
                    Button::new("一键复制配置")
                        .icon(&icons::COPY)
                        .variant(ButtonVariant::Contrast)
                        .control_size(ControlSize::Large)
                        .on_press(move |st: &mut AppState| {
                            st.sync_config_from_edits();
                            let txt = match st.onboarding_client_tab {
                                0 => st.config.claude_desktop_json(),
                                1 => st.config.cursor_mcp_json(),
                                2 => st.config.claude_code_command(),
                                _ => format!(
                                    "{{\n  \"mcpServers\": {{\n    \"factorio\": {{\n      \"url\": \"{}\"\n    }}\n  }}\n}}",
                                    st.config.http_endpoint_url()
                                ),
                            };
                            st.copy_to_clipboard(&txt, "AI 客户端 MCP 配置");
                        })
                        .build(k),
                )
                .child(if s.onboarding_client_tab == 0 || s.onboarding_client_tab == 1 {
                    let target_client = if s.onboarding_client_tab == 0 {
                        AiClientKind::ClaudeDesktop
                    } else {
                        AiClientKind::Cursor
                    };
                    Button::new(format!("自动写入 {} 配置（自动备份）", target_client.display_name()))
                        .variant(ButtonVariant::Neutral)
                        .control_size(ControlSize::Large)
                        .on_press(move |st: &mut AppState| st.install_ai_client(target_client))
                        .build(k)
                } else {
                    el()
                })
                .child(
                    Button::new("前往完整配置页")
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Large)
                        .on_press(|st: &mut AppState| st.page = NavPage::Config)
                        .build(k),
                ),
        );

    panel(
        k,
        "step-3",
        "将 Factorio MCP 接入你的 AI 客户端",
        Some("已自动填入同目录下的 factorio-mcp 可执行文件路径与你的 RCON 参数（stdio 零窗口开销启动）。"),
        body,
    )
}

fn step_first_try(s: &AppState, k: &Kit) -> El {
    let c = &k.c;
    let prompt_example = "请先调用 factorio_status 检查我的工厂状态，再用 render_map 查看出生点周围地形，最后用 helmod_list_models 列出我目前的 Helmod 产线并给我优化建议。";

    let actions = row()
        .w_full()
        .gap(8.0)
        .flex_wrap()
        .child(
            Button::new("① 读取工厂状态")
                .icon(&icons::PLAY)
                .variant(ButtonVariant::Contrast)
                .control_size(ControlSize::Large)
                .disabled(s.onboarding_try_busy)
                .on_press(|st: &mut AppState| {
                    st.run_onboarding_try("读取工厂状态 (factorio_status)", "factorio_status", "{}");
                })
                .build(k),
        )
        .child(
            Button::new("② 绘制出生点 ASCII 地图")
                .variant(ButtonVariant::Neutral)
                .control_size(ControlSize::Large)
                .disabled(s.onboarding_try_busy)
                .on_press(|st: &mut AppState| {
                    st.run_onboarding_try(
                        "绘制出生点地图 (render_map)",
                        "render_map",
                        r#"{"position":{"x":0,"y":0},"radius":12}"#,
                    );
                })
                .build(k),
        )
        .child(
            Button::new("③ 查看 Helmod 产线")
                .variant(ButtonVariant::Neutral)
                .control_size(ControlSize::Large)
                .disabled(s.onboarding_try_busy)
                .on_press(|st: &mut AppState| {
                    st.run_onboarding_try("查看 Helmod 产线 (helmod_list_models)", "helmod_list_models", "{}");
                })
                .build(k),
        )
        .child(
            Button::new("④ 离线解码示例蓝图（免开游戏）")
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Large)
                .disabled(s.onboarding_try_busy)
                .on_press(|st: &mut AppState| {
                    let args = serde_json::json!({ "blueprint_string": sample_blueprint_string(), "ascii": true }).to_string();
                    st.run_onboarding_try("离线解码蓝图 (blueprint_decode)", "blueprint_decode", &args);
                })
                .build(k),
        );

    let mut try_body = col().w_full().gap(10.0).child(actions);
    if !s.onboarding_try_title.is_empty() {
        try_body = try_body.child(
            text(if s.onboarding_try_busy {
                format!("正在执行：{} ...", s.onboarding_try_title)
            } else {
                format!("最近试跑：{}", s.onboarding_try_title)
            })
            .font(k.ty.small_medium)
            .color(c.text_accent),
        );
    }
    if let Some(err) = &s.onboarding_try_error {
        try_body = try_body.child(notice_box(
            k,
            "ob-try-err",
            c.danger.icon,
            c.danger.bg,
            "执行返回错误",
            err,
        ));
    }
    try_body = try_body.child(code_box(k, "ob-try-out", &s.onboarding_try_output, 220.0));

    col()
        .key("step-4")
        .w_full()
        .gap(14.0)
        .child(panel(
            k,
            "ob-try-panel",
            "立即实战试跑（所见即 AI 所得）",
            Some("点击任意按钮直接调用内置 MCP 工具，验证返回数据格式。第 ④ 项支持完全离线测试。"),
            try_body,
        ))
        .child(panel(
            k,
            "ob-prompt-panel",
            "发给 AI 的推荐开场提示词",
            Some("复制下面这句话发给 Claude / Cursor，马上开始让 AI 协助管理工厂："),
            row()
                .w_full()
                .gap(10.0)
                .center_y()
                .child(
                    text(prompt_example)
                        .font(TextStyle::new(13.0, 400.0).lh(19.0))
                        .color(c.text_base)
                        .wrap()
                        .grow(1.0)
                        .shrink(),
                )
                .child(
                    Button::new("复制提示词")
                        .icon(&icons::COPY)
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Large)
                        .on_press(move |st: &mut AppState| {
                            st.copy_to_clipboard(prompt_example, "开场提示词");
                        })
                        .build(k),
                ),
        ))
}
