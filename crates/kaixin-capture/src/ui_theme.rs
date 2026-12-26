//! Shared visual language for the egui-based settings and companion tools.
//! Supports 5 distinct UI design styles with Raycast as the default.

use egui::{epaint::Shadow, vec2, Color32, FontId, Frame, Margin, RichText, Stroke, TextStyle, Ui};
use std::sync::atomic::{AtomicU8, Ordering};

pub const SPACE_XS: f32 = 4.0;
pub const SPACE_SM: f32 = 8.0;
pub const SPACE_MD: f32 = 12.0;
pub const SPACE_LG: f32 = 16.0;
pub const SPACE_XL: f32 = 24.0;
pub const CONTROL_HEIGHT: f32 = 34.0;
pub const CONTROL_RADIUS: f32 = 4.0;
pub const CARD_RADIUS: f32 = 6.0;
pub const FLOATING_RADIUS: f32 = 999.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum UiDesignStyle {
    /// Style 1: Windows 11 Fluent 2 Mica & Layered Cards
    Win11Mica = 0,
    /// Style 2: macOS Sequoia / Apple Bento Grid
    MacosBento = 1,
    /// Raycast (legacy config name: linear_dark)
    #[default]
    LinearDark = 2,
    /// Style 4: Modern Oriental Ink & Warm Rice Paper
    OrientalInk = 3,
    /// Style 5: Teenage Engineering Tactile Industrial Minimalist
    TactileIndustrial = 4,
}

static ACTIVE_DESIGN_STYLE: AtomicU8 = AtomicU8::new(UiDesignStyle::LinearDark as u8);

impl UiDesignStyle {
    pub const ALL: [Self; 5] = [
        Self::LinearDark,
        Self::Win11Mica,
        Self::MacosBento,
        Self::TactileIndustrial,
        Self::OrientalInk,
    ];

    pub fn from_config(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "win11_mica" | "win11" | "mica" | "fluent" | "style1" | "1" => Self::Win11Mica,
            "macos_bento" | "bento" | "macos" | "apple" | "style2" | "2" => Self::MacosBento,
            "linear_dark" | "linear" | "raycast" | "pro_dark" | "style3" | "3" => Self::LinearDark,
            "oriental_ink" | "ink" | "paper" | "oriental" | "style4" | "4" => Self::OrientalInk,
            "tactile" | "tactile_industrial" | "industrial" | "style5" | "5" => {
                Self::TactileIndustrial
            }
            _ => Self::default(),
        }
    }

    pub fn as_config(self) -> &'static str {
        match self {
            Self::Win11Mica => "win11_mica",
            Self::MacosBento => "macos_bento",
            Self::LinearDark => "linear_dark",
            Self::OrientalInk => "oriental_ink",
            Self::TactileIndustrial => "tactile",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::TactileIndustrial => "工业硬件风",
            Self::Win11Mica => "Win11 云母风",
            Self::MacosBento => "Apple Bento 便当盒",
            Self::LinearDark => "极简紫白（默认）",
            Self::OrientalInk => "东方宣纸水墨",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::TactileIndustrial => "工业硬件风",
            Self::Win11Mica => "Win11 云母",
            Self::MacosBento => "Apple Bento",
            Self::LinearDark => "紫白与石墨",
            Self::OrientalInk => "宣纸水墨",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Self::TactileIndustrial => "Teenage Engineering 阳极铝面板 · 工业橙点缀 · 机械键帽质感",
            Self::Win11Mica => "Windows 11 云母暖灰侧栏 · 纯净分层卡片 · 胶囊高亮条",
            Self::MacosBento => "12px 大圆角便当盒网格 · 柔和高亮 · 苹果人机界面质感",
            Self::LinearDark => "日间紫白，夜间石墨，轻量分隔线",
            Self::OrientalInk => "温润宣纸米白 · 浓墨灰字 · 朱砂印章与玉石青东方美学",
        }
    }

    pub fn control_radius(self) -> f32 {
        match self {
            Self::Win11Mica => 4.0,
            Self::MacosBento => 8.0,
            Self::LinearDark => 6.0,
            Self::OrientalInk => 3.0,
            Self::TactileIndustrial => 3.0,
        }
    }

    pub fn card_radius(self) -> f32 {
        match self {
            Self::Win11Mica => 6.0,
            Self::MacosBento => 12.0,
            Self::LinearDark => 10.0,
            Self::OrientalInk => 4.0,
            Self::TactileIndustrial => 4.0,
        }
    }

    pub fn badge_radius(self) -> f32 {
        match self {
            Self::MacosBento => FLOATING_RADIUS,
            Self::Win11Mica | Self::LinearDark => 4.0,
            Self::TactileIndustrial | Self::OrientalInk => 2.0,
        }
    }

    pub fn matched_candidate_skin(self, dark_mode: bool) -> &'static str {
        match self {
            Self::TactileIndustrial => {
                if dark_mode {
                    "copper-night"
                } else {
                    "sunlit-amber"
                }
            }
            Self::Win11Mica => {
                if dark_mode {
                    "dark"
                } else {
                    "light"
                }
            }
            Self::MacosBento => {
                if dark_mode {
                    "midnight-tide"
                } else {
                    "silver-cloud"
                }
            }
            Self::LinearDark => {
                if dark_mode {
                    "raycast"
                } else {
                    "raycast-light"
                }
            }
            Self::OrientalInk => {
                if dark_mode {
                    "moon-ink"
                } else {
                    "paper-latte"
                }
            }
        }
    }

    pub fn border_width(self) -> f32 {
        match self {
            Self::TactileIndustrial => 1.4,
            _ => 1.0,
        }
    }

    fn from_u8(value: u8) -> Self {
        match value {
            0 => Self::Win11Mica,
            1 => Self::MacosBento,
            2 => Self::LinearDark,
            3 => Self::OrientalInk,
            _ => Self::TactileIndustrial,
        }
    }
}

pub fn active_design_style() -> UiDesignStyle {
    UiDesignStyle::from_u8(ACTIVE_DESIGN_STYLE.load(Ordering::Acquire))
}

pub fn set_active_design_style(style: UiDesignStyle) {
    ACTIVE_DESIGN_STYLE.store(style as u8, Ordering::Release);
}

pub fn save_design_style(style: UiDesignStyle) {
    set_active_design_style(style);
    let _ = crate::tool_prefs::set_ui_design_style(style.as_config());
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum UiLayoutDensity {
    Auto = 3,
    #[default]
    Compact = 0,
    Standard = 1,
    Relaxed = 2,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiLayoutMetrics {
    pub nav_width: f32,
    pub nav_item_height: f32,
    pub nav_item_gap: f32,
    pub nav_group_gap: f32,
    pub row_height: f32,
    pub row_pad_y: f32,
    pub row_title_desc_gap: f32,
    pub card_margin_x: f32,
    pub card_margin_y: f32,
    pub card_gap: f32,
    pub content_margin_x: f32,
    pub content_margin_y: f32,
    pub content_max_width: f32,
    pub two_column_threshold: f32,
    pub item_spacing_x: f32,
    pub item_spacing_y: f32,
    pub button_pad_x: f32,
    pub button_pad_y: f32,
    pub section_gap: f32,
}

static ACTIVE_LAYOUT_DENSITY: AtomicU8 = AtomicU8::new(UiLayoutDensity::Compact as u8);
static AUTO_LAYOUT_DENSITY: AtomicU8 = AtomicU8::new(UiLayoutDensity::Standard as u8);
const COMPACT_HEIGHT: f32 = 680.0;
const RELAXED_HEIGHT: f32 = 900.0;
const DENSITY_HYSTERESIS: f32 = 20.0;

impl UiLayoutDensity {
    pub const ALL: [Self; 4] = [Self::Auto, Self::Compact, Self::Standard, Self::Relaxed];

    pub fn from_config(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "" | "compact" | "tight" | "dense" | "紧凑" => Self::Compact,
            "standard" | "normal" | "标准" | "正常" => Self::Standard,
            "relaxed" | "comfortable" | "spacious" | "loose" | "宽松" | "舒适" => Self::Relaxed,
            _ => Self::Auto,
        }
    }

    pub fn as_config(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Compact => "compact",
            Self::Standard => "standard",
            Self::Relaxed => "relaxed",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "自动",
            Self::Compact => "紧凑",
            Self::Standard => "标准",
            Self::Relaxed => "宽松",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Self::Auto => "随设置窗口高度调整布局，下拉菜单关闭后再切换密度",
            Self::Compact => "更小行高与留白，一屏展示更多设置项",
            Self::Standard => "信息密度与视觉呼吸感均衡",
            Self::Relaxed => "更大行高与卡片留白，宽屏浏览更舒展",
        }
    }

    pub fn resolve_for_height(self, logical_height: f32) -> Self {
        match self {
            Self::Auto => {
                if logical_height <= COMPACT_HEIGHT {
                    Self::Compact
                } else if logical_height >= RELAXED_HEIGHT {
                    Self::Relaxed
                } else {
                    Self::Standard
                }
            }
            other => other,
        }
    }

    pub fn resolved(self) -> Self {
        if self == Self::Auto {
            Self::from_u8(AUTO_LAYOUT_DENSITY.load(Ordering::Acquire))
        } else {
            self
        }
    }

    pub fn metrics(self) -> UiLayoutMetrics {
        match self.resolved() {
            Self::Compact => UiLayoutMetrics {
                nav_width: 164.0,
                nav_item_height: 26.0,
                nav_item_gap: 1.0,
                nav_group_gap: 6.0,
                row_height: 28.0,
                row_pad_y: 2.0,
                row_title_desc_gap: 1.5,
                card_margin_x: 10.0,
                card_margin_y: 8.0,
                card_gap: 6.0,
                content_margin_x: 12.0,
                content_margin_y: 8.0,
                content_max_width: 880.0,
                two_column_threshold: 820.0,
                item_spacing_x: 6.0,
                item_spacing_y: 3.0,
                button_pad_x: 7.0,
                button_pad_y: 2.5,
                section_gap: 4.0,
            },
            Self::Relaxed => UiLayoutMetrics {
                nav_width: 192.0,
                nav_item_height: 36.0,
                nav_item_gap: 3.0,
                nav_group_gap: 14.0,
                row_height: 40.0,
                row_pad_y: 6.0,
                row_title_desc_gap: 3.5,
                card_margin_x: 16.0,
                card_margin_y: 15.0,
                card_gap: 14.0,
                content_margin_x: 22.0,
                content_margin_y: 16.0,
                content_max_width: 940.0,
                two_column_threshold: 980.0,
                item_spacing_x: 10.0,
                item_spacing_y: 8.0,
                button_pad_x: 11.0,
                button_pad_y: 5.5,
                section_gap: 12.0,
            },
            Self::Standard | Self::Auto => UiLayoutMetrics {
                nav_width: 184.0,
                nav_item_height: 31.0,
                nav_item_gap: 2.0,
                nav_group_gap: 10.0,
                row_height: 34.0,
                row_pad_y: 4.0,
                row_title_desc_gap: 2.5,
                card_margin_x: 12.0,
                card_margin_y: 12.0,
                card_gap: 10.0,
                content_margin_x: 16.0,
                content_margin_y: 12.0,
                content_max_width: 900.0,
                two_column_threshold: 900.0,
                item_spacing_x: 8.0,
                item_spacing_y: 5.0,
                button_pad_x: 9.0,
                button_pad_y: 4.0,
                section_gap: 8.0,
            },
        }
    }

    fn from_u8(value: u8) -> Self {
        match value {
            0 => Self::Compact,
            1 => Self::Standard,
            2 => Self::Relaxed,
            _ => Self::Auto,
        }
    }
}

pub fn update_auto_density(height: f32, previous: Option<UiLayoutDensity>) {
    if height.is_finite() && height > 100.0 {
        let height = height.round();
        let density = match previous {
            Some(UiLayoutDensity::Compact) if height < COMPACT_HEIGHT + DENSITY_HYSTERESIS => {
                UiLayoutDensity::Compact
            }
            Some(UiLayoutDensity::Relaxed) if height > RELAXED_HEIGHT - DENSITY_HYSTERESIS => {
                UiLayoutDensity::Relaxed
            }
            _ => UiLayoutDensity::Auto.resolve_for_height(height),
        };
        AUTO_LAYOUT_DENSITY.store(density as u8, Ordering::Release);
    }
}

pub fn active_layout_density() -> UiLayoutDensity {
    UiLayoutDensity::from_u8(ACTIVE_LAYOUT_DENSITY.load(Ordering::Acquire))
}

pub fn active_layout_metrics() -> UiLayoutMetrics {
    let mut metrics = active_layout_density().metrics();
    if active_design_style() == UiDesignStyle::LinearDark {
        metrics.row_pad_y = (metrics.row_pad_y + 2.0).min(6.0);
    }
    metrics
}

pub fn set_active_layout_density(density: UiLayoutDensity) {
    ACTIVE_LAYOUT_DENSITY.store(density as u8, Ordering::Release);
}

pub fn save_layout_density(density: UiLayoutDensity) {
    set_active_layout_density(density);
    let _ = crate::tool_prefs::set_ui_layout_density(density.as_config());
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum UiZoomScale {
    Z90 = 0,
    #[default]
    Z100 = 1,
    Z110 = 2,
    Z125 = 3,
}

static ACTIVE_ZOOM_SCALE: AtomicU8 = AtomicU8::new(UiZoomScale::Z100 as u8);

impl UiZoomScale {
    pub const ALL: [Self; 4] = [Self::Z90, Self::Z100, Self::Z110, Self::Z125];

    pub fn from_config(value: &str) -> Self {
        match value.trim().trim_end_matches('%') {
            "90" | "0.9" | "0.90" => Self::Z90,
            "110" | "1.1" | "1.10" => Self::Z110,
            "125" | "1.25" => Self::Z125,
            _ => Self::Z100,
        }
    }

    pub fn as_config(self) -> &'static str {
        match self {
            Self::Z90 => "90",
            Self::Z100 => "100",
            Self::Z110 => "110",
            Self::Z125 => "125",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Z90 => "90%",
            Self::Z100 => "100%",
            Self::Z110 => "110%",
            Self::Z125 => "125%",
        }
    }

    pub fn factor(self) -> f32 {
        match self {
            Self::Z90 => 0.90,
            Self::Z100 => 1.00,
            Self::Z110 => 1.10,
            Self::Z125 => 1.25,
        }
    }

    fn from_u8(value: u8) -> Self {
        match value {
            0 => Self::Z90,
            2 => Self::Z110,
            3 => Self::Z125,
            _ => Self::Z100,
        }
    }
}

pub fn active_zoom_scale() -> UiZoomScale {
    UiZoomScale::from_u8(ACTIVE_ZOOM_SCALE.load(Ordering::Acquire))
}

pub fn set_active_zoom_scale(scale: UiZoomScale) {
    ACTIVE_ZOOM_SCALE.store(scale as u8, Ordering::Release);
}

pub fn save_zoom_scale(scale: UiZoomScale) {
    set_active_zoom_scale(scale);
    let _ = crate::tool_prefs::set_ui_zoom_scale(scale.as_config());
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowPlacement {
    pub inner_size: [f32; 2],
    pub min_inner_size: [f32; 2],
    pub position: Option<egui::Pos2>,
    pub work_logical_height: f32,
}

pub fn compute_window_placement(
    work_area_px: egui::Rect,
    chrome_size_px: [f32; 2],
    dpi_scale: f32,
    default_size: [f32; 2],
    min_size: [f32; 2],
) -> WindowPlacement {
    let scale = dpi_scale.clamp(0.5, 8.0);
    let work_left_px = work_area_px.left();
    let work_top_px = work_area_px.top();
    let work_width_px = work_area_px.width().max(1.0);
    let work_height_px = work_area_px.height().max(1.0);
    let chrome_width_px = chrome_size_px[0].max(0.0);
    let chrome_height_px = chrome_size_px[1].max(0.0);
    let work_width = (work_width_px / scale).max(1.0);
    let work_height = (work_height_px / scale).max(1.0);
    let max_inner_w = ((work_width_px - chrome_width_px).max(1.0) / scale - 24.0)
        .max(240.0)
        .min(work_width);
    let max_inner_h = ((work_height_px - chrome_height_px).max(1.0) / scale - 16.0)
        .max(200.0)
        .min(work_height);
    let width = default_size[0].min(max_inner_w);
    let height = default_size[1].min(max_inner_h);
    let min_width = min_size[0].min(width);
    let min_height = min_size[1].min(height);
    let outer_w = width * scale + chrome_width_px;
    let outer_h = height * scale + chrome_height_px;
    let x_px = work_left_px + ((work_width_px - outer_w) * 0.5).max(0.0);
    let y_px = work_top_px + ((work_height_px - outer_h) * 0.5).max(0.0);
    WindowPlacement {
        inner_size: [width, height],
        min_inner_size: [min_width, min_height],
        position: Some(egui::pos2(x_px / scale, y_px / scale)),
        work_logical_height: work_height,
    }
}

#[cfg(windows)]
pub fn cursor_monitor_dpi() -> u32 {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::Graphics::Gdi::{
        GetDC, GetDeviceCaps, MonitorFromPoint, MonitorFromWindow, ReleaseDC, LOGPIXELSX,
        MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY,
    };
    use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;

    let mut pt = POINT { x: 0, y: 0 };
    let monitor = if unsafe { GetCursorPos(&mut pt) } != 0 {
        unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) }
    } else {
        unsafe { MonitorFromWindow(0, MONITOR_DEFAULTTOPRIMARY) }
    };
    if monitor != 0 {
        let mut dpi_x = 0u32;
        let mut dpi_y = 0u32;
        if unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) } == 0
            && dpi_x >= 72
        {
            return dpi_x;
        }
    }
    let dc = unsafe { GetDC(0) };
    if dc != 0 {
        let dpi = unsafe { GetDeviceCaps(dc, LOGPIXELSX as i32) };
        unsafe {
            ReleaseDC(0, dc);
        }
        if dpi >= 72 {
            return dpi as u32;
        }
    }
    96
}

#[cfg(not(windows))]
pub fn cursor_monitor_dpi() -> u32 {
    96
}

struct MonitorWorkArea {
    bounds_px: egui::Rect,
    chrome_px: [f32; 2],
    scale: f32,
}

fn cursor_work_area() -> Option<MonitorWorkArea> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{POINT, RECT};
        use windows_sys::Win32::Graphics::Gdi::{
            GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, MONITORINFO,
            MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY,
        };
        use windows_sys::Win32::UI::HiDpi::{
            AdjustWindowRectExForDpi, GetDpiForMonitor, MDT_EFFECTIVE_DPI,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            AdjustWindowRectEx, GetCursorPos, WS_EX_APPWINDOW, WS_OVERLAPPEDWINDOW,
        };

        let mut pt = POINT { x: 0, y: 0 };
        let monitor = if unsafe { GetCursorPos(&mut pt) } != 0 {
            unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) }
        } else {
            unsafe { MonitorFromWindow(0, MONITOR_DEFAULTTOPRIMARY) }
        };
        if monitor != 0 {
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                rcMonitor: RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                },
                rcWork: RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                },
                dwFlags: 0,
            };
            if unsafe { GetMonitorInfoW(monitor, &mut info) } != 0 {
                let work_w = (info.rcWork.right - info.rcWork.left) as f32;
                let work_h = (info.rcWork.bottom - info.rcWork.top) as f32;
                if work_w > 0.0 && work_h > 0.0 {
                    let mut dpi_x = 0u32;
                    let mut dpi_y = 0u32;
                    let dpi = if unsafe {
                        GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y)
                    } == 0
                        && dpi_x >= 72
                    {
                        dpi_x
                    } else {
                        cursor_monitor_dpi()
                    };
                    let dpi_scale = (dpi as f32 / 96.0).max(0.5);
                    let mut chrome_rect = RECT {
                        left: 0,
                        top: 0,
                        right: 0,
                        bottom: 0,
                    };
                    let adjusted = unsafe {
                        AdjustWindowRectExForDpi(
                            &mut chrome_rect,
                            WS_OVERLAPPEDWINDOW,
                            0,
                            WS_EX_APPWINDOW,
                            dpi,
                        )
                    } != 0
                        || unsafe {
                            AdjustWindowRectEx(
                                &mut chrome_rect,
                                WS_OVERLAPPEDWINDOW,
                                0,
                                WS_EX_APPWINDOW,
                            )
                        } != 0;
                    let (chrome_w, chrome_h) = if adjusted {
                        (
                            (chrome_rect.right - chrome_rect.left).max(0) as f32,
                            (chrome_rect.bottom - chrome_rect.top).max(0) as f32,
                        )
                    } else {
                        (16.0 * dpi_scale, 38.0 * dpi_scale)
                    };
                    let work_area = egui::Rect::from_min_size(
                        egui::pos2(info.rcWork.left as f32, info.rcWork.top as f32),
                        vec2(work_w, work_h),
                    );
                    return Some(MonitorWorkArea {
                        bounds_px: work_area,
                        chrome_px: [chrome_w, chrome_h],
                        scale: dpi_scale,
                    });
                }
            }
        }
    }

    None
}

fn default_window_placement(default_size: [f32; 2], min_size: [f32; 2]) -> WindowPlacement {
    WindowPlacement {
        inner_size: default_size,
        min_inner_size: min_size,
        position: None,
        work_logical_height: 760.0,
    }
}

pub fn window_placement_for_cursor(default_size: [f32; 2], min_size: [f32; 2]) -> WindowPlacement {
    let Some(work) = cursor_work_area() else {
        return default_window_placement(default_size, min_size);
    };
    let placement = compute_window_placement(
        work.bounds_px,
        work.chrome_px,
        work.scale,
        default_size,
        min_size,
    );
    update_auto_density(placement.work_logical_height, None);
    placement
}

pub fn full_height_window_for_cursor(
    default_size: [f32; 2],
    min_size: [f32; 2],
) -> (WindowPlacement, Option<egui::Rect>) {
    let Some(work) = cursor_work_area() else {
        return (default_window_placement(default_size, min_size), None);
    };
    let mut placement = compute_window_placement(
        work.bounds_px,
        work.chrome_px,
        work.scale,
        default_size,
        min_size,
    );
    let inner_height = (work.bounds_px.height() - work.chrome_px[1]).max(1.0) / work.scale;
    placement.inner_size[1] = inner_height;
    placement.min_inner_size[1] = min_size[1].min(inner_height);
    let width =
        (placement.inner_size[0] * work.scale + work.chrome_px[0]).min(work.bounds_px.width());
    let top_left = egui::pos2(
        (work.bounds_px.center().x - width * 0.5).round(),
        work.bounds_px.top(),
    );
    placement.position = Some(top_left / work.scale);
    update_auto_density(inner_height, None);
    (
        placement,
        Some(egui::Rect::from_min_size(
            top_left,
            vec2(width, work.bounds_px.height()),
        )),
    )
}

/// All companion windows share the same small brand mark. Decode once per process.
pub fn brand_icon() -> Option<&'static egui::IconData> {
    static ICON: std::sync::OnceLock<Option<egui::IconData>> = std::sync::OnceLock::new();
    ICON.get_or_init(|| {
        let image =
            image::load_from_memory(include_bytes!("../../../assets/kaixin-input-icon.png"))
                .ok()?
                .resize_exact(80, 80, image::imageops::FilterType::Lanczos3)
                .into_rgba8();
        Some(egui::IconData {
            width: image.width(),
            height: image.height(),
            rgba: image.into_raw(),
        })
    })
    .as_ref()
}

pub fn tool_viewport() -> egui::ViewportBuilder {
    let builder = egui::ViewportBuilder::default();
    match brand_icon() {
        Some(icon) => builder.with_icon(icon.clone()),
        None => builder,
    }
}

pub fn apply_window_placement(
    mut viewport: egui::ViewportBuilder,
    placement: WindowPlacement,
) -> egui::ViewportBuilder {
    viewport = viewport
        .with_inner_size(placement.inner_size)
        .with_min_inner_size(placement.min_inner_size);
    if let Some(pos) = placement.position {
        viewport = viewport.with_position(pos);
    }
    viewport
}

#[derive(Clone, Copy)]
pub struct UiPalette {
    pub style: UiDesignStyle,
    pub dark_mode: bool,
    pub control_radius: f32,
    pub card_radius: f32,
    pub badge_radius: f32,
    pub border_width: f32,
    pub app_bg: Color32,
    pub nav_bg: Color32,
    pub command_bar: Color32,
    pub surface: Color32,
    pub surface_alt: Color32,
    pub control_bg: Color32,
    pub control_hover: Color32,
    pub nav_hover: Color32,
    pub nav_selected: Color32,
    pub border: Color32,
    pub border_subtle: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_pressed: Color32,
    pub accent_soft: Color32,
    pub accent_text: Color32,
    pub warning: Color32,
    pub warning_soft: Color32,
    pub danger: Color32,
    pub danger_soft: Color32,
    pub success: Color32,
    pub success_soft: Color32,
    pub info_soft: Color32,
    pub row_hover: Color32,
    pub plate_bg: Color32,
    pub plate_text: Color32,
    pub plate_border: Color32,
    pub bevel_highlight: Color32,
    pub bevel_shadow: Color32,
    pub shadow_color: Color32,
}

impl UiPalette {
    // Separate solid action fills from the brighter accent used for text and icons.
    pub fn primary_fill(&self) -> Color32 {
        if self.style == UiDesignStyle::LinearDark {
            if self.dark_mode {
                Color32::from_rgb(110, 82, 214)
            } else {
                Color32::from_rgb(96, 70, 200)
            }
        } else {
            self.accent
        }
    }

    pub fn primary_text(&self) -> Color32 {
        if self.style == UiDesignStyle::LinearDark {
            Color32::WHITE
        } else {
            self.accent_text
        }
    }

    pub fn from_visuals(visuals: &egui::Visuals) -> Self {
        Self::for_style(active_design_style(), visuals.dark_mode)
    }

    pub fn for_style(style: UiDesignStyle, dark_mode: bool) -> Self {
        let control_radius = style.control_radius();
        let card_radius = style.card_radius();
        let badge_radius = style.badge_radius();
        let border_width = style.border_width();
        match style {
            UiDesignStyle::Win11Mica => {
                if dark_mode {
                    Self {
                        style,
                        dark_mode: true,
                        control_radius,
                        card_radius,
                        badge_radius,
                        border_width,
                        app_bg: Color32::from_rgb(30, 32, 36),
                        nav_bg: Color32::from_rgb(25, 27, 31),
                        command_bar: Color32::from_rgb(34, 36, 41),
                        surface: Color32::from_rgb(41, 44, 50),
                        surface_alt: Color32::from_rgb(35, 38, 43),
                        control_bg: Color32::from_rgb(48, 52, 58),
                        control_hover: Color32::from_rgb(56, 61, 68),
                        nav_hover: Color32::from_rgb(45, 50, 58),
                        nav_selected: Color32::from_rgb(52, 93, 135),
                        border: Color32::from_rgb(68, 73, 82),
                        border_subtle: Color32::from_rgb(50, 54, 62),
                        text: Color32::from_rgb(244, 246, 249),
                        muted: Color32::from_rgb(186, 194, 205),
                        accent: Color32::from_rgb(96, 180, 255),
                        accent_hover: Color32::from_rgb(135, 199, 255),
                        accent_pressed: Color32::from_rgb(67, 156, 235),
                        accent_soft: Color32::from_rgb(39, 64, 92),
                        accent_text: Color32::from_rgb(16, 20, 26),
                        warning: Color32::from_rgb(255, 202, 109),
                        warning_soft: Color32::from_rgb(66, 52, 30),
                        danger: Color32::from_rgb(255, 112, 112),
                        danger_soft: Color32::from_rgb(66, 34, 34),
                        success: Color32::from_rgb(96, 180, 255),
                        success_soft: Color32::from_rgb(28, 58, 48),
                        info_soft: Color32::from_rgb(38, 48, 58),
                        row_hover: Color32::from_rgb(48, 54, 64),
                        plate_bg: Color32::from_rgb(35, 38, 43),
                        plate_text: Color32::from_rgb(244, 246, 249),
                        plate_border: Color32::from_rgb(68, 73, 82),
                        bevel_highlight: Color32::from_white_alpha(26),
                        bevel_shadow: Color32::from_black_alpha(48),
                        shadow_color: Color32::from_black_alpha(64),
                    }
                } else {
                    Self {
                        style,
                        dark_mode: false,
                        control_radius,
                        card_radius,
                        badge_radius,
                        border_width,
                        app_bg: Color32::from_rgb(240, 242, 245),
                        nav_bg: Color32::from_rgb(231, 234, 239),
                        command_bar: Color32::from_rgb(238, 240, 244),
                        surface: Color32::from_rgb(250, 251, 252),
                        surface_alt: Color32::from_rgb(236, 240, 245),
                        control_bg: Color32::WHITE,
                        control_hover: Color32::from_rgb(229, 237, 246),
                        nav_hover: Color32::from_rgb(216, 225, 236),
                        nav_selected: Color32::from_rgb(0, 103, 192),
                        border: Color32::from_rgb(172, 180, 190),
                        border_subtle: Color32::from_rgb(202, 209, 218),
                        text: Color32::from_rgb(30, 35, 42),
                        muted: Color32::from_rgb(90, 98, 110),
                        accent: Color32::from_rgb(0, 103, 192),
                        accent_hover: Color32::from_rgb(16, 118, 208),
                        accent_pressed: Color32::from_rgb(0, 84, 158),
                        accent_soft: Color32::from_rgb(222, 236, 250),
                        accent_text: Color32::WHITE,
                        warning: Color32::from_rgb(157, 93, 0),
                        warning_soft: Color32::from_rgb(255, 246, 224),
                        danger: Color32::from_rgb(190, 45, 45),
                        danger_soft: Color32::from_rgb(255, 235, 235),
                        success: Color32::from_rgb(15, 123, 15),
                        success_soft: Color32::from_rgb(226, 246, 234),
                        info_soft: Color32::from_rgb(232, 241, 248),
                        row_hover: Color32::from_rgb(231, 238, 247),
                        plate_bg: Color32::from_rgb(236, 240, 245),
                        plate_text: Color32::from_rgb(30, 35, 42),
                        plate_border: Color32::from_rgb(186, 194, 204),
                        bevel_highlight: Color32::from_white_alpha(150),
                        bevel_shadow: Color32::from_black_alpha(28),
                        shadow_color: Color32::from_black_alpha(26),
                    }
                }
            }
            UiDesignStyle::MacosBento => {
                if dark_mode {
                    Self {
                        style,
                        dark_mode: true,
                        control_radius,
                        card_radius,
                        badge_radius,
                        border_width,
                        app_bg: Color32::from_rgb(26, 27, 32),
                        nav_bg: Color32::from_rgb(33, 35, 42),
                        command_bar: Color32::from_rgb(36, 39, 48),
                        surface: Color32::from_rgb(40, 43, 52),
                        surface_alt: Color32::from_rgb(47, 50, 60),
                        control_bg: Color32::from_rgb(54, 58, 70),
                        control_hover: Color32::from_rgb(65, 70, 84),
                        nav_hover: Color32::from_rgb(49, 53, 66),
                        nav_selected: Color32::from_rgb(10, 132, 255),
                        border: Color32::from_rgb(76, 81, 96),
                        border_subtle: Color32::from_rgb(57, 61, 74),
                        text: Color32::from_rgb(245, 246, 250),
                        muted: Color32::from_rgb(172, 178, 194),
                        accent: Color32::from_rgb(10, 132, 255),
                        accent_hover: Color32::from_rgb(56, 156, 255),
                        accent_pressed: Color32::from_rgb(0, 110, 224),
                        accent_soft: Color32::from_rgb(32, 68, 112),
                        accent_text: Color32::WHITE,
                        warning: Color32::from_rgb(255, 214, 10),
                        warning_soft: Color32::from_rgb(70, 56, 22),
                        danger: Color32::from_rgb(255, 69, 58),
                        danger_soft: Color32::from_rgb(72, 30, 32),
                        success: Color32::from_rgb(48, 209, 88),
                        success_soft: Color32::from_rgb(26, 64, 42),
                        info_soft: Color32::from_rgb(34, 56, 86),
                        row_hover: Color32::from_rgb(50, 55, 68),
                        plate_bg: Color32::from_rgb(47, 50, 60),
                        plate_text: Color32::from_rgb(245, 246, 250),
                        plate_border: Color32::from_rgb(76, 81, 96),
                        bevel_highlight: Color32::from_white_alpha(28),
                        bevel_shadow: Color32::from_black_alpha(52),
                        shadow_color: Color32::from_black_alpha(62),
                    }
                } else {
                    Self {
                        style,
                        dark_mode: false,
                        control_radius,
                        card_radius,
                        badge_radius,
                        border_width,
                        app_bg: Color32::from_rgb(242, 243, 247),
                        nav_bg: Color32::from_rgb(233, 235, 241),
                        command_bar: Color32::from_rgb(249, 250, 253),
                        surface: Color32::from_rgb(255, 255, 255),
                        surface_alt: Color32::from_rgb(245, 246, 250),
                        control_bg: Color32::from_rgb(248, 249, 252),
                        control_hover: Color32::from_rgb(232, 240, 254),
                        nav_hover: Color32::from_rgb(220, 226, 238),
                        nav_selected: Color32::from_rgb(0, 122, 255),
                        border: Color32::from_rgb(200, 205, 216),
                        border_subtle: Color32::from_rgb(224, 227, 235),
                        text: Color32::from_rgb(28, 28, 30),
                        muted: Color32::from_rgb(108, 112, 122),
                        accent: Color32::from_rgb(0, 122, 255),
                        accent_hover: Color32::from_rgb(24, 138, 255),
                        accent_pressed: Color32::from_rgb(0, 98, 204),
                        accent_soft: Color32::from_rgb(225, 239, 255),
                        accent_text: Color32::WHITE,
                        warning: Color32::from_rgb(180, 105, 0),
                        warning_soft: Color32::from_rgb(255, 245, 220),
                        danger: Color32::from_rgb(215, 40, 40),
                        danger_soft: Color32::from_rgb(255, 234, 234),
                        success: Color32::from_rgb(30, 150, 65),
                        success_soft: Color32::from_rgb(226, 248, 233),
                        info_soft: Color32::from_rgb(229, 241, 255),
                        row_hover: Color32::from_rgb(236, 242, 252),
                        plate_bg: Color32::from_rgb(245, 246, 250),
                        plate_text: Color32::from_rgb(28, 28, 30),
                        plate_border: Color32::from_rgb(208, 212, 222),
                        bevel_highlight: Color32::from_white_alpha(180),
                        bevel_shadow: Color32::from_black_alpha(26),
                        shadow_color: Color32::from_black_alpha(24),
                    }
                }
            }
            UiDesignStyle::LinearDark if !dark_mode => Self {
                style,
                dark_mode: false,
                control_radius,
                card_radius,
                badge_radius,
                border_width,
                app_bg: Color32::from_rgb(246, 247, 251),
                nav_bg: Color32::from_rgb(246, 247, 251),
                command_bar: Color32::from_rgb(255, 255, 255),
                surface: Color32::from_rgb(255, 255, 255),
                surface_alt: Color32::from_rgb(245, 244, 252),
                control_bg: Color32::from_rgb(255, 255, 255),
                control_hover: Color32::from_rgb(241, 238, 255),
                nav_hover: Color32::from_rgb(241, 238, 255),
                nav_selected: Color32::from_rgb(234, 229, 255),
                border: Color32::from_rgb(216, 217, 229),
                border_subtle: Color32::from_rgb(230, 231, 237),
                text: Color32::from_rgb(32, 33, 42),
                muted: Color32::from_rgb(104, 107, 120),
                accent: Color32::from_rgb(85, 56, 188),
                accent_hover: Color32::from_rgb(80, 54, 181),
                accent_pressed: Color32::from_rgb(65, 41, 149),
                accent_soft: Color32::from_rgb(234, 229, 255),
                accent_text: Color32::from_rgb(255, 255, 255),
                warning: Color32::from_rgb(137, 84, 0),
                warning_soft: Color32::from_rgb(255, 243, 216),
                danger: Color32::from_rgb(178, 38, 67),
                danger_soft: Color32::from_rgb(255, 232, 238),
                success: Color32::from_rgb(18, 103, 78),
                success_soft: Color32::from_rgb(226, 247, 237),
                info_soft: Color32::from_rgb(241, 238, 255),
                row_hover: Color32::from_rgb(247, 246, 253),
                plate_bg: Color32::from_rgb(246, 247, 251),
                plate_text: Color32::from_rgb(32, 33, 42),
                plate_border: Color32::from_rgb(216, 217, 229),
                bevel_highlight: Color32::from_white_alpha(36),
                bevel_shadow: Color32::from_black_alpha(64),
                shadow_color: Color32::from_black_alpha(24),
            },
            UiDesignStyle::LinearDark => Self {
                style,
                dark_mode: true,
                control_radius,
                card_radius,
                badge_radius,
                border_width,
                app_bg: Color32::from_rgb(23, 23, 28),
                nav_bg: Color32::from_rgb(23, 23, 28),
                command_bar: Color32::from_rgb(34, 34, 41),
                surface: Color32::from_rgb(34, 34, 41),
                surface_alt: Color32::from_rgb(43, 42, 52),
                control_bg: Color32::from_rgb(41, 41, 48),
                control_hover: Color32::from_rgb(52, 48, 71),
                nav_hover: Color32::from_rgb(52, 48, 71),
                nav_selected: Color32::from_rgb(65, 55, 102),
                border: Color32::from_rgb(72, 72, 82),
                border_subtle: Color32::from_rgb(55, 55, 64),
                text: Color32::from_rgb(242, 242, 245),
                muted: Color32::from_rgb(168, 169, 182),
                accent: Color32::from_rgb(182, 168, 255),
                accent_hover: Color32::from_rgb(202, 191, 255),
                accent_pressed: Color32::from_rgb(163, 145, 255),
                accent_soft: Color32::from_rgb(65, 55, 102),
                accent_text: Color32::from_rgb(25, 19, 39),
                warning: Color32::from_rgb(249, 194, 105),
                warning_soft: Color32::from_rgb(72, 54, 34),
                danger: Color32::from_rgb(255, 145, 158),
                danger_soft: Color32::from_rgb(75, 37, 52),
                success: Color32::from_rgb(100, 220, 178),
                success_soft: Color32::from_rgb(23, 60, 54),
                info_soft: Color32::from_rgb(52, 48, 71),
                row_hover: Color32::from_rgb(43, 41, 57),
                plate_bg: Color32::from_rgb(34, 34, 41),
                plate_text: Color32::from_rgb(242, 242, 245),
                plate_border: Color32::from_rgb(72, 72, 82),
                bevel_highlight: Color32::from_white_alpha(36),
                bevel_shadow: Color32::from_black_alpha(64),
                shadow_color: Color32::from_black_alpha(72),
            },
            UiDesignStyle::OrientalInk => {
                if dark_mode {
                    // Night ink stone (端砚夜墨)
                    Self {
                        style,
                        dark_mode: true,
                        control_radius,
                        card_radius,
                        badge_radius,
                        border_width,
                        app_bg: Color32::from_rgb(26, 26, 24),
                        nav_bg: Color32::from_rgb(22, 22, 20),
                        command_bar: Color32::from_rgb(30, 30, 28),
                        surface: Color32::from_rgb(36, 36, 33),
                        surface_alt: Color32::from_rgb(43, 42, 38),
                        control_bg: Color32::from_rgb(48, 47, 43),
                        control_hover: Color32::from_rgb(58, 56, 51),
                        nav_hover: Color32::from_rgb(45, 44, 40),
                        nav_selected: Color32::from_rgb(188, 62, 52),
                        border: Color32::from_rgb(82, 79, 72),
                        border_subtle: Color32::from_rgb(58, 56, 50),
                        text: Color32::from_rgb(238, 233, 222),
                        muted: Color32::from_rgb(176, 170, 158),
                        accent: Color32::from_rgb(209, 78, 66),
                        accent_hover: Color32::from_rgb(226, 98, 86),
                        accent_pressed: Color32::from_rgb(178, 56, 46),
                        accent_soft: Color32::from_rgb(76, 38, 34),
                        accent_text: Color32::from_rgb(252, 249, 242),
                        warning: Color32::from_rgb(228, 176, 82),
                        warning_soft: Color32::from_rgb(66, 52, 24),
                        danger: Color32::from_rgb(226, 88, 78),
                        danger_soft: Color32::from_rgb(68, 30, 28),
                        success: Color32::from_rgb(78, 176, 152),
                        success_soft: Color32::from_rgb(26, 56, 50),
                        info_soft: Color32::from_rgb(38, 52, 54),
                        row_hover: Color32::from_rgb(46, 45, 41),
                        plate_bg: Color32::from_rgb(43, 42, 38),
                        plate_text: Color32::from_rgb(238, 233, 222),
                        plate_border: Color32::from_rgb(82, 79, 72),
                        bevel_highlight: Color32::from_white_alpha(26),
                        bevel_shadow: Color32::from_black_alpha(52),
                        shadow_color: Color32::from_black_alpha(64),
                    }
                } else {
                    // Warm Rice Paper & Cinnabar Seal (宣纸水墨 · 朱砂玉青)
                    Self {
                        style,
                        dark_mode: false,
                        control_radius,
                        card_radius,
                        badge_radius,
                        border_width,
                        app_bg: Color32::from_rgb(246, 242, 233),
                        nav_bg: Color32::from_rgb(238, 233, 221),
                        command_bar: Color32::from_rgb(241, 236, 225),
                        surface: Color32::from_rgb(252, 249, 242),
                        surface_alt: Color32::from_rgb(240, 235, 223),
                        control_bg: Color32::from_rgb(254, 252, 247),
                        control_hover: Color32::from_rgb(236, 228, 214),
                        nav_hover: Color32::from_rgb(227, 220, 206),
                        nav_selected: Color32::from_rgb(176, 48, 40),
                        border: Color32::from_rgb(184, 175, 158),
                        border_subtle: Color32::from_rgb(214, 206, 190),
                        text: Color32::from_rgb(32, 33, 34),
                        muted: Color32::from_rgb(102, 98, 90),
                        accent: Color32::from_rgb(176, 48, 40),
                        accent_hover: Color32::from_rgb(196, 62, 52),
                        accent_pressed: Color32::from_rgb(146, 36, 30),
                        accent_soft: Color32::from_rgb(245, 226, 220),
                        accent_text: Color32::from_rgb(254, 252, 247),
                        warning: Color32::from_rgb(162, 102, 16),
                        warning_soft: Color32::from_rgb(250, 239, 214),
                        danger: Color32::from_rgb(176, 48, 40),
                        danger_soft: Color32::from_rgb(248, 226, 222),
                        success: Color32::from_rgb(43, 122, 107),
                        success_soft: Color32::from_rgb(223, 240, 235),
                        info_soft: Color32::from_rgb(228, 237, 234),
                        row_hover: Color32::from_rgb(242, 236, 224),
                        plate_bg: Color32::from_rgb(240, 235, 223),
                        plate_text: Color32::from_rgb(32, 33, 34),
                        plate_border: Color32::from_rgb(184, 175, 158),
                        bevel_highlight: Color32::from_white_alpha(140),
                        bevel_shadow: Color32::from_black_alpha(26),
                        shadow_color: Color32::from_black_alpha(22),
                    }
                }
            }
            UiDesignStyle::TactileIndustrial => {
                if dark_mode {
                    // Anodized Gunmetal & Industrial Orange (深空枪灰工程版)
                    Self {
                        style,
                        dark_mode: true,
                        control_radius,
                        card_radius,
                        badge_radius,
                        border_width,
                        app_bg: Color32::from_rgb(28, 30, 31),
                        nav_bg: Color32::from_rgb(22, 24, 25),
                        command_bar: Color32::from_rgb(25, 27, 29),
                        surface: Color32::from_rgb(37, 40, 42),
                        surface_alt: Color32::from_rgb(44, 47, 50),
                        control_bg: Color32::from_rgb(49, 53, 56),
                        control_hover: Color32::from_rgb(62, 66, 70),
                        nav_hover: Color32::from_rgb(42, 45, 48),
                        nav_selected: Color32::from_rgb(255, 85, 0),
                        border: Color32::from_rgb(86, 91, 96),
                        border_subtle: Color32::from_rgb(58, 62, 66),
                        text: Color32::from_rgb(242, 240, 234),
                        muted: Color32::from_rgb(174, 174, 168),
                        accent: Color32::from_rgb(255, 85, 0),
                        accent_hover: Color32::from_rgb(255, 112, 38),
                        accent_pressed: Color32::from_rgb(218, 68, 0),
                        accent_soft: Color32::from_rgb(82, 42, 22),
                        accent_text: Color32::from_rgb(20, 21, 22),
                        warning: Color32::from_rgb(245, 176, 36),
                        warning_soft: Color32::from_rgb(68, 52, 18),
                        danger: Color32::from_rgb(242, 72, 58),
                        danger_soft: Color32::from_rgb(72, 28, 24),
                        success: Color32::from_rgb(46, 194, 118),
                        success_soft: Color32::from_rgb(22, 58, 40),
                        info_soft: Color32::from_rgb(38, 48, 56),
                        row_hover: Color32::from_rgb(48, 52, 55),
                        plate_bg: Color32::from_rgb(26, 28, 30),
                        plate_text: Color32::from_rgb(238, 234, 224),
                        plate_border: Color32::from_rgb(76, 80, 84),
                        bevel_highlight: Color32::from_white_alpha(30),
                        bevel_shadow: Color32::from_black_alpha(64),
                        shadow_color: Color32::from_black_alpha(64),
                    }
                } else {
                    // Style 5 Default: Teenage Engineering Matte Aluminum & Industrial Orange
                    Self {
                        style,
                        dark_mode: false,
                        control_radius,
                        card_radius,
                        badge_radius,
                        border_width,
                        app_bg: Color32::from_rgb(232, 229, 221),
                        nav_bg: Color32::from_rgb(221, 217, 208),
                        command_bar: Color32::from_rgb(225, 221, 212),
                        surface: Color32::from_rgb(244, 242, 236),
                        surface_alt: Color32::from_rgb(235, 232, 224),
                        control_bg: Color32::from_rgb(250, 248, 243),
                        control_hover: Color32::from_rgb(255, 237, 226),
                        nav_hover: Color32::from_rgb(208, 204, 194),
                        nav_selected: Color32::from_rgb(255, 85, 0),
                        border: Color32::from_rgb(148, 144, 136),
                        border_subtle: Color32::from_rgb(188, 184, 174),
                        text: Color32::from_rgb(24, 25, 26),
                        muted: Color32::from_rgb(92, 90, 84),
                        accent: Color32::from_rgb(255, 85, 0),
                        accent_hover: Color32::from_rgb(230, 72, 0),
                        accent_pressed: Color32::from_rgb(196, 58, 0),
                        accent_soft: Color32::from_rgb(255, 226, 208),
                        accent_text: Color32::from_rgb(24, 25, 26),
                        warning: Color32::from_rgb(184, 98, 0),
                        warning_soft: Color32::from_rgb(252, 238, 206),
                        danger: Color32::from_rgb(204, 38, 28),
                        danger_soft: Color32::from_rgb(252, 226, 222),
                        success: Color32::from_rgb(24, 132, 74),
                        success_soft: Color32::from_rgb(218, 242, 226),
                        info_soft: Color32::from_rgb(226, 233, 238),
                        row_hover: Color32::from_rgb(238, 233, 222),
                        plate_bg: Color32::from_rgb(44, 46, 48),
                        plate_text: Color32::from_rgb(246, 242, 230),
                        plate_border: Color32::from_rgb(76, 78, 80),
                        bevel_highlight: Color32::from_white_alpha(110),
                        bevel_shadow: Color32::from_black_alpha(46),
                        shadow_color: Color32::from_black_alpha(30),
                    }
                }
            }
        }
    }
}

pub fn saved_theme_preference() -> egui::ThemePreference {
    match crate::tool_prefs::ui_theme_preference()
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "dark" => egui::ThemePreference::Dark,
        "system" => egui::ThemePreference::System,
        _ => egui::ThemePreference::Light,
    }
}

pub fn effective_theme_preference(_style: UiDesignStyle) -> egui::ThemePreference {
    saved_theme_preference()
}

pub fn theme_preference_as_config(pref: egui::ThemePreference) -> &'static str {
    match pref {
        egui::ThemePreference::Dark => "dark",
        egui::ThemePreference::System => "system",
        egui::ThemePreference::Light => "light",
    }
}

pub fn sync_theme_from_prefs(ctx: &egui::Context) -> egui::ThemePreference {
    let style = UiDesignStyle::from_config(&crate::tool_prefs::ui_design_style());
    set_active_design_style(style);
    let density = UiLayoutDensity::from_config(&crate::tool_prefs::ui_layout_density());
    set_active_layout_density(density);
    let zoom = UiZoomScale::from_config(&crate::tool_prefs::ui_zoom_scale());
    set_active_zoom_scale(zoom);
    ctx.set_zoom_factor(zoom.factor());
    let pref = effective_theme_preference(style);
    ctx.set_theme(pref);
    pref
}

pub fn save_theme_preference(pref: egui::ThemePreference) {
    let _ = crate::tool_prefs::set_ui_theme_preference(theme_preference_as_config(pref));
}

pub fn clear_color_for_visuals(visuals: &egui::Visuals) -> [f32; 4] {
    UiPalette::from_visuals(visuals)
        .app_bg
        .to_normalized_gamma_f32()
}

pub fn apply_palette_to_visuals(visuals: &mut egui::Visuals, palette: UiPalette) {
    let radius = egui::Rounding::same(palette.control_radius);
    let card_radius = egui::Rounding::same(palette.card_radius);
    visuals.window_rounding = card_radius;
    visuals.menu_rounding = radius;
    visuals.window_fill = palette.surface;
    visuals.window_stroke = Stroke::new(1.0_f32, palette.border);
    visuals.window_shadow = Shadow {
        offset: vec2(0.0, 6.0),
        blur: 16.0,
        spread: 0.0,
        color: palette.shadow_color,
    };
    visuals.popup_shadow = Shadow {
        offset: vec2(0.0, 4.0),
        blur: 10.0,
        spread: 0.0,
        color: palette.shadow_color,
    };
    visuals.panel_fill = palette.app_bg;
    visuals.extreme_bg_color = palette.control_bg;
    visuals.faint_bg_color = palette.surface_alt;
    visuals.code_bg_color = palette.surface_alt;
    visuals.widgets.noninteractive.bg_fill = palette.surface;
    visuals.widgets.noninteractive.weak_bg_fill = palette.surface_alt;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, palette.border_subtle);
    visuals.widgets.noninteractive.fg_stroke.color = palette.text;
    visuals.widgets.noninteractive.rounding = radius;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.5_f32, palette.text);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.5_f32, palette.text);
    visuals.widgets.active.fg_stroke = Stroke::new(1.5_f32, palette.text);
    visuals.widgets.open.fg_stroke.color = palette.text;
    visuals.widgets.inactive.bg_fill = palette.control_bg;
    visuals.widgets.inactive.weak_bg_fill = palette.control_bg;
    visuals.widgets.hovered.bg_fill = palette.control_hover;
    visuals.widgets.hovered.weak_bg_fill = palette.control_hover;
    visuals.widgets.active.bg_fill = palette.accent_soft;
    visuals.widgets.active.weak_bg_fill = palette.accent_soft;
    visuals.widgets.open.bg_fill = palette.control_hover;
    visuals.widgets.open.weak_bg_fill = palette.control_hover;
    visuals.widgets.inactive.bg_stroke = Stroke::new(palette.border_width, palette.border);
    visuals.widgets.hovered.bg_stroke = Stroke::new(palette.border_width, palette.accent_hover);
    visuals.widgets.active.bg_stroke = Stroke::new(1.5_f32, palette.accent_pressed);
    visuals.widgets.open.bg_stroke = Stroke::new(palette.border_width, palette.accent);
    visuals.widgets.inactive.rounding = radius;
    visuals.widgets.hovered.rounding = radius;
    visuals.widgets.active.rounding = radius;
    visuals.widgets.open.rounding = radius;
    visuals.selection.bg_fill = palette.accent_soft;
    visuals.selection.stroke = Stroke::new(palette.border_width, palette.accent);
    visuals.hyperlink_color = palette.accent;
    visuals.text_cursor.stroke = Stroke::new(2.0_f32, palette.accent);
}

pub fn apply_tool_style(ctx: &egui::Context) {
    let active = active_design_style();
    for (theme, dark_mode) in [(egui::Theme::Light, false), (egui::Theme::Dark, true)] {
        ctx.style_mut_of(theme, |style| {
            let palette = UiPalette::for_style(active, dark_mode);
            style.spacing.item_spacing = vec2(SPACE_SM, SPACE_SM);
            style.spacing.button_padding = vec2(SPACE_MD, 6.0);
            style.spacing.interact_size.y = CONTROL_HEIGHT;
            style
                .text_styles
                .insert(TextStyle::Heading, FontId::proportional(22.0));
            style
                .text_styles
                .insert(TextStyle::Small, FontId::proportional(13.0));
            style
                .text_styles
                .insert(TextStyle::Body, FontId::proportional(14.0));
            style
                .text_styles
                .insert(TextStyle::Button, FontId::proportional(14.0));
            apply_palette_to_visuals(&mut style.visuals, palette);
        });
    }
}

pub fn surface_card(ui: &mut Ui, selected: bool, add: impl FnOnce(&mut Ui)) -> egui::Response {
    let palette = UiPalette::from_visuals(ui.visuals());
    Frame::none()
        .fill(if selected {
            palette.accent_soft
        } else {
            palette.surface
        })
        .stroke(Stroke::new(
            palette.border_width,
            if selected {
                palette.accent
            } else {
                palette.border_subtle
            },
        ))
        .rounding(palette.card_radius)
        .inner_margin(Margin::symmetric(SPACE_MD, 10.0))
        .show(ui, add)
        .response
}

pub fn status_pill(ui: &mut Ui, text: &str, danger: bool) {
    let palette = UiPalette::from_visuals(ui.visuals());
    let (fill, color) = if danger {
        (palette.danger_soft, palette.danger)
    } else {
        (palette.surface_alt, palette.text)
    };
    Frame::none()
        .fill(fill)
        .rounding(palette.badge_radius)
        .inner_margin(Margin::symmetric(10.0, SPACE_XS))
        .show(ui, |ui| {
            ui.label(RichText::new(text).small().color(color));
        });
}

pub fn empty_state(ui: &mut Ui, symbol: &str, title: &str, hint: &str) {
    let palette = UiPalette::from_visuals(ui.visuals());
    ui.vertical_centered(|ui| {
        ui.add_space(SPACE_XL * 2.0);
        ui.label(RichText::new(symbol).size(32.0).color(palette.accent));
        ui.add_space(SPACE_SM);
        ui.label(RichText::new(title).strong().size(17.0).color(palette.text));
        ui.add_space(SPACE_XS);
        ui.label(RichText::new(hint).color(palette.muted));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raycast_is_default_and_keeps_saved_styles() {
        for name in ["", "raycast", "linear_dark", "unknown"] {
            assert_eq!(UiDesignStyle::from_config(name), UiDesignStyle::default());
        }
        let style = UiDesignStyle::default();
        assert_eq!(style, UiDesignStyle::LinearDark);
        assert_eq!(style.matched_candidate_skin(false), "raycast-light");
        assert_eq!(style.matched_candidate_skin(true), "raycast");
        let palette = UiPalette::for_style(style, false);
        assert!(!palette.dark_mode);
        assert!(UiPalette::for_style(style, true).dark_mode);
        assert_eq!(palette.primary_text(), Color32::WHITE);
        assert_ne!(palette.primary_fill(), palette.accent);
        assert_eq!(
            UiDesignStyle::from_config("tactile"),
            UiDesignStyle::TactileIndustrial
        );
    }

    #[test]
    fn all_five_design_styles_roundtrip_and_produce_distinct_palettes() {
        for style in UiDesignStyle::ALL {
            assert_eq!(UiDesignStyle::from_config(style.as_config()), style);
            let light = UiPalette::for_style(style, false);
            let dark = UiPalette::for_style(style, true);
            assert_eq!(light.style, style);
            assert_eq!(dark.style, style);
        }
        let s1 = UiPalette::for_style(UiDesignStyle::Win11Mica, false);
        let s2 = UiPalette::for_style(UiDesignStyle::MacosBento, false);
        let s3 = UiPalette::for_style(UiDesignStyle::LinearDark, false);
        let s4 = UiPalette::for_style(UiDesignStyle::OrientalInk, false);
        let s5 = UiPalette::for_style(UiDesignStyle::TactileIndustrial, false);
        assert_ne!(s1.app_bg, s5.app_bg);
        assert_ne!(s2.card_radius, s5.card_radius);
        assert_ne!(s3.app_bg, s4.app_bg);
        assert_ne!(s4.accent, s5.accent);
        assert_eq!(s2.badge_radius, FLOATING_RADIUS);
        assert!(s1.badge_radius <= 6.0);
        assert!(s3.badge_radius <= 6.0);
        assert!(s4.badge_radius <= 4.0);
        assert!(s5.badge_radius <= 4.0);
        for style in UiDesignStyle::ALL {
            assert!(!style.label().contains("风格 "));
            assert!(!style.matched_candidate_skin(false).is_empty());
            assert!(!style.matched_candidate_skin(true).is_empty());
        }
    }

    #[test]
    fn layout_density_roundtrips_and_scales_monotonically() {
        assert_eq!(UiLayoutDensity::default(), UiLayoutDensity::Compact);
        assert_eq!(UiLayoutDensity::from_config(""), UiLayoutDensity::Compact);
        for density in UiLayoutDensity::ALL {
            assert_eq!(UiLayoutDensity::from_config(density.as_config()), density);
        }
        assert_eq!(
            UiLayoutDensity::Auto.resolve_for_height(680.0),
            UiLayoutDensity::Compact
        );
        assert_eq!(
            UiLayoutDensity::Auto.resolve_for_height(760.0),
            UiLayoutDensity::Standard
        );
        assert_eq!(
            UiLayoutDensity::Auto.resolve_for_height(1040.0),
            UiLayoutDensity::Relaxed
        );
        let compact = UiLayoutDensity::Compact.metrics();
        let standard = UiLayoutDensity::Standard.metrics();
        let relaxed = UiLayoutDensity::Relaxed.metrics();
        assert!(compact.nav_width < standard.nav_width);
        assert!(compact.nav_item_height < standard.nav_item_height);
        assert!(standard.nav_item_height < relaxed.nav_item_height);
        assert!(compact.row_height < standard.row_height);
        assert!(standard.row_height < relaxed.row_height);
        assert!(compact.card_gap < standard.card_gap);
        assert!(standard.card_gap < relaxed.card_gap);
        assert!(compact.two_column_threshold < standard.two_column_threshold);
        assert!(standard.two_column_threshold < relaxed.two_column_threshold);
    }

    #[test]
    fn zoom_scale_roundtrips() {
        assert_eq!(UiZoomScale::default(), UiZoomScale::Z100);
        for zoom in UiZoomScale::ALL {
            assert_eq!(UiZoomScale::from_config(zoom.as_config()), zoom);
        }
        assert!(UiZoomScale::Z90.factor() < UiZoomScale::Z100.factor());
        assert!(UiZoomScale::Z100.factor() < UiZoomScale::Z110.factor());
        assert!(UiZoomScale::Z110.factor() < UiZoomScale::Z125.factor());
    }

    #[test]
    fn window_placement_fits_and_centers_across_windows_dpi_matrix() {
        let cases = [
            // (work_w_px, work_h_px, dpi_scale)
            (1366.0, 728.0, 1.0),
            (1920.0, 1040.0, 1.0),
            (1920.0, 1020.0, 1.5),
            (2560.0, 1390.0, 1.25),
            (3840.0, 2080.0, 2.0),
        ];
        for (work_w, work_h, scale) in cases {
            let placement = compute_window_placement(
                egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(work_w, work_h)),
                [16.0 * scale, 38.0 * scale],
                scale,
                [960.0, 860.0],
                [780.0, 680.0],
            );
            assert!(
                placement.inner_size[1] <= 860.0,
                "height must not stretch past default 860 on {work_w}x{work_h}@{scale}"
            );
            assert!(
                placement.inner_size[1] * scale + 38.0 * scale <= work_h + 1.0,
                "outer window must fit work height on {work_w}x{work_h}@{scale}"
            );
            assert!(placement.min_inner_size[0] <= placement.inner_size[0]);
            assert!(placement.min_inner_size[1] <= placement.inner_size[1]);
            let pos = placement.position.unwrap();
            assert!(pos.x >= 0.0 && pos.y >= 0.0);
        }
    }
}
