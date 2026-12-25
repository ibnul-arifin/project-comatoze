package com.comatoze;

import android.content.Context;

import java.io.File;
import java.io.FileInputStream;

/**
 * Telemetri lewat berkas. Daemon root `ultrapowerd api` menulis st/fs ke folder data aplikasi ini
 * (files/api); kita membacanya dengan File IO biasa, tanpa memulai proses `su` + sampler sendiri.
 * Semua pemanggilan aman dari thread mana pun dan tidak pernah melempar: gagal = null (pemanggil memakai jalur lama).
 */
public final class Api {
    private Api() {}

    /** Folder tujuan tulis daemon. Dibuat OLEH APLIKASI supaya pemilik & label SELinux-nya benar. */
    public static File dir(Context c) {
        File d = new File(c.getFilesDir(), "api");
        if (!d.exists()) {
            try { d.mkdirs(); } catch (Throwable ignored) { }
        }
        return d;
    }

    public static final class Snap {
        public String line = "";
        public String pkg = "";
        public long mtime;
    }

    /** Isi berkas `name` bila ditulis dalam maxAgeMs terakhir; null bila tidak ada, basi, atau tidak terbaca. */
    public static Snap read(Context c, String name, long maxAgeMs) {
        try {
            File f = new File(dir(c), name);
            long m = f.lastModified();
            if (m <= 0 || System.currentTimeMillis() - m > maxAgeMs) return null;
            byte[] b = new byte[512];
            int n;
            FileInputStream in = new FileInputStream(f);
            try { n = in.read(b); } finally { try { in.close(); } catch (Throwable ignored) { } }
            if (n <= 0) return null;
            String[] ls = new String(b, 0, n, "UTF-8").split("\n");
            Snap s = new Snap();
            s.line = ls[0].trim();
            if (ls.length > 1) s.pkg = ls[1].trim();
            s.mtime = m;
            return s.line.length() == 0 ? null : s;
        } catch (Throwable t) {
            return null;
        }
    }

    /** Beri tahu daemon bahwa ada yang butuh sampel cepat + FPS untuk paket `pkg` ("" = game terdeteksi). Berlaku 6 dtk; panggil lagi tiap putaran. */
    public static void want(Context c, String pkg) {
        try {
            String p = (pkg != null && pkg.matches("[A-Za-z0-9._]+")) ? pkg : "";
            java.io.FileOutputStream o = new java.io.FileOutputStream(new File(dir(c), "want"));
            try { o.write((p + "\n").getBytes("UTF-8")); } finally { try { o.close(); } catch (Throwable ignored) { } }
        } catch (Throwable ignored) { }
    }

    private static volatile long lastKick;

    /** Minta daemon dinyalakan (idempoten; paling sering 1x per 60 dtk). Memblokir sebentar: panggil dari thread latar. */
    public static void kick() {
        long now = System.currentTimeMillis();
        if (now - lastKick < 60000) return;
        lastKick = now;
        try { Root.exec(Root.RS + " api start", 8); } catch (Throwable ignored) { }
    }
}
