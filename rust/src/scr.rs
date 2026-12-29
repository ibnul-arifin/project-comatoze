//! Rekam layar (video) lewat `screenrecord`, terhubung ke rekaman FPS: file `<ts>.vid` di folder rekaman game
//! berisi path video, dengan ts yang sama dengan rekaman FPS yang sedang berjalan.
use crate::util::*;
use std::fs;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const OUT: &str = "/sdcard/Movies/Comatoze";

fn num(k: &str, def: i64, lo: i64, hi: i64) -> i64 {
    cfg(k).parse::<i64>().map(|v| v.clamp(lo, hi)).unwrap_or(def)
}

/// Ukuran layar fisik (sisi pendek, sisi panjang).
fn phys() -> (i64, i64) {
    let mut r = (1080, 2400);
    for l in run("wm", &["size"]).lines() {
        if let Some(v) = l.split(':').nth(1) {
            if let Some((a, b)) = v.trim().split_once('x') {
                if let (Ok(a), Ok(b)) = (a.trim().parse::<i64>(), b.trim().parse::<i64>()) {
                    r = (a.min(b), a.max(b)); // baris "Override size" (terakhir) menang
                }
            }
        }
    }
    r
}

fn landscape() -> bool {
    for l in run("dumpsys", &["input"]).lines() {
        if let Some(i) = l.find("SurfaceOrientation:") {
            let n = l[i + 19..].trim().split(|c: char| !c.is_ascii_digit()).next().unwrap_or("0");
            return n == "1" || n == "3";
        }
    }
    true // saat main game hampir selalu landscape
}

fn even(v: f64) -> i64 {
    (v / 2.0).round() as i64 * 2
}

/// "WxH" sesuai orientasi dan tinggi target (480 / 720 / 1080 pada sisi pendek).
fn size_arg(short_target: i64) -> String {
    let (s, l) = phys();
    let long_t = even(short_target as f64 * l as f64 / s as f64);
    if landscape() {
        format!("{}x{}", long_t, short_target)
    } else {
        format!("{}x{}", short_target, long_t)
    }
}

/// Opsi frame-rate yang dikenal screenrecord di ROM ini (kosong bila tidak didukung).
fn fps_opt() -> Option<&'static str> {
    let h = Command::new("screenrecord").arg("--help").stdin(Stdio::null()).output().map(|o| format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))).unwrap_or_default();
    if h.contains("--fps") {
        Some("--fps")
    } else if h.contains("--max-fps") {
        Some("--max-fps")
    } else {
        None
    }
}

fn spawn(file: &str, size: Option<&str>, mbps: i64, fps: Option<(&str, i64)>) -> Option<Child> {
    let mut c = Command::new("screenrecord");
    if let Some(s) = size {
        c.args(["--size", s]);
    }
    c.args(["--bit-rate", &(mbps * 1_000_000).to_string(), "--time-limit", "180"]);
    if let Some((o, f)) = fps {
        c.args([o, &f.to_string()]);
    }
    c.arg(file).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok()
}

fn stop_child(ch: &mut Child) {
    run_quiet("kill", &["-2", &ch.id().to_string()]); // SIGINT: screenrecord menutup mp4 dengan benar
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(6) {
        if let Ok(Some(_)) = ch.try_wait() {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = ch.kill();
    let _ = ch.wait();
}

/// Saklar: bila sedang merekam -> minta berhenti, selain itu mulai di latar. Cetak ON/OFF.
pub fn toggle(pkg: &str) {
    if !pkg_ok(pkg) {
        println!("ERR");
        return;
    }
    if read_i64(&dpath("scr.pid")).map(pid_alive).unwrap_or(false) {
        let _ = fs::write(dpath("scr_stop"), "1\n");
        println!("OFF");
        return;
    }
    let me = std::env::current_exe().unwrap_or_else(|_| "/data/adb/modules/ultrapower/bin/ultrapowerd".into());
    match Command::new(me).args(["scrrec", pkg]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
        Ok(_) => println!("ON"),
        Err(_) => println!("ERR"),
    }
}

pub fn scrrec(pkg: &str) {
    if !pkg_ok(pkg) {
        return;
    }
    if read_i64(&dpath("scr.pid")).map(pid_alive).unwrap_or(false) {
        return;
    }
    trap_quit();
    let _ = fs::write(dpath("scr.pid"), format!("{}\n", std::process::id()));
    let _ = fs::remove_file(dpath("scr_stop"));
    let _ = fs::create_dir_all(OUT);
    let res = num("REC_RES", 720, 480, 1080);
    let res = if res >= 1080 { 1080 } else if res >= 720 { 720 } else { 480 };
    let fps = num("REC_FPS", 60, 30, 120);
    let mbps = num("REC_MBPS", 12, 4, 36);
    let size = size_arg(res);
    let fo = fps_opt();
    // ts sama dengan rekaman FPS yang sedang berjalan agar hasilnya tampil di satu entri
    let ts = read_i64(&dpath("rec_on")).map(|v| v as u64).unwrap_or_else(epoch);
    let vid = format!("{}/{}/{}.vid", dpath("rec"), pkg, ts);
    let _ = fs::create_dir_all(format!("{}/{}", dpath("rec"), pkg));
    let _ = fs::write(dpath("scr_on"), format!("{}\n", epoch()));
    glog(&format!("rekam layar mulai: {} {} Mbps {} fps{}", size, mbps, fps, if fo.is_some() { "" } else { " (opsi fps tidak didukung ROM, pakai bawaan)" }));

    let mut seg = 0;
    let mut miss = 0u32;
    let mut level = 0; // 0 = setelan penuh, 1 = tanpa opsi fps, 2 = tanpa --size
    let mut files: Vec<String> = vec![];
    'outer: loop {
        seg += 1;
        let file = format!("{}/{}-{}-p{}.mp4", OUT, pkg, ts, seg);
        let t0 = Instant::now();
        let mut ch = match spawn(&file, if level >= 2 { None } else { Some(&size) }, mbps, if level >= 1 { None } else { fo.map(|o| (o, fps)) }) {
            Some(c) => c,
            None => break,
        };
        loop {
            if let Ok(Some(_)) = ch.try_wait() {
                break;
            }
            let want_stop = QUIT.load(Ordering::Relaxed) || exists(&dpath("scr_stop")) || {
                if ingame().as_deref() != Some(pkg) {
                    miss += 1;
                } else {
                    miss = 0;
                }
                miss >= 40 // ~8 dtk tanpa penanda game
            };
            if want_stop {
                stop_child(&mut ch);
                if fs::metadata(&file).map(|m| m.len() > 0).unwrap_or(false) {
                    files.push(file.clone());
                }
                break 'outer;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        let ok = fs::metadata(&file).map(|m| m.len() > 4096).unwrap_or(false);
        if ok {
            files.push(file);
        } else {
            let _ = fs::remove_file(&file);
        }
        // gagal cepat (<4 dtk) = setelan tidak didukung encoder: turunkan satu tingkat dan coba lagi
        if t0.elapsed() < Duration::from_secs(4) && !ok {
            level += 1;
            if level > 2 {
                glog("rekam layar gagal: screenrecord tidak bisa jalan");
                break;
            }
            glog(&format!("rekam layar: setelan ditolak, turun ke tingkat {}", level));
        }
    }
    if !files.is_empty() {
        let _ = fs::write(&vid, files.join("\n") + "\n");
        glog(&format!("rekam layar tersimpan: {} bagian", files.len()));
    }
    for f in ["scr_on", "scr.pid", "scr_stop"] {
        let _ = fs::remove_file(dpath(f));
    }
}
