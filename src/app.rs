//! Application state, tray icon, hotkeys and translation orchestration.

use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use windows_sys::Win32::Foundation::{GetLastError, HWND, HINSTANCE, RECT};
use windows_sys::Win32::Graphics::Gdi::InvalidateRect;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegGetValueW, RegOpenKeyExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, RRF_RT_REG_SZ,
};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, SetFocus, UnregisterHotKey,
};
use windows_sys::Win32::UI::Shell::{
    ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, FindWindowW, GetMessageW, HICON, KillTimer, PostMessageW, RegisterClassExW,
    RegisterWindowMessageW, SetForegroundWindow, SetTimer, ShowWindow, TrackPopupMenu,
    TranslateMessage, MF_CHECKED, MF_POPUP, MF_SEPARATOR, MF_STRING, MSG, SW_HIDE, SW_SHOWNORMAL,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_DESTROY, WM_HOTKEY, WM_NULL, WM_SETTINGCHANGE, WNDCLASSEXW,
};

use crate::clipboard;
use crate::config::{self, Config};
use crate::lang;
use crate::overlay;
use crate::panel;
use crate::settings;
use crate::trans;
use crate::ui::{self, Theme, UiRes, UiSnapshot};
use crate::win::{self, wide};

pub const CTL_CLASS: &str = "TransNativeWinCtl";

const HOTKEY_SELECTION: i32 = 1;
const HOTKEY_PANEL: i32 = 2;
const HOTKEY_CLIPBOARD: i32 = 3;

const IDM_SELECTION: usize = 1001;
const IDM_CLIPBOARD: usize = 1002;
const IDM_PANEL: usize = 1003;
const IDM_TARGET_BASE: usize = 1100;
const IDM_PROVIDER_BASE: usize = 1200;
const IDM_AUTOSTART: usize = 1300;
const IDM_OPEN_DIR: usize = 1301;
const IDM_ABOUT: usize = 1302;
const IDM_EXIT: usize = 1303;
const IDM_SETTINGS: usize = 1304;

pub const TIMER_PANEL_COPY: usize = 2;
pub const TIMER_OVERLAY_COPY: usize = 1;

#[derive(Clone)]
pub enum UiStatus {
    Idle,
    Loading,
    Ready { provider: &'static str, ms: u64 },
    Error(String),
}

impl Default for UiStatus {
    fn default() -> Self {
        Self::Idle
    }
}

pub fn status_short(status: &UiStatus) -> String {
    match status {
        UiStatus::Idle => String::new(),
        UiStatus::Loading => "翻译中…".to_string(),
        UiStatus::Ready { provider, ms } => {
            format!("{} · {:.2}s", provider, *ms as f64 / 1000.0)
        }
        UiStatus::Error(_) => "翻译失败".to_string(),
    }
}

pub fn status_long(status: &UiStatus) -> String {
    match status {
        UiStatus::Idle => String::new(),
        UiStatus::Loading => "正在翻译…".to_string(),
        UiStatus::Ready { provider, ms } => {
            format!("{} · {:.2}s", provider, *ms as f64 / 1000.0)
        }
        UiStatus::Error(message) => message.clone(),
    }
}

pub struct OverlayState {
    pub src: HWND,
    pub dst: HWND,
    pub source: String,
    pub translation: String,
    pub status: UiStatus,
    pub detected: String,
    pub target: String,
    pub shown_at: Instant,
    pub visible: bool,
    pub width: i32,
    pub height: i32,
    pub close_rect: RECT,
    pub divider_y: i32,
    pub copied_until: Option<Instant>,
}

impl Default for OverlayState {
    fn default() -> Self {
        Self {
            src: null_mut(),
            dst: null_mut(),
            source: String::new(),
            translation: String::new(),
            status: UiStatus::Idle,
            detected: String::new(),
            target: String::new(),
            shown_at: Instant::now(),
            visible: false,
            width: 0,
            height: 0,
            close_rect: RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            divider_y: 0,
            copied_until: None,
        }
    }
}

pub struct PanelState {
    pub src: HWND,
    pub dst: HWND,
    pub button: HWND,
    pub status: UiStatus,
    pub detected: String,
    pub target: String,
    /// The exact source text the shown translation was produced from. When
    /// the input drifts away from it, the translation is stale and is cleared.
    pub translated_source: String,
    pub visible: bool,
    pub shown_at: Instant,
    pub close_rect: RECT,
    pub copied_until: Option<Instant>,
    pub positioned: bool,
}

impl Default for PanelState {
    fn default() -> Self {
        Self {
            src: null_mut(),
            dst: null_mut(),
            button: null_mut(),
            status: UiStatus::Idle,
            detected: String::new(),
            target: String::new(),
            translated_source: String::new(),
            visible: false,
            shown_at: Instant::now(),
            close_rect: RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            copied_until: None,
            positioned: false,
        }
    }
}

pub struct App {
    pub ctl: HWND,
    pub hinst: HINSTANCE,
    pub overlay_hwnd: HWND,
    pub panel_hwnd: HWND,
    pub overlay: OverlayState,
    pub panel: PanelState,
    pub settings: settings::SettingsState,
    pub ui: UiRes,
    pub retired: Vec<UiRes>,
    pub theme: Theme,
    pub config: Config,
    pub icon: HICON,
    pub tray_added: bool,
    pub taskbar_msg: u32,
    pub next_job: u64,
    pub overlay_job: Option<u64>,
    pub panel_job: Option<u64>,
    pub capture_busy: bool,
    pub hotkeys_ok: [bool; 3],
    pub suppress_enter: bool,
}

unsafe impl Send for App {}

static APP: OnceLock<Mutex<App>> = OnceLock::new();

pub fn init_app(app: App) {
    let _ = APP.set(Mutex::new(app));
}

pub fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> R {
    let lock = APP.get().expect("application state not initialized");
    let mut guard = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    f(&mut guard)
}

/// Like [`with_app`], but returns `None` when the app is still being
/// constructed (window creation delivers a few messages before `init_app`).
pub fn with_app_opt<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    let lock = APP.get()?;
    let mut guard = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    Some(f(&mut guard))
}

pub struct TransOutcome {
    pub id: u64,
    pub result: Result<trans::TransOut, String>,
    pub elapsed_ms: u64,
}

pub struct CaptureOutcome {
    pub id: u64,
    pub result: Result<String, String>,
}

// ---------------------------------------------------------------------------
// Entry point

pub unsafe fn run() -> i32 {
    let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    let _ = OleInitialize(null());

    let hinst = GetModuleHandleW(null());
    register_ctl_class(hinst);
    overlay::register(hinst);
    panel::register(hinst);
    settings::register(hinst);

    let mutex_name = wide("Local\\TransNativeWin.SingleInstance");
    let mutex = CreateMutexW(null(), 0, mutex_name.as_ptr());
    if !mutex.is_null() && GetLastError() == 183 {
        let class = wide(CTL_CLASS);
        let existing = FindWindowW(class.as_ptr(), null());
        if !existing.is_null() {
            PostMessageW(existing, win::WM_SHOW_PANEL, 0, 0);
        }
        return 0;
    }

    let class = wide(CTL_CLASS);
    let title = wide("译");
    let ctl = CreateWindowExW(
        0,
        class.as_ptr(),
        title.as_ptr(),
        0,
        0,
        0,
        0,
        0,
        null_mut(),
        null_mut(),
        hinst,
        null(),
    );
    if ctl.is_null() {
        return 1;
    }

    let theme = Theme::load();
    let ui = UiRes::new(win::dpi_of(ctl), theme);
    let icon = ui::create_icon();
    let taskbar_msg = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());

    init_app(App {
        ctl,
        hinst,
        overlay_hwnd: null_mut(),
        panel_hwnd: null_mut(),
        overlay: OverlayState::default(),
        panel: PanelState::default(),
        settings: settings::SettingsState::default(),
        ui,
        retired: Vec::new(),
        theme,
        config: Config::load(),
        icon,
        tray_added: false,
        taskbar_msg,
        next_job: 1,
        overlay_job: None,
        panel_job: None,
        capture_busy: false,
        hotkeys_ok: [false; 3],
        suppress_enter: false,
    });

    add_tray();
    register_hotkeys(ctl);
    show_panel();

    let mut msg = MSG::default();
    while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }

    remove_tray();
    OleUninitialize();
    msg.wParam as i32
}

unsafe fn register_ctl_class(hinst: HINSTANCE) {
    let class = wide(CTL_CLASS);
    let mut wc = WNDCLASSEXW::default();
    wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
    wc.lpfnWndProc = Some(ctl_proc);
    wc.hInstance = hinst;
    wc.lpszClassName = class.as_ptr();
    RegisterClassExW(&wc);
}

unsafe extern "system" fn ctl_proc(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> isize {
    match msg {
        win::WM_TRAY => {
            on_tray_event(hwnd, lparam as u32);
            0
        }
        win::WM_CAPTURED => {
            let outcome = *Box::from_raw(lparam as *mut CaptureOutcome);
            on_captured(outcome);
            0
        }
        win::WM_TRANSLATED => {
            let outcome = *Box::from_raw(lparam as *mut TransOutcome);
            on_translated(outcome);
            0
        }
        win::WM_SHOW_PANEL => {
            show_panel();
            0
        }
        WM_HOTKEY => {
            match wparam as i32 {
                HOTKEY_SELECTION => start_selection(),
                HOTKEY_PANEL => show_panel(),
                HOTKEY_CLIPBOARD => translate_clipboard(),
                _ => {}
            }
            0
        }
        WM_SETTINGCHANGE => {
            refresh_theme();
            0
        }
        WM_DESTROY => {
            cleanup();
            windows_sys::Win32::UI::WindowsAndMessaging::PostQuitMessage(0);
            0
        }
        _ => {
            let taskbar = with_app_opt(|a| a.taskbar_msg).unwrap_or(0);
            if taskbar != 0 && msg == taskbar {
                with_app(|a| a.tray_added = false);
                add_tray();
                return 0;
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }
}

fn cleanup() {
    remove_tray();
    let (ctl, ids) = with_app(|a| (a.ctl, [HOTKEY_SELECTION, HOTKEY_PANEL, HOTKEY_CLIPBOARD]));
    for id in ids {
        unsafe {
            UnregisterHotKey(ctl, id);
        }
    }
}

// ---------------------------------------------------------------------------
// Tray icon and menu

pub fn add_tray() {
    let (ctl, icon, tip) = with_app(|a| {
        (
            a.ctl,
            a.icon,
            format!("译 · 划词翻译（{}）", a.config.hotkey_selection),
        )
    });
    unsafe {
        let mut nid = NOTIFYICONDATAW::default();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = ctl;
        nid.uID = 1;
        nid.uFlags = NIF_MESSAGE | NIF_TIP | NIF_ICON;
        nid.uCallbackMessage = win::WM_TRAY;
        nid.hIcon = icon;
        let tip: Vec<u16> = tip.encode_utf16().take(127).collect();
        nid.szTip[..tip.len()].copy_from_slice(&tip);
        let ok = Shell_NotifyIconW(NIM_ADD, &nid) != 0;
        if !ok {
            win::log("tray icon registration failed");
        }
        with_app(|a| a.tray_added = ok);
    }
}

fn update_tray_tip() {
    let (ctl, tip, added) = with_app(|a| {
        (
            a.ctl,
            format!("译 · 划词翻译（{}）", a.config.hotkey_selection),
            a.tray_added,
        )
    });
    if !added {
        return;
    }
    unsafe {
        let mut nid = NOTIFYICONDATAW::default();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = ctl;
        nid.uID = 1;
        nid.uFlags = NIF_TIP;
        let tip: Vec<u16> = tip.encode_utf16().take(127).collect();
        nid.szTip[..tip.len()].copy_from_slice(&tip);
        Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

fn remove_tray() {
    let (ctl, added) = with_app(|a| (a.ctl, a.tray_added));
    if !added {
        return;
    }
    unsafe {
        let mut nid = NOTIFYICONDATAW::default();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = ctl;
        nid.uID = 1;
        Shell_NotifyIconW(NIM_DELETE, &nid);
    }
    with_app(|a| a.tray_added = false);
}

fn on_tray_event(ctl: HWND, event: u32) {
    // WM_LBUTTONUP, WM_LBUTTONDBLCLK, WM_RBUTTONUP, WM_CONTEXTMENU
    match event {
        0x0202 | 0x0203 => show_panel(),
        0x0205 | 0x007B => unsafe { show_menu(ctl) },
        _ => {}
    }
}

unsafe fn show_menu(ctl: HWND) {
    let cfg = with_app(|a| a.config.clone());
    let autostart = autostart_enabled();

    let menu = CreatePopupMenu();
    let target_menu = CreatePopupMenu();
    let provider_menu = CreatePopupMenu();

    for (i, (code, name)) in config::TARGETS.iter().enumerate() {
        let flags = MF_STRING | if cfg.target == *code { MF_CHECKED } else { 0 };
        AppendMenuW(target_menu, flags, IDM_TARGET_BASE + i, wide(name).as_ptr());
    }
    for (i, (code, name)) in config::PROVIDERS.iter().enumerate() {
        let flags = MF_STRING | if cfg.provider == *code { MF_CHECKED } else { 0 };
        AppendMenuW(provider_menu, flags, IDM_PROVIDER_BASE + i, wide(name).as_ptr());
    }

    let selection = format!("划词翻译\t{}", cfg.hotkey_selection);
    let clipboard = format!("翻译剪贴板\t{}", cfg.hotkey_clipboard);
    let panel = format!("输入翻译\t{}", cfg.hotkey_panel);
    AppendMenuW(menu, MF_STRING, IDM_SELECTION, wide(&selection).as_ptr());
    AppendMenuW(menu, MF_STRING, IDM_CLIPBOARD, wide(&clipboard).as_ptr());
    AppendMenuW(menu, MF_STRING, IDM_PANEL, wide(&panel).as_ptr());
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(menu, MF_POPUP, target_menu as usize, wide("目标语言").as_ptr());
    AppendMenuW(menu, MF_POPUP, provider_menu as usize, wide("翻译服务").as_ptr());
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(
        menu,
        MF_STRING | if autostart { MF_CHECKED } else { 0 },
        IDM_AUTOSTART,
        wide("开机启动").as_ptr(),
    );
    AppendMenuW(menu, MF_STRING, IDM_SETTINGS, wide("设置…").as_ptr());
    AppendMenuW(menu, MF_STRING, IDM_OPEN_DIR, wide("打开配置目录").as_ptr());
    AppendMenuW(menu, MF_STRING, IDM_ABOUT, wide("关于 / 快捷键").as_ptr());
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(menu, MF_STRING, IDM_EXIT, wide("退出").as_ptr());

    let _ = SetForegroundWindow(ctl);
    let (x, y) = win::cursor_pos();
    let cmd = TrackPopupMenu(
        menu,
        TPM_RETURNCMD | TPM_RIGHTBUTTON,
        x,
        y,
        0,
        ctl,
        null(),
    ) as usize;
    DestroyMenu(menu);
    PostMessageW(ctl, WM_NULL, 0, 0);
    if cmd != 0 {
        handle_menu(cmd);
    }
}

fn handle_menu(cmd: usize) {
    if cmd == IDM_SELECTION {
        start_selection();
    } else if cmd == IDM_CLIPBOARD {
        translate_clipboard();
    } else if cmd == IDM_PANEL {
        show_panel();
    } else if cmd == IDM_SETTINGS {
        settings::show();
    } else if (IDM_TARGET_BASE..IDM_TARGET_BASE + 64).contains(&cmd) {
        let index = cmd - IDM_TARGET_BASE;
        if let Some((code, _)) = config::TARGETS.get(index) {
            with_app(|a| {
                a.config.target = (*code).to_string();
                a.config.save();
            });
            invalidate_windows();
        }
    } else if (IDM_PROVIDER_BASE..IDM_PROVIDER_BASE + 64).contains(&cmd) {
        let index = cmd - IDM_PROVIDER_BASE;
        if let Some((code, _)) = config::PROVIDERS.get(index) {
            with_app(|a| {
                a.config.provider = (*code).to_string();
                a.config.save();
            });
        }
    } else if cmd == IDM_AUTOSTART {
        set_autostart(!autostart_enabled());
    } else if cmd == IDM_OPEN_DIR {
        open_data_dir();
    } else if cmd == IDM_ABOUT {
        about();
    } else if cmd == IDM_EXIT {
        let ctl = with_app(|a| a.ctl);
        unsafe {
            DestroyWindow(ctl);
        }
    }
}

fn invalidate_windows() {
    let (overlay, panel) = with_app(|a| (a.overlay_hwnd, a.panel_hwnd));
    unsafe {
        if !overlay.is_null() {
            InvalidateRect(overlay, null(), 1);
        }
        if !panel.is_null() {
            InvalidateRect(panel, null(), 1);
        }
    }
}

fn about() {
    let (ctl, cfg) = with_app(|a| (a.ctl, a.config.clone()));
    let text = format!(
        "译 · TransNative for Windows 1.0\n\n\
        {}    划词翻译\n\
        {}    输入翻译\n\
        {}    翻译剪贴板\n\n\
        选择文字后按 {} 即可翻译。\n\
        Esc 关闭窗口；在译文中按 Ctrl+C 可复制。\n\n\
        目标语言、翻译服务与快捷键可在托盘图标的右键菜单中切换。\n\
        配置保存在 %APPDATA%\\TransNativeWin\\config.json。",
        cfg.hotkey_selection, cfg.hotkey_panel, cfg.hotkey_clipboard, cfg.hotkey_selection
    );
    win::info_box(ctl, &text, "关于 译");
}

fn open_data_dir() {
    let Some(dir) = config::data_dir() else {
        return;
    };
    let _ = std::fs::create_dir_all(&dir);
    let operation = wide("open");
    let path = wide(&dir.to_string_lossy());
    unsafe {
        ShellExecuteW(
            null_mut(),
            operation.as_ptr(),
            path.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL as i32,
        );
    }
}

// ---------------------------------------------------------------------------
// Auto start

fn run_key() -> Vec<u16> {
    wide("Software\\Microsoft\\Windows\\CurrentVersion\\Run")
}

fn autostart_enabled() -> bool {
    let subkey = run_key();
    let name = wide("TransNativeWin");
    let mut buffer = [0u16; 1024];
    let mut size = (buffer.len() * 2) as u32;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            buffer.as_mut_ptr() as *mut c_void,
            &mut size,
        ) == 0
    }
}

fn set_autostart(enabled: bool) {
    let subkey = run_key();
    let name = wide("TransNativeWin");
    unsafe {
        let mut key: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            KEY_SET_VALUE,
            &mut key,
        ) != 0
        {
            return;
        }
        if enabled {
            if let Ok(exe) = std::env::current_exe() {
                let command = format!("\"{}\"", exe.display());
                let data: Vec<u16> = command.encode_utf16().chain(std::iter::once(0)).collect();
                RegSetValueExW(
                    key,
                    name.as_ptr(),
                    0,
                    REG_SZ,
                    data.as_ptr() as *const u8,
                    (data.len() * 2) as u32,
                );
            }
        } else {
            RegDeleteValueW(key, name.as_ptr());
        }
        RegCloseKey(key);
    }
}

// ---------------------------------------------------------------------------
// Hotkeys

const HOTKEY_IDS: [i32; 3] = [HOTKEY_SELECTION, HOTKEY_PANEL, HOTKEY_CLIPBOARD];

unsafe fn unregister_all(ctl: HWND) {
    for id in HOTKEY_IDS {
        UnregisterHotKey(ctl, id);
    }
}

unsafe fn register_all(ctl: HWND, cfg: &Config) -> [bool; 3] {
    let codes = [
        &cfg.hotkey_selection,
        &cfg.hotkey_panel,
        &cfg.hotkey_clipboard,
    ];
    let mut ok = [false; 3];
    for (i, code) in codes.iter().enumerate() {
        if let Some(hotkey) = config::parse_hotkey(code) {
            ok[i] = RegisterHotKey(ctl, HOTKEY_IDS[i], hotkey.modifiers(), hotkey.vk) != 0;
        }
    }
    ok
}

unsafe fn register_hotkeys(ctl: HWND) {
    let cfg = with_app(|a| a.config.clone());
    unregister_all(ctl);
    let ok = register_all(ctl, &cfg);
    with_app(|app| app.hotkeys_ok = ok);
    if !ok.iter().all(|value| *value) {
        win::log(&format!(
            "hotkey registration: selection={} panel={} clipboard={}",
            ok[0], ok[1], ok[2]
        ));
    }
}

/// Register a new binding for one of the three actions. On failure the
/// previous bindings are restored so the app never loses its hotkeys.
pub fn set_hotkey(index: usize, value: String) -> Result<(), String> {
    if config::parse_hotkey(&value).is_none() {
        return Err("不支持的快捷键组合。".to_string());
    }
    let (ctl, current) = with_app(|a| (a.ctl, a.config.clone()));
    let mut candidate = current.clone();
    match index {
        0 => candidate.hotkey_selection = value,
        1 => candidate.hotkey_panel = value,
        2 => candidate.hotkey_clipboard = value,
        _ => return Err("未知的快捷键。".to_string()),
    }
    if candidate.hotkey_selection == candidate.hotkey_panel
        || candidate.hotkey_selection == candidate.hotkey_clipboard
        || candidate.hotkey_panel == candidate.hotkey_clipboard
    {
        return Err("该快捷键已被其他功能使用。".to_string());
    }

    unsafe {
        unregister_all(ctl);
        let ok = register_all(ctl, &candidate);
        if !ok.iter().all(|value| *value) {
            unregister_all(ctl);
            let restored = register_all(ctl, &current);
            with_app(|a| a.hotkeys_ok = restored);
            return Err("快捷键注册失败，可能已被其他程序占用。".to_string());
        }
    }
    with_app(|a| {
        a.config = candidate;
        a.config.save();
        a.hotkeys_ok = [true; 3];
    });
    update_tray_tip();
    Ok(())
}

/// While the settings window is capturing a key, the app's own hotkeys are
/// unregistered: otherwise Windows would deliver an existing combination as
/// `WM_HOTKEY` instead of letting the settings window see the keystroke.
pub fn suspend_hotkeys() {
    let ctl = with_app(|a| a.ctl);
    unsafe {
        unregister_all(ctl);
    }
}

pub fn resume_hotkeys() {
    let (ctl, cfg) = with_app(|a| (a.ctl, a.config.clone()));
    unsafe {
        unregister_all(ctl);
        let ok = register_all(ctl, &cfg);
        with_app(|a| a.hotkeys_ok = ok);
    }
}

pub fn default_hotkey(index: usize) -> String {
    match index {
        1 => config::DEFAULT_PANEL_HOTKEY,
        2 => config::DEFAULT_CLIPBOARD_HOTKEY,
        _ => config::DEFAULT_SELECTION_HOTKEY,
    }
    .to_string()
}

// ---------------------------------------------------------------------------
// Actions

pub fn start_selection() {
    let busy = with_app(|a| {
        if a.capture_busy {
            true
        } else {
            a.capture_busy = true;
            false
        }
    });
    if busy {
        win::log("selection: ignored, capture still busy");
        return;
    }
    win::log("selection: requested");
    let (ctl, id) = with_app(|a| {
        a.next_job += 1;
        (a.ctl, a.next_job)
    });
    // HWND is not `Send`; cross the thread boundary as an opaque integer.
    let ctl_addr = ctl as usize;
    // A small stack is tempting here, but Windows' clipboard and shell formats
    // are stack-hungry: with 256 KiB the old OLE restore overflowed and killed
    // the process whenever the clipboard held rich content. Use the default.
    let _ = std::thread::Builder::new()
        .name("capture".to_string())
        .spawn(move || {
            let result = clipboard::capture_selection();
            post_boxed(
                ctl_addr as HWND,
                win::WM_CAPTURED,
                CaptureOutcome { id, result },
            );
        });
}

pub fn translate_clipboard() {
    let Some(text) = win::get_clipboard_text().map(|t| t.trim().to_string()) else {
        overlay::show_error("剪贴板中没有文本。");
        return;
    };
    if text.is_empty() {
        overlay::show_error("剪贴板中没有文本。");
        return;
    }
    show_overlay_translation(text);
}

fn show_overlay_translation(text: String) {
    let cfg = with_app(|a| a.config.clone());
    let (detected, target) = lang::resolve_target(&text, &cfg.target);
    overlay::show(
        text.clone(),
        "正在翻译…".to_string(),
        UiStatus::Loading,
        detected,
        target,
    );
    start_overlay_job(text, cfg);
}

fn start_overlay_job(text: String, cfg: Config) {
    let (ctl, id) = with_app(|a| {
        a.next_job += 1;
        let id = a.next_job;
        a.overlay_job = Some(id);
        (a.ctl, id)
    });
    spawn_translation(text, cfg.target, cfg.provider, id, ctl);
    overlay::set_status();
}

fn spawn_translation(
    text: String,
    target: String,
    provider: String,
    id: u64,
    ctl: HWND,
) {
    let text = trans::clamp_text(&text);
    let ctl_addr = ctl as usize;
    // WinHTTP/TLS and JSON parsing are deeper than they look; use the default
    // stack here too rather than the 256 KiB the capture thread used to get.
    let _ = std::thread::Builder::new()
        .name("translate".to_string())
        .spawn(move || {
            let start = Instant::now();
            let result = trans::translate(&text, &target, &provider);
            let outcome = TransOutcome {
                id,
                result,
                elapsed_ms: start.elapsed().as_millis() as u64,
            };
            post_boxed(ctl_addr as HWND, win::WM_TRANSLATED, outcome);
        });
}

fn post_boxed<T>(ctl: HWND, msg: u32, value: T) {
    let ptr = Box::into_raw(Box::new(value));
    let ok = unsafe { PostMessageW(ctl, msg, 0, ptr as isize) };
    if ok == 0 {
        unsafe {
            drop(Box::from_raw(ptr));
        }
    }
}

fn on_captured(outcome: CaptureOutcome) {
    with_app(|a| a.capture_busy = false);
    let _ = outcome.id;
    match outcome.result {
        Ok(text) => {
            let text = text.trim().to_string();
            if text.is_empty() {
                overlay::show_error("未获取到选中文本。\n请先选中文字后重试。");
            } else {
                show_overlay_translation(text);
            }
        }
        Err(message) => overlay::show_error(&message),
    }
}

fn on_translated(outcome: TransOutcome) {
    enum Route {
        Overlay,
        Panel,
        None,
    }
    let route = with_app(|a| {
        if a.overlay_job == Some(outcome.id) {
            Route::Overlay
        } else if a.panel_job == Some(outcome.id) {
            Route::Panel
        } else {
            Route::None
        }
    });

    match route {
        Route::Overlay => {
            let visible = with_app(|a| {
                a.overlay_job = None;
                a.overlay.visible
            });
            if !visible {
                return;
            }
            match outcome.result {
                Ok(translated) => {
                    let status = UiStatus::Ready {
                        provider: translated.provider,
                        ms: outcome.elapsed_ms,
                    };
                    overlay::update(
                        translated.text,
                        status,
                        translated.detected,
                        translated.target,
                    );
                }
                Err(message) => {
                    overlay::update(
                        message.clone(),
                        UiStatus::Error(message),
                        String::new(),
                        String::new(),
                    );
                }
            }
        }
        Route::Panel => {
            let visible = with_app(|a| {
                a.panel_job = None;
                a.panel.visible
            });
            if !visible {
                return;
            }
            match outcome.result {
                Ok(translated) => {
                    let status = UiStatus::Ready {
                        provider: translated.provider,
                        ms: outcome.elapsed_ms,
                    };
                    with_app(|a| {
                        a.panel.status = status;
                        a.panel.detected = translated.detected.clone();
                        a.panel.target = translated.target.clone();
                    });
                    panel::set_result(&translated.text);
                }
                Err(message) => {
                    with_app(|a| {
                        a.panel.status = UiStatus::Error(message.clone());
                        a.panel.detected.clear();
                        a.panel.target.clear();
                    });
                    panel::set_result(&message);
                }
            }
            panel::set_status();
        }
        Route::None => {}
    }
}

// ---------------------------------------------------------------------------
// Panel entry points

pub fn show_panel() {
    let hwnd = ensure_panel();
    if hwnd.is_null() {
        return;
    }
    let visible = with_app(|a| a.panel.visible);
    if visible {
        unsafe {
            let src = with_app(|a| a.panel.src);
            SetForegroundWindow(hwnd);
            SetFocus(src);
        }
        return;
    }

    // Re-opening the panel keeps whatever the user was working on unless the
    // user turned that off in the settings; the clipboard is never pulled in
    // automatically.
    let restore = with_app(|a| a.config.restore_last);
    with_app(|a| {
        a.panel.visible = true;
        a.panel.shown_at = Instant::now();
        a.panel.copied_until = None;
        if !restore {
            a.panel.status = UiStatus::Idle;
            a.panel.detected.clear();
            a.panel.target.clear();
            a.panel.translated_source.clear();
            a.panel_job = None;
        }
    });
    if !restore {
        // Must run outside `with_app`: SetWindowTextW delivers EN_CHANGE
        // synchronously, and that handler takes the same lock.
        panel::set_source("", false);
        panel::set_result("");
    }
    panel::show_window();
    if !restore {
        panel::set_status();
    }
}

pub fn hide_panel() {
    let hwnd = with_app(|a| {
        if !a.panel.visible {
            return null_mut();
        }
        a.panel.visible = false;
        a.panel_job = None;
        a.panel.copied_until = None;
        a.panel_hwnd
    });
    if !hwnd.is_null() {
        unsafe {
            KillTimer(hwnd, TIMER_PANEL_COPY);
            ShowWindow(hwnd, SW_HIDE);
        }
    }
}

pub fn panel_translate_now() {
    let hwnd = with_app(|a| a.panel_hwnd);
    if hwnd.is_null() {
        return;
    }
    start_panel_translation();
}

fn start_panel_translation() {
    let text = panel::source_text();
    let text = text.trim().to_string();
    if text.is_empty() {
        with_app(|a| {
            a.panel.status = UiStatus::Idle;
            a.panel_job = None;
        });
        panel::set_result("");
        panel::set_status();
        return;
    }

    let cfg = with_app(|a| a.config.clone());

    let text = trans::clamp_text(&text);
    let (detected, target) = lang::resolve_target(&text, &cfg.target);
    let submitted = text.clone();
    let (ctl, id) = with_app(|a| {
        a.next_job += 1;
        let id = a.next_job;
        a.panel_job = Some(id);
        a.panel.status = UiStatus::Loading;
        a.panel.detected = detected;
        a.panel.target = target;
        a.panel.translated_source = submitted;
        (a.ctl, id)
    });

    panel::set_result("正在翻译…");
    panel::set_status();
    spawn_translation(text, cfg.target, cfg.provider, id, ctl);
}

/// Called on every `EN_CHANGE` of the input box. Any edit makes the shown
/// translation (and any translation still in flight) stale, so the result is
/// cleared instead of silently describing text the user has deleted.
pub fn panel_source_changed() {
    if APP.get().is_none() {
        return;
    }
    let current = panel::source_text().trim().to_string();
    let stale = with_app(|a| {
        if !a.panel.visible || current == a.panel.translated_source {
            return false;
        }
        a.panel.translated_source.clear();
        a.panel_job = None;
        a.panel.status = UiStatus::Idle;
        a.panel.detected.clear();
        a.panel.target.clear();
        a.panel.copied_until = None;
        true
    });
    if stale {
        panel::set_result("");
        panel::set_status();
    }
}

// ---------------------------------------------------------------------------
// Windows

fn ensure_panel() -> HWND {
    let existing = with_app(|a| a.panel_hwnd);
    if !existing.is_null() {
        return existing;
    }
    let (owner, hinst, snapshot) = with_app(|a| (a.ctl, a.hinst, a.ui.snapshot()));
    let (hwnd, controls) = unsafe { panel::create(owner, hinst, snapshot) };
    if !hwnd.is_null() {
        with_app(|a| {
            a.panel_hwnd = hwnd;
            a.panel.src = controls.src;
            a.panel.dst = controls.dst;
            a.panel.button = controls.button;
        });
    }
    hwnd
}

pub fn ensure_settings() -> HWND {
    let existing = with_app(|a| a.settings.hwnd);
    if !existing.is_null() {
        return existing;
    }
    let (owner, hinst, snapshot) = with_app(|a| (a.ctl, a.hinst, a.ui.snapshot()));
    let hwnd = unsafe { settings::create(owner, hinst, snapshot) };
    if !hwnd.is_null() {
        with_app(|a| a.settings.hwnd = hwnd);
    }
    hwnd
}

pub fn hide_settings() {
    let hwnd = with_app(|a| a.settings.hwnd);
    let was_capturing = with_app(|a| a.settings.capture.is_some());
    with_app(|a| {
        a.settings.capture = None;
        a.settings.error.clear();
    });
    if !hwnd.is_null() {
        unsafe {
            ShowWindow(hwnd, SW_HIDE);
        }
    }
    // Closing the window while it captured a key interrupted the suspension.
    if was_capturing {
        resume_hotkeys();
    }
}

pub fn ensure_overlay() -> HWND {
    let existing = with_app(|a| a.overlay_hwnd);
    if !existing.is_null() {
        return existing;
    }
    let (owner, hinst, snapshot) = with_app(|a| (a.ctl, a.hinst, a.ui.snapshot()));
    let (hwnd, controls) = unsafe { overlay::create(owner, hinst, snapshot) };
    if !hwnd.is_null() {
        with_app(|a| {
            a.overlay_hwnd = hwnd;
            a.overlay.src = controls.src;
            a.overlay.dst = controls.dst;
        });
    }
    hwnd
}

pub fn hide_overlay() {
    let hwnd = with_app(|a| {
        if !a.overlay.visible {
            return null_mut();
        }
        a.overlay.visible = false;
        a.overlay_job = None;
        a.overlay.copied_until = None;
        a.overlay_hwnd
    });
    if !hwnd.is_null() {
        unsafe {
            KillTimer(hwnd, TIMER_OVERLAY_COPY);
            ShowWindow(hwnd, SW_HIDE);
        }
    }
}

// ---------------------------------------------------------------------------
// Theme / DPI refresh

pub fn refresh_theme() {
    if APP.get().is_none() {
        return;
    }
    let new_theme = Theme::load();
    let changed = with_app(|a| {
        if a.theme.dark == new_theme.dark {
            return false;
        }
        let dpi = a.ui.dpi;
        let old = std::mem::replace(&mut a.ui, UiRes::new(dpi, new_theme));
        a.retired.push(old);
        a.theme = new_theme;
        true
    });
    if changed {
        overlay::apply_theme();
        panel::apply_theme();
        settings::apply_theme();
        invalidate_windows();
    }
}

pub fn ensure_dpi(dpi: u32) {
    if APP.get().is_none() {
        return;
    }
    let changed = with_app(|a| {
        if a.ui.dpi == dpi || dpi == 0 {
            return false;
        }
        let theme = a.theme;
        let old = std::mem::replace(&mut a.ui, UiRes::new(dpi, theme));
        a.retired.push(old);
        true
    });
    if changed {
        overlay::apply_theme();
        panel::apply_theme();
        settings::apply_theme();
    }
}

pub fn ui_snapshot() -> UiSnapshot {
    with_app(|a| a.ui.snapshot())
}

// ---------------------------------------------------------------------------
// Helpers used by child-control subclasses

pub fn panel_copy_flash() {
    let hwnd = with_app(|a| {
        a.panel.copied_until = Some(Instant::now() + std::time::Duration::from_millis(1400));
        a.panel_hwnd
    });
    if !hwnd.is_null() {
        unsafe {
            InvalidateRect(hwnd, null(), 1);
            SetTimer(hwnd, TIMER_PANEL_COPY, 1500, None);
        }
    }
}

pub fn overlay_copy_flash() {
    let hwnd = with_app(|a| {
        a.overlay.copied_until = Some(Instant::now() + std::time::Duration::from_millis(1400));
        a.overlay_hwnd
    });
    if !hwnd.is_null() {
        unsafe {
            InvalidateRect(hwnd, null(), 1);
            SetTimer(hwnd, TIMER_OVERLAY_COPY, 1500, None);
        }
    }
}

pub fn panel_timer_copy() {
    let hwnd = with_app(|a| {
        a.panel.copied_until = None;
        a.panel_hwnd
    });
    if !hwnd.is_null() {
        unsafe {
            KillTimer(hwnd, TIMER_PANEL_COPY);
            InvalidateRect(hwnd, null(), 1);
        }
    }
}

pub fn overlay_timer_copy() {
    let hwnd = with_app(|a| {
        a.overlay.copied_until = None;
        a.overlay_hwnd
    });
    if !hwnd.is_null() {
        unsafe {
            KillTimer(hwnd, TIMER_OVERLAY_COPY);
            InvalidateRect(hwnd, null(), 1);
        }
    }
}

