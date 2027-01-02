//! Layar: refresh rate, rlearn, SurfaceFlinger, iosched/renderer, tuning governor,
//! FPSGO, DRAM, GED, GFPS.
use super::mode;
use super::store::*;
use crate::util::{self, dpath};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::os::unix::fs::PermissionsExt;

// ---------------------------------------------------------------------------
// rates / display modes
// ---------------------------------------------------------------------------
fn round_f64(s: &str) -> Option<i64> {
    let v = s.parse::<f64>().ok()?;
    Some((v + 0.5).floor() as i64)
}

fn scan_after<'a>(s: &'a str, pat: &str, take_digits_dot: bool) -> Option<(&'a str, String)> {
    let i = s.find(pat)?;
    let rest = &s[i + pat.len()..];
    let mut e = 0;
    for (j, c) in rest.char_indices() {
        if c.is_ascii_digit() || (take_digits_dot && c == '.') {
            e = j + c.len_utf8();
        } else {
            break;
        }
    }
    if e == 0 {
        return None;
    }
    Some((&rest[e..], rest[..e].to_string()))
}

/// Cari kemunculan "width=W, height=H, fps=F" dalam teks.
fn display_modes(text: &str) -> Vec<(i64, i64, String, String)> {
    let mut out = Vec::new();
    let mut from = 0usize;
    while let Some(pos) = text[from..].find("width=") {
        let start = from + pos;
        let rest = &text[start + 6..];
        let mut e = 0;
        for (j, c) in rest.char_indices() {
            if c.is_ascii_digit() {
                e = j + c.len_utf8();
            } else {
                break;
            }
        }
        if e == 0 {
            from = start + 6;
            continue;
        }
        let w = rest[..e].parse::<i64>().unwrap_or(0);
        let mut tail = &rest[e..];
        let mut ok = false;
        if let Some(hi) = tail.find("height=") {
            if hi <= 3 && tail[..hi].chars().all(|c| c == ',' || c == ' ') {
                tail = &tail[hi + 7..];
                let mut he = 0;
                for (j, c) in tail.char_indices() {
                    if c.is_ascii_digit() {
                        he = j + c.len_utf8();
                    } else {
                        break;
                    }
                }
                if he > 0 {
                    let h = tail[..he].parse::<i64>().unwrap_or(0);
                    let tail2 = &tail[he..];
                    if let Some(fi) = tail2.find("fps=") {
                        if fi <= 3 && tail2[..fi].chars().all(|c| c == ',' || c == ' ') {
                            let fr = &tail2[fi + 4..];
                            let mut fe = 0;
                            for (j, c) in fr.char_indices() {
                                if c.is_ascii_digit() || c == '.' {
                                    fe = j + c.len_utf8();
                                } else {
                                    break;
                                }
                            }
                            if fe > 0 {
                                let fps = fr[..fe].to_string();
                                let raw = format!("width={}, height={}, fps={}", w, h, fps);
                                out.push((w, h, fps, raw));
                                ok = true;
                            }
                        }
                    }
                }
            }
        }
        if ok {
            from = start + 6;
        } else {
            from = start + 6;
        }
    }
    out
}

fn collect_fps_values(d: &str) -> Vec<String> {
    let mut v = Vec::new();
    let mut from = 0;
    while let Some(p) = d[from..].find("fps=") {
        let i = from + p + 4;
        let rest = &d[i..];
        let mut e = 0;
        for (j, c) in rest.char_indices() {
            if c.is_ascii_digit() || c == '.' {
                e = j + c.len_utf8();
            } else {
                break;
            }
        }
        if e > 0 {
            v.push(rest[..e].to_string());
            from = i + e;
        } else {
            from = i;
        }
    }
    v
}

pub fn rates() -> String {
    let cf = dpath("c.rates");
    if fs::metadata(&cf).map(|m| m.len() > 0).unwrap_or(false) {
        return read_first(&cf);
    }
    let d = out("dumpsys", &["display"]);
    let mut nums: Vec<i64> = collect_fps_values(&d).iter().filter_map(|x| round_f64(x)).collect();
    nums.sort();
    nums.dedup();
    let r = nums.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(" ");
    if !r.is_empty() {
        let _ = write_raw(&cf, &r);
    }
    let modesf = dpath("c.modes");
    if !fs::metadata(&modesf).map(|m| m.len() > 0).unwrap_or(false) {
        let mut seen = HashSet::new();
        let mut lines = Vec::new();
        for (_, _, _, raw) in display_modes(&d) {
            if seen.insert(raw.clone()) {
                lines.push(raw);
            }
        }
        if !lines.is_empty() {
            let tmp = format!("{}.t", modesf);
            if write_lines(&tmp, &lines) {
                let _ = fs::rename(&tmp, &modesf);
            }
        } else {
            let _ = fs::remove_file(format!("{}.t", modesf));
        }
    }
    r
}

pub fn rlist() -> Vec<i64> {
    let mut v: Vec<i64> = rates()
        .split_whitespace()
        .filter_map(|x| x.parse::<i64>().ok())
        .filter(|&x| x >= 60)
        .collect();
    if v.is_empty() {
        v = vec![60, 90, 120];
    }
    v.sort();
    v
}

pub fn hz_snap(target: i64) -> Option<i64> {
    let r = rlist();
    let lo = *r.first()?;
    let mut b: Option<i64> = None;
    for x in r {
        if x <= target {
            b = Some(x);
        }
    }
    b.or(Some(lo))
}

pub fn mode_hz(profile: &str) -> Option<String> {
    let r = rlist();
    match profile {
        "perf" => r.last().map(|x| x.to_string()),
        "eco" => r.first().map(|x| x.to_string()),
        "balance" => {
            if r.contains(&90) {
                Some("90".into())
            } else {
                r.first().map(|x| x.to_string())
            }
        }
        "plite" => hz_snap(90).map(|x| x.to_string()),
        _ => None,
    }
}

pub fn hz_lock_on() -> bool {
    cfgv("F_hzforce") != "off"
}

fn hz_keys() -> (bool, bool) {
    let f = dpath("c.hzk");
    if !util::exists(&f) {
        let u = sget("system", "user_refresh_rate");
        let m = sget("secure", "miui_refresh_rate");
        let uf = if u.is_empty() || u == "null" { 0 } else { 1 };
        let mf = if m.is_empty() || m == "null" { 0 } else { 1 };
        let _ = write_force(&f, &format!("{} {}", uf, mf));
    }
    let s = read_first(&f);
    let mut it = s.split_whitespace();
    let a = it.next().unwrap_or("0") == "1";
    let b = it.next().unwrap_or("0") == "1";
    (a, b)
}

pub fn sf_order() -> String {
    let cf = dpath("c.sfmodes");
    if fs::metadata(&cf).map(|m| m.len() > 0).unwrap_or(false) {
        return read(&cf);
    }
    let d = out("dumpsys", &["display"]);
    let mut chosen: Vec<String> = Vec::new();
    let mut got_line = false;
    for l in d.lines() {
        if l.contains("supportedModes [") {
            got_line = true;
            chosen = l.split("width=").skip(1).map(|x| format!("width={}", x)).collect();
            break;
        }
    }
    if !got_line {
        chosen = d
            .lines()
            .flat_map(|l| l.split("width=").skip(1).map(|x| format!("width={}", x)))
            .collect();
    }
    let mut modes: Vec<String> = Vec::new();
    if got_line {
        for c in &chosen {
            for (_, _, fps, _) in display_modes(c) {
                // parse width ulang dari potongan
                if let Some(w) = c.strip_prefix("width=").and_then(|r| r.split(',').next()).and_then(|x| x.trim().parse::<i64>().ok()) {
                    if let Some(hr) = round_f64(&fps) {
                        modes.push(format!("{} {}", hr, w));
                    }
                }
            }
        }
    } else {
        let mut seen = HashSet::new();
        for (w, _, fps, raw) in display_modes(&d) {
            if seen.insert(raw) {
                if let Some(hr) = round_f64(&fps) {
                    modes.push(format!("{} {}", hr, w));
                }
            }
        }
    }
    let tmp = format!("{}.t", cf);
    if !modes.is_empty() {
        let _ = write_lines(&tmp, &modes);
        let _ = fs::rename(&tmp, &cf);
    } else {
        let _ = fs::remove_file(&tmp);
    }
    // lebar layar saat ini
    let mut sw = String::new();
    let mut from = 0;
    while let Some(p) = d[from..].find("real ") {
        let rest = &d[from + p + 5..];
        let mut e = 0;
        for (j, c) in rest.char_indices() {
            if c.is_ascii_digit() {
                e = j + c.len_utf8();
            } else {
                break;
            }
        }
        if e > 0 && rest[e..].starts_with(" x ") {
            sw = rest[..e].to_string();
            break;
        }
        from += p + 5;
    }
    let _ = write_force(&dpath("c.sfw"), &sw);
    let out = read(&cf);
    out
}

pub fn sf_idx(hz: &str) -> Option<usize> {
    let o = sf_order();
    let w = read_first(&dpath("c.sfw"));
    let target = hz.trim().parse::<f64>().ok();
    let mut first: Option<usize> = None;
    for (i, l) in o.lines().enumerate() {
        let mut it = l.split_whitespace();
        let h = it.next().unwrap_or("");
        let ww = it.next().unwrap_or("");
        let hm = match (target, h.parse::<f64>().ok()) {
            (Some(a), Some(b)) => (a - b).abs() < 0.0001,
            _ => h == hz.trim(),
        };
        if hm {
            if first.is_none() {
                first = Some(i);
            }
            if w.is_empty() || ww == w {
                return Some(i);
            }
        }
    }
    first
}

pub fn sf_force(hz: &str) -> bool {
    let Some(i) = sf_idx(hz) else { return false };
    let _ = cmd("service", &["call", "SurfaceFlinger", "1035", "i32", &i.to_string()]);
    true
}

pub fn sf_release() {
    let _ = cmd("service", &["call", "SurfaceFlinger", "1035", "i32", "-1"]);
}

fn run_parallel<F: FnOnce() + Send + 'static>(f: F) -> std::thread::JoinHandle<()> {
    std::thread::spawn(f)
}

pub fn refresh_apply(hz: &str) {
    let hf = hz_lock_on();
    if hf {
        sf_force(hz);
    }
    let hzs = format!("{}.0", hz);
    let mut hs = Vec::new();
    let (h1, h2) = (hzs.clone(), hzs.clone());
    hs.push(run_parallel(move || sput("system", "min_refresh_rate", &h1)));
    hs.push(run_parallel(move || sput("system", "peak_refresh_rate", &h2)));
    if hf {
        let (u, m) = hz_keys();
        if u {
            let v = hz.to_string();
            hs.push(run_parallel(move || sput("system", "user_refresh_rate", &v)));
        }
        if m {
            let v = hz.to_string();
            hs.push(run_parallel(move || sput("secure", "miui_refresh_rate", &v)));
        }
    }
    if !fs::metadata(dpath("c.modes")).map(|m| m.len() > 0).unwrap_or(false) {
        let _ = rates();
    }
    let modes = read(&dpath("c.modes"));
    let needle = format!("fps={}.", hz);
    if let Some(line) = modes.lines().find(|l| l.contains(&needle)) {
        let dw = scan_after(line, "width=", false).map(|(_, d)| d);
        let dh = scan_after(line, "height=", false).map(|(_, d)| d);
        if let (Some(dw), Some(dh)) = (dw, dh) {
            let h = hz.to_string();
            hs.push(run_parallel(move || {
                let _ = cmd("cmd", &["display", "set-user-preferred-display-mode", &dw, &dh, &h]);
            }));
        }
    }
    for h in hs {
        let _ = h.join();
    }
    rom_apply(hz);
}

pub fn refresh(hz: &str, quiet: bool) -> String {
    if hz.is_empty() || !hz.bytes().all(|b| b.is_ascii_digit()) {
        return "ERR|nilai tidak valid".to_string();
    }
    let rt = rates();
    if !rt.is_empty() {
        let supported = rt.split_whitespace().any(|x| x == hz);
        if !supported {
            return format!("ERR|{} Hz tidak didukung layar (tersedia: {})", hz, rt);
        }
    }
    set_cfg("RHZ", hz);
    refresh_apply(hz);
    refresh_sync();
    if quiet {
        "OK".to_string()
    } else {
        format!("OK|{}", sget("system", "peak_refresh_rate"))
    }
}

pub fn refresh_wd() {
    let _ = write_force(&dpath("rhz.pid"), &std::process::id().to_string());
    let mut n: u64 = 0;
    loop {
        let t = cfgv("RHZ");
        if !t.is_empty() {
            if n % 3 == 0 {
                let cur = sget("system", "peak_refresh_rate");
                let cur = cur.split('.').next().unwrap_or("").to_string();
                if cur != t {
                    refresh_apply(&t);
                } else if !rom_ok(&t) {
                    rom_apply(&t);
                }
            }
            if n % 5 == 0 && hz_lock_on() {
                sf_force(&t);
            }
        }
        n += 1;
        sleep_ms(3000);
    }
}

pub fn refresh_sync() {
    if pid_alive_file(&dpath("rhz.pid")) {
        return;
    }
    bg(&["refresh_wd"]);
}

// ---------------------------------------------------------------------------
// ROM refresh settings learning
// ---------------------------------------------------------------------------
const RLKEY: &str = "refresh|fps|hz|frame|smooth|screen|display|panel|dfps|vrr|oplus|oppo|tran|xos|hios|adapt|dynamic|fluen|rate";
const RLMAX: usize = 12;

fn rl_snap(hz: &str) -> String {
    if hz.is_empty() || !hz.bytes().all(|b| b.is_ascii_digit()) {
        return "ERR|pakai: rlearn snap <Hz> (angka, mis. 60 / 90 / 120)".into();
    }
    let rld = dpath("rl");
    mkdir(&rld);
    let mut lines = Vec::new();
    for ns in ["system", "secure", "global"] {
        for l in out("settings", &["list", ns]).lines() {
            lines.push(format!("{}|{}", ns, l));
        }
    }
    if lines.is_empty() {
        return "ERR|gagal membaca Settings (settings list kosong)".into();
    }
    let tmp = format!("{}/{}.snap.t", rld, hz);
    let _ = write_lines(&tmp, &lines);
    let _ = fs::rename(&tmp, format!("{}/{}.snap", rld, hz));
    format!("OK|snapshot {} Hz tersimpan ({} kunci)", hz, lines.len())
}

fn rl_build() -> String {
    let rld = dpath("rl");
    let mut snaps: Vec<String> = Vec::new();
    if let Ok(rd) = fs::read_dir(&rld) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().map(|x| x == "snap").unwrap_or(false) {
                snaps.push(p.to_string_lossy().into_owned());
            }
        }
    }
    snaps.sort();
    if snaps.len() < 2 {
        return format!("ERR|butuh minimal 2 snapshot (mis. 60 dan 120), sekarang {}", snaps.len());
    }
    let mut hzl: Vec<String> = Vec::new();
    let mut seen_hz: HashSet<String> = HashSet::new();
    let mut vals: HashMap<(String, String), String> = HashMap::new();
    let mut keys: BTreeSet<String> = BTreeSet::new();
    let mut bad: HashSet<String> = HashSet::new();
    for f in &snaps {
        let hz = base_name(f).trim_end_matches(".snap").to_string();
        if seen_hz.insert(hz.clone()) {
            hzl.push(hz.clone());
        }
        let text = read(f);
        for l in text.lines() {
            let Some((ns, kv)) = l.split_once('|') else { continue };
            let Some((k, v)) = kv.split_once('=') else { continue };
            let key = format!("{}|{}", ns, k);
            if v.contains('|') {
                bad.insert(key.clone());
                continue;
            }
            keys.insert(key.clone());
            vals.insert((hz.clone(), key), v.to_string());
        }
    }
    let mut all_lines: Vec<String> = Vec::new();
    for k in &keys {
        if bad.contains(k) {
            continue;
        }
        let mut first: Option<String> = None;
        let mut diff = false;
        for h in &hzl {
            let x = vals.get(&(h.clone(), k.clone())).cloned().unwrap_or_else(|| "__null__".into());
            if first.is_none() {
                first = Some(x);
            } else if first.as_deref() != Some(x.as_str()) {
                diff = true;
            }
        }
        if diff {
            for h in &hzl {
                let x = vals.get(&(h.clone(), k.clone())).cloned().unwrap_or_else(|| "__null__".into());
                all_lines.push(format!("{}|{}|{}", h, k, x));
            }
        }
    }
    all_lines.sort();
    let all_path = format!("{}/all", rld);
    let _ = write_lines(&all_path, &all_lines);
    let all_set: HashSet<(String, String)> = all_lines
        .iter()
        .filter_map(|l| {
            let mut it = l.splitn(4, '|');
            Some((it.next()?.to_string(), it.next()?.to_string()))
        })
        .collect();

    let mut rk_lines: Vec<String> = Vec::new();
    let mut cand_keys: BTreeSet<String> = BTreeSet::new();
    let keywords: Vec<String> = RLKEY.split('|').map(|x| x.to_ascii_lowercase()).collect();
    for l in &all_lines {
        let parts: Vec<&str> = l.splitn(4, '|').collect();
        if parts.len() < 4 {
            continue;
        }
        let (hz, ns, key, val) = (parts[0], parts[1], parts[2], parts[3]);
        if hz.is_empty() || !hz.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        if ns.is_empty() || !ns.bytes().all(|b| b.is_ascii_lowercase()) {
            continue;
        }
        let kl = key.to_ascii_lowercase();
        if !keywords.iter().any(|kw| kl.contains(kw)) {
            continue;
        }
        if ns == "system" && (key == "min_refresh_rate" || key == "peak_refresh_rate") {
            continue;
        }
        rk_lines.push(l.clone());
        cand_keys.insert(format!("{}|{}", ns, key));
    }
    let nk = cand_keys.len();
    let na = all_set.len();
    let rk_path = dpath("romkeys");
    let rk_t = format!("{}.t", rk_path);
    if nk == 0 {
        let _ = fs::remove_file(&rk_t);
        let _ = fs::remove_file(&rk_path);
        return format!(
            "ERR|tidak ada kunci terkait layar yang berubah ({} kunci lain berubah: lihat 'rlearn show all', pilih dengan 'rlearn add <ns> <kunci>')",
            na
        );
    }
    if nk > RLMAX {
        let _ = fs::remove_file(&rk_t);
        let _ = fs::remove_file(&rk_path);
        return format!(
            "ERR|terlalu banyak kunci berubah ({} > {}), kemungkinan ada pengaturan lain ikut berubah. Ulangi snapshot tanpa menyentuh pengaturan lain. (lihat: rlearn show all)",
            nk, RLMAX
        );
    }
    rk_lines.sort();
    rk_lines.dedup();
    let _ = write_lines(&rk_path, &rk_lines);
    let mut out = format!(
        "OK|{} kunci dipelajari dari {} snapshot ({}Hz); total berubah {}",
        nk,
        snaps.len(),
        hzl.join(" "),
        na
    );
    for k in cand_keys {
        out.push_str(&format!("\nKUNCI|{}", k));
    }
    out
}

fn rl_show(all: bool) -> String {
    if all {
        let p = dpath("rl/all");
        if fs::metadata(&p).map(|m| m.len() > 0).unwrap_or(false) {
            read(&p)
        } else {
            "ERR|belum ada hasil, jalankan: rlearn build".into()
        }
    } else {
        let p = dpath("romkeys");
        if fs::metadata(&p).map(|m| m.len() > 0).unwrap_or(false) {
            read(&p)
        } else {
            "ERR|belum ada kunci yang dipelajari".into()
        }
    }
}

fn rl_add(ns: &str, key: &str) -> String {
    if key.is_empty() {
        return "ERR|pakai: rlearn add <system|secure|global> <kunci>".into();
    }
    let all = dpath("rl/all");
    if !fs::metadata(&all).map(|m| m.len() > 0).unwrap_or(false) {
        return "ERR|belum ada hasil, jalankan: rlearn build".into();
    }
    let mut hits = Vec::new();
    for l in read(&all).lines() {
        let p: Vec<&str> = l.split('|').collect();
        if p.len() >= 3 && p[1] == ns && p[2] == key {
            hits.push(l.to_string());
        }
    }
    if hits.is_empty() {
        return format!("ERR|{} {} tidak ada di daftar perubahan", ns, key);
    }
    let rk = dpath("romkeys");
    let mut lines: Vec<String> = read(&rk).lines().map(|s| s.to_string()).collect();
    lines.extend(hits);
    lines.sort();
    lines.dedup();
    let tmp = format!("{}.t", rk);
    let _ = write_lines(&tmp, &lines);
    let _ = fs::rename(&tmp, &rk);
    format!("OK|{} {} ditambahkan", ns, key)
}

fn rom_pick(hz: &str) -> Option<String> {
    let rk = dpath("romkeys");
    if !fs::metadata(&rk).map(|m| m.len() > 0).unwrap_or(false) {
        return None;
    }
    let target = hz.parse::<f64>().ok()?;
    let mut vals: Vec<(f64, String)> = Vec::new();
    for l in read(&rk).lines() {
        let f = l.split('|').next().unwrap_or("");
        if let Ok(v) = f.parse::<f64>() {
            if !vals.iter().any(|(x, _)| (*x - v).abs() < 1e-9) {
                vals.push((v, f.to_string()));
            }
        }
    }
    vals.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut p: Option<String> = None;
    for (v, raw) in &vals {
        if *v >= target {
            p = Some(raw.clone());
            break;
        }
    }
    if p.is_none() {
        p = vals.last().map(|(_, s)| s.clone());
    }
    p
}

pub fn rom_apply(hz: &str) {
    let rk = dpath("romkeys");
    if !fs::metadata(&rk).map(|m| m.len() > 0).unwrap_or(false) {
        return;
    }
    let Some(p) = rom_pick(hz) else { return };
    for l in read(&rk).lines() {
        let parts: Vec<&str> = l.splitn(4, '|').collect();
        if parts.len() < 4 || parts[0] != p {
            continue;
        }
        let (ns, k, v) = (parts[1], parts[2], parts[3]);
        if v == "__null__" {
            sdel(ns, k);
        } else {
            sput(ns, k, v);
        }
    }
}

pub fn rom_ok(hz: &str) -> bool {
    let rk = dpath("romkeys");
    if !fs::metadata(&rk).map(|m| m.len() > 0).unwrap_or(false) {
        return true;
    }
    let Some(p) = rom_pick(hz) else { return true };
    let lines: Vec<String> = read(&rk).lines().map(|s| s.to_string()).collect();
    for ns in ["system", "secure", "global"] {
        let has = lines.iter().any(|l| {
            let f: Vec<&str> = l.splitn(4, '|').collect();
            f.len() >= 4 && f[0] == p && f[1] == ns
        });
        if !has {
            continue;
        }
        let cur = out("settings", &["list", ns]);
        let cur_lines: Vec<&str> = cur.lines().collect();
        for l in &lines {
            let f: Vec<&str> = l.splitn(4, '|').collect();
            if f.len() < 4 || f[0] != p || f[1] != ns {
                continue;
            }
            let (k, v) = (f[2], f[3]);
            if v == "__null__" {
                if cur_lines.iter().any(|x| x.starts_with(&format!("{}=", k))) {
                    return false;
                }
            } else if !cur_lines.iter().any(|x| *x == format!("{}={}", k, v)) {
                return false;
            }
        }
    }
    true
}

pub fn rlearn(args: &[String]) -> String {
    let g = |i: usize| args.get(i).map(String::as_str).unwrap_or("");
    match g(0) {
        "snap" => rl_snap(g(1)),
        "build" => rl_build(),
        "show" => rl_show(g(1) == "all"),
        "add" => rl_add(g(1), g(2)),
        "clear" => {
            let _ = fs::remove_dir_all(dpath("rl"));
            let _ = fs::remove_file(dpath("romkeys"));
            "OK".into()
        }
        _ => "ERR|pakai: rlearn {snap <Hz> | build | show [all] | add <ns> <kunci> | clear}".into(),
    }
}

// ---------------------------------------------------------------------------
// iosched
// ---------------------------------------------------------------------------
pub fn ios_nodes() -> Vec<String> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir("/sys/block") else { return out };
    let mut names: Vec<String> = rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    let one_sd = |n: &str| n.len() == 3 && n.starts_with("sd") && n.as_bytes()[2].is_ascii_lowercase();
    let two_sd = |n: &str| n.len() == 4 && n.starts_with("sd") && n.as_bytes()[2].is_ascii_lowercase() && n.as_bytes()[3].is_ascii_lowercase();
    let mmc = |n: &str| n.len() == 7 && n.starts_with("mmcblk") && n.as_bytes()[6].is_ascii_digit();
    for f in [&one_sd as &dyn Fn(&str) -> bool, &two_sd, &mmc] {
        for n in &names {
            if f(n) {
                let q = format!("/sys/block/{}/queue/scheduler", n);
                if util::exists(&q) {
                    out.push(q);
                }
            }
        }
    }
    out
}

pub fn ios_list() -> String {
    if let Some(q) = ios_nodes().first() {
        read(q).chars().filter(|c| *c != '[' && *c != ']').collect()
    } else {
        String::new()
    }
}

pub fn ios_cur() -> String {
    if let Some(q) = ios_nodes().first() {
        let o = read(q);
        if let Some(a) = o.find('[') {
            if let Some(b) = o[a + 1..].find(']') {
                return o[a + 1..a + 1 + b].to_string();
            }
        }
        return o.trim().to_string();
    }
    String::new()
}

pub fn ios_set(name: &str) -> String {
    let list = ios_list();
    if !format!(" {} ", list).contains(&format!(" {} ", name)) {
        return format!("ERR|scheduler {} tidak tersedia", name);
    }
    for q in ios_nodes() {
        w(name, &q);
    }
    let pxv = dpath("pxvals");
    if util::exists(&pxv) {
        let kept: Vec<String> = read(&pxv)
            .lines()
            .filter(|l| !l.contains("/queue/scheduler|"))
            .map(|s| s.to_string())
            .collect();
        let tmp = format!("{}.t", pxv);
        let _ = write_lines(&tmp, &kept);
        let _ = fs::rename(&tmp, &pxv);
    }
    set_cfg("IOSCHED", name);
    format!("OK|{}", ios_cur())
}

pub fn ios_boot() {
    let v = cfgv("IOSCHED");
    if !v.is_empty() {
        let _ = ios_set(&v);
    }
}

// ---------------------------------------------------------------------------
// renderer (HWUI) / rend_apply
// ---------------------------------------------------------------------------
pub fn rd_del(k: &str) {
    if !ok("resetprop", &["--delete", k]) {
        let _ = cmd("setprop", &[k, ""]);
    }
}

pub fn rd_set(k: &str, v: &str) {
    if !ok("resetprop", &["-n", k, v]) {
        let _ = cmd("setprop", &[k, v]);
    }
}

pub fn renderer(args: &[String]) -> String {
    let g = |i: usize| args.get(i).map(String::as_str).unwrap_or("");
    match g(0) {
        "get" => format!("RND|{}|{}", cfgv("HWUI_R"), getprop("debug.hwui.renderer")),
        "set" => {
            let v = g(1);
            match v {
                "default" | "skiavk" | "skiavk_threaded" | "skiagl" | "skiagl_threaded" => {
                    if v == "default" {
                        set_cfg("HWUI_R", "");
                        let _ = cmd("setprop", &["debug.hwui.renderer", ""]);
                    } else {
                        set_cfg("HWUI_R", v);
                        renderer_apply();
                    }
                    format!("OK|{}", v)
                }
                _ => "ERR|renderer tidak dikenal".into(),
            }
        }
        "apply" => {
            renderer_apply();
            String::new()
        }
        _ => String::new(),
    }
}

fn renderer_apply() {
    let mut r = cfgv("HWUI_R");
    if r.is_empty() {
        return;
    }
    if let Some(base) = r.strip_suffix("_threaded") {
        let _ = cmd("setprop", &["debug.renderengine.backend", &format!("{}threaded", base)]);
        r = base.to_string();
    }
    let _ = cmd("setprop", &["debug.hwui.renderer", &r]);
}

pub fn rend_apply(name: &str) -> String {
    match name {
        "default" => {
            rd_del("debug.hwui.renderer");
            rd_del("debug.skia.threaded_mode");
            rd_del("debug.hwui.render_thread");
        }
        "skiavk" | "skiagl" => {
            rd_set("debug.hwui.renderer", name);
            rd_del("debug.skia.threaded_mode");
            rd_del("debug.hwui.render_thread");
        }
        "skiavkt" => {
            rd_set("debug.hwui.renderer", "skiavk");
            rd_set("debug.skia.threaded_mode", "true");
            rd_set("debug.hwui.render_thread", "true");
        }
        "skiaglt" => {
            rd_set("debug.hwui.renderer", "skiagl");
            rd_set("debug.skia.threaded_mode", "true");
            rd_set("debug.hwui.render_thread", "true");
        }
        _ => return "ERR|renderer tidak dikenal".into(),
    }
    set_cfg("RENDERER", name);
    format!("OK|{}", name)
}

pub fn rend_boot() {
    let v = cfgv("RENDERER");
    if !v.is_empty() && v != "default" {
        let _ = rend_apply(&v);
    }
}

// ---------------------------------------------------------------------------
// Tuning governor / scheduler
// ---------------------------------------------------------------------------
pub fn tune_info() -> String {
    let ps = mode::policies();
    let p = ps.first().map(String::as_str).unwrap_or("");
    let mut o = format!(
        "TUNE|C|{}|{}",
        if p.is_empty() { String::new() } else { read(&format!("{}/scaling_available_governors", p)) },
        if p.is_empty() { String::new() } else { read(&format!("{}/scaling_governor", p)) }
    );
    o.push_str(&format!("\nTUNE|I|{}|{}", ios_list(), ios_cur()));
    if let Some(g) = mode::gpu_dir() {
        o.push_str(&format!("\nTUNE|G|{}|{}", read(&format!("{}/available_governors", g)), read(&format!("{}/governor", g))));
    }
    o
}

pub fn tune_w(kind: &str, val: &str) {
    match kind {
        "C" => {
            for p in mode::policies() {
                let av = read(&format!("{}/scaling_available_governors", p));
                if format!(" {} ", av).contains(&format!(" {} ", val)) {
                    w(val, &format!("{}/scaling_governor", p));
                }
            }
        }
        "I" | "H" | "I " => {}
        _ => {}
    }
    match kind {
        "I" => {
            let list = ios_list();
            if format!(" {} ", list).contains(&format!(" {} ", val)) {
                for q in ios_nodes() {
                    w(val, &q);
                }
            }
        }
        "H" | "G" => {
            if let Some(g) = mode::gpu_dir() {
                let av = read(&format!("{}/available_governors", g));
                if format!(" {} ", av).contains(&format!(" {} ", val)) {
                    w(val, &format!("{}/governor", g));
                }
            }
        }
        _ => {}
    }
}

pub fn tune_cur(kind: &str) -> String {
    match kind {
        "C" => mode::policies().first().map(|p| read(&format!("{}/scaling_governor", p))).unwrap_or_default(),
        "I" => ios_cur(),
        "H" => mode::gpu_dir().map(|g| read(&format!("{}/governor", g))).unwrap_or_default(),
        _ => String::new(),
    }
}

pub fn tune_enter(pkg: &str) {
    let _ = write_raw(&dpath("tune_prev"), "");
    for k in ["C", "I", "H"] {
        let v = cfgv(&format!("T{}_{}", k, pkg));
        if v.is_empty() {
            continue;
        }
        append_line(&dpath("tune_prev"), &format!("{} {}", k, tune_cur(k)));
        tune_w(k, &v);
    }
}

pub fn tune_leave() {
    let f = dpath("tune_prev");
    if !util::exists(&f) {
        return;
    }
    for l in read(&f).lines() {
        let mut it = l.split_whitespace();
        let k = it.next().unwrap_or("");
        let v = it.next().unwrap_or("");
        if !v.is_empty() {
            tune_w(k, v);
        }
    }
    let _ = fs::remove_file(f);
}

pub fn tune_get(pkg: &str) -> String {
    format!("TG|{}|{}|{}", cfgv(&format!("TC_{}", pkg)), cfgv(&format!("TI_{}", pkg)), cfgv(&format!("TH_{}", pkg)))
}

pub fn gp_tune(args: &[String]) -> String {
    let g = |i: usize| args.get(i).map(String::as_str).unwrap_or("");
    let (pkg, kind, val) = (g(0), g(1), g(2));
    if pkg.is_empty() || !pkg.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_') {
        return "ERR|paket tidak valid".into();
    }
    if !matches!(kind, "C" | "I" | "H") {
        return "ERR|jenis tidak dikenal".into();
    }
    if val == "-" {
        set_cfg(&format!("T{}_{}", kind, pkg), "");
    } else if val.is_empty() || !val.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-')) {
        return "ERR|nilai tidak valid".into();
    } else {
        set_cfg(&format!("T{}_{}", kind, pkg), val);
    }
    if util::read_line(&dpath("ingame")).unwrap_or_default() == pkg {
        tune_leave();
        tune_enter(pkg);
    }
    "OK".into()
}

pub fn govcfg(args: &[String]) -> String {
    let g = |i: usize| args.get(i).map(String::as_str).unwrap_or("");
    match g(0) {
        "get" => {
            let mut o = Vec::new();
            for t in ["C", "I", "G"] {
                for m in ["balance", "perf", "eco"] {
                    o.push(format!("GOV|{}|{}|{}", t, m, cfgv(&format!("GOV{}_{}", t, m))));
                }
            }
            o.push(format!("GOV|CAP|-|{}", cfgv("CAPF")));
            o.join("\n")
        }
        "set" => {
            let (t, m, v) = (g(1), g(2), g(3));
            if !matches!(t, "C" | "I" | "G") {
                return "ERR|jenis tidak dikenal".into();
            }
            if !matches!(m, "balance" | "perf" | "eco") {
                return "ERR|profil tidak dikenal".into();
            }
            if v.is_empty() || v == "-" {
                set_cfg(&format!("GOV{}_{}", t, m), "");
            } else if !v.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b':' | b'-')) {
                return "ERR|nilai tidak valid".into();
            } else {
                set_cfg(&format!("GOV{}_{}", t, m), v);
            }
            let cur = mode::curmode();
            if cur == m {
                mode::cpu_mode(&cur);
                mode::gpu_mode(&cur);
            }
            format!("OK|{} {}", t, m)
        }
        "cap" => {
            let v = g(1);
            if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) {
                return "ERR|angka 0-40".into();
            }
            let mut n = v.parse::<i64>().unwrap_or(0);
            if n > 40 {
                n = 40;
            }
            set_cfg("CAPF", &n.to_string());
            let cur = mode::curmode();
            if matches!(cur.as_str(), "perf" | "plite" | "balance" | "eco") {
                mode::cpu_mode(&cur);
            }
            format!("OK|cap {}", n)
        }
        _ => String::new(),
    }
}

// ---------------------------------------------------------------------------
// FPSGO
// ---------------------------------------------------------------------------
use std::sync::OnceLock;

fn find_file_depth(base: &str, name: &str, maxdepth: usize) -> Option<String> {
    fn rec(dir: &str, name: &str, depth: usize, max: usize) -> Option<String> {
        if depth > max {
            return None;
        }
        let Ok(rd) = fs::read_dir(dir) else { return None };
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let p = e.path();
            let nm = e.file_name().to_string_lossy().into_owned();
            if nm == name && e.file_type().map(|t| t.is_file()).unwrap_or(false) {
                return Some(p.to_string_lossy().into_owned());
            }
        }
        if depth == max {
            return None;
        }
        for e in fs::read_dir(dir).ok()? .flatten() {
            if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                if let Some(r) = rec(&e.path().to_string_lossy(), name, depth + 1, max) {
                    return Some(r);
                }
            }
        }
        None
    }
    rec(base, name, 1, maxdepth)
}

pub fn fpsgo_node() -> String {
    static N: OnceLock<String> = OnceLock::new();
    N.get_or_init(|| {
        let p = "/sys/kernel/fpsgo/common/fpsgo_enable";
        if util::exists(p) {
            return p.to_string();
        }
        for d in [
            "/sys/kernel/fpsgo",
            "/sys/kernel/fpsgo_v2",
            "/sys/kernel/mtk_fpsgo",
            "/sys/module/mtk_fpsgo",
            "/sys/module/fpsgo",
            "/sys/kernel/debug/fpsgo",
            "/proc/fpsgo",
        ] {
            if !util::exists(d) {
                continue;
            }
            if let Some(f) = find_file_depth(d, "fpsgo_enable", 3) {
                return f;
            }
        }
        String::new()
    })
    .clone()
}

pub fn fpsgo_supported() -> bool {
    let n = fpsgo_node();
    if !n.is_empty() && util::exists(&n) {
        return true;
    }
    for p in [
        "/sys/kernel/ged/hal/current_freqency",
        "/sys/kernel/gpu/gpu_clock",
        "/proc/perfmgr/syslimiter/syslimiter_force_disable",
        "/proc/cpufreq/cpufreq_cci_mode",
    ] {
        if util::exists(p) {
            return true;
        }
    }
    false
}

pub fn fpsgo_alt() -> bool {
    if util::exists(&dpath("fpsgo_ro")) {
        return true;
    }
    !fpsgo_supported()
}

pub fn fpsgo_set(on: &str) -> Result<(), String> {
    let n = fpsgo_node();
    if n.is_empty() {
        return Err("node FPSGO tidak ada".into());
    }
    let v = if on == "on" { "0" } else { "1" };
    let mut last = String::new();
    for _ in 0..3 {
        let _ = fs::set_permissions(&n, fs::Permissions::from_mode(0o644));
        match fs::OpenOptions::new().write(true).truncate(true).open(&n) {
            Ok(mut f) => {
                use std::io::Write;
                if let Err(e) = f.write_all(format!("{}\n", v).as_bytes()) {
                    last = e.to_string();
                }
            }
            Err(e) => last = e.to_string(),
        }
        sleep_ms(300);
        if read(&n) == v {
            return Ok(());
        }
    }
    Err(last)
}

fn fpsgo_extra_nodes() -> Vec<String> {
    let mut out = Vec::new();
    let bases = [
        "/sys/kernel/fpsgo",
        "/sys/kernel/fpsgo_v2",
        "/sys/kernel/mtk_fpsgo",
        "/sys/module/fpsgo/parameters",
        "/sys/module/mtk_fpsgo/parameters",
    ];
    fn walk(dir: &str, depth: usize, base: &str, out: &mut Vec<String>) {
        if depth > 3 {
            return;
        }
        let Ok(rd) = fs::read_dir(dir) else { return };
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let p = e.path();
            let ps = p.to_string_lossy().into_owned();
            let ft = match e.file_type() { Ok(t) => t, Err(_) => continue };
            if ft.is_file() {
                let nm = e.file_name().to_string_lossy().into_owned();
                let rel = ps.strip_prefix(base).unwrap_or(&ps);
                if nm == "switch_idleprefer" || rel.ends_with("/minitop/enable") || ps.ends_with("minitop/enable") {
                    out.push(ps.clone());
                }
            } else if ft.is_dir() && depth < 3 {
                walk(&ps, depth + 1, base, out);
            }
        }
    }
    for b in bases {
        if util::exists(b) {
            walk(b, 1, b, &mut out);
        }
    }
    out
}

pub fn fpsgo_x(on: bool) {
    let fpx = dpath("fpsgo.orig");
    if on {
        touch(&fpx);
        for n in fpsgo_extra_nodes() {
            if !has_line_with_prefix(&fpx, &format!("{}|", n)) {
                append_line(&fpx, &format!("{}|{}", n, read(&n)));
            }
            let _ = fs::set_permissions(&n, fs::Permissions::from_mode(0o644));
            let _ = fs::write(&n, "0\n");
        }
    } else if util::exists(&fpx) {
        for l in read(&fpx).lines() {
            let Some((n, v)) = l.split_once('|') else { continue };
            if !n.is_empty() && !v.is_empty() && util::exists(n) {
                let _ = fs::set_permissions(n, fs::Permissions::from_mode(0o644));
                let _ = fs::write(n, format!("{}\n", v));
            }
        }
        let _ = fs::remove_file(fpx);
    }
}

fn ns_prefix() -> Vec<String> {
    if need("nsenter") {
        vec![
            "nsenter".into(),
            "--mount=/proc/1/ns/mnt".into(),
            "--".into(),
        ]
    } else {
        Vec::new()
    }
}

pub fn fpsgo_seal(on: bool) {
    let sd = dpath("seal");
    if on {
        if cfgv("FPSGO_SEAL") == "off" {
            return;
        }
        mkdir(&sd);
        if need("magiskpolicy") {
            let _ = cmd("magiskpolicy", &["--live", "allow * sysfs file mounton"]);
        } else if need("ksud") {
            let _ = cmd("ksud", &["sepolicy", "patch", "allow * sysfs file mounton"]);
        }
        let mut nodes = Vec::new();
        let n0 = fpsgo_node();
        if !n0.is_empty() {
            nodes.push(n0);
        }
        nodes.extend(fpsgo_extra_nodes());
        let mounts = read("/proc/1/mounts");
        for n in nodes {
            if !util::exists(&n) {
                continue;
            }
            if mounts.contains(&format!(" {} ", n)) {
                continue;
            }
            let sf = format!("{}/{}", sd, n.replace('/', "_"));
            let _ = write_raw(&sf, "0\n");
            let _ = fs::set_permissions(&sf, fs::Permissions::from_mode(0o666));
            let pre = ns_prefix();
            let mut args: Vec<&str> = pre.iter().map(String::as_str).collect();
            args.extend(["mount", "-o", "bind", &sf, &n]);
            if ok("sh", &["-c", &format!("{} >/dev/null 2>&1", quoted_cmd(args[0], &args[1..]))]) {
                append_line(&format!("{}/list", sd), &n);
            }
        }
    } else {
        let listf = format!("{}/list", sd);
        if util::exists(&listf) {
            let pre = ns_prefix();
            for n in read(&listf).lines() {
                if n.is_empty() {
                    continue;
                }
                let mut args: Vec<&str> = pre.iter().map(String::as_str).collect();
                args.push("umount");
                args.push(n);
                if !ok(args[0], &args[1..]) {
                    let mut a2: Vec<&str> = pre.iter().map(String::as_str).collect();
                    a2.extend(["umount", "-l", n]);
                    let _ = cmd(a2[0], &a2[1..]);
                }
            }
        }
        let _ = fs::remove_dir_all(&sd);
    }
}

pub fn fpsgo_keep() {
    let n = fpsgo_node();
    if n.is_empty() {
        return;
    }
    let s = match fs::read_to_string(&n) {
        Ok(s) => s,
        Err(_) => return,
    };
    if s.trim() != "0" {
        let _ = fs::write(&n, "0\n");
    }
}

// ---------------------------------------------------------------------------
// DRAM (dvfsrc)
// ---------------------------------------------------------------------------
fn dram_dir() -> Option<String> {
    let rd = fs::read_dir("/sys/class/devfreq").ok()?;
    let mut names: Vec<String> = rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    for n in names {
        if n.contains("dvfsrc") {
            let d = format!("/sys/class/devfreq/{}", n);
            if fs::metadata(format!("{}/available_frequencies", d)).is_ok() && util::exists(&format!("{}/min_freq", d)) {
                return Some(d);
            }
        }
    }
    None
}

pub fn dram_list() -> String {
    let Some(d) = dram_dir() else { return String::new() };
    let mut v: Vec<i64> = read(&format!("{}/available_frequencies", d))
        .split_whitespace()
        .filter_map(|x| x.parse::<i64>().ok())
        .collect();
    v.sort();
    v.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(" ")
}

pub fn dram_status() -> String {
    let Some(d) = dram_dir() else { return "DRAM|no".into() };
    let mt = crate::sys::meminfo_kb("MemTotal") / 1024;
    format!(
        "DRAM|yes|{}|{}|{}|{}|{}|{}",
        dram_list(),
        read(&format!("{}/cur_freq", d)),
        read(&format!("{}/min_freq", d)),
        read(&format!("{}/max_freq", d)),
        cfgv("DRAM_LOCK"),
        mt
    )
}

fn dram_unlock() -> String {
    let Some(d) = dram_dir() else {
        return "ERR|node DRAM (DVFSRC devfreq) tidak ditemukan di kernel ini".into();
    };
    let f = dpath("dram");
    let (mn, mx) = if util::exists(&f) {
        let s = read_first(&f);
        let mut it = s.split('|');
        (it.next().unwrap_or("").to_string(), it.next().unwrap_or("").to_string())
    } else {
        let l = dram_list();
        let mn = l.split(' ').next().unwrap_or("").to_string();
        let mx = l.rsplit(' ').next().unwrap_or("").to_string();
        (mn, mx)
    };
    if !mx.is_empty() {
        let _ = w(&mx, &format!("{}/max_freq", d));
    }
    if !mn.is_empty() {
        let _ = w(&mn, &format!("{}/min_freq", d));
    }
    let _ = fs::remove_file(&f);
    set_cfg("DRAM_LOCK", "");
    "OK".into()
}

pub fn dram_lock(hz: &str) -> String {
    let Some(d) = dram_dir() else {
        return "ERR|node DRAM (DVFSRC devfreq) tidak ditemukan di kernel ini".into();
    };
    let list = dram_list();
    if !format!(" {} ", list).contains(&format!(" {} ", hz)) {
        return format!("ERR|frekuensi {} tidak ada di daftar HP ini", hz);
    }
    let f = dpath("dram");
    if !util::exists(&f) {
        let _ = write_force(&f, &format!("{}|{}", read(&format!("{}/min_freq", d)), read(&format!("{}/max_freq", d))));
    }
    let s = read_first(&f);
    let mut it = s.split('|');
    let mn = it.next().unwrap_or("").to_string();
    let mx = it.next().unwrap_or("").to_string();
    if !mx.is_empty() {
        let _ = w(&mx, &format!("{}/max_freq", d));
    }
    let mut err = String::new();
    if let Err(e) = fs::write(format!("{}/min_freq", d), format!("{}\n", hz)) {
        err = e.to_string();
    }
    sleep_ms(200);
    if read(&format!("{}/min_freq", d)) != hz {
        let msg = if err.is_empty() { "nilai dikembalikan sistem".to_string() } else { err };
        let clean = sanitize_pipe(&msg);
        return format!("ERR|DRAM menolak kunci: {}", truncate_chars(&clean, 80));
    }
    set_cfg("DRAM_LOCK", hz);
    format!("OK|{}", read(&format!("{}/cur_freq", d)))
}

pub fn dram_set(arg: &str) -> String {
    if arg == "auto" {
        dram_unlock()
    } else if arg.is_empty() || !arg.bytes().all(|b| b.is_ascii_digit()) {
        "ERR|nilai tidak valid".into()
    } else {
        dram_lock(arg)
    }
}

// ---------------------------------------------------------------------------
// GED
// ---------------------------------------------------------------------------
const GEDD: &str = "/sys/kernel/ged/hal";
const GEDN: [&str; 4] = [
    "loading_base_dvfs_step",
    "loading_stride_size",
    "loading_window_size",
    "gpu_boost_level",
];

pub fn ged_status() -> String {
    if util::exists(&format!("{}/gpu_boost_level", GEDD)) {
        format!("GED|yes|{}|{}", cfgv("GED_LV"), read(&format!("{}/gpu_boost_level", GEDD)))
    } else {
        "GED|no".into()
    }
}

pub fn ged_set(level: &str) -> String {
    if !util::exists(&format!("{}/gpu_boost_level", GEDD)) {
        return "ERR|node GED tidak ditemukan (bukan GPU MediaTek)".into();
    }
    let f = dpath("ged");
    if level == "auto" {
        if util::exists(&f) {
            for l in read(&f).lines() {
                let Some((n, v)) = l.split_once('|') else { continue };
                if !v.is_empty() {
                    let _ = w(v, &format!("{}/{}", GEDD, n));
                }
            }
            let _ = fs::remove_file(&f);
        }
        set_cfg("GED_LV", "");
        if mode::gpu_dir().is_some() {
            mode::gpu_mode(&mode::curmode());
        }
        return "OK".into();
    }
    let vals: [&str; 4] = match level {
        "tinggi" => ["4", "2", "8", "50"],
        "maks" => ["2", "1", "16", "100"],
        _ => return "ERR|level tidak dikenal".into(),
    };
    if !util::exists(&f) {
        let mut lines = Vec::new();
        for n in GEDN {
            lines.push(format!("{}|{}", n, read(&format!("{}/{}", GEDD, n))));
        }
        let _ = write_lines(&f, &lines);
    }
    for (i, n) in GEDN.iter().enumerate() {
        let _ = w(vals[i], &format!("{}/{}", GEDD, n));
    }
    sleep_ms(200);
    let v4 = vals[3];
    let cur = read(&format!("{}/gpu_boost_level", GEDD));
    if cur != v4 {
        return format!("ERR|GED menolak nilai (sekarang: {})", cur);
    }
    set_cfg("GED_LV", level);
    mode::ged_floor(&mode::curmode(), &mode::GpuInfo { dir: mode::gpu_dir(), gpufreq_opp: util::exists("/proc/gpufreq/gpufreq_opp_freq") });
    "OK".into()
}

// ---------------------------------------------------------------------------
// GFPS (Android 15 default frame rate disable)
// ---------------------------------------------------------------------------
const GFPP: &str = "debug.graphics.game_default_frame_rate.disabled";

pub fn gfps_on() -> String {
    let sdk = getprop("ro.build.version.sdk").parse::<i64>().unwrap_or(0);
    if sdk < 35 {
        return "ERR|Butuh Android 15 atau lebih baru".into();
    }
    let f = dpath("gfps");
    if !util::exists(&f) {
        let _ = write_raw(&f, &format!("{}\n", getprop(GFPP)));
    }
    if !ok("resetprop", &["-n", GFPP, "true"]) {
        let _ = cmd("setprop", &[GFPP, "true"]);
    }
    "OK".into()
}

pub fn gfps_off() -> String {
    let f = dpath("gfps");
    if util::exists(&f) {
        let o = read(&f);
        let _ = fs::remove_file(&f);
        if !o.is_empty() {
            if !ok("resetprop", &["-n", GFPP, &o]) {
                let _ = cmd("setprop", &[GFPP, &o]);
            }
        } else if !ok("resetprop", &["--delete", GFPP]) {
            let _ = cmd("resetprop", &["-n", GFPP, "false"]);
        }
    }
    "OK".into()
}
