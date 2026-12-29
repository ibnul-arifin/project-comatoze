package com.comatoze;

import android.app.AlarmManager;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.IntentFilter;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.LinearGradient;
import android.graphics.Paint;
import android.graphics.RectF;
import android.graphics.Shader;
import android.graphics.Typeface;
import android.graphics.drawable.Icon;
import android.os.BatteryManager;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.os.SystemClock;
import android.text.Spannable;
import android.text.SpannableString;
import android.text.style.ForegroundColorSpan;
import android.widget.RemoteViews;

import java.io.BufferedReader;
import java.io.InputStreamReader;

/**
 * Notifikasi status real-time: mode aktif (Performa / Seimbang / Eco, termasuk otomatis saat game), status thermal,
 * CPU/GPU/suhu/baterai. Data dari satu proses `su` yang mengalirkan baris "ST|..." dari `ultrapowerd statloop`.
 * Dijalankan sebagai foreground service supaya tidak dimatikan sistem.
 */
public class StatusService extends Service {
    private static final String CH = "status";
    private static final int ID = 7;
    private volatile boolean running = false;
    private volatile Process proc;
    private String lastKey = "";
    private volatile Notification lastNotif;
    private long lastChk;
    private final Root.Shell shell = new Root.Shell();
    private volatile String[] lastArr;
    private volatile String pendingMode;
    private volatile String pillMode, pillTh;   // menunggu status asli untuk pil "Applied"
    private volatile long pillUntil;

    private String modeLabel(String m) {
        boolean en = Lang.en(this);
        if ("perf".equals(m)) return en ? "Performance" : "Performa";
        if ("plite".equals(m)) return en ? "Performance Lite" : "Performa Lite";
        if ("eco".equals(m)) return "Eco";
        if ("balance".equals(m)) return en ? "Balanced" : "Seimbang";
        return en ? "Custom" : "Kustom";
    }
    private void pill(String verbIdEn[], String what, long ms) {
        Pill.show(this, Lang.t(this, verbIdEn[0], verbIdEn[1]) + " " + what + (ms < 5000 ? "" : "\u2026"), ms);
    }
    private volatile long pendingUntil;
    private static final String CH_REC = "rekam";
    private static final int ID_REC = 8;
    private final Handler ui = new Handler(Looper.getMainLooper());
    private boolean recShown = false;
    private boolean blinkOn = true;
    private long recStartMs;
    private String recName = "";
    private int recFps;
    private final Runnable blink = new Runnable() {
        @Override public void run() {
            if (!recShown) return;
            blinkOn = !blinkOn;
            postRec();
            ui.postDelayed(this, 1000);
        }
    };
    private volatile long lastUpd;
    /** Detak penjaga: bila aliran data macet >25 dtk, mulai ulang prosesnya; bila notifikasi hilang, pasang lagi. */
    private final Runnable hb = new Runnable() {
        @Override public void run() {
            if (!running) return;
            long n = System.currentTimeMillis();
            try {
                if (lastUpd > 0 && n - lastUpd > 25000) { if (proc != null) proc.destroy(); lastUpd = n; }
                Notification ln = lastNotif;
                if (ln != null) {
                    boolean there = false;
                    for (android.service.notification.StatusBarNotification sbn :
                            ((NotificationManager) getSystemService(Context.NOTIFICATION_SERVICE)).getActiveNotifications())
                        if (sbn.getId() == ID) { there = true; break; }
                    if (!there) startForeground(ID, ln);
                }
            } catch (Throwable ignored) { }
            ui.postDelayed(this, 20000);
        }
    };
    private volatile int pendingRec = -1;   // -1 tidak ada, 0/1 = status rekam yang diminta

    @Override public IBinder onBind(Intent i) { return null; }

    private final BroadcastReceiver batRx = new BroadcastReceiver() {
        @Override public void onReceive(Context c, Intent i) {
            String[] cur = lastArr;
            if (cur != null && running) render(cur.clone());   // persen baterai resmi berubah -> notifikasi ikut berubah
        }
    };

    /** Persen baterai RESMI Android (sama dengan bilah status); -1 bila tidak terbaca. */
    private int sysBat() {
        try {
            Intent b = registerReceiver(null, new IntentFilter(Intent.ACTION_BATTERY_CHANGED));
            if (b == null) return -1;
            int l = b.getIntExtra(BatteryManager.EXTRA_LEVEL, -1), s = b.getIntExtra(BatteryManager.EXTRA_SCALE, 100);
            if (l < 0 || s <= 0) return -1;
            return Math.round(l * 100f / s);
        } catch (Throwable t) { return -1; }
    }

    /** Alarm penjaga: bila layanan dimatikan sistem/OEM, alarm ini menghidupkannya lagi dan memasang ulang notifikasi. */
    private void arm(long ms) {
        try {
            AlarmManager am = (AlarmManager) getSystemService(Context.ALARM_SERVICE);
            PendingIntent pi = PendingIntent.getForegroundService(this, 21,
                    new Intent(this, StatusService.class).setAction("PING"),
                    PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
            am.setAndAllowWhileIdle(AlarmManager.ELAPSED_REALTIME_WAKEUP, SystemClock.elapsedRealtime() + ms, pi);
        } catch (Throwable ignored) { }
    }

    @Override public void onCreate() {
        super.onCreate();
        try { registerReceiver(batRx, new IntentFilter(Intent.ACTION_BATTERY_CHANGED)); } catch (Throwable ignored) { }
        try { AudioFx.start(this); } catch (Throwable ignored) { }
    }

    @Override public void onTaskRemoved(Intent rootIntent) { arm(3000); super.onTaskRemoved(rootIntent); }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        String act = intent != null ? intent.getAction() : null;
        boolean isAct = "MODE".equals(act) || "REC".equals(act) || "REPOST".equals(act) || "PING".equals(act);
        arm(120000);
        if (!(isAct && running)) {   // ketukan tombol saat layanan sudah jalan: JANGAN pasang ulang notifikasi "Menghubungkan" (itu penyebab patah-patah)
            NotificationManager nm = (NotificationManager) getSystemService(Context.NOTIFICATION_SERVICE);
            NotificationChannel c = new NotificationChannel(CH, Lang.t(this, "Status Comatoze", "Comatoze status"), NotificationManager.IMPORTANCE_LOW);
            c.setShowBadge(false);
            c.setSound(null, null);
            c.enableVibration(false);
            nm.createNotificationChannel(c);
            NotificationChannel cr = new NotificationChannel(CH_REC, Lang.t(this, "Perekaman FPS", "FPS recording"), NotificationManager.IMPORTANCE_LOW);
            cr.setShowBadge(false);
            cr.setSound(null, null);
            cr.enableVibration(false);
            nm.createNotificationChannel(cr);
            try {
                // Bila layanan sudah jalan (aplikasi dibuka lagi), pakai notifikasi terakhir yang lengkap dengan tombol modenya,
                // BUKAN "Menghubungkan" polos tanpa tombol (itu penyebab tombol ubah mode tiba-tiba hilang).
                Notification n0 = (running && lastNotif != null) ? lastNotif : base("Comatoze", Lang.t(this, "Menghubungkan ke modul…", "Connecting to module…")).build();
                startForeground(ID, n0);
            } catch (Throwable t) { arm(15000); stopSelf(); return START_NOT_STICKY; }   // gagal naik ke foreground: coba lagi lewat alarm, jangan mati selamanya
        }

        if ("REPOST".equals(act) || "PING".equals(act)) {   // notifikasi disapu pengguna / dihapus sistem: pasang lagi
            lastKey = "";
            String[] cur = lastArr;
            if (cur != null) render(cur.clone());
            if (running) return START_STICKY;
        }
        if ("MODE".equals(act)) {
            final String m = intent.getStringExtra("m");
            if ("thon".equals(m) || "thoff".equals(m)) {
                String tn = "Thermal " + ("thoff".equals(m) ? (Lang.en(this) ? "Off" : "Mati") : "Normal");
                pillTh = "thoff".equals(m) ? "1" : "0"; pillMode = null; pillUntil = System.currentTimeMillis() + 5000;
                pill(new String[]{"Menerapkan", "Applying"}, tn, 8000);
                shell.send(Root.BIN + " thermal " + ("thon".equals(m) ? "on" : "off") + " </dev/null >/dev/null 2>&1");
                return START_STICKY;
            }
            if (m != null && m.matches("perf|plite|balance|eco")) {
                pillMode = m; pillTh = null; pillUntil = System.currentTimeMillis() + 12000;   // skrip mode di bawah beban game bisa beberapa dtk; "Gagal" hanya bila sampai 12 dtk tak terkonfirmasi
                pill(new String[]{"Menerapkan", "Applying"}, "Mode " + modeLabel(m), 12000);
                pendingMode = m;                                 // tampilkan mode baru SEKETIKA, tanpa menunggu skrip selesai
                pendingUntil = System.currentTimeMillis() + 9000;
                String[] cur = lastArr;
                if (cur != null) { String[] c2 = cur.clone(); c2[1] = m; render(c2); }
                if (!shell.send(Root.BIN + " mode " + m + " </dev/null >/dev/null 2>&1")) {
                    // shell root tidak terjangkau: jangan pura-pura sudah menerapkan; kembalikan tampilan dan beri tahu
                    pendingMode = null; pillMode = null;
                    pill(new String[]{"Gagal", "Failed"}, "Mode " + modeLabel(m), 2500);
                    String[] c3 = lastArr;
                    if (c3 != null) render(c3.clone());
                }
            }
        } else if ("REC".equals(act)) {   // Berhenti: akhiri sesi rekam ini saja (disimpan); rekaman berikutnya mulai lagi saat game dibuka
            pendingRec = 1;
            pendingUntil = System.currentTimeMillis() + 3000;
            String[] cur = lastArr;
            if (cur != null) { String[] c2 = cur.clone(); if (c2.length > 10) c2[10] = "1"; render(c2); }
            shell.send(Root.BIN + " rec stop </dev/null >/dev/null 2>&1");
        }
        if (!running) {
            running = true;
            ui.removeCallbacks(hb);
            ui.postDelayed(hb, 20000);
            new Thread(new Runnable() { @Override public void run() { loop(); } }).start();
        }
        return START_STICKY;
    }

    private volatile long apiSeen;
    private volatile String apiLine = "";

    private void loop() {
        while (running) {
            // Jalur berkas: daemon `api` (root) menulis st ke folder data aplikasi ini; dibaca tanpa proses su.
            Api.Snap sn = Api.read(this, "st", 6000);
            if (sn == null) {
                Api.kick();   // minta daemon dinyalakan (paling sering 1x/60 dtk), beri waktu sebentar
                try { Thread.sleep(2500); } catch (InterruptedException e) { return; }
                sn = Api.read(this, "st", 6000);
            }
            if (sn != null) {
                // mtime di Android bisa beresolusi 1 dtk, jadi isi baris yang berubah juga dihitung sebagai data baru
                if (sn.mtime != apiSeen || !sn.line.equals(apiLine)) {
                    apiSeen = sn.mtime;
                    apiLine = sn.line;
                    // update() TIDAK boleh melempar keluar dari thread ini: exception tak tertangkap = proses app mati = overlay & notifikasi hilang
                    if (sn.line.startsWith("ST|")) { try { update(sn.line.split("\\|", -1)); } catch (Throwable ignored) { } }
                }
                try { Thread.sleep(500); } catch (InterruptedException e) { return; }
                continue;
            }
            // Cadangan: jalur lama (statloop lewat su). Dilepas begitu berkas API hidup lagi.
            boolean viaApi = false;
            try {
                proc = Root.stream("exec </dev/null; " + Root.RS + " statloop");
                BufferedReader br = new BufferedReader(new InputStreamReader(proc.getInputStream()));
                String l;
                while (running && (l = br.readLine()) != null) {
                    if (l.startsWith("ST|")) update(l.split("\\|", -1));
                    if (Api.read(this, "st", 3000) != null) { viaApi = true; break; }
                }
            } catch (Throwable ignored) { }
            try { if (proc != null) proc.destroy(); } catch (Throwable ignored) { }
            if (viaApi) continue;
            try { Thread.sleep(4000); } catch (InterruptedException e) { return; }
        }
    }

    private static int num(String[] a, int i) {
        try { return Integer.parseInt(a[i].trim()); } catch (Exception e) { return 0; }
    }

    private String appName(String pkg) {
        if (pkg == null || pkg.isEmpty()) return "";
        try {
            PackageManager pm = getPackageManager();
            return String.valueOf(pm.getApplicationLabel(pm.getApplicationInfo(pkg, 0)));
        } catch (Exception e) { return pkg; }
    }

    private static String bar(int v, int max, int n) {
        int f = Math.max(0, Math.min(n, Math.round(n * (float) v / max)));
        StringBuilder sb = new StringBuilder();
        for (int i = 0; i < n; i++) sb.append(i < f ? '▰' : '▱');
        return sb.toString();
    }

    private void update(String[] a) {
        if (a.length < 10) return;
        lastArr = a.clone();
        lastUpd = System.currentTimeMillis();
        long now = System.currentTimeMillis();
        if (pillMode != null) {
            if (a[1].equals(pillMode)) { pill(new String[]{"Diterapkan", "Applied"}, "Mode " + modeLabel(pillMode), 1800); pillMode = null; }
            else if (now > pillUntil) { pill(new String[]{"Gagal", "Failed"}, "Mode " + modeLabel(pillMode), 2200); pillMode = null; }
        }
        if (pillTh != null && a.length > 3) {
            if (a[3].equals(pillTh)) { pill(new String[]{"Diterapkan", "Applied"}, "Thermal " + ("1".equals(pillTh) ? (Lang.en(this) ? "Off" : "Mati") : "Normal"), 1800); pillTh = null; }
            else if (now > pillUntil) { pill(new String[]{"Gagal", "Failed"}, "Thermal", 2200); pillTh = null; }
        }
        if (pendingMode != null) {
            if (a[1].equals(pendingMode) || now > pendingUntil) pendingMode = null;
            else a[1] = pendingMode;
        }
        if (pendingRec >= 0 && a.length > 10) {
            int real = num(a, 10);
            if (real == pendingRec || now > pendingUntil) pendingRec = -1;
            else a[10] = String.valueOf(pendingRec);
        }
        try {
            StringBuilder sb = new StringBuilder();
            for (int i = 0; i < a.length; i++) { if (i > 0) sb.append('|'); sb.append(a[i]); }
            SwipePanel.get(this).onStatus("1".equals(a[2]) && !(a.length > 16 && "0".equals(a[16])), a[4], sb.toString());
        } catch (Throwable ignored) { }
        render(a);
    }

    private void render(String[] a) {
        if (a.length < 10) return;
        String mode = a[1];
        try {
            if (mode != null && mode.matches("perf|plite|balance|eco")) {
                android.content.SharedPreferences tp = getSharedPreferences("tile", MODE_PRIVATE);
                if (!mode.equals(tp.getString("mode", ""))) { tp.edit().putString("mode", mode).apply(); ModeWidget.refresh(this); }
            }
        } catch (Throwable ignored) { }
        boolean game = "1".equals(a[2]);
        boolean thermalOff = "1".equals(a[3]);
        String pkg = a[4];
        int cpu = num(a, 5), gpu = num(a, 6), temp = num(a, 7), bat = num(a, 8);
        boolean chg = "1".equals(a[9]);
        { int sb = sysBat(); if (sb >= 0) bat = sb; }
        int rs = a.length > 10 ? num(a, 10) : 1;   // 0 = perekam FPS dimatikan, 1 = siaga, 2 = sedang merekam
        int fps = a.length > 11 ? num(a, 11) : 0;
        long recStart = 0;
        try { recStart = a.length > 12 ? Long.parseLong(a[12].trim()) * 1000L : 0; } catch (Exception e) { recStart = 0; }
        updateRec(rs == 2, recStart, pkg, fps);

        String name;
        name = modeLabel(mode);
        boolean auto = game && ("perf".equals(mode) || "plite".equals(mode));

        boolean limited = a.length > 13 && "1".equals(a[13]);   // penjaga suhu sedang membatasi Performa
        final boolean en = Lang.en(this);
        String title = "Mode " + name + (limited ? (en ? " (thermal limited)" : " (dibatasi suhu)") : auto ? (en ? " (auto)" : " (otomatis)") : "");
        String text = chg
                ? "\u26A1 " + (en ? "Charging " : "Mengisi ") + bat + "%  \u00B7  " + temp + "\u00B0C  \u00B7  Thermal " + (thermalOff ? (en ? "off" : "mati") : "normal")
                : "Thermal " + (thermalOff ? (en ? "off" : "dimatikan") : "normal") + "  \u00B7  " + temp + "\u00B0C  \u00B7  " + (en ? "Battery " : "Baterai ") + bat + "%";

        String key = title + "|" + text + "|" + rs;
        long nowMs = System.currentTimeMillis();
        if (key.equals(lastKey)) {
            // isi sama: tetap pastikan notifikasinya MASIH ADA (tiap ~6 dtk); bila hilang, pasang lagi
            if (nowMs - lastChk < 6000) return;
            lastChk = nowMs;
            try {
                boolean there = false;
                for (android.service.notification.StatusBarNotification sbn :
                        ((NotificationManager) getSystemService(Context.NOTIFICATION_SERVICE)).getActiveNotifications())
                    if (sbn.getId() == ID) { there = true; break; }
                if (there) return;
            } catch (Throwable ignored) { return; }
        }
        lastKey = key;
        lastChk = nowMs;

        Notification.Builder b = base(title, text);
        if (chg) b.setProgress(100, Math.max(0, Math.min(100, bat)), false);   // bilah progres solid saat mengisi
        try {
            android.widget.RemoteViews rv = new android.widget.RemoteViews(getPackageName(), R.layout.notif_mode);
            rv.setTextViewText(R.id.nm_title, title);
            rv.setTextViewText(R.id.nm_perf, modeLabel("perf"));
            rv.setTextViewText(R.id.nm_balance, modeLabel("balance"));
            rv.setTextViewText(R.id.nm_eco, modeLabel("eco"));
            rv.setTextViewText(R.id.nm_text, text);
            int[] ids = {R.id.nm_perf, R.id.nm_balance, R.id.nm_eco};
            String[] ms = {"perf", "balance", "eco"};
            String[] lb = {modeLabel("perf"), modeLabel("balance"), modeLabel("eco")};
            for (int i = 0; i < 3; i++) {
                boolean on = ms[i].equals(mode) || ("plite".equals(mode) && i == 0);
                rv.setTextViewText(ids[i], on ? "\u25CF " + lb[i] : lb[i]);   // teks saja; yang aktif diberi titik + warna aksen
                if (on) rv.setTextColor(ids[i], 0xFF5B6CF0);
                rv.setOnClickPendingIntent(ids[i], modePi(ms[i], 1 + i));
            }
            rv.setTextViewText(R.id.nm_th, thermalOff ? "\u25CF Thermal On" : "Thermal Off");
            if (thermalOff) rv.setTextColor(R.id.nm_th, 0xFF5B6CF0);
            rv.setOnClickPendingIntent(R.id.nm_th, modePi(thermalOff ? "thon" : "thoff", 4));
            // ringkas: hanya judul + teks; pilihan mode baru muncul setelah notifikasi diperbesar
            android.widget.RemoteViews sm = new android.widget.RemoteViews(getPackageName(), R.layout.notif_mode_small);
            sm.setTextViewText(R.id.nm_title, title);
            sm.setTextViewText(R.id.nm_text, text);
            b.setStyle(new Notification.DecoratedCustomViewStyle());
            b.setCustomContentView(sm);
            b.setCustomBigContentView(rv);
        } catch (Throwable ignored) { }
        try {
            Notification nn = b.build();
            lastNotif = nn;
            ((NotificationManager) getSystemService(Context.NOTIFICATION_SERVICE)).notify(ID, nn);
        } catch (Throwable ignored) { }
    }

    /** Notifikasi terpisah ala perekam layar: hanya ada saat FPS sedang direkam; ada penghitung waktu, titik merah berkedip, dan tombol Berhenti. */
    private void updateRec(boolean on, long startMs, String pkg, int fps) {
        NotificationManager nm = (NotificationManager) getSystemService(Context.NOTIFICATION_SERVICE);
        if (!on) {
            if (recShown) { recShown = false; ui.removeCallbacks(blink); try { nm.cancel(ID_REC); } catch (Throwable ignored) { } }
            return;
        }
        recStartMs = startMs > 0 ? startMs : (recStartMs > 0 ? recStartMs : System.currentTimeMillis());
        recName = appName(pkg);
        recFps = fps;
        if (!recShown) {
            recShown = true;
            blinkOn = true;
            ui.removeCallbacks(blink);
            ui.postDelayed(blink, 1000);
        }
        postRec();
    }

    private void postRec() {
        try {
            SpannableString title = new SpannableString("\u25CF  " + Lang.t(this, "Merekam FPS", "Recording FPS"));
            title.setSpan(new ForegroundColorSpan(blinkOn ? Color.rgb(255, 59, 48) : Color.TRANSPARENT), 0, 1, Spannable.SPAN_EXCLUSIVE_EXCLUSIVE);
            Intent open = new Intent(this, MainActivity.class).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_SINGLE_TOP);
            PendingIntent pi = PendingIntent.getActivity(this, 0, open, PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
            Intent si = new Intent(this, StatusService.class).setAction("REC").putExtra("r", "off");
            PendingIntent sp = PendingIntent.getService(this, 4, si, PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
            Notification.Builder b = new Notification.Builder(this, CH_REC)
                    .setSmallIcon(R.drawable.ic_notif)
                    .setContentTitle(title)
                    .setContentText(recName + (recFps > 0 ? "  \u00B7  " + recFps + " FPS" : ""))
                    .setOngoing(true)
                    .setOnlyAlertOnce(true)
                    .setShowWhen(true)
                    .setWhen(recStartMs)
                    .setUsesChronometer(true)
                    .setColor(Color.rgb(255, 59, 48))
                    .setCategory(Notification.CATEGORY_SERVICE)
                    .setVisibility(Notification.VISIBILITY_PUBLIC)
                    .setContentIntent(pi)
                    .addAction(new Notification.Action.Builder(Icon.createWithResource(this, R.drawable.ic_notif), Lang.t(this, "Berhenti", "Stop"), sp).build());
            ((NotificationManager) getSystemService(Context.NOTIFICATION_SERVICE)).notify(ID_REC, b.build());
        } catch (Throwable ignored) { }
    }

    private PendingIntent modePi(String m, int code) {
        Intent i = new Intent(this, StatusService.class).setAction("MODE").putExtra("m", m);
        return PendingIntent.getService(this, code, i, PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
    }

    private Notification.Builder base(String title, String text) {
        Intent open = new Intent(this, MainActivity.class).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_SINGLE_TOP);
        PendingIntent pi = PendingIntent.getActivity(this, 0, open, PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
        Notification.Builder b = new Notification.Builder(this, CH)
                .setSmallIcon(R.drawable.ic_notif)
                .setContentTitle(title)
                .setContentText(text)
                .setOngoing(true)
                .setOnlyAlertOnce(true)
                .setShowWhen(false)
                .setCategory(Notification.CATEGORY_SERVICE)
                .setVisibility(Notification.VISIBILITY_PUBLIC)
                .setContentIntent(pi)
                .setDeleteIntent(PendingIntent.getService(this, 9, new Intent(this, StatusService.class).setAction("REPOST"),
                        PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE));
        return b;
    }

    @Override
    public void onDestroy() {
        running = false;
        shell.close();
        ui.removeCallbacks(blink);
        ui.removeCallbacks(hb);
        try { ((NotificationManager) getSystemService(Context.NOTIFICATION_SERVICE)).cancel(ID_REC); } catch (Throwable ignored) { }
        try { if (proc != null) proc.destroy(); } catch (Throwable ignored) { }
        try { unregisterReceiver(batRx); } catch (Throwable ignored) { }
        try { AudioFx.stop(this); } catch (Throwable ignored) { }
        try { SwipePanel.get(this).shutdown(); } catch (Throwable ignored) { }
        arm(5000);
        super.onDestroy();
    }
}
