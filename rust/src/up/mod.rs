//! Dispatcher perintah backend `ultrapowerd up ...` — port `ultrapower_main` dari skrip shell.
pub mod audio;
pub mod charging;
pub mod display;
pub mod features;
pub mod game;
pub mod maint;
pub mod mode;
pub mod sleepm;
pub mod store;
pub mod thermal;
pub mod touch;
pub mod tuning;
use crate::up::store::{bg, bgx, cfgv, read, set_cfg};
use crate::util::{dpath, exists};
use std::io::Write;
use std::process::{Command, Stdio};
use std::time::Duration;

fn g<'a>(args: &'a [String], i: usize) -> &'a str {
    args.get(i).map(String::as_str).unwrap_or("")
}

fn from<'a>(args: &'a [String], n: usize) -> &'a [String] {
    if args.len() > n {
        &args[n..]
    } else {
        &[]
    }
}

fn emit(s: String) {
    if !s.is_empty() {
        println!("{}", s);
    }
}

fn usage() {
    println!("usage: ultrapower {{mode perf|plite|balance|eco | thermal on|off | feat <nama> on|off | refresh 60|90|120 | feat hzforce on|off (bawaan on) | rlearn snap <Hz>|build|show [all]|add <ns> <kunci>|clear | gpu_fix <kHz|0> | cpu_gov <policyN|all> <gov> | cpu_freq <policyN> <min> <max> | gpu_gov <gov> | gpu_freq <min> <max> | spoofapp add <paket> <key> <manufacturer> <model> [0|1] | spoofapp flag <paket> on|full 0|1 | spoofapp test <paket> | spoofapp del <paket> | status}}");
}

fn clear_ttl(cmd: &str, second: &str) {
    match cmd {
        "status" | "mode" | "thermal" => {}
        "feat" => {
            if second == "dnd" || second == "hzlock120" {
                maint::rm_glob_dir("c.t.");
            }
        }
        _ => maint::rm_glob_dir("c.t."),
    }
}

fn renice_self() {
    let pid = std::process::id().to_string();
    let _ = Command::new("renice")
        .args(["-n", "10", "-p", &pid])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn fpsdiag(arg: &str) {
    let exe = std::env::current_exe()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| "/data/adb/modules/ultrapower/bin/ultrapowerd".to_string());
    let out = Command::new("sh")
        .arg("-c")
        .arg("exec \"$0\" fpsdiag \"$1\" 2>&1")
        .arg(&exe)
        .arg(arg)
        .stdin(Stdio::null())
        .output();
    let bytes = out.map(|o| o.stdout).unwrap_or_default();
    let _ = std::fs::write("/sdcard/UltraPower-fps.txt", &bytes);
    let mut so = std::io::stdout();
    let _ = so.write_all(&bytes);
    let _ = so.flush();
}

/// Keadaan awal yang dulu dibuat di baris atas skrip shell: folder data, config bawaan, berkas `custom`.
fn ensure_state() {
    let _ = std::fs::create_dir_all(dpath(""));
    let cfg = dpath("config");
    if !exists(&cfg) {
        let _ = std::fs::write(&cfg, "MODE=balance\nTHERMAL=on\n");
    }
    let cus = dpath("custom");
    if !exists(&cus) {
        let _ = std::fs::write(&cus, "");
    }
}

pub fn dispatch(args: &[String]) {
    ensure_state();
    dispatch_with(args, true);
}

fn dispatch_with(args: &[String], do_clear: bool) {
    let cmd = g(args, 0);
    let hidden = cmd.starts_with("__");
    if do_clear && !hidden {
        clear_ttl(cmd, g(args, 1));
    }
    match cmd {
        "__delay" => {
            let secs = g(args, 1).parse::<u64>().unwrap_or(0);
            if secs > 0 {
                std::thread::sleep(Duration::from_secs(secs));
            }
            dispatch_with(from(args, 2), false);
            return;
        }
        "__trim" => {
            maint::trim_job();
            return;
        }
        "__bgdexopt" => {
            maint::bgdexopt_job();
            return;
        }
        _ if hidden => {
            if !game::hidden_job(args) {
                usage();
            }
            return;
        }
        "mode" => {
            let m = g(args, 1);
            mode::set_mode(m, "");
            if exists(&dpath("fp_on")) {
                game::fp_on();
            }
            game::game_sync();
            emit(mode::mode_report(m));
            bgx(&["mode_reassert", m]);
        }
        "sleepm" => sleepm::slp_cmd(from(args, 1)),
        "audio" => audio::aud_cmd(from(args, 1)),
        "slp_wd" => sleepm::slp_wd(),
        "ntf_wd" => audio::ntf_wd(),
        "tune_info" => emit(display::tune_info()),
        "govcfg" => emit(display::govcfg(from(args, 1))),
        "svc_restart" => {
            let p = dpath("game.pid");
            if exists(&p) {
                if let Some(pid) = read(&p).trim().parse::<i64>().ok() {
                    if pid > 1 {
                        let _ = Command::new("kill")
                            .arg(pid.to_string())
                            .stdin(Stdio::null())
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .status();
                    }
                }
            }
            let _ = std::fs::remove_file(dpath("game.pid"));
            game::game_sync();
            println!("OK|layanan dimulai ulang");
        }
        "renderer" => emit(display::renderer(from(args, 1))),
        "tune_get" => emit(display::tune_get(g(args, 1))),
        "gp_tune" => emit(display::gp_tune(from(args, 1))),
        "bsaver" => {
            mode::bs_set(g(args, 1));
            println!("OK|BSV|{}", mode::bs_get());
        }
        "mode_reassert" => {
            let m = g(args, 1);
            std::thread::sleep(Duration::from_secs(4));
            if read(&dpath("emode")) == m && !exists(&dpath("prof_on")) {
                mode::cpu_mode(m);
                mode::gpu_mode(m);
                mode::batsaver(m);
            }
        }
        "thermal" => {
            let one: Vec<String> = if args.len() > 1 { vec![args[1].clone()] } else { Vec::new() };
            thermal::thermal(&one);
        }
        "thermal_check" => thermal::thermal_check(),
        "feat" => emit(features::feat(g(args, 1), g(args, 2))),
        "cpu_gov" => maint::cpu_gov(g(args, 1), g(args, 2)),
        "cpu_freq" => maint::cpu_freq(g(args, 1), g(args, 2), g(args, 3)),
        "refresh" => emit(display::refresh(g(args, 1), false)),
        "refresh_wd" => display::refresh_wd(),
        "rlearn" => emit(display::rlearn(from(args, 1))),
        "cpu_wd" => mode::cpu_wd(),
        "gpu_fix" => mode::gpu_fix(g(args, 1)),
        "gpu_gov" => maint::gpu_gov(g(args, 1)),
        "gpu_freq" => maint::gpu_freq(g(args, 1), g(args, 2)),
        "status" => emit(maint::status()),
        "cpugpu" => emit(maint::cpugpu_lines()),
        "gpuv2_fix" => maint::gpuv2_fix(g(args, 1)),
        "pstatus" => {
            renice_self();
            emit(maint::pstatus());
        }
        "cut" => set_cfg("CUT", g(args, 1)),
        "games" => emit(game::games(from(args, 1))),
        "gfx_scale" => emit(game::gfx_scale(from(args, 1))),
        "gfx_scale_reset" => emit(game::gfx_scale_reset(g(args, 1))),
        "gfx_driver" => {
            emit(game::gfx_driver(g(args, 1)));
            game::ui_restart();
        }
        "gfx_angle" => {
            emit(game::gfx_angle(g(args, 1)));
            game::ui_restart();
        }
        "tex" => {
            if g(args, 1) == "diag" {
                maint::tex_diag();
            } else {
                emit(maint::tex_cmd(from(args, 1)));
            }
        }
        "texcur" => emit(maint::tex_cmd(&["cur".to_string(), g(args, 1).to_string()])),
        "angle_app" => {
            emit(maint::angle_app(from(args, 1)));
            game::ui_restart();
        }
        "idleram" => emit(maint::idleram(from(args, 1))),
        "idleram_run" => maint::idleram_run(),
        "idleram_fast" => maint::idleram_fast(),
        "uirst" => match g(args, 1) {
            "on" | "off" => {
                let v = g(args, 1);
                set_cfg("UI_RST", v);
                println!("OK|restart UI {}", v);
            }
            "now" => {
                let _ = std::fs::remove_file(dpath("uirst"));
                set_cfg("UI_RST", "on");
                game::ui_restart();
                println!("OK|UI dimuat ulang");
            }
            _ => println!("UIRST|{}", cfgv("UI_RST")),
        },
        "cache" => emit(maint::cache_clean()),
        "trim" => emit(maint::trim_run()),
        "color" => match g(args, 1) {
            "set" => emit(maint::color_set(from(args, 2))),
            "reset" => emit(maint::color_reset()),
            _ => println!("ERR|perintah color tidak dikenal"),
        },
        "gp_cfg" => set_cfg(&format!("GP_{}", g(args, 1).to_ascii_uppercase()), g(args, 2)),
        "gp_game" => emit(game::gp_game(g(args, 1), g(args, 2), g(args, 3))),
        "gdiag" => game::gdiag(),
        "api" => {
            let s = g(args, 1).to_string();
            crate::api::cli(&[s.as_str()]);
        }
        "rrmodes" => crate::rr::cli("write"),
        "socinfo" => crate::soc::cli(),
        "gamecfg" => {
            let p = if g(args, 2).is_empty() { "/sdcard/Comatoze/games.json" } else { g(args, 2) };
            match g(args, 1) {
                "export" => crate::gamecfg::cli(&["export", p]),
                "import" => crate::gamecfg::cli(&["import", p]),
                "get" => crate::gamecfg::cli(&["get", g(args, 2)]),
                _ => println!("ERR|pakai: gamecfg export|import|get"),
            }
        }
        "gamecfg_apply" => {
            game::game_sync();
            game::gfx_apply_all();
            println!("OK");
        }
        "gp_gmode" => emit(game::gp_gmode(g(args, 1), g(args, 2))),
        "ver" => game::ver_check(),
        "fixboot" => game::fixboot(),
        "rec" => emit(maint::rec(from(args, 1))),
        "rec_run" => crate::rec::rec_run(g(args, 1)),
        "chg_wd" => charging::chg_wd(),
        "chgreset" => emit(charging::chg_reset()),
        "game_wd" => game::game_wd(),
        "game_wd_sup" => game::game_wd_sup(),
        "probe" => maint::probe(),
        "qact" => emit(maint::qact(g(args, 1))),
        "gp_opt" => emit(game::gp_opt(g(args, 1), g(args, 2), g(args, 3))),
        "fastpre" => game::fastpre(g(args, 1)),
        "gamelaunch" => emit(game::gamelaunch(g(args, 1))),
        "gameprep" => game::gameprep(g(args, 1)),
        "fpsdiag" => fpsdiag(g(args, 1)),
        "ramwl" => emit(game::ramwl(from(args, 1))),
        "ramc" => {
            renice_self();
            emit(maint::ramc());
        }
        "appperm" => maint::app_perm(),
        "dexopt" => match g(args, 1) {
            "start" => emit(features::dexopt_start(g(args, 2))),
            "stop" => emit(features::dexopt_stop()),
            _ => println!("ERR|perintah dexopt tidak dikenal"),
        },
        "dexopt_run" => features::dexopt_run(g(args, 1)),
        "adoze_wd" => features::adoze_wd(),
        "f2fs_wd" => features::f2fs_wd(),
        "f2fs_run" => emit(features::f2fs_gc_run()),
        "f2fsgc" => match g(args, 1) {
            "run" => {
                bgx(&["f2fs_run"]);
                println!("OK|GC dijalankan di latar");
            }
            _ => emit(features::f2fs_status()),
        },
        "iosched" => match g(args, 1) {
            "set" => emit(display::ios_set(g(args, 2))),
            _ => println!(
                "IOS|{}|{}",
                display::ios_cur(),
                display::ios_list().replace(' ', ",")
            ),
        },
        "zram" => match g(args, 1) {
            "start" => emit(features::zram_start(g(args, 2))),
            _ => println!("ERR|perintah zram tidak dikenal"),
        },
        "zram_run" => features::zram_run(g(args, 1)),
        "dram" => match g(args, 1) {
            "set" => emit(display::dram_set(g(args, 2))),
            _ => println!("ERR|perintah dram tidak dikenal"),
        },
        "ged" => match g(args, 1) {
            "set" => emit(display::ged_set(g(args, 2))),
            _ => println!("ERR|perintah ged tidak dikenal"),
        },
        "thr_scan" => thermal::thr_scan(),
        "statline" => println!(
            "{}",
            crate::status::statline(crate::sys::bat_level(), crate::sys::gpu_dir().as_deref())
        ),
        "ue" => emit(maint::ue(from(args, 1))),
        "ue_compile" => maint::ue_compile(g(args, 1)),
        "statloop" => crate::status::statloop(),
        "gw_heal" => maint::gw_heal(),
        "fastloop" => crate::status::fastloop(g(args, 1)),
        "boot" => maint::boot(),
        "dpi" => emit(maint::dpi_set(g(args, 1))),
        "dpi_reset" => emit(maint::dpi_reset()),
        "dns" => emit(features::dns_set(g(args, 1), g(args, 2))),
        "cool_start" => emit(maint::cool_start()),
        "cool_stop" => emit(maint::cool_stop()),
        "cool_wd" => maint::cool_wd(),
        "killall" => emit(maint::killall_apps()),
        "spoofapp" => match g(args, 1) {
            "add" => emit(maint::spoofapp_add(from(args, 2))),
            "chip" => emit(maint::spoofapp_chip(from(args, 2))),
            "flag" => emit(maint::spoofapp_flag(from(args, 2))),
            "test" => emit(maint::spoofapp_test(g(args, 2))),
            "del" => emit(maint::spoofapp_del(g(args, 2))),
            _ => println!("ERR|perintah spoofapp tidak dikenal"),
        },
        _ => usage(),
    }
}
