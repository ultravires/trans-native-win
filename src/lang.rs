//! Lightweight, allocation-free language sniffing. Online providers still do
//! their own detection; this only picks a sensible target up front.

const SIMPLIFIED_ONLY: &str = "们这为说国会时来对学开关体发现进还让从没问点样实机经给与于并应该么儿东车书万见觉认识语话买卖听读写爱欢乐吗";
const TRADITIONAL_ONLY: &str = "們這為說國會時來對學開關體發現進還讓從沒問點樣實機經給與於並應該麼兒東車書萬見覺認識語話買賣聽讀寫愛歡樂嗎";

pub fn display_name(code: &str) -> &'static str {
    match code {
        "auto" => "自动",
        "zh-CN" | "zh-Hans" | "zh" => "简体中文",
        "zh-TW" | "zh-Hant" => "繁体中文",
        "en" => "英语",
        "ja" => "日语",
        "ko" => "韩语",
        "fr" => "法语",
        "de" => "德语",
        "es" => "西班牙语",
        "ru" => "俄语",
        "pt" => "葡萄牙语",
        "it" => "意大利语",
        "ar" => "阿拉伯语",
        "th" => "泰语",
        "vi" => "越南语",
        _ => "未知",
    }
}

pub fn normalize_lang(raw: &str) -> Option<&'static str> {
    let lower = raw.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return None;
    }
    if lower.starts_with("zh") || lower == "chinese" {
        if lower.contains("hant")
            || lower.contains("tw")
            || lower.contains("hk")
            || lower.contains("mo")
        {
            return Some("zh-TW");
        }
        return Some("zh-CN");
    }
    if lower.starts_with("en") {
        return Some("en");
    }
    if lower.starts_with("ja") || lower.starts_with("jp") {
        return Some("ja");
    }
    if lower.starts_with("ko") || lower.starts_with("kr") {
        return Some("ko");
    }
    for known in ["fr", "de", "es", "ru", "pt", "it", "ar", "th", "vi"] {
        if lower.starts_with(known) {
            return Some(match known {
                "fr" => "fr",
                "de" => "de",
                "es" => "es",
                "ru" => "ru",
                "pt" => "pt",
                "it" => "it",
                "ar" => "ar",
                "th" => "th",
                "vi" => "vi",
                _ => unreachable!(),
            });
        }
    }
    None
}

pub fn detect(text: &str) -> &'static str {
    let mut cjk = 0u32;
    let mut kana = 0u32;
    let mut hangul = 0u32;
    let mut latin = 0u32;
    let mut cyrillic = 0u32;
    let mut arabic = 0u32;
    let mut thai = 0u32;

    for (i, ch) in text.chars().enumerate() {
        if i >= 800 {
            break;
        }
        let c = ch as u32;
        if (0x3040..=0x30FF).contains(&c) {
            kana += 1;
        } else if (0xAC00..=0xD7AF).contains(&c) {
            hangul += 1;
        } else if (0x4E00..=0x9FFF).contains(&c) || (0x3400..=0x4DBF).contains(&c) {
            cjk += 1;
        } else if ch.is_ascii_alphabetic() || (0xC0..=0x24F).contains(&c) {
            latin += 1;
        } else if (0x0400..=0x04FF).contains(&c) {
            cyrillic += 1;
        } else if (0x0600..=0x06FF).contains(&c) {
            arabic += 1;
        } else if (0x0E00..=0x0E7F).contains(&c) {
            thai += 1;
        }
    }

    if kana > 0 {
        return "ja";
    }
    if hangul > 0 {
        return "ko";
    }
    if cjk > 0 {
        return chinese_variant(text);
    }
    if cyrillic > latin && cyrillic > 0 {
        return "ru";
    }
    if arabic > 2 {
        return "ar";
    }
    if thai > 2 {
        return "th";
    }
    if latin > 0 {
        return "en";
    }
    "en"
}

fn chinese_variant(text: &str) -> &'static str {
    let mut simplified = 0u32;
    let mut traditional = 0u32;
    for ch in text.chars().take(800) {
        if SIMPLIFIED_ONLY.contains(ch) {
            simplified += 1;
        }
        if TRADITIONAL_ONLY.contains(ch) {
            traditional += 1;
        }
    }
    if traditional > simplified {
        "zh-TW"
    } else {
        "zh-CN"
    }
}

/// Returns (detected source, concrete target).
pub fn resolve_target(text: &str, configured: &str) -> (String, String) {
    let source = detect(text);
    let mut target = if configured == "auto" || configured.is_empty() {
        if source.starts_with("zh") {
            "en".to_string()
        } else {
            "zh-CN".to_string()
        }
    } else {
        configured.to_string()
    };
    if target == source {
        target = if target.starts_with("zh") {
            "en".to_string()
        } else {
            "zh-CN".to_string()
        };
    }
    (source.to_string(), target)
}

pub fn target_hint(configured: &str) -> String {
    if configured == "auto" || configured.is_empty() {
        "自动（中英互译）".to_string()
    } else {
        display_name(configured).to_string()
    }
}
