# Comatoze v2.39
- `module/`  : modul KernelSU (skrip, WebUI, Zygisk .so)
- `app/`     : aplikasi manager + crosshair (Java, tanpa dependensi)
- Build: push ke GitHub (atau Actions > Run workflow). Hasil: artifact `Comatoze-v2_37_0` (zip siap flash, sudah berisi APK).

## Telemetri lewat berkas (v541)
Daemon `ultrapowerd api` (satu proses, dijalankan modul saat boot) mengambil sampel CPU/GPU/status lalu menulis berkas ke
`/data/adb/ultrapower/api/` dan ke `files/api/` milik aplikasi (manager + Space). Aplikasi membaca dengan File IO biasa;
bila berkas tidak ada/basi, aplikasi otomatis memakai jalur lama (proses `su` + `statloop`/`fastloop`).
- `st` baris status tiap 2 dtk; `fs` baris FPS/beban (+ paket yang diukur) hanya saat ada yang meminta (berkas `want`)
- `api.json`, `current_fps`, `current_mode`, `current_game`; `rr_modes.json` (resolusi + Hz layar); `device.json`; `games.json`
- Perintah: `ultrapower api start|stop|status|refresh|want [paket]`, `rrmodes`, `socinfo`
- Config per game: `ultrapower gamecfg export|import [berkas]` (JSON, default `/sdcard/Comatoze/games.json`), `gamecfg get <paket>`
- Game Mode Android per game: `ultrapower gp_gmode <paket> perf|std|batt|-` (dipasang sebelum game dibuka, tidak saat game jalan)
