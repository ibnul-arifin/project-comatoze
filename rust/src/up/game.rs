//! Pemantau game, profil per game, frame pacing, thread pinning, dan grafis game.
use super::store::*;
use super::{charging, display, features, maint, mode, thermal, tuning};
use crate::util::{self, dpath};
use std::fs;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

fn pkg_valid(p: &str) -> bool {
    !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_')
}

fn sleep_secs(secs: u64) {
    std::thread::sleep(Duration::from_secs(secs));
}

fn proc_exists(pid: i64) -> bool {
    pid > 0 && util::exists(&format!("/proc/{}", pid))
}

fn parse_pid_opt(s: &str) -> Option<i64> {
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        t.parse::<i64>().ok()
    }
}

// ---------------------------------------------------------------------------
// Deteksi game di depan
// ---------------------------------------------------------------------------
pub fn top_tasks() -> Vec<i64> {
    for f in [
        "/dev/cpuctl/top-app/tasks",
        "/dev/cpuctl/top-app/cgroup.procs",
        "/sys/fs/cgroup/top-app/tasks",
        "/sys/fs/cgroup/top-app/cgroup.procs",
    ] {
        if let Ok(s) = fs::read_to_string(f) {
            return s.split_whitespace().filter_map(|x| x.parse().ok()).collect();
        }
    }
    Vec::new()
}

pub fn pid_top(pid: i64) -> bool {
    if top_tasks().contains(&pid) {
        return true;
    }
    let adj = match util::read_line(&format!("/proc/{}/oom_score_adj", pid)) {
        Some(a) => a,
        None => return false,
    };
    if adj == "0" {
        return true;
    }
    if let Ok(cs) = fs::read_to_string(format!("/proc/{}/cpuset", pid)) {
        let first = cs.lines().next().unwrap_or("");
        if first.contains("top-app") {
            return true;
        }
    }
    if let Ok(cg) = fs::read_to_string(format!("/proc/{}/cgroup", pid)) {
        for l in cg.lines() {
            if l.contains("top-app") {
                return true;
            }
        }
    }
    false
}

pub fn game_fgp() -> (String, i64) {
    match crate::game::gamefg_find() {
        Some((g, p)) => (g, p),
        None => (String::new(), 0),
    }
}

pub fn game_fg() -> String {
    game_fgp().0
}

pub fn fg_pkg() -> String {
    let d = out("dumpsys", &["window"]);
    let line = match d.lines().find(|l| l.contains("mCurrentFocus")) {
        Some(l) => l,
        None => return String::new(),
    };
    // sed 's/.* \([A-Za-z0-9_.]*\)\/.*/\1/': ambil token terakhir "<pkg>/..."
    let bytes = line.as_bytes();
    let mut best: Option<&str> = None;
    for (i, &c) in bytes.iter().enumerate() {
        if c != b' ' {
            continue;
        }
        let rest = &line[i + 1..];
        let end = rest.find('/');
        if let Some(e) = end {
            let tok = &rest[..e];
            if !tok.is_empty() && tok.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_') {
                best = Some(tok);
            }
        }
    }
    best.unwrap_or("").to_string()
}

// ---------------------------------------------------------------------------
// Log & diagnosa
// ---------------------------------------------------------------------------
fn tail_lines(s: &str, n: usize) -> Vec<String> {
    let v: Vec<&str> = s.lines().collect();
    v[v.len().saturating_sub(n)..].iter().map(|x| x.to_string()).collect()
}

fn grep_first_val(path: &str, prefix: &str) -> String {
    let s = read(path);
    for l in s.lines() {
        if let Some(v) = l.strip_prefix(prefix) {
            return v.to_string();
        }
    }
    String::new()
}

pub fn ver_check() {
    println!("skrip_berjalan=5 ({})", util::SELF_SH);
    for d in ["/data/adb/modules", "/data/adb/modules_update"] {
        let mp = format!("{}/ultrapower/module.prop", d);
        if !util::exists(&mp) {
            continue;
        }
        let ver = grep_first_val(&mp, "version=");
        // backend kini biner Rust: laporkan ada/tidaknya biner di folder itu
        let bin = if util::exists(&format!("{}/ultrapower/bin/ultrapowerd", d)) { "ada" } else { "TIDAK ADA" };
        let wp = format!("{}/ultrapower/webroot/index.html", d);
        let mut web = String::new();
        if let Ok(s) = fs::read_to_string(&wp) {
            if let Some(i) = s.find("const VER='") {
                let rest = &s[i + 10..];
                if let Some(j) = rest.find('\'') {
                    web = rest[..j].to_string();
                }
            }
        }
        println!("{}: module.prop={} biner={} webroot={}", d, ver, bin, web);
    }
    if util::exists("/data/adb/modules/ultrapower/disable") {
        println!("!! modul DINONAKTIFKAN (file disable ada)");
    }
    if util::exists("/data/adb/modules/ultrapower/remove") {
        println!("!! modul akan DIHAPUS saat reboot");
    }
    if util::exists("/data/adb/modules_update/ultrapower") {
        println!("!! ada pembaruan modul menunggu REBOOT (modules_update): file lama masih jalan sampai reboot");
    }
    let dp = out("dumpsys", &["package", "com.comatoze"]);
    if let Some(l) = dp.lines().find(|l| l.contains("versionName")) {
        println!("apk_com.comatoze={}", l.replace(' ', ""));
    } else {
        println!("apk_com.comatoze=");
    }
    if util::exists(&dpath("skip")) {
        println!("!! FILE SKIP ADA: tweak TIDAK diterapkan saat boot (mode aman). Penyebab: saklar 'Terapkan saat boot' mati atau pelindung bootloop aktif. Tekan 'Perbaiki & terapkan'.");
    }
    let boot_try = read(&dpath("boot_try"));
    let bg = read(&dpath("bootguard.log"));
    let last_bg = bg.lines().last().unwrap_or("");
    println!("boot_try={} bootguard={}", boot_try, last_bg);
    let alive = if pid_alive_file(&dpath("game.pid")) { "hidup" } else { "mati" };
    println!(
        "MODE={} efektif={} pemantau_game={}",
        cfgv("MODE"),
        mode::curmode(),
        alive
    );
    let pols = glob(&format!("{}/policy*", CPU));
    let p0 = pols.first().cloned().unwrap_or_default();
    let bn = base_name(&p0);
    println!(
        "cpu_{}: gov={} min={} max={} (cpuinfo_max={})",
        bn,
        read(&format!("{}/scaling_governor", p0)),
        read(&format!("{}/scaling_min_freq", p0)),
        read(&format!("{}/scaling_max_freq", p0)),
        read(&format!("{}/cpuinfo_max_freq", p0))
    );
    let mut n = 0;
    let mut o = String::new();
    for f in features::FEATS.split_whitespace() {
        if cfgv(&format!("F_{}", f)) == "on" {
            n += 1;
            o.push(' ');
            o.push_str(f);
        }
    }
    println!("fitur_on({}):{}", n, o);
}

pub fn fixboot() {
    let _ = fs::remove_file(dpath("skip"));
    let _ = write_raw(&dpath("boot_try"), "0\n");
    set_cfg("F_bootapply", "on");
    bg(&["boot"]);
    println!("OK|mode aman dibuang, tweak diterapkan");
}

fn first_cg_match(path: &str) -> String {
    let s = fs::read_to_string(path).unwrap_or_default();
    let pats = ["top-app", "foreground", "background"];
    let mut best: Option<(usize, usize)> = None; // (index, pat index)
    for (pi, p) in pats.iter().enumerate() {
        if let Some(i) = s.find(p) {
            if best.map(|(bi, _)| i < bi).unwrap_or(true) {
                best = Some((i, pi));
            }
        }
    }
    best.map(|(_, pi)| pats[pi].to_string()).unwrap_or_default()
}

pub fn gdiag() {
    let alive = if pid_alive_file(&dpath("game.pid")) { 1 } else { 0 };
    let ingame = if util::exists(&dpath("ingame")) { "ya" } else { "tidak" };
    let prof = if util::exists(&dpath("prof_on")) { "ya" } else { "tidak" };
    println!("pemantau_hidup={} ingame={} profil_aktif={}", alive, ingame, prof);
    println!(
        "F_gameprofile={} GP_MODE={} GP_HZ={} MODE={}",
        cfgv("F_gameprofile"),
        cfgv("GP_MODE"),
        cfgv("GP_HZ"),
        cfgv("MODE")
    );
    println!("game_di_layar={}", game_fg());
    let gs = read(&dpath("games.txt"));
    for g in gs.split_whitespace() {
        let pids = pidof(g);
        if pids.is_empty() {
            println!("{}: proses tidak ada", g);
            continue;
        }
        for pid in pids {
            let adj = read(&format!("/proc/{}/oom_score_adj", pid));
            let cg = first_cg_match(&format!("/proc/{}/cgroup", pid));
            println!("{}: pid={} adj={} cg={}", g, pid, adj, cg);
        }
    }
    println!("-- log:");
    for l in tail_lines(&read(&dpath("game.log")), 8) {
        println!("{}", l);
    }
    println!(
        "-- alasan boot terakhir: {} / {}",
        getprop("sys.boot.reason"),
        getprop("ro.boot.bootreason")
    );
    let mut ps = glob("/sys/fs/pstore/console-ramoops*");
    ps.sort();
    for f in ps {
        if !fs::metadata(&f).map(|m| m.is_file()).unwrap_or(false) {
            continue;
        }
        println!("-- pstore (kernel sebelum reboot):");
        let s = read(&f);
        let low: Vec<String> = s
            .lines()
            .filter(|l| {
                let ll = l.to_ascii_lowercase();
                ll.contains("panic")
                    || ll.contains("watchdog")
                    || ll.contains("thermal")
                    || ll.contains("oom")
                    || ll.contains("serror")
                    || ll.contains("oops")
                    || ll.contains("reset")
            })
            .map(|l| l.to_string())
            .collect();
        let tail: Vec<&String> = low.iter().rev().take(12).collect();
        for l in tail.into_iter().rev() {
            println!("{}", l.chars().take(170).collect::<String>());
        }
        break;
    }
    println!("-- suhu saat mode Performa (~3 dtk sekali, terbaru di bawah):");
    for l in tail_lines(&read(&dpath("perf.log")), 20) {
        println!("{}", l);
    }
}

// ---------------------------------------------------------------------------
// Daftar game
// ---------------------------------------------------------------------------
const CATALOG: &str = "com.tencent.ig
com.pubg.imobile
com.pubg.krmobile
com.vng.pubgmobile
com.rekoo.pubgm
com.tencent.tmgp.pubgmhd
com.tencent.iglite
com.activision.callofduty.shooter
com.activision.callofduty.warzone
com.garena.game.codm
com.tencent.tmgp.cod
com.dts.freefireth
com.dts.freefiremax
com.mobile.legends
com.miHoYo.GenshinImpact
com.miHoYo.Yuanshen
com.HoYoverse.hkrpgoversea
com.miHoYo.hkrpg
com.HoYoverse.Nap
com.kurogame.wutheringwaves.global
com.kurogame.mingchao
com.hypergryph.arknights
com.YoStarEN.Arknights
com.mojang.minecraftpe
com.roblox.client
com.innersloth.spacemafia
com.supercell.clashofclans
com.supercell.clashroyale
com.supercell.brawlstars
com.supercell.squad
com.kiloo.subwaysurf
com.imangi.templerun2
com.gameloft.android.ANMP.GloftA9HM
com.gameloft.android.ANMP.GloftA8HM
com.levelinfinite.sgameGlobal
com.tencent.tmgp.sgame
com.proximabeta.mf.uamo
com.netease.dwrg
com.netease.party
com.axlebolt.standoff2
com.kitkagames.fallbuddies
jp.konami.pesam
com.ea.gp.fifamobile
com.ea.gp.apexlegendsmobilefps
com.firsttouchgames.dls7";

pub fn games_catalog() -> Vec<String> {
    let mut v: Vec<String> = CATALOG.lines().map(|s| s.to_string()).collect();
    let f = modp("gamelist.txt");
    if util::exists(&f) {
        for l in read(&f).lines() {
            if !l.is_empty() && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_') {
                v.push(l.to_string());
            }
        }
    }
    v
}

fn write_catalog() {
    let v = games_catalog();
    let _ = write_lines(&dpath("c.gcat"), &v);
}

fn pm_third_party() -> Vec<String> {
    out("pm", &["list", "packages", "-3"])
        .lines()
        .map(|l| l.trim_start_matches("package:").to_string())
        .collect()
}

fn ensure_games_file() {
    let gf = dpath("games.txt");
    if fs::metadata(&gf).map(|m| m.len() > 0).unwrap_or(false) {
        return;
    }
    write_catalog();
    let cat = games_catalog();
    let mut outv = Vec::new();
    for p in pm_third_party() {
        if cat.iter().any(|x| x == &p) {
            outv.push(p);
        }
    }
    let _ = write_lines(&gf, &outv);
}

fn is_sys_excluded(p: &str) -> bool {
    if p == "android" || p.starts_with("android.") {
        return true;
    }
    for k in ["overlay", ".rro", ".cts", ".auto_generated", "resources", "inputmethod", ".ext."] {
        if p.contains(k) {
            return true;
        }
    }
    if p.ends_with(".config") || p.ends_with(".provider") || p.contains(".module.") {
        return true;
    }
    false
}

pub fn games(args: &[String]) -> String {
    let a0 = args.first().map(String::as_str).unwrap_or("");
    let a1 = args.get(1).map(String::as_str).unwrap_or("");
    match a0 {
        "list" => {
            let mut v: Vec<String> = pm_third_party()
                .into_iter()
                .filter(|p| !p.starts_with("android."))
                .collect();
            v.sort();
            v.join("\n")
        }
        "sys" => {
            let mut v: Vec<String> = out("pm", &["list", "packages", "-s"])
                .lines()
                .map(|l| l.trim_start_matches("package:").to_string())
                .filter(|p| !is_sys_excluded(p))
                .collect();
            v.sort();
            v.join("\n")
        }
        "rec" => {
            write_catalog();
            let cat = games_catalog();
            pm_third_party()
                .into_iter()
                .filter(|p| cat.iter().any(|x| x == p))
                .collect::<Vec<_>>()
                .join("\n")
        }
        "detect" => {
            write_catalog();
            touch(&dpath("games.txt"));
            let cat = games_catalog();
            let existing: Vec<String> = read(&dpath("games.txt")).lines().map(|s| s.to_string()).collect();
            pm_third_party()
                .into_iter()
                .filter(|p| cat.iter().any(|x| x == p) && !existing.iter().any(|x| x == p))
                .collect::<Vec<_>>()
                .join("\n")
        }
        "add" => {
            if a1.is_empty() || !a1.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_') {
                return "ERR|paket tidak valid".into();
            }
            let gp = dpath("games.txt");
            let p = std::path::Path::new(&gp);
            let r = crate::gl::add(p, a1);
            bg(&["__gfx_apply_all"]);
            match r {
                Ok(n) => format!("OK|{}", n),
                Err(e) => format!("ERR|{}", e),
            }
        }
        "del" => {
            let gp = dpath("games.txt");
            let p = std::path::Path::new(&gp);
            let _ = crate::gl::del(p, a1);
            set_cfg(&format!("GPM_{}", a1), "");
            set_cfg(&format!("GPH_{}", a1), "");
            String::new()
        }
        _ => String::new(),
    }
}

pub fn ramwl(args: &[String]) -> String {
    let mut rd = "/data/adb/ramcleaner".to_string();
    mkdir(&rd);
    if !writable(&rd) {
        rd = "/data/local/tmp/ramcleaner".into();
        mkdir(&rd);
    }
    let wl = format!("{}/whitelist.txt", rd);
    let cur: Vec<String> = if util::exists(&wl) {
        read(&wl).lines().filter(|l| !l.is_empty()).map(|s| s.to_string()).collect()
    } else {
        touch(&wl);
        Vec::new()
    };
    let a0 = args.first().map(String::as_str).unwrap_or("");
    let a1 = args.get(1).map(String::as_str).unwrap_or("");
    match a0 {
        "list" => read(&wl),
        "add" | "del" => {
            if !pkg_valid(a1) {
                return "ERR|paket tidak valid".into();
            }
            let mut v: Vec<String> = cur.into_iter().filter(|x| x != a1).collect();
            if a0 == "add" {
                v.push(a1.to_string());
            }
            let data = if v.is_empty() { String::new() } else { format!("{}\n", v.join("\n")) };
            let _ = fs::write(&wl, data);
            format!("OK|{}", v.len())
        }
        _ => String::new(),
    }
}

// ---------------------------------------------------------------------------
// Fast load (read-ahead + CPU boost sementara)
// ---------------------------------------------------------------------------
fn fl_path() -> String {
    dpath("fl")
}

pub fn fl_off() {
    let fl = fl_path();
    let ra = format!("{}.ra", fl);
    if util::exists(&ra) {
        for l in read(&ra).lines() {
            if let Some((q, v)) = l.split_once('|') {
                if writable(q) {
                    let _ = fs::write(q, format!("{}\n", v));
                }
            }
        }
        let _ = fs::remove_file(&ra);
    }
    let cpu = format!("{}.cpu", fl);
    if util::exists(&cpu) {
        for l in read(&cpu).lines() {
            let p: Vec<&str> = l.splitn(3, '|').collect();
            if p.len() == 3 && read(p[0]) == p[2] {
                let _ = fs::write(p[0], format!("{}\n", p[1]));
            }
        }
        let _ = fs::remove_file(&cpu);
    }
    let _ = fs::remove_file(format!("{}.on", fl));
}

fn warm_file(f: &str) {
    if let Ok(mut fh) = fs::File::open(f) {
        let mut buf = [0u8; 65536];
        loop {
            match fh.read(&mut buf) {
                Ok(0) => break,
                Ok(_) => {}
                Err(_) => break,
            }
        }
    }
}

fn file_size(f: &str) -> i64 {
    fs::metadata(f).map(|m| m.len() as i64).unwrap_or(0)
}

pub fn fl_warm(pkg: &str) {
    if crate::sys::meminfo_kb("MemAvailable") < 2_000_000 {
        return;
    }
    let lim: i64 = 600 * 1_048_576;
    let mut used: i64 = 0;
    let mut files: Vec<String> = Vec::new();
    let po = out("pm", &["path", pkg]);
    for l in po.lines() {
        let a = l.trim_start_matches("package:").to_string();
        if a.is_empty() {
            continue;
        }
        files.push(a.clone());
        if let Some(d) = a.rfind('/') {
            let d = &a[..d];
            for pat in ["lib/arm64/*", "oat/arm64/*"] {
                let mut g = glob(&format!("{}/{}", d, pat));
                g.sort();
                files.extend(g);
            }
        }
    }
    let mut obb = glob(&format!("/sdcard/Android/obb/{}/*", pkg));
    obb.sort();
    files.extend(obb);
    for f in files {
        if !fs::metadata(&f).map(|m| m.is_file()).unwrap_or(false) {
            continue;
        }
        let sz = file_size(&f);
        if used + sz > lim {
            continue;
        }
        warm_file(&f);
        used += sz;
    }
}

pub fn fl_on(pkg: &str, pid: Option<i64>) {
    let fl = fl_path();
    fl_off();
    touch(&format!("{}.on", fl));
    let mut ra = glob("/sys/block/*/queue/read_ahead_kb");
    ra.sort();
    for q in ra {
        if !writable(&q) {
            continue;
        }
        let b = q.strip_prefix("/sys/block/").unwrap_or(&q);
        let b = b.split('/').next().unwrap_or("");
        if b.starts_with("loop") || b.starts_with("ram") || b.starts_with("zram") {
            continue;
        }
        append_line(&format!("{}.ra", fl), &format!("{}|{}", q, read(&q)));
        let _ = fs::write(&q, "2048\n");
    }
    let mut pols = glob(&format!("{}/policy*", CPU));
    pols.sort();
    for p in pols {
        let pf = format!("{}/scaling_min_freq", p);
        if !writable(&pf) {
            continue;
        }
        let mx = read(&format!("{}/cpuinfo_max_freq", p));
        let mn = read(&pf);
        let mxv = match mx.parse::<i64>() {
            Ok(v) => v,
            Err(_) => continue,
        };
        if mn.is_empty() {
            continue;
        }
        let tv = mxv * 65 / 100;
        let mnv = match mn.parse::<i64>() {
            Ok(v) => v,
            Err(_) => continue,
        };
        if tv <= mnv {
            continue;
        }
        let _ = fs::write(&pf, format!("{}\n", tv));
        append_line(&format!("{}.cpu", fl), &format!("{}|{}|{}", pf, mn, read(&pf)));
    }
    if let Some(p) = pid {
        if p > 1 {
            let ps = p.to_string();
            let _ = cmd("ionice", &["-c", "1", "-n", "0", "-p", &ps]);
            let _ = cmd("renice", &["-n", "-8", "-p", &ps]);
        }
    }
    bg_delay(45, &["fl_off"]);
    fl_warm(pkg);
    glog(&format!("fast loading aktif {}", pkg));
}

pub fn gamelaunch(pkg: &str) -> String {
    if !pkg_valid(pkg) {
        return "ERR|nama paket tidak valid".into();
    }
    gameprep(pkg);
    let o = out_all(
        "am",
        &[
            "start",
            "-a",
            "android.intent.action.MAIN",
            "-c",
            "android.intent.category.LAUNCHER",
            "-p",
            pkg,
        ],
    );
    if o.contains("Error") || o.contains("does not exist") || o.contains("No activity") {
        let _ = cmd("monkey", &["-p", pkg, "-c", "android.intent.category.LAUNCHER", "1"]);
    }
    "OK".into()
}

/// Persiapan yang harus terpasang SEBELUM proses game dimulai (Game Mode, ANGLE), tanpa membuka game.
/// Aplikasi memanggil ini lalu membuka game sendiri lewat `startActivity` (tanpa menunggu `am`).
pub fn gameprep(pkg: &str) {
    if !pkg_valid(pkg) {
        return;
    }
    gm_apply(pkg);
    maint::tex_cur(pkg);
    if cfgv("F_fastload") == "on" {
        bg_delay(6, &["__fl_warm", pkg]);
    }
}

pub fn fastpre(pkg: &str) {
    gm_apply(pkg);
    if cfgv("F_fastload") == "on" {
        fl_warm(pkg);
    }
}

fn gm_num(m: &str) -> String {
    match m {
        "perf" => "2",
        "std" => "1",
        "batt" => "3",
        _ => "",
    }
    .to_string()
}

fn gm_apply(pkg: &str) {
    let gg = cfgv(&format!("GMA_{}", pkg));
    if gg.is_empty() {
        return;
    }
    if !pidof(pkg).is_empty() {
        return;
    }
    let n = gm_num(&gg);
    let _ = cmd("cmd", &["game", "mode", &n, pkg]);
}

pub fn gp_gmode(pkg: &str, mo: &str) -> String {
    if !pkg_valid(pkg) {
        return "ERR|nama paket tidak valid".into();
    }
    match mo {
        "perf" | "std" | "batt" => set_cfg(&format!("GMA_{}", pkg), mo),
        "-" => set_cfg(&format!("GMA_{}", pkg), ""),
        _ => return "ERR|nilai tidak valid".into(),
    }
    if !pidof(pkg).is_empty() {
        return "OK|tersimpan; dipasang saat game dibuka lagi lewat Comatoze Space (game sedang berjalan, mode tidak diganti agar tidak memuat ulang)".into();
    }
    if mo == "-" {
        let _ = cmd("cmd", &["game", "mode", "1", pkg]);
    } else {
        gm_apply(pkg);
    }
    "OK".into()
}

pub fn preload(pkg: &str) {
    if crate::sys::meminfo_kb("MemAvailable") < 2_500_000 {
        return;
    }
    let pv = std::env::var("PRELOAD_MB").ok().and_then(|x| x.parse::<i64>().ok()).unwrap_or(800);
    let lim = pv.max(0) * 1_048_576;
    let mut used: i64 = 0;
    let mut files: Vec<String> = Vec::new();
    let po = out("pm", &["path", pkg]);
    for l in po.lines() {
        let a = l.trim_start_matches("package:").to_string();
        if a.is_empty() {
            continue;
        }
        files.push(a.clone());
        if let Some(i) = a.rfind('/') {
            let d = &a[..i];
            for pat in ["lib/arm64/*", "oat/arm64/*"] {
                let mut g = glob(&format!("{}/{}", d, pat));
                g.sort();
                files.extend(g);
            }
        }
    }
    let mut obb = glob(&format!("/sdcard/Android/obb/{}/*", pkg));
    obb.sort();
    files.extend(obb);
    // find /sdcard/Android/data/$pkg/files -type f | grep -Eiv '\.(mp3|ogg|wav|mp4|png|jpe?g|webp|log|txt)$'
    fn walk_files(dir: &str, out: &mut Vec<String>) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        let mut es: Vec<_> = rd.flatten().collect();
        es.sort_by_key(|e| e.file_name());
        for e in es {
            let p = e.path();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                walk_files(&p.to_string_lossy(), out);
            } else if ft.is_file() {
                let ps = p.to_string_lossy().into_owned();
                let low = ps.to_ascii_lowercase();
                let bad = [".mp3", ".ogg", ".wav", ".mp4", ".png", ".jpg", ".jpeg", ".webp", ".log", ".txt"]
                    .iter()
                    .any(|ext| low.ends_with(ext));
                if !bad {
                    out.push(ps);
                }
            }
        }
    }
    walk_files(&format!("/sdcard/Android/data/{}/files", pkg), &mut files);
    for f in files {
        if !fs::metadata(&f).map(|m| m.is_file()).unwrap_or(false) {
            continue;
        }
        let sz = file_size(&f);
        if used + sz > lim {
            continue;
        }
        warm_file(&f);
        used += sz;
    }
}

pub fn gclean(pkg: &str) {
    for p in pm_third_party() {
        if p != pkg && p != "com.comatoze" {
            let _ = cmd("cmd", &["activity", "kill", "--user", "0", &p]);
        }
    }
}

// ---------------------------------------------------------------------------
// Profil per game
// ---------------------------------------------------------------------------
pub fn mode_restore() {
    let mut m = cfgv("MODE");
    if m == "auto" {
        m = "balance".into();
    }
    if m == "custom" {
        mode::batsaver("custom");
        let cus = dpath("custom");
        for l in read(&cus).lines() {
            if let Some((_, a)) = l.split_once('|') {
                if !a.is_empty() {
                    run_self_nosave(a);
                }
            }
        }
    } else {
        mode::set_mode(&m, "temp");
    }
}

pub fn hz_snap(hz: &str) -> Option<i64> {
    let t = hz.parse::<i64>().ok()?;
    display::hz_snap(t)
}

pub fn gp_enter(pkg: &str) {
    let po = dpath("prof_on");
    if fs::metadata(&po).map(|m| m.len() > 0).unwrap_or(false) && read(&po) == pkg {
        return;
    }
    let mut gm = cfgv(&format!("GPM_{}", pkg));
    let mut gh = cfgv(&format!("GPH_{}", pkg));
    if gm == "skip" {
        return;
    }
    write_force(&po, pkg);
    if gm.is_empty() {
        gm = cfgv("GP_MODE");
    }
    if gh.is_empty() {
        gh = cfgv("GP_HZ");
    }
    let m = if gm.is_empty() { "perf".to_string() } else { gm };
    mode::set_mode(&m, "temp");
    if !gh.is_empty() {
        if let Some(s) = hz_snap(&gh) {
            let _ = display::refresh(&s.to_string(), true);
        }
    }
}

pub fn gp_game(pkg: &str, m: &str, h: &str) -> String {
    if !pkg_valid(pkg) {
        return "ERR|nama paket tidak valid".into();
    }
    if !matches!(m, "-" | "perf" | "plite" | "balance" | "eco" | "skip") {
        return "ERR|mode tidak dikenal".into();
    }
    let hok = h == "-" || (!h.is_empty() && h.len() <= 3 && h.bytes().all(|b| b.is_ascii_digit()));
    if !hok {
        return "ERR|Hz tidak valid".into();
    }
    let mm = if m == "-" { "" } else { m };
    let hh = if h == "-" { "" } else { h };
    set_cfg(&format!("GPM_{}", pkg), mm);
    set_cfg(&format!("GPH_{}", pkg), hh);
    game_sync();
    if read(&dpath("ingame")) == pkg {
        bg(&["__gp_reprofile", pkg]);
    }
    "OK".into()
}

pub fn gpx(pkg: &str, per: &str, global: &str, def: &str) -> String {
    let v = cfgv(&format!("{}_{}", per, pkg));
    if v == "on" || v == "off" {
        return v;
    }
    let g = cfgv(global);
    if g.is_empty() {
        def.to_string()
    } else {
        g
    }
}

pub fn gp_opt(pkg: &str, opt: &str, val: &str) -> String {
    if !pkg_valid(pkg) {
        return "ERR|nama paket tidak valid".into();
    }
    if !matches!(
        opt,
        "GPT" | "GPF" | "GPC" | "GPE" | "GPD" | "GPR" | "GPN" | "GPO" | "GPK" | "GPL" | "GPB" | "GPP"
            | "GPQ" | "GPW" | "GPJ" | "GPS" | "GPY" | "GPV"
    ) {
        return "ERR|opsi tidak dikenal".into();
    }
    match val {
        "on" | "off" => set_cfg(&format!("{}_{}", opt, pkg), val),
        "-" => set_cfg(&format!("{}_{}", opt, pkg), ""),
        _ => return "ERR|nilai tidak valid".into(),
    }
    game_sync();
    if read(&dpath("ingame")) == pkg {
        match opt {
            "GPO" => {
                if mode::curmode() == "perf" {
                    mode::gpu_mode("perf");
                }
            }
            "GPK" => {
                if gpx(pkg, "GPK", "F_gamecam", "off") == "on" {
                    gcam_on();
                } else {
                    gcam_off();
                }
            }
            "GPL" => {
                if gpx(pkg, "GPL", "F_gamecall", "off") == "on" {
                    gcall_on();
                } else {
                    gcall_off();
                }
            }
            "GPB" => charging::chg_sync(),
            "GPN" | "GPQ" | "GPW" | "GPY" | "GPS" => {
                gfeat_leave();
                gfeat_enter(pkg);
            }
            "GPJ" => {
                if gpx(pkg, "GPJ", "F_fastload", "off") == "on" {
                    let (_, pid) = game_fgp();
                    let ps = if pid > 0 { pid.to_string() } else { String::new() };
                    spawn_self(&["__fl_on".to_string(), pkg.to_string(), ps], 0);
                } else {
                    fl_off();
                }
            }
            _ => {}
        }
    }
    "OK".into()
}

pub fn gp_any() -> bool {
    let s = read(&dpath(CFG_NAME));
    for l in s.lines() {
        let b = l.as_bytes();
        if b.len() < 7 || b[0] != b'G' || b[1] != b'P' {
            continue;
        }
        let c = b[2];
        if !(c.is_ascii_uppercase() && c != b'V') || b[3] != b'_' {
            continue;
        }
        let rest = &l[4..];
        let Some(eq) = rest.find('=') else { continue };
        if eq == 0 {
            continue;
        }
        if !rest[..eq].bytes().all(|x| x.is_ascii_alphanumeric() || x == b'.' || x == b'_') {
            continue;
        }
        let val = &rest[eq + 1..];
        if val.bytes().next().map(|x| x.is_ascii_lowercase() || x.is_ascii_digit()).unwrap_or(false) {
            return true;
        }
    }
    false
}

pub fn gp_leave() {
    if !util::exists(&dpath("prof_on")) {
        return;
    }
    let _ = fs::remove_file(dpath("prof_on"));
    mode_restore();
}

pub fn gth_on() {
    if util::exists(&dpath("gth_on")) {
        return;
    }
    if cfgv("THERMAL") == "off" {
        return;
    }
    touch(&dpath("gth_on"));
    thermal::th_off();
}

pub fn gth_off() {
    if !util::exists(&dpath("gth_on")) {
        return;
    }
    let _ = fs::remove_file(dpath("gth_on"));
    if cfgv("THERMAL") != "off" {
        thermal::th_on();
    }
}

fn ao_set(pkg: &str, op: &str, mode: &str) -> bool {
    cmd("appops", &["set", pkg, op, mode]).status.success()
}

pub fn gcam_on() {
    let gcam = dpath("gcam_on");
    if util::exists(&gcam) {
        return;
    }
    touch(&gcam);
    let list = format!("{}.list", gcam);
    touch(&list);
    for l in out("pm", &["list", "packages"]).lines() {
        let p = l.trim_start_matches("package:").to_string();
        let low = p.to_ascii_lowercase();
        if !low.contains("camera") {
            continue;
        }
        if p.contains("overlay") || p.contains("rro") || p.contains("extension") || p.contains("provider") {
            continue;
        }
        if ao_set(&p, "CAMERA", "ignore") {
            append_line(&list, &p);
        }
    }
    let n = read(&list).lines().filter(|l| !l.is_empty()).count();
    glog(&format!("kamera diblokir ({} app)", n));
}

pub fn gcam_off() {
    let gcam = dpath("gcam_on");
    if !util::exists(&gcam) {
        return;
    }
    let list = format!("{}.list", gcam);
    for p in read(&list).lines() {
        if !p.is_empty() {
            ao_set(p, "CAMERA", "default");
        }
    }
    let _ = fs::remove_file(&gcam);
    let _ = fs::remove_file(&list);
}

const CALL_OPS: &[&str] = &[
    "DIAL_CALL",
    "ANSWER_PHONE_CALLS",
    "RECEIVE_SMS",
    "SEND_SMS",
    "READ_SMS",
    "PHONE",
    "RECORD_AUDIO",
];

pub fn gcall_on() {
    let gcall = dpath("gcall_on");
    if util::exists(&gcall) {
        return;
    }
    touch(&gcall);
    let list = format!("{}.list", gcall);
    touch(&list);
    for l in out("pm", &["list", "packages"]).lines() {
        let p = l.trim_start_matches("package:").to_string();
        let low = p.to_ascii_lowercase();
        let hit = low.contains("dialer")
            || low.contains("incallui")
            || p == "com.android.phone"
            || low.contains("telephony")
            || low.contains("mms")
            || low.contains("sms");
        if !hit {
            continue;
        }
        if p.contains("overlay") || p.contains("rro") || p.contains("ims") {
            continue;
        }
        for op in CALL_OPS {
            ao_set(&p, op, "ignore");
        }
        append_line(&list, &p);
    }
    let n = read(&list).lines().filter(|l| !l.is_empty()).count();
    glog(&format!("teleponi diblokir ({} app)", n));
}

pub fn gcall_off() {
    let gcall = dpath("gcall_on");
    if !util::exists(&gcall) {
        return;
    }
    let list = format!("{}.list", gcall);
    for p in read(&list).lines() {
        if p.is_empty() {
            continue;
        }
        for op in CALL_OPS {
            ao_set(p, op, "default");
        }
    }
    let _ = fs::remove_file(&gcall);
    let _ = fs::remove_file(&list);
}

// ---------------------------------------------------------------------------
// Frame pacing
// ---------------------------------------------------------------------------
fn fpv() -> String {
    dpath("fpvals")
}
fn fpp_path() -> String {
    dpath("fpprops")
}

fn fpw(fpn: &mut i64, node: &str, val: &str) {
    if !util::exists(node) {
        return;
    }
    let fo = read(node);
    if fo.is_empty() {
        return;
    }
    let fpv = fpv();
    if !has_line_with_prefix(&fpv, &format!("{}|", node)) {
        append_line(&fpv, &format!("{}|{}", node, fo));
    }
    if fo == val {
        *fpn += 1;
        return;
    }
    let _ = fs::set_permissions(node, fs::Permissions::from_mode(0o644));
    let _ = fs::write(node, format!("{}\n", val));
    if read(node) == val {
        *fpn += 1;
    }
}

fn fpp(prop: &str, val: &str) {
    let f = fpp_path();
    if !has_line_with_prefix(&f, &format!("{}|", prop)) {
        append_line(&f, &format!("{}|{}", prop, getprop(prop)));
    }
    setprop(prop, val);
}

fn fp_alt(fpn: &mut i64) {
    for n in [
        "/sys/module/ged/parameters/ged_boost_enable",
        "/sys/module/ged/parameters/gx_game_mode",
        "/sys/module/ged/parameters/gx_boost_on",
        "/sys/module/ged/parameters/enable_game_self_frc_detect",
        "/sys/module/ged/parameters/boost_gpu_enable",
        "/sys/module/ged/parameters/enable_gpu_boost",
    ] {
        fpw(fpn, n, "1");
    }
    fpw(fpn, "/proc/perfmgr/syslimiter/syslimiter_force_disable", "1");
    fpw(fpn, "/proc/perfmgr/boost_ctrl/eas_ctrl/perfserv_fg_boost", "60");
    fpw(fpn, "/proc/perfmgr/boost_ctrl/cpu_ctrl/cfp_enable", "0");
    fpw(fpn, "/proc/perfmgr/boost_ctrl/cpu_ctrl/cfp_gov_enable", "0");
    fpw(fpn, "/sys/module/mtk_fpsgo/parameters/boost_affinity", "1");
    fpw(fpn, "/sys/module/mtk_fpsgo/parameters/boost_LR", "1");
    fpw(fpn, "/sys/module/mtk_fpsgo/parameters/gcc_enable", "0");
    fpw(fpn, "/sys/kernel/ged/hal/dcs_mode", "0");
    for p in glob("/sys/module/*fpsgo*/parameters") {
        if fs::metadata(&p).map(|m| m.is_dir()).unwrap_or(false) {
            fpw(fpn, &format!("{}/fbt_enable", p), "1");
            fpw(fpn, &format!("{}/boost_ta", p), "1");
            fpw(fpn, &format!("{}/cfp_onoff", p), "0");
            fpw(fpn, &format!("{}/gcc_enable", p), "0");
        }
    }
    let mut ppm = glob("/proc/ppm/policy/*");
    ppm.sort();
    for p in ppm {
        if p.contains("LIMIT") || p.contains("THRO") || p.contains("THERM") {
            if util::exists(&p) {
                fpw(fpn, &p, "0");
            }
        }
    }
    let mut mods = glob("/sys/module/*/parameters");
    mods.sort();
    for m in mods {
        if !fs::metadata(&m).map(|x| x.is_dir()).unwrap_or(false) {
            continue;
        }
        let skip = !["fpsgo", "ged", "perfmgr", "boost", "perf", "game", "sched"]
            .iter()
            .any(|k| m.contains(k));
        if skip {
            continue;
        }
        let mut nodes = glob(&format!("{}/*", m));
        nodes.sort();
        for n in nodes {
            if !fs::metadata(&n).map(|x| x.is_file()).unwrap_or(false) {
                continue;
            }
            let nm = base_name(&n);
            let on1 = ["enable", "boost", "game", "perf", "turbo", "priority", "affinit", "limit"]
                .iter()
                .any(|k| nm.contains(k));
            if on1 {
                fpw(fpn, &n, "1");
                continue;
            }
            let on0 = ["disable", "throttle", "limit", "save", "powersave"].iter().any(|k| nm.contains(k));
            if on0 {
                fpw(fpn, &n, "0");
            }
        }
    }
}

pub fn fp_on() {
    let mut fpn: i64 = 0;
    mkdir(&dpath(""));
    let hard = mode::curmode() != "perf";
    let mut pols = glob(&format!("{}/policy*", CPU));
    pols.sort();
    for p in pols {
        let mut subs = glob(&format!("{}/*", p));
        subs.sort();
        for g in subs {
            if !fs::metadata(&g).map(|m| m.is_dir()).unwrap_or(false) {
                continue;
            }
            // port literal shell: $_p/$_g/... (keduanya path absolut)
            let base = format!("{}/{}", p, g);
            fpw(&mut fpn, &format!("{}/up_rate_limit_us", base), "0");
            fpw(&mut fpn, &format!("{}/down_rate_limit_us", base), "80000");
            fpw(&mut fpn, &format!("{}/hispeed_load", base), "25");
            fpw(&mut fpn, &format!("{}/rate_limit_us", base), "0");
        }
    }
    fpw(&mut fpn, "/dev/cpuctl/top-app/cpu.uclamp.min", "90.00");
    fpw(&mut fpn, "/dev/cpuctl/top-app/cpu.uclamp.latency_sensitive", "1");
    fpw(&mut fpn, "/dev/cpuctl/foreground/cpu.uclamp.min", "40.00");
    let fc = fpn;
    if let Some(gpu) = mode::gpu_dir() {
        fpw(&mut fpn, &format!("{}/polling_interval", gpu), "2");
        fpw(&mut fpn, &format!("{}/simple_ondemand/upthreshold", gpu), "35");
        fpw(&mut fpn, &format!("{}/simple_ondemand/downdifferential", gpu), "50");
        if util::exists(&format!("{}/upthreshold", gpu)) {
            fpw(&mut fpn, &format!("{}/upthreshold", gpu), "40");
        }
        if util::exists(&format!("{}/downdifferential", gpu)) {
            fpw(&mut fpn, &format!("{}/downdifferential", gpu), "45");
        }
        if hard {
            let gf = read(&format!("{}/available_frequencies", gpu));
            let mut gx: i64 = 0;
            for f in gf.split_whitespace() {
                if let Ok(v) = f.parse::<i64>() {
                    if v > gx {
                        gx = v;
                    }
                }
            }
            let gov = cfgv("OVERRIDE_GPU_MAX");
            if !gov.is_empty() {
                if let Ok(v) = gov.parse::<i64>() {
                    if v > gx {
                        gx = v;
                    }
                }
            }
            if gx > 0 {
                let mut gm = gx;
                let lim = gx * 85 / 100;
                for f in gf.split_whitespace() {
                    if let Ok(v) = f.parse::<i64>() {
                        if v >= lim && v < gm {
                            gm = v;
                        }
                    }
                }
                if gm < lim && gx > 0 {
                    gm = gx;
                }
                if !gov.is_empty() {
                    fpw(&mut fpn, &format!("{}/max_freq", gpu), &gov);
                }
                fpw(&mut fpn, &format!("{}/min_freq", gpu), &gm.to_string());
            }
            fpw(&mut fpn, "/sys/kernel/ged/hal/gpu_boost_level", "0");
            for g in [
                "/sys/kernel/ged/hal/current_freqency",
                "/proc/perfmgr/ged/current_freqency",
            ] {
                if util::exists(g) {
                    fpw(&mut fpn, g, "0");
                }
            }
            let pp = "/sys/class/misc/mali0/device/power_policy";
            if util::exists(pp) {
                if !has_line_with_prefix(&fpv(), &format!("{}|", pp)) {
                    append_line(&fpv(), &format!("{}|{}", pp, read(pp)));
                }
                let _ = fs::write(pp, "always_on\n");
            }
            let mut devs = glob("/sys/class/devfreq/*/device");
            devs.sort();
            for d in devs {
                if !fs::metadata(&d).map(|m| m.is_dir()).unwrap_or(false) {
                    continue;
                }
                fpw(&mut fpn, &format!("{}/dvfs_period", d), "50");
                fpw(&mut fpn, &format!("{}/js_scheduling_period", d), "50");
                fpw(&mut fpn, &format!("{}/power/autosuspend_delay_ms", d), "0");
                if util::exists(&format!("{}/power_policy", d)) {
                    fpw(&mut fpn, &format!("{}/power_policy", d), "always_on");
                }
            }
        }
    }
    let fg = fpn - fc;
    let f0 = fpn;
    if hard {
        let mut cpus = glob("/sys/devices/system/cpu/cpu[0-9]*");
        cpus.sort();
        for cp in cpus {
            let mut sts = glob(&format!("{}/cpuidle/state[1-9]*", cp));
            sts.sort();
            for st in sts {
                fpw(&mut fpn, &format!("{}/disable", st), "1");
            }
        }
    }
    let fi = fpn - f0;
    let mut dvfs = glob("/sys/class/devfreq/*dvfsrc*");
    dvfs.sort();
    let dv = dvfs.first().cloned().unwrap_or_default();
    if hard && !dv.is_empty() {
        let av = read(&format!("{}/available_governors", dv));
        if av.split_whitespace().any(|x| x == "performance") {
            fpw(&mut fpn, &format!("{}/governor", dv), "performance");
        }
    }
    fpw(&mut fpn, "/proc/sys/vm/watermark_boost_factor", "0");
    fpw(&mut fpn, "/proc/sys/vm/page-cluster", "0");
    fpw(&mut fpn, "/proc/sys/vm/stat_interval", "10");
    fpw(&mut fpn, "/proc/sys/kernel/sched_schedstats", "0");
    fpw(&mut fpn, "/proc/sys/kernel/perf_cpu_time_max_percent", "5");
    fpw(&mut fpn, "/proc/sys/kernel/perf_event_max_sample_rate", "1000");
    fpw(&mut fpn, "/proc/sys/vm/dirty_writeback_centisecs", "3000");
    fpw(&mut fpn, "/proc/sys/vm/dirty_expire_centisecs", "6000");
    fpp("vendor.perf.framepacing.enable", "1");
    if getprop("debug.graphics.game_default_frame_rate.disabled") == "true" {
        fpw(&mut fpn, "/sys/kernel/fpsgo/fstb/fstb_self_ctrl_fps_enable", "0");
        fpw(&mut fpn, "/sys/kernel/fpsgo/fstb/adopt_low_fps", "0");
    }
    fp_alt(&mut fpn);
    let _ = write_raw(&dpath("fp.res"), &format!("{}|{}|{}|{}", fpn, fc, fg, fi));
    touch(&dpath("fp_on"));
    glog(&format!("frame pacing aktif (agresif): {} parameter", fpn));
}

pub fn fp_off() {
    let f = fpv();
    if util::exists(&f) {
        for l in read(&f).lines() {
            if let Some((n, v)) = l.split_once('|') {
                if !n.is_empty() && util::exists(n) {
                    let _ = fs::write(n, format!("{}\n", v));
                }
            }
        }
    }
    let f = fpp_path();
    if util::exists(&f) {
        for l in read(&f).lines() {
            if let Some((n, v)) = l.split_once('|') {
                if !n.is_empty() {
                    setprop(n, v);
                }
            }
        }
    }
    let _ = fs::remove_file(fpv());
    let _ = fs::remove_file(fpp_path());
    let _ = fs::remove_file(dpath("fp_on"));
    let _ = fs::remove_file(dpath("fp.res"));
}

pub fn fp_want() -> bool {
    let fg = read_first(&dpath("ingame"));
    match cfgv(&format!("GPF_{}", fg)).as_str() {
        "on" => return true,
        "off" => return false,
        _ => {}
    }
    if cfgv("F_framepace") == "on" {
        return true;
    }
    if cfgv("F_fpsgooff") == "on" && display::fpsgo_alt() {
        return true;
    }
    if util::exists(&dpath("ingame")) && mode::curmode() == "perf" {
        return true;
    }
    false
}

pub fn fp_later() {
    sleep_secs(5);
    if util::exists(&dpath("ingame")) && fp_want() {
        fp_on();
    }
}

pub fn fp_support() -> String {
    let mut sc = 0;
    let mut sg = 0;
    let mut si = 0;
    let mut pols = glob(&format!("{}/policy*", CPU));
    pols.sort();
    for p in pols {
        let mut subs = glob(&format!("{}/*", p));
        subs.sort();
        for g in subs {
            if !fs::metadata(&g).map(|m| m.is_dir()).unwrap_or(false) {
                continue;
            }
            for n in ["up_rate_limit_us", "down_rate_limit_us", "rate_limit_us", "hispeed_load"] {
                if util::exists(&format!("{}/{}", g, n)) {
                    sc += 1;
                }
            }
        }
    }
    if let Some(gpu) = mode::gpu_dir() {
        for n in [
            "polling_interval",
            "min_freq",
            "max_freq",
            "governor",
            "simple_ondemand/upthreshold",
            "simple_ondemand/downdifferential",
            "upthreshold",
            "downdifferential",
        ] {
            if util::exists(&format!("{}/{}", gpu, n)) {
                sg += 1;
            }
        }
    }
    let mut cpus = glob("/sys/devices/system/cpu/cpu[0-9]*");
    cpus.sort();
    for cp in cpus {
        let mut sts = glob(&format!("{}/cpuidle/state[1-9]*", cp));
        sts.sort();
        for st in sts {
            if util::exists(&format!("{}/disable", st)) {
                si += 1;
            }
        }
    }
    format!("{}|{}|{}", sc, sg, si)
}

// ---------------------------------------------------------------------------
// Thread pinning
// ---------------------------------------------------------------------------
pub fn tp_want() -> bool {
    let tg = read_first(&dpath("ingame"));
    gpx(&tg, "GPT", "F_threadpin", "on") != "off"
}

pub fn big_mask() -> Option<String> {
    let mut cpus = glob("/sys/devices/system/cpu/cpu[0-9]*");
    cpus.sort();
    let mut mc: i64 = 0;
    let mut valid = true;
    let mut caps: Vec<(String, i64)> = Vec::new();
    for d in &cpus {
        if !fs::metadata(d).map(|m| m.is_dir()).unwrap_or(false) {
            continue;
        }
        let c = read_first(&format!("{}/cpu_capacity", d));
        if c.is_empty() || !c.bytes().all(|b| b.is_ascii_digit()) {
            mc = 0;
            valid = false;
            break;
        }
        let v = c.parse::<i64>().unwrap_or(0);
        caps.push((d.clone(), v));
        if v > mc {
            mc = v;
        }
    }
    let _ = valid;
    if mc > 0 {
        let mut cm: u64 = 0;
        for (d, c) in &caps {
            let n = base_name(d).trim_start_matches("cpu").parse::<u32>().ok().unwrap_or(0);
            if *c * 100 >= mc * 60 {
                cm |= 1u64 << n;
            }
        }
        if cm > 0 {
            return Some(format!("{:x}", cm));
        }
    }
    let mut bf: i64 = 0;
    let mut lo: i64 = 999_999_999;
    let mut cl: Vec<(i64, String)> = Vec::new();
    let mut pols = glob("/sys/devices/system/cpu/cpufreq/policy*");
    pols.sort();
    for p in pols {
        let mf = read_first(&format!("{}/cpuinfo_max_freq", p));
        if mf.is_empty() || !mf.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let mf = mf.parse::<i64>().unwrap_or(0);
        let ac = read_first(&format!("{}/affected_cpus", p));
        if mf > bf {
            bf = mf;
        }
        if mf < lo {
            lo = mf;
        }
        let cpus_s = ac.split_whitespace().collect::<Vec<_>>().join(",");
        cl.push((mf, cpus_s));
    }
    if lo == bf {
        return None;
    }
    let mut m: u64 = 0;
    for (f, cpus) in cl {
        if f <= lo {
            continue;
        }
        for c in cpus.split(',') {
            if let Ok(n) = c.parse::<u32>() {
                m |= 1u64 << n;
            }
        }
    }
    Some(format!("{:x}", m))
}

pub fn tp_snap(pid: i64) -> Vec<(String, i64)> {
    let mut outv = Vec::new();
    let base = format!("/proc/{}/task", pid);
    let Ok(rd) = fs::read_dir(&base) else { return outv };
    let mut names: Vec<String> = rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    for t in names {
        let p = format!("{}/{}/stat", base, t);
        let s = match fs::read_to_string(&p) {
            Ok(s) => s,
            Err(_) => continue,
        };
        let Some(rp) = s.rfind(')') else { continue };
        let rest = s[rp + 1..].trim_start();
        let f: Vec<&str> = rest.split_whitespace().collect();
        if f.len() < 13 {
            continue;
        }
        let u = f[11].parse::<i64>().unwrap_or(0);
        let st = f[12].parse::<i64>().unwrap_or(0);
        outv.push((t, u + st));
    }
    outv
}

pub fn tpin(pid: i64) {
    if pid <= 0 || !proc_exists(pid) {
        return;
    }
    if !need("taskset") {
        return;
    }
    let lock = dpath("tpin.lock");
    if util::exists(&lock) {
        return;
    }
    touch(&lock);
    let mask = match big_mask() {
        Some(m) => m,
        None => {
            let _ = fs::remove_file(&lock);
            return;
        }
    };
    let a = tp_snap(pid);
    let _ = write_lines(&dpath("tp.a"), &a.iter().map(|(t, v)| format!("{} {}", t, v)).collect::<Vec<_>>());
    sleep_secs(2);
    let b = tp_snap(pid);
    let _ = write_lines(&dpath("tp.b"), &b.iter().map(|(t, v)| format!("{} {}", t, v)).collect::<Vec<_>>());
    use std::collections::HashMap;
    let mut am: HashMap<String, i64> = HashMap::new();
    for (t, v) in a {
        am.insert(t, v);
    }
    let mut top: Vec<(i64, String)> = Vec::new();
    for (t, v) in b {
        if let Some(av) = am.get(&t) {
            let d = v - av;
            if d >= 20 {
                top.push((d, t));
            }
        }
    }
    top.sort_by(|x, y| y.0.cmp(&x.0).then_with(|| y.1.cmp(&x.1)));
    top.truncate(6);
    let mut n = 0;
    let mut top2: Vec<String> = Vec::new();
    for (_, t) in top {
        if n >= 3 {
            break;
        }
        let nm = read_first(&format!("/proc/{}/task/{}/comm", pid, t));
        let skip = nm.contains("Audio")
            || nm.contains("audio")
            || nm.contains("AAudio")
            || nm.contains("FMOD")
            || nm.contains("Oboe")
            || nm.contains("oboe")
            || nm.contains("Mixer")
            || nm.contains("mixer")
            || nm.contains("Sound")
            || nm.contains("sound")
            || nm.contains("Wwise")
            || nm.contains("AK")
            || nm.contains("Binder")
            || nm.contains("HwBinder");
        if skip {
            continue;
        }
        if ok("taskset", &["-p", &mask, &t]) {
            n += 1;
            top2.push(t.clone());
        }
        let _ = cmd("renice", &["-n", "-4", "-p", &t]);
    }
    if n > 0 {
        let lst = if top2.is_empty() { String::new() } else { format!(" {}", top2.join(" ")) };
        glog(&format!("thread sibuk -> inti besar (mask {}):{}", mask, lst));
    }
    let _ = fs::remove_file(&lock);
    let _ = fs::remove_file(dpath("tp.a"));
    let _ = fs::remove_file(dpath("tp.b"));
}

pub fn game_top_am(pkg: &str) -> bool {
    let d = out("dumpsys", &["activity", "activities"]);
    for l in d.lines() {
        if l.contains("topResumedActivity") || l.contains("ResumedActivity") {
            return l.contains(&format!(" {}/", pkg));
        }
    }
    false
}

// ---------------------------------------------------------------------------
// Fitur per game
// ---------------------------------------------------------------------------
pub fn gfeat_enter(pkg: &str) {
    display::tune_enter(pkg);
    let mut gf: Vec<String> = Vec::new();
    if gpx(pkg, "GPQ", "F_touchboost", "off") == "on" {
        features::gofeat("touchboost", "on");
        gf.push("touchboost".into());
    }
    if gpx(pkg, "GPW", "F_wifilatency", "off") == "on" {
        features::gofeat("wifilatency", "on");
        gf.push("wifilatency".into());
    }
    if gpx(pkg, "GPN", "F_netboost", "off") == "on" {
        features::gofeat("netboost", "on");
        gf.push("netboost".into());
    }
    write_force(&dpath("gfeat_on"), &gf.join(" "));
    if gpx(pkg, "GPY", "F_gamefps", "off") == "on" && !util::exists(&dpath("gfps")) {
        let _ = display::gfps_on();
        touch(&dpath("gfeat_gfps"));
    }
    if gpx(pkg, "GPS", "F_fpsgooff", "off") == "on"
        && cfgv("F_fpsgooff") != "on"
        && !display::fpsgo_alt()
    {
        if display::fpsgo_set("on").is_ok() {
            display::fpsgo_x(true);
            display::fpsgo_seal(true);
            touch(&dpath("gfeat_fpsgo"));
        }
    }
}

pub fn gfeat_leave() {
    display::tune_leave();
    let gf = dpath("gfeat_on");
    for f in read(&gf).split_whitespace() {
        features::gofeat(f, "off");
    }
    let _ = fs::remove_file(&gf);
    if util::exists(&dpath("gfeat_gfps")) {
        let _ = display::gfps_off();
        let _ = fs::remove_file(dpath("gfeat_gfps"));
    }
    if util::exists(&dpath("gfeat_fpsgo")) {
        display::fpsgo_seal(false);
        display::fpsgo_x(false);
        let _ = display::fpsgo_set("off");
        let _ = fs::remove_file(dpath("gfeat_fpsgo"));
    }
}

// ---------------------------------------------------------------------------
// Watchdog game
// ---------------------------------------------------------------------------
fn rec_want() -> bool {
    let rg = read_first(&dpath("ingame"));
    match cfgv(&format!("GPR_{}", rg)).as_str() {
        "off" => return false,
        "on" => return true,
        _ => {}
    }
    cfgv("F_fpsrec") != "off"
}

pub fn rec_kick() {
    if !util::exists(&dpath("ingame")) {
        return;
    }
    let kp = read_first(&dpath("ingame"));
    if !kp.is_empty() {
        bgx(&["rec_run", &kp]);
    }
}

fn set_dnd(mode: &str) {
    let _ = cmd("notification", &["set_dnd", mode]);
}

pub fn enter_post(pkg: &str) {
    sleep_secs(8);
    if !util::exists(&dpath("ingame")) {
        return;
    }
    let mut t = 0;
    while game_fg() != pkg && !game_top_am(pkg) {
        t += 1;
        if t >= 10 {
            glog(&format!("profil game dilewati: {} tidak terbaca di depan", pkg));
            return;
        }
        sleep_secs(3);
        if !util::exists(&dpath("ingame")) {
            return;
        }
    }
    if util::exists(&dpath("pxvals2")) {
        tuning::perf_x_game();
    }
    if cfgv("F_gameprofile") == "on"
        || !cfgv(&format!("GPM_{}", pkg)).is_empty()
        || !cfgv(&format!("GPH_{}", pkg)).is_empty()
    {
        gp_enter(pkg);
    }
    if fp_want() {
        fp_on();
    }
    if rec_want() {
        bg(&["rec_run", pkg]);
    }
    if gpx(pkg, "GPC", "F_gameclean", "off") == "on" {
        sleep_secs(15);
        if game_fg() == pkg {
            gclean(pkg);
        }
    }
}

fn preload_all() {
    sleep_secs(30);
    let gs = read(&dpath("games.txt"));
    for p in gs.split_whitespace() {
        if gpx(p, "GPP", "F_preload", "off") == "on" {
            preload(p);
        }
    }
}

pub fn game_wd() {
    write_force(&dpath("game.pid"), &std::process::id().to_string());
    let mut ing = false;
    let mut dset = false;
    let mut away = 0i64;
    let mut lastg = String::new();
    let mut gpid: Option<i64> = None;
    let mut lastpid: Option<i64> = None;
    gp_leave();
    gfeat_leave();
    gth_off();
    gcam_off();
    gcall_off();
    fp_off();
    let _ = fs::remove_file(dpath("ingame"));
    ensure_games_file();
    let gs = read(&dpath("games.txt"));
    let n = gs.lines().filter(|l| !l.is_empty()).count();
    glog(&format!("pemantau mulai (game: {})", n));
    bg(&["__preload_all"]);
    let mut tpn: i64 = 0;
    let mut fpn: i64 = 0;
    let mut crash: i64 = 0;
    let mut et: i64 = 0;
    loop {
        let cur: String;
        if ing {
            if let Some(gp) = gpid {
                if pid_top(gp) {
                    cur = lastg.clone();
                } else {
                    let (c, p) = game_fgp();
                    cur = c;
                    gpid = if p > 0 { Some(p) } else { None };
                }
            } else {
                let (c, p) = game_fgp();
                cur = c;
                gpid = if p > 0 { Some(p) } else { None };
            }
        } else {
            let (c, p) = game_fgp();
            cur = c;
            gpid = if p > 0 { Some(p) } else { None };
        }
        let mut cur = cur;
        if ing && cur.is_empty() {
            if let Some(lp) = lastpid {
                if proc_exists(lp) && game_top_am(&lastg) {
                    cur = lastg.clone();
                    gpid = Some(lp);
                    away = 0;
                }
            }
        }
        if cfgv("F_fpsgooff") == "on" {
            display::fpsgo_keep();
        }
        if ing {
            if let Some(gp) = gpid {
                tpn += 1;
                if tpn >= 10 && tp_want() {
                    tpn = 0;
                    spawn_self(&["__tpin".to_string(), gp.to_string()], 0);
                }
            }
        }
        fpn += 1;
        if fpn % 10 == 0 && ing && util::exists(&dpath("fp_on")) {
            spawn_self(&["__fp_on".to_string()], 0);
        }
        if ing && !cur.is_empty() && cur == lastg && gpid.is_some() && lastpid.is_some() && gpid != lastpid {
            if !proc_exists(lastpid.unwrap()) {
                let en = util::epoch() as i64;
                if en - et < 75 {
                    crash += 1;
                    glog(&format!("game berhenti mendadak ({})", crash));
                    if crash >= 2 {
                        gfx_safe();
                        crash = 0;
                    }
                }
                gp_leave();
                gfeat_leave();
                fl_off();
                gth_off();
                fp_off();
                let _ = fs::remove_file(dpath("ingame"));
                ing = false;
                glog("game dibuka ulang");
            }
        }
        if !cur.is_empty() {
            away = 0;
            if ing && cur == lastg {
                if let Some(lp) = lastpid {
                    if proc_exists(lp) {
                        gpid = Some(lp);
                    }
                }
            }
            if !ing {
                ing = true;
                write_force(&dpath("ingame"), &cur);
                et = util::epoch() as i64;
                lastg = cur.clone();
                lastpid = gpid;
                tpn = 6;
                glog(&format!("masuk {}", cur));
                let aap = dpath("angle_apps");
                if fs::metadata(&aap).map(|m| m.len() > 0).unwrap_or(false) {
                    maint::tex_cur(&cur);
                }
                if gpx(&cur, "GPJ", "F_fastload", "off") == "on" {
                    let ps = gpid.map(|p| p.to_string()).unwrap_or_default();
                    spawn_self(&["__fl_on".to_string(), cur.clone(), ps], 0);
                }
                gfeat_enter(&cur);
                if gpx(&cur, "GPE", "F_gamethermal", "off") == "on" {
                    gth_on();
                }
                if gpx(&cur, "GPK", "F_gamecam", "off") == "on" {
                    spawn_self(&["__gcam_on".to_string()], 0);
                }
                if gpx(&cur, "GPL", "F_gamecall", "off") == "on" {
                    spawn_self(&["__gcall_on".to_string()], 0);
                }
                if gpx(&cur, "GPD", "F_gamednd", "off") == "on" {
                    set_dnd("priority");
                    dset = true;
                }
                spawn_self(&["__enter_post".to_string(), cur.clone()], 0);
            } else if cur != lastg {
                lastg = cur.clone();
                write_force(&dpath("ingame"), &cur);
                let aap = dpath("angle_apps");
                if fs::metadata(&aap).map(|m| m.len() > 0).unwrap_or(false) {
                    maint::tex_cur(&cur);
                }
                gfeat_leave();
                gfeat_enter(&cur);
                fl_off();
                if gpx(&cur, "GPJ", "F_fastload", "off") == "on" {
                    let ps = gpid.map(|p| p.to_string()).unwrap_or_default();
                    spawn_self(&["__fl_on".to_string(), cur.clone(), ps], 0);
                }
                if rec_want() {
                    spawn_self(&["__rec_later".to_string(), cur.clone()], 0);
                }
                if cfgv("F_gameprofile") == "on"
                    || !cfgv(&format!("GPM_{}", cur)).is_empty()
                    || !cfgv(&format!("GPH_{}", cur)).is_empty()
                {
                    gp_leave();
                    gp_enter(&cur);
                }
                if fp_want() {
                    spawn_self(&["__fp_later".to_string()], 0);
                }
            }
        } else if ing {
            away += 1;
            if away >= 8 {
                ing = false;
                let _ = fs::remove_file(dpath("ingame"));
                fl_off();
                gfeat_leave();
                gp_leave();
                gth_off();
                gcam_off();
                gcall_off();
                fp_off();
                glog(&format!("keluar {}", lastg));
                if util::exists(&dpath("nb_game")) {
                    let _ = fs::remove_file(dpath("nb_game"));
                    let _ = maint::nb_off();
                }
                if gpx(&lastg, "GPP", "F_preload", "off") == "on" {
                    spawn_self(&["__preload_later".to_string(), lastg.clone()], 0);
                }
                if let Some(gp) = gpid {
                    if !proc_exists(gp) {
                        let en = util::epoch() as i64;
                        if en - et < 75 {
                            crash += 1;
                            glog(&format!("game berhenti mendadak ({})", crash));
                            if crash >= 2 {
                                gfx_safe();
                                crash = 0;
                            }
                        } else {
                            crash = 0;
                        }
                    }
                }
                if dset {
                    set_dnd("off");
                    dset = false;
                }
            }
        }
        sleep_secs(3);
    }
}

pub fn game_sync() {
    ensure_games_file();
    let mut on = false;
    for f in [
        "preload",
        "gamednd",
        "gameprofile",
        "gameclean",
        "gamebypass",
        "gamethermal",
        "fpsgooff",
        "framepace",
        "gamecam",
        "gamecall",
    ] {
        if cfgv(&format!("F_{}", f)) == "on" {
            on = true;
        }
    }
    if gp_any() {
        on = true;
    }
    if tp_want() {
        on = true;
    }
    if rec_want() {
        on = true;
    }
    let alive = pid_alive_file(&dpath("game.pid"));
    if on && !alive {
        bg(&["game_wd_sup"]);
    } else if !on && alive {
        kill_pidfile(&dpath("game.pid"));
        gfeat_leave();
        gp_leave();
        gth_off();
        gcam_off();
        gcall_off();
        fp_off();
    }
}

pub fn game_wd_sup() {
    loop {
        let p = read_first(&dpath("game.pid"));
        if !p.is_empty() {
            if let Ok(pid) = p.parse::<i64>() {
                if proc_exists(pid) {
                    sleep_secs(6);
                    continue;
                }
            }
        }
        let mut on = false;
        for f in [
            "preload",
            "gamednd",
            "gameprofile",
            "gameclean",
            "gamebypass",
            "gamethermal",
            "fpsgooff",
            "framepace",
            "gamecam",
            "gamecall",
        ] {
            if cfgv(&format!("F_{}", f)) == "on" {
                on = true;
            }
        }
        if gp_any() {
            on = true;
        }
        if tp_want() {
            on = true;
        }
        if rec_want() {
            on = true;
        }
        if !on {
            return;
        }
        bg(&["game_wd"]);
        sleep_secs(6);
    }
}

// ---------------------------------------------------------------------------
// Skala render & driver grafis
// ---------------------------------------------------------------------------
fn gfx_scale_one(pkg: &str, v: i64) {
    if v >= 100 {
        let _ = cmd("cmd", &["game", "reset", pkg]);
        let _ = cmd("cmd", &["device_config", "delete", "game_overlay", pkg]);
    } else {
        let sc = format!("{:.2}", v as f64 / 100.0);
        let _ = cmd("cmd", &["device_config", "put", "game_overlay", pkg, "mode=2"]);
        if !ok("cmd", &["game", "set", "--mode", "2", "--downscale", &sc, pkg]) {
            let _ = cmd("cmd", &["game", "downscale", &sc, pkg]);
        }
    }
}

pub fn gfx_scale(args: &[String]) -> String {
    let (pkg, vs) = if args.len() >= 2 {
        (args[0].clone(), args[1].clone())
    } else {
        (String::new(), args.first().cloned().unwrap_or_default())
    };
    if vs.is_empty() || !vs.bytes().all(|b| b.is_ascii_digit()) {
        return "ERR|angka tidak valid".into();
    }
    let v: i64 = vs.parse().unwrap_or(0);
    if !(1..=100).contains(&v) {
        return "ERR|harus 1-100".into();
    }
    if !pkg.is_empty() {
        set_cfg(&format!("GFXS_{}", pkg), &v.to_string());
        gfx_scale_one(&pkg, v);
    } else {
        set_cfg("GFX_SCALE", &v.to_string());
        let gs = read(&dpath("games.txt"));
        for p in gs.split_whitespace() {
            let ov = cfgv(&format!("GFXS_{}", p));
            if !ov.is_empty() {
                continue;
            }
            gfx_scale_one(p, v);
        }
    }
    "OK".into()
}

pub fn gfx_scale_reset(pkg: &str) -> String {
    if pkg.is_empty() {
        return "ERR|pkg kosong".into();
    }
    let key = format!("GFXS_{}", pkg);
    del_cfg_keys(&[&key]);
    let mut s = cfgv("GFX_SCALE");
    if s.is_empty() {
        s = "100".into();
    }
    let v = s.parse::<i64>().unwrap_or(100);
    gfx_scale_one(pkg, v);
    "OK".into()
}

pub fn ui_restart() {
    let mut t = read_first("/proc/sys/kernel/random/uuid");
    if t.is_empty() {
        t = format!("{}.{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    }
    write_force(&dpath("uirst"), &t);
    spawn_self(&["__ui_restart_job".to_string(), t], 0);
}

fn ui_restart_job(token: &str) {
    sleep_secs(3);
    if read(&dpath("uirst")) != token {
        return;
    }
    let _ = fs::remove_file(dpath("uirst"));
    for p in read(&dpath("games.txt")).split_whitespace() {
        let _ = cmd("am", &["force-stop", p]);
    }
    let _ = cmd("pkill", &["-f", "com.android.systemui"]);
}

pub fn gfx_driver(arg: &str) -> String {
    if !matches!(arg, "default" | "driver" | "native") {
        return "ERR|mode tidak dikenal".into();
    }
    set_cfg("GFX_DRV", arg);
    let gs = read(&dpath("games.txt"));
    let games: Vec<&str> = gs.lines().map(|l| l.trim()).filter(|l| !l.is_empty()).collect();
    let g = games.join(",");
    match arg {
        "driver" => {
            if !g.is_empty() {
                sput("global", "game_driver_opt_in_apps", &g);
            } else {
                sdel("global", "game_driver_opt_in_apps");
            }
            sdel("global", "game_driver_opt_out_apps");
        }
        "native" => {
            if !g.is_empty() {
                sput("global", "game_driver_opt_out_apps", &g);
            } else {
                sdel("global", "game_driver_opt_out_apps");
            }
            sdel("global", "game_driver_opt_in_apps");
        }
        _ => {
            sdel("global", "game_driver_opt_in_apps");
            sdel("global", "game_driver_opt_out_apps");
        }
    }
    "OK".into()
}

pub fn gfx_angle(arg: &str) -> String {
    if !matches!(arg, "default" | "native" | "angle") {
        return "ERR|mode tidak dikenal".into();
    }
    set_cfg("GFX_ANGLE", arg);
    if arg == "default" {
        sdel("global", "angle_gl_driver_selection_pkgs");
        sdel("global", "angle_gl_driver_selection_values");
        maint::angle_compose("");
        return "OK".into();
    }
    let gs = read(&dpath("games.txt"));
    let games: Vec<&str> = gs.split_whitespace().collect();
    let pkgs = games.join(",");
    let vals = if games.is_empty() { String::new() } else { games.iter().map(|_| arg).collect::<Vec<_>>().join(",") };
    if !pkgs.is_empty() {
        sput("global", "angle_gl_driver_selection_pkgs", &pkgs);
        sput("global", "angle_gl_driver_selection_values", &vals);
    } else {
        sdel("global", "angle_gl_driver_selection_pkgs");
        sdel("global", "angle_gl_driver_selection_values");
    }
    maint::angle_compose("");
    "OK".into()
}

pub fn gfx_safe() {
    let _ = maint::angle_app(&["clear".into()]);
    let _ = gfx_angle("default");
    let _ = gfx_driver("default");
    let _ = gfx_scale(&["100".to_string()]);
    glog("render AMAN: ANGLE/driver/skala dikembalikan ke bawaan (game crash berulang)");
}

pub fn gfx_apply_all() {
    let mut s = cfgv("GFX_SCALE");
    if s.is_empty() {
        s = "100".into();
    }
    let gs = read(&dpath("games.txt"));
    for p in gs.split_whitespace() {
        let ov = cfgv(&format!("GFXS_{}", p));
        let v = if ov.is_empty() { s.clone() } else { ov };
        if v != "100" {
            if let Ok(vn) = v.parse::<i64>() {
                gfx_scale_one(p, vn);
            }
        }
    }
    let d = cfgv("GFX_DRV");
    if !d.is_empty() && d != "default" {
        let _ = gfx_driver(&d);
    }
    let a = cfgv("GFX_ANGLE");
    if !a.is_empty() && a != "default" {
        let _ = gfx_angle(&a);
    }
    for p in gs.split_whitespace() {
        gm_apply(p);
    }
}

// ---------------------------------------------------------------------------
// Pekerjaan latar (hidden dispatcher)
// ---------------------------------------------------------------------------
pub fn hidden_job(args: &[String]) -> bool {
    let g = |i: usize| args.get(i).map(String::as_str).unwrap_or("");
    match g(0) {
        "__fl_warm" => fl_warm(g(1)),
        "__fl_on" => {
            let pid = parse_pid_opt(g(2));
            fl_on(g(1), pid);
        }
        "__gfx_apply_all" => gfx_apply_all(),
        "__preload_all" => preload_all(),
        "__preload_later" => {
            sleep_secs(20);
            preload(g(1));
        }
        "__tpin" => {
            if let Ok(pid) = g(1).parse::<i64>() {
                tpin(pid);
            }
        }
        "__fp_on" => fp_on(),
        "__fp_later" => fp_later(),
        "__gcam_on" => gcam_on(),
        "__gcall_on" => gcall_on(),
        "__rec_later" => {
            sleep_secs(8);
            bg(&["rec_run", g(1)]);
        }
        "__enter_post" => enter_post(g(1)),
        "__ui_restart_job" => ui_restart_job(g(1)),
        "__gp_reprofile" => {
            let _ = fs::remove_file(dpath("prof_on"));
            gp_enter(g(1));
        }
        _ => return false,
    }
    true
}
