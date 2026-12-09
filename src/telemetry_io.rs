//! Tulis dan baca `telemetry.csv`.

use crate::model::TelemetrySample;
use anyhow::{Context, Result};
use std::fs::File;
use std::path::Path;

pub struct TelemetryWriter {
    w: csv::Writer<File>,
}

impl TelemetryWriter {
    pub fn create(path: &Path) -> Result<Self> {
        let w = csv::Writer::from_path(path).with_context(|| format!("gagal membuat {}", path.display()))?;
        Ok(Self { w })
    }

    /// Menulis satu sampel dan langsung flush, supaya data aman kalau proses dimatikan.
    pub fn write(&mut self, s: &TelemetrySample) -> Result<()> {
        self.w.serialize(s)?;
        self.w.flush()?;
        Ok(())
    }
}

pub fn read_telemetry(path: &Path) -> Result<Vec<TelemetrySample>> {
    let mut r = csv::Reader::from_path(path).with_context(|| format!("gagal membuka {}", path.display()))?;
    let mut out = Vec::new();
    for rec in r.deserialize() {
        // Baris terakhir bisa terpotong kalau proses dimatikan paksa; lewati saja.
        if let Ok(s) = rec {
            out.push(s);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("telemetry.csv");
        let full = TelemetrySample {
            t_s: 12.25,
            cpu_p_load_pct: 40.5,
            cpu_e_load_pct: 10.0,
            cpu_p_mhz_avg: 4500,
            cpu_p_limit_mhz_min: 4900,
            cpu_max_mhz: 4900,
            cpu_perf_limit_pct: Some(100.0),
            gpu_clock_mhz: Some(2100),
            gpu_temp_c: Some(72),
            gpu_power_w: Some(95.5),
            gpu_util_pct: Some(88),
            gpu_throttle_bits: Some(0x4),
            ac_online: Some(true),
            power_plan: "Revision Power Plan".into(),
            ram_used_mb: 9000,
            page_faults_ps: 120.0,
            top_procs: "discord.exe:6.0;chrome.exe:2.5".into(),
        };
        let empty_gpu = TelemetrySample { t_s: 12.5, gpu_clock_mhz: None, gpu_temp_c: None, gpu_power_w: None,
            gpu_util_pct: None, gpu_throttle_bits: None, cpu_perf_limit_pct: None, ac_online: None, ..full.clone() };
        let mut w = TelemetryWriter::create(&p).unwrap();
        w.write(&full).unwrap();
        w.write(&empty_gpu).unwrap();
        drop(w);
        assert_eq!(read_telemetry(&p).unwrap(), vec![full, empty_gpu]);
    }
}
