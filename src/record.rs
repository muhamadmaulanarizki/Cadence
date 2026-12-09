//! Orkestrasi rekaman (lintas platform). Implementasi Windows ada di `crate::win`.

use crate::model::TelemetrySample;

pub trait Sampler {
    fn sample(&mut self) -> TelemetrySample;
    /// (nama CPU, jumlah P-core, jumlah E-core, nama GPU, total RAM MB)
    fn meta_info(&self) -> (String, usize, usize, Option<String>, u64);
}

pub trait Clock {
    fn now_s(&self) -> f64;
    fn qpc_freq(&self) -> f64;
}
