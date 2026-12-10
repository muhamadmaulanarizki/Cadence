//! stabil: rekam, diagnosa, dan stabilkan frame-time game di Windows.

use stabil::{apply, compare, profile, record, report, session, win};

use anyhow::Result;
use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "stabil", version, about = "Rekam, diagnosa, dan stabilkan frame-time game (tidak membaca, menulis, atau mengubah proses game)")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Rekam frame-time + telemetri sistem selama game berjalan (butuh Administrator)
    Record {
        /// Nama exe game, contoh: VALORANT-Win64-Shipping.exe
        #[arg(long)]
        process: String,
        /// Target FPS (mis. refresh rate monitor). Frame di bawah ini dihitung stutter.
        #[arg(long)]
        target_fps: Option<u32>,
        /// Folder induk untuk sesi (default: folder `sessions` di sebelah stabil.exe)
        #[arg(long)]
        out: Option<PathBuf>,
        /// Lokasi PresentMon.exe (default: di sebelah stabil.exe)
        #[arg(long)]
        presentmon: Option<PathBuf>,
    },
    /// Terapkan profil optimasi sampai Ctrl+C, lalu kembalikan semuanya (butuh Administrator)
    Apply {
        /// File profil TOML, contoh: profiles\valorant.toml
        #[arg(long)]
        profile: PathBuf,
    },
    /// Kembalikan perubahan yang tertinggal (kalau apply sempat crash)
    Revert,
    /// Bandingkan dua sesi (mis. sebelum vs sesudah apply)
    Compare {
        /// Sesi A (sebelum)
        a: PathBuf,
        /// Sesi B (sesudah)
        b: PathBuf,
    },
    /// Buat laporan dari folder sesi (teks di terminal + report.html)
    Report {
        /// Folder sesi, contoh: sessions\20261209-210000
        session: PathBuf,
    },
}

fn run() -> Result<i32> {
    match Cli::parse().cmd {
        Cmd::Record { process, target_fps, out, presentmon } => {
            let out = match out {
                Some(o) => o,
                None => session::default_sessions_dir(&std::env::current_exe()?),
            };
            record_cmd(&process, target_fps, &out, presentmon)
        }
        Cmd::Apply { profile } => apply_cmd(Some(&profile)),
        Cmd::Revert => apply_cmd(None),
        Cmd::Compare { a, b } => {
            let ra = report::build(&session::SessionDir::open(&a)?)?;
            let rb = report::build(&session::SessionDir::open(&b)?)?;
            println!("A = {}\nB = {}\n", a.display(), b.display());
            print!("{}", compare::render_compare(&compare::compare(&ra, &rb)?));
            Ok(0)
        }
        Cmd::Report { session } => {
            let dir = session::SessionDir::open(&session)?;
            let data = report::build(&dir)?;
            print!("{}", report::render_text(&data));
            std::fs::write(dir.report_html(), report::render_html(&data))?;
            println!("\nLaporan HTML: {}", dir.report_html().display());
            Ok(0)
        }
    }
}

#[cfg(any(windows, feature = "wincheck"))]
fn record_cmd(process: &str, target_fps: Option<u32>, out: &std::path::Path, presentmon: Option<PathBuf>) -> Result<i32> {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use win::presentmon::{PresentMon, SysProbe, RELEASES_URL};

    if !win::system::is_elevated() {
        eprintln!("stabil record butuh hak Administrator (untuk sesi ETW PresentMon).\nKlik kanan terminal -> Run as administrator, lalu jalankan lagi.");
        return Ok(2);
    }
    let pm = match presentmon {
        Some(p) => p,
        None => std::env::current_exe()?.with_file_name("PresentMon.exe"),
    };
    if !pm.is_file() {
        eprintln!("PresentMon.exe tidak ditemukan di {}.\nUnduh console app dari {RELEASES_URL}, ganti namanya jadi PresentMon.exe, dan taruh di sebelah stabil.exe.", pm.display());
        return Ok(2);
    }

    let stop = Arc::new(AtomicBool::new(false));
    let s2 = stop.clone();
    ctrlc::set_handler(move || s2.store(true, Ordering::SeqCst))?;

    let dir = session::SessionDir::new_timestamped(out)?;
    let mut sampler = win::sampler::WinSampler::new()?;
    let clock = win::sampler::QpcClock::new();
    let reason = record::run_record(
        process,
        target_fps,
        &dir,
        &mut PresentMon::new(pm),
        &mut sampler,
        &clock,
        &mut SysProbe::new(),
        &stop,
        std::time::Duration::from_millis(250),
    )?;
    println!("\nRekaman selesai ({}). Folder sesi: {}", reason.as_str(), dir.root.display());
    println!("Lanjut: stabil report \"{}\"", dir.root.display());
    Ok(0)
}

#[cfg(any(windows, feature = "wincheck"))]
fn state_path() -> Result<PathBuf> {
    Ok(std::env::current_exe()?.with_file_name("state.json"))
}

#[cfg(any(windows, feature = "wincheck"))]
fn print_revert(errors: &[String], what: &str) {
    if errors.is_empty() {
        println!("{what}: semua perubahan sudah dikembalikan.");
    } else {
        eprintln!("{what}: {} perubahan gagal dikembalikan (jalankan `stabil revert` untuk mencoba lagi):", errors.len());
        for e in errors {
            eprintln!("  - {e}");
        }
    }
}

/// `profile` None = hanya revert.
#[cfg(any(windows, feature = "wincheck"))]
fn apply_cmd(profile_path: Option<&std::path::Path>) -> Result<i32> {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    if !win::system::is_elevated() {
        eprintln!("stabil apply/revert butuh hak Administrator (untuk mengubah prioritas proses lain dan power plan).");
        return Ok(2);
    }
    use stabil::apply::SystemControl;
    let mut ctl = win::control::WinControl::new();
    let mut journal = apply::Journal::load_or_new(&state_path()?)?;
    let mut log = stabil::applylog::ApplyLog::open(&stabil::applylog::default_path(&state_path()?));
    if !journal.changes.is_empty() {
        let count = journal.changes.len();
        println!("Ditemukan {count} perubahan dari sesi sebelumnya yang belum dikembalikan. Mengembalikan dulu...");
        let errs = journal.revert_all(&mut ctl);
        log.leftovers(count, &errs);
        print_revert(&errs, "Revert sesi lama");
        if !errs.is_empty() {
            return Ok(1);
        }
    } else if profile_path.is_none() {
        println!("Tidak ada perubahan yang perlu dikembalikan.");
    }
    let Some(path) = profile_path else { return Ok(0) };

    let prof = profile::load_profile(&std::fs::read_to_string(path)?)?;
    let stop = Arc::new(AtomicBool::new(false));
    let s2 = stop.clone();
    ctrlc::set_handler(move || s2.store(true, Ordering::SeqCst))?;

    println!("Profil aktif untuk {}. Proses game/anti-cheat tidak disentuh. Tekan Ctrl+C untuk berhenti dan mengembalikan semua.", prof.game);
    log.started(&prof);
    log.mark_seen(&journal.changes);
    while !stop.load(Ordering::SeqCst) {
        let procs = ctl.list_processes();
        let result = apply::apply_once_with_procs(&prof, &mut ctl, &mut journal, &procs);
        log.new_changes(&journal.changes);
        log.track_game(&procs, &prof.game);
        match result {
            Ok(0) => {}
            Ok(n) => println!("{n} perubahan baru diterapkan (total tercatat: {}).", journal.changes.len()),
            Err(e) => {
                log.warn(&format!("{e:#}"));
                eprintln!("Peringatan: {e:#}");
            }
        }
        for _ in 0..prof.reapply_interval_s * 10 {
            if stop.load(Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
    let count = journal.changes.len();
    let errs = journal.revert_all(&mut ctl);
    log.stopped(count, &errs);
    print_revert(&errs, "Selesai");
    Ok(if errs.is_empty() { 0 } else { 1 })
}

#[cfg(not(any(windows, feature = "wincheck")))]
fn apply_cmd(_: Option<&std::path::Path>) -> Result<i32> {
    eprintln!("stabil apply/revert hanya berjalan di Windows.");
    Ok(2)
}

#[cfg(not(any(windows, feature = "wincheck")))]
fn record_cmd(_: &str, _: Option<u32>, _: &std::path::Path, _: Option<PathBuf>) -> Result<i32> {
    eprintln!("stabil record hanya berjalan di Windows.");
    Ok(2)
}

fn main() {
    match run() {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("Error: {e:#}");
            std::process::exit(1);
        }
    }
}
