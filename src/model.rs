//! Tipe data inti yang dipakai lintas modul.

use serde::{Deserialize, Serialize};

/// Satu frame yang dipresentasikan game. `t_s` = detik absolut jam QPC.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub t_s: f64,
    pub frame_ms: f64,
    pub cpu_busy_ms: Option<f64>,
    pub gpu_busy_ms: Option<f64>,
    pub swapchain: String,
    pub process: String,
}

/// Satu sampel telemetri sistem (diambil tiap 250 ms).
/// `top_procs` = "nama.exe:12.5;nama2.exe:3.1" (persen dari total CPU sistem).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct TelemetrySample {
    pub t_s: f64,
    pub cpu_p_load_pct: f32,
    pub cpu_e_load_pct: f32,
    pub cpu_p_mhz_avg: u32,
    pub cpu_p_limit_mhz_min: u32,
    pub cpu_max_mhz: u32,
    pub cpu_perf_limit_pct: Option<f32>,
    pub gpu_clock_mhz: Option<u32>,
    pub gpu_temp_c: Option<u32>,
    pub gpu_power_w: Option<f32>,
    pub gpu_util_pct: Option<u32>,
    pub gpu_throttle_bits: Option<u64>,
    pub ac_online: Option<bool>,
    pub power_plan: String,
    pub ram_used_mb: u64,
    pub page_faults_ps: f32,
    pub top_procs: String,
    #[serde(default)]
    pub disk_queue: Option<f32>,
    #[serde(default)]
    pub hard_page_faults_ps: Option<f32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StutterEvent {
    pub start_s: f64,
    pub end_s: f64,
    pub worst_frame_ms: f64,
    pub frame_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Cause {
    CpuThermal,
    GpuThermal,
    GpuPower,
    OnBattery,
    BackgroundProc(String),
    MemoryPressure,
    DiskIo,
    CpuBound,
    GpuBound,
    Unknown,
}

impl Cause {
    pub fn label(&self) -> String {
        match self {
            Cause::CpuThermal => "CPU_THERMAL".into(),
            Cause::GpuThermal => "GPU_THERMAL".into(),
            Cause::GpuPower => "GPU_POWER".into(),
            Cause::OnBattery => "ON_BATTERY".into(),
            Cause::BackgroundProc(name) => format!("BACKGROUND_PROC {name}"),
            Cause::MemoryPressure => "MEMORY_PRESSURE".into(),
            Cause::DiskIo => "DISK_IO".into(),
            Cause::CpuBound => "CPU_BOUND".into(),
            Cause::GpuBound => "GPU_BOUND".into(),
            Cause::Unknown => "UNKNOWN".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionMeta {
    pub process: String,
    pub target_fps: Option<u32>,
    pub started: String,
    pub ended_by: String,
    pub cpu_name: String,
    pub p_cores: usize,
    pub e_cores: usize,
    pub gpu_name: Option<String>,
    pub ram_total_mb: u64,
    pub qpc_freq: f64,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub stabilized: Option<bool>,
    #[serde(default)]
    pub power_plan: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cause_labels() {
        assert_eq!(
            Cause::BackgroundProc("discord.exe".into()).label(),
            "BACKGROUND_PROC discord.exe"
        );
        assert_eq!(Cause::CpuThermal.label(), "CPU_THERMAL");
        assert_eq!(Cause::GpuThermal.label(), "GPU_THERMAL");
        assert_eq!(Cause::GpuPower.label(), "GPU_POWER");
        assert_eq!(Cause::OnBattery.label(), "ON_BATTERY");
        assert_eq!(Cause::CpuBound.label(), "CPU_BOUND");
        assert_eq!(Cause::MemoryPressure.label(), "MEMORY_PRESSURE");
        assert_eq!(Cause::DiskIo.label(), "DISK_IO");
        assert_eq!(Cause::GpuBound.label(), "GPU_BOUND");
        assert_eq!(Cause::Unknown.label(), "UNKNOWN");
    }
}
