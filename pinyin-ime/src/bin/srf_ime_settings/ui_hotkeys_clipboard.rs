use super::*;

pub(super) fn hotkeys_ui(ui: &mut egui::Ui, model: &mut SettingsModel) {
    let translate_available = translation_available();
    let conflicts = hotkey_conflicts(model);
    if !conflicts.is_empty() {
        inline_notice(
            ui,
            StatusTone::Warning,
            &format!("检测到快捷键冲突：{}", conflicts.join("；")),
        );
    }
    section_panel(ui, "输入快捷键", |ui| {
        hotkey_setting_row(
            ui,
            "中英切换",
            "切换中文输入与英文直输模式。",
            |ui| {
                ComboBox::from_id_salt("cn_en_hotkey")
                    .selected_text(cn_en_hotkey_label(&model.cn_en_hotkey))
                    .width(bounded_control_width(ui, SETTINGS_CONTROL_WIDTH))
                    .wrap()
                    .show_settings(ui, |ui| {
                        selectable_string(
                            ui,
                            &mut model.cn_en_hotkey,
                            "both",
                            "Ctrl+Shift / Ctrl+Space",
                        );
                        selectable_string(ui, &mut model.cn_en_hotkey, "shift", "Ctrl+Shift");
                        selectable_string(ui, &mut model.cn_en_hotkey, "ctrl_space", "Ctrl+Space");
                        selectable_string(ui, &mut model.cn_en_hotkey, "none", "关闭");
                    });
            },
        );
        hotkey_setting_toggle(
            ui,
            "全半角切换",
            "使用 Shift+Space 在全角和半角之间切换；默认全角开启时会自动启用。",
            &mut model.full_shape_hotkey,
        );
        hotkey_setting_toggle(
            ui,
            "标点切换",
            "使用 Ctrl+. 在中文标点和英文标点之间切换。",
            &mut model.punct_hotkey,
        );
        hotkey_setting_toggle(
            ui,
            "模糊音切换",
            "使用 Ctrl+Shift+F 快速开关模糊音。",
            &mut model.fuzzy_hotkey,
        );
        hotkey_setting_toggle(
            ui,
            "双拼切换",
            "使用 Ctrl+Shift+D 快速开关双拼。",
            &mut model.double_pinyin_hotkey,
        );
        hotkey_setting_toggle(
            ui,
            "轻按 Shift 切换英文",
            "单击 Shift 临时进入英文直输。",
            &mut model.shift_tap_hotkey,
        );
        hotkey_setting_row(
            ui,
            "简繁切换",
            "在当前输入法会话中切换简体/繁体输出。",
            |ui| {
                hotkey_combo(
                    ui,
                    "",
                    "traditional_hotkey",
                    &mut model.traditional_hotkey,
                    "F",
                );
            },
        );
        hotkey_setting_row(
            ui,
            "游戏中文聊天 / 兼容开关",
            "游戏中切换中文聊天与键盘直通；完全直通和始终中文档禁用此热键。",
            |ui| {
                hotkey_combo(ui, "", "game_mode_hotkey", &mut model.game_mode_hotkey, "G");
            },
        );
        hotkey_setting_row(
            ui,
            "临时强制英文",
            "手动切换临时英文直输。",
            |ui| {
                hotkey_combo(
                    ui,
                    "",
                    "temporary_ascii_hotkey",
                    &mut model.temporary_ascii_hotkey,
                    "Space",
                );
            },
        );
        hotkey_setting_toggle(
            ui,
            "候选数字直选",
            "按数字键直接提交对应候选。",
            &mut model.candidate_number_select,
        );
        hotkey_setting_toggle(
            ui,
            "翻页 - / =",
            "使用 - 和 = 翻页。",
            &mut model.page_minus_equal,
        );
        hotkey_setting_toggle(
            ui,
            "翻页 , / .",
            "使用逗号和句号翻页。",
            &mut model.page_comma_period,
        );
        hotkey_setting_toggle(
            ui,
            "翻页 PgUp / PgDn",
            "使用 PageUp 和 PageDown 翻页。",
            &mut model.page_pgup_pgdn,
        );
    });
    section_panel(ui, "工具快捷键", |ui| {
        hotkey_setting_row(
            ui,
            "剪贴板快捷键",
            "打开独立剪贴板管理器。",
            |ui| {
                fixed_letter_hotkey_combo(
                    ui,
                    "",
                    "clipboard_hotkey_letter",
                    &mut model.clipboard_hotkey,
                    'V',
                );
            },
        );
        hotkey_setting_row(
            ui,
            "截图快捷键",
            "组合键固定为修饰键 + 字母。",
            |ui| {
                ui.vertical(|ui| {
                    fixed_letter_hotkey_combo(
                        ui,
                        "",
                        "screenshot_hotkey_letter",
                        &mut model.screenshot_hotkey,
                        'A',
                    );
                    hotkey_registration_status_label(ui, "registered");
                });
            },
        );
        hotkey_setting_row(ui, "设置页快捷键", "全局打开设置页。", |ui| {
            hotkey_combo(
                ui,
                "",
                "settings_hotkey",
                &mut model.settings_hotkey,
                "Comma",
            );
        });
        hotkey_setting_row(
            ui,
            "手写查字快捷键",
            "全局打开手写查字工具。",
            |ui| {
                hotkey_combo(ui, "", "handwrite_hotkey", &mut model.handwrite_hotkey, "H");
            },
        );
        hotkey_setting_row(ui, "OCR 快捷键", "全局打开 OCR 工具。", |ui| {
            ui.vertical(|ui| {
                hotkey_combo(ui, "", "ocr_hotkey", &mut model.ocr_hotkey, "O");
                hotkey_registration_status_label(ui, "ocr_registered");
            });
        });
        hotkey_setting_row(
            ui,
            "截图翻译快捷键",
            "截图识别后自动送入中英翻译。",
            |ui| {
                ui.vertical(|ui| {
                    hotkey_combo(
                        ui,
                        "",
                        "ocr_translate_hotkey",
                        &mut model.ocr_translate_hotkey,
                        "Y",
                    );
                    hotkey_registration_status_label(ui, "ocr_translate_registered");
                });
            },
        );
        hotkey_setting_row(
            ui,
            "中英翻译快捷键",
            "全局打开中英翻译浮窗。",
            |ui| {
                ui.vertical(|ui| {
                    hotkey_combo(ui, "", "translate_hotkey", &mut model.translate_hotkey, "T");
                    hotkey_registration_status_label(ui, "translate_registered");
                    if !translate_available {
                        status_badge(ui, StatusTone::Warning, "模型未安装");
                    }
                });
            },
        );
        ui.label(
            RichText::new("点击“按键录入”后直接按组合键；Esc 可取消录入。")
                .small()
                .color(fluent_palette(ui).muted),
        );
    });
}

// Keep every control aligned while reserving enough space for the editor.
// Narrow windows place the editor below the setting title.
const HOTKEY_CONTROL_WIDTH: f32 = 400.0;

fn hotkey_setting_row(
    ui: &mut egui::Ui,
    title: &str,
    description: &str,
    add_control: impl FnOnce(&mut egui::Ui),
) {
    let mut spec = SettingSpec::new(title, description);
    spec.control_width = HOTKEY_CONTROL_WIDTH;
    setting_spec_row(ui, spec, add_control);
}

fn hotkey_setting_toggle(ui: &mut egui::Ui, title: &str, description: &str, value: &mut bool) {
    hotkey_setting_row(ui, title, description, |ui| {
        capsule_switch(ui, value);
    });
}

fn clipboard_diagnostics_ui(ui: &mut egui::Ui, panel: &mut ClipboardPanel) {
    use mpsc::TryRecvError;
    use pinyin_ime::clipboard_store::capture_diagnostics;

    let interval = Duration::from_secs(2);
    ui.ctx().request_repaint_after(interval);
    if let Some(rx) = &panel.pending {
        match rx.try_recv() {
            Err(TryRecvError::Empty) => {}
            result => {
                panel.pending = None;
                panel.result = Some(result.unwrap_or_else(|_| Err(String::new())));
            }
        }
    }
    if panel.pending.is_none() && panel.requested.is_none_or(|t| t.elapsed() >= interval) {
        let (tx, rx) = mpsc::channel();
        panel.requested = Some(Instant::now());
        let ctx = ui.ctx().clone();
        let worker = thread::Builder::new()
            .name("clipboard-status".into())
            .spawn(move || {
                let _ = tx.send(capture_diagnostics());
                ctx.request_repaint();
            });
        if worker.is_ok() {
            panel.pending = Some(rx);
        } else {
            panel.result = Some(Err(String::new()));
        }
    }
    let timed_out = panel.pending.is_some()
        && panel
            .requested
            .is_some_and(|t| t.elapsed() > Duration::from_secs(5));
    section_panel(ui, "剪贴板诊断", |ui| {
        let stats = match &panel.result {
            Some(Ok(stats)) if !timed_out => stats,
            None if !timed_out => {
                ui.label("正在读取运行状态…");
                return;
            }
            _ => {
                inline_notice(
                    ui,
                    StatusTone::Warning,
                    "无法连接记录服务。请重新启用后台保存，若仍无响应，请重启输入法。",
                );
                return;
            }
        };
        let (label, tone) = if stats.private {
            ("隐私模式已暂停记录", StatusTone::Info)
        } else if !stats.enabled {
            ("后台保存已关闭", StatusTone::Info)
        } else if stats.history_disabled {
            ("历史上限为 0，暂停保存", StatusTone::Warning)
        } else if stats.retrying {
            ("读写异常", StatusTone::Warning)
        } else if !stats.running {
            ("等待后台响应", StatusTone::Warning)
        } else if !stats.event_mode {
            ("轮询运行中", StatusTone::Warning)
        } else {
            ("正常运行", StatusTone::Success)
        };
        setting_row(
            ui,
            "功能状态",
            "按已保存的配置显示，每 2 秒刷新。",
            |ui| {
                status_badge(ui, tone, label);
            },
        );
        if let Some(notice) = &stats.notice {
            inline_notice(ui, StatusTone::Warning, notice);
        }
        if stats.enabled && !stats.private && (!stats.running || !stats.event_mode) {
            inline_notice(
                ui,
                StatusTone::Warning,
                "若长时间未恢复，请在“历史设置”中关闭后台保存并保存设置，再重新启用。",
            );
        }
        let seconds = stats.uptime_secs;
        egui::Grid::new("clipboard-diagnostic-counters")
            .num_columns(2)
            .spacing([48.0, 10.0])
            .show(ui, |ui| {
                ui.label("运行时长");
                ui.strong(format!(
                    "{} 小时 {} 分 {} 秒",
                    seconds / 3600,
                    seconds / 60 % 60,
                    seconds % 60
                ));
                ui.end_row();
                for (name, value) in [
                    ("成功保存", stats.saved),
                    ("读取失败", stats.read_failures),
                    ("去重过滤", stats.duplicates),
                    ("其他跳过", stats.filtered),
                    ("保存失败", stats.save_failures),
                ] {
                    ui.label(name);
                    ui.strong(format!("{value} 次"));
                    ui.end_row();
                }
                ui.label("等待写入");
                ui.strong(format!("{} 条", stats.pending));
                ui.end_row();
                ui.label("最近异常");
                ui.label(stats.last_error.as_deref().unwrap_or("无"));
                ui.end_row();
            });
        ui.add_space(10.0);
        ui.label(
            "统计本次引擎运行期间的操作，包含手动刷新。成功以写入完成为准，失败按尝试次数计。",
        );
        ui.label(
            "其他跳过包括非文本、敏感内容和超限记录。诊断仅在内存中统计状态，不保存剪贴板正文。",
        );
    });
}

pub(super) fn clipboard_settings_ui(ui: &mut egui::Ui, app: &mut SettingsApp) {
    app.reset_section_scroll |= sub_page_tabs(
        ui,
        &mut app.clipboard_panel.show_diagnostics,
        &[(false, "历史设置"), (true, "剪贴板诊断")],
    );
    ui.add_space(10.0);
    if app.clipboard_panel.show_diagnostics {
        clipboard_diagnostics_ui(ui, &mut app.clipboard_panel);
        return;
    }
    section_panel(ui, "历史记录", |ui| {
        setting_toggle(
            ui,
            "后台保存剪贴板历史",
            "关闭后不再记录系统剪贴板文本；已保存内容仍可在下方清空。打开剪贴板窗口或刷新仍可读取当前文本，上述容量规则同样适用。",
            &mut app.model.clipboard_background_enabled,
        );
        ui.scope(|ui| {
            setting_slider_usize(
                ui,
                "历史记录上限",
                "最多保留的普通剪贴板条数；设为 0 表示不保留普通历史。",
                &mut app.model.clipboard_max_history_items,
                0..=300,
            );
            setting_slider_usize(
                ui,
                "置顶记录上限",
                "最多保留的置顶剪贴板条数；设为 0 表示不保留置顶记录。",
                &mut app.model.clipboard_max_pinned_items,
                0..=100,
            );
            setting_slider_usize(
                ui,
                "单条文本上限",
                "按 UTF-16 单元计数，最多 1,000,000。保留原始换行和缩进，超限整条跳过并提示。",
                &mut app.model.clipboard_max_text_utf16_units,
                20..=1_000_000,
            );
            if app.model.clipboard_max_text_utf16_units < 1_000_000
                && outline_button(ui, "将单条上限提高到 1,000,000").clicked()
            {
                app.model.clipboard_max_text_utf16_units = 1_000_000;
            }
            setting_toggle(
                ui,
                "候选栏显示剪贴板片段",
                "关闭后仍可使用剪贴板候选，但候选栏不显示复制文本预览。",
                &mut app.model.clipboard_candidate_preview_enabled,
            );
            setting_toggle(
                ui,
                "记录来源应用",
                "开启后会在剪贴板历史中保存复制来源进程路径。",
                &mut app.model.clipboard_record_source_app,
            );
            setting_slider_usize(
                ui,
                "自动清理天数",
                "用于剪贴板管理器的自动清理参考；0 表示不按天数清理。",
                &mut app.model.clipboard_max_age_days,
                0..=3650,
            );
            setting_toggle(
                ui,
                "置顶也按天数清理",
                "开启后，按天数清理时也会处理置顶记录；清理天数为 0 时不按天数清理。",
                &mut app.model.clipboard_pinned_respects_max_age,
            );
        });
    });

    let clipboard_path = pinyin_ime::clipboard_store::store_path();
    let clipboard_storage_status = clipboard_storage_status_text(&clipboard_path);
    section_panel(ui, "存储与维护", |ui| {
        setting_row(ui, "加密状态", &clipboard_storage_status, |ui| {
            let status = clipboard_storage_status
                .split_once('：')
                .map(|(status, _)| status)
                .unwrap_or("本地存储");
            ui.label(status).on_hover_text(&clipboard_storage_status);
        });
        data_location_row(
            ui,
            "历史数据库",
            "剪贴板历史仅在后台保存开启时写入本机数据库。",
            &clipboard_path,
            |ui| {
                if outline_button(ui, "打开").clicked() {
                    app.open_data_location(clipboard_path.clone());
                }
            },
        );
        inline_notice(
            ui,
            StatusTone::Danger,
            "清空会删除本机已保存的剪贴板历史和置顶项。",
        );
        ui.add_space(6.0);
        if danger_button(ui, "清空历史").clicked() {
            app.clear_clipboard();
        }
    });

    section_panel(ui, "敏感应用", |ui| {
        privacy_process_list_row(
            ui,
            "永不剪贴板",
            "进程名单以明文保存到 config.ini；匹配这些进程时，不解析剪贴板历史候选。",
            &mut app.model.privacy_never_clipboard_processes,
        );
    });
}

struct HotkeyRegistrationStatus {
    enabled: bool,
    hotkey: Option<String>,
    reason: Option<String>,
    error: Option<String>,
}

fn hotkey_registration_status_label(ui: &mut egui::Ui, status_key: &str) {
    let (text, tone) = match read_hotkey_registration_status(status_key) {
        Some(status) if status.enabled => {
            let hotkey = status.hotkey.unwrap_or_else(|| "未知快捷键".to_string());
            (format!("已生效 {hotkey}"), StatusTone::Success)
        }
        Some(status) if status.reason.as_deref() == Some("disabled") => {
            ("已关闭".to_string(), StatusTone::Info)
        }
        Some(status) => {
            let detail = status
                .error
                .or(status.reason)
                .unwrap_or_else(|| "注册失败".to_string());
            (format!("注册失败 {detail}"), StatusTone::Warning)
        }
        None => ("等待托盘注册".to_string(), StatusTone::Info),
    };
    status_badge(ui, tone, &text);
}

fn read_hotkey_registration_status(status_key: &str) -> Option<HotkeyRegistrationStatus> {
    let path = app_paths::local_data_dir()?.join("screenshot_hotkey_status.txt");
    let body = fs::read_to_string(path).ok()?;
    parse_hotkey_registration_status(&body, status_key)
}

fn parse_hotkey_registration_status(
    body: &str,
    status_key: &str,
) -> Option<HotkeyRegistrationStatus> {
    let tokens = body.split_whitespace().collect::<Vec<_>>();
    let mut idx = 0usize;
    while idx < tokens.len() {
        let Some((key, value)) = tokens[idx].split_once('=') else {
            idx += 1;
            continue;
        };
        if key != status_key {
            idx += 1;
            continue;
        }

        let mut status = HotkeyRegistrationStatus {
            enabled: value == "1",
            hotkey: None,
            reason: None,
            error: None,
        };
        idx += 1;
        while idx < tokens.len() {
            let Some((token_key, token_value)) = tokens[idx].split_once('=') else {
                idx += 1;
                continue;
            };
            if is_hotkey_status_start_token(token_key) {
                break;
            }
            match token_key {
                "hotkey" => status.hotkey = Some(token_value.to_string()),
                "reason" => status.reason = Some(token_value.to_string()),
                "error" => status.error = Some(token_value.to_string()),
                _ => {}
            }
            idx += 1;
        }
        return Some(status);
    }
    None
}

fn is_hotkey_status_start_token(key: &str) -> bool {
    key == "registered" || key.ends_with("_registered")
}
