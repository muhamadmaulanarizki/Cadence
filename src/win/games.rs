//! Windows game discovery across Steam, Epic, Riot, Xbox, GOG, Uninstall Registry, and running processes.

use crate::game_detect::{
    detect_running_games, extract_exe_name, is_skip_exe, merge_and_rank_games, parse_epic_item,
    parse_steam_acf, parse_steam_library_vdf, pick_main_game_exe, DetectedGame, GameSource,
    RawGameProc,
};
use std::path::{Path, PathBuf};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER,
    HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_SZ,
};

pub fn scan_games() -> Vec<DetectedGame> {
    let mut installed = Vec::new();
    installed.extend(scan_steam());
    installed.extend(scan_epic());
    installed.extend(scan_riot());
    installed.extend(scan_xbox());
    installed.extend(scan_gog());
    installed.extend(scan_uninstall_registry());

    let running = scan_running();
    merge_and_rank_games(installed, running)
}

/// Scan a user-specified folder (e.g. `D:\Games`) for portable or custom-installed games.
pub fn scan_custom_folder(dir: &Path) -> Vec<DetectedGame> {
    if !dir.is_dir() {
        return Vec::new();
    }
    let mut found = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                let display_name = entry.file_name().to_string_lossy().into_owned();
                let exes = collect_exes_limited(&p, 3);
                if let Some(exe_name) = pick_main_game_exe(&exes, &display_name) {
                    found.push(DetectedGame {
                        display_name,
                        exe_name,
                        source: GameSource::Launcher,
                        install_dir: Some(p),
                        is_running: false,
                    });
                }
            }
        }
    }
    let running = scan_running();
    merge_and_rank_games(found, running)
}

fn reg_get_sz(root: HKEY, subkey: &str, value_name: &str) -> Option<String> {
    let sub: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
    let val: Vec<u16> = value_name.encode_utf16().chain(std::iter::once(0)).collect();
    let mut size: u32 = 0;
    let st = unsafe {
        RegGetValueW(
            root,
            PCWSTR(sub.as_ptr()),
            PCWSTR(val.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        )
    };
    if st != ERROR_SUCCESS || size < 2 {
        return None;
    }
    let mut buf = vec![0u16; (size as usize).div_ceil(2)];
    let st = unsafe {
        RegGetValueW(
            root,
            PCWSTR(sub.as_ptr()),
            PCWSTR(val.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut core::ffi::c_void),
            Some(&mut size),
        )
    };
    if st != ERROR_SUCCESS {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let s = String::from_utf16_lossy(&buf[..len]).trim().to_string();
    if s.is_empty() { None } else { Some(s) }
}

fn reg_enum_subkeys(root: HKEY, subkey: &str) -> Vec<String> {
    let sub: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
    let mut hkey = HKEY::default();
    let st = unsafe { RegOpenKeyExW(root, PCWSTR(sub.as_ptr()), 0, KEY_READ, &mut hkey) };
    if st != ERROR_SUCCESS {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut idx = 0u32;
    let mut name_buf = vec![0u16; 260];
    loop {
        let mut len = name_buf.len() as u32;
        let st = unsafe {
            RegEnumKeyExW(
                hkey,
                idx,
                PWSTR(name_buf.as_mut_ptr()),
                &mut len,
                None,
                PWSTR::null(),
                None,
                None,
            )
        };
        if st != ERROR_SUCCESS {
            break;
        }
        out.push(String::from_utf16_lossy(&name_buf[..len as usize]));
        idx += 1;
    }
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    out
}

const SKIP_ASSET_DIRS: &[&str] = &[
    "redist",
    "_commonredist",
    "directx",
    "content",
    "assets",
    "data",
    "movies",
    "videos",
    "audio",
    "sound",
    "sounds",
    "localization",
    "locales",
    "textures",
    "shaders",
    "saved",
    "logs",
    "cache",
    "crashpad",
    "support",
    "dlc",
    "mods",
];

fn collect_exes_limited(root: &Path, max_depth: usize) -> Vec<(PathBuf, u64)> {
    let mut out = Vec::new();
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for entry in rd.flatten() {
            let p = entry.path();
            if let Ok(ft) = entry.file_type() {
                if ft.is_dir() && depth < max_depth {
                    let name_lower = entry.file_name().to_string_lossy().to_ascii_lowercase();
                    if !SKIP_ASSET_DIRS.contains(&name_lower.as_str()) {
                        stack.push((p, depth + 1));
                    }
                } else if ft.is_file()
                    && p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("exe"))
                {
                    let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                    out.push((p, size));
                }
            }
        }
    }
    out
}

fn scan_steam() -> Vec<DetectedGame> {
    let steam_root = reg_get_sz(HKEY_CURRENT_USER, r"Software\Valve\Steam", "SteamPath")
        .or_else(|| reg_get_sz(HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\Valve\Steam", "InstallPath"))
        .or_else(|| reg_get_sz(HKEY_LOCAL_MACHINE, r"SOFTWARE\Valve\Steam", "InstallPath"));
    let Some(root_str) = steam_root else { return Vec::new() };
    let root = PathBuf::from(root_str);

    let vdf_path = root.join("steamapps").join("libraryfolders.vdf");
    let mut libs = std::fs::read_to_string(&vdf_path)
        .map(|t| parse_steam_library_vdf(&t))
        .unwrap_or_default();
    if !libs.contains(&root) {
        libs.push(root);
    }

    let mut games = Vec::new();
    for lib in libs {
        let steamapps = lib.join("steamapps");
        let Ok(rd) = std::fs::read_dir(&steamapps) else { continue };
        for entry in rd.flatten() {
            let fname = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if !(fname.starts_with("appmanifest_") && fname.ends_with(".acf")) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(entry.path()) else { continue };
            let Some((display_name, installdir)) = parse_steam_acf(&text) else { continue };
            let game_dir = steamapps.join("common").join(&installdir);
            if !game_dir.is_dir() {
                continue;
            }
            let exes = collect_exes_limited(&game_dir, 3);
            if let Some(exe_name) = pick_main_game_exe(&exes, &display_name) {
                games.push(DetectedGame {
                    display_name,
                    exe_name,
                    source: GameSource::Steam,
                    install_dir: Some(game_dir),
                    is_running: false,
                });
            }
        }
    }
    games
}

fn scan_epic() -> Vec<DetectedGame> {
    let prog_data = std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".to_string());
    let manifests = PathBuf::from(prog_data)
        .join("Epic")
        .join("EpicGamesLauncher")
        .join("Data")
        .join("Manifests");
    let Ok(rd) = std::fs::read_dir(&manifests) else { return Vec::new() };
    let mut games = Vec::new();
    for entry in rd.flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()) != Some("item") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&p) else { continue };
        if let Some(g) = parse_epic_item(&text) {
            if g.install_dir.as_ref().is_none_or(|d| d.exists()) {
                games.push(g);
            }
        }
    }
    games
}

fn scan_riot() -> Vec<DetectedGame> {
    let mut games = Vec::new();
    let mut install_dirs: Vec<(String, PathBuf)> = Vec::new();

    // 1. Parse RiotClientInstalls.json if available for custom install paths.
    let prog_data = std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".to_string());
    let installs_json = PathBuf::from(&prog_data)
        .join("Riot Games")
        .join("RiotClientInstalls.json");
    if let Ok(text) = std::fs::read_to_string(installs_json) {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(assoc) = val.get("associated_client").and_then(|v| v.as_object()) {
                for (path_str, _) in assoc {
                    let p = PathBuf::from(path_str);
                    if p.is_dir() {
                        let name = p
                            .parent()
                            .and_then(|par| par.file_name())
                            .or_else(|| p.file_name())
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| "Riot Game".into());
                        install_dirs.push((name, p));
                    }
                }
            }
        }
    }

    for (name, dir) in install_dirs {
        let exes = collect_exes_limited(&dir, 3);
        if let Some(exe_name) = pick_main_game_exe(&exes, &name) {
            games.push(DetectedGame {
                display_name: name,
                exe_name,
                source: GameSource::Riot,
                install_dir: Some(dir),
                is_running: false,
            });
        }
    }

    // 2. Fallback check across drives for standard Riot Games layout.
    let mut roots: Vec<PathBuf> = Vec::new();
    for drive in b'C'..=b'Z' {
        let p = PathBuf::from(format!("{}:\\Riot Games", drive as char));
        if p.is_dir() {
            roots.push(p);
        }
    }
    let known = [
        ("VALORANT", r"VALORANT\live\ShooterGame\Binaries\Win64\VALORANT-Win64-Shipping.exe"),
        ("League of Legends", r"League of Legends\Game\League of Legends.exe"),
    ];
    for r in roots {
        for (name, rel) in known {
            let exe_path = r.join(rel);
            if exe_path.is_file() {
                if let Some(exe_name) = exe_path.file_name().and_then(|n| n.to_str()) {
                    games.push(DetectedGame {
                        display_name: name.to_string(),
                        exe_name: exe_name.to_string(),
                        source: GameSource::Riot,
                        install_dir: exe_path.parent().map(Path::to_path_buf),
                        is_running: false,
                    });
                }
            }
        }
    }
    games
}

fn scan_xbox() -> Vec<DetectedGame> {
    let mut games = Vec::new();
    for drive in b'C'..=b'Z' {
        let root_marker = PathBuf::from(format!("{}:\\.GamingRoot", drive as char));
        let mut xbox_dirs = Vec::new();
        if let Ok(bytes) = std::fs::read(&root_marker) {
            // .GamingRoot starts with RGBX header + UTF-16LE folder name (typically "XboxGames").
            if bytes.len() > 8 {
                let u16s: Vec<u16> = bytes[8..]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&c| u16::from_le_bytes(c))
                    .take_while(|&w| w != 0)
                    .collect();
                let folder = String::from_utf16_lossy(&u16s).trim().to_string();
                if !folder.is_empty() {
                    xbox_dirs.push(PathBuf::from(format!("{}:\\{folder}", drive as char)));
                }
            }
        }
        let default_xbox = PathBuf::from(format!("{}:\\XboxGames", drive as char));
        if default_xbox.is_dir() && !xbox_dirs.contains(&default_xbox) {
            xbox_dirs.push(default_xbox);
        }

        for xdir in xbox_dirs {
            let Ok(rd) = std::fs::read_dir(&xdir) else { continue };
            for entry in rd.flatten() {
                let gdir = entry.path();
                if !gdir.is_dir() {
                    continue;
                }
                let display_name = entry.file_name().to_string_lossy().into_owned();
                let content_dir = if gdir.join("Content").is_dir() {
                    gdir.join("Content")
                } else {
                    gdir.clone()
                };
                let exes = collect_exes_limited(&content_dir, 2);
                if let Some(exe_name) = pick_main_game_exe(&exes, &display_name) {
                    games.push(DetectedGame {
                        display_name,
                        exe_name,
                        source: GameSource::Xbox,
                        install_dir: Some(content_dir),
                        is_running: false,
                    });
                }
            }
        }
    }
    games
}

fn scan_gog() -> Vec<DetectedGame> {
    let mut games = Vec::new();
    for (hive, base) in [
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\GOG.com\Games"),
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\GOG.com\Games"),
    ] {
        for sub in reg_enum_subkeys(hive, base) {
            let full = format!("{base}\\{sub}");
            let Some(name) = reg_get_sz(hive, &full, "gameName") else { continue };
            let exe_raw = reg_get_sz(hive, &full, "exe").or_else(|| reg_get_sz(hive, &full, "launchCommand"));
            let path = reg_get_sz(hive, &full, "path").map(PathBuf::from);
            let exe_name = exe_raw
                .as_deref()
                .and_then(extract_exe_name)
                .or_else(|| {
                    path.as_ref().and_then(|d| {
                        let exes = collect_exes_limited(d, 2);
                        pick_main_game_exe(&exes, &name)
                    })
                });
            if let Some(exe_name) = exe_name {
                if !is_skip_exe(&exe_name) {
                    games.push(DetectedGame {
                        display_name: name,
                        exe_name,
                        source: GameSource::Gog,
                        install_dir: path,
                        is_running: false,
                    });
                }
            }
        }
    }
    games
}

const GAME_ECOSYSTEM_HINTS: &[&str] = &[
    "ubisoft",
    "electronic arts",
    "ea games",
    "origin games",
    "blizzard",
    "battle.net",
    "hoyoverse",
    "cognosphere",
    "mihoyo",
    "kuro game",
    "rockstar games",
    "2k games",
    "square enix",
    "capcom",
    "bandai namco",
    "sega",
    "bethesda",
    "cd projekt",
    "garena",
    "wargaming",
    "gaijin",
    "nexon",
    "krafton",
    "pearl abyss",
    "\\games\\",
];

fn scan_uninstall_registry() -> Vec<DetectedGame> {
    let mut games = Vec::new();
    let roots = [
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"),
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall"),
        (HKEY_CURRENT_USER, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"),
    ];
    for (hive, base) in roots {
        for sub in reg_enum_subkeys(hive, base) {
            if sub.starts_with("Steam App ") {
                continue;
            }
            let full = format!("{base}\\{sub}");
            let Some(name) = reg_get_sz(hive, &full, "DisplayName") else { continue };
            let publisher = reg_get_sz(hive, &full, "Publisher").unwrap_or_default();
            let install_loc = reg_get_sz(hive, &full, "InstallLocation");
            let icon = reg_get_sz(hive, &full, "DisplayIcon");

            let combined_lower = format!(
                "{} {} {}",
                publisher.to_ascii_lowercase(),
                install_loc.as_deref().unwrap_or("").to_ascii_lowercase(),
                icon.as_deref().unwrap_or("").to_ascii_lowercase(),
            );
            if !GAME_ECOSYSTEM_HINTS.iter().any(|h| combined_lower.contains(h)) {
                continue;
            }
            let name_lower = name.to_ascii_lowercase();
            if name_lower.contains("launcher")
                || name_lower.contains("redistributable")
                || name_lower.contains("anti-cheat")
                || name_lower.contains("anticheat")
                || name_lower.contains("vanguard")
                || name_lower.contains("sdk")
            {
                continue;
            }
            let dir = install_loc.map(PathBuf::from).filter(|p| p.is_dir());
            let exe_name = dir
                .as_ref()
                .and_then(|d| pick_main_game_exe(&collect_exes_limited(d, 2), &name))
                .or_else(|| icon.as_deref().and_then(extract_exe_name));

            if let Some(exe_name) = exe_name {
                if !is_skip_exe(&exe_name) {
                    games.push(DetectedGame {
                        display_name: name,
                        exe_name,
                        source: GameSource::Launcher,
                        install_dir: dir,
                        is_running: false,
                    });
                }
            }
        }
    }
    games
}

fn scan_running() -> Vec<DetectedGame> {
    let mut sys = System::new();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::new()
            .with_memory()
            .with_exe(UpdateKind::OnlyIfNotSet),
    );
    let sys_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
    let sys_root_lower = sys_root.trim_end_matches(['\\', '/']).to_ascii_lowercase();
    let services_session = Some(Pid::from(0));

    let procs: Vec<RawGameProc> = sys
        .processes()
        .values()
        .map(|p| {
            let exe_str = p.exe().map(|e| e.to_string_lossy().into_owned());
            let in_system_dir = p.session_id() == services_session
                || match &exe_str {
                    None => true,
                    Some(path) => path
                        .to_ascii_lowercase()
                        .strip_prefix(&sys_root_lower)
                        .is_some_and(|rest| rest.starts_with(['\\', '/'])),
                };
            RawGameProc {
                name: p.name().to_string_lossy().into_owned(),
                exe_path: exe_str,
                ram_mb: p.memory() / 1_048_576,
                in_system_dir,
            }
        })
        .collect();

    detect_running_games(&procs)
}
