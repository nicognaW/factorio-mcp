//! Embedded Streamable HTTP MCP server controls + live request / RCON call log stream.

use rune::{El, ScrollSpec, col, el, row, text};
use rune_kit::{Badge, BadgeVariant, Button, ButtonVariant, ControlSize, Kit, TextInput};

use super::{notice_box, panel};
use crate::icons;
use crate::state::AppState;

pub fn view(s: &AppState, k: &Kit) -> El {
    let c = &k.c;

    let mut srv_body = col()
        .w_full()
        .gap(12.0)
        .child(
            row()
                .w_full()
                .gap(10.0)
                .items_end()
                .child(
                    col()
                        .w(180.0)
                        .gap(4.0)
                        .child(text("监听地址").font(k.ty.small_medium).color(c.text_muted))
                        .child(
                            TextInput::new(&s.edit_http_host)
                                .placeholder("127.0.0.1")
                                .width(None)
                                .disabled(s.http_running)
                                .on_edit(|st: &mut AppState| &mut st.edit_http_host)
                                .build(k)
                                .key("http-host"),
                        ),
                )
                .child(
                    col()
                        .w(110.0)
                        .gap(4.0)
                        .child(text("端口").font(k.ty.small_medium).color(c.text_muted))
                        .child(
                            TextInput::new(&s.edit_http_port)
                                .placeholder("8765")
                                .width(None)
                                .disabled(s.http_running)
                                .on_edit(|st: &mut AppState| &mut st.edit_http_port)
                                .build(k)
                                .key("http-port"),
                        ),
                )
                .child(
                    Button::new(if s.http_busy {
                        "处理中..."
                    } else if s.http_running {
                        "停止 HTTP MCP 服务"
                    } else {
                        "启动 HTTP MCP 服务"
                    })
                    .icon(&icons::PLAY)
                    .variant(if s.http_running {
                        ButtonVariant::Danger
                    } else {
                        ButtonVariant::Contrast
                    })
                    .control_size(ControlSize::Large)
                    .disabled(s.http_busy)
                    .on_press(|st: &mut AppState| st.toggle_http_server())
                    .build(k),
                )
                .child(el().grow(1.0))
                .child(
                    Badge::new(if s.http_running { "运行中" } else { "已停止" })
                        .variant(if s.http_running {
                            BadgeVariant::Accent
                        } else {
                            BadgeVariant::Subtle
                        })
                        .standard()
                        .build(k),
                ),
        );

    if let Some(addr) = &s.http_addr {
        let addr_copy = addr.clone();
        srv_body = srv_body.child(
            row()
                .w_full()
                .px(12.0)
                .py(8.0)
                .radius(k.radius.md)
                .fill(c.bg_deep)
                .border(0.5, c.success.icon)
                .gap(10.0)
                .center_y()
                .child(text(format!("端点地址：{addr}")).font(k.ty.small_medium).color(c.success.fg))
                .child(el().grow(1.0))
                .child(
                    Button::new("复制端点 URL")
                        .icon(&icons::COPY)
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Regular)
                        .on_press(move |st: &mut AppState| {
                            st.copy_to_clipboard(&addr_copy, "HTTP MCP 端点 URL");
                        })
                        .build(k),
                ),
        );
    }

    if let Some(err) = &s.http_error {
        srv_body = srv_body.child(notice_box(
            k,
            "http-err",
            c.danger.icon,
            c.danger.bg,
            "HTTP 服务异常",
            err,
        ));
    }

    let mut log_rows = col().key("log-rows").w_full().gap(6.0);
    if s.logs.is_empty() {
        log_rows = log_rows.child(
            text("暂无调用日志。启动 HTTP MCP 服务、或在「工具调试器 / Lua REPL / 新手引导」中执行任何操作，都会在此实时记录耗时与结果。")
                .font(k.ty.small)
                .color(c.text_faint)
                .wrap()
                .w_full(),
        );
    } else {
        for (idx, ev) in s.logs.iter().enumerate() {
            let status_color = if ev.ok { c.success.icon } else { c.danger.icon };
            log_rows = log_rows.child(
                row()
                    .key(format!("log-{idx}"))
                    .w_full()
                    .px(10.0)
                    .py(7.0)
                    .radius(k.radius.md)
                    .fill(c.bg_deep)
                    .border(0.5, c.border_base)
                    .gap(10.0)
                    .center_y()
                    .child(el().size(7.0, 7.0).radius(3.5).fill(status_color))
                    .child(text(&ev.timestamp).font(k.ty.small).color(c.text_faint))
                    .child(Badge::new(&ev.source).build(k))
                    .child(text(&ev.tool).font(k.ty.small_medium).color(c.text_base))
                    .child(Badge::new(format!("{} ms", ev.duration_ms)).build(k))
                    .child(
                        text(&ev.summary)
                            .font(k.ty.small)
                            .color(if ev.ok { c.text_muted } else { c.danger.fg })
                            .truncate()
                            .grow(1.0)
                            .shrink(),
                    ),
            );
        }
    }

    let log_body = col()
        .w_full()
        .gap(10.0)
        .child(
            row()
                .w_full()
                .center_y()
                .child(
                    text(format!("最近 {} 条调用记录（倒序）", s.logs.len()))
                        .font(k.ty.small)
                        .color(c.text_muted),
                )
                .child(el().grow(1.0))
                .child(
                    Button::new("清空日志")
                        .variant(ButtonVariant::GhostMuted)
                        .control_size(ControlSize::Regular)
                        .on_press(|st: &mut AppState| st.logs.clear())
                        .build(k),
                ),
        )
        .child(
            col()
                .w_full()
                .h(340.0)
                .scroll(ScrollSpec { stick_bottom: false })
                .child(log_rows),
        );

    col()
        .key("logs-view")
        .w_full()
        .gap(16.0)
        .child(panel(
            k,
            "http-panel",
            "内置 Streamable HTTP MCP 服务器",
            Some("除 Claude Desktop / Cursor 的 stdio 模式外，也可直接在此开启本地 HTTP MCP 端点并实时观察所有工具请求。"),
            srv_body,
        ))
        .child(panel(
            k,
            "log-panel",
            "实时 MCP / RCON 调用日志",
            Some("记录来自 GUI 调试器、Lua REPL、连接体检及 HTTP MCP 客户端的每次调用耗时与摘要。"),
            log_body,
        ))
}
