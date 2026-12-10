//! Log teks append-only untuk sesi Stabilize (`stabilize.log` di samping `state.json`).
//! Menjawab "apakah stabilize benar-benar jalan waktu main?": kapan mulai/berhenti, kapan game
//! terdeteksi, proses apa yang di-demote, dan peringatan. Gagal menulis log tidak pernah
//! menghentikan apply.

use crate::apply::Change;
use crate::profile::Profile;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Di atas ukuran ini file lama dipindah ke `stabilize.log.old` saat log dibuka.
const MAX_BYTES: u64 = 1_048_576;

pub fn default_path(state_path: &Path) -> PathBuf {
    state_path.with_file_name("stabilize.log")
}

/// Baca `max_lines` baris terakhir dari `stabilize.log` (aman jika file belum ada).
pub fn tail_lines(path: &Path, max_lines: usize) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut lines: Vec<String> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(ToString::to_string)
        .collect();
    if lines.len() > max_lines {
        lines.drain(..lines.len() - max_lines);
    }
    lines
}

pub struct ApplyLog {
    file: Option<File>,
    seen: usize,
    game_pid: Option<u32>,
    last_warning: Option<String>,
    started: Instant,
}

impl ApplyLog {
    pub fn open(path: &Path) -> Self {
        if std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_BYTES) {
            let _ = std::fs::rename(path, path.with_extension("log.old"));
        }
        let file = OpenOptions::new().create(true).append(true).open(path).ok();
        Self { file, seen: 0, game_pid: None, last_warning: None, started: Instant::now() }
    }

    pub fn line(&mut self, msg: &str) {
        if let Some(f) = &mut self.file {
            let ts = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
            let _ = writeln!(f, "{ts}  {msg}");
        }
    }

    pub fn started(&mut self, p: &Profile) {
        let timer = p.timer_resolution_ms.map_or_else(|| "off".to_string(), |m| format!("{m} ms"));
        self.line(&format!(
            "stabilize started: game={}, demote list={} app(s), power_plan={}, timer={timer}",
            p.game,
            p.demote.len(),
            p.power_plan.as_deref().unwrap_or("unchanged"),
        ));
    }

    pub fn leftovers(&mut self, count: usize, errors: &[String]) {
        self.line(&format!(
            "reverted {count} leftover change(s) from a previous session, {} error(s)",
            errors.len()
        ));
        for e in errors {
            self.line(&format!("revert error: {e}"));
        }
    }

    /// Peringatan yang sama berturut-turut (mis. tiap reapply 2 detik) hanya ditulis sekali.
    pub fn warn(&mut self, msg: &str) {
        if self.last_warning.as_deref() != Some(msg) {
            self.line(&format!("WARNING: {msg}"));
            self.last_warning = Some(msg.to_string());
        }
    }

    /// Mulai menghitung perubahan baru dari isi jurnal sekarang.
    pub fn mark_seen(&mut self, changes: &[Change]) {
        self.seen = changes.len();
    }

    /// Tulis perubahan jurnal yang belum pernah dicatat.
    pub fn new_changes(&mut self, changes: &[Change]) {
        let start = self.seen.min(changes.len());
        let lines: Vec<String> = changes[start..].iter().filter_map(describe_change).collect();
        self.seen = changes.len();
        for l in lines {
            self.line(&l);
        }
    }

    /// `procs` = (pid, nama exe lowercase), seperti `SystemControl::list_processes`.
    pub fn track_game(&mut self, procs: &[(u32, String)], game: &str) {
        let (pid, msg) = game_transition(self.game_pid, procs, game);
        self.game_pid = pid;
        if let Some(m) = msg {
            self.line(&m);
        }
    }

    pub fn stopped(&mut self, reverted: usize, errors: &[String]) {
        let mins = self.started.elapsed().as_secs_f64() / 60.0;
        self.line(&format!(
            "stabilize stopped after {mins:.1} min: reverted {reverted} change(s), {} error(s)",
            errors.len()
        ));
        for e in errors {
            self.line(&format!("revert error: {e}"));
        }
    }
}

pub fn describe_change(c: &Change) -> Option<String> {
    match c {
        Change::Priority { pid, name, .. } => Some(format!("demoted {name} (pid {pid}): Below Normal + EcoQoS")),
        // Selalu berpasangan dengan Priority di atas.
        Change::EcoQos { .. } => None,
        Change::PowerPlan { old_guid } => Some(format!("power plan switched (previous: {old_guid})")),
        Change::TimerResolution => Some("timer resolution raised".into()),
    }
}

/// Return (pid game sekarang, pesan kalau statusnya berubah).
pub fn game_transition(prev: Option<u32>, procs: &[(u32, String)], game: &str) -> (Option<u32>, Option<String>) {
    let g = game.trim().to_ascii_lowercase();
    let now = procs.iter().find(|(_, n)| *n == g).map(|(p, _)| *p);
    let msg = match (prev, now) {
        (None, Some(p)) => Some(format!("game detected: {game} (pid {p})")),
        (Some(_), None) => Some(format!("game exited: {game}")),
        (Some(a), Some(b)) if a != b => Some(format!("game restarted: {game} (pid {b})")),
        _ => None,
    };
    (now, msg)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAME: &str = "VALORANT-Win64-Shipping.exe";

    fn procs(list: &[(u32, &str)]) -> Vec<(u32, String)> {
        list.iter().map(|(p, n)| (*p, n.to_string())).collect()
    }

    #[test]
    fn game_transitions() {
        let none = procs(&[(1, "discord.exe")]);
        let g10 = procs(&[(10, "valorant-win64-shipping.exe")]);
        let g20 = procs(&[(20, "valorant-win64-shipping.exe")]);

        assert_eq!(game_transition(None, &none, GAME), (None, None));
        let (pid, msg) = game_transition(None, &g10, GAME);
        assert_eq!(pid, Some(10));
        assert!(msg.unwrap().starts_with("game detected"));
        assert_eq!(game_transition(Some(10), &g10, GAME), (Some(10), None));
        assert!(game_transition(Some(10), &g20, GAME).1.unwrap().starts_with("game restarted"));
        assert!(game_transition(Some(10), &none, GAME).1.unwrap().starts_with("game exited"));
    }

    #[test]
    fn describes_changes_without_ecoqos_duplicates() {
        let p = Change::Priority { pid: 7, name: "discord.exe".into(), old_class: 0x20 };
        let e = Change::EcoQos { pid: 7, name: "discord.exe".into() };
        assert_eq!(describe_change(&p).unwrap(), "demoted discord.exe (pid 7): Below Normal + EcoQoS");
        assert_eq!(describe_change(&e), None);
    }

    #[test]
    fn writes_only_new_changes_and_dedupes_warnings() {
        let dir = std::env::temp_dir().join(format!("stabil-applylog-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("stabilize.log");
        let _ = std::fs::remove_file(&path);

        let mut changes = vec![Change::PowerPlan { old_guid: "old".into() }];
        let mut log = ApplyLog::open(&path);
        log.mark_seen(&changes); // leftover from before: not logged
        changes.push(Change::Priority { pid: 1, name: "chrome.exe".into(), old_class: 0x20 });
        changes.push(Change::EcoQos { pid: 1, name: "chrome.exe".into() });
        log.new_changes(&changes);
        log.new_changes(&changes); // nothing new
        log.warn("access denied");
        log.warn("access denied");
        log.stopped(3, &[]);
        drop(log);

        let text = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(text.matches("demoted chrome.exe").count(), 1);
        assert!(!text.contains("power plan switched"));
        assert_eq!(text.matches("WARNING: access denied").count(), 1);
        assert!(text.contains("reverted 3 change(s), 0 error(s)"));
    }
}
