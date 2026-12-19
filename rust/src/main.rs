//! ultrapowerd: pendamping native modul Comatoze. Hanya std Rust, tanpa dependensi luar.
mod fps;
mod game;
mod rec;
mod scr;
mod status;
mod sys;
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
        "version" => println!("ultrapowerd {}", env!("CARGO_PKG_VERSION")),
        _ => {
            eprintln!("pakai: ultrapowerd fastloop [paket] | statloop | statline | rec_run <paket> | scrrec <paket> | scrtoggle <paket> | gamefg | version");
            std::process::exit(2);
        }
    }
}
