//! Translation providers. All endpoints are keyless and HTTPS-only:
//! * `clients5.google.com` – the Chrome dictionary endpoint (best quality)
//! * `translate.googleapis.com` – the classic gtx endpoint (fallback line)
//! * `api.mymemory.translated.net` – independent fallback

use serde_json::Value;

use crate::http;
use crate::lang;

const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36 Edg/126.0.0.0";
const MAX_INPUT_CHARS: usize = 6000;

#[derive(Debug, Clone)]
pub struct TransOut {
    pub text: String,
    pub detected: String,
    pub target: String,
    pub provider: &'static str,
}

pub fn clamp_text(text: &str) -> String {
    if text.chars().count() <= MAX_INPUT_CHARS {
        return text.to_string();
    }
    text.chars().take(MAX_INPUT_CHARS).collect()
}

pub fn translate(text: &str, configured_target: &str, provider: &str) -> Result<TransOut, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("没有可翻译的文本".to_string());
    }
    let text = clamp_text(text);
    let (source_hint, target) = lang::resolve_target(&text, configured_target);

    let order: &[&str] = match provider {
        "google" => &["google"],
        "google-alt" => &["google-alt"],
        "mymemory" => &["mymemory"],
        _ => &["google", "google-alt", "mymemory"],
    };

    let mut last_error = String::new();
    for name in order {
        let result = match *name {
            "google" => google_clients5(&text, &target),
            "google-alt" => google_gtx(&text, &target),
            "mymemory" => mymemory(&text, &source_hint, &target),
            _ => continue,
        };
        match result {
            Ok((translated, detected_raw)) => {
                if translated.trim().is_empty() {
                    last_error = "翻译结果为空".to_string();
                    continue;
                }
                let detected = lang::normalize_lang(&detected_raw)
                    .unwrap_or_else(|| lang::detect(&text))
                    .to_string();
                return Ok(TransOut {
                    text: translated.trim().to_string(),
                    detected,
                    target,
                    provider: provider_name(name),
                });
            }
            Err(err) => {
                last_error = err;
            }
        }
    }

    if last_error.is_empty() {
        last_error = "没有可用的翻译服务".to_string();
    }
    Err(last_error)
}

fn provider_name(code: &str) -> &'static str {
    match code {
        "google" => "Google",
        "google-alt" => "Google 备用",
        "mymemory" => "MyMemory",
        _ => "翻译服务",
    }
}

fn google_clients5(text: &str, target: &str) -> Result<(String, String), String> {
    let mut out = String::new();
    let mut detected = String::new();
    for (chunk, ends_nl) in chunk_text(text, Limit::Chars(1600)) {
        let q = percent_encode(&chunk);
        let url = format!(
            "https://clients5.google.com/translate_a/t?client=dict-chrome-ex&sl=auto&tl={}&q={}",
            target, q
        );
        let response = http::get(&url, USER_AGENT, 2500, 6500)?;
        if response.status != 200 {
            return Err(format!("Google 请求失败（HTTP {}）", response.status));
        }
        let value: Value = serde_json::from_str(&response.body)
            .map_err(|_| "Google 返回了无法解析的响应".to_string())?;
        let (piece, lang_code) = parse_clients5(&value)?;
        append_piece(&mut out, &piece, ends_nl);
        if detected.is_empty() {
            detected = lang_code;
        }
    }
    Ok((out, detected))
}

fn google_gtx(text: &str, target: &str) -> Result<(String, String), String> {
    let mut out = String::new();
    let mut detected = String::new();
    for (chunk, ends_nl) in chunk_text(text, Limit::Chars(1600)) {
        let q = percent_encode(&chunk);
        let url = format!(
            "https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl={}&dt=t&q={}",
            target, q
        );
        let response = http::get(&url, USER_AGENT, 2500, 6500)?;
        if response.status != 200 {
            return Err(format!("Google 备用线路失败（HTTP {}）", response.status));
        }
        let value: Value = serde_json::from_str(&response.body)
            .map_err(|_| "Google 备用线路返回了无法解析的响应".to_string())?;
        let (piece, lang_code) = parse_gtx(&value)?;
        append_piece(&mut out, &piece, ends_nl);
        if detected.is_empty() {
            detected = lang_code;
        }
    }
    Ok((out, detected))
}

fn mymemory(text: &str, source: &str, target: &str) -> Result<(String, String), String> {
    let source = if source == "auto" { "en" } else { source };
    let mut out = String::new();
    for (chunk, ends_nl) in chunk_text(text, Limit::Bytes(420)) {
        let q = percent_encode(&chunk);
        let pair = percent_encode(&format!("{}|{}", source, target));
        let url = format!(
            "https://api.mymemory.translated.net/get?q={}&langpair={}",
            q, pair
        );
        let response = http::get(&url, USER_AGENT, 2500, 7000)?;
        if response.status != 200 {
            return Err(format!("MyMemory 请求失败（HTTP {}）", response.status));
        }
        let value: Value = serde_json::from_str(&response.body)
            .map_err(|_| "MyMemory 返回了无法解析的响应".to_string())?;
        let status = value
            .get("responseStatus")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let Some(raw) = value
            .get("responseData")
            .and_then(|v| v.get("translatedText"))
            .and_then(|v| v.as_str())
        else {
            return Err("MyMemory 响应缺少翻译结果".to_string());
        };
        if status != 200 || raw.contains("MYMEMORY WARNING") || raw.contains("QUERY LENGTH LIMIT") {
            return Err("MyMemory 暂时不可用".to_string());
        }
        append_piece(&mut out, &decode_entities(raw), ends_nl);
    }
    Ok((out, String::new()))
}

fn append_piece(out: &mut String, piece: &str, ends_nl: bool) {
    let piece = piece.trim_matches('\n');
    if out.is_empty() {
        out.push_str(piece);
    } else {
        let previous_newline = out.ends_with('\n');
        if !previous_newline
            && !out.ends_with(' ')
            && !piece.is_empty()
            && !piece.starts_with(' ')
        {
            out.push(' ');
        }
        out.push_str(piece);
    }
    if ends_nl && !out.ends_with('\n') {
        out.push('\n');
    }
}

fn parse_clients5(value: &Value) -> Result<(String, String), String> {
    let array = value
        .as_array()
        .ok_or_else(|| "Google 响应格式错误".to_string())?;
    let mut text = String::new();
    let mut detected = String::new();
    for item in array {
        match item {
            Value::String(s) => text.push_str(s),
            Value::Array(pair) => {
                if let Some(s) = pair.first().and_then(|v| v.as_str()) {
                    text.push_str(s);
                }
                if detected.is_empty() {
                    if let Some(code) = pair.get(1).and_then(|v| v.as_str()) {
                        detected = code.to_string();
                    }
                }
            }
            _ => {}
        }
    }
    if text.is_empty() {
        return Err("Google 响应中没有译文".to_string());
    }
    Ok((text, detected))
}

fn parse_gtx(value: &Value) -> Result<(String, String), String> {
    let root = value
        .as_array()
        .ok_or_else(|| "Google 备用线路响应格式错误".to_string())?;
    let mut text = String::new();
    if let Some(segments) = root.first().and_then(|v| v.as_array()) {
        for seg in segments {
            if let Some(part) = seg.as_array().and_then(|p| p.first()).and_then(|v| v.as_str()) {
                text.push_str(part);
            }
        }
    }
    if text.is_empty() {
        return Err("Google 备用线路响应中没有译文".to_string());
    }
    let detected = root
        .get(2)
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    Ok((text, detected))
}

fn decode_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(idx) = rest.find('&') {
        out.push_str(&rest[..idx]);
        rest = &rest[idx..];
        let semi = rest.find(';').filter(|s| *s <= 12);
        let Some(semi) = semi else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..semi];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                u32::from_str_radix(&entity[2..], 16).ok().and_then(char::from_u32)
            }
            _ if entity.starts_with('#') => {
                entity[1..].parse::<u32>().ok().and_then(char::from_u32)
            }
            _ => None,
        };
        match decoded {
            Some(ch) => out.push(ch),
            None => out.push_str(&rest[..=semi]),
        }
        rest = &rest[semi + 1..];
    }
    out.push_str(rest);
    out
}

enum Limit {
    Chars(usize),
    Bytes(usize),
}

impl Limit {
    fn size(&self, ch: char) -> usize {
        match self {
            Limit::Chars(_) => 1,
            Limit::Bytes(_) => ch.len_utf8(),
        }
    }
    fn max(&self) -> usize {
        match self {
            Limit::Chars(n) | Limit::Bytes(n) => *n,
        }
    }
}

/// Split at line boundaries where possible, keeping each chunk under the
/// provider's limit. The bool records whether the chunk ended with a newline.
fn chunk_text(text: &str, limit: Limit) -> Vec<(String, bool)> {
    let max = limit.max();
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut cur_size = 0usize;

    let flush = |cur: &mut String, cur_size: &mut usize, out: &mut Vec<(String, bool)>| {
        if !cur.is_empty() {
            let ends_nl = cur.ends_with('\n');
            out.push((std::mem::take(cur), ends_nl));
            *cur_size = 0;
        }
    };

    for line in text.split_inclusive('\n') {
        let line_size: usize = line.chars().map(|c| limit.size(c)).sum();
        if line_size > max {
            flush(&mut cur, &mut cur_size, &mut out);
            let pieces = split_hard(line, &limit);
            let count = pieces.len();
            for (i, piece) in pieces.into_iter().enumerate() {
                if i + 1 == count {
                    cur_size = piece.chars().map(|c| limit.size(c)).sum();
                    cur = piece;
                } else {
                    out.push((piece, false));
                }
            }
            continue;
        }
        if cur_size + line_size > max && !cur.is_empty() {
            flush(&mut cur, &mut cur_size, &mut out);
        }
        cur.push_str(line);
        cur_size += line_size;
    }
    flush(&mut cur, &mut cur_size, &mut out);
    if out.is_empty() {
        out.push((text.to_string(), false));
    }
    out
}

fn split_hard(line: &str, limit: &Limit) -> Vec<String> {
    let chars: Vec<char> = line.chars().collect();
    let max = limit.max();
    let mut out = Vec::new();
    let mut start = 0usize;
    while start < chars.len() {
        let mut size = 0usize;
        let mut end = start;
        while end < chars.len() {
            let next = limit.size(chars[end]);
            if size + next > max && end > start {
                break;
            }
            size += next;
            end += 1;
        }
        if end < chars.len() {
            // Prefer a natural break in the last quarter of the chunk.
            let floor = start + (end - start) * 3 / 4;
            for j in (floor..end).rev() {
                let c = chars[j];
                if c == ' '
                    || c == '\t'
                    || c == '\n'
                    || matches!(c, '，' | '。' | '！' | '？' | '；' | '、' | ',' | '.' | '!' | '?' | ';')
                {
                    end = j + 1;
                    break;
                }
            }
        }
        out.push(chars[start..end].iter().collect());
        start = end;
    }
    out
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 3);
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for &b in input.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0F) as usize] as char);
        }
    }
    out
}
