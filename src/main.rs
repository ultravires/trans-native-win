//! 译 · TransNative for Windows — a tray-resident translation tool built on
//! plain Win32 (windows-sys), GDI and WinHTTP.

#![windows_subsystem = "windows"]

mod app;
mod cli;
mod clipboard;
mod config;
mod http;
mod lang;
mod overlay;
mod panel;
mod settings;
mod trans;
mod ui;
mod win;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(code) = cli::run(&args) {
        std::process::exit(code);
    }
    let code = unsafe { app::run() };
    std::process::exit(code);
}
