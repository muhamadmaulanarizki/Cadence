//! Orkestrasi rekaman (lintas platform). Implementasi Windows ada di `crate::win`.

use crate::model::{SessionMeta, TelemetrySample};
use crate::session::SessionDir;
use crate::telemetry_io::TelemetryWriter;
use anyhow::Result;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub trait Sampler {
    fn sample(&mut self) -> TelemetrySample;
    /// (nama CPU, jumlah P-core, jumlah E-core, nama GPU, total RAM MB)
    fn meta_info(&self) -> (String, usize, usize, Option<String>, u64);
}

pub trait Clock {
    fn now_s(&self) -> f64;
    fn qpc_freq(&self) -> f64;
}

/// Sumber frame (PresentMon) yang menulis CSV ke `out_csv`.
pub trait FrameSource {
    fn start(&mut self, process: &str, out_csv: &Path) -> Result<()>;
    fn is_running(&mut self) -> bool;
    fn stop(&mut self) -> Result<()>;
}

pub trait ProcessProbe {
    fn is_running(&mut self, process: &str) -> bool;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordState {
    WaitingForTarget,
    Recording,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndReason {
    CtrlC,
    TargetExited,
    SourceDied,
    DurationReached,
}

impl EndReason {
    pub fn as_str(&self) -> &'static str {
        match self {
            EndReason::CtrlC => "ctrl_c",
            EndReason::TargetExited => "target_exited",
            EndReason::SourceDied => "presentmon_died",
            EndReason::DurationReached => "duration_reached",
        }
    }
}

/// Cek proses target tiap N tick (proses enumerasi relatif mahal).
pub const PROBE_EVERY_TICKS: u32 = 4;

#[allow(clippy::too_many_arguments)]
pub fn run_record(
    process: &str,
    target_fps: Option<u32>,
    dir: &SessionDir,
    src: &mut dyn FrameSource,
    sampler: &mut dyn Sampler,
    clock: &dyn Clock,
    probe: &mut dyn ProcessProbe,
    stop: &AtomicBool,
    tick: Duration,
) -> Result<EndReason> {
    run_record_with_status(process, target_fps, dir, src, sampler, clock, probe, stop, tick, |_| {})
}

#[allow(clippy::too_many_arguments)]
pub fn run_record_with_status(
    process: &str,
    target_fps: Option<u32>,
    dir: &SessionDir,
    src: &mut dyn FrameSource,
    sampler: &mut dyn Sampler,
    clock: &dyn Clock,
    probe: &mut dyn ProcessProbe,
    stop: &AtomicBool,
    tick: Duration,
    on_state: impl FnMut(RecordState),
) -> Result<EndReason> {
    run_record_with_options(process, target_fps, dir, src, sampler, clock, probe, stop, tick, None, on_state)
}

#[allow(clippy::too_many_arguments)]
pub fn run_record_with_options(
    process: &str,
    target_fps: Option<u32>,
    dir: &SessionDir,
    src: &mut dyn FrameSource,
    sampler: &mut dyn Sampler,
    clock: &dyn Clock,
    probe: &mut dyn ProcessProbe,
    stop: &AtomicBool,
    tick: Duration,
    duration_limit: Option<Duration>,
    mut on_state: impl FnMut(RecordState),
) -> Result<EndReason> {
    let started = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    let finish = |reason: EndReason, sampler: &dyn Sampler| -> Result<EndReason> {
        let (cpu_name, p_cores, e_cores, gpu_name, ram_total_mb) = sampler.meta_info();
        dir.write_meta(&SessionMeta {
            process: process.to_string(),
            target_fps,
            started: started.clone(),
            ended_by: reason.as_str().to_string(),
            cpu_name,
            p_cores,
            e_cores,
            gpu_name,
            ram_total_mb,
            qpc_freq: clock.qpc_freq(),
            label: None,
            stabilized: None,
            power_plan: None,
        })?;
        Ok(reason)
    };

    // 1. Tunggu game berjalan.
    on_state(RecordState::WaitingForTarget);
    let mut announced = false;
    while !probe.is_running(process) {
        if stop.load(Ordering::SeqCst) {
            return finish(EndReason::CtrlC, sampler);
        }
        if !announced {
            println!("Menunggu {process} berjalan... (Ctrl+C untuk batal)");
            announced = true;
        }
        std::thread::sleep(tick * PROBE_EVERY_TICKS);
    }

    // 2. Rekam.
    let mut writer = TelemetryWriter::create(&dir.telemetry_csv())?;
    src.start(process, &dir.frames_csv())?;
    on_state(RecordState::Recording);
    println!("Merekam {process}. Tekan Ctrl+C untuk berhenti.");
    let mut n: u32 = 0;
    let rec_started = Instant::now();
    let mut next_tick = Instant::now() + tick;
    let reason = loop {
        if stop.load(Ordering::SeqCst) {
            break EndReason::CtrlC;
        }
        if duration_limit.is_some_and(|d| rec_started.elapsed() >= d) {
            break EndReason::DurationReached;
        }
        writer.write(&sampler.sample())?;
        n = n.wrapping_add(1);
        if !src.is_running() {
            break if probe.is_running(process) { EndReason::SourceDied } else { EndReason::TargetExited };
        }
        if n.is_multiple_of(PROBE_EVERY_TICKS) && !probe.is_running(process) {
            break EndReason::TargetExited;
        }
        let now = Instant::now();
        if next_tick > now {
            std::thread::sleep(next_tick - now);
        } else {
            next_tick = now;
        }
        next_tick += tick;
    };

    // 3. Selesaikan: hentikan PresentMon dulu supaya CSV-nya di-flush, lalu tulis meta.
    if let Err(e) = src.stop() {
        eprintln!("Peringatan: gagal menghentikan PresentMon dengan rapi: {e:#}");
    }
    drop(writer);
    finish(reason, sampler)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Arc;

    #[derive(Default)]
    struct Log {
        started: bool,
        stopped: bool,
        probe_calls_before_start: usize,
    }

    struct FakeSource {
        log: Rc<RefCell<Log>>,
        alive_for: Option<usize>,
        polls: usize,
    }
    impl FrameSource for FakeSource {
        fn start(&mut self, _: &str, _: &Path) -> Result<()> {
            self.log.borrow_mut().started = true;
            Ok(())
        }
        fn is_running(&mut self) -> bool {
            self.polls += 1;
            self.alive_for.is_none_or(|n| self.polls <= n)
        }
        fn stop(&mut self) -> Result<()> {
            self.log.borrow_mut().stopped = true;
            Ok(())
        }
    }

    /// Mengembalikan nilai dari `script` berurutan; setelah habis, nilai terakhir terus.
    struct ScriptProbe {
        script: Vec<bool>,
        i: usize,
        log: Rc<RefCell<Log>>,
    }
    impl ProcessProbe for ScriptProbe {
        fn is_running(&mut self, _: &str) -> bool {
            if !self.log.borrow().started {
                self.log.borrow_mut().probe_calls_before_start += 1;
            }
            let v = self.script[self.i.min(self.script.len() - 1)];
            self.i += 1;
            v
        }
    }

    struct FakeSampler(f64);
    impl Sampler for FakeSampler {
        fn sample(&mut self) -> TelemetrySample {
            self.0 += 0.25;
            TelemetrySample { t_s: self.0, ..Default::default() }
        }
        fn meta_info(&self) -> (String, usize, usize, Option<String>, u64) {
            ("cpu".into(), 6, 8, None, 20480)
        }
    }

    struct FakeClock;
    impl Clock for FakeClock {
        fn now_s(&self) -> f64 {
            0.0
        }
        fn qpc_freq(&self) -> f64 {
            10_000_000.0
        }
    }

    fn run(script: Vec<bool>, alive_for: Option<usize>, stop: Arc<AtomicBool>) -> (EndReason, Rc<RefCell<Log>>, SessionDir, tempfile::TempDir) {
        let tmp = tempfile::tempdir().unwrap();
        let dir = SessionDir { root: tmp.path().to_path_buf() };
        let log = Rc::new(RefCell::new(Log::default()));
        let mut src = FakeSource { log: log.clone(), alive_for, polls: 0 };
        let mut probe = ScriptProbe { script, i: 0, log: log.clone() };
        let r = run_record("game.exe", Some(144), &dir, &mut src, &mut FakeSampler(0.0), &FakeClock, &mut probe, &stop, Duration::from_millis(1)).unwrap();
        (r, log, dir, tmp)
    }

    #[test]
    fn stop_when_target_exits() {
        let (r, log, dir, _t) = run(vec![true, true, true, true, true, false], None, Arc::new(AtomicBool::new(false)));
        assert_eq!(r, EndReason::TargetExited);
        assert!(log.borrow().stopped);
        assert!(!crate::telemetry_io::read_telemetry(&dir.telemetry_csv()).unwrap().is_empty());
        let meta = dir.read_meta().unwrap();
        assert_eq!(meta.ended_by, "target_exited");
        assert_eq!(meta.qpc_freq, 10_000_000.0);
        assert_eq!(meta.target_fps, Some(144));
        assert_eq!((meta.p_cores, meta.e_cores), (6, 8));
    }

    #[test]
    fn ctrl_c_finalizes_session() {
        let stop = Arc::new(AtomicBool::new(false));
        let s2 = stop.clone();
        let h = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            s2.store(true, Ordering::SeqCst);
        });
        let (r, log, dir, _t) = run(vec![true], None, stop);
        h.join().unwrap();
        assert_eq!(r, EndReason::CtrlC);
        assert!(log.borrow().stopped);
        assert_eq!(dir.read_meta().unwrap().ended_by, "ctrl_c");
    }

    #[test]
    fn waits_for_target() {
        let (_, log, _, _t) = run(vec![false, false, false, true, false], None, Arc::new(AtomicBool::new(false)));
        assert_eq!(log.borrow().probe_calls_before_start, 4);
        assert!(log.borrow().started);
    }

    #[test]
    fn ctrl_c_while_waiting_does_not_start_source() {
        let stop = Arc::new(AtomicBool::new(true));
        let (r, log, dir, _t) = run(vec![false], None, stop);
        assert_eq!(r, EndReason::CtrlC);
        assert!(!log.borrow().started && !log.borrow().stopped);
        assert_eq!(dir.read_meta().unwrap().ended_by, "ctrl_c");
    }

    #[test]
    fn source_died() {
        let (r, log, dir, _t) = run(vec![true], Some(3), Arc::new(AtomicBool::new(false)));
        assert_eq!(r, EndReason::SourceDied);
        assert!(log.borrow().stopped);
        assert_eq!(dir.read_meta().unwrap().ended_by, "presentmon_died");
    }

    #[test]
    fn source_died_because_target_exited() {
        // PresentMon (--terminate_on_proc_exit) keluar lebih dulu sebelum probe berkala sempat melihat.
        let (r, _, _, _t) = run(vec![true, false], Some(1), Arc::new(AtomicBool::new(false)));
        assert_eq!(r, EndReason::TargetExited);
    }

    #[test]
    fn stops_when_duration_limit_reached() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = SessionDir { root: tmp.path().to_path_buf() };
        let log = Rc::new(RefCell::new(Log::default()));
        let mut src = FakeSource { log: log.clone(), alive_for: None, polls: 0 };
        let mut probe = ScriptProbe { script: vec![true], i: 0, log: log.clone() };
        let r = run_record_with_options(
            "game.exe",
            Some(144),
            &dir,
            &mut src,
            &mut FakeSampler(0.0),
            &FakeClock,
            &mut probe,
            &Arc::new(AtomicBool::new(false)),
            Duration::from_millis(2),
            Some(Duration::from_millis(15)),
            |_| {},
        )
        .unwrap();
        assert_eq!(r, EndReason::DurationReached);
        assert!(log.borrow().stopped);
        assert_eq!(dir.read_meta().unwrap().ended_by, "duration_reached");
    }
}
