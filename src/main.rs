//! stabil: rekam, diagnosa, dan stabilkan frame-time game di Windows.

mod apply;
mod causes;
mod model;
mod presentmon_csv;
mod profile;
#[cfg_attr(not(any(windows, feature = "wincheck")), allow(dead_code))]
mod record;
mod report;
#[cfg_attr(not(any(windows, feature = "wincheck")), allow(dead_code))]
mod session;
mod stats;
mod stutter;
mod telemetry_io;
#[cfg_attr(not(any(windows, feature = "wincheck")), allow(dead_code))]
mod win;

use anyhow::Result;
use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "stabil", version, about = "Rekam, diagnosa, dan stabilkan frame-time game (aman untuk anti-cheat: tidak menyentuh proses game)")]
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
        /// Folder induk untuk sesi
        #[arg(long, default_value = "sessions")]
        out: PathBuf,
        /// Lokasi PresentMon.exe (default: di sebelah stabil.exe)
        #[arg(long)]
        presentmon: Option<PathBuf>,
    },
    /// Buat laporan dari folder sesi (teks di terminal + report.html)
    Report {
        /// Folder sesi, contoh: sessions\20261209-210000
        session: PathBuf,
    },
}

fn run() -> Result<i32> {
    match Cli::parse().cmd {
        Cmd::Record { process, target_fps, out, presentmon } => record_cmd(&process, target_fps, &out, presentmon),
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
