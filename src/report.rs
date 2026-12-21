//! Laporan sesi: ringkasan teks di terminal dan `report.html` mandiri (SVG inline, tanpa JS eksternal).

use crate::causes::classify_with_ram;
use crate::model::{Cause, SessionMeta, StutterEvent};
use crate::presentmon_csv::parse_frames;
use crate::session::SessionDir;
use crate::stats::{summarize, Summary};
use crate::stutter::detect;
use crate::telemetry_io::read_telemetry;
use anyhow::{Context, Result};
use std::collections::HashMap;

pub const MAX_SERIES_POINTS: usize = 4000;

#[derive(Debug, Clone, PartialEq)]
pub struct TelemSummary {
    pub avg_cpu_p_mhz: u32,
    pub peak_gpu_temp_c: Option<u32>,
    pub avg_gpu_power_w: Option<f32>,
    pub peak_ram_mb: u64,
}

pub struct ReportData {
    pub summary: Option<Summary>,
    pub events: Vec<(StutterEvent, Vec<Cause>)>,
    pub cause_counts: Vec<(String, usize)>,
    pub meta: SessionMeta,
    /// (detik sejak frame pertama, frame ms), sudah di-downsample.
    pub frame_series: Vec<(f64, f64)>,
    /// (detik sejak frame pertama, CPU P-core load %)
    pub cpu_series: Vec<(f64, f64)>,
    /// (detik sejak frame pertama, GPU utilization %)
    pub gpu_series: Vec<(f64, f64)>,
    pub telem_summary: Option<TelemSummary>,
    pub p99_frame_ms: f64,
    pub worst_frame_ms: f64,
    pub t0: f64,
    /// Status AC mayoritas sampel telemetri (None kalau tidak diketahui).
    pub ac_majority: Option<bool>,
    pub power_plan: Option<String>,
}

pub fn build(dir: &SessionDir) -> Result<ReportData> {
    let meta = dir.read_meta()?;
    let file = std::fs::File::open(dir.frames_csv())
        .with_context(|| format!("frames.csv tidak ditemukan di {}", dir.root.display()))?;
    let frames = parse_frames(file, meta.qpc_freq, &meta.process)?;
    let mut telem = if dir.telemetry_csv().is_file() { read_telemetry(&dir.telemetry_csv())? } else { Vec::new() };
    telem.sort_by(|a, b| a.t_s.total_cmp(&b.t_s));

    // Jika CSV PresentMon memakai waktu relatif (TimeInSeconds/CPUStartTime ~0s) sementara telemetri memakai
    // QPC absolut (ribuan detik), sejajarkan telemetri relatif ke sampel pertama agar diagnosa cocok.
    if let (Some(f_first), Some(f_last), Some(t_first)) = (frames.first(), frames.last(), telem.first()) {
        if f_first.t_s < 60.0 && t_first.t_s > f_last.t_s + 60.0 {
            let offset = t_first.t_s - f_first.t_s;
            for s in &mut telem {
                s.t_s -= offset;
            }
        }
    }

    let raw = detect(&frames, meta.target_fps);
    let events: Vec<(StutterEvent, Vec<Cause>)> = raw
        .into_iter()
        .map(|ev| {
            let c = classify_with_ram(&ev, &frames, &telem, &meta.process, meta.ram_total_mb);
            (ev, c)
        })
        .collect();

    let mut counts_map: HashMap<String, usize> = HashMap::new();
    for (_, causes) in &events {
        for c in causes {
            *counts_map.entry(c.label()).or_insert(0) += 1;
        }
    }
    let mut counts: Vec<(String, usize)> = counts_map.into_iter().collect();
    counts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));

    let t0 = frames.first().map(|f| f.t_s).unwrap_or(0.0);
    let series: Vec<(f64, f64)> = frames.iter().map(|f| (f.t_s - t0, f.frame_ms)).collect();
    let cpu_raw: Vec<(f64, f64)> = telem
        .iter()
        .filter(|s| s.t_s >= t0)
        .map(|s| (s.t_s - t0, s.cpu_p_load_pct as f64))
        .collect();
    let gpu_raw: Vec<(f64, f64)> = telem
        .iter()
        .filter(|s| s.t_s >= t0)
        .filter_map(|s| s.gpu_util_pct.map(|u| (s.t_s - t0, u as f64)))
        .collect();
    let (p99_frame_ms, worst_frame_ms) = if frames.is_empty() {
        (0.0, 0.0)
    } else {
        let mut ms: Vec<f64> = frames.iter().map(|f| f.frame_ms).collect();
        ms.sort_by(|a, b| a.total_cmp(b));
        let idx99 = ((ms.len() as f64 * 0.99).floor() as usize).min(ms.len() - 1);
        (ms[idx99], *ms.last().unwrap())
    };
    let telem_summary = summarize_telemetry(&telem);
    let power_plan = power_plan_majority(&telem).or_else(|| meta.power_plan.clone());
    Ok(ReportData {
        summary: summarize(&frames, events.len()),
        events,
        cause_counts: counts,
        meta,
        frame_series: downsample_max(&series, MAX_SERIES_POINTS),
        cpu_series: downsample_max(&cpu_raw, 1000),
        gpu_series: downsample_max(&gpu_raw, 1000),
        telem_summary,
        p99_frame_ms,
        worst_frame_ms,
        t0,
        ac_majority: ac_majority(&telem),
        power_plan,
    })
}

fn summarize_telemetry(telem: &[crate::model::TelemetrySample]) -> Option<TelemSummary> {
    if telem.is_empty() {
        return None;
    }
    let mhz_vals: Vec<u64> = telem
        .iter()
        .filter(|s| s.cpu_p_mhz_avg > 0)
        .map(|s| s.cpu_p_mhz_avg as u64)
        .collect();
    let avg_cpu_p_mhz = if mhz_vals.is_empty() {
        0
    } else {
        (mhz_vals.iter().sum::<u64>() / mhz_vals.len() as u64) as u32
    };
    let peak_gpu_temp_c = telem.iter().filter_map(|s| s.gpu_temp_c).max();
    let gpu_pwr_vals: Vec<f32> = telem.iter().filter_map(|s| s.gpu_power_w).collect();
    let avg_gpu_power_w = if gpu_pwr_vals.is_empty() {
        None
    } else {
        Some(gpu_pwr_vals.iter().sum::<f32>() / gpu_pwr_vals.len() as f32)
    };
    let peak_ram_mb = telem.iter().map(|s| s.ram_used_mb).max().unwrap_or(0);
    Some(TelemSummary {
        avg_cpu_p_mhz,
        peak_gpu_temp_c,
        avg_gpu_power_w,
        peak_ram_mb,
    })
}

fn ac_majority(telem: &[crate::model::TelemetrySample]) -> Option<bool> {
    let on = telem.iter().filter(|s| s.ac_online == Some(true)).count();
    let off = telem.iter().filter(|s| s.ac_online == Some(false)).count();
    match on.cmp(&off) {
        std::cmp::Ordering::Greater => Some(true),
        std::cmp::Ordering::Less => Some(false),
        std::cmp::Ordering::Equal => None,
    }
}

fn power_plan_majority(telem: &[crate::model::TelemetrySample]) -> Option<String> {
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for s in telem {
        let p = s.power_plan.trim();
        if !p.is_empty() {
            *counts.entry(p).or_insert(0) += 1;
        }
    }
    counts
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(b.0)))
        .map(|(k, _)| k.to_string())
}

fn mmss(secs: f64) -> String {
    let s = secs.max(0.0).round() as u64;
    format!("{:02}:{:02}", s / 60, s % 60)
}

fn worst_events(r: &ReportData, n: usize) -> Vec<&(StutterEvent, Vec<Cause>)> {
    let mut v: Vec<_> = r.events.iter().collect();
    v.sort_by(|a, b| b.0.worst_frame_ms.total_cmp(&a.0.worst_frame_ms));
    v.truncate(n);
    v
}

fn causes_str(c: &[Cause]) -> String {
    c.iter().map(|c| c.label()).collect::<Vec<_>>().join(", ")
}

pub fn render_text(r: &ReportData) -> String {
    let m = &r.meta;
    let mut out = format!(
        "Sesi  : {} ({}, berakhir: {})\nSistem: {} ({}P+{}E), GPU: {}, RAM {} MB\n\n",
        m.process, m.started, m.ended_by, m.cpu_name, m.p_cores, m.e_cores,
        m.gpu_name.as_deref().unwrap_or("-"), m.ram_total_mb
    );
    let Some(s) = &r.summary else {
        out += "Frame yang terekam terlalu sedikit (data tidak cukup). Rekam minimal beberapa menit gameplay.\n";
        return out;
    };
    out += &format!(
        "Durasi        : {}\nFrame         : {}\nFPS rata-rata : {:.1}\n1% low        : {:.1}\n0.1% low      : {:.1}\nStutter/menit : {:.2} ({} event)\n",
        mmss(s.duration_s), s.frames, s.avg_fps, s.low1_fps, s.low01_fps, s.stutters_per_min, r.events.len()
    );
    if let Some(ts) = &r.telem_summary {
        let temp = ts.peak_gpu_temp_c.map_or_else(|| "-".into(), |t| format!("{t}°C"));
        let pwr = ts.avg_gpu_power_w.map_or_else(|| "-".into(), |w| format!("{w:.1}W"));
        out += &format!(
            "Hardware      : CPU P-Core avg {} MHz | Peak GPU Temp {temp} | Avg GPU {pwr} | Peak RAM {} MB\n",
            ts.avg_cpu_p_mhz, ts.peak_ram_mb
        );
    }
    if r.events.is_empty() {
        out += "\nTidak ada stutter terdeteksi.\n";
        return out;
    }
    out += "\nPenyebab (satu event bisa punya beberapa):\n";
    for (label, n) in &r.cause_counts {
        out += &format!("  {n:>5}  {label}\n");
    }
    out += "\nStutter terburuk:\n  waktu   frame ms  penyebab\n";
    for (ev, c) in worst_events(r, 10) {
        out += &format!("  {}  {:>8.1}  {}\n", mmss(ev.start_s - r.t0), ev.worst_frame_ms, causes_str(c));
    }
    out
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

pub fn render_html(r: &ReportData) -> String {
    const W: f64 = 1200.0;
    const H: f64 = 320.0;
    const PAD_L: f64 = 48.0;
    const PAD_B: f64 = 24.0;
    let plot_w = W - PAD_L - 12.0;
    let plot_h = H - PAD_B - 12.0;

    let dur = r.frame_series.last().map(|p| p.0).unwrap_or(1.0).max(1.0);
    let ymax = r.frame_series.iter().map(|p| p.1).fold(20.0, f64::max) * 1.1;
    let x = |t: f64| PAD_L + (t / dur) * plot_w;
    let y = |ms: f64| 12.0 + plot_h - (ms / ymax) * plot_h;

    let mut svg = format!(
        r##"<svg viewBox="0 0 {W} {H}" width="100%" style="background:#111216;border:1px solid #27272d;border-radius:10px">"##
    );

    // Grid horizontal + label ms
    for frac in [0.25, 0.5, 0.75, 1.0] {
        let ms_val = ymax * frac;
        let gy = y(ms_val);
        svg += &format!(
            r##"<line x1="{PAD_L}" x2="{:.1}" y1="{gy:.1}" y2="{gy:.1}" stroke="#22232a" stroke-width="1"/>
<text x="6" y="{:.1}" fill="#8e8e98" font-size="11" font-family="system-ui,sans-serif">{ms_val:.0}ms</text>"##,
            W - 12.0,
            gy + 4.0
        );
    }

    // Garis referensi target FPS atau 60/144 FPS
    let ref_fps = r.meta.target_fps.filter(|&f| f > 0).unwrap_or(144);
    let ref_ms = 1000.0 / ref_fps as f64;
    if ref_ms < ymax {
        let ry = y(ref_ms);
        svg += &format!(
            r##"<line x1="{PAD_L}" x2="{:.1}" y1="{ry:.1}" y2="{ry:.1}" stroke="#0a84ff" stroke-opacity="0.5" stroke-dasharray="4 4"/>
<text x="{:.1}" y="{:.1}" fill="#5aa9ff" font-size="10" text-anchor="end" font-family="system-ui,sans-serif">{ref_fps} FPS ({ref_ms:.1}ms)</text>"##,
            W - 12.0,
            W - 16.0,
            (ry - 4.0).max(14.0)
        );
    }

    for (ev, causes) in &r.events {
        let ex = x(ev.start_s - r.t0);
        let tip = esc(&format!(
            "{} | {:.1} ms | {}",
            mmss(ev.start_s - r.t0),
            ev.worst_frame_ms,
            causes_str(causes)
        ));
        svg += &format!(
            r##"<line x1="{ex:.1}" x2="{ex:.1}" y1="12" y2="{:.1}" stroke="#e5484d" stroke-opacity="0.55" stroke-width="1.5"><title>{tip}</title></line>"##,
            12.0 + plot_h
        );
    }

    let pts: Vec<String> = r.frame_series.iter().map(|&(t, ms)| format!("{:.1},{:.1}", x(t), y(ms))).collect();
    svg += &format!(r##"<polyline fill="none" stroke="#4cc38a" stroke-width="1.2" points="{}"/></svg>"##, pts.join(" "));

    let telem_svg = if !r.cpu_series.is_empty() || !r.gpu_series.is_empty() {
        const TH: f64 = 130.0;
        let t_plot_h = TH - PAD_B - 10.0;
        let ty = |pct: f64| 10.0 + t_plot_h - (pct.clamp(0.0, 100.0) / 100.0) * t_plot_h;
        let mut s2 = format!(
            r##"<h2>Korelasi Telemetri CPU &amp; GPU (%)</h2><svg viewBox="0 0 {W} {TH}" width="100%" style="background:#111216;border:1px solid #27272d;border-radius:10px">"##
        );
        for pct in [50.0, 100.0] {
            let gy = ty(pct);
            s2 += &format!(
                r##"<line x1="{PAD_L}" x2="{:.1}" y1="{gy:.1}" y2="{gy:.1}" stroke="#22232a" stroke-width="1"/>
<text x="6" y="{:.1}" fill="#8e8e98" font-size="11" font-family="system-ui,sans-serif">{pct:.0}%</text>"##,
                W - 12.0,
                gy + 4.0
            );
        }
        if !r.cpu_series.is_empty() {
            let cpts: Vec<String> = r.cpu_series.iter().map(|&(t, v)| format!("{:.1},{:.1}", x(t), ty(v))).collect();
            s2 += &format!(r##"<polyline fill="none" stroke="#0a84ff" stroke-width="1.4" points="{}"/>"##, cpts.join(" "));
        }
        if !r.gpu_series.is_empty() {
            let gpts: Vec<String> = r.gpu_series.iter().map(|&(t, v)| format!("{:.1},{:.1}", x(t), ty(v))).collect();
            s2 += &format!(r##"<polyline fill="none" stroke="#ffd60a" stroke-width="1.4" points="{}"/>"##, gpts.join(" "));
        }
        s2 + r##"</svg><div class="sub">Biru = CPU P-Core % • Kuning = GPU %</div>"##
    } else {
        String::new()
    };

    let kpi_html = if let Some(s) = &r.summary {
        format!(
            r#"<div class="kpis">
<div class="kpi"><span>Durasi</span><strong>{}</strong></div>
<div class="kpi"><span>Avg FPS</span><strong>{:.1}</strong></div>
<div class="kpi"><span>1% Low</span><strong class="accent">{:.1}</strong></div>
<div class="kpi"><span>0.1% Low</span><strong>{:.1}</strong></div>
<div class="kpi"><span>Stutter/min</span><strong class="{}">{:.2}</strong></div>
<div class="kpi"><span>Total Event</span><strong>{}</strong></div>
</div>"#,
            mmss(s.duration_s),
            s.avg_fps,
            s.low1_fps,
            s.low01_fps,
            if s.stutters_per_min > 5.0 { "bad" } else { "ok" },
            s.stutters_per_min,
            r.events.len()
        )
    } else {
        String::new()
    };

    let worst_rows: String = worst_events(r, 15)
        .into_iter()
        .map(|(ev, c)| {
            format!(
                "<tr><td>{}</td><td>{:.1} ms</td><td>{}</td><td>{}</td></tr>",
                mmss(ev.start_s - r.t0),
                ev.worst_frame_ms,
                ev.frame_count,
                esc(&causes_str(c))
            )
        })
        .collect();
    let table_html = if worst_rows.is_empty() {
        String::new()
    } else {
        format!(
            "<h2>Stutter Terburuk</h2><table><thead><tr><th>Waktu</th><th>Frame Terburuk</th><th>Frame</th><th>Penyebab</th></tr></thead><tbody>{worst_rows}</tbody></table>"
        )
    };

    let body = esc(&render_text(r));
    format!(
        r#"<!DOCTYPE html><html lang="id"><head><meta charset="utf-8"><title>Cadence - {}</title>
<style>body{{font-family:system-ui,-apple-system,sans-serif;background:#0b0b0e;color:#e4e4e7;margin:24px;max-width:1240px}}
h1{{font-size:18px;margin-bottom:4px}}h2{{font-size:15px;margin-top:22px}}
.sub{{color:#9ca3af;font-size:13px;margin-bottom:14px}}
.kpis{{display:grid;grid-template-columns:repeat(auto-fit,minmax(140px,1fr));gap:10px;margin:14px 0}}
.kpi{{background:#141418;border:1px solid #26262c;border-radius:8px;padding:10px 12px}}
.kpi span{{display:block;font-size:11px;color:#9ca3af}}.kpi strong{{font-size:20px}}
.accent{{color:#3b82f6}}.ok{{color:#30d158}}.bad{{color:#ff453a}}
table{{width:100%;border-collapse:collapse;background:#141418;border:1px solid #26262c;border-radius:8px;overflow:hidden;font-size:13px}}
th,td{{text-align:left;padding:8px 12px;border-bottom:1px solid #22232a}}th{{color:#9ca3af;font-weight:600}}
pre{{background:#141418;border:1px solid #26262c;border-radius:8px;padding:14px;font-size:13px;line-height:1.45;overflow-x:auto}}</style>
</head><body><h1>Cadence Frame-Time Report — {}</h1>
<div class="sub">Garis hijau = frame time (ms) • Garis biru putus-putus = target FPS • Garis merah = stutter</div>
{kpi_html}{svg}{telem_svg}{table_html}<h2>Ringkasan Teks</h2><pre>{body}</pre></body></html>"#,
        esc(&r.meta.process), esc(&r.meta.process)
    )
}

pub fn render_markdown(r: &ReportData) -> String {
    let label = r
        .meta
        .label
        .as_deref()
        .map(|l| format!(" [{l}]"))
        .unwrap_or_default();
    let mut out = format!("### Cadence Report — {}{label}\n", r.meta.process);
    out += &format!(
        "- System: {} ({}P+{}E), GPU: {}, RAM: {} MB\n",
        r.meta.cpu_name,
        r.meta.p_cores,
        r.meta.e_cores,
        r.meta.gpu_name.as_deref().unwrap_or("-"),
        r.meta.ram_total_mb
    );
    if let Some(s) = &r.summary {
        out += &format!(
            "- Duration: {} ({} frames) | Avg: **{:.1} FPS** | 1% Low: **{:.1} FPS** | 0.1% Low: **{:.1} FPS** | Consistency: **{:.0}%** | P99: **{:.1} ms** | Stutters/min: **{:.2}** ({} events)\n",
            mmss(s.duration_s),
            s.frames,
            s.avg_fps,
            s.low1_fps,
            s.low01_fps,
            s.consistency_pct(),
            r.p99_frame_ms,
            s.stutters_per_min,
            r.events.len()
        );
    }
    if let Some(ts) = &r.telem_summary {
        let temp = ts.peak_gpu_temp_c.map_or_else(|| "-".into(), |t| format!("{t}°C"));
        let pwr = ts.avg_gpu_power_w.map_or_else(|| "-".into(), |w| format!("{w:.1}W"));
        out += &format!(
            "- Hardware: CPU P-Core avg {} MHz | Peak GPU Temp: {temp} | Avg GPU Power: {pwr} | Peak RAM: {} MB\n",
            ts.avg_cpu_p_mhz, ts.peak_ram_mb
        );
    }
    if !r.cause_counts.is_empty() {
        out += "- Top Causes: ";
        let items: Vec<String> = r.cause_counts.iter().take(5).map(|(l, n)| format!("`{l}` ({n})")).collect();
        out += &items.join(", ");
        out.push('\n');
    }
    out
}

/// Downsample ke maksimal `max_points` dengan mengambil nilai maksimum per bucket agar spike tetap terlihat.
pub fn downsample_max(points: &[(f64, f64)], max_points: usize) -> Vec<(f64, f64)> {
    if points.len() <= max_points || max_points == 0 {
        return points.to_vec();
    }
    let bucket = points.len().div_ceil(max_points);
    points
        .chunks(bucket)
        .map(|c| *c.iter().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::TelemetrySample;
    use crate::telemetry_io::TelemetryWriter;

    const GAME: &str = "game.exe";
    const FREQ: f64 = 10_000_000.0;

    fn write_session(dir: &std::path::Path, frame_ms: &[f64], telem: &[TelemetrySample]) -> SessionDir {
        let s = SessionDir { root: dir.to_path_buf() };
        let mut csv = String::from("Application,SwapChainAddress,CPUStartQPC,MsBetweenPresents,MsCPUBusy,MsGPUBusy\n");
        let mut t = 100.0;
        for ms in frame_ms {
            csv += &format!("{GAME},0x1,{},{ms},2.0,3.0\n", (t * FREQ) as u64);
            t += ms / 1000.0;
        }
        std::fs::write(s.frames_csv(), csv).unwrap();
        let mut w = TelemetryWriter::create(&s.telemetry_csv()).unwrap();
        for x in telem {
            w.write(x).unwrap();
        }
        s.write_meta(&SessionMeta {
            process: GAME.into(),
            target_fps: None,
            started: "2026-12-09 21:00:00".into(),
            ended_by: "ctrl_c".into(),
            cpu_name: "Intel i7-13650HX".into(),
            p_cores: 6,
            e_cores: 8,
            gpu_name: Some("RTX 4050 Laptop".into()),
            ram_total_mb: 20480,
            qpc_freq: FREQ,
            label: None,
            stabilized: None,
            power_plan: None,
        })
        .unwrap();
        s
    }

    fn neutral(t: f64) -> TelemetrySample {
        TelemetrySample { t_s: t, cpu_p_limit_mhz_min: 4900, cpu_max_mhz: 4900, ac_online: Some(true), ..Default::default() }
    }

    #[test]
    fn report_text_contains_metrics() {
        let d = tempfile::tempdir().unwrap();
        let mut ms = vec![5.0; 2000];
        ms[1000] = 15.0; // t ≈ 105.0
        let mut hot = neutral(105.0);
        hot.cpu_p_limit_mhz_min = 3000;
        let s = write_session(d.path(), &ms, &[neutral(101.0), hot, neutral(109.0)]);
        let r = build(&s).unwrap();
        assert_eq!(r.events.len(), 1);
        assert_eq!(r.cause_counts, vec![("CPU_THERMAL".to_string(), 1)]);
        assert_eq!(r.ac_majority, Some(true));
        let text = render_text(&r);
        for needle in ["1% low", "0.1% low", "Stutter/menit", "CPU_THERMAL", "00:05"] {
            assert!(text.contains(needle), "teks tidak memuat {needle:?}:\n{text}");
        }
        let html = render_html(&r);
        assert!(html.contains("<svg") && html.contains("CPU_THERMAL"));
    }

    #[test]
    fn report_insufficient_data() {
        let d = tempfile::tempdir().unwrap();
        let s = write_session(d.path(), &vec![5.0; 50], &[]);
        let r = build(&s).unwrap();
        assert!(r.summary.is_none());
        assert!(render_text(&r).contains("data tidak cukup"));
        assert!(render_html(&r).contains("data tidak cukup"));
    }

    #[test]
    fn report_without_telemetry_file() {
        let d = tempfile::tempdir().unwrap();
        let s = write_session(d.path(), &vec![5.0; 500], &[]);
        std::fs::remove_file(s.telemetry_csv()).unwrap();
        assert!(build(&s).unwrap().summary.is_some());
    }

    #[test]
    fn html_downsample_keeps_spike() {
        let mut pts: Vec<(f64, f64)> = (0..100_000).map(|i| (i as f64 * 0.005, 5.0)).collect();
        pts[54_321].1 = 40.0;
        let ds = downsample_max(&pts, MAX_SERIES_POINTS);
        assert!(ds.len() <= MAX_SERIES_POINTS);
        assert_eq!(ds.iter().map(|p| p.1).fold(0.0, f64::max), 40.0);
    }

    #[test]
    fn html_escapes_names() {
        let d = tempfile::tempdir().unwrap();
        let s = write_session(d.path(), &vec![5.0; 200], &[]);
        let mut m = s.read_meta().unwrap();
        m.cpu_name = "<script>x</script>".into();
        s.write_meta(&m).unwrap();
        assert!(!render_html(&build(&s).unwrap()).contains("<script>x"));
    }
}
