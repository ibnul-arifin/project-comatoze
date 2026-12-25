//! Helper umum: baca file, config modul, log, proses luar.
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

pub fn dir() -> &'static str {
    static D: OnceLock<String> = OnceLock::new();
    D.get_or_init(|| std::env::var("UPD_DIR").unwrap_or_else(|_| "/data/adb/ultrapower".to_string()))
}

/// Skrip utama modul (dipanggil Rust untuk aksi yang butuh logika skrip).
pub const SELF_SH: &str = "/data/adb/modules/ultrapower/system/bin/ultrapower";

pub fn dpath(name: &str) -> String {
    format!("{}/{}", dir(), name)
}

/// Baris pertama file, tanpa spasi/baris baru di ujung.
pub fn read_line(path: &str) -> Option<String> {
    let s = fs::read_to_string(path).ok()?;
    Some(s.lines().next().unwrap_or("").trim().to_string())
}

pub fn read_i64(path: &str) -> Option<i64> {
    read_line(path)?.parse().ok()
}

/// Nilai kunci di file config (`KEY=nilai`), sama dengan getcfg di skrip: ambil sampai '=' berikutnya.
pub fn cfg(key: &str) -> String {
    let s = match fs::read_to_string(dpath("config")) {
        Ok(s) => s,
        Err(_) => return String::new(),
    };
    let pre = format!("{}=", key);
    for l in s.lines() {
        if let Some(v) = l.strip_prefix(&pre) {
            return v.split('=').next().unwrap_or("").to_string();
        }
    }
    String::new()
}

/// Mode aktif: saat profil game aktif (prof_on) pakai emode, selain itu MODE dari config.
pub fn curmode() -> String {
    if exists(&dpath("prof_on")) {
        read_line(&dpath("emode")).unwrap_or_default()
    } else {
        cfg("MODE")
    }
}

pub fn exists(p: &str) -> bool {
    fs::metadata(p).is_ok()
}

pub fn pid_alive(pid: i64) -> bool {
    pid > 0 && exists(&format!("/proc/{}", pid))
}

/// Jalankan program, kembalikan stdout (stderr dibuang). Kosong bila gagal.
pub fn run(prog: &str, args: &[&str]) -> String {
    match Command::new(prog).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output() {
        Ok(o) => String::from_utf8_lossy(&o.stdout).into_owned(),
        Err(_) => String::new(),
    }
}

pub fn run_quiet(prog: &str, args: &[&str]) {
    let _ = Command::new(prog).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
}

pub fn epoch() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Catat ke game.log (maks ~4 KB, sisakan 20 baris terakhir), format sama dengan glog di skrip.
pub fn glog(msg: &str) {
    let ts = run("date", &["+%H:%M:%S"]);
    let line = format!("{} {}\n", ts.trim(), msg);
    let p = dpath("game.log");
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(&p) {
        let _ = f.write_all(line.as_bytes());
    }
    if fs::metadata(&p).map(|m| m.len()).unwrap_or(0) > 4096 {
        if let Ok(s) = fs::read_to_string(&p) {
            let v: Vec<&str> = s.lines().collect();
            let keep = &v[v.len().saturating_sub(20)..];
            let t = format!("{}.t", p);
            if fs::write(&t, keep.join("\n") + "\n").is_ok() {
                let _ = fs::rename(&t, &p);
            }
        }
    }
}

/// Tidur berpotongan 100 ms supaya sinyal berhenti (TERM) cepat ditanggapi.
pub fn sleep_ms(ms: u64, stop: &AtomicBool) {
    let mut left = ms;
    while left > 0 && !stop.load(Ordering::Relaxed) {
        let s = left.min(100);
        std::thread::sleep(std::time::Duration::from_millis(s));
        left -= s;
    }
}

extern "C" {
    fn signal(sig: i32, handler: usize) -> usize;
}
pub static QUIT: AtomicBool = AtomicBool::new(false);
extern "C" fn on_sig(_: i32) {
    QUIT.store(true, Ordering::Relaxed);
}
/// TERM/INT/HUP -> hentikan loop dengan rapi (perekam wajib menyimpan hasil).
pub fn trap_quit() {
    unsafe {
        for s in [1, 2, 15] {
            signal(s, on_sig as *const () as usize);
        }
    }
}

/// Isi $DIR/ingame (paket game di depan) atau kosong.
pub fn ingame() -> Option<String> {
    read_line(&dpath("ingame"))
}

pub fn digits_only(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

pub fn pkg_ok(p: &str) -> bool {
    !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_')
}

/// Tulis berkas secara atomik (tulis ke .tmp lalu rename) supaya pembaca tidak pernah melihat isi setengah jadi.
/// `owner` = (uid, gid) untuk berkas di folder data aplikasi, supaya aplikasi itu bisa membacanya.
pub fn write_atomic(path: &str, data: &str, owner: Option<(u32, u32)>) -> bool {
    let tmp = format!("{}.tmp", path);
    if fs::write(&tmp, data).is_err() {
        return false;
    }
    let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o644));
    if let Some((u, g)) = owner {
        let _ = std::os::unix::fs::chown(&tmp, Some(u), Some(g));
    }
    if fs::rename(&tmp, path).is_ok() {
        true
    } else {
        let _ = fs::remove_file(&tmp);
        false
    }
}

extern "C" {
    fn kill(pid: i32, sig: i32) -> i32;
    pub fn setsid() -> i32;
}

/// Kirim TERM ke proses (dipakai `api stop`).
pub fn term_pid(pid: i64) -> bool {
    pid > 1 && pid < i32::MAX as i64 && unsafe { kill(pid as i32, 15) } == 0
}

/// Abaikan SIGHUP: daemon latar tidak boleh mati hanya karena sesi `su` yang memulainya ditutup.
pub fn ignore_hup() {
    unsafe {
        signal(1, 1);
    }
}
