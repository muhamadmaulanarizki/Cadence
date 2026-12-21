use anyhow::Result;
use stabil::{apply, applylog, compare, game_detect, profile, record, report, session, win};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub enum ApplyEvent {
    Started { game: String },
    Updated { demoted_count: usize, demoted_names: Vec<String>, game_running: bool },
    Warning(String),
    Stopped { revert_errors: Vec<String> },
    Error(String),
}

pub struct ApplyWorker {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    rx: mpsc::Receiver<ApplyEvent>,
}

impl ApplyWorker {
    pub fn start(prof: profile::Profile, state_path: PathBuf) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();
        let (tx, rx) = mpsc::channel();

        let handle = std::thread::spawn(move || {
            use apply::SystemControl;
            let mut log = applylog::ApplyLog::open(&applylog::default_path(&state_path));
            let mut ctl = win::control::WinControl::new();
            let mut journal = match apply::Journal::load_or_new(&state_path) {
                Ok(j) => j,
                Err(e) => {
                    log.line(&format!("ERROR: failed to load journal: {e:#}"));
                    let _ = tx.send(ApplyEvent::Error(format!("Failed to load journal: {e:#}")));
                    return;
                }
            };

            if !journal.changes.is_empty() {
                let count = journal.changes.len();
                let errs = journal.revert_all(&mut ctl);
                log.leftovers(count, &errs);
                if !errs.is_empty() {
                    let _ = tx.send(ApplyEvent::Warning(format!(
                        "{} leftover changes could not be reverted.",
                        errs.len()
                    )));
                }
            }

            log.started(&prof);
            log.mark_seen(&journal.changes);
            let _ = tx.send(ApplyEvent::Started {
                game: prof.game.clone(),
            });

            let game_lower = prof.game.trim().to_ascii_lowercase();
            while !stop_bg.load(Ordering::SeqCst) {
                let procs = ctl.list_processes();
                let game_running = !game_lower.is_empty() && procs.iter().any(|(_, n)| *n == game_lower);
                let result = apply::apply_once_with_procs(&prof, &mut ctl, &mut journal, &procs);
                log.new_changes(&journal.changes);
                log.track_game(&procs, &prof.game);

                let mut names: Vec<String> = journal
                    .changes
                    .iter()
                    .filter_map(|c| match c {
                        apply::Change::Priority { name, .. } => Some(name.clone()),
                        _ => None,
                    })
                    .collect();
                names.sort();
                names.dedup();
                let demoted_count = journal
                    .changes
                    .iter()
                    .filter(|c| matches!(c, apply::Change::Priority { .. }))
                    .count();
                let _ = tx.send(ApplyEvent::Updated {
                    demoted_count,
                    demoted_names: names,
                    game_running,
                });

                if let Err(e) = result {
                    log.warn(&format!("{e:#}"));
                    let _ = tx.send(ApplyEvent::Warning(format!("{e:#}")));
                }

                for _ in 0..(prof.reapply_interval_s * 10) {
                    if stop_bg.load(Ordering::SeqCst) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }

            let count = journal.changes.len();
            let errs = journal.revert_all(&mut ctl);
            log.stopped(count, &errs);
            let _ = tx.send(ApplyEvent::Stopped { revert_errors: errs });
        });

        Self {
            stop,
            handle: Some(handle),
            rx,
        }
    }

    pub fn poll(&self) -> Vec<ApplyEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            out.push(ev);
        }
        out
    }

    pub fn stop_and_wait(&mut self) -> Vec<ApplyEvent> {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        self.poll()
    }

    pub fn is_finished(&self) -> bool {
        self.handle.as_ref().map(|h| h.is_finished()).unwrap_or(true)
    }
}

pub fn revert_leftovers(state_path: &std::path::Path) -> Result<(usize, Vec<String>)> {
    let mut ctl = win::control::WinControl::new();
    let mut journal = apply::Journal::load_or_new(state_path)?;
    let count = journal.changes.len();
    if count == 0 {
        return Ok((0, Vec::new()));
    }
    let errs = journal.revert_all(&mut ctl);
    Ok((count, errs))
}

#[derive(Debug, Clone)]
pub enum RecordEvent {
    State(record::RecordState),
    Finished { session_dir: PathBuf, reason: String },
    Error(String),
}

pub struct RecordWorker {
    stop: Arc<AtomicBool>,
    started_at: Instant,
    handle: Option<JoinHandle<()>>,
    rx: mpsc::Receiver<RecordEvent>,
}

impl RecordWorker {
    pub fn start(
        process: String,
        target_fps: Option<u32>,
        duration_secs: Option<u64>,
        sessions_root: PathBuf,
        presentmon_exe: PathBuf,
        stabilized: bool,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();
        let (tx, rx) = mpsc::channel();

        let handle = std::thread::spawn(move || {
            let res: Result<(PathBuf, String)> = (|| {
                let dir = session::SessionDir::new_timestamped(&sessions_root)?;
                let mut sampler = win::sampler::WinSampler::new()?;
                let clock = win::sampler::QpcClock::new();
                let tx_state = tx.clone();
                let reason = record::run_record_with_options(
                    &process,
                    target_fps,
                    &dir,
                    &mut win::presentmon::PresentMon::new(presentmon_exe),
                    &mut sampler,
                    &clock,
                    &mut win::presentmon::SysProbe::new(),
                    &stop_bg,
                    Duration::from_millis(250),
                    duration_secs.map(Duration::from_secs),
                    move |st| {
                        let _ = tx_state.send(RecordEvent::State(st));
                    },
                )?;
                if let Ok(mut meta) = dir.read_meta() {
                    meta.stabilized = Some(stabilized);
                    let _ = dir.write_meta(&meta);
                }
                Ok((dir.root, reason.as_str().to_string()))
            })();

            match res {
                Ok((session_dir, reason)) => {
                    let _ = tx.send(RecordEvent::Finished { session_dir, reason });
                }
                Err(e) => {
                    let _ = tx.send(RecordEvent::Error(format!("{e:#}")));
                }
            }
        });

        Self {
            stop,
            started_at: Instant::now(),
            handle: Some(handle),
            rx,
        }
    }

    pub fn elapsed_secs(&self) -> u64 {
        self.started_at.elapsed().as_secs()
    }

    pub fn poll(&self) -> Vec<RecordEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            out.push(ev);
        }
        out
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    pub fn stop_and_wait(&mut self) -> Vec<RecordEvent> {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        self.poll()
    }
}

pub fn spawn_load_report(dir: PathBuf) -> mpsc::Receiver<(PathBuf, Result<report::ReportData>)> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let res = session::SessionDir::open(&dir).and_then(|s| report::build(&s));
        let _ = tx.send((dir, res));
    });
    rx
}

pub fn spawn_compare(a: PathBuf, b: PathBuf) -> mpsc::Receiver<Result<compare::Comparison>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let res = (|| {
            let ra = report::build(&session::SessionDir::open(&a)?)?;
            let rb = report::build(&session::SessionDir::open(&b)?)?;
            compare::compare(&ra, &rb)
        })();
        let _ = tx.send(res);
    });
    rx
}

pub fn spawn_health_check() -> mpsc::Receiver<win::system::HealthSnapshot> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(win::system::health_snapshot());
    });
    rx
}

pub fn spawn_detect_games() -> mpsc::Receiver<Vec<game_detect::DetectedGame>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(win::games::scan_games());
    });
    rx
}

pub fn spawn_scan_custom_folder(dir: PathBuf) -> mpsc::Receiver<Vec<game_detect::DetectedGame>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(win::games::scan_custom_folder(&dir));
    });
    rx
}

pub fn spawn_install_presentmon(dest: PathBuf) -> mpsc::Receiver<Result<()>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(win::presentmon::download_latest(&dest));
    });
    rx
}

pub fn spawn_trim_ram(targets: Vec<String>, game: String) -> mpsc::Receiver<usize> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(win::system::trim_background_ram(&targets, &game));
    });
    rx
}

pub struct LiveHwWorker {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    rx: mpsc::Receiver<win::system::LiveHwSnapshot>,
}

impl LiveHwWorker {
    pub fn start() -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();
        let (tx, rx) = mpsc::channel();
        let handle = std::thread::spawn(move || {
            let mut sampler = win::system::LiveHwSampler::new();
            while !stop_bg.load(Ordering::SeqCst) {
                if tx.send(sampler.sample()).is_err() {
                    break;
                }
                for _ in 0..20 {
                    if stop_bg.load(Ordering::SeqCst) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        });
        Self {
            stop,
            handle: Some(handle),
            rx,
        }
    }

    pub fn poll_latest(&self) -> Option<win::system::LiveHwSnapshot> {
        let mut latest = None;
        while let Ok(v) = self.rx.try_recv() {
            latest = Some(v);
        }
        latest
    }
}

impl Drop for LiveHwWorker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

pub struct GameWatcher {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    rx: mpsc::Receiver<Option<(PathBuf, String)>>,
}

impl GameWatcher {
    pub fn start(targets: Vec<(PathBuf, String)>) -> Self {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();
        let (tx, rx) = mpsc::channel();
        let handle = std::thread::spawn(move || {
            let mut sys = System::new();
            let clean_targets: Vec<(PathBuf, String)> = targets
                .into_iter()
                .map(|(p, g)| (p, g.trim().to_ascii_lowercase()))
                .filter(|(_, g)| !g.is_empty())
                .collect();
            while !stop_bg.load(Ordering::SeqCst) {
                let matched = if clean_targets.is_empty() {
                    None
                } else {
                    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::new());
                    let running_names: Vec<String> = sys
                        .processes()
                        .values()
                        .map(|p| p.name().to_string_lossy().to_ascii_lowercase())
                        .collect();
                    clean_targets
                        .iter()
                        .find(|(_, g)| running_names.iter().any(|r| r == g))
                        .cloned()
                };
                if tx.send(matched).is_err() {
                    break;
                }
                for _ in 0..25 {
                    if stop_bg.load(Ordering::SeqCst) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        });
        Self {
            stop,
            handle: Some(handle),
            rx,
        }
    }

    pub fn poll_latest(&self) -> Option<Option<(PathBuf, String)>> {
        let mut latest = None;
        while let Ok(v) = self.rx.try_recv() {
            latest = Some(v);
        }
        latest
    }
}

impl Drop for GameWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}
