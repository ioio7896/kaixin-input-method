//! Settings page controls.
use super::*;

pub(super) fn advanced_rank_ui(ui: &mut egui::Ui, app: &mut SettingsApp) {
    let defaults = SettingsModel::default();
    let customized = app.model.w_single_lm != defaults.w_single_lm
        || app.model.w_phrase_path != defaults.w_phrase_path
        || app.model.lm_single_scale != defaults.lm_single_scale;
    section_panel(ui, "候选排序权重", |ui| {
        ui.horizontal(|ui| {
            if outline_button(ui, "恢复排序推荐").clicked() {
                app.reset_rank_defaults();
            }
            status_badge(
                ui,
                if customized {
                    StatusTone::Warning
                } else {
                    StatusTone::Success
                },
                if customized {
                    "已自定义"
                } else {
                    "推荐值"
                },
            );
        });
        catalog::W_SINGLE_LM.draw(ui, &mut app.model);
        catalog::W_PHRASE_PATH.draw(ui, &mut app.model);
        catalog::LM_SINGLE_SCALE.draw(ui, &mut app.model);
    });
}

pub(super) fn advanced_engine_tuning_ui(ui: &mut egui::Ui, app: &mut SettingsApp) {
    let defaults = SettingsModel::default();
    let customized = app.model.prefix_cache_capacity != defaults.prefix_cache_capacity
        || app.model.final_lookup_cache_capacity != defaults.final_lookup_cache_capacity
        || app.model.short_lookup_cache_capacity != defaults.short_lookup_cache_capacity
        || app.model.long_lookup_soft_budget_ms != defaults.long_lookup_soft_budget_ms
        || app.model.long_lookup_min_first_batch_candidates
            != defaults.long_lookup_min_first_batch_candidates;
    section_panel(ui, "引擎与缓存调优", |ui| {
        ui.horizontal(|ui| {
            if outline_button(ui, "恢复性能推荐").clicked() {
                app.reset_engine_tuning_defaults();
            }
            status_badge(
                ui,
                if customized {
                    StatusTone::Warning
                } else {
                    StatusTone::Success
                },
                if customized {
                    "已自定义"
                } else {
                    "推荐值"
                },
            );
        });
        ui.label(
            RichText::new(
                "长输入先返回首屏候选；纠错和完整重排只在首屏后继续，避免连续输入被慢路径阻塞。",
            )
            .small()
            .color(fluent_palette(ui).muted),
        );
        catalog::PREFIX_CACHE_CAPACITY.draw(ui, &mut app.model);
        catalog::FINAL_LOOKUP_CACHE_CAPACITY.draw(ui, &mut app.model);
        catalog::SHORT_LOOKUP_CACHE_CAPACITY.draw(ui, &mut app.model);
        catalog::LONG_LOOKUP_SOFT_BUDGET_MS.draw(ui, &mut app.model);
        catalog::LONG_LOOKUP_MIN_FIRST_BATCH_CANDIDATES.draw(ui, &mut app.model);
    });
}
