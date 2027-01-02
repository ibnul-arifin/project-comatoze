//! Kontrol pengisian: deteksi node, stop/resume, watchdog, fast-charge, chg lock.
use super::mode;
use super::store::*;
use crate::util::{self, dpath};
use std::fs;
use std::os::unix::fs::PermissionsExt;

const PS: &str = "/sys/class/power_supply";

pub fn plugged() -> bool {
    for n in ["usb", "ac", "wireless"] {
        if read(&format!("{}/{}/online", PS, n)) == "1" {
            return true;
        }
    }
    false
}

fn walk_named(base: &str, maxdepth: usize, names: &[&str], want_dirname: bool, out: &mut Vec<String>) {
    fn rec(dir: &str, depth: usize, max: usize, names: &[&str], want_dirname: bool, out: &mut Vec<String>) {
        if depth > max {
            return;
        }
        let Ok(rd) = fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            let nm = e.file_name().to_string_lossy().into_owned();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                if depth + 1 <= max {
                    rec(&p.to_string_lossy(), depth + 1, max, names, want_dirname, out);
                }
            } else if ft.is_file() {
                if names.iter().any(|n| nm == *n) {
                    if want_dirname {
                        out.push(p.parent().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default());
                    } else {
                        out.push(p.to_string_lossy().into_owned());
                    }
                }
            }
        }
    }
    rec(base, 0, maxdepth, names, want_dirname, out);
}

fn chg_dirs() -> Vec<String> {
    let f = dpath("chgd");
    if util::exists(&f) {
        return read(&f).lines().filter(|l| !l.is_empty()).map(|s| s.to_string()).collect();
    }
    let mut v = Vec::new();
    walk_named("/sys/devices", usize::MAX, &["health"], true, &mut v);
    v.sort();
    v.dedup();
    let _ = write_lines(&f, &v);
    v
}

fn chg_scan() {
    let dirs = chg_dirs();
    let mut found = Vec::new();
    let names = [
        "input_voltage_limit",
        "input_current_limit",
        "voltage_max",
        "current_max",
        "constant_charge_voltage",
        "constant_charge_current",
    ];
    for d in dirs {
        walk_named(&d, usize::MAX, &names, false, &mut found);
    }
    let _ = write_lines(&dpath("chgn"), &found);
}

pub fn chg_ready() -> bool {
    let chgn = dpath("chgn");
    if fs::metadata(&chgn).map(|m| m.len() > 0).unwrap_or(false) {
        return true;
    }
    if util::exists(&dpath("nonodes")) {
        return false;
    }
    chg_scan();
    if fs::metadata(&chgn).map(|m| m.len() > 0).unwrap_or(false) {
        return true;
    }
    touch(&dpath("nonodes"));
    false
}

fn chg_set(which: &str) -> bool {
    if !chg_ready() {
        return false;
    }
    let chgn = read_lines(&dpath("chgn"));
    let chgsave = dpath("chgsave");
    if which == "stop" {
        if !util::exists(&chgsave) {
            write_raw(&chgsave, "");
            for n in &chgn {
                let v = read_first(n);
                if !v.is_empty() && v != "0" {
                    append_line(&chgsave, &format!("{} {}", n, v));
                }
            }
        }
        for n in &chgn {
            w("0", n);
        }
        true
    } else {
        if util::exists(&chgsave) {
            for l in read(&chgsave).lines() {
                if let Some((n, v)) = l.split_once(' ') {
                    w(v, n);
                }
            }
        }
        let save = read(&chgsave);
        for n in &chgn {
            let needle = format!("{} ", n);
            let found = save.lines().any(|l| l.trim_end().starts_with(&needle));
            if !found {
                w("1000000000", n);
            }
        }
        let _ = fs::remove_file(&chgsave);
        true
    }
}

fn chg_isch() -> bool {
    read(&format!("{}/battery/status", PS)) == "Charging"
}

fn chg_cur() -> i64 {
    let v = read(&format!("{}/battery/current_now", PS));
    if is_int(&v) {
        v.parse::<i64>().unwrap_or(0)
    } else {
        0
    }
}

fn chg_apply(node: &str, val: &str) {
    if util::exists(node) {
        let _ = fs::set_permissions(node, fs::Permissions::from_mode(0o644));
        let _ = fs::write(node, format!("{}\n", val));
    }
}

pub fn chg_cands() -> Vec<String> {
    let mut v = Vec::new();
    for d in ["battery", "usb", "main", "mtk-master-charger", "charger", "bms", "ac"] {
        let p = format!("{}/{}", PS, d);
        v.push(format!("{}/input_suspend|1|0", p));
        v.push(format!("{}/charging_enabled|0|1", p));
        v.push(format!("{}/battery_charging_enabled|0|1", p));
        v.push(format!("{}/charge_enabled|0|1", p));
        v.push(format!("{}/charge_disable|1|0", p));
        v.push(format!("{}/op_disable_charge|1|0", p));
        v.push(format!("{}/mmi_charging_enable|0|1", p));
        v.push(format!("{}/batt_slate_mode|1|0", p));
    }
    v.push("/sys/devices/platform/charger/tran_aichg_disable_charger|1|0".into());
    v.push(format!("{}/tran-auto-test/stop_chg|1|0", PS));
    v.push("/sys/class/qcom-battery/input_suspend|1|0".into());
    v.push("/proc/mtk_battery_cmd/current_cmd|0 1|0 0".into());
    let pats = [
        "*disable_charg*",
        "*charging_enable*",
        "*chg_enable*",
        "*charge_enable*",
        "*input_suspend*",
        "*bypass*",
    ];
    fn rec(dir: &str, depth: usize, pats: &[&str], out: &mut Vec<String>) {
        if depth > 4 {
            return;
        }
        let Ok(rd) = fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            let nm = e.file_name().to_string_lossy().into_owned();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                rec(&p.to_string_lossy(), depth + 1, pats, out);
            } else if ft.is_file() {
                if pats.iter().any(|pat| fnmatch(pat, &nm)) {
                    let ps = p.to_string_lossy().into_owned();
                    let low = ps.to_ascii_lowercase();
                    if ["charg", "batt", "chg", "power", "usb"].iter().any(|k| low.contains(k)) {
                        if nm.contains("disable") || nm.contains("suspend") || nm.contains("bypass") {
                            out.push(format!("{}|1|0", ps));
                        } else {
                            out.push(format!("{}|0|1", ps));
                        }
                    }
                }
            }
        }
    }
    let mut f = Vec::new();
    rec("/sys/devices/platform", 1, &pats, &mut f);
    v.extend(f);
    for d in ["mtk-mst-div-chg", "mtk-slv-div-chg", "mtk-master-charger", "mtk-slave-charger", "charger"] {
        let p = format!("{}/{}", PS, d);
        v.push(format!("{}/input_current_limit|0|0", p));
        v.push(format!("{}/constant_charge_current_max|0|0", p));
        v.push(format!("{}/constant_charge_current|0|0", p));
    }
    v.push("/proc/mtk_battery_cmd/en_power_path|0|1".into());
    v
}

fn chg_unwind() {
    let f = dpath("chgp");
    if fs::metadata(&f).map(|m| m.len() > 0).unwrap_or(false) {
        let s = read(&f);
        if let Some(l) = s.lines().next() {
            let p: Vec<&str> = l.splitn(3, '|').collect();
            if p.len() >= 3 {
                chg_apply(p[0], p[2]);
            }
        }
    }
    let _ = fs::remove_file(&f);
}

fn log_append(line: &str) {
    append_line(&dpath("chglog"), line);
}

fn chg_pick() -> i32 {
    if !chg_isch() {
        return 1;
    }
    let chglog = dpath("chglog");
    let chgm = dpath("chgm");
    write_raw(&chglog, "");
    write_raw(&chgm, "");
    let _ = fs::remove_file(dpath("chgq"));
    let mut list: Vec<String> = Vec::new();
    for l in chg_cands() {
        if !list.contains(&l) {
            list.push(l);
        }
    }
    let _ = write_lines(&dpath("chgc.lst"), &list);
    let mut base = chg_cur();
    let b0 = base;
    let mut kept = false;
    log_append(&format!("arus awal: {} mA", base / 1000));
    for l in read(&dpath("chgc.lst")).lines() {
        let p: Vec<&str> = l.splitn(3, '|').collect();
        if p.len() < 3 {
            continue;
        }
        let (cn, cs, cr) = (p[0], p[1], p[2]);
        if !util::exists(cn) {
            log_append(&format!("LEWAT   {} (node tidak ada)", cn));
            continue;
        }
        let mut co = read(cn);
        if co == cs {
            log_append(&format!("LEWAT   {} (nilai sudah {})", cn, cs));
            continue;
        }
        if co.is_empty() {
            co = cr.to_string();
        }
        if co.contains('\n') {
            co = cr.to_string();
        }
        write_force(&dpath("chgp"), &format!("{}|{}|{}", cn, cs, co));
        chg_apply(cn, cs);
        let mut ok = false;
        for _ in 0..4 {
            sleep_ms(2000);
            if !chg_isch() {
                ok = true;
                break;
            }
        }
        let now = chg_cur();
        if ok {
            append_line(&chgm, &format!("{}|{}|{}", cn, cs, co));
            let _ = fs::remove_file(dpath("chgp"));
            write_force(&dpath("chgq"), "full");
            log_append(&format!(
                "OK      {} <- {} (asli: {}) | arus {}->{} mA, pengisian BERHENTI",
                cn,
                cs,
                co,
                base / 1000,
                now / 1000
            ));
            return 0;
        }
        if base - now >= 250_000 {
            append_line(&chgm, &format!("{}|{}|{}", cn, cs, co));
            let _ = fs::remove_file(dpath("chgp"));
            kept = true;
            log_append(&format!(
                "SEBAGIAN {} <- {} | arus {}->{} mA (dipertahankan)",
                cn,
                cs,
                base / 1000,
                now / 1000
            ));
            base = now;
        } else {
            chg_apply(cn, &co);
            let _ = fs::remove_file(dpath("chgp"));
            log_append(&format!(
                "GAGAL   {} <- {} | arus {}->{} mA",
                cn,
                cs,
                base / 1000,
                now / 1000
            ));
        }
    }
    if kept {
        write_force(&dpath("chgq"), &format!("partial|{}|{}", b0 / 1000, base / 1000));
        return 0;
    }
    write_raw(&chgm, "");
    2
}

fn chg_hold() {
    for l in read(&dpath("chgm")).lines() {
        let p: Vec<&str> = l.splitn(3, '|').collect();
        if p.is_empty() || p[0].is_empty() {
            continue;
        }
        if p[0] == "LIMIT" {
            let _ = chg_set("stop");
        } else if p.len() >= 2 {
            chg_apply(p[0], p[1]);
        }
    }
}

fn chg_resume() {
    chg_unwind();
    for l in read(&dpath("chgm")).lines() {
        let p: Vec<&str> = l.splitn(3, '|').collect();
        if p.is_empty() || p[0].is_empty() {
            continue;
        }
        if p[0] == "LIMIT" {
            let _ = chg_set("res");
        } else if p.len() >= 3 {
            chg_apply(p[0], p[2]);
        }
    }
}

fn chg_stop() -> i32 {
    let chgm = dpath("chgm");
    if fs::metadata(&chgm).map(|m| m.len() > 0).unwrap_or(false) {
        chg_hold();
        return 0;
    }
    chg_pick()
}

pub fn chg_reset() -> String {
    let chgm = dpath("chgm");
    if fs::metadata(&chgm).map(|m| m.len() > 0).unwrap_or(false) {
        chg_resume();
    }
    chg_unwind();
    for f in ["chgm", "chgq", "chgfail", "chglog", "chgc.lst", "chgn", "chgd", "nonodes"] {
        let _ = fs::remove_file(dpath(f));
    }
    "OK".into()
}

fn chg_fast() {
    for d in chg_dirs() {
        w("0", &format!("{}/charge_control_limit", d));
        w("Good", &format!("{}/health", d));
    }
}

pub fn chg_lock(on: &str) {
    let orig = dpath("chglock.orig");
    if on == "on" {
        for d in chg_dirs() {
            for n in [
                "charge_control_limit",
                "current_max",
                "constant_charge_current_max",
                "charging_speed_limit",
                "charge_type",
            ] {
                let p = format!("{}/{}", d, n);
                if !writable(&p) {
                    continue;
                }
                if !has_line_with_prefix(&orig, &format!("{}|", p)) {
                    append_line(&orig, &format!("{}|{}", p, read(&p)));
                }
                match n {
                    "charge_control_limit" => {
                        w("0", &p);
                    }
                    "charge_type" => {
                        w("Fast", &p);
                    }
                    "charging_speed_limit" | "current_max" => {
                        let mx = read(&format!("{}/constant_charge_current_max", d));
                        if !mx.is_empty() {
                            w(&mx, &p);
                        }
                    }
                    _ => {}
                }
            }
        }
        for p in glob("/sys/class/power_supply/*/charge_control_limit") {
            w("0", &p);
        }
        set_cfg("F_chglock", "on");
    } else {
        if util::exists(&orig) {
            for l in read(&orig).lines() {
                if let Some((n, v)) = l.split_once('|') {
                    if !v.is_empty() {
                        w(v, n);
                    }
                }
            }
            let _ = fs::remove_file(&orig);
        }
        set_cfg("F_chglock", "off");
    }
}

pub fn chg_wd() {
    let pidf = dpath("chg.pid");
    write_force(&pidf, &std::process::id().to_string());
    let mut held = false;
    let mut bo = 0i64;
    write_force(&dpath("chgheld"), "0");
    chg_unwind();
    loop {
        let lvl = read_first("/sys/class/power_supply/battery/capacity").parse::<i64>().unwrap_or(0);
        let mut want_stop = false;
        if cfgv("F_bypass") == "on" {
            want_stop = true;
        }
        if util::exists(&dpath("ingame")) {
            let ig = read_first(&dpath("ingame"));
            if super::game::gpx(&ig, "GPB", "F_gamebypass", "off") == "on" {
                want_stop = true;
            }
        }
        if cfgv("F_autocut") == "on" {
            let mut cut = cfgv("CUT");
            if cut.is_empty() {
                cut = "80".into();
            }
            let c = cut.parse::<i64>().unwrap_or(80);
            if lvl >= c {
                want_stop = true;
            } else if held && lvl > c - 5 {
                want_stop = true;
            }
        }
        if want_stop {
            if held {
                chg_hold();
            } else if bo > 0 {
                bo -= 1;
            } else {
                let rc = chg_stop();
                if rc == 0 {
                    held = true;
                    let _ = fs::remove_file(dpath("chgfail"));
                } else if rc == 2 {
                    write_force(&dpath("chgfail"), &now_epoch().to_string());
                    bo = 120;
                }
            }
        } else if held {
            chg_resume();
            held = false;
        }
        write_force(&dpath("chgheld"), if held { "1" } else { "0" });
        if !want_stop && !held && cfgv("F_fastcharge") == "on" && plugged() {
            chg_fast();
        }
        if cfgv("F_chglock") == "on" && plugged() {
            chg_lock("on");
        }
        sleep_ms(if held { 1000 } else { 5000 });
    }
}

fn now_epoch() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn chg_sync() {
    let mut on = false;
    for f in ["fastcharge", "autocut", "bypass", "gamebypass"] {
        if cfgv(&format!("F_{}", f)) == "on" {
            on = true;
        }
    }
    if !on {
        let cfg = read(&dpath(CFG_NAME));
        for l in cfg.lines() {
            if let Some((k, v)) = l.split_once('=') {
                if k.starts_with("GPB_") && v == "on" {
                    on = true;
                    break;
                }
            }
        }
    }
    let pidf = dpath("chg.pid");
    let alive = pid_alive_file(&pidf);
    if on && !alive {
        bg(&["chg_wd"]);
    } else if !on && alive {
        kill_pidfile(&pidf);
        let chgm = dpath("chgm");
        if fs::metadata(&chgm).map(|m| m.len() > 0).unwrap_or(false) {
            chg_resume();
        }
        write_force(&dpath("chgheld"), "0");
    }
}
