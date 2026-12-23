use std::path::{Path, PathBuf};
use std::process::Command;

/// Locate the Microsoft resource compiler. Rust's MSVC toolchain does not
/// expose it on PATH, so probe the Visual Studio / Windows SDK layouts.
fn find_rc() -> Option<PathBuf> {
    if let Ok(out) = Command::new("where").arg("rc.exe").output() {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            if let Some(line) = text.lines().next() {
                let p = PathBuf::from(line.trim());
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }

    let mut candidates = Vec::new();

    if let Ok(pf86) = std::env::var("ProgramFiles(x86)") {
        let kits = Path::new(&pf86).join("Windows Kits/10/bin");
        if let Some(ver) = newest_subdir(&kits) {
            candidates.push(ver.join("x64/rc.exe"));
        }
        let nuget = Path::new(&pf86)
            .join("Microsoft Visual Studio/Shared/NuGetPackages/microsoft.windows.sdk.buildtools");
        if let Some(ver) = newest_subdir(&nuget) {
            if let Some(bin) = newest_subdir(&ver.join("bin")) {
                candidates.push(bin.join("x64/rc.exe"));
            }
        }
    }
    if let Ok(pf) = std::env::var("ProgramFiles") {
        let kits = Path::new(&pf).join("Windows Kits/10/bin");
        if let Some(ver) = newest_subdir(&kits) {
            candidates.push(ver.join("x64/rc.exe"));
        }
    }

    let vswhere = std::env::var("ProgramFiles(x86)")
        .ok()
        .map(|p| Path::new(&p).join("Microsoft Visual Studio/Installer/vswhere.exe"));
    if let Some(vswhere) = vswhere.filter(|p| p.is_file()) {
        if let Ok(out) = Command::new(vswhere)
            .args(["-latest", "-products", "*", "-property", "installationPath"])
            .output()
        {
            let text = String::from_utf8_lossy(&out.stdout);
            for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
                let msvc = Path::new(line).join("VC/Tools/MSVC");
                if let Some(ver) = newest_subdir(&msvc) {
                    candidates.push(ver.join("bin/Hostx64/x64/rc.exe"));
                }
            }
        }
    }

    candidates.into_iter().find(|p| p.is_file())
}

fn newest_subdir(dir: &Path) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    dirs.pop()
}

fn main() {
    println!("cargo:rerun-if-changed=res/app.manifest");
    println!("cargo:rerun-if-changed=res/app.rc");
    println!("cargo:rerun-if-changed=build.rs");

    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let Some(rc) = find_rc() else {
        println!("cargo:warning=rc.exe not found; building without the application manifest");
        return;
    };

    let res = out_dir.join("app.res");
    let status = Command::new(&rc)
        .current_dir(manifest_dir.join("res"))
        .arg("/nologo")
        .arg("/fo")
        .arg(&res)
        .arg("app.rc")
        .status();

    match status {
        Ok(s) if s.success() => {
            println!("cargo:rustc-link-arg={}", res.display());
        }
        _ => {
            println!("cargo:warning=rc.exe failed; building without the application manifest");
        }
    }
}
