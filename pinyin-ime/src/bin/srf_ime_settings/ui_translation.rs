use super::*;

pub(super) fn translation_page_ui(ui: &mut egui::Ui, app: &mut SettingsApp) {
    let mut open_translate = false;
    let mut check_translate = false;
    use external_translation as hy;
    if let Some(Ok(value)) = app.hy.live_rx.as_ref().map(|rx| rx.try_recv()) {
        app.hy.live = value;
        app.hy.live_rx = None;
    }
    if app.hy.live_rx.is_none() && app.hy.updated.is_none_or(|t| t.elapsed().as_secs() >= 4) {
        let (tx, rx) = mpsc::channel();
        app.hy.live_rx = Some(rx);
        app.hy.updated = Some(Instant::now());
        let ctx = ui.ctx().clone();
        std::thread::spawn(move || {
            let _ = tx.send(hy::live_status());
            ctx.request_repaint();
        });
    }
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_secs(4));
    section_panel(ui, "HY2 翻译联动", |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(if app.hy.live.is_empty() {
                "正在读取引擎状态…"
            } else {
                &app.hy.live
            });
            if outline_button(ui, "释放空闲模型").clicked() && app.translation_check_rx.is_none()
            {
                let (tx, rx) = mpsc::channel();
                app.translation_check_rx = Some(rx);
                std::thread::spawn(move || {
                    let _ = tx.send(hy::engine_command("release", "").unwrap_or_else(|e| e));
                });
            }
        });
        let prefs = app.hy.prefs.get_or_insert_with(hy::TranslationPrefs::load);
        let old = prefs.clone();
        setting_row(ui,"候选栏实时翻译","仅翻译选中的普通候选。空格按原方式上屏，Shift 加确认键插入双语，Ctrl 加确认键展开，Alt+1 至 5 切换英、中、日、韩、法。",|ui|{
            controls::checkbox(ui,&mut prefs.inline,"启用");
            egui::ComboBox::from_id_salt("hykey").selected_text(prefs.shortcut.clone()).show_ui(ui,|ui|{
                for key in ["Tab","F8"]{ui.selectable_value(&mut prefs.shortcut,key.into(),key);}
            });
        });
        if prefs.inline {
            if prefs.shortcut == "Tab" {
                ui.small("Tab 将替代原有的候选切换键。需要保留切换功能时请选择 F8。");
            }
            ui.add(
                egui::Slider::new(&mut prefs.delay, 100..=1000)
                    .step_by(50.)
                    .text("停顿时间（毫秒）"),
            );
        }
        setting_row(
            ui,
            "性能模式",
            "节省内存时闲置释放，智能模式沿用 HY2 的空闲策略，极速模式随托盘启动预热并保留模型。",
            |ui| {
                for (k, v) in [("eco", "节省内存"), ("smart", "智能"), ("fast", "极速")] {
                    ui.selectable_value(&mut prefs.performance, k.into(), v);
                }
            },
        );
        ui.horizontal_wrapped(|ui| {
            ui.label("翻译风格");
            for &(k, v) in hy::STYLES {
                ui.selectable_value(&mut prefs.style, k.into(), v);
            }
        });
        ui.horizontal_wrapped(|ui| {
            controls::checkbox(ui, &mut prefs.compact, "紧凑预览");
            controls::checkbox(ui, &mut prefs.bilingual, "确认时双语输出（优先于自动操作）");
            controls::checkbox(ui, &mut prefs.history, "允许 HY2 保存预览历史");
        });
        ui.small("以上选项即时保存。候选栏实时翻译始终不写入历史。");
        if old != *prefs {
            if let Err(e) = prefs.save() {
                app.status = e;
                *prefs = old;
            } else if old.performance != prefs.performance {
                let mode = prefs.performance.clone();
                let (tx, rx) = mpsc::channel();
                app.translation_check_rx = Some(rx);
                std::thread::spawn(move || {
                    let _ = tx.send(hy::engine_command("performance", &mode).unwrap_or_else(|e| e));
                });
            }
        }
    });
    section_panel(ui, "本地翻译（HY-MT2 联动）", |ui| {
        setting_row(
            ui,
            "HY-MT2 / WinTranslator",
            "候选（Ctrl+Shift+Enter / vv tr）、选区和 OCR 共用常驻流式翻译预览；支持双工实时生成、术语表直加与无痕回填。",
            |ui| {
                if outline_button(ui, "打开").clicked() {
                    open_translate = true;
                }
                if outline_button(ui, "检测").clicked() {
                    check_translate = true;
                }
                if outline_button(ui, "预加载引擎").clicked() {
                    external_translation::preload_translator_async();
                    app.status = "已向 HY-MT2 发送本地模型预加载请求。".into();
                }
            },
        );
        if !translation_available() {
            inline_notice(
                ui,
                StatusTone::Warning,
                "未找到翻译服务。请安装 HY-MT2 翻译机或选择程序路径。",
            );
        }
        executable_path_row(
            ui,
            "翻译程序路径",
            "可留空自动检测 HY-MT2（支持 HKCU/HKLM 注册表与默认安装目录）；仍兼容 WinTranslator.exe。",
            &mut app.model.wintranslator_path,
            "自动检测",
        );
        let languages = external_translation::supported_languages();
        setting_combo_row(
            ui,
            "目标语言",
            "已同步 HY-MT2 全量 38 种语言；自动模式支持中英互译与代码/标识符过滤。",
            external_translation::language_label(&app.model.translate_target_language),
            "translate_target_language",
            |ui| {
                for (code, label) in &languages {
                    selectable_string(
                        ui,
                        &mut app.model.translate_target_language,
                        code.as_str(),
                        label.as_str(),
                    );
                }
            },
        );
        setting_combo_row(
            ui,
            "翻译完成后",
            "候选、选区和 OCR 的默认操作；短单行优先直输不改动剪贴板，长文粘贴后自动恢复原剪贴板。",
            translate_result_action_label(&app.model.translate_result_action),
            "translate_result_action",
            |ui| {
                selectable_string(
                    ui,
                    &mut app.model.translate_result_action,
                    "show",
                    "预览后确认输入",
                );
                selectable_string(
                    ui,
                    &mut app.model.translate_result_action,
                    "copy",
                    "自动复制",
                );
                selectable_string(
                    ui,
                    &mut app.model.translate_result_action,
                    "paste",
                    "自动粘贴",
                );
            },
        );
        let mut continuous = external_translation::continuous_translate_enabled();
        setting_row(
            ui,
            "连续翻译模式（中打英出）",
            "开启后，输入中文词组/整句并提交时将自动弹出翻译预览（也可在预览窗右上角随时开关）。",
            |ui| {
                if controls::checkbox(ui, &mut continuous, "启用连续翻译").changed() {
                    match external_translation::set_continuous_translate_enabled(continuous) {
                        Ok(()) => {
                            app.status = if continuous {
                                "已启用连续翻译模式（中打英出）。".into()
                            } else {
                                "已关闭连续翻译模式。".into()
                            };
                        }
                        Err(err) => app.status = format!("切换连续翻译模式失败：{err}"),
                    }
                }
                if outline_button(ui, "取消后台翻译").clicked() {
                    app.status = format!(
                        "已请求取消 {} 个后台会话。",
                        external_translation::cancel_pending_translations()
                    );
                }
            },
        );
        inline_notice(
            ui,
            StatusTone::Info,
            "建议分工：候选/选区/截图 OCR 翻译走开心输入法（内置 RapidOCR），网页整页与长文编辑走 HY-MT2。请注意不要与 HY-MT2 默认快捷键 Ctrl+Alt+T 冲突。",
        );
    });

    if open_translate {
        app.open_translate();
    }
    if check_translate {
        app.check_translation_environment();
    }
}
