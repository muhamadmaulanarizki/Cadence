//! Live background process scanner using `sysinfo`.

use crate::profile::RawProc;
use std::time::Duration;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

pub fn snapshot_processes() -> Vec<RawProc> {
    let kind = ProcessRefreshKind::new()
        .with_cpu()
        .with_memory()
        .with_exe(UpdateKind::OnlyIfNotSet);

    let mut sys = System::new();
    // First pass only needs a CPU baseline; exe/memory are read on the second pass.
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::new().with_cpu());

    let interval = sysinfo::MINIMUM_CPU_UPDATE_INTERVAL.max(Duration::from_secs(1));
    std::thread::sleep(interval);

    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);

    let n_cpus = std::thread::available_parallelism()
        .map(|n| n.get() as f32)
        .unwrap_or(1.0)
        .max(1.0);

    let sys_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
    let services_session = Some(Pid::from(0));

    sys.processes()
        .values()
        .map(|p| {
            let name = p.name().to_string_lossy().into_owned();
            let ram_mb = p.memory() / 1_048_576;
            let cpu_pct = p.cpu_usage() / n_cpus;
            // Services run in session 0 (VPN, updaters, vendor services); never suggest them.
            let in_system_dir = p.session_id() == services_session
                || match p.exe() {
                    None => true,
                    Some(path) => is_under_dir(&path.to_string_lossy(), &sys_root),
                };
            RawProc {
                name,
                ram_mb,
                cpu_pct,
                in_system_dir,
            }
        })
        .collect()
}

/// Case-insensitive "is `path` inside directory `dir`", matching whole path segments,
/// so `C:\Windows.old\x.exe` is not treated as inside `C:\Windows`.
fn is_under_dir(path: &str, dir: &str) -> bool {
    let dir = dir.trim_end_matches(['\\', '/']).to_ascii_lowercase();
    path.to_ascii_lowercase()
        .strip_prefix(&dir)
        .is_some_and(|rest| rest.starts_with(['\\', '/']))
}

#[cfg(test)]
mod tests {
    use super::is_under_dir;

    #[test]
    fn under_dir_matches_whole_segments() {
        assert!(is_under_dir(r"C:\Windows\System32\svchost.exe", r"C:\Windows"));
        assert!(is_under_dir(r"c:\windows\explorer.exe", r"C:\WINDOWS\"));
        assert!(!is_under_dir(r"C:\Windows.old\app.exe", r"C:\Windows"));
        assert!(!is_under_dir(r"C:\WindowsApps\app.exe", r"C:\Windows"));
        assert!(!is_under_dir(r"C:\Program Files\Discord\discord.exe", r"C:\Windows"));
    }
}
