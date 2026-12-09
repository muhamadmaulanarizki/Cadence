//! Layout folder sesi: `<base>/<YYYYMMDD-HHMMSS>/{frames.csv,telemetry.csv,meta.json,report.html}`.

use crate::model::SessionMeta;
use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};

pub struct SessionDir {
    pub root: PathBuf,
}

impl SessionDir {
    pub fn new_timestamped(base: &Path) -> Result<Self> {
        let name = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
        let root = base.join(name);
        std::fs::create_dir_all(&root).with_context(|| format!("gagal membuat {}", root.display()))?;
        Ok(Self { root })
    }

    pub fn open(path: &Path) -> Result<Self> {
        if !path.join("meta.json").is_file() {
            bail!("{} bukan folder sesi stabil (meta.json tidak ada)", path.display());
        }
        Ok(Self { root: path.to_path_buf() })
    }

    pub fn frames_csv(&self) -> PathBuf {
        self.root.join("frames.csv")
    }
    pub fn telemetry_csv(&self) -> PathBuf {
        self.root.join("telemetry.csv")
    }
    pub fn meta_json(&self) -> PathBuf {
        self.root.join("meta.json")
    }
    pub fn report_html(&self) -> PathBuf {
        self.root.join("report.html")
    }

    pub fn write_meta(&self, meta: &SessionMeta) -> Result<()> {
        std::fs::write(self.meta_json(), serde_json::to_string_pretty(meta)?)?;
        Ok(())
    }

    pub fn read_meta(&self) -> Result<SessionMeta> {
        let text = std::fs::read_to_string(self.meta_json())?;
        serde_json::from_str(&text).context("meta.json rusak")
    }
}

/// Folder sesi default: `sessions` di sebelah stabil.exe (bukan direktori kerja, yang di terminal
/// Administrator biasanya C:\\Windows\\System32).
pub fn default_sessions_dir(exe: &Path) -> PathBuf {
    exe.parent().unwrap_or(Path::new(".")).join("sessions")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sessions_default_next_to_exe() {
        let exe = Path::new("/tools/stabil/stabil.exe");
        assert_eq!(default_sessions_dir(exe), Path::new("/tools/stabil/sessions"));
    }
}
