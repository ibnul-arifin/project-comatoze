//! Penyimpanan konfigurasi, berkas, settings Android, dan helper proses untuk backend Rust.
use crate::util::{self, dpath, dir};
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

pub const MODD: &str = "/data/adb/modules/ultrapower";
pub const CPU: &str = "/sys/devices/system/cpu/cpufreq";
pub const BAT: &str = "/sys/class/power_supply/battery";
pub const CFG_NAME: &str = "config";

static SC_CACHE: AtomicBool = AtomicBool::new(false);

pub fn set_status_cache(v: bool) {
    SC_CACHE.store(v, Ordering::Relaxed);
}

pub fn p(name: &str) -> String {
    format!("{}/{}", dir(), name)
}

pub fn modp(name: &str) -> String {
    format!("{}/{}", MODD, name)
}

pub fn mkdir(p: &str) {
    let _ = fs::create_dir_all(p);
}

pub fn read(path: &str) -> String {
    match fs::read(path) {
        Ok(b) => {
            let s = String::from_utf8_lossy(&b).into_owned();
            s.trim_end_matches(|c| c == '\n' || c == '\r').to_string()
        }
        Err(_) => String::new(),
    }
}

pub fn read_first(path: &str) -> String {
    read(path).lines().next().unwrap_or("").trim().to_string()
}

pub fn write_raw(path: &str, data: &str) -> bool {
    if let Some(parent) = std::path::Path::new(path).parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
        }
    }
    fs::write(path, data).is_ok()
}

pub fn w(val: &str, path: &str) -> bool {
    if !util::exists(path) {
        return false;
    }
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o644));
    let mut s = String::with_capacity(val.len() + 1);
    s.push_str(val);
    s.push('\n');
    fs::write(path, s).is_ok()
}

pub fn w_raw(val: &str, path: &str) -> bool {
    if !util::exists(path) {
        return false;
    }
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o644));
    fs::write(path, val).is_ok()
}

pub fn append_line(path: &str, line: &str) {
    if let Some(parent) = std::path::Path::new(path).parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{}", line);
    }
}

pub fn has_line_with_prefix(path: &str, prefix: &str) -> bool {
    read(path).lines().any(|l| l.starts_with(prefix))
}

pub fn append_once_prefix(path: &str, prefix: &str, line: &str) {
    if !has_line_with_prefix(path, prefix) {
        append_line(path, line);
    }
}

pub fn programs() -> Vec<String> {
    Vec::new()
}

pub fn cmd(prog: &str, args: &[&str]) -> Output {
    Command::new(prog)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap_or_else(|_| Output { status: std::process::ExitStatus::default(), stdout: Vec::new(), stderr: Vec::new() })
}

pub fn out(prog: &str, args: &[&str]) -> String {
    let o = cmd(prog, args);
    let s = String::from_utf8_lossy(&o.stdout).into_owned();
    s.trim_end_matches(|c| c == '\n' || c == '\r').to_string()
}

pub fn out_trim(prog: &str, args: &[&str]) -> String {
    out(prog, args).trim().to_string()
}

pub fn out_all(prog: &str, args: &[&str]) -> String {
    let o = cmd(prog, args);
    let mut s = String::from_utf8_lossy(&o.stdout).into_owned();
    s.push_str(&String::from_utf8_lossy(&o.stderr));
    s.trim_end_matches(|c| c == '\n' || c == '\r').to_string()
}

pub fn ok(prog: &str, args: &[&str]) -> bool {
    cmd(prog, args).status.success()
}

pub fn need(prog: &str) -> bool {
    let path = std::env::var("PATH").unwrap_or_default();
    for d in path.split(':') {
        if util::exists(&format!("{}/{}", d, prog)) {
            return true;
        }
    }
    false
}

pub fn sh(script: &str) -> String {
    out("sh", &["-c", script])
}

pub fn sh_ok(script: &str) -> bool {
    ok("sh", &["-c", script])
}

pub fn getprop(k: &str) -> String {
    out("getprop", &[k])
}

pub fn setprop(k: &str, v: &str) {
    let _ = cmd("setprop", &[k, v]);
}

pub fn resetprop_n(k: &str, v: &str) {
    if !ok("resetprop", &["-n", k, v]) {
        setprop(k, v);
    }
}

pub fn resetprop_plain(k: &str, v: &str) {
    if !ok("resetprop", &[k, v]) {
        setprop(k, v);
    }
}

pub fn resetprop_del(k: &str) {
    if !ok("resetprop", &["--delete", k]) {
        setprop(k, "");
    }
}

pub fn rd_set(k: &str, v: &str) {
    resetprop_n(k, v);
}

pub fn rd_del(k: &str) {
    if !ok("resetprop", &["--delete", k]) {
        setprop(k, "");
    }
}

pub fn glog(msg: &str) {
    let ts = out("date", &["+%H:%M:%S"]);
    let path = p("game.log");
    let mut s = String::new();
    s.push_str(&format!("{} {}\n", ts, msg));
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = f.write_all(s.as_bytes());
    }
    if util::cfg("F_vlog") == "on" {
        let _ = cmd("log", &["-t", "Comatoze", msg]);
    }
    if fs::metadata(&path).map(|m| m.len() > 4096).unwrap_or(false) {
        let content = read(&path);
        let lines: Vec<&str> = content.lines().collect();
        let keep = if lines.len() > 20 { &lines[lines.len() - 20..] } else { &lines[..] };
        let tmp = format!("{}.t", path);
        if write_raw(&tmp, &(keep.join("\n") + "\n")) {
            let _ = fs::rename(&tmp, &path);
        }
    }
}

// ---------------------------------------------------------------------------
// Config
// ---------------------------------------------------------------------------
pub struct CfgSnap {
    pub lines: Vec<(String, String)>,
}

impl CfgSnap {
    pub fn load() -> Self {
        let s = read(&dpath(CFG_NAME));
        let mut lines = Vec::new();
        for l in s.lines() {
            if let Some((k, v)) = l.split_once('=') {
                // getcfg skrip: nilai sampai '=' berikutnya (entri lama bisa berisi '=')
                lines.push((k.to_string(), v.split('=').next().unwrap_or("").to_string()));
            }
        }
        CfgSnap { lines }
    }
    pub fn get(&self, key: &str) -> String {
        // cfgv() skrip membaca berurutan sehingga baris terakhir yang menang
        for (k, v) in self.lines.iter().rev() {
            if k == key {
                return v.clone();
            }
        }
        String::new()
    }
    pub fn has(&self, key: &str) -> bool {
        self.lines.iter().any(|(k, _)| k == key)
    }
}

pub fn cfgv(k: &str) -> String {
    CfgSnap::load().get(k)
}

fn ensure_cfg() {
    let path = dpath(CFG_NAME);
    if !util::exists(&path) {
        let _ = fs::create_dir_all(dir());
        let _ = write_raw(&path, "MODE=balance\nTHERMAL=on\n");
    }
    let cus = dpath("custom");
    if !util::exists(&cus) {
        let _ = fs::create_dir_all(dir());
        let _ = write_raw(&cus, "");
    }
}

struct Lock {
    path: String,
    held: bool,
}

impl Lock {
    fn acquire(path: &str) -> Lock {
        let mut i = 0;
        loop {
            if fs::create_dir(path).is_ok() {
                return Lock { path: path.to_string(), held: true };
            }
            i += 1;
            if i > 40 {
                let _ = fs::remove_dir(path);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        if self.held {
            let _ = fs::remove_dir(&self.path);
        }
    }
}

pub fn set_cfg(key: &str, val: &str) {
    ensure_cfg();
    let path = dpath(CFG_NAME);
    let _l = Lock::acquire(&format!("{}.lk", path));
    let old = read(&path);
    let pre = format!("{}=", key);
    let mut out = String::new();
    for l in old.lines() {
        if !l.starts_with(&pre) {
            out.push_str(l);
            out.push('\n');
        }
    }
    out.push_str(&format!("{}={}\n", key, val));
    let tmp = format!("{}.t.{}", path, std::process::id());
    if write_raw(&tmp, &out) {
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o644));
        let _ = fs::rename(&tmp, &path);
    } else {
        let _ = fs::remove_file(&tmp);
    }
}

pub fn set_cfgs(pairs: &[(&str, &str)]) {
    if pairs.is_empty() {
        return;
    }
    ensure_cfg();
    let path = dpath(CFG_NAME);
    let _l = Lock::acquire(&format!("{}.lk", path));
    let old = read(&path);
    let mut lines: Vec<String> = old.lines().map(|s| s.to_string()).collect();
    for (key, val) in pairs {
        let pre = format!("{}=", key);
        lines.retain(|l| !l.starts_with(&pre));
        lines.push(format!("{}={}", key, val));
    }
    let out = lines.join("\n") + "\n";
    let tmp = format!("{}.t.{}", path, std::process::id());
    if write_raw(&tmp, &out) {
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o644));
        let _ = fs::rename(&tmp, &path);
    } else {
        let _ = fs::remove_file(&tmp);
    }
}

pub fn del_cfg_keys(keys: &[&str]) {
    ensure_cfg();
    let path = dpath(CFG_NAME);
    let _l = Lock::acquire(&format!("{}.lk", path));
    let old = read(&path);
    let lines: Vec<&str> = old.lines().filter(|l| !keys.iter().any(|k| l.starts_with(&format!("{}=", k)))).collect();
    let out = if lines.is_empty() { String::new() } else { lines.join("\n") + "\n" };
    let tmp = format!("{}.t.{}", path, std::process::id());
    if write_raw(&tmp, &out) {
        let _ = fs::rename(&tmp, &path);
    } else {
        let _ = fs::remove_file(&tmp);
    }
}

pub fn del_cfg_prefix(prefixes: &[&str]) {
    ensure_cfg();
    let path = dpath(CFG_NAME);
    let _l = Lock::acquire(&format!("{}.lk", path));
    let old = read(&path);
    let lines: Vec<&str> = old.lines().filter(|l| !prefixes.iter().any(|k| l.starts_with(k))).collect();
    let out = if lines.is_empty() { String::new() } else { lines.join("\n") + "\n" };
    let tmp = format!("{}.t.{}", path, std::process::id());
    if write_raw(&tmp, &out) {
        let _ = fs::rename(&tmp, &path);
    } else {
        let _ = fs::remove_file(&tmp);
    }
}

pub fn set_custom(key: &str, val: &str) {
    let path = dpath("custom");
    let old = read(&path);
    let pre = format!("{}|", key);
    let mut out = String::new();
    for l in old.lines() {
        if !l.starts_with(&pre) {
            out.push_str(l);
            out.push('\n');
        }
    }
    out.push_str(&format!("{}|{}\n", key, val));
    let tmp = format!("{}.t", path);
    if write_raw(&tmp, &out) {
        let _ = fs::rename(&tmp, &path);
    }
}

pub fn mark_custom(key: &str, val: &str) {
    if std::env::var_os("NOSAVE").is_none() {
        set_cfg("MODE", "custom");
        set_custom(key, val);
        crate::up::mode::batsaver("custom");
    }
}

// ---------------------------------------------------------------------------
// Settings (Android)
// ---------------------------------------------------------------------------
pub fn sget_raw(ns: &str, key: &str) -> String {
    let v = out_all("settings", &["get", ns, key]);
    if v.contains("Failure") || v.contains("cmd:") || v.contains("xception") || v == "null" {
        let q = format!("name='{}'", key);
        let c = out("content", &["query", "--uri", &format!("content://settings/{}", ns), "--where", &q]);
        for l in c.lines() {
            if let Some(i) = l.find("value=") {
                let rest = &l[i + 6..];
                let end = rest.find(',').unwrap_or(rest.len());
                return rest[..end].to_string();
            }
        }
    }
    v.trim().to_string()
}

fn cache_ctl(ttl: u64, name: &str, f: impl FnOnce() -> String) -> String {
    if !SC_CACHE.load(Ordering::Relaxed) {
        return f();
    }
    let cf = p(&format!("c.t.{}", name));
    if let Ok(m) = fs::metadata(&cf) {
        if let Ok(mt) = m.modified() {
            if mt.elapsed().map(|d| d.as_secs() < ttl).unwrap_or(false) {
                return read(&cf);
            }
        }
    }
    let v = f();
    if write_raw(&cf, &v) {
        // settings get menulis tanpa newline di cache
    }
    v
}

pub fn sget(ns: &str, key: &str) -> String {
    cache_ctl(15, &format!("s.{}.{}", ns, key), || sget_raw(ns, key))
}

pub fn sput(ns: &str, key: &str, val: &str) {
    let o = out_all("settings", &["put", ns, key, val]);
    if o.contains("Failure") || o.contains("cmd:") || o.contains("xception") {
        let _ = cmd("content", &["insert", "--uri", &format!("content://settings/{}", ns), "--bind", &format!("name:s:{}", key), "--bind", &format!("value:s:{}", val)]);
    }
}

pub fn sdel(ns: &str, key: &str) {
    let _ = cmd("settings", &["delete", ns, key]);
    let q = format!("name='{}'", key);
    let _ = cmd("content", &["delete", "--uri", &format!("content://settings/{}", ns), "--where", &q]);
}

// ---------------------------------------------------------------------------
// Background processes
// ---------------------------------------------------------------------------
extern "C" {
    fn setsid() -> i32;
}

pub fn spawn_self(args: &[String], delay_secs: u64) {
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(_) => return,
    };
    let mut all: Vec<String> = vec!["up".to_string()];
    if delay_secs > 0 {
        all.push("__delay".to_string());
        all.push(delay_secs.to_string());
    }
    all.extend(args.iter().cloned());
    let mut c = Command::new(exe);
    c.args(&all).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    unsafe {
        c.pre_exec(|| {
            // detach dari sesi shell pemanggil; abaikan SIGHUP
            let _ = setsid();
            Ok(())
        });
    }
    let _ = c.spawn();
}

pub fn bg(args: &[&str]) {
    let v: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    spawn_self(&v, 0);
}

pub fn bgx(args: &[&str]) {
    let v: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    spawn_self(&v, 0);
}

pub fn bg_delay(secs: u64, args: &[&str]) {
    let v: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    spawn_self(&v, secs);
}

pub fn kill_pidfile(path: &str) {
    if let Some(pid) = crate::util::read_i64(path) {
        if pid > 1 {
            crate::util::term_pid(pid);
        }
    }
    let _ = fs::remove_file(path);
}

pub fn pid_alive_file(path: &str) -> bool {
    crate::util::read_i64(path).map(crate::util::pid_alive).unwrap_or(false)
}

// ---------------------------------------------------------------------------
// Numeric helpers
// ---------------------------------------------------------------------------
pub fn parse_nums(s: &str) -> Vec<i64> {
    s.split_whitespace().filter_map(|x| x.parse::<i64>().ok()).collect()
}

pub fn maxof(s: &str) -> Option<i64> {
    parse_nums(s).into_iter().max()
}

pub fn minof(s: &str) -> Option<i64> {
    parse_nums(s).into_iter().min()
}

pub fn cap(target: i64, list: &[i64]) -> i64 {
    let mut best: Option<i64> = None;
    for &f in list {
        if f <= target && best.map(|b| f > b).unwrap_or(true) {
            best = Some(f);
        }
    }
    best.unwrap_or(target)
}

pub fn pick(avail: &str, choices: &[&str]) -> String {
    for c in choices {
        if avail.split_whitespace().any(|x| x == *c) {
            return c.to_string();
        }
    }
    String::new()
}

pub fn is_num(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

pub fn is_int(s: &str) -> bool {
    let t = s.strip_prefix('-').unwrap_or(s);
    !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit())
}

pub fn clamp_num(s: &str, def: i64, lo: i64, hi: i64) -> i64 {
    match s.parse::<i64>() {
        Ok(v) => v.clamp(lo, hi),
        Err(_) => def,
    }
}

// ---------------------------------------------------------------------------
// Tambahan helper bersama
// ---------------------------------------------------------------------------
pub fn sleep_ms(ms: u64) {
    if ms > 0 {
        std::thread::sleep(Duration::from_millis(ms));
    }
}

pub fn write_force(path: &str, val: &str) -> bool {
    if let Some(parent) = std::path::Path::new(path).parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
        }
    }
    fs::write(path, format!("{}\n", val)).is_ok()
}

pub fn write_force_raw(path: &str, val: &str) -> bool {
    if let Some(parent) = std::path::Path::new(path).parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
        }
    }
    fs::write(path, val).is_ok()
}

pub fn touch(path: &str) {
    if let Some(parent) = std::path::Path::new(path).parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(f) = fs::OpenOptions::new().create(true).append(true).open(path) {
        drop(f);
    }
}

pub fn has_line(path: &str, line: &str) -> bool {
    read(path).lines().any(|l| l == line)
}

pub fn write_lines(path: &str, lines: &[String]) -> bool {
    if let Some(parent) = std::path::Path::new(path).parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
        }
    }
    let data = if lines.is_empty() { String::new() } else { format!("{}\n", lines.join("\n")) };
    fs::write(path, data).is_ok()
}

pub fn read_first_field(path: &str, sep: char) -> String {
    read_first(path).split(sep).next().unwrap_or("").to_string()
}

pub fn ctl(ttl: u64, name: &str, f: impl FnOnce() -> String) -> String {
    if !SC_CACHE.load(Ordering::Relaxed) {
        return f();
    }
    let cf = p(&format!("c.{}", name));
    if let Ok(m) = fs::metadata(&cf) {
        if let Ok(mt) = m.modified() {
            if mt.elapsed().map(|d| d.as_secs() < ttl).unwrap_or(false) {
                return read(&cf);
            }
        }
    }
    let v = f();
    let _ = write_raw(&cf, &v);
    v
}

/// Cache permanen selama boot untuk baris status (c.s.<nama>), sama dengan cl() di skrip.
pub fn cl_permanent(name: &str, f: impl FnOnce() -> String) -> String {
    let cf = p(&format!("c.s.{}", name));
    if fs::metadata(&cf).map(|m| m.len() > 0).unwrap_or(false) {
        return read(&cf);
    }
    let tmp = format!("{}.t", cf);
    let v = f();
    if !v.is_empty() {
        let _ = write_raw(&tmp, &v);
        let _ = fs::rename(&tmp, &cf);
    } else {
        let _ = fs::remove_file(&tmp);
    }
    v
}

pub fn pidof(pkg: &str) -> Vec<i64> {
    crate::game::pids_of(pkg)
}

pub fn run_self_nosave(action: &str) {
    if let Ok(exe) = std::env::current_exe() {
        let mut c = Command::new(exe);
        c.env("NOSAVE", "1").arg("up");
        for t in action.split_whitespace() {
            c.arg(t);
        }
        let _ = c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
}

pub fn base_name(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_string()
}

pub fn dir_name(path: &str) -> String {
    match path.rfind('/') {
        Some(0) => "/".to_string(),
        Some(i) => path[..i].to_string(),
        None => ".".to_string(),
    }
}

pub fn sanitize_pipe(s: &str) -> String {
    s.replace('|', "").replace('\n', " ")
}

pub fn truncate_chars(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

pub fn quoted_cmd(prog: &str, args: &[&str]) -> String {
    let mut o = prog.to_string();
    for a in args {
        o.push(' ');
        o.push_str(a);
    }
    o
}

pub fn sget_cached_global(key: &str) -> String {
    sget("global", key)
}

// ---------------------------------------------------------------------------
// Glob sederhana (mendukung *, ?, [abc], [a-z], [!..]) seperti glob shell
// ---------------------------------------------------------------------------
pub fn fnmatch(pat: &str, name: &str) -> bool {
    fn m(p: &[char], n: &[char]) -> bool {
        if p.is_empty() {
            return n.is_empty();
        }
        match p[0] {
            '*' => {
                let mut i = 0;
                while i <= n.len() {
                    if m(&p[1..], &n[i..]) {
                        return true;
                    }
                    i += 1;
                }
                false
            }
            '?' => !n.is_empty() && m(&p[1..], &n[1..]),
            '[' => {
                if n.is_empty() {
                    return false;
                }
                let mut i = 1;
                let neg = i < p.len() && (p[i] == '!' || p[i] == '^');
                if neg {
                    i += 1;
                }
                let mut hit = false;
                let c = n[0];
                let mut closed = false;
                while i < p.len() {
                    if p[i] == ']' {
                        closed = true;
                        break;
                    }
                    if i + 2 < p.len() && p[i + 1] == '-' && p[i + 2] != ']' {
                        if c >= p[i] && c <= p[i + 2] {
                            hit = true;
                        }
                        i += 3;
                    } else {
                        if c == p[i] {
                            hit = true;
                        }
                        i += 1;
                    }
                }
                if !closed {
                    return false;
                }
                if hit == neg {
                    return false;
                }
                m(&p[i + 1..], &n[1..])
            }
            c => {
                if n.is_empty() || n[0] != c {
                    return false;
                }
                m(&p[1..], &n[1..])
            }
        }
    }
    let p: Vec<char> = pat.chars().collect();
    let n: Vec<char> = name.chars().collect();
    m(&p, &n)
}

pub fn glob(pattern: &str) -> Vec<String> {
    let pats: Vec<&str> = pattern.split('/').collect();
    let (start, rest): (String, &[&str]) = if pattern.starts_with('/') {
        ("/".to_string(), &pats[1..])
    } else {
        (".".to_string(), &pats[..])
    };
    fn walk(base: &str, comps: &[&str], out: &mut Vec<String>) {
        if comps.is_empty() {
            if util::exists(base) {
                out.push(base.to_string());
            }
            return;
        }
        let comp = comps[0];
        let has_wild = comp.chars().any(|c| matches!(c, '*' | '?' | '['));
        if !has_wild {
            let np = if base == "/" { format!("/{}", comp) } else { format!("{}/{}", base, comp) };
            if base == "/" {
                walk(&np, &comps[1..], out);
            } else {
                walk(&np, &comps[1..], out);
            }
            return;
        }
        let Ok(rd) = fs::read_dir(base) else { return };
        let mut names: Vec<String> = Vec::new();
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n.starts_with('.') && !comp.starts_with('.') {
                continue;
            }
            if fnmatch(comp, &n) {
                names.push(n);
            }
        }
        names.sort();
        if base == "/" {
            names.sort_by(|a, b| a.cmp(b));
        }
        for n in names {
            let np = if base == "/" { format!("/{}", n) } else { format!("{}/{}", base, n) };
            walk(&np, &comps[1..], out);
        }
    }
    let mut out = Vec::new();
    walk(&start, rest, &mut out);
    out
}

pub fn writable(path: &str) -> bool {
    match fs::OpenOptions::new().write(true).open(path) {
        Ok(_) => true,
        Err(_) => false,
    }
}

pub fn read_lines(path: &str) -> Vec<String> {
    read(path).lines().map(|s| s.to_string()).collect()
}
