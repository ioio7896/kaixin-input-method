//! Native region-selection overlay for an already captured desktop frame.
//!
//! The selector is deliberately independent from the capture backend. WGC,
//! DXGI duplication, or tests can provide an RGBA image plus its origin in the
//! Windows virtual-desktop coordinate space. The returned [`CaptureRect`]
//! uses the same global coordinates, including negative monitor positions.

use crate::windows_graphics_capture::{CaptureRect, CapturedFrame};
use image::RgbaImage;
use std::fmt;

/// Caller owns the returned font and must delete it after controls stop using it.
///
/// # Safety
/// A nonzero result is an owned GDI font. The caller must keep it alive while it
/// is selected into a DC or used by a control, then release it once with DeleteObject.
#[cfg(windows)]
pub unsafe fn create_screenshot_ui_font(dpi: u32, logical_pixels: i32) -> isize {
    use windows_sys::Win32::Graphics::Gdi::{CreateFontIndirectW, LOGFONTW};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, NONCLIENTMETRICSW, SPI_GETNONCLIENTMETRICS,
    };
    let mut metrics: NONCLIENTMETRICSW = std::mem::zeroed();
    metrics.cbSize = std::mem::size_of::<NONCLIENTMETRICSW>() as u32;
    let mut font: LOGFONTW = if SystemParametersInfoW(
        SPI_GETNONCLIENTMETRICS,
        metrics.cbSize,
        (&mut metrics as *mut NONCLIENTMETRICSW).cast(),
        0,
    ) != 0
    {
        metrics.lfMessageFont
    } else {
        std::mem::zeroed()
    };
    font.lfHeight = -((i64::from(logical_pixels) * i64::from(dpi.max(96)) + 48) / 96) as i32;
    font.lfWeight = 400;
    CreateFontIndirectW(&font)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RegionSelectorError {
    message: String,
}

#[derive(Clone, Copy, Debug)]
pub struct RegionSelectorOptions {
    pub confirm_on_release: bool,
    pub show_instructions: bool,
    pub show_quick_actions: bool,
    pub ocr_available: bool,
    pub confirm_label: &'static str,
}

impl Default for RegionSelectorOptions {
    fn default() -> Self {
        Self {
            confirm_on_release: false,
            show_instructions: true,
            show_quick_actions: true,
            ocr_available: true,
            confirm_label: "完成",
        }
    }
}

impl RegionSelectorError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for RegionSelectorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for RegionSelectorError {}

/// Opens a modal, topmost selector over the bounds represented by `frame`.
///
/// `Ok(Some(rect))` is a confirmed global-coordinate selection, `Ok(None)`
/// means that the user pressed Escape/right-clicked/closed the overlay, and an
/// `Err` indicates that the native overlay could not be created or painted.
pub fn select_region(frame: &CapturedFrame) -> Result<Option<CaptureRect>, RegionSelectorError> {
    select_region_with_options(frame, RegionSelectorOptions::default())
}

pub fn select_region_with_options(
    frame: &CapturedFrame,
    options: RegionSelectorOptions,
) -> Result<Option<CaptureRect>, RegionSelectorError> {
    select_region_from_image_with_options(&frame.image, frame.origin_x, frame.origin_y, options)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RegionAction {
    Configured,
    Copy,
    SaveAs,
    Ocr,
    Annotate,
    Pin,
}

fn quick_action_for_key(key: u32, ocr_available: bool) -> Option<RegionAction> {
    match key {
        0x43 => Some(RegionAction::Copy),
        0x53 => Some(RegionAction::SaveAs),
        0x4F if ocr_available => Some(RegionAction::Ocr),
        0x41 => Some(RegionAction::Annotate),
        0x50 => Some(RegionAction::Pin),
        _ => None,
    }
}

#[cfg(test)]
mod quick_action_tests {
    use super::{quick_action_for_key, RegionAction};

    #[test]
    fn shortcut_actions_respect_ocr_availability() {
        assert_eq!(quick_action_for_key(0x43, false), Some(RegionAction::Copy));
        assert_eq!(
            quick_action_for_key(0x53, false),
            Some(RegionAction::SaveAs)
        );
        assert_eq!(quick_action_for_key(0x4F, false), None);
        assert_eq!(quick_action_for_key(0x4F, true), Some(RegionAction::Ocr));
        assert_eq!(
            quick_action_for_key(0x41, true),
            Some(RegionAction::Annotate)
        );
        assert_eq!(quick_action_for_key(0x50, true), Some(RegionAction::Pin));
        assert_eq!(quick_action_for_key(0x58, true), None);
    }
}

pub fn select_region_action_with_options(
    frame: &CapturedFrame,
    options: RegionSelectorOptions,
) -> Result<Option<(CaptureRect, RegionAction)>, RegionSelectorError> {
    platform::select_region_action_from_image(&frame.image, frame.origin_x, frame.origin_y, options)
}

/// Runs the isolated UIA snap-candidate worker when invoked via
/// `--uia-snap-helper <handoff_dir>`.
pub fn run_uia_snap_helper_from_args() -> Option<i32> {
    platform::run_uia_snap_helper_from_args()
}

#[cfg(windows)]
pub use platform::RegionSelectorCancellation;

#[cfg(windows)]
pub fn select_region_action_controlled(
    frame: &CapturedFrame,
    options: RegionSelectorOptions,
    cancellation: &RegionSelectorCancellation,
    trace: crate::screenshot_trace::ScreenshotTrace,
) -> Result<Option<(CaptureRect, RegionAction)>, RegionSelectorError> {
    platform::select_region_action_with_control(
        &frame.image,
        frame.origin_x,
        frame.origin_y,
        options,
        Some((cancellation, trace)),
    )
}

#[cfg(windows)]
pub type EditedSelection = (CaptureRect, RegionAction, Option<RgbaImage>);

#[cfg(windows)]
pub fn select_edited_region(
    frame: &CapturedFrame,
    options: RegionSelectorOptions,
    cancellation: &RegionSelectorCancellation,
    trace: crate::screenshot_trace::ScreenshotTrace,
) -> Result<Option<EditedSelection>, RegionSelectorError> {
    platform::run_selector(
        &frame.image,
        frame.origin_x,
        frame.origin_y,
        options,
        Some((cancellation, trace)),
        false,
    )
}

#[cfg(windows)]
pub fn edit_screenshot(image: &RgbaImage) -> Result<Option<RgbaImage>, RegionSelectorError> {
    platform::run_selector(image, 0, 0, RegionSelectorOptions::default(), None, true)
        .map(|result| result.and_then(|(_, _, image)| image))
}

/// Opens the selector for an RGBA virtual-desktop image.
///
/// `origin_x` and `origin_y` are physical-pixel coordinates in the Windows
/// virtual desktop. They can be negative when a monitor is located to the left
/// of or above the primary display.
pub fn select_region_from_image(
    image: &RgbaImage,
    origin_x: i32,
    origin_y: i32,
) -> Result<Option<CaptureRect>, RegionSelectorError> {
    select_region_from_image_with_options(
        image,
        origin_x,
        origin_y,
        RegionSelectorOptions::default(),
    )
}

pub fn select_region_from_image_with_options(
    image: &RgbaImage,
    origin_x: i32,
    origin_y: i32,
    options: RegionSelectorOptions,
) -> Result<Option<CaptureRect>, RegionSelectorError> {
    platform::select_region_action_from_image(image, origin_x, origin_y, options)
        .map(|result| result.map(|(rect, _)| rect))
}

#[cfg(not(windows))]
mod platform {
    use super::*;

    pub(super) fn run_uia_snap_helper_from_args() -> Option<i32> {
        None
    }

    pub(super) fn select_region_action_from_image(
        _image: &RgbaImage,
        _origin_x: i32,
        _origin_y: i32,
        _options: RegionSelectorOptions,
    ) -> Result<Option<(CaptureRect, RegionAction)>, RegionSelectorError> {
        Err(RegionSelectorError::new("截图区域选择器仅支持 Windows。"))
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use crate::screenshot_trace::ScreenshotTrace;
    use serde::{Deserialize, Serialize};
    use std::ffi::c_void;
    use std::fs;
    use std::mem::{size_of, zeroed};
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Stdio};
    use std::ptr::null;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::mpsc::{self, Receiver, TryRecvError};
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
    use windows_sys::Win32::Foundation::{
        GetLastError, ERROR_CLASS_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
    };
    use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
    use windows_sys::Win32::Graphics::Gdi::{
        AlphaBlend, BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreatePen,
        CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, Ellipse, EndPaint, FillRect,
        GetStockObject, IntersectClipRect, InvalidateRect, Polyline, Rectangle, RestoreDC,
        RoundRect, SaveDC, ScreenToClient, SelectObject, SetBkMode, SetDCBrushColor, SetDCPenColor,
        SetTextColor, StretchDIBits, UpdateWindow, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER,
        BI_RGB, BLENDFUNCTION, DC_BRUSH, DC_PEN, DIB_RGB_COLORS, DT_CALCRECT, DT_CENTER,
        DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK, NULL_BRUSH, PAINTSTRUCT, PS_SOLID,
        SRCCOPY, TRANSPARENT,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::HiDpi::{
        GetDpiForWindow, SetProcessDpiAwarenessContext, SetThreadDpiAwarenessContext,
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyState, ReleaseCapture, SetCapture, SetFocus, VK_CONTROL, VK_DOWN, VK_ESCAPE, VK_F1,
        VK_F2, VK_F3, VK_F4, VK_F5, VK_LEFT, VK_MENU, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_TAB, VK_UP,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, EnumChildWindows,
        EnumWindows, GetClientRect, GetCursorPos, GetMessageW, GetWindowLongPtrW, GetWindowRect,
        GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, LoadCursorW, PostMessageW,
        RegisterClassW, SetCursor, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos,
        ShowWindow, TranslateMessage, CREATESTRUCTW, CS_DBLCLKS, CS_HREDRAW, CS_VREDRAW,
        GWLP_USERDATA, HWND_TOPMOST, IDC_CROSS, IDC_SIZEALL, IDC_SIZENESW, IDC_SIZENS,
        IDC_SIZENWSE, IDC_SIZEWE, MSG, SWP_NOOWNERZORDER, SWP_SHOWWINDOW, SW_SHOW, WM_CHAR,
        WM_CLOSE, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_ERASEBKGND, WM_KEYDOWN, WM_KILLFOCUS,
        WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCREATE,
        WM_NCDESTROY, WM_PAINT, WM_RBUTTONDOWN, WM_SETCURSOR, WNDCLASSW, WS_EX_TOOLWINDOW,
        WS_EX_TOPMOST, WS_POPUP,
    };

    include!("screenshot_annotation.rs");

    const CLASS_NAME: &str = "KaixinScreenshotRegionSelector_v1";
    const WINDOW_TITLE: &str = "开心输入法截图区域选择";
    const UIA_SNAP_HELPER_ARG: &str = "--uia-snap-helper";
    const UIA_HELPER_TIMEOUT: Duration = Duration::from_millis(1_500);
    const UIA_SCAN_BUDGET: Duration = Duration::from_millis(600);
    const UIA_TIMEOUT_MS: u32 = 120;
    const MAX_UIA_TOP_WINDOWS: usize = 24;
    const MAX_UIA_ELEMENTS: usize = 2_000;
    static NEXT_UIA_SCAN: AtomicU64 = AtomicU64::new(0);

    #[derive(Default)]
    struct CancellationState {
        requested: bool,
        window: HWND,
    }

    #[derive(Clone, Default)]
    pub struct RegionSelectorCancellation(Arc<Mutex<CancellationState>>);

    impl RegionSelectorCancellation {
        fn state(&self) -> MutexGuard<'_, CancellationState> {
            self.0.lock().unwrap_or_else(PoisonError::into_inner)
        }

        pub fn is_requested(&self) -> bool {
            self.state().requested
        }

        pub fn request(&self) -> bool {
            let mut state = self.state();
            let first = !state.requested;
            state.requested = true;
            if state.window != 0 {
                unsafe { PostMessageW(state.window, WM_CLOSE, 0, 0) };
            }
            first
        }

        fn attach(&self, hwnd: HWND) -> bool {
            let mut state = self.state();
            if state.requested || state.window != 0 {
                return false;
            }
            state.window = hwnd;
            true
        }

        fn detach(&self, hwnd: HWND) {
            let mut state = self.state();
            if state.window == hwnd {
                state.window = 0;
            }
        }
    }

    #[cfg(test)]
    mod cancellation_tests {
        use super::*;
        use windows_sys::Win32::UI::WindowsAndMessaging::{PeekMessageW, HWND_MESSAGE, PM_REMOVE};

        #[test]
        fn cancellation_before_selector_starts_is_not_lost() {
            let cancellation = RegionSelectorCancellation::default();
            assert!(cancellation.request());
            assert!(!cancellation.request());
            assert_eq!(
                select_region_action_with_control(
                    &RgbaImage::new(0, 0),
                    0,
                    0,
                    RegionSelectorOptions::default(),
                    Some((&cancellation, ScreenshotTrace::default())),
                ),
                Ok(None)
            );
        }

        #[test]
        fn cancellation_posts_close_to_the_idle_window_from_another_thread() {
            let class = wide("STATIC");
            let hwnd = unsafe {
                CreateWindowExW(
                    0,
                    class.as_ptr(),
                    null(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    HWND_MESSAGE,
                    0,
                    GetModuleHandleW(null()),
                    null(),
                )
            };
            assert_ne!(hwnd, 0, "{}", std::io::Error::last_os_error());
            let cancellation = RegionSelectorCancellation::default();
            assert!(cancellation.attach(hwnd));
            let worker = cancellation.clone();
            assert!(std::thread::spawn(move || worker.request()).join().unwrap());

            let mut message: MSG = unsafe { zeroed() };
            let posted = unsafe { PeekMessageW(&mut message, hwnd, WM_CLOSE, WM_CLOSE, PM_REMOVE) };
            cancellation.detach(hwnd);
            unsafe { DestroyWindow(hwnd) };
            assert_ne!(posted, 0);
            assert_eq!(message.message, WM_CLOSE);
            assert_eq!(cancellation.state().window, 0);
        }

        #[test]
        fn uia_scan_respects_preexisting_cancellation() {
            let collector = CandidateCollector {
                origin_x: 0,
                origin_y: 0,
                desktop: LocalRect {
                    left: 0,
                    top: 0,
                    right: 1920,
                    bottom: 1080,
                },
                current_pid: std::process::id(),
                candidates: Vec::new(),
                top_windows: vec![(1, 0)],
            };
            let cancel = Arc::new(AtomicBool::new(true));
            let receiver = start_uia_candidate_scan(&collector, cancel);
            assert!(matches!(
                receiver.try_recv(),
                Err(TryRecvError::Disconnected)
            ));
        }

        #[test]
        fn uia_snap_helper_writes_empty_candidates_without_windows() {
            let handoff = UiaHandoff::new().unwrap();
            let request = UiaSnapRequest {
                origin_x: 0,
                origin_y: 0,
                desktop: LocalRect {
                    left: 0,
                    top: 0,
                    right: 1920,
                    bottom: 1080,
                },
                caller_pid: std::process::id(),
                windows: Vec::new(),
            };
            fs::write(
                handoff.0.join("request.json"),
                serde_json::to_vec(&request).unwrap(),
            )
            .unwrap();
            run_uia_snap_helper(&handoff.0).unwrap();
            let candidates: Vec<SnapCandidate> =
                serde_json::from_slice(&fs::read(handoff.0.join("candidates.json")).unwrap())
                    .unwrap();
            assert!(candidates.is_empty());
        }
    }

    #[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
    struct LocalRect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
    struct SnapCandidate {
        rect: LocalRect,
        is_control: bool,
        z_rank: usize,
    }

    #[derive(Serialize, Deserialize)]
    struct UiaSnapRequest {
        origin_x: i32,
        origin_y: i32,
        desktop: LocalRect,
        caller_pid: u32,
        windows: Vec<(isize, usize)>,
    }

    struct UiaHandoff(PathBuf);

    impl UiaHandoff {
        fn new() -> Result<Self, String> {
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "kaixin-uia-{}-{stamp}-{}",
                std::process::id(),
                NEXT_UIA_SCAN.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).map_err(|err| format!("创建 UIA 交接目录失败：{err}"))?;
            Ok(Self(path))
        }
    }

    impl Drop for UiaHandoff {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    struct OwnedHelperChild(Child);

    impl Drop for OwnedHelperChild {
        fn drop(&mut self) {
            if !matches!(self.0.try_wait(), Ok(Some(_))) {
                let _ = self.0.kill();
            }
            let _ = self.0.wait();
        }
    }

    #[derive(Clone, Copy, Debug)]
    enum DragKind {
        Create,
        Move { offset_x: i32, offset_y: i32 },
        Resize { horizontal: i8, vertical: i8 },
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum SelectorAction {
        Copy,
        SaveAs,
        Ocr,
        Annotate,
        Pin,
        Confirm,
        Cancel,
    }

    struct ActionToolbarLayout {
        info: RECT,
        copy: RECT,
        save_as: RECT,
        ocr: RECT,
        annotate: RECT,
        pin: RECT,
        confirm: RECT,
        cancel: RECT,
    }

    impl LocalRect {
        fn from_points(anchor: POINT, current: POINT) -> Self {
            Self {
                left: anchor.x.min(current.x),
                top: anchor.y.min(current.y),
                right: anchor.x.max(current.x),
                bottom: anchor.y.max(current.y),
            }
        }

        fn width(self) -> i32 {
            self.right.saturating_sub(self.left)
        }

        fn height(self) -> i32 {
            self.bottom.saturating_sub(self.top)
        }

        fn is_valid(self) -> bool {
            self.width() > 0 && self.height() > 0
        }
    }

    fn point_in_rect(point: POINT, rect: LocalRect) -> bool {
        point.x >= rect.left && point.x < rect.right && point.y >= rect.top && point.y < rect.bottom
    }

    struct CandidateCollector {
        origin_x: i32,
        origin_y: i32,
        desktop: LocalRect,
        current_pid: u32,
        candidates: Vec<SnapCandidate>,
        top_windows: Vec<(HWND, usize)>,
    }

    fn enumerate_snap_candidates(
        origin_x: i32,
        origin_y: i32,
        width: i32,
        height: i32,
        uia_cancel: Arc<AtomicBool>,
    ) -> (Vec<SnapCandidate>, Receiver<Vec<SnapCandidate>>) {
        let mut collector = CandidateCollector {
            origin_x,
            origin_y,
            desktop: LocalRect {
                left: 0,
                top: 0,
                right: width,
                bottom: height,
            },
            current_pid: std::process::id(),
            candidates: Vec::new(),
            top_windows: Vec::new(),
        };
        unsafe {
            let _ = EnumWindows(
                Some(collect_top_level_candidate),
                (&mut collector as *mut CandidateCollector) as LPARAM,
            );
        }
        sort_snap_candidates(&mut collector.candidates);
        let uia_candidates = start_uia_candidate_scan(&collector, uia_cancel);
        (collector.candidates, uia_candidates)
    }

    fn sort_snap_candidates(candidates: &mut Vec<SnapCandidate>) {
        // UIA providers may report elements outside the owning window, or
        // return a duplicate root control. Clip before ranking by area.
        let roots: std::collections::HashMap<_, _> = candidates
            .iter()
            .filter(|c| !c.is_control)
            .map(|c| (c.z_rank, c.rect))
            .collect();
        candidates.retain_mut(|c| {
            if !c.is_control {
                return true;
            }
            let Some(root) = roots.get(&c.z_rank) else {
                return false;
            };
            c.rect.left = c.rect.left.max(root.left);
            c.rect.top = c.rect.top.max(root.top);
            c.rect.right = c.rect.right.min(root.right);
            c.rect.bottom = c.rect.bottom.min(root.bottom);
            c.rect.width() >= 8 && c.rect.height() >= 8 && c.rect != *root
        });
        candidates.sort_by_key(|candidate| {
            let area = i64::from(candidate.rect.width()) * i64::from(candidate.rect.height());
            (
                candidate.z_rank,
                !candidate.is_control,
                area,
                candidate.rect.left,
                candidate.rect.top,
                candidate.rect.right,
                candidate.rect.bottom,
            )
        });
        candidates
            .dedup_by(|left, right| left.rect == right.rect && left.is_control == right.is_control);
    }

    unsafe extern "system" fn collect_top_level_candidate(hwnd: HWND, lparam: LPARAM) -> i32 {
        let collector = &mut *(lparam as *mut CandidateCollector);
        if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
            return 1;
        }
        let mut cloaked = 0u32;
        if DwmGetWindowAttribute(
            hwnd,
            windows_sys::Win32::Graphics::Dwm::DWMWA_CLOAKED as u32,
            (&mut cloaked as *mut u32).cast(),
            4,
        ) >= 0
            && cloaked != 0
        {
            return 1;
        }
        let mut window_pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut window_pid);
        if window_pid == collector.current_pid {
            return 1;
        }
        if let Some(rect) = window_local_rect(hwnd, collector) {
            let z_rank = collector.top_windows.len();
            collector.top_windows.push((hwnd, z_rank));
            collector.candidates.push(SnapCandidate {
                rect,
                is_control: false,
                z_rank,
            });
            let _ = EnumChildWindows(hwnd, Some(collect_child_candidate), lparam);
        }
        1
    }

    unsafe extern "system" fn collect_child_candidate(hwnd: HWND, lparam: LPARAM) -> i32 {
        let collector = &mut *(lparam as *mut CandidateCollector);
        if IsWindowVisible(hwnd) == 0 {
            return 1;
        }
        if let Some(rect) = window_local_rect(hwnd, collector) {
            if rect.width() >= 8 && rect.height() >= 8 {
                let z_rank = collector.top_windows.len().saturating_sub(1);
                collector.candidates.push(SnapCandidate {
                    rect,
                    is_control: true,
                    z_rank,
                });
            }
        }
        1
    }

    /// Runs UIA snap-candidate enumeration in a short-lived helper process so
    /// `uiautomationcore.dll` COM/MTA faults or broken third-party providers can
    /// never crash the resident tray or OCR process.
    pub(super) fn run_uia_snap_helper_from_args() -> Option<i32> {
        let args: Vec<String> = std::env::args().collect();
        let index = args.iter().position(|arg| arg == UIA_SNAP_HELPER_ARG)?;
        let Some(path) = args.get(index + 1).map(PathBuf::from) else {
            return Some(2);
        };
        Some(if run_uia_snap_helper(&path).is_ok() {
            0
        } else {
            1
        })
    }

    fn run_uia_snap_helper(path: &Path) -> Result<(), String> {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        let request: UiaSnapRequest = serde_json::from_slice(
            &fs::read(path.join("request.json")).map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;
        let candidates = enumerate_uia_candidates(&request);
        let bytes = serde_json::to_vec(&candidates).map_err(|err| err.to_string())?;
        let tmp_path = path.join("candidates.json.tmp");
        fs::write(&tmp_path, bytes).map_err(|err| err.to_string())?;
        fs::rename(&tmp_path, path.join("candidates.json")).map_err(|err| err.to_string())
    }

    fn uia_snap_helper_executable() -> Option<PathBuf> {
        let helper = std::env::current_exe()
            .ok()?
            .with_file_name("srf_ime_desktop.exe");
        helper.is_file().then_some(helper)
    }

    fn start_uia_candidate_scan(
        collector: &CandidateCollector,
        cancel: Arc<AtomicBool>,
    ) -> Receiver<Vec<SnapCandidate>> {
        let (sender, receiver) = mpsc::channel();
        if cancel.load(Ordering::Acquire) || collector.top_windows.is_empty() {
            return receiver;
        }
        let Some(helper) = uia_snap_helper_executable() else {
            return receiver;
        };
        let request = UiaSnapRequest {
            origin_x: collector.origin_x,
            origin_y: collector.origin_y,
            desktop: collector.desktop,
            caller_pid: collector.current_pid,
            windows: collector
                .top_windows
                .iter()
                .copied()
                .take(MAX_UIA_TOP_WINDOWS)
                .collect(),
        };
        let _ = std::thread::Builder::new()
            .name("screenshot-uia-snap".into())
            .spawn(move || {
                if let Some(candidates) =
                    run_uia_candidate_scan_isolated(&helper, &request, &cancel)
                {
                    let _ = sender.send(candidates);
                }
            });
        receiver
    }

    fn run_uia_candidate_scan_isolated(
        helper: &Path,
        request: &UiaSnapRequest,
        cancel: &AtomicBool,
    ) -> Option<Vec<SnapCandidate>> {
        use std::os::windows::process::CommandExt;

        let handoff = UiaHandoff::new().ok()?;
        let payload = serde_json::to_vec(request).ok()?;
        fs::write(handoff.0.join("request.json"), payload).ok()?;
        let mut command = Command::new(helper);
        command
            .arg(UIA_SNAP_HELPER_ARG)
            .arg(&handoff.0)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let mut child = OwnedHelperChild(command.spawn().ok()?);
        let started = Instant::now();
        loop {
            if cancel.load(Ordering::Acquire) {
                return None;
            }
            match child.0.try_wait() {
                Ok(Some(status)) => {
                    if !status.success() {
                        return None;
                    }
                    break;
                }
                Ok(None) => {}
                Err(_) => return None,
            }
            if started.elapsed() >= UIA_HELPER_TIMEOUT {
                return None;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        if cancel.load(Ordering::Acquire) {
            return None;
        }
        let bytes = fs::read(handoff.0.join("candidates.json")).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    fn enumerate_uia_candidates(request: &UiaSnapRequest) -> Vec<SnapCandidate> {
        use windows::core::Interface;
        use windows::Win32::Foundation::HWND as WinHwnd;
        use windows::Win32::System::Com::{
            CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
        };
        use windows::Win32::UI::Accessibility::{CUIAutomation8, IUIAutomation, IUIAutomation2};

        let mut result = Vec::new();
        if request.windows.is_empty() {
            return result;
        }
        let started = Instant::now();
        let own_pid = std::process::id();
        unsafe {
            // Keep the COM MTA alive until this short-lived helper process exits.
            // Calling CoUninitialize() on the sole MTA thread right after using
            // CUIAutomation8 can tear down the MTA while uiautomationcore.dll's
            // internal worker threads are still winding down (0xc0000005).
            if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
                return result;
            }
            let Ok(automation2): Result<IUIAutomation2, _> =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)
            else {
                return result;
            };
            let _ = automation2.SetConnectionTimeout(UIA_TIMEOUT_MS);
            let _ = automation2.SetTransactionTimeout(UIA_TIMEOUT_MS);
            let Ok(automation): Result<IUIAutomation, _> = automation2.cast() else {
                return result;
            };
            let Ok(walker) = automation.RawViewWalker() else {
                return result;
            };
            for &(hwnd, z_rank) in &request.windows {
                if result.len() >= MAX_UIA_ELEMENTS || started.elapsed() >= UIA_SCAN_BUDGET {
                    break;
                }
                if IsWindow(hwnd) == 0 {
                    continue;
                }
                let mut window_pid = 0u32;
                GetWindowThreadProcessId(hwnd, &mut window_pid);
                if window_pid == request.caller_pid || window_pid == own_pid {
                    continue;
                }
                let Ok(root) = automation.ElementFromHandle(WinHwnd(hwnd as *mut _)) else {
                    continue;
                };
                let mut stack = Vec::new();
                if let Ok(child) = walker.GetFirstChildElement(&root) {
                    stack.push(child);
                }
                while let Some(element) = stack.pop() {
                    if result.len() >= MAX_UIA_ELEMENTS || started.elapsed() >= UIA_SCAN_BUDGET {
                        break;
                    }
                    if element
                        .CurrentIsOffscreen()
                        .map(|value| !value.as_bool())
                        .unwrap_or(false)
                    {
                        if let Ok(rect) = element.CurrentBoundingRectangle() {
                            let local = LocalRect {
                                left: rect
                                    .left
                                    .saturating_sub(request.origin_x)
                                    .max(request.desktop.left),
                                top: rect
                                    .top
                                    .saturating_sub(request.origin_y)
                                    .max(request.desktop.top),
                                right: rect
                                    .right
                                    .saturating_sub(request.origin_x)
                                    .min(request.desktop.right),
                                bottom: rect
                                    .bottom
                                    .saturating_sub(request.origin_y)
                                    .min(request.desktop.bottom),
                            };
                            if local.width() >= 8 && local.height() >= 8 {
                                result.push(SnapCandidate {
                                    rect: local,
                                    is_control: true,
                                    z_rank,
                                });
                            }
                        }
                    }
                    if let Ok(sibling) = walker.GetNextSiblingElement(&element) {
                        stack.push(sibling);
                    }
                    if let Ok(child) = walker.GetFirstChildElement(&element) {
                        stack.push(child);
                    }
                }
            }
        }
        result
    }

    unsafe fn window_local_rect(hwnd: HWND, collector: &CandidateCollector) -> Option<LocalRect> {
        let mut global: RECT = zeroed();
        let dwm_result = DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            (&mut global as *mut RECT).cast::<c_void>(),
            size_of::<RECT>() as u32,
        );
        if dwm_result < 0 && GetWindowRect(hwnd, &mut global) == 0 {
            return None;
        }
        let rect = LocalRect {
            left: global.left.saturating_sub(collector.origin_x),
            top: global.top.saturating_sub(collector.origin_y),
            right: global.right.saturating_sub(collector.origin_x),
            bottom: global.bottom.saturating_sub(collector.origin_y),
        };
        let clipped = LocalRect {
            left: rect.left.max(collector.desktop.left),
            top: rect.top.max(collector.desktop.top),
            right: rect.right.min(collector.desktop.right),
            bottom: rect.bottom.min(collector.desktop.bottom),
        };
        clipped.is_valid().then_some(clipped)
    }

    fn selection_hit_test(selection: LocalRect, point: POINT) -> Option<DragKind> {
        let tolerance = 7;
        let near_left = (point.x - selection.left).abs() <= tolerance;
        let near_right = (point.x - selection.right).abs() <= tolerance;
        let near_top = (point.y - selection.top).abs() <= tolerance;
        let near_bottom = (point.y - selection.bottom).abs() <= tolerance;
        let inside_x =
            point.x >= selection.left - tolerance && point.x <= selection.right + tolerance;
        let inside_y =
            point.y >= selection.top - tolerance && point.y <= selection.bottom + tolerance;
        let horizontal = if near_left && inside_y {
            -1
        } else if near_right && inside_y {
            1
        } else {
            0
        };
        let vertical = if near_top && inside_x {
            -1
        } else if near_bottom && inside_x {
            1
        } else {
            0
        };
        Some(if horizontal != 0 || vertical != 0 {
            DragKind::Resize {
                horizontal,
                vertical,
            }
        } else if point_in_rect(point, selection) {
            DragKind::Move {
                offset_x: point.x - selection.left,
                offset_y: point.y - selection.top,
            }
        } else {
            return None;
        })
    }

    struct SelectorState {
        origin_x: i32,
        origin_y: i32,
        image_width: i32,
        image_height: i32,
        bitmap_info: BITMAPINFO,
        original_bgra: Vec<u8>,
        anchor: POINT,
        current: POINT,
        cursor: POINT,
        selection: Option<LocalRect>,
        snap_candidates: Vec<SnapCandidate>,
        uia_candidates: Option<Receiver<Vec<SnapCandidate>>>,
        uia_cancel: Arc<AtomicBool>,
        snap_matches: Vec<usize>,
        snap_match_index: usize,
        editor: Editor,
        snap_anchor: POINT,
        user_cycled: bool,
        stable_snap: Option<LocalRect>,
        pressed_snap: Option<LocalRect>,
        drag_kind: DragKind,
        drag_start_selection: Option<LocalRect>,
        dragging: bool,
        manual_selection_locked: bool,
        size_input: Option<String>,
        invalid_size: bool,
        interrupted: Option<&'static str>,
        suppress_focus_cancel: bool,
        confirm_on_release: bool,
        show_instructions: bool,
        show_quick_actions: bool,
        ocr_available: bool,
        confirm_label: &'static str,
        fixed_size: Option<(i32, i32)>,
        locked_ratio: Option<(u32, u32)>,
        back_buffer_dc: isize,
        back_buffer: isize,
        back_buffer_old_bitmap: isize,
        background_dc: isize,
        background_bitmap: isize,
        background_old_bitmap: isize,
        dim_dc: isize,
        dim_bitmap: isize,
        dim_old_bitmap: isize,
        completed: bool,
        cancelled: bool,
        result: Option<CaptureRect>,
        action: RegionAction,
        cancellation: Option<RegionSelectorCancellation>,
    }

    impl SelectorState {
        fn new(
            image: &RgbaImage,
            origin_x: i32,
            origin_y: i32,
            options: RegionSelectorOptions,
            standalone: bool,
        ) -> Result<Self, RegionSelectorError> {
            let image_width = i32::try_from(image.width()).map_err(|_| {
                RegionSelectorError::new("截图宽度超过 Win32 覆盖窗口可支持的范围。")
            })?;
            let image_height = i32::try_from(image.height()).map_err(|_| {
                RegionSelectorError::new("截图高度超过 Win32 覆盖窗口可支持的范围。")
            })?;
            if image_width <= 0 || image_height <= 0 {
                return Err(RegionSelectorError::new("无法为零尺寸截图创建框选窗口。"));
            }
            let right = i64::from(origin_x) + i64::from(image_width);
            let bottom = i64::from(origin_y) + i64::from(image_height);
            if right > i64::from(i32::MAX)
                || right < i64::from(i32::MIN)
                || bottom > i64::from(i32::MAX)
                || bottom < i64::from(i32::MIN)
            {
                return Err(RegionSelectorError::new(
                    "截图范围超出 Win32 虚拟桌面坐标范围。",
                ));
            }

            let required_bytes = usize::try_from(image.width())
                .ok()
                .and_then(|width| {
                    usize::try_from(image.height())
                        .ok()
                        .and_then(|height| width.checked_mul(height))
                })
                .and_then(|pixels| pixels.checked_mul(4))
                .ok_or_else(|| RegionSelectorError::new("截图预览缓冲区尺寸溢出。"))?;
            if image.as_raw().len() != required_bytes {
                return Err(RegionSelectorError::new("截图 RGBA 缓冲区尺寸不完整。"));
            }

            let mut original_bgra = Vec::with_capacity(required_bytes);
            for pixel in image.as_raw().as_chunks::<4>().0 {
                let red = pixel[0];
                let green = pixel[1];
                let blue = pixel[2];
                original_bgra.extend_from_slice(&[blue, green, red, 255]);
            }

            let mut bitmap_info: BITMAPINFO = unsafe { zeroed() };
            bitmap_info.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: image_width,
                // A negative height makes this a top-down DIB, matching image's
                // row order and avoiding a full vertical flip.
                biHeight: -image_height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: required_bytes.min(u32::MAX as usize) as u32,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            };

            let uia_cancel = Arc::new(AtomicBool::new(false));
            let (snap_candidates, uia_candidates) = if standalone {
                (Vec::new(), mpsc::channel().1)
            } else {
                enumerate_snap_candidates(
                    origin_x,
                    origin_y,
                    image_width,
                    image_height,
                    uia_cancel.clone(),
                )
            };
            Ok(Self {
                origin_x,
                origin_y,
                image_width,
                image_height,
                bitmap_info,
                original_bgra,
                anchor: POINT { x: 0, y: 0 },
                current: POINT { x: 0, y: 0 },
                cursor: POINT {
                    x: image_width / 2,
                    y: image_height / 2,
                },
                selection: None,
                snap_candidates,
                uia_candidates: Some(uia_candidates),
                uia_cancel,
                snap_matches: Vec::new(),
                snap_match_index: 0,
                editor: Editor::default(),
                snap_anchor: POINT { x: 0, y: 0 },
                user_cycled: false,
                stable_snap: None,
                pressed_snap: None,
                drag_kind: DragKind::Create,
                drag_start_selection: None,
                dragging: false,
                manual_selection_locked: false,
                size_input: None,
                invalid_size: false,
                interrupted: None,
                suppress_focus_cancel: false,
                confirm_on_release: options.confirm_on_release,
                show_instructions: options.show_instructions,
                show_quick_actions: options.show_quick_actions,
                ocr_available: options.ocr_available,
                confirm_label: options.confirm_label,
                fixed_size: None,
                locked_ratio: None,
                back_buffer_dc: 0,
                back_buffer: 0,
                back_buffer_old_bitmap: 0,
                background_dc: 0,
                background_bitmap: 0,
                background_old_bitmap: 0,
                dim_dc: 0,
                dim_bitmap: 0,
                dim_old_bitmap: 0,
                completed: false,
                cancelled: false,
                result: None,
                action: RegionAction::Configured,
                cancellation: None,
            })
        }

        fn clamp_point(&self, mut point: POINT) -> POINT {
            point.x = point.x.clamp(0, self.image_width);
            point.y = point.y.clamp(0, self.image_height);
            point
        }

        fn update_selection(&mut self, point: POINT, lock_ratio: bool) {
            self.current = self.clamp_point(point);
            if let Some((width, height)) = self.fixed_size {
                self.selection = Some(self.fixed_rect(self.current, width, height));
                return;
            }
            let raw = if alt_down() {
                let dx = (self.current.x - self.anchor.x).abs();
                let dy = (self.current.y - self.anchor.y).abs();
                LocalRect {
                    left: self.anchor.x.saturating_sub(dx),
                    top: self.anchor.y.saturating_sub(dy),
                    right: self.anchor.x.saturating_add(dx),
                    bottom: self.anchor.y.saturating_add(dy),
                }
            } else {
                LocalRect::from_points(self.anchor, self.current)
            };
            let selection = if lock_ratio {
                self.ratio_rect(raw)
            } else {
                self.locked_ratio = None;
                raw
            };
            self.selection = selection
                .is_valid()
                .then_some(self.snap_rect_to_desktop(selection));
        }

        fn selection_hit_test(&self, point: POINT) -> Option<DragKind> {
            selection_hit_test(self.selection?, point)
        }

        fn begin_existing_selection_drag(&mut self, point: POINT) -> bool {
            let Some(kind) = self.selection_hit_test(point) else {
                return false;
            };
            self.drag_kind = kind;
            self.drag_start_selection = self.selection;
            true
        }

        fn update_existing_selection_drag(&mut self, point: POINT) {
            let point = self.clamp_point(point);
            let Some(original) = self.drag_start_selection else {
                return;
            };
            let next = match self.drag_kind {
                DragKind::Move { offset_x, offset_y } => {
                    let left = (point.x - offset_x).clamp(0, self.image_width - original.width());
                    let top = (point.y - offset_y).clamp(0, self.image_height - original.height());
                    LocalRect {
                        left,
                        top,
                        right: left + original.width(),
                        bottom: top + original.height(),
                    }
                }
                DragKind::Resize {
                    horizontal,
                    vertical,
                } => {
                    let mut rect = original;
                    if horizontal < 0 {
                        rect.left = point.x.min(rect.right - 1);
                        if alt_down() {
                            rect.right = (original.right + (original.left - rect.left))
                                .clamp(rect.left + 1, self.image_width);
                        }
                    }
                    if horizontal > 0 {
                        rect.right = point.x.max(rect.left + 1);
                        if alt_down() {
                            rect.left = (original.left - (rect.right - original.right))
                                .clamp(0, rect.right - 1);
                        }
                    }
                    if vertical < 0 {
                        rect.top = point.y.min(rect.bottom - 1);
                        if alt_down() {
                            rect.bottom = (original.bottom + (original.top - rect.top))
                                .clamp(rect.top + 1, self.image_height);
                        }
                    }
                    if vertical > 0 {
                        rect.bottom = point.y.max(rect.top + 1);
                        if alt_down() {
                            rect.top = (original.top - (rect.bottom - original.bottom))
                                .clamp(0, rect.bottom - 1);
                        }
                    }
                    if shift_down() {
                        let ratio_w = original.width().max(1) as i64;
                        let ratio_h = original.height().max(1) as i64;
                        if horizontal != 0 {
                            let target_height = ((i64::from(rect.width()) * ratio_h) / ratio_w)
                                .max(1)
                                .min(i64::from(self.image_height))
                                as i32;
                            let center = (rect.top + rect.bottom) / 2;
                            rect.top = (center - target_height / 2)
                                .clamp(0, self.image_height - target_height);
                            rect.bottom = rect.top + target_height;
                        } else if vertical != 0 {
                            let target_width = ((i64::from(rect.height()) * ratio_w) / ratio_h)
                                .max(1)
                                .min(i64::from(self.image_width))
                                as i32;
                            let center = (rect.left + rect.right) / 2;
                            rect.left = (center - target_width / 2)
                                .clamp(0, self.image_width - target_width);
                            rect.right = rect.left + target_width;
                        }
                    }
                    rect
                }
                DragKind::Create => return,
            };
            self.selection = Some(self.snap_rect_to_desktop(next));
        }

        fn snap_rect_to_desktop(&self, mut rect: LocalRect) -> LocalRect {
            const EDGE_SNAP: i32 = 8;
            if rect.left <= EDGE_SNAP {
                rect.left = 0;
            }
            if rect.top <= EDGE_SNAP {
                rect.top = 0;
            }
            if self.image_width - rect.right <= EDGE_SNAP {
                rect.right = self.image_width;
            }
            if self.image_height - rect.bottom <= EDGE_SNAP {
                rect.bottom = self.image_height;
            }
            rect.left = rect.left.clamp(0, self.image_width.saturating_sub(1));
            rect.top = rect.top.clamp(0, self.image_height.saturating_sub(1));
            rect.right = rect.right.clamp(rect.left + 1, self.image_width);
            rect.bottom = rect.bottom.clamp(rect.top + 1, self.image_height);
            rect
        }

        fn update_snap_selection(&mut self, point: POINT, reset_cycle: bool) {
            let old_selection = self.selection;
            let merged = self.merge_ready_uia_candidates();
            self.cursor = self.clamp_point(point);
            self.snap_matches.clear();
            let mut front = None;
            for (index, candidate) in self.snap_candidates.iter().enumerate() {
                if front.is_some_and(|z| candidate.z_rank != z) {
                    break;
                }
                if point_in_rect(self.cursor, candidate.rect) {
                    front = Some(candidate.z_rank);
                    self.snap_matches.push(index);
                }
            }
            // Keep explicit cycling until the pointer leaves the chosen layer.
            // For automatic snaps use an anchor, not the last mouse event,
            // so slow movement can still enter smaller controls.
            let jitter = (self.cursor.x - self.snap_anchor.x)
                .abs()
                .max((self.cursor.y - self.snap_anchor.y).abs())
                <= 4;
            if merged || (!self.user_cycled && jitter) {
                self.stable_snap = old_selection;
            } else if !self.user_cycled {
                self.stable_snap = None;
            }
            if let Some(index) = self
                .snap_matches
                .iter()
                .position(|&index| Some(self.snap_candidates[index].rect) == self.stable_snap)
            {
                self.snap_match_index = index;
            } else if reset_cycle || self.snap_match_index >= self.snap_matches.len() {
                self.snap_match_index = 0;
                self.stable_snap = None;
                self.user_cycled = false;
                self.snap_anchor = self.cursor;
            }
            self.selection = self
                .snap_matches
                .get(self.snap_match_index)
                .map(|index| self.snap_candidates[*index].rect);
        }

        fn cycle_snap_selection(&mut self, delta: isize) {
            let previous = self.selection;
            self.stable_snap = None;
            if self.merge_ready_uia_candidates() {
                self.update_snap_selection(self.cursor, true);
                if let Some(index) = self
                    .snap_matches
                    .iter()
                    .position(|&index| Some(self.snap_candidates[index].rect) == previous)
                {
                    self.snap_match_index = index;
                }
            }
            if self.snap_matches.is_empty() {
                return;
            }
            let len = self.snap_matches.len() as isize;
            self.snap_match_index =
                (self.snap_match_index as isize + delta).rem_euclid(len) as usize;
            let index = self.snap_matches[self.snap_match_index];
            self.selection = Some(self.snap_candidates[index].rect);
            self.stable_snap = self.selection;
            self.user_cycled = true;
        }

        fn merge_ready_uia_candidates(&mut self) -> bool {
            let Some(receiver) = self.uia_candidates.as_ref() else {
                return false;
            };
            match receiver.try_recv() {
                Ok(mut candidates) => {
                    self.uia_candidates = None;
                    self.snap_candidates.append(&mut candidates);
                    sort_snap_candidates(&mut self.snap_candidates);
                    true
                }
                Err(TryRecvError::Disconnected) => {
                    self.uia_candidates = None;
                    false
                }
                Err(TryRecvError::Empty) => false,
            }
        }

        fn ratio_rect(&mut self, raw: LocalRect) -> LocalRect {
            if !raw.is_valid() {
                return raw;
            }
            let ratio = *self
                .locked_ratio
                .get_or_insert((raw.width() as u32, raw.height() as u32));
            let ratio_width = ratio.0.max(1) as i64;
            let ratio_height = ratio.1.max(1) as i64;
            let mut width = i64::from(raw.width());
            let mut height = i64::from(raw.height());
            if width * ratio_height >= height * ratio_width {
                height = (width * ratio_height / ratio_width).max(1);
            } else {
                width = (height * ratio_width / ratio_height).max(1);
            }

            let max_width = if self.current.x >= self.anchor.x {
                i64::from(self.image_width - self.anchor.x)
            } else {
                i64::from(self.anchor.x)
            };
            let max_height = if self.current.y >= self.anchor.y {
                i64::from(self.image_height - self.anchor.y)
            } else {
                i64::from(self.anchor.y)
            };
            width = width.min(max_width.max(1));
            height = height.min(max_height.max(1));
            if width * ratio_height >= height * ratio_width {
                height = (width * ratio_height / ratio_width)
                    .max(1)
                    .min(max_height.max(1));
            } else {
                width = (height * ratio_width / ratio_height)
                    .max(1)
                    .min(max_width.max(1));
            }
            let width = width as i32;
            let height = height as i32;
            let left = if self.current.x >= self.anchor.x {
                self.anchor.x
            } else {
                self.anchor.x - width
            };
            let top = if self.current.y >= self.anchor.y {
                self.anchor.y
            } else {
                self.anchor.y - height
            };
            LocalRect {
                left,
                top,
                right: left + width,
                bottom: top + height,
            }
        }

        fn fixed_rect(&self, point: POINT, width: i32, height: i32) -> LocalRect {
            let width = width.clamp(1, self.image_width);
            let height = height.clamp(1, self.image_height);
            let left = (if point.x >= self.anchor.x {
                self.anchor.x
            } else {
                self.anchor.x - width
            })
            .clamp(0, self.image_width - width);
            let top = (if point.y >= self.anchor.y {
                self.anchor.y
            } else {
                self.anchor.y - height
            })
            .clamp(0, self.image_height - height);
            LocalRect {
                left,
                top,
                right: left + width,
                bottom: top + height,
            }
        }

        fn set_fixed_size(&mut self, width: i32, height: i32) {
            let width = width.clamp(1, self.image_width);
            let height = height.clamp(1, self.image_height);
            let left = (self.cursor.x - width / 2).clamp(0, self.image_width - width);
            let top = (self.cursor.y - height / 2).clamp(0, self.image_height - height);
            self.fixed_size = Some((width, height));
            self.selection = Some(LocalRect {
                left,
                top,
                right: left + width,
                bottom: top + height,
            });
            self.anchor = POINT { x: left, y: top };
            self.current = POINT {
                x: left + width,
                y: top + height,
            };
            self.locked_ratio = None;
        }

        fn move_selection(&mut self, dx: i32, dy: i32) {
            let Some(selection) = self.selection else {
                return;
            };
            let left = (selection.left + dx).clamp(0, self.image_width - selection.width());
            let top = (selection.top + dy).clamp(0, self.image_height - selection.height());
            self.selection = Some(LocalRect {
                left,
                top,
                right: left + selection.width(),
                bottom: top + selection.height(),
            });
            self.anchor = POINT { x: left, y: top };
            self.current = POINT {
                x: left + selection.width(),
                y: top + selection.height(),
            };
        }

        fn resize_selection(&mut self, dx: i32, dy: i32) {
            let Some(mut selection) = self.selection else {
                return;
            };
            selection.right = (selection.right + dx).clamp(selection.left + 1, self.image_width);
            selection.bottom = (selection.bottom + dy).clamp(selection.top + 1, self.image_height);
            self.selection = Some(selection);
            self.fixed_size = None;
            self.anchor = POINT {
                x: selection.left,
                y: selection.top,
            };
            self.current = POINT {
                x: selection.right,
                y: selection.bottom,
            };
        }

        fn confirm(&mut self) -> Result<bool, RegionSelectorError> {
            let Some(selection) = self.selection.filter(|value| value.is_valid()) else {
                return Ok(false);
            };
            let global_x = i64::from(self.origin_x) + i64::from(selection.left);
            let global_y = i64::from(self.origin_y) + i64::from(selection.top);
            let x = i32::try_from(global_x)
                .map_err(|_| RegionSelectorError::new("框选区域横坐标超出支持范围。"))?;
            let y = i32::try_from(global_y)
                .map_err(|_| RegionSelectorError::new("框选区域纵坐标超出支持范围。"))?;
            self.editor.finish();
            self.result = Some(CaptureRect::new(
                x,
                y,
                selection.width() as u32,
                selection.height() as u32,
            ));
            self.completed = true;
            self.cancelled = false;
            self.uia_cancel.store(true, Ordering::Release);
            Ok(true)
        }

        fn cancel(&mut self) {
            self.result = None;
            self.completed = true;
            self.cancelled = true;
            self.uia_cancel.store(true, Ordering::Release);
        }
    }

    impl Drop for SelectorState {
        fn drop(&mut self) {
            self.uia_cancel.store(true, Ordering::Release);
            unsafe {
                release_paint_resources(self);
            }
        }
    }

    struct DpiContextGuard {
        previous: isize,
    }

    impl DpiContextGuard {
        fn enter() -> Self {
            let previous =
                unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
            Self { previous }
        }
    }

    impl Drop for DpiContextGuard {
        fn drop(&mut self) {
            if self.previous != 0 {
                unsafe {
                    let _ = SetThreadDpiAwarenessContext(self.previous);
                }
            }
        }
    }

    pub(super) fn select_region_action_from_image(
        image: &RgbaImage,
        origin_x: i32,
        origin_y: i32,
        options: RegionSelectorOptions,
    ) -> Result<Option<(CaptureRect, RegionAction)>, RegionSelectorError> {
        select_region_action_with_control(image, origin_x, origin_y, options, None)
    }

    pub(super) fn select_region_action_with_control(
        image: &RgbaImage,
        origin_x: i32,
        origin_y: i32,
        options: RegionSelectorOptions,
        control: Option<(&RegionSelectorCancellation, ScreenshotTrace)>,
    ) -> Result<Option<(CaptureRect, RegionAction)>, RegionSelectorError> {
        run_selector(image, origin_x, origin_y, options, control, false)
            .map(|result| result.map(|(rect, action, _)| (rect, action)))
    }

    pub(super) fn run_selector(
        image: &RgbaImage,
        origin_x: i32,
        origin_y: i32,
        options: RegionSelectorOptions,
        control: Option<(&RegionSelectorCancellation, ScreenshotTrace)>,
        standalone: bool,
    ) -> Result<Option<EditedSelection>, RegionSelectorError> {
        let cancelled = || control.is_some_and(|(cancel, _)| cancel.is_requested());
        if cancelled() {
            return Ok(None);
        }
        let _dpi_guard = DpiContextGuard::enter();
        let prepare = || SelectorState::new(image, origin_x, origin_y, options, standalone);
        let mut state = Box::new(match control {
            Some((_, trace)) => trace.measure("overlay_prepare", prepare)?,
            None => prepare()?,
        });
        if cancelled() {
            return Ok(None);
        }
        state.cancellation = control.map(|(cancel, _)| cancel.clone());
        let (left, top, width, height) = if standalone {
            state.editor.standalone = true;
            state.editor.active = true;
            state.manual_selection_locked = true;
            state.selection = Some(LocalRect {
                left: 0,
                top: 0,
                right: state.image_width,
                bottom: state.image_height,
            });
            unsafe {
                let mut cursor: POINT = zeroed();
                GetCursorPos(&mut cursor);
                let mut info: MONITORINFO = zeroed();
                info.cbSize = size_of::<MONITORINFO>() as u32;
                if GetMonitorInfoW(
                    MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST),
                    &mut info,
                ) == 0
                {
                    return Err(last_win32_error("读取标注显示器失败"));
                }
                let r = info.rcWork;
                (r.left, r.top, r.right - r.left, r.bottom - r.top)
            }
        } else {
            (origin_x, origin_y, state.image_width, state.image_height)
        };
        let state_ptr = &raw mut *state;
        let first_paint = control.map(|(_, trace)| trace.stage("overlay_first_paint"));
        let instance = unsafe { GetModuleHandleW(null()) };
        if instance == 0 {
            return Err(last_win32_error("读取当前程序模块句柄失败"));
        }

        let class_name = wide(CLASS_NAME);
        let cursor = unsafe { LoadCursorW(0, IDC_CROSS) };
        let window_class = WNDCLASSW {
            style: CS_DBLCLKS | CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(selector_window_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: 0,
            hCursor: cursor,
            hbrBackground: 0,
            lpszMenuName: null(),
            lpszClassName: class_name.as_ptr(),
        };
        if unsafe { RegisterClassW(&window_class) } == 0 {
            let code = unsafe { GetLastError() };
            if code != ERROR_CLASS_ALREADY_EXISTS {
                return Err(win32_error("注册截图框选窗口失败", code));
            }
        }

        let title = wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                class_name.as_ptr(),
                title.as_ptr(),
                WS_POPUP,
                left,
                top,
                width,
                height,
                0,
                0,
                instance,
                state_ptr.cast::<c_void>(),
            )
        };
        if hwnd == 0 {
            return Err(last_win32_error("创建截图框选窗口失败"));
        }
        if let Some(cancel) = state.cancellation.as_ref() {
            if !cancel.attach(hwnd) {
                unsafe { cancel_and_destroy(hwnd, Some(&mut state)) };
                if let Some(stage) = first_paint {
                    stage.finish("cancelled");
                }
                return Ok(None);
            }
        }

        let positioned = unsafe {
            SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                left,
                top,
                width,
                height,
                SWP_NOOWNERZORDER | SWP_SHOWWINDOW,
            )
        };
        if positioned == 0 {
            let error = last_win32_error("定位截图框选窗口失败");
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            return Err(error);
        }
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = UpdateWindow(hwnd);
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(hwnd);
        }
        if let Some(stage) = first_paint {
            stage.finish("ok");
        }

        let selection = control.map(|(_, trace)| trace.stage("overlay_select"));
        let mut message: MSG = unsafe { zeroed() };
        while !state.completed && !cancelled() {
            let status = unsafe { GetMessageW(&mut message, 0, 0, 0) };
            if status == -1 {
                state.cancel();
                if unsafe { IsWindow(hwnd) } != 0 {
                    unsafe {
                        let _ = DestroyWindow(hwnd);
                    }
                }
                if let Some(stage) = selection {
                    stage.finish("failed");
                }
                return Err(last_win32_error("读取截图框选窗口消息失败"));
            }
            if status == 0 {
                state.cancel();
                break;
            }
            unsafe {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }

        if unsafe { IsWindow(hwnd) } != 0 {
            unsafe {
                if state.completed {
                    let _ = DestroyWindow(hwnd);
                } else {
                    cancel_and_destroy(hwnd, Some(&mut state));
                }
            }
        }
        if let Some(stage) = selection {
            stage.finish(if state.interrupted.is_some() {
                "interrupted"
            } else if state.result.is_some() && !cancelled() {
                "ok"
            } else {
                "cancelled"
            });
        }
        if cancelled() {
            return Ok(None);
        }
        if let Some(reason) = state.interrupted {
            return Err(RegionSelectorError::new(reason));
        }
        let Some(rect) = state.result else {
            return Ok(None);
        };
        let edited = if !state.editor.marks.is_empty() {
            Some(
                state.editor.export(
                    &state,
                    state
                        .selection
                        .ok_or_else(|| RegionSelectorError::new("选区已失效"))?,
                )?,
            )
        } else {
            None
        };
        Ok(Some((rect, state.action, edited)))
    }

    unsafe extern "system" fn selector_window_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if message == WM_NCCREATE {
            let create = &*(lparam as *const CREATESTRUCTW);
            let _ = SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
        }

        let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SelectorState;
        let state = state_ptr.as_mut();
        match message {
            WM_LBUTTONDOWN => {
                if let Some(state) = state {
                    if state.size_input.is_some() {
                        return 0;
                    }
                    if let Some(points) = cursor_points(hwnd, state) {
                        if state.editor.active {
                            state.edit_click(hwnd, points);
                            return 0;
                        }
                        if state.manual_selection_locked {
                            if selector_action_at(hwnd, state, points.client)
                                == Some(SelectorAction::Ocr)
                                && !state.ocr_available
                            {
                                let title = wide("OCR 未安装");
                                let message = wide("此安装包未包含 OCR，请安装输入法 + OCR 版后使用。当前截图仍可复制或另存。");
                                state.suppress_focus_cancel = true;
                                windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(
                                    hwnd,
                                    message.as_ptr(),
                                    title.as_ptr(),
                                    windows_sys::Win32::UI::WindowsAndMessaging::MB_OK,
                                );
                                state.suppress_focus_cancel = false;
                                return 0;
                            }
                            match selector_action_at(hwnd, state, points.client) {
                                Some(
                                    SelectorAction::Copy
                                    | SelectorAction::SaveAs
                                    | SelectorAction::Ocr
                                    | SelectorAction::Annotate
                                    | SelectorAction::Pin,
                                ) => {
                                    state.action =
                                        match selector_action_at(hwnd, state, points.client) {
                                            Some(SelectorAction::Copy) => RegionAction::Copy,
                                            Some(SelectorAction::SaveAs) => RegionAction::SaveAs,
                                            Some(SelectorAction::Ocr) => RegionAction::Ocr,
                                            Some(SelectorAction::Annotate) => {
                                                state.editor.active = true;
                                                InvalidateRect(hwnd, null(), 0);
                                                return 0;
                                            }
                                            _ => RegionAction::Pin,
                                        };
                                    if state.confirm().unwrap_or(false) {
                                        let _ = DestroyWindow(hwnd);
                                    }
                                    return 0;
                                }
                                Some(SelectorAction::Confirm) => {
                                    if state.confirm().unwrap_or(false) {
                                        let _ = DestroyWindow(hwnd);
                                    }
                                    return 0;
                                }
                                Some(SelectorAction::Cancel) => {
                                    cancel_and_destroy(hwnd, Some(state));
                                    return 0;
                                }
                                None => {}
                            }
                        }
                        if !state.editor.marks.is_empty() {
                            return 0;
                        }
                        state.editor.redo.clear();
                        state.anchor = state.clamp_point(points.image);
                        state.current = state.anchor;
                        state.cursor = state.anchor;
                        state.locked_ratio = None;
                        let had_manual_selection = state.manual_selection_locked;
                        if had_manual_selection && state.begin_existing_selection_drag(state.anchor)
                        {
                            state.pressed_snap = None;
                            state.dragging = true;
                            let _ = SetCapture(hwnd);
                            let _ = InvalidateRect(hwnd, null(), 0);
                            return 0;
                        }
                        state.manual_selection_locked = false;
                        state.drag_kind = DragKind::Create;
                        state.drag_start_selection = None;
                        state.pressed_snap = if ctrl_down() || had_manual_selection {
                            None
                        } else {
                            state
                                .selection
                                .filter(|selection| point_in_rect(state.anchor, *selection))
                        };
                        state.dragging = true;
                        if state.pressed_snap.is_none() {
                            state.update_selection(state.anchor, shift_down());
                        }
                        let _ = SetCapture(hwnd);
                        let _ = InvalidateRect(hwnd, null(), 0);
                    }
                }
                0
            }
            WM_MOUSEMOVE => {
                if let Some(state) = state {
                    if let Some(points) = cursor_points(hwnd, state) {
                        state.cursor = state.clamp_point(points.image);
                        if state.editor.active {
                            if let Some(r) = state.selection {
                                state.editor.extend(points.image, r);
                            }
                            InvalidateRect(hwnd, null(), 0);
                            return 0;
                        }
                        if state.dragging {
                            if !matches!(state.drag_kind, DragKind::Create) {
                                state.update_existing_selection_drag(points.image);
                                let _ = InvalidateRect(hwnd, null(), 0);
                                return 0;
                            }
                            if state.pressed_snap.is_some()
                                && ((points.image.x - state.anchor.x).abs() > 3
                                    || (points.image.y - state.anchor.y).abs() > 3)
                            {
                                state.pressed_snap = None;
                            }
                            if state.pressed_snap.is_none() {
                                state.update_selection(points.image, shift_down());
                            }
                        } else if !state.manual_selection_locked {
                            if ctrl_down() {
                                state.selection = None;
                                state.stable_snap = None;
                                state.user_cycled = false;
                                state.snap_matches.clear();
                            } else {
                                state.update_snap_selection(points.image, true);
                            }
                        }
                        let _ = InvalidateRect(hwnd, null(), 0);
                    }
                }
                0
            }
            WM_LBUTTONUP if state.as_ref().is_some_and(|s| s.editor.active) => {
                if let Some(state) = state {
                    if state.editor.drawing() {
                        if let (Some(p), Some(r)) = (cursor_points(hwnd, state), state.selection) {
                            state.editor.extend(p.image, r);
                        }
                        state.editor.finish();
                        ReleaseCapture();
                        InvalidateRect(hwnd, null(), 0);
                    }
                }
                0
            }
            WM_LBUTTONUP => {
                if let Some(state) = state.filter(|state| state.dragging) {
                    if let Some(points) = cursor_points(hwnd, state) {
                        state.cursor = state.clamp_point(points.image);
                        if !matches!(state.drag_kind, DragKind::Create) {
                            state.update_existing_selection_drag(points.image);
                        } else if state.pressed_snap.is_none() {
                            state.update_selection(points.image, shift_down());
                        }
                    }
                    state.dragging = false;
                    let _ = ReleaseCapture();
                    if !matches!(state.drag_kind, DragKind::Create) {
                        state.drag_start_selection = None;
                        state.manual_selection_locked = true;
                        let _ = InvalidateRect(hwnd, null(), 0);
                    } else if GetKeyState(0x20) < 0 && state.selection.is_some_and(|r| r.is_valid())
                    {
                        state.pressed_snap = None;
                        state.manual_selection_locked = true;
                        state.editor.active = true;
                        InvalidateRect(hwnd, null(), 0);
                    } else if state.confirm_on_release {
                        state.pressed_snap = None;
                        if state.confirm().unwrap_or(false) {
                            let _ = DestroyWindow(hwnd);
                        }
                    } else {
                        state.pressed_snap = None;
                        state.manual_selection_locked = true;
                        let _ = InvalidateRect(hwnd, null(), 0);
                    }
                }
                0
            }
            WM_LBUTTONDBLCLK if state.as_ref().is_some_and(|s| s.editor.active) => 0,
            WM_LBUTTONDBLCLK => {
                if let Some(state) = state {
                    if state.confirm().unwrap_or(false) {
                        let _ = DestroyWindow(hwnd);
                    }
                }
                0
            }
            WM_MOUSEWHEEL => {
                if let Some(state) = state.filter(|state| {
                    !state.dragging && !state.manual_selection_locked && state.size_input.is_none()
                }) {
                    let delta = ((wparam >> 16) & 0xffff) as u16 as i16;
                    state.cycle_snap_selection(if delta > 0 { -1 } else { 1 });
                    state.manual_selection_locked = false;
                    let _ = InvalidateRect(hwnd, null(), 0);
                }
                0
            }
            WM_KEYDOWN => {
                if let Some(state) = state {
                    if state.editor.active {
                        state.edit_key(hwnd, wparam as u32);
                        return 0;
                    }
                    if state.size_input.is_some() {
                        if wparam as u32 == u32::from(VK_ESCAPE) {
                            state.size_input = None;
                        } else if wparam as u32 == u32::from(VK_RETURN) {
                            let parsed = state.size_input.as_deref().and_then(parse_size_input);
                            if let Some((width, height)) = parsed
                                .filter(|&(w, h)| w <= state.image_width && h <= state.image_height)
                            {
                                if let Some(rect) = state.selection {
                                    let left = rect.left.min(state.image_width - width);
                                    let top = rect.top.min(state.image_height - height);
                                    state.selection = Some(LocalRect {
                                        left,
                                        top,
                                        right: left + width,
                                        bottom: top + height,
                                    });
                                    state.manual_selection_locked = true;
                                }
                                state.size_input = None;
                            } else {
                                state.invalid_size = true;
                            }
                        }
                        let _ = InvalidateRect(hwnd, null(), 0);
                        return 0;
                    }
                    if state.manual_selection_locked && ctrl_down() {
                        let action =
                            super::quick_action_for_key(wparam as u32, state.ocr_available);
                        if let Some(action) = action {
                            if action == RegionAction::Annotate
                                && state.selection.is_some_and(|r| r.is_valid())
                            {
                                state.editor.active = true;
                                InvalidateRect(hwnd, null(), 0);
                                return 0;
                            }
                            state.action = action;
                            if state.confirm().unwrap_or(false) {
                                let _ = DestroyWindow(hwnd);
                            }
                            return 0;
                        }
                    }
                    if !state.editor.marks.is_empty() && !matches!(wparam, 13 | 27) {
                        return 0;
                    }
                    if !state.editor.redo.is_empty() {
                        state.editor.redo.clear();
                    }
                    match wparam as u32 {
                        value if value == u32::from(VK_RETURN) => {
                            if state.dragging {
                                if let Some(points) = cursor_points(hwnd, state) {
                                    state.cursor = state.clamp_point(points.image);
                                    state.update_selection(points.image, shift_down());
                                }
                                state.dragging = false;
                                let _ = ReleaseCapture();
                            }
                            if state.confirm().unwrap_or(false) {
                                let _ = DestroyWindow(hwnd);
                            } else {
                                let _ = InvalidateRect(hwnd, null(), 0);
                            }
                        }
                        value if value == u32::from(VK_ESCAPE) => {
                            cancel_and_destroy(hwnd, Some(state));
                        }
                        0x44 if state.manual_selection_locked => {
                            state.size_input = Some(String::new());
                            state.invalid_size = false;
                            let _ = InvalidateRect(hwnd, null(), 0);
                        }
                        0x52 if state.manual_selection_locked => {
                            state.selection = None;
                            state.manual_selection_locked = false;
                            state.snap_matches.clear();
                            let _ = InvalidateRect(hwnd, null(), 0);
                        }
                        value
                            if value == u32::from(VK_TAB)
                                && state.manual_selection_locked
                                && ctrl_down() =>
                        {
                            state.manual_selection_locked = false;
                            state.stable_snap = None;
                            state.update_snap_selection(state.cursor, true);
                            let _ = InvalidateRect(hwnd, null(), 0);
                        }
                        value if value == u32::from(VK_TAB) && !state.manual_selection_locked => {
                            state.cycle_snap_selection(if shift_down() { -1 } else { 1 });
                            state.manual_selection_locked = false;
                            let _ = InvalidateRect(hwnd, null(), 0);
                        }
                        value
                            if value == u32::from(VK_LEFT)
                                || value == u32::from(VK_RIGHT)
                                || value == u32::from(VK_UP)
                                || value == u32::from(VK_DOWN) =>
                        {
                            if !state.dragging {
                                let step = if shift_down() { 10 } else { 1 };
                                let (dx, dy) = match value {
                                    value if value == u32::from(VK_LEFT) => (-step, 0),
                                    value if value == u32::from(VK_RIGHT) => (step, 0),
                                    value if value == u32::from(VK_UP) => (0, -step),
                                    _ => (0, step),
                                };
                                if ctrl_down() {
                                    state.resize_selection(dx, dy);
                                } else {
                                    state.move_selection(dx, dy);
                                }
                                let _ = InvalidateRect(hwnd, null(), 0);
                            }
                        }
                        value if value == u32::from(VK_F1) => {
                            state.set_fixed_size(320, 240);
                            let _ = InvalidateRect(hwnd, null(), 0);
                        }
                        value if value == u32::from(VK_F2) => {
                            state.set_fixed_size(640, 480);
                            let _ = InvalidateRect(hwnd, null(), 0);
                        }
                        value if value == u32::from(VK_F3) => {
                            state.set_fixed_size(1280, 720);
                            let _ = InvalidateRect(hwnd, null(), 0);
                        }
                        value if value == u32::from(VK_F4) => {
                            state.set_fixed_size(1920, 1080);
                            let _ = InvalidateRect(hwnd, null(), 0);
                        }
                        value if value == u32::from(VK_F5) => {
                            state.fixed_size = None;
                            let _ = InvalidateRect(hwnd, null(), 0);
                        }
                        _ => {}
                    }
                }
                0
            }
            WM_CHAR => {
                if let Some(state) = state {
                    if state.editor.active {
                        state.editor.input(wparam as u16);
                        InvalidateRect(hwnd, null(), 0);
                        return 0;
                    }
                    if let Some(input) = state.size_input.as_mut() {
                        state.invalid_size = false;
                        let ch = char::from_u32(wparam as u32).unwrap_or('\0');
                        if ch == '\u{8}' {
                            input.pop();
                        } else if (ch.is_ascii_digit() || ch == 'x' || ch == 'X')
                            && input.len() < 15
                        {
                            input.push(ch.to_ascii_lowercase());
                        }
                        let _ = InvalidateRect(hwnd, null(), 0);
                    }
                }
                0
            }
            WM_KILLFOCUS | WM_DISPLAYCHANGE => {
                if let Some(state) = state.filter(|state| {
                    !state.completed && (message != WM_KILLFOCUS || !state.suppress_focus_cancel)
                }) {
                    state.interrupted = Some(if message == WM_KILLFOCUS {
                        "截图框选已中断：焦点发生切换，请重新截图。"
                    } else {
                        "截图框选已中断：显示器配置已改变，请重新截图。"
                    });
                    cancel_and_destroy(hwnd, Some(state));
                }
                0
            }
            WM_RBUTTONDOWN | WM_CLOSE => {
                cancel_and_destroy(hwnd, state);
                0
            }
            WM_SETCURSOR => {
                let kind = state
                    .filter(|s| {
                        s.manual_selection_locked
                            && s.size_input.is_none()
                            && !s.editor.active
                            && s.editor.marks.is_empty()
                    })
                    .and_then(|s| {
                        cursor_points(hwnd, s).and_then(|p| s.selection_hit_test(p.image))
                    });
                let icon = match kind {
                    Some(DragKind::Move { .. }) => IDC_SIZEALL,
                    Some(DragKind::Resize { horizontal: 0, .. }) => IDC_SIZENS,
                    Some(DragKind::Resize { vertical: 0, .. }) => IDC_SIZEWE,
                    Some(DragKind::Resize {
                        horizontal,
                        vertical,
                    }) if horizontal == vertical => IDC_SIZENWSE,
                    Some(DragKind::Resize { .. }) => IDC_SIZENESW,
                    _ => IDC_CROSS,
                };
                let cursor = LoadCursorW(0, icon);
                if cursor != 0 {
                    let _ = SetCursor(cursor);
                }
                1
            }
            WM_ERASEBKGND => 1,
            WM_PAINT => {
                if let Some(state) = state {
                    paint_selector(hwnd, state);
                } else {
                    let mut paint: PAINTSTRUCT = zeroed();
                    let _ = BeginPaint(hwnd, &mut paint);
                    let _ = EndPaint(hwnd, &paint);
                }
                0
            }
            WM_DPICHANGED => {
                // Coordinates remain physical pixels under Per-Monitor V2. The
                // overlay intentionally keeps the captured virtual-desktop
                // bounds instead of accepting the suggested single-monitor
                // rectangle from lParam.
                let _ = InvalidateRect(hwnd, null(), 0);
                0
            }
            WM_NCDESTROY => {
                let _ = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                if let Some(state) = state {
                    if let Some(cancel) = &state.cancellation {
                        cancel.detach(hwnd);
                    }
                    if !state.completed {
                        state.cancel();
                    }
                }
                DefWindowProcW(hwnd, message, wparam, lparam)
            }
            _ => DefWindowProcW(hwnd, message, wparam, lparam),
        }
    }

    unsafe fn cancel_and_destroy(hwnd: HWND, state: Option<&mut SelectorState>) {
        if let Some(state) = state {
            if state.completed {
                return;
            }
            state.cancel();
        }
        let _ = ReleaseCapture();
        let _ = DestroyWindow(hwnd);
    }

    struct CursorPoints {
        client: POINT,
        image: POINT,
    }

    /// Returns the cursor in both the overlay window's client coordinates and
    /// the captured image's pixel coordinates. The overlay is created at the
    /// image's physical size, but DPI scaling can make the window's client
    /// rectangle differ from the image dimensions. Keeping the two spaces
    /// explicit lets the selection geometry (and therefore the final crop)
    /// stay in image pixels while the toolbar and preview stay in client
    /// pixels.
    unsafe fn cursor_points(hwnd: HWND, state: &SelectorState) -> Option<CursorPoints> {
        let mut client = POINT { x: 0, y: 0 };
        if GetCursorPos(&mut client) == 0 || ScreenToClient(hwnd, &mut client) == 0 {
            return None;
        }
        let mut client_rect: RECT = zeroed();
        if GetClientRect(hwnd, &mut client_rect) == 0 {
            return Some(CursorPoints {
                client,
                image: client,
            });
        }
        let client_width = client_rect.right.saturating_sub(client_rect.left).max(1);
        let client_height = client_rect.bottom.saturating_sub(client_rect.top).max(1);
        if state.editor.standalone {
            let view = state.edit_view(client_width, client_height);
            let image = POINT {
                x: ((client.x - view.left) as i64 * state.image_width as i64)
                    .div_euclid(view.width() as i64) as i32,
                y: ((client.y - view.top) as i64 * state.image_height as i64)
                    .div_euclid(view.height() as i64) as i32,
            };
            return Some(CursorPoints { client, image });
        }
        let image = POINT {
            x: ((i64::from(client.x) * i64::from(state.image_width)) / i64::from(client_width))
                as i32,
            y: ((i64::from(client.y) * i64::from(state.image_height)) / i64::from(client_height))
                as i32,
        };
        Some(CursorPoints { client, image })
    }

    unsafe fn selector_action_at(
        hwnd: HWND,
        state: &SelectorState,
        point: POINT,
    ) -> Option<SelectorAction> {
        let selection = state.selection.filter(|value| value.is_valid())?;
        let mut client: RECT = zeroed();
        if GetClientRect(hwnd, &mut client) == 0 {
            return None;
        }
        let client_width = client.right.saturating_sub(client.left);
        let client_height = client.bottom.saturating_sub(client.top);
        let display_selection = scale_local_rect_to_client(
            selection,
            state.image_width,
            state.image_height,
            client_width,
            client_height,
        );
        let (layout, _) = screen_toolbar(hwnd, display_selection, state.show_quick_actions);
        if state.show_quick_actions && point_in_win32_rect(point, layout.copy) {
            Some(SelectorAction::Copy)
        } else if state.show_quick_actions && point_in_win32_rect(point, layout.save_as) {
            Some(SelectorAction::SaveAs)
        } else if state.show_quick_actions && point_in_win32_rect(point, layout.ocr) {
            Some(SelectorAction::Ocr)
        } else if state.show_quick_actions && point_in_win32_rect(point, layout.annotate) {
            Some(SelectorAction::Annotate)
        } else if state.show_quick_actions && point_in_win32_rect(point, layout.pin) {
            Some(SelectorAction::Pin)
        } else if point_in_win32_rect(point, layout.confirm) {
            Some(SelectorAction::Confirm)
        } else if point_in_win32_rect(point, layout.cancel) {
            Some(SelectorAction::Cancel)
        } else {
            None
        }
    }

    fn point_in_win32_rect(point: POINT, rect: RECT) -> bool {
        point.x >= rect.left && point.x < rect.right && point.y >= rect.top && point.y < rect.bottom
    }

    fn action_toolbar_layout(
        selection: LocalRect,
        client_width: i32,
        client_height: i32,
        dpi: u32,
        show_quick_actions: bool,
    ) -> ActionToolbarLayout {
        let scale = |value: i32| ((i64::from(value) * i64::from(dpi) + 48) / 96) as i32;
        let margin = scale(8).max(4);
        let available_width = client_width.saturating_sub(margin * 2).max(1);
        let width = scale(if show_quick_actions { 660 } else { 300 })
            .min(available_width)
            .max(1);
        let compact = show_quick_actions && width < scale(600);
        let row_height = scale(42).min(client_height.max(1)).max(1);
        let height = (row_height * if compact { 2 } else { 1 }).min(client_height.max(1));
        let button_count = if show_quick_actions { 7 } else { 2 };
        let button_width = scale(68).min((width / button_count).max(1));
        let max_left = client_width.saturating_sub(width + margin).max(margin);
        let left = selection.left.clamp(margin, max_left);
        let below = selection.bottom.saturating_add(margin);
        let top = if below.saturating_add(height) <= client_height.saturating_sub(margin) {
            below
        } else {
            selection.top.saturating_sub(height + margin).max(margin)
        };
        if compact {
            let cell = (width / 4).max(1);
            let rect = |column: i32, row: i32| RECT {
                left: left + column * cell,
                top: top + row * row_height,
                right: if column == 3 {
                    left + width
                } else {
                    left + (column + 1) * cell
                },
                bottom: (top + (row + 1) * row_height).min(client_height),
            };
            return ActionToolbarLayout {
                info: rect(3, 1),
                pin: rect(0, 0),
                annotate: rect(1, 0),
                copy: rect(2, 0),
                save_as: rect(3, 0),
                ocr: rect(0, 1),
                confirm: rect(1, 1),
                cancel: rect(2, 1),
            };
        }
        let cancel = RECT {
            left: left.saturating_add(width - button_width),
            top,
            right: left.saturating_add(width),
            bottom: top.saturating_add(height),
        };
        let confirm = RECT {
            left: cancel.left.saturating_sub(button_width),
            top,
            right: cancel.left,
            bottom: cancel.bottom,
        };
        let ocr = RECT {
            left: confirm.left.saturating_sub(button_width),
            right: confirm.left,
            top,
            bottom: confirm.bottom,
        };
        let save_as = RECT {
            left: ocr.left.saturating_sub(button_width),
            right: ocr.left,
            top,
            bottom: ocr.bottom,
        };
        let copy = RECT {
            left: save_as.left.saturating_sub(button_width),
            right: save_as.left,
            top,
            bottom: save_as.bottom,
        };
        let annotate = RECT {
            left: copy.left.saturating_sub(button_width),
            right: copy.left,
            top,
            bottom: copy.bottom,
        };
        let pin = RECT {
            left: annotate.left.saturating_sub(button_width),
            right: annotate.left,
            top,
            bottom: annotate.bottom,
        };
        ActionToolbarLayout {
            info: RECT {
                left,
                top,
                right: if show_quick_actions {
                    pin.left
                } else {
                    confirm.left
                },
                bottom: confirm.bottom,
            },
            copy,
            save_as,
            ocr,
            annotate,
            pin,
            confirm,
            cancel,
        }
    }

    #[cfg(test)]
    mod toolbar_layout_tests {
        use super::*;

        #[test]
        fn narrow_toolbar_wraps_without_clipping_buttons() {
            for dpi in [96, 120, 144, 192] {
                let width = 350 * dpi / 96;
                let height = 500 * dpi / 96;
                let layout = action_toolbar_layout(
                    LocalRect {
                        left: 0,
                        top: 30,
                        right: 100,
                        bottom: 100,
                    },
                    width,
                    height,
                    dpi as u32,
                    true,
                );
                for rect in [
                    layout.pin,
                    layout.annotate,
                    layout.copy,
                    layout.save_as,
                    layout.ocr,
                    layout.confirm,
                    layout.cancel,
                ] {
                    assert!(rect.left >= 0 && rect.right <= width);
                    assert!(rect.bottom <= height && rect.bottom > rect.top);
                    assert!(rect.right - rect.left >= 70 * dpi / 96);
                }
                assert!(layout.ocr.top > layout.copy.top);
                assert_eq!(layout.info.left, layout.cancel.right);
                assert_eq!(layout.info.right, layout.save_as.right);
                assert_eq!(layout.info.top, layout.ocr.top);
            }
        }
    }

    fn magnifier_rect(hwnd: HWND, cursor: POINT, client_width: i32, client_height: i32) -> RECT {
        let (area, dpi) = monitor_area(hwnd, cursor);
        let (client_width, client_height) = (
            (area.right - area.left).min(client_width),
            (area.bottom - area.top).min(client_height),
        );
        let cursor = POINT {
            x: cursor.x - area.left,
            y: cursor.y - area.top,
        };
        let scale = |value: i32| ((i64::from(value) * i64::from(dpi) + 48) / 96) as i32;
        let margin = scale(18);
        let panel_size = scale(160)
            .min(client_width.saturating_sub(scale(16)).max(1))
            .min(client_height.saturating_sub(scale(16)).max(1));
        let left = if cursor.x + margin + panel_size <= client_width {
            cursor.x + margin
        } else {
            cursor.x - margin - panel_size
        }
        .clamp(0, client_width.saturating_sub(panel_size));
        let top = if cursor.y + margin + panel_size <= client_height {
            cursor.y + margin
        } else {
            cursor.y - margin - panel_size
        }
        .clamp(0, client_height.saturating_sub(panel_size));
        let left = left + area.left;
        let top = top + area.top;
        RECT {
            left,
            top,
            right: left + panel_size + 1,
            bottom: top + panel_size + 1,
        }
    }

    unsafe fn paint_selector(hwnd: HWND, state: &mut SelectorState) {
        let mut paint: PAINTSTRUCT = zeroed();
        let hdc = BeginPaint(hwnd, &mut paint);
        if hdc == 0 {
            return;
        }

        let mut client: RECT = zeroed();
        if GetClientRect(hwnd, &mut client) != 0 {
            let client_width = client.right.saturating_sub(client.left).max(1);
            let client_height = client.bottom.saturating_sub(client.top).max(1);
            ensure_paint_resources(state, hdc, client_width, client_height);
            if state.back_buffer_dc != 0
                && state.back_buffer != 0
                && state.background_dc != 0
                && state.background_bitmap != 0
            {
                let _ = BitBlt(
                    state.back_buffer_dc,
                    0,
                    0,
                    client_width,
                    client_height,
                    state.background_dc,
                    0,
                    0,
                    SRCCOPY,
                );
                paint_selector_dynamic_contents(
                    hwnd,
                    state.back_buffer_dc,
                    state,
                    client_width,
                    client_height,
                );
                let _ = BitBlt(
                    hdc,
                    0,
                    0,
                    client_width,
                    client_height,
                    state.back_buffer_dc,
                    0,
                    0,
                    SRCCOPY,
                );
            } else {
                // A memory DC allocation failure must not make region capture
                // unusable; draw directly as a last-resort fallback.
                paint_selector_contents(hwnd, hdc, state, client_width, client_height);
            }
        }
        let _ = EndPaint(hwnd, &paint);
    }

    unsafe fn ensure_paint_resources(
        state: &mut SelectorState,
        hdc: isize,
        client_width: i32,
        client_height: i32,
    ) {
        if state.back_buffer_dc != 0 && state.back_buffer != 0 {
            return;
        }

        release_paint_resources(state);
        let back_buffer_dc = CreateCompatibleDC(hdc);
        if back_buffer_dc == 0 {
            return;
        }
        let back_buffer = CreateCompatibleBitmap(hdc, client_width, client_height);
        if back_buffer == 0 {
            let _ = DeleteDC(back_buffer_dc);
            return;
        }
        let old_bitmap = SelectObject(back_buffer_dc, back_buffer as _);
        if old_bitmap == 0 {
            let _ = DeleteObject(back_buffer as _);
            let _ = DeleteDC(back_buffer_dc);
            return;
        }
        state.back_buffer_dc = back_buffer_dc;
        state.back_buffer = back_buffer as _;
        state.back_buffer_old_bitmap = old_bitmap;

        let dim_dc = CreateCompatibleDC(hdc);
        if dim_dc == 0 {
            return;
        }
        let dim_bitmap = CreateCompatibleBitmap(hdc, 1, 1);
        if dim_bitmap == 0 {
            let _ = DeleteDC(dim_dc);
            return;
        }
        let dim_old_bitmap = SelectObject(dim_dc, dim_bitmap as _);
        if dim_old_bitmap == 0 {
            let _ = DeleteObject(dim_bitmap as _);
            let _ = DeleteDC(dim_dc);
            return;
        }
        let brush = CreateSolidBrush(rgb(0, 0, 0));
        if brush != 0 {
            let rect = RECT {
                left: 0,
                top: 0,
                right: 1,
                bottom: 1,
            };
            let _ = FillRect(dim_dc, &rect, brush);
            let _ = DeleteObject(brush);
        }
        state.dim_dc = dim_dc;
        state.dim_bitmap = dim_bitmap as _;
        state.dim_old_bitmap = dim_old_bitmap;

        let background_dc = CreateCompatibleDC(hdc);
        if background_dc == 0 {
            return;
        }
        let background_bitmap = CreateCompatibleBitmap(hdc, client_width, client_height);
        if background_bitmap == 0 {
            let _ = DeleteDC(background_dc);
            return;
        }
        let background_old_bitmap = SelectObject(background_dc, background_bitmap as _);
        if background_old_bitmap == 0 {
            let _ = DeleteObject(background_bitmap as _);
            let _ = DeleteDC(background_dc);
            return;
        }
        state.background_dc = background_dc;
        state.background_bitmap = background_bitmap as _;
        state.background_old_bitmap = background_old_bitmap;
        draw_bitmap(
            background_dc,
            &state.original_bgra,
            &state.bitmap_info,
            state.image_width,
            state.image_height,
            client_width,
            client_height,
        );
        draw_dim_overlay(background_dc, state, client_width, client_height);
    }

    unsafe fn release_paint_resources(state: &mut SelectorState) {
        if state.back_buffer_dc != 0 {
            if state.back_buffer_old_bitmap != 0 {
                let _ = SelectObject(state.back_buffer_dc, state.back_buffer_old_bitmap);
            }
            let _ = DeleteDC(state.back_buffer_dc);
        }
        if state.back_buffer != 0 {
            let _ = DeleteObject(state.back_buffer as _);
        }
        if state.background_dc != 0 {
            if state.background_old_bitmap != 0 {
                let _ = SelectObject(state.background_dc, state.background_old_bitmap);
            }
            let _ = DeleteDC(state.background_dc);
        }
        if state.background_bitmap != 0 {
            let _ = DeleteObject(state.background_bitmap as _);
        }
        if state.dim_dc != 0 {
            if state.dim_old_bitmap != 0 {
                let _ = SelectObject(state.dim_dc, state.dim_old_bitmap);
            }
            let _ = DeleteDC(state.dim_dc);
        }
        if state.dim_bitmap != 0 {
            let _ = DeleteObject(state.dim_bitmap as _);
        }
        state.back_buffer_dc = 0;
        state.back_buffer = 0;
        state.back_buffer_old_bitmap = 0;
        state.background_dc = 0;
        state.background_bitmap = 0;
        state.background_old_bitmap = 0;
        state.dim_dc = 0;
        state.dim_bitmap = 0;
        state.dim_old_bitmap = 0;
    }

    unsafe fn paint_selector_contents(
        hwnd: HWND,
        hdc: isize,
        state: &SelectorState,
        client_width: i32,
        client_height: i32,
    ) {
        draw_bitmap(
            hdc,
            &state.original_bgra,
            &state.bitmap_info,
            state.image_width,
            state.image_height,
            client_width,
            client_height,
        );
        draw_dim_overlay(hdc, state, client_width, client_height);

        paint_selector_dynamic_contents(hwnd, hdc, state, client_width, client_height);
    }

    unsafe fn paint_selector_dynamic_contents(
        hwnd: HWND,
        hdc: isize,
        state: &SelectorState,
        client_width: i32,
        client_height: i32,
    ) {
        if let Some(selection) = state.selection.filter(|value| value.is_valid()) {
            let display_selection = scale_local_rect_to_client(
                selection,
                state.image_width,
                state.image_height,
                client_width,
                client_height,
            );
            if state.editor.standalone {
                let dst = state.edit_view(client_width, client_height);
                let panel = RECT {
                    left: 0,
                    top: 0,
                    right: client_width,
                    bottom: client_height,
                };
                SetDCBrushColor(hdc, PANEL);
                FillRect(hdc, &panel, GetStockObject(DC_BRUSH));
                StretchDIBits(
                    hdc,
                    dst.left,
                    dst.top,
                    dst.width(),
                    dst.height(),
                    0,
                    0,
                    state.image_width,
                    state.image_height,
                    state.original_bgra.as_ptr().cast(),
                    &state.bitmap_info,
                    DIB_RGB_COLORS,
                    SRCCOPY,
                );
                state.editor.render(hdc, selection, dst, true);
                if let Some(p) = cursor_points(hwnd, state) {
                    state.edit_toolbar(hwnd, hdc, p.client);
                }
                return;
            }
            // Restore the selected area with exactly the same whole-image
            // transform used for the dimmed background.  Stretching the
            // selected source rectangle independently gives GDI a different
            // sampling grid whenever image and client sizes are not an exact
            // match (notably under DPI virtualization), so the bright preview
            // can show pixels that differ from the eventual image-space crop.
            draw_bitmap_clipped(
                hdc,
                &state.original_bgra,
                &state.bitmap_info,
                state.image_width,
                state.image_height,
                client_width,
                client_height,
                display_selection,
            );
            if state.editor.active || !state.editor.marks.is_empty() {
                state.editor.render(hdc, selection, display_selection, true);
            }
            if state.editor.active {
                let hit = cursor_points(hwnd, state).map_or(POINT { x: -1, y: -1 }, |p| p.client);
                state.edit_toolbar(hwnd, hdc, hit);
                return;
            }
            draw_selection_decoration(
                hwnd,
                hdc,
                state,
                selection,
                display_selection,
                client_width,
                client_height,
            );
        }
        if !state.manual_selection_locked || state.dragging {
            draw_magnifier(hwnd, hdc, state, client_width, client_height);
        }
        let mut toolbar_bounds = None;
        // Keep toolbar controls above the magnifier while moving the cursor onto a button.
        if state.manual_selection_locked && !state.dragging {
            if let Some(selection) = state.selection.filter(|value| value.is_valid()) {
                let display = scale_local_rect_to_client(
                    selection,
                    state.image_width,
                    state.image_height,
                    client_width,
                    client_height,
                );
                toolbar_bounds = Some(draw_action_toolbar(
                    hwnd,
                    hdc,
                    state,
                    selection,
                    display,
                    client_width,
                    client_height,
                ));
            }
        }
        if state.show_instructions || state.size_input.is_some() {
            draw_instruction(hwnd, hdc, client_width, state, toolbar_bounds);
        }
    }

    fn scale_local_rect_to_client(
        rect: LocalRect,
        image_width: i32,
        image_height: i32,
        client_width: i32,
        client_height: i32,
    ) -> LocalRect {
        let sx = |v: i32| {
            ((i64::from(v) * i64::from(client_width.max(1))) / i64::from(image_width.max(1))) as i32
        };
        let sy = |v: i32| {
            ((i64::from(v) * i64::from(client_height.max(1))) / i64::from(image_height.max(1)))
                as i32
        };
        LocalRect {
            left: sx(rect.left).clamp(0, client_width),
            top: sy(rect.top).clamp(0, client_height),
            right: sx(rect.right).clamp(0, client_width),
            bottom: sy(rect.bottom).clamp(0, client_height),
        }
    }

    fn scale_local_point_to_client(
        point: POINT,
        image_width: i32,
        image_height: i32,
        client_width: i32,
        client_height: i32,
    ) -> POINT {
        POINT {
            x: ((i64::from(point.x) * i64::from(client_width.max(1)))
                / i64::from(image_width.max(1))) as i32,
            y: ((i64::from(point.y) * i64::from(client_height.max(1)))
                / i64::from(image_height.max(1))) as i32,
        }
    }
    unsafe fn draw_dim_overlay(hdc: isize, state: &SelectorState, width: i32, height: i32) {
        if state.dim_dc == 0 {
            return;
        }
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 138,
            AlphaFormat: 0,
        };
        let _ = AlphaBlend(hdc, 0, 0, width, height, state.dim_dc, 0, 0, 1, 1, blend);
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_bitmap(
        hdc: isize,
        pixels: &[u8],
        bitmap_info: &BITMAPINFO,
        source_width: i32,
        source_height: i32,
        target_width: i32,
        target_height: i32,
    ) {
        let _ = StretchDIBits(
            hdc,
            0,
            0,
            target_width,
            target_height,
            0,
            0,
            source_width,
            source_height,
            pixels.as_ptr().cast::<c_void>(),
            bitmap_info,
            DIB_RGB_COLORS,
            SRCCOPY,
        );
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_bitmap_clipped(
        hdc: isize,
        pixels: &[u8],
        bitmap_info: &BITMAPINFO,
        source_width: i32,
        source_height: i32,
        target_width: i32,
        target_height: i32,
        clip: LocalRect,
    ) {
        let saved = SaveDC(hdc);
        if saved == 0 {
            return;
        }
        let _ = IntersectClipRect(hdc, clip.left, clip.top, clip.right, clip.bottom);
        draw_bitmap(
            hdc,
            pixels,
            bitmap_info,
            source_width,
            source_height,
            target_width,
            target_height,
        );
        let _ = RestoreDC(hdc, saved);
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_bitmap_region(
        hdc: isize,
        pixels: &[u8],
        bitmap_info: &BITMAPINFO,
        source_width: i32,
        source_height: i32,
        source_left: i32,
        source_top: i32,
        source_region_width: i32,
        source_region_height: i32,
        target_left: i32,
        target_top: i32,
        target_width: i32,
        target_height: i32,
    ) {
        let _ = StretchDIBits(
            hdc,
            target_left,
            target_top,
            target_width,
            target_height,
            source_left,
            source_top,
            source_region_width.min(source_width),
            source_region_height.min(source_height),
            pixels.as_ptr().cast::<c_void>(),
            bitmap_info,
            DIB_RGB_COLORS,
            SRCCOPY,
        );
    }

    unsafe fn draw_magnifier(
        hwnd: HWND,
        hdc: isize,
        state: &SelectorState,
        client_width: i32,
        client_height: i32,
    ) {
        let dpi = monitor_area(
            hwnd,
            scale_local_point_to_client(
                state.cursor,
                state.image_width,
                state.image_height,
                client_width,
                client_height,
            ),
        )
        .1;
        let scale = |value: i32| ((i64::from(value) * i64::from(dpi) + 48) / 96) as i32;
        let sample = 15.min(state.image_width).min(state.image_height).max(1);
        let source_left = (state.cursor.x - sample / 2).clamp(0, state.image_width - sample);
        let source_top = (state.cursor.y - sample / 2).clamp(0, state.image_height - sample);
        let border = scale(2).max(2);
        let display_cursor = scale_local_point_to_client(
            state.cursor,
            state.image_width,
            state.image_height,
            client_width,
            client_height,
        );
        let panel = magnifier_rect(hwnd, display_cursor, client_width, client_height);
        let panel_left = panel.left;
        let panel_top = panel.top;
        let panel_size = panel.right.saturating_sub(panel.left).saturating_sub(1);

        let background = CreateSolidBrush(PANEL);
        if background != 0 {
            let rect = RECT {
                left: panel_left,
                top: panel_top,
                right: panel_left + panel_size,
                bottom: panel_top + panel_size,
            };
            let _ = FillRect(hdc, &rect, background);
            let _ = DeleteObject(background);
        }

        let inner_size = panel_size.saturating_sub(border * 2).max(1);
        draw_bitmap_region(
            hdc,
            &state.original_bgra,
            &state.bitmap_info,
            state.image_width,
            state.image_height,
            source_left,
            source_top,
            sample,
            sample,
            panel_left + border,
            panel_top + border,
            inner_size,
            inner_size,
        );

        let pen = CreatePen(PS_SOLID, border, SELECTION_BLUE);
        let hollow = GetStockObject(NULL_BRUSH);
        let old_pen = if pen != 0 { SelectObject(hdc, pen) } else { 0 };
        let old_brush = if hollow != 0 {
            SelectObject(hdc, hollow)
        } else {
            0
        };
        let _ = Rectangle(
            hdc,
            panel_left,
            panel_top,
            panel_left + panel_size,
            panel_top + panel_size,
        );
        let cursor_x = state.cursor.x.clamp(0, state.image_width - 1);
        let cursor_y = state.cursor.y.clamp(0, state.image_height - 1);
        let pixel_left = panel_left + border + (cursor_x - source_left) * inner_size / sample;
        let pixel_top = panel_top + border + (cursor_y - source_top) * inner_size / sample;
        let pixel_right = panel_left + border + (cursor_x - source_left + 1) * inner_size / sample;
        let pixel_bottom = panel_top + border + (cursor_y - source_top + 1) * inner_size / sample;
        let _ = Rectangle(
            hdc,
            pixel_left,
            pixel_top,
            pixel_right.max(pixel_left + 1),
            pixel_bottom.max(pixel_top + 1),
        );
        if old_brush != 0 {
            let _ = SelectObject(hdc, old_brush);
        }
        if old_pen != 0 {
            let _ = SelectObject(hdc, old_pen);
        }
        if pen != 0 {
            let _ = DeleteObject(pen);
        }
    }

    unsafe fn draw_selection_decoration(
        hwnd: HWND,
        hdc: isize,
        state: &SelectorState,
        selection: LocalRect,
        display_selection: LocalRect,
        client_width: i32,
        client_height: i32,
    ) {
        let dpi = selection_area(hwnd, display_selection).1;
        let scale = |value: i32| ((i64::from(value) * i64::from(dpi) + 48) / 96) as i32;
        let blue = if state.manual_selection_locked || state.dragging {
            SELECTION_BLUE
        } else {
            rgb(157, 125, 255)
        };
        let border_width = if !state.manual_selection_locked && !state.dragging {
            scale(3).max(3)
        } else {
            scale(2).max(2)
        };
        let pen = CreatePen(PS_SOLID, border_width, blue);
        let hollow = GetStockObject(NULL_BRUSH);
        let old_pen = if pen != 0 { SelectObject(hdc, pen) } else { 0 };
        let old_brush = if hollow != 0 {
            SelectObject(hdc, hollow)
        } else {
            0
        };
        let _ = Rectangle(
            hdc,
            display_selection.left,
            display_selection.top,
            display_selection.right,
            display_selection.bottom,
        );
        if old_brush != 0 {
            let _ = SelectObject(hdc, old_brush);
        }
        if old_pen != 0 {
            let _ = SelectObject(hdc, old_pen);
        }
        if pen != 0 {
            let _ = DeleteObject(pen);
        }

        if state.manual_selection_locked && !state.dragging {
            let handle_size = scale(10).max(5);
            let half = handle_size / 2;
            let center_x = display_selection.left + display_selection.width() / 2;
            let center_y = display_selection.top + display_selection.height() / 2;
            let handle_brush = CreateSolidBrush(rgb(255, 255, 255));
            let handle_pen = CreatePen(PS_SOLID, scale(1).max(1), blue);
            let old_handle_pen = if handle_pen != 0 {
                SelectObject(hdc, handle_pen)
            } else {
                0
            };
            let old_handle_brush = if handle_brush != 0 {
                SelectObject(hdc, handle_brush as _)
            } else {
                0
            };
            for (x, y) in [
                (display_selection.left, display_selection.top),
                (center_x, display_selection.top),
                (display_selection.right, display_selection.top),
                (display_selection.left, center_y),
                (display_selection.right, center_y),
                (display_selection.left, display_selection.bottom),
                (center_x, display_selection.bottom),
                (display_selection.right, display_selection.bottom),
            ] {
                let _ = Ellipse(hdc, x - half, y - half, x + half + 1, y + half + 1);
            }
            if old_handle_brush != 0 {
                let _ = SelectObject(hdc, old_handle_brush);
            }
            if old_handle_pen != 0 {
                let _ = SelectObject(hdc, old_handle_pen);
            }
            if handle_brush != 0 {
                let _ = DeleteObject(handle_brush as _);
            }
            if handle_pen != 0 {
                let _ = DeleteObject(handle_pen);
            }
            return;
        }

        let global_x = i64::from(state.origin_x) + i64::from(selection.left);
        let global_y = i64::from(state.origin_y) + i64::from(selection.top);
        let label = wide(&format!(
            "坐标 {}, {}   尺寸 {} × {}",
            global_x,
            global_y,
            selection.width(),
            selection.height()
        ));
        let font = create_overlay_font(dpi, 13);
        let old_font = if font != 0 {
            SelectObject(hdc, font)
        } else {
            0
        };
        let _ = SetBkMode(hdc, TRANSPARENT as i32);
        let _ = SetTextColor(hdc, rgb(255, 255, 255));
        let padding_x = scale(9);
        let padding_y = scale(5);
        let mut measured = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let _ = DrawTextW(
            hdc,
            label.as_ptr(),
            (label.len().saturating_sub(1)) as i32,
            &mut measured,
            DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX,
        );
        let label_width = measured
            .right
            .saturating_sub(measured.left)
            .saturating_add(padding_x * 2)
            .max(scale(72));
        let label_height = measured
            .bottom
            .saturating_sub(measured.top)
            .saturating_add(padding_y * 2)
            .max(scale(28));
        let margin = scale(8);
        let max_left = client_width
            .saturating_sub(label_width + margin)
            .max(margin);
        let label_left = display_selection.left.clamp(margin, max_left);
        let below = display_selection.bottom.saturating_add(margin);
        let label_top = if below.saturating_add(label_height) <= client_height - margin {
            below
        } else {
            display_selection
                .top
                .saturating_sub(label_height + margin)
                .max(margin)
        };
        let mut label_rect = RECT {
            left: label_left,
            top: label_top,
            right: label_left.saturating_add(label_width),
            bottom: label_top.saturating_add(label_height),
        };
        rounded_panel(hdc, label_rect, scale(12), PANEL, PANEL_EDGE);
        let _ = DrawTextW(
            hdc,
            label.as_ptr(),
            (label.len().saturating_sub(1)) as i32,
            &mut label_rect,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        if old_font != 0 {
            let _ = SelectObject(hdc, old_font);
        }
        if font != 0 {
            let _ = DeleteObject(font);
        }
    }

    const PANEL: u32 = rgb(28, 27, 38);
    const PANEL_EDGE: u32 = rgb(92, 88, 112);
    const SELECTION_BLUE: u32 = rgb(66, 147, 255);

    // Stock DC objects avoid allocating pens and brushes for every pointer move.
    unsafe fn rounded_panel(hdc: isize, rect: RECT, diameter: i32, fill: u32, edge: u32) {
        let saved = SaveDC(hdc);
        if saved == 0 {
            return;
        }
        SelectObject(hdc, GetStockObject(DC_BRUSH));
        SelectObject(hdc, GetStockObject(DC_PEN));
        SetDCBrushColor(hdc, fill);
        SetDCPenColor(hdc, edge);
        RoundRect(
            hdc,
            rect.left,
            rect.top,
            rect.right,
            rect.bottom,
            diameter,
            diameter,
        );
        RestoreDC(hdc, saved);
    }

    unsafe fn draw_toolbar_icon(
        hdc: isize,
        action: SelectorAction,
        x: i32,
        y: i32,
        size: i32,
        color: u32,
    ) {
        use SelectorAction::*;
        let paths: &[&[(i32, i32)]] = match action {
            Confirm => &[&[(1, 7), (5, 11), (13, 3)]],
            Cancel => &[&[(2, 2), (12, 12)], &[(2, 12), (12, 2)]],
            Copy => &[
                &[(5, 5), (13, 5), (13, 13), (5, 13), (5, 5)],
                &[(3, 9), (1, 9), (1, 1), (9, 1), (9, 3)],
            ],
            SaveAs => &[
                &[(7, 1), (7, 9)],
                &[(3, 5), (7, 9), (11, 5)],
                &[(1, 9), (1, 13), (13, 13), (13, 9)],
            ],
            Annotate => &[
                &[(1, 13), (2, 9), (10, 1), (13, 4), (5, 12), (1, 13)],
                &[(8, 3), (11, 6)],
            ],
            Pin => &[
                &[
                    (3, 1),
                    (11, 1),
                    (10, 2),
                    (10, 6),
                    (13, 9),
                    (1, 9),
                    (4, 6),
                    (4, 2),
                    (3, 1),
                ],
                &[(7, 9), (7, 14)],
            ],
            Ocr => return,
        };
        let pen = CreatePen(PS_SOLID, (size + 7) / 14, color);
        if pen == 0 {
            return;
        }
        let old = SelectObject(hdc, pen);
        for path in paths {
            let mut points = [POINT { x: 0, y: 0 }; 10];
            for (p, &(px, py)) in points.iter_mut().zip(*path) {
                p.x = x + (px * size + 7) / 14;
                p.y = y + (py * size + 7) / 14;
            }
            Polyline(hdc, points.as_ptr(), path.len().min(points.len()) as i32);
        }
        SelectObject(hdc, old);
        DeleteObject(pen);
    }

    unsafe fn draw_action_toolbar(
        hwnd: HWND,
        hdc: isize,
        state: &SelectorState,
        selection: LocalRect,
        display_selection: LocalRect,
        client_width: i32,
        client_height: i32,
    ) -> RECT {
        let (layout, dpi) = screen_toolbar(hwnd, display_selection, state.show_quick_actions);
        let scale = |v: i32| (v * dpi as i32 + 48) / 96;
        let bar = RECT {
            left: layout.info.left.min(if state.show_quick_actions {
                layout.pin.left
            } else {
                layout.confirm.left
            }),
            right: layout.cancel.right.max(layout.info.right),
            top: layout.copy.top,
            bottom: layout.confirm.bottom,
        };
        rounded_panel(hdc, bar, scale(20), PANEL, PANEL_EDGE);
        let cursor = cursor_points(hwnd, state).map(|p| p.client);
        let font = create_overlay_font(dpi, 12);
        let old_font = if font != 0 {
            SelectObject(hdc, font)
        } else {
            0
        };
        let _ = SetBkMode(hdc, TRANSPARENT as i32);
        let global_x = i64::from(state.origin_x) + i64::from(selection.left);
        let global_y = i64::from(state.origin_y) + i64::from(selection.top);
        let info = if layout.info.right - layout.info.left < scale(155) {
            format!("{}×{}", selection.width(), selection.height())
        } else {
            format!(
                "{global_x}, {global_y}  ·  {} × {}",
                selection.width(),
                selection.height()
            )
        };
        let mut info_rect = layout.info;
        let _ = SetTextColor(hdc, rgb(208, 204, 229));
        let _ = DrawTextW(
            hdc,
            wide(&info).as_ptr(),
            -1,
            &mut info_rect,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        use SelectorAction::*;
        for (action, mut rect, label) in [
            (Confirm, layout.confirm, state.confirm_label),
            (Cancel, layout.cancel, "取消"),
            (Pin, layout.pin, "固定"),
            (Annotate, layout.annotate, "标注"),
            (Copy, layout.copy, "复制"),
            (SaveAs, layout.save_as, "另存"),
            (Ocr, layout.ocr, "OCR"),
        ] {
            if !state.show_quick_actions && !matches!(action, Confirm | Cancel) {
                continue;
            }
            let hovered = cursor.is_some_and(|point| point_in_win32_rect(point, rect));
            let unavailable = action == Ocr && !state.ocr_available;
            if hovered || action == Confirm {
                let fill = match action {
                    Confirm if hovered => rgb(126, 91, 250),
                    Confirm => rgb(100, 66, 227),
                    _ => rgb(61, 58, 79),
                };
                let button = RECT {
                    left: rect.left + scale(2),
                    top: rect.top + scale(5),
                    right: rect.right - scale(2),
                    bottom: rect.bottom - scale(5),
                };
                rounded_panel(hdc, button, scale(12), fill, fill);
            }
            let color = if unavailable {
                rgb(164, 159, 180)
            } else {
                rgb(249, 248, 255)
            };
            if rect.right - rect.left >= scale(64) && label.chars().count() <= 2 {
                draw_toolbar_icon(
                    hdc,
                    action,
                    rect.left + scale(9),
                    rect.top + scale(14),
                    scale(14),
                    color,
                );
                rect.left += scale(18);
            }
            let _ = SetTextColor(hdc, color);
            let text = if unavailable && hovered {
                "未安装"
            } else {
                label
            };
            let _ = DrawTextW(
                hdc,
                wide(text).as_ptr(),
                -1,
                &mut rect,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        }
        if old_font != 0 {
            let _ = SelectObject(hdc, old_font);
        }
        if font != 0 {
            let _ = DeleteObject(font);
        }
        bar
    }

    unsafe fn draw_instruction(
        hwnd: HWND,
        hdc: isize,
        client_width: i32,
        state: &SelectorState,
        toolbar_bounds: Option<RECT>,
    ) {
        let (area, dpi) = monitor_area(hwnd, state.cursor);
        let client_width = client_width.min(area.right - area.left);
        let scale = |value: i32| ((i64::from(value) * i64::from(dpi) + 48) / 96) as i32;
        let instruction = if let Some(input) = &state.size_input {
            format!(
                "{}尺寸（宽x高，像素）：{}  ·  Enter 确认  ·  Esc 返回；尺寸须在截图范围内",
                if state.invalid_size {
                    "格式错误，请重新输入。"
                } else {
                    "输入"
                },
                input
            )
        } else if !state.editor.marks.is_empty() {
            "已标注 · Ctrl+A 继续标注 · Enter 完成 · Esc 取消截图".to_string()
        } else if state.manual_selection_locked {
            "方向键移动 · Ctrl+方向键调整大小 · Shift 加速 · D 输入尺寸 · R 重新框选 · Ctrl+Tab 吸附 · Enter 完成 · Esc 取消".to_string()
        } else {
            format!("拖动框选 · 窗口/控件吸附 {} · Tab 或滚轮切换层级 · Ctrl 拖动自由框选 · 按住空格松手标注 · Enter 完成 · Esc 取消", if state.snap_matches.len() > 1 { "（多个目标）" } else { "" })
        };
        let text = wide(&instruction);
        let width = scale(720)
            .min(client_width.saturating_sub(scale(16)))
            .max(scale(220));
        let height = scale(54);
        let left = area.left + (client_width.saturating_sub(width) / 2).max(0);
        let top = toolbar_bounds
            .filter(|bar| {
                bar.top < area.top + scale(18) + height + scale(8)
                    && bar.right > left
                    && bar.left < left + width
            })
            .map_or(area.top + scale(18), |bar| bar.bottom + scale(8));
        let mut rect = RECT {
            left,
            top,
            right: left.saturating_add(width),
            bottom: top.saturating_add(height),
        };
        rounded_panel(hdc, rect, scale(18), PANEL, PANEL_EDGE);
        rect.left += scale(8);
        rect.right -= scale(8);
        let font = create_overlay_font(dpi, 12);
        let old_font = if font != 0 {
            SelectObject(hdc, font)
        } else {
            0
        };
        let _ = SetBkMode(hdc, TRANSPARENT as i32);
        let _ = SetTextColor(hdc, rgb(255, 255, 255));
        let _ = DrawTextW(
            hdc,
            text.as_ptr(),
            (text.len().saturating_sub(1)) as i32,
            &mut rect,
            DT_CENTER | DT_VCENTER | DT_WORDBREAK | DT_NOPREFIX,
        );
        if old_font != 0 {
            let _ = SelectObject(hdc, old_font);
        }
        if font != 0 {
            let _ = DeleteObject(font);
        }
    }

    unsafe fn create_overlay_font(dpi: u32, points: i32) -> isize {
        super::create_screenshot_ui_font(dpi, if points >= 13 { 15 } else { 14 })
    }

    fn parse_size_input(input: &str) -> Option<(i32, i32)> {
        let (width, height) = input.split_once('x')?;
        let width = width.parse::<i32>().ok()?;
        let height = height.parse::<i32>().ok()?;
        (width > 0 && height > 0).then_some((width, height))
    }

    #[cfg(test)]
    mod size_input_tests {
        use super::{parse_size_input, selection_hit_test, DragKind, LocalRect, POINT};
        #[test]
        fn handles_distinguish_move_edges_and_corners() {
            let rect = LocalRect {
                left: 20,
                top: 30,
                right: 120,
                bottom: 130,
            };
            assert!(matches!(
                selection_hit_test(rect, POINT { x: 70, y: 80 }),
                Some(DragKind::Move { .. })
            ));
            assert!(matches!(
                selection_hit_test(rect, POINT { x: 20, y: 80 }),
                Some(DragKind::Resize {
                    horizontal: -1,
                    vertical: 0
                })
            ));
            assert!(matches!(
                selection_hit_test(rect, POINT { x: 120, y: 30 }),
                Some(DragKind::Resize {
                    horizontal: 1,
                    vertical: -1
                })
            ));
            assert!(selection_hit_test(rect, POINT { x: 0, y: 0 }).is_none());
        }
        #[test]
        fn dimensions_require_two_positive_integers() {
            assert_eq!(parse_size_input("640x480"), Some((640, 480)));
            for input in ["", "0x5", "2x0", "3", "1x2x3", "-1x2", "999999999999x1"] {
                assert_eq!(parse_size_input(input), None, "{input}");
            }
        }
    }

    fn shift_down() -> bool {
        unsafe { GetKeyState(i32::from(VK_SHIFT)) < 0 }
    }

    fn ctrl_down() -> bool {
        unsafe { GetKeyState(i32::from(VK_CONTROL)) < 0 }
    }

    fn alt_down() -> bool {
        unsafe { GetKeyState(i32::from(VK_MENU)) < 0 }
    }

    const fn rgb(red: u8, green: u8, blue: u8) -> u32 {
        red as u32 | ((green as u32) << 8) | ((blue as u32) << 16)
    }

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn last_win32_error(context: &str) -> RegionSelectorError {
        win32_error(context, unsafe { GetLastError() })
    }

    fn win32_error(context: &str, code: u32) -> RegionSelectorError {
        RegionSelectorError::new(format!(
            "{context}：{}（Win32={code}）",
            std::io::Error::from_raw_os_error(code as i32)
        ))
    }
}
