//! Implementasi khusus Windows. Hanya memakai API terdokumentasi (tanpa driver kernel).
//! Logika murni (tanpa cfg) bisa dites di semua platform.

pub mod cpu;
#[cfg(any(windows, feature = "wincheck"))]
pub mod gpu;
#[cfg(any(windows, feature = "wincheck"))]
pub mod pdh;
#[cfg(any(windows, feature = "wincheck"))]
pub mod system;
#[cfg(any(windows, feature = "wincheck"))]
pub mod sampler;
#[cfg(any(windows, feature = "wincheck"))]
pub mod presentmon;
#[cfg(any(windows, feature = "wincheck"))]
pub mod control;
#[cfg(any(windows, feature = "wincheck"))]
pub mod scan;
#[cfg(any(windows, feature = "wincheck"))]
pub mod games;
#[cfg(any(windows, feature = "wincheck"))]
pub mod tray;
