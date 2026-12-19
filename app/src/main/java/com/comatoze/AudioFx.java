package com.comatoze;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.media.audiofx.AudioEffect;
import android.media.audiofx.BassBoost;
import android.media.audiofx.Equalizer;
import android.media.audiofx.LoudnessEnhancer;
import android.media.audiofx.Virtualizer;

import java.util.HashMap;
import java.util.HashSet;
import java.util.Map;
import java.util.Set;
import java.util.regex.Matcher;
import java.util.regex.Pattern;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.ScheduledExecutorService;
import java.util.concurrent.TimeUnit;

/**
 * Audio Boost: efek audio global (Loudness / Bass / Virtualizer / Equalizer) yang dipasang ke setiap sesi audio
 * yang dibuka pemutar (broadcast OPEN_AUDIO_EFFECT_CONTROL_SESSION) dan ke sesi global 0.
 * Pengaturan dibaca dari /data/adb/ultrapower/audiofx.conf (ditulis modul: `ultrapower audio ...`).
 */
public final class AudioFx {
    private AudioFx() {}

    public static final String CONF = "/data/adb/ultrapower/audiofx.conf";
    public static final String ACTION = "com.comatoze.AUDIOFX";

    private static final ExecutorService EX = Executors.newSingleThreadExecutor();
    private static final Map<Integer, Fx> FX = new HashMap<Integer, Fx>();
    private static final Map<Integer, Integer> SCANNED = new HashMap<Integer, Integer>();   // sesi hasil pemindaian audio_flinger -> hitungan hilang
    private static final Pattern ROW = Pattern.compile("(?:^|\\s)(yes|no)\\s+(\\d+)\\s+(\\d+)\\b");
    private static Cfg cfg = new Cfg();
    private static BroadcastReceiver rx;
    private static ScheduledExecutorService sched;
    private static String lastStatus = "";
    private static String globalInfo = "belum dicoba";
    private static String sample = "";

    private static final class Cfg {
        boolean on = false;
        int gain = 0;       // mB (0..1500)
        int bass = 0;       // 0..1000
        int virt = 0;       // 0..1000
        int[] eq = new int[]{0, 0, 0, 0, 0};   // mB (-1200..1200), 5 titik rendah -> tinggi
    }

    private static final class Fx {
        LoudnessEnhancer le;
        BassBoost bb;
        Virtualizer vz;
        Equalizer eq;

        Fx(int session) {
            try { le = new LoudnessEnhancer(session); } catch (Throwable ignored) { le = null; }
            try { bb = new BassBoost(0, session); } catch (Throwable ignored) { bb = null; }
            try { vz = new Virtualizer(0, session); } catch (Throwable ignored) { vz = null; }
            try { eq = new Equalizer(0, session); } catch (Throwable ignored) { eq = null; }
        }

        boolean any() { return le != null || bb != null || vz != null || eq != null; }

        String desc() {
            return (le != null ? "L" : "-") + (bb != null ? "B" : "-") + (vz != null ? "V" : "-") + (eq != null ? "E" : "-");
        }

        void apply(Cfg c) {
            try {
                if (le != null) {
                    le.setTargetGain(c.on ? c.gain : 0);
                    le.setEnabled(c.on && c.gain > 0);
                }
            } catch (Throwable ignored) { }
            try {
                if (bb != null) {
                    if (bb.getStrengthSupported()) bb.setStrength((short) (c.on ? c.bass : 0));
                    bb.setEnabled(c.on && c.bass > 0);
                }
            } catch (Throwable ignored) { }
            try {
                if (vz != null) {
                    if (vz.getStrengthSupported()) vz.setStrength((short) (c.on ? c.virt : 0));
                    vz.setEnabled(c.on && c.virt > 0);
                }
            } catch (Throwable ignored) { }
            try {
                if (eq != null) {
                    int n = eq.getNumberOfBands();
                    short[] r = eq.getBandLevelRange();
                    boolean nz = false;
                    for (int i = 0; i < n; i++) {
                        float t = n > 1 ? (float) i / (n - 1) * (c.eq.length - 1) : 0f;
                        int lo = (int) t;
                        int hi = Math.min(lo + 1, c.eq.length - 1);
                        float f = t - lo;
                        int v = Math.round(c.eq[lo] * (1f - f) + c.eq[hi] * f);
                        if (!c.on) v = 0;
                        if (v < r[0]) v = r[0];
                        if (v > r[1]) v = r[1];
                        if (v != 0) nz = true;
                        eq.setBandLevel((short) i, (short) v);
                    }
                    eq.setEnabled(c.on && nz);
                }
            } catch (Throwable ignored) { }
        }

        void release() {
            try { if (le != null) le.release(); } catch (Throwable ignored) { }
            try { if (bb != null) bb.release(); } catch (Throwable ignored) { }
            try { if (vz != null) vz.release(); } catch (Throwable ignored) { }
            try { if (eq != null) eq.release(); } catch (Throwable ignored) { }
        }
    }

    private static int toInt(String s, int d, int lo, int hi) {
        try {
            int v = Integer.parseInt(s.trim());
            return v < lo ? lo : (v > hi ? hi : v);
        } catch (Exception e) {
            return d;
        }
    }

    private static Cfg readCfg() {
        Cfg c = new Cfg();
        try {
            Root.Res r = Root.exec("cat " + CONF, 8);
            if (r.code != 0) return c;
            for (String line : r.out().split("\n")) {
                int i = line.indexOf('=');
                if (i <= 0) continue;
                String k = line.substring(0, i).trim();
                String v = line.substring(i + 1).trim();
                if ("on".equals(k)) c.on = "1".equals(v) || "on".equals(v);
                else if ("gain".equals(k)) c.gain = toInt(v, 0, 0, 700);
                else if ("bass".equals(k)) c.bass = toInt(v, 0, 0, 700);
                else if ("virt".equals(k)) c.virt = toInt(v, 0, 0, 600);
                else if ("eq".equals(k)) {
                    String[] p = v.split(",");
                    for (int j = 0; j < c.eq.length && j < p.length; j++) c.eq[j] = toInt(p[j], 0, -1200, 1200);
                }
            }
        } catch (Throwable ignored) { }
        return c;
    }

    private static synchronized void applyAll() {
        cfg = readCfg();
        for (Fx f : FX.values()) f.apply(cfg);
        if (cfg.on) scan();
        else releaseScanned();
        writeStatus();
    }

    private static synchronized void releaseScanned() {
        for (Integer sid : new HashSet<Integer>(SCANNED.keySet())) close(sid);
        SCANNED.clear();
    }

    /** Cari sesi audio yang sedang aktif (audio_flinger) lalu pasang efek, supaya pemutar yang tidak melapor ke sistem tetap kena. */
    private static void scan() {
        Set<Integer> now = new HashSet<Integer>();
        try {
            Root.Res r = Root.exec("dumpsys media.audio_flinger 2>/dev/null", 10);
            if (r.code == 0) {
                for (String line : r.out().split("\n")) {
                    Matcher m = ROW.matcher(line);
                    if (m.find() && "yes".equals(m.group(1))) {
                        int sid = toInt(m.group(3), -1, 1, Integer.MAX_VALUE);
                        if (sid > 0) { now.add(sid); if (sample.length() == 0) sample = line.trim(); }
                    }
                }
            }
        } catch (Throwable ignored) { }
        synchronized (AudioFx.class) {
            for (Integer sid : now) {
                SCANNED.put(sid, 0);
                if (!FX.containsKey(sid)) open(sid);
            }
            for (Integer sid : new HashSet<Integer>(SCANNED.keySet())) {
                if (now.contains(sid)) continue;
                int miss = SCANNED.get(sid) + 1;
                if (miss >= 3) { SCANNED.remove(sid); close(sid); } else SCANNED.put(sid, miss);
            }
        }
    }

    private static synchronized void writeStatus() {
        StringBuilder sb = new StringBuilder();
        sb.append("aktif=").append(cfg.on ? "ya" : "tidak");
        sb.append(" global=").append(globalInfo);
        sb.append(" sesi=");
        int n = 0;
        for (Map.Entry<Integer, Fx> e : FX.entrySet()) {
            if (e.getKey() == 0) continue;
            if (n++ < 6) sb.append(e.getKey()).append(':').append(e.getValue().desc()).append(',');
        }
        if (n == 0) sb.append("0");
        else sb.append(" (").append(n).append(')');
        if (sample.length() > 0) sb.append(" contoh=").append(sample.replaceAll("[^A-Za-z0-9 _.:/-]", "_"));
        String st = sb.toString();
        if (st.equals(lastStatus)) return;
        lastStatus = st;
        try { Root.exec("echo '" + st.replace("'", "") + "' > /data/adb/ultrapower/audiofx.status", 6); } catch (Throwable ignored) { }
    }

    private static synchronized void open(int session) {
        Fx old = FX.remove(session);
        if (old != null) old.release();
        Fx f = new Fx(session);
        if (session == 0) globalInfo = f.any() ? "diterima(" + f.desc() + ")" : "ditolak";
        if (!f.any()) return;
        f.apply(cfg);
        FX.put(session, f);
    }

    private static synchronized void close(int session) {
        Fx f = FX.remove(session);
        if (f != null) f.release();
    }

    /** Panggil sekali dari StatusService.onCreate. */
    public static synchronized void start(Context ctx) {
        if (rx != null) return;
        rx = new BroadcastReceiver() {
            @Override public void onReceive(Context c, Intent i) {
                if (i == null || i.getAction() == null) return;
                final String a = i.getAction();
                final int sid = i.getIntExtra(AudioEffect.EXTRA_AUDIO_SESSION, -1);
                EX.execute(new Runnable() {
                    @Override public void run() {
                        try {
                            if (ACTION.equals(a)) applyAll();
                            else if (AudioEffect.ACTION_OPEN_AUDIO_EFFECT_CONTROL_SESSION.equals(a) && sid >= 0) open(sid);
                            else if (AudioEffect.ACTION_CLOSE_AUDIO_EFFECT_CONTROL_SESSION.equals(a) && sid >= 0) close(sid);
                        } catch (Throwable ignored) { }
                    }
                });
            }
        };
        IntentFilter f = new IntentFilter();
        f.addAction(ACTION);
        f.addAction(AudioEffect.ACTION_OPEN_AUDIO_EFFECT_CONTROL_SESSION);
        f.addAction(AudioEffect.ACTION_CLOSE_AUDIO_EFFECT_CONTROL_SESSION);
        try {
            if (android.os.Build.VERSION.SDK_INT >= 33) ctx.registerReceiver(rx, f, Context.RECEIVER_EXPORTED);
            else ctx.registerReceiver(rx, f);
        } catch (Throwable t) { rx = null; return; }
        EX.execute(new Runnable() {
            @Override public void run() {
                try {
                    synchronized (AudioFx.class) { if (!FX.containsKey(0)) open(0); }   // sesi global (mungkin ditolak ROM; tak masalah)
                    applyAll();
                } catch (Throwable ignored) { }
            }
        });
        if (sched == null) {
            sched = Executors.newSingleThreadScheduledExecutor();
            sched.scheduleWithFixedDelay(new Runnable() {
                @Override public void run() {
                    EX.execute(new Runnable() {
                        @Override public void run() {
                            try { synchronized (AudioFx.class) { if (!cfg.on) return; } scan(); synchronized (AudioFx.class) { writeStatus(); } } catch (Throwable ignored) { }
                        }
                    });
                }
            }, 5, 4, TimeUnit.SECONDS);
        }
    }

    public static synchronized void stop(Context ctx) {
        if (rx != null) { try { ctx.unregisterReceiver(rx); } catch (Throwable ignored) { } rx = null; }
        if (sched != null) { sched.shutdownNow(); sched = null; }
        for (Fx f : FX.values()) f.release();
        FX.clear();
        SCANNED.clear();
    }
}
