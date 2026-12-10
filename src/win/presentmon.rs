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

/// Download the latest official `PresentMon-*-x64.exe` from GitHub Releases to `dest_exe`.
pub fn download_latest(dest_exe: &Path) -> Result<()> {
    let tmp = dest_exe.with_extension("exe.tmp");
    let _ = std::fs::remove_file(&tmp);
    let tmp_escaped = tmp.display().to_string().replace('\'', "''");
    let script = format!(
        "$ErrorActionPreference = 'Stop'; \
         [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12; \
         $rel = Invoke-RestMethod -Uri 'https://api.github.com/repos/GameTechDev/PresentMon/releases/latest' -Headers @{{'User-Agent'='Cadence'}}; \
         $asset = $rel.assets | Where-Object {{ $_.name -match '^PresentMon-.*-x64\\.exe$' }} | Select-Object -First 1; \
         if (-not $asset) {{ throw 'PresentMon x64 executable asset not found in latest release.' }}; \
         Invoke-WebRequest -Uri $asset.browser_download_url -OutFile '{tmp_escaped}' -Headers @{{'User-Agent'='Cadence'}}"
    );
    let mut cmd = Command::new("powershell.exe");
    apply_no_window(&mut cmd);
    let out = cmd
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &script])
        .output()
        .context("gagal menjalankan PowerShell untuk mengunduh PresentMon")?;
    if !out.status.success() {
        let _ = std::fs::remove_file(&tmp);
        let err = String::from_utf8_lossy(&out.stderr);
        anyhow::bail!("Gagal mengunduh PresentMon: {}", err.trim());
    }
    let len = std::fs::metadata(&tmp).map(|m| m.len()).unwrap_or(0);
    if len < 100_000 {
        let _ = std::fs::remove_file(&tmp);
        anyhow::bail!("File PresentMon yang diunduh tidak valid ({len} bytes)");
    }
    if dest_exe.exists() {
        let _ = std::fs::remove_file(dest_exe);
    }
    std::fs::rename(&tmp, dest_exe).context("gagal memindahkan PresentMon.exe")?;
    Ok(())
}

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
