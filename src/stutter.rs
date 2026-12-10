//! Deteksi stutter.
//!
//! Frame dianggap stutter kalau:
//! - frame time > 2× median frame time dalam 2 detik sebelumnya (butuh ≥30 frame di jendela), ATAU
//! - FPS sesaat (1000/frame_ms) di bawah `target_fps`.
//!
//! Frame stutter yang berjarak ≤ 0.25 detik digabung menjadi satu event.

use crate::model::{Frame, StutterEvent};
use std::cmp::{Ordering, Reverse};
use std::collections::{BinaryHeap, HashMap};

pub const WINDOW_S: f64 = 2.0;
pub const SPIKE_FACTOR: f64 = 2.0;
pub const MIN_WINDOW_FRAMES: usize = 30;
pub const MERGE_GAP_S: f64 = 0.25;

#[derive(Clone, Copy, Debug)]
struct OrdF64(f64);

impl OrdF64 {
    fn key(self) -> u64 {
        if self.0 == 0.0 { 0.0_f64.to_bits() } else { self.0.to_bits() }
    }
}

impl PartialEq for OrdF64 {
    fn eq(&self, other: &Self) -> bool {
        self.0.total_cmp(&other.0) == Ordering::Equal
    }
}
impl Eq for OrdF64 {}
impl PartialOrd for OrdF64 {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for OrdF64 {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.total_cmp(&other.0)
    }
}

#[derive(Default)]
struct SlidingMedian {
    low: BinaryHeap<OrdF64>,
    high: BinaryHeap<Reverse<OrdF64>>,
    tomb_low: HashMap<u64, usize>,
    tomb_high: HashMap<u64, usize>,
    low_len: usize,
    high_len: usize,
}

impl SlidingMedian {
    fn len(&self) -> usize {
        self.low_len + self.high_len
    }

    fn prune_low(&mut self) {
        while let Some(&top) = self.low.peek() {
            let k = top.key();
            if let Some(c) = self.tomb_low.get_mut(&k) {
                *c -= 1;
                if *c == 0 {
                    self.tomb_low.remove(&k);
                }
                self.low.pop();
            } else {
                break;
            }
        }
    }

    fn prune_high(&mut self) {
        while let Some(&Reverse(top)) = self.high.peek() {
            let k = top.key();
            if let Some(c) = self.tomb_high.get_mut(&k) {
                *c -= 1;
                if *c == 0 {
                    self.tomb_high.remove(&k);
                }
                self.high.pop();
            } else {
                break;
            }
        }
    }

    fn rebalance(&mut self) {
        while self.low_len > self.high_len + 1 {
            self.prune_low();
            if let Some(v) = self.low.pop() {
                self.low_len -= 1;
                self.high.push(Reverse(v));
                self.high_len += 1;
            } else {
                break;
            }
        }
        while self.low_len < self.high_len {
            self.prune_high();
            if let Some(Reverse(v)) = self.high.pop() {
                self.high_len -= 1;
                self.low.push(v);
                self.low_len += 1;
            } else {
                break;
            }
        }
    }

    fn push(&mut self, x: f64) {
        let ox = OrdF64(x);
        self.prune_low();
        if self.low_len == 0 || ox <= *self.low.peek().unwrap() {
            self.low.push(ox);
            self.low_len += 1;
        } else {
            self.high.push(Reverse(ox));
            self.high_len += 1;
        }
        self.rebalance();
    }

    fn remove(&mut self, x: f64) {
        let ox = OrdF64(x);
        let k = ox.key();
        self.prune_low();
        if self.low_len > 0 && ox <= *self.low.peek().unwrap() {
            *self.tomb_low.entry(k).or_insert(0) += 1;
            self.low_len -= 1;
        } else {
            *self.tomb_high.entry(k).or_insert(0) += 1;
            self.high_len -= 1;
        }
        self.rebalance();
    }

    fn median(&mut self) -> f64 {
        self.prune_low();
        if self.len() % 2 == 1 {
            self.low.peek().unwrap().0
        } else {
            self.prune_high();
            (self.low.peek().unwrap().0 + self.high.peek().unwrap().0 .0) / 2.0
        }
    }
}

pub fn detect(frames: &[Frame], target_fps: Option<u32>) -> Vec<StutterEvent> {
    let target_ms = target_fps.filter(|&t| t > 0).map(|t| 1000.0 / t as f64);
    let mut window = SlidingMedian::default();
    let mut tail = 0usize; // indeks frame tertua yang masih di jendela
    let mut events: Vec<StutterEvent> = Vec::new();

    for (i, f) in frames.iter().enumerate() {
        while tail < i && frames[tail].t_s < f.t_s - WINDOW_S {
            window.remove(frames[tail].frame_ms);
            tail += 1;
        }
        let spike = window.len() >= MIN_WINDOW_FRAMES
            && f.frame_ms > SPIKE_FACTOR * window.median();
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
        window.push(f.frame_ms);
    }
    events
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
    fn sliding_median_matches_sorted_vec_with_duplicates() {
        let mut ms = Vec::new();
        for i in 0..400 {
            let v = match i % 7 {
                0 => 5.0,
                1 => 5.0,
                2 => 7.2,
                3 => 4.8,
                4 => 18.0,
                5 => 5.0,
                _ => 6.1,
            };
            ms.push(v);
        }
        let frames = frames_from_ms(&ms);
        let mut heap_med = SlidingMedian::default();
        let mut sorted: Vec<f64> = Vec::new();
        let mut tail = 0usize;
        for (i, f) in frames.iter().enumerate() {
            while tail < i && frames[tail].t_s < f.t_s - WINDOW_S {
                let x = frames[tail].frame_ms;
                heap_med.remove(x);
                let pos = sorted.partition_point(|&y| y < x);
                sorted.remove(pos);
                tail += 1;
            }
            if !sorted.is_empty() {
                let expected = if sorted.len() % 2 == 1 {
                    sorted[sorted.len() / 2]
                } else {
                    (sorted[sorted.len() / 2 - 1] + sorted[sorted.len() / 2]) / 2.0
                };
                assert!((heap_med.median() - expected).abs() < 1e-12);
            }
            heap_med.push(f.frame_ms);
            let pos = sorted.partition_point(|&y| y < f.frame_ms);
            sorted.insert(pos, f.frame_ms);
        }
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
