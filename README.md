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

## Panel geser lebih ringan (v545)
- **Jalur ketukan:** shell root panel memuat fungsi `ultrapower` SEKALI (`ULIB=1`, lihat `Root.LIB_INIT`); ketukan `feat …` dan `refresh …`
  memanggil `ultrapower_main` di subshell, tidak lagi memulai `sh` baru yang mem-parse skrip 200+ KB tiap kali. Bila pemuatan gagal
  (skrip rusak/hilang) `type ultrapower_main` gagal dan panggilan otomatis jatuh ke jalur lama `sh ultrapower …`. `mode` dan `ramc` tetap
  proses sendiri. Shell root dipanaskan saat panel disiapkan, jadi ketukan pertama tidak menunggu `su`.
- **`pstatus`** tidak lagi dijalankan di tiap geser/buka: satu per satu, paling sering tiap 10 dtk, 0,7 dtk setelah animasi buka, dan
  berprioritas rendah (`renice`). `ramc` juga berprioritas rendah.
- **Halaman panel:** slider kecerahan/volume tidak lagi membangun ulang crosshair + palet warna di tiap gerakan jari; teks/atribut hanya
  ditulis bila berubah; pewaktu 1 dtk hanya jalan saat panel terlihat; `applyAcc`/crosshair/`pushXh` tidak mengulang kerja yang sama;
  nama aplikasi di-cache; pewaktu waktu-habis per perintah dibatalkan saat jawaban datang.
- Pengukuran (Playwright, data tiruan): slider 40 gerakan 1271 → 121 perubahan DOM; 12 data identik 504 → 10; panel tersembunyi 2,5 dtk
  12 → 0. Belum diukur di perangkat.

## Gagang geser custom, Rekam Layar & Warna Layar di overlay (v546)
- **Gagang geser bisa diatur** (Panel Geser Game di manager, dan halaman *Gagang Geser* di panel): sisi kiri/kanan (kartu dengan pratinjau tepi),
  *kepekaan geser* (chip Kurang peka / Seimbang / Lebih peka + slider) dan *panjang gagang* (Ringkas / Seimbang / Panjang + slider). Nilai 0–100,
  disimpan di prefs `swipepanel` (`edge_sens`, `edge_len`, plus `side`/`edge_y` lama). 50% = tampilan dan rasa persis versi sebelumnya:
  tab 80 dp, zona sentuh 26 dp, mulai geser 8 dp, ketuk 18 dp, lepas 110 dp atau 450 dp/dtk. Kepekaan menggeser semua angka itu bersamaan
  (zona 20–32 dp, mulai 11–5 dp, lepas 150–70 dp, kecepatan 650–250 dp/dtk); panjang tab 30–130 dp. Mengubah nilai memasang ulang gagang.
- **Halaman Rekam Layar** (ketuk tile Rekam Layar; saat sedang merekam, ketukan tile langsung menghentikan): tombol Mulai/Stop, frame rate
  30/60/90/120, bitrate 4–36 Mbps (chip + slider) dan resolusi 480p/720p/1080p. Disimpan di cfg modul (`REC_FPS/REC_MBPS/REC_RES`, dibaca
  `ultrapowerd` tiap rekaman mulai), sama dengan setelan rekam di manager (`rec scfg`; kini menerima 480p dan 4 Mbps).
- **Halaman Warna Layar**: preset Normal, Vivid, Hangat, Dingin, AMOLED, Sinema, Pucat, Hemat mata, Mono (ditandai *Kustom* bila tidak cocok),
  slider RGB, saturasi, kontras, kecerahan, suhu. Memakai perintah `color set` yang sudah ada (SurfaceFlinger 1022 saturasi + 1015 matriks warna),
  nilai tersimpan dan dipasang ulang saat boot. Bisa tertimpa Night Light/mode warna ROM.
- `pstatus` menambah baris `REC|res|fps|mbps` dan `COLOR|sat|r|g|b|con|bri|wrm` (satu kali baca config tanpa fork). Daftar perintah yang
  diizinkan panel bertambah `rec scfg …`, `color set …`, `color reset`; ketiganya lewat jalur cepat shell yang sudah termuat.
- Belum diuji di perangkat: rasa geser/ketuk dengan nilai non-bawaan, dan efek `color set` pada Android 17.

## Macro sentuhan, jendela mengambang bebas, tile baru (v547)
- **Tab Macro** (rail panel, di bawah Thermal): rekam gerakan sentuhanmu lalu putar ulang. Mulai rekam → panel menutup, mainkan gerakannya,
  hentikan lewat chip ■ di layar (bisa digeser, posisinya diingat) atau tombol Volume Bawah (matikan dengan cfg `MACRO_VOLSTOP=off`).
  Putar ulang: pilih Ulangi (1×/3×/10×/∞), Kecepatan (0.5×/1×/2×) dan Jeda antar ulangan (0.3/1/3 dtk), lalu ▶ pada rekaman. Maksimal 20 rekaman;
  hapus = ketuk 🗑 dua kali. Berhenti otomatis bila game ditinggalkan (~8 dtk) atau setelah 5 menit rekam.
- **Cara kerjanya**: `ultrapowerd macro rec|stop|play|list|del|state` (`rust/src/mac.rs`) membaca layar sentuh langsung dari `/dev/input/eventN`
  (dicari lewat `/proc/bus/input/devices`: punya ABS_MT_POSITION_X/Y; paksa dengan cfg `MACRO_DEV=eventN`) dan memutar ulang dengan menulis event
  yang sama ke node itu, seperti `sendevent`. Format berkas `CMC1` (12 byte/event, waktu relatif) di `/data/adb/ultrapower/macro/<nama>.mac`
  plus `<nama>.inf` (`durasi_ms|jumlah_event`). Status macro jadi kolom ke-18 baris `ST|…` (`0`, `r:<mulai>`, `p:<mulai>:<ke>:<dari>`) dan baris
  `MACROS|nama:durasi:event,…` di `pstatus`. Rekaman tidak memegang (grab) perangkat sentuh, jadi game tetap menerima sentuhan saat merekam.
  Putar ulang memakai koordinat mentah, jadi paling pas bila layar dalam arah yang sama (portrait/landscape) seperti saat merekam.
- **Tile Fitur**: tile Crosshair dan Thermal dihapus dari tab Fitur (tab-nya sudah ada di rail). Penggantinya: **Jaringan Stabil** (`netboost`),
  **Wi-Fi Cepat** (`wifilatency`), **Blok Pop-up** (`headsup`, fitur baru: mematikan banner notifikasi heads-up lewat
  `heads_up_notifications_enabled`, notifikasi tetap masuk ke bar) dan **Screenshot** (panel menutup, lalu `screencap` ke `Pictures/Screenshots`).
  Overlay FPS, Warna Layar dan Gagang Geser digabung di satu grup *Layar & overlay*.
- **Jendela mengambang bebas**: aplikasi dari rail "Apps" dibuka dengan `--windowingMode 5`. Dulu bar kontrol memaksa ukuran 62% layar berulang kali,
  sehingga jendela terasa kecil dan tidak bisa digeser bebas. Sekarang ukuran dari sistem dipakai apa adanya (hanya bila belum melayang diberi ukuran
  awal sekali), bar di atas jendela bisa diseret ke arah mana saja, pegangan ◢ di pojok kanan-bawah mengubah ukuran, dan tombol − + ⤢ ✕ tersedia.
  Setelan global `enable_freeform_support` / `force_resizable_activities` hanya diubah bila belum aktif; nilai awalnya dicatat dan dikembalikan
  ~20 dtk setelah keluar game.
- Daftar perintah yang diizinkan panel: `feat` kini juga menerima `headsup`, `netboost`, `wifilatency`.
- Belum diuji di perangkat: baca/tulis evdev dan deteksi layar sentuh pada kernel/SELinux perangkat ini, penghentian lewat Volume Bawah
  (volume ikut berubah; game yang memakai tombol itu bisa bentrok), perintah `am task resize` di XOS 17 (dicoba dua bentuk argumen), dan
  deteksi id task jendela lewat `dumpsys`. Kompilasi Java penuh baru terjadi di GitHub Actions.

## v548
- Daftar game: paket yang ditambah bisa "menempel" ke paket terakhir bila `games.txt` tidak berakhir newline (hasil sunting manual) sehingga game tidak muncul. Kini penambahan/penghapusan dikerjakan Rust (`ultrapowerd gamelist add|del`, `rust/src/gl.rs`: tulis atomik, buang duplikat, validasi nama) dengan cadangan skrip.
- Wordmark "Comatoze" di Game Space dan layar loading: font Boldonse putih, tanpa variasi huruf (font disematkan di `index.html`).
- Saklar mati tidak lagi hitam (manager dan panel). Notifikasi mode: ringkas hanya judul+teks; pilihan mode (teks saja, tanpa latar) muncul setelah diperbesar. Navigasi manager: lingkaran berwarna di balik tiap ikon, latar blur tetap.
- Migrasi skrip → Rust dilakukan bertahap; tahap pertama: daftar game.

## Revisi v561
- Aplikasi tahu modul terpasang tanpa root (properti `debug.comatoze.module`, dipasang `post-fs-data.sh`; perlu reboot setelah flash).
- Halaman pemeriksaan muncul lagi selama root/modul belum beres, dan cek ulang otomatis saat kembali dari KernelSU.
- Tombol "Berikutnya" tidak lagi terdorong keluar layar.
- Pesan "Backend tidak terbaca" kini menyebut sebabnya (root / modul / perintah gagal).

## Revisi v560
- Backend `ultrapower` kini Rust (`rust/src/up/`), skrip shell tinggal pintu masuk.
- Mulai game: aplikasi menjalankan `ultrapowerd up gameprep` lalu membuka game lewat `startActivity` (tanpa skrip shell dan `am start`).
- Navbar menguncup jadi bulatan di tengah saat scroll turun, melebar lagi saat scroll naik.
- `module.prop`: `versionCode=` diperbaiki; `ver` tidak lagi mencari `SCRIPT_VER=`.

## Revisi v559
- Tab Penyesuaian: kartu ber-ikon (Fitur Sistem, CPU & GPU, Tweak Ekstra, Thermal, Hemat Daya, Pembersih RAM, Spoof, ZRAM, I/O, DNS, Grafis UE, Eksperimental, Perawatan, Utilitas). Halaman "Fitur Sistem" hanya 8 saklar sistem.
- Pilihan gaya tampilan (Klasik/Blockcraft/GTA Pixel/Rack) dihapus beserta CSS-nya; Tema tinggal warna aksen, mode, banner.
- Comatoze Space digabung ke APK utama (`SpaceActivity` + alias `SpaceLauncher`, on/off lewat pengaturan tanpa root). Modul `space/`, `space.apk`, gate root native dihapus; Game Space tidak meminta root sendiri.

## Perbaikan v558
- "Halaman web tidak tersedia (ERR_HTTP_RESPONSE_CODE_FAILURE)" saat APK dibuka: UI dibaca dari modul lewat root, jadi gagal bila root belum diberikan / modul belum ada (sejak layar pemeriksaan dihapus). Salinan `index.html` sekarang ikut di dalam APK (`assets` menunjuk `module/webroot`) dan dipakai sebagai cadangan; bila modul terbaca, versi modul tetap diutamakan.

## Revisi v557
- Manager: Telemetri FPS hanya daftar aplikasi lalu hasil rekaman; pengaturan rekam (resolusi, bitrate, fps, saklar) ada di overlay Game Space.
- Penyesuaian dipadatkan; fitur lama pindah ke Fitur Sistem; menu Daya/kontrol suhu ganda dihapus. Pengaturan dipecah jadi sub-halaman (Ikon & peluncur, Layanan & log, Sistem & perangkat).
- Halaman Tema yang gagal tampil (`spvCard`) diperbaiki.
- Navigasi bawah bersembunyi saat scroll turun dan muncul lagi saat scroll naik; halaman diberi ruang bawah ekstra.
- Mulai game: satu perintah `gamelaunch` (Game Mode + tekstur + `am start`), pemanasan cache dijalankan sesudah game terbuka.
- Gagang swipe: toleransi status kosong diperpanjang (~30 dtk) dan ada penjaga 4 dtk yang memasang ulang jendela yang terlepas.
- Overlay > Macro: tiga sub-tab (Rekam ulang, Sentuhan berulang, Tombol mengambang). Tombol bulat R/P/T yang bisa digeser; T = sentuhan berulang (tahan atau ketuk, kecepatan dan lama sentuhan diatur, titik dipilih di kotak pratinjau). Backend: `ultrapowerd macro tapgen`.

## Perbaikan v556
- Layar pemeriksaan lama (gate) dihapus: manager langsung membuka onboarding. Root dicek di latar dan diulang saat aplikasi dibuka kembali.
- Onboarding salah membaca modul (`test -x` pada perintah `sh ...`); sekarang memeriksa berkas modul langsung.
- Ikon Comatoze Space di peluncur: perintah `pm`/`cmd package` dibaca hasilnya; pesan jelas bila Space belum terpasang atau gagal.

## Penyesuaian, Pengaturan, Sidepanel, Governor (v555)
Semua layar utama ditata ulang dengan komponen sendiri (blok `v9` di `module/webroot/index.html`):
- **Penyesuaian**: tile Sidepanel dan Telemetri FPS; Nonaktifkan Tweak, Mode Performa Ringan, Pengaturan FPSGO, Pramuat game, Jangan ganggu saat game, Pengaturan Governor, Preferensi, tile Refresh rate dan Renderer; pencarian dan tombol konfigurasi di header.
- **Sidepanel**: saklar, posisi tepi (kiri/kanan), panjang bilah, tile fitur (Rekam Layar, Skema warna; Makro Sentuh dan Pengubah Suara belum ada backend, tampil abu-abu).
- **Pengaturan Governor**: governor CPU/GPU dan penjadwal I/O per profil (`ultrapower govcfg get|set|cap`), batas frekuensi CPU 0-40%.
- **Renderer** global (`ultrapower renderer get|set|apply`, diterapkan saat boot) dan **Mode Performa Ringan** / **Nonaktifkan Tweak** global (`feat perflite|tweakpause`).
- **Personalisasi** (aksen, mode, kebulatan), **Skema warna** (hero + preset berwarna), **Pengaturan** (haptik, toast, ikon peluncur, mulai ulang layanan `svc_restart`, log verbose `feat vlog`, copot), sheet **Mulai ulang** dengan ikon.
Belum diuji di perangkat: hanya dicoba di browser dengan data tiruan.

## Daftar aplikasi & Pengaturan aplikasi (v554)
Dua layar ditata ulang: **Daftar aplikasi** dan **Pengaturan aplikasi** (per game).
- Daftar: header avatar + ikon cari & filter (tanpa chip), kartu rapat berujung membulat; chip `Aktif` (hijau) / `Nonaktif` (merah) / `Direkomendasikan`.
  `Direkomendasikan` kini juga tampil di game yang sudah aktif (perintah baru `ultrapower games rec` = game katalog yang terpasang).
  Filter (lembar bawah): status Semua/Aktif/Nonaktif/Direkomendasikan + Jenis (pengguna saja / termasuk app sistem).
- Pengaturan aplikasi: judul "Pengaturan aplikasi", tombol buka aplikasi & info (buka info Android, hentikan paksa), ikon besar, versi + chip `Pakai global`/`Pengaturan khusus`,
  kartu Layanan, catatan yang bisa ditutup, lalu bagian Performa / Pengaturan tambahan / Tampilan dan rendering / Pengaturan resolusi / Engine & Input / Otomatisasi / Tune kernel / Perangkat.
  Tiap baris berisi chip nilai (`Default`, `Aktif`, `Mati`, dll.) dan panah; ketuk membuka lembar bawah pilihan.
- Baru: **Mode Performa Ringan** (Default / Aktif = mode `plite`, atap clock ±80% / Mati = clock maksimal), tombol **Setel ulang ke Default** per aplikasi.
- Belum diuji di HP: semuanya hanya dicek lewat browser tiruan; tombol versi memakai `dumpsys package`, info/hentikan paksa memakai `am`.

## v553 — Onboarding pertama kali

- Splash lama dihapus; diganti 4 halaman pengenalan: Selamat datang → Pemeriksaan perangkat (root, modul, layanan, pilih tema & bahasa) → Pengaturan dasar → Siap.
- Pengaturan dasar benar-benar diterapkan saat "Mulai": ikon peluncur manager / Space (alias `Launcher`, bisa disembunyikan tanpa menutup app), notifikasi Toast (pil Menerapkan/Diterapkan), dan mode otomatis (Profil Otomatis Game).
- Pengaturan → "Peluncur & notifikasi" berisi sakelar yang sama + "Ulangi pengenalan".
- Tombol Launch Space tetap jalan walau ikon Space disembunyikan (dibuka lewat komponen eksplisit).
- Halaman "Animasi Loading" dan kodenya dihapus karena splash sudah tidak ada.
- Belum diuji di perangkat (terutama sembunyi/tampil ikon lewat `pm`, dan build APK dengan manifest baru).

## v552 — Layanan per app & Pengecualian RAM

- Saklar "Layanan Comatoze": 1x ketuk langsung berlaku; daftar game kini dibaca langsung dari berkasnya, dan data lama tidak ditimpa bila `status` terpotong.
- Layanan mati → semua menu app tampil abu-abu & terkunci; layanan hidup → menu terbuka.
- Otomatisasi pindah ke dalam halaman app (Profil & DND, Pengecualian RAM, Bawaan lanjutan).
- Halaman baru Pembersih RAM + Pengecualian RAM (daftar aplikasi yang tidak pernah ditutup; perintah `ramwl`).
- Belum diuji di perangkat.

## v551 — Revisi lanjutan

- Shared element transition: kartu/baris yang diketuk melebar jadi halaman tujuan lalu menyusut saat kembali (View Transitions; bila WebView tak mendukung, langsung ganti halaman).
- Halaman per-app: satu daftar bergrup (Performa, Render, Fitur, Engine, Tune kernel, Perangkat) dengan pil Aktif/Mati/Global yang membuka pilihan; saklar "Layanan Comatoze" di atas.
- Tab Penyesuaian: saklar fitur sistem langsung, daftar menu masuk, lalu tile halaman besar.
- Daftar game: tampil seketika saat ditambah, sinkron otomatis manager ↔ Game Space (tiap 6 dtk dan saat layar kembali), pesan error jelas bila gagal menulis berkas.
- Info perangkat dibaca langsung dari HP (tidak lagi kosong bila baris DEV dari status tak terbaca).
- Belum diuji di perangkat.

## v550 — Penyesuaian dari revisi manual

- Thermal digabung jadi satu halaman: Mati / Hanya saat game / Selalu mati.
- Game Space dipaksa tema gelap saat dibuka (teks sebelumnya tak terbaca di tema terang) dan dipulihkan saat ditutup.
- CPU & GPU: perintah `cpugpu` baca ulang, dukungan GPU `gpufreqv2` (slider OPP), teks diagnosis bila GPU tak terbaca, tombol "Baca ulang".
- Beranda dirapikan: kartu "Atur performa" dan "Pengaturan & tema" dihapus; Hemat Daya, Otomatisasi, Spoof Perangkat pindah ke tab Penyesuaian.
- Tab Aplikasi: semua app terpasang terbaca otomatis (opsi app sistem); ketuk app untuk saklar "Layanan Comatoze" dan fitur per app.
- Ikon menu terisi; navbar bawah kapsul melayang (tab aktif melebar, lainnya bulat) dan tidak lagi keluar layar.
- Belum diuji di perangkat: parsing OPP gpufreqv2, daftar app sistem, bentuk beberapa ikon.

## v549 — Beranda manager ditata ulang
- Tata letak Beranda: banner 20:9 dengan pil status + PID dan pil Launch Game Space; kartu "game berjalan" (muncul saat main); dua tile (Profil aktif, Akses root); kartu Info perangkat yang bisa dibuka (SELinux, fingerprint, ABI dibaca saat dibuka); dua kartu pintasan. Landscape: banner di kiri, tile & kartu di kanan.
- Perpustakaan game, hero game, dan Hemat Daya tetap ada, dipindah ke bawah kartu pintasan.
- Belum diuji di HP; hanya dicek lewat pratinjau browser dengan data tiruan.
- Tab Tweaks & Pengaturan: menu jadi grid tile 2 kolom (ikon, judul, deskripsi 2 baris), judul grup rata kiri berwarna aksen; jumlah baris ke bawah berkurang sekitar setengahnya. Tile ganjil terakhir melebar penuh.
