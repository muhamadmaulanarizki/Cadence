//! Topologi CPU hybrid (P-core / E-core), beban per core, MHz dan batas throttle.

/// Pisahkan logical CPU berdasarkan `EfficiencyClass` per logical CPU.
/// Kelas tertinggi = P-core. Kalau semua kelas sama (CPU non-hybrid), semua dianggap P.
/// Return (indeks P, indeks E).
pub fn split_pe(classes: &[u8]) -> (Vec<usize>, Vec<usize>) {
    let Some(&top) = classes.iter().max() else { return (vec![], vec![]) };
    let p = (0..classes.len()).filter(|&i| classes[i] == top).collect();
    let e = (0..classes.len()).filter(|&i| classes[i] != top).collect();
    (p, e)
}

/// Nama instance PDH "Processor Information" berbentuk "grup,indeks" (mis. "0,5").
/// Return indeks logical CPU global (grup*64 + indeks), atau None untuk "_Total"/"0,_Total".
pub fn parse_pdh_cpu_instance(name: &str) -> Option<usize> {
    let (group, idx) = name.split_once(',')?;
    Some(group.trim().parse::<usize>().ok()? * 64 + idx.trim().parse::<usize>().ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pe_split_hybrid() {
        assert_eq!(split_pe(&[1, 1, 0, 0, 0]), (vec![0, 1], vec![2, 3, 4]));
    }

    #[test]
    fn pe_split_uniform() {
        assert_eq!(split_pe(&[0, 0]), (vec![0, 1], vec![]));
    }

    #[test]
    fn pe_split_empty() {
        assert_eq!(split_pe(&[]), (vec![], vec![]));
    }

    #[test]
    fn pdh_instance_names() {
        assert_eq!(parse_pdh_cpu_instance("0,5"), Some(5));
        assert_eq!(parse_pdh_cpu_instance("1,2"), Some(66));
        assert_eq!(parse_pdh_cpu_instance("_Total"), None);
        assert_eq!(parse_pdh_cpu_instance("0,_Total"), None);
    }
}

#[cfg(any(windows, feature = "wincheck"))]
pub use imp::*;

#[cfg(any(windows, feature = "wincheck"))]
mod imp {
    use windows::Win32::System::Power::{CallNtPowerInformation, ProcessorInformation, PROCESSOR_POWER_INFORMATION};
    use windows::Win32::System::SystemInformation::{
        GetLogicalProcessorInformationEx, RelationProcessorCore, SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
    };

    /// Topologi: efficiency class per logical CPU dan jumlah core fisik P/E.
    pub struct Topology {
        pub classes: Vec<u8>,
        pub p_logical: Vec<usize>,
        pub e_logical: Vec<usize>,
        pub p_cores: usize,
        pub e_cores: usize,
    }

    pub fn topology() -> anyhow::Result<Topology> {
        let mut len = 0u32;
        // Panggilan pertama hanya untuk menanyakan ukuran buffer (memang gagal dengan ERROR_INSUFFICIENT_BUFFER).
        let _ = unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, None, &mut len) };
        let mut buf = vec![0u8; len as usize];
        unsafe {
            GetLogicalProcessorInformationEx(
                RelationProcessorCore,
                Some(buf.as_mut_ptr() as *mut SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX),
                &mut len,
            )?;
        }
        // (efficiency class, daftar logical CPU) per core fisik
        let mut cores: Vec<(u8, Vec<usize>)> = Vec::new();
        let mut off = 0usize;
        while off + std::mem::size_of::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>() <= len as usize {
            let item = unsafe { &*(buf.as_ptr().add(off) as *const SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX) };
            if item.Size == 0 {
                break;
            }
            if item.Relationship == RelationProcessorCore {
                let pr = unsafe { &item.Anonymous.Processor };
                let gcount = pr.GroupCount.max(1) as usize;
                let masks = unsafe { std::slice::from_raw_parts(pr.GroupMask.as_ptr(), gcount) };
                let mut logical = Vec::new();
                for m in masks {
                    for bit in 0..64usize {
                        if (m.Mask >> bit) & 1 == 1 {
                            logical.push(m.Group as usize * 64 + bit);
                        }
                    }
                }
                cores.push((pr.EfficiencyClass, logical));
            }
            off += item.Size as usize;
        }
        let n = cores.iter().flat_map(|c| c.1.iter()).max().map(|m| m + 1).unwrap_or(0);
        let mut classes = vec![0u8; n];
        for (class, logical) in &cores {
            for &l in logical {
                classes[l] = *class;
            }
        }
        let (p_logical, e_logical) = super::split_pe(&classes);
        let top = cores.iter().map(|c| c.0).max().unwrap_or(0);
        let p_cores = cores.iter().filter(|c| c.0 == top).count();
        Ok(Topology { classes, p_logical, e_logical, p_cores, e_cores: cores.len() - p_cores })
    }

    /// MHz saat ini, batas MHz (MaxMhz × batas throttle termal), dan MHz maksimum per logical CPU.
    pub fn power_info(n_logical: usize) -> Vec<PROCESSOR_POWER_INFORMATION> {
        let mut buf = Vec::new();
        if power_info_into(&mut buf, n_logical) { buf } else { Vec::new() }
    }

    pub fn power_info_into(buf: &mut Vec<PROCESSOR_POWER_INFORMATION>, n_logical: usize) -> bool {
        let needed = n_logical.max(1);
        if buf.len() != needed {
            buf.resize(needed, PROCESSOR_POWER_INFORMATION::default());
        }
        let bytes = (buf.len() * std::mem::size_of::<PROCESSOR_POWER_INFORMATION>()) as u32;
        let st = unsafe {
            CallNtPowerInformation(ProcessorInformation, None, 0, Some(buf.as_mut_ptr() as *mut _), bytes)
        };
        st.is_ok()
    }
}
