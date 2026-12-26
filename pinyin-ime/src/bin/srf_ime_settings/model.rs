use super::*;

pub(crate) const DEFAULT_CANDIDATE_FONT_FAMILY: &str = "Microsoft YaHei";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SettingsSection {
    Input,
    DoublePinyin,
    Appearance,
    Lexicon,
    Learning,
    Hotkeys,
    Screenshot,
    Ocr,
    Clipboard,
    Translation,
    Handwrite,
    Diagnostics,
    Tools,
    Compatibility,
    System,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AppearanceSettingsPage {
    Layout,
    Theme,
    Advanced,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LexiconSettingsPage {
    Learning,
    User,
    Extensions,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ToolSettingsPage {
    Clipboard,
    Screenshot,
    Ocr,
    Translation,
    Handwrite,
    Commands,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SystemSettingsPage {
    General,
    About,
    Privacy,
    Diagnostics,
    Advanced,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SettingsIcon {
    Input,
    DoublePinyin,
    Appearance,
    Lexicon,
    Learning,
    Hotkeys,
    Screenshot,
    Ocr,
    Clipboard,
    Translation,
    Handwrite,
    Tools,
    Compatibility,
    Diagnostics,
    System,
}

impl SettingsSection {
    pub(crate) const ALL: [Self; 15] = [
        Self::Input,
        Self::DoublePinyin,
        Self::Appearance,
        Self::Hotkeys,
        Self::Lexicon,
        Self::Learning,
        Self::Screenshot,
        Self::Ocr,
        Self::Clipboard,
        Self::Translation,
        Self::Handwrite,
        Self::Tools,
        Self::Compatibility,
        Self::Diagnostics,
        Self::System,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Input => "常规输入",
            Self::DoublePinyin => "双拼设置",
            Self::Appearance => "外观",
            Self::Lexicon => "扩展词库",
            Self::Learning => "个人词库",
            Self::Hotkeys => "快捷键",
            Self::Screenshot => "截图",
            Self::Ocr => "OCR",
            Self::Clipboard => "剪贴板",
            Self::Translation => "翻译",
            Self::Handwrite => "手写",
            Self::Diagnostics => "性能与日志",
            Self::Tools => "命令与符号",
            Self::Compatibility => "应用兼容",
            Self::System => "系统与维护",
        }
    }

    pub(crate) fn icon(self) -> SettingsIcon {
        match self {
            Self::Input => SettingsIcon::Input,
            Self::DoublePinyin => SettingsIcon::DoublePinyin,
            Self::Appearance => SettingsIcon::Appearance,
            Self::Lexicon => SettingsIcon::Lexicon,
            Self::Learning => SettingsIcon::Learning,
            Self::Hotkeys => SettingsIcon::Hotkeys,
            Self::Screenshot => SettingsIcon::Screenshot,
            Self::Ocr => SettingsIcon::Ocr,
            Self::Clipboard => SettingsIcon::Clipboard,
            Self::Translation => SettingsIcon::Translation,
            Self::Handwrite => SettingsIcon::Handwrite,
            Self::Tools => SettingsIcon::Tools,
            Self::Diagnostics => SettingsIcon::Diagnostics,
            Self::Compatibility => SettingsIcon::Compatibility,
            Self::System => SettingsIcon::System,
        }
    }

    pub(crate) fn hint(self) -> &'static str {
        match self {
            Self::Input => "全拼、简拼、模糊音、标点和输入习惯。",
            Self::DoublePinyin => "双拼方案、输入模式、键位图与编码反查。",
            Self::Appearance => "布局与显示、字体与主题、高级标记；页内实时预览。",
            Self::Lexicon => "搜索、启用、导入扩展词库，查看词条数量和来源。",
            Self::Learning => "学习策略、用户词条、自定义短语和永远不学的词。",
            Self::Hotkeys => "切换、翻页和功能快捷键。",
            Self::Screenshot => "截图范围、确认方式、保存目录和图片格式。",
            Self::Ocr => "本地文字识别、结果操作、速度和 OCR 截图保存。",
            Self::Clipboard => "剪贴板采集、历史上限、固定条目和来源记录。",
            Self::Translation => "翻译工具路径、目标语言、译文操作和联动检测。",
            Self::Handwrite => "打开独立手写查字窗口，复制或粘贴识别结果。",
            Self::Diagnostics => "运行状态、输入延迟、日志级别、清理与导出。",
            Self::Tools => "VV 直输命令、符号和 Emoji。",
            Self::Compatibility => "全屏和应用规则。",
            Self::System => "常规、隐私与数据、高级调优和版本信息。",
        }
    }

    pub(crate) fn nav_group(self) -> &'static str {
        match self {
            Self::Input | Self::DoublePinyin | Self::Appearance | Self::Hotkeys => "输入设置",
            Self::Lexicon | Self::Learning => "词库管理",
            Self::Screenshot
            | Self::Ocr
            | Self::Clipboard
            | Self::Translation
            | Self::Handwrite
            | Self::Tools => "实用工具",
            Self::Compatibility | Self::Diagnostics | Self::System => "系统设置",
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct SkinPreview {
    pub(crate) key: String,
    pub(crate) display_name: String,
    pub(crate) window_bg: String,
    pub(crate) header_bg: String,
    pub(crate) border: String,
    pub(crate) divider: String,
    pub(crate) selected_bg: String,
    pub(crate) selected_border: String,
    pub(crate) selected_indicator: String,
    pub(crate) text: String,
    pub(crate) muted_text: String,
    pub(crate) selected_text: String,
    pub(crate) selected_muted_text: String,
    pub(crate) chip_bg: String,
    pub(crate) chip_border: String,
    pub(crate) chip_text: String,
    pub(crate) corner_radius: Option<f32>,
    pub(crate) row_corner_radius: Option<f32>,
    pub(crate) shadow_enabled: bool,
    pub(crate) outer_pad_x: Option<f32>,
    pub(crate) item_pad_x: Option<f32>,
    pub(crate) label_gap: Option<f32>,
    pub(crate) outer_pad_y: Option<f32>,
    pub(crate) header_pad_y: Option<f32>,
    pub(crate) header_gap: Option<f32>,
    pub(crate) item_gap: Option<f32>,
    pub(crate) item_pad_y: Option<f32>,
    pub(crate) label_width: Option<f32>,
    pub(crate) comment_gap: Option<f32>,
}

#[derive(Clone, PartialEq)]
pub(crate) struct SettingsModel {
    pub(crate) default_ascii: bool,
    pub(crate) global_ascii: bool,
    pub(crate) remember_app_mode: bool,
    pub(crate) undo_candidate: bool,
    pub(crate) default_full_shape: bool,
    pub(crate) default_chinese_punct: bool,
    pub(crate) curly_punct: bool,
    pub(crate) auto_pair_punct: bool,
    pub(crate) number_fullwidth: bool,
    pub(crate) symbol_fullwidth: bool,
    pub(crate) chinese_halfwidth: bool,
    pub(crate) shift_symbol_temporary_ascii: bool,
    pub(crate) date_auto_format: bool,
    pub(crate) english_word_input: bool,
    pub(crate) traditional_output: bool,
    pub(crate) default_fuzzy_pinyin: bool,
    pub(crate) fuzzy_zh_z: bool,
    pub(crate) fuzzy_ch_c: bool,
    pub(crate) fuzzy_sh_s: bool,
    pub(crate) fuzzy_n_l: bool,
    pub(crate) fuzzy_f_h: bool,
    pub(crate) fuzzy_an_ang: bool,
    pub(crate) fuzzy_en_eng: bool,
    pub(crate) fuzzy_in_ing: bool,
    pub(crate) default_double_pinyin: bool,
    pub(crate) double_pinyin_mode: String,
    pub(crate) double_pinyin_display: String,
    pub(crate) double_pinyin_custom: String,
    pub(crate) double_pinyin_full: bool,
    pub(crate) double_pinyin_abbrev: bool,
    pub(crate) double_pinyin_correction: bool,
    pub(crate) double_pinyin_preview: bool,
    pub(crate) double_pinyin_schema: String,
    pub(crate) jianpin: bool,
    pub(crate) mixed_pinyin: bool,
    pub(crate) mixed_pinyin_aggressive: bool,
    pub(crate) learning_sensitivity: String,
    pub(crate) user_hotword_boost: String,
    pub(crate) v_assist: bool,
    pub(crate) symbol_toolbox: bool,
    pub(crate) emoji_input: bool,
    pub(crate) u_mode: bool,
    pub(crate) custom_shortcuts: String,
    pub(crate) show_status_notifications: bool,
    pub(crate) retry_on_failure: bool,
    pub(crate) correction: CorrectionPrefs,
    pub(crate) show_corrected_reading: bool,
    pub(crate) inline_preedit: bool,
    pub(crate) enhanced_position: bool,
    pub(crate) paging_on_scroll: bool,
    pub(crate) candidate_page_size: usize,
    pub(crate) candidate_horizontal: bool,
    pub(crate) candidate_horizontal_count: usize,
    pub(crate) candidate_horizontal_compact: bool,
    pub(crate) candidate_font_size: usize,
    pub(crate) candidate_opacity: usize,
    pub(crate) candidate_corner_radius: usize,
    pub(crate) candidate_shadow: bool,
    pub(crate) candidate_reduce_motion: bool,
    pub(crate) candidate_font_weight: usize,
    pub(crate) candidate_selected_font_weight: usize,
    pub(crate) candidate_label_font_weight: usize,
    pub(crate) candidate_chip_font_weight: usize,
    pub(crate) candidate_font_file: String,
    pub(crate) candidate_skin_file: String,
    pub(crate) theme: String,
    pub(crate) candidate_material: String,
    pub(crate) candidate_density: String,
    pub(crate) candidate_layout_variant: String,
    pub(crate) candidate_vertical_layout_variant: String,
    pub(crate) candidate_horizontal_layout_variant: String,
    pub(crate) candidate_topmost: bool,
    pub(crate) show_candidate_reading: bool,
    pub(crate) show_candidate_score: bool,
    pub(crate) highlight_typo_candidates: bool,
    pub(crate) show_candidate_source: bool,
    pub(crate) show_mode_in_candidate_header: bool,
    pub(crate) candidate_abbreviate_length: usize,
    pub(crate) cn_en_hotkey: String,
    pub(crate) full_shape_hotkey: bool,
    pub(crate) punct_hotkey: bool,
    pub(crate) fuzzy_hotkey: bool,
    pub(crate) double_pinyin_hotkey: bool,
    pub(crate) shift_tap_hotkey: bool,
    pub(crate) candidate_number_select: bool,
    pub(crate) candidate_left_click: bool,
    pub(crate) candidate_right_click: bool,
    pub(crate) page_minus_equal: bool,
    pub(crate) page_comma_period: bool,
    pub(crate) page_pgup_pgdn: bool,
    pub(crate) screenshot_hotkey: String,
    pub(crate) screenshot_auto_save: bool,
    pub(crate) screenshot_copy_after_capture: bool,
    pub(crate) screenshot_ocr_after_capture: bool,
    pub(crate) screenshot_translate_after_capture: bool,
    pub(crate) screenshot_save_dir: String,
    pub(crate) screenshot_silent_copy_enabled: bool,
    pub(crate) screenshot_silent_copy_dir: String,
    pub(crate) screenshot_name_pattern: String,
    pub(crate) screenshot_date_subdirs: bool,
    pub(crate) screenshot_conflict_strategy: String,
    pub(crate) screenshot_format: String,
    pub(crate) screenshot_mode: String,
    pub(crate) screenshot_confirm_on_release: bool,
    pub(crate) screenshot_show_instructions: bool,
    pub(crate) screenshot_show_quick_actions: bool,
    pub(crate) screenshot_show_result_window: bool,
    pub(crate) clipboard_hotkey: String,
    pub(crate) settings_hotkey: String,
    pub(crate) handwrite_hotkey: String,
    pub(crate) ocr_hotkey: String,
    pub(crate) ocr_translate_hotkey: String,
    pub(crate) ocr_result_action: String,
    pub(crate) ocr_language: String,
    pub(crate) ocr_prewarm: bool,
    pub(crate) ocr_keep_alive: bool,
    pub(crate) ocr_profile: String,
    pub(crate) ocr_translate_keep_window: bool,
    pub(crate) ocr_screenshot_auto_save: bool,
    pub(crate) ocr_screenshot_save_dir: String,
    pub(crate) ocr_screenshot_name_pattern: String,
    pub(crate) wintranslator_path: String,
    pub(crate) translate_result_action: String,
    pub(crate) translate_target_language: String,
    pub(crate) translate_hotkey: String,
    pub(crate) traditional_hotkey: String,
    pub(crate) game_mode_hotkey: String,
    pub(crate) temporary_ascii_hotkey: String,
    pub(crate) clipboard_background_enabled: bool,
    pub(crate) clipboard_max_history_items: usize,
    pub(crate) clipboard_max_pinned_items: usize,
    pub(crate) clipboard_max_text_utf16_units: usize,
    pub(crate) clipboard_max_age_days: usize,
    pub(crate) clipboard_candidate_preview_enabled: bool,
    pub(crate) clipboard_record_source_app: bool,
    pub(crate) clipboard_pinned_respects_max_age: bool,
    pub(crate) game_input_mode: String,
    pub(crate) game_chat: GameChatOptions,
    pub(crate) fullscreen_detection: bool,
    pub(crate) fullscreen_policy: String,
    pub(crate) commit_transport: String,
    pub(crate) game_block_ime_hotkeys: bool,
    pub(crate) game_block_tool_hotkeys: bool,
    pub(crate) builtin_game_list: bool,
    pub(crate) auto_suggest_app_options: bool,
    pub(crate) game_processes: String,
    pub(crate) privacy_enabled: bool,
    pub(crate) privacy_never_learn_processes: String,
    pub(crate) privacy_never_clipboard_processes: String,
    pub(crate) privacy_never_candidate_processes: String,
    pub(crate) app_rules: String,
    pub(crate) compat_rules: Vec<CompatRule>,
    pub(crate) show_notifications: String,
    pub(crate) show_notifications_time: usize,
    pub(crate) log_level: String,
    pub(crate) w_single_lm: f64,
    pub(crate) w_phrase_path: f64,
    pub(crate) lm_single_scale: f64,
    pub(crate) prefix_cache_capacity: usize,
    pub(crate) final_lookup_cache_capacity: usize,
    pub(crate) short_lookup_cache_capacity: usize,
    pub(crate) long_lookup_soft_budget_ms: usize,
    pub(crate) long_lookup_min_first_batch_candidates: usize,
    pub(crate) lexicon_tags: BTreeMap<String, bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CompatRulePolicy {
    Global,
    ShowUi,
    Ascii,
    HideUi,
    DisableTopmost,
    DisableInlinePreedit,
    DisableEnhancedPosition,
    FocusStrict,
    FocusWindow,
}

impl CompatRulePolicy {
    pub(crate) const ALL: [Self; 9] = [
        Self::Global,
        Self::ShowUi,
        Self::Ascii,
        Self::HideUi,
        Self::DisableTopmost,
        Self::DisableInlinePreedit,
        Self::DisableEnhancedPosition,
        Self::FocusStrict,
        Self::FocusWindow,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::ShowUi => "显示候选栏",
            Self::Global => "使用全局策略",
            Self::Ascii => "强制英文模式",
            Self::HideUi => "隐藏候选界面",
            Self::DisableTopmost => "禁用置顶",
            Self::DisableInlinePreedit => "禁用内嵌预编辑",
            Self::DisableEnhancedPosition => "关闭增强定位",
            Self::FocusStrict => "焦点严格定位",
            Self::FocusWindow => "窗口兜底定位",
        }
    }

    pub(crate) fn config_name(self) -> &'static str {
        match self {
            Self::ShowUi => "show_ui",
            Self::Global => "global",
            Self::Ascii => "ascii",
            Self::HideUi => "hide_ui",
            Self::DisableTopmost => "topmost_off",
            Self::DisableInlinePreedit => "inline_off",
            Self::DisableEnhancedPosition => "position_off",
            Self::FocusStrict => "focus_strict",
            Self::FocusWindow => "focus_window",
        }
    }

    pub(crate) fn from_config_name(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "show_ui" | "show-ui" | "show" | "overlay" | "candidate_ui" => Self::ShowUi,
            "ascii" | "ascii_mode" => Self::Ascii,
            "hide" | "hide_ui" => Self::HideUi,
            "topmost_off" | "candidate_topmost_off" => Self::DisableTopmost,
            "inline_off" | "inline_preedit_off" => Self::DisableInlinePreedit,
            "position_off" | "enhanced_position_off" => Self::DisableEnhancedPosition,
            "focus_strict" | "strict_focus" | "strict" => Self::FocusStrict,
            "focus_window" | "window_focus" | "window" => Self::FocusWindow,
            _ => Self::Global,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GameChatOptions {
    pub(crate) enter_behavior: String,
    pub(crate) enter_select_candidate: String,
    pub(crate) auto_uia: String,
    pub(crate) status_indicator: String,
    pub(crate) left_shift: String,
    pub(crate) right_shift: String,
    pub(crate) status_duration_ms: u32,
    pub(crate) status_scale_percent: u32,
    pub(crate) open_key: String,
    pub(crate) close_key: String,
    pub(crate) force_ui: bool,
    pub(crate) tested_display_mode: String,
    pub(crate) tested_game_version: String,
    pub(crate) tested_input: bool,
    pub(crate) tested_candidate: bool,
    pub(crate) tested_commit: bool,
    pub(crate) tested_exit: bool,
}

impl Default for GameChatOptions {
    fn default() -> Self {
        Self {
            enter_behavior: "auto".to_string(),
            enter_select_candidate: "1".to_string(),
            auto_uia: "1".to_string(),
            status_indicator: "0".to_string(),
            left_shift: "chat".to_string(),
            right_shift: "chat".to_string(),
            status_duration_ms: 1600,
            status_scale_percent: 100,
            open_key: "off".to_string(),
            close_key: "Escape".to_string(),
            force_ui: false,
            tested_display_mode: "unverified".to_string(),
            tested_game_version: String::new(),
            tested_input: false,
            tested_candidate: false,
            tested_commit: false,
            tested_exit: false,
        }
    }
}

impl GameChatOptions {
    pub(crate) fn inherited() -> Self {
        Self {
            enter_behavior: "inherit".to_string(),
            enter_select_candidate: "inherit".to_string(),
            auto_uia: "inherit".to_string(),
            status_indicator: "inherit".to_string(),
            left_shift: "inherit".to_string(),
            right_shift: "inherit".to_string(),
            ..Self::default()
        }
    }
    pub(crate) fn reset_test_results(&mut self) {
        self.tested_input = false;
        self.tested_candidate = false;
        self.tested_commit = false;
        self.tested_exit = false;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CompatRule {
    pub(crate) enabled: bool,
    pub(crate) process: String,
    pub(crate) policy: CompatRulePolicy,
    pub(crate) commit_transport: String,
    pub(crate) game_input_mode: String,
    pub(crate) game_chat: GameChatOptions,
    pub(crate) game_profile: bool,
    pub(crate) overlay_anchor: String,
    pub(crate) overlay_offset_x: i32,
    pub(crate) overlay_offset_y: i32,
    pub(crate) overlay_scale_percent: usize,
    pub(crate) overlay_monitor: String,
    pub(crate) overlay_backend: String,
}

pub(crate) fn invalidate_changed_game_test_results(
    before: &SettingsModel,
    after: &mut SettingsModel,
) {
    for rule in &mut after.compat_rules {
        let previous = before
            .compat_rules
            .iter()
            .find(|old| old.process.eq_ignore_ascii_case(&rule.process));
        let Some(old) = previous else { continue };
        let old_chat = &old.game_chat;
        let chat = &rule.game_chat;
        let identity_changed = old_chat.tested_display_mode != chat.tested_display_mode
            || old_chat.tested_game_version != chat.tested_game_version;
        let input_changed = identity_changed
            || old.enabled != rule.enabled
            || old.policy != rule.policy
            || old.game_profile != rule.game_profile
            || old.game_input_mode != rule.game_input_mode
            || old_chat.open_key != chat.open_key
            || old_chat.auto_uia != chat.auto_uia
            || old_chat.left_shift != chat.left_shift
            || old_chat.right_shift != chat.right_shift
            || before.game_mode_hotkey != after.game_mode_hotkey
            || (rule.game_input_mode == "inherit"
                && before.game_input_mode != after.game_input_mode)
            || (chat.auto_uia == "inherit"
                && before.game_chat.auto_uia != after.game_chat.auto_uia)
            || (chat.left_shift == "inherit"
                && before.game_chat.left_shift != after.game_chat.left_shift)
            || (chat.right_shift == "inherit"
                && before.game_chat.right_shift != after.game_chat.right_shift);
        let candidate_changed = input_changed
            || old_chat.force_ui != chat.force_ui
            || old.overlay_anchor != rule.overlay_anchor
            || old.overlay_offset_x != rule.overlay_offset_x
            || old.overlay_offset_y != rule.overlay_offset_y
            || old.overlay_scale_percent != rule.overlay_scale_percent
            || old.overlay_monitor != rule.overlay_monitor
            || old.overlay_backend != rule.overlay_backend;
        let commit_changed = input_changed
            || old_chat.enter_select_candidate != chat.enter_select_candidate
            || (chat.enter_select_candidate == "inherit"
                && before.game_chat.enter_select_candidate
                    != after.game_chat.enter_select_candidate)
            || old.commit_transport != rule.commit_transport
            || (rule.commit_transport == "global"
                && before.commit_transport != after.commit_transport);
        let exit_changed = input_changed
            || commit_changed
            || old_chat.close_key != chat.close_key
            || old_chat.enter_behavior != chat.enter_behavior
            || (chat.enter_behavior == "inherit"
                && before.game_chat.enter_behavior != after.game_chat.enter_behavior);
        if input_changed {
            rule.game_chat.tested_input = false;
        }
        if candidate_changed {
            rule.game_chat.tested_candidate = false;
        }
        if commit_changed {
            rule.game_chat.tested_commit = false;
        }
        if exit_changed {
            rule.game_chat.tested_exit = false;
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum GameTestStep {
    Prepare,
    InputActivation,
    CandidateVisibility,
    Position,
    Commit,
    ExitAndRestore,
}

#[derive(Clone)]
pub(crate) struct GameTestWizard {
    pub(crate) process: String,
    pub(crate) title: String,
    pub(crate) step: GameTestStep,
    pub(crate) field_purpose: GameFieldPurpose,
    pub(crate) field_enter: GameFieldEnter,
}

// IDs form the registry contract with game_input_policy.h.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum GameFieldPurpose {
    Chat = 1,
    Search = 2,
    Rename = 3,
    Multiline = 4,
    Other = 5,
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum GameFieldEnter {
    Inherit = 0,
    Close = 1,
    Stay = 2,
}

impl GameFieldPurpose {
    pub(crate) fn default_enter(self) -> GameFieldEnter {
        match self {
            Self::Chat | Self::Other => GameFieldEnter::Inherit,
            Self::Search | Self::Multiline => GameFieldEnter::Stay,
            Self::Rename => GameFieldEnter::Close,
        }
    }

    pub(crate) fn learn_request(self, enter: GameFieldEnter, until: u64) -> u64 {
        (until << 8) | ((enter as u64) << 4) | self as u64
    }
}

#[derive(Clone, Default)]
pub(crate) struct ProcessSuggestion {
    pub(crate) name: String,
    pub(crate) title: String,
    pub(crate) foreground: bool,
    pub(crate) fullscreen: bool,
}

impl Default for SettingsModel {
    fn default() -> Self {
        Self {
            default_ascii: false,
            global_ascii: false,
            remember_app_mode: false,
            undo_candidate: true,
            default_full_shape: false,
            default_chinese_punct: true,
            curly_punct: true,
            auto_pair_punct: true,
            number_fullwidth: false,
            symbol_fullwidth: false,
            chinese_halfwidth: false,
            shift_symbol_temporary_ascii: false,
            date_auto_format: true,
            english_word_input: false,
            traditional_output: false,
            default_fuzzy_pinyin: false,
            fuzzy_zh_z: true,
            fuzzy_ch_c: true,
            fuzzy_sh_s: true,
            fuzzy_n_l: true,
            fuzzy_f_h: true,
            fuzzy_an_ang: true,
            fuzzy_en_eng: true,
            fuzzy_in_ing: true,
            default_double_pinyin: false,
            double_pinyin_mode: "smart".into(),
            double_pinyin_display: "both".into(),
            double_pinyin_custom: "".into(),
            double_pinyin_full: true,
            double_pinyin_abbrev: true,
            double_pinyin_correction: true,
            double_pinyin_preview: true,
            double_pinyin_schema: "builtin".to_string(),
            jianpin: true,
            mixed_pinyin: true,
            mixed_pinyin_aggressive: false,
            learning_sensitivity: schema_default::LEARNING_SENSITIVITY.to_string(),
            user_hotword_boost: schema_default::USER_HOTWORD_BOOST.to_string(),
            v_assist: true,
            symbol_toolbox: true,
            emoji_input: true,
            u_mode: false,
            custom_shortcuts: String::new(),
            show_status_notifications: true,
            retry_on_failure: true,
            correction: CorrectionPrefs::default(),
            show_corrected_reading: false,
            inline_preedit: true,
            enhanced_position: true,
            paging_on_scroll: true,
            candidate_page_size: 9,
            candidate_horizontal: true,
            candidate_horizontal_count: 5,
            candidate_horizontal_compact: true,
            candidate_font_size: 16,
            candidate_opacity: 100,
            candidate_corner_radius: 0,
            candidate_shadow: true,
            candidate_reduce_motion: false,
            candidate_font_weight: 500,
            candidate_selected_font_weight: 600,
            candidate_label_font_weight: 600,
            candidate_chip_font_weight: 500,
            candidate_font_file: DEFAULT_CANDIDATE_FONT_FAMILY.to_owned(),
            candidate_skin_file: schema_default::CANDIDATE_SKIN_FILE.to_string(),
            theme: schema_default::THEME.to_string(),
            candidate_material: schema_default::CANDIDATE_MATERIAL.to_string(),
            candidate_density: schema_default::CANDIDATE_DENSITY.to_string(),
            candidate_layout_variant: schema_default::CANDIDATE_LAYOUT_VARIANT.to_string(),
            candidate_vertical_layout_variant: schema_default::CANDIDATE_LAYOUT_VARIANT.to_string(),
            candidate_horizontal_layout_variant:
                schema_default::CANDIDATE_HORIZONTAL_LAYOUT_VARIANT.to_string(),
            candidate_topmost: true,
            show_candidate_reading: false,
            show_candidate_score: false,
            highlight_typo_candidates: true,
            show_candidate_source: false,
            show_mode_in_candidate_header: false,
            candidate_abbreviate_length: 64,
            cn_en_hotkey: "none".to_string(),
            full_shape_hotkey: false,
            punct_hotkey: false,
            fuzzy_hotkey: false,
            double_pinyin_hotkey: false,
            shift_tap_hotkey: true,
            candidate_number_select: true,
            candidate_left_click: true,
            candidate_right_click: true,
            page_minus_equal: true,
            page_comma_period: true,
            page_pgup_pgdn: true,
            screenshot_hotkey: "Ctrl+Shift+Z".to_string(),
            screenshot_auto_save: true,
            screenshot_copy_after_capture: true,
            // A regular screenshot must remain a regular screenshot. OCR is
            // available through its dedicated action/hotkey or by explicitly
            // enabling the post-capture option in settings.
            screenshot_ocr_after_capture: false,
            screenshot_translate_after_capture: false,
            screenshot_save_dir: String::new(),
            screenshot_silent_copy_enabled: true,
            screenshot_silent_copy_dir: String::new(),
            screenshot_name_pattern: "{timestamp}".to_string(),
            screenshot_date_subdirs: false,
            screenshot_conflict_strategy: "increment".to_string(),
            screenshot_format: "png".to_string(),
            screenshot_mode: "manual_region".to_string(),
            screenshot_confirm_on_release: true,
            screenshot_show_instructions: true,
            screenshot_show_quick_actions: true,
            screenshot_show_result_window: false,
            clipboard_hotkey: "off".to_string(),
            settings_hotkey: "off".to_string(),
            handwrite_hotkey: "off".to_string(),
            ocr_hotkey: "off".to_string(),
            ocr_translate_hotkey: "off".to_string(),
            ocr_result_action: "show".to_string(),
            ocr_language: "zh".to_string(),
            ocr_prewarm: false,
            ocr_keep_alive: true,
            ocr_profile: "balanced".to_string(),
            ocr_translate_keep_window: true,
            ocr_screenshot_auto_save: true,
            ocr_screenshot_save_dir: String::new(),
            ocr_screenshot_name_pattern: "ocr-{datetime}".to_string(),
            wintranslator_path: String::new(),
            translate_result_action: "show".to_string(),
            translate_target_language: "auto-opposite".into(),
            translate_hotkey: "off".to_string(),
            traditional_hotkey: "off".to_string(),
            game_mode_hotkey: "Ctrl+Shift+Alt+G".to_string(),
            temporary_ascii_hotkey: "off".to_string(),
            clipboard_background_enabled: false,
            clipboard_max_history_items: 60,
            clipboard_max_pinned_items: 24,
            clipboard_max_text_utf16_units: 1_000_000,
            clipboard_max_age_days: 0,
            clipboard_candidate_preview_enabled: false,
            clipboard_record_source_app: false,
            clipboard_pinned_respects_max_age: true,
            game_input_mode: schema_default::GAME_INPUT_MODE.to_string(),
            game_chat: GameChatOptions::default(),
            fullscreen_detection: true,
            fullscreen_policy: schema_default::FULLSCREEN_POLICY.to_string(),
            commit_transport: schema_default::COMMIT_TRANSPORT.to_string(),
            game_block_ime_hotkeys: true,
            game_block_tool_hotkeys: true,
            builtin_game_list: true,
            auto_suggest_app_options: true,
            game_processes: String::new(),
            privacy_enabled: false,
            privacy_never_learn_processes: String::new(),
            privacy_never_clipboard_processes: String::new(),
            privacy_never_candidate_processes: String::new(),
            app_rules: String::new(),
            compat_rules: Vec::new(),
            show_notifications: "true".to_string(),
            show_notifications_time: 1200,
            log_level: "error".to_string(),
            w_single_lm: 0.82,
            w_phrase_path: 0.16,
            lm_single_scale: 3.35,
            prefix_cache_capacity: schema_default::PREFIX_CACHE_CAPACITY,
            final_lookup_cache_capacity: schema_default::FINAL_LOOKUP_CACHE_CAPACITY,
            short_lookup_cache_capacity: schema_default::SHORT_LOOKUP_CACHE_CAPACITY,
            long_lookup_soft_budget_ms: schema_default::LONG_LOOKUP_SOFT_BUDGET_MS,
            long_lookup_min_first_batch_candidates:
                schema_default::LONG_LOOKUP_MIN_FIRST_BATCH_CANDIDATES,
            lexicon_tags: BTreeMap::new(),
        }
    }
}
