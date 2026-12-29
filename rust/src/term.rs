//! T minal: sesi shell interaktif berbasis PTY (tanpa dependensi luar, hanya deklarasi libc).
//! start -> daemon `term_run` membuat pty + shell; keluaran ditambah ke term.out, masukan dari fifo term.in.
//! Protokol di fifo: byte biasa diteruskan ke shell; "\0R<kolom>,<baris>;" = ubah ukuran jendela.
use crate::util::dpath;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::raw::{c_char, c_int, c_ulong, c_void};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::Duration;

#[repr(C)]
pub(crate) struct PollFd {
    pub(crate) fd: c_int,
    pub(crate) events: i16,
    pub(crate) revents: i16,
}
#[repr(C)]
struct WinSz {
    row: u16,
    col: u16,
    x: u16,
    y: u16,
}
extern "C" {
    fn posix_openpt(flags: c_int) -> c_int;
    fn grantpt(fd: c_int) -> c_int;
    fn unlockpt(fd: c_int) -> c_int;
    fn ptsname_r(fd: c_int, buf: *mut c_char, len: usize) -> c_int;
    fn ioctl(fd: c_int, req: c_ulong, ...) -> c_int;
    fn setsid() -> c_int;
    fn poll(fds: *mut PollFd, n: c_ulong, ms: c_int) -> c_int;
    fn read(fd: c_int, buf: *mut c_void, n: usize) -> isize;
    fn write(fd: c_int, buf: *const c_void, n: usize) -> isize;
    fn mkfifo(path: *const c_char, mode: u32) -> c_int;
    fn kill(pid: c_int, sig: c_int) -> c_int;
}
const O_RDWR: c_int = 2;
const O_NOCTTY: c_int = 0o400;
const TIOCSCTTY: c_ulong = 0x540E;
const TIOCSWINSZ: c_ulong = 0x5414;
const POLLIN: i16 = 1;
const MAX_OUT: u64 = 2 * 1024 * 1024;

fn alive() -> Option<i32> {
    let p: i32 = fs::read_to_string(dpath("term.pid")).ok()?.trim().parse().ok()?;
    if p > 1 && fs::metadata(format!("/proc/{}", p)).is_ok() {
        Some(p)
    } else {
        None
    }
}

fn set_size(master: c_int, cols: u16, rows: u16) {
    let w = WinSz { row: rows.max(2), col: cols.max(10), x: 0, y: 0 };
    unsafe { ioctl(master, TIOCSWINSZ, &w as *const WinSz) };
}

pub fn start(cols: &str, rows: &str, cwd: &str) {
    if alive().is_some() {
        println!("running");
        return;
    }
    let _ = fs::remove_file(dpath("term.pid"));
    let exe = std::env::current_exe().unwrap_or_else(|_| "ultrapowerd".into());
    let mut c = Command::new(exe);
    c.args(["term_run", cols, rows, cwd]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    unsafe {
        c.pre_exec(|| {
            setsid();
            Ok(())
        });
    }
    if c.spawn().is_err() {
        println!("gagal");
        return;
    }
    for _ in 0..40 {
        if alive().is_some() {
            println!("ok");
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    println!("gagal");
}

pub fn stop() {
    if let Some(p) = alive() {
        unsafe { kill(p, 15) };
    }
    let _ = fs::remove_file(dpath("term.pid"));
    println!("ok");
}

fn b64dec(s: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => continue,
        } as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    out
}

/// `term send <base64>`: tulis ke fifo tanpa memblokir (gagal cepat bila sesi tidak ada).
pub fn send(b64: &str) {
    let d = b64dec(b64);
    match OpenOptions::new().write(true).custom_flags(0o4000).open(dpath("term.in")) {
        Ok(mut f) => {
            let _ = f.write_all(&d);
            println!("ok");
        }
        Err(_) => println!("mati"),
    }
}

pub fn status() {
    println!("{}", if alive().is_some() { 1 } else { 0 });
}

/// `term read <offset>`: baris 1 = offset baru, sisanya teks baru (UTF-8; potongan karakter di ujung ditunda).
pub fn read_out(off: &str) {
    let off: u64 = off.parse().unwrap_or(0);
    let run = alive().is_some();
    let mut f = match File::open(dpath("term.out")) {
        Ok(f) => f,
        Err(_) => {
            println!("0 {}", run as u8);
            return;
        }
    };
    let size = f.metadata().map(|m| m.len()).unwrap_or(0);
    let off = if off > size { 0 } else { off };
    let n = (size - off).min(65536) as usize;
    let mut buf = vec![0u8; n];
    use std::io::Seek;
    let _ = f.seek(std::io::SeekFrom::Start(off));
    let got = f.read(&mut buf).unwrap_or(0);
    buf.truncate(got);
    let mut end = buf.len();
    // jangan potong di tengah karakter UTF-8
    let mut back = 0;
    while end > 0 && back < 4 {
        let b = buf[end - 1];
        if b & 0xC0 == 0x80 {
            end -= 1;
            back += 1;
        } else {
            if b >= 0xC0 {
                let need = if b >= 0xF0 { 4 } else if b >= 0xE0 { 3 } else { 2 };
                if back + 1 < need {
                    end -= 1;
                } else {
                    end += back;
                }
            } else {
                end += back;
            }
            break;
        }
    }
    let end = end.min(buf.len());
    println!("{} {}", off + end as u64, run as u8);
    let out = std::io::stdout();
    let mut o = out.lock();
    let _ = o.write_all(String::from_utf8_lossy(&buf[..end]).as_bytes());
}

pub fn run(cols: &str, rows: &str, cwd: &str) {
    let cols: u16 = cols.parse().unwrap_or(80);
    let rows: u16 = rows.parse().unwrap_or(24);
    let _ = fs::remove_file(dpath("term.out"));
    let fifo = format!("{}\0", dpath("term.in"));
    let _ = fs::remove_file(dpath("term.in"));
    unsafe { mkfifo(fifo.as_ptr() as *const c_char, 0o600) };
    let fin = match OpenOptions::new().read(true).write(true).open(dpath("term.in")) {
        Ok(f) => f,
        Err(_) => return,
    };
    let mut out = match OpenOptions::new().create(true).append(true).open(dpath("term.out")) {
        Ok(f) => f,
        Err(_) => return,
    };
    let master = unsafe { posix_openpt(O_RDWR | O_NOCTTY) };
    if master < 0 || unsafe { grantpt(master) } != 0 || unsafe { unlockpt(master) } != 0 {
        let _ = out.write_all(b"[gagal membuat pty]\r\n");
        let _ = fs::remove_file(dpath("term.pid"));
        return;
    }
    let mut nm = [0 as c_char; 128];
    unsafe { ptsname_r(master, nm.as_mut_ptr(), nm.len()) };
    let path = unsafe { std::ffi::CStr::from_ptr(nm.as_ptr()) }.to_string_lossy().to_string();
    set_size(master, cols, rows);
    let slave = match OpenOptions::new().read(true).write(true).custom_flags(O_NOCTTY).open(&path) {
        Ok(f) => f,
        Err(_) => return,
    };
    let sfd = {
        use std::os::unix::io::AsRawFd;
        slave.as_raw_fd()
    };
    let (s1, s2) = (slave.try_clone().unwrap(), slave.try_clone().unwrap());
    let dir = if fs::metadata(cwd).is_ok() { cwd } else { "/data/local/tmp" };
    let mut c = Command::new("sh");
    c.arg("-i");
    c.current_dir(dir)
        .env("TERM", "xterm-256color")
        .env("HOME", "/data/local/tmp")
        .env("PS1", "root@comatoze:$PWD# ")
        .env("COLUMNS", cols.to_string())
        .env("LINES", rows.to_string())
        .stdin(Stdio::from(slave))
        .stdout(Stdio::from(s1))
        .stderr(Stdio::from(s2));
    unsafe {
        c.pre_exec(move || {
            setsid();
            let r = ioctl(sfd, TIOCSCTTY, 0 as c_int);
            if r != 0 && std::env::var("TERM_DEBUG").is_ok() {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = match c.spawn() {
        Ok(ch) => ch,
        Err(e) => {
            let _ = writeln!(out, "[gagal menjalankan sh: {}]\r", e);
            let _ = fs::remove_file(dpath("term.pid"));
            return;
        }
    };
    drop(c);
    let _ = fs::write(dpath("term.pid"), std::process::id().to_string());
    let ffd = {
        use std::os::unix::io::AsRawFd;
        fin.as_raw_fd()
    };
    let mut buf = [0u8; 8192];
    let mut pend: Vec<u8> = Vec::new();
    loop {
        let mut fds = [PollFd { fd: master, events: POLLIN, revents: 0 }, PollFd { fd: ffd, events: POLLIN, revents: 0 }];
        unsafe { poll(fds.as_mut_ptr(), 2, 400) };
        if fds[0].revents != 0 {
            let n = unsafe { read(master, buf.as_mut_ptr() as *mut c_void, buf.len()) };
            if n > 0 {
                let _ = out.write_all(&buf[..n as usize]);
                if out.metadata().map(|m| m.len()).unwrap_or(0) > MAX_OUT {
                    let _ = out.set_len(0);
                }
            } else if n <= 0 && fds[0].revents & !POLLIN != 0 {
                // EIO saat shell menutup slave
            }
        }
        if fds[1].revents & POLLIN != 0 {
            let n = unsafe { read(ffd, buf.as_mut_ptr() as *mut c_void, buf.len()) };
            if n > 0 {
                pend.extend_from_slice(&buf[..n as usize]);
                // ekstrak perintah ukuran "\0R c,r;"
                loop {
                    let z = match pend.iter().position(|&b| b == 0) {
                        Some(z) => z,
                        None => break,
                    };
                    if z > 0 {
                        let d: Vec<u8> = pend.drain(..z).collect();
                        wr(master, &d);
                        continue;
                    }
                    match pend.iter().position(|&b| b == b';') {
                        Some(e) => {
                            let cmd: Vec<u8> = pend.drain(..=e).collect();
                            let s = String::from_utf8_lossy(&cmd[1..cmd.len() - 1]).to_string();
                            if let Some(r) = s.strip_prefix('R') {
                                let mut it = r.split(',');
                                let cc = it.next().and_then(|x| x.parse().ok()).unwrap_or(cols);
                                let rr = it.next().and_then(|x| x.parse().ok()).unwrap_or(rows);
                                set_size(master, cc, rr);
                            }
                        }
                        None => break, // menunggu sisa perintah
                    }
                }
                if !pend.contains(&0) && !pend.is_empty() {
                    let d = std::mem::take(&mut pend);
                    wr(master, &d);
                }
            }
        }
        if let Ok(Some(_)) = child.try_wait() {
            // kuras sisa keluaran
            loop {
                let mut f1 = [PollFd { fd: master, events: POLLIN, revents: 0 }];
                if unsafe { poll(f1.as_mut_ptr(), 1, 100) } <= 0 {
                    break;
                }
                let n = unsafe { read(master, buf.as_mut_ptr() as *mut c_void, buf.len()) };
                if n <= 0 {
                    break;
                }
                let _ = out.write_all(&buf[..n as usize]);
            }
            let _ = out.write_all(b"\r\n[sesi selesai]\r\n");
            break;
        }
    }
    let _ = fs::remove_file(dpath("term.pid"));
}

fn wr(fd: c_int, d: &[u8]) {
    let mut o = 0;
    while o < d.len() {
        let n = unsafe { write(fd, d[o..].as_ptr() as *const c_void, d.len() - o) };
        if n <= 0 {
            break;
        }
        o += n as usize;
    }
}
