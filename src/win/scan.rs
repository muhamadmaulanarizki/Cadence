//! Live background process scanner using `sysinfo`.

use crate::profile::RawProc;
use std::time::Duration;
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

pub fn snapshot_processes() -> Vec<RawProc> {
    let kind = ProcessRefreshKind::new()
        .with_cpu()
        .with_memory()
        .with_exe(UpdateKind::OnlyIfNotSet);

    let mut sys = System::new();
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);

    let interval = sysinfo::MINIMUM_CPU_UPDATE_INTERVAL.max(Duration::from_secs(1));
    std::thread::sleep(interval);

    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);

    let n_cpus = std::thread::available_parallelism()
        .map(|n| n.get() as f32)
        .unwrap_or(1.0)
        .max(1.0);

    let sys_root = std::env::var("SystemRoot")
        .unwrap_or_else(|_| r"C:\Windows".to_string())
        .to_ascii_lowercase();

    sys.processes()
        .values()
        .map(|p| {
            let name = p.name().to_string_lossy().into_owned();
            let ram_mb = p.memory() / 1_048_576;
            let cpu_pct = p.cpu_usage() / n_cpus;
            let in_system_dir = match p.exe() {
                None => true,
                Some(path) => path
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .starts_with(&sys_root),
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
