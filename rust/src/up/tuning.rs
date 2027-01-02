//! Tweak performa/eco khusus node & setelan (port px*, perf_x*, eco_x*, perf_extra).
use super::mode;
use super::store::*;
use crate::util::{self, dpath};
use std::fs;

fn pxv_path() -> String {
    dpath("pxvals")
}
fn pxv2_path() -> String {
    dpath("pxvals2")
}
fn exv_path() -> String {
    dpath("exvals")
}

fn brk_cur(path: &str) -> String {
    let o = read(path);
    if let (Some(a), Some(b)) = (o.find('['), o.find(']')) {
        if a < b {
            return o[a + 1..b].to_string();
        }
    }
    o
}

fn pxw(node: &str, val: &str) {
    if !util::exists(node) {
        return;
    }
    let pxv = pxv_path();
    let pre = format!("{}|", node);
    if !has_line_with_prefix(&pxv, &pre) {
        let o = brk_cur(node);
        append_line(&pxv, &format!("{}|{}", node, o));
    }
    w(val, node);
}

pub fn perf_extra() {
    mkdir(&dpath(""));
    for q in glob("/sys/block/*/queue/scheduler") {
        if q.contains("/sys/block/loop")
            || q.contains("/sys/block/ram")
            || q.contains("/sys/block/zram")
            || q.contains("/sys/block/nbd")
        {
            continue;
        }
        let av = read(&q);
        let sc = pick(&av, &["none", "noop", "kyber", "mq-deadline", "deadline", "cfq"]);
        if !sc.is_empty() {
            pxw(&q, &sc);
        }
        let qd = q.trim_end_matches("/scheduler").to_string();
        pxw(&format!("{}/read_ahead_kb", qd), "1024");
        pxw(&format!("{}/nr_requests", qd), "256");
        if util::exists(&format!("{}/iostats", qd)) {
            pxw(&format!("{}/iostats", qd), "0");
        }
        if util::exists(&format!("{}/add_random", qd)) {
            pxw(&format!("{}/add_random", qd), "0");
        }
    }
    for p in mode::policies() {
        for g in glob(&format!("{}/*/", p)) {
            let g = g.trim_end_matches('/').to_string();
            for (n, v) in [
                ("up_rate_limit_us", "0"),
                ("down_rate_limit_us", "80000"),
                ("hispeed_load", "30"),
                ("rate_limit_us", "0"),
            ] {
                let f = format!("{}/{}", g, n);
                if util::exists(&f) {
                    pxw(&f, v);
                }
            }
        }
    }
    if util::exists("/proc/sys/vm/swappiness") {
        pxw("/proc/sys/vm/swappiness", "5");
    }
    for (n, v) in [
        ("/proc/sys/vm/vfs_cache_pressure", "40"),
        ("/proc/sys/vm/dirty_ratio", "30"),
        ("/proc/sys/vm/dirty_background_ratio", "5"),
        ("/proc/sys/vm/page-cluster", "0"),
        ("/proc/sys/vm/compaction_proactiveness", "0"),
        ("/proc/sys/vm/stat_interval", "120"),
        ("/proc/sys/kernel/sched_energy_aware", "0"),
        ("/proc/sys/kernel/sched_autogroup_enabled", "0"),
        ("/proc/sys/kernel/sched_child_runs_first", "0"),
        ("/proc/sys/kernel/sched_migration_cost_ns", "5000000"),
        ("/proc/sys/kernel/sched_util_clamp_min", "40"),
        ("/proc/sys/kernel/sched_util_clamp_min_rt_default", "30"),
        ("/sys/module/workqueue/parameters/power_efficient", "N"),
    ] {
        pxw(n, v);
    }
    if let Some(gpu) = mode::gpu_dir() {
        let pi = format!("{}/polling_interval", gpu);
        if util::exists(&pi) {
            pxw(&pi, "5");
        }
        for d in glob("/sys/class/devfreq/*/device") {
            pxw(&format!("{}/dvfs_period", d), "50");
            pxw(&format!("{}/js_scheduling_period", d), "50");
            pxw(&format!("{}/autosuspend_delay_ms", d), "0");
            if util::exists(&format!("{}/power_policy", d)) {
                pxw(&format!("{}/power_policy", d), "always_on");
            }
            for n in ["job_timeout_reset", "soft_job_timeout", "reset_timeout"] {
                pxw(&format!("{}/{}", d, n), "100000");
            }
        }
    }
    for c in glob("/sys/devices/system/cpu/cpu[1-9]*/online") {
        if read(&c) == "0" {
            pxw(&c, "1");
        }
    }
    if cfgv("F_perfx") != "off" {
        perf_x();
    }
    mode::cpu_wd_sync();
}

// ---------------------------------------------------------------------------
// perf_x: node PXV2
// ---------------------------------------------------------------------------
fn px2(node: &str, val: &str) {
    if !util::exists(node) {
        return;
    }
    let pxv = pxv2_path();
    if !has_line_with_prefix(&pxv, &format!("{}|", node)) {
        append_line(&pxv, &format!("{}|{}", node, read(node)));
    }
    w(val, node);
}

fn px3(node: &str, val: &str) {
    if !read(node).is_empty() {
        px2(node, val);
    }
}

fn px4(node: &str, val: &str) {
    let o = read(node);
    if !is_int(&o) {
        return;
    }
    px2(node, val);
}

fn px5(node: &str, val: &str) {
    if !util::exists(node) {
        return;
    }
    let cur = read(node);
    let hit = cur.split_whitespace().any(|x| x == val) || cur.contains(&format!("[{}]", val));
    if !hit {
        return;
    }
    let pxv = pxv2_path();
    if !has_line_with_prefix(&pxv, &format!("{}|", node)) {
        append_line(&pxv, &format!("{}|{}", node, brk_cur(node)));
    }
    w(val, node);
}

pub fn perf_x() {
    mkdir(&dpath(""));
    px2("/proc/sys/kernel/sched_energy_aware", "0");
    px2("/dev/cpuctl/top-app/cpu.uclamp.min", "85.00");
    px2("/dev/cpuctl/top-app/cpu.uclamp.latency_sensitive", "1");
    for q in glob("/sys/block/sd[a-z]/queue")
        .into_iter()
        .chain(glob("/sys/block/mmcblk[0-9]/queue"))
    {
        if !util::exists(&q) {
            continue;
        }
        px2(&format!("{}/read_ahead_kb", q), "1024");
        px2(&format!("{}/iostats", q), "0");
        px2(&format!("{}/add_random", q), "0");
        px2(&format!("{}/rq_affinity", q), "2");
    }
    px2("/proc/sys/vm/page-cluster", "0");
    px3("/proc/sys/kernel/sched_boost", "1");
    px3("/proc/sys/kernel/sched_autogroup_enabled", "0");
    px4("/proc/sys/kernel/sched_rr_timeslice_ms", "1");
    px4("/proc/sys/kernel/sched_latency_ns", "1000000");
    px4("/proc/sys/kernel/sched_min_granularity_ns", "50000");
    px4("/proc/sys/kernel/sched_wakeup_granularity_ns", "500000");
    px4("/proc/sys/kernel/sched_nr_migrate", "64");
    px4("/proc/sys/kernel/sched_tunable_scaling", "0");
    px3("/dev/stune/top-app/schedtune.boost", "100");
    px3("/dev/stune/top-app/schedtune.prefer_idle", "1");
    px3("/dev/stune/foreground/schedtune.boost", "60");
    px3("/dev/stune/foreground/schedtune.prefer_idle", "1");
    px3("/dev/stune/background/schedtune.boost", "0");
    px3("/dev/stune/system-background/schedtune.boost", "0");
    px3("/dev/stune/rt/schedtune.boost", "20");
    for st in glob("/dev/stune/*/schedtune.sched_boost_enabled")
        .into_iter()
        .chain(glob("/dev/stune/*/schedtune.sched_boost_no_override"))
    {
        px3(&st, "1");
    }
    if cfgv("PERF_GPUFORCE") != "off" {
        for k in ["force_clk_on", "force_bus_on", "force_no_nap", "force_rail_on", "force_irq_on"] {
            px3(&format!("/sys/class/kgsl/kgsl-3d0/{}", k), "1");
        }
        px3("/sys/class/kgsl/kgsl-3d0/bus_split", "0");
        px4("/sys/class/kgsl/kgsl-3d0/idle_timer", "0");
        px3("/sys/class/kgsl/kgsl-3d0/no_pwrlevel", "1");
        px3("/sys/class/kgsl/kgsl-3d0/throttling", "0");
        px5("/sys/class/kgsl/kgsl-3d0/pwrscale", "disable");
        px4("/sys/class/kgsl/kgsl-3d0/max_pwrlevel", "0");
        px4("/sys/class/kgsl/kgsl-3d0/min_pwrlevel", "0");
        px4("/sys/class/kgsl/kgsl-3d0/thermal_pwrlevel", "0");
    }
    if cfgv("PERF_IRQ") != "off" {
        if let Some(lp) = mode::policies().last().cloned() {
            let mut m: i64 = 0;
            for c in parse_nums(&read(&format!("{}/related_cpus", lp))) {
                m |= 1i64 << c;
            }
            if m > 0 {
                let ints = read("/proc/interrupts");
                for l in ints.lines() {
                    let ll = l.to_ascii_lowercase();
                    if !["touch", "goodix", "fts", "synaptics", "novatek", "nvt", "himax", "ilitek", "cyttsp"]
                        .iter()
                        .any(|k| ll.contains(k))
                    {
                        continue;
                    }
                    let irq = l.split_whitespace().next().unwrap_or("").trim_end_matches(':');
                    if !irq.is_empty() && is_num(irq) {
                        px3(&format!("/proc/irq/{}/smp_affinity", irq), &format!("{:x}", m));
                    }
                }
            }
        }
    }
    let allc = read("/sys/devices/system/cpu/possible");
    if !allc.is_empty() {
        for g in ["top-app", "foreground"] {
            px3(&format!("/dev/cpuset/{}/cpus", g), &allc);
        }
    }
    if cfgv("PERF_IDLE") == "on" {
        for st in glob("/sys/devices/system/cpu/cpu[0-9]*/cpuidle/state[1-9]*/disable") {
            px2(&st, "1");
        }
    }
    perf_x_mtk();
    perf_x_boost();
}

fn perf_x_mtk() {
    if let Some(dv) = glob("/sys/class/devfreq/*dvfsrc*").into_iter().next() {
        let av = read(&format!("{}/available_governors", dv));
        if av.split_whitespace().any(|x| x == "performance") {
            px3(&format!("{}/governor", dv), "performance");
        }
    }
    if cfgv("PERF_VCORE") != "off" {
        px4("/sys/kernel/helio-dvfsrc/dvfsrc_force_vcore_dvfs_opp", "0");
    }
    px4("/proc/cpufreq/cpufreq_cci_mode", "1");
    px4("/proc/perfmgr/syslimiter/syslimiter_force_disable", "1");
    px4("/proc/ppm/enabled", "0");
    px4("/proc/ppm/policy_status", "0");
    for pp in glob("/proc/ppm/policy/*") {
        if util::exists(&pp) {
            px4(&pp, "0");
        }
    }
    px4("/sys/module/mtk_fpsgo/parameters/boost_ta", "1");
    px4("/sys/module/mtk_fpsgo/parameters/cfp_onoff", "0");
    px4("/sys/module/mtk_fpsgo/parameters/gcc_enable", "0");
    px4("/sys/module/ged/parameters/gpu_cust_boost_freq", "0");
    px4("/sys/module/ged/parameters/ged_boost_enable", "1");
    px4("/sys/module/ged/parameters/boost_gpu_enable", "1");
    px4("/sys/module/ged/parameters/enable_gpu_boost", "1");
    px4("/sys/kernel/ged/hal/gpu_boost_level", "0");
    for t in glob("/sys/devices/virtual/thermal/thermal_message/*")
        .into_iter()
        .chain(glob("/proc/driver/thermal/*limit*"))
    {
        if util::exists(&t) && t.contains("limit") {
            px4(&t, "0");
        }
    }
    px5("/sys/class/misc/mali0/device/power_policy", "always_on");
    px4("/proc/sys/vm/compaction_proactiveness", "0");
    px4("/proc/sys/vm/vfs_cache_pressure", "40");
    px4("/proc/sys/kernel/sched_migration_cost_ns", "5000000");
    perf_x_agg();
}

fn perf_x_agg() {
    px4("/proc/sys/kernel/sched_energy_aware", "0");
    px3("/sys/module/workqueue/parameters/power_efficient", "N");
    px3("/dev/cpuctl/top-app/cpu.uclamp.min", "85.00");
    px4("/dev/cpuctl/top-app/cpu.uclamp.latency_sensitive", "1");
    for q in glob("/sys/block/sd?/queue")
        .into_iter()
        .chain(glob("/sys/block/mmcblk?/queue"))
    {
        if !util::exists(&q) {
            continue;
        }
        px4(&format!("{}/iostats", q), "0");
        px4(&format!("{}/add_random", q), "0");
        px4(&format!("{}/rq_affinity", q), "2");
        px4(&format!("{}/read_ahead_kb", q), "1024");
    }
}

fn px_feat(name: &str) {
    if super::features::fstate(name) == "on" {
        return;
    }
    let _ = super::features::feat(name, "on");
    if super::features::fstate(name) == "on" {
        append_line(&dpath("pxfeat"), name);
    }
}

pub fn perf_x_boost() {
    let clean = dpath("pxclean");
    if !util::exists(&clean) {
        write_raw(&clean, "");
        let fg = super::game::game_fg();
        bg_delay(25, &["gclean", &fg]);
    }
    for f in ["touchboost", "wifilatency", "lessdbg", "smooth"] {
        px_feat(f);
    }
    if !util::exists(&dpath("pxfpm")) {
        if ok("cmd", &["power", "set-fixed-performance-mode-enabled", "true"]) {
            write_raw(&dpath("pxfpm"), "");
        }
    }
    perf_x_game();
}

pub fn perf_x_game() {
    let (pg, pd) = super::game::game_fgp();
    if pg.is_empty() {
        return;
    }
    write_force(&dpath("pxgame"), &pg);
    if pd > 0 {
        let pid = pd;
        let p = pid.to_string();
        let _ = cmd("renice", &["-n", "-20", "-p", &p]);
        let _ = cmd("ionice", &["-c", "1", "-n", "0", "-p", &p]);
        let _ = fs::write(format!("/proc/{}/oom_score_adj", pid), "-1000\n");
    }
}

pub fn perf_x_boost_off() {
    let pxf = dpath("pxfeat");
    if util::exists(&pxf) {
        for l in read(&pxf).lines() {
            if !l.is_empty() {
                let _ = super::features::feat(l, "off");
            }
        }
        let _ = fs::remove_file(&pxf);
    }
    if util::exists(&dpath("pxfpm")) {
        let _ = cmd("cmd", &["power", "set-fixed-performance-mode-enabled", "false"]);
        let _ = fs::remove_file(dpath("pxfpm"));
    }
    let _ = fs::remove_file(dpath("pxgame"));
    let _ = fs::remove_file(dpath("pxclean"));
}

pub fn perf_x_off() {
    perf_x_boost_off();
    let pxv = pxv2_path();
    if !util::exists(&pxv) {
        return;
    }
    for l in read(&pxv).lines() {
        if let Some((node, val)) = l.split_once('|') {
            if !node.is_empty() && util::exists(node) {
                w(val, node);
            }
        }
    }
    let _ = fs::remove_file(pxv);
}

pub fn perf_extra_off() {
    let cpuw = dpath("cpuw.pid");
    if util::exists(&cpuw) {
        if let Some(pid) = crate::util::read_i64(&cpuw) {
            if pid > 1 {
                crate::util::term_pid(pid);
            }
        }
        let _ = fs::remove_file(&cpuw);
    }
    perf_x_off();
    let pxv = pxv_path();
    if !util::exists(&pxv) {
        return;
    }
    for l in read(&pxv).lines() {
        if let Some((node, val)) = l.split_once('|') {
            if !node.is_empty() && util::exists(node) {
                w(val, node);
            }
        }
    }
    let _ = fs::remove_file(pxv);
}

// ---------------------------------------------------------------------------
// eco_x: node EXV
// ---------------------------------------------------------------------------
fn ex1(node: &str, val: &str) {
    if !util::exists(node) {
        return;
    }
    let exv = exv_path();
    if !has_line_with_prefix(&exv, &format!("{}|", node)) {
        append_line(&exv, &format!("{}|{}", node, read(node)));
    }
    w(val, node);
}

fn exs(ns: &str, key: &str, val: &str) {
    let exv = exv_path();
    if !has_line_with_prefix(&exv, &format!("set:{}|", key)) {
        let mut o = sget(ns, key);
        if o == "null" {
            o = "__null__".into();
        }
        append_line(&exv, &format!("set:{}|{}|{}", key, ns, o));
    }
    sput(ns, key, val);
}

fn ex4(node: &str, val: &str) {
    let o = read(node);
    if !is_int(&o) {
        return;
    }
    ex1(node, val);
}

fn ex5(node: &str, val: &str) {
    if !util::exists(node) {
        return;
    }
    let cur = read(node);
    let hit = cur.split_whitespace().any(|x| x == val) || cur.contains(&format!("[{}]", val));
    if !hit {
        return;
    }
    let exv = exv_path();
    if !has_line_with_prefix(&exv, &format!("{}|", node)) {
        append_line(&exv, &format!("{}|{}", node, brk_cur(node)));
    }
    w(val, node);
}

pub fn eco_x() {
    mkdir(&dpath(""));
    let mut first = true;
    for p in mode::policies() {
        if !util::exists(&p) {
            continue;
        }
        if first {
            first = false;
            continue;
        }
        let mut fr = read(&format!("{}/scaling_available_frequencies", p));
        let imax_s = read(&format!("{}/cpuinfo_max_freq", p));
        let imin_s = read(&format!("{}/cpuinfo_min_freq", p));
        if imax_s.is_empty() {
            continue;
        }
        if fr.trim().is_empty() {
            fr = format!("{} {}", imin_s, imax_s);
        }
        let imax = imax_s.trim().parse::<i64>().unwrap_or(0);
        let imin = imin_s.trim().parse::<i64>().unwrap_or(0);
        let frs = parse_nums(&fr);
        let t = imax * 45 / 100;
        let mut best: Option<i64> = None;
        for &f in &frs {
            if f >= t && best.map(|b| f < b).unwrap_or(true) {
                best = Some(f);
            }
        }
        let mut best = best.unwrap_or(imax);
        let ec = cap(imax * 60 / 100, &frs);
        if best > ec {
            best = ec;
        }
        mode::range(
            &format!("{}/scaling_min_freq", p),
            &format!("{}/scaling_max_freq", p),
            imin,
            best,
        );
    }
    for g in ["background", "system-background"] {
        ex1(&format!("/dev/cpuctl/{}/cpu.uclamp.max", g), "20.00");
    }
    ex1("/dev/cpuctl/foreground/cpu.uclamp.max", "40.00");
    for u in glob(&format!("{}/policy*/schedutil", CPU)) {
        ex1(&format!("{}/up_rate_limit_us", u), "2000");
        ex1(&format!("{}/down_rate_limit_us", u), "4000");
    }
    exs("global", "wifi_scan_always_enabled", "0");
    exs("global", "ble_scan_always_enabled", "0");
    if cfgv("ECO_BGCPU") != "off" {
        if let Some(lp) = mode::policies().first().cloned() {
            let lit: String = read(&format!("{}/related_cpus", lp))
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(",");
            if !lit.is_empty() {
                for g in ["background", "system-background"] {
                    ex1(&format!("/dev/cpuset/{}/cpus", g), &lit);
                }
            }
        }
    }
    ex1("/proc/sys/kernel/sched_energy_aware", "1");
    ex1("/sys/module/workqueue/parameters/power_efficient", "Y");
    ex1("/proc/sys/vm/dirty_writeback_centisecs", "2000");
    exs("global", "wifi_scan_throttle_enabled", "1");
    exs("global", "mobile_data_always_on", "0");
    exs("global", "cached_apps_freezer", "enabled");
    for p in mode::policies() {
        for g in glob(&format!("{}/*/", p)) {
            let g = g.trim_end_matches('/').to_string();
            for (n, v) in [
                ("up_rate_limit_us", "3000"),
                ("down_rate_limit_us", "2000"),
                ("hispeed_load", "90"),
                ("boost", "0"),
            ] {
                let f = format!("{}/{}", g, n);
                if util::exists(&f) {
                    ex1(&f, v);
                }
            }
        }
    }
    ex1("/dev/cpuctl/top-app/cpu.uclamp.min", "0");
    ex1("/dev/cpuctl/top-app/cpu.uclamp.latency_sensitive", "0");
    for b in [
        "/proc/sys/kernel/sched_boost",
        "/sys/module/cpu_boost/parameters/sched_boost_on_input",
        "/sys/devices/system/cpu/cpu_boost/sched_boost_on_input",
    ] {
        ex1(b, "0");
    }
    ex1("/proc/sys/vm/vfs_cache_pressure", "150");
    ex1("/proc/sys/vm/extra_free_kbytes", "16384");
    ex1("/proc/sys/kernel/sched_boost", "0");
    if let Some(gpu) = mode::gpu_dir() {
        let gavs = read(&format!("{}/available_governors", gpu));
        if gavs.split_whitespace().any(|x| x == "powersave") {
            w("powersave", &format!("{}/governor", gpu));
        } else if gavs.split_whitespace().any(|x| x == "simple_ondemand") {
            w("simple_ondemand", &format!("{}/governor", gpu));
        }
        let mut gt = 0i64;
        let mut gm = 0i64;
        let gfr = parse_nums(&read(&format!("{}/available_frequencies", gpu)));
        for &f in &gfr {
            if f > gt {
                gt = f;
            }
        }
        if gt > 0 {
            let gcap = gt * 45 / 100;
            for &f in &gfr {
                if f <= gcap && f > gm {
                    gm = f;
                }
            }
            if gm > 0 {
                w(&gm.to_string(), &format!("{}/max_freq", gpu));
            }
        }
    }
    eco_x_mtk();
}

fn eco_x_mtk() {
    if let Some(dv) = glob("/sys/class/devfreq/*dvfsrc*").into_iter().next() {
        let av = read(&format!("{}/available_governors", dv));
        if av.split_whitespace().any(|x| x == "powersave") {
            ex1(&format!("{}/governor", dv), "powersave");
        }
    }
    ex4("/proc/cpufreq/cpufreq_cci_mode", "0");
    ex5("/sys/class/misc/mali0/device/power_policy", "coarse_demand");
}

pub fn eco_x_off() {
    let exv = exv_path();
    if !util::exists(&exv) {
        return;
    }
    for l in read(&exv).lines() {
        let Some((node, val)) = l.split_once('|') else { continue };
        if let Some(k) = node.strip_prefix("set:") {
            let Some((ns, orig)) = val.split_once('|') else { continue };
            if orig != "__null__" && !orig.is_empty() {
                sput(ns, k, orig);
            } else {
                sdel(ns, k);
            }
        } else if !node.is_empty() && util::exists(node) {
            w(val, node);
        }
    }
    let _ = fs::remove_file(exv);
}

pub fn eco_ppm_off() {}
