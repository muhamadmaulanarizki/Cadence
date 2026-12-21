//! Membandingkan dua sesi (mis. sebelum vs sesudah `apply`).

use crate::report::{ReportData, TelemSummary};
use crate::stats::Summary;
use anyhow::{bail, Result};

pub const DURATION_TOLERANCE: f64 = 0.25;

pub struct Comparison {
    pub a: Summary,
    pub b: Summary,
    pub causes_a: Vec<(String, usize)>,
    pub causes_b: Vec<(String, usize)>,
    pub telem_a: Option<TelemSummary>,
    pub telem_b: Option<TelemSummary>,
    pub stabilized_a: Option<bool>,
    pub stabilized_b: Option<bool>,
    pub power_plan_a: Option<String>,
    pub power_plan_b: Option<String>,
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
        telem_a: a.telem_summary.clone(),
        telem_b: b.telem_summary.clone(),
        stabilized_a: a.meta.stabilized,
        stabilized_b: b.meta.stabilized,
        power_plan_a: a.power_plan.clone(),
        power_plan_b: b.power_plan.clone(),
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

    if let (Some(ta), Some(tb)) = (&c.telem_a, &c.telem_b) {
        out += "\nHardware        A -> B\n";
        out += &format!("  CPU P-Core    {} -> {} MHz\n", ta.avg_cpu_p_mhz, tb.avg_cpu_p_mhz);
        if let (Some(ga), Some(gb)) = (ta.peak_gpu_temp_c, tb.peak_gpu_temp_c) {
            out += &format!("  Peak GPU Temp {ga}°C -> {gb}°C\n");
        }
        if let (Some(pa), Some(pb)) = (ta.avg_gpu_power_w, tb.avg_gpu_power_w) {
            out += &format!("  Avg GPU Power {pa:.1}W -> {pb:.1}W\n");
        }
        out += &format!("  Peak RAM      {} -> {} MB\n", ta.peak_ram_mb, tb.peak_ram_mb);
    }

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

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

pub fn render_compare_html(c: &Comparison, label_a: &str, label_b: &str) -> String {
    let cards = [
        ("Avg FPS", c.a.avg_fps, c.b.avg_fps, true),
        ("1% Low", c.a.low1_fps, c.b.low1_fps, true),
        ("0.1% Low", c.a.low01_fps, c.b.low01_fps, true),
        ("Stutters / min", c.a.stutters_per_min, c.b.stutters_per_min, false),
    ];
    let mut kpis = String::new();
    for (title, va, vb, higher_good) in cards {
        let delta = pct(va, vb);
        let improved = if higher_good { vb >= va } else { vb <= va };
        let cls = if (vb - va).abs() < 0.05 { "flat" } else if improved { "ok" } else { "bad" };
        kpis += &format!(
            r#"<div class="kpi"><span>{title}</span><strong>{vb:.1}</strong><div class="meta">dari {va:.1} <b class="{cls}">({delta})</b></div></div>"#
        );
    }

    let mut labels: Vec<&String> = c.causes_a.iter().chain(&c.causes_b).map(|(l, _)| l).collect();
    labels.sort();
    labels.dedup();
    let get = |v: &[(String, usize)], l: &str| v.iter().find(|(x, _)| x == l).map(|(_, n)| *n).unwrap_or(0);
    let mut cause_rows = String::new();
    for l in labels {
        let ca = get(&c.causes_a, l);
        let cb = get(&c.causes_b, l);
        let diff = cb as isize - ca as isize;
        let cls = if diff == 0 { "flat" } else if diff < 0 { "ok" } else { "bad" };
        cause_rows += &format!(
            "<tr><td>{}</td><td>{ca}</td><td>{cb}</td><td class=\"{cls}\">{diff:+}</td></tr>",
            esc(l)
        );
    }
    let causes_html = if cause_rows.is_empty() {
        String::new()
    } else {
        format!(
            "<h2>Perbandingan Penyebab Stutter</h2><table><thead><tr><th>Penyebab</th><th>Baseline (A)</th><th>After (B)</th><th>Delta</th></tr></thead><tbody>{cause_rows}</tbody></table>"
        )
    };
    let warnings_html: String = c
        .warnings
        .iter()
        .map(|w| format!("<div class=\"warn\">⚠ {}</div>", esc(w)))
        .collect();

    format!(
        r#"<!DOCTYPE html><html lang="id"><head><meta charset="utf-8"><title>Cadence Compare</title>
<style>body{{font-family:system-ui,-apple-system,sans-serif;background:#0b0b0e;color:#e4e4e7;margin:24px;max-width:1000px}}
h1{{font-size:18px;margin-bottom:4px}}h2{{font-size:15px;margin-top:22px}}.sub{{color:#9ca3af;font-size:13px;margin-bottom:14px}}
.kpis{{display:grid;grid-template-columns:repeat(auto-fit,minmax(180px,1fr));gap:10px;margin:14px 0}}
.kpi{{background:#141418;border:1px solid #26262c;border-radius:8px;padding:12px 14px}}
.kpi span{{display:block;font-size:11px;color:#9ca3af}}.kpi strong{{font-size:22px}}.meta{{font-size:12px;color:#9ca3af;margin-top:4px}}
.ok{{color:#30d158}}.bad{{color:#ff453a}}.flat{{color:#9ca3af}}
.warn{{background:#2b2108;border:1px solid #eab308;color:#fde047;padding:8px 12px;border-radius:8px;margin-top:10px;font-size:13px}}
table{{width:100%;border-collapse:collapse;background:#141418;border:1px solid #26262c;border-radius:8px;overflow:hidden;font-size:13px}}
th,td{{text-align:left;padding:8px 12px;border-bottom:1px solid #22232a}}th{{color:#9ca3af;font-weight:600}}</style>
</head><body><h1>Cadence Compare — Baseline vs. After</h1>
<div class="sub"><b>A:</b> {} &nbsp;•&nbsp; <b>B:</b> {} &nbsp;•&nbsp; Consistency: {:.0}% → {:.0}%</div>
<div class="kpis">{kpis}</div>{warnings_html}{causes_html}</body></html>"#,
        esc(label_a),
        esc(label_b),
        c.a.consistency_pct(),
        c.b.consistency_pct()
    )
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
                label: None, stabilized: None, power_plan: None,
            },
            frame_series: vec![],
            cpu_series: vec![],
            gpu_series: vec![],
            telem_summary: None,
            p99_frame_ms: 10.0,
            worst_frame_ms: 15.0,
            t0: 0.0,
            ac_majority: ac,
            power_plan: None,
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

    #[test]
    fn compare_html_escapes_labels() {
        let a = data("g.exe", 600.0, 100.0, 4.0, Some(true), &[("UNKNOWN", 5)]);
        let b = data("g.exe", 600.0, 125.0, 1.0, Some(true), &[("UNKNOWN", 1)]);
        let c = compare(&a, &b).unwrap();
        let html = render_compare_html(&c, "<script>a</script>", "after");
        assert!(!html.contains("<script>a"));
        assert!(html.contains("Perbandingan Penyebab Stutter"));
    }
}
