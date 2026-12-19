//! Perekam FPS: sampel 1 dtk ke CSV sementara, lalu ringkasan (rata-rata, min/maks, stabilitas, 1% / 0,1% low) ke .meta/.csv.
use crate::fps;
use crate::sys::*;
use crate::util::*;
use std::fs;
use std::io::Write;
use std::sync::atomic::Ordering;

fn rec_dir() -> String {
    dpath("rec")
}

struct Row {
    f: [i64; 5],
    tops: Vec<i64>,
}

/// Rangkum rekaman: hasilkan baris meta, atau None bila data valid <20 dtk.
fn finish(tmp: &str, ts: u64, md: &str, tf: i32) {
    let d = std::path::Path::new(tmp).parent().unwrap().to_path_buf();
    let text = fs::read_to_string(tmp).unwrap_or_default();
    let mut rows: Vec<Row> = vec![];
    for l in text.lines() {
        let c: Vec<&str> = l.split(',').collect();
        if c.len() < 6 {
            continue;
        }
        let n = |i: usize| c[i].trim().parse::<i64>().unwrap_or(0);
        rows.push(Row { f: [n(0), n(1), n(2), n(3), n(4)], tops: c[5].split('/').filter_map(|x| x.parse().ok()).collect() });
    }
    // buang ekor yang tidak punya FPS positif
    let last = rows.iter().rposition(|r| r.f[1] > 0).map(|i| i + 1).unwrap_or(0);
    rows.truncate(last);
    let du = rows.len();
    let u: Vec<&Row> = rows.iter().filter(|r| r.f[1] >= 0).collect();
    let n = u.len();
    if n < 20 {
        let _ = fs::remove_file(tmp);
        let pos = rows.iter().filter(|r| r.f[1] > 0).count();
        glog(&format!("rekam FPS dibuang: baris={} valid={} positif={} (butuh >=20; lihat fps.dbg)", text.lines().count(), n, pos));
        return;
    }
    let mut fs_: Vec<i64> = u.iter().map(|r| r.f[1]).collect();
    fs_.sort();
    let med = fs_[(n + 1) / 2 - 1];
    let nn = n as f64;
    let (mut s, mut ss, mut mn, mut mx) = (0f64, 0f64, 999999i64, 0i64);
    let (mut ts_sum, mut tn, mut tx, mut hz, mut fr) = (0f64, 9999i64, 0i64, 0i64, 0i64);
    for r in &u {
        let v = r.f[1];
        s += v as f64;
        ss += (v * v) as f64;
        mn = mn.min(v);
        mx = mx.max(v);
        let t = r.f[2];
        ts_sum += t as f64;
        tn = tn.min(t);
        tx = tx.max(t);
        hz = hz.max(r.f[3]);
        fr += r.f[4];
    }
    let av = s / nn;
    let sd = (ss / nn - av * av).max(0.0).sqrt();
    let st = if av > 0.0 { (100.0 * (1.0 - sd / av)).max(0.0) } else { 0.0 };
    let tr = u.last().unwrap().f[2] - u[0].f[2];
    let (av_i, st_i, ta) = ((av + 0.5) as i64, (st + 0.5) as i64, (ts_sum / nn + 0.5) as i64);
    // 1% / 0,1% low dari durasi frame terpanjang (0,1 ms)
    let mut all: Vec<i64> = u.iter().flat_map(|r| r.tops.iter().copied()).collect();
    all.sort_by(|a, b| b.cmp(a));
    let k1 = ((fr as f64 * 0.01 + 0.999) as i64).max(1);
    let k2 = ((fr as f64 * 0.001 + 0.999) as i64).max(1);
    let (mut c, mut s1, mut s2) = (0i64, 0i64, 0i64);
    for &v in all.iter().filter(|&&v| v > 0) {
        c += 1;
        if c <= k1 {
            s1 += v;
        }
        if c <= k2 {
            s2 += v;
        }
    }
    let (a, b) = (k1.min(c), k2.min(c));
    let low = |sum: i64, cnt: i64| if cnt > 0 && sum > 0 { (100000.0 / (sum as f64 / cnt as f64)) as i64 } else { 0 };
    let (l1, l2) = (low(s1, a), low(s2, b));
    let meta = format!("{}~{}~{}~{}~{}~{}~{}~{}~{}~{}~{}~{}~{}~{}~{}~{}~{}", ts, du, md, av_i, mn, mx, med, l1, l2, st_i, hz, ta, tn, tx, tr, n, tf);
    let _ = fs::write(d.join(format!("{}.meta", ts)), meta + "\n");
    let csv: String = u.iter().map(|r| format!("{},{},{},{},{},{}\n", r.f[0], r.f[1], r.f[2], r.f[3], r.f[4], r.tops.iter().map(|x| x.to_string()).collect::<Vec<_>>().join("/"))).collect();
    let _ = fs::write(d.join(format!("{}.csv", ts)), csv);
    let _ = fs::remove_file(tmp);
    // simpan 30 rekaman terbaru per game
    let mut metas: Vec<(std::time::SystemTime, std::path::PathBuf)> = fs::read_dir(&d)
        .map(|rd| rd.flatten().filter(|e| e.path().extension().map(|x| x == "meta").unwrap_or(false)).filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect())
        .unwrap_or_default();
    metas.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, p) in metas.into_iter().skip(30) {
        let _ = fs::remove_file(p.with_extension("csv"));
        let _ = fs::remove_file(p);
    }
    glog(&format!("rekam FPS tersimpan: {}s rata2 {} fps", du, av_i / 10));
}

pub fn rec_run(pkg: &str) {
    if !pkg_ok(pkg) {
        return;
    }
    trap_quit();
    // satu perekam per waktu; paket sama yang sedang direkam -> keluar, paket lain -> tunggu <=6 dtk
    let pidf = dpath("rec.pid");
    let mut waited = 0;
    while read_i64(&pidf).map(pid_alive).unwrap_or(false) {
        if read_line(&dpath("rec_pkg")).as_deref() == Some(pkg) {
            return;
        }
        waited += 1;
        if waited > 6 {
            return;
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
    let _ = fs::write(&pidf, format!("{}\n", std::process::id()));
    let _ = fs::write(dpath("rec_pkg"), format!("{}\n", pkg));
    let d = format!("{}/{}", rec_dir(), pkg);
    let _ = fs::create_dir_all(&d);
    if let Ok(rd) = fs::read_dir(rec_dir()) {
        for e in rd.flatten() {
            if let Ok(r2) = fs::read_dir(e.path()) {
                for f in r2.flatten() {
                    if f.path().extension().map(|x| x == "tmp").unwrap_or(false) {
                        let _ = fs::remove_file(f.path());
                    }
                }
            }
        }
    }
    let ts = epoch();
    let tmp = format!("{}/{}.tmp", d, ts);
    let mut out = fs::OpenOptions::new().create(true).write(true).truncate(true).open(&tmp).ok();
    let _ = fs::write(dpath("rec_on"), format!("{}\n", ts));
    let _ = fs::write(dpath("rec_fps"), "0\n");
    let _ = fs::remove_file(dpath("rec_stop"));

    let (mut last, mut lay, mut zc, mut i, mut seeded, mut rmiss) = (0u64, None::<String>, 0u32, 0u32, false, 0u32);
    let (mut md, mut tf) = (String::new(), 0i32);
    // jalur cadangan: bila layer tak terbaca, FPS dihitung dari timestats (tanpa data 1% low)
    let mut ts_src = fps::Src::new(pkg);
    let mut lay_miss = 0u32;
    let t0 = uptime_cs();
    let mut pu = t0;
    loop {
        sleep_ms(1000, &QUIT);
        if QUIT.load(Ordering::Relaxed) || exists(&dpath("rec_stop")) || cfg("F_fpsrec") == "off" {
            break;
        }
        // penanda 'sedang di game' boleh hilang sebentar (panel/overlay dibuka): berhenti bila hilang >8 dtk
        if ingame().as_deref() != Some(pkg) {
            rmiss += 1;
            if rmiss >= 8 {
                break;
            }
            continue;
        }
        rmiss = 0;
        if lay.is_none() {
            lay = fps::first_layer(pkg);
        }
        let now = uptime_cs();
        let mut dt = now - pu;
        pu = now;
        if dt < 20 {
            dt = 100;
        }
        let (mut fps10, mut n, mut hz, mut tops) = (-1i64, 0u32, 0i64, [0i64; 5]);
        match lay.clone() {
            Some(l) => {
                let r = fps::latency(&l, last);
                n = r.n;
                tops = r.tops;
                if r.mx > last {
                    last = r.mx;
                }
                if n == 0 {
                    zc += 1;
                    if zc % 5 == 0 {
                        lay = None;
                    }
                } else {
                    zc = 0;
                }
                fps10 = n as i64 * 1000 / dt;
                if r.per > 0 {
                    hz = (2_000_000_000 / r.per as i64 + 1) / 2;
                }
                // latency kosong terus (umum di Android 15/17): pakai timestats sebagai sumber FPS
                if zc >= 3 {
                    let f = ts_src.sample();
                    if f > 0 {
                        fps10 = f * 10;
                        n = f as u32;
                    }
                    if zc == 15 {
                        fps::diag(pkg, true);
                    }
                }
            }
            None => {
                lay_miss += 1;
                if lay_miss >= 3 {
                    let f = ts_src.sample();
                    if f > 0 {
                        fps10 = f * 10;
                    }
                }
            }
        }
        if !seeded {
            // sampel pertama hanya menanam titik awal (isinya frame lama)
            if fps10 >= 0 {
                seeded = true;
            }
            continue;
        }
        let bt = bat_temp10();
        i += 1;
        if i == 12 {
            md = curmode();
            tf = (exists(&dpath("gth_on")) || cfg("THERMAL") == "off") as i32;
        }
        if let Some(f) = out.as_mut() {
            let _ = writeln!(f, "{},{},{},{},{},{}/{}/{}/{}/{}", (now - t0) / 100, fps10, bt, hz, n, tops[0], tops[1], tops[2], tops[3], tops[4]);
            let _ = f.flush();
        }
        if fps10 >= 0 {
            let _ = fs::write(dpath("rec_fps"), format!("{}\n", fps10 / 10));
        }
    }
    drop(out);
    for f in ["rec_on", "rec_fps", "rec_stop"] {
        let _ = fs::remove_file(dpath(f));
    }
    if md.is_empty() {
        md = curmode();
    }
    finish(&tmp, ts, &md, tf);
    let _ = fs::remove_file(&pidf);
    let _ = fs::remove_file(dpath("rec_pkg"));
}
