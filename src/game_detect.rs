//! Pure game detection parsers, executable heuristics, and merging logic.
//!
//! No Windows APIs or filesystem I/O here so everything is unit-testable cross-platform.

use crate::profile::SCAN_EXCLUSIONS;
use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum GameSource {
    Running,
    Steam,
    Epic,
    Riot,
    Xbox,
    Gog,
    Launcher,
}

impl GameSource {
    pub fn label(self) -> &'static str {
        match self {
            GameSource::Running => "Running",
            GameSource::Steam => "Steam",
            GameSource::Epic => "Epic",
            GameSource::Riot => "Riot",
            GameSource::Xbox => "Xbox",
            GameSource::Gog => "GOG",
            GameSource::Launcher => "Installed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedGame {
    pub display_name: String,
    pub exe_name: String,
    pub source: GameSource,
    pub install_dir: Option<PathBuf>,
    pub is_running: bool,
}

#[derive(Debug, Clone)]
pub struct RawGameProc {
    pub name: String,
    pub exe_path: Option<String>,
    pub ram_mb: u64,
    pub in_system_dir: bool,
}

const NON_GAME_PROCS: &[&str] = &[
    "chrome.exe",
    "msedge.exe",
    "msedgewebview2.exe",
    "firefox.exe",
    "brave.exe",
    "opera.exe",
    "vivaldi.exe",
    "discord.exe",
    "discordptb.exe",
    "discordcanary.exe",
    "slack.exe",
    "ms-teams.exe",
    "teams.exe",
    "zoom.exe",
    "obs64.exe",
    "obs32.exe",
    "streamlabs obs.exe",
    "spotify.exe",
    "steam.exe",
    "steamwebhelper.exe",
    "epicgameslauncher.exe",
    "epicwebhelper.exe",
    "eadesktop.exe",
    "eabackgroundservice.exe",
    "upc.exe",
    "ubisoftconnect.exe",
    "battle.net.exe",
    "galaxyclient.exe",
    "code.exe",
    "devenv.exe",
    "idea64.exe",
    "rustrover64.exe",
    "clion64.exe",
    "pycharm64.exe",
    "antigravity.exe",
    "cursor.exe",
    "node.exe",
    "python.exe",
    "java.exe",
    "javaw.exe",
    "cargo.exe",
    "rustc.exe",
    "rust-analyzer.exe",
    "powershell.exe",
    "pwsh.exe",
    "cmd.exe",
    "windowsterminal.exe",
    "onedrive.exe",
    "dropbox.exe",
    "everything.exe",
    "searchindexer.exe",
    "servbay.exe",
    "mysqld.exe",
    "docker.exe",
    "vmmem",
    "vmmemwsl",
    // System / Cadence / anti-cheat services (never games themselves)
    "csrss.exe",
    "lsass.exe",
    "wininit.exe",
    "winlogon.exe",
    "services.exe",
    "smss.exe",
    "system",
    "explorer.exe",
    "svchost.exe",
    "conhost.exe",
    "sihost.exe",
    "fontdrvhost.exe",
    "ctfmon.exe",
    "taskmgr.exe",
    "audiodg.exe",
    "dwm.exe",
    "stabil.exe",
    "stabil-gui.exe",
    "cadence.exe",
    "presentmon.exe",
    "vgc.exe",
    "vgtray.exe",
];

const NON_GAME_PREFIXES: &[&str] = &[
    "vgk",
    "riotclient",
    "easyanticheat",
    "beservice",
    "faceit",
    "esportal",
];

const EXE_SKIP_PATTERNS: &[&str] = &[
    "unins",
    "uninstall",
    "setup",
    "install",
    "redist",
    "vcredist",
    "vc_redist",
    "dxsetup",
    "directx",
    "dotnet",
    "physx",
    "crashreport",
    "crashhandler",
    "crashpad",
    "bugsplat",
    "easyanticheat",
    "eac_",
    "battleye",
    "beservice",
    "beclient",
    "vanguard",
    "vgk",
    "vgc",
    "riotclient",
    "bootstrap",
    "updater",
    "patcher",
    "cefprocess",
    "webhelper",
    "ue4prereq",
    "ueprereq",
    "prereqsetup",
];

/// Parse Steam's `libraryfolders.vdf` and extract all library root paths.
pub fn parse_steam_library_vdf(text: &str) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for line in text.lines() {
        if let Some((key, val)) = parse_vdf_kv(line) {
            let is_numbered_old =
                key.chars().all(|c| c.is_ascii_digit()) && (val.contains('\\') || val.contains('/'));
            if key.eq_ignore_ascii_case("path") || is_numbered_old {
                let unescaped = val.replace("\\\\", "\\");
                let p = PathBuf::from(unescaped);
                if !paths.contains(&p) {
                    paths.push(p);
                }
            }
        }
    }
    paths
}

/// Parse Steam's `appmanifest_<appid>.acf` into `(display_name, installdir)`.
pub fn parse_steam_acf(text: &str) -> Option<(String, String)> {
    let mut name: Option<String> = None;
    let mut installdir: Option<String> = None;
    for line in text.lines() {
        if let Some((key, val)) = parse_vdf_kv(line) {
            if key.eq_ignore_ascii_case("name") {
                name = Some(val);
            } else if key.eq_ignore_ascii_case("installdir") {
                installdir = Some(val);
            }
        }
    }
    let name = name?;
    let installdir = installdir?;
    let lower = name.to_ascii_lowercase();
    if name.trim().is_empty()
        || installdir.trim().is_empty()
        || lower.contains("redistributable")
        || lower.contains("proton")
        || lower.contains("steam linux runtime")
        || lower.contains("dedicated server")
    {
        return None;
    }
    Some((name, installdir))
}

fn parse_vdf_kv(line: &str) -> Option<(String, String)> {
    let mut parts = Vec::new();
    let mut rest = line.trim();
    while let Some(start) = rest.find('"') {
        let after = &rest[start + 1..];
        let mut end = None;
        let bytes = after.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'\\' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if bytes[i] == b'"' {
                end = Some(i);
                break;
            }
            i += 1;
        }
        let end = end?;
        parts.push(after[..end].to_string());
        rest = &after[end + 1..];
        if parts.len() == 2 {
            break;
        }
    }
    if parts.len() == 2 {
        Some((parts.remove(0), parts.remove(0)))
    } else {
        None
    }
}

#[derive(Deserialize)]
struct EpicManifest {
    #[serde(rename = "DisplayName")]
    display_name: Option<String>,
    #[serde(rename = "InstallLocation")]
    install_location: Option<String>,
    #[serde(rename = "LaunchExecutable")]
    launch_executable: Option<String>,
    #[serde(rename = "bIsIncompleteInstall")]
    incomplete: Option<bool>,
}

/// Parse an Epic Games `.item` JSON manifest.
pub fn parse_epic_item(text: &str) -> Option<DetectedGame> {
    let m: EpicManifest = serde_json::from_str(text).ok()?;
    if m.incomplete == Some(true) {
        return None;
    }
    let display_name = m.display_name?.trim().to_string();
    let launch = m.launch_executable?.trim().to_string();
    if display_name.is_empty() || launch.is_empty() {
        return None;
    }
    let exe_name = Path::new(&launch)
        .file_name()
        .and_then(|n| n.to_str())?
        .to_string();
    if !exe_name.to_ascii_lowercase().ends_with(".exe") || is_skip_exe(&exe_name) {
        return None;
    }
    Some(DetectedGame {
        display_name,
        exe_name,
        source: GameSource::Epic,
        install_dir: m.install_location.map(PathBuf::from),
        is_running: false,
    })
}

/// Extract executable filename from a Windows `DisplayIcon` or command path string
/// (e.g. `"\"C:\\Games\\Game\\game.exe\",0"` -> `Some("game.exe")`).
pub fn extract_exe_name(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_matches('"');
    let before_comma = trimmed.split(',').next().unwrap_or(trimmed).trim().trim_matches('"');
    let idx = before_comma.to_ascii_lowercase().rfind(".exe")?;
    let upto_exe = &before_comma[..idx + 4];
    let file = Path::new(upto_exe).file_name()?.to_str()?;
    if file.is_empty() { None } else { Some(file.to_string()) }
}

pub fn is_skip_exe(exe_name: &str) -> bool {
    let lower = exe_name.trim().to_ascii_lowercase();
    if !lower.ends_with(".exe") {
        return true;
    }
    if EXE_SKIP_PATTERNS.iter().any(|p| lower.contains(p)) {
        return true;
    }
    if NON_GAME_PREFIXES.iter().any(|p| lower.starts_with(p)) {
        return true;
    }
    if SCAN_EXCLUSIONS.iter().any(|pat| match pat.strip_suffix('*') {
        Some(pre) => lower.starts_with(pre),
        None => lower == *pat,
    }) {
        return true;
    }
    NON_GAME_PROCS.contains(&lower.as_str())
}

/// Pick the most likely main game `.exe` from a list of `(path, file_size_bytes)` candidates.
pub fn pick_main_game_exe(candidates: &[(PathBuf, u64)], game_name: &str) -> Option<String> {
    let name_tokens: Vec<String> = game_name
        .to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| t.len() >= 3)
        .map(ToString::to_string)
        .collect();

    let mut best: Option<(i64, String)> = None;
    for (path, size) in candidates {
        let Some(fname) = path.file_name().and_then(|n| n.to_str()) else { continue };
        let lower = fname.to_ascii_lowercase();
        if is_skip_exe(&lower) {
            continue;
        }
        let mut score: i64 = 0;
        let path_lower = path.to_string_lossy().to_ascii_lowercase();
        if lower.ends_with("-win64-shipping.exe") || lower.ends_with("-win32-shipping.exe") {
            score += 500;
        }
        if path_lower.contains("binaries\\win64") || path_lower.contains("binaries/win64") {
            score += 200;
        }
        if lower.contains("launcher") {
            score -= 250;
        }
        let stem = lower.strip_suffix(".exe").unwrap_or(&lower);
        let matched_tokens = name_tokens.iter().filter(|t| stem.contains(t.as_str())).count() as i64;
        score += matched_tokens * 120;
        if let Some(first_tok) = name_tokens.first() {
            if stem.starts_with(first_tok.as_str()) {
                score += 100;
            }
        }
        // Prefer larger binary (real game binaries are usually > 5 MB, tiny stubs are < 1 MB).
        score += ((*size / 1_048_576).min(150)) as i64;
        // Slightly prefer shallower depth when everything else ties.
        let depth = path.components().count() as i64;
        score -= depth * 5;

        match &best {
            Some((bscore, _)) if score <= *bscore => {}
            _ => best = Some((score, fname.to_string())),
        }
    }
    best.map(|(_, exe)| exe)
}

/// Detect likely running games from active non-system processes.
pub fn detect_running_games(procs: &[RawGameProc]) -> Vec<DetectedGame> {
    let mut seen: HashMap<String, DetectedGame> = HashMap::new();
    for p in procs {
        if p.in_system_dir {
            continue;
        }
        let clean = p.name.trim();
        let lower = clean.to_ascii_lowercase();
        if lower.is_empty() || is_skip_exe(&lower) {
            continue;
        }
        let exe_lower = p.exe_path.as_deref().unwrap_or("").to_ascii_lowercase();
        let in_game_dir = exe_lower.contains("steamapps\\common")
            || exe_lower.contains("epic games")
            || exe_lower.contains("riot games")
            || exe_lower.contains("xboxgames")
            || exe_lower.contains("gog galaxy\\games")
            || exe_lower.contains("origin games")
            || exe_lower.contains("ea games")
            || exe_lower.contains("ubisoft game launcher\\games");
        let is_unreal_shipping = lower.ends_with("-win64-shipping.exe");
        let looks_like_game = in_game_dir || is_unreal_shipping || p.ram_mb >= 350;
        if !looks_like_game {
            continue;
        }
        let display = clean
            .strip_suffix(".exe")
            .or_else(|| clean.strip_suffix(".EXE"))
            .unwrap_or(clean)
            .replace("-Win64-Shipping", "");
        let install_dir = p
            .exe_path
            .as_deref()
            .and_then(|ep| Path::new(ep).parent().map(Path::to_path_buf));
        seen.entry(lower).or_insert_with(|| DetectedGame {
            display_name: display,
            exe_name: clean.to_string(),
            source: GameSource::Running,
            install_dir,
            is_running: true,
        });
    }
    seen.into_values().collect()
}

/// Merge installed and running games, deduplicating by lowercase `exe_name`.
/// Running games appear first; installed entries keep their nicer display name and source
/// while getting `is_running = true` if currently active.
pub fn merge_and_rank_games(installed: Vec<DetectedGame>, running: Vec<DetectedGame>) -> Vec<DetectedGame> {
    let mut by_exe: HashMap<String, DetectedGame> = HashMap::new();
    for g in installed {
        let key = g.exe_name.trim().to_ascii_lowercase();
        if key.is_empty() {
            continue;
        }
        by_exe.entry(key).or_insert(g);
    }
    for r in running {
        let key = r.exe_name.trim().to_ascii_lowercase();
        if key.is_empty() {
            continue;
        }
        match by_exe.get_mut(&key) {
            Some(existing) => {
                existing.is_running = true;
            }
            None => {
                by_exe.insert(key, r);
            }
        }
    }
    let mut out: Vec<DetectedGame> = by_exe.into_values().collect();
    out.sort_by(|a, b| {
        b.is_running
            .cmp(&a.is_running)
            .then_with(|| a.display_name.to_ascii_lowercase().cmp(&b.display_name.to_ascii_lowercase()))
            .then_with(|| a.exe_name.to_ascii_lowercase().cmp(&b.exe_name.to_ascii_lowercase()))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_steam_vdf_new_and_old() {
        let vdf = r#"
"libraryfolders"
{
    "0"
    {
        "path"        "C:\\Program Files (x86)\\Steam"
    }
    "1"
    {
        "path"        "D:\\SteamLibrary"
    }
}
"#;
        let libs = parse_steam_library_vdf(vdf);
        assert_eq!(
            libs,
            vec![
                PathBuf::from(r"C:\Program Files (x86)\Steam"),
                PathBuf::from(r"D:\SteamLibrary"),
            ]
        );
    }

    #[test]
    fn parses_steam_acf_and_skips_redist() {
        let cs2 = r#"
"AppState"
{
    "appid"      "730"
    "name"       "Counter-Strike 2"
    "installdir" "Counter-Strike Global Offensive"
}
"#;
        assert_eq!(
            parse_steam_acf(cs2),
            Some(("Counter-Strike 2".into(), "Counter-Strike Global Offensive".into()))
        );

        let redist = r#"
"AppState"
{
    "name"       "Steamworks Common Redistributables"
    "installdir" "Steamworks Shared"
}
"#;
        assert_eq!(parse_steam_acf(redist), None);
    }

    #[test]
    fn parses_epic_manifest() {
        let json = r#"{
            "DisplayName": "Fortnite",
            "InstallLocation": "D:\\Epic\\Fortnite",
            "LaunchExecutable": "FortniteGame/Binaries/Win64/FortniteClient-Win64-Shipping.exe",
            "bIsIncompleteInstall": false
        }"#;
        let g = parse_epic_item(json).unwrap();
        assert_eq!(g.display_name, "Fortnite");
        assert_eq!(g.exe_name, "FortniteClient-Win64-Shipping.exe");
        assert_eq!(g.source, GameSource::Epic);
    }

    #[test]
    fn picks_shipping_exe_over_launcher_and_crash_reporter() {
        let candidates = vec![
            (PathBuf::from("CrashReportClient.exe"), 2_000_000),
            (PathBuf::from("GameLauncher.exe"), 5_000_000),
            (PathBuf::from("Game/Binaries/Win64/MyGame-Win64-Shipping.exe"), 80_000_000),
            (PathBuf::from("unins000.exe"), 3_000_000),
        ];
        assert_eq!(
            pick_main_game_exe(&candidates, "MyGame"),
            Some("MyGame-Win64-Shipping.exe".into())
        );
    }

    #[test]
    fn detects_running_valorant_and_excludes_browsers() {
        let procs = vec![
            RawGameProc {
                name: "VALORANT-Win64-Shipping.exe".into(),
                exe_path: Some(r"C:\Riot Games\VALORANT\live\ShooterGame\Binaries\Win64\VALORANT-Win64-Shipping.exe".into()),
                ram_mb: 2400,
                in_system_dir: false,
            },
            RawGameProc {
                name: "chrome.exe".into(),
                exe_path: Some(r"C:\Program Files\Google\Chrome\Application\chrome.exe".into()),
                ram_mb: 1200,
                in_system_dir: false,
            },
            RawGameProc {
                name: "vgc.exe".into(),
                exe_path: Some(r"C:\Program Files\Riot Vanguard\vgc.exe".into()),
                ram_mb: 60,
                in_system_dir: false,
            },
        ];
        let running = detect_running_games(&procs);
        assert_eq!(running.len(), 1);
        assert_eq!(running[0].exe_name, "VALORANT-Win64-Shipping.exe");
    }

    #[test]
    fn merges_installed_and_running_with_running_first() {
        let installed = vec![
            DetectedGame {
                display_name: "Counter-Strike 2".into(),
                exe_name: "cs2.exe".into(),
                source: GameSource::Steam,
                install_dir: None,
                is_running: false,
            },
            DetectedGame {
                display_name: "Apex Legends".into(),
                exe_name: "r5apex.exe".into(),
                source: GameSource::Steam,
                install_dir: None,
                is_running: false,
            },
        ];
        let running = vec![DetectedGame {
            display_name: "r5apex".into(),
            exe_name: "r5apex.exe".into(),
            source: GameSource::Running,
            install_dir: None,
            is_running: true,
        }];
        let merged = merge_and_rank_games(installed, running);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].display_name, "Apex Legends");
        assert!(merged[0].is_running);
        assert_eq!(merged[0].source, GameSource::Steam);
        assert!(!merged[1].is_running);
    }

    #[test]
    fn extracts_exe_from_display_icon() {
        assert_eq!(
            extract_exe_name(r#""D:\Games\Genshin Impact\GenshinImpact.exe",0"#),
            Some("GenshinImpact.exe".into())
        );
    }
}
