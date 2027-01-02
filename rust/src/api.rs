//! Pemantau bersama ("api"): SATU proses yang mengambil sampel CPU/GPU/status/FPS lalu menuliskannya ke berkas.
//! Aplikasi (manager + Space) membaca berkas itu dengan File IO biasa di folder datanya sendiri, jadi tidak perlu
//! memulai proses `su` + sampler sendiri-sendiri. Penulis (daemon ini) hanya MEMBACA sistem; penerapan tweak tetap
//! di skrip `ultrapower` (pemantau game), jadi pemantauan dan penyetelan berjalan di proses yang terpisah.
//!
//! Berkas (di $DIR/api dan tiap salinan /data/data/<app>/files/api bila folder itu sudah dibuat aplikasinya):
//!   st            baris ST|... (format sama dengan `statloop`), tiap 2 dtk
//!   fs            baris FS|... + baris kedua = paket game (format sama dengan `fastloop`), tiap 0,5-2 dtk
//!   current_fps / current_mode / current_game / api.json   ringkasan untuk pembaca lain
//!   rr_modes.json / device.json / games.json                data semi-statis
//! FPS (mahal: memanggil dumpsys SurfaceFlinger) hanya diukur bila ada yang meminta: berkas `want` di folder itu
//! disentuh dalam 6 dtk terakhir. Tanpa permintaan, daemon cuma bangun tiap 1-2 dtk.
use crate::{fps, gamecfg, rr, soc, status};
use crate::sys::*;
use crate::util::*;
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant, SystemTime};

const APPS: [&str; 1] = ["com.comatoze"];
const WANT_TTL: Duration = Duration::from_secs(6);

/// Daftar folder tujuan tulis: (folder, pemilik untuk chown bila salinan di data aplikasi).
pub struct Out {
    dirs: Vec<(String, Option<(u32, u32)>)>,
}

impl Out {
    #[cfg(test)]
    pub fn with_dirs(dirs: Vec<(String, Option<(u32, u32)>)>) -> Self {
        Out { dirs }
    }

    pub fn system() -> Self {
        let mut o = Out { dirs: vec![] };
        o.rescan();
        o
    }

    /// Folder utama selalu ada; salinan aplikasi hanya bila aplikasi itu sudah membuat files/api (jadi label & pemilik benar).
    pub fn rescan(&mut self) {
        let main = dpath("api");
        let _ = fs::create_dir_all(&main);
        let _ = fs::set_permissions(&main, fs::Permissions::from_mode(0o755));
        let mut v = vec![(main, None)];
        for p in APPS {
            let base = format!("/data/data/{}", p);
            let dir = format!("{}/files/api", base);
            if let Ok(m) = fs::metadata(&dir) {
                if m.is_dir() {
                    v.push((dir, Some((m.uid(), m.gid()))));
                }
            }
        }
        self.dirs = v;
    }

    pub fn put(&mut self, name: &str, data: &str) {
        for (d, o) in &self.dirs {
            write_atomic(&format!("{}/{}", d, name), data, *o);
        }
        // Sengaja TIDAK ada restorecon: berkas ditulis lewat rename (inode baru tiap kali) sehingga relabel sekali
        // tidak bertahan, dan restorecon -R juga menyentuh `want` milik aplikasi (label kategori aplikasi bisa hilang).
    }

    /// Ada yang meminta sampel cepat + FPS dalam WANT_TTL terakhir? Some(paket) bila ada; paket = isi berkas `want`
    /// (nama paket game yang diukur, "" bila peminta tidak menyebut/isinya tidak valid -> pakai game terdeteksi).
    pub fn demand(&self) -> Option<String> {
        let now = SystemTime::now();
        for (d, _) in &self.dirs {
            let f = format!("{}/want", d);
            let fresh = fs::metadata(&f).and_then(|m| m.modified()).ok().and_then(|t| now.duration_since(t).ok()).map(|a| a < WANT_TTL).unwrap_or(false);
            if fresh {
                let t = fs::read_to_string(&f).unwrap_or_default();
                let p = t.lines().next().unwrap_or("").trim();
                return Some(if p.len() <= 150 && pkg_ok(p) && p.contains('.') { p.to_string() } else { String::new() });
            }
        }
        None
    }

    /// Data semi-statis: mode layar, info perangkat, konfigurasi game.
    pub fn refresh_static(&mut self) {
        if let Some(j) = rr::read_json() {
            self.put("rr_modes.json", &j);
        }
        self.put("device.json", &soc::device_json(epoch()));
        self.put("games.json", &gamecfg::export_json());
    }
}

fn is_api(pid: i64) -> bool {
    match fs::read(format!("/proc/{}/cmdline", pid)) {
        Ok(c) => {
            let s = String::from_utf8_lossy(&c).into_owned();
            s.contains("ultrapowerd") && s.contains("api")
        }
        Err(_) => false,
    }
}

fn running_pid() -> Option<i64> {
    read_i64(&dpath("api.pid")).filter(|p| pid_alive(*p) && is_api(*p))
}

fn cfg_mtime() -> u64 {
    fs::metadata(dpath("config")).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn run_daemon() {
    trap_quit();
    ignore_hup();
    let me = std::process::id() as i64;
    if running_pid().map(|p| p != me).unwrap_or(false) {
        return;
    }
    let pidf = dpath("api.pid");
    let _ = fs::write(&pidf, format!("{}\n", me));
    std::thread::sleep(Duration::from_millis(200));
    if read_i64(&pidf) != Some(me) {
        return; // dua daemon mulai bersamaan: yang terakhir menulis pid menang
    }
    let mut out = Out::system();
    out.refresh_static();
    let gdir = gpu_dir();
    let src = gpu_load_src();
    let cpu_max = cpu_freq_max("cpuinfo_max_freq") / 1000;
    let mut load = CpuLoad::new();
    load.sample();
    let mut fsrc: Option<fps::Src> = None;
    let mut fsrc_pkg = String::new();
    let mut bat = bat_level();
    let (mut t_bat, mut t_st, mut t_heal, mut t_scan, mut t_games) = (Instant::now(), Instant::now() - Duration::from_secs(10), Instant::now(), Instant::now(), Instant::now());
    let mut last_cfg = cfg_mtime();
    let mut gh = 0i64;
    let mut tick = 0u64;
    let mut last_fps = -1i64;
    while !QUIT.load(Ordering::Relaxed) {
        let pkg = ingame().filter(|p| pkg_ok(p)).unwrap_or_default();   // game terdeteksi pemantau game (kebenaran untuk current_game)
        let wp = out.demand();
        let want = wp.is_some();
        // paket yang diukur FPS-nya: yang diminta aplikasi, kalau tidak menyebut -> game terdeteksi
        let target = match &wp {
            Some(p) if !p.is_empty() => p.clone(),
            _ => pkg.clone(),
        };
        let fast = want && !target.is_empty();
        // FPS: hanya bila ada peminta; sumber dibuat ulang saat paket yang diukur berganti
        if fast {
            if fsrc.is_none() || fsrc_pkg != target {
                fsrc = Some(fps::Src::new(&target));
                fsrc_pkg = target.clone();
            }
        } else {
            fsrc = None;
            fsrc_pkg.clear();
        }
        let cl = load.sample();
        let cc = cpu_freq_max("scaling_cur_freq") / 1000;
        let gl = gpu_load(src);
        tick += 1;
        if !want || tick % 2 == 1 {
            gh = gpu_live_hz(gdir.as_deref()) / 1_000_000;
        }
        let f = fsrc.as_mut().map(|s| s.sample()).unwrap_or(0);
        if want {
            out.put("fs", &format!("FS|{}|{}|{}|{}|{}|{}\n{}\n", cl, gl, cc, cpu_max, gh, f, target));
        }
        if fast && f != last_fps {
            out.put("current_fps", &format!("{}\n", f));
            last_fps = f;
        }
        if t_bat.elapsed() >= Duration::from_secs(10) {
            bat = bat_level();
            t_bat = Instant::now();
        }
        if t_st.elapsed() >= Duration::from_millis(1900) {
            t_st = Instant::now();
            out.put("st", &format!("{}\n", status::statline(bat, gdir.as_deref())));
            let mode = { let m = curmode(); if m.is_empty() { "balance".to_string() } else { m } };
            out.put("current_mode", &format!("{}\n", mode));
            out.put("current_game", &format!("{}\n", pkg));
            out.put(
                "api.json",
                &format!(
                    "{{\"t\":{},\"mode\":\"{}\",\"game\":\"{}\",\"ingame\":{},\"fps\":{},\"cpu_load\":{},\"cpu_mhz\":{},\"gpu_load\":{},\"gpu_mhz\":{},\"temp\":{},\"battery\":{},\"charging\":{}}}\n",
                    epoch(),
                    crate::json::esc(&mode),
                    crate::json::esc(&pkg),
                    (!pkg.is_empty()) as i32,
                    if fast { f } else { -1 },
                    cl,
                    cc,
                    gl,
                    gh,
                    thermal_max(),
                    bat,
                    plugged() as i32
                ),
            );
        }
        if t_heal.elapsed() >= Duration::from_secs(10) {
            t_heal = Instant::now();
            status::heal();
        }
        // belum ada salinan aplikasi (aplikasi belum membuat files/api): cek tiap 5 dtk; sudah ada: tiap 60 dtk
        if t_scan.elapsed() >= Duration::from_secs(if out.dirs.len() > 1 { 60 } else { 5 }) {
            t_scan = Instant::now();
            out.rescan();
        }
        if t_games.elapsed() >= Duration::from_secs(10) {
            t_games = Instant::now();
            let m = cfg_mtime();
            if m != last_cfg {
                last_cfg = m;
                out.put("games.json", &gamecfg::export_json());
            }
        }
        let ms = if want { 500 } else if pkg.is_empty() { 2000 } else { 1000 };
        sleep_ms(ms, &QUIT);
    }
    if read_i64(&pidf) == Some(me) {
        let _ = fs::remove_file(&pidf);
    }
}

fn start_impl() -> Result<Option<i64>, String> {
    if let Some(p) = running_pid() {
        return Ok(Some(p));
    }
    let exe = std::env::current_exe().unwrap_or_else(|_| std::path::PathBuf::from("/data/adb/modules/ultrapower/bin/ultrapowerd"));
    let mut c = std::process::Command::new(exe);
    c.args(["api", "run"]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    unsafe {
        c.pre_exec(|| {
            setsid();
            Ok(())
        });
    }
    match c.spawn() {
        Ok(ch) => {
            std::mem::forget(ch);
            Ok(None)
        }
        Err(e) => Err(e.to_string()),
    }
}

fn start() {
    match start_impl() {
        Ok(Some(p)) => println!("OK|running|{}", p),
        Ok(None) => println!("OK|started"),
        Err(e) => println!("ERR|gagal memulai: {}", e),
    }
}

/// Mulai daemon tanpa mencetak apa pun (dipakai `boot`).
pub fn start_quiet() {
    let _ = start_impl();
}

fn stop() {
    match running_pid() {
        Some(p) => {
            term_pid(p);
            println!("OK|stopped|{}", p);
        }
        None => println!("OK|not running"),
    }
}

pub fn status_line() -> String {
    let age = fs::metadata(dpath("api/st")).and_then(|m| m.modified()).ok().and_then(|t| SystemTime::now().duration_since(t).ok()).map(|d| d.as_secs() as i64).unwrap_or(-1);
    match running_pid() {
        Some(p) => format!("alive|{}|{}", p, age),
        None => format!("dead|0|{}", age),
    }
}

fn status_cmd() {
    println!("API|{}", status_line());
}

pub fn cli(a: &[&str]) {
    match a.first().copied().unwrap_or("") {
        "run" => run_daemon(),
        "start" => start(),
        "stop" => stop(),
        "status" => status_cmd(),
        "refresh" => {
            let mut o = Out::system();
            o.refresh_static();
            println!("OK");
        }
        "want" => {
            let _ = fs::create_dir_all(dpath("api"));
            let ok = fs::write(dpath("api/want"), format!("{}\n", a.get(1).copied().unwrap_or(""))).is_ok();
            println!("{}", if ok { "OK" } else { "ERR|tidak bisa menulis" });
        }
        _ => {
            println!("ERR|pakai: api run|start|stop|status|refresh|want [paket]");
            std::process::exit(2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(n: &str) -> String {
        let d = std::env::temp_dir().join(format!("comatoze_api_{}_{}", n, std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d.to_string_lossy().into_owned()
    }

    #[test]
    fn put_writes_atomically_into_all_dirs() {
        let (a, b) = (tmpdir("a"), tmpdir("b"));
        let mut o = Out::with_dirs(vec![(a.clone(), None), (b.clone(), None)]);
        o.put("st", "ST|x\n");
        o.put("st", "ST|y\n");
        assert_eq!(fs::read_to_string(format!("{}/st", a)).unwrap(), "ST|y\n");
        assert_eq!(fs::read_to_string(format!("{}/st", b)).unwrap(), "ST|y\n");
        assert!(!std::path::Path::new(&format!("{}/st.tmp", a)).exists());
        let mode = fs::metadata(format!("{}/st", a)).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o644);
        let _ = fs::remove_dir_all(&a);
        let _ = fs::remove_dir_all(&b);
    }

    #[test]
    fn demand_follows_want_file_age() {
        let a = tmpdir("d");
        let o = Out::with_dirs(vec![(a.clone(), None)]);
        assert_eq!(o.demand(), None, "tanpa berkas want tidak ada permintaan");
        fs::write(format!("{}/want", a), "com.mobile.legends\n").unwrap();
        assert_eq!(o.demand(), Some("com.mobile.legends".to_string()), "baru disentuh = ada permintaan + paket");
        fs::write(format!("{}/want", a), "bukan paket; rm -rf /\n").unwrap();
        assert_eq!(o.demand(), Some(String::new()), "isi tidak valid = tanpa paket, tetap permintaan");
        fs::write(format!("{}/want", a), "\n").unwrap();
        assert_eq!(o.demand(), Some(String::new()));
        let old = SystemTime::now() - Duration::from_secs(60);
        let f = fs::File::options().write(true).open(format!("{}/want", a)).unwrap();
        f.set_modified(old).unwrap();
        assert_eq!(o.demand(), None, "berkas lama = tidak ada permintaan");
        let _ = fs::remove_dir_all(&a);
    }

    #[test]
    fn api_cmdline_check() {
        assert!(!is_api(0));
        assert!(!is_api(i32::MAX as i64));
    }
}
