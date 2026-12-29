//! Daftar mode layar (resolusi + refresh rate) dari `dumpsys display`, ditulis sebagai rr_modes.json.
use crate::json::q;
use crate::util::*;

#[derive(Debug, Clone, PartialEq)]
pub struct Mode {
    pub id: i64,
    pub w: i64,
    pub h: i64,
    pub fps: f64,
}

impl Mode {
    pub fn hz(&self) -> i64 {
        (self.fps + 0.5) as i64
    }
}

fn num_after(seg: &str, key: &str) -> Option<f64> {
    let i = seg.find(key)? + key.len();
    let t: String = seg[i..].chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    if t.is_empty() {
        None
    } else {
        t.parse().ok()
    }
}

/// Satu potongan teks yang diawali "id=" -> Mode. Nama kunci refresh bergantung versi Android.
fn mode_from(seg: &str) -> Option<Mode> {
    let end = seg.find('}').unwrap_or(seg.len()).min(400);
    let seg = &seg[..end];
    let id = num_after(seg, "id=")? as i64;
    let w = num_after(seg, "width=")? as i64;
    let h = num_after(seg, "height=")? as i64;
    let fps = ["fps=", "peakRefreshRate=", "refreshRate=", "vsyncRate="].iter().find_map(|k| num_after(seg, k))?;
    if w <= 0 || h <= 0 || fps < 1.0 || fps > 1000.0 {
        return None;
    }
    Some(Mode { id, w, h, fps })
}

fn scan(text: &str) -> Vec<Mode> {
    let mut v: Vec<Mode> = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find("{id=") {
        rest = &rest[i + 1..];
        if let Some(m) = mode_from(rest) {
            if !v.iter().any(|x| x.id == m.id && x.w == m.w && x.h == m.h && x.hz() == m.hz()) {
                v.push(m);
            }
        }
    }
    v
}

/// Mode layar utama: baris pertama berisi `supportedModes [` (urut id); cadangan: seluruh dump tanpa duplikat.
pub fn parse(dump: &str) -> Vec<Mode> {
    if let Some(l) = dump.lines().find(|l| l.contains("supportedModes [")) {
        let v = scan(l);
        if !v.is_empty() {
            return v;
        }
    }
    scan(dump)
}

/// Ukuran layar saat ini dari baris "real W x H".
pub fn real_size(dump: &str) -> Option<(i64, i64)> {
    let i = dump.find("real ")? + 5;
    let mut it = dump[i..].split_whitespace();
    let w: i64 = it.next()?.parse().ok()?;
    if it.next()? != "x" {
        return None;
    }
    let h: i64 = it.next()?.trim_end_matches(|c: char| !c.is_ascii_digit()).parse().ok()?;
    Some((w, h))
}

pub fn to_json(modes: &[Mode], cur: Option<(i64, i64)>, t: u64) -> String {
    let mut hz: Vec<i64> = modes.iter().map(|m| m.hz()).collect();
    hz.sort();
    hz.dedup();
    let ms: Vec<String> = modes.iter().map(|m| format!("{{\"id\":{},\"w\":{},\"h\":{},\"hz\":{},\"fps\":{:.3}}}", m.id, m.w, m.h, m.hz(), m.fps)).collect();
    let (cw, ch) = cur.unwrap_or((0, 0));
    format!("{{\"t\":{},\"current\":{{\"w\":{},\"h\":{}}},\"hz\":[{}],\"modes\":[{}]}}", t, cw, ch, hz.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(","), ms.join(","))
}

/// Jalankan dumpsys sekali dan hasilkan JSON; None bila tidak ada mode terbaca.
pub fn read_json() -> Option<String> {
    let d = run("dumpsys", &["display"]);
    let m = parse(&d);
    if m.is_empty() {
        return None;
    }
    Some(to_json(&m, real_size(&d), epoch()))
}

pub fn cli(arg: &str) {
    match read_json() {
        Some(j) => {
            if arg == "write" {
                let _ = std::fs::create_dir_all(dpath("api"));
                write_atomic(&dpath("api/rr_modes.json"), &j, None);
            }
            println!("{}", j);
        }
        None => {
            println!("{{\"error\":{}}}", q("daftar mode layar tidak terbaca"));
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A12: &str = "  mBaseDisplayInfo=DisplayInfo{...}\n    DisplayDeviceInfo{\"Built-in Screen\": uniqueId=\"local:4630946\", 1080 x 2460, modeId 3, defaultModeId 1, supportedModes [{id=1, width=1080, height=2460, fps=60.000004, alternativeRefreshRates=[]}, {id=2, width=1080, height=2460, fps=90.0, alternativeRefreshRates=[]}, {id=3, width=1080, height=2460, fps=120.0, alternativeRefreshRates=[]}], colorMode 0\n      real 1080 x 2460, largest app 1080 x 2460\n";
    const A14: &str = "DisplayDeviceInfo{supportedModes [DisplayModeRecord{mMode={id=1, width=1080, height=2400, fps=60.0, vsync=60.0, alternativeRefreshRates=[90.0]}}, DisplayModeRecord{mMode={id=2, width=1080, height=2400, fps=90.0, vsync=90.0, alternativeRefreshRates=[60.0]}}], x}";
    const OLD: &str = "supportedModes [{id=1, width=1080, height=2340, fps=60.0}, {id=2, width=1080, height=2340, fps=90.0}]";
    const NEWKEY: &str = "supportedModes [{id=4, width=720, height=1600, peakRefreshRate=120.0, vsyncRate=240.0}]";

    #[test]
    fn android12() {
        let m = parse(A12);
        assert_eq!(m.iter().map(|x| x.hz()).collect::<Vec<_>>(), vec![60, 90, 120]);
        assert_eq!(m[0].id, 1);
        assert_eq!((m[2].w, m[2].h), (1080, 2460));
        assert_eq!(real_size(A12), Some((1080, 2460)));
    }

    #[test]
    fn android14_record() {
        let m = parse(A14);
        assert_eq!(m.len(), 2);
        assert_eq!((m[1].id, m[1].hz()), (2, 90));
    }

    #[test]
    fn old_and_new_keys() {
        assert_eq!(parse(OLD).len(), 2);
        let m = parse(NEWKEY);
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].hz(), 120);
    }

    #[test]
    fn fallback_whole_dump_dedupes() {
        let d = "a {id=1, width=1080, height=2400, fps=60.0}\nb {id=1, width=1080, height=2400, fps=60.0}\nc {id=2, width=1080, height=2400, fps=120.0}";
        assert_eq!(parse(d).len(), 2);
    }

    #[test]
    fn json_shape() {
        let j = to_json(&parse(A12), Some((1080, 2460)), 7);
        let v = crate::json::parse(&j).unwrap();
        assert_eq!(v.get("hz"), Some(&crate::json::J::Arr(vec![crate::json::J::Num(60.0), crate::json::J::Num(90.0), crate::json::J::Num(120.0)])));
        assert_eq!(v.get("current").and_then(|c| c.get("w")).and_then(|x| x.as_i64()), Some(1080));
    }

    #[test]
    fn garbage_gives_nothing() {
        assert!(parse("nothing useful {id=x}").is_empty());
        assert!(parse("").is_empty());
    }
}
