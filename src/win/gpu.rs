//! Telemetri GPU NVIDIA lewat NVML (nvml.dll dari driver). Kalau tidak tersedia, semua nilai None.

use nvml_wrapper::enum_wrappers::device::{Clock, TemperatureSensor};
use nvml_wrapper::Nvml;

#[derive(Default)]
pub struct GpuReading {
    pub clock_mhz: Option<u32>,
    pub temp_c: Option<u32>,
    pub power_w: Option<f32>,
    pub util_pct: Option<u32>,
    pub throttle_bits: Option<u64>,
}

pub struct Gpu {
    nvml: Option<Nvml>,
}

impl Default for Gpu {
    fn default() -> Self {
        Self::new()
    }
}

impl Gpu {
    pub fn new() -> Self {
        let nvml = match Nvml::init() {
            Ok(n) if n.device_by_index(0).is_ok() => Some(n),
            Ok(_) => None,
            Err(e) => {
                eprintln!("Info: NVML tidak tersedia ({e}); data GPU tidak direkam.");
                None
            }
        };
        Self { nvml }
    }

    pub fn is_available(&self) -> bool {
        self.nvml.is_some()
    }

    pub fn name(&self) -> Option<String> {
        self.nvml.as_ref()?.device_by_index(0).ok()?.name().ok()
    }

    pub fn read(&self) -> GpuReading {
        let Some(nvml) = &self.nvml else { return GpuReading::default() };
        let Ok(d) = nvml.device_by_index(0) else { return GpuReading::default() };
        GpuReading {
            clock_mhz: d.clock_info(Clock::Graphics).ok(),
            temp_c: d.temperature(TemperatureSensor::Gpu).ok(),
            power_w: d.power_usage().ok().map(|mw| mw as f32 / 1000.0),
            util_pct: d.utilization_rates().ok().map(|u| u.gpu),
            throttle_bits: d.current_throttle_reasons().ok().map(|r| r.bits()),
        }
    }
}
