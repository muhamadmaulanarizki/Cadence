//! stabil: rekam, diagnosa, dan stabilkan frame-time game di Windows.

mod causes;
mod model;
mod presentmon_csv;
mod record;
mod report;
mod session;
mod stats;
mod stutter;
mod telemetry_io;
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
    /// Buat laporan dari folder sesi (teks di terminal + report.html)
    Report {
        /// Folder sesi, contoh: sessions\20261209-210000
        session: PathBuf,
    },
}

fn run() -> Result<i32> {
    match Cli::parse().cmd {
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

fn main() {
    match run() {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("Error: {e:#}");
            std::process::exit(1);
        }
    }
}
