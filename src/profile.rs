//! Profil `apply`: proses mana yang diturunkan prioritasnya dan aksi sistem apa yang dijalankan.

use anyhow::{bail, Result};
use serde::Deserialize;

#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    pub game: String,
    pub demote: Vec<String>,
    pub power_plan: Option<String>,
    pub timer_resolution_ms: Option<f32>,
    pub reapply_interval_s: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    game: String,
    #[serde(default)]
    demote: Vec<String>,
    power_plan: Option<String>,
    timer_resolution_ms: Option<f32>,
    reapply_interval_s: Option<u64>,
}

/// Proses yang tidak boleh disentuh `apply`, apa pun isi profilnya.
/// Pola diakhiri `*` = awalan; selain itu harus sama persis (tanpa peduli huruf besar/kecil).
pub const PROTECTED: &[&str] = &[
    "vgc.exe", "vgtray.exe", "vgk*", "riot*", "valorant*",
    "csrss.exe", "lsass.exe", "wininit.exe", "winlogon.exe", "services.exe", "smss.exe", "system",
    "audiodg.exe", "dwm.exe", "stabil.exe", "stabil-gui.exe", "cadence.exe", "presentmon.exe",
];

pub fn is_protected(name: &str, game: &str) -> bool {
    let n = name.trim().to_ascii_lowercase();
    if n == game.trim().to_ascii_lowercase() {
        return true;
    }
    PROTECTED.iter().any(|p| match p.strip_suffix('*') {
        Some(prefix) => n.starts_with(prefix),
        None => n == *p,
    })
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
}
