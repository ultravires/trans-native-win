//! Read the current selection by simulating Ctrl+C, then put the previous
//! clipboard contents back (all formats, via OLE).

use std::ffi::c_void;
use std::ptr::null;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber;
use windows_sys::Win32::System::Ole::{
    OleFlushClipboard, OleGetClipboard, OleInitialize, OleSetClipboard, OleUninitialize,
};
use windows_sys::Win32::System::Threading::Sleep;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

use crate::win;

pub fn capture_selection() -> Result<String, String> {
    unsafe {
        let hr = OleInitialize(null());
        let ole_ready = hr >= 0;

        let previous_text = win::get_clipboard_text();
        let mut old: *mut c_void = null_mut();
        let have_old = ole_ready && OleGetClipboard(&mut old) >= 0 && !old.is_null();

        let foreground: HWND = GetForegroundWindow();
        let before = GetClipboardSequenceNumber();

        release_modifiers();
        Sleep(30);
        if !send_copy() {
            if have_old {
                release_com(old);
            }
            if ole_ready {
                OleUninitialize();
            }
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

        if have_old {
            if copied && GetClipboardSequenceNumber() == sequence_after {
                // Only restore when nobody else has written since our copy.
                if OleSetClipboard(old) >= 0 {
                    let _ = OleFlushClipboard();
                }
            }
            release_com(old);
        }
        if ole_ready {
            OleUninitialize();
        }

        // Rich-format restore can come back empty when the previous owner
        // rendered lazily. Keep at least the old text.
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

/// `IDataObject` starts with an `IUnknown` vtable; Release is slot 2.
unsafe fn release_com(ptr: *mut c_void) {
    if ptr.is_null() {
        return;
    }
    let vtable = *(ptr as *const *const usize);
    if vtable.is_null() {
        return;
    }
    let release: unsafe extern "system" fn(*mut c_void) -> u32 =
        std::mem::transmute(*vtable.add(2));
    release(ptr);
}
