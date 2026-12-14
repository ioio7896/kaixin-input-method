// Native selection editor. All marks stay in source image pixels until export.
use windows_sys::Win32::Graphics::Gdi::{
    CreateDIBSection, GdiFlush, GetMonitorInfoW, MonitorFromPoint, SetMapMode, SetViewportExtEx,
    SetViewportOrgEx, SetWindowExtEx, MM_ANISOTROPIC, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};

fn monitor_area(hwnd: HWND, point: POINT) -> (RECT, u32) {
    unsafe {
        let mut screen = point;
        windows_sys::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut screen);
        let monitor = MonitorFromPoint(screen, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        let mut area: RECT = zeroed();
        GetClientRect(hwnd, &mut area);
        if GetMonitorInfoW(monitor, &mut info) != 0 {
            let x = screen.x - point.x;
            let y = screen.y - point.y;
            let m = info.rcMonitor;
            let clipped = RECT {
                left: (m.left - x).max(0),
                top: (m.top - y).max(0),
                right: (m.right - x).min(area.right),
                bottom: (m.bottom - y).min(area.bottom),
            };
            if clipped.right > clipped.left && clipped.bottom > clipped.top {
                area = clipped;
            }
        }
        let (mut dx, mut dy) = (0, 0);
        if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) != 0 {
            dx = GetDpiForWindow(hwnd);
        }
        (area, dx.clamp(96, 768))
    }
}

fn selection_area(hwnd: HWND, r: LocalRect) -> (RECT, u32) {
    monitor_area(
        hwnd,
        POINT {
            x: r.left + r.width() / 2,
            y: r.top + r.height() / 2,
        },
    )
}

fn screen_toolbar(hwnd: HWND, r: LocalRect, quick: bool) -> (ActionToolbarLayout, u32) {
    let (area, dpi) = selection_area(hwnd, r);
    let local = LocalRect {
        left: r.left - area.left,
        top: r.top - area.top,
        right: r.right - area.left,
        bottom: r.bottom - area.top,
    };
    let mut layout = action_toolbar_layout(
        local,
        area.right - area.left,
        area.bottom - area.top,
        dpi,
        quick,
    );
    for button in [
        &mut layout.info,
        &mut layout.copy,
        &mut layout.save_as,
        &mut layout.ocr,
        &mut layout.annotate,
        &mut layout.pin,
        &mut layout.confirm,
        &mut layout.cancel,
    ] {
        button.left += area.left;
        button.right += area.left;
        button.top += area.top;
        button.bottom += area.top;
    }
    (layout, dpi)
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Shape {
    #[default]
    Box,
    Oval,
    Arrow,
    Line,
    Pen,
    Mask,
    Text,
    Number,
}

struct Mark {
    shape: Shape,
    color: u32,
    width: i32,
    points: Vec<POINT>,
    text: Vec<u16>,
}

const INKS: [u32; 6] = [
    rgb(244, 54, 70),
    rgb(255, 188, 25),
    rgb(18, 190, 113),
    rgb(45, 125, 255),
    rgb(255, 255, 255),
    rgb(0, 0, 0),
];
const WEIGHTS: [i32; 3] = [3, 5, 8];

#[derive(Default)]
struct Editor {
    active: bool,
    standalone: bool,
    flip: bool,
    tool: Shape,
    ink: usize,
    weight: usize,
    marks: Vec<Mark>,
    redo: Vec<Mark>,
    draft: Option<Mark>,
}

impl Editor {
    fn start(&mut self, point: POINT) {
        self.finish();
        let text = if self.tool == Shape::Number {
            (1 + self
                .marks
                .iter()
                .filter(|m| m.shape == Shape::Number)
                .count())
            .to_string()
            .encode_utf16()
            .collect()
        } else {
            Vec::new()
        };
        self.draft = Some(Mark {
            shape: self.tool,
            color: INKS[self.ink],
            width: WEIGHTS[self.weight],
            points: vec![point],
            text,
        });
        if self.tool == Shape::Number {
            self.finish();
        }
    }
    fn drawing(&self) -> bool {
        self.draft.as_ref().is_some_and(|m| m.shape != Shape::Text)
    }
    fn extend(&mut self, mut point: POINT, r: LocalRect) {
        if !self.drawing() {
            return;
        }
        point.x = point.x.clamp(r.left, r.right - 1);
        point.y = point.y.clamp(r.top, r.bottom - 1);
        if let Some(mark) = self.draft.as_mut() {
            if mark.shape != Shape::Pen {
                mark.points.truncate(1);
            }
            if mark
                .points
                .last()
                .is_some_and(|p| p.x != point.x || p.y != point.y)
            {
                mark.points.push(point);
            }
        }
    }
    fn finish(&mut self) {
        if let Some(mark) = self.draft.take() {
            if !mark.text.is_empty() || mark.points.len() > 1 {
                self.marks.push(mark);
                self.redo.clear();
            }
        }
    }
    fn undo(&mut self) {
        if self.draft.take().is_none() {
            if let Some(mark) = self.marks.pop() {
                self.redo.push(mark);
            }
        }
    }
    fn redo(&mut self) {
        self.finish();
        if let Some(mark) = self.redo.pop() {
            self.marks.push(mark);
        }
    }
    fn input(&mut self, c: u16) {
        if let Some(m) = self.draft.as_mut().filter(|m| m.shape == Shape::Text) {
            if c == 8 {
                if matches!(m.text.pop(), Some(0xdc00..=0xdfff)) {
                    m.text.pop();
                }
            } else if c >= 32 && m.text.len() < 2048 {
                m.text.push(c);
            }
        }
    }

    // Use the same drawing commands in the overlay and in the top-down output DIB.
    unsafe fn render(&self, dc: isize, src: LocalRect, dst: LocalRect, preview: bool) -> bool {
        let saved = SaveDC(dc);
        if saved == 0 {
            return false;
        }
        let mut ok = IntersectClipRect(dc, dst.left, dst.top, dst.right, dst.bottom) != 0;
        SetMapMode(dc, MM_ANISOTROPIC);
        SetWindowExtEx(dc, src.width(), src.height(), std::ptr::null_mut());
        SetViewportExtEx(dc, dst.width(), dst.height(), std::ptr::null_mut());
        windows_sys::Win32::Graphics::Gdi::SetWindowOrgEx(
            dc,
            src.left,
            src.top,
            std::ptr::null_mut(),
        );
        SetViewportOrgEx(dc, dst.left, dst.top, std::ptr::null_mut());
        SetBkMode(dc, TRANSPARENT as i32);
        for (i, m) in self.marks.iter().chain(self.draft.iter()).enumerate() {
            let first = m.points[0];
            let last = *m.points.last().unwrap();
            let r = LocalRect::from_points(first, last);
            let pen = CreatePen(PS_SOLID, m.width, m.color);
            if pen == 0 {
                ok = false;
                break;
            }
            let old = SelectObject(dc, pen);
            SelectObject(dc, GetStockObject(NULL_BRUSH));
            SetTextColor(dc, m.color);
            ok &= match m.shape {
                Shape::Box => Rectangle(dc, r.left, r.top, r.right + 1, r.bottom + 1) != 0,
                Shape::Oval => Ellipse(dc, r.left, r.top, r.right + 1, r.bottom + 1) != 0,
                Shape::Mask => {
                    SetDCBrushColor(dc, rgb(0, 0, 0));
                    let rect = RECT {
                        left: r.left,
                        top: r.top,
                        right: r.right + 1,
                        bottom: r.bottom + 1,
                    };
                    FillRect(dc, &rect, GetStockObject(DC_BRUSH)) != 0
                }
                Shape::Text | Shape::Number => {
                    let h = 16 + m.width * 2;
                    let font = super::create_screenshot_ui_font(96, h);
                    let old_font = SelectObject(dc, font);
                    let mut rect = RECT {
                        left: first.x,
                        top: first.y,
                        right: src.right,
                        bottom: src.bottom,
                    };
                    let mut label = m.text.clone();
                    if m.shape == Shape::Number {
                        let radius = h * 4 / 5;
                        rect = RECT {
                            left: first.x - radius,
                            top: first.y - radius,
                            right: first.x + radius,
                            bottom: first.y + radius,
                        };
                        SelectObject(dc, GetStockObject(DC_BRUSH));
                        SetDCBrushColor(dc, m.color);
                        Ellipse(dc, rect.left, rect.top, rect.right, rect.bottom);
                        SetTextColor(
                            dc,
                            if m.color == INKS[4] || m.color == INKS[1] {
                                0
                            } else {
                                0xffffff
                            },
                        );
                    } else if preview && i == self.marks.len() {
                        label.push('|' as u16);
                    }
                    let flags = if m.shape == Shape::Number {
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE
                    } else {
                        DT_WORDBREAK
                    };
                    let drawn = DrawTextW(
                        dc,
                        label.as_ptr(),
                        label.len() as i32,
                        &mut rect,
                        flags | DT_NOPREFIX,
                    );
                    SelectObject(dc, old_font);
                    DeleteObject(font);
                    drawn != 0 && font != 0
                }
                Shape::Pen | Shape::Arrow | Shape::Line => {
                    if m.shape == Shape::Arrow {
                        let a = ((first.y - last.y) as f64).atan2((first.x - last.x) as f64);
                        let len = ((r.width() as f64).hypot(r.height() as f64) * 0.45)
                            .min(10.0 + 3.0 * m.width as f64);
                        let wing = |angle: f64| POINT {
                            x: last.x + (angle.cos() * len) as i32,
                            y: last.y + (angle.sin() * len) as i32,
                        };
                        let head = [wing(a - 0.5), last, wing(a + 0.5)];
                        Polyline(dc, head.as_ptr(), 3);
                    }
                    m.points.len() < 2
                        || Polyline(dc, m.points.as_ptr(), m.points.len() as i32) != 0
                }
            };
            SelectObject(dc, old);
            DeleteObject(pen);
        }
        RestoreDC(dc, saved);
        ok
    }
    fn export(
        &self,
        state: &SelectorState,
        src: LocalRect,
    ) -> Result<RgbaImage, RegionSelectorError> {
        let mut info = state.bitmap_info;
        info.bmiHeader.biWidth = src.width();
        info.bmiHeader.biHeight = -src.height();
        let row = src.width() as usize * 4;
        let len = row * src.height() as usize;
        info.bmiHeader.biSizeImage = len as u32;
        let mut bits = std::ptr::null_mut();
        let err = || RegionSelectorError::new("标注图片合成失败，已停止输出。");
        unsafe {
            let dc = CreateCompatibleDC(0);
            if dc == 0 {
                return Err(err());
            }
            let dib = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, 0, 0);
            let old = if dib != 0 { SelectObject(dc, dib) } else { 0 };
            let result = if old == 0 || bits.is_null() {
                Err(err())
            } else {
                for y in 0..src.height() as usize {
                    let start = ((y + src.top as usize) * state.image_width as usize
                        + src.left as usize)
                        * 4;
                    std::ptr::copy_nonoverlapping(
                        state.original_bgra.as_ptr().add(start),
                        bits.cast::<u8>().add(y * row),
                        row,
                    );
                }
                let dst = LocalRect {
                    left: 0,
                    top: 0,
                    right: src.width(),
                    bottom: src.height(),
                };
                if self.render(dc, src, dst, false) && GdiFlush() != 0 {
                    let mut rgba = std::slice::from_raw_parts(bits.cast::<u8>(), len).to_vec();
                    for p in rgba.chunks_exact_mut(4) {
                        p.swap(0, 2);
                        p[3] = 255;
                    }
                    RgbaImage::from_raw(src.width() as u32, src.height() as u32, rgba)
                        .ok_or_else(err)
                } else {
                    Err(err())
                }
            };
            if old != 0 {
                SelectObject(dc, old);
            }
            if dib != 0 {
                DeleteObject(dib);
            }
            DeleteDC(dc);
            result
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum EditButton {
    Tool(Shape),
    Ink,
    Weight,
    Undo,
    Redo,
    Flip,
    Back,
    Done,
}
impl SelectorState {
    fn edit_view(&self, w: i32, h: i32) -> LocalRect {
        let src = self.selection.unwrap();
        if !self.editor.standalone {
            return scale_local_rect_to_client(src, self.image_width, self.image_height, w, h);
        }
        let scale = ((w - 24).max(1) as f64 / src.width() as f64)
            .min((h - 140).max(1) as f64 / src.height() as f64)
            .min(4.0);
        let width = (src.width() as f64 * scale).round().max(1.0) as i32;
        let height = (src.height() as f64 * scale).round().max(1.0) as i32;
        let left = (w - width) / 2;
        let top = (h - height) / 2;
        LocalRect {
            left,
            top,
            right: left + width,
            bottom: top + height,
        }
    }

    unsafe fn edit_toolbar(&self, hwnd: HWND, dc: isize, hit: POINT) -> Option<EditButton> {
        use EditButton::*;
        use Shape::*;
        let mut client: RECT = zeroed();
        GetClientRect(hwnd, &mut client);
        let r = self.edit_view(client.right, client.bottom);
        let (area, dpi) = selection_area(hwnd, r);
        let scale = |v: i32| (v * dpi as i32 + 48) / 96;
        let buttons = [
            (Tool(Box), "矩形"),
            (Tool(Oval), "椭圆"),
            (Tool(Arrow), "箭头"),
            (Tool(Line), "直线"),
            (Tool(Pen), "画笔"),
            (Tool(Text), "文字"),
            (Tool(Number), "编号"),
            (Tool(Mask), "遮挡"),
            (Ink, "●"),
            (Weight, ["细", "中", "粗"][self.editor.weight]),
            (Undo, "撤销"),
            (Redo, "重做"),
            (Flip, "移栏"),
            (
                Back,
                if self.editor.standalone {
                    "取消"
                } else {
                    "返回"
                },
            ),
            (
                Done,
                if self.editor.standalone {
                    "应用"
                } else {
                    self.confirm_label
                },
            ),
        ];
        let margin = scale(6);
        let available = (area.right - area.left - 2 * margin).max(1);
        let cols = (available / scale(58)).clamp(1, buttons.len() as i32);
        let rows = (buttons.len() as i32 + cols - 1) / cols;
        let step = scale(66).min(available / cols);
        let row = scale(40);
        let width = step * cols;
        let height = row * rows;
        let left = r.left.clamp(
            area.left + margin,
            (area.right - margin - width).max(area.left + margin),
        );
        let below = r.bottom + margin + height <= area.bottom;
        let top = if below ^ self.editor.flip {
            r.bottom + margin
        } else {
            r.top - margin - height
        }
        .clamp(
            area.top + margin,
            (area.bottom - margin - height).max(area.top + margin),
        );
        let bar = RECT {
            left,
            top,
            right: left + width,
            bottom: top + height,
        };
        let saved = if dc != 0 { SaveDC(dc) } else { 0 };
        let font = if dc != 0 {
            create_overlay_font(dpi, 12)
        } else {
            0
        };
        if dc != 0 {
            rounded_panel(dc, bar, scale(12), PANEL, PANEL_EDGE);
            SelectObject(dc, font);
            SetBkMode(dc, TRANSPARENT as i32);
        }
        let mut result = None;
        for (i, (cmd, label)) in buttons.iter().enumerate() {
            let x = left + (i as i32 % cols) * step;
            let y = top + (i as i32 / cols) * row;
            let mut cell = RECT {
                left: x + 2,
                top: y + 3,
                right: x + step - 2,
                bottom: y + row - 3,
            };
            let hovered = point_in_win32_rect(hit, cell);
            if hovered {
                result = Some(*cmd);
            }
            if dc == 0 {
                continue;
            }
            let active = *cmd == Tool(self.editor.tool) || *cmd == Done;
            if hovered || active {
                let fill = if active {
                    rgb(100, 66, 227)
                } else {
                    rgb(63, 61, 79)
                };
                rounded_panel(dc, cell, scale(9), fill, fill);
            }
            let disabled =
                (*cmd == Undo && self.editor.marks.is_empty() && self.editor.draft.is_none())
                    || (*cmd == Redo && self.editor.redo.is_empty());
            SetTextColor(
                dc,
                if *cmd == Ink {
                    INKS[self.editor.ink]
                } else if disabled {
                    rgb(139, 134, 156)
                } else {
                    0xffffff
                },
            );
            DrawTextW(
                dc,
                wide(label).as_ptr(),
                -1,
                &mut cell,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        }
        if dc != 0 {
            RestoreDC(dc, saved);
            DeleteObject(font);
        }
        result
    }

    unsafe fn edit_click(&mut self, hwnd: HWND, p: CursorPoints) {
        use EditButton::*;
        let button = self.edit_toolbar(hwnd, 0, p.client);
        if !matches!(button, Some(Undo | Redo)) {
            self.editor.finish();
        }
        match button {
            Some(Tool(tool)) => self.editor.tool = tool,
            Some(Ink) => self.editor.ink = (self.editor.ink + 1) % INKS.len(),
            Some(Weight) => self.editor.weight = (self.editor.weight + 1) % WEIGHTS.len(),
            Some(Undo) => self.editor.undo(),
            Some(Redo) => self.editor.redo(),
            Some(Flip) => self.editor.flip ^= true,
            Some(Back) if self.editor.standalone => {
                cancel_and_destroy(hwnd, Some(self));
                return;
            }
            Some(Back) => self.editor.active = false,
            Some(Done) => {
                if self.confirm().unwrap_or(false) {
                    DestroyWindow(hwnd);
                }
                return;
            }
            None => {
                if self.selection.is_some_and(|r| point_in_rect(p.image, r)) {
                    self.editor.start(p.image);
                    if self.editor.drawing() {
                        SetCapture(hwnd);
                    }
                }
            }
        }
        InvalidateRect(hwnd, null(), 0);
    }
    unsafe fn edit_key(&mut self, hwnd: HWND, key: u32) {
        if self.editor.drawing() && !matches!(key, 13 | 27 | 0x59 | 0x5a) {
            return;
        }
        if self.editor.drawing() {
            ReleaseCapture();
            self.editor.finish();
        }
        match key {
            0x5a if ctrl_down() => self.editor.undo(),
            0x59 if ctrl_down() => self.editor.redo(),
            9 => self.editor.flip ^= true,
            27 if self.editor.draft.is_some() => self.editor.draft = None,
            27 if !self.editor.standalone => self.editor.active = false,
            27 => {
                cancel_and_destroy(hwnd, Some(self));
                return;
            }
            13 if self.editor.draft.is_some() => self.editor.finish(),
            13 => {
                if self.confirm().unwrap_or(false) {
                    DestroyWindow(hwnd);
                }
                return;
            }
            key if ctrl_down() && !self.editor.standalone => {
                if let Some(action) = super::quick_action_for_key(key, self.ocr_available) {
                    if action == RegionAction::Annotate {
                        self.editor.finish();
                        self.editor.active = false;
                    } else {
                        self.action = action;
                        if self.confirm().unwrap_or(false) {
                            DestroyWindow(hwnd);
                        }
                        return;
                    }
                }
            }
            _ => return,
        }
        InvalidateRect(hwnd, null(), 0);
    }
}
