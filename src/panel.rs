//! The input translation panel.

use std::ffi::c_void;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HINSTANCE, HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject,
    DrawTextW, EndPaint, FillRect, GetMonitorInfoW, GetStockObject, InvalidateRect, MapWindowPoints,
    MonitorFromPoint, SelectObject, SetBkColor, SetBkMode, SetTextColor, HGDIOBJ, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, NULL_PEN, PAINTSTRUCT, SRCCOPY, DT_CENTER, DT_END_ELLIPSIS,
    DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER,
};
use windows_sys::Win32::UI::Controls::{
    SetWindowTheme, DRAWITEMSTRUCT, EM_GETSEL, EM_SETSEL, ODS_SELECTED,
};
use windows_sys::Win32::UI::Input::Ime::{
    ImmGetCompositionStringW, ImmGetContext, ImmReleaseContext, GCS_COMPSTR,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, SetFocus, VK_C, VK_CONTROL, VK_ESCAPE, VK_RETURN, VK_SHIFT,
};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetClientRect, GetWindowRect, GetWindowTextLengthW,
    GetWindowTextW, LoadCursorW, MoveWindow, RegisterClassExW, SendMessageW, SetForegroundWindow,
    SetWindowPos, SetWindowTextW, ShowWindow, BS_OWNERDRAW, CS_DROPSHADOW, ES_AUTOVSCROLL,
    EN_CHANGE, ES_MULTILINE, ES_NOHIDESEL, ES_READONLY, ES_WANTRETURN, HTCAPTION, HTCLIENT,
    HWND_TOPMOST, IDC_ARROW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_SHOWNORMAL, WM_CHAR,
    WM_CLOSE, WM_COMMAND, WM_CTLCOLOREDIT, WM_CTLCOLORSTATIC, WM_DESTROY, WM_DPICHANGED,
    WM_DRAWITEM, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONUP, WM_NCHITTEST, WM_PAINT, WM_SETFONT,
    WM_SETTINGCHANGE, WM_SIZE, WM_TIMER, WNDCLASSEXW, WS_CHILD, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP, WS_VISIBLE, WS_VSCROLL,
};

use crate::app::{self, with_app, UiStatus};
use crate::lang;
use crate::ui::{self, UiSnapshot};
use crate::win::{self, scale, wide};

const CLASS: &str = "TransNativeWinPanel";
const EDIT_SRC_ID: usize = 1;
const EDIT_DST_ID: usize = 2;
const BUTTON_ID: usize = 3;
const SUBCLASS_ID: usize = 0x71;
const BN_CLICKED: u32 = 0;

pub struct PanelControls {
    pub src: HWND,
    pub dst: HWND,
    pub button: HWND,
}

pub unsafe fn register(hinst: HINSTANCE) {
    let class = wide(CLASS);
    let mut wc = WNDCLASSEXW::default();
    wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
    wc.style = CS_DROPSHADOW;
    wc.lpfnWndProc = Some(panel_proc);
    wc.hInstance = hinst;
    wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
    wc.lpszClassName = class.as_ptr();
    RegisterClassExW(&wc);
}

pub unsafe fn create(
    owner: HWND,
    hinst: HINSTANCE,
    snapshot: UiSnapshot,
) -> (HWND, PanelControls) {
    let class = wide(CLASS);
    let title = wide("译 · 输入翻译");
    let hwnd = CreateWindowExW(
        WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
        class.as_ptr(),
        title.as_ptr(),
        WS_POPUP,
        0,
        0,
        640,
        540,
        owner,
        null_mut(),
        hinst,
        null(),
    );
    let empty = PanelControls {
        src: null_mut(),
        dst: null_mut(),
        button: null_mut(),
    };
    if hwnd.is_null() {
        return (null_mut(), empty);
    }

    let src = CreateWindowExW(
        0,
        wide("EDIT").as_ptr(),
        null(),
        WS_CHILD
            | WS_VISIBLE
            | (ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN | ES_NOHIDESEL) as u32
            | WS_VSCROLL,
        0,
        0,
        10,
        10,
        hwnd,
        EDIT_SRC_ID as *mut c_void,
        hinst,
        null(),
    );
    let dst = CreateWindowExW(
        0,
        wide("EDIT").as_ptr(),
        null(),
        WS_CHILD
            | WS_VISIBLE
            | (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL | ES_NOHIDESEL) as u32
            | WS_VSCROLL,
        0,
        0,
        10,
        10,
        hwnd,
        EDIT_DST_ID as *mut c_void,
        hinst,
        null(),
    );
    let button = CreateWindowExW(
        0,
        wide("BUTTON").as_ptr(),
        wide("翻译").as_ptr(),
        WS_CHILD | WS_VISIBLE | BS_OWNERDRAW as u32,
        0,
        0,
        10,
        10,
        hwnd,
        BUTTON_ID as *mut c_void,
        hinst,
        null(),
    );

    if !src.is_null() {
        SendMessageW(src, WM_SETFONT, snapshot.body as usize, 1);
        SetWindowSubclass(src, Some(child_subclass), SUBCLASS_ID, 1);
    }
    if !dst.is_null() {
        SendMessageW(dst, WM_SETFONT, snapshot.body as usize, 1);
        SetWindowSubclass(dst, Some(child_subclass), SUBCLASS_ID, 2);
    }
    if !button.is_null() {
        SendMessageW(button, WM_SETFONT, snapshot.bold as usize, 1);
        SetWindowSubclass(button, Some(child_subclass), SUBCLASS_ID, 3);
    }

    apply_theme_to(hwnd, src, dst, snapshot);
    let _ = with_app(|a| {
        a.panel.src = src;
        a.panel.dst = dst;
        a.panel.button = button;
    });
    (
        hwnd,
        PanelControls {
            src,
            dst,
            button,
        },
    )
}

fn apply_theme_to(hwnd: HWND, src: HWND, dst: HWND, snapshot: UiSnapshot) {
    unsafe {
        let theme_name = wide(if snapshot.theme.dark {
            "DarkMode_Explorer"
        } else {
            "Explorer"
        });
        for control in [src, dst] {
            if !control.is_null() {
                SetWindowTheme(control, theme_name.as_ptr(), null());
                InvalidateRect(control, null(), 1);
            }
        }
        win::dwm_dark(hwnd, snapshot.theme.dark);
        InvalidateRect(hwnd, null(), 1);
    }
}

pub fn apply_theme() {
    let snapshot = app::ui_snapshot();
    let (hwnd, src, dst) = with_app(|a| (a.panel_hwnd, a.panel.src, a.panel.dst));
    if hwnd.is_null() {
        return;
    }
    unsafe {
        let theme_name = wide(if snapshot.theme.dark {
            "DarkMode_Explorer"
        } else {
            "Explorer"
        });
        for control in [src, dst] {
            if !control.is_null() {
                SendMessageW(control, WM_SETFONT, snapshot.body as usize, 1);
                SetWindowTheme(control, theme_name.as_ptr(), null());
                InvalidateRect(control, null(), 1);
            }
        }
        let button = with_app(|a| a.panel.button);
        if !button.is_null() {
            SendMessageW(button, WM_SETFONT, snapshot.bold as usize, 1);
            InvalidateRect(button, null(), 1);
        }
        win::dwm_dark(hwnd, snapshot.theme.dark);
        InvalidateRect(hwnd, null(), 1);
    }
}

// ---------------------------------------------------------------------------
// Public state

pub fn show_window() {
    let hwnd = with_app(|a| a.panel_hwnd);
    if hwnd.is_null() {
        return;
    }
    let positioned = with_app(|a| a.panel.positioned);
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
        let src = with_app(|a| a.panel.src);
        SetFocus(src);
        InvalidateRect(hwnd, null(), 1);
    }
}

pub fn set_source(text: &str, select_all: bool) {
    let src = with_app(|a| a.panel.src);
    if src.is_null() {
        return;
    }
    unsafe {
        SetWindowTextW(src, wide(text).as_ptr());
        if select_all {
            SendMessageW(src, EM_SETSEL, 0, -1);
        }
    }
}

pub fn set_result(text: &str) {
    let dst = with_app(|a| a.panel.dst);
    if dst.is_null() {
        return;
    }
    unsafe {
        SetWindowTextW(dst, wide(text).as_ptr());
        SendMessageW(dst, EM_SETSEL, 0, 0);
    }
}

pub fn source_text() -> String {
    let src = with_app(|a| a.panel.src);
    window_text(src)
}

pub fn set_status() {
    let hwnd = with_app(|a| a.panel_hwnd);
    if !hwnd.is_null() {
        unsafe {
            InvalidateRect(hwnd, null(), 1);
        }
    }
}

// ---------------------------------------------------------------------------
// Layout

fn layout(center: bool) {
    let (hwnd, src, dst, button) = with_app(|a| {
        (a.panel_hwnd, a.panel.src, a.panel.dst, a.panel.button)
    });
    if hwnd.is_null() {
        return;
    }
    let snapshot = app::ui_snapshot();
    let s = |v: i32| scale(v, snapshot.dpi);
    let margin = s(18);
    let header = s(50);
    let footer = s(32);
    let src_y = header + s(6);
    let src_h = s(150);
    let toolbar_y = src_y + src_h + s(10);
    let toolbar_h = s(36);
    let btn_w = s(84);
    let btn_h = s(30);
    let result_y = toolbar_y + toolbar_h + s(10);

    let mut width = s(640);
    let mut height = s(540);
    let (cx, cy) = win::cursor_pos();
    let work = work_area(cx, cy);
    width = width
        .min(work.right - work.left - s(24))
        .max(s(380));
    height = height
        .min(work.bottom - work.top - s(40))
        .max(s(360));

    let mut rect = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    unsafe {
        GetWindowRect(hwnd, &mut rect);
    }
    let positioned = with_app(|a| a.panel.positioned);
    let mut x;
    let mut y;
    if center || !positioned {
        x = work.left + (work.right - work.left - width) / 2;
        y = work.top + (work.bottom - work.top - height) / 2;
        with_app(|a| a.panel.positioned = true);
    } else {
        x = rect.left;
        y = rect.top;
    }
    x = x.clamp(work.left + s(8), (work.right - width - s(8)).max(work.left + s(8)));
    y = y.clamp(work.top + s(8), (work.bottom - height - s(8)).max(work.top + s(8)));

    let result_h = (height - result_y - footer).max(s(40));
    unsafe {
        SetWindowPos(hwnd, HWND_TOPMOST, x, y, width, height, SWP_NOACTIVATE);
        if !src.is_null() {
            MoveWindow(src, margin, src_y, width - margin * 2, src_h, 1);
        }
        let btn_x = width - margin - btn_w;
        if !button.is_null() {
            MoveWindow(
                button,
                btn_x,
                toolbar_y + (toolbar_h - btn_h) / 2,
                btn_w,
                btn_h,
                1,
            );
        }
        if !dst.is_null() {
            MoveWindow(
                dst,
                margin,
                result_y,
                width - margin * 2,
                result_h,
                1,
            );
        }
        win::round_region(hwnd, width, height, s(20));
        let close = RECT {
            left: width - margin - s(24),
            top: s(12),
            right: width - margin,
            bottom: s(36),
        };
        with_app(|a| {
            a.panel.close_rect = close;
        });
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
    let (status, detected, target, copied, close_rect, config_target) = with_app(|a| {
        (
            a.panel.status.clone(),
            a.panel.detected.clone(),
            a.panel.target.clone(),
            a.panel.copied_until.is_some(),
            a.panel.close_rect,
            a.config.target.clone(),
        )
    });
    let mut client = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    unsafe {
        GetClientRect(hwnd, &mut client);
    }
    let w = client.right;
    let h = client.bottom;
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

        let margin = s(18);
        let title_rect = RECT {
            left: margin,
            top: 0,
            right: margin + s(22),
            bottom: s(50),
        };
        ui::draw_text(
            mem,
            "译",
            snapshot.bold,
            snapshot.theme.accent,
            &title_rect,
            ui::SINGLE_LINE,
        );
        let subtitle = RECT {
            left: margin + s(24),
            top: 0,
            right: w - margin - s(34),
            bottom: s(50),
        };
        ui::draw_text(
            mem,
            "输入翻译",
            snapshot.small,
            snapshot.theme.muted,
            &subtitle,
            ui::SINGLE_LINE,
        );
        ui::draw_close(mem, &close_rect, snapshot.theme.muted, s(1));

        let src_y = s(56);
        let src_h = s(150);
        let toolbar_y = src_y + src_h + s(10);
        let toolbar_h = s(36);
        let btn_w = s(84);
        let direction = if !detected.is_empty() && !target.is_empty() {
            format!(
                "{} → {}",
                lang::display_name(&detected),
                lang::display_name(&target)
            )
        } else {
            format!("目标：{}", lang::target_hint(&config_target))
        };
        let direction_rect = RECT {
            left: margin,
            top: toolbar_y,
            right: w - margin - btn_w - s(10),
            bottom: toolbar_y + toolbar_h,
        };
        ui::draw_text(
            mem,
            &direction,
            snapshot.small,
            snapshot.theme.muted,
            &direction_rect,
            DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
        );

        let footer_y = h - s(30);
        let status_text = if copied {
            "已复制".to_string()
        } else {
            app::status_long(&status)
        };
        let status_color = if copied {
            snapshot.theme.accent
        } else if matches!(status, UiStatus::Error(_)) {
            snapshot.theme.danger
        } else {
            snapshot.theme.muted
        };
        let (hint, hint_w) = if w >= s(560) {
            ("Enter 翻译 · Shift+Enter 换行 · Esc 关闭", s(300))
        } else {
            ("Enter 翻译 · Esc 关闭", s(170))
        };
        let status_rect = RECT {
            left: margin,
            top: footer_y,
            right: w - margin - hint_w - s(8),
            bottom: h - s(4),
        };
        ui::draw_text(
            mem,
            &status_text,
            snapshot.small,
            status_color,
            &status_rect,
            DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        let hint_rect = RECT {
            left: w - margin - hint_w,
            top: footer_y,
            right: w - margin,
            bottom: h - s(4),
        };
        ui::draw_text(
            mem,
            hint,
            snapshot.small,
            snapshot.theme.muted,
            &hint_rect,
            DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
        );

        BitBlt(hdc, 0, 0, w, h, mem, 0, 0, SRCCOPY);
        SelectObject(mem, old);
        DeleteObject(bmp as HGDIOBJ);
        DeleteDC(mem);
        EndPaint(hwnd, &ps);
    }
}

fn draw_button(hdc: windows_sys::Win32::Graphics::Gdi::HDC, rect: &RECT, pressed: bool) {
    let snapshot = app::ui_snapshot();
    unsafe {
        FillRect(hdc, rect, snapshot.brush_bg);
        let brush = if pressed {
            snapshot.brush_accent_hover
        } else {
            snapshot.brush_accent
        };
        let old_brush = SelectObject(hdc, brush as HGDIOBJ);
        let old_pen = SelectObject(hdc, GetStockObject(NULL_PEN as i32));
        let radius = 8;
        windows_sys::Win32::Graphics::Gdi::RoundRect(
            hdc,
            rect.left,
            rect.top,
            rect.right,
            rect.bottom,
            radius,
            radius,
        );
        SelectObject(hdc, old_pen);
        SelectObject(hdc, old_brush);
        let old_font = SelectObject(hdc, snapshot.bold as HGDIOBJ);
        SetBkMode(hdc, 1);
        SetTextColor(hdc, snapshot.theme.button_text);
        let mut r = *rect;
        let text = wide("翻译");
        DrawTextW(
            hdc,
            text.as_ptr(),
            -1,
            &mut r,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        SelectObject(hdc, old_font);
    }
}

// ---------------------------------------------------------------------------
// Window procedure

unsafe extern "system" fn panel_proc(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> isize {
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
        WM_COMMAND => {
            let id = wparam & 0xFFFF;
            let code = ((wparam >> 16) & 0xFFFF) as u32;
            if id == BUTTON_ID && code == BN_CLICKED {
                app::panel_translate_now();
                return 0;
            }
            if id == EDIT_SRC_ID && code == EN_CHANGE {
                app::panel_source_changed();
            }
            0
        }
        WM_TIMER => {
            if wparam == app::TIMER_PANEL_COPY {
                app::panel_timer_copy();
            }
            0
        }
        WM_DRAWITEM => {
            let item = &*(lparam as *const DRAWITEMSTRUCT);
            if item.CtlID == BUTTON_ID as u32 {
                draw_button(item.hDC, &item.rcItem, item.itemState & ODS_SELECTED != 0);
                return 1;
            }
            0
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC => {
            let hdc = wparam as *mut c_void;
            let child = lparam as HWND;
            let (src, dst, snapshot) = with_app(|a| {
                (a.panel.src, a.panel.dst, a.ui.snapshot())
            });
            if hdc.is_null() {
                return 0;
            }
            if child == src {
                SetBkMode(hdc, 1);
                SetBkColor(hdc, snapshot.theme.edit_bg);
                SetTextColor(hdc, snapshot.theme.text);
                snapshot.brush_edit as isize
            } else if child == dst {
                SetBkMode(hdc, 1);
                SetBkColor(hdc, snapshot.theme.bg);
                SetTextColor(hdc, snapshot.theme.text);
                snapshot.brush_bg as isize
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        WM_KEYDOWN => {
            if wparam == VK_ESCAPE as usize {
                app::hide_panel();
                0
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        WM_LBUTTONUP => {
            let x = (lparam & 0xFFFF) as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i32;
            let close = with_app(|a| a.panel.close_rect);
            if win::point_in_rect(&close, x, y) {
                app::hide_panel();
            }
            0
        }
        WM_NCHITTEST => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let mut pt = POINT { x, y };
            MapWindowPoints(null_mut(), hwnd, &mut pt, 1);
            let close = with_app(|a| a.panel.close_rect);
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
            app::hide_panel();
            0
        }
        WM_DESTROY => 0,
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe extern "system" fn child_subclass(
    hwnd: HWND,
    msg: u32,
    wparam: usize,
    lparam: isize,
    _id: usize,
    kind: usize,
) -> isize {
    match msg {
        WM_KEYDOWN => {
            if wparam == VK_ESCAPE as usize {
                app::hide_panel();
                return 0;
            }
            if kind == 1 && wparam == VK_RETURN as usize {
                // Enter translates, Shift+Enter inserts a newline. While an
                // IME composition is active, Enter belongs to the IME: let the
                // default handler commit the composition instead.
                if !ime_composing(hwnd) && !shift_down() {
                    with_app(|a| a.suppress_enter = true);
                    app::panel_translate_now();
                    return 0;
                }
                return DefSubclassProc(hwnd, msg, wparam, lparam);
            }
            let ctrl = key_down(VK_CONTROL as i32);
            if kind == 2 && ctrl && wparam == VK_C as usize {
                let selection = SendMessageW(hwnd, EM_GETSEL, 0, 0) as u32;
                let start = selection & 0xFFFF;
                let end = selection >> 16;
                if start == end {
                    let text = window_text(hwnd);
                    if !text.is_empty() && win::set_clipboard_text(&text) {
                        app::panel_copy_flash();
                    }
                    return 0;
                }
            }
            DefSubclassProc(hwnd, msg, wparam, lparam)
        }
        WM_CHAR => {
            if kind == 1 && (wparam == 13 || wparam == 10) {
                let suppress = with_app(|a| {
                    let value = a.suppress_enter;
                    a.suppress_enter = false;
                    value
                });
                if suppress {
                    return 0;
                }
            }
            DefSubclassProc(hwnd, msg, wparam, lparam)
        }
        _ => DefSubclassProc(hwnd, msg, wparam, lparam),
    }
}

fn key_down(vk: i32) -> bool {
    unsafe { (GetKeyState(vk) as u16 & 0x8000) != 0 }
}

fn shift_down() -> bool {
    key_down(VK_SHIFT as i32)
}

/// True while an IME (e.g. a Chinese input method) has an uncommitted
/// composition for this control.
fn ime_composing(hwnd: HWND) -> bool {
    unsafe {
        let himc = ImmGetContext(hwnd);
        if himc.is_null() {
            return false;
        }
        let len = ImmGetCompositionStringW(himc, GCS_COMPSTR, null_mut(), 0);
        ImmReleaseContext(hwnd, himc);
        len > 0
    }
}

fn window_text(hwnd: HWND) -> String {
    if hwnd.is_null() {
        return String::new();
    }
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buffer = vec![0u16; len as usize + 1];
        let copied = GetWindowTextW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32);
        String::from_utf16_lossy(&buffer[..copied.max(0) as usize])
    }
}
