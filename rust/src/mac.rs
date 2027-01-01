//! Macro sentuhan: merekam event layar sentuh mentah (/dev/input/eventN) lalu memutarnya ulang
//! dengan menulis event yang sama ke node itu (cara yang sama dengan `sendevent`).
//!
//! Perintah (lewat `ultrapowerd macro ...`):
//!   rec [nama]                          mulai merekam (proses latar), nama kosong = macro1, macro2, ...
//!   stop                                hentikan rekam / putar
//!   play nama [kecepatan% ulang jeda_ms tunda_ms]   putar (ulang 0 = tanpa batas)
//!   list                                nama|durasi_ms|jumlah_event
//!   del nama                            hapus
//!   state                               0 | r:<mulai> | p:<mulai>:<ke>:<dari>
//!
//! Berkas macro: $DIR/macro/<nama>.mac (biner kecil) + <nama>.inf (satu baris `durasi_ms|event`, dibaca skrip tanpa fork).
//! Rekaman TIDAK mengambil alih (grab) perangkat: game tetap menerima sentuhan seperti biasa.
use crate::term::PollFd;
use crate::util::{cfg, dpath, epoch, exists, glog, ingame, pid_alive, read_i64, read_line, trap_quit, QUIT};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::os::raw::{c_int, c_ulong};
use std::os::unix::io::AsRawFd;
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// Ukuran `struct input_event` di kernel: timeval (2 long) + type u16 + code u16 + value i32.
pub const EV_SZ: usize = if cfg!(target_pointer_width = "64") { 24 } else { 16 };
const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const EV_ABS: u16 = 3;
const SYN_REPORT: u16 = 0;
const SYN_DROPPED: u16 = 3;
const BTN_TOUCH: u16 = 0x14a;
const ABS_MT_SLOT: u16 = 0x2f;
const ABS_MT_TRACKING_ID: u16 = 0x39;
const KEY_VOLUMEDOWN: u16 = 114;
const MAX_EVS: usize = 200_000;
const MAX_REC_US: u64 = 300_000_000; // 5 menit
const MAX_MACROS: usize = 20;
const O_NONBLOCK: i32 = 0o4000;

// ------------------------------------------------------------------ C
extern "C" {
    fn poll(fds: *mut PollFd, n: c_ulong, ms: c_int) -> c_int;
    fn ioctl(fd: c_int, req: c_ulong, ...) -> c_int;
}
const POLLIN: i16 = 1;
const POLLBAD: i16 = 8 | 16 | 32; // ERR | HUP | NVAL

/// Nilai saat ini sebuah sumbu ABS lewat EVIOCGABS (dipakai untuk slot multi-touch aktif).
fn abs_value(f: &File, code: u16) -> Option<i32> {
    let mut a = [0i32; 6];
    let req: c_ulong = 0x8018_4500 | (0x40 + code as c_ulong);
    let r = unsafe { ioctl(f.as_raw_fd(), req, a.as_mut_ptr()) };
    if r < 0 {
        None
    } else {
        Some(a[0])
    }
}

// ------------------------------------------------------------------ deteksi perangkat
#[derive(Debug, Default, Clone)]
pub struct Dev {
    pub name: String,
    pub event: String,
    pub prop: Vec<u64>,
    pub abs: Vec<u64>,
    pub key: Vec<u64>,
}

fn words(s: &str) -> Vec<u64> {
    s.split_whitespace().filter_map(|t| u64::from_str_radix(t, 16).ok()).collect()
}

/// Bit ke-n dari bitmap `/proc/bus/input/devices` (kata paling signifikan di depan, tiap kata 64 bit).
pub fn bit(w: &[u64], n: usize) -> bool {
    let i = n / 64;
    if i >= w.len() {
        return false;
    }
    (w[w.len() - 1 - i] >> (n % 64)) & 1 == 1
}

pub fn parse_devices(txt: &str) -> Vec<Dev> {
    let mut out = vec![];
    let mut cur = Dev::default();
    let mut has = false;
    for l in txt.lines().chain(std::iter::once("")) {
        let l = l.trim();
        if l.is_empty() {
            if has && !cur.event.is_empty() {
                out.push(std::mem::take(&mut cur));
            } else {
                cur = Dev::default();
            }
            has = false;
            continue;
        }
        has = true;
        if let Some(v) = l.strip_prefix("N: Name=") {
            cur.name = v.trim().trim_matches('"').to_string();
        } else if let Some(v) = l.strip_prefix("H: Handlers=") {
            for t in v.split_whitespace() {
                if t.len() > 5 && t.starts_with("event") && t[5..].bytes().all(|b| b.is_ascii_digit()) {
                    cur.event = t.to_string();
                }
            }
        } else if let Some(v) = l.strip_prefix("B: PROP=") {
            cur.prop = words(v);
        } else if let Some(v) = l.strip_prefix("B: ABS=") {
            cur.abs = words(v);
        } else if let Some(v) = l.strip_prefix("B: KEY=") {
            cur.key = words(v);
        }
    }
    out
}

/// Layar sentuh: punya ABS_MT_POSITION_X/Y (atau ABS_X/Y + BTN_TOUCH), utamakan yang bertanda INPUT_PROP_DIRECT.
pub fn pick_touch(d: &[Dev]) -> Option<&Dev> {
    let mut best: Option<(&Dev, i32)> = None;
    for x in d {
        let n = x.name.to_lowercase();
        if n.contains("finger") || n.contains("uinput") {
            continue;
        }
        let mt = bit(&x.abs, 53) && bit(&x.abs, 54);
        let st = bit(&x.abs, 0) && bit(&x.abs, 1) && bit(&x.key, BTN_TOUCH as usize);
        if !mt && !st {
            continue;
        }
        let mut s = 0;
        if bit(&x.prop, 1) {
            s += 4;
        }
        if bit(&x.abs, ABS_MT_SLOT as usize) {
            s += 2;
        }
        if bit(&x.key, BTN_TOUCH as usize) {
            s += 1;
        }
        if mt {
            s += 1;
        }
        if best.map(|b| s > b.1).unwrap_or(true) {
            best = Some((x, s));
        }
    }
    best.map(|b| b.0)
}

fn key_events(d: &[Dev], skip: &str) -> Vec<String> {
    d.iter().filter(|x| x.event != skip && bit(&x.key, KEY_VOLUMEDOWN as usize)).map(|x| x.event.clone()).collect()
}

/// Folder node input & daftar perangkat; bisa ditimpa lewat env untuk uji tanpa perangkat asli.
fn input_dir() -> String {
    std::env::var("UPD_INPUT").unwrap_or_else(|_| "/dev/input".to_string())
}
fn read_devices() -> Vec<Dev> {
    let f = std::env::var("UPD_INPUT_DEVICES").unwrap_or_else(|_| "/proc/bus/input/devices".to_string());
    parse_devices(&fs::read_to_string(f).unwrap_or_default())
}

/// Node layar sentuh: `MACRO_DEV=eventN` di config menimpa deteksi otomatis.
fn touch_node(devs: &[Dev]) -> Option<(String, bool)> {
    let o = cfg("MACRO_DEV");
    if o.len() > 5 && o.starts_with("event") && o[5..].bytes().all(|b| b.is_ascii_digit()) {
        let slot = devs.iter().find(|x| x.event == o).map(|x| bit(&x.abs, ABS_MT_SLOT as usize)).unwrap_or(true);
        return Some((o, slot));
    }
    pick_touch(devs).map(|x| (x.event.clone(), bit(&x.abs, ABS_MT_SLOT as usize)))
}

// ------------------------------------------------------------------ event mentah
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ev {
    /// mikrodetik sejak event pertama
    pub t: u32,
    pub ty: u16,
    pub code: u16,
    pub val: i32,
}

#[derive(Clone, Copy, Debug)]
pub struct Raw {
    pub tv: i64, // mikrodetik waktu kernel
    pub ty: u16,
    pub code: u16,
    pub val: i32,
}

pub fn parse_raw(b: &[u8]) -> Option<Raw> {
    if b.len() < EV_SZ {
        return None;
    }
    let tv = if EV_SZ == 24 {
        let s = i64::from_le_bytes(b[0..8].try_into().ok()?);
        let u = i64::from_le_bytes(b[8..16].try_into().ok()?);
        s * 1_000_000 + u
    } else {
        let s = i32::from_le_bytes(b[0..4].try_into().ok()?) as i64;
        let u = i32::from_le_bytes(b[4..8].try_into().ok()?) as i64;
        s * 1_000_000 + u
    };
    let o = EV_SZ - 8;
    Some(Raw {
        tv,
        ty: u16::from_le_bytes(b[o..o + 2].try_into().ok()?),
        code: u16::from_le_bytes(b[o + 2..o + 4].try_into().ok()?),
        val: i32::from_le_bytes(b[o + 4..o + 8].try_into().ok()?),
    })
}

pub fn raw_bytes(ty: u16, code: u16, val: i32) -> [u8; EV_SZ] {
    let mut b = [0u8; EV_SZ];
    let o = EV_SZ - 8;
    b[o..o + 2].copy_from_slice(&ty.to_le_bytes());
    b[o + 2..o + 4].copy_from_slice(&code.to_le_bytes());
    b[o + 4..o + 8].copy_from_slice(&val.to_le_bytes());
    b
}

/// Pelacak jari yang sedang menempel (slot multi-touch + BTN_TOUCH).
#[derive(Clone, Copy, Debug, Default)]
pub struct Track {
    pub slots: u64,
    pub cur: usize,
    pub btn: bool,
}

impl Track {
    pub fn with_cur(cur: usize) -> Track {
        Track { slots: 0, cur: cur.min(63), btn: false }
    }
    pub fn feed(&mut self, ty: u16, code: u16, val: i32) {
        if ty == EV_ABS && code == ABS_MT_SLOT {
            self.cur = val.clamp(0, 63) as usize;
        } else if ty == EV_ABS && code == ABS_MT_TRACKING_ID {
            let b = 1u64 << self.cur.min(63);
            if val < 0 {
                self.slots &= !b;
            } else {
                self.slots |= b;
            }
        } else if ty == EV_KEY && code == BTN_TOUCH {
            self.btn = val != 0;
        }
    }
    pub fn down(&self) -> bool {
        self.slots != 0 || self.btn
    }
    /// Event untuk melepas semua jari yang masih menempel (kosong bila tidak ada).
    pub fn lift_events(&self) -> Vec<(u16, u16, i32)> {
        let mut v = vec![];
        if !self.down() {
            return v;
        }
        for s in 0..64 {
            if self.slots & (1u64 << s) != 0 {
                v.push((EV_ABS, ABS_MT_SLOT, s as i32));
                v.push((EV_ABS, ABS_MT_TRACKING_ID, -1));
            }
        }
        if self.btn {
            v.push((EV_KEY, BTN_TOUCH, 0));
        }
        v.push((EV_SYN, SYN_REPORT, 0));
        v
    }
}

fn is_mt(code: u16) -> bool {
    (0x2f..=0x3d).contains(&code)
}

// ------------------------------------------------------------------ perekam (logika murni, bisa diuji)
pub struct Rec {
    has_slot: bool,
    init_slot: usize,
    tr: Track,
    cur_frame: Vec<Raw>,
    started: bool,
    prev_tv: i64,
    last: i64,
    pub evs: Vec<Ev>,
    g_idx: usize,
    g_wall: Option<u64>,
}

impl Rec {
    pub fn new(has_slot: bool, init_slot: usize) -> Rec {
        Rec { has_slot, init_slot, tr: Track::with_cur(init_slot), cur_frame: vec![], started: false, prev_tv: 0, last: 0, evs: vec![], g_idx: 0, g_wall: None }
    }

    /// Masukkan satu event; `wall_us` = waktu baca (mikrodetik sejak rekam mulai). false = penuh.
    pub fn feed(&mut self, r: Raw, wall_us: u64) -> bool {
        if r.ty == EV_SYN && r.code == SYN_DROPPED {
            self.cur_frame.clear();
            return true;
        }
        self.cur_frame.push(r);
        if r.ty == EV_SYN && r.code == SYN_REPORT {
            self.frame_done(r.tv, wall_us);
        }
        self.evs.len() < MAX_EVS
    }

    fn frame_done(&mut self, tv: i64, wall: u64) {
        let frame = std::mem::take(&mut self.cur_frame);
        let was = self.tr.down();
        let cur_before = self.tr.cur;
        for r in &frame {
            self.tr.feed(r.ty, r.code, r.val);
        }
        let now = self.tr.down();
        if !self.started {
            if now && !was {
                self.started = true;
                self.prev_tv = tv;
                self.last = 0;
            } else {
                return; // sebelum sentuhan pertama: abaikan (mis. sisa ketukan tombol Rekam)
            }
        } else {
            self.last += (tv - self.prev_tv).clamp(0, 120_000_000);
            self.prev_tv = tv;
        }
        if now && !was {
            self.g_idx = self.evs.len();
            self.g_wall = Some(wall);
        }
        let t = self.last.min(u32::MAX as i64) as u32;
        let mut need_slot = self.has_slot;
        for r in &frame {
            if need_slot && r.ty == EV_ABS && is_mt(r.code) {
                need_slot = false;
                if r.code != ABS_MT_SLOT {
                    // kernel hanya mengirim ABS_MT_SLOT saat slot berganti: tulis eksplisit supaya tiap frame berdiri sendiri
                    self.evs.push(Ev { t, ty: EV_ABS, code: ABS_MT_SLOT, val: cur_before as i32 });
                }
            }
            self.evs.push(Ev { t, ty: r.ty, code: r.code, val: r.val });
        }
    }

    /// Selesai merekam. `chip` = dihentikan lewat ketukan tombol di layar: sentuhan terakhir (ketukan tombol itu) dibuang.
    pub fn finish(mut self, chip: bool, stop_wall: u64) -> Vec<Ev> {
        if chip {
            if let Some(gw) = self.g_wall {
                if stop_wall >= gw && stop_wall - gw <= 2_500_000 {
                    self.evs.truncate(self.g_idx);
                }
            }
        }
        let mut tr = Track::with_cur(self.init_slot);
        for e in &self.evs {
            tr.feed(e.ty, e.code, e.val);
        }
        if let Some(l) = self.evs.last().map(|e| e.t) {
            for (ty, code, val) in tr.lift_events() {
                self.evs.push(Ev { t: l.saturating_add(8_000), ty, code, val });
            }
        }
        self.evs
    }
}

// ------------------------------------------------------------------ berkas
pub fn encode(evs: &[Ev]) -> Vec<u8> {
    let dur_ms = evs.last().map(|e| e.t / 1000).unwrap_or(0);
    let mut o = Vec::with_capacity(16 + evs.len() * 12);
    o.extend_from_slice(b"CMC1");
    o.extend_from_slice(&(evs.len() as u32).to_le_bytes());
    o.extend_from_slice(&dur_ms.to_le_bytes());
    o.extend_from_slice(&0u32.to_le_bytes());
    for e in evs {
        o.extend_from_slice(&e.t.to_le_bytes());
        o.extend_from_slice(&e.ty.to_le_bytes());
        o.extend_from_slice(&e.code.to_le_bytes());
        o.extend_from_slice(&e.val.to_le_bytes());
    }
    o
}

/// (jumlah event, durasi ms) dari header.
pub fn header(b: &[u8]) -> Option<(u32, u32)> {
    if b.len() < 16 || &b[0..4] != b"CMC1" {
        return None;
    }
    Some((u32::from_le_bytes(b[4..8].try_into().ok()?), u32::from_le_bytes(b[8..12].try_into().ok()?)))
}

pub fn decode(b: &[u8]) -> Option<Vec<Ev>> {
    let (n, _) = header(b)?;
    let n = n as usize;
    if n > MAX_EVS || b.len() != 16 + n * 12 {
        return None;
    }
    let mut v = Vec::with_capacity(n);
    let mut prev = 0u32;
    for c in b[16..].chunks_exact(12) {
        let t = u32::from_le_bytes(c[0..4].try_into().ok()?).max(prev);
        prev = t;
        v.push(Ev { t, ty: u16::from_le_bytes(c[4..6].try_into().ok()?), code: u16::from_le_bytes(c[6..8].try_into().ok()?), val: i32::from_le_bytes(c[8..12].try_into().ok()?) });
    }
    Some(v)
}

fn name_ok(n: &str) -> bool {
    !n.is_empty() && n.len() <= 24 && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}
fn mdir() -> String {
    dpath("macro")
}
fn mpath(n: &str) -> String {
    format!("{}/{}.mac", mdir(), n)
}
fn ipath(n: &str) -> String {
    format!("{}/{}.inf", mdir(), n)
}
fn names() -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(mdir())
        .map(|d| d.filter_map(|e| e.ok()).filter_map(|e| e.file_name().into_string().ok()).filter_map(|f| f.strip_suffix(".mac").map(|s| s.to_string())).filter(|s| name_ok(s) && !s.starts_with("zz_")).collect())
        .unwrap_or_default();
    v.sort();
    v
}
fn auto_name() -> String {
    for n in 1..200 {
        let c = format!("macro{}", n);
        if !exists(&mpath(&c)) {
            return c;
        }
    }
    "macro".to_string()
}

fn save_file(path: &str, data: &[u8]) -> bool {
    let tmp = format!("{}.tmp", path);
    if fs::write(&tmp, data).is_err() {
        return false;
    }
    if fs::rename(&tmp, path).is_ok() {
        true
    } else {
        let _ = fs::remove_file(&tmp);
        false
    }
}

fn save(name: &str, evs: &[Ev]) -> bool {
    let _ = fs::create_dir_all(mdir());
    let b = encode(evs);
    let dur = evs.last().map(|e| e.t / 1000).unwrap_or(0);
    save_file(&mpath(name), &b) && save_file(&ipath(name), format!("{}|{}\n", dur, evs.len()).as_bytes())
}

fn load(name: &str) -> Option<Vec<Ev>> {
    let mut v = decode(&fs::read(mpath(name)).ok()?)?;
    // jaga-jaga: bila berkas berakhir dengan jari menempel, lepaskan di akhir
    let mut tr = Track::with_cur(0);
    for e in &v {
        tr.feed(e.ty, e.code, e.val);
    }
    if let Some(l) = v.last().map(|e| e.t) {
        for (ty, code, val) in tr.lift_events() {
            v.push(Ev { t: l.saturating_add(8_000), ty, code, val });
        }
    }
    Some(v)
}

// ------------------------------------------------------------------ status proses
fn pid_path() -> String {
    dpath("macro.pid")
}
fn state_path() -> String {
    dpath("macro_state")
}
fn stop_path() -> String {
    dpath("macro_stop")
}
fn busy() -> bool {
    read_i64(&pid_path()).map(pid_alive).unwrap_or(false)
}

/// Bidang untuk baris ST: `0` | `r:<mulai>` | `p:<mulai>:<ke>:<dari>` (0 = tanpa batas). Basi (proses mati) dianggap 0.
pub fn st_field() -> String {
    let s = match read_line(&state_path()) {
        Some(s) if !s.is_empty() => s,
        _ => return "0".into(),
    };
    let p: Vec<&str> = s.split('|').collect();
    if p.len() < 3 || !p[2].parse::<i64>().map(pid_alive).unwrap_or(false) {
        return "0".into();
    }
    match p[0] {
        "r" => format!("r:{}", p[1]),
        "p" if p.len() >= 5 => format!("p:{}:{}:{}", p[1], p[3], p[4]),
        _ => "0".into(),
    }
}

fn set_state(s: &str) {
    let _ = crate::util::write_atomic(&state_path(), &format!("{}\n", s), None);
}

/// Dipanggil worker saat mulai: tolak bila ada worker lain yang hidup; kembalikan false bila harus keluar.
fn claim_self() -> bool {
    let me = std::process::id() as i64;
    if let Some(p) = read_i64(&pid_path()) {
        if p != me && pid_alive(p) {
            return false;
        }
    }
    let _ = fs::write(pid_path(), format!("{}\n", me));
    let _ = fs::remove_file(stop_path());
    true
}

fn release_self() {
    let me = std::process::id() as i64;
    if read_i64(&pid_path()) == Some(me) {
        for f in ["macro.pid", "macro_state", "macro_stop"] {
            let _ = fs::remove_file(dpath(f));
        }
    }
}

// ------------------------------------------------------------------ pengendali berhenti (stop file, tombol Volume Bawah, keluar game)
struct Ctl {
    last: Instant,
    last_g: Instant,
    guard: Option<String>,
    miss: u32,
    keys: Vec<File>,
    volstop: bool,
}

/// Buka perangkat tombol (Volume Bawah) untuk dibaca tanpa memblokir.
fn open_keys(devs: &[Dev], touch: &str) -> Vec<File> {
    let mut keys = vec![];
    for e in key_events(devs, touch) {
        if let Ok(f) = OpenOptions::new().read(true).custom_flags(O_NONBLOCK).open(format!("{}/{}", input_dir(), e)) {
            keys.push(f);
        }
    }
    keys
}

impl Ctl {
    fn new(keys: Vec<File>, guard: Option<String>) -> Ctl {
        Ctl { last: Instant::now(), last_g: Instant::now(), guard, miss: 0, keys, volstop: cfg("MACRO_VOLSTOP") != "off" }
    }

    fn vol_pressed(&mut self) -> bool {
        if !self.volstop {
            return false;
        }
        let mut hit = false;
        for f in self.keys.iter_mut() {
            let mut p = PollFd { fd: f.as_raw_fd(), events: POLLIN, revents: 0 };
            if unsafe { poll(&mut p, 1, 0) } > 0 && p.revents & POLLIN != 0 {
                let mut buf = [0u8; EV_SZ * 16];
                if let Ok(n) = f.read(&mut buf) {
                    for c in buf[..n].chunks_exact(EV_SZ) {
                        if let Some(r) = parse_raw(c) {
                            if r.ty == EV_KEY && r.code == KEY_VOLUMEDOWN && r.val == 1 {
                                hit = true;
                            }
                        }
                    }
                }
            }
        }
        hit
    }

    /// true = harus berhenti. Dibatasi ~25x/dtk supaya murah dipanggil tiap putaran tunggu.
    fn check(&mut self) -> bool {
        if QUIT.load(Ordering::Relaxed) {
            return true;
        }
        if self.last.elapsed() < Duration::from_millis(40) {
            return false;
        }
        self.last = Instant::now();
        if exists(&stop_path()) || self.vol_pressed() {
            return true;
        }
        if self.guard.is_some() && self.last_g.elapsed() >= Duration::from_millis(500) {
            self.last_g = Instant::now();
            if ingame() == self.guard {
                self.miss = 0;
            } else {
                self.miss += 1;
            }
            if self.miss >= 16 {
                return true; // game keluar dari depan ~8 dtk: jangan lanjut menekan layar
            }
        }
        false
    }
}

// ------------------------------------------------------------------ rekam
pub fn macrec(name: &str) {
    if !name_ok(name) || !claim_self() {
        return;
    }
    trap_quit();
    let me = std::process::id();
    set_state(&format!("r|{}|{}|{}", epoch(), me, name));
    let devs = read_devices();
    let (node, has_slot) = match touch_node(&devs) {
        Some(x) => x,
        None => {
            glog("macro: layar sentuh tidak ditemukan di /proc/bus/input/devices");
            release_self();
            return;
        }
    };
    let mut tf = match OpenOptions::new().read(true).custom_flags(O_NONBLOCK).open(format!("{}/{}", input_dir(), node)) {
        Ok(f) => f,
        Err(e) => {
            glog(&format!("macro: gagal membuka {}: {}", node, e));
            release_self();
            return;
        }
    };
    let init_slot = if has_slot { abs_value(&tf, ABS_MT_SLOT).unwrap_or(0).max(0) as usize } else { 0 };
    let mut ctl = Ctl::new(vec![], ingame()); // hanya untuk penjaga "game masih di depan"
    let volstop = ctl.volstop;
    let mut keys = open_keys(&devs, &node);
    let mut rec = Rec::new(has_slot, init_slot);
    let t0 = Instant::now();
    let mut chip = false;
    let mut full = false;
    'main: loop {
        if QUIT.load(Ordering::Relaxed) {
            break;
        }
        if exists(&stop_path()) {
            chip = true;
            break;
        }
        if t0.elapsed().as_micros() as u64 >= MAX_REC_US {
            break;
        }
        // game keluar dari depan ~8 dtk: rekam berhenti
        if ctl.guard.is_some() && ctl.check() {
            break;
        }
        let mut fds: Vec<PollFd> = vec![PollFd { fd: tf.as_raw_fd(), events: POLLIN, revents: 0 }];
        for k in &keys {
            fds.push(PollFd { fd: k.as_raw_fd(), events: POLLIN, revents: 0 });
        }
        let n = unsafe { poll(fds.as_mut_ptr(), fds.len() as c_ulong, 100) };
        if n <= 0 {
            continue;
        }
        if fds[0].revents & POLLBAD != 0 {
            glog("macro: perangkat sentuh terputus");
            break;
        }
        if fds[0].revents & POLLIN != 0 {
            let mut buf = [0u8; EV_SZ * 64];
            match tf.read(&mut buf) {
                Ok(m) => {
                    let wall = t0.elapsed().as_micros() as u64;
                    for c in buf[..m].chunks_exact(EV_SZ) {
                        if let Some(r) = parse_raw(c) {
                            if !rec.feed(r, wall) {
                                full = true;
                            }
                        }
                    }
                    if full {
                        break;
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock || e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        if volstop {
            for (i, k) in keys.iter_mut().enumerate() {
                if fds[i + 1].revents & POLLIN == 0 {
                    continue;
                }
                let mut buf = [0u8; EV_SZ * 16];
                if let Ok(m) = k.read(&mut buf) {
                    for c in buf[..m].chunks_exact(EV_SZ) {
                        if let Some(r) = parse_raw(c) {
                            if r.ty == EV_KEY && r.code == KEY_VOLUMEDOWN && r.val == 1 {
                                break 'main;
                            }
                        }
                    }
                }
            }
        }
    }
    let wall = t0.elapsed().as_micros() as u64;
    let evs = rec.finish(chip, wall);
    if evs.is_empty() {
        glog("macro: tidak ada sentuhan terekam, tidak disimpan");
    } else if save(name, &evs) {
        glog(&format!("macro tersimpan: {} ({} event, {} ms)", name, evs.len(), evs.last().map(|e| e.t / 1000).unwrap_or(0)));
    } else {
        glog("macro: gagal menyimpan berkas");
    }
    release_self();
}

// ------------------------------------------------------------------ putar
/// Tulis event ke `w` dengan waktu asli (dibagi kecepatan). Ok(true) selesai, Ok(false) dihentikan, Err = gagal menulis.
pub fn play_once<W: Write>(w: &mut W, evs: &[Ev], speed_pct: u64, tr: &mut Track, stop: &mut dyn FnMut() -> bool) -> Result<bool, ()> {
    let start = Instant::now();
    let sp = speed_pct.clamp(25, 400);
    let mut i = 0;
    while i < evs.len() {
        let mut j = i;
        while j < evs.len() && !(evs[j].ty == EV_SYN && evs[j].code == SYN_REPORT) {
            j += 1;
        }
        let end = (j + 1).min(evs.len());
        let target = start + Duration::from_micros(evs[end - 1].t as u64 * 100 / sp);
        loop {
            let now = Instant::now();
            if now >= target {
                break;
            }
            if stop() {
                return Ok(false);
            }
            std::thread::sleep((target - now).min(Duration::from_millis(15)));
        }
        if stop() {
            return Ok(false);
        }
        let mut buf = Vec::with_capacity((end - i) * EV_SZ);
        for e in &evs[i..end] {
            tr.feed(e.ty, e.code, e.val);
            buf.extend_from_slice(&raw_bytes(e.ty, e.code, e.val));
        }
        w.write_all(&buf).map_err(|_| ())?;
        i = end;
    }
    Ok(true)
}

/// Lepas jari yang masih "menempel" (dipanggil saat berhenti di tengah gerakan).
pub fn release<W: Write>(w: &mut W, tr: &mut Track) {
    let mut buf = vec![];
    for (ty, code, val) in tr.lift_events() {
        buf.extend_from_slice(&raw_bytes(ty, code, val));
    }
    if !buf.is_empty() {
        let _ = w.write_all(&buf);
    }
    tr.slots = 0;
    tr.btn = false;
}

fn wait_ms(ms: u64, ctl: &mut Ctl) -> bool {
    let end = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < end {
        if ctl.check() {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

/// macplay <nama> <kecepatan%> <ulang> <jeda_ms> <tunda_ms>
pub fn macplay(a: &[&str]) {
    let arg = |i: usize| a.get(i).copied().unwrap_or("");
    let name = arg(0);
    let num = |i: usize, d: u64, lo: u64, hi: u64| arg(i).parse::<u64>().unwrap_or(d).clamp(lo, hi);
    let speed = num(1, 100, 25, 400);
    let loops = num(2, 1, 0, 9999);
    let gap = num(3, 300, 0, 60_000);
    let delay = num(4, 900, 0, 10_000);
    if !name_ok(name) || !claim_self() {
        return;
    }
    trap_quit();
    let me = std::process::id();
    let since = epoch();
    set_state(&format!("p|{}|{}|1|{}|{}", since, me, loops, name));
    let evs = match load(name) {
        Some(e) if !e.is_empty() => e,
        _ => {
            glog(&format!("macro: berkas {} tidak ada / rusak", name));
            release_self();
            return;
        }
    };
    let devs = read_devices();
    let node = match touch_node(&devs) {
        Some((n, _)) => n,
        None => {
            glog("macro: layar sentuh tidak ditemukan");
            release_self();
            return;
        }
    };
    let mut out = match OpenOptions::new().write(true).open(format!("{}/{}", input_dir(), node)) {
        Ok(f) => f,
        Err(e) => {
            glog(&format!("macro: gagal membuka {} untuk menulis: {}", node, e));
            release_self();
            return;
        }
    };
    let guard = ingame();
    let capped = guard.is_none();
    let mut ctl = Ctl::new(open_keys(&devs, &node), guard);
    let t_all = Instant::now();
    let mut tr = Track::with_cur(0);
    let mut ok = wait_ms(delay, &mut ctl);
    let mut it = 0u64;
    while ok {
        it += 1;
        set_state(&format!("p|{}|{}|{}|{}|{}", since, me, it, loops, name));
        match play_once(&mut out, &evs, speed, &mut tr, &mut || ctl.check()) {
            Ok(true) => {}
            Ok(false) => break,
            Err(_) => {
                glog("macro: gagal menulis event ke layar sentuh");
                break;
            }
        }
        if loops != 0 && it >= loops {
            break;
        }
        if capped && t_all.elapsed() > Duration::from_secs(1800) {
            break;
        }
        ok = wait_ms(gap, &mut ctl);
    }
    release(&mut out, &mut tr);
    glog(&format!("macro selesai: {} ({}x)", name, it));
    release_self();
}

// ------------------------------------------------------------------ CLI
fn spawn_worker(args: &[&str]) -> Result<u32, String> {
    let me = std::env::current_exe().unwrap_or_else(|_| "/data/adb/modules/ultrapower/bin/ultrapowerd".into());
    let ch = Command::new(me).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e| e.to_string())?;
    Ok(ch.id())
}

fn cmd_rec(name: &str) {
    if busy() {
        println!("ERR|sibuk");
        return;
    }
    let n = if name.is_empty() { auto_name() } else { name.to_string() };
    if !name_ok(&n) {
        println!("ERR|nama tidak valid");
        return;
    }
    if names().len() >= MAX_MACROS && !exists(&mpath(&n)) {
        println!("ERR|penuh (maks {})", MAX_MACROS);
        return;
    }
    let _ = fs::create_dir_all(mdir());
    match spawn_worker(&["macrec", &n]) {
        Ok(pid) => {
            let _ = fs::write(pid_path(), format!("{}\n", pid));
            let _ = fs::remove_file(stop_path());
            set_state(&format!("r|{}|{}|{}", epoch(), pid, n));
            println!("ON|{}", n);
        }
        Err(_) => println!("ERR|gagal memulai"),
    }
}

fn cmd_play(a: &[&str]) {
    let name = a.first().copied().unwrap_or("");
    if !name_ok(name) || !exists(&mpath(name)) {
        println!("ERR|macro tidak ada");
        return;
    }
    if busy() {
        println!("ERR|sibuk");
        return;
    }
    let mut args: Vec<&str> = vec!["macplay"];
    args.extend_from_slice(a);
    match spawn_worker(&args) {
        Ok(pid) => {
            let _ = fs::write(pid_path(), format!("{}\n", pid));
            let _ = fs::remove_file(stop_path());
            set_state(&format!("p|{}|{}|1|{}|{}", epoch(), pid, a.get(2).copied().unwrap_or("1"), name));
            println!("ON");
        }
        Err(_) => println!("ERR|gagal memulai"),
    }
}

/// Rentang sumbu ABS (min, max) lewat EVIOCGABS.
fn abs_range(f: &File, code: u16) -> Option<(i32, i32)> {
    let mut a = [0i32; 6];
    let req: c_ulong = 0x8018_4500 | (0x40 + code as c_ulong);
    let r = unsafe { ioctl(f.as_raw_fd(), req, a.as_mut_ptr()) };
    if r < 0 || a[2] <= a[1] {
        None
    } else {
        Some((a[1], a[2]))
    }
}

/// Permil layar (0-1000) -> nilai mentah sumbu.
pub fn scale_pm(pm: i32, lo: i32, hi: i32) -> i32 {
    lo + ((pm.clamp(0, 1000) as i64) * (hi - lo) as i64 / 1000) as i32
}

/// Satu ketukan di (x,y) mentah: jari turun di t=0, naik setelah `hold_ms`.
pub fn tap_events(x: i32, y: i32, hold_ms: u32) -> Vec<Ev> {
    let up = hold_ms.clamp(10, 2000) * 1000;
    vec![
        Ev { t: 0, ty: EV_ABS, code: ABS_MT_TRACKING_ID, val: 0x4f1 },
        Ev { t: 0, ty: EV_ABS, code: 0x35, val: x },
        Ev { t: 0, ty: EV_ABS, code: 0x36, val: y },
        Ev { t: 0, ty: EV_KEY, code: BTN_TOUCH, val: 1 },
        Ev { t: 0, ty: EV_SYN, code: SYN_REPORT, val: 0 },
        Ev { t: up, ty: EV_ABS, code: ABS_MT_TRACKING_ID, val: -1 },
        Ev { t: up, ty: EV_KEY, code: BTN_TOUCH, val: 0 },
        Ev { t: up, ty: EV_SYN, code: SYN_REPORT, val: 0 },
    ]
}

/// tapgen <x_permil> <y_permil> <tahan_ms>: buat macro sementara `zz_tap` (satu ketukan) untuk diputar berulang sebagai auto-tap.
fn cmd_tapgen(a: &[&str]) {
    let n = |i: usize, d: i32| a.get(i).and_then(|v| v.parse::<i32>().ok()).unwrap_or(d);
    let (xp, yp, hold) = (n(0, 500), n(1, 500), n(2, 40));
    let devs = read_devices();
    let node = match touch_node(&devs) {
        Some((nd, _)) => nd,
        None => {
            println!("ERR|layar sentuh tidak ditemukan");
            return;
        }
    };
    let f = match File::open(format!("{}/{}", input_dir(), node)) {
        Ok(f) => f,
        Err(_) => {
            println!("ERR|gagal membuka layar sentuh");
            return;
        }
    };
    let (xl, xh) = abs_range(&f, 0x35).unwrap_or((0, 1079));
    let (yl, yh) = abs_range(&f, 0x36).unwrap_or((0, 2399));
    let evs = tap_events(scale_pm(xp, xl, xh), scale_pm(yp, yl, yh), hold.max(10) as u32);
    if save("zz_tap", &evs) {
        println!("OK");
    } else {
        println!("ERR|gagal menyimpan");
    }
}

fn cmd_list() {
    for n in names() {
        let h = fs::File::open(mpath(&n)).ok().and_then(|mut f| {
            let mut b = [0u8; 16];
            f.read_exact(&mut b).ok()?;
            header(&b)
        });
        if let Some((ev, ms)) = h {
            println!("{}|{}|{}", n, ms, ev);
        }
    }
}

pub fn cli(a: &[&str]) {
    match a.first().copied().unwrap_or("") {
        "rec" => cmd_rec(a.get(1).copied().unwrap_or("")),
        "stop" => {
            if busy() {
                let _ = fs::write(stop_path(), "1\n");
                println!("OFF");
            } else {
                for f in ["macro_state", "macro.pid"] {
                    let _ = fs::remove_file(dpath(f));
                }
                println!("IDLE");
            }
        }
        "play" => cmd_play(&a[1..]),
        "list" => cmd_list(),
        "tapgen" => cmd_tapgen(&a[1..]),
        "del" => {
            let n = a.get(1).copied().unwrap_or("");
            if name_ok(n) && exists(&mpath(n)) {
                let _ = fs::remove_file(mpath(n));
                let _ = fs::remove_file(ipath(n));
                println!("OK");
            } else {
                println!("ERR|tidak ada");
            }
        }
        "state" => println!("{}", st_field()),
        _ => {
            eprintln!("pakai: ultrapowerd macro rec [nama] | stop | play nama [kecepatan% ulang jeda_ms tunda_ms] | list | del nama | state");
            std::process::exit(2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "I: Bus=0019 Vendor=0000 Product=0000 Version=0000\nN: Name=\"mtk-kpd\"\nP: Phys=\nH: Handlers=kbd event1\nB: PROP=0\nB: EV=3\nB: KEY=14000000000000 0\n\n\
I: Bus=0000 Vendor=0000 Product=0000 Version=0000\nN: Name=\"mtk-tpd\"\nP: Phys=\nH: Handlers=event3\nB: PROP=2\nB: EV=b\nB: KEY=400 0 0 0 0 0\nB: ABS=661800000000000\n\n\
I: Bus=0019 Vendor=0000 Product=0000 Version=0000\nN: Name=\"fingerprint\"\nH: Handlers=event5\nB: KEY=0\nB: ABS=3\n";

    fn raw(tv: i64, ty: u16, code: u16, val: i32) -> Raw {
        Raw { tv, ty, code, val }
    }
    /// satu ketukan di (x,y), slot 0, id 77
    fn tap(r: &mut Rec, t0: i64, wall: u64, x: i32, y: i32) {
        for e in [(EV_ABS, 0x39u16, 77), (EV_ABS, 0x35, x), (EV_ABS, 0x36, y), (EV_KEY, BTN_TOUCH, 1), (EV_SYN, 0, 0)] {
            r.feed(raw(t0, e.0, e.1, e.2), wall);
        }
        for e in [(EV_ABS, 0x39u16, -1), (EV_KEY, BTN_TOUCH, 0), (EV_SYN, 0, 0)] {
            r.feed(raw(t0 + 80_000, e.0, e.1, e.2), wall + 80_000);
        }
    }

    #[test]
    fn tapgen_events() {
        assert_eq!(scale_pm(500, 0, 1079), 539);
        assert_eq!(scale_pm(2000, 10, 110), 110);
        assert_eq!(scale_pm(-5, 10, 110), 10);
        let e = tap_events(100, 200, 40);
        assert_eq!(e.len(), 8);
        assert_eq!(e[5].val, -1);
        assert_eq!(e[5].t, 40_000);
        let mut tr = Track::with_cur(0);
        for x in &e {
            tr.feed(x.ty, x.code, x.val);
        }
        assert!(tr.lift_events().is_empty(), "ketukan harus selesai dengan jari terangkat");
    }

    #[test]
    fn bits_and_devices() {
        let d = parse_devices(SAMPLE);
        assert_eq!(d.len(), 3);
        assert_eq!(d[1].name, "mtk-tpd");
        assert_eq!(d[1].event, "event3");
        // ABS=661800000000000: bit 53 dan 54 (MT X/Y) dan slot 0x2f aktif
        assert!(bit(&d[1].abs, 53) && bit(&d[1].abs, 54) && bit(&d[1].abs, 0x2f));
        assert!(!bit(&d[1].abs, 0));
        assert!(bit(&d[1].prop, 1));
        let t = pick_touch(&d).unwrap();
        assert_eq!(t.event, "event3");
        // Volume Bawah (114) ada di mtk-kpd: kata ke-2 dari belakang, bit 50
        assert!(bit(&d[0].key, 114) && bit(&d[1].key, 330));
        assert_eq!(key_events(&d, "event3"), vec!["event1".to_string()]);
        assert!(!bit(&d[1].key, 114));
    }

    #[test]
    fn raw_roundtrip() {
        let mut b = vec![0u8; EV_SZ];
        b[0] = 5; // detik
        b[(EV_SZ - 8) / 2] = 7; // mikrodetik (long ke-2)
        let rb = raw_bytes(EV_ABS, 0x35, -123);
        b[EV_SZ - 8..].copy_from_slice(&rb[EV_SZ - 8..]);
        let r = parse_raw(&b).unwrap();
        assert_eq!((r.ty, r.code, r.val), (EV_ABS, 0x35, -123));
        assert_eq!(r.tv, 5_000_007);
        assert!(parse_raw(&b[..EV_SZ - 1]).is_none());
    }

    #[test]
    fn track_and_lift() {
        let mut t = Track::with_cur(0);
        t.feed(EV_ABS, ABS_MT_TRACKING_ID, 5);
        t.feed(EV_ABS, ABS_MT_SLOT, 2);
        t.feed(EV_ABS, ABS_MT_TRACKING_ID, 6);
        t.feed(EV_KEY, BTN_TOUCH, 1);
        assert!(t.down());
        let l = t.lift_events();
        assert_eq!(l.last(), Some(&(EV_SYN, SYN_REPORT, 0)));
        assert!(l.contains(&(EV_ABS, ABS_MT_SLOT, 0)) && l.contains(&(EV_ABS, ABS_MT_SLOT, 2)));
        assert!(l.contains(&(EV_KEY, BTN_TOUCH, 0)));
        let mut t2 = Track::with_cur(0);
        t2.feed(EV_ABS, ABS_MT_TRACKING_ID, 1);
        t2.feed(EV_ABS, ABS_MT_TRACKING_ID, -1);
        assert!(!t2.down() && t2.lift_events().is_empty());
    }

    #[test]
    fn record_two_taps_and_normalise_slot() {
        let mut r = Rec::new(true, 3);
        // sisa ketukan tombol sebelum sentuhan pertama: dibuang
        r.feed(raw(1_000, EV_KEY, BTN_TOUCH, 0), 0);
        r.feed(raw(1_000, EV_SYN, 0, 0), 0);
        tap(&mut r, 2_000_000, 100, 500, 600);
        tap(&mut r, 2_500_000, 700, 800, 900);
        let e = r.finish(false, 900_000);
        assert_eq!(e[0].t, 0);
        // frame pertama diawali ABS_MT_SLOT eksplisit = slot awal (3)
        assert_eq!((e[0].ty, e[0].code, e[0].val), (EV_ABS, ABS_MT_SLOT, 3));
        // t naik terus dan ketukan kedua muncul 500 ms setelah ketukan pertama
        assert!(e.windows(2).all(|w| w[0].t <= w[1].t));
        let second = e.iter().filter(|x| x.code == ABS_MT_TRACKING_ID && x.val == 77).nth(1).unwrap();
        assert_eq!(second.t, 500_000);
        // semua jari lepas di akhir
        let mut tr = Track::with_cur(3);
        for x in &e {
            tr.feed(x.ty, x.code, x.val);
        }
        assert!(!tr.down());
    }

    #[test]
    fn stop_by_chip_drops_last_tap_only_when_recent() {
        let mk = || {
            let mut r = Rec::new(true, 0);
            tap(&mut r, 1_000_000, 0, 100, 100); // gerakan sungguhan
            tap(&mut r, 5_000_000, 4_000_000, 900, 50); // ketukan tombol berhenti
            r
        };
        let kept = mk().finish(true, 4_200_000); // berhenti 0,2 dtk setelah ketukan terakhir mulai: ketukan itu dibuang
        assert_eq!(kept.iter().filter(|x| x.code == ABS_MT_TRACKING_ID && x.val == 77).count(), 1);
        let kept2 = mk().finish(true, 9_000_000); // sudah lama: itu gerakan sungguhan, dipertahankan
        assert_eq!(kept2.iter().filter(|x| x.code == ABS_MT_TRACKING_ID && x.val == 77).count(), 2);
        let kept3 = mk().finish(false, 4_200_000); // berhenti lewat tombol fisik: tidak ada pembuangan
        assert_eq!(kept3.iter().filter(|x| x.code == ABS_MT_TRACKING_ID && x.val == 77).count(), 2);
    }

    #[test]
    fn unfinished_touch_gets_lifted() {
        let mut r = Rec::new(true, 0);
        for e in [(EV_ABS, 0x39u16, 9), (EV_ABS, 0x35, 10), (EV_ABS, 0x36, 11), (EV_KEY, BTN_TOUCH, 1), (EV_SYN, 0, 0)] {
            r.feed(raw(10, e.0, e.1, e.2), 0);
        }
        let e = r.finish(false, 1);
        let tail: Vec<_> = e.iter().rev().take(2).collect();
        assert_eq!((tail[0].ty, tail[0].code), (EV_SYN, SYN_REPORT));
        assert_eq!((tail[1].ty, tail[1].code, tail[1].val), (EV_KEY, BTN_TOUCH, 0));
    }

    #[test]
    fn file_roundtrip() {
        let mut r = Rec::new(true, 0);
        tap(&mut r, 1_000_000, 0, 5, 6);
        let e = r.finish(false, 1);
        let b = encode(&e);
        assert_eq!(header(&b), Some((e.len() as u32, 80)));
        assert_eq!(decode(&b).unwrap(), e);
        assert!(decode(&b[..b.len() - 1]).is_none());
        assert!(decode(b"XXXX0000000000000000").is_none());
    }

    #[test]
    fn playback_writes_frames_scaled_and_stops() {
        let evs: Vec<Ev> = vec![
            Ev { t: 0, ty: EV_ABS, code: ABS_MT_SLOT, val: 0 },
            Ev { t: 0, ty: EV_ABS, code: ABS_MT_TRACKING_ID, val: 4 },
            Ev { t: 0, ty: EV_KEY, code: BTN_TOUCH, val: 1 },
            Ev { t: 0, ty: EV_SYN, code: SYN_REPORT, val: 0 },
            Ev { t: 40_000, ty: EV_ABS, code: ABS_MT_TRACKING_ID, val: -1 },
            Ev { t: 40_000, ty: EV_KEY, code: BTN_TOUCH, val: 0 },
            Ev { t: 40_000, ty: EV_SYN, code: SYN_REPORT, val: 0 },
        ];
        let mut out: Vec<u8> = vec![];
        let mut tr = Track::with_cur(0);
        let t = Instant::now();
        assert_eq!(play_once(&mut out, &evs, 400, &mut tr, &mut || false), Ok(true));
        assert!(t.elapsed() < Duration::from_millis(100)); // 40 ms / 4x = 10 ms
        assert_eq!(out.len(), evs.len() * EV_SZ);
        assert!(!tr.down());
        let t = Instant::now();
        let mut o3: Vec<u8> = vec![];
        assert_eq!(play_once(&mut o3, &evs, 25, &mut Track::with_cur(0), &mut || false), Ok(true));
        assert!(t.elapsed() >= Duration::from_millis(150)); // 40 ms / 0,25x = 160 ms
        // berhenti di tengah sentuhan -> release() melepas jari
        let mut out2: Vec<u8> = vec![];
        let mut tr2 = Track::with_cur(0);
        let mut n = 0;
        let r = play_once(&mut out2, &evs, 100, &mut tr2, &mut || {
            n += 1;
            n > 3
        });
        assert_eq!(r, Ok(false));
        assert!(tr2.down());
        release(&mut out2, &mut tr2);
        assert!(!tr2.down());
        let last = parse_raw(&out2[out2.len() - EV_SZ..]).unwrap();
        assert_eq!((last.ty, last.code), (EV_SYN, SYN_REPORT));
    }

    #[test]
    fn name_rules() {
        assert!(name_ok("macro1") && name_ok("a-b_C"));
        assert!(!name_ok("") && !name_ok("a b") && !name_ok("../x") && !name_ok(&"a".repeat(25)));
    }
}
