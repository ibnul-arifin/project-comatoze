//! ultrapowerd: pendamping native modul Comatoze. Hanya std Rust, tanpa dependensi luar.
mod fps;
mod game;
mod rec;
mod scr;
mod status;
mod sys;
mod term;
mod util;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let arg = |i: usize| a.get(i).map(String::as_str).unwrap_or("");
    match arg(1) {
        "fastloop" => status::fastloop(arg(2)),
        "statloop" => status::statloop(),
        "statline" => println!("{}", status::statline(sys::bat_level(), sys::gpu_dir().as_deref())),
        "rec_run" => rec::rec_run(arg(2)),
        "scrrec" => scr::scrrec(arg(2)),
        "scrtoggle" => scr::toggle(arg(2)),
        "gamefg" => game::gamefg(),
        "fpsdiag" => {
            let mut p = arg(2).to_string();
            if p.is_empty() {
                p = util::ingame().unwrap_or_default();
            }
            if !util::pkg_ok(&p) {
                println!("tidak ada game di depan: buka game dulu, lalu jalankan lagi");
            } else {
                fps::report(&p);
            }
        }
        "term" => match arg(2) {
            "start" => term::start(arg(3), arg(4), arg(5)),
            "stop" => term::stop(),
            "status" => term::status(),
            "send" => term::send(arg(3)),
            "read" => term::read_out(arg(3)),
            _ => std::process::exit(2),
        },
        "term_run" => term::run(arg(2), arg(3), arg(4)),
        "version" => println!("ultrapowerd {}", env!("CARGO_PKG_VERSION")),
        _ => {
            eprintln!("pakai: ultrapowerd fastloop [paket] | statloop | statline | rec_run <paket> | scrrec <paket> | scrtoggle <paket> | gamefg | term start|stop|status|read | version");
            std::process::exit(2);
        }
    }
}
