//! Membandingkan dua sesi (mis. sebelum vs sesudah `apply`).

use crate::report::ReportData;
use crate::stats::Summary;
use anyhow::{bail, Result};

pub const DURATION_TOLERANCE: f64 = 0.25;

pub struct Comparison {
    pub a: Summary,
    pub b: Summary,
    pub causes_a: Vec<(String, usize)>,
    pub causes_b: Vec<(String, usize)>,
    pub warnings: Vec<String>,
}

pub fn compare(a: &ReportData, b: &ReportData) -> Result<Comparison> {
    let (Some(sa), Some(sb)) = (&a.summary, &b.summary) else {
        bail!("salah satu sesi tidak punya frame yang cukup (data tidak cukup) untuk dibandingkan");
    };
    let mut warnings = Vec::new();
    if !a.meta.process.eq_ignore_ascii_case(&b.meta.process) {
        warnings.push(format!("Sesi merekam game berbeda ({} vs {}).", a.meta.process, b.meta.process));
    }
    let longer = sa.duration_s.max(sb.duration_s);
    if longer > 0.0 && (sa.duration_s - sb.duration_s).abs() / longer > DURATION_TOLERANCE {
        warnings.push(format!(
            "Panjang durasi sesi berbeda jauh ({:.0} s vs {:.0} s); hasil bisa tidak sebanding.",
            sa.duration_s, sb.duration_s
        ));
    }
    if let (Some(x), Some(y)) = (a.ac_majority, b.ac_majority) {
        if x != y {
            warnings.push("Satu sesi dicolok charger dan satunya pakai baterai; laptop jauh lebih lambat di baterai.".into());
        }
    }
    Ok(Comparison {
        a: sa.clone(),
        b: sb.clone(),
        causes_a: a.cause_counts.clone(),
        causes_b: b.cause_counts.clone(),
        warnings,
    })
}

fn pct(a: f64, b: f64) -> String {
    if a.abs() < 1e-9 {
        return if b.abs() < 1e-9 { "0.0%".into() } else { "baru".into() };
    }
    format!("{:+.1}%", (b - a) / a * 100.0)
}

pub fn render_compare(c: &Comparison) -> String {
    let rows = [
        ("FPS rata-rata", c.a.avg_fps, c.b.avg_fps),
        ("1% low", c.a.low1_fps, c.b.low1_fps),
        ("0.1% low", c.a.low01_fps, c.b.low01_fps),
        ("Stutter/menit", c.a.stutters_per_min, c.b.stutters_per_min),
    ];
    let mut out = format!("{:<15} {:>10} {:>10} {:>9}\n", "", "A", "B", "selisih");
    for (name, a, b) in rows {
        out += &format!("{name:<15} {a:>10.2} {b:>10.2} {:>9}\n", pct(a, b));
    }
    out += "\n(1% low naik dan stutter/menit turun = lebih stabil)\n";

    let mut labels: Vec<&String> = c.causes_a.iter().chain(&c.causes_b).map(|(l, _)| l).collect();
    labels.sort();
    labels.dedup();
    if !labels.is_empty() {
        let get = |v: &[(String, usize)], l: &str| v.iter().find(|(x, _)| x == l).map(|(_, n)| *n).unwrap_or(0);
        out += &format!("\n{:<32} {:>5} {:>5}\n", "Penyebab stutter", "A", "B");
        for l in labels {
            out += &format!("{l:<32} {:>5} {:>5}\n", get(&c.causes_a, l), get(&c.causes_b, l));
        }
    }
    for w in &c.warnings {
        out += &format!("\nPeringatan: {w}");
    }
    if !c.warnings.is_empty() {
        out += "\n";
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::SessionMeta;

    fn data(process: &str, dur: f64, low1: f64, spm: f64, ac: Option<bool>, causes: &[(&str, usize)]) -> ReportData {
        ReportData {
            summary: Some(Summary { frames: 1000, duration_s: dur, avg_fps: 200.0, low1_fps: low1, low01_fps: low1 * 0.8, stutters_per_min: spm }),
            events: vec![],
            cause_counts: causes.iter().map(|(l, n)| (l.to_string(), *n)).collect(),
            meta: SessionMeta {
                process: process.into(), target_fps: None, started: "x".into(), ended_by: "ctrl_c".into(),
                cpu_name: "cpu".into(), p_cores: 6, e_cores: 8, gpu_name: None, ram_total_mb: 1, qpc_freq: 1.0,
            },
            frame_series: vec![],
            t0: 0.0,
            ac_majority: ac,
        }
    }

    #[test]
    fn compare_deltas() {
        let a = data("g.exe", 600.0, 100.0, 4.0, Some(true), &[("BACKGROUND_PROC discord.exe", 30)]);
        let b = data("g.exe", 620.0, 125.0, 1.0, Some(true), &[("UNKNOWN", 10)]);
        let c = compare(&a, &b).unwrap();
        assert!(c.warnings.is_empty(), "{:?}", c.warnings);
        let t = render_compare(&c);
        assert!(t.contains("1% low") && t.contains("+25.0%"), "{t}");
        assert!(t.contains("-75.0%"), "stutter/menit turun 75%: {t}");
        assert!(t.contains("BACKGROUND_PROC discord.exe") && t.contains("UNKNOWN"), "{t}");
    }

    #[test]
    fn compare_warns_duration() {
        let c = compare(&data("g.exe", 600.0, 1.0, 1.0, None, &[]), &data("g.exe", 300.0, 1.0, 1.0, None, &[])).unwrap();
        assert!(c.warnings.iter().any(|w| w.contains("durasi")), "{:?}", c.warnings);
    }

    #[test]
    fn compare_warns_ac() {
        let c = compare(&data("g.exe", 600.0, 1.0, 1.0, Some(true), &[]), &data("g.exe", 600.0, 1.0, 1.0, Some(false), &[])).unwrap();
        assert!(c.warnings.iter().any(|w| w.contains("charger")), "{:?}", c.warnings);
    }

    #[test]
    fn compare_warns_process() {
        let c = compare(&data("a.exe", 600.0, 1.0, 1.0, None, &[]), &data("b.exe", 600.0, 1.0, 1.0, None, &[])).unwrap();
        assert!(c.warnings.iter().any(|w| w.contains("game")), "{:?}", c.warnings);
    }

    #[test]
    fn compare_insufficient_errors() {
        let mut b = data("g.exe", 600.0, 1.0, 1.0, None, &[]);
        b.summary = None;
        let err = compare(&data("g.exe", 600.0, 1.0, 1.0, None, &[]), &b).err().unwrap();
        assert!(err.to_string().contains("data tidak cukup"), "{err}");
    }

    #[test]
    fn compare_zero_baseline_has_no_nan() {
        let a = data("g.exe", 600.0, 100.0, 0.0, None, &[]);
        let b = data("g.exe", 600.0, 100.0, 2.0, None, &[]);
        let t = render_compare(&compare(&a, &b).unwrap());
        assert!(!t.contains("NaN") && !t.contains("inf"), "{t}");
    }
}
