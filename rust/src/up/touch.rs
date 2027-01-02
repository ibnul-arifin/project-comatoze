//! Touch boost & scroll boost (port tb_*, touch_on/off, sc_*, scroll_on/off).
use super::mode;
use super::store::*;
use crate::util::{self, dpath};
use std::fs;

fn tb_wr(node: &str, val: &str) {
    if !writable(node) {
        return;
    }
    let nodes = dpath("touch.nodes");
    if has_line_with_prefix(&nodes, &format!("{}|", node)) {
        let _ = fs::write(node, format!("{}\n", val));
        return;
    }
    let o = read(node);
    let _ = fs::write(node, format!("{}\n", val));
    let after = read(node);
    append_line(&nodes, &format!("{}|{}|{}", node, o, after));
}

fn tb_set(ns: &str, key: &str, val: &str) {
    let sets = dpath("touch.sets");
    if !has_line_with_prefix(&sets, &format!("{}|{}|", ns, key)) {
        let mut o = sget(ns, key);
        if o == "null" {
            o = "__null__".into();
        }
        append_line(&sets, &format!("{}|{}|{}", ns, key, o));
    }
    sput(ns, key, val);
}

fn tb_rp(prop: &str, val: &str) {
    let props = dpath("touch.props");
    if !has_line_with_prefix(&props, &format!("{}|", prop)) {
        append_line(&props, &format!("{}|{}", prop, getprop(prop)));
    }
    if !ok("resetprop", &["-n", prop, val]) {
        let _ = cmd("setprop", &[prop, val]);
    }
}

fn tb_wrp(node: &str, val: &str) {
    let cur = read(node);
    if cur == "0" || cur == "1" {
        tb_wr(node, val);
    }
}

pub fn touch_on() {
    mkdir(&dpath(""));
    touch_off();
    for (p, v) in [
        ("debug.hwui.skip_empty_damage", "true"),
        ("debug.hwui.use_hint_manager", "true"),
        ("windowsmgr.max_events_per_sec", "300"),
        ("ro.min_pointer_dur", "1"),
        ("debug.performance.tuning", "1"),
        ("persist.sys.use_fifo_ui", "1"),
        ("debug.sf.enable_hwc_vds", "1"),
        ("debug.sf.show_refresh_rate_overlay", "0"),
        ("persist.sys.scrollingcache", "3"),
        ("persist.sys.ui.hw", "1"),
        ("debug.cpurend.vsync", "true"),
        ("persist.sys.scrollingcache", "3"),
        ("debug.hwui.renderer", "true"),
        ("persist.sys.ui.hw", "1"),
        ("debug.sf.enable_hwc_vds", "1"),
        ("ro.surface_flinger.running_without_sync_framework", "false"),
        ("debug.cpurend.vsync", "true"),
    ] {
        tb_rp(p, v);
    }
    tb_wr("/sys/module/msm_performance/parameters/touchboost", "1");
    tb_wr("/sys/power/pnpmgr/touch_boost", "1");
    tb_wr("/dev/cpuctl/top-app/cpu.uclamp.latency_sensitive", "1");
    tb_wr("/dev/cpuctl/foreground/cpu.uclamp.latency_sensitive", "1");
    tb_wrp("/proc/perfmgr/tchbst/kernel/tb_enable", "1");
    tb_wrp("/proc/touchpanel/game_switch_enable", "1");
    if cfgv("TOUCH_EDGE") == "on" {
        tb_wrp("/proc/touchpanel/oppo_tp_limit_enable", "0");
        tb_wrp("/proc/touchpanel/oplus_tp_limit_enable", "0");
    }
    if cfgv("TOUCH_SF") == "on" {
        tb_rp("debug.sf.use_phase_offsets_as_durations", "1");
        tb_rp("debug.sf.late.app.duration", "16600000");
        tb_rp("debug.sf.late.sf.duration", "10500000");
        tb_rp("debug.mali.disable_backend_affinity", "true");
    }
    if cfgv("TOUCH_NORESAMPLE") == "on" {
        tb_rp("ro.input.noresample", "1");
    }
    if cfgv("TOUCH_LP") == "on" {
        tb_set("secure", "long_press_timeout", "300");
    }
    if cfgv("TOUCH_CPU") == "off" {
        return;
    }
    if mode::curmode() == "eco" {
        return;
    }
    let mut ib = 600i64;
    let mut hl = 60i64;
    let mut fq = String::new();
    let mut um = String::new();
    if cfgv("TOUCH_CPU") != "normal" {
        ib = 1500;
        um = "60.00".into();
        hl = 30;
        for pl in mode::policies() {
            let c = read_first(&format!("{}/related_cpus", pl));
            let f = read(&format!("{}/cpuinfo_max_freq", pl));
            if !c.is_empty() && !f.is_empty() {
                fq.push_str(&format!(" {}:{}", c, f));
            }
        }
        fq = fq.trim_start().to_string();
    }
    let ibs = ib.to_string();
    let hls = hl.to_string();
    tb_wr("/sys/module/cpu_boost/parameters/input_boost_ms", &ibs);
    tb_wr("/sys/module/cpu_boost/parameters/sched_boost_on_input", "Y");
    tb_wr("/sys/devices/system/cpu/cpu_boost/input_boost_ms", &ibs);
    tb_wr("/sys/devices/system/cpu/cpu_boost/sched_boost_on_input", "1");
    if !fq.is_empty() {
        tb_wr("/sys/module/cpu_boost/parameters/input_boost_freq", &fq);
        tb_wr("/sys/devices/system/cpu/cpu_boost/input_boost_freq", &fq);
    }
    if mode::curmode() == "perf" {
        return;
    }
    if !um.is_empty() {
        tb_wr("/dev/cpuctl/top-app/cpu.uclamp.min", &um);
    }
    let mut dirs: Vec<String> = Vec::new();
    for p in mode::policies() {
        for sub in ["schedutil", "walt"] {
            dirs.push(format!("{}/{}", p, sub));
        }
    }
    for u in dirs {
        let up = format!("{}/up_rate_limit_us", u);
        let rl = format!("{}/rate_limit_us", u);
        let hs = format!("{}/hispeed_load", u);
        let iw = format!("{}/iowait_boost_enable", u);
        tb_wr(&up, "500");
        tb_wr(&rl, "500");
        tb_wr(&hs, &hls);
        tb_wr(&iw, "1");
    }
}

pub fn touch_off() {
    let props = dpath("touch.props");
    if util::exists(&props) {
        for l in read(&props).lines() {
            let Some((p, v)) = l.split_once('|') else { continue };
            if !v.is_empty() {
                let _ = cmd("resetprop", &["-n", p, v]);
            } else {
                let _ = cmd("resetprop", &["--delete", p]);
            }
        }
    }
    let _ = fs::remove_file(&props);
    let nodes = dpath("touch.nodes");
    if util::exists(&nodes) {
        for l in read(&nodes).lines() {
            let mut it = l.splitn(3, '|');
            let p = it.next().unwrap_or("");
            let v = it.next().unwrap_or("");
            let s = it.next().unwrap_or("");
            if !p.is_empty() && !v.is_empty() && writable(p) {
                if p.starts_with("/proc/") && v != "0" && v != "1" {
                    continue;
                }
                if s.is_empty() || read(p) == s {
                    let _ = fs::write(p, format!("{}\n", v));
                }
            } else if !p.is_empty() && !v.is_empty() {
                continue;
            }
        }
    }
    let _ = fs::remove_file(&nodes);
    let sets = dpath("touch.sets");
    if util::exists(&sets) {
        for l in read(&sets).lines() {
            let parts: Vec<&str> = l.splitn(3, '|').collect();
            if parts.len() < 3 {
                continue;
            }
            let (ns, k, o) = (parts[0], parts[1], parts[2]);
            if !o.is_empty() && o != "__null__" {
                sput(ns, k, o);
            } else {
                sdel(ns, k);
            }
        }
    }
    let _ = fs::remove_file(&sets);
}

// ---------------------------------------------------------------------------
// Scroll boost
// ---------------------------------------------------------------------------
fn sc_dir() -> String {
    dpath("scrollboost")
}

fn sc_rp(prop: &str, val: &str) {
    let props = format!("{}.props", sc_dir());
    if !has_line_with_prefix(&props, &format!("{}|", prop)) {
        append_line(&props, &format!("{}|{}", prop, getprop(prop)));
    }
    if !ok("resetprop", &["-n", prop, val]) {
        let _ = cmd("setprop", &[prop, val]);
    }
}

fn sc_wr(node: &str, val: &str) {
    if !util::exists(node) {
        return;
    }
    let nodes = format!("{}.nodes", sc_dir());
    if !has_line_with_prefix(&nodes, &format!("{}|", node)) {
        append_line(&nodes, &format!("{}|{}", node, read(node)));
    }
    let _ = fs::write(node, format!("{}\n", val));
}

pub fn scroll_on() {
    let d = sc_dir();
    mkdir(&d);
    for (p, v) in [
        ("persist.sys.scrollingcache", "3"),
        ("debug.hwui.renderer", "true"),
        ("debug.hwui.drop_shadow_cache", "4"),
        ("persist.sys.ui.hw", "1"),
        ("debug.sf.enable_hwc_vds", "1"),
        ("ro.surface_flinger.running_without_sync_framework", "false"),
        ("debug.cpurend.vsync", "true"),
        ("debug.hwui.skip_empty_damage", "true"),
        ("debug.hwui.use_hint_manager", "true"),
        ("persist.sys.pointer_speed", "0"),
        ("windowsmgr.max_events_per_sec", "300"),
    ] {
        sc_rp(p, v);
    }
    sc_wr("/sys/class/kgsl/kgsl-3d0/throttling", "0");
    sc_wr("/dev/cpuctl/top-app/cpu.uclamp.latency_sensitive", "1");
    sc_wr("/dev/cpuctl/foreground/cpu.uclamp.latency_sensitive", "1");
}

pub fn scroll_off() {
    let d = sc_dir();
    let props = format!("{}.props", d);
    if util::exists(&props) {
        for l in read(&props).lines() {
            let Some((p, v)) = l.split_once('|') else { continue };
            if !v.is_empty() {
                let _ = cmd("resetprop", &["-n", p, v]);
            } else {
                let _ = cmd("resetprop", &["--delete", p]);
            }
        }
    }
    let _ = fs::remove_file(&props);
    let nodes = format!("{}.nodes", d);
    if util::exists(&nodes) {
        for l in read(&nodes).lines() {
            let Some((n, v)) = l.split_once('|') else { continue };
            if !n.is_empty() && util::exists(n) && !v.is_empty() {
                let _ = fs::write(n, format!("{}\n", v));
            }
        }
    }
    let _ = fs::remove_file(&nodes);
    let _ = fs::remove_dir_all(&d);
}
