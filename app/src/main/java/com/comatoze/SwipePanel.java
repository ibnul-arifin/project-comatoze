package com.comatoze;

import android.annotation.SuppressLint;
import android.content.Context;
import android.graphics.Canvas;
import android.graphics.drawable.GradientDrawable;
import android.widget.LinearLayout;
import android.widget.TextView;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.PixelFormat;
import android.content.SharedPreferences;
import android.graphics.Typeface;
import android.graphics.Rect;
import android.graphics.RectF;
import android.media.AudioManager;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;
import android.provider.Settings;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.WindowManager;
import android.webkit.JavascriptInterface;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;

import org.json.JSONObject;

import java.util.Collections;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.regex.Pattern;

/**
 * Panel geser dalam game (Smart Panel Comatoze) + overlay crosshair.
 * Selama game terdaftar ada di depan, gagang tipis muncul di tepi layar (kiri/kanan). Geser ke dalam (atau ketuk)
 * -> panel (assets/swipepanel.html) muncul. Crosshair digambar di jendela terpisah yang tidak menerima sentuhan.
 * Perintah panel lewat skrip modul (Root.BIN) dan dibatasi daftar perintah yang diizinkan.
 */
public final class SwipePanel {
    private static final String PREF = "swipepanel";
    private static SwipePanel inst;

    public static synchronized SwipePanel get(Context c) {
        if (inst == null) inst = new SwipePanel(c.getApplicationContext());
        return inst;
    }

    public static boolean enabled(Context c) { return c.getSharedPreferences(PREF, 0).getBoolean("on", false); }
    public static void setEnabled(Context c, boolean on) {
        c.getSharedPreferences(PREF, 0).edit().putBoolean("on", on).apply();
        get(c).refresh();
    }
    /** 0 = kiri, 1 = kanan. */
    public static int side(Context c) { return c.getSharedPreferences(PREF, 0).getInt("side", 0); }
    public static void setSide(Context c, int s) {
        c.getSharedPreferences(PREF, 0).edit().putInt("side", s == 1 ? 1 : 0).apply();
        get(c).refresh();
    }
    public static boolean canDraw(Context c) { return Build.VERSION.SDK_INT < 23 || Settings.canDrawOverlays(c); }

    private static final String[] ACCS = {"lavender", "mawar", "ungu", "biru", "jingga", "hijau"};
    private static String okAcc(String a) {
        if (a != null) for (String s : ACCS) if (s.equals(a)) return a;
        return null;
    }
    /** Pilihan pengguna: "auto" (ikut manager) atau salah satu warna manager. */
    public static String accChoice(Context c) {
        String a = okAcc(c.getSharedPreferences(PREF, 0).getString("acc", "auto"));
        return a == null ? "auto" : a;
    }
    public static void setAccChoice(Context c, String a) {
        String v = okAcc(a);
        c.getSharedPreferences(PREF, 0).edit().putString("acc", v == null ? "auto" : v).apply();
    }
    /** Warna aksen manager saat ini (didorong dari UI manager). */
    public static void setMgrAcc(Context c, String a) {
        String v = okAcc(a);
        if (v != null) c.getSharedPreferences(PREF, 0).edit().putString("macc", v).apply();
    }
    public static String accResolved(Context c) {
        String ch = accChoice(c);
        if (!"auto".equals(ch)) return ch;
        String m = okAcc(c.getSharedPreferences(PREF, 0).getString("macc", "lavender"));
        return m == null ? "lavender" : m;
    }

    private final Context ctx;
    private final Handler ui = new Handler(Looper.getMainLooper());
    private final ExecutorService cmdPool = Executors.newFixedThreadPool(2);
    private WindowManager wm;
    private volatile boolean inGame;
    private int outMiss;
    private String chipSig = "";
    private volatile String pkg = "";
    private volatile String lastSt = "";
    private EdgeView edge;
    private CrossView cross;
    private WebView panel;
    private int edgeSide = -1;

    private SwipePanel(Context c) { ctx = c; }

    private WindowManager wm() {
        if (wm == null) wm = (WindowManager) ctx.getSystemService(Context.WINDOW_SERVICE);
        return wm;
    }

    private int dp(int v) { return Math.round(v * ctx.getResources().getDisplayMetrics().density); }

    private static int overlayType() {
        return Build.VERSION.SDK_INT >= 26 ? WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY
                : WindowManager.LayoutParams.TYPE_PHONE;
    }

    // ---------------------------------------------------------------- status dari StatusService
    /** line = baris "ST|..." lengkap; dipakai juga untuk mengisi meter panel tanpa membuka proses root baru. */
    public void onStatus(boolean game, String p, String line) {
        final boolean g = game;
        final String pk = p == null ? "" : p;
        lastSt = line == null ? "" : line;
        ui.post(new Runnable() {
            @Override public void run() {
                // penanda game bisa berkedip sesaat: baru dianggap keluar game setelah 5 status berturut-turut kosong (~10 dtk)
                // try/catch: exception di runnable thread utama = proses mati = gagang, chip & notifikasi ikut hilang
                try {
                    if (g) { outMiss = 0; inGame = true; } else if (++outMiss >= 5) inGame = false;
                    FpsChip ch0 = chip; if (ch0 != null) ch0.setSt(lastSt);
                    if (g && pk.length() > 0) pkg = pk;
                    update();
                    WebView w = panel;
                    if (w != null && lastSt.length() > 0) w.evaluateJavascript("window.SP_ST&&window.SP_ST(" + JSONObject.quote(lastSt) + ")", null);
                } catch (Throwable ignored) { }
            }
        });
    }

    /** Bahasa berubah: bangun ulang WebView panel supaya teks dimuat dari awal dalam bahasa baru. */
    public static void langChanged(Context c) {
        final SwipePanel sp = get(c);
        sp.ui.post(new Runnable() { @Override public void run() { try { sp.destroyWarm(); sp.update(); } catch (Throwable ignored) { } } });
    }
    public void refresh() { ui.post(new Runnable() { @Override public void run() { update(); } }); }

    public void shutdown() {
        ui.post(new Runnable() { @Override public void run() { closePanel(); hideEdge(); hideCross(); hideChip(); destroyWarm(); stopFast(); sh.close(); shMode.close(); } });
    }

    private boolean want() { return enabled(ctx) && canDraw(ctx) && inGame; }

    private void update() {
        if (want()) {
            int s = side(ctx);
            if (edge != null && edgeSide != s) hideEdge();
            fitEdge();
            if (edge == null && panel == null) showEdge();
            preload();
            updateCross();
            updateChip();
            syncFast();
        } else {
            closePanel();
            hideFwBar();
            hideEdge();
            hideCross();
            hideChip();
            destroyWarm();
            stopFast();
        }
    }

    // ---------------------------------------------------------------- gagang tepi
    /** Gagang tepi: tab tebal yang menjorok keluar dari sisi layar; dua sudut luar melengkung tajam, bagian tengah lurus. */
    private final class EdgeView extends View {
        private final Paint p = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final android.graphics.Path path = new android.graphics.Path();
        private final boolean right;
        boolean lifted, moving, seen;   // seen: sudah pernah terpasang (addView bersifat asinkron, jadi "belum terpasang" sesaat setelah addView itu normal)
        EdgeView(Context c, boolean right) { super(c); this.right = right; setLayerType(LAYER_TYPE_SOFTWARE, null); }
        @Override protected void onAttachedToWindow() { super.onAttachedToWindow(); seen = true; }
        @Override protected void onDraw(Canvas c) {
            int w = getWidth(), h = getHeight();
            float th = dp(11), len = Math.min(h - dp(4), dp(80)), rad = dp(9);
            float y0 = (h - len) / 2f, y1 = y0 + len;
            float xe = right ? w : 0, xo = right ? w - th : th;          // xe = tepi layar, xo = sisi luar tab
            float dir = right ? -1 : 1;
            path.reset();
            path.moveTo(xe, y0);
            path.lineTo(xo - dir * rad, y0);
            path.quadTo(xo, y0, xo, y0 + rad);                           // sudut melengkung 1
            path.lineTo(xo, y1 - rad);                                   // sisi lurus
            path.quadTo(xo, y1, xo - dir * rad, y1);                     // sudut melengkung 2
            path.lineTo(xe, y1);
            path.close();
            int a = accColor(accResolved(ctx));
            p.setStyle(Paint.Style.FILL);
            p.setShadowLayer(dp(4), dir * dp(1), dp(1) * 1.5f, 0x99000000);
            p.setShader(new android.graphics.LinearGradient(xe, 0, xo, 0, Color.argb(235, Color.red(a) * 3 / 4, Color.green(a) * 3 / 4, Color.blue(a) * 3 / 4), Color.argb(255, Math.min(255, Color.red(a) + 40), Math.min(255, Color.green(a) + 40), Math.min(255, Color.blue(a) + 40)), android.graphics.Shader.TileMode.CLAMP));
            c.drawPath(path, p);
            p.clearShadowLayer(); p.setShader(null);
            p.setStyle(Paint.Style.STROKE); p.setStrokeWidth(Math.max(1f, dp(1)));
            p.setColor(lifted ? 0xFFFFFFFF : 0x66FFFFFF);
            c.drawPath(path, p);
        }
        @Override protected void onLayout(boolean changed, int l, int t, int rr, int b) {
            super.onLayout(changed, l, t, rr, b);
            if (Build.VERSION.SDK_INT >= 29) {
                try { setSystemGestureExclusionRects(Collections.singletonList(new Rect(0, 0, rr - l, b - t))); } catch (Throwable ignored) { }
            }
        }
        /** Layar berputar (game ganti orientasi): hitung ulang posisi gagang SEKARANG, jangan menunggu status berikutnya. */
        @Override protected void onConfigurationChanged(android.content.res.Configuration nc) {
            super.onConfigurationChanged(nc);
            ui.post(new Runnable() { @Override public void run() { fitEdge(); } });
        }
    }

    @SuppressLint("ClickableViewAccessibility")
    private int edgeY(int hh) {
        int[] sc = screenSize();
        return Math.round((sc[1] - hh) * ctx.getSharedPreferences(PREF, 0).getInt("edge_y", 500) / 1000f);
    }

    /**
     * Gagang diletakkan dengan posisi piksel absolut. Setelah layar berputar atau ukurannya berubah, posisi lama bisa jatuh di LUAR layar
     * (gagang "tidak muncul"). Dipanggil tiap status dan saat konfigurasi berubah: pasang ulang bila dilepas sistem, dan rapikan posisinya.
     */
    private void fitEdge() {
        EdgeView v = edge;
        if (v == null || v.moving) return;
        try {
            if (!v.isAttachedToWindow()) {
                // belum pernah terpasang = masih menunggu addView selesai (biarkan); sudah pernah terpasang lalu lepas = dilepas sistem, showEdge() memasang yang baru
                if (v.seen) { try { wm().removeViewImmediate(v); } catch (Throwable ignored) { } edge = null; edgeSide = -1; }
                return;
            }
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) v.getLayoutParams();
            int y = edgeY(dp(100));
            if (Math.abs(lp.y - y) > 2) { lp.y = y; wm().updateViewLayout(v, lp); }
        } catch (Throwable ignored) { }
    }

    private void showEdge() {
        try {
            final boolean right = side(ctx) == 1;
            final EdgeView v = new EdgeView(ctx, right);
            final int hh = dp(100);
            final WindowManager.LayoutParams lp = new WindowManager.LayoutParams(dp(26), hh, overlayType(),
                    WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE | WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL
                            | WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS
                            | WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN,
                    PixelFormat.TRANSLUCENT);
            lp.gravity = Gravity.TOP | (right ? Gravity.END : Gravity.START);
            lp.x = 0;
            // landscape: tempel sampai ujung layar, termasuk area poni/cutout
            try {
                if (android.os.Build.VERSION.SDK_INT >= 30) lp.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS;
                else if (android.os.Build.VERSION.SDK_INT >= 28) lp.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
            } catch (Throwable ignored) { }
            lp.y = edgeY(hh);
            final int need = dp(18);
            final Runnable lift = new Runnable() { @Override public void run() { v.moving = true; v.lifted = true; v.invalidate(); try { v.performHapticFeedback(android.view.HapticFeedbackConstants.LONG_PRESS); } catch (Throwable ignored) { } } };
            v.setOnTouchListener(new View.OnTouchListener() {
                float dx, dy; boolean fired, drag; android.view.VelocityTracker vt; float lastIn;
                @Override public boolean onTouch(View view, MotionEvent e) {
                    switch (e.getActionMasked()) {
                        case MotionEvent.ACTION_DOWN:
                            dx = e.getRawX(); dy = e.getRawY(); fired = false; drag = false; lastIn = 0; v.moving = false; ui.postDelayed(lift, 380);
                            if (vt != null) vt.recycle();
                            vt = android.view.VelocityTracker.obtain(); vt.addMovement(e);
                            return true;
                        case MotionEvent.ACTION_MOVE: {
                            if (v.moving) {
                                // tahan lalu geser: pindahkan gagang ke mana saja di tepi (sisi kiri/kanan ikut posisi jari)
                                int[] sc = screenSize();
                                lp.y = Math.max(0, Math.min(sc[1] - hh, Math.round(e.getRawY() - hh / 2f)));
                                lp.gravity = Gravity.TOP | (e.getRawX() > sc[0] / 2f ? Gravity.END : Gravity.START);
                                try { wm().updateViewLayout(v, lp); } catch (Throwable ignored) { }
                                return true;
                            }
                            if (vt != null) vt.addMovement(e);
                            if (Math.hypot(e.getRawX() - dx, e.getRawY() - dy) > dp(8)) ui.removeCallbacks(lift);
                            if (fired) return true;
                            float mx = e.getRawX() - dx;
                            float inward = right ? -mx : mx;
                            if (!drag && inward > dp(8) && Math.abs(e.getRawY() - dy) < inward * 1.5f) {
                                ui.removeCallbacks(lift);
                                if (dragBegin()) drag = true;
                                else if (inward > need) { fired = true; openPanel(); return true; }
                            }
                            if (drag) { lastIn = inward; dragMove(inward / ctx.getResources().getDisplayMetrics().density); }
                            return true;
                        }
                        case MotionEvent.ACTION_UP: case MotionEvent.ACTION_CANCEL:
                            ui.removeCallbacks(lift);
                            if (drag) {
                                drag = false;
                                float vin = 0;
                                if (vt != null) { vt.addMovement(e); vt.computeCurrentVelocity(1000); vin = right ? -vt.getXVelocity() : vt.getXVelocity(); }
                                boolean ok = e.getActionMasked() == MotionEvent.ACTION_UP && (lastIn > dp(110) || vin > dp(450));
                                dragEnd(ok);
                                fired = true;
                                if (vt != null) { vt.recycle(); vt = null; }
                                return true;
                            }
                            if (vt != null) { vt.recycle(); vt = null; }
                            if (v.moving) {
                                v.moving = false; v.lifted = false;
                                int[] sc = screenSize();
                                boolean nr = (lp.gravity & Gravity.END) == Gravity.END;
                                ctx.getSharedPreferences(PREF, 0).edit().putInt("edge_y", Math.round(1000f * lp.y / Math.max(1, sc[1] - hh))).putInt("side", nr ? 1 : 0).apply();
                                v.invalidate();
                                if (nr != right) { hideEdge(); update(); }
                                return true;
                            }
                            if (e.getActionMasked() == MotionEvent.ACTION_UP && !fired && Math.hypot(e.getRawX() - dx, e.getRawY() - dy) < dp(6)) openPanel();   // ketuk gagang = buka juga
                            return true;
                        default: return true;
                    }
                }
            });
            wm().addView(v, lp);
            edge = v;
            edgeSide = right ? 1 : 0;
        } catch (Throwable t) { edge = null; edgeSide = -1; }
    }

    private void hideEdge() {
        if (edge == null) return;
        try { wm().removeView(edge); } catch (Throwable ignored) { }
        edge = null;
        edgeSide = -1;
    }

    // ---------------------------------------------------------------- crosshair (jendela terpisah, tidak menerima sentuhan)
    private final class CrossView extends View {
        final Paint p = new Paint(Paint.ANTI_ALIAS_FLAG);
        final Path path = new Path();
        String id = "plus"; float size = 28, alpha = .95f, ox = 0, oy = 0; int color = 0xFF39E5C6;
        CrossView(Context c) { super(c); }
        void set(JSONObject o) {
            id = o.optString("id", "plus");
            size = (float) o.optDouble("s", 28);
            alpha = Math.max(.15f, Math.min(1f, (float) o.optDouble("a", 95) / 100f));
            ox = (float) o.optDouble("x", 0);
            oy = (float) o.optDouble("y", 0);
            try { color = Color.parseColor(o.optString("c", "#39e5c6")); } catch (Throwable t) { color = 0xFF39E5C6; }
            invalidate();
        }
        @Override protected void onDraw(Canvas c) {
            float d = getResources().getDisplayMetrics().density;
            float s = Math.max(14f, size), half = s / 2f, sw = Math.max(1.6f, s * 0.08f);
            c.save();
            c.translate(getWidth() / 2f + ox * d, getHeight() / 2f + oy * d);
            c.translate(-half * d, -half * d);
            c.scale(d, d);
            p.setColor(color);
            p.setAlpha(Math.round(alpha * 255));
            p.setStrokeCap(Paint.Cap.ROUND);
            p.setStyle(Paint.Style.STROKE);
            p.setStrokeWidth(sw);
            if ("dot".equals(id)) {
                p.setStyle(Paint.Style.FILL);
                c.drawCircle(half, half, Math.max(2.4f, s * 0.13f), p);
            } else if ("circle".equals(id)) {
                c.drawCircle(half, half, half * 0.62f, p);
                p.setStyle(Paint.Style.FILL);
                c.drawCircle(half, half, Math.max(1.5f, s * 0.06f), p);
            } else if ("cross".equals(id)) {
                c.drawLine(half * 0.35f, half * 0.35f, s - half * 0.35f, s - half * 0.35f, p);
                c.drawLine(s - half * 0.35f, half * 0.35f, half * 0.35f, s - half * 0.35f, p);
            } else if ("tshape".equals(id)) {
                c.drawLine(half * 0.25f, half * 0.55f, s - half * 0.25f, half * 0.55f, p);
                c.drawLine(half, half * 0.55f, half, s - half * 0.2f, p);
            } else if ("diamond".equals(id)) {
                path.reset();
                path.moveTo(half, half * 0.25f); path.lineTo(s - half * 0.25f, half);
                path.lineTo(half, s - half * 0.25f); path.lineTo(half * 0.25f, half); path.close();
                c.drawPath(path, p);
            } else if ("sniper".equals(id)) {
                p.setStrokeWidth(sw * 0.85f);
                c.drawCircle(half, half, half * 0.68f, p);
                p.setStrokeWidth(sw * 0.75f);
                p.setStrokeCap(Paint.Cap.BUTT);
                c.drawLine(0, half, s, half, p);
                c.drawLine(half, 0, half, s, p);
            } else {   // plus
                c.drawLine(half, half * 0.2f, half, half * 0.75f, p);
                c.drawLine(half, s - half * 0.75f, half, s - half * 0.2f, p);
                c.drawLine(half * 0.2f, half, half * 0.75f, half, p);
                c.drawLine(s - half * 0.75f, half, s - half * 0.2f, half, p);
            }
            c.restore();
        }
    }

    private JSONObject xhCfg() {
        try { return new JSONObject(ctx.getSharedPreferences(PREF, 0).getString("xh", "{}")); } catch (Throwable t) { return new JSONObject(); }
    }

    private void updateCross() {
        JSONObject o = xhCfg();
        if (!want() || !o.optBoolean("on", false)) { hideCross(); return; }
        try {
            if (cross == null) {
                CrossView v = new CrossView(ctx);
                WindowManager.LayoutParams lp = new WindowManager.LayoutParams(WindowManager.LayoutParams.MATCH_PARENT,
                        WindowManager.LayoutParams.MATCH_PARENT, overlayType(),
                        WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE | WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE
                                | WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN | WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS,
                        PixelFormat.TRANSLUCENT);
                lp.gravity = Gravity.TOP | Gravity.START;
                if (Build.VERSION.SDK_INT >= 28) lp.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
                wm().addView(v, lp);
                cross = v;
            }
            cross.set(o);
        } catch (Throwable t) { cross = null; }
    }

    private void hideCross() {
        if (cross == null) return;
        try { wm().removeView(cross); } catch (Throwable ignored) { }
        cross = null;
    }

    // ---------------------------------------------------------------- panel
    // WebView dibuat dan dimuat SEBELUM digeser (begitu game terdeteksi), jadi saat gagang digeser panel tinggal dipasang.
    // Jendela panel hanya seukuran panel (bukan layar penuh); tap di luar ditangkap View kosong yang tidak menggambar apa pun.
    private WebView warm;
    private boolean warmLoaded;
    private boolean pendingOpen;
    private volatile String statusCache = "";
    private final Root.Shell sh = new Root.Shell();     // fitur & lain-lain
    private final Root.Shell shMode = new Root.Shell(); // mode/refresh: lambat, jangan menahan antrean fitur
    private int fastGen;
    private Process fast;

    @SuppressLint({"SetJavaScriptEnabled", "ClickableViewAccessibility"})
    private void preload() {
        if (warm != null || !want()) return;
        try {
            final WebView w = new WebView(ctx);
            WebSettings s = w.getSettings();
            s.setJavaScriptEnabled(true);
            s.setDomStorageEnabled(false);
            s.setAllowFileAccess(true);
            s.setAllowContentAccess(false);
            s.setAllowFileAccessFromFileURLs(false);
            s.setAllowUniversalAccessFromFileURLs(false);
            s.setCacheMode(WebSettings.LOAD_DEFAULT);
            w.setBackgroundColor(0);
            w.setOverScrollMode(View.OVER_SCROLL_NEVER);
            w.setVerticalScrollBarEnabled(false);
            w.setHorizontalScrollBarEnabled(false);
            w.addJavascriptInterface(new Bridge(), "SPB");
            w.setOnKeyListener(new View.OnKeyListener() {
                @Override public boolean onKey(View v, int code, KeyEvent e) {
                    if (code == KeyEvent.KEYCODE_BACK && e.getAction() == KeyEvent.ACTION_UP) { closePanel(); update(); return true; }
                    return code == KeyEvent.KEYCODE_BACK;
                }
            });
            w.setWebViewClient(new WebViewClient() {
                @Override public void onPageFinished(WebView v, String url) {
                    warmLoaded = true;
                    if (pendingOpen) { pendingOpen = false; openPanel(); }
                }
            });
            // Jendela dipasang SEKALI, tersembunyi + tidak menerima sentuhan; membuka panel = tampilkan saja (tanpa membuat jendela baru).
            WindowManager.LayoutParams lp = new WindowManager.LayoutParams(WindowManager.LayoutParams.MATCH_PARENT,
                    WindowManager.LayoutParams.MATCH_PARENT, overlayType(),
                    WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE | WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE
                            | WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN | WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS
                            | WindowManager.LayoutParams.FLAG_HARDWARE_ACCELERATED,
                    PixelFormat.TRANSLUCENT);
            lp.softInputMode = WindowManager.LayoutParams.SOFT_INPUT_ADJUST_NOTHING;
            w.setVisibility(View.INVISIBLE);
            wm().addView(w, lp);
            warm = w;
            warmLoaded = false;
            w.loadUrl("file:///android_asset/swipepanel.html");
            refreshStatus();
        } catch (Throwable e) { warm = null; }
    }

    private void destroyWarm() {
        pendingOpen = false;
        if (warm == null) return;
        WebView w = warm;
        warm = null;
        panel = null;
        warmLoaded = false;
        try { wm().removeView(w); } catch (Throwable ignored) { }
        try { w.removeJavascriptInterface("SPB"); w.destroy(); } catch (Throwable ignored) { }
    }

    /** Ambil `status` penuh di latar (butuh beberapa detik); hasilnya dikirim ke panel kapan pun sudah siap. */
    private void refreshStatus() {
        cmdPool.execute(new Runnable() {
            @Override public void run() {
                try {
                    final long t0 = System.currentTimeMillis();
                    final String st = Root.exec(Root.BIN + " pstatus", 15).out();
                    if (st.length() == 0) return;
                    statusCache = st;
                    ui.post(new Runnable() { @Override public void run() {
                        WebView w = panel;
                        if (w != null) w.evaluateJavascript("window.SP_STATUS&&window.SP_STATUS(" + JSONObject.quote(statusCache) + "," + t0 + ")", null);
                    } });
                } catch (Throwable ignored) { }
            }
        });
    }

    private void setTouchable(View v, boolean on) {
        try {
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) v.getLayoutParams();
            if (on) lp.flags &= ~WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE; else lp.flags |= WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE;
            wm().updateViewLayout(v, lp);
        } catch (Throwable ignored) { }
    }


    // ---- geser mengikuti jari: panel ikut bergerak 1:1 dengan jari (hanya transform di WebView), dilepas = selesai buka / batal
    private boolean frameQ; private float dragIn;
    private boolean dragBegin() {
        if (panel != null || !want() || warm == null || !warmLoaded) return false;
        try {
            warm.setVisibility(View.VISIBLE);
            sendInit(warm, true);
            return true;
        } catch (Throwable t) { return false; }
    }
    private void dragMove(float inDp) {
        dragIn = inDp;
        if (frameQ) return;
        frameQ = true;
        android.view.Choreographer.getInstance().postFrameCallback(new android.view.Choreographer.FrameCallback() {
            @Override public void doFrame(long t) {
                frameQ = false;
                WebView w = warm;
                if (w != null && panel == null) w.evaluateJavascript("window.SP_DRAG&&window.SP_DRAG(" + Math.round(dragIn * 10) / 10f + ")", null);
            }
        });
    }
    private void dragEnd(boolean commit) {
        final WebView w = warm;
        if (w == null) return;
        w.evaluateJavascript("window.SP_DEND&&window.SP_DEND(" + commit + ")", null);
        if (commit) {
            try {
                hideEdge();
                setTouchable(w, true);
                panel = w;
                syncFast();
                refreshStatus();
            } catch (Throwable e) { closePanel(); update(); }
        } else {
            ui.postDelayed(new Runnable() { @Override public void run() {
                if (panel == null && warm == w) {
                    try { w.evaluateJavascript("window.SP_HIDE&&window.SP_HIDE()", null); w.setVisibility(View.INVISIBLE); } catch (Throwable ignored) { }
                }
            } }, 240);
        }
    }

    private void openPanel() {
        if (panel != null || !want()) return;
        if (warm == null) { pendingOpen = true; preload(); return; }
        if (!warmLoaded) { pendingOpen = true; return; }
        try {
            hideEdge();
            setTouchable(warm, true);       // layar penuh transparan: tap di luar kartu ditangani JS (closeP)
            warm.setVisibility(View.VISIBLE);
            panel = warm;
            sendInit(warm);
            syncFast();
            refreshStatus();
        } catch (Throwable e) { closePanel(); update(); }
    }

    private void sendInit(WebView v) { sendInit(v, false); }

    private void sendInit(WebView v, boolean drag) {
        try {
            JSONObject o = new JSONObject();
            if (drag) o.put("drag", 1);
            o.put("status", statusCache);
            o.put("st", lastSt);
            o.put("side", side(ctx));
            o.put("fg", pkg);
            o.put("label", label(pkg));
            o.put("acc", accResolved(ctx));
            o.put("lang", Lang.en(ctx) ? "en" : "id");
            o.put("xh", xhCfg());
            o.put("fov", new JSONObject(fovJson()));
            try { o.put("bright", Settings.System.getInt(ctx.getContentResolver(), Settings.System.SCREEN_BRIGHTNESS)); } catch (Throwable ignored) { }
            try {
                AudioManager am = (AudioManager) ctx.getSystemService(Context.AUDIO_SERVICE);
                int mx = Math.max(1, am.getStreamMaxVolume(AudioManager.STREAM_MUSIC));
                o.put("vol", Math.round(100f * (float) Math.pow(am.getStreamVolume(AudioManager.STREAM_MUSIC) / (float) mx, 1 / 1.6)));
            } catch (Throwable ignored) { }
            v.evaluateJavascript("window.SP_INIT&&window.SP_INIT(" + o.toString() + ")", null);
        } catch (Throwable ignored) { }
    }

    private String label(String p) {
        try {
            android.content.pm.PackageManager pm = ctx.getPackageManager();
            return String.valueOf(pm.getApplicationLabel(pm.getApplicationInfo(p, 0)));
        } catch (Throwable t) { return p; }
    }

    private void closePanel() {
        pendingOpen = false;
        if (panel == null) return;
        WebView w = panel;
        panel = null;
        try {
            w.evaluateJavascript("window.SP_HIDE&&window.SP_HIDE()", null);
            w.setVisibility(View.INVISIBLE);   // WebView tetap terpasang & hangat; hanya disembunyikan
            setTouchable(w, false);
        } catch (Throwable ignored) { }
        syncFast();
    }

    // ---------------------------------------------------------------- overlay FPS (chip di layar, tidak menerima sentuhan)
    public static boolean fovOn(Context c) { return c.getSharedPreferences(PREF, 0).getBoolean("fov_on", false); }
    private int fovInt(String k, int def, int max) {
        int v = ctx.getSharedPreferences(PREF, 0).getInt(k, def);
        return v < 0 || v > max ? def : v;
    }
    private String fovJson() {
        try {
            JSONObject o = new JSONObject();
            o.put("on", fovOn(ctx)); o.put("style", fovInt("fov_style", 0, 1)); o.put("size", fovInt("fov_size", 1, 2));
            o.put("mask", fovMask()); o.put("lock", ctx.getSharedPreferences(PREF, 0).getBoolean("fov_lock", false));
            return o.toString();
        } catch (Throwable t) { return "{}"; }
    }
    private int fovMask() { int m = fovInt("fov_mask", 1, 31); return m < 1 ? 1 : m; }
    private FpsChip chip;

    // ---------------------------------------------------------------- daftar putih floating app + rekam layar
    private java.util.ArrayList<String> fwGet() {
        java.util.ArrayList<String> l = new java.util.ArrayList<String>();
        String s = ctx.getSharedPreferences(PREF, 0).getString("fw_list", "");
        for (String x : s.split(",")) if (x.length() > 0 && l.size() < 10) l.add(x);
        return l;
    }
    private void fwPut(java.util.ArrayList<String> l) {
        StringBuilder b = new StringBuilder();
        for (String x : l) { if (b.length() > 0) b.append(','); b.append(x); }
        ctx.getSharedPreferences(PREF, 0).edit().putString("fw_list", b.toString()).apply();
    }
    // ---------------------------------------------------------------- kontrol jendela mengambang
    private final java.util.HashMap<String, String> fwIcons = new java.util.HashMap<String, String>();
    private boolean brOk = true, brModeSet;
    private int fwLevel = 1;                       // 0 kecil, 1 sedang, 2 besar
    private View fwBar;
    private static final float[] FW_SCALE = {0.45f, 0.62f, 0.8f};

    /** Perintah shell: cari task id paket p lalu jalankan aksi. Upaya terbaik; hasilnya tergantung ROM. */
    private void fwDo(String p, String act) {
        if (p == null || !p.matches("[A-Za-z0-9._]+")) return;
        int[] sc = screenSize();
        int w, h, l, t;
        String body;
        String tid = "T=$(dumpsys activity recents 2>/dev/null | grep \"A=[0-9]*:" + p + " \" | head -n 1 | sed -n 's/.*#\\([0-9]*\\) .*/\\1/p'); [ -n \"$T\" ] || exit 0; ";
        if ("full".equals(act)) {
            body = "am task set-windowing-mode $T 1 >/dev/null 2>&1; am start -n $(cmd package resolve-activity --brief " + p + " | tail -n 1) --windowingMode 1 >/dev/null 2>&1";
        } else if ("min".equals(act)) {
            w = dp(150); h = dp(110); l = sc[0] - w - dp(8); t = sc[1] - h - dp(80);
            body = "am task resize $T " + l + " " + t + " " + (l + w) + " " + (t + h) + " >/dev/null 2>&1";
        } else {
            if ("big".equals(act)) fwLevel = Math.min(2, fwLevel + 1);
            else if ("small".equals(act)) fwLevel = Math.max(0, fwLevel - 1);
            w = Math.round(sc[0] * FW_SCALE[fwLevel]); h = Math.round(sc[1] * FW_SCALE[fwLevel]);
            l = (sc[0] - w) / 2; t = (sc[1] - h) / 3;
            body = "am task resize $T " + l + " " + t + " " + (l + w) + " " + (t + h) + " >/dev/null 2>&1";
        }
        sh.send("( " + tid + body + " ) </dev/null >/dev/null 2>&1");
    }

    private void hideFwBar() {
        try { if (fwBar != null) wm().removeView(fwBar); } catch (Throwable ignored) { }
        fwBar = null;
    }

    private void showFwBar(final String p) {
        hideFwBar();
        try {
            LinearLayout row = new LinearLayout(ctx);
            row.setOrientation(LinearLayout.HORIZONTAL);
            row.setPadding(dp(8), dp(4), dp(8), dp(4));
            GradientDrawable g = new GradientDrawable();
            g.setColor(0xF01B1D24); g.setCornerRadius(dp(22)); g.setStroke(dp(1), 0x33A6B7FF);
            row.setBackground(g);
            String[] lb = {"\u2212", "+", "\u2013", "\u2922", "\u2715"};
            final String[] ac = {"small", "big", "min", "full", "x"};
            for (int i = 0; i < lb.length; i++) {
                final String a = ac[i];
                TextView b = new TextView(ctx);
                b.setText(lb[i]); b.setTextColor(0xFFA6B7FF); b.setTextSize(17); b.setGravity(Gravity.CENTER);
                row.addView(b, new LinearLayout.LayoutParams(dp(38), dp(34)));
                b.setOnClickListener(new View.OnClickListener() { @Override public void onClick(View v) {
                    if ("x".equals(a)) { hideFwBar(); return; }
                    fwDo(p, a);
                    if ("full".equals(a)) hideFwBar();
                } });
            }
            final WindowManager.LayoutParams lp = new WindowManager.LayoutParams(WindowManager.LayoutParams.WRAP_CONTENT, WindowManager.LayoutParams.WRAP_CONTENT, overlayType(),
                    WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE | WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL, PixelFormat.TRANSLUCENT);
            lp.gravity = Gravity.TOP | Gravity.CENTER_HORIZONTAL;
            lp.y = dp(36);
            // geser bar dengan menahan di sela tombol
            row.setOnTouchListener(new View.OnTouchListener() {
                float oy; int sy;
                @Override public boolean onTouch(View v, MotionEvent e) {
                    if (e.getActionMasked() == MotionEvent.ACTION_DOWN) { oy = e.getRawY(); sy = lp.y; return true; }
                    if (e.getActionMasked() == MotionEvent.ACTION_MOVE) { lp.y = Math.max(0, sy + Math.round(e.getRawY() - oy)); try { wm().updateViewLayout(v, lp); } catch (Throwable ignored) { } }
                    return true;
                }
            });
            wm().addView(row, lp);
            fwBar = row;
        } catch (Throwable ignored) { }
    }

    private String fwJson(java.util.List<String> l) {
        try {
            android.content.pm.PackageManager pm = ctx.getPackageManager();
            org.json.JSONArray a = new org.json.JSONArray();
            for (String p : l) {
                String n = p;
                try { n = String.valueOf(pm.getApplicationLabel(pm.getApplicationInfo(p, 0))); } catch (Throwable ignored) { }
                a.put(new JSONObject().put("p", p).put("l", n));
            }
            return a.toString();
        } catch (Throwable t) { return "[]"; }
    }
    private void scrToggleNow() {
        final String pk = pkg;
        if (pk == null || !pk.matches("[A-Za-z0-9._]+")) return;
        sh.send(Root.RS + " scrtoggle " + pk + " >/dev/null 2>&1");
    }

    private void hideChip() {
        chipSig = "";
        if (chip == null) return;
        try { wm().removeView(chip); } catch (Throwable ignored) { }
        chip = null;
    }

    private int[] screenSize() {
        android.util.DisplayMetrics dm = new android.util.DisplayMetrics();
        wm().getDefaultDisplay().getRealMetrics(dm);
        return new int[]{dm.widthPixels, dm.heightPixels};
    }

    private void updateChip() { updateChip(false); }

    private void updateChip(boolean force) {
        if (!want() || !fovOn(ctx)) { chipSig = ""; hideChip(); return; }
        try {   // sudah pernah terpasang lalu lepas = dilepas sistem: buang dan buat ulang (yang belum sempat terpasang dibiarkan)
            if (chip != null && chip.seen && !chip.isAttachedToWindow()) { try { wm().removeViewImmediate(chip); } catch (Throwable ignored) { } chip = null; chipSig = ""; }
        } catch (Throwable ignored) { }
        final String sig = fovJson() + accResolved(ctx);
        if (!force && chip != null && sig.equals(chipSig)) return;   // tidak ada perubahan: jangan sentuh jendela (mencegah chip melompat saat digeser)
        chipSig = sig;
        try {
            boolean add = chip == null;
            if (add) chip = new FpsChip(ctx);
            chip.cfg(fovInt("fov_style", 0, 1), fovInt("fov_size", 1, 2), fovMask(), accResolved(ctx));
            boolean lock = ctx.getSharedPreferences(PREF, 0).getBoolean("fov_lock", false);
            int flags = WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE | WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL
                    | WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN | WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS
                   ;
            WindowManager.LayoutParams lp = add ? new WindowManager.LayoutParams(WindowManager.LayoutParams.WRAP_CONTENT,
                    WindowManager.LayoutParams.WRAP_CONTENT, overlayType(), flags, PixelFormat.TRANSLUCENT)
                    : (WindowManager.LayoutParams) chip.getLayoutParams();
            lp.flags = flags;
            lp.gravity = Gravity.TOP | Gravity.START;
            if (android.os.Build.VERSION.SDK_INT >= 28) lp.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
            if (!chip.dragging) chip.place(lp);
            if (add) wm().addView(chip, lp); else wm().updateViewLayout(chip, lp);
        } catch (Throwable t) { chip = null; }
    }

    private static int accColor(String a) {
        if ("mawar".equals(a)) return Color.rgb(244, 182, 204);
        if ("ungu".equals(a)) return Color.rgb(201, 184, 255);
        if ("biru".equals(a)) return Color.rgb(141, 180, 255);
        if ("jingga".equals(a)) return Color.rgb(255, 183, 124);
        if ("hijau".equals(a)) return Color.rgb(155, 214, 160);
        return Color.rgb(166, 183, 255);
    }

    /**
     * Chip FPS. Gaya 0 = kotak 3D hitam menonjol, gaya 1 = kapsul info. Isi dipilih lewat mask
     * (1 FPS, 2 CPU, 4 GPU, 8 baterai, 16 suhu); lebar chip menyesuaikan jumlah isi. Bisa digeser bebas (kecuali dikunci).
     */
    private final class FpsChip extends View {
        boolean seen;   // lihat EdgeView.seen
        @Override protected void onAttachedToWindow() { super.onAttachedToWindow(); seen = true; }
        private int style, size, mask = 1, acc = Color.rgb(166, 183, 255);
        private int fps = 0, cpu = 0, gpu = -1, bat = 0;
        private float tmp = 0;
        private final Paint fill = new Paint(Paint.ANTI_ALIAS_FLAG), lab = new Paint(Paint.ANTI_ALIAS_FLAG), val = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final android.graphics.RectF rf = new android.graphics.RectF();
        private float scale = 1f, dx0, dy0;
        private boolean dragging;
        private int zeroRun;
        private boolean scrOn, moved;
        private long downT;

        FpsChip(Context c) {
            super(c);
            lab.setTypeface(Typeface.DEFAULT_BOLD); val.setTypeface(Typeface.DEFAULT_BOLD);
        }

        void cfg(int st, int sz, int mk, String accName) {
            boolean ch = st != style || sz != size || mk != mask;
            style = st; size = sz; mask = mk; acc = accColor(accName);
            scale = sz == 0 ? 0.85f : (sz == 2 ? 1.25f : 1f);
            if (ch) requestLayout();
            invalidate();
        }

        /** FS|cpu%|gpu%|cpuMHz|cpuMax|gpuMHz|fps */
        void setData(String line) {
            try {
                String[] p = line.trim().split("\\|");
                if (p.length < 7) return;
                int nf = Math.max(0, Math.min(240, Math.round(Float.parseFloat(p[6]))));
                int nc = Math.max(0, Math.min(100, Math.round(Float.parseFloat(p[1]))));
                int ng = Math.round(Float.parseFloat(p[2]));
                ng = ng < 0 ? -1 : Math.min(100, ng);
                // FPS 0 sesaat (layer ganti/frame telat) tidak langsung jadi "--": tahan nilai terakhir ~3 dtk
                if (nf == 0 && fps > 0 && ++zeroRun < 10) nf = fps; else if (nf > 0) zeroRun = 0;
                if (nf != fps || nc != cpu || ng != gpu) { fps = nf; cpu = nc; gpu = ng; invalidate(); }
            } catch (Throwable ignored) { }
        }

        /** ST|mode|ingame|therm|pkg|cpuMHz|gpuMHz|suhu|baterai|... */
        void setSt(String line) {
            try {
                String[] p = line.trim().split("\\|");
                if (p.length < 9 || !p[0].equals("ST")) return;
                float nt = Float.parseFloat(p[7]); int nb = Math.max(0, Math.min(100, Math.round(Float.parseFloat(p[8]))));
                boolean sr = p.length > 14 && "1".equals(p[14]);
                if (nt != tmp || nb != bat || sr != scrOn) { tmp = nt; bat = nb; scrOn = sr; invalidate(); }
            } catch (Throwable ignored) { }
        }

        /** Terapkan posisi tersimpan (persen dari ruang gerak) ke layout params. */
        void place(WindowManager.LayoutParams lp) {
            measure(MeasureSpec.UNSPECIFIED, MeasureSpec.UNSPECIFIED);
            int[] sc = screenSize();
            int rw = Math.max(1, sc[0] - getMeasuredWidth()), rh = Math.max(1, sc[1] - getMeasuredHeight());
            SharedPreferences sp = ctx.getSharedPreferences(PREF, 0);
            lp.x = Math.round(rw * sp.getInt("fov_fx", 500) / 1000f);
            lp.y = Math.round(rh * sp.getInt("fov_fy", 0) / 1000f);
        }

        private void repos() {
            if (dragging) return;
            try {
                WindowManager.LayoutParams lp = (WindowManager.LayoutParams) getLayoutParams();
                if (lp == null) return;
                place(lp); wm().updateViewLayout(this, lp);
            } catch (Throwable ignored) { }
        }

        @Override protected void onSizeChanged(int w, int h, int ow, int oh) { super.onSizeChanged(w, h, ow, oh); if (ow != 0) post(new Runnable() { @Override public void run() { repos(); } }); }
        @Override protected void onConfigurationChanged(android.content.res.Configuration c) { super.onConfigurationChanged(c); post(new Runnable() { @Override public void run() { repos(); } }); }

        @Override public boolean onTouchEvent(MotionEvent e) {
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) getLayoutParams();
            if (lp == null) return false;
            switch (e.getActionMasked()) {
                case MotionEvent.ACTION_DOWN: dragging = true; moved = false; downT = System.currentTimeMillis(); dx0 = e.getRawX() - lp.x; dy0 = e.getRawY() - lp.y; return true;
                case MotionEvent.ACTION_MOVE: {
                    if (ctx.getSharedPreferences(PREF, 0).getBoolean("fov_lock", false)) return true;
                    if (Math.abs(e.getRawX() - dx0 - lp.x) > dp(6) || Math.abs(e.getRawY() - dy0 - lp.y) > dp(6)) moved = true;
                    if (!moved) return true;
                    int[] sc = screenSize();
                    lp.x = Math.max(0, Math.min(sc[0] - getWidth(), Math.round(e.getRawX() - dx0)));
                    lp.y = Math.max(0, Math.min(sc[1] - getHeight(), Math.round(e.getRawY() - dy0)));
                    try { wm().updateViewLayout(this, lp); } catch (Throwable ignored) { }
                    return true;
                }
                case MotionEvent.ACTION_UP: case MotionEvent.ACTION_CANCEL: {
                    dragging = false;
                    if (e.getActionMasked() == MotionEvent.ACTION_UP && !moved && System.currentTimeMillis() - downT < 450) { scrToggleNow(); return true; }
                    if (!moved) return true;
                    int[] sc = screenSize();
                    int rw = Math.max(1, sc[0] - getWidth()), rh = Math.max(1, sc[1] - getHeight());
                    ctx.getSharedPreferences(PREF, 0).edit().putInt("fov_fx", Math.round(1000f * lp.x / rw)).putInt("fov_fy", Math.round(1000f * lp.y / rh)).apply();
                    return true;
                }
            }
            return false;
        }

        private float f(float v) { return dp(1) * v * scale; }
        private float depth() { return style == 1 ? 0 : f(3); }
        private void paints() {
            if (style == 1) { val.setTextSize(f(12.5f)); lab.setTextSize(f(11f)); val.setFontFeatureSettings("tnum"); lab.setFontFeatureSettings("tnum"); }
            else { val.setTextSize(f(12.5f)); lab.setTextSize(f(7.5f)); }
        }
        private int[] bits() {
            int n = 0; int[] b = new int[5];
            for (int i = 0; i < 5; i++) if ((mask & (1 << i)) != 0) b[n++] = i;
            int[] r = new int[n]; System.arraycopy(b, 0, r, 0, n); return r;
        }
        private final String[] LB0 = {"FPS", "CPU", "GPU", "BAT", "SUHU"};
        private final String[] WD = {"000", "100%", "100%", "100%", "99°"};

        private String valueOf(int k) {
            switch (k) {
                case 0: return fps > 0 ? String.valueOf(fps) : "--";
                case 1: return cpu + "%";
                case 2: return gpu < 0 ? "--" : gpu + "%";
                case 3: return bat > 0 ? bat + "%" : "--";
                default: return tmp > 0 ? Math.round(tmp) + "°" : "--";
            }
        }
        /** lebar satu segmen (tanpa padding/pemisah) */
        private float segW(int k) {
            if (style == 0) return lab.measureText(LB0[k]) + f(4) + val.measureText(WD[k]);
            switch (k) {
                case 0: return val.measureText("000 FPS");
                case 1: return lab.measureText("C") + f(3) + f(20) + f(3) + val.measureText("100%");
                case 2: return lab.measureText("G") + f(3) + f(6) + f(3) + val.measureText("100%");
                case 3: return f(9) + f(3) + val.measureText("100%");
                default: return val.measureText("99°C");
            }
        }
        private float sep() { return style == 0 ? f(11) : f(18); }

        // gaya 0 = kotak membulat ringkas: tiap metrik satu sel (angka di atas, label kecil di bawah), maksimal 2-3 kolom
        private int cols(int n) { return n <= 1 ? 1 : (n <= 4 ? 2 : 3); }
        @Override public void draw(Canvas c) {
            super.draw(c);
            if (scrOn) {   // titik merah = sedang merekam layar
                fill.setStyle(Paint.Style.FILL); fill.setShader(null);
                fill.setColor(0xFFFFFFFF); c.drawCircle(getWidth() - f(6), f(6), f(4.6f), fill);
                fill.setColor(0xFFFF3B30); c.drawCircle(getWidth() - f(6), f(6), f(3.4f), fill);
            }
        }
        private float cellW() { return Math.max(val.measureText("100%"), lab.measureText("SUHU")) + f(10); }
        private float cellH() { Paint.FontMetrics a = val.getFontMetrics(), b = lab.getFontMetrics(); return (a.descent - a.ascent) + (b.descent - b.ascent) + f(8); }
        private void boxPaints() { boolean one = bits().length == 1; val.setTextSize(f(one ? 22f : 14f)); lab.setTextSize(f(one ? 9f : 8f)); }

        @Override protected void onMeasure(int wms, int hms) {
            paints();
            int[] k = bits();
            if (style == 0) {
                boxPaints();
                int c = cols(k.length), r = (k.length + c - 1) / c;
                setMeasuredDimension((int) Math.ceil(cellW() * c + f(8)), (int) Math.ceil(cellH() * r + f(8) + depth()));
                return;
            }
            Paint.FontMetrics fm = val.getFontMetrics();
            float th = fm.descent - fm.ascent, w = f(style == 0 ? 10 : 16) * 2, h;
            for (int i = 0; i < k.length; i++) w += segW(k[i]) + (i > 0 ? sep() : 0);
            h = style == 0 ? th + f(10) + depth() : th + f(14);
            setMeasuredDimension((int) Math.ceil(w), (int) Math.ceil(h));
        }

        private void drawBox(Canvas c, int[] k) {
            boxPaints();
            float w = getWidth(), d = depth(), h = getHeight() - d, r = f(16);
            fill.setStyle(Paint.Style.FILL); fill.setShader(null);
            rf.set(0, d, w, h + d); fill.setColor(0xFF000000); c.drawRoundRect(rf, r, r, fill);
            rf.set(0, d + f(1.8f), w, h + d + f(1.4f)); fill.setColor(0x55000000); c.drawRoundRect(rf, r, r, fill);
            rf.set(0, 0, w, h);
            fill.setShader(new android.graphics.LinearGradient(0, 0, 0, h, 0xFF3C4044, 0xFF0C0D0F, android.graphics.Shader.TileMode.CLAMP));
            c.drawRoundRect(rf, r, r, fill); fill.setShader(null);
            fill.setStyle(Paint.Style.STROKE); fill.setStrokeWidth(Math.max(1f, f(1)));
            fill.setColor(0x38FFFFFF); rf.set(f(0.8f), f(0.8f), w - f(0.8f), h - f(0.8f)); c.drawRoundRect(rf, r, r, fill);
            fill.setStyle(Paint.Style.FILL);
            int cn = cols(k.length);
            float cw = cellW(), ch = cellH();
            Paint.FontMetrics a = val.getFontMetrics(), b = lab.getFontMetrics();
            val.setTextAlign(Paint.Align.CENTER); lab.setTextAlign(Paint.Align.CENTER);
            for (int i = 0; i < k.length; i++) {
                float cx = f(4) + cw * (i % cn) + cw / 2f, top = f(4) + ch * (i / cn);
                val.setColor(k[i] == 0 ? acc : 0xFFFFFFFF); lab.setColor(0xFF9AA0A6);
                c.drawText(valueOf(k[i]), cx, top + f(2) - a.ascent, val);
                c.drawText(LB0[k[i]], cx, top + f(2) + (a.descent - a.ascent) + f(1) - b.ascent, lab);
            }
            val.setTextAlign(Paint.Align.LEFT); lab.setTextAlign(Paint.Align.LEFT);
        }

        @Override protected void onDraw(Canvas c) {
            paints();
            int[] k = bits();
            if (style == 0) { drawBox(c, k); return; }
            float w = getWidth(), d = depth(), h = getHeight() - d, r = style == 1 ? h / 2f : f(11);
            Paint.FontMetrics fm = val.getFontMetrics();
            float base = h / 2f - (fm.ascent + fm.descent) / 2f, cy = h / 2f;
            fill.setStyle(Paint.Style.FILL); fill.setShader(null);
            if (style == 0) {                                   // kotak 3D hitam menonjol
                rf.set(0, d, w, h + d); fill.setColor(0xFF000000); c.drawRoundRect(rf, r, r, fill);
                rf.set(0, d + f(1.8f), w, h + d + f(1.4f)); fill.setColor(0x55000000); c.drawRoundRect(rf, r, r, fill);
                rf.set(0, 0, w, h);
                fill.setShader(new android.graphics.LinearGradient(0, 0, 0, h, 0xFF3C4044, 0xFF0C0D0F, android.graphics.Shader.TileMode.CLAMP));
                c.drawRoundRect(rf, r, r, fill); fill.setShader(null);
                fill.setStyle(Paint.Style.STROKE); fill.setStrokeWidth(Math.max(1f, f(1)));
                fill.setColor(0x38FFFFFF); rf.set(f(0.8f), f(0.8f), w - f(0.8f), h - f(0.8f)); c.drawRoundRect(rf, r, r, fill);
                fill.setColor(0xCC000000); rf.set(0, 0, w, h); c.drawRoundRect(rf, r, r, fill);
                fill.setStyle(Paint.Style.FILL);
            } else {                                            // kapsul info
                rf.set(0, 0, w, h); fill.setColor(0xE61D2230); c.drawRoundRect(rf, r, r, fill);
                fill.setStyle(Paint.Style.STROKE); fill.setStrokeWidth(Math.max(1f, f(0.8f))); fill.setColor(0x14FFFFFF);
                rf.set(f(0.4f), f(0.4f), w - f(0.4f), h - f(0.4f)); c.drawRoundRect(rf, r, r, fill);
                fill.setStyle(Paint.Style.FILL);
            }
            float x = f(style == 0 ? 10 : 16), pad = f(3);
            for (int i = 0; i < k.length; i++) {
                int q = k[i];
                if (i > 0) {
                    fill.setStyle(Paint.Style.FILL); fill.setColor(0xFF7F869A);
                    c.drawCircle(x - sep() / 2f, cy, f(1.7f), fill);
                }
                float sw = segW(q);
                if (style == 0) {
                    lab.setColor(0xFF9AA0A6); val.setColor(0xFFFFFFFF);
                    c.drawText(LB0[q], x, base, lab); c.drawText(valueOf(q), x + lab.measureText(LB0[q]) + f(4), base, val);
                } else if (q == 0) {
                    val.setColor(acc); c.drawText(valueOf(0) + " FPS", x, base, val);
                } else {
                    lab.setColor(0xFFA3A8BA); val.setColor(0xFFFFFFFF);
                    float xx = x;
                    if (q == 1) {
                        c.drawText("C", xx, base, lab); xx += lab.measureText("C") + pad;
                        float bw = f(20), bh = f(4);
                        rf.set(xx, cy - bh / 2, xx + bw, cy + bh / 2); fill.setColor(0x33FFFFFF); c.drawRoundRect(rf, bh / 2, bh / 2, fill);
                        rf.set(xx, cy - bh / 2, xx + Math.max(bh, bw * cpu / 100f), cy + bh / 2); fill.setColor(acc); c.drawRoundRect(rf, bh / 2, bh / 2, fill);
                        xx += bw + pad;
                    } else if (q == 2) {
                        c.drawText("G", xx, base, lab); xx += lab.measureText("G") + pad;
                        int ga = gpu < 0 ? 90 : 90 + Math.round(165f * gpu / 100f);
                        fill.setColor(Color.argb(ga, Color.red(acc), Color.green(acc), Color.blue(acc))); c.drawCircle(xx + f(3), cy, f(3), fill);
                        xx += f(6) + pad;
                    } else if (q == 3) {
                        float bwid = f(9), bhei = f(13);
                        fill.setStyle(Paint.Style.STROKE); fill.setStrokeWidth(Math.max(1f, f(1))); fill.setColor(0xFFFFFFFF);
                        rf.set(xx, cy - bhei / 2 + f(1), xx + bwid, cy + bhei / 2); c.drawRoundRect(rf, f(2), f(2), fill);
                        fill.setStyle(Paint.Style.FILL); rf.set(xx + bwid * 0.3f, cy - bhei / 2, xx + bwid * 0.7f, cy - bhei / 2 + f(1.4f)); c.drawRect(rf, fill);
                        float inner = (bhei - f(3.4f)) * bat / 100f;
                        rf.set(xx + f(1.6f), cy + bhei / 2 - f(1.7f) - inner, xx + bwid - f(1.6f), cy + bhei / 2 - f(1.7f)); fill.setColor(bat <= 20 ? 0xFFFF6B6B : 0xFFFFFFFF); c.drawRect(rf, fill);
                        xx += bwid + pad;
                    }
                    c.drawText(q == 4 ? (tmp > 0 ? Math.round(tmp) + "°C" : "--") : valueOf(q), xx, base, val);
                }
                x += sw + sep();
            }
        }
    }

    // ---------------------------------------------------------------- sampler cepat (beban CPU/GPU asli + FPS), hanya saat panel terbuka
    private String fastPk;

    /** Sampler hidup hanya bila dibutuhkan: panel terbuka atau overlay FPS aktif (di dalam game). */
    private void syncFast() {
        boolean need = want() && (panel != null || fovOn(ctx));
        if (!need) { if (fastPk != null) stopFast(); return; }
        if (fastPk == null || !fastPk.equals(pkg)) startFast();
    }

    private void startFast() {
        stopFast();
        final int gen = ++fastGen;
        final String pk = pkg;
        fastPk = pk;
        new Thread(new Runnable() {
            @Override public void run() {
                if (apiFast(gen, pk)) return;   // jalur berkas (tanpa su); tidak tersedia -> jalur lama di bawah
                Process p = null;
                try {
                    String arg = (pk != null && pk.matches("[A-Za-z0-9._]+")) ? pk : "";
                    p = Root.stream("exec </dev/null; " + Root.RS + " fastloop " + arg);
                    synchronized (SwipePanel.this) { if (gen == fastGen) fast = p; else { p.destroy(); return; } }
                    java.io.BufferedReader br = new java.io.BufferedReader(new java.io.InputStreamReader(p.getInputStream()));
                    String l;
                    while (gen == fastGen && (l = br.readLine()) != null) {
                        if (!l.startsWith("FS|")) continue;
                        final String line = l;
                        ui.post(new Runnable() { @Override public void run() {
                            if (gen != fastGen) return;
                            try {   // exception di thread utama mematikan proses (gagang/chip/notifikasi ikut hilang)
                                WebView w = panel;
                                if (w != null) w.evaluateJavascript("window.SP_FS&&window.SP_FS(" + JSONObject.quote(line) + ")", null);
                                FpsChip ch = chip;
                                if (ch != null) ch.setData(line);
                            } catch (Throwable ignored) { }
                        } });
                    }
                } catch (Throwable ignored) { }
                try { if (p != null) p.destroy(); } catch (Throwable ignored) { }
                // sampler mati sendiri (bukan dihentikan): nyalakan lagi supaya chip/panel tidak beku
                if (gen == fastGen) ui.postDelayed(new Runnable() { @Override public void run() {
                    if (gen == fastGen) { fastPk = null; syncFast(); }
                } }, 1500);
            }
        }).start();
    }

    /** Jalur berkas: daemon `api` menulis fs (+ paket yang diukur) ke folder data aplikasi; dibaca tanpa proses su.
     *  true = jalur ini melayani sampai dihentikan; false = tidak tersedia, pakai stream lama. */
    private boolean apiFast(final int gen, String pk) {
        final String ask = (pk != null && pk.matches("[A-Za-z0-9._]+")) ? pk : "";
        long t0 = System.currentTimeMillis(), lastGood = 0, seen = 0, lastWant = 0;
        String lastLine = "";
        try {
            Api.kick();
            while (gen == fastGen) {
                long now = System.currentTimeMillis();
                if (now - lastWant >= 1000) { Api.want(ctx, ask); lastWant = now; }   // daemon menganggap permintaan hidup 6 dtk; 1x/dtk cukup
                Api.Snap s = Api.read(ctx, "fs", 2500);
                boolean ok = s != null && s.line.startsWith("FS|") && (ask.length() == 0 || ask.equals(s.pkg));
                if (ok) {
                    lastGood = now;
                    if (s.mtime != seen || !s.line.equals(lastLine)) {   // mtime bisa beresolusi 1 dtk: isi yang berubah juga dihitung
                        seen = s.mtime;
                        lastLine = s.line;
                        final String line = s.line;
                        ui.post(new Runnable() { @Override public void run() {
                            if (gen != fastGen) return;
                            try {
                                WebView w = panel;
                                if (w != null) w.evaluateJavascript("window.SP_FS&&window.SP_FS(" + JSONObject.quote(line) + ")", null);
                                FpsChip ch = chip;
                                if (ch != null) ch.setData(line);
                            } catch (Throwable ignored) { }
                        } });
                    }
                } else if (now - (lastGood > 0 ? lastGood : t0) > (lastGood > 0 ? 4000 : 6000)) {
                    return false;
                }
                Thread.sleep(300);
            }
            return true;
        } catch (InterruptedException e) {
            return true;
        } catch (Throwable t) {
            return false;
        }
    }

    private synchronized void stopFast() {
        fastGen++;
        fastPk = null;
        if (fast != null) { try { fast.destroy(); } catch (Throwable ignored) { } fast = null; }
    }

    /** Jembatan JS: hanya perintah modul yang dikenal; angka divalidasi. Perintah dikirim ke shell root yang selalu hidup (tanpa memulai `su` baru tiap ketukan). */
    /** Cache status ikut berubah begitu perintah dikirim, supaya panel yang dibuka lagi tidak menampilkan nilai lama. */
    private void patchCache(String c) {
        try {
            String[] a = c.split(" ");
            String k = null, v = null;
            if (a[0].equals("mode") && a.length > 1) { k = "MODE"; v = "MODE|" + a[1]; }
            else if (a[0].equals("refresh") && a.length > 1) { k = "RHZ"; v = "RHZ|" + a[1]; }
            else if (a[0].equals("feat") && a.length > 2) { k = "FEAT|" + a[1] + "|"; v = k + a[2]; }
            if (k == null) return;
            StringBuilder sb = new StringBuilder();
            boolean done = false;
            for (String l : statusCache.split("\n")) {
                if (l.length() == 0) continue;
                if (l.startsWith(k.endsWith("|") ? k : k + "|")) { if (!done) sb.append(v).append('\n'); done = true; }
                else sb.append(l).append('\n');
            }
            if (!done) sb.append(v).append('\n');
            statusCache = sb.toString();
        } catch (Throwable ignored) { }
    }

    private final class Bridge {
        @JavascriptInterface public void run(final int id, final String cmd) {
            final String c = cmd == null ? "" : cmd.trim();
            if (!CMD.matcher(c).matches()) { reply(id, "ERR|perintah ditolak"); return; }
            // ramc lama: jalan di latar supaya perintah lain tidak mengantre di belakangnya
            boolean slow = c.startsWith("mode ") || c.startsWith("refresh ");
            boolean ok = (slow ? shMode : sh).send(Root.BIN + " " + c + " </dev/null >/dev/null 2>&1" + (c.equals("ramc") ? " &" : ""));
            if (ok) patchCache(c);
            reply(id, ok ? "OK" : "ERR|root tidak bisa dihubungi");
        }
        @JavascriptInterface public String fovGet() { return fovJson(); }
        @JavascriptInterface public void fovSet(final boolean on, final int style, final int size, final int mask, final boolean lock) {
            ctx.getSharedPreferences(PREF, 0).edit().putBoolean("fov_on", on)
                    .putInt("fov_style", Math.max(0, Math.min(1, style))).putInt("fov_size", Math.max(0, Math.min(2, size)))
                    .putInt("fov_mask", Math.max(1, Math.min(31, mask))).putBoolean("fov_lock", lock).apply();
            ui.post(new Runnable() { @Override public void run() { updateChip(true); syncFast(); } });
        }
        // ---- Floating windows app (daftar putih maks 10) ----
        @JavascriptInterface public String fwList() { return fwJson(fwGet()); }
        @JavascriptInterface public String fwApps() {
            try {
                android.content.pm.PackageManager pm = ctx.getPackageManager();
                android.content.Intent it = new android.content.Intent(android.content.Intent.ACTION_MAIN).addCategory(android.content.Intent.CATEGORY_LAUNCHER);
                java.util.TreeMap<String, String> m = new java.util.TreeMap<String, String>();
                for (android.content.pm.ResolveInfo r : pm.queryIntentActivities(it, 0)) {
                    String p = r.activityInfo.packageName;
                    if (p.equals(ctx.getPackageName())) continue;
                    m.put(String.valueOf(r.loadLabel(pm)).toLowerCase(java.util.Locale.ROOT) + "|" + p, p);
                }
                java.util.ArrayList<String> ps = new java.util.ArrayList<String>(m.values());
                return fwJson(ps);
            } catch (Throwable t) { return "[]"; }
        }
        @JavascriptInterface public String fwAdd(String p) {
            java.util.ArrayList<String> l = fwGet();
            if (p != null && p.matches("[A-Za-z0-9._]+") && !l.contains(p) && l.size() < 10) { l.add(p); fwPut(l); }
            return fwJson(l);
        }
        @JavascriptInterface public String fwDel(String p) {
            java.util.ArrayList<String> l = fwGet();
            l.remove(p); fwPut(l);
            return fwJson(l);
        }
        /** Buka app sebagai jendela mengambang (freeform). Butuh ROM yang mendukung windowingMode 5. */
        @JavascriptInterface public void fwOpen(String p) {
            if (p == null || !p.matches("[A-Za-z0-9._]+")) return;
            try {
                android.content.Intent li = ctx.getPackageManager().getLaunchIntentForPackage(p);
                if (li == null || li.getComponent() == null) return;
                String c = li.getComponent().flattenToShortString();
                sh.send("settings put global enable_freeform_support 1; settings put global force_resizable_activities 1; "
                        + "am start -n " + c + " --windowingMode 5 >/dev/null 2>&1 || cmd activity start-activity -n " + c + " --windowingMode 5 >/dev/null 2>&1");
                fwLevel = 1;
                final String pp = p;
                ui.postDelayed(new Runnable() { @Override public void run() { fwDo(pp, "size"); showFwBar(pp); } }, 1200);
                ui.postDelayed(new Runnable() { @Override public void run() { fwDo(pp, "size"); } }, 2600);   // ulangi: sebagian ROM baru mengakui task setelah animasi buka
            } catch (Throwable ignored) { }
        }
        /** Ikon aplikasi (PNG 48px, base64) untuk rail & daftar pilih. */
        @JavascriptInterface public String fwIcon(String p) {
            if (p == null || !p.matches("[A-Za-z0-9._]+")) return "";
            try {
                String hit = fwIcons.get(p);
                if (hit != null) return hit;
                android.graphics.drawable.Drawable d = ctx.getPackageManager().getApplicationIcon(p);
                int sz = dp(40);
                android.graphics.Bitmap b = android.graphics.Bitmap.createBitmap(sz, sz, android.graphics.Bitmap.Config.ARGB_8888);
                Canvas cv = new Canvas(b);
                d.setBounds(0, 0, sz, sz);
                d.draw(cv);
                java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
                b.compress(android.graphics.Bitmap.CompressFormat.PNG, 90, bo);
                String r = "data:image/png;base64," + android.util.Base64.encodeToString(bo.toByteArray(), android.util.Base64.NO_WRAP);
                fwIcons.put(p, r);
                return r;
            } catch (Throwable t) { return ""; }
        }
        /** Mulai/berhenti rekam layar untuk game yang sedang di depan. */
        @JavascriptInterface public void scrToggle() { scrToggleNow(); }
        @JavascriptInterface public void fovReset() {
            ctx.getSharedPreferences(PREF, 0).edit().putInt("fov_fx", 500).putInt("fov_fy", 0).apply();
            ui.post(new Runnable() { @Override public void run() { updateChip(true); } });
        }
        @JavascriptInterface public void close() {
            ui.post(new Runnable() { @Override public void run() { closePanel(); update(); } });
        }
        @JavascriptInterface public void bright(final int v) {
            final int n = Math.max(1, Math.min(255, v));
            // langsung dari dalam proses (tanpa spawn shell) = tanpa delay; shell hanya cadangan bila izin belum ada
            if (brOk) {
                try {
                    android.content.ContentResolver cr = ctx.getContentResolver();
                    if (!brModeSet) { Settings.System.putInt(cr, Settings.System.SCREEN_BRIGHTNESS_MODE, 0); brModeSet = true; }
                    Settings.System.putInt(cr, Settings.System.SCREEN_BRIGHTNESS, n);
                    return;
                } catch (Throwable t) {
                    brOk = false;
                    sh.send("appops set com.comatoze WRITE_SETTINGS allow >/dev/null 2>&1");
                }
            }
            sh.send("settings put system screen_brightness_mode 0; settings put system screen_brightness " + n);
        }
        @JavascriptInterface public void vol(final int pct) {
            ui.post(new Runnable() { @Override public void run() {
                try {
                    AudioManager am = (AudioManager) ctx.getSystemService(Context.AUDIO_SERVICE);
                    int mx = am.getStreamMaxVolume(AudioManager.STREAM_MUSIC);
                    am.setStreamVolume(AudioManager.STREAM_MUSIC, Math.round(mx * (float) Math.pow(Math.max(0, Math.min(100, pct)) / 100f, 1.6)), 0);
                } catch (Throwable ignored) { }
            } });
        }
        /** Pengaturan crosshair (JSON) dari panel: disimpan dan langsung digambar. */
        @JavascriptInterface public void xh(final String json) {
            try {
                JSONObject o = new JSONObject(json);
                ctx.getSharedPreferences(PREF, 0).edit().putString("xh", o.toString()).apply();
            } catch (Throwable t) { return; }
            ui.post(new Runnable() { @Override public void run() { updateCross(); } });
        }
    }

    private static final Pattern CMD = Pattern.compile(
            "mode (perf|balance|eco)|feat (framepace|fpsrec|dnd|fpsgooff|nothermal) (on|off)|refresh (60|90|120)|ramc");

    private void reply(final int id, final String res) {
        ui.post(new Runnable() {
            @Override public void run() {
                WebView w = panel;
                if (w != null) w.evaluateJavascript("window.__spres&&window.__spres(" + id + "," + JSONObject.quote(res) + ")", null);
            }
        });
    }
}
