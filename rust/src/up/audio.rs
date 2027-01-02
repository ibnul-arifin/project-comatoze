//! Audio FX dan penjaga notifikasi (port aud_* & ntf_wd).
use super::store::*;
use crate::util::{self, dpath};
use std::fs;

const AUD_KEYS: [&str; 5] = ["AUD_G", "AUD_B", "AUD_V", "AUD_EQ", "AUD_PRE"];

fn aud_num(s: &str, def: i64, lo: i64, hi: i64) -> i64 {
    if s.is_empty() || s == "-" || !s.bytes().all(|b| b.is_ascii_digit() || b == b'-') {
        return def;
    }
    match s.parse::<i64>() {
        Ok(v) => v.clamp(lo, hi),
        Err(_) => def,
    }
}

fn aud_num_s(s: &str, def: i64, lo: i64, hi: i64) -> String {
    aud_num(s, def, lo, hi).to_string()
}

fn aud_prop(name: &str, val: &str) {
    if val == "-" {
        if !ok("resetprop", &["--delete", name]) {
            let _ = cmd("setprop", &[name, ""]);
        }
    } else if !ok("resetprop", &[name, val]) {
        let _ = cmd("setprop", &[name, val]);
    }
}

fn aud_write(on: &str, gain: &str, bass: &str, virt: &str, e: [&str; 5]) {
    let onv = if on == "on" { 1 } else { 0 };
    let g = aud_num(gain, 0, 0, 15);
    let b = aud_num(bass, 0, 0, 100);
    let v = aud_num(virt, 0, 0, 100);
    let mut ev = [0i64; 5];
    for i in 0..5 {
        ev[i] = aud_num(e[i], 0, -12, 12);
    }
    let pe = ev.iter().copied().max().unwrap_or(0);
    let mut ge = g * 6 / 15 - pe / 3;
    if b > 50 {
        ge -= (b - 50) / 25;
    }
    if ge < 0 {
        ge = 0;
    }
    let be = b * 7;
    let ve = v * 6;
    let eq = ev.iter().map(|x| (x * 100).to_string()).collect::<Vec<_>>().join(",");
    let content = format!(
        "on={}\ngain={}\nbass={}\nvirt={}\neq={}\n",
        onv,
        ge * 100,
        be,
        ve,
        eq
    );
    let path = dpath("audiofx.conf");
    let _ = write_raw(&path, &content);
    let _ = fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o644));
    let _ = cmd(
        "am",
        &["broadcast", "--user", "0", "-a", "com.comatoze.AUDIOFX", "-p", "com.comatoze"],
    );
}

pub fn aud_boot() {
    if cfgv("AUD_SAFE") == "on" {
        aud_prop("audio.safemedia.bypass", "true");
    }
    if cfgv("AUD_HQ") == "on" {
        aud_prop("af.resampler.quality", "7");
    }
}

pub fn aud_cmd(args: &[String]) {
    let g = |i: usize| args.get(i).map(String::as_str).unwrap_or("");
    match g(0) {
        "set" => {
            // args: set on gain bass virt eq1..eq5 [pre]
            let on = g(1);
            let gain = g(2);
            let bass = g(3);
            let virt = g(4);
            let e = [g(5), g(6), g(7), g(8), g(9)];
            let pre = g(10);
            set_cfgs(&[
                ("AUD_ON", on),
                ("AUD_G", &aud_num_s(gain, 0, 0, 15)),
                ("AUD_B", &aud_num_s(bass, 0, 0, 100)),
                ("AUD_V", &aud_num_s(virt, 0, 0, 100)),
                (
                    "AUD_EQ",
                    &format!(
                        "{},{},{},{},{}",
                        aud_num_s(e[0], 0, -12, 12),
                        aud_num_s(e[1], 0, -12, 12),
                        aud_num_s(e[2], 0, -12, 12),
                        aud_num_s(e[3], 0, -12, 12),
                        aud_num_s(e[4], 0, -12, 12)
                    ),
                ),
                ("AUD_PRE", if pre.is_empty() { "manual" } else { pre }),
            ]);
            aud_write(on, gain, bass, virt, e);
            println!("OK|audio diterapkan");
        }
        "off" => {
            set_cfg("AUD_ON", "off");
            let path = dpath("audiofx.conf");
            if util::exists(&path) {
                let content = read(&path);
                let lines: Vec<String> = content
                    .lines()
                    .map(|l| {
                        if l.starts_with("on=") {
                            "on=0".to_string()
                        } else {
                            l.to_string()
                        }
                    })
                    .collect();
                let _ = write_lines(&path, &lines);
            }
            let _ = cmd(
                "am",
                &["broadcast", "--user", "0", "-a", "com.comatoze.AUDIOFX", "-p", "com.comatoze"],
            );
            println!("OK|audio mati");
        }
        "safe" => {
            set_cfg("AUD_SAFE", g(1));
            if g(1) == "on" {
                aud_prop("audio.safemedia.bypass", "true");
            } else {
                aud_prop("audio.safemedia.bypass", "-");
            }
            println!("OK|batas volume aman {} (berlaku setelah reboot)", g(1));
        }
        "hq" => {
            set_cfg("AUD_HQ", g(1));
            if g(1) == "on" {
                aud_prop("af.resampler.quality", "7");
            } else {
                aud_prop("af.resampler.quality", "-");
            }
            println!("OK|resampler HQ {} (berlaku setelah reboot)", g(1));
        }
        _ => {
            let installed = out("pm", &["list", "packages", "com.comatoze"])
                .lines()
                .any(|l| l.trim() == "package:com.comatoze");
            let svc = if installed { 1 } else { 0 };
            let status = read(&dpath("audiofx.status")).replace('|', "/");
            println!(
                "AUD|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
                cfgv("AUD_ON"),
                cfgv("AUD_G"),
                cfgv("AUD_B"),
                cfgv("AUD_V"),
                cfgv("AUD_EQ"),
                cfgv("AUD_PRE"),
                cfgv("AUD_SAFE"),
                cfgv("AUD_HQ"),
                svc,
                status
            );
        }
    }
}

pub fn ntf_wd() {
    let _ = write_force(&dpath("ntf.pid"), &std::process::id().to_string());
    let mut n = 0u64;
    loop {
        sleep_ms(5000);
        if util::exists(&dpath("skip")) {
            continue;
        }
        if !util::exists("/data/data/com.comatoze") {
            continue;
        }
        n += 1;
        if pidof("com.comatoze").is_empty() {
            let _ = cmd(
                "am",
                &["start-foreground-service", "-n", "com.comatoze/.StatusService"],
            );
            glog("penjaga notif: app mati -> dihidupkan lagi");
        } else if n % 3 == 0 {
            let d = out("dumpsys", &["activity", "services", "com.comatoze"]);
            if !d.lines().any(|l| l.contains("ServiceRecord") && l.contains("StatusService")) {
                let _ = cmd(
                    "am",
                    &["start-foreground-service", "-n", "com.comatoze/.StatusService"],
                );
                glog("penjaga notif: service mati (app masih hidup) -> dihidupkan lagi");
            }
        } else if n % 12 == 0 {
            let d = out("dumpsys", &["notification"]);
            if !d.lines().any(|l| l.contains("NotificationRecord") && l.contains("pkg=com.comatoze")) {
                let _ = cmd(
                    "am",
                    &[
                        "start-foreground-service",
                        "-n",
                        "com.comatoze/.StatusService",
                        "-a",
                        "REPOST",
                    ],
                );
                glog("penjaga notif: notifikasi hilang -> dipasang ulang");
            }
        }
    }
}
