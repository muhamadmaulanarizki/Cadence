//! stabil core library shared by the CLI (`stabil`) and desktop GUI (`stabil-gui`).

#[cfg_attr(not(any(windows, feature = "wincheck")), allow(dead_code))]
pub mod apply;
#[cfg_attr(not(any(windows, feature = "wincheck")), allow(dead_code))]
pub mod applylog;
pub mod causes;
pub mod compare;
pub mod game_detect;
pub mod model;
pub mod presentmon_csv;
#[cfg_attr(not(any(windows, feature = "wincheck")), allow(dead_code))]
pub mod profile;
#[cfg_attr(not(any(windows, feature = "wincheck")), allow(dead_code))]
pub mod record;
pub mod report;
#[cfg_attr(not(any(windows, feature = "wincheck")), allow(dead_code))]
pub mod session;
pub mod settings;
pub mod stats;
pub mod stutter;
pub mod telemetry_io;
#[cfg_attr(not(any(windows, feature = "wincheck")), allow(dead_code))]
pub mod win;
