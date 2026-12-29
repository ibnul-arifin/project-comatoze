//! Konfigurasi per game dalam satu berkas JSON: lihat (export) dan pulihkan (import).
//! Penyimpanan aslinya tetap berkas `config` (kunci GP*_<paket>, GFXS_, TC_/TI_/TH_), jadi UI dan skrip lama
//! tidak berubah. JSON ini tampilan yang rapi + cadangan yang bisa dipindah antar perangkat.
use crate::json::{self, q, J};
use crate::util::*;
use std::collections::HashMap;
use std::fs;

/// (nama di JSON, kunci config)
pub const OPTS: &[(&str, &str)] = &[
    ("thread_pin", "GPT"),
    ("frame_pacing", "GPF"),
    ("clean_ram", "GPC"),
    ("thermal_off", "GPE"),
    ("dnd", "GPD"),
    ("record_fps", "GPR"),
    ("net_boost", "GPN"),
    ("gpu_oc", "GPO"),
    ("block_camera", "GPK"),
    ("block_call", "GPL"),
    ("bypass_charge", "GPB"),
    ("preload", "GPP"),
    ("touch_boost", "GPQ"),
    ("wifi_lowlat", "GPW"),
    ("fast_load", "GPJ"),
    ("no_fpsgo", "GPS"),
    ("unlock_fps", "GPY"),
    ("overlay", "GPV"),
];
const TUNE: &[(&str, &str)] = &[("cpu_gov", "TC"), ("io_sched", "TI"), ("gpu_gov", "TH")];
const MODES: &[&str] = &["perf", "plite", "balance", "eco", "skip"];
const GMODES: &[&str] = &["perf", "std", "batt"];
const MAX_FILE: u64 = 1_048_576;

type Cfg = HashMap<String, String>;

fn parse_cfg(text: &str) -> Cfg {
    let mut m = Cfg::new();
    for l in text.lines() {
        if let Some((k, v)) = l.split_once('=') {
            // sama dengan getcfg di skrip: nilai = sampai '=' berikutnya
            m.entry(k.to_string()).or_insert_with(|| v.split('=').next().unwrap_or("").to_string());
        }
    }
    m
}

fn load_cfg() -> Cfg {
    parse_cfg(&fs::read_to_string(dpath("config")).unwrap_or_default())
}

fn games_list() -> Vec<String> {
    fs::read_to_string(dpath("games.txt")).unwrap_or_default().lines().map(|l| l.trim().to_string()).filter(|l| pkg_ok(l)).collect()
}

fn val<'a>(c: &'a Cfg, k: &str, p: &str) -> &'a str {
    c.get(&format!("{}_{}", k, p)).map(String::as_str).unwrap_or("")
}

/// Objek JSON satu game (hanya kolom yang diisi); None bila game ini tidak punya pengaturan sendiri.
fn game_obj(c: &Cfg, p: &str) -> Option<String> {
    let mut f: Vec<String> = Vec::new();
    let m = val(c, "GPM", p);
    if !m.is_empty() {
        f.push(format!("\"mode\":{}", q(m)));
    }
    if let Ok(h) = val(c, "GPH", p).parse::<i64>() {
        f.push(format!("\"hz\":{}", h));
    }
    if let Ok(s) = val(c, "GFXS", p).parse::<i64>() {
        f.push(format!("\"scale\":{}", s));
    }
    let g = val(c, "GMA", p);
    if !g.is_empty() {
        f.push(format!("\"game_mode\":{}", q(g)));
    }
    let o: Vec<String> = OPTS.iter().filter_map(|(n, k)| {
        let v = val(c, k, p);
        if v == "on" || v == "off" { Some(format!("{}:{}", q(n), q(v))) } else { None }
    }).collect();
    if !o.is_empty() {
        f.push(format!("\"opt\":{{{}}}", o.join(",")));
    }
    let t: Vec<String> = TUNE.iter().filter_map(|(n, k)| {
        let v = val(c, k, p);
        if v.is_empty() { None } else { Some(format!("{}:{}", q(n), q(v))) }
    }).collect();
    if !t.is_empty() {
        f.push(format!("\"tune\":{{{}}}", t.join(",")));
    }
    if f.is_empty() { None } else { Some(format!("{{{}}}", f.join(","))) }
}

fn export_from(c: &Cfg, list: &[String], t: u64) -> String {
    let rows: Vec<String> = list.iter().filter_map(|p| game_obj(c, p).map(|o| format!("{}:{}", q(p), o))).collect();
    format!(
        "{{\"format\":\"comatoze-games\",\"version\":1,\"exported\":{},\"list\":[{}],\"games\":{{\n{}\n}}}}\n",
        t,
        list.iter().map(|p| q(p)).collect::<Vec<_>>().join(","),
        rows.join(",\n")
    )
}

/// Seluruh konfigurasi game saat ini sebagai JSON.
pub fn export_json() -> String {
    export_from(&load_cfg(), &games_list(), epoch())
}

pub struct Plan {
    pub sets: Vec<(String, Option<String>)>,
    pub games: usize,
    pub warn: Vec<String>,
}

fn word_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= 40 && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

/// Nilai teks -> Some(nilai) / Some("") hapus; Null juga hapus.
fn text_of(v: &J) -> Option<String> {
    match v {
        J::Null => Some(String::new()),
        J::Str(s) => Some(s.clone()),
        _ => None,
    }
}

fn num_of(v: &J, lo: i64, hi: i64) -> Option<Option<String>> {
    match v {
        J::Null => Some(None),
        J::Num(_) => v.as_i64().filter(|n| *n >= lo && *n <= hi).map(|n| Some(n.to_string())),
        _ => None,
    }
}

/// Susun daftar perubahan config dari JSON impor. Kolom yang tidak ada di JSON dibiarkan; null / "" = hapus.
pub fn plan(text: &str) -> Result<Plan, String> {
    let root = json::parse(text).ok_or("JSON tidak valid")?;
    let games = match root.get("games") {
        Some(g) => g,
        None if root.get("format").is_none() => &root,
        None => return Err("berkas tidak berisi \"games\"".into()),
    };
    let gl = games.as_obj().ok_or("\"games\" harus berupa objek")?;
    let mut pl = Plan { sets: vec![], games: 0, warn: vec![] };
    let warn = |pl: &mut Plan, m: String| {
        if pl.warn.len() < 20 {
            pl.warn.push(m);
        }
    };
    for (pkg, g) in gl {
        if !pkg_ok(pkg) || pkg.len() > 150 {
            warn(&mut pl, format!("paket dilewati (nama tidak valid): {}", pkg.chars().take(40).collect::<String>()));
            continue;
        }
        let fields = match g.as_obj() {
            Some(f) => f,
            None => {
                warn(&mut pl, format!("{}: bukan objek", pkg));
                continue;
            }
        };
        pl.games += 1;
        let put = |pl: &mut Plan, key: &str, v: Option<String>| {
            let v = v.filter(|s| !s.is_empty());
            pl.sets.push((format!("{}_{}", key, pkg), v));
        };
        for (f, v) in fields {
            match f.as_str() {
                "mode" => match text_of(v) {
                    Some(s) if s.is_empty() || MODES.contains(&s.as_str()) => put(&mut pl, "GPM", Some(s)),
                    _ => warn(&mut pl, format!("{}: mode tidak dikenal", pkg)),
                },
                "game_mode" => match text_of(v) {
                    Some(s) if s.is_empty() || GMODES.contains(&s.as_str()) => put(&mut pl, "GMA", Some(s)),
                    _ => warn(&mut pl, format!("{}: game_mode harus perf/std/batt", pkg)),
                },
                "hz" => match num_of(v, 1, 999) {
                    Some(n) => put(&mut pl, "GPH", n),
                    None => warn(&mut pl, format!("{}: hz harus angka 1-999", pkg)),
                },
                "scale" => match num_of(v, 1, 100) {
                    Some(n) => put(&mut pl, "GFXS", n),
                    None => warn(&mut pl, format!("{}: scale harus angka 1-100", pkg)),
                },
                "opt" => match v.as_obj() {
                    Some(os) => {
                        for (n, x) in os {
                            match (OPTS.iter().find(|(a, _)| a == n), text_of(x)) {
                                (Some((_, k)), Some(s)) if s.is_empty() || s == "on" || s == "off" => put(&mut pl, k, Some(s)),
                                (None, _) => warn(&mut pl, format!("{}: opsi tidak dikenal: {}", pkg, n.chars().take(30).collect::<String>())),
                                _ => warn(&mut pl, format!("{}: nilai {} harus on/off", pkg, n)),
                            }
                        }
                    }
                    None => warn(&mut pl, format!("{}: opt harus objek", pkg)),
                },
                "tune" => match v.as_obj() {
                    Some(os) => {
                        for (n, x) in os {
                            match (TUNE.iter().find(|(a, _)| a == n), text_of(x)) {
                                (Some((_, k)), Some(s)) if s.is_empty() || word_ok(&s) => put(&mut pl, k, Some(s)),
                                (None, _) => warn(&mut pl, format!("{}: tune tidak dikenal: {}", pkg, n.chars().take(30).collect::<String>())),
                                _ => warn(&mut pl, format!("{}: nilai tune {} tidak valid", pkg, n)),
                            }
                        }
                    }
                    None => warn(&mut pl, format!("{}: tune harus objek", pkg)),
                },
                other => warn(&mut pl, format!("{}: kolom tidak dikenal: {}", pkg, other.chars().take(30).collect::<String>())),
            }
        }
    }
    Ok(pl)
}

/// Tulis perubahan ke berkas config dengan protokol kunci yang sama dengan skrip (mkdir config.lk).
pub fn apply_to(cfg_path: &str, sets: &[(String, Option<String>)]) -> bool {
    let lk = format!("{}.lk", cfg_path);
    let mut tries = 0;
    while fs::create_dir(&lk).is_err() {
        tries += 1;
        if tries > 40 {
            let _ = fs::remove_dir(&lk);
        }
        if tries > 80 {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let old = fs::read_to_string(cfg_path).unwrap_or_default();
    let mut out = String::with_capacity(old.len() + sets.len() * 24);
    for l in old.lines() {
        let k = l.split('=').next().unwrap_or("");
        if !sets.iter().any(|(sk, _)| sk == k) {
            out.push_str(l);
            out.push('\n');
        }
    }
    for (k, v) in sets {
        if let Some(v) = v {
            out.push_str(&format!("{}={}\n", k, v));
        }
    }
    let tmp = format!("{}.t.{}", cfg_path, std::process::id());
    let ok = fs::write(&tmp, out).is_ok() && fs::rename(&tmp, cfg_path).is_ok();
    if !ok {
        let _ = fs::remove_file(&tmp);
    }
    let _ = fs::remove_dir(&lk);
    ok
}

/// Lokasi berkas yang boleh dibaca/ditulis CLI: penyimpanan pengguna, tmp, atau folder modul. Tanpa "..".
pub fn path_ok(p: &str) -> bool {
    if p.contains("..") {
        return false;
    }
    ["/sdcard/", "/storage/emulated/0/", "/data/local/tmp/"].iter().any(|d| p.starts_with(d)) || p.starts_with(&format!("{}/", dir()))
}

pub fn cli(a: &[&str]) {
    match a.first().copied().unwrap_or("") {
        "export" => {
            let j = export_json();
            match a.get(1) {
                None => print!("{}", j),
                Some(p) if path_ok(p) => {
                    if let Some(d) = std::path::Path::new(p).parent() {
                        let _ = fs::create_dir_all(d);
                    }
                    if fs::write(p, &j).is_ok() {
                        println!("OK|{} game|{}", games_list().len(), p);
                    } else {
                        println!("ERR|tidak bisa menulis {}", p);
                    }
                }
                Some(_) => println!("ERR|lokasi berkas tidak diizinkan (pakai /sdcard/...)"),
            }
        }
        "get" => {
            let p = a.get(1).copied().unwrap_or("");
            if !pkg_ok(p) {
                println!("{{}}");
            } else {
                println!("{}", game_obj(&load_cfg(), p).unwrap_or_else(|| "{}".into()));
            }
        }
        "import" => {
            let p = a.get(1).copied().unwrap_or("");
            if !path_ok(p) {
                println!("ERR|lokasi berkas tidak diizinkan (pakai /sdcard/...)");
                return;
            }
            let txt = match fs::metadata(p) {
                Ok(m) if m.len() > MAX_FILE => {
                    println!("ERR|berkas terlalu besar");
                    return;
                }
                Ok(_) => fs::read_to_string(p).unwrap_or_default(),
                Err(_) => {
                    println!("ERR|berkas tidak ditemukan: {}", p);
                    return;
                }
            };
            match plan(&txt) {
                Err(e) => println!("ERR|{}", e),
                Ok(pl) => {
                    if !pl.sets.is_empty() && !apply_to(&dpath("config"), &pl.sets) {
                        println!("ERR|config sedang dipakai proses lain, coba lagi");
                        return;
                    }
                    run_quiet("sh", &[SELF_SH, "gamecfg_apply"]);
                    for w in &pl.warn {
                        println!("WARN|{}", w);
                    }
                    println!("OK|{} game|{} kunci", pl.games, pl.sets.len());
                }
            }
        }
        _ => {
            println!("ERR|pakai: gamecfg export [berkas] | get <paket> | import <berkas>");
            std::process::exit(2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_cfg() -> Cfg {
        parse_cfg("MODE=balance\nGPM_a.b=perf\nGPH_a.b=120\nGFXS_a.b=70\nGMA_a.b=perf\nGPT_a.b=on\nGPV_a.b=off\nTC_a.b=performance\nGPM_c.d=\nGPX_z=on\n")
    }

    #[test]
    fn export_shape() {
        let list = vec!["a.b".to_string(), "c.d".to_string()];
        let j = export_from(&sample_cfg(), &list, 5);
        let v = json::parse(&j).unwrap();
        assert_eq!(v.get("format").and_then(|x| x.as_str()), Some("comatoze-games"));
        let g = v.get("games").unwrap();
        let ab = g.get("a.b").unwrap();
        assert_eq!(ab.get("mode").and_then(|x| x.as_str()), Some("perf"));
        assert_eq!(ab.get("hz").and_then(|x| x.as_i64()), Some(120));
        assert_eq!(ab.get("scale").and_then(|x| x.as_i64()), Some(70));
        assert_eq!(ab.get("game_mode").and_then(|x| x.as_str()), Some("perf"));
        assert_eq!(ab.get("opt").and_then(|o| o.get("thread_pin")).and_then(|x| x.as_str()), Some("on"));
        assert_eq!(ab.get("opt").and_then(|o| o.get("overlay")).and_then(|x| x.as_str()), Some("off"));
        assert_eq!(ab.get("tune").and_then(|o| o.get("cpu_gov")).and_then(|x| x.as_str()), Some("performance"));
        assert!(g.get("c.d").is_none(), "game tanpa pengaturan tidak masuk");
    }

    #[test]
    fn roundtrip_export_then_plan() {
        let list = vec!["a.b".to_string()];
        let j = export_from(&sample_cfg(), &list, 5);
        let pl = plan(&j).unwrap();
        assert!(pl.warn.is_empty(), "{:?}", pl.warn);
        let get = |k: &str| pl.sets.iter().find(|(x, _)| x == k).map(|(_, v)| v.clone());
        assert_eq!(get("GPM_a.b"), Some(Some("perf".to_string())));
        assert_eq!(get("GPH_a.b"), Some(Some("120".to_string())));
        assert_eq!(get("GFXS_a.b"), Some(Some("70".to_string())));
        assert_eq!(get("GPT_a.b"), Some(Some("on".to_string())));
        assert_eq!(get("TC_a.b"), Some(Some("performance".to_string())));
    }

    #[test]
    fn plan_rejects_bad_values() {
        let pl = plan(r#"{"games":{"x.y":{"mode":"turbo","hz":5000,"scale":0,"game_mode":"fast","opt":{"nope":"on","dnd":"maybe"},"tune":{"cpu_gov":"a b"},"zzz":1},"bad pkg":{},"../x":{}}}"#).unwrap();
        assert!(pl.sets.is_empty(), "{:?}", pl.sets);
        assert!(pl.warn.len() >= 8);
        assert_eq!(pl.games, 1);
    }

    #[test]
    fn plan_null_and_empty_delete() {
        let pl = plan(r#"{"games":{"x.y":{"mode":"","hz":null,"opt":{"dnd":null}}}}"#).unwrap();
        assert!(pl.sets.iter().all(|(_, v)| v.is_none()));
        assert_eq!(pl.sets.len(), 3);
    }

    #[test]
    fn plan_bare_map_and_errors() {
        assert!(plan(r#"{"x.y":{"hz":90}}"#).is_ok());
        assert!(plan("not json").is_err());
        assert!(plan(r#"{"format":"comatoze-games"}"#).is_err());
        assert!(plan(r#"{"games":[1]}"#).is_err());
    }

    #[test]
    fn apply_rewrites_only_given_keys() {
        let dir = std::env::temp_dir().join(format!("comatoze_t_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let p = dir.join("config");
        fs::write(&p, "MODE=balance\nGPM_a=perf\nGPH_a=90\nTHERMAL=on\n").unwrap();
        let ps = p.to_string_lossy().to_string();
        assert!(apply_to(&ps, &[("GPM_a".into(), Some("eco".into())), ("GPH_a".into(), None), ("GPT_a".into(), Some("on".into()))]));
        let t = fs::read_to_string(&p).unwrap();
        assert!(t.contains("MODE=balance\n") && t.contains("THERMAL=on\n"));
        assert!(t.contains("GPM_a=eco\n") && t.contains("GPT_a=on\n"));
        assert!(!t.contains("GPH_a") && !t.contains("GPM_a=perf"));
        assert!(!std::path::Path::new(&format!("{}.lk", ps)).exists(), "kunci harus dilepas");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn path_policy() {
        assert!(path_ok("/sdcard/Comatoze/games.json"));
        assert!(!path_ok("/sdcard/../data/x"));
        assert!(!path_ok("/etc/passwd"));
        assert!(!path_ok("games.json"));
    }
}
