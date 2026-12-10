//! Menerapkan profil dan mengembalikan semua perubahan.
//!
//! Setiap perubahan dicatat ke jurnal (`state.json`) SEBELUM diterapkan, supaya `stabil revert`
//! tetap bisa membereskan sisa kalau tool crash. Proses game, anti-cheat, dan sistem tidak pernah disentuh.

use crate::profile::{is_protected, Profile};
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const BELOW_NORMAL: u32 = 0x4000;
pub const PLAN_HIGH_PERFORMANCE: &str = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c";
pub const PLAN_ULTIMATE: &str = "e9a42b02-d5df-448d-aa00-03f14749eb61";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum Change {
    Priority { pid: u32, name: String, old_class: u32 },
    EcoQos { pid: u32, name: String },
    PowerPlan { old_guid: String },
    TimerResolution,
}

pub trait SystemControl {
    /// (pid, nama exe lowercase)
    fn list_processes(&self) -> Vec<(u32, String)>;
    fn get_priority(&self, pid: u32) -> Result<u32>;
    fn set_priority(&mut self, pid: u32, class: u32) -> Result<()>;
    fn set_ecoqos(&mut self, pid: u32, on: bool) -> Result<()>;
    fn active_plan(&self) -> Result<String>;
    fn set_plan(&mut self, guid: &str) -> Result<()>;
    fn set_timer(&mut self, ms: Option<f32>) -> Result<()>;
}

/// "high_performance" / "ultimate" / GUID → GUID lowercase.
pub fn resolve_plan(name: &str) -> Result<String> {
    let n = name.trim().to_ascii_lowercase();
    match n.as_str() {
        "high_performance" => return Ok(PLAN_HIGH_PERFORMANCE.into()),
        "ultimate" => return Ok(PLAN_ULTIMATE.into()),
        _ => {}
    }
    let parts: Vec<&str> = n.split('-').collect();
    let lens = [8, 4, 4, 4, 12];
    let is_guid = parts.len() == 5
        && parts.iter().zip(lens).all(|(p, l)| p.len() == l && p.chars().all(|c| c.is_ascii_hexdigit()));
    if !is_guid {
        bail!("power_plan '{name}' tidak dikenal (pakai high_performance, ultimate, atau GUID dari `powercfg /list`)");
    }
    Ok(n)
}

pub struct Journal {
    path: PathBuf,
    pub changes: Vec<Change>,
}

impl Journal {
    pub fn load_or_new(path: &Path) -> Result<Self> {
        let changes = if path.is_file() {
            serde_json::from_str(&std::fs::read_to_string(path)?)?
        } else {
            Vec::new()
        };
        Ok(Self { path: path.to_path_buf(), changes })
    }

    /// Catat perubahan ke disk. Dipanggil SEBELUM perubahan diterapkan.
    pub fn record(&mut self, c: Change) -> Result<()> {
        self.changes.push(c);
        std::fs::write(&self.path, serde_json::to_string_pretty(&self.changes)?)?;
        Ok(())
    }

    fn has_priority(&self, pid: u32, name: &str) -> bool {
        self.changes.iter().any(|c| matches!(c, Change::Priority { pid: p, name: n, .. } if *p == pid && n == name))
    }

    fn has_ecoqos(&self, pid: u32, name: &str) -> bool {
        self.changes.iter().any(|c| matches!(c, Change::EcoQos { pid: p, name: n } if *p == pid && n == name))
    }

    fn has(&self, f: fn(&Change) -> bool) -> bool {
        self.changes.iter().any(f)
    }

    /// Hapus entri proses yang sudah keluar agar jurnal tidak membengkak di sesi panjang.
    pub fn prune_dead(&mut self, alive: &[(u32, String)]) -> Result<usize> {
        let before = self.changes.len();
        self.changes.retain(|c| match c {
            Change::Priority { pid, name, .. } | Change::EcoQos { pid, name } => {
                alive.iter().any(|(p, n)| *p == *pid && n == name)
            }
            Change::PowerPlan { .. } | Change::TimerResolution => true,
        });
        let removed = before - self.changes.len();
        if removed > 0 {
            std::fs::write(&self.path, serde_json::to_string_pretty(&self.changes)?)?;
        }
        Ok(removed)
    }

    /// Kembalikan semua perubahan dengan urutan terbalik. Proses yang sudah mati (atau PID-nya dipakai
    /// proses lain) dilewati. File jurnal dihapus kalau tidak ada error; kalau ada, file dipertahankan
    /// supaya `stabil revert` bisa mencoba lagi.
    pub fn revert_all(&mut self, sys: &mut dyn SystemControl) -> Vec<String> {
        let alive = sys.list_processes();
        let still_same = |pid: u32, name: &str| alive.iter().any(|(p, n)| *p == pid && n == name);
        let mut errors = Vec::new();
        let mut failed = Vec::new();
        for c in self.changes.iter().rev() {
            let r = match c {
                Change::EcoQos { pid, name } if still_same(*pid, name) => sys.set_ecoqos(*pid, false),
                Change::Priority { pid, name, old_class } if still_same(*pid, name) => sys.set_priority(*pid, *old_class),
                Change::EcoQos { .. } | Change::Priority { .. } => Ok(()),
                Change::PowerPlan { old_guid } => sys.set_plan(old_guid),
                Change::TimerResolution => sys.set_timer(None),
            };
            if let Err(e) = r {
                errors.push(format!("{c:?}: {e:#}"));
                failed.push(c.clone());
            }
        }
        failed.reverse();
        self.changes = failed;
        if self.changes.is_empty() {
            let _ = std::fs::remove_file(&self.path);
        } else if let Ok(text) = serde_json::to_string_pretty(&self.changes) {
            let _ = std::fs::write(&self.path, text);
        }
        errors
    }
}

/// Terapkan profil satu kali. Aman dipanggil berulang: PID yang sudah diproses dilewati,
/// sehingga proses yang restart (PID baru) ikut diproses lagi. Return jumlah perubahan baru.
pub fn apply_once(p: &Profile, sys: &mut dyn SystemControl, j: &mut Journal) -> Result<usize> {
    let procs = sys.list_processes();
    apply_once_with_procs(p, sys, j, &procs)
}

/// Sama seperti [`apply_once`], tetapi memakai ulang daftar proses yang sudah diambil.
pub fn apply_once_with_procs(
    p: &Profile,
    sys: &mut dyn SystemControl,
    j: &mut Journal,
    procs: &[(u32, String)],
) -> Result<usize> {
    let _ = j.prune_dead(procs);
    let mut n = 0;
    if let Some(plan) = &p.power_plan {
        if !j.has(|c| matches!(c, Change::PowerPlan { .. })) {
            let target = resolve_plan(plan)?;
            let old_guid = sys.active_plan()?;
            if old_guid != target {
                j.record(Change::PowerPlan { old_guid })?;
                sys.set_plan(&target)?;
                n += 1;
            }
        }
    }
    if let Some(ms) = p.timer_resolution_ms {
        if !j.has(|c| matches!(c, Change::TimerResolution)) {
            j.record(Change::TimerResolution)?;
            sys.set_timer(Some(ms))?;
            n += 1;
        }
    }
    let mut errors = Vec::new();
    for (pid, name) in procs {
        let pid = *pid;
        if !p.demote.contains(name) || is_protected(name, &p.game) {
            continue;
        }
        let need_prio = !j.has_priority(pid, name);
        let need_eco = !j.has_ecoqos(pid, name);
        if !need_prio && !need_eco {
            continue;
        }
        if need_prio {
            // Proses yang tidak bisa dibuka (mis. milik sistem) dilewati diam-diam.
            let Ok(old_class) = sys.get_priority(pid) else { continue };
            j.record(Change::Priority { pid, name: name.clone(), old_class })?;
            if let Err(e) = sys.set_priority(pid, BELOW_NORMAL) {
                errors.push(format!("{name} ({pid}) priority: {e:#}"));
                continue;
            }
            n += 1;
        }
        if need_eco {
            j.record(Change::EcoQos { pid, name: name.clone() })?;
            if let Err(e) = sys.set_ecoqos(pid, true) {
                errors.push(format!("{name} ({pid}) ecoqos: {e:#}"));
                continue;
            }
            n += 1;
        }
    }
    if !errors.is_empty() {
        bail!("{}", errors.join("; "));
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[derive(Default)]
    struct FakeSys {
        procs: Vec<(u32, String)>,
        prio: HashMap<u32, u32>,
        eco: HashMap<u32, bool>,
        plan: String,
        timer: Option<f32>,
        fail_set_priority: bool,
        log: Vec<String>,
    }
    impl SystemControl for FakeSys {
        fn list_processes(&self) -> Vec<(u32, String)> {
            self.procs.clone()
        }
        fn get_priority(&self, pid: u32) -> Result<u32> {
            Ok(*self.prio.get(&pid).unwrap_or(&0x20))
        }
        fn set_priority(&mut self, pid: u32, class: u32) -> Result<()> {
            if self.fail_set_priority {
                bail!("akses ditolak");
            }
            self.log.push(format!("prio {pid} {class:#x}"));
            self.prio.insert(pid, class);
            Ok(())
        }
        fn set_ecoqos(&mut self, pid: u32, on: bool) -> Result<()> {
            self.log.push(format!("eco {pid} {on}"));
            self.eco.insert(pid, on);
            Ok(())
        }
        fn active_plan(&self) -> Result<String> {
            Ok(self.plan.clone())
        }
        fn set_plan(&mut self, guid: &str) -> Result<()> {
            self.log.push(format!("plan {guid}"));
            self.plan = guid.into();
            Ok(())
        }
        fn set_timer(&mut self, ms: Option<f32>) -> Result<()> {
            self.log.push(format!("timer {ms:?}"));
            self.timer = ms;
            Ok(())
        }
    }

    const BALANCED: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";

    fn profile(plan: Option<&str>, timer: Option<f32>) -> Profile {
        Profile {
            game: "game.exe".into(),
            demote: vec!["discord.exe".into(), "chrome.exe".into()],
            power_plan: plan.map(Into::into),
            timer_resolution_ms: timer,
            reapply_interval_s: 2,
        }
    }

    fn sys() -> FakeSys {
        FakeSys {
            procs: vec![(10, "discord.exe".into()), (11, "chrome.exe".into()), (12, "game.exe".into()), (13, "notepad.exe".into())],
            plan: BALANCED.into(),
            ..Default::default()
        }
    }

    fn journal(dir: &tempfile::TempDir) -> Journal {
        Journal::load_or_new(&dir.path().join("state.json")).unwrap()
    }

    #[test]
    fn plan_alias_resolves() {
        assert_eq!(resolve_plan("ultimate").unwrap(), PLAN_ULTIMATE);
        assert_eq!(resolve_plan("High_Performance").unwrap(), PLAN_HIGH_PERFORMANCE);
        assert_eq!(resolve_plan("381B4222-F694-41F0-9685-FF5BB260DF2E").unwrap(), BALANCED);
        assert!(resolve_plan("turbo").is_err());
    }

    #[test]
    fn apply_demotes_only_listed_processes() {
        let d = tempfile::tempdir().unwrap();
        let mut s = sys();
        let mut j = journal(&d);
        let n = apply_once(&profile(None, None), &mut s, &mut j).unwrap();
        assert_eq!(n, 4); // 2 proses × (priority + ecoqos)
        assert_eq!(s.prio.get(&10), Some(&BELOW_NORMAL));
        assert_eq!(s.eco.get(&11), Some(&true));
        assert!(!s.prio.contains_key(&12) && !s.eco.contains_key(&12), "game tidak boleh disentuh");
        assert!(!s.prio.contains_key(&13));
    }

    #[test]
    fn apply_records_before_change() {
        let d = tempfile::tempdir().unwrap();
        let mut s = FakeSys { fail_set_priority: true, ..sys() };
        let mut j = journal(&d);
        assert!(apply_once(&profile(None, None), &mut s, &mut j).is_err());
        let on_disk = Journal::load_or_new(&d.path().join("state.json")).unwrap();
        assert!(matches!(on_disk.changes[0], Change::Priority { pid: 10, old_class: 0x20, .. }));
    }

    #[test]
    fn apply_skips_already_applied_pid() {
        let d = tempfile::tempdir().unwrap();
        let mut s = sys();
        let mut j = journal(&d);
        apply_once(&profile(Some("ultimate"), Some(1.0)), &mut s, &mut j).unwrap();
        let before = s.log.len();
        assert_eq!(apply_once(&profile(Some("ultimate"), Some(1.0)), &mut s, &mut j).unwrap(), 0);
        assert_eq!(s.log.len(), before);
    }

    #[test]
    fn reapply_new_pid_after_restart() {
        let d = tempfile::tempdir().unwrap();
        let mut s = sys();
        let mut j = journal(&d);
        apply_once(&profile(None, None), &mut s, &mut j).unwrap();
        s.procs.retain(|p| p.0 != 10);
        s.procs.push((99, "discord.exe".into()));
        assert_eq!(apply_once(&profile(None, None), &mut s, &mut j).unwrap(), 2);
        assert_eq!(s.prio.get(&99), Some(&BELOW_NORMAL));
    }

    #[test]
    fn revert_reverse_order_and_restores_everything() {
        let d = tempfile::tempdir().unwrap();
        let mut s = sys();
        s.prio.insert(10, 0x8000); // ABOVE_NORMAL sebelumnya
        let mut j = journal(&d);
        apply_once(&profile(Some("high_performance"), Some(1.0)), &mut s, &mut j).unwrap();
        assert_eq!(s.plan, PLAN_HIGH_PERFORMANCE);
        s.log.clear();
        let errs = j.revert_all(&mut s);
        assert!(errs.is_empty(), "{errs:?}");
        assert_eq!(s.prio.get(&10), Some(&0x8000));
        assert_eq!(s.eco.get(&10), Some(&false));
        assert_eq!(s.plan, BALANCED);
        assert_eq!(s.timer, None);
        // urutan terbalik: proses terakhir dulu, plan & timer (yang diterapkan pertama) terakhir
        assert_eq!(s.log.last().unwrap(), &format!("plan {BALANCED}"));
        assert!(!d.path().join("state.json").exists());
    }

    #[test]
    fn revert_ignores_dead_or_reused_pid() {
        let d = tempfile::tempdir().unwrap();
        let mut s = sys();
        let mut j = journal(&d);
        apply_once(&profile(None, None), &mut s, &mut j).unwrap();
        s.procs.retain(|p| p.0 != 10); // discord ditutup
        s.procs.retain(|p| p.0 != 11);
        s.procs.push((11, "other.exe".into())); // PID dipakai ulang proses lain
        s.log.clear();
        assert!(j.revert_all(&mut s).is_empty());
        assert!(s.log.is_empty(), "tidak boleh menyentuh PID mati/dipakai ulang: {:?}", s.log);
    }

    #[test]
    fn journal_survives_restart() {
        let d = tempfile::tempdir().unwrap();
        let mut s = sys();
        {
            let mut j = journal(&d);
            apply_once(&profile(Some("ultimate"), None), &mut s, &mut j).unwrap();
        } // "crash"
        let mut j2 = journal(&d);
        assert_eq!(j2.changes.len(), 5);
        assert!(j2.revert_all(&mut s).is_empty());
        assert_eq!(s.plan, BALANCED);
    }

    #[test]
    fn apply_continues_after_one_process_fails_and_prunes_dead() {
        let d = tempfile::tempdir().unwrap();
        let mut s = FakeSys { fail_set_priority: true, ..sys() };
        let mut j = journal(&d);
        assert!(apply_once(&profile(None, None), &mut s, &mut j).is_err());
        // Both matching processes (10 and 11) had Priority recorded before failure.
        assert_eq!(
            j.changes.iter().filter(|c| matches!(c, Change::Priority { .. })).count(),
            2
        );

        // Now allow priority/ecoqos and drop pid 10 (discord exited).
        s.fail_set_priority = false;
        s.procs.retain(|p| p.0 != 10);
        let n = apply_once(&profile(None, None), &mut s, &mut j).unwrap();
        assert_eq!(n, 1); // EcoQoS applied for surviving pid 11
        assert_eq!(j.changes.len(), 2); // Only Priority + EcoQoS for pid 11 remain
        assert!(j.changes.iter().all(|c| !matches!(c, Change::Priority { pid: 10, .. })));
    }
}
