use std::path::PathBuf;

use serde_json::json;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
};

pub const TARGETS: &[(&str, &str)] = &[
    ("auto", "自动（中英互译）"),
    ("zh-CN", "简体中文"),
    ("zh-TW", "繁体中文"),
    ("en", "English"),
    ("ja", "日本語"),
    ("ko", "한국어"),
    ("fr", "Français"),
    ("de", "Deutsch"),
    ("es", "Español"),
    ("ru", "Русский"),
    ("pt", "Português"),
    ("it", "Italiano"),
];

pub const PROVIDERS: &[(&str, &str)] = &[
    ("auto", "自动选择"),
    ("google", "Google 翻译"),
    ("google-alt", "Google 备用线路"),
    ("mymemory", "MyMemory"),
];

pub const DEFAULT_SELECTION_HOTKEY: &str = "Ctrl+Alt+D";
pub const DEFAULT_PANEL_HOTKEY: &str = "Ctrl+Alt+A";
pub const DEFAULT_CLIPBOARD_HOTKEY: &str = "Ctrl+Alt+S";

/// A parsed global hotkey. `vk` is a Win32 virtual-key code.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Hotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    pub vk: u32,
}

impl Hotkey {
    pub fn modifiers(&self) -> u32 {
        let mut mods = MOD_NOREPEAT;
        if self.ctrl {
            mods |= MOD_CONTROL;
        }
        if self.alt {
            mods |= MOD_ALT;
        }
        if self.shift {
            mods |= MOD_SHIFT;
        }
        if self.win {
            mods |= MOD_WIN;
        }
        mods
    }
}

/// Name of a key the settings window can capture and `RegisterHotKey` accepts.
pub fn key_name(vk: u32) -> Option<String> {
    match vk {
        0x41..=0x5A => Some(((vk as u8) as char).to_string()),
        0x30..=0x39 => Some(((vk as u8) as char).to_string()),
        0x70..=0x87 => Some(format!("F{}", vk - 0x6F)),
        _ => None,
    }
}

fn key_vk(name: &str) -> Option<u32> {
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        let c = c.to_ascii_uppercase();
        if c.is_ascii_uppercase() || c.is_ascii_digit() {
            return Some(c as u32);
        }
    }
    let upper = name.to_ascii_uppercase();
    if let Some(number) = upper.strip_prefix('F') {
        if let Ok(n) = number.parse::<u32>() {
            if (1..=24).contains(&n) {
                return Some(0x70 + n - 1);
            }
        }
    }
    None
}

pub fn parse_hotkey(text: &str) -> Option<Hotkey> {
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut win = false;
    let mut vk = None;
    for part in text.split('+') {
        let part = part.trim();
        if part.is_empty() {
            return None;
        }
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => ctrl = true,
            "alt" => alt = true,
            "shift" => shift = true,
            "win" | "windows" | "super" => win = true,
            _ => {
                if vk.is_some() {
                    return None;
                }
                vk = Some(key_vk(part)?);
            }
        }
    }
    if !(ctrl || alt || win) {
        return None;
    }
    Some(Hotkey {
        ctrl,
        alt,
        shift,
        win,
        vk: vk?,
    })
}

pub fn format_hotkey(hotkey: &Hotkey) -> Option<String> {
    let mut parts = Vec::new();
    if hotkey.ctrl {
        parts.push("Ctrl".to_string());
    }
    if hotkey.alt {
        parts.push("Alt".to_string());
    }
    if hotkey.shift {
        parts.push("Shift".to_string());
    }
    if hotkey.win {
        parts.push("Win".to_string());
    }
    parts.push(key_name(hotkey.vk)?);
    Some(parts.join("+"))
}

/// Parse and rewrite a hotkey in canonical form, e.g. "alt+ctrl+d" ->
/// "Ctrl+Alt+D".
pub fn canonical_hotkey(text: &str) -> Option<String> {
    format_hotkey(&parse_hotkey(text)?)
}

#[derive(Clone)]
pub struct Config {
    pub target: String,
    pub provider: String,
    pub hotkey_selection: String,
    pub hotkey_panel: String,
    pub hotkey_clipboard: String,
    /// Keep the previous input and translation when the panel is reopened.
    pub restore_last: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            target: "auto".to_string(),
            provider: "auto".to_string(),
            hotkey_selection: DEFAULT_SELECTION_HOTKEY.to_string(),
            hotkey_panel: DEFAULT_PANEL_HOTKEY.to_string(),
            hotkey_clipboard: DEFAULT_CLIPBOARD_HOTKEY.to_string(),
            restore_last: true,
        }
    }
}

pub fn data_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join("TransNativeWin"))
}

fn config_path() -> Option<PathBuf> {
    data_dir().map(|d| d.join("config.json"))
}

pub fn validate_target(value: &str) -> bool {
    TARGETS.iter().any(|(code, _)| *code == value)
}

pub fn validate_provider(value: &str) -> bool {
    PROVIDERS.iter().any(|(code, _)| *code == value)
}

impl Config {
    pub fn load() -> Self {
        let Some(path) = config_path() else {
            return Self::default();
        };
        let Ok(bytes) = std::fs::read(path) else {
            return Self::default();
        };
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
            return Self::default();
        };
        let mut cfg = Self::default();
        if let Some(target) = value.get("target").and_then(|v| v.as_str()) {
            if validate_target(target) {
                cfg.target = target.to_string();
            }
        }
        if let Some(provider) = value.get("provider").and_then(|v| v.as_str()) {
            if validate_provider(provider) {
                cfg.provider = provider.to_string();
            }
        }
        let fields = [
            ("hotkey_selection", &mut cfg.hotkey_selection),
            ("hotkey_panel", &mut cfg.hotkey_panel),
            ("hotkey_clipboard", &mut cfg.hotkey_clipboard),
        ];
        for (name, slot) in fields {
            if let Some(text) = value.get(name).and_then(|v| v.as_str()) {
                if let Some(canonical) = canonical_hotkey(text) {
                    *slot = canonical;
                }
            }
        }
        // Duplicate bindings cannot all be registered; fall back rather than
        // silently losing one of the actions.
        if cfg.hotkey_selection == cfg.hotkey_panel
            || cfg.hotkey_selection == cfg.hotkey_clipboard
            || cfg.hotkey_panel == cfg.hotkey_clipboard
        {
            let defaults = Self::default();
            cfg.hotkey_selection = defaults.hotkey_selection;
            cfg.hotkey_panel = defaults.hotkey_panel;
            cfg.hotkey_clipboard = defaults.hotkey_clipboard;
        }
        if let Some(restore) = value.get("restore_last").and_then(|v| v.as_bool()) {
            cfg.restore_last = restore;
        }
        cfg
    }

    pub fn save(&self) {
        let Some(path) = config_path() else {
            return;
        };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let value = json!({
            "target": self.target,
            "provider": self.provider,
            "hotkey_selection": self.hotkey_selection,
            "hotkey_panel": self.hotkey_panel,
            "hotkey_clipboard": self.hotkey_clipboard,
            "restore_last": self.restore_last,
        });
        let mut body = serde_json::to_string_pretty(&value).unwrap_or_default();
        body.push('\n');
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, body).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}
