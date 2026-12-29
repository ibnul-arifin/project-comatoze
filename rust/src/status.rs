//! Aliran status untuk panel/notifikasi: `fastloop` (FS|...) dan `statloop` (ST|...).
use crate::fps;
use crate::sys::*;
use crate::util::*;
use std::io::Write;
use std::sync::atomic::Ordering;
use std::time::Duration;

fn emit(line: &str) -> bool {
    let so = std::io::stdout();
    let mut o = so.lock();
    writeln!(o, "{}", line).and_then(|_| o.flush()).is_ok()
}

/// Sampler cepat 0,5 dtk. Keluaran: FS|cpuLoad%|gpuLoad%(-1=tak ada)|cpuMHz|cpuMaxMHz|gpuMHz|fps
/// Berhenti sendiri saat pipa ditutup.
pub fn fastloop(pkg: &str) {
    let pkg = if pkg_ok(pkg) { pkg } else { "" };
    let src = gpu_load_src();
    let gdir = gpu_dir();
    let cpu_max = cpu_freq_max("cpuinfo_max_freq") / 1000;
    let mut load = CpuLoad::new();
    load.sample();
    let mut fsrc = if pkg.is_empty() { None } else { Some(fps::Src::new(pkg)) };
    let mut k = 0u32;
    let mut gh = 0i64;
    loop {
        std::thread::sleep(Duration::from_millis(500));
        let cl = load.sample();
        let cc = cpu_freq_max("scaling_cur_freq") / 1000;
        let gl = gpu_load(src);
        k += 1;
        if k % 2 == 1 {
            gh = gpu_live_hz(gdir.as_deref()) / 1_000_000;
        }
        let f = fsrc.as_mut().map(|s| s.sample()).unwrap_or(0);
        if !emit(&format!("FS|{}|{}|{}|{}|{}|{}", cl, gl, cc, cpu_max, gh, f)) {
            return;
        }
    }
}

pub fn heal() {
    let alive = read_i64(&dpath("game.pid")).map(pid_alive).unwrap_or(false);
    if alive || exists(&dpath("skip")) {
        return;
    }
    let me = "/data/adb/modules/ultrapower/system/bin/ultrapower";
    if let Ok(mut c) = std::process::Command::new("sh")
        .args([me, "gw_heal"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        std::thread::spawn(move || {
            let _ = c.wait();
        });
    }
}

/// Satu baris ST: ST|mode|ingame|therm|pkg|cpuMHz|gpuMHz|suhu|baterai|charging|rs|rf|rt|pguard|scr|scr_t|ov (0 = overlay dimatikan untuk game ini)|macro (0 | r:<mulai> | p:<mulai>:<ke>:<dari>)
pub fn statline(bat: i64, gdir: Option<&str>) -> String {
    let mut m = curmode();
    if m.is_empty() {
        m = "balance".into();
    }
    let pkg = ingame();
    let ing = exists(&dpath("ingame")) as i32;
    let th_off = cfg("THERMAL") == "off";
    let therm = (th_off || exists(&dpath("gth_on"))) as i32;
    let cpu = cpu_freq_max("scaling_cur_freq") / 1000;
    let gpu = gpu_live_hz(gdir) / 1_000_000;
    let mut rs = if cfg("F_fpsrec") == "off" { 0 } else { 1 };
    if rs == 1 && exists(&dpath("rec_on")) {
        rs = 2;
    }
    let (mut rf, mut rt) = (0, 0);
    if rs == 2 {
        rf = read_i64(&dpath("rec_fps")).unwrap_or(0);
        rt = read_i64(&dpath("rec_on")).unwrap_or(0);
    }
    let pg = (exists(&dpath("pguard")) && !th_off) as i32;
    let scr_alive = read_i64(&dpath("scr.pid")).map(pid_alive).unwrap_or(false);
    let scr_t = if scr_alive { read_i64(&dpath("scr_on")).unwrap_or(0) } else { 0 };
    let ov = match pkg.as_deref() {
        Some(p) if !p.is_empty() && cfg(&format!("GPV_{}", p)) == "off" => 0,
        _ => 1,
    };
    format!(
        "ST|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
        m,
        ing,
        therm,
        pkg.unwrap_or_default(),
        cpu,
        gpu,
        thermal_max(),
        bat,
        plugged() as i32,
        rs,
        rf,
        rt,
        pg,
        scr_alive as i32,
        scr_t,
        ov,
        crate::mac::st_field()
    )
}

/// Status tiap 2 dtk untuk StatusService; tiap 10 dtk memastikan pemantau game hidup.
pub fn statloop() {
    let gdir = gpu_dir();
    let mut hn = 0u32;
    let mut bat: i64 = 0;
    loop {
        if hn % 5 == 0 {
            bat = bat_level();
        }
        if !emit(&statline(bat, gdir.as_deref())) {
            return;
        }
        hn += 1;
        if hn % 5 == 0 {
            heal();
        }
        if QUIT.load(Ordering::Relaxed) {
            return;
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}
