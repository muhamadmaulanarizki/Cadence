use std::path::PathBuf;
use std::process::Command;

fn find_rc_exe() -> Option<PathBuf> {
    let kits = PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut candidates = Vec::new();
    if let Ok(entries) = std::fs::read_dir(kits) {
        for e in entries.flatten() {
            let p = e.path().join("x64").join("rc.exe");
            if p.is_file() {
                candidates.push(p);
            }
        }
    }
    candidates.sort();
    candidates.pop()
}

fn main() {
    println!("cargo:rerun-if-changed=assets/cadence.ico");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }
    let Some(rc) = find_rc_exe() else { return };
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let rc_file = out_dir.join("cadence.rc");
    let res_file = out_dir.join("cadence.res");
    let ico = std::fs::canonicalize("assets/cadence.ico").unwrap();
    let ico_str = ico.to_string_lossy().trim_start_matches(r"\\?\").replace('\\', "\\\\");
    if std::fs::write(&rc_file, format!("1 ICON \"{ico_str}\"\n")).is_err() {
        return;
    }
    if let Ok(st) = Command::new(rc).args(["/nologo", "/fo"]).arg(&res_file).arg(&rc_file).status() {
        if st.success() && res_file.is_file() {
            println!("cargo:rustc-link-arg-bin=Cadence={}", res_file.display());
            println!("cargo:rustc-link-arg-bin=stabil={}", res_file.display());
        }
    }
}
