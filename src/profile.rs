//! Profil `apply`: proses mana yang diturunkan prioritasnya dan aksi sistem apa yang dijalankan.

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    pub game: String,
    pub demote: Vec<String>,
    pub power_plan: Option<String>,
    pub timer_resolution_ms: Option<f32>,
    pub reapply_interval_s: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    game: String,
    #[serde(default)]
    demote: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    power_plan: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    timer_resolution_ms: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reapply_interval_s: Option<u64>,
}

/// Proses yang tidak boleh disentuh `apply`, apa pun isi profilnya.
/// Pola diakhiri `*` = awalan; selain itu harus sama persis (tanpa peduli huruf besar/kecil).
pub const PROTECTED: &[&str] = &[
    "vgc.exe", "vgtray.exe", "vgk*", "riot*", "valorant*",
    "easyanticheat*", "beservice*", "faceit*", "esportal*",
    "csrss.exe", "lsass.exe", "wininit.exe", "winlogon.exe", "services.exe", "smss.exe", "system",
    "explorer.exe", "svchost.exe", "conhost.exe", "sihost.exe", "fontdrvhost.exe", "ctfmon.exe", "taskmgr.exe",
    "audiodg.exe", "dwm.exe", "stabil.exe", "stabil-gui.exe", "cadence.exe", "presentmon.exe",
];

pub fn is_protected(name: &str, game: &str) -> bool {
    let n = name.trim().to_ascii_lowercase();
    if n == game.trim().to_ascii_lowercase() {
        return true;
    }
    matches_pattern(PROTECTED, &n)
}

fn matches_pattern(list: &[&str], n: &str) -> bool {
    list.iter().any(|p| match p.strip_suffix('*') {
        Some(prefix) => n.starts_with(prefix),
        None => n == *p,
    })
}

pub const SCAN_EXCLUSIONS: &[&str] = &[
    "msmpeng.exe", "nissrv.exe", "mpdefendercoreservice.exe", "securityhealthservice.exe",
    "nvcontainer.exe", "nvdisplay.container.exe",
    "amdfendrsr.exe", "atieclxx.exe", "radeonsoftware.exe",
    "igfx*",
    "memory compression", "registry", "secure system", "system idle process",
];

/// One raw process sample (before grouping).
#[derive(Debug, Clone)]
pub struct RawProc {
    pub name: String,
    pub ram_mb: u64,
    pub cpu_pct: f32,
    pub in_system_dir: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScannedApp {
    pub name: String,
    pub instances: usize,
    pub ram_mb: u64,
    pub cpu_pct: f32,
}

pub fn is_scan_excluded(name: &str, game: &str) -> bool {
    if is_protected(name, game) {
        return true;
    }
    let n = name.trim().to_ascii_lowercase();
    matches_pattern(SCAN_EXCLUSIONS, &n)
}

pub fn rank_scan_candidates(procs: &[RawProc], game: &str, demoted: &[String]) -> Vec<ScannedApp> {
    use std::collections::HashMap;

    let mut groups: HashMap<String, (usize, u64, f32)> = HashMap::new();
    for p in procs {
        if p.in_system_dir {
            continue;
        }
        let n = p.name.trim().to_ascii_lowercase();
        if n.is_empty() || is_scan_excluded(&n, game) {
            continue;
        }
        if demoted.iter().any(|d| d.trim().eq_ignore_ascii_case(&n)) {
            continue;
        }
        let entry = groups.entry(n).or_insert((0, 0, 0.0));
        entry.0 += 1;
        entry.1 += p.ram_mb;
        entry.2 += p.cpu_pct;
    }

    let mut apps: Vec<ScannedApp> = groups
        .into_iter()
        .filter(|(_, (_, ram_mb, cpu_pct))| !(*cpu_pct < 0.5 && *ram_mb < 30))
        .map(|(name, (instances, ram_mb, cpu_pct))| ScannedApp {
            name,
            instances,
            ram_mb,
            cpu_pct,
        })
        .collect();

    apps.sort_by(|a, b| {
        b.cpu_pct
            .total_cmp(&a.cpu_pct)
            .then_with(|| b.ram_mb.cmp(&a.ram_mb))
            .then_with(|| a.name.cmp(&b.name))
    });
    apps.truncate(8);
    apps
}

/// Rentang timer resolution yang masuk akal di Windows (0.5 ms minimum hardware, 15.6 ms default).
pub const TIMER_MIN_MS: f32 = 0.5;
pub const TIMER_MAX_MS: f32 = 15.625;

pub fn load_profile(text: &str) -> Result<Profile> {
    let raw: Raw = toml::from_str(text)?;
    let demote: Vec<String> = raw.demote.iter().map(|d| d.trim().to_ascii_lowercase()).collect();
    if let Some(bad) = demote.iter().find(|d| is_protected(d, &raw.game)) {
        bail!("'{bad}' ada di daftar demote tetapi merupakan proses yang dilindungi (game, anti-cheat, atau sistem)");
    }
    if let Some(plan) = &raw.power_plan {
        crate::apply::resolve_plan(plan)?;
    }
    if let Some(ms) = raw.timer_resolution_ms {
        if !(TIMER_MIN_MS..=TIMER_MAX_MS).contains(&ms) {
            bail!("timer_resolution_ms harus antara {TIMER_MIN_MS} dan {TIMER_MAX_MS}");
        }
    }
    Ok(Profile {
        game: raw.game,
        demote,
        power_plan: raw.power_plan,
        timer_resolution_ms: raw.timer_resolution_ms,
        reapply_interval_s: raw.reapply_interval_s.unwrap_or(2).max(1),
    })
}

pub fn serialize_profile(p: &Profile) -> Result<String> {
    let raw = Raw {
        game: p.game.trim().to_string(),
        demote: p.demote.iter().map(|d| d.trim().to_ascii_lowercase()).collect(),
        power_plan: p.power_plan.clone(),
        timer_resolution_ms: p.timer_resolution_ms,
        reapply_interval_s: Some(p.reapply_interval_s.max(1)),
    };
    let body = toml::to_string_pretty(&raw)?;
    let full = format!("# Cadence / Stabil profile\n{body}");
    // Validate roundtrip so invalid profiles are never written to disk.
    load_profile(&full)?;
    Ok(full)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_parses_defaults() {
        let p = load_profile("game = \"VALORANT-Win64-Shipping.exe\"\ndemote = [\"Discord.exe\", \"chrome.exe\"]\n").unwrap();
        assert_eq!(p.demote, vec!["discord.exe", "chrome.exe"]);
        assert_eq!(p.reapply_interval_s, 2);
        assert_eq!(p.power_plan, None);
        assert_eq!(p.timer_resolution_ms, None);
    }

    #[test]
    fn profile_full() {
        let p = load_profile("game = \"g.exe\"\ndemote = []\npower_plan = \"ultimate\"\ntimer_resolution_ms = 1.0\nreapply_interval_s = 5\n").unwrap();
        assert_eq!(p.power_plan.as_deref(), Some("ultimate"));
        assert_eq!(p.timer_resolution_ms, Some(1.0));
        assert_eq!(p.reapply_interval_s, 5);
    }

    #[test]
    fn protected_names() {
        let g = "VALORANT-Win64-Shipping.exe";
        for n in ["VALORANT-Win64-Shipping.exe", "vgc.exe", "RiotClientServices.exe", "audiodg.exe", "VGTray.exe", "System"] {
            assert!(is_protected(n, g), "{n} harus dilindungi");
        }
        assert!(is_protected("cs2.exe", "cs2.exe"), "game dari profil selalu dilindungi");
        for n in ["discord.exe", "chrome.exe", "systemsettings.exe"] {
            assert!(!is_protected(n, g), "{n} tidak dilindungi");
        }
    }

    #[test]
    fn profile_rejects_protected_in_demote() {
        let err = load_profile("game = \"g.exe\"\ndemote = [\"discord.exe\", \"vgc.exe\"]\n").unwrap_err();
        assert!(err.to_string().contains("dilindungi"), "{err}");
        let err = load_profile("game = \"g.exe\"\ndemote = [\"G.exe\"]\n").unwrap_err();
        assert!(err.to_string().contains("dilindungi"), "{err}");
    }

    #[test]
    fn profile_rejects_bad_timer_and_unknown_key() {
        assert!(load_profile("game = \"g.exe\"\ntimer_resolution_ms = 0.1\n").is_err());
        assert!(load_profile("game = \"g.exe\"\ntimer_resolution_ms = 20.0\n").is_err());
        assert!(load_profile("game = \"g.exe\"\ndemotee = []\n").is_err());
    }

    #[test]
    fn profile_rejects_bad_power_plan() {
        let err = load_profile("game = \"g.exe\"\npower_plan = \"turbo\"\n").unwrap_err();
        assert!(err.to_string().contains("power_plan"), "{err}");
    }

    #[test]
    fn shipped_valorant_profile_is_valid() {
        let p = load_profile(include_str!("../profiles/valorant.toml")).unwrap();
        assert_eq!(p.game, "VALORANT-Win64-Shipping.exe");
        assert!(p.demote.contains(&"discord.exe".to_string()));
    }

    #[test]
    fn scan_excludes_system_and_protected() {
        let procs = vec![
            RawProc { name: "svchost.exe".into(), ram_mb: 500, cpu_pct: 20.0, in_system_dir: true },
            RawProc { name: "explorer.exe".into(), ram_mb: 300, cpu_pct: 15.0, in_system_dir: true },
            RawProc { name: "MsMpEng.exe".into(), ram_mb: 450, cpu_pct: 18.0, in_system_dir: false },
            RawProc { name: "vgc.exe".into(), ram_mb: 100, cpu_pct: 12.0, in_system_dir: false },
            RawProc { name: "Memory Compression".into(), ram_mb: 400, cpu_pct: 10.0, in_system_dir: false },
            RawProc { name: "valorant-win64-shipping.exe".into(), ram_mb: 2500, cpu_pct: 40.0, in_system_dir: false },
        ];
        let out = rank_scan_candidates(&procs, "VALORANT-Win64-Shipping.exe", &[]);
        assert!(out.is_empty(), "expected all excluded, got: {out:?}");
    }

    #[test]
    fn scan_allows_user_apps() {
        let procs = vec![
            RawProc { name: "discord.exe".into(), ram_mb: 400, cpu_pct: 2.0, in_system_dir: false },
            RawProc { name: "chrome.exe".into(), ram_mb: 800, cpu_pct: 4.0, in_system_dir: false },
            RawProc { name: "mysqld.exe".into(), ram_mb: 600, cpu_pct: 1.5, in_system_dir: false },
        ];
        let out = rank_scan_candidates(&procs, "VALORANT-Win64-Shipping.exe", &[]);
        let names: Vec<&str> = out.iter().map(|a| a.name.as_str()).collect();
        assert!(names.contains(&"discord.exe"));
        assert!(names.contains(&"chrome.exe"));
        assert!(names.contains(&"mysqld.exe"));
    }

    #[test]
    fn scan_groups_by_lowercase_name() {
        let procs = vec![
            RawProc { name: "Chrome.exe".into(), ram_mb: 100, cpu_pct: 1.0, in_system_dir: false },
            RawProc { name: "chrome.exe".into(), ram_mb: 250, cpu_pct: 2.5, in_system_dir: false },
            RawProc { name: "CHROME.EXE".into(), ram_mb: 150, cpu_pct: 0.5, in_system_dir: false },
        ];
        let out = rank_scan_candidates(&procs, "VALORANT-Win64-Shipping.exe", &[]);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].name, "chrome.exe");
        assert_eq!(out[0].instances, 3);
        assert_eq!(out[0].ram_mb, 500);
        assert!((out[0].cpu_pct - 4.0).abs() < 1e-5);
    }

    #[test]
    fn scan_skips_already_demoted_and_tiny() {
        let procs = vec![
            RawProc { name: "discord.exe".into(), ram_mb: 500, cpu_pct: 5.0, in_system_dir: false },
            RawProc { name: "tiny.exe".into(), ram_mb: 10, cpu_pct: 0.1, in_system_dir: false },
            RawProc { name: "obs64.exe".into(), ram_mb: 250, cpu_pct: 3.0, in_system_dir: false },
        ];
        let demoted = vec!["discord.exe".to_string()];
        let out = rank_scan_candidates(&procs, "VALORANT-Win64-Shipping.exe", &demoted);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].name, "obs64.exe");
    }

    #[test]
    fn scan_sorts_by_cpu_and_caps_at_8() {
        let procs: Vec<RawProc> = (1..=10)
            .map(|i| RawProc {
                name: format!("app{i}.exe"),
                ram_mb: 100,
                cpu_pct: i as f32,
                in_system_dir: false,
            })
            .collect();
        let out = rank_scan_candidates(&procs, "VALORANT-Win64-Shipping.exe", &[]);
        assert_eq!(out.len(), 8);
        assert_eq!(out[0].name, "app10.exe");
        assert_eq!(out[7].name, "app3.exe");
    }
}
