//! Deteksi stutter.
//!
//! Frame dianggap stutter kalau:
//! - frame time > 2× median frame time dalam 2 detik sebelumnya (butuh ≥30 frame di jendela), ATAU
//! - FPS sesaat (1000/frame_ms) di bawah `target_fps`.
//!
//! Frame stutter yang berjarak ≤ 0.25 detik digabung menjadi satu event.

use crate::model::{Frame, StutterEvent};

pub const WINDOW_S: f64 = 2.0;
pub const SPIKE_FACTOR: f64 = 2.0;
pub const MIN_WINDOW_FRAMES: usize = 30;
pub const MERGE_GAP_S: f64 = 0.25;

pub fn detect(frames: &[Frame], target_fps: Option<u32>) -> Vec<StutterEvent> {
    let target_ms = target_fps.filter(|&t| t > 0).map(|t| 1000.0 / t as f64);
    // Jendela terurut (frame time) dari frame di [t_i - WINDOW_S, t_i).
    let mut window: Vec<f64> = Vec::new();
    let mut tail = 0usize; // indeks frame tertua yang masih di jendela
    let mut events: Vec<StutterEvent> = Vec::new();

    for (i, f) in frames.iter().enumerate() {
        while tail < i && frames[tail].t_s < f.t_s - WINDOW_S {
            remove_sorted(&mut window, frames[tail].frame_ms);
            tail += 1;
        }
        let spike = window.len() >= MIN_WINDOW_FRAMES
            && f.frame_ms > SPIKE_FACTOR * median(&window);
        let below_target = target_ms.is_some_and(|t| f.frame_ms > t);
        if spike || below_target {
            let end = f.t_s + f.frame_ms / 1000.0;
            match events.last_mut() {
                Some(ev) if f.t_s - ev.end_s <= MERGE_GAP_S => {
                    ev.end_s = end;
                    ev.worst_frame_ms = ev.worst_frame_ms.max(f.frame_ms);
                    ev.frame_count += 1;
                }
                _ => events.push(StutterEvent {
                    start_s: f.t_s,
                    end_s: end,
                    worst_frame_ms: f.frame_ms,
                    frame_count: 1,
                }),
            }
        }
        insert_sorted(&mut window, f.frame_ms);
    }
    events
}

fn insert_sorted(v: &mut Vec<f64>, x: f64) {
    let pos = v.partition_point(|&y| y < x);
    v.insert(pos, x);
}

fn remove_sorted(v: &mut Vec<f64>, x: f64) {
    let pos = v.partition_point(|&y| y < x);
    if pos < v.len() && v[pos] == x {
        v.remove(pos);
    }
}

fn median(sorted: &[f64]) -> f64 {
    let n = sorted.len();
    if n % 2 == 1 {
        sorted[n / 2]
    } else {
        (sorted[n / 2 - 1] + sorted[n / 2]) / 2.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stats::frames_from_ms;

    #[test]
    fn no_stutter_on_flat() {
        assert!(detect(&frames_from_ms(&vec![5.0; 2000]), None).is_empty());
    }

    #[test]
    fn single_spike() {
        let mut ms = vec![5.0; 2000];
        ms[1000] = 15.0;
        let ev = detect(&frames_from_ms(&ms), None);
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].worst_frame_ms, 15.0);
        assert_eq!(ev[0].frame_count, 1);
    }

    #[test]
    fn merges_close_spikes() {
        let mut ms = vec![5.0; 2000];
        ms[1000] = 15.0;
        ms[1010] = 15.0;
        let ev = detect(&frames_from_ms(&ms), None);
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].frame_count, 2);
    }

    #[test]
    fn far_spikes_are_separate() {
        let mut ms = vec![5.0; 2000];
        ms[500] = 15.0;
        ms[1500] = 15.0; // 5 detik kemudian
        assert_eq!(detect(&frames_from_ms(&ms), None).len(), 2);
    }

    #[test]
    fn spike_in_warmup_ignored_without_target() {
        let mut ms = vec![5.0; 200];
        ms[5] = 50.0;
        assert!(detect(&frames_from_ms(&ms), None).is_empty());
    }

    #[test]
    fn target_fps_rule() {
        let ev = detect(&frames_from_ms(&vec![9.0; 2000]), Some(144));
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].frame_count, 2000);
    }

    #[test]
    #[ignore]
    fn perf_large_session() {
        let mut ms = vec![3.3; 540_000];
        for i in (0..540_000).step_by(997) {
            ms[i] = 12.0;
        }
        let t = std::time::Instant::now();
        let ev = detect(&frames_from_ms(&ms), Some(144));
        assert!(!ev.is_empty());
        assert!(t.elapsed().as_secs_f64() < 5.0, "{:?}", t.elapsed());
    }
}
