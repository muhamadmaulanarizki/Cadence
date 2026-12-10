//! Statistik FPS dari daftar frame.
//!
//! Definisi:
//! - `avg_fps`   = jumlah frame / durasi (detik antara frame pertama dan terakhir).
//! - `low1_fps`  = 1000 / rata-rata frame time dari 1% frame terburuk (minimal 1 frame).
//! - `low01_fps` = sama untuk 0.1% terburuk.

use crate::model::Frame;

/// Minimal frame agar statistik dianggap bermakna.
pub const MIN_FRAMES: usize = 100;

#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    pub frames: usize,
    pub duration_s: f64,
    pub avg_fps: f64,
    pub low1_fps: f64,
    pub low01_fps: f64,
    pub stutters_per_min: f64,
}

impl Summary {
    /// Rasio 1% Low terhadap Avg FPS (0–100%). Makin mendekati 100%, makin konsisten frame pacing-nya.
    pub fn consistency_pct(&self) -> f64 {
        if self.avg_fps <= 0.0 {
            0.0
        } else {
            (self.low1_fps / self.avg_fps * 100.0).clamp(0.0, 100.0)
        }
    }
}

pub fn summarize(frames: &[Frame], stutter_count: usize) -> Option<Summary> {
    if frames.len() < MIN_FRAMES {
        return None;
    }
    let total_ms: f64 = frames.iter().map(|f| f.frame_ms).sum();
    if total_ms <= 0.0 {
        return None;
    }
    let duration_s = total_ms / 1000.0;
    let mut sorted: Vec<f64> = frames.iter().map(|f| f.frame_ms).collect();
    sorted.sort_by(|a, b| b.total_cmp(a)); // terburuk dulu
    Some(Summary {
        frames: frames.len(),
        duration_s,
        avg_fps: frames.len() as f64 / duration_s,
        low1_fps: worst_fraction_fps(&sorted, 0.01),
        low01_fps: worst_fraction_fps(&sorted, 0.001),
        stutters_per_min: stutter_count as f64 / (duration_s / 60.0),
    })
}

/// `sorted_desc` = frame time terurut dari terbesar.
fn worst_fraction_fps(sorted_desc: &[f64], fraction: f64) -> f64 {
    let n = ((sorted_desc.len() as f64 * fraction).round() as usize).max(1);
    let mean = sorted_desc[..n].iter().sum::<f64>() / n as f64;
    1000.0 / mean
}

#[cfg(test)]
pub(crate) fn frames_from_ms(ms: &[f64]) -> Vec<Frame> {
    let mut t = 100.0;
    ms.iter()
        .map(|&m| {
            t += m / 1000.0;
            Frame {
                t_s: t,
                frame_ms: m,
                cpu_busy_ms: None,
                gpu_busy_ms: None,
                swapchain: "0x1".into(),
                process: "game.exe".into(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_constant_frames() {
        let f = frames_from_ms(&vec![5.0; 1000]);
        let s = summarize(&f, 0).unwrap();
        assert!((s.avg_fps - 200.0).abs() < 0.5, "avg {}", s.avg_fps);
        assert!((s.low1_fps - 200.0).abs() < 0.5, "low1 {}", s.low1_fps);
        assert_eq!(s.frames, 1000);
    }

    #[test]
    fn stats_with_spikes() {
        let mut ms = vec![5.0; 990];
        ms.extend(vec![20.0; 10]);
        let s = summarize(&frames_from_ms(&ms), 0).unwrap();
        assert!((s.low1_fps - 50.0).abs() < 0.5, "low1 {}", s.low1_fps);
        assert!((s.low01_fps - 50.0).abs() < 0.5, "low01 {}", s.low01_fps);
    }

    #[test]
    fn stats_stutters_per_minute() {
        // 12000 frame @5ms = 60 detik
        let s = summarize(&frames_from_ms(&vec![5.0; 12000]), 6).unwrap();
        assert!((s.stutters_per_min - 6.0).abs() < 0.05, "spm {}", s.stutters_per_min);
    }

    #[test]
    fn stats_empty_and_tiny() {
        assert!(summarize(&[], 0).is_none());
        assert!(summarize(&frames_from_ms(&vec![5.0; 99]), 0).is_none());
    }
}
