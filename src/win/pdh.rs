//! Pembungkus kecil Performance Data Helper (PDH).

use anyhow::{bail, Result};
use windows::core::{HSTRING, PCWSTR, PWSTR};
use windows::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
    PdhGetFormattedCounterValue, PdhOpenQueryW, PDH_CSTATUS_VALID_DATA, PDH_FMT_COUNTERVALUE,
    PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_MORE_DATA,
};

pub struct Query {
    h: isize,
}

pub struct Counter(isize);

impl Query {
    pub fn open() -> Result<Self> {
        let mut h = 0isize;
        let st = unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut h) };
        if st != 0 {
            bail!("PdhOpenQuery gagal: 0x{st:08x}");
        }
        Ok(Self { h })
    }

    /// Menambahkan counter berdasarkan nama bahasa Inggris (tidak terpengaruh bahasa Windows).
    /// None kalau counter tidak ada di sistem ini.
    pub fn add(&self, path: &str) -> Option<Counter> {
        let mut c = 0isize;
        let st = unsafe { PdhAddEnglishCounterW(self.h, &HSTRING::from(path), 0, &mut c) };
        (st == 0).then_some(Counter(c))
    }

    pub fn collect(&self) {
        unsafe {
            PdhCollectQueryData(self.h);
        }
    }
}

impl Drop for Query {
    fn drop(&mut self) {
        unsafe {
            PdhCloseQuery(self.h);
        }
    }
}

impl Counter {
    pub fn value(&self) -> Option<f64> {
        let mut v = PDH_FMT_COUNTERVALUE::default();
        let st = unsafe { PdhGetFormattedCounterValue(self.0, PDH_FMT_DOUBLE, None, &mut v) };
        if st == 0 && v.CStatus == PDH_CSTATUS_VALID_DATA {
            Some(unsafe { v.Anonymous.doubleValue })
        } else {
            None
        }
    }

    /// Nilai semua instance (counter wildcard `(*)`) dengan buffer yang bisa dipakai ulang.
    pub fn collect_array(&self, buf: &mut Vec<u64>, mut cb: impl FnMut(&str, f64)) {
        let mut size = 0u32;
        let mut count = 0u32;
        let st = unsafe { PdhGetFormattedCounterArrayW(self.0, PDH_FMT_DOUBLE, &mut size, &mut count, None) };
        if st != PDH_MORE_DATA || size == 0 {
            return;
        }
        let needed = (size as usize).div_ceil(8);
        if buf.len() < needed {
            buf.resize(needed, 0);
        }
        let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
        let st = unsafe { PdhGetFormattedCounterArrayW(self.0, PDH_FMT_DOUBLE, &mut size, &mut count, Some(items)) };
        if st != 0 {
            return;
        }
        let slice = unsafe { std::slice::from_raw_parts(items, count as usize) };
        for it in slice {
            if it.FmtValue.CStatus == PDH_CSTATUS_VALID_DATA {
                cb(&pwstr(it.szName), unsafe { it.FmtValue.Anonymous.doubleValue });
            }
        }
    }

    /// Nilai semua instance (counter wildcard `(*)`) sebagai (nama instance, nilai).
    pub fn array(&self) -> Vec<(String, f64)> {
        let mut buf = Vec::new();
        let mut out = Vec::new();
        self.collect_array(&mut buf, |name, val| out.push((name.to_string(), val)));
        out
    }
}

fn pwstr(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    unsafe { p.to_string().unwrap_or_default() }
}
