//! Gabungan semua sumber telemetri Windows menjadi `TelemetrySample` tiap tick.

use super::cpu::{self, parse_pdh_cpu_instance, Topology};
use super::gpu::Gpu;
use super::pdh::{Counter, Query};
use super::system;
use crate::model::TelemetrySample;
use crate::record::{Clock, Sampler};
use std::collections::HashMap;
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
use windows::Win32::System::Power::PROCESSOR_POWER_INFORMATION;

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
    hard_page_faults: Option<Counter>,
    disk_queue: Option<Counter>,
    gpu_3d: Option<Counter>,
    gpu: Gpu,
    sys: System,
    n_logical: usize,
    cpu_name: String,
    ram_total_mb: u64,
    plan_cache: (Option<windows::core::GUID>, String),
    top_procs_cache: String,
    sample_tick: u32,
    pdh_buf: Vec<u64>,
    load_buf: Vec<Option<f64>>,
    pinfo_buf: Vec<PROCESSOR_POWER_INFORMATION>,
}

impl WinSampler {
    pub fn new() -> anyhow::Result<Self> {
        let topo = cpu::topology()?;
        let query = Query::open()?;
        let cpu_time = query.add(r"\Processor Information(*)\% Processor Time");
        let perf_limit = query.add(r"\Processor Information(_Total)\% Performance Limit");
        let hard_page_faults = query.add(r"\Memory\Pages Input/sec");
        let disk_queue = query.add(r"\PhysicalDisk(_Total)\Current Disk Queue Length");
        let gpu = Gpu::new();
        let gpu_3d = if !gpu.is_available() {
            query.add(r"\GPU Engine(*engtype_3D)\Utilization Percentage")
        } else {
            None
        };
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
            hard_page_faults,
            disk_queue,
            gpu_3d,
            gpu,
            sys,
            n_logical,
            cpu_name,
            ram_total_mb: system::memory_mb().1,
            plan_cache: (None, String::new()),
            top_procs_cache: String::new(),
            sample_tick: 0,
            pdh_buf: Vec::new(),
            load_buf: vec![None; n_logical],
            pinfo_buf: Vec::with_capacity(n_logical),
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
        // Sample process CPU usage once per second (every 4 x 250ms ticks) to keep Cadence overhead low.
        let tick = self.sample_tick;
        self.sample_tick = self.sample_tick.wrapping_add(1);
        if !tick.is_multiple_of(4) && !self.top_procs_cache.is_empty() {
            return self.top_procs_cache.clone();
        }
        self.sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::new().with_cpu());
        let n = self.n_logical;
        self.top_procs_cache = aggregate_top_procs(
            self.sys.processes().values().map(|p| (p.name().to_string_lossy(), p.cpu_usage())),
            n,
        );
        self.top_procs_cache.clone()
    }
}

/// Gabungkan penggunaan CPU berdasarkan nama proses lowercase sebelum mengambil 5 teratas.
pub fn aggregate_top_procs<S: AsRef<str>>(
    samples: impl Iterator<Item = (S, f32)>,
    n_logical: usize,
) -> String {
    let n = n_logical.max(1) as f32;
    let mut grouped: HashMap<String, f32> = HashMap::new();
    for (raw_name, raw_cpu) in samples {
        let name = raw_name.as_ref().trim().to_ascii_lowercase();
        if name.is_empty() || name == "system idle process" || name == "idle" {
            continue;
        }
        *grouped.entry(name).or_insert(0.0) += raw_cpu / n;
    }
    let mut v: Vec<(String, f32)> = grouped
        .into_iter()
        .filter(|(_, pct)| *pct > 0.05)
        .collect();
    v.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    v.truncate(5);
    v.iter().map(|(name, p)| format!("{name}:{p:.1}")).collect::<Vec<_>>().join(";")
}

fn avg(vals: impl Iterator<Item = f64>) -> f32 {
    let (sum, n) = vals.fold((0.0, 0usize), |(s, n), v| (s + v, n + 1));
    if n == 0 { 0.0 } else { (sum / n as f64) as f32 }
}

impl Sampler for WinSampler {
    fn sample(&mut self) -> TelemetrySample {
        self.query.collect();
        let t_s = self.clock.now_s();

        self.load_buf.fill(None);
        if let Some(c) = &self.cpu_time {
            let load = &mut self.load_buf;
            c.collect_array(&mut self.pdh_buf, |name, v| {
                if let Some(i) = parse_pdh_cpu_instance(name).filter(|&i| i < load.len()) {
                    load[i] = Some(v);
                }
            });
        }
        let group_load = |idx: &[usize]| avg(idx.iter().filter_map(|&i| self.load_buf.get(i).copied().flatten()));

        let pinfo_ok = cpu::power_info_into(&mut self.pinfo_buf, self.n_logical);
        let pinfo = if pinfo_ok { self.pinfo_buf.as_slice() } else { &[] };
        let mut p_mhz_sum = 0.0f64;
        let mut p_mhz_n = 0usize;
        let mut p_limit_min = u32::MAX;
        for &i in &self.topo.p_logical {
            if let Some(p) = pinfo.get(i) {
                p_mhz_sum += p.CurrentMhz as f64;
                p_mhz_n += 1;
                p_limit_min = p_limit_min.min(p.MhzLimit);
            }
        }
        let cpu_p_mhz_avg = if p_mhz_n == 0 { 0 } else { (p_mhz_sum / p_mhz_n as f64) as u32 };
        let cpu_p_limit_mhz_min = if p_limit_min == u32::MAX { 0 } else { p_limit_min };
        let cpu_max_mhz = pinfo.iter().map(|p| p.MaxMhz).max().unwrap_or(0);

        let gpu = self.gpu.read();
        let gpu_util_pct = gpu.util_pct.or_else(|| {
            let c = self.gpu_3d.as_ref()?;
            let mut sum = 0.0f64;
            let mut any = false;
            c.collect_array(&mut self.pdh_buf, |_, v| {
                sum += v;
                any = true;
            });
            any.then(|| sum.clamp(0.0, 100.0).round() as u32)
        });
        let (ram_used_mb, _) = system::memory_mb();

        TelemetrySample {
            t_s,
            cpu_p_load_pct: group_load(&self.topo.p_logical),
            cpu_e_load_pct: group_load(&self.topo.e_logical),
            cpu_p_mhz_avg,
            cpu_p_limit_mhz_min,
            cpu_max_mhz,
            cpu_perf_limit_pct: self.perf_limit.as_ref().and_then(|c| c.value()).map(|v| v as f32),
            gpu_clock_mhz: gpu.clock_mhz,
            gpu_temp_c: gpu.temp_c,
            gpu_power_w: gpu.power_w,
            gpu_util_pct,
            gpu_throttle_bits: gpu.throttle_bits,
            ac_online: system::ac_online(),
            power_plan: self.power_plan(),
            ram_used_mb,
            page_faults_ps: 0.0,
            top_procs: self.top_procs(),
            disk_queue: self.disk_queue.as_ref().and_then(|c| c.value()).map(|v| v as f32),
            hard_page_faults_ps: Some(self.hard_page_faults.as_ref().and_then(|c| c.value()).unwrap_or(0.0) as f32),
        }
    }

    fn meta_info(&self) -> (String, usize, usize, Option<String>, u64) {
        (self.cpu_name.clone(), self.topo.p_cores, self.topo.e_cores, self.gpu.name(), self.ram_total_mb)
    }
}

#[cfg(test)]
mod tests {
    use super::aggregate_top_procs;

    #[test]
    fn groups_multiprocess_apps_by_name() {
        let samples = vec![
            ("chrome.exe", 40.0),
            ("Chrome.exe", 40.0),
            ("chrome.exe", 40.0),
            ("discord.exe", 48.0),
            ("System Idle Process", 800.0),
        ];
        // 8 logical CPUs: chrome total = 120 / 8 = 15.0%, discord = 48 / 8 = 6.0%
        let out = aggregate_top_procs(samples.into_iter(), 8);
        assert_eq!(out, "chrome.exe:15.0;discord.exe:6.0");
    }
}
