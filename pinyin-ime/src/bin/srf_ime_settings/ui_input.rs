//! Settings page controls.
use super::*;

pub(super) fn input_habits_ui(
    ui: &mut egui::Ui,
    model: &mut SettingsModel,
    trial: &mut CorrectionTrial,
) {
    section_panel(ui, "模式默认值", |ui| {
        catalog::DEFAULT_ASCII.draw(ui, model);
        catalog::GLOBAL_ASCII.draw(ui, model);
        ui.add_enabled_ui(!model.global_ascii, |ui| {
            catalog::REMEMBER_APP_MODE.draw(ui, model)
        });
        catalog::UNDO_CANDIDATE.draw(ui, model);
        catalog::CHINESE_HALFWIDTH.draw(ui, model);
        if model.chinese_halfwidth {
            ui.weak("半角优先已开启。下方全角和中文标点选项暂不生效，关闭后恢复原来的选择。");
        }

        catalog::DEFAULT_FULL_SHAPE.draw(ui, model);
        catalog::DEFAULT_CHINESE_PUNCT.draw(ui, model);
        catalog::CURLY_PUNCT.draw(ui, model);

        catalog::AUTO_PAIR_PUNCT.draw(ui, model);

        catalog::NUMBER_FULLWIDTH.draw(ui, model);
        catalog::SYMBOL_FULLWIDTH.draw(ui, model);

        catalog::SHIFT_SYMBOL_TEMPORARY_ASCII.draw(ui, model);
    });

    section_panel(ui, "拼音能力", |ui| {
        catalog::DEFAULT_FUZZY_PINYIN.draw(ui, model);
        ui.add_enabled_ui(model.default_fuzzy_pinyin, |ui| {
            controls::collapsing(
                ui,
                "input_fuzzy_details",
                "模糊音细项",
                false,
                reveal_search_group(&[
                    &catalog::FUZZY_ZH_Z,
                    &catalog::FUZZY_CH_C,
                    &catalog::FUZZY_SH_S,
                    &catalog::FUZZY_N_L,
                    &catalog::FUZZY_F_H,
                    &catalog::FUZZY_AN_ANG,
                    &catalog::FUZZY_EN_ENG,
                    &catalog::FUZZY_IN_ING,
                ]),
                |ui| {
                    catalog::FUZZY_ZH_Z.draw(ui, model);
                    catalog::FUZZY_CH_C.draw(ui, model);
                    catalog::FUZZY_SH_S.draw(ui, model);
                    catalog::FUZZY_N_L.draw(ui, model);
                    catalog::FUZZY_F_H.draw(ui, model);
                    catalog::FUZZY_AN_ANG.draw(ui, model);
                    catalog::FUZZY_EN_ENG.draw(ui, model);
                    catalog::FUZZY_IN_ING.draw(ui, model);
                },
            );
        });
        catalog::JIANPIN.draw(ui, model);
        catalog::MIXED_PINYIN.draw(ui, model);

        catalog::MIXED_PINYIN_AGGRESSIVE.draw(ui, model);
    });
    correction_ui(ui, model, trial);

    section_panel(ui, "输入辅助", |ui| {
        catalog::DATE_AUTO_FORMAT.draw(ui, model);
        catalog::RETRY_ON_FAILURE.draw(ui, model);
    });
}

pub(super) fn input_tools_ui(ui: &mut egui::Ui, app: &mut SettingsApp) {
    quiet_section(ui, "辅助输入", |ui| {
        tool_row(
            ui,
            "U",
            "U 模式拆字",
            "使用部件编码辅助输入不认识读音的汉字。",
            |ui| {
                capsule_switch(ui, &mut app.model.u_mode);
            },
        );
        tool_row(
            ui,
            "EN",
            "英语单词输入",
            "中文模式下输入英文前缀时，启用内置 2 万词常用英文候选。",
            |ui| {
                capsule_switch(ui, &mut app.model.english_word_input);
            },
        );
    });
}

pub(super) fn custom_shortcuts_ui(ui: &mut egui::Ui, app: &mut SettingsApp) {
    section_panel(ui, "自定义短语 / 快捷码", |ui| {
        ui.horizontal_wrapped(|ui| {
            if outline_button(ui, "合并导入").clicked() {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("UTF-8 快捷短语", &["txt", "tsv"])
                    .pick_file()
                {
                    let result = (|| -> Result<String, String> {
                        if std::fs::metadata(&path).map_err(|e| e.to_string())?.len() > 1024 * 1024
                        {
                            return Err("文件超过 1 MB，请分批导入".into());
                        }
                        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
                        pinyin_ime::custom_shortcuts::merge_shortcut_text(
                            &app.model.custom_shortcuts,
                            &text,
                        )
                    })();
                    match result {
                        Ok(text) => {
                            app.model.custom_shortcuts = text;
                            app.status = "已去重合并，确认后保存设置。".into();
                        }
                        Err(error) => app.status = format!("导入失败，{error}"),
                    }
                }
            }
            if outline_button(ui, "导出明文").clicked() {
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("明文短语可能包含个人信息，请妥善保管")
                    .set_file_name("kaixin-shortcuts.txt")
                    .save_file()
                {
                    app.status = match std::fs::write(path, app.model.custom_shortcuts.as_bytes()) {
                        Ok(()) => "已导出 UTF-8 快捷短语。".into(),
                        Err(error) => format!("导出失败，{error}"),
                    };
                }
            }
            ui.weak("支持 TXT、两列 TSV。导入后需保存设置。");
        });
        let response = ui.add(text_field(
            TextEdit::multiline(&mut app.model.custom_shortcuts)
                .font(TextStyle::Monospace)
                .desired_width(f32::INFINITY)
                .desired_rows(5)
                .hint_text(";qq = name@example.com\n;;r = 此致，敬礼"),
        ));
        setting_row_help(response, "每行一个：快捷码 = 候选文本。多个候选用 | 分隔；换行可写成 \\n。保存后直接输入 ;qq 或 ;;r 即可出候选，也可输入 vv ;qq 调出同一组候选。");
    });
}

type TrialQuery = (String, CorrectionPrefs);
type TrialResult = Result<Vec<(String, bool, Option<String>)>, String>;
struct TrialWorker {
    tx: mpsc::Sender<TrialQuery>,
    rx: mpsc::Receiver<(TrialQuery, TrialResult)>,
}

impl TrialWorker {
    fn start(ctx: egui::Context) -> Self {
        let (tx, requests) = mpsc::channel::<TrialQuery>();
        let (results, rx) = mpsc::channel();
        thread::spawn(move || {
            use pinyin_ime::core::{
                default_phrase_lexicon_dir, CandidateMatchKind, CandidateSource, PinyinEngine,
            };
            let mut engine = default_phrase_lexicon_dir()
                .ok_or_else(|| "未找到拼音词库，请检查安装目录。".to_string())
                .and_then(|dir| PinyinEngine::correction_trial(&dir));
            while let Ok(mut query) = requests.recv() {
                while let Ok(next) = requests.try_recv() {
                    query = next;
                }
                let result = match &mut engine {
                    Ok(engine) => engine.trial_lookup(&query.0, query.1).map(|rows| {
                        rows.into_iter()
                            .take(5)
                            .map(|(text, _, meta)| {
                                (
                                    text,
                                    meta.source == CandidateSource::Correction
                                        || meta.match_kind == CandidateMatchKind::Correction,
                                    meta.correction_target,
                                )
                            })
                            .collect()
                    }),
                    Err(err) => Err(err.clone()),
                };
                if results.send((query, result)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Self { tx, rx }
    }
}

#[derive(Default)]
pub(in super::super) struct CorrectionTrial {
    text: String,
    sent: Option<TrialQuery>,
    result: Option<TrialResult>,
    worker: Option<TrialWorker>,
}
impl CorrectionTrial {
    fn draw(&mut self, ui: &mut egui::Ui, model: &SettingsModel) {
        ui.horizontal_wrapped(|ui| {
            ui.add(text_field(
                TextEdit::singleline(&mut self.text)
                    .char_limit(48)
                    .desired_width(200.0)
                    .hint_text("输入拼音试一试"),
            ));
            for example in ["wanshagn", "waima", "wnashagn"] {
                if ui.small_button(example).clicked() {
                    self.text = example.into();
                }
            }
            if !self.text.is_empty() && ui.small_button("清空").clicked() {
                *self = Self::default();
            }
        });
        let raw = self.text.trim();
        if raw.is_empty() {
            self.sent = None;
            self.result = None;
            ui.weak("使用本机拼音引擎与当前纠错设置试算，不写入学习记录。");
            return;
        }
        if !raw.is_ascii() || raw.chars().any(char::is_control) {
            ui.weak("请切换到英文状态，直接键入拼音字母。");
            return;
        }
        let query = (raw.to_owned(), model.correction);
        let worker = self
            .worker
            .get_or_insert_with(|| TrialWorker::start(ui.ctx().clone()));
        if self.sent.as_ref() != Some(&query) {
            self.result = None;
            if worker.tx.send(query.clone()).is_err() {
                self.worker = None;
                ui.label("试输入引擎已退出，正在重新加载。");
                ui.ctx().request_repaint();
                return;
            }
            self.sent = Some(query.clone());
        }
        loop {
            match worker.rx.try_recv() {
                Ok((q, result)) => {
                    if q == query {
                        self.result = Some(result);
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.result = Some(Err("试输入已结束，清空后可重试。".into()));
                    break;
                }
            }
        }
        match &self.result {
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("正在查询本地词库…");
                });
            }
            Some(Err(error)) => {
                ui.weak(error);
            }
            Some(Ok(rows)) if rows.is_empty() => {
                ui.weak("暂无候选");
            }
            Some(Ok(rows)) => {
                ui.horizontal_wrapped(|ui| {
                    for (i, (text, corrected, target)) in rows.iter().enumerate() {
                        let mark = if *corrected && model.highlight_typo_candidates {
                            "~"
                        } else {
                            ""
                        };
                        let detail = if *corrected && model.show_corrected_reading {
                            target
                                .as_ref()
                                .map(|s| format!(" ({s})"))
                                .unwrap_or_default()
                        } else {
                            String::new()
                        };
                        let label = RichText::new(format!("{}. {mark}{text}{detail}", i + 1));
                        ui.label(if i == 0 {
                            label.strong().color(fluent_palette(ui).accent)
                        } else {
                            label
                        });
                    }
                });
            }
        }
    }
}

fn correction_ui(ui: &mut egui::Ui, model: &mut SettingsModel, trial: &mut CorrectionTrial) {
    section_panel(ui, "拼写与纠错", |ui| {
        use CorrectionLevel::*;
        let current = model.correction.enabled.then_some(model.correction.level);
        let options = [
            (None, "关闭", "不补充拼写纠错候选。"),
            (Some(Light), "轻度", "保守匹配，尽量保留原拼音。"),
            (Some(Medium), "标准", "尝试邻键、调序等常见拼写错误。"),
            (
                Some(Strong),
                "强力（推荐）",
                "额外尝试两处调序和末尾漏键，可能出现更多纠错候选。",
            ),
        ];
        let (_, label, hint) = options.iter().find(|x| x.0 == current).unwrap();
        setting_combo_row(
            ui,
            "智能纠错",
            hint,
            label.to_string(),
            "correction_level",
            |ui| {
                for (level, title, desc) in options {
                    if ui
                        .selectable_label(current == level, title)
                        .on_hover_text(desc)
                        .clicked()
                    {
                        model.correction.enabled = level.is_some();
                        if let Some(level) = level {
                            model.correction.level = level;
                        }
                    }
                }
            },
        );
        controls::collapsing(
            ui,
            "correction_advanced",
            "纠错高级选项",
            false,
            reveal_search_group(&[
                &catalog::INPUT_HIGHLIGHT,
                &catalog::SHOW_CORRECTED_READING,
                &catalog::CORRECTION_REMEMBER,
                &catalog::CORRECTION_ALLOW_FIRST,
                &catalog::CORRECTION_PROTECT_ENGLISH,
            ]),
            |ui| {
                catalog::INPUT_HIGHLIGHT.draw(ui, model);
                catalog::SHOW_CORRECTED_READING.draw(ui, model);
                catalog::CORRECTION_REMEMBER.draw(ui, model);
                catalog::CORRECTION_ALLOW_FIRST.draw(ui, model);
                catalog::CORRECTION_PROTECT_ENGLISH.draw(ui, model);
            },
        );
        trial.draw(ui, model);
    });
}
