//! Small Win32 helpers shared by the UI and the network worker.

use std::ffi::c_void;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{COLORREF, HANDLE, HWND, RECT};
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::{CreateRoundRectRgn, SetWindowRgn};
use windows_sys::Win32::System::Console::{AttachConsole, GetStdHandle, WriteConsoleW};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
};
use windows_sys::Win32::System::Threading::Sleep;
use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetSystemMetrics, MessageBoxW, MB_ICONINFORMATION, MB_OK, SM_CXSCREEN,
    SM_CXVSCROLL, SM_CYSCREEN,
};

pub const WM_TRAY: u32 = 0x8000 + 1;
pub const WM_CAPTURED: u32 = 0x8000 + 2;
pub const WM_TRANSLATED: u32 = 0x8000 + 3;
pub const WM_SHOW_PANEL: u32 = 0x8000 + 4;

const CF_UNICODETEXT: u32 = 13;
const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
const STD_ERROR_HANDLE: u32 = -12i32 as u32;
const ATTACH_PARENT_PROCESS: u32 = u32::MAX;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn color(r: u8, g: u8, b: u8) -> COLORREF {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

pub fn scale(v: i32, dpi: u32) -> i32 {
    (v * dpi as i32 + 48) / 96
}

pub fn scrollbar_width(dpi: u32) -> i32 {
    let width = unsafe { GetSystemMetricsForDpi(SM_CXVSCROLL, dpi) };
    if width > 0 {
        width
    } else {
        scale(17, dpi)
    }
}

pub fn dpi_of(hwnd: HWND) -> u32 {
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi == 0 {
        96
    } else {
        dpi
    }
}

pub fn point_in_rect(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

pub fn cursor_pos() -> (i32, i32) {
    let mut p = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
    unsafe {
        GetCursorPos(&mut p);
    }
    (p.x, p.y)
}

pub fn screen_size() -> (i32, i32) {
    unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) }
}

pub fn round_region(hwnd: HWND, w: i32, h: i32, radius: i32) {
    unsafe {
        let rgn = CreateRoundRectRgn(0, 0, w + 1, h + 1, radius, radius);
        if !rgn.is_null() {
            SetWindowRgn(hwnd, rgn, 1);
        }
    }
}

pub fn dwm_dark(hwnd: HWND, dark: bool) {
    let value: i32 = if dark { 1 } else { 0 };
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            20, // DWMWA_USE_IMMERSIVE_DARK_MODE
            &value as *const i32 as *const c_void,
            std::mem::size_of::<i32>() as u32,
        );
        let corner: i32 = 2; // DWMWCP_ROUND
        DwmSetWindowAttribute(
            hwnd,
            33, // DWMWA_WINDOW_CORNER_PREFERENCE
            &corner as *const i32 as *const c_void,
            std::mem::size_of::<i32>() as u32,
        );
    }
}

pub(crate) fn open_clipboard_retry() -> bool {
    unsafe {
        for _ in 0..6 {
            if OpenClipboard(null_mut()) != 0 {
                return true;
            }
            Sleep(8);
        }
    }
    false
}

pub fn get_clipboard_text() -> Option<String> {
    unsafe {
        if !open_clipboard_retry() {
            return None;
        }
        let handle = GetClipboardData(CF_UNICODETEXT);
        if handle.is_null() {
            CloseClipboard();
            return None;
        }
        let ptr = GlobalLock(handle);
        if ptr.is_null() {
            CloseClipboard();
            return None;
        }
        let bytes = GlobalSize(handle);
        let units = bytes / 2;
        let slice = std::slice::from_raw_parts(ptr as *const u16, units);
        let len = slice.iter().position(|&c| c == 0).unwrap_or(units);
        let text = String::from_utf16_lossy(&slice[..len]);
        GlobalUnlock(handle);
        CloseClipboard();
        Some(text)
    }
}

pub fn set_clipboard_text(text: &str) -> bool {
    unsafe {
        let mut data: Vec<u16> = text.encode_utf16().collect();
        data.push(0);
        let bytes = data.len() * 2;
        let handle = GlobalAlloc(GMEM_MOVEABLE, bytes);
        if handle.is_null() {
            return false;
        }
        let dst = GlobalLock(handle);
        if dst.is_null() {
            return false;
        }
        std::ptr::copy_nonoverlapping(data.as_ptr() as *const u8, dst as *mut u8, bytes);
        GlobalUnlock(handle);

        if !open_clipboard_retry() {
            return false;
        }
        EmptyClipboard();
        let ok = !SetClipboardData(CF_UNICODETEXT, handle).is_null();
        CloseClipboard();
        ok
    }
}

pub fn log(msg: &str) {
    let Some(dir) = crate::config::data_dir() else {
        return;
    };
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("app.log");
    if let Ok(md) = std::fs::metadata(&path) {
        if md.len() > 256 * 1024 {
            let _ = std::fs::remove_file(&path);
        }
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        use std::io::Write;
        let _ = writeln!(f, "[{}] {}", unix_secs(), msg);
    }
}

fn unix_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn message_box(hwnd: HWND, text: &str, title: &str, icon: u32) {
    unsafe {
        MessageBoxW(
            hwnd,
            wide(text).as_ptr(),
            wide(title).as_ptr(),
            MB_OK | icon,
        );
    }
}

pub fn info_box(hwnd: HWND, text: &str, title: &str) {
    message_box(hwnd, text, title, MB_ICONINFORMATION);
}

// ---------------------------------------------------------------------------
// Console output for the hidden CLI (`--translate`). The binary is linked as a
// GUI app, so stdout can be a redirected file, a console inherited from the
// parent, or nothing at all.

fn console_handle(stderr: bool) -> HANDLE {
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        let id = if stderr { STD_ERROR_HANDLE } else { STD_OUTPUT_HANDLE };
        let h = GetStdHandle(id);
        let invalid = (-1isize) as HANDLE;
        if !h.is_null() && h != invalid {
            return h;
        }
        let name = wide("CONOUT$");
        windows_sys::Win32::Storage::FileSystem::CreateFileW(
            name.as_ptr(),
            0x4000_0000, // GENERIC_WRITE
            0x0000_0003, // FILE_SHARE_READ | FILE_SHARE_WRITE
            null_mut(),
            3, // OPEN_EXISTING
            0,
            null_mut(),
        )
    }
}

pub fn console_write(text: &str, stderr: bool) {
    // Console writes want CRLF; redirected files are happy with it too.
    let text = text.replace('\n', "\r\n");
    unsafe {
        let h = console_handle(stderr);
        if h.is_null() || h == ((-1isize) as HANDLE) {
            return;
        }
        let wide = wide(&text);
        let mut written = 0u32;
        if WriteConsoleW(
            h,
            wide.as_ptr(),
            (wide.len() - 1) as u32,
            &mut written,
            null_mut(),
        ) == 0
        {
            let bytes = text.as_bytes();
            let mut written = 0u32;
            windows_sys::Win32::Storage::FileSystem::WriteFile(
                h,
                bytes.as_ptr(),
                bytes.len() as u32,
                &mut written,
                null_mut(),
            );
        }
    }
}
