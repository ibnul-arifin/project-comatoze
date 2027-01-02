//! Port fungsi perawatan/backend dari skrip shell ultrapower (CPU/GPU, DPI, cooling,
//! spoof, ANGLE/tekstur, sistem, RAM cleaner, perekam, UE, idle RAM, status, boot, probe).
use super::store::*;
use super::{audio, charging, display, features, game, mode, thermal};
use crate::util::{self, dpath, dir};
use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::process::{Command, Stdio};

fn quiet(prog: &str, args: &[&str]) {
    let _ = Command::new(prog)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn ok_quiet(prog: &str, args: &[&str]) -> bool {
    Command::new(prog)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn now_epoch() -> i64 {
    util::epoch() as i64
}

fn hms() -> String {
    out("date", &["+%H:%M:%S"])
}

fn rm(p: &str) {
    let _ = fs::remove_file(p);
}

pub fn rm_glob_dir(prefix: &str) {
    let d = dir();
    if let Ok(rd) = fs::read_dir(d) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n.starts_with(prefix) {
                let p = e.path();
                if p.is_file() || p.symlink_metadata().map(|m| m.file_type().is_symlink()).unwrap_or(false) {
                    let _ = fs::remove_file(&p);
                }
            }
        }
    }
}

fn raw_file(path: &str) -> String {
    fs::read(path).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
}

fn pct_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

// ---------------------------------------------------------------------------
// CPU/GPU setter manual (mencatat mode custom)
// ---------------------------------------------------------------------------
pub fn cpu_gov(policy: &str, gov: &str) {
    for p in mode::policies() {
        if policy != "all" && mode::policy_name(&p) != policy {
            continue;
        }
        let _ = w(gov, &format!("{}/scaling_governor", p));
    }
    mark_custom(&format!("cpu_gov_{}", policy), &format!("cpu_gov {} {}", policy, gov));
}

pub fn cpu_freq(policy: &str, min: &str, max: &str) {
    let p = format!("{}/{}", CPU, policy);
    let mn = min.parse::<i64>().unwrap_or(0);
    let mx = max.parse::<i64>().unwrap_or(0);
    mode::range(&format!("{}/scaling_min_freq", p), &format!("{}/scaling_max_freq", p), mn, mx);
    mark_custom(&format!("cpu_freq_{}", policy), &format!("cpu_freq {} {} {}", policy, min, max));
}

pub fn gpu_gov(gov: &str) {
    if let Some(g) = mode::gpu_dir() {
        let _ = w(gov, &format!("{}/governor", g));
    }
    mark_custom("gpu_gov", &format!("gpu_gov {}", gov));
}

pub fn gpu_freq(min: &str, max: &str) {
    if let Some(g) = mode::gpu_dir() {
        let mn = min.parse::<i64>().unwrap_or(0);
        let mx = max.parse::<i64>().unwrap_or(0);
        mode::range(&format!("{}/min_freq", g), &format!("{}/max_freq", g), mn, mx);
    }
    mark_custom("gpu_freq", &format!("gpu_freq {} {}", min, max));
}

// ---------------------------------------------------------------------------
// DPI
// ---------------------------------------------------------------------------
fn parse_after_int(s: &str, start: usize) -> Option<(i64, usize)> {
    let b = s.as_bytes();
    let mut i = start;
    while i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
        i += 1;
    }
    let st = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    if i == st {
        return None;
    }
    let v = s[st..i].parse::<i64>().ok()?;
    Some((v, i))
}

/// Cari "physical density" / "override density" lalu ambil angka setelah pemisah.
fn scan_density_line(line: &str, kind: &str) -> Option<i64> {
    let l = line.to_ascii_lowercase();
    let mut from = 0;
    while let Some(pos) = l[from..].find(kind) {
        let i = from + pos + kind.len();
        let b = l.as_bytes();
        let mut j = i;
        // [ _]* untuk physical_density / override_density
        while j < b.len() && (b[j] == b' ' || b[j] == b'_') {
            j += 1;
        }
        let rest = &l[j..];
        if let Some(r) = rest.strip_prefix("density") {
            let mut k = j + 7;
            let bb = l.as_bytes();
            if k < bb.len() && (bb[k] == b':' || bb[k] == b' ') {
                while k < bb.len() && (bb[k] == b':' || bb[k] == b' ') {
                    k += 1;
                }
                if let Some((v, _)) = parse_after_int(&l, k) {
                    return Some(v);
                }
            }
            let _ = r;
        }
        from = i;
        if from >= l.len() {
            break;
        }
    }
    None
}

fn dpi_phys_density_r() -> String {
    let o = out("wm", &["density"]);
    let mut phys: Option<i64> = None;
    for l in o.lines() {
        if let Some(v) = scan_density_line(l, "physical") {
            phys = Some(v);
            break;
        }
    }
    let mut s = phys.map(|v| v.to_string()).unwrap_or_default();
    if s.is_empty() || s == "0" {
        s = getprop("ro.sf.lcd_density").trim().to_string();
    }
    if s.is_empty() || s == "0" || !s.bytes().all(|b| b.is_ascii_digit()) {
        s.clear();
        let d = out("dumpsys", &["display"]);
        for l in d.lines() {
            let lw = l.to_ascii_lowercase();
            if let Some(i) = lw.find("density") {
                let rest = &lw[i + 7..];
                let b = rest.as_bytes();
                if !b.is_empty() && (b[0] == b'=' || b[0] == b' ') {
                    let mut k = 1;
                    while k < b.len() && b[k] == b' ' {
                        k += 1;
                    }
                    if let Some((v, _)) = parse_after_int(rest, k) {
                        s = v.to_string();
                        break;
                    }
                }
            }
        }
    }
    if s.is_empty() {
        "0".into()
    } else {
        s
    }
}

pub fn dpi_phys_density() -> String {
    let cf = dpath("c.pdens");
    if fs::metadata(&cf).map(|m| m.len() > 0).unwrap_or(false) {
        return read_first(&cf);
    }
    let v = dpi_phys_density_r();
    if !v.is_empty() && v != "0" && v.bytes().all(|b| b.is_ascii_digit()) {
        let _ = write_force(&cf, &v);
    }
    v
}

fn dpi_override_density_r() -> String {
    let o = out("wm", &["density"]);
    for l in o.lines() {
        if let Some(v) = scan_density_line(l, "override") {
            return v.to_string();
        }
    }
    String::new()
}

pub fn dpi_override_density() -> String {
    ctl(15, "t.ovd", dpi_override_density_r)
}

fn parse_size_after<'a>(s: &'a str, marker: &str) -> Option<(i64, i64)> {
    let l = s.to_ascii_lowercase();
    let m = marker.to_ascii_lowercase();
    let i = l.find(&m)?;
    let rest = &s[i + marker.len()..];
    let b = rest.as_bytes();
    let mut k = 0;
    while k < b.len() && (b[k] == b' ' || b[k] == b'\t' || b[k] == b':') {
        k += 1;
    }
    let (w, mut j) = parse_after_int(rest, k)?;
    if j >= b.len() || (b[j] != b'x' && b[j] != b'X') {
        return None;
    }
    j += 1;
    let (h, _) = parse_after_int(rest, j)?;
    Some((w, h))
}

fn dpi_minpx_r() -> String {
    let o = out("wm", &["size"]);
    let mut wh: Option<(i64, i64)> = None;
    for l in o.lines() {
        if let Some(v) = parse_size_after(l, "physical size") {
            wh = Some(v);
            break;
        }
    }
    if wh.is_none() {
        for l in o.lines() {
            if let Some(v) = parse_size_after(l, "override size") {
                wh = Some(v);
                break;
            }
        }
    }
    if wh.is_none() {
        let d = out("dumpsys", &["window", "displays"]);
        for l in d.lines() {
            if let Some(v) = parse_size_after(l, "init=") {
                wh = Some(v);
                break;
            }
        }
    }
    match wh {
        Some((w, h)) => {
            if w <= 0 || h <= 0 {
                String::new()
            } else {
                w.min(h).to_string()
            }
        }
        None => String::new(),
    }
}

pub fn dpi_minpx() -> String {
    let cf = dpath("c.minpx");
    if fs::metadata(&cf).map(|m| m.len() > 0).unwrap_or(false) {
        return read_first(&cf);
    }
    let v = dpi_minpx_r();
    if !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()) {
        let _ = write_force(&cf, &v);
    }
    v
}

pub fn sw_from_density(mp: &str, d: &str) -> String {
    if mp.is_empty() || d.is_empty() || d == "0" {
        return String::new();
    }
    match (mp.parse::<i64>(), d.parse::<i64>()) {
        (Ok(m), Ok(dv)) if dv != 0 => ((m * 160 + dv / 2) / dv).to_string(),
        _ => String::new(),
    }
}

pub fn density_from_sw(mp: &str, sw: &str) -> String {
    if mp.is_empty() || sw.is_empty() || sw == "0" {
        return String::new();
    }
    match (mp.parse::<i64>(), sw.parse::<i64>()) {
        (Ok(m), Ok(sv)) if sv != 0 => ((m * 160 + sv / 2) / sv).to_string(),
        _ => String::new(),
    }
}

pub fn dpi_info() -> String {
    let dens = dpi_phys_density();
    let ovd = dpi_override_density();
    let mp = dpi_minpx();
    let defsw = sw_from_density(&mp, &dens);
    let ovsw = if ovd.is_empty() { String::new() } else { sw_from_density(&mp, &ovd) };
    format!(
        "DPI|{}|{}",
        if defsw.is_empty() { "0".to_string() } else { defsw },
        ovsw
    )
}

pub fn dpi_set(sw: &str) -> String {
    if !pct_digits(sw) {
        return "ERR|nilai tidak valid".into();
    }
    let v = sw.parse::<i64>().unwrap_or(0);
    if v < 300 || v > 1100 {
        return "ERR|nilai di luar jangkauan (300-1100)".into();
    }
    let mp = dpi_minpx();
    if mp.is_empty() {
        return "ERR|tidak bisa membaca resolusi layar".into();
    }
    let d = density_from_sw(&mp, sw);
    if d.is_empty() || d.parse::<i64>().unwrap_or(0) < 1 {
        return "ERR|gagal menghitung density".into();
    }
    quiet("wm", &["density", &d]);
    dpi_info()
}

pub fn dpi_reset() -> String {
    quiet("wm", &["density", "reset"]);
    dpi_info()
}

// ---------------------------------------------------------------------------
// Cooling (pendinginan sementara 120 dtk)
// ---------------------------------------------------------------------------
fn cool_path() -> String {
    dpath("cool")
}

pub fn cool_apply() {
    let g = mode::GpuInfo { dir: mode::gpu_dir(), gpufreq_opp: util::exists("/proc/gpufreq/gpufreq_opp_freq") };
    for p in mode::policies() {
        if !fs::metadata(&p).map(|m| m.is_dir()).unwrap_or(false) {
            continue;
        }
        let imin = read(&format!("{}/cpuinfo_min_freq", p));
        let av = read(&format!("{}/scaling_available_governors", p));
        let gov = pick(&av, &["powersave", "conservative", "schedutil"]);
        if !gov.is_empty() {
            let _ = w(&gov, &format!("{}/scaling_governor", p));
        }
        if !imin.is_empty() {
            let n = imin.parse::<i64>().unwrap_or(0);
            mode::range(&format!("{}/scaling_min_freq", p), &format!("{}/scaling_max_freq", p), n, n);
        }
    }
    if let Some(d) = g.dir {
        let av = read(&format!("{}/available_governors", d));
        let fr = read(&format!("{}/available_frequencies", d));
        let low = minof(&fr);
        let gov = pick(&av, &["powersave", "simple_ondemand", "msm-adreno-tz"]);
        if !gov.is_empty() {
            let _ = w(&gov, &format!("{}/governor", d));
        }
        if let Some(l) = low {
            mode::range(&format!("{}/min_freq", d), &format!("{}/max_freq", d), l, l);
        }
    } else if util::exists("/proc/gpufreq/gpufreq_opp_freq") {
        let _ = fs::write("/proc/gpufreq/gpufreq_opp_freq", "0\n");
    }
    if let Some(hz) = display::rlist().first() {
        let _ = display::refresh(&hz.to_string(), true);
    }
}

pub fn cool_wd() {
    let c = cool_path();
    let _ = write_force(&format!("{}.pid", c), &std::process::id().to_string());
    let end = now_epoch() + 120;
    let _ = write_force(&format!("{}.end", c), &end.to_string());
    rm(&format!("{}.cancel", c));
    while now_epoch() < end {
        if util::exists(&format!("{}.cancel", c)) {
            break;
        }
        sleep_ms(2000);
    }
    game::mode_restore();
    rm(&format!("{}.pid", c));
    rm(&format!("{}.end", c));
    rm(&format!("{}.cancel", c));
}

pub fn cool_start() -> String {
    let c = cool_path();
    mkdir(&dpath(""));
    if pid_alive_file(&format!("{}.pid", c)) {
        return "OK".into();
    }
    cool_apply();
    bg(&["cool_wd"]);
    "OK".into()
}

pub fn cool_stop() -> String {
    let _ = write_force_raw(&format!("{}.cancel", cool_path()), "");
    "OK".into()
}

pub fn cool_status() -> String {
    let c = cool_path();
    let pidf = format!("{}.pid", c);
    let endf = format!("{}.end", c);
    if pid_alive_file(&pidf) && util::exists(&endf) {
        let end = read_first(&endf).parse::<i64>().unwrap_or(0);
        let mut rem = end - now_epoch();
        if rem < 0 {
            rem = 0;
        }
        format!("COOL|{}", rem)
    } else {
        "COOL|0".into()
    }
}

// ---------------------------------------------------------------------------
// Recent tasks & kill semua aplikasi pihak ketiga
// ---------------------------------------------------------------------------
fn recent_tasks() -> Vec<(String, String)> {
    let mut outv = Vec::new();
    for ln in out("dumpsys", &["activity", "recents"]).lines() {
        if !ln.contains("* Recent") && !ln.contains("TaskRecord") {
            continue;
        }
        // tid: sed -n 's/.*#\([0-9][0-9]*\).*/\1/p' -> #angka terakhir yang diikuti angka
        let mut tid = String::new();
        let b = ln.as_bytes();
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'#' && i + 1 < b.len() && b[i + 1].is_ascii_digit() {
                let st = i + 1;
                let mut e = st;
                while e < b.len() && b[e].is_ascii_digit() {
                    e += 1;
                }
                tid = ln[st..e].to_string();
                i = e;
            } else {
                i += 1;
            }
        }
        let parse_pkg = |s: &str| -> String {
            let bb = s.as_bytes();
            let mut best: Option<&str> = None;
            // pola 1: .*[ A]=\([a-zA-Z0-9_.]*\)/.*
            for i in 0..bb.len() {
                if bb[i] == b'=' && i > 0 && (bb[i - 1] == b' ' || bb[i - 1] == b'A') {
                    let st = i + 1;
                    let mut e = st;
                    while e < bb.len() && (bb[e].is_ascii_alphanumeric() || bb[e] == b'_' || bb[e] == b'.') {
                        e += 1;
                    }
                    if e > st && e < bb.len() && bb[e] == b'/' {
                        best = Some(&s[st..e]);
                    }
                }
            }
            if let Some(v) = best {
                return v.to_string();
            }
            // pola 2: .*A=\([a-zA-Z0-9_.]*\) .*
            for i in 0..bb.len().saturating_sub(1) {
                if bb[i] == b'A' && bb[i + 1] == b'=' {
                    let st = i + 2;
                    let mut e = st;
                    while e < bb.len() && (bb[e].is_ascii_alphanumeric() || bb[e] == b'_' || bb[e] == b'.') {
                        e += 1;
                    }
                    if e > st && e < bb.len() && bb[e] == b' ' {
                        best = Some(&s[st..e]);
                    }
                }
            }
            best.unwrap_or("").to_string()
        };
        let pkg = parse_pkg(ln);
        if !tid.is_empty() && !pkg.is_empty() {
            outv.push((tid, pkg));
        }
    }
    outv
}

pub fn killall_apps() -> String {
    let cur = game::fg_pkg();
    let mut n = 0i64;
    let rt = recent_tasks();
    for l in out("pm", &["list", "packages", "-3"]).lines() {
        let p = l.trim_start_matches("package:").trim();
        if p.is_empty() || p == cur {
            continue;
        }
        if p == "com.comatoze" || p.starts_with("com.comatoze.") {
            continue;
        }
        if ok_quiet("am", &["force-stop", p]) {
            n += 1;
        }
        for (tid, tp) in &rt {
            if tp == p {
                if !ok_quiet("am", &["task", "remove", tid]) {
                    let _ = ok_quiet("am", &["stack", "remove", tid]);
                }
            }
        }
    }
    format!("KILLED|{}", n)
}

// ---------------------------------------------------------------------------
// Spoof aplikasi (Zygisk)
// ---------------------------------------------------------------------------
fn spa_path() -> String {
    dpath("spoof_apps")
}

fn spoof_valid(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 40
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b' ' || matches!(b, b'.' | b'_' | b'+' | b'-'))
}

fn spoofapp_pkg_ok(p: &str) -> bool {
    !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_')
}

fn write_spa(lines: &[String]) -> bool {
    let path = spa_path();
    let data = if lines.is_empty() { String::new() } else { format!("{}\n", lines.join("\n")) };
    let okw = write_raw(&path, &data).then(|| {
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o644));
        true
    });
    okw.is_some()
}

pub fn spoofapp_add(args: &[String]) -> String {
    let g = |i: usize| args.get(i).map(String::as_str).unwrap_or("");
    let (p, key, mfr, model) = (g(0), g(1), g(2), g(3));
    if !spoofapp_pkg_ok(p) {
        return "ERR|nama paket tidak valid".into();
    }
    if key.is_empty() || !key.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_') {
        return "ERR|key tidak valid".into();
    }
    if !spoof_valid(mfr) || !spoof_valid(model) {
        return "ERR|nilai tidak valid (hanya huruf/angka/spasi . _ + -)".into();
    }
    let full0 = g(4);
    let full = if full0.is_empty() { "0" } else { full0 };
    if full != "0" && full != "1" {
        return "ERR|nilai full harus 0 atau 1".into();
    }
    let mut chip = [g(5).to_string(), g(6).to_string(), g(7).to_string(), g(8).to_string()];
    for cv in &chip {
        if !cv.is_empty() && cv != "-" && !spoof_valid(cv) {
            return "ERR|nilai chip tidak valid".into();
        }
    }
    for c in chip.iter_mut() {
        if c == "-" {
            c.clear();
        }
    }
    let path = spa_path();
    let old = raw_file(&path);
    let mut lines: Vec<String> = old
        .lines()
        .filter(|l| l.split('|').next().unwrap_or("") != p)
        .map(|s| s.to_string())
        .collect();
    lines.push(format!(
        "{}|{}|{}|{}|1|{}|{}|{}|{}|{}",
        p, key, mfr, model, full, chip[0], chip[1], chip[2], chip[3]
    ));
    write_spa(&lines);
    quiet("am", &["force-stop", p]);
    "OK".into()
}

fn awk_fields(line: &str) -> Vec<String> {
    line.split('|').map(|s| s.to_string()).collect()
}

fn ensure_field(f: &mut Vec<String>, idx0: usize, def: &str) {
    if f.len() <= idx0 {
        f.resize(idx0 + 1, String::new());
    }
    if f.len() <= idx0 {
        f.resize(idx0 + 1, String::new());
    }
    if f.get(idx0).map(|s| s.is_empty()).unwrap_or(true) {
        if def.is_empty() {
            // biarkan kosong; hanya perluas
        }
    }
}

fn pad_awk_field(f: &mut Vec<String>, idx0: usize) -> &mut String {
    if f.len() <= idx0 {
        f.resize(idx0 + 1, String::new());
    }
    &mut f[idx0]
}

pub fn spoofapp_chip(args: &[String]) -> String {
    let g = |i: usize| args.get(i).map(String::as_str).unwrap_or("");
    let p = g(0);
    if !spoofapp_pkg_ok(p) {
        return "ERR|nama paket tidak valid".into();
    }
    let vals = [g(1), g(2), g(3), g(4)];
    for cv in vals {
        if !cv.is_empty() && cv != "-" && !spoof_valid(cv) {
            return "ERR|nilai chip tidak valid".into();
        }
    }
    let path = spa_path();
    if !util::exists(&path) {
        return "ERR|daftar masih kosong".into();
    }
    let old = raw_file(&path);
    let mut lines = Vec::new();
    for l in old.lines() {
        let mut f = awk_fields(l);
        if f.first().map(String::as_str) == Some(p) {
            // if(NF<5)$5="1"; if(NF<6)$6="0"; $7..$10=...
            if f.len() < 5 {
                f.resize(5, String::new());
                f[4] = "1".into();
            }
            if f.len() < 6 {
                f.resize(6, String::new());
                f[5] = "0".into();
            }
            if f.len() < 10 {
                f.resize(10, String::new());
            }
            for (k, cv) in vals.iter().enumerate() {
                f[6 + k] = if *cv == "-" { String::new() } else { cv.to_string() };
            }
        }
        lines.push(f.join("|"));
    }
    write_spa(&lines);
    quiet("am", &["force-stop", p]);
    "OK".into()
}

pub fn spoofapp_flag(args: &[String]) -> String {
    let g = |i: usize| args.get(i).map(String::as_str).unwrap_or("");
    let (p, flag, v) = (g(0), g(1), g(2));
    if !spoofapp_pkg_ok(p) {
        return "ERR|nama paket tidak valid".into();
    }
    if flag != "on" && flag != "full" {
        return "ERR|flag tidak dikenal".into();
    }
    if v != "0" && v != "1" {
        return "ERR|nilai harus 0 atau 1".into();
    }
    let path = spa_path();
    if !util::exists(&path) {
        return "ERR|daftar masih kosong".into();
    }
    let old = raw_file(&path);
    let mut lines = Vec::new();
    for l in old.lines() {
        let mut f = awk_fields(l);
        if f.first().map(String::as_str) == Some(p) {
            if f.len() < 5 {
                f.resize(5, String::new());
                f[4] = "1".into();
            }
            if f.len() < 6 {
                f.resize(6, String::new());
                f[5] = "0".into();
            }
            if flag == "on" {
                f[4] = v.to_string();
            } else {
                f[5] = v.to_string();
            }
        }
        lines.push(f.join("|"));
    }
    write_spa(&lines);
    quiet("am", &["force-stop", p]);
    "OK".into()
}

pub fn spoofapp_del(p: &str) -> String {
    if !spoofapp_pkg_ok(p) {
        return "ERR|nama paket tidak valid".into();
    }
    let path = spa_path();
    if util::exists(&path) {
        let old = raw_file(&path);
        let lines: Vec<String> = old
            .lines()
            .filter(|l| l.split('|').next().unwrap_or("") != p)
            .map(|s| s.to_string())
            .collect();
        write_spa(&lines);
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o644));
    }
    quiet("am", &["force-stop", p]);
    "OK".into()
}

pub fn spoofapp_test(p: &str) -> String {
    if !spoofapp_pkg_ok(p) {
        return "ERR|nama paket tidak valid".into();
    }
    let needle = format!("spoof {} -> ", p);
    let log = out("logcat", &["-d", "-s", "ComatozeZ"]);
    let mut last: Option<String> = None;
    for l in log.lines() {
        if l.contains(&needle) {
            last = Some(l.to_string());
        }
    }
    let Some(l) = last else { return "NONE".into() };
    let parts: Vec<&str> = l.split_whitespace().collect();
    let f1 = parts.first().copied().unwrap_or("");
    let f2: String = parts.get(1).map(|s| s.chars().take(8).collect()).unwrap_or_default();
    let rest = match l.find("ComatozeZ: ") {
        Some(i) => &l[i + "ComatozeZ: ".len()..],
        None => l.as_str(),
    };
    format!("LOG|{} {}|{}", f1, f2, rest)
}

// ---------------------------------------------------------------------------
// ANGLE & pengaturan tekstur
// ---------------------------------------------------------------------------
fn aap_path() -> String {
    dpath("angle_apps")
}
fn aao_path() -> String {
    dpath("angle_prop.orig")
}
fn anl_path() -> String {
    dpath("angle_last.txt")
}
const ANGLE_PROP: &str = "debug.angle.feature_overrides_enabled";

fn angle_pkg_ok(p: &str) -> bool {
    !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_')
}

pub fn angle_ok_r() -> bool {
    if getprop("ro.gfx.angle.supported") == "true" {
        return true;
    }
    if ok_quiet("pm", &["path", "com.android.angle"]) || ok_quiet("pm", &["path", "com.google.android.angle"]) {
        return true;
    }
    for d in [
        "/system/lib64",
        "/system/lib64/egl",
        "/vendor/lib64",
        "/vendor/lib64/egl",
        "/system/lib",
        "/system/lib/egl",
        "/vendor/lib",
        "/vendor/lib/egl",
    ] {
        if util::exists(&format!("{}/libGLESv2_angle.so", d)) || util::exists(&format!("{}/libEGL_angle.so", d)) {
            return true;
        }
    }
    false
}

pub fn angle_yn() -> String {
    if angle_ok_r() { "yes".into() } else { "no".into() }
}

pub fn angle_ok() -> bool {
    ctl(600, "l.angle", angle_yn) == "yes"
}

pub fn tex_feat(pkg: &str) -> Option<String> {
    let v = cfgv(&format!("TEX_{}", pkg));
    if v.is_empty() {
        return None;
    }
    let l = v.split('|').next().unwrap_or("");
    let st = v.split_once('|').map(|(_, s)| s).unwrap_or(&v);
    let level = match l {
        "1" | "2" | "3" | "4" => l,
        _ => "4",
    };
    let f = if st == "blok" {
        "forceNearestFiltering:forceNearestMipFiltering:forceTextureLodOffset4".to_string()
    } else if st == "pixel" {
        format!("forceNearestFiltering:forceNearestMipFiltering:forceTextureLodOffset{}", level)
    } else {
        format!("forceTextureLodOffset{}", level)
    };
    Some(f)
}

pub fn tex_forget(pkg: &str) {
    let a = format!("TEX_{}", pkg);
    let b = format!("TEXA_{}", pkg);
    del_cfg_keys(&[&a, &b]);
}

fn angle_write(key: &str, val: &str) -> bool {
    sput("global", key, val);
    if sget("global", key) == val {
        return true;
    }
    let _ = cmd("settings", &["put", "global", key, val]);
    if sget("global", key) == val {
        return true;
    }
    let nm = format!("name:s:{}", key);
    let vv = format!("value:s:{}", val);
    let _ = cmd(
        "content",
        &["insert", "--uri", "content://settings/global", "--bind", &nm, "--bind", &vv],
    );
    if sget("global", key) == val {
        return true;
    }
    append_line(&anl_path(), &format!("GAGAL menulis {}", key));
    false
}

pub fn angle_compose(drop: &str) {
    let aap = aap_path();
    let aap_raw = raw_file(&aap);
    let own_inner = aap_raw.replace('\n', " ");
    let own = format!(" {} ", own_inner);
    let own_tokens: Vec<&str> = aap_raw.split_whitespace().collect();
    let drop_tokens: Vec<&str> = drop.split_whitespace().collect();
    let mut p = sget("global", "angle_gl_driver_selection_pkgs");
    let mut v = sget("global", "angle_gl_driver_selection_values");
    if p == "null" {
        p.clear();
    }
    if v == "null" {
        v.clear();
    }
    let vals: Vec<&str> = v.split(',').collect();
    let qs: Vec<&str> = p.split(',').filter(|q| !q.is_empty()).collect();
    let mut kp: Vec<String> = Vec::new();
    let mut kv: Vec<String> = Vec::new();
    for (i, q) in qs.iter().enumerate() {
        let mut val = vals.get(i).copied().unwrap_or("");
        if own_tokens.iter().any(|t| t == q) {
            continue;
        }
        if drop_tokens.iter().any(|t| t == q) {
            continue;
        }
        if val.is_empty() {
            val = "angle";
        }
        kp.push(q.to_string());
        kv.push(val.to_string());
    }
    for q in aap_raw.split_whitespace() {
        kp.push(q.to_string());
        kv.push("angle".into());
    }
    let kp_s = kp.join(",");
    let kv_s = kv.join(",");
    let anl = anl_path();
    let head = format!(
        "sebelum  : pkgs=[{}] vals=[{}]\nsesudah  : pkgs=[{}] vals=[{}]\nmilik     :{}\n",
        p, v, kp_s, kv_s, own
    );
    let _ = write_raw(&anl, &head);
    if !kp_s.is_empty() {
        if angle_write("angle_gl_driver_selection_pkgs", &kp_s) {
            let _ = angle_write("angle_gl_driver_selection_values", &kv_s);
        }
    } else {
        sdel("global", "angle_gl_driver_selection_pkgs");
        sdel("global", "angle_gl_driver_selection_values");
    }
    append_line(
        &anl,
        &format!(
            "terbaca  : pkgs=[{}] vals=[{}]",
            sget("global", "angle_gl_driver_selection_pkgs"),
            sget("global", "angle_gl_driver_selection_values")
        ),
    );
}

fn angle_setprop(val: &str) {
    if !ok("setprop", &[ANGLE_PROP, val]) {
        let _ = cmd("resetprop", &["-n", ANGLE_PROP, val]);
    }
}

pub fn angle_prop_apply() {
    let aap = aap_path();
    let aao = aao_path();
    let nonempty = fs::metadata(&aap).map(|m| m.len() > 0).unwrap_or(false);
    if nonempty {
        if !util::exists(&aao) {
            let _ = write_force_raw(&aao, &format!("{}\n", getprop(ANGLE_PROP)));
        }
        let cur = read_first(&dpath("tex_cur"));
        let aap_lines: Vec<String> = raw_file(&aap).lines().map(|s| s.to_string()).collect();
        let mut f = String::new();
        if !cur.is_empty() && aap_lines.iter().any(|l| l == &cur) {
            f = tex_feat(&cur).unwrap_or_default();
        } else {
            for q in &aap_lines {
                if let Some(x) = tex_feat(q.trim()) {
                    f = x;
                    break;
                }
            }
        }
        angle_setprop(&f);
    } else if util::exists(&aao) {
        let v = read(&aao);
        angle_setprop(&v);
        rm(&aao);
    }
}

pub fn angle_regame() {
    let a = cfgv("GFX_ANGLE");
    if !a.is_empty() && a != "default" {
        let _ = game::gfx_angle(&a);
    }
}

pub fn tex_cur(pkg: &str) {
    let aap = aap_path();
    if fs::metadata(&aap).map(|m| m.len() > 0).unwrap_or(false) {
        let _ = write_force(&dpath("tex_cur"), pkg);
        angle_prop_apply();
    }
}

pub fn tex_status() -> String {
    let games = raw_file(&dpath("games.txt"));
    let mut o = String::new();
    for q in games.split_whitespace() {
        let v = cfgv(&format!("TEX_{}", q));
        if !v.is_empty() {
            let l = v.split('|').next().unwrap_or("");
            let st = v.split_once('|').map(|(_, s)| s).unwrap_or(&v);
            o.push_str(&format!("{}~{}~{};", q, l, st));
        }
    }
    if o.ends_with(';') {
        o.pop();
    }
    format!("TEX|{}", o)
}

fn tex_verify(pkg: &str) -> String {
    let p = format!(",{},", sget("global", "angle_gl_driver_selection_pkgs"));
    let wfeat = tex_feat(pkg).unwrap_or_default();
    let g = getprop(ANGLE_PROP);
    if !p.contains(&format!(",{},", pkg)) {
        let extra = if angle_ok_r() { "" } else { "; ANGLE tidak terdeteksi di HP ini" };
        return format!(
            "ERR|sistem menolak daftar ANGLE (angle_gl_driver_selection_pkgs kosong){}",
            extra
        );
    }
    if g != wfeat {
        return format!(
            "ERR|properti override tidak menempel (baca: {}) - ROM memblokir setprop debug.angle",
            if g.is_empty() { "kosong".to_string() } else { g }
        );
    }
    "OK".into()
}

pub fn tex_diag_str() -> String {
    let mut o = String::new();
    let mut line = |s: String| {
        o.push_str(&s);
        o.push('\n');
    };
    line(format!(
        "angle_gl_driver_selection_pkgs={}",
        sget("global", "angle_gl_driver_selection_pkgs")
    ));
    line(format!(
        "angle_gl_driver_selection_values={}",
        sget("global", "angle_gl_driver_selection_values")
    ));
    line(format!("{}={}", ANGLE_PROP, getprop(ANGLE_PROP)));
    line(format!(
        "ro.gfx.angle.supported={} | angle_ok={}",
        getprop("ro.gfx.angle.supported"),
        if angle_ok_r() { "ya" } else { "tidak" }
    ));
    let aap_raw = raw_file(&aap_path());
    for q in aap_raw.split_whitespace() {
        let pids = pidof(q);
        let pid = pids.first().copied();
        line(format!(
            "[{}] TEX={} fitur={} skala={}",
            q,
            cfgv(&format!("TEX_{}", q)),
            tex_feat(q).unwrap_or_default(),
            cfgv(&format!("GFXS_{}", q))
        ));
        if let Some(pid) = pid {
            let maps = raw_file(&format!("/proc/{}/maps", pid));
            let cnt = |needle: &str| maps.lines().filter(|l| l.contains(needle)).count();
            line(format!(
                "   pid={} ANGLE_dimuat={} GLES_mali={} vulkan={}",
                pid,
                cnt("angle"),
                cnt("libGLES_mali"),
                cnt("libvulkan")
            ));
        } else {
            line("   (game tidak berjalan)".to_string());
        }
    }
    o
}

pub fn tex_diag() {
    print!("{}", tex_diag_str());
}

pub fn tex_cmd(args: &[String]) -> String {
    let g = |i: usize| args.get(i).map(String::as_str).unwrap_or("");
    match g(0) {
        "set" => {
            let pkg = g(1);
            let level = g(2);
            let style = g(3);
            if !angle_pkg_ok(pkg) {
                return "ERR|nama paket tidak valid".into();
            }
            if !matches!(level, "1" | "2" | "3" | "4") {
                return "ERR|level 1-4".into();
            }
            if !matches!(style, "blur" | "pixel" | "blok") {
                return "ERR|gaya blur, pixel atau blok".into();
            }
            let aap = aap_path();
            let mut new = false;
            if !util::exists(&aap) {
                let _ = write_raw(&aap, "");
            }
            if !has_line(&aap, pkg) {
                new = true;
                set_cfg(&format!("TEXA_{}", pkg), "1");
                append_line(&aap, pkg);
            }
            let tv = format!("{}|{}", level, style);
            set_cfg(&format!("TEX_{}", pkg), &tv);
            let _ = write_force(&dpath("tex_cur"), pkg);
            if style == "blur" {
                let sv = match level {
                    "1" => "100",
                    "2" => "85",
                    "3" => "68",
                    _ => "52",
                };
                set_cfg(&format!("TEXS_{}", pkg), "1");
                let _ = game::gfx_scale(&[pkg.to_string(), sv.to_string()]);
            } else if cfgv(&format!("TEXS_{}", pkg)) == "1" {
                let _ = game::gfx_scale(&[pkg.to_string(), "100".to_string()]);
                let k = format!("TEXS_{}", pkg);
                del_cfg_keys(&[&k]);
            }
            if cfgv(&format!("TEX_{}", pkg)) != tv {
                set_cfg(&format!("TEX_{}", pkg), &tv);
            }
            if new {
                angle_compose("");
            }
            angle_prop_apply();
            quiet("am", &["force-stop", pkg]);
            if new {
                game::ui_restart();
            }
            if cfgv(&format!("TEX_{}", pkg)) != tv {
                set_cfg(&format!("TEX_{}", pkg), &tv);
            }
            tex_verify(pkg)
        }
        "show" => tex_status(),
        "off" => {
            let pkg = g(1);
            if !angle_pkg_ok(pkg) {
                return "ERR|nama paket tidak valid".into();
            }
            let auto = cfgv(&format!("TEXA_{}", pkg));
            tex_forget(pkg);
            if cfgv(&format!("TEXS_{}", pkg)) == "1" {
                let _ = game::gfx_scale(&[pkg.to_string(), "100".to_string()]);
                let k = format!("TEXS_{}", pkg);
                del_cfg_keys(&[&k]);
            }
            if auto == "1" {
                let _ = angle_app(&["del".to_string(), pkg.to_string()]);
                game::ui_restart();
            } else {
                angle_prop_apply();
                quiet("am", &["force-stop", pkg]);
            }
            "OK".into()
        }
        "cur" => {
            let pkg = g(1);
            if angle_pkg_ok(pkg) {
                tex_cur(pkg);
            }
            "OK".into()
        }
        _ => "ERR|perintah tex tidak dikenal".into(),
    }
}

pub fn angle_app(args: &[String]) -> String {
    let g = |i: usize| args.get(i).map(String::as_str).unwrap_or("");
    let aap = aap_path();
    match g(0) {
        "add" => {
            let pkg = g(1);
            if !angle_pkg_ok(pkg) {
                return "ERR|nama paket tidak valid".into();
            }
            if !util::exists(&aap) {
                let _ = write_raw(&aap, "");
            }
            if !has_line(&aap, pkg) {
                append_line(&aap, pkg);
            }
            angle_compose("");
            angle_prop_apply();
            quiet("am", &["force-stop", pkg]);
            "OK".into()
        }
        "del" => {
            let pkg = g(1);
            if !angle_pkg_ok(pkg) {
                return "ERR|nama paket tidak valid".into();
            }
            if util::exists(&aap) {
                let old = raw_file(&aap);
                let lines: Vec<String> = old.lines().filter(|l| *l != pkg).map(|s| s.to_string()).collect();
                let data = if lines.is_empty() { String::new() } else { format!("{}\n", lines.join("\n")) };
                let _ = write_raw(&aap, &data);
            }
            tex_forget(pkg);
            angle_compose(pkg);
            angle_regame();
            angle_prop_apply();
            quiet("am", &["force-stop", pkg]);
            "OK".into()
        }
        "all" => {
            if !util::exists(&aap) {
                let _ = write_raw(&aap, "");
            }
            for gname in raw_file(&dpath("games.txt")).split_whitespace() {
                if angle_pkg_ok(gname) && !has_line(&aap, gname) {
                    append_line(&aap, gname);
                }
            }
            angle_compose("");
            angle_prop_apply();
            "OK".into()
        }
        "clear" => {
            let old = raw_file(&aap).replace('\n', " ");
            for gname in old.split_whitespace() {
                tex_forget(gname);
            }
            rm(&aap);
            angle_compose(&old);
            angle_regame();
            angle_prop_apply();
            "OK".into()
        }
        _ => "ERR|perintah angle_app tidak dikenal".into(),
    }
}

pub fn angle_boot() {
    rm(&aao_path());
    let aap = aap_path();
    if fs::metadata(&aap).map(|m| m.len() > 0).unwrap_or(false) {
        angle_compose("");
        angle_prop_apply();
    }
}

// ---------------------------------------------------------------------------
// Sistem: cache/trim, warna layar, debug, baris identitas
// ---------------------------------------------------------------------------
pub fn free_kb() -> String {
    let o = out("df", &["-k", "/data"]);
    let last = o.lines().last().unwrap_or("");
    let f: Vec<&str> = last.split_whitespace().collect();
    if f.len() >= 6 {
        f[3].to_string()
    } else {
        f.get(2).copied().unwrap_or("").to_string()
    }
}

pub fn cache_clean() -> String {
    let b = free_kb().parse::<i64>().unwrap_or(0);
    quiet("cmd", &["package", "trim-caches", "9999G"]);
    quiet("sync", &[]);
    let a = free_kb().parse::<i64>().unwrap_or(0);
    format!("OK|{}", a - b)
}

pub fn trim_run() -> String {
    bg(&["__trim"]);
    "OK".into()
}

pub fn trim_job() {
    for m in ["/data", "/cache", "/metadata"] {
        if fs::metadata(m).map(|x| x.is_dir()).unwrap_or(false) {
            quiet("fstrim", &[m]);
        }
    }
}

pub fn bgdexopt_job() {
    quiet("cmd", &["package", "bg-dexopt-job"]);
}

pub fn pct_ok(s: &str, lo: i64, hi: i64) -> bool {
    if !pct_digits(s) {
        return false;
    }
    match s.parse::<i64>() {
        Ok(v) => v >= lo && v <= hi,
        Err(_) => false,
    }
}

pub fn pf(v: i64) -> String {
    format!("{}.{:02}", v / 100, v % 100)
}

pub fn color_apply() {
    let s = cfgv("COL_SAT");
    let r = cfgv("COL_R");
    let g = cfgv("COL_G");
    let b = cfgv("COL_B");
    let c = cfgv("COL_CON");
    let l = cfgv("COL_BRI");
    let w = cfgv("COL_WRM");
    let s = if s.is_empty() { "100".to_string() } else { s };
    let r = if r.is_empty() { "100".to_string() } else { r };
    let g = if g.is_empty() { "100".to_string() } else { g };
    let b = if b.is_empty() { "100".to_string() } else { b };
    let c = if c.is_empty() { "100".to_string() } else { c };
    let l = if l.is_empty() { "100".to_string() } else { l };
    let w = if w.is_empty() { "0".to_string() } else { w };
    let sp = pf(s.parse::<i64>().unwrap_or(100));
    quiet("service", &["call", "SurfaceFlinger", "1022", "f", &sp]);
    let combo = format!("{}{}{}{}{}{}", r, g, b, c, l, w);
    if combo == "1001001001001000" {
        quiet("service", &["call", "SurfaceFlinger", "1015", "i32", "0"]);
    } else {
        let (ri, gi, bi, ci, li, wi) = (
            r.parse::<f64>().unwrap_or(100.0),
            g.parse::<f64>().unwrap_or(100.0),
            b.parse::<f64>().unwrap_or(100.0),
            c.parse::<f64>().unwrap_or(100.0),
            l.parse::<f64>().unwrap_or(100.0),
            w.parse::<f64>().unwrap_or(0.0),
        );
        let k = ci / 100.0;
        let o = 0.5 * (1.0 - k);
        let ra = ri / 100.0 * li / 100.0 * k * (1.0 + wi / 250.0);
        let ga = gi / 100.0 * li / 100.0 * k;
        let ba = bi / 100.0 * li / 100.0 * k * (1.0 - wi / 250.0);
        let a = format!("{:.3}", ra);
        let bb = format!("{:.3}", ga);
        let cc = format!("{:.3}", ba);
        let oo = format!("{:.3}", o);
        let one = "1".to_string();
        let zero = "0".to_string();
        let args = [
            "call", "SurfaceFlinger", "1015", "i32", "1", "f", &a, "f", &zero, "f", &zero, "f", &zero,
            "f", &zero, "f", &bb, "f", &zero, "f", &zero, "f", &zero, "f", &zero, "f", &cc, "f", &zero,
            "f", &oo, "f", &oo, "f", &oo, "f", &one,
        ];
        quiet("service", &args);
    }
}

pub fn color_set(args: &[String]) -> String {
    let g = |i: usize| args.get(i).map(String::as_str).unwrap_or("");
    let (a, b, c, d) = (g(0), g(1), g(2), g(3));
    if !(pct_ok(a, 0, 250) && pct_ok(b, 30, 100) && pct_ok(c, 30, 100) && pct_ok(d, 30, 100)) {
        return "ERR|nilai di luar batas".into();
    }
    let e = if g(4).is_empty() { "100" } else { g(4) };
    let f = if g(5).is_empty() { "100" } else { g(5) };
    let w = if g(6).is_empty() { "0" } else { g(6) };
    if !(pct_ok(e, 50, 150) && pct_ok(f, 50, 120)) {
        return "ERR|nilai di luar batas".into();
    }
    let w_ok = if w.starts_with('-') {
        w.len() >= 2 && w.as_bytes()[1].is_ascii_digit()
    } else {
        !w.is_empty() && w.as_bytes()[0].is_ascii_digit()
    };
    if !w_ok {
        return "ERR|suhu tidak valid".into();
    }
    let wi = w.parse::<i64>().unwrap_or(999);
    if wi < -50 || wi > 50 {
        return "ERR|suhu -50..50".into();
    }
    set_cfgs(&[
        ("COL_SAT", a),
        ("COL_R", b),
        ("COL_G", c),
        ("COL_B", d),
        ("COL_CON", e),
        ("COL_BRI", f),
        ("COL_WRM", w),
    ]);
    color_apply();
    "OK".into()
}

pub fn color_reset() -> String {
    del_cfg_keys(&["COL_SAT", "COL_R", "COL_G", "COL_B", "COL_CON", "COL_BRI", "COL_WRM"]);
    color_apply();
    "OK".into()
}

pub fn color_boot() {
    let any = format!(
        "{}{}{}{}{}{}{}",
        cfgv("COL_SAT"),
        cfgv("COL_R"),
        cfgv("COL_G"),
        cfgv("COL_B"),
        cfgv("COL_CON"),
        cfgv("COL_BRI"),
        cfgv("COL_WRM")
    );
    if !any.is_empty() {
        color_apply();
    }
}

pub fn dbg_off() {
    quiet("cmd", &["looper_stats", "disable"]);
    quiet("dumpsys", &["binder_calls_stats", "--disable"]);
    quiet("dumpsys", &["binder_calls_stats", "--disable-detailed-tracking"]);
    quiet("atrace", &["--async_stop"]);
    for t in [
        "/sys/kernel/tracing/tracing_on",
        "/sys/kernel/debug/tracing/tracing_on",
        "/sys/kernel/tracing/buffer_size_kb",
        "/sys/kernel/debug/tracing/buffer_size_kb",
    ] {
        if writable(t) {
            let _ = fs::write(t, "0\n");
        }
    }
    quiet("setprop", &["debug.atrace.tags.enableflags", "0"]);
    quiet("setprop", &["log.tag.I", "2"]);
    quiet("setprop", &["persist.sys.spc.enabled", "0"]);
    mkdir(&dpath(""));
    touch(&dpath("dbg.off"));
    for s in ["traced", "traced_probes", "perfetto"] {
        quiet("stop", &[s]);
    }
}

pub fn dbg_on() {
    quiet("cmd", &["looper_stats", "enable"]);
    quiet("dumpsys", &["binder_calls_stats", "--enable"]);
    if util::exists(&dpath("dbg.off")) {
        quiet("start", &["traced"]);
        quiet("start", &["traced_probes"]);
        quiet("start", &["perfetto"]);
        rm(&dpath("dbg.off"));
    }
}

pub fn socn_line() -> String {
    let s = crate::soc::device_soc();
    format!("SOCN|{}|{}|{}", s.raw, s.vendor, s.name)
}

pub fn dev_line() -> String {
    format!(
        "DEV|{}|{}|{}|{}|{}|{}",
        getprop("ro.product.brand"),
        getprop("ro.product.model"),
        features::soc(),
        out("uname", &["-r"]),
        getprop("ro.build.version.release"),
        features::gpu_type()
    )
}

pub fn chipz_line() -> String {
    let data = fs::read(modp("zygisk/arm64-v8a.so")).unwrap_or_default();
    let yes = data.windows(b"SOC_MODEL".len()).any(|w| w == b"SOC_MODEL");
    format!("CHIPZ|{}", if yes { "yes" } else { "no" })
}

pub fn gw_heal() {
    if pid_alive_file(&dpath("game.pid")) {
        return;
    }
    if util::exists(&dpath("skip")) {
        return;
    }
    glog("pemantau mati -> dihidupkan lagi");
    game::game_sync();
}

pub fn app_perm() {
    quiet("pm", &["grant", "com.comatoze", "android.permission.POST_NOTIFICATIONS"]);
    quiet("appops", &["set", "com.comatoze", "WRITE_SETTINGS", "allow"]);
    quiet("appops", &["set", "com.comatoze", "SYSTEM_ALERT_WINDOW", "allow"]);
    for ap in ["com.comatoze"] {
        if !ok_quiet("pm", &["path", ap]) {
            continue;
        }
        for op in ["RUN_IN_BACKGROUND", "RUN_ANY_IN_BACKGROUND", "START_FOREGROUND"] {
            quiet("appops", &["set", ap, op, "allow"]);
        }
        let plus = format!("+{}", ap);
        quiet("cmd", &["deviceidle", "whitelist", &plus]);
        quiet("cmd", &["deviceidle", "sys-whitelist", &plus]);
        quiet("am", &["set-standby-bucket", ap, "active"]);
        quiet("am", &["set-bg-restriction-level", "--user", "0", ap, "unrestricted"]);
        quiet("cmd", &["appops", "set", ap, "RUN_ANY_IN_BACKGROUND", "allow"]);
    }
    quiet("am", &["start-foreground-service", "-n", "com.comatoze/.StatusService"]);
}

// ---------------------------------------------------------------------------
// RAM cleaner
// ---------------------------------------------------------------------------
fn launch_before_slash(s: &str) -> String {
    let last = s.lines().last().unwrap_or("");
    last.split('/').next().unwrap_or("").to_string()
}

pub fn ram_keep() -> String {
    let mut parts: Vec<String> = Vec::new();
    parts.push("com.comatoze".into());
    let gf = game::game_fg();
    for x in gf.split_whitespace() {
        parts.push(x.to_string());
    }
    let ime = sget("secure", "default_input_method");
    if !ime.is_empty() && ime != "null" {
        let p = ime.split('/').next().unwrap_or("");
        if !p.is_empty() {
            parts.push(p.to_string());
        }
    }
    let hl = out(
        "cmd",
        &[
            "package",
            "resolve-activity",
            "--brief",
            "-a",
            "android.intent.action.MAIN",
            "-c",
            "android.intent.category.HOME",
        ],
    );
    let last = hl.lines().last().unwrap_or("");
    if last.contains('/') {
        let p = last.split('/').next().unwrap_or("");
        if !p.is_empty() {
            parts.push(p.to_string());
        }
    }
    parts.join(" ")
}

pub fn ram_compact() {
    let keep = format!(" {} ", ram_keep());
    let pk = out("pm", &["list", "packages", "-3"]);
    let ua_inner: Vec<&str> = pk.lines().map(|l| l.trim_start_matches("package:")).filter(|x| !x.is_empty()).collect();
    let ua = format!(" {} ", ua_inner.join(" "));
    let games = raw_file(&dpath("games.txt"));
    for g in games.split_whitespace() {
        if !pidof(g).is_empty() {
            return;
        }
    }
    let ps = out("ps", &["-A", "-o", "NAME"]);
    let mut names: BTreeSet<String> = BTreeSet::new();
    for l in ps.lines() {
        let n = l.trim();
        if n.contains('.') {
            names.insert(n.to_string());
        }
    }
    let mut cn = 0;
    for n in names.into_iter().take(60) {
        if cn >= 15 {
            break;
        }
        let b = n.split(':').next().unwrap_or("");
        if keep.contains(&format!(" {} ", b)) {
            continue;
        }
        if !ua.contains(&format!(" {} ", b)) {
            continue;
        }
        cn += 1;
        if !ok_quiet("cmd", &["activity", "compact", "some", &n, "0"]) {
            let _ = ok_quiet("am", &["compact", "some", &n, "0"]);
        }
        sleep_ms(400);
    }
}

pub fn ram_purge(which: &str) -> String {
    let keep = format!(" {} ", ram_keep());
    let full = which == "full";
    if full {
        for pass in 1..=2 {
            let pk = out("pm", &["list", "packages", "-3"]);
            for l in pk.lines() {
                let p = l.trim_start_matches("package:").trim();
                if p.is_empty() || keep.contains(&format!(" {} ", p)) {
                    continue;
                }
                if pidof(p).is_empty() {
                    continue;
                }
                quiet("am", &["force-stop", p]);
            }
            if pass == 1 {
                quiet("am", &["kill-all"]);
                quiet("cmd", &["activity", "kill-all"]);
                sleep_ms(1000);
            }
        }
    }
    quiet("am", &["kill-all"]);
    quiet("cmd", &["activity", "kill-all"]);
    if full {
        quiet("pm", &["trim-caches", "999G"]);
        ram_compact();
    }
    if full {
        quiet("sync", &[]);
    }
    let _ = w("1", "/proc/sys/vm/drop_caches");
    String::new()
}

// ---------------------------------------------------------------------------
// Netboost
// ---------------------------------------------------------------------------
fn nb_path() -> String {
    dpath("netboost")
}

fn nb_wr(node: &str, val: &str, nbn: &mut i64) {
    if !writable(node) {
        return;
    }
    let nodes = format!("{}.nodes", nb_path());
    let pref = format!("{}|", node);
    if !has_line_with_prefix(&nodes, &pref) {
        let o = read(node);
        if o.is_empty() {
            return;
        }
        if !w(val, node) {
            return;
        }
        let cur = read(node);
        append_line(&nodes, &format!("{}|{}|{}", node, o, cur));
    } else {
        let _ = w(val, node);
    }
    *nbn += 1;
}

pub fn nb_on() -> String {
    mkdir(&dpath(""));
    let mut nbn = 0i64;
    let n = "/proc/sys/net";
    let c = format!("{}/core", n);
    let i = format!("{}/ipv4", n);
    let nodes: Vec<(String, String)> = vec![
        (format!("{}/rmem_max", c), "16777216".into()),
        (format!("{}/wmem_max", c), "16777216".into()),
        (format!("{}/rmem_default", c), "524288".into()),
        (format!("{}/wmem_default", c), "524288".into()),
        (format!("{}/optmem_max", c), "262144".into()),
        (format!("{}/tcp_rmem", i), "4096 262144 16777216".into()),
        (format!("{}/tcp_wmem", i), "4096 262144 16777216".into()),
        (format!("{}/netdev_max_backlog", c), "10000".into()),
        (format!("{}/somaxconn", c), "4096".into()),
        (format!("{}/tcp_max_syn_backlog", i), "4096".into()),
        (format!("{}/netdev_budget", c), "600".into()),
        (format!("{}/netdev_budget_usecs", c), "8000".into()),
    ];
    for (node, val) in nodes {
        nb_wr(&node, &val, &mut nbn);
    }
    let avail = read(&format!("{}/tcp_available_congestion_control", i));
    let avs = format!(" {} ", avail);
    if avs.contains(" bbr ") {
        nb_wr(&format!("{}/default_qdisc", c), "fq", &mut nbn);
        nb_wr(&format!("{}/tcp_congestion_control", i), "bbr", &mut nbn);
    } else if avs.contains(" westwood ") {
        nb_wr(&format!("{}/tcp_congestion_control", i), "westwood", &mut nbn);
    }
    let more: Vec<(String, String)> = vec![
        (format!("{}/tcp_sack", i), "1".into()),
        (format!("{}/tcp_dsack", i), "1".into()),
        (format!("{}/tcp_window_scaling", i), "1".into()),
        (format!("{}/tcp_early_retrans", i), "3".into()),
        (format!("{}/tcp_recovery", i), "1".into()),
        (format!("{}/tcp_fastopen", i), "3".into()),
        (format!("{}/tcp_slow_start_after_idle", i), "0".into()),
        (format!("{}/tcp_no_metrics_save", i), "1".into()),
        (format!("{}/tcp_mtu_probing", i), "1".into()),
        (format!("{}/tcp_tw_reuse", i), "1".into()),
        (format!("{}/tcp_fin_timeout", i), "15".into()),
        (format!("{}/tcp_autocorking", i), "0".into()),
        (format!("{}/tcp_notsent_lowat", i), "131072".into()),
        (format!("{}/tcp_thin_linear_timeouts", i), "1".into()),
        (format!("{}/tcp_retries2", i), "8".into()),
    ];
    for (node, val) in more {
        nb_wr(&node, &val, &mut nbn);
    }
    let mut ifs = vec!["/sys/class/net/wlan0".to_string()];
    ifs.extend(glob("/sys/class/net/ccmni*"));
    ifs.extend(glob("/sys/class/net/rmnet_data*"));
    ifs.sort();
    for d in ifs {
        let p = format!("{}/tx_queue_len", d);
        if writable(&p) {
            nb_wr(&p, "2000", &mut nbn);
        }
    }
    format!(
        "OK|boost jaringan aktif: {} parameter, TCP={}",
        nbn,
        read(&format!("{}/tcp_congestion_control", i))
    )
}

pub fn nb_off() -> String {
    let nodes = format!("{}.nodes", nb_path());
    if util::exists(&nodes) {
        for l in read(&nodes).lines() {
            let mut it = l.splitn(3, '|');
            let p = it.next().unwrap_or("");
            let v = it.next().unwrap_or("");
            let s = it.next().unwrap_or("");
            if p.is_empty() || v.is_empty() || !writable(p) {
                continue;
            }
            if s.is_empty() || read(p) == s {
                let _ = fs::write(p, format!("{}\n", v));
            }
        }
        rm(&nodes);
    }
    "OK|boost jaringan dimatikan".into()
}

// ---------------------------------------------------------------------------
// RAM Cleaner (ramc) dan aksi cepat qact
// ---------------------------------------------------------------------------
fn is_core_protected(p: &str) -> bool {
    if p.is_empty() {
        return false;
    }
    match p {
        "android" | "system" => return true,
        "com.comatoze" | "me.weishu.kernelsu" | "com.rifsxd.ksunext" | "com.topjohnwu.magisk" => return true,
        _ => {}
    }
    if let Some(rest) = p.strip_prefix("com.android.") {
        for k in [
            "systemui",
            "phone",
            "settings",
            "server.telecom",
            "bluetooth",
            "nfc",
            "shell",
            "permissioncontroller",
            "packageinstaller",
            "se",
            "ons",
        ] {
            if rest == k {
                return true;
            }
        }
        for pre in ["providers.", "inputmethod.", "networkstack", "wifi"] {
            if rest.starts_with(pre) {
                return true;
            }
        }
    }
    if let Some(rest) = p.strip_prefix("com.google.android.") {
        for k in ["gms", "gsf", "ims", "packageinstaller", "permissioncontroller"] {
            if rest == k {
                return true;
            }
        }
        if rest.starts_with("inputmethod.") {
            return true;
        }
    }
    for pre in ["com.qualcomm.", "com.qti.", "com.mediatek.", "com.mt.", "vendor.", "com.dergoogler.mmrl", "io.github.hyperion"] {
        if p.starts_with(pre) {
            return true;
        }
    }
    false
}

fn is_vendor_protected(p: &str) -> bool {
    for pre in [
        "com.oppo.",
        "com.vivo.",
        "com.miui.",
        "com.infinix.",
        "com.transsion.",
        "com.tecno.",
        "com.itel.",
        "com.realme.",
    ] {
        if p.starts_with(pre) {
            return true;
        }
    }
    false
}

fn proc_cmdline_name(pid: &str) -> String {
    let b = fs::read(format!("/proc/{}/cmdline", pid)).unwrap_or_default();
    let s: String = b.into_iter().filter(|&c| c != 0).map(|c| c as char).collect();
    s.split(':').next().unwrap_or("").to_string()
}

#[derive(Default, Clone, Copy)]
struct RamSnap {
    a: i64,
    f: i64,
    sf: i64,
    st: i64,
    p: i64,
}

fn ram_snap() -> RamSnap {
    let mut s = RamSnap::default();
    let mem = raw_file("/proc/meminfo");
    for l in mem.lines() {
        let mut it = l.split_whitespace();
        let k = it.next().unwrap_or("");
        let v = it.next().and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
        match k {
            "MemAvailable:" => s.a = v / 1024,
            "MemFree:" => s.f = v / 1024,
            "SwapFree:" => s.sf = v / 1024,
            "SwapTotal:" => s.st = v / 1024,
            _ => {}
        }
    }
    let o = cmd("ps", &["-A"]);
    s.p = o.stdout.iter().filter(|&&b| b == b'\n').count() as i64;
    s
}

fn proc_dirs() -> Vec<String> {
    let mut v = Vec::new();
    if let Ok(rd) = fs::read_dir("/proc") {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) {
                v.push(n);
            }
        }
    }
    v.sort_by_key(|x| x.parse::<i64>().unwrap_or(0));
    v
}

fn extract_after_space_slash(line: &str) -> String {
    let b = line.as_bytes();
    let mut best: Option<&str> = None;
    for i in 0..b.len() {
        if b[i] != b' ' {
            continue;
        }
        let st = i + 1;
        let mut e = st;
        while e < b.len() && (b[e].is_ascii_alphanumeric() || b[e] == b'_' || b[e] == b'.') {
            e += 1;
        }
        if e > st && e < b.len() && b[e] == b'/' {
            best = Some(&line[st..e]);
        }
    }
    best.unwrap_or("").to_string()
}

pub fn ramc() -> String {
    let mut outv: Vec<String> = Vec::new();
    let mut rd = "/data/adb/ramcleaner".to_string();
    mkdir(&rd);
    if !writable_dir(&rd) {
        rd = "/data/local/tmp/ramcleaner".into();
        mkdir(&rd);
    }
    let wl = format!("{}/whitelist.txt", rd);
    touch(&wl);
    let wl_lines: HashSet<String> = if fs::metadata(&wl).map(|m| m.is_file()).unwrap_or(false) {
        raw_file(&wl).lines().filter(|s| !s.is_empty()).map(|s| s.to_string()).collect()
    } else {
        HashSet::new()
    };
    let wl_readable = fs::metadata(&wl).is_ok();
    let b = ram_snap();
    outv.push("== RAM Cleaner ==".into());
    outv.push(format!(
        "Sebelum : tersedia {} MB | bebas {} MB | swap {} MB | proses {}",
        b.a,
        b.f,
        b.st - b.sf,
        b.p
    ));
    let ingame = util::exists(&dpath("ingame"));
    let launcher = launch_before_slash(&out(
        "cmd",
        &[
            "package",
            "resolve-activity",
            "--brief",
            "-a",
            "android.intent.action.MAIN",
            "-c",
            "android.intent.category.HOME",
        ],
    ));
    let ime = launch_before_slash(&out("settings", &["get", "secure", "default_input_method"]));
    let sms = launch_before_slash(&out("settings", &["get", "secure", "sms_default_application"]));
    let dialer = out("cmd", &["telecom", "get-default-dialer"])
        .lines()
        .next()
        .unwrap_or("")
        .split('/')
        .next()
        .unwrap_or("")
        .to_string();
    let mut topapp = String::new();
    for l in out("dumpsys", &["activity", "activities"]).lines() {
        if l.contains("topResumedActivity") || l.contains("mResumedActivity") {
            topapp = extract_after_space_slash(l);
            break;
        }
    }
    let gamep = raw_file(&dpath("ingame")).trim().to_string();
    let mut game_tokens: HashSet<String> = raw_file(&dpath("games.txt")).split_whitespace().map(|s| s.to_string()).collect();
    for t in game::game_fg().split_whitespace() {
        game_tokens.insert(t.to_string());
    }
    let pk: HashSet<String> = out("pm", &["list", "packages"])
        .lines()
        .map(|l| l.trim_start_matches("package:").trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let protected = |name: &str| -> bool {
        if name.is_empty() || name.starts_with('[') || name.contains('/') {
            return true;
        }
        if is_core_protected(name) {
            return true;
        }
        for x in [&launcher, &ime, &topapp, &dialer, &sms, &gamep] {
            if !x.is_empty() && x == name {
                return true;
            }
        }
        if game_tokens.contains(name) {
            return true;
        }
        wl_readable && wl_lines.contains(name)
    };
    let mut done_pkgs: HashSet<String> = HashSet::new();
    let mut m_killed = 0i64;
    let mut last_low: HashSet<String> = HashSet::new();
    for pass in 1..=3 {
        let _ = pass;
        let psname = out("ps", &["-A", "-o", "NAME"]);
        let mut names: BTreeSet<String> = BTreeSet::new();
        for l in psname.lines() {
            let n = l.split(':').next().unwrap_or("").trim();
            if !n.is_empty() {
                names.insert(n.to_string());
            }
        }
        let mut low: HashSet<String> = HashSet::new();
        for pidd in proc_dirs() {
            let a = read(&format!("/proc/{}/oom_score_adj", pidd));
            if a.is_empty() || !a.bytes().all(|c| c.is_ascii_digit() || c == b'-') {
                continue;
            }
            let ai = a.parse::<i64>().unwrap_or(0);
            if ai >= 400 {
                continue;
            }
            let n = proc_cmdline_name(&pidd);
            if !n.is_empty() {
                low.insert(n);
            }
        }
        let mut children: Vec<std::process::Child> = Vec::new();
        for name in &names {
            if !pk.contains(name) {
                continue;
            }
            if protected(name) {
                continue;
            }
            if low.contains(name) {
                continue;
            }
            if is_vendor_protected(name) {
                continue;
            }
            done_pkgs.insert(name.clone());
            if let Ok(ch) = Command::new("am")
                .args(["force-stop", name])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                children.push(ch);
            }
            if children.len() >= 8 {
                for mut c in children.drain(..) {
                    let _ = c.wait();
                }
            }
        }
        for mut c in children.drain(..) {
            let _ = c.wait();
        }
        if !ingame {
            quiet("am", &["kill-all"]);
        }
        for pidd in proc_dirs() {
            let adj = read(&format!("/proc/{}/oom_score_adj", pidd));
            if adj.is_empty() || !adj.bytes().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let ai = adj.parse::<i64>().unwrap_or(0);
            if ai < 400 {
                continue;
            }
            let name = proc_cmdline_name(&pidd);
            if !pk.contains(&name) {
                continue;
            }
            if protected(&name) {
                continue;
            }
            if is_vendor_protected(&name) && ai < 800 {
                continue;
            }
            if let Ok(pidi) = pidd.parse::<i32>() {
                if unsafe { libc_kill(pidi, 9) } == 0 {
                    m_killed += 1;
                }
            }
        }
        last_low = low;
        sleep_ms(1000);
    }
    let n_done = done_pkgs.len();
    outv.push(format!(
        "Dibunuh : {} paket di-force-stop, {} proses lagi dibunuh langsung (3 putaran)",
        n_done, m_killed
    ));
    quiet("pm", &["trim-caches", "999G"]);
    let mut r = 0i64;
    for pidd in proc_dirs() {
        let reclaim = format!("/proc/{}/reclaim", pidd);
        if !writable(&reclaim) {
            continue;
        }
        let name = proc_cmdline_name(&pidd);
        if !pk.contains(&name) {
            continue;
        }
        if protected(&name) {
            continue;
        }
        if last_low.contains(&name) {
            continue;
        }
        if fs::write(&reclaim, "all\n").is_ok() {
            r += 1;
        }
    }
    if r > 0 {
        outv.push(format!("Reclaim : {} proses dipadatkan ke zram", r));
    }
    quiet("sync", &[]);
    if ingame {
        let _ = fs::write("/proc/sys/vm/drop_caches", "1\n");
        outv.push("Kernel  : sedang di game -> compaction & reset ZRAM dilewati".into());
    } else {
        let _ = fs::write("/proc/sys/vm/drop_caches", "3\n");
        let _ = fs::write("/proc/sys/vm/compact_memory", "1\n");
        let swaps = raw_file("/proc/swaps");
        if swaps.lines().any(|l| l.contains("zram")) {
            let cur = ram_snap();
            let need = (cur.st - cur.sf) * 13 / 10 + 300;
            if cur.a >= need {
                for l in swaps.lines() {
                    if !l.contains("zram") {
                        continue;
                    }
                    let dev = l.split_whitespace().next().unwrap_or("");
                    if !dev.is_empty() && ok_quiet("swapoff", &[dev]) {
                        let _ = ok_quiet("swapon", &[dev]);
                    }
                }
                outv.push("ZRAM    : dikosongkan (swapoff+swapon)".into());
            } else {
                outv.push(format!(
                    "ZRAM    : dilewati, RAM tersedia {} MB < {} MB",
                    cur.a, need
                ));
            }
        }
    }
    sleep_ms(2000);
    let a2 = ram_snap();
    outv.push(format!(
        "Sesudah : tersedia {} MB | bebas {} MB | swap {} MB | proses {}",
        a2.a,
        a2.f,
        a2.st - a2.sf,
        a2.p
    ));
    outv.push(format!(
        "Hasil   : tersedia {} MB, bebas {} MB, proses {}",
        a2.a - b.a,
        a2.f - b.f,
        b.p - a2.p
    ));
    outv.push(format!("Whitelist: {}", wl));
    outv.join("\n")
}

fn writable_dir(p: &str) -> bool {
    if !fs::metadata(p).map(|m| m.is_dir()).unwrap_or(false) {
        return false;
    }
    let test = format!("{}/.wtest.{}", p, std::process::id());
    match fs::OpenOptions::new().write(true).create(true).truncate(true).open(&test) {
        Ok(_) => {
            let _ = fs::remove_file(&test);
            true
        }
        Err(_) => false,
    }
}

extern "C" {
    #[link_name = "kill"]
    fn libc_kill(pid: i32, sig: i32) -> i32;
}

pub fn qact(arg: &str) -> String {
    match arg {
        "clean" => {
            let b = crate::sys::meminfo_kb("MemAvailable");
            let _ = ramc();
            sleep_ms(2000);
            let a = crate::sys::meminfo_kb("MemAvailable");
            let mut f = (a - b) / 1024;
            if f < 0 {
                f = 0;
            }
            format!("OK|RAM dibersihkan (+{} MB)", f)
        }
        "trim" => {
            quiet("pm", &["trim-caches", "999G"]);
            quiet("sync", &[]);
            let _ = w("1", "/proc/sys/vm/drop_caches");
            bg(&["__bgdexopt"]);
            "OK|cache dipangkas".into()
        }
        "killbg" => {
            let _ = ramc();
            "OK|aplikasi latar dihentikan".into()
        }
        _ => "ERR|aksi tidak dikenal".into(),
    }
}


fn m_exists(p: &str) -> bool {
    util::exists(p)
}

fn m_is_file(p: &str) -> bool {
    fs::metadata(p).map(|m| m.is_file()).unwrap_or(false)
}

fn m_is_dir(p: &str) -> bool {
    fs::metadata(p).map(|m| m.is_dir()).unwrap_or(false)
}

fn m_sorted_names(dir: &str) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            v.push(e.file_name().to_string_lossy().into_owned());
        }
    }
    v.sort();
    v
}

fn m_dir_entries(dir: &str) -> Vec<(String, String)> {
    // (name, full path) sorted by name
    let mut v: Vec<(String, String)> = Vec::new();
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            v.push((n, e.path().to_string_lossy().into_owned()));
        }
    }
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}

fn m_mtime(p: &str) -> i64 {
    fs::metadata(p).map(|m| m.mtime()).unwrap_or(0)
}

fn m_raw_lines(raw: &str) -> Vec<String> {
    if raw.is_empty() {
        return Vec::new();
    }
    let body = raw.strip_suffix('\n').unwrap_or(raw);
    body.split('\n').map(|s| s.to_string()).collect()
}

fn m_mem_available_kb() -> i64 {
    crate::sys::meminfo_kb("MemAvailable")
}

fn m_uptime_int() -> i64 {
    let s = raw_file("/proc/uptime");
    let first = s.split_whitespace().next().unwrap_or("");
    let t = first.split('.').next().unwrap_or("");
    t.parse::<i64>().unwrap_or(0)
}

fn m_kill_file_pid(path: &str) {
    if let Ok(s) = fs::read_to_string(path) {
        let pid = s.trim().parse::<i64>().unwrap_or(0);
        if pid > 1 {
            crate::util::term_pid(pid);
        }
    }
}

fn m_grep_c_dot(path: &str) -> String {
    match fs::read(path) {
        Ok(b) => {
            if fs::metadata(path).map(|m| m.is_dir()).unwrap_or(false) {
                return String::new();
            }
            let s = String::from_utf8_lossy(&b);
            let n = s.lines().filter(|l| !l.is_empty()).count();
            n.to_string()
        }
        Err(_) => String::new(),
    }
}

fn batlvl() -> String {
    let o = out("dumpsys", &["battery"]);
    for l in o.lines() {
        let t = l.trim_start();
        if let Some(rest) = t.strip_prefix("level:") {
            let d: String = rest.trim().chars().take_while(|c| c.is_ascii_digit()).collect();
            if !d.is_empty() {
                return d;
            }
        }
    }
    let v = read(&format!("{}/capacity", BAT));
    if v.is_empty() {
        "0".into()
    } else {
        v
    }
}

// ---------------------------------------------------------------------------
// Perekam layar
// ---------------------------------------------------------------------------
fn rec_dir() -> String {
    dpath("rec")
}

fn rec_valid_chars(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_')
}

fn rec_id_ok(a: &str, b: &str) -> bool {
    let c = format!("{}{}", a, b);
    !c.is_empty() && c.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_')
}

fn rec_vrm(file: &str) {
    if !m_is_file(file) {
        return;
    }
    let raw = raw_file(file);
    for l in m_raw_lines(&raw) {
        let vp = l.trim();
        if fnmatch("/sdcard/Movies/Comatoze/*.mp4", vp) {
            let _ = fs::remove_file(vp);
        }
    }
    let _ = fs::remove_file(file);
}

fn rec_newest_meta(dirs: &[String]) -> Option<String> {
    let mut best: Option<(i64, String)> = None;
    for p in dirs {
        let mt = m_mtime(p);
        match &best {
            Some((bm, _)) if *bm >= mt => {}
            _ => best = Some((mt, p.clone())),
        }
    }
    best.map(|(_, s)| s)
}

fn fs_meta_files(dir: &str) -> Vec<String> {
    let mut v = Vec::new();
    for (n, p) in m_dir_entries(dir) {
        if n.ends_with(".meta") {
            v.push(p);
        }
    }
    v
}

fn fs_vid_files(dir: &str) -> Vec<String> {
    let mut v = Vec::new();
    for (n, p) in m_dir_entries(dir) {
        if n.ends_with(".vid") {
            v.push(p);
        }
    }
    v
}

fn awk_num(s: &str) -> f64 {
    let t = s.trim_start();
    let b = t.as_bytes();
    let mut i = 0;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    let mut digits = false;
    while i < b.len() && b[i].is_ascii_digit() {
        digits = true;
        i += 1;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            digits = true;
            i += 1;
        }
    }
    if !digits {
        return 0.0;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let save = i;
        let mut j = i + 1;
        if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
            j += 1;
        }
        let ds = j;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if j > ds {
            i = j;
        } else {
            i = save;
        }
    }
    t[..i].parse::<f64>().unwrap_or(0.0)
}

fn rec_csv(csv: &str) -> String {
    let raw = raw_file(csv);
    if raw.is_empty() {
        return String::new();
    }
    let rows_s = m_raw_lines(&raw);
    let n = rows_s.len();
    let mut a: Vec<f64> = Vec::with_capacity(n);
    let mut f: Vec<f64> = Vec::with_capacity(n);
    let mut t: Vec<f64> = Vec::with_capacity(n);
    let mut h: Vec<f64> = Vec::with_capacity(n);
    for r in &rows_s {
        let parts: Vec<&str> = r.split(',').collect();
        let g = |i: usize| parts.get(i).copied().unwrap_or("");
        a.push(awk_num(g(0)));
        f.push(awk_num(g(1)));
        t.push(awk_num(g(2)));
        h.push(awk_num(g(3)));
    }
    let mut o = String::new();
    const M: usize = 300;
    if n <= M {
        for i in 0..n {
            o.push_str(&format!(
                "{},{},{},{};",
                a[i] as i64, f[i] as i64, t[i] as i64, h[i] as i64
            ));
        }
    } else {
        let b = (n / M) as i64;
        for k in 0..M {
            let mut lo = (k as i64 * b) + 1;
            let mut hi = ((k as i64 + 1) * b) as i64;
            if hi < lo {
                hi = lo;
            }
            if lo < 1 {
                lo = 1;
            }
            if hi < 1 {
                hi = 1;
            }
            let mut c = 0i64;
            let mut sf = 0.0f64;
            let mut st = 0.0f64;
            let mut i = lo;
            while i <= hi {
                let idx = (i - 1) as usize;
                if idx < n {
                    c += 1;
                    sf += f[idx];
                    st += t[idx];
                } else {
                    c += 1;
                }
                i += 1;
            }
            if c == 0 {
                c = 1;
            }
            let al = if (lo - 1) as usize >= 0 && ((lo - 1) as usize) < n {
                a[(lo - 1) as usize]
            } else {
                0.0
            };
            let hl = if ((lo - 1) as usize) < n {
                h[(lo - 1) as usize]
            } else {
                0.0
            };
            o.push_str(&format!(
                "{},{},{},{};",
                al as i64,
                (sf / c as f64) as i64,
                (st / c as f64) as i64,
                hl as i64
            ));
        }
    }
    o
}

fn rec_vid_first(path: &str) -> String {
    match fs::read(path) {
        Ok(b) => {
            let s = String::from_utf8_lossy(&b);
            let first = s.split('\n').next().unwrap_or("");
            first.trim_end_matches('\r').to_string()
        }
        Err(_) => String::new(),
    }
}

fn rec_vid_lines(path: &str) -> String {
    match fs::read(path) {
        Ok(b) => {
            let n = b.iter().filter(|&&c| c == b'\n').count();
            n.to_string()
        }
        Err(_) => String::new(),
    }
}

fn rec_get(pkg: &str, id: &str) -> String {
    let base = format!("{}/{}/{}", rec_dir(), pkg, id);
    let meta = format!("{}.meta", base);
    if !m_exists(&meta) {
        return "ERR|rekaman tidak ada".into();
    }
    let meta_s = read(&meta);
    let mut chip = getprop("ro.soc.model");
    if chip.is_empty() {
        chip = getprop("ro.hardware.chipname");
    }
    if chip.is_empty() {
        chip = getprop("ro.board.platform");
    }
    let dev = format!(
        "{}~{}~{}~{}",
        getprop("ro.product.model"),
        chip,
        getprop("ro.build.version.release"),
        out("uname", &["-r"])
    );
    let csv = rec_csv(&format!("{}.csv", base));
    let vid = format!("{}.vid", base);
    let first = rec_vid_first(&vid);
    let lines = rec_vid_lines(&vid);
    format!("RG|{}|{}|{}|{}~{}", meta_s, dev, csv, first, lines)
}

pub fn rec(args: &[String]) -> String {
    let g = |i: usize| args.get(i).map(String::as_str).unwrap_or("");
    match g(0) {
        "stop" => {
            if m_exists(&dpath("rec_on")) {
                let _ = write_raw(&dpath("rec_stop"), "");
            }
            "OK|rekaman dihentikan".into()
        }
        "apps" => {
            let mut o = String::new();
            for (name, path) in m_dir_entries(&rec_dir()) {
                if !m_is_dir(&path) {
                    continue;
                }
                let metas = fs_meta_files(&path);
                let c = metas.len();
                if c == 0 {
                    continue;
                }
                let l = rec_newest_meta(&metas).unwrap_or_default();
                let bn = base_name(&l);
                let id = bn.strip_suffix(".meta").unwrap_or(&bn);
                o.push_str(&format!("{}~{}~{};", name, c, id));
            }
            if o.ends_with(';') {
                o.pop();
            }
            format!("RA|{}", o)
        }
        "list" => {
            let pkg = g(1);
            if !rec_valid_chars(pkg) {
                return "ERR|paket tidak valid".into();
            }
            let dir = format!("{}/{}", rec_dir(), pkg);
            let mut metas = fs_meta_files(&dir);
            metas.sort_by(|a, b| m_mtime(b).cmp(&m_mtime(a)));
            let mut o = String::new();
            for m in metas {
                let content = read(&m);
                let vid = format!(
                    "{}.vid",
                    m.strip_suffix(".meta").unwrap_or(&m)
                );
                let v = if m_is_file(&vid) { "~1" } else { "" };
                o.push_str(&format!("{}{};", content, v));
            }
            if o.ends_with(';') {
                o.pop();
            }
            format!("RL|{}", o)
        }
        "get" => {
            let (pkg, id) = (g(1), g(2));
            if !rec_id_ok(pkg, id) {
                return "ERR|id tidak valid".into();
            }
            let meta = format!("{}/{}/{}.meta", rec_dir(), pkg, id);
            if !m_exists(&meta) {
                return "ERR|rekaman tidak ada".into();
            }
            rec_get(pkg, id)
        }
        "del" => {
            let (pkg, id) = (g(1), g(2));
            if !rec_id_ok(pkg, id) {
                return "ERR|id tidak valid".into();
            }
            let base = format!("{}/{}/{}", rec_dir(), pkg, id);
            rec_vrm(&format!("{}.vid", base));
            let _ = fs::remove_file(format!("{}.meta", base));
            let _ = fs::remove_file(format!("{}.csv", base));
            "OK|rekaman dihapus".into()
        }
        "play" => {
            let (pkg, id) = (g(1), g(2));
            if !rec_id_ok(pkg, id) {
                return "ERR|id tidak valid".into();
            }
            let nth_s = g(3);
            let nth: usize = if nth_s.is_empty() {
                1
            } else {
                nth_s.trim().parse::<i64>().unwrap_or(0).max(1) as usize
            };
            let vid = format!("{}/{}/{}.vid", rec_dir(), pkg, id);
            let raw = raw_file(&vid);
            let vf = if raw.is_empty() {
                String::new()
            } else {
                m_raw_lines(&raw)
                    .get(nth.saturating_sub(1))
                    .cloned()
                    .unwrap_or_default()
            };
            if vf.is_empty() || !m_is_file(&vf) {
                return "ERR|video tidak ada".into();
            }
            let ok = ok_quiet(
                "am",
                &[
                    "start",
                    "-a",
                    "android.intent.action.VIEW",
                    "-d",
                    &format!("file://{}", vf),
                    "-t",
                    "video/mp4",
                    "-f",
                    "0x10000000",
                ],
            );
            if ok {
                "OK|membuka video".into()
            } else {
                "ERR|tidak ada pemutar video".into()
            }
        }
        "vdel" => {
            let (pkg, id) = (g(1), g(2));
            if !rec_id_ok(pkg, id) {
                return "ERR|id tidak valid".into();
            }
            let base = format!("{}/{}/{}", rec_dir(), pkg, id);
            rec_vrm(&format!("{}.vid", base));
            "OK|video dihapus".into()
        }
        "scfg" => {
            let (s2, s3, s4) = (g(1), g(2), g(3));
            if !s2.is_empty() {
                let concat = format!("{}{}{}", s2, s3, s4);
                if !concat.bytes().all(|b| b.is_ascii_digit()) {
                    return "ERR|angka tidak valid".into();
                }
                if !matches!(s2, "480" | "720" | "1080") {
                    return "ERR|480, 720 atau 1080".into();
                }
                let f3 = s3.parse::<i64>().ok();
                if !matches!(f3, Some(30..=120)) {
                    return "ERR|fps 30-120".into();
                }
                let f4 = s4.parse::<i64>().ok();
                if !matches!(f4, Some(4..=36)) {
                    return "ERR|bitrate 4-36".into();
                }
                set_cfgs(&[
                    ("REC_RES", s2),
                    ("REC_FPS", s3),
                    ("REC_MBPS", s4),
                ]);
            }
            format!(
                "RC|{}|{}|{}",
                cfgv("REC_RES"),
                cfgv("REC_FPS"),
                cfgv("REC_MBPS")
            )
        }
        "delall" => {
            let pkg = g(1);
            if !rec_valid_chars(pkg) {
                return "ERR|paket tidak valid".into();
            }
            let dir = format!("{}/{}", rec_dir(), pkg);
            for vv in fs_vid_files(&dir) {
                if m_is_file(&vv) {
                    rec_vrm(&vv);
                }
            }
            let _ = fs::remove_dir_all(&dir);
            "OK|semua rekaman dihapus".into()
        }
        _ => "ERR|perintah rec tidak dikenal".into(),
    }
}

// ---------------------------------------------------------------------------
// Unreal Engine (config grafis)
// ---------------------------------------------------------------------------
const UEB: &str = "/data/media/0/Android/data";

fn ue_pkg_ok(p: &str) -> bool {
    !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_')
}

fn ue_cfgdir(pkg: &str) -> Option<String> {
    let base = format!("{}/{}", UEB, pkg);
    if !m_is_dir(&base) {
        return None;
    }
    let out1 = crate::util::run(
        "find",
        &[&base, "-maxdepth", "8", "-type", "d", "-path", "*Saved/Config/Android"],
    );
    if let Some(l) = out1.lines().next() {
        if !l.is_empty() {
            return Some(l.to_string());
        }
    }
    let out2 = crate::util::run("find", &[&base, "-maxdepth", "6", "-type", "d", "-name", "Saved"]);
    if let Some(l) = out2.lines().next() {
        if !l.is_empty() {
            return Some(format!("{}/Config/Android", l));
        }
    }
    let files = format!("{}/files", base);
    let out3 = crate::util::run(
        "find",
        &[
            &files,
            "-mindepth",
            "3",
            "-maxdepth",
            "3",
            "-type",
            "d",
            "(",
            "-path",
            "*/UnrealGame/*/*",
            "-o",
            "-path",
            "*/UE4Game/*/*",
            "-o",
            "-path",
            "*/UE5Game/*/*",
            ")",
        ],
    );
    if let Some(l) = out3.lines().next() {
        if !l.is_empty() {
            return Some(format!("{}/Saved/Config/Android", l));
        }
    }
    None
}

fn ue_apk(pkg: &str) -> bool {
    let o = out("pm", &["path", pkg]);
    for l in o.lines() {
        let l = l.trim();
        let path = l.strip_prefix("package:").unwrap_or(l);
        if path.is_empty() {
            continue;
        }
        if let Ok(mut f) = fs::File::open(path) {
            if let Ok(meta) = f.metadata() {
                let len = meta.len();
                let start = len.saturating_sub(3_000_000);
                if f.seek(SeekFrom::Start(start)).is_ok() {
                    let mut buf = Vec::new();
                    if f.read_to_end(&mut buf).is_ok() {
                        for needle in [&b"libUE4.so"[..], &b"libUnreal.so"[..], &b"libUE5.so"[..]] {
                            if buf.windows(needle.len()).any(|w| w == needle) {
                                return true;
                            }
                        }
                    }
                }
            }
        }
    }
    false
}

fn ue_is(pkg: &str) -> bool {
    if ue_apk(pkg) {
        return true;
    }
    let base = format!("{}/{}", UEB, pkg);
    if !m_is_dir(&base) {
        return false;
    }
    let o = crate::util::run(
        "find",
        &[
            &base,
            "-maxdepth",
            "8",
            "(",
            "-path",
            "*Saved/Config*",
            "-o",
            "-name",
            "*.pak",
            "-o",
            "-name",
            "UnrealGame",
            "-o",
            "-name",
            "UE4Game",
            "-o",
            "-name",
            "UE5Game",
            ")",
        ],
    );
    o.lines().next().map(|l| !l.is_empty()).unwrap_or(false)
}

fn ue_list() -> String {
    let conf = CfgSnap::load();
    let mut o = String::new();
    let gs = read(&dpath("games.txt"));
    for p in gs.split_whitespace() {
        let k = if ue_is(p) { "ue" } else { "no" };
        o.push_str(&format!("{}~{}~{};", p, k, conf.get(&format!("UE_{}", p))));
    }
    if o.ends_with(';') {
        o.pop();
    }
    format!("UE|{}", o)
}

fn ue_strip_block(raw: &str) -> String {
    let mut out = String::new();
    let mut inb = false;
    for piece in raw.split_inclusive('\n') {
        let (line, nl) = if let Some(s) = piece.strip_suffix('\n') {
            (s, "\n")
        } else {
            (piece, "")
        };
        if !inb && line.starts_with("; COMATOZE-UE BEGIN") {
            inb = true;
            continue;
        }
        if inb {
            if line.starts_with("; COMATOZE-UE END") {
                inb = false;
            }
            continue;
        }
        out.push_str(line);
        out.push_str(nl);
    }
    out
}

fn ue_block(level: &str) -> String {
    let (n, sp): (i32, i32) = match level {
        "0" => (0, 60),
        "1" => (1, 75),
        "2" => (2, 90),
        _ => (3, 100),
    };
    let lv: i32 = level.parse().unwrap_or(0);
    let mut b = String::new();
    b.push_str("\n; COMATOZE-UE BEGIN\n[SystemSettings]\n");
    for g in [
        "ViewDistance",
        "AntiAliasing",
        "Shadow",
        "PostProcess",
        "Texture",
        "Effects",
        "Foliage",
        "Shading",
    ] {
        b.push_str(&format!("sg.{}Quality={}\n", g, n));
    }
    b.push_str(&format!("r.ScreenPercentage={}\n", sp));
    if lv <= 2 {
        b.push_str("r.MotionBlurQuality=0\n");
        b.push_str("r.DepthOfFieldQuality=0\n");
        b.push_str("r.BloomQuality=0\n");
        b.push_str("r.RefractionQuality=0\n");
    }
    if lv >= 3 {
        b.push_str("r.MotionBlurQuality=4\n");
        b.push_str("r.DepthOfFieldQuality=4\n");
    }
    if lv == 4 {
        b.push_str("r.MaxAnisotropy=16\n");
        b.push_str("r.ViewDistanceScale=1.5\n");
    }
    if lv == 0 {
        b.push_str("r.ViewDistanceScale=0.6\n");
        b.push_str("r.Shadow.MaxResolution=512\n");
    }
    b.push_str("r.OneFrameThreadLag=1\n");
    b.push_str("r.RHICmdBypass=0\n");
    b.push_str("r.Streaming.UseFixedPoolSize=0\n");
    if lv <= 2 {
        for l in [
            "r.SSR.Quality=0",
            "r.LightShaftQuality=0",
            "r.AmbientOcclusionLevels=0",
            "r.Mobile.AmbientOcclusion=0",
            "r.TranslucencyVolumeBlur=0",
            "r.ParticleLODBias=1",
            "r.SkeletalMeshLODBias=1",
            "grass.DensityScale=0.6",
            "foliage.DensityScale=0.6",
            "r.Shadow.RadiusThreshold=0.06",
        ] {
            b.push_str(l);
            b.push('\n');
        }
    }
    if lv <= 1 {
        for l in [
            "r.DetailMode=0",
            "r.Shadow.CSM.MaxCascades=1",
            "r.EmitterSpawnRateScale=0.5",
            "r.MaxAnisotropy=2",
        ] {
            b.push_str(l);
            b.push('\n');
        }
    }
    if lv == 2 {
        for l in ["r.DetailMode=1", "r.Shadow.CSM.MaxCascades=2", "r.MaxAnisotropy=4"] {
            b.push_str(l);
            b.push('\n');
        }
    }
    if lv == 3 {
        for l in ["r.DetailMode=2", "r.MaxAnisotropy=8", "r.Streaming.MipBias=0"] {
            b.push_str(l);
            b.push('\n');
        }
    }
    if lv == 4 {
        for l in [
            "r.DetailMode=2",
            "r.Streaming.MipBias=0",
            "r.SSR.Quality=3",
            "r.AmbientOcclusionLevels=2",
        ] {
            b.push_str(l);
            b.push('\n');
        }
    }
    b.push_str("; COMATOZE-UE END\n");
    b
}

fn ue_apply(pkg: &str, level: &str) -> String {
    if !ue_pkg_ok(pkg) {
        return "ERR|paket tidak valid".into();
    }
    if !matches!(level, "0" | "1" | "2" | "3" | "4") {
        return "ERR|level 0-4".into();
    }
    let Some(cd) = ue_cfgdir(pkg) else {
        return "ERR|data game belum ada (buka game sekali dulu) atau bukan Unreal Engine".into();
    };
    mkdir(&cd);
    let f = format!("{}/Engine.ini", cd);
    let bak = format!("{}.comatoze.bak", f);
    let newf = format!("{}.comatoze.new", f);
    let parent = dir_name(&cd);
    let own = fs::metadata(&parent).ok().map(|m| (m.uid(), m.gid()));
    if !m_exists(&bak) && !m_exists(&newf) {
        if m_is_file(&f) {
            if let Ok(data) = fs::read(&f) {
                let _ = fs::write(&bak, data);
                if let Ok(md) = fs::metadata(&f) {
                    let _ = fs::set_permissions(&bak, fs::Permissions::from_mode(md.permissions().mode() & 0o7777));
                }
            }
        } else {
            let _ = fs::write(&newf, b"");
        }
    }
    if m_is_file(&f) {
        let _ = fs::set_permissions(&f, fs::Permissions::from_mode(0o644));
        let raw = raw_file(&f);
        let stripped = ue_strip_block(&raw);
        let _ = fs::write(&f, stripped);
    }
    let blk = ue_block(level);
    let mut cur = raw_file(&f);
    cur.push_str(&blk);
    let _ = fs::write(&f, cur);
    if let Some((uid, gid)) = own {
        let _ = std::os::unix::fs::chown(&cd, Some(uid), Some(gid));
        let _ = std::os::unix::fs::chown(&f, Some(uid), Some(gid));
    }
    let _ = fs::set_permissions(&f, fs::Permissions::from_mode(0o444));
    quiet("restorecon", &[&f]);
    set_cfg(&format!("UE_{}", pkg), level);
    quiet("am", &["force-stop", pkg]);
    format!("OK|grafis UE level {} diterapkan - buka ulang game", level)
}

fn ue_off(pkg: &str) -> String {
    if !ue_pkg_ok(pkg) {
        return "ERR|paket tidak valid".into();
    }
    let Some(cd) = ue_cfgdir(pkg) else {
        set_cfg(&format!("UE_{}", pkg), "");
        return "OK|dikembalikan".into();
    };
    let f = format!("{}/Engine.ini", cd);
    let bak = format!("{}.comatoze.bak", f);
    let newf = format!("{}.comatoze.new", f);
    if m_is_file(&f) {
        let _ = fs::set_permissions(&f, fs::Permissions::from_mode(0o644));
    }
    if m_is_file(&bak) {
        if let Ok(data) = fs::read(&bak) {
            let _ = fs::write(&f, data);
        }
        let _ = fs::remove_file(&bak);
    } else if m_is_file(&newf) {
        let _ = fs::remove_file(&f);
        let _ = fs::remove_file(&newf);
    } else if m_is_file(&f) {
        let raw = raw_file(&f);
        let _ = fs::write(&f, ue_strip_block(&raw));
    }
    set_cfg(&format!("UE_{}", pkg), "");
    quiet("am", &["force-stop", pkg]);
    "OK|grafis UE dikembalikan".into()
}

pub fn ue_compile(pkg: &str) {
    if !ue_pkg_ok(pkg) {
        return;
    }
    quiet("cmd", &["package", "compile", "-m", "speed", "-f", pkg]);
    let _ = write_force(&format!("{}/uec.{}", dir(), pkg), &now_epoch().to_string());
}

pub fn ue(args: &[String]) -> String {
    let g = |i: usize| args.get(i).map(String::as_str).unwrap_or("");
    match g(0) {
        "list" => ue_list(),
        "set" => ue_apply(g(1), g(2)),
        "off" => ue_off(g(1)),
        "compile" => {
            let pkg = g(1);
            if !ue_pkg_ok(pkg) {
                "ERR|paket tidak valid".into()
            } else {
                bgx(&["ue_compile", pkg]);
                "OK|rekompilasi berjalan di latar (beberapa menit)".into()
            }
        }
        _ => "ERR|perintah ue tidak dikenal".into(),
    }
}

// ---------------------------------------------------------------------------
// Idle RAM
// ---------------------------------------------------------------------------
fn idleram_pid() -> String {
    dpath("idleram.pid")
}

fn idleram_fast_pid() -> String {
    dpath("idleram_fast.pid")
}

pub fn idleram_fast() {
    let idf = idleram_fast_pid();
    let _ = write_force(&idf, &std::process::id().to_string());
    let mut lastp: i64 = 0;
    loop {
        if cfgv("IDLE_RAM") != "on" {
            break;
        }
        if m_exists(&dpath("ingame")) {
            sleep_ms(4000);
            continue;
        }
        let mut gr = false;
        let gs = read(&dpath("games.txt"));
        for g in gs.split_whitespace() {
            if !pidof(g).is_empty() {
                gr = true;
                break;
            }
        }
        if gr {
            sleep_ms(5000);
            continue;
        }
        let up = m_uptime_int();
        if up - lastp < 300 {
            sleep_ms(5000);
            continue;
        }
        let mut m: i64 = match cfgv("IDLE_MIN").parse::<i64>() {
            Ok(v) if cfgv("IDLE_MIN").bytes().all(|b| b.is_ascii_digit()) && !cfgv("IDLE_MIN").is_empty() => v,
            _ => 2048,
        };
        let t = crate::sys::meminfo_kb("MemTotal");
        let mut thr = t * 20 / 100 / 1024;
        if thr < m {
            thr = m;
        }
        let fa = m_mem_available_kb() / 1024;
        if fa < thr {
            let _ = ram_purge("light");
            let fb0 = m_mem_available_kb() / 1024;
            if fb0 < thr / 2 {
                let _ = ram_purge("full");
            }
            let fb = m_mem_available_kb() / 1024;
            lastp = m_uptime_int();
            let line = format!(
                "{} [fast] {}MB < {}MB -> {}MB",
                hms(),
                fa,
                thr,
                fb
            );
            let _ = write_force(&dpath("idleram.last"), &line);
        }
        let _ = &mut m;
        sleep_ms(4000);
    }
    let _ = fs::remove_file(&idf);
}

pub fn idleram_run() {
    let pidf = idleram_pid();
    let _ = write_force(&pidf, &std::process::id().to_string());
    loop {
        let is = cfgv("IDLE_INT");
        let mut i: i64 = if !is.is_empty() && is.bytes().all(|b| b.is_ascii_digit()) {
            is.parse::<i64>().unwrap_or(5)
        } else {
            5
        };
        if i < 1 {
            i = 1;
        }
        if i > 120 {
            i = 120;
        }
        sleep_ms((i * 60 * 1000) as u64);
        if cfgv("IDLE_RAM") != "on" {
            break;
        }
        if m_exists(&dpath("ingame")) {
            continue;
        }
        let ms = cfgv("IDLE_MIN");
        let m: i64 = if !ms.is_empty() && ms.bytes().all(|b| b.is_ascii_digit()) {
            ms.parse::<i64>().unwrap_or(2048)
        } else {
            2048
        };
        let fa = m_mem_available_kb() / 1024;
        if fa < m {
            let _ = ram_purge("light");
            let mut fb = m_mem_available_kb() / 1024;
            let mut tg = "light";
            if fb < m {
                let _ = ram_purge("full");
                fb = m_mem_available_kb() / 1024;
                tg = "penuh";
            }
            let line = format!(
                "{} bebas {}MB < {}MB -> {} -> {}MB",
                hms(),
                fa,
                m,
                tg,
                fb
            );
            let _ = write_force(&dpath("idleram.last"), &line);
        }
    }
    let _ = fs::remove_file(&pidf);
}

pub fn idleram_status() -> String {
    let run = if pid_alive_file(&idleram_pid()) { "run" } else { "stop" };
    format!(
        "IDLERAM|{}|{}|{}|{}|{}",
        cfgv("IDLE_RAM"),
        cfgv("IDLE_MIN"),
        cfgv("IDLE_INT"),
        run,
        read(&dpath("idleram.last"))
    )
}

pub fn idleram(args: &[String]) -> String {
    let g = |i: usize| args.get(i).map(String::as_str).unwrap_or("");
    match g(0) {
        "on" => {
            set_cfg("IDLE_RAM", "on");
            if !pid_alive_file(&idleram_pid()) {
                bg(&["idleram_run"]);
            }
            if !pid_alive_file(&idleram_fast_pid()) {
                bg(&["idleram_fast"]);
            }
            "OK|Idle RAM aktif (normal + fast)".into()
        }
        "off" => {
            set_cfg("IDLE_RAM", "off");
            if m_exists(&idleram_pid()) {
                m_kill_file_pid(&idleram_pid());
            }
            if m_exists(&idleram_fast_pid()) {
                m_kill_file_pid(&idleram_fast_pid());
            }
            let _ = fs::remove_file(idleram_pid());
            let _ = fs::remove_file(idleram_fast_pid());
            "OK|Idle RAM mati".into()
        }
        "set" => {
            match g(1) {
                "min" => {
                    let v = g(2);
                    if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) {
                        return "ERR|angka tidak valid".into();
                    }
                    let n = v.parse::<i64>().unwrap_or(0);
                    if !(128..=8192).contains(&n) {
                        return "ERR|128-8192 MB".into();
                    }
                    set_cfg("IDLE_MIN", v);
                }
                "int" => {
                    let v = g(2);
                    if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) {
                        return "ERR|angka tidak valid".into();
                    }
                    let n = v.parse::<i64>().unwrap_or(0);
                    if !(1..=120).contains(&n) {
                        return "ERR|1-120 menit".into();
                    }
                    set_cfg("IDLE_INT", v);
                }
                _ => return "ERR|kunci tidak dikenal".into(),
            }
            "OK|tersimpan".into()
        }
        _ => idleram_status(),
    }
}

// ---------------------------------------------------------------------------
// status ringkas (panel)
// ---------------------------------------------------------------------------
fn x_read_opt(path: &str) -> Option<Vec<u8>> {
    fs::read(path).ok()
}

fn x_ls_names(dir: &str) -> Vec<String> {
    m_sorted_names(dir)
}

fn x_ls_space(dir: &str) -> String {
    let mut s = String::new();
    for n in x_ls_names(dir) {
        s.push_str(&n);
        s.push(' ');
    }
    s
}

fn x_ls_comma(dir: &str) -> String {
    let mut s = String::new();
    for n in x_ls_names(dir) {
        s.push_str(&n);
        s.push(',');
    }
    s
}

fn x_ls_any_space(path: &str) -> String {
    if m_is_dir(path) {
        return x_ls_space(path);
    }
    if util::exists(path) {
        let mut s = path.to_string();
        s.push(' ');
        return s;
    }
    String::new()
}

fn x_ls_multi_wc(paths: &[&str]) -> usize {
    let dirs: Vec<&str> = paths.iter().copied().filter(|p| m_is_dir(p)).collect();
    if dirs.is_empty() {
        return 0;
    }
    if dirs.len() == 1 {
        return x_ls_names(dirs[0]).len();
    }
    let mut ds = dirs;
    ds.sort();
    let mut total = 0usize;
    for (i, d) in ds.iter().enumerate() {
        total += 1 + x_ls_names(d).len();
        if i + 1 < ds.len() {
            total += 1;
        }
    }
    total
}

fn x_readable(path: &str) -> bool {
    fs::File::open(path).is_ok()
}

fn x_out_combined_raw(prog: &str, args: &[&str]) -> String {
    let o = cmd(prog, args);
    let mut s = String::from_utf8_lossy(&o.stdout).into_owned();
    s.push_str(&String::from_utf8_lossy(&o.stderr));
    s
}

fn x_tail_lines_raw(path: &str, n: usize) -> String {
    let raw = raw_file(path);
    if raw.is_empty() || n == 0 {
        return String::new();
    }
    let segs: Vec<&str> = raw.split_inclusive('\n').collect();
    let start = if segs.len() > n { segs.len() - n } else { 0 };
    let mut s = String::new();
    for seg in &segs[start..] {
        s.push_str(seg);
    }
    s
}

fn x_head_lines_raw(path: &str, n: usize) -> String {
    let raw = raw_file(path);
    if raw.is_empty() || n == 0 {
        return String::new();
    }
    let mut s = String::new();
    for seg in raw.split_inclusive('\n').take(n) {
        s.push_str(seg);
    }
    s
}

fn x_last_line_raw(path: &str) -> String {
    let raw = raw_file(path);
    if raw.is_empty() {
        return String::new();
    }
    let s = raw.strip_suffix('\n').unwrap_or(&raw);
    s.rsplit('\n').next().unwrap_or("").replace('|', "")
}

fn x_grep_c_plus_zero(path: &str) -> String {
    match fs::read(path) {
        Ok(b) => {
            if !fs::metadata(path).map(|m| m.is_file()).unwrap_or(false) {
                return "0".into();
            }
            let s = String::from_utf8_lossy(&b);
            let n = s.lines().filter(|l| !l.is_empty()).count();
            if n == 0 {
                "0\n0".into()
            } else {
                n.to_string()
            }
        }
        Err(_) => "0".into(),
    }
}

fn x_chgm_field(line: &str) -> String {
    let field = line.split('|').next().unwrap_or("");
    // sed 's#.*/\([^/]*/[^/]*\)$#\1#'
    let parts: Vec<&str> = field.split('/').collect();
    if parts.len() >= 3 {
        let n = parts.len();
        format!("{}/{}", parts[n - 2], parts[n - 1])
    } else {
        field.to_string()
    }
}

fn x_chgm_pipe(path: &str) -> String {
    let raw = raw_file(path);
    let mut s = String::new();
    for line in raw.lines() {
        s.push_str(&x_chgm_field(line));
        s.push(',');
    }
    s
}

fn x_pipe_read(path: &str) -> String {
    match fs::read(path) {
        Ok(b) => {
            let s = String::from_utf8_lossy(&b);
            s.trim_end_matches('\n').to_string()
        }
        Err(_) => String::new(),
    }
}

fn x_fp_res() -> String {
    match fs::read(dpath("fp.res")) {
        Ok(b) => String::from_utf8_lossy(&b).trim_end_matches('\n').to_string(),
        Err(_) => "0|0|0|0".into(),
    }
}

fn x_macro_line() -> String {
    let md = dpath("macro");
    let mut files: Vec<(String, String)> = Vec::new();
    if let Ok(rd) = fs::read_dir(&md) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n.starts_with('.') || !n.ends_with(".inf") {
                continue;
            }
            files.push((n, e.path().to_string_lossy().into_owned()));
        }
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let mut parts: Vec<String> = Vec::new();
    for (name, path) in files {
        if !m_is_file(&path) {
            continue;
        }
        let raw = raw_file(&path);
        let first = raw.split('\n').next().unwrap_or("");
        let line = first.trim_matches(|c| c == ' ' || c == '\t');
        if !line.contains('|') {
            continue;
        }
        let (before, after) = line.split_once('|').unwrap();
        let stem = &name[..name.len() - 4];
        parts.push(format!("{}:{}:{}", stem, before, after));
    }
    parts.join(",")
}

pub fn pstatus() -> String {
    let mut l: Vec<String> = Vec::new();
    l.push(format!("MODE|{}", cfgv("MODE")));
    l.push(format!("RHZ|{}", cfgv("RHZ")));
    for f in [
        "framepace",
        "fpsrec",
        "dnd",
        "fpsgooff",
        "nothermal",
        "headsup",
        "netboost",
        "wifilatency",
    ] {
        l.push(format!("FEAT|{}|{}", f, features::fstate(f)));
    }
    let mut rec_res = String::new();
    let mut rec_fps = String::new();
    let mut rec_mbps = String::new();
    let mut col_sat = String::new();
    let mut col_r = String::new();
    let mut col_g = String::new();
    let mut col_b = String::new();
    let mut col_con = String::new();
    let mut col_bri = String::new();
    let mut col_wrm = String::new();
    if let Ok(b) = fs::read(dpath("config")) {
        let raw = String::from_utf8_lossy(&b);
        for line in raw.split('\n') {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            match k {
                "REC_RES" => rec_res = v.to_string(),
                "REC_FPS" => rec_fps = v.to_string(),
                "REC_MBPS" => rec_mbps = v.to_string(),
                "COL_SAT" => col_sat = v.to_string(),
                "COL_R" => col_r = v.to_string(),
                "COL_G" => col_g = v.to_string(),
                "COL_B" => col_b = v.to_string(),
                "COL_CON" => col_con = v.to_string(),
                "COL_BRI" => col_bri = v.to_string(),
                "COL_WRM" => col_wrm = v.to_string(),
                _ => {}
            }
        }
    }
    let def = |v: &str, d: &str| -> String {
        if v.is_empty() {
            d.to_string()
        } else {
            v.to_string()
        }
    };
    l.push(format!(
        "REC|{}|{}|{}",
        def(&rec_res, "720"),
        def(&rec_fps, "60"),
        def(&rec_mbps, "12")
    ));
    l.push(format!(
        "COLOR|{}|{}|{}|{}|{}|{}|{}",
        def(&col_sat, "100"),
        def(&col_r, "100"),
        def(&col_g, "100"),
        def(&col_b, "100"),
        def(&col_con, "100"),
        def(&col_bri, "100"),
        def(&col_wrm, "0")
    ));
    l.push(format!("MACROS|{}", x_macro_line()));
    l.join("\n")
}

// ---------------------------------------------------------------------------
// gpufreqv2
// ---------------------------------------------------------------------------
fn x_opp_index(line: &str) -> Option<i64> {
    let b = line.as_bytes();
    let mut i = 0usize;
    while i < b.len() {
        if b[i] == b'[' {
            let mut j = i + 1;
            while j < b.len() && b[j] == b' ' {
                j += 1;
            }
            let ds = j;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            if j > ds && j < b.len() && b[j] == b']' {
                if let Ok(v) = line[ds..j].parse::<i64>() {
                    return Some(v);
                }
            }
        }
        i += 1;
    }
    None
}

fn x_opp_freq(line: &str) -> Option<i64> {
    let b = line.as_bytes();
    let mut i = 0usize;
    while i + 4 <= b.len() {
        if &b[i..i + 4] == b"freq" {
            let mut j = i + 4;
            while j < b.len() && b[j].is_ascii_lowercase() {
                j += 1;
            }
            let cs = j;
            while j < b.len() && matches!(b[j], b' ' | b':' | b'=') {
                j += 1;
            }
            if j > cs {
                let ds = j;
                while j < b.len() && b[j].is_ascii_digit() {
                    j += 1;
                }
                if j > ds {
                    if let Ok(v) = line[ds..j].parse::<i64>() {
                        return Some(v);
                    }
                }
            }
        }
        i += 1;
    }
    None
}

fn x_parse_opp_file(path: &str) -> Vec<String> {
    let raw = match fs::read(path) {
        Ok(b) => String::from_utf8_lossy(&b).into_owned(),
        Err(_) => return Vec::new(),
    };
    let mut v: Vec<String> = Vec::new();
    for line in raw.lines() {
        let Some(idx) = x_opp_index(line) else {
            continue;
        };
        let Some(mut f) = x_opp_freq(line) else {
            continue;
        };
        if f < 10_000_000 {
            f *= 1000;
        }
        v.push(format!("{}:{}", idx, f));
    }
    v
}

pub fn gpuv2_opps() -> Option<String> {
    for gf in [
        "/proc/gpufreqv2/gpu_working_opp_table",
        "/proc/gpufreqv2/gpu_signed_opp_table",
    ] {
        if !x_readable(gf) {
            continue;
        }
        let v = x_parse_opp_file(gf);
        if !v.is_empty() {
            return Some(v.join(","));
        }
    }
    None
}

pub fn gpuv2_fix(val: &str) {
    let p = "/proc/gpufreqv2/fix_target_opp_index";
    if m_is_file(p) {
        let _ = write_force(p, val);
    }
    mark_custom("gpu_fix", &format!("gpuv2_fix {}", val));
}

fn x_cpu_policy_entry_names() -> Vec<String> {
    let mut v: Vec<String> = m_sorted_names(CPU)
        .into_iter()
        .filter(|n| n.starts_with("policy"))
        .collect();
    v.sort();
    v
}

pub fn cpugpu_lines() -> String {
    let mut out: Vec<String> = Vec::new();
    for p in mode::policies() {
        let name = mode::policy_name(&p);
        let imin = read(&format!("{}/cpuinfo_min_freq", p));
        let imax = read(&format!("{}/cpuinfo_max_freq", p));
        let mut fr = read(&format!("{}/scaling_available_frequencies", p));
        if fr.is_empty() {
            fr = format!("{} {}", imin, imax);
        }
        out.push(format!(
            "CPU|{}|{}|{}|{}|{}|{}|{}|{}",
            name,
            read(&format!("{}/scaling_governor", p)),
            read(&format!("{}/scaling_min_freq", p)),
            read(&format!("{}/scaling_max_freq", p)),
            read(&format!("{}/scaling_cur_freq", p)),
            read(&format!("{}/scaling_available_governors", p)),
            fr,
            read(&format!("{}/related_cpus", p))
        ));
    }
    let gpu = mode::gpu_dir();
    let gp_opp_path = format!("{}/gpufreq_opp_freq", mode::GP);
    let gp_opp_exists = m_is_file(&gp_opp_path);
    if gpu.is_none() && gp_opp_exists {
        let mut s = String::from("GPUP|");
        for f in mode::gp_freqs() {
            s.push_str(&f.to_string());
            s.push(' ');
        }
        out.push(s);
    }
    if let Some(g) = &gpu {
        let gmn = read(&format!("{}/min_freq", g));
        let gmx = read(&format!("{}/max_freq", g));
        let mut gc = read(&format!("{}/cur_freq", g));
        if x_readable("/sys/class/kgsl/kgsl-3d0/gpuclk") {
            let k = read("/sys/class/kgsl/kgsl-3d0/gpuclk");
            if is_num(&k) && k != "0" {
                gc = k;
            }
        }
        let gi = mode::GpuInfo {
            dir: Some(g.clone()),
            gpufreq_opp: gp_opp_exists,
        };
        let (glv, gls) = mode::gpu_live(&gi);
        let glv_s = glv.map(|v| v.to_string()).unwrap_or_default();
        if is_num(&glv_s) && gls != "devfreq" {
            gc = glv_s;
        } else if is_num(&gc) && is_num(&gmn) && is_num(&gmx) {
            if let (Ok(mut c), Ok(mn), Ok(mx)) = (
                gc.parse::<i64>(),
                gmn.parse::<i64>(),
                gmx.parse::<i64>(),
            ) {
                if c < mn {
                    gc = gmn.clone();
                }
                if let Ok(c2) = gc.parse::<i64>() {
                    c = c2;
                }
                if c > mx {
                    gc = gmx.clone();
                }
            }
        }
        out.push(format!(
            "GPU|{}|{}|{}|{}|{}|{}|{}|",
            g,
            read(&format!("{}/governor", g)),
            gmn,
            gmx,
            gc,
            read(&format!("{}/available_governors", g)),
            read(&format!("{}/available_frequencies", g))
        ));
    }
    if gpu.is_none() && !gp_opp_exists {
        if let Some(opps) = gpuv2_opps() {
            let gi = mode::GpuInfo {
                dir: None,
                gpufreq_opp: false,
            };
            let live = mode::gpu_live(&gi).0.map(|v| v.to_string()).unwrap_or_default();
            out.push(format!(
                "GPUV2|{}|{}|{}",
                live,
                read("/proc/gpufreqv2/fix_target_opp_index"),
                opps
            ));
        }
    }
    out.push(format!(
        "DIAG|{}|{}|{}|{}",
        x_cpu_policy_entry_names().len(),
        gpu.as_deref().unwrap_or("-"),
        x_ls_multi_wc(&["/proc/gpufreqv2", "/proc/gpufreq"]),
        x_ls_comma("/sys/class/devfreq")
    ));
    out.join("\n")
}

// ---------------------------------------------------------------------------
// status penuh
// ---------------------------------------------------------------------------
pub fn status() -> String {
    set_status_cache(true);
    let mut l: Vec<String> = Vec::new();
    l.push(format!("MODE|{}", cfgv("MODE")));
    let bat_chgn = if charging::chg_ready() {
        m_grep_c_dot(&dpath("chgn"))
    } else {
        String::new()
    };
    l.push(format!(
        "BAT|{}|{}|{}|{}|{}|{}|{}",
        batlvl(),
        read(&format!("{}/status", BAT)),
        read(&format!("{}/current_now", BAT)),
        read(&format!("{}/temp", BAT)),
        read(&format!("{}/voltage_now", BAT)),
        bat_chgn,
        cfgv("CUT")
    ));
    l.push(format!(
        "CHGM|{}|{}|{}|{}",
        x_chgm_pipe(&dpath("chgm")),
        read(&dpath("chgheld")),
        read(&dpath("chgfail")),
        read(&dpath("chgq")).replace('|', ":")
    ));
    l.push(format!(
        "PROF|{}",
        if m_is_file(&dpath("prof_on")) { "on" } else { "off" }
    ));
    l.push(format!(
        "FP|{}|{}|{}|{}",
        features::fstate("framepace"),
        if m_is_file(&dpath("fp_on")) { "1" } else { "0" },
        x_fp_res(),
        game::fp_support()
    ));
    l.push(format!("UIRST|{}", cfgv("UI_RST")));
    l.push(features::f2fs_status());
    let mt = crate::sys::meminfo_kb("MemTotal");
    let ma = crate::sys::meminfo_kb("MemAvailable");
    let pct = if mt > 0 { (100 * (mt - ma)) / mt } else { 0 };
    l.push(format!("RAM|{}|{}|{}", pct, mt / 1024, ma / 1024));
    l.push(idleram_status());
    l.push(format!("RATES|{}", display::rates()));
    l.push(format!("GPCFG|{}|{}", cfgv("GP_MODE"), cfgv("GP_HZ")));
    l.push(format!(
        "GFX|{}|{}|{}",
        cfgv("GFX_SCALE"),
        cfgv("GFX_DRV"),
        cfgv("GFX_ANGLE")
    ));
    l.push(format!(
        "COLOR|{}|{}|{}|{}|{}|{}|{}",
        cfgv("COL_SAT"),
        cfgv("COL_R"),
        cfgv("COL_G"),
        cfgv("COL_B"),
        cfgv("COL_CON"),
        cfgv("COL_BRI"),
        cfgv("COL_WRM")
    ));
    l.push(tex_status());
    let angle_s = {
        let raw = raw_file(&dpath("angle_apps"));
        let mut s = raw.replace('\n', ";");
        if s.ends_with(';') {
            s.pop();
        }
        s
    };
    l.push(format!(
        "ANGLE|x|{}|{}",
        if angle_ok() { "yes" } else { "no" },
        angle_s
    ));
    l.push(format!(
        "DNS|{}|{}|{}|{}",
        cfgv("DNS"),
        cfgv("DNS_H"),
        sget("global", "private_dns_mode"),
        sget("global", "private_dns_specifier")
    ));

    // game config snapshot (satu kali baca config)
    let mut vmap: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    if let Ok(b) = fs::read(dpath("config")) {
        let raw = String::from_utf8_lossy(&b);
        for line in raw.split('\n') {
            if let Some((k, v)) = line.split_once('=') {
                let val = v.split('=').next().unwrap_or("");
                vmap.insert(k.to_string(), val.to_string());
            }
        }
    }
    let gl = raw_file(&dpath("games.txt")).replace('\n', " ");
    let keys19 = [
        "GPT", "GPF", "GPC", "GPE", "GPD", "GPR", "GPN", "GPO", "GPK", "GPL", "GPB", "GPP",
        "GPQ", "GPW", "GPJ", "GPS", "GPY", "GPV", "GMA",
    ];
    let mut gfxa = String::new();
    let mut gprof = String::new();
    let mut gpx_all = String::new();
    for p in gl.split_whitespace() {
        let gv = |k: &str| -> String { vmap.get(k).cloned().unwrap_or_default() };
        let x = gv(&format!("GFXS_{}", p));
        if !x.is_empty() {
            if !gfxa.is_empty() {
                gfxa.push(',');
            }
            gfxa.push_str(&format!("{}:{}", p, x));
        }
        let m = gv(&format!("GPM_{}", p));
        let h = gv(&format!("GPH_{}", p));
        if !m.is_empty() || !h.is_empty() {
            if !gprof.is_empty() {
                gprof.push(',');
            }
            gprof.push_str(&format!("{}~{}~{}", p, m, h));
        }
        let mut s = String::new();
        let mut any = false;
        for (j, k) in keys19.iter().enumerate() {
            if j > 0 {
                s.push('~');
            }
            let y = gv(&format!("{}_{}", k, p));
            if !y.is_empty() {
                any = true;
            }
            s.push_str(&y);
        }
        if any {
            if !gpx_all.is_empty() {
                gpx_all.push(',');
            }
            gpx_all.push_str(&format!("{}:{}", p, s));
        }
    }
    l.push(format!("BSV|{}", mode::bs_get()));
    l.push(format!("GFXA|{}", gfxa));
    l.push(format!("GPROF|{}", gprof));
    l.push(format!("GPX|{}", gpx_all));

    let mut gpid_alive = "0";
    let gpidf = dpath("game.pid");
    if m_is_file(&gpidf) && pid_alive_file(&gpidf) {
        gpid_alive = "1";
    }
    let mut pg = String::new();
    let mut pt = String::new();
    let ing = dpath("ingame");
    if m_is_file(&ing) {
        pg = read_first(&ing);
        pt = fs::metadata(&ing)
            .map(|m| m.mtime().to_string())
            .unwrap_or_default();
    }
    l.push(format!("PLAY|{}|{}", pg, pt));
    l.push(format!(
        "GWD|{}|{}|{}|{}",
        gpid_alive,
        if m_is_file(&ing) { "1" } else { "0" },
        x_grep_c_plus_zero(&dpath("games.txt")),
        x_last_line_raw(&dpath("game.log"))
    ));
    l.push(format!(
        "GAMES|{}",
        raw_file(&dpath("games.txt")).replace('\n', " ")
    ));
    l.push(cl_permanent("chipz", chipz_line));
    l.push(format!(
        "SPOOFZ|{}",
        if m_is_file(&modp("zygisk/arm64-v8a.so")) {
            "yes"
        } else {
            "no"
        }
    ));
    let mut spa_entries: Vec<String> = Vec::new();
    let spa_raw = raw_file(&dpath("spoof_apps"));
    for line in spa_raw.lines() {
        let f: Vec<&str> = line.split('|').collect();
        if f.len() < 4 {
            continue;
        }
        let get = |i: usize| -> &str { f.get(i).copied().unwrap_or("") };
        let f5 = get(4);
        let f6 = get(5);
        let o = if f5.is_empty() { "1" } else { f5 };
        let fl = if f6.is_empty() { "0" } else { f6 };
        let arr = [
            get(0),
            get(1),
            get(2),
            get(3),
            o,
            fl,
            get(6),
            get(7),
            get(8),
            get(9),
        ];
        spa_entries.push(arr.join("~"));
    }
    l.push(format!("SPOOFAPPS|{}", spa_entries.join(";")));
    l.push(cl_permanent("dev", dev_line));
    l.push(cl_permanent("socn", socn_line));
    l.push(format!("API|{}", crate::api::status_line()));
    l.push(features::caps());
    l.push(features::zram_status());
    l.push(display::dram_status());
    l.push(display::ged_status());
    l.push(features::dexopt_status());
    let mut thrun: usize = 0;
    for a in thermal::thermal_svcs() {
        if getprop(&format!("init.svc.{}", a)) == "running" {
            thrun += 1;
        }
    }
    l.push(format!("THERMRUN|{}", thrun));
    l.push(dpi_info());
    l.push(cool_status());
    l.push(format!(
        "IOS|{}|{}",
        display::ios_cur(),
        display::ios_list().replace(' ', ",")
    ));
    l.push(format!("REND|{}", cfgv("RENDERER")));
    for f in features::FEATS.split_whitespace() {
        l.push(format!("FEAT|{}|{}", f, features::fstate(f)));
    }
    l.push(format!(
        "FPSGOSUP|{}",
        if display::fpsgo_supported() {
            "yes"
        } else {
            "no"
        }
    ));
    l.push(cpugpu_lines());
    set_status_cache(false);
    l.join("\n")
}

// ---------------------------------------------------------------------------
// boot
// ---------------------------------------------------------------------------
fn x_del(d: &str, names: &[&str]) {
    for n in names {
        rm(&format!("{}/{}", d, n));
    }
}

pub fn boot() {
    let _ = display::renderer(&["apply".to_string()]);
    x_del(&dir(), &["fl.ra", "fl.cpu", "fl.on"]);
    audio::aud_boot();
    x_del(&dir(), &["slp_w", "slp_b", "slp_d", "slp_l"]);
    rm(&dpath("ntf.pid"));
    bg(&["ntf_wd"]);
    x_del(&dir(), &["slp_on", "slp_auto", "slp.pid"]);
    if cfgv("SLP_AUTO") == "on" {
        bg(&["slp_wd"]);
    }
    let g = cfgv("GSCALE");
    if !g.is_empty() {
        if g != "100" {
            for p in raw_file(&dpath("games.txt")).split_whitespace() {
                quiet("cmd", &["game", "reset", p]);
            }
        }
        del_cfg_keys(&["GSCALE"]);
    }
    x_del(
        &dir(),
        &["adoze.pid", "f2fs.pid", "f2fs.run"],
    );
    rm_glob_dir("c.");
    rm_glob_dir("ths.");
    rm_glob_dir("touch.");
    x_del(&dir(), &["pxvals", "pxvals2", "exvals"]);
    if cfgv("THERMAL") == "off" {
        thermal::thermal(&["off".to_string()]);
    }
    bgx(&["thr_scan"]);
    if cfgv("F_doze") != "off" {
        features::doze_tune("on");
    }
    for f in [
        "datasaver",
        "lessdbg",
        "bkt",
        "smooth",
        "fpsgooff",
        "gmslimit",
        "aggrdoze",
        "f2fsgc",
    ] {
        let v = cfgv(&format!("F_{}", f));
        if !v.is_empty() {
            let o = features::feat(f, &v);
            if !o.is_empty() {
                println!("{}", o);
            }
        }
    }
    for pf in ["guard.pid", "rhz.pid", "cpuw.pid"] {
        let p = dpath(pf);
        if m_is_file(&p) {
            m_kill_file_pid(&p);
        }
    }
    x_del(
        &dir(),
        &[
            "pguard",
            "pcrit",
            "guard.pid",
            "guard_hot",
            "chgn",
            "chgd",
            "nonodes",
            "chgsave",
            "ingame",
            "prof_on",
            "gth_on",
            "fp_on",
            "fpvals",
            "fpprops",
            "fpsgo_ro",
            "eco_ppm",
            "fp.res",
            "cool.pid",
            "cool.end",
            "cool.cancel",
            "rhz.pid",
            "cpuw.pid",
        ],
    );
    charging::chg_sync();
    game::game_sync();
    game::gfx_apply_all();
    display::ios_boot();
    display::rend_boot();
    let glv = cfgv("GED_LV");
    if !glv.is_empty() {
        let _ = display::ged_set(&glv);
    }
    let dl = cfgv("DRAM_LOCK");
    if !dl.is_empty() {
        let _ = display::dram_lock(&dl);
    }
    if m_is_file(&dpath("zram.applying")) {
        rm(&dpath("zram.applying"));
        rm(&dpath("zram.pid"));
        set_cfg("ZRAM", "");
        write_force(
            &dpath("zram.state"),
            "error|boot|penerapan sebelumnya terputus - ZRAM kembali ke bawaan ROM",
        );
    } else {
        let z = cfgv("ZRAM");
        if !z.is_empty() {
            bgx(&["zram_run", z.as_str()]);
        }
    }
    angle_boot();
    color_boot();
    let dk = cfgv("DNS");
    if !dk.is_empty() {
        let _ = features::dns_set(&dk, &cfgv("DNS_H"));
    }
    bg_delay(20, &["appperm"]);
    crate::api::start_quiet();
    del_cfg_prefix(&["OV_", "REC_"]);
    x_del(&dir(), &["ovdiag.txt", "recstop"]);
    if cfgv("IDLE_RAM") == "on" {
        bg(&["idleram_run"]);
        bg(&["idleram_fast"]);
    }
    let fps_pid = dpath("fps.pid");
    if m_is_file(&fps_pid) {
        m_kill_file_pid(&fps_pid);
    }
    x_del(&dir(), &["fps.pid", "layers"]);
    if m_is_dir("/data/data/com.ultrapower.fps") {
        quiet("pm", &["uninstall", "com.ultrapower.fps"]);
    }
    del_cfg_keys(&["F_fpsoverlay"]);
    let m = cfgv("MODE");
    if m == "custom" {
        mode::batsaver("custom");
        let raw = raw_file(&dpath("custom"));
        for line in raw.lines() {
            if let Some((_, a)) = line.split_once('|') {
                if !a.is_empty() {
                    run_self_nosave(a);
                }
            }
        }
    } else {
        let mm = if m == "auto" { "balance".to_string() } else { m };
        mode::set_mode(&mm, "");
    }
}

// ---------------------------------------------------------------------------
// probe (diagnostik lengkap)
// ---------------------------------------------------------------------------
fn x_line(o: &mut String, s: &str) {
    o.push_str(s);
    o.push('\n');
}

fn x_find_display_modes(line: &str, out: &mut Vec<String>) {
    let b = line.as_bytes();
    let mut pos = 0usize;
    while pos < b.len() {
        let Some(rel) = line[pos..].find("width=") else {
            break;
        };
        let start = pos + rel;
        let mut j = start + 6;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if !line[j..].starts_with(", height=") {
            pos = start + 6;
            continue;
        }
        j += ", height=".len();
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if !line[j..].starts_with(", fps=") {
            pos = start + 6;
            continue;
        }
        j += ", fps=".len();
        while j < b.len() && (b[j].is_ascii_digit() || b[j] == b'.') {
            j += 1;
        }
        out.push(line[start..j].to_string());
        pos = j;
    }
}

fn x_head2_tr(raw: &str) -> String {
    let mut s = String::new();
    let mut nl = 0usize;
    for c in raw.chars() {
        if c == '\n' {
            if nl >= 2 {
                break;
            }
            nl += 1;
            s.push(' ');
        } else {
            if nl >= 2 {
                break;
            }
            s.push(c);
        }
    }
    s
}

fn x_extract_refresh(line: &str, out: &mut Vec<String>) {
    let lower = line.to_ascii_lowercase();
    let lb = lower.as_bytes();
    let mut pos = 0usize;
    while pos < lb.len() {
        let Some(rel) = lower[pos..].find("name=") else {
            break;
        };
        let start = pos + rel;
        let mut j = start + 5;
        while j < lb.len() && ((lb[j] >= b'a' && lb[j] <= b'z') || lb[j] == b'_') {
            j += 1;
        }
        let key = &lower[start + 5..j];
        if !key.contains("refresh") || !lower[j..].starts_with(", value=") {
            pos = start + 1;
            continue;
        }
        let vstart = j + ", value=".len();
        let mut v = vstart;
        while v < lb.len() && lb[v] != b',' {
            v += 1;
        }
        out.push(line[start..v].to_string());
        pos = if v > start { v } else { start + 1 };
    }
}

fn x_grep_init_thermal(line: &str) -> bool {
    let b = line.as_bytes();
    let mut i = 0usize;
    while i + 8 <= b.len() {
        if &b[i..i + 4] == b"init" && &b[i + 5..i + 8] == b"svc" {
            if b[i + 8..].windows(7).any(|w| w == b"thermal") {
                return true;
            }
        }
        i += 1;
    }
    false
}

fn x_contains_any_ci(s: &str, pats: &[&str]) -> bool {
    let lo = s.to_ascii_lowercase();
    pats.iter().any(|p| lo.contains(p))
}

pub fn probe() {
    let mut o = String::new();
    x_line(&mut o, "== DEVICE ==");
    for k in [
        "ro.product.brand",
        "ro.product.model",
        "ro.product.device",
        "ro.hardware",
        "ro.board.platform",
        "ro.soc.manufacturer",
        "ro.soc.model",
        "ro.build.version.release",
        "ro.build.version.sdk",
        "ro.build.fingerprint",
    ] {
        x_line(&mut o, &format!("{}={}", k, getprop(k)));
    }
    x_line(&mut o, &format!("kernel={}", out("uname", &["-r"])));
    x_line(&mut o, "== CPU ==");
    for p in mode::policies() {
        let name = mode::policy_name(&p);
        x_line(
            &mut o,
            &format!(
                "{} cpus={} gov={}",
                name,
                read(&format!("{}/related_cpus", p)),
                read(&format!("{}/scaling_governor", p))
            ),
        );
        x_line(
            &mut o,
            &format!(
                "  governors: {}",
                read(&format!("{}/scaling_available_governors", p))
            ),
        );
        x_line(
            &mut o,
            &format!(
                "  freqs: {}",
                read(&format!("{}/scaling_available_frequencies", p))
            ),
        );
    }
    x_line(&mut o, "== GPU ==");
    let gpu = mode::gpu_dir();
    let gpu_s = gpu.clone().unwrap_or_default();
    x_line(
        &mut o,
        &format!("type={} path={}", features::gpu_type(), gpu_s),
    );
    if let Some(g) = &gpu {
        x_line(
            &mut o,
            &format!(
                "governors: {}",
                read(&format!("{}/available_governors", g))
            ),
        );
        x_line(
            &mut o,
            &format!("freqs: {}", read(&format!("{}/available_frequencies", g))),
        );
    }
    x_line(
        &mut o,
        &format!("devfreq: {}", x_ls_space("/sys/class/devfreq")),
    );
    x_line(&mut o, &format!("kgsl: {}", x_ls_space("/sys/class/kgsl")));
    x_line(
        &mut o,
        &format!("proc gpufreq: {}", x_ls_space("/proc/gpufreq")),
    );
    let node = display::fpsgo_node();
    let node_label = if node.is_empty() {
        "tidak ada".to_string()
    } else {
        node.clone()
    };
    let node_val = if node.is_empty() {
        String::new()
    } else {
        read(&node)
    };
    let fpsgo_list = {
        let raw = x_out_combined_raw("ls", &["/sys/kernel/fpsgo"]);
        let rep = raw.replace('\n', " ");
        truncate_chars(&rep, 120)
    };
    x_line(
        &mut o,
        &format!(
            "fpsgo_enable node: {} = {} (dukung: {}) | isi /sys/kernel/fpsgo: {}",
            node_label,
            node_val,
            if display::fpsgo_supported() { "yes" } else { "no" },
            fpsgo_list
        ),
    );
    x_line(
        &mut o,
        &format!("proc gpufreqv2: {}", x_ls_space("/proc/gpufreqv2")),
    );
    x_line(&mut o, "== THERMAL ==");
    let zones = fs::read_dir("/sys/class/thermal")
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.file_name().to_string_lossy().starts_with("thermal_zone"))
                .count()
        })
        .unwrap_or(0);
    x_line(&mut o, &format!("zones: {}", zones));
    let props = out("getprop", &[]);
    for l in props.lines() {
        if x_grep_init_thermal(l) {
            x_line(&mut o, l);
        }
    }
    x_line(&mut o, "== DISPLAY ==");
    x_line(
        &mut o,
        &format!(
            "peak_refresh_rate={} min={}",
            sget("system", "peak_refresh_rate"),
            sget("system", "min_refresh_rate")
        ),
    );
    let ddisp = out("dumpsys", &["display"]);
    let mut dm: Vec<String> = Vec::new();
    for l in ddisp.lines() {
        x_find_display_modes(l, &mut dm);
    }
    dm.sort();
    dm.dedup();
    let dms = if dm.is_empty() {
        String::new()
    } else {
        format!("{};", dm.join(";"))
    };
    x_line(&mut o, &format!("display modes: {}", dms));
    let pref_raw = x_out_combined_raw("cmd", &["display", "get-user-preferred-display-mode"]);
    x_line(&mut o, &format!("user preferred: {}", x_head2_tr(&pref_raw)));
    let rk = raw_file(&dpath("romkeys")).replace('\n', ";");
    x_line(&mut o, &format!("romkeys (rlearn): {}", rk));
    let sfo = display::sf_order();
    let mut sfpart = String::new();
    for (i, l) in sfo.lines().enumerate() {
        let first = l.split_whitespace().next().unwrap_or("");
        sfpart.push_str(&format!("{}={} ", i, first));
    }
    x_line(
        &mut o,
        &format!(
            "hzforce: kunci_hz={} F_hzforce={} lebar_layar={} keys={} | id mode SurfaceFlinger -> Hz: {}",
            if display::hz_lock_on() { "on" } else { "off" },
            cfgv("F_hzforce"),
            read(&dpath("c.sfw")),
            read(&dpath("c.hzk")),
            sfpart
        ),
    );
    let content = out("content", &["query", "--uri", "content://settings/system"]);
    let mut rkeys: Vec<String> = Vec::new();
    for l in content.lines() {
        x_extract_refresh(l, &mut rkeys);
    }
    let rks = if rkeys.is_empty() {
        String::new()
    } else {
        format!("{};", rkeys.join(";"))
    };
    x_line(&mut o, &format!("refresh keys: {}", rks));
    x_line(&mut o, "== POWER SUPPLY ==");
    x_line(&mut o, &x_ls_space("/sys/class/power_supply"));
    x_line(&mut o, "== CHARGING ==");
    x_line(
        &mut o,
        &format!(
            "metode terpilih: {} [{}] | held={} | gagal-sejak={}",
            raw_file(&dpath("chgm")).replace('\n', " "),
            read(&dpath("chgq")),
            read(&dpath("chgheld")),
            read(&dpath("chgfail"))
        ),
    );
    x_line(&mut o, "log deteksi:");
    o.push_str(&raw_file(&dpath("chglog")));
    for name in x_ls_names("/sys/class/power_supply") {
        let d = format!("/sys/class/power_supply/{}", name);
        x_line(
            &mut o,
            &format!(
                "[{}] type={} status={} online={} current_now={}",
                name,
                read(&format!("{}/type", d)),
                read(&format!("{}/status", d)),
                read(&format!("{}/online", d)),
                read(&format!("{}/current_now", d))
            ),
        );
        x_line(&mut o, &format!("   atribut: {}", x_ls_space(&d)));
    }
    x_line(
        &mut o,
        &format!(
            "mtk_battery_cmd: {}",
            x_ls_space("/proc/mtk_battery_cmd")
        ),
    );
    x_line(
        &mut o,
        &format!(
            "ls /sys/devices/platform/charger: {}",
            x_ls_space("/sys/devices/platform/charger")
        ),
    );
    x_line(&mut o, "tran-auto-test:");
    for f in [
        "stop_chg",
        "chg_status",
        "chg_type",
        "fix_chg_type",
        "chg_speed",
        "game_mode",
        "ibat",
        "ibus",
        "ilmt",
        "mivr",
        "iterm",
        "vbus",
        "cv",
        "cc1_status",
        "cc2_status",
    ] {
        let p = format!("/sys/class/power_supply/tran-auto-test/{}", f);
        if util::exists(&p) {
            x_line(&mut o, &format!("  {}={}", f, read(&p)));
        }
    }
    x_line(&mut o, "mtk_battery_cmd values:");
    for f in ["en_power_path", "en_safety_timer", "set_cv", "current_cmd"] {
        let p = format!("/proc/mtk_battery_cmd/{}", f);
        if x_readable(&p) {
            x_line(&mut o, &format!("  {}={}", f, read(&p)));
        }
    }
    for d in [
        "mtk-mst-div-chg",
        "mtk-slv-div-chg",
        "mtk-master-charger",
        "mtk-slave-charger",
        "charger",
    ] {
        let b = format!("/sys/class/power_supply/{}", d);
        x_line(
            &mut o,
            &format!(
                "  [{}] input_current_limit={} constant_charge_current_max={} online={}",
                d,
                read(&format!("{}/input_current_limit", b)),
                read(&format!("{}/constant_charge_current_max", b)),
                read(&format!("{}/online", b))
            ),
        );
    }
    x_line(&mut o, "kandidat yang ada di perangkat:");
    let mut seen: HashSet<String> = HashSet::new();
    for line in charging::chg_cands() {
        if !seen.insert(line.clone()) {
            continue;
        }
        let mut it = line.split('|');
        let a = it.next().unwrap_or("");
        let b = it.next().unwrap_or("");
        if !a.is_empty() && util::exists(a) {
            x_line(&mut o, &format!("  {} = {} (stop={})", a, read(a), b));
        }
    }
    x_line(&mut o, "== TEKSTUR (ANGLE) ==");
    o.push_str(&tex_diag_str());
    x_line(&mut o, "== IO / MEM ==");
    for b in ["/sys/block/sda", "/sys/block/mmcblk0"] {
        let s = format!("{}/queue/scheduler", b);
        if m_is_file(&s) {
            x_line(&mut o, &format!("{}: {}", base_name(b), read(&s)));
        }
    }
    x_line(
        &mut o,
        &format!(
            "zram: {} swappiness={}",
            read("/sys/block/zram0/disksize"),
            read("/proc/sys/vm/swappiness")
        ),
    );
    x_line(&mut o, "== DIAGNOSA CRASH ==");
    x_line(
        &mut o,
        &format!(
            "modul=5 mode={} mode_efektif={} profil_game={} thermal_off={} penjaga_suhu={} PERF_GUARD={}",
            cfgv("MODE"),
            mode::curmode(),
            if m_is_file(&dpath("prof_on")) { "aktif" } else { "tidak" },
            cfgv("THERMAL"),
            if m_is_file(&dpath("pguard")) { "MEMBATASI" } else { "siaga" },
            cfgv("PERF_GUARD")
        ),
    );
    let mut fon = String::new();
    for f in features::FEATS.split_whitespace() {
        if features::fstate(f) == "on" {
            fon.push_str(f);
            fon.push(' ');
        }
    }
    x_line(&mut o, &format!("fitur_on: {}", fon));
    x_line(
        &mut o,
        &format!(
            "alasan_boot_terakhir: {} / {}",
            getprop("sys.boot.reason"),
            getprop("ro.boot.bootreason")
        ),
    );
    let mut pstore_done = false;
    for name in x_ls_names("/sys/fs/pstore") {
        if pstore_done {
            break;
        }
        if !name.starts_with("console-ramoops") {
            continue;
        }
        let path = format!("/sys/fs/pstore/{}", name);
        if !m_is_file(&path) {
            continue;
        }
        x_line(&mut o, "-- pstore (kernel sebelum reboot):");
        let raw = raw_file(&path);
        let mut hits: Vec<String> = Vec::new();
        for l in raw.lines() {
            if x_contains_any_ci(
                l,
                &["panic", "watchdog", "thermal", "oom", "serror", "oops", "reset"],
            ) {
                hits.push(truncate_chars(l, 180));
            }
        }
        let start = hits.len().saturating_sub(15);
        for l in &hits[start..] {
            x_line(&mut o, l);
        }
        pstore_done = true;
    }
    x_line(&mut o, "-- suhu zona termal sekarang:");
    let mut zcount = 0usize;
    for name in x_ls_names("/sys/class/thermal") {
        if zcount >= 30 {
            break;
        }
        if !name.starts_with("thermal_zone") {
            continue;
        }
        let b = format!("/sys/class/thermal/{}", name);
        x_line(
            &mut o,
            &format!(
                "  {}={}",
                read(&format!("{}/type", b)),
                read(&format!("{}/temp", b))
            ),
        );
        zcount += 1;
    }
    x_line(&mut o, "-- clock CPU (cur/min/max):");
    for name in x_cpu_policy_entry_names() {
        let b = format!("{}/{}", CPU, name);
        x_line(
            &mut o,
            &format!(
                "  {}: {} / {} / {} gov={}",
                name,
                read(&format!("{}/scaling_cur_freq", b)),
                read(&format!("{}/scaling_min_freq", b)),
                read(&format!("{}/scaling_max_freq", b)),
                read(&format!("{}/scaling_governor", b))
            ),
        );
    }
    let gi = mode::GpuInfo {
        dir: mode::gpu_dir(),
        gpufreq_opp: m_is_file(&format!("{}/gpufreq_opp_freq", mode::GP)),
    };
    let gls = match mode::gpu_live(&gi) {
        (Some(v), src) => format!("{}|{}", v, src),
        _ => String::new(),
    };
    x_line(
        &mut o,
        &format!(
            "-- GPU: {} mode_gpu_fix={}",
            gls,
            read("/proc/gpufreqv2/fix_target_opp_index")
        ),
    );
    let opp_idx = mode::gpu_opp_idx(&gi)
        .map(|v| v.to_string())
        .unwrap_or_default();
    let work = x_head_lines_raw("/proc/gpufreqv2/gpu_working_opp_table", 3).replace('\n', " ");
    x_line(
        &mut o,
        &format!(
            "-- GPU OPP: indeks_aman={} GPU_OC={} | tabel kerja (3 baris): {}",
            opp_idx,
            cfgv("GPU_OC"),
            work
        ),
    );
    x_line(&mut o, "-- game.log:");
    o.push_str(&x_tail_lines_raw(&dpath("game.log"), 20));
    x_line(&mut o, "-- suhu saat mode Performa (perf.log, terbaru di bawah):");
    o.push_str(&x_tail_lines_raw(&dpath("perf.log"), 40));
    x_line(&mut o, "-- sebab game/app berhenti (ApplicationExitInfo, per game):");
    let games_raw = raw_file(&dpath("games.txt"));
    let first6: String = games_raw
        .lines()
        .take(6)
        .collect::<Vec<_>>()
        .join("\n");
    for g in first6.split_whitespace() {
        x_line(&mut o, &format!("  [{}]", g));
        let dout = out("dumpsys", &["activity", "exit-info", g]);
        let mut hits: Vec<String> = Vec::new();
        for l in dout.lines() {
            let lo = l.to_ascii_lowercase();
            if lo.contains("reason=") || lo.contains("timestamp=") || lo.contains("description=") {
                hits.push(truncate_chars(l, 170));
            }
        }
        for l in hits.iter().take(9) {
            x_line(&mut o, l);
        }
    }
    x_line(&mut o, "-- logcat crash (terakhir):");
    let crash = out("logcat", &["-b", "crash", "-d", "-t", "40"]);
    for l in crash.lines() {
        x_line(&mut o, &truncate_chars(l, 200));
    }
    x_line(&mut o, "-- logcat events (proses mati/crash/ANR/lmk):");
    let ev = out("logcat", &["-b", "events", "-d"]);
    let mut evhits: Vec<&str> = Vec::new();
    for l in ev.lines() {
        let lo = l.to_ascii_lowercase();
        if ["am_crash", "am_anr", "am_proc_died", "am_kill", "watchdog"]
            .iter()
            .any(|p| lo.contains(p))
        {
            evhits.push(l);
        }
    }
    let esta = evhits.len().saturating_sub(20);
    for l in &evhits[esta..] {
        x_line(&mut o, &truncate_chars(l, 200));
    }
    x_line(&mut o, "-- dmesg (thermal/watchdog/oom/panic):");
    let dm2 = out("dmesg", &[]);
    let mut dhits: Vec<&str> = Vec::new();
    for l in dm2.lines() {
        if x_contains_any_ci(
            l,
            &[
                "thermal",
                "watchdog",
                "oom",
                "panic",
                "overheat",
                "shutdown",
                "lowmem",
            ],
        ) {
            dhits.push(l);
        }
    }
    let dsta = dhits.len().saturating_sub(25);
    for l in &dhits[dsta..] {
        x_line(&mut o, &truncate_chars(l, 200));
    }
    let outpath = dpath("probe.txt");
    let _ = write_raw(&outpath, &o);
    let _ = fs::copy(&outpath, "/sdcard/UltraPower-probe.txt");
    print!("{}", o);
}

