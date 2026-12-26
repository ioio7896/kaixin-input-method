//! Scalar controls share a descriptor across rendering, search and page resets.
//! Defaults always come from SettingsModel. Structured editors own their own reset policy.
use super::*;

#[derive(Clone, Copy)]
enum Page {
    Input,
    Layout,
    Theme,
    Advanced,
    Compatibility,
    Hotkeys,
    Screenshot,
    Ocr,
    Clipboard,
    General,
    Privacy,
    Tuning,
}

pub(super) struct Item {
    page: Page,
    path: &'static str,
    title: &'static str,
    description: &'static str,
    keywords: &'static str,
    render: fn(&mut egui::Ui, &mut SettingsModel, &Item),
    reset: fn(&mut SettingsModel, &SettingsModel),
}

impl Item {
    pub(super) fn draw(&self, ui: &mut egui::Ui, model: &mut SettingsModel) {
        if self.is_enabled(model) {
            (self.render)(ui, model, self);
        } else {
            ui.add_enabled_ui(false, |ui| (self.render)(ui, model, self));
        }
    }
    pub(super) fn is_enabled(&self, model: &SettingsModel) -> bool {
        match self.path {
            "input.default_full_shape"
            | "input.default_chinese_punct"
            | "input.curly_punct"
            | "input.number_fullwidth"
            | "input.symbol_fullwidth" => !model.chinese_halfwidth,
            "style.candidate_horizontal_count" | "style.candidate_horizontal_compact" => {
                model.candidate_horizontal
            }
            "engine.mixed_pinyin_aggressive" => model.mixed_pinyin,
            "screenshot.confirm_on_release"
            | "screenshot.show_instructions"
            | "screenshot.show_quick_actions" => model.screenshot_mode != "current_window",
            "screenshot.ocr_after_capture" => !model.screenshot_translate_after_capture,
            "style.show_corrected_reading" | "style.highlight_typo_candidates"
                if matches!(self.page, Page::Input) =>
            {
                model.correction.enabled
            }
            key if key.starts_with("correction.") => model.correction.enabled,
            key if key.starts_with("fuzzy.") => model.default_fuzzy_pinyin,
            _ => true,
        }
    }
    pub(super) fn effect(&self) -> &'static str {
        match self.page {
            Page::Layout | Page::Theme | Page::Advanced => "可临时预览，保存后应用",
            Page::Screenshot => "保存后用于下一次截图",
            Page::Ocr => "保存后用于下一次识别",
            _ => "保存后应用",
        }
    }
    pub(super) fn entry(&self) -> SettingsSearchEntry {
        use Page::*;
        let section = match self.page {
            Layout | Theme | Advanced => SettingsSection::Appearance,
            Privacy | General | Tuning => SettingsSection::System,
            Input => SettingsSection::Input,
            Compatibility => SettingsSection::Compatibility,
            Hotkeys => SettingsSection::Hotkeys,
            Screenshot => SettingsSection::Screenshot,
            Ocr => SettingsSection::Ocr,
            Clipboard => SettingsSection::Clipboard,
        };
        SettingsSearchEntry {
            section,
            title: self.title,
            hint: self.description,
            keywords: self.keywords,
            appearance_page: match self.page {
                Layout => Some(AppearanceSettingsPage::Layout),
                Theme => Some(AppearanceSettingsPage::Theme),
                Advanced => Some(AppearanceSettingsPage::Advanced),
                _ => None,
            },
            system_page: match self.page {
                General => Some(SystemSettingsPage::General),
                Privacy => Some(SystemSettingsPage::Privacy),
                Tuning => Some(SystemSettingsPage::Advanced),
                _ => None,
            },
            tool_page: match self.page {
                Screenshot => Some(ToolSettingsPage::Screenshot),
                Ocr => Some(ToolSettingsPage::Ocr),
                Clipboard => Some(ToolSettingsPage::Clipboard),
                _ => None,
            },
            lexicon_page: None,
        }
    }
    pub(super) fn path(&self) -> &'static str {
        self.path
    }
}

pub(super) fn restore(app: &mut SettingsApp, defaults: &SettingsModel) {
    for item in ITEMS {
        let target = item.entry();
        if target.section == app.active_section
            && target
                .appearance_page
                .is_none_or(|page| page == app.appearance_page)
            && target
                .system_page
                .is_none_or(|page| page == app.system_page)
        {
            (item.reset)(&mut app.model, defaults);
        }
    }
}

macro_rules! settings {
    ($($name:ident: $page:ident, $($field:ident).+, $key:literal, $title:literal, $hint:literal, $keywords:literal, $render:ident $(, $range:expr)?; )*) => {
        $(pub(super) const $name: Item = Item {
            page:Page::$page,path:$key,title:$title,description:$hint,keywords:$keywords,
            render: |ui,model,item| $render(ui,item.title,item.description,&mut model.$($field).+ $(,$range)?),
            reset: |model,defaults| model.$($field).+ = defaults.$($field).+,
        };)*
        pub(super) const ITEMS: &[Item] = &[$($name,)*];
    }
}

settings! {
    SHOW_STATUS_NOTIFICATIONS: General, show_status_notifications, "engine.show_status_notifications", "输入状态提示",
        "显示中英、全角和标点等输入状态。", "", setting_toggle;
    TRADITIONAL_OUTPUT: Input, traditional_output, "input.traditional_output", "默认繁体输出",
        "开启后候选输出为繁体；也可使用下方快捷键临时切换。", "", setting_toggle;
    W_SINGLE_LM: Tuning, w_single_lm, "rank.w_single_lm", "单字权重",
        "单字语言模型对排序的影响。", "", setting_slider_f64, 0.0..=1.0;
    W_PHRASE_PATH: Tuning, w_phrase_path, "rank.w_phrase_path", "词组权重",
        "词组路径得分对排序的影响。", "", setting_slider_f64, 0.0..=1.0;
    LM_SINGLE_SCALE: Tuning, lm_single_scale, "rank.lm_single_scale", "单字缩放",
        "放大或压低单字语言模型分值。", "", setting_slider_f64, 0.1..=30.0;
    PREFIX_CACHE_CAPACITY: Tuning, prefix_cache_capacity, "engine.prefix_cache_capacity", "前缀缓存容量",
        "影响连续输入时前缀词库查询的复用数量。", "", setting_slider_usize, 8..=512;
    FINAL_LOOKUP_CACHE_CAPACITY: Tuning, final_lookup_cache_capacity, "engine.final_lookup_cache_capacity", "最终查询缓存容量",
        "缓存完整候选基础结果；选择反馈会在命中后重新轻量应用。", "", setting_slider_usize, 8..=512;
    SHORT_LOOKUP_CACHE_CAPACITY: Tuning, short_lookup_cache_capacity, "engine.short_lookup_cache_capacity", "短输入缓存容量",
        "缓存短拼音/简拼输入结果。", "", setting_slider_usize, 8..=512;
    LONG_LOOKUP_SOFT_BUDGET_MS: Tuning, long_lookup_soft_budget_ms, "engine.long_lookup_soft_budget_ms", "长输入软预算 ms",
        "首屏候选的软时间预算；4 ms 为速度优先，调高会减少部分结果但增加首屏等待。", "", setting_slider_usize, 1..=50;
    LONG_LOOKUP_MIN_FIRST_BATCH_CANDIDATES: Tuning, long_lookup_min_first_batch_candidates, "engine.long_lookup_min_first_batch_candidates", "首批候选下限",
        "达到这个数量后才触发首屏截止；速度优先可设为 6。", "", setting_slider_usize, 1..=128;
    CANDIDATE_PAGE_SIZE: Layout, candidate_page_size, "style.candidate_page_size", "每页候选数",
        "候选窗口单页显示的候选数量。", "候选数量 houxuan", candidate_count_control, 3..=9;
    CANDIDATE_HORIZONTAL: Layout, candidate_horizontal, "style.candidate_horizontal", "排列方式",
        "选择候选词的排列方向。", "hengpai shupai 横排 竖排 横向候选栏", candidate_direction_control;
    CANDIDATE_HORIZONTAL_COUNT: Layout, candidate_horizontal_count, "style.candidate_horizontal_count", "横向候选数",
        "横排模式下每页显示的候选数量。", "每行候选数", candidate_count_control, 3..=9;
    CANDIDATE_HORIZONTAL_COMPACT: Layout, candidate_horizontal_compact, "style.candidate_horizontal_compact", "横排紧凑",
        "减少横排候选卡片间距。", "", setting_toggle;
    CANDIDATE_TOPMOST: Layout, candidate_topmost, "style.candidate_topmost", "候选窗置顶",
        "候选窗口浮在宿主应用上方。", "", setting_toggle;
    CANDIDATE_LEFT_CLICK: Layout, candidate_left_click, "input.candidate_left_click", "候选左键提交",
        "允许在候选栏用鼠标左键提交候选。", "", setting_toggle;
    CANDIDATE_RIGHT_CLICK: Layout, candidate_right_click, "input.candidate_right_click", "候选右键菜单",
        "允许在候选栏用鼠标右键打开固定菜单。", "", setting_toggle;
    PAGING_ON_SCROLL: Layout, paging_on_scroll, "style.paging_on_scroll", "滚轮翻页",
        "鼠标滚轮在候选窗口上切换页。", "", setting_toggle;
    INLINE_PREEDIT: Layout, inline_preedit, "style.inline_preedit", "输入框内显示预编辑",
        "拼音串显示在宿主输入框内部。", "", setting_toggle;
    ENHANCED_POSITION: Layout, enhanced_position, "style.enhanced_position", "增强候选窗定位",
        "优先跟随光标和编辑区域定位候选窗。", "", setting_toggle;
    CANDIDATE_CORNER_RADIUS: Layout, candidate_corner_radius, "style.candidate_corner_radius", "窗口圆角",
        "设为 0 时跟随皮肤。", "圆角半径", candidate_radius_control;
    CANDIDATE_SHADOW: Advanced, candidate_shadow, "style.candidate_shadow", "窗口阴影",
        "沿用皮肤的阴影效果，游戏覆盖模式下自动关闭。", "投影", setting_toggle;
    CANDIDATE_REDUCE_MOTION: Advanced, candidate_reduce_motion, "style.candidate_reduce_motion", "减少动态效果",
        "关闭候选窗出现、切换、悬停和翻页动画；系统关闭动画或启用高对比度时也会自动生效。", "", setting_toggle;
    CANDIDATE_FONT_SIZE: Theme, candidate_font_size, "style.candidate_font_size", "候选字号",
        "候选正文的显示字号。", "字太小 字太大 字体大小 字号 ziti zihao zitidaxiao", setting_slider_usize, 14..=28;
    CANDIDATE_OPACITY: Layout, candidate_opacity, "style.candidate_opacity", "透明度",
        "数值越低，候选窗越透明。", "", candidate_opacity_control;
    CANDIDATE_FONT_WEIGHT: Theme, candidate_font_weight, "style.candidate_font_weight", "普通",
        "未选中候选的字重。", "", setting_slider_usize, 300..=700;
    CANDIDATE_SELECTED_FONT_WEIGHT: Theme, candidate_selected_font_weight, "style.candidate_selected_font_weight", "当前",
        "选中候选的字重。", "", setting_slider_usize, 400..=800;
    CANDIDATE_LABEL_FONT_WEIGHT: Theme, candidate_label_font_weight, "style.candidate_label_font_weight", "标签",
        "序号标签的字重。", "", setting_slider_usize, 400..=800;
    CANDIDATE_CHIP_FONT_WEIGHT: Theme, candidate_chip_font_weight, "style.candidate_chip_font_weight", "胶囊",
        "模式标签的字重。", "", setting_slider_usize, 350..=700;
    SHOW_CANDIDATE_READING: Advanced, show_candidate_reading, "style.show_candidate_reading", "显示读音 / 拼音",
        "仅在当前候选下显示读音信息。", "", setting_toggle;
    SHOW_CANDIDATE_SCORE: Advanced, show_candidate_score, "style.show_candidate_score", "显示候选分数",
        "调试排序时仅在当前候选显示分值。", "", setting_toggle;
    HIGHLIGHT_TYPO_CANDIDATES: Advanced, highlight_typo_candidates, "style.highlight_typo_candidates", "高亮显示纠错候选",
        "纠错或音近候选会在候选文本前显示 ~ 标记。", "", setting_toggle;
    SHOW_CANDIDATE_SOURCE: Advanced, show_candidate_source, "style.show_candidate_source", "显示候选来源",
        "仅在当前候选显示用户、专业词库、纠错等来源。", "", setting_toggle;
    SHOW_MODE_IN_CANDIDATE_HEADER: Advanced, show_mode_in_candidate_header, "style.show_mode_in_candidate_header", "在候选栏显示模式",
        "在候选窗口顶部显示中英、标点、双拼等状态。", "", setting_toggle;
    CANDIDATE_ABBREVIATE_LENGTH: Advanced, candidate_abbreviate_length, "style.candidate_abbreviate_length", "候选缩略长度",
        "过长候选在窗口中的截断长度。", "", setting_slider_usize, 16..=256;
    BUILTIN_GAME_LIST: Compatibility, builtin_game_list, "compatibility.builtin_game_list", "自动识别游戏进程",
        "使用内置游戏列表。手动添加的游戏规则始终有效。", "", setting_toggle;
    GAME_BLOCK_IME_HOTKEYS: Compatibility, game_block_ime_hotkeys, "compatibility.game_block_ime_hotkeys", "停用游戏中的输入法快捷键",
        "聊天时也放行 Ctrl、Alt 组合键、Tab 和功能键。聊天开关和左右 Shift 按下方设置处理。", "", setting_toggle;
    GAME_BLOCK_TOOL_HOTKEYS: Compatibility, game_block_tool_hotkeys, "compatibility.game_block_tool_hotkeys", "停用游戏中的工具快捷键",
        "进入游戏时释放截图、剪贴板、设置、手写、OCR 和翻译快捷键，切回桌面后恢复。", "", setting_toggle;
    FULLSCREEN_DETECTION: Compatibility, fullscreen_detection, "compatibility.fullscreen_detection", "检测全屏",
        "在游戏或全屏应用中自动应用兼容策略。", "", setting_toggle;
    AUTO_SUGGEST_APP_OPTIONS: Compatibility, auto_suggest_app_options, "compatibility.auto_suggest_app_options", "自动建议应用规则",
        "根据运行中的应用建议兼容性配置。", "", setting_toggle;
    FULL_SHAPE_HOTKEY: Hotkeys, full_shape_hotkey, "input.full_shape_hotkey", "全半角切换",
        "使用 Shift+Space 在全角和半角之间切换；默认全角开启时会自动启用。", "", hotkey_setting_toggle;
    PUNCT_HOTKEY: Hotkeys, punct_hotkey, "input.punct_hotkey", "标点切换",
        "使用 Ctrl+. 在中文标点和英文标点之间切换。", "", hotkey_setting_toggle;
    FUZZY_HOTKEY: Hotkeys, fuzzy_hotkey, "input.fuzzy_hotkey", "模糊音切换",
        "使用 Ctrl+Shift+F 快速开关模糊音。", "", hotkey_setting_toggle;
    DOUBLE_PINYIN_HOTKEY: Hotkeys, double_pinyin_hotkey, "input.double_pinyin_hotkey", "双拼切换",
        "使用 Ctrl+Shift+D 快速开关双拼。", "", hotkey_setting_toggle;
    SHIFT_TAP_HOTKEY: Hotkeys, shift_tap_hotkey, "input.shift_tap_hotkey", "轻按 Shift 切换英文",
        "单击 Shift 临时进入英文直输。", "", hotkey_setting_toggle;
    CANDIDATE_NUMBER_SELECT: Hotkeys, candidate_number_select, "input.candidate_number_select", "候选数字直选",
        "按数字键直接提交对应候选。", "", hotkey_setting_toggle;
    PAGE_MINUS_EQUAL: Hotkeys, page_minus_equal, "input.page_minus_equal", "翻页 - / =",
        "使用 - 和 = 翻页。", "", hotkey_setting_toggle;
    PAGE_COMMA_PERIOD: Hotkeys, page_comma_period, "input.page_comma_period", "翻页 , / .",
        "使用逗号和句号翻页。", "", hotkey_setting_toggle;
    PAGE_PGUP_PGDN: Hotkeys, page_pgup_pgdn, "input.page_pgup_pgdn", "翻页 PgUp / PgDn",
        "使用 PageUp 和 PageDown 翻页。", "", hotkey_setting_toggle;
    CLIPBOARD_BACKGROUND_ENABLED: Clipboard, clipboard_background_enabled, "clipboard.background_enabled", "后台保存剪贴板历史",
        "关闭后不再记录系统剪贴板文本；已保存内容仍可在下方清空。打开剪贴板窗口或刷新仍可读取当前文本，上述容量规则同样适用。", "", setting_toggle;
    CLIPBOARD_MAX_HISTORY_ITEMS: Clipboard, clipboard_max_history_items, "clipboard.max_history_items", "历史记录上限",
        "最多保留的普通剪贴板条数；设为 0 表示不保留普通历史。", "", setting_slider_usize, 0..=300;
    CLIPBOARD_MAX_PINNED_ITEMS: Clipboard, clipboard_max_pinned_items, "clipboard.max_pinned_items", "置顶记录上限",
        "最多保留的置顶剪贴板条数；设为 0 表示不保留置顶记录。", "", setting_slider_usize, 0..=100;
    CLIPBOARD_MAX_TEXT_UTF16_UNITS: Clipboard, clipboard_max_text_utf16_units, "clipboard.max_text_utf16_units", "单条文本上限",
        "按 UTF-16 单元计数，最多 1,000,000。保留原始换行和缩进，超限整条跳过并提示。", "", setting_slider_usize, 20..=1_000_000;
    CLIPBOARD_CANDIDATE_PREVIEW_ENABLED: Clipboard, clipboard_candidate_preview_enabled, "clipboard.candidate_preview_enabled", "候选栏显示剪贴板片段",
        "关闭后仍可使用剪贴板候选，但候选栏不显示复制文本预览。", "", setting_toggle;
    CLIPBOARD_RECORD_SOURCE_APP: Clipboard, clipboard_record_source_app, "clipboard.record_source_app", "记录来源应用",
        "开启后会在剪贴板历史中保存复制来源进程路径。", "", setting_toggle;
    CLIPBOARD_MAX_AGE_DAYS: Clipboard, clipboard_max_age_days, "clipboard.max_age_days", "自动清理天数",
        "用于剪贴板管理器的自动清理参考；0 表示不按天数清理。", "", setting_slider_usize, 0..=3650;
    CLIPBOARD_PINNED_RESPECTS_MAX_AGE: Clipboard, clipboard_pinned_respects_max_age, "clipboard.pinned_respects_max_age", "置顶也按天数清理",
        "开启后，按天数清理时也会处理置顶记录；清理天数为 0 时不按天数清理。", "", setting_toggle;
    DEFAULT_ASCII: Input, default_ascii, "input.default_ascii", "默认英文模式",
        "打开输入法时默认进入英文直输。", "默认英文 yingwen", setting_toggle;
    REMEMBER_APP_MODE: Input, remember_app_mode, "general.remember_app_mode", "按应用记住中英文",
        "仅在本机保存程序名和手动切换的模式。应用强制规则及全局英文模式优先，隐私和游戏模式除外。", "应用记忆 切换", setting_toggle;
    UNDO_CANDIDATE: Input, undo_candidate, "input.undo_candidate", "撤销选词",
        "上屏后 3 秒内按 Ctrl+Shift+退格，恢复刚才的拼音重新选词。仅支持可核对原文的普通编辑框。", "重选 撤销 纠错", setting_toggle;
    GLOBAL_ASCII: Input, global_ascii, "general.global_ascii", "全局英文模式",
        "中英状态在所有应用之间共享。", "", setting_toggle;
    CHINESE_HALFWIDTH: Input, chinese_halfwidth, "input.chinese_halfwidth", "中文拼音模式采用半角字符",
        "字母、数字和符号保留半角形式，如 - 而非 －；优先于全角和中文标点设置，符号补全仍可用。", "banjiao 半角优先", setting_toggle;
    DEFAULT_FULL_SHAPE: Input, default_full_shape, "input.default_full_shape", "中文模式下键入全角字符",
        "中文模式启动后默认使用全角字母和符号；Shift+Space 可临时切换。", "", setting_toggle;
    DEFAULT_CHINESE_PUNCT: Input, default_chinese_punct, "input.default_chinese_punct", "默认中文标点",
        "启动后默认把常用标点转换为中文标点。", "", setting_toggle;
    CURLY_PUNCT: Input, curly_punct, "input.curly_punct", "中文标点使用弯引号",
        "中文引号优先输出成“”和‘’。", "", setting_toggle;
    AUTO_PAIR_PUNCT: Input, auto_pair_punct, "input.auto_pair_punct", "开启符号自动补全",
        "输入括号或引号时自动补齐成一对，并把光标放到中间。", "", setting_toggle;
    NUMBER_FULLWIDTH: Input, number_fullwidth, "input.number_fullwidth", "数字全角",
        "中文模式下把数字键转换为全角数字。", "", setting_toggle;
    SYMBOL_FULLWIDTH: Input, symbol_fullwidth, "input.symbol_fullwidth", "符号全角",
        "拼音模式下把括号、斜杠和 ASCII 符号转换为全角符号。", "", setting_toggle;
    SHIFT_SYMBOL_TEMPORARY_ASCII: Input, shift_symbol_temporary_ascii, "input.shift_symbol_temporary_ascii", "Shift 符号临时英文直出",
        "按住 Shift 输入数字和符号时保留键盘原始 ASCII 符号。", "", setting_toggle;
    DEFAULT_FUZZY_PINYIN: Input, default_fuzzy_pinyin, "input.default_fuzzy_pinyin", "默认模糊音",
        "启动后默认启用 z/zh、s/sh 等模糊匹配。", "mohuyin", setting_toggle;
    FUZZY_ZH_Z: Input, fuzzy_zh_z, "fuzzy.zh_z", "z / zh",
        "允许 z 和 zh 双向模糊匹配。", "", setting_toggle;
    FUZZY_CH_C: Input, fuzzy_ch_c, "fuzzy.ch_c", "c / ch",
        "允许 c 和 ch 双向模糊匹配。", "", setting_toggle;
    FUZZY_SH_S: Input, fuzzy_sh_s, "fuzzy.sh_s", "s / sh",
        "允许 s 和 sh 双向模糊匹配。", "", setting_toggle;
    FUZZY_N_L: Input, fuzzy_n_l, "fuzzy.n_l", "n / l",
        "允许 n 和 l 双向模糊匹配。", "", setting_toggle;
    FUZZY_F_H: Input, fuzzy_f_h, "fuzzy.f_h", "f / h",
        "允许 f 和 h 双向模糊匹配。", "", setting_toggle;
    FUZZY_AN_ANG: Input, fuzzy_an_ang, "fuzzy.an_ang", "an / ang",
        "允许 an 和 ang 双向模糊匹配。", "", setting_toggle;
    FUZZY_EN_ENG: Input, fuzzy_en_eng, "fuzzy.en_eng", "en / eng",
        "允许 en 和 eng 双向模糊匹配。", "", setting_toggle;
    FUZZY_IN_ING: Input, fuzzy_in_ing, "fuzzy.in_ing", "in / ing",
        "允许 in 和 ing 双向模糊匹配。", "", setting_toggle;
    JIANPIN: Input, jianpin, "engine.jianpin", "简拼",
        "允许用声母组合快速输入长词。", "jianpin", setting_toggle;
    MIXED_PINYIN: Input, mixed_pinyin, "engine.mixed_pinyin", "混拼",
        "允许全拼和声母混合输入词语，默认使用保守匹配。", "hunpin", setting_toggle;
    MIXED_PINYIN_AGGRESSIVE: Input, mixed_pinyin_aggressive, "engine.mixed_pinyin_aggressive", "宽松混拼",
        "放开低可信混拼路径和更多短输入展开，可能增加重码。", "", setting_toggle;
    DATE_AUTO_FORMAT: Input, date_auto_format, "input.date_auto_format", "日期自动格式化",
        "rq、sj 等快捷输入始终使用实时日期时间。", "", setting_toggle;
    RETRY_ON_FAILURE: Input, retry_on_failure, "engine.retry_on_failure", "失败时重试",
        "引擎忙或宿主拒绝编辑时尝试延迟刷新。", "", setting_toggle;
    INPUT_HIGHLIGHT: Input, highlight_typo_candidates, "style.highlight_typo_candidates", "高亮显示纠错候选",
        "在纠错词前显示 ~ 标记。", "", setting_toggle;
    SHOW_CORRECTED_READING: Input, show_corrected_reading, "style.show_corrected_reading", "显示纠正后的拼音",
        "在选中的纠错候选旁显示正确拼音。", "正确拼音 jiucuo", setting_toggle;
    CORRECTION_REMEMBER: Input, correction.remember, "correction.remember", "记忆纠错选择",
        "记住纠正的拼音。关闭后保留既有记录，暂停使用纠错配对。", "记住纠错", setting_toggle;
    CORRECTION_ALLOW_FIRST: Input, correction.allow_first, "correction.allow_first", "允许纠错候选成为首选",
        "关闭后优先显示普通候选或原始输入。", "首选纠错", setting_toggle;
    CORRECTION_PROTECT_ENGLISH: Input, correction.protect_english, "correction.protect_english", "英文及程序代码保护",
        "对已知英文单词、标识符和含特殊符号的输入抑制拼写纠错。", "代码保护", setting_toggle;
    OCR_PREWARM: Ocr, ocr_prewarm, "ocr.prewarm", "框选时预热识别模型",
        "默认等到开始识别才加载模型。开启后框选时提前加载，减少第一次识别的等待。", "模型 按需加载", setting_toggle;
    OCR_KEEP_ALIVE: Ocr, ocr_keep_alive, "ocr.keep_alive", "OCR 模型常驻",
        "开启后关闭 OCR 窗口会保留模型，后台空闲 5 分钟后自动退出。", "", setting_toggle;
    OCR_TRANSLATE_KEEP_WINDOW: Ocr, ocr_translate_keep_window, "tools.ocr_translate_keep_window", "截图翻译后保留 OCR 窗口",
        "方便校对截图预览和识别文字。", "", setting_toggle;
    OCR_SCREENSHOT_AUTO_SAVE: Ocr, ocr_screenshot_auto_save, "ocr.screenshot_auto_save", "OCR 截图自动保存",
        "另存 OCR 的原始截图到本地目录。", "", setting_toggle;
    PRIVACY_ENABLED: Privacy, privacy_enabled, "privacy.enabled", "全局隐私模式",
        "开启后强制 ASCII，不显示候选、不学习，并停止剪贴板捕获和历史读取。", "不想记住 隐私 yinsi", setting_toggle;
    SHOW_NOTIFICATIONS_TIME: General, show_notifications_time, "general.show_notifications_time", "通知显示时长",
        "通知浮窗停留时间，单位毫秒。", "", setting_slider_usize, 500..=5000;
    SCREENSHOT_CONFIRM_ON_RELEASE: Screenshot, screenshot_confirm_on_release, "screenshot.confirm_on_release", "松开鼠标立即完成",
        "开启后松手即完成。按住空格再松开鼠标可临时进入标注。关闭后可调整选区，双击或按 Enter 完成。", "松手完成 截图 jie tu jietu", setting_toggle;
    SCREENSHOT_SHOW_INSTRUCTIONS: Screenshot, screenshot_show_instructions, "screenshot.show_instructions", "显示框选操作提示",
        "在框选界面顶部显示吸附、快捷键和确认方式；选区旁的“完成/取消”按钮始终显示。", "", setting_toggle;
    SCREENSHOT_SHOW_QUICK_ACTIONS: Screenshot, screenshot_show_quick_actions, "screenshot.show_quick_actions", "显示选区快捷操作",
        "在选区旁显示复制、另存、OCR、标注和固定。Ctrl+A 进入标注，Ctrl+Z / Y 撤销或重做，Tab 移动工具栏。固定后用滚轮缩放，Ctrl+滚轮调透明度，Ctrl+T 开启穿透。", "截图工具栏 jietu", setting_toggle;
    SCREENSHOT_SHOW_RESULT_WINDOW: Screenshot, screenshot_show_result_window, "screenshot.show_result_window", "显示截图结果窗口",
        "保留截图预览并支持连续复制、另存、OCR、标注和固定。关闭后，取消另存或处理失败时仍会显示结果窗口，避免丢失截图。", "", setting_toggle;
    SCREENSHOT_AUTO_SAVE: Screenshot, screenshot_auto_save, "screenshot.auto_save", "保存图片",
        "把最终截图写入本地截图库；OCR 和翻译仍会接收明确的图片路径。", "", setting_toggle;
    SCREENSHOT_COPY_AFTER_CAPTURE: Screenshot, screenshot_copy_after_capture, "screenshot.copy_after_capture", "复制图片",
        "把最终截图复制到系统剪贴板，方便直接粘贴到聊天或文档。", "", setting_toggle;
    SCREENSHOT_OCR_AFTER_CAPTURE: Screenshot, screenshot_ocr_after_capture, "screenshot.ocr_after_capture", "自动 OCR",
        "截图完成后把实际图片文件直接交给 OCR，并立即显示预览和识别进度；不依赖剪贴板。", "", setting_toggle;
    SCREENSHOT_TRANSLATE_AFTER_CAPTURE: Screenshot, screenshot_translate_after_capture, "screenshot.translate_after_capture", "OCR 后翻译",
        "识别完成后自动打开本地中英翻译；开启时会同时启用自动 OCR。", "", setting_toggle;
    SCREENSHOT_SILENT_COPY_ENABLED: Screenshot, screenshot_silent_copy_enabled, "screenshot.silent_copy_enabled", "静默保存截图副本",
        "开启后，截图自动保存成功时会额外复制一份到副本目录；复制失败只写日志。", "", setting_toggle;
    SCREENSHOT_DATE_SUBDIRS: Screenshot, screenshot_date_subdirs, "screenshot.date_subdirs", "按日期自动分目录",
        "在保存目录下按 YYYY/MM/DD 建立子目录，便于长期整理截图。", "", setting_toggle;
}
