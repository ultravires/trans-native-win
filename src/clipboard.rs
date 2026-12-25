//! Read the current selection by simulating Ctrl+C, then put the previous
//! clipboard contents back (all memory-backed formats).
//!
//! The clipboard is snapshotted with plain Win32 calls rather than OLE.
//! OLE's save/restore idiom (`OleGetClipboard` → `OleSetClipboard` →
//! `OleFlushClipboard`) recurses infinitely when the current clipboard was
//! itself put there through OLE: after the copy replaces the clipboard, the
//! restored object proxies the clipboard it was just installed on, and
//! `OleFlushClipboard` keeps asking itself for data until the stack is gone.
//! Copying each format into a private `HGLOBAL` avoids OLE entirely.

use std::ffi::c_void;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{GetLastError, GlobalFree, HWND};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData,
    GetClipboardSequenceNumber, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
};
use windows_sys::Win32::System::Threading::Sleep;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, GetWindowThreadProcessId,
};

use crate::win;

// Formats whose clipboard handle is not an HGLOBAL (GDI handles, owner-drawn
// data). They cannot be cloned by copying memory, so they are skipped; image
// copies normally also carry CF_DIB/CF_DIBV5, which are HGLOBALs.
const CF_BITMAP: u32 = 2;
const CF_METAFILEPICT: u32 = 3;
const CF_PALETTE: u32 = 9;
const CF_ENHMETAFILE: u32 = 14;
const CF_OWNERDISPLAY: u32 = 0x0080;
const CF_DSP_LAST: u32 = 0x008F;

/// Upper bound on how much clipboard data a single capture will clone.
const MAX_SNAPSHOT_BYTES: usize = 64 * 1024 * 1024;

struct SavedFormat {
    format: u32,
    handle: *mut c_void,
}

pub fn capture_selection() -> Result<String, String> {
    unsafe {
        let previous_text = win::get_clipboard_text();
        let saved = snapshot_clipboard();

        let foreground: HWND = GetForegroundWindow();
        let before = GetClipboardSequenceNumber();
        win::log(&format!("capture: fg={} seq={before}", window_desc(foreground)));

        release_modifiers();
        Sleep(30);
        if !send_copy() {
            win::log(&format!("capture: send_copy failed err={}", GetLastError()));
            free_saved(saved);
            return Err("无法发送复制按键".to_string());
        }

        let mut text = String::new();
        let mut copied = false;
        let mut sequence_after = before;

        for _ in 0..70 {
            Sleep(10);
            let sequence = GetClipboardSequenceNumber();
            if sequence != before {
                sequence_after = sequence;
                if GetForegroundWindow() != foreground {
                    break;
                }
                if let Some(value) = read_text_retry() {
                    text = value;
                    copied = true;
                    break;
                }
            }
        }

        let restore = if let Some(saved) = saved {
            let count = saved.len();
            if copied && GetClipboardSequenceNumber() == sequence_after {
                // Only restore when nobody else has written since our copy.
                match restore_clipboard(saved) {
                    Some(failures) => format!("restore={count}/{failures}"),
                    None => "restore=open-failed".to_string(),
                }
            } else {
                free_saved(Some(saved));
                "restore=skipped".to_string()
            }
        } else {
            "restore=skipped".to_string()
        };

        win::log(&format!(
            "capture: copied={copied} fg_changed={} len={} {restore}",
            GetForegroundWindow() != foreground,
            text.chars().count()
        ));

        // A format we skipped or failed to restore can leave the clipboard
        // without text; keep at least the old text.
        if copied {
            if let Some(previous) = previous_text {
                if !previous.is_empty() && !clipboard_matches(&previous) {
                    win::set_clipboard_text(&previous);
                }
            }
        }

        let text = text
            .replace("\r\n", "\n")
            .replace('\r', "\n")
            .trim()
            .to_string();
        if copied && !text.is_empty() {
            let text: String = text.chars().take(20000).collect();
            Ok(text)
        } else {
            Err("未能读取选中文本。请确认已选中文字，或使用 Ctrl+Alt+A 输入翻译。".to_string())
        }
    }
}

/// Clone every memory-backed clipboard format into private HGLOBALs.
/// `None` means the clipboard could not be opened, so there is nothing to
/// restore; `Some(empty)` means the clipboard was empty.
fn snapshot_clipboard() -> Option<Vec<SavedFormat>> {
    unsafe {
        if !win::open_clipboard_retry() {
            return None;
        }
        let mut saved = Vec::new();
        let mut total = 0usize;
        let mut format = EnumClipboardFormats(0);
        while format != 0 {
            if !skip_format(format) {
                if let Some((handle, size)) = copy_format(format) {
                    if total + size <= MAX_SNAPSHOT_BYTES {
                        total += size;
                        saved.push(SavedFormat { format, handle });
                    } else {
                        GlobalFree(handle);
                    }
                }
            }
            format = EnumClipboardFormats(format);
        }
        CloseClipboard();
        Some(saved)
    }
}

fn skip_format(format: u32) -> bool {
    matches!(
        format,
        CF_BITMAP | CF_METAFILEPICT | CF_PALETTE | CF_ENHMETAFILE | CF_OWNERDISPLAY
    ) || (CF_OWNERDISPLAY..=CF_DSP_LAST).contains(&format)
}

unsafe fn copy_format(format: u32) -> Option<(*mut c_void, usize)> {
    let src = GetClipboardData(format);
    if src.is_null() {
        return None;
    }
    let size = GlobalSize(src);
    if size == 0 || size > MAX_SNAPSHOT_BYTES {
        return None;
    }
    let locked = GlobalLock(src);
    if locked.is_null() {
        return None;
    }
    let copy = GlobalAlloc(GMEM_MOVEABLE, size);
    let dst = if copy.is_null() {
        null_mut()
    } else {
        GlobalLock(copy)
    };
    if dst.is_null() {
        GlobalUnlock(src);
        if !copy.is_null() {
            GlobalFree(copy);
        }
        return None;
    }
    std::ptr::copy_nonoverlapping(locked as *const u8, dst as *mut u8, size);
    GlobalUnlock(copy);
    GlobalUnlock(src);
    Some((copy, size))
}

/// Put the saved formats back. `None` means the clipboard could not be
/// opened; otherwise returns how many formats failed to restore.
fn restore_clipboard(saved: Vec<SavedFormat>) -> Option<usize> {
    unsafe {
        if !win::open_clipboard_retry() {
            free_saved(Some(saved));
            return None;
        }
        EmptyClipboard();
        let mut failures = 0;
        for SavedFormat { format, handle } in saved {
            if SetClipboardData(format, handle).is_null() {
                failures += 1;
                GlobalFree(handle);
            }
        }
        CloseClipboard();
        Some(failures)
    }
}

fn free_saved(saved: Option<Vec<SavedFormat>>) {
    if let Some(saved) = saved {
        for SavedFormat { handle, .. } in saved {
            unsafe {
                GlobalFree(handle);
            }
        }
    }
}

fn window_desc(hwnd: HWND) -> String {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        let mut class = [0u16; 128];
        let n = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32);
        let class = String::from_utf16_lossy(&class[..n.max(0) as usize]);
        format!("{hwnd:?} pid={pid} class={class:?}")
    }
}

fn clipboard_matches(text: &str) -> bool {
    let expected = normalize(text);
    for _ in 0..3 {
        if let Some(current) = win::get_clipboard_text() {
            if normalize(&current) == expected {
                return true;
            }
        }
        unsafe {
            Sleep(10);
        }
    }
    false
}

fn normalize(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n").trim().to_string()
}

fn read_text_retry() -> Option<String> {
    for _ in 0..6 {
        if let Some(text) = win::get_clipboard_text() {
            if !text.trim().is_empty() {
                return Some(text);
            }
        }
        unsafe {
            Sleep(15);
        }
    }
    None
}

fn key_event(vk: u16, up: bool) -> INPUT {
    let mut input = INPUT::default();
    input.r#type = INPUT_KEYBOARD;
    input.Anonymous.ki = KEYBDINPUT {
        wVk: vk,
        wScan: 0,
        dwFlags: if up { KEYEVENTF_KEYUP } else { 0 },
        time: 0,
        dwExtraInfo: 0,
    };
    input
}

fn release_modifiers() {
    // The hotkey leaves Ctrl and Alt physically down; clear them before
    // synthesizing Ctrl+C so the target sees a plain copy chord.
    let releases = [
        key_event(0x12, true), // VK_MENU
        key_event(0x11, true), // VK_CONTROL
        key_event(0x10, true), // VK_SHIFT
        key_event(0x5B, true), // VK_LWIN
        key_event(0x5C, true), // VK_RWIN
    ];
    unsafe {
        SendInput(
            releases.len() as u32,
            releases.as_ptr(),
            std::mem::size_of::<INPUT>() as i32,
        );
    }
}

fn send_copy() -> bool {
    let presses = [
        key_event(0x11, false), // Ctrl down
        key_event(0x43, false), // C down
        key_event(0x43, true),  // C up
        key_event(0x11, true),  // Ctrl up
    ];
    unsafe {
        SendInput(
            presses.len() as u32,
            presses.as_ptr(),
            std::mem::size_of::<INPUT>() as i32,
        ) == presses.len() as u32
    }
}
