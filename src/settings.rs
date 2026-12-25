//! The preferences window: global hotkeys and panel behaviour.

use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HINSTANCE, HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreatePen, DeleteDC,
    DeleteObject, EndPaint, GetMonitorInfoW, GetStockObject, InvalidateRect, LineTo,
    MapWindowPoints, MonitorFromPoint, MoveToEx, RoundRect, SelectObject, HGDIOBJ,
    MONITORINFO, MONITOR_DEFAULTTONEAREST, NULL_PEN, PAINTSTRUCT, PS_SOLID, SRCCOPY, DT_CENTER,
    DT_END_ELLIPSIS, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, SetFocus, VK_CONTROL, VK_DELETE, VK_ESCAPE, VK_F4, VK_LWIN, VK_MENU, VK_RWIN,
    VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetClientRect, GetWindowRect, LoadCursorW, RegisterClassExW,
    SetForegroundWindow, SetWindowPos, ShowWindow, CS_DROPSHADOW, HTCAPTION, HTCLIENT,
    HWND_TOPMOST, IDC_ARROW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_SHOWNORMAL, WA_INACTIVE,
    WM_ACTIVATE, WM_CLOSE, WM_DPICHANGED, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONUP, WM_NCHITTEST,
    WM_PAINT, WM_SETTINGCHANGE, WM_SIZE, WM_SYSCHAR, WM_SYSKEYDOWN, WNDCLASSEXW, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};

use crate::app::{self, with_app};
use crate::config;
use crate::ui::{self, UiSnapshot};
use crate::win::{self, scale, wide};

const CLASS: &str = "TransNativeWinSettings";
const HOTKEY_LABELS: [&str; 3] = ["划词翻译", "输入翻译", "翻译剪贴板"];

pub struct SettingsState {
    pub hwnd: HWND,
    /// Index (into the three hotkeys) currently waiting for a key press.
    pub capture: Option<usize>,
    pub error: String,
    pub width: i32,
    pub height: i32,
    pub positioned: bool,
    pub close_rect: RECT,
    pub hotkey_rects: [RECT; 3],
    pub restore_rect: RECT,
}

impl Default for SettingsState {
    fn default() -> Self {
        let empty = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        Self {
            hwnd: null_mut(),
            capture: None,
            error: String::new(),
            width: 0,
            height: 0,
            positioned: false,
            close_rect: empty,
            hotkey_rects: [empty; 3],
            restore_rect: empty,
        }
    }
}

pub unsafe fn register(hinst: HINSTANCE) {
    let class = wide(CLASS);
    let mut wc = WNDCLASSEXW::default();
    wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
    wc.style = CS_DROPSHADOW;
    wc.lpfnWndProc = Some(settings_proc);
    wc.hInstance = hinst;
    wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
    wc.lpszClassName = class.as_ptr();
    RegisterClassExW(&wc);
}

pub unsafe fn create(owner: HWND, hinst: HINSTANCE, snapshot: UiSnapshot) -> HWND {
    let class = wide(CLASS);
    let title = wide("译 · 设置");
    let hwnd = CreateWindowExW(
        WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
        class.as_ptr(),
        title.as_ptr(),
        WS_POPUP,
        0,
        0,
        scale(520, snapshot.dpi),
        scale(360, snapshot.dpi),
        owner,
        null_mut(),
        hinst,
        null(),
    );
    if !hwnd.is_null() {
        win::dwm_dark(hwnd, snapshot.theme.dark);
    }
    hwnd
}

pub fn show() {
    let hwnd = app::ensure_settings();
    if hwnd.is_null() {
        return;
    }
    with_app(|a| a.settings.error.clear());
    let positioned = with_app(|a| a.settings.positioned);
    layout(!positioned);
    let dpi = win::dpi_of(hwnd);
    app::ensure_dpi(dpi);
    layout(!positioned);
    unsafe {
        ShowWindow(hwnd, SW_SHOWNORMAL);
        SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
        );
        let _ = SetForegroundWindow(hwnd);
        SetFocus(hwnd);
        InvalidateRect(hwnd, null(), 1);
    }
}

pub fn apply_theme() {
    let (hwnd, snapshot) = with_app(|a| (a.settings.hwnd, a.ui.snapshot()));
    if hwnd.is_null() {
        return;
    }
    unsafe {
        win::dwm_dark(hwnd, snapshot.theme.dark);
        InvalidateRect(hwnd, null(), 1);
    }
}

// ---------------------------------------------------------------------------
// Layout

fn layout(center: bool) {
    let hwnd = with_app(|a| a.settings.hwnd);
    if hwnd.is_null() {
        return;
    }
    let snapshot = app::ui_snapshot();
    let s = |v: i32| scale(v, snapshot.dpi);
    let margin = s(20);
    let width = s(520);
    let header = s(52);
    let footer = s(34);
    let section_h = s(26);
    let row_h = s(44);
    let pill_w = s(168);
    let pill_h = s(30);
    let hint_h = s(24);
    let gap = s(10);
    let toggle_h = s(40);
    let height = header
        + s(6)
        + section_h
        + row_h * 3
        + hint_h
        + gap
        + section_h
        + toggle_h
        + s(10)
        + footer;

    let rows_top = header + s(6) + section_h;
    let mut hotkey_rects = [RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    }; 3];
    for (i, rect) in hotkey_rects.iter_mut().enumerate() {
        let top = rows_top + i as i32 * row_h + (row_h - pill_h) / 2;
        *rect = RECT {
            left: width - margin - pill_w,
            top,
            right: width - margin,
            bottom: top + pill_h,
        };
    }
    let hint_y = rows_top + row_h * 3 + s(2);
    let behavior_top = hint_y + hint_h + gap;
    let toggle_top = behavior_top + section_h;
    let restore_rect = RECT {
        left: margin,
        top: toggle_top,
        right: width - margin,
        bottom: toggle_top + toggle_h,
    };
    let close_rect = RECT {
        left: width - margin - s(24),
        top: s(12),
        right: width - margin,
        bottom: s(36),
    };

    let (cx, cy) = win::cursor_pos();
    let work = work_area(cx, cy);
    let (mut x, mut y) = if center {
        (
            work.left + (work.right - work.left - width) / 2,
            work.top + (work.bottom - work.top - height) / 2,
        )
    } else {
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        unsafe {
            GetWindowRect(hwnd, &mut rect);
        }
        (rect.left, rect.top)
    };
    x = x.clamp(
        work.left + s(8),
        (work.right - width - s(8)).max(work.left + s(8)),
    );
    y = y.clamp(
        work.top + s(8),
        (work.bottom - height - s(8)).max(work.top + s(8)),
    );

    unsafe {
        SetWindowPos(hwnd, HWND_TOPMOST, x, y, width, height, SWP_NOACTIVATE);
        win::round_region(hwnd, width, height, s(20));
    }
    with_app(|a| {
        a.settings.width = width;
        a.settings.height = height;
        a.settings.positioned = true;
        a.settings.close_rect = close_rect;
        a.settings.hotkey_rects = hotkey_rects;
        a.settings.restore_rect = restore_rect;
    });
    unsafe {
        InvalidateRect(hwnd, null(), 0);
    }
}

fn work_area(x: i32, y: i32) -> RECT {
    unsafe {
        let monitor = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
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
        if !monitor.is_null() && GetMonitorInfoW(monitor, &mut info) != 0 {
            info.rcWork
        } else {
            let (w, h) = win::screen_size();
            RECT {
                left: 0,
                top: 0,
                right: w,
                bottom: h,
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Painting

fn paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
    if hdc.is_null() {
        return;
    }
    let snapshot = app::ui_snapshot();
    let s = |v: i32| scale(v, snapshot.dpi);
    let (capture, error, close_rect, hotkey_rects, restore_rect, width, height) =
        with_app(|a| {
            (
                a.settings.capture,
                a.settings.error.clone(),
                a.settings.close_rect,
                a.settings.hotkey_rects,
                a.settings.restore_rect,
                a.settings.width,
                a.settings.height,
            )
        });
    let cfg = with_app(|a| a.config.clone());

    let mut client = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    unsafe {
        GetClientRect(hwnd, &mut client);
    }
    let w = if width > 0 { width } else { client.right };
    let h = if height > 0 { height } else { client.bottom };
    if w <= 0 || h <= 0 {
        unsafe {
            EndPaint(hwnd, &ps);
        }
        return;
    }

    unsafe {
        let mem = CreateCompatibleDC(hdc);
        let bmp = CreateCompatibleBitmap(hdc, w, h);
        let old = SelectObject(mem, bmp as HGDIOBJ);
        let bg = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        ui::fill(mem, &bg, snapshot.brush_bg);
        ui::draw_border(mem, w, h, s(22), snapshot.pen_border);

        let margin = s(20);
        let header = s(52);
        let title_rect = RECT {
            left: margin,
            top: 0,
            right: margin + s(24),
            bottom: header,
        };
        ui::draw_text(
            mem,
            "译",
            snapshot.bold,
            snapshot.theme.accent,
            &title_rect,
            ui::SINGLE_LINE,
        );
        let subtitle_rect = RECT {
            left: margin + s(26),
            top: 0,
            right: w - margin - s(36),
            bottom: header,
        };
        ui::draw_text(
            mem,
            "设置",
            snapshot.small,
            snapshot.theme.muted,
            &subtitle_rect,
            ui::SINGLE_LINE,
        );
        ui::draw_close(mem, &close_rect, snapshot.theme.muted, s(1));

        let section_h = s(26);
        let section_rect = RECT {
            left: margin,
            top: header + s(6),
            right: w - margin,
            bottom: header + s(6) + section_h,
        };
        ui::draw_text(
            mem,
            "快捷键",
            snapshot.small,
            snapshot.theme.muted,
            &section_rect,
            ui::SINGLE_LINE,
        );

        let codes = [
            &cfg.hotkey_selection,
            &cfg.hotkey_panel,
            &cfg.hotkey_clipboard,
        ];
        for (i, pill) in hotkey_rects.iter().enumerate() {
            let label_rect = RECT {
                left: margin,
                top: pill.top - s(8),
                right: pill.left - s(12),
                bottom: pill.bottom + s(8),
            };
            ui::draw_text(
                mem,
                HOTKEY_LABELS[i],
                snapshot.body,
                snapshot.theme.text,
                &label_rect,
                ui::SINGLE_LINE | DT_END_ELLIPSIS,
            );
            let capturing = capture == Some(i);
            let (text, color) = if capturing {
                ("按键…".to_string(), snapshot.theme.accent)
            } else {
                (codes[i].clone(), snapshot.theme.text)
            };
            draw_pill(mem, pill, capturing, snapshot, s(8), &text, color);
        }

        let hint_y = header + s(6) + section_h + s(44) * 3 + s(2);
        let hint_rect = RECT {
            left: margin,
            top: hint_y,
            right: w - margin,
            bottom: hint_y + s(24),
        };
        let hint = if capture.is_some() {
            "按下新的组合键 · Delete 恢复默认 · Esc 取消"
        } else {
            "点击快捷键后按下新的组合键 · 至少包含 Ctrl 或 Alt"
        };
        ui::draw_text(
            mem,
            hint,
            snapshot.small,
            snapshot.theme.muted,
            &hint_rect,
            ui::SINGLE_LINE | DT_END_ELLIPSIS,
        );

        let behavior_top = hint_y + s(24) + s(10);
        let behavior_rect = RECT {
            left: margin,
            top: behavior_top,
            right: w - margin,
            bottom: behavior_top + section_h,
        };
        ui::draw_text(
            mem,
            "行为",
            snapshot.small,
            snapshot.theme.muted,
            &behavior_rect,
            ui::SINGLE_LINE,
        );

        let box_size = s(18);
        let check_top = restore_rect.top
            + ((restore_rect.bottom - restore_rect.top) - box_size) / 2;
        let check_rect = RECT {
            left: restore_rect.left,
            top: check_top,
            right: restore_rect.left + box_size,
            bottom: check_top + box_size,
        };
        draw_checkbox(mem, &check_rect, cfg.restore_last, snapshot, s(5));
        let toggle_text = RECT {
            left: check_rect.right + s(10),
            top: restore_rect.top,
            right: restore_rect.right,
            bottom: restore_rect.bottom,
        };
        ui::draw_text(
            mem,
            "重新打开面板时保留上次输入与译文",
            snapshot.body,
            snapshot.theme.text,
            &toggle_text,
            ui::SINGLE_LINE | DT_END_ELLIPSIS,
        );

        let footer_y = h - s(30);
        let has_error = !error.is_empty();
        let footer_text = if has_error {
            error
        } else {
            "修改会自动保存".to_string()
        };
        let footer_rect = RECT {
            left: margin,
            top: footer_y,
            right: w - margin - s(90),
            bottom: h - s(4),
        };
        ui::draw_text(
            mem,
            &footer_text,
            snapshot.small,
            if has_error {
                snapshot.theme.danger
            } else {
                snapshot.theme.muted
            },
            &footer_rect,
            DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        let esc_rect = RECT {
            left: w - margin - s(90),
            top: footer_y,
            right: w - margin,
            bottom: h - s(4),
        };
        ui::draw_text(
            mem,
            "Esc 关闭",
            snapshot.small,
            snapshot.theme.muted,
            &esc_rect,
            DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
        );

        BitBlt(hdc, 0, 0, w, h, mem, 0, 0, SRCCOPY);
        SelectObject(mem, old);
        DeleteObject(bmp as HGDIOBJ);
        DeleteDC(mem);
        EndPaint(hwnd, &ps);
    }
}

unsafe fn draw_pill(
    hdc: windows_sys::Win32::Graphics::Gdi::HDC,
    rect: &RECT,
    active: bool,
    snapshot: UiSnapshot,
    radius: i32,
    text: &str,
    color: windows_sys::Win32::Foundation::COLORREF,
) {
    let pen = if active {
        CreatePen(PS_SOLID, 1, snapshot.theme.accent)
    } else {
        snapshot.pen_border
    };
    let old_pen = SelectObject(hdc, pen as HGDIOBJ);
    let old_brush = SelectObject(hdc, snapshot.brush_edit as HGDIOBJ);
    RoundRect(hdc, rect.left, rect.top, rect.right, rect.bottom, radius, radius);
    SelectObject(hdc, old_brush);
    SelectObject(hdc, old_pen);
    if active {
        DeleteObject(pen as HGDIOBJ);
    }
    let mut inner = *rect;
    inner.left += scale(8, snapshot.dpi);
    inner.right -= scale(8, snapshot.dpi);
    ui::draw_text(
        hdc,
        text,
        snapshot.small,
        color,
        &inner,
        ui::SINGLE_LINE | DT_CENTER | DT_END_ELLIPSIS,
    );
}

unsafe fn draw_checkbox(
    hdc: windows_sys::Win32::Graphics::Gdi::HDC,
    rect: &RECT,
    checked: bool,
    snapshot: UiSnapshot,
    radius: i32,
) {
    if checked {
        let old_pen = SelectObject(hdc, GetStockObject(NULL_PEN as i32));
        let old_brush = SelectObject(hdc, snapshot.brush_accent as HGDIOBJ);
        RoundRect(hdc, rect.left, rect.top, rect.right, rect.bottom, radius, radius);
        SelectObject(hdc, old_brush);
        SelectObject(hdc, old_pen);

        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        let pen = CreatePen(PS_SOLID, scale(2, snapshot.dpi).max(1), snapshot.theme.button_text);
        let old = SelectObject(hdc, pen as HGDIOBJ);
        MoveToEx(
            hdc,
            rect.left + width * 22 / 100,
            rect.top + height * 52 / 100,
            null_mut(),
        );
        LineTo(
            hdc,
            rect.left + width * 42 / 100,
            rect.top + height * 72 / 100,
        );
        LineTo(
            hdc,
            rect.left + width * 78 / 100,
            rect.top + height * 30 / 100,
        );
        SelectObject(hdc, old);
        DeleteObject(pen as HGDIOBJ);
    } else {
        let old_pen = SelectObject(hdc, snapshot.pen_border as HGDIOBJ);
        let old_brush = SelectObject(hdc, snapshot.brush_edit as HGDIOBJ);
        RoundRect(hdc, rect.left, rect.top, rect.right, rect.bottom, radius, radius);
        SelectObject(hdc, old_brush);
        SelectObject(hdc, old_pen);
    }
}

// ---------------------------------------------------------------------------
// Window procedure

unsafe extern "system" fn settings_proc(
    hwnd: HWND,
    msg: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    match msg {
        WM_PAINT => {
            paint(hwnd);
            0
        }
        WM_ERASEBKGND => 1,
        WM_SIZE => {
            let w = (lparam & 0xFFFF) as i32;
            let h = ((lparam >> 16) & 0xFFFF) as i32;
            let dpi = win::dpi_of(hwnd);
            win::round_region(hwnd, w, h, scale(20, dpi));
            0
        }
        WM_LBUTTONUP => {
            let x = (lparam & 0xFFFF) as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i32;
            on_click(hwnd, x, y);
            0
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            on_key(hwnd, msg, wparam, lparam);
            0
        }
        WM_SYSCHAR => {
            let capturing = with_app(|a| a.settings.capture.is_some());
            if capturing {
                0
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        WM_ACTIVATE => {
            if (wparam & 0xFFFF) as u32 == WA_INACTIVE {
                let was_capturing = with_app(|a| a.settings.capture.take().is_some());
                if was_capturing {
                    app::resume_hotkeys();
                    InvalidateRect(hwnd, null(), 1);
                }
            }
            0
        }
        WM_NCHITTEST => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let mut pt = POINT { x, y };
            MapWindowPoints(null_mut(), hwnd, &mut pt, 1);
            let close = with_app(|a| a.settings.close_rect);
            if win::point_in_rect(&close, pt.x, pt.y) {
                HTCLIENT as isize
            } else {
                let dpi = win::dpi_of(hwnd);
                if pt.y < scale(46, dpi) {
                    HTCAPTION as isize
                } else {
                    DefWindowProcW(hwnd, msg, wparam, lparam)
                }
            }
        }
        WM_DPICHANGED => {
            let dpi = (wparam & 0xFFFF) as u32;
            app::ensure_dpi(dpi);
            layout(false);
            0
        }
        WM_SETTINGCHANGE => {
            app::refresh_theme();
            0
        }
        WM_CLOSE => {
            app::hide_settings();
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn on_click(hwnd: HWND, x: i32, y: i32) {
    let (close, hotkeys, restore) = with_app(|a| {
        (
            a.settings.close_rect,
            a.settings.hotkey_rects,
            a.settings.restore_rect,
        )
    });
    if win::point_in_rect(&close, x, y) {
        app::hide_settings();
        return;
    }
    for (index, rect) in hotkeys.iter().enumerate() {
        if win::point_in_rect(rect, x, y) {
            app::suspend_hotkeys();
            with_app(|a| {
                a.settings.capture = Some(index);
                a.settings.error.clear();
            });
            SetFocus(hwnd);
            InvalidateRect(hwnd, null(), 1);
            return;
        }
    }
    if win::point_in_rect(&restore, x, y) {
        with_app(|a| {
            a.config.restore_last = !a.config.restore_last;
            a.config.save();
        });
        SetFocus(hwnd);
        InvalidateRect(hwnd, null(), 1);
    }
}

unsafe fn on_key(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) {
    let capture = with_app(|a| a.settings.capture);
    let Some(index) = capture else {
        if wparam == VK_ESCAPE as usize {
            app::hide_settings();
        } else {
            DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        return;
    };

    if wparam == VK_ESCAPE as usize {
        cancel_capture(hwnd);
        return;
    }
    if wparam == VK_DELETE as usize {
        commit(hwnd, index, app::default_hotkey(index));
        return;
    }
    if is_modifier(wparam as u32) {
        return;
    }
    // IME/system virtual keys (VK_PROCESSKEY, VK_PACKET, VK_NONAME, …) are not
    // keys the user pressed; ignore them instead of reporting an error.
    if wparam as u32 >= 0xE0 {
        return;
    }
    if config::key_name(wparam as u32).is_none() {
        with_app(|a| {
            a.settings.error = "不支持该按键，请使用字母、数字或 F1–F24。".to_string();
        });
        InvalidateRect(hwnd, null(), 1);
        return;
    }
    let hotkey = config::Hotkey {
        ctrl: key_down(VK_CONTROL),
        alt: key_down(VK_MENU),
        shift: key_down(VK_SHIFT),
        win: false,
        vk: wparam as u32,
    };
    if !hotkey.ctrl && !hotkey.alt {
        with_app(|a| a.settings.error = "快捷键至少需要 Ctrl 或 Alt。".to_string());
        InvalidateRect(hwnd, null(), 1);
        return;
    }
    if hotkey.alt && wparam as u32 == VK_F4 as u32 {
        with_app(|a| a.settings.error = "Alt+F4 为系统保留组合，请换一个。".to_string());
        InvalidateRect(hwnd, null(), 1);
        return;
    }
    let Some(code) = config::format_hotkey(&hotkey) else {
        return;
    };
    commit(hwnd, index, code);
}

unsafe fn commit(hwnd: HWND, index: usize, code: String) {
    match app::set_hotkey(index, code) {
        Ok(()) => {
            with_app(|a| {
                a.settings.capture = None;
                a.settings.error.clear();
            });
        }
        Err(message) => {
            with_app(|a| a.settings.error = message);
            // `set_hotkey` restored the old bindings; suspend them again so
            // the user can immediately try another combination.
            app::suspend_hotkeys();
        }
    }
    SetFocus(hwnd);
    InvalidateRect(hwnd, null(), 1);
}

unsafe fn cancel_capture(hwnd: HWND) {
    let was_capturing = with_app(|a| a.settings.capture.take().is_some());
    if was_capturing {
        app::resume_hotkeys();
    }
    SetFocus(hwnd);
    InvalidateRect(hwnd, null(), 1);
}

fn is_modifier(vk: u32) -> bool {
    vk == VK_CONTROL as u32
        || vk == VK_MENU as u32
        || vk == VK_SHIFT as u32
        || vk == VK_LWIN as u32
        || vk == VK_RWIN as u32
}

fn key_down(vk: u16) -> bool {
    unsafe { (GetKeyState(vk as i32) as u16 & 0x8000) != 0 }
}
