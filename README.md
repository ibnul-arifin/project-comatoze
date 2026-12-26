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
- Diagnosa bila aplikasi tidak membaca berkas (jalankan sebagai root): `ultrapower api status` (alive/dead + umur berkas),
  `ls -lZ /data/data/com.comatoze/files/api/` (pemilik + label SELinux), `logcat -d | grep -i "avc.*comatoze"` (penolakan SELinux).
  Daemon sengaja tidak memakai `restorecon` di folder data aplikasi; berkas baru mewarisi label folder.

## Keandalan mode / gagang / FPS (v543)
- Mode: `set_mode` mencatat mode baru di AWAL (bukan di akhir), jadi notifikasi, tile, panel, dan WebUI langsung melihat mode baru
  selagi penerapan CPU/GPU yang berat masih jalan. Panel mengunci tampilan mode 25 dtk atau sampai status backend sama;
  menekan mode yang sedang aktif mengirim ulang perintah (maks 1x per 2,5 dtk). WebUI: tiap aksi punya batas waktu supaya satu
  perintah yang menggantung tidak menahan antrean (mode 40 dtk, lainnya 60 dtk).
- Gagang/overlay: posisi dihitung ulang saat layar diputar/berubah; view yang dilepas sistem dibuat ulang; kesalahan tak terduga
  di loop status/overlay ditangkap (tidak mematikan proses). `killall` tidak lagi mematikan paket `com.comatoze*`.
- FPS: bila layer yang dipilih tidak mengeluarkan frame, sampler pindah ke `timestats` setelah ±9 sampel; angka terakhir ditahan ±8 dtk.
  Bukti di perangkat: `ultrapower fpsdiag` dan berkas `fps.dbg`.
- Kode mati dibuang dari WebUI (26 fungsi yang tidak pernah dipanggil, ±13 KB).

## Tile fitur besar di panel geser (v544)
- Tombol kecil di tab Fitur (RAM Cleaner, Jangan Ganggu, Rekam Layar, FPSGO) diganti tile besar bergaya keycap 3D. Tiap tile punya
  lencana ikon sendiri yang berubah dari bulat menjadi bintang-kue saat aktif; Rekam Layar berubah merah dan berdenyut saat merekam;
  RAM Cleaner berputar saat membersihkan. Status tampil sebagai teks kecil + titik indikator.
- Baris berpanah membuka halaman lain: Overlay FPS (submenu), Crosshair dan Thermal (pindah tab). Semua id tombol dan perintah lama
  tidak berubah (`feat dnd`, `feat fpsgooff`, `ramc`, perekam layar, submenu Overlay FPS).
- Sisa fitur Boot Animasi (UI WebUI yang tidak terjangkau + perintah `banim`) dibuang; `post-fs-data.sh` tetap membersihkan berkas
  overlay lama supaya animasi bawaan ROM yang dipakai.
