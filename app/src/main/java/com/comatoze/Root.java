package com.comatoze;

import java.io.BufferedReader;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.InputStreamReader;

/** Akses root sederhana lewat `su -c`. Semua panggilan blocking: jalankan dari thread latar. */
public final class Root {
    private Root() {}

    public static final String MOD = "/data/adb/modules/ultrapower";
    public static final String BIN = "sh " + MOD + "/system/bin/ultrapower";
    /** Biner Rust (sampler/status): dipanggil langsung tanpa memuat skrip shell. */
    public static final String RS = MOD + "/bin/ultrapowerd";

    public static final class Res {
        public int code = -1;
        public byte[] raw = new byte[0];
        public String err = "";
        public String out() { return new String(raw, java.nio.charset.StandardCharsets.UTF_8); }
    }

    /** Jalankan perintah root. stdin ditutup (supaya `cmd`/`settings` tidak menunggu input) dan ada batas waktu 25 dtk. */
    public static Res exec(String cmd) { return exec(cmd, 25); }

    public static Res exec(String cmd, int timeoutSec) {
        final Res r = new Res();
        try {
            final Process p = new ProcessBuilder("su", "-c", "exec </dev/null; " + cmd).start();
            p.getOutputStream().close();
            final StringBuilder eb = new StringBuilder();
            final ByteArrayOutputStream bo = new ByteArrayOutputStream();
            Thread te = new Thread(new Runnable() {
                @Override public void run() {
                    try (BufferedReader br = new BufferedReader(new InputStreamReader(p.getErrorStream()))) {
                        String l;
                        while ((l = br.readLine()) != null) eb.append(l).append('\n');
                    } catch (IOException ignored) { }
                }
            });
            Thread to = new Thread(new Runnable() {
                @Override public void run() {
                    try {
                        InputStream in = p.getInputStream();
                        byte[] buf = new byte[16384];
                        int n;
                        while ((n = in.read(buf)) > 0) { synchronized (bo) { bo.write(buf, 0, n); } }
                    } catch (IOException ignored) { }
                }
            });
            te.start();
            to.start();
            boolean done = p.waitFor(timeoutSec, java.util.concurrent.TimeUnit.SECONDS);
            if (!done) { p.destroyForcibly(); r.code = 124; r.err = "timeout"; }
            else r.code = p.exitValue();
            to.join(400);
            te.join(200);
            synchronized (bo) { r.raw = bo.toByteArray(); }
            if (done) r.err = eb.toString();
        } catch (Exception e) {
            r.code = -1;
            r.err = String.valueOf(e);
        }
        return r;
    }

    public static String sh(String cmd) { return exec(cmd).out(); }

    public static boolean available() {
        Res r = exec("id -u");
        return r.code == 0 && r.out().trim().equals("0");
    }

    /** Proses panjang (stream stdout baris demi baris). Pemanggil wajib destroy(). */
    public static Process stream(String cmd) throws IOException {
        Process p = new ProcessBuilder("su", "-c", cmd).redirectErrorStream(true).start();
        p.getOutputStream().close();
        return p;
    }

    /** Shell root yang dibiarkan hidup: perintah dikirim lewat stdin, jadi satu ketukan tombol tidak perlu memulai proses `su` baru (itu yang bikin lambat). */
    public static final class Shell {
        private Process p;
        private java.io.OutputStream os;

        private boolean alive() {
            if (p == null) return false;
            try { p.exitValue(); return false; } catch (IllegalThreadStateException e) { return true; }
        }

        private void start() throws IOException {
            p = new ProcessBuilder("su").redirectErrorStream(true).start();
            os = p.getOutputStream();
            final InputStream in = p.getInputStream();
            new Thread(new Runnable() {
                @Override public void run() {
                    try { byte[] b = new byte[1024]; while (in.read(b) >= 0) { } } catch (IOException ignored) { }
                }
            }).start();
        }

        /** Kirim satu perintah (dijalankan berurutan oleh shell). Mengembalikan false bila root tidak bisa dihubungi. */
        public synchronized boolean send(String cmd) {
            byte[] data = (cmd + "\n").getBytes(java.nio.charset.StandardCharsets.UTF_8);
            for (int i = 0; i < 2; i++) {
                try {
                    if (!alive()) start();
                    os.write(data);
                    os.flush();
                    return true;
                } catch (Throwable t) {
                    try { if (p != null) p.destroy(); } catch (Throwable ignored) { }
                    p = null;
                }
            }
            return false;
        }

        public synchronized void close() {
            try { if (p != null) p.destroy(); } catch (Throwable ignored) { }
            p = null;
        }
    }

    private static byte[] readAll(InputStream in) throws IOException {
        ByteArrayOutputStream bo = new ByteArrayOutputStream();
        byte[] buf = new byte[16384];
        int n;
        while ((n = in.read(buf)) > 0) bo.write(buf, 0, n);
        in.close();
        return bo.toByteArray();
    }
}
