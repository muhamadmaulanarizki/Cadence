//! Laporan sesi: ringkasan teks di terminal dan `report.html` mandiri (SVG inline, tanpa JS eksternal).

use crate::causes::classify;
use crate::model::{Cause, SessionMeta, StutterEvent};
use crate::presentmon_csv::parse_frames;
use crate::session::SessionDir;
use crate::stats::{summarize, Summary};
use crate::stutter::detect;
use crate::telemetry_io::read_telemetry;
use anyhow::{Context, Result};

pub const MAX_SERIES_POINTS: usize = 4000;

pub struct ReportData {
    pub summary: Option<Summary>,
    pub events: Vec<(StutterEvent, Vec<Cause>)>,
    pub cause_counts: Vec<(String, usize)>,
    pub meta: SessionMeta,
    /// (detik sejak frame pertama, frame ms), sudah di-downsample.
    pub frame_series: Vec<(f64, f64)>,
    pub t0: f64,
    /// Status AC mayoritas sampel telemetri (None kalau tidak diketahui).
    pub ac_majority: Option<bool>,
}

pub fn build(dir: &SessionDir) -> Result<ReportData> {
    let meta = dir.read_meta()?;
    let file = std::fs::File::open(dir.frames_csv())
        .with_context(|| format!("frames.csv tidak ditemukan di {}", dir.root.display()))?;
    let frames = parse_frames(file, meta.qpc_freq, &meta.process)?;
    let telem = if dir.telemetry_csv().is_file() { read_telemetry(&dir.telemetry_csv())? } else { Vec::new() };

    let raw = detect(&frames, meta.target_fps);
    let events: Vec<(StutterEvent, Vec<Cause>)> = raw
        .into_iter()
        .map(|ev| {
            let c = classify(&ev, &frames, &telem, &meta.process);
            (ev, c)
        })
        .collect();

    let mut counts: Vec<(String, usize)> = Vec::new();
    for (_, causes) in &events {
        for c in causes {
            let label = c.label();
            match counts.iter_mut().find(|(l, _)| *l == label) {
                Some((_, n)) => *n += 1,
                None => counts.push((label, 1)),
            }
        }
    }
    counts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));

    let t0 = frames.first().map(|f| f.t_s).unwrap_or(0.0);
    let series: Vec<(f64, f64)> = frames.iter().map(|f| (f.t_s - t0, f.frame_ms)).collect();
    Ok(ReportData {
        summary: summarize(&frames, events.len()),
        events,
        cause_counts: counts,
        meta,
        frame_series: downsample_max(&series, MAX_SERIES_POINTS),
        t0,
        ac_majority: ac_majority(&telem),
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
    let dur = r.frame_series.last().map(|p| p.0).unwrap_or(1.0).max(1.0);
    let ymax = r.frame_series.iter().map(|p| p.1).fold(10.0, f64::max) * 1.1;
    let x = |t: f64| t / dur * W;
    let y = |ms: f64| H - ms / ymax * H;

    let mut svg = format!(r#"<svg viewBox="0 0 {W} {H}" width="100%" preserveAspectRatio="none" style="background:#111">"#);
    for (ev, _) in &r.events {
        let ex = x(ev.start_s - r.t0);
        svg += &format!(r##"<line x1="{ex:.1}" x2="{ex:.1}" y1="0" y2="{H}" stroke="#e5484d" stroke-opacity="0.5"/>"##);
    }
    let pts: Vec<String> = r.frame_series.iter().map(|&(t, ms)| format!("{:.1},{:.1}", x(t), y(ms))).collect();
    svg += &format!(r##"<polyline fill="none" stroke="#4cc38a" stroke-width="1" points="{}"/></svg>"##, pts.join(" "));

    let body = esc(&render_text(r));
    format!(
        r#"<!DOCTYPE html><html lang="id"><head><meta charset="utf-8"><title>stabil - {}</title>
<style>body{{font-family:system-ui,sans-serif;background:#0b0b0c;color:#ddd;margin:24px}}pre{{font-size:14px;line-height:1.4}}h1{{font-size:18px}}</style>
</head><body><h1>Frame time (ms) - {} - garis merah = stutter</h1>{}<pre>{}</pre></body></html>"#,
        esc(&r.meta.process), esc(&r.meta.process), svg, body
    )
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
