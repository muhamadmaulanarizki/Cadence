//! Parsing CSV keluaran PresentMon console (format 2.x terbaru, 2.0 lama, dan 1.x).
//!
//! Kolom dicari berdasarkan nama header (tanpa peduli huruf besar/kecil):
//! - waktu : `CPUStartQPC` (dibagi frekuensi QPC) → `CPUStartTime` (detik) → `TimeInSeconds` (1.x)
//! - frame : `MsBetweenPresents` → `FrameTime`
//! - CPU   : `MsCPUBusy` → `CPUBusy` (opsional)
//! - GPU   : `MsGPUBusy` → `GPUBusy` (opsional)

use crate::model::Frame;
use anyhow::{anyhow, Result};
use std::collections::HashMap;
use std::io::Read;

enum TimeCol {
    Qpc(usize),
    Seconds(usize),
}

fn find(headers: &[String], names: &[&str]) -> Option<usize> {
    names
        .iter()
        .find_map(|n| headers.iter().position(|h| h.eq_ignore_ascii_case(n)))
}

fn num(s: Option<&str>) -> Option<f64> {
    s.and_then(|v| v.trim().parse::<f64>().ok()).filter(|v| v.is_finite())
}

pub fn parse_frames<R: Read>(r: R, qpc_freq: f64, target_process: &str) -> Result<Vec<Frame>> {
    let mut rdr = csv::ReaderBuilder::new().flexible(true).from_reader(r);
    let headers: Vec<String> = rdr.headers()?.iter().map(|h| h.trim().to_string()).collect();

    let app = find(&headers, &["Application"]).ok_or_else(|| anyhow!("CSV PresentMon tidak punya kolom Application"))?;
    let swap = find(&headers, &["SwapChainAddress"]);
    let time = if let Some(i) = find(&headers, &["CPUStartQPC"]) {
        TimeCol::Qpc(i)
    } else if let Some(i) = find(&headers, &["CPUStartTime", "TimeInSeconds"]) {
        TimeCol::Seconds(i)
    } else {
        return Err(anyhow!("CSV PresentMon tidak punya kolom waktu (CPUStartQPC/CPUStartTime/TimeInSeconds)"));
    };
    let frame = find(&headers, &["MsBetweenPresents", "FrameTime"])
        .ok_or_else(|| anyhow!("CSV PresentMon tidak punya kolom frame time (MsBetweenPresents/FrameTime)"))?;
    let cpu = find(&headers, &["MsCPUBusy", "CPUBusy"]);
    let gpu = find(&headers, &["MsGPUBusy", "GPUBusy"]);

    let mut frames = Vec::new();
    for rec in rdr.records() {
        let rec = rec?;
        let Some(process) = rec.get(app) else { continue };
        if !process.trim().eq_ignore_ascii_case(target_process) {
            continue;
        }
        let t_s = match time {
            TimeCol::Qpc(i) => num(rec.get(i)).map(|q| q / qpc_freq),
            TimeCol::Seconds(i) => num(rec.get(i)),
        };
        let (Some(t_s), Some(frame_ms)) = (t_s, num(rec.get(frame))) else { continue };
        if frame_ms <= 0.0 {
            continue;
        }
        frames.push(Frame {
            t_s,
            frame_ms,
            cpu_busy_ms: cpu.and_then(|i| num(rec.get(i))),
            gpu_busy_ms: gpu.and_then(|i| num(rec.get(i))),
            swapchain: swap.and_then(|i| rec.get(i)).unwrap_or("").trim().to_string(),
            process: process.trim().to_string(),
        });
    }

    // Pertahankan hanya swapchain dengan frame terbanyak (buang overlay/launcher).
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for f in &frames {
        *counts.entry(f.swapchain.as_str()).or_default() += 1;
    }
    let Some(dominant) = counts.into_iter().max_by_key(|(_, c)| *c).map(|(s, _)| s.to_string()) else {
        return Ok(frames);
    };
    frames.retain(|f| f.swapchain == dominant);
    frames.sort_by(|a, b| a.t_s.total_cmp(&b.t_s));
    Ok(frames)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAME: &str = "VALORANT-Win64-Shipping.exe";

    fn fixture() -> Vec<Frame> {
        let f = std::fs::File::open("tests/fixtures/pm_v2_sample.csv").unwrap();
        parse_frames(f, 10_000_000.0, GAME).unwrap()
    }

    #[test]
    fn parses_v2_qpc() {
        let frames = fixture();
        // 9 baris swapchain D500, satu berisi NA → 8 frame
        assert_eq!(frames.len(), 8);
        assert!(frames.windows(2).all(|w| w[1].t_s > w[0].t_s));
        assert!((frames[0].t_s - 100.0).abs() < 1e-9);
        assert_eq!(frames[0].frame_ms, 5.0);
        assert_eq!(frames[0].cpu_busy_ms, Some(3.10));
        assert_eq!(frames[0].gpu_busy_ms, Some(4.00));
        assert_eq!(frames[4].frame_ms, 10.0);
    }

    #[test]
    fn picks_dominant_swapchain() {
        let frames = fixture();
        assert!(frames.iter().all(|f| f.swapchain == "0x000001A2B3C4D500"));
        assert!(frames.iter().all(|f| f.process == GAME));
    }

    #[test]
    fn process_match_is_case_insensitive() {
        let f = std::fs::File::open("tests/fixtures/pm_v2_sample.csv").unwrap();
        let frames = parse_frames(f, 10_000_000.0, "valorant-win64-shipping.exe").unwrap();
        assert_eq!(frames.len(), 8);
    }

    #[test]
    fn v1_fallback() {
        let csv = "Application,SwapChainAddress,TimeInSeconds,MsBetweenPresents\n\
                   game.exe,0x1,1.000,5.0\ngame.exe,0x1,1.005,5.0\ngame.exe,0x1,1.010,6.0\n";
        let frames = parse_frames(csv.as_bytes(), 1.0, "game.exe").unwrap();
        assert_eq!(frames.len(), 3);
        assert_eq!(frames[2].frame_ms, 6.0);
        assert!(frames[0].cpu_busy_ms.is_none());
    }

    #[test]
    fn v20_names_fallback() {
        let csv = "Application,SwapChainAddress,CPUStartTime,FrameTime,CPUBusy,GPUBusy\n\
                   game.exe,0x1,0.5,5.0,2.0,3.0\n";
        let frames = parse_frames(csv.as_bytes(), 1.0, "game.exe").unwrap();
        assert_eq!(frames[0].t_s, 0.5);
        assert_eq!(frames[0].gpu_busy_ms, Some(3.0));
    }

    #[test]
    fn missing_time_column_errors() {
        let csv = "Application,SwapChainAddress,MsBetweenPresents\ngame.exe,0x1,5.0\n";
        let err = parse_frames(csv.as_bytes(), 1.0, "game.exe").unwrap_err();
        assert!(err.to_string().contains("kolom waktu"), "{err}");
    }

    #[test]
    fn no_target_frames_is_empty_not_error() {
        let f = std::fs::File::open("tests/fixtures/pm_v2_sample.csv").unwrap();
        assert!(parse_frames(f, 10_000_000.0, "other.exe").unwrap().is_empty());
    }
}
