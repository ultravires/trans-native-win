use std::path::PathBuf;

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

#[derive(Clone)]
pub struct Config {
    pub target: String,
    pub provider: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            target: "auto".to_string(),
            provider: "auto".to_string(),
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
        cfg
    }

    pub fn save(&self) {
        let Some(path) = config_path() else {
            return;
        };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        // Both values are validated against fixed whitelists above.
        let body = format!(
            "{{\n  \"target\": \"{}\",\n  \"provider\": \"{}\"\n}}\n",
            self.target, self.provider
        );
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, body).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}
