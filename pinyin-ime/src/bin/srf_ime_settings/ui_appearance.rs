use super::*;

fn candidate_text_contrast(a: Color32, b: Color32) -> f32 {
    let luminance = |color: Color32| {
        let linear = |v: u8| {
            let s = v as f32 / 255.0;
            if s <= 0.04045 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(color.r()) + 0.7152 * linear(color.g()) + 0.0722 * linear(color.b())
    };
    let x = luminance(a);
    let y = luminance(b);
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

fn readable_candidate_text(preferred: Color32, background: Color32) -> Color32 {
    if candidate_text_contrast(preferred, background) >= 4.5 {
        return preferred;
    }
    if candidate_text_contrast(Color32::WHITE, background)
        >= candidate_text_contrast(Color32::BLACK, background)
    {
        Color32::WHITE
    } else {
        Color32::BLACK
    }
}

fn readable_preview(mut colors: CandidatePreviewColors) -> CandidatePreviewColors {
    colors.text = readable_candidate_text(colors.text, colors.window);
    colors.muted = readable_candidate_text(colors.muted, colors.window);
    colors.selected_text = readable_candidate_text(colors.selected_text, colors.selected);
    colors.selected_muted = readable_candidate_text(colors.selected_muted, colors.selected);
    colors.chip_text = readable_candidate_text(colors.chip_text, colors.chip);
    colors
}

fn candidate_preview_colors(
    ui: &egui::Ui,
    model: &SettingsModel,
    skins: &[SkinPreview],
) -> CandidatePreviewColors {
    let palette = fluent_palette(ui);
    let selected = selected_skin(model, skins);
    if selected.is_some() && model.theme != "high_contrast" {
        return preview_colors_for_skin(palette, selected);
    }
    if model.theme == "high_contrast" {
        return CandidatePreviewColors {
            window: Color32::BLACK,
            header: Color32::BLACK,
            border: Color32::WHITE,
            divider: Color32::WHITE,
            selected: Color32::from_rgb(255, 242, 0),
            selected_border: Color32::WHITE,
            text: Color32::WHITE,
            muted: Color32::from_gray(210),
            selected_text: Color32::BLACK,
            selected_muted: Color32::BLACK,
            chip: Color32::BLACK,
            chip_border: Color32::WHITE,
            chip_text: Color32::WHITE,
        };
    }
    let dark = match model.theme.as_str() {
        "dark" => true,
        "light" => false,
        _ => ui
            .ctx()
            .system_theme()
            .map_or(palette.dark_mode, |theme| theme == egui::Theme::Dark),
    };
    default_candidate_colors(dark)
}

pub(super) fn default_candidate_colors(dark: bool) -> CandidatePreviewColors {
    if dark {
        CandidatePreviewColors {
            window: Color32::from_rgb(34, 34, 41),
            header: Color32::from_rgb(43, 42, 52),
            border: Color32::from_rgb(72, 72, 82),
            divider: Color32::from_rgb(55, 55, 64),
            selected: Color32::from_rgb(110, 82, 214),
            selected_border: Color32::from_rgb(110, 82, 214),
            text: Color32::from_rgb(242, 242, 245),
            muted: Color32::from_rgb(168, 169, 182),
            selected_text: Color32::from_rgb(255, 255, 255),
            selected_muted: Color32::from_rgb(244, 241, 255),
            chip: Color32::from_rgb(65, 55, 102),
            chip_border: Color32::from_rgb(65, 55, 102),
            chip_text: Color32::from_rgb(182, 168, 255),
        }
    } else {
        CandidatePreviewColors {
            window: Color32::from_rgb(255, 255, 255),
            header: Color32::from_rgb(245, 244, 252),
            border: Color32::from_rgb(216, 217, 229),
            divider: Color32::from_rgb(230, 231, 237),
            selected: Color32::from_rgb(96, 70, 200),
            selected_border: Color32::from_rgb(96, 70, 200),
            text: Color32::from_rgb(32, 33, 42),
            muted: Color32::from_rgb(104, 107, 120),
            selected_text: Color32::from_rgb(255, 255, 255),
            selected_muted: Color32::from_rgb(244, 241, 255),
            chip: Color32::from_rgb(234, 229, 255),
            chip_border: Color32::from_rgb(234, 229, 255),
            chip_text: Color32::from_rgb(85, 56, 188),
        }
    }
}

fn with_preview_opacity(color: Color32, opacity: usize) -> Color32 {
    Color32::from_rgba_unmultiplied(
        color.r(),
        color.g(),
        color.b(),
        ((color.a() as f32) * (opacity.clamp(10, 100) as f32 / 100.0)).round() as u8,
    )
}

#[derive(Clone, Copy, Debug)]
struct CandidatePreviewLayoutSpec {
    outer_pad_x: f32,
    outer_pad_y: f32,
    header_pad_y: f32,
    header_gap: f32,
    item_gap: f32,
    item_pad_x: f32,
    item_pad_y: f32,
    label_width: f32,
    label_gap: f32,
    comment_gap: f32,
    min_width: f32,
    preferred_width: f32,
    max_width: f32,
}

#[derive(Clone, Copy, Debug)]
struct CandidatePreviewMetrics {
    height: f32,
    outer_pad_y: f32,
    header_height: f32,
    header_gap: f32,
    item_gap: f32,
    item_height: f32,
    count: usize,
    has_comment: bool,
}

fn candidate_preview_layout_spec(
    model: &SettingsModel,
    skins: &[SkinPreview],
) -> CandidatePreviewLayoutSpec {
    let layout = if model.candidate_horizontal {
        model.candidate_horizontal_layout_variant.as_str()
    } else {
        model.candidate_vertical_layout_variant.as_str()
    };
    let mut spec = match (layout, model.candidate_horizontal) {
        ("compact", true) => CandidatePreviewLayoutSpec {
            outer_pad_x: 7.0,
            outer_pad_y: 5.0,
            header_pad_y: 5.0,
            header_gap: 3.0,
            item_gap: 1.0,
            item_pad_x: 5.0,
            item_pad_y: 4.0,
            label_width: 22.0,
            label_gap: 5.0,
            comment_gap: 2.0,
            min_width: 180.0,
            preferred_width: 270.0,
            max_width: 460.0,
        },
        ("compact", false) => CandidatePreviewLayoutSpec {
            outer_pad_x: 10.0,
            outer_pad_y: 7.0,
            header_pad_y: 6.0,
            header_gap: 5.0,
            item_gap: 3.0,
            item_pad_x: 9.0,
            item_pad_y: 6.0,
            label_width: 28.0,
            label_gap: 8.0,
            comment_gap: 4.0,
            min_width: 230.0,
            preferred_width: 350.0,
            max_width: 580.0,
        },
        ("card", _) => CandidatePreviewLayoutSpec {
            outer_pad_x: 10.0,
            outer_pad_y: 8.0,
            header_pad_y: 8.0,
            header_gap: 6.0,
            item_gap: 3.0,
            item_pad_x: 8.0,
            item_pad_y: 6.0,
            label_width: 28.0,
            label_gap: 8.0,
            comment_gap: 3.0,
            min_width: 240.0,
            preferred_width: 360.0,
            max_width: 600.0,
        },
        _ => CandidatePreviewLayoutSpec {
            outer_pad_x: 8.0,
            outer_pad_y: 6.0,
            header_pad_y: 5.0,
            header_gap: 4.0,
            item_gap: 2.0,
            item_pad_x: 8.0,
            item_pad_y: 5.0,
            label_width: 26.0,
            label_gap: 6.0,
            comment_gap: 3.0,
            min_width: 220.0,
            preferred_width: 330.0,
            max_width: 560.0,
        },
    };

    if let Some(skin) = selected_skin(model, skins) {
        spec.outer_pad_x = skin.outer_pad_x.unwrap_or(spec.outer_pad_x);
        spec.item_pad_x = skin.item_pad_x.unwrap_or(spec.item_pad_x);
        spec.label_gap = skin.label_gap.unwrap_or(spec.label_gap);
        if let Some(value) = skin.outer_pad_y {
            spec.outer_pad_y = value;
        }
        if let Some(value) = skin.header_pad_y {
            spec.header_pad_y = value;
        }
        if let Some(value) = skin.header_gap {
            spec.header_gap = value;
        }
        if let Some(value) = skin.item_gap {
            spec.item_gap = value;
        }
        if let Some(value) = skin.item_pad_y {
            spec.item_pad_y = value;
        }
        if let Some(value) = skin.label_width {
            spec.label_width = value;
        }
        if let Some(value) = skin.comment_gap {
            spec.comment_gap = value;
        }
    }

    match model.candidate_density.as_str() {
        "compact" => {
            spec.outer_pad_x = (spec.outer_pad_x - 4.0).max(3.0);
            spec.outer_pad_y = (spec.outer_pad_y - 3.0).max(2.0);
            spec.header_pad_y = (spec.header_pad_y - 2.0).max(2.0);
            spec.header_gap = (spec.header_gap - 2.0).max(1.0);
            spec.item_gap = (spec.item_gap - 2.0).max(0.0);
            spec.item_pad_x = (spec.item_pad_x - 4.0).max(2.0);
            spec.item_pad_y = (spec.item_pad_y - 2.0).max(1.0);
            spec.label_width = (spec.label_width - 4.0).max(17.0);
            spec.label_gap = (spec.label_gap - 2.0).max(2.0);
            spec.comment_gap = (spec.comment_gap - 2.0).max(1.0);
            spec.preferred_width = (spec.preferred_width - 40.0).max(spec.min_width);
            spec.max_width = (spec.max_width - 64.0).max(spec.preferred_width);
        }
        "comfortable" => {
            spec.outer_pad_x += 4.0;
            spec.outer_pad_y += 3.0;
            spec.header_pad_y += 2.0;
            spec.header_gap += 2.0;
            spec.item_gap += 3.0;
            spec.item_pad_x += 4.0;
            spec.item_pad_y += 3.0;
            spec.label_width += 4.0;
            spec.label_gap += 2.0;
            spec.comment_gap += 2.0;
            spec.preferred_width += 30.0;
            spec.max_width += 48.0;
        }
        _ => {}
    }
    spec.preferred_width = spec.preferred_width.max(spec.min_width);
    spec.max_width = spec.max_width.max(spec.preferred_width);
    spec
}

fn candidate_preview_metrics(
    model: &SettingsModel,
    skins: &[SkinPreview],
) -> CandidatePreviewMetrics {
    let spec = candidate_preview_layout_spec(model, skins);
    let horizontal = model.candidate_horizontal;
    let skin_loaded = selected_skin(model, skins).is_some();
    let horizontal_compact_delta = if horizontal {
        (if model.candidate_horizontal_compact {
            2.0
        } else {
            0.0
        }) + if skin_loaded { 1.0 } else { 0.0 }
    } else {
        0.0
    };
    let outer_pad_y = if horizontal {
        (spec.outer_pad_y - horizontal_compact_delta).max(0.0)
    } else {
        spec.outer_pad_y
    };
    let item_pad_y = if horizontal {
        (spec.item_pad_y - horizontal_compact_delta).max(0.0)
    } else {
        spec.item_pad_y
    };
    let has_comment =
        model.show_candidate_source || model.show_candidate_reading || model.show_candidate_score;
    let body_line_height = (model.candidate_font_size as f32 * 1.25).max(18.0);
    let meta_font_size = model.candidate_font_size.saturating_sub(2).max(9) as f32;
    let meta_line_height = (meta_font_size * 1.25).max(12.0);
    let content_height = item_pad_y * 2.0
        + body_line_height
        + if has_comment {
            spec.comment_gap + meta_line_height
        } else {
            0.0
        };
    let row_floor = match model.candidate_density.as_str() {
        "compact" => 25.0,
        "comfortable" => 34.0,
        _ => 30.0,
    };
    let item_height = if horizontal {
        content_height.max(row_floor + if has_comment { 12.0 } else { 0.0 })
    } else {
        content_height
            .max(item_pad_y * 2.0 + 22.0_f32.max(spec.label_width))
            .max(row_floor)
    };
    let count = if horizontal {
        model.candidate_horizontal_count.clamp(3, 9)
    } else {
        model.candidate_page_size.clamp(3, 10)
    };
    let header_height = if model.inline_preedit
        && (horizontal || (count == 10 && !model.show_mode_in_candidate_header))
    {
        0.0
    } else {
        ((model.candidate_font_size + 1) as f32 * 1.25 + spec.header_pad_y * 2.0).max(
            if model.candidate_density == "compact" {
                26.0
            } else {
                30.0
            },
        )
    };
    let header_gap = if header_height == 0.0 {
        0.0
    } else {
        spec.header_gap
    };
    let rows_height = if horizontal {
        item_height
    } else {
        item_height * count as f32 + spec.item_gap * count.saturating_sub(1) as f32
    };
    CandidatePreviewMetrics {
        height: outer_pad_y * 2.0 + header_height + header_gap + rows_height,
        outer_pad_y,
        header_height,
        header_gap,
        item_gap: spec.item_gap,
        item_height,
        count,
        has_comment,
    }
}

const PREVIEW_SCENES: [(&str, &str, [&str; 10]); 3] = [
    (
        "去看看更大的",
        "shi'jie",
        [
            "世界", "时节", "视界", "使节", "十届", "师姐", "石阶", "释解", "诗界", "拾阶",
        ],
    ),
    (
        "想问问",
        "nsmshhl",
        [
            "你什么时候回来",
            "你什么时候",
            "什么时候",
            "你们",
            "回来",
            "你是",
            "那么",
            "难受",
            "女士",
            "男生",
        ],
    ),
    (
        "请查收",
        "hui'yi",
        [
            "会议", "回忆", "汇亿", "会意", "回译", "汇议", "会医", "惠宜", "辉熠", "慧怡",
        ],
    ),
];

pub(super) fn preview_scene(ctx: &egui::Context) -> usize {
    ctx.data(|d| d.get_temp::<usize>(egui::Id::new("ime_preview_scene")))
        .unwrap_or(0)
        .min(PREVIEW_SCENES.len() - 1)
}

fn candidate_live_preview(ui: &mut egui::Ui, model: &SettingsModel, skins: &[SkinPreview]) {
    let palette = fluent_palette(ui);
    let scale_id = ui.make_persistent_id("candidate_preview_display_scale");
    let mut display_scale = ui.data_mut(|d| d.get_temp::<u32>(scale_id)).unwrap_or(100);
    let mut scenario = preview_scene(ui.ctx());
    egui::Frame::none()
        .fill(palette.surface_alt)
        .stroke(Stroke::new(1.0_f32, palette.border_subtle))
        .rounding(palette.card_radius)
        .inner_margin(egui::Margin::symmetric(14.0, 10.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width().max(1.0));
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("输入预览").size(13.0).color(palette.muted));
                for (idx, title) in ["日常", "长句", "办公"].into_iter().enumerate() {
                    if ui.selectable_label(scenario == idx, title).clicked() {
                        scenario = idx;
                    }
                }
                ui.ctx()
                    .data_mut(|d| d.insert_temp(egui::Id::new("ime_preview_scene"), scenario));
                ComboBox::from_id_salt("ime_preview_dpi")
                    .width(86.0)
                    .selected_text(format!("{}%", display_scale))
                    .show_settings(ui, |ui| {
                        for percent in [100, 125, 150, 200] {
                            ui.selectable_value(&mut display_scale, percent, format!("{percent}%"));
                        }
                    });
            });
            ui.data_mut(|data| data.insert_temp(scale_id, display_scale));
            ui.add_space(6.0);
            let (sentence, reading, _) = PREVIEW_SCENES[scenario];
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(sentence).size(18.0).color(palette.text));
                if model.inline_preedit {
                    let r = ui
                        .label(RichText::new(reading).size(18.0).color(palette.text))
                        .rect;
                    ui.painter().hline(
                        r.x_range(),
                        r.bottom(),
                        Stroke::new(1.5_f32, palette.accent),
                    );
                    ui.painter().vline(
                        r.right() + 1.0,
                        r.y_range(),
                        Stroke::new(1.5_f32, palette.accent),
                    );
                }
            });
            ui.add_space(7.0);
            egui::ScrollArea::both()
                .id_salt((
                    "candidate_preview_canvas",
                    model.candidate_horizontal,
                    display_scale,
                    scenario,
                ))
                .max_height(if model.candidate_horizontal {
                    160.0
                } else {
                    264.0
                })
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.add_space(2.0);
                    candidate_live_preview_contents(ui, model, skins, display_scale as f32 / 100.0);
                    ui.add_space(8.0);
                });
            let skin_name = selected_skin(model, skins)
                .map(|skin| localized_skin_name(&skin.key, &skin.display_name))
                .unwrap_or(if model.candidate_skin_file.trim().is_empty() {
                    "跟随主题"
                } else {
                    "未找到皮肤，使用主题颜色"
                });
            ui.label(
                RichText::new(format!(
                    "{}  ·  {}  ·  {} 磅  ·  {}%",
                    skin_name,
                    model.candidate_font_file,
                    model.candidate_font_size,
                    model.candidate_opacity
                ))
                .size(12.0)
                .color(palette.muted),
            );
        });
    ui.add_space(8.0);
}

fn candidate_live_preview_contents(
    ui: &mut egui::Ui,
    model: &SettingsModel,
    skins: &[SkinPreview],
    display_scale: f32,
) {
    let colors = readable_preview(candidate_preview_colors(ui, model, skins));
    let horizontal = model.candidate_horizontal;
    let mut metrics = candidate_preview_metrics(model, skins);
    let mut spec = candidate_preview_layout_spec(model, skins);
    let body_size = model.candidate_font_size as f32;
    // egui uses logical pixels. Scale the label AND the detail line once per visible row.
    let visible_rows = if horizontal { 1 } else { metrics.count };
    let detail_size = if metrics.has_comment {
        (body_size - 3.).max(9.)
    } else {
        0.
    };
    let extra_text_height = (body_size + detail_size) * display_scale * 1.25 / 3.;
    metrics.height = metrics.height * display_scale + extra_text_height * visible_rows as f32;
    metrics.item_height = metrics.item_height * display_scale + extra_text_height;
    metrics.outer_pad_y *= display_scale;
    metrics.header_height *= display_scale;
    metrics.header_gap *= display_scale;
    metrics.item_gap *= display_scale;
    for value in [
        &mut spec.outer_pad_x,
        &mut spec.outer_pad_y,
        &mut spec.header_pad_y,
        &mut spec.header_gap,
        &mut spec.item_gap,
        &mut spec.item_pad_x,
        &mut spec.item_pad_y,
        &mut spec.label_width,
        &mut spec.label_gap,
        &mut spec.comment_gap,
        &mut spec.min_width,
        &mut spec.preferred_width,
        &mut spec.max_width,
    ] {
        *value *= display_scale;
    }
    let (_, reading, words) = PREVIEW_SCENES[preview_scene(ui.ctx())];
    let mut details = Vec::new();
    if model.show_candidate_reading {
        details.push(reading);
    }
    if model.show_candidate_source {
        details.push("系统词");
    }
    if model.show_candidate_score {
        details.push("0.982");
    }
    let comment = details.join(" · ");
    let candidates: [(&str, &str); 10] =
        std::array::from_fn(|i| (words[i], if i == 0 { comment.as_str() } else { "" }));
    let font_size = (body_size * 4.0 / 3.0 * display_scale).clamp(12.0, 76.0);
    let meta_font_size = ((body_size - 3.0).max(9.0) * 4.0 / 3.0 * display_scale).clamp(9.0, 72.0);
    let preview_font = |size| {
        FontId::new(
            size,
            egui::FontFamily::Name(fonts::CANDIDATE_PREVIEW_FONT_FAMILY.into()),
        )
    };
    let count = metrics.count.min(candidates.len());
    let compact_delta = if horizontal {
        (if model.candidate_horizontal_compact {
            2.0
        } else {
            0.0
        }) + if selected_skin(model, skins).is_some() {
            1.0
        } else {
            0.0
        }
    } else {
        0.0
    };
    let strip_base_gap = if model.candidate_horizontal_layout_variant == "card" {
        8.0
    } else if model.candidate_density == "compact" {
        2.0
    } else {
        6.0
    };
    let compact_delta = compact_delta * display_scale;
    let horizontal_gap = strip_base_gap * display_scale + (spec.item_gap - compact_delta).max(0.0);
    let label_leading = (spec.item_pad_x - compact_delta).max(0.0)
        + spec.label_gap
        + if horizontal {
            (meta_font_size * 0.6).max(10.0 * display_scale)
        } else {
            spec.label_width
        };
    let horizontal_card_widths = if horizontal {
        candidates
            .iter()
            .take(count)
            .enumerate()
            .map(|(idx, (candidate, meta))| {
                let body_width = ui
                    .painter()
                    .layout_no_wrap(
                        (*candidate).to_string(),
                        preview_font(font_size),
                        colors.text,
                    )
                    .size()
                    .x;
                let meta_width = if idx == 0 && metrics.has_comment {
                    ui.painter()
                        .layout_no_wrap(
                            (*meta).to_string(),
                            preview_font(meta_font_size),
                            colors.muted,
                        )
                        .size()
                        .x
                } else {
                    0.0
                };
                (label_leading
                    + body_width.max(meta_width)
                    + (spec.item_pad_x - compact_delta).max(0.0)
                    + 4.0 * display_scale)
                    .max(36.0 * display_scale)
            })
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let vertical_content_width = if horizontal {
        0.0
    } else {
        candidates
            .iter()
            .take(count)
            .map(|(candidate, meta)| {
                let body_width = ui
                    .painter()
                    .layout_no_wrap(
                        (*candidate).to_string(),
                        preview_font(font_size),
                        colors.text,
                    )
                    .size()
                    .x;
                let meta_width = if metrics.has_comment {
                    ui.painter()
                        .layout_no_wrap(
                            (*meta).to_string(),
                            preview_font(meta_font_size),
                            colors.muted,
                        )
                        .size()
                        .x
                } else {
                    0.0
                };
                body_width.max(meta_width)
            })
            .fold(0.0_f32, f32::max)
            + spec.outer_pad_x * 2.0
            + spec.label_width
            + spec.label_gap
            + spec.item_pad_x * 2.0
            + 20.0 * display_scale
    };
    let pages = candidates.len().div_ceil(count);
    let nav_width = if pages > 1 { 70.0 * display_scale } else { 0.0 };
    let natural_width = if horizontal {
        nav_width
            + (spec.outer_pad_x - compact_delta).max(0.0) * 2.0
            + horizontal_card_widths.iter().sum::<f32>()
            + horizontal_gap * count.saturating_sub(1) as f32
    } else {
        spec.preferred_width.max(vertical_content_width)
    };
    // The live preview used to fill a 720-point rectangle and divide it evenly
    // between candidates. Real horizontal windows size cards from their text,
    // so the preview appeared stretched and unlike the C++ candidate window.
    let width = natural_width.max(spec.min_width);
    let height = metrics.height;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let apply_opacity = |color| with_preview_opacity(color, model.candidate_opacity);
    let painter = ui.painter_at(rect);
    let skin = selected_skin(model, skins);
    let radius = if model.candidate_corner_radius == 0 {
        skin.and_then(|s| s.corner_radius).unwrap_or(10.0)
    } else {
        model.candidate_corner_radius as f32
    } * display_scale;
    if model.theme != "high_contrast"
        && model.candidate_shadow
        && skin.is_none_or(|s| s.shadow_enabled)
    {
        let shadow = egui::epaint::Shadow {
            offset: egui::vec2(0.0, 2.0),
            blur: 8.0,
            spread: 0.0,
            color: fluent_palette(ui).shadow_color,
        };
        ui.painter().add(shadow.as_shape(rect, radius));
    }
    let window = apply_opacity(colors.window);
    painter.rect(
        rect,
        radius,
        window,
        Stroke::new(1.0_f32, apply_opacity(colors.border)),
    );

    let content = rect.shrink2(egui::vec2(
        (spec.outer_pad_x - compact_delta).max(0.0),
        metrics.outer_pad_y,
    ));
    let body_top = if metrics.header_height == 0.0 {
        content.top()
    } else {
        let header = egui::Rect::from_min_size(
            content.min,
            egui::vec2(content.width(), metrics.header_height),
        );
        painter.rect(
            header,
            6.0,
            apply_opacity(colors.header),
            Stroke::new(1.0_f32, apply_opacity(colors.divider)),
        );
        painter.text(
            egui::pos2(header.left() + 4.0, header.center().y),
            egui::Align2::LEFT_CENTER,
            if model.inline_preedit { "" } else { reading },
            preview_font(SETTINGS_FONT_SMALL * display_scale),
            apply_opacity(readable_candidate_text(colors.muted, colors.header)),
        );
        if model.show_mode_in_candidate_header {
            let chip = egui::Rect::from_min_size(
                egui::pos2(
                    header.right()
                        - 40.0 * display_scale
                        - if horizontal { 0.0 } else { nav_width },
                    header.center().y - 11.0 * display_scale,
                ),
                egui::vec2(36.0, 22.0) * display_scale,
            );
            painter.rect(
                chip,
                6.0,
                apply_opacity(colors.chip),
                Stroke::new(1.0_f32, apply_opacity(colors.chip_border)),
            );
            painter.text(
                chip.center(),
                egui::Align2::CENTER_CENTER,
                "中文",
                FontId::proportional(SETTINGS_MIN_HINT_FONT.max(11.0) * display_scale),
                apply_opacity(colors.chip_text),
            );
        }
        header.bottom() + metrics.header_gap
    };

    let body =
        egui::Rect::from_min_max(egui::pos2(content.left(), body_top), content.right_bottom());

    if pages > 1 {
        let cy = if horizontal {
            body.center().y
        } else {
            content.top() + metrics.header_height * 0.5
        };
        let center = egui::pos2(content.right() - nav_width * 0.5, cy);
        let fg = apply_opacity(colors.muted);
        painter.text(
            center,
            egui::Align2::CENTER_CENTER,
            format!("1/{pages}"),
            preview_font(13.0 * display_scale),
            fg,
        );
        for dir in [-1.0, 1.0] {
            let at = center + egui::vec2(dir * 24.0 * display_scale, 0.0);
            let tip = at + egui::vec2(dir * 1.8 * display_scale, 0.0);
            let stroke = Stroke::new(
                1.5_f32 * display_scale,
                if dir < 0.0 {
                    fg.gamma_multiply(0.4)
                } else {
                    fg
                },
            );
            for dy in [-3.6, 3.6] {
                painter.line_segment(
                    [tip, at + egui::vec2(-dir * 1.8, dy) * display_scale],
                    stroke,
                );
            }
        }
    }

    let paint_row = |painter: &egui::Painter,
                     idx: usize,
                     candidate: &str,
                     meta: &str,
                     row: egui::Rect,
                     selected: bool| {
        let painter = &painter.with_clip_rect(row.intersect(painter.clip_rect()));
        let fill = if selected {
            apply_opacity(colors.selected)
        } else {
            apply_opacity(colors.window)
        };
        let stroke = Stroke::NONE;
        painter.rect(
            row,
            skin.and_then(|s| s.row_corner_radius).unwrap_or(6.0) * display_scale,
            fill,
            stroke,
        );
        if selected {
            paint_preview_indicator(
                painter,
                row,
                selected_skin(model, skins),
                horizontal,
                apply_opacity(colors.selected_border),
                display_scale,
            );
        }
        painter.text(
            egui::pos2(
                row.left() + (spec.item_pad_x - compact_delta).max(0.0),
                row.center().y,
            ),
            egui::Align2::LEFT_CENTER,
            format!("{}", (idx + 1) % 10),
            preview_font(meta_font_size),
            apply_opacity(if selected {
                colors.selected_muted
            } else {
                colors.muted
            }),
        );
        let text_left = row.left() + label_leading;
        painter.text(
            egui::pos2(
                text_left,
                if metrics.has_comment && selected {
                    row.top() + 3.0 * display_scale
                } else {
                    row.center().y
                },
            ),
            if metrics.has_comment && selected {
                egui::Align2::LEFT_TOP
            } else {
                egui::Align2::LEFT_CENTER
            },
            candidate,
            preview_font(font_size),
            if selected {
                apply_opacity(colors.selected_text)
            } else {
                apply_opacity(colors.text)
            },
        );
        if metrics.has_comment && selected {
            painter.text(
                egui::pos2(
                    row.left() + label_leading,
                    row.bottom() - 6.0 * display_scale,
                ),
                egui::Align2::LEFT_BOTTOM,
                meta,
                preview_font(meta_font_size),
                if selected {
                    apply_opacity(colors.selected_muted)
                } else {
                    apply_opacity(colors.muted)
                },
            );
        }
    };

    if horizontal {
        let gap = horizontal_gap;
        let mut x = body.left();
        for (idx, (candidate, meta)) in candidates.iter().take(count).enumerate() {
            let card = egui::Rect::from_min_size(
                egui::pos2(x, body.top()),
                egui::vec2(horizontal_card_widths[idx], body.height()),
            );
            let selected = idx == 0;
            paint_row(&painter, idx, candidate, meta, card, selected);
            x = card.right() + gap;
        }
    } else {
        let gap = metrics.item_gap;
        let row_height = metrics.item_height;
        for (idx, (candidate, meta)) in candidates.iter().take(count).enumerate() {
            let row = egui::Rect::from_min_size(
                egui::pos2(body.left(), body.top() + idx as f32 * (row_height + gap)),
                egui::vec2(body.width(), row_height),
            );
            let selected = idx == 0;
            paint_row(&painter, idx, candidate, meta, row, selected);
        }
    }
}

fn paint_preview_indicator(
    painter: &egui::Painter,
    row: egui::Rect,
    skin: Option<&SkinPreview>,
    horizontal: bool,
    color: Color32,
    scale: f32,
) {
    let indicator = skin.map_or("", |skin| skin.selected_indicator.as_str());
    match indicator {
        "none" => return,
        "outline" => {
            painter.rect_stroke(row.shrink(scale * 0.5), 0.0, Stroke::new(scale, color));
            return;
        }
        _ => {}
    }
    let bottom_bar = indicator == "bottom_bar" || (indicator.is_empty() && horizontal);
    let mark = if bottom_bar {
        egui::Rect::from_center_size(
            egui::pos2(row.center().x, row.bottom() - 2.0 * scale),
            egui::vec2(row.width() * 0.44, 2.0 * scale),
        )
    } else {
        egui::Rect::from_center_size(
            egui::pos2(row.left() + 4.0 * scale, row.center().y),
            egui::vec2(2.0 * scale, row.height() * 0.54),
        )
    };
    painter.rect_filled(mark, scale, color);
}

fn skin_preview_card(
    ui: &mut egui::Ui,
    skin: Option<&SkinPreview>,
    colors: CandidatePreviewColors,
    width: f32,
    selected: bool,
) -> egui::Response {
    let colors = readable_preview(colors);
    let palette = fluent_palette(ui);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 104.0), egui::Sense::click());
    let outer_stroke = if selected || response.hovered() || response.has_focus() {
        Stroke::new(1.5_f32, palette.accent)
    } else {
        Stroke::new(1.0_f32, palette.border_subtle)
    };
    ui.painter()
        .rect(rect, palette.card_radius, palette.surface_alt, outer_stroke);
    let preview = egui::Rect::from_min_max(
        rect.min + egui::vec2(5.0, 5.0),
        egui::pos2(rect.right() - 5.0, rect.bottom() - 35.0),
    );
    ui.painter().rect(
        preview,
        palette.control_radius,
        colors.window,
        Stroke::new(1.0_f32, colors.border),
    );
    let preview_items = ["开心", "开新", "开信"];
    let gap = 3.0;
    let row_height = (preview.height() - 10.0 - gap * 2.0) / 3.0;
    for (idx, candidate) in preview_items.iter().enumerate() {
        let row = egui::Rect::from_min_size(
            preview.min + egui::vec2(5.0, 5.0 + idx as f32 * (row_height + gap)),
            egui::vec2(preview.width() - 10.0, row_height),
        );
        let selected = idx == 0;
        let painter = ui.painter().with_clip_rect(row.intersect(ui.clip_rect()));
        painter.rect(
            row,
            3.0,
            if selected {
                colors.selected
            } else {
                colors.window
            },
            Stroke::NONE,
        );
        let text_color = if selected {
            paint_preview_indicator(&painter, row, skin, false, colors.selected_border, 0.85);
            colors.selected_text
        } else {
            colors.text
        };
        let muted = if selected {
            colors.selected_muted
        } else {
            colors.muted
        };
        painter.text(
            egui::pos2(row.left() + 9.0, row.center().y),
            egui::Align2::LEFT_CENTER,
            format!("{}", idx + 1),
            FontId::proportional(10.0),
            muted,
        );
        let word = painter.layout_no_wrap(
            candidate.to_string(),
            FontId::proportional(12.0),
            text_color,
        );
        let origin = egui::pos2(row.left() + 24.0, row.center().y - word.size().y * 0.5);
        if selected {
            // Synthesize a heavier face at thumbnail scale with the same CJK fallback glyphs.
            painter.galley(origin + egui::vec2(0.5, 0.0), word.clone(), text_color);
        }
        painter.galley(origin, word, text_color);
    }
    let title = skin.map_or("跟随系统推荐", |skin| {
        localized_skin_name(&skin.key, &skin.display_name)
    });
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            ui.is_enabled(),
            selected,
            title,
        )
    });
    ui.painter_at(rect.shrink(3.0)).text(
        egui::pos2(rect.left() + 9.0, rect.bottom() - 17.0),
        egui::Align2::LEFT_CENTER,
        title,
        FontId::proportional(SETTINGS_FONT_SMALL.max(SETTINGS_MIN_HINT_FONT)),
        if selected {
            palette.accent
        } else {
            palette.text
        },
    );
    if selected {
        controls::selection_badge(ui.painter(), rect, palette);
    }
    response.on_hover_text(skin.map_or_else(
        || "根据系统明暗模式选择推荐外观".to_string(),
        |skin| format!("{} · {}", skin.display_name, skin.key),
    ))
}

fn localized_skin_name<'a>(key: &str, fallback: &'a str) -> &'a str {
    match key {
        "raycast-light" => "极简紫白",
        "raycast" => "石墨夜色",
        "light" => "日常浅色",
        "dark" => "夜间深色",
        "mint-glass" => "薄荷玻璃",
        "high-visibility" => "高可见度",
        "retro-terminal" => "复古终端",
        "sea-salt" => "海盐",
        "sunlit-amber" => "日光琥珀",
        "paper-latte" => "纸张拿铁",
        "moon-ink" => "月墨",
        "nordic-frost" => "北境霜色",
        "forest-ink" => "森林墨色",
        "ink-violet" => "墨紫",
        "neon-night" => "霓虹夜色",
        "rose-gold" => "玫瑰金",
        "cherry-pop" => "樱桃汽水",
        "copper-night" => "铜夜",
        "silver-cloud" => "银云",
        "midnight-tide" => "午夜潮汐",
        _ => fallback,
    }
}

fn skin_is_dark(skin: &SkinPreview) -> bool {
    let color = parse_skin_color(&skin.window_bg, Color32::WHITE);
    let luminance =
        0.2126 * color.r() as f32 + 0.7152 * color.g() as f32 + 0.0722 * color.b() as f32;
    luminance < 128.0
}

fn skin_card_grid_rows(
    ui: &mut egui::Ui,
    model: &mut SettingsModel,
    skins: &[&SkinPreview],
    grid_id: &str,
    include_default: bool,
) {
    let palette = fluent_palette(ui);
    let available = ui.available_width();
    let card_count = skins.len() + usize::from(include_default);
    let columns =
        (((available + 8.0) / 126.0).floor().clamp(1.0, 4.0) as usize).min(card_count.max(1));
    let card_width =
        ((available - 8.0 * columns.saturating_sub(1) as f32) / columns as f32).clamp(1.0, 210.0);
    let dark = ui
        .ctx()
        .system_theme()
        .map_or(palette.dark_mode, |theme| theme == egui::Theme::Dark);
    let default_colors = default_candidate_colors(match model.theme.as_str() {
        "light" => false,
        "dark" => true,
        _ => dark,
    });
    egui::Grid::new(grid_id)
        .num_columns(columns)
        .spacing([8.0, 8.0])
        .show(ui, |ui| {
            let mut index = 0usize;
            if include_default {
                if skin_preview_card(
                    ui,
                    None,
                    default_colors,
                    card_width,
                    model.candidate_skin_file.trim().is_empty(),
                )
                .clicked()
                {
                    model.candidate_skin_file.clear();
                }
                index += 1;
                if index.is_multiple_of(columns) {
                    ui.end_row();
                }
            }
            for skin in skins {
                let colors = preview_colors_for_skin(palette, Some(skin));
                if skin_preview_card(
                    ui,
                    Some(skin),
                    colors,
                    card_width,
                    skin_key_from_config(&model.candidate_skin_file)
                        .is_some_and(|key| key.eq_ignore_ascii_case(&skin.key)),
                )
                .clicked()
                {
                    model.candidate_skin_file.clone_from(&skin.key);
                }
                index += 1;
                if index.is_multiple_of(columns) {
                    ui.end_row();
                }
            }
            if !index.is_multiple_of(columns) {
                ui.end_row();
            }
        });
}

fn skin_card_grid(ui: &mut egui::Ui, model: &mut SettingsModel, skins: &[SkinPreview]) {
    let featured: Vec<_> = [
        "raycast-light",
        "raycast",
        "light",
        "dark",
        "high-visibility",
    ]
    .iter()
    .filter_map(|key| skins.iter().find(|skin| skin.key == *key))
    .collect();
    skin_card_grid_rows(ui, model, &featured, "featured_candidate_skins", false);
    let current = selected_skin(model, skins);
    let show_current =
        current.is_some_and(|skin| !featured.iter().any(|item| item.key == skin.key));
    controls::collapsing(
        ui,
        "more_candidate_skins",
        "更多候选皮肤",
        show_current,
        None,
        |ui| all_skin_cards(ui, model, skins),
    );
}

fn all_skin_cards(ui: &mut egui::Ui, model: &mut SettingsModel, skins: &[SkinPreview]) {
    let filter_id = egui::Id::new("candidate_skin_filter");
    let mut filter = ui.memory(|memory| memory.data.get_temp::<u8>(filter_id).unwrap_or(0));
    let _ = sub_page_tabs(
        ui,
        &mut filter,
        &[(0, "全部"), (1, "浅色"), (2, "深色"), (3, "高对比度")],
    );
    ui.memory_mut(|memory| memory.data.insert_temp(filter_id, filter));
    ui.add_space(8.0);
    let visible: Vec<&SkinPreview> = skins
        .iter()
        .filter(|skin| match filter {
            1 => !skin_is_dark(skin) && skin.key != "high-visibility",
            2 => skin_is_dark(skin) && skin.key != "high-visibility",
            3 => skin.key == "high-visibility",
            _ => true,
        })
        .collect();
    skin_card_grid_rows(ui, model, &visible, "candidate_skin_cards", filter == 0);
}

fn ui_design_style_selector(ui: &mut egui::Ui) -> Option<pinyin_ime::ui_theme::UiDesignStyle> {
    use pinyin_ime::ui_theme::{active_design_style, UiDesignStyle, UiPalette};

    let current = active_design_style();
    let dark_mode = ui.visuals().dark_mode;
    let available = ui.available_width();
    let columns = ((available + 8.0) / 184.0).floor().clamp(1.0, 5.0) as usize;
    let card_width =
        ((available - 8.0 * columns.saturating_sub(1) as f32) / columns as f32).clamp(140.0, 230.0);
    let mut picked = None;

    egui::Grid::new("ui_design_style_cards")
        .num_columns(columns)
        .spacing([8.0, 8.0])
        .show(ui, |ui| {
            for (index, style) in UiDesignStyle::ALL.into_iter().enumerate() {
                let selected = style == current;
                let preview = UiPalette::for_style(style, dark_mode);
                let (rect, response) =
                    ui.allocate_exact_size(egui::vec2(card_width, 86.0), egui::Sense::click());
                if ui.is_rect_visible(rect) {
                    let painter = ui.painter();
                    let stroke = if selected {
                        Stroke::new(2.0_f32, preview.accent)
                    } else if response.hovered() {
                        Stroke::new(1.4_f32, preview.accent_hover)
                    } else {
                        Stroke::new(1.0_f32, preview.border)
                    };
                    painter.rect(
                        rect,
                        egui::Rounding::same(preview.card_radius),
                        preview.surface,
                        stroke,
                    );

                    // Top mini header strip showing app_bg + nav_bg + accent badge
                    let band = egui::Rect::from_min_max(
                        rect.min + egui::vec2(6.0, 6.0),
                        egui::pos2(rect.max.x - 6.0, rect.min.y + 30.0),
                    );
                    painter.rect_filled(band, preview.control_radius, preview.app_bg);
                    let nav_band = egui::Rect::from_min_max(
                        band.min,
                        egui::pos2(band.min.x + 36.0, band.max.y),
                    );
                    painter.rect_filled(nav_band, preview.control_radius, preview.nav_bg);
                    let pill = egui::Rect::from_min_size(
                        nav_band.min + egui::vec2(4.0, 7.0),
                        egui::vec2(28.0, 10.0),
                    );
                    painter.rect_filled(pill, preview.control_radius, preview.nav_selected);

                    // Mini style accent mark on right side of band matching the card's own geometry
                    let chip = egui::Rect::from_min_size(
                        egui::pos2(band.max.x - 44.0, band.min.y + 5.0),
                        egui::vec2(38.0, 14.0),
                    );
                    painter.rect(
                        chip,
                        egui::Rounding::same(preview.control_radius),
                        preview.control_bg,
                        Stroke::new(preview.border_width, preview.border),
                    );
                    let mark_center = egui::pos2(chip.right() - 7.0, chip.center().y);
                    match style {
                        UiDesignStyle::MacosBento => {
                            painter.circle_filled(mark_center, 3.5, preview.accent);
                        }
                        UiDesignStyle::Win11Mica => {
                            let bar =
                                egui::Rect::from_center_size(mark_center, egui::vec2(3.0, 8.0));
                            painter.rect_filled(bar, 1.5, preview.accent);
                        }
                        _ => {
                            let sq =
                                egui::Rect::from_center_size(mark_center, egui::vec2(6.0, 6.0));
                            painter.rect_filled(sq, 1.2, preview.accent);
                        }
                    }

                    painter.text(
                        egui::pos2(rect.left() + 8.0, rect.min.y + 45.0),
                        egui::Align2::LEFT_CENTER,
                        style.short_label(),
                        FontId::proportional(13.5),
                        preview.text,
                    );
                    let tag = match style {
                        UiDesignStyle::TactileIndustrial => "阳极铝与工业橙",
                        UiDesignStyle::Win11Mica => "云母层叠 · 原生圆角",
                        UiDesignStyle::MacosBento => "便当盒网格 · 柔和圆润",
                        UiDesignStyle::LinearDark => "默认 · 日间与深紫",
                        UiDesignStyle::OrientalInk => "温润宣纸 · 朱砂方印",
                    };
                    painter.text(
                        egui::pos2(rect.left() + 8.0, rect.bottom() - 14.0),
                        egui::Align2::LEFT_CENTER,
                        tag,
                        FontId::proportional(11.5),
                        preview.muted,
                    );
                    if selected {
                        controls::selection_badge(painter, rect, preview);
                    }
                }
                if response.on_hover_text(style.subtitle()).clicked() && style != current {
                    picked = Some(style);
                }
                if (index + 1).is_multiple_of(columns) {
                    ui.end_row();
                }
            }
        });
    picked
}

pub(super) fn candidate_appearance_ui(
    ui: &mut egui::Ui,
    model: &mut SettingsModel,
    status: &mut String,
    skins: &[SkinPreview],
    chinese_fonts: &[String],
    _request_real_preview: &mut bool,
    page: AppearanceSettingsPage,
) -> Option<pinyin_ime::ui_theme::UiDesignStyle> {
    candidate_live_preview(ui, model, skins);
    let mut picked_style = None;
    match page {
        AppearanceSettingsPage::Layout => candidate_layout_controls(ui, model),
        AppearanceSettingsPage::Theme => {
            section_panel(ui, "候选窗皮肤", |ui| {
                if skins.is_empty() {
                    ui.weak("未找到皮肤文件，预览将使用主题配色。");
                }
                egui::ScrollArea::vertical()
                    .id_salt("skin_selection")
                    .max_height(284.)
                    .auto_shrink([false, true])
                    .show(ui, |ui| skin_card_grid(ui, model, skins));
            });
            let active_style = pinyin_ime::ui_theme::active_design_style();
            let effective_dark = ui.visuals().dark_mode;
            let matched_skin = active_style.matched_candidate_skin(effective_dark);
            let current_skin_key = skin_key_from_config(&model.candidate_skin_file);
            let is_custom_skin = current_skin_key
                .as_deref()
                .is_some_and(|key| !key.eq_ignore_ascii_case(matched_skin));

            section_panel(ui, "整套主题风格", |ui| {
                picked_style = ui_design_style_selector(ui);
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    let matched_name = localized_skin_name(matched_skin, matched_skin);
                    if is_custom_skin {
                        let custom_key = current_skin_key.as_deref().unwrap_or("");
                        let custom_name = localized_skin_name(custom_key, custom_key);
                        status_badge(
                            ui,
                            StatusTone::Info,
                            &format!("候选窗已单独指定：{custom_name}"),
                        );
                        if outline_button(ui, "恢复跟随当前主题").clicked() {
                            model.candidate_skin_file = matched_skin.to_string();
                            *status =
                                format!("候选窗已恢复匹配当前主题（{matched_name}）；保存后生效。");
                        }
                    } else {
                        status_badge(
                            ui,
                            StatusTone::Success,
                            &format!("设置页、工具窗与候选栏已统一（配套皮肤：{matched_name}）"),
                        );
                    }
                });
            });
            candidate_theme_controls(ui, model, chinese_fonts);
        }
        AppearanceSettingsPage::Advanced => candidate_information_controls(ui, model),
    }
    section_panel(ui, "快捷外观方案", |ui| {
        ui.horizontal_wrapped(|ui| {
            if outline_button(ui, "恢复推荐")
                .on_hover_text("调整候选栏显示方案；保存后生效，热键、词库和隐私设置保持当前值。")
                .clicked()
            {
                apply_candidate_recommended_defaults(model);
                *status = "候选栏已恢复推荐外观。".to_string();
            }
            if outline_button(ui, "游戏紧凑")
                .on_hover_text("调整候选栏显示方案；保存后生效，热键、词库和隐私设置保持当前值。")
                .clicked()
            {
                apply_candidate_game_compact(model);
                *status = "候选栏已切到游戏紧凑推荐。".to_string();
            }
            if outline_button(ui, "低延迟紧凑")
                .on_hover_text("调整候选栏显示方案；保存后生效，热键、词库和隐私设置保持当前值。")
                .clicked()
            {
                apply_candidate_low_latency_compact(model);
                *status = "候选栏已切到低延迟紧凑外观。".to_string();
            }
        });
    });
    picked_style
}

fn candidate_layout_controls(ui: &mut egui::Ui, model: &mut SettingsModel) {
    responsive_settings_columns(
        ui,
        "candidate_layout_columns",
        model,
        |ui, model| {
            section_panel(ui, "布局与显示", |ui| {
                catalog::CANDIDATE_HORIZONTAL.draw(ui, model);
                if model.candidate_horizontal {
                    catalog::CANDIDATE_HORIZONTAL_COUNT.draw(ui, model);
                    catalog::CANDIDATE_HORIZONTAL_COMPACT.draw(ui, model);
                } else {
                    catalog::CANDIDATE_PAGE_SIZE.draw(ui, model);
                }
                catalog::CANDIDATE_CORNER_RADIUS.draw(ui, model);
                catalog::CANDIDATE_OPACITY.draw(ui, model);

                setting_combo_row(
                    ui,
                    "候选栏密度",
                    "统一调整候选栏字号周围的留白、行距和候选间距。",
                    density_label(&model.candidate_density).to_owned(),
                    "candidate_density",
                    |ui| {
                        selectable_string(
                            ui,
                            &mut model.candidate_density,
                            schema_options::CANDIDATE_DENSITIES[0],
                            "紧凑",
                        );
                        selectable_string(
                            ui,
                            &mut model.candidate_density,
                            schema_options::CANDIDATE_DENSITIES[1],
                            "标准",
                        );
                        selectable_string(
                            ui,
                            &mut model.candidate_density,
                            schema_options::CANDIDATE_DENSITIES[2],
                            "舒适",
                        );
                    },
                );
                if !model.candidate_horizontal {
                    setting_combo_row(
                        ui,
                        "竖排布局",
                        "控制竖向候选窗口的行距、边框和选中样式。",
                        vertical_layout_label(&model.candidate_vertical_layout_variant).to_owned(),
                        "vertical_layout",
                        |ui| {
                            selectable_string(
                                ui,
                                &mut model.candidate_vertical_layout_variant,
                                schema_options::CANDIDATE_LAYOUTS[0],
                                "经典",
                            );
                            selectable_string(
                                ui,
                                &mut model.candidate_vertical_layout_variant,
                                schema_options::CANDIDATE_LAYOUTS[1],
                                "舒适",
                            );
                            selectable_string(
                                ui,
                                &mut model.candidate_vertical_layout_variant,
                                schema_options::CANDIDATE_LAYOUTS[2],
                                "卡片",
                            );
                        },
                    );
                } else {
                    setting_combo_row(
                        ui,
                        "横排布局",
                        "控制横向候选栏的间距、分块感和单行显示效果。",
                        horizontal_layout_label(&model.candidate_horizontal_layout_variant)
                            .to_owned(),
                        "horizontal_layout",
                        |ui| {
                            selectable_string(
                                ui,
                                &mut model.candidate_horizontal_layout_variant,
                                schema_options::CANDIDATE_LAYOUTS[0],
                                "单行舒适",
                            );
                            selectable_string(
                                ui,
                                &mut model.candidate_horizontal_layout_variant,
                                schema_options::CANDIDATE_LAYOUTS[1],
                                "单行紧凑",
                            );
                            selectable_string(
                                ui,
                                &mut model.candidate_horizontal_layout_variant,
                                schema_options::CANDIDATE_LAYOUTS[2],
                                "分块卡片",
                            );
                        },
                    );
                }
            });
        },
        |ui, model| {
            section_panel(ui, "显示与交互", |ui| {
                catalog::CANDIDATE_TOPMOST.draw(ui, model);
                catalog::CANDIDATE_LEFT_CLICK.draw(ui, model);
                catalog::CANDIDATE_RIGHT_CLICK.draw(ui, model);
                catalog::PAGING_ON_SCROLL.draw(ui, model);
                catalog::INLINE_PREEDIT.draw(ui, model);
                catalog::ENHANCED_POSITION.draw(ui, model);
            });
        },
    );
}

fn candidate_theme_controls(
    ui: &mut egui::Ui,
    model: &mut SettingsModel,
    chinese_fonts: &[String],
) {
    responsive_settings_columns(
        ui,
        "candidate_theme_columns",
        model,
        |ui, model| {
            section_panel(ui, "字体", |ui| {
                catalog::CANDIDATE_FONT_SIZE.draw(ui, model);
                ui.scope(|ui| {

                    let current_font = model.candidate_font_file.trim().to_owned();
                    let default_font_label = "默认（Microsoft YaHei）";
                    let uses_default_font =
                        current_font.is_empty() || current_font == DEFAULT_CANDIDATE_FONT_FAMILY;
                    let selected_font = if uses_default_font {
                        default_font_label.to_owned()
                    } else {
                        current_font.clone()
                    };
                    setting_combo_row(
                        ui,
                        "系统字体",
                        "选择已安装字体；缺少中文字形时自动回退。",
                        selected_font,
                        "candidate_font_family",
                        |ui| {
                            let search_id = ui.make_persistent_id("candidate_font_search");
                            let mut search = ui.data_mut(|data| data.get_temp::<String>(search_id)).unwrap_or_default();
                            ui.add(text_field(
                                egui::TextEdit::singleline(&mut search).hint_text("搜索字体名称"),
                            ));
                            ui.data_mut(|data| data.insert_temp(search_id, search.clone()));
                            let search = search.trim().to_lowercase();
                            selectable_string(
                                ui,
                                &mut model.candidate_font_file,
                                DEFAULT_CANDIDATE_FONT_FAMILY,
                                default_font_label,
                            );
                            if !uses_default_font
                                && !chinese_fonts.iter().any(|name| name == &current_font)
                            {
                                selectable_string(
                                    ui,
                                    &mut model.candidate_font_file,
                                    &current_font,
                                    &current_font,
                                );
                            }
                            for font in chinese_fonts {
                                if search.is_empty() || font.to_lowercase().contains(&search) {
                                    selectable_string(ui, &mut model.candidate_font_file, font, font);
                                }
                            }
                        },
                    );
                    ui.label("字体名称或字体文件路径");
                    ui.add(text_field(
                        egui::TextEdit::singleline(&mut model.candidate_font_file)
                            .desired_width(f32::INFINITY)
                            .hint_text("例如：Microsoft YaHei、思源黑体，或字体文件路径"),
                    ));
                    ui.horizontal_wrapped(|ui| {
                        if outline_button(ui, "选择字体文件…").clicked() {
                            if let Some(path) = rfd::FileDialog::new()
                                .set_title("选择候选栏字体")
                                .add_filter("字体文件", &["ttf", "otf", "ttc"])
                                .pick_file()
                            {
                                model.candidate_font_file = path.to_string_lossy().into_owned();
                            }
                        }
                        if outline_button(ui, "恢复默认字体").clicked() {
                            model.candidate_font_file = DEFAULT_CANDIDATE_FONT_FAMILY.to_owned();
                        }
                    });
                    ui.label(RichText::new("支持 TTF、OTF、TTC。请保留字体文件；切换皮肤不会覆盖字体选择。点击“试用真实候选窗（10 秒）”查看字体效果。")
                        .small().color(fluent_palette(ui).muted));
                });
            });
        },
        |ui, model| {
            section_panel(ui, "主题与字重", |ui| {
                ui.scope(|ui| {
                    setting_combo_row(
                        ui,
                        "主题",
                        "跟随系统或固定浅色/深色。",
                        theme_label(&model.theme).to_owned(),
                        "candidate_theme",
                        |ui| {
                            selectable_string(
                                ui,
                                &mut model.theme,
                                schema_options::THEMES[0],
                                "自动",
                            );
                            selectable_string(
                                ui,
                                &mut model.theme,
                                schema_options::THEMES[1],
                                "浅色",
                            );
                            selectable_string(
                                ui,
                                &mut model.theme,
                                schema_options::THEMES[2],
                                "深色",
                            );
                            selectable_string(
                                ui,
                                &mut model.theme,
                                schema_options::THEMES[3],
                                "高对比度",
                            );
                        },
                    );
                });
                ui.scope(|ui| {
                    catalog::CANDIDATE_FONT_WEIGHT.draw(ui, model);
                    catalog::CANDIDATE_SELECTED_FONT_WEIGHT.draw(ui, model);
                    catalog::CANDIDATE_LABEL_FONT_WEIGHT.draw(ui, model);
                    catalog::CANDIDATE_CHIP_FONT_WEIGHT.draw(ui, model);
                });
            });
        },
    );
}

fn candidate_information_controls(ui: &mut egui::Ui, model: &mut SettingsModel) {
    section_panel(ui, "窗口效果", |ui| {
        catalog::CANDIDATE_REDUCE_MOTION.draw(ui, model);
        catalog::CANDIDATE_SHADOW.draw(ui, model);
        setting_combo_row(
            ui,
            "材质",
            "候选窗口背景和层次风格。",
            material_label(&model.candidate_material).to_owned(),
            "candidate_material",
            |ui| {
                selectable_string(
                    ui,
                    &mut model.candidate_material,
                    schema_options::CANDIDATE_MATERIALS[0],
                    "自动",
                );
                selectable_string(
                    ui,
                    &mut model.candidate_material,
                    schema_options::CANDIDATE_MATERIALS[1],
                    "实心",
                );
                selectable_string(
                    ui,
                    &mut model.candidate_material,
                    schema_options::CANDIDATE_MATERIALS[2],
                    "渐变",
                );
                selectable_string(
                    ui,
                    &mut model.candidate_material,
                    schema_options::CANDIDATE_MATERIALS[3],
                    "柔雾",
                );
            },
        );
    });
    let searching = ACTIVE_SEARCH_FOCUS.with(|focus| focus.borrow().is_some());
    egui::CollapsingHeader::new(
        RichText::new("候选信息与调试标记")
            .size(SETTINGS_FONT_SECTION_TITLE)
            .strong(),
    )
    .id_salt("candidate_marks")
    .open(searching.then_some(true))
    .show(ui, |ui| {
        catalog::SHOW_CANDIDATE_READING.draw(ui, model);
        catalog::SHOW_CANDIDATE_SCORE.draw(ui, model);
        catalog::HIGHLIGHT_TYPO_CANDIDATES.draw(ui, model);
        catalog::SHOW_CANDIDATE_SOURCE.draw(ui, model);
        catalog::SHOW_MODE_IN_CANDIDATE_HEADER.draw(ui, model);
        catalog::CANDIDATE_ABBREVIATE_LENGTH.draw(ui, model);
    });
}

pub(super) fn apply_candidate_recommended_defaults(model: &mut SettingsModel) {
    let default = SettingsModel::default();
    model
        .candidate_font_file
        .clone_from(&default.candidate_font_file);
    model
        .candidate_skin_file
        .clone_from(&default.candidate_skin_file);
    model.theme.clone_from(&default.theme);
    model
        .candidate_layout_variant
        .clone_from(&default.candidate_layout_variant);
    model.candidate_page_size = default.candidate_page_size;
    model.candidate_horizontal = default.candidate_horizontal;
    model.candidate_horizontal_count = default.candidate_horizontal_count;
    model.candidate_horizontal_compact = default.candidate_horizontal_compact;
    model.candidate_font_size = default.candidate_font_size;
    model.candidate_corner_radius = default.candidate_corner_radius;
    model.candidate_shadow = default.candidate_shadow;
    model.candidate_opacity = default.candidate_opacity;
    model.candidate_reduce_motion = default.candidate_reduce_motion;
    model.candidate_font_weight = default.candidate_font_weight;
    model.candidate_selected_font_weight = default.candidate_selected_font_weight;
    model.candidate_label_font_weight = default.candidate_label_font_weight;
    model.candidate_chip_font_weight = default.candidate_chip_font_weight;
    model.candidate_material = default.candidate_material;
    model.candidate_density = default.candidate_density;
    model.candidate_vertical_layout_variant = default.candidate_vertical_layout_variant;
    model.candidate_horizontal_layout_variant = default.candidate_horizontal_layout_variant;
    model.candidate_topmost = default.candidate_topmost;
    model.show_candidate_reading = default.show_candidate_reading;
    model.show_candidate_score = default.show_candidate_score;
    model.highlight_typo_candidates = default.highlight_typo_candidates;
    model.show_candidate_source = default.show_candidate_source;
    model.show_mode_in_candidate_header = default.show_mode_in_candidate_header;
    model.candidate_abbreviate_length = default.candidate_abbreviate_length;
}

fn apply_candidate_game_compact(model: &mut SettingsModel) {
    model.candidate_opacity = 100;
    model.candidate_shadow = false;
    model.candidate_reduce_motion = true;
    model.candidate_page_size = 5;
    model.candidate_horizontal = true;
    model.candidate_horizontal_count = 5;
    model.candidate_horizontal_compact = true;
    model.candidate_material = "solid".to_string();
    model.candidate_density = "compact".to_string();
    model.candidate_horizontal_layout_variant = schema_options::CANDIDATE_LAYOUTS[1].to_string();
    model.candidate_topmost = true;
    model.show_candidate_reading = false;
    model.show_candidate_score = false;
    model.show_candidate_source = false;
    model.show_mode_in_candidate_header = false;
}

fn apply_candidate_low_latency_compact(model: &mut SettingsModel) {
    apply_candidate_game_compact(model);
    model.candidate_opacity = 100;
    model.candidate_font_weight = 500;
    model.candidate_selected_font_weight = 600;
    model.candidate_abbreviate_length = 48;
}

#[cfg(test)]
mod preview_layout_tests {
    use super::*;

    #[test]
    fn preview_text_handles_opposite_selected_backgrounds() {
        for background in [
            Color32::from_rgb(24, 30, 35),
            Color32::from_rgb(245, 248, 250),
        ] {
            for preferred in [Color32::BLACK, Color32::WHITE, Color32::GRAY] {
                assert!(
                    candidate_text_contrast(
                        readable_candidate_text(preferred, background),
                        background
                    ) >= 4.5
                );
            }
        }
    }

    #[test]
    fn inline_preview_reserves_space_only_for_needed_headers() {
        let mut model = SettingsModel::default();
        model.inline_preedit = true;
        model.show_mode_in_candidate_header = false;
        model.candidate_horizontal = true;
        assert_eq!(candidate_preview_metrics(&model, &[]).header_height, 0.0);
        model.inline_preedit = false;
        assert!(candidate_preview_metrics(&model, &[]).header_height > 0.0);
        model.candidate_horizontal = false;
        model.inline_preedit = true;
        model.candidate_page_size = 10;
        assert_eq!(candidate_preview_metrics(&model, &[]).header_height, 0.0);
        model.candidate_page_size = 5;
        assert!(candidate_preview_metrics(&model, &[]).header_height > 0.0);
    }

    #[test]
    fn font_selection_survives_save_and_skin_change() {
        for font in [
            "思源黑体 CN",
            r"C:\我的字体\手写 字体.ttf",
            r"C:\Fonts\custom.otf",
            r"C:\Fonts\family.ttc",
        ] {
            let doc = parse_ini("[style]\n");
            let mut model = model_from_config(&doc);
            model.candidate_font_file = font.into();
            model.candidate_skin_file = "midnight-tide".into();
            let saved = model_from_config(&parse_ini(&stabilized_rendered_config(&doc, &model)));
            assert_eq!(saved.candidate_font_file, font);
            assert_eq!(saved.candidate_skin_file, "midnight-tide");
        }
    }

    #[test]
    fn horizontal_preview_does_not_add_a_line_per_candidate() {
        super::super::layout_tests::with_layout(650., 4., 1.5, |ui| {
            let mut model = SettingsModel::default();
            model.candidate_horizontal = true;
            model.show_candidate_reading = true;
            model.show_candidate_score = true;
            for scale in [1.0, 1.25, 1.5, 2.0] {
                let mut measure = |count| {
                    model.candidate_horizontal_count = count;
                    ui.scope(|ui| candidate_live_preview_contents(ui, &model, &[], scale))
                        .response
                        .rect
                };
                let small = measure(3);
                let large = measure(9);
                assert!((small.height() - large.height()).abs() < 1.);
                assert!(large.width() > small.width());
            }
        });
    }

    #[test]
    fn density_changes_candidate_window_dimensions() {
        let mut model = SettingsModel {
            candidate_horizontal: false,
            candidate_density: "standard".into(),
            ..Default::default()
        };
        let standard = candidate_preview_metrics(&model, &[]).height;
        model.candidate_density = "compact".into();
        let compact = candidate_preview_metrics(&model, &[]).height;
        model.candidate_density = "comfortable".into();
        let comfortable = candidate_preview_metrics(&model, &[]).height;
        assert!(compact < standard, "compact={compact}, standard={standard}");
        assert!(
            standard < comfortable,
            "standard={standard}, comfortable={comfortable}"
        );
    }
}
