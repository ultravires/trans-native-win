//! Theme, fonts and GDI drawing primitives.

use std::ffi::c_void;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{COLORREF, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    CreateBitmap, CreateCompatibleDC, CreateDIBSection, CreateFontW, CreatePen, CreateSolidBrush,
    DeleteDC, DeleteObject, DrawTextW, FillRect, GetDC, GetStockObject, GetTextMetricsW, LineTo,
    MoveToEx, ReleaseDC, RoundRect, SelectObject, SetBkMode, SetTextColor, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, CLEARTYPE_QUALITY, DEFAULT_CHARSET, DIB_RGB_COLORS, FW_BOLD,
    FW_SEMIBOLD, HBRUSH, HDC, HFONT, HGDIOBJ, HPEN, NULL_BRUSH, PS_SOLID, TEXTMETRICW,
    TRANSPARENT, DT_CALCRECT, DT_CENTER, DT_EDITCONTROL, DT_NOPREFIX, DT_SINGLELINE,
    DT_VCENTER, DT_WORDBREAK,
};
use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows_sys::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, HICON, ICONINFO};

use crate::win::{color, scale, wide};

#[derive(Clone, Copy)]
pub struct Theme {
    pub dark: bool,
    pub bg: COLORREF,
    pub edit_bg: COLORREF,
    pub text: COLORREF,
    pub muted: COLORREF,
    pub border: COLORREF,
    pub accent: COLORREF,
    pub accent_hover: COLORREF,
    pub danger: COLORREF,
    pub button_text: COLORREF,
}

impl Theme {
    pub fn load() -> Self {
        let dark = !apps_use_light();
        if dark {
            Self {
                dark,
                bg: color(30, 30, 34),
                edit_bg: color(37, 37, 42),
                text: color(236, 236, 240),
                muted: color(150, 150, 160),
                border: color(58, 58, 66),
                accent: color(72, 138, 246),
                accent_hover: color(56, 118, 226),
                danger: color(242, 108, 108),
                button_text: color(255, 255, 255),
            }
        } else {
            Self {
                dark,
                bg: color(255, 255, 255),
                edit_bg: color(246, 246, 248),
                text: color(25, 25, 28),
                muted: color(100, 100, 108),
                border: color(222, 222, 228),
                accent: color(37, 99, 235),
                accent_hover: color(29, 78, 216),
                danger: color(200, 38, 38),
                button_text: color(255, 255, 255),
            }
        }
    }
}

fn apps_use_light() -> bool {
    let subkey = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    let value = wide("AppsUseLightTheme");
    let mut data: u32 = 1;
    let mut size = std::mem::size_of::<u32>() as u32;
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            &mut data as *mut u32 as *mut c_void,
            &mut size,
        )
    };
    rc == 0 && data != 0
}

pub struct UiRes {
    pub dpi: u32,
    pub theme: Theme,
    pub body: HFONT,
    pub small: HFONT,
    pub bold: HFONT,
    pub brush_bg: HBRUSH,
    pub brush_edit: HBRUSH,
    pub brush_accent: HBRUSH,
    pub brush_accent_hover: HBRUSH,
    pub pen_border: HPEN,
    pub pen_divider: HPEN,
    pub line_h: i32,
    pub small_h: i32,
}

impl UiRes {
    pub fn new(dpi: u32, theme: Theme) -> Self {
        let body = make_font(15, 400, dpi);
        let small = make_font(12, 400, dpi);
        let bold = make_font(15, FW_SEMIBOLD as i32, dpi);

        let brush_bg = unsafe { CreateSolidBrush(theme.bg) };
        let brush_edit = unsafe { CreateSolidBrush(theme.edit_bg) };
        let brush_accent = unsafe { CreateSolidBrush(theme.accent) };
        let brush_accent_hover = unsafe { CreateSolidBrush(theme.accent_hover) };
        let pen_border = unsafe { CreatePen(PS_SOLID, 1, theme.border) };
        let pen_divider = unsafe { CreatePen(PS_SOLID, 1, theme.border) };

        let (line_h, small_h) = unsafe {
            let hdc = GetDC(null_mut());
            let line_h = metric_height(hdc, body);
            let small_h = metric_height(hdc, small);
            ReleaseDC(null_mut(), hdc);
            (line_h.max(1), small_h.max(1))
        };

        Self {
            dpi,
            theme,
            body,
            small,
            bold,
            brush_bg,
            brush_edit,
            brush_accent,
            brush_accent_hover,
            pen_border,
            pen_divider,
            line_h,
            small_h,
        }
    }
}

impl Drop for UiRes {
    fn drop(&mut self) {
        unsafe {
            for handle in [self.body, self.small, self.bold] {
                DeleteObject(handle as HGDIOBJ);
            }
            for handle in [
                self.brush_bg,
                self.brush_edit,
                self.brush_accent,
                self.brush_accent_hover,
            ] {
                DeleteObject(handle as HGDIOBJ);
            }
            DeleteObject(self.pen_border as HGDIOBJ);
            DeleteObject(self.pen_divider as HGDIOBJ);
        }
    }
}

impl UiRes {
    /// Copy of the GDI handles, safe to use outside the app lock while the
    /// owning `UiRes` stays alive.
    pub fn snapshot(&self) -> UiSnapshot {
        UiSnapshot {
            dpi: self.dpi,
            theme: self.theme,
            body: self.body,
            small: self.small,
            bold: self.bold,
            brush_bg: self.brush_bg,
            brush_edit: self.brush_edit,
            brush_accent: self.brush_accent,
            brush_accent_hover: self.brush_accent_hover,
            pen_border: self.pen_border,
            pen_divider: self.pen_divider,
            line_h: self.line_h,
            small_h: self.small_h,
        }
    }
}

#[derive(Clone, Copy)]
pub struct UiSnapshot {
    pub dpi: u32,
    pub theme: Theme,
    pub body: HFONT,
    pub small: HFONT,
    pub bold: HFONT,
    pub brush_bg: HBRUSH,
    pub brush_edit: HBRUSH,
    pub brush_accent: HBRUSH,
    pub brush_accent_hover: HBRUSH,
    pub pen_border: HPEN,
    pub pen_divider: HPEN,
    pub line_h: i32,
    pub small_h: i32,
}

fn make_font(size: i32, weight: i32, dpi: u32) -> HFONT {
    let height = -scale(size, dpi).max(1);
    let face = wide("Microsoft YaHei UI");
    unsafe {
        CreateFontW(
            height,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            0,
            0,
            CLEARTYPE_QUALITY as u32,
            0,
            face.as_ptr(),
        )
    }
}

fn metric_height(hdc: HDC, font: HFONT) -> i32 {
    unsafe {
        if hdc.is_null() {
            return 16;
        }
        let old = SelectObject(hdc, font as HGDIOBJ);
        let mut tm: TEXTMETRICW = std::mem::zeroed();
        GetTextMetricsW(hdc, &mut tm);
        SelectObject(hdc, old);
        tm.tmHeight + tm.tmExternalLeading
    }
}

pub fn fill(hdc: HDC, rect: &RECT, brush: HBRUSH) {
    unsafe {
        FillRect(hdc, rect, brush);
    }
}

pub fn draw_text(hdc: HDC, text: &str, font: HFONT, color: COLORREF, rect: &RECT, flags: u32) {
    unsafe {
        let old = SelectObject(hdc, font as HGDIOBJ);
        SetBkMode(hdc, TRANSPARENT as i32);
        SetTextColor(hdc, color);
        let mut rect = *rect;
        let wide = wide(text);
        DrawTextW(hdc, wide.as_ptr(), -1, &mut rect, flags);
        SelectObject(hdc, old);
    }
}

pub fn measure_height(hdc: HDC, text: &str, font: HFONT, width: i32) -> i32 {
    if text.is_empty() {
        return 0;
    }
    unsafe {
        let old = SelectObject(hdc, font as HGDIOBJ);
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: width.max(10),
            bottom: 0,
        };
        let wide = wide(text);
        DrawTextW(
            hdc,
            wide.as_ptr(),
            -1,
            &mut rect,
            DT_CALCRECT | DT_WORDBREAK | DT_EDITCONTROL | DT_NOPREFIX,
        );
        SelectObject(hdc, old);
        (rect.bottom - rect.top).max(0)
    }
}

pub fn draw_close(hdc: HDC, rect: &RECT, color: COLORREF, width: i32) {
    unsafe {
        let pen = CreatePen(PS_SOLID, width.max(1), color);
        let old = SelectObject(hdc, pen as HGDIOBJ);
        let pad = (rect.right - rect.left) / 3;
        let (x1, y1) = (rect.left + pad, rect.top + pad);
        let (x2, y2) = (rect.right - pad, rect.bottom - pad);
        MoveToEx(hdc, x1, y1, null_mut());
        LineTo(hdc, x2, y2);
        MoveToEx(hdc, x2, y1, null_mut());
        LineTo(hdc, x1, y2);
        SelectObject(hdc, old);
        DeleteObject(pen as HGDIOBJ);
    }
}

pub fn draw_border(hdc: HDC, w: i32, h: i32, radius: i32, pen: HPEN) {
    unsafe {
        let old_brush = SelectObject(hdc, GetStockObject(NULL_BRUSH as i32));
        let old_pen = SelectObject(hdc, pen as HGDIOBJ);
        RoundRect(hdc, 0, 0, w, h, radius, radius);
        SelectObject(hdc, old_pen);
        SelectObject(hdc, old_brush);
    }
}

pub const SINGLE_LINE: u32 = DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX;
pub const LEFT_TOP: u32 = DT_NOPREFIX;

// ---------------------------------------------------------------------------
// Tray icon: a rounded blue tile with a white 译, rasterized at runtime.

pub fn create_icon() -> HICON {
    const SIZE: i32 = 32;
    unsafe {
        let screen = GetDC(null_mut());
        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: SIZE,
            biHeight: -SIZE,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        };
        let mut bits: *mut c_void = null_mut();
        let color_bmp = CreateDIBSection(
            screen,
            &bmi,
            DIB_RGB_COLORS,
            &mut bits,
            null_mut(),
            0,
        );
        if color_bmp.is_null() || bits.is_null() {
            ReleaseDC(null_mut(), screen);
            return null_mut();
        }
        let mem = CreateCompatibleDC(screen);
        let old_bmp = SelectObject(mem, color_bmp as HGDIOBJ);

        let brush = CreateSolidBrush(color(45, 104, 240));
        let full = RECT {
            left: 0,
            top: 0,
            right: SIZE,
            bottom: SIZE,
        };
        FillRect(mem, &full, brush);
        DeleteObject(brush as HGDIOBJ);

        let face = wide("Microsoft YaHei UI");
        let font = CreateFontW(
            -22,
            0,
            0,
            0,
            FW_BOLD as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            0,
            0,
            CLEARTYPE_QUALITY as u32,
            0,
            face.as_ptr(),
        );
        let old_font = SelectObject(mem, font as HGDIOBJ);
        SetBkMode(mem, TRANSPARENT as i32);
        SetTextColor(mem, color(255, 255, 255));
        let mut rect = RECT {
            left: 0,
            top: 1,
            right: SIZE,
            bottom: SIZE,
        };
        let glyph = wide("译");
        DrawTextW(
            mem,
            glyph.as_ptr(),
            -1,
            &mut rect,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        SelectObject(mem, old_font);
        DeleteObject(font as HGDIOBJ);

        // Apply the rounded-square alpha mask.
        let px = bits as *mut u8;
        for y in 0..SIZE {
            for x in 0..SIZE {
                let idx = ((y * SIZE + x) * 4) as isize;
                if inside_round(x, y, SIZE, 7) {
                    *px.offset(idx + 3) = 255;
                } else {
                    *px.offset(idx) = 0;
                    *px.offset(idx + 1) = 0;
                    *px.offset(idx + 2) = 0;
                    *px.offset(idx + 3) = 0;
                }
            }
        }

        let mask_bits = [0u8; 128];
        let mask = CreateBitmap(SIZE, SIZE, 1, 1, mask_bits.as_ptr() as *const c_void);
        let info = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask,
            hbmColor: color_bmp,
        };
        let icon = CreateIconIndirect(&info);

        SelectObject(mem, old_bmp);
        DeleteObject(color_bmp as HGDIOBJ);
        DeleteObject(mask as HGDIOBJ);
        DeleteDC(mem);
        ReleaseDC(null_mut(), screen);
        icon
    }
}

fn inside_round(x: i32, y: i32, size: i32, radius: i32) -> bool {
    let half = size as f32 / 2.0;
    let r = radius as f32;
    let px = x as f32 + 0.5 - half;
    let py = y as f32 + 0.5 - half;
    let qx = px.abs() - (half - r);
    let qy = py.abs() - (half - r);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    outside + qx.max(qy).min(0.0) - r <= 0.0
}
