//! The floating translation card.

use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::time::Instant;

use windows_sys::Win32::Foundation::{HINSTANCE, HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, EndPaint,
    GetDC, GetMonitorInfoW, InvalidateRect, MapWindowPoints, MonitorFromPoint, ReleaseDC,
    SelectObject, SetBkColor, SetBkMode, SetTextColor, HGDIOBJ, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, PAINTSTRUCT, SRCCOPY, DT_END_ELLIPSIS, DT_NOPREFIX, DT_RIGHT,
    DT_SINGLELINE, DT_VCENTER,
};
use windows_sys::Win32::UI::Controls::{
    SetWindowTheme, ShowScrollBar, EM_GETSEL, EM_LINESCROLL, EM_SETSEL,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, SetFocus, VK_C, VK_ESCAPE};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetClientRect, GetForegroundWindow, GetWindowRect,
    GetWindowTextLengthW, GetWindowTextW, LoadCursorW, MoveWindow, RegisterClassExW, SendMessageW,
    SetForegroundWindow, SetWindowPos, SetWindowTextW, ShowWindow, WindowFromPoint, CS_DROPSHADOW,
    ES_AUTOVSCROLL, ES_MULTILINE, ES_NOHIDESEL, ES_READONLY, HTCAPTION, HTCLIENT, HWND_TOPMOST,
    IDC_ARROW, SB_VERT, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_SHOWNORMAL,
    WA_INACTIVE, WHEEL_DELTA, WM_ACTIVATE, WM_CLOSE, WM_CTLCOLORSTATIC, WM_DESTROY, WM_DPICHANGED,
    WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONUP, WM_MOUSEWHEEL, WM_NCHITTEST, WM_PAINT, WM_SETFONT,
    WM_SETTINGCHANGE, WM_SIZE, WM_TIMER, WNDCLASSEXW, WS_CHILD, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP, WS_VISIBLE, WS_VSCROLL,
};

use crate::app::{self, with_app, OverlayState, UiStatus};
use crate::lang;
use crate::ui::{self, UiSnapshot};
use crate::win::{self, scale, wide};

const CLASS: &str = "TransNativeWinOverlay";
const EDIT_SRC_ID: usize = 1;
const EDIT_DST_ID: usize = 2;
const SUBCLASS_ID: usize = 0x51;

/// Both panes keep the whole text (matching the capture limit) so it can be
/// scrolled through instead of being cut off.
const SRC_MAX_CHARS: usize = 20000;
const DST_MAX_CHARS: usize = 20000;

/// Lines scrolled per mouse-wheel notch.
const WHEEL_LINES: i32 = 3;

pub struct OverlayControls {
    pub src: HWND,
    pub dst: HWND,
}

pub unsafe fn register(hinst: HINSTANCE) {
    let class = wide(CLASS);
    let mut wc = WNDCLASSEXW::default();
    wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
    wc.style = CS_DROPSHADOW;
    wc.lpfnWndProc = Some(overlay_proc);
    wc.hInstance = hinst;
    wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
    wc.lpszClassName = class.as_ptr();
    RegisterClassExW(&wc);
}

pub unsafe fn create(
    owner: HWND,
    hinst: HINSTANCE,
    snapshot: UiSnapshot,
) -> (HWND, OverlayControls) {
    let class = wide(CLASS);
    let title = wide("译");
    let hwnd = CreateWindowExW(
        WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
        class.as_ptr(),
        title.as_ptr(),
        WS_POPUP,
        0,
        0,
        500,
        300,
        owner,
        null_mut(),
        hinst,
        null(),
    );
    let empty = OverlayControls {
        src: null_mut(),
        dst: null_mut(),
    };
    if hwnd.is_null() {
        return (null_mut(), empty);
    }

    let src = create_edit(hwnd, hinst, EDIT_SRC_ID, snapshot, true);
    let dst = create_edit(hwnd, hinst, EDIT_DST_ID, snapshot, false);
    apply_theme_to(hwnd, src, dst, snapshot);
    win::dwm_dark(hwnd, snapshot.theme.dark);
    let _ = with_app(|a| {
        a.overlay.src = src;
        a.overlay.dst = dst;
    });
    (
        hwnd,
        OverlayControls {
            src,
            dst,
        },
    )
}

unsafe fn create_edit(
    parent: HWND,
    hinst: HINSTANCE,
    id: usize,
    snapshot: UiSnapshot,
    muted: bool,
) -> HWND {
    let class = wide("EDIT");
    // Long captures and long translations are taller than the card, so both
    // panes can scroll; `layout` hides the source's bar while it is short.
    let style = WS_CHILD
        | WS_VISIBLE
        | (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL | ES_NOHIDESEL) as u32
        | WS_VSCROLL;
    let edit = CreateWindowExW(
        0,
        class.as_ptr(),
        null(),
        style,
        0,
        0,
        10,
        10,
        parent,
        id as *mut c_void,
        hinst,
        null(),
    );
    if edit.is_null() {
        return edit;
    }
    let font = if muted { snapshot.small } else { snapshot.body };
    SendMessageW(edit, WM_SETFONT, font as usize, 1);
    let theme_name = wide(if snapshot.theme.dark {
        "DarkMode_Explorer"
    } else {
        "Explorer"
    });
    SetWindowTheme(edit, theme_name.as_ptr(), null());
    let _ = SetWindowSubclass(
        edit,
        Some(edit_subclass),
        SUBCLASS_ID,
        if muted { 1 } else { 2 },
    );
    edit
}

fn apply_theme_to(hwnd: HWND, src: HWND, dst: HWND, snapshot: UiSnapshot) {
    unsafe {
        let theme_name = wide(if snapshot.theme.dark {
            "DarkMode_Explorer"
        } else {
            "Explorer"
        });
        if !src.is_null() {
            SendMessageW(src, WM_SETFONT, snapshot.small as usize, 1);
            SetWindowTheme(src, theme_name.as_ptr(), null());
        }
        if !dst.is_null() {
            SendMessageW(dst, WM_SETFONT, snapshot.body as usize, 1);
            SetWindowTheme(dst, theme_name.as_ptr(), null());
        }
        win::dwm_dark(hwnd, snapshot.theme.dark);
        InvalidateRect(hwnd, null(), 1);
        if !src.is_null() {
            InvalidateRect(src, null(), 1);
        }
        if !dst.is_null() {
            InvalidateRect(dst, null(), 1);
        }
    }
}

pub fn apply_theme() {
    let snapshot = app::ui_snapshot();
    let (hwnd, src, dst) = with_app(|a| (a.overlay_hwnd, a.overlay.src, a.overlay.dst));
    if !hwnd.is_null() {
        apply_theme_to(hwnd, src, dst, snapshot);
    }
}

// ---------------------------------------------------------------------------
// Public state transitions

pub fn show(
    source: String,
    translation: String,
    status: UiStatus,
    detected: String,
    target: String,
) {
    let hwnd = app::ensure_overlay();
    if hwnd.is_null() {
        return;
    }
    let (src, dst) = with_app(|a| (a.overlay.src, a.overlay.dst));
    with_app(|a| {
        a.overlay.source = source.clone();
        a.overlay.translation = translation.clone();
        a.overlay.status = status;
        a.overlay.detected = detected;
        a.overlay.target = target;
        a.overlay.visible = true;
        a.overlay.shown_at = Instant::now();
        a.overlay.copied_until = None;
    });

    let source_display = display_text(&source, SRC_MAX_CHARS);
    let translation_display = display_text(&translation, DST_MAX_CHARS);
    unsafe {
        if !src.is_null() {
            SetWindowTextW(src, wide(&source_display).as_ptr());
            SendMessageW(src, EM_SETSEL, 0, 0);
        }
        SetWindowTextW(dst, wide(&translation_display).as_ptr());
    }

    let (cx, cy) = win::cursor_pos();
    layout(Some((cx, cy)));
    // Moving to another monitor can change the DPI and fonts.
    let dpi = win::dpi_of(hwnd);
    app::ensure_dpi(dpi);
    layout(Some((cx, cy)));

    unsafe {
        ShowWindow(hwnd, SW_SHOWNORMAL);
        SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
        );
        let _ = SetForegroundWindow(hwnd);
        SetFocus(dst);
        SendMessageW(dst, EM_SETSEL, 0, 0);
        InvalidateRect(hwnd, null(), 1);
    }
}

pub fn update(translation: String, status: UiStatus, detected: String, target: String) {
    let (hwnd, dst) = with_app(|a| (a.overlay_hwnd, a.overlay.dst));
    if hwnd.is_null() || !with_app(|a| a.overlay.visible) {
        return;
    }
    with_app(|a| {
        a.overlay.translation = translation.clone();
        a.overlay.status = status;
        if !detected.is_empty() {
            a.overlay.detected = detected;
        }
        if !target.is_empty() {
            a.overlay.target = target;
        }
    });
    let display = display_text(&translation, DST_MAX_CHARS);
    unsafe {
        SetWindowTextW(dst, wide(&display).as_ptr());
    }
    layout(None);
    unsafe {
        SetFocus(dst);
        SendMessageW(dst, EM_SETSEL, 0, 0);
        InvalidateRect(hwnd, null(), 1);
    }
}

pub fn set_status() {
    let hwnd = with_app(|a| a.overlay_hwnd);
    if !hwnd.is_null() {
        unsafe {
            InvalidateRect(hwnd, null(), 1);
        }
    }
}

pub fn show_error(message: &str) {
    show(
        String::new(),
        message.to_string(),
        UiStatus::Error(message.to_string()),
        String::new(),
        String::new(),
    );
}

// ---------------------------------------------------------------------------
// Layout

fn layout(anchor: Option<(i32, i32)>) {
    let (hwnd, src, dst, source, translation) = with_app(|a| {
        (
            a.overlay_hwnd,
            a.overlay.src,
            a.overlay.dst,
            a.overlay.source.clone(),
            a.overlay.translation.clone(),
        )
    });
    if hwnd.is_null() {
        return;
    }
    let snapshot = app::ui_snapshot();
    let s = |v: i32| scale(v, snapshot.dpi);
    let margin = s(18);
    let header = s(44);
    let footer = s(30);

    let src_display = display_text(&source, SRC_MAX_CHARS);
    let dst_display = display_text(&translation, DST_MAX_CHARS);

    // The anchor picks the monitor, and the monitor's work area bounds how
    // tall the card may be, so resolve both before measuring the text.
    let (cx, cy) = match anchor {
        Some(p) => p,
        None => {
            let mut rect = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            unsafe {
                GetWindowRect(hwnd, &mut rect);
            }
            if rect.right > rect.left {
                (rect.left + (rect.right - rect.left) / 2, rect.top)
            } else {
                win::cursor_pos()
            }
        }
    };
    let work = work_area(cx, cy);
    let width = s(500).min(work.right - work.left - s(16)).max(s(220));
    let content_w = (width - margin * 2).max(s(80));
    let max_h = work.bottom - work.top - s(40);

    // Measure at the widths the edit controls actually wrap at: the
    // translation always keeps its scroll bar, the source only shows one
    // when its text is taller than the preview.
    let sbw = win::scrollbar_width(snapshot.dpi);
    let text_w = |bar: bool| (content_w - s(4) - if bar { sbw } else { 0 }).max(s(40));
    let hdc = unsafe { GetDC(hwnd) };
    let src_full = ui::measure_height(hdc, &src_display, snapshot.small, text_w(false));
    let dst_full = ui::measure_height(hdc, &dst_display, snapshot.body, text_w(true));
    unsafe {
        ReleaseDC(hwnd, hdc);
    }

    let gap = s(11);
    let base = header + s(4) + s(10) + footer;
    // Whole lines only: a fractional box height leaves a clipped half line
    // peeking out under the preview.
    let src_cap = snapshot.small_h * 6;
    let dst_min = snapshot.line_h * 2 + s(8);
    let dst_cap = snapshot.line_h * 14;

    let mut src_h = if src_full > 0 { src_full.min(src_cap) } else { 0 };
    let mut dst_h = dst_full.clamp(dst_min, dst_cap);
    let total = |src_h: i32, dst_h: i32| {
        base + if src_h > 0 { src_h + gap } else { 0 } + dst_h
    };
    let mut height = total(src_h, dst_h);

    // Fit the work area: shrink the translation first, then the (already
    // scrolling) source preview, each down to its last line.
    if height > max_h {
        let mut excess = height - max_h;
        let take = excess.min((dst_h - dst_min).max(0));
        dst_h -= take;
        excess -= take;
        if excess > 0 && src_h > 0 {
            let take = excess.min((src_h - snapshot.small_h).max(0));
            src_h -= take;
            excess -= take;
        }
        if excess > 0 {
            dst_h = (dst_h - excess).max(snapshot.line_h);
        }
    }
    // A clipped preview ends on a whole line, so the divider does not cut a
    // character in half.
    if src_h > 0 && src_h < src_full {
        src_h = (src_h / snapshot.small_h).max(1) * snapshot.small_h;
    }
    height = total(src_h, dst_h).min(max_h);

    let mut x = if anchor.is_some() {
        cx + s(14)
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
        rect.left
    };
    let mut y = if anchor.is_some() {
        cy + s(18)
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
        rect.top
    };

    if anchor.is_some() {
        if x + width > work.right - s(8) {
            x = cx - width - s(14);
        }
        if y + height > work.bottom - s(8) {
            y = cy - height - s(18);
        }
    }
    x = x.clamp(work.left + s(8), (work.right - width - s(8)).max(work.left + s(8)));
    y = y.clamp(work.top + s(8), (work.bottom - height - s(8)).max(work.top + s(8)));

    unsafe {
        SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            x,
            y,
            width,
            height,
            SWP_NOACTIVATE,
        );

        let src_y = header + s(2);
        if !src.is_null() {
            MoveWindow(src, margin, src_y, content_w, src_h.max(1), 1);
            // Show the bar only when the preview is clipped, so short
            // captures stay clean and long ones advertise the scrolling.
            let overflowing = src_h > 0 && src_full > src_h;
            ShowScrollBar(src, SB_VERT, overflowing as i32);
        }
        let divider_y = if src_h > 0 { src_y + src_h + s(5) } else { src_y + s(6) };
        let dst_y = divider_y + s(9);
        let dst_height = (height - dst_y - footer).max(s(20));
        if !dst.is_null() {
            MoveWindow(dst, margin, dst_y, content_w, dst_height, 1);
        }
        win::round_region(hwnd, width, height, s(20));
        with_app(|a| {
            let state: &mut OverlayState = &mut a.overlay;
            state.width = width;
            state.height = height;
            state.divider_y = divider_y;
            state.close_rect = RECT {
                left: width - margin - s(24),
                top: s(10),
                right: width - margin,
                bottom: s(34),
            };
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

fn display_text(text: &str, max_chars: usize) -> String {
    if text.is_empty() {
        return String::new();
    }
    // Edit controls break lines only on CRLF, while captures and the
    // translation pipeline hand over bare LF; normalize to CRLF so the
    // paragraphs keep their shape (and match the measurement).
    let cleaned = text
        .replace('\0', "")
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let mut out: String = cleaned.chars().take(max_chars).collect();
    if cleaned.chars().count() > max_chars {
        out.push('…');
    }
    out.replace('\n', "\r\n")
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
    let (width, height, source, status, detected, target, copied, close_rect) = with_app(|a| {
        (
            a.overlay.width,
            a.overlay.height,
            a.overlay.source.clone(),
            a.overlay.status.clone(),
            a.overlay.detected.clone(),
            a.overlay.target.clone(),
            a.overlay.copied_until.is_some(),
            a.overlay.close_rect,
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

        let margin = s(18);
        let header_rect = RECT {
            left: margin,
            top: 0,
            right: w - margin - s(30),
            bottom: s(44),
        };
        ui::draw_text(
            mem,
            "译",
            snapshot.bold,
            snapshot.theme.accent,
            &header_rect,
            ui::SINGLE_LINE,
        );

        let direction = if !detected.is_empty() && !target.is_empty() {
            format!(
                "{} → {}",
                lang::display_name(&detected),
                lang::display_name(&target)
            )
        } else if matches!(status, UiStatus::Error(_)) {
            "划词翻译".to_string()
        } else {
            "翻译".to_string()
        };
        let dir_rect = RECT {
            left: margin + s(24),
            top: 0,
            right: w - margin - s(34),
            bottom: s(44),
        };
        ui::draw_text(
            mem,
            &direction,
            snapshot.small,
            snapshot.theme.muted,
            &dir_rect,
            ui::SINGLE_LINE | DT_END_ELLIPSIS,
        );

        let status_text = app::status_short(&status);
        if !status_text.is_empty() {
            let status_rect = RECT {
                left: w / 2,
                top: 0,
                right: w - margin - s(34),
                bottom: s(44),
            };
            ui::draw_text(
                mem,
                &status_text,
                snapshot.small,
                snapshot.theme.muted,
                &status_rect,
                DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }

        ui::draw_close(mem, &close_rect, snapshot.theme.muted, s(1));

        if !source.is_empty() {
            let divider_y = with_app(|a| a.overlay.divider_y);
            if divider_y > 0 {
                let y = divider_y + s(4);
                let pen = snapshot.pen_divider;
                let old_pen = SelectObject(mem, pen as HGDIOBJ);
                windows_sys::Win32::Graphics::Gdi::MoveToEx(mem, margin, y, null_mut());
                windows_sys::Win32::Graphics::Gdi::LineTo(mem, w - margin, y);
                SelectObject(mem, old_pen);
            }
        }

        let footer_rect = RECT {
            left: margin,
            top: h - s(27),
            right: w - margin,
            bottom: h - s(4),
        };
        ui::draw_text(
            mem,
            if copied {
                "已复制 · Esc 关闭"
            } else {
                "Esc 关闭 · Ctrl+C 复制译文"
            },
            snapshot.small,
            if copied {
                snapshot.theme.accent
            } else {
                snapshot.theme.muted
            },
            &footer_rect,
            ui::LEFT_TOP | DT_SINGLELINE | DT_NOPREFIX,
        );

        BitBlt(hdc, 0, 0, w, h, mem, 0, 0, SRCCOPY);
        SelectObject(mem, old);
        DeleteObject(bmp as HGDIOBJ);
        DeleteDC(mem);
        EndPaint(hwnd, &ps);
    }
}

// ---------------------------------------------------------------------------
// Window procedure

unsafe extern "system" fn overlay_proc(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> isize {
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
        WM_ACTIVATE => {
            if (wparam & 0xFFFF) as u32 == WA_INACTIVE {
                let should_hide = with_app(|a| {
                    a.overlay.visible
                        && a.overlay.shown_at.elapsed() > std::time::Duration::from_millis(320)
                });
                if should_hide && GetForegroundWindow() != hwnd {
                    app::hide_overlay();
                }
            }
            0
        }
        WM_LBUTTONUP => {
            let x = (lparam & 0xFFFF) as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i32;
            let close = with_app(|a| a.overlay.close_rect);
            if win::point_in_rect(&close, x, y) {
                app::hide_overlay();
            }
            0
        }
        WM_MOUSEWHEEL => {
            // Only reachable while the card itself holds the focus; send the
            // wheel to the pane under the pointer.
            let pt = POINT {
                x: (lparam & 0xFFFF) as i16 as i32,
                y: ((lparam >> 16) & 0xFFFF) as i16 as i32,
            };
            let target = WindowFromPoint(pt);
            let (src, dst) = with_app(|a| (a.overlay.src, a.overlay.dst));
            let edit = if target == src || target == dst { target } else { dst };
            if !edit.is_null() {
                SendMessageW(edit, WM_MOUSEWHEEL, wparam, lparam);
            }
            0
        }
        WM_NCHITTEST => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let mut pt = POINT { x, y };
            MapWindowPoints(null_mut(), hwnd, &mut pt, 1);
            let close = with_app(|a| a.overlay.close_rect);
            if win::point_in_rect(&close, pt.x, pt.y) {
                HTCLIENT as isize
            } else {
                let dpi = win::dpi_of(hwnd);
                if pt.y < scale(40, dpi) {
                    HTCAPTION as isize
                } else {
                    DefWindowProcW(hwnd, msg, wparam, lparam)
                }
            }
        }
        WM_KEYDOWN => {
            if wparam == VK_ESCAPE as usize {
                app::hide_overlay();
                0
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        WM_CTLCOLORSTATIC => {
            let hdc = wparam as *mut c_void;
            let child = lparam as HWND;
            let (src, dst, snapshot) = with_app(|a| {
                (a.overlay.src, a.overlay.dst, a.ui.snapshot())
            });
            if hdc.is_null() {
                return 0;
            }
            let is_src = child == src;
            let is_dst = child == dst;
            if is_src || is_dst {
                let bg = if is_src {
                    snapshot.theme.edit_bg
                } else {
                    snapshot.theme.bg
                };
                let fg = if is_src {
                    snapshot.theme.muted
                } else {
                    snapshot.theme.text
                };
                SetBkMode(hdc, 1);
                SetBkColor(hdc, bg);
                SetTextColor(hdc, fg);
                if is_src {
                    snapshot.brush_edit as isize
                } else {
                    snapshot.brush_bg as isize
                }
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        WM_TIMER => {
            if wparam == app::TIMER_OVERLAY_COPY {
                app::overlay_timer_copy();
            }
            0
        }
        WM_DPICHANGED => {
            let dpi = (wparam & 0xFFFF) as u32;
            app::ensure_dpi(dpi);
            layout(None);
            0
        }
        WM_SETTINGCHANGE => {
            app::refresh_theme();
            0
        }
        WM_CLOSE => {
            app::hide_overlay();
            0
        }
        WM_DESTROY => 0,
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe extern "system" fn edit_subclass(
    hwnd: HWND,
    msg: u32,
    wparam: usize,
    lparam: isize,
    _id: usize,
    _data: usize,
) -> isize {
    match msg {
        WM_KEYDOWN => {
            if wparam == VK_ESCAPE as usize {
                app::hide_overlay();
                return 0;
            }
            if wparam == VK_C as usize && (GetKeyState(0x11) as u16 & 0x8000) != 0 {
                let selection = SendMessageW(hwnd, EM_GETSEL, 0, 0) as u32;
                let start = selection & 0xFFFF;
                let end = selection >> 16;
                if start == end {
                    let text = window_text(hwnd);
                    if !text.is_empty() && win::set_clipboard_text(&text) {
                        app::overlay_copy_flash();
                    }
                    return 0;
                }
            }
            DefSubclassProc(hwnd, msg, wparam, lparam)
        }
        WM_MOUSEWHEEL => {
            // The wheel goes to the focused control, so hover over the other
            // pane would scroll the wrong text; route it to the pane the
            // pointer is over. If the scroll bar is hidden the control does
            // not scroll on its own, so move the text explicitly.
            let pt = POINT {
                x: (lparam & 0xFFFF) as i16 as i32,
                y: ((lparam >> 16) & 0xFFFF) as i16 as i32,
            };
            let target = WindowFromPoint(pt);
            let (src, dst) = with_app(|a| (a.overlay.src, a.overlay.dst));
            if !target.is_null() && target != hwnd && (target == src || target == dst) {
                SendMessageW(target, msg, wparam, lparam);
                return 0;
            }
            let delta = ((wparam >> 16) & 0xFFFF) as i16 as i32;
            let mut lines = (delta as f64 / WHEEL_DELTA as f64).round() as i32;
            if lines == 0 && delta != 0 {
                lines = delta.signum();
            }
            SendMessageW(hwnd, EM_LINESCROLL, 0, (-lines * WHEEL_LINES) as isize);
            0
        }
        _ => DefSubclassProc(hwnd, msg, wparam, lparam),
    }
}

fn window_text(hwnd: HWND) -> String {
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
