//! Root Rune view shell (`SplitView` + `Sidebar` + `Toolbar` + page content + `ToastRegion`).

pub mod blueprint_view;
pub mod canvas;
pub mod config_view;
pub mod debugger;
pub mod logs_view;
pub mod onboarding;
pub mod stream_view;

use rune::{Color, Cx, El, ScrollSpec, TextStyle, col, el, icon, row, text};
use rune_kit::{
    Badge, BadgeVariant, Button, ButtonVariant, ControlSize, Kit, Sidebar, SidebarRow,
    SidebarSection, SplitView, Toast, ToastRegion, Toolbar,
};

use crate::icons;
use crate::state::{AppState, NavPage, ThemePref};
use crate::theme;

pub fn view(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let dark = s.is_dark(cx.system_dark());
    let k = theme::kit(dark);

    // Pure transparent OBS overlay mode: zero opaque shell/toolbar/sidebar, alpha=0 canvas!
    if s.transparent_overlay && s.page == NavPage::Stream {
        return rune_kit::root(
            col()
                .key("root")
                .w_full()
                .h_full()
                .fill(Color::TRANSPARENT)
                .child(stream_view::view(s, k)),
            Vec::new(),
        );
    }

    let sidebar_el = build_sidebar(s, k, dark);
    let main_el = build_main_pane(s, k);
    let toolbar = build_toolbar(s, k, dark);

    let shell = SplitView::new(main_el)
        .sidebar(&s.sidebar, |st: &mut AppState| &mut st.sidebar, sidebar_el)
        .toolbar(toolbar)
        .titlebar_inset(cx.titlebar_inset())
        .reduced_motion(cx.is_reduced_motion())
        .build(k);

    let mut overlays = Vec::new();
    if let Some(t) = &s.toast {
        let mut toast = Toast::new(format!("toast-{}", t.id), t.title.clone())
            .on_close(|st: &mut AppState| st.toast = None);
        if let Some(d) = &t.detail {
            toast = toast.description(d.clone());
        }
        let glyph = if t.is_error {
            icon(&icons::ALERT, 16.0).color(k.c.danger.icon)
        } else {
            icon(&icons::CHECK_CIRCLE, 16.0).color(k.c.success.icon)
        };
        toast = toast.lead(glyph);
        overlays.push(ToastRegion::new().toast(toast.build(k)).build(k));
    }

    rune_kit::root(
        col().key("root").w_full().h_full().fill(k.c.page).child(shell),
        overlays,
    )
}

fn build_sidebar(s: &AppState, k: &Kit, dark: bool) -> El {
    let c = &k.c;
    let status_dot_color = if s.conn.connected {
        c.success.icon
    } else if s.conn.error.is_some() {
        c.danger.icon
    } else {
        c.warning.icon
    };
    let status_text = if s.conn.testing {
        "正在连接 RCON...".to_owned()
    } else if s.conn.connected {
        format!(
            "已连接 · Factorio {}",
            s.conn.game_version.as_deref().unwrap_or("2.x")
        )
    } else if s.conn.error.is_some() {
        "RCON 连接失败".to_owned()
    } else {
        "未连接游戏".to_owned()
    };

    let brand = col()
        .key("brand")
        .w_full()
        .gap(8.0)
        .px(6.0)
        .pt(2.0)
        .pb(4.0)
        .child(
            row()
                .gap(8.0)
                .center_y()
                .child(
                    row()
                        .size(26.0, 26.0)
                        .radius(6.0)
                        .fill(c.bg_accent)
                        .center()
                        .child(icon(&icons::GEAR, 15.0).color(c.text_contrast)),
                )
                .child(
                    col()
                        .gap(1.0)
                        .child(text("Factorio MCP").font(k.ty.ui_medium).color(c.text_base))
                        .child(
                            text(format!("v{} · Rust + Rune", env!("CARGO_PKG_VERSION")))
                                .font(k.ty.small)
                                .color(c.text_faint),
                        ),
                ),
        )
        .child(
            row()
                .key("conn-pill")
                .w_full()
                .px(8.0)
                .py(5.0)
                .radius(k.radius.md)
                .fill(c.layer_01)
                .border(0.5, c.border_base)
                .gap(7.0)
                .center_y()
                .child(el().size(7.0, 7.0).radius(3.5).fill(status_dot_color))
                .child(
                    text(status_text)
                        .font(k.ty.small)
                        .color(c.text_muted)
                        .truncate()
                        .shrink(),
                ),
        );

    let done_steps = s.onboarding_checks_count();
    let guide_badge = if s.config.onboarding_completed || done_steps >= 5 {
        "完成".to_owned()
    } else {
        format!("{done_steps}/5")
    };

    let http_badge = if s.http_running { "运行中" } else { "关闭" };

    let footer = col()
        .key("sb-footer")
        .w_full()
        .gap(6.0)
        .child(
            Button::new(if s.conn.testing { "检测中..." } else { "测试 RCON 连接" })
                .icon(&icons::REFRESH)
                .variant(ButtonVariant::Contrast)
                .control_size(ControlSize::Large)
                .disabled(s.conn.testing)
                .on_press(|st: &mut AppState| st.trigger_probe())
                .build(k)
                .w_full(),
        )
        .child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(
                    Button::new(if dark { "切换浅色" } else { "切换深色" })
                        .icon(&icons::SUN_MOON)
                        .variant(ButtonVariant::GhostMuted)
                        .control_size(ControlSize::Regular)
                        .on_press(move |st: &mut AppState| {
                            st.theme = if dark { ThemePref::Light } else { ThemePref::Dark };
                        })
                        .build(k)
                        .grow(1.0),
                ),
        );

    Sidebar::new()
        .label("主导航")
        .header(brand)
        .section(
            SidebarSection::new("入门与直播")
                .key("sec-start")
                .row(
                    SidebarRow::new("新手引导")
                        .icon(&icons::COMPASS)
                        .badge(guide_badge)
                        .selected(s.page == NavPage::Onboarding)
                        .on_select(|st: &mut AppState, _| st.page = NavPage::Onboarding)
                        .build(k)
                        .key("nav-onboarding"),
                )
                .row(
                    SidebarRow::new("直播演出看板")
                        .icon(&icons::BROADCAST)
                        .badge("OBS")
                        .selected(s.page == NavPage::Stream)
                        .on_select(|st: &mut AppState, _| st.page = NavPage::Stream)
                        .build(k)
                        .key("nav-stream"),
                ),
        )
        .section(
            SidebarSection::new("配置与调试")
                .key("sec-work")
                .row(
                    SidebarRow::new("连接与配置")
                        .icon(&icons::SLIDERS)
                        .selected(s.page == NavPage::Config)
                        .on_select(|st: &mut AppState, _| {
                            st.refresh_ini_status();
                            st.page = NavPage::Config;
                        })
                        .build(k)
                        .key("nav-config"),
                )
                .row(
                    SidebarRow::new("工具调试器")
                        .icon(&icons::WRENCH)
                        .badge(format!("{}", s.tool_specs.len()))
                        .selected(s.page == NavPage::Debugger)
                        .on_select(|st: &mut AppState, _| st.page = NavPage::Debugger)
                        .build(k)
                        .key("nav-debugger"),
                )
                .row(
                    SidebarRow::new("蓝图与蓝图库")
                        .icon(&icons::BLUEPRINT)
                        .selected(s.page == NavPage::Blueprint)
                        .on_select(|st: &mut AppState, _| {
                            st.refresh_library();
                            st.page = NavPage::Blueprint;
                        })
                        .build(k)
                        .key("nav-blueprint"),
                )
                .row(
                    SidebarRow::new("HTTP 服务与日志")
                        .icon(&icons::ACTIVITY)
                        .badge(http_badge)
                        .selected(s.page == NavPage::Logs)
                        .on_select(|st: &mut AppState, _| st.page = NavPage::Logs)
                        .build(k)
                        .key("nav-logs"),
                ),
        )
        .footer(footer)
        .build(k)
}

fn build_toolbar(s: &AppState, k: &Kit, _dark: bool) -> Toolbar {
    let title = match s.page {
        NavPage::Onboarding => format!("新手引导 · 第 {} / 5 步", s.onboarding_step + 1),
        NavPage::Stream => "直播演出看板 · 实时 AI 操作过程 (OBS)".to_owned(),
        NavPage::Config => "连接配置与 AI 客户端接入".to_owned(),
        NavPage::Debugger => format!("MCP 工具调试器（{} 个零作弊工具）", s.tool_specs.len()),
        NavPage::Blueprint => "离线蓝图 2D 工程图、变换与本地蓝图库".to_owned(),
        NavPage::Logs => "Streamable HTTP MCP 服务与调用日志".to_owned(),
    };

    let mut tb = Toolbar::new().title(title);
    tb = tb.trailing(
        Badge::new(if s.config.read_only { "纯只读 · 零作弊" } else { "零作弊公平模式" })
            .variant(BadgeVariant::Accent)
            .standard()
            .build(k),
    );
    if let Some(ref hm) = s.conn.helmod_version {
        tb = tb.trailing(
            Badge::new(format!("Helmod {hm}"))
                .variant(BadgeVariant::Neutral)
                .standard()
                .build(k),
        );
    }
    if let Some(ms) = s.conn.latency_ms
        && s.conn.connected
    {
        tb = tb.trailing(
            Badge::new(format!("{ms} ms"))
                .variant(BadgeVariant::Subtle)
                .standard()
                .build(k),
        );
    }
    tb
}

fn build_main_pane(s: &AppState, k: &Kit) -> El {
    if s.page == NavPage::Stream {
        return col()
            .key("main-stream")
            .w_full()
            .h_full()
            .min_h(0.0)
            .fill(k.c.bg_base)
            .px(8.0)
            .py(6.0)
            .child(stream_view::view(s, k));
    }
    let content = match s.page {
        NavPage::Onboarding => onboarding::view(s, k),
        NavPage::Stream => unreachable!(),
        NavPage::Config => config_view::view(s, k),
        NavPage::Debugger => debugger::view(s, k),
        NavPage::Blueprint => blueprint_view::view(s, k),
        NavPage::Logs => logs_view::view(s, k),
    };
    col()
        .key("main-scroll")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(k.c.bg_base)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(
            col()
                .key("main-inner")
                .w_full()
                .px(20.0)
                .py(16.0)
                .gap(12.0)
                .child(content),
        )
}

/// Reusable panel box with subtle border and warm elevation.
pub fn panel(k: &Kit, key: &str, title: &str, subtitle: Option<&str>, body: El) -> El {
    let c = &k.c;
    let mut header = col().gap(2.0).child(
        text(title)
            .font(TextStyle::new(14.0, 600.0).lh(20.0))
            .color(c.text_base),
    );
    if let Some(sub) = subtitle {
        header = header.child(text(sub).font(k.ty.small).color(c.text_muted).wrap().w_full());
    }
    col()
        .key(key)
        .w_full()
        .padding(16.0)
        .gap(12.0)
        .radius(k.radius.lg)
        .fill(c.layer_01)
        .border(0.75, c.border_base)
        .child(header)
        .child(body)
}

/// Reusable monospace code/output display box.
pub fn code_box(k: &Kit, key: &str, content: &str, max_h: f32) -> El {
    let c = &k.c;
    let display = if content.is_empty() {
        "（暂无输出）"
    } else {
        content
    };
    col()
        .key(key)
        .w_full()
        .max_h(max_h)
        .padding(12.0)
        .radius(k.radius.md)
        .fill(c.bg_deep)
        .border(0.5, c.border_base)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(
            text(display)
                .font(TextStyle::new(12.0, 400.0).lh(17.5).mono())
                .color(if content.is_empty() {
                    c.text_faint
                } else {
                    c.text_base
                })
                .wrap()
                .w_full(),
        )
}

/// Reusable status banner (info / success / warning / danger).
pub fn notice_box(k: &Kit, key: &str, color: Color, bg: Color, title: &str, body: &str) -> El {
    row()
        .key(key)
        .w_full()
        .padding(12.0)
        .gap(10.0)
        .radius(k.radius.md)
        .fill(bg)
        .border(0.75, color)
        .items_start()
        .child(el().w(3.0).h(32.0).radius(1.5).fill(color))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .gap(3.0)
                .child(text(title).font(k.ty.ui_medium).color(color))
                .child(text(body).font(k.ty.small).color(k.c.text_muted).wrap().w_full()),
        )
}
