//! Mode performa (perf/plite/balance/eco), pengaturan CPU/GPU, dan watchdog penegak mode.
use super::store::*;
use crate::util::{self, dpath};
use std::fs;
use std::time::Duration;

pub const GP: &str = "/proc/gpufreq";

#[derive(Default, Clone)]
pub struct GpuInfo {
    pub dir: Option<String>,
    pub gpufreq_opp: bool,
}

pub fn gpu_dir() -> Option<String> {
    let k = "/sys/class/kgsl/kgsl-3d0/devfreq";
    if util::exists(k) {
        return Some(k.to_string());
    }
    if let Ok(rd) = fs::read_dir("/sys/class/devfreq") {
        let mut names: Vec<String> = rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        for n in names {
            let l = n.to_ascii_lowercase();
            if ["gpu", "mali", "kgsl", "g3d"].iter().any(|k| l.contains(k)) {
                return Some(format!("/sys/class/devfreq/{}", n));
            }
        }
    }
    None
}

pub fn policies() -> Vec<String> {
    let mut v = Vec::new();
    if let Ok(rd) = fs::read_dir(CPU) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n.starts_with("policy") && e.path().is_dir() {
                v.push(format!("{}/{}", CPU, n));
            }
        }
    }
    v.sort();
    v
}

pub fn policy_name(p: &str) -> String {
    p.rsplit('/').next().unwrap_or(p).to_string()
}

pub fn range(minp: &str, maxp: &str, min: i64, max: i64) {
    w(&max.to_string(), maxp);
    w(&min.to_string(), minp);
    w(&max.to_string(), maxp);
}

pub fn cpu_top(p: &str) -> Option<i64> {
    let name = policy_name(p);
    let f = p_cpu_top(&name);
    let im = read(&format!("{}/cpuinfo_max_freq", p)).trim().parse::<i64>().unwrap_or(0);
    let mut ov = cfgv(&format!("CPU_MAX_{}", name));
    if ov.is_empty() {
        ov = cfgv("OVERRIDE_CPU_MAX");
    }
    if util::exists(&f) {
        let c = read(&f);
        let mut it = c.split_whitespace();
        let ci = it.next().and_then(|x| x.parse::<i64>().ok()).unwrap_or(-1);
        if ci == im {
            if let Some(ct) = it.next().and_then(|x| x.parse::<i64>().ok()) {
                return Some(ct);
            }
        }
    }
    let fr = read(&format!("{}/scaling_available_frequencies", p));
    let mut ct = maxof(&fr).unwrap_or(0);
    if ct <= 0 {
        ct = im;
    }
    if let Ok(o) = ov.trim().parse::<i64>() {
        if o > ct {
            ct = o;
        }
    }
    let _ = write_raw(&f, &format!("{} {}\n", im, ct));
    Some(ct)
}

fn dir() -> &'static str { crate::util::dir() }

fn p_cpu_top(name: &str) -> String {
    format!("{}/c.top.{}", dir(), name)
}

pub fn cpu_mode(profile: &str) {
    if cfgv("F_tweakpause") == "on" {
        return;
    }
    let gk = profile;
    let prof = if profile == "perf" && cfgv("F_perflite") == "on" { "plite" } else { profile };
    let capf = cfgv("CAPF").trim().parse::<i64>().unwrap_or(0);
    for p in policies() {
        let av = read(&format!("{}/scaling_available_governors", p));
        let mut frv = parse_nums(&read(&format!("{}/scaling_available_frequencies", p)));
        let imax = cpu_top(&p).unwrap_or(0);
        let imin = read(&format!("{}/cpuinfo_min_freq", p)).trim().parse::<i64>().unwrap_or(0);
        let ist = read(&format!("{}/cpuinfo_max_freq", p)).trim().parse::<i64>().unwrap_or(0);
        if frv.is_empty() {
            frv = vec![imin, imax];
        }
        let (mut g, mut mx, mut mn) = match prof {
            "perf" => (
                pick(&av, &["scarlet", "performance", "turbo", "schedutil", "walt"]),
                imax,
                imax,
            ),
            "eco" => (
                pick(&av, &["schedutil", "sugov_ext", "walt", "interactive", "powersave"]),
                cap(ist * 60 / 100, &frv),
                imin,
            ),
            "plite" => (
                pick(&av, &["schedutil", "walt", "interactive", "ondemand"]),
                cap(imax * 82 / 100, &frv),
                cap(imax * 30 / 100, &frv),
            ),
            _ => (
                pick(&av, &["schedutil", "walt", "interactive", "ondemand"]),
                imax,
                imin,
            ),
        };
        let go = cfgv(&format!("GOVC_{}", gk));
        if !go.is_empty() && av.split_whitespace().any(|x| x == go) {
            g = go;
        }
        if capf > 0 && capf < 100 {
            mx = cap(mx * (100 - capf) / 100, &frv);
            if mn > mx {
                mn = mx;
            }
        }
        if !g.is_empty() {
            w(&g, &format!("{}/scaling_governor", p));
        }
        range(&format!("{}/scaling_min_freq", p), &format!("{}/scaling_max_freq", p), mn, mx);
    }
    let io = cfgv(&format!("GOVI_{}", gk));
    if !io.is_empty() {
        super::display::tune_w("I", &io);
    }
}

pub fn gp_freqs() -> Vec<i64> {
    let s = read(&format!("{}/gpufreq_opp_dump", GP));
    let mut v = Vec::new();
    for l in s.lines() {
        if let Some(i) = l.find("freq") {
            let b = &l[i + 4..];
            let b = b.trim_start();
            let b = b.strip_prefix('=').unwrap_or(b).trim_start();
            let digits: String = b.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(n) = digits.parse::<i64>() {
                v.push(n);
            }
        }
    }
    v
}

pub fn gpu_live(g: &GpuInfo) -> (Option<i64>, &'static str) {
    if let Some(k) = read("/sys/class/kgsl/kgsl-3d0/gpuclk").trim().parse::<i64>().ok() {
        if k > 0 {
            return (Some(k), "kgsl");
        }
    }
    let hz = |v: i64| if v < 10_000_000 { v * 1000 } else { v };
    for f in ["/sys/kernel/ged/hal/current_freqency", "/sys/kernel/gpu/gpu_clock"] {
        if !util::exists(f) {
            continue;
        }
        let s = read(f);
        let bytes: Vec<char> = s.chars().map(|c| if c.is_ascii_digit() || c == '\n' { c } else { ' ' }).collect();
        let b: String = bytes.into_iter().collect();
        let mut last: Option<i64> = None;
        for t in b.split_whitespace() {
            if t.len() >= 5 {
                if let Ok(v) = t.parse::<i64>() {
                    last = Some(v);
                }
            }
        }
        if let Some(v) = last {
            if v > 0 {
                return (Some(hz(v)), "ged");
            }
        }
    }
    for f in ["/proc/gpufreqv2/gpufreq_status", "/proc/gpufreq/gpufreq_var_dump"] {
        if !util::exists(f) {
            continue;
        }
        let s = read(f);
        for l in s.lines() {
            let lw = l.to_ascii_lowercase();
            let matches = lw.contains("cur") && lw[lw.find("cur").unwrap()..].contains("freq")
                || lw.find("freq").map(|i| lw[i + 4..].trim_start().starts_with(':')).unwrap_or(false)
                || lw.contains("freq :")
                || lw.contains("freq:");
            if matches {
                let mut nums = Vec::new();
                let mut cur = String::new();
                for c in l.chars() {
                    if c.is_ascii_digit() {
                        cur.push(c);
                    } else if !cur.is_empty() {
                        nums.push(std::mem::take(&mut cur));
                    }
                }
                if !cur.is_empty() {
                    nums.push(cur);
                }
                for n in nums {
                    if n.len() >= 5 {
                        if let Ok(v) = n.parse::<i64>() {
                            if v > 0 {
                                return (Some(hz(v)), "gpufreq");
                            }
                        }
                    }
                }
            }
        }
    }
    if let Some(d) = &g.dir {
        let s = read(&format!("{}/cur_freq", d));
        let t = s.trim();
        if !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()) {
            if let Ok(v) = t.parse::<i64>() {
                return (Some(v), "devfreq");
            }
        }
    }
    (None, "")
}

pub fn gpu_fix(val: &str) {
    if util::exists(&format!("{}/gpufreq_opp_freq", GP)) {
        w(val, &format!("{}/gpufreq_opp_freq", GP));
    }
    mark_custom("gpu_fix", &format!("gpu_fix {}", val));
}

pub fn gpu_opp_idx(g: &GpuInfo) -> Option<i64> {
    let d = g.dir.as_deref()?;
    let gt = maxof(&read(&format!("{}/available_frequencies", d)))?;
    for gf in ["/proc/gpufreqv2/gpu_working_opp_table", "/proc/gpufreqv2/gpu_signed_opp_table"] {
        if !util::exists(gf) {
            continue;
        }
        let s = read(gf);
        let mut best: Option<(i64, i64)> = None;
        for l in s.lines() {
            // indeks di dalam [ ... ]
            let lb = match l.find('[') {
                Some(i) => i,
                None => continue,
            };
            let rb = match l[lb..].find(']') {
                Some(i) => lb + i,
                None => continue,
            };
            let idx: i64 = match l[lb + 1..rb].trim().parse() {
                Ok(v) => v,
                Err(_) => continue,
            };
            // freq[a-z]*[ :=]+[0-9]+
            let lw = l.to_ascii_lowercase();
            let mut freq: Option<i64> = None;
            let mut from = 0;
            while let Some(fi) = lw[from..].find("freq") {
                let p = from + fi + 4;
                let mut c = lw[p..].chars().peekable();
                while matches!(c.peek(), Some(a) if a.is_ascii_lowercase()) {
                    c.next();
                }
                let rest: String = c.collect();
                let rest = rest.trim_start();
                let rest = if let Some(r) = rest.strip_prefix('=') {
                    r.trim_start()
                } else if let Some(r) = rest.strip_prefix(':') {
                    r.trim_start()
                } else {
                    // spasi lalu angka juga diterima oleh regex [ :=]+ bila ada ':'/'='; kalau spasi saja tidak.
                    // regex asli: freq[a-z]*[ :=]+[0-9]+ => butuh minimal satu ':'/'=' atau spasi? kelas [ :=] mencakup spasi!
                    rest
                };
                let digits: String = rest.chars().take_while(|x| x.is_ascii_digit()).collect();
                if let Ok(mut f) = digits.parse::<i64>() {
                    if f < 10_000_000 {
                        f *= 1000;
                    }
                    freq = Some(f);
                    break;
                }
                from = p;
                if from >= lw.len() {
                    break;
                }
            }
            if let Some(f) = freq {
                if f <= gt && best.map(|(_, bf)| f > bf).unwrap_or(true) {
                    best = Some((idx, f));
                }
            }
        }
        if let Some((i, _)) = best {
            return Some(i);
        }
    }
    None
}

pub fn gpu_mode(profile: &str) {
    if cfgv("F_tweakpause") == "on" {
        return;
    }
    let gk = profile;
    let prof = if profile == "perf" && cfgv("F_perflite") == "on" { "plite" } else { profile };
    let g = GpuInfo { dir: gpu_dir(), gpufreq_opp: util::exists(&format!("{}/gpufreq_opp_freq", GP)) };
    let v2 = "/proc/gpufreqv2/fix_target_opp_index";
    if util::exists(v2) {
        if prof == "perf" {
            let mut oc = cfgv("GPU_OC");
            let og = read_line_opt(&dpath("ingame")).unwrap_or_default();
            if !og.is_empty() {
                let ov = cfgv(&format!("GPO_{}", og));
                if ov == "on" || ov == "off" {
                    oc = ov;
                }
            }
            let oi = if oc == "on" { 0 } else { gpu_opp_idx(&g).unwrap_or(-1) };
            w(&oi.to_string(), v2);
        } else {
            w("-1", v2);
        }
    }
    let Some(d) = g.dir.as_deref() else {
        if !util::exists(&format!("{}/gpufreq_opp_freq", GP)) {
            return;
        }
        if prof == "perf" {
            if let Some(m) = gp_freqs().into_iter().max() {
                w(&m.to_string(), &format!("{}/gpufreq_opp_freq", GP));
            }
        } else {
            w("0", &format!("{}/gpufreq_opp_freq", GP));
        }
        return;
    };
    let av = read(&format!("{}/available_governors", d));
    let frv = parse_nums(&read(&format!("{}/available_frequencies", d)));
    if frv.is_empty() {
        return;
    }
    let top = *frv.iter().max().unwrap();
    let low = *frv.iter().min().unwrap();
    let (mut gov, mn, mx) = match prof {
        "perf" => (pick(&av, &["scarlet", "performance", "hino_turbo", "turbo", "msm-adreno-tz"]), top, top),
        "eco" => (pick(&av, &["msm-adreno-tz", "simple_ondemand", "mali_ondemand"]), low, cap(top * 60 / 100, &frv)),
        "plite" => (
            pick(&av, &["msm-adreno-tz", "simple_ondemand", "mali_ondemand"]),
            cap(top * 30 / 100, &frv),
            cap(top * 80 / 100, &frv),
        ),
        _ => (pick(&av, &["msm-adreno-tz", "simple_ondemand", "mali_ondemand"]), low, top),
    };
    let go = cfgv(&format!("GOVG_{}", gk));
    if !go.is_empty() && av.split_whitespace().any(|x| x == go) {
        gov = go;
    }
    if !gov.is_empty() {
        w(&gov, &format!("{}/governor", d));
    }
    range(&format!("{}/min_freq", d), &format!("{}/max_freq", d), mn, mx);
    ged_floor(prof, &g);
}

fn read_line_opt(path: &str) -> Option<String> {
    util::read_line(path).filter(|s| !s.is_empty())
}

pub fn ged_floor(profile: &str, g: &GpuInfo) {
    let Some(d) = g.dir.as_deref() else { return };
    if profile == "eco" || profile == "perf" {
        return;
    }
    let pc = match cfgv("GED_LV").as_str() {
        "tinggi" => 65,
        "maks" => 88,
        _ => return,
    };
    let frv = parse_nums(&read(&format!("{}/available_frequencies", d)));
    if frv.is_empty() {
        return;
    }
    let tp = *frv.iter().max().unwrap();
    let fl = cap(tp * pc / 100, &frv);
    range(&format!("{}/min_freq", d), &format!("{}/max_freq", d), fl, tp);
}

pub fn bs_get() -> String {
    sget_raw("global", "low_power")
}

pub fn bs_set(bv: &str) -> bool {
    let _ = fs::remove_file(dpath("c.t.s.global.low_power"));
    sput("global", "low_power", bv);
    if bv == "0" {
        sput("global", "low_power_sticky", "0");
        sput("global", "low_power_sticky_auto_disable_enabled", "0");
    }
    if bs_get() == bv {
        return true;
    }
    let _ = cmd("content", &["insert", "--uri", "content://settings/global", "--bind", "name:s:low_power", "--bind", &format!("value:s:{}", bv)]);
    std::thread::sleep(Duration::from_millis(300));
    bs_get() == bv
}

pub fn batsaver(profile: &str) {
    if cfgv("ECO_BATSAVER") == "off" || profile != "eco" {
        bs_set("0");
        let _ = fs::remove_file(dpath("batsaver_on"));
        return;
    }
    if bs_set("1") {
        let _ = write_raw(&dpath("batsaver_on"), "");
    }
}

pub fn curmode() -> String {
    if util::exists(&dpath("prof_on")) {
        read(&dpath("emode"))
    } else {
        cfgv("MODE")
    }
}

pub fn mode_report(profile: &str) -> String {
    let ps = policies();
    let p = ps.last().map(String::as_str).unwrap_or("");
    let cg = read(&format!("{}/scaling_governor", p));
    let cx = read(&format!("{}/scaling_max_freq", p));
    let cn = read(&format!("{}/scaling_min_freq", p));
    format!("OK|MODE|{}|{}|{}|{}|{}|{}", profile, cg, if cn.is_empty() { "0".into() } else { cn }, if cx.is_empty() { "0".into() } else { cx }, bs_get(), curmode())
}

pub fn tweak_auto(profile: &str) {
    if cfgv("AUTO_TWEAK") == "off" {
        return;
    }
    match profile {
        "perf" => set_cfgs(&[("F_perfx", "on"), ("F_ecox", "off")]),
        "eco" => set_cfgs(&[("F_ecox", "on"), ("F_perfx", "off")]),
        _ => set_cfgs(&[("F_perfx", "off"), ("F_ecox", "off")]),
    }
}

pub fn set_mode(profile: &str, extra: &str) {
    let profile = if profile.is_empty() { "balance" } else { profile };
    super::sleepm::slp_clear();
    let _ = fs::remove_file(dpath("pguard"));
    let _ = fs::remove_file(dpath("pcrit"));
    if extra != "temp" && util::exists(&dpath("prof_on")) {
        let _ = fs::remove_file(dpath("prof_on"));
    }
    let _ = write_raw(&dpath("emode"), &format!("{}\n", profile));
    if extra != "temp" {
        set_cfg("MODE", profile);
        let _ = write_raw(&dpath("custom"), "");
    }
    cpu_mode(profile);
    gpu_mode(profile);
    batsaver(profile);
    tweak_auto(profile);
    if profile != "eco" {
        super::tuning::eco_x_off();
    }
    if profile != "perf" {
        super::tuning::perf_extra_off();
    }
    if profile == "perf" {
        super::tuning::perf_extra();
    }
    if profile == "eco" && cfgv("F_ecox") != "off" {
        super::tuning::eco_x();
    }
    if profile != "eco" {
        super::tuning::eco_ppm_off();
    }
    if profile == "eco" {
        let _ = fs::remove_file(dpath("eco_ppm"));
    }
    cpu_wd_sync();
    if let Some(hz) = super::display::mode_hz(profile) {
        let _ = super::display::refresh(&hz.to_string(), true);
    }
}

pub fn eco_ppm_off() {
    let f = "/proc/ppm/policy/hard_userlimit_max_cpu_freq";
    if !util::exists(&dpath("eco_ppm")) {
        return;
    }
    if let Some(n) = read(&dpath("eco_ppm")).trim().parse::<i64>().ok() {
        for i in 0..n {
            let _ = w(&format!("{} -1", i), f);
        }
    }
    let _ = fs::remove_file(dpath("eco_ppm"));
}

pub fn cpu_wd_sync() {
    if pid_alive_file(&dpath("cpuw.pid")) {
        return;
    }
    bg(&["cpu_wd"]);
}

// ---------------------------------------------------------------------------
// Watchdog CPU (port cpu_wd)
// ---------------------------------------------------------------------------
pub fn cpu_wd() {
    let pidf = dpath("cpuw.pid");
    let _ = write_raw(&pidf, &format!("{}\n", std::process::id()));
    let pg_z = cfgv("PG_Z").parse::<i64>().ok().unwrap_or(90);
    let pg_b = cfgv("PG_B").parse::<i64>().ok().unwrap_or(45);
    let mut tops: Vec<(String, i64, String)> = Vec::new();
    let mut ecos: Vec<(String, i64, i64)> = Vec::new();
    let mut bals: Vec<(String, i64, i64, String)> = Vec::new();
    let mut bmode = String::new();
    let mut gn = 0u64;
    let mut pn = 0u64;
    loop {
        std::thread::sleep(Duration::from_millis(100));
        let cv = if util::exists(&dpath("slp_on")) {
            "sleep".to_string()
        } else if util::exists(&dpath("prof_on")) {
            read(&dpath("emode"))
        } else {
            cfgv("MODE")
        };
        match cv.as_str() {
            "perf" => {
                let mut guard = cfgv("PERF_GUARD");
                if guard.is_empty() {
                    guard = cfgv("THERMAL");
                }
                let thermal_on = cfgv("THERMAL") != "off";
                if guard != "off" && thermal_on {
                    pg_tick(pg_z, pg_b, &mut pn);
                    if util::exists(&dpath("pguard")) {
                        std::thread::sleep(Duration::from_secs(3));
                        continue;
                    }
                } else if util::exists(&dpath("pguard")) {
                    let _ = fs::remove_file(dpath("pguard"));
                    let _ = fs::remove_file(dpath("pcrit"));
                    cpu_mode("perf");
                    gpu_mode("perf");
                }
                if tops.is_empty() {
                    for p in policies() {
                        if let Some(imax) = cpu_top(&p) {
                            let want = pick(&read(&format!("{}/scaling_available_governors", p)), &["turbo", "performance", "schedutil", "walt"]);
                            tops.push((p, imax, want));
                        }
                    }
                }
                for (p, imax, want) in &tops {
                    let a = read(&format!("{}/scaling_max_freq", p));
                    let b = read(&format!("{}/scaling_min_freq", p));
                    let im = imax.to_string();
                    if a != im || b != im {
                        range(&format!("{}/scaling_min_freq", p), &format!("{}/scaling_max_freq", p), *imax, *imax);
                    }
                    if !want.is_empty() {
                        let g = read(&format!("{}/scaling_governor", p));
                        if &g != want {
                            w(want, &format!("{}/scaling_governor", p));
                        }
                    }
                }
                gn += 1;
                if gn % 5 == 0 {
                    gpu_mode("perf");
                }
                std::thread::sleep(Duration::from_secs(3));
            }
            "eco" => {
                tops.clear();
                if ecos.is_empty() {
                    let ex = cfgv("F_ecox") != "off";
                    let mut first = true;
                    for p in policies() {
                        let ist = read(&format!("{}/cpuinfo_max_freq", p)).trim().parse::<i64>().unwrap_or(0);
                        let imin = read(&format!("{}/cpuinfo_min_freq", p)).trim().parse::<i64>().unwrap_or(0);
                        if ist == 0 {
                            continue;
                        }
                        let mut frv = parse_nums(&read(&format!("{}/scaling_available_frequencies", p)));
                        if frv.is_empty() {
                            frv = vec![imin, ist];
                        }
                        let mut mx = cap(ist * 60 / 100, &frv);
                        if !first && ex {
                            let t = ist * 45 / 100;
                            let mut best: Option<i64> = None;
                            for &f in &frv {
                                if f >= t && best.map(|b| f < b).unwrap_or(true) {
                                    best = Some(f);
                                }
                            }
                            if let Some(b) = best {
                                if b < mx {
                                    mx = b;
                                }
                            }
                        }
                        first = false;
                        ecos.push((p, mx, imin));
                    }
                    eco_ppm(&ecos);
                }
                for (p, mx, imin) in &ecos {
                    let a = read(&format!("{}/scaling_max_freq", p)).trim().parse::<i64>().unwrap_or(0);
                    if a > *mx {
                        range(&format!("{}/scaling_min_freq", p), &format!("{}/scaling_max_freq", p), *imin, *mx);
                    }
                }
                gn += 1;
                if gn % 7 == 0 {
                    gpu_mode("eco");
                }
                std::thread::sleep(Duration::from_secs(2));
            }
            "plite" | "balance" => {
                tops.clear();
                ecos.clear();
                if bmode != cv || bals.is_empty() {
                    bmode = cv.clone();
                    bals.clear();
                    for p in policies() {
                        let av = read(&format!("{}/scaling_available_governors", p));
                        let mut frv = parse_nums(&read(&format!("{}/scaling_available_frequencies", p)));
                        let imax = match cpu_top(&p) {
                            Some(x) => x,
                            None => continue,
                        };
                        let imin = read(&format!("{}/cpuinfo_min_freq", p)).trim().parse::<i64>().unwrap_or(0);
                        if frv.is_empty() {
                            frv = vec![imin, imax];
                        }
                        let g = pick(&av, &["schedutil", "walt", "interactive", "ondemand"]);
                        let (mx, mn) = if cv == "plite" {
                            (cap(imax * 82 / 100, &frv), cap(imax * 30 / 100, &frv))
                        } else {
                            (imax, imin)
                        };
                        bals.push((p, mn, mx, g));
                    }
                }
                for (p, mn, mx, g) in &bals {
                    let a = read(&format!("{}/scaling_max_freq", p));
                    let b = read(&format!("{}/scaling_min_freq", p));
                    if a != mx.to_string() || b != mn.to_string() {
                        range(&format!("{}/scaling_min_freq", p), &format!("{}/scaling_max_freq", p), *mn, *mx);
                    }
                    if !g.is_empty() && !util::exists(&dpath("tune_prev")) {
                        let c = read(&format!("{}/scaling_governor", p));
                        if &c != g {
                            w(g, &format!("{}/scaling_governor", p));
                        }
                    }
                }
                gn += 1;
                if gn % 4 == 0 {
                    gpu_mode(&cv);
                }
                std::thread::sleep(Duration::from_secs(4));
            }
            "sleep" => {
                tops.clear();
                ecos.clear();
                bals.clear();
                super::sleepm::slp_clamp();
                gn += 1;
                if gn % 4 == 0 {
                    super::sleepm::slp_gpu();
                }
                std::thread::sleep(Duration::from_secs(5));
            }
            _ => {
                tops.clear();
                ecos.clear();
                bals.clear();
                std::thread::sleep(Duration::from_secs(10));
            }
        }
    }
}

fn eco_ppm(ecos: &[(String, i64, i64)]) {
    let f = "/proc/ppm/policy/hard_userlimit_max_cpu_freq";
    if !util::exists(f) {
        return;
    }
    let mut i = 0;
    for (_, mx, _) in ecos {
        let _ = w(&format!("{} {}", i, mx), f);
        i += 1;
    }
    let _ = write_raw(&dpath("eco_ppm"), &format!("{}\n", i));
}

fn pg_tick(pg_z: i64, pg_b: i64, pn: &mut u64) {
    let mut zt = 0i64;
    if let Ok(rd) = fs::read_dir("/sys/class/thermal") {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if !n.starts_with("thermal_zone") {
                continue;
            }
            if let Some(mut v) = read(&format!("/sys/class/thermal/{}/temp", n)).trim().parse::<i64>().ok() {
                if v > 1000 {
                    v /= 1000;
                }
                if v > 130 {
                    continue;
                }
                if v > zt {
                    zt = v;
                }
            }
        }
    }
    let mut bt = read(&format!("{}/temp", BAT)).trim().parse::<i64>().unwrap_or(0);
    if bt > 100 {
        bt /= 10;
    }
    let up = fs::read_to_string("/proc/uptime").unwrap_or_default();
    let ups = up.split_whitespace().next().unwrap_or("0");
    let upi = ups.split('.').next().unwrap_or("0");
    let capv = read(&format!("{}/capacity", BAT));
    append_line(&dpath("perf.log"), &format!("up={}s soc={}C bat={}C cap={}% limit={}", upi, zt, bt, capv, if util::exists(&dpath("pguard")) { "ya" } else { "tidak" }));
    *pn += 1;
    if *pn % 100 == 0 {
        let content = read(&dpath("perf.log"));
        let lines: Vec<&str> = content.lines().collect();
        let keep = if lines.len() > 150 { &lines[lines.len() - 150..] } else { &lines[..] };
        let _ = write_raw(&dpath("perf.log.t"), &(keep.join("\n") + "\n"));
        let _ = fs::rename(dpath("perf.log.t"), dpath("perf.log"));
    }
    if !util::exists(&dpath("pguard")) {
        if zt >= pg_z || bt >= pg_b {
            let _ = write_raw(&dpath("pguard"), "");
            cpu_mode("plite");
            gpu_mode("plite");
            glog(&format!("penjaga suhu: Performa dibatasi (SoC {}C, baterai {}C)", zt, bt));
        }
    } else {
        if zt >= pg_z + 7 || bt >= pg_b + 3 {
            if !util::exists(&dpath("pcrit")) {
                let _ = write_raw(&dpath("pcrit"), "");
                super::game::gth_off();
                glog(&format!("penjaga suhu: kritis (SoC {}C, baterai {}C) -> Thermal dinyalakan lagi", zt, bt));
            }
        }
        if zt <= pg_z - 10 && bt <= pg_b - 3 {
            let _ = fs::remove_file(dpath("pguard"));
            let _ = fs::remove_file(dpath("pcrit"));
            cpu_mode("perf");
            gpu_mode("perf");
            glog(&format!("penjaga suhu: suhu turun (SoC {}C, baterai {}C), Performa penuh lagi", zt, bt));
        }
    }
}
