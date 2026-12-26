use super::compatibility::compatibility_game_controls_ui;
use super::*;
use std::sync::RwLock;

// Theme switches update a process-wide value that render tests read across frames.
static DESIGN_STYLE_LOCK: RwLock<()> = RwLock::new(());

const LONG_DESCRIPTION: &str = "配置、词库、剪贴板和日志所在目录。路径与说明较长时应自动换行，操作按钮应保留足够空间，下一项设置不能覆盖当前内容。";

pub(super) fn with_layout(
    width: f32,
    spacing: f32,
    scale: f32,
    mut render: impl FnMut(&mut egui::Ui),
) {
    let _style = DESIGN_STYLE_LOCK.read().unwrap();
    let ctx = egui::Context::default();
    fonts::install_cjk_fonts(&ctx);
    enforce_settings_min_font_size(&ctx);
    // A second frame verifies the settled layout after font and DPI initialization.
    for _ in 0..2 {
        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width + 36.0, 3000.0),
            )),
            ..Default::default()
        };
        input
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(scale);
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::none().inner_margin(egui::Margin::same(18.0)))
                .show(ctx, |ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(spacing, spacing);
                    render(ui);
                });
        });
    }
}

fn assert_inside(rect: egui::Rect, bounds: egui::Rect) {
    assert!(
        rect.left() >= bounds.left() - 1.0,
        "left overflow: {rect:?} / {bounds:?}"
    );
    assert!(
        rect.right() <= bounds.right() + 1.0,
        "right overflow: {rect:?} / {bounds:?}"
    );
}

#[test]
fn custom_switch_handles_pointer_and_keyboard_and_respects_disabled_state() {
    let _style = DESIGN_STYLE_LOCK.read().unwrap();
    let ctx = egui::Context::default();
    let mut value = false;
    let mut id = egui::Id::NULL;
    let mut center = egui::Pos2::ZERO;
    let mut frame = |events, enabled| {
        let mut changed = false;
        let _ = ctx.run(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let response = ui
                        .add_enabled_ui(enabled, |ui| capsule_switch(ui, &mut value))
                        .inner;
                    id = response.id;
                    center = response.rect.center();
                    changed = response.changed();
                });
            },
        );
        (value, changed, id, center)
    };
    let (_, _, _, center) = frame(Vec::new(), true);
    let mouse = |pressed| egui::Event::PointerButton {
        pos: center,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    frame(vec![egui::Event::PointerMoved(center), mouse(true)], true);
    let (value, changed, id, _) = frame(vec![mouse(false)], true);
    assert!(value && changed);

    ctx.memory_mut(|memory| memory.request_focus(id));
    let enter = egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    let (value, changed, _, _) = frame(vec![enter], true);
    assert!(!value && changed);

    frame(Vec::new(), false);
    frame(vec![mouse(true)], false);
    let (value, changed, _, _) = frame(vec![mouse(false)], false);
    assert!(!value && !changed);
}

#[test]
fn responsive_columns_never_overlap_at_small_spacing() {
    for width in [
        240.0, 320.0, 440.0, 519.0, 520.0, 552.0, 600.0, 780.0, 792.0, 900.0,
    ] {
        for spacing in [0.0, 3.0, 9.0] {
            for scale in [1.0, 1.5] {
                with_layout(width, spacing, scale, |ui| {
                    let bounds = ui.available_rect_before_wrap();
                    let mut text_rect = egui::Rect::NOTHING;
                    let mut controls = Vec::new();
                    let row = ui
                        .scope(|ui| {
                            responsive_settings_row(
                                ui,
                                320.0,
                                |ui| {
                                    text_rect =
                                        ui.add(egui::Label::new(LONG_DESCRIPTION).wrap()).rect;
                                },
                                |ui| {
                                    let mut path = "C:/资料/开心输入法/截图".to_string();
                                    controls.push(
                                        ui.add_sized(
                                            [bounded_control_width(ui, 260.0), 24.0],
                                            TextEdit::singleline(&mut path),
                                        )
                                        .rect,
                                    );
                                    controls.push(outline_button(ui, "选择").rect);
                                    controls.push(outline_button(ui, "清除").rect);
                                },
                            );
                        })
                        .response
                        .rect;
                    assert_inside(row, bounds);
                    assert_inside(text_rect, bounds);
                    for (index, control) in controls.iter().enumerate() {
                        assert_inside(*control, bounds);
                        assert!(
                            !control.intersects(text_rect),
                            "text/control overlap: {text_rect:?} / {control:?}"
                        );
                        assert!(
                            row.contains_rect(*control),
                            "row failed to grow: {row:?} / {control:?}"
                        );
                        for other in &controls[..index] {
                            assert!(
                                !control.intersects(*other),
                                "wrapped controls overlap: {control:?} / {other:?}"
                            );
                        }
                    }
                });
            }
        }
    }
}

#[test]
fn actual_settings_rows_fit_and_reserve_wrapped_height() {
    for width in [240.0, 320.0, 440.0, 520.0, 560.0, 600.0, 792.0, 900.0] {
        for spacing in [0.0, 9.0] {
            with_layout(width, spacing, 1.5, |ui| {
                let bounds = ui.available_rect_before_wrap();
                let mut rows = Vec::new();
                let mut path = "C:/资料/开心输入法/截图/较长的保存目录".to_string();
                rows.push(
                    ui.scope(|ui| {
                        data_location_row(
                            ui,
                            "本地数据目录",
                            LONG_DESCRIPTION,
                            Path::new(&path),
                            |ui| {
                                outline_button(ui, "打开");
                            },
                        );
                    })
                    .response
                    .rect,
                );
                rows.push(
                    ui.scope(|ui| {
                        folder_path_row(
                            ui,
                            "截图保存目录",
                            LONG_DESCRIPTION,
                            &mut path,
                            "默认目录",
                        );
                    })
                    .response
                    .rect,
                );
                rows.push(
                    ui.scope(|ui| {
                        executable_path_row(
                            ui,
                            "翻译工具路径",
                            LONG_DESCRIPTION,
                            &mut path,
                            "选择程序",
                        );
                    })
                    .response
                    .rect,
                );
                rows.push(
                    ui.scope(|ui| {
                        filename_pattern_row(ui, "文件名模板", LONG_DESCRIPTION, &mut path, "模板");
                    })
                    .response
                    .rect,
                );
                rows.push(
                    ui.scope(|ui| {
                        setting_slider_usize(ui, "外观密度", LONG_DESCRIPTION, &mut 100, 50..=150);
                    })
                    .response
                    .rect,
                );
                rows.push(
                    ui.scope(|ui| {
                        setting_slider_f64(ui, "缩放比例", LONG_DESCRIPTION, &mut 1.0, 0.5..=2.0);
                    })
                    .response
                    .rect,
                );
                rows.push(
                    ui.scope(|ui| {
                        setting_toggle(ui, "全局隐私模式", LONG_DESCRIPTION, &mut false);
                    })
                    .response
                    .rect,
                );
                rows.push(
                    ui.scope(|ui| {
                        setting_combo_row(
                            ui,
                            "候选排列",
                            LONG_DESCRIPTION,
                            "竖排",
                            "layout_test",
                            |ui| {
                                ui.label("横排");
                            },
                        );
                    })
                    .response
                    .rect,
                );
                rows.push(
                    ui.scope(|ui| {
                        privacy_process_list_row(ui, "永不学习", LONG_DESCRIPTION, &mut path);
                    })
                    .response
                    .rect,
                );
                for (index, row) in rows.iter().enumerate() {
                    assert_inside(*row, bounds);
                    if index > 0 {
                        assert!(
                            row.top() >= rows[index - 1].bottom() - 1.0,
                            "rows overlap at width={width}, spacing={spacing}: {:?} / {row:?}",
                            rows[index - 1]
                        );
                    }
                }
            });
        }
    }
}

#[test]
fn compatibility_controls_have_no_overlapping_labels() {
    let _style = DESIGN_STYLE_LOCK.read().unwrap();
    for width in [240.0, 320.0, 440.0, 600.0, 840.0, 1200.0] {
        for scale in [1.0, 1.5, 2.0] {
            let ctx = egui::Context::default();
            fonts::install_cjk_fonts(&ctx);
            enforce_settings_min_font_size(&ctx);
            let mut model = SettingsModel::default();
            for _ in 0..2 {
                let mut input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width + 36.0, 3000.0),
                    )),
                    ..Default::default()
                };
                input
                    .viewports
                    .get_mut(&egui::ViewportId::ROOT)
                    .unwrap()
                    .native_pixels_per_point = Some(scale);
                let output = ctx.run(input, |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::none().inner_margin(egui::Margin::same(18.0)))
                        .show(ctx, |ui| {
                            ui.set_width(width.min(SETTINGS_CONTENT_MAX_WIDTH));
                            section_panel(ui, "游戏与全屏", |ui| {
                                compatibility_game_controls_ui(ui, &mut model);
                            });
                            ui.label("下一组设置");
                        });
                });
                fn collect_text(shape: &egui::Shape, texts: &mut Vec<(String, egui::Rect)>) {
                    match shape {
                        egui::Shape::Text(text) => texts.push((
                            text.galley.text().to_string(),
                            text.galley.rect.translate(text.pos.to_vec2()),
                        )),
                        egui::Shape::Vec(shapes) => {
                            for shape in shapes {
                                collect_text(shape, texts);
                            }
                        }
                        _ => {}
                    }
                }
                let mut texts = Vec::new();
                for clipped in &output.shapes {
                    collect_text(&clipped.shape, &mut texts);
                }
                let bounds = egui::Rect::from_min_max(
                    egui::pos2(18.0, 18.0),
                    egui::pos2(width + 18.0, 3000.0),
                );
                for (index, (label, rect)) in texts.iter().enumerate() {
                    assert!(
                        rect.right() <= bounds.right() + 1.0,
                        "text overflow at {width}/{scale}: {label} {rect:?}; texts={texts:?}"
                    );
                    assert_inside(*rect, bounds);
                    for (other_label, other) in &texts[..index] {
                        assert!(!rect.shrink(0.5).intersects(other.shrink(0.5)),
                            "overlap at {width}/{scale}: {label} {rect:?} / {other_label} {other:?}");
                    }
                }
            }
        }
    }
}

#[test]
fn trailing_controls_share_a_column_and_align_with_title_lines() {
    for width in [480.0, 600.0, 880.0] {
        with_layout(width, 4.0, 1.5, |ui| {
            let mut positions = Vec::new();
            for kind in [0, 1, 2] {
                let mut title_rect = egui::Rect::NOTHING;
                let mut control_rect = egui::Rect::NOTHING;
                responsive_settings_row(
                    ui,
                    SETTINGS_CONTROL_WIDTH,
                    |ui| {
                        title_rect = ui
                            .add_sized(
                                [ui.available_width(), settings_row_height()],
                                egui::Label::new("设置名称"),
                            )
                            .rect;
                        ui.label("短说明");
                    },
                    |ui| {
                        control_rect = match kind {
                            0 => capsule_switch(ui, &mut false).rect,
                            1 => {
                                ui.add_sized(
                                    [SETTINGS_CONTROL_WIDTH, settings_row_height()],
                                    egui::Button::new("选项"),
                                )
                                .rect
                            }
                            _ => outline_button(ui, "打开").rect,
                        };
                    },
                );
                assert!((title_rect.center().y - control_rect.center().y).abs() <= 1.0);
                assert!(title_rect.right() < control_rect.left());
                positions.push(control_rect.left());
            }
            assert!(positions.iter().all(|x| (*x - positions[0]).abs() <= 1.0));
        });
    }
}

#[test]
fn lexicon_rows_fit_long_names_and_keep_following_rows_clear() {
    for width in [240.0, 280.0, 320.0, 440.0, 880.0] {
        for scale in [1.0, 1.5, 2.0] {
            with_layout(width, 4.0, scale, |ui| {
                let bounds = ui.available_rect_before_wrap();
                let mut previous_bottom = bounds.top();
                for title in [
                    "办公协作",
                    "地区词库 · 全国与世界行政区划名称补充",
                    "技术开发",
                ] {
                    let row = ui
                        .scope(|ui| {
                            lexicon_list_row(
                                ui,
                                title,
                                "123456 条",
                                &mut true,
                                LONG_DESCRIPTION,
                                "lexicon/zh-ext/category_office.txt",
                            );
                        })
                        .response
                        .rect;
                    assert_inside(row, bounds);
                    assert!(row.top() >= previous_bottom - 1.0);
                    previous_bottom = row.bottom();
                }
            });
        }
    }
}

#[test]
fn lexicon_bulk_selection_changes_only_the_entire_requested_group() {
    let mut states = BTreeMap::from([
        ("category_office".to_string(), false),
        ("category_shopping".to_string(), false),
        ("category_programming".to_string(), false),
    ]);
    let tags = vec![
        "category_office".to_string(),
        "category_shopping".to_string(),
        "unknown".to_string(),
    ];
    set_lexicon_group_enabled(&mut states, &tags, true);
    assert!(states["category_office"] && states["category_shopping"]);
    assert!(!states["category_programming"]);
    assert!(!states.contains_key("unknown"));
    set_lexicon_group_enabled(&mut states, &tags, false);
    assert!(states.values().all(|value| !value));
}

#[test]
fn short_descriptions_keep_wide_settings_rows_compact() {
    let _style = DESIGN_STYLE_LOCK.read().unwrap();
    let metrics = pinyin_ime::ui_theme::active_layout_metrics();
    let expected = metrics.row_height + metrics.row_pad_y * 2.0;
    with_layout(880.0, 4.0, 1.5, |ui| {
        let row = ui
            .scope(|ui| {
                setting_toggle(ui, "默认英文模式", "启动时进入英文直输。", &mut false);
            })
            .response
            .rect;
        assert!(
            ((expected - 4.0)..=(expected + 2.0)).contains(&row.height()),
            "ordinary row grew: {row:?}, expected ~{expected}"
        );
    });
}

#[test]
fn hover_help_preserves_full_explanations_and_effect_conditions() {
    for description in [
        "开启后强制 ASCII，不显示候选、不学习，并停止剪贴板捕获和历史读取；这些限制会持续到关闭隐私模式。",
        "仅在副本目录已配置时保存截图；保存结果会显示在状态栏，用户可打开指定目录查看文件并确认内容。",
        "修改快捷键后需要切换窗口才会生效；正在输入的宿主会继续使用原来的快捷键直到下一次重新获取焦点。",
    ] {
        assert_eq!(setting_help(description, RestartRequirement::None), description);
    }
    assert_eq!(
        setting_help("设置说明。", RestartRequirement::FocusChange),
        "设置说明。\n切换窗口后生效。"
    );
    assert_eq!(
        setting_help("", RestartRequirement::ApplicationRestart),
        "重启应用后生效。"
    );
}

#[test]
fn setting_explanations_are_hidden_until_hovering_label_space_or_control() {
    let _style = DESIGN_STYLE_LOCK.read().unwrap();
    let description = "开启后记录复制来源进程路径；关闭后保留已有记录。";
    for enabled in [true, false] {
        for target in 0..3 {
            let ctx = egui::Context::default();
            fonts::install_cjk_fonts(&ctx);
            enforce_settings_min_font_size(&ctx);
            ctx.style_mut(|style| style.interaction.show_tooltips_only_when_still = false);
            let mut row = egui::Rect::NOTHING;
            let mut control = egui::Rect::NOTHING;
            let mut pointer = None;
            let mut visible = false;
            for frame in 0..8 {
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(640.0, 400.0),
                    )),
                    time: Some(frame as f64 * 0.25),
                    events: pointer.map(egui::Event::PointerMoved).into_iter().collect(),
                    ..Default::default()
                };
                let output = ctx.run(input, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.set_width(600.0);
                        row = ui
                            .add_enabled_ui(enabled, |ui| {
                                setting_row(ui, "记录来源应用", description, |ui| {
                                    control = capsule_switch(ui, &mut false).rect;
                                });
                            })
                            .response
                            .rect;
                    });
                });
                let mut texts = Vec::new();
                for shape in output.shapes {
                    painted_text(&shape.shape, &mut texts);
                }
                visible = texts.iter().any(|(text, _)| text.contains(description));
                if frame < 2 {
                    assert!(!visible, "description was rendered inline");
                }
                if frame == 1 {
                    let metrics = pinyin_ime::ui_theme::active_layout_metrics();
                    let max_row_height = metrics.row_height + metrics.row_pad_y * 2.0 + 2.0;
                    assert!(
                        row.height() <= max_row_height,
                        "help expanded the setting row: {row:?}, max {max_row_height}"
                    );
                    pointer = Some(match target {
                        0 => egui::pos2(row.left() + 24.0, row.center().y),
                        1 => egui::pos2(row.left() + 230.0, row.center().y),
                        _ => control.center(),
                    });
                }
            }
            assert!(visible, "missing help: enabled={enabled}, target={target}");
        }
    }
}

#[test]
fn promoted_navigation_routes_search_and_resets_only_its_own_settings() {
    for (title, section) in [
        ("手写查字", SettingsSection::Handwrite),
        ("剪贴板历史", SettingsSection::Clipboard),
        ("截图目录", SettingsSection::Screenshot),
        ("OCR 模型", SettingsSection::Ocr),
        ("HY-MT2 / WinTranslator", SettingsSection::Translation),
        ("诊断日志", SettingsSection::Diagnostics),
        ("学习策略", SettingsSection::Learning),
        ("用户词库", SettingsSection::Learning),
        ("扩展词库", SettingsSection::Lexicon),
    ] {
        let mut app = footer_test_app();
        let entry = SETTINGS_SEARCH_ENTRIES
            .iter()
            .find(|entry| entry.title == title)
            .unwrap();
        navigate_to_search_entry(&mut app, entry);
        assert!(app.active_section == section, "wrong destination: {title}");
        assert!(SettingsSection::ALL.contains(&section));
    }
    let mut app = footer_test_app();
    app.model.screenshot_auto_save = !app.model.screenshot_auto_save;
    app.model.clipboard_background_enabled = !app.model.clipboard_background_enabled;
    let expected_clipboard = app.model.clipboard_background_enabled;
    app.model.screenshot_hotkey = "off".into();
    app.model.screenshot_confirm_on_release = false;
    app.model.screenshot_show_result_window = true;
    app.model.screenshot_silent_copy_enabled = false;
    app.active_section = SettingsSection::Screenshot;
    // A previous tool's subpage must not determine which settings are reset.
    app.tool_page = ToolSettingsPage::Clipboard;
    reset_active_page_defaults(&mut app);
    assert_eq!(
        app.model.screenshot_auto_save,
        SettingsModel::default().screenshot_auto_save
    );
    assert_eq!(app.model.screenshot_hotkey, "Ctrl+Shift+Z");
    assert!(app.model.screenshot_confirm_on_release);
    assert!(!app.model.screenshot_show_result_window);
    assert!(app.model.screenshot_silent_copy_enabled);
    assert_eq!(app.model.clipboard_background_enabled, expected_clipboard);

    app.model.ocr_profile = "accurate".to_string();
    app.model.screenshot_auto_save = !app.model.screenshot_auto_save;
    let expected_screenshot = app.model.screenshot_auto_save;
    app.active_section = SettingsSection::Ocr;
    app.tool_page = ToolSettingsPage::Screenshot;
    reset_active_page_defaults(&mut app);
    assert_eq!(app.model.ocr_profile, SettingsModel::default().ocr_profile);
    assert_eq!(app.model.screenshot_auto_save, expected_screenshot);
}

pub(super) fn footer_test_app() -> SettingsApp {
    let model = SettingsModel::default();
    SettingsApp {
        dictionary_overview: None,
        pending_restore: None,
        last_saved_model: model.clone(),
        model,
        config: IniDoc::default(),
        config_path: PathBuf::from("target/unused-layout-config.ini"),
        status: String::new(),
        save_toast: None,
        confirm_close_with_unsaved_changes: false,
        user_phrase_key: String::new(),
        user_phrase_text: String::new(),
        blocked_phrase_text: String::new(),
        blocked_phrases: Vec::new(),
        blocked_phrases_loaded: false,
        user_dict_task_rx: None,
        available_skins: Vec::new(),
        available_chinese_fonts: Vec::new(),
        preview_font_choice: String::new(),
        recent_processes: Vec::new(),
        foreground_process: None,
        game_test_wizard: None,
        compat_selected_rule: 0,
        active_section: SettingsSection::Input,
        appearance_page: AppearanceSettingsPage::Layout,
        lexicon_page: LexiconSettingsPage::Learning,
        tool_page: ToolSettingsPage::Clipboard,
        clipboard_panel: Default::default(),
        system_page: SystemSettingsPage::General,
        settings_search: String::new(),
        search_focus_target: None,
        correction_trial: Default::default(),
        reset_section_scroll: false,
        vv_command_filter: String::new(),
        lexicon_filter: String::new(),
        lexicon_catalog: None,
        lexicon_catalog_rx: None,
        diagnostics_cache: None,
        diagnostics_rx: None,
        performance_export_rx: None,
        translation_check_rx: None,
        hy: Default::default(),
        applied_style_key: None,
        pending_design_style: None,
        pending_theme_preference: None,
        pending_layout_density: None,
        last_auto_density: None,
        pending_zoom_scale: None,
        appearance_config_writer: None,
        pending_style_settle_frames: 0,
        focus_search_requested: false,
    }
}

fn painted_text(shape: &egui::Shape, texts: &mut Vec<(String, egui::Rect)>) {
    match shape {
        egui::Shape::Text(text) => texts.push((
            text.galley.text().to_string(),
            text.galley.rect.translate(text.pos.to_vec2()),
        )),
        egui::Shape::Vec(shapes) => {
            for shape in shapes {
                painted_text(shape, texts);
            }
        }
        _ => {}
    }
}

#[test]
fn hotkeys_page_stays_inside_window_at_all_sizes_and_scales() {
    let _style = DESIGN_STYLE_LOCK.read().unwrap();
    for width in [780.0, 960.0, 1160.0, 1440.0, 1920.0] {
        for scale in [1.0, 1.5, 2.0] {
            for height in [680.0, 860.0, 3000.0] {
                let ctx = egui::Context::default();
                fonts::install_cjk_fonts(&ctx);
                enforce_settings_min_font_size(&ctx);
                let mut app = footer_test_app();
                app.active_section = SettingsSection::Hotkeys;
                let before = app.model.clone();
                for _ in 0..2 {
                    let mut input = egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(width, height),
                        )),
                        ..Default::default()
                    };
                    input
                        .viewports
                        .get_mut(&egui::ViewportId::ROOT)
                        .unwrap()
                        .native_pixels_per_point = Some(scale);
                    let mut bounds = egui::Rect::NOTHING;
                    let output = ctx.run(input, |ctx| {
                        egui::SidePanel::left("test_navigation")
                            .exact_width(SETTINGS_NAV_WIDTH)
                            .show(ctx, |_| {});
                        egui::CentralPanel::default()
                            .frame(egui::Frame::none())
                            .show(ctx, |ui| {
                                bounds = ui.available_rect_before_wrap();
                                settings_content_ui(ui, &mut app, &mut false);
                                assert_inside(ui.min_rect(), bounds);
                            });
                    });
                    let mut texts = Vec::new();
                    for clipped in &output.shapes {
                        painted_text(&clipped.shape, &mut texts);
                    }
                    for (index, (label, rect)) in texts.iter().enumerate() {
                        assert_inside(*rect, bounds);
                        for (other_label, other) in &texts[..index] {
                            assert!(!rect.shrink(0.5).intersects(other.shrink(0.5)),
                            "hotkeys overlap at {width}/{scale}: {label} {rect:?} / {other_label} {other:?}");
                        }
                    }
                    if height >= 3000.0 {
                        assert!(texts.iter().any(|(label, _)| label == "中英翻译快捷键"));
                    }
                    let title_left = texts
                        .iter()
                        .find(|(label, _)| label == "标点切换")
                        .unwrap()
                        .1
                        .left();
                    for title in [
                        "简繁切换",
                        "游戏中文聊天 / 兼容开关",
                        "截图快捷键",
                        "中英翻译快捷键",
                    ] {
                        let Some((_, rect)) = texts.iter().find(|(label, _)| label == title) else {
                            continue;
                        };
                        assert!(
                            (rect.left() - title_left).abs() <= 1.0,
                            "title alignment changed at {width}/{scale}: {title} {rect:?}"
                        );
                    }
                    assert!(app.model == before, "render changed hotkeys");
                }
            }
        }
    }
}

// Optional software-rendered preview from the real egui meshes and font atlas.
// It lets layout QA run on build machines without an interactive desktop.
#[test]
fn export_hotkeys_layout_preview() {
    let Ok(destination) = std::env::var("KX_HOTKEY_LAYOUT_PREVIEW") else {
        return;
    };
    let _style = DESIGN_STYLE_LOCK.write().unwrap();
    let previous_style = pinyin_ime::ui_theme::active_design_style();
    let style =
        UiDesignStyle::from_config(&std::env::var("KX_SETTINGS_PREVIEW_STYLE").unwrap_or_default());
    pinyin_ime::ui_theme::set_active_design_style(style);
    let ctx = egui::Context::default();
    ctx.set_theme(
        if std::env::var("KX_SETTINGS_PREVIEW_THEME").as_deref() == Ok("dark") {
            egui::ThemePreference::Dark
        } else {
            egui::ThemePreference::Light
        },
    );
    fonts::install_cjk_fonts(&ctx);
    enforce_settings_min_font_size(&ctx);
    let mut app = footer_test_app();
    app.available_skins = discover_skin_previews();
    app.model.candidate_skin_file = style
        .matched_candidate_skin(ctx.style().visuals.dark_mode)
        .to_string();
    app.last_saved_model = app.model.clone();
    app.active_section = SettingsSection::ALL
        .into_iter()
        .find(|section| {
            std::env::var("KX_SETTINGS_PREVIEW_SECTION").as_deref() == Ok(section.label())
        })
        .unwrap_or(SettingsSection::Hotkeys);
    app.blocked_phrases_loaded = true;
    app.lexicon_catalog = Some(Vec::new());
    let height: u32 = std::env::var("KX_SETTINGS_PREVIEW_HEIGHT")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(1800);
    let width: u32 = std::env::var("KX_SETTINGS_PREVIEW_WIDTH")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(1160);
    let mut textures = Vec::new();
    for _ in 0..2 {
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width as f32, height as f32),
                )),
                ..Default::default()
            },
            |ctx| {
                let palette = FluentPalette::from_visuals(&ctx.style().visuals);
                egui::TopBottomPanel::bottom("preview_actions")
                    .show_separator_line(false)
                    .frame(controls::footer_outer_frame(palette))
                    .show(ctx, |ui| {
                        controls::show_footer_container(ui, palette, |ui| {
                            settings_footer_ui(ui, &mut app, palette, false, None)
                        });
                    });
                egui::SidePanel::left("preview_navigation")
                    .exact_width(SETTINGS_NAV_WIDTH)
                    .show_separator_line(false)
                    .frame(
                        egui::Frame::none()
                            .fill(palette.nav_bg)
                            .inner_margin(egui::Margin::same(10.0)),
                    )
                    .show(ctx, |ui| {
                        fluent_nav_header(ui);
                        if style == UiDesignStyle::LinearDark {
                            settings_search_field(ui, &mut app, false);
                        }
                        ui.add_space(8.0);
                        let mut group = "";
                        for section in SettingsSection::ALL {
                            if group != section.nav_group() {
                                group = section.nav_group();
                                ui.label(RichText::new(group).size(11.0).color(palette.muted));
                            }
                            nav_item(ui, &mut app.active_section, section, &app.model);
                            ui.add_space(2.0);
                        }
                    });
                egui::CentralPanel::default()
                    .frame(
                        egui::Frame::none().fill(if style == UiDesignStyle::LinearDark {
                            palette.surface
                        } else {
                            palette.app_bg
                        }),
                    )
                    .show(ctx, |ui| {
                        settings_content_ui(ui, &mut app, &mut false);
                    });
            },
        );
        for (id, delta) in &output.textures_delta.set {
            let pixels: Vec<_> = match &delta.image {
                egui::ImageData::Font(image) => {
                    image.srgba_pixels(None).map(|p| p.to_array()).collect()
                }
                egui::ImageData::Color(image) => {
                    image.pixels.iter().map(|p| p.to_array()).collect()
                }
            };
            textures.push(serde_json::json!({"id": format!("{id:?}"), "size": delta.image.size(), "pos": delta.pos, "pixels": pixels}));
        }
        let meshes: Vec<_> = ctx.tessellate(output.shapes, output.pixels_per_point).into_iter().filter_map(|clipped| {
            let egui::epaint::Primitive::Mesh(mesh) = clipped.primitive else { return None; };
            let vertices: Vec<_> = mesh.vertices.iter().map(|v| serde_json::json!([v.pos.x, v.pos.y, v.uv.x, v.uv.y, v.color.to_array()])).collect();
            Some(serde_json::json!({"clip": [clipped.clip_rect.min.x, clipped.clip_rect.min.y, clipped.clip_rect.max.x, clipped.clip_rect.max.y], "texture": format!("{:?}", mesh.texture_id), "vertices": vertices, "indices": mesh.indices}))
        }).collect();
        fs::write(&destination, serde_json::to_vec(&serde_json::json!({"width":width, "height":height, "textures":textures, "meshes":meshes})).unwrap()).unwrap();
    }
    pinyin_ime::ui_theme::set_active_design_style(previous_style);
}

#[test]
fn footer_save_button_does_not_move_when_status_wraps_or_dirty_state_changes() {
    let _style = DESIGN_STYLE_LOCK.read().unwrap();
    for width in [320.0, 440.0, 680.0, 900.0] {
        let ctx = egui::Context::default();
        fonts::install_cjk_fonts(&ctx);
        enforce_settings_min_font_size(&ctx);
        let mut app = footer_test_app();
        let mut baseline: Option<(f32, egui::Pos2)> = None;
        for (dirty, status) in [(false, ""), (false, LONG_DESCRIPTION), (true, "")] {
            app.status = status.to_string();
            for _ in 0..2 {
                let mut footer_rect = egui::Rect::NOTHING;
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(width + 36.0, 600.0),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default()
                            .frame(egui::Frame::none().inner_margin(egui::Margin::same(18.0)))
                            .show(ctx, |ui| {
                                footer_rect = ui
                                    .scope(|ui| {
                                        settings_footer_ui(
                                            ui,
                                            &mut app,
                                            fluent_palette(ui),
                                            dirty,
                                            None,
                                        )
                                    })
                                    .response
                                    .rect;
                            });
                    },
                );
                let mut texts = Vec::new();
                for clipped in &output.shapes {
                    painted_text(&clipped.shape, &mut texts);
                }
                let save_rect = texts.iter().find(|(text, _)| text == SAVE_CN).unwrap().1;
                let more_rect = texts
                    .iter()
                    .find(|(text, _)| text == "恢复与更多")
                    .unwrap()
                    .1;
                assert!(texts.iter().any(|(text, _)| text == "放弃修改"));
                assert!(
                    (save_rect.center().y - more_rect.center().y).abs() <= 2.0,
                    "footer actions wrapped at width {width}"
                );
                let bounds = egui::Rect::from_min_max(
                    egui::pos2(18.0, 18.0),
                    egui::pos2(width + 18.0, 600.0),
                );
                assert_inside(footer_rect, bounds);
                for (_, rect) in &texts {
                    assert_inside(*rect, bounds);
                }
                let current = (footer_rect.height(), save_rect.center());
                if let Some((height, center)) = baseline {
                    assert!(
                        (current.0 - height).abs() <= 1.0,
                        "footer height changed at {width}: {current:?} / {baseline:?}"
                    );
                    assert!(
                        current.1.distance(center) <= 1.0,
                        "save button moved at {width}: {current:?} / {baseline:?}"
                    );
                } else {
                    baseline = Some(current);
                }
            }
        }
    }
}

#[test]
fn compact_groups_stack_or_share_columns_without_overflow() {
    for width in [
        320.0, 480.0, 819.0, 820.0, 899.0, 900.0, 979.0, 980.0, 1200.0,
    ] {
        for scale in [1.0, 1.5, 2.0] {
            with_layout(width, 4.0, scale, |ui| {
                let bounds = ui.available_rect_before_wrap();
                let mut panes = [egui::Rect::NOTHING; 2];
                responsive_settings_columns(
                    ui,
                    "compact_group_test",
                    &mut panes,
                    |ui, panes| {
                        panes[0] = ui
                            .scope(|ui| {
                                section_panel(ui, "布局", |ui| {
                                    setting_toggle(
                                        ui,
                                        "输入框内显示预编辑",
                                        LONG_DESCRIPTION,
                                        &mut false,
                                    );
                                    setting_slider_usize(
                                        ui,
                                        "每页候选数",
                                        "候选数量。",
                                        &mut 5,
                                        3..=9,
                                    );
                                })
                            })
                            .response
                            .rect;
                    },
                    |ui, panes| {
                        panes[1] = ui
                            .scope(|ui| {
                                section_panel(ui, "交互", |ui| {
                                    setting_toggle(ui, "滚轮翻页", "切换候选页。", &mut false);
                                })
                            })
                            .response
                            .rect;
                    },
                );
                for pane in panes {
                    assert_inside(pane, bounds);
                }
                if width >= pinyin_ime::ui_theme::active_layout_metrics().two_column_threshold {
                    assert!(panes[0].right() <= panes[1].left() + 1.0);
                    assert!((panes[0].top() - panes[1].top()).abs() <= 1.0);
                } else {
                    assert!(panes[0].bottom() <= panes[1].top() + 1.0);
                }
                let next = ui.label("下一组").rect;
                assert!(next.top() >= panes.iter().map(|r| r.bottom()).fold(0.0, f32::max));
            });
        }
    }
}

#[test]
fn compact_appearance_pages_fit_and_do_not_change_settings_on_render() {
    for width in [480.0, 720.0, 920.0, 1200.0] {
        for scale in [1.0, 1.5, 2.0] {
            for page in [
                AppearanceSettingsPage::Layout,
                AppearanceSettingsPage::Theme,
                AppearanceSettingsPage::Advanced,
            ] {
                let mut app = footer_test_app();
                app.active_section = SettingsSection::Appearance;
                app.appearance_page = page;
                let original = app.model.clone();
                with_layout(width, 4.0, scale, |ui| {
                    let bounds = ui.available_rect_before_wrap();
                    let mut preview = false;
                    let rect = ui
                        .scope(|ui| {
                            section_header(ui, &mut app);
                            settings_search_ui(ui, &mut app, true);
                            appearance_page_tabs(ui, &mut app);
                            candidate_page_ui(ui, &mut app, &mut preview);
                        })
                        .response
                        .rect;
                    assert_inside(rect, bounds);
                    assert!(!preview);
                    assert!(original == app.model, "render changed settings on {page:?}");
                });
            }
        }
    }
}

#[test]
fn compact_navigation_titles_fit_the_narrow_rail() {
    let _style = DESIGN_STYLE_LOCK.read().unwrap();
    let ctx = egui::Context::default();
    fonts::install_cjk_fonts(&ctx);
    enforce_settings_min_font_size(&ctx);
    for _ in 0..2 {
        let output = ctx.run(egui::RawInput::default(), |ctx| {
            egui::SidePanel::left("test_compact_rail")
                .exact_width(SETTINGS_NAV_WIDTH)
                .frame(egui::Frame::none().inner_margin(egui::Margin::same(10.0)))
                .show(ctx, |ui| {
                    fluent_nav_header(ui);
                    let model = SettingsModel::default();
                    let mut active = SettingsSection::Input;
                    for section in SettingsSection::ALL {
                        nav_item(ui, &mut active, section, &model);
                    }
                });
        });
        let mut texts = Vec::new();
        for shape in output.shapes {
            painted_text(&shape.shape, &mut texts);
        }
        for section in SettingsSection::ALL {
            let rect = texts
                .iter()
                .find(|(text, _)| text == section.label())
                .unwrap()
                .1;
            assert!(
                rect.right() <= SETTINGS_NAV_WIDTH - 10.0,
                "rail title clipped: {}",
                section.label()
            );
        }
    }
}

#[test]
fn search_opens_the_matching_subpage_without_modifying_settings() {
    let cases = [
        ("候选字体", Some(AppearanceSettingsPage::Theme), None),
        (
            "候选来源与调试标记",
            Some(AppearanceSettingsPage::Advanced),
            None,
        ),
        ("用户词库", None, Some(LexiconSettingsPage::User)),
        ("学习策略", None, Some(LexiconSettingsPage::Learning)),
        ("扩展词库", None, Some(LexiconSettingsPage::Extensions)),
    ];
    let mut app = footer_test_app();
    let original = app.model.clone();
    for (title, appearance, lexicon) in cases {
        let entry = SETTINGS_SEARCH_ENTRIES
            .iter()
            .find(|entry| entry.title == title)
            .unwrap();
        app.reset_section_scroll = false;
        app.settings_search = title.to_owned();
        navigate_to_search_entry(&mut app, entry);
        assert!(app.active_section == entry.section);
        if let Some(page) = appearance {
            assert_eq!(app.appearance_page, page);
        }
        if let Some(page) = lexicon {
            assert_eq!(app.lexicon_page, page);
        }
        assert!(app.reset_section_scroll && app.settings_search.is_empty());
        assert!(app.model == original);
    }
}

#[test]
fn compact_lexicon_and_advanced_pages_preserve_controls_and_fit() {
    for width in [320.0, 480.0, 920.0] {
        for scale in [1.0, 1.5, 2.0] {
            let mut app = footer_test_app();
            app.blocked_phrases_loaded = true;
            app.lexicon_catalog = Some(Vec::new());
            let original = app.model.clone();
            with_layout(width, 4.0, scale, |ui| {
                let bounds = ui.available_rect_before_wrap();
                for page in [
                    LexiconSettingsPage::Learning,
                    LexiconSettingsPage::User,
                    LexiconSettingsPage::Extensions,
                ] {
                    app.lexicon_page = page;
                    let rect = ui.scope(|ui| lexicon_page_ui(ui, &mut app)).response.rect;
                    assert_inside(rect, bounds);
                }
                let rect = ui.scope(|ui| advanced_page_ui(ui, &mut app)).response.rect;
                assert_inside(rect, bounds);
                assert!(original == app.model);
                assert!(app.user_dict_task_rx.is_none());
            });
        }
    }
}

#[test]
fn all_manifest_categories_have_a_visible_display_group() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../shared/category_lexicons.json");
    let manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    for category in manifest["categories"].as_array().unwrap() {
        let tag = category["tag"].as_str().unwrap();
        assert_ne!(lexicon_display_group(tag), "其他扩展", "{tag}");
    }
    assert_eq!(
        lexicon_display_group("category_law"),
        lexicon_display_group("professional_law")
    );
    assert_eq!(
        lexicon_sort_key("category_law").0,
        lexicon_sort_key("professional_law").0
    );
}

#[test]
fn appearance_writer_keeps_latest_choices_and_other_settings() {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "kaixin-settings-appearance-{}-{stamp}.ini",
        std::process::id()
    ));
    fs::write(&path, "[ocr]\nlanguage=zh-Hant\n").unwrap();
    let writer = AppearanceConfigWriter::start(path.clone());
    for (design_style, theme_preference, layout_density, zoom_scale) in [
        (Some("linear"), Some("dark"), Some("compact"), Some("110")),
        (None, Some("system"), Some("relaxed"), Some("125")),
        (Some("tactile"), None, None, None),
    ] {
        writer
            .changes
            .send(AppearanceConfigChange {
                design_style,
                theme_preference,
                layout_density,
                zoom_scale,
            })
            .unwrap();
    }
    writer.finish().unwrap();
    let config = parse_ini(&fs::read_to_string(&path).unwrap());
    fs::remove_file(path).unwrap();
    assert_eq!(config.get("style", "ui_design_style"), Some("tactile"));
    assert_eq!(config.get("style", "ui_theme_preference"), Some("system"));
    assert_eq!(config.get("style", "ui_layout_density"), Some("relaxed"));
    assert_eq!(config.get("style", "ui_zoom_scale"), Some("125"));
    assert_eq!(config.get("ocr", "language"), Some("zh-Hant"));
}

#[test]
fn tactile_nav_omits_numeric_badges_and_respects_density_heights() {
    let _style = DESIGN_STYLE_LOCK.write().unwrap();
    let previous_style = pinyin_ime::ui_theme::active_design_style();
    let previous_density = pinyin_ime::ui_theme::active_layout_density();
    pinyin_ime::ui_theme::set_active_design_style(UiDesignStyle::TactileIndustrial);

    let ctx = egui::Context::default();
    fonts::install_cjk_fonts(&ctx);
    let mut heights = Vec::new();
    for density in [
        UiLayoutDensity::Compact,
        UiLayoutDensity::Standard,
        UiLayoutDensity::Relaxed,
    ] {
        pinyin_ime::ui_theme::set_active_layout_density(density);
        enforce_settings_min_font_size(&ctx);
        let mut active = SettingsSection::Input;
        let model = SettingsModel::default();
        let mut nav_height = 0.0_f32;
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(SETTINGS_NAV_WIDTH + 200.0, 720.0),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::SidePanel::left("test_density_nav")
                    .exact_width(SETTINGS_NAV_WIDTH)
                    .show(ctx, |ui| {
                        let response =
                            controls::navigation(ui, SettingsSection::Input, true, "hint".into());
                        nav_height = response.rect.height();
                        nav_item(ui, &mut active, SettingsSection::Appearance, &model);
                    });
            },
        );
        let mut texts = Vec::new();
        for shape in &output.shapes {
            painted_text(&shape.shape, &mut texts);
        }
        assert!(
            texts.iter().all(|(text, _)| text != "01" && text != "02"),
            "tactile nav should not paint numeric badges: {texts:?}"
        );
        heights.push(nav_height);
    }
    pinyin_ime::ui_theme::set_active_design_style(previous_style);
    pinyin_ime::ui_theme::set_active_layout_density(previous_density);
    assert!(
        heights[0] < heights[1] && heights[1] < heights[2],
        "nav height should grow from compact to standard to relaxed: {heights:?}"
    );
}

#[test]
fn style_packs_sync_candidate_skin_and_omit_legacy_style_numbers() {
    let _style = DESIGN_STYLE_LOCK.write().unwrap();
    let previous_style = pinyin_ime::ui_theme::active_design_style();
    let ctx = egui::Context::default();
    fonts::install_cjk_fonts(&ctx);
    let mut app = footer_test_app();

    for style in UiDesignStyle::ALL {
        apply_style_pack_with_candidate_skin(&mut app, style, false, None);
        app.apply_pending_appearance_changes_inner(&ctx, false);
        enforce_settings_min_font_size(&ctx);
        let expected_dark = false;
        assert_eq!(
            app.model.candidate_skin_file,
            style.matched_candidate_skin(expected_dark)
        );
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(960.0, 760.0),
                )),
                ..Default::default()
            },
            |ctx| {
                let palette = FluentPalette::from_visuals(&ctx.style().visuals);
                show_settings_footer(ctx, &mut app, palette, true, None);
                egui::CentralPanel::default().show(ctx, |ui| {
                    let mut preview = false;
                    app.appearance_page = AppearanceSettingsPage::Theme;
                    let _ = candidate_appearance_ui(
                        ui,
                        &mut app.model,
                        &mut app.status,
                        &app.available_skins,
                        &app.available_chinese_fonts,
                        &mut preview,
                        app.appearance_page,
                    );
                });
            },
        );
        let mut texts = Vec::new();
        for shape in &output.shapes {
            painted_text(&shape.shape, &mut texts);
        }
        assert!(
            texts.iter().all(|(text, _)| !text.contains("01 ·")
                && !text.contains("05 工业")
                && text != "DIRTY"
                && text != "READY"),
            "legacy style numbers or industrial LCD labels leaked in {style:?}: {texts:?}"
        );
    }

    pinyin_ime::ui_theme::set_active_design_style(previous_style);
}

#[test]
fn style_switch_covers_viewport_edges_without_black_clear_leaks() {
    let _style = DESIGN_STYLE_LOCK.write().unwrap();
    let previous_style = pinyin_ime::ui_theme::active_design_style();
    let ctx = egui::Context::default();
    fonts::install_cjk_fonts(&ctx);
    let mut app = footer_test_app();
    app.config.set("style", "ui_theme_preference", "light");
    let sequence = [
        UiDesignStyle::TactileIndustrial,
        UiDesignStyle::MacosBento,
        UiDesignStyle::LinearDark,
        UiDesignStyle::Win11Mica,
        UiDesignStyle::OrientalInk,
        UiDesignStyle::MacosBento,
    ];
    for style in sequence {
        app.queue_design_style_change(style, None);
        app.apply_pending_appearance_changes_inner(&ctx, false);
        enforce_settings_min_font_size(&ctx);

        let visuals = ctx.style().visuals.clone();
        let palette = FluentPalette::from_visuals(&visuals);
        assert_eq!(palette.style, style);
        assert_eq!(
            app.config.get("style", "ui_design_style"),
            Some(style.as_config())
        );
        assert!(
            !visuals.dark_mode,
            "saved light mode must apply to {style:?}"
        );
        let clear = pinyin_ime::ui_theme::clear_color_for_visuals(&visuals);
        assert_eq!(clear, palette.app_bg.to_normalized_gamma_f32());
        assert_eq!(clear[3], 1.0, "clear_color must be opaque for {style:?}");

        let outer = controls::footer_outer_frame(palette);
        assert_eq!(outer.outer_margin, egui::Margin::ZERO);
        assert_eq!(outer.rounding, egui::Rounding::ZERO);
        assert_eq!(outer.stroke, Stroke::NONE);
        assert_eq!(outer.fill.a(), 255, "footer outer fill must be opaque");

        assert_eq!(visuals.window_stroke.color, palette.border);
        assert_eq!(
            visuals.widgets.noninteractive.bg_stroke.color,
            palette.border_subtle
        );
        assert_eq!(visuals.widgets.open.bg_stroke.color, palette.accent);

        for _ in 0..2 {
            let mut footer_rect = egui::Rect::NOTHING;
            let mut nav_rect = egui::Rect::NOTHING;
            let mut central_rect = egui::Rect::NOTHING;
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(960.0, 760.0));
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| {
                    footer_rect = show_settings_footer(ctx, &mut app, palette, false, None);
                    nav_rect = egui::SidePanel::left("switch_test_nav")
                        .resizable(false)
                        .exact_width(SETTINGS_NAV_WIDTH)
                        .show_separator_line(false)
                        .frame(
                            egui::Frame::none()
                                .fill(palette.nav_bg)
                                .inner_margin(egui::Margin::same(10.0)),
                        )
                        .show(ctx, fluent_nav_header)
                        .response
                        .rect;
                    central_rect = egui::CentralPanel::default()
                        .frame(
                            egui::Frame::none().fill(if style == UiDesignStyle::LinearDark {
                                palette.surface
                            } else {
                                palette.app_bg
                            }),
                        )
                        .show(ctx, |ui| ui.label("content"))
                        .response
                        .rect;
                },
            );
            assert!(
                (footer_rect.bottom() - screen.bottom()).abs() <= 1.5,
                "{style:?}: footer {footer_rect:?} missed the bottom of {screen:?}"
            );
            assert!((footer_rect.left() - screen.left()).abs() <= 1.0);
            assert!((footer_rect.right() - screen.right()).abs() <= 1.0);
            assert!((nav_rect.left() - screen.left()).abs() <= 1.0);
            assert!((central_rect.right() - screen.right()).abs() <= 1.0);
            assert!((central_rect.bottom() - footer_rect.top()).abs() <= 1.5);
        }
    }
    pinyin_ime::ui_theme::set_active_design_style(previous_style);
}

#[test]
fn raycast_screenshot_preview_tracks_capture_options_without_changing_them() {
    let _style = DESIGN_STYLE_LOCK.write().unwrap();
    let previous = pinyin_ime::ui_theme::active_design_style();
    pinyin_ime::ui_theme::set_active_design_style(UiDesignStyle::LinearDark);
    let ctx = egui::Context::default();
    fonts::install_cjk_fonts(&ctx);
    enforce_settings_min_font_size(&ctx);
    let mut app = footer_test_app();
    app.model.screenshot_translate_after_capture = false;
    for (mode, release, quick, hint) in [
        ("manual_region", false, true, "960 × 540"),
        ("manual_region", false, false, "960 × 540"),
        ("manual_region", true, true, "松开鼠标立即完成"),
        ("current_window", false, true, "当前窗口"),
    ] {
        app.model.screenshot_mode = mode.to_owned();
        app.model.screenshot_confirm_on_release = release;
        app.model.screenshot_show_quick_actions = quick;
        let before = app.model.clone();
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(740.0, 980.0),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    screenshot_settings_ui(ui, &mut app);
                });
            },
        );
        let mut texts = Vec::new();
        for shape in output.shapes {
            painted_text(&shape.shape, &mut texts);
        }
        let has_toolbar = mode == "manual_region" && !release;
        assert!(texts
            .iter()
            .any(|(label, rect)| label == hint && rect.top() < 100.0));
        assert_eq!(texts.iter().any(|(label, _)| label == "完成"), has_toolbar);
        assert_eq!(
            texts
                .iter()
                .any(|(label, _)| label.starts_with("复制   另存")),
            has_toolbar && quick
        );
        assert!(app.model == before);
    }
    pinyin_ime::ui_theme::set_active_design_style(previous);
}

#[test]
fn first_run_uses_light_compact_candidates() {
    let model = SettingsModel::default();
    assert_eq!(model.candidate_skin_file, "raycast-light");
    assert_eq!(model.theme, "light");
    assert_eq!(model.candidate_density, "compact");
    assert!(model.candidate_horizontal_compact);
}

#[test]
fn search_resolves_aliases_pinyin_and_ini_keys() {
    for (q, expected) in [
        ("打错字", "智能纠错"),
        ("字太小", "候选字号"),
        ("游戏不能输入", "游戏输入策略"),
        ("右Shift", "右 Shift"),
        ("不想记住", "永不学习"),
        ("jiucuo", "智能纠错"),
        ("zhinengjiucuo", "智能纠错"),
        ("h x z h", "候选字号"),
        ("style.candidate_font_size", "候选字号"),
        ("ocr.language", "识别语言"),
    ] {
        let hits = settings_matches(q);
        assert_eq!(
            hits.first().map(|doc| doc.entry.title),
            Some(expected),
            "{q}"
        );
    }
    assert!(settings_matches("候选").len() > 6);
    assert!(settings_matches("不存在的控制项目").is_empty());
}

#[test]
fn catalog_controls_are_persisted_and_restore_scoped_defaults() {
    let mut app = footer_test_app();
    let defaults = SettingsModel::default();
    let mut saved = IniDoc::default();
    apply_model_to_config(&mut saved, &defaults);
    for item in catalog::ITEMS {
        let (section, key) = item.path().split_once('.').unwrap();
        assert!(saved.get(section, key).is_some(), "{}", item.path());
    }
    app.model.chinese_halfwidth = true;
    for item in [
        &catalog::DEFAULT_FULL_SHAPE,
        &catalog::DEFAULT_CHINESE_PUNCT,
        &catalog::CURLY_PUNCT,
        &catalog::NUMBER_FULLWIDTH,
        &catalog::SYMBOL_FULLWIDTH,
    ] {
        assert!(!item.is_enabled(&app.model));
    }
    assert!(catalog::AUTO_PAIR_PUNCT.is_enabled(&app.model));
    app.model.ocr_language = "zh_tw".into();
    app.model.candidate_font_size = 27;
    app.model.candidate_horizontal = !defaults.candidate_horizontal;
    app.active_section = SettingsSection::Ocr;
    reset_active_page_defaults(&mut app);
    assert_eq!(app.model.ocr_language, defaults.ocr_language);
    app.active_section = SettingsSection::Appearance;
    app.appearance_page = AppearanceSettingsPage::Layout;
    reset_active_page_defaults(&mut app);
    assert_eq!(
        app.model.candidate_horizontal,
        defaults.candidate_horizontal
    );
    assert_eq!(app.model.candidate_font_size, 27);
    app.appearance_page = AppearanceSettingsPage::Theme;
    reset_active_page_defaults(&mut app);
    assert_eq!(app.model.candidate_font_size, defaults.candidate_font_size);
}

#[test]
fn trial_style_only_exports_unsaved_appearance() {
    let mut model = SettingsModel::default();
    model.candidate_skin_file = "cocoa-ember".into();
    model.candidate_corner_radius = 12;
    model.candidate_shadow = false;
    model.candidate_font_size = 23;
    model.custom_shortcuts = ";private = hidden".into();
    model.privacy_never_clipboard_processes = "private.exe".into();
    let before = model.clone();
    let text = candidate_preview_ini(&model);
    let style = parse_ini(&text);
    // The generic INI parser fills missing sections from the schema. Inspect
    // the transmitted bytes before that expansion.
    assert_eq!(
        text.lines()
            .filter(|line| line.starts_with('['))
            .collect::<Vec<_>>(),
        ["[style]"]
    );
    assert_eq!(
        style.get("style", "candidate_skin_file"),
        Some("cocoa-ember")
    );
    assert_eq!(style.get("style", "candidate_font_size"), Some("23"));
    assert_eq!(style.get("style", "candidate_corner_radius"), Some("12"));
    let restored = model_from_config(&style);
    assert_eq!(restored.candidate_corner_radius, 12);
    assert!(!restored.candidate_shadow);
    assert!(!text.contains("private") && model == before);
}

#[test]
fn settings_round_trip_correction_legacy_and_advanced_preferences() {
    for (mode, level) in [
        ("0", CorrectionLevel::Strong),
        ("1", CorrectionLevel::Light),
        ("2", CorrectionLevel::Medium),
        ("3", CorrectionLevel::Strong),
    ] {
        let config = parse_ini(&format!("[correction]\nlevel={mode}\nremember=0\nallow_first=0\nprotect_english=0\n[style]\nshow_corrected_reading=1\n"));
        let model = model_from_config(&config);
        assert_eq!(model.correction.enabled, mode != "0");
        assert_eq!(model.correction.level, level);
        assert!(
            !model.correction.remember
                && !model.correction.allow_first
                && !model.correction.protect_english
        );
        let updated = parse_ini(&rendered_config_for_model(&config, &model));
        let loaded = model_from_config(&updated);
        assert_eq!(loaded.correction, model.correction);
        assert!(loaded.show_corrected_reading);
    }
}

#[test]
fn old_correction_aliases_survive_schema_defaults() {
    for alias in ["mode", "strategy"] {
        let ini = parse_ini(&format!("[correction]\n{alias}=2\n"));
        let model = model_from_config(&ini);
        assert_eq!(model.correction.level, CorrectionLevel::Medium);
        let saved = rendered_config_for_model(&ini, &model);
        assert!(saved.contains("level=medium"));
        assert!(!saved.contains(&format!("{alias}=2")));
    }
}
