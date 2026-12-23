//! Hidden command-line mode (`--translate …`). The binary is a GUI-subsystem
//! app, so it does not own a console; output goes to a redirected handle or to
//! the console this process was launched from.

use std::ptr::null_mut;

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Storage::FileSystem::ReadFile;
use windows_sys::Win32::System::Console::GetStdHandle;

use crate::config::Config;
use crate::trans;
use crate::win;

const STD_INPUT_HANDLE: u32 = -10i32 as u32;
const INVALID_HANDLE: HANDLE = (-1isize) as HANDLE;

const USAGE: &str = "\
译 · TransNative for Windows

用法:
  trans-native-win.exe                     启动图形界面（托盘常驻）
  trans-native-win.exe --translate [文本]  命令行翻译；省略文本时读取标准输入
        可选: --to <语言>        zh-CN | zh-TW | en | ja | ko | fr | de | es | ru | pt | it | auto
              --provider <服务>  google | google-alt | mymemory | auto
              --verbose          在 stderr 输出来源语言、目标语言与耗时
  trans-native-win.exe --help              显示本帮助
  trans-native-win.exe --version           显示版本

示例:
  trans-native-win.exe --translate \"Hello, world!\"
  echo 你好世界 | trans-native-win.exe --translate --to en
";

/// Returns `Some(exit_code)` for a CLI invocation, `None` when the GUI should
/// start instead.
pub fn run(args: &[String]) -> Option<i32> {
    let first = args.first()?.as_str();
    match first {
        "--help" | "-h" | "-?" | "/?" => {
            write_out(USAGE);
            Some(0)
        }
        "--version" | "-V" => {
            write_out(&format!("译 {}\n", env!("CARGO_PKG_VERSION")));
            Some(0)
        }
        "--translate" | "-t" => Some(translate_mode(&args[1..])),
        _ if first.starts_with('-') => {
            write_err(&format!("未知参数：{}\n\n{}", first, USAGE));
            Some(2)
        }
        _ => None,
    }
}

fn translate_mode(rest: &[String]) -> i32 {
    let cfg = Config::load();
    let mut target = cfg.target.clone();
    let mut provider = cfg.provider.clone();
    let mut verbose = false;
    let mut words: Vec<&str> = Vec::new();

    let mut i = 0;
    while i < rest.len() {
        let arg = rest[i].as_str();
        match arg {
            "--to" | "--target" => {
                let Some(value) = rest.get(i + 1) else {
                    write_err("--to 需要一个语言代码\n");
                    return 2;
                };
                if !crate::config::validate_target(value) {
                    write_err(&format!("不支持的语言代码：{}\n", value));
                    return 2;
                }
                target = value.clone();
                i += 2;
            }
            "--provider" => {
                let Some(value) = rest.get(i + 1) else {
                    write_err("--provider 需要一个服务名称\n");
                    return 2;
                };
                if !crate::config::validate_provider(value) {
                    write_err(&format!("不支持的翻译服务：{}\n", value));
                    return 2;
                }
                provider = value.clone();
                i += 2;
            }
            "--verbose" | "-v" => {
                verbose = true;
                i += 1;
            }
            _ => {
                words.push(arg);
                i += 1;
            }
        }
    }

    let mut text = words.join(" ");
    if text.trim().is_empty() {
        text = read_stdin();
    }
    let text = text.trim_start_matches('\u{feff}').trim().to_string();
    if text.is_empty() {
        write_err("没有输入文本\n");
        return 2;
    }

    let start = std::time::Instant::now();
    match trans::translate(&text, &target, &provider) {
        Ok(result) => {
            write_out(&normalize(&result.text));
            write_out("\n");
            if verbose {
                let ms = start.elapsed().as_millis();
                write_err(&format!(
                    "{} → {} · {} · {}ms\n",
                    crate::lang::display_name(&result.detected),
                    crate::lang::display_name(&result.target),
                    result.provider,
                    ms
                ));
            }
            0
        }
        Err(message) => {
            write_err(&format!("翻译失败：{}\n", message));
            1
        }
    }
}

fn normalize(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

fn write_out(text: &str) {
    win::console_write(text, false);
}

fn write_err(text: &str) {
    win::console_write(text, true);
}

fn read_stdin() -> String {
    unsafe {
        let handle = GetStdHandle(STD_INPUT_HANDLE);
        if handle.is_null() || handle == INVALID_HANDLE {
            return String::new();
        }
        let mut bytes = Vec::with_capacity(4096);
        let mut buffer = [0u8; 8192];
        loop {
            let mut read = 0u32;
            let ok = ReadFile(
                handle,
                buffer.as_mut_ptr(),
                buffer.len() as u32,
                &mut read,
                null_mut(),
            );
            if ok == 0 || read == 0 {
                break;
            }
            bytes.extend_from_slice(&buffer[..read as usize]);
            if bytes.len() > 4 * 1024 * 1024 {
                break;
            }
        }
        String::from_utf8_lossy(&bytes).into_owned()
    }
}
