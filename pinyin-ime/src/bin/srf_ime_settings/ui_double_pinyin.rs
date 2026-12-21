use super::*;
use pinyin::ToPinyin;
use pinyin_ime::shuangpin::{template, Layout, ROWS, SCHEMES};
use std::sync::Arc;

#[derive(Clone, Default)]
struct Keyboard {
    schema: String,
    draft: String,
    table: Option<Arc<Layout>>,
    first: Option<char>,
    pair: String,
    query: String,
    message: String,
    dark_print: bool,
    lesson: usize,
    answer: String,
}

fn choice(
    ui: &mut egui::Ui,
    title: &str,
    hint: &str,
    value: &mut String,
    options: &[(&str, &str)],
) {
    let label = options
        .iter()
        .find(|(k, _)| *k == value.as_str())
        .unwrap_or(&options[0])
        .1;
    setting_combo_row(ui, title, hint, label, title, |ui| {
        for &(key, name) in options {
            ui.selectable_value(value, key.to_string(), name);
        }
    });
}

pub(super) fn page(ui: &mut egui::Ui, app: &mut SettingsApp) {
    let id = ui.make_persistent_id("double-pinyin-keyboard");
    let mut kb = ui
        .ctx()
        .data_mut(|data| data.remove_temp::<Keyboard>(id))
        .unwrap_or_default();
    let m = &mut app.model;
    section_panel(ui, "双拼输入", |ui| {
        setting_toggle(
            ui,
            "默认启用双拼",
            "保存后使用选定的双拼方案。",
            &mut m.default_double_pinyin,
        );
        setting_toggle(
            ui,
            "快捷键切换",
            "按 Ctrl+Shift+D 在全拼和双拼之间切换。",
            &mut m.double_pinyin_hotkey,
        );
        let previous = m.double_pinyin_schema.clone();
        choice(
            ui,
            "双拼方案",
            "选择后可在下方试键。",
            &mut m.double_pinyin_schema,
            SCHEMES,
        );
        if m.double_pinyin_schema == "custom" && m.double_pinyin_custom.is_empty() {
            m.double_pinyin_custom = template(&previous);
        }
        choice(
            ui,
            "输入模式",
            "纯双拼仅按双键解析。智能模式优先双拼，自由混输可在一串中穿插全拼和简拼。",
            &mut m.double_pinyin_mode,
            &[
                ("smart", "智能双拼"),
                ("strict", "纯双拼"),
                ("free", "自由混输"),
            ],
        );
        ui.horizontal_wrapped(|ui| {
            if outline_button(ui, "应用当前模式推荐设置").clicked() {
                m.double_pinyin_full = m.double_pinyin_mode != "strict";
                m.double_pinyin_abbrev = m.double_pinyin_full;
                m.double_pinyin_preview = true;
                m.double_pinyin_correction = m.double_pinyin_mode != "strict";
            }
            ui.weak(match m.double_pinyin_mode.as_str() {
                "strict" => "仅双拼，推荐关闭纠错",
                "free" => "双拼、简拼和全拼任意组合",
                _ => "优先完整双拼，按需补充混输",
            });
        });
        if m.double_pinyin_mode != "strict" {
            setting_toggle(
                ui,
                "兼容全拼",
                "智能模式按需补充全拼，自由模式同时查找全拼。",
                &mut m.double_pinyin_full,
            );
            setting_toggle(
                ui,
                "兼容简拼",
                "允许用首字母查找词组。",
                &mut m.double_pinyin_abbrev,
            );
        }
        setting_toggle(
            ui,
            "末键联想",
            "最后一个音节只输入了声母时，预测后续候选。",
            &mut m.double_pinyin_preview,
        );
        setting_toggle(
            ui,
            "双拼纠错",
            "未命中常用整词时，尝试邻键、交换、漏键和多键。",
            &mut m.double_pinyin_correction,
        );
        choice(
            ui,
            "候选栏编码",
            "只改变候选栏显示，编辑时仍使用原始按键。",
            &mut m.double_pinyin_display,
            &[
                ("both", "双拼 + 全拼"),
                ("raw", "双拼原码"),
                ("pinyin", "展开全拼"),
            ],
        );
    });
    let schema = &m.double_pinyin_schema;
    if kb.schema != *schema {
        kb.message.clear();
    }
    if schema == "custom" {
        section_panel(ui, "自定义键位", |ui| {
            ui.label(
                "每项用空格分隔。zero=repeat 表示按首字母起键，zero=o 表示固定用 O。v 表示 ü。",
            );
            ui.add(
                egui::TextEdit::multiline(&mut m.double_pinyin_custom)
                    .desired_width(f32::INFINITY)
                    .desired_rows(3)
                    .char_limit(1024),
            );
            ui.horizontal_wrapped(|ui| {
                egui::ComboBox::from_id_salt("sp-copy")
                    .selected_text("从已有方案复制")
                    .show_ui(ui, |ui| {
                        for &(key, name) in SCHEMES.iter().filter(|(k, _)| *k != "custom") {
                            if ui.selectable_label(false, name).clicked() {
                                m.double_pinyin_custom = template(key);
                            }
                        }
                    });
                if outline_button(ui, "导入方案").clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("双拼方案", &["txt"])
                        .pick_file()
                    {
                        kb.message = match std::fs::read_to_string(path)
                            .map_err(|e| e.to_string())
                            .and_then(|s| {
                                let spec = s
                                    .trim_start_matches('\u{feff}')
                                    .split_whitespace()
                                    .collect::<Vec<_>>()
                                    .join(" ");
                                Layout::new("custom", &spec)?;
                                Ok(spec)
                            }) {
                            Ok(spec) => {
                                m.double_pinyin_custom = spec;
                                "已载入方案，保存后生效".into()
                            }
                            Err(e) => format!("导入失败，{e}"),
                        };
                    }
                }
                if outline_button(ui, "导出方案").clicked() {
                    let spec = m
                        .double_pinyin_custom
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ");
                    kb.message = match Layout::new("custom", &spec) {
                        Err(e) => e,
                        Ok(_) => save_file("双拼方案.txt", &spec),
                    };
                }
            });
        });
    }
    if kb.schema != *schema || kb.draft != m.double_pinyin_custom || kb.table.is_none() {
        kb.first = None;
        kb.pair.clear();
        kb.answer.clear();
        kb.schema = schema.clone();
        kb.draft = m.double_pinyin_custom.clone();
        match Layout::new(schema, &kb.draft) {
            Ok(table) => kb.table = Some(Arc::new(table)),
            Err(e) => {
                kb.table = None;
                inline_notice(ui, StatusTone::Warning, &e);
            }
        }
    }
    if let Some(layout) = kb.table.clone() {
        section_panel(ui, "双拼练习", |ui| {
            let lessons = [
                ("你好", "ni hao"),
                ("中国", "zhong guo"),
                ("出发", "chu fa"),
                ("世界", "shi jie"),
                ("安全", "an quan"),
                ("开心输入法", "kai xin shu ru fa"),
            ];
            let (word, py) = lessons[kb.lesson];
            let Some(keys) = py
                .split_whitespace()
                .map(|p| layout.encode(p))
                .collect::<Option<Vec<_>>>()
            else {
                return;
            };
            let code = keys.concat();
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!(
                    "{}/{}  {word}  ·  {py}",
                    kb.lesson + 1,
                    lessons.len()
                ));
                ui.add(
                    egui::TextEdit::singleline(&mut kb.answer)
                        .hint_text("切换至英文后输入双拼")
                        .desired_width(185.)
                        .char_limit(code.len()),
                );
                kb.answer.make_ascii_lowercase();
                if outline_button(ui, "下一题").clicked() {
                    kb.lesson = (kb.lesson + 1) % lessons.len();
                    kb.answer.clear();
                    ui.ctx().request_repaint();
                    return;
                }
            });
            let n = kb
                .answer
                .bytes()
                .zip(code.bytes())
                .take_while(|(a, b)| a == b)
                .count();
            if n < kb.answer.len() {
                ui.label(format!(
                    "第 {} 键有误，请退格后输入 {}",
                    n + 1,
                    code[n..n + 1].to_uppercase()
                ));
            } else if n == code.len() {
                ui.strong(format!("正确！  {}", keys.join(" ").to_uppercase()));
            } else {
                let target = py.split_whitespace().nth(n / 2).unwrap_or_default();
                let key = code.as_bytes()[n] as char;
                let (i, f) = layout.key_labels(key);
                ui.label(format!(
                    "当前音节 {target}　下一键 {}　{}",
                    key.to_ascii_uppercase(),
                    if n % 2 == 0 { i } else { f }
                ));
            }
        });
        section_panel(ui, "键位图与试键", |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong(layout.name);
                ui.label(if layout.zero == '*' {
                    "零声母按原音起键".to_owned()
                } else {
                    format!("零声母用 {} 起键", layout.zero.to_ascii_uppercase())
                });
                if let Some(sample) = ["ni", "hao", "zhong", "guo"]
                    .map(|py| layout.encode(py))
                    .into_iter()
                    .collect::<Option<Vec<_>>>()
                {
                    ui.label(format!(
                        "你好  {} {}　　 中国  {} {}",
                        sample[0], sample[1], sample[2], sample[3]
                    ));
                }
            });
            draw_keyboard(ui, &layout, &mut kb);
            ui.collapsing("零声母速查", |ui| {
                ui.horizontal_wrapped(|ui| {
                    for py in [
                        "a", "ai", "an", "ang", "ao", "e", "ei", "en", "eng", "er", "o", "ou",
                    ] {
                        if let Some(keys) = layout.encode(py) {
                            ui.label(format!("{py}  {}", keys.to_ascii_uppercase()));
                            ui.add_space(8.);
                        }
                    }
                });
            });
            ui.horizontal_wrapped(|ui| {
                if outline_button(ui, "重置试键").clicked() {
                    kb.first = None;
                    kb.pair.clear();
                }
                if outline_button(ui, "导出键位图").clicked() {
                    kb.message = save_file("双拼键位图.svg", &print_sheet(&layout, kb.dark_print));
                }
                ui.checkbox(&mut kb.dark_print, "深色导出");
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label("编码反查");
                ui.add(
                    egui::TextEdit::singleline(&mut kb.query)
                        .hint_text("汉字或空格分隔的全拼")
                        .char_limit(64)
                        .desired_width(225.0),
                );
            });
            if !kb.query.is_empty() {
                let mut out = Vec::new();
                for word in kb.query.split_whitespace() {
                    let normalized = word.replace(['ü', 'Ü'], "v").to_ascii_lowercase();
                    let syllables = if normalized.is_ascii() {
                        vec![normalized]
                    } else {
                        word.chars()
                            .map(|ch| {
                                ch.to_pinyin().map_or_else(
                                    || ch.to_string(),
                                    |py| py.plain().replace('ü', "v"),
                                )
                            })
                            .collect()
                    };
                    for py in syllables {
                        out.push(format!(
                            "{}  {}",
                            py,
                            layout.encode(&py).unwrap_or("—").to_ascii_uppercase()
                        ));
                    }
                }
                ui.label(out.join("　·　"));
                ui.weak("多音字按常用读音显示，也可输入指定拼音。");
            }
        });
    }
    if !kb.message.is_empty() {
        ui.label(&kb.message);
    }
    ui.ctx().data_mut(|data| data.insert_temp(id, kb));
}

fn draw_keyboard(ui: &mut egui::Ui, table: &Layout, kb: &mut Keyboard) {
    let dark = ui.visuals().dark_mode;
    let initial = if dark {
        Color32::from_rgb(125, 193, 255)
    } else {
        Color32::from_rgb(30, 93, 169)
    };
    let final_color = if dark {
        Color32::from_rgb(108, 221, 182)
    } else {
        Color32::from_rgb(0, 115, 91)
    };
    ui.horizontal_wrapped(|ui| {
        ui.colored_label(initial, "声母");
        ui.colored_label(final_color, "韵母");
        ui.label(match kb.first {
            Some(a) => format!("已选 {}，高亮键可作第二键", a.to_ascii_uppercase()),
            None if kb.pair.is_empty() => "点选首键，查看可用韵母".into(),
            None => kb.pair.clone(),
        });
    });
    egui::ScrollArea::horizontal()
        .id_salt("sp-keys")
        .show(ui, |ui| {
            let step = ((ui.available_width() - 2.) / 10.35).clamp(48., 86.);
            let first = kb.first;
            for (row, keys) in ROWS.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.;
                    ui.add_space([0., 0.28, 0.78][row] * step);
                    for key in keys.chars() {
                        let (i, f) = table.key_labels(key);
                        let py = first.and_then(|a| table.pair(a as u8, key as u8));
                        let (rect, response) = ui
                            .allocate_exact_size(egui::vec2(step - 3., 56.), egui::Sense::click());
                        let visual = ui.style().interact(&response);
                        let bg = if py.is_some() {
                            final_color.gamma_multiply(0.23)
                        } else if first == Some(key) {
                            initial.gamma_multiply(0.23)
                        } else {
                            visual.weak_bg_fill
                        };
                        let painter = ui.painter();
                        painter.rect(
                            rect,
                            egui::Rounding::same(5.),
                            bg,
                            egui::Stroke::new(
                                1.0_f32,
                                if py.is_some() {
                                    final_color
                                } else {
                                    ui.visuals().widgets.noninteractive.bg_stroke.color
                                },
                            ),
                        );
                        let pos = rect.left_top() + egui::vec2(5., 4.);
                        painter.text(
                            pos,
                            egui::Align2::LEFT_TOP,
                            key.to_ascii_uppercase(),
                            egui::FontId::proportional(15.),
                            ui.visuals().text_color(),
                        );
                        painter.text(
                            rect.right_top() + egui::vec2(-4., 5.),
                            egui::Align2::RIGHT_TOP,
                            &i,
                            egui::FontId::proportional(13.),
                            initial,
                        );
                        let font =
                            ((step - 7.) * 1.72 / (f.chars().count().max(1) as f32)).clamp(9., 13.);
                        painter.text(
                            rect.center_bottom() - egui::vec2(0., 8.),
                            egui::Align2::CENTER_BOTTOM,
                            &f,
                            egui::FontId::proportional(font),
                            final_color,
                        );
                        if response.clicked() {
                            if let (Some(a), Some(py)) = (first, py) {
                                kb.pair = format!(
                                    "{}{}  →  {py}",
                                    a.to_ascii_uppercase(),
                                    key.to_ascii_uppercase()
                                );
                                kb.first = None;
                            } else if !i.is_empty() {
                                kb.first = Some(key);
                            }
                        }
                        response.on_hover_text(py.map_or_else(
                            || format!("{}  {i}  {f}", key.to_ascii_uppercase()),
                            str::to_owned,
                        ));
                    }
                });
            }
        });
}

fn save_file(name: &str, content: &str) -> String {
    let Some(path) = rfd::FileDialog::new().set_file_name(name).save_file() else {
        return String::new();
    };
    match std::fs::write(&path, content) {
        Ok(()) => format!("已导出到 {}", path.display()),
        Err(e) => format!("导出失败，{e}"),
    }
}
fn print_sheet(table: &Layout, dark: bool) -> String {
    use std::fmt::Write;
    let (bg, fg, blue, green) = if dark {
        ("#192637", "#ffffff", "#92ceff", "#77e5c4")
    } else {
        ("#ffffff", "#223149", "#2259a9", "#00755c")
    };
    let mut svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="1180" height="455" font-family="Microsoft YaHei, sans-serif"><rect width="100%" height="100%" fill="{bg}"/><text x="32" y="46" font-size="26" fill="{fg}">开心输入法　{}</text><text x="920" y="46" font-size="20" fill="{blue}">声母</text><text x="1010" y="46" font-size="20" fill="{green}">韵母</text>"#,
        table.name
    );
    for (row, keys) in ROWS.iter().enumerate() {
        for (col, key) in keys.chars().enumerate() {
            let (i, f) = table.key_labels(key);
            let (x, y) = (30 + col * 108 + row * 32, 76 + row * 108);
            let _ = write!(
                svg,
                r#"<g transform="translate({x} {y})"><rect width="101" height="97" rx="8" stroke="{fg}" fill="none"/><text x="10" y="32" fill="{fg}" font-size="25">{}</text><text x="61" y="31" fill="{blue}" font-size="20">{i}</text><text x="50" y="75" text-anchor="middle" fill="{green}" font-size="18">{f}</text></g>"#,
                key.to_ascii_uppercase()
            );
        }
    }
    let zeros = [
        "a", "ai", "an", "ang", "ao", "e", "ei", "en", "eng", "er", "o", "ou",
    ]
    .into_iter()
    .filter_map(|py| {
        table
            .encode(py)
            .map(|key| format!("{py}  {}", key.to_ascii_uppercase()))
    })
    .collect::<Vec<_>>()
    .join("　");
    let _ = write!(
        svg,
        r#"<text x="32" y="431" font-size="18" fill="{fg}">零声母　{zeros}</text>"#
    );
    svg.push_str("</svg>");
    svg
}
