//! Nama pemasaran chipset dari kode SoC (ro.soc.model / ro.board.platform) + info perangkat.
//! Tabel disusun dari pengetahuan umum, BUKAN dari database resmi: kode yang tidak ada di tabel
//! ditampilkan apa adanya (kode aslinya), tidak ditebak.
use crate::json::q;
use crate::util::*;

/// (kode huruf besar, vendor, nama). Kode ambigu diberi nama keluarga, bukan satu nama yang mungkin salah.
const TABLE: &[(&str, &str, &str)] = &[
    // MediaTek Helio
    ("MT6761", "MediaTek", "Helio A22"),
    ("MT6762", "MediaTek", "Helio P22"),
    ("MT6765", "MediaTek", "Helio P35 / G35"),
    ("MT6768", "MediaTek", "Helio G70 / G80 / G85"),
    ("MT6769", "MediaTek", "Helio G70 / G80 / G85"),
    ("MT6771", "MediaTek", "Helio P60 / P70"),
    ("MT6779", "MediaTek", "Helio P90"),
    ("MT6781", "MediaTek", "Helio G96"),
    ("MT6785", "MediaTek", "Helio G90 / G95"),
    ("MT6789", "MediaTek", "Helio G99"),
    // MediaTek Dimensity
    ("MT6833", "MediaTek", "Dimensity 700 / 6020"),
    ("MT6853", "MediaTek", "Dimensity 720"),
    ("MT6873", "MediaTek", "Dimensity 800"),
    ("MT6875", "MediaTek", "Dimensity 820"),
    ("MT6877", "MediaTek", "Dimensity 900 / 920"),
    ("MT6885", "MediaTek", "Dimensity 1000 series"),
    ("MT6886", "MediaTek", "Dimensity 7200"),
    ("MT6891", "MediaTek", "Dimensity 1100"),
    ("MT6893", "MediaTek", "Dimensity 1200 / 1300"),
    ("MT6895", "MediaTek", "Dimensity 8100"),
    ("MT6897", "MediaTek", "Dimensity 8300"),
    ("MT6983", "MediaTek", "Dimensity 9000"),
    ("MT6985", "MediaTek", "Dimensity 9200"),
    ("MT6989", "MediaTek", "Dimensity 9300"),
    ("MT6991", "MediaTek", "Dimensity 9400"),
    // Qualcomm Snapdragon
    ("SM8750", "Qualcomm", "Snapdragon 8 Elite"),
    ("SM8650", "Qualcomm", "Snapdragon 8 Gen 3"),
    ("SM8550", "Qualcomm", "Snapdragon 8 Gen 2"),
    ("SM8475", "Qualcomm", "Snapdragon 8+ Gen 1"),
    ("SM8450", "Qualcomm", "Snapdragon 8 Gen 1"),
    ("SM8350", "Qualcomm", "Snapdragon 888"),
    ("SM8250", "Qualcomm", "Snapdragon 865"),
    ("SM8150", "Qualcomm", "Snapdragon 855"),
    ("SM7675", "Qualcomm", "Snapdragon 7+ Gen 3"),
    ("SM7550", "Qualcomm", "Snapdragon 7 Gen 3"),
    ("SM7475", "Qualcomm", "Snapdragon 7+ Gen 2"),
    ("SM7325", "Qualcomm", "Snapdragon 778G"),
    ("SM7250", "Qualcomm", "Snapdragon 765G"),
    ("SM6450", "Qualcomm", "Snapdragon 6 Gen 1"),
    ("SM6375", "Qualcomm", "Snapdragon 695"),
    ("SM6225", "Qualcomm", "Snapdragon 680"),
    ("SM4350", "Qualcomm", "Snapdragon 480"),
    // Samsung Exynos
    ("S5E9945", "Samsung", "Exynos 2400"),
    ("S5E9925", "Samsung", "Exynos 2200"),
    ("S5E9840", "Samsung", "Exynos 990"),
    // Google Tensor
    ("GS101", "Google", "Tensor G1"),
    ("GS201", "Google", "Tensor G2"),
    ("GS301", "Google", "Tensor G3"),
];

/// Nama kode platform Qualcomm (ro.board.platform) -> kode SM, hanya yang pasti.
const PLATFORM: &[(&str, &str)] = &[("kona", "SM8250"), ("lahaina", "SM8350"), ("taro", "SM8450"), ("kalama", "SM8550"), ("pineapple", "SM8650"), ("sun", "SM8750")];

#[derive(Debug, PartialEq)]
pub struct Soc {
    pub raw: String,
    pub vendor: String,
    pub name: String,
}

/// Ambil token kode (huruf+angka) di awal, huruf besar: "MT6789V/CD" -> "MT6789V", "SM8550-AB" -> "SM8550".
fn norm(raw: &str) -> String {
    raw.trim().chars().take_while(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_uppercase()
}

/// Cari nama pemasaran; `raw` boleh berupa model ("MT6789") atau platform ("kalama").
pub fn lookup(raw: &str) -> Soc {
    let n = norm(raw);
    let mut code = n.clone();
    if let Some((_, sm)) = PLATFORM.iter().find(|(p, _)| p.eq_ignore_ascii_case(raw.trim())) {
        code = sm.to_string();
    }
    let find = |c: &str| TABLE.iter().find(|(k, _, _)| *k == c);
    let mut hit = find(&code);
    if hit.is_none() {
        // varian berakhiran huruf (MT6789V, MT6769Z): coba tanpa huruf terakhir
        let t = code.trim_end_matches(|c: char| c.is_ascii_alphabetic());
        if t.len() >= 5 && t != code {
            hit = find(t);
        }
    }
    if let Some((_, v, nm)) = hit {
        return Soc { raw: raw.trim().to_string(), vendor: v.to_string(), name: nm.to_string() };
    }
    // Unisoc: T606, T616, T820, ... sudah berupa nama pemasaran
    let b = n.as_bytes();
    if b.len() == 4 && b[0] == b'T' && b[1..].iter().all(|c| c.is_ascii_digit()) {
        return Soc { raw: raw.trim().to_string(), vendor: "Unisoc".into(), name: format!("Unisoc {}", n) };
    }
    Soc { raw: raw.trim().to_string(), vendor: String::new(), name: String::new() }
}

fn prop(k: &str) -> String {
    run("getprop", &[k]).trim().to_string()
}

/// Kode SoC perangkat ini: ro.soc.model, lalu ro.board.platform, lalu ro.hardware (urutan sama dengan skrip).
pub fn device_soc() -> Soc {
    for k in ["ro.soc.model", "ro.board.platform", "ro.hardware"] {
        let v = prop(k);
        if v.is_empty() {
            continue;
        }
        let s = lookup(&v);
        if !s.name.is_empty() {
            return s;
        }
    }
    let raw = ["ro.soc.model", "ro.board.platform", "ro.hardware"].iter().map(|k| prop(k)).find(|v| !v.is_empty()).unwrap_or_default();
    Soc { raw, vendor: String::new(), name: String::new() }
}

pub fn device_json(t: u64) -> String {
    let s = device_soc();
    format!(
        "{{\"t\":{},\"brand\":{},\"model\":{},\"soc\":{},\"soc_name\":{},\"soc_vendor\":{},\"android\":{},\"sdk\":{},\"kernel\":{}}}",
        t,
        q(&prop("ro.product.brand")),
        q(&prop("ro.product.model")),
        q(&s.raw),
        q(&s.name),
        q(&s.vendor),
        q(&prop("ro.build.version.release")),
        q(&prop("ro.build.version.sdk")),
        q(run("uname", &["-r"]).trim())
    )
}

/// Keluaran satu baris untuk skrip/UI: SOCN|kode|vendor|nama (vendor/nama kosong bila tidak dikenal).
pub fn cli() {
    let s = device_soc();
    println!("SOCN|{}|{}|{}", s.raw, s.vendor, s.name);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_codes() {
        assert_eq!(lookup("MT6789").name, "Helio G99");
        assert_eq!(lookup("mt6789").vendor, "MediaTek");
        assert_eq!(lookup("SM8550").name, "Snapdragon 8 Gen 2");
        assert_eq!(lookup("s5e9925").name, "Exynos 2200");
    }

    #[test]
    fn variants_and_platforms() {
        assert_eq!(lookup("MT6789V/CD").name, "Helio G99");
        assert_eq!(lookup("SM8550-AB").name, "Snapdragon 8 Gen 2");
        assert_eq!(lookup("kalama").name, "Snapdragon 8 Gen 2");
        assert_eq!(lookup("MT6769Z").name, "Helio G70 / G80 / G85");
    }

    #[test]
    fn unisoc_and_unknown() {
        assert_eq!(lookup("T616").name, "Unisoc T616");
        let u = lookup("MT9999");
        assert!(u.name.is_empty() && u.vendor.is_empty());
        assert_eq!(u.raw, "MT9999");
        assert!(lookup("").name.is_empty());
    }

    #[test]
    fn table_has_no_duplicate_codes() {
        for (i, a) in TABLE.iter().enumerate() {
            assert!(TABLE.iter().skip(i + 1).all(|b| b.0 != a.0), "duplikat {}", a.0);
            assert_eq!(a.0, a.0.to_ascii_uppercase());
        }
    }
}
