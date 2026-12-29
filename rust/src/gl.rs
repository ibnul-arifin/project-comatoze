//! Daftar game (`games.txt`): tambah/hapus tanpa fork proses. Dipindah dari skrip ke Rust.
//! Menolak nama paket yang tidak valid dan merapikan berkas yang baris terakhirnya tidak berakhir newline
//! (penyebab paket baru "menempel" ke paket sebelumnya).
use std::fs;
use std::path::Path;

pub fn pkg_ok(p: &str) -> bool {
    !p.is_empty() && p.len() <= 200 && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_')
}

/// Baca daftar: satu paket per baris, buang spasi/CR/baris kosong/duplikat. Aman untuk berkas tanpa newline akhir.
pub fn load(path: &Path) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for l in fs::read_to_string(path).unwrap_or_default().lines() {
        let l = l.trim();
        if pkg_ok(l) && !v.iter().any(|x| x == l) { v.push(l.to_string()); }
    }
    v
}

fn save(path: &Path, v: &[String]) -> bool {
    let mut s = v.join("\n");
    if !s.is_empty() { s.push('\n'); }
    let tmp = path.with_extension("t");
    fs::write(&tmp, s).is_ok() && fs::rename(&tmp, path).is_ok()
}

/// Tambah paket. Hasil: Ok(jumlah) atau Err(pesan).
pub fn add(path: &Path, pkg: &str) -> Result<usize, &'static str> {
    if !pkg_ok(pkg) { return Err("paket tidak valid"); }
    let mut v = load(path);
    if !v.iter().any(|x| x == pkg) {
        v.push(pkg.to_string());
        if !save(path, &v) { return Err("gagal menulis"); }
    }
    Ok(v.len())
}

pub fn del(path: &Path, pkg: &str) -> Result<usize, &'static str> {
    if !pkg_ok(pkg) { return Err("paket tidak valid"); }
    let mut v = load(path);
    v.retain(|x| x != pkg);
    if !save(path, &v) { return Err("gagal menulis"); }
    Ok(v.len())
}

pub fn cli(a: &[&str]) {
    let p = Path::new(&std::env::var("UPD_DIR").unwrap_or_else(|_| "/data/adb/ultrapower".into())).join("games.txt");
    let r = match (a.first().copied(), a.get(1).copied()) {
        (Some("add"), Some(x)) => add(&p, x),
        (Some("del"), Some(x)) => del(&p, x),
        _ => Err("pakai: gamelist add|del <paket>"),
    };
    match r { Ok(n) => println!("OK|{}", n), Err(e) => println!("ERR|{}", e) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn add_del_and_missing_newline() {
        let d = std::env::temp_dir().join(format!("gl_t_{}", std::process::id()));
        let _ = fs::create_dir_all(&d);
        let p = d.join("games.txt");
        fs::write(&p, "a.b").unwrap(); // tanpa newline akhir
        assert_eq!(add(&p, "c.d"), Ok(2));
        assert_eq!(fs::read_to_string(&p).unwrap(), "a.b\nc.d\n");
        assert_eq!(add(&p, "c.d"), Ok(2)); // tanpa duplikat
        assert_eq!(add(&p, "x y"), Err("paket tidak valid"));
        assert_eq!(del(&p, "a.b"), Ok(1));
        assert_eq!(load(&p), vec!["c.d".to_string()]);
        let _ = fs::remove_dir_all(&d);
    }
}
