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
    // Baris terakhir bisa terpotong kalau proses dimatikan paksa; lewati baris yang rusak.
    Ok(r.deserialize().flatten().collect())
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
            disk_queue: Some(0.4),
            hard_page_faults_ps: Some(2.0),
        };
        let empty_gpu = TelemetrySample { t_s: 12.5, gpu_clock_mhz: None, gpu_temp_c: None, gpu_power_w: None,
            gpu_util_pct: None, gpu_throttle_bits: None, cpu_perf_limit_pct: None, ac_online: None, ..full.clone() };
        let mut w = TelemetryWriter::create(&p).unwrap();
        w.write(&full).unwrap();
        w.write(&empty_gpu).unwrap();
        drop(w);
        assert_eq!(read_telemetry(&p).unwrap(), vec![full, empty_gpu]);
    }

    #[test]
    fn reads_legacy_17_col_csv_without_disk_queue() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("legacy.csv");
        let csv = "t_s,cpu_p_load_pct,cpu_e_load_pct,cpu_p_mhz_avg,cpu_p_limit_mhz_min,cpu_max_mhz,cpu_perf_limit_pct,gpu_clock_mhz,gpu_temp_c,gpu_power_w,gpu_util_pct,gpu_throttle_bits,ac_online,power_plan,ram_used_mb,page_faults_ps,top_procs\n\
                   10.0,25.0,5.0,4500,4900,4900,100.0,2000,65,80.0,70,0,true,Balanced,8000,100.0,discord.exe:2.0\n";
        std::fs::write(&p, csv).unwrap();
        let rows = read_telemetry(&p).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].disk_queue, None);
        assert_eq!(rows[0].cpu_p_mhz_avg, 4500);
    }
}
