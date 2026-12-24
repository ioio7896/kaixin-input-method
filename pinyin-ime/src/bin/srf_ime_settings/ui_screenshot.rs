use super::*;

/// A local illustration, never captures the user's desktop.
fn capture_preview(ui: &mut egui::Ui, model: &SettingsModel) {
    use egui::{pos2, vec2, Align2, Rect, Sense, Shape};
    let width = ui.available_width();
    if width < 152.0 {
        return;
    }
    // Keep the landscape and selection on a single, uniform scale.
    let width = width.min(736.0);
    let h = width / 4.0;
    let (area, response) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
    if !ui.is_rect_visible(area) {
        return;
    }
    response.on_hover_text("截图示意图 · 根据当前框选和快捷操作设置预览");
    let painter = ui.painter_at(area);
    let pos = |x: f32, y: f32| pos2(area.left() + x * width, area.top() + y * h);
    let palette = fluent_palette(ui);
    painter.rect_filled(area, 9.0, Color32::from_rgb(63, 94, 160));
    painter.circle_filled(pos(0.65, 0.31), h * 0.13, Color32::from_rgb(227, 230, 255));
    for (x, y, w, c) in [
        (0.24, 0.28, 0.29, [80, 125, 186]),
        (0.52, 0.15, 0.31, [91, 137, 202]),
        (0.84, 0.33, 0.29, [55, 95, 162]),
        (0.31, 0.41, 0.26, [42, 76, 142]),
    ] {
        let half = |a: f32| a.clamp(0.0, 1.0);
        let point = |t: f32| pos(half(x + w * t), y + (0.76 - y) * t.abs());
        painter.add(Shape::convex_polygon(
            vec![point(-1.0), point(0.0), point(1.0)],
            Color32::from_rgb(c[0], c[1], c[2]),
            Stroke::NONE,
        ));
        painter.add(Shape::convex_polygon(
            vec![point(-0.25), point(0.0), point(0.25)],
            Color32::from_rgb(188, 214, 247),
            Stroke::NONE,
        ));
    }
    painter.rect_filled(
        Rect::from_min_max(pos(0.0, 0.73), area.max),
        egui::Rounding {
            nw: 0.0,
            ne: 0.0,
            sw: 9.0,
            se: 9.0,
        },
        Color32::from_rgb(32, 57, 104),
    );
    let manual = model.screenshot_mode != "current_window";
    let selection = if manual {
        Rect::from_min_max(pos(0.16, 0.11), pos(0.82, 0.70))
    } else {
        area.shrink(5.0)
    };
    if manual {
        for mask in [
            Rect::from_min_max(area.min, pos(1.0, 0.11)),
            Rect::from_min_max(pos(0.0, 0.7), area.max),
            Rect::from_min_max(pos(0.0, 0.11), pos(0.16, 0.7)),
            Rect::from_min_max(pos(0.82, 0.11), pos(1.0, 0.7)),
        ] {
            painter.rect_filled(mask, 0.0, Color32::from_black_alpha(94));
        }
    }
    painter.rect_stroke(
        selection,
        3.0,
        Stroke::new(1.6_f32, Color32::from_rgb(99, 170, 255)),
    );
    if manual {
        for pt in [
            selection.left_top(),
            selection.right_top(),
            selection.left_bottom(),
            selection.right_bottom(),
            selection.center_top(),
            selection.center_bottom(),
            selection.left_center(),
            selection.right_center(),
        ] {
            painter.circle_filled(pt, 3.0, Color32::WHITE);
        }
    }
    let hint = if width < 220.0 && manual {
        "框选"
    } else if !manual {
        "当前窗口"
    } else if model.screenshot_confirm_on_release {
        "松开鼠标立即完成"
    } else {
        "960 × 540"
    };
    let chip = Rect::from_min_size(
        selection.left_top() + vec2(5., 4.),
        vec2(
            (hint.chars().count() as f32 * 12.0 + 12.).min(selection.width() - 10.),
            21.,
        ),
    );
    painter.rect_filled(chip, 4., Color32::from_black_alpha(165));
    painter.text(
        chip.min + vec2(5., 3.),
        Align2::LEFT_TOP,
        hint,
        FontId::proportional(12.0),
        Color32::WHITE,
    );
    if manual && model.screenshot_show_instructions && width >= 360.0 {
        let guide = if model.screenshot_confirm_on_release {
            "空格 + 松手标注"
        } else {
            "拖动调整 · Enter 完成"
        };
        painter.text(
            selection.right_bottom() - vec2(8., 7.),
            Align2::RIGHT_BOTTOM,
            guide,
            FontId::proportional(12.),
            Color32::WHITE,
        );
    }
    if manual && !model.screenshot_confirm_on_release {
        let quick = model.screenshot_show_quick_actions;
        let actions = match (quick, width) {
            (false, _) => "",
            (_, w) if w >= 305. => "复制   另存   OCR   标注   固定",
            (_, w) if w >= 215. => "复制   另存   …",
            _ => "…",
        };
        let action_width = painter
            .layout_no_wrap(actions.into(), FontId::proportional(12.), palette.text)
            .size()
            .x;
        let bar_width = (110.0 + action_width).min(width - 12.);
        let bar = Rect::from_min_size(
            area.right_bottom() - vec2(bar_width + 6., 34.),
            vec2(bar_width, 28.),
        );
        painter.rect(
            bar,
            6.0,
            palette.surface,
            Stroke::new(1.0_f32, palette.border),
        );
        if quick && bar_width >= 110.0 + action_width {
            painter.text(
                bar.left_center() + vec2(8.0, 0.0),
                Align2::LEFT_CENTER,
                actions,
                FontId::proportional(12.0),
                palette.text,
            );
        }
        painter.text(
            bar.right_center() - vec2(53.0, 0.0),
            Align2::RIGHT_CENTER,
            "取消",
            FontId::proportional(12.0),
            palette.muted,
        );
        let confirm =
            Rect::from_center_size(bar.right_center() - vec2(24.0, 0.0), vec2(40.0, 20.0));
        painter.rect_filled(confirm, 4.0, palette.primary_fill());
        painter.text(
            confirm.center(),
            Align2::CENTER_CENTER,
            "完成",
            FontId::proportional(12.0),
            palette.primary_text(),
        );
    }
}

pub(super) fn screenshot_settings_ui(ui: &mut egui::Ui, app: &mut SettingsApp) {
    let palette = fluent_palette(ui);
    capture_preview(ui, &app.model);
    ui.horizontal_wrapped(|ui| {
        ui.weak("模拟截图完成后");
        let mut any = false;
        for (enabled, label) in [
            (app.model.screenshot_copy_after_capture, "复制"),
            (app.model.screenshot_auto_save, "保存图片"),
            (
                app.model.screenshot_auto_save && app.model.screenshot_silent_copy_enabled,
                "保存副本",
            ),
            (
                app.model.screenshot_ocr_after_capture
                    || app.model.screenshot_translate_after_capture,
                "识别文字",
            ),
            (app.model.screenshot_translate_after_capture, "翻译"),
            (app.model.screenshot_show_result_window, "显示结果窗口"),
        ] {
            if enabled {
                status_badge(ui, StatusTone::Info, label);
                any = true;
            }
        }
        if !any {
            ui.weak("未选择操作");
        }
    });
    section_panel(ui, "截图方式", |ui| {
        setting_row(
            ui,
            "截图快捷键",
            "在快捷键页修改截图快捷键",
            |ui| {
                let hotkey = &app.model.screenshot_hotkey;
                let label = if hotkey == "off" {
                    "未启用"
                } else {
                    hotkey.as_str()
                };
                for key in label.split('+') {
                    if ui
                        .add(button(key.trim(), ButtonKind::Key(false)))
                        .on_hover_text("设置快捷键")
                        .clicked()
                    {
                        app.active_section = SettingsSection::Hotkeys;
                        app.reset_section_scroll = true;
                    }
                }
            },
        );
        setting_combo_row(
            ui,
            "截图方案",
            "使用内置原生截图，可智能吸附窗口和控件，也可自由拖动框选。受保护视频、DRM 和安全桌面无法截取；HDR 桌面优先使用 DXGI 高精度采集并转换为 SDR，失败时自动切换截图方式。",
            screenshot_capture_scheme_label(&app.model.screenshot_mode).to_owned(),
            "screenshot_scheme",
            |ui| {
                if ui
                    .selectable_label(app.model.screenshot_mode == "manual_region", "智能框选")
                    .on_hover_text("直接使用系统原生 GPU 捕获路径。")
                    .clicked()
                {
                    app.model.screenshot_mode = "manual_region".to_string();
                }
                if ui
                    .selectable_label(app.model.screenshot_mode == "current_window", "当前窗口")
                    .on_hover_text("直接捕获当前窗口，适合只想快速保存或复制的场景。")
                    .clicked()
                {
                    app.model.screenshot_mode = "current_window".to_string();
                }
            },
        );
        if app.model.screenshot_mode == "current_window" {
            ui.weak("切换到智能框选后，可修改下方选区操作。");
        }
        catalog::SCREENSHOT_CONFIRM_ON_RELEASE.draw(ui, &mut app.model);
        catalog::SCREENSHOT_SHOW_INSTRUCTIONS.draw(ui, &mut app.model);
        catalog::SCREENSHOT_SHOW_QUICK_ACTIONS.draw(ui, &mut app.model);
    });
    section_panel(ui, "截图完成后", |ui| {
        catalog::SCREENSHOT_SHOW_RESULT_WINDOW.draw(ui, &mut app.model);
        catalog::SCREENSHOT_AUTO_SAVE.draw(ui, &mut app.model);
        catalog::SCREENSHOT_COPY_AFTER_CAPTURE.draw(ui, &mut app.model);

        catalog::SCREENSHOT_OCR_AFTER_CAPTURE.draw(ui, &mut app.model);

        let was_translate = app.model.screenshot_translate_after_capture;
        catalog::SCREENSHOT_TRANSLATE_AFTER_CAPTURE.draw(ui, &mut app.model);
        if !was_translate && app.model.screenshot_translate_after_capture {
            app.model.screenshot_ocr_after_capture = true;
        }
        if app.model.screenshot_ocr_after_capture && resolve_desktop_tool("ocr").is_none() {
            ui.label(
                RichText::new("未找到 OCR 程序；自动识别需要安装输入法 + OCR 版。")
                    .small()
                    .color(palette.danger),
            );
        }
        if !app.model.screenshot_auto_save
            && !app.model.screenshot_copy_after_capture
            && !app.model.screenshot_ocr_after_capture
            && !app.model.screenshot_translate_after_capture
        {
            ui.label(
                RichText::new(if app.model.screenshot_show_result_window {
                    "未启用自动动作；截图会保留在结果窗口，关闭窗口后不再保留。"
                } else {
                    "请至少开启保存、复制、OCR 或翻译中的一项，否则截图完成后不会保留。"
                })
                .small()
                .color(palette.danger),
            );
        }
    });
    section_panel(ui, "文件保存", |ui| {
        folder_path_row(
            ui,
            "截图保存目录",
            DEFAULT_SCREENSHOT_DIR_DESCRIPTION,
            &mut app.model.screenshot_save_dir,
            DEFAULT_SCREENSHOT_DIR_HINT,
        );
        catalog::SCREENSHOT_SILENT_COPY_ENABLED.draw(ui, &mut app.model);
        if app.model.screenshot_silent_copy_enabled && !app.model.screenshot_auto_save {
            ui.label(
                RichText::new("副本仅在自动保存原图成功后创建；请同时开启“保存图片”。")
                    .small()
                    .color(palette.danger),
            );
        }
        folder_path_row(
            ui,
            "截图副本目录",
            "仅在静默保存副本开启且目录不为空时使用。",
            &mut app.model.screenshot_silent_copy_dir,
            "选择副本目录",
        );
        if outline_button(ui, "副本保存到桌面")
            .on_hover_text("桌面副本使用与原图相同的文件名；同名时自动递增，不覆盖原有文件。")
            .clicked()
        {
            if let Some(desktop) = screenshot_desktop_dir() {
                app.model.screenshot_silent_copy_dir = desktop.display().to_string();
                app.model.screenshot_silent_copy_enabled = true;
                app.model.screenshot_auto_save = true;
            }
        }
        filename_pattern_row(
            ui,
            "截图命名规则",
            "支持 {timestamp}（含毫秒）、{date}、{time}、{datetime}、{seq}、{app}、{window}、{width}、{height}；不需要写扩展名。",
            &mut app.model.screenshot_name_pattern,
            "{timestamp}",
        );
        catalog::SCREENSHOT_DATE_SUBDIRS.draw(ui, &mut app.model);
        setting_combo_row(
            ui,
            "文件冲突策略",
            "同名截图已存在时选择覆盖，或自动递增为 _002、_003。",
            if app.model.screenshot_conflict_strategy == "overwrite" {
                "覆盖"
            } else {
                "自动递增"
            }
            .to_owned(),
            "screenshot_conflict_strategy",
            |ui| {
                selectable_string(
                    ui,
                    &mut app.model.screenshot_conflict_strategy,
                    "increment",
                    "自动递增",
                );
                selectable_string(
                    ui,
                    &mut app.model.screenshot_conflict_strategy,
                    "overwrite",
                    "覆盖",
                );
            },
        );
        setting_combo_row(
            ui,
            "截图格式",
            "托盘截图自动保存的图片格式。",
            screenshot_format_label(&app.model.screenshot_format).to_owned(),
            "screenshot_format",
            |ui| {
                selectable_string(ui, &mut app.model.screenshot_format, "png", "PNG");
                selectable_string(ui, &mut app.model.screenshot_format, "jpg", "JPG");
            },
        );
    });
}

#[cfg(windows)]
fn screenshot_desktop_dir() -> Option<std::path::PathBuf> {
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{FOLDERID_Desktop, SHGetKnownFolderPath};
    let mut raw = std::ptr::null_mut();
    let status = unsafe { SHGetKnownFolderPath(&FOLDERID_Desktop, 0, 0, &mut raw) };
    if status < 0 || raw.is_null() {
        return None;
    }
    let len = unsafe { (0..).take_while(|&index| *raw.add(index) != 0).count() };
    let path = std::path::PathBuf::from(String::from_utf16_lossy(unsafe {
        std::slice::from_raw_parts(raw, len)
    }));
    unsafe { CoTaskMemFree(raw.cast()) };
    Some(path)
}

#[cfg(not(windows))]
fn screenshot_desktop_dir() -> Option<std::path::PathBuf> {
    None
}
