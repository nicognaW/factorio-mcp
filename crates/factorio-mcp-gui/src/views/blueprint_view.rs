//! Offline blueprint decoder, GPU 2D CAD previewer, transform toolbar, and local blueprint library browser.

use rune::{El, ScrollSpec, col, el, row, text};
use rune_kit::{Badge, Button, ButtonVariant, ControlSize, Kit, TextArea};

use super::{canvas, code_box, notice_box, panel};
use crate::icons;
use crate::state::{AppState, sample_blueprint_string};

pub fn view(s: &AppState, k: &Kit) -> El {
    let c = &k.c;

    let mut top = col()
        .w_full()
        .gap(10.0)
        .child(
            TextArea::new(&s.bp_input_edit)
                .placeholder("粘贴以 0 开头的 Factorio 蓝图交换字符串...")
                .width(None)
                .rows(4)
                .max_height(120.0)
                .on_edit(|st: &mut AppState| &mut st.bp_input_edit)
                .build(k)
                .key("bp-input"),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .flex_wrap()
                .center_y()
                .child(
                    Button::new("解析并预览")
                        .icon(&icons::PLAY)
                        .variant(ButtonVariant::Contrast)
                        .control_size(ControlSize::Large)
                        .on_press(|st: &mut AppState| st.decode_current_blueprint())
                        .build(k),
                )
                .child(
                    Button::new("顺时针旋转 90°")
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Large)
                        .on_press(|st: &mut AppState| st.transform_current_blueprint(1, false))
                        .build(k),
                )
                .child(
                    Button::new("水平镜像")
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Large)
                        .on_press(|st: &mut AppState| st.transform_current_blueprint(0, true))
                        .build(k),
                )
                .child(
                    Button::new(if s.bp_bom_busy { "对比中..." } else { "对比游戏物流库存" })
                        .variant(ButtonVariant::Neutral)
                        .control_size(ControlSize::Large)
                        .disabled(s.bp_bom_busy)
                        .on_press(|st: &mut AppState| st.compare_current_blueprint_bom())
                        .build(k),
                )
                .child(
                    Button::new(if s.bp_capture_busy { "捕获中..." } else { "从游戏捕获蓝图" })
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Large)
                        .disabled(s.bp_capture_busy)
                        .on_press(|st: &mut AppState| st.capture_blueprint_from_game())
                        .build(k),
                )
                .child(
                    Button::new("载入示例蓝图")
                        .variant(ButtonVariant::GhostMuted)
                        .control_size(ControlSize::Regular)
                        .on_press(|st: &mut AppState| {
                            st.bp_input_edit.replace_text(sample_blueprint_string());
                            st.decode_current_blueprint();
                        })
                        .build(k),
                )
                .child(
                    Button::new("复制蓝图串")
                        .icon(&icons::COPY)
                        .variant(ButtonVariant::GhostMuted)
                        .control_size(ControlSize::Regular)
                        .on_press(|st: &mut AppState| {
                            let txt = st.bp_input_edit.text.clone();
                            st.copy_to_clipboard(&txt, "蓝图字符串");
                        })
                        .build(k),
                ),
        );

    if let Some(err) = &s.bp_error {
        top = top.child(notice_box(
            k,
            "bp-err",
            c.danger.icon,
            c.danger.bg,
            "蓝图解码失败",
            err,
        ));
    }

    if let Some(err) = &s.bp_bom_error {
        top = top.child(notice_box(
            k,
            "bp-bom-err",
            c.danger.icon,
            c.danger.bg,
            "物流库存缺料对比失败",
            err,
        ));
    } else if let Some(bom) = &s.bp_bom_visual {
        top = top.child(
            col()
                .w_full()
                .gap(6.0)
                .child(text("物流库存缺料对比结果 (blueprint_bom_compare)").font(k.ty.small_medium).color(c.text_accent))
                .child(canvas::bom_card(k, bom)),
        );
    }

    let cad_view = if let Some(bv) = &s.bp_visual {
        canvas::blueprint_canvas(k, bv, 540.0, 280.0)
    } else {
        col()
            .key("bp-cad-empty")
            .w_full()
            .h(240.0)
            .center()
            .radius(k.radius.md)
            .fill(c.bg_deep)
            .border(0.5, c.border_base)
            .child(
                text("（蓝图集 / 规划器不含单张网格图，请查看右侧结构摘要，或粘贴单张蓝图预览 2D 工程图）")
                    .font(k.ty.small)
                    .color(c.text_faint)
                    .wrap(),
            )
    };

    let preview_split = row()
        .key("bp-split")
        .w_full()
        .gap(14.0)
        .items_start()
        .child(
            col()
                .grow(1.45)
                .shrink()
                .gap(6.0)
                .child(text("2D 蓝图工程图（实体配色 + 传送带/机械臂朝向 + 物料图例）").font(k.ty.small_medium).color(c.text_accent))
                .child(cad_view),
        )
        .child(
            col()
                .grow(1.0)
                .shrink()
                .gap(6.0)
                .child(text("结构元数据 (JSON)").font(k.ty.small_medium).color(c.text_muted))
                .child(code_box(k, "bp-sum-box", &s.bp_summary, 330.0)),
        );

    // Local library browser
    let mut lib_rows = col().key("lib-list").w_full().gap(6.0);
    if s.bp_library_entries.is_empty() {
        lib_rows = lib_rows.child(
            text(format!(
                "本地蓝图库暂无条目（目录：{}）。可通过 MCP 工具 library_save 或 blueprint_capture(save_to_library=...) 保存。",
                s.config.library_root
            ))
            .font(k.ty.small)
            .color(c.text_faint)
            .wrap()
            .w_full(),
        );
    } else {
        for entry in &s.bp_library_entries {
            let p = entry.path.clone();
            let row_el = row()
                .key(format!("lib-entry-{}", entry.path))
                .role("button")
                .w_full()
                .px(10.0)
                .py(8.0)
                .radius(k.radius.md)
                .fill(c.bg_deep)
                .border(0.5, c.border_base)
                .hover(c.hover)
                .gap(10.0)
                .center_y()
                .on_press(move |st: &mut AppState| st.load_library_blueprint(&p))
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .gap(1.0)
                        .child(text(&entry.path).font(k.ty.ui_medium).color(c.text_base).truncate())
                        .child(
                            text(entry.label.as_deref().unwrap_or("（无标签）"))
                                .font(k.ty.small)
                                .color(c.text_muted)
                                .truncate(),
                        ),
                )
                .child(Badge::new(&entry.kind).standard().build(k))
                .child(if let Some(n) = entry.entity_count {
                    Badge::new(format!("{n} 实体")).build(k)
                } else {
                    el()
                });
            lib_rows = lib_rows.child(row_el);
        }
    }

    let lib_body = col()
        .w_full()
        .gap(10.0)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    text(format!("目录：{}", s.config.library_root))
                        .font(k.ty.small)
                        .color(c.text_muted)
                        .truncate()
                        .grow(1.0)
                        .shrink(),
                )
                .child(
                    Button::new("打开目录")
                        .variant(ButtonVariant::GhostMuted)
                        .control_size(ControlSize::Regular)
                        .on_press(|st: &mut AppState| st.open_library_folder())
                        .build(k),
                )
                .child(
                    Button::new("刷新蓝图库")
                        .icon(&icons::REFRESH)
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Regular)
                        .on_press(|st: &mut AppState| st.refresh_library())
                        .build(k),
                ),
        )
        .child(
            col()
                .w_full()
                .max_h(190.0)
                .scroll(ScrollSpec { stick_bottom: false })
                .child(lib_rows),
        );

    col()
        .key("blueprint-view")
        .w_full()
        .gap(16.0)
        .child(panel(
            k,
            "bp-decoder",
            "离线蓝图 2D 工程图与变换调试",
            Some("无需连接游戏即可解码蓝图/蓝图集，以 2D 工程蓝图方式预览每个实体尺寸、朝向与配色物料清单，支持离线旋转与镜像。"),
            top.child(preview_split),
        ))
        .child(panel(
            k,
            "bp-library",
            "本地文件蓝图库",
            Some("点击任意蓝图条目即可立即载入上方解析器查看 2D 工程图与结构信息。"),
            lib_body,
        ))
}
