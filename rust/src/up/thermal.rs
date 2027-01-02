//! Matikan/nyalakan layanan thermal (port thermal_*, th_off, th_on).
use super::store::*;
use crate::util::{self, dpath};
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;

const THSVC: &[&str] = &[
    "thermal_core",
    "thermal_manager",
    "vendor.thermal-hal-2-0.mtk",
    "mi_thermald",
    "vendor.thermal-engine",
    "vendor.thermal-manager",
    "vendor.thermal-hal-2-0",
    "vendor.thermal-symlinks",
    "vendor.thermal.symlinks",
    "thermal_mnt_hal_service",
    "vendor.thermal-hal",
    "thermal",
    "thermald",
    "thermalloadalgod",
    "thermalservice",
    "sec-thermal-1-0",
    "debug_pid.sec-thermal-1-0",
    "thermal-engine",
    "vendor.thermal-hal-1-0",
    "android.thermal-hal",
    "vendor-thermal-1-0",
    "thermal-hal",
];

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
            out.push(p.to_string_lossy().into_owned());
        }
    }
}

fn thermal_svcs_r() -> Vec<String> {
    let mut out = Vec::new();
    let dirs = glob("/*/etc/init");
    let mut files = Vec::new();
    for d in dirs {
        let mut f = Vec::new();
        walk_files(&d, &mut f);
        files.extend(f);
    }
    files.sort();
    for f in files {
        let Ok(s) = fs::read_to_string(&f) else { continue };
        for l in s.lines() {
            let t = l.trim_start();
            let is_thermal = t.starts_with("service") && t.contains("thermal");
            let is_miui = t.starts_with("service") && {
                let rest = t[7..].trim_start_matches(' ');
                rest.starts_with("miui") && t[7..].starts_with(' ')
            };
            if is_thermal || is_miui {
                let mut it = t.split_whitespace();
                let _ = it.next();
                if let Some(name) = it.next() {
                    out.push(name.to_string());
                }
            }
        }
    }
    out
}

pub fn thermal_svcs() -> Vec<String> {
    let f = dpath("c.thsvc");
    if fs::metadata(&f).map(|m| m.len() > 0).unwrap_or(false) {
        return read(&f).split_whitespace().map(|s| s.to_string()).collect();
    }
    let svcs = thermal_svcs_r();
    let body = if svcs.is_empty() { String::new() } else { format!("{}\n", svcs.join("\n")) };
    let t = format!("{}.t", f);
    if !body.is_empty() {
        let _ = write_raw(&t, &body);
        let _ = fs::rename(&t, &f);
    } else {
        let _ = fs::remove_file(&t);
    }
    svcs
}

pub fn thr_list() -> Vec<String> {
    let f = dpath("c.thr");
    if util::exists(&f) {
        return read(&f).lines().filter(|l| !l.is_empty()).map(|s| s.to_string()).collect();
    }
    let mut out = Vec::new();
    fn walk(dir: &str, out: &mut Vec<String>) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        let mut es: Vec<_> = rd.flatten().collect();
        es.sort_by_key(|e| e.file_name());
        for e in es {
            let p = e.path();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                walk(&p.to_string_lossy(), out);
            } else if ft.is_file() {
                let n = e.file_name().to_string_lossy().into_owned();
                if fnmatch("*throttling*", &n) {
                    out.push(p.to_string_lossy().into_owned());
                }
            }
        }
    }
    walk("/sys", &mut out);
    let body = if out.is_empty() { String::new() } else { format!("{}\n", out.join("\n")) };
    let t = format!("{}.t", f);
    let _ = write_raw(&t, &body);
    let _ = fs::rename(&t, &f);
    out
}

pub fn thr_scan() {
    let _ = thr_list();
}

fn sw(val: &str, node: &str) {
    if !util::exists(node) {
        return;
    }
    let vals = dpath("ths.vals");
    if !has_line_with_prefix(&vals, &format!("{}|", node)) {
        let o = read_first(node);
        append_line(&vals, &format!("{}|{}", node, o));
    }
    w(val, node);
}

fn rp(prop: &str, val: &str) {
    let props = dpath("ths.props");
    if !has_line_with_prefix(&props, &format!("{}|", prop)) {
        append_line(&props, &format!("{}|{}", prop, getprop(prop)));
    }
    if !ok("resetprop", &["-n", prop, val]) {
        let _ = cmd("setprop", &[prop, val]);
    }
}

fn th_stop_all() {
    let mut a = thermal_svcs();
    a.extend(THSVC.iter().map(|s| s.to_string()));
    for s in a {
        let _ = cmd("stop", &[&s]);
    }
}

fn proc_entries() -> Vec<(String, String)> {
    let pl = out("getprop", &[]);
    let mut v = Vec::new();
    for l in pl.lines() {
        if let (Some(a), Some(b)) = (l.find('['), l.find(']')) {
            if a < b {
                let k = l[a + 1..b].to_string();
                let val = if let Some(c) = l[b + 1..].find('[') {
                    let start = b + 1 + c + 1;
                    let end = l[start..].find(']').map(|x| start + x).unwrap_or(l.len());
                    l[start..end].to_string()
                } else {
                    String::new()
                };
                v.push((k, val));
            }
        }
    }
    v
}

pub fn th_off() {
    mkdir(&dpath(""));
    let jh = std::thread::spawn(|| {
        let _ = cmd("cmd", &["thermalservice", "override-status", "0"]);
    });
    let ts = dpath("ths");
    let svcs = thermal_svcs();
    if !util::exists(&format!("{}.svc", ts)) {
        write_raw(&format!("{}.svc", ts), "");
        let mut l = Vec::new();
        for a in &svcs {
            if getprop(&format!("init.svc.{}", a)) == "running" {
                l.push(a.clone());
            }
        }
        if !l.is_empty() {
            append_line(&format!("{}.svc", ts), &l.join("\n"));
        }
    }
    let mut i = 0;
    loop {
        if i >= 15 {
            break;
        }
        th_stop_all();
        let mut left = false;
        for a in &svcs {
            if getprop(&format!("init.svc.{}", a)) == "running" {
                left = true;
                break;
            }
        }
        if !left {
            break;
        }
        i += 1;
        sleep_ms(300);
    }
    let tpl = modp("thermal_props.list");
    if util::exists(&tpl) {
        let ep = dpath("early_props");
        let props = format!("{}.props", ts);
        for kv in read(&tpl).lines() {
            if kv.is_empty() || kv.starts_with('#') {
                continue;
            }
            let Some((pn, pv)) = kv.split_once('=') else { continue };
            if !has_line_with_prefix(&props, &format!("{}|", pn)) {
                let mut e = String::new();
                for l in read(&ep).lines() {
                    if l.starts_with(&format!("{}|", pn)) {
                        e = l.to_string();
                        break;
                    }
                }
                if !e.is_empty() {
                    append_line(&props, &e);
                } else {
                    append_line(&props, &format!("{}|{}", pn, getprop(pn)));
                }
            }
            let _ = cmd("resetprop", &["-n", pn, pv]);
        }
    }
    let entries = proc_entries();
    for (k, v) in &entries {
        let line = format!("[{}]: [{}]", k, v);
        if line.contains("thermal") && k.contains("init.svc.") {
            rp(k, "stopped");
        }
    }
    for (k, _) in &entries {
        if k.contains("init.svc_") {
            rp(k, "");
        }
    }
    for (k, v) in &entries {
        let line = format!("[{}]: [{}]", k, v);
        if line.contains("thermal") && line.contains("running") && !k.contains("init.svc.") && !k.contains("init.svc_") {
            rp(k, "freezed");
        }
    }
    for (k, v) in [
        ("dalvik.vm.dexopt.thermal-cutoff", "0"),
        ("sys.thermal.enable", "false"),
        ("ro.thermal_warmreset", "false"),
        ("debug.thermal.throttle.support", "no"),
    ] {
        rp(k, v);
    }
    for z in glob("/sys/class/thermal/thermal_zone*") {
        sw("disabled", &format!("{}/mode", z));
        sw("step_wise", &format!("{}/policy", z));
    }
    if util::exists("/proc/gpufreq/gpufreq_power_limited") {
        for s in ["ignore_batt_oc", "ignore_batt_percent", "ignore_low_batt", "ignore_thermal_protect", "ignore_pbm_limited"] {
            let _ = write_force("/proc/gpufreq/gpufreq_power_limited", &format!("{} 1", s));
        }
        write_raw(&format!("{}.gpu", ts), "");
    }
    if util::exists("/sys/devices/virtual/thermal/thermal_message/cpu_limits") {
        for c in [0, 2, 4, 6, 7] {
            let mf = read(&format!("/sys/devices/system/cpu/cpu{}/cpufreq/cpuinfo_max_freq", c));
            if !mf.is_empty() && mf.parse::<i64>().unwrap_or(0) > 0 {
                let _ = write_force(
                    "/sys/devices/virtual/thermal/thermal_message/cpu_limits",
                    &format!("cpu{} {}", c, mf),
                );
            }
        }
    }
    if util::exists("/proc/ppm/policy_status") {
        let ppm = format!("{}.ppm", ts);
        if !util::exists(&ppm) {
            let mut l = Vec::new();
            for line in read("/proc/ppm/policy_status").lines() {
                if line.contains("FORCE_LIMIT") || line.contains("PWR_THRO") || line.contains("THERMAL") {
                    if let (Some(a), Some(b)) = (line.find('['), line.find(']')) {
                        if a < b {
                            l.push(line[a + 1..b].to_string());
                        }
                    }
                }
            }
            if !l.is_empty() {
                let _ = write_lines(&ppm, &l);
            } else {
                let _ = write_raw(&ppm, "");
            }
        }
        for i in read(&ppm).split_whitespace() {
            let _ = write_force("/proc/ppm/policy_status", &format!("{} 0", i));
        }
    }
    sw("0", "/sys/kernel/eara_thermal/enable");
    if util::exists("/proc/driver/thermal/tzcpu") {
        for tz in ["tzcpu", "tzpmic", "tzbattery", "tzpa", "tzcharger", "tzwmt", "tzbts", "tzbtsnrpa", "tzbtspa"] {
            let p = format!("/proc/driver/thermal/{}", tz);
            if util::exists(&p) {
                let _ = write_force(&p, "1 125000 0 mtktscpu-sysrst 0 0 no-cooler 200");
            }
        }
    }
    sw("0", "/sys/kernel/msm_thermal/enabled");
    sw("0", "/sys/class/kgsl/kgsl-3d0/throttling");
    sw("N", "/sys/module/msm_thermal/parameters/enabled");
    sw("0", "/sys/module/msm_thermal/core_control/enabled");
    sw("0", "/sys/module/msm_thermal/vdd_restriction/enabled");
    if util::exists("/proc/mtk_batoc_throttling/battery_oc_protect_stop") {
        let _ = write_force("/proc/mtk_batoc_throttling/battery_oc_protect_stop", "stop 1");
        write_raw(&format!("{}.batoc", ts), "");
    }
    sw("N", "/sys/module/workqueue/parameters/power_efficient");
    sw("N", "/sys/module/workqueue/parameters/disable_numa");
    for cd in glob("/sys/class/thermal/cooling_device*/cur_state") {
        if writable(&cd) {
            sw("0", &cd);
        }
    }
    for tp in glob("/sys/class/thermal/thermal_zone*/trip_point_*_temp") {
        if writable(&tp) {
            sw("125000", &tp);
        }
    }
    for tz in glob("/sys/class/thermal/thermal_zone*/mode") {
        if writable(&tz) {
            sw("disabled", &tz);
        }
    }
    for f in thr_list() {
        if !writable(&f) {
            continue;
        }
        let c = read(&f);
        let mut lines = c.lines();
        let _l1 = lines.next().unwrap_or("");
        let l2 = lines.next().unwrap_or("");
        if l2.is_empty() {
            sw("0", &f);
        } else {
            let _ = write_force(&f, "0");
        }
    }
    let _ = jh.join();
    let perm = format!("{}.perm", ts);
    if !util::exists(&perm) {
        let mut files = Vec::new();
        walk_files("/sys/devices/virtual/thermal", &mut files);
        let mut out = String::new();
        for f in &files {
            if let Ok(m) = fs::metadata(f) {
                out.push_str(&format!("{:o} {}\n", m.permissions().mode() & 0o7777, f));
            }
        }
        let _ = write_raw(&perm, &out);
    }
    let mut files = Vec::new();
    walk_files("/sys/devices/virtual/thermal", &mut files);
    for f in &files {
        let _ = fs::set_permissions(f, fs::Permissions::from_mode(0));
    }
}

pub fn th_on() {
    let jh = std::thread::spawn(|| {
        let _ = cmd("cmd", &["thermalservice", "reset"]);
    });
    let ts = dpath("ths");
    let mut pids: Vec<String> = read(&format!("{}.pids", ts)).split_whitespace().map(|s| s.to_string()).collect();
    pids.extend(out("pgrep", &["thermal"]).split_whitespace().map(|s| s.to_string()));
    for p in pids {
        let _ = cmd("kill", &["-CONT", &p]);
    }
    let perm = format!("{}.perm", ts);
    if util::exists(&perm) {
        let mut groups: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for l in read(&perm).lines() {
            let mut it = l.splitn(2, ' ');
            let m = it.next().unwrap_or("").to_string();
            let p = it.next().unwrap_or("").to_string();
            if !m.is_empty() && !p.is_empty() {
                groups.entry(m).or_default().push(p);
            }
        }
        for (m, ps) in groups {
            let mut args: Vec<&str> = vec![&m];
            for p in &ps {
                args.push(p);
            }
            let _ = cmd("chmod", &args);
        }
    }
    let props = format!("{}.props", ts);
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
    let vals = format!("{}.vals", ts);
    if util::exists(&vals) {
        for l in read(&vals).lines() {
            let Some((f, v)) = l.split_once('|') else { continue };
            if !v.is_empty() {
                w(v, f);
            }
        }
    }
    let gpu = format!("{}.gpu", ts);
    if util::exists(&gpu) {
        for s in ["ignore_batt_oc", "ignore_batt_percent", "ignore_low_batt", "ignore_thermal_protect", "ignore_pbm_limited"] {
            let _ = write_force("/proc/gpufreq/gpufreq_power_limited", &format!("{} 0", s));
        }
    }
    let ppm = format!("{}.ppm", ts);
    if util::exists(&ppm) {
        for i in read(&ppm).split_whitespace() {
            let _ = write_force("/proc/ppm/policy_status", &format!("{} 1", i));
        }
    }
    if util::exists(&format!("{}.batoc", ts)) {
        let _ = write_force("/proc/mtk_batoc_throttling/battery_oc_protect_stop", "stop 0");
    }
    let svcf = format!("{}.svc", ts);
    let svcs_saved: Vec<String> = read(&svcf).split_whitespace().map(|s| s.to_string()).collect();
    let svcs = if !svcs_saved.is_empty() {
        svcs_saved
    } else {
        thermal_svcs()
    };
    for a in svcs {
        let _ = cmd("start", &[&a]);
    }
    let _ = jh.join();
    for f in glob(&format!("{}/ths.*", dir_path())) {
        let _ = fs::remove_file(&f);
    }
}

fn dir_path() -> String {
    crate::util::dir().to_string()
}

pub fn thermal(args: &[String]) {
    let a0 = args.first().map(String::as_str).unwrap_or("");
    let a1 = args.get(1).map(String::as_str).unwrap_or("");
    if a0 == "off" {
        th_off();
        if a1 != "temp" {
            set_cfg("THERMAL", "off");
        }
    } else {
        th_on();
        if a1 != "temp" {
            set_cfg("THERMAL", "on");
        }
        if util::exists("/proc/driver/thermal/tzcpu") {
            println!("NOTE|trip suhu legacy MTK baru normal setelah reboot");
        }
    }
}

pub fn thermal_check() {
    for a in thermal_svcs() {
        println!("{} {}", a, getprop(&format!("init.svc.{}", a)));
    }
}
