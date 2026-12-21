//! Pelabelan penyebab untuk tiap event stutter, berdasarkan telemetri ±1 detik di sekitarnya.

use crate::model::{Cause, Frame, StutterEvent, TelemetrySample};

pub const WINDOW_S: f64 = 1.0;
pub const CPU_LIMIT_RATIO: f64 = 0.95;
pub const PERF_LIMIT_PCT: f32 = 95.0;
pub const BG_PCT: f32 = 10.0;
pub const DISCORD_PCT: f32 = 5.0;
pub const BOUND_RATIO: f64 = 0.9;
pub const PAGE_FAULTS_HIGH: f32 = 5000.0;
pub const HARD_PAGE_FAULTS_HIGH: f32 = 100.0;
pub const RAM_HIGH_PCT: f64 = 92.0;
pub const DISK_QUEUE_HIGH: f32 = 2.0;

// Bit alasan throttle NVML (nvmlClocksEventReason*).
pub const NV_SW_POWER_CAP: u64 = 0x04;
pub const NV_SW_THERMAL: u64 = 0x20;
pub const NV_HW_THERMAL: u64 = 0x40;
pub const NV_HW_POWER_BRAKE: u64 = 0x80;

/// Parsing "nama.exe:12.5;nama2.exe:3.1" → [(nama lowercase, persen)].
pub fn parse_top_procs(s: &str) -> Vec<(String, f32)> {
    s.split(';')
        .filter_map(|item| {
            let (name, pct) = item.rsplit_once(':')?;
            Some((name.trim().to_ascii_lowercase(), pct.trim().parse().ok()?))
        })
        .collect()
}

pub fn classify(ev: &StutterEvent, frames: &[Frame], telem: &[TelemetrySample], game_process: &str) -> Vec<Cause> {
    classify_with_ram(ev, frames, telem, game_process, 0)
}

pub fn classify_with_ram(
    ev: &StutterEvent,
    frames: &[Frame],
    telem: &[TelemetrySample],
    game_process: &str,
    ram_total_mb: u64,
) -> Vec<Cause> {
    let lo = ev.start_s - WINDOW_S;
    let hi = ev.end_s + WINDOW_S;
    let t_start = telem.partition_point(|s| s.t_s < lo);
    let t_end = telem.partition_point(|s| s.t_s <= hi);
    let near = &telem[t_start..t_end];
    let bits = |mask: u64| near.iter().any(|s| s.gpu_throttle_bits.is_some_and(|b| b & mask != 0));

    let mut causes = Vec::new();
    if near.iter().any(|s| {
        (s.cpu_max_mhz > 0 && (s.cpu_p_limit_mhz_min as f64) < CPU_LIMIT_RATIO * s.cpu_max_mhz as f64)
            || s.cpu_perf_limit_pct.is_some_and(|p| p < PERF_LIMIT_PCT)
    }) {
        causes.push(Cause::CpuThermal);
    }
    if bits(NV_SW_THERMAL | NV_HW_THERMAL) {
        causes.push(Cause::GpuThermal);
    }
    if bits(NV_SW_POWER_CAP | NV_HW_POWER_BRAKE) {
        causes.push(Cause::GpuPower);
    }
    if near.iter().any(|s| s.ac_online == Some(false)) {
        causes.push(Cause::OnBattery);
    }
    let game = game_process.to_ascii_lowercase();
    for s in near {
        for (name, pct) in parse_top_procs(&s.top_procs) {
            if crate::profile::is_protected(&name, &game) {
                continue;
            }
            let threshold = if name == "discord.exe" { DISCORD_PCT } else { BG_PCT };
            let cause = Cause::BackgroundProc(name.clone());
            if pct >= threshold && !causes.contains(&cause) {
                causes.push(cause);
            }
        }
    }
    if near.iter().any(|s| {
        s.hard_page_faults_ps.is_some_and(|p| p >= HARD_PAGE_FAULTS_HIGH)
            || (ram_total_mb > 0 && (s.ram_used_mb as f64 / ram_total_mb as f64) * 100.0 >= RAM_HIGH_PCT)
    }) {
        causes.push(Cause::MemoryPressure);
    }
    if near.iter().any(|s| s.disk_queue.is_some_and(|q| q >= DISK_QUEUE_HIGH)) {
        causes.push(Cause::DiskIo);
    }

    if causes.is_empty() {
        let f_start = frames.partition_point(|f| f.t_s < ev.start_s);
        let f_end = frames.partition_point(|f| f.t_s <= ev.end_s);
        let in_ev = &frames[f_start..f_end];
        let bound = |busy: fn(&Frame) -> Option<f64>| {
            in_ev.iter().any(|f| busy(f).is_some_and(|b| b >= BOUND_RATIO * f.frame_ms))
        };
        if bound(|f| f.gpu_busy_ms) {
            causes.push(Cause::GpuBound);
        } else if bound(|f| f.cpu_busy_ms) {
            causes.push(Cause::CpuBound);
        }
    }
    if causes.is_empty() {
        causes.push(Cause::Unknown);
    }
    causes
}

/// Saran aksi singkat berdasarkan label penyebab stutter.
pub fn recommendation(label: &str) -> &'static str {
    if label == "CPU_THERMAL" {
        "Perbaiki pendinginan laptop / bersihkan kipas / aktifkan mode Performance."
    } else if label == "GPU_THERMAL" {
        "Suhu GPU tinggi; bersihkan ventilasi atau turunkan batas grafis."
    } else if label == "GPU_POWER" {
        "GPU menyentuh batas daya; pastikan charger tercolok dan Power Plan di High/Ultimate."
    } else if label == "ON_BATTERY" {
        "Laptop berjalan di baterai; colokkan charger untuk performa penuh."
    } else if label.starts_with("BACKGROUND_PROC ") {
        "Tambahkan proses ini ke daftar demote EcoQoS atau matikan hardware acceleration / overlay-nya."
    } else if label == "MEMORY_PRESSURE" {
        "RAM hampir penuh atau paging tinggi; tutup aplikasi berat (browser/IDE) sebelum bermain."
    } else if label == "DISK_IO" {
        "Antrean disk tinggi saat stutter; jeda download/update/backup atau demote aplikasi sync."
    } else if label == "GPU_BOUND" {
        "GPU mencapai batas kapasitas; turunkan resolusi render atau kualitas bayangan/efek."
    } else if label == "CPU_BOUND" {
        "Beban CPU frame penuh; kurangi efek CPU-heavy atau batasi FPS agar frame pacing rata."
    } else {
        "Tidak ada bottleneck telemetri langsung (kemungkinan shader compilation atau spike jaringan)."
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAME: &str = "VALORANT-Win64-Shipping.exe";

    fn ev() -> StutterEvent {
        StutterEvent { start_s: 10.0, end_s: 10.1, worst_frame_ms: 20.0, frame_count: 1 }
    }

    fn sample(t: f64, f: impl FnOnce(&mut TelemetrySample)) -> TelemetrySample {
        let mut s = TelemetrySample {
            t_s: t,
            cpu_p_mhz_avg: 4800,
            cpu_p_limit_mhz_min: 4900,
            cpu_max_mhz: 4900,
            cpu_perf_limit_pct: Some(100.0),
            gpu_throttle_bits: Some(0),
            ac_online: Some(true),
            ..Default::default()
        };
        f(&mut s);
        s
    }

    fn frame(t: f64, ms: f64, cpu: Option<f64>, gpu: Option<f64>) -> Frame {
        Frame { t_s: t, frame_ms: ms, cpu_busy_ms: cpu, gpu_busy_ms: gpu, swapchain: "a".into(), process: GAME.into() }
    }

    #[test]
    fn neutral_is_unknown() {
        assert_eq!(classify(&ev(), &[], &[sample(10.0, |_| {})], GAME), vec![Cause::Unknown]);
    }

    #[test]
    fn thermal_cpu() {
        let t = [sample(10.0, |s| s.cpu_p_limit_mhz_min = 3000)];
        assert_eq!(classify(&ev(), &[], &t, GAME), vec![Cause::CpuThermal]);
    }

    #[test]
    fn perf_limit_counter_cpu() {
        let t = [sample(10.5, |s| s.cpu_perf_limit_pct = Some(80.0))];
        assert_eq!(classify(&ev(), &[], &t, GAME), vec![Cause::CpuThermal]);
    }

    #[test]
    fn gpu_power_bit() {
        let t = [sample(10.0, |s| s.gpu_throttle_bits = Some(NV_SW_POWER_CAP))];
        assert_eq!(classify(&ev(), &[], &t, GAME), vec![Cause::GpuPower]);
    }

    #[test]
    fn gpu_thermal_bit() {
        let t = [sample(10.0, |s| s.gpu_throttle_bits = Some(NV_HW_THERMAL))];
        assert_eq!(classify(&ev(), &[], &t, GAME), vec![Cause::GpuThermal]);
    }

    #[test]
    fn on_battery() {
        let t = [sample(10.0, |s| s.ac_online = Some(false))];
        assert_eq!(classify(&ev(), &[], &t, GAME), vec![Cause::OnBattery]);
    }

    #[test]
    fn discord_threshold() {
        let t = [sample(10.0, |s| s.top_procs = "Discord.exe:6.0;chrome.exe:4.0".into())];
        assert_eq!(classify(&ev(), &[], &t, GAME), vec![Cause::BackgroundProc("discord.exe".into())]);
    }

    #[test]
    fn background_dedup_and_threshold() {
        let t = [
            sample(9.5, |s| s.top_procs = "updater.exe:12.0;discord.exe:4.0".into()),
            sample(10.0, |s| s.top_procs = "updater.exe:15.0".into()),
        ];
        assert_eq!(classify(&ev(), &[], &t, GAME), vec![Cause::BackgroundProc("updater.exe".into())]);
    }

    #[test]
    fn game_not_background() {
        let t = [sample(10.0, |s| s.top_procs = format!("{GAME}:40"))];
        assert_eq!(classify(&ev(), &[], &t, GAME), vec![Cause::Unknown]);
    }

    #[test]
    fn gpu_bound_from_frames() {
        let f = [frame(10.05, 20.0, Some(5.0), Some(19.0))];
        assert_eq!(classify(&ev(), &f, &[sample(10.0, |_| {})], GAME), vec![Cause::GpuBound]);
    }

    #[test]
    fn cpu_bound_from_frames() {
        let f = [frame(10.05, 20.0, Some(19.5), Some(4.0))];
        assert_eq!(classify(&ev(), &f, &[sample(10.0, |_| {})], GAME), vec![Cause::CpuBound]);
    }

    #[test]
    fn bound_not_added_when_specific_cause() {
        let f = [frame(10.05, 20.0, Some(19.5), Some(4.0))];
        let t = [sample(10.0, |s| s.ac_online = Some(false))];
        assert_eq!(classify(&ev(), &f, &t, GAME), vec![Cause::OnBattery]);
    }

    #[test]
    fn gpu_missing_yields_no_gpu_cause() {
        let t = [sample(10.0, |s| s.gpu_throttle_bits = None)];
        let f = [frame(10.05, 20.0, None, None)];
        assert_eq!(classify(&ev(), &f, &t, GAME), vec![Cause::Unknown]);
    }

    #[test]
    fn outside_window_ignored() {
        let t = [sample(11.6, |s| s.cpu_p_limit_mhz_min = 3000)];
        assert_eq!(classify(&ev(), &[], &t, GAME), vec![Cause::Unknown]);
    }

    #[test]
    fn multiple_causes_in_rule_order() {
        let t = [sample(10.0, |s| {
            s.ac_online = Some(false);
            s.cpu_p_limit_mhz_min = 3000;
        })];
        assert_eq!(classify(&ev(), &[], &t, GAME), vec![Cause::CpuThermal, Cause::OnBattery]);
    }

    #[test]
    fn memory_pressure_from_page_faults_and_ram() {
        // High soft page_faults_ps alone should NOT falsely trigger MEMORY_PRESSURE when RAM is plentiful.
        let soft_only = [sample(10.0, |s| {
            s.page_faults_ps = 50_000.0;
            s.ram_used_mb = 10_000;
        })];
        assert_eq!(classify_with_ram(&ev(), &[], &soft_only, GAME, 20_000), vec![Cause::Unknown]);

        let t = [sample(10.0, |s| s.hard_page_faults_ps = Some(150.0))];
        assert_eq!(classify(&ev(), &[], &t, GAME), vec![Cause::MemoryPressure]);

        let t2 = [sample(10.0, |s| s.ram_used_mb = 15_500)];
        assert_eq!(classify_with_ram(&ev(), &[], &t2, GAME, 16_000), vec![Cause::MemoryPressure]);
    }

    #[test]
    fn protected_procs_ignored_in_background_cause() {
        let t = [sample(10.0, |s| {
            s.top_procs = "vgc.exe:20.0;system:15.0;cadence.exe:12.0;obs64.exe:11.0".into();
        })];
        assert_eq!(
            classify(&ev(), &[], &t, GAME),
            vec![Cause::BackgroundProc("obs64.exe".into())]
        );
    }

    #[test]
    fn disk_io_cause() {
        let t = [sample(10.0, |s| s.disk_queue = Some(3.2))];
        assert_eq!(classify(&ev(), &[], &t, GAME), vec![Cause::DiskIo]);
    }
}
