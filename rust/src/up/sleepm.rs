//! Mode tidur otomatis/manual (port blok slp_*).
use super::display;
use super::mode;
use super::store::*;
use crate::util::{self, dpath};
use std::fs;

pub fn slp_clamp() {
    for p in mode::policies() {
        let imin = read(&format!("{}/cpuinfo_min_freq", p)).trim().to_string();
        if imin.is_empty() {
            continue;
        }
        let a = read(&format!("{}/scaling_max_freq", p));
        let b = read(&format!("{}/scaling_min_freq", p));
        if a != imin || b != imin {
            if let Ok(n) = imin.parse::<i64>() {
                mode::range(&format!("{}/scaling_min_freq", p), &format!("{}/scaling_max_freq", p), n, n);
            }
        }
        let av = read(&format!("{}/scaling_available_governors", p));
        let g = pick(&av, &["powersave", "schedutil", "sugov_ext", "walt", "interactive"]);
        let c = read(&format!("{}/scaling_governor", p));
        if !g.is_empty() && c != g {
            w(&g, &format!("{}/scaling_governor", p));
        }
    }
}

pub fn slp_gpu() {
    let v2 = "/proc/gpufreqv2/fix_target_opp_index";
    if util::exists(v2) {
        let _ = w("-1", v2);
    }
    let Some(gpu) = mode::gpu_dir() else {
        let gp = format!("{}/gpufreq_opp_freq", mode::GP);
        if util::exists(&gp) {
            let fr = mode::gp_freqs();
            if let Some(m) = fr.into_iter().min() {
                let _ = w(&m.to_string(), &gp);
            }
        }
        return;
    };
    let fr = read(&format!("{}/available_frequencies", gpu));
    if fr.trim().is_empty() {
        return;
    }
    let vals = parse_nums(&fr);
    let Some(lo) = vals.iter().copied().min() else { return };
    let g = pick(&read(&format!("{}/available_governors", gpu)), &["msm-adreno-tz", "simple_ondemand", "mali_ondemand", "powersave"]);
    if !g.is_empty() {
        w(&g, &format!("{}/governor", gpu));
    }
    mode::range(&format!("{}/min_freq", gpu), &format!("{}/max_freq", gpu), lo, lo);
}

fn slp_net_off() {
    if cfgv("SLP_WIFI") == "on" && out_trim("settings", &["get", "global", "wifi_on"]) == "1" {
        let _ = write_raw(&dpath("slp_w"), "");
        let _ = cmd("svc", &["wifi", "disable"]);
    }
    if cfgv("SLP_BT") == "on" && out_trim("settings", &["get", "global", "bluetooth_on"]) == "1" {
        let _ = write_raw(&dpath("slp_b"), "");
        let _ = cmd("svc", &["bluetooth", "disable"]);
    }
    if cfgv("SLP_DATA") == "on" && out_trim("settings", &["get", "global", "mobile_data"]) == "1" {
        let _ = write_raw(&dpath("slp_d"), "");
        let _ = cmd("svc", &["data", "disable"]);
    }
    if cfgv("SLP_LOC") == "on" {
        let l = out_trim("settings", &["get", "secure", "location_mode"]);
        if !l.is_empty() && l != "0" && l != "null" {
            let _ = write_force(&dpath("slp_l"), &l);
            let _ = cmd("settings", &["put", "secure", "location_mode", "0"]);
        }
    }
}

fn slp_net_on() {
    if util::exists(&dpath("slp_w")) {
        let _ = cmd("svc", &["wifi", "enable"]);
        let _ = fs::remove_file(dpath("slp_w"));
    }
    if util::exists(&dpath("slp_b")) {
        let _ = cmd("svc", &["bluetooth", "enable"]);
        let _ = fs::remove_file(dpath("slp_b"));
    }
    if util::exists(&dpath("slp_d")) {
        let _ = cmd("svc", &["data", "enable"]);
        let _ = fs::remove_file(dpath("slp_d"));
    }
    if util::exists(&dpath("slp_l")) {
        let l = read(&dpath("slp_l"));
        let _ = cmd("settings", &["put", "secure", "location_mode", if l.is_empty() { "3" } else { &l }]);
        let _ = fs::remove_file(dpath("slp_l"));
    }
}

pub fn slp_clear() {
    if !util::exists(&dpath("slp_on")) {
        return;
    }
    let _ = fs::remove_file(dpath("slp_on"));
    let _ = fs::remove_file(dpath("slp_auto"));
    slp_net_on();
    if cfgv("F_aggrdoze") != "on" {
        let _ = cmd("dumpsys", &["deviceidle", "unforce"]);
    }
}

fn slp_media() -> bool {
    out("dumpsys", &["audio"])
        .lines()
        .any(|l| l.contains("AudioPlaybackConfiguration") && l.contains("state:started"))
}

fn slp_win() -> bool {
    let f = cfgv("SLP_FROM");
    let t = cfgv("SLP_TO");
    if f.is_empty() || t.is_empty() || f == t {
        return true;
    }
    let h = out("date", &["+%H"]).trim().trim_start_matches('0').parse::<i64>().unwrap_or(0);
    let fi = f.parse::<i64>().unwrap_or(-1);
    let ti = t.parse::<i64>().unwrap_or(-1);
    if fi < ti {
        h >= fi && h < ti
    } else {
        h >= fi || h < ti
    }
}

fn slp_ok() -> bool {
    if util::exists(&dpath("ingame")) {
        return false;
    }
    if !slp_win() {
        return false;
    }
    if cfgv("SLP_CHG") == "skip" && super::charging::plugged() {
        return false;
    }
    if cfgv("SLP_MEDIA") != "off" && slp_media() {
        return false;
    }
    true
}

fn backlight_path() -> Option<String> {
    let p = "/sys/class/leds/lcd-backlight/brightness";
    if util::exists(p) {
        return Some(p.to_string());
    }
    if let Ok(rd) = fs::read_dir("/sys/class/backlight") {
        let mut names: Vec<String> = rd.flatten().map(|e| e.path().to_string_lossy().into_owned()).collect();
        names.sort();
        for d in names {
            let f = format!("{}/brightness", d);
            if util::exists(&f) {
                return Some(f);
            }
        }
    }
    None
}

fn slp_scr(bl: Option<&str>) -> bool {
    if let Some(f) = bl {
        let b = read_first(f);
        if b.is_empty() {
            return false;
        }
        return b == "0";
    }
    out("dumpsys", &["power"]).contains("mWakefulness=Asleep")
}

pub fn slp_start(kind: &str) {
    let _ = write_raw(&dpath("slp_on"), "");
    if kind == "auto" {
        let _ = write_raw(&dpath("slp_auto"), "");
    } else {
        let _ = fs::remove_file(dpath("slp_auto"));
    }
    let _ = write_force(&dpath("emode"), "sleep");
    let _ = write_force(&dpath("slp_hz"), &cfgv("RHZ"));
    slp_clamp();
    slp_gpu();
    if cfgv("SLP_HZ") != "off" {
        if let Some(h) = display::rlist().first() {
            let _ = display::refresh(&h.to_string(), true);
        }
    }
    if cfgv("SLP_BS") != "off" {
        mode::bs_set("1");
    }
    if cfgv("SLP_DOZE") != "off" {
        let _ = cmd("dumpsys", &["deviceidle", "force-idle"]);
    }
    slp_net_off();
    mode::cpu_wd_sync();
    glog(&format!("mode tidur aktif ({})", kind));
}

pub fn slp_stop() {
    if !util::exists(&dpath("slp_on")) {
        return;
    }
    let mut m = cfgv("MODE");
    if m == "auto" {
        m = "balance".into();
    }
    if m == "custom" {
        slp_clear();
        mode::batsaver("custom");
        for l in read(&dpath("custom")).lines() {
            if let Some((_, a)) = l.split_once('|') {
                if !a.is_empty() {
                    run_self_nosave(a);
                }
            }
        }
        let h = read(&dpath("slp_hz"));
        if !h.is_empty() {
            let _ = display::refresh(&h, true);
        }
    } else {
        mode::set_mode(if m.is_empty() { "balance" } else { &m }, "temp");
    }
    glog(&format!("mode tidur selesai -> {}", m));
}

pub fn slp_wd() {
    let _ = write_force(&dpath("slp.pid"), &std::process::id().to_string());
    let mut off = 0i64;
    let mut held = false;
    let bl = backlight_path();
    loop {
        if slp_scr(bl.as_deref()) {
            off += 1;
            let sc = {
                let s = cfgv("SLP_SEC");
                if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
                    let mn0 = cfgv("SLP_MIN");
                    let mn = if mn0.is_empty() || !mn0.bytes().all(|b| b.is_ascii_digit()) {
                        2
                    } else {
                        mn0.parse::<i64>().unwrap_or(2)
                    };
                    mn * 60
                } else {
                    s.parse::<i64>().unwrap_or(120)
                }
            };
            if !util::exists(&dpath("slp_on")) {
                if !held && off * 5 >= sc {
                    if slp_ok() {
                        slp_start("auto");
                    } else {
                        held = true;
                    }
                }
            } else if util::exists(&dpath("slp_auto")) && off % 12 == 0 {
                if cfgv("SLP_MEDIA") != "off" && slp_media() {
                    slp_stop();
                    held = true;
                }
            }
        } else {
            off = 0;
            held = false;
            if util::exists(&dpath("slp_auto")) {
                slp_stop();
            }
        }
        sleep_ms(5000);
    }
}

pub fn slp_sync(mode: &str) {
    let alive = pid_alive_file(&dpath("slp.pid"));
    if mode == "on" && !alive {
        bg(&["slp_wd"]);
    } else if mode != "on" && alive {
        kill_pidfile(&dpath("slp.pid"));
        if util::exists(&dpath("slp_auto")) {
            slp_stop();
        }
    }
}

pub fn slp_cmd(args: &[String]) {
    let g = |i: usize| args.get(i).map(String::as_str).unwrap_or("");
    match g(0) {
        "on" => {
            slp_start("manual");
            println!("OK|tidur aktif");
        }
        "off" => {
            slp_stop();
            println!("OK|tidur selesai");
        }
        "auto" => {
            set_cfg("SLP_AUTO", g(1));
            slp_sync(g(1));
            println!("OK");
        }
        "set" => match g(1) {
            "MIN" | "SEC" | "FROM" | "TO" | "HZ" | "BS" | "DOZE" | "MEDIA" | "CHG" | "WIFI" | "BT"
            | "DATA" | "LOC" => {
                set_cfg(&format!("SLP_{}", g(1)), g(2));
                println!("OK");
            }
            _ => println!("ERR|kunci tidak dikenal"),
        },
        _ => {
            let keys = [
                "AUTO", "MIN", "FROM", "TO", "HZ", "BS", "DOZE", "MEDIA", "CHG", "SEC", "WIFI", "BT",
                "DATA", "LOC",
            ];
            let mut vals = Vec::new();
            for k in keys {
                vals.push(cfgv(&format!("SLP_{}", k)));
            }
            println!(
                "SLP|{}|{}|{}",
                if util::exists(&dpath("slp_on")) { 1 } else { 0 },
                if util::exists(&dpath("slp_auto")) { 1 } else { 0 },
                vals.join("|")
            );
        }
    }
}
