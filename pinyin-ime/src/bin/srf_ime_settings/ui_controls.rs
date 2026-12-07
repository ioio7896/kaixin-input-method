use super::*;
use egui::{
    epaint::Shadow, pos2, vec2, Align2, Painter, Rect, Response, Sense, WidgetInfo, WidgetType,
};
use UiDesignStyle::*;

fn shadow(y: f32, blur: f32, color: Color32) -> Shadow {
    Shadow {
        offset: vec2(0.0, y),
        blur,
        spread: 0.0,
        color,
    }
}

fn horizontal_line(painter: &Painter, rect: Rect, y: f32, inset: f32, color: Color32) {
    if rect.width() > 2.0 * inset {
        let snapped_y = painter.round_to_pixel_center(y);
        painter.hline(
            rect.left() + inset..=rect.right() - inset,
            snapped_y,
            Stroke::new(1.0_f32, color),
        );
    }
}

fn focus_ring(painter: &Painter, rect: Rect, rounding: f32, color: Color32, response: &Response) {
    if response.has_focus() {
        painter.rect_stroke(rect.shrink(0.75), rounding, Stroke::new(1.5_f32, color));
    }
}

pub(super) fn switch(ui: &mut egui::Ui, label: &str, value: &mut bool) -> Response {
    let p = fluent_palette(ui);
    let size = match p.style {
        TactileIndustrial => vec2(38.0, 20.0),
        Win11Mica => vec2(40.0, 20.0),
        MacosBento => vec2(42.0, 24.0),
        LinearDark => vec2(36.0, 18.0),
        OrientalInk => vec2(38.0, 20.0),
    };
    let row_height = pinyin_ime::ui_theme::active_layout_metrics().row_height;
    let (bounds, mut response) = ui.allocate_exact_size(vec2(size.x, row_height), Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    response
        .widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), *value, label));
    if !ui.is_rect_visible(bounds) {
        return response;
    }

    let painter = ui.painter();
    let track = Rect::from_center_size(bounds.center(), size).shrink(0.5);
    let progress = if p.style == TactileIndustrial {
        if *value {
            1.0
        } else {
            0.0
        }
    } else {
        ui.ctx().animate_bool_with_time(response.id, *value, 0.13)
    };
    let knob_center = |inset: f32| {
        let x = egui::lerp(track.left() + inset..=track.right() - inset, progress);
        pos2(x, track.center().y)
    };
    let accent = if response.hovered() {
        p.accent_hover
    } else {
        p.accent
    };
    let rounding = match p.style {
        TactileIndustrial => {
            painter.rect(track, 2.0, p.plate_bg, Stroke::new(1.0_f32, p.plate_border));
            horizontal_line(painter, track, track.bottom() - 1.0, 2.0, p.bevel_highlight);
            let led = Rect::from_center_size(
                pos2(track.right() - 4.0, track.center().y),
                vec2(2.0, 10.0),
            );
            painter.rect_filled(
                led.expand(1.0),
                1.0,
                if *value {
                    accent.gamma_multiply(0.32)
                } else {
                    p.plate_bg
                },
            );
            painter.rect_filled(led, 0.5, if *value { accent } else { p.border });
            let knob_x = if *value {
                track.right() - 13.0
            } else {
                track.left() + 9.0
            };
            let knob =
                Rect::from_center_size(pos2(knob_x, track.center().y - 0.5), vec2(14.0, 15.0));
            painter.rect_filled(knob.translate(vec2(0.0, 1.0)), 1.5, p.bevel_shadow);
            painter.rect(
                knob,
                1.5,
                if response.hovered() {
                    p.control_hover
                } else {
                    p.control_bg
                },
                Stroke::new(1.0_f32, p.plate_border),
            );
            horizontal_line(painter, knob, knob.top() + 1.5, 2.0, p.bevel_highlight);
            for x in [-2.0, 2.0] {
                painter.vline(
                    knob.center().x + x,
                    knob.center().y - 3.5..=knob.center().y + 3.5,
                    Stroke::new(1.0_f32, p.muted),
                );
            }
            2.0
        }
        Win11Mica => {
            let fill = if *value { accent } else { Color32::TRANSPARENT };
            let edge = if *value { accent } else { p.muted };
            painter.rect(track, 10.0, fill, Stroke::new(1.0_f32, edge));
            let radius = if response.hovered() { 6.6 } else { 5.3 };
            painter.circle_filled(
                knob_center(9.5),
                radius,
                if *value { p.accent_text } else { p.muted },
            );
            10.0
        }
        MacosBento => {
            painter.rect_filled(
                track,
                12.0,
                if *value { p.success } else { p.border_subtle },
            );
            let center = knob_center(11.25);
            let knob = Rect::from_center_size(center, vec2(19.0, 19.0));
            painter.add(shadow(1.0, 3.0, p.shadow_color).as_shape(knob, 10.0));
            painter.circle(
                center,
                9.5,
                Color32::WHITE,
                Stroke::new(0.6_f32, p.border_subtle),
            );
            12.0
        }
        LinearDark => {
            painter.rect(track, 5.0, p.app_bg, Stroke::new(1.0_f32, p.border));
            let knob = Rect::from_center_size(knob_center(8.5), vec2(13.0, 11.0));
            if *value {
                painter.add(shadow(0.0, 7.0, accent.gamma_multiply(0.48)).as_shape(knob, 3.0));
            }
            painter.rect(
                knob,
                3.0,
                if *value { p.info_soft } else { p.control_hover },
                Stroke::new(1.0_f32, if *value { accent } else { p.border }),
            );
            5.0
        }
        OrientalInk => {
            painter.rect(track, 3.0, p.surface_alt, Stroke::new(1.0_f32, p.border));
            let center = knob_center(9.0);
            let seal = Rect::from_center_size(center, vec2(14.0, 14.0));
            painter.rect_filled(seal, 1.0, if *value { accent } else { p.muted });
            if *value {
                painter.text(
                    center,
                    Align2::CENTER_CENTER,
                    "启",
                    FontId::proportional(10.0),
                    p.accent_text,
                );
            } else {
                painter.vline(
                    center.x,
                    center.y - 4.0..=center.y + 4.0,
                    Stroke::new(1.0_f32, p.surface),
                );
            }
            3.0
        }
    };
    focus_ring(painter, track.expand(2.0), rounding, p.accent, &response);
    response
}

#[derive(Clone, Copy)]
pub(super) enum ButtonKind {
    Primary,
    Secondary,
    Danger,
    Compact(bool),
    Key(bool),
    Tab(bool),
}

pub(super) fn button(label: &str, kind: ButtonKind) -> impl egui::Widget + '_ {
    move |ui: &mut egui::Ui| {
        let p = fluent_palette(ui);
        let metrics = pinyin_ime::ui_theme::active_layout_metrics();
        let (min_width, height) = match kind {
            ButtonKind::Primary => (104.0, (metrics.row_height - 2.0).max(28.0)),
            ButtonKind::Secondary | ButtonKind::Danger => {
                (SETTINGS_BUTTON_WIDTH, metrics.row_height)
            }
            ButtonKind::Compact(_) => (42.0, (metrics.row_height - 10.0).max(22.0)),
            ButtonKind::Key(_) => (34.0, (metrics.row_height - 10.0).max(22.0)),
            ButtonKind::Tab(_) => (72.0, (metrics.row_height - 6.0).max(25.0)),
        };
        let font = if matches!(kind, ButtonKind::Key(_)) {
            FontId::monospace(12.0)
        } else if matches!(kind, ButtonKind::Compact(_)) {
            FontId::proportional(SETTINGS_FONT_SMALL)
        } else {
            FontId::proportional(SETTINGS_FONT_BODY)
        };
        let primary = matches!(kind, ButtonKind::Primary) && ui.is_enabled();
        let danger = matches!(kind, ButtonKind::Danger) && ui.is_enabled();
        let selected = matches!(
            kind,
            ButtonKind::Key(true) | ButtonKind::Tab(true) | ButtonKind::Compact(true)
        );
        let text_color = if primary {
            p.accent_text
        } else if danger {
            p.danger
        } else {
            p.text
        };
        let mut text = RichText::new(label).font(font).color(text_color);
        if matches!(kind, ButtonKind::Primary) || danger || selected {
            text = text.strong();
        }
        let padding = if matches!(kind, ButtonKind::Key(_) | ButtonKind::Compact(_)) {
            6.0
        } else {
            9.0
        };
        let width_limit = ui.available_width().max(1.0);
        let galley = egui::WidgetText::from(text).into_galley(
            ui,
            Some(egui::TextWrapMode::Wrap),
            (width_limit - padding * 2.0).max(1.0),
            TextStyle::Button,
        );
        let size = vec2(
            (galley.size().x + padding * 2.0)
                .max(min_width)
                .min(width_limit),
            (galley.size().y + 8.0).max(height),
        );
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        response.widget_info(|| match kind {
            ButtonKind::Key(on) => {
                WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), on, label)
            }
            ButtonKind::Tab(on) | ButtonKind::Compact(on) => {
                WidgetInfo::selected(WidgetType::SelectableLabel, ui.is_enabled(), on, label)
            }
            _ => WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label),
        });
        if ui.is_rect_visible(rect) {
            let face = button_face(
                ui,
                rect.shrink(0.75),
                &response,
                kind,
                p,
                primary,
                danger,
                selected,
            );
            ui.painter()
                .galley(face.center() - galley.size() * 0.5, galley, text_color);
            focus_ring(
                ui.painter(),
                rect,
                p.control_radius,
                if danger { p.danger } else { p.accent },
                &response,
            );
        }
        response
    }
}

#[allow(clippy::too_many_arguments)]
fn button_face(
    ui: &egui::Ui,
    rect: Rect,
    response: &Response,
    kind: ButtonKind,
    p: FluentPalette,
    primary: bool,
    danger: bool,
    selected: bool,
) -> Rect {
    let painter = ui.painter();
    let down = response.is_pointer_button_down_on();
    let hover = response.hovered();
    let tab = matches!(kind, ButtonKind::Tab(_));
    let fill = if primary {
        match (down, hover) {
            (true, _) => p.accent_pressed,
            (false, true) => p.accent_hover,
            _ => p.accent,
        }
    } else if danger {
        if down || hover {
            p.danger
                .gamma_multiply(if p.dark_mode { 0.30 } else { 0.18 })
        } else {
            p.danger_soft
        }
    } else if down || hover {
        p.control_hover
    } else if selected {
        p.info_soft
    } else {
        p.control_bg
    };

    match p.style {
        TactileIndustrial => {
            let recess = if down {
                1.5
            } else if selected {
                1.0
            } else {
                0.0
            };
            let face = Rect::from_min_max(rect.min, rect.max - vec2(0.0, 2.5))
                .translate(vec2(0.0, recess));
            if !down {
                painter.rect_filled(rect, p.control_radius, p.plate_border);
            }
            let edge = if danger { p.danger } else { p.plate_border };
            painter.rect(face, p.control_radius, fill, Stroke::new(1.2_f32, edge));
            horizontal_line(painter, face, face.top() + 1.5, 3.0, p.bevel_highlight);
            if selected {
                horizontal_line(painter, face, face.bottom() - 2.5, 4.0, p.accent);
            }
            face
        }
        Win11Mica => {
            let edge = if primary {
                fill
            } else if danger {
                p.danger
            } else {
                p.border_subtle
            };
            painter.rect(rect, p.control_radius, fill, Stroke::new(1.0_f32, edge));
            horizontal_line(painter, rect, rect.top() + 1.0, 4.0, p.bevel_highlight);
            horizontal_line(painter, rect, rect.bottom() - 1.0, 4.0, p.bevel_shadow);
            if tab && selected {
                underline(painter, rect, p.accent);
            }
            rect
        }
        MacosBento => {
            let radius = if tab { 13.0 } else { p.control_radius };
            if !tab && !down {
                painter.add(shadow(1.5, 5.0, p.shadow_color).as_shape(rect, radius));
            }
            if !tab || (hover && !selected) {
                let stroke = if danger {
                    Stroke::new(1.0_f32, p.danger)
                } else if !primary && !tab {
                    Stroke::new(1.0_f32, p.border_subtle)
                } else {
                    Stroke::NONE
                };
                painter.rect(rect, radius, fill, stroke);
            }
            rect
        }
        LinearDark => {
            let glow_color = if danger { p.danger } else { p.accent };
            if hover {
                painter.add(
                    shadow(0.0, 8.0, glow_color.gamma_multiply(0.30))
                        .as_shape(rect, p.control_radius),
                );
            }
            if !tab || selected || hover {
                painter.rect(
                    rect,
                    p.control_radius,
                    fill,
                    Stroke::new(
                        1.0_f32,
                        if danger {
                            p.danger
                        } else if hover || selected {
                            p.accent
                        } else {
                            p.border
                        },
                    ),
                );
                horizontal_line(painter, rect, rect.top() + 1.0, 4.0, p.bevel_highlight);
            }
            rect
        }
        OrientalInk => {
            let edge = if danger {
                p.danger
            } else if primary || selected {
                p.accent
            } else {
                p.border
            };
            if down {
                painter.add(
                    shadow(0.0, 7.0, edge.gamma_multiply(0.30)).as_shape(rect, p.control_radius),
                );
            }
            painter.rect(rect, p.control_radius, fill, Stroke::new(1.0_f32, edge));
            if primary {
                painter.rect_stroke(
                    rect.shrink(2.0),
                    1.0,
                    Stroke::new(0.7_f32, p.bevel_highlight),
                );
            } else if selected {
                underline(painter, rect, edge);
            }
            rect
        }
    }
}

fn underline(painter: &Painter, rect: Rect, color: Color32) {
    let mark = Rect::from_center_size(pos2(rect.center().x, rect.bottom() - 2.0), vec2(18.0, 2.0));
    painter.rect_filled(mark, 1.0, color);
}

pub(super) fn tabs_frame(p: FluentPalette) -> egui::Frame {
    let frame = egui::Frame::none().inner_margin(egui::Margin::symmetric(4.0, 3.0));
    match p.style {
        TactileIndustrial => frame
            .fill(p.surface_alt)
            .stroke(Stroke::new(1.0_f32, p.border))
            .rounding(3.0),
        MacosBento => frame.fill(p.surface_alt).rounding(16.0),
        LinearDark => frame.fill(p.app_bg).rounding(4.0),
        OrientalInk | Win11Mica => frame,
    }
}

pub(super) fn paint_segment(
    ui: &egui::Ui,
    slot: egui::layers::ShapeIdx,
    id: egui::Id,
    target: Rect,
    p: FluentPalette,
) {
    let ease = |edge, value| ui.ctx().animate_value_with_time(id.with(edge), value, 0.14);
    let rect = Rect::from_min_max(
        pos2(ease("left", target.left()), ease("top", target.top())),
        pos2(
            ease("right", target.right()),
            ease("bottom", target.bottom()),
        ),
    )
    .shrink(0.75);
    let offset = shadow(1.5, 5.0, p.shadow_color).as_shape(rect, 13.0);
    ui.painter().set(
        slot,
        egui::Shape::Vec(vec![
            offset.into(),
            egui::Shape::rect_filled(rect, 13.0, p.surface),
        ]),
    );
}

pub(super) fn panel(ui: &mut egui::Ui, title: &str, add_contents: impl FnOnce(&mut egui::Ui)) {
    let p = fluent_palette(ui);
    let metrics = pinyin_ime::ui_theme::active_layout_metrics();
    let title = RichText::new(title)
        .strong()
        .size(SETTINGS_FONT_SECTION_TITLE);
    if p.style == Win11Mica {
        ui.label(title.clone().color(p.text));
    }
    let card = egui::Frame::none().fill(p.surface);
    let card = match p.style {
        TactileIndustrial => card
            .rounding(p.card_radius)
            .stroke(Stroke::new(1.0_f32, p.border_subtle))
            .inner_margin(egui::Margin::symmetric(
                metrics.card_margin_x,
                metrics.card_margin_y,
            )),
        Win11Mica => card
            .rounding(p.card_radius)
            .stroke(Stroke::new(1.0_f32, p.border_subtle))
            .inner_margin(egui::Margin::symmetric(
                (metrics.card_margin_x - 2.0).max(8.0),
                (metrics.card_margin_y * 0.5).max(4.0),
            )),
        MacosBento => card
            .rounding(p.card_radius)
            .stroke(Stroke::new(1.0_f32, p.border_subtle))
            .shadow(shadow(3.0, 12.0, p.shadow_color))
            .inner_margin(egui::Margin::symmetric(
                metrics.card_margin_x + 2.0,
                metrics.card_margin_y + 2.0,
            )),
        LinearDark => card
            .rounding(p.card_radius)
            .stroke(Stroke::new(1.0_f32, p.border))
            .inner_margin(egui::Margin::symmetric(
                (metrics.card_margin_x - 2.0).max(8.0),
                (metrics.card_margin_y - 2.0).max(6.0),
            )),
        OrientalInk => card
            .rounding(p.card_radius)
            .stroke(Stroke::new(1.2_f32, p.border))
            .inner_margin(egui::Margin::symmetric(
                metrics.card_margin_x + 1.0,
                metrics.card_margin_y + 1.0,
            )),
    };
    let content_width = (ui.available_width() - card.total_margin().sum().x).max(1.0);
    let rect = card
        .show(ui, |ui| {
            ui.set_width(content_width);
            match p.style {
                TactileIndustrial => {
                    ui.label(title.clone().color(p.text));
                }
                MacosBento => {
                    ui.label(title.clone().size(16.0).color(p.text));
                }
                LinearDark => {
                    ui.horizontal(|ui| {
                        ui.label(title.clone().color(p.text));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            indicator(ui, p.accent, false);
                        });
                    });
                }
                OrientalInk => {
                    ui.horizontal(|ui| {
                        let (mark, _) = ui.allocate_exact_size(vec2(6.0, 14.0), Sense::hover());
                        let x = ui.painter().round_to_pixel_center(mark.left() + 2.0);
                        ui.painter().vline(
                            x,
                            mark.top() + 1.0..=mark.bottom() - 1.0,
                            Stroke::new(2.0_f32, p.accent),
                        );
                        ui.label(title.clone().color(p.text));
                    });
                }
                Win11Mica => {}
            }
            if p.style != Win11Mica {
                ui.add_space(if p.style == MacosBento {
                    metrics.section_gap.max(6.0)
                } else {
                    (metrics.section_gap * 0.65).max(4.0)
                });
            }
            add_contents(ui);
        })
        .response
        .rect;

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        match p.style {
            LinearDark => horizontal_line(painter, rect, rect.top() + 1.0, 5.0, p.bevel_highlight),
            OrientalInk => {
                painter.rect_stroke(
                    rect.shrink(3.5),
                    (p.card_radius - 1.5).max(0.0),
                    Stroke::new(0.7_f32, p.border_subtle),
                );
            }
            _ => {}
        }
    }
    ui.add_space(if p.style == MacosBento {
        metrics.card_gap + 2.0
    } else {
        metrics.card_gap
    });
}

fn indicator(ui: &mut egui::Ui, color: Color32, round: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(8.0, 12.0), Sense::hover());
    let lamp = Rect::from_center_size(rect.center(), vec2(6.0, 6.0));
    let radius = if round { 3.0 } else { 1.0 };
    ui.painter()
        .rect_filled(lamp.expand(1.0), radius, color.gamma_multiply(0.32));
    ui.painter().rect_filled(lamp, radius, color);
}

pub(super) fn status_indicator(ui: &mut egui::Ui, color: Color32) {
    let p = fluent_palette(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(10.0, 12.0), Sense::hover());
    let painter = ui.painter();
    let center = rect.center();
    match p.style {
        TactileIndustrial => {
            let sq = Rect::from_center_size(center, vec2(6.0, 6.0));
            painter.rect_filled(sq, 1.5, color);
        }
        Win11Mica => {
            let bar = Rect::from_center_size(
                pos2(painter.round_to_pixel_center(center.x), center.y),
                vec2(3.0, 10.0),
            );
            painter.rect_filled(bar, 1.5, color);
        }
        MacosBento => {
            painter.circle_filled(center, 3.8, color);
        }
        LinearDark => {
            let sq = Rect::from_center_size(center, vec2(6.0, 6.0));
            painter.rect_filled(sq.expand(1.5), 1.5, color.gamma_multiply(0.28));
            painter.rect_filled(sq, 1.0, color);
        }
        OrientalInk => {
            let seal = Rect::from_center_size(center, vec2(6.0, 6.0));
            painter.rect_filled(seal, 1.0, color);
        }
    }
}

pub(super) fn selection_badge(painter: &Painter, card_rect: Rect, p: FluentPalette) {
    match p.style {
        TactileIndustrial => {
            let badge = Rect::from_center_size(
                pos2(card_rect.right() - 15.0, card_rect.bottom() - 15.0),
                vec2(18.0, 18.0),
            );
            painter.rect(badge, 2.0, p.accent, Stroke::new(1.0_f32, p.accent_pressed));
            painter.text(
                badge.center(),
                Align2::CENTER_CENTER,
                "✓",
                FontId::proportional(11.5),
                p.accent_text,
            );
        }
        Win11Mica => {
            let badge = Rect::from_center_size(
                pos2(card_rect.right() - 22.0, card_rect.bottom() - 15.0),
                vec2(32.0, 18.0),
            );
            painter.rect_filled(badge, 4.0, p.accent);
            painter.text(
                badge.center(),
                Align2::CENTER_CENTER,
                "已选",
                FontId::proportional(10.5),
                p.accent_text,
            );
        }
        MacosBento => {
            let badge = Rect::from_center_size(
                pos2(card_rect.right() - 15.0, card_rect.bottom() - 15.0),
                vec2(18.0, 18.0),
            );
            painter.rect_filled(badge, 9.0, p.accent);
            painter.text(
                badge.center(),
                Align2::CENTER_CENTER,
                "✓",
                FontId::proportional(11.5),
                p.accent_text,
            );
        }
        LinearDark => {
            let badge = Rect::from_center_size(
                pos2(card_rect.right() - 15.0, card_rect.bottom() - 15.0),
                vec2(18.0, 18.0),
            );
            painter.rect(badge, 3.0, p.info_soft, Stroke::new(1.0_f32, p.accent));
            painter.text(
                badge.center(),
                Align2::CENTER_CENTER,
                "✓",
                FontId::proportional(11.5),
                p.accent,
            );
        }
        OrientalInk => {
            let badge = Rect::from_center_size(
                pos2(card_rect.right() - 15.0, card_rect.bottom() - 15.0),
                vec2(18.0, 18.0),
            );
            painter.rect_filled(badge, 1.5, p.accent);
            painter.text(
                badge.center(),
                Align2::CENTER_CENTER,
                "选",
                FontId::proportional(10.5),
                p.accent_text,
            );
        }
    }
}

pub(super) fn checkbox(ui: &mut egui::Ui, value: &mut bool, label: &str) -> Response {
    let p = fluent_palette(ui);
    let box_size = 16.0;
    let rounding = match p.style {
        MacosBento => 5.0,
        Win11Mica | LinearDark => 3.5,
        TactileIndustrial | OrientalInk => 2.0,
    };
    let galley = (!label.is_empty()).then(|| {
        egui::WidgetText::from(RichText::new(label).color(p.text)).into_galley(
            ui,
            Some(egui::TextWrapMode::Wrap),
            (ui.available_width() - box_size - 8.0).max(40.0),
            TextStyle::Body,
        )
    });
    let width = match &galley {
        Some(g) => box_size + 6.0 + g.size().x,
        None => box_size + 4.0,
    };
    let height = match &galley {
        Some(g) => g.size().y.max(box_size + 4.0),
        None => box_size + 4.0,
    };
    let (rect, mut response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    response
        .widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), *value, label));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let box_rect = Rect::from_center_size(
            pos2(rect.left() + box_size * 0.5 + 1.0, rect.center().y),
            vec2(box_size, box_size),
        );
        let fill = if *value {
            if p.style == LinearDark {
                p.info_soft
            } else if response.hovered() {
                p.accent_hover
            } else {
                p.accent
            }
        } else if response.hovered() {
            p.control_hover
        } else {
            p.control_bg
        };
        let border = if *value || response.hovered() {
            p.accent
        } else {
            p.border
        };
        painter.rect(box_rect, rounding, fill, Stroke::new(1.0_f32, border));
        if *value {
            let check_color = if p.style == LinearDark {
                p.accent
            } else {
                p.accent_text
            };
            let stroke = Stroke::new(1.8_f32, check_color);
            let p1 = pos2(box_rect.left() + 3.8, box_rect.center().y + 0.3);
            let p2 = pos2(box_rect.center().x - 0.8, box_rect.bottom() - 4.0);
            let p3 = pos2(box_rect.right() - 3.6, box_rect.top() + 4.2);
            painter.line_segment([p1, p2], stroke);
            painter.line_segment([p2, p3], stroke);
        }
        if let Some(g) = galley {
            painter.galley(
                pos2(box_rect.right() + 6.0, rect.center().y - g.size().y * 0.5),
                g,
                p.text,
            );
        }
        focus_ring(painter, box_rect.expand(1.5), rounding, p.accent, &response);
    }
    response
}

pub(super) fn collapsing(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash,
    title: impl Into<String>,
    default_open: bool,
    forced_open: Option<bool>,
    add_body: impl FnOnce(&mut egui::Ui),
) -> Response {
    let p = fluent_palette(ui);
    let metrics = pinyin_ime::ui_theme::active_layout_metrics();
    let title = title.into();
    let id = ui.make_persistent_id(id_salt);
    let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(
        ui.ctx(),
        id,
        default_open,
    );
    if let Some(open) = forced_open {
        state.set_open(open);
    }
    let header_h = (metrics.row_height - 2.0).max(26.0);
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), header_h), Sense::click());
    if response.clicked() {
        state.toggle(ui);
    }
    let is_open = state.is_open();
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let fill = if response.hovered() {
            p.nav_hover
        } else if is_open {
            p.surface_alt
        } else {
            Color32::TRANSPARENT
        };
        if fill != Color32::TRANSPARENT {
            painter.rect_filled(rect, p.control_radius, fill);
        }
        if is_open || response.hovered() {
            painter.rect_stroke(
                rect,
                p.control_radius,
                Stroke::new(1.0_f32, p.border_subtle),
            );
        }
        let arrow_center = pos2(rect.left() + 12.0, rect.center().y);
        let arrow_color = if is_open { p.accent } else { p.muted };
        let stroke = Stroke::new(1.5_f32, arrow_color);
        if is_open {
            painter.line_segment(
                [
                    arrow_center + vec2(-3.5, -1.5),
                    arrow_center + vec2(0.0, 2.5),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    arrow_center + vec2(0.0, 2.5),
                    arrow_center + vec2(3.5, -1.5),
                ],
                stroke,
            );
        } else {
            painter.line_segment(
                [
                    arrow_center + vec2(-1.5, -3.5),
                    arrow_center + vec2(2.5, 0.0),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    arrow_center + vec2(2.5, 0.0),
                    arrow_center + vec2(-1.5, 3.5),
                ],
                stroke,
            );
        }
        let galley = egui::WidgetText::from(
            RichText::new(&title)
                .strong()
                .size(SETTINGS_FONT_BODY)
                .color(p.text),
        )
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            (rect.width() - 28.0).max(20.0),
            TextStyle::Body,
        );
        painter.galley(
            pos2(rect.left() + 24.0, rect.center().y - galley.size().y * 0.5),
            galley,
            p.text,
        );
        focus_ring(painter, rect, p.control_radius, p.accent, &response);
    }
    let _ = state.show_body_indented(&response, ui, |ui| {
        ui.add_space(4.0);
        add_body(ui);
    });
    response
}

pub(super) fn menu_button(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash,
    label: &str,
    kind: ButtonKind,
    add_menu: impl FnOnce(&mut egui::Ui, &mut bool),
) {
    let p = fluent_palette(ui);
    let popup_id = ui.make_persistent_id(id_salt);
    let response = ui.add(button(label, kind));
    if response.clicked() {
        ui.memory_mut(|mem| mem.toggle_popup(popup_id));
    }
    let mut should_close = false;
    egui::popup_below_widget(
        ui,
        popup_id,
        &response,
        egui::PopupCloseBehavior::CloseOnClickOutside,
        |ui| {
            ui.set_min_width(156.0);
            ui.visuals_mut().widgets.inactive.rounding = egui::Rounding::same(p.control_radius);
            ui.visuals_mut().widgets.hovered.rounding = egui::Rounding::same(p.control_radius);
            add_menu(ui, &mut should_close);
        },
    );
    if should_close {
        ui.memory_mut(|mem| mem.close_popup());
    }
}

pub(super) fn menu_item_button(ui: &mut egui::Ui, label: &str, danger: bool) -> Response {
    let p = fluent_palette(ui);
    let height = (pinyin_ime::ui_theme::active_layout_metrics().row_height - 4.0).max(26.0);
    let width = ui.available_width().max(132.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        if response.hovered() {
            let fill = if danger { p.danger_soft } else { p.nav_hover };
            painter.rect_filled(rect, p.control_radius, fill);
        }
        let color = if danger { p.danger } else { p.text };
        painter.text(
            pos2(rect.left() + 8.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(SETTINGS_FONT_BODY),
            color,
        );
    }
    response
}

pub(super) fn row_divider(ui: &egui::Ui, rect: Rect, p: FluentPalette) {
    let y = rect.bottom() + 1.0;
    match p.style {
        TactileIndustrial => horizontal_line(ui.painter(), rect, y, 0.0, p.border_subtle),
        Win11Mica => horizontal_line(
            ui.painter(),
            rect.expand2(vec2(9.0, 0.0)),
            y,
            0.0,
            p.border_subtle,
        ),
        _ => {}
    }
}

pub(super) fn navigation(
    ui: &mut egui::Ui,
    section: SettingsSection,
    selected: bool,
    hint: String,
) -> Response {
    let p = fluent_palette(ui);
    let metrics = pinyin_ime::ui_theme::active_layout_metrics();
    let height = match p.style {
        LinearDark => (metrics.nav_item_height - 2.0).max(24.0),
        MacosBento => metrics.nav_item_height + 1.0,
        _ => metrics.nav_item_height,
    };
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    let response = response.on_hover_text(hint);
    response.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::SelectableLabel,
            ui.is_enabled(),
            selected,
            section.label(),
        )
    });
    if !ui.is_rect_visible(rect) {
        return response;
    }

    let painter = ui.painter();
    let hover = response.hovered();
    let (icon_x, text_x) = match p.style {
        TactileIndustrial => {
            if selected {
                painter.rect_filled(rect, p.control_radius, p.nav_hover);
                let bar_h = painter.round_to_pixel((rect.height() * 0.52).clamp(12.0, 18.0));
                let bar = Rect::from_center_size(
                    pos2(
                        painter.round_to_pixel_center(rect.left() + 3.0),
                        painter.round_to_pixel(rect.center().y),
                    ),
                    vec2(3.0, bar_h),
                );
                painter.rect_filled(bar, 1.5, p.accent);
            } else if hover {
                painter.rect_filled(rect, p.control_radius, p.nav_hover);
            }
            (20.0, 38.0)
        }
        Win11Mica => {
            if selected || hover {
                painter.rect_filled(rect, p.control_radius, p.nav_hover);
            }
            if selected {
                let bar_h = painter.round_to_pixel((rect.height() * 0.52).clamp(12.0, 18.0));
                let bar = Rect::from_center_size(
                    pos2(
                        painter.round_to_pixel_center(rect.left() + 3.5),
                        painter.round_to_pixel(rect.center().y),
                    ),
                    vec2(3.0, bar_h),
                );
                painter.rect_filled(bar, 1.5, p.accent);
            }
            (22.0, 41.0)
        }
        MacosBento => {
            if selected {
                painter.add(shadow(1.5, 5.0, p.shadow_color).as_shape(rect, p.control_radius));
                painter.rect_filled(rect, p.control_radius, p.surface);
            } else if hover {
                painter.rect_filled(rect, p.control_radius, p.nav_hover);
            }
            (19.0, 37.0)
        }
        LinearDark => {
            if selected || hover {
                painter.rect_filled(rect, p.control_radius, p.nav_hover);
            }
            if selected {
                let bar = Rect::from_center_size(
                    pos2(rect.left() + 2.0, rect.center().y),
                    vec2(2.0, (rect.height() * 0.52).clamp(12.0, 18.0)),
                );
                painter.add(shadow(0.0, 6.0, p.accent.gamma_multiply(0.5)).as_shape(bar, 1.0));
                painter.rect_filled(bar, 1.0, p.accent);
            }
            if selected || hover {
                for (index, key) in ["G", nav_key(section).name()].into_iter().enumerate() {
                    let badge = Rect::from_center_size(
                        pos2(rect.right() - 25.0 + index as f32 * 16.0, rect.center().y),
                        vec2(14.0, 16.0),
                    );
                    painter.rect(badge, 2.0, p.app_bg, Stroke::new(1.0_f32, p.border));
                    painter.text(
                        badge.center(),
                        Align2::CENTER_CENTER,
                        key,
                        FontId::monospace(10.0),
                        p.muted,
                    );
                }
            }
            (17.0, 33.0)
        }
        OrientalInk => {
            if selected || hover {
                painter.rect_filled(
                    rect.shrink2(vec2(4.0, 2.0)),
                    p.control_radius,
                    p.surface_alt,
                );
            }
            if selected {
                let x = painter.round_to_pixel_center(rect.left() + 6.0);
                painter.vline(
                    x,
                    rect.top() + 4.0..=rect.bottom() - 4.0,
                    Stroke::new(1.5_f32, p.accent),
                );
                let stamp = Rect::from_center_size(
                    pos2(rect.right() - 10.0, rect.center().y),
                    vec2(5.0, 5.0),
                );
                painter.rect_filled(stamp, 1.0, p.accent);
            }
            (22.0, 40.0)
        }
    };
    let icon_color = if selected
        && matches!(
            p.style,
            TactileIndustrial | MacosBento | LinearDark | OrientalInk
        ) {
        p.accent
    } else {
        p.text
    };
    paint_settings_icon(
        ui,
        pos2(rect.left() + icon_x, rect.center().y),
        section.icon(),
        icon_color,
    );
    painter.text(
        pos2(rect.left() + text_x, rect.center().y),
        Align2::LEFT_CENTER,
        section.label(),
        FontId::proportional(SETTINGS_FONT_NAV_TITLE),
        p.text,
    );
    focus_ring(painter, rect, p.control_radius, p.accent, &response);
    response
}

fn nav_key(section: SettingsSection) -> egui::Key {
    use egui::Key;
    match section {
        SettingsSection::Input => Key::I,
        SettingsSection::Appearance => Key::A,
        SettingsSection::Lexicon => Key::D,
        SettingsSection::Learning => Key::L,
        SettingsSection::Hotkeys => Key::K,
        SettingsSection::Screenshot => Key::S,
        SettingsSection::Ocr => Key::O,
        SettingsSection::Clipboard => Key::C,
        SettingsSection::Translation => Key::T,
        SettingsSection::Handwrite => Key::H,
        SettingsSection::Diagnostics => Key::P,
        SettingsSection::Tools => Key::M,
        SettingsSection::Compatibility => Key::R,
        SettingsSection::System => Key::Y,
    }
}

pub(super) fn navigation_shortcut(ctx: &egui::Context) -> Option<SettingsSection> {
    let id = egui::Id::new("settings_linear_navigation");
    let prefix = ctx.data_mut(|data| data.remove_temp::<f64>(id));
    if ctx.wants_keyboard_input() || ctx.memory(|memory| memory.any_popup_open()) {
        return None;
    }
    let now = ctx.input(|input| input.time);
    if let Some(deadline) = prefix.filter(|&deadline| now < deadline) {
        if let Some(section) = ctx.input_mut(|input| {
            SettingsSection::ALL
                .into_iter()
                .find(|&section| input.consume_key(egui::Modifiers::NONE, nav_key(section)))
        }) {
            return Some(section);
        }
        ctx.data_mut(|data| data.insert_temp(id, deadline));
    }
    if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::G)) {
        ctx.data_mut(|data| data.insert_temp(id, now + 0.9));
    }
    None
}

pub(super) fn slider<T: egui::emath::Numeric>(
    ui: &mut egui::Ui,
    value: &mut T,
    range: std::ops::RangeInclusive<T>,
    width: f32,
) {
    let p = fluent_palette(ui);
    let start = range.start().to_f64();
    let end = range.end().to_f64();
    // Keep egui's drag, keyboard, clamping and accessibility behavior. Paint the rail and cap here.
    let row_height = pinyin_ime::ui_theme::active_layout_metrics().row_height;
    let response = ui
        .scope(|ui| {
            ui.set_opacity(0.0);
            ui.spacing_mut().slider_width = width;
            ui.add_sized(
                [width, row_height],
                Slider::new(value, range)
                    .show_value(false)
                    .handle_shape(egui::style::HandleShape::Circle),
            )
        })
        .inner;
    let rect = response.rect;
    if !ui.is_rect_visible(rect) {
        return;
    }
    let fraction = if start == end {
        0.5
    } else {
        ((value.to_f64() - start) / (end - start)).clamp(0.0, 1.0) as f32
    };
    // The native circle handle reserves the slider height / 2.5 at either end.
    let inset = (rect.height() / 2.5).min(rect.width() * 0.5);
    let y = rect.center().y;
    let left = rect.left() + inset;
    let right = rect.right() - inset;
    let center = pos2(egui::lerp(left..=right, fraction), y);
    let height = match p.style {
        TactileIndustrial => 5.0,
        Win11Mica => 3.0,
        MacosBento => 7.0,
        LinearDark => 2.0,
        OrientalInk => 1.5,
    };
    let painter = ui.painter();
    let accent = if response.hovered() {
        p.accent_hover
    } else {
        p.accent
    };
    let rail = Rect::from_min_max(pos2(left, y - height * 0.5), pos2(right, y + height * 0.5));
    let groove = match p.style {
        TactileIndustrial => p.plate_bg,
        OrientalInk => p.muted,
        _ => p.border,
    };
    painter.rect_filled(rail, height * 0.5, groove);
    painter.rect_filled(
        Rect::from_min_max(rail.min, pos2(center.x, rail.bottom())),
        height * 0.5,
        accent,
    );
    match p.style {
        TactileIndustrial => {
            let cap = Rect::from_center_size(center, vec2(12.0, 16.0));
            painter.rect(cap, 2.0, p.control_bg, Stroke::new(1.0_f32, p.plate_border));
            painter.vline(center.x, y - 4.5..=y + 4.5, Stroke::new(1.8_f32, accent));
        }
        Win11Mica => {
            painter.circle(center, 7.0, p.surface, Stroke::new(1.0_f32, p.border));
            painter.circle_filled(center, if response.hovered() { 5.0 } else { 3.7 }, accent);
        }
        MacosBento => {
            let knob = Rect::from_center_size(center, vec2(17.0, 17.0));
            painter.add(shadow(1.0, 4.0, p.shadow_color).as_shape(knob, 9.0));
            painter.circle(
                center,
                8.5,
                Color32::WHITE,
                Stroke::new(0.7_f32, p.border_subtle),
            );
        }
        LinearDark => {
            let cap = Rect::from_center_size(center, vec2(8.0, 14.0));
            painter.add(shadow(0.0, 6.0, accent.gamma_multiply(0.36)).as_shape(cap, 2.0));
            painter.rect(cap, 2.0, p.info_soft, Stroke::new(1.0_f32, accent));
        }
        OrientalInk => {
            let seal = Rect::from_center_size(center, vec2(9.0, 11.0));
            painter.rect(seal, 1.0, accent, Stroke::new(0.8_f32, p.surface));
        }
    }
    focus_ring(painter, rect, p.control_radius, p.accent, &response);
}

pub(super) fn text_field(edit: TextEdit<'_>) -> impl egui::Widget + '_ {
    move |ui: &mut egui::Ui| {
        let p = fluent_palette(ui);
        let previous_fill = ui.visuals().extreme_bg_color;
        if p.style == TactileIndustrial {
            ui.visuals_mut().extreme_bg_color = p.control_bg;
        }
        let response = ui.add(edit);
        ui.visuals_mut().extreme_bg_color = previous_fill;
        response
    }
}

pub(in super::super) trait SettingsComboBoxExt {
    fn show_settings<R>(
        self,
        ui: &mut egui::Ui,
        menu: impl FnOnce(&mut egui::Ui) -> R,
    ) -> egui::InnerResponse<Option<R>>;
}

impl SettingsComboBoxExt for ComboBox {
    fn show_settings<R>(
        self,
        ui: &mut egui::Ui,
        menu: impl FnOnce(&mut egui::Ui) -> R,
    ) -> egui::InnerResponse<Option<R>> {
        self.show_ui(ui, menu)
    }
}

pub(super) fn header_frame(p: FluentPalette) -> egui::Frame {
    let frame = egui::Frame::none().inner_margin(egui::Margin::symmetric(10.0, 6.0));
    match p.style {
        TactileIndustrial => frame
            .fill(p.surface_alt)
            .rounding(p.control_radius)
            .stroke(Stroke::new(1.0_f32, p.border_subtle)),
        Win11Mica => egui::Frame::none(),
        MacosBento => frame
            .fill(p.surface)
            .rounding(p.card_radius)
            .stroke(Stroke::new(1.0_f32, p.border_subtle))
            .shadow(shadow(2.0, 8.0, p.shadow_color)),
        LinearDark => frame
            .fill(p.surface)
            .rounding(p.control_radius)
            .stroke(Stroke::new(1.0_f32, p.border)),
        OrientalInk => frame
            .fill(p.surface_alt)
            .rounding(p.control_radius)
            .stroke(Stroke::new(1.0_f32, p.border)),
    }
}

pub(super) fn page_title(ui: &mut egui::Ui, section: SettingsSection, p: FluentPalette) {
    let color = match p.style {
        TactileIndustrial => {
            let (bar, _) = ui.allocate_exact_size(vec2(5.0, 18.0), Sense::hover());
            let mark = Rect::from_center_size(bar.center(), vec2(3.0, 16.0));
            ui.painter().rect_filled(mark, 1.5, p.accent);
            p.text
        }
        LinearDark => {
            ui.label(RichText::new(">").monospace().strong().color(p.accent));
            p.text
        }
        OrientalInk => {
            indicator(ui, p.accent, false);
            p.text
        }
        _ => p.text,
    };
    let size = match p.style {
        MacosBento => 23.0,
        LinearDark => 18.0,
        _ => SETTINGS_FONT_PAGE_TITLE,
    };
    ui.label(
        RichText::new(section.label())
            .strong()
            .size(size)
            .color(color),
    )
    .on_hover_text(section.hint());
}

/// Outer frame for the bottom action panel.
/// Always opaque edge-to-edge with zero outer_margin and no outer window stroke
/// so clear_color never leaks through rounded corners or margins on any style.
pub(super) fn footer_outer_frame(p: FluentPalette) -> egui::Frame {
    match p.style {
        MacosBento => egui::Frame::none()
            .fill(p.app_bg)
            // The capsule shadow extends seven points below its frame.
            .inner_margin(egui::Margin::symmetric(10.0, 8.0)),
        LinearDark => egui::Frame::none()
            .fill(p.app_bg)
            .inner_margin(egui::Margin::symmetric(16.0, 8.0)),
        OrientalInk => egui::Frame::none()
            .fill(p.surface_alt)
            .inner_margin(egui::Margin::symmetric(16.0, 8.0)),
        TactileIndustrial | Win11Mica => egui::Frame::none()
            .fill(p.command_bar)
            .inner_margin(egui::Margin::symmetric(16.0, 8.0)),
    }
}

pub(super) fn show_footer_container(
    ui: &mut egui::Ui,
    p: FluentPalette,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    let panel_rect = ui.clip_rect();
    match p.style {
        MacosBento => {
            egui::Frame::none()
                .fill(p.command_bar)
                .stroke(Stroke::new(1.0_f32, p.border_subtle))
                .rounding(p.card_radius)
                .shadow(shadow(2.0, 10.0, p.shadow_color))
                .inner_margin(egui::Margin::symmetric(14.0, 6.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    add_contents(ui);
                });
        }
        _ => {
            let border_color = match p.style {
                Win11Mica => p.border_subtle,
                _ => p.border,
            };
            let y = ui.painter().round_to_pixel_center(panel_rect.top() + 0.5);
            ui.painter()
                .hline(panel_rect.x_range(), y, Stroke::new(1.0_f32, border_color));
            add_contents(ui);
        }
    }
}

pub(super) fn footer_readout(
    ui: &mut egui::Ui,
    p: FluentPalette,
    text: &str,
    color: Color32,
    dirty: bool,
) {
    match p.style {
        TactileIndustrial => {
            let frame = egui::Frame::none()
                .fill(p.surface_alt)
                .stroke(Stroke::new(1.0_f32, p.border_subtle))
                .rounding(p.control_radius)
                .inner_margin(egui::Margin::symmetric(8.0, 4.0));
            let width = (ui.available_width() - frame.total_margin().sum().x).max(1.0);
            frame.show(ui, |ui| {
                ui.set_width(width);
                ui.horizontal_top(|ui| {
                    let lamp = if dirty { p.accent } else { p.success };
                    status_indicator(ui, lamp);
                    ui.label(
                        RichText::new(if dirty { "待保存" } else { "已同步" })
                            .strong()
                            .size(12.0)
                            .color(lamp),
                    );
                    footer_status(ui, text, color, false);
                });
            });
        }
        LinearDark | OrientalInk => {
            ui.horizontal_top(|ui| {
                if p.style == LinearDark {
                    ui.label(RichText::new(">").monospace().strong().color(p.accent));
                } else {
                    egui::Frame::none()
                        .fill(p.accent)
                        .rounding(1.5)
                        .inner_margin(egui::Margin::symmetric(4.0, 1.0))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(if dirty { "待存" } else { "本机" })
                                    .size(10.5)
                                    .color(p.accent_text),
                            );
                        });
                }
                footer_status(ui, text, color, p.style == LinearDark);
            });
        }
        _ => footer_status(ui, text, color, false),
    }
}
