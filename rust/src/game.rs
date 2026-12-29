//! Deteksi game yang sedang di depan: cocokkan daftar games.txt dengan proses di grup top-app.
use crate::util::*;
use std::fs;

fn top_tasks() -> Vec<i64> {
    for f in [
        "/dev/cpuctl/top-app/tasks",
        "/dev/cpuctl/top-app/cgroup.procs",
        "/sys/fs/cgroup/top-app/tasks",
        "/sys/fs/cgroup/top-app/cgroup.procs",
    ] {
        if let Ok(s) = fs::read_to_string(f) {
            return s.split_whitespace().filter_map(|x| x.parse().ok()).collect();
        }
    }
    vec![]
}

/// Semua pid dengan nama proses persis sama dengan paket (seperti pidof).
pub fn pids_of(pkg: &str) -> Vec<i64> {
    let mut v = vec![];
    if let Ok(rd) = fs::read_dir("/proc") {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if !digits_only(&n) {
                continue;
            }
            if let Ok(c) = fs::read(format!("/proc/{}/cmdline", n)) {
                let a0 = c.split(|&b| b == 0).next().unwrap_or(&[]);
                if a0 == pkg.as_bytes() {
                    v.push(n.parse().unwrap());
                }
            }
        }
    }
    v
}

/// Proses di depan? (top-app cpuctl, oom_score_adj 0, cpuset/cgroup top-app)
fn pid_top(pid: i64, top: &[i64]) -> bool {
    if top.contains(&pid) {
        return true;
    }
    match read_line(&format!("/proc/{}/oom_score_adj", pid)) {
        None => return false,
        Some(a) if a == "0" => return true,
        _ => {}
    }
    if read_line(&format!("/proc/{}/cpuset", pid)).map(|c| c.contains("top-app")).unwrap_or(false) {
        return true;
    }
    fs::read_to_string(format!("/proc/{}/cgroup", pid)).map(|c| c.contains("top-app")).unwrap_or(false)
}

/// Cetak "paket pid" game di depan (kosong bila tidak ada). Prioritas: pid langsung di top-app, lalu pid terbesar yang lolos pid_top.
pub fn gamefg() {
    let games: Vec<String> = match fs::read_to_string(dpath("games.txt")) {
        Ok(s) => s.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect(),
        Err(_) => return,
    };
    if games.is_empty() {
        return;
    }
    let top = top_tasks();
    let all: Vec<(String, Vec<i64>)> = games.into_iter().map(|g| { let p = pids_of(&g); (g, p) }).collect();
    for (g, ps) in &all {
        for p in ps {
            if top.contains(p) {
                println!("{} {}", g, p);
                return;
            }
        }
    }
    let mut best: Option<(&str, i64)> = None;
    for (g, ps) in &all {
        for &p in ps {
            if pid_top(p, &top) && best.map(|b| p > b.1).unwrap_or(true) {
                best = Some((g, p));
            }
        }
    }
    if let Some((g, p)) = best {
        println!("{} {}", g, p);
    }
}
