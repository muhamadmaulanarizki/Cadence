//! Gabungan semua sumber telemetri Windows menjadi `TelemetrySample` tiap tick.

use super::cpu::{self, parse_pdh_cpu_instance, Topology};
use super::gpu::Gpu;
use super::pdh::{Counter, Query};
use super::system;
use crate::model::TelemetrySample;
use crate::record::{Clock, Sampler};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};

pub struct QpcClock {
    freq: f64,
}

impl Default for QpcClock {
    fn default() -> Self {
        Self::new()
    }
}

impl QpcClock {
    pub fn new() -> Self {
        Self { freq: system::qpc_freq() }
    }
}

impl Clock for QpcClock {
    fn now_s(&self) -> f64 {
        system::qpc_now_s(self.freq)
    }
    fn qpc_freq(&self) -> f64 {
        self.freq
    }
}

pub struct WinSampler {
    clock: QpcClock,
    topo: Topology,
    query: Query,
    cpu_time: Option<Counter>,
    perf_limit: Option<Counter>,
    page_faults: Option<Counter>,
    gpu: Gpu,
    sys: System,
    n_logical: usize,
    cpu_name: String,
    ram_total_mb: u64,
    plan_cache: (Option<windows::core::GUID>, String),
}

impl WinSampler {
    pub fn new() -> anyhow::Result<Self> {
        let topo = cpu::topology()?;
        let query = Query::open()?;
        let cpu_time = query.add(r"\Processor Information(*)\% Processor Time");
        let perf_limit = query.add(r"\Processor Information(_Total)\% Performance Limit");
        let page_faults = query.add(r"\Memory\Page Faults/sec");
        query.collect(); // counter berbasis selisih butuh sampel awal
        let mut sys = System::new();
        sys.refresh_cpu_all();
        sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::new().with_cpu());
        let cpu_name = sys.cpus().first().map(|c| c.brand().trim().to_string()).unwrap_or_default();
        let n_logical = topo.classes.len().max(sys.cpus().len()).max(1);
        Ok(Self {
            clock: QpcClock::new(),
            topo,
            query,
            cpu_time,
            perf_limit,
            page_faults,
            gpu: Gpu::new(),
            sys,
            n_logical,
            cpu_name,
            ram_total_mb: system::memory_mb().1,
            plan_cache: (None, String::new()),
        })
    }

    fn power_plan(&mut self) -> String {
        let g = system::active_plan_guid();
        if g != self.plan_cache.0 {
            self.plan_cache = (g, g.map(|g| system::plan_name(&g)).unwrap_or_default());
        }
        self.plan_cache.1.clone()
    }

    fn top_procs(&mut self) -> String {
        self.sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::new().with_cpu());
        let n = self.n_logical as f32;
        let mut v: Vec<(String, f32)> = self
            .sys
            .processes()
            .values()
            .map(|p| (p.name().to_string_lossy().to_ascii_lowercase(), p.cpu_usage() / n))
            .filter(|(name, pct)| *pct > 0.05 && name != "system idle process" && name != "idle")
            .collect();
        v.sort_by(|a, b| b.1.total_cmp(&a.1));
        v.truncate(5);
        v.iter().map(|(n, p)| format!("{n}:{p:.1}")).collect::<Vec<_>>().join(";")
    }
}

fn avg(vals: impl Iterator<Item = f64>) -> f32 {
    let (sum, n) = vals.fold((0.0, 0usize), |(s, n), v| (s + v, n + 1));
    if n == 0 { 0.0 } else { (sum / n as f64) as f32 }
}

impl Sampler for WinSampler {
    fn sample(&mut self) -> TelemetrySample {
        self.query.collect();
        let t_s = self.clock.now_s();

        let mut load = vec![None; self.n_logical];
        if let Some(c) = &self.cpu_time {
            for (name, v) in c.array() {
                if let Some(i) = parse_pdh_cpu_instance(&name).filter(|&i| i < load.len()) {
                    load[i] = Some(v);
                }
            }
        }
        let group_load = |idx: &[usize]| avg(idx.iter().filter_map(|&i| load.get(i).copied().flatten()));

        let pinfo = cpu::power_info(self.n_logical);
        let p_info: Vec<_> = self.topo.p_logical.iter().filter_map(|&i| pinfo.get(i)).collect();
        let gpu = self.gpu.read();
        let (ram_used_mb, _) = system::memory_mb();

        TelemetrySample {
            t_s,
            cpu_p_load_pct: group_load(&self.topo.p_logical),
            cpu_e_load_pct: group_load(&self.topo.e_logical),
            cpu_p_mhz_avg: avg(p_info.iter().map(|p| p.CurrentMhz as f64)) as u32,
            cpu_p_limit_mhz_min: p_info.iter().map(|p| p.MhzLimit).min().unwrap_or(0),
            cpu_max_mhz: pinfo.iter().map(|p| p.MaxMhz).max().unwrap_or(0),
            cpu_perf_limit_pct: self.perf_limit.as_ref().and_then(|c| c.value()).map(|v| v as f32),
            gpu_clock_mhz: gpu.clock_mhz,
            gpu_temp_c: gpu.temp_c,
            gpu_power_w: gpu.power_w,
            gpu_util_pct: gpu.util_pct,
            gpu_throttle_bits: gpu.throttle_bits,
            ac_online: system::ac_online(),
            power_plan: self.power_plan(),
            ram_used_mb,
            page_faults_ps: self.page_faults.as_ref().and_then(|c| c.value()).unwrap_or(0.0) as f32,
            top_procs: self.top_procs(),
        }
    }

    fn meta_info(&self) -> (String, usize, usize, Option<String>, u64) {
        (self.cpu_name.clone(), self.topo.p_cores, self.topo.e_cores, self.gpu.name(), self.ram_total_mb)
    }
}
