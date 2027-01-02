//! Pembacaan sysfs/procfs: CPU, GPU, suhu, baterai.
use crate::util::*;
use std::fs;

fn names(dir: &str, prefix: &str) -> Vec<String> {
    let mut v: Vec<String> = match fs::read_dir(dir) {
        Ok(rd) => rd.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with(prefix)).collect(),
        Err(_) => vec![],
    };
    v.sort();
    v
}

const CPUF: &str = "/sys/devices/system/cpu/cpufreq";

/// Nilai field /proc/meminfo dalam kB (mis. "MemTotal"), 0 bila tidak ada.
pub fn meminfo_kb(key: &str) -> i64 {
    let s = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    for l in s.lines() {
        let mut it = l.split_whitespace();
        if it.next() == Some(&format!("{}:", key)) {
            return it.next().and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
        }
    }
    0
}

/// Frekuensi CPU tertinggi saat ini / maksimum (kHz).
pub fn cpu_freq_max(file: &str) -> i64 {
    let mut m = 0;
    for p in names(CPUF, "policy") {
        if let Some(v) = read_i64(&format!("{}/{}/{}", CPUF, p, file)) {
            if v > m {
                m = v;
            }
        }
    }
    m
}

/// Sampler beban CPU dari /proc/stat (selisih antar panggilan).
pub struct CpuLoad {
    tot: u64,
    idle: u64,
}
impl CpuLoad {
    pub fn new() -> Self {
        CpuLoad { tot: 0, idle: 0 }
    }
    pub fn sample(&mut self) -> i64 {
        let s = fs::read_to_string("/proc/stat").unwrap_or_default();
        let l = s.lines().next().unwrap_or("");
        let f: Vec<u64> = l.split_whitespace().skip(1).filter_map(|x| x.parse().ok()).collect();
        let tot: u64 = f.iter().sum();
        let idle = f.get(3).copied().unwrap_or(0) + f.get(4).copied().unwrap_or(0);
        let dt = tot.saturating_sub(self.tot) as i64;
        let di = idle.saturating_sub(self.idle) as i64;
        let load = if dt > 0 { (100 * (dt - di) / dt).clamp(0, 100) } else { 0 };
        self.tot = tot;
        self.idle = idle;
        load
    }
}

const GPU_LOAD: [&str; 6] = [
    "/sys/kernel/ged/hal/gpu_utilization",
    "/sys/module/ged/parameters/gpu_loading",
    "/proc/mali/utilization",
    "/sys/class/kgsl/kgsl-3d0/gpu_busy_percentage",
    "/sys/kernel/gpu/gpu_busy",
    "/sys/class/devfreq/13000000.mali/load",
];

fn first_num(path: &str) -> Option<i64> {
    let b = fs::read(path).ok()?;
    let b = &b[..b.len().min(200)];
    let s: String = b.iter().map(|&c| if c.is_ascii_digit() || c == b'\n' { c as char } else { ' ' }).collect();
    let t = s.lines().next()?.split_whitespace().next()?;
    t.parse().ok()
}

/// Sumber beban GPU pertama yang terbaca (dipilih sekali saat mulai).
pub fn gpu_load_src() -> Option<&'static str> {
    GPU_LOAD.iter().copied().find(|p| first_num(p).is_some())
}
pub fn gpu_load(src: Option<&str>) -> i64 {
    match src.and_then(first_num) {
        Some(v) => v.min(100),
        None => -1,
    }
}

/// Direktori devfreq GPU (kgsl dulu, lalu devfreq bernama gpu/mali/kgsl/g3d).
pub fn gpu_dir() -> Option<String> {
    let k = "/sys/class/kgsl/kgsl-3d0/devfreq";
    if exists(k) {
        return Some(k.to_string());
    }
    for n in names("/sys/class/devfreq", "") {
        if ["gpu", "mali", "kgsl", "g3d"].iter().any(|k| n.contains(k)) {
            return Some(format!("/sys/class/devfreq/{}", n));
        }
    }
    None
}

fn to_hz(v: i64) -> i64 {
    if v < 10_000_000 {
        v * 1000
    } else {
        v
    }
}

/// Angka >=5 digit terakhir di file (setelah non-digit dianggap pemisah).
fn last_long_num(path: &str) -> Option<i64> {
    let s = fs::read_to_string(path).ok()?;
    let mut best = None;
    for t in s.split(|c: char| !c.is_ascii_digit()) {
        if t.len() >= 5 {
            best = t.parse::<i64>().ok();
        }
    }
    best
}

fn gpufreq_cur(path: &str) -> Option<i64> {
    let s = fs::read_to_string(path).ok()?;
    for l in s.lines() {
        let lw = l.to_ascii_lowercase();
        let a = lw.find("cur").map(|i| lw[i..].contains("freq")).unwrap_or(false);
        let b = lw.find("freq").map(|i| lw[i + 4..].trim_start().starts_with(':')).unwrap_or(false);
        if a || b {
            for t in l.split(|c: char| !c.is_ascii_digit()) {
                if t.len() >= 5 {
                    return t.parse().ok();
                }
            }
            return None; // grep -m1: hanya baris cocok pertama
        }
    }
    None
}

/// Clock GPU nyata (Hz): kgsl, ged, gpufreq, terakhir devfreq.
pub fn gpu_live_hz(gdir: Option<&str>) -> i64 {
    if let Some(k) = read_i64("/sys/class/kgsl/kgsl-3d0/gpuclk") {
        if k > 0 {
            return k;
        }
    }
    for f in ["/sys/kernel/ged/hal/current_freqency", "/sys/kernel/gpu/gpu_clock"] {
        if let Some(v) = last_long_num(f) {
            if v > 0 {
                return to_hz(v);
            }
        }
    }
    for f in ["/proc/gpufreqv2/gpufreq_status", "/proc/gpufreq/gpufreq_var_dump"] {
        if let Some(v) = gpufreq_cur(f) {
            if v > 0 {
                return to_hz(v);
            }
        }
    }
    gdir.and_then(|d| read_i64(&format!("{}/cur_freq", d))).unwrap_or(0)
}

/// Suhu tertinggi semua thermal zone (derajat C bulat, 0 bila tak ada).
pub fn thermal_max() -> i64 {
    let mut x = 0;
    for z in names("/sys/class/thermal", "thermal_zone") {
        if let Some(mut v) = read_i64(&format!("/sys/class/thermal/{}/temp", z)) {
            if v > 1000 {
                v /= 1000;
            }
            if v < 120 && v > x {
                x = v;
            }
        }
    }
    x
}

pub const BAT: &str = "/sys/class/power_supply/battery";

/// Persen baterai resmi Android (dumpsys battery), cadangan sysfs.
pub fn bat_level() -> i64 {
    for l in run("dumpsys", &["battery"]).lines() {
        let t = l.trim_start();
        if let Some(r) = t.strip_prefix("level:") {
            if let Ok(v) = r.trim().parse::<i64>() {
                return v;
            }
        }
    }
    read_i64(&format!("{}/capacity", BAT)).unwrap_or(0)
}

pub fn plugged() -> bool {
    ["usb", "ac", "wireless"].iter().any(|n| read_i64(&format!("/sys/class/power_supply/{}/online", n)) == Some(1))
}

/// Suhu baterai dalam 0,1 °C (nilai <100 dianggap °C dan dikali 10).
pub fn bat_temp10() -> i64 {
    let mut t = read_i64(&format!("{}/temp", BAT)).unwrap_or(0).max(0);
    if t > 0 && t < 100 {
        t *= 10;
    }
    t
}

/// Uptime dalam sentidetik.
pub fn uptime_cs() -> i64 {
    let s = fs::read_to_string("/proc/uptime").unwrap_or_default();
    let t = s.split_whitespace().next().unwrap_or("0");
    let (a, b) = t.split_once('.').unwrap_or((t, "0"));
    let b = format!("{:0<2}", b);
    a.parse::<i64>().unwrap_or(0) * 100 + b[..2].parse::<i64>().unwrap_or(0)
}
