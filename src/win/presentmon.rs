//! Menjalankan PresentMon console (rilis resmi GameTechDev) sebagai subprocess.
//! PresentMon membaca event ETW; tidak menyentuh memori atau proses game.

use crate::record::{FrameSource, ProcessProbe};
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn apply_no_window(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

pub const SESSION_NAME: &str = "stabil";
pub const RELEASES_URL: &str = "https://github.com/GameTechDev/PresentMon/releases";

pub struct PresentMon {
    exe: PathBuf,
    child: Option<Child>,
}

impl PresentMon {
    pub fn new(exe: PathBuf) -> Self {
        Self { exe, child: None }
    }
}

/// Argumen PresentMon untuk merekam satu proses ke CSV dengan waktu QPC.
pub fn capture_args(process: &str, out_csv: &Path) -> Vec<String> {
    vec![
        "--process_name".into(),
        process.into(),
        "--output_file".into(),
        out_csv.display().to_string(),
        "--qpc_time".into(),
        "--session_name".into(),
        SESSION_NAME.into(),
        "--stop_existing_session".into(),
        "--terminate_on_proc_exit".into(),
        "--no_console_stats".into(),
    ]
}

impl FrameSource for PresentMon {
    fn start(&mut self, process: &str, out_csv: &Path) -> Result<()> {
        let log = std::fs::File::create(out_csv.with_file_name("presentmon.log"))?;
        let mut cmd = Command::new(&self.exe);
        apply_no_window(&mut cmd);
        let child = cmd
            .args(capture_args(process, out_csv))
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()
            .with_context(|| format!("gagal menjalankan {}", self.exe.display()))?;
        self.child = Some(child);
        Ok(())
    }

    fn is_running(&mut self) -> bool {
        matches!(self.child.as_mut().map(|c| c.try_wait()), Some(Ok(None)))
    }

    fn stop(&mut self) -> Result<()> {
        let Some(mut child) = self.child.take() else { return Ok(()) };
        if child.try_wait()?.is_some() {
            return Ok(());
        }
        // Hentikan sesi ETW dengan rapi supaya PresentMon menutup CSV-nya.
        let mut stop_cmd = Command::new(&self.exe);
        apply_no_window(&mut stop_cmd);
        let _ = stop_cmd
            .args(["--session_name", SESSION_NAME, "--terminate_existing_session"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if child.try_wait()?.is_some() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        child.kill()?;
        child.wait()?;
        Ok(())
    }
}

pub struct SysProbe {
    sys: System,
}

impl Default for SysProbe {
    fn default() -> Self {
        Self::new()
    }
}

impl SysProbe {
    pub fn new() -> Self {
        Self { sys: System::new() }
    }
}

impl ProcessProbe for SysProbe {
    fn is_running(&mut self, process: &str) -> bool {
        self.sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::new());
        self.sys
            .processes()
            .values()
            .any(|p| p.name().to_string_lossy().eq_ignore_ascii_case(process))
    }
}
