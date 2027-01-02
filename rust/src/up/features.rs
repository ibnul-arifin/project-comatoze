//! Fitur sistem: F2FS, doze, BKT, dexopt, ZRAM, smooth, WiFi latency, GMS limit,
//! DNS, capability/probe, serta dispatcher fitur (feat/fstate/gofeat).
use super::display;
use super::mode;
use super::store::*;
use crate::util::{self, dpath};
use std::fs;

pub const FEATS: &str = "vlog perflite tweakpause headsup framepace f2fsgc gamefps gamethermal nothermal doze datasaver wifilatency bootapply dnd fastcharge autocut bypass gamebypass preload gamednd gameprofile gameclean touchboost perfx ecox lessdbg fpsgooff gmslimit aggrdoze hzlock120 hzforce bkt smooth fpsrec threadpin scrollboost chglock gamecam gamecall gpuoc netboost fastload bootanim";

// ---------------------------------------------------------------------------
// DNS
// ---------------------------------------------------------------------------
pub fn dns_host(key: &str) -> String {
    match key {
        "cloudflare" => "1dot1dot1dot1.cloudflare-dns.com",
        "google" => "dns.google",
        "adguard" => "dns.adguard.com",
        "adguard_fam" => "family.adguard-dns.com",
        "quad9" => "dns.quad9.net",
        "opendns" => "doh.opendns.com",
        _ => "",
    }
    .to_string()
}

pub fn dns_set(key: &str, custom: &str) -> String {
    match key {
        "default" => {
            sput("global", "private_dns_mode", "off");
            sdel("global", "private_dns_specifier");
        }
        "auto" => {
            sput("global", "private_dns_mode", "opportunistic");
            sdel("global", "private_dns_specifier");
        }
        "custom" => {
            if custom.is_empty() {
                return "ERR|hostname kosong".into();
            }
            sput("global", "private_dns_mode", "hostname");
            sput("global", "private_dns_specifier", custom);
        }
        k if !dns_host(k).is_empty() => {
            sput("global", "private_dns_mode", "hostname");
            sput("global", "private_dns_specifier", &dns_host(k));
        }
        _ => return "ERR|pilihan tidak dikenal".into(),
    }
    set_cfg("DNS", key);
    if key == "custom" {
        set_cfg("DNS_H", custom);
    }
    "OK".into()
}

// ---------------------------------------------------------------------------
// GMS limit
// ---------------------------------------------------------------------------
pub fn gms_limit(on: &str) {
    let is_on = on == "on";
    for op in ["RUN_IN_BACKGROUND", "RUN_ANY_IN_BACKGROUND", "WAKE_LOCK"] {
        let v = if is_on { "ignore" } else { "default" };
        let _ = cmd("cmd", &["appops", "set", "com.google.android.gms", op, v]);
    }
    if is_on {
        let _ = cmd("cmd", &["deviceidle", "sys-whitelist", "-com.google.android.gms"]);
        let _ = cmd("cmd", &["deviceidle", "whitelist", "-com.google.android.gms"]);
    } else {
        let _ = cmd("cmd", &["deviceidle", "sys-whitelist", "reset"]);
    }
    if is_on {
        let _ = cmd("am", &["set-standby-bucket", "com.google.android.gms", "restricted"]);
        let _ = cmd("am", &["set-standby-bucket", "com.google.android.gsf", "restricted"]);
    } else {
        let _ = cmd("am", &["set-standby-bucket", "com.google.android.gms", "active"]);
        let _ = cmd("am", &["set-standby-bucket", "com.google.android.gsf", "active"]);
    }
    let gmsa = "com.google.android.gms/com.google.android.gms.auth.managed.admin.DeviceAdminReceiver";
    let gmsm = "com.google.android.gms/com.google.android.gms.mdm.receivers.MdmDeviceAdminReceiver";
    let mut users: Vec<String> = Vec::new();
    if let Ok(rd) = fs::read_dir("/data/user") {
        for e in rd.flatten() {
            users.push(e.file_name().to_string_lossy().into_owned());
        }
    }
    users.sort();
    for u in users {
        for pk in ["com.google.android.gms", "com.google.android.ims"] {
            for op in ["BOOT_COMPLETED", "AUTO_START", "WRITE_SETTINGS"] {
                let v = if is_on { "ignore" } else { "default" };
                let _ = cmd("cmd", &["appops", "set", "--user", &u, pk, op, v]);
            }
        }
        if is_on {
            let _ = cmd("pm", &["disable", "--user", &u, gmsa]);
            let _ = cmd("pm", &["disable", "--user", &u, gmsm]);
        } else {
            let _ = cmd("pm", &["enable", "--user", &u, gmsa]);
            let _ = cmd("pm", &["enable", "--user", &u, gmsm]);
        }
    }
}

// ---------------------------------------------------------------------------
// F2FS
// ---------------------------------------------------------------------------
fn f2fs_dirs() -> Vec<String> {
    glob("/sys/fs/f2fs/*")
        .into_iter()
        .filter(|d| writable(&format!("{}/gc_urgent", d)))
        .collect()
}

fn f2fs_free() -> i64 {
    let mut t = 0i64;
    for d in f2fs_dirs() {
        let f = read_first(&format!("{}/free_segments", d));
        t += f.parse::<i64>().unwrap_or(0);
    }
    t
}

pub fn f2fs_gc_run() -> String {
    if util::exists(&dpath("ingame")) {
        return "ERR|sedang main game".into();
    }
    let dirs = f2fs_dirs();
    if dirs.is_empty() {
        return "ERR|node F2FS tidak ada".into();
    }
    let runf = dpath("f2fs.run");
    if pid_alive_file(&runf) {
        return "ERR|GC sedang berjalan".into();
    }
    write_force(&runf, &std::process::id().to_string());
    let b = f2fs_free();
    let mut l = b;
    let mut n = 0;
    let f2s = dpath("f2fs.sleep");
    let _ = fs::remove_file(&f2s);
    for d in &dirs {
        let so = read_first(&format!("{}/gc_urgent_sleep_time", d));
        append_line(&f2s, &format!("{}|{}", d, so));
        let _ = w("50", &format!("{}/gc_urgent_sleep_time", d));
        let _ = w("1", &format!("{}/gc_urgent", d));
    }
    let mut i = 0;
    while i < 24 {
        sleep_ms(5000);
        i += 1;
        let c = f2fs_free();
        if c <= l {
            n += 1;
        } else {
            n = 0;
        }
        l = c;
        if n >= 3 {
            break;
        }
        if util::exists(&dpath("ingame")) {
            break;
        }
    }
    for d in &dirs {
        let _ = w("0", &format!("{}/gc_urgent", d));
    }
    if util::exists(&f2s) {
        for l in read(&f2s).lines() {
            if let Some((d, v)) = l.split_once('|') {
                if !v.is_empty() {
                    let _ = w(v, &format!("{}/gc_urgent_sleep_time", d));
                }
            }
        }
        let _ = fs::remove_file(&f2s);
    }
    let _ = cmd("sm", &["fstrim"]);
    let _ = cmd("sm", &["idle-maint", "run"]);
    let after = f2fs_free();
    let _ = write_force(&dpath("f2fs.last"), &format!("{}|{}|{}", now_epoch(), b, after));
    let _ = fs::remove_file(&runf);
    format!("OK|{} -> {} segmen bebas", b, after)
}

fn now_epoch() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn backlight() -> Option<String> {
    if util::exists("/sys/class/leds/lcd-backlight/brightness") {
        return Some("/sys/class/leds/lcd-backlight/brightness".into());
    }
    for f in glob("/sys/class/backlight/*/brightness") {
        if fs::metadata(&f).map(|m| m.is_file()).unwrap_or(false) {
            return Some(f);
        }
    }
    None
}

pub fn f2fs_wd() {
    let wdf = dpath("f2fs.pid");
    write_force(&wdf, &std::process::id().to_string());
    let mut off = 0;
    let Some(bl) = backlight() else {
        let _ = fs::remove_file(&wdf);
        return;
    };
    loop {
        sleep_ms(60000);
        let b = read_first(&bl);
        if b == "0" {
            off += 1;
        } else {
            off = 0;
        }
        if off >= 2 {
            let now = now_epoch();
            let mut t = 0i64;
            let last = dpath("f2fs.last");
            if util::exists(&last) {
                t = read(&last).split('|').next().and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
            }
            let mut h = cfgv("F2FS_H");
            if h.is_empty() {
                h = "6".into();
            }
            let hh = h.parse::<i64>().unwrap_or(6);
            if now - t >= hh * 3600 {
                let _ = f2fs_gc_run();
            }
        }
    }
}

pub fn f2fs_sync(mode: &str) {
    let wdf = dpath("f2fs.pid");
    let alive = pid_alive_file(&wdf);
    if mode == "on" && !alive {
        bg(&["f2fs_wd"]);
    } else if mode != "on" && alive {
        kill_pidfile(&wdf);
    }
}

pub fn f2fs_status() -> String {
    let last = dpath("f2fs.last");
    let s = read(&last);
    let parts: Vec<&str> = s.split('|').collect();
    let l = parts.first().filter(|x| !x.is_empty()).copied().unwrap_or("0");
    let b = parts.get(1).filter(|x| !x.is_empty()).copied().unwrap_or("0");
    let a = parts.get(2).filter(|x| !x.is_empty()).copied().unwrap_or("0");
    format!("F2FS|{}|{}|{}|{}", f2fs_dirs().len(), l, b, a)
}

// ---------------------------------------------------------------------------
// Data saver
// ---------------------------------------------------------------------------
fn ds_uid(pkg: &str) -> String {
    let o = out("cmd", &["package", "list", "packages", "-U", pkg]);
    for l in o.lines() {
        if l.starts_with(&format!("package:{} ", pkg)) {
            if let Some(i) = l.find("uid:") {
                let rest = &l[i + 4..];
                let e = rest.find(' ').unwrap_or(rest.len());
                return rest[..e].to_string();
            }
        }
    }
    String::new()
}

pub fn ds_apply(on: &str) {
    let dsw = dpath("dswl");
    if on == "on" {
        let _ = cmd("cmd", &["netpolicy", "set", "restrict-background", "true"]);
        let mut pkgs: Vec<String> = vec!["com.comatoze".into(), "com.google.android.gms".into()];
        pkgs.extend(read(&dpath("games.txt")).split_whitespace().map(|s| s.to_string()));
        for p in pkgs {
            let u = ds_uid(&p);
            if u.is_empty() {
                continue;
            }
            let _ = cmd("cmd", &["netpolicy", "add", "restrict-background-whitelist", &u]);
            append_line(&dsw, &u);
        }
    } else {
        if util::exists(&dsw) {
            let mut us: Vec<String> = read(&dsw).split_whitespace().map(|s| s.to_string()).collect();
            us.sort();
            us.dedup();
            for u in us {
                let _ = cmd("cmd", &["netpolicy", "remove", "restrict-background-whitelist", &u]);
            }
        }
        let _ = fs::remove_file(&dsw);
        let _ = cmd("cmd", &["netpolicy", "set", "restrict-background", "false"]);
    }
}

// ---------------------------------------------------------------------------
// Doze tune & auto doze
// ---------------------------------------------------------------------------
const IDLE_CONST: &str = "light_after_inactive_to=10000,light_pre_idle_to=10000,light_idle_to=60000,light_idle_factor=2.0,light_max_idle_to=900000,inactive_to=30000,sensing_to=0,locating_to=0,motion_inactive_to=0,idle_after_inactive_to=0,idle_pending_to=30000,max_idle_pending_to=60000,idle_pending_factor=2.0,idle_to=1800000,max_idle_to=21600000,idle_factor=2.0,min_time_to_alert=30000";

pub fn doze_tune(on: &str) {
    let dzc = dpath("doze_const");
    if on == "on" {
        if !util::exists(&dzc) {
            let o = out_trim("settings", &["get", "global", "device_idle_constants"]);
            let v = if o.is_empty() { "null".to_string() } else { o };
            write_force(&dzc, &v);
        }
        let _ = cmd("dumpsys", &["deviceidle", "enable", "all"]);
        let _ = cmd("settings", &["put", "global", "device_idle_constants", IDLE_CONST]);
    } else {
        if util::exists(&dzc) {
            let o = read(&dzc);
            if o == "null" || o.is_empty() {
                let _ = cmd("settings", &["delete", "global", "device_idle_constants"]);
            } else {
                let _ = cmd("settings", &["put", "global", "device_idle_constants", &o]);
            }
            let _ = fs::remove_file(&dzc);
        }
        let _ = cmd("dumpsys", &["deviceidle", "disable", "all"]);
    }
}

pub fn adoze_wd() {
    let adz = dpath("adoze.pid");
    write_force(&adz, &std::process::id().to_string());
    let mut off = 0;
    let mut forced = false;
    let Some(bl) = backlight() else {
        let _ = fs::remove_file(&adz);
        return;
    };
    loop {
        let b = read_first(&bl);
        if b == "0" {
            off += 1;
        } else {
            off = 0;
        }
        if off >= 2 && !forced {
            let _ = super::maint::ram_purge("light");
            let _ = cmd("dumpsys", &["deviceidle", "force-idle"]);
            forced = true;
        } else if off == 0 && forced {
            let _ = cmd("dumpsys", &["deviceidle", "unforce"]);
            forced = false;
        }
        sleep_ms(2000);
    }
}

pub fn adoze_sync(mode: &str) {
    let adz = dpath("adoze.pid");
    let alive = pid_alive_file(&adz);
    if mode == "on" && !alive {
        bg(&["adoze_wd"]);
    } else if mode != "on" && alive {
        kill_pidfile(&adz);
        let _ = cmd("dumpsys", &["deviceidle", "unforce"]);
    }
}

// ---------------------------------------------------------------------------
// BKT (kernel tunables)
// ---------------------------------------------------------------------------
fn bk_wr(node: &str, val: &str) {
    if !writable(node) {
        return;
    }
    let nodes = dpath("bkt.nodes");
    if has_line_with_prefix(&nodes, &format!("{}|", node)) {
        let _ = fs::write(node, format!("{}\n", val));
        return;
    }
    let o = read(node);
    if o.is_empty() {
        return;
    }
    let _ = fs::write(node, format!("{}\n", val));
    let after = read(node);
    append_line(&nodes, &format!("{}|{}|{}", node, o, after));
}

fn bk_sf(feat: &str, on: bool) {
    let sff = "/sys/kernel/debug/sched_features";
    if !writable(sff) {
        return;
    }
    let cur = format!(" {} ", read(sff).replace('\n', " "));
    let st = if cur.contains(&format!(" {} ", feat)) {
        "on"
    } else if cur.contains(&format!(" NO_{} ", feat)) {
        "off"
    } else {
        return;
    };
    let sffile = dpath("bkt.sf");
    if !has_line_with_prefix(&sffile, &format!("{}|", feat)) {
        append_line(&sffile, &format!("{}|{}", feat, st));
    }
    let _ = fs::write(sff, format!("{}\n", if on { feat.to_string() } else { format!("NO_{}", feat) }));
}

pub fn bkt_on() {
    mkdir(&dpath(""));
    let mt = crate::sys::meminfo_kb("MemTotal");
    let big = mt > 4_000_000;
    let k = "/proc/sys/kernel";
    let v = "/proc/sys/vm";
    for (n, val) in [
        ("perf_cpu_time_max_percent", "3"),
        ("sched_autogroup_enabled", "1"),
        ("sched_child_runs_first", "1"),
        ("sched_tunable_scaling", "0"),
        ("sched_latency_ns", "2000000"),
        ("sched_min_granularity_ns", "75000"),
        ("sched_wakeup_granularity_ns", "1000000"),
        ("sched_migration_cost_ns", "5000000"),
        ("sched_nr_migrate", "128"),
        ("sched_schedstats", "0"),
        ("sched_rr_timeslice_ms", "5"),
        ("hung_task_timeout_secs", "0"),
        ("watchdog", "0"),
        ("printk_devkmsg", "off"),
    ] {
        bk_wr(&format!("{}/{}", k, n), val);
    }
    bk_sf("NEXT_BUDDY", true);
    bk_sf("TTWU_QUEUE", true);
    bk_sf("HRTICK", false);
    bk_sf("WAKEUP_PREEMPTION", true);
    for (n, val) in [
        ("dirty_expire_centisecs", "2000"),
        ("dirty_writeback_centisecs", "1500"),
        ("page-cluster", "0"),
        ("stat_interval", "10"),
        ("overcommit_ratio", "80"),
        ("extra_free_kbytes", "20480"),
        ("watermark_scale_factor", "30"),
        ("compaction_proactiveness", "0"),
        ("oom_dump_tasks", "0"),
    ] {
        bk_wr(&format!("{}/{}", v, n), val);
    }
    if big {
        bk_wr(&format!("{}/dirty_background_ratio", v), "5");
        bk_wr(&format!("{}/dirty_ratio", v), "15");
        bk_wr(&format!("{}/vfs_cache_pressure", v), "40");
    } else {
        bk_wr(&format!("{}/dirty_background_ratio", v), "10");
        bk_wr(&format!("{}/dirty_ratio", v), "25");
        bk_wr(&format!("{}/vfs_cache_pressure", v), "60");
    }
    let avail = read("/proc/sys/net/ipv4/tcp_available_congestion_control");
    if avail.split_whitespace().any(|x| x == "bbr") {
        bk_wr("/proc/sys/net/ipv4/tcp_congestion_control", "bbr");
    }
    for (n, val) in [
        ("tcp_fastopen", "3"),
        ("tcp_slow_start_after_idle", "0"),
        ("tcp_low_latency", "1"),
        ("tcp_no_metrics_save", "1"),
        ("tcp_timestamps", "0"),
        ("tcp_mtu_probing", "1"),
        ("tcp_init_cwnd", "10"),
        ("tcp_keepalive_time", "30"),
        ("tcp_keepalive_intvl", "5"),
        ("tcp_keepalive_probes", "3"),
        ("tcp_retrans_collapse", "0"),
        ("tcp_notsent_lowat", "-1"),
        ("tcp_early_retrans", "3"),
        ("tcp_frto", "0"),
        ("tcp_tw_reuse", "1"),
        ("tcp_fin_timeout", "15"),
    ] {
        bk_wr(&format!("/proc/sys/net/ipv4/{}", n), val);
    }
    bk_wr(&format!("{}/swappiness", v), "180");
    bk_wr(&format!("{}/vfs_cache_pressure", v), "50");
    bk_wr(&format!("{}/min_free_kbytes", v), &(mt / 100).to_string());
    bk_wr(&format!("{}/watermark_boost_factor", v), "15000");
    bk_wr(&format!("{}/sched_util_clamp_min", k), "20");
    bk_wr(&format!("{}/sched_util_clamp_min_rt_default", k), "10");
    bk_wr(&format!("{}/sched_util_clamp_max", k), "1024");
    bk_wr(&format!("{}/sched_wakeup_granularity_ns", k), "250000");
}

pub fn bkt_off() {
    let nodes = dpath("bkt.nodes");
    if util::exists(&nodes) {
        for l in read(&nodes).lines() {
            let mut it = l.splitn(3, '|');
            let p = it.next().unwrap_or("");
            let v = it.next().unwrap_or("");
            let s = it.next().unwrap_or("");
            if p.is_empty() || v.is_empty() || !writable(p) {
                continue;
            }
            if p.starts_with("/proc/") && v != "0" && v != "1" {
                continue;
            }
            if s.is_empty() || read(p) == s {
                let _ = fs::write(p, format!("{}\n", v));
            }
        }
        let _ = fs::remove_file(&nodes);
    }
    let sff = "/sys/kernel/debug/sched_features";
    let sffile = dpath("bkt.sf");
    if util::exists(&sffile) && writable(sff) {
        for l in read(&sffile).lines() {
            let Some((n, st)) = l.split_once('|') else { continue };
            let val = if st == "on" { n.to_string() } else { format!("NO_{}", n) };
            let _ = fs::write(sff, format!("{}\n", val));
        }
    }
    let _ = fs::remove_file(&sffile);
}

// ---------------------------------------------------------------------------
// Dexopt
// ---------------------------------------------------------------------------
pub fn dexopt_start(mode: &str) -> String {
    mkdir(&dpath(""));
    let dxs = dpath("dexopt");
    if pid_alive_file(&format!("{}.pid", dxs)) {
        return "ERR|Optimasi sedang berjalan".into();
    }
    if !matches!(mode, "apps" | "games" | "reset") {
        return "ERR|mode tidak dikenal".into();
    }
    let st = read(&format!("{}/capacity", BAT));
    let bs = read(&format!("{}/status", BAT));
    if bs != "Charging" && bs != "Full" {
        if let Ok(v) = st.trim().parse::<i64>() {
            if v < 30 {
                return "ERR|Baterai di bawah 30% - colok charger dulu".into();
            }
        }
    }
    if mode == "games" {
        let g = dpath("games.txt");
        if fs::metadata(&g).map(|m| m.len() > 0).unwrap_or(false) == false {
            return "ERR|Daftar game masih kosong".into();
        }
    }
    let _ = fs::remove_file(format!("{}.stop", dxs));
    let _ = write_force(&format!("{}.state", dxs), &format!("running|{}|0|0|", mode));
    bgx(&["dexopt_run", mode]);
    "OK".into()
}

pub fn dexopt_run(mode: &str) {
    let dxs = dpath("dexopt");
    write_force(&format!("{}.pid", dxs), &std::process::id().to_string());
    let _ = cmd("renice", &["-n", "10", "-p", &std::process::id().to_string()]);
    let (list, flt): (Vec<String>, &str) = match mode {
        "games" => (read(&dpath("games.txt")).split_whitespace().map(|s| s.to_string()).collect(), "speed"),
        "reset" => {
            let l = out("cmd", &["package", "list", "packages", "-3"])
                .lines()
                .map(|x| x.trim_start_matches("package:").to_string())
                .collect();
            (l, "reset")
        }
        _ => {
            let l = out("cmd", &["package", "list", "packages", "-3"])
                .lines()
                .map(|x| x.trim_start_matches("package:").to_string())
                .collect();
            (l, "speed")
        }
    };
    let list: Vec<String> = list.into_iter().filter(|s| !s.is_empty()).collect();
    let total = list.len();
    let _ = write_force(&format!("{}.state", dxs), &format!("running|{}|0|{}|", mode, total));
    let mut n = 0usize;
    for p in &list {
        if util::exists(&format!("{}.stop", dxs)) {
            break;
        }
        let _ = write_force(&format!("{}.state", dxs), &format!("running|{}|{}|{}|{}", mode, n, total, p));
        if flt == "reset" {
            let _ = cmd("cmd", &["package", "compile", "--reset", p]);
        } else {
            let _ = cmd("cmd", &["package", "compile", "-m", flt, p]);
        }
        n += 1;
    }
    let s = if util::exists(&format!("{}.stop", dxs)) { "stopped" } else { "done" };
    let _ = write_force(&format!("{}.state", dxs), &format!("{}|{}|{}|{}|", s, mode, n, total));
    let _ = fs::remove_file(format!("{}.pid", dxs));
    let _ = fs::remove_file(format!("{}.stop", dxs));
}

pub fn dexopt_stop() -> String {
    let dxs = dpath("dexopt");
    if pid_alive_file(&format!("{}.pid", dxs)) {
        touch(&format!("{}.stop", dxs));
    }
    "OK".into()
}

pub fn dexopt_status() -> String {
    let dxs = dpath("dexopt");
    let mut st = read(&format!("{}.state", dxs));
    if st.is_empty() {
        st = "idle||0|0|".into();
    }
    if st.starts_with("running") {
        if !pid_alive_file(&format!("{}.pid", dxs)) {
            st = format!("stopped|{}", st.strip_prefix("running|").unwrap_or(""));
        }
    }
    format!("DEXOPT|{}", st)
}

// ---------------------------------------------------------------------------
// ZRAM
// ---------------------------------------------------------------------------
const ZD: &str = "/sys/block/zram0";

fn zram_path(name: &str) -> String {
    dpath(name)
}

fn zram_ok() -> bool {
    util::exists(ZD) && util::exists("/dev/block/zram0") && writable(&format!("{}/disksize", ZD))
        && need("mkswap") && need("swapon") && need("swapoff")
}

fn zram_on() -> bool {
    read("/proc/swaps").contains("zram0")
}

fn zram_algo() -> String {
    let s = read(&format!("{}/comp_algorithm", ZD));
    if let (Some(a), Some(b)) = (s.find('['), s.find(']')) {
        if a < b {
            return s[a + 1..b].to_string();
        }
    }
    String::new()
}

fn zram_algos() -> String {
    read(&format!("{}/comp_algorithm", ZD)).replace(['[', ']'], "")
}

fn zram_cycle(bytes: &str, algo: &str, limit: &str) -> String {
    if zram_on() {
        let mut used_s = out("awk", &["{print $1}", &format!("{}/mm_stat", ZD)]);
        if used_s.trim().is_empty() {
            used_s = read(&format!("{}/orig_data_size", ZD));
        }
        let used: f64 = used_s.trim().parse().unwrap_or(0.0);
        let av = crate::sys::meminfo_kb("MemAvailable") as f64;
        if !(av * 1024.0 > used + 419_430_400.0) {
            return "ERR|RAM kosong kurang untuk mengganti ZRAM - tutup beberapa app lalu coba lagi".into();
        }
        let _ = cmd("swapoff", &["/dev/block/zram0"]);
        if zram_on() {
            return "ERR|swapoff gagal (swap masih terpakai)".into();
        }
    }
    let _ = write_force(&format!("{}/reset", ZD), "1");
    if util::exists(&format!("{}/mem_limit", ZD)) && writable(&format!("{}/mem_limit", ZD)) {
        let _ = write_force(&format!("{}/mem_limit", ZD), "0");
    }
    if !algo.is_empty() && algo != "-" {
        let _ = write_force(&format!("{}/comp_algorithm", ZD), algo);
    }
    if bytes != "0" {
        let _ = write_force(&format!("{}/disksize", ZD), bytes);
        let d = read(&format!("{}/disksize", ZD)).parse::<f64>().unwrap_or(0.0);
        if !(d > 0.0) {
            return "ERR|kernel menolak ukuran ZRAM ini".into();
        }
        if !limit.is_empty() && writable(&format!("{}/mem_limit", ZD)) {
            let _ = write_force(&format!("{}/mem_limit", ZD), limit);
        }
        let a = ok("mkswap", &["/dev/block/zram0"]);
        let b = ok("swapon", &["/dev/block/zram0"]);
        if !(a && b) || !zram_on() {
            return "ERR|swapon gagal".into();
        }
    }
    "OK".into()
}

pub fn zram_apply(preset: &str) -> String {
    if !zram_ok() {
        return "ERR|ZRAM tidak didukung kernel/ROM ini".into();
    }
    let mt = crate::sys::meminfo_kb("MemTotal");
    let zr = zram_path("zram");
    let orig = format!("{}.orig", zr);
    if !util::exists(&orig) {
        let on0 = if zram_on() { "1" } else { "0" };
        let swp = read("/proc/sys/vm/swappiness");
        let body = format!(
            "{}|{}|{}|{}",
            read(&format!("{}/disksize", ZD)),
            zram_algo(),
            swp,
            on0
        );
        write_force(&orig, &body);
    }
    let os = read(&orig);
    let op: Vec<&str> = os.splitn(4, '|').collect();
    let obytes = op.first().copied().unwrap_or("").to_string();
    let oalgo = op.get(1).copied().unwrap_or("").to_string();
    let oswp = op.get(2).copied().unwrap_or("").to_string();
    let on0 = op.get(3).copied().unwrap_or("0") == "1";
    let mut pct: Option<f64> = None;
    let mut prefer: Vec<&str> = Vec::new();
    let mut swp: Option<String> = None;
    match preset {
        "fast" => {
            pct = Some(100.0);
            prefer = vec!["lz4", "lzo-rle", "lzo"];
            swp = Some("60".into());
        }
        "multi" => {
            pct = Some(150.0);
            prefer = vec!["zstd", "lz4", "lzo-rle", "lzo"];
            swp = Some("100".into());
        }
        "off" => {
            if mt < 7_500_000 {
                return "ERR|ZRAM hanya boleh dimatikan di RAM 8 GB ke atas".into();
            }
            pct = Some(0.0);
            swp = Some(String::new());
        }
        "reset" => {
            swp = Some(oswp.clone());
        }
        p if p.starts_with("gb") && p.len() == 3 && p.as_bytes()[2].is_ascii_digit() => {
            let n = (p.as_bytes()[2] - b'0') as f64;
            if !(1..=6).contains(&(n as i32)) {
                return "ERR|preset tidak dikenal".into();
            }
            prefer = vec!["lz4", "lzo-rle", "lzo"];
            swp = Some("100".into());
            let bytes = (n * 1_073_741_824.0).round() as i64;
            if (bytes as f64) > (mt as f64) * 1024.0 * 2.0 {
                return format!(
                    "ERR|Ukuran {} GB melebihi 2x RAM perangkat ini, pilih yang lebih kecil",
                    p[2..].to_string()
                );
            }
            // ditangani di bawah
            let _ = bytes;
        }
        _ => return "ERR|preset tidak dikenal".into(),
    }
    let (bytes, algo, lim): (String, String, String) = if preset == "reset" {
        let bytes = if on0 { obytes.clone() } else { "0".into() };
        (bytes, oalgo.clone(), String::new())
    } else {
        let bytes = if preset.starts_with("gb") && preset.len() == 3 {
            let n = (preset.as_bytes()[2] - b'0') as f64;
            format!("{:.0}", n * 1_073_741_824.0)
        } else {
            format!("{:.0}", (mt as f64) * 1024.0 * pct.unwrap_or(0.0) / 100.0)
        };
        let mut algo = String::new();
        let av = zram_algos();
        for pr in &prefer {
            if av.split_whitespace().any(|x| x == *pr) {
                algo = pr.to_string();
                break;
            }
        }
        if algo.is_empty() {
            algo = "-".into();
        }
        let lim = if bytes != "0" {
            format!("{:.0}", (mt as f64) * 1024.0 * 50.0 / 100.0)
        } else {
            String::new()
        };
        (bytes, algo, lim)
    };
    let cur = read(&format!("{}/disksize", ZD));
    let r: String;
    if zram_on() && bytes != "0" && cur == bytes && (algo == "-" || zram_algo() == algo) {
        r = "OK".into();
    } else if !zram_on() && bytes == "0" {
        r = "OK".into();
    } else {
        r = zram_cycle(&bytes, &algo, &lim);
        if r != "OK" && on0 && !zram_on() {
            let _ = zram_cycle(&obytes, &oalgo, "");
        }
    }
    if r != "OK" {
        return r;
    }
    if let Some(s) = swp {
        if !s.is_empty() {
            let _ = write_force("/proc/sys/vm/swappiness", &s);
        }
    }
    if preset == "reset" {
        let _ = fs::remove_file(&orig);
    }
    "OK".into()
}

pub fn zram_start(preset: &str) -> String {
    if !zram_ok() {
        return "ERR|ZRAM tidak didukung kernel/ROM ini".into();
    }
    let okp = matches!(preset, "fast" | "multi" | "off" | "reset")
        || (preset.starts_with("gb") && preset.len() == 3 && preset.as_bytes()[2].is_ascii_digit() && (1..=6).contains(&(preset.as_bytes()[2] - b'0')));
    if !okp {
        return "ERR|preset tidak dikenal".into();
    }
    let zr = zram_path("zram");
    if pid_alive_file(&format!("{}.pid", zr)) {
        return "ERR|Sedang menerapkan, tunggu selesai".into();
    }
    mkdir(&dpath(""));
    let _ = write_force(&format!("{}.state", zr), &format!("applying|{}", preset));
    bgx(&["zram_run", preset]);
    "OK".into()
}

pub fn zram_run(preset: &str) {
    let zr = zram_path("zram");
    write_force(&format!("{}.pid", zr), &std::process::id().to_string());
    touch(&format!("{}.applying", zr));
    let r = zram_apply(preset);
    let _ = fs::remove_file(format!("{}.applying", zr));
    if r == "OK" {
        let _ = write_force(&format!("{}.state", zr), &format!("done|{}", preset));
        if preset == "reset" {
            set_cfg("ZRAM", "");
        } else {
            set_cfg("ZRAM", preset);
        }
    } else {
        let msg = r.strip_prefix("ERR|").unwrap_or(&r);
        let _ = write_force(&format!("{}.state", zr), &format!("error|{}|{}", preset, msg));
    }
    let _ = fs::remove_file(format!("{}.pid", zr));
}

pub fn zram_status() -> String {
    if !zram_ok() {
        return "ZRAM|no".into();
    }
    let mt = crate::sys::meminfo_kb("MemTotal");
    let dk: i64 = read(&format!("{}/disksize", ZD)).parse().unwrap_or(0);
    let disk = if zram_on() { dk / 1_048_576 } else { 0 };
    let used = {
        let s = read(&format!("{}/mm_stat", ZD));
        let f3 = s.split_whitespace().nth(2).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
        f3 / 1_048_576
    };
    let zr = zram_path("zram");
    let st = read(&format!("{}.state", zr));
    let mut sw = st.split('|').next().unwrap_or("").to_string();
    let mut msg = String::new();
    if sw == "applying" {
        if !pid_alive_file(&format!("{}.pid", zr)) {
            sw = "error".into();
            msg = "proses terhenti".into();
        }
    } else if sw == "error" {
        msg = st.rsplit('|').next().unwrap_or("").to_string();
    }
    format!(
        "ZRAM|yes|{}|{}|{}|{}|{}|{}|{}|{}|{}",
        mt / 1024,
        disk,
        zram_algo(),
        zram_algos(),
        read("/proc/sys/vm/swappiness"),
        cfgv("ZRAM"),
        used,
        sw,
        msg
    )
}

// ---------------------------------------------------------------------------
// Smooth (phantom process killer / freezer)
// ---------------------------------------------------------------------------
fn dcfg_get(ns: &str, key: &str) -> String {
    out_trim("device_config", &["get", ns, key])
}
fn dcfg_put(ns: &str, key: &str, val: &str) {
    let _ = cmd("device_config", &["put", ns, key, val]);
}
fn dcfg_del(ns: &str, key: &str) {
    let _ = cmd("device_config", &["delete", ns, key]);
}

pub fn smooth_on() {
    mkdir(&dpath(""));
    let sdk = getprop("ro.build.version.sdk").parse::<i64>().unwrap_or(0);
    if sdk < 31 {
        return;
    }
    let smd = dpath("smooth");
    if !has_line_with_prefix(&smd, "dc|") {
        append_line(&smd, &format!("dc|{}", dcfg_get("activity_manager", "max_phantom_processes")));
    }
    if !has_line_with_prefix(&smd, "st|") {
        append_line(&smd, &format!("st|{}", sget("global", "settings_enable_monitor_phantom_procs")));
    }
    if !has_line_with_prefix(&smd, "fz|") {
        append_line(&smd, &format!("fz|{}", sget_raw("global", "cached_apps_freezer")));
    }
    if !has_line_with_prefix(&smd, "nf|") {
        append_line(&smd, &format!("nf|{}", dcfg_get("activity_manager_native_boot", "use_freezer")));
    }
    if !has_line_with_prefix(&smd, "mc|") {
        append_line(&smd, &format!("mc|{}", dcfg_get("activity_manager", "max_cached_processes")));
    }
    dcfg_put("activity_manager", "max_phantom_processes", "2147483647");
    sput("global", "settings_enable_monitor_phantom_procs", "false");
    sput("global", "cached_apps_freezer", "disabled");
    dcfg_put("activity_manager_native_boot", "use_freezer", "false");
    dcfg_put("activity_manager", "max_cached_processes", "64");
}

pub fn smooth_off() {
    let smd = dpath("smooth");
    if !util::exists(&smd) {
        return;
    }
    for l in read(&smd).lines() {
        let Some((k, v)) = l.split_once('|') else { continue };
        match k {
            "dc" => {
                if v.is_empty() || v == "null" {
                    dcfg_del("activity_manager", "max_phantom_processes");
                } else {
                    dcfg_put("activity_manager", "max_phantom_processes", v);
                }
            }
            "st" => {
                if v.is_empty() || v == "null" {
                    sdel("global", "settings_enable_monitor_phantom_procs");
                } else {
                    sput("global", "settings_enable_monitor_phantom_procs", v);
                }
            }
            "fz" => {
                if v.is_empty() || v == "null" {
                    sdel("global", "cached_apps_freezer");
                } else {
                    sput("global", "cached_apps_freezer", v);
                }
            }
            "nf" => {
                if v.is_empty() || v == "null" {
                    dcfg_del("activity_manager_native_boot", "use_freezer");
                } else {
                    dcfg_put("activity_manager_native_boot", "use_freezer", v);
                }
            }
            "mc" => {
                if v.is_empty() || v == "null" {
                    dcfg_del("activity_manager", "max_cached_processes");
                } else {
                    dcfg_put("activity_manager", "max_cached_processes", v);
                }
            }
            _ => {}
        }
    }
    let _ = fs::remove_file(&smd);
}

// ---------------------------------------------------------------------------
// WiFi latency
// ---------------------------------------------------------------------------
pub fn wl_apply(on: &str) {
    if on == "on" {
        if cfgv("WLO_set") != "1" {
            set_cfg("WLO_ss", &sget_raw("global", "wifi_scan_always_enabled"));
            set_cfg("WLO_sp", &sget_raw("global", "wifi_sleep_policy"));
            set_cfg("WLO_set", "1");
        }
        sput("global", "wifi_scan_always_enabled", "0");
        sput("global", "wifi_sleep_policy", "2");
        let _ = cmd("cmd", &["wifi", "set-scan-always-available", "disabled"]);
        let _ = cmd("cmd", &["wifi", "set-scan-interval-enabled", "disabled"]);
        let _ = cmd("cmd", &["wifi", "set-channel-set-enabled", "disabled"]);
        sput("global", "wifi_powersave", "0");
        sput("global", "wifi_mbb", "0");
        sput("global", "wifi_scan_always_enabled", "0");
        sput("system", "wifi_power_save", "0");
    } else {
        if cfgv("WLO_set") != "1" {
            return;
        }
        let v = cfgv("WLO_ss");
        if v.is_empty() || v == "null" {
            sdel("global", "wifi_scan_always_enabled");
        } else {
            sput("global", "wifi_scan_always_enabled", &v);
        }
        let v = cfgv("WLO_sp");
        if v.is_empty() || v == "null" {
            sdel("global", "wifi_sleep_policy");
        } else {
            sput("global", "wifi_sleep_policy", &v);
        }
        sput("global", "wifi_powersave", "1");
        sput("global", "wifi_mbb", "1");
        set_cfg("WLO_set", "0");
    }
}

// ---------------------------------------------------------------------------
// Feat dispatcher
// ---------------------------------------------------------------------------
pub fn gofeat(name: &str, val: &str) {
    match name {
        "netboost" => {
            if val == "on" {
                super::maint::nb_on();
                touch(&dpath("nb_game"));
            } else {
                let _ = fs::remove_file(dpath("nb_game"));
                super::maint::nb_off();
            }
        }
        "touchboost" => {
            if val == "on" {
                super::touch::touch_on();
            } else {
                super::touch::touch_off();
            }
        }
        "wifilatency" => {
            let wm = if val == "on" { "enabled" } else { "disabled" };
            let _ = cmd("cmd", &["wifi", "force-hi-perf-mode", wm]);
            let _ = cmd("cmd", &["wifi", "force-low-latency-mode", wm]);
            wl_apply(val);
        }
        _ => {}
    }
}

pub fn feat(name: &str, val: &str) -> String {
    match name {
        "nothermal" => {
            if val == "on" {
                super::thermal::th_off();
                set_cfg("THERMAL", "off");
            } else {
                super::thermal::th_on();
                set_cfg("THERMAL", "on");
                if util::exists("/proc/driver/thermal/tzcpu") {
                    println!("NOTE|trip suhu legacy MTK baru normal setelah reboot");
                }
            }
            return String::new();
        }
        "scrollboost" => {
            if val == "on" {
                super::touch::scroll_on();
            } else {
                super::touch::scroll_off();
            }
        }
        "chglock" => {
            super::charging::chg_lock(val);
            return String::new();
        }
        "gpuoc" => {
            set_cfg("GPU_OC", val);
            if mode::curmode() == "perf" {
                mode::gpu_mode("perf");
            }
            return format!("OK|GPU Overclock {} (berlaku di mode Performa)", val);
        }
        "gamecam" => {
            set_cfg("F_gamecam", val);
            if val == "on" {
                if util::exists(&dpath("ingame")) {
                    super::game::gcam_on();
                }
            } else {
                super::game::gcam_off();
            }
            super::game::game_sync();
            return String::new();
        }
        "gamecall" => {
            set_cfg("F_gamecall", val);
            if val == "on" {
                if util::exists(&dpath("ingame")) {
                    super::game::gcall_on();
                }
            } else {
                super::game::gcall_off();
            }
            super::game::game_sync();
            return String::new();
        }
        "bkt" => {
            if val == "on" {
                bkt_on();
            } else {
                bkt_off();
            }
        }
        "smooth" => {
            if val == "on" {
                smooth_on();
            } else {
                smooth_off();
            }
        }
        "f2fsgc" => {
            set_cfg("F_f2fsgc", val);
            f2fs_sync(val);
            return String::new();
        }
        "fastload" => {
            set_cfg("F_fastload", val);
            if val != "on" {
                super::game::fl_off();
            }
            return String::new();
        }
        "bootanim" => {
            set_cfg("F_bootanim", val);
            if val == "on" {
                write_raw(&dpath("f_nobootanim"), "");
            } else {
                let _ = fs::remove_file(dpath("f_nobootanim"));
            }
            return format!("OK|Animasi boot {} (berlaku mulai reboot berikutnya)", val);
        }
        "netboost" | "wifilatency" | "touchboost" => {
            set_cfg(&format!("F_{}", name), val);
            if util::exists(&dpath("ingame")) {
                gofeat(name, val);
            }
            return String::new();
        }
        "gmslimit" => {
            set_cfg("F_gmslimit", val);
            gms_limit(val);
            return String::new();
        }
        "aggrdoze" => {
            set_cfg("F_aggrdoze", val);
            adoze_sync(val);
            return String::new();
        }
        "lessdbg" => {
            set_cfg("F_lessdbg", val);
            if val == "on" {
                super::maint::dbg_off();
            } else {
                super::maint::dbg_on();
            }
            return String::new();
        }
        "perfx" => {
            set_cfg("F_perfx", val);
            if val == "on" {
                if cfgv("F_ecox") != "off" {
                    set_cfg("F_ecox", "off");
                    if mode::curmode() == "eco" {
                        super::tuning::eco_x_off();
                        mode::cpu_mode("eco");
                    }
                }
                if mode::curmode() == "perf" {
                    super::tuning::perf_x();
                }
            } else if mode::curmode() == "perf" {
                super::tuning::perf_x_off();
            }
            return String::new();
        }
        "ecox" => {
            set_cfg("F_ecox", val);
            if val == "on" {
                if cfgv("F_perfx") != "off" {
                    set_cfg("F_perfx", "off");
                    if mode::curmode() == "perf" {
                        super::tuning::perf_x_off();
                    }
                }
                if mode::curmode() == "eco" {
                    super::tuning::eco_x();
                }
            } else if mode::curmode() == "eco" {
                super::tuning::eco_x_off();
                mode::cpu_mode("eco");
            }
            if mode::curmode() == "eco" {
                let cpuw = dpath("cpuw.pid");
                if util::exists(&cpuw) {
                    if let Some(pid) = crate::util::read_i64(&cpuw) {
                        if pid > 1 {
                            crate::util::term_pid(pid);
                        }
                    }
                    let _ = fs::remove_file(&cpuw);
                }
                mode::cpu_wd_sync();
            }
            return String::new();
        }
        "gamefps" => {
            if val == "on" {
                let r = display::gfps_on();
                if r.starts_with("ERR") {
                    return r;
                }
            } else {
                display::gfps_off();
            }
        }
        "fpsgooff" => {
            if display::fpsgo_alt() {
                set_cfg("F_fpsgooff", val);
                if val == "on" {
                    if util::exists(&dpath("ingame")) {
                        super::game::fp_on();
                    }
                } else if cfgv("F_framepace") != "on" {
                    super::game::fp_off();
                }
                super::game::game_sync();
                if val == "on" {
                    return "OK|FPSGO tidak ada di kernel ini, mode pengganti aktif saat game".into();
                }
                return String::new();
            }
            set_cfg("F_fpsgooff", val);
            if val != "on" {
                display::fpsgo_seal(false);
                display::fpsgo_x(false);
            }
            let res = display::fpsgo_set(val);
            match res {
                Ok(()) => {
                    let _ = fs::remove_file(dpath("fpsgo_ro"));
                    if val == "on" {
                        display::fpsgo_x(true);
                        display::fpsgo_seal(true);
                    }
                }
                Err(e) => {
                    if val == "on" {
                        touch(&dpath("fpsgo_ro"));
                        if util::exists(&dpath("ingame")) {
                            super::game::fp_on();
                        }
                        super::game::game_sync();
                        return "OK|FPSGO ditolak kernel, mode pengganti aktif saat game".into();
                    } else {
                        let msg0 = if e.is_empty() { "nilai ditimpa lagi oleh sistem".to_string() } else { e };
                        let clean: String = msg0.replace('|', "").replace('\n', " ");
                        let clean: String = clean.chars().take(90).collect();
                        let node = display::fpsgo_node();
                        let cur = if node.is_empty() { String::new() } else { read(&node) };
                        return format!("ERR|FPSGO tidak bisa diubah: {} [nilai sekarang: {}]", clean, cur);
                    }
                }
            }
            return String::new();
        }
        "dnd" => {
            let _ = cmd("cmd", &["notification", "set_dnd", if val == "on" { "priority" } else { "off" }]);
            return String::new();
        }
        "headsup" => {
            sput("global", "heads_up_notifications_enabled", if val == "on" { "0" } else { "1" });
            return String::new();
        }
        "gamebypass" => {
            set_cfg("F_gamebypass", val);
            super::charging::chg_sync();
            super::game::game_sync();
            return String::new();
        }
        "gamethermal" => {
            set_cfg("F_gamethermal", val);
            if val == "on" {
                if util::exists(&dpath("ingame")) {
                    super::game::gth_on();
                }
            } else {
                super::game::gth_off();
            }
            super::game::game_sync();
            return String::new();
        }
        "gameprofile" => {
            set_cfg("F_gameprofile", val);
            if val != "on" {
                super::game::gp_leave();
            }
            super::game::game_sync();
            return String::new();
        }
        "framepace" => {
            set_cfg("F_framepace", val);
            if val == "on" {
                if util::exists(&dpath("ingame")) {
                    super::game::fp_on();
                }
            } else {
                super::game::fp_off();
                if super::game::fp_want() && util::exists(&dpath("ingame")) {
                    super::game::fp_on();
                }
            }
            super::game::game_sync();
            return String::new();
        }
        "gameclean" | "threadpin" => {
            set_cfg(&format!("F_{}", name), val);
            super::game::game_sync();
            return String::new();
        }
        "fpsrec" => {
            set_cfg("F_fpsrec", val);
            super::game::game_sync();
            if val == "on" {
                super::game::rec_kick();
            }
            return String::new();
        }
        "fastcharge" | "autocut" | "bypass" => {
            set_cfg(&format!("F_{}", name), val);
            super::charging::chg_sync();
            return String::new();
        }
        "preload" | "gamednd" => {
            set_cfg(&format!("F_{}", name), val);
            super::game::game_sync();
            return String::new();
        }
        "doze" => {
            set_cfg("F_doze", val);
            doze_tune(val);
            return String::new();
        }
        "datasaver" => {
            set_cfg("F_datasaver", val);
            ds_apply(val);
            return String::new();
        }
        "bootapply" => {
            if val == "on" {
                let _ = fs::remove_file(dpath("skip"));
            } else {
                touch(&dpath("skip"));
            }
            return String::new();
        }
        "vlog" => {
            set_cfg("F_vlog", val);
            return format!("OK|log verbose {}", val);
        }
        "perflite" | "tweakpause" => {
            set_cfg(&format!("F_{}", name), val);
            let fm = mode::curmode();
            if matches!(fm.as_str(), "perf" | "plite" | "balance" | "eco") {
                mode::cpu_mode(&fm);
                mode::gpu_mode(&fm);
            }
            return format!("OK|{} {}", name, val);
        }
        "hzforce" => {
            let mut t = cfgv("RHZ");
            if t.is_empty() {
                t = display::rlist().last().map(|x| x.to_string()).unwrap_or_default();
            }
            if val == "on" {
                let idx = display::sf_idx(&t);
                if idx.is_none() {
                    return format!(
                        "ERR|daftar mode layar tidak terbaca atau {} Hz tidak ada di sana (lihat: probe)",
                        t
                    );
                }
                set_cfg("F_hzforce", "on");
                display::refresh_apply(&t);
                return format!("OK|mode SurfaceFlinger {} = {} Hz terkunci", idx.unwrap(), t);
            } else {
                set_cfg("F_hzforce", "off");
                display::sf_release();
                display::refresh_apply(&t);
                return String::new();
            }
        }
        "hzlock120" => {
            if val == "on" {
                if let Some(mx) = display::rlist().last() {
                    let mxs = mx.to_string();
                    sput("system", "min_refresh_rate", &format!("{}.0", mxs));
                    sput("system", "peak_refresh_rate", &format!("{}.0", mxs));
                    display::sf_force(&mxs);
                }
            } else {
                let t = cfgv("RHZ");
                if !t.is_empty() {
                    display::refresh_apply(&t);
                }
            }
            set_cfg("F_hzlock120", val);
            return String::new();
        }
        _ => return String::new(),
    }
    set_cfg(&format!("F_{}", name), val);
    String::new()
}

pub fn fstate(name: &str) -> String {
    match name {
        "nothermal" => if cfgv("THERMAL") == "off" { "on" } else { "off" }.into(),
        "fpsgooff" => {
            if display::fpsgo_alt() {
                let v = cfgv("F_fpsgooff");
                return if v.is_empty() { "off".into() } else { v };
            }
            let node = display::fpsgo_node();
            let v = if node.is_empty() { String::new() } else { read(&node) };
            if v == "0" { "on" } else { "off" }.into()
        }
        "netboost" => if cfgv("F_netboost") == "on" { "on" } else { "off" }.into(),
        "gamefps" => if getprop("debug.graphics.game_default_frame_rate.disabled") == "true" { "on" } else { "off" }.into(),
        "dnd" => {
            let z = sget("global", "zen_mode");
            if z.is_empty() || z == "0" || z == "null" { "off" } else { "on" }.into()
        }
        "headsup" => if sget("global", "heads_up_notifications_enabled") == "0" { "on" } else { "off" }.into(),
        "bootapply" => if util::exists(&dpath("skip")) { "off" } else { "on" }.into(),
        "doze" => {
            let v = cfgv("F_doze");
            if v.is_empty() { "on".into() } else { v }
        }
        "gpuoc" => if cfgv("GPU_OC") == "on" { "on" } else { "off" }.into(),
        "threadpin" => {
            let v = cfgv("F_threadpin");
            if v.is_empty() { "on".into() } else { v }
        }
        "fpsrec" => {
            let v = cfgv("F_fpsrec");
            if v.is_empty() { "on".into() } else { v }
        }
        "hzforce" => if display::hz_lock_on() { "on" } else { "off" }.into(),
        "perfx" => {
            let v = cfgv("F_perfx");
            if !v.is_empty() {
                v
            } else if mode::curmode() == "perf" {
                "on".into()
            } else {
                "off".into()
            }
        }
        "ecox" => {
            let v = cfgv("F_ecox");
            if !v.is_empty() {
                v
            } else if mode::curmode() == "eco" {
                "on".into()
            } else {
                "off".into()
            }
        }
        _ => {
            let v = cfgv(&format!("F_{}", name));
            if v.is_empty() { "off".into() } else { v }
        }
    }
}

// ---------------------------------------------------------------------------
// soc / gpu_type / caps
// ---------------------------------------------------------------------------
pub fn soc() -> String {
    let mut s = getprop("ro.soc.model");
    if s.is_empty() {
        s = getprop("ro.board.platform");
    }
    if s.is_empty() {
        s = getprop("ro.hardware");
    }
    s.trim().to_string()
}

pub fn gpu_type() -> String {
    if util::exists("/sys/class/kgsl/kgsl-3d0") {
        "adreno".into()
    } else if mode::gpu_dir().is_some() {
        "devfreq".into()
    } else if util::exists("/proc/gpufreq/gpufreq_opp_freq") {
        "mtk-gpufreq".into()
    } else {
        "none".into()
    }
}

pub fn caps() -> String {
    let mut o = Vec::new();
    o.push(format!("CAP|cpufreq|{}", if util::exists(CPU) { "yes" } else { "no" }));
    o.push(format!("CAP|gpu|{}", if gpu_type() != "none" { "yes" } else { "no" }));
    let th = glob("/sys/class/thermal/thermal_zone*/mode");
    o.push(format!("CAP|thermal|{}", if !th.is_empty() { "yes" } else { "no" }));
    o.join("\n")
}
