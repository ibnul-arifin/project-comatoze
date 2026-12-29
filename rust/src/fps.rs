//! Pembacaan FPS game dari SurfaceFlinger. Jalur utama: `--latency` per layer.
//! Cadangan: selisih `totalFrames` dari `--timestats`. Bukti mentah ditulis ke fps.dbg bila FPS tetap kosong.
use crate::util::*;
use std::fs;
use std::time::Instant;

pub struct Lat {
    pub n: u32,
    pub mx: u64,
    pub mn: u64,
    pub per: u64,
    pub tops: [i64; 5],
}

/// Baca `--latency <layer>`; hanya frame dengan timestamp > last. Durasi antar-frame (0,1 ms) dihitung untuk 1%/0,1% low.
pub fn latency(layer: &str, last: u64) -> Lat {
    let out = run("dumpsys", &["SurfaceFlinger", "--latency", layer]);
    let mut l = Lat { n: 0, mx: 0, mn: 0, per: 0, tops: [0; 5] };
    let mut it = out.lines();
    if let Some(h) = it.next() {
        l.per = h.trim().parse().unwrap_or(0);
    }
    let mut prev: i64 = 0;
    for line in it {
        let t = match line.split_whitespace().nth(1) {
            Some(t) if digits_only(t) && t.len() < 19 => t.parse::<u64>().unwrap_or(0),
            _ => continue,
        };
        if t == 0 || t <= last {
            continue;
        }
        let d = if prev > 0 { (t as i64 - prev + 50_000) / 100_000 } else { 0 };
        prev = t as i64;
        l.n += 1;
        if t > l.mx {
            l.mx = t;
        }
        if l.mn == 0 || t < l.mn {
            l.mn = t;
        }
        if d > 0 {
            for k in 0..5 {
                if d > l.tops[k] {
                    for j in (k + 1..5).rev() {
                        l.tops[j] = l.tops[j - 1];
                    }
                    l.tops[k] = d;
                    break;
                }
            }
        }
    }
    l
}

/// Layer milik paket, tanpa baris "Background for"/"Bounds for".
pub fn layers(pkg: &str) -> Vec<String> {
    run("dumpsys", &["SurfaceFlinger", "--list"])
        .lines()
        .filter(|l| l.contains(pkg) && !l.starts_with("Background for") && !l.starts_with("Bounds for"))
        .map(|l| l.to_string())
        .collect()
}

/// Layer yang paling baru menggambar frame; seluruh kandidat dicatat ke fps.dbg.
pub fn pick(pkg: &str) -> Option<String> {
    // SurfaceView lebih dulu supaya tidak terpotong batas 8 kandidat
    let mut cand = layers(pkg);
    cand.sort_by_key(|l| !l.starts_with("SurfaceView"));
    let mut rows: Vec<(u64, u32, String)> = cand
        .into_iter()
        .take(8)
        .map(|c| {
            let l = latency(&c, 0);
            (l.mx, l.n, c)
        })
        .collect();
    rows.sort_by(|a, b| b.0.cmp(&a.0));
    let dbg: String = rows.iter().map(|r| format!("{} {} {}\n", r.0, r.1, r.2)).collect();
    let _ = fs::write(dpath("fps.dbg"), dbg);
    rows.into_iter().find(|r| r.1 > 0).map(|r| r.2)
}

/// Cadangan: total frame layer milik paket dari timestats. SurfaceView diutamakan.
pub fn timestats(pkg: &str) -> Option<i64> {
    let out = run("dumpsys", &["SurfaceFlinger", "--timestats", "-dump"]);
    let (mut ln, mut bt, mut st) = (String::new(), -1i64, -1i64);
    for l in out.lines() {
        let l = l.trim_start();
        if let Some(n) = l.strip_prefix("layerName = ") {
            ln = n.to_string();
        } else if let Some(t) = l.strip_prefix("totalFrames = ") {
            if let Ok(tf) = t.trim().parse::<i64>() {
                if ln.contains(pkg) {
                    if tf >= bt {
                        bt = tf;
                    }
                    if ln.starts_with("SurfaceView") && tf >= st {
                        st = tf;
                    }
                }
            }
        }
    }
    if st >= 0 {
        Some(st)
    } else if bt >= 0 {
        Some(bt)
    } else {
        None
    }
}

/// Bukti mentah untuk fps.dbg (dikirim bila FPS tetap kosong).
pub fn diag(pkg: &str, ts_mode: bool) {
    let mut o = String::new();
    o += &format!("== fps diag {} pkg={} sdk={} mode={} (rust)\n", epoch(), pkg, run("getprop", &["ro.build.version.sdk"]).trim(), if ts_mode { "ts" } else { "lat" });
    o += "== SurfaceFlinger --list (cocok paket):\n";
    for l in run("dumpsys", &["SurfaceFlinger", "--list"]).lines().filter(|l| l.contains(pkg)).take(12) {
        o += &format!("{}\n", l);
    }
    o += "== --latency 6 baris tiap kandidat:\n";
    for c in layers(pkg).iter().take(6) {
        o += &format!("-- {}\n", c);
        for l in run("dumpsys", &["SurfaceFlinger", "--latency", c]).lines().take(6) {
            o += &format!("{}\n", l);
        }
    }
    o += "== timestats (cuplikan paket):\n";
    let ts = run("dumpsys", &["SurfaceFlinger", "--timestats", "-dump"]);
    let tl: Vec<&str> = ts.lines().collect();
    let mut shown = 0;
    for (i, l) in tl.iter().enumerate() {
        if l.contains(pkg) && shown < 40 {
            for x in tl.iter().skip(i.saturating_sub(1)).take(10) {
                if shown < 40 {
                    o += &format!("{}\n", x);
                    shown += 1;
                }
            }
        }
    }
    o += "== fpsgo:\n";
    if let Ok(rd) = fs::read_dir("/sys/kernel/fpsgo/fstb") {
        for e in rd.flatten().take(20) {
            o += &format!("{}\n", e.file_name().to_string_lossy());
        }
    }
    if let Ok(s) = fs::read_to_string("/sys/kernel/fpsgo/fstb/fpsgo_status") {
        for l in s.lines().take(12) {
            o += &format!("{}\n", l);
        }
    }
    let _ = fs::write(dpath("fps.dbg"), o);
}

/// Sumber cadangan MediaTek FPSGO: baca kolom FPS dari fpsgo_status untuk baris milik pid game.
pub fn fpsgo(pkg: &str) -> Option<i64> {
    let pids: Vec<String> = crate::game::pids_of(pkg).into_iter().map(|p| p.to_string()).collect();
    if pids.is_empty() {
        return None;
    }
    for f in [
        "/sys/kernel/fpsgo/fstb/fpsgo_status",
        "/sys/kernel/debug/fpsgo/fstb/fpsgo_status",
        "/d/fpsgo/fstb/fpsgo_status",
    ] {
        let s = match fs::read_to_string(f) {
            Ok(s) => s,
            Err(_) => continue,
        };
        let mut col: Option<usize> = None;
        let mut best: Option<i64> = None;
        for line in s.lines() {
            let t: Vec<&str> = line.split_whitespace().collect();
            if t.len() < 3 {
                continue;
            }
            let numeric_start = t[0].bytes().all(|b| b.is_ascii_digit());
            if !numeric_start {
                // baris judul: cari kolom berisi "fps" (utamakan "current")
                let lower: Vec<String> = t.iter().map(|x| x.to_lowercase()).collect();
                let pick = lower.iter().position(|x| x.contains("current") && x.contains("fps")).or_else(|| lower.iter().position(|x| x.contains("fps")));
                if pick.is_some() {
                    col = pick;
                }
                continue;
            }
            if let Some(c) = col {
                if c < t.len() && t.iter().take(4).any(|x| pids.iter().any(|p| p == x)) {
                    if let Ok(v) = t[c].trim_matches(|ch: char| !ch.is_ascii_digit() && ch != '.').parse::<f64>() {
                        let v = v.round() as i64;
                        if v > 0 && v <= 240 && best.map(|b| v > b).unwrap_or(true) {
                            best = Some(v);
                        }
                    }
                }
            }
        }
        if best.is_some() {
            return best;
        }
    }
    None
}

/// Sampel berturut-turut tanpa frame baru dari layer terpilih sebelum pindah ke timestats (9 x 0,5 dtk).
const ZC_TO_TS: u32 = 9;
/// Berapa sampel nilai FPS terakhir ditahan saat frame sesaat kosong (16 x 0,5 dtk = 8 dtk).
const HOLD_TICKS: u32 = 16;

/// Pembaca FPS berstatus untuk sampler 0,5 dtk: latency dulu, otomatis pindah ke timestats bila layer tak terbaca.
pub struct Src {
    pkg: String,
    ts_mode: bool,
    lay: Option<String>,
    last: u64,
    zc: u32,
    nl: u32,
    tk: u32,
    fz: u32,
    hold: i64,
    pub n: u32,
    pub per: u64,
    pub tops: [i64; 5],
    dbg_done: bool,
    ptf: i64,
    pu: Instant,
}

impl Src {
    pub fn new(pkg: &str) -> Self {
        Src { pkg: pkg.to_string(), ts_mode: false, lay: None, last: 0, zc: 0, nl: 0, tk: 0, fz: 0, hold: 0, n: 0, per: 0, tops: [0; 5], dbg_done: false, ptf: -1, pu: Instant::now() }
    }

    pub fn sample(&mut self) -> i64 {
        let dt = (self.pu.elapsed().as_millis() as i64).max(10);
        self.pu = Instant::now();
        let mut fps: i64 = 0;
        self.n = 0;
        self.per = 0;
        self.tops = [0; 5];
        if !self.ts_mode {
            if self.lay.is_none() {
                self.lay = pick(&self.pkg);
                self.last = 0;
            }
            match self.lay.clone() {
                None => {
                    self.nl += 1;
                    if self.nl >= 4 {
                        self.ts_mode = true;
                        self.ptf = -1;
                        run_quiet("dumpsys", &["SurfaceFlinger", "--timestats", "-enable"]);
                        diag(&self.pkg, true);
                        self.dbg_done = true;
                    }
                }
                Some(l) => {
                    let r = latency(&l, self.last);
                    self.n = r.n;
                    self.per = r.per;
                    self.tops = r.tops;
                    if r.n == 0 {
                        self.zc += 1;
                        if self.zc % 3 == 0 {
                            self.lay = None;
                        }
                        // layer terpilih tak pernah memberi frame baru (~4,5 dtk): nama layer bisa saja keliru / --latency kosong di ROM ini.
                        // timestats tidak bergantung pada nama layer, jadi dicoba dulu daripada FPS kosong terus.
                        if self.zc >= ZC_TO_TS {
                            self.ts_mode = true;
                            self.ptf = -1;
                            self.zc = 0;
                            self.tk = 0;
                            run_quiet("dumpsys", &["SurfaceFlinger", "--timestats", "-enable"]);
                            if !self.dbg_done {
                                diag(&self.pkg, true);
                                self.dbg_done = true;
                            }
                        }
                    } else {
                        self.zc = 0;
                        self.nl = 0;
                        let (n, mx, mn, last) = (r.n as u64, r.mx, r.mn, self.last);
                        if last > 0 && mx > last {
                            fps = ((n * 2_000_000_000 / (mx - last) + 1) / 2) as i64;
                        } else if n > 1 && mx > mn {
                            fps = (((n - 1) * 2_000_000_000 / (mx - mn) + 1) / 2) as i64;
                        }
                        if mx > self.last {
                            self.last = mx;
                        }
                    }
                }
            }
        } else {
            match timestats(&self.pkg) {
                Some(tf) => {
                    if self.ptf >= 0 && tf >= self.ptf {
                        fps = (tf - self.ptf) * 1000 / dt;
                    }
                    self.ptf = tf;
                }
                None => self.ptf = -1,
            }
            self.tk += 1;
            if self.tk % 40 == 0 {
                self.ts_mode = false;
                self.lay = None;
                self.nl = 0;
            }
        }
        if fps <= 0 {
            if let Some(v) = fpsgo(&self.pkg) {
                fps = v;
            }
        }
        fps = fps.min(240);
        if fps > 0 {
            self.fz = 0;
            self.hold = fps;
        } else {
            self.fz += 1;
            // frame sesaat kosong (ganti layer / scene diam): tahan nilai terakhir ~8 dtk agar tidak berkedip "--"
            if self.fz <= HOLD_TICKS && self.hold > 0 {
                return self.hold;
            }
            self.hold = 0;
        }
        if self.fz >= 14 && !self.dbg_done {
            diag(&self.pkg, self.ts_mode);
            self.dbg_done = true;
        }
        fps
    }
}

/// Laporan diagnosa on-demand (`ultrapower fpsdiag`): uji tiap sumber FPS dan cetak buktinya.
pub fn report(pkg: &str) {
    println!("paket: {}", pkg);
    println!("sdk: {}", run("getprop", &["ro.build.version.sdk"]).trim());
    println!("soc: {} {}", run("getprop", &["ro.board.platform"]).trim(), run("getprop", &["ro.product.model"]).trim());
    let cand = layers(pkg);
    println!("layer cocok paket: {}", cand.len());
    for c in cand.iter().take(6) {
        let l = latency(c, 0);
        println!("  latency n={} period={} :: {}", l.n, l.per, c);
    }
    println!("timestats totalFrames: {:?}", timestats(pkg));
    println!("fpsgo: {:?}", fpsgo(pkg));
    let mut src = Src::new(pkg);
    let a = src.sample();
    std::thread::sleep(std::time::Duration::from_millis(1000));
    let b = src.sample();
    println!("sampel Src: {} lalu {}", a, b);
    diag(pkg, false);
    println!("---- fps.dbg ----");
    print!("{}", fs::read_to_string(dpath("fps.dbg")).unwrap_or_default());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn konstanta_masuk_akal() {
        // peralihan ke timestats harus terjadi lebih cepat daripada habisnya nilai yang ditahan, kalau tidak "--" muncul dulu
        assert!(ZC_TO_TS < HOLD_TICKS);
        assert!(ZC_TO_TS >= 6);
    }

    #[test]
    fn tanpa_dumpsys_sampel_nol_dan_tidak_panik() {
        // di host tidak ada dumpsys/SurfaceFlinger: semua sumber kosong. Sampler harus tetap mengembalikan 0 (bukan panik / menggantung)
        let mut s = Src::new("com.contoh.game");
        for _ in 0..12 {
            assert_eq!(s.sample(), 0);
        }
    }
}
